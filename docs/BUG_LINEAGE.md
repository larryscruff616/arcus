# Arcus Bug-Lineage Tracking Ledger

Persistent causal ledger mapping features, bugs, fixes, regression tests, and follow-up regressions across releases.

- **Branch:** `refactor/simplify-monoliths`
- **Baseline Release:** `v0.14.5` (`194ec90`, fix `fce4836`, merge `a907145`, Windows CI run `52795894030`)
- **Primary Sources:** `arcus_v0144_bug_finder_report.md`, `arcus_v0145_qa_test_report.md`, `git log` / `git blame` on `03fa43d`

---

## 1. Tracking Protocol

Every tracked change follows a single causal chain:

```text
Origin (feature / commit / issue) -> Bug ID -> Fix (version + commit + regression test) -> Regression / Follow-up ID
```

### Policy: No More 100+ Bug Mega-Sweeps

- **Ban 100+ bug mega-sweeps:** Between `v0.14.1` and `v0.14.4`, massive bundled fix sweeps introduced **65 of the 140** bugs later audited in `v0.14.4` (including **11 of the 20 High-severity bugs**).
- **Fix in small, targeted batches** (one subsystem or causal cluster per PR/commit).
- **Mandatory regression unit test:** Every bug fix touching deterministic logic, parsers, DB migrations, path normalization, security guards, or state transitions MUST land with a targeted regression unit test named or commented with its Bug ID. If a fix can only be exercised on live Windows UI/COM/OAuth, document the manual Windows QA pass criteria explicitly.

### Rules for AI Dev Agents

1. **Before fixing:** Identify the introducing commit/version (`git blame` / `git log -S`) and check this ledger for prior fixes on the same code path so you don't undo an earlier invariant.
2. **During fixing:** Keep diffs minimal and scoped to a single batch. Add a regression test referencing the Bug ID (`core02_...`, `db02_...`, etc.).
3. **After fixing:** Append or update the entry in this file with exact `Origin`, `Bug ID`, `Fix Commit/Version`, `Regression Test`, and `QA Status`. Never delete old rows — mark superseded entries and link the `Regression/Follow-up ID`.

### Rules for Local Windows QA Testers

1. File each failure as a **GitHub Issue** on `larryscruff616/arcus` titled `Arcus v<X.Y.Z> — Local Windows QA Findings`.
2. Reference the exact Bug ID(s) from this ledger (e.g., `DB-01`, `CORE-06`, `STORE-02`), steps to reproduce, expected vs. actual behavior, console/Tauri errors, and screenshots for visual issues.
3. For fixes verified on Windows, flip `QA Status` from `Pending Windows QA` to `Pass (vX.Y.Z)` (or link the follow-up issue if failed).

---

## 2. Release History Summary (`v0.14.0` – `v0.14.5`)

| Version | Key Commit(s) | Date (UTC) | Scope | Diff Scale | Windows CI Run ID(s) | CI Result & Rust Tests |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`v0.14.0`** | `486461d` (fix `0af74e6`) | 2026-12-29 | Top bar & Playnite filters, Settings popup, detail/collection redesign, `PARAM.SFO` scanner, shortcuts & dev mode | 39 files (`+9,515 / -3,980`) | `52580132917` (fail), `52580932845` (pass) | PASS (post `0af74e6`) |
| **`v0.14.1`** | `8f9eb94` (fix `954c153`) | 2026-12-29 | Comprehensive codebase bugfix, security hardening & reliability sweep | 44 files (`+3,330 / -2,093`) | `52606602045` (fail), `52607218780` (pass) | PASS (post `954c153`) |
| **`v0.14.2`** | `be8513f` (bump `f63bff1`) | 2026-12-29 / 12-30 | Mega-sweep: 225 deep review issues (concurrency, packaging, DB, launchers, metadata, UI) | 57 files (`+11,206 / -3,412`) | `52718689236` (pass), `52720453268` (pass) | PASS |
| **`v0.14.3`** | `ffb1138` (bump `adf4098`, fix `1196634`) | 2026-12-30 | Mega-sweep: remaining 200 tracker issues, `REQ-01` cross-provider year matching, Epic/Ubisoft/EA/Xbox auth & sync | 46 files (`+9,198 / -2,297`) | `52737008843` (fail), `52738226040` (pass) | PASS (**264** tests) |
| **`v0.14.4`** | `4bcdcf8` / `03fa43d` | 2026-12-30 | Issue #1 QA findings (`GameDetailView` backdrop clipping, `sidebar_layout` pruning, `release_date` backfill, `sync_state` count parity) | 5 files (`+413 / -71`) | `52754241630` (pass) | PASS (**266** tests) |
| **`v0.14.5`** | `fce4836` (merge `a907145`, bump `194ec90`) | 2026-12-30 | Resolved all 140 `v0.14.4` deep bug finder issues (0 Critical, 20 High, 56 Medium, 64 Low) | 40 files (`+4,841 / -1,479`) | `52795894030` (pass) | PASS (**309** tests) |

> **Note:** On releases with two GitHub Actions workflow runs at the same SHA (e.g., `52795894030` / `52795893154`), the primary `build-windows` / `release` run ID is listed above.

---

## 3. Provenance Breakdown of the 140 `v0.14.4` Bugs

Attribution of the 140 unique verified bugs discovered in `v0.14.4` (`03fa43d`):

| Origin Cohort | Bugs | % of Total | High Severity | Notes |
| :--- | :---: | :---: | :---: | :--- |
| **Older Original (`v0.1` – `v0.13`)** | **66** | 47.1% | **9** | Pre-existing latent defects predating the `v0.14.x` cycle |
| **`v0.14.0` Feature Release (`486461d`)** | **9** | 6.4% | **0** | UI/feature additions with no High-severity bugs |
| **`v0.14.1` – `v0.14.4` Fix Sweeps** | **65** | 46.4% | **11** | Breakdown below |
| **Total** | **140** | **100%** | **20** | 0 Critical · 20 High · 56 Medium · 64 Low |

### Breakdown of the 65 Fix-Sweep Regressions (`v0.14.1` – `v0.14.4`)

| Release / Sweep Commit | Total Bugs Introduced | High Severity | Primary Impact Area |
| :--- | :---: | :---: | :--- |
| `v0.14.1` (`8f9eb94`) | **7** | **0** | Initial hardening & reliability sweep |
| `v0.14.2` (`be8513f`) | **26** | **4** | Settings patch validation, credential flags, Windows shell paths, close flush, backup/restore locking, merge modal failure handling |
| `v0.14.3` (`ffb1138`) | **26** | **5** | OAuth poller/callback gating, EA redirect, Xbox Game Pass filter & 401 refresh, `EditGameModal` label save error |
| `v0.14.4` (`4bcdcf8`) | **6** | **2** | `sidebar_layout` pruning (`DB-01`) and `sync_state` emulator count parity (`CORE-02`) |
| **Subtotal (`v0.14.1` – `v0.14.4`)** | **65** | **11** | Nearly half of all bugs (and **55%** of High bugs) came from fix sweeps |

---

## 4. Known Causal Regression Chains

These chains illustrate how targeted or sweeping fixes produced direct regressions that required follow-up fixes in `v0.14.5`:

1. **`Issue #1` → `4bcdcf8` (`v0.14.4`) → `DB-01` → `fce4836` (`v0.14.5`)**
   - `4bcdcf8` added `prune_sidebar_layout_categories` to remove orphan category UUIDs on upgrade.
   - Because it iterated **every** array key in `sidebar_layout`, it wiped `nav_order`, `hidden_nav`, `sources_order`, and `hidden_sources` to `[]`.
   - Fixed in `fce4836` by restricting pruning to category-ID arrays only (`categories_order`, `hidden_categories`, `pinned_categories`, `category_order`), guarded by `migrate_v0_14_4_updates_prunes_and_normalizes_idempotently`.

2. **`Issue #1` → `4bcdcf8` (`v0.14.4`) → `CORE-02` → `fce4836` (`v0.14.5`)**
   - `4bcdcf8` added `sync_state` count parity in `sync_store_inner` by overwriting `persisted_count = count` with `entry.last_game_count` from `db::get_app_settings`.
   - `db::get_app_settings` omitted `"emulator"` from its store-count loop, forcing emulator syncs to emit/return `0`.
   - Fixed in `fce4836` by including `"emulator"` in `db::get_app_settings`, guarded by `core02_get_app_settings_includes_emulator_last_game_count`.

3. **`v0.14.2` (`be8513f`) → `CORE-01` / `CORE-03` / `CORE-05` / `UI-02` → `fce4836` (`v0.14.5`)**
   - `be8513f` refactored `commands::patch_app_settings` without preserving `has_igdb_credentials` / `has_steamgriddb_key` (`CORE-01`).
   - It routed `open_install_folder` through `artwork::normalize_asset_path`, converting `\` to `/` for Windows `explorer.exe /select,"..."` (`CORE-03`).
   - It left backup/restore epoch bumps, `initialized_db_paths` clearing, and startup auto-backup `JobGuard` out of sync (`CORE-05`).
   - It changed `ArcusStore.mergeGames` to swallow errors and return `void`, letting `MergeGamesModal` close and discard state on failure (`UI-02`).
   - All four resolved in `fce4836`.

4. **`v0.14.3` (`ffb1138`) → `STORE-01..04` / `UI-01` → `fce4836` (`v0.14.5`)**
   - `ffb1138` overhauled store auth polling and Xbox sync:
     - Shared `session.in_flight` flag between `spawn_store_poller` and `on_navigation`, silently dropping one-shot OAuth callbacks (`STORE-01`).
     - Added an unconditional `myaccount.ea.com` → `www.ea.com/sales/deals` redirect after 1200ms without confirming sign-in (`STORE-02`).
     - Inserted AppX fallback entries from `titlehistory_pc_by_pfn` / `fetch_titlehub_batch_games` without Game Pass / PC device filtering (`STORE-03`).
     - Failed to return/persist refreshed `(xsts, uhs, msa)` tokens or retry `pcgafd/mygames` after a 401 refresh (`STORE-04`).
     - Left `patchGameSource` inside a silent `catch { setSaving(false); }` in single-game `EditGameModal.handleSave` (`UI-01`).
   - All five resolved in `fce4836`.

5. **Pre-merge `CORE-06` / `STORE-06` interaction → Wave 3 audit (`v0.14.5`, `fce4836`)**
   - `CORE-06` bumps `auth_generation` in `open_store_login` before creating/opening `profile_dir` so a delayed cleanup from `disconnect_store` cannot wipe the new WebView2 directory.
   - `STORE-06` re-opening an existing login popup whose `session.auth_gen != auth_gen` (or `session.completed`) previously only focused the dead window instead of recreating it.
   - Wave 3 audit caught the interaction before merging `v0.14.5`, ensuring `CORE-06` and `STORE-06` coordinate cleanly: rapid Disconnect → Connect recreates a fresh popup with a bumped generation, while clicking Connect again on a live window still focuses it.

---

## 5. All 20 High-Severity Bug Lineage Table

All 20 High-severity bugs from `v0.14.4` (`03fa43d`) and their `v0.14.5` resolution:

| Bug ID | Subsystem | Origin Commit / Version | Summary | Fix Commit / Version | Regression Test / Coverage | QA Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **SEC-01** | Security | `bf7148e` (`v0.1.0`), `f99f5da` (`v0.2.0`), `de4bfb1` (`v0.3.0`), `be8513f` (`v0.14.2`) | Credentials/API keys in `.query(...)` formatted via raw `reqwest::Error` without `without_url()` | `fce4836` (`v0.14.5`) | Manual Windows QA (`.form` + `without_url()`) | Pending Windows QA |
| **SEC-02** | Security | `bf61c55` (`v0.4.0`), `be8513f` (`v0.14.2`) | `download_and_launch_update` spawns downloaded installer without checksum/signature verification | `fce4836` (`v0.14.5`) | `updater::tests::*` (SHA-256 vectors, `SHA256SUMS.txt` verification) + Manual | Pending Windows QA |
| **SEC-03** | Security | `39e6b71` (`v0.9.0`) | `parse_gog_primary_play_task` lacked URL scheme allowlist and `FileTask` `install_dir` containment | `fce4836` (`v0.14.5`) | `gog_play_task_security_and_abs_path_gating` (auto CI) | Auto Pass / Spot-check |
| **DB-01** | Database | `4bcdcf8` (`v0.14.4`) | `prune_sidebar_layout_categories` wiped `nav_order`, `hidden_nav`, `sources_order`, `hidden_sources` | `fce4836` (`v0.14.5`) | `migrate_v0_14_4_updates_prunes_and_normalizes_idempotently` + Manual | Pending Windows QA |
| **DB-02** | Database | `be8513f` (`v0.14.2`) | `db::patch_app_settings` committed invalid JSON before validation, resetting settings to defaults | `fce4836` (`v0.14.5`) | `db02_patch_app_settings_rejects_invalid_value_without_resetting` (auto CI) | Auto Pass |
| **CORE-01** | Core / IPC | `be8513f` (`v0.14.2`) | `commands::patch_app_settings` omitted `has_igdb_credentials` and `has_steamgriddb_key` in response | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **CORE-02** | Core / DB | `4bcdcf8` (`v0.14.4`) *(touches `bf7148e`–`c2c844b`)* | `sync_store_inner` overwrote emulator count with `0` because `get_app_settings` omitted `"emulator"` | `fce4836` (`v0.14.5`) | `core02_get_app_settings_includes_emulator_last_game_count` + Manual | Pending Windows QA |
| **CORE-03** | Core / Win32 | `8f9eb94` (`v0.14.1`), `be8513f` (`v0.14.2`), `ffb1138` (`v0.14.3`) | `open_install_folder` passed `/`-normalized paths to `explorer.exe /select,"..."` | `fce4836` (`v0.14.5`) | `normalizes_windows_shell_paths_preserving_backslashes` + Manual | Pending Windows QA |
| **CORE-04** | Core / Lifecycle | `de4bfb1` (`v0.3.0`), `bf61c55` (`v0.4.0`), `be8513f` (`v0.14.2`) | Closing with `close_to_tray == false` skipped `emit_flush_and_wait`, dropping pending saves | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **CORE-05** | Core / Concurrency | `8f9eb94` (`v0.14.1`), `954c153` (`v0.14.1`), `be8513f` (`v0.14.2`), `ffb1138` (`v0.14.3`) | Restore bumped `DB_EPOCH` and cleared `initialized_db_paths` too late; startup backup lacked `JobGuard` | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **CORE-06** | Core / Auth | `de4bfb1` (`v0.3.0`), `8f9eb94` (`v0.14.1`), `ffb1138` (`v0.14.3`) | `open_store_login` read `auth_generation` without bumping; rapid reconnect wiped `profile_dir` *(paired w/ `STORE-06`)* | `fce4836` (`v0.14.5`) | Manual Windows QA (Wave 3 audited w/ `STORE-06`) | Pending Windows QA |
| **STORE-01** | Store Auth | `ffb1138` (`v0.14.3`) | `spawn_store_poller` shared `session.in_flight` with `on_navigation`, dropping one-shot OAuth callbacks | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **STORE-02** | Store Auth | `de4bfb1` (`v0.3.0`), `ffb1138` (`v0.14.3`) | `poll_ea` redirected `myaccount.ea.com` → `www.ea.com/sales/deals` after 1200ms without verifying login | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **STORE-03** | Launchers | `bf61c55` (`v0.4.0`), `ffb1138` (`v0.14.3`) | Xbox AppX fallback skipped PC device and Game Pass exclusion guards on owned-only sync | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **STORE-04** | Launchers | `be8513f` (`v0.14.2`), `ffb1138` (`v0.14.3`) | Xbox 401 refresh didn't persist/return refreshed `(xsts, uhs, msa)` or retry `pcgafd/mygames` | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **EMU-01** | Process Monitor | `be10835` (`v0.13.0`), `be8513f` (`v0.14.2`), `ffb1138` (`v0.14.3`) | `monitor_steam_app` / `ProcessTree` snapshotted running game PID into baseline, timing out after 45s | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **META-01** | Metadata | `bf7148e` (`v0.1.0`), `f99f5da` (`v0.2.0`), `ffb1138` (`v0.14.3`) | Resolved primary `release_year` / `gog_product_id` not forwarded to downstream artwork/PCGW/Steam/franchise calls | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **UI-01** | UI / Modal | `ffb1138` (`v0.14.3`) | `EditGameModal` single-game `patchGameSource` failure caught silently with no error toast | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **UI-02** | UI / Modal | `75978b3` (`v0.11.0`), `be8513f` (`v0.14.2`) | `MergeGamesModal` closed unconditionally on `mergeGames` failure, discarding selection & labels | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |
| **UI-03** | UI / Modal | `f99f5da` (`v0.2.0`) | `bulkUpdateGames` swallowed errors; `EditGameModal` / `BulkActionBar` closed or stuck on `"Saving..."` | `fce4836` (`v0.14.5`) | Manual Windows QA | Pending Windows QA |

> **Origin note:** Section 5 records exact `git blame` introducing commits found at each buggy line range on `03fa43d`. The aggregate cohort counts in Section 3 (`66` older, `9` `v0.14.0`, `65` `v0.14.1–v0.14.4` / `11` High) come from the `v0.14.4` audit triage.

---

## 6. Copy-Paste Template for Future Entries

Use this template when logging new features, bugs, targeted fixes, or regressions:

```markdown
### <ENTRY-ID> — <Short Title>
- **Type:** Feature | Bug | Fix | Regression
- **Severity:** Critical | High | Medium | Low | N/A
- **Origin:** `<commit>` (`vX.Y.Z`) / Issue `#<N>` / Prior Bug ID `<ID>`
- **Subsystem & Files:** `<subsystem>` — `path/to/file.rs:L10-L25`
- **Root Cause / Change:** <1–2 concise sentences>
- **Fix Commit / Version:** `<commit>` (`vX.Y.Z`)
- **Regression Test:** `<test_fn_name>` (auto CI run `<id>`) | Manual Windows QA: <pass criteria>
- **QA Status:** Pending Windows QA | Auto Pass | Pass (`vX.Y.Z`) | Regressed -> `<FOLLOWUP-ID>`
```

Compact table row format (for batch updates):

```markdown
| **<ID>** | <Subsystem> | `<origin_commit>` (`vX.Y.Z`) | <Summary> | `<fix_commit>` (`vX.Y.Z`) | `<test_name>` / Manual | Pending Windows QA |
```
