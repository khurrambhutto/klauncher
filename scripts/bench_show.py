#!/usr/bin/env python3
"""Measure how long the running launcher takes to show its window.

Starts the given executable as the primary process with debug timing logs,
then repeatedly runs `--toggle` the way a desktop shortcut does. For each
show it reports:

  client   time from spawning `--toggle` until the primary received it
  open     time inside the primary to create the window
  frame    time inside the primary until the first frame was drawn
  next     time inside the primary until the compositor asked for the
           following frame, a proxy for the first frame reaching the screen
  total    time from spawning `--toggle` until `next`

Quit any running launcher first. The window appears and hides on screen.
"""

import argparse
import os
import re
import statistics
import subprocess
import sys
import tempfile
import time

RECEIVED = re.compile(r"command received, unix_us=(\d+)")
OPEN = re.compile(r"show timing: open_window ([\d.]+)(ms|µs|s)")
FRAME = re.compile(
    r"show timing: first frame ([\d.]+)(ms|µs|s), next frame ([\d.]+)(ms|µs|s), unix_us=(\d+)"
)
SCALE = {"s": 1000.0, "ms": 1.0, "µs": 0.001}


def ms(value, unit):
    return float(value) * SCALE[unit]


def wait_for(log, pattern, offset, timeout=30.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        with open(log, encoding="utf-8", errors="replace") as handle:
            handle.seek(offset)
            text = handle.read()
        match = pattern.search(text)
        if match:
            return match, offset + match.end()
        time.sleep(0.005)
    raise TimeoutError(f"Timed out waiting for {pattern.pattern}")


def run(binary, *args):
    subprocess.run([binary, *args], check=True, stdout=subprocess.DEVNULL)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("binary")
    parser.add_argument("--runs", type=int, default=10)
    parser.add_argument("--client", help="executable used for --toggle (default: binary)")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    client = os.path.abspath(options.client) if options.client else binary

    if subprocess.run([binary, "--status"], capture_output=True).returncode == 0:
        sys.exit("A launcher is already running; quit it first")

    log = tempfile.NamedTemporaryFile(prefix="launcher-bench-", suffix=".log", delete=False).name
    env = dict(os.environ, RUST_LOG="warn,raycast_linux=debug")
    with open(log, "w") as output:
        started = time.time_ns() // 1000
        primary = subprocess.Popen([binary, "--toggle"], env=env, stderr=output, stdout=output)
    try:
        frame, offset = wait_for(log, FRAME, 0, timeout=30)
        cold = (int(frame[5]) - started) / 1000
        time.sleep(0.3)
        run(client, "--toggle")
        _, offset = wait_for(log, RECEIVED, offset)
        time.sleep(0.3)

        rows = []
        for _ in range(options.runs):
            started = time.time_ns() // 1000
            run(client, "--toggle")
            received, offset = wait_for(log, RECEIVED, offset)
            opened, offset = wait_for(log, OPEN, offset)
            frame, offset = wait_for(log, FRAME, offset)
            rows.append(
                {
                    "client": (int(received[1]) - started) / 1000,
                    "open": ms(*opened.groups()),
                    "frame": ms(frame[1], frame[2]),
                    "next": ms(frame[3], frame[4]),
                    "total": (int(frame[5]) - started) / 1000,
                }
            )
            time.sleep(0.3)
            run(client, "--toggle")
            _, offset = wait_for(log, RECEIVED, offset)
            time.sleep(0.3)

        print(f"{binary}: first show after process start {cold:.1f} ms")
        print(f"{'':8}{'median':>9}{'min':>9}{'max':>9}  (ms, {len(rows)} shows)")
        for key in ("client", "open", "frame", "next", "total"):
            values = [row[key] for row in rows]
            print(
                f"{key:8}{statistics.median(values):9.1f}{min(values):9.1f}{max(values):9.1f}"
            )
    finally:
        subprocess.run([binary, "--quit"], capture_output=True)
        try:
            primary.wait(timeout=5)
        except subprocess.TimeoutExpired:
            primary.kill()
        if sys.exc_info()[0] is None:
            os.unlink(log)
        else:
            print(f"Log kept at {log}", file=sys.stderr)


if __name__ == "__main__":
    main()
