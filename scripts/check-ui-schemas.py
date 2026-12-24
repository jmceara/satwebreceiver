#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Check the preference document of the interface (ADR-044) against its schema and layout rules.

Checks that `docs/frontend/schemas/ui-preferences.example.json` and the JSON blocks with a
`schemaVersion` in ADR-044 are valid, and that known invalid variations are refused. Standard
library only: it implements the JSON Schema keywords the schema uses and fails on any other.
Exit status: 0 when no problem is found, 1 otherwise.

Usage: python3 scripts/check-ui-schemas.py
"""

from __future__ import annotations

import copy
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCHEMAS = ROOT / "docs/frontend/schemas"
ADR = ROOT / "docs/architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md"
MAX_BYTES = 48 * 1024
MAX_WIDGETS_PER_STYLE = 48
COLUMNS = {"pc": 12, "tablet": 6, "phone": 1}

ANNOTATIONS = {"$schema", "$defs", "title", "description"}
KEYWORDS = ANNOTATIONS | {
    "$ref", "anyOf", "type", "enum", "const", "pattern", "maxLength", "minimum", "maximum",
    "items", "maxItems", "uniqueItems", "properties", "required", "additionalProperties",
    "propertyNames", "maxProperties",
}


def is_type(value, name: str) -> bool:
    number = isinstance(value, (int, float)) and not isinstance(value, bool)
    return {
        "object": isinstance(value, dict),
        "array": isinstance(value, list),
        "string": isinstance(value, str),
        "boolean": isinstance(value, bool),
        "null": value is None,
        "number": number,
        "integer": number and value == int(value),
    }[name]


def validate(value, schema: dict, root: dict, path: str = "$") -> list[str]:
    unknown = set(schema) - KEYWORDS
    if unknown:
        raise ValueError(f"{path}: schema keyword not supported by this script: {sorted(unknown)}")
    errors: list[str] = []
    if "$ref" in schema:
        name = schema["$ref"].removeprefix("#/$defs/")
        errors += validate(value, root["$defs"][name], root, path)
    if "anyOf" in schema:
        options = [validate(value, option, root, path) for option in schema["anyOf"]]
        if all(options):
            errors += min(options, key=len)
    if "type" in schema:
        names = schema["type"] if isinstance(schema["type"], list) else [schema["type"]]
        if not any(is_type(value, name) for name in names):
            return [*errors, f"{path}: not of type {'/'.join(names)}"]
    if "enum" in schema and value not in schema["enum"]:
        errors.append(f"{path}: {value!r} is not an accepted value")
    if "const" in schema and (value != schema["const"] or isinstance(value, bool)):
        errors.append(f"{path}: must be {schema['const']!r}")
    if isinstance(value, str):
        if "pattern" in schema and not re.search(schema["pattern"], value):
            errors.append(f"{path}: {value!r} does not match {schema['pattern']}")
        if len(value) > schema.get("maxLength", len(value)):
            errors.append(f"{path}: text too long")
    if is_type(value, "number"):
        if value < schema.get("minimum", value) or value > schema.get("maximum", value):
            errors.append(f"{path}: {value} out of range")
    if isinstance(value, list):
        if len(value) > schema.get("maxItems", len(value)):
            errors.append(f"{path}: too many items")
        if schema.get("uniqueItems") and len({json.dumps(item) for item in value}) != len(value):
            errors.append(f"{path}: repeated item")
        if "items" in schema:
            for index, item in enumerate(value):
                errors += validate(item, schema["items"], root, f"{path}[{index}]")
    if isinstance(value, dict):
        properties = schema.get("properties", {})
        extra = schema.get("additionalProperties", True)
        if len(value) > schema.get("maxProperties", len(value)):
            errors.append(f"{path}: too many keys")
        errors += [f"{path}: missing {key!r}" for key in schema.get("required", []) if key not in value]
        for key, item in value.items():
            where = f"{path}.{key}"
            if "propertyNames" in schema:
                errors += validate(key, schema["propertyNames"], root, where)
            if key in properties:
                errors += validate(item, properties[key], root, where)
            elif extra is False:
                errors.append(f"{where}: unknown key")
            elif isinstance(extra, dict):
                errors += validate(item, extra, root, where)
    return errors


def check_layouts(document: dict) -> list[str]:
    """The rules a schema cannot express; the document already follows the schema."""
    errors = []
    if len(json.dumps(document, separators=(",", ":"), ensure_ascii=False).encode()) > MAX_BYTES:
        errors.append("$: larger than 48 KiB")
    for style, dashboard in document.get("dashboards", {}).items():
        if sum(len(page["widgets"]) for page in dashboard["pages"].values()) > MAX_WIDGETS_PER_STYLE:
            errors.append(f"{style}: more than {MAX_WIDGETS_PER_STYLE} widgets")
        for name, page in dashboard["pages"].items():
            where = f"{style}.{name}"
            ids = [widget["id"] for widget in page["widgets"]]
            if len(set(ids)) != len(ids):
                errors.append(f"{where}: repeated widget identifier")
            for device, places in page["grids"].items():
                taken: dict[tuple[int, int], str] = {}
                placed = set()
                for place in places or []:
                    if place["id"] not in ids:
                        errors.append(f"{where}.{device}: {place['id']!r} is not a widget of the page")
                    if place["id"] in placed:
                        errors.append(f"{where}.{device}: {place['id']!r} placed twice")
                    placed.add(place["id"])
                    if place["x"] + place["w"] > COLUMNS[device]:
                        errors.append(f"{where}.{device}: {place['id']!r} is wider than the grid")
                    cells = [
                        (x, y)
                        for x in range(place["x"], place["x"] + place["w"])
                        for y in range(place["y"], place["y"] + place["h"])
                    ]
                    over = {taken[cell] for cell in cells if cell in taken}
                    if over:
                        errors.append(f"{where}.{device}: {place['id']!r} overlaps {sorted(over)}")
                    taken.update(dict.fromkeys(cells, place["id"]))
    return errors


def check(document, schema: dict) -> list[str]:
    return validate(document, schema, schema) or check_layouts(document)


def invalid_variations(example: dict):
    """Pairs of a name and a document that must be refused."""

    def changed(change):
        document = copy.deepcopy(example)
        change(document, document["dashboards"]["widgets-story"]["pages"]["main"])
        return document

    yield "unknown key", changed(lambda d, p: d.update(color="red"))
    yield "other schema version", changed(lambda d, p: d.update(schemaVersion=2))
    yield "unknown style", changed(lambda d, p: d.update(dashboardStyle="d"))
    yield "unknown menu variant", changed(lambda d, p: d.update(menuVariant="old"))
    yield "repeated pin", changed(lambda d, p: d["menu"].update(pins=["logs", "logs"]))
    yield "nested option", changed(lambda d, p: p["widgets"][0].update(options={"a": {"b": 1}}))
    yield "markup in a type", changed(lambda d, p: p["widgets"][0].update(type="<b>"))
    yield "height below the minimum", changed(lambda d, p: p["grids"]["pc"][0].update(h=1))
    yield "wider than the grid", changed(lambda d, p: p["grids"]["pc"][1].update(x=9))
    yield "overlap", changed(lambda d, p: p["grids"]["pc"][1].update(x=7))
    yield "place without a widget", changed(lambda d, p: p["grids"]["pc"][0].update(id="ghost"))
    yield "repeated widget", changed(lambda d, p: p["widgets"].append(p["widgets"][0]))
    yield "too many widgets", changed(
        lambda d, p: p.update(widgets=[{"id": f"w{i}", "type": "gauge", "version": 1} for i in range(49)])
    )
    yield "too large", changed(
        lambda d, p: [
            w.update(options={f"o{i}": ["x" * 64] * 16 for i in range(16)}) for w in p["widgets"]
        ]
    )


def main() -> int:
    schema = json.loads((SCHEMAS / "ui-preferences.schema.json").read_text(encoding="utf-8"))
    example = json.loads((SCHEMAS / "ui-preferences.example.json").read_text(encoding="utf-8"))
    documents = [("ui-preferences.example.json", example)]
    blocks = re.findall(r"^```json\n(.*?)^```", ADR.read_text(encoding="utf-8"), re.S | re.M)
    documents += [
        (f"{ADR.name}, block {number}", block)
        for number, block in enumerate(map(json.loads, blocks), start=1)
        if "schemaVersion" in block
    ]
    problems = [f"{name}: {error}" for name, document in documents for error in check(document, schema)]
    if len(documents) < 2:
        problems.append(f"{ADR.name}: no JSON block with a schemaVersion")
    refused = list(invalid_variations(example))
    problems += [f"accepted an invalid document: {name}" for name, d in refused if not check(d, schema)]
    for problem in problems:
        print(problem)
    print(
        f"check-ui-schemas: {len(documents)} valid document(s), {len(refused)} invalid variation(s), "
        f"{len(problems)} problem(s)"
    )
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
