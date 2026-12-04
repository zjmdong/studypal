import io
from pathlib import Path
import sys
import unittest
import wave
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sensors"))
from wake import BLOCK, RATE, ROOT, Recorder, WakeDetector
from vision import Scenes
from worker import read_clip


class SensorTests(unittest.TestCase):
    def test_bilingual_wakes_and_negative_control(self):
        detector = WakeDetector("小派", "Hey Pal")
        for name in ("zh", "en", "quiet"):
            with self.subTest(name=name):
                detector.reset()
                recorder = Recorder()
                clip = read_clip(ROOT / "local-data/tutor-test" / (name + ".wav"), 1)
                wakes, clips = [], []
                for i in range(0, clip.size - BLOCK, BLOCK):
                    block, now = clip[i:i + BLOCK], 1 + i / RATE
                    if recorder.recording is None:
                        word = detector.feed(block)
                        if word:
                            wakes.append(word)
                            recorder.arm(now, keyword=True)
                    event, data = recorder.feed(block, now)
                    if event == "utterance":
                        with wave.open(io.BytesIO(data), "rb") as wav:
                            self.assertEqual((wav.getframerate(), wav.getnchannels(), wav.getsampwidth()), (RATE, 1, 2))
                            clips.append(wav.getnframes())
                self.assertEqual(wakes, [] if name == "quiet" else [name])
                self.assertEqual(len(clips), len(wakes))
                if clips:
                    self.assertGreater(clips[0], 2 * RATE)

    def test_custom_words_and_silent_timeout(self):
        detector = WakeDetector("阿墨", "Hello Friend")
        self.assertIsNone(detector.feed(np.zeros(BLOCK, dtype="float32")))
        with self.assertRaises(ValueError):
            WakeDetector("阿墨", "NoSuchLexiconEntry")
        recorder = Recorder()
        recorder.arm(5)
        self.assertEqual(recorder.feed(np.zeros(BLOCK, dtype="float32"), 12)[0], "empty")

    def test_wake_chime_does_not_end_question_window(self):
        recorder = Recorder()
        recorder.arm(0, keyword=True)
        for i in range(80):
            t = np.arange(BLOCK) / RATE
            block = (.08 * np.sin(2*np.pi*880*t) if i < 6 else np.zeros(BLOCK)).astype("float32")
            event, _ = recorder.feed(block, i*BLOCK/RATE)
            self.assertIsNone(event)
        self.assertIsNotNone(recorder.recording)

    def test_followup_keeps_speech_after_a_comma(self):
        recorder = Recorder()
        recorder.follow_until = 7
        clip = read_clip(ROOT / "local-data/tutor-test/follow.wav", .25)
        events = []
        for i in range(0, len(clip) - BLOCK, BLOCK):
            event, _ = recorder.feed(clip[i:i + BLOCK], i / RATE)
            if event:
                events.append(event)
        self.assertEqual(events, ["listening", "utterance"])
        self.assertGreater(recorder.last_voice, len(clip) / RATE - 3)

    def test_point_removed_before_sentence_ends(self):
        scenes = Scenes()
        scenes.page_id, scenes.seen = 1, 15
        scenes.frames.extend([(11,dict(page="marked",roi="crop")),(15,dict(page="plain",roi=None))])
        self.assertEqual(scenes.select(12,15)["roi"], "crop")
        self.assertIsNone(scenes.select(15,15)["roi"])
        self.assertIsNone(scenes.select(12,17)["page"])


if __name__ == "__main__":
    unittest.main()
