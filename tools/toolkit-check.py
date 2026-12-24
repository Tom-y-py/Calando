#!/usr/bin/env python3
"""AT-SPI check for the toolkit spikes (hard rules 1 and 2 in docs/exploration.md).

Start a spike first, then run this outside the sandbox (it needs the session
D-Bus). Keys are only sent when the spike window is active and the target has
focus, so nothing is typed into another window.

    python3 tools/toolkit-check.py [--app spike-gtk] [--dump]
"""

import argparse
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

COMPILATION = "Best of the 80s"
JAPANESE = "夜明けの交差点"
ARABIC = "أغاني الصحراء البعيدة"
LONG = (
    "The Extraordinarily Long and Winding Title of an Album That Never Seems to End,"
    " Volume Two (Deluxe Remastered Anniversary Edition)"
)
TRACK_TITLE = "Don't Look Back (Forget the Rain)"

results = []


def report(step, ok, detail=""):
    results.append(ok)
    print(f"{'PASS' if ok else 'FAIL'}  {step}" + (f"  ({detail})" if detail else ""))


def states(a):
    return a.get_state_set()


def showing(a):
    return states(a).contains(Atspi.StateType.SHOWING)


def walk(a, depth=0):
    yield a, depth
    for i in range(a.get_child_count()):
        child = a.get_child_at_index(i)
        if child is not None:
            yield from walk(child, depth + 1)


def find_all(root, roles=None, name=None, prefix=None, desc=None):
    found = []
    for a, _ in walk(root):
        if not showing(a) and a.get_role() != Atspi.Role.APPLICATION:
            continue
        if roles and a.get_role_name() not in roles:
            continue
        n = a.get_name() or ""
        if name is not None and n != name:
            continue
        if prefix is not None and not n.startswith(prefix):
            continue
        if desc is not None and (a.get_description() or "") != desc:
            continue
        found.append(a)
    return found


def find(root, **kw):
    hits = find_all(root, **kw)
    return hits[0] if hits else None


def find_operable(root, **kw):
    """Among items with this name, prefer one with an action (a row may hold a button)."""
    hits = find_all(root, **kw)
    operable = [h for h in hits if {"activate", "click", "default", "press"} & set(actions(h))]
    return (operable or hits or [None])[0]


def wait_for(fn, timeout=3.0):
    end = time.time() + timeout
    while time.time() < end:
        value = fn()
        if value:
            return value
        time.sleep(0.1)
    return fn()


def actions(a):
    act = a.get_action_iface()
    if not act:
        return {}
    return {Atspi.Action.get_action_name(act, i): i for i in range(act.get_n_actions())}


def do_action(a, *names):
    acts = actions(a)
    for n in names:
        if n in acts:
            return a.get_action_iface().do_action(acts[n])
    return False


def frame_of(app):
    return find(app, roles={"frame"})


def press_enter_on(app, target):
    """Move focus to target, then send Enter only if it is safe."""
    if not states(target).contains(Atspi.StateType.FOCUSED):
        try:
            moved = do_action(target, "listitem.scroll-to") or target.grab_focus()
        except gi.repository.GLib.GError:
            moved = False
        if not moved:
            return "no action, and focus cannot be moved to it"
        if not wait_for(lambda: states(target).contains(Atspi.StateType.FOCUSED)):
            return "it did not take focus"
    frame = frame_of(app)
    if not frame or not states(frame).contains(Atspi.StateType.ACTIVE):
        return "spike window is not the active window; no key sent"
    Atspi.generate_keyboard_event(0xFF0D, None, Atspi.KeySynthType.SYM)
    return None


def operate(app, target):
    """Activate an item: its own action if it has one, else focus and Enter."""
    if do_action(target, "activate", "click", "default", "press"):
        return None, "action"
    err = press_enter_on(app, target)
    return err, "focus and Enter"


def label_text(a):
    text = a.get_text_iface()
    if text:
        return Atspi.Text.get_text(text, 0, -1)
    return a.get_name() or ""


def dump(app):
    for a, d in walk(app):
        acts = list(actions(a))
        st = [s.value_nick for s in states(a).get_states()
              if s.value_nick in ("focusable", "focused", "selected", "checked", "pressed", "active")]
        print("  " * d + f"{a.get_role_name()} {a.get_name()!r} desc={a.get_description()!r} {acts} {st}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--app", default="spike-gtk")
    parser.add_argument("--dump", action="store_true")
    args = parser.parse_args()

    desktop = Atspi.get_desktop(0)
    apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
    app = next((a for a in apps if a and a.get_name() == args.app), None)
    if app is None:
        print(f"FAIL  find app {args.app!r}; running: {[a.get_name() for a in apps if a]}")
        return 1
    if args.dump:
        dump(app)
        return 0

    report("Japanese name read as real characters", find(app, prefix=JAPANESE) is not None)
    report("Arabic name read", find(app, prefix=ARABIC) is not None)
    report("very long title read in full", find(app, name=LONG) is not None)

    card = find_operable(app, prefix=COMPILATION + ",")
    if card is None:
        report("find album card by name", False, f"no item named {COMPILATION!r}...")
        return 1
    report("find album card by name", True, f"role {card.get_role_name()}")
    err, how = operate(app, card)
    opened = not err and wait_for(lambda: find(app, prefix="Disc 1"))
    report("open album card", bool(opened), err or how)
    if not opened:
        return 1

    row = wait_for(lambda: find_operable(app, prefix=f"1 {TRACK_TITLE}"))
    if row is None:
        report("find track row by name", False)
        return 1
    report("find track row by name", True, f"role {row.get_role_name()}")
    err, how = operate(app, row)
    title = lambda: find(app, desc="Now playing title")  # noqa: E731
    started = not err and wait_for(lambda: title() and label_text(title()) == TRACK_TITLE)
    report("start track row", bool(started), err or how)

    pause = find(app, roles={"button", "push button"}, name="Pause")
    if pause is None:
        report("Play/Pause", False, "no Pause button while playing")
    else:
        do_action(pause, "click", "activate", "press", "default")
        flipped = wait_for(lambda: find(app, roles={"button", "push button"}, name="Play"))
        report("Play/Pause", bool(flipped), "Pause became Play" if flipped else "name did not change")

    t = title()
    report("read bottom-bar track title", bool(t) and label_text(t) == TRACK_TITLE,
           repr(label_text(t)) if t else "no label")

    back = find(app, roles={"button", "push button"}, name="Back")
    if back is None:
        report("Back", False, "no Back button")
    else:
        do_action(back, "click", "activate", "press", "default")
        returned = wait_for(lambda: find(app, prefix=COMPILATION + ",") and not find(app, prefix="Disc 1"))
        report("Back returns to grid with the card in view", bool(returned))

    failed = results.count(False)
    print(f"\n{len(results) - failed}/{len(results)} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
