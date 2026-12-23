#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Independent reading of the HimawariCast reference sets (task 368), Python standard library only.

Usage: python -I inspect-fazzt.py <himawaricast folder>

Prints what the manifests expect: the datagrams, the announced files, the bzip2 stream that lies whole
inside the content datagrams, and the size and SHA-256 of every decompressed image segment.
Field positions: docs/protocols/himawaricast.md, rows HC-FZ.
"""
import bz2
import hashlib
import pathlib
import sys

PART = 1411


def datagrams(path):
    data = path.read_bytes()
    at = 0
    while at < len(data):
        length = int.from_bytes(data[at + 2:at + 4], "little")
        yield data[at:at + length]
        at += length


def number(data, at, size):
    return int.from_bytes(data[at:at + size], "little")


root = pathlib.Path(sys.argv[1])
packets = root / "himawaricast-fazzt-2020-07-06" / "input"

info = list(datagrams(packets / "file_info_packets.bin"))
files = {}
for d in info:
    files.setdefault(d[4:8], d)
print("information datagrams", len(info), "files", len(files))
for d in files.values():
    end = d.index(0, 84)
    length = number(d, end + 56, 8)
    print(d[84:end].decode(), "octets", length, "parts sent", number(d, 72, 4), "parts needed", -(-length // PART))

content = list(datagrams(packets / "file_content_packets.bin"))
numbers = [number(d, 8, 4) for d in content]
print("content datagrams", len(content), "file", content[0][4:8][::-1].hex(), "parts", numbers[0], "to", numbers[-1],
      "contiguous", numbers == list(range(numbers[0], numbers[-1] + 1)))
data = b"".join(d[16:] for d in content)
at = data.find(b"BZh91AY&SY")
stream = bz2.BZ2Decompressor()
out = stream.decompress(data[at:])
print("whole stream at", at, "consumed", len(data) - at - len(stream.unused_data), "octets", len(out),
      hashlib.sha256(out).hexdigest())

for path in sorted((root / "himawaricast-hrit-segments-2020-09-20" / "input").glob("*.bz2")):
    out = bz2.decompress(path.read_bytes())
    print(path.name, "octets", len(out), hashlib.sha256(out).hexdigest())
