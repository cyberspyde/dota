//! Transparent, click-through, always-on-top overlay plus the in-game menu.
//! Works with Dota in borderless-window mode (exclusive fullscreen draws over
//! every window).

use crate::{
    builds::{advise, BuildDb},
    coach::Coach,
    config::{self, Config},
    dota::FeedStatus,
    forms,
    map,
    net::NetConfig,
    setup,
    team::{Mate, Notifier, Severity, SharedTeam, Status, MAP_HALF},
    theme::{self, Theme},
};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use protocol::{engage_advice, hero_display, is_key_item, item_short, CalloutKind, ClientMsg, CoachingRole};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};

/// Tall enough for 5 detailed rows, alerts, radar and build help; the rest is transparent.
const H: f32 = 640.0;
const TITLE: &str = "cyberspyde overlay";
const MENU_W: f32 = 640.0;
const MENU_H: f32 = 600.0;

const MENU_GUTTER: i8 = 12;
const MENU_FOOTER_ROOM: f32 = 74.0;

fn menu_bounds(screen: Vec2, zoom: f32, saved: Vec2) -> (Vec2, Vec2) {
    let margin = Vec2::splat(12.0).min(screen * 0.05);
    let size = Vec2::new(MENU_W, MENU_H).min((screen - margin * 2.0) / zoom);
    let last = screen - size * zoom - margin;
    let position = if saved.x >= 0.0 && saved.y >= 0.0 {
        saved.max(margin).min(last)
    } else {
        (screen - size * zoom) / 2.0
    };
    (size, position / zoom)
}

fn menu_inset<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(MENU_GUTTER, 0))
        .show(ui, content)
}

fn menu_tabs(ui: &mut egui::Ui, t: &Theme, selected: &mut Tab) -> egui::Response {
    menu_inset(ui, |ui| {
        ui.horizontal(|ui| {
            const TABS: [(Tab, &str); 5] = [
                (Tab::General, "General"), (Tab::Look, "Look"), (Tab::Overlay, "Overlay"),
                (Tab::Hotkeys, "Hotkeys"), (Tab::About, "About"),
            ];
            let gap = 4.0;
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().button_padding.x = 7.0;
            let width = ((ui.available_width() - gap * (TABS.len() - 1) as f32) / TABS.len() as f32).max(1.0);
            for (tab, name) in TABS {
                let active = *selected == tab;
                let button = egui::Button::new(RichText::new(name).size(13.0).strong().color(if active { t.accent } else { t.muted }))
                    .fill(if active { t.accent.gamma_multiply(0.15) } else { t.track })
                    .stroke(Stroke::NONE)
                    .corner_radius(8.0);
                if ui.add_sized(Vec2::new(width, 32.0), button).clicked() {
                    *selected = tab;
                }
            }
        })
    }).response
}

fn menu_scroll<R>(ui: &mut egui::Ui, tab: Tab, content: impl FnOnce(&mut egui::Ui) -> R)
    -> egui::scroll_area::ScrollAreaOutput<egui::InnerResponse<R>>
{
    ui.scope(|ui| {
        // Keep the bar in the reserved right gutter without shifting the cards
        // between short tabs and scrollable ones.
        let scrollbar = &mut ui.spacing_mut().scroll;
        scrollbar.floating = true;
        scrollbar.floating_allocated_width = 0.0;
        scrollbar.bar_width = 6.0;
        let height = (ui.available_height() - MENU_FOOTER_ROOM).max(24.0);
        egui::ScrollArea::vertical()
            .id_salt(("settings-body", tab))
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .max_height(height)
            .show(ui, |ui| menu_inset(ui, content))
    }).inner
}

fn menu_footer(ui: &mut egui::Ui, t: &Theme, shortcut: &str) -> (bool, bool) {
    let mut done = false;
    let mut exit_app = false;
    ui.horizontal(|ui| {
        let size = Vec2::new(100.0, 34.0);
        let exit = egui::Button::new(RichText::new("Exit app").strong().color(t.bad)).corner_radius(8.0);
        if ui.add_sized(size, exit).on_hover_text("Close the overlay and stop the background connection").clicked() {
            exit_app = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = if t.light { Color32::WHITE } else { Color32::from_rgb(4, 16, 20) };
            let button = egui::Button::new(RichText::new("Done").strong().color(color))
                .fill(t.accent).corner_radius(8.0);
            if ui.add_sized(size, button).clicked() {
                done = true;
            }
            let hint = format!("{} opens settings", forms::key_label(shortcut));
            let center = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
            ui.with_layout(center, |ui| {
                ui.add(egui::Label::new(RichText::new(&hint).size(12.0).color(t.muted))
                    .truncate()).on_hover_text(hint);
            });
        });
    });
    (done, exit_app)
}


/// Click-through makes winit add WS_EX_LAYERED to the window, but it never
/// calls SetLayeredWindowAttributes, and Windows does not draw a layered
/// window that has none: the overlay renders but never reaches the screen.
/// Setting full window opacity makes it visible again; per-pixel
/// transparency still comes from the transparent GL surface.
#[cfg(windows)]
fn ensure_layered_visible() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetLayeredWindowAttributes, GetWindowLongPtrW, SetLayeredWindowAttributes, GWL_EXSTYLE,
        LWA_ALPHA, WS_EX_LAYERED,
    };
    thread_local! {
        static TITLE_W: Vec<u16> = TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    }
    TITLE_W.with(|t| unsafe {
        let hwnd = FindWindowW(std::ptr::null(), t.as_ptr());
        if hwnd.is_null() {
            return;
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED == 0 {
            return;
        }
        let (mut key, mut alpha, mut flags) = (0u32, 0u8, 0u32);
        if GetLayeredWindowAttributes(hwnd, &mut key, &mut alpha, &mut flags) == 0 {
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
    });
}

#[cfg(not(windows))]
fn ensure_layered_visible() {}

/// Opens a link in the default browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Callout(CalloutKind),
    Edit,
    Toggle,
    HoldBoard,
    Matchup,
    Menu,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tab {
    General,
    Look,
    Overlay,
    Hotkeys,
    About,
}

pub struct OverlayApp {
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    cfg: Config,
    cfg_path: PathBuf,
    team: SharedTeam,
    out: mpsc::Sender<ClientMsg>,
    net_tx: watch::Sender<NetConfig>,
    db: Arc<BuildDb>,
    hk: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    hk_map: HashMap<u32, Action>,
    hk_errors: Vec<String>,
    /// Number of bindings registered on the last attempt.
    hk_count: usize,
    edit: bool,
    hidden: bool,
    flash: Option<(String, Instant)>,
    coach: Coach,
    live_client: bool,
    duel_live: crate::duel_live::LiveDuel,
    coach_epoch: u64,
    had_live_cue: bool,
    voice: crate::voice::VoiceTracker,
    kokoro: Option<crate::voice::Kokoro>,
    voice_startup: Option<std::sync::mpsc::Receiver<std::io::Result<crate::voice::Kokoro>>>,
    voice_start_attempted: bool,
    voice_demo: bool,
    scenario: Option<crate::scenario::Scenario>,
    map_terrain: Option<egui::TextureHandle>,
    visibility: crate::visibility::VisibleHealth,
    role_override: Option<CoachingRole>,
    matchup_hero: Option<String>,
    board_held: bool,
    active_host_lan: bool,
    active_host_key: Option<String>,
    started: Instant,
    styled_theme: Option<String>,
    // Size currently applied to the window.
    applied: (f32, f32),
    applied_pos: (f32, f32),
    // Menu.
    menu_open: bool,
    menu_focus: bool,
    /// Last known menu window rectangle (UI points), saved when it closes.
    menu_rect: Option<Rect>,
    tab: Tab,
    show_key: bool,
    show_server: bool,
    host_edit: String,
    net_dirty: bool,
    keys_dirty: bool,
    /// The post-game card window.
    card: crate::postgame::CardView,
}

pub fn run(
    cfg: Config,
    cfg_path: PathBuf,
    team: SharedTeam,
    notify: Arc<Notifier>,
    out: mpsc::Sender<ClientMsg>,
    net_tx: watch::Sender<NetConfig>,
    db: Arc<BuildDb>,
    _enable_tray: bool,
    voice_demo: bool,
    scenario_demo: bool,
    comeback_demo: bool,
) -> eframe::Result<()> {
    let w = cfg.overlay.width();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if comeback_demo { crate::comeback::TITLE } else if scenario_demo { "Dota Team Link Simulator" } else { TITLE })
            .with_inner_size(if scenario_demo { [1100.0, 740.0] } else { [w * cfg.overlay.scale, H * cfg.overlay.scale] })
            .with_position([cfg.overlay.x, cfg.overlay.y])
            .with_decorations(scenario_demo)
            .with_transparent(!scenario_demo)
            .with_always_on_top()
            .with_mouse_passthrough(voice_demo || _enable_tray)
            .with_taskbar(scenario_demo)
            .with_resizable(scenario_demo)
            .with_icon(crate::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "cyberspyde overlay",
        opts,
        Box::new(move |cc| {
            crate::voice::set_enabled(voice_demo || cfg.overlay.voice_enabled);
            notify.set(cc.egui_ctx.clone());
            cc.egui_ctx.set_zoom_factor(cfg.overlay.scale);
            theme::style(&cc.egui_ctx, &theme::get(&cfg.overlay.theme));
            #[allow(unused_mut)]
            let mut app = OverlayApp::new(cfg, cfg_path, team, out, net_tx, db, !scenario_demo);
            app.live_client = _enable_tray;
            app.hidden = voice_demo || (!scenario_demo && _enable_tray);
            if scenario_demo {
                app.scenario = Some(if comeback_demo {
                    crate::scenario::Scenario::coach_with_progress(app.cfg_path.with_file_name("matchup-practice"))
                } else { crate::scenario::Scenario::default() });
                app.cfg.overlay.hide_visible_health = true;
                app.role_override = Some(CoachingRole::HardSupport);
            }
            app.voice_demo = voice_demo;
            #[cfg(windows)]
            if _enable_tray {
                match crate::tray::Tray::new(cc.egui_ctx.clone()) {
                    Ok(tray) => app.tray = Some(tray),
                    Err(e) => tracing::warn!("could not create tray icon: {e}"),
                }
            }
            Ok(Box::new(app))
        }),
    )
}

impl OverlayApp {
    fn new(cfg: Config, cfg_path: PathBuf, team: SharedTeam, out: mpsc::Sender<ClientMsg>, net_tx: watch::Sender<NetConfig>, db: Arc<BuildDb>, register_hotkeys: bool) -> Self {
        // Create the manager on the UI thread. The simulator leaves global keys
        // free so it can stay open while the player client is running.
        let (hk, err) = if register_hotkeys {
            match GlobalHotKeyManager::new() {
                Ok(m) => (Some(m), None),
                Err(e) => (None, Some(format!("hotkeys unavailable: {e}"))),
            }
        } else {
            (None, None)
        };
        let host_edit = setup::relay_host(&cfg.relay);
        let applied = (cfg.overlay.width(), cfg.overlay.scale);
        let applied_pos = (cfg.overlay.x, cfg.overlay.y);
        let active_host_lan = cfg.host_lan;
        let active_host_key = active_host_lan.then(|| cfg.key.clone());
        let duel_live = crate::duel_live::LiveDuel::new(cfg_path.with_extension("matchup-reviews"));
        let mut app = OverlayApp {
            #[cfg(windows)]
            tray: None,
            cfg,
            cfg_path,
            team,
            out,
            net_tx,
            db,
            hk,
            registered: Vec::new(),
            hk_map: HashMap::new(),
            hk_errors: err.into_iter().collect(),
            hk_count: 0,
            edit: false,
            hidden: false,
            voice_demo: false,
            scenario: None,
            map_terrain: None,
            visibility: Default::default(),
            role_override: None,
            matchup_hero: None,
            board_held: false,
            active_host_lan,
            active_host_key,
            flash: None,
            coach: Coach::default(),
            live_client: false,
            duel_live,
            coach_epoch: 0,
            had_live_cue: false,
            voice: crate::voice::VoiceTracker::default(),
            kokoro: None,
            voice_startup: None,
            voice_start_attempted: false,
            started: Instant::now(),
            styled_theme: None,
            applied,
            applied_pos,
            menu_open: false,
            menu_focus: false,
            menu_rect: None,
            // Debug aid for screenshots: CYBERSPYDE_MENU_TAB=look|overlay|hotkeys|about
            tab: match std::env::var("CYBERSPYDE_MENU_TAB").unwrap_or_default().as_str() {
                "look" => Tab::Look,
                "overlay" => Tab::Overlay,
                "hotkeys" => Tab::Hotkeys,
                "about" => Tab::About,
                _ => Tab::General,
            },
            show_key: false,
            show_server: false,
            host_edit,
            net_dirty: false,
            keys_dirty: false,
            card: Default::default(),
        };
        app.register_hotkeys();
        app
    }

    fn shortcut_registered(&self, spec: &str, action: Action) -> bool {
        spec.parse::<HotKey>().ok()
            .and_then(|key| self.hk_map.get(&key.id()).copied()) == Some(action)
    }

    fn register_hotkeys(&mut self) {
        let Some(mgr) = &self.hk else { return };
        let _ = mgr.unregister_all(&self.registered);
        self.registered.clear();
        self.hk_map.clear();
        self.board_held = false;
        self.hk_errors.retain(|e| e.starts_with("hotkeys unavailable"));
        let h = &self.cfg.hotkeys;
        let binds = [
            (h.menu.as_str(), Action::Menu),
            (h.hold_board.as_str(), Action::HoldBoard),
            (h.toggle.as_str(), Action::Toggle),
            (h.edit_mode.as_str(), Action::Edit),
            (h.help.as_str(), Action::Callout(CalloutKind::Help)),
            (h.group.as_str(), Action::Callout(CalloutKind::Group)),
            (h.retreat.as_str(), Action::Callout(CalloutKind::Retreat)),
            (h.careful.as_str(), Action::Callout(CalloutKind::Careful)),
            (h.on_my_way.as_str(), Action::Callout(CalloutKind::OnMyWay)),
            (h.roshan.as_str(), Action::Callout(CalloutKind::Roshan)),
            (h.matchup.as_str(), Action::Matchup),
            (crate::hotkeys::SETTINGS_FALLBACK, Action::Menu),
            (crate::hotkeys::BOARD_FALLBACK, Action::Toggle),
        ];
        let mut ok = 0usize;
        for (spec, action) in binds {
            if spec.trim().is_empty() {
                continue;
            }
            match spec.parse::<HotKey>() {
                Ok(hk) if self.hk_map.get(&hk.id()) == Some(&action) => {}
                Ok(hk) if self.hk_map.contains_key(&hk.id()) => {
                    self.hk_errors.push(format!("{}: already assigned to another action", forms::key_label(spec)));
                }
                Ok(hk) => match mgr.register(hk) {
                    Ok(()) => {
                        self.hk_map.insert(hk.id(), action);
                        self.registered.push(hk);
                        ok += 1;
                    }
                    Err(e) => self.hk_errors.push(format!("{}: {e}", forms::key_label(spec))),
                },
                Err(e) => self.hk_errors.push(format!("{}: {e}", forms::key_label(spec))),
            }
        }
        self.hk_count = ok;
        for e in &self.hk_errors {
            tracing::warn!("hotkey: {e}");
        }
    }

    fn poll_hotkeys(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            let Some(action) = self.hk_map.get(&ev.id).copied() else { continue };
            if matches!(action, Action::HoldBoard) {
                self.board_held = ev.state == HotKeyState::Pressed;
                continue;
            }
            if ev.state != HotKeyState::Pressed {
                continue;
            }
            match action {
                Action::HoldBoard => {}
                Action::Matchup => {
                    if self.live_client && crate::dota::is_foreground() {
                        let team = self.team.lock().unwrap();
                        self.duel_live.confirm_opponent(&self.cfg, team.me.as_ref(), Instant::now());
                    }
                }
                Action::Callout(kind) => {
                    let position = {
                        let team = self.team.lock().unwrap();
                        team.connected.then(|| {
                            team.my_state().filter(|state| state.has_pos)
                                .map_or((0.0, 0.0), |state| (state.x, state.y))
                        })
                    };
                    if let Some((x, y)) = position {
                        let queued = self.out.try_send(ClientMsg::Callout { kind, x, y }).is_ok();
                        self.flash(if queued { format!("queued: {}", kind.label()) } else { "callout not sent".into() });
                    } else {
                        self.flash("callout not sent · team server disconnected".into());
                    }
                }
                Action::Toggle => self.hidden = !self.hidden,
                Action::Edit => self.set_edit(ctx, !self.edit),
                Action::Menu => {
                    if self.menu_open {
                        self.close_menu(ctx);
                    } else {
                        self.open_menu();
                    }
                }
            }
        }
    }

    fn flash(&mut self, msg: String) {
        self.flash = Some((msg, Instant::now()));
    }

    fn set_edit(&mut self, ctx: &egui::Context, on: bool) {
        self.edit = on;
        if self.scenario.is_none() {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::MousePassthrough(!on));
        }
        if !on {
            self.save_position(ctx);
        }
    }

    fn save_position(&mut self, ctx: &egui::Context) {
        if let Some(r) = ctx.input_for(egui::ViewportId::ROOT, |i| i.viewport().outer_rect) {
            // outer_rect is in zoomed UI points; the config stores logical pixels.
            let z = ctx.zoom_factor();
            self.cfg.overlay.x = r.min.x * z;
            self.cfg.overlay.y = r.min.y * z;
            self.applied_pos = (self.cfg.overlay.x, self.cfg.overlay.y);
            self.save("position saved");
        }
    }

    fn save(&mut self, ok: &str) {
        // Keep the hotkey status line: "settings saved" must not hide it.
        let hk = self.hk_status_line();
        match config::save(&self.cfg_path, &self.cfg) {
            Ok(()) => self.flash(format!("{ok} · {hk}")),
            Err(e) => self.flash(format!("save failed: {e}")),
        }
    }

    /// One line telling whether the hotkeys are live, or which one is not.
    fn hk_status_line(&self) -> String {
        if self.hk_errors.is_empty() {
            format!("hotkeys armed: {} key(s)", self.hk_count)
        } else {
            format!("hotkey not ready: {}", self.hk_errors.first().map(String::as_str).unwrap_or_default())
        }
    }

    fn open_menu(&mut self) {
        self.menu_open = true;
        self.menu_focus = true;
        self.menu_rect = None;
    }

    fn close_menu(&mut self, ctx: &egui::Context) {
        self.menu_open = false;
        if self.scenario.is_none() {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::MousePassthrough(!self.edit));
        }
        if let Some(r) = self.menu_rect.take() {
            let z = ctx.zoom_factor();
            self.cfg.overlay.menu_x = (r.min.x * z).max(0.0);
            self.cfg.overlay.menu_y = (r.min.y * z).max(0.0);
        }
        if self.show_server && !self.host_edit.trim().is_empty() {
            let url = setup::relay_url(&self.host_edit);
            if url != self.cfg.relay {
                self.cfg.relay = url;
                self.net_dirty = true;
            }
            self.show_server = false;
        }
        self.cfg.name = self.cfg.name.trim().chars().take(24).collect();
        self.cfg.key = self.cfg.key.trim().to_string();
        if self.net_dirty {
            self.net_dirty = false;
            self.team.lock().unwrap().my_name = self.cfg.name.clone();
            let url = if self.active_host_lan { "ws://127.0.0.1:4747/ws".into() } else { self.cfg.relay.clone() };
            let key = self.active_host_key.clone().unwrap_or_else(|| self.cfg.key.clone());
            let _ = self.net_tx.send(NetConfig { url, key, name: self.cfg.name.clone() });
        }
        if self.keys_dirty {
            self.keys_dirty = false;
            self.register_hotkeys();
        }
        self.save("settings saved");
    }

    fn request_exit(&mut self, ctx: &egui::Context) {
        if self.menu_open {
            self.close_menu(ctx);
        }
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    /// Resizes / moves the window when size, layout or side changed in the menu.
    fn apply_geometry(&mut self, ctx: &egui::Context) {
        let want = (self.cfg.overlay.width(), self.cfg.overlay.scale);
        if want != self.applied {
            self.applied = want;
            ctx.set_zoom_factor(want.1);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::InnerSize(Vec2::new(want.0, H)));
        }
        let pos = (self.cfg.overlay.x, self.cfg.overlay.y);
        if pos != self.applied_pos {
            self.applied_pos = pos;
            let z = ctx.zoom_factor();
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::OuterPosition(Pos2::new(pos.0 / z, pos.1 / z)));
        }
    }

    fn screen_w(&self, ctx: &egui::Context) -> f32 {
        ctx.input_for(egui::ViewportId::ROOT, |i| i.viewport().monitor_size)
            .map(|s| s.x * ctx.zoom_factor())
            .unwrap_or_else(forms::screen_width)
    }

    fn menu(&mut self, ctx: &egui::Context, feed_status: FeedStatus) {
        let t = theme::get(&self.cfg.overlay.theme);
        let z = ctx.zoom_factor();
        let (sw, sh) = ctx
            .input_for(egui::ViewportId::ROOT, |i| i.viewport().monitor_size)
            .map(|s| (s.x * z, s.y * z))
            .unwrap_or((forms::screen_width(), forms::screen_height()));
        let screen_w = self.screen_w(ctx);
        let id = egui::ViewportId::from_hash_of("cyberspyde-menu");
        let available = Vec2::new(sw, sh);
        let saved = Vec2::new(self.cfg.overlay.menu_x, self.cfg.overlay.menu_y);
        let (size, position) = menu_bounds(available, z, saved);
        let builder = egui::ViewportBuilder::default()
            .with_title("CYBERSPYDE settings")
            .with_inner_size(size)
            .with_position(position.to_pos2())
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(false)
            // Never steal the keyboard from Dota.
            .with_active(false)
            .with_icon(crate::icon());
        let (connected, err, rtt, update, latest) = {
            let tm = self.team.lock().unwrap();
            (tm.connected, tm.last_error.clone(), tm.rtt_ms, tm.update_available(), tm.latest_agent.clone())
        };
        let mut close = false;
        let mut quit = false;
        let mut move_mode = false;
        ctx.show_viewport_immediate(id, builder, |mctx, _class| {
            if self.menu_focus {
                self.menu_focus = false;
                mctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if let Some(r) = mctx.input(|i| i.viewport().outer_rect) {
                self.menu_rect = Some(r);
            }
            if mctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
            close |= forms::window_chrome(mctx, &t, "Settings", |ui| {
                menu_tabs(ui, &t, &mut self.tab);
                ui.add_space(12.0);
                menu_scroll(ui, self.tab, |ui| match self.tab {
                    Tab::General => {
                        forms::heading(ui, &t, "You");
                        forms::card(ui, &t, |ui| {
                            if forms::you(ui, &t, &mut self.cfg, &mut self.show_key, &mut self.host_edit, &mut self.show_server) {
                                self.net_dirty = true;
                            }
                            forms::edition(ui, &t, &mut self.cfg, &self.cfg_path);
                            if self.active_host_lan != self.cfg.host_lan ||
                                self.active_host_key.as_ref().is_some_and(|key| key != &self.cfg.key) {
                                forms::hint(ui, &t, "Save and restart Team Link to apply the hosting change.");
                            }
                            if self.net_dirty && !self.active_host_lan {
                                forms::hint(ui, &t, "Reconnects with the new details when you close the menu.");
                            }
                        });
                        let assigned = self.team.lock().unwrap().coaching.role.unwrap_or_default();
                        crate::scenario::role_picker(ui, &mut self.role_override, assigned);
                        ui.checkbox(&mut self.cfg.overlay.hide_visible_health, "Hide health already visible in Dota");
                        if self.live_client {
                            let team = self.team.lock().unwrap();
                            self.duel_live.ui(ui, &self.cfg, team.me.as_ref(), Instant::now());
                        }
                        forms::heading(ui, &t, "Status");
                        forms::card(ui, &t, |ui| {
                            let relay = if self.scenario.is_some() || self.voice_demo {
                                "Offline demo".to_owned()
                            } else {
                                if self.active_host_lan { "LAN host · port 4747".to_owned() } else { setup::relay_host(&self.cfg.relay) }
                            };
                            let relay_status = if connected {
                                rtt.map_or_else(|| "Connected".to_owned(), |ms| format!("Connected · {:.0} ms", ms))
                            } else {
                                err.clone().unwrap_or_else(|| "Not connected".into())
                            };
                            ui.label(format!("Server · {relay}"));
                            ui.label(RichText::new(&relay_status).color(if connected { t.good } else { t.bad }));
                            let log = self.cfg_path.with_file_name("agent.log");
                            if ui.button("Copy connection diagnostics").clicked() {
                                ui.ctx().copy_text(format!(
                                    "Server: {relay}\nConnection: {relay_status}\nDota: {}\nHotkeys: {}\nLog: {}",
                                    feed_status.text(), self.hk_status_line(), log.display(),
                                ));
                            }
                            ui.horizontal(|ui| {
                                let live = feed_status == FeedStatus::Live;
                                status_dot(ui, if live { t.good } else { t.warn });
                                if live {
                                    ui.label(feed_status.text());
                                } else {
                                    ui.label(RichText::new(feed_status.text()).color(t.warn));
                                }
                            });
                            if feed_status == FeedStatus::WaitingForMatch {
                                forms::hint(ui, &t, "If this stays here in a match, check the -gamestateintegration launch option in Steam.");
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.button("Open team site").clicked() {
                                    open_url(&format!("{}/#key={}", setup::site_url(&self.cfg.relay), self.cfg.key));
                                }
                                if ui.button("Move overlay").clicked() {
                                    move_mode = true;
                                }
                            });
                        });
                    }
                    Tab::Look => {
                        forms::heading(ui, &t, "Look");
                        forms::card(ui, &t, |ui| {
                            forms::look(ui, &t, &mut self.cfg, screen_w);
                        });
                    }
                    Tab::Overlay => {
                        forms::heading(ui, &t, "Show on the overlay");
                        forms::card(ui, &t, |ui| {
                            forms::panels(ui, &t, &mut self.cfg);
                        });
                    }
                    Tab::Hotkeys => {
                        forms::heading(ui, &t, "Hotkeys");
                        forms::card(ui, &t, |ui| {
                            if forms::hotkeys(ui, &t, &mut self.cfg.hotkeys) {
                                self.keys_dirty = true;
                            }
                        });
                        forms::hint(ui, &t, "New bindings apply when you close Settings. Numpad digits and Num . require Num Lock. The number row is separate.");
                        let recovery = [
                            (crate::hotkeys::SETTINGS_FALLBACK, Action::Menu, "Settings"),
                            (crate::hotkeys::BOARD_FALLBACK, Action::Toggle, "Team board"),
                        ];
                        for (spec, action, label) in recovery {
                            let state = if self.shortcut_registered(spec, action) { "registered" } else { "unavailable" };
                            forms::hint(ui, &t, &format!("{label} recovery · {} · {state}", forms::key_label(spec)));
                        }
                        if self.scenario.is_none() {
                            forms::hint(ui, &t, "The notification-area icon also opens Settings and shows or hides the board.");
                        }
                        forms::hint(ui, &t, "NumLock must be ON: with it off the numpad sends navigation keys, not numbers.");
                        if self.hk_errors.is_empty() {
                            ui.label(RichText::new(format!("All hotkeys are registered ({}).", self.hk_count)).color(t.good).size(12.0));
                        }
                        for e in &self.hk_errors {
                            ui.label(RichText::new(e).color(t.warn).size(12.0));
                        }
                    }
                    Tab::About => {
                        forms::heading(ui, &t, crate::comeback::TITLE);
                        forms::card(ui, &t, |ui| {
                            ui.label(format!("Version {}", protocol::AGENT_VERSION));
                            forms::hint(ui, &t, "Open Coach to practise a 1v1 matchup, retry the same exchange, or review a team call with Emma.");
                            if update {
                                ui.label(RichText::new(format!("Version {latest} is out.")).color(t.accent).strong());
                                if ui.button("Update now").clicked() {
                                    // The new copy installs the update on launch, once this one has closed.
                                    if crate::updater::restart() {
                                        quit = true;
                                    } else {
                                        open_url(&crate::updater::download_url(&self.cfg.relay));
                                    }
                                }
                                forms::hint(ui, &t, "Quit this program, replace the old file with the new one, start it again.");
                            } else if !latest.is_empty() {
                                forms::hint(ui, &t, "You have the latest version.");
                            }
                            ui.add_space(4.0);
                            forms::hint(ui, &t, "Uses Valve's official Game State Integration: you share only your own data. Settings are saved next to the program in agent.toml.");
                        });
                    }
                });
                ui.add_space(5.0);
                let (done, exit) = menu_inset(ui, |ui| {
                    ui.separator();
                    menu_footer(ui, &t, &self.cfg.hotkeys.menu)
                }).inner;
                close |= done;
                quit |= exit;
            });
        });
        if move_mode {
            close = true;
        }
        if quit {
            self.request_exit(ctx);
            return;
        }
        if close {
            self.close_menu(ctx);
        }
        if move_mode {
            self.set_edit(ctx, true);
        }
    }
}

impl eframe::App for OverlayApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Cheap (two syscalls) and self-healing: winit re-applies the
        // layered style whenever click-through is toggled.
        ensure_layered_visible();
        #[cfg(windows)]
        match self.tray.as_ref().and_then(crate::tray::Tray::take_action) {
            Some(crate::tray::Action::Exit) => {
                self.request_exit(ctx);
                return;
            }
            Some(crate::tray::Action::OpenSettings) if self.menu_open => self.menu_focus = true,
            Some(crate::tray::Action::OpenSettings) => self.open_menu(),
            Some(crate::tray::Action::ToggleBoard) => self.hidden = !self.hidden,
            None => {}
        }
        self.poll_hotkeys(ctx);
        if self.scenario.is_none() { self.apply_geometry(ctx); }
        // Keep hotkeys and timers responsive even when the feed is quiet.
        ctx.request_repaint_after(Duration::from_millis(if self.menu_open { 50 } else { 200 }));
        let t = theme::get(&self.cfg.overlay.theme);
        if self.styled_theme.as_deref() != Some(self.cfg.overlay.theme.as_str()) {
            theme::style(ctx, &t);
            self.styled_theme = Some(self.cfg.overlay.theme.clone());
        }

        let now = Instant::now();
        if let Some(scenario) = self.scenario.as_mut() {
            let terrain = map::terrain(ctx, &mut self.map_terrain);
            scenario.ui(ctx, terrain, &mut self.role_override, &mut self.cfg.overlay.density);
            if let Some(observation) = scenario.tick(&mut self.team.lock().unwrap(), now) {
                self.visibility.observe(now, observation);
            }
        }
        let (alerts, coach, mates, me, connected, err, rtt, last_gsi, dota_running, callouts, note, update, enemy, role, local_id, fight) = {
            let mut tm = self.team.lock().unwrap();
            tm.prune(now);
            // Stale enemy intel (script died, game ended) is dropped.
            if tm.enemy_at.is_some_and(|at| now.duration_since(at) > Duration::from_secs(10)) {
                tm.enemy = None;
            }
            let coach = self.coach.evaluate(&tm, now);
            let mut alerts = coach.alerts.clone();
            alerts.extend(tm.alerts(now));
            alerts.sort_by_key(|a| a.severity);
            (
                alerts,
                coach,
                tm.mates.values().cloned().collect::<Vec<_>>(),
                tm.me.clone(),
                tm.connected,
                tm.last_error.clone(),
                tm.rtt_ms,
                tm.last_gsi,
                tm.dota_running,
                tm.callouts.iter().cloned().collect::<Vec<_>>(),
                tm.notes.back().cloned(),
                tm.update_available(),
                tm.enemy.clone(),
                self.role_override.or(tm.coaching.role).unwrap_or_default(),
                tm.my_id,
                crate::coach::team_mode(&tm, now),
            )
        };
        let voice_enabled = crate::voice::enabled();
        if self.live_client {
            self.duel_live.tick(&self.cfg, me.as_ref(), now);
        }
        if voice_enabled && !self.voice_start_attempted {
            self.voice_start_attempted = true;
            let mut directory = self.cfg_path.with_file_name("").join(&self.cfg.overlay.kokoro_dir);
            if self.scenario.as_ref().is_some_and(crate::scenario::Scenario::is_comeback)
                && !directory.join("speak.mjs").is_file()
            {
                if let Some(project) = self.cfg_path.parent().and_then(std::path::Path::parent) {
                    let provisioned = project.join("scripts").join("kokoro");
                    if provisioned.join("speak.mjs").is_file() {
                        directory = provisioned;
                    }
                }
            }
            let (tx, rx) = std::sync::mpsc::channel();
            self.voice_startup = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(crate::voice::Kokoro::start(&directory));
            });
        }
        if let Some(result) = self.voice_startup.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(error) => Some(Err(std::io::Error::other(error))),
        }) {
            self.voice_startup = None;
            match result {
                Ok(worker) => {
                    if let Some(scenario) = self.scenario.as_ref() {
                        worker.prime(scenario.coach_voice_lines());
                    }
                    self.kokoro = Some(worker);
                }
                Err(error) => tracing::warn!("Offline Emma unavailable: {error}"),
            }
        }
        let in_match = me.as_ref().and_then(|m| m.state.as_ref()).is_some_and(|s| s.in_match());
        let comeback_active = self.scenario.as_ref().is_some_and(crate::scenario::Scenario::is_comeback);
        let epoch = self.scenario.as_ref().map_or(0, crate::scenario::Scenario::coach_epoch);
        let has_live_cue = self.duel_live.cue().is_some();
        let cancel = self.coach_epoch != epoch || (self.had_live_cue && !has_live_cue);
        let can_speak = !cancel || self.kokoro.as_ref().is_none_or(|voice| voice.cancel_coach());
        if can_speak {
            self.coach_epoch = epoch;
            self.had_live_cue = has_live_cue;
        }
        if let Some(kokoro) = self.kokoro.as_ref().filter(|_| can_speak && voice_enabled && comeback_active) {
            if let Some(line) = self.scenario.as_mut().and_then(crate::scenario::Scenario::coach_voice) {
                kokoro.coach(line);
            }
        }
        if let Some(kokoro) = self.kokoro.as_ref().filter(|_| voice_enabled && in_match && !comeback_active) {
            use crate::voice::VoiceLine;

            kokoro.prime(mates.iter().filter_map(|mate| mate.state.as_ref())
                .map(|state| state.hero.as_str()).filter(|hero| !hero.is_empty())
                .map(hero_display).collect());

            let help = callouts.iter().rev().find(|c| c.kind == CalloutKind::Help
                && local_id != Some(c.id)
                && now.duration_since(c.at) < Duration::from_secs(3));
            let caller = help.and_then(|c| mates.iter().find(|m| m.id == c.id));
            let under_attack = mates.iter().filter(|m| m.under_attack(now)).min_by_key(|m| m.id);
            let mut candidates = Vec::new();
            if help.is_some() || under_attack.is_some() {
                candidates.push(VoiceLine::MateNeedsHelp);
            }
            if !self.voice_demo && self.scenario.is_none() {
                if let Some(e) = &enemy {
                    let r = &e.roshan;
                    if r.alive && r.max_health > 0 && r.health < r.max_health {
                        candidates.push(VoiceLine::RoshanAttacked);
                    }
                    let advice = engage_advice(e);
                    if !advice.ready.is_empty() {
                        candidates.push(VoiceLine::EnemyUp);
                    }
                }
                if mates.iter().filter(|m| m.status(now) == Status::Dead).count() >= 2 {
                    candidates.push(VoiceLine::TeamDown);
                }
            }
            match self.voice.due(now, &candidates) {
                Some(VoiceLine::MateNeedsHelp) => {
                    let teammate = if help.is_some() { caller } else { under_attack };
                    let hero = teammate.and_then(|m| m.state.as_ref())
                        .map(|s| s.hero.as_str()).filter(|hero| !hero.is_empty())
                        .map(hero_display).unwrap_or_else(|| "Teammate".into());
                    let position = help.filter(|c| c.x != 0.0 || c.y != 0.0).map(|c| (c.x, c.y))
                        .or_else(|| teammate.filter(|m| m.status(now) != Status::Stale).and_then(Mate::pos));
                    let side = me.as_ref().and_then(|m| m.state.as_ref())
                        .map_or("", |state| state.team.as_str());
                    kokoro.help(&hero, crate::voice::help_area(position, side));
                }
                Some(line) => kokoro.speak(line.text()),
                None if can_speak && self.live_client && candidates.is_empty() => {
                    if let Some(line) = self.duel_live.take_spoken() {
                        kokoro.coach(line);
                    }
                }
                None => {}
            }
        }
        if self.scenario.as_ref().is_some_and(crate::scenario::Scenario::is_matchup) {
            return;
        }
        let feed_status = FeedStatus::from_observations(
            last_gsi.map(|g| now.saturating_duration_since(g)),
            in_match,
            dota_running,
        );
        let s = coach.scale;
        let ov = self.cfg.overlay.clone();
        let w = ov.width();

        let help = callouts.iter().rev().find(|callout| {
            callout.kind == CalloutKind::Help && local_id != Some(callout.id)
                && now.duration_since(callout.at) < Duration::from_secs(5)
        });
        let my_state = me.as_ref().and_then(|mate| mate.state.as_ref());
        let fight_visible = if let crate::coach::TeamMode::Fighting { x, y } = fight {
            mates.iter().filter(|mate| {
                self.visibility.hides(mate.id, now) && mate.under_attack(now)
                    && mate.pos().is_some_and(|(mx, my)| (mx - x).hypot(my - y) <= 1600.0)
            }).take(2).count() == 2
        } else {
            false
        };
        let cue = help.map(|callout| {
            let hero = mates.iter().find(|mate| mate.id == callout.id)
                .and_then(|mate| mate.state.as_ref()).map_or_else(|| callout.from.clone(), |st| hero_display(&st.hero));
            let side = my_state.map_or("", |state| state.team.as_str());
            let position = (callout.x != 0.0 || callout.y != 0.0).then_some((callout.x, callout.y));
            let area = crate::voice::help_area(position, side);
            let tp = match my_state.filter(|st| st.in_match() && st.alive).map(|st| st.tp_cooldown()) {
                Some(Some(0)) => "your TP ready".into(),
                Some(Some(seconds)) => format!("your TP in {seconds}s"),
                Some(None) => "no TP available".into(),
                None => "TP status unavailable".into(),
            };
            let area = area.map_or(String::new(), |area| format!(", {area}"));
            format!("{hero} needs help{area} · {tp}")
        }).or_else(|| {
            if let Some(call) = self.duel_live.cue() {
                return Some(call.to_owned());
            }
            if let crate::coach::TeamMode::Fighting { x, y } = fight {
                if !fight_visible && matches!(role, CoachingRole::Mid | CoachingRole::SoftSupport | CoachingRole::HardSupport) {
                    let state = my_state.filter(|state| state.alive)?;
                    if let Some(area) = crate::voice::help_area(Some((x, y)), &state.team) {
                        if state.tp_cooldown() == Some(0) {
                            return Some(format!("Team fighting, {area} · your TP ready"));
                        }
                    }
                }
            }
            if let Some(cue) = self.scenario.as_ref().and_then(|scenario| scenario.observed_bkb(now)) {
                return matches!(role, CoachingRole::Carry | CoachingRole::Mid | CoachingRole::Offlane).then_some(cue);
            }
            if let Some(ward) = enemy.as_ref().and_then(|intel| intel.wards.first()) {
                let nearby = me.as_ref().and_then(Mate::pos)
                    .is_some_and(|(x, y)| (x - ward.x).hypot(y - ward.y) < 1800.0);
                if role.is_support() || nearby {
                    let side = my_state.map_or("", |state| state.team.as_str());
                    let area = crate::voice::help_area(Some((ward.x, ward.y)), side);
                    return Some(area.map_or_else(|| "Observer spotted · bring detection".into(),
                        |area| format!("Observer spotted {area} · bring detection")));
                }
            }
            if !in_match || (!self.cfg.experimental && self.scenario.is_none()) { return None; }
            let state = my_state.filter(|state| state.alive)?;
            match role {
                CoachingRole::Carry => advise(&self.db, state, &self.cfg.build_mood)
                    .and_then(|advice| advice.next.map(|item| format!("{} · {} gold to go", item.name, advice.gold_needed))),
                CoachingRole::Mid => {
                    let next = 120 - state.clock.rem_euclid(120);
                    (state.clock >= 300 && next <= 20).then(|| format!("Power rune in {next}s · check river"))
                }
                CoachingRole::Offlane => {
                    let ult_ready = state.ultimate().is_some_and(|ult| ult.level > 0 && ult.cooldown == 0);
                    (ult_ready && state.has_item("blink")).then(|| "Blink and ultimate ready · check follow-up".into())
                }
                CoachingRole::SoftSupport => {
                    (state.ward_count().1 == 0 && !state.has_item("dust")).then(|| "No detection carried · check before rotating".into())
                }
                CoachingRole::HardSupport => {
                    (state.ward_count().0 > 0).then(|| "Observer carried · ward on the next safe move".into())
                }
                CoachingRole::Neutral => None,
            }
        });

        let frame = if self.scenario.is_some() {
            egui::Frame::new().fill(Color32::from_rgb(17, 23, 29))
        } else {
            egui::Frame::NONE
        };
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            if self.edit {
                let r = ui.interact(ctx.screen_rect(), egui::Id::new("drag"), Sense::drag());
                if r.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }
            if let Some(cue) = &cue {
                if !self.voice_demo || !self.hidden {
                    egui::Frame::new().fill(t.track).corner_radius(7).inner_margin(8).show(ui, |ui| {
                        ui.label(RichText::new(cue).color(t.warn).strong().size(12.0));
                    });
                }
            }
            if let Some(lesson) = self.scenario.as_ref().and_then(|scenario| scenario.review(role)) {
                ui.label(RichText::new("Post-game review").color(t.accent).strong());
                ui.label(lesson);
                return;
            }
            if self.scenario.as_ref().is_some_and(|scenario| scenario.frames_uncertain()) {
                ui.label(RichText::new("Camera uncertain · showing all health").color(t.muted));
            }
            if self.hidden && !self.board_held && !self.edit && !self.menu_open {
                if !connected && err.is_some() && self.scenario.is_none() && !self.voice_demo {
                    let recovery = if self.shortcut_registered(crate::hotkeys::SETTINGS_FALLBACK, Action::Menu) {
                        crate::hotkeys::SETTINGS_FALLBACK
                    } else if self.shortcut_registered(&self.cfg.hotkeys.menu, Action::Menu) {
                        &self.cfg.hotkeys.menu
                    } else {
                        "notification-area icon"
                    };
                    egui::Frame::new().fill(t.track).corner_radius(7).inner_margin(8).show(ui, |ui| {
                        ui.label(RichText::new(format!("Team server disconnected · {} for details", forms::key_label(recovery)))
                            .color(t.warn).size(11.0));
                    });
                }
                return;
            }
            // Entrance: fade in and glide in from the screen edge it sits on.
            let intro = {
                let x = (now.duration_since(self.started).as_secs_f32() / 0.7).clamp(0.0, 1.0);
                1.0 - (1.0 - x).powi(3)
            };
            if intro < 1.0 {
                ctx.request_repaint();
            }
            let from_right = self.cfg.overlay.x > self.screen_w(ctx) / 2.0;
            let slide = Vec2::new(if from_right { 1.0 } else { -1.0 } * 28.0 * (1.0 - intro), 0.0);
            ui.set_opacity(intro);
            let painter = ui.painter().clone();
            let bg = painter.add(Shape::Noop);
            let outer = Rect::from_min_size(Pos2::new(ui.max_rect().left(), ui.cursor().min.y) + Vec2::new(4.0, 4.0) + slide, Vec2::new(w - 8.0, 10.0));
            let inner_rect = outer.shrink2(Vec2::new(12.0, 10.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(inner_rect.min, Vec2::new(inner_rect.width(), H))));
            let ui = &mut child;
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 3.0);
            // The menu uses roomier controls; the overlay stays tight.
            ui.spacing_mut().interact_size.y = 14.0;

            // Header: brand mark, connection, game clock.
            ui.horizontal(|ui| {
                let (m, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
                ui.painter().rect_filled(m, CornerRadius::same(3), t.accent);
                ui.painter().rect_filled(m.shrink(3.5), CornerRadius::same(1), t.bottom.to_opaque());
                ui.label(RichText::new("TEAM").size(10.5).strong().color(t.muted).extra_letter_spacing(1.5));
                if connected {
                    pill(ui, &t, &format!("{} ms", rtt.map(|r| r.round() as i32).unwrap_or(0)), t.good);
                    pill(ui, &t, &format!("{}/5", mates.len() + 1), t.muted);
                } else {
                    pill(ui, &t, "offline", t.bad);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(st) = me.as_ref().and_then(|m| m.state.as_ref()).filter(|s| s.in_match()) {
                        ui.label(RichText::new(clock(st.clock)).size(11.5).strong().color(t.text).monospace());
                    }
                    if let Some((msg, at)) = &self.flash {
                        if now.duration_since(*at) < Duration::from_secs(2) {
                            ui.label(RichText::new(msg).size(10.0).color(t.good));
                        }
                    }
                });
            });
            if let Some(e) = err.as_ref().filter(|_| !connected) {
                one_line(ui, RichText::new(e).color(t.bad).size(10.5));
            }
            if feed_status != FeedStatus::Live {
                one_line(ui, RichText::new(feed_status.text()).color(t.warn).size(10.5));
            }
            if self.edit {
                one_line(ui, RichText::new(format!("MOVE: drag me, then press {}", forms::key_label(&self.cfg.hotkeys.edit_mode))).color(t.warn).size(11.0).strong());
            }
            if self.scenario.is_none() && now.duration_since(self.started) < Duration::from_secs(25) && !self.menu_open {
                let menu = if self.shortcut_registered(crate::hotkeys::SETTINGS_FALLBACK, Action::Menu) {
                    crate::hotkeys::SETTINGS_FALLBACK
                } else {
                    &self.cfg.hotkeys.menu
                };
                let board = if self.shortcut_registered(crate::hotkeys::BOARD_FALLBACK, Action::Toggle) {
                    crate::hotkeys::BOARD_FALLBACK
                } else {
                    &self.cfg.hotkeys.toggle
                };
                one_line(ui, RichText::new(format!("{} settings  ·  {} board", forms::key_label(menu), forms::key_label(board))).color(t.accent).size(10.5));
            }
            if update {
                one_line(ui, RichText::new("Update available - see menu > About").color(t.accent).size(10.5));
            }
            if let Some(e) = self.hk_errors.first() {
                one_line(ui, RichText::new(format!("hotkey {e}")).color(t.dim).size(9.5));
            }

            // UMBRELLA: fight-blocking intel from the host's bridge.
            if let Some(e) = enemy.as_ref().filter(|e| ov.show_enemy && !e.heroes.is_empty()) {
                let adv = engage_advice(e);
                if !adv.ready.is_empty() {
                    ui.add_space(2.0);
                    ui.label(RichText::new(format!("ENEMY UP: {}", adv.ready.join(" · "))).color(t.warn).strong().size(11.5));
                }
            }

            // One big instruction.
            if let Some((text, sev)) = coach.banner.as_ref()
                .filter(|(text, _)| !fight_visible || !text.starts_with("TEAM FIGHTING")) {
                let c = if *sev == Severity::Danger { t.bad } else { t.warn };
                ui.add_space(3.0);
                egui::Frame::new().fill(c.gamma_multiply(0.18)).stroke(Stroke::new(1.0_f32, c.gamma_multiply(0.6))).corner_radius(7.0).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(text).color(c).strong().size(14.0 * s));
                });
            }
            // Alerts: at most three, short.
            for a in alerts.iter().filter(|alert| {
                help.is_none_or(|callout| !alert.text.starts_with(&callout.from))
            }).take(3) {
                let (c, size) = match a.severity {
                    Severity::Danger => (t.bad, 12.5),
                    Severity::Warn => (t.warn, 11.5),
                    Severity::Good => (t.good, 11.5),
                };
                ui.label(RichText::new(&a.text).color(c).size(size * s).strong());
            }

            // Team summary: what the team can do right now.
            if ov.show_summary && !coach.focus {
                let all: Vec<&Mate> = me.iter().chain(mates.iter()).collect();
                let live: Vec<_> = all.iter().filter_map(|m| m.state.as_ref()).filter(|s| s.in_match()).collect();
                if !live.is_empty() {
                    let n = live.len();
                    let ults = live.iter().filter(|s| s.alive && s.ultimate().is_some_and(|u| u.level > 0 && u.cooldown == 0)).count();
                    let tps = live.iter().filter(|s| s.tp_cooldown() == Some(0)).count();
                    let dead = live.iter().filter(|s| !s.alive).count();
                    let obs: u32 = live.iter().map(|s| s.ward_count().0).sum();
                    let enemy_wards = enemy.as_ref().map(|e| e.wards.len()).unwrap_or(0);
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        chip(ui, &t, &format!("ULT {ults}/{n}"), if ults * 2 >= n { t.good } else { t.muted });
                        chip(ui, &t, &format!("TP {tps}/{n}"), if tps == n { t.good } else { t.warn });
                        if dead > 0 {
                            chip(ui, &t, &format!("{dead} dead"), t.bad);
                        }
                        chip(ui, &t, &format!("{obs} obs"), if obs > 0 { t.warn } else { t.dim });
                        if ov.show_enemy_wards && enemy_wards > 0 {
                            chip(ui, &t, &format!("{enemy_wards} enemy wards"), if enemy_wards > 0 { t.warn } else { t.dim });
                        }
                    });
                }
            }

            ui.add_space(4.0);
            // Teammates first; your own row always last, so nobody mistakes
            // the top name for a call-out about them.
            for m in &mates {
                let hide_hp = ov.hide_visible_health && self.visibility.hides(m.id, now);
                if ov.compact() { row_compact(ui, &t, m, now, false, hide_hp) } else { row_detailed(ui, &t, m, now, false, hide_hp) }
            }
            if mates.is_empty() && connected {
                one_line(ui, RichText::new("No teammates online yet").color(t.dim).size(10.5));
            }
            if let Some(me) = &me {
                if !mates.is_empty() {
                    ui.add_space(2.0);
                    separator(ui, &t);
                }
                if ov.compact() { row_compact(ui, &t, me, now, true, false) } else { row_detailed(ui, &t, me, now, true, false) }
            }

            if let Some(e) = enemy.as_ref().filter(|e| ov.show_enemy && !coach.focus && !e.heroes.is_empty()) {
                ui.add_space(4.0);
                separator(ui, &t);
                if role == CoachingRole::Carry {
                    let first = &e.heroes[0];
                    let tracked = e.heroes.iter().find(|h| self.matchup_hero.as_deref() == Some(h.hero.as_str())).unwrap_or(first);
                    let label = hero_display(&tracked.hero);
                    egui::ComboBox::from_id_salt("matchup").selected_text(format!("Tracking {label}")).show_ui(ui, |ui| {
                        for hero in &e.heroes {
                            ui.selectable_value(&mut self.matchup_hero, Some(hero.hero.clone()), hero_display(&hero.hero));
                        }
                    });
                    ui.label(format!("{} · level {} observed", label, tracked.level));
                }
                enemy_panel(ui, &t, e, me.as_ref().and_then(|m| m.state.as_ref()).map(|s| s.hero.clone()));
            }

            if self.scenario.as_ref().map_or(ov.show_radar, crate::scenario::Scenario::radar_preview) && !coach.focus {
                ui.add_space(5.0);
                let terrain = map::terrain(ctx, &mut self.map_terrain);
                let examples = enemy.as_ref().filter(|_| ov.show_enemy && self.scenario.is_some());
                radar(ui, &t, terrain, me.as_ref(), &mates, &callouts, now, w - 32.0, examples);
            }

            // Build help.
            if ov.show_build && !coach.focus && role.is_support() && in_match {
                separator(ui, &t);
                ui.label(RichText::new("Support items").color(t.accent).strong());
                ui.label("Force Staff for repositioning · Glimmer Cape against magic damage");
            }
            if ov.show_build && !coach.focus && !role.is_support() && role != CoachingRole::Neutral {
                if let Some(st) = me.as_ref().and_then(|m| m.state.as_ref()) {
                    if let Some(adv) = advise(&self.db, st, &self.cfg.build_mood) {
                        ui.add_space(4.0);
                        separator(ui, &t);
                        if let Some(h) = &adv.skill_hint {
                            one_line(ui, RichText::new(h).color(t.warn).strong().size(11.0));
                        }
                        if let Some(next) = &adv.next {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("NEXT").size(9.5).strong().color(t.dim));
                                one_line(ui, RichText::new(&next.name).color(t.text).size(11.5));
                                if adv.gold_needed == 0 {
                                    chip(ui, &t, "BUY", t.good);
                                } else {
                                    ui.label(RichText::new(format!("{} more", adv.gold_needed)).size(10.5).color(t.muted));
                                }
                            });
                        }
                        if !adv.skills.is_empty() {
                            let i = (st.level as usize).saturating_sub(1);
                            if let Some(k) = adv.skills.get(i) {
                                ui.label(RichText::new(format!("Skill this level: {k}")).size(10.5).color(t.muted));
                            }
                        }
                        if ov.show_tips {
                            if !adv.phase_tip.is_empty() {
                                ui.label(RichText::new(&adv.phase_tip).color(t.muted).size(10.5));
                            }
                            if let Some(tip) = &adv.tip {
                                ui.label(RichText::new(tip).color(t.dim).size(10.5));
                            }
                        }
                    }
                }
            }

            // Latest tip from the team site.
            if ov.show_notes {
                if let Some(n) = note.filter(|_| !coach.focus) {
                    ui.add_space(3.0);
                    let c = if n.to_me { t.warn } else { t.muted };
                    ui.label(RichText::new(format!("{}: {}", n.from, n.text)).color(c).size(11.0));
                }
            }

            let used = ui.min_rect();
            let panel = Rect::from_min_max(outer.min, Pos2::new(outer.max.x, used.max.y + 10.0));
            let mut shapes = theme::panel(panel, &t, ov.opacity, 12.0);
            if self.edit {
                shapes.push(Shape::Rect(egui::epaint::RectShape::stroke(panel, CornerRadius::same(12), Stroke::new(2.0_f32, t.warn), egui::StrokeKind::Outside)));
            }
            painter.set(bg, Shape::Vec(shapes));
        });

        if self.menu_open {
            self.menu(ctx, feed_status);
        }

        // After a game: your card from the report, next to the overlay.
        let place = crate::postgame::Place {
            x: self.cfg.overlay.x,
            y: self.cfg.overlay.y,
            width: self.cfg.overlay.width() * self.cfg.overlay.scale,
            on_right: self.cfg.overlay.x > self.screen_w(ctx) / 2.0,
        };
        self.card.show(ctx, &self.team, &t, &place, &self.cfg.relay, &self.cfg.key, &self.duel_live);
    }
}

fn clock(t: i32) -> String {
    let a = t.unsigned_abs();
    format!("{}{}:{:02}", if t < 0 { "-" } else { "" }, a / 60, a % 60)
}

fn one_line(ui: &mut egui::Ui, text: RichText) {
    ui.add(egui::Label::new(text).truncate());
}

fn separator(ui: &mut egui::Ui, t: &Theme) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
    ui.painter().line_segment([Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)], Stroke::new(1.0_f32, t.border));
}

fn status_dot(ui: &mut egui::Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
}

fn dot(ui: &mut egui::Ui, c: Color32, r: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(r * 2.0 + 3.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), r, c);
}

/// Tinted rounded label: `ULT`, `TP 12`, `BKB`.
fn chip(ui: &mut egui::Ui, t: &Theme, text: &str, c: Color32) {
    let font = egui::FontId::proportional(10.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, c);
    let size = galley.size() + Vec2::new(10.0, 4.0);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let fill = if t.light { c.gamma_multiply(0.14) } else { c.gamma_multiply(0.16) };
    ui.painter().rect_filled(r, CornerRadius::same(5), fill);
    ui.painter().galley(r.min + Vec2::new(5.0, 2.0), galley, c);
}

fn pill(ui: &mut egui::Ui, t: &Theme, text: &str, c: Color32) {
    chip(ui, t, text, c);
}

fn status_color(t: &Theme, s: Status) -> Color32 {
    match s {
        Status::UnderAttack => t.bad,
        Status::Low => t.warn,
        Status::Ok => t.good,
        Status::Dead | Status::Stale | Status::InMenu | Status::NoData => t.dim,
    }
}

fn bar(ui: &mut egui::Ui, t: &Theme, frac: f32, color: Color32, width: f32, height: f32) -> Rect {
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same((height / 2.0) as u8), t.track);
    let mut fill = r;
    fill.set_width(r.width() * frac.clamp(0.0, 1.0));
    if fill.width() > 0.5 {
        p.rect_filled(fill, CornerRadius::same((height / 2.0) as u8), color);
    }
    r
}

fn ult_tp_chips(ui: &mut egui::Ui, t: &Theme, st: &protocol::PlayerState) {
    if let Some(u) = st.ultimate().filter(|u| u.level > 0) {
        if u.cooldown == 0 {
            chip(ui, t, "ULT", t.good);
        } else {
            chip(ui, t, &format!("ULT {}", u.cooldown), t.dim);
        }
    }
    match st.tp_cooldown() {
        Some(0) => chip(ui, t, "TP", t.good),
        Some(cd) => chip(ui, t, &format!("TP {cd}"), t.dim),
        None => chip(ui, t, "NO TP", t.bad),
    }
}

/// Two lines per player:
///   ● Name  Lina 14                     ULT  TP
///   [=========-----]  BKB  Blink  W2
fn row_detailed(ui: &mut egui::Ui, t: &Theme, m: &Mate, now: Instant, is_me: bool, hide_hp: bool) {
    let status = m.status(now);
    let st = m.state.as_ref().filter(|s| s.in_match());
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        dot(ui, status_color(t, status), 4.0);
        let name_color = if status == Status::Dead { t.dim } else { t.text };
        let mut nt = RichText::new(m.name.chars().take(14).collect::<String>()).color(name_color).size(13.0).strong();
        if is_me {
            nt = nt.underline();
        }
        ui.label(nt);
        if let Some(st) = st {
            ui.label(RichText::new(format!("{} {}", hero_display(&st.hero), st.level)).color(t.muted).size(10.5));
            if st.alive && status != Status::Stale {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // Right-to-left: push in reverse order.
                    let mut chips: Vec<(String, Color32)> = Vec::new();
                    if let Some(u) = st.ultimate().filter(|u| u.level > 0) {
                        chips.push(if u.cooldown == 0 { ("ULT".into(), t.good) } else { (format!("ULT {}", u.cooldown), t.dim) });
                    }
                    chips.push(match st.tp_cooldown() {
                        Some(0) => ("TP".into(), t.good),
                        Some(cd) => (format!("TP {cd}"), t.dim),
                        None => ("NO TP".into(), t.bad),
                    });
                    for (text, c) in chips.iter().rev() {
                        chip(ui, t, text, *c);
                    }
                });
            }
        } else {
            ui.label(RichText::new("waiting").color(t.dim).size(10.5));
        }
    });
    let Some(st) = st else { return };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(14.0);
        if status == Status::Stale {
            ui.label(RichText::new(format!("no data for {}s", now.duration_since(m.updated).as_secs())).color(t.dim).size(10.5));
            return;
        }
        if !st.alive {
            chip(ui, t, &format!("DEAD {}s", st.respawn_seconds), t.bad);
            let bb_ok = st.buyback_cooldown == 0 && st.gold >= st.buyback_cost;
            chip(ui, t, if bb_ok { "BUYBACK READY" } else if st.buyback_cooldown > 0 { "BB on cooldown" } else { "no BB gold" }, if bb_ok { t.good } else { t.dim });
            return;
        }
        let hp_color = match status {
            Status::UnderAttack => t.bad,
            Status::Low => t.warn,
            _ => t.good,
        };
        let w = 104.0;
        let r = if hide_hp {
            ui.allocate_exact_size(Vec2::new(w, 7.0), Sense::hover()).0
        } else {
            bar(ui, t, st.hp_frac(), hp_color, w, 7.0)
        };
        // Thin mana line under the health bar.
        let mr = Rect::from_min_size(Pos2::new(r.left(), r.bottom() + 1.5), Vec2::new(w * st.mana_frac().clamp(0.0, 1.0), 2.0));
        ui.painter().rect_filled(mr, CornerRadius::same(1), t.mana);
        let (obs, _) = st.ward_count();
        if obs > 0 {
            chip(ui, t, &format!("W{obs}"), t.warn);
        }
        for it in st.items.iter().filter(|i| is_key_item(&i.name)).take(3) {
            let label = item_short(&it.name);
            if it.cooldown == 0 {
                chip(ui, t, &label, t.warn);
            } else {
                chip(ui, t, &format!("{label} {}", it.cooldown), t.dim);
            }
        }
    });
}

/// `● Name  [====    ]  ULT  TP  W2  BKB`
fn row_compact(ui: &mut egui::Ui, t: &Theme, m: &Mate, now: Instant, is_me: bool, hide_hp: bool) {
    let status = m.status(now);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        dot(ui, status_color(t, status), 3.5);
        let name: String = m.name.chars().take(9).collect();
        let mut nt = RichText::new(name).color(if status == Status::Dead { t.dim } else { t.text }).size(11.5);
        if is_me {
            nt = nt.strong();
        }
        ui.allocate_ui_with_layout(Vec2::new(66.0, 16.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(66.0);
            ui.add(egui::Label::new(nt).truncate());
        });
        let Some(st) = m.state.as_ref().filter(|s| s.in_match()) else {
            ui.label(RichText::new("waiting").color(t.dim).size(10.0));
            return;
        };
        if status == Status::Stale {
            ui.label(RichText::new(format!("no data {}s", now.duration_since(m.updated).as_secs())).color(t.dim).size(10.0));
            return;
        }
        if !st.alive {
            chip(ui, t, &format!("dead {}s", st.respawn_seconds), t.bad);
            let bb_ok = st.buyback_cooldown == 0 && st.gold >= st.buyback_cost;
            chip(ui, t, "BB", if bb_ok { t.good } else { t.dim });
            return;
        }
        let hp_color = match status {
            Status::UnderAttack => t.bad,
            Status::Low => t.warn,
            _ => t.good,
        };
        if hide_hp {
            ui.allocate_exact_size(Vec2::new(40.0, 5.0), Sense::hover());
        } else {
            bar(ui, t, st.hp_frac(), hp_color, 40.0, 5.0);
        }
        ult_tp_chips(ui, t, st);
        if let Some(it) = st.items.iter().find(|i| is_key_item(&i.name)) {
            chip(ui, t, &item_short(&it.name), if it.cooldown == 0 { t.warn } else { t.dim });
        }
    });
}

/// Enemy draft, key items and map state from the in-game bridge.
fn enemy_panel(ui: &mut egui::Ui, t: &Theme, e: &protocol::EnemyInfo, my_hero: Option<String>) {
    ui.label(RichText::new("ENEMY").size(9.5).strong().color(t.dim));
    for h in &e.heroes {
        if !h.alive {
            ui.horizontal(|ui| {
                one_line(ui, RichText::new(hero_display(&h.hero)).color(t.dim).size(10.5));
                ui.label(RichText::new(format!("L{}", h.level)).color(t.dim).size(10.0));
                chip(ui, t, "dead", t.bad);
            });
            continue;
        }
        ui.horizontal(|ui| {
            one_line(ui, RichText::new(hero_display(&h.hero)).color(t.text).size(10.5));
            ui.label(RichText::new(format!("L{}", h.level)).color(t.muted).size(10.0));
            if h.ult_cooldown == 0 {
                chip(ui, t, "ULT", t.good);
            } else if h.ult_cooldown > 0 {
                chip(ui, t, &format!("ult {}s", h.ult_cooldown), t.dim);
            }
            if h.magic_immune {
                chip(ui, t, "BKB", t.warn);
            }
            if h.stunned {
                chip(ui, t, "stunned", t.warn);
            }
            if let Some(it) = h.items.iter().find(|i| is_key_item(&i.name)) {
                chip(ui, t, &item_short(&it.name), if it.cooldown == 0 { t.warn } else { t.dim });
            }
        });
    }
    // Roshan: which pit it is in, whether it is being attacked, alive or dead.
    let roshan = roshan_line(e);
    if !roshan.is_empty() {
        ui.label(RichText::new(roshan).color(t.muted).size(10.5));
    }
    let runes_on = e.runes.iter().filter(|r| r.available_in == 0).count();
    if runes_on > 0 {
        ui.label(RichText::new(format!("{runes_on} rune(s) on the ground")).color(t.muted).size(10.5));
    }
    if !e.courier.state.is_empty() && e.courier.state != "ok" {
        ui.label(RichText::new(format!("courier {}", e.courier.state)).color(t.muted).size(10.5));
    }
    // Fight advice: enemy BKB / Glimmer / Shadow ready, or a smoke we can't see.
    let adv = engage_advice(e);
    if !adv.ready.is_empty() {
        ui.label(RichText::new(format!("Enemy up: {}", adv.ready.join(", "))).color(t.warn).size(10.5).strong());
    }
    // Counter-pick: which of the enemy heroes beat my hero.
    if let Some(h) = my_hero.as_ref().filter(|h| !h.is_empty()) {
        let counters = crate::counters::counters_for(h);
        for e in &e.heroes {
            if let Some(c) = counters.iter().find(|c| c.hero == e.hero) {
                ui.label(RichText::new(format!("{} counters you: {}", hero_display(&e.hero), c.reason)).color(t.dim).size(10.0));
            }
        }
    }
}

/// Roshan pit + state from the bridge. The pit is a fixed map location; we
/// report which one and whether the fight is happening right now.
fn roshan_line(e: &protocol::EnemyInfo) -> String {
    let r = &e.roshan;
    if !r.alive {
        return "Roshan dead".into();
    }
    // Roshan's pit: mid-river, slightly toward the Dire side.
    let pit = if r.x >= 0.0 { "Dire pit" } else { "Radiant pit" };
    // "Attacked" = its health is below full, i.e. someone is on it.
    let attacked = r.max_health > 0 && r.health < r.max_health;
    let mut s = format!("Roshan {pit}");
    if attacked {
        s.push_str(" - being attacked");
    }
    s
}

fn radar(ui: &mut egui::Ui, t: &Theme, terrain: egui::TextureId, me: Option<&Mate>, mates: &[Mate], callouts: &[crate::team::CalloutEv], now: Instant, max: f32, examples: Option<&protocol::EnemyInfo>) {
    let size = max.min(130.0);
    let (r, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter_at(r);
    map::paint(&p, terrain, r, Color32::from_gray(168));
    p.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::from_black_alpha(180)), egui::StrokeKind::Inside);
    let project = |x: f32, y: f32| map::project(r, x.clamp(-MAP_HALF, MAP_HALF), y.clamp(-MAP_HALF, MAP_HALF));
    let cursor = response.hover_pos();
    let mut nearest = None;
    let mut distance = 8.0;
    let mut label = |pos: Pos2, name: &str| {
        if let Some(cursor) = cursor {
            let next = cursor.distance(pos);
            if next < distance {
                distance = next;
                nearest = Some(name.to_owned());
            }
        }
    };
    // 0..5 px ring growth on an 800 ms cycle.
    let pulse = (protocol::now_ms() % 800) as f32 / 800.0 * 5.0;
    for c in callouts {
        if now.duration_since(c.at).as_secs_f32() < 8.0 && (c.x != 0.0 || c.y != 0.0) {
            if !c.x.is_finite() || !c.y.is_finite() {
                continue;
            }
            let pos = project(c.x, c.y);
            let color = match c.kind {
                CalloutKind::Help => t.bad,
                CalloutKind::Retreat => t.warn,
                _ => t.accent,
            };
            p.circle_stroke(pos, 5.0 + pulse, Stroke::new(1.5_f32, color));
            if c.kind == CalloutKind::Help {
                p.circle_stroke(pos, 8.0 + pulse, Stroke::new(1.5_f32, color));
            }
        }
    }
    if let Some(sample) = examples {
        for wd in sample.wards.iter().filter(|ward| map::in_bounds(ward.x, ward.y)) {
            let c = if wd.kind == "sentry" { t.mana } else { t.warn };
            let pos = project(wd.x, wd.y);
            p.rect_filled(Rect::from_center_size(pos, Vec2::splat(6.0)), 1.0, Color32::BLACK);
            p.rect_filled(Rect::from_center_size(pos, Vec2::splat(4.0)), 1.0, c);
        }
        for hero in sample.heroes.iter().filter(|hero| hero.alive && !hero.hero.is_empty() && map::in_bounds(hero.x, hero.y)) {
            let pos = project(hero.x, hero.y);
            map::enemy_marker(&p, pos, 5.0);
            label(pos, &format!("Enemy sample · {}", hero_display(&hero.hero)));
        }
    }
    let mut draw = |m: &Mate, is_me: bool| {
        let status = m.status(now);
        if matches!(status, Status::Stale | Status::Dead) {
            return;
        }
        let Some((x, y)) = m.pos().filter(|(x, y)| x.is_finite() && y.is_finite()) else { return };
        let pos = project(x, y);
        if status == Status::UnderAttack {
            p.circle_stroke(pos, 4.0 + pulse, Stroke::new(1.5_f32, t.bad));
        }
        p.circle_filled(pos, 5.0, Color32::BLACK);
        p.circle_filled(pos, 3.5, status_color(t, status));
        if is_me {
            p.circle_stroke(pos, 6.0, Stroke::new(1.4_f32, Color32::WHITE));
        }
        label(pos, &m.name);
    };
    for m in mates {
        draw(m, false);
    }
    if let Some(me) = me {
        draw(me, true);
    }
    if let Some(name) = nearest {
        response.on_hover_text(name);
    }
}

#[cfg(test)]
mod menu_layout_tests {
    use super::*;

    #[test]
    fn radar_draws_terrain_and_only_living_in_bounds_enemy_samples() {
        let ctx = egui::Context::default();
        let terrain = egui::TextureId::User(42);
        let mut sample = crate::demo::enemy_snapshot(610);
        sample.heroes.truncate(1);
        let mut invalid = sample.heroes[0].clone();
        invalid.x = f32::NAN;
        sample.heroes.push(invalid);
        let mut dead = sample.heroes[0].clone();
        dead.alive = false;
        sample.heroes.push(dead);
        for (examples, expected) in [(None, 0), (Some(&sample), 1)] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(256.0))),
                ..Default::default()
            };
            let shapes = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    radar(ui, &theme::get("glass"), terrain, None, &[], &[], Instant::now(), 130.0, examples);
                });
            }).shapes;
            assert!(shapes.iter().any(|s| matches!(&s.shape, Shape::Mesh(mesh) if mesh.texture_id == terrain)));
            assert_eq!(shapes.iter().filter(|s| matches!(&s.shape, Shape::Path(path) if path.fill == map::ENEMY_MARKER)).count(), expected);
        }
    }

    #[test]
    fn menu_fits_small_display_at_large_zoom_and_centers_by_default() {
        let screen = Vec2::new(640.0, 480.0);
        let scale = 1.2;
        let (size, centered) = menu_bounds(screen, scale, Vec2::splat(-1.0));
        assert!((centered * scale * 2.0 + size * scale - screen).length() < 0.1);
        let (size, saved) = menu_bounds(screen, scale, Vec2::splat(10_000.0));
        assert!((saved * scale + size * scale).x <= 628.1);
        assert!((saved * scale + size * scale).y <= 468.1);
    }

    #[test]
    fn all_tabs_keep_balanced_gutters_and_footer_clear_when_scrolling() {
        for size in [Vec2::new(MENU_W, MENU_H), Vec2::new(420.0, 375.0)] {
            for tab in [Tab::General, Tab::Look, Tab::Overlay, Tab::Hotkeys, Tab::About] {
                let ctx = egui::Context::default();
                let t = theme::get("default");
                theme::style(&ctx, &t);
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    forms::window_chrome(ctx, &t, "Settings", |ui| {
                        let inner = ui.max_rect();
                        let mut selected = tab;
                        let tabs = menu_tabs(ui, &t, &mut selected);
                        ui.add_space(12.0);
                        let scroll = menu_scroll(ui, tab, |ui| {
                            let body = ui.max_rect();
                            forms::card(ui, &t, |ui| {
                                let mut cfg = Config::default();
                                match tab {
                                    Tab::General => {
                                        // Exercise the narrow row with a long server and team key.
                                        cfg.relay = format!("wss://{}.example.test/ws", "long".repeat(15));
                                        forms::you(ui, &t, &mut cfg, &mut false, &mut String::new(), &mut false);
                                    }
                                    Tab::Look => { forms::look(ui, &t, &mut cfg, size.x); }
                                    Tab::Overlay => { forms::panels(ui, &t, &mut cfg); }
                                    Tab::Hotkeys => { forms::hotkeys(ui, &t, &mut cfg.hotkeys); }
                                    Tab::About => { ui.label("About"); }
                                }
                            });
                            if matches!(tab, Tab::Hotkeys) {
                                ui.add_space(500.0);
                            }
                            (body, ui.min_rect())
                        });
                        ui.add_space(5.0);
                        let footer = menu_inset(ui, |ui| {
                            ui.separator();
                            menu_footer(ui, &t, "Ctrl+Shift+NumpadMultiply");
                        });
                        let (body, painted) = scroll.inner.inner;
                        assert!((body.left() - inner.left() - MENU_GUTTER as f32).abs() < 1.0);
                        assert!((inner.right() - body.right() - MENU_GUTTER as f32).abs() < 1.0, "{tab:?} {size:?}: gutter body={body:?} window={inner:?}, tabs={:?}", tabs.rect);
                        assert!(painted.right() <= body.right() + 1.0, "{tab:?} content overflowed: {painted:?} vs {body:?}");
                        assert!(tabs.rect.right() <= inner.right() + 1.0, "tabs overflowed: {tabs:?}");
                        assert!(scroll.inner_rect.bottom() <= footer.response.rect.top() + 1.0);
                        assert!(footer.response.rect.bottom() <= inner.bottom() + 1.0,
                            "footer overflowed: {:?} vs {inner:?}", footer.response.rect);
                    });
                });
            }
        }
    }
}
