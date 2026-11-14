#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Pixel reference of the image sets of task 200, for the image handler of task 085.

Runs on Linux (WSL is fine) next to a Goestools build, after build-image-sets.py; standard library
only. Usage:

  python3 image-pixel-reference.py --goestools ~/goestools-200 --work ~/swr200/px085 \
      [--repo <tests/data/goes-hrit>]

For each image set: the transmitted pixel matrix is assembled from the data fields of its LRIT files
(goeslrit's decompressed files) by `segment_start_line` and `segment_start_column` (missing segments
are lines of 0, the fill value of task 085); goesproc writes the same image as a PNG without map
overlay (tools/goesproc-pixels085.conf); the PNG is decoded here and must equal the transmitted
matrix after goesproc's fixed default mapping (Image::fillSides, runs of 255 at both ends of each
line set to 0), or the script stops. The incomplete set must give no goesproc image. The manifests
then get, per image, the SHA-256 of both matrices (row-major, one octet per pixel), as `exact`
results `output/<image>.pixels` and `output/<image>.goesproc.pixels`, plus its size as the metrics
`image_columns` and `image_lines`; entries of a previous run are replaced.
"""
import argparse, hashlib, json, os, shutil, struct, subprocess, sys, zlib

SETS = {
    "goes19-hrit-image-mesoscale": True,
    "goes19-hrit-image-fulldisk": True,
    "goes18-hrit-image-fulldisk": True,
    "goes19-hrit-image-incomplete": False,
}
INCOMPLETE_NAME = "GOES19_FD_CH13_20261114T170020Z"


def records(b):
    total = struct.unpack(">I", b[4:8])[0]
    i, out = 0, {}
    while i < total:
        t = b[i]
        n = struct.unpack(">H", b[i + 1:i + 3])[0]
        out.setdefault(t, b[i + 3:i + n])
        i += n
    return total, out


def lrit_image(path):
    b = open(path, "rb").read()
    total, r = records(b)
    bpp, cols, lines = r[1][0], *struct.unpack(">HH", r[1][1:5])
    if bpp != 8:
        sys.exit(f"{path}: {bpp} bits per pixel, only 8 is handled here")
    data = b[total:]
    if len(data) != cols * lines:
        sys.exit(f"{path}: data field {len(data)} octets for {cols} x {lines}")
    seg = struct.unpack(">7H", r[128][:14]) if 128 in r else None
    ann = r[4].decode("ascii")
    return {"cols": cols, "lines": lines, "data": data, "seg": seg, "annotation": ann}


def assemble(parts):
    if len(parts) == 1 and parts[0]["seg"] is None:
        p = parts[0]
        return p["cols"], p["lines"], bytearray(p["data"])
    _, _, _, _, _, width, height = parts[0]["seg"]
    out = bytearray(width * height)
    for p in parts:
        _, _, col, line, _, w, h = p["seg"]
        if (w, h) != (width, height) or col + p["cols"] > width or line + p["lines"] > height:
            sys.exit("inconsistent segment geometry")
        for y in range(p["lines"]):
            src = p["data"][y * p["cols"]:(y + 1) * p["cols"]]
            at = (line + y) * width + col
            out[at:at + p["cols"]] = src
    return width, height, out


def fill_sides(width, height, pixels):
    out = bytearray(pixels)
    for y in range(height):
        row = y * width
        x = 0
        while x < width and out[row + x] == 0xFF:
            out[row + x] = 0
            x += 1
        x = width - 1
        while x >= 0 and out[row + x] == 0xFF:
            out[row + x] = 0
            x -= 1
    return out


def decode_png(path):
    b = open(path, "rb").read()
    if b[:8] != b"\x89PNG\r\n\x1a\n":
        sys.exit(f"{path}: not a PNG")
    i, idat, ihdr = 8, bytearray(), None
    while i < len(b):
        n = struct.unpack(">I", b[i:i + 4])[0]
        kind, body = b[i + 4:i + 8], b[i + 8:i + 8 + n]
        if kind == b"IHDR":
            ihdr = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        i += 12 + n
    width, height, depth, color, _, _, interlace = ihdr
    if (depth, color, interlace) != (8, 0, 0):
        sys.exit(f"{path}: depth {depth}, color type {color}, interlace {interlace}: not handled")
    raw = zlib.decompress(bytes(idat))
    out, prev = bytearray(), bytearray(width)
    for y in range(height):
        f = raw[y * (width + 1)]
        line = bytearray(raw[y * (width + 1) + 1:(y + 1) * (width + 1)])
        for x in range(width):
            a = line[x - 1] if x else 0
            up = prev[x]
            c = prev[x - 1] if x else 0
            if f == 1:
                line[x] = (line[x] + a) & 0xFF
            elif f == 2:
                line[x] = (line[x] + up) & 0xFF
            elif f == 3:
                line[x] = (line[x] + ((a + up) >> 1)) & 0xFF
            elif f == 4:
                p = a + up - c
                pa, pb, pc = abs(p - a), abs(p - up), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (up if pb <= pc else c)
                line[x] = (line[x] + pred) & 0xFF
        out += line
        prev = line
    return width, height, out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--goestools", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--repo", default=os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    a = ap.parse_args()
    repo = a.repo
    data_root = os.environ.get("SWR_REFERENCE_DATA")
    conf = os.path.join(repo, "tools", "goesproc-pixels085.conf")
    goesproc = os.path.join(os.path.expanduser(a.goestools), "build/src/goesproc/goesproc")
    for sid, complete in SETS.items():
        path = os.path.join(repo, sid, "manifest.json")
        manifest = json.load(open(path, encoding="utf-8"))
        files = []
        for e in manifest["inputs"]:
            p = os.path.join(repo, sid, e["path"])
            if not os.path.exists(p) and data_root:
                p = os.path.join(data_root, sid, e["path"])
            files.append(p)
        parts = [lrit_image(p) for p in files]
        groups = {}
        for p in parts:
            key = p["annotation"]
            groups.setdefault(key, []).append(p)
        out = os.path.join(os.path.expanduser(a.work), sid)
        shutil.rmtree(out, ignore_errors=True)
        os.makedirs(out)
        with open(out + ".log", "w") as log:
            subprocess.run([goesproc, "-c", conf, "-m", "lrit", "--out", out] + files,
                           stdout=log, stderr=subprocess.STDOUT, check=False)
        written = {}
        for dp, _, names in os.walk(out):
            for n in names:
                if n.endswith(".png"):
                    written[n[:-4]] = os.path.join(dp, n)
        entries = []
        if not complete:
            if written:
                sys.exit(f"{sid}: goesproc wrote {sorted(written)} for an incomplete image")
            w, h, pixels = assemble(parts)
            entries.append((INCOMPLETE_NAME, w, h, pixels, None))
        else:
            if len(written) != len(groups):
                sys.exit(f"{sid}: goesproc wrote {len(written)} images for {len(groups)}")
            for name, png in sorted(written.items()):
                gw, gh, gp = decode_png(png)
                match = None
                for g in groups.values():
                    w, h, pixels = assemble(g)
                    if (w, h) == (gw, gh) and fill_sides(w, h, pixels) == gp:
                        match = (w, h, pixels)
                if match is None:
                    sys.exit(f"{sid}: {name}: goesproc pixels differ from the transmitted pixels "
                             "after fillSides")
                entries.append((name, *match, gp))
        kept = [e for e in manifest["expected"]
                if not str(e.get("path", "")).endswith(".pixels")
                and e.get("metric") not in ("image_columns", "image_lines")]
        for name, w, h, pixels, gp in entries:
            kept.append({"path": f"output/{name}.pixels", "kind": "exact",
                         "sha256": hashlib.sha256(pixels).hexdigest()})
            if gp is not None:
                kept.append({"path": f"output/{name}.goesproc.pixels", "kind": "exact",
                             "sha256": hashlib.sha256(gp).hexdigest()})
            print(f"{sid}: {name} {w} x {h} transmitted {hashlib.sha256(pixels).hexdigest()}")
        if len(entries) == 1:
            _, w, h, _, _ = entries[0]
            kept.append({"metric": "image_columns", "kind": "bounds", "min": w, "max": w})
            kept.append({"metric": "image_lines", "kind": "bounds", "min": h, "max": h})
        manifest["expected"] = kept
        if "tools/image-pixel-reference.py" not in manifest["origin"]["tools"]:
            manifest["origin"]["tools"] += ["tools/image-pixel-reference.py",
                                            "tools/goesproc-pixels085.conf"]
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(manifest, f, indent=2, ensure_ascii=False)
            f.write("\n")


if __name__ == "__main__":
    main()
