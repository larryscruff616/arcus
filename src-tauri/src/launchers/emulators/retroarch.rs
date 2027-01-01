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
    let non_empty = |opt: Option<&'a str>| opt.map(str::trim).filter(|s| !s.is_empty());
    if let Some(args) = non_empty(source.launch_args.as_deref()) {
        return args;
    }

    if let Some(ref platforms) = emu.platforms {
        let find_tmpl = |pred: &dyn Fn(&crate::models::EmulatorPlatform) -> bool| {
            platforms
                .iter()
                .find(|p| pred(p))
                .and_then(|p| non_empty(p.launch_args_template.as_deref()))
        };

        if let Some(profile_id) = non_empty(source.emulator_profile_id.as_deref()) {
            if let Some(tmpl) = find_tmpl(&|p| p.id == profile_id) {
                return tmpl;
            }
        }

        let target_raw = source.platform_label.trim().to_ascii_lowercase();
        if !target_raw.is_empty() {
            let target_canon = canonical_platform_alias(&target_raw);
            if let Some(tmpl) = find_tmpl(&|p| p.platform_name.trim().to_ascii_lowercase() == target_raw)
                .or_else(|| find_tmpl(&|p| canonical_platform_alias(&p.platform_name) == target_canon))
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

macro_rules! core {
    ($id:literal, $name:literal, [$($plat:literal),* $(,)?], [$($ext:literal),* $(,)?]) => {
        RetroArchCoreDef {
            id: $id,
            name: $name,
            core_file: concat!($id, ".dll"),
            platforms: &[$($plat),*],
            file_extensions: &[$($ext),*],
        }
    };
}

const RETROARCH_CORES: &[RetroArchCoreDef] = &[
    // Nintendo
    core!("mgba_libretro", "mGBA", ["Nintendo Game Boy Advance", "Nintendo Game Boy", "Nintendo Game Boy Color"], [".gba", ".gb", ".gbc", ".zip", ".7z"]),
    core!("vbam_libretro", "VBA-M", ["Nintendo Game Boy Advance", "Nintendo Game Boy", "Nintendo Game Boy Color"], [".gba", ".gb", ".gbc", ".zip", ".7z"]),
    core!("gambatte_libretro", "Gambatte", ["Nintendo Game Boy", "Nintendo Game Boy Color"], [".gb", ".gbc", ".zip", ".7z"]),
    core!("sameboy_libretro", "SameBoy", ["Nintendo Game Boy", "Nintendo Game Boy Color"], [".gb", ".gbc", ".zip", ".7z"]),
    core!("snes9x_libretro", "Snes9x", ["Nintendo SNES"], [".sfc", ".smc", ".swc", ".fig", ".zip", ".7z"]),
    core!("bsnes_libretro", "bsnes", ["Nintendo SNES"], [".sfc", ".smc", ".zip", ".7z"]),
    core!("mesen-s_libretro", "Mesen-S", ["Nintendo SNES", "Nintendo Game Boy", "Nintendo Game Boy Color"], [".sfc", ".smc", ".gb", ".gbc", ".zip", ".7z"]),
    core!("mesen_libretro", "Mesen", ["Nintendo Entertainment System", "Nintendo Family Computer Disk System", "Nintendo SNES", "Nintendo Game Boy", "Nintendo Game Boy Color", "NEC TurboGrafx-16", "NEC TurboGrafx-CD", "NEC SuperGrafx"], [".nes", ".fds", ".unf", ".unif", ".sfc", ".smc", ".gb", ".gbc", ".pce", ".sgx", ".cue", ".chd", ".zip", ".7z"]),
    core!("fceumm_libretro", "FCEUmm", ["Nintendo Entertainment System", "Nintendo Family Computer Disk System"], [".nes", ".fds", ".unf", ".unif", ".zip", ".7z"]),
    core!("nestopia_libretro", "Nestopia UE", ["Nintendo Entertainment System", "Nintendo Family Computer Disk System"], [".nes", ".fds", ".unf", ".unif", ".zip", ".7z"]),
    core!("mupen64plus_next_libretro", "Mupen64Plus-Next", ["Nintendo 64"], [".n64", ".z64", ".v64", ".zip", ".7z"]),
    core!("parallel_n64_libretro", "ParaLLEl N64", ["Nintendo 64"], [".n64", ".z64", ".v64", ".zip", ".7z"]),
    core!("melondsds_libretro", "melonDS DS", ["Nintendo DS"], [".nds", ".dsi", ".ids", ".zip", ".7z"]),
    core!("melonds_libretro", "melonDS (Legacy)", ["Nintendo DS"], [".nds", ".dsi", ".zip", ".7z"]),
    core!("desmume_libretro", "DeSmuME", ["Nintendo DS"], [".nds", ".zip", ".7z"]),
    core!("citra_libretro", "Citra", ["Nintendo 3DS"], [".3ds", ".cci", ".cxi", ".cia", ".zip", ".7z"]),
    core!("dolphin_libretro", "Dolphin", ["Nintendo GameCube", "Nintendo Wii"], [".iso", ".gcm", ".gcz", ".rvz", ".wbfs", ".ciso", ".wia", ".tgc", ".wad", ".dol", ".elf", ".m3u"]),
    core!("mednafen_vb_libretro", "Beetle VB", ["Nintendo Virtual Boy"], [".vb", ".vboy", ".zip", ".7z"]),
    // Sony
    core!("swanstation_libretro", "SwanStation", ["Sony PlayStation"], [".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"]),
    core!("mednafen_psx_hw_libretro", "Beetle PSX HW", ["Sony PlayStation"], [".chd", ".cue", ".bin", ".pbp", ".m3u"]),
    core!("pcsx_rearmed_libretro", "PCSX ReARMed", ["Sony PlayStation"], [".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"]),
    core!("pcsx2_libretro", "LRPS2 / PCSX2", ["Sony PlayStation 2"], [".iso", ".chd", ".cso", ".gz", ".bin", ".cue", ".m3u"]),
    core!("ppsspp_libretro", "PPSSPP", ["Sony PlayStation Portable"], [".iso", ".cso", ".chd", ".pbp", ".elf"]),
    // Sega
    core!("genesis_plus_gx_libretro", "Genesis Plus GX", ["Sega Genesis", "Sega Master System", "Sega Game Gear", "Sega CD", "Sega SG-1000"], [".md", ".gen", ".smd", ".sms", ".gg", ".sg", ".chd", ".cue", ".bin", ".m3u", ".zip", ".7z"]),
    core!("picodrive_libretro", "PicoDrive", ["Sega Genesis", "Sega 32X", "Sega CD", "Sega Master System"], [".md", ".gen", ".smd", ".32x", ".sms", ".chd", ".cue", ".bin", ".m3u", ".zip", ".7z"]),
    core!("mednafen_saturn_libretro", "Beetle Saturn", ["Sega Saturn"], [".chd", ".cue", ".bin", ".ccd", ".m3u"]),
    core!("kronos_libretro", "Kronos", ["Sega Saturn"], [".chd", ".cue", ".bin", ".iso", ".ccd", ".m3u"]),
    core!("flycast_libretro", "Flycast", ["Sega Dreamcast", "Arcade"], [".chd", ".cdi", ".gdi", ".cue", ".m3u", ".zip", ".7z"]),
    // NEC / SNK / Bandai / Atari / Misc / Computer / Arcade
    core!("mednafen_pce_libretro", "Beetle PCE", ["NEC TurboGrafx-16", "NEC TurboGrafx-CD", "NEC SuperGrafx"], [".pce", ".sgx", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"]),
    core!("mednafen_pce_fast_libretro", "Beetle PCE Fast", ["NEC TurboGrafx-16", "NEC TurboGrafx-CD"], [".pce", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"]),
    core!("mednafen_pcfx_libretro", "Beetle PC-FX", ["NEC PC-FX"], [".chd", ".cue", ".ccd", ".m3u"]),
    core!("mednafen_ngp_libretro", "Beetle NeoPop", ["SNK Neo Geo Pocket", "SNK Neo Geo Pocket Color"], [".ngp", ".ngc", ".zip", ".7z"]),
    core!("mednafen_wswan_libretro", "Beetle WonderSwan", ["Bandai WonderSwan", "Bandai WonderSwan Color"], [".ws", ".wsc", ".zip", ".7z"]),
    core!("fbneo_libretro", "FinalBurn Neo", ["Arcade", "SNK Neo Geo AES"], [".zip", ".7z"]),
    core!("mame_libretro", "MAME", ["Arcade"], [".zip", ".7z", ".chd"]),
    core!("stella_libretro", "Stella", ["Atari 2600"], [".a26", ".bin", ".zip", ".7z"]),
    core!("atari800_libretro", "Atari800", ["Atari 5200", "Atari 8-bit"], [".a52", ".atr", ".xex", ".xfd", ".bin", ".zip", ".7z"]),
    core!("prosystem_libretro", "ProSystem", ["Atari 7800"], [".a78", ".bin", ".zip", ".7z"]),
    core!("mednafen_lynx_libretro", "Beetle Lynx", ["Atari Lynx"], [".lnx", ".zip", ".7z"]),
    core!("handy_libretro", "Handy", ["Atari Lynx"], [".lnx", ".zip", ".7z"]),
    core!("virtualjaguar_libretro", "Virtual Jaguar", ["Atari Jaguar"], [".j64", ".jag", ".abs", ".cof", ".zip", ".7z"]),
    core!("opera_libretro", "Opera", ["3DO Interactive Multiplayer"], [".chd", ".cue", ".iso", ".bin", ".m3u"]),
    core!("dosbox_pure_libretro", "DOSBox Pure", ["PC (DOS)"], [".zip", ".dosz", ".exe", ".com", ".bat", ".iso", ".cue"]),
    core!("vice_x64_libretro", "VICE x64", ["Commodore 64"], [".d64", ".d71", ".d81", ".t64", ".prg", ".tap", ".crt", ".zip", ".7z"]),
    core!("puae_libretro", "PUAE", ["Commodore Amiga", "Commodore Amiga CD32"], [".adf", ".dms", ".ipf", ".lha", ".hdf", ".cue", ".chd", ".iso", ".ccd", ".m3u", ".zip", ".7z"]),
    core!("bluemsx_libretro", "blueMSX", ["Microsoft MSX", "Microsoft MSX2", "Coleco ColecoVision"], [".rom", ".mx1", ".mx2", ".col", ".dsk", ".cas", ".zip", ".7z"]),
    core!("gearcoleco_libretro", "Gearcoleco", ["Coleco ColecoVision"], [".col", ".cv", ".bin", ".rom", ".zip", ".7z"]),
    core!("freeintv_libretro", "FreeIntv", ["Mattel Intellivision"], [".int", ".bin", ".rom", ".zip", ".7z"]),
    core!("fuse_libretro", "Fuse", ["Sinclair ZX Spectrum"], [".tzx", ".tap", ".z80", ".rzx", ".scl", ".trd", ".zip", ".7z"]),
    core!("scummvm_libretro", "ScummVM", ["PC (DOS)", "PC (Windows)"], [".scummvm", ".zip", ".7z"]),
];

fn retroarch_core_args(core_file: &str) -> String {
    #[cfg(windows)]
    {
        format!(r#"-f -L "{{EmulatorDir}}\cores\{core_file}" "{{rom_path}}""#)
    }
    #[cfg(not(windows))]
    {
        format!(r#"-f -L "{{EmulatorDir}}/cores/{core_file}" "{{rom_path}}""#)
    }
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
