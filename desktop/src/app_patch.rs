// Antigravity desktop App (resources/app.asar) endpoint patcher with in-place
// same-length slash padding and SHA256 asar integrity hash recalculation.
// 1:1 behavioral parity with src/app-patch.js.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::antigravity::OpResultItem;

pub const ORIGINAL_ENDPOINT: &str = "https://daily-cloudcode-pa.googleapis.com";
pub const BACKUP_SUFFIX: &str = ".ag-bridge-backup";
pub const MAX_ASAR_BYTES: u64 = 512 * 1024 * 1024;

fn is_win_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "con" | "prn" | "aux" | "nul"
            | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
            | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"
    )
}

pub fn validate_app_asar_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Path app.asar kosong.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Path app.asar mengandung karakter tidak valid.".to_string());
    }
    if trimmed.starts_with(r"\\.\") || trimmed.starts_with(r"\\?\") {
        return Err("Path perangkat Windows tidak diizinkan untuk app.asar.".to_string());
    }
    let path = PathBuf::from(trimmed);
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if is_win_reserved_device_name(fname) || !fname.eq_ignore_ascii_case("app.asar") {
        return Err("Path harus mengarah ke file bernama app.asar.".to_string());
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file() {
            return Err("Path app.asar harus berupa file reguler (bukan symlink atau direktori).".to_string());
        }
        if meta.len() > MAX_ASAR_BYTES {
            return Err("Ukuran file app.asar melebihi batas aman (512 MB).".to_string());
        }
    }
    Ok(path)
}

fn is_safe_existing_asar(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_file() && m.len() <= MAX_ASAR_BYTES)
        .unwrap_or(false)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppFileStatus {
    pub file: String,
    pub state: String,
    pub backup: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStatus {
    pub found: bool,
    pub connected: bool,
    pub files: Vec<AppFileStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetAppResult {
    pub ok: bool,
    pub found: bool,
    pub results: Vec<OpResultItem>,
}

pub fn padded_endpoint(port: u16) -> Result<String, String> {
    let base = format!("http://127.0.0.1:{port}");
    if base.len() > ORIGINAL_ENDPOINT.len() {
        return Err(format!("port tidak valid: {port}"));
    }
    Ok(format!(
        "{base}{}",
        "/".repeat(ORIGINAL_ENDPOINT.len() - base.len())
    ))
}

fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_asar_candidates(manual_path: Option<&str>) -> Vec<PathBuf> {
    let raw_list: Vec<PathBuf> = if let Some(m) = manual_path.map(str::trim).filter(|s| !s.is_empty()) {
        vec![PathBuf::from(m)]
    } else if let Ok(v) = std::env::var("BRIDGE_ANTIGRAVITY_APP_ASAR") {
        std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect()
    } else if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| user_home().join("AppData").join("Local"));
        let pf = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        vec![
            local.join("Programs").join("Antigravity").join("resources").join("app.asar"),
            local.join("Programs").join("antigravity").join("resources").join("app.asar"),
            pf.join("Antigravity").join("resources").join("app.asar"),
        ]
    } else {
        let home = user_home();
        vec![
            PathBuf::from("/opt/Antigravity/resources/app.asar"),
            home.join("Antigravity/resources/app.asar"),
        ]
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in raw_list {
        let key = if cfg!(windows) {
            p.to_string_lossy().to_ascii_lowercase()
        } else {
            p.to_string_lossy().into_owned()
        };
        if seen.insert(key) {
            out.push(p);
        }
    }
    out
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn find_all_bytes(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut positions = Vec::new();
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        if &haystack[i..i + needle.len()] == needle {
            positions.push(i);
            i += 1;
        } else {
            i += 1;
        }
    }
    positions
}

/// Find any 41-byte `http://127.0.0.1:<digits>///...` sequence.
fn find_patched_endpoints(haystack: &[u8]) -> Vec<(usize, &[u8])> {
    let prefix = b"http://127.0.0.1:";
    let target_len = ORIGINAL_ENDPOINT.len();
    let mut out = Vec::new();
    if haystack.len() < target_len {
        return out;
    }
    let mut i = 0;
    while i + target_len <= haystack.len() {
        if &haystack[i..i + prefix.len()] == prefix {
            let slice = &haystack[i..i + target_len];
            let rest = &slice[prefix.len()..];
            let digit_count = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if digit_count > 0
                && digit_count < rest.len()
                && rest[digit_count..].iter().all(|&b| b == b'/')
            {
                out.push((i, slice));
                i += target_len;
                continue;
            }
        }
        i += 1;
    }
    out
}

struct AsarHeader {
    header: Value,
    header_start: usize,
    header_len: usize,
    data_start: usize,
}

fn parse_asar_header(buf: &[u8]) -> Option<AsarHeader> {
    if buf.len() < 16 {
        return None;
    }
    let header_pickle_size = u32::from_le_bytes(buf[4..8].try_into().ok()?) as usize;
    let header_len = u32::from_le_bytes(buf[12..16].try_into().ok()?) as usize;
    let header_start = 16usize;
    if header_start + header_len > buf.len() {
        return None;
    }
    let header_str = std::str::from_utf8(&buf[header_start..header_start + header_len]).ok()?;
    let header: Value = serde_json::from_str(header_str).ok()?;
    Some(AsarHeader {
        header,
        header_start,
        header_len,
        data_start: 8 + header_pickle_size,
    })
}

fn walk_files<'a>(node: &'a Value, prefix: &str, out: &mut Vec<(String, &'a Value)>) {
    let Some(files) = node.get("files").and_then(Value::as_object) else {
        return;
    };
    for (name, entry) in files {
        let p = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if entry.get("files").is_some() {
            walk_files(entry, &p, out);
        } else if entry.get("offset").is_some() {
            out.push((p, entry));
        }
    }
}

fn refresh_asar_integrity(buf: &mut [u8], positions: &[usize]) -> Vec<String> {
    let mut touched_files = Vec::new();
    let Some(parsed) = parse_asar_header(buf) else {
        return touched_files;
    };
    let Ok(header_text) = std::str::from_utf8(&buf[parsed.header_start..parsed.header_start + parsed.header_len])
    else {
        return touched_files;
    };
    let mut next_header = header_text.to_string();
    let mut entries = Vec::new();
    walk_files(&parsed.header, "", &mut entries);

    for (file_path, entry) in entries {
        let offset = match entry.get("offset") {
            Some(Value::String(s)) => s.parse::<usize>().ok(),
            Some(Value::Number(n)) => n.as_u64().map(|v| v as usize),
            _ => None,
        };
        let size = entry.get("size").and_then(Value::as_u64).map(|v| v as usize);
        let (Some(offset), Some(size)) = (offset, size) else {
            continue;
        };
        let start = parsed.data_start.saturating_add(offset);
        let end = start.saturating_add(size);
        if end > buf.len() {
            continue;
        }
        if !positions.iter().any(|&p| p >= start && p < end) {
            continue;
        }
        touched_files.push(file_path);

        let Some(integrity) = entry.get("integrity").and_then(Value::as_object) else {
            continue;
        };
        if integrity.get("algorithm").and_then(Value::as_str) != Some("SHA256") {
            continue;
        }

        let content = &buf[start..end];
        let mut old_hashes: Vec<String> = Vec::new();
        if let Some(h) = integrity.get("hash").and_then(Value::as_str) {
            old_hashes.push(h.to_string());
        } else {
            old_hashes.push(String::new());
        }
        if let Some(blocks) = integrity.get("blocks").and_then(Value::as_array) {
            for b in blocks {
                old_hashes.push(b.as_str().unwrap_or("").to_string());
            }
        }

        let block_size = integrity
            .get("blockSize")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .filter(|&v| v > 0)
            .unwrap_or_else(|| content.len().max(1));

        let mut fresh_hashes = vec![sha256_hex(content)];
        let mut off = 0;
        while off < content.len() {
            let chunk_end = (off + block_size).min(content.len());
            fresh_hashes.push(sha256_hex(&content[off..chunk_end]));
            off += block_size;
        }

        for (old, fresh) in old_hashes.iter().zip(fresh_hashes.iter()) {
            if !old.is_empty() && !fresh.is_empty() && old != fresh && old.len() == fresh.len() {
                next_header = next_header.replace(old, fresh);
            }
        }
    }

    if next_header.len() == header_text.len() && next_header != header_text {
        buf[parsed.header_start..parsed.header_start + parsed.header_len]
            .copy_from_slice(next_header.as_bytes());
    }
    touched_files
}

pub fn patch_asar_buffer(input: &[u8], port: u16) -> Result<(Vec<u8>, usize, Vec<String>), String> {
    let mut buf = input.to_vec();
    let replacement = padded_endpoint(port)?;
    let repl_bytes = replacement.as_bytes();
    let orig_bytes = ORIGINAL_ENDPOINT.as_bytes();

    let mut positions = find_all_bytes(&buf, orig_bytes);
    for (pos, slice) in find_patched_endpoints(&buf) {
        if slice != repl_bytes {
            positions.push(pos);
        }
    }
    if positions.is_empty() {
        return Ok((buf, 0, Vec::new()));
    }
    for &pos in &positions {
        buf[pos..pos + repl_bytes.len()].copy_from_slice(repl_bytes);
    }
    let files = refresh_asar_integrity(&mut buf, &positions);
    Ok((buf, positions.len(), files))
}

pub fn unpatch_asar_buffer(input: &[u8]) -> (Vec<u8>, usize, Vec<String>) {
    let mut buf = input.to_vec();
    let orig_bytes = ORIGINAL_ENDPOINT.as_bytes();
    let positions: Vec<usize> = find_patched_endpoints(&buf)
        .into_iter()
        .map(|(pos, _)| pos)
        .collect();
    if positions.is_empty() {
        return (buf, 0, Vec::new());
    }
    for &pos in &positions {
        buf[pos..pos + orig_bytes.len()].copy_from_slice(orig_bytes);
    }
    let files = refresh_asar_integrity(&mut buf, &positions);
    (buf, positions.len(), files)
}

pub fn app_status(port: u16, manual_path: Option<&str>) -> AppStatus {
    let padded = padded_endpoint(port).unwrap_or_default();
    let mut files = Vec::new();
    for path in app_asar_candidates(manual_path) {
        if !path.exists() {
            continue;
        }
        let state = if !is_safe_existing_asar(&path) {
            "unreadable"
        } else {
            match fs::read(&path) {
                Ok(buf) => {
                    if !padded.is_empty() && !find_all_bytes(&buf, padded.as_bytes()).is_empty() {
                        "patched"
                    } else if !find_all_bytes(&buf, ORIGINAL_ENDPOINT.as_bytes()).is_empty() {
                        "original"
                    } else if !find_patched_endpoints(&buf).is_empty() {
                        "patched-other-port"
                    } else {
                        "unknown"
                    }
                }
                Err(_) => "unreadable",
            }
        };
        let file_str = path.to_string_lossy().into_owned();
        let backup = PathBuf::from(format!("{file_str}{BACKUP_SUFFIX}")).exists();
        files.push(AppFileStatus {
            file: file_str,
            state: state.to_string(),
            backup,
        });
    }
    let connected = files.iter().any(|f| f.state == "patched");
    AppStatus {
        found: !files.is_empty(),
        connected,
        files,
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.ag-bridge-tmp", path.to_string_lossy()));
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        // Fallback overwrite on Windows if rename onto existing fails
        fs::write(path, data).map_err(|e2| format!("{e} / {e2}"))?;
    }
    Ok(())
}

pub fn set_antigravity_app(port: u16, connect: bool, manual_path: Option<&str>) -> SetAppResult {
    let mut results = Vec::new();
    let padded = match padded_endpoint(port) {
        Ok(p) => p,
        Err(e) => {
            return SetAppResult {
                ok: false,
                found: false,
                results: vec![OpResultItem {
                    file: String::new(),
                    ok: false,
                    message: e,
                }],
            };
        }
    };

    for path in app_asar_candidates(manual_path) {
        if !path.exists() {
            continue;
        }
        let file_str = path.to_string_lossy().into_owned();
        if let Err(e) = validate_app_asar_path(&file_str) {
            results.push(OpResultItem {
                file: file_str,
                ok: false,
                message: e,
            });
            continue;
        }
        let backup = PathBuf::from(format!("{file_str}{BACKUP_SUFFIX}"));
        let current = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: false,
                    message: format!("Gagal membaca {file_str}: {e}. Tutup Antigravity App dulu, dan jalankan sebagai Administrator bila perlu."),
                });
                continue;
            }
        };

        if connect {
            match patch_asar_buffer(&current, port) {
                Ok((patched, count, _)) => {
                    if count == 0 {
                        let already = !find_all_bytes(&current, padded.as_bytes()).is_empty();
                        results.push(OpResultItem {
                            file: file_str.clone(),
                            ok: already,
                            message: if already {
                                format!("Antigravity App sudah terhubung: {file_str}")
                            } else {
                                format!("Endpoint tidak ditemukan di {file_str} (versi App berubah?). Patch tidak dilakukan.")
                            },
                        });
                        continue;
                    }
                    if !find_all_bytes(&current, ORIGINAL_ENDPOINT.as_bytes()).is_empty() {
                        let _ = fs::copy(&path, &backup);
                    }
                    match write_atomic(&path, &patched) {
                        Ok(()) => results.push(OpResultItem {
                            file: file_str.clone(),
                            ok: true,
                            message: format!("Antigravity App terhubung (endpoint ter-patch, backup dibuat): {file_str}"),
                        }),
                        Err(e) => results.push(OpResultItem {
                            file: file_str.clone(),
                            ok: false,
                            message: format!("Gagal menulis {file_str}: {e}. Tutup Antigravity App dulu, dan jalankan sebagai Administrator bila folder dilindungi."),
                        }),
                    }
                }
                Err(e) => results.push(OpResultItem {
                    file: file_str,
                    ok: false,
                    message: e,
                }),
            }
        } else if backup.exists() {
            match fs::copy(&backup, &path) {
                Ok(_) => results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: true,
                    message: format!("Antigravity App diputuskan (backup asli dipulihkan): {file_str}"),
                }),
                Err(e) => results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: false,
                    message: format!("Gagal memulihkan {file_str}: {e}. Tutup Antigravity App dulu."),
                }),
            }
        } else {
            let (unpatched, count, _) = unpatch_asar_buffer(&current);
            if count == 0 {
                results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: true,
                    message: format!("Antigravity App sudah standar: {file_str}"),
                });
                continue;
            }
            match write_atomic(&path, &unpatched) {
                Ok(()) => results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: true,
                    message: format!("Antigravity App diputuskan (patch dibalik): {file_str}"),
                }),
                Err(e) => results.push(OpResultItem {
                    file: file_str.clone(),
                    ok: false,
                    message: format!("Gagal menulis {file_str}: {e}. Tutup Antigravity App dulu."),
                }),
            }
        }
    }

    SetAppResult {
        ok: results.iter().any(|r| r.ok),
        found: !results.is_empty(),
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_asar(content: &[u8]) -> Vec<u8> {
        let block_size = 64usize;
        let mut blocks = Vec::new();
        let mut off = 0;
        while off < content.len() {
            let end = (off + block_size).min(content.len());
            blocks.push(sha256_hex(&content[off..end]));
            off += block_size;
        }
        let header = json!({
            "files": {
                "main.js": {
                    "size": content.len(),
                    "offset": "0",
                    "integrity": {
                        "algorithm": "SHA256",
                        "hash": sha256_hex(content),
                        "blockSize": block_size,
                        "blocks": blocks
                    }
                }
            }
        });
        let header_json = serde_json::to_vec(&header).unwrap();
        let pad = (4 - (header_json.len() % 4)) % 4;
        let header_pickle_size = (8 + header_json.len() + pad) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&header_pickle_size.to_le_bytes());
        out.extend_from_slice(&(header_pickle_size - 4).to_le_bytes());
        out.extend_from_slice(&(header_json.len() as u32).to_le_bytes());
        out.extend_from_slice(&header_json);
        out.extend(std::iter::repeat(0u8).take(pad));
        out.extend_from_slice(content);
        out
    }

    #[test]
    fn patches_repatches_and_restores_asar_with_integrity() {
        let content = format!(
            "const LS_CLOUD_CODE_ENDPOINT = '{ORIGINAL_ENDPOINT}';\n// {}\n",
            "x".repeat(200)
        );
        let asar = make_asar(content.as_bytes());
        let (patched, count, files) = patch_asar_buffer(&asar, 50999).unwrap();
        assert_eq!(count, 1);
        assert_eq!(patched.len(), asar.len());
        assert_eq!(files, vec!["main.js"]);

        let parsed = parse_asar_header(&patched).unwrap();
        let new_content = &patched[parsed.data_start..parsed.data_start + content.len()];
        assert_eq!(
            parsed.header["files"]["main.js"]["integrity"]["hash"],
            sha256_hex(new_content)
        );
        assert_eq!(
            parsed.header["files"]["main.js"]["integrity"]["blocks"][0],
            sha256_hex(&new_content[..64])
        );

        let (repatched, count2, _) = patch_asar_buffer(&patched, 51111).unwrap();
        assert_eq!(count2, 1);
        assert!(!find_all_bytes(&repatched, padded_endpoint(51111).unwrap().as_bytes()).is_empty());

        let (unpatched, count3, _) = unpatch_asar_buffer(&repatched);
        assert_eq!(count3, 1);
        assert_eq!(unpatched, asar);
    }
}
