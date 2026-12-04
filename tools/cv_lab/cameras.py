"""Camera descriptors shared by the workbench and desktop device picker."""
from dataclasses import dataclass
import os
import sys

# On this C920, the MSMF software path negotiates 1080p/30 without a long GPU startup.
# OpenCV reads some video settings during DLL initialization on Windows.
os.environ.setdefault("OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS", "0")
import cv2
from cv2_enumerate_cameras import enumerate_cameras


@dataclass
class Camera:
    label: str
    modes: list


def list_cameras():
    devices = {}
    backends = (cv2.CAP_MSMF, cv2.CAP_DSHOW) if sys.platform == "win32" else (cv2.CAP_ANY,)
    for backend in backends:
        for cam in enumerate_cameras(backend):
            # Windows exposes the same USB instance with different interface GUIDs.
            key = (cam.path or f"{cam.name}/{cam.index}").casefold().split("#{")[0]
            if key not in devices:
                label = cam.name
                used = {device.label for device in devices.values()}
                suffix = 2
                while label in used:
                    label = f"{cam.name} ({suffix})"
                    suffix += 1
                devices[key] = Camera(label, [])
            devices[key].modes.append((cam.index, cam.backend))
    return list(devices.values())


def open_camera(device):
    for index, backend in device.modes:
        cap = cv2.VideoCapture(index, backend)
        if cap.isOpened():
            cap.set(cv2.CAP_PROP_FRAME_WIDTH, 1920)
            cap.set(cv2.CAP_PROP_FRAME_HEIGHT, 1080)
            if backend == cv2.CAP_DSHOW:
                cap.set(cv2.CAP_PROP_FOURCC, cv2.VideoWriter_fourcc(*"MJPG"))
            cap.set(cv2.CAP_PROP_FPS, 30)
            ok, first = cap.read()
            if ok:
                return cap, first
        cap.release()
    raise RuntimeError(f"无法读取 {device.label}，请检查连接或其他应用是否独占摄像头。")


def open_source(args, devices):
    if args.video:
        cap = cv2.VideoCapture(str(args.video))
        if cap.isOpened():
            return cap, args.video.name, None
        cap.release()
        raise RuntimeError(f"无法打开回放文件 {args.video}")
    query = args.camera or "C920"
    if query.isdecimal():
        index = int(query)
        device = next((d for d in devices if d.modes[0][0] == index),
                      Camera(f"Camera {index}", [(index, cv2.CAP_ANY)]))
    else:
        device = next((d for d in devices if query.casefold() in d.label.casefold()), None)
        if device is None and args.camera is None and devices:
            device = devices[0]
        if device is None:
            raise RuntimeError(f"找不到摄像头 {query}")
    cap, first = open_camera(device)
    return cap, device.label, first
