<div align="center">

<img src="docs/assets/icon.svg" alt="VAG Flash icon" width="128" height="128">

# VAG Flash

**English** · [Українська](README.uk.md)

**Prepare infotainment updates for Volkswagen Group cars in minutes, not evenings.**

Identify the unit, pick what to install, insert the drives. VAG Flash finds the right firmware, toolbox, maps, POI and station logos, verifies them, writes clean drives and walks you through the update step by step.

[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS-informational)
![Built with Rust and Tauri](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-orange)

[Releases](https://github.com/dronchik123124/VAG-Flash/releases) · [Handbook](https://dronchik123124.github.io/VAG-Flash/en/) · [Ukrainian handbook](https://dronchik123124.github.io/VAG-Flash/uk/) · [GitHub Wiki](https://github.com/dronchik123124/VAG-Flash/wiki) · [Sources](docs/SOURCES.md) · [Roadmap](#roadmap) · [Contributing](#contributing)

</div>

> [!IMPORTANT]
> [Download the latest stable release](https://github.com/dronchik123124/VAG-Flash/releases/latest) for Windows (`VAG-Flash-setup.exe`) or macOS (`VAG-Flash.dmg`). Read the [first-launch instructions](#installing) before opening the app. Availability depends on the exact software train, hardware and region.

> [!WARNING]
> Modifying an infotainment unit can void your warranty and, if something goes wrong, leave the unit unusable. VAG Flash is built to reduce that risk, not remove it. You act at your own risk. VAG Flash is not affiliated with or endorsed by Volkswagen AG or any of its brands.

## User guide

[Walk through the app](https://dronchik123124.github.io/VAG-Flash/en/app/) or [browse the procedures](https://dronchik123124.github.io/VAG-Flash/en/#catalog). The [Ukrainian edition](https://dronchik123124.github.io/VAG-Flash/uk/app/) follows the same example. On GitHub, open the [Wiki](https://github.com/dronchik123124/VAG-Flash/wiki) for the illustrated walkthrough, [installation and compatibility](https://github.com/dronchik123124/VAG-Flash/wiki/EN-Start) and [frequently asked questions](https://github.com/dronchik123124/VAG-Flash/wiki/EN-FAQ).

[![Garage shows the newest firmware and the age of the maps for a Škoda MST2 and an Audi MHI2Q](docs/site/screens/dark.webp)](https://dronchik123124.github.io/VAG-Flash/en/app/#car)

In **Guides** or **Prepare > Steps**, expand **Open this guide on your phone**. The QR code opens the current procedure in your selected language. The public page shows all variants. Check your actual target and media labels in Prepare. For offline use, choose **Print or save as PDF** in the app.

## Why

Updating a MIB unit today means reading forum threads for hours. You have to work out which firmware fits your exact unit, find a download host that is still online, pick the toolbox version that matches, prepare SD cards that macOS has not quietly filled with hidden files, and remember which packages to leave unticked so the sound system keeps its settings. The knowledge exists, but it is scattered across sites, languages and years.

VAG Flash gathers that knowledge into one app that does the tedious parts for you and explains the rest.

## What it does

- **Identifies your unit by its software train**, for example `MHI2_ER_VWG11_P3301`, and shows where to find it on your car's screen. The garage fills in the brand when the train matches a single brand. You can change it before saving.
- **Checks the exact build against the local catalog.** Garage shows the listed MU and sources and flags a different MU. Paste an MST2 ZIP, 7z or RAR filename to preview its train. Saving requires the installed train from the unit. Firmware import accepts ZIP and 7z only.
- **Introduces itself on the first launch.** The Start page walks through the whole update in five steps, from finding the firmware name to the steps in the car. If you do not need it, skip it and it leaves the menu; Settings brings it back.
- **Builds a plan** of exactly what fits that unit: firmware, the matching toolbox, maps, POI, station logos. Compatibility rules are deterministic and data-driven, never guessed.
- **Tells you how fresh everything is.** Maps are shown with the month they were released, the age of their data and whether a newer release is known. Enter the map version from your screen and Garage says how old yours are. For firmware you see the newest listed release and the newest one with a documented way to install it.
- **Downloads from several sources** with resume, mirror fallback and a browser-assisted mode for hosts that need a login or limit downloads.
- **Checks packages** against available catalog checksums, archive contents and firmware manifests. The checks depend on the package. A matching checksum alone cannot establish manufacturer origin.
- **Prepares the drives.** MBR and FAT32, including drives over 32 GB, written directly so macOS cannot add hidden files, then read back and checked. It refuses to format a toolbox card that still holds your unit's backup, and a card larger than the unit can read (MMI 3G takes SDHC only). Map sticks that the unit wants as exFAT are formatted by the operating system's own tool; VAG Flash then copies the files, removes the hidden files the system adds and reads everything back. NTFS drives are prepared by hand: VAG Flash builds the files in a folder for you to copy.
- **Gives step-by-step instructions** for your exact firmware: preparation, coding, the update itself, packages to leave out, known traps and what to do afterwards. Use them on the laptop in the car, as a PDF, or on your phone.
- **Lists skins** for your unit right in the car's card in the garage, with the firmware release each one was made from, and explains how to repaint your own. Skins are links only: VAG Flash does not download or install them.
- **Answers questions offline.** Guides has a search over procedures, error codes and a glossary, and works without a key.
- **Keeps a garage** of your cars and tells you when new firmware, maps or POI are available, with a history of everything prepared for each car. If you want, it turns a result into a prefilled GitHub issue (train, packages, result and app version only) so others with the same unit benefit.
- **Ukrainian content:** POI and speed cameras built every month from open data (OpenStreetMap, MapAtlas, Open Charge Map) for MIB2 High and MIB2 Standard Technisat, Ukrainian station logos, and a full Ukrainian interface.
- **Optional AI assistant** (Claude Haiku 5.5 by default, your own API key). It is a normal chat that can operate the app: look at your garage, check what fits, prepare a plan, start a job after you confirm it and open the right page. It also reads photos of the unit's screens, up to 10 in one message, and can search the internet when the catalog has no answer, with links to the pages it used. Each search adds about one cent to your API bill. What fits is always decided by the app's own rules, and the assistant cannot write a drive.

## Supported units

The table summarizes family coverage. Check the specific goals in Prepare for your unit.

| Family | Typical systems | Firmware | Toolbox | Maps | POI | Logos |
|---|---|:---:|:---:|:---:|:---:|:---:|
| MIB2 High / MIB2.5 (Harman MHI2, MHI2Q) | VW Discover Pro, Škoda Columbus, SEAT Navi System Plus, Audi MMI (MIB2) | ● ¹ | ● | ● | ● ¹ | ● |
| MIB2 Standard, Technisat/Preh (MST2) | VW Discover Media, Composition Media, Škoda Amundsen, Bolero, SEAT Navi System | ● | ● | ● | ● | ● |
| MIB3 | VW, Škoda, SEAT, CUPRA and Audi MIB3 | - ³ | - | ● | - | ● ² |
| Audi MMI 3G / 3G+ | Audi 2009-2018, VW Touareg RNS-850 | - ⁴ | ● | link ⁴ | ? | - |
| Audi MIB2+ (MH2p) | Audi A6, A7, A8, Q8, e-tron, Q3, Q7 (2019+) | ? | ● | ● | - | ● |

¹ Selected MHI2 trains only. MHI2Q has no confirmed firmware route and does not support personal POI. ² Official logo database only; the MIB3 database cannot be modified. ³ There is no owner download: MIB3 firmware comes over the air or from a workshop. ⁴ Audi supplies MMI 3G firmware and maps through dealers only. ? means no public source has been found yet.

MST2 Delphi has separate checks for navigation, POI, radio data and logos. It has no confirmed firmware route. MIB1, MHS2 and MS2p are recognised but have no preparation flow.

For MST2 Delphi and TechniSat/Preh, open **Garage → Head unit and updates → Check a firmware manifest**. Select the root `metainfo2.txt` from an unpacked package and optionally enter the numeric MainUnit variant. For a known Delphi index, select the second `metainfo2.txt` inside the indicated variant folder. This local comparison displays the target, MU, market, hardware variants, starting versions when present and catalog evidence. [Workshop examples](docs/SOURCES.md#mst2-manifests-and-workshop-bulletins-2026-12-21) are for reference only. Checking a header never enables a write.

## How it works

```mermaid
flowchart LR
    A[Identify unit] --> B[Plan]
    Cat[(Signed catalog)] --> B
    B --> C[Download and verify]
    C --> D[Prepare drives]
    D --> E[Steps in the car]
    AI[AI assistant, optional] -. reads photo .-> A
    AI -. asks the app, explains with sources .-> B
    AI -. explains .-> E
```

The catalog is a signed data bundle maintained in this repository and updated separately from the app. The app fetches compatible catalog updates automatically, and **Settings → Catalog** shows when it last checked. Versions 1.2.0 and later read catalog format 3 with map release dates, skins and a glossary. Version 1.1.0 reads format 2 and version 1.0.0 format 1. An older version keeps its last compatible catalog until you install the app update in **Settings → Application updates**.

## Installing

Choose the latest stable desktop version on the [releases page](https://github.com/dronchik123124/VAG-Flash/releases). If no desktop installer is listed, a public build is not yet available. The macOS app is ad-hoc signed and the Windows installer is unsigned. Only proceed if you trust the source.

**macOS** (`VAG-Flash.dmg`, Apple silicon and Intel): open the image and drag VAG Flash to Applications. Open it once; macOS says it cannot verify the app. Go to System Settings, Privacy & Security, scroll down to the message about VAG Flash and click **Open Anyway**, then confirm with your password. Later launches open normally.

**Windows** (`VAG-Flash-setup.exe`): run the installer. If Microsoft Defender SmartScreen says it protected your PC, click **More info**, then **Run anyway**.

The app checks for updates on start and in Settings, and installs one only when you click to install it. It then downloads the update, installs it and restarts into the new version by itself; the system may ask for your password. Versions up to 1.2.0 on macOS still have to be restarted by hand after the update. Updates are signed, and the app refuses an update whose signature does not match.

## What VAG Flash does not do

- Host or mirror firmware, maps, toolboxes or logo packs. It links to them and downloads them on your request.
- Patch units itself. It delivers the community toolboxes from their upstream projects together with their documentation.
- Remove component protection.
- Collect telemetry.

## Tech stack

| Layer | Choice |
|---|---|
| Core | Rust: train parser, compatibility engine, downloads, verification, drive handling |
| App shell | Tauri 2 |
| Interface | Svelte 5 + TypeScript, Lucide icons, light, dark and system themes |
| Languages | English (default), Ukrainian |
| AI | Anthropic Messages API, Claude Haiku 5.5 by default, key kept in the OS keychain |
| Platforms | Windows, macOS |

See [building the handbook](docs/site/README.md) for local preview and publication.

## Roadmap

| Milestone | Scope | Status |
|---|---|---|
| M0 | Foundations: workspace, CI, app shell, design tokens, themes, translations | Done |
| M1 | Unit identification, catalog, garage | Done |
| M2 | Drive detection and writing, verification, backup guard | Done |
| M3 | Downloads, mirrors, package verification | Done |
| M4 | End-to-end flows for MIB2 High / MIB2.5 and MIB2 Standard Technisat | Catalog reviewed for documented paths. The original Audi K2161 and Škoda MST2 P0480T firmware archives import end to end through the browser download flow; other original archives are still untested. |
| M5 | Ukrainian POI and station logos, Gracenote | Package builders tested. Gracenote Europe v24-v26 ZIPs pinned by SHA-256. |
| M6 | AI assistant and knowledge pipeline | Key management, real screen photos, prompts and a knowledge draft reviewed on macOS. Since 1.2.0 the assistant is a chat that operates the app; its tools are covered by tests. Since 1.3.0 it takes several photos and searches the internet; one live question with two photos and a search was checked on macOS. |
| M7 | MIB3, Audi MMI 3G / 3G+, Audi MIB2+ | In progress (exFAT writing through the system formatter, MIB3 offline maps and official logos, MH2p maps of Europe, MMI3G-Toolkit and MH2p ModKit cards from their web builders written; none tried on a unit) |
| M8 | Installers without paid signing (macOS ad-hoc signed), auto-update, documentation site: release 1.0 | [Installation and signed update](https://github.com/dronchik123124/VAG-Flash/actions/runs/50529561031) tested on macOS and Windows. [Bilingual guides](https://dronchik123124.github.io/VAG-Flash/) and in-app QR codes implemented. [Keyboard and VoiceOver checks](docs/testing/accessibility.md) on macOS. Windows CI runs axe on the desktop app. See the [release checklist](docs/RELEASING.md). |

## Contributing

[Report a bug, share a result or request a feature](https://github.com/dronchik123124/VAG-Flash/issues/new/choose) · [Ask a question](https://github.com/dronchik123124/VAG-Flash/discussions/categories/q-a) · [Contribution guide](CONTRIBUTING.md)

Contributions are welcome. The most valuable help does not need Rust:

- **Testing on real units.** If you own a MIB3, Audi MMI 3G/3G+ or Audi MIB2+ unit and are willing to test, open an issue.
- **Catalog data.** Trains, builds, part numbers, package checksums and working procedures, with sources.
- **Translations and proofreading**, especially Ukrainian.
- **Station logos for Ukraine** whose use can be documented.

Commits follow [Conventional Commits](https://www.conventionalcommits.org/). Code, comments and documentation are in English.

## Acknowledgements

VAG Flash stands on years of community work, in particular:

- [M.I.B. - More Incredible Bash](https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash)
- [jilleb/mib2-toolbox](https://github.com/jilleb/mib2-toolbox) and the other toolboxes by [jilleb](https://github.com/jilleb)
- [olli991/mib-std2-pq-zr-toolbox](https://github.com/olli991/mib-std2-pq-zr-toolbox)
- [MMI3G-Toolkit](https://github.com/dspl1236/MMI3G-Toolkit) and [MH2p SD ModKit](https://github.com/LawPaul/MH2p_SD_ModKit)
- The MIB wiki and MIB Vault maintainers, the seatcupra.net community, and the authors and commenters on [driver.top](https://driver.top) who documented their updates in Ukrainian
- [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors

## License

VAG Flash is licensed under the [GNU General Public License v3.0](LICENSE).

Volkswagen, Audi, Škoda, SEAT and CUPRA are trademarks of their respective owners and are used here only to describe compatibility. Firmware, maps, toolboxes and station logos are the property of their respective authors and are not distributed with this project.
