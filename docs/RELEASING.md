# Releasing VAG Flash

Use a clean checkout of the main repository. Run these commands from the root in one Bash session with Git, GitHub CLI (`gh`), jq, minisign, actionlint, cargo-deny and the project toolchains installed. Stop on any failed check. Keep the desktop draft private until both platforms pass.

## 1. Prepare the candidate

- Confirm the owner's approval for the version, commit, push and publication. Check `git status`, `git remote -v`, `gh api user --jq .login` and `gh release list`. Start from current main. Never reuse a desktop tag.
- Check **Settings > Secrets and variables > Actions** for secrets `VAGFLASH_CATALOG_KEY`, `VAGFLASH_CATALOG_KEY_PASSWORD`, `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and variable `VAGFLASH_UPDATER_PUBLIC_KEY`. Keep the two key pairs separate. Never print private values. See [catalog keys](../catalog/keys/README.md).
- Set the same numeric version in `Cargo.toml` under `[workspace.package]`, `app/src-tauri/tauri.conf.json` and `app/ui/package.json`. When crossing a compatibility boundary, update the version requirements for local `vagflash-*` path dependencies in the crate manifests too. Refresh workspace versions in `Cargo.lock` with `cargo check --workspace`. Review the lockfile for unrelated changes.
- Set `catalog/VERSION` to the UTC date and counter (`YYYY-MM-DD.N`, starting at 1). For changed content use a version strictly newer than the published catalog, increasing the counter on the same date. Reuse a version only for identical JSON. Both runners read this file.
- Update the README, installation notes and known limitations. Check the [handbook](site/README.md) and [accessibility walkthrough](testing/accessibility.md). Record any hardware or first-launch prompts still untested.

The temporary catalog directory keeps old signed files in `target/catalog` out of local tests. For the first stable release the previous installer is the v0.1.1 draft. For later releases set `previous` to the last stable version.

```bash
previous=0.1.1
version=$(jq -r .version app/src-tauri/tauri.conf.json)
tag="v$version"
work=$(mktemp -d)
pnpm -C app/ui install --frozen-lockfile
pnpm -C app/ui build
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
VAGFLASH_CATALOG_DIR="$work/expected" cargo test --workspace --locked
cargo deny check
cargo xtask catalog check
pnpm -C app/ui lint
pnpm -C app/ui check
pnpm -C app/ui test
cargo xtask lint-ui
cargo xtask catalog build --version "$(cat catalog/VERSION)" --out-dir "$work/expected"
cargo xtask catalog build --out-dir target/site-input
node docs/site/build.mjs
node --test docs/site/site.test.mjs
actionlint
git diff --exit-code -- app/ui/src/lib/ipc/bindings.ts
```

## 2. Push the reviewed commit and tag

Stage only intended files. Review the entire diff before committing and again before pushing. Exclude secrets, personal data, local files and third-party payloads. Use the owner's existing Git identity and a short imperative Conventional Commit subject without attribution trailers.

```bash
git diff --cached --check
git diff --cached
git commit -m "chore: prepare VAG Flash $version"
sha=$(git rev-parse HEAD)
git show "$sha"
git status --short
git push origin HEAD:main
git tag "$tag" "$sha"
git push origin "refs/tags/$tag"
gh run list --commit "$sha"
```

Check **CI** on main and [Desktop release](../.github/workflows/release.yml) on the tag. Match the full commit SHA. Check **Publish guides** when triggered. Use `gh run watch RUN_ID --exit-status` for each. The release workflow checks the version, signs and embeds the catalog, verifies the universal ad-hoc signed macOS app inside the DMG, bundles the Windows writer and creates a desktop draft. The Windows installer has no Authenticode signature. The updater signs both update payloads separately.

## 3. Check the draft

Use the successful Desktop release run ID from step 2. Keep the catalog artifact separate from the six desktop assets.

```bash
read -rp "Desktop release run ID: " run
gh run view "$run" --json headSha,headBranch,conclusion,workflowName |
  jq -e --arg sha "$sha" --arg tag "$tag" '.headSha == $sha and .headBranch == $tag and .conclusion == "success" and .workflowName == "Desktop release"'
gh run download "$run" -n signed-catalog -D "$work/catalog"
minisign -Vm "$work/catalog/catalog.json" -p catalog/keys/catalog.pub
cmp "$work/expected/catalog.json" "$work/catalog/catalog.json"
gh release view "$tag" --json isDraft,assets > "$work/release.json"
jq -e '.isDraft and (.assets | length == 6)' "$work/release.json"
gh release download "$tag" -D "$work/desktop"
jq -r '.assets[] | (.digest | sub("^sha256:"; "")) + "  " + .name' "$work/release.json" > "$work/checksums"
(cd "$work/desktop" && shasum -a 256 -c "$work/checksums")
gh workflow run verify-release.yml --ref main -f previous="$previous" -f next="$version"
gh run list --workflow verify-release.yml --limit 3
```

Watch the new [Verify desktop update](../.github/workflows/verify-release.yml) run to completion. Confirm the logs show the expected version pair, rejection of altered bytes and a mismatched version, and successful installation on both hosted runners. The test checks the manifest URLs and signatures before serving draft downloads over loopback. Windows must open the app and reject an incomplete writer job before and after updating. Never test against a physical drive.

Review the draft title and notes with `gh release view "$tag"`. Include installer names, first-launch instructions, compatibility limits and links to the guides. Save reviewed Markdown to `$work/notes.md`.

## 4. Publish and verify

Publish the catalog under a fixed tag that names its format: `catalog-3` for format 3 (`FORMAT` in `crates/catalog/src/update.rs` and the default URL are tied by a test). The `catalog` release holds format 2 for versions up to 1.1.0. Leave it as it is: those versions refuse a newer format and would show an error on every check. Keep it a prerelease and use `--latest=false` for data releases, including POI. The desktop updater relies on GitHub’s latest stable release. For the **first catalog of a format**, run

```bash
gh release create catalog-3 --target "$sha" --prerelease --latest=false \
  --title "VAG Flash catalog" --notes "Signed data for automatic catalog updates." \
  "$work/catalog/catalog.json" "$work/catalog/catalog.json.minisig"
```

For a **later catalog change**, first download the existing pair with `gh release download catalog-3 -D "$work/old"`, verify it with minisign and compare versions. Keep the old pair for recovery. Replace both assets together with `gh release upload catalog-3 --clobber "$work/catalog/catalog.json" "$work/catalog/catalog.json.minisig"`. For identical JSON skip replacement. Compare the public JSON and verify its signature independently, since two valid signatures can differ.

Check the public catalog before publishing the desktop draft. Then compare all public downloads with the tested files, using the same unauthenticated URLs as the app.

```bash
base=https://github.com/dronchik123124/VAG-Flash/releases
mkdir "$work/public"
for file in catalog.json catalog.json.minisig; do
  curl -fsSL "$base/download/catalog-3/$file" -o "$work/public/$file"
done
cmp "$work/catalog/catalog.json" "$work/public/catalog.json"
minisign -Vm "$work/public/catalog.json" -p catalog/keys/catalog.pub
gh release edit "$tag" --verify-tag --title "VAG Flash $version" \
  --notes-file "$work/notes.md" --draft=false --latest
curl -fsSL "$base/latest/download/latest.json" -o "$work/public/latest.json"
cmp "$work/desktop/latest.json" "$work/public/latest.json"
jq -e --arg v "$version" '.version == $v' "$work/public/latest.json"
for file in VAG-Flash.dmg VAG-Flash.app.tar.gz VAG-Flash.app.tar.gz.sig VAG-Flash-setup.exe VAG-Flash-setup.exe.sig; do
  curl -fsSL "$base/download/$tag/$file" -o "$work/public/$file"
done
(cd "$work/public" && shasum -a 256 -c "$work/checksums")
```

Record the commit, tag, catalog version, workflow links and public checks. If a draft fails, keep it unpublished. Retry transient failures on the same commit. For code changes use a new version and tag. If a public desktop release fails, restore the previous good stable release as latest when available and ship a higher version. For a broken catalog upload restore the saved pair. To correct data already accepted by clients, publish a newer signed catalog. Never move a published desktop tag or disable signature checks.
