# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the MSU-MR decompression test vectors of task 290 from an independent JPEG codec.

An MSU-MR image segment of the LRPT downlink (docs/protocols/meteor-lrpt.md, LRPT-IMG-04 to
LRPT-IMG-08) is the entropy-coded data of a baseline JPEG scan of one 112 x 8 grayscale strip: 14
blocks of 8 x 8, the tables of ITU-T T.81 Annex K (K.1 luminance quantization scaled by the
quality factor, K.3 and K.5 luminance Huffman tables), no byte stuffing, no markers. libjpeg
(through Pillow) writes exactly such a scan for a 112 x 8 grayscale image with its standard
tables (`optimize=False`): this tool encodes synthetic strips with it, removes the stuffed zero
octets, checks that the tables it wrote are the ones the decoder uses, and records libjpeg's own
decoding of the file as the expected pixels.

The strips are synthetic (made here from a fixed seed), so the vectors carry no third-party data.

Usage: python make-msumr-vectors.py <output.rs>   (needs Pillow; outside the build)
Written for: Pillow 12.3.0 with libjpeg 8.0 (2026-11-25).
"""

import io
import random
import sys

from PIL import Image, features

WIDTH, HEIGHT = 112, 8

# ITU-T T.81 Annex K, in zig-zag order as a DQT segment carries them; checked against libjpeg below.
K1_ZIGZAG = [
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37,
    29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81, 87,
    95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99,
]


def scaled_table(quality):
    """The libjpeg quality scaling (jcparam.c), as the decoder implements it (LRPT-IMG-07)."""
    scale = 5000 // quality if quality < 50 else 200 - 2 * quality
    return [min(255, max(1, (q * scale + 50) // 100)) for q in K1_ZIGZAG]


def segments(data):
    """(marker, body) of each segment up to SOS, then ('scan', entropy-coded data)."""
    out, at = [], 2
    while True:
        assert data[at] == 0xFF
        marker = data[at + 1]
        length = (data[at + 2] << 8) | data[at + 3]
        body = data[at + 4:at + 2 + length]
        out.append((marker, body))
        at += 2 + length
        if marker == 0xDA:
            end = data.index(b"\xff\xd9", at)
            out.append(("scan", data[at:end]))
            return out


def unstuff(scan):
    """Removes the zero octet libjpeg stuffs after every 0xFF; refuses any other marker."""
    out, i = bytearray(), 0
    while i < len(scan):
        out.append(scan[i])
        if scan[i] == 0xFF:
            assert scan[i + 1] == 0x00, "marker inside the scan"
            i += 1
        i += 1
    return bytes(out)


def strips():
    rnd = random.Random(290)
    yield "flat", [128] * (WIDTH * HEIGHT)
    yield "gradient", [min(255, (x * 255) // (WIDTH - 1) + y) for y in range(HEIGHT) for x in range(WIDTH)]
    yield "checker", [255 if ((x // 2) + (y // 2)) % 2 else 0 for y in range(HEIGHT) for x in range(WIDTH)]
    yield "edges", [0 if (x // 7) % 3 == 0 else 255 if (x // 7) % 3 == 1 else 40 + 4 * y for y in range(HEIGHT) for x in range(WIDTH)]
    yield "noise", [rnd.randrange(256) for _ in range(WIDTH * HEIGHT)]
    yield "clouds", [max(0, min(255, 90 + int(60 * ((x * 7 + y * 13) % 37) / 37) + rnd.randrange(-20, 21))) for y in range(HEIGHT) for x in range(WIDTH)]


CASES = [("flat", 79), ("gradient", 50), ("gradient", 90), ("checker", 79), ("checker", 100), ("edges", 85),
         ("noise", 71), ("noise", 100), ("clouds", 79), ("clouds", 25)]


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    by_name = dict(strips())
    rows = []
    for name, quality in CASES:
        image = Image.new("L", (WIDTH, HEIGHT))
        image.putdata(by_name[name])
        buffer = io.BytesIO()
        image.save(buffer, "JPEG", quality=quality, optimize=False, subsampling=0)
        data = buffer.getvalue()
        parts = segments(data)
        dqt = [body for marker, body in parts if marker == 0xDB]
        assert len(dqt) == 1 and list(dqt[0][1:65]) == scaled_table(quality), f"table of q{quality}"
        assert not any(marker == 0xDD for marker, _ in parts), "restart interval"
        scan = unstuff(dict((m, b) for m, b in parts if m == "scan")["scan"])
        decoded = list(Image.open(io.BytesIO(data)).tobytes())
        assert len(decoded) == WIDTH * HEIGHT
        rows.append((f"{name}_q{quality}", quality, scan, decoded))
    with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as out:
        out.write("// SPDX-License-Identifier: GPL-3.0-or-later\n\n")
        out.write("//! MSU-MR decompression vectors written by `tests/data/meteor-lrpt/tools/make-msumr-vectors.py`\n")
        out.write(f"//! (Pillow {features.version('pil')}, libjpeg {features.version('jpg')}): synthetic 112 x 8 strips\n")
        out.write("//! encoded and decoded by libjpeg with the T.81 Annex K tables. Do not edit by hand.\n\n")
        out.write("#![allow(dead_code)]\n\n")
        out.write("/// One segment: its quality factor, its compressed data and libjpeg's decoding (112 x 8, rows).\n")
        out.write("pub struct Vector {\n    pub name: &'static str,\n    pub quality: u8,\n    pub data: &'static [u8],\n    pub pixels: &'static [u8],\n}\n\n")
        out.write("pub const VECTORS: &[Vector] = &[\n")
        for name, quality, scan, decoded in rows:
            out.write(f"    Vector {{\n        name: \"{name}\",\n        quality: {quality},\n")
            out.write("        data: &[" + ", ".join(str(b) for b in scan) + "],\n")
            out.write("        pixels: &[" + ", ".join(str(p) for p in decoded) + "],\n    },\n")
        out.write("];\n")
    print(f"{len(rows)} vectors written to {sys.argv[1]}")


if __name__ == "__main__":
    main()
