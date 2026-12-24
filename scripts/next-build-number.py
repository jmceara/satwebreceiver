#!/usr/bin/env python3
"""Allocate the next build number from the persistent per-user counter and print it (task 436).

The counter is the same file `crates/app/build.rs` increments on every local build, so numbers never
repeat and never go backwards, whatever the working tree (archive folders, WSL folders) is.

    python scripts/next-build-number.py            # allocate and print the next number
    python scripts/next-build-number.py --peek     # print the last allocated number, change nothing
    export SWR_BUILD_NUMBER=$(python scripts/next-build-number.py)

Counter file: `SWR_BUILD_COUNTER_FILE`, else `%LOCALAPPDATA%\\SatWebReceiver\\build-number` on Windows,
else `$XDG_DATA_HOME` or `~/.local/share` + `/SatWebReceiver/build-number`. A new counter starts above
max(1000, the number of the previous per-checkout `.build/build-number`).
"""
import argparse
import os
import sys
import time
from pathlib import Path

FLOOR = 1000


def counter_path(env=None, windows=None):
    env = os.environ if env is None else env
    windows = (os.name == "nt") if windows is None else windows
    explicit = env.get("SWR_BUILD_COUNTER_FILE", "").strip()
    if explicit:
        return Path(explicit)
    if windows:
        base = env.get("LOCALAPPDATA", "").strip()
        if not base:
            raise SystemExit("error: LOCALAPPDATA is not set; set SWR_BUILD_COUNTER_FILE")
        return Path(base) / "SatWebReceiver" / "build-number"
    base = env.get("XDG_DATA_HOME", "").strip()
    if base:
        return Path(base) / "SatWebReceiver" / "build-number"
    home = env.get("HOME", "").strip()
    if not home:
        raise SystemExit("error: HOME is not set; set SWR_BUILD_COUNTER_FILE")
    return Path(home) / ".local" / "share" / "SatWebReceiver" / "build-number"


def legacy_floor(root):
    try:
        return int((root / ".build" / "build-number").read_text().strip())
    except (OSError, ValueError):
        return 0


def _lock(handle):
    if os.name == "nt":
        import msvcrt

        # One byte at offset 0 overlaps the whole-file lock that `build.rs` takes (std File::lock).
        for _ in range(600):
            try:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                return
            except OSError:
                time.sleep(0.1)
        raise SystemExit("error: the build counter stayed locked for 60 s")
    import fcntl

    fcntl.flock(handle.fileno(), fcntl.LOCK_EX)


def _unlock(handle):
    if os.name == "nt":
        import msvcrt

        handle.seek(0)
        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def allocate(path, floor=0, peek=False):
    """Return the next number (or the last one with `peek`), persisting it under an exclusive lock."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a+b") as handle:
        _lock(handle)
        try:
            handle.seek(0)
            text = handle.read().decode("ascii", "replace").strip()
            last = int(text) if text else max(FLOOR, floor)
            if peek:
                return last
            value = last + 1
            handle.seek(0)
            handle.truncate(0)
            handle.write(str(value).encode("ascii"))
            handle.flush()
            os.fsync(handle.fileno())
            return value
        finally:
            _unlock(handle)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--peek", action="store_true", help="print the last number without allocating")
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parent.parent
    try:
        print(allocate(counter_path(), legacy_floor(root), args.peek))
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
