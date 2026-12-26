#!/usr/bin/env python3
"""Generate Calando's test sounds into test-data/sounds/ and check them.

Needs ffmpeg, and mutagen for the iTunSMPB album. Run from anywhere: python3 tools/make-test-sounds.py
"""

import json
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "test-data" / "sounds"
MASTERS = OUT / "masters"

SEEK_SECONDS = 90
HIRES_SECONDS = 10
GAPLESS_RATE = 44100
GAPLESS_SECONDS = 120
# Track boundaries in samples. Deliberately not multiples of the MP3 (1152) or
# AAC (1024) frame size, so the encoders have to record padding to be gapless.
GAPLESS_CUTS = [0, 1_323_001, 2_645_999, 3_969_367, GAPLESS_RATE * GAPLESS_SECONDS]

ENCODINGS = {
    "flac": (["-c:a", "flac"], "flac"),
    "wav": (["-c:a", "copy"], "wav"),
    "mp3-cbr320": (["-c:a", "libmp3lame", "-b:a", "320k"], "mp3"),
    "mp3-vbr-v2": (["-c:a", "libmp3lame", "-q:a", "2"], "mp3"),
    # A sample-precise timescale lets the MP4 edit list trim the padding exactly.
    "aac": (["-c:a", "aac", "-b:a", "256k", "-movie_timescale", "44100"], "m4a"),
    "alac": (["-c:a", "alac", "-movie_timescale", "44100"], "m4a"),
    "vorbis": (["-c:a", "libvorbis", "-q:a", "6"], "ogg"),
    "opus": (["-c:a", "libopus", "-b:a", "160k"], "opus"),
}
LOSSLESS = {"flac", "wav", "alac"}
# Gapless albums only: AAC with no edit list, its gapless info in an iTunSMPB tag
# instead, as iTunes writes it.
GAPLESS_EXTRA = {
    "aac-itunsmpb": (["-c:a", "aac", "-b:a", "256k", "-use_editlist", "0"], "m4a"),
}
GAPLESS_ENCODINGS = {**ENCODINGS, **GAPLESS_EXTRA}


def ffmpeg(*args):
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True
    )


def make_noise_master(path, rate, bits, seconds):
    # Two noise channels with different seeds (so a left/right swap shows up)
    # plus a slow sweep. Peak stays at or below 0.5, i.e. -6 dB.
    sweep = f"0.25*sin(2*PI*(100*t+{1900 / (2 * seconds)}*t*t))"
    graph = (
        f"anoisesrc=color=white:seed=1234:amplitude=0.25:sample_rate={rate}:duration={seconds}[nl];"
        f"anoisesrc=color=white:seed=5678:amplitude=0.25:sample_rate={rate}:duration={seconds}[nr];"
        f"aevalsrc='{sweep}':s={rate}:d={seconds},asplit[sl][sr];"
        f"[nl][sl]amix=inputs=2:normalize=0[l];[nr][sr]amix=inputs=2:normalize=0[r];"
        f"[l][r]join=inputs=2:channel_layout=stereo[out]"
    )
    ffmpeg("-filter_complex", graph, "-map", "[out]", "-c:a", f"pcm_s{bits}le",
           "-fflags", "+bitexact", path)


def make_sweep_master(path):
    # A sweep from 50 Hz to 2 kHz (audible gaps) plus noise: a sweep alone looks
    # like a pure tone over short stretches, which lines up equally well one
    # wavelength off; the noise makes the alignment, and so any shift, exact.
    s, r = GAPLESS_SECONDS, GAPLESS_RATE
    sweep = f"0.3*sin(2*PI*(50*t+{1950 / (2 * s)}*t*t))"
    graph = (
        f"anoisesrc=color=white:seed=4321:amplitude=0.2:sample_rate={r}:duration={s}[nl];"
        f"anoisesrc=color=white:seed=8765:amplitude=0.2:sample_rate={r}:duration={s}[nr];"
        f"aevalsrc='{sweep}':s={r}:d={s},asplit[sl][sr];"
        f"[nl][sl]amix=inputs=2:normalize=0[l];[nr][sr]amix=inputs=2:normalize=0[r];"
        f"[l][r]join=inputs=2:channel_layout=stereo[out]"
    )
    ffmpeg("-filter_complex", graph, "-map", "[out]", "-c:a", "pcm_s16le",
           "-fflags", "+bitexact", path)


def encode(src, dst, encoding, extra=()):
    codec_args, _ = ENCODINGS[encoding]
    ffmpeg("-i", src, *extra, "-map_metadata", "-1", *codec_args,
           "-fflags", "+bitexact", dst)


def decode_raw(path, bits):
    fmt = "s16le" if bits == 16 else "s32le"
    return subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-i", str(path),
         "-f", fmt, "-c:a", f"pcm_{fmt}", "-"],
        check=True, capture_output=True,
    ).stdout


def mp4_edit_list(path):
    """Return (duration, skip) of each edit-list entry in an MP4 file."""
    data = path.read_bytes()
    entries = []

    def walk(off, end):
        while off < end:
            size, kind = struct.unpack(">I4s", data[off:off + 8])
            header = 8
            if size == 1:
                size = struct.unpack(">Q", data[off + 8:off + 16])[0]
                header = 16
            body = off + header
            if kind in (b"moov", b"trak", b"edts"):
                walk(body, off + size)
            elif kind == b"elst":
                version = data[body]
                count = struct.unpack(">I", data[body + 4:body + 8])[0]
                pos = body + 8
                for _ in range(count):
                    if version == 1:
                        entries.append(struct.unpack(">Qq", data[pos:pos + 16]))
                        pos += 20
                    else:
                        entries.append(struct.unpack(">Ii", data[pos:pos + 8]))
                        pos += 12
            off += size

    walk(0, len(data))
    return entries


def packet_count(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "a:0", "-count_packets",
         "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", str(path)],
        check=True, capture_output=True, text=True).stdout
    return int(out.strip())


def itunsmpb_text(delay, padding, samples):
    return (f" 00000000 {delay:08X} {padding:08X} {samples:016X}"
            + " 00000000" * 8)


def write_itunsmpb(path, delay, samples):
    from mutagen.mp4 import MP4, MP4FreeForm
    padding = packet_count(path) * 1024 - delay - samples
    audio = MP4(path)
    audio["----:com.apple.iTunes:iTunSMPB"] = [
        MP4FreeForm(itunsmpb_text(delay, padding, samples).encode())]
    audio.save()


def read_itunsmpb(path):
    from mutagen.mp4 import MP4
    values = MP4(path).get("----:com.apple.iTunes:iTunSMPB", [])
    return bytes(values[0]).decode() if values else None


def main():
    if not shutil.which("ffmpeg"):
        sys.exit("ffmpeg is not installed")
    if OUT.exists():
        shutil.rmtree(OUT)
    MASTERS.mkdir(parents=True)
    manifest = []

    masters = {
        (44100, 16): (MASTERS / "noise-44100-16.wav", SEEK_SECONDS),
        (48000, 16): (MASTERS / "noise-48000-16.wav", SEEK_SECONDS),
        (48000, 24): (MASTERS / "noise-48000-24.wav", HIRES_SECONDS),
        (96000, 24): (MASTERS / "noise-96000-24.wav", HIRES_SECONDS),
    }
    for (rate, bits), (path, seconds) in masters.items():
        make_noise_master(path, rate, bits, seconds)

    seek_dir = OUT / "seek"
    seek_dir.mkdir()
    for encoding, (_, ext) in ENCODINGS.items():
        rate = 48000 if encoding == "opus" else 44100
        variants = [(rate, 16)]
        if encoding in ("flac", "wav"):
            variants = [(44100, 16), (48000, 16), (48000, 24), (96000, 24)]
        for rate, bits in variants:
            master, seconds = masters[(rate, bits)]
            label = "" if encoding == ext else f"-{encoding}"
            dst = seek_dir / f"noise-{rate}-{bits}{label}.{ext}"
            encode(master, dst, encoding)
            manifest.append({
                "file": str(dst.relative_to(OUT)), "kind": "noise",
                "encoding": encoding, "lossless": encoding in LOSSLESS,
                "sample_rate": rate, "bits": bits, "channels": 2,
                "samples": rate * seconds, "master": str(master.relative_to(OUT)),
            })

    # The left channel of the 48 kHz 16-bit master, first 10 s.
    mono = seek_dir / "noise-48000-16-mono.flac"
    ffmpeg("-i", masters[(48000, 16)][0], "-t", str(HIRES_SECONDS), "-af", "pan=mono|c0=c0",
           "-c:a", "flac", "-fflags", "+bitexact", mono)
    manifest.append({
        "file": str(mono.relative_to(OUT)), "kind": "mono", "encoding": "flac", "lossless": True,
        "sample_rate": 48000, "bits": 16, "channels": 1, "samples": 48000 * HIRES_SECONDS,
        "master": str(masters[(48000, 16)][0].relative_to(OUT)),
    })

    # ReplayGain test files: 10 s of the 48 kHz 24-bit master (peak 0.5) with gain tags.
    levels_dir = OUT / "levels"
    levels_dir.mkdir()
    both = {"REPLAYGAIN_TRACK_GAIN": "-6.00 dB", "REPLAYGAIN_TRACK_PEAK": "0.500000",
            "REPLAYGAIN_ALBUM_GAIN": "-3.00 dB", "REPLAYGAIN_ALBUM_PEAK": "0.500000"}
    levels = {
        "rg-both.flac": ("flac", both),
        "rg-both.mp3": ("mp3-cbr320", both),
        "rg-track-only.flac": ("flac", {"REPLAYGAIN_TRACK_GAIN": "-6.00 dB"}),
        # +6 dB would take the 0.8 peak over full scale; the peak keeps it to +1.94 dB.
        "rg-loud.flac": ("flac", {"REPLAYGAIN_TRACK_GAIN": "+6.00 dB", "REPLAYGAIN_TRACK_PEAK": "0.800000"}),
        # R128: -2560/256 = -10 dB against -23 LUFS, which is -5 dB on the ReplayGain scale.
        "r128.opus": ("opus", {"R128_TRACK_GAIN": "-2560"}),
    }
    for name, (encoding, tags) in levels.items():
        dst = levels_dir / name
        tag_args = [arg for key, value in tags.items() for arg in ("-metadata", f"{key}={value}")]
        codec_args, _ = ENCODINGS[encoding]
        ffmpeg("-i", masters[(48000, 24)][0], *codec_args, *tag_args, dst)
        manifest.append({
            "file": str(dst.relative_to(OUT)), "kind": "levels", "encoding": encoding,
            "lossless": encoding in LOSSLESS, "sample_rate": 48000, "channels": 2,
            "tags": tags, "master": str(masters[(48000, 24)][0].relative_to(OUT)),
        })

    sweep_master = MASTERS / "sweep-44100-16.wav"
    make_sweep_master(sweep_master)
    gap_dir = OUT / "gapless"
    for encoding, (_, ext) in GAPLESS_ENCODINGS.items():
        album = gap_dir / encoding
        album.mkdir(parents=True)
        for i in range(4):
            start, end = GAPLESS_CUTS[i], GAPLESS_CUTS[i + 1]
            dst = album / f"{i + 1:02d} Sweep part {i + 1}.{ext}"
            # asetpts makes every track start at time 0 instead of where it was cut.
            trim = ["-af", f"atrim=start_sample={start}:end_sample={end},asetpts=PTS-STARTPTS"]
            tags = ["-metadata", f"title=Sweep part {i + 1}",
                    "-metadata", "artist=Calando Test",
                    "-metadata", f"album=Gapless Sweep ({encoding})",
                    "-metadata", f"track={i + 1}/4"]
            codec_args, _ = GAPLESS_ENCODINGS[encoding]
            if encoding == "wav":
                codec_args = ["-c:a", "pcm_s16le"]
            ffmpeg("-i", sweep_master, *trim, *codec_args, *tags,
                   "-fflags", "+bitexact", dst)
            if encoding == "aac-itunsmpb":
                write_itunsmpb(dst, 1024, end - start)
            manifest.append({
                "file": str(dst.relative_to(OUT)), "kind": "gapless",
                "encoding": encoding, "lossless": encoding in LOSSLESS,
                "sample_rate": GAPLESS_RATE, "bits": 16, "channels": 2,
                "samples": end - start, "master": str(sweep_master.relative_to(OUT)),
                "track": i + 1, "master_start_sample": start, "master_end_sample": end,
            })

    (OUT / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    check(manifest)


def check(manifest):
    print("Checks")
    failures = 0

    for entry in manifest:
        if entry["kind"] == "noise" and entry["lossless"]:
            same = decode_raw(OUT / entry["file"], entry["bits"]) == decode_raw(
                OUT / entry["master"], entry["bits"])
            failures += not same
            print(f"  {'PASS' if same else 'FAIL'}  lossless round trip  {entry['file']}")

    master_raw = decode_raw(MASTERS / "sweep-44100-16.wav", 16)
    for encoding in GAPLESS_ENCODINGS:
        tracks = [e for e in manifest if e["kind"] == "gapless" and e["encoding"] == encoding]
        raws = [decode_raw(OUT / e["file"], 16) for e in tracks]
        if encoding in LOSSLESS:
            same = b"".join(raws) == master_raw
            failures += not same
            print(f"  {'PASS' if same else 'FAIL'}  gapless tracks rejoin exactly  {encoding}")
        elif encoding == "aac":
            # ffmpeg's decoder ignores the end of an MP4 edit list, so read the
            # list itself: it must skip the 1024 priming samples and end exactly.
            edits = [mp4_edit_list(OUT / e["file"]) for e in tracks]
            ok = all(ed == [(e["samples"], 1024)] for ed, e in zip(edits, tracks))
            failures += not ok
            print(f"  {'PASS' if ok else 'FAIL'}  gapless info exact in edit lists  {encoding}  {edits}")
        elif encoding == "aac-itunsmpb":
            # No edit list: only the tag tells where the sound starts and ends.
            ok = True
            for e in tracks:
                path = OUT / e["file"]
                padding = packet_count(path) * 1024 - 1024 - e["samples"]
                ok &= (mp4_edit_list(path) == []
                       and read_itunsmpb(path) == itunsmpb_text(1024, padding, e["samples"]))
            failures += not ok
            print(f"  {'PASS' if ok else 'FAIL'}  gapless info exact in iTunSMPB, no edit list  {encoding}")
        else:
            # Opus always decodes at 48 kHz, so its expected length is scaled,
            # and converting from 44.1 kHz can round by one sample.
            scale = 48000 / GAPLESS_RATE if encoding == "opus" else 1
            allowed = 1 if encoding == "opus" else 0
            diffs = [len(r) // 4 - round(e["samples"] * scale) for r, e in zip(raws, tracks)]
            ok = all(abs(d) <= allowed for d in diffs)
            failures += not ok
            print(f"  {'PASS' if ok else 'FAIL'}  decoded track lengths match  {encoding}  "
                  f"(differences {diffs})")

    print(f"{failures} failure(s)")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
