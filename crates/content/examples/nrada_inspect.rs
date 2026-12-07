//! Prints what the NRADA register of media subjects yields.
//! `cargo run -p vagflash-content --example nrada_inspect -- <register.xlsx>`

use std::collections::BTreeMap;

use vagflash_content::station::read_nrada_xlsx;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: nrada_inspect <register.xlsx>");
        std::process::exit(2);
    };
    match read_nrada_xlsx(path.as_ref(), true) {
        Ok(register) => {
            println!("{:?}", register.report);
            let mut per_oblast: BTreeMap<&str, usize> = BTreeMap::new();
            for e in &register.entries {
                *per_oblast.entry(e.oblast.as_str()).or_default() += 1;
            }
            for (oblast, n) in per_oblast {
                println!("{n:5} {oblast}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
