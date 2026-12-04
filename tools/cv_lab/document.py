"""Find a visible paper boundary, then use one homography for pixels and points."""
from dataclasses import dataclass

import cv2
import numpy as np


def order_corners(points):
    points = np.asarray(points, np.float32).reshape(4, 2)
    delta = points - points.mean(axis=0)
    points = points[np.argsort(np.arctan2(delta[:, 1], delta[:, 0]))]
    return np.roll(points, -points.sum(axis=1).argmin(), axis=0)


def box_iou(a, b):
    x, y, w, h = a
    u, v, s, t = b
    overlap = max(0, min(x+w, u+s)-max(x, u)) * max(0, min(y+h, v+t)-max(y, v))
    return overlap / max(1, w*h + s*t - overlap)


def side_support(quad, distances, gray):
    # Ignore the ends of each side, where curled corners and fingers are common.
    fractions = np.linspace(.1, .9, 30).reshape(1, -1, 1)
    sides = np.roll(quad, -1, axis=0) - quad
    samples = quad[:, None] + fractions * sides[:, None]
    normals = np.column_stack((-sides[:, 1], sides[:, 0])) / np.linalg.norm(sides, axis=1)[:, None]
    h, w = distances.shape
    def sample(image, positions):
        x, y = positions.round().astype(int).transpose(2, 0, 1)
        return image[y.clip(0, h-1), x.clip(0, w-1)]

    # A softly lit, slightly curved edge may miss Canny after a hand casts a shadow.
    # Verify that a consistent brightness transition still exists across the physical side.
    inside = sample(gray, samples+6*normals[:, None]).astype(float)
    outside = sample(gray, samples-6*normals[:, None])
    return ((sample(distances, samples) < 3.5) | (inside - outside > 14)).mean(axis=1)


def recover_from_sides(box, edges, gray):
    """Join visible fragments of four physical edges when a hand has broken the contour."""
    x, y, w, h = box
    segments = cv2.HoughLinesP(edges, 1, np.pi/180, 24, minLineLength=max(16, .10*min(w, h)),
                               maxLineGap=8)
    if segments is None:
        return None
    ih, iw = gray.shape
    best = [None]*4
    scores = [0.0]*4
    for ax, ay, bx, by in segments[:, 0].astype(float):
        dx, dy = bx-ax, by-ay
        midx, midy = (ax+bx)/2, (ay+by)/2
        if abs(dx) > 2*abs(dy) and x < midx < x+w:
            side = 0 if midy < y+h/2 else 2
            distance = abs(midy-(y if side == 0 else y+h))/h
            nx, ny = 0, 1 if side == 0 else -1
            extent = abs(dx)/w
        elif abs(dy) > 2*abs(dx) and y < midy < y+h:
            side = 3 if midx < x+w/2 else 1
            distance = abs(midx-(x if side == 3 else x+w))/w
            nx, ny = 1 if side == 3 else -1, 0
            extent = abs(dy)/h
        else:
            continue
        if distance > .18:
            continue
        xs = np.linspace(ax, bx, 16).round().astype(int)
        ys = np.linspace(ay, by, 16).round().astype(int)
        inner = gray[(ys+5*ny).clip(0, ih-1), (xs+5*nx).clip(0, iw-1)].astype(float)
        outer = gray[(ys-5*ny).clip(0, ih-1), (xs-5*nx).clip(0, iw-1)]
        contrast = np.median(inner-outer)
        if contrast < 10:
            continue
        score = extent + min(contrast/100, 1) + .5*(1-distance/.18)
        if score > scores[side]:
            scores[side] = score
            best[side] = (ay-by, bx-ax, ax*by-ay*bx)
    if any(line is None for line in best):
        return None
    joins = np.cross(np.roll(best, 1, axis=0), best)
    if np.any(np.abs(joins[:, 2]) < 1e-6):
        return None
    quad = (joins[:, :2]/joins[:, 2:]).astype(np.float32)
    if (not cv2.isContourConvex(quad) or (quad < -2).any() or (quad > [iw+1, ih+1]).any()
            or box_iou(box, cv2.boundingRect(quad)) < .72):
        return None
    return order_corners(quad)


class PageFinder:
    def __init__(self, proposals=None):
        self.detector = proposals
        self.previous = None
        self.boxes = []
        self.next_inference = -1
        self.reference = None
        self.reference_quad = None
        self.features = None
        self.reference_time = -1

    def remember(self, gray, quad, timestamp):
        self.reference, self.reference_quad, self.reference_time = gray, quad.copy(), timestamp
        mask = cv2.fillConvexPoly(np.zeros_like(gray), quad.round().astype(int), 255)
        features = cv2.goodFeaturesToTrack(gray, 65, .012, 12, mask=mask, blockSize=5)
        corners = quad.reshape(4, 1, 2)
        self.features = corners if features is None else np.concatenate((corners, features))

    def track(self, gray, distances, old):
        """Fit small page motion from visible features, including the three remaining corners."""
        if self.features is None or len(self.features) < 3:
            return None
        options = dict(winSize=(17, 17), maxLevel=2,
                       criteria=(cv2.TERM_CRITERIA_COUNT | cv2.TERM_CRITERIA_EPS, 15, .03))
        pts = self.features
        new, ok, error = cv2.calcOpticalFlowPyrLK(self.reference, gray, pts, None, **options)
        back, back_ok, _ = cv2.calcOpticalFlowPyrLK(gray, self.reference, new, None, **options)
        good = (ok.ravel() & back_ok.ravel()).astype(bool)
        good &= (error.ravel() < 16) & (np.linalg.norm(back-pts, axis=2).ravel() < 1.2)
        src, dst = pts[good], new[good]
        if len(src) < 3:
            return None
        motion, inliers = cv2.estimateAffine2D(src, dst, ransacReprojThreshold=1.8, maxIters=120)
        if motion is None:
            return None
        visible = src[inliers.ravel().astype(bool)]
        if cv2.contourArea(cv2.convexHull(visible)) < .13*cv2.contourArea(self.reference_quad):
            return None
        quad = cv2.transform(self.reference_quad[None], motion)[0]
        if (np.max(np.linalg.norm(quad-old, axis=1)) > .065*gray.shape[1]
                or np.any(quad < -2) or np.any(quad > np.array(gray.shape[::-1])+1)):
            return None
        support = side_support(quad, distances, gray)
        if (support > .44).sum() < 3:
            return None
        movement = np.max(np.linalg.norm(quad-old, axis=1))
        if movement < .85:
            return old
        return old + (.85 if movement > 3 else .55)*(quad-old)

    def find(self, frame, timestamp, tip=None):
        height, width = frame.shape[:2]
        scale = min(1, 720 / max(width, height))
        small = cv2.resize(frame, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
        h, w = small.shape[:2]
        gray = cv2.GaussianBlur(cv2.cvtColor(small, cv2.COLOR_BGR2GRAY), (5, 5), 0)
        edges = cv2.Canny(gray, 30, 90)
        distances = cv2.distanceTransform(cv2.bitwise_not(edges), cv2.DIST_L2, 3)
        if self.previous is not None and self.reference is not None and self.reference.shape == gray.shape:
            old = self.previous*scale
            tracked = self.track(gray, distances, old)
            pointing_elsewhere = tip is not None and cv2.pointPolygonTest(
                old, tuple(float(v*scale) for v in tip), False) < 0
            if tracked is not None and not pointing_elsewhere:
                self.previous = tracked/scale
                if np.max(np.abs(tracked-self.reference_quad)) > 18 or timestamp-self.reference_time > 3:
                    self.remember(gray, tracked, timestamp)
                return self.previous, edges
        _, paper = cv2.threshold(gray, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
        neutral = cv2.inRange(cv2.cvtColor(small, cv2.COLOR_BGR2HSV), (0, 0, 58), (179, 76, 255))
        kernel = np.ones((5, 5), np.uint8)
        if self.detector and timestamp >= self.next_inference:
            self.boxes = self.detector.detect(frame)
            self.next_inference = timestamp + .4

        candidates = []
        for mask in (paper, neutral, edges):
            contours, _ = cv2.findContours(cv2.morphologyEx(mask, cv2.MORPH_CLOSE, kernel),
                                           cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
            for contour in sorted(contours, key=cv2.contourArea, reverse=True)[:15]:
                if cv2.contourArea(contour) < .045*w*h:
                    break
                hull = cv2.convexHull(contour)
                if len(hull) < 4:
                    continue
                # Intersect adjacent sides to recover corners cut off by a folded sheet.
                fitted = cv2.approxPolyN(hull, 4).reshape(4, 2)
                quad = order_corners(fitted)
                area = cv2.contourArea(quad)
                if area < 1 or cv2.contourArea(hull) / area < .87:
                    continue
                if (quad.min(axis=0) < -2).any() or (quad.max(axis=0) > [w+1, h+1]).any():
                    continue
                if area > .97*w*h or min(np.linalg.norm(np.roll(quad, 1, axis=0)-quad, axis=1)) < 30:
                    continue
                at_border = (quad < 2) | (quad > [w-3, h-3])
                if np.any(at_border.all(axis=1)) and at_border.any(axis=1).sum() >= 3:
                    continue
                support = side_support(quad, distances, gray)
                if (support > .38).sum() < 3:
                    continue
                box = cv2.boundingRect(quad / scale)
                match = max((box_iou(box, other)*conf for other, conf in self.boxes), default=0)
                inside = tip is not None and cv2.pointPolygonTest(quad, tuple(float(v*scale) for v in tip), False) >= 0
                brightness = cv2.mean(gray, cv2.fillConvexPoly(np.zeros_like(gray), quad.astype(int), 255))[0]
                score = 1.50*area/(w*h) + .55*support.mean() + .40*brightness/255 + 1.3*match
                candidates.append((score + .75*inside, quad))

        selected = max(candidates, key=lambda item: item[0])[1] if candidates else None
        if self.previous is not None:
            old = self.previous * scale
            supported = (side_support(old, distances, gray) > .50).sum() >= 3
            if selected is None and supported:
                selected = old
            elif selected is not None:
                # Retain a visibly supported boundary through temporary hand occlusion.
                drift = np.linalg.norm(old-selected, axis=1)
                if supported and np.median(drift) < .035*w:
                    selected = np.where((drift < .04*w)[:, None], .72*old + .28*selected, old)
        if selected is None:
            for box, _ in self.boxes:
                quad = recover_from_sides(box*scale, edges, gray)
                if quad is not None and (side_support(quad, distances, gray) > .40).sum() >= 3:
                    selected = quad
                    break
        self.previous = None if selected is None else selected / scale
        if selected is not None:
            self.remember(gray, selected, timestamp)
        else:
            self.reference = None
        return self.previous, edges


@dataclass
class Page:
    image: np.ndarray
    matrix: np.ndarray
    corners: np.ndarray

    def map_tip(self, tip):
        if tip is None or cv2.pointPolygonTest(self.corners, tuple(map(float, tip)), False) < 0:
            return None
        p = cv2.perspectiveTransform(np.float32([[tip]]), self.matrix)[0, 0]
        return tuple(np.clip(np.rint(p).astype(int), 0, np.array(self.image.shape[1::-1])-1))


def flatten(frame, corners, rotation=0):
    # Rolling the source correspondences rotates the image and its point transform together.
    corners = np.roll(corners, rotation//90, axis=0).astype(np.float32)
    sides = np.linalg.norm(np.roll(corners, -1, axis=0)-corners, axis=1)
    w = max(2, round(max(sides[0], sides[2])) + 1)
    h = max(2, round(max(sides[1], sides[3])) + 1)
    target = np.float32([[0, 0], [w-1, 0], [w-1, h-1], [0, h-1]])
    matrix = cv2.getPerspectiveTransform(corners, target)
    return Page(cv2.warpPerspective(frame, matrix, (w, h)), matrix, corners)
