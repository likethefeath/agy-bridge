// Antigravity IDE settings.json (JSONC) + Windows User env CLOUD_CODE_URL
// via native Win32 Registry API (HKCU\Environment + WM_SETTINGCHANGE broadcast),
// plus native launchers for Antigravity IDE and Antigravity desktop App.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const ENV_VAR_NAME: &str = "CLOUD_CODE_URL";
pub const SETTINGS_BACKUP_SUFFIX: &str = ".ag-bridge-backup";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsFileStatus {
    pub file: String,
    #[serde(rename = "cloudCodeUrl")]
    pub cloud_code_url: Option<String>,
    #[serde(rename = "parseError")]
    pub parse_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityStatus {
    pub found: bool,
    pub connected: bool,
    #[serde(rename = "settingsConnected")]
    pub settings_connected: bool,
    #[serde(rename = "envManaged")]
    pub env_managed: bool,
    #[serde(rename = "envConnected")]
    pub env_connected: bool,
    #[serde(rename = "envUrl")]
    pub env_url: Option<String>,
    pub url: String,
    pub files: Vec<SettingsFileStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpResultItem {
    pub file: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetAntigravityResult {
    pub ok: bool,
    pub found: bool,
    pub url: String,
    pub results: Vec<OpResultItem>,
}

/// Strip UTF-8 BOM, // line comments, /* block comments */, and trailing commas
/// outside JSON strings so VS Code JSONC settings.json files parse cleanly.
pub fn parse_jsonc(raw: &str) -> Result<Value, String> {
    let s = raw.trim_start_matches('\u{feff}');
    if s.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut esc = false;
    let mut in_line = false;
    let mut in_block = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();
        if in_line {
            if ch == '\n' || ch == '\r' {
                in_line = false;
                out.push(ch);
            }
            i += 1;
            continue;
        }
        if in_block {
            if ch == '*' && next == Some('/') {
                in_block = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if in_str {
            out.push(ch);
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && next == Some('/') {
            in_line = true;
            i += 2;
            continue;
        }
        if ch == '/' && next == Some('*') {
            in_block = true;
            i += 2;
            continue;
        }
        out.push(ch);
        i += 1;
    }

    // Remove trailing commas before } or ] outside strings.
    let o_chars: Vec<char> = out.chars().collect();
    let mut cleaned = String::with_capacity(out.len());
    in_str = false;
    esc = false;
    i = 0;
    while i < o_chars.len() {
        let ch = o_chars[i];
        if in_str {
            cleaned.push(ch);
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            cleaned.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < o_chars.len() && o_chars[j].is_whitespace() {
                j += 1;
            }
            if matches!(o_chars.get(j), Some('}') | Some(']')) {
                i += 1;
                continue;
            }
        }
        cleaned.push(ch);
        i += 1;
    }

    serde_json::from_str(&cleaned).map_err(|e| e.to_string())
}

fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn candidate_dirs(override_dirs: Option<&[PathBuf]>) -> Vec<PathBuf> {
    let raw_list: Vec<PathBuf> = if let Some(dirs) = override_dirs {
        dirs.to_vec()
    } else if let Ok(v) = std::env::var("BRIDGE_ANTIGRAVITY_DIRS") {
        std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect()
    } else if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| user_home().join("AppData").join("Roaming"));
        vec![
            appdata.join("Antigravity IDE").join("User"),
            appdata.join("Antigravity").join("User"),
        ]
    } else {
        let home = user_home();
        vec![
            home.join(".config").join("Antigravity IDE").join("User"),
            home.join(".config").join("Antigravity").join("User"),
        ]
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in raw_list {
        let key = if cfg!(windows) {
            dir.to_string_lossy().to_ascii_lowercase()
        } else {
            dir.to_string_lossy().into_owned()
        };
        if seen.insert(key) {
            out.push(dir);
        }
    }
    out
}

fn should_manage_user_env(override_dirs: Option<&[PathBuf]>) -> bool {
    if override_dirs.is_some() {
        return false;
    }
    if std::env::var("BRIDGE_SKIP_ENV_SYNC").ok().as_deref() == Some("1") {
        return false;
    }
    if std::env::var("BRIDGE_ANTIGRAVITY_DIRS").is_ok()
        && std::env::var("BRIDGE_SYNC_ENV").ok().as_deref() != Some("1")
    {
        return false;
    }
    cfg!(windows)
}

#[cfg(windows)]
mod win_env {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn read_user_env(name: &str) -> Option<String> {
        unsafe {
            let subkey = to_wide("Environment");
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
                return None;
            }
            let val_name = to_wide(name);
            let mut reg_type: u32 = 0;
            let mut byte_len: u32 = 0;
            let status = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                std::ptr::null_mut(),
                &mut byte_len,
            );
            if status != ERROR_SUCCESS || byte_len == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
                RegCloseKey(hkey);
                return None;
            }
            let mut buf: Vec<u16> = vec![0u16; (byte_len as usize + 1) / 2];
            let status2 = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                buf.as_mut_ptr() as *mut u8,
                &mut byte_len,
            );
            RegCloseKey(hkey);
            if status2 != ERROR_SUCCESS {
                return None;
            }
            while buf.last() == Some(&0) {
                buf.pop();
            }
            let s = String::from_utf16_lossy(&buf).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        }
    }

    fn broadcast_env_change() {
        unsafe {
            let env_w = to_wide("Environment");
            let mut _res: usize = 0;
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                env_w.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                2000,
                &mut _res,
            );
        }
    }

    pub fn write_user_env(name: &str, value: Option<&str>) -> Result<(), String> {
        unsafe {
            let subkey = to_wide("Environment");
            let mut hkey: HKEY = std::ptr::null_mut();
            let open_st = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey);
            if open_st != ERROR_SUCCESS {
                return Err(format!("Gagal membuka HKCU\\Environment (kode {open_st})"));
            }
            let val_name = to_wide(name);
            let res = if let Some(v) = value {
                let data = to_wide(v);
                let st = RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr() as *const u8,
                    (data.len() * 2) as u32,
                );
                if st == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(format!("Gagal menyetel {name} di Registry (kode {st})"))
                }
            } else {
                let st = RegDeleteValueW(hkey, val_name.as_ptr());
                if st == ERROR_SUCCESS || st == ERROR_FILE_NOT_FOUND {
                    Ok(())
                } else {
                    Err(format!("Gagal menghapus {name} dari Registry (kode {st})"))
                }
            };
            RegCloseKey(hkey);
            if res.is_ok() {
                broadcast_env_change();
            }
            res
        }
    }
}

#[cfg(not(windows))]
mod win_env {
    pub fn read_user_env(name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|s| !s.is_empty())
    }
    pub fn write_user_env(_name: &str, _value: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

pub fn antigravity_status(port: u16, override_dirs: Option<&[PathBuf]>) -> AntigravityStatus {
    let url = format!("http://127.0.0.1:{port}");
    let mut files = Vec::new();
    for dir in candidate_dirs(override_dirs) {
        let file = dir.join("settings.json");
        if !file.exists() {
            continue;
        }
        let (cloud_code_url, parse_error) = match fs::read_to_string(&file) {
            Ok(raw) => match parse_jsonc(&raw) {
                Ok(val) => (
                    val.get("jetski.cloudCodeUrl")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    false,
                ),
                Err(_) => (None, true),
            },
            Err(_) => (None, true),
        };
        files.push(SettingsFileStatus {
            file: file.to_string_lossy().into_owned(),
            cloud_code_url,
            parse_error,
        });
    }

    let settings_connected = files
        .iter()
        .any(|f| f.cloud_code_url.as_deref() == Some(url.as_str()));
    let env_managed = should_manage_user_env(override_dirs);
    let env_url = if env_managed {
        win_env::read_user_env(ENV_VAR_NAME)
    } else {
        std::env::var(ENV_VAR_NAME).ok().filter(|s| !s.is_empty())
    };
    let env_connected = env_url.as_deref() == Some(url.as_str());
    let connected = if env_managed {
        settings_connected && env_connected
    } else {
        settings_connected
    };

    AntigravityStatus {
        found: !files.is_empty(),
        connected,
        settings_connected,
        env_managed,
        env_connected,
        env_url,
        url,
        files,
    }
}

pub fn set_antigravity(
    port: u16,
    connect: bool,
    override_dirs: Option<&[PathBuf]>,
) -> SetAntigravityResult {
    let url = format!("http://127.0.0.1:{port}");
    let mut results = Vec::new();
    let mut file_found = 0usize;
    let mut file_ok = false;

    for dir in candidate_dirs(override_dirs) {
        let file = dir.join("settings.json");
        if !file.exists() {
            continue;
        }
        file_found += 1;
        let file_str = file.to_string_lossy().into_owned();
        let raw = match fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) => {
                results.push(OpResultItem {
                    file: file_str,
                    ok: false,
                    message: format!("settings.json gagal dibaca: {e}"),
                });
                continue;
            }
        };
        let mut settings = match parse_jsonc(&raw) {
            Ok(Value::Object(m)) => m,
            _ => {
                results.push(OpResultItem {
                    file: file_str,
                    ok: false,
                    message: format!("settings.json gagal diparse. Edit manual: \"jetski.cloudCodeUrl\": \"{url}\""),
                });
                continue;
            }
        };

        let backup = PathBuf::from(format!("{file_str}{SETTINGS_BACKUP_SUFFIX}"));
        if !backup.exists() {
            let _ = fs::copy(&file, &backup);
        }

        if connect {
            settings.insert("jetski.cloudCodeUrl".into(), Value::String(url.clone()));
        } else {
            settings.remove("jetski.cloudCodeUrl");
        }

        let json_out = match serde_json::to_string_pretty(&Value::Object(settings)) {
            Ok(s) => format!("{s}\n"),
            Err(e) => {
                results.push(OpResultItem {
                    file: file_str,
                    ok: false,
                    message: format!("Gagal serialize settings.json: {e}"),
                });
                continue;
            }
        };

        let tmp = PathBuf::from(format!("{file_str}.tmp"));
        if let Err(e) = fs::write(&tmp, &json_out) {
            results.push(OpResultItem {
                file: file_str,
                ok: false,
                message: format!("Gagal menulis settings sementara: {e}"),
            });
            continue;
        }
        if let Err(_) = fs::rename(&tmp, &file) {
            let _ = fs::remove_file(&tmp);
            if let Err(e) = fs::write(&file, &json_out) {
                results.push(OpResultItem {
                    file: file_str,
                    ok: false,
                    message: format!("Gagal menyimpan settings.json: {e}"),
                });
                continue;
            }
        }
        file_ok = true;
        results.push(OpResultItem {
            file: file_str.clone(),
            ok: true,
            message: if connect {
                format!("Terhubung (settings.json): {file_str}")
            } else {
                format!("Diputuskan (settings.json): {file_str}")
            },
        });
    }

    let mut env_ok = true;
    let manage_env = should_manage_user_env(override_dirs);
    if manage_env && (file_ok || (!connect && win_env::read_user_env(ENV_VAR_NAME).is_some())) {
        match win_env::write_user_env(ENV_VAR_NAME, if connect { Some(&url) } else { None }) {
            Ok(()) => results.push(OpResultItem {
                file: format!("ENV:{ENV_VAR_NAME}"),
                ok: true,
                message: if connect {
                    format!("Env User {ENV_VAR_NAME} disetel ke {url}")
                } else {
                    format!("Env User {ENV_VAR_NAME} dihapus")
                },
            }),
            Err(e) => {
                env_ok = false;
                results.push(OpResultItem {
                    file: format!("ENV:{ENV_VAR_NAME}"),
                    ok: false,
                    message: format!("Gagal mengubah env User {ENV_VAR_NAME}: {e}"),
                });
            }
        }
    }

    let any_ok = file_ok || (!connect && results.iter().any(|r| r.ok));
    SetAntigravityResult {
        ok: any_ok && env_ok,
        found: file_found > 0 || (!connect && !results.is_empty()),
        url,
        results,
    }
}

pub fn ide_exe_candidates() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("BRIDGE_ANTIGRAVITY_IDE_EXE") {
        let list: Vec<PathBuf> = std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home().join("AppData").join("Local"));
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    vec![
        local.join("Programs").join("Antigravity IDE").join("Antigravity IDE.exe"),
        local.join("Programs").join("Antigravity IDE").join("Antigravity.exe"),
        pf.join("Antigravity IDE").join("Antigravity IDE.exe"),
        local.join("Programs").join("antigravity").join("Antigravity.exe"),
        local.join("Programs").join("Antigravity").join("Antigravity.exe"),
    ]
}

pub fn app_exe_candidates() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("BRIDGE_ANTIGRAVITY_APP_EXE") {
        let list: Vec<PathBuf> = std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home().join("AppData").join("Local"));
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    vec![
        local.join("Programs").join("Antigravity").join("Antigravity.exe"),
        local.join("Programs").join("antigravity").join("Antigravity.exe"),
        pf.join("Antigravity").join("Antigravity.exe"),
        local.join("Programs").join("Antigravity IDE").join("Antigravity IDE.exe"),
    ]
}

fn spawn_antigravity_binary(exe: &Path, port: u16, label: &str, use_bridge: bool) -> Result<String, String> {
    let url = format!("http://127.0.0.1:{port}");
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    if use_bridge {
        cmd.env(ENV_VAR_NAME, &url);
    } else {
        cmd.env_remove(ENV_VAR_NAME);
    }
    cmd.spawn()
        .map_err(|e| format!("Gagal membuka {}: {e}", exe.display()))?;
    if use_bridge {
        Ok(format!(
            "{label} dibuka ({ENV_VAR_NAME}={url}). Kalau jendela lama masih buka, tutup dulu semua lalu buka ulang."
        ))
    } else {
        Ok(format!("{label} dibuka dalam mode standar Google (bridge terputus)."))
    }
}

pub fn open_antigravity_ide(port: u16) -> Result<String, String> {
    let exe = ide_exe_candidates()
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "Antigravity IDE.exe tidak ditemukan di lokasi standar.".to_string())?;
    let connected = antigravity_status(port, None).connected;
    spawn_antigravity_binary(&exe, port, "Antigravity IDE", connected)
}

pub fn open_antigravity_app(port: u16) -> Result<String, String> {
    let exe = app_exe_candidates()
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "Antigravity.exe (App) tidak ditemukan di lokasi standar.".to_string())?;
    let connected = antigravity_status(port, None).connected;
    spawn_antigravity_binary(&exe, port, "Antigravity", connected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_strips_comments_and_trailing_commas_keeping_urls() {
        let raw = "\u{feff}{\n // comment\n \"editor.fontSize\": 14,\n /* block */\n \"homepage\": \"https://example.com/a//b\",\n}\n";
        let v = parse_jsonc(raw).unwrap();
        assert_eq!(v["editor.fontSize"], 14);
        assert_eq!(v["homepage"], "https://example.com/a//b");
    }

    #[test]
    fn connect_and_disconnect_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("ag-bridge-agtest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let sf = tmp.join("settings.json");
        fs::write(&sf, "{ // test\n \"editor.fontSize\": 15, }\n").unwrap();

        let dirs = vec![tmp.clone()];
        let st0 = antigravity_status(50999, Some(&dirs));
        assert!(st0.found && !st0.connected);

        let r1 = set_antigravity(50999, true, Some(&dirs));
        assert!(r1.ok);
        assert!(tmp.join("settings.json.ag-bridge-backup").exists());
        let st1 = antigravity_status(50999, Some(&dirs));
        assert!(st1.connected);

        let r2 = set_antigravity(50999, false, Some(&dirs));
        assert!(r2.ok);
        let st2 = antigravity_status(50999, Some(&dirs));
        assert!(!st2.connected);
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&sf).unwrap()).unwrap();
        assert_eq!(parsed["editor.fontSize"], 15);
        assert!(parsed.get("jetski.cloudCodeUrl").is_none());

        let _ = fs::remove_dir_all(&tmp);
    }
}
