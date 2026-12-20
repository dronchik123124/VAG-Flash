# Contributing to VAG Flash

Use [Discussions](https://github.com/dronchik123124/VAG-Flash/discussions/categories/q-a) for help with setup. Search [existing issues](https://github.com/dronchik123124/VAG-Flash/issues) before [opening a report](https://github.com/dronchik123124/VAG-Flash/issues/new/choose).

## Share a result

The app can prepare a GitHub issue after a job. Review the text before submitting it. To report manually, choose **Compatibility report** and include the software train, region, goal and result. Say whether you checked the catalog, prepared media or completed an installation on a unit. A successful write alone cannot confirm an installation.

For a catalog correction, link to a public source and identify the affected train and package. See [catalog sources](docs/SOURCES.md). For proofreading, link to the page or screen and give the current and suggested wording.

Issues and pull requests are public. Remove VINs, serial numbers, account details, keys and local paths from text and images. Never attach firmware, maps, toolboxes or backups.

## Run the project

Use the Rust and Node versions in [rust-toolchain.toml](rust-toolchain.toml) and [.nvmrc](.nvmrc), pnpm and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. From the repository root, run the following commands.

```sh
pnpm -C app/ui install --frozen-lockfile
pnpm -C app/ui tauri dev
```

## Submit a pull request

Keep each pull request focused on one change. Write the description in English and use [Conventional Commits](https://www.conventionalcommits.org/). Include tests for behavior changes. Test formatting and partitioning with disk images only. Update both language files for UI changes and the [handbook sources](docs/site/README.md) for guide changes.

Run the following checks from the repository root with [cargo-deny](https://embarkstudios.github.io/cargo-deny/) installed. Build the UI before running Rust checks because the desktop crate embeds it.

```sh
pnpm -C app/ui lint
pnpm -C app/ui check
pnpm -C app/ui test
pnpm -C app/ui build
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo xtask catalog check
cargo xtask lint-ui
```

Describe any checks you could not run. See the [CI workflow](.github/workflows/ci.yml) for the platform-specific build steps.
