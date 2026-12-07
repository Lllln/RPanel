use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::ShelfError;

/// Result of comparing SHA-256 digests of two files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashCompareResult {
    pub first_sha256: String,
    pub second_sha256: String,
    pub identical: bool,
}

/// Stream-compute the lowercase hex SHA-256 digest of a file.
pub fn compute_file_sha256(path: &Path) -> Result<String, ShelfError> {
    if !path.exists() {
        return Err(ShelfError::MissingSource(
            path.to_string_lossy().into_owned(),
        ));
    }
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    let digest = hasher.finalize();
    Ok(hex_lower(&digest))
}

/// Compute and compare SHA-256 digests for two files.
pub fn compare_files_sha256(first: &Path, second: &Path) -> Result<HashCompareResult, ShelfError> {
    let first_sha256 = compute_file_sha256(first)?;
    let second_sha256 = compute_file_sha256(second)?;
    let identical = first_sha256 == second_sha256;
    Ok(HashCompareResult {
        first_sha256,
        second_sha256,
        identical,
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn computes_known_sha256() {
        let dir = std::env::temp_dir().join(format!("rpanel-hash-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p1 = dir.join("hello.txt");
        let p2 = dir.join("hello_copy.txt");
        let mut f1 = File::create(&p1).unwrap();
        f1.write_all(b"hello world").unwrap();
        let mut f2 = File::create(&p2).unwrap();
        f2.write_all(b"hello world").unwrap();

        let digest = compute_file_sha256(&p1).unwrap();
        assert_eq!(
            digest,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        let cmp = compare_files_sha256(&p1, &p2).unwrap();
        assert!(cmp.identical);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
