"""Regression tests for the geometry and the continuous two-second capture contract."""
import json
from pathlib import Path
import tempfile
import unittest

import cv2
import numpy as np

from document import PageFinder, flatten, recover_from_sides
from pointing import Dwell, Hand, distinct_hands
from workflow import Workflow, make_target, save_capture


def desk():
    rng = np.random.default_rng(23)
    frame = rng.integers(22, 54, (540, 800, 3), dtype=np.uint8)
    corners = np.float32([[153, 74], [629, 46], [709, 470], [81, 501]])
    cv2.rectangle(frame, (0, 54), (82, 270), (45, 85, 125), -1)
    cv2.fillConvexPoly(frame, corners.astype(int), (230, 239, 242))
    for y in range(128, 410, 38):
        cv2.putText(frame, "y = 2x + 1", (200, y), cv2.FONT_HERSHEY_SIMPLEX, .65, (26, 28, 30), 2)
    return frame, corners


class HandFeed:
    def __init__(self):
        self.items = []

    def detect(self, frame):
        return self.items


class VisionTests(unittest.TestCase):
    def test_cluttered_page_and_no_page(self):
        frame, corners = desk()
        finder = PageFinder()
        found, _ = finder.find(frame, 0)
        np.testing.assert_allclose(found, corners, atol=5)
        blank, _ = finder.find(np.full_like(frame, 195), .1)
        self.assertIsNone(blank)

    def test_mapping_and_raster_agree_in_every_rotation(self):
        frame, corners = desk()
        cv2.circle(frame, (300, 250), 4, (0, 255, 0), -1)
        for rotation in (0, 90, 180, 270):
            page = flatten(frame, corners, rotation)
            x, y = page.map_tip((300, 250))
            np.testing.assert_array_equal(page.image[y, x], [0, 255, 0])
            self.assertIsNone(page.map_tip((12, 12)))
            w, h = page.image.shape[1::-1]
            expected = [(0, 0), (w-1, 0), (w-1, h-1), (0, h-1)]
            for i, corner in enumerate(corners):
                self.assertEqual(page.map_tip(corner), expected[(i+rotation//90) % 4])

    def test_occluded_edge_with_hand_entering_from_right(self):
        frame, corners = desk()
        finder = PageFinder()
        finder.find(frame, 0)
        cv2.fillConvexPoly(frame, np.int32([[500, 213], [799, 170], [799, 320], [490, 252]]),
                           (100, 145, 195))
        tracked, _ = finder.find(frame, .1)
        np.testing.assert_allclose(tracked, corners, atol=7)
        gray = cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY)
        edges = cv2.Canny(cv2.GaussianBlur(gray, (5, 5), 0), 30, 90)
        recovered = recover_from_sides(cv2.boundingRect(corners), edges, gray)
        np.testing.assert_allclose(recovered, corners, atol=8)

    def test_roi_is_centered_and_original_pixels_survive(self):
        page = np.full((90, 110, 3), 120, np.uint8)
        for tip in ((0, 0), (109, 89), (6, 87), (55, 45)):
            result = make_target(page, tip, (32, 19))
            self.assertEqual(result.crop.shape, (19, 32, 3))
            np.testing.assert_array_equal(result.crop[9, 16], page[tip[1], tip[0]])
            np.testing.assert_array_equal(result.marked[tip[1], tip[0]], [0, 0, 255])
            self.assertEqual(result.origin, (tip[0]-16, tip[1]-9))
        near = make_target(page, (0, 0), (32, 19))
        np.testing.assert_array_equal(near.crop[0, 0], [255]*3)
        self.assertTrue((page == 120).all())
        large = make_target(page, (55, 45), (320, 192))
        self.assertEqual(large.crop.shape, (192, 320, 3))

    def test_dwell_dropout_clock_gaps_and_slow_drift(self):
        dwell = Dwell()
        for i in range(20):
            self.assertFalse(dwell.update((i*2, 0), i/10))
        self.assertFalse(dwell.update(None, 2))
        self.assertFalse(dwell.update((100, 100), 2.1))
        self.assertFalse(dwell.update((100, 100), 5))
        events = [i for i in range(1, 28) if dwell.update((100+i%3, 100), 5+i/10)]
        self.assertEqual(events, [20])
        self.assertFalse(dwell.update((140, 140), 7.8))
        self.assertEqual(dwell.elapsed, 0)

    def test_two_overlapping_skeletons_and_two_real_hands(self):
        palm = np.zeros((21, 2), np.int32)
        palm[9] = (0, 70)
        a, b, c = [Hand(palm+offset, True) for offset in ((0, 0), (3, 0), (180, 0))]
        self.assertEqual(len(distinct_hands([a, b])), 1)
        self.assertEqual(len(distinct_hands([a, c])), 2)

    def test_capture_files_and_dedup_through_pipeline(self):
        frame, _ = desk()
        feed = HandFeed()
        pixels = np.tile((300, 250), (21, 1)).astype(np.int32)
        feed.items = [Hand(pixels, True)]
        flow = Workflow(feed, roi=(80, 48))
        with tempfile.TemporaryDirectory() as tmp:
            saves = []
            for i in range(61):
                if i == 30:
                    feed.items = []
                if i == 34:
                    feed.items = [Hand(pixels+(90, 0), True)]
                obs = flow.process(frame, i/10)
                if obs.capture:
                    saves.append((i, save_capture(tmp, obs, i/10, "fixture")))
            self.assertEqual([i for i, _ in saves], [20, 54])
            self.assertEqual(len(list(Path(tmp).iterdir())), 2)
            for _, path in saves:
                marked = cv2.imread(str(path/"document.png"))
                crop = cv2.imread(str(path/"roi.png"))
                meta = json.loads((path/"coordinates.json").read_text())
                x, y = meta["page_tip_xy"]
                np.testing.assert_array_equal(marked[y, x], [0, 0, 255])
                self.assertEqual(crop.shape[:2], (48, 80))
                left, top = meta["roi_origin_xy"]
                np.testing.assert_array_equal(marked[top, left+10], [0, 0, 255])
                self.assertEqual([x-left, y-top], [40, 24])
            feed.items = [Hand(pixels, False)]
            self.assertIsNone(flow.process(frame, 7).target)
            feed.items = [Hand(pixels, True), Hand(pixels+(90, 0), True)]
            self.assertIsNone(flow.process(frame, 8).target)


if __name__ == "__main__":
    unittest.main()
