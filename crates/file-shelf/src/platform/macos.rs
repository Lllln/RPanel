use std::path::{Path, PathBuf};
use std::process::Command;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypeFileURL, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSString, NSURL};

use crate::ShelfError;

pub fn copy_files_to_clipboard(paths: &[PathBuf]) -> Result<(), ShelfError> {
    let mut urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        Vec::with_capacity(paths.len());
    for path in paths {
        let Some(path_str) = path.to_str() else {
            continue;
        };
        let ns_path = NSString::from_str(path_str);
        let url = NSURL::fileURLWithPath(&ns_path);
        urls.push(ProtocolObject::from_retained(url));
    }
    if urls.is_empty() {
        return Err(ShelfError::EmptySelection);
    }

    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    let objects = NSArray::from_retained_slice(&urls);
    if !pasteboard.writeObjects(&objects) {
        return Err(ShelfError::Platform(
            "NSPasteboard::writeObjects returned false".to_string(),
        ));
    }
    Ok(())
}

pub fn reveal_in_file_manager(path: &Path) -> Result<(), ShelfError> {
    Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| ShelfError::Platform(format!("Failed to reveal in Finder: {err}")))
}

pub fn is_external_file_drag_active() -> bool {
    let drag_pb = unsafe { NSPasteboard::pasteboardWithName(NSPasteboardNameDrag) };
    let desired = unsafe { NSArray::from_slice(&[NSPasteboardTypeFileURL]) };
    drag_pb.availableTypeFromArray(&desired).is_some()
}
