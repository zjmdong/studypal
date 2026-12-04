"""Pinned, local YOLO11 document proposals. MediaPipe ships its own hand weights."""
import hashlib
from pathlib import Path
import tempfile
from urllib.request import urlopen
import shutil

import cv2
import numpy as np
import onnxruntime as ort

ROOT = Path(__file__).resolve().parents[2]
MODEL = ROOT / "local-data/models/yolo_doc_v1.onnx"
URL = ("https://huggingface.co/7rplus/pagescan-weights/resolve/"
       "045db66468235bebc541a2ba3b78d201e3ec6252/yolo_doc_v1.onnx")
DIGEST = "ff0764cfadd1b69c9eabb9a60b99e0e78532e73299b220ae10b7f5f1fcee5083"


def checked_model():
    if MODEL.exists() and hashlib.sha256(MODEL.read_bytes()).hexdigest() == DIGEST:
        return MODEL
    MODEL.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=MODEL.parent, delete=False) as tmp:
        path = Path(tmp.name)
    try:
        with urlopen(URL, timeout=45) as source, path.open("wb") as target:
            shutil.copyfileobj(source, target)
        if hashlib.sha256(path.read_bytes()).hexdigest() != DIGEST:
            raise ValueError("YOLO weight checksum mismatch")
        path.replace(MODEL)
    finally:
        path.unlink(missing_ok=True)
    return MODEL


class DocumentProposals:
    def __init__(self):
        options = ort.SessionOptions()
        options.intra_op_num_threads = 4
        self.session = ort.InferenceSession(str(checked_model()), options,
                                            providers=["CPUExecutionProvider"])

    def detect(self, frame):
        h, w = frame.shape[:2]
        side = 960
        scale = side / max(w, h)
        sw, sh = round(w * scale), round(h * scale)
        x, y = (side - sw) // 2, (side - sh) // 2
        canvas = np.full((side, side, 3), 114, np.uint8)
        canvas[y:y+sh, x:x+sw] = cv2.resize(frame, (sw, sh))
        tensor = cv2.dnn.blobFromImage(canvas, 1/255, swapRB=True)
        predictions = self.session.run(None, {"images": tensor})[0][0].T
        hits = predictions[predictions[:, 4] >= 0.28]
        if len(hits) == 0:
            return []
        boxes = hits[:, :4].copy()
        boxes[:, :2] -= boxes[:, 2:] / 2
        boxes[:, :2] -= (x, y)
        boxes /= scale
        keep = cv2.dnn.NMSBoxes(boxes.tolist(), hits[:, 4].tolist(), 0.27, 0.45)
        return [(boxes[i], float(hits[i, 4])) for i in np.asarray(keep).ravel()]


if __name__ == "__main__":
    print(checked_model())
