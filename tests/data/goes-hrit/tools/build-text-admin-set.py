#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the reference set goes19-hrit-text-admin (task 210) from a capture of capture-text-watch.sh.

Usage (Linux, Goestools built outside the repository):

    build-text-admin-set.py <capture dir> <goesproc binary> <set dir>

<capture dir> is the unpacked archive of capture-text-watch.sh (vcdu/*.raw, lrit/*.lrit,
goesproc-text.conf). Writes into <set dir>:

- external/vcdu-capture.raw: the VCDU files joined in name order;
- input/vcdu-vc0.raw: the VCDUs of virtual channel 0 (administrative text);
- input/lrit/<name>.lrit: the non-EMWIN text files goeslrit assembled;
- expected/goesproc/<name>.txt: what goesproc's text handler (origin "other") writes for each.

goesproc's text handler takes the time of a GOES-R text file from its annotation
("<prefix>_<yyddd>_<HHMMSS>.lrit"); an annotation without it, like the administrative message of
2026-11-14, makes goesproc skip the file. To obtain goesproc's output anyway, a copy of the file
with the annotation "ADMIN_00001_000000.lrit" (header length corrected, data field unchanged) is
given to goesproc (the time it parses only names its output folder); the copy itself is not kept. Prints the SHA-256 and size of every file written.
Standard library only.
"""

import hashlib
import os
import subprocess
import sys
import tempfile

VCDU = 892


def records(f):
    hl = int.from_bytes(f[4:8], "big")
    p = 0
    while p < hl:
        t = f[p]
        n = int.from_bytes(f[p + 1:p + 3], "big")
        yield t, f[p:p + n]
        p += n


def with_annotation(f, name):
    out = b""
    for t, rec in records(f):
        if t == 4:
            n = name.encode("ascii")
            rec = bytes([4]) + (3 + len(n)).to_bytes(2, "big") + n
        out += rec
    hl = int.from_bytes(f[4:8], "big")
    out = out[:4] + len(out).to_bytes(4, "big") + out[8:]
    return out + f[hl:]


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as o:
        o.write(data)
    print(f"{hashlib.sha256(data).hexdigest()}  {len(data):>10}  {path}")


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    cap, goesproc, out = sys.argv[1:]
    vdir = os.path.join(cap, "vcdu")
    raw = b"".join(open(os.path.join(vdir, n), "rb").read() for n in sorted(os.listdir(vdir)))
    assert len(raw) % VCDU == 0
    write(os.path.join(out, "external", "vcdu-capture.raw"), raw)
    vc0 = b"".join(raw[i:i + VCDU] for i in range(0, len(raw), VCDU) if raw[i + 1] & 0x3F == 0)
    write(os.path.join(out, "input", "vcdu-vc0.raw"), vc0)
    ldir = os.path.join(cap, "lrit")
    for name in sorted(os.listdir(ldir)):
        f = open(os.path.join(ldir, name), "rb").read()
        write(os.path.join(out, "input", "lrit", name), f)
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "in"))
            open(os.path.join(tmp, "in", "ADMIN_00001_000000.lrit"), "wb").write(
                with_annotation(f, "ADMIN_00001_000000.lrit"))
            subprocess.run([goesproc, "-c", os.path.join(cap, "goesproc-text.conf"), "-m", "lrit",
                            os.path.join(tmp, "in")], cwd=tmp, check=True)
            written = [os.path.join(d, n) for d, _, ns in os.walk(os.path.join(tmp, "text")) for n in ns]
            assert len(written) == 1, written
            stem = name[:-5] if name.endswith(".lrit") else name
            write(os.path.join(out, "expected", "goesproc", stem + ".txt"),
                  open(written[0], "rb").read())


if __name__ == "__main__":
    main()
