//! Cross-platform file staging shelf engine: item inspection, contextual smart actions,
//! streaming UTF-8 ZIP archiving, SHA-256 hashing, temporary artifact management, and native OS
//! file clipboard / reveal / drag-out bridges.

pub mod archive;
pub mod context;
pub mod hash;
pub mod model;
pub mod platform;
pub mod temp_store;

use thiserror::Error;

pub use archive::{PackProgress, PackResult, default_archive_name, pack_items_to_zip};
pub use context::{ShelfContextAction, ShelfSmartSuggestion, analyze_context};
pub use hash::{HashCompareResult, compare_files_sha256, compute_file_sha256};
pub use model::{
    ShelfItem, ShelfItemKind, format_byte_size, format_paths_for_clipboard, is_text_like_path,
};
pub use temp_store::{ShelfTempStore, cleanup_stale_archives};

#[derive(Debug, Error)]
pub enum ShelfError {
    #[error("No valid files available for this operation")]
    EmptySelection,
    #[error("Source path no longer exists: {0}")]
    MissingSource(String),
    #[error("Archive packing was cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Platform operation failed: {0}")]
    Platform(String),
}
