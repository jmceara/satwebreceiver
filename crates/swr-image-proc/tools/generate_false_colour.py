# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the false colour data files of src/false_colour.rs (task 105).

    python tools/generate_false_colour.py <directory with the downloaded PNGs> data

Sources (credits in docs/protocols/goes-imagery-enhancements.md and THIRD-PARTY-NOTICES.md):

* wxstar_goes16_lut.png, wxstar_goes16_ch02_curve.png: Goestools share/wxstar (wx-star.com).
* wxstar_lut_sat20.png: wx-star_false-color repository, "False-Color-LUT_sat20".
* usradioguycustomlut.png, usradioguy_ch02_curve.png: usradioguy.com (version 2.8, 2022-06).

A table is a 256 x 256 image, row = channel 02 after the curve, column = channel 13; it is written as
196 608 octets of RGB (the alpha channel, always 255, is dropped as Goestools drops it). A curve is
256 octets. The SHA-256 of every source is printed so the files can be checked.
"""
import hashlib
import sys
from pathlib import Path

from PIL import Image

TABLES = {
    "wxstar": "wxstar_goes16_lut.png",
    "wxstar_sat20": "wxstar_lut_sat20.png",
    "usradioguy": "usradioguycustomlut.png",
}
CURVES = {
    "wxstar": "wxstar_goes16_ch02_curve.png",
    "usradioguy": "usradioguy_ch02_curve.png",
}


def main(source: Path, out: Path) -> None:
    out.mkdir(exist_ok=True)
    for name, file in TABLES.items():
        image = Image.open(source / file)
        assert image.size == (256, 256), file
        alpha = image.getchannel("A") if image.mode == "RGBA" else None
        assert alpha is None or alpha.getextrema() == (255, 255), file
        (out / f"table_{name}.rgb").write_bytes(image.convert("RGB").tobytes())
        print(name, hashlib.sha256((source / file).read_bytes()).hexdigest())
    strip = Image.open(source / "abi_split_difference.png").convert("RGB")  # SatDump resources/lut/cal, GPL-3.0
    (out / "strip_split_difference.rgb").write_bytes(
        bytes(v for x in range(256) for v in strip.getpixel((x, 0)))
    )
    print("split", hashlib.sha256((source / "abi_split_difference.png").read_bytes()).hexdigest())
    for name, file in CURVES.items():
        image = Image.open(source / file)
        assert image.size == (256, 1) and image.mode == "L", file
        (out / f"curve_{name}.bin").write_bytes(image.tobytes())
        print(name, hashlib.sha256((source / file).read_bytes()).hexdigest())


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
