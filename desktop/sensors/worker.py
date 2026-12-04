"""Line-delimited JSON bridge for the Rust host. EOF on stdin releases both devices."""
import argparse
import base64
import json
from pathlib import Path
import queue
import sys
import threading
import time
import wave

import numpy as np
import sounddevice as sd
from wake import BLOCK, RATE, Recorder, WakeDetector
from vision import Scenes, camera_loop

output_lock = threading.Lock()


def emit(kind, **fields):
    with output_lock:
        print(json.dumps(dict(kind=kind, **fields), ensure_ascii=True, separators=(",", ":")), flush=True)


def read_commands(commands, stop):
    try:
        for line in sys.stdin:
            commands.put(line.strip())
    finally:
        stop.set()

def read_clip(path, leading_seconds):
    with wave.open(str(path), "rb") as wav:
        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) != (RATE, 1, 2):
            raise ValueError("回放需要 16 kHz 单声道 PCM16 WAV")
        samples = np.frombuffer(wav.readframes(wav.getnframes()), dtype="<i2").astype("float32") / 32768
    return np.pad(samples, (int(RATE * leading_seconds), RATE * 2))


def run(args):
    detector = WakeDetector(args.zh, args.en)
    recorder, scenes = Recorder(), Scenes()
    commands, audio = queue.SimpleQueue(), queue.Queue(maxsize=150)
    stop = threading.Event()

    def camera():
        try:
            camera_loop(scenes, emit, stop, args.video, args.rotation)
        except Exception as exc:
            emit("camera_error", message=str(exc))

    def callback(samples, frames, timing, status):
        try:
            audio.put_nowait((time.monotonic(), samples[:, 0].copy()))
        except queue.Full:
            pass

    threading.Thread(target=read_commands, args=(commands, stop), daemon=True).start()
    cam = threading.Thread(target=camera, daemon=True)
    cam.start()
    stream = None
    try:
        if args.wav:
            samples = read_clip(args.wav, 2)
            follow_clip = read_clip(args.follow_wav, .25) if args.follow_wav else None
            offset = 0
            name = args.wav.name
        else:
            stream = sd.InputStream(samplerate=RATE, channels=1, dtype="float32", blocksize=BLOCK,
                                    callback=callback)
            stream.start()
            name = sd.query_devices(stream.device)["name"]
        emit("ready", name=name)
        next_audio = time.monotonic()
        while not stop.is_set():
            if args.wav:
                block = samples[offset:offset + BLOCK]
                if block.size != BLOCK:
                    block = np.zeros(BLOCK, dtype="float32")
                offset += BLOCK
                next_audio += BLOCK / RATE
                stop.wait(max(0, next_audio - time.monotonic()))
                now = time.monotonic()
            else:
                try:
                    now, block = audio.get(timeout=.3)
                except queue.Empty:
                    continue
            while not commands.empty():
                command = commands.get()
                if command == "ask":
                    recorder.arm(now)
                    detector.reset()
                    emit("listening", wake="manual")
                elif command == "follow":
                    recorder.follow_until = now + 7
                    if args.wav and follow_clip is not None:
                        samples, offset, follow_clip = follow_clip, 0, None
                elif command == "idle":
                    recorder.follow_until = 0
            if recorder.recording is None:
                word = detector.feed(block)
                if word:
                    recorder.arm(now)
                    emit("listening", wake=word)
            action, data = recorder.feed(block, now)
            if action == "utterance":
                scene = scenes.select(recorder.started, now)
                emit(action, wav=base64.b64encode(data).decode("ascii"), scene=scene,
                     endpoint_ms=round(1000 * (now - recorder.last_voice)))
                detector.reset()
            elif action:
                emit(action, wake="follow")
    finally:
        stop.set()
        if stream:
            stream.close()
        cam.join(timeout=2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--zh", default="小派")
    parser.add_argument("--en", default="Hey Pal")
    parser.add_argument("--wav", type=Path)
    parser.add_argument("--follow-wav", type=Path)
    parser.add_argument("--video", type=Path)
    parser.add_argument("--rotation", type=int, choices=[0, 90, 180, 270], default=90)
    try:
        run(parser.parse_args())
    except Exception as error:
        emit("error", message=str(error))
        sys.exit(1)
