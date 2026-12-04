"""StudyPal computer vision workbench. Run this file to start the live viewer."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import sys
import time

# On this C920, the MSMF software path negotiates 1080p/30 without a long GPU startup.
# OpenCV reads some video settings during DLL initialization on Windows.
os.environ.setdefault("OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS", "0")
import cv2
from cv2_enumerate_cameras import enumerate_cameras

from models import DocumentProposals, ROOT
from pointing import Hands
from workflow import Workflow, save_capture


def open_source(args):
    if args.video:
        cap = cv2.VideoCapture(str(args.video))
        if cap.isOpened():
            return cap, args.video.name, None
        cap.release()
        raise RuntimeError(f"无法打开回放文件 {args.video}")

    if args.camera.isdecimal():
        devices = [(int(args.camera), cv2.CAP_ANY, f"Camera {args.camera}")]
    else:
        devices = []
        backends = (cv2.CAP_MSMF, cv2.CAP_DSHOW) if sys.platform == "win32" else (cv2.CAP_ANY,)
        for backend in backends:
            for cam in enumerate_cameras(backend):
                if args.camera.casefold() in cam.name.casefold():
                    devices.append((cam.index, cam.backend, cam.name))
    for index, backend, name in devices:
        cap = cv2.VideoCapture(index, backend)
        if cap.isOpened():
            cap.set(cv2.CAP_PROP_FRAME_WIDTH, 1920)
            cap.set(cv2.CAP_PROP_FRAME_HEIGHT, 1080)
            if backend == cv2.CAP_DSHOW:
                cap.set(cv2.CAP_PROP_FOURCC, cv2.VideoWriter_fourcc(*"MJPG"))
            cap.set(cv2.CAP_PROP_FPS, 30)
            ok, first = cap.read()
            if ok:
                return cap, name, first
        cap.release()
    raise RuntimeError(f"无法读取 {args.camera}，请检查连接或其他应用是否独占摄像头。")


def run(args):
    cv2.setNumThreads(4)
    with ExitStack() as stack:
        model = None if args.opencv_only else DocumentProposals()
        hands = Hands()
        stack.callback(hands.close)
        flow = Workflow(hands, model, tuple(args.roi), args.rotate, args.radius)
        cap, source, first = open_source(args)
        stack.callback(cap.release)
        nominal_fps = cap.get(cv2.CAP_PROP_FPS) or 30
        window = root = None
        if not args.headless:
            import tkinter as tk
            from view import LabWindow
            root = tk.Tk()
            stack.callback(root.destroy)
            window = LabWindow(root, source, flow, args.output)

        stats = dict(source=source, frames=0, page_frames=0, hand_frames=0, target_frames=0, captures=0)
        if first is not None:
            stats["resolution"] = list(first.shape[1::-1])
        started = last_tick = time.monotonic()
        rate = 0

        def step():
            nonlocal first, last_tick, rate
            if first is not None:
                frame, first = first, None
            else:
                ok, frame = cap.read()
                if not ok:
                    if args.video and stats["frames"]:
                        return False
                    raise RuntimeError("采集失败，摄像头断开或输入没有有效画面。")
            now = time.monotonic()
            stamp = now-started
            if args.video:
                stamp = cap.get(cv2.CAP_PROP_POS_MSEC)/1000
                if stamp <= 0:
                    stamp = stats["frames"]/nominal_fps
            obs = flow.process(frame, stamp)
            saved = None
            if obs.capture:
                saved = save_capture(args.output, obs, stamp, source)
                stats["captures"] += 1
                print(f"Saved {saved}", flush=True)
            stats["frames"] += 1
            stats["page_frames"] += int(obs.page is not None)
            stats["hand_frames"] += int(bool(obs.hands))
            stats["target_frames"] += int(obs.target is not None)
            stats["resolution"] = list(frame.shape[1::-1])
            if window:
                end = time.monotonic()
                instant = 1/max(.001, end-last_tick)
                rate = .85*rate + .15*instant if rate else instant
                last_tick = end
                window.update(obs, rate, saved)
            return not args.frames or stats["frames"] < args.frames

        if root:
            # Tk catches callback exceptions by default. Propagate them after releasing devices.
            errors = []
            def tick():
                try:
                    more = step()
                except Exception as exc:
                    errors.append(exc)
                    more = False
                if more:
                    # Pace file playback by source time. A webcam already provides a clock.
                    delay = (stats["frames"]/nominal_fps - (time.monotonic()-started)) if args.video else 0
                    root.after(max(1, round(1000*delay)), tick)
                else:
                    root.quit()
            root.protocol("WM_DELETE_WINDOW", root.quit)
            root.after(1, tick)
            root.mainloop()
            if errors:
                raise errors[0]
        else:
            while step():
                pass
        stats["processing_fps"] = round(stats["frames"]/max(.001, time.monotonic()-started), 1)
        print(json.dumps(stats, ensure_ascii=False), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--camera", default="C920", help="device name substring or numeric index")
    parser.add_argument("--video", type=Path, help="replay a local video through the same pipeline")
    parser.add_argument("--headless", action="store_true", help="process without the desktop viewer")
    parser.add_argument("--frames", type=int, help="exit after this many frames")
    parser.add_argument("--opencv-only", action="store_true", help="skip YOLO document proposals")
    parser.add_argument("--roi", type=int, nargs=2, default=(320, 192), metavar=("WIDTH", "HEIGHT"))
    parser.add_argument("--rotate", type=int, choices=(0, 90, 180, 270), default=90,
                        help="clockwise page rotation (the current C920 is mounted sideways)")
    parser.add_argument("--radius", type=float, default=12, help="dwell tolerance in rectified pixels")
    parser.add_argument("--output", type=Path, default=ROOT / "local-data/captures")
    args = parser.parse_args()
    if min(args.roi) < 1 or args.radius <= 0 or (args.frames is not None and args.frames < 1):
        parser.error("ROI dimensions, radius and frame limit must be positive")
    run(args)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(str(error))
