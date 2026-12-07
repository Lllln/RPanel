use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::ShelfError;

const TEMP_DIR_NAME: &str = "rpanel-shelf";
const DEFAULT_STALE_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Manages temporary archives produced by the shelf under the OS temp directory.
#[derive(Debug, Clone)]
pub struct ShelfTempStore {
    root: PathBuf,
}

impl Default for ShelfTempStore {
    fn default() -> Self {
        Self::new(std::env::temp_dir().join(TEMP_DIR_NAME))
    }
}

impl ShelfTempStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Ensure the temp directory exists and allocate a non-colliding output path for `file_name`.
    pub fn allocate_archive_path(&self, file_name: &str) -> Result<PathBuf, ShelfError> {
        fs::create_dir_all(&self.root)?;
        let clean = sanitize_file_name(file_name);
        let (stem, ext) = split_zip_name(&clean);
        let mut candidate = self.root.join(format!("{stem}{ext}"));
        let mut idx = 2usize;
        while candidate.exists() {
            candidate = self.root.join(format!("{stem} ({idx}){ext}"));
            idx += 1;
        }
        Ok(candidate)
    }

    /// Remove archives older than `max_age` (ignores individual deletion failures).
    pub fn cleanup_stale(&self, max_age: Duration) -> usize {
        self.cleanup_stale_except(max_age, None)
    }

    /// Remove archives older than `max_age`, optionally preserving `keep_path`.
    pub fn cleanup_stale_except(&self, max_age: Duration, keep_path: Option<&Path>) -> usize {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return 0;
        };
        let now = SystemTime::now();
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if keep_path.is_some_and(|keep| keep == path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(now);
            let age = now.duration_since(modified).unwrap_or_default();
            if age >= max_age && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

/// Clean up stale archives older than 24 hours from the default shelf temp directory.
pub fn cleanup_stale_archives() -> usize {
    ShelfTempStore::default().cleanup_stale(DEFAULT_STALE_AGE)
}

fn sanitize_file_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let cleaned: String = trimmed
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if cleaned.is_empty() {
        "Archive.zip".to_string()
    } else if cleaned.to_ascii_lowercase().ends_with(".zip") {
        cleaned
    } else {
        format!("{cleaned}.zip")
    }
}

fn split_zip_name(file_name: &str) -> (&str, &str) {
    if file_name.len() > 4 && file_name[file_name.len() - 4..].eq_ignore_ascii_case(".zip") {
        (&file_name[..file_name.len() - 4], ".zip")
    } else {
        (file_name, ".zip")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_unique_sanitized_archive_paths() {
        let dir = std::env::temp_dir().join(format!("rpanel-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = ShelfTempStore::new(dir.clone());

        let first = store.allocate_archive_path("my:pack/test").unwrap();
        assert_eq!(first.file_name().unwrap(), "my_pack_test.zip");
        fs::write(&first, b"pk").unwrap();

        let second = store.allocate_archive_path("my:pack/test.zip").unwrap();
        assert_eq!(second.file_name().unwrap(), "my_pack_test (2).zip");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_stale_except_preserves_active_archive() {
        let dir = std::env::temp_dir().join(format!("rpanel-cleanup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = ShelfTempStore::new(dir.clone());

        let keep = store.allocate_archive_path("keep.zip").unwrap();
        let drop_me = store.allocate_archive_path("drop.zip").unwrap();
        fs::write(&keep, b"pk").unwrap();
        fs::write(&drop_me, b"pk").unwrap();

        let removed = store.cleanup_stale_except(Duration::ZERO, Some(&keep));
        assert_eq!(removed, 1);
        assert!(keep.exists());
        assert!(!drop_me.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
