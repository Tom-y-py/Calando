#!/usr/bin/env python3
"""UI check for Calando's window, through AT-SPI, with keys and mouse buttons sent by XTest.

Starts target/release/calando with a temporary config whose music folders are
test-data/sounds/gapless/flac (four 30 s tracks, "Sweep part 1" to "4", artist
"Calando Test") and a temporary folder holding one broken file, so the last scan
has a failed file and the status strip stays. Sound goes to a silent PipeWire
output. Keys are sent only while Calando's window is the active one.

Step 4.3 checks: landmarks and their F6 order, Back and Forward with no history,
the Space rule, the search field keys, the window title, the narrow sidebar, the
main menu and Ctrl+Q. Step 1.5 checks are kept: a row plays, Pause/Play, Next.

Sizes are checked in pixels at a scale factor of 1.

Run outside the sandbox (session D-Bus, X display, PipeWire). Build first:
cargo build --release -p calando-desktop

    python3 tools/ui-check.py [--dump]
"""

import argparse
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atspi  # noqa: E402
import xtest  # noqa: E402
from atspi import Atspi, find, operate, report, states, wait_for  # noqa: E402
from audio import SINK, VirtualOutputs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "release" / "calando"
FOLDER = ROOT / "test-data" / "sounds" / "gapless" / "flac"
PLAYING = "Playing: "
ARTIST = "Calando Test"
BUTTON = {"button", "push button"}
LANDMARKS = ("Top bar", "Sidebar", "Main area", "Status", "Player")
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
    label = find(app, prefix=PLAYING)
    return label.get_name()[len(PLAYING):] if label else None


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
    for name in LANDMARKS:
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


def check_regions(app):
    first = wait_for(lambda: (focus_name(app) or "").startswith("Sweep part 1,"), 10)
    report("starting focus on the first track row", first, repr(focus_name(app)))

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

    send(app, "Down")
    send(app, "Down")
    third = wait_for(lambda: (focus_name(app) or "").startswith("Sweep part 3,"), 2)
    for _ in order:
        send(app, "F6")
    back_on_third = wait_for(lambda: (focus_name(app) or "").startswith("Sweep part 3,"), 2)
    report("F6 round trip returns to the row that had focus", third and back_on_third,
           repr(focus_name(app)))


def check_playing(app):
    row = wait_for(lambda: find(app, roles={"list item"}, prefix="Sweep part 2,")
                   or find(app, roles=BUTTON, prefix="Sweep part 2,"), 15)
    if not report("track row found by name", row is not None):
        return False
    error, how = operate(app, row)
    if not report("track row started", error is None, error or how):
        return False
    report("playing title shows the track", title_becomes(app, "Sweep part 2"),
           f"title is {playing_title(app)!r}")
    expected = f"Sweep part 2 - {ARTIST} - Calando"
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
        report("Next changes the title to the next track", title_becomes(app, "Sweep part 3"),
               f"title is {playing_title(app)!r}")
        expected = f"Sweep part 3 - {ARTIST} - Calando"
        report("window title follows Next", wait_for(lambda: window_title(app) == expected),
               repr(window_title(app)))
    return True


def check_space(app):
    # Playing Sweep part 3 here.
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
    moved = title_becomes(app, "Sweep part 4")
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


def check_menu(app, proc):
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
    send(app, "ctrl+q")
    try:
        code = proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        code = None
    report("Ctrl+Q quits", code == 0, f"exit code {code}")


def run_checks(app, proc):
    check_frame(app)
    window = xtest.window_of(proc.pid)
    report("X window found", window is not None)
    f = frame(app)
    report("Calando's window is active (keys are sent only then)",
           wait_for(lambda: has(f, Atspi.StateType.ACTIVE), 5))
    try:
        check_regions(app)
        if check_playing(app):
            check_space(app)
        check_search_keys(app)
        check_no_history(app)
        if window is not None:
            check_narrow(app, window)
        check_menu(app, proc)
    except NotActive as e:
        report(f"Calando's window lost focus before {e}; no key sent", False)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dump", action="store_true", help="print the AT-SPI tree after the frame checks")
    args = parser.parse_args()
    for path, hint in ((BINARY, "cargo build --release -p calando-desktop"),
                       (FOLDER, "python3 tools/make-test-sounds.py")):
        if not path.exists():
            sys.exit(f"{path} is missing; run: {hint}")

    with tempfile.TemporaryDirectory() as home:
        broken = Path(home) / "broken"
        broken.mkdir()
        (broken / "broken.flac").write_bytes(b"not audio " * 400)
        (Path(home) / "calando").mkdir()
        (Path(home) / "calando" / "config.toml").write_text(
            f'music_folders = ["{FOLDER}", "{broken}"]\n')
        env = dict(os.environ, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home,
                   SLINT_BACKEND="winit-software")
        with VirtualOutputs((SINK,)), atspi.accessibility_enabled(), xtest.closed():
            proc = subprocess.Popen([str(BINARY)], env=env)
            try:
                app = wait_for(lambda: own_app(proc.pid), 10)
                if report("window registered with AT-SPI", app is not None):
                    if args.dump:
                        wait_for(lambda: find(app, prefix="Sweep part 1,"), 10)
                        atspi.dump(app)
                    run_checks(app, proc)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=10)

    print("ALL PASS" if atspi.all_passed() else "SOME FAILED")
    sys.exit(0 if atspi.all_passed() else 1)


if __name__ == "__main__":
    main()
