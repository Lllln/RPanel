use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Coarse file category used for badges and contextual action suggestions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfItemKind {
    Directory,
    TextOrData,
    Image,
    Archive,
    BinaryOrOther,
}

/// A staged file or folder reference held in the shelf (stores path reference, never copies bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub path: PathBuf,
    pub name: String,
    pub kind: ShelfItemKind,
    pub is_dir: bool,
    /// File byte size for regular files (`None` for directories until scanned).
    pub size_bytes: Option<u64>,
    pub exists: bool,
}

impl ShelfItem {
    /// Inspect an on-disk path and build a [`ShelfItem`].
    pub fn from_path(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| path.to_string_lossy().into_owned());

        match fs::metadata(&path) {
            Ok(meta) => {
                let is_dir = meta.is_dir();
                let kind = if is_dir {
                    ShelfItemKind::Directory
                } else {
                    classify_file_path(&path)
                };
                let size_bytes = if is_dir { None } else { Some(meta.len()) };
                Self {
                    path,
                    name,
                    kind,
                    is_dir,
                    size_bytes,
                    exists: true,
                }
            }
            Err(_) => Self {
                kind: classify_file_path(&path),
                path,
                name,
                is_dir: false,
                size_bytes: None,
                exists: false,
            },
        }
    }

    /// Re-check on-disk existence and file size without mutating path identity.
    pub fn refresh(&mut self) {
        let refreshed = Self::from_path(self.path.clone());
        self.kind = refreshed.kind;
        self.is_dir = refreshed.is_dir;
        self.size_bytes = refreshed.size_bytes;
        self.exists = refreshed.exists;
    }

    /// Short parent directory label for disambiguating cross-directory files.
    pub fn parent_label(&self) -> Option<String> {
        let parent = self.path.parent()?;
        parent
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                let raw = parent.to_string_lossy();
                if raw.is_empty() {
                    None
                } else {
                    Some(raw.into_owned())
                }
            })
    }

    /// Short uppercase badge label (e.g. `DIR`, `JSON`, `ZIP`, `PNG`, `FILE`).
    pub fn badge_label(&self) -> String {
        if self.is_dir {
            return "DIR".to_string();
        }
        if let Some(ext) = self.path.extension().and_then(|e| e.to_str()) {
            let clean: String = ext.chars().take(4).collect();
            if !clean.is_empty() {
                return clean.to_ascii_uppercase();
            }
        }
        if self.name.starts_with(".env") {
            return "ENV".to_string();
        }
        "FILE".to_string()
    }
}

/// Merge new paths into an existing shelf item list, preserving order and skipping duplicates.
pub fn merge_paths(items: &mut Vec<ShelfItem>, incoming: impl IntoIterator<Item = PathBuf>) -> usize {
    let mut seen: HashSet<PathBuf> = items.iter().map(|item| item.path.clone()).collect();
    let mut added = 0;
    for path in incoming {
        if seen.insert(path.clone()) {
            items.push(ShelfItem::from_path(path));
            added += 1;
        }
    }
    added
}

/// Format a list of paths as newline-separated strings ready for clipboard paste.
pub fn format_paths_for_clipboard(items: &[ShelfItem]) -> String {
    items
        .iter()
        .map(|item| item.path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Classify a non-directory path by extension or well-known dotfile name.
pub fn classify_file_path(path: &Path) -> ShelfItemKind {
    if is_text_like_path(path) {
        return ShelfItemKind::TextOrData;
    }
    let ext = normalized_extension(path);
    match ext.as_deref() {
        Some(
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "heic"
            | "avif" | "svg",
        ) => ShelfItemKind::Image,
        Some("zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "dmg") => {
            ShelfItemKind::Archive
        }
        _ => ShelfItemKind::BinaryOrOther,
    }
}

/// Returns `true` when the path looks like a developer/text/structured-data file that can be
/// inspected meaningfully in RPanel's floating JSON/text editor.
pub fn is_text_like_path(path: &Path) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_ascii_lowercase();
        if lower == ".env"
            || lower.starts_with(".env.")
            || matches!(
                lower.as_str(),
                "dockerfile"
                    | "makefile"
                    | "cargo.lock"
                    | ".gitignore"
                    | ".npmrc"
                    | ".editorconfig"
            )
        {
            return true;
        }
    }

    matches!(
        normalized_extension(path).as_deref(),
        Some(
            "json"
                | "json5"
                | "jsonc"
                | "jsonl"
                | "ndjson"
                | "csv"
                | "tsv"
                | "env"
                | "ini"
                | "cfg"
                | "conf"
                | "properties"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "txt"
                | "log"
                | "md"
                | "markdown"
                | "http"
                | "sql"
                | "rs"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "py"
                | "go"
                | "sh"
                | "zsh"
                | "bash"
                | "ps1"
                | "css"
                | "html"
        )
    )
}

/// Human-friendly byte formatter (e.g. `840 B`, `12.4 KB`, `3.2 MB`).
pub fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.1} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn normalized_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_developer_text_files() {
        assert!(is_text_like_path(Path::new("/tmp/payload.json")));
        assert!(is_text_like_path(Path::new("/tmp/data.CSV")));
        assert!(is_text_like_path(Path::new("/tmp/.env.production")));
        assert!(!is_text_like_path(Path::new("/tmp/photo.png")));
        assert!(!is_text_like_path(Path::new("/tmp/release.dmg")));
    }

    #[test]
    fn merges_paths_without_duplicates() {
        let mut items = Vec::new();
        let added1 = merge_paths(
            &mut items,
            [PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b.txt")],
        );
        let added2 = merge_paths(
            &mut items,
            [PathBuf::from("/tmp/b.txt"), PathBuf::from("/tmp/c.txt")],
        );
        assert_eq!(added1, 2);
        assert_eq!(added2, 1);
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn formats_byte_sizes_cleanly() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KB");
        assert_eq!(format_byte_size(5 * 1024 * 1024), "5.0 MB");
    }
}
