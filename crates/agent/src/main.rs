//! cyberspyde-agent: runs on each player's PC.
//!
//!   Dota 2 --(GSI HTTP, localhost)--> agent --(WebSocket)--> relay --> teammates
//!     └--(optional in-game enemy bridge)--> agent (enemy intel)
//!
//! Usage: cyberspyde-agent [--setup] [--config agent.toml] [--demo] [--headless] [--no-install] [--console]

// A windowed program: no console window behind the overlay. Logs go to
// agent.log next to the program; --console (or --headless) opens one.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod builds;
mod counters;
mod coach;
mod comeback;
mod config;
mod demo;
mod dota;
mod duel;
mod duel_live;
mod duel_opening;
mod duel_ui;
mod forms;
mod gsi;
mod hotkeys;
mod map;
mod net;
mod overlay;
mod postgame;
mod setup;
mod team;
mod theme;
mod updater;
mod voice;
#[cfg(windows)]
mod voice_bundle;
mod visibility;
mod scenario;
#[cfg(test)]
mod enemy;
#[cfg(windows)]
mod tray;

use axum::{body::Bytes, extract::State, http::StatusCode, routing::post, Router};
use protocol::PlayerState;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use team::{Notifier, SharedTeam, Team};
use tokio::sync::{mpsc, watch};
use tracing::{error, info, warn};

struct Args {
    config: PathBuf,
    demo: bool,
    offline_demo: bool,
    voice_demo: bool,
    scenario_demo: bool,
    comeback_demo: bool,
    headless: bool,
    no_install: bool,
    setup: bool,
    console: bool,
    check_connection: bool,
    check_voice: bool,
    check_matchups: bool,
    no_update: bool,
    /// Started by an update: wait for the previous copy to exit.
    wait_old: bool,
}

fn parse_args() -> Args {
    let mut a = Args { config: config::default_path(), demo: false, offline_demo: false, voice_demo: false, scenario_demo: false, comeback_demo: false, headless: false, no_install: false, setup: false, console: false, check_connection: false, check_voice: false, check_matchups: false, no_update: false, wait_old: false };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--config" => match it.next() {
                Some(p) => a.config = PathBuf::from(p),
                None => {
                    message_box("--config needs a path. Run with --help to see the options.");
                    std::process::exit(2);
                }
            },
            "--demo" => a.demo = true,
            "--scenario-demo" => { a.demo = true; a.offline_demo = true; a.scenario_demo = true; }
            "--coach" | "--comeback-demo" => { a.demo = true; a.offline_demo = true; a.scenario_demo = true; a.comeback_demo = true; }
            "--voice-demo" => { a.demo = true; a.offline_demo = true; a.voice_demo = true; }
            "--offline-demo" => { a.demo = true; a.offline_demo = true; }
            "--headless" => a.headless = true,
            "--no-install" => a.no_install = true,
            "--setup" => a.setup = true,
            "--console" => a.console = true,
            "--check-connection" => a.check_connection = true,
            "--check-voice" => a.check_voice = true,
            "--check-matchups" => a.check_matchups = true,
            "--version" => {
                println!("Dota Team Link {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--no-update" => a.no_update = true,
            "--wait-old" => a.wait_old = true,
            "-h" | "--help" => {
                show_console();
                println!(
                    "cyberspyde-agent [--setup] [--config agent.toml] [--demo] [--headless] [--no-install] [--console]\n\
                     --check-connection  test the saved team server and key without joining a match\n\
                     --check-voice  silently synthesize an offline Emma test phrase\n\
                     --setup       open the setup window again\n\
                     --scenario-demo  interactive offline whole-map scenario\n\
                     --coach       open CYBERSPYDE Dota 2 Coach offline\n\
                     --check-matchups  run the offline duel benchmark without opening a window\n\
                     --voice-demo   start the offline help voice demo with the panel hidden\n\
                     --offline-demo  try the overlay locally without connecting to the team relay\n\
                     --demo        fake game data, to try the overlay without Dota\n\
                     --headless    no overlay window (just share your data)\n\
                     --no-install  don't write the Dota GSI config file\n\
                     --console     show logs in a console window instead of agent.log\n\
                     --no-update   don't check the team site for a newer version on launch"
                );
                std::process::exit(0);
            }
            other => {
                message_box(&format!("Unknown option {other}. Run with --help to see the options."));
                std::process::exit(2);
            }
        }
    }
    a
}

struct GsiCtx {
    token: String,
    team: SharedTeam,
    notify: Arc<Notifier>,
    state_tx: watch::Sender<Option<PlayerState>>,
    last: Mutex<Option<PlayerState>>,
}

async fn gsi_post(State(ctx): State<Arc<GsiCtx>>, body: Bytes) -> StatusCode {
    let v: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return StatusCode::BAD_REQUEST,
    };
    match gsi::parse(&v, &ctx.token) {
        gsi::Parsed::Unauthorized => StatusCode::UNAUTHORIZED,
        gsi::Parsed::Spectator => StatusCode::OK,
        gsi::Parsed::State(st) => {
            let mut last = ctx.last.lock().unwrap();
            if last.as_ref() != Some(&st) {
                *last = Some(st.clone());
                drop(last);
                ctx.team.lock().unwrap().set_my_state(st.clone());
                // Wakes the relay sender immediately.
                ctx.state_tx.send_replace(Some(st));
                ctx.notify.poke_data();
            } else {
                drop(last);
                let now = std::time::Instant::now();
                let mut team = ctx.team.lock().unwrap();
                team.last_gsi = Some(now);
                if let Some(me) = team.me.as_mut() {
                    me.updated = now;
                }
            }
            StatusCode::OK
        }
    }
}

/// Window and taskbar icon: the brand mark, drawn in code.
pub fn icon() -> egui_icon::IconData {
    const N: u32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    let inside = |x: f32, y: f32, lo: f32, hi: f32, r: f32| {
        let cx = x.clamp(lo + r, hi - r);
        let cy = y.clamp(lo + r, hi - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    };
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let px = if inside(fx, fy, 18.0, 46.0, 4.0) {
                [7, 9, 13, 255]
            } else if inside(fx, fy, 2.0, 62.0, 14.0) {
                // Teal to blue diagonal.
                let k = (fx + fy) / (2.0 * N as f32);
                [(47.0 + 43.0 * k) as u8, (217.0 - 49.0 * k) as u8, (181.0 + 74.0 * k) as u8, 255]
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend_from_slice(&px);
        }
    }
    egui_icon::IconData { rgba, width: N, height: N }
}
mod egui_icon {
    pub use eframe::egui::IconData;
}

/// A short message for a person who started the program by double-click.
fn message_box(text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
        let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "CYBERSPYDE Team Link".encode_utf16().chain(std::iter::once(0)).collect();
        MessageBoxW(std::ptr::null_mut(), w.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// Attaches to the console we were started from, or opens one.
fn show_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AllocConsole, AttachConsole, ATTACH_PARENT_PROCESS};
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            AllocConsole();
        }
    }
}

/// Only one agent at a time: a second copy would fight over the Dota port.
#[cfg(windows)]
fn single_instance() -> bool {
    let name: Vec<u16> = "Local\\cyberspyde-agent".encode_utf16().chain(std::iter::once(0)).collect();
    claim_instance(&name)
}

#[cfg(windows)]
fn claim_instance(name: &[u16]) -> bool {
    use windows_sys::Win32::{Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS}, System::Threading::CreateMutexW};
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return false;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // A retry must not keep the previous process's mutex alive.
            CloseHandle(h);
            return false;
        }
        // The successful claim lives until process exit.
        true
    }
}
#[cfg(not(windows))]
fn single_instance() -> bool {
    true
}

fn init_logging(args: &Args) {
    let filter = || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,wgpu=warn,eframe=warn,egui_glow=warn".into());
    if args.console || args.headless || cfg!(debug_assertions) {
        if !cfg!(debug_assertions) {
            show_console();
        }
        tracing_subscriber::fmt().with_env_filter(filter()).init();
        return;
    }
    // Fresh log each start, next to the settings file.
    let name = if args.comeback_demo { "comeback-demo.log" } else { "agent.log" };
    let path = args.config.with_file_name(name);
    match std::fs::File::create(&path) {
        Ok(f) => tracing_subscriber::fmt().with_env_filter(filter()).with_ansi(false).with_writer(Mutex::new(f)).init(),
        Err(_) => tracing_subscriber::fmt().with_env_filter(filter()).init(),
    }
}

fn check_saved_connection(path: &std::path::Path) -> bool {
    let result = (|| -> Result<(), String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("Could not read saved settings ({}). Run Setup first.", err.kind()))?;
        let cfg: config::Config = toml::from_str(&text)
            .map_err(|_| "Saved settings could not be read as TOML. Check agent.toml or restore your previous settings.".to_string())?;
        if cfg.key.trim().is_empty() {
            return Err("Team key is missing. Open Setup and enter the team key.".into());
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()
            .map_err(|error| format!("Could not start the connection check: {error}"))?;
        runtime.block_on(net::check_connection(cfg.connection_url(), cfg.key.trim()))
    })();
    match result {
        Ok(()) => {
            println!("Connected. The team server accepted your key.");
            true
        }
        Err(error) => {
            eprintln!("Connection check failed. {error}");
            false
        }
    }
}

fn main() {
    let mut launch = std::env::args().skip(1).peekable();
    if launch.peek().is_some_and(|arg| arg == "--list-matchup-cues") {
        let mut cues = duel::voice_lines();
        cues.extend(duel_live::voice_lines());
        cues.sort_unstable();
        cues.dedup();
        println!("{}", serde_json::to_string(&cues).expect("serialize voice lines"));
        return;
    }
    let legacy_service_name = std::env::current_exe().ok().is_some_and(|exe|
        exe.file_stem().is_some_and(|name| name.eq_ignore_ascii_case("cyberspyde-relay")));
    if legacy_service_name || launch.peek().is_some_and(|arg| arg == "--relay") {
        if launch.peek().is_some_and(|arg| arg == "--relay") { launch.next(); }
        tokio::runtime::Runtime::new().expect("relay runtime").block_on(relay::run_service(launch));
        return;
    }
    let args = parse_args();
    if args.check_matchups {
        match duel::benchmark() {
            Ok(report) => println!("{report}"),
            Err(report) => { eprintln!("{report}"); std::process::exit(1); }
        }
        return;
    }
    if args.check_voice {
        let configured = args.config.with_file_name("kokoro");
        match voice::check(&configured) {
            Ok(report) => println!("{report}"),
            Err(error) => { eprintln!("Offline Emma check failed: {error}"); std::process::exit(1); }
        }
        return;
    }
    if args.check_connection {
        std::process::exit(if check_saved_connection(&args.config) { 0 } else { 1 });
    }
    init_logging(&args);
    info!("Dota Team Link {}", env!("CARGO_PKG_VERSION"));
    // After an update the previous copy may still be closing: give it a moment.
    let mut first = !args.demo && single_instance();
    if args.wait_old && !args.demo {
        for _ in 0..40 {
            if first {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            first = single_instance();
        }
    }
    if !args.demo && !first {
        message_box("CYBERSPYDE Team Link is already running.\n\nPress Numpad * in game to open its menu.");
        return;
    }

    let (mut cfg, created) = match config::load_or_create(&args.config) {
        Ok(x) => x,
        Err(e) => {
            error!("{e}");
            message_box(&format!("Could not read the settings:\n{e}\n\nDelete agent.toml next to the program to start fresh."));
            std::process::exit(1);
        }
    };
    // First launch (or no key yet): a setup window instead of a settings file.
    if args.setup || (!args.demo && (created || cfg.key.is_empty())) {
        match setup::run(&cfg, &args.config) {
            Some(new) => {
                cfg = new;
                if let Err(e) = config::save(&args.config, &cfg) {
                    error!("{e}");
                }
            }
            // Closed without saving on first launch: nothing to run with.
            None if cfg.key.is_empty() => return,
            None => {}
        }
    }
    if cfg.key.is_empty() && !args.demo {
        warn!("no team key set in {}; the relay will reject this agent", args.config.display());
    }
    // A newer version on the team site installs itself and restarts.
    if !args.demo && !args.no_update && updater::on_launch(&cfg.relay, &cfg.overlay.theme) {
        info!("updated; the new version is starting");
        return;
    }

    if !args.no_install && !args.demo {
        match dota::find_dota(&cfg.dota_path) {
            Some(dir) => match dota::install(&dir, cfg.gsi_port, &cfg.gsi_token) {
                Ok((path, true)) => info!(
                    "wrote {} - restart Dota 2 once, with launch option -gamestateintegration",
                    path.display()
                ),
                Ok((path, false)) => info!("GSI config up to date: {}", path.display()),
                Err(e) => warn!("could not write the GSI config in {}: {e}", dir.display()),
            },
            None => warn!("Dota 2 not found; set dota_path in {}", args.config.display()),
        }
    }

    let override_path = args.config.with_file_name("builds.override.json");
    let db = Arc::new(builds::BuildDb::load(&override_path));
    info!("build helper: {} ({} heroes)", db.source_note, db.hero_count());

    let team: SharedTeam = Arc::new(Mutex::new(Team::new(cfg.name.clone())));
    let notify = Arc::new(Notifier::default());
    let (state_tx, state_rx) = watch::channel::<Option<PlayerState>>(None);
    let (out_tx, out_rx) = mpsc::channel(64);
    let (net_tx, net_rx) = watch::channel(net::NetConfig { url: cfg.connection_url().to_owned(), key: cfg.key.clone(), name: cfg.name.clone() });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    if cfg.host_lan && !args.demo {
        if cfg.key.chars().count() < 6 {
            message_box("Hosting a team needs a key of at least 6 characters. Run Setup again.");
            return;
        }
        let room = args.config.parent().unwrap_or_else(|| std::path::Path::new(".")).to_owned();
        match rt.block_on(async { tokio::net::TcpListener::bind("0.0.0.0:4747").await }) {
            Ok(listener) => {
                let key = cfg.key.clone();
                rt.spawn(async move {
                    if let Err(error) = relay::run_local(listener, key, room).await {
                        error!("Local relay stopped: {error}");
                    }
                });
            }
            Err(error) => {
                message_box(&format!("Could not start the LAN relay on port 4747. {error}"));
                return;
            }
        }
    }

    {
        let (team, notify, cfg) = (team.clone(), notify.clone(), cfg.clone());
        let demo = args.demo;
        let scenario_demo = args.scenario_demo;
        let offline_demo = args.offline_demo || (demo && cfg.key.is_empty());
        rt.spawn(async move {
            if demo {
                if offline_demo {
                    // Offline demo: look connected so the overlay shows as in a game.
                    let mut t = team.lock().unwrap();
                    t.connected = true;
                    t.rtt_ms = Some(31.0);
                }
                if !scenario_demo {
                    tokio::spawn(demo::run(team.clone(), notify.clone(), state_tx));
                }
            } else {
                let ctx = Arc::new(GsiCtx {
                    token: cfg.gsi_token.clone(),
                    team: team.clone(),
                    notify: notify.clone(),
                    state_tx,
                    last: Mutex::new(None),
                });
                let app = Router::new().route("/", post(gsi_post)).with_state(ctx);
                let addr = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.gsi_port));
                match tokio::net::TcpListener::bind(addr).await {
                    Ok(l) => {
                        info!("listening for Dota game state on http://{addr}/");
                        tokio::spawn(async move {
                            if let Err(e) = axum::serve(l, app).await {
                                error!("GSI server stopped: {e}");
                            }
                        });
                    }
                    Err(e) => error!("cannot listen on {addr}: {e} (is another agent running?)"),
                }

            }
            // Demo without a key stays offline; otherwise connect (the menu can set a key later).
            if !offline_demo {
                net::run(net_rx, team, notify, state_rx, out_rx).await;
            }
        });
    }

    if !args.demo && !args.headless && cfg.overlay.enabled && cfg!(windows) {
        let (team, notify) = (team.clone(), notify.clone());
        rt.spawn(async move {
            use std::time::Duration;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let Ok(running) = tokio::task::spawn_blocking(dota::is_running).await else { break };
                let mut tm = team.lock().unwrap();
                if tm.dota_running != running {
                    tm.dota_running = running;
                    drop(tm);
                    notify.poke();
                }
            }
        });
    }

    if args.headless || (!cfg.overlay.enabled && !args.scenario_demo) {
        info!("running headless; Ctrl+C to quit");
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
    } else if let Err(e) = overlay::run(cfg, args.config, team, notify, out_tx, net_tx, db, !args.demo, args.voice_demo, args.scenario_demo, args.comeback_demo) {
        error!("overlay failed: {e}");
        message_box(&format!("The overlay could not start:\n{e}"));
    }
    shutdown_runtime(rt);
}

fn shutdown_runtime(rt: tokio::runtime::Runtime) {
    // Drop the GSI listener and relay tasks before the process exits.
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
}

#[cfg(test)]
mod lifecycle_tests {
    #[cfg(windows)]
    #[test]
    fn failed_instance_claim_does_not_block_restart_after_previous_owner_leaves() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateMutexW};
        let name: Vec<u16> = format!("Local\\cyberspyde-agent-restart-test-{}", std::process::id())
            .encode_utf16().chain(std::iter::once(0)).collect();
        let previous = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        assert!(!previous.is_null());
        assert!(!super::claim_instance(&name));
        unsafe { CloseHandle(previous); }
        assert!(super::claim_instance(&name));
    }

    #[test]
    fn shutdown_releases_local_listener_even_when_idle() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        rt.spawn(async move {
            axum::serve(listener, axum::Router::new()).await.unwrap();
        });
        assert!(std::net::TcpStream::connect(address).is_ok());
        super::shutdown_runtime(rt);
        assert!(std::net::TcpStream::connect(address).is_err());
    }
}
