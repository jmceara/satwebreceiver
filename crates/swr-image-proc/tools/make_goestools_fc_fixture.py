# SPDX-License-Identifier: GPL-3.0-or-later
"""Cuts tests/fixtures/goestools_fc_crops.bin from one real GOES-19 mesoscale scan processed by Goestools.

    python tools/make_goestools_fc_fixture.py <samples/goes19/m1> > tests/fixtures/goestools_fc_crops.bin

The three JPEG files of one scan (2026-11-13 23:07:25 UTC, region M1) are the owner's Goestools output:
`ch02` (2000 x 2000), `ch13` (500 x 500) and `fc`, the false colour made with the wx-star table and curve
(2000 x 2000). Three windows of 64 x 64 pixels of `ch02` and `fc` and the matching 16 x 16 window of
`ch13` are written one after the other: 4 096 + 256 + 12 288 octets each (gray, gray, RGB).
Windows are chosen where the false colour has the most variety, away from the map lines.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

WINDOWS = [(1000, 1000), (400, 1200), (1500, 300)]
SIDE = 64


def main(root: Path) -> None:
    ch02 = np.array(Image.open(next((root / "ch02").glob("*/*.jpg"))).convert("L"))
    ch13 = np.array(Image.open(next((root / "ch13").glob("*/*.jpg"))).convert("L"))
    fc = np.array(Image.open(next((root / "fc").glob("*/*.jpg"))).convert("RGB"))
    out = sys.stdout.buffer
    for x, y in WINDOWS:
        out.write(ch02[y : y + SIDE, x : x + SIDE].tobytes())
        out.write(ch13[y // 4 : y // 4 + SIDE // 4, x // 4 : x // 4 + SIDE // 4].tobytes())
        out.write(fc[y : y + SIDE, x : x + SIDE].tobytes())


if __name__ == "__main__":
    main(Path(sys.argv[1]))
