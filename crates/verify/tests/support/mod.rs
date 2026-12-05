//! Builds synthetic firmware-shaped packages with a matching `metainfo2.txt`,
//! so verification is tested without any real firmware.

#![allow(dead_code, clippy::unwrap_used)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

pub fn sha1_hex(data: &[u8]) -> String {
    Sha1::digest(data).iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn block_hashes(data: &[u8], block: u64) -> Vec<String> {
    if block == 0 {
        return vec![sha1_hex(data)];
    }
    data.chunks(block as usize).map(sha1_hex).collect()
}

fn checksum_lines(out: &mut String, hashes: &[String]) {
    for (i, h) in hashes.iter().enumerate() {
        if i == 0 {
            let _ = writeln!(out, "CheckSum = \"{h}\"");
        } else {
            let _ = writeln!(out, "CheckSum{i} = \"{h}\"");
        }
    }
}

/// Deterministic, non-repeating bytes so every block hashes differently.
pub fn bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[1] ^ seed)
        .collect()
}

pub struct Package {
    pub root: PathBuf,
    header: String,
    sections: String,
}

impl Package {
    pub fn new(root: &Path) -> Self {
        fs::create_dir_all(root).unwrap();
        Self {
            root: root.to_owned(),
            header: String::new(),
            sections: String::new(),
        }
    }

    pub fn header(mut self, key: &str, value: &str) -> Self {
        if self.header.is_empty() {
            self.header.push_str("[common]\n");
        }
        let _ = writeln!(self.header, "{key} = \"{value}\"");
        self
    }

    fn put(&self, rel: &str, data: &[u8]) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    /// An `Application` section naming `file` next to the section path.
    pub fn application(mut self, section: &str, file: &str, data: &[u8], block: u64) -> Self {
        let dir = section.replace('\\', "/");
        self.put(&format!("{dir}/{file}"), data);
        let _ = writeln!(self.sections, "\n[{section}\\Application]");
        let _ = writeln!(self.sections, "FileName = \"{file}\"");
        let _ = writeln!(self.sections, "FileSize = \"{}\"", data.len());
        let _ = writeln!(self.sections, "CheckSumSize = \"{block}\"");
        checksum_lines(&mut self.sections, &block_hashes(data, block));
        self
    }

    /// A `File` section whose `Source` points at `source`, relative to the section path.
    pub fn file_source(
        mut self,
        section: &str,
        source: &str,
        payload_rel: &str,
        data: &[u8],
    ) -> Self {
        self.put(payload_rel, data);
        let _ = writeln!(self.sections, "\n[{section}\\File]");
        let _ = writeln!(self.sections, "Source = \"{source}\"");
        let _ = writeln!(self.sections, "FileSize = \"{}\"", data.len());
        checksum_lines(&mut self.sections, &block_hashes(data, 524_288));
        self
    }

    /// A `Dir` section: writes the files, a `hashes.txt` listing them and a
    /// section holding the hashes of that `hashes.txt`.
    pub fn dir(mut self, section: &str, files: &[(&str, &[u8])], block: u64) -> Self {
        let dir = section.replace('\\', "/");
        let mut hashes = String::from("#\n# synthetic hashes file\n#\n");
        let mut payload = 0;
        for (name, data) in files {
            self.put(&format!("{dir}/{name}"), data);
            payload += data.len();
            let _ = writeln!(hashes, "\nFileName = \"{name}\"");
            let _ = writeln!(hashes, "FileSize = \"{}\"", data.len());
            let _ = writeln!(hashes, "CheckSumSize = \"{block}\"");
            checksum_lines(&mut hashes, &block_hashes(data, block));
        }
        self.put(&format!("{dir}/hashes.txt"), hashes.as_bytes());
        let _ = writeln!(self.sections, "\n[{section}\\Dir]");
        let _ = writeln!(self.sections, "FileSize = \"{}\"", payload + hashes.len());
        let _ = writeln!(self.sections, "CheckSumSize = \"{block}\"");
        checksum_lines(&mut self.sections, &block_hashes(hashes.as_bytes(), block));
        self
    }

    pub fn raw_section(mut self, text: &str) -> Self {
        self.sections.push('\n');
        self.sections.push_str(text);
        self
    }

    pub fn write(self) -> PathBuf {
        let text = format!("{}{}", self.header, self.sections);
        fs::write(self.root.join("metainfo2.txt"), text).unwrap();
        self.root
    }
}

/// Flips one byte of a file in place.
pub fn corrupt(path: &Path, offset: usize) {
    let mut data = fs::read(path).unwrap();
    data[offset] ^= 0xff;
    fs::write(path, data).unwrap();
}
