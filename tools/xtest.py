"""Keys, mouse buttons and window size for the UI checks, through X11 and XTest (ctypes).

AT-SPI cannot send mouse buttons 8 and 9, and XTest key presses go through the
same path as a real keyboard. Callers must check that Calando's window is the
active one before every key, so nothing is typed into another window. Every
key and button pressed here is released again, even when a step fails.
"""

import contextlib
import ctypes
from ctypes import POINTER, byref, c_char_p, c_int, c_long, c_uint, c_ulong, c_void_p
import time

_x11 = ctypes.CDLL("libX11.so.6")
_xtst = ctypes.CDLL("libXtst.so.6")

_x11.XOpenDisplay.restype = c_void_p
_x11.XOpenDisplay.argtypes = [c_char_p]
_x11.XStringToKeysym.restype = c_ulong
_x11.XStringToKeysym.argtypes = [c_char_p]
_x11.XKeysymToKeycode.restype = ctypes.c_ubyte
_x11.XKeysymToKeycode.argtypes = [c_void_p, c_ulong]
_x11.XkbKeycodeToKeysym.restype = c_ulong
_x11.XkbKeycodeToKeysym.argtypes = [c_void_p, ctypes.c_ubyte, c_uint, c_uint]
_x11.XFlush.argtypes = [c_void_p]
_x11.XSync.argtypes = [c_void_p, c_int]
_x11.XDefaultRootWindow.restype = c_ulong
_x11.XDefaultRootWindow.argtypes = [c_void_p]
_x11.XInternAtom.restype = c_ulong
_x11.XInternAtom.argtypes = [c_void_p, c_char_p, c_int]
_x11.XQueryTree.argtypes = [c_void_p, c_ulong, POINTER(c_ulong), POINTER(c_ulong),
                            POINTER(POINTER(c_ulong)), POINTER(c_uint)]
_x11.XGetWindowProperty.argtypes = [c_void_p, c_ulong, c_ulong, c_long, c_long, c_int, c_ulong,
                                    POINTER(c_ulong), POINTER(c_int), POINTER(c_ulong),
                                    POINTER(c_ulong), POINTER(ctypes.c_void_p)]
_x11.XFree.argtypes = [c_void_p]
_x11.XResizeWindow.argtypes = [c_void_p, c_ulong, c_uint, c_uint]
_xtst.XTestFakeKeyEvent.argtypes = [c_void_p, c_uint, c_int, c_ulong]
_xtst.XTestFakeButtonEvent.argtypes = [c_void_p, c_uint, c_int, c_ulong]
_xtst.XTestFakeMotionEvent.argtypes = [c_void_p, c_int, c_int, c_int, c_ulong]

_display = None

MODIFIERS = {"ctrl": "Control_L", "alt": "Alt_L", "shift": "Shift_L"}


def display():
    global _display
    if _display is None:
        _display = _x11.XOpenDisplay(None)
        if not _display:
            raise RuntimeError("cannot open the X display")
    return _display


def _keycode(name):
    d = display()
    keysym = _x11.XStringToKeysym(name.encode())
    if not keysym:
        raise ValueError(f"unknown key {name!r}")
    code = _x11.XKeysymToKeycode(d, keysym)
    if not code:
        raise ValueError(f"key {name!r} is not on this keyboard layout")
    # On many layouts a key such as "/" sits on the shifted level.
    needs_shift = _x11.XkbKeycodeToKeysym(d, code, 0, 0) != keysym
    return code, needs_shift


def key(combo):
    """Press and release a combination such as "F6", "shift+F6", "ctrl+l", "slash"."""
    *mods, name = combo.split("+")
    code, needs_shift = _keycode(name)
    held = [_keycode(MODIFIERS[m])[0] for m in mods]
    if needs_shift and "shift" not in mods:
        held.append(_keycode("Shift_L")[0])
    d = display()
    pressed = []
    try:
        for m in held:
            _xtst.XTestFakeKeyEvent(d, m, 1, 0)
            pressed.append(m)
        _xtst.XTestFakeKeyEvent(d, code, 1, 0)
        pressed.append(code)
    finally:
        for c in reversed(pressed):
            _xtst.XTestFakeKeyEvent(d, c, 0, 0)
        _x11.XFlush(d)


def move_pointer(x, y):
    d = display()
    _xtst.XTestFakeMotionEvent(d, -1, int(x), int(y), 0)
    _x11.XFlush(d)


def click_button(button):
    d = display()
    try:
        _xtst.XTestFakeButtonEvent(d, button, 1, 0)
    finally:
        _xtst.XTestFakeButtonEvent(d, button, 0, 0)
        _x11.XFlush(d)


def drag(button, start, end, steps=8, pause=0.03):
    """Presses at `start`, moves to `end` in steps and releases there; released even on failure."""
    d = display()
    (x0, y0), (x1, y1) = start, end
    move_pointer(x0, y0)
    time.sleep(pause)
    try:
        _xtst.XTestFakeButtonEvent(d, button, 1, 0)
        _x11.XFlush(d)
        for i in range(1, steps + 1):
            time.sleep(pause)
            move_pointer(x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps)
        time.sleep(pause)
    finally:
        _xtst.XTestFakeButtonEvent(d, button, 0, 0)
        _x11.XFlush(d)


def _children(window):
    root, parent = c_ulong(), c_ulong()
    kids, count = POINTER(c_ulong)(), c_uint()
    if not _x11.XQueryTree(display(), window, byref(root), byref(parent), byref(kids), byref(count)):
        return []
    found = [kids[i] for i in range(count.value)]
    if kids:
        _x11.XFree(kids)
    return found


def _pid_of(window, atom):
    kind, fmt, n, left = c_ulong(), c_int(), c_ulong(), c_ulong()
    data = c_void_p()
    status = _x11.XGetWindowProperty(display(), window, atom, 0, 1, 0, 0, byref(kind), byref(fmt),
                                     byref(n), byref(left), byref(data))
    if status != 0 or not data.value:
        return None
    try:
        return ctypes.cast(data, POINTER(c_ulong))[0] if n.value else None
    finally:
        _x11.XFree(data)


def window_of(pid):
    """The X window whose _NET_WM_PID is pid, or None."""
    atom = _x11.XInternAtom(display(), b"_NET_WM_PID", 1)
    if not atom:
        return None
    todo = [_x11.XDefaultRootWindow(display())]
    while todo:
        w = todo.pop()
        if _pid_of(w, atom) == pid:
            return w
        todo.extend(_children(w))
    return None


def resize(window, width, height):
    d = display()
    _x11.XResizeWindow(d, window, width, height)
    _x11.XSync(d, 0)


@contextlib.contextmanager
def closed():
    """Close the display at the end, so the X server forgets this client."""
    global _display
    try:
        yield
    finally:
        if _display is not None:
            _x11.XCloseDisplay.argtypes = [c_void_p]
            _x11.XCloseDisplay(_display)
            _display = None
