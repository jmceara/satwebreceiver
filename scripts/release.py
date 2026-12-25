#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Prepares the files of a version (docs/development/release.md#automation, task 174).

    python scripts/release.py check v0.9.0
        The tag agrees with Cargo.toml and frontend/package.json, and its release notes are written.
    python scripts/release.py assemble <folder of artifacts> <new folder> --commit <hash> [--tag v0.9.0]
        Verifies that every file of every platform is there, with its checksum, the same version and that commit; then
        writes the files to publish, one CycloneDX component list for each platform, SHA256SUMS and NOTES.md.

Only the standard library, `cargo` and `git` are used. Nothing is published from here.
"""
import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import uuid
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
PACKAGE = "satwebreceiver"

# Platform -> the ends of the names of its files; the first one is the archive with BUILD-INFO.
PLATFORMS = {
    "linux-x86_64": ("-linux-x86_64.tar.gz", "-linux-x86_64-library-sources.tar.gz", "_amd64.deb"),
    "linux-arm64": ("-linux-arm64.tar.gz", "-linux-arm64-library-sources.tar.gz", "_arm64.deb"),
    "windows-x86_64": ("-windows-x86_64.zip", "-windows-x86_64-library-sources.zip", "-windows-x86_64.msi"),
}

# The native libraries inside the packages, by the checksum of their source: the same pins as
# scripts/build-linux.sh and scripts/build-windows.ps1. An unknown checksum stops the release.
NATIVE = {
    "5977fc950f8d1395ccea9bd48c06b3f808fd3c2c961b44b0c2e6e29fc3a70a85":
        ("libusb", "1.0.29", "LGPL-2.1-or-later", "https://github.com/libusb/libusb"),
    "fcca23911c9a9da71cebeffeba708c59d1d6401eec6eb2dd73cae35b8ea3c613":
        ("libairspy", "1.0.10", "BSD-3-Clause", "https://github.com/airspy/airspyone_host"),
    "53d070b234507bd0eaa25ee2ec7b4e69d93a038ccf970c1390ad84162d3da5e1":
        ("librtlsdr", "1.4.0", "GPL-2.0-or-later", "https://github.com/rtlsdrblog/rtl-sdr-blog"),
    "b81136effb7185c77601fe2e0e6ac19bd996912e4814cebdd3010b0fac9e259b":
        ("pthreads4w", "3.0.0", "Apache-2.0", "https://sourceforge.net/projects/pthreads4w/"),
}


class ReleaseError(Exception):
    """A reason not to release; its text is shown to who runs the script."""


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def versions(repo=REPO):
    cargo = tomllib.loads((repo / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    frontend = json.loads((repo / "frontend/package.json").read_text(encoding="utf-8"))["version"]
    if cargo != frontend:
        raise ReleaseError(f"Cargo.toml has version {cargo} and frontend/package.json {frontend}")
    return cargo


def check(tag, repo=REPO):
    """The path of the release notes of a tag `v1.2.3` or `v1.2.3-rc.1`."""
    match = re.fullmatch(r"v((\d+\.\d+\.\d+)(-rc\.\d+)?)", tag)
    if not match:
        raise ReleaseError(f"the tag {tag} is not v<major>.<minor>.<patch> or v<major>.<minor>.<patch>-rc.<n>")
    current = versions(repo)
    if match[2] != current:
        raise ReleaseError(f"the tag {tag} does not match the version {current} of the source")
    notes = repo / "docs/releases" / f"{match[1]}.md"
    if not notes.is_file():
        raise ReleaseError(f"the release notes are not written: docs/releases/{match[1]}.md")
    return notes


def read_build_info(archive):
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as package:
            text = package.read(next(n for n in package.namelist() if n.endswith("/BUILD-INFO")))
    else:
        with tarfile.open(archive) as package:
            text = package.extractfile(next(m for m in package if m.name.endswith("/BUILD-INFO"))).read()
    info = {"source_sha256": []}
    for line in text.decode("ascii").split("\n"):
        key, _, value = line.partition("=")
        if key == "source_sha256":
            info[key].append(value.split()[0].lower())
        elif key:
            info[key] = value.strip()
    return info


def collect(folder, commit):
    """The files of each platform and its BUILD-INFO, after every check."""
    files = [p for p in Path(folder).rglob("*") if p.is_file()]
    found, identities = {}, set()
    for platform, ends in PLATFORMS.items():
        chosen = []
        for end in ends:
            matches = [p for p in files if p.name.startswith(PACKAGE) and p.name.endswith(end)]
            if len(matches) != 1:
                raise ReleaseError(f"{platform}: {len(matches)} files end in {end}, one is expected")
            path = matches[0]
            recorded = Path(f"{path}.sha256")
            if not recorded.is_file():
                raise ReleaseError(f"{recorded.name} is missing")
            if recorded.read_text(encoding="ascii").split()[0].lower() != sha256(path):
                raise ReleaseError(f"{path.name} differs from its checksum")
            chosen.append(path)
        info = read_build_info(chosen[0])
        if info["commit"] != commit:
            raise ReleaseError(f"{platform} was built from {info['commit']}, not from {commit}")
        full = info["name"].removeprefix(f"{PACKAGE}-").removesuffix(f"-{platform}")
        for path in chosen:
            if not re.match(rf"{PACKAGE}[-_]{re.escape(full)}[-_]", path.name):
                raise ReleaseError(f"{path.name} is not of version {full}")
        identities.add(full)
        found[platform] = (chosen, info)
    if len(identities) != 1:
        raise ReleaseError(f"the platforms have different versions: {', '.join(sorted(identities))}")
    return identities.pop(), found


def license_of(expression):
    return {"licenses": [{"expression": expression}]} if expression else {}


def rust_components(info, repo=REPO):
    """The crates linked into the program for that target: no build, development or macro crates."""
    features = info["features"].removeprefix("default,")
    listing = subprocess.run(
        ["cargo", "tree", "--locked", "-p", PACKAGE, "-e", "normal,no-proc-macro", "--target", info["target"],
         "--features", features, "--prefix", "none", "--format", "{p}|{l}"],
        cwd=repo, check=True, capture_output=True, text=True, encoding="utf-8").stdout
    lock = tomllib.loads((repo / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    checksums = {(p["name"], p["version"]): p["checksum"] for p in lock if "checksum" in p}
    crates = {}
    for line in listing.splitlines():
        # "name v1.2.3 (path)|license (*)"; a crate of this repository has no checksum and is not listed.
        match = re.match(r"(\S+) v(\S+)[^|]*\|(.*?)(?: \(\*\))?$", line)
        if match and (match[1], match[2]) in checksums:
            crates[(match[1], match[2])] = match[3].replace("/", " OR ")
    return [{"type": "library", "name": name, "version": version, "purl": f"pkg:cargo/{name}@{version}",
             "hashes": [{"alg": "SHA-256", "content": checksums[(name, version)]}], **license_of(license)}
            for (name, version), license in sorted(crates.items())]


def web_components(repo=REPO):
    """The packages of the interface that are not only development tools."""
    lock = json.loads((repo / "frontend/package-lock.json").read_text(encoding="utf-8"))["packages"]
    components = []
    for path, package in sorted(lock.items()):
        if path and not package.get("dev"):
            name = path.rpartition("node_modules/")[2]
            purl = f"pkg:npm/{name.replace('@', '%40')}@{package['version']}"
            components.append({"type": "library", "name": name, "version": package["version"], "purl": purl,
                               **license_of(package.get("license"))})
    return components


def native_components(info):
    components = []
    for checksum in info["source_sha256"]:
        if checksum not in NATIVE:
            raise ReleaseError(f"unknown native source {checksum}: add it to scripts/release.py")
        name, version, license, url = NATIVE[checksum]
        components.append({"type": "library", "name": name, "version": version, "purl": f"pkg:generic/{name}@{version}",
                           "hashes": [{"alg": "SHA-256", "content": checksum}],
                           "externalReferences": [{"type": "website", "url": url}], **license_of(license)})
    return components


def component_list(full, platform, info, repo=REPO):
    """The CycloneDX 1.6 document of one platform; the same input always gives the same document."""
    components = native_components(info) + rust_components(info, repo) + web_components(repo)
    for component in components:
        component["bom-ref"] = component["purl"]
    program = {"type": "application", "name": PACKAGE, "version": full, "bom-ref": f"{PACKAGE}@{full}",
               **license_of("GPL-3.0-or-later"),
               "properties": [{"name": f"{PACKAGE}:{key}", "value": info[key]} for key in ("target", "commit", "rustc")]}
    return {"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
            "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, f'{PACKAGE}/{full}/{platform}/{info['commit']}')}",
            "metadata": {"timestamp": info["commit_date"], "component": program}, "components": components}


def assemble(source, destination, commit, notes=None, repo=REPO):
    destination = Path(destination)
    if destination.exists():
        raise ReleaseError(f"{destination} already exists")
    full, found = collect(source, commit)
    if not full.startswith(f"{versions(repo)}."):
        raise ReleaseError(f"the files are of {full} and the source is of {versions(repo)}")
    lists = {platform: component_list(full, platform, info, repo) for platform, (_, info) in found.items()}
    destination.mkdir(parents=True)
    for platform, (paths, _) in found.items():
        for path in paths:
            shutil.copy2(path, destination)
            shutil.copy2(f"{path}.sha256", destination)
        document = json.dumps(lists[platform], indent=1, ensure_ascii=False) + "\n"
        (destination / f"{PACKAGE}-{full}-{platform}.cdx.json").write_text(document, encoding="utf-8", newline="\n")
    published = sorted(p for p in destination.iterdir() if p.suffix != ".sha256")
    sums = "".join(f"{sha256(path)}  {path.name}\n" for path in published)
    (destination / "SHA256SUMS").write_text(sums, encoding="ascii", newline="\n")
    text = notes.read_text(encoding="utf-8") if notes else "Dry run: there are no release notes for this version yet.\n"
    (destination / "NOTES.md").write_text(text, encoding="utf-8", newline="\n")
    return full, published


def main(arguments=None):
    parser = argparse.ArgumentParser(description="Prepares the files of a version.")
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("check")
    one.add_argument("tag")
    two = commands.add_parser("assemble")
    two.add_argument("source")
    two.add_argument("destination")
    two.add_argument("--commit", required=True)
    two.add_argument("--tag", help="use the notes of this version; without it the result is a dry run")
    options = parser.parse_args(arguments)
    try:
        if options.command == "check":
            print(f"{options.tag}: version and release notes agree ({check(options.tag).name})")
        else:
            notes = check(options.tag) if options.tag else None
            full, published = assemble(options.source, options.destination, options.commit, notes)
            print(f"{full}: {len(published)} files ready in {options.destination}")
    except ReleaseError as error:
        print(f"release.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
