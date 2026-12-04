"""Replay the same bilingual fixtures at different speeds, levels and noise floors."""
from pathlib import Path
import sys
import wave
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sensors"))
from wake import WakeDetector, RATE, BLOCK, ROOT

def score():
    detector = WakeDetector("小派", "Hey Pal")
    for name in ("zh", "en", "quiet", "follow"):
        hits = []
        for speed in (.85, 1, 1.16):
            for gain, noise in ((1, 0), (.1, .001), (.035, .0008), (.16, .005)):
                with wave.open(str(ROOT / "local-data/tutor-test" / (name + ".wav"))) as f:
                    voice = np.frombuffer(f.readframes(f.getnframes()), "<i2") / 32768.
                paced = np.interp(np.arange(0, len(voice), speed), np.arange(len(voice)), voice)
                clip = np.pad(paced * gain, RATE)
                clip += np.random.default_rng(42).normal(0, noise, clip.size)
                detector.reset()
                words = [word for i in range(0, len(clip) - BLOCK, BLOCK)
                         if (word := detector.feed(clip[i:i+BLOCK].astype("float32")))]
                hits.append(words)
        target = [name] if name in ("zh", "en") else []
        count = sum(words == target for words in hits)
        print(name, count, "/", len(hits), flush=True)
        assert count == len(hits), f"{name} replay changed: {hits}"

if __name__ == "__main__":
    score()
