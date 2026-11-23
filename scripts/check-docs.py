#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Verify the Markdown documentation of the repository.

Checks:
1. Every relative link in a Markdown file points to an existing file or directory.
2. Every anchor (`file.md#anchor` or `#anchor`) matches a heading of the target file.
3. Under `docs/`, every document and every sub-section index is linked from the
   `INDEX.md` of its directory.

External links (http, https, mailto) are not fetched. Standard library only; runs the same
locally and in CI. Exit status: 0 when no problem is found, 1 otherwise.

Usage: python3 scripts/check-docs.py [repository-root]
"""

from __future__ import annotations

import re
import sys
import unicodedata
from pathlib import Path
from urllib.parse import unquote

SKIPPED_DIRS = {".git", "node_modules", "target", "dist", ".claude", "publisher", ".publish-scratch"}
EXTERNAL_PREFIXES = ("http://", "https://", "mailto:", "ftp://")

FENCE_RE = re.compile(r"^\s*(```|~~~)")
INLINE_CODE_RE = re.compile(r"`[^`]*`")
# [text](target) or ![alt](target); target without spaces, optional "title".
LINK_RE = re.compile(r"!?\[(?:[^\[\]]|\[[^\]]*\])*\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)")
HEADING_RE = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
HTML_ANCHOR_RE = re.compile(r"<a\s+(?:name|id)=\"([^\"]+)\"", re.IGNORECASE)


def markdown_files(root: Path) -> list[Path]:
    files = []
    for path in root.rglob("*.md"):
        if any(part in SKIPPED_DIRS for part in path.relative_to(root).parts):
            continue
        files.append(path)
    return sorted(files)


def content_lines(text: str) -> list[tuple[int, str]]:
    """Lines outside fenced code blocks, with inline code removed."""
    result = []
    in_fence = False
    for number, line in enumerate(text.splitlines(), start=1):
        if FENCE_RE.match(line):
            in_fence = not in_fence
            continue
        if not in_fence:
            result.append((number, INLINE_CODE_RE.sub("", line)))
    return result


def slugify(heading: str) -> str:
    """GitHub-style heading anchor."""
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading)  # links keep their text
    text = text.replace("`", "").strip().lower()
    kept = []
    for char in text:
        category = unicodedata.category(char)
        if char in "-_" or category[0] in ("L", "N") or category == "Mn":
            kept.append(char)
        elif char == " ":
            kept.append("-")
    return "".join(kept)


_anchor_cache: dict[Path, set[str]] = {}


def anchors_of(path: Path) -> set[str]:
    if path not in _anchor_cache:
        anchors: set[str] = set()
        counts: dict[str, int] = {}
        text = path.read_text(encoding="utf-8")
        in_fence = False
        for line in text.splitlines():
            if FENCE_RE.match(line):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            anchors.update(HTML_ANCHOR_RE.findall(line))
            match = HEADING_RE.match(line)
            if match:
                slug = slugify(match.group(2))
                seen = counts.get(slug, 0)
                anchors.add(slug if seen == 0 else f"{slug}-{seen}")
                counts[slug] = seen + 1
        _anchor_cache[path] = anchors
    return _anchor_cache[path]


def check_links(root: Path, path: Path, errors: list[str]) -> None:
    text = path.read_text(encoding="utf-8")
    rel = path.relative_to(root).as_posix()
    for number, line in content_lines(text):
        for target in LINK_RE.findall(line):
            if target.startswith(EXTERNAL_PREFIXES):
                continue
            file_part, _, anchor = target.partition("#")
            file_part = unquote(file_part)
            if file_part:
                resolved = (path.parent / file_part).resolve()
                if not resolved.exists():
                    errors.append(f"{rel}:{number}: broken link '{target}'")
                    continue
            else:
                resolved = path
            if anchor and resolved.is_file() and resolved.suffix == ".md":
                if unquote(anchor) not in anchors_of(resolved):
                    errors.append(f"{rel}:{number}: missing anchor '#{anchor}' in '{target}'")


def linked_targets(index: Path) -> set[Path]:
    targets = set()
    for _, line in content_lines(index.read_text(encoding="utf-8")):
        for target in LINK_RE.findall(line):
            if target.startswith(EXTERNAL_PREFIXES):
                continue
            file_part = unquote(target.partition("#")[0])
            if file_part:
                resolved = (index.parent / file_part).resolve()
                targets.add(resolved / "INDEX.md" if resolved.is_dir() else resolved)
    return targets


def check_indexes(root: Path, errors: list[str]) -> None:
    docs = root / "docs"
    if not docs.is_dir():
        return
    for index in sorted(docs.rglob("INDEX.md")):
        directory = index.parent
        linked = linked_targets(index)
        expected = [p for p in directory.glob("*.md") if p.name != "INDEX.md"]
        expected += [p / "INDEX.md" for p in directory.iterdir() if (p / "INDEX.md").is_file()]
        for item in sorted(expected):
            if item.resolve() not in linked:
                errors.append(
                    f"{index.relative_to(root).as_posix()}: does not list "
                    f"'{item.relative_to(directory).as_posix()}'"
                )


def main() -> int:
    root = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent)
    root = root.resolve()
    errors: list[str] = []
    files = markdown_files(root)
    for path in files:
        check_links(root, path, errors)
    check_indexes(root, errors)
    for error in errors:
        print(error)
    print(f"check-docs: {len(files)} Markdown files, {len(errors)} problem(s)")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
