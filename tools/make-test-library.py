#!/usr/bin/env python3
"""Generate Calando's test libraries and check them.

--messy builds test-data/messy/ from crates/calando-core/tests/messy-library.toml,
the scanner's specification, then reads every file back and prints PASS/FAIL.
Needs ffmpeg and Python's mutagen.

    python3 tools/make-test-library.py --messy
"""

import argparse
import base64
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

import mutagen
from mutagen.flac import FLAC, Picture
from mutagen.id3 import APIC, ID3, TALB, TCMP, TIT2, TPE1, TPE2, TPOS, TRCK
from mutagen.mp4 import MP4, MP4Cover
from mutagen.oggopus import OggOpus
from mutagen.oggvorbis import OggVorbis
from mutagen.wave import WAVE

ROOT = Path(__file__).resolve().parent.parent
SPEC = ROOT / "crates" / "calando-core" / "tests" / "messy-library.toml"
MESSY = ROOT / "test-data" / "messy"

DEFAULT_SECONDS = 4
ART_SIZE = 300
GARBAGE_BYTES = 4096

# Art colours as RGB, so a scanner test can tell which image won by its colour.
COLOURS = {
    "black": "000000", "blue": "0000ff", "green": "00a000", "grey": "808080",
    "navy": "000080", "orange": "ff8000", "pink": "ff80c0", "purple": "800080",
    "red": "ff0000", "teal": "008080", "white": "ffffff", "yellow": "ffff00",
}

# ffmpeg codec options per extension. Every file gets no tags from ffmpeg
# (-map_metadata -1, bitexact), so all tags come from this script.
CODECS = {
    ".mp3": ["-c:a", "libmp3lame", "-b:a", "128k", "-id3v2_version", "0", "-write_id3v1", "0"],
    ".flac": ["-c:a", "flac"],
    ".ogg": ["-c:a", "libvorbis", "-q:a", "3"],
    ".opus": ["-c:a", "libopus", "-b:a", "96k"],
    ".wav": ["-c:a", "pcm_s16le"],
}
M4A_CODECS = {
    "aac": ["-c:a", "aac", "-b:a", "128k"],
    "alac": ["-c:a", "alac"],
}


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def make_audio(path, seconds, codec=None):
    ext = path.suffix.lower()
    options = M4A_CODECS[codec] if ext == ".m4a" else CODECS[ext]
    ffmpeg("-f", "lavfi", "-i", f"anoisesrc=color=pink:amplitude=0.05:sample_rate=44100:duration={seconds}",
           "-ac", "2", *options, "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact",
           str(path))


class ArtCache:
    def __init__(self, folder):
        self.folder = folder

    def image(self, colour, ext=".jpg"):
        path = self.folder / f"{colour}{ext.lower()}"
        if not path.exists():
            ffmpeg("-f", "lavfi", "-i", f"color=c=0x{COLOURS[colour]}:s={ART_SIZE}x{ART_SIZE}", "-frames:v", "1",
                   str(path))
        return path


def as_list(value):
    return value if isinstance(value, list) else [value]


def split_number(value):
    number, _, total = str(value).partition("/")
    return int(number), int(total) if total else 0


def id3v1_bytes(title="", artist="", album="", track=None, encoding="latin-1"):
    def field(text, size):
        return text.encode(encoding)[:size].ljust(size, b"\0")
    number = split_number(track)[0] if track else 0
    return (b"TAG" + field(title, 30) + field(artist, 30) + field(album, 30) + b"\0" * 4
            + b"\0" * 28 + b"\0" + bytes([number]) + bytes([255]))


def latin1_bytes_as_text(text, encode_as):
    """Text whose Latin-1 bytes are text encoded as encode_as: written into a
    tag marked Latin-1, the file then holds encode_as bytes under a Latin-1 label."""
    return text.encode(encode_as).decode("latin-1")


def id3_frames(tags, f, art):
    tag = f.get("tag", "id3v2.4")
    encoding = {"id3v2.3-latin1": 0, "id3v2.3-utf16": 1}.get(tag, 3)
    encode_as = f.get("encode_as")

    def text(value):
        values = as_list(value)
        if encoding == 0 and encode_as:
            values = [latin1_bytes_as_text(v, encode_as) for v in values]
        return values

    for key, frame in (("title", TIT2), ("artist", TPE1), ("album", TALB), ("album_artist", TPE2),
                       ("track", TRCK), ("disc", TPOS)):
        if key in f:
            tags.add(frame(encoding=encoding, text=text(f[key])))
    if f.get("compilation"):
        tags.add(TCMP(encoding=encoding, text=["1"]))
    if art:
        tags.add(APIC(encoding=3, mime="image/jpeg", type=3, desc="Cover", data=art.read_bytes()))
    return 3 if tag.startswith("id3v2.3") else 4


def tag_mp3(path, f, art):
    tag = f.get("tag", "id3v2.4")
    if tag == "none":
        return
    if tag == "id3v1":
        with open(path, "ab") as out:
            out.write(id3v1_bytes(f.get("title", ""), f.get("artist", ""), f.get("album", ""),
                                  f.get("track")))
        return
    tags = ID3()
    version = id3_frames(tags, f, art)
    tags.save(path, v2_version=version, v1=0)
    if tag == "id3v1+id3v2":
        old = f["id3v1"]
        with open(path, "ab") as out:
            out.write(id3v1_bytes(old.get("title", ""), old.get("artist", ""), old.get("album", ""),
                                  f.get("track")))


def tag_wav(path, f, art):
    if f.get("tag") == "none":
        return
    audio = WAVE(path)
    audio.add_tags()
    version = id3_frames(audio.tags, f, art)
    audio.save(v2_version=version)


def vorbis_comments(f):
    comments = {}
    for key, name in (("title", "title"), ("artist", "artist"), ("album", "album"),
                      ("album_artist", "albumartist"), ("track", "tracknumber"), ("disc", "discnumber")):
        if key in f:
            comments[name] = [str(v) for v in as_list(f[key])]
    if f.get("compilation"):
        comments["compilation"] = ["1"]
    return comments


def picture(art):
    pic = Picture()
    pic.type = 3
    pic.mime = "image/jpeg"
    pic.desc = "Cover"
    pic.width = pic.height = ART_SIZE
    pic.depth = 24
    pic.data = art.read_bytes()
    return pic


def tag_flac(path, f, art):
    if f.get("tag") == "none":
        return
    audio = FLAC(path)
    for name, values in vorbis_comments(f).items():
        audio[name] = values
    if art:
        audio.add_picture(picture(art))
    audio.save()


def tag_ogg(path, f, art, kind):
    if f.get("tag") == "none":
        return
    audio = kind(path)
    for name, values in vorbis_comments(f).items():
        audio[name] = values
    if art:
        audio["metadata_block_picture"] = [base64.b64encode(picture(art).write()).decode("ascii")]
    audio.save()


def tag_m4a(path, f, art):
    if f.get("tag") == "none":
        return
    audio = MP4(path)
    for key, name in (("title", "\xa9nam"), ("artist", "\xa9ART"), ("album", "\xa9alb"),
                      ("album_artist", "aART")):
        if key in f:
            audio[name] = as_list(f[key])
    if "track" in f:
        audio["trkn"] = [split_number(f["track"])]
    if "disc" in f:
        audio["disk"] = [split_number(f["disc"])]
    if f.get("compilation"):
        audio["cpil"] = True
    if art:
        audio["covr"] = [MP4Cover(art.read_bytes(), imageformat=MP4Cover.FORMAT_JPEG)]
    audio.save()


TAGGERS = {
    ".mp3": tag_mp3,
    ".wav": tag_wav,
    ".flac": tag_flac,
    ".ogg": lambda p, f, a: tag_ogg(p, f, a, OggVorbis),
    ".opus": lambda p, f, a: tag_ogg(p, f, a, OggOpus),
    ".m4a": tag_m4a,
}


def build_file(f, art_cache):
    path = MESSY / f["path"]
    path.parent.mkdir(parents=True, exist_ok=True)
    kind = f.get("kind")
    if kind == "text":
        path.write_text("Not music.\n")
    elif kind == "image":
        shutil.copyfile(art_cache.image(f["art"], path.suffix), path)
    elif kind == "link":
        path.symlink_to(f["target"])
    elif f.get("content") == "garbage":
        path.write_bytes(bytes((i * 131 + 7) % 251 for i in range(GARBAGE_BYTES)))
    elif f.get("content") == "empty":
        path.write_bytes(b"")
    else:
        make_audio(path, f.get("seconds", DEFAULT_SECONDS), f.get("codec"))
        art = art_cache.image(f["art"]) if "art" in f else None
        TAGGERS[path.suffix.lower()](path, f, art)
    if f.get("mode") == "unreadable":
        path.chmod(0)


# --- Reading back --------------------------------------------------------

def read_id3v1(path):
    data = path.read_bytes()
    if len(data) < 128 or data[-128:-125] != b"TAG":
        return None
    block = data[-128:]

    def field(start):
        return block[start:start + 30].split(b"\0", 1)[0].decode("latin-1")
    return {"title": field(3), "artist": field(33), "album": field(63)}


def read_tags(path, f):
    """Tags as lists of text, decoded the way the spec says they were written."""
    ext = path.suffix.lower()
    if ext in (".mp3", ".wav"):
        tags = WAVE(path).tags if ext == ".wav" else _id3_or_none(path)
        if tags is None:
            return {}, 0
        encode_as = f.get("encode_as")
        out = {}
        for key, frame in (("title", "TIT2"), ("artist", "TPE1"), ("album", "TALB"),
                           ("album_artist", "TPE2"), ("track", "TRCK"), ("disc", "TPOS")):
            if frame in tags:
                values = [str(v) for v in tags[frame].text]
                if tags[frame].encoding == 0 and encode_as:
                    values = [v.encode("latin-1").decode(encode_as, errors="replace") for v in values]
                out[key] = values
        return out, len(tags.getall("APIC"))
    if ext == ".m4a":
        tags = MP4(path).tags or {}
        out = {key: [str(v) for v in tags[name]] for key, name in
               (("title", "\xa9nam"), ("artist", "\xa9ART"), ("album", "\xa9alb"), ("album_artist", "aART"))
               if name in tags}
        if "trkn" in tags:
            n, total = tags["trkn"][0]
            out["track"] = [f"{n}/{total}" if total else str(n)]
        return out, len(tags.get("covr", []))
    audio = {".flac": FLAC, ".ogg": OggVorbis, ".opus": OggOpus}[ext](path)
    tags = audio.tags or {}
    out = {key: list(tags[name]) for key, name in
           (("title", "title"), ("artist", "artist"), ("album", "album"), ("album_artist", "albumartist"),
            ("track", "tracknumber"), ("disc", "discnumber")) if name in tags}
    pictures = len(audio.pictures) if ext == ".flac" else len(tags.get("metadata_block_picture", []))
    return out, pictures


def _id3_or_none(path):
    try:
        return ID3(path, load_v1=False)
    except mutagen.id3.ID3NoHeaderError:
        return None


def check_file(f):
    """Returns a list of problems with one generated file; empty means it matches the spec."""
    path = MESSY / f["path"]
    kind = f.get("kind")
    if kind == "link":
        return [] if path.is_symlink() and os.readlink(path) == f["target"] else ["not the expected link"]
    if not path.exists():
        return ["missing"]
    if f.get("mode") == "unreadable":
        return [] if not os.access(path, os.R_OK) else ["still readable"]
    if kind in ("text", "image"):
        return [] if path.stat().st_size > 0 else ["empty"]
    if f.get("content") == "garbage":
        return [] if path.stat().st_size == GARBAGE_BYTES else ["wrong size"]
    if f.get("content") == "empty":
        return [] if path.stat().st_size == 0 else ["not empty"]

    problems = []
    if mutagen.File(path) is None:
        return ["not readable as audio"]
    tag = f.get("tag", "id3v2.4")
    if tag == "id3v1":
        if _id3_or_none(path) is not None:
            problems.append("has an ID3v2 tag")
        v1 = read_id3v1(path) or {}
        for key in ("title", "artist", "album"):
            if v1.get(key) != f.get(key, ""):
                problems.append(f"ID3v1 {key} is {v1.get(key)!r}")
        return problems
    tags, pictures = read_tags(path, f)
    if tag == "none":
        return [f"has tags {sorted(tags)}"] if tags or pictures else []
    for key in ("title", "artist", "album", "album_artist", "track", "disc"):
        if key in f and tags.get(key) != [str(v) for v in as_list(f[key])]:
            problems.append(f"{key} reads {tags.get(key)!r}")
        if key not in f and key in tags:
            problems.append(f"unexpected {key} {tags[key]!r}")
    if pictures != (1 if "art" in f else 0):
        problems.append(f"{pictures} embedded pictures")
    if tag == "id3v1+id3v2":
        v1 = read_id3v1(path) or {}
        if v1.get("title") != f["id3v1"]["title"]:
            problems.append(f"ID3v1 title is {v1.get('title')!r}")
    if f.get("encode_as") and path.suffix.lower() == ".mp3":
        if ID3(path, load_v1=False)["TIT2"].encoding != 0:
            problems.append("title tag not marked Latin-1")
    return problems


def remove_tree(folder):
    if not folder.exists():
        return
    for p in folder.rglob("*"):
        if not p.is_symlink() and p.is_file():
            p.chmod(0o644)
    shutil.rmtree(folder)


def make_messy():
    spec = tomllib.loads(SPEC.read_text())
    remove_tree(MESSY)
    MESSY.mkdir(parents=True)
    files = [f for case in spec["case"] for f in case.get("file", [])]
    with tempfile.TemporaryDirectory() as tmp:
        art_cache = ArtCache(Path(tmp))
        for f in files:
            build_file(f, art_cache)

    print("Checks")
    failures = 0
    for case in spec["case"]:
        problems = [(f["path"], p) for f in case.get("file", []) for p in check_file(f)]
        failures += bool(problems)
        print(f"  {'FAIL' if problems else 'PASS'}  {case['id']}  ({len(case.get('file', []))} files)")
        for path, problem in problems:
            print(f"        {path}: {problem}")
    print(f"{failures} failure(s)")
    return 1 if failures else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--messy", action="store_true", help="build test-data/messy/")
    args = parser.parse_args()
    if not args.messy:
        parser.error("choose a library to build: --messy")
    sys.exit(make_messy())


if __name__ == "__main__":
    main()
