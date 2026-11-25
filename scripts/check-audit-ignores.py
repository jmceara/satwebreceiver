#!/usr/bin/env python3
"""Fail when an advisory ignore in deny.toml lacks a reason or an unexpired `# expires:` date."""
import datetime
import re
import sys
import tomllib

TEXT = open("deny.toml", encoding="utf-8").read()
DATA = tomllib.loads(TEXT)
IGNORES = DATA.get("advisories", {}).get("ignore", [])
LINES = TEXT.splitlines()
today = datetime.date.today()
errors = []
for entry in IGNORES:
    if not isinstance(entry, dict) or not entry.get("id") or not entry.get("reason"):
        errors.append(f"ignore without id and reason: {entry!r}")
        continue
    idx = next((i for i, l in enumerate(LINES) if entry["id"] in l and "id" in l), None)
    prev = LINES[idx - 1] if idx else ""
    m = re.match(r"\s*#\s*expires:\s*(\d{4}-\d{2}-\d{2})\s*$", prev)
    if not m:
        errors.append(f"{entry['id']}: the line before it must be '# expires: YYYY-MM-DD'")
        continue
    exp = datetime.date.fromisoformat(m.group(1))
    if exp < today:
        errors.append(f"{entry['id']}: expired on {exp}")
for e in errors:
    print("error:", e)
print(f"{len(IGNORES)} ignore(s) checked, {len(errors)} problem(s)")
sys.exit(1 if errors else 0)
