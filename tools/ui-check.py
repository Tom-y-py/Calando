#!/usr/bin/env python3
"""UI check for Calando's thin window (step 1.5), through AT-SPI.

Starts target/release/calando with a temporary config whose music folder is
test-data/sounds/gapless/flac (four 30 s tracks, "Sweep part 1" to "4"), with
sound going to a silent PipeWire output, then checks: a track row found by name
starts that track; the playing title shows it; Play/Pause pauses and resumes;
Next changes the title. Run outside the sandbox (session D-Bus, X display,
PipeWire). Build first: cargo build --release -p calando-desktop

    python3 tools/ui-check.py [--dump]
"""

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atspi  # noqa: E402
from atspi import Atspi, find, operate, report, wait_for  # noqa: E402
from audio import SINK, VirtualOutputs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "calando"
FOLDER = ROOT / "test-data" / "sounds" / "gapless" / "flac"
PLAYING = "Playing: "


def own_app(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    return None


def playing_title(app):
    label = find(app, prefix=PLAYING)
    return label.get_name()[len(PLAYING):] if label else None


def title_becomes(app, title, timeout=5):
    return wait_for(lambda: playing_title(app) == title, timeout)


def press(app, name, step):
    button = wait_for(lambda: find(app, roles={"button", "push button"}, name=name))
    if not button:
        return report(step, False, f"no {name!r} button")
    error, _ = operate(app, button)
    return error is None or report(step, False, error)


def run_checks(app):
    row = wait_for(lambda: find(app, roles={"button", "push button"}, prefix="Sweep part 2,"), 15)
    if not report("track row found by name", row is not None):
        return
    error, how = operate(app, row)
    if not report("track row started", error is None, error or how):
        return
    report("playing title shows the track", title_becomes(app, "Sweep part 2"),
           f"title is {playing_title(app)!r}")

    if press(app, "Pause", "Pause"):
        report("Pause: button turns to Play",
               wait_for(lambda: find(app, roles={"button", "push button"}, name="Play")))
    if press(app, "Play", "Play"):
        report("Play: button turns to Pause",
               wait_for(lambda: find(app, roles={"button", "push button"}, name="Pause")))

    if press(app, "Next", "Next"):
        report("Next changes the title to the next track", title_becomes(app, "Sweep part 3"),
               f"title is {playing_title(app)!r}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dump", action="store_true", help="print the AT-SPI tree at the end")
    args = parser.parse_args()
    for path, hint in ((BINARY, "cargo build --release -p calando-desktop"),
                       (FOLDER, "python3 tools/make-test-sounds.py")):
        if not path.exists():
            sys.exit(f"{path} is missing; run: {hint}")

    with tempfile.TemporaryDirectory() as config_home:
        (Path(config_home) / "calando").mkdir()
        (Path(config_home) / "calando" / "config.toml").write_text(
            f'music_folders = ["{FOLDER}"]\n')
        env = dict(os.environ, XDG_CONFIG_HOME=config_home, XDG_DATA_HOME=config_home,
                   SLINT_BACKEND="winit-software")
        with VirtualOutputs((SINK,)), atspi.accessibility_enabled():
            proc = subprocess.Popen([str(BINARY)], env=env)
            try:
                app = wait_for(lambda: own_app(proc.pid), 10)
                if report("window registered with AT-SPI", app is not None):
                    run_checks(app)
                    if args.dump:
                        atspi.dump(app)
            finally:
                proc.terminate()
                proc.wait(timeout=10)

    print("ALL PASS" if atspi.all_passed() else "SOME FAILED")
    sys.exit(0 if atspi.all_passed() else 1)


if __name__ == "__main__":
    main()
