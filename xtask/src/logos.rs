//! `cargo xtask logos`: checks the logo pack repository and packs it for a release.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use vagflash_content::logopack::{self, LogoPackError};
use vagflash_content::station::LogoSize;

use crate::poi::{hex, write_zip};

mod slukhay;

#[derive(clap::Subcommand)]
pub enum Command {
    /// Check that every image has a complete provenance entry and vice versa.
    Check(CheckArgs),
    /// Convert the images to the unit's size and write the release zip.
    Pack(PackArgs),
    /// Download station logos from slukhay.com into the repository, with
    /// transparent backgrounds and provenance entries.
    FetchSlukhay(slukhay::FetchArgs),
}

#[derive(clap::Args)]
pub struct CheckArgs {
    /// The logo pack repository (PROVENANCE.yaml and logos/).
    repo: PathBuf,
}

#[derive(clap::Args)]
pub struct PackArgs {
    /// The logo pack repository (PROVENANCE.yaml and logos/).
    repo: PathBuf,
    /// Release zip to write; it must not exist.
    #[arg(long, default_value = "target/logos/logo-pack.zip")]
    out: PathBuf,
    /// Image size of the target unit: mib2 is 160x120, mh2p 320x240.
    #[arg(long, value_enum, default_value_t = Size::Mib2)]
    size: Size,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Size {
    Mib2,
    Mh2p,
}

impl From<Size> for LogoSize {
    fn from(size: Size) -> Self {
        match size {
            Size::Mib2 => Self::Mib2,
            Size::Mh2p => Self::Mh2p,
        }
    }
}

pub fn run(command: Command, root: &Path) -> Result<()> {
    let resolve = |p: &Path| {
        if p.is_absolute() || p.exists() {
            p.to_owned()
        } else {
            root.join(p)
        }
    };
    match command {
        Command::Check(args) => {
            let provenance = checked(&resolve(&args.repo))?;
            println!("{} images, all with provenance", provenance.images.len());
            Ok(())
        }
        Command::Pack(args) => pack(&resolve(&args.repo), &resolve(&args.out), args.size.into()),
        Command::FetchSlukhay(args) => slukhay::run(args, resolve),
    }
}

fn checked(repo: &Path) -> Result<logopack::Provenance> {
    logopack::validate_source(repo).map_err(|e| report(&e))
}

fn report(error: &LogoPackError) -> anyhow::Error {
    let mut text = match error.problems() {
        [] => error.to_string(),
        problems => format!("the pack has {} problem(s):", problems.len()),
    };
    for problem in error.problems() {
        text.push_str(&format!("\n  {problem}"));
    }
    anyhow::anyhow!(text)
}

fn pack(repo: &Path, out: &Path, size: LogoSize) -> Result<()> {
    if out.exists() {
        bail!("{} already exists", out.display());
    }
    let parent = out.parent().context("the output path has no folder")?;
    fs::create_dir_all(parent)?;
    let staging = parent.join(".logo-pack-staging");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    let result = logopack::build_card(repo, &staging, size)
        .map_err(|e| report(&e))
        .and_then(|card| {
            write_zip(&staging, out)?;
            Ok(card)
        });
    let _ = fs::remove_dir_all(&staging);
    let card = result?;
    let bytes = fs::read(out)?;
    println!(
        "{}: {} images, {} bytes, sha256 {}",
        out.display(),
        card.images,
        bytes.len(),
        hex(&Sha256::digest(&bytes))
    );
    Ok(())
}
