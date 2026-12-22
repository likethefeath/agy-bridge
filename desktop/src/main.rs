#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod antigravity;
mod app_patch;
mod config;
mod convert;
mod server;
mod ui;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use config::{
    allow_non_loopback, detect_exe_dir, generate_random_token, is_loopback_host, load_config,
    resolve_config_path, AppState, APP_VERSION,
};
use eframe::egui;

const ICON_RGBA_64: &[u8] = include_bytes!("../assets/icon_64.rgba");

fn crash_log_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(detect_exe_dir);
    base.join("AGY Bridge").join("crash.log")
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let log_path = crash_log_path();
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let ts = chrono::Utc::now().to_rfc3339();
        let entry = format!("[{ts}] AGY Bridge v{APP_VERSION} panic: {info}\n");
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
    }));
}

#[cfg(windows)]
mod win_lifecycle {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn attach_parent_console() {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    pub struct SingleInstanceGuard(#[allow(dead_code)] HANDLE);

    pub fn acquire_single_instance(window_title: &str) -> Option<SingleInstanceGuard> {
        unsafe {
            let name = to_wide("Local\\AgBridgeDesktopSingleInstance_v1");
            let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
            if handle.is_null() {
                return Some(SingleInstanceGuard(std::ptr::null_mut()));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let title_w = to_wide(window_title);
                let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
                if !hwnd.is_null() {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
                return None;
            }
            Some(SingleInstanceGuard(handle))
        }
    }
}

#[cfg(not(windows))]
mod win_lifecycle {
    pub fn attach_parent_console() {}
    pub struct SingleInstanceGuard;
    pub fn acquire_single_instance(_window_title: &str) -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }
}

fn main() {
    install_panic_hook();

    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless")
        || std::env::var("BRIDGE_HEADLESS").ok().as_deref() == Some("1");
    let admin_api_enabled = args.iter().any(|a| a == "--admin-api")
        || std::env::var("BRIDGE_ENABLE_ADMIN_API").ok().as_deref() == Some("1");
    let allow_external = allow_non_loopback();
    let admin_token = if admin_api_enabled {
        let env_tok = std::env::var("BRIDGE_ADMIN_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Some(env_tok.unwrap_or_else(generate_random_token))
    } else {
        None
    };

    let window_title = format!("AGY Bridge v{APP_VERSION}");

    let _guard = if !headless {
        match win_lifecycle::acquire_single_instance(&window_title) {
            Some(g) => Some(g),
            None => return, // Existing instance focused
        }
    } else {
        win_lifecycle::attach_parent_console();
        None
    };

    let exe_dir = detect_exe_dir();
    let config_file = resolve_config_path(&exe_dir);
    let cfg = load_config(&config_file);
    if headless && !is_loopback_host(&cfg.host) && !allow_external {
        eprintln!(
            "ag-bridge diblokir: host bind \"{}\" bukan loopback (127.0.0.1/localhost/::1). Set BRIDGE_ALLOW_NON_LOOPBACK=1 jika benar-benar ingin membuka akses jaringan.",
            cfg.host
        );
        std::process::exit(1);
    }
    let state = Arc::new(AppState::new(
        exe_dir,
        config_file.clone(),
        cfg,
        admin_api_enabled,
        admin_token,
        allow_external,
    ));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Gagal membuat runtime Tokio");

    let rt_handle = rt.handle().clone();

    if headless {
        let server_state = state.clone();
        rt.block_on(async move {
            let cfg_snap = server_state.cfg.read().unwrap().clone();
            println!(
                "ag-bridge v{APP_VERSION} (headless) listening http://{}:{}/ -> {}",
                cfg_snap.host, cfg_snap.port, cfg_snap.base_url
            );
            server::run_server(server_state).await;
        });
        return;
    }

    // Spawn embedded bridge HTTP server in background Tokio runtime
    let bg_state = state.clone();
    rt.spawn(async move {
        server::run_server(bg_state).await;
    });

    let icon = egui::IconData {
        rgba: ICON_RGBA_64.to_vec(),
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title)
            .with_inner_size([410.0, 585.0])
            .with_min_inner_size([380.0, 520.0])
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };

    let app_state = state.clone();
    let res = eframe::run_native(
        "AGY Bridge",
        options,
        Box::new(move |cc| Ok(Box::new(ui::AgBridgeApp::new(cc, app_state, rt_handle)))),
    );

    if let Err(e) = res {
        let log_path = crash_log_path();
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&log_path, format!("eframe error: {e}\n"));
    }

    // Cleanly shut down background Tokio runtime when window closes
    drop(rt);
}
