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
        return tuple(map(int, self.pixels[8]))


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

    def update(self, point, now):
        if point is None:
            self.reset()
            return False
        if (self.anchor is None or not 0 < now-self.last <= self.max_gap
                or math.dist(point, self.anchor) > self.radius):
            self.anchor, self.started, self.fired = point, now, False
        self.last = now
        self.elapsed = min(self.duration, now-self.started)
        if self.elapsed >= self.duration and not self.fired:
            self.fired = True
            return True
        return False


def draw_hands(image, hands):
    for hand in hands:
        color = (100, 220, 255) if hand.pointing else (190, 170, 140)
        for a, b in mp.solutions.hands.HAND_CONNECTIONS:
            cv2.line(image, hand.pixels[a], hand.pixels[b], color, 2, cv2.LINE_AA)
        for p in hand.pixels:
            cv2.circle(image, p, 3, color, -1, cv2.LINE_AA)
        cv2.circle(image, hand.tip, 9, (35, 60, 245), 3, cv2.LINE_AA)
