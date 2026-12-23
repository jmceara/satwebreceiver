#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Independent count of the structures of EMWIN text bulletins (task 216).

Written separately from crates/swr-plugin-goes-hrit/src/bulletin.rs, with regular expressions over
the whole text instead of a line parser, so that the two can check each other.

Usage: bulletin-counts.py <emwin-lrit.tar | directory of .TXT products>

The tar is the external `emwin-lrit.tar` of goes19-hrit-emwin-long (LRIT files: the data field
follows the header, whose length is in octets 4..8; a ZIP data field holds the product).
Prints one JSON object with the totals.
"""
import io, json, os, re, struct, sys, tarfile, zipfile

HEADING = re.compile(r"\A[A-Z]{4}\d\d [A-Z]{4} \d{6}(?: [A-Z]{3})?[ \t]*\n")
UGC = re.compile(r"^([A-Z]{2}[CZ]\d{3}(?:[-A-Z0-9>]|\n)*?-\d{6}-?)[ \t]*$", re.M)
VTEC = re.compile(r"^/[OTEX]\.[A-Z]{3}\.[A-Z]{4}\.[A-Z]{2}\.[A-Z]\.\d{4}\.\d{6}T\d{4}Z-\d{6}T\d{4}Z/$", re.M)
POLY = re.compile(r"^LAT\.\.\.LON", re.M)
NWS = re.compile(r"\A[A-Z]{4}\d\d (?:K[A-Z]{3}|P[A-Z]{3}|TJSJ|NSTU) ")


def products(path):
    if os.path.isdir(path):
        for name in sorted(os.listdir(path)):
            if name.endswith(".TXT"):
                yield name, open(os.path.join(path, name), "rb").read()
        return
    with tarfile.open(path) as t:
        for m in t.getmembers():
            if not m.isfile():
                continue
            raw = t.extractfile(m).read()
            data = raw[struct.unpack(">I", raw[4:8])[0]:]
            if data[:2] == b"PK":
                z = zipfile.ZipFile(io.BytesIO(data))
                for n in z.namelist():
                    if n.upper().endswith(".TXT"):
                        yield os.path.basename(n), z.read(n)
            elif not data.startswith((b"GIF8", b"\x89PNG", b"\xff\xd8")):
                yield os.path.basename(m.name), data


def ugc_numbers(s):
    """Count of numbers of a UGC string, or None when a token is malformed or a range is reversed."""
    total = 0
    for tok in s.replace("\n", "").rstrip("-").split("-")[:-1]:
        m = re.match(r"(?:[A-Z]{2}[CZ])?(\d{3})(?:>(\d{3}))?$", tok)
        if not m or (m.group(2) and int(m.group(2)) < int(m.group(1))):
            return None
        total += (int(m.group(2)) - int(m.group(1)) + 1) if m.group(2) else 1
    return total


def main():
    c = dict(bulletins=0, headings=0, nws=0, ugc_strings=0, ugc_numbers=0, vtec_strings=0, polygons=0, ugc_malformed=0)
    for name, raw in products(sys.argv[1]):
        text = raw.decode("latin-1").replace("\r", "").lstrip("\n ")
        c["bulletins"] += 1
        c["headings"] += bool(HEADING.match(text))
        if not NWS.match(text):
            continue
        c["nws"] += 1
        for m in UGC.finditer(text):
            n = ugc_numbers(m.group(1))
            if n is None:
                c["ugc_malformed"] += 1
                continue
            c["ugc_strings"] += 1
            c["ugc_numbers"] += n
        c["vtec_strings"] += len(VTEC.findall(text))
        c["polygons"] += len(POLY.findall(text))
    print(json.dumps(c, sort_keys=True))


main()
