//! `zip.ts`: a `.livliv` package (the model's folder as a ZIP) read without a library — the central
//! directory, stored and deflated entries. Only what a package may hold: no encryption, no ZIP64, no
//! path outside the package.

use std::collections::HashMap;

/// `ZIP_LIMITS.entries`: how many entries a package may hold.
pub const ENTRIES: usize = 2048;
/// `ZIP_LIMITS.bytes`: how large all its files may be in all.
pub const BYTES: u64 = 256 * 1024 * 1024;
/// `ZIP_LIMITS.modelJson`: how large `model.json` may be.
pub const MODEL_JSON: usize = crate::model::JSON_BYTES;
/// `ZIP_LIMITS.keyforms`: how large `keyforms.json` may be.
pub const KEYFORMS: usize = 8 * 1024 * 1024;

/// `isZip`: whether these bytes begin a ZIP (a local file header, or the end record of an empty one).
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == 0x50
        && bytes[1] == 0x4b
        && ((bytes[2] == 3 && bytes[3] == 4) || (bytes[2] == 5 && bytes[3] == 6))
}

/// `leavesPackage`: a path that would leave its package — absolute, on a drive, or with a `.` or `..`
/// segment (`/` as the separator).
pub fn leaves_package(path: &str) -> bool {
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path.as_bytes().get(1) == Some(&b':');
    path.starts_with('/') || drive || path.split('/').any(|segment| segment == ".." || segment == ".")
}

/// `packageModelJson`: the package's own `model.json` among its files' paths — the shallowest, the
/// shortest path that is `model.json` or ends in `/model.json`.
pub fn package_model_json<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<&'a str> = None;
    for path in paths {
        let is_model = path == "model.json" || path.ends_with("/model.json");
        if is_model && best.is_none_or(|best| path.len() < best.len()) {
            best = Some(path);
        }
    }
    best
}

/// `unzip`: the package's files by path (no folders, no `__MACOSX` / `._` / `.DS_Store` litter).
/// Throws on what it cannot or must not read.
pub fn unzip(zip: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let Some((count, cd_size, cd_off)) = end_record(zip)? else {
        return Err("this is not a ZIP (no end record)".to_string());
    };
    if count == 0xffff || cd_size == 0xffffffff || cd_off == 0xffffffff {
        return Err("ZIP64 packages are not supported".to_string());
    }
    if count as usize > ENTRIES {
        return Err(format!("the package has {count} entries, more than {ENTRIES}"));
    }
    let Some(cd_end) = (cd_off as usize).checked_add(cd_size as usize) else {
        return Err("the package is damaged (central directory)".to_string());
    };
    let Some(cd) = zip.get(cd_off as usize..cd_end) else {
        return Err("the package is damaged (central directory)".to_string());
    };
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total: u64 = 0;
    let mut at = 0usize;
    for _ in 0..count {
        let Some(header) = cd.get(at..) else {
            return Err("the package is damaged (central directory)".to_string());
        };
        if header.len() < 46 || u32::from_le_bytes(header[0..4].try_into().unwrap()) != 0x02014b50 {
            return Err("the package is damaged (central directory)".to_string());
        }
        let flags = u16::from_le_bytes(header[8..10].try_into().unwrap());
        let method = u16::from_le_bytes(header[10..12].try_into().unwrap());
        let csize = u32::from_le_bytes(header[20..24].try_into().unwrap()) as usize;
        let usize_ = u32::from_le_bytes(header[24..28].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(header[28..30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(header[30..32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(header[32..34].try_into().unwrap()) as usize;
        let local = u32::from_le_bytes(header[42..46].try_into().unwrap()) as usize;
        let name = String::from_utf8_lossy(header.get(46..46 + name_len).unwrap_or_default()).replace('\\', "/");
        at += 46 + name_len + extra_len + comment_len;
        let base = name.rsplit('/').next().unwrap_or(&name);
        if name.ends_with('/') || name.starts_with("__MACOSX/") || base.starts_with("._") || base == ".DS_Store" || base == "Thumbs.db" {
            continue;
        }
        if leaves_package(&name) {
            return Err(format!("the package holds a path outside itself: {name}"));
        }
        if flags & 1 != 0 {
            return Err(format!("{name} is encrypted"));
        }
        if out.contains_key(&name) {
            return Err(format!("{name} is in the package twice"));
        }
        let cap = if base == "model.json" {
            MODEL_JSON
        } else if base == "keyforms.json" {
            KEYFORMS
        } else {
            BYTES as usize
        };
        total += usize_ as u64;
        if usize_ > cap || total > BYTES {
            return Err(format!("{name} is too large ({usize_} bytes)"));
        }
        let Some(local_header) = zip.get(local..) else {
            return Err(format!("the package is damaged ({name})"));
        };
        if local_header.len() < 30 || u32::from_le_bytes(local_header[0..4].try_into().unwrap()) != 0x04034b50 {
            return Err(format!("the package is damaged ({name})"));
        }
        let name_len = u16::from_le_bytes(local_header[26..28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(local_header[28..30].try_into().unwrap()) as usize;
        let Some(start) = local
            .checked_add(30)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
        else {
            return Err(format!("the package is damaged ({name} runs past its end)"));
        };
        let Some(end) = start.checked_add(csize) else {
            return Err(format!("the package is damaged ({name} runs past its end)"));
        };
        if end > zip.len() {
            return Err(format!("the package is damaged ({name} runs past its end)"));
        }
        let data = &zip[start..end];
        match method {
            0 => {
                if csize != usize_ {
                    return Err(format!("the package is damaged ({name})"));
                }
                out.insert(name, data.to_vec());
            }
            8 => {
                let bytes = inflate(data, usize_, &name)?;
                out.insert(name, bytes);
            }
            other => return Err(format!("{name} uses ZIP method {other}; a package stores its files or deflates them")),
        };
    }
    Ok(out)
}

/// The end record: the entry count, the directory's size and offset.
fn end_record(zip: &[u8]) -> Result<Option<(u16, u32, u32)>, String> {
    let tail_len = zip.len().min(22 + 0xffff);
    let Some(tail) = zip.get(zip.len() - tail_len..) else {
        return Ok(None);
    };
    let mut end = None;
    for at in (0..=tail.len().saturating_sub(22)).rev() {
        if u32::from_le_bytes(tail[at..at + 4].try_into().unwrap()) == 0x06054b50 {
            end = Some(at);
            break;
        }
    }
    let Some(at) = end else { return Ok(None) };
    let count = u16::from_le_bytes(tail[at + 10..at + 12].try_into().unwrap());
    let size = u32::from_le_bytes(tail[at + 12..at + 16].try_into().unwrap());
    let off = u32::from_le_bytes(tail[at + 16..at + 20].try_into().unwrap());
    Ok(Some((count, size, off)))
}

/// A deflated entry, never past the size its directory gives (a ZIP bomb stops there).
fn inflate(data: &[u8], size: usize, name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut reader = flate2::read::DeflateDecoder::new(data).take(size as u64 + 1);
    let mut out = Vec::new();
    reader.read_to_end(&mut out).map_err(|e| format!("the package is damaged ({name}: {e})"))?;
    if out.len() != size {
        return Err(format!("the package is damaged ({name}: {} bytes, {size} expected)", out.len()));
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stored ZIP of `files`, as a package would be.
    pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, data) in files {
            let local = out.len() as u32;
            let (crc, size) = (0u32, data.len() as u32);
            out.extend_from_slice(&0x04034b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0]);
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            directory.extend_from_slice(&0x02014b50u32.to_le_bytes());
            directory.extend_from_slice(&[20, 0, 20, 0]);
            directory.extend_from_slice(&[0, 0]);
            directory.extend_from_slice(&[0, 0]);
            directory.extend_from_slice(&[0, 0, 0, 0]);
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&(name.len() as u16).to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u32.to_le_bytes());
            directory.extend_from_slice(&local.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = directory.len() as u32;
        out.extend_from_slice(&directory);
        out.extend_from_slice(&0x06054b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn a_package_reads_back_its_files() {
        let zip = zip_of(&[("model.json", b"{}"), ("textures/a.webp", b"abc")]);
        assert!(is_zip(&zip));
        let files = unzip(&zip).expect("the package");
        assert_eq!(files["model.json"], b"{}");
        assert_eq!(files["textures/a.webp"], b"abc");
    }

    #[test]
    fn a_path_outside_the_package_is_refused() {
        assert!(leaves_package("../x"));
        assert!(leaves_package("/x"));
        assert!(leaves_package("C:/x"));
        assert!(!leaves_package("textures/a.webp"));
        let zip = zip_of(&[("../x", b"")]);
        assert!(unzip(&zip).unwrap_err().contains("outside itself"));
    }

    #[test]
    fn the_models_own_manifest_is_the_shallowest() {
        assert_eq!(package_model_json(["a/b/model.json", "model.json", "c/d/e/model.json"]), Some("model.json"));
        assert_eq!(package_model_json(["a/b/model.json", "c/d/e/model.json"]), Some("a/b/model.json"));
        assert_eq!(package_model_json(["textures/a.webp"]), None);
    }

    #[test]
    fn what_is_not_a_package_is_refused() {
        assert!(unzip(b"not a zip at all").unwrap_err().contains("no end record"));
    }
}