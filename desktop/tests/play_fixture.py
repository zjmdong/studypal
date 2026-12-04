"""Play a known question into the room for a physical microphone and speaker smoke test."""
import sys
import wave

import numpy as np
import sounddevice as sd

with wave.open(sys.argv[1], "rb") as wav:
    pcm = np.frombuffer(wav.readframes(wav.getnframes()), dtype="<i2")
    # Make quiet syllables of the synthesized speaker audible across the room.
    # This only affects the injected test voice; system and tutor volumes are untouched.
    voice = .9 * np.tanh(2.8 * pcm.astype("float32") / 32768)
    sd.play(voice, wav.getframerate(), blocking=True)
