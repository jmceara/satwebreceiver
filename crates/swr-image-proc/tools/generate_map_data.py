# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the map line data of src/map (task 246) from two Natural Earth shapefiles.

    python tools/generate_map_data.py <directory with the extracted shapefiles> data

Sources (public domain, https://www.naturalearthdata.com/about/terms-of-use/, version 5.1.1, scale
1:50 000 000; credit in docs/compliance/third-party.md and THIRD-PARTY-NOTICES.md):

* ne_50m_admin_0_countries_lakes: Admin 0, countries (with the lakes cut out, so the shores of lakes are
  rings too): the borders between countries, the coastlines and the shores of lakes;
* ne_50m_admin_1_states_provinces_lakes: Admin 1, states and provinces (with lakes).

Only the geometry (.shp) is read; the attributes are not needed. The rings of the polygons become
**lines**: every edge between two vertices is kept once (a border shared by two countries is in both
rings and is written once), and the edges are chained back into polylines. Edges that are not on the
map are dropped: the two artificial edges the polygons have where the data is cut at the antimeridian
(both ends at longitude 180 or -180) and along the South Pole (both ends at latitude -90). The second
layer keeps only the edges that the first one does not have (both of whose ends are not vertices of the
first), so the lines of the states are the internal ones and a toggle of the states never draws the
coastline twice.

Output `data/map_lines.swrmap`, little-endian:

    8 octets  magic "SWRMAP1\\0"
    1 octet   number of layers (2: 1 = borders and coastlines, 2 = states and provinces)
    per layer: 1 octet layer id, u32 polyline count, then per polyline:
        varint point count n (>= 2); then n points as zigzag varints: the first one is the
        longitude and the latitude in thousandths of a degree, every other one the difference from
        the previous point (longitude, latitude).

The SHA-256 of every source and of the output is printed so the file can be checked.
"""
import hashlib
import struct
import sys
from pathlib import Path

QUANTUM = 1000  # per degree
MAGIC = b"SWRMAP1\x00"


def read_polygons(path):
    """The rings of every polygon of a shapefile, as lists of (lon, lat) in thousandths of a degree."""
    data = Path(path).read_bytes()
    assert struct.unpack(">i", data[0:4])[0] == 9994, "not a shapefile"
    shape_type = struct.unpack("<i", data[32:36])[0]
    assert shape_type == 5, "polygons expected"
    rings = []
    pos = 100
    while pos < len(data):
        content_len = struct.unpack(">i", data[pos + 4:pos + 8])[0] * 2
        rec = data[pos + 8:pos + 8 + content_len]
        pos += 8 + content_len
        kind = struct.unpack("<i", rec[0:4])[0]
        if kind == 0:
            continue
        assert kind == 5
        n_parts, n_points = struct.unpack("<ii", rec[36:44])
        parts = list(struct.unpack("<%di" % n_parts, rec[44:44 + 4 * n_parts]))
        base = 44 + 4 * n_parts
        pts = struct.unpack("<%dd" % (2 * n_points), rec[base:base + 16 * n_points])
        points = [(round(pts[2 * i] * QUANTUM), round(pts[2 * i + 1] * QUANTUM)) for i in range(n_points)]
        parts.append(n_points)
        for a, b in zip(parts, parts[1:]):
            rings.append(points[a:b])
    return rings


def edges_of(rings):
    """The unique undirected edges of the rings, without the artificial ones."""
    edges = set()
    for ring in rings:
        for a, b in zip(ring, ring[1:]):
            if a == b:
                continue
            if abs(a[0]) == 180 * QUANTUM and a[0] == b[0]:
                continue  # the cut at the antimeridian
            if a[1] == -90 * QUANTUM and b[1] == -90 * QUANTUM:
                continue  # the closing edge along the South Pole
            edges.add((a, b) if a < b else (b, a))
    return edges


def chain(edges):
    """The polylines the edges make: from the vertices that are not on a simple path first, then loops."""
    adjacency = {}
    for a, b in edges:
        adjacency.setdefault(a, []).append(b)
        adjacency.setdefault(b, []).append(a)
    used = set()

    def key(a, b):
        return (a, b) if a < b else (b, a)

    def walk(start, first):
        line = [start, first]
        used.add(key(start, first))
        prev, cur = start, first
        while len(adjacency[cur]) == 2:
            nxt = [v for v in adjacency[cur] if key(cur, v) not in used]
            if not nxt:
                break
            used.add(key(cur, nxt[0]))
            prev, cur = cur, nxt[0]
            line.append(cur)
        return line

    lines = []
    for vertex in sorted(adjacency):
        if len(adjacency[vertex]) == 2:
            continue
        for other in sorted(adjacency[vertex]):
            if key(vertex, other) not in used:
                lines.append(walk(vertex, other))
    for vertex in sorted(adjacency):  # loops with no junction
        for other in sorted(adjacency[vertex]):
            if key(vertex, other) not in used:
                lines.append(walk(vertex, other))
    return lines


def varint(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def zigzag(value):
    return (value << 1) ^ (value >> 63)


def encode(lines):
    out = bytearray(struct.pack("<I", len(lines)))
    for line in lines:
        out += varint(len(line))
        previous = (0, 0)
        for point in line:
            out += varint(zigzag(point[0] - previous[0]))
            out += varint(zigzag(point[1] - previous[1]))
            previous = point
    return bytes(out)


def main(source, target):
    source, target = Path(source), Path(target)
    countries = source / "ne_50m_admin_0_countries_lakes" / "ne_50m_admin_0_countries_lakes.shp"
    states = source / "ne_50m_admin_1_states_provinces_lakes" / "ne_50m_admin_1_states_provinces_lakes.shp"
    for path in (countries, states):
        print("source", path.name, hashlib.sha256(path.read_bytes()).hexdigest())
    first = edges_of(read_polygons(countries))
    vertices = {v for edge in first for v in edge}
    second = {e for e in edges_of(read_polygons(states)) if not (e[0] in vertices and e[1] in vertices)}
    layers = [(1, chain(first)), (2, chain(second))]
    out = bytearray(MAGIC) + bytes([len(layers)])
    for layer_id, lines in layers:
        out += bytes([layer_id]) + encode(lines)
        points = sum(len(line) for line in lines)
        print("layer", layer_id, len(lines), "polylines", points, "points")
    target.mkdir(parents=True, exist_ok=True)
    path = target / "map_lines.swrmap"
    path.write_bytes(bytes(out))
    print("wrote", path, len(out), "octets", hashlib.sha256(bytes(out)).hexdigest())


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
