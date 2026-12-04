"""Make a repeatable pointed algebra sheet for the Windows replay smoke test."""
from pathlib import Path
import cv2
import numpy as np

root = Path(__file__).resolve().parents[2]
out = root / "local-data" / "tutor-test"
out.mkdir(parents=True, exist_ok=True)
frame = np.full((540, 800, 3), (45, 47, 50), dtype=np.uint8)
cv2.rectangle(frame, (44, 42), (749, 500), (241, 242, 244), -1)
for y, text in [(122, "Solve for x"), (222, "2x + 6 = 14"), (314, "2x = 8")]:
    cv2.putText(frame, text, (265, y), cv2.FONT_HERSHEY_SIMPLEX, 1.65, (27, 29, 32), 3, cv2.LINE_AA)
cv2.line(frame, (799, 326), (458, 325), (61, 86, 147), 22, cv2.LINE_AA)
video = cv2.VideoWriter(str(out / "sheet.avi"), cv2.VideoWriter_fourcc(*"MJPG"), 12, (800, 540))
if not video.isOpened():
    raise RuntimeError("Could not create replay video")
for _ in range(12):
    video.write(frame)
video.release()
