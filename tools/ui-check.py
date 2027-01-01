#!/usr/bin/env python3
"""UI check for Calando's window, through AT-SPI, with keys and mouse buttons sent by XTest.

Starts target/release/calando with a temporary config whose music folders are
a copy of test-data/sounds/gapless/flac (four 30 s tracks, "Sweep part 1" to "4",
artist "Calando Test", no art), six one-track albums made from it with art (see
EXTRA), 18 one-second albums with art that fill the grid past the screen
(FILLERS), and a temporary folder holding one broken file, so the last scan has a
failed file and the status strip stays. Sound goes to a silent PipeWire output.
Keys are sent only while Calando's window is the active one. A track is played
from its row on the album page.

Step 4.3 checks: landmarks and their F6 order, Back and Forward with no history,
the Space rule, the search field keys, the window title, the narrow sidebar, the
main menu and Ctrl+Q. Step 1.5 checks are kept: an album plays, Pause/Play, Next.
Step 4.5 checks: the album grid's names, keys, sort, card menu and playing mark.
Step 4.6 checks: the album page (start focus, Tab order, row names, Enter, q, the
playing mark), Album info and Track info, Back and Forward by keys and by mouse
buttons 8 and 9 over each region, and a page opened from the sidebar.
Step 5.7 checks: the Library problems page, in a library of its own (--only problems).
Lost items: no search leaves an item that screen readers are told of but cannot read, in a
library of its own (--only lost).
Step 5.8 checks: the artist page, in a library of its own (--only artist).
Step 5.9 checks: the Artists tab, artists in search, and every way to an artist's page (there too).
Step 5.10 checks: Home and its "Show all" pages, in a library of its own (--only home). Calando
opens on Home; the other checks start by opening the Library from the sidebar.
Step 4.8 checks: the search results page (focus kept while typing, the heading and tab
counts, Enter and Down into the results without playing, one history entry per search, Back
and Forward onto it and from an opened album with text, tab, focus and scroll, leaving
clearing the field, Escape, track results playing on through the results, a top track, a
disabled tab, no results, recent searches with Delete, Enter and Clear, a file without tags
found by its file name), and Back and Forward onto the Library's Tracks tab. The step's
"davis" is "sweep", "filler", "track", "guest" and "xyz" here, words the test library has.

Sizes are checked in pixels at a scale factor of 1.

Needs xclip, to read what Copy path put on the clipboard and to paste searches.

If Calando dies during the check, the exit signal is named and its core dump, if the kernel
wrote one, is kept in target/ui-check-crash/.

Run outside the sandbox (session D-Bus, X display, PipeWire). Build first:
cargo build --release -p calando-desktop

    tools/hidden-desktop.sh python3 tools/ui-check.py [--dump]

Without hidden-desktop.sh it runs on the real desktop, which must be left alone meanwhile.
"""

import argparse
import os
import re
import resource
import shutil
import signal
import sqlite3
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
CRASH = ROOT / "target" / "ui-check-crash"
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
# Albums of one-second tracks, no year, by "Kestrel 01" to "19": by artist and by year they
# come last, after the test album. The last has two discs, its second track by another artist.
FILLERS = [(f"Kestrel {n:02d}", f"Filler {n:02d}", f"{(n * 37) % 256:02x}6699")
           for n in range(1, 20)]
GUEST = "Guest Singer"
FILLER = [album for _, album, _ in FILLERS]
LAST = FILLER[-1]
BY_ARTIST = [ALBUM, "Zinc Hours", "Amber Road", "Quiet Field", "Morning Tide", "Copper Sky",
             "Lantern Bay", *FILLER]
COLUMNS = 5
# Full rows a Page Down moves at 1280 x 800.
PAGE_ROWS = 2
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
    try:
        return landmark_of(focused(app))
    except GLib.Error:
        # The item went while it was read, as a message does.
        return None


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
    """The playing title from the bottom bar; the side panel's Now playing tab names its group
    the same way."""
    player = landmark(app, "Player")
    group = find(player, prefix=PLAYING) if player else None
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
    pause = player_button(app, "Pause")
    if pause:
        atspi.do_action(pause, *atspi.OPERATE_ACTIONS)
    return wait_for(lambda: player_button(app, "Play") is not None, 3)


def card(app, album):
    return find(app, roles={"list item"}, prefix=album + ",")


def focus_starts(app, prefix):
    return (focus_name(app) or "").startswith(prefix)


def album_page(app, album):
    """The album page's title, when that album's page is shown."""
    return find(app, name="Album " + album)


def open_album(app, album):
    """Opens the album's page through its card's screen-reader action. Only cards on screen
    can be reached, so the grid goes back to its start first if the card is not."""
    if not wait_for(lambda: card(app, album), 2):
        focus_region(app, "Main area")
        send(app, "Home")
    found = wait_for(lambda: card(app, album), 5)
    if found is None:
        return False
    atspi.do_action(found, *atspi.OPERATE_ACTIONS)
    return wait_for(lambda: album_page(app, album), 5) is not None


def track_row(app, n):
    return find(app, roles={"list item"}, prefix=f"{n}, Sweep part {n},")


def back_to_library(app):
    """Back through the Back button, until the grid shows again."""
    back = wait_for(lambda: button(app, "Back") if enabled(button(app, "Back")) else None, 3)
    if back is None:
        return False
    atspi.do_action(back, *atspi.OPERATE_ACTIONS)
    return wait_for(lambda: card(app, ALBUM) is not None, 5)


def play_track(app, n):
    """Plays "Sweep part n" from its row on the test album's page, then goes Back."""
    if not open_album(app, ALBUM):
        return False
    row = wait_for(lambda: track_row(app, n), 5)
    if row is None:
        return False
    atspi.do_action(row, *atspi.OPERATE_ACTIONS)
    return title_becomes(app, f"Sweep part {n}") and back_to_library(app)


def title_becomes(app, title, timeout=5):
    return wait_for(lambda: playing_title(app) == title, timeout)


def play_button(app):
    return player_button(app, "Pause") or player_button(app, "Play")


def player_button(app, name):
    """A bottom bar button: the album page has Play and Pause buttons of its own."""
    player = landmark(app, "Player")
    return find(player, roles=BUTTON, name=name) if player else None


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
    report("sidebar: 'Home, current page', then 'Library'",
           find(app, name="Home, current page") is not None and find(app, name="Library") is not None)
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
    for name in ("Shuffle, off", "Repeat: off", "Mute", "Now playing", "Queue"):
        report(f"button {name!r}", button(app, name) is not None)
    report("volume reads 'Volume 100 percent'",
           wait_for(lambda: volume_name(app) == "Volume 100 percent"), repr(volume_name(app)))
    report("seek bar reads '0:00 of 0:00'", seek_bar(app) is not None
           and seek_bar(app).get_name() == "0:00 of 0:00")


def open_library(app):
    """From Home, which Calando opens on, to the Library's albums, with focus on the first."""
    wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
    focus_region(app, "Sidebar")
    keys_until(app, "Up", lambda n: n.startswith("Home"), 14)
    send(app, "Down")
    send(app, "Return")
    opened = wait_for(lambda: focus_name(app) == "Library, current page", 3)
    focus_region(app, "Main area")
    return report("the Library opens from the sidebar", opened, repr(focus_name(app)))


def check_regions(app):
    first = wait_for(lambda: focus_starts(app, ALBUM + ","), 10)
    report("the Library opens with focus on the first album card", first, repr(focus_name(app)))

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
    if not report("album card opens the album page",
                  error is None and wait_for(lambda: album_page(app, ALBUM), 5) is not None,
                  error or how):
        return False
    row = wait_for(lambda: track_row(app, 1), 5)
    if not report("the album page lists 'Sweep part 1'", row is not None):
        return False
    atspi.do_action(row, *atspi.OPERATE_ACTIONS)
    report("playing title shows the album's first track", title_becomes(app, "Sweep part 1"),
           f"title is {playing_title(app)!r}")
    if not report("Back returns to the grid", back_to_library(app)):
        return False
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
    # F6 into the top bar starts on Back or Forward once there is history.
    send(app, "ctrl+l")
    if not wait_for(lambda: has(field, Atspi.StateType.FOCUSED), 2):
        return report("Ctrl+L moved focus to the search field", False, repr(focus_name(app)))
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
    # Typing opened the results for "/ab" (step 4.8): Alt+Left in the field goes Back from them,
    # which clears the field, focus staying in it; Alt+Right brings them and the text back.
    send(app, "alt+Left")
    report("Alt+Left in the field goes Back to the Library and clears the field, focus kept",
           wait_for(lambda: card(app, ALBUM) is not None and field_text(field) == "", 3)
           and has(field, Atspi.StateType.FOCUSED), f"text {field_text(field)!r}")
    send(app, "alt+Right")
    report("Alt+Right from the field brings the results for '/ab' back, with the text",
           wait_for(lambda: results_group(app, "/ab") is not None and field_text(field) == "/ab", 3)
           and has(field, Atspi.StateType.FOCUSED), f"text {field_text(field)!r}")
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


def tab(app, name):
    return find(app, roles={"page tab"}, name=name)


def list_titles(app):
    """The titles of the Tracks tab's rows on screen, in order."""
    rows = atspi.find_all(landmark(app, "Main area"), roles={"list item"})
    return [a.get_name().split(", ")[0] for a in rows]


def focused_row_y(app):
    a = focused(app)
    return extents(a).y if a is not None else None


def check_tracks(app):
    focus_region(app, "Sidebar")
    library = find(app, prefix="Library")
    if library is not None and has(library, Atspi.StateType.FOCUSED):
        send(app, "Return")
    focus_region(app, "Main area")
    if not report("on the Albums tab, focus on a card",
                  wait_for(lambda: card(app, ALBUM) is not None and focus_name(app) is not None
                           and focused(app).get_role_name() == "list item", 3), repr(focus_name(app))):
        return
    start = focus_name(app)
    send(app, "shift+Tab")
    send(app, "shift+Tab")
    albums = tab(app, "Albums")
    report("Shift+Tab from the cards passes Sort and reaches the tab bar on Albums",
           wait_for(lambda: focus_name(app) == "Albums", 2) and albums is not None
           and has(albums, Atspi.StateType.SELECTED), repr(focus_name(app)))
    send(app, "Right")
    report("Right on the tab bar switches to Artists, focus staying on the tab bar",
           wait_for(lambda: focus_name(app) == "Artists" and card(app, ALBUM) is None
                    and card(app, ARTIST) is not None, 3), repr(focus_name(app)))
    send(app, "Right")
    report("and Right again to Tracks",
           wait_for(lambda: focus_name(app) == "Tracks" and card(app, ALBUM) is None, 3),
           repr(focus_name(app)))
    tracks = tab(app, "Tracks")
    report("the Tracks tab reads as selected", tracks is not None and has(tracks, Atspi.StateType.SELECTED))
    report("the Tracks tab starts sorted by artist",
           find(app, roles=BUTTON, name="Artist, sorted ascending") is not None)
    send(app, "Tab")
    if not report("Tab from the tab bar goes to the Title header",
                  wait_for(lambda: focus_name(app) == "Title", 2), repr(focus_name(app))):
        return
    send(app, "Return")
    report("Enter on Title: 'Title, sorted ascending'",
           wait_for(lambda: focus_name(app) == "Title, sorted ascending", 2), repr(focus_name(app)))
    report("the Artist header no longer reads as sorted",
           find(app, roles=BUTTON, name="Artist") is not None)
    titles = list_titles(app)
    report("the rows on screen come A-Z by title",
           len(titles) >= 5 and titles == sorted(titles, key=str.casefold), str(titles))
    send(app, "Return")
    report("Enter again: 'Title, sorted descending'",
           wait_for(lambda: focus_name(app) == "Title, sorted descending", 2), repr(focus_name(app)))
    titles = list_titles(app)
    report("the rows on screen come Z-A by title",
           len(titles) >= 5 and titles == sorted(titles, key=str.casefold, reverse=True), str(titles))
    send(app, "Down")
    report("Down from a header goes to the first row",
           wait_for(lambda: (focus_name(app) or "").startswith(titles[0] + ","), 2) if titles else False,
           repr(focus_name(app)))
    first_row = focus_name(app)
    send(app, "Up")
    report("Up from the first row goes to the sorted column's header",
           wait_for(lambda: focus_name(app) == "Title, sorted descending", 2), repr(focus_name(app)))
    send(app, "Down")
    wait_for(lambda: focus_name(app) == first_row, 2)
    send(app, "ctrl+i")
    report("Ctrl+I on a row opens Track info", wait_for(lambda: dialog(app, "Track info"), 3) is not None)
    send(app, "Escape")
    report("closing it returns focus to the row",
           wait_for(lambda: dialog(app, "Track info") is None and focus_name(app) == first_row, 2),
           repr(focus_name(app)))
    send(app, "F6")
    wait_for(lambda: focus_landmark(app) != "Main area", 2)
    send(app, "shift+F6")
    report("F6 out of the Tracks tab and Shift+F6 back: focus on the same row",
           wait_for(lambda: focus_name(app) == first_row, 2), repr(focus_name(app)))
    for _ in range(40):
        if focus_starts(app, "Sweep part 2,"):
            break
        send(app, "Down")
    if report("Down moves row by row to Sweep part 2", focus_starts(app, "Sweep part 2,"), repr(focus_name(app))):
        send(app, "Return")
        report("Enter plays the row's track", title_becomes(app, "Sweep part 2", 3), playing_title(app))
        report("the playing row reads 'playing'",
               wait_for(lambda: (focus_name(app) or "").endswith(", playing"), 2), repr(focus_name(app)))
        send(app, "ctrl+Right")
        report("Next plays the row below it: the list plays on in its order",
               title_becomes(app, "Sweep part 1", 3), playing_title(app))
        pause_now(app)

    send(app, "End")
    wait_for(lambda: focus_name(app) is not None and not focus_starts(app, "Sweep part"), 2)
    time.sleep(0.3)
    last, y = focus_name(app), focused_row_y(app)
    send(app, "ctrl+Page_Up")
    send(app, "ctrl+Page_Up")
    report("Ctrl+Page Up twice shows the Albums tab, focus back on its tab bar where it left",
           wait_for(lambda: card(app, ALBUM) is not None and focus_name(app) == "Albums", 3),
           repr(focus_name(app)))
    send(app, "Tab")
    send(app, "Tab")
    report("the Albums tab kept its selected card",
           wait_for(lambda: focus_name(app) == start, 2), repr(focus_name(app)))
    send(app, "ctrl+Page_Down")
    send(app, "ctrl+Page_Down")
    back = wait_for(lambda: focus_name(app) == last, 3)
    time.sleep(0.3)
    report("Ctrl+Page Down: back on the Tracks tab's last row, at the same scroll position",
           back and focused_row_y(app) == y, f"focus {focus_name(app)!r} vs {last!r}, y {focused_row_y(app)} vs {y}")
    for _ in range(5):
        send(app, "shift+Tab")
    report("Shift+Tab from the list passes the four headers to the tab bar",
           wait_for(lambda: focus_name(app) == "Tracks", 2), repr(focus_name(app)))
    send(app, "Left")
    wait_for(lambda: focus_name(app) == "Artists", 2)
    send(app, "Left")
    report("Left twice on the tab bar goes back to Albums",
           wait_for(lambda: focus_name(app) == "Albums" and card(app, ALBUM) is not None, 3),
           repr(focus_name(app)))
    send(app, "Tab")
    send(app, "Tab")
    report("Tab from the tab bar passes Sort back to the selected card",
           wait_for(lambda: focus_name(app) == start, 2), repr(focus_name(app)))


def results_group(app, text):
    return find(app, prefix=f'Results for "{text}", ')


def type_text(app, text):
    """Types into the search field, which must have focus, letter by letter; gives whether
    focus stayed in the field after every letter."""
    field = search_field(app)
    kept = True
    for ch in text:
        send(app, {" ": "space", "/": "slash"}.get(ch, ch))
        kept = kept and has(field, Atspi.StateType.FOCUSED)
    return kept


def search_for(app, text):
    """A new search from the field, as the user types it."""
    send(app, "ctrl+l")
    wait_for(lambda: has(search_field(app), Atspi.StateType.FOCUSED), 2)
    kept = type_text(app, text)
    return kept and wait_for(lambda: results_group(app, text) is not None, 3) is not None


def search_row(n, title, artist, album):
    return f"{title}, {artist}, {album}, {n}"


def check_search(app, music):
    # Starts on the Albums tab with focus on a card, nothing playing (check_tracks paused).
    field = search_field(app)
    focus_region(app, "Main area")
    send(app, "ctrl+Page_Down")
    send(app, "ctrl+Page_Down")
    # The Tracks tab gets back its last focus item, its tab bar: Tab to a header, Down to a row.
    if wait_for(lambda: focus_name(app) == "Tracks", 2):
        send(app, "Tab")
        send(app, "Down")
    send(app, "End")
    wait_for(lambda: focus_name(app) is not None and focused(app).get_role_name() == "list item", 2)
    time.sleep(0.3)
    tracks_row, tracks_y = focus_name(app), focused_row_y(app)
    first_tracks_y = extents(landmark(app, "Main area")).y
    if not report("on the Tracks tab, focus on its last row, scrolled down",
                  tracks_row is not None and tracks_y is not None and tracks_y > first_tracks_y + 300,
                  f"{tracks_row!r} at y {tracks_y}"):
        return
    before = playing_title(app)

    send(app, "ctrl+l")
    report("typing 'sweep' keeps focus in the field after every letter", type_text(app, "sweep"))
    report("the results page shows: 'Results for \"sweep\", 5 results'",
           wait_for(lambda: find(app, name='Results for "sweep", 5 results'), 3) is not None)
    tracks_tab, albums_tab = (find(app, roles={"page tab"}, prefix=p) for p in ("Tracks", "Albums"))
    report("tabs with counts: 'Tracks, 4 results' and 'Albums, 1 result', both enabled",
           tracks_tab is not None and tracks_tab.get_name() == "Tracks, 4 results" and enabled(tracks_tab)
           and albums_tab is not None and albums_tab.get_name() == "Albums, 1 result" and enabled(albums_tab),
           f"{tracks_tab and tracks_tab.get_name()!r}, {albums_tab and albums_tab.get_name()!r}")
    artists_tab = find(app, roles={"page tab"}, prefix="Artists")
    report("without artists their tab is disabled", artists_tab is not None and not enabled(artists_tab))
    playlists_tab = find(app, roles={"page tab"}, prefix="Playlists")
    report("without playlists their tab is disabled", playlists_tab is not None and not enabled(playlists_tab))
    top = f"Top result: {ALBUM}, album, {ARTIST}"
    send(app, "Return")
    report("Enter in the field moves focus to the top result",
           wait_for(lambda: focus_starts(app, top), 2), repr(focus_name(app)))
    time.sleep(0.5)
    report("Enter in the field neither plays nor opens the album",
           playing_title(app) == before and album_page(app, ALBUM) is None
           and results_group(app, "sweep") is not None, repr(playing_title(app)))
    send(app, "Up")
    report("Up from the top result returns to the field",
           wait_for(lambda: has(field, Atspi.StateType.FOCUSED), 2), repr(focus_name(app)))
    send(app, "Down")
    report("Down in the field moves to the top result too",
           wait_for(lambda: focus_starts(app, top), 2), repr(focus_name(app)))
    row1 = search_row("30 seconds", "Sweep part 1", ARTIST, ALBUM)
    send(app, "Down")
    report("Down from the top result goes to the first track row",
           wait_for(lambda: focus_starts(app, row1), 2), repr(focus_name(app)))

    send(app, "Escape")
    report("Escape on a result clears the field and returns to the Tracks tab",
           wait_for(lambda: results_group(app, "sweep") is None and field_text(field) == "", 3),
           repr(field_text(field)))
    time.sleep(0.3)
    report("back on the Tracks tab: focus on its last row, at the same scroll position",
           wait_for(lambda: focus_name(app) == tracks_row, 2) and focused_row_y(app) == tracks_y,
           f"{focus_name(app)!r} at y {focused_row_y(app)} vs {tracks_y}")
    send(app, "alt+Right")
    report("Forward brings the results back, with 'sweep' in the field and focus on its row",
           wait_for(lambda: results_group(app, "sweep") is not None and field_text(field) == "sweep"
                    and focus_starts(app, row1), 3), f"{field_text(field)!r}, {focus_name(app)!r}")
    send(app, "alt+Left")
    time.sleep(0.3)
    report("Alt+Left from the results: the Tracks tab with its row and scroll, field cleared",
           wait_for(lambda: focus_name(app) == tracks_row and field_text(field) == "", 3)
           and focused_row_y(app) == tracks_y, f"{focus_name(app)!r} at y {focused_row_y(app)}")
    send(app, "ctrl+Page_Up")
    send(app, "ctrl+Page_Up")
    wait_for(lambda: card(app, ALBUM) is not None, 3)
    start_card = focus_name(app)

    if not report("a search for 'filler' from the Albums tab", search_for(app, "filler")):
        return
    send(app, "alt+Left")
    report("one Back goes straight to the page before the search, field cleared",
           wait_for(lambda: card(app, ALBUM) is not None and results_group(app, "filler") is None
                    and field_text(field) == "", 3), repr(field_text(field)))
    send(app, "alt+Right")
    report("Forward brings 'filler' back", wait_for(lambda: results_group(app, "filler") is not None
                                                     and field_text(field) == "filler", 3))
    send(app, "Down")
    wait_for(lambda: focus_starts(app, "Top result:"), 2)
    send(app, "shift+Tab")
    report("Shift+Tab from the top result reaches the tab bar on All",
           wait_for(lambda: focus_name(app) == "All", 2), repr(focus_name(app)))
    send(app, "Right")
    send(app, "Right")
    report("Right twice: the Albums tab, focus on it",
           wait_for(lambda: focus_name(app) == "Albums, 19 results", 2), repr(focus_name(app)))
    send(app, "Down")
    report("Down from the tab bar goes to the first card",
           wait_for(lambda: focus_starts(app, "Filler 01,"), 2), repr(focus_name(app)))
    send(app, "shift+Tab")
    report("Shift+Tab from the first card goes to the tab bar, past the grid's hidden header",
           wait_for(lambda: focus_name(app) == "Albums, 19 results", 2), repr(focus_name(app)))
    send(app, "Down")
    wait_for(lambda: focus_starts(app, "Filler 01,"), 2)
    time.sleep(0.3)
    first_y = focused_row_y(app)
    send(app, "Page_Down")
    send(app, "Right")
    time.sleep(0.4)
    far, far_y = focus_name(app), focused_row_y(app)
    # Unscrolled, the second row of cards sits a whole row (256 + 16 px) below the first.
    report("Page Down and Right: a card in a lower row, the grid scrolled",
           far is not None and far.startswith("Filler ") and not far.startswith("Filler 01,")
           and far_y is not None and first_y is not None and first_y < far_y < first_y + 272 - 8,
           f"{far!r} at y {far_y}, first card at {first_y}")
    send(app, "Return")
    far_album = (far or "").split(",")[0]
    report("Enter opens the card's album; the field is cleared",
           wait_for(lambda: album_page(app, far_album) is not None and field_text(field) == "", 3),
           repr(field_text(field)))
    send(app, "alt+Left")
    time.sleep(0.4)
    albums_tab = find(app, roles={"page tab"}, prefix="Albums")
    report("Back: 'filler' in the field, the Albums tab, the same card at the same scroll",
           wait_for(lambda: field_text(field) == "filler" and focus_name(app) == far, 3)
           and albums_tab is not None and has(albums_tab, Atspi.StateType.SELECTED)
           and focused_row_y(app) == far_y,
           f"{field_text(field)!r}, {focus_name(app)!r} at y {focused_row_y(app)} vs {far_y}")
    probe = music / "rescan-probe.flac"
    shutil.copy(next(music.rglob("01 Track.flac")), probe)
    time.sleep(2)
    report("a rescan while a result card has focus leaves focus on it",
           wait_for(lambda: focus_name(app) == far, 2) and field_text(field) == "filler",
           f"{focus_name(app)!r}, field {field_text(field)!r}")
    probe.unlink()
    time.sleep(2)
    report("and again when the file goes", wait_for(lambda: focus_name(app) == far, 2),
           repr(focus_name(app)))
    focus_region(app, "Sidebar")
    send(app, "Return")
    report("leaving by the sidebar's Library clears the field",
           wait_for(lambda: card(app, ALBUM) is not None and field_text(field) == "", 3),
           repr(field_text(field)))
    send(app, "alt+Left")
    report("Back brings the results and their text back",
           wait_for(lambda: results_group(app, "filler") is not None and field_text(field) == "filler", 3))
    send(app, "ctrl+l")
    send(app, "Escape")
    report("Escape in the field clears it and returns to the page before, focus in the field",
           wait_for(lambda: results_group(app, "filler") is None and field_text(field) == ""
                    and card(app, ALBUM) is not None, 3) and has(field, Atspi.StateType.FOCUSED),
           repr(field_text(field)))

    if search_for(app, "track"):
        send(app, "Down")
        wait_for(lambda: focus_starts(app, "Top result:"), 2)
        send(app, "shift+Tab")
        send(app, "Right")
        send(app, "Down")
        report("the Tracks tab of 'track', focus on its first row",
               wait_for(lambda: focus_starts(app, "Zinc Hours track,"), 2), repr(focus_name(app)))
        send(app, "Return")
        report("Enter on a track row plays it", title_becomes(app, "Zinc Hours track", 3), playing_title(app))
        send(app, "ctrl+Right")
        report("Next plays the next result, from another album",
               title_becomes(app, "Amber Road track", 3), playing_title(app))
        pause_now(app)
        send(app, "Escape")
    else:
        report("a search for 'track'", False)

    if search_for(app, "guest"):
        report("an artist comes before a track as the top result",
               wait_for(lambda: find(app, name=f"Top result: {GUEST}, artist"), 2) is not None)
        send(app, "Escape")
    else:
        report("a search for 'guest'", False)

    if search_for(app, "19 guest"):
        albums_tab = find(app, roles={"page tab"}, prefix="Albums")
        report("a tab with no results is disabled: 'Albums, 0 results'",
               albums_tab is not None and albums_tab.get_name() == "Albums, 0 results"
               and not enabled(albums_tab), repr(albums_tab and albums_tab.get_name()))
        send(app, "Down")
        report("the top result can be a track",
               wait_for(lambda: focus_name(app) == f"Top result: {LAST} guest, track, {GUEST}", 2),
               repr(focus_name(app)))
        send(app, "Return")
        report("Enter on a top track plays it", title_becomes(app, f"{LAST} guest", 3), playing_title(app))
        pause_now(app)
        send(app, "Escape")
    else:
        report("a search for '19 guest'", False)

    if search_for(app, "xyz"):
        report("no results: \"Nothing found for 'xyz'\" and the file-name hint",
               find(app, name="Nothing found for 'xyz'") is not None
               and find(app, name="Files without tags are searched by file name") is not None)
        tabs = [find(app, roles={"page tab"}, prefix=p) for p in ("Tracks", "Albums")]
        report("with no results the Tracks and Albums tabs are disabled",
               all(t is not None and not enabled(t) for t in tabs))
        send(app, "Return")
        report("Enter with no results leaves focus in the field",
               has(field, Atspi.StateType.FOCUSED), repr(focus_name(app)))
        send(app, "Escape")
    else:
        report("a search for 'xyz'", False)

    check_recent(app)
    check_untagged(app, music)
    focus_region(app, "Main area")
    report("the search checks end on the Albums tab",
           wait_for(lambda: card(app, ALBUM) is not None, 3) and field_text(field) == "")


RECENT = {"sweep", "filler", "track", "19 guest"}


def recent_items(app):
    """The recent searches shown, top to bottom. No other list item has one of these names."""
    items = [a for a in atspi.find_all(app, roles={"list item"}) if a.get_name() in RECENT]
    return [a.get_name() for a in sorted(items, key=lambda a: extents(a).y)]


def check_recent(app):
    # Remembered when focus moved into their results: 'sweep', 'filler', 'track', '19 guest'; not
    # 'xyz', whose results focus never reached.
    field = search_field(app)
    send(app, "ctrl+l")
    report("the empty field shows the recent searches, newest first",
           wait_for(lambda: recent_items(app) == ["19 guest", "track", "filler", "sweep"], 3),
           str(recent_items(app)))
    named = find(app, name="Recent searches")
    # Slint gives a list to AT-SPI as a list box, as the Library's lists.
    report("they are a list named 'Recent searches'",
           named is not None and named.get_role_name() == "list box",
           repr(named and named.get_role_name()))
    send(app, "Escape")
    report("Escape closes them, focus staying in the field",
           wait_for(lambda: recent_items(app) == [], 2) and has(field, Atspi.StateType.FOCUSED))
    focus_region(app, "Main area")
    send(app, "slash")
    wait_for(lambda: recent_items(app) != [], 2)
    send(app, "Down")
    report("Down moves into the list",
           wait_for(lambda: focus_name(app) == "19 guest", 2), repr(focus_name(app)))
    send(app, "Down")
    send(app, "Delete")
    report("Delete removes 'track'; focus on the next one",
           wait_for(lambda: recent_items(app) == ["19 guest", "filler", "sweep"]
                    and focus_name(app) == "filler", 3), f"{recent_items(app)}, {focus_name(app)!r}")
    send(app, "Down")
    send(app, "Return")
    report("Enter runs an older search, focus back in the field",
           wait_for(lambda: results_group(app, "sweep") is not None and field_text(field) == "sweep", 3)
           and has(field, Atspi.StateType.FOCUSED), repr(field_text(field)))
    send(app, "Escape")
    report("it is now the newest",
           wait_for(lambda: recent_items(app) == ["sweep", "19 guest", "filler"], 3), str(recent_items(app)))
    for _ in range(4):
        send(app, "Down")
    report("Down past the last search reaches Clear", wait_for(lambda: focus_name(app) == "Clear", 2),
           repr(focus_name(app)))
    send(app, "Return")
    report("Clear empties the list, focus back in the field",
           wait_for(lambda: recent_items(app) == [], 3) and has(field, Atspi.StateType.FOCUSED),
           str(recent_items(app)))


def check_untagged(app, music):
    path = music / "untagged-memo-0427.flac"
    shutil.copy(next(music.rglob("01 Track.flac")), path)
    f = FLAC(path)
    f.delete()
    f.clear_pictures()
    f.save()
    try:
        if not search_for(app, "memo"):
            # The file may not be scanned yet; the results follow the rescan.
            wait_for(lambda: results_group(app, "memo") is not None, 10)
        row = wait_for(lambda: find(app, roles={"list item"}, desc=None, prefix="untagged-memo-0427"), 10)
        report("a file without tags is found by its file name, shown in its row",
               row is not None and "untagged-memo-0427.flac" in row.get_name(),
               repr(row and row.get_name()))
        send(app, "Escape")
    finally:
        path.unlink()
    # The folder watcher rescans after the file goes.
    time.sleep(1.5)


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
    seen = []
    for _ in range(2):
        send(app, "ctrl+s")
        time.sleep(0.3)
        seen.append(next((n for n in ("Shuffle, on", "Shuffle, off") if button(app, n)), None))
    report("Ctrl+S turns shuffle on and off", seen == ["Shuffle, on", "Shuffle, off"], str(seen))


def check_end_of_queue(app):
    if not report("Sweep part 4 (last) started", play_track(app, 4)):
        return
    next_button = lambda: button(app, "Next")  # noqa: E731
    report("Next enabled at the end of the album: the library follows",
           wait_for(lambda: enabled(next_button()), 2))
    focus_region(app, "Main area")
    send(app, "ctrl+r")
    report("Next enabled with repeat all", wait_for(lambda: enabled(next_button()), 2))
    send(app, "ctrl+r")
    report("Next disabled with repeat one", wait_for(lambda: not enabled(next_button()), 2))
    send(app, "ctrl+r")
    wait_for(lambda: button(app, "Repeat: off") is not None, 2)
    atspi.do_action(next_button(), *atspi.OPERATE_ACTIONS)
    report("Next after the last track plays another album's track, with shuffle on",
           wait_for(lambda: button(app, "Shuffle, on") is not None
                    and not (playing_title(app) or "Sweep").startswith("Sweep"), 3),
           repr(playing_title(app)))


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


EMPTY_QUEUE = "Nothing in the queue. Play an album, or press q on any track."
LIST_ROLES = {"list", "list box"}


def side_panel(app):
    return landmark(app, "Side panel")


def queue_column(app):
    """The panel's one list, both parts under their headings (owner's choice, 2026-12-27)."""
    panel = side_panel(app)
    return find(panel, roles=LIST_ROLES, name="Queue") if panel else None


def part_items(app, part):
    """The tracks of a part on screen, in order: "next in queue" or "next from" is in their
    names; [] while the column is being made again."""
    try:
        return [a for a in atspi.find_all(queue_column(app), roles={"list item"})
                if f", {part}, " in (a.get_name() or "")]
    except GLib.Error:
        return []


def part_rows(app, part):
    try:
        return [a.get_name() for a in part_items(app, part)]
    except GLib.Error:
        return []


def added_rows(app):
    return part_rows(app, "next in queue")


def from_rows(app):
    return part_rows(app, "next from")


def has_added(app):
    return find(side_panel(app), name="Next in queue") is not None


def from_heading(app):
    """The "Next from" heading's text: "Next from: Search results"."""
    found = find(side_panel(app), prefix="Next from: ")
    return found.get_name() if found else None


def title_of(name):
    return name.split(", ")[0] if name else None


def now_row(app):
    try:
        panel = side_panel(app)
        if panel is None:
            return None
        return next((a for a in atspi.find_all(panel, roles=BUTTON)
                     if (a.get_name() or "").endswith(", now playing")), None)
    except GLib.Error:
        return None


def now_row_title(app):
    row = now_row(app)
    return title_of(row.get_name()) if row else None


def from_count(app):
    """The "Next from" count, from a row on screen ("..., next from, 3 of 18"): its heading
    scrolls away with the column."""
    rows = from_rows(app)
    return int(rows[0].rsplit(" of ", 1)[1]) if rows else None


def heading_count(app):
    """The count the "Next from" heading shows, while it is on screen: "18 tracks"."""
    try:
        for a in atspi.find_all(side_panel(app)):
            n = a.get_name() or ""
            if re.fullmatch(r"[\d,]+ tracks?", n):
                return int(n.split(" ")[0].replace(",", ""))
    except GLib.Error:
        pass
    return None


def focused_in_panel(app):
    return focus_landmark(app) == "Side panel"


def check_queue_empty(app):
    """Before anything has played: the empty text, and F9 never moves focus (section 1)."""
    focus_region(app, "Main area")
    before = focus_name(app)
    send(app, "F9")
    report("F9 opens the side panel on the Queue tab",
           wait_for(lambda: side_panel(app) is not None, 2)
           and has(find(side_panel(app), roles={"page tab"}, name="Queue"), Atspi.StateType.SELECTED))
    report("F9 leaves focus where it was", focus_name(app) == before and focus_landmark(app) == "Main area",
           repr(focus_name(app)))
    report("an empty queue says what to do",
           wait_for(lambda: find(side_panel(app), name=EMPTY_QUEUE), 2) is not None)
    send(app, "F9")
    report("F9 again closes it, focus still in place",
           wait_for(lambda: side_panel(app) is None, 2) and focus_name(app) == before)
    send(app, "ctrl+l")
    wait_for(lambda: has(search_field(app), Atspi.StateType.FOCUSED), 2)
    send(app, "F9")
    opened = wait_for(lambda: side_panel(app) is not None, 2)
    send(app, "F9")
    report("F9 works in the search field too, typing nothing",
           opened and wait_for(lambda: side_panel(app) is None, 2)
           and has(search_field(app), Atspi.StateType.FOCUSED) and field_text(search_field(app)) == "",
           repr(field_text(search_field(app))))
    focus_region(app, "Main area")


def queue_set_up(app):
    """Now playing Sweep part 2, paused; Next in queue Sweep part 3, 4 and 1 (30 s tracks, so
    nothing moves on while a check reads); Next from the other "filler" search results."""
    pause_now(app)
    if side_panel(app) is None:
        send(app, "F9")
        wait_for(lambda: side_panel(app) is not None, 2)
    clear = find(side_panel(app), roles=BUTTON, name="Clear Next in queue")
    if clear is not None:
        atspi.do_action(clear, *atspi.OPERATE_ACTIONS)
        wait_for(lambda: not has_added(app), 2)
    if not open_album(app, ALBUM):
        return False
    focus_region(app, "Main area")
    for _ in range(4):
        send(app, "Tab")
    if not wait_for(lambda: focus_starts(app, "1, Sweep part 1,"), 2):
        return False
    for key in ("q", "End", "q", "Up", "q", "Up", "q"):
        send(app, key)
    if not wait_for(lambda: [title_of(n) for n in added_rows(app)]
                    == ["Sweep part 2", "Sweep part 3", "Sweep part 4", "Sweep part 1"], 3):
        return False
    if not search_for(app, "filler"):
        return False
    send(app, "Down")
    send(app, "Down")
    if not wait_for(lambda: focus_starts(app, "Filler"), 2):
        return False
    send(app, "Return")
    # The 1 s filler ends and the first hand-added track plays.
    if not title_becomes(app, "Sweep part 2", 6):
        return False
    pause_now(app)
    send(app, "Escape")
    return wait_for(lambda: results_group(app, "filler") is None, 3) is not None


def focus_panel_start(app):
    """Focus on the panel's Now playing row, whatever had the panel's focus last: Tab from the
    tab bar or close button, Shift+Tab from below it (Tab from a Next from row leaves the panel)."""
    focus_region(app, "Side panel")
    for _ in range(5):
        name = focus_name(app) or ""
        if name.endswith(", now playing"):
            return True
        send(app, "Tab" if name in ("Queue", "Now playing", "Close side panel", "Show history") else "shift+Tab")
    return (focus_name(app) or "").endswith(", now playing")


def album_row(app, n):
    """Focus on row n of the test album's page, opening it if it is not shown; the page keeps
    its last focus item, so the way there depends on where that was."""
    if album_page(app, ALBUM) is None and not open_album(app, ALBUM):
        return False
    focus_region(app, "Main area")
    if not keys_until(app, "Tab", lambda name: name.startswith("1, Sweep part ") or ", Sweep part " in name, 4):
        return False
    send(app, "Home")
    return keys_until(app, "Down", lambda name: name.startswith(f"{n}, Sweep part {n},"), n)


def keys_until(app, key, want, tries=40):
    for _ in range(tries):
        if want(focus_name(app) or ""):
            return True
        send(app, key)
    return want(focus_name(app) or "")


def played_rows(app):
    return part_rows(app, "played")


def history_button(app):
    return find(side_panel(app), roles=BUTTON | {"toggle button"}, name="Show history")


def check_play_history(app):
    """The History button and the played tracks above Now playing (docs/design.md section 6).
    A 1 s filler track was the last to play to its end; two tracks wait hand-added. Longer tracks
    can be in the history too: how far they played depends on the checks before."""
    button_shown = history_button(app)
    report("the history is hidden at first, behind a History toggle that is off",
           button_shown is not None and not checked(button_shown) and played_rows(app) == [], repr(played_rows(app)))
    waiting = [title_of(n) for n in added_rows(app)]
    focus_panel_start(app)
    now = focus_name(app)
    send(app, "shift+Tab")
    report("Shift+Tab from the Now playing row reaches it", focus_name(app) == "Show history", repr(focus_name(app)))
    send(app, "Return")
    rows = wait_for(lambda: played_rows(app), 2) or []
    report("Enter shows the played tracks, each once: 'Filler ..., played, 5 of 5', focus stays",
           rows != [] and checked(history_button(app)) and focus_name(app) == "Show history"
           and rows[-1].startswith("Filler")
           and len({title_of(n) for n in rows}) == len(rows)
           and rows[-1].endswith(f", played, {rows[-1].rsplit(' of ', 1)[1]} of {rows[-1].rsplit(' of ', 1)[1]}"),
           f"{rows!r}, {focus_name(app)!r}")
    items = part_items(app, "played")
    row = now_row(app)
    report("the newest sits right above the 'Now playing' heading",
           items != [] and row is not None
           and 0 <= extents(row).y - extents(items[-1]).y - extents(items[-1]).height <= extents(items[-1]).height,
           f"{items and extents(items[-1]).y}, now {row and extents(row).y}")
    send(app, "Tab")
    on_now = focus_name(app) == now
    send(app, "Tab")
    report("Tab from Now playing goes to the queue, not to the played tracks",
           on_now and focus_name(app) in added_rows(app), repr(focus_name(app)))
    focus_panel_start(app)
    send(app, "Up")
    report("Tab goes on to Now playing, Up from there to the newest played track",
           on_now and rows != [] and wait_for(lambda: focus_name(app) == rows[-1], 2), repr(focus_name(app)))
    queue = (added_rows(app), from_rows(app))
    send(app, "Delete")
    send(app, "alt+Up")
    time.sleep(0.3)
    report("Delete and Alt+Up do nothing to a played track, nor to the queue",
           rows != [] and focus_name(app) == rows[-1] and played_rows(app) == rows
           and (added_rows(app), from_rows(app)) == queue, repr(focus_name(app)))
    send(app, "Down")
    report("Down goes back to Now playing", wait_for(lambda: focus_name(app) == now, 2), repr(focus_name(app)))
    send(app, "Up")
    chosen = title_of(focus_name(app))
    send(app, "Return")
    report("Enter plays it now", title_becomes(app, chosen, 3), repr(playing_title(app)))
    # The 1 s filler ends.
    carried_on = waiting != [] and title_becomes(app, waiting[0], 6)
    pause_now(app)
    report("then the queue carries on where it was: the first hand-added plays, the others wait",
           carried_on and [title_of(n) for n in added_rows(app)] == waiting[1:],
           f"{playing_title(app)!r}, waiting {added_rows(app)!r}")
    report("focus is on the Now playing row", wait_for(lambda: (focus_name(app) or "").endswith(", now playing"), 2),
           repr(focus_name(app)))
    send(app, "F9")
    wait_for(lambda: side_panel(app) is None, 2)
    send(app, "F9")
    report("closing the panel hides the history",
           wait_for(lambda: history_button(app) is not None, 2) and not checked(history_button(app))
           and played_rows(app) == [], repr(played_rows(app)))


def check_queue(app):
    xtest.move_pointer(0, 0)
    if not report("queue set up: Sweep part 2 playing, three hand-added, filler results next",
                  queue_set_up(app), f"{added_rows(app)!r}, now {now_row_title(app)!r}"):
        return
    added = added_rows(app)
    report("hand-added rows read 'So What, Miles Davis, 1 of 2'",
           added == [f"Sweep part {n}, {ARTIST}, next in queue, {i} of 3" for i, n in ((1, 3), (2, 4), (3, 1))],
           repr(added))
    names = from_rows(app)
    count = from_count(app)
    report("one list 'Queue'; heading 'Next from: Search results' with its count; rows say their part",
           queue_column(app) is not None and from_heading(app) == "Next from: Search results"
           and count is not None and count >= 8 and heading_count(app) == count and len(names) >= 4
           and all(n.startswith("Filler") and n.endswith(f", next from, {i + 1} of {count}")
                   for i, n in enumerate(names)),
           f"{from_heading(app)!r}, {count}, {names[:3]!r}")
    report("the Now playing row: 'Sweep part 2, Calando Test, now playing'",
           now_row(app) is not None and now_row(app).get_name() == f"Sweep part 2, {ARTIST}, now playing")
    heading = next((a for a, _ in atspi.walk(side_panel(app)) if a.get_name() == "Now playing"
                    and a.get_role_name() not in ("page tab", "push button")), None)
    row = now_row(app)
    report("the 'Now playing' heading sits right above its row",
           heading is not None and row is not None
           and extents(heading).y + extents(heading).height <= extents(row).y + 2
           and extents(row).y - extents(heading).y < 2 * extents(row).height,
           f"heading {heading and extents(heading)}, row {row and extents(row)}")
    report("the bottom bar's track info is still found first",
           playing_title(app) == "Sweep part 2", repr(playing_title(app)))

    # F9 with a full queue, focus in the main area.
    focus_region(app, "Main area")
    before = focus_name(app)
    send(app, "F9")
    closed = wait_for(lambda: side_panel(app) is None, 2)
    send(app, "F9")
    report("F9 closes and opens the panel; focus stays in the main area",
           closed and wait_for(lambda: side_panel(app) is not None, 2) and before is not None
           and focus_name(app) == before and focus_landmark(app) == "Main area",
           f"{before!r}, then {focus_name(app)!r} in {focus_landmark(app)!r}")

    # Tab order inside the panel, from the tab bar. Nothing in the panel had focus yet.
    focus_region(app, "Side panel")
    report("F6 into the panel first lands on the Now playing row",
           wait_for(lambda: (focus_name(app) or "").endswith(", now playing"), 2), repr(focus_name(app)))
    for _ in range(3):
        send(app, "shift+Tab")
    start = focus_name(app)
    seen = []
    for _ in range(5):
        send(app, "Tab")
        seen.append(focus_name(app))
    expected = ["Close side panel", "Show history", f"Sweep part 2, {ARTIST}, now playing", added[0], "Clear Next in queue"]
    report("Tab order: tab bar, close, History, Now playing row, the queue (one stop), Clear",
           start == "Queue" and seen == expected, f"{start!r} then {seen!r}")
    send(app, "Tab")
    report("the next Tab leaves the panel", wait_for(lambda: not focused_in_panel(app), 2), repr(focus_name(app)))

    # Edges between the parts.
    focus_panel_start(app)
    keys_until(app, "Down", lambda n: n == added[2], 4)
    send(app, "Down")
    report("Down from the last hand-added row goes on into Next from",
           wait_for(lambda: focus_name(app) == names[0], 2), repr(focus_name(app)))
    send(app, "Up")
    report("Up from the first Next from row goes back to it",
           wait_for(lambda: focus_name(app) == added[2], 2), repr(focus_name(app)))

    # Alt+Down then Alt+Up, each read on its own.
    keys_until(app, "Up", lambda n: n == added[0], 3)
    send(app, "alt+Down")
    report("Alt+Down keeps focus on the moved track and reads its place: '2 of 3'",
           wait_for(lambda: focus_name(app) == f"Sweep part 3, {ARTIST}, next in queue, 2 of 3", 2)
           and [title_of(n) for n in added_rows(app)] == ["Sweep part 4", "Sweep part 3", "Sweep part 1"],
           f"{focus_name(app)!r}, {added_rows(app)!r}")
    send(app, "alt+Up")
    report("Alt+Up moves it back: '1 of 3'",
           wait_for(lambda: focus_name(app) == f"Sweep part 3, {ARTIST}, next in queue, 1 of 3", 2)
           and [title_of(n) for n in added_rows(app)] == ["Sweep part 3", "Sweep part 4", "Sweep part 1"],
           f"{focus_name(app)!r}, {added_rows(app)!r}")

    # Jump in Next in queue: the tracks above it go too (owner's choice, 2026-12-27).
    send(app, "Down")
    send(app, "Return")
    report("Enter on a hand-added track plays it; the ones above it go, the ones below stay",
           title_becomes(app, "Sweep part 4")
           and wait_for(lambda: [title_of(n) for n in added_rows(app)] == ["Sweep part 1"], 2),
           repr(added_rows(app)))
    pause_now(app)
    report("focus moves to the Now playing row",
           wait_for(lambda: focus_name(app) == f"Sweep part 4, {ARTIST}, now playing", 2), repr(focus_name(app)))

    # Jump in Next from: the ones above it are skipped, hand-added still first.
    names = from_rows(app)
    count = from_count(app)
    keys_until(app, "Down", lambda n: n == names[1], 4)
    chosen = focus_name(app)
    send(app, "Return")
    # The 1 s filler ends; then the hand-added Sweep part 1 plays.
    report("Enter in Next from skips the rows above it; hand-added tracks still play next",
           title_becomes(app, "Sweep part 1", 6)
           and wait_for(lambda: from_count(app) == count - 2 and title_of(from_rows(app)[0]) == title_of(names[2]), 2),
           f"Enter on {chosen!r}; playing {playing_title(app)!r}; next from {from_count(app)} vs {count}, "
           f"{from_rows(app)[:1]!r}")
    pause_now(app)
    report("Next in queue empties as its last track plays",
           side_panel(app) is not None and from_rows(app) != [] and added_rows(app) == [] and not has_added(app),
           repr(added_rows(app)))

    # Alt+Up on the first Next from row makes it hand-added, three times.
    names = from_rows(app)
    count = from_count(app)
    focus_panel_start(app)
    keys_until(app, "Down", lambda n: n == names[0], 3)
    send(app, "alt+Up")
    report("Alt+Up on the first Next from row makes it the last hand-added track, focus kept",
           wait_for(lambda: focus_name(app) == f"{title_of(names[0])}, {names[0].split(', ')[1]}, next in queue, 1 of 1", 2)
           and from_count(app) == count - 1 and from_rows(app)[0].startswith(title_of(names[1]) + ","),
           f"{focus_name(app)!r}, {from_count(app)}")
    for i in (1, 2):
        send(app, "Down")
        send(app, "alt+Up")
        wait_for(lambda: focus_name(app) == f"{title_of(names[i])}, {names[i].split(', ')[1]}, next in queue, {i + 1} of {i + 1}", 2)
    hand = [title_of(n) for n in added_rows(app)]
    if not report("two more the same way, each at the end", hand == [title_of(n) for n in names[:3]],
                  repr(hand)):
        return

    # A row above the focused one goes by a click on its remove button: focus stays on the
    # third track, not on the row that took the removed one's place.
    wait_for(lambda: focus_starts(app, hand[2] + ","), 2)
    first = next(iter(part_items(app, "next in queue")), None)
    removed = False
    if first is not None:
        box = extents(first)
        xtest.move_pointer(box.x + box.width // 2, box.y + box.height // 2)
        remove = wait_for(lambda: find(side_panel(app), roles=BUTTON, name=f"Remove {hand[0]} from queue"), 2)
        if remove is not None:
            box = extents(remove)
            xtest.move_pointer(box.x + box.width // 2, box.y + box.height // 2)
            time.sleep(0.2)
            if not has(frame(app), Atspi.StateType.ACTIVE):
                raise NotActive("the remove button click")
            xtest.click_button(1)
            removed = wait_for(lambda: [title_of(n) for n in added_rows(app)] == hand[1:], 2)
    xtest.move_pointer(0, 0)
    report("the [x] of the row above removes it; focus stays on the same track, now '2 of 2'",
           removed and wait_for(lambda: focus_starts(app, hand[2] + ",")
                                and focus_name(app).endswith(", 2 of 2"), 2),
           f"{added_rows(app)!r}, {focus_name(app)!r}")

    # Delete: focus to the row that came next.
    send(app, "Up")
    wait_for(lambda: focus_starts(app, hand[1] + ","), 2)
    send(app, "Delete")
    report("Delete removes the row; focus moves to the next one",
           wait_for(lambda: [title_of(n) for n in added_rows(app)] == [hand[2]], 2)
           and wait_for(lambda: focus_starts(app, hand[2] + ",") and (focus_name(app) or "").endswith("1 of 1"), 2),
           f"{added_rows(app)!r}, {focus_name(app)!r}")

    # Delete on the last row of Next from: focus to the one before.
    send(app, "Down")
    send(app, "End")
    wait_for(lambda: (focus_name(app) or "").endswith(f"{from_count(app)} of {from_count(app)}"), 2)
    count = from_count(app)
    previous = title_of(from_rows(app)[-2])
    send(app, "Delete")
    report("Delete on the last row moves focus to the row before it, now the last",
           wait_for(lambda: from_count(app) == count - 1, 2)
           and wait_for(lambda: focus_starts(app, previous + ",")
                        and focus_name(app).endswith(f", {count - 1} of {count - 1}"), 2),
           f"{focus_name(app)!r} vs {previous!r}")

    # The wheel scrolls Clear's heading away while Clear has focus: focus moves to a track on
    # screen and keys still work.
    send(app, "Tab")
    on_clear = wait_for(lambda: focus_name(app) == "Clear Next in queue", 2)
    column = queue_column(app)
    gone = False
    if on_clear and column is not None:
        box = extents(column)
        xtest.move_pointer(box.x + box.width // 2, box.y + box.height // 2)
        time.sleep(0.2)
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("the wheel over the queue")
        for _ in range(6):
            xtest.click_button(5)
            time.sleep(0.05)
        gone = wait_for(lambda: not has_added(app), 2)
    xtest.move_pointer(0, 0)
    report("the wheel scrolling Clear away moves focus to a track on screen",
           gone and wait_for(lambda: focused_in_panel(app) and ", next " in (focus_name(app) or ""), 2),
           f"scrolled {gone}, focus {focus_name(app)!r}")
    before = focus_name(app)
    send(app, "Down")
    report("and keys still work there",
           wait_for(lambda: focus_name(app) not in (None, before) and focused_in_panel(app), 2),
           f"{before!r} then {focus_name(app)!r}")

    # Clear: only the hand-added part goes; focus to the first Next from row.
    count = from_count(app)
    send(app, "Tab")
    wait_for(lambda: focus_name(app) == "Clear Next in queue", 2)
    send(app, "Return")
    report("Clear empties Next in queue only; focus to the first Next from row",
           wait_for(lambda: not has_added(app), 2) and from_count(app) == count
           and wait_for(lambda: (focus_name(app) or "").endswith(f", next from, 1 of {count}"), 2),
           f"{focus_name(app)!r}, {from_count(app)}")

    # The track moving on keeps focus on the same hand-added track.
    if album_row(app, 4):
        send(app, "q")
        send(app, "Up")
        send(app, "q")
    added = wait_for(lambda: [title_of(n) for n in added_rows(app)] == ["Sweep part 3", "Sweep part 4"], 3)
    focus_panel_start(app)
    keys_until(app, "Down", lambda n: n == f"Sweep part 4, {ARTIST}, next in queue, 2 of 2", 3)
    send(app, "ctrl+Right")
    report("the next track starting keeps focus on the same track, now '1 of 1'",
           added and title_becomes(app, "Sweep part 3")
           and wait_for(lambda: focus_name(app) == f"Sweep part 4, {ARTIST}, next in queue, 1 of 1", 2), repr(focus_name(app)))
    pause_now(app)

    # Drags: within Next from, and from Next from onto Next in queue.
    names = from_rows(app)
    items = part_items(app, "next from")
    if len(items) >= 3:
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("the first drag")
        a, b = extents(items[0]), extents(items[2])
        # A quarter down the first row: the gap above it, whatever the few pixels between
        # screen and window coordinates.
        xtest.drag(1, (a.x + a.width // 3, b.y + b.height // 2), (a.x + a.width // 3, a.y + a.height // 4))
        time.sleep(0.5)
    report("dragging a Next from row above the first puts it first",
           wait_for(lambda: [title_of(n) for n in from_rows(app)[:3]]
                    == [title_of(names[2]), title_of(names[0]), title_of(names[1])], 2),
           repr(from_rows(app)[:3]))
    names = from_rows(app)
    count = from_count(app)
    items = part_items(app, "next from")
    target = next(iter(part_items(app, "next in queue")), None)
    if items and target is not None:
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("the second drag")
        a, b = extents(items[0]), extents(target)
        xtest.drag(1, (a.x + a.width // 3, a.y + a.height // 2), (b.x + b.width // 3, b.y + b.height // 4))
        time.sleep(0.5)
    xtest.move_pointer(0, 0)
    report("dragging it onto Next in queue makes it hand-added, before the track it is dropped on",
           wait_for(lambda: [title_of(n) for n in added_rows(app)] == [title_of(names[0]), "Sweep part 4"], 2)
           and from_count(app) == count - 1, f"{added_rows(app)!r}, {from_count(app)}")

    check_play_history(app)

    # The close button.
    focus_region(app, "Side panel")
    close = find(side_panel(app), roles=BUTTON, name="Close side panel")
    atspi.do_action(close, *atspi.OPERATE_ACTIONS)
    report("Close side panel closes it; focus goes to the main area",
           wait_for(lambda: side_panel(app) is None, 2)
           and wait_for(lambda: focus_landmark(app) == "Main area", 2), repr(focus_name(app)))

    # "Next from: Tracks" from the Library's Tracks tab.
    focus_region(app, "Sidebar")
    atspi.do_action(find(app, prefix="Library"), *atspi.OPERATE_ACTIONS)
    focus_region(app, "Main area")
    send(app, "ctrl+Page_Down")
    send(app, "ctrl+Page_Down")
    if wait_for(lambda: focus_name(app) == "Tracks", 2):
        send(app, "Tab")
        send(app, "Down")
    send(app, "Home")
    wait_for(lambda: focused(app) is not None and focused(app).get_role_name() == "list item", 2)
    send(app, "Return")
    title_becomes(app, "Sweep part 1")
    pause_now(app)
    send(app, "F9")
    report("playing from the Tracks tab shows 'Next from: Tracks'",
           wait_for(lambda: from_heading(app) == "Next from: Tracks", 2), repr(from_heading(app)))
    # The checks after this one expect Next to play the next track of the album, not a
    # hand-added one left here.
    if has_added(app):
        focus_panel_start(app)
        keys_until(app, "Tab", lambda n: n == "Clear Next in queue", 4)
        send(app, "Return")
    report("the queue checks leave Next in queue empty",
           side_panel(app) is not None and wait_for(lambda: not has_added(app), 2)
           and added_rows(app) == [] and from_heading(app) is not None,
           f"panel {side_panel(app) is not None}, {added_rows(app)!r}, {from_heading(app)!r}, "
           f"focus {focus_name(app)!r}")
    send(app, "F9")
    focus_region(app, "Main area")
    send(app, "ctrl+Page_Up")
    send(app, "ctrl+Page_Up")
    wait_for(lambda: card(app, ALBUM) is not None, 3)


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
        if not report("Sweep part 1 started for the message checks", play_track(app, 1)):
            return
        focus_region(app, "Main area")
        send(app, "End")
        on_last = wait_for(lambda: focus_starts(app, LAST + ","), 2)
        report("End focuses the last card", on_last, repr(focus_name(app)))
        before = focus_name(app)
        # Next to a file deleted a moment ago, before the folder watcher drops it.
        message = "Skipped 02 Sweep part 2.flac: file is missing"
        (folder / "02 Sweep part 2.flac").unlink()
        atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
        shown = wait_for(lambda: find(app, name=message), 5)
        shown_at = time.time()
        report("a skipped file's message shows in the status strip", shown is not None)
        report("it reaches AT-SPI as an announcement", announcements.wait_for_text(message, 3),
               str(announcements.texts[-3:]))
        report("focus stays where it was", focus_name(app) == before, repr(focus_name(app)))
        # The new album list replaces every card, and the selected place moves up one card:
        # focus was once lost this way in the track list, which left every key dead.
        # That card is scrolled away, so the last one moving up a place shows it went: a key sent
        # earlier moves in the old list.
        place = extents(card(app, LAST)).x
        (folder / "Delta Ash - Zinc Hours" / "01 Track.flac").unlink()
        dropped = wait_for(lambda: (last := card(app, LAST)) and extents(last).x != place, 5)
        report("the folder watcher's new list drops the deleted album's card", dropped)
        report("focus stays on the same card when the grid gets shorter",
               wait_for(lambda: focus_name(app) == before, 2), repr(focus_name(app)))
        send(app, "Left")
        report("keys still move focus in the new grid",
               wait_for(lambda: focus_starts(app, FILLER[-2] + ","), 2), repr(focus_name(app)))
        gone = wait_for(lambda: find(app, name=message) is None, 13)
        stayed = time.time() - shown_at
        report("the message stays about 10 s", gone and 9 <= stayed <= 11.5, f"{stayed:.1f} s")

        message = "Skipped 04 Sweep part 4.flac: file is missing"
        title_becomes(app, "Sweep part 3")
        (folder / "04 Sweep part 4.flac").unlink()
        atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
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


def order_by_keys(app, expected):
    """Album names card by card, Home then Right to the end: rows past the screen are only
    made when scrolled to, so the whole grid cannot be read at once."""
    if not wait_for(lambda: cards_in_order(app)[:1] == expected[:1], 3):
        return cards_in_order(app)[:1]
    focus_region(app, "Main area")
    send(app, "Home")
    wait_for(lambda: focus_starts(app, expected[0] + ","), 2)
    names = [(focus_name(app) or "").split(",")[0]]
    for _ in expected[1:]:
        send(app, "Right")
        wait_for(lambda: (focus_name(app) or "").split(",")[0] != names[-1], 2)
        names.append((focus_name(app) or "").split(",")[0])
    return names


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
    order = order_by_keys(app, BY_ARTIST)
    report("sorted by artist at start", order == BY_ARTIST, str(order))

    focus_region(app, "Main area")
    moves = [("Home", ALBUM), ("Right", "Zinc Hours"), ("Down", BY_ARTIST[1 + COLUMNS]),
             ("Up", "Zinc Hours"), ("Left", ALBUM), ("End", LAST), ("Home", ALBUM),
             ("Page_Down", BY_ARTIST[COLUMNS * PAGE_ROWS]), ("Page_Up", ALBUM)]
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
                       "Quiet Field", ALBUM, *FILLER]
            order = order_by_keys(app, by_year)
            report("Year sorts newest first, no year last", order == by_year, str(order))
            report("the button reads 'Sort by: Year'",
                   wait_for(lambda: button(app, "Sort by: Year") is not None, 2))
        atspi.do_action(button(app, "Sort by: Year"), *atspi.OPERATE_ACTIONS)
        artist = wait_for(lambda: find(app, roles={"list item"}, name="Artist"), 3)
        if artist:
            atspi.do_action(artist, *atspi.OPERATE_ACTIONS)
        order = order_by_keys(app, BY_ARTIST)
        report("back to the artist order", order == BY_ARTIST, str(order))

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
    send(app, "shift+Return")
    report("Shift+Enter on the next card plays that album",
           title_becomes(app, "Quiet Field track"), repr(playing_title(app)))
    amber, quiet = card(app, "Amber Road"), card(app, "Quiet Field")
    report("only the playing album is marked", amber is not None and quiet is not None
           and not amber.get_name().endswith(", playing")
           and quiet.get_name().endswith(", playing"))

    send(app, "Menu")
    play_item = wait_for(lambda: find(app, roles={"list item"}, name="Play"), 3)
    report("the menu key opens the card menu with Play, Shuffle, Add to queue and Album info",
           play_item is not None and find(app, roles={"list item"}, name="Shuffle") is not None
           and find(app, roles={"list item"}, name="Add to queue") is not None
           and find(app, roles={"list item"}, name="Album info") is not None
           and focus_name(app) == "Play", repr(focus_name(app)))
    send(app, "Down")
    report("Down moves to Shuffle", wait_for(lambda: focus_name(app) == "Shuffle", 2),
           repr(focus_name(app)))
    send(app, "Down")
    report("Down moves to Add to queue", wait_for(lambda: focus_name(app) == "Add to queue", 2),
           repr(focus_name(app)))
    send(app, "Escape")
    report("Escape closes the card menu and focus goes back to the card",
           wait_for(lambda: find(app, roles={"list item"}, name="Add to queue") is None, 2)
           and wait_for(lambda: focus_starts(app, "Quiet Field,"), 2), repr(focus_name(app)))
    pause_now(app)


def main_button(app, name):
    """A button of the page in the main area."""
    main = landmark(app, "Main area")
    return find(main, roles=BUTTON, name=name) if main else None


def row_name(n, playing=False):
    return f"{n}, Sweep part {n}, {ARTIST}, 30 seconds" + (", playing" if playing else "")


def check_album_page(app):
    pause_now(app)
    focus_region(app, "Main area")
    send(app, "Home")
    if not report("focus on the test album's card", wait_for(lambda: focus_starts(app, ALBUM + ","), 2),
                  repr(focus_name(app))):
        return
    send(app, "Return")
    report("Enter on a card opens its album page",
           wait_for(lambda: album_page(app, ALBUM), 3) is not None)
    report("the grid is hidden on the album page", card(app, ALBUM) is None)
    report("start focus on Play when opened from the grid",
           wait_for(lambda: focus_name(app) == "Play" and focus_landmark(app) == "Main area", 2),
           f"{focus_name(app)!r} in {focus_landmark(app)!r}")
    for text in (ARTIST, "4 tracks, 2 min"):
        report(f"header reads {text!r}", find(app, name=text) is not None)
    names = [a.get_name() for a in atspi.find_all(landmark(app, "Main area"), roles={"list item"})]
    report("track rows: number, title, artist, length", names == [row_name(n) for n in (1, 2, 3, 4)],
           str(names))
    report("no disc headers on a one-disc album", find(app, prefix="Disc ") is None)

    order = ["Shuffle", "Add to queue", "Album menu", row_name(1)]
    seen = []
    for _ in order:
        send(app, "Tab")
        wait_for(lambda: focus_name(app) != (seen[-1] if seen else "Play"), 2)
        seen.append(focus_name(app))
    report("Tab order: Play, Shuffle, Add to queue, Album menu, then the track list", seen == order, str(seen))
    send(app, "shift+Tab")
    report("Shift+Tab from the list goes back to the album menu button",
           wait_for(lambda: focus_name(app) == "Album menu", 2), repr(focus_name(app)))
    send(app, "Tab")
    send(app, "Tab")
    report("the track list is one Tab stop: the next Tab leaves the main area",
           wait_for(lambda: focus_landmark(app) in ("Status", "Player"), 2), repr(focus_name(app)))
    focus_region(app, "Main area")
    report("F6 back into the main area returns to the row",
           wait_for(lambda: focus_name(app) == row_name(1), 2), repr(focus_name(app)))

    send(app, "Down")
    report("Down moves to the next row", wait_for(lambda: focus_name(app) == row_name(2), 2),
           repr(focus_name(app)))
    send(app, "Return")
    report("Enter plays from that track", title_becomes(app, "Sweep part 2"), repr(playing_title(app)))
    report("the playing row says 'playing'",
           wait_for(lambda: focus_name(app) == row_name(2, playing=True), 2), repr(focus_name(app)))
    report("the album's Play button turns into Pause",
           wait_for(lambda: main_button(app, "Pause") is not None, 2))
    send(app, "End")
    report("End moves to the last row", wait_for(lambda: focus_name(app) == row_name(4), 2),
           repr(focus_name(app)))
    send(app, "q")
    report("q confirms 'Added 1 track to queue'",
           wait_for(lambda: find(app, name="Added 1 track to queue"), 2) is not None)
    atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
    report("q put the track next in the queue", title_becomes(app, "Sweep part 4"),
           repr(playing_title(app)))
    send(app, "Home")
    report("Home moves to the first row", wait_for(lambda: focus_name(app) == row_name(1), 2),
           repr(focus_name(app)))
    send(app, "Up")
    report("Up from the first row goes to Play",
           wait_for(lambda: focus_name(app) in ("Play", "Pause"), 2), repr(focus_name(app)))
    send(app, "Down")
    report("Down from Play goes to the track list",
           wait_for(lambda: focus_name(app) == row_name(1), 2), repr(focus_name(app)))

    add = main_button(app, "Add to queue")
    if report("the album page's 'Add to queue' button", add is not None):
        atspi.do_action(add, *atspi.OPERATE_ACTIONS)
        report("Add to queue confirms 'Added 4 tracks to queue'",
               wait_for(lambda: find(app, name="Added 4 tracks to queue"), 2) is not None)
        played = []
        for n in (1, 2, 3, 4):
            atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
            if title_becomes(app, f"Sweep part {n}"):
                played.append(n)
        report("Add to queue queued the whole album in order", played == [1, 2, 3, 4], str(played))
        atspi.do_action(add, *atspi.OPERATE_ACTIONS)
        send(app, "alt+Left")
        wait_for(lambda: focus_starts(app, ALBUM + ","), 3)
        send(app, "shift+Return")
        report("Play on the card plays the album from its first track", title_becomes(app, "Sweep part 1"))
        atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
        report("with nothing else in the queue: Next goes to its second track",
               title_becomes(app, "Sweep part 2"), repr(playing_title(app)))
        send(app, "alt+Right")
        wait_for(lambda: album_page(app, ALBUM) is not None, 3)
    shuffle = main_button(app, "Shuffle")
    if report("the album page's Shuffle button", shuffle is not None):
        # The album plays already: only a new start puts the position back.
        for _ in range(3):
            send(app, "shift+Right")
        moved = wait_for(lambda: (seek_seconds(app) or 0) >= 15, 2)
        atspi.do_action(shuffle, *atspi.OPERATE_ACTIONS)
        report("Shuffle turns shuffle on and plays the album",
               wait_for(lambda: button(app, "Shuffle, on") is not None, 2)
               and wait_for(lambda: main_button(app, "Pause") is not None, 2)
               and (playing_title(app) or "").startswith("Sweep part ")
               and moved and wait_for(lambda: seek_seconds(app) < 10, 2),
               f"{playing_title(app)!r} at {seek_seconds(app)} s")
        send(app, "ctrl+s")
        report("Ctrl+S turns it off again", wait_for(lambda: button(app, "Shuffle, off") is not None, 2))
        # In the album's own order again, Next reaches its last track, which later checks expect.
        for _ in range(3):
            if title_becomes(app, "Sweep part 4", 1):
                break
            atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
        report("Next then goes on in the album's order to its last track",
               title_becomes(app, "Sweep part 4"), repr(playing_title(app)))
    pause = main_button(app, "Pause")
    if report("the album's Pause button while it plays", pause is not None):
        atspi.do_action(pause, *atspi.OPERATE_ACTIONS)
        report("the album's Pause pauses, and the button turns back into Play",
               wait_for(lambda: player_button(app, "Play") is not None
                        and main_button(app, "Play") is not None, 2))
    pause_now(app)


def dialog(app, heading):
    return find(app, roles={"grouping", "panel"}, name=heading)


def field(app, prefix):
    a = find(app, prefix=prefix)
    return a.get_name() if a else None


def clipboard():
    try:
        return subprocess.run(["xclip", "-o", "-selection", "clipboard"], capture_output=True,
                              text=True, timeout=3).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None


def check_dialogs(app):
    focus_region(app, "Main area")
    send(app, "End")
    if not report("focus on the last row for Track info",
                  wait_for(lambda: focus_starts(app, "4, Sweep part 4,"), 2), repr(focus_name(app))):
        return
    row = focus_name(app)
    send(app, "ctrl+i")
    box = wait_for(lambda: dialog(app, "Track info"), 3)
    report("Ctrl+I on a row opens Track info", box is not None)
    report("Track info shows the format",
           (field(app, "Format: ") or "").startswith("Format: FLAC "), repr(field(app, "Format: ")))
    path = field(app, "File: ")
    report("Track info shows the file path",
           path is not None and path.endswith("/music/04 Sweep part 4.flac"), repr(path))
    report("focus starts on Copy path", wait_for(lambda: focus_name(app) == "Copy path", 2),
           repr(focus_name(app)))
    send(app, "Tab")
    report("Tab moves to Close", wait_for(lambda: focus_name(app) == "Close", 2), repr(focus_name(app)))
    send(app, "Tab")
    report("Tab stays inside the dialog", wait_for(lambda: focus_name(app) == "Copy path", 2),
           repr(focus_name(app)))
    send(app, "Return")
    report("Copy path puts the path on the clipboard",
           wait_for(lambda: path and clipboard() == path[len("File: "):], 2), repr(clipboard()))
    report("the button then reads 'Path copied'",
           wait_for(lambda: focus_name(app) == "Path copied", 2), repr(focus_name(app)))
    send(app, "alt+Left")
    send(app, "space")
    time.sleep(0.5)
    report("while it is open, Alt+Left and Space reach nothing behind it",
           dialog(app, "Track info") is not None and album_page(app, ALBUM) is not None
           and player_button(app, "Play") is not None)
    send(app, "Escape")
    report("Escape closes Track info", wait_for(lambda: dialog(app, "Track info") is None, 2))
    report("focus returns to the row", wait_for(lambda: focus_name(app) == row, 2),
           repr(focus_name(app)))

    send(app, "Menu")
    report("the menu key on a row opens its menu on Add to queue",
           wait_for(lambda: focus_name(app) == "Add to queue", 2), repr(focus_name(app)))
    send(app, "Down")
    focus_becomes(app, "with Add to playlist", "Add to playlist")
    send(app, "Down")
    focus_becomes(app, "and Go to artist", "Go to artist")
    send(app, "Down")
    send(app, "Return")
    report("its Track info opens the dialog", wait_for(lambda: dialog(app, "Track info"), 3) is not None)
    send(app, "Escape")
    report("closing it returns focus to the row",
           wait_for(lambda: dialog(app, "Track info") is None and focus_name(app) == row, 2),
           repr(focus_name(app)))

    send(app, "shift+Tab")
    if not report("Shift+Tab to the album menu button",
                  wait_for(lambda: focus_name(app) == "Album menu", 2), repr(focus_name(app))):
        return
    send(app, "Return")
    focus_becomes(app, "the album menu opens on Add to playlist", "Add to playlist")
    send(app, "Down")
    focus_becomes(app, "with Go to artist under it", "Go to artist")
    send(app, "Down")
    focus_becomes(app, "and Album info", "Album info")
    send(app, "Return")
    report("Album info opens", wait_for(lambda: dialog(app, "Album info"), 3) is not None)
    report("Album info shows the album's format",
           (field(app, "Format: ") or "").startswith("Format: FLAC "), repr(field(app, "Format: ")))
    report("Album info has no file path or Copy path",
           field(app, "File: ") is None and button(app, "Copy path") is None)
    report("focus starts on Close", wait_for(lambda: focus_name(app) == "Close", 2),
           repr(focus_name(app)))
    send(app, "Escape")
    report("Escape returns focus to the album menu button",
           wait_for(lambda: dialog(app, "Album info") is None and focus_name(app) == "Album menu", 2),
           repr(focus_name(app)))
    close = None
    for _ in range(3):
        send(app, "shift+Tab")
    if wait_for(lambda: focus_name(app) == "Play", 2):
        send(app, "ctrl+i")
        close = wait_for(lambda: dialog(app, "Album info") and button(app, "Close"), 3)
    report("Ctrl+I on Play opens Album info", close is not None, repr(focus_name(app)))
    if close is not None:
        atspi.do_action(close, *atspi.OPERATE_ACTIONS)
        report("its Close button closes it and focus returns to Play",
               wait_for(lambda: dialog(app, "Album info") is None and focus_name(app) == "Play", 2),
               repr(focus_name(app)))


def click_over(app, region, button_number):
    area = landmark(app, region)
    if area is None:
        return False
    e = extents(area)
    if not has(frame(app), Atspi.StateType.ACTIVE):
        raise NotActive(f"mouse button {button_number}")
    xtest.move_pointer(e.x + e.width // 2, e.y + min(e.height // 2, 20))
    time.sleep(0.1)
    xtest.click_button(button_number)
    time.sleep(0.1)
    return True


def check_history(app):
    # On the test album's page, opened from its card, focus on Play and the fourth row selected,
    # from the checks before.
    send(app, "Down")
    send(app, "Up")
    if not report("focus on the third row before leaving the page",
                  wait_for(lambda: focus_name(app) == row_name(3), 2), repr(focus_name(app))):
        return
    send(app, "alt+Left")
    report("Alt+Left goes back to the grid, on the card the album was opened from",
           wait_for(lambda: card(app, ALBUM) is not None and focus_starts(app, ALBUM + ","), 3),
           repr(focus_name(app)))
    forward = button(app, "Forward")
    report("Forward is enabled after Back", forward is not None and enabled(forward))
    send(app, "Right")
    wait_for(lambda: focus_starts(app, "Zinc Hours,"), 2)
    send(app, "alt+Right")
    report("Alt+Right goes forward to the album, focus back on the third row",
           wait_for(lambda: album_page(app, ALBUM) is not None and focus_name(app) == row_name(3), 3),
           repr(focus_name(app)))
    send(app, "alt+Left")
    report("Back again lands on the card that had focus when the grid was left",
           wait_for(lambda: focus_starts(app, "Zinc Hours,"), 3), repr(focus_name(app)))

    send(app, "End")
    if not report("End focuses the last card, far down the grid",
                  wait_for(lambda: focus_starts(app, LAST + ","), 2), repr(focus_name(app))):
        return
    time.sleep(0.3)
    y = extents(card(app, LAST)).y
    send(app, "Return")
    report("Enter opens the far card's album", wait_for(lambda: album_page(app, LAST), 3) is not None)
    report("a two-disc album has disc headers",
           find(app, name="Disc 1") is not None and find(app, name="Disc 2") is not None)
    first, guest = f"1, {LAST} track, Kestrel 19, 1 second", f"1, {LAST} guest, {GUEST}, 1 second"
    send(app, "Down")
    report("Down from Play goes to the first disc's row",
           wait_for(lambda: focus_name(app) == first, 2), repr(focus_name(app)))
    send(app, "Down")
    report("Down passes over the disc header to the second disc's row",
           wait_for(lambda: focus_name(app) == guest, 2), repr(focus_name(app)))
    for i, region in enumerate(("Top bar", "Sidebar", "Main area", "Status", "Player")):
        if i > 0:
            click_over(app, region, 9)
            report(f"mouse button 9 over {region} goes forward to the album",
                   wait_for(lambda: album_page(app, LAST) is not None, 3))
        click_over(app, region, 8)
        back = wait_for(lambda: card(app, LAST) is not None and focus_starts(app, LAST + ","), 3)
        time.sleep(0.3)
        same = back and extents(card(app, LAST)).y == y
        report(f"mouse button 8 over {region}: back on the far card at the same scroll position",
               back and same, f"focus {focus_name(app)!r}, y {card(app, LAST) and extents(card(app, LAST)).y} vs {y}")
    xtest.move_pointer(0, 0)

    send(app, "alt+Right")
    wait_for(lambda: album_page(app, LAST) is not None, 3)
    send(app, "alt+Left")
    wait_for(lambda: focus_starts(app, LAST + ","), 3)
    send(app, "Home")
    send(app, "Return")
    wait_for(lambda: album_page(app, ALBUM) is not None, 3)
    send(app, "alt+Left")
    wait_for(lambda: focus_starts(app, ALBUM + ","), 3)
    send(app, "alt+Right")
    wait_for(lambda: album_page(app, ALBUM) is not None, 3)
    on_page_play(app, "Forward to an album left with focus on Play lands on Play")
    send(app, "Down")
    report("Down from there goes to the first track",
           wait_for(lambda: focus_name(app) == row_name(1), 2), repr(focus_name(app)))
    send(app, "alt+Left")
    wait_for(lambda: focus_starts(app, ALBUM + ","), 3)
    send(app, "End")
    send(app, "Return")
    wait_for(lambda: album_page(app, LAST) is not None, 3)
    focus_region(app, "Sidebar")
    library = find(app, name="Library")
    if not report("on an album page the sidebar's Library is not the current page",
                  library is not None and has(library, Atspi.StateType.FOCUSED), repr(focus_name(app))):
        return
    send(app, "Return")
    report("Library opened from the sidebar shows the grid",
           wait_for(lambda: card(app, LAST) is not None, 3))
    report("focus stays in the sidebar", wait_for(lambda: focus_name(app) == "Library, current page", 2),
           repr(focus_name(app)))
    send(app, "alt+Left")
    report("Back from it goes to the album page, focus still in the sidebar",
           wait_for(lambda: album_page(app, LAST) is not None, 3) and focus_landmark(app) == "Sidebar",
           repr(focus_name(app)))
    send(app, "Return")
    report("Library from the sidebar again", wait_for(lambda: card(app, LAST) is not None, 3))
    focus_region(app, "Main area")
    send(app, "Home")
    wait_for(lambda: focus_starts(app, ALBUM + ","), 2)
    send(app, "Tab")
    report("Tab from a card skips the hidden album page",
           wait_for(lambda: focus_landmark(app) in ("Status", "Player"), 2), repr(focus_name(app)))
    focus_region(app, "Main area")
    report("F6 back to the card", wait_for(lambda: focus_starts(app, ALBUM + ","), 2),
           repr(focus_name(app)))
    send(app, "ctrl+i")
    report("Ctrl+I on a card opens Album info", wait_for(lambda: dialog(app, "Album info"), 3) is not None)
    send(app, "Escape")
    report("Escape returns focus to the card",
           wait_for(lambda: dialog(app, "Album info") is None and focus_starts(app, ALBUM + ","), 2),
           repr(focus_name(app)))


def check_empty_list(app, folder):
    focus_region(app, "Main area")
    for f in folder.rglob("*.flac"):
        f.unlink()
    emptied = wait_for(lambda: card(app, ALBUM) is None and card(app, LAST) is None, 5)
    report("the folder watcher empties the grid", emptied)
    send(app, "F6")
    report("F6 still moves focus after the grid empties",
           wait_for(lambda: focus_landmark(app) is not None, 2), repr(focus_name(app)))


def album_action(app, album, action):
    """Presses the album page's Play or Add to queue for one of the EXTRA or FILLER albums."""
    if card(app, ALBUM) is None and album_page(app, album) is None:
        back_to_library(app)
    if album_page(app, album) is None and not open_album(app, album):
        return False
    found = wait_for(lambda: main_button(app, action), 3)
    if found is None:
        return False
    atspi.do_action(found, *atspi.OPERATE_ACTIONS)
    return True


def np_group(app):
    """The Now playing tab's group, inside the side panel."""
    panel = side_panel(app)
    found = find(panel, prefix=PLAYING) if panel else None
    return found.get_name() if found else None


def np_next(app):
    panel = side_panel(app)
    found = find(panel, roles={"list item"}, prefix="Next up: ") if panel else None
    return found.get_name() if found else None


def panel_tab_selected(app, name):
    panel = side_panel(app)
    return panel is not None and has(find(panel, roles={"page tab"}, name=name), Atspi.StateType.SELECTED)


def open_now_tab(app):
    """The side panel open on its Now playing tab, focus on its first item."""
    if side_panel(app) is None:
        send(app, "F9")
        wait_for(lambda: side_panel(app) is not None, 2)
    focus_region(app, "Side panel")
    send(app, "ctrl+Page_Down")
    return wait_for(lambda: panel_tab_selected(app, "Now playing"), 2)


def check_now_playing_tab(app):
    """The side panel's Now playing tab (docs/design.md sections 7 and 14)."""
    # The album page's Play only resumes an album already playing, and the Tracks tab's sort
    # may have left Zinc Hours playing: another album first, so Zinc Hours starts afresh.
    play_track(app, 1)
    pause_now(app)
    zinc = album_action(app, "Zinc Hours", "Play")
    report("Zinc Hours (2003, with art) plays from its album for the Now playing checks",
           zinc and title_becomes(app, "Zinc Hours track"), repr(playing_title(app)))
    pause_now(app)
    report("Ctrl+Page Down in the panel switches to Now playing", open_now_tab(app),
           repr(focus_name(app)))
    report("the group: 'Now playing: Zinc Hours track by Delta Ash, from Zinc Hours, 2003'",
           wait_for(lambda: np_group(app) == "Now playing: Zinc Hours track by Delta Ash, from Zinc Hours, 2003", 2),
           repr(np_group(app)))
    report("focus lands on 'Go to artist Delta Ash'",
           wait_for(lambda: focus_name(app) == "Go to artist Delta Ash", 2), repr(focus_name(app)))
    report("after a one-track album Next up names a track of the library",
           (np_next(app) or "").startswith("Next up: ") and "Zinc Hours" not in np_next(app),
           repr(np_next(app)))

    # Tab order: tab bar, close, artist link, album link, Next up, Show queue, then out of the panel.
    focus_region(app, "Main area")
    album_action(app, "Quiet Field", "Add to queue")
    album_action(app, "Amber Road", "Add to queue")
    back_to_library(app)
    report("Next up names the first hand-added track",
           wait_for(lambda: np_next(app) == "Next up: Amber Road track, Echo Birch", 3), repr(np_next(app)))
    focus_region(app, "Side panel")
    keys_until(app, "shift+Tab", lambda n: n == "Now playing", 6)
    seen = []
    for _ in range(5):
        send(app, "Tab")
        seen.append(focus_name(app))
    report("Tab order: tab bar, close, artist link, album link, Next up, Show queue",
           seen == ["Close side panel", "Go to artist Delta Ash", "Go to album Zinc Hours", "Next up: Amber Road track, Echo Birch", "Show queue"],
           repr(seen))
    send(app, "Tab")
    report("the next Tab leaves the panel", wait_for(lambda: not focused_in_panel(app), 2), repr(focus_name(app)))

    # Next up jumps; focus stays on it, now naming the track after.
    focus_region(app, "Side panel")
    keys_until(app, "shift+Tab", lambda n: n.startswith("Next up: "), 3)
    send(app, "Return")
    report("Enter on Next up plays it",
           title_becomes(app, "Amber Road track"), repr(playing_title(app)))
    pause_now(app)
    report("focus stays on Next up, now the track after",
           wait_for(lambda: focus_name(app) == "Next up: Quiet Field track, Fern Cole", 2), repr(focus_name(app)))

    # A track change keeps focus on the album link, which now names the new album.
    send(app, "shift+Tab")
    wait_for(lambda: focus_name(app) == "Go to album Amber Road", 2)
    send(app, "ctrl+Right")
    report("on a track change focus stays on the album link, now 'Go to album Quiet Field'",
           title_becomes(app, "Quiet Field track")
           and wait_for(lambda: focus_name(app) == "Go to album Quiet Field", 2), repr(focus_name(app)))
    pause_now(app)
    report("and the group follows: '..., from Quiet Field, 2001'",
           wait_for(lambda: (np_group(app) or "").endswith(", from Quiet Field, 2001"), 2), repr(np_group(app)))

    # Enter on the album link opens its page; Back returns.
    send(app, "Return")
    report("Enter on the album link opens the album page",
           wait_for(lambda: album_page(app, "Quiet Field"), 3) is not None)
    back_to_library(app)

    # Ctrl+Page Up and Down between the panel's tabs, each landing on its last focus item.
    focus_region(app, "Side panel")
    wait_for(lambda: focus_name(app) == "Go to album Quiet Field", 2)
    send(app, "ctrl+Page_Up")
    report("Ctrl+Page Up switches to Queue, focus inside it",
           wait_for(lambda: panel_tab_selected(app, "Queue"), 2)
           and wait_for(lambda: focused_in_panel(app) and focus_name(app) not in ("Queue", "Now playing"), 2),
           repr(focus_name(app)))
    send(app, "ctrl+Page_Down")
    report("Ctrl+Page Down back: focus on the album link it had",
           wait_for(lambda: panel_tab_selected(app, "Now playing"), 2)
           and wait_for(lambda: focus_name(app) == "Go to album Quiet Field", 2), repr(focus_name(app)))
    focus_region(app, "Main area")
    send(app, "ctrl+Page_Down")
    report("in the main area Ctrl+Page Down still switches the Library tabs",
           wait_for(lambda: has(find(landmark(app, "Main area"), roles={"page tab"}, name="Artists"),
                                Atspi.StateType.SELECTED), 2)
           and panel_tab_selected(app, "Now playing"))
    send(app, "ctrl+Page_Up")

    # The bottom bar's Queue button hides the tab holding focus: focus must not be lost.
    focus_region(app, "Side panel")
    wait_for(lambda: focus_name(app) == "Go to album Quiet Field", 2)
    queue_button = button(landmark(app, "Player"), "Queue")
    if queue_button is not None:
        atspi.do_action(queue_button, *atspi.OPERATE_ACTIONS)
    report("the bottom bar's Queue button with focus on the album link: focus to the tab bar",
           wait_for(lambda: panel_tab_selected(app, "Queue"), 2)
           and wait_for(lambda: focus_name(app) == "Queue" and focused_in_panel(app), 2), repr(focus_name(app)))
    send(app, "F6")
    report("and keys still move focus", wait_for(lambda: not focused_in_panel(app), 2), repr(focus_name(app)))

    # Show queue switches to the Queue tab, focus on the Now playing row.
    open_now_tab(app)
    keys_until(app, "Tab", lambda n: n == "Show queue", 4)
    send(app, "Return")
    report("Show queue switches to the Queue tab, focus on the Now playing row",
           wait_for(lambda: panel_tab_selected(app, "Queue"), 2)
           and wait_for(lambda: (focus_name(app) or "").endswith(", now playing"), 2), repr(focus_name(app)))

    # Next up falls back to "Next from": Gapless Sweep's own next track.
    if side_panel(app) is not None:
        clear = find(side_panel(app), roles=BUTTON, name="Clear Next in queue")
        if clear is not None:
            atspi.do_action(clear, *atspi.OPERATE_ACTIONS)
            wait_for(lambda: not has_added(app), 2)
    play_track(app, 1)
    pause_now(app)
    open_now_tab(app)
    report("with nothing hand-added Next up is the next track of the album",
           wait_for(lambda: np_next(app) == f"Next up: Sweep part 2, {ARTIST}", 2), repr(np_next(app)))
    report("an album without a year or art: '..., from Gapless Sweep (flac)'",
           np_group(app) == f"Now playing: Sweep part 1 by {ARTIST}, from {ALBUM}", repr(np_group(app)))

    # Playback stops with focus on the album link: focus moves to Show queue.
    # From a search with one track: only a list that is no album or playlist still ends.
    # A 30 s track, paused, then sought to its end with Shift+Right, which leaves focus alone.
    started = False
    if search_for(app, "copper sky"):
        row = wait_for(lambda: find(app, roles={"list item"}, prefix="Copper Sky track, "), 3)
        started = row is not None and atspi.do_action(row, *atspi.OPERATE_ACTIONS)
    titled = started and title_becomes(app, "Copper Sky track")
    # The title can change a moment before Play turns into Pause.
    running = titled and wait_for(lambda: player_button(app, "Pause"), 3) is not None
    playing = running and pause_now(app)
    back_to_library(app)
    open_now_tab(app)
    report("nothing after a search with one track: 'Nothing next', no Next up item",
           find(side_panel(app), name="Nothing next") is not None and np_next(app) is None,
           repr(np_next(app)))
    on_link = keys_until(app, "shift+Tab", lambda n: n == "Go to album Copper Sky", 4)
    stopped = False
    if playing and on_link:
        for _ in range(7):
            send(app, "shift+Right")
        play = player_button(app, "Play")
        if play is not None:
            atspi.do_action(play, *atspi.OPERATE_ACTIONS)
        stopped = wait_for(lambda: find(side_panel(app), name="Nothing playing") is not None, 8)
    report("playback stopping with focus on the album link: 'Nothing playing', focus on Show queue",
           playing and on_link and stopped
           and wait_for(lambda: focus_name(app) == "Show queue", 2)
           and find(side_panel(app), roles=BUTTON, prefix="Go to album") is None,
           f"started {started}, title {titled}, running {running}, paused {playing}, link {on_link}, "
           f"stopped {stopped}, focus {focus_name(app)!r}")
    if not stopped:
        return
    report("nothing playing: the note tile's text, no album link and nothing next",
           find(side_panel(app), name="Nothing next") is not None and np_group(app) is None,
           repr(np_group(app)))
    send(app, "Return")
    report("Show queue with an empty queue: the Queue tab, focus on its tab bar",
           wait_for(lambda: panel_tab_selected(app, "Queue"), 2)
           and wait_for(lambda: focus_name(app) == "Queue" and focused_in_panel(app), 2), repr(focus_name(app)))
    send(app, "ctrl+Page_Down")
    report("Ctrl+Page Down with nothing playing: focus on Show queue, its only stop",
           wait_for(lambda: focus_name(app) == "Show queue", 2), repr(focus_name(app)))
    send(app, "Tab")
    report("and Tab still moves on", wait_for(lambda: not focused_in_panel(app), 2), repr(focus_name(app)))
    album_action(app, "Amber Road", "Add to queue")
    report("a track added with nothing playing: Next up names it",
           wait_for(lambda: np_next(app) == "Next up: Amber Road track, Echo Birch", 3), repr(np_next(app)))
    play = player_button(app, "Play")
    if report("and Play is enabled", play is not None and wait_for(lambda: enabled(play), 2)):
        atspi.do_action(play, *atspi.OPERATE_ACTIONS)
        report("Play starts the added track", title_becomes(app, "Amber Road track"), repr(playing_title(app)))
        # On to its end, so nothing plays again for the checks that follow.
        pause_now(app)
        for _ in range(7):
            send(app, "shift+Right")
        atspi.do_action(player_button(app, "Play"), *atspi.OPERATE_ACTIONS)
        report("at its end Play is disabled again",
               wait_for(lambda: player_button(app, "Play") is not None
                        and not enabled(player_button(app, "Play")), 8))
    back_to_library(app)
    send(app, "F9")
    wait_for(lambda: side_panel(app) is None, 2)
    focus_region(app, "Main area")


def check_narrow_panel(app, window):
    """Below 1000 px the side panel lies over the page instead of taking room (section 1)."""
    main = lambda: extents(landmark(app, "Main area")) if landmark(app, "Main area") else None
    if side_panel(app) is not None:
        send(app, "F9")
        wait_for(lambda: side_panel(app) is None, 2)
    xtest.resize(window, 900, 600)
    wait_for(lambda: extents(frame(app)).width <= 900, 5)
    focus_region(app, "Main area")
    before = main()
    send(app, "F9")
    opened = wait_for(lambda: side_panel(app) is not None, 2)
    after = main()
    panel = extents(side_panel(app)) if opened else None
    report("narrow: the open panel leaves the main area's width as it was",
           opened and before is not None and after is not None and after.width == before.width,
           f"{before and before.width} then {after and after.width}")
    report("and lies over the main area's right edge",
           panel is not None and after is not None and panel.x < after.x + after.width
           and panel.x + panel.width <= after.x + after.width + 1,
           f"panel x {panel and panel.x} w {panel and panel.width}, main x {after and after.x} w {after and after.width}")
    # A click reaches the panel although it lies outside the room the layout gives it.
    tab = find(side_panel(app), roles={"page tab"}, name="Now playing") if opened else None
    if tab is not None:
        box = extents(tab)
        xtest.move_pointer(box.x + box.width // 2, box.y + box.height // 2)
        time.sleep(0.2)
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("the click on the narrow panel's tab")
        xtest.click_button(1)
    xtest.move_pointer(0, 0)
    report("narrow: a click on the panel's Now playing tab switches to it",
           tab is not None and wait_for(lambda: panel_tab_selected(app, "Now playing"), 2))
    focus_region(app, "Side panel")
    send(app, "Escape")
    report("Escape closes it; focus goes to the main area",
           wait_for(lambda: side_panel(app) is None, 2)
           and wait_for(lambda: focus_landmark(app) == "Main area", 2), repr(focus_name(app)))
    send(app, "F9")
    wait_for(lambda: side_panel(app) is not None, 2)
    before = focus_name(app)
    send(app, "Escape")
    report("Escape with focus on the page leaves the panel open and focus where it was",
           not wait_for(lambda: side_panel(app) is None, 1) and before is not None and focus_name(app) == before
           and focus_landmark(app) == "Main area", f"{before!r} then {focus_name(app)!r}")
    send(app, "F9")
    report("F9 closes it from the page", wait_for(lambda: side_panel(app) is None, 2))
    xtest.resize(window, 1280, 800)
    wait_for(lambda: extents(frame(app)).width >= 1280, 5)
    focus_region(app, "Main area")
    wide = main()
    send(app, "F9")
    wait_for(lambda: side_panel(app) is not None, 2)
    report("wide again: the open panel takes its room from the main area",
           wait_for(lambda: main() is not None and wide is not None and main().width <= wide.width - 300, 3),
           f"{wide and wide.width} then {main() and main().width}")
    focus_region(app, "Side panel")
    send(app, "Escape")
    report("and Escape in it leaves it open there",
           focused_in_panel(app) and not wait_for(lambda: side_panel(app) is None, 1), repr(focus_name(app)))
    send(app, "F9")
    wait_for(lambda: side_panel(app) is None, 2)


def check_narrow(app, window):
    def sidebar_width():
        s = landmark(app, "Sidebar")
        return extents(s).width if s else None

    xtest.resize(window, 900, 600)
    narrow = wait_for(lambda: extents(frame(app)).width <= 900 and sidebar_width() == 64, 5)
    report("at 900 px wide the sidebar shrinks to 64 px", narrow, f"{sidebar_width()} px")
    sidebar = landmark(app, "Sidebar")
    names = [a.get_name() for a in atspi.find_all(sidebar, roles={"list item"})] if sidebar else []
    report("narrow sidebar keeps its names",
           find(app, name="Library, current page") is not None
           and find(app, name=PROBLEMS) is not None, str(names))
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


def run_queue_only(app, proc):
    """--only queue: the side panel's checks alone, for a quick run while working on them."""
    check_frame(app)
    window = xtest.window_of(proc.pid)
    f = frame(app)
    report("Calando's window is active (keys are sent only then)",
           wait_for(lambda: has(f, Atspi.StateType.ACTIVE), 5))
    try:
        open_library(app)
        check_queue_empty(app)
        check_queue(app)
        check_now_playing_tab(app)
        if window is not None:
            check_narrow_panel(app, window)
    except NotActive as e:
        report(f"Calando's window lost focus before {e}; no key sent", False)


def run_checks(app, proc, music, broken):
    check_frame(app)
    window = xtest.window_of(proc.pid)
    report("X window found", window is not None)
    f = frame(app)
    report("Calando's window is active (keys are sent only then)",
           wait_for(lambda: has(f, Atspi.StateType.ACTIVE), 5))
    try:
        check_no_history(app)
        open_library(app)
        check_regions(app)
        check_empty_queue_space(app)
        check_queue_empty(app)
        if check_playing(app):
            check_space(app)
        check_grid(app)
        check_album_page(app)
        check_dialogs(app)
        check_history(app)
        check_tracks(app)
        check_search(app, music)
        check_shortcuts(app)
        check_end_of_queue(app)
        check_seek_keys(app)
        check_search_keys(app)
        check_text_field_first(app)
        check_wheel(app)
        check_panel(app)
        check_queue(app)
        check_now_playing_tab(app)
        if window is not None:
            check_narrow(app, window)
            check_narrow_panel(app, window)
        check_messages(app, proc, music)
        check_strip_hides(app, broken)
        check_menu(app)
        check_empty_list(app, music)
        check_quit(app, proc)
    except NotActive as e:
        report(f"Calando's window lost focus before {e}; no key sent", False)


ADDED = 1_750_000_000


def seed_playlists(database):
    """The same playlists each time, without filling them in the window first."""
    db = sqlite3.connect(database)

    def node(kind, name, parent, place):
        return db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                          "VALUES (?, ?, ?, ?)", (kind, name, parent, place)).lastrowid

    def fill(playlist, tracks):
        for place, track in enumerate(tracks):
            db.execute("INSERT INTO playlist_entries (playlist, place, track_id, added_ms) "
                       "VALUES (?, ?, ?, ?)", (playlist, place, track, ADDED * 1000))

    sweep = [i for i, in db.execute("SELECT id FROM tracks WHERE position IS NOT NULL "
                                    "ORDER BY position")][:4]
    fill(node("playlist", "Road trip", None, 0), sweep)
    work = node("folder", "Work", None, 1)
    fill(node("playlist", "Focus", work, 0), sweep[:2])
    fill(node("playlist", "Many", None, 2), sweep * 50)
    db.commit()
    db.close()
    return len(sweep) == 4


def playlist_page(app, name):
    return find(app, name="Playlist " + name)


def playlist_rows(app):
    """The titles shown on the playlist page, by row number."""
    main = landmark(app, "Main area")
    names = [a.get_name() for a in atspi.find_all(main, roles={"list item"})] if main else []
    rows = [re.match(r"(\d+), ([^,]+), ", n) for n in names]
    return [m[2] for m in sorted((m for m in rows if m), key=lambda m: int(m[1]))]


def focus_becomes(app, step, prefix, timeout=3):
    return report(step, wait_for(lambda: focus_starts(app, prefix), timeout), repr(focus_name(app)))


def on_page_play(app, step):
    """Focus is on the page's own Play, not the bottom bar's or the name field."""
    return report(step, wait_for(lambda: focus_name(app) == "Play"
                                 and focus_landmark(app) == "Main area", 3), repr(focus_name(app)))


def sweeps(*numbers):
    return [f"Sweep part {n}" for n in numbers]


def rows_become(app, step, *numbers):
    want = sweeps(*numbers)
    return report(step, wait_for(lambda: playlist_rows(app) == want, 3), str(playlist_rows(app)[:6]))


def check_tree(app):
    names = lambda: [a.get_name() for a in atspi.find_all(landmark(app, "Sidebar"), roles={"list item"})]
    want = ["Road trip, playlist, 4 tracks", "Work, folder, expanded, 1 playlist",
            "Focus, playlist, 2 tracks", "Many, playlist, 200 tracks"]
    report("the tree says each playlist and folder with its count",
           wait_for(lambda: [n for n in names() if n in want] == want, 5), str(names()))
    focus_region(app, "Sidebar")
    send(app, "Down")
    if focus_name(app) != want[0]:
        send(app, "Down")
    focus_becomes(app, "Down from the sidebar's fixed items goes to the first playlist", want[0])
    send(app, "Down")
    send(app, "Left")
    focus_becomes(app, "Left closes a folder", "Work, folder, collapsed")
    report("what it holds is no longer in the tree", find(app, name=want[2]) is None)
    send(app, "Right")
    focus_becomes(app, "Right opens it again", "Work, folder, expanded")
    send(app, "Down")
    send(app, "Left")
    focus_becomes(app, "Left on a playlist goes to its folder", "Work, folder")
    send(app, "Up")
    send(app, "Return")
    report("Enter opens the playlist's page", wait_for(lambda: playlist_page(app, "Road trip"), 3) is not None)
    focus_becomes(app, "focus stays in the tree, now on the current page",
                  want[0] + ", current page")
    send(app, "F6")
    on_page_play(app, "F6 goes to the page's Play")
    focus_region(app, "Sidebar")
    focus_becomes(app, "F6 round to the sidebar returns to the playlist", want[0])
    focus_region(app, "Main area")


def check_playlist_rows(app):
    rows_become(app, "the page lists its tracks in order", 1, 2, 3, 4)
    send(app, "Down")
    focus_becomes(app, "Down from Play goes to the first row",
                  "1, Sweep part 1, Calando Test, ")
    send(app, "alt+Down")
    rows_become(app, "Alt+Down moves the track down", 2, 1, 3, 4)
    focus_becomes(app, "focus goes with it", "2, Sweep part 1,")
    send(app, "alt+Up")
    rows_become(app, "Alt+Up moves it back", 1, 2, 3, 4)
    focus_becomes(app, "focus goes with it again", "1, Sweep part 1,")
    send(app, "alt+Up")
    time.sleep(0.3)
    rows_become(app, "Alt+Up on the first row changes nothing", 1, 2, 3, 4)

    first, third = (find(app, roles={"list item"}, prefix=f"{n}, Sweep part {n},") for n in (1, 3))
    if first is not None and third is not None:
        a, b = extents(first), extents(third)
        x = a.x + a.width // 2
        if not has(frame(app), Atspi.StateType.ACTIVE):
            raise NotActive("the drag on the playlist")
        xtest.drag(1, (x, a.y + a.height // 2), (x, b.y + b.height - 4))
        xtest.move_pointer(0, 0)
    rows_become(app, "dragging the first row below the third moves it there", 2, 3, 1, 4)
    focus_becomes(app, "focus follows the dragged row", "3, Sweep part 1,")

    send(app, "Delete")
    rows_become(app, "Delete removes the track", 2, 3, 4)
    focus_becomes(app, "focus is on the row that took its place", "3, Sweep part 4,")
    message = "Removed Sweep part 1 from Road trip"
    report("the strip says what was removed", wait_for(lambda: find(app, name=message), 2) is not None)
    focus_region(app, "Status")
    focus_becomes(app, "F6 to the strip lands on Undo", "Undo")
    send(app, "Return")
    rows_become(app, "Undo puts it back in its place", 2, 3, 1, 4)
    focus_becomes(app, "focus is on the track that came back", "3, Sweep part 1,")
    report("the message is gone", find(app, name=message) is None)

    send(app, "End")
    send(app, "Delete")
    focus_becomes(app, "removing the last row moves focus to the new last row", "3, Sweep part 1,")
    removed = time.time()
    gone = wait_for(lambda: button(app, "Undo") is None, 13)
    stayed = time.time() - removed
    report("Undo stays about 10 s", gone and 9 <= stayed <= 11.5, f"{stayed:.1f} s")
    focus_becomes(app, "focus stays on the row when it goes", "3, Sweep part 1,")

    # A shorter list once left focus on a row that no longer existed, and every key dead.
    send(app, "Home")
    send(app, "Delete")
    rows_become(app, "Delete on the first row", 3, 1)
    send(app, "Down")
    focus_becomes(app, "keys still move focus after it", "2, Sweep part 1,")
    focus_region(app, "Status")
    send(app, "Return")
    rows_become(app, "Undo brings the first row back", 2, 3, 1)
    focus_becomes(app, "with focus", "1, Sweep part 2,")

    send(app, "Home")
    send(app, "Menu")
    focus_becomes(app, "the menu key on a row opens its menu", "Add to queue")
    send(app, "Down")
    focus_becomes(app, "with Add to playlist", "Add to playlist")
    send(app, "Down")
    focus_becomes(app, "Go to artist", "Go to artist")
    send(app, "Down")
    focus_becomes(app, "and Remove from playlist", "Remove from playlist")
    send(app, "Escape")
    focus_becomes(app, "Escape closes it, focus back on the row", "1, Sweep part 2,")
    send(app, "Down")
    send(app, "Return")
    report("Enter on a row plays it", title_becomes(app, "Sweep part 3"))
    focus_becomes(app, "the playing row says so", "2, Sweep part 3, Calando Test, ")
    report("its name ends with playing",
           wait_for(lambda: (focus_name(app) or "").endswith(", playing"), 2), repr(focus_name(app)))
    pause_now(app)
    send(app, "Home")
    send(app, "Menu")
    send(app, "Return")
    report("Add to queue in the row's menu says so",
           wait_for(lambda: find(app, prefix="Added "), 2) is not None)
    focus_becomes(app, "focus returns to the row", "1, Sweep part 2,")


def check_added_column(app):
    # Up from the first row goes to the buttons; the column headers come after the menu button.
    send(app, "Up")
    for _ in range(4):
        if focus_starts(app, "Column headers"):
            break
        send(app, "Tab")
    focus_becomes(app, "Tab reaches the column headers", "Column headers, menu")
    send(app, "Return")
    focus_becomes(app, "Enter opens their menu", "Show Date added")
    send(app, "Return")
    day = time.strftime("%Y-%m-%d", time.localtime(ADDED))
    first = lambda: find(app, roles={"list item"}, prefix="1, Sweep part 2,")
    report("Date added shows the day",
           wait_for(lambda: first() is not None and f", added {day}" in first().get_name(), 3),
           repr(first() and first().get_name()))
    focus_becomes(app, "focus is back on the column headers", "Column headers, menu")


def check_rename(app):
    send(app, "F2")
    focus_becomes(app, "F2 makes the name a text field", "Playlist name")
    type_text(app, "draft")
    send(app, "Escape")
    report("Escape keeps the old name", wait_for(lambda: playlist_page(app, "Road trip"), 2) is not None)
    on_page_play(app, "and focus goes to Play")
    send(app, "F2")
    type_text(app, "night drive")
    send(app, "Return")
    report("Enter renames the playlist", wait_for(lambda: playlist_page(app, "night drive"), 3) is not None)
    report("in the tree too", find(app, prefix="night drive, playlist, 3 tracks") is not None)
    page = landmark(app, "Main area")
    before = seek_seconds(app)
    main = wait_for(lambda: find(page, roles=BUTTON, name="Play"), 2)
    if main is not None:
        atspi.do_action(main, *atspi.OPERATE_ACTIONS)
    report("Play on the renamed playlist resumes the paused track, not another one",
           wait_for(lambda: player_button(app, "Pause"), 3) is not None
           and playing_title(app) == "Sweep part 3", f"{playing_title(app)!r}, was at {before} s")
    report("and it is a Pause button now",
           wait_for(lambda: find(page, roles=BUTTON, name="Pause"), 2) is not None)
    pause_now(app)
    on_page_play(app, "focus goes to Play")
    send(app, "F2")
    send(app, "ctrl+a")
    send(app, "Delete")
    send(app, "Return")
    report("an empty name is refused with a message",
           wait_for(lambda: find(app, name="A playlist or folder needs a name"), 2) is not None
           and playlist_page(app, "night drive") is not None)


def check_new_and_delete(app):
    send(app, "ctrl+n")
    focus_becomes(app, "Ctrl+N makes a playlist and edits its name", "Playlist name")
    type_text(app, "fresh")
    send(app, "Return")
    report("Enter names it", wait_for(lambda: playlist_page(app, "fresh"), 3) is not None)
    focus_becomes(app, "an empty playlist has no Play: focus is on its menu", "Playlist menu")
    send(app, "alt+Left")
    report("Back goes to the playlist before", wait_for(lambda: playlist_page(app, "night drive"), 3) is not None)
    send(app, "alt+Right")
    report("Forward to the new one", wait_for(lambda: playlist_page(app, "fresh"), 3) is not None)
    send(app, "Return")
    focus_becomes(app, "Enter on its menu button opens the menu", "Add to queue")
    send(app, "Up")
    focus_becomes(app, "Delete playlist is the last item", "Delete playlist")
    send(app, "Return")
    question = "Delete playlist fresh?"
    report("it asks first", wait_for(lambda: dialog(app, question), 3) is not None)
    report("and says the music files stay",
           find(app, name="0 tracks. Your music files are not touched.") is not None)
    focus_becomes(app, "focus starts on Cancel", "Cancel")
    send(app, "alt+Left")
    report("Alt+Left does nothing behind the question", playlist_page(app, "fresh") is not None)
    send(app, "Escape")
    report("Escape keeps the playlist",
           wait_for(lambda: dialog(app, question) is None, 2) and playlist_page(app, "fresh") is not None)
    focus_becomes(app, "focus is back on the menu button", "Playlist menu")
    focus_region(app, "Sidebar")
    for _ in range(8):
        if focus_starts(app, "fresh, playlist"):
            break
        send(app, "Down")
    send(app, "Delete")
    wait_for(lambda: dialog(app, question), 3)
    send(app, "Tab")
    focus_becomes(app, "Tab goes to Delete playlist", "Delete playlist")
    send(app, "Return")
    report("it is deleted, and its page gives way to the Library",
           wait_for(lambda: find(app, prefix="fresh, playlist") is None and card(app, ALBUM), 3) is not None)
    focus_becomes(app, "focus goes to the playlist above", "Many, playlist")

    send(app, "Menu")
    focus_becomes(app, "the menu key on a playlist opens its menu", "Play")
    send(app, "Escape")
    send(app, "F2")
    focus_becomes(app, "F2 in the tree opens the page with its name to edit", "Playlist name")
    report("on that playlist", wait_for(lambda: playlist_page(app, "Many"), 2) is not None
           or field_text(find(app, name="Playlist name")) == "Many")
    send(app, "Escape")
    focus_region(app, "Sidebar")
    for _ in range(8):
        if focus_starts(app, "Work, folder"):
            break
        send(app, "Up")
    send(app, "Left")
    send(app, "Right")
    focus_becomes(app, "Right opens a folder", "Work, folder, expanded")
    send(app, "Right")
    focus_becomes(app, "Right again goes into it", "Focus, playlist")
    send(app, "Left")
    send(app, "ctrl+n")
    focus_becomes(app, "Ctrl+N on a folder makes a playlist", "Playlist name")
    send(app, "Escape")
    report("inside that folder",
           wait_for(lambda: find(app, prefix="Work, folder, expanded, 2 playlists"), 2) is not None)
    focus_region(app, "Sidebar")
    for _ in range(8):
        if focus_starts(app, "New playlist, playlist"):
            break
        send(app, "Down")
    send(app, "Delete")
    wait_for(lambda: dialog(app, "Delete playlist New playlist?"), 3)
    send(app, "Tab")
    send(app, "Return")
    report("deleted again",
           wait_for(lambda: find(app, prefix="Work, folder, expanded, 1 playlist"), 3) is not None)


def check_long_playlist(app):
    for _ in range(8):
        if focus_starts(app, "Many, playlist"):
            break
        send(app, "Down")
    send(app, "Return")
    wait_for(lambda: playlist_page(app, "Many"), 3)
    focus_region(app, "Main area")
    send(app, "Down")
    send(app, "End")
    focus_becomes(app, "End goes to the last of 200 rows", "200, Sweep part 4,")
    send(app, "Page_Up")
    send(app, "Up")
    report("Page Up and Up move on from there",
           wait_for(lambda: 180 < int((re.match(r"(\d+),", focus_name(app) or "") or [0, 0])[1]) < 199, 2), repr(focus_name(app)))
    before = focus_name(app)
    send(app, "alt+Left")
    wait_for(lambda: playlist_page(app, "Many") is None, 3)
    send(app, "alt+Right")
    focus_becomes(app, "Back and Forward return to the same row", before)


def check_missing(app, music):
    (music / "01 Sweep part 1.flac").rename(music.parent / "away.flac")
    send(app, "Home")
    focus_becomes(app, "a deleted file's row stays, and says so", "1, Sweep part 1, file missing", 8)
    send(app, "Return")
    report("Enter on it shows its last known path",
           wait_for(lambda: (field(app, "File: ") or "").endswith("/01 Sweep part 1.flac"), 3),
           repr(field(app, "File: ")))
    send(app, "Escape")
    focus_becomes(app, "closing returns to the row", "1, Sweep part 1, file missing")
    send(app, "Up")
    send(app, "Home")
    for _ in range(4):
        if focus_starts(app, "Play") and focus_name(app) == "Play":
            break
        send(app, "shift+Tab")
    on_page_play(app, "Shift+Tab goes up to Play")
    send(app, "Return")
    report("Play skips the missing track",
           title_becomes(app, "Sweep part 2") and player_button(app, "Pause") is not None,
           repr(playing_title(app)))
    pause_now(app)
    (music.parent / "away.flac").rename(music / "01 Sweep part 1.flac")
    report("the row is whole again when the file is back",
           wait_for(lambda: find(app, prefix="1, Sweep part 1, Calando Test"), 8) is not None)


def check_narrow_tree(app, window):
    xtest.resize(window, 900, 600)
    wait_for(lambda: extents(frame(app)).width <= 900, 5)
    focus_region(app, "Sidebar")
    focus_becomes(app, "narrow: the sidebar's playlists are one button", "Playlists")
    send(app, "Return")
    focus_becomes(app, "it opens the tree over the page", "Many, playlist, 200 tracks")
    send(app, "Escape")
    report("Escape closes it, focus back on the button",
           wait_for(lambda: focus_name(app) == "Playlists", 2)
           and find(app, prefix="Work, folder") is None, repr(focus_name(app)))
    send(app, "Return")
    send(app, "Home")
    send(app, "Down")
    send(app, "Left")
    focus_becomes(app, "Left in it closes a folder, focus stays there", "Work, folder, collapsed")
    send(app, "Right")
    send(app, "Escape")
    send(app, "Return")
    send(app, "Home")
    send(app, "Return")
    report("choosing a playlist opens it and closes the tree",
           wait_for(lambda: playlist_page(app, "night drive"), 3) is not None
           and wait_for(lambda: focus_name(app) == "Playlists", 2)
           and find(app, prefix="Work, folder") is None, repr(focus_name(app)))
    xtest.resize(window, 1280, 800)
    wait_for(lambda: extents(frame(app)).width >= 1280, 5)
    report("wide again: focus is in the sidebar's tree",
           wait_for(lambda: focus_starts(app, "night drive, playlist"), 3), repr(focus_name(app)))


def tree_names(app):
    side = landmark(app, "Sidebar")
    names = [a.get_name() for a in atspi.find_all(side, roles={"list item"})] if side else []
    return [re.sub(r", current page$", "", n) for n in names]


def to_tree(app, prefix):
    focus_region(app, "Sidebar")
    send(app, "Home")
    keys_until(app, "Down", lambda n: n.startswith(prefix), 12)


def drag_to(app, source, target, down=0.5):
    """Drags the middle of one list row to a point `down` the height of another."""
    a, b = (wait_for(lambda: find(app, roles={"list item"}, prefix=p), 3) for p in (source, target))
    if not report(f"both ends of the drag are there: {source!r}, {target!r}", bool(a and b)):
        return
    a, b = extents(a), extents(b)
    if not has(frame(app), Atspi.StateType.ACTIVE):
        raise NotActive("a drag to the sidebar")
    xtest.drag(1, (a.x + a.width // 3, a.y + a.height // 2),
               (b.x + b.width // 2, b.y + int(b.height * down)))
    xtest.move_pointer(0, 0)


def tree_has(app, step, name):
    return report(step, wait_for(lambda: name in tree_names(app), 3), str(tree_names(app)))


def check_adding(app):
    """On the playlist "night drive": Sweep parts 2, 3 and 1."""
    to_tree(app, "night drive, playlist")
    send(app, "Return")
    wait_for(lambda: playlist_page(app, "night drive"), 3)
    focus_region(app, "Main area")
    keys_until(app, "Down", lambda n: n.startswith("1, Sweep part 2,"), 3)
    send(app, "Menu")
    keys_until(app, "Down", lambda n: n == "Add to playlist", 4)
    send(app, "Return")
    focus_becomes(app, "Add to playlist opens the list on New playlist...", "New playlist...")
    seen = []
    for _ in range(4):
        send(app, "Down")
        seen.append((focus_name(app) or "").split(",")[0])
    report("Down goes over the playlists, past the folder's name, and round",
           seen == ["night drive", "Focus", "Many", "New playlist..."], str(seen))
    send(app, "Escape")
    focus_becomes(app, "Escape closes the list, focus back on the row", "1, Sweep part 2,")

    def add_to(name):
        send(app, "Menu")
        keys_until(app, "Down", lambda n: n == "Add to playlist", 4)
        send(app, "Return")
        keys_until(app, "Down", lambda n: n.startswith(name), 5)
        send(app, "Return")

    question = "Already in Focus"
    add_to("Focus")
    report("a track the playlist holds is asked about",
           wait_for(lambda: dialog(app, question), 3) is not None)
    focus_becomes(app, "focus starts on Skip", "Skip")
    send(app, "Return")
    focus_becomes(app, "Skip closes it, focus back on the row", "1, Sweep part 2,")
    tree_has(app, "and adds nothing", "Focus, playlist, 2 tracks")
    add_to("Focus")
    wait_for(lambda: dialog(app, question), 3)
    send(app, "Tab")
    focus_becomes(app, "Tab goes to Add anyway", "Add anyway")
    send(app, "Return")
    tree_has(app, "Add anyway adds it", "Focus, playlist, 3 tracks")
    report("the strip says so", wait_for(lambda: find(app, name="Added to Focus"), 2) is not None)

    drag_to(app, "2, Sweep part 3,", "Focus, playlist")
    tree_has(app, "a track dragged onto a playlist is added", "Focus, playlist, 4 tracks")
    rows_become(app, "and stays where it was", 2, 3, 1)

    focus_region(app, "Main area")
    row = focus_name(app)
    go_to_artist(app, "Track menu")
    artist_from(app, "Go to artist in a playlist row's menu", ARTIST, row)

    focus_region(app, "Main area")
    send(app, "Home")
    if focus_name(app) == "Play":
        send(app, "Down")
    add_to("New playlist...")
    focus_becomes(app, "New playlist... opens its page with the name to edit", "Playlist name")
    type_text(app, "picked")
    send(app, "Return")
    tree_has(app, "it holds the track", "picked, playlist, 1 track")

    send(app, "alt+Left")
    focus_region(app, "Sidebar")
    keys_until(app, "Up", lambda n: n.startswith("Library"), 12)
    send(app, "Return")
    wait_for(lambda: card(app, ALBUM), 3)
    focus_region(app, "Main area")
    keys_until(app, "Tab", lambda n: n.startswith(ALBUM + ","), 5)
    add_to("picked")
    heading = "1 of 4 tracks is already in picked"
    report("an album says how many it holds", wait_for(lambda: dialog(app, heading), 3) is not None)
    focus_becomes(app, "focus starts on Skip duplicates", "Skip duplicates")
    send(app, "Escape")
    focus_becomes(app, "Escape goes back to the card", ALBUM)
    tree_has(app, "and adds nothing at all", "picked, playlist, 1 track")
    add_to("picked")
    wait_for(lambda: dialog(app, heading), 3)
    send(app, "Return")
    tree_has(app, "Skip duplicates adds the rest", "picked, playlist, 4 tracks")


def check_folders(app):
    order = lambda: [n.split(",")[0] for n in tree_names(app)
                     if ", playlist, " in n or ", folder, " in n]
    drag_to(app, "picked, playlist", "Work, folder")
    tree_has(app, "a playlist dragged onto a folder goes into it", "Work, folder, expanded, 2 playlists")
    report("as the last in it", order() == ["night drive", "Work", "Focus", "picked", "Many"], str(order()))
    drag_to(app, "Many, playlist", "night drive, playlist", 0.1)
    report("dragged to the top edge of the first, a playlist becomes the first",
           wait_for(lambda: order() == ["Many", "night drive", "Work", "Focus", "picked"], 3), str(order()))

    to_tree(app, "Work, folder")
    send(app, "Return")
    report("Enter on a folder opens its page", wait_for(lambda: find(app, name="Folder Work"), 3) is not None)
    focus_region(app, "Main area")
    focus_becomes(app, "F6 goes to its first card", "Focus, ")
    send(app, "F2")
    focus_becomes(app, "F2 on a card opens its page with the name to edit", "Playlist name")
    report("the card's name", field_text(find(app, name="Playlist name")) == "Focus")
    send(app, "Escape")
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the card", "Focus, ")
    send(app, "ctrl+n")
    focus_becomes(app, "Ctrl+N on a folder's page makes a playlist", "Playlist name")
    type_text(app, "inside")
    send(app, "Return")
    tree_has(app, "in that folder", "Work, folder, expanded, 3 playlists")
    to_tree(app, "inside, playlist")
    send(app, "Delete")
    wait_for(lambda: dialog(app, "Delete playlist inside?"), 3)
    send(app, "Tab")
    send(app, "Return")
    tree_has(app, "deleted again", "Work, folder, expanded, 2 playlists")
    to_tree(app, "Work, folder")
    send(app, "Return")
    wait_for(lambda: find(app, name="Folder Work"), 3)
    focus_region(app, "Main area")
    send(app, "Menu")
    keys_until(app, "Down", lambda n: n == "Move to folder", 5)
    send(app, "Return")
    focus_becomes(app, "Move to folder lists the top level first", "Top level")
    send(app, "Down")
    focus_becomes(app, "and marks the folder it is in", "Work, current")
    send(app, "Up")
    send(app, "Return")
    tree_has(app, "Top level moves it out", "Work, folder, expanded, 1 playlist")
    focus_becomes(app, "focus is on the card that took its place", "picked, ")
    send(app, "Return")
    report("Enter on a card opens the playlist", wait_for(lambda: playlist_page(app, "picked"), 3) is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the card", "picked, ")

    send(app, "slash")
    type_text(app, "picked")
    report("search finds a playlist by name",
           wait_for(lambda: find(app, prefix="Top result: picked, playlist"), 3) is not None)
    send(app, "Return")
    send(app, "Return")
    report("Enter on the top result opens it", wait_for(lambda: playlist_page(app, "picked"), 3) is not None)

    send(app, "alt+Left")
    wait_for(lambda: focus_starts(app, "Top result: picked"), 3)
    atspi.do_action(find(app, roles={"page tab"}, prefix="Playlists, 1 result"), *atspi.OPERATE_ACTIONS)
    report("the Playlists tab shows it as a card",
           wait_for(lambda: find(landmark(app, "Main area"), prefix="picked, Playlist, 4 tracks"), 3) is not None)

    atspi.do_action(button(app, "New playlist or folder"), *atspi.OPERATE_ACTIONS)
    focus_becomes(app, "the sidebar's [+] offers a playlist", "New playlist")
    send(app, "Down")
    focus_becomes(app, "and a folder", "New folder")
    send(app, "Escape")
    to_tree(app, "Many, playlist")
    send(app, "ctrl+shift+n")
    focus_becomes(app, "Ctrl+Shift+N makes a folder and edits its name", "Folder name")
    type_text(app, "gym")
    send(app, "Return")
    tree_has(app, "Enter names it", "gym, folder, expanded, 0 playlists")
    to_tree(app, "Work, folder")
    send(app, "Return")
    wait_for(lambda: find(app, name="Folder Work"), 3)
    page_play = wait_for(lambda: find(landmark(app, "Main area"), roles=BUTTON, name="Play"), 2)
    atspi.do_action(page_play, *atspi.OPERATE_ACTIONS)
    report("Play on a folder plays its playlist from the start", title_becomes(app, "Sweep part 2"),
           repr(playing_title(app)))
    pause_now(app)
    to_tree(app, "Work, folder")
    send(app, "Delete")
    report("deleting a folder asks nothing and keeps its playlists",
           wait_for(lambda: "Work" not in order(), 3) and "picked" in order(), str(order()))


def file_window(title):
    """The desktop's own file window; it belongs to another program, the desktop portal."""
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        program = desktop.get_child_at_index(i)
        for n in range(program.get_child_count() if program else 0):
            window = program.get_child_at_index(n)
            if window and (window.get_name() or "") == title and atspi.showing(window):
                return window
    return None


def file_window_opens(step, title):
    active = lambda: has(file_window(title), Atspi.StateType.ACTIVE) if file_window(title) else False
    return report(step, wait_for(active, 10))


def file_window_key(title, key):
    """Sends a key to the file window only while it is the active window."""
    window = file_window(title)
    if window is None or not has(window, Atspi.StateType.ACTIVE):
        raise NotActive(f"{key} in the file window")
    xtest.key(key)
    time.sleep(0.05)


def choose_file(title, path):
    """Types a full path into the file window, which its name field or "/" takes, and Enter."""
    names = {"/": "slash", ".": "period", "-": "minus", "_": "underscore"}
    for ch in str(path):
        file_window_key(title, names.get(ch, ch))
    time.sleep(0.5)
    file_window_key(title, "Return")


def check_m3u(app, music):
    """Export and import through the desktop's file window (docs/design.md section 8)."""
    says = lambda text: wait_for(lambda: find(app, name=text), 5) is not None
    active = lambda: wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
    file = music / "trip.m3u8"
    to_tree(app, "picked, playlist")
    send(app, "Menu")
    keys_until(app, "Down", lambda n: n == "Export as .m3u", 6)
    focus_becomes(app, "the playlist's menu has Export as .m3u", "Export as .m3u")
    send(app, "Return")
    if not file_window_opens("it opens the desktop's file window", "Export picked"):
        return
    names = [atspi.label_text(a) for a in atspi.find_all(file_window("Export picked"), roles={"text"})]
    report("which offers the playlist's name", "picked.m3u8" in names, str(names))
    file_window_key("Export picked", "Escape")
    report("Escape closes it", wait_for(lambda: file_window("Export picked") is None, 5))
    report("and Calando is the active window again", active())
    to_tree(app, "picked, playlist")
    send(app, "Return")
    wait_for(lambda: playlist_page(app, "picked"), 3)
    atspi.do_action(find(landmark(app, "Main area"), roles=BUTTON, name="Playlist menu"), *atspi.OPERATE_ACTIONS)
    keys_until(app, "Down", lambda n: n == "Export as .m3u", 6)
    send(app, "Return")
    if not file_window_opens("the page's own menu opens it too", "Export picked"):
        return
    # The window selects the name without its ".m3u8": all of it goes.
    file_window_key("Export picked", "ctrl+a")
    choose_file("Export picked", file)
    report("the status strip says 'Exported picked, 4 tracks'", says("Exported picked, 4 tracks"))
    lines = file.read_text().splitlines() if file.exists() else []
    paths = [line for line in lines if not line.startswith("#")]
    report("the file lists its 4 tracks by paths inside the music folder",
           len(paths) == 4 and all((music / line).is_file() for line in paths),
           f"{lines[:4]}, files {[f.name for f in music.glob('*.m3u*')]}")

    file.write_text("\n".join(["/elsewhere/gone.mp3", *paths, "http://radio.example/stream"]))
    active()
    to_tree(app, "gym, folder")
    atspi.do_action(button(app, "New playlist or folder"), *atspi.OPERATE_ACTIONS)
    focus_becomes(app, "[+] opens for the import", "New playlist")
    send(app, "Up")
    focus_becomes(app, "Import .m3u... is its last item", "Import .m3u...")
    send(app, "Return")
    if not file_window_opens("it opens the file window", "Import .m3u"):
        return
    choose_file("Import .m3u", file)
    text = "Imported trip: 4 of 5 tracks found, 1 missing, 1 web address skipped"
    report(f"the status strip says '{text}'", says(text),
           repr([a.get_name() for a in atspi.find_all(app, prefix="Imported ")]))
    report("and the new playlist's page is open", wait_for(lambda: playlist_page(app, "trip"), 3) is not None)
    tree_has(app, "it is in the folder that had focus", "gym, folder, expanded, 1 playlist")
    report("the entry without a file stays as the first row",
           wait_for(lambda: find(app, prefix="1, gone, file missing"), 3) is not None, str(playlist_rows(app)))
    focus_region(app, "Status")
    focus_becomes(app, "the message has a button for the missing file", "Show missing files")
    send(app, "Return")
    focus_becomes(app, "it opens the Problems page on that file", "gone, file missing, In playlist trip")
    report("Calando is the active window after the import", active())


def check_add_songs(app, pid, music):
    """The "Add songs" window of a playlist, on a new one named "party"."""
    send(app, "ctrl+n")
    wait_for(lambda: focus_starts(app, "Playlist name"), 3)
    type_text(app, "party")
    send(app, "Return")
    wait_for(lambda: playlist_page(app, "party"), 3)
    report("an empty playlist's page points to Add songs",
           find(app, prefix="This playlist is empty. Choose \"Add songs\"") is not None)
    keys_until(app, "shift+Tab", lambda n: n == "Add songs", 3)
    focus_becomes(app, "Add songs is next to the playlist's menu", "Add songs")
    window = "Add songs to party"
    found = lambda: [a.get_name() for a in atspi.find_all(dialog(app, window), roles={"list item"})]
    marks = lambda n: next((name.rsplit(", ", 1)[-1] for name in found()
                            if name.startswith(f"Sweep part {n}, ")), None)
    holds = lambda *numbers: wait_for(lambda: playlist_rows(app) == sweeps(*numbers), 3)
    send(app, "Return")
    report("it opens a window named for the playlist", wait_for(lambda: dialog(app, window), 3) is not None)
    focus_becomes(app, "focus is in its search field", "Search for songs to add")
    report("it says what to type",
           find(app, name="Type a title, an artist or an album.") is not None)
    send(app, "alt+Left")
    send(app, "ctrl+n")
    report("the window's shortcuts wait", dialog(app, window) is not None and playlist_page(app, "party") is not None)
    type_text(app, "zzz")
    report("nothing found says so", wait_for(lambda: find(app, name="Nothing found for 'zzz'"), 3) is not None)
    send(app, "Tab")
    focus_becomes(app, "Tab goes on to Done when nothing is found", "Done")
    send(app, "Tab")
    focus_becomes(app, "and back to the field", "Search for songs to add")
    for _ in range(3):
        send(app, "BackSpace")
    type_text(app, "sweep part")
    report("songs show while typing", wait_for(lambda: len(found()) >= 3, 3), str(found()))
    heard = Announcements(pid)
    try:
        send(app, "Return")
        focus_becomes(app, "Enter in the field goes to the first song and adds nothing", "Sweep part 1, Calando Test, Gapless Sweep (flac),")
        send(app, "Return")
        report("Enter on a song adds it", bool(holds(1)), str(playlist_rows(app)))
        report("it is marked Added", wait_for(lambda: marks(1) == "Added", 3), str(marks(1)))
        report("a screen reader hears it", heard.wait_for_text("Added Sweep part 1 to party", 3), str(heard.texts[-3:]))
        report("the window stays open, focus on the song",
               dialog(app, window) is not None and focus_starts(app, "Sweep part 1, "), repr(focus_name(app)))
        keys_until(app, "Down", lambda n: n.startswith("Sweep part 3, "), 4)
        send(app, "Return")
        report("another one goes to the end", bool(holds(1, 3)), str(playlist_rows(app)))
        report("and is heard too", heard.wait_for_text("Added Sweep part 3 to party", 3), str(heard.texts[-3:]))
    finally:
        heard.close()
    time.sleep(0.7)
    question = "Already in party"
    send(app, "Return")
    report("a song it holds is asked about", wait_for(lambda: dialog(app, question), 3) is not None)
    focus_becomes(app, "focus starts on Skip", "Skip")
    send(app, "Return")
    focus_becomes(app, "Skip goes back to the song", "Sweep part 3, ")
    report("and adds nothing", playlist_rows(app) == sweeps(1, 3) and dialog(app, window) is not None,
           str(playlist_rows(app)))
    time.sleep(0.7)
    send(app, "Return")
    wait_for(lambda: dialog(app, question), 3)
    send(app, "Escape")
    focus_becomes(app, "Escape closes only the question", "Sweep part 3, ")
    report("the window is still open", dialog(app, window) is not None)
    send(app, "Home")
    focus_becomes(app, "Home goes to the first song", "Sweep part 1, ")
    send(app, "Up")
    focus_becomes(app, "Up from it goes to the field", "Search for songs to add")
    send(app, "shift+Tab")
    focus_becomes(app, "Shift+Tab goes round to Done", "Done")
    send(app, "shift+Tab")
    focus_becomes(app, "then to the songs", "Sweep part 1, ")

    row = find(app, roles={"list item"}, prefix="Sweep part 2, ")
    if report("part 2 is there for the double click", row is not None):
        e = extents(row)
        xtest.move_pointer(e.x + e.width // 3, e.y + e.height // 2)
        xtest.click_button(1)
        xtest.click_button(1)
        report("a double click adds a song once", bool(holds(1, 3, 2)), str(playlist_rows(app)))
        time.sleep(0.7)
        report("and asks nothing", dialog(app, question) is None and playlist_rows(app) == sweeps(1, 3, 2),
               str(playlist_rows(app)))
        xtest.move_pointer(0, 0)
    send(app, "Escape")
    report("Escape closes the window", wait_for(lambda: dialog(app, window) is None, 3))
    focus_becomes(app, "focus is back on Add songs", "Add songs")
    tree_has(app, "the sidebar counts them", "party, playlist, 3 tracks")
    send(app, "Return")
    wait_for(lambda: dialog(app, window), 3)
    type_text(app, "sweep part 1")
    report("opened again, the songs it holds say In playlist",
           wait_for(lambda: marks(1) == "In playlist", 3), str(found()))
    send(app, "Down")
    focus_becomes(app, "Down goes from the field to the song", "Sweep part 1, ")
    write_flac(FOLDER / "01 Sweep part 1.flac", music / "New" / "late.flac", "A late sweep part 1", "Aaron", "Aaron's")
    report("a file that comes meanwhile shows too",
           wait_for(lambda: any(n.startswith("A late sweep part 1, ") for n in found()), 10), str(found()))
    time.sleep(0.5)
    focus_becomes(app, "focus stays on the same song", "Sweep part 1, ")
    send(app, "Tab")
    focus_becomes(app, "Tab from a song goes to Done", "Done")
    send(app, "Return")
    report("Done closes it", wait_for(lambda: dialog(app, window) is None, 3))
    focus_becomes(app, "focus is back on Add songs again", "Add songs")
    send(app, "Down")
    focus_becomes(app, "Down goes to the tracks", "1, Sweep part 1,")


def run_playlists(home, env):
    """A second Calando, with playlists in its database."""
    home = Path(home) / "playlists"
    music = home / "music"
    (home / "calando").mkdir(parents=True)
    shutil.copytree(FOLDER, music)
    (home / "calando" / "config.toml").write_text(f'music_folders = ["{music}"]\n')
    env = dict(env, XDG_CONFIG_HOME=str(home), XDG_DATA_HOME=str(home))
    for seeded in (False, True):
        proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on)
        try:
            app = wait_for(lambda: own_app(proc.pid), 10)
            if app is None or not open_library(app) or not wait_for(lambda: card(app, ALBUM), 10):
                report("Calando started for the playlist checks", False)
                return
            wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
            if seeded:
                window = xtest.window_of(proc.pid)
                report("X window found for the playlist checks", window is not None)
                check_tree(app)
                check_playlist_rows(app)
                check_added_column(app)
                check_rename(app)
                check_new_and_delete(app)
                check_long_playlist(app)
                check_missing(app, music)
                if window is not None:
                    check_narrow_tree(app, window)
                check_adding(app)
                check_folders(app)
                check_m3u(app, music)
                check_add_songs(app, proc.pid, music)
            check_quit(app, proc)
        except NotActive as e:
            report(f"Calando's window lost focus before {e}; no key sent", False)
            return
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            elif proc.returncode != 0:
                report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                keep_cores(home)
        if not seeded and not report("playlists written for the checks",
                                     seed_playlists(home / "calando" / "library.db")):
            return


def write_flac(source, path, title, artist=None, album=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy(source, path)
    f = FLAC(path)
    f.delete()
    f["title"] = title
    for key, value in (("artist", artist), ("album", album)):
        if value:
            f[key] = value
    f.save()


def make_problems(home, music):
    """Two failed (a broken file and a locked folder), three files without an album, an album
    without art and a duplicate. "Gone" is deleted once it is in the playlist."""
    second = Path(home) / "second.flac"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                    "anullsrc=r=44100:cl=stereo", "-t", "1", str(second)], check=True)
    shutil.copytree(FOLDER, music)
    (music / "Broken").mkdir()
    (music / "Broken" / "mid.flac").write_bytes(b"not audio " * 400)
    (music / "Locked").mkdir()
    (music / "Locked").chmod(0)
    for name in ("a one", "b two", "c three"):
        write_flac(second, music / "Loose" / f"{name}.flac", name, "Someone")
    (music / "Copy of").mkdir()
    shutil.copy(FOLDER / "04 Sweep part 4.flac", music / "Copy of" / "four.flac")
    write_flac(second, music / "Loose" / "gone.flac", "Gone", "Someone", "Gone album")


def seed_problems(database):
    db = sqlite3.connect(database)
    ids = dict(db.execute("SELECT title, id FROM tracks WHERE position IS NOT NULL"))
    road = db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                      "VALUES ('playlist', 'Road', NULL, 0)").lastrowid
    for place, title in enumerate(["Sweep part 1", "Gone", "Sweep part 2", "Gone"]):
        db.execute("INSERT INTO playlist_entries (playlist, place, track_id, added_ms) "
                   "VALUES (?, ?, ?, ?)", (road, place, ids[title], ADDED * 1000))
    db.commit()
    db.close()
    return "Gone" in ids


def problem_tabs(app):
    main = landmark(app, "Main area")
    return [a.get_name() for a in atspi.find_all(main, roles={"page tab"})] if main else []


def tabs_become(app, step, *counts):
    names = ("All", "Failed", "Tags", "Art", "Duplicates", "Missing")
    want = [f"{name}, {n} problem{'' if n == 1 else 's'}" for name, n in zip(names, counts)]
    return report(step, wait_for(lambda: problem_tabs(app) == want, 8), str(problem_tabs(app)))


def menu_items(app):
    menu = find(app, name="Problem menu")
    return [a.get_name() for a in atspi.find_all(menu, roles={"list item"})] if menu else []


def choose(app, item):
    """Opens the focused row's menu and takes an item of it."""
    send(app, "Return")
    if keys_until(app, "Down", lambda n: n == item, 6):
        send(app, "Return")
    else:
        report(f"the row's menu has {item}", False, repr(focus_name(app)))


def check_problems_page(app, music):
    focus_region(app, "Sidebar")
    to_tree(app, "Problems")
    focus_becomes(app, "the sidebar has Problems with its count", "Problems, 8")
    send(app, "Return")
    focus_becomes(app, "Enter opens the page, focus stays in the sidebar", "Problems, 8, current page")
    tabs_become(app, "the tabs say how many problems each has", 8, 2, 3, 1, 1, 1)
    # The last groups can be below the window's edge until the rows are walked through.
    lists = lambda: [a.get_name() for a in atspi.find_all(landmark(app, "Main area"), roles={"list box"})]
    groups = lists()
    focus_region(app, "Main area")
    focus_becomes(app, "F6 goes to the first problem", "mid.flac, ")
    rows = []
    for _ in range(9):
        rows.append(focus_name(app))
        send(app, "Down")
    four = "Sweep part 4 by Calando Test, 2 copies, in "
    want = [f"mid.flac, Not a valid audio file, in {music}/Broken",
            f"Locked, No permission to open the folder, in {music}",
            *(f"{name}.flac, No album, in {music}/Loose" for name in ("a one", "b two", "c three")),
            f"{ALBUM} by {ARTIST}, No embedded art, no cover or folder image, in {music}",
            f"{four}{music}/04 Sweep part 4.flac, {music}/Copy of/four.flac",
            f"Gone, file missing, In playlist Road, in {music}/Loose/gone.flac"]
    report("Down crosses the groups, and each row says what is wrong and where",
           rows[:8] == want and rows[8] == want[7], str(rows))
    groups += [n for n in lists() if n not in groups]
    names = ["Failed to read, 2", "Tag problems, 3", "Missing art, 1", "Duplicates, 1", "Missing files, 1"]
    report("each group is a list named after its heading", groups == names, str(groups))
    send(app, "Home")
    focus_becomes(app, "Home goes to the first row", "mid.flac, ")
    send(app, "Up")
    focus_becomes(app, "Up from it goes to the tabs", "All, 8 problems")
    send(app, "Right")
    focus_becomes(app, "Right goes to the next tab", "Failed, 2 problems")
    send(app, "Down")
    focus_becomes(app, "Down goes to its rows", "mid.flac, ")
    send(app, "ctrl+Page_Down")
    focus_becomes(app, "Ctrl+Page Down goes to the next tab from a row", "a one.flac, ")
    send(app, "ctrl+Page_Up")
    send(app, "ctrl+Page_Up")
    focus_becomes(app, "Ctrl+Page Up goes back to All", "mid.flac, ")


def check_problem_menu(app, music, opened):
    send(app, "Return")
    focus_becomes(app, "Enter opens the row's menu", "Open containing folder")
    items = menu_items(app)
    report("with Open containing folder, Copy path and Ignore",
           items == ["Open containing folder", "Copy path", "Ignore"], str(items))
    send(app, "Escape")
    focus_becomes(app, "Escape returns to the row", "mid.flac, ")
    report("and nothing was opened", not opened.exists())
    choose(app, "Open containing folder")
    lines = lambda: opened.read_text().splitlines() if opened.exists() else []
    report("Open containing folder opens the file's folder",
           wait_for(lambda: lines() == [f"{music}/Broken"], 3), str(lines()))
    choose(app, "Copy path")
    report("Copy path puts the full path on the clipboard",
           wait_for(lambda: clipboard() == f"{music}/Broken/mid.flac", 3), repr(clipboard()))
    focus_becomes(app, "focus is back on the row", "mid.flac, ")
    keys_until(app, "Down", lambda n: n.startswith("Sweep part 4"))
    choose(app, "Open containing folder")
    focus_becomes(app, "a duplicate asks which copy", f"04 Sweep part 4.flac, in {music}")
    send(app, "Down")
    focus_becomes(app, "and lists the others", f"four.flac, in {music}/Copy of")
    send(app, "Return")
    report("the chosen copy's folder opens, also with a space in its name",
           wait_for(lambda: lines()[1:] == [f"{music}/Copy of"], 3), str(lines()))
    choose(app, "Copy path")
    send(app, "Return")
    report("Copy path copies the chosen copy's path",
           wait_for(lambda: clipboard() == f"{music}/04 Sweep part 4.flac", 3), repr(clipboard()))
    row = find(app, prefix="b two.flac, ")
    if report("a row can be double-clicked", row is not None):
        area = extents(row)
        xtest.move_pointer(area.x + 40, area.y + 10)
        xtest.click_button(1)
        xtest.click_button(1)
        focus_becomes(app, "which opens its menu", "Open containing folder")
        send(app, "Escape")
        xtest.move_pointer(0, 0)


def check_ignore(app):
    send(app, "Home")
    keys_until(app, "Down", lambda n: n.startswith("b two"))
    choose(app, "Ignore")
    focus_becomes(app, "Ignore: the row goes and focus is on the next", "c three.flac, ")
    tabs_become(app, "the counts go down by one", 7, 2, 2, 1, 1, 1)
    report("so does the sidebar's", wait_for(lambda: find(app, prefix="Problems, 7"), 3) is not None)
    send(app, "Home")
    send(app, "Up")
    send(app, "shift+Tab")
    focus_becomes(app, "Show ignored is before the tabs", "Show ignored")
    send(app, "space")
    report("Space turns it on, focus stays",
           wait_for(lambda: focus_name(app) == "Show ignored" and checked(focused(app)), 3))
    tabs_become(app, "ignored problems are counted while they show", 8, 2, 3, 1, 1, 1)
    send(app, "Down")
    keys_until(app, "Down", lambda n: n.startswith("b two"))
    report("the ignored row says so", (focus_name(app) or "").endswith(", ignored"), repr(focus_name(app)))
    choose(app, "Stop ignoring")
    report("Stop ignoring keeps the row and the focus",
           wait_for(lambda: focus_starts(app, "b two") and not focus_name(app).endswith("ignored"), 3),
           repr(focus_name(app)))
    report("and the sidebar counts it again", wait_for(lambda: find(app, prefix="Problems, 8"), 3) is not None)


def check_fixing(app, music):
    fix = lambda name: FLAC(music / "Loose" / f"{name}.flac")
    send(app, "Home")
    keys_until(app, "Down", lambda n: n.startswith("c three"))
    f = fix("a one")
    f["album"] = "Gapless Sweep (flac)"
    f["albumartist"] = ARTIST
    f.save()
    report("a fixed file's row goes by itself",
           wait_for(lambda: find(app, prefix="a one.flac") is None, 8))
    focus_becomes(app, "focus stays on the same row", "c three.flac, ")
    keys_until(app, "Up", lambda n: n.startswith("b two"))
    f = fix("b two")
    f["album"] = "Gapless Sweep (flac)"
    f["albumartist"] = ARTIST
    f.save()
    focus_becomes(app, "the focused row is fixed: focus goes to the next", "c three.flac, ", 8)
    (music / "Broken" / "aaa.flac").write_bytes(b"not audio " * 400)
    failed = lambda: [a.get_name().split(",")[0] for a in
                      atspi.find_all(find(app, name="Failed to read, 3"), roles={"list item"})]
    # Its path sorts first, so it must be put last on purpose.
    report("a new problem comes last in its group",
           wait_for(lambda: sorted(failed()) == ["Locked", "aaa.flac", "mid.flac"], 8)
           and extents(find(app, prefix="aaa.flac")).y > extents(find(app, prefix="Locked,")).y, str(failed()))
    focus_becomes(app, "focus stays where it was", "c three.flac, ")
    send(app, "Home")
    focus_becomes(app, "Home goes to the row above the new one", "mid.flac, ")
    to_tree(app, "Library")
    send(app, "Return")
    focus_region(app, "Main area")
    send(app, "alt+Left")
    focus_becomes(app, "Back finds the same problem in the list sorted anew", "mid.flac, ")
    (music / "Broken" / "aaa.flac").unlink()
    wait_for(lambda: find(app, prefix="aaa.flac") is None, 8)


def check_missing_problem(app):
    send(app, "End")
    focus_becomes(app, "End goes to the missing file", "Gone, file missing")
    choose(app, "Go to playlist")
    report("Go to playlist opens it", wait_for(lambda: playlist_page(app, "Road"), 3) is not None)
    focus_becomes(app, "with the missing row focused", "2, Gone, file missing")
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the problem", "Gone, file missing, In playlist Road")
    choose(app, "Remove from playlist")
    report("Remove from playlist: the row goes", wait_for(lambda: find(app, prefix="Gone, ") is None, 3))
    focus_becomes(app, "focus is on another row", "Sweep part 4")
    report("the status strip says so",
           wait_for(lambda: find(app, name="Removed Gone from Road"), 3) is not None)
    focus_region(app, "Status")
    focus_becomes(app, "with Undo", "Undo")
    send(app, "Return")
    report("Undo brings it back", wait_for(lambda: find(app, prefix="Gone, "), 3) is not None)
    focus_region(app, "Main area")
    send(app, "End")
    choose(app, "Go to playlist")
    rows = lambda: len(atspi.find_all(app, prefix="2, Gone") + atspi.find_all(app, prefix="4, Gone"))
    report("with both its rows in the playlist", wait_for(lambda: rows() == 2, 3), str(rows()))


def check_show_failed(app):
    """From the playlist's page."""
    focus_region(app, "Status")
    focus_becomes(app, "the strip counts files, not folders", STATUS)
    send(app, "Tab")
    focus_becomes(app, "Tab goes to its button", "Show failed files")
    send(app, "Return")
    focus_becomes(app, "which opens the page on the first failed file", "mid.flac, ")
    main = landmark(app, "Main area")
    current = [a.get_name() for a in atspi.find_all(main, roles={"page tab"})
               if has(a, Atspi.StateType.SELECTED)]
    report("on the Failed tab", current == ["Failed, 2 problems"], str(current))


def check_ignore_all(app):
    """With Show ignored off."""
    send(app, "Up")
    send(app, "shift+Tab")
    if focus_name(app) == "Show ignored" and checked(focused(app)):
        send(app, "space")
    send(app, "Down")
    choose(app, "Ignore")
    focus_becomes(app, "a failed file is ignored: focus on the folder", "Locked, ")
    report("the status strip has no failed file left and goes",
           wait_for(lambda: landmark(app, "Status") is None, 12))
    choose(app, "Ignore")
    focus_becomes(app, "a tab's last problem goes: the page shows All, on the next problem", "c three.flac, ")
    for _ in range(4):
        choose(app, "Ignore")
        time.sleep(0.3)
    report("with every problem ignored the page says 'No problems found'",
           wait_for(lambda: find(app, name="No problems found"), 3) is not None)
    text = find(app, prefix="Last scan: ")
    report("with the time of the last scan and how many are ignored",
           text is not None and re.fullmatch(r"Last scan: \d{4}-\d\d-\d\d \d\d:\d\d\n6 ignored", text.get_name()) is not None,
           repr(text and text.get_name()))
    focus_becomes(app, "focus is on the tabs", "All, 0 problems")
    report("Problems stays in the sidebar, without a count",
           wait_for(lambda: find(app, name="Problems, current page"), 3) is not None)
    send(app, "shift+Tab")
    send(app, "space")
    tabs_become(app, "Show ignored brings them all back", 6, 2, 1, 1, 1, 1)


def run_problems(home, env):
    """A third Calando, with a library full of problems."""
    home = Path(home) / "problems"
    music = home / "music"
    (home / "calando").mkdir(parents=True)
    (home / "bin").mkdir()
    # Stands in for the desktop's opener, and notes what it was asked to open.
    opened = home / "opened"
    opener = home / "bin" / "xdg-open"
    opener.write_text(f'#!/bin/sh\nprintf "%s\\n" "$1" >> "{opened}"\n')
    opener.chmod(0o755)
    make_problems(home, music)
    (home / "calando" / "config.toml").write_text(f'music_folders = ["{music}"]\n')
    env = dict(env, XDG_CONFIG_HOME=str(home), XDG_DATA_HOME=str(home),
               PATH=f"{home / 'bin'}:{env['PATH']}")
    try:
        for seeded in (False, True):
            proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on)
            try:
                app = wait_for(lambda: own_app(proc.pid), 10)
                if app is None or not open_library(app) or not wait_for(lambda: card(app, ALBUM), 10):
                    report("Calando started for the problem checks", False)
                    return
                wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
                if seeded:
                    wait_for(lambda: find(app, name="Problems, 8"), 8)
                    check_problems_page(app, music)
                    check_problem_menu(app, music, opened)
                    check_ignore(app)
                    check_fixing(app, music)
                    check_missing_problem(app)
                    check_show_failed(app)
                    check_ignore_all(app)
                else:
                    wait_for(lambda: find(app, prefix="Problems, "), 8)
                check_quit(app, proc)
            except NotActive as e:
                report(f"Calando's window lost focus before {e}; no key sent", False)
                return
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=10)
                elif proc.returncode != 0:
                    report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                    keep_cores(home)
            if not seeded:
                if not report("the playlist was written for the problem checks",
                              seed_problems(home / "calando" / "library.db")):
                    return
                (music / "Loose" / "gone.flac").unlink()
    finally:
        (music / "Locked").chmod(0o755)


def seed_many_playlists(database):
    db = sqlite3.connect(database)
    for place in range(6):
        db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                   "VALUES ('playlist', ?, NULL, ?)", (f"Empty {place}", place))
    db.commit()
    db.close()


def paste_search(app, text):
    """The whole text at once, so the results change in one step."""
    subprocess.run(["xclip", "-selection", "clipboard"], input=text, text=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    for key in ("ctrl+l", "ctrl+a", "ctrl+v"):
        send(app, key)
    return wait_for(lambda: results_group(app, text), 3) is not None


def check_lost_items(app, pid):
    """One list of the All tab empties while another fills: with the lists hidden instead of not
    made, AccessKit forgot some of the new cards (see the build plan, step 5.7)."""
    shown, bad, read = True, [], 0
    texts = ["filler", "empty", "kestrel", "empty", "zinc", "empty", "sweep", "empty"] * 5
    for before, text in zip(["", *texts], texts):
        shown = paste_search(app, text) and shown
        time.sleep(0.4)
        read, lost = atspi.lost_items(pid)
        if lost:
            # Not one that was only on its way out.
            time.sleep(1)
            read, lost = atspi.lost_items(pid)
        if lost:
            bad.append(f"{before!r} to {text!r}: {len(lost)} under{lost[0]}")
    report(f"{len(texts)} searches show their results", shown)
    report("screen readers can read every item after each of them", not bad and read > 20,
           f"{len(bad)} searches lost some: {bad[:3]}" if bad else f"{read} items in the last")


def run_lost(home, env):
    """A fourth Calando, with many albums and playlists to search."""
    home = Path(home) / "lost"
    music = home / "music"
    (home / "calando").mkdir(parents=True)
    shutil.copytree(FOLDER, music)
    add_albums(music, home)
    (home / "calando" / "config.toml").write_text(f'music_folders = ["{music}"]\n')
    env = dict(env, XDG_CONFIG_HOME=str(home), XDG_DATA_HOME=str(home))
    for seeded in (False, True):
        proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on)
        try:
            app = wait_for(lambda: own_app(proc.pid), 10)
            if app is None or not open_library(app) or not wait_for(lambda: card(app, ALBUM), 10):
                report("Calando started for the lost items check", False)
                return
            wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
            if seeded:
                check_lost_items(app, proc.pid)
            check_quit(app, proc)
        except NotActive as e:
            report(f"Calando's window lost focus before {e}; no key sent", False)
            return
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            elif proc.returncode != 0:
                report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                keep_cores(home)
        if not seeded:
            seed_many_playlists(home / "calando" / "library.db")


ANA, BO, CY, DI, ED = "Ana Test", "Bo Other", "Cy Old", "Di Duo", "Ed Guest"
# Newest first; the release type is a tag of its own.
ANA_ALBUMS = [("Eight", 2008), ("Seven", 2007), ("Six", 2006), ("Five", 2005), ("Four", 2004),
              ("Three", 2003), ("Two", 2002), ("One", 2001)]


def write_release(music, artist, album, year, titles, album_artist=None, kind=None):
    for n, (title, track_artist) in enumerate(titles, 1):
        path = music / (album_artist or artist) / album / f"{n:02} {title}.flac"
        write_flac(FOLDER / "04 Sweep part 4.flac", path, title, track_artist, album)
        f = FLAC(path)
        f["albumartist"] = album_artist or artist
        f["date"] = str(year)
        f["tracknumber"] = str(n)
        if kind:
            f["RELEASETYPE"] = kind
        f.save()


def make_artists(home, music):
    shutil.copytree(FOLDER, music)
    for album, year in ANA_ALBUMS:
        titles = ["One a", "One b"] if album == "One" else [f"{album} track"]
        write_release(music, ANA, album, year, [(t, ANA) for t in titles])
    write_release(music, ANA, "Solo", 2009, [("Solo track", ANA)], kind="single")
    write_release(music, "", "Mix", 2010, [("Mix by Ana", ANA), ("Mix by Bo", BO)], "Various Artists")
    write_release(music, BO, "Bo album", 1999, [("Bo track", BO)])
    write_release(music, CY, "Cy album", 1998, [("Cy track", CY)])
    write_release(music, CY, CY, 1997, [("Cy again", CY)])
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=0xCC4444:s=400x300",
                    "-frames:v", "1", str(music / ANA / "artist.jpg")], check=True)


def seed_plays(database):
    """Seven of Ana's tracks this month, one of hers and Cy's only years ago, none of Bo's."""
    db = sqlite3.connect(database)
    ids = dict(db.execute("SELECT title, id FROM tracks WHERE position IS NOT NULL"))
    now, years_ago = int(time.time() * 1000), int((time.time() - 800 * 86400) * 1000)
    month = ["One a", "One b", "Two track", "Three track", "Four track", "Five track", "Six track"]
    plays = [(t, now) for i, t in enumerate(month) for _ in range(len(month) + 1 - i)]
    for title, when in plays + [("Mix by Ana", years_ago), ("Cy track", years_ago)]:
        db.execute("INSERT INTO plays (track_id, played_ms) VALUES (?, ?)", (ids[title], when))
    db.commit()
    db.close()


def artist_title(app, name):
    found = find(app, prefix=f"{name}, artist, ")
    return found.get_name() if found else None


def listed(app, name):
    """The names in this list of the artist page; None when there is no such list."""
    try:
        found = find(landmark(app, "Main area"), roles=LIST_ROLES, name=name)
        return [a.get_name() for a in atspi.find_all(found, roles={"list item"})] if found else None
    except GLib.Error:
        return None


def first_words(names):
    return [n.split(", ")[0] for n in names or []]


def top_titles(app):
    return [n.split(", ")[1] for n in listed(app, "Top tracks") or []]


def open_artist(app, album, name):
    """Through the artist's name on one of their albums' pages."""
    if not open_album(app, album):
        return False
    link = wait_for(lambda: button(app, f"Go to artist {name}"), 3)
    if link is None:
        return False
    atspi.do_action(link, *atspi.OPERATE_ACTIONS)
    return wait_for(lambda: artist_title(app, name), 3) is not None


def main_buttons(app, name):
    return find(landmark(app, "Main area"), roles=BUTTON | {"toggle button"}, name=name)


def to_item(app, prefix):
    """Tab from the page's Play to an item: only what is on screen can be found otherwise."""
    focus_region(app, "Main area")
    keys_until(app, "shift+Tab", lambda n: n in ("Play", "Pause"), 14)
    return (focus_name(app) or "").startswith(prefix) or keys_until(app, "Tab", lambda n: n.startswith(prefix), 14)


def to_top_track(app, n):
    """Each list keeps its selected item as its Tab stop, so its first is found with Home."""
    to_item(app, "Top tracks from")
    for key in ["Tab", "Home"] + ["Down"] * (n - 1):
        send(app, key)
    return wait_for(lambda: focus_starts(app, f"{n}, "), 2)


def to_first_album(app):
    to_item(app, "Sort by")
    for key in ("Tab", "Home"):
        send(app, key)


def walk_albums(app, count):
    """The names of the cards under Albums, met with Right from the first one."""
    to_first_album(app)
    names = [focus_name(app)]
    for _ in range(count - 1):
        send(app, "Right")
        wait_for(lambda: focus_name(app) != names[-1], 2)
        names.append(focus_name(app))
    return names


def page_action(app, name):
    if main_buttons(app, name) is None:
        to_item(app, "")
    found = wait_for(lambda: main_buttons(app, name), 3)
    if found is not None:
        atspi.do_action(found, *atspi.OPERATE_ACTIONS)
    return found is not None


def check_artist_page(app, music):
    focus_region(app, "Main area")
    report("the test album's page opens", open_album(app, "One"))
    focus_becomes(app, "start focus on Play", "Play")
    send(app, "shift+Tab")
    focus_becomes(app, "Shift+Tab goes to the artist's name", f"Go to artist {ANA}")
    send(app, "Return")
    header = f"{ANA}, artist, 8 albums, 1 single or EP, 11 tracks"
    report("Enter opens the artist page, with the totals in its name",
           wait_for(lambda: artist_title(app, ANA) == header, 3), repr(artist_title(app, ANA)))
    on_page_play(app, "start focus on Play")
    box = extents(landmark(app, "Main area"))
    photo = lambda: pixel(box.x + 24 + 110, box.y + 24 + 110)
    report("the photo shows", wait_for(lambda: all(abs(a - b) < 12 for a, b in zip(photo(), (0xCC, 0x44, 0x44))), 3),
           str(photo()))
    want = ["One a", "One b", "Two track", "Three track", "Four track"]
    report("five top tracks, most played first", wait_for(lambda: top_titles(app) == want, 3), str(top_titles(app)))
    report("a row reads place, title, album, length",
           (listed(app, "Top tracks") or [""])[0] == "1, One a, One, 30 seconds", str(listed(app, "Top tracks")))
    albums = [a for a, _ in ANA_ALBUMS]
    order = ["Shuffle", "Albums in order", "Artist menu", "Top tracks from: This month",
             "1, One a, One, 30 seconds", "Show 10 top tracks", "Sort by: Newest", f"Eight, {ANA}, 2008",
             f"Solo, {ANA}, 2009", "Mix, Various artists, 2010"]
    seen = []
    for _ in order:
        send(app, "Tab")
        wait_for(lambda: focus_name(app) != (seen[-1] if seen else "Play"), 2)
        seen.append(focus_name(app))
    report("Tab order, with one stop for each list", seen == order, str(seen))
    for want in reversed(order[:-1]):
        send(app, "shift+Tab")
        wait_for(lambda: focus_name(app) == want, 2)
        if focus_name(app) != want:
            report("and the same back", False, f"{focus_name(app)!r}, not {want!r}")
            break
    else:
        report("and the same back", True)

    names = walk_albums(app, len(albums))
    report("Albums, newest first", names == [f"{a}, {ANA}, {y}" for a, y in ANA_ALBUMS], str(names))
    to_item(app, "Show 10 top tracks")
    send(app, "Return")
    report("Show 10 shows the rest and keeps focus, as Show 5",
           wait_for(lambda: focus_name(app) == "Show 5 top tracks" and len(top_titles(app)) == 7, 3),
           f"{focus_name(app)!r}, {top_titles(app)}")
    send(app, "Up")
    focus_becomes(app, "Up goes to the last top track", "7, Six track")
    send(app, "Down")
    focus_becomes(app, "Down from it goes on into Albums", "Eight,")
    send(app, "Up")
    focus_becomes(app, "Up goes back to the last top track", "7, Six track")
    send(app, "Home")
    focus_becomes(app, "Home goes to the first", "1, One a")
    send(app, "Up")
    on_page_play(app, "Up from it goes to Play")
    send(app, "Down")
    focus_becomes(app, "Down from Play goes to the top tracks", "1, One a")
    to_item(app, "Eight,")
    send(app, "End")
    focus_becomes(app, "End goes to the last album", "One,")
    send(app, "Down")
    focus_becomes(app, "Down goes on into Singles and EPs", "Solo,")
    send(app, "Down")
    focus_becomes(app, "and into Appears on", "Mix,")
    send(app, "Down")
    focus_becomes(app, "Down on the last row stays", "Mix,")
    send(app, "Return")
    report("Enter on a card opens the album", wait_for(lambda: album_page(app, "Mix"), 3) is not None)
    report("Various artists is no link", button(app, "Go to artist Various artists") is None
           and find(app, name="Various artists - 2010") is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the card", "Mix,")
    send(app, "Up")
    send(app, "Up")
    report("Up goes through the sections, to the last row of Albums",
           wait_for(lambda: (focus_name(app) or "").split(",")[0] in albums, 2), repr(focus_name(app)))


def check_artist_playing(app):
    page_action(app, "Play")
    title = "the page's Play starts with the top track"
    report(title, title_becomes(app, "One a"), repr(playing_title(app)))
    report("and turns into Pause", wait_for(lambda: main_buttons(app, "Pause"), 3) is not None)
    report("the playing row says so", wait_for(lambda: "1, One a, One, 30 seconds, playing" in (listed(app, "Top tracks") or []), 3),
           str(listed(app, "Top tracks")))
    if side_panel(app) is None:
        send(app, "F9")
        wait_for(lambda: side_panel(app) is not None, 2)
    report("the queue says Next from the artist",
           wait_for(lambda: from_heading(app) == f"Next from: {ANA}", 3), repr(from_heading(app)))
    report("with the rest of the artist's tracks", wait_for(lambda: from_count(app) == 10, 3), str(from_count(app)))
    upcoming = [title_of(r) for r in from_rows(app)][:6]
    report("the other top tracks first, all seven of the open list", upcoming == ["One b", "Two track", "Three track", "Four track", "Five track", "Six track"], str(upcoming))
    page_action(app, "Pause")
    report("Pause pauses", wait_for(lambda: player_button(app, "Play"), 3) is not None)

    to_top_track(app, 2)
    send(app, "q")
    queued = lambda: [title_of(r) for r in added_rows(app)]
    report("Q on a top track queues it", wait_for(lambda: queued() == ["One b"], 3), str(queued()))
    send(app, "Down")
    send(app, "Return")
    report("Enter on the third top track plays it", title_becomes(app, "Two track"), repr(playing_title(app)))
    report("and keeps what was queued", queued() == ["One b"], str(queued()))
    want = ["Three track", "Four track", "Five track", "Six track"]
    report("then goes on with the top tracks after it",
           wait_for(lambda: [title_of(r) for r in from_rows(app)][:4] == want, 3), str(from_rows(app)[:4]))
    focus_becomes(app, "focus stays on the row", "3, Two track")

    shuffle_is = lambda state: player_button(app, f"Shuffle, {state}")
    page_action(app, "Shuffle")
    report("Shuffle turns shuffle on", wait_for(lambda: shuffle_is("on"), 3))
    report("and keeps what was queued", queued() == ["One b"], str(queued()))
    to_item(app, "Solo,")
    send(app, "shift+Return")
    report("Shift+Enter on a card plays the album", title_becomes(app, "Solo track"), repr(playing_title(app)))
    to_top_track(app, 3)
    send(app, "q")
    wait_for(queued, 3)
    atspi.do_action(shuffle_is("off"), *atspi.OPERATE_ACTIONS)
    report("with shuffle on and a track queued", wait_for(lambda: shuffle_is("on"), 3) and len(queued()) == 1,
           str(queued()))
    report("the page's button is Play again", wait_for(lambda: to_item(app, "Play"), 3), repr(focus_name(app)))
    send(app, "Return")
    report("Play starts with the top track", title_becomes(app, "One a"), repr(playing_title(app)))
    report("turns shuffle off and empties Next in queue",
           wait_for(lambda: shuffle_is("off") and not queued(), 3), str(queued()))
    page_action(app, "Pause")


def pixel(x, y):
    """The colour at a point of the screen."""
    shot = subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "x11grab", "-video_size", "2x2", "-i",
                           f"{os.environ['DISPLAY']}+{x},{y}", "-frames:v", "1", "-f", "rawvideo",
                           "-pix_fmt", "rgb24", "-"], capture_output=True, check=True).stdout
    return tuple(shot[:3])


def check_artist_scroll(app):
    """A track that ends is counted: the page must stay as it is, and where the user scrolled it.
    The new order shows when the page is opened again."""
    to_top_track(app, 7)
    send(app, "Return")
    title_becomes(app, "Six track")
    main = landmark(app, "Main area")
    for _ in range(12):
        wheel_over(app, main, 5)
    xtest.move_pointer(0, 0)
    away = lambda: main_buttons(app, "Shuffle") is None and main_buttons(app, "Show 5 top tracks") is None
    report("the page is scrolled away from the top tracks", away())
    report("the track plays to its end", wait_for(lambda: playing_title(app) not in ("Six track", None), 40),
           repr(playing_title(app)))
    pause_now(app)
    time.sleep(1)
    report("the page stays where it was", away())
    send(app, "Up")
    focus_becomes(app, "and focus on the seventh row", "6, Five track")
    to_item(app, "Mix,")
    send(app, "Return")
    wait_for(lambda: album_page(app, "Mix"), 3)
    send(app, "alt+Left")
    focus_becomes(app, "opened again", "Mix,")
    report("the track is sixth", to_top_track(app, 6) and focus_starts(app, "6, Six track"), repr(focus_name(app)))
    pause_now(app)


def check_artist_menus(app):
    to_top_track(app, 3)
    send(app, "Menu")
    items = lambda name: [a.get_name() for a in atspi.find_all(find(app, name=name), roles={"list item"})]
    want = ["Add to queue", "Add to playlist", "Go to album", "Track info"]
    report("a top track's menu", wait_for(lambda: find(app, name="Track menu") is not None and items("Track menu") == want, 2))
    keys_until(app, "Down", lambda n: n == "Go to album", 4)
    send(app, "Return")
    report("Go to album opens it", wait_for(lambda: album_page(app, "Two"), 3) is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the row", "3, Two track")
    to_item(app, "Artist menu")
    send(app, "Return")
    want = ["Add to queue", "Add to playlist"]
    report("the artist menu", wait_for(lambda: find(app, roles=LIST_ROLES, name="Artist menu") is not None, 2)
           and [a.get_name() for a in atspi.find_all(find(app, roles=LIST_ROLES, name="Artist menu"),
                                                     roles={"list item"})] == want)
    send(app, "Return")
    report("adds all the artist's tracks", wait_for(lambda: find(app, prefix="Added 11 tracks to queue"), 3) is not None)
    to_item(app, "Solo,")
    send(app, "Menu")
    want = ["Play", "Shuffle", "Add to queue", "Add to playlist", "Album info"]
    report("a card's menu", wait_for(lambda: find(app, name="Album menu") is not None and items("Album menu") == want, 2))
    send(app, "Escape")
    focus_becomes(app, "Escape returns to the card", "Solo,")


def check_self_titled(app):
    """An album with its artist's name is not the artist."""
    report("the self-titled album opens", open_album(app, CY))
    page_action(app, "Play")
    title_becomes(app, "Cy again")
    wait_for(lambda: main_buttons(app, "Pause"), 3)
    page_action(app, f"Go to artist {CY}")
    wait_for(lambda: artist_title(app, CY), 3)
    report("while it plays, the artist's button is Play", main_buttons(app, "Play") is not None
           and main_buttons(app, "Pause") is None)


def check_artist_shrinks(app, music):
    """The list gets shorter than the playing track's number, then the artist goes."""
    focus_region(app, "Main area")
    pick_span(app, "All time")
    to_top_track(app, 1)
    send(app, "Return")
    report("a track late in the list plays", title_becomes(app, "Cy track"), repr(playing_title(app)))
    shutil.rmtree(music / ANA)
    time.sleep(6)
    report("albums deleted while it plays: the page stays", artist_title(app, CY) is not None
           and top_titles(app) == ["Cy track"], str(top_titles(app)))
    shutil.rmtree(music / CY)
    report("the artist deleted: the Library shows", wait_for(lambda: card(app, "Bo album"), 10) is not None)


def check_artist_order(app):
    switch = lambda: find(landmark(app, "Main area"), name="Albums in order")
    to_item(app, "Albums in order")
    report("Albums in order is off", switch() is not None and not checked(switch()))
    send(app, "space")
    report("Space turns it on", wait_for(lambda: checked(switch()), 3))
    to_item(app, "Sort by")
    send(app, "Return")
    keys_until(app, "Down", lambda n: n == "Oldest", 4)
    send(app, "Return")
    focus_becomes(app, "Sort Oldest: focus stays on the sort button", "Sort by: Oldest")
    names = first_words(walk_albums(app, len(ANA_ALBUMS)))
    report("and turns the albums round", names == [a for a, _ in reversed(ANA_ALBUMS)], str(names))
    # Something else first, or Play would only go on.
    to_item(app, "Mix,")
    send(app, "shift+Return")
    title_becomes(app, "Mix by Ana")
    to_item(app, "Play")
    send(app, "Return")
    report("in order, Play starts with the first album shown", title_becomes(app, "One a"), repr(playing_title(app)))
    want = ["One b", "Two track", "Three track", "Four track", "Five track"]
    report("and goes on album by album", wait_for(lambda: [title_of(r) for r in from_rows(app)][:5] == want, 3),
           str(from_rows(app)[:5]))
    page_action(app, "Pause")
    send(app, "F9")


def pick_span(app, name):
    to_item(app, "Top tracks from")
    send(app, "Return")
    keys_until(app, "Down", lambda n: n.replace(", current", "") == name, 4)
    send(app, "Return")
    return wait_for(lambda: focus_name(app) == f"Top tracks from: {name}", 3)


def check_artist_changes(app, music, window):
    focus_region(app, "Main area")
    report("All time is chosen, focus stays", pick_span(app, "All time"), repr(focus_name(app)))
    report("and brings the track played years ago", wait_for(lambda: top_titles(app)[-1:] == ["Mix by Ana"], 3),
           str(top_titles(app)))
    to_top_track(app, 2)
    write_release(music, ANA, "Nine", 2011, [("Nine track", ANA)])
    time.sleep(6)
    focus_becomes(app, "after a rescan focus stays on the top track", "2, One b")
    to_item(app, "Play")
    report("and the new album is counted", "9 albums" in (artist_title(app, ANA) or ""), repr(artist_title(app, ANA)))
    to_first_album(app)
    send(app, "Right")
    focus_becomes(app, "on the second album", "Two,")
    if window is not None:
        xtest.resize(window, 900, 600)
        wait_for(lambda: extents(frame(app)).width <= 900, 5)
        time.sleep(0.5)
        focus_becomes(app, "a narrow window keeps focus on the card", "Two,")
        xtest.resize(window, 1280, 800)
        wait_for(lambda: extents(frame(app)).width >= 1280, 5)
        time.sleep(0.5)
        focus_becomes(app, "and a wide one again", "Two,")
    focus_region(app, "Main area")
    to_item(app, "Shuffle")
    row = wait_for(lambda: find(app, roles={"list item"}, prefix="1, One a"), 3)
    box = extents(row)
    # The album's name is in the second of the two wide columns.
    xtest.move_pointer(box.x + int(box.width * 0.59) + 5, box.y + box.height // 2)
    time.sleep(0.3)
    if not has(frame(app), Atspi.StateType.ACTIVE):
        raise NotActive("a click on an album's name")
    xtest.click_button(1)
    xtest.move_pointer(0, 0)
    report("a click on the album's name in a row opens it", wait_for(lambda: album_page(app, "One"), 3) is not None)
    send(app, "alt+Left")
    wait_for(lambda: artist_title(app, ANA), 3)


def check_other_artists(app, pid):
    for _ in range(12):
        if card(app, "Bo album"):
            break
        back_to_library(app)
    report("an artist never played", open_artist(app, "Bo album", BO), repr(artist_title(app, BO)))
    report("has no Top tracks at all", listed(app, "Top tracks") is None
           and find(app, prefix="Top tracks from") is None)
    report("and shows their album", first_words(listed(app, "Albums")) == ["Bo album"], str(listed(app, "Albums")))
    report("and what they appear on, with no section between", to_item(app, "Bo album,") and (
        send(app, "Down") or wait_for(lambda: focus_starts(app, "Mix,"), 2)), repr(focus_name(app)))
    read, lost = atspi.lost_items(pid)
    report("screen readers can read every item of it", not lost and read > 10, str(lost[:3]))
    for _ in range(4):
        if card(app, "Cy album"):
            break
        back_to_library(app)
    report("an artist played only years ago", open_artist(app, "Cy album", CY))
    report("shows Top tracks for all time", wait_for(lambda: top_titles(app) == ["Cy track"], 3), str(top_titles(app)))
    focus_region(app, "Main area")
    report("This month is chosen", pick_span(app, "This month"), repr(focus_name(app)))
    report("and says there were no plays", wait_for(lambda: find(app, name="No plays this month"), 3) is not None
           and listed(app, "Top tracks") is None)


def make_duo(music):
    """An artist with an album, a guest with none, and tracks without an artist, one of them without
    an album too."""
    write_flac(FOLDER / "04 Sweep part 4.flac", music / "bare.flac", "Bare track")
    write_flac(FOLDER / "04 Sweep part 4.flac", music / "half" / "half.flac", "Half track", album="Half album")
    write_release(music, DI, "Duo album", 1996, [("Duo track", [DI, ED])], DI)


def artist_from(app, step, opened, back):
    """The artist's page shows; Back goes to where the way in was."""
    report(step, wait_for(lambda: artist_title(app, opened), 3) is not None, repr(focus_name(app)))
    on_page_play(app, "with focus on Play")
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to it", back)


def to_library(app):
    focus_region(app, "Sidebar")
    keys_until(app, "Up", lambda n: n.startswith("Library"), 12)
    send(app, "Return")
    wait_for(lambda: tab(app, "Artists"), 3)
    focus_region(app, "Main area")


def menu_names(app, menu):
    found = find(app, roles=LIST_ROLES, name=menu)
    return [a.get_name() for a in atspi.find_all(found, roles={"list item"})] if found else []


def go_to_artist(app, menu, *names):
    """Through the menu of the row or card with focus; with several artists, the list asks."""
    send(app, "Menu")
    wait_for(lambda: "Go to artist" in menu_names(app, menu), 2)
    keys_until(app, "Down", lambda n: n == "Go to artist", 6)
    send(app, "Return")
    for name in names:
        keys_until(app, "Down", lambda n: n == name, 3)
        send(app, "Return")


def check_artists_tab(app):
    to_library(app)
    send(app, "ctrl+Page_Down")
    report("Ctrl+Page Down goes from Albums to Artists",
           wait_for(lambda: has(tab(app, "Artists"), Atspi.StateType.SELECTED), 3))
    send(app, "Home")
    want = [f"{ANA}, 9 albums, 1 single or EP", f"{BO}, 1 album", f"{ARTIST}, 1 album", f"{CY}, 2 albums", f"{DI}, 1 album"]
    plain = lambda: (focus_name(app) or "").removesuffix(", playing")
    names = [plain()]
    for _ in range(len(want)):
        send(app, "Right")
        names.append(plain())
    report("the artists with albums of their own, by name, with no guest and no Various artists",
           names == want + want[-1:], str(names))
    report("no sort button there", find(landmark(app, "Main area"), prefix="Sort by") is None)
    box = extents(card(app, ANA))
    red = lambda x, y: all(abs(a - b) < 12 for a, b in zip(pixel(box.x + x, box.y + y), (0xCC, 0x44, 0x44)))
    middle = box.width // 2
    report("a photo shows on the card", wait_for(lambda: red(middle, middle), 5), str(pixel(box.x + middle, box.y + middle)))
    corner = (box.width - 160) // 2 + 6
    report("cut round", not red(corner, corner), str(pixel(box.x + corner, box.y + corner)))
    send(app, "Return")
    artist_from(app, "Enter on a card opens the artist page", DI, f"{DI},")
    report("on the Artists tab", has(tab(app, "Artists"), Atspi.StateType.SELECTED))
    send(app, "Menu")
    want = ["Play", "Shuffle", "Add to queue", "Add to playlist"]
    report("a card's menu", wait_for(lambda: menu_names(app, "Artist menu") == want, 2), str(menu_names(app, "Artist menu")))
    send(app, "Escape")
    focus_becomes(app, "Escape returns to the card", f"{DI},")
    send(app, "Home")
    send(app, "shift+Return")
    report("Shift+Enter plays the artist, from the top track", title_becomes(app, "One a"), repr(playing_title(app)))
    report("and marks the card", wait_for(lambda: (focus_name(app) or "").endswith(", playing"), 3), repr(focus_name(app)))
    pause_now(app)
    send(app, "ctrl+Page_Down")
    report("Ctrl+Page Down goes on to Tracks",
           wait_for(lambda: has(tab(app, "Tracks"), Atspi.StateType.SELECTED), 3))
    send(app, "ctrl+Page_Up")
    focus_becomes(app, "Ctrl+Page Up comes back, to the same card", f"{ANA},")


def check_found_artists(app):
    send(app, "ctrl+l")
    clear_field(app)
    type_text(app, "ana test")
    send(app, "Return")
    focus_becomes(app, "an artist is the top result", f"Top result: {ANA}, artist")
    send(app, "Return")
    artist_from(app, "Enter opens the artist page", ANA, f"Top result: {ANA}, artist")
    keys_until(app, "Down", lambda n: n.startswith(f"{ANA}, "), 6)
    focus_becomes(app, "Down from the last track goes to the artists found", f"{ANA}, 9 albums")
    send(app, "Down")
    report("and on to the albums", wait_for(lambda: f", {ANA}, " in (focus_name(app) or ""), 2), repr(focus_name(app)))
    go_to_artist(app, "Album menu")
    artist_from(app, "Go to artist in the menu of an album found", ANA, "Eight,")
    send(app, "Up")
    focus_becomes(app, "Up goes back to the artists", f"{ANA}, 9 albums")
    send(app, "Return")
    artist_from(app, "Enter on the card opens the artist page", ANA, f"{ANA}, 9 albums")

    send(app, "ctrl+l")
    clear_field(app)
    type_text(app, ED.lower())
    send(app, "Return")
    focus_becomes(app, "a guest with no album is found", f"Top result: {ED}, artist")
    send(app, "Down")
    row = focus_name(app)
    report("with the track they are on", "Duo track" in (row or ""), repr(row))
    go_to_artist(app, "Track menu", DI)
    artist_from(app, "Go to artist in its menu asks which one", DI, row)
    artists = find(app, roles={"page tab"}, prefix="Artists")
    report("the tab counts them", artists is not None and artists.get_name() == "Artists, 1 result",
           repr(artists and artists.get_name()))
    if artists is not None:
        atspi.do_action(artists, *atspi.OPERATE_ACTIONS)
    guest = wait_for(lambda: card(app, ED), 3)
    report("and shows them", guest is not None and guest.get_name() == f"{ED}, 1 track", repr(guest and guest.get_name()))
    if guest is not None:
        atspi.do_action(guest, *atspi.OPERATE_ACTIONS)
        artist_from(app, "a card there opens the page", ED, f"{ED},")


def check_links(app):
    """From the rows of the Tracks tab, an album, the bottom bar and Now playing."""
    to_library(app)
    if card(app, "Bo album") is None:
        send(app, "ctrl+Page_Up")
        send(app, "ctrl+Page_Up")
    report("the album opens", open_album(app, "Duo album"))
    send(app, "shift+Tab")
    focus_becomes(app, "its artist is a link", f"Go to artist {DI}")
    send(app, "Return")
    artist_from(app, "which opens the page", DI, f"Go to artist {DI}")
    page_action(app, "Play")
    title_becomes(app, "Duo track")
    # The title can change a moment before Play turns into Pause.
    wait_for(lambda: player_button(app, "Pause"), 3)
    pause_now(app)
    keys_until(app, "Tab", lambda n: n.startswith("1, Duo track"), 8)
    go_to_artist(app, "Track menu", ED)
    artist_from(app, "Go to artist in a track's menu opens the chosen one", ED, "1, Duo track")

    to_library(app)
    send(app, "Home")
    keys_until(app, "Right", lambda n: n.startswith("Bo album,"), 20)
    go_to_artist(app, "Album menu")
    artist_from(app, "Go to artist in an album card's menu", BO, "Bo album,")
    keys_until(app, "Right", lambda n: n.startswith("Mix,"), 20) or keys_until(app, "Left", lambda n: n.startswith("Mix,"), 20)
    send(app, "Menu")
    wait_for(lambda: menu_names(app, "Album menu"), 2)
    report("a compilation's menu has none", focus_name(app) == "Play" and "Go to artist" not in menu_names(app, "Album menu"),
           str(menu_names(app, "Album menu")))
    send(app, "Escape")

    both = f"Go to artist {DI}, {ED}"

    def pick_from_link(step, name):
        """The list asks which artist; focus stays on the link, as it does with an album's."""
        send(app, "Return")
        report(f"{step}: with two artists the list asks",
               wait_for(lambda: menu_names(app, "Go to artist") == [DI, ED], 2), str(menu_names(app, "Go to artist")))
        if focus_name(app) != name:
            keys_until(app, "Down", lambda n: n == name, 3)
        send(app, "Return")
        report("and opens the chosen one", wait_for(lambda: artist_title(app, name), 3) is not None)
        focus_becomes(app, "focus stays on the link", both)
        send(app, "alt+Left")
        report("Back shows the Library", wait_for(lambda: card(app, "Mix"), 3) is not None)

    focus_region(app, "Player")
    album_link = "Go to album Duo album"
    report("the bottom bar links the album", keys_until(app, "shift+Tab", lambda n: n == album_link, 6), repr(focus_name(app)))
    send(app, "Return")
    report("which opens it", wait_for(lambda: album_page(app, "Duo album"), 3) is not None)
    send(app, "alt+Left")
    wait_for(lambda: card(app, "Mix"), 3)
    send(app, "shift+Tab")
    focus_becomes(app, "and the artist before it", both)
    pick_from_link("the bottom bar", ED)

    if side_panel(app) is None:
        send(app, "F9")
        wait_for(lambda: side_panel(app) is not None, 2)
    focus_region(app, "Side panel")
    send(app, "ctrl+Page_Down")
    focus_becomes(app, "Now playing starts on the artist", both)
    pick_from_link("Now playing", DI)
    focus_region(app, "Side panel")
    send(app, "ctrl+Page_Up")
    send(app, "F9")

    focus_region(app, "Main area")
    send(app, "ctrl+Page_Down")
    send(app, "ctrl+Page_Down")
    wait_for(lambda: has(tab(app, "Tracks"), Atspi.StateType.SELECTED), 3)
    send(app, "Home")
    keys_until(app, "Down", lambda n: "Bo track" in n, 20)
    row = focus_name(app)
    go_to_artist(app, "Track menu")
    artist_from(app, "Go to artist on the Tracks tab", BO, row)
    box = extents(focused(app))
    # The artist's column starts a little under half way.
    xtest.move_pointer(box.x + int(box.width * 0.44) + 12, box.y + box.height // 2)
    time.sleep(0.3)
    if not has(frame(app), Atspi.StateType.ACTIVE):
        raise NotActive("a click on an artist's name")
    xtest.click_button(1)
    xtest.move_pointer(0, 0)
    artist_from(app, "a click on the artist's name in a row", BO, row)

    to_row = lambda title: (send(app, "Home"), keys_until(app, "Down", lambda n: n.startswith(title), 30))
    to_row("Bare track")
    send(app, "Menu")
    wait_for(lambda: menu_names(app, "Track menu"), 2)
    report("a track without an artist has no Go to artist",
           menu_names(app, "Track menu") == ["Add to queue", "Add to playlist", "Track info"], str(menu_names(app, "Track menu")))
    send(app, "Escape")
    def back_to_duo():
        send(app, "ctrl+Left")
        # More than 3 seconds in, the first press only restarts the track.
        if not title_becomes(app, "Duo track", 1):
            send(app, "ctrl+Left")
            title_becomes(app, "Duo track")
        wait_for(lambda: player_button(app, "Pause"), 3)
        pause_now(app)
        focus_region(app, "Main area")

    # One link going is another case than both: Slint takes the focus at another moment.
    for title, link in (("Half track", both), ("Bare track", both), ("Bare track", album_link)):
        to_row(title)
        send(app, "q")
        focus_region(app, "Player")
        report(f"focus on {link!r}", keys_until(app, "shift+Tab", lambda n: n == link, 6), repr(focus_name(app)))
        send(app, "ctrl+Right")
        title_becomes(app, title)
        report(f"{title} has no such link: focus goes to Pause",
               wait_for(lambda: focus_name(app) in ("Pause", "Play"), 2), repr(focus_name(app)))
        send(app, "shift+Tab")
        focus_becomes(app, "and keys still work", "Previous")
        back_to_duo()

    to_row("Half track")
    send(app, "q")
    focus_region(app, "Player")
    keys_until(app, "shift+Tab", lambda n: n == both, 6)
    send(app, "Return")
    focus_becomes(app, "the list asks which artist", DI)
    atspi.do_action(player_button(app, "Next"), *atspi.OPERATE_ACTIONS)
    title_becomes(app, "Half track")
    focus_becomes(app, "the link goes meanwhile: the list keeps the focus", DI)
    send(app, "Escape")
    left = wait_for(lambda: focus_landmark(app) == "Player" and focus_name(app), 2)
    report("closed, focus is still in the bottom bar", left, repr(focus_name(app)))
    send(app, "Tab")
    report("and keys work", wait_for(lambda: focus_name(app) not in (left, None), 2), repr(focus_name(app)))
    back_to_duo()
    send(app, "ctrl+Page_Up")
    send(app, "ctrl+Page_Up")
    wait_for(lambda: card(app, "Bo album"), 3)


def check_choices_kept(app):
    report("the artist page opens after a restart", open_artist(app, "One", ANA))
    report("the sort is kept", to_item(app, "Sort by: Oldest"), repr(focus_name(app)))
    to_item(app, "Play")
    report("the time span is kept", button(app, "Top tracks from: This month") is not None)
    report("Albums in order is kept", checked(find(landmark(app, "Main area"), name="Albums in order")))


def run_artist(home, env):
    """A fifth Calando, with an artist of each kind."""
    home = Path(home) / "artist"
    music = home / "music"
    (home / "calando").mkdir(parents=True)
    make_artists(home, music)
    (home / "calando" / "config.toml").write_text(f'music_folders = ["{music}"]\n')
    env = dict(env, XDG_CONFIG_HOME=str(home), XDG_DATA_HOME=str(home))
    for run in ("fill", "check", "again"):
        proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on)
        try:
            app = wait_for(lambda: own_app(proc.pid), 10)
            if app is None or not open_library(app) or not wait_for(lambda: card(app, "One"), 10):
                report("Calando started for the artist page checks", False)
                return
            wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
            if run == "check":
                check_artist_page(app, music)
                check_artist_playing(app)
                check_artist_scroll(app)
                check_artist_menus(app)
                check_artist_order(app)
                check_artist_changes(app, music, xtest.window_of(proc.pid))
                check_other_artists(app, proc.pid)
                make_duo(music)
                time.sleep(6)
                check_artists_tab(app)
                check_found_artists(app)
                check_links(app)
            elif run == "again":
                check_choices_kept(app)
                for _ in range(3):
                    if not card(app, CY):
                        back_to_library(app)
                check_self_titled(app)
                check_artist_shrinks(app, music)
            check_quit(app, proc)
        except NotActive as e:
            report(f"Calando's window lost focus before {e}; no key sent", False)
            return
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            elif proc.returncode != 0:
                report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                keep_cores(home)
        if run == "fill":
            seed_plays(home / "calando" / "library.db")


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
    second = home / "second.flac"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                    "anullsrc=r=44100:cl=stereo", "-t", "1", str(second)], check=True)
    for artist, album, colour in FILLERS:
        art = home / f"{colour}.jpg"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                        f"color=c=0x{colour}:s=300x300", "-frames:v", "1", str(art)], check=True)
        folder = music / f"{artist} - {album}"
        folder.mkdir()
        tracks = [("01 Track.flac", f"{album} track", artist, None)]
        if album == LAST:
            tracks = [("1-01 Track.flac", f"{album} track", artist, "1/2"),
                      ("2-01 Guest.flac", f"{album} guest", GUEST, "2/2")]
        for name, title, track_artist, disc in tracks:
            path = folder / name
            shutil.copy(second, path)
            f = FLAC(path)
            f["title"] = title
            f["artist"] = track_artist
            f["albumartist"] = artist
            f["album"] = album
            f["tracknumber"] = "1/1"
            if disc:
                f["discnumber"] = disc
            picture = Picture()
            picture.type = 3
            picture.mime = "image/jpeg"
            picture.data = art.read_bytes()
            f.add_picture(picture)
            f.save()


def seed_home(database):
    """Two playlists, and plays that say what they came from: the newest first are Focus, Lantern
    Bay, Copper Sky, Road trip, the test album and Zinc Hours, which was played last year."""
    db = sqlite3.connect(database)
    ids = dict(db.execute("SELECT title, id FROM tracks WHERE position IS NOT NULL"))
    lists = []
    held = (["Zinc Hours track", "Amber Road track", "Quiet Field track", "Morning Tide track"],
            ["Filler 05 track", "Filler 06 track"])
    for place, (name, titles) in enumerate(zip(("Road trip", "Focus"), held)):
        lists.append(db.execute("INSERT INTO playlist_nodes (kind, name, parent, place) "
                                "VALUES ('playlist', ?, NULL, ?)", (name, place)).lastrowid)
        for n, title in enumerate(titles):
            db.execute("INSERT INTO playlist_entries (playlist, place, track_id, added_ms) "
                       "VALUES (?, ?, ?, ?)", (lists[-1], n, ids[title], ADDED * 1000))
    now, years_ago = int(time.time() * 1000), int((time.time() - 800 * 86400) * 1000)
    for title, origin, playlist, when, times in (
            ("Filler 03 track", "automatic", None, years_ago, 9),
            ("Zinc Hours track", "album", None, years_ago, 2),
            ("Amber Road track", "chosen", None, now, 4),
            ("Sweep part 1", "album", None, now, 3),
            ("Quiet Field track", "playlist", lists[0], now, 1),
            ("Copper Sky track", "album", None, now, 1),
            ("Lantern Bay track", "album", None, now, 2),
            ("Filler 05 track", "playlist", lists[1], now, 1)):
        for _ in range(times):
            db.execute("INSERT INTO plays (track_id, played_ms, origin, playlist) "
                       "VALUES (?, ?, ?, ?)", (ids[title], when, origin, playlist))
    db.commit()
    db.close()


TILES = ["Focus, playlist, 2 tracks", "Lantern Bay, album, Iris Fox", "Copper Sky, album, Harbor Elm",
         "Road trip, playlist, 4 tracks", f"{ALBUM}, album, {ARTIST}", "Zinc Hours, album, Delta Ash"]
PLAYED = ["Filler 05", "Lantern Bay", "Copper Sky", "Quiet Field", ALBUM]
# With as many plays, the one played last comes first.
MOST = ["Amber Road", ALBUM, "Lantern Bay", "Filler 05", "Copper Sky"]


def listed_in(app, name):
    """The names of what a list of the main area holds, or none without that list."""
    area = landmark(app, "Main area")
    found = find(area, roles=LIST_ROLES, name=name) if area else None
    return [a.get_name() for a in atspi.find_all(found, roles={"list item"})] if found else None


def albums_in(app, name):
    return [n.split(",")[0] for n in listed_in(app, name) or []]


def home_shows(app):
    return find(app, name="Home, current page") is not None


def to_home(app):
    send(app, "alt+Home")
    return wait_for(lambda: home_shows(app), 3)


def home_again(app):
    """Home opened anew, from the Library, with focus on its first tile."""
    open_library(app)
    to_home(app)
    focus_region(app, "Main area")


def on_tile(name):
    return ", album, " in name or ", playlist, " in name


def read_home(app):
    """What each part of Home holds, without "playing", with focus left on the first most played
    track. Only what is scrolled into view counts as showing, so it goes down the page."""
    focus_region(app, "Main area")
    keys_until(app, "shift+Tab", on_tile, 14)
    time.sleep(0.3)
    held = [listed_in(app, n) for n in ("Quick tiles", "Recently played")]
    keys_until(app, "Down", lambda n: n.startswith("1, "), 8)
    time.sleep(0.3)
    held += [listed_in(app, n) for n in ("Recently added", "Most played albums", "Most played tracks")]
    return [[re.sub(", playing$", "", n) for n in names or []] for names in held]


def check_new_home(app):
    """A library with music and no plays yet."""
    added = wait_for(lambda: listed_in(app, "Recently added"), 5) or [""]
    report("Home without plays starts on the first album of Recently added",
           added[0] != "" and wait_for(lambda: focus_name(app) == added[0], 3), repr(focus_name(app)))
    report("only Recently added shows", len(listed_in(app, "Recently added") or []) == COLUMNS
           and not any(find(app, name=n) for n in ("Quick tiles", "Recently played",
                       "Most played albums", "Most played tracks", "Show all most played tracks")))


def check_home(app, pid):
    focus_becomes(app, "Home starts on the first quick tile", TILES[0])
    focus_region(app, "Sidebar")
    focus_becomes(app, "F6 to the sidebar: Home, the current page", "Home, current page")
    focus_region(app, "Main area")
    focus_becomes(app, "and back to the tile", TILES[0])
    report("the quick tiles, last played first", listed_in(app, "Quick tiles") == TILES,
           str(listed_in(app, "Quick tiles")))
    report("Recently played leaves out what played by itself", albums_in(app, "Recently played") == PLAYED,
           str(albums_in(app, "Recently played")))
    added, most, tracks = read_home(app)[2:]
    added, most = ([n.split(",")[0] for n in names] for names in (added, most))
    report("Most played albums of this month", most == MOST, str(most))
    report("a most played track reads rank, title, artist and length",
           tracks[:1] == ["1, Amber Road track, Echo Birch, 30 seconds"], str(tracks))
    home_again(app)
    for key, step, want in (
            ("Right", "Right: the tile beside it", TILES[1]),
            ("Down", "Down: the tile below", TILES[3]),
            ("Left", "Left: the tile before", TILES[2]),
            ("End", "End: the last tile", TILES[5]),
            ("Down", "Down from the tiles: the nearest card of Recently played", PLAYED[3]),
            ("Down", "Down: the same column of Recently added", added[3]),
            ("Right", "Right in a row", added[4]),
            ("Right", "Right at the end stays", added[4]),
            ("Down", "Down: Most played albums", MOST[4]),
            ("Home", "Home key: the row's first card", MOST[0]),
            ("Down", "Down: the first most played track", "1, Amber Road track"),
            ("Down", "Down: the second", "2, Sweep part 1"),
            ("Up", "Up: the first again", "1, Amber Road track"),
            ("Up", "Up: back to Most played albums", MOST[0]),
            ("Up", "Up: Recently added", added[0]),
            ("Up", "Up: Recently played", PLAYED[0]),
            ("Up", "Up: the nearest tile", TILES[4])):
        send(app, key)
        focus_becomes(app, step, want)
    for want in ("Show all recently played", PLAYED[0], "Show all recently added", added[0],
                 "Most played albums, time span: This month", "Show all most played albums", MOST[0],
                 "Most played tracks, time span: This month", "1, Amber Road track",
                 "Show all most played tracks"):
        send(app, "Tab")
        focus_becomes(app, f"Tab goes on to {want!r}", want)
    read, lost = atspi.lost_items(pid)
    report("screen readers can read every item of Home", not lost and read > 20, f"{read} read, lost {lost[:3]}")


def check_show_all(app):
    # Focus on the tracks' "Show all".
    send(app, "Return")
    focus_becomes(app, "Show all of the tracks opens on the first", "1, Amber Road track")
    tracks = listed_in(app, "Most played tracks") or []
    report("it lists all six, more than Home's five", len(tracks) == 6, str(tracks))
    send(app, "Up")
    focus_becomes(app, "Up from the first row: the time span", "Most played tracks, time span: This month")
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the button it came from", "Show all most played tracks")
    newest = read_home(app)[2][0].split(",")[0]
    home_again(app)
    for button_name, heading, first, count in (
            ("Show all recently played", "Recently played", PLAYED[0], 7),
            ("Show all recently added", "Recently added", newest, 20),
            ("Show all most played albums", "Most played albums", MOST[0], 6)):
        keys_until(app, "Tab", lambda n: n == button_name, 12)
        send(app, "Return")
        focus_becomes(app, f"{button_name}: focus on the first card", first)
        area = landmark(app, "Main area")
        cards = [a.get_name() for a in atspi.find_all(area, roles={"list item"})]
        # Only the cards on screen are made: of a long list there are fewer.
        report(f"{heading} in full", find(area, name=heading) is not None
               and (len(cards) == count if count < 10 else len(cards) >= 10), f"{len(cards)}: {cards[:8]}")
        send(app, "alt+Left")
        focus_becomes(app, "Back returns to its button", button_name)


def check_home_spans(app):
    home_again(app)
    keys_until(app, "Tab", lambda n: n.startswith("Most played albums, time span"), 12)
    send(app, "Return")
    focus_becomes(app, "the time span's menu opens on the current one", "This month, current")
    send(app, "Down")
    send(app, "Down")
    send(app, "Return")
    focus_becomes(app, "All time chosen, focus back on it", "Most played albums, time span: All time")
    report("Most played albums of all time", wait_for(
        lambda: albums_in(app, "Most played albums")[:2] == ["Filler 03", "Amber Road"], 3),
        str(albums_in(app, "Most played albums")))
    keys_until(app, "Down", lambda n: n.startswith("1, "), 3)
    report("the tracks keep their own time span",
           find(app, name="Most played tracks, time span: This month") is not None
           and (listed_in(app, "Most played tracks") or [""])[0].startswith("1, Amber Road"))


def check_home_opens(app):
    home_again(app)
    keys_until(app, "Tab", lambda n: n.startswith(PLAYED[0] + ","), 6)
    send(app, "Right")
    send(app, "Return")
    report("Enter on a card opens its album", wait_for(lambda: album_page(app, PLAYED[1]), 3) is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back returns to the card", PLAYED[1])
    home_again(app)
    send(app, "Return")
    report("Enter on a playlist's tile opens the playlist",
           wait_for(lambda: playlist_page(app, "Focus"), 3) is not None)
    send(app, "ctrl+l")
    to_home(app)
    report("Alt+Home works from the search field", home_shows(app), repr(focus_name(app)))
    focus_region(app, "Main area")


def check_home_menus(app):
    home_again(app)
    send(app, "Menu")
    want = ["Play", "Add to queue", "Rename", "Move to folder", "Export as .m3u", "Delete playlist"]
    report("a playlist tile has the sidebar's menu",
           wait_for(lambda: menu_names(app, "Playlist menu") == want, 2), str(menu_names(app, "Playlist menu")))
    send(app, "Escape")
    focus_becomes(app, "Escape: back on the tile", TILES[0])
    send(app, "Right")
    send(app, "Menu")
    want = ["Play", "Shuffle", "Add to queue", "Add to playlist", "Go to artist", "Album info"]
    report("an album tile has the album menu",
           wait_for(lambda: menu_names(app, "Album menu") == want, 2), str(menu_names(app, "Album menu")))
    send(app, "Escape")
    go_to_artist(app, "Album menu")
    report("Go to artist opens the page", wait_for(lambda: artist_title(app, "Iris Fox"), 3) is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back: on the tile", TILES[1])
    send(app, "ctrl+i")
    report("Ctrl+I on it opens Album info", wait_for(lambda: dialog(app, "Album info"), 3) is not None)
    send(app, "Escape")
    focus_becomes(app, "Escape returns to the tile", TILES[1])
    keys_until(app, "Tab", lambda n: n.startswith("1, Amber Road"), 14)
    send(app, "Menu")
    want = ["Add to queue", "Add to playlist", "Go to artist", "Go to album", "Track info"]
    report("a most played track has the track menu",
           wait_for(lambda: menu_names(app, "Track menu") == want, 2), str(menu_names(app, "Track menu")))
    keys_until(app, "Down", lambda n: n == "Go to album", 6)
    send(app, "Return")
    report("Go to album opens it", wait_for(lambda: album_page(app, "Amber Road"), 3) is not None)
    send(app, "alt+Left")
    focus_becomes(app, "Back: on the track", "1, Amber Road track")


def check_home_plays(app):
    # A one-second album counts as played at once: Home must not move until it is opened again.
    home_again(app)
    before = read_home(app)
    home_again(app)
    keys_until(app, "Tab", lambda n: n == "Show all recently added", 8)
    keys_until(app, "Down", lambda n: n.startswith("Filler"), 2)
    if not focus_starts(app, "Filler"):
        send(app, "Right")
    played = focus_name(app).split(",")[0]
    send(app, "shift+Return")
    report("Shift+Enter plays without opening", wait_for(lambda: window_title(app) != "Calando", 3)
           and home_shows(app), repr(window_title(app)))
    time.sleep(2.5)
    pause_now(app)
    report("focus stays on the card", focus_starts(app, played + ","), repr(focus_name(app)))
    now = read_home(app)
    report("nothing on Home moved while it is open", now == before and all(now), f"{now} was {before}")
    home_again(app)
    report("opened again, Home has the album first",
           wait_for(lambda: albums_in(app, "Recently played")[:1] == [played], 3)
           and (listed_in(app, "Quick tiles") or [""])[0].startswith(played + ", album"),
           f"{played}: {albums_in(app, 'Recently played')}")
    focus_becomes(app, "focus on the first tile, the new one", played)

    keys_until(app, "Tab", lambda n: re.match("1, ", n) is not None, 14)
    send(app, "Return")
    report("Enter on a most played track plays it", title_becomes(app, "Amber Road track"),
           repr(playing_title(app)))
    report("its row says so", wait_for(lambda: focus_name(app).endswith(", playing"), 2),
           repr(focus_name(app)))
    send(app, "F9")
    report("the queue goes on from Most played tracks", wait_for(
        lambda: "Most played tracks" in (from_heading(app) or ""), 3), repr(from_heading(app)))
    send(app, "F9")
    pause_now(app)
    report("the album's cards are marked as playing",
           any(n.startswith("Amber Road,") and n.endswith(", playing")
               for n in listed_in(app, "Most played albums")), str(listed_in(app, "Most played albums")))
    home_again(app)
    keys_until(app, "Right", lambda n: n.startswith("Road trip"), 6)
    send(app, "shift+Return")
    report("Shift+Enter on a playlist's tile plays it, and the tile says so",
           wait_for(lambda: focus_name(app) == TILES[3] + ", playing", 3) and home_shows(app),
           repr(focus_name(app)))
    pause_now(app)


def check_home_moved(app):
    """The lists changed since the page was left: focus goes with what had it, and a page opened
    anew starts on its first."""
    home_again(app)
    names = albums_in(app, "Recently played")
    first, second = names[:2]
    report("two one-second albums lead Recently played", first.startswith("Filler")
           and second.startswith("Filler"), str(names))
    keys_until(app, "Tab", lambda n: n == "Show all recently played", 6)
    send(app, "Tab")
    send(app, "Right")
    focus_becomes(app, "on the second card of Recently played", second + ",")
    send(app, "Return")
    on_page_play(app, "the second album's page")
    send(app, "Return")
    wait_for(lambda: window_title(app) != "Calando", 3)
    time.sleep(2.5)
    pause_now(app)
    send(app, "alt+Home")
    report("Home opened from there has it first", wait_for(
        lambda: albums_in(app, "Recently played")[:2] == [second, first], 3),
        str(albums_in(app, "Recently played")))
    send(app, "alt+Left")
    wait_for(lambda: album_page(app, second), 3)
    send(app, "alt+Left")
    wait_for(lambda: home_shows(app), 3)
    time.sleep(0.5)
    focus_becomes(app, "Back twice: focus is on the same album, now first", second + ",")
    send(app, "Right")
    focus_becomes(app, "beside it the other one", first + ",")

    send(app, "shift+Return")
    time.sleep(2.5)
    pause_now(app)
    report("played from Home, it stays second", albums_in(app, "Recently played")[:2] == [second, first])
    send(app, "shift+Tab")
    focus_becomes(app, "Shift+Tab: the row's button", "Show all recently played")
    send(app, "Return")
    wait_for(lambda: not home_shows(app), 3)
    time.sleep(0.5)
    focus_becomes(app, "Show all starts on the album played last", first + ",")


def check_home_changes(app, music):
    """What goes from the library or the playlists goes from Home, with focus kept."""
    home_again(app)
    keys_until(app, "Right", lambda n: n.startswith("Road trip"), 6)
    tiles = listed_in(app, "Quick tiles")
    at = next(i for i, n in enumerate(tiles) if n.startswith("Road trip"))
    after = re.sub(", playing$", "", tiles[at + 1] if at + 1 < len(tiles) else tiles[at - 1])
    send(app, "Delete")
    report("Delete on a playlist's tile asks first",
           wait_for(lambda: find(app, prefix="Delete playlist Road trip?"), 3) is not None)
    keys_until(app, "Tab", lambda n: n == "Delete playlist", 3)
    send(app, "Return")
    report("its tile goes", wait_for(lambda: not any(
        n.startswith("Road trip") for n in listed_in(app, "Quick tiles")), 3))
    focus_becomes(app, "focus goes to the tile that took its place", after)
    keys_until(app, "Tab", lambda n: n == "Show all recently added", 8)
    send(app, "Down")
    send(app, "Home")
    names = albums_in(app, "Recently added")
    gone = next(p for p in music.iterdir() if p.is_dir() and p.name.endswith(" - " + names[0])) \
        if names[0] != ALBUM else None
    if gone is None:
        send(app, "Right")
        gone = next(p for p in music.iterdir() if p.is_dir() and p.name.endswith(" - " + names[1]))
        names = names[1:]
    shutil.rmtree(gone)
    report("an album deleted on disk goes from Home", wait_for(
        lambda: names[0] not in albums_in(app, "Recently added"), 8))
    focus_becomes(app, "focus is on the card that took its place", names[1])
    first = albums_in(app, "Recently added")
    write_flac(FOLDER / "04 Sweep part 4.flac", music / "New" / "new.flac", "New track", "New One", "New album")
    # It has no cover, so the count of problems tells that it was scanned.
    report("the new album was scanned", wait_for(lambda: find(app, name="Problems, 2"), 10) is not None)
    report("an album added on disk moves nothing", albums_in(app, "Recently added") == first)
    home_again(app)
    keys_until(app, "Tab", lambda n: n == "Show all recently added", 8)
    report("it is first once Home is opened again", wait_for(
        lambda: albums_in(app, "Recently added")[:1] == ["New album"], 3), str(albums_in(app, "Recently added")))


def check_home_kept(app):
    focus_region(app, "Main area")
    keys_until(app, "Tab", lambda n: n.startswith("Most played albums, time span"), 8)
    report("the time span is kept after a restart", wait_for(
        lambda: find(app, name="Most played albums, time span: All time"), 5) is not None)


def check_old_plays(app):
    keys_until(app, "Tab", lambda n: n.startswith("Most played tracks, time span"), 14)
    report("without plays this month the part says so",
           wait_for(lambda: find(app, name="No plays this month"), 5) is not None)
    keys_until(app, "Tab", lambda n: n.startswith("Most played tracks, time span"), 14)
    send(app, "Return")
    keys_until(app, "Down", lambda n: n.startswith("All time"), 3)
    send(app, "Return")
    report("All time shows them", wait_for(lambda: listed_in(app, "Most played tracks"), 3) is not None)


def check_empty_home(app, config):
    report("without music folders Home says what to do", wait_for(
        lambda: find(app, name="Add a music folder to get started"), 5) is not None
        and find(app, prefix=f"Write it in {config}") is not None)
    send(app, "F6")
    report("keys work on the empty page", wait_for(lambda: focus_landmark(app) is not None, 2),
           repr(focus_name(app)))


def run_home(home, env):
    """A sixth Calando, with plays that say what they came from."""
    home = Path(home) / "home"
    music = home / "music"
    config = home / "calando" / "config.toml"
    config.parent.mkdir(parents=True)
    shutil.copytree(FOLDER, music)
    add_albums(music, home)
    env = dict(env, XDG_CONFIG_HOME=str(home), XDG_DATA_HOME=str(home))
    for run in ("empty", "fill", "check", "again", "old"):
        if run == "fill":
            config.write_text(f'music_folders = ["{music}"]\n')
        proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on,
                                stderr=subprocess.PIPE, text=True)
        try:
            app = wait_for(lambda: own_app(proc.pid), 10)
            shown = (lambda: button(app, "Main menu")) if run == "empty" else (lambda: listed_in(app, "Recently added"))
            if app is None or not wait_for(shown, 10):
                report("Calando started for the Home checks", False)
                return
            wait_for(lambda: has(frame(app), Atspi.StateType.ACTIVE), 5)
            if run == "empty":
                check_empty_home(app, config)
            elif run == "fill":
                wait_for(lambda: find(app, prefix="Problems, "), 10)
                check_new_home(app)
            elif run == "check":
                check_home(app, proc.pid)
                check_show_all(app)
                check_home_spans(app)
                check_home_opens(app)
                check_home_menus(app)
                check_home_plays(app)
                check_home_moved(app)
                check_home_changes(app, music)
            elif run == "again":
                check_home_kept(app)
            else:
                check_old_plays(app)
            check_quit(app, proc)
            errors = proc.stderr.read()
            report("no error in Calando's output", "Could not" not in errors and "panicked" not in errors,
                   errors[-300:])
        except NotActive as e:
            report(f"Calando's window lost focus before {e}; no key sent", False)
            return
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            elif proc.returncode != 0:
                report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                keep_cores(home)
        if run == "fill":
            seed_home(home / "calando" / "library.db")
        elif run == "again":
            db = sqlite3.connect(home / "calando" / "library.db")
            db.execute("UPDATE plays SET played_ms = ?", (int((time.time() - 800 * 86400) * 1000),))
            db.commit()
            db.close()


def caps_lock_on():
    """Keys sent with Caps Lock on arrive as capitals, so Ctrl+L is read as Ctrl+Shift+L."""
    out = subprocess.run(["xset", "q"], capture_output=True, text=True).stdout
    return "Caps Lock:   on" in out


def cores_on():
    resource.setrlimit(resource.RLIMIT_CORE, (resource.RLIM_INFINITY, resource.RLIM_INFINITY))


def exit_text(code):
    if code < 0:
        try:
            return f"killed by {signal.Signals(-code).name}"
        except ValueError:
            pass
    return f"exit code {code}"


def keep_cores(home):
    for core in Path(home).glob("core*"):
        CRASH.mkdir(parents=True, exist_ok=True)
        shutil.move(core, CRASH / core.name)
        print(f"core dump kept: {CRASH / core.name}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dump", action="store_true", help="print the AT-SPI tree after the frame checks")
    parser.add_argument("--only", choices=["queue", "playlists", "problems", "lost", "artist", "home"], help="run only these checks (the full run is the real check)")
    args = parser.parse_args()
    if caps_lock_on():
        sys.exit("Caps Lock is on: turn it off, then run the check again.")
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
                   SLINT_BACKEND="winit-software", RUST_BACKTRACE="1")
        with VirtualOutputs((SINK,)), atspi.accessibility_enabled(), xtest.closed():
            if args.only in (None, "queue"):
                proc = subprocess.Popen([str(BINARY)], env=env, cwd=home, preexec_fn=cores_on)
                try:
                    app = wait_for(lambda: own_app(proc.pid), 10)
                    if report("window registered with AT-SPI", app is not None):
                        if args.dump:
                            wait_for(lambda: card(app, ALBUM), 10)
                            atspi.dump(app)
                        if args.only == "queue":
                            run_queue_only(app, proc)
                        else:
                            run_checks(app, proc, music, broken / "broken.flac")
                finally:
                    if proc.poll() is None:
                        proc.terminate()
                        proc.wait(timeout=10)
                    elif proc.returncode != 0:
                        report("Calando kept running until Ctrl+Q", False, exit_text(proc.returncode))
                        keep_cores(home)
            if args.only in (None, "playlists"):
                run_playlists(home, env)
            if args.only in (None, "problems"):
                run_problems(home, env)
            if args.only in (None, "lost"):
                run_lost(home, env)
            if args.only in (None, "artist"):
                run_artist(home, env)
            if args.only in (None, "home"):
                run_home(home, env)

    print("ALL PASS" if atspi.all_passed() else "SOME FAILED")
    sys.exit(0 if atspi.all_passed() else 1)


if __name__ == "__main__":
    main()
