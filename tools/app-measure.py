#!/usr/bin/env python3
"""The whole app on the big library (steps 4.11 and 5.11, docs/build-plan.md).

Starts target/release/calando on test-data/big plus test-data/sounds/gapless/flac (20,004
tracks) with empty temporary config, data and cache folders, waits for the scan and the
thumbnails, then goes through every page with XTest keys: the album grid paged to its last
card and back, the Tracks tab to its end and back, a track played from the Tracks tab (so
"Next from" holds every track), a search with its results, an album page, the queue panel
scrolled to its end and back, and the Now playing tab. Then it plays the gapless test album
(30 s tracks; the big library's are 3 s) from its page and samples PSS (the process's share
of memory) and CPU once a second for 60 s with the window idle and the side panel open on
Now playing, presses Next ten times to time the queue panel's rebuild (CALANDO_QUEUE_STATS),
and quits.

Step 5.11: a first Calando only scans. Its database then gets a playlist of 5,000 tracks in a
folder and 100,000 plays over three years, every file is marked to be read again and the
thumbnails are deleted, so the measured Calando does a full scan too, as in step 4.11. Before
the pages above it goes through Home, its "Show all" pages, the playlist, the folder, the
Artists tab, an artist's page, the problems and the play history, and times opening Home.
--plain leaves all that out, as step 4.11 measured.

At each stage it gives PSS split into the heap, other anonymous memory and the biggest
files mapped, to show where the memory goes.

Run outside the sandbox (X display, session D-Bus, PipeWire), with nobody using the desktop:
keys are sent only while Calando's window is active.

    python3 tools/app-measure.py [--env NAME=VALUE ...] [--idle 60]

--env sets extra variables for Calando, such as SLINT_SCALE_FACTOR=2 or
GLIBC_TUNABLES=glibc.malloc.arena_max=1, to compare runs.
"""

import argparse
import json
import os
import random
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atspi  # noqa: E402
import xtest  # noqa: E402
from atspi import Atspi, find, wait_for  # noqa: E402
from audio import SINK, VirtualOutputs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "calando"
FOLDERS = [ROOT / "test-data" / "big", ROOT / "test-data" / "sounds" / "gapless" / "flac"]
TICK = os.sysconf("SC_CLK_TCK")
PLAYLIST, PLAYS = 5_000, 100_000
LANDMARKS = ("Top bar", "Sidebar", "Main area", "Side panel", "Status", "Player")


class NotActive(Exception):
    pass


def own_app(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    return None


def active(app):
    f = atspi.frame_of(app)
    return f is not None and atspi.states(f).contains(Atspi.StateType.ACTIVE)


def send(app, combo, pause=0.12):
    if not active(app):
        raise NotActive(combo)
    xtest.key(combo)
    time.sleep(pause)


def focused_name(app):
    a = focused(app)
    return a.get_name() if a is not None else None


def landmark(app, name):
    return next((a for a, _ in atspi.walk(app) if a.get_name() == name and a.get_role_name()
                 in ("landmark", "section", "panel", "filler", "navigation", "banner", "main",
                     "content info", "complementary")), None)


def landmark_of(a):
    while a is not None:
        if (a.get_name() or "") in LANDMARKS and a.get_role_name() != "push button":
            return a.get_name()
        a = a.get_parent()
    return None


def focused(app):
    for a, _ in atspi.walk(app):
        if atspi.states(a).contains(Atspi.StateType.FOCUSED):
            return a
    return None


def focus_region(app, name):
    """F6 until focus is inside the named region, as in tools/ui-check.py."""
    for _ in range(len(LANDMARKS) + 1):
        if landmark_of(focused(app)) == name:
            return True
        send(app, "F6")
        wait_for(lambda: landmark_of(focused(app)) is not None, 1)
    return landmark_of(focused(app)) == name


def until_still(app, key, limit=3000):
    """Presses the key until focus stops moving; gives the number of presses."""
    presses, same, previous = 0, 0, focused_name(app)
    while same < 2 and presses < limit:
        send(app, key)
        presses += 1
        now = focused_name(app)
        same = same + 1 if now == previous else 0
        previous = now
    return presses


def pss_mb(pid):
    rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
    return int(next(l.split()[1] for l in rollup.splitlines() if l.startswith("Pss:"))) / 1024


def breakdown(pid, top=6):
    """PSS in MB by mapping: [heap], anonymous, and the biggest files."""
    totals, name = Counter(), None
    for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
        first = line.split(maxsplit=1)[0]
        if "-" in first and not first.endswith(":"):
            parts = line.split(maxsplit=5)
            name = parts[5].strip() if len(parts) == 6 else "[anonymous]"
            if name.startswith("/"):
                name = Path(name).name
        elif first == "Pss:":
            totals[name] += int(line.split()[1])
    out = {k: round(totals.pop(k, 0) / 1024, 1) for k in ("[heap]", "[anonymous]")}
    out.update({k: round(v / 1024, 1) for k, v in totals.most_common(top)})
    out["rest"] = round(sum(v for k, v in totals.items() if k not in out) / 1024, 1)
    return out


def cpu_seconds(pid):
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(stat[11]) + int(stat[12])) / TICK


def settled(folder, quiet=3.0, timeout=240):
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


def playing_title(app):
    player = landmark(app, "Player")
    group = find(player, prefix="Now playing: ") if player else None
    return group.get_name() if group is not None else None


def seed(database):
    """The playlist, the plays, and every file to be read again."""
    pick = random.Random(511)
    db = sqlite3.connect(database)
    tracks = [t for t, in db.execute("SELECT id FROM tracks WHERE position IS NOT NULL ORDER BY position")]
    now = int(time.time() * 1000)
    folder = db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                        "VALUES ('folder', 'Measured', NULL, 0)").lastrowid
    playlist = db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                          "VALUES ('playlist', 'Five thousand', ?, 0)", (folder,)).lastrowid
    db.executemany("INSERT INTO playlist_entries (playlist, place, track_id, added_ms) VALUES (?, ?, ?, ?)",
                   [(playlist, n, t, now) for n, t in enumerate(pick.sample(tracks, PLAYLIST))])
    # Some tracks are played far more than others, as in real life; all of them at times.
    weights = [1 / (n + 10) for n in range(len(tracks))]
    pick.shuffle(weights)
    played = pick.choices(tracks, weights, k=PLAYS)
    ages = sorted((pick.random() * 3 * 365 * 86_400_000 for _ in played), reverse=True)
    origins = pick.choices(["album", "chosen", "automatic", "playlist"], [4, 2, 3, 1], k=PLAYS)
    db.executemany("INSERT INTO plays (track_id, played_ms, origin, playlist) VALUES (?, ?, ?, ?)",
                   [(t, now - int(age), o, playlist if o == "playlist" else None)
                    for t, age, o in zip(played, ages, origins)])
    db.execute("UPDATE tracks SET read_again = 1 WHERE position IS NOT NULL")
    db.commit()
    db.close()


def keys_until(app, key, prefix, limit=40):
    for _ in range(limit):
        if (focused_name(app) or "").startswith(prefix):
            return True
        send(app, key)
    raise LookupError(f"{key} never reached {prefix!r}, but {focused_name(app)!r}")


def into_tab(app, name):
    """Opens a tab of the Library, with focus on what it holds."""
    from_sidebar(app, "Library")
    tab = wait_for(lambda: find(app, roles={"page tab"}, name=name), 3)
    atspi.do_action(tab, *atspi.OPERATE_ACTIONS)
    time.sleep(0.5)
    focus_region(app, "Main area")
    for _ in range(8):
        a = focused(app)
        if a is not None and a.get_role_name() in ("list item", "table row", "tree item"):
            return
        send(app, "Tab", 0.3)
    raise LookupError(f"no item of the {name} tab took focus, but {focused_name(app)!r}")


def from_sidebar(app, prefix):
    focus_region(app, "Sidebar")
    keys_until(app, "Up", "Home")
    keys_until(app, "Down", prefix)
    send(app, "Return", 1.0)
    focus_region(app, "Main area")


def go_through_new_pages(app, stage, pid):
    from_sidebar(app, "Library")
    opening = []
    for _ in range(5):
        used, start = cpu_seconds(pid), time.monotonic()
        send(app, "alt+Home", 0)
        wait_for(lambda: find(app, name="Home, current page"), 5)
        shown = time.monotonic() - start
        time.sleep(1.5)
        opening.append({"shown_ms": round(1000 * shown), "cpu_ms": round(1000 * (cpu_seconds(pid) - used))})
        send(app, "alt+Left", 1.0)
    send(app, "alt+Home", 1.5)
    until_still(app, "Down", 40)
    stage("home", focused=focused_name(app), opening=opening)
    for name in ("Show all recently played", "Show all recently added", "Show all most played albums",
                 "Show all most played tracks"):
        from_sidebar(app, "Library")
        send(app, "alt+Home", 1.5)
        focus_region(app, "Main area")
        if name.endswith("albums"):
            keys_until(app, "Tab", "Most played albums, time span")
            send(app, "Return", 0.5)
            keys_until(app, "Down", "All time")
            send(app, "Return", 1.5)
        keys_until(app, "Tab", name)
        send(app, "Return", 1.0)
        first = focused_name(app)
        presses = until_still(app, "Page_Down")
        stage(name, first=first, last=focused_name(app), presses_down=presses)
        until_still(app, "Page_Up")

    from_sidebar(app, "Five thousand")
    keys_until(app, "Down", "1, ")
    send(app, "End", 1.0)
    last = focused_name(app)
    until_still(app, "Page_Up", 200)
    stage("playlist of 5,000", last=last)
    from_sidebar(app, "Measured")
    stage("folder", focused=focused_name(app))

    into_tab(app, "Artists")
    first = focused_name(app)
    presses = until_still(app, "Page_Down")
    stage("artists tab", first=first, last=focused_name(app), presses_down=presses)
    until_still(app, "Page_Up")
    send(app, "Return", 1.5)
    until_still(app, "Down", 200)
    stage("artist page", focused=focused_name(app))

    problems = find(app, prefix="Problems, ")
    if problems is not None:
        from_sidebar(app, "Problems")
        send(app, "End", 1.0)
        stage("problems", problems=problems.get_name(), focused=focused_name(app))

    send(app, "F9", 1.0)
    history = find(app, name="Show history")
    if history is not None:
        atspi.do_action(history, *atspi.OPERATE_ACTIONS)
        time.sleep(1)
    stage("play history", found=history is not None)
    if history is not None:
        atspi.do_action(history, *atspi.OPERATE_ACTIONS)
        time.sleep(0.5)
    send(app, "F9", 0.5)


def go_through_pages(app, stage):
    into_tab(app, "Albums")
    stage("grid", presses_down=until_still(app, "Page_Down"))
    until_still(app, "Page_Up")

    into_tab(app, "Tracks")
    send(app, "End", 1.0)
    send(app, "Home", 1.0)
    stage("tracks tab", focused=focused_name(app))

    send(app, "Return", 1.5)
    stage("playing from the Tracks tab", playing=playing_title(app))

    send(app, "ctrl+l", 0.3)
    for ch in "rain":
        send(app, ch)
    time.sleep(1.5)
    send(app, "Down", 0.5)
    send(app, "End", 1.0)
    stage("search results", focused=focused_name(app))

    send(app, "Escape", 0.5)
    into_tab(app, "Albums")
    send(app, "Return", 1.5)
    stage("album page", focused=focused_name(app))
    send(app, "alt+Left", 1.0)

    send(app, "F9", 1.0)
    focus_region(app, "Side panel")
    for _ in range(5):
        a = focused(app)
        if a is None or landmark_of(a) != "Side panel" or (
                a.get_role_name() == "list item" and "next from" in (a.get_name() or "")):
            break
        send(app, "Tab", 0.2)
    send(app, "End", 1.0)
    send(app, "Home", 1.0)
    stage("queue panel", focused=focused_name(app))

    send(app, "ctrl+Page_Down", 1.5)
    stage("now playing tab", focused=focused_name(app))
    focus_region(app, "Main area")


def play_long_album(app):
    """Plays the four 30 s tracks of the gapless test album from its page, so the idle sample
    has about one track change a minute, as in step 1.5."""
    send(app, "ctrl+l", 0.3)
    for ch in "gapless":
        send(app, ch)
    time.sleep(1.5)
    send(app, "Down", 0.5)
    send(app, "Return", 1.5)
    send(app, "Return", 1.5)
    title = wait_for(lambda: "Sweep part" in (playing_title(app) or ""), 5)
    focus_region(app, "Main area")
    return playing_title(app) if title else None


def idle_playing(pid, seconds):
    pss, cpu = [], []
    last = cpu_seconds(pid), time.monotonic()
    for _ in range(seconds):
        time.sleep(1)
        used, now = cpu_seconds(pid), time.monotonic()
        pss.append(pss_mb(pid))
        cpu.append(100 * (used - last[0]) / (now - last[1]))
        last = used, now
    return {
        "pss_peak_mb": round(max(pss), 1),
        "pss_steady_mb": round(statistics.median(pss[len(pss) // 2:]), 1),
        "cpu_avg": round(statistics.mean(cpu), 2),
        "cpu_max": round(max(cpu), 1),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--env", action="append", default=[], metavar="NAME=VALUE")
    parser.add_argument("--idle", type=int, default=60)
    parser.add_argument("--plain", action="store_true", help="without the playlist, the plays and their pages")
    args = parser.parse_args()
    for path in (BINARY, *FOLDERS):
        if not path.exists():
            sys.exit(f"{path} is missing")
    extra = dict(e.split("=", 1) for e in args.env)
    result = {"env": extra, "stages": []}
    with tempfile.TemporaryDirectory() as home, VirtualOutputs((SINK,)), \
            atspi.accessibility_enabled(), xtest.closed():
        (Path(home) / "calando").mkdir()
        listed = ", ".join(f'"{f}"' for f in FOLDERS)
        (Path(home) / "calando" / "config.toml").write_text(f"music_folders = [{listed}]\n")
        env = dict(os.environ, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home, XDG_CACHE_HOME=home,
                   SLINT_BACKEND="winit-software", CALANDO_ART_STATS="1",
                   CALANDO_QUEUE_STATS="1", **extra)
        errors = Path(home) / "errors.txt"
        art = Path(home) / "calando" / "art"
        if not args.plain:
            first = subprocess.Popen([str(BINARY)], env=env, stderr=subprocess.DEVNULL)
            try:
                app = wait_for(lambda: own_app(first.pid), 15)
                settled(art)
                time.sleep(3)
                send(app, "ctrl+q")
                first.wait(timeout=10)
            finally:
                if first.poll() is None:
                    first.kill()
                    first.wait()
            seed(Path(home) / "calando" / "library.db")
            shutil.rmtree(art)
        start = time.monotonic()
        proc = subprocess.Popen([str(BINARY)], env=env, stderr=errors.open("w"))

        def stage(name, **facts):
            time.sleep(1)
            result["stages"].append({"stage": name, "region": landmark_of(focused(app)),
                                     "pss_mb": round(pss_mb(proc.pid), 1),
                                     "breakdown": breakdown(proc.pid), **facts})

        try:
            app = wait_for(lambda: own_app(proc.pid), 15)
            if app is None:
                sys.exit("window never registered with AT-SPI")
            result["registered_s"] = round(time.monotonic() - start, 2)
            result["thumbnails"] = settled(art)
            result["settled_s"] = round(time.monotonic() - start, 1)
            time.sleep(3)
            stage("start")
            if not wait_for(lambda: active(app), 5):
                sys.exit("Calando's window is not active")
            if not args.plain:
                go_through_new_pages(app, stage, proc.pid)
            go_through_pages(app, stage)
            result["idle_track"] = play_long_album(app)
            if result["idle_track"] is None:
                result["error"] = "the gapless album did not play"
            result["idle_playing"] = idle_playing(proc.pid, args.idle)
            result["playing"] = playing_title(app)
            for _ in range(10):
                send(app, "ctrl+Right", 1.0)
            stage("after ten Next presses")
            send(app, "ctrl+q")
            proc.wait(timeout=10)
        except NotActive as e:
            result["error"] = f"window not active; {e} not sent"
        except LookupError as e:
            result["error"] = str(e)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
        result["app_report"] = [l for l in errors.read_text().splitlines()
                                if l.startswith(("art:", "queue:"))]
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
