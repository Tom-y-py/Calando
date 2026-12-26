#!/usr/bin/env python3
"""UI check for Calando's window, through AT-SPI, with keys and mouse buttons sent by XTest.

Starts target/release/calando with a temporary config whose music folders are
a copy of test-data/sounds/gapless/flac (four 30 s tracks, "Sweep part 1" to "4",
artist "Calando Test", no art), six one-track albums made from it with art (see
EXTRA), and a temporary folder holding one broken file, so the last scan has a
failed file and the status strip stays. Sound goes to a silent PipeWire output.
Keys are sent only while Calando's window is the active one. Until the album page
of step 4.6, a track is reached by playing its album and pressing Next.

Step 4.3 checks: landmarks and their F6 order, Back and Forward with no history,
the Space rule, the search field keys, the window title, the narrow sidebar, the
main menu and Ctrl+Q. Step 1.5 checks are kept: an album plays, Pause/Play, Next.
Step 4.5 checks: the album grid's names, keys, sort, card menu and playing mark.

Sizes are checked in pixels at a scale factor of 1.

Run outside the sandbox (session D-Bus, X display, PipeWire). Build first:
cargo build --release -p calando-desktop

    python3 tools/ui-check.py [--dump]
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from mutagen.flac import FLAC, Picture

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atspi  # noqa: E402
import xtest  # noqa: E402
from atspi import Atspi, GLib, find, operate, report, states, wait_for  # noqa: E402
from audio import SINK, VirtualOutputs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "calando"
FOLDER = ROOT / "test-data" / "sounds" / "gapless" / "flac"
PLAYING = "Now playing: "
ALBUM = "Gapless Sweep (flac)"
ARTIST = "Calando Test"
# Artist, album, year and art colour of the extra one-track albums. By artist the grid is
# Gapless Sweep, Zinc Hours, Amber Road, Quiet Field, Morning Tide, Copper Sky, Lantern Bay;
# at 1280 px wide it has 5 columns.
EXTRA = [
    ("Delta Ash", "Zinc Hours", 2003, "336699"),
    ("Echo Birch", "Amber Road", 2006, "996633"),
    ("Fern Cole", "Quiet Field", 2001, "339966"),
    ("Grove Dale", "Morning Tide", 2005, "663399"),
    ("Harbor Elm", "Copper Sky", 2002, "993366"),
    ("Iris Fox", "Lantern Bay", 2004, "669933"),
]
BY_ARTIST = [ALBUM, "Zinc Hours", "Amber Road", "Quiet Field", "Morning Tide", "Copper Sky",
             "Lantern Bay"]
COLUMNS = 5
BUTTON = {"button", "push button"}
LANDMARKS = ("Top bar", "Sidebar", "Main area", "Side panel", "Status", "Player")
# The broken file is a failed file; the test album has no art, a second problem.
PROBLEMS = "Problems, 2"
STATUS = "1 file failed"


class NotActive(Exception):
    pass


def own_app(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    return None


def has(a, state):
    return states(a).contains(state)


def frame(app):
    return atspi.frame_of(app)


def send(app, combo):
    """Send keys only while Calando's window is active, then give the window time to act."""
    f = frame(app)
    if not f or not has(f, Atspi.StateType.ACTIVE):
        raise NotActive(combo)
    xtest.key(combo)
    time.sleep(0.15)


def focused(app):
    for a, _ in atspi.walk(app):
        if has(a, Atspi.StateType.FOCUSED):
            return a
    return None


def landmark_of(a):
    while a is not None:
        if (a.get_name() or "") in LANDMARKS and a.get_role_name() != "push button":
            return a.get_name()
        a = a.get_parent()
    return None


def focus_landmark(app):
    return landmark_of(focused(app))


def focus_name(app):
    f = focused(app)
    return f.get_name() if f else None


def landmark(app, name):
    return next((a for a, _ in atspi.walk(app) if a.get_name() == name and a.get_role_name()
                 in ("landmark", "section", "panel", "filler", "navigation", "banner", "main",
                     "content info", "complementary")), None)


def extents(a):
    return a.get_component_iface().get_extents(Atspi.CoordType.SCREEN)


def enabled(a):
    return has(a, Atspi.StateType.ENABLED) or has(a, Atspi.StateType.SENSITIVE)


def playing_title(app):
    group = find(app, prefix=PLAYING)
    return group.get_name()[len(PLAYING):].split(" by ")[0] if group else None


def button(app, name):
    return find(app, roles=BUTTON | {"toggle button"}, name=name)


def seek_bar(app):
    return next((a for a in atspi.find_all(app, roles={"slider"}) if " of " in (a.get_name() or "")),
                None)


def seek_seconds(app):
    """The seek bar's position in seconds, from its name "1:23 of 4:56"."""
    bar = seek_bar(app)
    if bar is None:
        return None
    minutes, seconds = bar.get_name().split(" of ")[0].split(":")
    return int(minutes) * 60 + int(seconds)


def volume_name(app):
    bar = find(app, roles={"slider"}, prefix="Volume ")
    return bar.get_name() if bar else None


def checked(a):
    return a is not None and (has(a, Atspi.StateType.CHECKED) or has(a, Atspi.StateType.PRESSED))


def pause_now(app):
    """Pause through the Pause button, so seek checks are exact and no track ends meanwhile."""
    pause = button(app, "Pause")
    if pause:
        atspi.do_action(pause, *atspi.OPERATE_ACTIONS)
    return wait_for(lambda: button(app, "Play") is not None, 3)


def card(app, album):
    return find(app, roles={"list item"}, prefix=album + ",")


def focus_starts(app, prefix):
    return (focus_name(app) or "").startswith(prefix)


def play_track(app, n):
    """Plays the test album from its card, then Next until "Sweep part n" plays."""
    found = wait_for(lambda: card(app, ALBUM), 5)
    if found is None:
        return False
    atspi.do_action(found, *atspi.OPERATE_ACTIONS)
    if not title_becomes(app, "Sweep part 1"):
        return False
    for k in range(2, n + 1):
        atspi.do_action(button(app, "Next"), *atspi.OPERATE_ACTIONS)
        if not title_becomes(app, f"Sweep part {k}"):
            return False
    return True


def title_becomes(app, title, timeout=5):
    return wait_for(lambda: playing_title(app) == title, timeout)


def play_button(app):
    return find(app, roles=BUTTON, name="Pause") or find(app, roles=BUTTON, name="Play")


def window_title(app):
    f = frame(app)
    return f.get_name() if f else None


def press(app, name, step):
    button = wait_for(lambda: find(app, roles=BUTTON, name=name))
    if not button:
        return report(step, False, f"no {name!r} button")
    error, _ = operate(app, button)
    return error is None or report(step, False, error)


def focus_region(app, name):
    """Move focus with F6 until it is in the named region. AT-SPI's grab_focus cannot be used:
    in Slint 1.19 it always focuses the window's first focusable item."""
    for _ in range(len(LANDMARKS) + 1):
        if focus_landmark(app) == name:
            return True
        send(app, "F6")
        wait_for(lambda: focus_landmark(app) is not None, 1)
    return focus_landmark(app) == name


def search_field(app):
    return find(app, name="Search your library")


def field_text(field):
    return atspi.label_text(field)


def clear_field(app):
    button = find(app, roles=BUTTON, name="Clear search")
    if button:
        atspi.do_action(button, *atspi.OPERATE_ACTIONS)
    wait_for(lambda: field_text(search_field(app)) == "")


def check_frame(app):
    for name in ("Top bar", "Sidebar", "Main area", "Status", "Player"):
        report(f"landmark {name!r}", wait_for(lambda: landmark(app, name), 10) is not None)
    report("no side panel while it is closed", landmark(app, "Side panel") is None)
    for name in ("Back", "Forward"):
        b = find(app, roles=BUTTON, name=name)
        report(f"{name} button, disabled with no history", b is not None and not enabled(b),
               "missing" if b is None else "")
    field = search_field(app)
    report("search field named 'Search your library'", field is not None,
           field.get_role_name() if field else "")
    report("sidebar: 'Library, current page'", find(app, name="Library, current page") is not None)
    report(f"sidebar: {PROBLEMS!r}", wait_for(lambda: find(app, name=PROBLEMS), 10) is not None)
    status = wait_for(lambda: find(app, name=STATUS), 10)
    report(f"status strip says {STATUS!r}", status is not None)
    report("window title is 'Calando' with nothing playing", window_title(app) == "Calando",
           repr(window_title(app)))
    report("track info reads 'Nothing playing'", find(app, name="Nothing playing") is not None)
    for name in ("Previous", "Play", "Next"):
        b = button(app, name)
        report(f"{name} disabled with an empty queue", b is not None and not enabled(b),
               "missing" if b is None else "")
    for name in ("Repeat: off", "Mute", "Now playing", "Queue"):
        report(f"button {name!r}", button(app, name) is not None)
    report("volume reads 'Volume 100 percent'",
           wait_for(lambda: volume_name(app) == "Volume 100 percent"), repr(volume_name(app)))
    report("seek bar reads '0:00 of 0:00'", seek_bar(app) is not None
           and seek_bar(app).get_name() == "0:00 of 0:00")


def check_regions(app):
    first = wait_for(lambda: focus_starts(app, ALBUM + ","), 10)
    report("starting focus on the first album card", first, repr(focus_name(app)))

    order = ["Status", "Player", "Top bar", "Sidebar", "Main area"]
    seen = []
    for _ in order:
        send(app, "F6")
        wait_for(lambda: focus_landmark(app) not in (seen[-1:] or ["Main area"]), 2)
        seen.append(focus_landmark(app))
    report("F6 order: Status, Player, Top bar, Sidebar, Main area", seen == order, str(seen))

    send(app, "shift+F6")
    back = wait_for(lambda: focus_landmark(app) == "Sidebar", 2)
    send(app, "F6")
    forth = wait_for(lambda: focus_landmark(app) == "Main area", 2)
    report("Shift+F6 goes back a region, F6 forward again", back and forth,
           repr(focus_landmark(app)))

    send(app, "Right")
    send(app, "Right")
    third = wait_for(lambda: focus_starts(app, "Amber Road,"), 2)
    for _ in order:
        send(app, "F6")
    back_on_third = wait_for(lambda: focus_starts(app, "Amber Road,"), 2)
    report("F6 round trip returns to the card that had focus", third and back_on_third,
           repr(focus_name(app)))


def check_playing(app):
    found = wait_for(lambda: card(app, ALBUM), 15)
    if not report("album card found by name", found is not None):
        return False
    error, how = operate(app, found)
    if not report("album card started", error is None, error or how):
        return False
    report("playing title shows the album's first track", title_becomes(app, "Sweep part 1"),
           f"title is {playing_title(app)!r}")
    check_now_playing(app)
    expected = f"Sweep part 1 - {ARTIST} - Calando"
    report("window title follows the playing track",
           wait_for(lambda: window_title(app) == expected), repr(window_title(app)))

    if press(app, "Pause", "Pause"):
        report("Pause: button turns to Play",
               wait_for(lambda: find(app, roles=BUTTON, name="Play")))
        report("window title is 'Calando' while paused",
               wait_for(lambda: window_title(app) == "Calando"), repr(window_title(app)))
    if press(app, "Play", "Play"):
        report("Play: button turns to Pause",
               wait_for(lambda: find(app, roles=BUTTON, name="Pause")))
    if press(app, "Next", "Next"):
        report("Next changes the title to the next track", title_becomes(app, "Sweep part 2"),
               f"title is {playing_title(app)!r}")
        expected = f"Sweep part 2 - {ARTIST} - Calando"
        report("window title follows Next", wait_for(lambda: window_title(app) == expected),
               repr(window_title(app)))
    return True


def check_space(app):
    # Playing Sweep part 2 here.
    library = find(app, name="Library, current page")
    report("sidebar Library is a list item, not a button",
           library is not None and library.get_role_name() not in BUTTON,
           library.get_role_name() if library else "missing")
    focus_region(app, "Main area")
    send(app, "shift+F6")
    if library is None or not wait_for(lambda: has(library, Atspi.StateType.FOCUSED), 2):
        return report("Shift+F6 from the list moved focus to Library", False,
                      repr(focus_name(app)))
    send(app, "space")
    report("Space in the sidebar pauses",
           wait_for(lambda: find(app, roles=BUTTON, name="Play")), play_button(app).get_name())
    send(app, "space")
    report("Space in the sidebar plays again",
           wait_for(lambda: find(app, roles=BUTTON, name="Pause")), play_button(app).get_name())

    next_button = find(app, roles=BUTTON, name="Next")
    focus_region(app, "Player")
    send(app, "Tab")
    if not wait_for(lambda: has(next_button, Atspi.StateType.FOCUSED), 2):
        return report("F6 and Tab moved focus to Next", False, repr(focus_name(app)))
    send(app, "space")
    moved = title_becomes(app, "Sweep part 3")
    time.sleep(0.5)
    still = find(app, roles=BUTTON, name="Pause") is not None
    report("Space on a focused button presses it and does not pause", moved and still,
           f"title {playing_title(app)!r}, button {play_button(app).get_name()!r}")

    field = search_field(app)
    focus_region(app, "Top bar")
    if not wait_for(lambda: has(field, Atspi.StateType.FOCUSED), 2):
        return report("F6 to the top bar moved focus to the search field", False,
                      repr(focus_name(app)))
    for k in ("a", "space", "b"):
        send(app, k)
    time.sleep(0.5)
    report("Space types in the search field and does not pause",
           field_text(field) == "a b" and find(app, roles=BUTTON, name="Pause") is not None,
           f"text {field_text(field)!r}, button {play_button(app).get_name()!r}")
    clear_field(app)


def check_search_keys(app):
    field = search_field(app)
    for combo in ("slash", "ctrl+l", "ctrl+f"):
        away = focus_region(app, "Main area") and not has(field, Atspi.StateType.FOCUSED)
        send(app, combo)
        moved = wait_for(lambda: has(field, Atspi.StateType.FOCUSED), 2)
        report(f"{combo} moves focus from the main area to the search field", away and moved)
    report("no '/' typed when it moved focus", field_text(field) == "", repr(field_text(field)))

    send(app, "slash")
    report("'/' in the search field types '/'",
           wait_for(lambda: field_text(field) == "/", 2), repr(field_text(field)))
    for k in ("a", "b"):
        send(app, k)
    text_iface = field.get_text_iface()
    before = Atspi.Text.get_caret_offset(text_iface)
    send(app, "alt+Left")
    after = Atspi.Text.get_caret_offset(text_iface)
    report("Alt+Left in the field leaves text and caret alone",
           field_text(field) == "/ab" and before == after == 3
           and has(field, Atspi.StateType.FOCUSED),
           f"text {field_text(field)!r}, caret {before} -> {after}")
    clear_field(app)


def check_no_history(app):
    # With one page there is no history: this only shows nothing breaks. Moving through
    # history is covered by the Rust unit tests until the album page (step 4.6).
    for combo in ("alt+Left", "alt+Right"):
        send(app, combo)
    for name in ("Sidebar", "Top bar", "Main area"):
        area = landmark(app, name)
        if area is None:
            continue
        e = extents(area)
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("mouse buttons 8 and 9")
        xtest.move_pointer(e.x + e.width // 2, e.y + min(e.height // 2, 20))
        time.sleep(0.1)
        for button in (8, 9):
            xtest.click_button(button)
            time.sleep(0.1)
    xtest.move_pointer(0, 0)
    back, forward = (find(app, roles=BUTTON, name=n) for n in ("Back", "Forward"))
    report("Alt+Left/Right and mouse buttons 8/9 with no history: no crash, still disabled",
           back is not None and forward is not None and not enabled(back) and not enabled(forward))


def check_empty_queue_space(app):
    focus_region(app, "Main area")
    send(app, "space")
    time.sleep(1)
    report("Space with an empty queue changes nothing",
           find(app, name="Nothing playing") is not None and button(app, "Pause") is None)


def check_now_playing(app):
    group = find(app, prefix=PLAYING)
    expected = f"{PLAYING}Sweep part 1 by {ARTIST}, from {ALBUM}"
    report("track info group names track, artist and album",
           group is not None and group.get_name() == expected,
           repr(group.get_name() if group else None))
    report("Previous, Pause and Next enabled while playing",
           all(button(app, n) is not None and enabled(button(app, n))
               for n in ("Previous", "Pause", "Next")))
    first = seek_seconds(app)
    later = wait_for(lambda: (seek_seconds(app) or 0) > (first or 0), 3)
    report("seek bar reads 'm:ss of 0:30' and moves while playing",
           seek_bar(app).get_name().endswith(" of 0:30") and later,
           repr(seek_bar(app).get_name()))


def check_shortcuts(app):
    if not report("Sweep part 1 started for the shortcut checks", play_track(app, 1)):
        return
    focus_region(app, "Main area")
    send(app, "ctrl+Right")
    report("Ctrl+Right: next track", title_becomes(app, "Sweep part 2", 3), playing_title(app))
    send(app, "ctrl+Left")
    report("Ctrl+Left within 3 s: previous track", title_becomes(app, "Sweep part 1", 3),
           playing_title(app))
    wait_for(lambda: (seek_seconds(app) or 0) >= 4, 6)
    send(app, "ctrl+Left")
    restarted = wait_for(lambda: (seek_seconds(app) or 99) <= 1, 3)
    report("Ctrl+Left after 3 s restarts the track", restarted and playing_title(app) == "Sweep part 1",
           f"{playing_title(app)!r} at {seek_seconds(app)} s")

    pause_now(app)
    focus_region(app, "Main area")
    start = seek_seconds(app)
    send(app, "shift+Right")
    report("Shift+Right: forward 5 s", wait_for(lambda: seek_seconds(app) == start + 5, 2),
           f"{start} -> {seek_seconds(app)}")
    send(app, "shift+Left")
    report("Shift+Left: back 5 s", wait_for(lambda: seek_seconds(app) == start, 2),
           f"-> {seek_seconds(app)}")

    send(app, "ctrl+Down")
    report("Ctrl+Down: volume down 5", wait_for(lambda: volume_name(app) == "Volume 95 percent", 2),
           repr(volume_name(app)))
    send(app, "ctrl+Up")
    report("Ctrl+Up: volume up 5", wait_for(lambda: volume_name(app) == "Volume 100 percent", 2),
           repr(volume_name(app)))
    send(app, "ctrl+m")
    muted = wait_for(lambda: button(app, "Unmute") is not None, 2)
    send(app, "ctrl+m")
    report("Ctrl+M mutes ('Unmute') and unmutes ('Mute')",
           muted and wait_for(lambda: button(app, "Mute") is not None, 2))
    seen = []
    for _ in range(3):
        send(app, "ctrl+r")
        time.sleep(0.3)
        seen.append(next((n for n in ("Repeat: all", "Repeat: one", "Repeat: off")
                          if button(app, n)), None))
    report("Ctrl+R cycles Repeat: all, one, off",
           seen == ["Repeat: all", "Repeat: one", "Repeat: off"], str(seen))


def check_end_of_queue(app):
    if not report("Sweep part 4 (last) started", play_track(app, 4)):
        return
    next_button = lambda: button(app, "Next")  # noqa: E731
    report("Next disabled at the end of the queue, repeat off",
           wait_for(lambda: not enabled(next_button()), 2))
    focus_region(app, "Main area")
    send(app, "ctrl+r")
    report("Next enabled with repeat all", wait_for(lambda: enabled(next_button()), 2))
    send(app, "ctrl+r")
    report("Next disabled again with repeat one", wait_for(lambda: not enabled(next_button()), 2))
    send(app, "ctrl+r")
    wait_for(lambda: button(app, "Repeat: off") is not None, 2)


def check_seek_keys(app):
    if not report("Sweep part 1 started for the seek bar checks", play_track(app, 1)):
        return
    pause_now(app)
    focus_region(app, "Player")
    for _ in range(6):
        if seek_bar(app) is not None and has(seek_bar(app), Atspi.StateType.FOCUSED):
            break
        send(app, "Tab")
    if not report("Tab reaches the seek bar", has(seek_bar(app), Atspi.StateType.FOCUSED),
                  repr(focus_name(app))):
        return
    start = seek_seconds(app)
    send(app, "Right")
    report("Right on the seek bar: forward 5 s",
           wait_for(lambda: seek_seconds(app) == start + 5, 2), f"{start} -> {seek_seconds(app)}")
    send(app, "Left")
    report("Left on the seek bar: back 5 s",
           wait_for(lambda: seek_seconds(app) == start, 2), f"-> {seek_seconds(app)}")
    send(app, "Home")
    report("Home on the seek bar: start", wait_for(lambda: seek_seconds(app) == 0, 2)
           and playing_title(app) == "Sweep part 1", f"{seek_seconds(app)} s")
    atspi.do_action(button(app, "Play"), *atspi.OPERATE_ACTIONS)
    wait_for(lambda: button(app, "Pause") is not None, 3)
    send(app, "End")
    report("End on the seek bar (playing): the end, so the next track follows",
           title_becomes(app, "Sweep part 2", 5), repr(playing_title(app)))
    pause_now(app)


def check_text_field_first(app):
    field = search_field(app)
    focus_region(app, "Main area")
    send(app, "ctrl+l")
    for k in ("a", "b", "c"):
        send(app, k)
    text = field.get_text_iface()
    title, position = playing_title(app), seek_seconds(app)
    send(app, "ctrl+Left")
    caret = Atspi.Text.get_caret_offset(text)
    send(app, "shift+Right")
    selected = Atspi.Text.get_n_selections(text)
    report("in the search field Ctrl+Left and Shift+Right edit text, not the playback",
           caret == 0 and selected >= 1 and playing_title(app) == title
           and seek_seconds(app) == position,
           f"caret {caret}, selections {selected}, {playing_title(app)!r} at {seek_seconds(app)}")
    send(app, "ctrl+m")
    muted = wait_for(lambda: button(app, "Unmute") is not None, 2)
    send(app, "ctrl+m")
    report("Ctrl+M still mutes from the search field",
           muted and wait_for(lambda: button(app, "Mute") is not None, 2))
    clear_field(app)


def wheel_over(app, a, button_number):
    e = extents(a)
    if not has(frame(app), Atspi.StateType.ACTIVE):
        raise NotActive("the mouse wheel")
    xtest.move_pointer(e.x + e.width // 2, e.y + e.height // 2)
    time.sleep(0.2)
    xtest.click_button(button_number)
    time.sleep(0.3)


def check_wheel(app):
    volume = find(app, roles={"slider"}, prefix="Volume ")
    wheel_over(app, volume, 5)
    down = wait_for(lambda: volume_name(app) == "Volume 95 percent", 2)
    wheel_over(app, volume, 4)
    up = wait_for(lambda: volume_name(app) == "Volume 100 percent", 2)
    report("mouse wheel over the volume changes it", down and up, repr(volume_name(app)))
    start = seek_seconds(app)
    for b in (4, 5, 5):
        wheel_over(app, seek_bar(app), b)
    report("mouse wheel over the seek bar does not seek (paused)",
           down and up and seek_seconds(app) == start, f"{start} -> {seek_seconds(app)}")
    xtest.move_pointer(0, 0)


def check_panel(app):
    def press_named(name):
        atspi.do_action(button(app, name), *atspi.OPERATE_ACTIONS)
        time.sleep(0.3)

    def panel():
        return landmark(app, "Side panel")

    press_named("Queue")
    report("Queue opens the side panel and shows pressed",
           wait_for(lambda: panel() is not None, 2) and checked(button(app, "Queue")))
    focus_region(app, "Main area")
    send(app, "F6")
    report("F6 from the main area enters the open side panel",
           wait_for(lambda: focus_landmark(app) == "Side panel", 2), repr(focus_name(app)))
    press_named("Queue")
    report("Queue again closes it",
           wait_for(lambda: panel() is None, 2) and not checked(button(app, "Queue")))
    report("closing it with focus inside moves focus to the main area",
           wait_for(lambda: focus_landmark(app) == "Main area", 2), repr(focus_name(app)))
    press_named("Now playing")
    opened = wait_for(lambda: panel() is not None, 2) and checked(button(app, "Now playing"))
    press_named("Queue")
    switched = (panel() is not None and checked(button(app, "Queue"))
                and not checked(button(app, "Now playing")))
    press_named("Queue")
    report("Now playing opens it; Queue then switches tab; Queue closes",
           opened and switched and wait_for(lambda: panel() is None, 2))


class Announcements:
    """Collects AT-SPI announcement events (live regions) from Calando's process."""

    def __init__(self, pid):
        self.pid = pid
        self.texts = []
        self.listener = Atspi.EventListener.new(self.on_event)
        self.listener.register("object:announcement")

    def on_event(self, event):
        try:
            if event.source.get_process_id() == self.pid:
                self.texts.append(str(event.any_data))
        except Exception:  # noqa: BLE001 - a vanished object must not stop the check
            pass

    def wait_for_text(self, text, timeout):
        context = GLib.MainContext.default()
        end = time.time() + timeout
        while time.time() < end:
            while context.pending():
                context.iteration(False)
            if text in self.texts:
                return True
            time.sleep(0.05)
        return text in self.texts

    def close(self):
        self.listener.deregister("object:announcement")


def check_messages(app, proc, folder):
    xtest.move_pointer(0, 0)
    announcements = Announcements(proc.pid)
    try:
        focus_region(app, "Main area")
        # On the last card: the grid keeps the selected place, not the album, so this card is
        # the one that keeps its album when an album above it goes.
        send(app, "End")
        on_last = wait_for(lambda: focus_starts(app, "Lantern Bay,"), 2)
        report("End focuses the last card", on_last, repr(focus_name(app)))
        before = focus_name(app)
        message = "Skipped 01 Sweep part 1.flac: file is missing"
        (folder / "01 Sweep part 1.flac").unlink()
        atspi.do_action(card(app, ALBUM), *atspi.OPERATE_ACTIONS)
        shown = wait_for(lambda: find(app, name=message), 5)
        shown_at = time.time()
        report("a skipped file's message shows in the status strip", shown is not None)
        report("it reaches AT-SPI as an announcement", announcements.wait_for_text(message, 3),
               str(announcements.texts[-3:]))
        report("focus stays where it was", focus_name(app) == before, repr(focus_name(app)))
        # The new album list replaces every card, and the selected place moves up one card:
        # focus was once lost this way in the track list, which left every key dead.
        (folder / "Delta Ash - Zinc Hours" / "01 Track.flac").unlink()
        dropped = wait_for(lambda: card(app, "Zinc Hours") is None, 5)
        report("the folder watcher's new list drops the deleted album's card", dropped)
        report("focus stays on the same card when the grid gets shorter",
               wait_for(lambda: focus_name(app) == before, 2), repr(focus_name(app)))
        send(app, "Left")
        report("keys still move focus in the new grid",
               wait_for(lambda: focus_starts(app, "Copper Sky,"), 2), repr(focus_name(app)))
        gone = wait_for(lambda: find(app, name=message) is None, 13)
        stayed = time.time() - shown_at
        report("the message stays about 10 s", gone and 9 <= stayed <= 11.5, f"{stayed:.1f} s")

        message = "Skipped 03 Sweep part 3.flac: file is missing"
        (folder / "03 Sweep part 3.flac").unlink()
        atspi.do_action(card(app, ALBUM), *atspi.OPERATE_ACTIONS)
        title_becomes(app, "Sweep part 2")
        atspi.do_action(button(app, "Next"), *atspi.OPERATE_ACTIONS)
        if report("a second skip message shows", wait_for(lambda: find(app, name=message), 5)):
            atspi.do_action(button(app, "Close message"), *atspi.OPERATE_ACTIONS)
            report("Close message removes it at once",
                   wait_for(lambda: find(app, name=message) is None, 1))
    finally:
        announcements.close()
    pause_now(app)


def check_strip_hides(app, broken):
    report("F6 reaches the status strip's failed count", focus_region(app, "Status"),
           repr(focus_name(app)))
    broken.unlink()
    gone = wait_for(lambda: landmark(app, "Status") is None, 10)
    report("with no failed files and no message the status strip hides", gone)
    report("focus on the strip moves to the bottom bar when it hides",
           wait_for(lambda: focus_landmark(app) == "Player", 2), repr(focus_name(app)))
    focus_region(app, "Main area")
    seen = []
    for _ in range(4):
        send(app, "F6")
        wait_for(lambda: focus_landmark(app) not in (seen[-1:] or ["Main area"]), 2)
        seen.append(focus_landmark(app))
    order = ["Player", "Top bar", "Sidebar", "Main area"]
    report("F6 order without the strip: Player, Top bar, Sidebar, Main area", seen == order,
           str(seen))


def cards_in_order(app):
    """Album card names as laid out: by row, then column."""
    main = landmark(app, "Main area")
    if main is None:
        return []
    try:
        found = [a for a, _ in atspi.walk(main) if a.get_role_name() == "list item"]
        found.sort(key=lambda a: (extents(a).y, extents(a).x))
        return [a.get_name().split(",")[0] for a in found]
    except (GLib.Error, AttributeError):
        # A card went while it was read: the grid is being made again; the caller asks again.
        return []


def check_grid(app):
    report("card name: title, artist, year", card(app, "Amber Road") is not None
           and card(app, "Amber Road").get_name() == "Amber Road, Echo Birch, 2006",
           repr(card(app, "Amber Road") and card(app, "Amber Road").get_name()))
    # The test album may still be playing from the checks before.
    report("card name without a year: title, artist",
           card(app, ALBUM) is not None
           and card(app, ALBUM).get_name() in (f"{ALBUM}, {ARTIST}", f"{ALBUM}, {ARTIST}, playing"),
           repr(card(app, ALBUM) and card(app, ALBUM).get_name()))
    report("sorted by artist at start", cards_in_order(app) == BY_ARTIST, str(cards_in_order(app)))

    focus_region(app, "Main area")
    moves = [("Home", ALBUM), ("Right", "Zinc Hours"), ("Down", BY_ARTIST[1 + COLUMNS]),
             ("Up", "Zinc Hours"), ("Left", ALBUM), ("End", "Lantern Bay"), ("Home", ALBUM),
             ("Page_Down", "Lantern Bay"), ("Page_Up", ALBUM)]
    for key, album in moves:
        send(app, key)
        report(f"{key} moves to {album}", wait_for(lambda: focus_starts(app, album + ","), 2),
               repr(focus_name(app)))

    sort = button(app, "Sort by: Artist")
    if report("'Sort by: Artist' button", sort is not None):
        atspi.do_action(sort, *atspi.OPERATE_ACTIONS)
        year = wait_for(lambda: find(app, roles={"list item"}, name="Year"), 3)
        if report("the sort menu lists Year", year is not None):
            atspi.do_action(year, *atspi.OPERATE_ACTIONS)
            by_year = ["Amber Road", "Morning Tide", "Lantern Bay", "Zinc Hours", "Copper Sky",
                       "Quiet Field", ALBUM]
            report("Year sorts newest first, no year last",
                   wait_for(lambda: cards_in_order(app) == by_year, 3), str(cards_in_order(app)))
            report("the button reads 'Sort by: Year'",
                   wait_for(lambda: button(app, "Sort by: Year") is not None, 2))
        atspi.do_action(button(app, "Sort by: Year"), *atspi.OPERATE_ACTIONS)
        artist = wait_for(lambda: find(app, roles={"list item"}, name="Artist"), 3)
        if artist:
            atspi.do_action(artist, *atspi.OPERATE_ACTIONS)
        report("back to the artist order", wait_for(lambda: cards_in_order(app) == BY_ARTIST, 3),
               str(cards_in_order(app)))

    focus_region(app, "Main area")
    send(app, "Home")
    send(app, "Right")
    send(app, "Right")
    if not report("focus on Amber Road", wait_for(lambda: focus_starts(app, "Amber Road,"), 2),
                  repr(focus_name(app))):
        return
    send(app, "shift+Return")
    report("Shift+Enter plays the album", title_becomes(app, "Amber Road track"),
           repr(playing_title(app)))
    report("the playing album's card says 'playing'",
           wait_for(lambda: card(app, "Amber Road").get_name().endswith(", playing"), 2),
           repr(card(app, "Amber Road").get_name()))
    send(app, "space")
    report("Space on a card pauses", wait_for(lambda: button(app, "Play") is not None, 2))
    send(app, "space")
    report("Space on a card plays again and keeps focus on the card",
           wait_for(lambda: button(app, "Pause") is not None, 2)
           and focus_starts(app, "Amber Road,"), repr(focus_name(app)))
    send(app, "Right")
    send(app, "Return")
    report("Enter on a card plays its album until the album page comes (step 4.6)",
           title_becomes(app, "Quiet Field track"), repr(playing_title(app)))
    amber, quiet = card(app, "Amber Road"), card(app, "Quiet Field")
    report("only the playing album is marked", amber is not None and quiet is not None
           and not amber.get_name().endswith(", playing")
           and quiet.get_name().endswith(", playing"))

    send(app, "Menu")
    play_item = wait_for(lambda: find(app, roles={"list item"}, name="Play"), 3)
    report("the menu key opens the card menu with Play and Add to queue",
           play_item is not None and find(app, roles={"list item"}, name="Add to queue") is not None
           and focus_name(app) == "Play", repr(focus_name(app)))
    send(app, "Down")
    report("Down moves to Add to queue", wait_for(lambda: focus_name(app) == "Add to queue", 2),
           repr(focus_name(app)))
    send(app, "Escape")
    report("Escape closes the card menu and focus goes back to the card",
           wait_for(lambda: find(app, roles={"list item"}, name="Add to queue") is None, 2)
           and wait_for(lambda: focus_starts(app, "Quiet Field,"), 2), repr(focus_name(app)))
    pause_now(app)


def check_empty_list(app, folder):
    focus_region(app, "Main area")
    for f in folder.rglob("*.flac"):
        f.unlink()
    emptied = wait_for(lambda: card(app, ALBUM) is None and card(app, "Lantern Bay") is None, 5)
    report("the folder watcher empties the grid", emptied)
    send(app, "F6")
    report("F6 still moves focus after the grid empties",
           wait_for(lambda: focus_landmark(app) is not None, 2), repr(focus_name(app)))


def check_narrow(app, window):
    def sidebar_width():
        s = landmark(app, "Sidebar")
        return extents(s).width if s else None

    xtest.resize(window, 900, 600)
    narrow = wait_for(lambda: extents(frame(app)).width <= 900 and sidebar_width() == 64, 5)
    report("at 900 px wide the sidebar shrinks to 64 px", narrow, f"{sidebar_width()} px")
    report("narrow sidebar keeps its names",
           find(app, name="Library, current page") is not None
           and find(app, name=PROBLEMS) is not None)
    xtest.resize(window, 1280, 800)
    wide = wait_for(lambda: sidebar_width() == 240, 5)
    report("back at 1280 px the sidebar is 240 px", wide, f"{sidebar_width()} px")


def check_menu(app):
    menu_button = find(app, roles=BUTTON, name="Main menu")
    report("'Main menu' button", menu_button is not None)
    focus_region(app, "Main area")
    send(app, "F10")
    quit_item = wait_for(lambda: find(app, name="Quit"), 3)
    report("F10 opens the menu with Quit (Ctrl+Q)",
           quit_item is not None and quit_item.get_description() == "Ctrl+Q")
    if quit_item:
        send(app, "F6")
        send(app, "slash")
        report("with the menu open, F6 and '/' leave focus on its item",
               find(app, name="Quit") is not None and focus_name(app) == "Quit",
               repr(focus_name(app)))
        send(app, "Escape")
        report("Escape closes the menu", wait_for(lambda: find(app, name="Quit") is None, 3))
        report("focus goes back to the main area",
               wait_for(lambda: focus_landmark(app) == "Main area", 2), repr(focus_name(app)))


def check_quit(app, proc):
    send(app, "ctrl+q")
    try:
        code = proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        code = None
    report("Ctrl+Q quits", code == 0, f"exit code {code}")


def run_checks(app, proc, music, broken):
    check_frame(app)
    window = xtest.window_of(proc.pid)
    report("X window found", window is not None)
    f = frame(app)
    report("Calando's window is active (keys are sent only then)",
           wait_for(lambda: has(f, Atspi.StateType.ACTIVE), 5))
    try:
        check_regions(app)
        check_empty_queue_space(app)
        if check_playing(app):
            check_space(app)
        check_grid(app)
        check_shortcuts(app)
        check_end_of_queue(app)
        check_seek_keys(app)
        check_search_keys(app)
        check_text_field_first(app)
        check_no_history(app)
        check_wheel(app)
        check_panel(app)
        if window is not None:
            check_narrow(app, window)
        check_messages(app, proc, music)
        check_strip_hides(app, broken)
        check_menu(app)
        check_empty_list(app, music)
        check_quit(app, proc)
    except NotActive as e:
        report(f"Calando's window lost focus before {e}; no key sent", False)


def add_albums(music, home):
    for artist, album, year, colour in EXTRA:
        art = home / f"{colour}.jpg"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                        f"color=c=0x{colour}:s=300x300", "-frames:v", "1", str(art)], check=True)
        folder = music / f"{artist} - {album}"
        folder.mkdir()
        path = folder / "01 Track.flac"
        shutil.copy(FOLDER / "04 Sweep part 4.flac", path)
        f = FLAC(path)
        f["title"] = f"{album} track"
        f["artist"] = artist
        f["album"] = album
        f["date"] = str(year)
        f["tracknumber"] = "1/1"
        picture = Picture()
        picture.type = 3
        picture.mime = "image/jpeg"
        picture.data = art.read_bytes()
        f.add_picture(picture)
        f.save()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dump", action="store_true", help="print the AT-SPI tree after the frame checks")
    args = parser.parse_args()
    for path, hint in ((BINARY, "cargo build --release -p calando-desktop"),
                       (FOLDER, "python3 tools/make-test-sounds.py")):
        if not path.exists():
            sys.exit(f"{path} is missing; run: {hint}")

    with tempfile.TemporaryDirectory() as home:
        music = Path(home) / "music"
        shutil.copytree(FOLDER, music)
        add_albums(music, Path(home))
        broken = Path(home) / "broken"
        broken.mkdir()
        (broken / "broken.flac").write_bytes(b"not audio " * 400)
        (Path(home) / "calando").mkdir()
        (Path(home) / "calando" / "config.toml").write_text(
            f'music_folders = ["{music}", "{broken}"]\n')
        env = dict(os.environ, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home,
                   SLINT_BACKEND="winit-software")
        with VirtualOutputs((SINK,)), atspi.accessibility_enabled(), xtest.closed():
            proc = subprocess.Popen([str(BINARY)], env=env)
            try:
                app = wait_for(lambda: own_app(proc.pid), 10)
                if report("window registered with AT-SPI", app is not None):
                    if args.dump:
                        wait_for(lambda: card(app, ALBUM), 10)
                        atspi.dump(app)
                    run_checks(app, proc, music, broken / "broken.flac")
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=10)

    print("ALL PASS" if atspi.all_passed() else "SOME FAILED")
    sys.exit(0 if atspi.all_passed() else 1)


if __name__ == "__main__":
    main()
