"""StudyPal computer vision workbench. Run this file to start the live viewer."""
import argparse
from contextlib import ExitStack
import json
from pathlib import Path
import sys
import time

from cameras import list_cameras, open_camera, open_source
import cv2

from models import DocumentProposals, ROOT
from pointing import Hands
from workflow import Workflow, save_capture


def run(args):
    cv2.setNumThreads(4)
    with ExitStack() as stack:
        model = None if args.opencv_only else DocumentProposals()
        hands = Hands()
        stack.callback(hands.close)
        flow = Workflow(hands, model, args.roi, args.rotate, args.radius)
        devices = [] if args.video else list_cameras()
        cap, source, first = open_source(args, devices)
        stack.callback(lambda: cap.release())
        nominal_fps = cap.get(cv2.CAP_PROP_FPS) or 30
        window = root = None
        if not args.headless:
            import tkinter as tk
            from view import LabWindow
            root = tk.Tk()
            stack.callback(root.destroy)
            def switch_camera(label):
                nonlocal cap, source, first, flow, rate, last_tick
                device = next(d for d in devices if d.label == label)
                replacement, image = open_camera(device)
                cap.release()
                cap, source, first = replacement, device.label, image
                hands.model.reset()
                flow = Workflow(hands, model, args.roi, flow.rotation, args.radius)
                stats["source"] = source
                rate, last_tick = 0, time.monotonic()
                return flow

            window = LabWindow(root, source, flow, args.output, [d.label for d in devices], switch_camera)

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
            automatic = window.automatic if window else args.auto_capture
            obs = flow.process(frame, stamp, auto_capture=automatic)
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
    parser.add_argument("--camera", help="device name substring or numeric index (prefers C920)")
    parser.add_argument("--video", type=Path, help="replay a local video through the same pipeline")
    parser.add_argument("--headless", action="store_true", help="process without the desktop viewer")
    parser.add_argument("--auto-capture", action="store_true", help="enable dwell capture in headless mode")
    parser.add_argument("--frames", type=int, help="exit after this many frames")
    parser.add_argument("--opencv-only", action="store_true", help="skip YOLO document proposals")
    parser.add_argument("--roi", type=int, nargs=2, metavar=("WIDTH", "HEIGHT"),
                        help="override default square of 44%% of the rectified page's short side")
    parser.add_argument("--rotate", type=int, choices=(0, 90, 180, 270), default=90,
                        help="clockwise page rotation (the current C920 is mounted sideways)")
    parser.add_argument("--radius", type=float, default=12, help="dwell tolerance in rectified pixels")
    parser.add_argument("--output", type=Path, default=ROOT / "local-data/captures")
    args = parser.parse_args()
    if (args.roi and min(args.roi) < 1) or args.radius <= 0 or (args.frames is not None and args.frames < 1):
        parser.error("ROI dimensions, radius and frame limit must be positive")
    run(args)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(str(error))
