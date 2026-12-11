#!/usr/bin/env python3
"""Writes a `vfl.format.<key>` setting into package.json for every `[format]`
key of schemas/vfl.schema.json, so the editor can override each of them.

Run it after adding a `[format]` key: python3 scripts/format-settings.py
`--check` fails when package.json is out of date (vfl-config's tests check it too).
"""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
NOT_SET = "Not set: the project's `vfl.toml` decides."
# Kept as written: `style` has its own descriptions; `onType` and `onSave` are the editor's switches.
KEEP = {"vfl.format.style", "vfl.format.onType", "vfl.format.onSave"}


def leaves(node, prefix=""):
    for name, value in node["properties"].items():
        path = prefix + name
        if value.get("type") == "object" and "properties" in value:
            yield from leaves(value, path + ".")
        elif path != "on_type":
            yield path, value


def setting(path, value):
    text = value.get("description", "")
    if "default" in value:
        text += f" vfl's default: `{json.dumps(value['default'])}`."
    if "enum" in value:
        entry = {
            "type": "string",
            "enum": [""] + value["enum"],
            "enumDescriptions": [NOT_SET] + [""] * len(value["enum"]),
            "default": "",
        }
        text += " Not set by default: the project's `vfl.toml` decides."
    elif value.get("type") == "boolean":
        entry = {"type": "boolean", "default": None}
        text += (" Not set by default: the project's `vfl.toml` decides;"
                 " **Reset Setting** goes back to it.")
    elif value.get("type") == "integer":
        entry = {"type": ["integer", "null"], "minimum": value.get("minimum", 0), "default": None}
        text += " Not set (empty) by default: the project's `vfl.toml` decides."
    elif "anyOf" in value:  # blank_lines: a number or { min, max }
        entry = {
            "type": ["integer", "object", "null"],
            "minimum": 0,
            "properties": value["anyOf"][1]["properties"],
            "additionalProperties": False,
            "default": None,
        }
        text += " Not set by default: the project's `vfl.toml` decides."
    else:
        raise SystemExit(f"format.{path}: no setting type for {value}")
    entry["scope"] = "window"
    entry["markdownDescription"] = (f"Your own `{path}` (under `[format]` in `vfl.toml`), over the"
                                    f" project's. {text}")
    return entry


def main():
    schema = json.loads((HERE / "schemas/vfl.schema.json").read_text())
    package_path = HERE / "package.json"
    old_text = package_path.read_text()
    package = json.loads(old_text)
    props = package["contributes"]["configuration"]["properties"]
    generated = {f"vfl.format.{p}": setting(p, v) for p, v in leaves(schema["properties"]["format"])}
    out = {}
    for name, value in props.items():
        if name.startswith("vfl.format.") and name not in KEEP:
            continue
        out[name] = value
        if name == "vfl.format.style":
            out.update({k: v for k, v in generated.items() if k not in KEEP})
    package["contributes"]["configuration"]["properties"] = out
    new_text = json.dumps(package, indent=2, ensure_ascii=False) + "\n"
    if "--check" in sys.argv:
        if new_text != old_text:
            raise SystemExit("package.json is out of date: run python3 scripts/format-settings.py")
        return
    package_path.write_text(new_text)


main()
