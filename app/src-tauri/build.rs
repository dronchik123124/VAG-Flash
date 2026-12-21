use std::path::{Path, PathBuf};

use vagflash_catalog::signature;
use vagflash_catalog::types::Date;
use vagflash_catalog::{Catalog, CatalogVersion};

fn main() {
    embed_catalog();
    tauri_build::build();
}

/// Embeds `target/catalog/catalog.json` with its signature when both exist and
/// verify. Debug builds without one compile an unsigned dev catalog from
/// `catalog/data`; release builds refuse to build without a signed catalog.
fn embed_catalog() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let built = std::env::var_os("VAGFLASH_CATALOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/catalog"));
    let catalog_path = built.join("catalog.json");
    let signature_path = built.join("catalog.json.minisig");
    let key_path = root.join("catalog/keys/catalog.pub");
    let data_dir = root.join("catalog/data");
    for path in [&catalog_path, &signature_path, &key_path, &data_dir] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rerun-if-env-changed=VAGFLASH_CATALOG_DIR");
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");

    let public_key = std::fs::read_to_string(&key_path).ok();
    let signed = match (
        &public_key,
        std::fs::read(&catalog_path),
        std::fs::read_to_string(&signature_path),
    ) {
        (Some(key), Ok(bytes), Ok(sig)) => match signature::verify(key, &bytes, &sig) {
            Ok(()) => match Catalog::from_json(&bytes) {
                Ok(_) => Some((bytes, sig)),
                Err(err) => {
                    println!("cargo:warning=ignoring {}: {err}", catalog_path.display());
                    None
                }
            },
            Err(err) => {
                println!("cargo:warning=ignoring {}: {err}", catalog_path.display());
                None
            }
        },
        _ => None,
    };

    let (bytes, sig) = match signed {
        Some((bytes, sig)) => (bytes, Some(sig)),
        None if release => fail(
            "a release build needs a signed catalog: run `cargo xtask catalog build` and \
             `cargo xtask catalog sign`, and commit catalog/keys/catalog.pub",
        ),
        None => (dev_catalog(&data_dir), None),
    };

    let out =
        PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| fail("OUT_DIR is not set")));
    write(&out.join("catalog.json"), &bytes);
    let signature_const = match &sig {
        Some(sig) => {
            write(&out.join("catalog.json.minisig"), sig.as_bytes());
            "Some(include_str!(concat!(env!(\"OUT_DIR\"), \"/catalog.json.minisig\")))"
        }
        None => "None",
    };
    let key_const = match &public_key {
        Some(key) => {
            write(&out.join("catalog.pub"), key.as_bytes());
            "Some(include_str!(concat!(env!(\"OUT_DIR\"), \"/catalog.pub\")))"
        }
        None => "None",
    };
    let code = format!(
        "pub const CATALOG: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/catalog.json\"));\n\
         pub const SIGNATURE: Option<&str> = {signature_const};\n\
         pub const PUBLIC_KEY: Option<&str> = {key_const};\n"
    );
    write(&out.join("embedded_catalog.rs"), code.as_bytes());
}

/// Versioned 1970-01-01.1 so that any published catalog replaces it.
fn dev_catalog(data_dir: &Path) -> Vec<u8> {
    let loaded = vagflash_catalog::compile::load(data_dir);
    if !loaded.problems.is_empty() {
        for problem in &loaded.problems {
            println!("cargo:warning=catalog: {problem}");
        }
        fail("catalog/data has problems; run `cargo xtask catalog check`");
    }
    let version = Date::parse("1970-01-01")
        .map(CatalogVersion::first)
        .unwrap_or_else(|| fail("invalid dev catalog version"));
    Catalog::new(version, loaded.content)
        .to_json()
        .unwrap_or_else(|e| fail(&format!("cannot serialize the dev catalog: {e}")))
}

fn write(path: &Path, bytes: &[u8]) {
    if let Err(err) = std::fs::write(path, bytes) {
        fail(&format!("cannot write {}: {err}", path.display()));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1);
}
