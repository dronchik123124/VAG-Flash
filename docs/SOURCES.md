# Sources

Everything VAG Flash downloads, links to or learns from, with its status on the date it was last checked. This file is the human-readable side of `catalog/sources`; keep the two in sync.

Last full review: **2026-11-30**. MIB3, Audi MMI 3G and MH2p sources reviewed on **2026-12-11**.

Status values: **up** (reachable and working), **limited** (works with login, rate limits or a bot checkpoint), **down** (unreachable), **stale** (reachable but no longer updated), **link only** (we point users there and never fetch automatically).

## How sources are used

- VAG Flash never hosts, mirrors or seeds firmware, map data, toolboxes or logo packs. The catalog stores names, sizes, checksums and links only.
- Every downloaded file is checked against a checksum before it reaches a drive. Files with no known checksum are verified against the hashes inside their own `metainfo2.txt` and flagged as "unverified source" in the UI.
- Automated access (health checks, the knowledge pipeline) respects `robots.txt`, `Content-Signal` headers and published terms. Sites that disallow automated or AI access are link-only.
- Text from forums is summarised and linked, never copied. Photos are linked, not embedded, unless the site owner gives permission.

## 2026-12-15 source review

- MST2 activation: the Technisat/Preh match is contradicted by the documentation. Do not use that package on T units.

The owner confirms permission to use FM-DX data for this project. This does not establish an open license for third parties or rights to other providers' images. The [logo repository](https://github.com/dronchik123124/VAG-Flash-logos) already contains 351 images at local revision `3296973`. All passed `cargo xtask logos check` with provenance. A local checkout alone does not establish a downloadable release.

## Firmware archives

| Source | Covers | Status | Notes |
|---|---|---|---|
| [mibsolution.one](https://mibsolution.one) | All families (FileRun archive, root `MQB_Solution/`) | down | Cloudflare error 1033 since 2026-10-22. Earlier outages in April and October 2025 ([M.I.B. #681](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/681), [#804](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/804), [#1027](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/1027)). Public guest login, no checksums, no API. Last good archive.org capture: 2026-09-20. |
| [mibvault.com](https://mibvault.com) | MIB1 to MIB3, all suppliers, about 1.8 TB | limited | Positions itself as the MIB Solution replacement with the same folder layout. Plain Team ([terms](https://mibvault.com/legal)). 3 downloads a day anonymous, 25 with a free account. Vercel bot checkpoint. Per-train pages (`/firmware/<TRAIN>`), part-number pages (`/part/<PN>`), wiki mirror and an in-browser SD checker. `robots.txt` disallows `/api/` and `/search`. |
| [web.archive.org](https://web.archive.org/cdx/search/cdx?url=mibsolution.one*) | Fragments of the MIB Solution listings | up | Useful for reconstructing folder structure. Not a usable mirror. |
| Ad-hoc MEGA / Google Drive links | Varies | link only | Posted in GitHub issues and Telegram. Unknown provenance; never used without a catalog checksum. |
| Audi SD Creator / Mirror Server | Official Audi updates | link only | Dealer-only ([TSB MC-10254057](https://static.nhtsa.gov/odi/tsbs/2024/MC-10254057-0001.pdf)). |

Known pitfall: at least one archive file was labelled with a different build than the `release` field inside its `metainfo2.txt` ([#1027](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/1027)). VAG Flash always trusts `metainfo2.txt` over the file name.

Original Harman archives do not match their own manifest exactly (checked 2026-12-18 on `MHI2_ER_AUG22_K2161_MU1421`, the archive whose SHA-256 is pinned in the catalog). The manifest `variant` keys list hardware variants (`FM2-H-N-EU-AU-MLE` and 15 more), not the train's brand token, and `vendor` reads `HARMAN (HAD)`. The `[Signature]` section after `MetafileChecksum` is excluded from that checksum. Fifteen files sit outside every `Dir` section: `MMX2/img_ver.txt`, ten `IOC/Main/21/default/V850*` images, `RCC/rcc_version_info.txt`, `RCC/flashlock_supported` and the RCC `prescript.sh` and `postscript.sh`. All listed payload hashes pass. VAG Flash accepts unlisted files only when the whole archive matches a catalog SHA-256; a modified or unpinned archive with extra files is still refused.

The sampled Škoda TechniSat archive has no `SupportedTrains` key (checked 2026-12-19 on `MST2_EU_SK_ZR_P0480T.7z`, SHA-256 pinned in the catalog). The header names the build in `Release`, has `Vendor = "TechniSat"`, `MUVersion = "0480"`, `Region = "Europe"`, `Region2 = "RoW"` and six numeric hardware variants (`37201`, `37202`, `37204` to `37207`). The whole archive sits in one `MST2_EU_SK_ZR_P0480T/` folder. VAG Flash matches such a manifest by its `Release` train and supplier and does not read numeric variants as brand tokens.

MIB Vault, 2026-12-19: the [MST2 - DELPHI folder](https://mibvault.com/files/MST2%20-%20DELPHI) lists the Congo & Duke activator both as an unpacked folder and as `MST2_Activator_Made_By_Congo_and_Duke_v3.0_Unbroken.zip` (3276093 bytes). The ZIP was downloaded; its SHA-256 matches the "Verify & trust" value, its `metainfo2.txt` names it the MST2 Delphi activator (build 26.04.2023), and `metainfo2.txt`, `common` and `EXCEPTION_LIST` sit at the archive root. The catalog previously pointed at the unpacked folder, which the browser import cannot take. A Download button has no link: the file comes from a POST to `/api/download` behind a bot check, so there is no stable direct URL to open.

MIB Vault, 2026-12-19: signed-in transfers in Safari ran at about 4 MB/s, and an anonymous download first offers a paid fast option next to the free 50 Mbps one. Both firmware pages were opened by VAG Flash after MIB Solution answered 530; the HEAD probe of a Vault firmware page answers 429, which the app treats as reachable in a browser.

## Unit and train lookup

### MST2 manifests and workshop bulletins, 2026-12-21

The catalog keeps the SHA-256 of a root `metainfo2.txt` in `metainfo_sha256`. The separate `sha256` field identifies an entire archive. A digest match only establishes that the bytes match a particular sample. No OEM signature was authenticated. No firmware is redistributed.

| Package | Root manifest SHA-256 | Observed fields and limits |
| --- | --- | --- |
| [VW EU PQ P0255T](https://www.t6forum.com/threads/clock-shows-00-00-fixed-by-vw-release-dec-25.63875/) | `994757e05242cc1b60db042d3992855be6185a7bed5fe3a5812b256c9f0db121` | Read the 167028-byte root file in the Caravelle owner's RAR mirror via HTTP byte ranges. TechniSat, MU0255, Europe and RoW, variants 17214 through 17217. The owner reports 0254 to 0255 without a complete starting train. [Vault](https://mibvault.com/firmware/MST2_EU_VW_PQ_P0255T) lists RAR and ZIP files. The RAR sample does not establish ZIP contents or an archive checksum. |
| [Škoda EU ZR P0480T](https://mibvault.com/files/MST2%20-TechniSat%20Preh/Firmware/SKODA_ZR/EU) | `9391fb3c85e553560e26c4cf79b6ba039a029f202e06aa380f8bf2f71166804e` | Rechecked the 205409-byte root file from the cached 7z. TechniSat, MU0480, Europe and RoW, variants 37201, 37202, 37204, 37205, 37206 and 37207. This evidence applies only to the Škoda release. |

Both samples pass the embedded manifest checksum check. Neither root declares `SupportedTrains`. A component may cover only a subset of the root variants. The [community variant table](https://github.com/mattcabb/mib2std-toolbox/blob/master/Research/variants.csv) also distinguishes numerical variant IDs from part numbers.

[MIB Helper](https://mib-helper.com/index.php?train=MST2_EU_VW_E0220D) lists P0231D MU0633 for E0220D. A [separate owner account](https://www.motor-talk.de/forum/updates-aus-tpi-s-nicht-gemacht-t6807219.html) attributes 3Q0035846 MU0624 to MU0633 to TPI 2051186/2, without a starting train. The [MIB Vault release page](https://mibvault.com/firmware/MST2_EU_VW_P0231D) and the Delphi directory disagree with the TechniSat/Preh label on its file row. The mirror's Verify dialog gives `f103c9c5a0e0bd46e88031af99d9b2996c3f9ff134a1d722c6615a4d9dc43532` for the complete `MST2_EU_VW_P0231D_MU0633_3G0919360GA.7z`. This alone does not establish hardware suitability.

The downloaded [P0231D archive from MIB Vault](https://mibvault.com/files/MST2%20-%20DELPHI/Firmware/VW/EU) was 3804727856 bytes and matched that SHA-256 exactly. The root `MST2_EU_VW_P0231D_3G0919360GA/metainfo2.txt` declares DELPHI and Europe. It contains four `common_Release_N` entries without a firmware release or MU of its own. The root links each MainUnit ID to a folder. The three firmware children identify themselves as DELPHI, Europe, MST2_EU_VW_P0231D and MU0633. None of the five manifests lists `SupportedTrains`, `BlockedTrains` or E0220D. All five embedded manifest checksums passed. The full payload and OEM signatures were not verified.

| Folder | Root mapping | SHA-256 of metainfo2.txt |
| --- | --- | --- |
| Package root | 17245, 17249, 17248 | `947c7f5b7e3313064229d7e22f655a0b6bde29ad7fc27e31e5b2de760cddefc7` |
| STD2Nav_EU_VW | 17245 | `598e4dda06f6e1b6984036ae5fca159d220257926f2b7bda888ec75ea4ac370c` |
| STD2Plus_EU_VW | 17249 | `19c1f083609fd1169190225c1249d1ff4a54d744d48a87f65f82bd67c3a72773` |
| STD2_EU_VW | 17248 | `f9fbe35a5d478a68d0312e5e713a338d35089ffae9284303586db2e9587b76ae` |
| ALPS_BT_CU | All three, Bluetooth component only | `7e88fc27b542613765f24f0cd5e0f3477580fced3d743eb923aa5c70e8fb3755` |

The ALPS component declares `step1_miniRESTART` and a broader list of regions and variants. Its name establishes no firmware prerequisite. The [community table](https://github.com/mattcabb/mib2std-toolbox/blob/master/Research/variants.csv) gives other IDs for similarly named Delphi folders. VAG Flash uses the observed package mapping and never infers a specific ID from the NAV key or a part number. Changing a single byte changes the reference digest. A matching root alone identifies only an index. A second selection must match the catalog's child digest and variant for that root.

To repeat the sample test, use an external directory with the unmodified TechniSat manifests as `pq.txt` and `sk.txt`. Add the Delphi files as `m0.txt` (root), `m1.txt` (ALPS), `m2.txt` (STD2), `m3.txt` (STD2Nav) and `m4.txt` (STD2Plus). Run `MST2_HEADERS=/path/to/folder cargo test -p vagflash-app --lib manifest::tests::observed_headers -- --ignored`.

The `service` status links an illustrated release or a previously documented target to the MU conditions of a VW workshop procedure. It never adds a path to the preparation engine. These examples apply only to the listed North American vehicles.

| Installed example | Workshop target | Conditions and source |
| --- | --- | --- |
| US VW PQ P0241T MU0241 | P0245T MU0245 | [2042343](https://static.nhtsa.gov/odi/tsbs/2015/MC-10122152-9999.pdf#page=3), selected MY2016 vehicles, PR 7UQ or I7B. [2055729/3](https://static.nhtsa.gov/odi/tsbs/2022/MC-10209131-0001.pdf) later replaced MU0253 with MU0254. The latter document gives no exact train. |
| US VW P0216D MU0597 | P0504D MU0613 | [2042467](https://static.nhtsa.gov/odi/tsbs/2015/MC-10122159-9999.pdf#page=4), MY2016 Golf, GTI or SportWagen, PR 7Q0, ODIS configuration. |
| US VW P0628D MU0751 or P0631D MU0753 | P0633D MU0755 | [91Q1 initial target](https://static.nhtsa.gov/odi/tsbs/2017/MC-10128058-9999.pdf#page=8) and [revision](https://static.nhtsa.gov/odi/tsbs/2017/MC-10157285-9999.pdf#page=8). VIN-specific MY2017 campaign, expired in 2020. The later bulletin also lists MU0752 without a source train here. |

Further references cover [ZR MU0245](https://static.nhtsa.gov/odi/tsbs/2015/MC-10133283-9999.pdf#page=3), [MU0757](https://static.nhtsa.gov/odi/tsbs/2021/MC-10197677-0001.pdf#page=2), [MU0883 including MU0890 as an input](https://static.nhtsa.gov/odi/tsbs/2023/MC-10236363-0001.pdf#page=3) and [MU0524 on USB](https://static.nhtsa.gov/odi/tsbs/2024/MC-10249417-0001.pdf#page=2). No exact train pairs were inferred from MU values alone.

### Volkswagen review, 2026-12-20

The [MIB Helper index](https://mib-helper.com/show.php?all=firmwares) yielded 223 unique, complete VW train IDs. The catalog matched 101 before this review and 222 after it. All 34 VW MST2 entries in that index were already present. The [MOI3GP detail page](https://mib-helper.com/index.php?train=MOI3GP_EU_VW_R4600L) rejected its own index entry. It remains outside the catalog. The 42 additional MST2 detail pages checked all gave `????` for installed MU. A target version cannot fill that field.

The [VW MST2 entries](../catalog/data/trains/mib2_standard.yaml) grew from 95 to 134. Evidence includes installed versions in VW bulletins for [Delphi P0216D](https://static.nhtsa.gov/odi/tsbs/2015/MC-10122159-9999.pdf#page=4), [P0628D](https://static.nhtsa.gov/odi/tsbs/2017/MC-10128058-9999.pdf#page=8), [P0633D](https://static.nhtsa.gov/odi/tsbs/2020/MC-10175358-0001.pdf#page=4) and [TechniSat PQ P0241T](https://static.nhtsa.gov/odi/tsbs/2015/MC-10122158-9999.pdf#page=3). The [ZR bulletin](https://static.nhtsa.gov/odi/tsbs/2015/MC-10133283-9999.pdf#page=3) is separate. Model, equipment and campaign restrictions prevent generalizing these procedures. A [European report](https://www.vwroc.com/forums/topic/11354-app-connect-activation-released-in-germany/page/4/) pairs P0216D with MU0617, while the US screen shows MU0597.

The [VW PQ folder](https://mibvault.com/files/MST2%20-TechniSat%20Preh/Firmware/VW_PQ/EU) includes RAR, ZIP and 7z as well as modified packages. The [ZR folder](https://mibvault.com/files/MST2%20-TechniSat%20Preh/Firmware/VW_ZR/EU) uses both hyphens and underscores before the card number. Of 84 VW MST2 filename examples, 75 are 7z, eight ZIP and one RAR. Garage previews the name only. RAR remains unsupported for firmware import. Listings have no effect on update authorization.

| Source | What it gives | Status | Notes |
|---|---|---|---|
| [VAGupdate](https://vagupdate.com/vag-infotainment-firmware-database-vagfrmser) | Archive labels, explicit MU values, card numbers | link only | Checked 2026-12-20. Commercial listings. MEN2_WW_VWPQm_P2210L lists both 7400 and 7500, so the catalog leaves MU empty. |
| [Blackmobile Volkswagen](https://blackmobile.pl/nawigacje/volkswagen) | Examples of full trains and Delphi MU values | link only | Checked 2026-12-20. Its P0231D value of 0631 conflicts with [MIB Helper](https://mib-helper.com/index.php?train=MST2_EU_VW_P0231D) and [Vault](https://mibvault.com/files/MST2%20-%20DELPHI/Firmware/VW/EU). Retain 0633. |
| [Digital Eliteboard](https://www.digital-eliteboard.com/threads/mib2-mst2-pq-preh-technisat-alles-richtig-freischalten.494459/page-36), [toolbox issues](https://github.com/olli991/mib-std2-pq-zr-toolbox/issues/712) and [discussions](https://github.com/olli991/mib-std2-pq-zr-toolbox/discussions/518) | Owner observations | link only | Checked 2026-12-20. The cited train and MU apply to the reporting unit. No general hardware or installation claim follows. |
| [mib-helper.com](https://mib-helper.com) | Decodes a software train, shows latest official and latest possible firmware, map packages, station logo database and POI links | up | This is the "MIB Helper" from the original brief. Public beta v0.12.2, run by the forum user "mr-fix" ([OBDeleven thread](https://forum.obdeleven.com/thread/17413/helper-lookup-tool-main-units)). No API, no export, "All Rights Reserved", `robots.txt` returns 403. Per-train URL: `https://mib-helper.com/index.php?train=<TRAIN>`. A seatcupra.net moderator calls parts of it out of date. The owner states that permission to use its data in this project exists (recorded 2026-12-19; scope and form of the permission not written down yet). This does not make it an open license for third parties. Checked 2026-12-19 against the catalog: of 332 builds on both sides, 293 have the same MU and none has a different number (the rest are `????` or letter MUs on the site). Its per-train "latest official" was used for `latest` markers only where the build was already in the catalog with the same MU, nothing newer was known, and the mibwiki mirror list agreed or had no entry. It is sometimes wrong: for `MST2_EU_SK_PQ_P0363T` it names the older P0359T as latest, and some of its "latest" builds have no file anywhere ([M.I.B. discussion 300](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/discussions/300)). |
| [MIB Vault firmware pages](https://mibvault.com) | Every known build per train, part-number pages | limited | See above. |
| [MIB wiki mirror on MIB Vault](https://mibvault.com/wiki) | Train prefixes, supplier mapping, conversion notes | limited | Original at mibwiki.one sits behind a JavaScript challenge and disallows all crawlers. |

## Toolboxes

| Project | Families | License | Latest release (2026-11-30) | Install medium |
|---|---|---|---|---|
| [M.I.B. - More Incredible Bash](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash) | MHIG, MHI2, MHI2Q (Harman) | GPL-2.0 plus "not for commercial use" | V3.6.0 stable (2023-06-08), V3.8.0 pre-release (2026-10-07) | Full-size SD, FAT32, slot SD1 |
| [jilleb/mib2-toolbox](https://github.com/jilleb/mib2-toolbox) | MIB2 High, MIB2.5 High | MIT | v4.1 (2021-02-27); master is V4.11, pushed 2026-08-24 | SD, FAT32, over 1 GB |
| [olli991/mib-std2-pq-zr-toolbox](https://github.com/olli991/mib-std2-pq-zr-toolbox) | MIB2 Standard Technisat/Preh (MST2 PQ/ZR). Not Delphi. | MIT | v1.5.1 (2026-11-03) | SD, FAT32, over 1 GB; USB for some methods |
| [jilleb/mib1-toolbox](https://github.com/jilleb/mib1-toolbox) | MIB1 High | MIT | none (last push 2020-05-27) | SD, FAT32 |
| [jilleb/mib3-toolbox](https://github.com/jilleb/mib3-toolbox) | MIB3 | MIT | none (last push 2026-08-24) | Research scripts, not an installable toolbox |
| [dspl1236/MMI3G-Toolkit](https://github.com/dspl1236/MMI3G-Toolkit) | Audi MMI 3G High, 3G+, VW RNS-850 | MIT | payload pre-releases only (2026-04-25), never used | SDHC up to 32 GB, FAT32. Cards come from the [web builder](https://pages.hausofdub.com/dspl1236/MMI3G-Toolkit/), which saves `MMI3G-Toolkit-<date>.zip` with `copie_scr.sh` and `run.sh` at the root (checked 2026-12-11). Its `robots.txt` blocks AI crawlers, so it is browser-only. |
| [LawPaul/MH2p_SD_ModKit](https://github.com/LawPaul/MH2p_SD_ModKit) | MH2p (Audi MIB2+ High, Touareg, Porsche PCM5) | CC BY-NC-SA 4.0 | none (last push 2025-03-04) | SD or USB, FAT32 with `Data` and `Meta` at the root; drives over 32 GB work once formatted FAT32. The [web builder](https://lawpaul.github.io/MH2p_SD_ModKit_Site/) saves `MH2p_ModKit_Mods_Bundle.zip` (checked 2026-12-11). |
| [t0chk/Q3Team-MH2p-GEM](https://github.com/t0chk/Q3Team-MH2p-GEM) | MH2p | CC BY-NC-SA 4.0 | 3.7.0 (2026-02-08) | SD, FAT32. Its GEM screen "RSDB Q3Team" backs up and installs `VW_STL_DB.sqlite` from the card root (`Storage/gemfiles/scripts/q3t_update_rsdb.sh`, read 2026-12-11). |
| [superkolos/Audi-MIB2-Toolbox](https://github.com/superkolos/Audi-MIB2-Toolbox) | Audi MHI2 | CC0-1.0 | none (last push 2021) | SD, FAT32 |

No project publishes a machine-readable compatibility list. VAG Flash keeps its own table keyed by train prefix and fetches release tags and dates live from the GitHub API, cached to stay under the anonymous rate limit.

Release assets as seen through the GitHub API on 2026-12-05: M.I.B. V3.6.0 has no release assets, so its download is the source archive GitHub builds for the tag; jilleb/mib2-toolbox v4.1 has one zip asset without a `digest`; olli991 v1.5.1 has one zip asset with a `sha256:` `digest`, which VAG Flash uses as the expected hash when the catalog has none.

Because the M.I.B. V3.6.0 download is a source archive without a published hash, a file cached or picked by hand is also checked by content: its `VERSION` file reads `V3.6.0 "QR Edition"` ([raw file at the tag](https://raw.githubusercontent.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/V3.6.0/VERSION), read 2026-12-17), so an archive of another tag is refused even when its folder layout matches. Gracenote EU v24–v26 use the SHA-256 of each complete ZIP as the version marker.

The M.I.B. V3.6.0 source archive lists `Launcher/final/hashes.txt` in its `metainfo2.txt` with a hash that does not match the file, and sets `skipFileCopyCrc="true"` (checked 2026-12-18 on the GitHub tag archive). The unit skips the per-file check for such a package, so VAG Flash reports it as unverified by manifest rather than damaged.

Because of the non-commercial clauses on M.I.B. and the MH2p kits, VAG Flash downloads these from upstream at the user's request and never bundles them.

## Navigation maps

[MIB Wiki map links](https://github.com/LateAlways/mibwiki-mirror/blob/main/docs/General%20information/Maps%20download%20links/index.md) identify a separate [Volkswagen P0780 EU archive](https://navigation-maps.volkswagen.com/vw-maps/Update_25_25/P0780_MIB2P_EU.7z) for MH2P. On 2026-12-15 HEAD returned HTTP 200, 30,408,258,810 bytes, last modified 2025-08-25, MIME text/plain. The first 32 bytes confirm the 7z signature. The older [P750 link](https://navigation-maps.volkswagen.com/vw-maps/P750_MIB2P_EU.7z) returned HTTP 404. No complete payload, checksum or Audi fit was verified.

The [MH2P map folder](https://mibvault.com/files/Maps/MH2P) lists EU P630, P0690, P720 and P780 as Windows Internet shortcuts (64 to 162 bytes) on 2026-12-15. Do not import a shortcut as a map archive. The P600 archive is labelled VW. [Audi USA](https://www.audiusa.com/en/about-myaudi/vehicle-functions/) describes over-the-air updates for eligible vehicles in that market. This does not establish Audi Europe compatibility. [Audi MH2p EU firmware](https://mibvault.com/files/MH2P%20-%20ALPINE/AUDI/EU) is listed separately for AU, AUG33 and AUG35.

### Latest releases seen

| Family | Data | Latest release | Size | Ukraine |
|---|---|---|---|---|
| MIB2 Standard (Discover Media 2, Amundsen, Navi System) | TomTom | 2710 / V24 ("2027"), June 2026 | EU-AS about 16 GB; ECE 2 and ECE 7 about 7 GB each | In EU-AS, ECE 2 and ECE 7 |
| MIB2 High / MIB2.5 (Discover Pro, Columbus, Navi System Plus, Audi MHI2) | HERE | P470 ("2027"), August 2026 (`P470_N60S5MIBH3_EU.7z`); RoW 453 in September 2026 | about 15 GB | Navigable in HERE routing; depth on the head unit unverified |
| MIB3 (MOI3) | HERE | `OI_P177_EU_202630_Offline_Update.zip` ("ECE 2026.06"), August 2026 | 31,362,367,193 bytes; 32,670,401,824 bytes unpacked | Included in EU |
| Audi MIB2+ (MH2p) | HERE | P810, June 2026 (`P810_MIB2P_EU.7z`, data from November 2025) | see the catalog entry | Included in EU |
| MIB3 High and Premium (MHI3, MPR3) | HERE | P1420, May 2025. The newest file found, not in the catalog: the family is not supported | 28,662,623,347 bytes | Unverified |
| Audi MMI 3G+ | - | Europe 6.36.0 (part 8R0051884KL, seen on a reseller page 2023-03-17) | - | Dealer SD card only: Audi TSB 2037809/4 says MMI 3G+ has no myAudi map download. Link only. |

Checked again on 2026-12-26: 2710, P470, P177 and P810 are still the newest releases listed. The trackers had posts up to 2026-12-19 and none named a newer one. Release months for older versions, used to say how old the maps in a car are, live in `catalog/data/map_releases.yaml` with a source each.

Map releases come out twice a year. In 2026 they appeared in February and between June and August, so the next ones are expected around February 2027. The best release tracker is the [seatcupra.net MIB2 maps resource](https://www.seatcupra.net/forums/resources/updating-the-inbuilt-mib2-satnav-mib2-tricks-and-mib1.60/) and its [MIB3 counterpart](https://www.seatcupra.net/forums/threads/updating-the-inbuilt-mib3-mib-4-satnav-offline.472408/).

### Where maps come from

| Source | Covers | Access |
|---|---|---|
| [myVolkswagen map update (Ukrainian page)](https://myvolkswagen.net/ua/uk/myvolkswagen/navigation-map-update.html) | VW | Volkswagen ID + VIN |
| [Škoda Update Portal](https://updateportal.skoda-auto.com/) | Amundsen, Columbus, MIB3 | VIN only |
| `navigation-maps.volkswagen.com/vw-maps/`, `vw-maps-cdn.lighthouselabs.eu` | VW MIB2 STD and High | Direct public files |
| `updateportalmaps.blob.core.windows.net/maps/`, `infotainment-cdn.skoda-auto.com/base/maps/` | Škoda | Direct public files |
| [SEAT](https://www.seat.co.uk/owners/about-my-car/map-updates/how-to-update-navi-system) / [CUPRA](https://www.cupra.com/en/owners/navigation-map-updates/how-to-update) owner pages | Navi System, Navi System Plus | Free |
| myAudi | Audi | Login + VIN |

On 2026-12-18 a full download of P470 from navigation-maps.volkswagen.com matched the catalog length. The SHA-256 in the catalog was measured locally. The project extractor read 1,322 files totaling 18,268,468,537 bytes and all four expected paths were present.

Direct hosts as checked on 2026-12-05 (HEAD requests, no listing on any of them, no published checksums): `navigation-maps.volkswagen.com` serves `P470_N60S5MIBH3_EU.7z` (15,343,840,520 bytes) and `DiscoverMedia2_EU-AS_2710_V24.7z` (17,893,328,354 bytes) under `/vw-maps/Update_25_26/`; the Lighthouse Labs CDN returns the same length, date and ETag under the same `/vw-maps/` path. The Škoda Azure container still holds only the previous releases (`STD2_2610_EU_AS_2026.zip`, `HIGH2_P450_EU_202625.zip`). `infotainment-cdn.skoda-auto.com` did not answer. The catalog map entries use these two VW files.

Checked on 2026-12-11: `OI_P177_EU_202630_Offline_Update.zip` sits in the same Škoda Azure container and behind `download.updateportal.skoda-auto.com/maps/` (31,362,367,193 bytes, Last-Modified 2026-08-19, same ETag on both); the VW host returns 404 for it. Neither host has a `robots.txt`. One range request for the last 4 MiB read the zip's central directory: 6,959 entries, `PACKAGE.SLIST` and the `MIB31_EU.ROOT` and `MIB31_EU*.UR*` folders at the root, largest file 1,077,792,768 bytes, so the archive root is the stick root. MHI3 and MPR3 units use `P1420_MIB3_EU.7z` on the VW host (28,662,623,347 bytes, 2025-05-27), which is not in the catalog yet.

On 2026-12-26 the Škoda Azure container answered 403 to direct requests; `download.updateportal.skoda-auto.com` still served the MIB3 archive. SEAT has a separate official host, `navigationmaps.seat.com`.

Official install guides that VAG Flash instructions are based on:

- [Discover Pro, January 2023](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Pro_Januar_2023.pdf) (German): card of at least 64 GB, exFAT or NTFS, no other files on it, up to 4 hours with the ignition on, resumes after interruption, warns about hidden macOS files.
- [Discover Pro, November 2020](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Pro_November_2020.pdf) (English, checked 2026-12-05): card of at least 32 GB, exFAT or NTFS, MENU > Setup > Version information > Update software, up to 4 hours, resumes after interruption.
- [Discover Media Gen.2, November 2020](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Media_Gen.2_November_2020.pdf) (checked 2026-12-05): approved SD-CDA card in slot 2, delete all files or reformat as FAT32 with 4096-byte clusters, macOS hidden files break recognition.
- [Discover Pro Gen.3](https://www.myvolkswagen.net/weatweb/feature-apps/nmu/assets/installationGuides/en/discoverProGen3-en-202045.pdf) (read 2026-12-11): USB-C stick of at least 32 GB, exFAT or NTFS, no other files, starts by itself in the background with the ignition on, resumes after interruption, check under MENU > Setup > Version information > Navigation database, warns about hidden macOS files.
- [Škoda Map updates, Infotainment 10" and 13" MIB3](https://updateportal.skoda-auto.com/Download/Map-updates-mib3.pdf) (02.2026, read 2026-12-11): stick of at least 64 GB, exFAT, empty, contents of the zip at the root, front USB port only, the car updates map regions while driving, leave the stick plugged in, do not change the folders.

No Ukrainian or OpenStreetMap-based map product exists for MIB units. MIB3 map data is signed. Phone projection is the practical alternative.

## POI and speed cameras

| Source | Covers | License | Notes |
|---|---|---|---|
| [t.me/poi_ua](https://t.me/poi_ua) ("MIB: POI та Камери швидкості") | Ukrainian POI and speed cameras for MIB1, MIB2, RNS510 | none stated | Active (last post 2026-10-27). Recommended by the driver.top community. Link only until the maintainer agrees to anything more. |
| [OpenStreetMap](https://www.openstreetmap.org/copyright) | `highway=speed_camera`, fuel stations (WOG, Ukrnafta and others), EV chargers | ODbL | Ukrainian mappers cross-check cameras against the police registry. Ukrnafta imported its own station list with permission. |
| [MapAtlas European Camera Index](https://mapatlas.eu/camera-index) | Speed cameras, 348 in Ukraine | CC BY 4.0 | Snapshot from 2024-05-21, so stale. |
| [Open Charge Map](https://openchargemap.org/site/about/terms) | EV chargers | CC BY 4.0 for user data | Imported third-party data keeps its own terms. |
| [SCDB.info](https://www.scdb.info/en/plugin-vw/) | Speed cameras, monthly | Paid, private use only | Cannot be bundled. Users can buy it and let VAG Flash write the file they downloaded. |
| [POIbase](https://www.poibase.com/en/compatible-systems/vw/) | POI and cameras | Account | Notes which units support personal POI. |
| mibspeedcam | Cameras including Ukraine | unclear | Closed in July 2026. |
| [chefranov.name/poi](https://chefranov.name/poi/) | Ukrainian POI and speed cameras, about 49,000 points in 35 categories, zips for Audi, MIB2 High, MIB2 Standard (Technisat and Delphi), RNS 510 and Garmin | The page says "use as you like, free"; no formal license. The author allows VAG Flash to download and install the packages (confirmed to the repository owner on 2026-12-06) | Up, 29.10.2026 build seen on 2026-12-06. `robots.txt` allows everything. In the catalog as `chefranov_poi_high` (VW, SEAT, Skoda MHI2 trains), `chefranov_poi_audi` (Audi and Porsche MHI2 trains, not tried on a unit) and `chefranov_poi_tsd`, downloaded automatically, with no size or checksum because the files change at the same address. Direct links: `/poi/audi.zip`, `/poi/mib-high.zip`, `/poi/mib-tsd.zip`, `/poi/rns-510.zip`, `/poi/garmin.zip`. The package formats below were checked against its HIGH and TSD files. |

The official Ukrainian camera list (426 cameras from 2026-08-20) is published as addresses and road kilometres, not coordinates.

### Monthly build

`cargo xtask poi build` (workflow `poi.yml`, monthly) builds Ukrainian POI from open data and publishes `poi-high.zip`, `poi-tsd.zip`, `ATTRIBUTION.txt` and `SHA256SUMS` under the tag `poi-YYYY-MM`.

- **OpenStreetMap through Overpass**, three queries per run (`highway=speed_camera`, `amenity=fuel`, `amenity=charging_station`, all inside the area `ISO3166-1=UA`), 10 s apart, with a retry loop on 429 and 5xx that honours `Retry-After`. The main instance (`overpass-api.de`) says on the OSM wiki (checked 2026-12-06) that it is for OSM community use only and discourages apps that merely consume the data, so the endpoint comes from `OVERPASS_URL`. The default is `overpass.private.coffee`, whose wiki entry allows any project and asks for notice before large-scale use. It returned a database error on 2026-12-06, so the dry run used the main instance once, by hand.
- **MapAtlas Camera Index**, `https://mapatlas.eu/data/camera-index/UA.geojson`, CC BY 4.0 (checked 2026-12-06; `robots.txt` disallows only `/api/` and `/admin/`). Properties: `ref`, `class` (`spot`, `signal`, `corridor`, `adaptive`), `limitKph`, `facingDeg`, `approach`, `reportedInactive`. Cameras within 30 m of an OSM camera are dropped.
- **Open Charge Map**, `https://api.openchargemap.io/v3/poi?output=json&countrycode=UA&maxresults=20000&key=...`, only when the repository secret `OCM_API_KEY` is set. The endpoint and the `key` parameter come from third-party API catalogues; the official developer page needs a browser, so the answer fields (`AddressInfo.Title`, `AddressLine1`, `Town`, `Postcode`, `Latitude`, `Longitude`, `ContactTelephone1`) are from memory and not yet tried against the live API.
- OSM data is ODbL, so the database files are a Derivative Database and `ATTRIBUTION.txt` says so.

### Package formats

Written from the chefranov.name HIGH and TSD packages (build of 29.10.2026), by reading the files, not from published specifications. The schemas the builder writes match the reference exactly.

- **MIB2 High** (`FM?-H-*-*-*`): `PersonalPOI/Package/0/default/` with `poidata.db` (SQLite, 1 KiB pages, rollback journal; `poicoord` R-tree of poiid and lat/lon min/max, `poiname` FTS3 with docid = poiid, `poidata` with type = category index), `categories.pc`, `bitmaps.xml`, `strings_<lang>.xml`, `lang_map.xml`, `versions.xml`, `bitmaps/<key>.png` (39 px), `_s2` (41 px), `_s3` (43 px), `hashes.txt`; `PersonalPOI/InfoFile/0/default/Update.txt`; `metainfo2.txt` in the root.
- **MIB2 Standard Technisat** (MST2 T): `personalpoi/ppoidb/1/default/` with `poidata.db3` (SQLite, 4 KiB pages; tables `infoDB`, `pPoiCategoryTable` with one name and a warning flag per category, `pPoiAddressTable`, `pPoiIconTable`, `pPoiSystemTable`, `pPoiFtsTable` FTS4), `icon/<key>.png` (39 px), `hashes.txt`; `personalpoi/InfoFile/1/default/Update.txt`; `metainfo2.txt` in the root. Coordinates are one 64-bit Morton code per point: longitude in the even bits, latitude in the odd bits, both as angles in units of 360/2^32 degrees. Checked against the same 49,253 points stored as plain coordinates in the HIGH database: the largest difference is 24 units, the float32 rounding of the latter.
- **Checksums** (both): `hashes.txt` lists every other file in the package folder with `FileSize`, `CheckSumSize = 524288` and one SHA-1 per 512 KiB block (`CheckSum`, `CheckSum1`, ...); the `Dir` section of `metainfo2.txt` has `FileSize` = sum of those files and the SHA-1 blocks of `hashes.txt`; `Update.txt` has its own SHA-1; `MetafileChecksum` is the SHA-1 of `metainfo2.txt` with that one line removed. Line endings are CRLF.
- The TSD file lists 25 numeric hardware variants (`17206` to `47216`) copied as they are from the reference; the High file uses `FM?-H-*-*-*`. The Audi file differs in `metainfo2.txt` (`vendor = "AUDI"`, several `FMU`/`FM2` variants, `CheckType = "skip"`) and has `PPOIversion.txt`; it is not built yet. The reference TSD zip also holds a MIB2 Standard Delphi release in another layout, which is not built either.

Personal POI format reference: [jimmyH/mypois](https://github.com/jimmyH/mypois) (GPL-2.0, last push 2019). GPL-2.0-only code cannot be combined with this GPL-3.0 project, so VAG Flash implements the format from its documentation, not from that code.

Personal POI is supported on MIB2 Standard and MIB2 High (VW, Škoda, SEAT, Audi MHI2). It is not supported on MIB2.5, MIB3, or Audi C8/D5-generation cars. A map update removes personal POI, so they must be reinstalled afterwards.

## Skins

Checked on 2026-12-26. The catalog (`catalog/data/skins.yaml`) keeps names, sizes, checksums and page links. VAG Flash neither downloads nor installs skins.

| Source | What it has | Notes |
|---|---|---|
| [MIB Vault gallery](https://mibvault.com/gallery) and its Skins folders | Skins for MIB2 Standard TechniSat and one archive for Delphi | Downloads go through the browser. The Delphi archive has no description, firmware release or install method. |
| [mrfixpl/mib-std2-skins-customization](https://github.com/mrfixpl/mib-std2-skins-customization) | Parts for repainting TechniSat skins | Includes white menu tiles. |
| [jilleb/mib2-toolbox wiki](https://github.com/jilleb/mib2-toolbox/wiki) | Skins for MIB2 High | |
| [olli991 toolbox](https://github.com/olli991/mib-std2-pq-zr-toolbox) | Tools to unpack and pack `images.mcf`, scripts to dump and copy skins | [Issue 137](https://github.com/olli991/mib-std2-pq-zr-toolbox/issues/137): pictures can be repainted, their positions cannot be changed. |

A skin is `images.mcf` plus `ambienceColorMap.res`. Button positions and screens belong to the firmware, so the tile menu of a newer release cannot be moved to an older one with a skin. No tested way to load a skin on a Delphi unit was found.

## Radio station logos

| Source | Type | License | Ukraine | Notes |
|---|---|---|---|---|
| [phonostar VW logo database](https://www.phonostar.de/vw) | Official logo database for MIB2 (MQB2) and MIB3 (MQB3) | VW radio systems only | unverified | `MQB2_Europe_v1.10.70.zip`, 103 MB, 2026-10-15. MIB3: `MQB3_LGe_Europe_v1.31.70.zip` (194,669,416 bytes, 2026-10-15, LG units) and `MQB3_JND_Europe_v1.31.70.zip` (194,695,738 bytes, 2026-11-26, Preh/Joynext units) under `/download/vw/` (HEAD, 2026-12-11). The [guide](https://www.phonostar.de/download/vw/MQB3_Stationlogos_CustomerUpdate.pdf): FAT32 stick of at least 512 MB with `Data` and `Meta` at the root, unit started, insert, touch "Start". `robots.txt` only disallows a podcast path. |
| [Škoda radio logo pack UKR](https://updateportal.skoda-auto.com/Download/RadioLogos/UKR_20200331.zip) | Image pack for manual import | Škoda terms | yes, 2020 data | Predates 2022 rebrands. Contents not checked. |
| [FM-DX maps API](https://maps.fmdx.org/api/?qth=50.45,30.52) | Transmitters with PI, frequency and PS name | Project use permitted per owner, 2026-12-15 | 1,937 active entries, 1,015 with a real PI | Only 226 distinct PI values, many reused. Includes Russian 7xxx PI codes in occupied territories, which must be filtered out. |
| [tef.noobish.eu/logos/UKR](https://tef.noobish.eu/logos/UKR/) | About 280 logos keyed by PI | unlicensed | yes | Includes occupation stations. Reference only. |
| [radio-browser](https://api.radio-browser.info/) | Station names and logo URLs | data license unstated | 292 stations, 168 with logos | No PI or frequency, name matching only. |
| [WorldDAB Ukraine](https://www.worlddab.org/countries/ukraine/multiplexes) | DAB+ multiplexes | - | Kyiv 11D, 14 services | DAB SId country nibble 6, ECC E4. |
| [radio-logos-belarus](https://github.com/dzmitry-rudnouski/radio-logos-belarus) | Example logo pack | none | no | Good template: 160×120, 8-bit RGBA. |
| [MIB wiki RSDB pages (mirror)](https://github.com/LateAlways/mibwiki-mirror) | Database versions, schema notes, modding guide | none | - | - |

### Ukrainian station data and logo sources (checked 2026-12-07)

| Source | Content | License / terms | Status |
|---|---|---|---|
| [NRADA register of media subjects](https://webportal.nrada.gov.ua/derzhavnyj-reyestr-sub-yektiv-informatsijnoyi-diyalnosti-u-sferi-telebachennya-i-radiomovlennya/) (XLSX "as of 01.11.2026", `.../wp-content/uploads/2026/11/dodatok_perelik-subyektiv-u-sferi-media-stanom-na-01.11.2026.xlsx`) | Licensee, licence id, programme name, settlement, oblast, technology (`МГц` or `T-DAB`), frequency. 1481 FM rows over 527 licences, 5 T-DAB rows (all Kyiv, 11D, 222.064 MHz). No PI, PS or DAB service id. By oblast: Lviv 99, Dnipropetrovsk 80, Poltava 80, Odesa 73, Vinnytsia 71, Kyiv oblast 62, Kharkiv 61; by city: Kyiv 35, Vinnytsia 22, Lviv 25, Odesa 29, Kharkiv 25, Dnipro 30. | The page states Creative Commons Attribution 4.0 for its content; the file itself carries no separate notice. `robots.txt` disallows only `/wp-admin/`. Attribute the regulator. | Downloaded and parsed (1.2 MB). Needs deduplication (Radio Roks 100.8 twice in Zaporizhzhia), a frequency check (one Chernivtsi row is an AM value tagged MHz), cleaning of programme names, and dropping Crimea, Donetsk, Luhansk and Kherson. Programme names are licence call signs and often differ from the transmitted PS. |
| [FMLIST](https://www.fmlist.org/) and FMSCAN | Transmitter database with PI | Free use only for private, personal and non-commercial purposes; derivative works and software need written authorisation; scraping is forbidden ([notice](https://www.fmlist.org/fmlist_copyright_disclaimer_legal_notice.php)) | Not used. Bulk data is offered on request. |
| [Wikimedia Commons: Radio station logos of Ukraine](https://commons.wikimedia.org/wiki/Category:Radio_station_logos_of_Ukraine) | 94 files, mostly national and Kyiv stations; few regional ones | Per file: 43 CC BY-SA 4.0, 23 public domain, 13 CC BY 4.0, 11 CC0, 3 CC BY-SA 3.0, 1 Free Art Licence; 11 carry the trademark tag | Licence tags read through the API. Uploader provenance not checked: some free tags are set by someone who is not the rights holder. A free image licence does not cover the trademark. |
| [WorldDAB Ukraine](https://worlddab.org/countries/ukraine) and the [NRADA digital radio page](https://webportal.nrada.gov.ua/tsyfrove-radiomovlennya-v-ukrayini/) | Kyiv multiplex 11D; six stations on air (Ukrainske Radio, Promin, Kultura, Radio Maria, Armiya FM, TEREN) | WorldDAB: own site; NRADA: CC BY 4.0 | No service ids on either page; the WorldDAB status text is from 2021. |
| RadioDNS UK logo pack, seatcupra.net "Radio logos" | UK stations | Non-commercial personal use | Not relevant to Ukraine. |

No Ukraine-specific logo database for car units was found beyond the ones listed above (search result only, not proof). Station logos stay out of the repository until each image has a documented licence or permission (M5.5).

Toolbox scripts that install the database (read 2026-12-07, MIT): [olli991 `copy_stationdb.sh`](https://github.com/olli991/mib-std2-pq-zr-toolbox/blob/master/cpu/onlineservices/1/default/tsd/etc/persistence/esd/scripts/copy_stationdb.sh) (MST2: `custom/stationdb/VW_STL_DB.sqlite` or `stl.1vw` to `/tsd/etc/stationdb/`, then deletes `slPresets_1.slp`), [jilleb `install_rsdb.sh`](https://github.com/jilleb/mib2-toolbox/blob/master/Toolbox/scripts/install_rsdb.sh) (MHI2: `Radiostations/VW_STL_DB.sqlite` to `/net/mmx/mnt/boardbook/RSDB/`). The M.I.B. script (GPL-2.0, `mod/rsdb/`) was only read. Neither toolbox sets a region. See `catalog/data/procedures/logos/`.

How logos work per family is summarised in [PLAN.md](PLAN.md#radio-station-logos).

### Station logo database format

Read from the guide "Mod Database SQLite radio logos stations" (Mich795, v1.01, 2022-04-02, tested on MHI2), the PDF attached to the MIB wiki page [How to mod Radio station logo database](https://github.com/LateAlways/mibwiki-mirror/tree/main/docs/General%20information/RadioStationLogo%20%20RSDB/How%20to%20mod%20Radio%20station%20logo%20database); checked 2026-12-07. The file is `VW_STL_DB.sqlite` (`STL_DB.sqlite` on MH2p and MS2p according to the wiki; the Q3Team MH2p script expects `VW_STL_DB.sqlite` at the card root, so the name on MH2p is unsettled). The wiki gives 320x240 logos for MH2p, MS2p and MOI3. VAG Flash never ships or downloads it; the user supplies their own copy.

- `Stations`: `stationId`, `country`, `ecc`, `piSid`, `linkedPi`, `ensembleId`, `scidi`, `subChannelId`, `frequency`, `longName`, `shortName`, `type` (`FM` or `DAB`), `logoId`, `regionalScope`, `networkStatus`, `gpsPosition`, `power`, `height`. FM rows hold the PI in `piSid` as a decimal number and the frequency in kHz (99.8 MHz is `99800`); `linkedPi`, `ensembleId`, `scidi` and `subChannelId` are -1. DAB rows hold the service id in `piSid`, the ensemble id in `ensembleId` and -1 in `frequency`. Several rows of one station share a `logoId`. The guide's screenshots show `longName` empty and the station name in `shortName`.
- `StationLogos`: `logoId`, `country`, `isOnPreset`, `fileName`, `stationLogo` (PNG blob). New logos use -1 in `country` and `fileName`. The guide imports 320x240 PNGs and says the unit reduces them to 160x120; the screenshots of existing rows show 320x240 as well.
- `CountryRegionData.countryId` numbers the countries (Italy is 14 in the guide's database); `logoId` values of a country run in a range (21xxx and 22xxx for Italy) and a new one is the last plus one.
- `DatabaseVersion`: `versionRevision` (raised by one after a change) and `creationDate`. The date format is not stated.
- Not in the guide: the full column list with types and constraints, the `type` values other than `FM` and `DAB`, the country id of Ukraine, and what the unit does with a logo of another size. The builder checks the columns it writes and refuses a database that lacks them.


## Gracenote databases

On 2026-12-18 the v24 and v25 archives were downloaded from the MEGA links on the [MIB wiki page](https://github.com/LateAlways/mibwiki-mirror/blob/main/docs/General%20information/Parameterization%20Study/Gracenote%20DB/index.md). Both match the catalog's SHA-256. Neither file was committed.

- Layout: `metainfo2.txt` plus `Gracenote2/Database/0/default/` (five `.gdb` files, `hashes.txt`, `rev.txt`), `Gracenote2/InfoFile/0/default/Update.txt` and `Gracenote2/Version/0/default/gracenote.json`. Unpacked size: about 1.3 GB.
- `rev.txt` reads `Revision gdb-EU-0010-<build>-<date> GNSDK4Auto.`. `gracenote.json` holds `"version"` and `"sparePartNumber"`: `V03959800GK` for v24, `V03959800GL` for v25, and `V03959800GM` for v26 (read from the archive on 2026-12-19). The catalog uses both strings as identity marks.
- `metainfo2.txt` starts with a signed Audi navigation header (`MIB1/MIB2 navigation database`). A second `[common]` follows with `release = "Gracenote2"`, `skipCheckSignatureAndVariant`, `UserSWDL = "true"`, `skipFileCopyCrc` and `skipMetaCRC`, for the variants `FM2-H/P`, `FMQ-H/P` and `QC2-H/P` in Europe. There is no brand field. `UserSWDL` is why the normal settings update menu can offer it.
- Menu paths, each checked against the document's own text on 2026-12-18:
  - Audi: [TSB 2037809/4](https://static.nhtsa.gov/odi/tsbs/2019/MC-10163842-0001.pdf) gives MENU > Setup MMI > System Update for A3/A6/A7, and MENU > Settings > left option > System maintenance > System update for TT/R8/Q7/B9 A4. The update does not start by itself, and the files must be in the card root.
  - Skoda: the [Columbus MIB2 guide](https://updateportal.skoda-auto.com/Download/columbus_MIB_2.pdf) gives Settings > information about the system > actualization of SW, or NAV settings > Information about version > actualization (SD/USB). It asks for FAT32, or exFAT above 32 GB, with files in the root.
  - SEAT: the [Ateca MY20 manual](https://www.seat.com/datamanual-manual/ateca/my20_w48/en-uk/ATECA_11_19_EN.pdf) gives Settings > System information > Update.
  - VW: the Discover Pro guide already in the catalog.
  - All four are documented for maps only. Only Audi owners report Gracenote from the settings menu (M.I.B. issue 357, discussion 211).
  - The [MIB wiki SWDL page](https://github.com/LateAlways/mibwiki-mirror/blob/main/docs/MHI2%20MHI2Q%20Harman%20Aisin/Recovery/Conversion%20&%20Cross-flashing/FW%20Update%20-%20SWDL/MHI2%20Q%20%20screens/index.md) lists Gracenote among the packages installed through the service mode.
- MIB Vault allows a few downloads a day without an account; after that it asks for one and gives a time for the next free slot.
- On 2026-12-19 v26 was downloaded from the [MIB Vault Harman directory](https://mibvault.com/files/MHI2%20-%20HARMAN/Gracenote) and matches the catalog's SHA-256. Its `rev.txt` reads `gdb-EU-0010-1.1.1.3664-20251025` and `gracenote.json` holds version 26 and `V03959800GM`. Unlike v24 and v25, everything sits in one folder named after the archive (`GN2_gdb-EU-v26-EU-0010-1.1.1.3664-20251025_V03959800GM/`); VAG Flash takes that folder as the card root, because the unit reads `metainfo2.txt` only from the root. Its `metainfo2.txt` has the same sections and variants as v25.

On 2026-12-18 the “Verify & trust” panel in the [Harman directory](https://mibvault.com/files/MHI2%20-%20HARMAN/Gracenote) supplied the three SHA-256 values recorded in [the catalog](../catalog/data/packages/gracenote/). These identify exact mirror archives. They do not establish publisher authenticity or vehicle compatibility. A repacked ZIP, including one from another mirror, must fail if its bytes differ.

Checked 2026-12-08 and again 2026-12-11, public pages only, nothing downloaded. The single list of package names is the MIB wiki mirror page [Gracenote DB](https://github.com/LateAlways/mibwiki-mirror/blob/main/docs/General%20information/Parameterization%20Study/Gracenote%20DB/index.md) (mirror page last changed 2026-07-31). No source gives a size, a checksum, a direct URL or a date; the packages' own `metainfo2.txt` has no file checks (harman-f, [M.I.B. discussion 211](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/discussions/211)). Redistribution terms are not stated anywhere; the catalog holds links only.

| Family | Package (name as written) | Host | Notes |
|---|---|---|---|
| MHI2, MHI2Q (MHS2 needs its own toolbox) | `GN2_gdb-EU-v24-0010-1.1.1.3119-20231019.zip` ("2023 database", EU only) | MEGA link on the wiki page, repeated in [M.I.B. issue 357](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/357) | In the catalog as `mhi2_gracenote2_eu_v24`. The wiki says the packages install like regular software updates; one forum user in issue 357 says through the unit's own software update function, not the red menu. Users there also report that an older version than the installed one is greyed out. |
| same | `GN2_gdb-EU-v25-EU-0010-1.1.1.3392-20241019_V03959800GL.zip`, `GN2_gdb-EU-v26-EU-0010-1.1.1.3664-20251025_V03959800GM.zip` (names as in the [raw page](https://raw.githubusercontent.com/LateAlways/mibwiki-mirror/main/docs/General%20information/Parameterization%20Study/Gracenote%20DB/index.md), with `-EU-` repeated) | the wiki gives both the same MEGA link | Both names appear separately on MIB Vault. The duplicated MEGA link cannot identify both builds. Older wiki snapshots ([DrDray12/mibwiki-snapshot](https://github.com/DrDray12/mibwiki-snapshot), folder `31-12-2025`) list only V23, v24 and the AIO payload, so both entries were added later. |
| same | `Gracenote2 EU V23-...-20230223.7z`, V22 (20220316), `Gracenote2_AIO_payload.7z` ("older version but for both EU & RW region") | MIB Solution (down); a V22 MEGA link was posted in [M.I.B. issue 357](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/357) on 2024-01-13 | Not in the catalog. The AIO firmware template says the payload is extracted to `/Gracenote2/` on the firmware card ([harman-f AIO installation](https://github.com/harman-f/MHI2_MIB2_AIO_FW_Update_Template/wiki/AIO-installation)). |
| MH2p, MHI3, MPR3 | `mh2p_mhi3_mpr3_gdb-EU-0010-1.1.1.2679-20220316.7z` | [Vault MH2P Gracenote](https://mibvault.com/files/MH2P%20-%20ALPINE/Gracenote), listing verified 2026-12-15 | Installed by a toolbox; the Q3Team MH2p GEM script `q3t_update_gracenotedb.sh` copies `gracenotedb/*` from the card (CC BY-NC-SA 4.0, only read). Not in the catalog. |
| MIB2 Standard (MST2) | none found | n/a | One forum moderator says MIB2 Standard has no Gracenote; no package or page found. Nothing is offered. |

Recheck on 2026-12-11 (mibvault.com answered 429 and briskoda 403; neither was retried):

- v24 is reported working on `MHI2_ER_AUG22_K3346_MU1438` (M.I.B. issue 357, 2024-03-27).
- Install route: users in issue 357 and [discussion 211](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/discussions/211) start it from the unit's own software update ("Systempflege", system maintenance, on an Audi), not from the red engineering menu; both ran patched units, and nothing confirms the update starts on a stock unit.
- The official VW map guide for Discover Pro Gen.1 and Gen.2 ([2024 edition](https://www.myvolkswagen.net/weatweb/feature-apps/nmu/assets/installationGuides/en/discoverProGen1Gen2-en-202419.pdf)) starts an update with MENU, Setup, Version information, Update software, and asks for an exFAT or NTFS card. It is about maps, not Gracenote, so neither is used for the Gracenote procedure.
- Size: the only figure is a passing "4gb database" remark ([seatcupra.net, 2022-07-03](https://www.seatcupra.net/forums/threads/mib2-mhi2-harman-high-mhi2_er_seg11_p4709_1_mu1447-aio-fw-update-ifs-root-patch-asi-carplay-android-auto-map-update.469828/)), not tied to a file. No checksum anywhere.
- Regions: no VAG package outside EU was found. The NA, China, Korea and Japan names on the wiki page are BMW MGU builds. European trains use `ER` (for example `MHI2_ER_AUG22_K3346_MU1438`, `MHI2Q_ER_AUG22_P5092_MU1329`, `MHI2_ER_SEG11_P4709_1_MU1447`), North American ones `US` (`MHI2Q_US_AUG22_P4246`, [M.I.B. issue 246](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/246)).
- MIB2 Standard: a forum moderator writes "Mib2 standard didn't have Gracenotes" ([seatcupra.net, 2021-03-22](https://www.seatcupra.net/forums/threads/media-issues-or-user-error.464539/page-2)); nothing official.

The [MIB Vault Gracenote listing](https://mibvault.com/files/MHI2%20-%20HARMAN/Gracenote) checked on 2026-12-15 shows separate EU v24 (906 MB), v25 (892 MB) and v26 (905 MB) archives. These rounded sizes are unsuitable for exact byte verification. MEGA's `robots.txt` disallows generic agents, so the app never fetches a MEGA link itself: the user opens it in the browser and the app picks the file up from Downloads (source `mega`, `access: browser`). jilleb's `import_gracenote.sh` copies a `Gracenote` folder from the card to `/net/mmx/mnt/gracenotedb` (toolbox route, not used).

## Knowledge sources for instructions

| Source | Language | Automated access | Reuse | Use in VAG Flash |
|---|---|---|---|---|
| [driver.top](https://driver.top/exp/470587/) and related posts ([702844](https://driver.top/blog/702844/), [564904](https://driver.top/exp/564904/), [629003](https://driver.top/exp/629003/), [517032](https://driver.top/blog/517032/), [591074](https://driver.top/blog/591074/)) | Ukrainian | Allowed by `robots.txt`; server-rendered, all comments in the first page load | All rights reserved, no reuse license | Summarise and link. Ask for permission before embedding photos (contact: t.me/Drivertop). Do not store commenter names. |
| [M.I.B. wiki](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/wiki) | English | GitHub | Code GPL-2.0; wiki license unverified | Install steps, key combinations, SWDL error tables, recovery. |
| [jilleb/mib2-toolbox](https://github.com/jilleb/mib2-toolbox) wiki and FAQ | English | GitHub | MIT (code) | MIB2 High procedures. |
| [olli991/mib-std2-pq-zr-toolbox](https://github.com/olli991/mib-std2-pq-zr-toolbox) wiki | English | GitHub | MIT (code) | MST2 procedures, troubleshooting. |
| [harman-f/MHI2_MIB2_AIO_FW_Update_Template](https://github.com/harman-f/MHI2_MIB2_AIO_FW_Update_Template), [harman-f/MHI2-MHI2Q-MH2P-Firmware-Toolkit](https://github.com/harman-f/MHI2-MHI2Q-MH2P-Firmware-Toolkit) | English | GitHub | Template GPL-2.0, Toolkit GPL-3.0 (checked 2026-12-05) | Package structure and `metainfo2.txt` checksum model, used for verification. The `vagflash-verify` reader follows the Toolkit's [REPACK_AND_METAINFO.md](https://github.com/harman-f/MHI2-MHI2Q-MH2P-Firmware-Toolkit/blob/main/docs/REPACK_AND_METAINFO.md) (role-named sections, SHA-1 per `CheckSumSize` block, `Dir` payloads via `hashes.txt`); no code is taken from either repository. |
| [seatcupra.net](https://www.seatcupra.net/forums/) | English | Allowed | Terms unverified | Map release tracking, MIB2 STD threads. |
| [briskoda.net](https://www.briskoda.net/forums/) | English | Allowed | Terms unverified | Škoda units. |
| [forums.ross-tech.com](https://forums.ross-tech.com/) | English | Allowed except SEO bots | Users keep copyright | Adaptation channels, fault codes. |
| Official VW and Audi guides, NHTSA-published TSBs | English, German | Fetchable | Copyrighted, citable | Authoritative card, map and recovery rules. Read 2026-12-11: VW 91-23-03 (MIB3 System Information and dealer service mode), Audi 2053598 (Menu > Setup MMI > Version Information), 2037809/4 and /10 (MMI 3G+ maps dealer only, no SDXC), 2047812/7 (SD Creator), 2068233/3 (MH2p needs 2711, 2716 or 2718 before the update). |

`cargo xtask notes draft` (checked 2026-12-11) fetches one page only when its site is a source in `catalog/data/sources.yaml` with `robots_allowed: true` and `access: auto`. Before the page it reads the live `robots.txt` (as `VAG-FIX-notes/<version>`, falling back to the `*` group), stops on a disallow or on `Content-Signal: ai-input=no`, and waits a few seconds. Redirects to another host are not followed. For driver.top it sends the post and the comment texts with every commenter name on the page replaced by `[user]`; other sites get the page's readable text. Drafts go to `catalog/data/notes/drafts/`, which the app never loads.

## Excluded sources

| Source | Reason |
|---|---|
| mibwiki.one | `robots.txt` disallows all agents. Use the MIB Vault mirror or GitHub mirror instead. |
| vwvortex.com, vwforum.com | Block AI crawlers; requests are redirected to a paid gateway (HTTP 402). |
| audizine.com, audiworld.com | Block AI crawlers (HTTP 403). |
| digital-eliteboard.com | `Content-Signal: ai-train=no`, crawler disallowed, registration required. |
| drive2.ru, 4pda.to | Crawling disallowed or `ai-train=no`. Russian platforms are also unwelcome to many Ukrainian users. |
| forum.autoua.net | `ai-train=no`, AI crawlers disallowed; no MIB threads found anyway. |

## Community channels

Linked for user support, never crawled:

- M.I.B. Telegram group (invite link in the [M.I.B. README](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash))
- "VAG MIB2" Telegram group (about 7,800 members) and Discord server (about 5,500 members), linked from the MIB Solution login page
- [t.me/poi_ua](https://t.me/poi_ua) for Ukrainian POI
