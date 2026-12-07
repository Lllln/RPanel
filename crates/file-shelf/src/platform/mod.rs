#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

use crate::ShelfError;

/// Write one or more local file paths to the OS file clipboard (`⌘V` / `Ctrl+V` in Finder/Explorer/IM).
pub fn copy_files_to_clipboard(paths: &[PathBuf]) -> Result<(), ShelfError> {
    if paths.is_empty() {
        return Err(ShelfError::EmptySelection);
    }

    #[cfg(target_os = "macos")]
    {
        macos::copy_files_to_clipboard(paths)
    }

    #[cfg(windows)]
    {
        windows::copy_files_to_clipboard(paths)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = paths;
        Err(ShelfError::Platform(
            "File clipboard is unsupported on this OS".to_string(),
        ))
    }
}

/// Reveal `path` in Finder (macOS) or Explorer (Windows).
pub fn reveal_in_file_manager(path: &Path) -> Result<(), ShelfError> {
    if !path.exists() {
        return Err(ShelfError::MissingSource(
            path.to_string_lossy().into_owned(),
        ));
    }

    #[cfg(target_os = "macos")]
    {
        macos::reveal_in_file_manager(path)
    }

    #[cfg(windows)]
    {
        windows::reveal_in_file_manager(path)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = path;
        Err(ShelfError::Platform(
            "Reveal in file manager is unsupported on this OS".to_string(),
        ))
    }
}

/// Returns `true` when GPUI's built-in `external_drag_payload` already implements native file
/// drag-out on the current platform (macOS `gpui-pre-macos`).
pub const fn uses_gpui_native_external_drag() -> bool {
    cfg!(target_os = "macos")
}

/// Start a native OS outbound file drag session directly (used on Windows where GPUI does not yet
/// implement `PlatformWindow::start_external_drag`).
pub fn start_native_file_drag(paths: &[PathBuf]) -> Result<bool, ShelfError> {
    if paths.is_empty() {
        return Err(ShelfError::EmptySelection);
    }

    #[cfg(windows)]
    {
        windows::start_native_file_drag(paths)
    }

    #[cfg(not(windows))]
    {
        let _ = paths;
        Ok(false)
    }
}

/// Best-effort check for whether an external file drag is currently active on the OS drag
/// pasteboard.
/// - On macOS, inspects `NSPasteboardNameDrag` for `NSPasteboardTypeFileURL`.
/// - On Windows, returns `true` (cross-process OLE drag inspection is not exposed publicly;
///   edge-dwell + auto-dismiss when nothing is dropped prevents false positives).
pub fn is_external_file_drag_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::is_external_file_drag_active()
    }

    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}
