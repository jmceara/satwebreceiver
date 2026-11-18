# SPDX-License-Identifier: GPL-3.0-or-later
"""Cuts the fixture of tests/goestools_ch13.rs out of two Goestools outputs of the same scan.

    python tools/make_goestools_fixture.py <GOES..._CH13_....jpg> <GOES..._CH13_enhanced_....jpg> \
        > tests/fixtures/goestools_ch13_crops.bin

The first file is the plain channel 13 image of `goesproc`, the second the `ch13_enhanced` image of the
same scan (both written by the project owner's Goestools station, GOES-19 full disk of
2026-11-11 23:30 UTC). Three 128 x 128 windows that hold both warm land and sea and cold cloud tops are
stored: first the grey counts as the JPEG of the plain image has them, then the RGB colours of the
enhanced image. Layout, little endian: the number of crops (u32); for each crop its width and height
(u32 each), width x height grey octets, width x height x 3 colour octets.
"""
import struct
import sys

import numpy as np
from PIL import Image

WINDOWS = [(1536, 4992), (2048, 128), (3200, 2560)]
SIDE = 128


def main(plain: str, enhanced: str) -> None:
    grey = np.array(Image.open(plain).convert("L"))
    colour = np.array(Image.open(enhanced).convert("RGB"))
    out = bytearray(struct.pack("<I", len(WINDOWS)))
    for x, y in WINDOWS:
        out += struct.pack("<II", SIDE, SIDE)
        out += grey[y : y + SIDE, x : x + SIDE].tobytes()
        out += colour[y : y + SIDE, x : x + SIDE].tobytes()
    sys.stdout.buffer.write(bytes(out))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
