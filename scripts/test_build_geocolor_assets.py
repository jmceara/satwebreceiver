#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests of build-geocolor-assets.py on small files made here: nothing is downloaded.

    python scripts/test_build_geocolor_assets.py

Needs numpy and Pillow, as the script does.
"""
import hashlib
import importlib.util
import io
import struct
import tempfile
import unittest
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image

SPEC = importlib.util.spec_from_file_location(
    "assets", Path(__file__).with_name("build-geocolor-assets.py")
)
assets = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(assets)

#: A country of 90 x 60 degrees with a lake in it, and a neighbour that shares its east border.
COUNTRIES = [
    [
        [(-90, 30), (0, 30), (0, -30), (-90, -30), (-90, 30)],
        [(-60, 10), (-60, -10), (-40, -10), (-40, 10), (-60, 10)],
    ],
    [[(0, 30), (45, 30), (45, -30), (0, -30), (0, 30)]],
]


def shapefile(countries):
    out = bytearray(100)
    out[0:4] = struct.pack(">i", 9994)
    out[32:36] = struct.pack("<i", 5)
    for number, rings in enumerate(countries, 1):
        starts, points = [], []
        for ring in rings:
            starts.append(len(points))
            points += ring
        record = struct.pack("<i4dii", 5, 0, 0, 0, 0, len(rings), len(points))
        record += struct.pack(f"<{len(starts)}i", *starts)
        record += b"".join(struct.pack("<2d", *p) for p in points)
        out += struct.pack(">ii", number, len(record) // 2) + record
    return bytes(out)


def decode_mask(data):
    width, height = struct.unpack("<II", data[8:16])
    rows, at = [], 16
    for _ in range(height):
        row, land = [], 0
        while len(row) < width:
            run = shift = 0
            while True:
                byte = data[at]
                at += 1
                run |= (byte & 0x7F) << shift
                shift += 7
                if byte < 0x80:
                    break
            row += [land] * run
            land ^= 1
        rows.append(row)
    assert at == len(data)
    return np.array(rows, bool)


class Assets(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.source = Path(self.folder.name) / "source"
        self.source.mkdir()
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr(assets.LAND_NAME + ".shp", shapefile(COUNTRIES))
        files = [(assets.LAND_NAME + ".zip", archive.getvalue())]
        for month in range(1, 13):
            # Land green, brighter each month; the sea of the source is a strong blue.
            pixels = np.zeros((180, 360, 3), np.uint8)
            pixels[:] = (0, 0, 255)
            pixels[60:120, 90:225] = (40, 100 + 10 * month, 20)
            data = io.BytesIO()
            Image.fromarray(pixels).save(data, "PNG")
            files.append((f"month{month:02}", data.getvalue()))
        self.sources = []
        for name, data in files:
            (self.source / name).write_bytes(data)
            # An address that fails if anything asks for it.
            url = "http://invalid.invalid/" + name
            self.sources.append((name, url, hashlib.sha256(data).hexdigest()))

    def build(self, name="out"):
        target = Path(self.folder.name) / name
        listing = assets.build(
            self.source, target, False, self.sources, mask_size=(720, 360), tint_size=(90, 45)
        )
        return target, listing

    def test_it_builds_offline_and_twice_the_same(self):
        target, first = self.build()
        _, second = self.build("again")
        self.assertEqual(first, second)
        self.assertEqual(len(first), 13)
        for name, size, digest in first:
            data = (target / name).read_bytes()
            self.assertEqual((len(data), hashlib.sha256(data).hexdigest()), (size, digest))

    def test_the_mask_has_the_countries_without_a_seam_and_without_the_lake(self):
        target, _ = self.build()
        mask = decode_mask((target / "land_mask.swrmask").read_bytes())
        expected = np.zeros((360, 720), bool)
        expected[120:240, 180:450] = True
        expected[160:200, 240:280] = False
        np.testing.assert_array_equal(mask, expected)

    def test_a_coast_has_the_colour_of_the_land_and_the_open_sea_is_grey(self):
        target, _ = self.build()
        july = np.asarray(Image.open(target / "tint_07.jpg")).astype(int)
        self.assertEqual(july.shape, (45, 90, 3))
        # The middle of the land, and the first cell of sea outside its west coast.
        for y, x in ((26, 45), (26, 21)):
            np.testing.assert_allclose(july[y, x], (40, 170, 20), atol=12)
        np.testing.assert_allclose(july[3, 3], (128, 128, 128), atol=4)

    def test_a_tampered_or_missing_source_is_refused_and_nothing_is_written(self):
        path = self.source / "month05"
        good = path.read_bytes()
        path.write_bytes(good[:-1] + bytes([good[-1] ^ 1]))
        with self.assertRaisesRegex(assets.SourceError, "month05 is refused: SHA-256"):
            self.build()
        path.unlink()
        with self.assertRaisesRegex(assets.SourceError, "month05 is missing"):
            self.build()
        self.assertFalse((Path(self.folder.name) / "out").exists())


if __name__ == "__main__":
    unittest.main()
