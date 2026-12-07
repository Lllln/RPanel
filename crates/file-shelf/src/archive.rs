use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, Timelike};
use crc32fast::Hasher as Crc32Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use walkdir::WalkDir;

use crate::ShelfError;
use crate::model::ShelfItem;

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;

const FLAG_UTF8: u16 = 0x0800;
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;
const ZIP64_THRESHOLD_U32: u64 = 0xFFFF_FFFF;
const ZIP64_PREEMPTIVE_THRESHOLD: u64 = 0xFFFF_0000;
const VERSION_MADE_BY_UNIX: u16 = 3 << 8;

/// Live progress snapshot emitted while streaming files into a `.zip` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackProgress {
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current_name: String,
}

impl PackProgress {
    pub fn fraction(&self) -> f32 {
        if self.bytes_total > 0 {
            (self.bytes_done as f64 / self.bytes_total as f64).clamp(0.0, 1.0) as f32
        } else if self.files_total > 0 {
            (self.files_done as f64 / self.files_total as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
}

/// Completed `.zip` archive metadata returned after packing finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackResult {
    pub archive_path: PathBuf,
    pub entry_count: usize,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
}

/// Pick a sensible default `.zip` filename for a set of staged shelf items.
pub fn default_archive_name(items: &[ShelfItem]) -> String {
    let valid: Vec<&ShelfItem> = items.iter().filter(|i| i.exists).collect();
    if valid.len() == 1 {
        let only = valid[0];
        let base = if only.is_dir {
            only.name.as_str()
        } else {
            only.path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(only.name.as_str())
        };
        return format!("{base}.zip");
    }
    let stamp = Local::now().format("%Y%m%d_%H%M%S");
    format!("RPanel_{stamp}.zip")
}

#[derive(Debug)]
struct PlannedEntry {
    zip_name: String,
    source_path: Option<PathBuf>,
    is_dir: bool,
    size_bytes: u64,
    mtime: SystemTime,
    unix_mode: u32,
}

#[derive(Debug)]
struct CentralDirEntry {
    name_bytes: Vec<u8>,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    external_attrs: u32,
    needs_zip64: bool,
}

/// Stream-pack a slice of [`ShelfItem`] paths into `output_zip`.
///
/// - Preserves UTF-8 filenames (`0x0800` flag) for seamless macOS <-> Windows interoperability.
/// - Disambiguates duplicate top-level filenames from different folders (`name (2).ext`).
/// - Skips OS junk files (`.DS_Store`, `Thumbs.db`, `desktop.ini`, `__MACOSX`).
/// - Does not follow symlinks while walking directories (prevents symlink cycles).
/// - Uses `Stored` (no re-compression) for already-compressed formats (`.zip`, `.jpg`, `.mp4`, etc.).
/// - Deletes partial output automatically on cancellation or error.
pub fn pack_items_to_zip<F>(
    items: &[ShelfItem],
    output_zip: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PackResult, ShelfError>
where
    F: FnMut(PackProgress),
{
    let sources: Vec<PathBuf> = items
        .iter()
        .filter(|i| i.exists)
        .map(|i| i.path.clone())
        .collect();
    if sources.is_empty() {
        return Err(ShelfError::EmptySelection);
    }

    let entries = collect_entries(&sources, cancel)?;
    if entries.is_empty() {
        return Err(ShelfError::EmptySelection);
    }

    if let Some(parent) = output_zip.parent() {
        fs::create_dir_all(parent)?;
    }

    let result = write_zip_file(&entries, output_zip, cancel, &mut on_progress);
    if result.is_err() {
        let _ = fs::remove_file(output_zip);
    }
    result
}

fn collect_entries(
    sources: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Vec<PlannedEntry>, ShelfError> {
    let mut used_top_names: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    for source in sources {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShelfError::Cancelled);
        }
        let meta = fs::metadata(source)
            .map_err(|_| ShelfError::MissingSource(source.to_string_lossy().into_owned()))?;
        let raw_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("item");

        if meta.is_dir() {
            let root_name = disambiguate_name(raw_name, true, &mut used_top_names);
            let root_mtime = meta.modified().unwrap_or_else(|_| SystemTime::now());
            entries.push(PlannedEntry {
                zip_name: format!("{root_name}/"),
                source_path: None,
                is_dir: true,
                size_bytes: 0,
                mtime: root_mtime,
                unix_mode: unix_mode_from_metadata(&meta, true),
            });

            for walk_res in WalkDir::new(source).follow_links(false).into_iter().skip(1) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(ShelfError::Cancelled);
                }
                let Ok(entry) = walk_res else {
                    continue;
                };
                if is_junk_path(entry.path()) {
                    continue;
                }
                if entry.path_is_symlink() {
                    continue;
                }
                let Ok(rel) = entry.path().strip_prefix(source) else {
                    continue;
                };
                let rel_slash = path_to_zip_slashes(rel);
                if rel_slash.is_empty() {
                    continue;
                }
                let Ok(emeta) = entry.metadata() else {
                    continue;
                };
                let mtime = emeta.modified().unwrap_or_else(|_| SystemTime::now());
                if emeta.is_dir() {
                    entries.push(PlannedEntry {
                        zip_name: format!("{root_name}/{rel_slash}/"),
                        source_path: None,
                        is_dir: true,
                        size_bytes: 0,
                        mtime,
                        unix_mode: unix_mode_from_metadata(&emeta, true),
                    });
                } else if emeta.is_file() {
                    entries.push(PlannedEntry {
                        zip_name: format!("{root_name}/{rel_slash}"),
                        source_path: Some(entry.path().to_path_buf()),
                        is_dir: false,
                        size_bytes: emeta.len(),
                        mtime,
                        unix_mode: unix_mode_from_metadata(&emeta, false),
                    });
                }
            }
        } else if meta.is_file() {
            if is_junk_path(source) {
                continue;
            }
            let unique_name = disambiguate_name(raw_name, false, &mut used_top_names);
            let mtime = meta.modified().unwrap_or_else(|_| SystemTime::now());
            entries.push(PlannedEntry {
                zip_name: unique_name,
                source_path: Some(source.clone()),
                is_dir: false,
                size_bytes: meta.len(),
                mtime,
                unix_mode: unix_mode_from_metadata(&meta, false),
            });
        }
    }

    Ok(entries)
}

fn write_zip_file<F>(
    entries: &[PlannedEntry],
    output_zip: &Path,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<PackResult, ShelfError>
where
    F: FnMut(PackProgress),
{
    let files_total = entries.iter().filter(|e| !e.is_dir).count();
    let bytes_total: u64 = entries.iter().map(|e| e.size_bytes).sum();

    let mut out = File::create(output_zip)?;
    let mut cd_entries = Vec::with_capacity(entries.len());
    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    let mut total_uncompressed = 0u64;

    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShelfError::Cancelled);
        }

        let name_bytes = entry.zip_name.as_bytes().to_vec();
        let (dos_time, dos_date) = system_time_to_dos(entry.mtime);
        let local_header_offset = out.stream_position()?;

        let method = if entry.is_dir
            || entry.size_bytes == 0
            || should_store_uncompressed(&entry.zip_name)
        {
            METHOD_STORED
        } else {
            METHOD_DEFLATED
        };

        let reserve_zip64_lfh = entry.size_bytes >= ZIP64_PREEMPTIVE_THRESHOLD;
        let version_needed: u16 = if reserve_zip64_lfh { 45 } else { 20 };
        let lfh_extra_len: u16 = if reserve_zip64_lfh { 20 } else { 0 };

        // Write placeholder Local File Header (patched once CRC & compressed size are known).
        write_local_file_header(
            &mut out,
            version_needed,
            method,
            dos_time,
            dos_date,
            0,
            0,
            0,
            &name_bytes,
            reserve_zip64_lfh,
        )?;

        let data_start = out.stream_position()?;
        let (crc32, uncompressed_size, compressed_size) = if entry.is_dir {
            (0u32, 0u64, 0u64)
        } else {
            let source_path = entry
                .source_path
                .as_ref()
                .ok_or(ShelfError::EmptySelection)?;
            let mut src = File::open(source_path)?;
            let mut crc = Crc32Hasher::new();
            let mut buf = [0u8; 64 * 1024];
            let mut written_uncompressed = 0u64;

            if method == METHOD_STORED {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(ShelfError::Cancelled);
                    }
                    let n = src.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    crc.update(&buf[..n]);
                    out.write_all(&buf[..n])?;
                    written_uncompressed += n as u64;
                    bytes_done += n as u64;
                    on_progress(PackProgress {
                        files_done,
                        files_total,
                        bytes_done,
                        bytes_total,
                        current_name: entry.zip_name.clone(),
                    });
                }
            } else {
                let mut encoder = DeflateEncoder::new(&mut out, Compression::default());
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(ShelfError::Cancelled);
                    }
                    let n = src.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    crc.update(&buf[..n]);
                    encoder.write_all(&buf[..n])?;
                    written_uncompressed += n as u64;
                    bytes_done += n as u64;
                    on_progress(PackProgress {
                        files_done,
                        files_total,
                        bytes_done,
                        bytes_total,
                        current_name: entry.zip_name.clone(),
                    });
                }
                encoder.finish()?;
            }

            let data_end = out.stream_position()?;
            let comp_len = data_end.saturating_sub(data_start);
            files_done += 1;
            on_progress(PackProgress {
                files_done,
                files_total,
                bytes_done,
                bytes_total,
                current_name: entry.zip_name.clone(),
            });
            (crc.finalize(), written_uncompressed, comp_len)
        };

        let after_data = out.stream_position()?;
        out.seek(SeekFrom::Start(local_header_offset))?;
        write_local_file_header(
            &mut out,
            version_needed,
            method,
            dos_time,
            dos_date,
            crc32,
            compressed_size,
            uncompressed_size,
            &name_bytes,
            lfh_extra_len > 0,
        )?;
        out.seek(SeekFrom::Start(after_data))?;

        total_uncompressed += uncompressed_size;
        let external_attrs = (entry.unix_mode << 16) | if entry.is_dir { 0x10 } else { 0 };
        let needs_zip64 = reserve_zip64_lfh
            || uncompressed_size >= ZIP64_THRESHOLD_U32
            || compressed_size >= ZIP64_THRESHOLD_U32
            || local_header_offset >= ZIP64_THRESHOLD_U32;

        cd_entries.push(CentralDirEntry {
            name_bytes,
            method,
            dos_time,
            dos_date,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
            external_attrs,
            needs_zip64,
        });
    }

    let cd_offset = out.stream_position()?;
    for cd in &cd_entries {
        write_central_dir_header(&mut out, cd)?;
    }
    let cd_end = out.stream_position()?;
    let cd_size = cd_end.saturating_sub(cd_offset);

    let total_entries = cd_entries.len() as u64;
    let needs_zip64_eocd = total_entries >= 0xFFFF
        || cd_size >= ZIP64_THRESHOLD_U32
        || cd_offset >= ZIP64_THRESHOLD_U32;

    if needs_zip64_eocd {
        let zip64_eocd_offset = out.stream_position()?;
        // ZIP64 End of Central Directory Record (56 bytes total; size field is remaining 44 bytes)
        write_u32(&mut out, ZIP64_EOCD_SIG)?;
        write_u64(&mut out, 44)?;
        write_u16(&mut out, VERSION_MADE_BY_UNIX | 45)?;
        write_u16(&mut out, 45)?;
        write_u32(&mut out, 0)?;
        write_u32(&mut out, 0)?;
        write_u64(&mut out, total_entries)?;
        write_u64(&mut out, total_entries)?;
        write_u64(&mut out, cd_size)?;
        write_u64(&mut out, cd_offset)?;

        // ZIP64 End of Central Directory Locator (20 bytes)
        write_u32(&mut out, ZIP64_EOCD_LOCATOR_SIG)?;
        write_u32(&mut out, 0)?;
        write_u64(&mut out, zip64_eocd_offset)?;
        write_u32(&mut out, 1)?;
    }

    // Standard End of Central Directory Record (22 bytes)
    write_u32(&mut out, EOCD_SIG)?;
    write_u16(&mut out, 0)?;
    write_u16(&mut out, 0)?;
    write_u16(&mut out, total_entries.min(0xFFFF) as u16)?;
    write_u16(&mut out, total_entries.min(0xFFFF) as u16)?;
    write_u32(&mut out, cd_size.min(ZIP64_THRESHOLD_U32) as u32)?;
    write_u32(&mut out, cd_offset.min(ZIP64_THRESHOLD_U32) as u32)?;
    write_u16(&mut out, 0)?;

    out.flush()?;
    let compressed_bytes = out.stream_position()?;

    Ok(PackResult {
        archive_path: output_zip.to_path_buf(),
        entry_count: cd_entries.len(),
        uncompressed_bytes: total_uncompressed,
        compressed_bytes,
    })
}

#[allow(clippy::too_many_arguments)]
fn write_local_file_header(
    out: &mut File,
    version_needed: u16,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    name_bytes: &[u8],
    use_zip64_extra: bool,
) -> io::Result<()> {
    let comp_u32 = if use_zip64_extra {
        ZIP64_THRESHOLD_U32 as u32
    } else {
        compressed_size as u32
    };
    let uncomp_u32 = if use_zip64_extra {
        ZIP64_THRESHOLD_U32 as u32
    } else {
        uncompressed_size as u32
    };
    let extra_len: u16 = if use_zip64_extra { 20 } else { 0 };

    write_u32(out, LOCAL_FILE_HEADER_SIG)?;
    write_u16(out, version_needed)?;
    write_u16(out, FLAG_UTF8)?;
    write_u16(out, method)?;
    write_u16(out, dos_time)?;
    write_u16(out, dos_date)?;
    write_u32(out, crc32)?;
    write_u32(out, comp_u32)?;
    write_u32(out, uncomp_u32)?;
    write_u16(out, name_bytes.len() as u16)?;
    write_u16(out, extra_len)?;
    out.write_all(name_bytes)?;
    if use_zip64_extra {
        write_u16(out, 0x0001)?;
        write_u16(out, 16)?;
        write_u64(out, uncompressed_size)?;
        write_u64(out, compressed_size)?;
    }
    Ok(())
}

fn write_central_dir_header(out: &mut File, cd: &CentralDirEntry) -> io::Result<()> {
    let mut zip64_fields = Vec::new();
    let uncomp_u32 = if cd.uncompressed_size >= ZIP64_THRESHOLD_U32 {
        zip64_fields.push(cd.uncompressed_size);
        ZIP64_THRESHOLD_U32 as u32
    } else {
        cd.uncompressed_size as u32
    };
    let comp_u32 = if cd.compressed_size >= ZIP64_THRESHOLD_U32 {
        zip64_fields.push(cd.compressed_size);
        ZIP64_THRESHOLD_U32 as u32
    } else {
        cd.compressed_size as u32
    };
    let offset_u32 = if cd.local_header_offset >= ZIP64_THRESHOLD_U32 {
        zip64_fields.push(cd.local_header_offset);
        ZIP64_THRESHOLD_U32 as u32
    } else {
        cd.local_header_offset as u32
    };

    let version_needed: u16 = if cd.needs_zip64 || !zip64_fields.is_empty() {
        45
    } else {
        20
    };
    let extra_data_bytes = (zip64_fields.len() * 8) as u16;
    let extra_len: u16 = if zip64_fields.is_empty() {
        0
    } else {
        4 + extra_data_bytes
    };

    write_u32(out, CENTRAL_DIR_HEADER_SIG)?;
    write_u16(out, VERSION_MADE_BY_UNIX | version_needed)?;
    write_u16(out, version_needed)?;
    write_u16(out, FLAG_UTF8)?;
    write_u16(out, cd.method)?;
    write_u16(out, cd.dos_time)?;
    write_u16(out, cd.dos_date)?;
    write_u32(out, cd.crc32)?;
    write_u32(out, comp_u32)?;
    write_u32(out, uncomp_u32)?;
    write_u16(out, cd.name_bytes.len() as u16)?;
    write_u16(out, extra_len)?;
    write_u16(out, 0)?; // comment length
    write_u16(out, 0)?; // disk number start
    write_u16(out, 0)?; // internal file attributes
    write_u32(out, cd.external_attrs)?;
    write_u32(out, offset_u32)?;
    out.write_all(&cd.name_bytes)?;
    if !zip64_fields.is_empty() {
        write_u16(out, 0x0001)?;
        write_u16(out, extra_data_bytes)?;
        for val in zip64_fields {
            write_u64(out, val)?;
        }
    }
    Ok(())
}

fn write_u16(out: &mut File, v: u16) -> io::Result<()> {
    out.write_all(&v.to_le_bytes())
}

fn write_u32(out: &mut File, v: u32) -> io::Result<()> {
    out.write_all(&v.to_le_bytes())
}

fn write_u64(out: &mut File, v: u64) -> io::Result<()> {
    out.write_all(&v.to_le_bytes())
}

fn system_time_to_dos(mtime: SystemTime) -> (u16, u16) {
    let dt: DateTime<Local> = mtime.into();
    let year = dt.year().clamp(1980, 2107) as u16;
    let month = dt.month().clamp(1, 12) as u16;
    let day = dt.day().clamp(1, 31) as u16;
    let hour = dt.hour().min(23) as u16;
    let minute = dt.minute().min(59) as u16;
    let second = (dt.second().min(59) / 2) as u16;

    let dos_date = ((year - 1980) << 9) | (month << 5) | day;
    let dos_time = (hour << 11) | (minute << 5) | second;
    (dos_time, dos_date)
}

fn disambiguate_name(raw: &str, is_dir: bool, used: &mut HashSet<String>) -> String {
    let key = raw.to_ascii_lowercase();
    if used.insert(key) {
        return raw.to_string();
    }
    let (stem, ext) = if is_dir {
        (raw, "")
    } else if let Some(dot) = raw.rfind('.')
        && dot > 0
    {
        (&raw[..dot], &raw[dot..])
    } else {
        (raw, "")
    };

    let mut idx = 2usize;
    loop {
        let candidate = format!("{stem} ({idx}){ext}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
        idx += 1;
    }
}

fn is_junk_path(path: &Path) -> bool {
    path.components().any(|comp| {
        let s = comp.as_os_str().to_string_lossy();
        matches!(
            s.as_ref(),
            ".DS_Store" | "Thumbs.db" | "desktop.ini" | "__MACOSX"
        )
    })
}

fn should_store_uncompressed(name: &str) -> bool {
    let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip"
            | "7z"
            | "rar"
            | "gz"
            | "bz2"
            | "xz"
            | "zst"
            | "tgz"
            | "mp4"
            | "mov"
            | "mkv"
            | "avi"
            | "webm"
            | "mp3"
            | "aac"
            | "flac"
            | "ogg"
            | "m4a"
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "heic"
            | "avif"
            | "pdf"
            | "dmg"
            | "pkg"
            | "apk"
            | "ipa"
            | "woff2"
            | "jar"
            | "whl"
            | "docx"
            | "xlsx"
            | "pptx"
    )
}

fn path_to_zip_slashes(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(unix)]
fn unix_mode_from_metadata(meta: &fs::Metadata, is_dir: bool) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    let perms = meta.permissions().mode() & 0o777;
    if is_dir {
        0o040_000 | if perms == 0 { 0o755 } else { perms }
    } else {
        0o100_000 | if perms == 0 { 0o644 } else { perms }
    }
}

#[cfg(not(unix))]
fn unix_mode_from_metadata(_meta: &fs::Metadata, is_dir: bool) -> u32 {
    if is_dir { 0o040_755 } else { 0o100_644 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn packs_cross_directory_unicode_and_skips_junk_valid_zip() {
        let base = std::env::temp_dir().join(format!("rpanel-zip-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir_a = base.join("dir_a");
        let dir_b = base.join("dir_b");
        let sub_dir = base.join("项目文档");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::create_dir_all(sub_dir.join("nested")).unwrap();

        let file_a = dir_a.join("config.json");
        let file_b = dir_b.join("config.json");
        let junk = sub_dir.join(".DS_Store");
        let note = sub_dir.join("nested").join("说明.txt");
        let jpg = dir_a.join("photo.jpg");

        fs::write(&file_a, r#"{"env":"dev","repeat":"aaaaaaaaaaaaaa"}"#).unwrap();
        fs::write(&file_b, r#"{"env":"prod"}"#).unwrap();
        fs::write(&junk, b"junk").unwrap();
        fs::write(&note, "你好 RPanel 暂存区！").unwrap();
        fs::write(&jpg, [0xFFu8, 0xD8, 0xFF, 0xE0, 0x00, 0x10]).unwrap();

        let items = vec![
            ShelfItem::from_path(file_a),
            ShelfItem::from_path(file_b),
            ShelfItem::from_path(sub_dir),
            ShelfItem::from_path(jpg),
        ];

        let out_zip = base.join("out.zip");
        let cancel = AtomicBool::new(false);
        let mut last_progress = None;
        let res = pack_items_to_zip(&items, &out_zip, &cancel, |p| {
            last_progress = Some(p);
        })
        .expect("pack zip should succeed");

        assert!(res.archive_path.exists());
        assert!(res.compressed_bytes > 0);
        assert!(last_progress.is_some());

        // Verify ZIP integrity and contents using Python's standard zipfile module when available.
        let py = Command::new("python3")
            .arg("-c")
            .arg(
                r#"
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], 'r') as zf:
    bad = zf.testzip()
    assert bad is None, f"corrupt entry: {bad}"
    names = set(zf.namelist())
    assert 'config.json' in names, names
    assert 'config (2).json' in names, names
    assert 'photo.jpg' in names, names
    assert '项目文档/nested/说明.txt' in names, names
    assert all('.DS_Store' not in n for n in names), names
    assert zf.read('项目文档/nested/说明.txt').decode('utf-8') == '你好 RPanel 暂存区！'
    assert zf.getinfo('photo.jpg').compress_type == zipfile.ZIP_STORED
    assert zf.getinfo('config.json').compress_type == zipfile.ZIP_DEFLATED
"#,
            )
            .arg(&out_zip)
            .output();

        if let Ok(output) = py {
            assert!(
                output.status.success(),
                "python zipfile verification failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cancels_cleanly_and_removes_partial_archive() {
        let base = std::env::temp_dir().join(format!("rpanel-zip-cancel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let file = base.join("a.txt");
        fs::write(&file, "hello").unwrap();

        let items = vec![ShelfItem::from_path(file)];
        let out_zip = base.join("cancelled.zip");
        let cancel = AtomicBool::new(true);

        let err = pack_items_to_zip(&items, &out_zip, &cancel, |_| {}).unwrap_err();
        assert!(matches!(err, ShelfError::Cancelled));
        assert!(!out_zip.exists());

        let _ = fs::remove_dir_all(&base);
    }
}
