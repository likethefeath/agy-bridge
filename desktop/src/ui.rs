// Native Windows desktop GUI with a compact dark-zinc aesthetic.
// Features:
// - Compact single-column Utama tab (Base URL, API Key, searchable Model combobox,
//   Tes Koneksi / Tes Chat / Simpan, Hubungkan/Putuskan, Buka Antigravity IDE,
//   Buka Antigravity App, pulsing live service indicator)
// - Always-on-top pin toggle in header
// - Mapping tab (per-placeholder mapping for all 7 Antigravity dropdown models)
// - App & Log tab (Antigravity App app.asar patcher + native Browse picker +
//   system diagnostics + live recent request feed)

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Id, Layout,
    Margin, Order, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, TextEdit, Vec2,
    ViewportCommand, WindowLevel,
};

use crate::antigravity::{
    antigravity_status, open_antigravity_app, open_antigravity_ide, set_antigravity,
    AntigravityStatus,
};
use crate::app_patch::{app_status, set_antigravity_app, AppStatus};
use crate::config::{
    resolve_api_key_for_target, save_config, url_origin, validate_base_url, validate_model_id,
    validate_model_map, AppState, Config, APP_VERSION, PLACEHOLDERS,
};
use crate::server::{fetch_models_from_endpoint, test_chat_endpoint};

// Dark-zinc UI color palette
const BG_APP: Color32 = Color32::from_rgb(9, 9, 11);           // #09090b
const BG_SURFACE: Color32 = Color32::from_rgb(24, 24, 27);     // #18181b
const BG_SURFACE_ALT: Color32 = Color32::from_rgb(16, 16, 18); // #101012
const BG_HOVER: Color32 = Color32::from_rgb(32, 32, 36);       // #202024
const BG_ACTIVE: Color32 = Color32::from_rgb(38, 38, 43);      // #26262b
const BORDER_SUBTLE: Color32 = Color32::from_rgb(39, 39, 42);  // #27272a
const BORDER_FOCUS: Color32 = Color32::from_rgb(61, 220, 132); // #3ddc84

const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 232, 232); // #e8e8e8
const TEXT_MUTED: Color32 = Color32::from_rgb(154, 154, 154);   // #9a9a9a
const TEXT_DIM: Color32 = Color32::from_rgb(113, 113, 122);     // #71717a

const BTN_PRIMARY_BG: Color32 = Color32::from_rgb(37, 100, 63);   // #25643f
const BTN_PRIMARY_HOV: Color32 = Color32::from_rgb(45, 122, 77);
const BTN_PRIMARY_FG: Color32 = Color32::from_rgb(234, 255, 242); // #eafff2

const BTN_DANGER_BG: Color32 = Color32::from_rgb(92, 38, 48);     // #5c2630
const BTN_DANGER_HOV: Color32 = Color32::from_rgb(114, 47, 60);
const BTN_DANGER_FG: Color32 = Color32::from_rgb(255, 236, 238);  // #ffecee

const BTN_GRAY_BG: Color32 = Color32::from_rgb(63, 63, 70);       // #3f3f46
const BTN_GRAY_HOV: Color32 = Color32::from_rgb(82, 82, 91);      // #52525b
const BTN_GRAY_FG: Color32 = Color32::from_rgb(228, 228, 231);    // #e4e4e7

const BTN_WHITE_BG: Color32 = Color32::from_rgb(250, 250, 250);   // #fafafa
const BTN_WHITE_HOV: Color32 = Color32::from_rgb(255, 255, 255);  // #ffffff
const BTN_WHITE_FG: Color32 = Color32::from_rgb(24, 24, 27);      // #18181b

const PILL_ON_BG: Color32 = Color32::from_rgb(29, 58, 42);        // #1d3a2a
const PILL_ON_FG: Color32 = Color32::from_rgb(61, 220, 132);      // #3ddc84
const PILL_WARN_BG: Color32 = Color32::from_rgb(58, 42, 18);
const PILL_WARN_FG: Color32 = Color32::from_rgb(245, 185, 66);
const PILL_ERR_BG: Color32 = Color32::from_rgb(58, 34, 38);       // #3a2226
const PILL_ERR_FG: Color32 = Color32::from_rgb(240, 97, 109);     // #f0616d

const SERVICE_CUSTOM: Color32 = Color32::from_rgb(74, 222, 128);  // #4ade80
const SERVICE_GOOGLE: Color32 = Color32::from_rgb(96, 165, 250);  // #60a5fa

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Main,
    Mapping,
    AppAndLog,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Ok,
    Err,
    Info,
}

struct Notice {
    text: String,
    kind: NoticeKind,
}

enum BgResult {
    ModelsFetched(Result<Vec<String>, String>, bool),
    TestChatDone(Result<(String, String, u64), String>),
    ConnectDone(Result<String, String>),
    AppPatchDone(Result<String, String>),
    StatusRefreshed(AntigravityStatus, AppStatus),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingHostAction {
    SaveConfig,
    FetchModels,
    TestChat,
    ConnectIde,
}

pub struct AgBridgeApp {
    state: Arc<AppState>,
    rt_handle: tokio::runtime::Handle,

    tab: Tab,
    always_on_top: bool,

    // Form fields
    base_url: String,
    saved_base_url: String,
    api_key_input: String,
    clear_api_key: bool,
    show_api_key: bool,
    has_saved_key: bool,
    default_model: String,
    model_map: BTreeMap<String, String>,
    app_asar_path: String,
    pending_host_confirm: Option<(PendingHostAction, String, String)>,

    // Fetched models & searchable combobox state
    models: Vec<String>,
    open_combo: Option<String>,
    combo_search: String,

    // Live cached statuses
    ag_status: AntigravityStatus,
    app_status: AppStatus,
    last_status_poll: Instant,

    // Async background job state
    busy_label: Option<String>,
    rx: mpsc::Receiver<BgResult>,
    tx: mpsc::Sender<BgResult>,
    notice: Option<Notice>,
    started_at: Instant,
}

impl AgBridgeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: Arc<AppState>,
        rt_handle: tokio::runtime::Handle,
    ) -> Self {
        configure_fonts_and_style(&cc.egui_ctx);

        let cfg = state.cfg.read().unwrap().clone();
        let ag = antigravity_status(cfg.port, None);
        let app = app_status(cfg.port, None);
        let mut model_map = BTreeMap::new();
        for (pid, _) in PLACEHOLDERS {
            model_map.insert(
                (*pid).to_string(),
                cfg.model_map.get(*pid).cloned().unwrap_or_default(),
            );
        }
        let app_asar_path = app
            .files
            .first()
            .map(|f| f.file.clone())
            .unwrap_or_default();

        let (tx, rx) = mpsc::channel();
        // Silently preload model list on startup if Base URL is already configured
        if !cfg.base_url.is_empty() {
            let client = state.http_client.clone();
            let base = cfg.base_url.clone();
            let key = cfg.api_key.clone();
            let tx_init = tx.clone();
            let ctx_init = cc.egui_ctx.clone();
            rt_handle.spawn(async move {
                let res = fetch_models_from_endpoint(&client, &base, &key).await;
                let _ = tx_init.send(BgResult::ModelsFetched(res, true));
                ctx_init.request_repaint();
            });
        }
        Self {
            state,
            rt_handle,
            tab: Tab::Main,
            always_on_top: false,
            base_url: cfg.base_url.clone(),
            saved_base_url: cfg.base_url.clone(),
            api_key_input: String::new(),
            clear_api_key: false,
            show_api_key: false,
            has_saved_key: !cfg.api_key.is_empty(),
            default_model: cfg.default_model.clone(),
            model_map,
            app_asar_path,
            pending_host_confirm: None,
            models: Vec::new(),
            open_combo: None,
            combo_search: String::new(),
            ag_status: ag,
            app_status: app,
            last_status_poll: Instant::now(),
            busy_label: None,
            rx,
            tx,
            notice: None,
            started_at: Instant::now(),
        }
    }

    fn set_notice(&mut self, text: impl Into<String>, kind: NoticeKind) {
        self.notice = Some(Notice {
            text: text.into(),
            kind,
        });
    }

    fn host_change_origins(&self) -> Option<(String, String)> {
        let old_o = url_origin(&self.saved_base_url)?;
        let new_o = url_origin(&self.base_url)?;
        if old_o != new_o {
            Some((old_o, new_o))
        } else {
            None
        }
    }

    fn resolve_effective_api_key(&self, target_base_url: &str) -> Result<String, String> {
        let current = self.state.cfg.read().unwrap().clone();
        resolve_api_key_for_target(
            target_base_url,
            &self.api_key_input,
            self.clear_api_key,
            &current.base_url,
            &current.api_key,
        )
    }

    fn request_host_confirmed_action(&mut self, action: PendingHostAction, ctx: &egui::Context) {
        let base_url = match validate_base_url(&self.base_url) {
            Ok(u) => u,
            Err(e) => {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        };
        if let Err(e) = self.resolve_effective_api_key(&base_url) {
            self.set_notice(e, NoticeKind::Err);
            return;
        }
        if let Some((old_o, new_o)) = self.host_change_origins() {
            self.pending_host_confirm = Some((action, old_o, new_o));
            return;
        }
        self.execute_confirmed_action(action, ctx);
    }

    fn execute_confirmed_action(&mut self, action: PendingHostAction, ctx: &egui::Context) {
        self.pending_host_confirm = None;
        match action {
            PendingHostAction::SaveConfig => {
                if let Err(e) = self.save_current_config(true) {
                    self.set_notice(e, NoticeKind::Err);
                }
            }
            PendingHostAction::FetchModels => self.trigger_fetch_models(ctx),
            PendingHostAction::TestChat => self.trigger_test_chat(ctx),
            PendingHostAction::ConnectIde => self.trigger_connect_toggle(true, ctx),
        }
    }

    fn save_current_config(&mut self, show_ok_notice: bool) -> Result<Config, String> {
        let base_url = validate_base_url(&self.base_url)?;
        let default_model = self.default_model.trim().to_string();
        if !default_model.is_empty() {
            validate_model_id(&default_model)?;
        }
        let valid_map = validate_model_map(&self.model_map)?;
        let current = self.state.cfg.read().unwrap().clone();
        let api_key = resolve_api_key_for_target(
            &base_url,
            &self.api_key_input,
            self.clear_api_key,
            &current.base_url,
            &current.api_key,
        )?;

        let next = Config {
            host: if self.state.allow_non_loopback {
                current.host
            } else {
                "127.0.0.1".to_string()
            },
            port: current.port,
            base_url: base_url.clone(),
            api_key: api_key.clone(),
            default_model: default_model.clone(),
            model_map: valid_map,
            debug: current.debug,
        };
        save_config(&self.state.config_file, &next)?;
        *self.state.cfg.write().unwrap() = next.clone();
        self.base_url = base_url.clone();
        self.saved_base_url = base_url;
        self.default_model = default_model;
        self.has_saved_key = !api_key.is_empty();
        self.api_key_input.clear();
        self.clear_api_key = false;
        self.pending_host_confirm = None;
        if show_ok_notice {
            self.set_notice("Tersimpan. Konfigurasi langsung dipakai bridge.", NoticeKind::Ok);
        }
        Ok(next)
    }

    fn trigger_status_refresh(&mut self, ctx: &egui::Context) {
        self.last_status_poll = Instant::now();
        let port = self.state.cfg.read().unwrap().port;
        let manual = if self.app_asar_path.trim().is_empty() {
            None
        } else {
            Some(self.app_asar_path.trim().to_string())
        };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt_handle.spawn_blocking(move || {
            let ag = antigravity_status(port, None);
            let app = app_status(port, manual.as_deref());
            let _ = tx.send(BgResult::StatusRefreshed(ag, app));
            ctx.request_repaint();
        });
    }

    fn trigger_fetch_models(&mut self, ctx: &egui::Context) {
        if self.busy_label.is_some() {
            return;
        }
        let base = match validate_base_url(&self.base_url) {
            Ok(u) => u,
            Err(e) => {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        };
        let key = match self.resolve_effective_api_key(&base) {
            Ok(k) => k,
            Err(e) => {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        };
        let client = self.state.http_client.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy_label = Some("Mengambil daftar model...".into());
        self.rt_handle.spawn(async move {
            let res = fetch_models_from_endpoint(&client, &base, &key).await;
            let _ = tx.send(BgResult::ModelsFetched(res, false));
            ctx.request_repaint();
        });
    }

    fn trigger_test_chat(&mut self, ctx: &egui::Context) {
        if self.busy_label.is_some() {
            return;
        }
        let base = match validate_base_url(&self.base_url) {
            Ok(u) => u,
            Err(e) => {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        };
        let model = self.default_model.trim().to_string();
        if model.is_empty() {
            self.set_notice("Pilih atau isi nama Model terlebih dahulu.", NoticeKind::Err);
            return;
        }
        let key = match self.resolve_effective_api_key(&base) {
            Ok(k) => k,
            Err(e) => {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        };
        let client = self.state.http_client.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy_label = Some("Menguji chat nyata...".into());
        self.rt_handle.spawn(async move {
            let res = test_chat_endpoint(&client, &base, &key, &model)
                .await
                .map(|(reply, ms)| (model, reply, ms));
            let _ = tx.send(BgResult::TestChatDone(res));
            ctx.request_repaint();
        });
    }

    fn trigger_connect_toggle(&mut self, connect: bool, ctx: &egui::Context) {
        if self.busy_label.is_some() {
            return;
        }
        if connect {
            if self.base_url.trim().is_empty() {
                self.set_notice("Isi Base URL terlebih dahulu sebelum menghubungkan.", NoticeKind::Err);
                return;
            }
            if let Err(e) = self.save_current_config(false) {
                self.set_notice(e, NoticeKind::Err);
                return;
            }
        }
        let port = self.state.cfg.read().unwrap().port;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy_label = Some(if connect {
            "Menghubungkan Antigravity IDE...".into()
        } else {
            "Memutuskan Antigravity IDE...".into()
        });
        self.rt_handle.spawn_blocking(move || {
            let r = set_antigravity(port, connect, None);
            let outcome = if !r.found {
                Err(format!(
                    "settings.json Antigravity tidak ditemukan. Pastikan Antigravity IDE sudah terinstall."
                ))
            } else if !r.ok {
                Err(r.results.iter().map(|x| x.message.as_str()).collect::<Vec<_>>().join("\n"))
            } else {
                Ok(if connect {
                    "Tersambung (settings.json + CLOUD_CODE_URL). Tutup lalu buka IDE lewat tombol di bawah.".into()
                } else {
                    "Terputus. Tutup lalu buka ulang Antigravity IDE agar kembali ke Google.".into()
                })
            };
            let _ = tx.send(BgResult::ConnectDone(outcome));
            ctx.request_repaint();
        });
    }

    fn trigger_app_patch(&mut self, connect: bool, ctx: &egui::Context) {
        if self.busy_label.is_some() {
            return;
        }
        let port = self.state.cfg.read().unwrap().port;
        let manual = if self.app_asar_path.trim().is_empty() {
            None
        } else {
            Some(self.app_asar_path.trim().to_string())
        };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy_label = Some(if connect {
            "Mem-patch app.asar...".into()
        } else {
            "Memulihkan app.asar...".into()
        });
        self.rt_handle.spawn_blocking(move || {
            let r = set_antigravity_app(port, connect, manual.as_deref());
            let outcome = if !r.found {
                Err("File resources/app.asar tidak ditemukan. Gunakan tombol Browse untuk memilihnya manual.".into())
            } else if !r.ok {
                Err(r.results.iter().map(|x| x.message.as_str()).collect::<Vec<_>>().join("\n"))
            } else {
                Ok(r.results.iter().map(|x| x.message.as_str()).collect::<Vec<_>>().join("\n"))
            };
            let _ = tx.send(BgResult::AppPatchDone(outcome));
            ctx.request_repaint();
        });
    }

    fn poll_results(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.rx.try_recv() {
            match res {
                BgResult::ModelsFetched(Ok(list), silent) => {
                    if !silent {
                        self.busy_label = None;
                    }
                    let count = list.len();
                    self.models = list;
                    if self.default_model.trim().is_empty() {
                        if let Some(first) = self.models.first() {
                            self.default_model = first.clone();
                        }
                    }
                    if !silent {
                        self.set_notice(
                            if count > 0 {
                                format!("Koneksi berhasil — {count} model ditemukan. Klik kolom Model untuk memilih.")
                            } else {
                                "Endpoint merespons (daftar model kosong, ketik manual).".into()
                            },
                            NoticeKind::Ok,
                        );
                    }
                }
                BgResult::ModelsFetched(Err(e), silent) => {
                    if !silent {
                        self.busy_label = None;
                        self.set_notice(e, NoticeKind::Err);
                    }
                }
                BgResult::TestChatDone(Ok((model, reply, ms))) => {
                    self.busy_label = None;
                    let shown = if reply.is_empty() { "(kosong)".to_string() } else { reply };
                    self.set_notice(
                        format!("Tes chat berhasil ({ms}ms) · {model}\nBalasan: {shown}"),
                        NoticeKind::Ok,
                    );
                }
                BgResult::TestChatDone(Err(e)) => {
                    self.busy_label = None;
                    self.set_notice(e, NoticeKind::Err);
                }
                BgResult::ConnectDone(res) => {
                    self.busy_label = None;
                    match res {
                        Ok(msg) => self.set_notice(msg, NoticeKind::Ok),
                        Err(e) => self.set_notice(e, NoticeKind::Err),
                    }
                    self.trigger_status_refresh(ctx);
                }
                BgResult::AppPatchDone(res) => {
                    self.busy_label = None;
                    match res {
                        Ok(msg) => self.set_notice(msg, NoticeKind::Ok),
                        Err(e) => self.set_notice(e, NoticeKind::Err),
                    }
                    self.trigger_status_refresh(ctx);
                }
                BgResult::StatusRefreshed(ag, app) => {
                    self.ag_status = ag;
                    if self.app_asar_path.trim().is_empty() {
                        if let Some(f) = app.files.first() {
                            self.app_asar_path = f.file.clone();
                        }
                    }
                    self.app_status = app;
                }
            }
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            // Brand logo mark (painted cleanly to match icon.ico)
            let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            paint_brand_mark(ui.painter(), logo_rect);

            ui.add_space(4.0);
            ui.label(
                RichText::new("AGY Bridge")
                    .size(15.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                RichText::new(format!("v{APP_VERSION}"))
                    .size(11.0)
                    .color(TEXT_DIM),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Status pill (rightmost)
                let server_err = self.state.server_error.read().unwrap().clone();
                let is_connected = self.ag_status.connected || self.app_status.connected;
                let is_partial = self.ag_status.env_managed
                    && (self.ag_status.settings_connected ^ self.ag_status.env_connected);

                let (pill_bg, pill_fg, pill_text) = if server_err.is_some() {
                    (PILL_ERR_BG, PILL_ERR_FG, "Port sibuk")
                } else if is_connected {
                    (PILL_ON_BG, PILL_ON_FG, "Terhubung")
                } else if is_partial {
                    (PILL_WARN_BG, PILL_WARN_FG, "Setengah")
                } else {
                    (BG_SURFACE, TEXT_MUTED, "Terputus")
                };

                let pill_galley = ui.painter().layout_no_wrap(
                    pill_text.to_string(),
                    FontId::proportional(11.0),
                    pill_fg,
                );
                let pill_w = 10.0 + 7.0 + 5.0 + pill_galley.size().x + 10.0;
                let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, 24.0), Sense::hover());
                ui.painter().rect_filled(pill_rect, Rounding::same(99.0), pill_bg);
                let py = pill_rect.center().y;
                ui.painter()
                    .circle_filled(Pos2::new(pill_rect.min.x + 13.5, py), 3.2, pill_fg);
                ui.painter().galley(
                    Pos2::new(pill_rect.min.x + 22.0, py - pill_galley.size().y * 0.5),
                    pill_galley,
                    pill_fg,
                );

                ui.add_space(4.0);

                // Always-on-top pin icon button
                let pin_size = Vec2::splat(26.0);
                let (pin_rect, pin_resp) = ui.allocate_exact_size(pin_size, Sense::click());
                let pin_bg = if self.always_on_top {
                    BTN_PRIMARY_BG
                } else if pin_resp.hovered() {
                    BG_HOVER
                } else {
                    BG_SURFACE
                };
                let pin_fg = if self.always_on_top {
                    BTN_PRIMARY_FG
                } else if pin_resp.hovered() {
                    TEXT_PRIMARY
                } else {
                    TEXT_MUTED
                };
                ui.painter().circle_filled(pin_rect.center(), 13.0, pin_bg);
                paint_pin_icon(ui.painter(), pin_rect.center(), pin_fg, self.always_on_top);
                if pin_resp.clicked() {
                    self.always_on_top = !self.always_on_top;
                    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.always_on_top {
                        WindowLevel::AlwaysOnTop
                    } else {
                        WindowLevel::Normal
                    }));
                }
                pin_resp.on_hover_text(if self.always_on_top {
                    "Selalu di atas: aktif (klik untuk matikan)"
                } else {
                    "Pin jendela agar selalu di atas"
                });
            });
        });
    }

    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        let req_count = self.state.snapshot_requests(25).len();
        let mapped_count = self
            .model_map
            .values()
            .filter(|v| !v.trim().is_empty())
            .count();

        Frame::none()
            .fill(BG_SURFACE_ALT)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(99.0))
            .inner_margin(Margin::same(3.0))
            .show(ui, |ui| {
                ui.columns(3, |cols| {
                    tab_pill(&mut cols[0], "Utama", self.tab == Tab::Main, || {
                        self.tab = Tab::Main;
                        self.open_combo = None;
                    });
                    let map_label = if mapped_count > 0 {
                        format!("Mapping ({mapped_count})")
                    } else {
                        "Mapping".to_string()
                    };
                    tab_pill(&mut cols[1], &map_label, self.tab == Tab::Mapping, || {
                        self.tab = Tab::Mapping;
                        self.open_combo = None;
                    });
                    let log_label = if req_count > 0 {
                        format!("App & Log ({req_count})")
                    } else {
                        "App & Log".to_string()
                    };
                    tab_pill(&mut cols[2], &log_label, self.tab == Tab::AppAndLog, || {
                        self.tab = Tab::AppAndLog;
                        self.open_combo = None;
                    });
                });
            });
    }

    fn render_notice(&mut self, ui: &mut egui::Ui) {
        if let Some(err) = self.state.server_error.read().unwrap().clone() {
            Frame::none()
                .fill(PILL_ERR_BG)
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::symmetric(11.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(err).size(11.5).color(PILL_ERR_FG));
                });
            ui.add_space(6.0);
        }

        let mut dismiss = false;
        if let Some(notice) = &self.notice {
            let (bg, fg) = match notice.kind {
                NoticeKind::Ok => (PILL_ON_BG, PILL_ON_FG),
                NoticeKind::Err => (PILL_ERR_BG, PILL_ERR_FG),
                NoticeKind::Info => (BG_SURFACE, TEXT_PRIMARY),
            };
            Frame::none()
                .fill(bg)
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::symmetric(11.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 22.0).max(120.0));
                            ui.label(RichText::new(&notice.text).size(11.5).color(fg));
                        });
                        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(13.0).color(fg))
                                        .frame(false),
                                )
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        if dismiss {
            self.notice = None;
        }
    }

    fn render_model_combo(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        combo_id: &str,
        value: &mut String,
        placeholder: &str,
    ) {
        let is_open = self.open_combo.as_deref() == Some(combo_id);
        let width = ui.available_width();
        let mut trigger_rect = Rect::NOTHING;

        Frame::none()
            .fill(if is_open { BG_HOVER } else { BG_SURFACE })
            .stroke(Stroke::new(
                1.0_f32,
                if is_open { BORDER_FOCUS } else { BORDER_SUBTLE },
            ))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::symmetric(10.0, 4.0))
            .show(ui, |ui| {
                ui.set_width((width - 22.0).max(100.0));
                ui.horizontal(|ui| {
                    let edit_w = (ui.available_width() - 26.0).max(80.0);
                    ui.add_sized(
                        [edit_w, 26.0],
                        TextEdit::singleline(value)
                            .hint_text(RichText::new(placeholder).color(TEXT_DIM))
                            .frame(false)
                            .font(FontId::proportional(13.0)),
                    );
                    let (btn_rect, btn_resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                    paint_chevron(
                        ui.painter(),
                        btn_rect.center(),
                        if btn_resp.hovered() || is_open { TEXT_PRIMARY } else { TEXT_DIM },
                        is_open,
                    );
                    if btn_resp.clicked() {
                        if is_open {
                            self.open_combo = None;
                        } else {
                            self.open_combo = Some(combo_id.to_string());
                            self.combo_search.clear();
                        }
                    }
                    btn_resp.on_hover_text(if self.models.is_empty() {
                        "Klik Tes Koneksi dulu untuk memuat daftar model"
                    } else {
                        "Pilih dari daftar model"
                    });
                });
                trigger_rect = ui.min_rect().expand2(Vec2::new(11.0, 5.0));
            });

        if is_open {
            let screen = ctx.screen_rect();
            let menu_w = trigger_rect.width().max(260.0);
            let space_below = screen.max.y - trigger_rect.max.y - 14.0;
            let menu_max_h = 215.0_f32;
            let open_up = space_below < 150.0 && trigger_rect.min.y > 210.0;
            let pos = if open_up {
                Pos2::new(trigger_rect.min.x, (trigger_rect.min.y - menu_max_h - 6.0).max(8.0))
            } else {
                Pos2::new(trigger_rect.min.x, trigger_rect.max.y + 6.0)
            };

            let area_resp = egui::Area::new(Id::new(("combo_popup", combo_id)))
                .order(Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 56, 64)))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(Margin::same(7.0))
                        .shadow(egui::epaint::Shadow {
                            offset: Vec2::new(0.0, 6.0),
                            blur: 18.0,
                            spread: 0.0,
                            color: Color32::from_black_alpha(160),
                        })
                        .show(ui, |ui| {
                            ui.set_width((menu_w - 16.0).max(240.0));
                            // Search bar inside menu
                            Frame::none()
                                .fill(BG_SURFACE_ALT)
                                .rounding(Rounding::same(99.0))
                                .inner_margin(Margin::symmetric(10.0, 5.0))
                                .show(ui, |ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.combo_search)
                                            .desired_width(ui.available_width())
                                            .hint_text(RichText::new("Cari nama atau id model...").color(TEXT_DIM))
                                            .frame(false)
                                            .font(FontId::proportional(12.0)),
                                    );
                                });
                            ui.add_space(5.0);

                            let query = self.combo_search.trim().to_ascii_lowercase();
                            let filtered: Vec<&String> = self
                                .models
                                .iter()
                                .filter(|m| query.is_empty() || m.to_ascii_lowercase().contains(&query))
                                .take(250)
                                .collect();

                            if self.models.is_empty() {
                                ui.add_space(8.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("Belum ada daftar model.\nKlik 'Tes Koneksi' dulu atau ketik manual.")
                                            .size(11.5)
                                            .color(TEXT_DIM),
                                    );
                                });
                                ui.add_space(8.0);
                            } else if filtered.is_empty() {
                                ui.add_space(8.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("Tidak ada hasil").size(12.0).color(TEXT_DIM));
                                });
                                ui.add_space(8.0);
                            } else {
                                ScrollArea::vertical()
                                    .max_height(155.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        for m in filtered {
                                            let selected = value == m;
                                            let item_btn = egui::Button::new(
                                                RichText::new(m)
                                                    .size(12.5)
                                                    .color(if selected { Color32::WHITE } else { TEXT_PRIMARY }),
                                            )
                                            .fill(if selected { BG_ACTIVE } else { Color32::TRANSPARENT })
                                            .rounding(Rounding::same(8.0))
                                            .min_size(Vec2::new(ui.available_width(), 28.0));
                                            if ui.add(item_btn).clicked() {
                                                *value = m.clone();
                                                self.open_combo = None;
                                            }
                                        }
                                    });
                            }
                        });
                });

            // Close popup on Escape or click outside
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.open_combo = None;
            } else if ctx.input(|i| i.pointer.any_click()) {
                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                    if !area_resp.response.rect.contains(pos) && !trigger_rect.contains(pos) {
                        self.open_combo = None;
                    }
                }
            }
        }
    }

    fn render_main_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy_label.is_some();

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
        // Top form fields (compact layout)
        field_label(ui, "Base URL (OpenAI-compatible)");
        styled_text_input(ui, &mut self.base_url, "https://example.com/v1", false);
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            field_label(ui, "API Key");
            if self.has_saved_key && self.api_key_input.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("● tersimpan").size(10.5).color(PILL_ON_FG));
                });
            }
        });
        {
            let width = ui.available_width();
            Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::symmetric(10.0, 4.0))
                .show(ui, |ui| {
                    ui.set_width((width - 22.0).max(100.0));
                    ui.horizontal(|ui| {
                        let edit_w = (ui.available_width() - 48.0).max(80.0);
                        let hint = if self.has_saved_key {
                            "Tersimpan (kosongkan jika tidak ganti)"
                        } else {
                            "sk-..."
                        };
                        ui.add_sized(
                            [edit_w, 26.0],
                            TextEdit::singleline(&mut self.api_key_input)
                                .password(!self.show_api_key)
                                .hint_text(RichText::new(hint).color(TEXT_DIM))
                                .frame(false)
                                .font(FontId::proportional(13.0)),
                        );
                        let toggle_lbl = if self.show_api_key { "Tutup" } else { "Lihat" };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(toggle_lbl).size(11.0).color(TEXT_MUTED))
                                    .fill(BG_SURFACE_ALT)
                                    .rounding(Rounding::same(99.0)),
                            )
                            .clicked()
                        {
                            self.show_api_key = !self.show_api_key;
                        }
                    });
                });
        }
        if !self.api_key_input.trim().is_empty() {
            self.clear_api_key = false;
        }
        if let Some((old_o, new_o)) = self.host_change_origins() {
            ui.add_space(4.0);
            Frame::none()
                .fill(PILL_WARN_BG)
                .rounding(Rounding::same(8.0))
                .inner_margin(Margin::symmetric(9.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let warn_text = if self.has_saved_key && self.api_key_input.trim().is_empty() && !self.clear_api_key {
                        format!("Host berubah ({old_o} -> {new_o}). API key lama tidak dikirim ke host baru — isi key baru atau centang Tanpa API key.")
                    } else {
                        format!("Host tujuan baru: {new_o} (sebelumnya {old_o}).")
                    };
                    ui.label(RichText::new(warn_text).size(11.0).color(PILL_WARN_FG));
                });
        }
        if self.has_saved_key {
            ui.add_space(3.0);
            ui.checkbox(
                &mut self.clear_api_key,
                RichText::new("Tanpa API key (hapus key tersimpan)").size(11.0).color(TEXT_MUTED),
            );
        }
        if let Some((pending_action, old_o, new_o)) = self.pending_host_confirm.clone() {
            ui.add_space(5.0);
            Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, PILL_WARN_FG))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let action_lbl = match pending_action {
                        PendingHostAction::SaveConfig => "simpan config",
                        PendingHostAction::FetchModels => "Tes Koneksi",
                        PendingHostAction::TestChat => "Tes Chat",
                        PendingHostAction::ConnectIde => "Hubungkan IDE",
                    };
                    let key_note = if !self.api_key_input.trim().is_empty() {
                        "API key baru akan dikirim ke host tujuan ini."
                    } else {
                        "Tidak ada API key yang akan dikirim."
                    };
                    ui.label(
                        RichText::new(format!("Konfirmasi {action_lbl} ke host baru:\n{old_o} -> {new_o}\n{key_note}"))
                            .size(11.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        if full_pill_btn(&mut cols[0], "Lanjutkan", BTN_PRIMARY_BG, BTN_PRIMARY_HOV, BTN_PRIMARY_FG, 28.0, !busy, false) {
                            self.execute_confirmed_action(pending_action, ctx);
                        }
                        if secondary_pill_btn(&mut cols[1], "Batal", true) {
                            self.pending_host_confirm = None;
                        }
                    });
                });
        }
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            field_label(ui, "Model Default");
            if !self.models.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} tersedia", self.models.len()))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                });
            }
        });
        let mut model_val = self.default_model.clone();
        self.render_model_combo(
            ui,
            ctx,
            "default_model",
            &mut model_val,
            if self.models.is_empty() {
                "Ketik model atau klik Tes Koneksi"
            } else {
                "Pilih atau ketik nama model"
            },
        );
        self.default_model = model_val;

        ui.add_space(10.0);

        // Quick action row: Tes Koneksi | Tes Chat | Simpan
        ui.columns(3, |cols| {
            if secondary_pill_btn(&mut cols[0], "Tes Koneksi", !busy) {
                self.request_host_confirmed_action(PendingHostAction::FetchModels, ctx);
            }
            if secondary_pill_btn(&mut cols[1], "Tes Chat", !busy) {
                self.request_host_confirmed_action(PendingHostAction::TestChat, ctx);
            }
            if secondary_pill_btn(&mut cols[2], "Simpan", !busy) {
                self.request_host_confirmed_action(PendingHostAction::SaveConfig, ctx);
            }
        });

        if let Some(lbl) = &self.busy_label {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(lbl).size(11.5).color(TEXT_MUTED));
            });
        }

        // Dock primary buttons to bottom
        let remaining = ui.available_height();
        let bottom_block_h = 166.0;
        if remaining > bottom_block_h {
            ui.add_space(remaining - bottom_block_h);
        } else {
            ui.add_space(14.0);
        }

        // Big Connect / Disconnect button
        let connected = self.ag_status.connected;
        let can_connect = connected || !self.base_url.trim().is_empty();
        if connected {
            if full_pill_btn(
                ui,
                "Putuskan",
                BTN_DANGER_BG,
                BTN_DANGER_HOV,
                BTN_DANGER_FG,
                40.0,
                !busy,
                false,
            ) {
                self.trigger_connect_toggle(false, ctx);
            }
        } else if full_pill_btn(
            ui,
            "Hubungkan",
            BTN_PRIMARY_BG,
            BTN_PRIMARY_HOV,
            BTN_PRIMARY_FG,
            40.0,
            !busy && can_connect,
            false,
        ) {
            self.request_host_confirmed_action(PendingHostAction::ConnectIde, ctx);
        }

        ui.add_space(8.0);

        // Buka Antigravity IDE (gray pill)
        if full_pill_btn(
            ui,
            "Buka Antigravity IDE",
            BTN_GRAY_BG,
            BTN_GRAY_HOV,
            BTN_GRAY_FG,
            38.0,
            !busy,
            true,
        ) {
            let port = self.state.cfg.read().unwrap().port;
            match open_antigravity_ide(port) {
                Ok(m) => self.set_notice(m, NoticeKind::Ok),
                Err(e) => self.set_notice(e, NoticeKind::Err),
            }
        }

        ui.add_space(8.0);

        // Buka Antigravity App (white pill)
        if full_pill_btn(
            ui,
            "Buka Antigravity",
            BTN_WHITE_BG,
            BTN_WHITE_HOV,
            BTN_WHITE_FG,
            38.0,
            !busy,
            true,
        ) {
            let port = self.state.cfg.read().unwrap().port;
            match open_antigravity_app(port) {
                Ok(m) => self.set_notice(m, NoticeKind::Ok),
                Err(e) => self.set_notice(e, NoticeKind::Err),
            }
        }

        ui.add_space(10.0);

        // Pulsing bottom service indicator
        self.render_service_indicator(ui, ctx);
        });
    }

    fn render_service_indicator(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let port = self.state.cfg.read().unwrap().port;
        let is_connected = self.ag_status.connected || self.app_status.connected;
        let is_live = self
            .state
            .activity_age_ms()
            .map(|age| age < 2500)
            .unwrap_or(false);

        let base_color = if is_connected {
            SERVICE_CUSTOM
        } else {
            SERVICE_GOOGLE
        };
        let alpha = if is_live {
            let t = self.started_at.elapsed().as_secs_f32();
            let wave = ((t * std::f32::consts::TAU / 0.9).sin() + 1.0) * 0.5;
            ctx.request_repaint_after(Duration::from_millis(50));
            0.38 + 0.62 * wave
        } else if is_connected {
            0.78
        } else {
            0.52
        };

        let color = Color32::from_rgba_unmultiplied(
            base_color.r(),
            base_color.g(),
            base_color.b(),
            (alpha * 255.0) as u8,
        );
        let label = if is_connected {
            format!("Layanan Custom · 127.0.0.1:{port}")
        } else {
            "Layanan Google (Terputus)".to_string()
        };

        let font = FontId::proportional(11.5);
        let galley = ui.painter().layout_no_wrap(label, font, color);
        let total_w = 8.0 + 6.0 + galley.size().x;
        let row_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 18.0), Sense::hover());
        let start_x = rect.center().x - total_w * 0.5;
        let cy = rect.center().y;
        ui.painter().circle_filled(Pos2::new(start_x + 4.0, cy), 3.6, color);
        ui.painter().galley(
            Pos2::new(start_x + 14.0, cy - galley.size().y * 0.5),
            galley,
            color,
        );
    }

    fn render_mapping_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            RichText::new("Pilih model endpoint untuk tiap pilihan dropdown Antigravity. Kosongkan = ikuti model default.")
                .size(11.5)
                .color(TEXT_MUTED),
        );
        ui.add_space(8.0);

        let scroll_h = (ui.available_height() - 56.0).max(180.0);
        ScrollArea::vertical()
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (pid, human_name) in PLACEHOLDERS {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(*human_name).size(12.5).strong().color(TEXT_PRIMARY));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(*pid)
                                    .font(FontId::monospace(10.0))
                                    .color(TEXT_DIM),
                            );
                        });
                    });
                    let mut val = self.model_map.get(*pid).cloned().unwrap_or_default();
                    self.render_model_combo(
                        ui,
                        ctx,
                        pid,
                        &mut val,
                        "Ikuti model default",
                    );
                    self.model_map.insert((*pid).to_string(), val);
                    ui.add_space(8.0);
                }
            });

        ui.add_space(8.0);
        let busy = self.busy_label.is_some();
        ui.columns(2, |cols| {
            if secondary_pill_btn(&mut cols[0], "Kosongkan Semua", !busy) {
                for v in self.model_map.values_mut() {
                    v.clear();
                }
                self.set_notice("Semua pemetaan dikosongkan. Klik Simpan Pemetaan untuk menerapkan.", NoticeKind::Info);
            }
            if full_pill_btn(
                &mut cols[1],
                "Simpan Pemetaan",
                BTN_PRIMARY_BG,
                BTN_PRIMARY_HOV,
                BTN_PRIMARY_FG,
                34.0,
                !busy,
                false,
            ) {
                if self.host_change_origins().is_some() {
                    self.tab = Tab::Main;
                    self.request_host_confirmed_action(PendingHostAction::SaveConfig, ctx);
                } else if let Err(e) = self.save_current_config(true) {
                    self.set_notice(e, NoticeKind::Err);
                }
            }
        });
    }

    fn render_app_and_log_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy_label.is_some();

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Card 1: Antigravity App (app.asar) patcher
                card_frame(ui, "Antigravity App (Patch app.asar)", |ui| {
                    ui.horizontal(|ui| {
                        let (dot_c, st_txt) = if !self.app_status.found {
                            (PILL_WARN_FG, "app.asar tidak ditemukan otomatis")
                        } else if self.app_status.connected {
                            (PILL_ON_FG, "Terhubung (endpoint ter-patch)")
                        } else {
                            (TEXT_MUTED, "Belum ter-patch (asli)")
                        };
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, dot_c);
                        ui.label(RichText::new(st_txt).size(12.0).color(TEXT_PRIMARY));
                    });
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        let edit_w = (ui.available_width() - 78.0).max(120.0);
                        Frame::none()
                            .fill(BG_SURFACE_ALT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(8.0, 4.0))
                            .show(ui, |ui| {
                                ui.add_sized(
                                    [edit_w, 24.0],
                                    TextEdit::singleline(&mut self.app_asar_path)
                                        .hint_text(RichText::new("Path resources/app.asar...").color(TEXT_DIM))
                                        .frame(false)
                                        .font(FontId::monospace(11.0)),
                                );
                            });
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Browse").size(12.0).color(TEXT_PRIMARY))
                                    .fill(BTN_GRAY_BG)
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(66.0, 32.0)),
                            )
                            .clicked()
                        {
                            if let Some(picked) = rfd::FileDialog::new()
                                .add_filter("Electron ASAR", &["asar"])
                                .set_title("Pilih resources/app.asar Antigravity")
                                .pick_file()
                            {
                                self.app_asar_path = picked.to_string_lossy().into_owned();
                                self.trigger_status_refresh(ctx);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.columns(2, |cols| {
                        if full_pill_btn(
                            &mut cols[0],
                            "Hubungkan App",
                            BTN_PRIMARY_BG,
                            BTN_PRIMARY_HOV,
                            BTN_PRIMARY_FG,
                            34.0,
                            !busy,
                            false,
                        ) {
                            self.trigger_app_patch(true, ctx);
                        }
                        if full_pill_btn(
                            &mut cols[1],
                            "Putuskan App",
                            BTN_DANGER_BG,
                            BTN_DANGER_HOV,
                            BTN_DANGER_FG,
                            34.0,
                            !busy,
                            false,
                        ) {
                            self.trigger_app_patch(false, ctx);
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Tutup Antigravity App dulu sebelum patch. Backup asli (.ag-bridge-backup) dibuat otomatis.")
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                });

                ui.add_space(10.0);

                // Card 2: System diagnostics
                let cfg = self.state.cfg.read().unwrap().clone();
                card_frame(ui, "Info Bridge & Sistem", |ui| {
                    kv_row(ui, "Alamat lokal", &format!("http://{}:{}", cfg.host, cfg.port));
                    kv_row(
                        ui,
                        "IDE settings.json",
                        if !self.ag_status.found {
                            "Tidak ditemukan"
                        } else if self.ag_status.settings_connected {
                            "Terhubung"
                        } else {
                            "Standar"
                        },
                    );
                    if self.ag_status.env_managed {
                        kv_row(
                            ui,
                            "CLOUD_CODE_URL",
                            self.ag_status.env_url.as_deref().unwrap_or("(tidak disetel)"),
                        );
                    }
                    kv_row(ui, "File config", &self.state.config_file.to_string_lossy());
                    ui.add_space(6.0);
                    if secondary_pill_btn(ui, "Buka Folder Config", true) {
                        if let Some(dir) = self.state.config_file.parent() {
                            let _ = Command::new("explorer.exe").arg(dir).spawn();
                        }
                    }
                });

                ui.add_space(10.0);

                // Card 3: Live recent requests
                let logs = self.state.snapshot_requests(15);
                card_frame(ui, "Aktivitas Request Terakhir", |ui| {
                    if logs.is_empty() {
                        ui.label(
                            RichText::new("Belum ada request chat masuk ke bridge.")
                                .size(11.5)
                                .color(TEXT_DIM),
                        );
                    } else {
                        for entry in &logs {
                            Frame::none()
                                .fill(BG_SURFACE_ALT)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(Margin::symmetric(9.0, 6.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let short_ts = entry
                                            .ts
                                            .split('T')
                                            .nth(1)
                                            .and_then(|t| t.get(..8))
                                            .unwrap_or(&entry.ts);
                                        let req_m = if entry.requested_model.is_empty() {
                                            "-"
                                        } else {
                                            entry.requested_model.as_str()
                                        };
                                        ui.label(
                                            RichText::new(format!("{short_ts}  {req_m} -> {}", entry.target_model))
                                                .font(FontId::monospace(10.5))
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let ok = (200..300).contains(&entry.status);
                                            let (bg, fg) = if ok {
                                                (PILL_ON_BG, PILL_ON_FG)
                                            } else {
                                                (PILL_ERR_BG, PILL_ERR_FG)
                                            };
                                            Frame::none()
                                                .fill(bg)
                                                .rounding(Rounding::same(99.0))
                                                .inner_margin(Margin::symmetric(6.0, 1.5))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!("{} · {}ms", entry.status, entry.latency_ms))
                                                            .font(FontId::monospace(10.0))
                                                            .strong()
                                                            .color(fg),
                                                    );
                                                });
                                        });
                                    });
                                    if let Some(err) = &entry.error {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(err)
                                                .font(FontId::monospace(10.5))
                                                .color(PILL_ERR_FG),
                                        );
                                    }
                                });
                            ui.add_space(5.0);
                        }
                        if secondary_pill_btn(ui, "Bersihkan Log", true) {
                            self.state.clear_requests();
                        }
                    }
                });
            });
    }
}

impl eframe::App for AgBridgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_results(ctx);

        // Periodic lightweight status refresh (every 3 seconds)
        if self.last_status_poll.elapsed() >= Duration::from_secs(3) {
            self.trigger_status_refresh(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(700));

        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(BG_APP)
                    .inner_margin(Margin::symmetric(16.0, 14.0)),
            )
            .show(ctx, |ui| {
                self.render_header(ui, ctx);
                ui.add_space(10.0);
                self.render_tabs(ui);
                ui.add_space(10.0);
                self.render_notice(ui);

                match self.tab {
                    Tab::Main => self.render_main_tab(ui, ctx),
                    Tab::Mapping => self.render_mapping_tab(ui, ctx),
                    Tab::AppAndLog => self.render_app_and_log_tab(ui, ctx),
                }
            });
    }
}

fn configure_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), FontData::from_owned(bytes));
        if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
            fam.insert(0, "segoe_ui".to_owned());
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), FontData::from_owned(bytes));
        if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
            fam.insert(0, "consolas".to_owned());
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    let mut v = egui::Visuals::dark();
    v.window_fill = BG_APP;
    v.panel_fill = BG_APP;
    v.extreme_bg_color = BG_SURFACE_ALT;
    v.faint_bg_color = BG_SURFACE;
    v.override_text_color = Some(TEXT_PRIMARY);
    v.selection.bg_fill = Color32::from_rgb(37, 100, 63);
    v.selection.stroke = Stroke::new(1.0_f32, BORDER_FOCUS);
    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.rounding = Rounding::same(10.0);
    v.widgets.inactive.bg_fill = BG_SURFACE;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.rounding = Rounding::same(10.0);
    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(63, 63, 70));
    v.widgets.hovered.rounding = Rounding::same(10.0);
    v.widgets.active.bg_fill = BG_ACTIVE;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, BORDER_FOCUS);
    v.widgets.active.rounding = Rounding::same(10.0);
    style.visuals = v;
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    ctx.set_style(style);
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(TEXT_MUTED));
    ui.add_space(1.0);
}

fn styled_text_input(ui: &mut egui::Ui, val: &mut String, hint: &str, password: bool) {
    let width = ui.available_width();
    Frame::none()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(10.0, 4.0))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(100.0));
            ui.add_sized(
                [ui.available_width(), 26.0],
                TextEdit::singleline(val)
                    .password(password)
                    .hint_text(RichText::new(hint).color(TEXT_DIM))
                    .frame(false)
                    .font(FontId::proportional(13.0)),
            );
        });
}

fn tab_pill(ui: &mut egui::Ui, label: &str, active: bool, on_click: impl FnOnce()) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let fill = if active {
        BG_ACTIVE
    } else if resp.hovered() {
        BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active || resp.hovered() { TEXT_PRIMARY } else { TEXT_MUTED };
    ui.painter().rect_filled(rect, Rounding::same(99.0), fill);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(12.0), fg);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    if resp.clicked() {
        on_click();
    }
}

fn secondary_pill_btn(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 32.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let fill = if !enabled {
        BG_SURFACE_ALT
    } else if resp.is_pointer_button_down_on() {
        BG_ACTIVE
    } else if resp.hovered() {
        BG_HOVER
    } else {
        BG_SURFACE
    };
    let fg = if enabled { TEXT_PRIMARY } else { TEXT_DIM };
    ui.painter().rect_filled(rect, Rounding::same(99.0), fill);
    ui.painter().rect_stroke(
        rect,
        Rounding::same(99.0),
        Stroke::new(1.0_f32, if enabled && resp.hovered() { Color32::from_rgb(63, 63, 70) } else { BORDER_SUBTLE }),
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(12.0), fg);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    enabled && resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn full_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    height: f32,
    enabled: bool,
    with_ag_mark: bool,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, height),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let fill = if !enabled {
        Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 120)
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 215)
    } else if resp.hovered() {
        hover_bg
    } else {
        bg
    };
    let text_color = if enabled {
        fg
    } else {
        Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 130)
    };
    ui.painter().rect_filled(rect, Rounding::same(99.0), fill);

    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let icon_gap = if with_ag_mark { 20.0 } else { 0.0 };
    let total_w = galley.size().x + icon_gap;
    let start_x = rect.center().x - total_w * 0.5;

    if with_ag_mark {
        let icon_center = Pos2::new(start_x + 7.0, rect.center().y);
        paint_ag_glyph(ui.painter(), icon_center, text_color);
    }
    ui.painter().galley(
        Pos2::new(start_x + icon_gap, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    enabled && resp.clicked()
}

fn card_frame(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    Frame::none()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(14.0))
        .inner_margin(Margin::same(13.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title.to_uppercase()).size(10.5).strong().color(TEXT_DIM));
            ui.add_space(7.0);
            body(ui);
        });
}

fn kv_row(ui: &mut egui::Ui, key: &str, val: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(11.5).color(TEXT_MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(val)
                    .font(FontId::monospace(10.5))
                    .color(TEXT_PRIMARY),
            );
        });
    });
}

fn paint_brand_mark(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(20, 22, 26));
    painter.rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, Color32::from_rgb(50, 56, 66)));
    let c = rect.center();
    let r = rect.width() * 0.28;
    // Arch segments
    let mut pts = Vec::with_capacity(9);
    for i in 0..=8 {
        let ang = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
        pts.push(Pos2::new(c.x + ang.cos() * r, c.y + 3.0 + ang.sin() * r));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(2.0_f32, PILL_ON_FG)));
    painter.line_segment(
        [Pos2::new(c.x - r - 1.5, c.y + 3.0), Pos2::new(c.x + r + 1.5, c.y + 3.0)],
        Stroke::new(1.6_f32, Color32::from_rgb(212, 212, 216)),
    );
    painter.circle_filled(Pos2::new(c.x - r, c.y + 3.0), 2.0, Color32::WHITE);
    painter.circle_filled(Pos2::new(c.x + r, c.y + 3.0), 2.0, Color32::WHITE);
    painter.circle_filled(Pos2::new(c.x, c.y + 3.0 - r), 2.0, SERVICE_CUSTOM);
}

fn paint_pin_icon(painter: &egui::Painter, c: Pos2, color: Color32, active: bool) {
    let s = Stroke::new(1.5_f32, color);
    // Clean pushpin silhouette
    painter.line_segment([Pos2::new(c.x - 3.5, c.y - 4.0), Pos2::new(c.x + 3.5, c.y - 4.0)], s);
    painter.line_segment([Pos2::new(c.x - 2.3, c.y - 4.0), Pos2::new(c.x - 3.5, c.y + 1.0)], s);
    painter.line_segment([Pos2::new(c.x + 2.3, c.y - 4.0), Pos2::new(c.x + 3.5, c.y + 1.0)], s);
    painter.line_segment([Pos2::new(c.x - 4.2, c.y + 1.0), Pos2::new(c.x + 4.2, c.y + 1.0)], s);
    painter.line_segment([Pos2::new(c.x, c.y + 1.0), Pos2::new(c.x, c.y + 5.5)], s);
    if active {
        painter.circle_filled(Pos2::new(c.x, c.y - 1.5), 1.6, color);
    }
}

fn paint_chevron(painter: &egui::Painter, c: Pos2, color: Color32, up: bool) {
    let dy = if up { -2.2 } else { 2.2 };
    let pts = vec![
        Pos2::new(c.x - 4.0, c.y - dy),
        Pos2::new(c.x, c.y + dy),
        Pos2::new(c.x + 4.0, c.y - dy),
    ];
    painter.add(egui::Shape::line(pts, Stroke::new(1.6_f32, color)));
}

fn paint_ag_glyph(painter: &egui::Painter, c: Pos2, color: Color32) {
    // Minimal stylized "A" chevron (Antigravity emblem)
    let pts = vec![
        Pos2::new(c.x - 5.0, c.y + 4.5),
        Pos2::new(c.x, c.y - 5.0),
        Pos2::new(c.x + 5.0, c.y + 4.5),
    ];
    painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
    painter.line_segment(
        [Pos2::new(c.x - 2.6, c.y + 1.2), Pos2::new(c.x + 2.6, c.y + 1.2)],
        Stroke::new(1.5_f32, color),
    );
}
