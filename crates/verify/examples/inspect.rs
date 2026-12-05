//! Prints what `metainfo2.txt` says about a package folder and verifies its
//! payload hashes. For manual checks against real packages, which never go
//! into the repository:
//!
//! cargo run --release -p vagflash-verify --example inspect -- <folder> [train]

use std::path::PathBuf;
use std::process::ExitCode;

use vagflash_core::Train;
use vagflash_verify::metainfo::{FILE_NAME, FileStatus, Metainfo, Unit};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next().map(PathBuf::from) else {
        eprintln!("usage: inspect <package folder> [train]");
        return ExitCode::FAILURE;
    };
    let info = match Metainfo::read(&root.join(FILE_NAME)) {
        Ok(info) => info,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!("release:          {:?}", info.release());
    println!("MUVersion:        {:?}", info.mu_version());
    println!("vendor:           {:?}", info.vendor());
    println!("variants:         {:?}", info.variants());
    println!("regions:          {:?}", info.regions());
    println!("supported trains: {:?}", info.supported_trains());
    if let Some(name) = root.file_name() {
        println!(
            "folder name:      {:?}",
            info.check_name(&name.to_string_lossy())
        );
    }
    for odd in info.odd_lines() {
        println!("odd line {}: {}", odd.line, odd.text);
    }
    if let Some(train) = args.next() {
        match Train::parse(&train) {
            Ok(train) => {
                let unit = Unit {
                    train: &train,
                    variant: None,
                    region: None,
                };
                println!("accepts {train}:  {:?}", info.accepts(&unit));
            }
            Err(e) => eprintln!("train {train}: {e}"),
        }
    }
    let report = info.verify(&root);
    for file in &report.files {
        if file.status != FileStatus::Ok {
            println!("{:?}  {}  [{}]", file.status, file.path, file.section);
        }
    }
    let bad = report.failures().count();
    println!("{} files checked, {bad} failed", report.files.len());
    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
