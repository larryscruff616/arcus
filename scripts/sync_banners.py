#!/usr/bin/env python3
"""Sync platform banners from Banner Depot into Arcus resources and build manifest.json.

Source: https://famicomrade.github.io/ (https://github.com/famicomrade/famicomrade.github.io)

Default-banner policy (MANDATORY):
    Whenever EU / PAL regional variants exist (e.g., Mega Drive vs. Genesis,
    Europe Player's Choice, PSP Minis Europe), the EU variant is always chosen
    as ``default_banner``.
"""

from __future__ import annotations

import argparse
import html as html_lib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from PIL import Image

REPO_URL = "https://github.com/famicomrade/famicomrade.github.io.git"
SOURCE_URL = "https://famicomrade.github.io/"
DISPLAY_REPO_URL = "https://github.com/famicomrade/famicomrade.github.io"
IMAGE_EXTS = {".png", ".jpg", ".jpeg", ".webp"}

# Canonical platform normalization: raw alt/folder name (casefolded) -> (canonical_name, aliases)
NORMALIZE_MAP: Dict[str, Tuple[str, List[str]]] = {
    # PC Stores & Launchers
    "epic games store": ("Epic Games", ["Epic Games Store", "EGS"]),
    "gog store": ("GOG", ["GOG Store", "GOG Galaxy"]),
    "ea desktop": ("EA App", ["EA Desktop", "EA"]),
    "origin": ("Origin", ["EA Origin"]),
    "battle.net": ("Battle.net", ["Battle.Net", "Blizzard"]),
    "ubisoft connect": ("Ubisoft Connect", ["Ubisoft", "UPlay"]),
    "uplay": ("Ubisoft Connect", ["UPlay"]),
    "ubisoft": ("Ubisoft Connect", ["Ubisoft"]),
    "steam": ("Steam", ["Steam Deck"]),
    "pc game": ("PC", ["PC Game", "PC DVD-ROM Game"]),
    "pc dvd-rom game": ("PC", ["PC DVD-ROM Game"]),
    "xbox pc windows": ("Xbox PC", ["Xbox PC Windows"]),
    "microsoft store": ("Microsoft Store", ["Windows Store"]),
    "gamers gate": ("GamersGate", ["Gamers Gate"]),
    "firefox": ("Firefox", ["FireFox"]),
    "dmm/fanza": ("DMM / Fanza", ["DMM/Fanza", "DMM Fanza"]),
    "game.com": ("Game.com", ["Gamecom"]),
    # PlayStation
    "psx": ("PS1", ["PSX", "PlayStation", "PlayStation 1"]),
    "ps2": ("PS2", ["PlayStation 2"]),
    "ps3": ("PS3", ["PlayStation 3"]),
    "ps4": ("PS4", ["PlayStation 4"]),
    "ps5": ("PS5", ["PlayStation 5"]),
    "psp": ("PSP", ["PlayStation Portable"]),
    "psp minis": ("PSP Minis", ["PlayStation Minis"]),
    "ps vita": ("PS Vita", ["PlayStation Vita", "PSVita"]),
    "playstation now": ("PlayStation Now", ["PS Now"]),
    "pocketstation": ("PocketStation", []),
    # Nintendo
    "gamecube": ("GameCube", ["Nintendo GameCube", "NGC"]),
    "gamecube players choice": ("GameCube Player's Choice", ["GameCube Players Choice"]),
    "nintendo 64": ("N64", ["Nintendo 64"]),
    "nintendo 64 players choice": ("N64 Player's Choice", ["Nintendo 64 players choice"]),
    "nintendo 64dd": ("N64DD", ["Nintendo 64DD"]),
    "nintendo ds": ("Nintendo DS", ["NDS"]),
    "dsi": ("Nintendo DSi", ["DSi"]),
    "dsiware": ("Nintendo DSiWare", ["DSiWare"]),
    "3ds": ("3DS", ["Nintendo 3DS"]),
    "nes": ("NES", ["Nintendo Entertainment System"]),
    "snes": ("SNES", ["Super Nintendo", "Super Nintendo Entertainment System"]),
    "snes players choice": ("SNES Player's Choice", ["SNES Players Choice"]),
    "game boy advance": ("GBA", ["Game Boy Advance"]),
    "game boy color": ("GBC", ["Game Boy Color"]),
    "game boy": ("Game Boy", ["GB"]),
    "wii": ("Wii", ["Nintendo Wii"]),
    "wii u": ("Wii U", ["Nintendo Wii U"]),
    "wii ware": ("WiiWare", ["Wii Ware"]),
    "nintendo switch": ("Nintendo Switch", ["Switch"]),
    "nintendo switch 2": ("Nintendo Switch 2", ["Switch 2"]),
    "pokemon mini": ("Pokémon Mini", ["Pokemon Mini"]),
    # Sega (EU Default: Mega Drive merges Genesis)
    "mega drive": ("Mega Drive", ["Genesis", "Sega Mega Drive", "Sega Genesis"]),
    "genesis": ("Mega Drive", ["Genesis", "Sega Mega Drive", "Sega Genesis"]),
    "32x": ("Sega 32X", ["32X", "Mega Drive 32X"]),
    "mega drive 32x": ("Sega 32X", ["Mega Drive 32x", "32X"]),
    "sega saturn": ("Saturn", ["Sega Saturn"]),
    "dreamcast": ("Dreamcast", ["Sega Dreamcast"]),
    "master system": ("Master System", ["Sega Master System", "SMS"]),
    "game gear": ("Game Gear", ["Sega Game Gear"]),
    "sega cd": ("Mega-CD / Sega CD", ["Sega CD", "Mega-CD", "Mega CD"]),
    # Xbox
    "og xbox": ("Xbox", ["OG Xbox", "Original Xbox"]),
    "xbox": ("Xbox", ["OG Xbox", "Original Xbox"]),
    "xbox 360": ("Xbox 360", []),
    "xbox one": ("Xbox One", []),
    "xbox series x": ("Xbox Series X", []),
    "xbox series s": ("Xbox Series S", []),
    "xbox game pass": ("Xbox Game Pass", ["Game Pass"]),
    "project xcloud": ("Xbox Cloud Gaming", ["Project xCloud", "xCloud"]),
    # SNK
    "snk neo-geo": ("Neo Geo", ["SNK Neo-Geo", "Neo-Geo"]),
    "neo geo": ("Neo Geo", ["Neo-Geo"]),
    "neo-geo cd": ("Neo Geo CD", ["Neo-Geo CD"]),
    "neo geo mvs": ("Neo Geo MVS", []),
    "neo geo pocket": ("Neo Geo Pocket", ["NGP"]),
    "neo geo pocket color": ("Neo Geo Pocket Color", ["NGPC"]),
    # Misc normalization
    "colecovision": ("ColecoVision", ["Colecovision"]),
    "curseforge": ("CurseForge", ["Curseforge"]),
    "hyperscan": ("HyperScan", ["Hyper Scan"]),
    "intertron vc 4000": ("Interton VC 4000", ["Intertron VC 4000"]),
    "laseractive mega ld": ("LaserActive Mega LD", ["Laseractive Mega LD"]),
    "lan commander": ("LAN Commander", []),
    "romm": ("RomM", ["ROMM"]),
    "super a'can": ("Super A'Can", ["Super A'can"]),
    "sport vii": ("Sport Vii", []),
    "xavix port": ("XaviXPORT", ["Xavix port", "Xavix Port"]),
    "wordwall": ("Wordwall", []),
    "zoom platform": ("ZOOM Platform", []),
    "big fish games": ("Big Fish Games", []),
    "pico-8": ("PICO-8", ["Pico-8"]),
    "tic-80 tiny computer": ("TIC-80", ["TIC-80 Tiny Computer"]),
    "wasm-4": ("WASM-4", ["Wasm-4"]),
    "n64recomp launcher": ("N64Recomp Launcher", []),
    "scummvm": ("ScummVM", []),
}

# Override alt names for files missing, typo'd, or mis-tagged in index.html
FALLBACK_ALT: Dict[str, str] = {
    "image/Nintendo/3DS_VinnyStalck.png": "3DS",
    "image/Riot Games/Riot Games (alt)_kersalmassive.jpg": "Riot Games",
    "image/Xbox/xbox 360 platinum hits_MarMar.png": "Xbox 360 Platinum Hits",
    "image/Sega/32X_Jib.png": "32X",
}

# Known curated default banner filename substrings (lowercased) when no EU-specific
# regional flag breaks the tie, ensuring clean standard banners win over novelty ones.
PREFERRED_DEFAULTS: Dict[str, str] = {
    "Mega Drive": "mega drive_famicomrade",
    "PSP Minis": "psp minis europe_marmar",
    "GameCube Player's Choice": "gamecube players choice europe_marmar",
    "SNES": "snes_famicomrade",
    "NES": "nes_famicomrade",
    "N64": "nintendo 64_famicomrade",
    "GameCube": "gamecube_durradonxylles",
    "Wii": "wii_dpandl",
    "Wii U": "wii u_dpandl",
    "Nintendo Switch": "nintendo switch_kersalmassive",
    "GBA": "game boy advance_famicomrade",
    "Nintendo DS": "nintendo ds_dpandl",
    "3DS": "3ds_durradonxylles",
    "PS1": "psx_dpandl",
    "PS2": "ps2_dpandl",
    "PS3": "ps3_kersalmassive",
    "PS4": "ps4_gregnator",
    "PS5": "ps5_kersalmassive",
    "PSP": "psp_famicomrade",
    "Steam": "steam_dpandl",
    "Epic Games": "epic games store_dpandl",
    "GOG": "gog store_dpandl",
    "EA App": "ea desktop_kiwib5",
    "Ubisoft Connect": "ubisoft connect_gregnator",
    "Xbox": "xbox_dpandl",
    "Xbox 360": "xbox 360_kersalmassive",
    "Xbox One": "xbox one_gregnator",
    "PC": "pc game_famicomrade",
    "Dreamcast": "dreamcast_durradonxylles",
    "Saturn": "sega saturn_famicomrade",
}


def slugify(text: str) -> str:
    text = text.lower().strip()
    text = text.replace("'", "").replace("&", "and").replace("+", "plus").replace("/", "-")
    text = re.sub(r"[^a-z0-9]+", "-", text)
    text = re.sub(r"-+", "-", text).strip("-")
    return text or "unknown"


def detect_region(filename: str, raw_alt: str) -> str:
    stem_no_artist = filename.rsplit("_", 1)[0] if "_" in filename else filename
    hay = f"{stem_no_artist} {raw_alt}".lower()
    if any(k in hay for k in ("europe", "mega drive")) or re.search(r"\b(eu|pal)\b", hay):
        return "EU"
    if any(k in hay for k in ("genesis",)) or re.search(r"\b(us|usa|ntsc)\b", hay):
        return "US"
    if any(k in hay for k in ("japan", "super famicom", "pc-8801", "pc-9801")) or re.search(r"\b(jp|famicom)\b", hay):
        return "JP"
    return "Global"


def parse_artist_and_label(stem: str, platform_name: str, region: str) -> Tuple[str, str]:
    """Split a Banner Depot filename stem into (human_label, artist)."""
    artist = ""
    base = stem

    # Most filenames follow "<Name>_<Artist>" or "<Name>_<Artist> (alt)"
    trailing_paren = ""
    m_trail = re.match(r"^(.*?)\s*\(([^)]+)\)$", base)
    if m_trail and "_" in m_trail.group(1):
        base = m_trail.group(1).strip()
        trailing_paren = m_trail.group(2).strip()

    if "_" in base:
        left, right = base.rsplit("_", 1)
        # Heuristic: artist names rarely contain spaces and are not generic words like "2"
        if left.strip() and right.strip() and " " not in right.strip() and right.strip().lower() not in {"2", "pc", "game"}:
            base = left.strip()
            artist = right.strip()

    # Clean up redundant underscores inside base
    clean = re.sub(r"_+", " ", base).strip()
    if trailing_paren:
        clean = f"{clean} ({trailing_paren})"

    # Capitalize cleanly only if completely lowercase
    if clean == clean.lower():
        clean = " ".join(w.upper() if w in {"ps", "ps2", "ps3", "ps4", "ps5", "psp", "eu", "us", "pc", "dvd", "cd", "ld"} else w.capitalize() for w in clean.split())

    label = f"{clean} ({artist})" if artist else clean
    if region == "EU" and "eu" not in label.lower() and "europe" not in label.lower() and "mega drive" not in label.lower():
        label = f"{label} [EU]"
    return label, artist


def variant_priority(variant: Dict[str, str], platform_name: str) -> Tuple[int, int, int, int, int, int, str]:
    """Lower tuple wins as default_banner. EU ALWAYS takes precedence over US/JP."""
    stem = Path(variant["source_path"]).stem.lower()
    region = variant["region"]
    region_rank = {"EU": 0, "Global": 1, "JP": 2, "US": 3}.get(region, 2)

    preferred = PREFERRED_DEFAULTS.get(platform_name)
    pref_rank = 0 if (preferred and preferred in stem) else 1

    # Penalize secondary/special/alt variants unless the platform itself is that variant
    pname_low = platform_name.lower()
    is_special_penalty = 0
    if any(t in stem for t in ("(alt", " alt)", "alternate", " alt ", " alt1", " alt2")):
        is_special_penalty += 2
    if any(t in stem for t in ("left", "centered", "mid)", "silly", "huge", "gigaless", "halloween", "noname", "no name", "classic")):
        is_special_penalty += 3
    if ("greatest hits" in stem or "platinum hits" in stem) and "hits" not in pname_low:
        is_special_penalty += 4
    if "players choice" in stem and "choice" not in pname_low:
        is_special_penalty += 4
    if "deck" in stem and "deck" not in pname_low:
        is_special_penalty += 3
    if "shared library" in stem:
        is_special_penalty += 3
    if "dvd-rom" in stem and "dvd" not in pname_low:
        is_special_penalty += 2

    # Prefer PNG originals (usually crisp vector renders) and non-dark/light theme variants
    ext = Path(variant["source_path"]).suffix.lower()
    ext_rank = 0 if ext == ".png" else 1
    exact_len = len(stem)

    return (region_rank, pref_rank, is_special_penalty, ext_rank, exact_len, 0, stem)


def parse_index_html(repo_dir: Path) -> Dict[str, str]:
    """Parse index.html to map relative image paths to their alt names."""
    index_path = repo_dir / "index.html"
    mapping: Dict[str, str] = {}
    if not index_path.is_file():
        return mapping
    content = index_path.read_text(encoding="utf-8", errors="replace")
    for src, alt in re.findall(r'<img\s+[^>]*src="(image/[^"]+)"[^>]*alt="([^"]*)"', content):
        src_clean = html_lib.unescape(src).replace("\\", "/")
        alt_clean = html_lib.unescape(alt).strip()
        if src_clean.endswith(".pngpng"):
            src_clean = src_clean[:-3]
        if alt_clean:
            mapping[src_clean] = alt_clean
    return mapping


def normalize_platform(raw_alt: str, folder: str) -> Tuple[str, List[str]]:
    key = raw_alt.strip().casefold()
    if key in NORMALIZE_MAP:
        name, aliases = NORMALIZE_MAP[key]
        return name, list(aliases)
    return raw_alt.strip(), []


def convert_to_webp(src: Path, dst: Path, quality: int = 88) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    with Image.open(src) as im:
        if im.mode in ("RGBA", "LA") or (im.mode == "P" and "transparency" in im.info):
            im = im.convert("RGBA")
        elif im.mode != "RGB":
            im = im.convert("RGB")
        im.save(dst, format="WEBP", quality=quality, method=4)


@dataclass
class PlatformBucket:
    name: str
    category: str
    aliases: set[str] = field(default_factory=set)
    variants: List[Dict[str, str]] = field(default_factory=list)


def sync(repo_dir: Path, out_dir: Path, quality: int = 88) -> Dict[str, object]:
    image_root = repo_dir / "image"
    if not image_root.is_dir():
        raise FileNotFoundError(f"Expected image/ directory in {repo_dir}")

    commit_sha = subprocess.check_output(
        ["git", "-C", str(repo_dir), "rev-parse", "HEAD"], text=True
    ).strip()

    alt_map = parse_index_html(repo_dir)
    alt_map.update(FALLBACK_ALT)

    images_out = out_dir / "images"
    if images_out.exists():
        shutil.rmtree(images_out)
    images_out.mkdir(parents=True, exist_ok=True)

    buckets: Dict[str, PlatformBucket] = {}
    used_relpaths: set[str] = set()
    total_banners = 0

    for folder_path in sorted(p for p in image_root.iterdir() if p.is_dir()):
        folder_name = folder_path.name
        for file_path in sorted(p for p in folder_path.iterdir() if p.is_file()):
            if file_path.suffix.lower() not in IMAGE_EXTS:
                continue
            rel_src = f"image/{folder_name}/{file_path.name}"
            raw_alt = alt_map.get(rel_src)
            if not raw_alt:
                # Derive from filename prefix before underscore
                raw_alt = file_path.stem.split("_")[0].strip() or folder_name

            norm_name, aliases = normalize_platform(raw_alt, folder_name)
            norm_slug = slugify(norm_name)

            if norm_slug not in buckets:
                buckets[norm_slug] = PlatformBucket(
                    name=norm_name,
                    category=folder_name,
                )
            bucket = buckets[norm_slug]
            if raw_alt != norm_name:
                bucket.aliases.add(raw_alt)
            for a in aliases:
                if a != norm_name:
                    bucket.aliases.add(a)

            file_slug = slugify(file_path.stem)
            rel_out = f"images/{norm_slug}/{file_slug}.webp"
            counter = 2
            while rel_out in used_relpaths:
                rel_out = f"images/{norm_slug}/{file_slug}-{counter}.webp"
                counter += 1
            used_relpaths.add(rel_out)

            convert_to_webp(file_path, out_dir / rel_out, quality=quality)

            region = detect_region(file_path.name, raw_alt)
            label, artist = parse_artist_and_label(file_path.stem, norm_name, region)
            variant: Dict[str, str] = {
                "file": rel_out,
                "label": label,
                "region": region,
                "source_path": rel_src,
            }
            if artist:
                variant["artist"] = artist
            bucket.variants.append(variant)
            total_banners += 1

    platforms_out: List[Dict[str, object]] = []
    for slug in sorted(buckets.keys()):
        bucket = buckets[slug]
        # Sort variants with EU default first, then clean defaults, then alphabetical
        bucket.variants.sort(key=lambda v: variant_priority(v, bucket.name))
        default_banner = bucket.variants[0]["file"]
        entry: Dict[str, object] = {
            "id": slug,
            "name": bucket.name,
            "category": bucket.category,
            "default_banner": default_banner,
            "aliases": sorted(bucket.aliases),
            "variants": bucket.variants,
        }
        platforms_out.append(entry)

    platforms_out.sort(key=lambda p: str(p["name"]).casefold())

    manifest: Dict[str, object] = {
        "source_url": SOURCE_URL,
        "repo_url": DISPLAY_REPO_URL,
        "repo_commit": commit_sha,
        "default_region": "EU",
        "format": "webp",
        "platform_count": len(platforms_out),
        "banner_count": total_banners,
        "platforms": platforms_out,
    }

    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description="Sync Banner Depot assets into Arcus resources.")
    parser.add_argument(
        "--repo-dir",
        type=Path,
        default=None,
        help="Path to an existing Banner Depot git clone. If omitted, shallow-clones into a temp dir.",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "src-tauri" / "resources" / "banners",
        help="Destination directory for banners and manifest.json.",
    )
    parser.add_argument("--quality", type=int, default=88, help="WebP quality (1-100).")
    parser.add_argument(
        "--cleanup",
        action="store_true",
        help="Remove --repo-dir after syncing (useful after cloning to /tmp/banner-depot).",
    )
    args = parser.parse_args()

    temp_dir: Optional[tempfile.TemporaryDirectory[str]] = None
    repo_dir = args.repo_dir
    if repo_dir is None:
        temp_dir = tempfile.TemporaryDirectory(prefix="banner-depot-")
        repo_dir = Path(temp_dir.name)
        print(f"Cloning {REPO_URL} -> {repo_dir}")
        subprocess.check_call(["git", "clone", "--depth", "1", REPO_URL, str(repo_dir)])

    try:
        manifest = sync(repo_dir, args.out_dir, quality=args.quality)
        print(
            f"Synced {manifest['banner_count']} banners across "
            f"{manifest['platform_count']} platforms (commit {manifest['repo_commit'][:12]})"
        )
    finally:
        if temp_dir is not None:
            temp_dir.cleanup()
        elif args.cleanup and repo_dir.exists():
            shutil.rmtree(repo_dir)
    return 0


if __name__ == "__main__":
    sys.exit(main())
