use crate::models::{Emulator, GameSource, RetroArchCoreInfo};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn strip_vendor_prefix(s: &str) -> &str {
    for prefix in [
        "nintendo ",
        "sony ",
        "sega ",
        "microsoft ",
        "nec ",
        "snk ",
        "atari ",
        "bandai ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    s
}

pub(super) fn canonical_platform_alias(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    // Match full names before stripping vendor prefixes so "nintendo entertainment system"
    // and "nintendo 64" aren't truncated to "entertainment system" / "64".
    match lower.as_str() {
        "nintendo entertainment system" => return "nes".to_string(),
        "super nintendo entertainment system" => return "snes".to_string(),
        "nintendo 64" => return "nintendo 64".to_string(),
        "nintendo ds" => return "nintendo ds".to_string(),
        "nintendo 3ds" => return "nintendo 3ds".to_string(),
        "nintendo wii" => return "nintendo wii".to_string(),
        "nintendo wii u" => return "nintendo wii u".to_string(),
        "nintendo switch" => return "nintendo switch".to_string(),
        "nintendo virtual boy" => return "virtual boy".to_string(),
        _ => {}
    }
    let stripped = strip_vendor_prefix(&lower);
    match stripped {
        "gba" | "game boy advance" => "game boy advance".to_string(),
        "gb" | "game boy" => "game boy".to_string(),
        "gbc" | "game boy color" => "game boy color".to_string(),
        "snes" | "super nintendo entertainment system" | "super nintendo" | "super nes" => {
            "snes".to_string()
        }
        "nes" | "nintendo entertainment system" => "nes".to_string(),
        "fds" | "family computer disk system" | "famicom disk system" => {
            "family computer disk system".to_string()
        }
        "ps1" | "psx" | "playstation" => "playstation".to_string(),
        "ps2" | "playstation 2" => "playstation 2".to_string(),
        "ps3" | "playstation 3" => "playstation 3".to_string(),
        "ps4" | "playstation 4" => "playstation 4".to_string(),
        "psp" | "playstation portable" => "playstation portable".to_string(),
        "ps vita" | "psvita" | "vita" | "playstation vita" => "playstation vita".to_string(),
        "n64" | "nintendo 64" => "nintendo 64".to_string(),
        "nds" | "ds" | "nintendo ds" => "nintendo ds".to_string(),
        "3ds" | "nintendo 3ds" => "nintendo 3ds".to_string(),
        "gc" | "gamecube" => "gamecube".to_string(),
        "wii" | "nintendo wii" => "nintendo wii".to_string(),
        "wii u" | "wiiu" | "nintendo wii u" => "nintendo wii u".to_string(),
        "switch" | "nintendo switch" => "nintendo switch".to_string(),
        "vb" | "virtual boy" | "nintendo virtual boy" => "virtual boy".to_string(),
        "md" | "mega drive" | "genesis" => "genesis".to_string(),
        "sms" | "master system" => "master system".to_string(),
        "gg" | "game gear" => "game gear".to_string(),
        "sg-1000" | "sg1000" => "sg-1000".to_string(),
        "32x" => "32x".to_string(),
        "sega cd" | "mega cd" => "sega cd".to_string(),
        "saturn" => "saturn".to_string(),
        "dreamcast" => "dreamcast".to_string(),
        "turbografx-16" | "turbografx 16" | "tg16" | "tg-16" | "pc engine" => {
            "turbografx-16".to_string()
        }
        "turbografx-cd" | "turbografx cd" | "pc engine cd" | "tg-cd" => {
            "turbografx-cd".to_string()
        }
        "supergrafx" => "supergrafx".to_string(),
        "pc-fx" | "pcfx" => "pc-fx".to_string(),
        "neo geo" | "neo geo aes" | "neo geo mvs" | "neogeo" => "neo geo".to_string(),
        "ngp" | "neo geo pocket" => "neo geo pocket".to_string(),
        "ngc" | "neo geo pocket color" => "neo geo pocket color".to_string(),
        "ws" | "wonderswan" => "wonderswan".to_string(),
        "wsc" | "wonderswan color" => "wonderswan color".to_string(),
        "3do" | "3do interactive multiplayer" => "3do".to_string(),
        "xbox" => "xbox".to_string(),
        "xbox 360" | "x360" => "xbox 360".to_string(),
        "c64" | "commodore 64" => "commodore 64".to_string(),
        "amiga" | "commodore amiga" => "amiga".to_string(),
        "msx" => "msx".to_string(),
        "msx2" => "msx2".to_string(),
        "dos" | "pc (dos)" | "ms-dos" => "pc (dos)".to_string(),
        "colecovision" | "coleco colecovision" => "colecovision".to_string(),
        "intellivision" | "mattel intellivision" => "intellivision".to_string(),
        "zx spectrum" | "sinclair zx spectrum" => "zx spectrum".to_string(),
        other => other.to_string(),
    }
}

/// Resolves the effective launch arguments template for an emulator source:
/// 1. `source.launch_args` if non-empty.
/// 2. Matching profile in `emu.platforms` (exact `id` vs `source.emulator_profile_id`,
///    then case-insensitive/aliased `platform_name` vs `source.platform_label`) if its
///    `launch_args_template` is non-empty.
/// 3. Fallback to `emu.launch_args_template`.
pub fn resolve_emulator_launch_template<'a>(source: &'a GameSource, emu: &'a Emulator) -> &'a str {
    if let Some(args) = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return args;
    }

    if let Some(ref platforms) = emu.platforms {
        if let Some(profile_id) = source
            .emulator_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| p.id == profile_id)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }
        }

        let target_raw = source.platform_label.trim().to_ascii_lowercase();
        let target_canon = canonical_platform_alias(&target_raw);

        // Exact case-insensitive platform_name match first
        if !target_raw.is_empty() {
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| p.platform_name.trim().to_ascii_lowercase() == target_raw)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }

            // Vendor-prefix stripped / alias match
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| canonical_platform_alias(&p.platform_name) == target_canon)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }
        }
    }

    emu.launch_args_template.as_str()
}

struct RetroArchCoreDef {
    id: &'static str,
    name: &'static str,
    core_file: &'static str,
    platforms: &'static [&'static str],
    file_extensions: &'static [&'static str],
}

const RETROARCH_CORES: &[RetroArchCoreDef] = &[
    // Nintendo
    RetroArchCoreDef {
        id: "mgba_libretro",
        name: "mGBA",
        core_file: "mgba_libretro.dll",
        platforms: &[
            "Nintendo Game Boy Advance",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".gba", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "vbam_libretro",
        name: "VBA-M",
        core_file: "vbam_libretro.dll",
        platforms: &[
            "Nintendo Game Boy Advance",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".gba", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "gambatte_libretro",
        name: "Gambatte",
        core_file: "gambatte_libretro.dll",
        platforms: &["Nintendo Game Boy", "Nintendo Game Boy Color"],
        file_extensions: &[".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "sameboy_libretro",
        name: "SameBoy",
        core_file: "sameboy_libretro.dll",
        platforms: &["Nintendo Game Boy", "Nintendo Game Boy Color"],
        file_extensions: &[".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "snes9x_libretro",
        name: "Snes9x",
        core_file: "snes9x_libretro.dll",
        platforms: &["Nintendo SNES"],
        file_extensions: &[".sfc", ".smc", ".swc", ".fig", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "bsnes_libretro",
        name: "bsnes",
        core_file: "bsnes_libretro.dll",
        platforms: &["Nintendo SNES"],
        file_extensions: &[".sfc", ".smc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mesen-s_libretro",
        name: "Mesen-S",
        core_file: "mesen-s_libretro.dll",
        platforms: &[
            "Nintendo SNES",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".sfc", ".smc", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mesen_libretro",
        name: "Mesen",
        core_file: "mesen_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
            "Nintendo SNES",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
            "NEC TurboGrafx-16",
            "NEC TurboGrafx-CD",
            "NEC SuperGrafx",
        ],
        file_extensions: &[
            ".nes", ".fds", ".unf", ".unif", ".sfc", ".smc", ".gb", ".gbc", ".pce", ".sgx",
            ".cue", ".chd", ".zip", ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "fceumm_libretro",
        name: "FCEUmm",
        core_file: "fceumm_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
        ],
        file_extensions: &[".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "nestopia_libretro",
        name: "Nestopia UE",
        core_file: "nestopia_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
        ],
        file_extensions: &[".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mupen64plus_next_libretro",
        name: "Mupen64Plus-Next",
        core_file: "mupen64plus_next_libretro.dll",
        platforms: &["Nintendo 64"],
        file_extensions: &[".n64", ".z64", ".v64", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "parallel_n64_libretro",
        name: "ParaLLEl N64",
        core_file: "parallel_n64_libretro.dll",
        platforms: &["Nintendo 64"],
        file_extensions: &[".n64", ".z64", ".v64", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "melondsds_libretro",
        name: "melonDS DS",
        core_file: "melondsds_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".dsi", ".ids", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "melonds_libretro",
        name: "melonDS (Legacy)",
        core_file: "melonds_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".dsi", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "desmume_libretro",
        name: "DeSmuME",
        core_file: "desmume_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "citra_libretro",
        name: "Citra",
        core_file: "citra_libretro.dll",
        platforms: &["Nintendo 3DS"],
        file_extensions: &[".3ds", ".cci", ".cxi", ".cia", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "dolphin_libretro",
        name: "Dolphin",
        core_file: "dolphin_libretro.dll",
        platforms: &["Nintendo GameCube", "Nintendo Wii"],
        file_extensions: &[
            ".iso", ".gcm", ".gcz", ".rvz", ".wbfs", ".ciso", ".wia", ".tgc", ".wad", ".dol",
            ".elf", ".m3u",
        ],
    },
    RetroArchCoreDef {
        id: "mednafen_vb_libretro",
        name: "Beetle VB",
        core_file: "mednafen_vb_libretro.dll",
        platforms: &["Nintendo Virtual Boy"],
        file_extensions: &[".vb", ".vboy", ".zip", ".7z"],
    },
    // Sony
    RetroArchCoreDef {
        id: "swanstation_libretro",
        name: "SwanStation",
        core_file: "swanstation_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "mednafen_psx_hw_libretro",
        name: "Beetle PSX HW",
        core_file: "mednafen_psx_hw_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "pcsx_rearmed_libretro",
        name: "PCSX ReARMed",
        core_file: "pcsx_rearmed_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "pcsx2_libretro",
        name: "LRPS2 / PCSX2",
        core_file: "pcsx2_libretro.dll",
        platforms: &["Sony PlayStation 2"],
        file_extensions: &[".iso", ".chd", ".cso", ".gz", ".bin", ".cue", ".m3u"],
    },
    RetroArchCoreDef {
        id: "ppsspp_libretro",
        name: "PPSSPP",
        core_file: "ppsspp_libretro.dll",
        platforms: &["Sony PlayStation Portable"],
        file_extensions: &[".iso", ".cso", ".chd", ".pbp", ".elf"],
    },
    // Sega
    RetroArchCoreDef {
        id: "genesis_plus_gx_libretro",
        name: "Genesis Plus GX",
        core_file: "genesis_plus_gx_libretro.dll",
        platforms: &[
            "Sega Genesis",
            "Sega Master System",
            "Sega Game Gear",
            "Sega CD",
            "Sega SG-1000",
        ],
        file_extensions: &[
            ".md", ".gen", ".smd", ".sms", ".gg", ".sg", ".chd", ".cue", ".bin", ".m3u", ".zip",
            ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "picodrive_libretro",
        name: "PicoDrive",
        core_file: "picodrive_libretro.dll",
        platforms: &[
            "Sega Genesis",
            "Sega 32X",
            "Sega CD",
            "Sega Master System",
        ],
        file_extensions: &[
            ".md", ".gen", ".smd", ".32x", ".sms", ".chd", ".cue", ".bin", ".m3u", ".zip", ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "mednafen_saturn_libretro",
        name: "Beetle Saturn",
        core_file: "mednafen_saturn_libretro.dll",
        platforms: &["Sega Saturn"],
        file_extensions: &[".chd", ".cue", ".bin", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "kronos_libretro",
        name: "Kronos",
        core_file: "kronos_libretro.dll",
        platforms: &["Sega Saturn"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "flycast_libretro",
        name: "Flycast",
        core_file: "flycast_libretro.dll",
        platforms: &["Sega Dreamcast", "Arcade"],
        file_extensions: &[".chd", ".cdi", ".gdi", ".cue", ".m3u", ".zip", ".7z"],
    },
    // NEC / SNK / Bandai / Atari / Misc / Computer / Arcade
    RetroArchCoreDef {
        id: "mednafen_pce_libretro",
        name: "Beetle PCE",
        core_file: "mednafen_pce_libretro.dll",
        platforms: &[
            "NEC TurboGrafx-16",
            "NEC TurboGrafx-CD",
            "NEC SuperGrafx",
        ],
        file_extensions: &[".pce", ".sgx", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_pce_fast_libretro",
        name: "Beetle PCE Fast",
        core_file: "mednafen_pce_fast_libretro.dll",
        platforms: &["NEC TurboGrafx-16", "NEC TurboGrafx-CD"],
        file_extensions: &[".pce", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_pcfx_libretro",
        name: "Beetle PC-FX",
        core_file: "mednafen_pcfx_libretro.dll",
        platforms: &["NEC PC-FX"],
        file_extensions: &[".chd", ".cue", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "mednafen_ngp_libretro",
        name: "Beetle NeoPop",
        core_file: "mednafen_ngp_libretro.dll",
        platforms: &["SNK Neo Geo Pocket", "SNK Neo Geo Pocket Color"],
        file_extensions: &[".ngp", ".ngc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_wswan_libretro",
        name: "Beetle WonderSwan",
        core_file: "mednafen_wswan_libretro.dll",
        platforms: &["Bandai WonderSwan", "Bandai WonderSwan Color"],
        file_extensions: &[".ws", ".wsc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "fbneo_libretro",
        name: "FinalBurn Neo",
        core_file: "fbneo_libretro.dll",
        platforms: &["Arcade", "SNK Neo Geo AES"],
        file_extensions: &[".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mame_libretro",
        name: "MAME",
        core_file: "mame_libretro.dll",
        platforms: &["Arcade"],
        file_extensions: &[".zip", ".7z", ".chd"],
    },
    RetroArchCoreDef {
        id: "stella_libretro",
        name: "Stella",
        core_file: "stella_libretro.dll",
        platforms: &["Atari 2600"],
        file_extensions: &[".a26", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "atari800_libretro",
        name: "Atari800",
        core_file: "atari800_libretro.dll",
        platforms: &["Atari 5200", "Atari 8-bit"],
        file_extensions: &[".a52", ".atr", ".xex", ".xfd", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "prosystem_libretro",
        name: "ProSystem",
        core_file: "prosystem_libretro.dll",
        platforms: &["Atari 7800"],
        file_extensions: &[".a78", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_lynx_libretro",
        name: "Beetle Lynx",
        core_file: "mednafen_lynx_libretro.dll",
        platforms: &["Atari Lynx"],
        file_extensions: &[".lnx", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "handy_libretro",
        name: "Handy",
        core_file: "handy_libretro.dll",
        platforms: &["Atari Lynx"],
        file_extensions: &[".lnx", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "virtualjaguar_libretro",
        name: "Virtual Jaguar",
        core_file: "virtualjaguar_libretro.dll",
        platforms: &["Atari Jaguar"],
        file_extensions: &[".j64", ".jag", ".abs", ".cof", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "opera_libretro",
        name: "Opera",
        core_file: "opera_libretro.dll",
        platforms: &["3DO Interactive Multiplayer"],
        file_extensions: &[".chd", ".cue", ".iso", ".bin", ".m3u"],
    },
    RetroArchCoreDef {
        id: "dosbox_pure_libretro",
        name: "DOSBox Pure",
        core_file: "dosbox_pure_libretro.dll",
        platforms: &["PC (DOS)"],
        file_extensions: &[".zip", ".dosz", ".exe", ".com", ".bat", ".iso", ".cue"],
    },
    RetroArchCoreDef {
        id: "vice_x64_libretro",
        name: "VICE x64",
        core_file: "vice_x64_libretro.dll",
        platforms: &["Commodore 64"],
        file_extensions: &[".d64", ".d71", ".d81", ".t64", ".prg", ".tap", ".crt", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "puae_libretro",
        name: "PUAE",
        core_file: "puae_libretro.dll",
        platforms: &["Commodore Amiga", "Commodore Amiga CD32"],
        file_extensions: &[
            ".adf", ".dms", ".ipf", ".lha", ".hdf", ".cue", ".chd", ".iso", ".ccd", ".m3u",
            ".zip", ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "bluemsx_libretro",
        name: "blueMSX",
        core_file: "bluemsx_libretro.dll",
        platforms: &["Microsoft MSX", "Microsoft MSX2", "Coleco ColecoVision"],
        file_extensions: &[".rom", ".mx1", ".mx2", ".col", ".dsk", ".cas", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "gearcoleco_libretro",
        name: "Gearcoleco",
        core_file: "gearcoleco_libretro.dll",
        platforms: &["Coleco ColecoVision"],
        file_extensions: &[".col", ".cv", ".bin", ".rom", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "freeintv_libretro",
        name: "FreeIntv",
        core_file: "freeintv_libretro.dll",
        platforms: &["Mattel Intellivision"],
        file_extensions: &[".int", ".bin", ".rom", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "fuse_libretro",
        name: "Fuse",
        core_file: "fuse_libretro.dll",
        platforms: &["Sinclair ZX Spectrum"],
        file_extensions: &[".tzx", ".tap", ".z80", ".rzx", ".scl", ".trd", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "scummvm_libretro",
        name: "ScummVM",
        core_file: "scummvm_libretro.dll",
        platforms: &["PC (DOS)", "PC (Windows)"],
        file_extensions: &[".scummvm", ".zip", ".7z"],
    },
];

fn retroarch_core_args(core_file: &str) -> String {
    format!(r#"-f -L "{{EmulatorDir}}/cores/{core_file}" "{{rom_path}}""#)
}

fn clean_core_display_name(stem: &str) -> String {
    let base = stem
        .strip_suffix("_libretro")
        .or_else(|| stem.strip_suffix("_LIBRETRO"))
        .unwrap_or(stem);
    base.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lists curated RetroArch Libretro cores, marking those present under
/// `<parent_of_exe>/cores` as `installed = true` and appending any unknown
/// installed `*_libretro.*` cores found on disk.
pub fn list_retroarch_cores(executable_path: Option<&str>) -> Vec<RetroArchCoreInfo> {
    let mut installed_map: HashMap<String, String> = HashMap::new();

    if let Some(exe) = executable_path.map(str::trim).filter(|s| !s.is_empty()) {
        let cores_dir = Path::new(exe)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("cores"));

        if let Some(dir) = cores_dir {
            if dir.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let path = entry.path();
                        if !path.is_file() {
                            continue;
                        }
                        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let lower = file_name.to_ascii_lowercase();
                        let ext_ok = lower.ends_with(".dll")
                            || lower.ends_with(".so")
                            || lower.ends_with(".dylib");
                        if !ext_ok {
                            continue;
                        }
                        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        let stem_lower = stem.to_ascii_lowercase();
                        if stem_lower.ends_with("_libretro") {
                            installed_map.insert(stem_lower, file_name.to_string());
                        }
                    }
                }
            }
        }
    }

    let mut matched_stems: HashSet<String> = HashSet::new();
    let mut out: Vec<RetroArchCoreInfo> = RETROARCH_CORES
        .iter()
        .map(|def| {
            let key = def.id.to_ascii_lowercase();
            let found_file = installed_map.get(&key);
            let installed = found_file.is_some();
            if installed {
                matched_stems.insert(key);
            }
            let core_file = found_file
                .cloned()
                .unwrap_or_else(|| def.core_file.to_string());
            RetroArchCoreInfo {
                id: def.id.to_string(),
                name: def.name.to_string(),
                default_args: retroarch_core_args(&core_file),
                core_file,
                platforms: def.platforms.iter().map(|s| (*s).to_string()).collect(),
                file_extensions: def
                    .file_extensions
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                installed,
            }
        })
        .collect();

    for (stem_lower, file_name) in installed_map {
        if matched_stems.contains(&stem_lower) {
            continue;
        }
        let stem = Path::new(&file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&stem_lower);
        out.push(RetroArchCoreInfo {
            id: stem.to_string(),
            name: clean_core_display_name(stem),
            default_args: retroarch_core_args(&file_name),
            core_file: file_name,
            platforms: Vec::new(),
            file_extensions: vec![".zip".to_string(), ".7z".to_string()],
            installed: true,
        });
    }

    out.sort_by(|a, b| {
        b.installed
            .cmp(&a.installed)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    out
}
