#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the land mask and the monthly land tints of the GeoColor composites (task 381).

    python scripts/build-geocolor-assets.py SOURCE_DIR OUT_DIR [--download]

SOURCE_DIR holds the thirteen source files named in SOURCES. With --download the ones that are missing
are fetched from their official address first; without it nothing touches the network. Every file is
checked against its SHA-256 before it is read, and one that differs is refused. The program itself
never downloads anything: the results are committed and built into the binary.

Sources, both public domain:

* NASA Blue Marble Next Generation, monthly, plain (no topography, no bathymetry), 5400 x 2700:
  Reto Stockli, NASA Earth Observatory;
* Natural Earth 1:50 000 000, countries with the lakes cut out, version 5.1.1.

Results, both on a plate carree (equirectangular) grid of the whole Earth, longitude -180 at the left
edge and latitude 90 at the top edge. They are projected on the disk of a satellite when an image is
made, with the navigation of that image, so one set serves every satellite:

* land_mask.swrmask: 14400 x 7200 cells (0.025 degree), one bit each. Little-endian:
  8 octets "SWRMSK1\\0", u32 width, u32 height, then per row the lengths of its alternating runs,
  sea first, as varints that add up to the width;
* tint_01.jpg to tint_12.jpg: the land colour of each month, 2700 x 1350. The sea is not in them: next
  to a coast it has the colour of the nearest land (so a coast is not tinted with sea water) and it is
  flat grey elsewhere.

Needs Python 3 with numpy and Pillow. The result is deterministic for one version of the two; the
versions used are printed.
"""
import hashlib
import io
import struct
import sys
import urllib.request
import zipfile
from pathlib import Path

import numpy as np

MASK_SIZE = (14400, 7200)
TINT_SIZE = (2700, 1350)
JPEG_QUALITY = 80
#: Cells of sea next to a coast that take the colour of the nearest land.
COAST_CELLS = 6
MAGIC = b"SWRMSK1\x00"

MONTHS = [
    "january", "february", "march", "april", "may", "june",
    "july", "august", "september", "october", "november", "december",
]
BLUE_MARBLE_URL = "https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bmng-base/"
BLUE_MARBLE_SHA256 = [
    "99f5faad74efe985fbf1714c8be7296ca9999759a1215b65f99b7f1df278dde5",
    "252444b224c7dc10289616fb5e3cd85c3738fca9ddbdc267775cd22a748bbfbe",
    "0d9967be048b5e2ba62195dd610042c9e0926b4eb9d1e9ae53dbf20eaadd9228",
    "8db8d5e545b31cde0e4e5dfa46cb116bf485243a0200c2d6e4b04b4e6937f669",
    "d9a8dfc0a3e54775c3a4aeb547c729f710bb588d82d4602252d7cd7bf43a38ef",
    "dc059529b8ed1cfcdd59747a7c3f259c93c1322bf88ca1ec8bab1dd71fcc57f5",
    "f55226d46d27e05511f2118dc6aa24f5dbf9b6b2cddc87cc6e0e7dd067c00b11",
    "2048023ccc62250c677c0f4b03d4362f997b130eb0154a6cad00aa1b27c390b9",
    "ed72e87674861f72e2a6e5df52f0cc6bf3df1edd9b862664cf18ac423e2e9e0e",
    "ccfd9b7a5e5ee601e1466556716bba50ea418f3a8e068ab0194ae0425815b1b0",
    "d63de0bb4274a7d9df08d2f69eeffc849d0f7aca157c4401f9bd2e41af63b178",
    "3d38a8ecaceb1cdb51ced7f831e9ac18d261950049616feff6892efcae0dcc26",
]
LAND_NAME = "ne_50m_admin_0_countries_lakes"

#: (file name, address, SHA-256) of every source: the land first, then the months in order.
SOURCES = [
    (
        LAND_NAME + ".zip",
        "https://naciscdn.org/naturalearth/50m/cultural/" + LAND_NAME + ".zip",
        "ae7b7424af667f980e730dbcdc6bc776398e04904a616b0c0dd33558c06be13d",
    )
] + [
    (
        f"world.2004{n:02}.3x5400x2700.jpg",
        f"{BLUE_MARBLE_URL}{month}/world.2004{n:02}.3x5400x2700.jpg",
        digest,
    )
    for n, (month, digest) in enumerate(zip(MONTHS, BLUE_MARBLE_SHA256), 1)
]


class SourceError(Exception):
    """A source file is missing or is not the file it should be."""


def read_source(directory, source, download):
    """The octets of a source file, checked; fetched first when it is missing and `download` is set."""
    name, url, digest = source
    path = Path(directory) / name
    if path.is_file():
        data = path.read_bytes()
    elif download:
        with urllib.request.urlopen(url, timeout=120) as answer:
            data = answer.read()
    else:
        raise SourceError(f"{name} is missing in {directory}: fetch it from {url} or use --download")
    actual = hashlib.sha256(data).hexdigest()
    if actual != digest:
        raise SourceError(f"{name} is refused: SHA-256 {actual}, expected {digest}")
    if not path.is_file():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    return data


def read_countries(archive):
    """The polygons of the shapefile inside the zip: per country a list of rings (n x 2, degrees)."""
    with zipfile.ZipFile(io.BytesIO(archive)) as z:
        name = next(n for n in z.namelist() if n.endswith(LAND_NAME + ".shp"))
        data = z.read(name)
    if struct.unpack(">i", data[:4])[0] != 9994 or struct.unpack("<i", data[32:36])[0] != 5:
        raise SourceError("the land file is not a shapefile of polygons")
    countries, pos = [], 100
    while pos < len(data):
        size = struct.unpack(">i", data[pos + 4:pos + 8])[0] * 2
        record = data[pos + 8:pos + 8 + size]
        pos += 8 + size
        if struct.unpack("<i", record[:4])[0] != 5:
            continue
        parts, count = struct.unpack("<ii", record[36:44])
        starts = list(struct.unpack(f"<{parts}i", record[44:44 + 4 * parts])) + [count]
        points = np.frombuffer(record, "<f8", 2 * count, 44 + 4 * parts).reshape(count, 2)
        countries.append([points[a:b] for a, b in zip(starts, starts[1:])])
    return countries


def rasterize(countries, size):
    """The land as a boolean array: a cell is land when its centre is inside a country.

    Each country is filled by the even-odd rule (a lake is a ring inside another one) and the
    countries are joined, so a border shared by two of them leaves no gap."""
    width, height = size
    mask = np.zeros((height, width), bool)
    for rings in countries:
        flips = {}
        for ring in rings:
            x = (ring[:, 0] + 180.0) / 360.0 * width - 0.5
            y = (90.0 - ring[:, 1]) / 180.0 * height - 0.5
            for x0, y0, x1, y1 in zip(x, y, x[1:], y[1:]):
                if y0 > y1:
                    x0, y0, x1, y1 = x1, y1, x0, y0
                # Rows whose centre is in [y0, y1): an end shared by two edges counts once.
                for row in range(max(int(np.ceil(y0)), 0), min(int(np.ceil(y1)), height)):
                    at = x0 + (row - y0) / (y1 - y0) * (x1 - x0)
                    flips.setdefault(row, []).append(at)
        for row, crossings in flips.items():
            crossings.sort()
            for a, b in zip(crossings[::2], crossings[1::2]):
                mask[row, max(int(np.ceil(a)), 0):max(int(np.ceil(b)), 0)] = True
    return mask


def varint(value):
    out = bytearray()
    while value > 0x7F:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def encode_mask(mask):
    """The mask in the format of the module documentation."""
    height, width = mask.shape
    out = bytearray(MAGIC + struct.pack("<II", width, height))
    for row in mask:
        edges = np.flatnonzero(np.diff(row.astype(np.int8), prepend=0)).tolist()
        previous = 0
        for edge in edges + [width]:
            out += varint(edge - previous)
            previous = edge
    return bytes(out)


def box(array, size):
    """`array` reduced to `size` by the mean of whole blocks."""
    width, height = size
    ky, kx = array.shape[0] // height, array.shape[1] // width
    if array.shape[:2] != (height * ky, width * kx):
        raise SourceError("the size of a source is not a multiple of the size of the result")
    blocks = array.reshape(height, ky, width, kx, *array.shape[2:])
    return blocks.mean(axis=(1, 3), dtype=np.float64)


def tint(month, solid, size):
    """The land colour of a month at `size`: the mean of the land (`solid`, 1 or 0) of each cell, spread
    over the coast."""
    total = box(solid, size)
    colour = box(month * solid[..., None], size)
    known = total > 0
    colour[known] /= total[known][:, None]
    for _ in range(COAST_CELLS):
        total = np.zeros(known.shape)
        spread = np.zeros(colour.shape)
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                # Rolling over the left and right edges is right: they are the same meridian. The poles
                # are not neighbours of each other.
                near = np.roll(known, (dy, dx), (0, 1))
                if dy:
                    near[0 if dy > 0 else -1] = False
                total += near
                spread += np.roll(colour, (dy, dx), (0, 1)) * near[..., None]
        new = ~known & (total > 0)
        colour[new] = spread[new] / total[new][:, None]
        known |= new
    colour[~known] = 128.0
    return np.rint(colour).clip(0, 255).astype(np.uint8)


def build(source, target, download=False, sources=None, mask_size=MASK_SIZE, tint_size=TINT_SIZE):
    """Checks every source, then writes the thirteen results; returns their (name, size, SHA-256)."""
    from PIL import Image

    files = [read_source(source, item, download) for item in (sources or SOURCES)]
    target = Path(target)
    target.mkdir(parents=True, exist_ok=True)
    countries = read_countries(files[0])
    results = [("land_mask.swrmask", encode_mask(rasterize(countries, mask_size)))]
    solid = None
    for n, data in enumerate(files[1:], 1):
        month = np.asarray(Image.open(io.BytesIO(data)).convert("RGB"), np.float64)
        size = month.shape[1::-1]
        if solid is None or solid.shape != month.shape[:2]:
            # A cell of the source is used when most of it is land, so sea water does not colour the
            # coast: its land is measured on a grid four times finer.
            fine = rasterize(countries, (4 * size[0], 4 * size[1]))
            solid = (box(fine, size) > 0.75).astype(np.float64)
        out = io.BytesIO()
        Image.fromarray(tint(month, solid, tint_size)).save(
            out, "JPEG", quality=JPEG_QUALITY, optimize=True
        )
        results.append((f"tint_{n:02}.jpg", out.getvalue()))
    listing = []
    for name, data in results:
        (target / name).write_bytes(data)
        listing.append((name, len(data), hashlib.sha256(data).hexdigest()))
    return listing


def main(arguments):
    download = "--download" in arguments
    places = [a for a in arguments if a != "--download"]
    if len(places) != 2:
        sys.exit(__doc__)
    try:
        listing = build(places[0], places[1], download)
    except SourceError as error:
        sys.exit(f"error: {error}")
    import PIL

    print(f"numpy {np.__version__}, Pillow {PIL.__version__}")
    for name, size, digest in listing:
        print(f"{name} {size} {digest}")
    print("total", sum(size for _, size, _ in listing), "octets")


if __name__ == "__main__":
    main(sys.argv[1:])
