#!/usr/bin/env python3
"""Measure a toolkit spike: startup, memory and CPU (criteria 4, 9, 10, 12 in
docs/exploration.md).

Starts the spike with SPIKE_AUTOSCROLL=1, presses Play over AT-SPI so the seek
bar ticks, samples PSS and CPU once a second while the whole grid scrolls, then
for 60 s idle. Run outside the sandbox (needs the X display and session D-Bus).

    python3 tools/toolkit-measure.py [--spike gtk|slint] [--renderer default,cairo|winit-software] [--idle 60]
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SPIKES = {
    "gtk": {
        "binary": ROOT / "spikes/toolkit/target/release/spike-gtk",
        "renderer_env": "GSK_RENDERER",
    },
    "slint": {
        "binary": ROOT / "spikes/toolkit/target/release/spike-slint",
        "renderer_env": "SLINT_BACKEND",
    },
}
TICK = os.sysconf("SC_CLK_TCK")


def sample(pid):
    rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    pss = int(next(l.split()[1] for l in rollup.splitlines() if l.startswith("Pss:"))) / 1024
    return pss, (int(stat[11]) + int(stat[12])) / TICK


def own_app(pid):
    """The AT-SPI application of this process, so another open copy is never touched."""
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    return None


def window_shown(pid):
    app = own_app(pid)
    if app is None:
        return False
    for i in range(app.get_child_count()):
        frame = app.get_child_at_index(i)
        if frame is not None and frame.get_state_set().contains(Atspi.StateType.SHOWING):
            return True
    return False


def press_play(pid, timeout=10):
    end = time.time() + timeout
    while time.time() < end:
        app = own_app(pid)
        if app is not None:
            stack = [app]
            while stack:
                a = stack.pop()
                if a.get_role_name() in ("button", "push button") and a.get_name() == "Play":
                    act = a.get_action_iface()
                    return bool(act) and act.do_action(0)
                stack.extend(a.get_child_at_index(j) for j in range(a.get_child_count()))
        time.sleep(0.2)
    return False


def run(spike, renderer, idle_seconds, log_dir):
    cfg = SPIKES[spike]
    env = dict(os.environ, SPIKE_AUTOSCROLL="1")
    env.pop(cfg["renderer_env"], None)
    if renderer != "default":
        env[cfg["renderer_env"]] = renderer
    log_path = log_dir / f"{spike}-{renderer}.log"
    log = open(log_path, "w")
    start = time.monotonic()
    proc = subprocess.Popen([str(cfg["binary"])], cwd=cfg["binary"].parent.parent.parent,
                            env=env, stdout=log, stderr=subprocess.STDOUT)
    result = {"spike": spike, "renderer": renderer}
    try:
        while not window_shown(proc.pid):
            if proc.poll() is not None or time.monotonic() - start > 30:
                result["error"] = "window never appeared"
                return result
            time.sleep(0.02)
        result["startup_s"] = round(time.monotonic() - start, 2)
        result["play_pressed"] = press_play(proc.pid)

        pss_all, scroll_cpu, idle_pss, idle_cpu = [], [], [], []
        last = None
        phase = "scroll"
        scroll_start = time.monotonic()
        idle_left = idle_seconds
        while idle_left > 0:
            time.sleep(1)
            if proc.poll() is not None:
                result["error"] = "spike exited"
                break
            pss, used = sample(proc.pid)
            now = time.monotonic()
            pss_all.append(pss)
            if last:
                cpu = 100 * (used - last[0]) / (now - last[1])
                (scroll_cpu if phase == "scroll" else idle_cpu).append(cpu)
            last = (used, now)
            if phase == "scroll":
                if "autoscroll done" in log_path.read_text(errors="replace"):
                    phase = "idle"
                    result["scroll_s"] = round(now - scroll_start, 1)
                elif now - scroll_start > 300:
                    result["error"] = "autoscroll did not finish in 300 s"
                    break
            else:
                idle_pss.append(pss)
                idle_left -= 1

        steady = idle_pss[len(idle_pss) // 2:]
        result.update({
            "pss_peak_mb": round(max(pss_all), 1) if pss_all else None,
            "pss_after_scroll_steady_mb": round(statistics.median(steady), 1) if steady else None,
            "cpu_scroll_avg": round(statistics.mean(scroll_cpu), 1) if scroll_cpu else None,
            "cpu_idle_avg": round(statistics.mean(idle_cpu), 2) if idle_cpu else None,
            "cpu_idle_max": round(max(idle_cpu), 1) if idle_cpu else None,
            "idle_s": len(idle_pss),
        })
        return result
    finally:
        proc.terminate()
        try:
            proc.wait(5)
        except subprocess.TimeoutExpired:
            proc.kill()
        log.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--spike", default="gtk", choices=SPIKES)
    parser.add_argument("--renderer", default="default,cairo")
    parser.add_argument("--idle", type=int, default=60)
    parser.add_argument("--logs", default=os.environ.get("TMPDIR", "/tmp"))
    args = parser.parse_args()
    results = []
    for r in args.renderer.split(","):
        res = run(args.spike, r, args.idle, Path(args.logs))
        print(json.dumps(res, ensure_ascii=False), flush=True)
        results.append(res)
    return 1 if any("error" in r for r in results) else 0


if __name__ == "__main__":
    sys.exit(main())
