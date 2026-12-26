#!/usr/bin/env python3
"""Runs the checks that play real sound: the @audio scenarios and the recorded checks.

Sound goes to temporary silent PipeWire outputs (tools/audio.py), so nothing is
heard. Runs outside the sandbox, which blocks the PipeWire socket. Needs the
test sounds (python3 tools/make-test-sounds.py), numpy, ffmpeg and pw-record.

    python3 tools/audio-check.py
"""

import json
import os
import subprocess
import sys
import time

import numpy as np
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from audio import (RATE, SINK, Recorder, VirtualOutputs, boundary_check, compare_exact, decode,  # noqa: E402
                   decode_exact, find_lag, first_sound, last_sound)

ROOT = Path(__file__).resolve().parent.parent
SOUNDS = ROOT / "test-data" / "sounds"
PLAYER = ROOT / "target" / "release" / "examples" / "play"
ENV = {**os.environ, "CARGO_HOME": os.environ.get("CARGO_HOME", str(ROOT / ".cargo-home"))}


def record(args, seconds=None):
    """Plays with the example player into the silent output and returns the recording."""
    recorder = Recorder(SINK)
    time.sleep(0.5)
    player = subprocess.run([str(PLAYER), *map(str, args)], capture_output=True, text=True,
                            timeout=seconds)
    time.sleep(0.3)
    return recorder.stop(), player


def check_unchanged():
    results = []
    for bits in (16, 24):
        path = SOUNDS / "seek" / f"noise-48000-{bits}.flac"
        expected = decode_exact(SOUNDS / "masters" / f"noise-48000-{bits}.wav", bits)
        # Only the 10 s 24-bit file is played to the end; the 90 s one from 80 s on.
        # Album, the default, must leave an untagged file untouched.
        args = [path, "--levelling", "album"] + ([] if bits == 24 else ["--seek", 80])
        audio, player = record(args, seconds=30)
        result = compare_exact(audio, expected, bits)
        result["pass"] = result["pass"] and player.returncode == 0
        results.append((f"{path.name} arrives sample for sample", result))
    return results


def check_seek():
    path = SOUNDS / "seek" / "noise-48000-16.flac"
    expected = decode_exact(path, 16)
    recorder = Recorder(SINK)
    time.sleep(0.5)
    player = subprocess.Popen([str(PLAYER), str(path), "--seek", "60"], stdout=subprocess.DEVNULL)
    time.sleep(2.5)
    player.terminate()
    player.wait(timeout=5)
    time.sleep(0.3)
    audio = recorder.stop()
    # The file plays from 0:00 for a moment before the seek. Find where that part ends by
    # comparing it sample by sample with the source, then see where the sound after it lands.
    start = first_sound(audio)
    if start is None:
        return [("seek to 1:00 lands within 0.1 s", {"pass": False, "reason": "silence"})]
    head = min(256, len(audio) - start)
    begin, _ = find_lag(audio[start:start + head], expected[:RATE])
    n = min(RATE, len(audio) - start, len(expected) - begin)
    same = np.all(audio[start:start + n] == expected[begin:begin + n], axis=1)
    before = int(np.argmin(same)) if not same.all() else n
    jump = start + before
    # After a seek the output plays silence until the decoder has refilled the buffer.
    gap = first_sound(audio[jump:]) or 0
    resumed = jump + gap
    probe = resumed + RATE // 10
    lag, score = find_lag(audio[probe:probe + RATE // 2], expected)
    landed = (lag - RATE // 10) / RATE
    return [("seek to 1:00 lands within 0.1 s",
             {"pass": abs(landed - 60) <= 0.1 and score > 0.99, "played_before_seek_s": round(before / RATE, 3),
              "silence_at_seek_s": round(gap / RATE, 4),
              "landed_seconds": round(landed, 4), "match": round(score, 4)})]


def check_rates():
    """44.1, 96 kHz, mono 48 kHz and 48 kHz files in one play, from 3 s before the end of the first.

    The output runs at 48 kHz, so the first two are resampled in Calando. Each must start where
    the one before ended (within a sample: the references come from another resampler), and the
    two 48 kHz ones must arrive sample for sample, the mono one on both sides.
    """
    seek = SOUNDS / "seek"
    files = [seek / "noise-44100-16.flac", seek / "noise-96000-24.flac",
             seek / "noise-48000-16-mono.flac", seek / "noise-48000-24.flac"]
    audio, player = record([*files, "--seek", 87], seconds=50)
    first = decode(SOUNDS / "masters" / "noise-44100-16.wav", RATE)
    second = decode(SOUNDS / "masters" / "noise-96000-24.wav", RATE)
    left = decode_exact(SOUNDS / "masters" / "noise-48000-16.wav", 16)[:10 * RATE, :1]
    third = np.repeat(left, 2, axis=1)
    fourth = decode_exact(SOUNDS / "masters" / "noise-48000-24.wav", 24)
    half = RATE // 2
    lag1, s1 = find_lag(first[-half:], audio)
    start2, s2 = find_lag(second[:half], audio)
    start3, _ = find_lag(third[:half], audio)
    start4, _ = find_lag(fourth[:half], audio)
    end1 = lag1 + half
    # The very end may be cut when the player exits, as in compare_exact.
    exact3 = np.array_equal(audio[start3:start3 + len(third)], third)
    tail = len(fourth) - RATE // 10
    exact4 = np.array_equal(audio[start4:start4 + tail], fourth[:tail])
    between = audio[end1 - RATE // 10:start4 + RATE // 10]
    loud = np.abs(between).max(axis=1) > 1e-4
    runs = np.diff(np.flatnonzero(np.concatenate(([True], loud, [True])))) - 1
    gap = int(start2 - end1)
    length2 = int(start3 - start2)
    result = {
        "pass": bool(abs(gap) <= 1 and abs(length2 - len(second)) <= 1
                     and start4 - start3 == len(third) and exact3 and exact4
                     and min(s1, s2) > 0.99 and runs.max() <= 2
                     and player.returncode == 0 and player.stdout.count("Advanced") == 3),
        "44.1_to_96_gap_samples": gap, "96_length_off_by": length2 - len(second),
        "mono_length_off_by": int(start4 - start3 - len(third)),
        "mono_exact": bool(exact3), "48_exact": bool(exact4),
        "match_44.1": round(s1, 4), "match_96": round(s2, 4),
        "longest_silence_samples": int(runs.max()),
    }
    if not result["pass"]:
        result["player_exit"] = player.returncode
        result["player_events"] = [line for line in player.stdout.splitlines() if "Position" not in line]
    return [("44.1, 96, mono and 48 kHz play on without a gap", result)]


def check_mono():
    path = SOUNDS / "seek" / "noise-48000-16-mono.flac"
    left = decode_exact(SOUNDS / "masters" / "noise-48000-16.wav", 16)[:10 * RATE, :1]
    audio, player = record([path], seconds=30)
    result = compare_exact(audio, np.repeat(left, 2, axis=1), 16)
    result["pass"] = result["pass"] and player.returncode == 0
    return [("mono arrives sample for sample on both sides", result)]


def level_db(audio, ref):
    """How much louder the recording is than the source, in dB, over 5 s after the start."""
    start = first_sound(audio)
    if start is None:
        return None
    a = start + RATE // 2
    lag, score = find_lag(audio[a:a + RATE // 2], ref)
    n = min(5 * RATE, len(audio) - a, len(ref) - lag)
    rec, src = audio[a:a + n].astype(np.float64), ref[lag:lag + n].astype(np.float64)
    return 20 * np.log10(np.sqrt(np.mean(rec ** 2)) / np.sqrt(np.mean(src ** 2))), score


LEVELS = [
    # file, levelling, volume, expected dB
    ("levels/rg-both.flac", "album", 100, -3.0),
    ("levels/rg-both.flac", "track", 100, -6.0),
    ("levels/rg-both.mp3", "album", 100, -3.0),
    ("levels/rg-track-only.flac", "album", 100, -6.0),
    ("levels/rg-loud.flac", "album", 100, 20 * np.log10(1 / 0.8)),
    ("levels/r128.opus", "album", 100, -5.0),
    ("seek/noise-48000-24.flac", "off", 50, 20 * np.log10(0.125)),
    ("levels/rg-both.flac", "album", 50, -3.0 + 20 * np.log10(0.125)),
]


def check_levels():
    results = []
    for name, levelling, volume, want in LEVELS:
        path = SOUNDS / name
        audio, player = record([path, "--levelling", levelling, "--volume", volume], seconds=30)
        measured = level_db(audio, decode(path))
        if measured is None:
            results.append((f"{name} {levelling} {volume}%", {"pass": False, "reason": "silence"}))
            continue
        got, score = measured
        clipped = int(np.count_nonzero(np.abs(audio) > 1.0))
        results.append((f"{name}, levelling {levelling}, volume {volume}%: {want:+.2f} dB", {
            "pass": bool(abs(got - want) <= 0.1 and score > 0.99 and clipped == 0
                         and player.returncode == 0),
            "measured_db": round(float(got), 3), "match": round(score, 4), "clipped_samples": clipped}))
    # Levelling off leaves a tagged file untouched.
    path = SOUNDS / "levels" / "rg-both.flac"
    audio, player = record([path, "--levelling", "off"], seconds=30)
    result = compare_exact(audio, decode_exact(path, 24), 24)
    result["pass"] = result["pass"] and player.returncode == 0
    results.append(("rg-both.flac with levelling off arrives sample for sample", result))
    return results


def check_mute():
    """Muted for the first 3 s, then unmuted: the sound comes back 3 s into the file, at full level."""
    path = SOUNDS / "seek" / "noise-48000-24.flac"
    ref = decode_exact(path, 24)
    audio, player = record([path, "--mute-until", 3], seconds=30)
    start = first_sound(audio)
    if start is None:
        return [("mute silences the sound, unmute brings it back", {"pass": False, "reason": "silence"})]
    probe = start + RATE // 2
    lag, score = find_lag(audio[probe:probe + RATE // 2], ref)
    came_back = (lag - RATE // 2) / RATE
    level = level_db(audio, ref)[0]
    return [("mute silences the sound, unmute brings it back", {
        "pass": bool(2.9 <= came_back <= 3.2 and score > 0.99 and abs(level) <= 0.01
                     and player.returncode == 0),
        "sound_came_back_at_s": round(came_back, 3), "level_after_db": round(float(level), 4)})]


# "aac" keeps its gapless info in the MP4 edit list, "aac-itunsmpb" in an iTunSMPB tag.
GAPLESS = ["flac", "wav", "mp3-cbr320", "mp3-vbr-v2", "alac", "vorbis", "opus", "aac", "aac-itunsmpb"]


def check_gapless():
    """Each of the three boundaries of every gapless album, from 2 s before it."""
    manifest = json.loads((SOUNDS / "manifest.json").read_text())
    ref = decode(SOUNDS / "masters" / "sweep-44100-16.wav", RATE)
    results = []
    for enc in GAPLESS:
        tracks = sorted((e for e in manifest if e["kind"] == "gapless" and e["encoding"] == enc),
                        key=lambda e: e["track"])
        for k in range(3):
            seek = tracks[k]["samples"] / 44100 - 2.0
            args = [SOUNDS / e["file"] for e in tracks[k:]] + ["--seek", seek, "--for", 4.5]
            audio, player = record(args, seconds=30)
            boundary = round(tracks[k]["master_end_sample"] * RATE / 44100)
            result = boundary_check(audio, ref, boundary, tolerance=1 if enc == "opus" else 0)
            result["pass"] = result["pass"] and player.returncode == 0 and "Advanced" in player.stdout
            if not result["pass"]:
                result["player_exit"] = player.returncode
                result["player_events"] = [line for line in player.stdout.splitlines() if "Position" not in line]
                result["player_errors"] = player.stderr[-300:]
            results.append((f"gapless {enc} {k + 1}->{k + 2}", result))
    return results


def check_aac_seek():
    """AAC track 2 from 0:10: the sound after the jump starts at 0:10 of the track, to within
    64 samples. A seek that forgot the encoder's priming lands 1024 samples (23 ms) off, and
    one that left the decoder unprimed starts with 1024 samples of wrong sound."""
    manifest = json.loads((SOUNDS / "manifest.json").read_text())
    ref = decode(SOUNDS / "masters" / "sweep-44100-16.wav", RATE)
    results = []
    for enc in ("aac", "aac-itunsmpb"):
        name = f"seek in {enc} lands within 64 samples"
        track = next(e for e in manifest
                     if e["kind"] == "gapless" and e["encoding"] == enc and e["track"] == 2)
        audio, player = record([SOUNDS / track["file"], "--seek", 10, "--for", 2], seconds=30)
        target = round((track["master_start_sample"] + 10 * 44100) * RATE / 44100)
        start, end = first_sound(audio), last_sound(audio)
        if start is None:
            results.append((name, {"pass": False, "reason": "silence"}))
            continue
        # Where the sound after the jump sits in the source, from a stretch well after it.
        probe = end - RATE // 2
        lag, score = find_lag(audio[probe:probe + RATE // 4], ref, target - RATE, target + 3 * RATE)
        offset = lag - probe
        # The jump is the first stretch that lines up the same way; what played before it
        # (the track's first moment, before the seek) lines up elsewhere.
        win = 64
        jump = None
        for r in range(start, probe, win):
            a = audio[r:r + 2 * win, 0].astype(np.float64)
            b = ref[r + offset:r + offset + 2 * win, 0].astype(np.float64)
            if r + offset < 0 or len(b) < len(a):
                continue
            if np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b) + 1e-12) > 0.95:
                jump = r
                break
        if jump is None:
            results.append((name, {"pass": False, "reason": "no sound lines up after the jump"}))
            continue
        off_by = jump + offset - target
        results.append((name, {"pass": bool(abs(off_by) <= win and score > 0.99 and player.returncode == 0),
                               "off_by_samples": int(off_by), "match": round(score, 4)}))
    return results


def main():
    build = subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "calando-core", "--example", "play",
                            "--features", "test-internals"],
                           cwd=ROOT, env=ENV)
    if build.returncode != 0:
        return 1
    failed = 0
    with VirtualOutputs():
        scenarios = subprocess.run(
            ["cargo", "test", "--quiet", "-p", "calando-core", "--test", "scenarios", "--", "--tags", "@audio"],
            cwd=ROOT, env={**ENV, "CALANDO_AUDIO": "1"}, capture_output=True, text=True)
        summary = next((line.strip() for line in scenarios.stdout.splitlines() if " scenarios (" in line), "")
        print(("PASS" if scenarios.returncode == 0 else "FAIL") + f"  audio scenarios  {summary}")
        if scenarios.returncode != 0:
            print(scenarios.stdout[-4000:], scenarios.stderr[-2000:])
            failed += 1
        for name, result in (check_unchanged() + check_seek() + check_rates() + check_mono() + check_levels()
                             + check_mute() + check_gapless() + check_aac_seek()):
            ok = result.pop("pass")
            failed += not ok
            print(("PASS" if ok else "FAIL") + f"  {name}  {result}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
