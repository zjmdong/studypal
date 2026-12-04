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


def open_microphone(device, callback):
    import sounddevice as sd

    for latency in ("low", "high"):
        stream = None
        try:
            stream = sd.InputStream(device=device, samplerate=RATE, channels=1, latency=latency,
                                    dtype="float32", blocksize=BLOCK, callback=callback)
            stream.start()
            return stream
        except sd.PortAudioError:
            if stream is not None:
                stream.close()
            if latency == "high":
                raise


def run(args):
    commands, audio = queue.Queue(), queue.Queue(maxsize=150)
    stop = threading.Event()
    detector = None
    recorder = Recorder()
    stream = cam = None
    cam_stop = threading.Event()
    scenes = Scenes()
    sample = mic_on = False
    samples = follow_clip = None
    offset = 0
    next_audio = next_meter = 0

    def camera(enabled, selected=""):
        nonlocal cam, cam_stop, scenes, sample
        cam_stop.set()
        if cam:
            cam.join()
        cam, scenes, sample = None, Scenes(), False
        if not enabled:
            emit("camera_off")
            return
        cam_stop = threading.Event()
        def capture():
            try:
                camera_loop(scenes, emit, cam_stop, args.video, args.rotation, selected)
            except Exception as exc:
                emit("camera_error", message=str(exc))
        cam = threading.Thread(target=capture, daemon=True)
        cam.start()

    def callback(data, frames, timing, status):
        try:
            audio.put_nowait((time.monotonic(), data[:, 0].copy()))
        except queue.Full:
            pass

    def microphone(enabled, selected=""):
        nonlocal stream, detector, recorder, mic_on, samples, follow_clip, next_audio, offset
        if stream:
            stream.close()
        mic_on, stream, recorder = False, None, Recorder()
        while not audio.empty():
            audio.get_nowait()
        if not enabled:
            emit("mic_off")
            return
        try:
            detector = WakeDetector(args.zh, args.en) if detector is None else detector
            detector.reset()
            if args.wav:
                samples = read_clip(args.wav, 2)
                follow_clip = read_clip(args.follow_wav, .25) if args.follow_wav else None
                offset, next_audio, name = 0, time.monotonic(), args.wav.name
            else:
                import sounddevice as sd
                from devices import microphones

                devices = microphones()
                if selected and selected not in devices:
                    raise ValueError("找不到所选麦克风")
                stream = open_microphone(devices.get(selected), callback)
                name = sd.query_devices(stream.device)["name"]
            mic_on = True
            emit("ready", name=name, input_latency_ms=round(stream.latency * 1000) if stream else None)
        except Exception as exc:
            if stream:
                stream.close()
            stream = None
            emit("mic_error", message=str(exc))

    def scene(start, now):
        result = scenes.select(start, now)
        if sample:
            result["example"] = True
        return result

    threading.Thread(target=read_commands, args=(commands, stop), daemon=True).start()
    try:
        camera(not args.camera_off, args.camera)
        microphone(not args.mic_off, args.microphone)
        while not stop.is_set():
            while not commands.empty():
                raw = commands.get()
                msg = json.loads(raw) if raw.startswith("{") else {"action":raw}
                command, value = msg["action"], msg.get("value","")
                now = time.monotonic()
                if command == "ask" and mic_on:
                    recorder.arm(now)
                    detector.reset()
                    emit("listening", wake="manual")
                elif command == "follow" and mic_on:
                    recorder.follow_until = now + 7
                    if args.wav and follow_clip is not None:
                        samples, offset, follow_clip = follow_clip, 0, None
                elif command == "idle":
                    recorder.follow_until = 0
                elif command in ("camera_off","camera_on","example"):
                    camera(command == "camera_on", value)
                    sample = command == "example"
                    if sample:
                        emit("example")
                elif command in ("mic_off","mic_on"):
                    microphone(command == "mic_on", value)
                elif command == "text" and value.strip():
                    recorder = Recorder()
                    if detector:
                        detector.reset()
                    emit("typed", text=value[:5000], scene=scene(now, now))
            if not mic_on:
                stop.wait(.04)
                continue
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
                    now, block = audio.get(timeout=.1)
                except queue.Empty:
                    continue
            if now >= next_meter:
                emit("meter", level=min(1., float(np.sqrt(np.mean(block ** 2))) * 5))
                next_meter = now + (.04 if recorder.recording is not None else .12)
            if recorder.recording is None:
                word = detector.feed(block)
                if word:
                    recorder.arm(now, keyword=True)
                    emit("listening", wake=word)
            action, data = recorder.feed(block, now)
            if action == "utterance":
                emit(action, wav=base64.b64encode(data).decode("ascii"), scene=scene(recorder.started, now),
                     endpoint_ms=round(1000 * (now - recorder.last_voice)))
                detector.reset()
            elif action:
                emit(action, wake="follow")
    finally:
        stop.set()
        cam_stop.set()
        if stream:
            stream.close()
        if cam:
            cam.join(timeout=2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--camera", default="")
    parser.add_argument("--microphone", default="")
    parser.add_argument("--camera-off", action="store_true")
    parser.add_argument("--mic-off", action="store_true")
    parser.add_argument("--zh", default="小派")
    parser.add_argument("--en", default="Hey Pal")
    parser.add_argument("--wav", type=Path)
    parser.add_argument("--follow-wav", type=Path)
    parser.add_argument("--video", type=Path)
    parser.add_argument("--rotation", type=int, choices=[0, 90, 180, 270], default=90)
    try:
        args = parser.parse_args()
        run(args)
    except Exception as error:
        emit("error", message=str(error))
        sys.exit(1)
