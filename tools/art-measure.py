#!/usr/bin/env python3
"""Art memory on the big library (step 4.5, docs/design.md section 16).

Starts target/release/calando on test-data/big (about 1,700 albums) with an empty art cache,
waits until the thumbnails are made, then pages the album grid down to the last card and back
up with XTest keys, and samples PSS (the process's share of memory) at the top, at the bottom
and back at the top. On quit the app prints its own counts (CALANDO_ART_STATS): thumbnails
loaded and dropped, and the most bytes held. Art is within budget when the peak stays at or
under 16 MB and PSS does not keep growing while scrolling.

Run outside the sandbox (X display, session D-Bus, PipeWire), with nobody using the desktop:
keys are sent only while Calando's window is active.

    python3 tools/art-measure.py [--warm]

With --warm the app first runs once to scan and make the thumbnails, quits, and the
measurement is taken on a second start, so the first scan's memory is not counted.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atspi  # noqa: E402
import xtest  # noqa: E402
from atspi import Atspi  # noqa: E402
from audio import SINK, VirtualOutputs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "calando"
LIBRARY = ROOT / "test-data" / "big"


def pss_mb(pid):
    rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
    return int(next(l.split()[1] for l in rollup.splitlines() if l.startswith("Pss:"))) / 1024


def own_app(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    return None


def focused_name(app):
    for a, _ in atspi.walk(app):
        if atspi.states(a).contains(Atspi.StateType.FOCUSED):
            return a.get_name()
    return None


def active(app):
    f = atspi.frame_of(app)
    return f is not None and atspi.states(f).contains(Atspi.StateType.ACTIVE)


def send(app, combo):
    if not active(app):
        sys.exit(f"Calando's window is not active; {combo} not sent")
    xtest.key(combo)
    time.sleep(0.12)


def settled(folder, quiet=3.0, timeout=180):
    """Waits until the number of thumbnails stops changing."""
    last, since, start = -1, time.time(), time.time()
    while time.time() - start < timeout:
        n = len(list(folder.glob("*.jpg"))) if folder.exists() else 0
        if n != last:
            last, since = n, time.time()
        elif n > 0 and time.time() - since >= quiet:
            return n
        time.sleep(0.5)
    return last


def page_until_still(app, key):
    """Presses the key until focus stops moving; gives the number of presses."""
    presses, same = 0, 0
    previous = focused_name(app)
    while same < 2 and presses < 2000:
        send(app, key)
        presses += 1
        now = focused_name(app)
        same = same + 1 if now == previous else 0
        previous = now
    return presses


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--warm", action="store_true", help="measure on a second start")
    args = parser.parse_args()
    for path in (BINARY, LIBRARY):
        if not path.exists():
            sys.exit(f"{path} is missing")
    result = {"warm": args.warm}
    with tempfile.TemporaryDirectory() as home, VirtualOutputs((SINK,)), \
            atspi.accessibility_enabled(), xtest.closed():
        (Path(home) / "calando").mkdir()
        (Path(home) / "calando" / "config.toml").write_text(f'music_folders = ["{LIBRARY}"]\n')
        env = dict(os.environ, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home, XDG_CACHE_HOME=home,
                   SLINT_BACKEND="winit-software", CALANDO_ART_STATS="1")
        errors = Path(home) / "errors.txt"
        if args.warm:
            first = subprocess.Popen([str(BINARY)], env=env, stderr=subprocess.DEVNULL)
            try:
                app = atspi.wait_for(lambda: own_app(first.pid), 15)
                result["thumbnails_first_run"] = settled(Path(home) / "calando" / "art")
                if app is None or not atspi.wait_for(lambda: active(app), 5):
                    sys.exit("first run: window not active")
                send(app, "ctrl+q")
                first.wait(timeout=10)
            finally:
                if first.poll() is None:
                    first.terminate()
                    first.wait(timeout=10)
        proc = subprocess.Popen([str(BINARY)], env=env, stderr=errors.open("w"))
        try:
            app = atspi.wait_for(lambda: own_app(proc.pid), 15)
            if app is None:
                sys.exit("window never registered with AT-SPI")
            result["thumbnails"] = settled(Path(home) / "calando" / "art")
            time.sleep(3)
            result["top_pss_mb"] = round(pss_mb(proc.pid), 1)
            atspi.wait_for(lambda: active(app), 5)
            for _ in range(6):
                if (focused_name(app) or "").count(",") >= 1 and focused_name(app) != "Library, current page":
                    break
                send(app, "F6")
            result["first_card"] = focused_name(app)
            start = time.time()
            result["presses_down"] = page_until_still(app, "Page_Down")
            result["scroll_down_s"] = round(time.time() - start, 1)
            result["last_card"] = focused_name(app)
            time.sleep(2)
            result["bottom_pss_mb"] = round(pss_mb(proc.pid), 1)
            result["presses_up"] = page_until_still(app, "Page_Up")
            time.sleep(2)
            result["back_top_pss_mb"] = round(pss_mb(proc.pid), 1)
            send(app, "ctrl+q")
            proc.wait(timeout=10)
            result["app_report"] = [l for l in errors.read_text().splitlines() if l.startswith("art:")]
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
