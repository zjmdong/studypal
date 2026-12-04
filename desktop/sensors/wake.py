"""Bilingual, on-device keyword spotting and endpointing at 16 kHz."""
from collections import deque
import hashlib
import io
from pathlib import Path
import re
import shutil
import tarfile
import tempfile
from urllib.request import urlopen
import wave

import numpy as np
import webrtcvad

ROOT = Path(__file__).resolve().parents[2]
NAME = "sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20"
MODEL = ROOT / "local-data" / "models" / NAME
SHA256 = "68447f4fbc67e70eee3a93961f36e81e98f47aef73ce7e7ca00885c6cd3616a6"
SUFFIX = "-epoch-13-avg-2-chunk-8-left-64"
WEIGHTS = [kind + SUFFIX + ".onnx" for kind in ("encoder", "decoder", "joiner")]
RATE, BLOCK = 16000, 320


def install():
    if all((MODEL / name).is_file() for name in [*WEIGHTS, "tokens.txt", "en.phone"]):
        return
    MODEL.mkdir(parents=True, exist_ok=True)
    url = f"https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/{NAME}.tar.bz2"
    with tempfile.TemporaryDirectory(dir=MODEL.parent) as tmp:
        archive = Path(tmp) / "weights.tar.bz2"
        with urlopen(url, timeout=90) as response, archive.open("wb") as out:
            shutil.copyfileobj(response, out)
        if hashlib.sha256(archive.read_bytes()).hexdigest() != SHA256:
            raise ValueError("唤醒模型校验失败")
        with tarfile.open(archive) as tar:
            for name in [*WEIGHTS, "tokens.txt", "en.phone"]:
                data = tar.extractfile(f"{NAME}/{name}")
                if data is None:
                    raise ValueError(f"唤醒模型缺少 {name}")
                stage = Path(tmp) / name
                stage.write_bytes(data.read())
                stage.replace(MODEL / name)


class WakeDetector:
    def __init__(self, chinese, english):
        from pypinyin import pinyin
        from pypinyin.contrib.tone_convert import to_finals_tone, to_initials
        import sherpa_onnx

        if not re.fullmatch(r"[\u4e00-\u9fff]{1,12}", chinese):
            raise ValueError("中文唤醒词需要 1 至 12 个汉字")
        if not re.fullmatch(r"[A-Za-z]+(?: [A-Za-z]+){0,4}", english) or len(english) > 48:
            raise ValueError("英文唤醒词需要 1 至 5 个英文单词")
        phones = dict(line.strip().split(" ", 1) for line in
                      (MODEL / "en.phone").read_text(encoding="utf8").splitlines() if line.strip())
        zh = []
        for syllable, in pinyin(chinese):
            zh += [p for p in (to_initials(syllable, strict=False),
                               to_finals_tone(syllable, strict=False)) if p]
        try:
            en = " ".join(phones[word.upper()] for word in english.split())
        except KeyError as err:
            raise ValueError(f"唤醒模型词典中没有 {err.args[0]}") from None
        tokens = {line.split()[0] for line in (MODEL / "tokens.txt").read_text(encoding="utf8").splitlines()}
        if not set(zh + en.split()) <= tokens:
            raise ValueError("该唤醒词含有模型无法识别的读音")
        with tempfile.TemporaryDirectory() as tmp:
            words = Path(tmp) / "keywords.txt"
            words.write_text(f"{' '.join(zh)} :2.5 #0.16 @zh\n{en} :3.2 #0.07 @en\n", encoding="utf8")
            self.model = sherpa_onnx.KeywordSpotter(
                tokens=str(MODEL / "tokens.txt"), keywords_file=str(words), num_threads=1,
                encoder=str(MODEL / WEIGHTS[0]), decoder=str(MODEL / WEIGHTS[1]),
                joiner=str(MODEL / WEIGHTS[2]), max_active_paths=8, num_trailing_blanks=1)
        self.reset()

    def feed(self, samples):
        # A quiet desk microphone and a close speaker need different input gain.
        # Both streams share model weights. The ASR clip always uses the raw samples.
        peak = max(float(np.max(np.abs(samples))), self.peak * .95, .025)
        self.peak = peak
        for stream, block in ((self.raw, samples), (self.boosted, samples * min(7., .65 / peak))):
            stream.accept_waveform(RATE, block)
            while self.model.is_ready(stream):
                self.model.decode_stream(stream)
                word = self.model.get_result(stream)
                if word:
                    self.reset()
                    return word
        return None

    def reset(self):
        self.raw = self.model.create_stream()
        self.boosted = self.model.create_stream()
        self.peak = .08



class Recorder:
    """One utterance, short pre-roll so a question can immediately follow a wake word."""
    def __init__(self):
        self.history = deque(maxlen=70)
        self.recording = None
        self.noise = .0015
        self.vad = webrtcvad.Vad(2)
        self.voiced_frames = deque(maxlen=3)
        self.follow_until = 0
        self.last_voice = None

    def arm(self, now, *, keyword=False):
        self.recording = list(self.history)
        self.started = now
        # Ignore the wake tail and the short feedback chime for endpointing only.
        # The pre-roll and all microphone samples remain in the ASR clip.
        self.question_after = now + .25 if keyword else now
        self.last_voice = None
        self.follow_until = 0

    def feed(self, block, now):
        self.history.append(block)
        energy = float(np.sqrt(np.mean(block ** 2)))
        # Give the VAD enough level for a soft question across the desk.
        # Keep the original samples for transcription.
        pcm = (np.clip(block * 2, -1, 1) * 32767).astype("<i2")
        speech = self.vad.is_speech(pcm.tobytes(), RATE)
        threshold = max(.0012, self.noise * .85) if self.recording is not None else max(.0017, self.noise * 1.55)
        voiced = speech and energy > threshold
        self.voiced_frames.append(voiced)
        if self.recording is None:
            if now < self.follow_until and voiced and sum(self.voiced_frames) >= 2:
                self.arm(now)
                self.last_voice = now
                return "listening", None
            if not speech:
                self.noise = .98 * self.noise + .02 * energy
            return None, None
        self.recording.append(block)
        if voiced and now >= self.question_after:
            self.last_voice = now
        if self.last_voice is None:
            if now - self.started < 6:
                return None, None
            self.recording = None
            return "empty", None
        # Leave enough room for the pause in “我还是不会，…”.
        if now - self.last_voice < .56 and now - self.started < 28:
            return None, None
        samples = (np.clip(np.concatenate(self.recording), -1, 1) * 32767).astype("<i2")
        self.recording = None
        out = io.BytesIO()
        with wave.open(out, "wb") as wav:
            wav.setparams((1, 2, RATE, 0, "NONE", ""))
            wav.writeframes(samples.tobytes())
        return "utterance", out.getvalue()


if __name__ == "__main__":
    install()
