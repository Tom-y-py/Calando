"""Shared helpers for Calando's desktop UI checks through AT-SPI.

Taken from tools/toolkit-check.py. Run UI checks outside the sandbox: they need
the session D-Bus. Keys are only sent when the app window is active and the
target has focus, so nothing is typed into another window.
"""

import contextlib
import subprocess
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib  # noqa: E402

OPERATE_ACTIONS = ("activate", "click", "default", "press")

results = []


def report(step, ok, detail=""):
    results.append(ok)
    print(f"{'PASS' if ok else 'FAIL'}  {step}" + (f"  ({detail})" if detail else ""))
    return ok


def all_passed():
    return bool(results) and all(results)


def _a11y_status(*args):
    out = subprocess.run(
        ["gdbus", "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
         "--method", *args],
        check=True, capture_output=True, text=True).stdout
    return out


def _get_enabled():
    return "true" in _a11y_status("org.freedesktop.DBus.Properties.Get", "org.a11y.Status", "IsEnabled")


def _set_enabled(value):
    _a11y_status("org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled",
                 "<true>" if value else "<false>")


@contextlib.contextmanager
def accessibility_enabled():
    """Turn on the desktop accessibility flag for the block, then put it back.

    Slint (through AccessKit) shows up in AT-SPI only while this flag is true,
    as it is when a screen reader runs. Start the app inside the block.
    """
    before = _get_enabled()
    if not before:
        _set_enabled(True)
    try:
        yield
    finally:
        if not before:
            _set_enabled(False)


def find_app(name, timeout=5.0):
    def lookup():
        desktop = Atspi.get_desktop(0)
        apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
        return next((a for a in apps if a and a.get_name() == name), None)
    return wait_for(lookup, timeout)


def states(a):
    return a.get_state_set()


def showing(a):
    return states(a).contains(Atspi.StateType.SHOWING)


def walk(a, depth=0):
    yield a, depth
    try:
        count = a.get_child_count()
    except GLib.Error:
        return
    for i in range(count):
        try:
            child = a.get_child_at_index(i)
        except GLib.Error:
            continue
        if child is not None:
            yield from walk(child, depth + 1)


def find_all(root, roles=None, name=None, prefix=None, desc=None):
    found = []
    if root is None:
        return found
    for a, _ in walk(root):
        try:
            if not showing(a) and a.get_role() != Atspi.Role.APPLICATION:
                continue
            role = a.get_role_name()
            n = a.get_name() or ""
        except GLib.Error:
            # Gone while the tree is read, as when a list is made again.
            continue
        if roles and role not in roles:
            continue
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
    operable = [h for h in hits if set(OPERATE_ACTIONS) & set(actions(h))]
    return (operable or hits or [None])[0]


def _a11y_bus():
    session = Gio.bus_get_sync(Gio.BusType.SESSION)
    address = session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress",
                                None, None, Gio.DBusCallFlags.NONE, 5000).unpack()[0]
    return Gio.DBusConnection.new_for_address_sync(
        address, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT
        | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)


def lost_items(pid):
    """What the app lists for screen readers but does not know when asked for: (how many objects
    were read, the names above each lost one). Asks over D-Bus itself, as Atspi keeps copies of
    objects, and find_all skips the ones it cannot read."""
    bus = _a11y_bus()
    accessible = "org.a11y.atspi.Accessible"

    def call(name, path, interface, method, args=None):
        return bus.call_sync(name, path, interface, method, args, None,
                             Gio.DBusCallFlags.NONE, 5000).unpack()

    def pid_of(name):
        return call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                    "GetConnectionUnixProcessID", GLib.Variant("(s)", (name,)))[0]

    apps = call("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root", accessible, "GetChildren")[0]
    stack = [(name, path, "") for name, path in apps if pid_of(name) == pid]
    read, lost = 0, []
    while stack:
        name, path, above = stack.pop()
        try:
            label = call(name, path, "org.freedesktop.DBus.Properties", "Get",
                         GLib.Variant("(ss)", (accessible, "Name")))[0]
            children = call(name, path, accessible, "GetChildren")[0]
        except GLib.Error as e:
            if Gio.DBusError.get_remote_error(e) != "org.freedesktop.DBus.Error.UnknownObject":
                raise
            lost.append(above)
            continue
        read += 1
        stack += [(n, p, f"{above} > {label}") for n, p in children]
    bus.close_sync()
    return read, lost


def wait_for(fn, timeout=3.0):
    """Asks fn until it gives a true value. An object that goes while fn reads the tree, as when
    a list is made again, counts as not yet."""
    end = time.time() + timeout
    while time.time() < end:
        try:
            value = fn()
        except GLib.Error:
            value = None
        if value:
            return value
        time.sleep(0.1)
    try:
        return fn()
    except GLib.Error:
        return None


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
    """Move focus to target, then send Enter only if it is safe. Returns an error or None."""
    if not states(target).contains(Atspi.StateType.FOCUSED):
        try:
            moved = do_action(target, "listitem.scroll-to") or target.grab_focus()
        except GLib.GError:
            moved = False
        if not moved:
            return "no action, and focus cannot be moved to it"
        if not wait_for(lambda: states(target).contains(Atspi.StateType.FOCUSED)):
            return "it did not take focus"
    frame = frame_of(app)
    if not frame or not states(frame).contains(Atspi.StateType.ACTIVE):
        return "app window is not the active window; no key sent"
    Atspi.generate_keyboard_event(0xFF0D, None, Atspi.KeySynthType.SYM)
    return None


def operate(app, target):
    """Activate an item: its own action if it has one, else focus and Enter."""
    if do_action(target, *OPERATE_ACTIONS):
        return None, "action"
    return press_enter_on(app, target), "focus and Enter"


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
