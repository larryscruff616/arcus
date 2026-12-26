# Arcus

A Windows-only, standalone Plex-style PC game launcher combining Playnite's unified library management with a cinematic media-center UI—built around nested games, smart-matched series, and user-organized sub-series.

## Tech Stack

- **Desktop Shell & Core:** Tauri v2 (Rust)
- **Frontend:** React 19, TypeScript 5, Vite 6, Tailwind CSS v4
- **Database:** Embedded SQLite (`rusqlite` bundled)
- **Performance:** Virtualized grid (`@tanstack/react-virtual`), local WebP artwork cache via `asset://`, zero blocking startup scans

## Features

- **Unified Library:** Steam, Epic Games, GOG, EA App, Xbox / PC Game Pass, Ubisoft Connect, Emulators/ROMs, and standalone `.exe` games.
- **Series & Sub-Series Nesting:** Metadata-first (IGDB / Wikidata) + Smart Match grouping with format-agnostic number normalization, release-date-aware identity, manual overrides, and one-click sub-series unmerging.
- **Plex-Inspired UI:** Obsidian `#0E1015` canvas with turquoise `#06C8C8` accents, Library grid, Series Hub, Game Detail, Edit Game modal, and Quick Sync popover.
- **Instant Startup:** Opens directly into the Library from local SQLite with no first-run wizard and manual background syncing only.
- **Emulator Management:** Bundled presets and auto-detection for RetroArch, Dolphin, PCSX2, RPCS3, DuckStation, Cemu, PPSSPP, Ryujinx, MelonDS, Flycast, and Xenia.

## Documentation

- [Design Document](docs/DESIGN.md)
- Approved UI mockups in [`docs/mockups/`](docs/mockups/)

## Development

### Prerequisites

- Node.js 22+
- Rust stable toolchain
- Windows 10/11 with WebView2 (target runtime)

### Commands

```bash
npm install
npm run dev          # Frontend dev server
npx tsc --noEmit     # Type check
npm run build        # Production frontend build
npm run tauri build  # Build Windows installer (MSI / NSIS)
```
