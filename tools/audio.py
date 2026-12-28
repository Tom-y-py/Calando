"""Shared helpers for Calando's audio checks.

Taken from tools/engine-check.py. Sound goes into temporary silent PipeWire
outputs and is recorded with pw-record, so nothing is heard; the default output
is restored afterwards. Needs numpy, ffmpeg and a running PipeWire, and runs
outside the sandbox (the sandbox blocks the PipeWire socket).
"""

import ctypes
import os
import signal
import subprocess
import sys
import tempfile
import time

import numpy as np

RATE = 48000
SINK = "calando_test_a"
SINK_B = "calando_test_b"

# Measurements start this long after the sound begins, so a hiccup while the
# stream starts up is reported separately instead of failing every check.
SETTLE = RATE

PR_SET_PDEATHSIG = 1


def die_with_parent():
    # A check that crashes or is interrupted must not leave pw-record filling /tmp.
    ctypes.CDLL(None, use_errno=True).prctl(PR_SET_PDEATHSIG, signal.SIGKILL)


def pactl(*args):
    return subprocess.run(["pactl", *args], check=True, capture_output=True, text=True).stdout.strip()


class VirtualOutputs:
    """Silent outputs at 48 kHz for the block; the first becomes the default output."""

    def __init__(self, names=(SINK, SINK_B)):
        self.names = names

    def __enter__(self):
        self.default = pactl("get-default-sink")
        self.modules = []
        for name in self.names:
            self.modules.append(pactl(
                "load-module", "module-null-sink", f"sink_name={name}",
                f"rate={RATE}", "channels=2", "format=float32le"))
            pactl("set-sink-volume", name, "100%")
        time.sleep(0.5)
        pactl("set-default-sink", self.names[0])
        return self

    def __exit__(self, *exc):
        # The old default can be gone by now: an HDMI output leaves when the screen sleeps.
        try:
            pactl("set-default-sink", self.default)
        except subprocess.CalledProcessError:
            print(f"NOTE  the default sound output {self.default} is gone, so it was not set back", file=sys.stderr)
        finally:
            for module in self.modules:
                pactl("unload-module", module)


class Recorder:
    """Records what reaches a PipeWire output, as 32-bit float stereo at 48 kHz."""

    def __init__(self, target=SINK):
        self.file = tempfile.NamedTemporaryFile(suffix=".raw", delete=False)
        # In raw mode pw-record writes to standard output, whatever file is named.
        self.proc = subprocess.Popen(
            ["pw-record", "--raw", "--format", "f32", "--rate", str(RATE), "--channels", "2",
             "-P", "{ stream.capture.sink=true }", "--target", target, "-"],
            stdout=self.file, stderr=subprocess.DEVNULL, preexec_fn=die_with_parent)

    def stop(self):
        self.proc.send_signal(signal.SIGINT)
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
        audio = np.fromfile(self.file.name, dtype="<f4").reshape(-1, 2)
        os.unlink(self.file.name)
        return audio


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


def decode_exact(path, bits):
    """Decode a 16- or 24-bit lossless file to the float values PipeWire should receive."""
    fmt, scale = ("s16le", 2.0 ** 15) if bits == 16 else ("s32le", 2.0 ** 31)
    return (decode(path, fmt=fmt).astype(np.float64) / scale).astype(np.float32)


def first_sound(audio, threshold=1e-4):
    loud = np.nonzero(np.abs(audio).max(axis=1) > threshold)[0]
    return int(loud[0]) if len(loud) else None


def last_sound(audio, threshold=1e-4):
    loud = np.nonzero(np.abs(audio).max(axis=1) > threshold)[0]
    return int(loud[-1]) if len(loud) else None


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


def compare_exact(audio, expected, bits):
    """Line a recording up with the source and compare it sample by sample.

    Skips the first second of sound (SETTLE) and the last 0.1 s. Passes only if
    more than 3 s were compared and every sample is identical.
    """
    start = first_sound(audio)
    if start is None:
        return {"pass": False, "reason": "silence"}
    a, end = start + SETTLE, last_sound(audio) - RATE // 10
    lag, _ = find_lag(audio[a:a + RATE // 2], expected)
    offset = lag - a
    n = min(end - a, len(expected) - (a + offset))
    if n <= 0:
        return {"pass": False, "reason": "recording too short"}
    rec, ref = audio[a:a + n], expected[a + offset:a + offset + n]
    diff_steps = np.abs(rec.astype(np.float64) - ref) * (2.0 ** (bits - 1))
    return {
        "pass": bool(n > RATE * 3 and np.array_equal(rec, ref)),
        "samples_compared": int(n * 2),
        "samples_different": int(np.count_nonzero(rec != ref)),
        "max_difference_in_steps": float(diff_steps.max()),
    }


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
