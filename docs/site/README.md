# Building the VAG Flash handbook

Run these commands from the repository root with the project Rust and Node versions.

```sh
cargo xtask catalog build --out-dir target/site-input
node docs/site/build.mjs
node --test docs/site/site.test.mjs
python3 -m http.server 8080 --bind 127.0.0.1 --directory target/site
```

Open [the English index](http://127.0.0.1:8080/en/) or [the Ukrainian index](http://127.0.0.1:8080/uk/). The generator replaces `target/site` on each run. The separate input directory keeps the release catalog and its signature intact.

## What to edit

- Change procedures, conditions and citations in [catalog data](../../catalog/data/procedures/). Keep each procedure ID stable. It is part of the QR destination. Add new topic prefixes to the index in [build.mjs](build.mjs).
- Edit walkthrough text in the `handbook` section of the [English](../../app/ui/messages/en.json) and [Ukrainian](../../app/ui/messages/uk.json) UI messages. Keep the chapter order and image names together in `chapters`.
- Capture only the app view in an isolated profile with catalog examples. Inspect every screenshot, including dialogs, paths and file names, before adding a metadata-free WebP to [screens](screens/). The walkthrough labels the simulated post-write screens. The chat example used the Škoda firmware recipe. No vehicle installation is implied.
- Use [app tokens](../../app/ui/src/lib/styles/tokens.css) for the site. Pages use local styles and images. There is no client script or analytics.

## Publishing and QR links

[Publish guides](../../.github/workflows/guides.yml) validates the catalog, generates and checks the site, then deploys only `target/site` from main. GitHub Pages must use GitHub Actions as its source. The workflow also supports a manual run from main.

The app uses `https://dronchik123124.github.io/VAG-Flash/` by default. To use a different host, set `VAGFLASH_GUIDES_URL` at build time to an HTTPS base URL without credentials, query or fragment. The app appends the locale and procedure ID. For example, the [MIB2 Standard firmware guide](https://dronchik123124.github.io/VAG-Flash/uk/firmware/mst2-update/) has the path `uk/firmware/mst2-update/`. Rebuild the app to change the base URL.

After publishing, scan a code in each language and open a shared recovery section. Confirm that the displayed URL follows the current procedure and includes no job or car data.
