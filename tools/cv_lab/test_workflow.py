"""Regression tests for the geometry and the continuous two-second capture contract."""
import json
from pathlib import Path
import tempfile
import unittest

import cv2
import numpy as np

from document import PageFinder, flatten, recover_from_sides
from pointing import Dwell, Hand, LandmarkFilter, distinct_hands, partial_finger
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
            expected = [0, 0, 255] if tip in ((0, 0), (109, 89)) else [8, 8, 247]
            np.testing.assert_array_equal(result.marked[tip[1], tip[0]], expected)
            self.assertEqual(result.origin, (tip[0]-16, tip[1]-9))
        near = make_target(page, (0, 0), (32, 19))
        np.testing.assert_array_equal(near.crop[0, 0], [255]*3)
        self.assertTrue((page == 120).all())
        large = make_target(page, (55, 45), (320, 192))
        self.assertEqual(large.crop.shape, (192, 320, 3))

    def test_default_roi_size_and_fractional_strokes(self):
        page = np.full((970, 600, 3), 100, np.uint8)
        target = make_target(page, (300, 600), None)
        self.assertEqual(target.crop.shape, (264, 264, 3))
        x, y = target.origin
        np.testing.assert_array_equal(target.marked[y, x+30], [0, 0, 255])
        np.testing.assert_array_equal(target.marked[y+1, x+30], [75, 75, 139])
        np.testing.assert_array_equal(target.marked[600, 305], [6, 6, 245])
        np.testing.assert_array_equal(target.marked[605, 300], [6, 6, 245])
        np.testing.assert_array_equal(target.marked[601, 305], page[601, 305])

    def test_hidden_corner_follows_three_visible_corners(self):
        first, corners = desk()
        finder = PageFinder()
        locked, _ = finder.find(first, 0)
        for i in range(1, 20):
            matrix = np.float32([[1, .0005*i, .8*i], [0, 1, .45*i]])
            frame = cv2.warpAffine(first, matrix, first.shape[1::-1])
            expected = cv2.transform(locked[None], matrix)[0]
            c = expected[1].round().astype(int)
            cv2.rectangle(frame, c-(55, 50), c+(80, 68), (77, 108, 162), -1)
            current, _ = finder.find(frame, i/24)
            np.testing.assert_allclose(current, expected, atol=3)
        self.assertGreater(current[1, 0]-corners[1, 0], 10)
        self.assertIsNone(finder.find(np.zeros_like(first), 1)[0])

    def test_partial_finger_from_each_edge_and_empty_desk(self):
        base = np.full((360, 520, 3), 163, np.uint8)
        quad = np.float32([[28, 30], [491, 30], [491, 330], [28, 330]])
        self.assertIsNone(partial_finger(base, quad))
        finger = base.copy()
        warm_edge = base.copy()
        cv2.line(warm_edge, (519, 160), (385, 160), (94, 105, 122), 12)
        self.assertIsNone(partial_finger(warm_edge, quad))
        cv2.line(finger, (519, 160), (385, 160), (61, 86, 147), 22)
        x, y = 374, 160
        for _ in range(4):
            hand = partial_finger(finger, quad)
            self.assertIsNotNone(hand)
            self.assertTrue(hand.partial)
            np.testing.assert_allclose(hand.tip, (x, y), atol=3)
            h = finger.shape[0]
            finger = cv2.rotate(finger, cv2.ROTATE_90_CLOCKWISE)
            quad = np.roll(np.column_stack([h-1-quad[:, 1], quad[:, 0]]), 1, axis=0).astype(np.float32)
            x, y = h-1-y, x

    def test_filter_removes_jitter_but_follows_a_new_target(self):
        jitter = np.random.default_rng(42)
        filt, dwell = LandmarkFilter(), Dwell()
        raw, filtered, events = [], [], []
        for i in range(105):
            p = np.array([400 if i < 75 else 475, 240]) + jitter.normal(0, 4, 2).round()
            if i == 28:
                p += (25, -25)
            hand = Hand(np.tile(p, (21, 1)).astype(int), True)
            obs = filt.update([hand], i/30, 1280)[0]
            raw.append(p)
            filtered.append(obs.tip)
            if dwell.update(obs.tip, i/30):
                events.append(i)
        self.assertLess(np.std(filtered[8:75], axis=0).mean(), .5*np.std(raw[8:75], axis=0).mean())
        self.assertLess(np.linalg.norm(np.array(filtered[79])-[475, 240]), 7)
        self.assertEqual(len(events), 1)

    def test_capture_mode_does_not_inherit_or_leak_dwell(self):
        frame, _ = desk()
        feed = HandFeed()
        feed.items = [Hand(np.tile((300, 250), (21, 1)).astype(np.int32), True)]
        flow = Workflow(feed)
        events = []
        for i in range(92):
            enabled = 31 <= i < 44 or 55 <= i
            obs = flow.process(frame, i/10, auto_capture=enabled)
            if obs.capture:
                events.append(i)
            if not enabled:
                self.assertEqual(obs.elapsed, 0)
        self.assertEqual(events, [75])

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

    def test_short_miss_pauses_time_and_long_miss_requires_a_new_hold(self):
        dwell = Dwell()
        for i in range(40):
            self.assertFalse(dwell.update((200, 200), i/20))
        dwell.miss(2.0)
        self.assertFalse(dwell.update((200, 200), 2.05))
        self.assertTrue(dwell.update((200, 200), 2.11))
        dwell.miss(2.17)
        self.assertFalse(dwell.update((200, 200), 2.46))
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
                obs = flow.process(frame, i/10, auto_capture=True)
                if obs.capture:
                    saves.append((i, save_capture(tmp, obs, i/10, "fixture")))
            self.assertEqual([i for i, _ in saves], [20, 54])
            self.assertEqual(len(list(Path(tmp).iterdir())), 2)
            for _, path in saves:
                marked = cv2.imread(str(path/"document.png"))
                crop = cv2.imread(str(path/"roi.png"))
                meta = json.loads((path/"coordinates.json").read_text())
                x, y = meta["page_tip_xy"]
                center = crop[24, 40]
                np.testing.assert_array_equal(marked[y, x], np.rint(.0625*center + [0, 0, .9375*255]))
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
