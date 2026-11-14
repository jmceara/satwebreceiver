#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds the reference sets of task 200 from a long VCDU capture of capture-goes19.sh.

Runs on Linux (WSL is fine) next to a Goestools build; Goestools is never a dependency of
SatWebReceiver. Usage:

  python3 build-image-sets.py --capture <capture folder> --goestools ~/goestools-200 \
      --work ~/swr200/work [--repo <tests/data/goes-hrit>]

Steps: concatenate the VCDU files, count VCDUs per virtual channel, goeslrit --all and goesproc
(tools/goesproc-capture200.conf) on the VCDUs, then the sets: goes19-hrit-vcdu-long,
goes19-hrit-image-mesoscale (kept in Git), goes19-hrit-image-fulldisk, goes18-hrit-image-fulldisk,
goes19-hrit-image-incomplete and goes19-hrit-emwin-long (external). Every image is produced twice,
from the VCDUs (packet mode) and from the LRIT files alone (lrit mode); the script stops when the
two differ.
"""
import argparse, collections, hashlib, json, os, platform, shutil, subprocess, sys, tarfile

COMMIT = "80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73"
DATE = "2026-11-14"
LICENSE = "CC-BY-4.0"
VCDU = 892
FD_G19 = "CMIPF-M6C13_G19_s20263181700208"
FD_G18 = "CMIPF-M6C13_G18_s20263181650213"
MESO = {"c07": "CMIPM1-M6C07_G19_s20263181652254", "c13": "CMIPM1-M6C13_G19_s20263181652254"}
MISSING = ("_005.lrit", "_006.lrit")


def sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return os.path.getsize(path), h.hexdigest()


def run(cmd, cwd=None, log=None):
    with open(log, "w") if log else open(os.devnull, "w") as out:
        r = subprocess.run(cmd, cwd=cwd, stdout=out, stderr=subprocess.STDOUT)
    return r.returncode


def entry(path, root, **extra):
    size, digest = sha(os.path.join(root, path))
    return {"path": path, "size": size, "sha256": digest, **extra}


def write_manifest(repo, sid, manifest):
    d = os.path.join(repo, sid)
    with open(os.path.join(d, "manifest.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(manifest, f, indent=2, ensure_ascii=False)
        f.write("\n")


def fresh(repo, sid):
    d = os.path.join(repo, sid)
    shutil.rmtree(d, ignore_errors=True)
    for sub in ("input", "expected", "external"):
        os.makedirs(os.path.join(d, sub))
    return d


def goesproc_lrit(gt, conf, files, out):
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    run([f"{gt}/build/src/goesproc/goesproc", "-c", conf, "-m", "lrit", "--out", out] + files,
        log=out + ".log")


def images_under(root):
    found = {}
    for dp, _, names in os.walk(root):
        for n in names:
            if n.endswith(".jpg"):
                found[n] = os.path.join(dp, n)
    return found


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--capture", required=True)
    ap.add_argument("--goestools", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--repo", default=os.path.normpath(os.path.join(os.path.dirname(__file__), "..")))
    a = ap.parse_args()
    gt, work, repo = (os.path.expanduser(p) for p in (a.goestools, a.work, a.repo))
    cap = os.path.expanduser(a.capture)
    tools = os.path.dirname(os.path.abspath(__file__))
    os.makedirs(work, exist_ok=True)

    # 1. VCDUs
    raws = sorted(os.path.join(cap, "vcdu", n) for n in os.listdir(os.path.join(cap, "vcdu"))
                  if n.endswith(".raw"))
    vcdu = os.path.join(work, "vcdu-capture.raw")
    with open(vcdu, "wb") as out:
        for r in raws:
            with open(r, "rb") as f:
                shutil.copyfileobj(f, out)
    data = open(vcdu, "rb").read()
    assert len(data) % VCDU == 0, "the capture is not whole VCDUs"
    per_vc, gaps, last = collections.Counter(), collections.Counter(), {}
    for i in range(0, len(data), VCDU):
        vc = data[i + 1] & 0x3F
        ctr = int.from_bytes(data[i + 2:i + 5], "big")
        per_vc[vc] += 1
        if vc in last and vc != 63 and ctr != (last[vc] + 1) & 0xFFFFFF:
            gaps[vc] += 1
        last[vc] = ctr
    total = len(data) // VCDU
    print(f"{total} VCDUs, {len(per_vc)} virtual channels")
    del data

    # 2. Goestools on the VCDUs
    share = f"{gt}/share"
    conf = os.path.join(work, "goesproc.conf")
    with open(os.path.join(tools, "goesproc-capture200.conf")) as f, open(conf, "w") as g:
        g.write(f.read().replace("@SHARE@", share))
    lrit = os.path.join(work, "lrit")
    prod = os.path.join(work, "products")
    for d in (lrit, prod):
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d)
    run([f"{gt}/build/src/goeslrit/goeslrit", "--all", "--out", lrit, vcdu],
        log=os.path.join(work, "goeslrit.log"))
    run([f"{gt}/build/src/goesproc/goesproc", "-c", conf, "-m", "packet", "--out", prod, vcdu],
        log=os.path.join(work, "goesproc.log"))
    lrit_files = sorted(os.listdir(lrit))
    print(f"{len(lrit_files)} LRIT files")
    packet_images = images_under(prod)

    ref = {
        "tool": "Goestools", "commit": COMMIT,
        "configuration": "tools/goesproc-capture200.conf (goesproc -m packet on the VCDUs, "
                         "goesproc -m lrit on the LRIT files of each set)",
        "platform": f"Linux {platform.machine()} (WSL2, {platform.freedesktop_os_release()['PRETTY_NAME']}), "
                    f"gcc {subprocess.run(['gcc', '-dumpfullversion'], capture_output=True, text=True).stdout.strip()}",
        "date": DATE,
    }
    long_origin = {
        "kind": "recorded", "station": "São Paulo state, Brazil",
        "equipment": "Airspy Mini, Discovery Dish (KrakenRF) with its L-band feed, "
                     "Raspberry Pi 4; goesrecv " + COMMIT[:7],
        "date": "2026-11-14T16:48:03Z to 17:28:04Z",
    }
    derived = lambda src, proc: {"kind": "derived", "from": src, "procedure": proc,
                                 "tools": ["tools/build-image-sets.py", "tools/goesproc-capture200.conf"]}

    # 3. goes19-hrit-vcdu-long
    sid = "goes19-hrit-vcdu-long"
    d = fresh(repo, sid)
    shutil.copy(vcdu, os.path.join(d, "external", "vcdu-capture.raw"))
    expected = [{"metric": "vcdus", "kind": "bounds", "min": total, "max": total, "reference_value": total},
                {"metric": "lrit_files", "kind": "bounds", "min": len(lrit_files),
                 "max": len(lrit_files), "reference_value": len(lrit_files)}]
    for vc in sorted(per_vc):
        expected.append({"metric": f"vcdus_vc{vc}", "kind": "bounds", "min": per_vc[vc],
                         "max": per_vc[vc], "reference_value": per_vc[vc]})
        expected.append({"metric": f"counter_gaps_vc{vc}", "kind": "bounds", "min": gaps[vc],
                         "max": gaps[vc], "reference_value": gaps[vc]})
    write_manifest(repo, sid, {
        "format_version": 1, "id": sid, "satellite": "GOES-19",
        "description": f"VCDU capture of 40 minutes (goespackets --record, {len(raws)} files joined, "
                       f"{total} VCDUs of {VCDU} octets, {len(per_vc)} virtual channels)",
        "category": "nominal", "origin": long_origin, "redistribution": LICENSE,
        "tasks": ["081", "082", "083", "085", "200", "210"],
        "inputs": [entry("external/vcdu-capture.raw", d,
                         location="project owner: station capture swr-goes19-20261114T164752Z "
                                  "(archive SHA-256 f3016371f8d0326eba9798b40539b320986aa627cb22ba56dc62416d2ce033f2)")],
        "expected": expected, "reference": ref,
        "notes": "Virtual channels with images: 1, 2, 7, 8, 9, 13, 14, 15, 17, 24; EMWIN 20 and 22; "
                 "DCS 32; fill 63. The VCDU spacecraft_id is 0 in every frame, so the GOES-18 images "
                 "in the stream are told apart only by the LRIT file names and headers.",
    })

    # LRIT files of each image set
    def pick(stem):
        return [n for n in lrit_files if stem in n]

    def to_set(sid, names, description, category, origin_from, procedure, tasks, where, note):
        d = fresh(repo, sid)
        sub = "input" if where == "git" else "external"
        for n in names:
            dst = os.path.join(d, sub, "lrit")
            os.makedirs(dst, exist_ok=True)
            shutil.copy(os.path.join(lrit, n), dst)
        return d, sub

    def image_set(sid, names, description, tasks, where, origin_from, procedure, expected_names, note,
                  satellite, location, category="nominal"):
        d, sub = to_set(sid, names, description, category, origin_from, procedure, tasks, where, note)
        out = os.path.join(work, sid + "-out")
        goesproc_lrit(gt, conf, [os.path.join(lrit, n) for n in names], out)
        results = images_under(out)
        inputs = [entry(f"{sub}/lrit/{n}", d, **({"location": location} if where != "git" else {}))
                  for n in names]
        expected = []
        for n in expected_names:
            if n not in results:
                sys.exit(f"{sid}: goesproc (lrit mode) did not write {n}")
            if n not in packet_images or sha(results[n]) != sha(packet_images[n]):
                sys.exit(f"{sid}: {n} differs between packet mode and lrit mode")
            if where == "git":
                shutil.copy(results[n], os.path.join(d, "expected", n))
                expected.append(entry(f"expected/{n}", d, kind="exact"))
            else:
                size, digest = sha(results[n])
                expected.append({"path": f"output/{n}", "kind": "exact", "size": size, "sha256": digest})
        expected.append({"metric": "images_written", "kind": "bounds", "min": len(expected_names),
                         "max": len(expected_names), "reference_value": len(expected_names)})
        write_manifest(repo, sid, {
            "format_version": 1, "id": sid, "satellite": satellite, "description": description,
            "category": category,
            "origin": derived(origin_from, procedure), "redistribution": LICENSE,
            "tasks": tasks, "inputs": inputs, "expected": expected, "reference": ref, "notes": note,
        })
        return d

    regen = "tools/build-image-sets.py"
    image_set(
        "goes19-hrit-image-mesoscale",
        pick(MESO["c07"]) + pick(MESO["c13"]),
        "GOES-19 mesoscale 1 at 16:52:25 UTC: the LRIT files of channels 7 and 13 (one file each) and the "
        "JPEG images goesproc writes from them",
        ["085", "200"], "git", "goes19-hrit-vcdu-long",
        f"goeslrit --all --out lrit vcdu-capture.raw; goesproc -c tools/goesproc-capture200.conf -m lrit "
        f"on the two LRIT files ({regen})",
        ["GOES19_M1_CH07_20261114T165225Z.jpg", "GOES19_M1_CH13_20261114T165225Z.jpg"],
        "Mesoscale images are single files (no segments). The images carry goesproc's map overlay; "
        "the same bytes come from the VCDUs (packet mode).", "GOES-19", None)

    g19 = pick(FD_G19)
    g18 = pick(FD_G18)
    fd19 = image_set(
        "goes19-hrit-image-fulldisk", g19,
        "GOES-19 full disk, channel 13, 17:00:20 UTC: 16 LRIT segments and the JPEG image goesproc writes",
        ["085", "200"], "external", "goes19-hrit-vcdu-long",
        f"goeslrit --all --out lrit vcdu-capture.raw; goesproc -c tools/goesproc-capture200.conf -m lrit "
        f"on the 16 segments ({regen})",
        ["GOES19_FD_CH13_20261114T170020Z.jpg"],
        "Segments 000 to 015 of one image; all present.", "GOES-19",
        f"regenerated by {regen} from goes19-hrit-vcdu-long")
    image_set(
        "goes18-hrit-image-fulldisk", g18,
        "GOES-18 full disk, channel 13, 16:50:21 UTC, received through the GOES-19 HRIT stream: 16 LRIT "
        "segments and the JPEG image goesproc writes",
        ["085", "200"], "external", "goes19-hrit-vcdu-long",
        f"goeslrit --all --out lrit vcdu-capture.raw; goesproc -c tools/goesproc-capture200.conf -m lrit "
        f"on the 16 segments ({regen})",
        ["GOES18_FD_CH13_20261114T165021Z.jpg"],
        "GOES-19 HRIT carries GOES-18 products in this capture; the LRIT file names say G18.",
        "GOES-18", f"regenerated by {regen} from goes19-hrit-vcdu-long")

    # incomplete image: two segments of the GOES-19 full disk removed
    sid = "goes19-hrit-image-incomplete"
    d = fresh(repo, sid)
    kept = [n for n in g19 if not n.endswith(MISSING)]
    os.makedirs(os.path.join(d, "external", "lrit"))
    for n in kept:
        shutil.copy(os.path.join(lrit, n), os.path.join(d, "external", "lrit", n))
    out = os.path.join(work, sid + "-out")
    goesproc_lrit(gt, conf, [os.path.join(lrit, n) for n in kept], out)
    written = len(images_under(out))
    write_manifest(repo, sid, {
        "format_version": 1, "id": sid, "satellite": "GOES-19",
        "description": f"GOES-19 full disk channel 13 of 17:00:20 UTC with segments 005 and 006 removed "
                       f"({len(kept)} of {len(g19)} segments)",
        "category": "incomplete",
        "origin": derived("goes19-hrit-image-fulldisk",
                          f"the segments of goes19-hrit-image-fulldisk without *_005.lrit and *_006.lrit; "
                          f"goesproc -c tools/goesproc-capture200.conf -m lrit ({regen})"),
        "redistribution": LICENSE, "tasks": ["085", "200"],
        "inputs": [entry(f"external/lrit/{n}", d, location=f"regenerated by {regen} from goes19-hrit-vcdu-long")
                   for n in kept],
        "expected": [{"metric": "images_written", "kind": "bounds", "min": written, "max": written,
                      "reference_value": written}],
        "reference": ref,
        "notes": "Goestools writes no image for a segmented image that is not complete: it drops it "
                 "(handler_goesr.cc). The expected result is therefore no image; the product module "
                 "must not publish a partial image as complete.",
    })
    if written != 0:
        print(f"WARNING: goesproc wrote {written} image(s) for the incomplete set")

    # EMWIN of the whole capture
    sid = "goes19-hrit-emwin-long"
    d = fresh(repo, sid)
    emwin_lrit = [n for n in lrit_files if "-KWIN_" in n or "_C_KWIN_" in n]

    def det_tar(path, base, names):
        with tarfile.open(path, "w", format=tarfile.USTAR_FORMAT) as t:
            for n in sorted(names):
                ti = t.gettarinfo(os.path.join(base, n), arcname=n)
                ti.mtime, ti.uid, ti.gid, ti.uname, ti.gname, ti.mode = 0, 0, 0, "", "", 0o644
                with open(os.path.join(base, n), "rb") as f:
                    t.addfile(ti, f)

    det_tar(os.path.join(d, "external", "emwin-lrit.tar"), lrit, emwin_lrit)
    ep = []
    for dp, _, names in os.walk(os.path.join(prod, "emwin")):
        ep += [os.path.relpath(os.path.join(dp, n), os.path.join(prod, "emwin")) for n in names]
    det_tar(os.path.join(work, "emwin-products.tar"), os.path.join(prod, "emwin"), ep)
    txt = [n for n in ep if n.endswith(".TXT")]
    size, digest = sha(os.path.join(work, "emwin-products.tar"))
    write_manifest(repo, sid, {
        "format_version": 1, "id": sid, "satellite": "GOES-19",
        "description": f"The {len(emwin_lrit)} EMWIN LRIT files of the 40-minute capture and the "
                       f"{len(ep)} products goesproc writes from them ({len(txt)} TXT bulletins)",
        "category": "nominal",
        "origin": derived("goes19-hrit-vcdu-long",
                          f"goeslrit --all --out lrit vcdu-capture.raw; goesproc -c tools/goesproc-capture200.conf "
                          f"-m packet (emwin handler); tar of the files in name order, mtime 0 ({regen})"),
        "redistribution": LICENSE, "tasks": ["084", "200", "210"],
        "inputs": [entry("external/emwin-lrit.tar", d, location=f"regenerated by {regen} from goes19-hrit-vcdu-long")],
        "expected": [
            {"path": "output/emwin-products.tar", "kind": "exact", "size": size, "sha256": digest},
            {"metric": "emwin_lrit_files", "kind": "bounds", "min": len(emwin_lrit), "max": len(emwin_lrit),
             "reference_value": len(emwin_lrit)},
            {"metric": "emwin_products", "kind": "bounds", "min": len(ep), "max": len(ep),
             "reference_value": len(ep)},
            {"metric": "emwin_txt_products", "kind": "bounds", "min": len(txt), "max": len(txt),
             "reference_value": len(txt)}],
        "reference": ref,
        "notes": "No GTS, NWS text or administrative LRIT file (file type 1 or 2, product id other than "
                 "EMWIN) is in this capture: every file type 2 is EMWIN (product id 9); the other files are "
                 "DCS (type 130, product id 8) and NWS images (type 0, product id 6).",
    })
    print("done")


if __name__ == "__main__":
    main()
