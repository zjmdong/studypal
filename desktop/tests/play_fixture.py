"""Play a known question into the room for a physical microphone and speaker smoke test."""
import sys
import wave

import numpy as np
import sounddevice as sd

with wave.open(sys.argv[1], "rb") as wav:
    pcm = np.frombuffer(wav.readframes(wav.getnframes()), dtype="<i2")
    sd.play(pcm, wav.getframerate(), blocking=True)
