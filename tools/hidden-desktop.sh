#!/usr/bin/env bash
# Runs a command on an invisible screen with its own session bus, window manager and sound
# server, so a check does not take over the desktop or its sound:
#
#     tools/hidden-desktop.sh python3 tools/ui-check.py
#     tools/hidden-desktop.sh python3 tools/audio-check.py
#
# Needs xvfb (sudo apt install xvfb), xfwm4, PipeWire and WirePlumber. Runs outside the
# sandbox, which blocks the screen's socket.
set -u

if [ -z "${HIDDEN_DESKTOP:-}" ]; then
    [ $# -gt 0 ] || { echo "usage: tools/hidden-desktop.sh COMMAND..." >&2; exit 2; }
    command -v Xvfb >/dev/null || { echo "Xvfb is missing; run: sudo apt install xvfb" >&2; exit 2; }
    dir=$(mktemp -d)
    Xvfb -displayfd 5 -screen 0 1920x1080x24 -nolisten tcp 5>"$dir/display" 2>"$dir/xvfb.log" &
    screen=$!
    trap 'kill "$screen" 2>/dev/null; wait "$screen" 2>/dev/null; rm -rf "$dir"' EXIT
    for _ in $(seq 50); do
        [ -s "$dir/display" ] && break
        sleep 0.1
    done
    # Without a screen of its own the command would send its keys to the real desktop.
    [ -s "$dir/display" ] || { echo "Xvfb did not start:" >&2; tail -n 5 "$dir/xvfb.log" >&2; exit 2; }
    env -u WAYLAND_DISPLAY -u SESSION_MANAGER -u DBUS_SESSION_BUS_ADDRESS -u AT_SPI_BUS_ADDRESS \
        DISPLAY=":$(cat "$dir/display")" HIDDEN_DESKTOP="$dir" \
        dbus-run-session -- "$0" "$@"
    exit $?
fi

dir=$HIDDEN_DESKTOP
unset HIDDEN_DESKTOP
mkdir -p "$dir/run/pulse" "$dir/state" "$dir/config/wireplumber/wireplumber.conf.d"
chmod 700 "$dir/run" "$dir/run/pulse"
# The real sound devices stay with the real desktop.
cat >"$dir/config/wireplumber/wireplumber.conf.d/no-devices.conf" <<'EOF'
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez-midi = disabled
    monitor.v4l2 = disabled
    monitor.libcamera = disabled
  }
}
EOF
export PIPEWIRE_RUNTIME_DIR="$dir/run" PULSE_RUNTIME_PATH="$dir/run/pulse"
export PULSE_SERVER="unix:$dir/run/pulse/native"

started=()
trap 'kill "${started[@]}" 2>/dev/null; wait "${started[@]}" 2>/dev/null' EXIT
pipewire >"$dir/pipewire.log" 2>&1 &
started+=($!)
sleep 1
XDG_CONFIG_HOME="$dir/config" XDG_STATE_HOME="$dir/state" wireplumber >"$dir/wireplumber.log" 2>&1 &
started+=($!)
pipewire-pulse >"$dir/pulse.log" 2>&1 &
started+=($!)
XDG_CONFIG_HOME="$dir/config" xfwm4 --compositor=off >"$dir/xfwm4.log" 2>&1 &
started+=($!)
sleep 2
# Without a sound server of its own the command would use the real one.
pactl info >/dev/null 2>&1 || { echo "the hidden sound server did not start" >&2; exit 2; }

"$@"
