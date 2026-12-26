# Arcus — Design Document

> [!NOTE]
> **Status:** v19 (Final — Ready for Implementation) — Locked Requirements, App Name (`Arcus`), Approved UI Mockups & Turquoise Blue Palette, Platform Banners (Banner Depot, EU Default), Instant-Startup Performance Budget, Lean Metadata Schema, Emulator Settings & Auto-Detect Mechanism, Library Sync & General/Backup Settings, Metadata API Keys & Zero-Key Fallback, Manual Quick Sync Menu, Context Menu, Multi-Select Bulk Actions, Safe Remove & Blacklist, Hidden Games, Add Manual Game & No First-Run Wizard (No code written yet).  
> Review and let me know if anything should be tweaked before we move to implementation.

---

## 1. Vision & Scope

Build a **Windows-only, standalone desktop game launcher** combining **Playnite's** unified library management with **Plex's** cinematic media-center UI—built around **nested games, smart-matched series, and user-organized sub-series** so large multi-platform libraries stay clean and effortless to browse.

### Locked Product Decisions
| Area | Decision |
| :--- | :--- |
| **App Name** | **Arcus** (working title; data stored in `%LOCALAPPDATA%\Arcus\`). |
| **Target OS** | **Windows 10 / 11 only** (leverages native Windows Registry, AppData, WinRT/AppX, DPAPI Credential Manager, and process tracking). |
| **Architecture** | **Standalone Desktop App — No Local Server.** Everything runs locally in-process with an embedded SQLite database and local artwork cache. |
| **Tech Stack** | **Tauri v2 (Rust) + React 19 + TypeScript + Tailwind CSS + SQLite** (lightweight native binary, minimal idle RAM while gaming). |
| **Startup & Performance** | **Instant startup, zero waiting time, ultra-lightweight.** Opens directly into the **Library** view from local SQLite + cached WebP thumbnails (**no first-run setup wizard**); no automatic sync on startup—syncing is strictly manual and runs non-blocking in the background only when triggered by the user. |
| **Game Sources (v1)** | **Steam, Epic Games, GOG, EA App, Xbox / PC Game Pass, Ubisoft Connect, and Emulators/ROMs** (plus manual standalone `.exe` games). |
| **Library Scope** | **Full library import** (both installed and uninstalled owned games), controlled by dual `Installed` / `Uninstalled` toggles in the filter panel. |
| **Series Hierarchy** | **Series → Optional User-Organized Sub-Series → Games → Store Editions / ROM Sources** (distinct from user **Categories**). |
| **Input Mode (v1)** | **Mouse & keyboard desktop UI only.** Controller / 10-foot TV navigation is explicitly out of scope for v1. |

---

## 2. Signature Feature: Nested Games, Smart Match & Sub-Series

Instead of a flat wall of hundreds of sequels, spin-offs, remakes, and duplicate store copies, the hub separates **Series** (franchise/title nesting) from **Categories** (user-curated playlists like *Backlog* or *Co-op Night*):

```mermaid
flowchart TD
    Lib["Main Library Grid"] --> S1["Series: Final Fantasy"]
    Lib --> S2["Series: Batman: Arkham"]
    Lib --> S3["Series: Alone in the Dark"]
    Lib --> GStandalone["Standalone Game: Hades"]

    S1 --> FF1["Final Fantasy (Main)"]
    S1 --> FF2["Final Fantasy II / 2 (Main)"]
    S1 --> FF3["Final Fantasy III / 3 (Main)"]
    S1 --> FF4["Final Fantasy IV / 4 (Main)"]
    S1 --> FFSub["Sub-Group: Spin-offs & Subtitled Titles"]
    FFSub --> FF7R["Final Fantasy VII Remake"]
    FFSub --> FFX2["Final Fantasy X-2"]
    FFSub --> FFT["Final Fantasy Tactics"]

    S2 --> BA1["Batman: Arkham Asylum (2009)"]
    S2 --> BA2["Batman: Arkham City (2011)"]
    S2 --> BA3["Batman: Arkham Origins (2013)"]
    S2 --> BA4["Batman: Arkham Knight (2015)"]

    S3 --> AITD92["Alone in the Dark (1992)"]
    S3 --> AITD24["Alone in the Dark (2024)"]
```

### How Nesting, Free Movement & User Organization Work
1. **Top-Level Series:**
   - Displays as a **single 2:3 Series Poster** in the main library grid with a count badge and subtle installed indicator.
   - Clicking opens the **Series Hub Page** with full-bleed series hero art, transparent logo, aggregate playtime, and completion progress.
2. **User-Organized Sub-Series & Unmerging:**
   - Custom sub-series organization is left to the **user**—create, rename, nest, or reorganize sub-series freely.
   - **Unmerge Sub-Series:** Any Sub-Series can be **unmerged / promoted** out of its parent Main Series in one click, turning it into its own independent top-level Series card in the main Library (`parent_series_id = NULL`).
   - Inside a Series Hub, sub-series can render as **clickable nested poster cards** (breadcrumb navigation: `Library / Final Fantasy / Spin-offs`) or **collapsible inline sections**.
3. **Full Free Movement for Every Game (Metadata / Smart Match Error Recovery):**
   - **Every game inside any Series or Sub-Series is freely movable**—via drag-and-drop, context menu, or the Edit Game menu—so any metadata or Smart Match mistake is effortless to fix:
     - Move a game from the **Main Series → an existing or new Sub-Series**.
     - Move a game from a **Sub-Series → the Main Series**.
     - Reorder games freely within a Series or Sub-Series.
     - Move a game to a **different Series** or **ungroup it to Standalone**.
   - Any manual move, assignment, or unmerge sets `is_manual_override = true` so future metadata syncs or Smart Match runs never revert your changes.
4. **Merged Store Sources (Same Game, Same Release):**
   - Owning the exact same release across multiple launchers (e.g., *Control (2019)* on Steam + Epic) merges into **one Game entry** with a compact **Source / Edition picker** (`Steam • Installed`, `Epic • Uninstalled`).
5. **Categories (Completely Separate from Series):**
   - User-created or smart-filtered playlists (*Backlog*, *Co-op Night*, *Favorites*) that can mix any games across any series without affecting series nesting.

### Series Resolution: Metadata-First + Smart Match Engine
Series grouping runs in **two distinct stages**:

#### Stage A — Franchise / Series Membership (Metadata First, Title Match Fallback)
1. **Metadata First (Primary):** Identify each game (using title + **release year**) against **IGDB** and **Wikidata** to determine *which* series/franchise it belongs to.
   - Handles non-matching prefixes cleanly (e.g., *Tomb Raider* → *Rise of the Tomb Raider* → *Shadow of the Tomb Raider*; *Yakuza* → *Like a Dragon*; *Resonance: A Plague Tale Legacy*).
   - Prevents false prefix collisions (e.g., *Prey (2006)* vs. *Prey (2017)*, or *Dark* vs. *Dark Souls*).
2. **Smart Title-Prefix Match (Fallback):** When a game has no series metadata (e.g., indie games, ROM hacks, fan games, standalone `.exe`s), fall back to normalized base-title matching to bundle games sharing the same series title.

#### Stage B — Main Series vs. Sub-Group Placement (Smart Match Rules)
Once a game's series is known, Smart Match places it cleanly:

1. **Format-Agnostic Number Normalization:**
   - Arabic numerals (`2`, `3`, `14`), Roman numerals (`II`, `III`, `XIV`), and English number words (`Two`, `Three`, `Zero`) all normalize to the same canonical integer—there is **no difference** between formats.
   - Example: `Final Fantasy`, `Final Fantasy 2`, `Final Fantasy III`, `Final Fantasy Four` → entries `1, 2, 3, 4`.
2. **Numbered Series → Main Series vs. Auto Sub-Group:**
   - **Main Series:** Receives the pure base title (entry 1) and pure numbered entries (`Final Fantasy 2`, `Final Fantasy III`, `Final Fantasy VII`, etc.).
   - **Auto Sub-Group:** Receives any entry in that series that is either **non-numbered** (*Final Fantasy Tactics*, *Final Fantasy: Crystal Chronicles*) **or a numbered entry with a subtitle / sub-designation** (*Final Fantasy VII Remake*, *Final Fantasy X-2*, *Final Fantasy XIII-2*). From there, the user can rename or organize sub-series however they like.
3. **Non-Numbered Mainline Series (Subtitle-Based Series):**
   - For series that don't use numbers—such as **Batman: Arkham** (4 games) or **A Plague Tale** (3 games)—metadata confirms they form a unified mainline series and the no-numbers check keeps all mainline subtitle entries together in the **Main Series** (sorted by release date) rather than moving them to a sub-group.
4. **Release-Date-Aware Identity (Remakes, Reboots & Identical Titles):**
   - **Release year is part of a game's identity** during both metadata matching and multi-launcher duplicate merging.
   - Example: **`Alone in the Dark (1992)`** and **`Alone in the Dark (2024)`** (or *DOOM 1993* vs. *2016*, *Resident Evil 2 1998* vs. *2019*) will **never** be merged into one game entry.
   - **Rule:** Two entries with the same normalized title only merge as multi-store copies if their release dates align (within ±2 years for staggered ports) and external metadata IDs match. Otherwise they remain distinct games disambiguated by release year.
5. **View Mode Toggle:**
   - Controlled in **Settings → General** (default: **Series Merged**), letting you switch between **Series Merged (Default)** and **Flat (All Games)**.

---

## 3. UI / UX Design (Plex-Inspired)

### Visual Direction
- **Canvas & Surfaces:** Deep obsidian `#0E1015` canvas, `#131722` sidebar, `#161B26` / `#1A202E` elevated cards & filter pills. Top header bar is a clean, flat dark obsidian bar with **no blue/turquoise ambient glow** along the top edge of the UI.
- **Primary Accent:** Vibrant **Turquoise Blue (`#06C8C8` / `#14B8A6`)** for active nav indicator, active filter toggles, primary `Play` / `Sync` / `Save` CTAs, series count badges, hover borders, and progress bars.
- **Dynamic Ambient Backdrops:** Navigating into a Series or Game smoothly cross-fades a full-bleed 16:9 hero backdrop with a soft dark gradient vignette for effortless text legibility.
- **Standardized Artwork:**
  - **2:3 Vertical Posters (`600×900`)** for library cards, series cards, and home rails.
  - **16:9 Wide Heroes** for page headers and Home Spotlight.
  - **Transparent Clear Logos** overlaid on hero headers (falling back to clean display typography when unavailable).

### Approved UI Mockups
````carousel
![Arcus — Library View](/home/antigravity/.gemini/jetski/brain/v1/default/jetski_remote_agents_3p_devbox/d1ef8048-66b9-4216-99d0-3d2b20b61f28/arcus_library_view_clean_1798303569977.jpg)
<!-- slide -->
![Arcus — Series Hub](/home/antigravity/.gemini/jetski/brain/v1/default/jetski_remote_agents_3p_devbox/d1ef8048-66b9-4216-99d0-3d2b20b61f28/arcus_series_hub_1798303368189.jpg)
<!-- slide -->
![Arcus — Game Detail](/home/antigravity/.gemini/jetski/brain/v1/default/jetski_remote_agents_3p_devbox/d1ef8048-66b9-4216-99d0-3d2b20b61f28/arcus_game_detail_1798303360194.jpg)
<!-- slide -->
![Arcus — Edit Game Modal](/home/antigravity/.gemini/jetski/brain/v1/default/jetski_remote_agents_3p_devbox/d1ef8048-66b9-4216-99d0-3d2b20b61f28/arcus_edit_game_modal_1798303367314.jpg)
<!-- slide -->
![Arcus — Settings (Library Sync)](/home/antigravity/.gemini/jetski/brain/v1/default/jetski_remote_agents_3p_devbox/d1ef8048-66b9-4216-99d0-3d2b20b61f28/arcus_settings_view_1798303364275.jpg)
````

### Layout Shell (Opens Directly Into Library)
```
+------------------+--------------------------------------------------------+
|  [Arcus]         |  [ Search games, series... ]  [Sync] [Settings]
+------------------+--------------------------------------------------------+
|  > LIBRARY       |  [✓ Installed] [✓ Uninstalled] [Controller v]          |
|    Home          |  Sort: Title (A-Z) v        Zoom: [---o---]   Filters  |
|    Series        |                                                        |
|    Favorites     |  +--------+ +--------+ +--------+ +--------+ +--------+
|                  |  |Series  | |Poster  | |Series  | |Poster  | |Poster  |
|  CATEGORIES      |  |  [14]  | |        | |  [4]   | |        | |        |
|  • Backlog       |  +--------+ +--------+ +--------+ +--------+ +--------+
|  • Co-op         |  Final F... Hades      Batman:... Control    Cyberp... |
|  • Short Games   |                                                        |
|                  |  +--------+ +--------+ +--------+ +--------+ +--------+
|  SOURCES         |  |Poster  | |Series  | |Poster  | |Poster  | |Poster  |
|  • Steam         |  |        | |  [3]   | |        | |        | |        |
|  • Epic          |  +--------+ +--------+ +--------+ +--------+ +--------+
|  • GOG           |  Elden R... A Plagu... Hollow ... Baldur'... Portal 2  |
|  • EA / Ubisoft  |                                                        |
|  • Xbox          |                                                        |
|  • Emulators     |                                                        |
+------------------+--------------------------------------------------------+
```

### Filter Panel & Dual Install-Status Toggles
The Library view includes a collapsible/pinned **Filter Panel** with:
- **Install Status (Dual Independent Toggles):**
  - `[✓] Installed`
  - `[✓] Uninstalled`
  - **Behavior:**
    - Both **ON** (default): shows all owned games (installed + uninstalled), with a subtle visual distinction on uninstalled cards (e.g., slightly dimmed badge or install icon on hover).
    - **Installed ON / Uninstalled OFF:** shows only games currently installed on disk (including ready-to-play local ROMs).
    - **Installed OFF / Uninstalled ON:** shows only uninstalled owned games (great for browsing your backlog to decide what to download next).
    - **Series cards respect the filter:** A series appears if at least one nested game matches the active filter, and its badge updates dynamically (e.g., `2 / 5` matching).
- **Controller Support Filter:** `Full Controller`, `Partial Controller`, `K&M Only` (so keyboard & mouse-only games can be cleanly separated from controller-friendly games).
- **Additional Filters:** Launcher/Source, Platform (`PC` or Emulator Platform from in-app emulator settings), Completion Status (`Unplayed`, `Playing`, `Completed`, `Dropped`), Favorites, and **`Show Hidden Games`**.
- **Sorting:** Title (A–Z), Recently Played, Recently Added, **Release Date (Newest First / Oldest First)** — in **Series Merged** mode, Series cards sort by their newest game's release date (Newest First) or earliest game's release date (Oldest First) — Most Played.

### Core Screens
1. **Library (Default Landing View on Open):** Displayed immediately on startup with zero splash screen and **no first-run setup wizard**—always opens straight into the Library (even when empty, showing a simple prompt to connect stores or add games). Features a virtualized 2:3 poster grid with poster-size zoom slider, filter panel, A–Z quick-jump, and hover quick-play/install actions.
2. **Home (Optional Discovery View):** Accessible from the sidebar—Hero Spotlight + horizontal shelves (*Continue Playing*, *Recently Added*, *Featured Series*, *Unplayed*, pinned custom Categories).
3. **Series Hub:** Breadcrumb bar (`Library > Series > Sub-Series`), hero banner, aggregate stats, optional sub-series cards/sections, one-click **Unmerge Sub-Series** action, and drag-and-drop freely movable nested games.
4. **Game Detail:** Hero backdrop + poster + clear logo, primary **Play / Install** button, **Source / Edition selector**, Controller Support badge, Developer/Publisher credit line, playtime & last played, completion status, synopsis, and **"More in [Series]"** rail.
5. **Global Search:** Instant fuzzy search in the top search bar across games, series, sub-series, and emulator platforms (no `Ctrl+K` hint badge).
6. **Edit Game Menu (Modal):** Plex-style tabbed editor accessible from any game card or Game Detail page.
7. **Quick Sync Menu (Top Bar `[Sync]`):** Opens a popover menu with **Sync All** and **per-store Sync** actions, showing last-synced time and game count for each store.

### Quick Library Actions
- **Right-Click Game Context Menu:** Play, Install (when uninstalled), Edit Game, Move to Series / Sub-Series, Add to Category, Open Install Folder, Hide / Unhide Game.
- **Hidden Games:** Any game can be hidden from the Library; a `Show Hidden Games` toggle in the Filter Panel lets you view and unhide them anytime.
- **Add Manual Game (`.exe`):** Quick `+ Add Game` action to add standalone PC games (pick `.exe`, set title, optional args, auto-fetch or custom art).
- **Multi-Select / Bulk Actions:** Select multiple games in the Library (Ctrl/Shift-click) to batch Move to Series/Sub-Series, Add to Category, set Completion Status, Hide, or Remove/Blacklist in one action.
- **Safe Removal & Blacklist (Never Deletes Disk Files):** Removing a game in Arcus **never deletes local files on disk**. Manual `.exe` entries are simply removed from the database; store games and ROMs can be **Blacklisted** (distinct from Hide) so they are permanently excluded from future store syncs and ROM folder scans, with a **Blacklist** manager in Settings to restore items if needed.

#### Rough Layout Sketch — Edit Game Menu
```
+-------------------------------------------------------------------------+
|  Edit Game: Final Fantasy VII Remake                                [X] |
+-----------------+-------------------------------------------------------+
|                 |  [ General ]                                          |
| > General       |                                                       |
|   Series &      |  Title          [ Final Fantasy VII Remake         ]  |
|    Categories   |  Sort Title     [ Final Fantasy 07 Remake          ]  |
|   Artwork       |  Release Date   [ 2020-04-10                       ]  |
|   Sources &     |  Developer      [ Square Enix                      ]  |
|    Launch       |  Publisher      [ Square Enix                      ]  |
|                 |                                                       |
|                 |  Controller     ( ) Full  (•) Partial  ( ) K&M Only   |
|                 |  Status         [ Playing                       v  ]  |
|                 |  Platform       PC (auto from Steam) / [Emulator]     |
|                 |                                                       |
|                 |  Synopsis                                             |
|                 |  +-------------------------------------------------+  |
|                 |  | Cloud Strife, an ex-SOLDIER operative...        |  |
|                 |  |                                                 |  |
|                 |  +-------------------------------------------------+  |
|                 |                                                       |
|                 |  Playtime: 24h 15m  [Edit]   Last Played: 2026-12-20  |
+-----------------+-------------------------------------------------------+
|  [ Re-fetch Metadata ]                    [ Cancel ]   [ Save Changes ] |
+-------------------------------------------------------------------------+
```

**Tab 2 — Series & Categories:**
```
+-----------------+-------------------------------------------------------+
|   General       |  [ Series & Categories ]                              |
| > Series &      |                                                       |
|    Categories   |  MAIN SERIES                                          |
|   Artwork       |  [ Final Fantasy                                v ]   |
|   Sources &     |  (Searchable list of all Series + "None/Standalone"   |
|    Launch       |   + inline "[+ New Series...]")                       |
|                 |                                                       |
|                 |  SUB-SERIES (Optional, inside selected Main Series)   |
|                 |  [ Spin-offs & Subtitled Titles                 v ]   |
|                 |  (Dropdown of sub-series + "Main Series (Root)"       |
|                 |   + inline "[+ New Sub-Series...]")                   |
|                 |  [✓] Lock assignment (prevent Smart Match override)   |
|                 |                                                       |
|                 |  CATEGORIES (Playlists / Tags)                        |
|                 |  [ Search or filter categories...                 ]   |
|                 |  [x] Favorites    [x] Backlog    [ ] Co-op Night      |
|                 |  [ ] Replay Soon  [ ] Completed 2026                  |
|                 |  [ + Add New Category...               ] [ Create ]   |
+-----------------+-------------------------------------------------------+
```

**Tab 3 — Artwork:**
```
+-----------------+-------------------------------------------------------+
|   General       |  [ Artwork ]                                          |
|   Series &      |                                                       |
|    Categories   |  Poster (2:3)        Hero Backdrop (16:9)             |
| > Artwork       |  +--------+          +--------------------------+     |
|   Sources &     |  | Poster |          |      Hero Preview        |     |
|    Launch       |  |  Art   |          +--------------------------+     |
|                 |  +--------+          [SteamGridDB] [URL] [Local File] |
|                 |  [ SteamGridDB ]                                      |
|                 |  [ From URL    ]     Clear Logo (Transparent PNG)     |
|                 |  [ Local File  ]     +--------------------------+     |
|                 |                      |     [ GAME LOGO ]        |     |
|                 |                      +--------------------------+     |
|                 |                      [SteamGridDB] [URL] [Local File] |
+-----------------+-------------------------------------------------------+
```

**Tab 4 — Sources & Launch:**
```
+-----------------+-------------------------------------------------------+
|   General       |  [ Sources & Launch ]                                 |
|   Series &      |                                                       |
|    Categories   |  Linked Copies / Sources:                             |
|   Artwork       |  (•) Steam   • Installed • Default     [Unlink]       |
| > Sources &     |  ( ) Epic    • Uninstalled             [Unlink]       |
|    Launch       |  [ + Link Another .exe / ROM... ]                     |
|                 |                                                       |
|                 |  Launch Target  [ steam://rungameid/1462040        ]  |
|                 |  Launch Args    [ -dx11                            ]  |
+-----------------+-------------------------------------------------------+
```

---

## 4. Technical Architecture (Windows Desktop)

```mermaid
flowchart LR
    UI["React 19 + TypeScript UI (Plex Style)"] <--> IPC["Tauri v2 IPC Commands & Events"]
    IPC <--> Core["Rust Core Engine"]

    Core --> DB["SQLite (FTS5 + Local State)"]
    Core --> Creds["Windows Credential Manager (DPAPI)"]
    Core --> ArtCache["Local WebP Artwork Cache"]
    Core --> Adapters["Launcher & Emulator Adapters"]
    Core --> Meta["Metadata & Artwork Pipeline"]
    Core --> Runner["Launcher & Process Tracker"]

    Adapters --> L1["Steam"]
    Adapters --> L2["Epic Games"]
    Adapters --> L3["GOG"]
    Adapters --> L4["EA App"]
    Adapters --> L5["Xbox / Game Pass"]
    Adapters --> L6["Ubisoft Connect"]
    Adapters --> L7["Emulators & ROMs"]

    Meta --> SGDB["SteamGridDB"]
    Meta --> IGDB["IGDB"]
    Meta --> SteamStore["Steam Store API"]
```

### Why Tauri v2 (Rust) + React + TypeScript + SQLite
- **No Local Server:** Direct Rust ↔ WebView IPC (`invoke` / events), zero open localhost ports.
- **Minimal Gaming Footprint:** Uses Windows WebView2 (already built into Windows 10/11), keeping app size small and idle memory low while games run.
- **Native Windows Power:** Direct access to Windows Registry (`winreg`), WinRT/AppX packages, Windows Credential Manager (DPAPI) for secure account tokens, and Win32 process tree monitoring for accurate playtime tracking.

### Instant Startup & Lightweight Performance Design
To guarantee the app opens **instantly with zero waiting time** and stays as lightweight as possible:
- **Zero Blocking Work on Launch:** No splash screen, no startup launcher scan, and no network calls blocking the window. The Library opens immediately from the local SQLite database (sub-10ms indexed query).
- **Manual Sync Only (Non-Blocking):** There is no automatic sync on startup. Installed-game detection and owned-library API syncs run asynchronously in the background only when manually triggered by the user via the top bar `[Sync]` Quick Sync Menu, streaming any newly found games seamlessly into the UI.
- **Two-Tier Local WebP Artwork Cache:** Grid cards load pre-resized lightweight WebP thumbnails (`~300×450`, ~15–25 KB each) straight from disk via Tauri's `asset://` protocol; full-resolution `600×900` posters and `16:9` heroes are only loaded when opening a Series or Game Detail page.
- **Virtualized DOM & Lean Frontend Bundle:** Only the visible rows of the Library poster grid are mounted (`@tanstack/react-virtual`). Avoid heavy animation runtimes or unnecessary JS libraries—use lightweight CSS transitions for crisp 60fps scrolling even with 2,000+ games.
- **Near-Zero Footprint While Gaming:** Optional auto-minimize to system tray on game launch, suspending UI timers/rendering so the hub uses minimal RAM and ~0% CPU while a game is running.

---

## 5. Launcher & Emulator Integration (Full Library + Installed)

Each integration implements a unified `LibraryAdapter` trait in Rust with two capabilities: **`scan_installed()`** (fast local disk/registry scan) and **`sync_owned_library()`** (authenticated API/client sync for uninstalled games).

| Source | Installed Detection (Local Windows) | Full Owned Library Import | Launch / Install Action |
| :--- | :--- | :--- | :--- |
| **Steam** | `libraryfolders.vdf` + `appmanifest_*.acf` | Steam Web API (`IPlayerService/GetOwnedGames`) via SteamID / API key; imports playtime too | `steam://rungameid/<id>` / `steam://install/<id>` |
| **Epic Games** | `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests\*.item` | Epic OAuth session token (stored in Windows Credential Manager) to fetch owned entitlements | `com.epicgames.launcher://apps/<ns>%3A<cat>%3A<app>?action=launch` |
| **GOG** | Windows Registry (`HKLM\SOFTWARE\WOW6432Node\GOG.com\Games`) + local `galaxy-2.0.db` | GOG OAuth token to fetch full owned account library | Direct `.exe` or `goggalaxy://openGameView/<id>` |
| **EA App** | EA Desktop registry & `InstallerData.xml` / local manifests | EA account web-auth session to fetch owned entitlements & EA Play titles | `origin2://game/launch?offerIds=<id>` / EA App URI |
| **Xbox / PC Game Pass** | Windows AppX/MSIX package enumeration (`Get-AppxPackage` / WinRT `PackageManager`) | Microsoft/Xbox Live OAuth to fetch owned Xbox PC titles & active Game Pass library | `shell:AppsFolder\<PFN>!<AppId>` / `ms-windows-store://pdp/?productid=<id>` |
| **Ubisoft Connect** | Windows Registry (`HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs`) + local `configurations` cache | Ubisoft Connect web-auth session to fetch owned library | `uplay://launch/<id>/0` |
| **Emulators & ROMs** | Configurable **Emulator Profiles** (e.g., RetroArch, Dolphin, PCSX2, RPCS3, DuckStation, Cemu, Ryujinx) + watched ROM folders | Local ROMs are treated as **Installed / Ready**; matches titles by filename/clean-name/serial against IGDB & SteamGridDB | Spawns `<emulator_exe>` with configurable args template (e.g., `-f -g "{rom_path}"`) |
| **Custom / Standalone** | Manual `.exe` picker or watched folder scan | Treated as Installed | Direct `.exe` spawn with custom working dir & CLI args |

> [!IMPORTANT]
> **Security for Full Library Sync:** OAuth tokens and API keys for store accounts are stored exclusively in **Windows Credential Manager (DPAPI)**—never saved in plaintext inside SQLite or config files. Users can connect only the accounts they want and still get local installed scanning for any launcher without logging in.

### Emulator Settings & Auto-Detection
- **Auto-Detect Emulators:** Scan a user-chosen folder (e.g., `C:\Emulators\`) and/or standard Windows install paths (`Program Files`, `%LOCALAPPDATA%`, `%APPDATA%`) to discover installed emulators by executable name and pre-fill their preset configuration.
  - Uses a bundled local `emulators.json` definitions file (known `.exe` patterns, signature files, default args/platforms/extensions, and official update sources — works 100% offline).
  - Identifies executables via filename pattern matching + Windows PE `FileVersionInfo` (`ProductName`, `OriginalFilename`, `FileVersion` — also used to detect installed version for Auto-Update).
  - Shows a quick confirmation checklist before adding detected emulators.
- **Manage Emulators:** Add / remove emulators, custom **Name**, **Path to Emulator** (`.exe`), and **Working Directory** (defaults to the emulator's `.exe` folder).
- **Built-in Quick-Fill Presets:** Pre-fill default arguments, platforms, and file extensions for popular emulators (Dolphin, PCSX2, RPCS3, DuckStation, Cemu, PPSSPP, RetroArch, etc.).
- **Per-Emulator Settings:**
  - **Arguments** (CLI launch template, e.g., `-f -g "{rom_path}"`).
  - **Platforms per Emulator** (one emulator can be assigned multiple platforms, e.g., Dolphin → GameCube + Wii).
  - **File Types / Extensions** (supported ROM extensions such as `.iso`, `.chd`, `.rvz`, `.cue`, `.m3u`, etc.).
- **ROM Folders & Scan Rules (per Platform):**
  - Watched ROM folder path(s) + **Scan Subfolders** toggle.
  - **Multi-Disc Grouping** (`.m3u` or `(Disc 1)` / `(Disc 2)` grouped into one game entry).
  - **File Exclusions** (e.g., ignore `.bin` when `.cue` exists, skip BIOS/update folders).
- **Auto-Update Emulator:** Check for and apply updates for supported emulators directly from Emulator Settings.

### Settings — Library Sync Tab
- **Per-store controls** (Steam, Epic, GOG, EA App, Xbox, Ubisoft Connect):
  - **Enable / Disable** store.
  - **Sign In / Sign Out** + connection status — uses a **built-in WebView2 login popup** inside Arcus (like Playnite, no manual token copying), with tokens stored securely in Windows Credential Manager (DPAPI).
- **Built-in defaults (no extra toggles):**
  - Syncing a connected store automatically imports the **entire owned library**, updates **Installed / Uninstalled** status, imports **existing playtime**, and skips **non-games** (tools, soundtracks, dedicated servers).
  - **Manual sync only** (triggered via the main UI **Quick Sync Menu**: per-store or **Sync All**, with last-synced time/count).
  - Per-game launch arguments remain in **Edit Game → Sources & Launch** (no store-level path overrides or store-specific catalog toggles).

### Settings — General & Backup
- **General:** **Library View Mode** (`Series Merged` (default) vs. `Flat`), Close/minimize to system tray, Start with Windows, On Game Launch behavior (`Minimize to tray`, `Minimize`, or `Stay open`).
- **Platform Banners:** Toggle to show/hide platform banners across the top of game posters (cached locally for instant offline rendering).
  - **Default Banner per Platform:** Every platform automatically defaults to a banner (sourced from **Banner Depot**: `https://famicomrade.github.io/`, always choosing **EU** over US when regional variants exist).
  - **Per-Platform Banner Picker:** Dedicated option in Settings to view all available banner variants for each platform and pick whichever one you want (or **upload a custom local image**).
  - **Periodic Banner Updates:** Non-blocking background check (e.g., weekly + manual `Check for New Banners` button) against the Banner Depot repo to pull in newly added banners without overwriting your selected per-platform choices.
- **Backup & Restore:** Export/import local SQLite database + settings (with an optional toggle to include cached WebP artwork).

### Settings — Metadata & API Keys
- **IGDB (Twitch Client ID + Client Secret):** Free user API keys stored securely in Windows Credential Manager (DPAPI), with a `Test Connection` button. Primary source for franchises, retro/ROM metadata, release dates, and synopses.
- **SteamGridDB (API Key):** Free user API key stored securely in Windows Credential Manager (DPAPI), with a `Test Connection` button. Primary source for individual game posters, heroes, and clear logos.
- **Zero-Key Fallback:** If either key is left blank, Arcus still works out of the box using keyless public sources (**Steam Store API** for metadata & official Steam artwork, **Wikidata** for franchise links, and **PCGamingWiki** for controller support).

---

## 6. Data Model (Local SQLite)

```mermaid
erDiagram
    SERIES ||--o{ SERIES : "sub_series"
    SERIES ||--o{ GAMES : "contains"
    GAMES ||--|{ GAME_SOURCES : "sources"
    EMULATORS ||--o{ GAME_SOURCES : "runs"
    EMULATORS ||--|{ EMULATOR_PLATFORMS : "supports"
    GAMES ||--o{ PLAY_SESSIONS : "tracks"
    CATEGORIES ||--o{ CATEGORY_ITEMS : "groups"
    GAMES ||--o{ CATEGORY_ITEMS : "in"

    SERIES {
        string id PK
        string parent_series_id FK "NULL for top-level series"
        string name
        string sort_title
        string overview
        string display_mode "cards | sections"
        string sort_mode "release_date | chronological | custom"
        int sort_position
        string poster_path
        string hero_path
        string logo_path
        string external_franchise_id
        boolean is_manual_override
        boolean collapse_in_library
    }

    GAMES {
        string id PK
        string series_id FK "points to Series or Sub-Series"
        int series_position
        string title
        string sort_title
        string description
        string release_date
        string developer
        string publisher
        string controller_support "full | partial | km_only"
        string completion_status "unplayed | playing | completed | dropped"
        boolean is_favorite
        boolean is_hidden
        int total_playtime_sec
        datetime last_played_at
        string poster_path
        string hero_path
        string logo_path
        string metadata_json
        datetime added_at
    }

    GAME_SOURCES {
        string id PK
        string game_id FK
        string launcher_type "steam | epic | gog | ea | xbox | ubisoft | emulator | custom"
        string external_app_id
        string edition_label
        string platform_label "PC, PS2, GameCube, etc."
        string emulator_id FK "nullable"
        string rom_path "nullable"
        string install_dir
        string executable_path
        string launch_uri
        string install_uri
        string launch_args
        boolean is_installed
        boolean is_default
        int install_size_bytes
    }

    EMULATORS {
        string id PK
        string name
        string executable_path
        string working_dir
        string launch_args_template
        string file_extensions_json
        string preset_id
        boolean auto_update_enabled
        string installed_version
    }

    EMULATOR_PLATFORMS {
        string id PK
        string emulator_id FK
        string platform_name
        string rom_folders_json
        boolean scan_subfolders
        boolean group_multi_disc
        string exclude_patterns_json
    }

    PLAY_SESSIONS {
        string id PK
        string game_id FK
        string source_id FK
        datetime started_at
        datetime ended_at
        int duration_sec
    }

    CATEGORIES {
        string id PK
        string name
        boolean is_smart_filter
        string filter_rules_json
        boolean pin_to_home
    }

    CATEGORY_ITEMS {
        string category_id FK
        string game_id FK
        int position
    }

    BLACKLISTED_ITEMS {
        string id PK
        string source_type "steam | epic | gog | ea | xbox | ubisoft | rom"
        string identifier "external_app_id or rom_path"
        string title
        datetime added_at
    }
```

---

## 7. Metadata, Artwork & Playtime Engine

### Locked Metadata Fields (Lean Schema)
To keep syncs fast and the Plex-style UI uncluttered, only the following fields are tracked (genres, ratings, multiplayer tags, and HowLongToBeat are intentionally omitted):

| Field | Source |
| :--- | :--- |
| **Game Title** | Storefront / ROM filename, cleaned via IGDB / Steam |
| **Franchise / Series** | IGDB / Wikidata first, Smart Match title-prefix fallback |
| **Release Date** | IGDB / Steam Store (used for sorting & remake/reboot disambiguation) |
| **Controller Support** | Steam Store API + PCGamingWiki fallback (`Full`, `Partial`, `K&M Only`); Emulated ROMs default to `Full` |
| **Artwork** | SteamGridDB — `2:3` Poster, `16:9` Hero Backdrop, Transparent Clear Logo (cached locally as WebP) |
| **Short Synopsis / Overview** | IGDB / Steam Store |
| **Developer / Publisher** | IGDB / Steam Store (small credit line on Game Detail) |
| **Platform** | **Local only (not scraped):** `PC` for all PC storefronts & custom `.exe`; derived from in-app **Emulator Profile** for ROMs |
| **Playtime & Last Played** | Tracked locally via Windows process monitoring (+ optional Steam import) |
| **Completion Status** | Local user state (`Unplayed`, `Playing`, `Completed`, `Dropped`) |

### Metadata & Artwork Pipeline
1. **Normalize & Identify (Release-Date-Aware):** Clean game/ROM filenames (strip regions/revisions like `(USA)`, `[!]`, `GOTY Edition`), normalize numbers (Arabic, Roman numerals, English words), and match against **IGDB** / **Wikidata** / **Steam Store** using both **title and release year** so remakes/reboots (e.g., *Alone in the Dark 1992* vs. *2024*) are never conflated.
2. **Resolve Series (Metadata First) & Place Entries (Smart Match):**
   - **Membership:** Use IGDB / Wikidata series metadata first to determine which franchise/series a game belongs to; fall back to Smart Match title-prefix bundling only when metadata has no series info.
   - **Placement (Numbered Series):** Place the pure base title + pure numbered entries in the **Main Series**; route non-numbered titles and numbered entries with subtitles (*Final Fantasy VII Remake*, *Final Fantasy X-2*) into the auto **Sub-Group**.
   - **Placement (Non-Numbered Mainline Series):** Confirm via metadata (e.g., *Batman: Arkham*, *A Plague Tale*) and keep all mainline subtitle entries together in the **Main Series** (sorted by release date).
   - Respect `is_manual_override = true` so user-organized sub-series are never overwritten.
3. **Plex-Quality Art & Series / Category Artwork Strategy:**
   - **Individual Games:** Fetch `600×900` vertical poster (`grids`), `16:9` wide hero (`heroes`), and transparent clear logo (`logos`) from **SteamGridDB** (with manual override via SteamGridDB search, Image URL, or Local File).
   - **Series, Sub-Series & Categories (No SteamGridDB):**
     - **Default:** Automatically generate a **Plex-style 2×2 collage poster** composited from up to 4 member games inside that group (never inherits a member game's hero backdrop automatically).
     - **User-Provided Artwork:** Replace poster, hero backdrop, or clear logo anytime via **Add from Image URL** (downloaded & cached locally as WebP) or **Choose Local File** (`.png`, `.jpg`, `.webp` — copied & cached locally as WebP in `%LOCALAPPDATA%\Arcus\cache\artwork\`).
   - **Zero-Key Fallback:** When IGDB or SteamGridDB keys aren't configured, Arcus automatically falls back to keyless public sources (official Steam Store art + Wikidata + PCGamingWiki).
   - **Platform Banners:** Sourced from **Banner Depot** (`https://famicomrade.github.io/`), cached locally as WebP (**EU default** whenever EU vs. US variants exist; per-platform variant selectable in **Settings → General**).

### Launching & Windows Process Tracking
- **Launch:** Trigger launcher URI, WinRT AppUserModelID (Xbox), emulator CLI command, or direct `.exe`.
- **Track:** Monitor the spawned process (and for URI-launched games, watch for executables running out of the game's `install_dir`) until exit.
- **Record:** Write a `PLAY_SESSIONS` row, increment `total_playtime_sec`, update `last_played_at`, and refresh the Home *Continue Playing* rail.
- **Low Overhead:** Optional setting to minimize to system tray on launch and restore on game exit.

---

## 8. Phased Implementation Roadmap

### Phase 1 — Core Desktop Shell, Database & Plex UI
- Scaffold **Tauri v2 (Rust) + React 19 + TypeScript + Tailwind CSS + SQLite**.
- Implement full SQLite schema (including recursive `SERIES.parent_series_id`, `GAME_SOURCES`, `EMULATORS`, `PLAY_SESSIONS`).
- Build the Plex-inspired UI: Sidebar, Home rails, virtualized Library poster grid, dual `Installed` / `Uninstalled` filter panel, Series & Sub-Series Hub pages (with breadcrumb nav + cards/sections mode), Game Detail page, and instant global search.
- Support manual Series/Sub-Series creation, drag-and-drop nesting, and local artwork overrides.

### Phase 2 — Core Launchers, Emulators & Playtime Tracking
- Implement local installed scanners & launching for **Steam**, **Epic**, **GOG**, **EA App**, **Xbox / Game Pass**, **Ubisoft Connect**, and **Custom `.exe`**.
- Build **Emulator Profile Manager & ROM Scanner** (presets for RetroArch, Dolphin, PCSX2, RPCS3, DuckStation, Cemu, etc.).
- Implement release-date-aware duplicate merging (multi-source selector on Game Detail) and Windows process-based playtime tracking.

### Phase 3 — Full Owned Library Sync, Smart Match & Metadata
- Add secure Windows Credential Manager (DPAPI) auth flows for full owned library import across Steam, Epic, GOG, EA, Xbox, and Ubisoft Connect.
- Integrate **IGDB**, **Wikidata**, **Steam Store**, and **SteamGridDB** metadata + artwork pipeline with local WebP caching and artwork picker modal.
- Implement the **Smart Match Engine** (format-agnostic number normalization, numbered vs. non-numbered sub-group splitting, subtitle-based mainline series detection, and release-date disambiguation) with `is_manual_override` protection.

### Phase 4 — Categories, Smart Filters & Polish
- Custom Categories & Smart Filters (e.g., *"Installed Controller Games"*, *"Unplayed Steam Backlog"*).
- Library backup/export, bulk editing tools, startup performance tuning, and Windows installer packaging (MSI / NSIS).

---

## 9. Out of Scope for v1 (Future Considerations)
- Controller / 10-foot TV fullscreen navigation mode.
- Linux / macOS support.
- Local media server / remote browser streaming.
- Multi-user profiles.
- Built-in app auto-updater (manual updates only).
- Pre-launch / post-exit external scripts (per-game launch arguments remain in Edit Game & Emulator Settings).

## Future Revisits
- **Game Launcher Architecture:** Revisit how PC game launchers (store authentication protocols, owned-library APIs, and launcher integration architecture) are implemented.
