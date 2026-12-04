"""Reuse the CV lab's rectification and fingertip mapping. Keep frames only in RAM."""
import base64
from collections import deque
from pathlib import Path
import sys
import threading
import time
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "cv_lab"))
from cameras import list_cameras, open_source
import cv2
import numpy as np



def jpeg(image, limit):
    height, width = image.shape[:2]
    scale = min(1, limit / max(height, width))
    if scale < 1:
        image = cv2.resize(image, (round(width * scale), round(height * scale)), interpolation=cv2.INTER_AREA)
    ok, data = cv2.imencode(".jpg", image, [cv2.IMWRITE_JPEG_QUALITY, 88])
    if not ok:
        raise ValueError("JPEG 编码失败")
    return "data:image/jpeg;base64," + base64.b64encode(data).decode("ascii")


class Scenes:
    def __init__(self):
        self.lock = threading.Lock()
        self.frames = deque(maxlen=140)
        self.signature = None
        self.seen = 0
        self.page_id = 0

    def observe(self, obs, now):
        if obs.page is None:
            return
        gray = cv2.cvtColor(obs.page.image, cv2.COLOR_BGR2GRAY)
        # Compare low-frequency layout plus printed edges on the rectified page.
        thumb = cv2.resize(gray, (64, 80), interpolation=cv2.INTER_AREA)
        edges = cv2.resize(cv2.Canny(gray, 45, 120), (32, 40), interpolation=cv2.INTER_AREA)
        pointed = obs.target is not None
        frame = dict(page=jpeg(obs.target.marked if pointed else obs.page.image, 1400),
                     roi=jpeg(obs.target.crop, 800) if pointed else None)
        with self.lock:
            changed = self.signature is None or now - self.seen > 1
            if not changed:
                old, old_edges = self.signature
                changed = (np.mean(cv2.absdiff(old, thumb) > 28) > .26
                           or np.mean(cv2.absdiff(old_edges, edges) > 15) > .22)
            if changed:
                self.frames.clear()
                self.page_id += 1
            if changed or not obs.hands:
                self.signature = thumb, edges
            self.seen = now
            self.frames.append((now, frame))

    def select(self, started, now):
        with self.lock:
            if not self.frames or now - self.seen > 1:
                return dict(page=None, roi=None, page_id=0)
            recent = [frame for stamp, frame in self.frames if started - 2 <= stamp <= now]
            frame = next((f for f in reversed(recent) if f["roi"]), self.frames[-1][1])
            return dict(**frame, page_id=self.page_id)


def camera_loop(scenes, emit, stop, video=None, rotation=90, camera=None):
    cv2.setNumThreads(3)
    cap = None
    condition = threading.Condition()
    latest = None
    overlay = None
    failure = None
    done = threading.Event()

    def analyze():
        nonlocal latest, overlay, failure
        hands = None
        try:
            from models import DocumentProposals
            from pointing import Hands
            from workflow import Workflow

            if done.is_set():
                return
            hands = Hands()
            flow = Workflow(hands, DocumentProposals(), rotation=rotation)
            next_scene = 0
            while not done.is_set():
                with condition:
                    condition.wait_for(lambda: latest is not None or done.is_set())
                    if done.is_set():
                        break
                    stamp, frame = latest
                    latest = None
                obs = flow.process(frame, stamp)
                with condition:
                    overlay = (stamp, obs.page.corners if obs.page else None, obs.raw_tip)
                if stamp >= next_scene:
                    scenes.observe(obs, stamp)
                    next_scene = stamp + .19
        except Exception as exc:
            failure = exc
        finally:
            if hands is not None:
                hands.close()

    analysis = threading.Thread(target=analyze, daemon=True)
    try:
        devices = [] if video else list_cameras()
        cap, name, first = open_source(SimpleNamespace(camera=camera or None, video=video), devices)
        emit("camera", name=name)
        analyzing = False
        while not stop.is_set():
            if failure:
                raise failure
            if first is not None:
                frame, first = first, None
            else:
                ok, frame = cap.read()
                if not ok:
                    if video:
                        cap.set(cv2.CAP_PROP_POS_FRAMES, 0)
                        continue
                    raise RuntimeError("摄像头连接已断开")
            now = time.monotonic()
            with condition:
                latest = (now, frame)
                markers = overlay
                condition.notify()
            scale = min(1., 768 / max(frame.shape[:2]))
            canvas = cv2.resize(frame, None, fx=scale, fy=scale, interpolation=cv2.INTER_LINEAR)
            corners = tip = None
            if markers and now - markers[0] < .35:
                _, corners, tip = markers
                if corners is not None:
                    cv2.polylines(canvas, [np.rint(corners * scale).astype(np.int32)], True,
                                  (107, 227, 114), 1, cv2.LINE_AA)
                if tip is not None:
                    cv2.drawMarker(canvas, tuple(np.rint(np.array(tip)*scale).astype(int)),
                                   (0, 55, 255), cv2.MARKER_CROSS, 13, 1, cv2.LINE_AA)
            emit("preview", image=jpeg(canvas, 768), page=corners is not None, point=tip is not None)
            if not analyzing and not stop.is_set():
                analysis.start()
                analyzing = True
            if video:
                stop.wait(max(0, 1/30 - (time.monotonic() - now)))
    finally:
        done.set()
        with condition:
            condition.notify()
        if cap is not None:
            cap.release()
        if analysis.ident is not None:
            analysis.join()
