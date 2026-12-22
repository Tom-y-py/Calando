#!/usr/bin/env python3
"""Measure the engine spike against the criteria in docs/exploration.md.

Needs: the release build of spikes/engine, the test sounds, numpy, ffmpeg,
and a running PipeWire. Plays into two temporary virtual outputs, so nothing
is heard; the default output is restored afterwards.

    python3 tools/engine-check.py [--engine gst|sym|both] [--only NAME,...]
"""

import argparse
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
SOUNDS = ROOT / "test-data" / "sounds"
PLAYER = ROOT / "spikes" / "engine" / "target" / "release" / "spike-play"
RESULTS = ROOT / "test-data" / "engine-results.json"
RATE = 48000
SINK_A = "calando_test_a"
SINK_B = "calando_test_b"
CHECKS = ["formats", "unchanged", "gapless", "seek", "switch", "resources"]
ENCODINGS = ["flac", "wav", "mp3-cbr320", "mp3-vbr-v2", "aac", "alac", "vorbis", "opus"]


def pactl(*args):
    return subprocess.run(["pactl", *args], check=True, capture_output=True, text=True).stdout.strip()


class VirtualOutputs:
    def __enter__(self):
        self.default = pactl("get-default-sink")
        self.modules = []
        for name in (SINK_A, SINK_B):
            self.modules.append(pactl(
                "load-module", "module-null-sink", f"sink_name={name}",
                "rate=48000", "channels=2", "format=float32le"))
            pactl("set-sink-volume", name, "100%")
        time.sleep(0.5)
        pactl("set-default-sink", SINK_A)
        return self

    def __exit__(self, *exc):
        pactl("set-default-sink", self.default)
        for module in self.modules:
            pactl("unload-module", module)


class Recorder:
    def __init__(self, target):
        self.file = tempfile.NamedTemporaryFile(suffix=".raw", delete=False)
        # In raw mode pw-record writes to standard output, whatever file is named.
        self.proc = subprocess.Popen(
            ["pw-record", "--raw", "--format", "f32", "--rate", str(RATE), "--channels", "2",
             "-P", "{ stream.capture.sink=true }", "--target", target, "-"],
            stdout=self.file, stderr=subprocess.DEVNULL)

    def stop(self):
        self.proc.send_signal(signal.SIGINT)
        self.proc.wait(timeout=5)
        audio = np.fromfile(self.file.name, dtype="<f4").reshape(-1, 2)
        os.unlink(self.file.name)
        return audio


class Player:
    def __init__(self, engine, files, seek=None):
        args = [str(PLAYER), "--engine", engine]
        if seek is not None:
            args += ["--seek", f"{seek:.3f}"]
        self.out = tempfile.TemporaryFile(mode="w+")
        self.proc = subprocess.Popen(args + [str(f) for f in files], stdin=subprocess.PIPE,
                                     stdout=self.out, stderr=subprocess.STDOUT, text=True)

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            self.proc.wait(timeout=5)
        self.out.seek(0)
        return self.out.read()


def capture(engine, files, seconds, seek=None):
    recorder = Recorder(SINK_A)
    time.sleep(0.5)
    player = Player(engine, files, seek)
    time.sleep(seconds)
    output = player.stop()
    time.sleep(0.3)
    return recorder.stop(), output


def decode(path, rate=None, fmt="f32le"):
    """Decode with ffmpeg to interleaved stereo; resample (soxr) if rate is given."""
    args = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-i", str(path)]
    if rate:
        args += ["-af", f"aresample={rate}:resampler=soxr:precision=28"]
    codec = {"f32le": "pcm_f32le", "s16le": "pcm_s16le", "s32le": "pcm_s32le"}[fmt]
    raw = subprocess.run(args + ["-f", fmt, "-c:a", codec, "-ac", "2", "-"],
                         check=True, capture_output=True).stdout
    dtype = {"f32le": "<f4", "s16le": "<i2", "s32le": "<i4"}[fmt]
    return np.frombuffer(raw, dtype=dtype).reshape(-1, 2)


def first_sound(audio, threshold=1e-4):
    loud = np.nonzero(np.abs(audio).max(axis=1) > threshold)[0]
    return int(loud[0]) if len(loud) else None


def last_sound(audio, threshold=1e-4):
    loud = np.nonzero(np.abs(audio).max(axis=1) > threshold)[0]
    return int(loud[-1]) if len(loud) else None


# Measurements start this long after the sound begins, so a hiccup while the
# stream starts up is reported separately instead of failing every check.
SETTLE = RATE


def find_lag(segment, ref, lo=0, hi=None):
    """Index in ref (searching ref[lo:hi]) where segment fits best, and how well (0..1)."""
    hi = len(ref) if hi is None else min(hi, len(ref))
    lo = max(lo, 0)
    a = segment[:, 0].astype(np.float64)
    b = ref[lo:hi, 0].astype(np.float64)
    n = 1 << int(np.ceil(np.log2(len(a) + len(b))))
    corr = np.fft.irfft(np.fft.rfft(b, n) * np.conj(np.fft.rfft(a, n)), n)[: len(b) - len(a) + 1]
    best = int(np.argmax(corr))
    window = b[best:best + len(a)]
    score = float(np.dot(a, window) / (np.linalg.norm(a) * np.linalg.norm(window) + 1e-12))
    return lo + best, score


def failed(output):
    return any(line.startswith("error") for line in output.splitlines())


def noise_file(enc):
    rate = 48000 if enc == "opus" else 44100
    ext = {"mp3-cbr320": "mp3", "mp3-vbr-v2": "mp3", "aac": "m4a", "alac": "m4a",
           "vorbis": "ogg"}.get(enc, enc)
    label = "" if enc == ext else f"-{enc}"
    return rate, SOUNDS / "seek" / f"noise-{rate}-16{label}.{ext}"


def check_formats(engine):
    results = []
    for enc in ENCODINGS:
        rate, path = noise_file(enc)
        audio, output = capture(engine, [path], 4)
        start = first_sound(audio)
        score, startup_jump = 0.0, None
        if start is not None and len(audio) > start + SETTLE + RATE // 2:
            # Compare with ffmpeg's decode of the same file, so codec loss doesn't count.
            ref = decode(path, RATE)
            a = start + SETTLE
            lag, score = find_lag(audio[a:a + RATE // 2], ref, 0, 4 * RATE)
            early, _ = find_lag(audio[start + 2400:start + 2400 + 4800], ref, 0, 4 * RATE)
            startup_jump = (lag - a) - (early - (start + 2400))
        ok = score >= 0.9 and not failed(output)
        results.append({"file": path.name, "pass": ok, "match": round(score, 4),
                        "startup_jump_samples": startup_jump})
    return results


def check_unchanged(engine):
    results = []
    for bits in (16, 24):
        fmt, scale = ("s16le", 2.0 ** 15) if bits == 16 else ("s32le", 2.0 ** 31)
        master = decode(SOUNDS / "masters" / f"noise-48000-{bits}.wav", fmt=fmt)
        expected = (master.astype(np.float64) / scale).astype(np.float32)
        for ext in ("flac", "wav"):
            path = SOUNDS / "seek" / f"noise-48000-{bits}.{ext}"
            audio, output = capture(engine, [path], 6)
            start = first_sound(audio)
            entry = {"file": path.name, "pass": False}
            if start is not None:
                a, end = start + SETTLE, last_sound(audio) - 4800
                lag, _ = find_lag(audio[a:a + RATE // 2], expected)
                offset = lag - a
                n = min(end - a, len(expected) - (a + offset))
                rec, ref = audio[a:a + n], expected[a + offset:a + offset + n]
                # Compare in units of the source's smallest step, rounded.
                diff_steps = np.abs(rec.astype(np.float64) - ref) * (2.0 ** (bits - 1))
                entry.update({
                    "pass": bool(n > RATE * 3 and np.array_equal(rec, ref) and not failed(output)),
                    "samples_compared": int(n * 2),
                    "samples_different": int(np.count_nonzero(rec != ref)),
                    "max_difference_in_steps": float(diff_steps.max()) if n > 0 else None,
                })
            results.append(entry)
    return results


def boundary_check(audio, ref, ref_boundary, tolerance=0):
    """Line the recording up with the source before and after a track boundary.

    Gapless means the same alignment on both sides (shift 0) and no silence.
    Opus gets a tolerance of 1: it always runs at 48 kHz, so cut points made
    at 44.1 kHz can land one sample off in the file itself.
    """
    start = first_sound(audio)
    if start is None:
        return {"pass": False, "reason": "silence"}
    seg = int(0.3 * RATE)
    a0 = start + int(0.8 * RATE)
    lag1, s1 = find_lag(audio[a0:a0 + seg], ref, ref_boundary - 3 * RATE, ref_boundary)
    offset1 = lag1 - a0
    rec_boundary = ref_boundary - offset1
    a1 = rec_boundary + int(0.05 * RATE)
    if a1 + seg > len(audio):
        return {"pass": False, "reason": "recording ended before the boundary"}
    lag2, s2 = find_lag(audio[a1:a1 + seg], ref, ref_boundary - RATE // 2, ref_boundary + RATE)
    shift = (lag2 - a1) - offset1
    around = audio[rec_boundary - 4800:rec_boundary + 4800, 0]
    rms = np.sqrt(np.mean(around.reshape(-1, RATE // 1000) ** 2, axis=1))
    quiet = bool(rms.min() < 0.05)
    ok = abs(shift) <= tolerance and not quiet and min(s1, s2) > 0.8
    return {"pass": bool(ok), "shift_samples": int(shift), "silence": quiet,
            "match": round(min(s1, s2), 4)}


def check_gapless(engine):
    manifest = json.loads((SOUNDS / "manifest.json").read_text())
    ref = decode(SOUNDS / "masters" / "sweep-44100-16.wav", RATE)
    results = []
    for enc in ENCODINGS:
        tracks = sorted((e for e in manifest if e["kind"] == "gapless" and e["encoding"] == enc),
                        key=lambda e: e["track"])
        for k in range(3):
            files = [SOUNDS / e["file"] for e in tracks[k:]]
            seek = tracks[k]["samples"] / 44100 - 2.0
            audio, output = capture(engine, files, 4.5, seek)
            boundary = round(tracks[k]["master_end_sample"] * RATE / 44100)
            entry = boundary_check(audio, ref, boundary, tolerance=1 if enc == "opus" else 0)
            entry["pass"] = entry["pass"] and not failed(output)
            entry.update({"encoding": enc, "boundary": f"{k + 1}->{k + 2}"})
            results.append(entry)
    return results


def check_seek(engine):
    results = []
    for enc in ENCODINGS:
        rate, path = noise_file(enc)
        audio, output = capture(engine, [path], 3, seek=60)
        start = first_sound(audio)
        entry = {"file": path.name, "pass": False}
        if start is not None:
            ref = decode(path, RATE)
            lag, score = find_lag(audio[start + 2400:start + 2400 + RATE // 2], ref)
            landed = (lag - 2400) / RATE
            entry.update({"pass": bool(abs(landed - 60) <= 0.1 and score > 0.9 and not failed(output)),
                          "landed_seconds": round(landed, 4), "match": round(score, 4)})
        results.append(entry)

        player = Player(engine, [path], seek=89.5)
        try:
            code = player.proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            code = None
        output = player.stop()
        results.append({"file": path.name, "test": "seek to 0.5 s before the end",
                        "pass": code == 0 and "finished" in output, "exit_code": code,
                        "output": output.strip().splitlines()[-1:] or ""})
    return results


def check_switch(engine):
    rec_a, rec_b = Recorder(SINK_A), Recorder(SINK_B)
    time.sleep(0.5)
    player = Player(engine, [SOUNDS / "seek" / "noise-48000-16.flac"])
    time.sleep(3)
    pactl("set-default-sink", SINK_B)
    time.sleep(4)
    alive = player.proc.poll() is None
    output = player.stop()
    a, b = rec_a.stop(), rec_b.stop()
    a_sound = first_sound(a) is not None
    b_tail = b[-int(1.5 * RATE) - int(0.5 * RATE):-int(0.5 * RATE)]
    b_sound = bool(len(b_tail) and np.abs(b_tail).max() > 1e-3)
    pactl("set-default-sink", SINK_A)
    return [{"pass": a_sound and b_sound and alive and not failed(output),
             "sound_on_first_output": a_sound, "sound_on_second_output_after_switch": b_sound,
             "still_playing": alive}]


def check_resources(engine, seconds=60):
    # 44.1 kHz needs converting to PipeWire's 48 kHz; depending on the output
    # path that happens inside the player or in the PipeWire server, so a
    # 48 kHz file is measured too for a fair comparison.
    return [measure(engine, name, seconds) for name in ("noise-44100-16.flac", "noise-48000-16.flac")]


def measure(engine, name, seconds):
    player = Player(engine, [SOUNDS / "seek" / name])
    tick = os.sysconf("SC_CLK_TCK")
    pss, cpu = [], []
    last = None
    for _ in range(seconds):
        time.sleep(1)
        pid = player.proc.pid
        try:
            rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
            stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        except FileNotFoundError:
            break
        pss.append(int(next(l.split()[1] for l in rollup.splitlines() if l.startswith("Pss:"))) / 1024)
        used = (int(stat[11]) + int(stat[12])) / tick
        now = time.monotonic()
        if last:
            cpu.append(100 * (used - last[0]) / (now - last[1]))
        last = (used, now)
    output = player.stop()
    steady = pss[len(pss) // 2:]
    return {"file": name, "pass": not failed(output) and len(pss) == seconds,
             "pss_peak_mb": round(max(pss), 1) if pss else None,
             "pss_steady_mb": round(float(np.median(steady)), 1) if steady else None,
             "cpu_percent_avg": round(float(np.mean(cpu)), 2) if cpu else None,
             "cpu_percent_max": round(float(np.max(cpu)), 2) if cpu else None,
             "seconds": len(pss)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--engine", default="both", choices=["gst", "sym", "both"])
    parser.add_argument("--only", default=",".join(CHECKS))
    args = parser.parse_args()
    if not PLAYER.exists():
        sys.exit(f"missing {PLAYER}: build it with cargo build --release")
    engines = ["gst", "sym"] if args.engine == "both" else [args.engine]
    checks = args.only.split(",")
    funcs = {name: globals()[f"check_{name}"] for name in CHECKS}

    results = json.loads(RESULTS.read_text()) if RESULTS.exists() else {}
    with VirtualOutputs():
        for engine in engines:
            for name in checks:
                entries = funcs[name](engine)
                results.setdefault(engine, {})[name] = entries
                passed = sum(e["pass"] for e in entries)
                print(f"{engine:4} {name:10} {passed}/{len(entries)} passed")
                for e in entries:
                    if not e["pass"] or name in ("resources", "formats", "switch"):
                        print("       ", {k: v for k, v in e.items() if k != "pass"}, "PASS" if e["pass"] else "FAIL")
                RESULTS.write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
