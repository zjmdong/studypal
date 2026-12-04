"""Observation of an extended index finger and continuous dwell in page space."""
from dataclasses import dataclass
import math

import cv2
import mediapipe as mp
import numpy as np


def straightness(points, mcp):
    joints = points[mcp:mcp+4]
    length = np.linalg.norm(np.diff(joints, axis=0), axis=1).sum()
    return np.linalg.norm(joints[-1] - joints[0]) / max(length, 1e-6)


@dataclass
class Hand:
    pixels: np.ndarray
    pointing: bool

    @property
    def tip(self):
        return tuple(map(int, self.pixels[-1 if self.partial else 8]))

    @property
    def partial(self):
        return len(self.pixels) == 2


def partial_finger(frame, corners):
    """Look for a narrow, skin-coloured projection entering the sheet from an edge."""
    if corners is None:
        return None
    scale = min(1, 640/max(frame.shape[:2]))
    small = cv2.resize(frame, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
    quad = corners*scale
    paper = cv2.fillConvexPoly(np.zeros(small.shape[:2], np.uint8), quad.round().astype(int), 255)
    # Clip off the desk itself: varnished wood can have the same chroma as skin.
    paper = cv2.erode(paper, np.ones((7, 7), np.uint8))
    ycrcb = cv2.cvtColor(small, cv2.COLOR_BGR2YCrCb)
    skin = cv2.inRange(ycrcb, (22, 136, 70), (255, 189, 126))
    mask = cv2.morphologyEx(skin & paper, cv2.MORPH_OPEN, np.ones((3, 3), np.uint8))
    contours, _ = cv2.findContours(mask, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    area = cv2.contourArea(quad)
    sides = np.roll(quad, -1, axis=0)-quad
    normals = np.column_stack((-sides[:, 1], sides[:, 0])) / np.linalg.norm(sides, axis=1)[:, None]
    candidates = []
    for contour in contours:
        if not .0008*area < cv2.contourArea(contour) < .21*area:
            continue
        points = contour[:, 0].astype(np.float32)
        for corner, normal in zip(quad, normals):
            depth = (points-corner) @ normal
            entry = points[depth < 8]
            if len(entry) < 5:
                continue
            reach = depth.max()
            if reach < max(13, .055*np.sqrt(area)) or reach > .72*np.sqrt(area):
                continue
            cap = points[depth >= reach-1.7].mean(axis=0)
            if cv2.pointPolygonTest(quad, tuple(map(float, cap)), True) < max(8, .04*np.sqrt(area)):
                continue
            # Estimate the visible shaft behind the cap. A page-edge strip or broad palm
            # has no slender cross section extending towards the page interior.
            tangent = np.array([-normal[1], normal[0]])
            cross = points[(depth > .60*reach) & (depth < .73*reach)]
            if len(cross) < 2:
                continue
            across = (cross-cap) @ tangent
            width = np.ptp(across)
            if not 4 < width < .78*reach or abs(across.mean()) > .44*reach:
                continue
            shaft = cross.mean(axis=0)
            # Warm paper and a stack's exposed edges can pass the loose skin mask.
            # Require a filled, chromatic finger pad immediately behind the rounded end.
            cx, cy = np.rint(.55*cap+.45*shaft).astype(int)
            radius = max(4, min(13, round(.14*reach)))
            ys = slice(max(0, cy-radius), cy+radius+1)
            xs = slice(max(0, cx-radius), cx+radius+1)
            core = (mask[ys, xs] != 0) & (ycrcb[ys, xs, 1] >= 141)
            if core.mean() < .22:
                continue
            pixels = np.rint(np.array([shaft, cap])/scale).astype(np.int32)
            candidates.append((reach / (1+width/50), Hand(pixels, True)))
    if not candidates:
        return None
    candidates.sort(key=lambda pair: pair[0], reverse=True)
    if len(candidates) > 1 and candidates[1][0] > .90*candidates[0][0]:
        return None
    return candidates[0][1]


class LandmarkFilter:
    """Match hands between frames and filter measured landmarks in camera coordinates."""
    def __init__(self):
        self.tracks = []

    def update(self, hands, now, width):
        available = [t for t in self.tracks if 0 < now-t[0] <= .20]
        tracks = []
        result = []
        for hand in hands:
            point = np.array(hand.tip)
            matches = [(np.linalg.norm(point-t[1]), index) for index, t in enumerate(available)]
            distance, index = min(matches, default=(np.inf, -1))
            raw = hand.pixels.astype(np.float32)
            filtered, history = raw, [raw]
            if distance < .095*width:
                last, _, prev, samples = available.pop(index)
                if raw.shape == prev.shape:
                    history = (samples+[raw])[-3:]
                    median = np.median(history, axis=0)
                    delta = np.linalg.norm(median-prev, axis=1)/width
                    # Slow cutoff at rest, fast response to intentional motion.
                    tau = np.interp(delta, [.0015, .015], [.112, .012])
                    alpha = 1-np.exp(-(now-last)/tau)
                    filtered = prev + alpha[:, None]*(median-prev)
            observed = Hand(np.rint(filtered).astype(np.int32), hand.pointing)
            tracks.append((now, np.array(observed.tip), filtered, history))
            result.append(observed)
        self.tracks = tracks + available
        return result


def distinct_hands(hands):
    # The two-hand tracker occasionally emits two skeletons on the same palm.
    # Compare corresponding palm joints, not fingertip proximity (two hands can point together).
    palm_indices = [0, 5, 9, 13, 17]
    def palm_length(hand):
        return np.linalg.norm(hand.pixels[0]-hand.pixels[9])

    kept = []
    for hand in sorted(hands, key=palm_length, reverse=True):
        palm = hand.pixels[palm_indices]
        if any(np.linalg.norm(palm-other.pixels[palm_indices], axis=1).mean()
               < .18*palm_length(hand) for other in kept):
            continue
        kept.append(hand)
    return kept


class Hands:
    def __init__(self):
        self.model = mp.solutions.hands.Hands(max_num_hands=2, model_complexity=1,
                                              min_detection_confidence=.50,
                                              min_tracking_confidence=.55)

    def detect(self, frame):
        h, w = frame.shape[:2]
        scale = min(1, 960/max(w, h))
        small = cv2.resize(frame, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
        result = self.model.process(cv2.cvtColor(small, cv2.COLOR_BGR2RGB))
        hands = []
        for local, world in zip(result.multi_hand_landmarks or [], result.multi_hand_world_landmarks or []):
            xyz = np.float32([(p.x, p.y, p.z) for p in world.landmark])
            pixels = np.rint([(p.x*(w-1), p.y*(h-1)) for p in local.landmark]).astype(np.int32)
            # World distances work for a rotated hand. An open resting palm is not a point.
            folded = sum(straightness(xyz, base) < .87 for base in (9, 13, 17))
            # In an overhead view the curled fingers can be partly outside the frame.
            # Look for an isolated extended index in the image plane as a second cue.
            axis = pixels[8] - pixels[5]
            length = max(1, np.linalg.norm(axis))
            lead = np.min((pixels[8] - pixels[[12, 16, 20]]) @ (axis / length))
            palm = np.linalg.norm(pixels[0]-pixels[9])
            isolated = lead > .43*palm and straightness(pixels, 5) > .95
            pointing = (straightness(xyz, 5) >= .91 and folded >= 2) or isolated
            hands.append(Hand(pixels, pointing))
        return distinct_hands(hands)

    def close(self):
        self.model.close()


class Dwell:
    def __init__(self, duration=2.0, radius=12.0, max_gap=.50):
        self.duration = duration
        self.radius = radius
        self.max_gap = max_gap
        self.reset()

    def reset(self):
        self.anchor = None
        self.started = self.last = None
        self.fired = False
        self.elapsed = 0.0
        self.paused = False

    def miss(self, now):
        if self.last is None or now-self.last > .14:
            self.reset()
        else:
            self.paused = True

    def update(self, point, now):
        if point is None:
            self.reset()
            return False
        if (self.anchor is None or not 0 < now-self.last <= self.max_gap
                or (self.paused and now-self.last > .14)
                or math.dist(point, self.anchor) > self.radius):
            self.anchor, self.started, self.fired = point, now, False
        elif self.paused:
            self.started += now-self.last
        self.paused = False
        self.last = now
        self.elapsed = min(self.duration, now-self.started)
        if self.elapsed >= self.duration and not self.fired:
            self.fired = True
            return True
        return False


def draw_hands(image, hands):
    for hand in hands:
        color = (100, 220, 255) if hand.pointing else (190, 170, 140)
        links = [(0, 1)] if hand.partial else mp.solutions.hands.HAND_CONNECTIONS
        for a, b in links:
            cv2.line(image, hand.pixels[a], hand.pixels[b], color, 2, cv2.LINE_AA)
        for p in hand.pixels:
            cv2.circle(image, p, 3, color, -1, cv2.LINE_AA)
        cv2.circle(image, hand.tip, 9, (35, 60, 245), 3, cv2.LINE_AA)
