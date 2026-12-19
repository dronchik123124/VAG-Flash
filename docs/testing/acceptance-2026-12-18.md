# macOS acceptance run, 2026-12-18

Tests used macOS 27.2.1 and isolated development profiles. No head unit was connected. Tests used disposable media explicitly selected for this session. The automated suite continues to use disk images.

## Catalog and downloads

- M4.4. Reviewed the recorded source evidence against the current package definitions and the real catalog tests. The three upstream toolbox ZIPs passed staging for MHI2, MHI2Q and MST2 T. Preserve the restrictions on hardware, GEM, SWDL, amplifier selection, SD slots and map eligibility. MHI2Q has no approved firmware transition. No broad hardware verification flags changed.
- M5.6. Checked the filenames, region, dates and distinct SHA-256 values in the MIB Vault verification panel for all three European Gracenote releases. The procedure identifies the Audi user report, warns about downgrades and includes the Q5 check. FAT32 is the application layout. Stock installation and exact menu paths outside Audi remain unconfirmed.
- M7.13. Created a disposable Audi S2116 MU0333 profile. Garage and Prepare agreed on K2161 MU1421. The native file chooser opened and cancelled without losing the job. MIB Solution returned HTTP 530 (1033). Prepare switched to the MIB Vault target and waited for the browser download.
- M7.17. Alpine identification and refusal tests passed. No validator was added.
- M7.18. The opt-in Delphi test previously used the Audi RSDB fixture environment variable and skipped the station database when unset. It now downloads all three catalog packages directly. POI, logo selection and the Phonostar MQB2 European database passed staging for the eligible E0220D profile. This does not establish Delphi firmware eligibility.
- M7.19. Downloaded P470 from the VW host. The full 15,343,840,520-byte 7z passed independent tar extraction and the application archive extractor. The latter produced 1,322 files totaling 18,268,468,537 bytes, including all four expected paths. Both the watched-folder and file-selection import functions verified the same SHA-256 using a temporary directory. The root metainfo identified ESO and Europe but declared no file checks. The archive digest is recorded in the catalog.

## Manual UI checks

- M3.2. Opened the native cache folder chooser and cancelled. The existing path was unchanged.
- M3.8 and M7.11. The empty Library showed an empty state. The logo picker selected 351/351, cleared to 0/351 and saved 109FM alone. Reopening Library showed the downloaded package verified against the catalog.
- M4.3 and M4.6. Initially the print button did nothing. With the main webview print permission enabled, macOS showed a one-page preview for the sample guide in English and Ukrainian in both light and dark modes. The Save PDF panel opened and was cancelled.
- M6.2, M6.3, M6.4, M6.6 and M7.9. Owner-confirmed key management, screen photo recognition, prompt and real draft review, and rendered MHI2Q steps.

## Media

- Detection excluded the system SSD. It identified a removable 15.8 GB SD in the built-in reader and then a 124.94 GB PHSD128 SDXC in the same slot. The first card was read only. Its toolbox manifest identified TechniSat, reported missing variant files and a checksum mismatch. It is unsuitable as a stock firmware fixture.
- The second card initially failed read-only mounting. Both exFAT boot regions failed verification (211). After explicit erase approval, MBR/exFAT formatting succeeded and fsck_exfat returned 0. Drives displayed model, capacity and label. The first erase click required a second confirmation and cancellation kept the card mounted.
- The mounted backup guard refused both an empty backup directory and a directory containing a test file. The two macOS disk image tests passed, including mount refusal and exFAT formatting.
