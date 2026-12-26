#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs the timing-sensitive suites again and again while every core is busy (task 435).

One busy process per core, started and stopped here. Then `cargo test -p swr-api` and `-p swr-image`
`--runs` times each, and the whole vitest suite once. Prints the failures by name and exits non-zero
when a run fails. The method is described in docs/development/testing.md.
"""

import argparse
import multiprocessing
import os
import re
import shutil
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FAILED = re.compile(r"^(?:test (\S+) \.\.\. FAILED|\s*(?:×|FAIL)\s+(.+?)(?: \d+ms)?)\s*$", re.M)


def spin() -> None:
    while True:
        pass


def failures(output: str) -> list[str]:
    return sorted({a or b for a, b in FAILED.findall(output)})


def run(name: str, command: list[str], cwd: str) -> bool:
    started = time.monotonic()
    done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace", check=False)
    output = done.stdout + done.stderr
    passed = done.returncode == 0
    print(f"{name}: {'passed' if passed else 'FAILED'} in {time.monotonic() - started:.0f} s", flush=True)
    for test in failures(output):
        print(f"  {test}", flush=True)
    if not passed:
        # The whole output of a failed run is kept: the names alone do not say why.
        kept = os.path.join(ROOT, "target", "load-failures")
        os.makedirs(kept, exist_ok=True)
        with open(os.path.join(kept, f"{name.replace(' ', '-')}.log"), "w", encoding="utf-8") as file:
            file.write(output)
    if not passed and not failures(output):
        print(output[-2000:], flush=True)
    return passed


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--runs", type=int, default=10, help="runs of each Rust suite")
    parser.add_argument("--load", type=int, default=os.cpu_count() or 1, help="busy processes (at most one per core)")
    options = parser.parse_args()
    cargo, npx = shutil.which("cargo"), shutil.which("npx")
    if cargo is None or npx is None:
        print("cargo and npx are needed", file=sys.stderr)
        return 2
    # Built before the load starts: the load is for the tests, not for the compiler.
    build = [cargo, "test", "--locked", "-p", "swr-api", "-p", "swr-image", "--no-run"]
    if subprocess.run(build, cwd=ROOT, check=False).returncode != 0:
        return 2
    busy = [multiprocessing.Process(target=spin, daemon=True) for _ in range(min(max(options.load, 0), os.cpu_count() or 1))]
    passed = True
    try:
        for process in busy:
            process.start()
        print(f"{len(busy)} busy processes, {options.runs} runs of each Rust suite", flush=True)
        for number in range(1, options.runs + 1):
            for crate in ("swr-api", "swr-image"):
                passed &= run(f"{crate} run {number}", [cargo, "test", "--locked", "--no-fail-fast", "-p", crate], ROOT)
        passed &= run("vitest", [npx, "vitest", "run"], os.path.join(ROOT, "frontend"))
    finally:
        for process in busy:
            if process.is_alive():
                process.kill()
                process.join()
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
