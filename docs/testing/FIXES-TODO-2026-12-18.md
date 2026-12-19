# Fixes to make, found on 2026-12-18

Second pass over the 2026-12-18 acceptance run. The first pass ran out of usage limit in the middle of the K2161 manifest fix. This pass re-ran the checks on the current uncommitted working tree and listed what still fails or is unproven. No code was changed. No physical drive was touched.

Related: [acceptance run](acceptance-2026-12-18.md), M7.13, M7.17, M7.18, M7.19 in the plan.

## What the first pass did and where it stopped

- Marked the owner-confirmed items (M6.2-6.4, M6.6, M7.9) and removed the vehicle-only steps (M5.1, M7.1-7.3, M7.10-7.11) from the plan.
- Added distinct SHA-256 values for the three European Gracenote releases and the full P470 archive to the catalog.
- Fixed the opt-in Delphi test, which used an Audi fixture instead of the Volkswagen station database.
- Enabled `core:webview:allow-print` so printing works on macOS.
- Formatted the second test card (exFAT), wrote P470 to it, confirmed the mounted backup guard and double erase confirmation.
- Found that the real Audi K2161 manifest was rejected, traced it to the `[Signature]` section being counted in `MetafileChecksum`, and started a fix in `crates/verify/src/metainfo.rs`. The session ended before clippy, lint or an in-app re-run.

## Re-run results

| Check | Result |
| --- | --- |
| `cargo fmt --check` | pass |
| `cargo clippy --all-targets -- -D warnings` | **fail**, see F1 |
| `cargo test --workspace` | pass, 626 passed, 7 ignored |
| Opt-in: Delphi direct packages and Technisat release download and staging | pass |
| Opt-in: P470 watched and selected import (full 15,343,840,520-byte archive) | pass |
| `cargo xtask catalog check` | pass (62 sources, 88 trains, 465 builds, 26 packages) |
| `cargo xtask lint-ui` | pass |
| `cargo deny check` | pass |
| UI `pnpm test` | pass, 169 tests |
| UI `pnpm check` (svelte-check) | pass, 0 errors, 0 warnings |
| UI `pnpm lint` | **fail**, see F2 |
| Fixed manifest checksum on the real K2161 `metainfo2.txt` | pass |
| All K2161 payload hashes against the manifest (4.46 GB, whole tree) | pass, 0 failures |
| SHA-256 of the K2161 7z vs the value pinned in `mib2_high.yaml` | match |
| SHA-256 of the P470 7z vs `mhi2_maps_eu_p470.yaml` | match |
| Distinct SHA-256 for Gracenote v24, v25, v26 | distinct |
| Scan of the uncommitted diff for personal paths, e-mail, VINs, keys | clean (only the public GitHub handle) |

## Must fix

### F1. Clippy fails on the new K2161 checksum code

`crates/verify/src/metainfo.rs:235`: `if i + 1 <= field.line` triggers `clippy::int_plus_one`. Change it to `i < field.line`. The project rule is that fmt, clippy and tests all pass before a change counts as done, so M7.13 cannot be called done until this is fixed. The tests pass either way.

### F2. UI lint fails

`app/ui/src/lib/prepare/prepare.svelte.ts:488`: `this.job?.id` raises `@typescript-eslint/no-unnecessary-condition` (unnecessary optional chain on a non-nullish value). Remove the `?.` or fix the type if `job` can really be null at that point. This was likely introduced when the drive-failure recovery code was added.

### F3. K2161 import is not proven end to end after the fix

The manifest checksum and every payload hash now pass on the real K2161 tree. The import was last run through the Prepare wizard before the fix, and it was rejected. After F1 is fixed, re-run the real flow: Garage S2116 job, Prepare, automatic detection of the archive in Downloads, extraction, manifest check, staging. Do not write the firmware to a card. This is the missing piece of M7.13 for the Harman Audi path.

## Should fix

### F4. The Harman signature rule is strict and tested on one build only

The new validator requires `[Signature]` to be the last section with exactly eight lines named `signature1` to `signature8`, each a 32-digit hex value, and nothing after them. A trailing blank line, a different count, or a different quoting style makes the checksum "invalid". Only K2161 was tested. Check the same rule on K3344, K3346, K2589, K3343, K3663 and P3241 when those archives are available, or relax the trailing-content rule. The code comment says it verifies the checksum only and does not authenticate the signature, which is correct. Keep that wording in the UI if the result is shown to the user.

### F5. Large uncommitted diff on `main`

About 14,000 added and 500 removed lines across more than 30 modified files, plus `docs/research/` and the acceptance note, are uncommitted on `main`. This includes disk-writing code in `crates/media` and `crates/elevate`. Split it into reviewable commits (media and elevate hardening, verify fix, catalog hashes, UI, docs) before more work lands on top. Commit only when the owner asks.

### F6. M4.4 drafts were not promoted

The task asked to confirm the MHI2, MHI2Q and MST2 T catalog and turn the drafts into working entries. The plan marks M4.4 done, but all 32 catalog files that carry the flag still have `verified: false` and none has `verified: true`. The acceptance note says "No broad hardware verification flags changed", which is a defensible choice, because nothing was tested on a unit. The owner needs to decide which entries, if any, become `verified: true` on the strength of the owner's confirmed Q5 run and the source review, and which stay unverified.

### F7. Gracenote packages still have no identity marker

M5.6 is ticked, but the original open point remains: the three EU packages have no marker the app can use to recognise a Gracenote database on a card or in an archive. The catalog also records no confirmed card format for VW, Skoda and Seat and no menu path outside Audi. Either add a marker from a real archive or keep M5.6 open for this part.

## Cannot be done without outside access

- **M7.13 / M7.19 login flow.** MIB Solution still answers HTTP 530 (Cloudflare 1033). MIB Vault answers HTTP 429 to a plain HTTP client but opens normally in a browser (the K2161 page lists the archive, 2.3 GB, 3 anonymous downloads a day). The authenticated browser completion needs the owner's Vault account, so it was not attempted. No credentials were entered and no new download was started.
- **M7.18 Delphi firmware.** No original Delphi release is available. Delphi packages (POI, logos, station database) stage correctly. Firmware stays closed.
- **M7.17 Alpine MH2p.** Identification and refusal only. There are no original packages, so no validator was added, as planned.

## Loose ends from the first pass

- The first pass left three development app processes running (the dev build and two bundled test builds named VAG Test and VAG Print, plus the `pnpm tauri dev` server). They are old builds from before the K2161 fix. Close them before the next UI run.
- Test card state: the 15.8 GB card (`VAGFIX_TB`) was read only. The 124.94 GB card (`PHSD128`) was erased with the owner's approval, formatted exFAT as `VAGTEST` and holds the P470 files (over 13 GB written). It contains no firmware that should be kept.
- Local Node is 25.9 while `app/ui/package.json` asks for `^26.0.0`. Tests and lint ran anyway, but check that CI uses 26.

---

# Second run: the real app, 2026-12-18 (evening)

An isolated debug bundle (`VAG QA`, own bundle identifier and profile) was built from the current working tree, which includes the K2161 checksum fix, and clicked through on macOS. The owner supplied one SD card in the built-in reader (124.9 GB) and allowed it to be erased, formatted and written. No code was changed. Findings F1 to F7 above are unchanged and still open.

## UI cases run

| Area | Result |
| --- | --- |
| Settings: theme (light, dark), language, expert mode, cache folder chooser (opened and cancelled), AI section without a key | pass |
| Settings persistence after restart (theme, language, cars) | pass |
| Garage: add car, decode panel, bad train, year range, "Where do I find this?", Enter submits | pass, see F17 |
| Prepare goals: T1 Golf MHI2, T2 Q5 US (expert on and off), T5 Delphi, S2116 Audi | pass, goals match the current catalog |
| Prepare recipe, download, two-step erase, write: M.I.B. toolbox to the SD card with the real-capacity check | pass, 14 steps appear afterwards |
| Download: M.I.B. toolbox (15.6 MB) and chefranov POI (2.9 MB) automatic and verified | pass |
| Download: Gracenote opens the MIB Vault page in the browser, waits, cancel returns cleanly | pass |
| Steps: Next, Previous, arrow keys, progress never goes down, help panel with a catalog answer, print preview (2 pages), outcome, report text | pass, report holds no names, paths, serials or drive data |
| Library: list, verify again, delete with confirmation, empty state | verify again fails, see F10 |
| Drives: list shows only the SD card, label validation, two-step erase, backup guard, saved backups table | pass, see F11 |
| Guides page and Assistant page without a key | pass |
| Firmware import of the original Audi K2161 archive through the native file chooser | **fail, F8** |

## New findings

### F8. A real Harman firmware archive is rejected as "incompatible" (blocker for M7.13)

Case: S2116 car, Prepare, firmware update, "Choose file manually", the original `MHI2_ER_AUG22_K2161_MU1421 (A4-A5-Q5-Q7).7z` (SHA-256 matches the catalog).

Result: unpacking runs, then the panel shows "Firmware MHI2_ER_AUG22_K2161 is incompatible with MHI2_ER_AUG22_S2116." (`firmware_train`). The manifest checksum now passes, so the F1 to F3 fix works, but the next check fails.

Cause, reproduced outside the app with the real manifest:

- `check_metainfo` in `app/src-tauri/src/prepare/stage.rs` builds the unit with `variant: current.brand()`, which is the brand token of the train (`AUG22`).
- The real manifest lists hardware variants in `variant`, `variant2`, ... (`FM2-H-N-EU-AU-MLE` and 15 more). `AUG22` never matches them, so `Metainfo::accepts` returns `Rejected` with `train=Match variant=Mismatch region=Mismatch` for every build of the train, including P2116 and K2156. `SupportedTrains` itself does list `MHI2_ER_AUG22_S2116*`.
- The unit tests use a synthetic manifest with `variant=AUG22` (`stage.rs`, `("Europe", "1421\nvendor=Audi\nvariant=AUG22", None)`), which hides the problem.

Fix direction: do not compare the brand token with `variant`. Pass `variant: None` (unknown) unless the app really knows the hardware variant, and keep the `AU57X` mismatch test working by checking brand separately. Add a test that loads the real K2161 header (variants, regions, SupportedTrains, signature) and accepts S2116, P2116 and K2156. The "Europe" region check passed in the harness once the market list was used, so region needs no change.

### F9. Stale browser-import error stays on other pages

After the failed K2161 import and "Save and return to cars", the red panel "Download in your browser / Firmware ... is incompatible" is still shown on the Library page, with a Close button, until closed by hand. It belongs to a finished attempt on a different job. Clear it when the job is left, or scope it to Prepare.

### F10. "Verify again" fails on a package that was just written as verified

M.I.B. toolbox V3.6.0 (unmodified upstream zip, cached by the app) downloads, stages and writes to the card with the drive result `verified: true`. In Library, "Verify again" then reports "Check failed: Files in M.I.B. - More Incredible Bash do not match its metainfo2.txt (1 in total): Launcher/final/hashes.txt". The two checks disagree. The card copy of `hashes.txt` is 325 bytes and its own `CheckSum` entry is for `finalScript.sh`. Find which rule the staging path skips (probably the `skipMetaCRC` / hash-file handling of the toolbox) and apply the same rule in Library, or the user is told a good package is bad.

### F11. Drives: the card is ejected after saving a backup, then "Format now" fails

On the Drives page the SD card holds an empty `backup` folder (the toolbox placeholder), so the backup guard asks for a save. After "Save backup to computer" succeeds, the card disappears from the system (the app ejects it) and the green "Format now" button immediately fails with "The drive is no longer connected. Insert it again and select it." For a built-in SD reader this means a physical re-insert is needed. Either do not eject after a backup save, or say that the card must be re-inserted. The saved-backups table also lists the placeholder as a backup of 0 bytes and 2 files.

Related: after the toolbox write the app reports the stage list (Prepare, Capacity check, Format, Write, Verify, Eject) in the code, but the Prepare drive card shows only an unlabeled bar and the wizard jumps to Steps, so the "Capacity check passed" alert is never seen. The card was left mounted and writable with `.Spotlight-V100` and `.fseventsd` created in the same minute, although the plan expects an ejected card without those folders. Check whether macOS re-mounts the card after the eject, and whether `.fseventsd` should be cleaned last as the code comments say.

### F12. Sizes missing in Prepare

- The firmware recipe shows "2.3 GB" for the archive, but the Download step shows "Size unknown" for the same file, and the firmware drive says "Needed size unknown".
- For the toolbox and Gracenote the size is also unknown (the catalog has none), which is expected.

### F13. Recipe asks for two extras cards for POI and Gracenote

Toolbox-free recipe for the Golf (POI, 3.2 MB, plus Gracenote) lists two separate FAT32 "Extras drive" cards (`VAGFIX_EXT`, `VAGFIX_EXT2`), both erased. Confirm that two cards are really required. If not, combine them.

### F14. Smaller defects

- Cosmetic: a stray glyph is drawn before the target line in the firmware step ("MHI2_ER_AUG22_K2161 MU1421 · Next step · Final target").
- Cosmetic: "Update available· MHI2_ER_AUG22_K2161" on the Garage card has no space before the dot.
- Minor: while a local file is being unpacked the panel is titled "Download in your browser". When waiting for a browser download the same files get two sets of controls ("Choose file manually" appears in both blocks).
- Minor: saving a car with an empty name or a year of 1800 leaves Save disabled with no text for the missing name. The year message appears only after leaving the field.
- Minor: the Ukrainian goal text for a train missing from the catalog reads "Перевірте Train або оновіть каталог" (English word left in).
- Minor: the product is "VAG Flash" in the app and the guides, but the repository, the project instructions and the card labels (`VAGFIX_FW`, `VAGFIX_TB`, `VAGFIX_EXT`) still say VAG FIX. Decide on one name.
- Note: `AGENT_TEST_PLAN.md` is out of date (it expects an empty Guides page and no Delphi goals). Delphi cars now show goals as disabled with "Check unit details".

## Not done in this run

- Firmware write: nothing was written for K2161 (rejected by F8). After the fix, re-run the same flow, then the card write.
- Capacity check with a fake card, unplugging during a format, the Library logo picker and the Ukrainian station database builder were not repeated. The card was removed from the reader by the app (F11), so the last FAT32 format from the Drives page was not completed. Re-insert the card and run it once.
- AI features: no API key is saved in the QA profile, so key test, photo reading and assistant streaming were not run.
- 1024 x 680 minimum window and the keyboard focus order were not measured.
- Authenticated MIB Vault or MIB Solution download: not attempted. MIB Solution still answers HTTP 530.

---

# Fix pass, 2026-12-18 (night)

All findings above were worked through on the uncommitted working tree. Nothing was committed. No firmware was written to a card; no card was in the reader during this pass.

## Status per finding

| Finding | Status | Fix | How it was checked |
| --- | --- | --- | --- |
| F1 clippy | fixed | `i < field.line` in `crates/verify/src/metainfo.rs` | `cargo clippy --workspace --all-targets -- -D warnings` clean |
| F2 UI lint | fixed | write keeps the job id it started with and reloads that job after a failure | `pnpm lint` clean, `FirmwareFlow.svelte.test.ts` |
| F3 K2161 end to end | fixed | F8 plus the unlisted-file rule below | Real app (`VAG QA` bundle): S2116 job, Prepare, firmware goal, "Choose file manually", original K2161 7z. Unpacked and accepted; the firmware step shows 4.9 GB needed on the card and 4.5 GB unpacked, and the wizard reaches Drives asking for a card. Nothing written. |
| F4 signature rule | relaxed | any number of `signatureN` keys in order, quoted or bare even-length hex, trailing blank lines allowed; still verifies the checksum only, not the signature | `harman_checksum_excludes_only_the_complete_signature_trailer`; opt-in `original_k2161_manifest_lists_s2116_p2116_and_k2156` on the real manifest. Other Harman builds (K3344, K3346, K2589, K3343, K3663, P3241) were not available. |
| F5 uncommitted diff | owner decision | not changed; commits only on request | Suggested split below. |
| F6 `verified` flags | owner decision | not changed | All flags stay `verified: false`. |
| F7 Gracenote marker | fixed (follow-up) | v24 and v25 downloaded (MEGA links from the MIB wiki; both match the catalog SHA-256). Each package now expects `metainfo2.txt` and `Gracenote2`, and names its build in `rev.txt` and its part number in `gracenote.json`. v26 follows the same pattern but was not opened. | `gracenote_releases_are_told_apart_by_their_own_files`, opt-in `original_gracenote_archive_matches_its_catalog_marks` passed on the v24 and v25 archives |
| F8 Harman manifest rejected | fixed | `lists_train` in `app/src-tauri/src/prepare/stage.rs` checks `SupportedTrains`; the brand token is compared with `variant` only when the manifest lists brand-like variants; markets map Europe/RoW and North America; vendor `HARMAN (HAD)` is read as `HARMAN` | `harman_manifest_accepts_listed_trains_whatever_the_hardware_variant` (real header shape, S2116, P2116, K2156 accepted, AU57X refused), `original_k2161_header_imports_for_s2116` (Delphi vendor refused), opt-in tests on the real tree |
| F8 follow-up: files outside the manifest | fixed | the real K2161 tree has 15 files in no `Dir` section (see `docs/SOURCES.md`). Unlisted files are allowed only when the archive SHA-256 matches the catalog pin for that target; any other archive with extra files is still refused | `original_k2161_header_imports_for_s2116` (empty and wrong SHA-256 refused, pin in upper case accepted); opt-in `original_k2161_tree_is_accepted_only_when_pinned` counts the 15 files |
| F9 stale import error | fixed | Prepare reset dismisses its own import panel; Library shows the panel only for a running import or its own one | `FirmwareFlow.svelte.test.ts` "failed Prepare import ..." |
| F10 Verify again on M.I.B. | fixed | a manifest with `skipFileCopyCrc = "true"` gives "unverified", not "damaged" (the unit skips those hashes too) | `hash_mismatch_is_not_damage_when_the_manifest_skips_file_checks`; opt-in `original_mib_toolbox_is_not_reported_as_damaged` on the V3.6.0 tag archive |
| F11 eject after backup | fixed, checked on a card | read-only jobs (save backup, read identity) remount instead of ejecting; empty toolbox placeholder folders are no longer a backup; eject falls back to `diskutil eject` when DiskArbitration refuses (FSKit on macOS 26); the Prepare Drives step stays put after the last card with a visible stage label and a Next button | `only_writing_jobs_eject`, `a_fresh_toolbox_placeholder_is_not_a_backup`, UI test "stays on Drives after the last card". Real card, see "Card run" below. |
| F12 sizes | fixed | the firmware file in Download shows the recipe size ("about 2.3 GB on the mirror"); after import the step shows the needed space | UI outage test; real app |
| F13 two extras cards | kept, explained | both packages need their own `metainfo2.txt` at the card root, so they cannot share a card; the recipe now says so | UI test "two extras cards ..." |
| F14 stray glyph | fixed | Lucide chevron instead of the WebKit disclosure triangle in the route summary | real app |
| F14 "available·" | fixed | space restored | UI test on the Garage card text |
| F14 import title | fixed | local files show "Import a file from this computer"; duplicate pending controls hidden while an import runs | `BrowserImportPanel.svelte.test.ts`, real app |
| F14 car editor | fixed | Save stays disabled with an explanation for a missing name; the year message shows once four digits are typed | UI test "car editor explains ..." |
| F14 "Train" in Ukrainian | fixed | "трейн" in all Ukrainian messages | message files |
| F14 product name | fixed (follow-up) | The owner chose VAG Flash. Card labels are now `VFLASH_FW`, `VFLASH_TB`, `VFLASH_MAP`, `VFLASH_EXT` (`VFLASH_FW2` and so on still fit 11 characters). The POI source id is `vagflash_poi`. Jobs planned with the old labels still resume. Docs and local instructions say VAG Flash. | media plan, label and legacy-job tests |
| F14 test plan | fixed | `AGENT_TEST_PLAN.md` T5 and S7 updated | |
| Loose ends: old processes | done | old dev and test builds closed | |
| Loose ends: Node 26 | open | CI reads `.nvmrc` (26); local Node is 25.9 | |

## Checks

| Check | Result |
| --- | --- |
| `cargo fmt --all --check` | pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass |
| `cargo test --workspace` | pass, 631 passed, 10 ignored |
| `cargo deny check` | pass |
| `cargo xtask catalog check` | pass (62 sources, 88 trains, 465 builds, 50 transitions, 26 packages) |
| `pnpm lint` | pass |
| `pnpm check` | pass, 0 errors, 0 warnings |
| `pnpm test` | pass, 30 files, 174 tests |
| `cargo xtask lint-ui` | pass |
| Opt-in on originals: K2161 manifest, K2161 tree (15 unlisted files, accepted only when pinned), M.I.B. V3.6.0 tag archive | pass |
| Real app, K2161 through Prepare | pass, reaches Drives; nothing written |

## Card run (same night)

The owner inserted the 124.9 GB card (`VAGFIX_TB`, M.I.B. V3.6.0 written by the earlier run, only the empty `backup` placeholders) in the built-in reader and allowed it to be erased. The owner answered both macOS password prompts.

| Case | Result |
| --- | --- |
| Drives, FAT32 format with a 38-byte `backup/logs/mib.log` added to the card | the backup guard stops the format and asks for a save |
| "Save backup to computer" | saved and verified (38 B, 3 files); the card stays attached and mounted at `/Volumes/VAGFIX_TB` |
| "Format now" right after the save | formatted, read back, ejected in about 40 s; macOS did not mount it again |
| Re-inserted card with only the two empty toolbox placeholders, Prepare K2161 "Erase and write" | the guard lets it through without asking (placeholders are not a backup) |
| K2161 write: FAT32, `VAGFIX_FW`, no capacity check | "Written and verified"; the wizard stays on Drives with Next, the Steps screen shows 16 steps; the card was ejected and not mounted again |

The card now holds K2161 for S2116 and was not put into a car. The only macOS folders seen were created when the card was re-inserted and mounted by hand, before the app formatted it.

### F15. FAT32 raw writes are slow (new)

The K2161 write (4.5 GB) took about 18 minutes to write and 3 minutes to verify. During the write the card ran at about 3 MB/s with 0.5 KB average transfers (`iostat`), while verify read at about 30 MB/s. The raw FAT32 path (`crates/media/src/fat.rs`, `fatfs` over `Aligned`) updates FAT sectors one 512-byte read-modify-write at a time for each new cluster, and SD cards are slow at small scattered writes. A sector cache for the FAT region (flushed before verify) or allocating each file's clusters in one run should bring this near the card's sequential speed.

Fixed the same night: `crates/media/src/cache.rs` puts a write-back sector cache between `fatfs` and the device for every mounted volume. Small writes are held and written out in runs of up to 4 MiB, small reads read 64 KiB ahead, and large writes go straight through. `write_tree` flushes at the end, and a flush empties the cache, so the verify pass reads the card and not the cached copy. `Volume::unmount` writes out the clean flag that `fatfs` leaves unflushed. The backup check keeps writes uncached so its read-only guard still fails at once. Tests: `file_data_and_fat_updates_reach_the_device_in_long_runs` (an 8 MiB file: over 1000 sub-cluster writes without the cache, at most 32 with it, data read back and verified), a property test against a plain buffer with random writes, reads and flushes, run batching and bad-write tests. The full suite passes (635 Rust tests, 174 UI tests). Measured on the same 124.9 GB card by writing K2161 again with a rebuilt `VAG QA`: format, write, verify and eject took 7.5 minutes from the password prompt (before: about 22). The write ran at about 17-26 MB/s in large transfers (before: about 3 MB/s in 0.5 KB transfers) and verify at about 58 MB/s; the result was "Written and verified" and the card was ejected.

## Still open

- The unit itself: the K2161 card was not tried in a car.
- Other Harman builds for the signature and unlisted-file rules.
- The other disclosure lists (for example "Compatibility and sources") still use the native WebKit triangle. It is a standard marker, not the stray glyph from F14, but it looks different from the new chevron.
- Owner decisions: F5 commit split. F6 decided 2026-12-19: `verified: true` only for `audi_rsdb`, `logos/audi-rsdb` and `after-update/mhi2`, the entries run on the owner's Q5 MHI2Q.
- ~~Open the v26 Gracenote archive and run the opt-in test on it.~~ Done 2026-12-19: SHA-256 matches, the opt-in test passes; v26 wraps its files in one folder (see `docs/SOURCES.md`).
- Gracenote from the settings menu is reported only by Audi owners. The VW, Skoda and SEAT paths in the procedure are the ones each maker documents for map updates. Check one on a unit.

Suggested commit split for F5: (1) `fix(media,elevate)`: backup placeholder, read-only jobs, eject fallback; (2) `fix(verify)`: signature trailer and `skipFileCopyCrc`; (3) `fix(app)`: Harman manifest import; (4) catalog hashes; (5) UI fixes and messages; (6) docs.

## Follow-up (same night): name, Gracenote marker and menu paths

- Name: VAG Flash everywhere. Card labels now use the `VFLASH_` prefix. Old jobs keep their own labels: the plan comparison ignores a label change, because the unit does not read it.
- Gracenote marker: see the F7 row. In both archives, the `metainfo2.txt` holds a signed Audi navigation header followed by a `[common]` with `release = "Gracenote2"`, `UserSWDL = "true"`, `skipFileCopyCrc = "true"` and the variants FM2, FMQ and QC2 for Europe. It names no brand, so the same package serves Audi, VW, Skoda and SEAT.
- Menu paths: three research agents collected sources, and each official document was read from its own text. The procedure now has a start step per brand:
  - Audi: the two TSB menus.
  - VW: Discover Pro guide.
  - Skoda: Columbus guide.
  - SEAT: Ateca manual.
  - Every brand also gets the service-mode route from the MIB wiki.
  - Known failures from M.I.B. issue 357 and discussion 211 are listed.
- Checks: fmt, clippy, 637 Rust tests (11 ignored), the opt-in test on v24 and v25, 174 UI tests, lint, svelte-check, `cargo deny` and `catalog check` all pass.
