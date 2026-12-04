from dataclasses import dataclass
from datetime import datetime
import json
from pathlib import Path
import tempfile
from uuid import uuid4

import cv2
import numpy as np

from document import Page, PageFinder, flatten
from pointing import Dwell, Hand, LandmarkFilter, draw_hands, partial_finger


@dataclass
class Target:
    crop: np.ndarray
    marked: np.ndarray
    origin: tuple


def make_target(page, point, size):
    """The tip stays at the ROI centre even at a page corner. Pad unavailable pixels."""
    h, w = page.shape[:2]
    side = max(1, round(.44*min(w, h)))
    width, height = size or (side, side)
    px, py = map(int, point)
    x, y = px-width//2, py-height//2
    x0, y0, x1, y1 = max(0, x), max(0, y), min(w, x+width), min(h, y+height)
    crop = np.full((height, width, 3), 255, dtype=page.dtype)
    crop[y0-y:y1-y, x0-x:x1-x] = page[y0:y1, x0:x1]
    marked = page.copy()
    # Integrate fractional stroke widths over native pixels. Only touch the thin strips.
    def stroke(xa, ya, xb, yb):
        left, right = max(0, int(np.floor(xa+.5))), min(w, int(np.ceil(xb+.5)))
        top, bottom = max(0, int(np.floor(ya+.5))), min(h, int(np.ceil(yb+.5)))
        if left >= right or top >= bottom:
            return
        xs, ys = np.arange(left, right), np.arange(top, bottom)
        dx = np.minimum(xb, xs+.5)-np.maximum(xa, xs-.5)
        dy = np.minimum(yb, ys+.5)-np.maximum(ya, ys-.5)
        alpha = (dy[:, None]*dx)[..., None]
        # Sample the original to keep stroke intersections at the requested opacity.
        original = page[top:bottom, left:right]
        red = np.array([0, 0, 255])
        blended = np.rint(original + alpha*(red-original)).astype(np.uint8)
        target = marked[top:bottom, left:right]
        np.minimum(target[:, :, :2], blended[:, :, :2], out=target[:, :, :2])
        np.maximum(target[:, :, 2], blended[:, :, 2], out=target[:, :, 2])

    for edge in (y0, y1-1):
        stroke(x0-.5, edge-.75, x1-.5, edge+.75)
    for edge in (x0, x1-1):
        stroke(edge-.75, y0-.5, edge+.75, y1-.5)
    half_cross_width = 0.9375 / 2
    stroke(px-15.5, py-half_cross_width, px+15.5, py+half_cross_width)
    stroke(px-half_cross_width, py-15.5, px+half_cross_width, py+15.5)
    return Target(crop, marked, (x, y))


@dataclass
class Observation:
    live: np.ndarray
    edges: np.ndarray
    page: Page | None
    hands: list[Hand]
    raw_tip: tuple | None
    point: tuple | None
    target: Target | None
    elapsed: float
    fired: bool
    capture: bool


class Workflow:
    def __init__(self, hand_detector, proposals=None, roi=None, rotation=90, radius=12):
        self.hands = hand_detector
        self.finder = PageFinder(proposals)
        self.roi = roi
        self.rotation = rotation
        self.dwell = Dwell(radius=radius)
        self.last_quad = None
        self.filter = LandmarkFilter()

    def process(self, frame, now, *, auto_capture=False):
        measured = self.hands.detect(frame)
        hints = [h.tip for h in measured if h.pointing]
        quad, edges = self.finder.find(frame, now, hints[0] if len(hints) == 1 else None)
        if not measured:
            finger = partial_finger(frame, quad)
            if finger is not None:
                measured = [finger]
        hands = self.filter.update(measured, now, frame.shape[1])
        pointing = [hand for hand in hands if hand.pointing]
        tip = pointing[0].tip if len(pointing) == 1 else None
        page = flatten(frame, quad, self.rotation) if quad is not None else None
        point = page.map_tip(tip) if page else None
        target = make_target(page.image, point, self.roi) if point is not None else None
        if quad is not None and self.last_quad is not None:
            if np.linalg.norm(quad-self.last_quad, axis=1).max() > .035*frame.shape[1]:
                self.dwell.reset()
        self.last_quad = quad
        capture = False
        if not auto_capture:
            self.dwell.reset()
        elif not pointing and len(hands) <= 1 and page is not None:
            self.dwell.miss(now)
        else:
            capture = self.dwell.update(point, now)
        live = frame.copy()
        recent_boxes = self.finder.boxes if now < self.finder.next_inference else []
        for box, _ in recent_boxes:
            x, y, w, h = np.rint(box).astype(int)
            cv2.rectangle(live, (x, y), (x+w, y+h), (202, 152, 87), 1)
        if quad is not None:
            corners = quad.round().astype(int)
            cv2.polylines(live, [corners], True, (107, 227, 114), 3, cv2.LINE_AA)
            for i, p in enumerate(corners):
                cv2.circle(live, p, 5, (80, 245, 140), -1)
                cv2.putText(live, str(i+1), p+(6, -5), cv2.FONT_HERSHEY_SIMPLEX,
                            .65, (65, 240, 120), 2, cv2.LINE_AA)
        draw_hands(live, hands)
        return Observation(live, edges, page, hands, tip, point, target, self.dwell.elapsed,
                           self.dwell.fired, capture)


def save_capture(root, obs, timestamp, source):
    root = Path(root)
    root.mkdir(parents=True, exist_ok=True)
    name = datetime.now().strftime("%Y%m%d-%H%M%S-%f") + "-" + uuid4().hex[:6]
    destination = root / name
    # Publish the pair and metadata together after every file was written successfully.
    with tempfile.TemporaryDirectory(dir=root, prefix=".pending-") as tmp:
        stage = Path(tmp) / name
        stage.mkdir()
        for filename, image in (("document.png", obs.target.marked), ("roi.png", obs.target.crop)):
            ok, encoded = cv2.imencode(".png", image)
            if not ok:
                raise OSError(f"PNG encoding failed: {filename}")
            (stage / filename).write_bytes(encoded.tobytes())
        metadata = {
            "source": source, "source_time_seconds": timestamp, "dwell_seconds": obs.elapsed,
            "raw_tip_xy": obs.raw_tip, "page_tip_xy": list(map(int, obs.point)),
            "roi_origin_xy": obs.target.origin, "roi_size_wh": obs.target.crop.shape[1::-1],
            "page_size_wh": obs.page.image.shape[1::-1],
            "camera_corners_in_page_order": obs.page.corners.tolist(),
            "camera_to_page": obs.page.matrix.tolist(),
        }
        (stage / "coordinates.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
        stage.rename(destination)
    return destination
