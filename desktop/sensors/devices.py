"""Enumerate devices without initializing the CV or wake pipelines."""
import json
import sys
from pathlib import Path

import sounddevice as sd


def microphones():
    devices = {}
    host = sd.default.hostapi
    for index, info in enumerate(sd.query_devices()):
        if info["max_input_channels"] and info["hostapi"] == host:
            devices.setdefault(info["name"], index)
    return devices


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "cv_lab"))
    from cameras import list_cameras
    print(json.dumps(dict(camera=[item.label for item in list_cameras()], microphone=list(microphones()))))
