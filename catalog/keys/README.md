# Catalog signing key

The app only accepts catalog updates signed with the key whose public half is `catalog.pub` in this folder. The secret half never enters the repository, CI logs or any file in the working tree.

## Generate the key pair (owner, once)

1. Install [minisign](https://jedisct1.github.io/minisign/) (`brew install minisign`, `winget install minisign` or your distribution's package).
2. Generate the pair outside the repository, with a password:

   ```bash
   mkdir -p ~/.vagflash
   minisign -G -p catalog/keys/catalog.pub -s ~/.vagflash/catalog.key -c "VAG Flash catalog"
   ```

   Run this from the repository root so `catalog.pub` lands here. Use `-W` instead of a password only if the key lives in a secret store that is already encrypted.
3. Back up `~/.vagflash/catalog.key` and its password somewhere safe and offline. Losing it means shipping an app update with a new public key before any further catalog update can be published.
4. Commit `catalog/keys/catalog.pub` only.

## Sign a catalog

```bash
cargo xtask catalog build
export VAGFLASH_CATALOG_KEY="$(cat ~/.vagflash/catalog.key)"
export VAGFLASH_CATALOG_KEY_PASSWORD='...'   # omit for a key made with -W
cargo xtask catalog sign
unset VAGFLASH_CATALOG_KEY VAGFLASH_CATALOG_KEY_PASSWORD
```

This writes `target/catalog/catalog.json` and `target/catalog/catalog.json.minisig`. `sign` checks the new signature against `catalog.pub` and fails if the secret key does not belong to it. `VAGFLASH_CATALOG_KEY` may hold the whole key file or only its base64 line.

In CI, store the key file content and the password as repository secrets with the same names and pass them as environment variables to the signing step only.

## Publish

Upload both files to the GitHub release tagged `catalog-3` (the app's default update URL is `https://github.com/dronchik123124/VAG-Flash/releases/download/catalog-3/`), replacing the previous assets. The number is the catalog format. The older `catalog` release serves format 2 to versions up to 1.1.0 and stays unchanged.

## Rotate the key

Generate a new pair as above, commit the new `catalog.pub`, release an app version that embeds it, and only then sign catalogs with the new secret key. Apps that still embed the old key keep their current catalog until they update.
