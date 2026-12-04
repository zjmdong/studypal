"""Camera descriptors shared by the workbench and desktop device picker."""
from dataclasses import dataclass
import sys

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
