use std::path::PathBuf;

use crate::model::{ShelfItem, ShelfItemKind};

/// Maximum file size eligible for direct opening in RPanel's floating text/JSON editor (4 MiB).
pub const MAX_EDITOR_OPEN_BYTES: u64 = 4 * 1024 * 1024;

/// Context-aware action surfaced dynamically in the shelf based on the staged items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShelfContextAction {
    PackZip,
    OpenInEditor(PathBuf),
    CompareInEditors(PathBuf, PathBuf),
    CopySha256(PathBuf),
    CompareHash(PathBuf, PathBuf),
}

/// Primary + optional secondary smart action suggestion for the current shelf contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfSmartSuggestion {
    pub primary: ShelfContextAction,
    pub secondary: Option<ShelfContextAction>,
    pub summary_hint: String,
}

/// Analyze the staged items and return the most relevant primary and secondary contextual actions.
pub fn analyze_context(items: &[ShelfItem]) -> Option<ShelfSmartSuggestion> {
    let valid: Vec<&ShelfItem> = items.iter().filter(|item| item.exists).collect();
    if valid.is_empty() {
        return None;
    }

    if valid.len() == 1 {
        let only = valid[0];
        if only.is_dir {
            return Some(ShelfSmartSuggestion {
                primary: ShelfContextAction::PackZip,
                secondary: None,
                summary_hint: "文件夹 · 建议打包为 ZIP".to_string(),
            });
        }
        if is_editor_eligible(only) {
            return Some(ShelfSmartSuggestion {
                primary: ShelfContextAction::OpenInEditor(only.path.clone()),
                secondary: Some(ShelfContextAction::PackZip),
                summary_hint: "文本/数据文件 · 可在编辑器中格式化查看".to_string(),
            });
        }
        return Some(ShelfSmartSuggestion {
            primary: ShelfContextAction::CopySha256(only.path.clone()),
            secondary: Some(ShelfContextAction::PackZip),
            summary_hint: "单文件 · 可校验 SHA256 或打包 ZIP".to_string(),
        });
    }

    if valid.len() == 2 {
        let first = valid[0];
        let second = valid[1];
        if is_editor_eligible(first) && is_editor_eligible(second) {
            return Some(ShelfSmartSuggestion {
                primary: ShelfContextAction::CompareInEditors(
                    first.path.clone(),
                    second.path.clone(),
                ),
                secondary: Some(ShelfContextAction::PackZip),
                summary_hint: "2 个文本/数据文件 · 可并排对比或打包 ZIP".to_string(),
            });
        }
        if !first.is_dir && !second.is_dir {
            return Some(ShelfSmartSuggestion {
                primary: ShelfContextAction::PackZip,
                secondary: Some(ShelfContextAction::CompareHash(
                    first.path.clone(),
                    second.path.clone(),
                )),
                summary_hint: "2 个文件 · 可一键打包或比对 SHA256".to_string(),
            });
        }
    }

    let dir_count = valid.iter().filter(|i| i.is_dir).count();
    let file_count = valid.len() - dir_count;
    let summary_hint = match (file_count, dir_count) {
        (f, 0) => format!("{f} 个文件 · 一键打包为一个 ZIP"),
        (0, d) => format!("{d} 个文件夹 · 一键打包为一个 ZIP"),
        (f, d) => format!("{f} 个文件 + {d} 个文件夹 · 跨目录打包 ZIP"),
    };

    Some(ShelfSmartSuggestion {
        primary: ShelfContextAction::PackZip,
        secondary: None,
        summary_hint,
    })
}

fn is_editor_eligible(item: &ShelfItem) -> bool {
    !item.is_dir
        && item.kind == ShelfItemKind::TextOrData
        && item.size_bytes.unwrap_or(0) <= MAX_EDITOR_OPEN_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_item(path: &str, kind: ShelfItemKind, is_dir: bool, size: Option<u64>) -> ShelfItem {
        ShelfItem {
            path: PathBuf::from(path),
            name: PathBuf::from(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            kind,
            is_dir,
            size_bytes: size,
            exists: true,
        }
    }

    #[test]
    fn single_json_suggests_open_in_editor() {
        let items = vec![mock_item(
            "/a/config.json",
            ShelfItemKind::TextOrData,
            false,
            Some(512),
        )];
        let suggestion = analyze_context(&items).expect("suggestion");
        assert_eq!(
            suggestion.primary,
            ShelfContextAction::OpenInEditor(PathBuf::from("/a/config.json"))
        );
        assert_eq!(suggestion.secondary, Some(ShelfContextAction::PackZip));
    }

    #[test]
    fn two_text_files_suggest_compare() {
        let items = vec![
            mock_item("/a/v1.json", ShelfItemKind::TextOrData, false, Some(200)),
            mock_item("/b/v2.json", ShelfItemKind::TextOrData, false, Some(240)),
        ];
        let suggestion = analyze_context(&items).expect("suggestion");
        assert_eq!(
            suggestion.primary,
            ShelfContextAction::CompareInEditors(
                PathBuf::from("/a/v1.json"),
                PathBuf::from("/b/v2.json")
            )
        );
    }

    #[test]
    fn single_binary_suggests_sha256_and_zip() {
        let items = vec![mock_item(
            "/a/app.dmg",
            ShelfItemKind::Archive,
            false,
            Some(1024),
        )];
        let suggestion = analyze_context(&items).expect("suggestion");
        assert_eq!(
            suggestion.primary,
            ShelfContextAction::CopySha256(PathBuf::from("/a/app.dmg"))
        );
        assert_eq!(suggestion.secondary, Some(ShelfContextAction::PackZip));
    }

    #[test]
    fn multi_mixed_items_suggest_pack_zip() {
        let items = vec![
            mock_item("/a/logs", ShelfItemKind::Directory, true, None),
            mock_item("/b/readme.md", ShelfItemKind::TextOrData, false, Some(100)),
            mock_item("/c/pic.png", ShelfItemKind::Image, false, Some(4096)),
        ];
        let suggestion = analyze_context(&items).expect("suggestion");
        assert_eq!(suggestion.primary, ShelfContextAction::PackZip);
    }
}
