from dataclasses import dataclass
from datetime import datetime
import json
from pathlib import Path
import tempfile
from uuid import uuid4

import cv2
import numpy as np

from document import Page, PageFinder, flatten
from pointing import Dwell, Hand, draw_hands


@dataclass
class Target:
    crop: np.ndarray
    marked: np.ndarray
    origin: tuple


def make_target(page, point, size):
    """The tip stays at the ROI centre even at a page corner. Pad unavailable pixels."""
    width, height = size
    px, py = map(int, point)
    x, y = px-width//2, py-height//2
    h, w = page.shape[:2]
    x0, y0, x1, y1 = max(0, x), max(0, y), min(w, x+width), min(h, y+height)
    crop = np.full((height, width, 3), 255, dtype=page.dtype)
    crop[y0-y:y1-y, x0-x:x1-x] = page[y0:y1, x0:x1]
    marked = page.copy()
    red = (0, 0, 255)
    cv2.rectangle(marked, (x0, y0), (x1-1, y1-1), red, 3)
    cv2.drawMarker(marked, (px, py), red, cv2.MARKER_CROSS, 31, 3, cv2.LINE_AA)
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
    def __init__(self, hand_detector, proposals=None, roi=(320, 192), rotation=90, radius=12):
        self.hands = hand_detector
        self.finder = PageFinder(proposals)
        self.roi = roi
        self.rotation = rotation
        self.dwell = Dwell(radius=radius)
        self.last_quad = None

    def process(self, frame, now):
        hands = self.hands.detect(frame)
        pointing = [hand for hand in hands if hand.pointing]
        tip = pointing[0].tip if len(pointing) == 1 else None
        quad, edges = self.finder.find(frame, now, tip)
        page = flatten(frame, quad, self.rotation) if quad is not None else None
        point = page.map_tip(tip) if page else None
        target = make_target(page.image, point, self.roi) if point is not None else None
        if quad is not None and self.last_quad is not None:
            if np.linalg.norm(quad-self.last_quad, axis=1).max() > .035*frame.shape[1]:
                self.dwell.reset()
        self.last_quad = quad
        capture = self.dwell.update(point, now)
        live = frame.copy()
        for box, _ in self.finder.boxes:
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
