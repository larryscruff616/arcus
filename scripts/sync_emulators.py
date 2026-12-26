#!/usr/bin/env python3
"""Compile Playnite's full GitHub emulator database into src-tauri/resources/emulators.json.

Works with PyYAML if installed, otherwise uses a minimal stdlib YAML parser tailored to
Playnite's Platforms.yaml and Emulators/*/emulator.yaml format.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from typing import Any

PLAYNITE_REPO_URL = "https://github.com/JosefNemec/Playnite.git"
PLAYNITE_SOURCE_URL = (
    "https://github.com/JosefNemec/Playnite/tree/master/source/Playnite/Emulation/Emulators"
)

# Official GitHub owner/repo update sources for well-known emulators (null if unknown).
UPDATE_REPOS: dict[str, str] = {
    "ares": "ares-emulator/ares",
    "azahar": "azahar-emu/azahar",
    "bizhawk": "TASEmulators/BizHawk",
    "blastem": "libretro/blastem",
    "borked3ds": "Borked3DS/Borked3DS",
    "bsnes": "bsnes-emu/bsnes",
    "cemu": "cemu-project/Cemu",
    "cxbx-reloaded": "Cxbx-Reloaded/Cxbx-Reloaded",
    "decaf-emu": "decaf-emu/decaf-emu",
    "desmume": "TASEmulators/desmume",
    "dolphin": "dolphin-emu/dolphin",
    "dosboxstaging": "dosbox-staging/dosbox-staging",
    "dosbox-x": "joncampbell123/dosbox-x",
    "duckstation": "stenzek/duckstation",
    "fbneo": "finalburnneo/FBNeo",
    "fceux": "TASEmulators/fceux",
    "flycast": "flyinghead/flycast",
    "fs-uae": "FrodeSolheim/fs-uae",
    "gearsystem": "drhelius/Gearsystem",
    "gopher64": "gopher64/gopher64",
    "jgenesis": "jsgroth/jgenesis",
    "lime3ds": "Lime3DS/Lime3DS",
    "mame": "mamedev/mame",
    "melonds": "melonDS-emu/melonDS",
    "mesen": "SourMesen/Mesen2",
    "mgba": "mgba-emu/mgba",
    "nanoboyadvance": "nba-emu/NanoBoyAdvance",
    "nestopia": "0ldsk00l/nestopia",
    "pcsx2": "PCSX2/pcsx2",
    "ppsspp": "hrydgard/ppsspp",
    "punes": "punesemu/puNES",
    "retroarch": "libretro/RetroArch",
    "rosaliesmupengui": "Rosalie241/RMG",
    "rpcs3": "RPCS3/rpcs3",
    "ruffle": "ruffle-rs/ruffle",
    "ryujinx": "Ryubing/Ryujinx",
    "sameboy": "LIJI32/SameBoy",
    "scummvm": "scummvm/scummvm",
    "shadps4": "shadps4-emu/shadPS4",
    "simple64": "simple64/simple64",
    "snes9x": "snes9xgit/snes9x",
    "stella": "stella-emu/stella",
    "supermodel": "trzy/Supermodel",
    "visualboyadvance-m": "visualboyadvance-m/visualboyadvance-m",
    "visualpinballx": "vpinball/vpinball",
    "vita3k": "Vita3K/Vita3K",
    "xemu": "xemu-project/xemu",
    "xenia": "xenia-canary/xenia-canary",
    "ymir": "StrikerX3/Ymir",
}

PLACEHOLDER_MAP = (
    ("{ImagePath}", "{rom_path}"),
    ("{ImageDir}", "{rom_dir}"),
    ("{ImageNameNoExt}", "{rom_name}"),
    ("{ImageName}", "{rom_name_ext}"),
)

VALID_EXT_RE = re.compile(r"^[a-z0-9][a-z0-9._+-]*$")


def _strip_comment(line: str) -> str:
    """Strip inline # comments outside single/double quotes."""
    in_single = False
    in_double = False
    i = 0
    while i < len(line):
        ch = line[i]
        if ch == "'" and not in_double:
            in_single = not in_single
        elif ch == '"' and not in_single:
            if i == 0 or line[i - 1] != "\\":
                in_double = not in_double
        elif ch == "#" and not in_single and not in_double:
            if i == 0 or line[i - 1].isspace():
                return line[:i].rstrip()
        i += 1
    return line.rstrip()


def _parse_scalar(raw: str) -> Any:
    val = raw.strip()
    if val == "" or val in ("null", "~"):
        return None
    if val == "true":
        return True
    if val == "false":
        return False
    if len(val) >= 2 and val[0] == "'" and val[-1] == "'":
        return val[1:-1].replace("''", "'")
    if len(val) >= 2 and val[0] == '"' and val[-1] == '"':
        inner = val[1:-1]
        # Avoid interpreting regex escapes as Python escape errors; handle standard YAML escapes.
        inner = inner.replace('\\"', '"').replace("\\\\", "\\")
        return inner
    if val.startswith("[") and val.endswith("]"):
        body = val[1:-1].strip()
        if not body:
            return []
        items: list[Any] = []
        buf: list[str] = []
        in_s = False
        in_d = False
        for idx, ch in enumerate(body):
            if ch == "'" and not in_d:
                in_s = not in_s
                buf.append(ch)
            elif ch == '"' and not in_s:
                if idx == 0 or body[idx - 1] != "\\":
                    in_d = not in_d
                buf.append(ch)
            elif ch == "," and not in_s and not in_d:
                items.append(_parse_scalar("".join(buf)))
                buf = []
            else:
                buf.append(ch)
        if buf:
            items.append(_parse_scalar("".join(buf)))
        return items
    return val


def _parse_yaml_lines(text: str) -> Any:
    """Minimal indentation-aware YAML parser for Playnite's Emulation YAML files."""
    try:
        import yaml  # type: ignore

        return yaml.safe_load(text)
    except ImportError:
        pass

    lines: list[tuple[int, str]] = []
    for raw in text.splitlines():
        cleaned = _strip_comment(raw)
        if not cleaned.strip():
            continue
        indent = len(cleaned) - len(cleaned.lstrip(" "))
        lines.append((indent, cleaned.lstrip(" ")))

    if not lines:
        return None

    def parse_block(idx: int, min_indent: int) -> tuple[Any, int]:
        if idx >= len(lines):
            return None, idx
        if lines[idx][1].startswith("- ") or lines[idx][1] == "-":
            return parse_list(idx, lines[idx][0])
        return parse_dict(idx, lines[idx][0])

    def parse_list(idx: int, list_indent: int) -> tuple[list[Any], int]:
        result: list[Any] = []
        while idx < len(lines):
            indent, content = lines[idx]
            if indent < list_indent:
                break
            if indent > list_indent:
                break
            if not (content.startswith("- ") or content == "-"):
                break
            rest = content[1:].lstrip(" ")
            if not rest:
                idx += 1
                if idx < len(lines) and lines[idx][0] > list_indent:
                    item, idx = parse_block(idx, lines[idx][0])
                    result.append(item)
                else:
                    result.append(None)
                continue
            # Check for inline mapping start: `- Key: value`
            if ":" in rest and not rest.startswith(("'", '"', "[")):
                key_part, sep, val_part = rest.partition(":")
                if re.match(r"^[A-Za-z0-9_.-]+$", key_part.strip()) and (
                    val_part == "" or val_part.startswith(" ")
                ):
                    item_dict: dict[str, Any] = {}
                    key = key_part.strip()
                    val_str = val_part.strip()
                    idx += 1
                    if val_str:
                        item_dict[key] = _parse_scalar(val_str)
                    elif idx < len(lines) and lines[idx][0] > list_indent:
                        nested, idx = parse_block(idx, lines[idx][0])
                        item_dict[key] = nested
                    else:
                        item_dict[key] = None
                    # Consume subsequent keys belonging to this list-item mapping.
                    if idx < len(lines) and lines[idx][0] > list_indent:
                        extra_indent = lines[idx][0]
                        while idx < len(lines) and lines[idx][0] == extra_indent:
                            c = lines[idx][1]
                            if c.startswith("- "):
                                break
                            k, _, v = c.partition(":")
                            k = k.strip()
                            v = v.strip()
                            idx += 1
                            if v:
                                item_dict[k] = _parse_scalar(v)
                            elif idx < len(lines) and lines[idx][0] > extra_indent:
                                nested, idx = parse_block(idx, lines[idx][0])
                                item_dict[k] = nested
                            else:
                                item_dict[k] = None
                    result.append(item_dict)
                    continue
            result.append(_parse_scalar(rest))
            idx += 1
        return result, idx

    def parse_dict(idx: int, dict_indent: int) -> tuple[dict[str, Any], int]:
        result: dict[str, Any] = {}
        while idx < len(lines):
            indent, content = lines[idx]
            if indent < dict_indent or indent > dict_indent:
                break
            if content.startswith("- "):
                break
            if ":" not in content:
                idx += 1
                continue
            key_part, _, val_part = content.partition(":")
            key = key_part.strip()
            val_str = val_part.strip()
            idx += 1
            if val_str:
                result[key] = _parse_scalar(val_str)
            elif idx < len(lines) and lines[idx][0] > dict_indent:
                nested, idx = parse_block(idx, lines[idx][0])
                result[key] = nested
            else:
                result[key] = None
        return result, idx

    parsed, _ = parse_block(0, 0)
    return parsed


def normalize_args(args: str | None) -> str:
    if not args:
        return '"{rom_path}"'
    out = args.strip()
    for src, dst in PLACEHOLDER_MAP:
        out = out.replace(src, dst)
    return out


def normalize_ext(raw: Any) -> str | None:
    if not isinstance(raw, str):
        return None
    ext = raw.strip().lower().lstrip(".")
    if not ext or ext in ("<none>", "<dir>", "/"):
        return None
    if not VALID_EXT_RE.match(ext):
        return None
    return f".{ext}"


def dedupe_preserve(items: list[str]) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    for item in items:
        if item not in seen:
            seen.add(item)
            out.append(item)
    return out


def fallback_platform_name(pid: str) -> str:
    return pid.replace("_", " ").replace("-", " ").title()


def pick_default_args(profiles: list[dict[str, Any]]) -> str:
    """Choose the best representative StartupArguments across an emulator's profiles."""
    # 1. Prefer a profile literally named "Default" that uses {ImagePath}
    for prof in profiles:
        name = str(prof.get("Name") or "").strip().lower()
        args = prof.get("StartupArguments")
        if name == "default" and isinstance(args, str) and args.strip():
            if "{ImagePath}" in args or "{ImageName" in args:
                return normalize_args(args)
    # 2. Any profile that uses {ImagePath}
    for prof in profiles:
        args = prof.get("StartupArguments")
        if isinstance(args, str) and "{ImagePath}" in args:
            return normalize_args(args)
    # 3. Any profile named "Default" with non-empty StartupArguments
    for prof in profiles:
        name = str(prof.get("Name") or "").strip().lower()
        args = prof.get("StartupArguments")
        if name == "default" and isinstance(args, str) and args.strip():
            return normalize_args(args)
    # 4. First profile with non-empty StartupArguments
    for prof in profiles:
        args = prof.get("StartupArguments")
        if isinstance(args, str) and args.strip():
            return normalize_args(args)
    return '"{rom_path}"'


def compile_database(repo_dir: pathlib.Path) -> dict[str, Any]:
    emu_root = repo_dir / "source" / "Playnite" / "Emulation"
    platforms_path = emu_root / "Platforms.yaml"
    emulators_dir = emu_root / "Emulators"

    if not platforms_path.exists() or not emulators_dir.is_dir():
        raise FileNotFoundError(
            f"Expected Playnite emulation files under {emu_root}"
        )

    commit = (
        subprocess.check_output(["git", "-C", str(repo_dir), "rev-parse", "HEAD"])
        .decode("utf-8")
        .strip()
    )

    platforms_raw = _parse_yaml_lines(platforms_path.read_text(encoding="utf-8-sig"))
    platform_map: dict[str, str] = {}
    if isinstance(platforms_raw, list):
        for entry in platforms_raw:
            if isinstance(entry, dict) and entry.get("Id") and entry.get("Name"):
                platform_map[str(entry["Id"]).strip()] = str(entry["Name"]).strip()

    emulators: list[dict[str, Any]] = []
    for yaml_path in sorted(emulators_dir.glob("*/emulator.yaml"), key=lambda p: p.parent.name.lower()):
        data = _parse_yaml_lines(yaml_path.read_text(encoding="utf-8-sig"))
        if not isinstance(data, dict):
            continue

        emu_id = str(data.get("Id") or yaml_path.parent.name).strip().lower()
        emu_name = str(data.get("Name") or yaml_path.parent.name).strip()
        website_raw = data.get("Website")
        website = str(website_raw).strip() if isinstance(website_raw, str) and website_raw.strip() else None

        raw_profiles = data.get("Profiles")
        if not isinstance(raw_profiles, list):
            continue
        valid_profiles = [p for p in raw_profiles if isinstance(p, dict) and (p.get("Name") or p.get("StartupExecutable") or p.get("Platforms"))]
        if not valid_profiles:
            continue

        exe_patterns: list[str] = []
        platforms: list[str] = []
        file_extensions: list[str] = []

        for prof in valid_profiles:
            exe = prof.get("StartupExecutable")
            if isinstance(exe, str) and exe.strip():
                exe_patterns.append(exe.strip())

            prof_platforms = prof.get("Platforms")
            if isinstance(prof_platforms, list):
                for pid in prof_platforms:
                    if isinstance(pid, str) and pid.strip():
                        key = pid.strip()
                        platforms.append(platform_map.get(key, fallback_platform_name(key)))

            prof_exts = prof.get("ImageExtensions")
            if isinstance(prof_exts, list):
                for raw_ext in prof_exts:
                    norm = normalize_ext(raw_ext)
                    if norm:
                        file_extensions.append(norm)

        update_repo = UPDATE_REPOS.get(emu_id)

        emulators.append(
            {
                "id": emu_id,
                "name": emu_name,
                "website": website,
                "exe_patterns": dedupe_preserve(exe_patterns),
                "product_name_hints": [emu_name],
                "default_args": pick_default_args(valid_profiles),
                "platforms": dedupe_preserve(platforms),
                "file_extensions": dedupe_preserve(file_extensions),
                "update_repo": update_repo,
            }
        )

    return {
        "source": PLAYNITE_SOURCE_URL,
        "repo_commit": commit,
        "emulator_count": len(emulators),
        "emulators": emulators,
    }


def clone_playnite_sparse(dest: pathlib.Path) -> None:
    subprocess.check_call(
        [
            "git",
            "clone",
            "--depth",
            "1",
            "--filter=blob:none",
            "--sparse",
            PLAYNITE_REPO_URL,
            str(dest),
        ]
    )
    subprocess.check_call(
        ["git", "-C", str(dest), "sparse-checkout", "set", "source/Playnite/Emulation"]
    )


def main() -> int:
    repo_root = pathlib.Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--repo-dir",
        type=pathlib.Path,
        default=None,
        help="Path to an existing Playnite sparse checkout (if omitted, clones to a temp dir).",
    )
    parser.add_argument(
        "--output",
        type=pathlib.Path,
        default=repo_root / "src-tauri" / "resources" / "emulators.json",
        help="Output JSON file path.",
    )
    args = parser.parse_args()

    if args.repo_dir is not None:
        db = compile_database(args.repo_dir)
    else:
        with tempfile.TemporaryDirectory(prefix="playnite-emu-") as tmp:
            tmp_path = pathlib.Path(tmp) / "Playnite"
            clone_playnite_sparse(tmp_path)
            db = compile_database(tmp_path)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(db, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Wrote {db['emulator_count']} emulators from commit {db['repo_commit'][:12]} to {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
