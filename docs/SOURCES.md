# Sources

Everything VAG Flash downloads, links to or learns from, with its status on the date it was last checked. This file is the human-readable side of `catalog/sources`; keep the two in sync.

Last full review: **2026-11-30**.

Status values: **up** (reachable and working), **limited** (works with login, rate limits or a bot checkpoint), **down** (unreachable), **stale** (reachable but no longer updated), **link only** (we point users there and never fetch automatically).

## How sources are used

- VAG Flash never hosts, mirrors or seeds firmware, map data, toolboxes or logo packs. The catalog stores names, sizes, checksums and links only.
- Every downloaded file is checked against a checksum before it reaches a drive. Files with no known checksum are verified against the hashes inside their own `metainfo2.txt` and flagged as "unverified source" in the UI.
- Automated access (health checks, the knowledge pipeline) respects `robots.txt`, `Content-Signal` headers and published terms. Sites that disallow automated or AI access are link-only.
- Text from forums is summarised and linked, never copied. Photos are linked, not embedded, unless the site owner gives permission.

## Firmware archives

| Source | Covers | Status | Notes |
|---|---|---|---|
| [mibsolution.one](https://mibsolution.one) | All families (FileRun archive, root `MQB_Solution/`) | down | Cloudflare error 1033 since 2026-10-22. Earlier outages in April and October 2025 ([M.I.B. #681](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/681), [#804](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/804), [#1027](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/1027)). Public guest login, no checksums, no API. Last good archive.org capture: 2026-09-20. |
| [mibvault.com](https://mibvault.com) | MIB1 to MIB3, all suppliers, about 1.8 TB | limited | Positions itself as the MIB Solution replacement with the same folder layout. Unknown operator. 3 downloads a day anonymous, 25 with a free account. Vercel bot checkpoint. Per-train pages (`/firmware/<TRAIN>`), part-number pages (`/part/<PN>`), wiki mirror and an in-browser SD checker. `robots.txt` disallows `/api/` and `/search`. |
| [web.archive.org](https://web.archive.org/cdx/search/cdx?url=mibsolution.one*) | Fragments of the MIB Solution listings | up | Useful for reconstructing folder structure. Not a usable mirror. |
| Ad-hoc MEGA / Google Drive links | Varies | link only | Posted in GitHub issues and Telegram. Unknown provenance; never used without a catalog checksum. |
| Audi SD Creator / Mirror Server | Official Audi updates | link only | Dealer-only ([TSB MC-10254057](https://static.nhtsa.gov/odi/tsbs/2024/MC-10254057-0001.pdf)). |

Known pitfall: at least one archive file was labelled with a different build than the `release` field inside its `metainfo2.txt` ([#1027](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash/issues/1027)). VAG Flash always trusts `metainfo2.txt` over the file name.

## Unit and train lookup

| Source | What it gives | Status | Notes |
|---|---|---|---|
| [mib-helper.com](https://mib-helper.com) | Decodes a software train, shows latest official and latest possible firmware, map packages, station logo database and POI links | up | This is the "MIB Helper" from the original brief. Public beta v0.12.2, run by the forum user "mr-fix" ([OBDeleven thread](https://forum.obdeleven.com/thread/17413/helper-lookup-tool-main-units)). No API, no export, "All Rights Reserved", `robots.txt` returns 403. Per-train URL: `https://mib-helper.com/index.php?train=<TRAIN>`. A seatcupra.net moderator calls parts of it out of date. |
| [MIB Vault firmware pages](https://mibvault.com) | Every known build per train, part-number pages | limited | See above. |
| [MIB wiki mirror on MIB Vault](https://mibvault.com/wiki) | Train prefixes, supplier mapping, conversion notes | limited | Original at mibwiki.one sits behind a JavaScript challenge and disallows all crawlers. |

## Toolboxes

| Project | Families | License | Latest release (2026-11-30) | Install medium |
|---|---|---|---|---|
| [M.I.B. – More Incredible Bash](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash) | MHIG, MHI2, MHI2Q (Harman) | GPL-2.0 plus "not for commercial use" | V3.6.0 stable (2023-06-08), V3.8.0 pre-release (2026-10-07) | Full-size SD, FAT32, slot SD1 |
| [jilleb/mib2-toolbox](https://github.com/jilleb/mib2-toolbox) | MIB2 High, MIB2.5 High | MIT | v4.1 (2021-02-27); master is V4.11, pushed 2026-08-24 | SD, FAT32, over 1 GB |
| [olli991/mib-std2-pq-zr-toolbox](https://github.com/olli991/mib-std2-pq-zr-toolbox) | MIB2 Standard Technisat/Preh (MST2 PQ/ZR). Not Delphi. | MIT | v1.5.1 (2026-11-03) | SD, FAT32, over 1 GB; USB for some methods |
| [jilleb/mib1-toolbox](https://github.com/jilleb/mib1-toolbox) | MIB1 High | MIT | none (last push 2020-05-27) | SD, FAT32 |
| [jilleb/mib3-toolbox](https://github.com/jilleb/mib3-toolbox) | MIB3 | MIT | none (last push 2026-08-24) | Research scripts, not an installable toolbox |
| [dspl1236/MMI3G-Toolkit](https://github.com/dspl1236/MMI3G-Toolkit) | Audi MMI 3G High, 3G+, VW RNS-850 | MIT | payload pre-releases only (2026-04-25) | SDHC up to 32 GB, FAT32. Has a web card builder. |
| [LawPaul/MH2p_SD_ModKit](https://github.com/LawPaul/MH2p_SD_ModKit) | MH2p (Audi MIB2+ High, Touareg, Porsche PCM5) | CC BY-NC-SA 4.0 | none (last push 2025-03-04) | SD or USB, FAT32, under 32 GB recommended. Web bundle builder. |
| [t0chk/Q3Team-MH2p-GEM](https://github.com/t0chk/Q3Team-MH2p-GEM) | MH2p | CC BY-NC-SA 4.0 | 3.7.0 (2026-02-08) | SD, FAT32 |
| [superkolos/Audi-MIB2-Toolbox](https://github.com/superkolos/Audi-MIB2-Toolbox) | Audi MHI2 | CC0-1.0 | none (last push 2021) | SD, FAT32 |

No project publishes a machine-readable compatibility list. VAG Flash keeps its own table keyed by train prefix and fetches release tags and dates live from the GitHub API, cached to stay under the anonymous rate limit.

Release assets as seen through the GitHub API on 2026-12-05: M.I.B. V3.6.0 has no release assets, so its download is the source archive GitHub builds for the tag; jilleb/mib2-toolbox v4.1 has one zip asset without a `digest`; olli991 v1.5.1 has one zip asset with a `sha256:` `digest`, which VAG Flash uses as the expected hash when the catalog has none.

Because of the non-commercial clauses on M.I.B. and the MH2p kits, VAG Flash downloads these from upstream at the user's request and never bundles them.

## Navigation maps

### Latest releases seen

| Family | Data | Latest release | Size | Ukraine |
|---|---|---|---|---|
| MIB2 Standard (Discover Media 2, Amundsen, Navi System) | TomTom | 2710 / V24 ("2027"), June 2026 | EU-AS about 16 GB; ECE 2 and ECE 7 about 7 GB each | In EU-AS, ECE 2 and ECE 7 |
| MIB2 High / MIB2.5 (Discover Pro, Columbus, Navi System Plus, Audi MHI2) | HERE | P470 ("2027"), August 2026 (`P470_N60S5MIBH3_EU.7z`); RoW 453 in September 2026 | about 15 GB | Navigable in HERE routing; depth on the head unit unverified |
| MIB3 | HERE | `OI_P177_EU_202630_Offline_Update.zip` ("ECE 2026.06"), August 2026 | 29.2 GB | Included in EU |
| Audi MMI 3G+ | — | 2023 Europe (part 8R0060884KL) | — | End of life reported, unverified |

Map releases come out twice a year, around June and November. The best release tracker is the [seatcupra.net MIB2 maps resource](https://www.seatcupra.net/forums/resources/updating-the-inbuilt-mib2-satnav-mib2-tricks-and-mib1.60/) and its [MIB3 counterpart](https://www.seatcupra.net/forums/threads/updating-the-inbuilt-mib3-mib-4-satnav-offline.472408/).

### Where maps come from

| Source | Covers | Access |
|---|---|---|
| [myVolkswagen map update (Ukrainian page)](https://myvolkswagen.net/ua/uk/myvolkswagen/navigation-map-update.html) | VW | Volkswagen ID + VIN |
| [Škoda Update Portal](https://updateportal.skoda-auto.com/) | Amundsen, Columbus, MIB3 | VIN only |
| `navigation-maps.volkswagen.com/vw-maps/`, `vw-maps-cdn.lighthouselabs.eu` | VW MIB2 STD and High | Direct public files |
| `updateportalmaps.blob.core.windows.net/maps/`, `infotainment-cdn.skoda-auto.com/base/maps/` | Škoda | Direct public files |
| [SEAT](https://www.seat.co.uk/owners/about-my-car/map-updates/how-to-update-navi-system) / [CUPRA](https://www.cupra.com/en/owners/navigation-map-updates/how-to-update) owner pages | Navi System, Navi System Plus | Free |
| myAudi | Audi | Login + VIN |

Direct hosts as checked on 2026-12-05 (HEAD requests, no listing on any of them, no published checksums): `navigation-maps.volkswagen.com` serves `P470_N60S5MIBH3_EU.7z` (15,343,840,520 bytes) and `DiscoverMedia2_EU-AS_2710_V24.7z` (17,893,328,354 bytes) under `/vw-maps/Update_25_26/`; the Lighthouse Labs CDN returns the same length, date and ETag under the same `/vw-maps/` path. The Škoda Azure container still holds only the previous releases (`STD2_2610_EU_AS_2026.zip`, `HIGH2_P450_EU_202625.zip`). `infotainment-cdn.skoda-auto.com` did not answer. The catalog map entries use these two VW files.

Official install guides that VAG Flash instructions are based on:

- [Discover Pro, January 2023](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Pro_Januar_2023.pdf) (German): card of at least 64 GB, exFAT or NTFS, no other files on it, up to 4 hours with the ignition on, resumes after interruption, warns about hidden macOS files.
- [Discover Pro, November 2020](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Pro_November_2020.pdf) (English, checked 2026-12-05): card of at least 32 GB, exFAT or NTFS, MENU > Setup > Version information > Update software, up to 4 hours, resumes after interruption.
- [Discover Media Gen.2, November 2020](https://app-connect.volkswagen.com/mapupdates/manuals/Discover_Media_Gen.2_November_2020.pdf) (checked 2026-12-05): approved SD-CDA card in slot 2, delete all files or reformat as FAT32 with 4096-byte clusters, macOS hidden files break recognition.
- [Discover Pro Gen.3](https://www.myvolkswagen.net/weatweb/feature-apps/nmu/assets/installationGuides/en/discoverProGen3-en-202045.pdf): USB-C stick of at least 32 GB, exFAT or NTFS, installs in the background.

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

The official Ukrainian camera list (426 cameras from 2026-08-20) is published as addresses and road kilometres, not coordinates.

Personal POI format reference: [jimmyH/mypois](https://github.com/jimmyH/mypois) (GPL-2.0, last push 2019). GPL-2.0-only code cannot be combined with this GPL-3.0 project, so VAG Flash implements the format from its documentation, not from that code.

Personal POI is supported on MIB2 Standard and MIB2 High (VW, Škoda, SEAT, Audi MHI2). It is not supported on MIB2.5, MIB3, or Audi C8/D5-generation cars. A map update removes personal POI, so they must be reinstalled afterwards.

## Radio station logos

| Source | Type | License | Ukraine | Notes |
|---|---|---|---|---|
| [phonostar VW logo database](https://www.phonostar.de/vw) | Official logo database for MIB2 (MQB2) and MIB3 (MQB3) | VW radio systems only | unverified | `MQB2_Europe_v1.10.70.zip`, 103 MB, 2026-10-15. Installed through the normal software update menu. |
| [Škoda radio logo pack UKR](https://updateportal.skoda-auto.com/Download/RadioLogos/UKR_20200331.zip) | Image pack for manual import | Škoda terms | yes, 2020 data | Predates 2022 rebrands. Contents not checked. |
| [FM-DX maps API](https://maps.fmdx.org/api/?qth=50.45,30.52) | Transmitters with PI, frequency and PS name | unstated | 1,937 active entries, 1,015 with a real PI | Only 226 distinct PI values, many reused. Includes Russian 7xxx PI codes in occupied territories, which must be filtered out. |
| [tef.noobish.eu/logos/UKR](https://tef.noobish.eu/logos/UKR/) | About 280 logos keyed by PI | unlicensed | yes | Includes occupation stations. Reference only. |
| [radio-browser](https://api.radio-browser.info/) | Station names and logo URLs | data license unstated | 292 stations, 168 with logos | No PI or frequency, name matching only. |
| [WorldDAB Ukraine](https://www.worlddab.org/countries/ukraine/multiplexes) | DAB+ multiplexes | — | Kyiv 11D, 14 services | DAB SId country nibble 6, ECC E4. |
| [radio-logos-belarus](https://github.com/dzmitry-rudnouski/radio-logos-belarus) | Example logo pack | none | no | Good template: 160×120, 8-bit RGBA. |
| [MIB wiki RSDB pages (mirror)](https://github.com/LateAlways/mibwiki-mirror) | Database versions, schema notes, modding guide | none | — | — |

How logos work per family is summarised in [PLAN.md](PLAN.md#radio-station-logos).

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
| Official VW and Audi guides, NHTSA-published TSBs | English, German | Fetchable | Copyrighted, citable | Authoritative card, map and recovery rules. |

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
