#![cfg_attr(
    all(target_os = "windows", feature = "desktop", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod autostart;
mod config;
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
mod desktop;
mod engine;
mod icons;
mod mcp;
mod paths;
mod registry;
mod server;
mod srt;
mod updater;
mod wav;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use clap::{Parser, Subcommand};

use crate::config::AppConfig;
use crate::engine::EngineManager;
use crate::paths::AppPaths;
use crate::registry::{download_models, inspect_engine_statuses};
use crate::server::{AppState, build_router};
use crate::wav::{SAMPLE_RATE, encode_mp3_from_f32, encode_opus_from_f32, encode_wav_from_f32};

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn log_line(msg: &str) {
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!("[{ts}] {msg}");
    eprintln!("{line}");
    if let Some(p) = LOG_PATH.get()
        && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p)
    {
        let _ = writeln!(f, "{line}");
    }
}

#[derive(Parser)]
#[command(
    name = "koe-tts-panel",
    version,
    about = "Portable pure-Rust offline multilingual TTS panel & OpenAI/MiMo local server"
)]
struct Cli {
    /// Custom portable data directory (defaults to executable directory)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the TTS server (and tray/GUI panel on Windows & macOS unless --headless)
    Serve {
        /// Override listen host (default from config.toml, usually 127.0.0.1)
        #[arg(long)]
        host: Option<String>,
        /// Override listen port (default from config.toml, usually 18765)
        #[arg(long)]
        port: Option<u16>,
        /// Run headless without tray icon or GUI window
        #[arg(long)]
        headless: bool,
        /// Start minimized in tray without opening the GUI window
        #[arg(long)]
        no_window: bool,
        /// Open system browser automatically (headless / Linux mode)
        #[arg(long)]
        open_browser: bool,
    },
    /// Download and SHA-256 verify open-source voice models into portable models/
    Download {
        /// Which engine models to download: all, mili, or chibi
        #[arg(default_value = "all")]
        engine: String,
        /// Custom Hugging Face base URL (e.g. https://hf-mirror.com)
        #[arg(long)]
        mirror: Option<String>,
    },
    /// Synthesize text directly to a local 24 kHz WAV, MP3, or Opus file from CLI
    Speak {
        /// Text to synthesize (Chinese, English, mixed, or Japanese)
        text: String,
        /// Voice ID or alias (default: auto)
        #[arg(short, long)]
        voice: Option<String>,
        /// Speaking speed multiplier (e.g. 1.0)
        #[arg(short, long)]
        speed: Option<f32>,
        /// Output format: wav, mp3, or opus (defaults to inferring from output extension)
        #[arg(short, long)]
        format: Option<String>,
        /// Output file path (.wav, .mp3, or .opus)
        #[arg(short, long, default_value = "output.wav")]
        output: PathBuf,
    },
    /// Run a local offline Model Context Protocol (MCP) server over stdio
    Mcp,
    /// Print portable data paths and downloaded model status
    Status,
}

#[cfg(target_os = "windows")]
fn attach_parent_console_if_cli() {
    // Only attach to parent PowerShell/CMD when invoked with CLI arguments,
    // and never attach for `mcp` so piped stdio JSON-RPC handles remain untouched.
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.len() > 1 && !args.iter().any(|a| a.eq_ignore_ascii_case("mcp")) {
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(
                windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    attach_parent_console_if_cli();

    let cli = Cli::parse();
    updater::cleanup_old_binary_on_startup();
    let paths = AppPaths::resolve(cli.data_dir.as_deref());
    let _ = paths.ensure_dirs();
    let _ = LOG_PATH.set(paths.log_file.clone());

    let mut cfg = AppConfig::load_or_create(&paths.config_file);

    match cli.command {
        Some(Command::Download { engine, mirror }) => {
            let base = mirror.unwrap_or_else(|| cfg.hf_mirror.clone());
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            match rt.block_on(download_models(&paths, &engine, &base, None, true)) {
                Ok(()) => println!("Done! Models saved under {}", paths.models_dir.display()),
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(Command::Speak {
            text,
            voice,
            speed,
            format,
            output,
        }) => {
            let mgr = EngineManager::new(paths.clone());
            let cancel = AtomicBool::new(false);
            let mut all_samples = Vec::new();
            let fmt_label = match format.as_deref().map(|s| s.trim().to_ascii_lowercase()) {
                Some(ref f) if f == "mp3" => "mp3",
                Some(ref f) if f == "opus" => "opus",
                Some(ref f) if f == "wav" => "wav",
                Some(other) => {
                    eprintln!("Error: unsupported format '{other}', expected 'wav', 'mp3', or 'opus'");
                    std::process::exit(1);
                }
                None => match output.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                    Some("mp3") => "mp3",
                    Some("opus") | Some("ogg") => "opus",
                    _ => "wav",
                },
            };
            match mgr.synthesize_stream(&text, voice.as_deref(), speed, &cfg, &cancel, |chunk| {
                all_samples.extend_from_slice(&chunk);
                Ok(())
            }) {
                Ok((target, used_voice)) => {
                    let bytes = match fmt_label {
                        "mp3" => match encode_mp3_from_f32(&all_samples, SAMPLE_RATE) {
                            Ok(mp3) => mp3,
                            Err(e) => {
                                eprintln!("MP3 encode error: {e}");
                                std::process::exit(1);
                            }
                        },
                        "opus" => match encode_opus_from_f32(&all_samples, SAMPLE_RATE) {
                            Ok(opus) => opus,
                            Err(e) => {
                                eprintln!("Opus encode error: {e}");
                                std::process::exit(1);
                            }
                        },
                        _ => encode_wav_from_f32(&all_samples, SAMPLE_RATE),
                    };
                    if let Err(e) = std::fs::write(&output, &bytes) {
                        eprintln!("Failed to write {}: {e}", output.display());
                        std::process::exit(1);
                    }
                    let dur = all_samples.len() as f64 / SAMPLE_RATE as f64;
                    println!(
                        "Wrote {} ({dur:.2}s, {fmt_label}, {} bytes, engine={target:?}, voice={used_voice})",
                        output.display(),
                        bytes.len()
                    );
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(Command::Mcp) => {
            if let Err(e) = mcp::run_mcp_stdio(paths, cfg) {
                log_line(&format!("MCP server error: {e}"));
                std::process::exit(1);
            }
        }
        Some(Command::Status) => {
            println!("koe-tts-panel v{}", env!("CARGO_PKG_VERSION"));
            println!("Data dir:   {}", paths.root.display());
            println!("Config:     {}", paths.config_file.display());
            println!("Listen:     {}", cfg.bind_addr());
            for s in inspect_engine_statuses(&paths) {
                println!(
                    "Engine {:<6} | ready={} | files={}/{} | {:.2} MB / {:.2} MB",
                    s.id,
                    s.ready,
                    s.downloaded_files,
                    s.total_files,
                    s.installed_bytes as f64 / 1_048_576.0,
                    s.expected_bytes as f64 / 1_048_576.0
                );
            }
        }
        Some(Command::Serve {
            host,
            port,
            headless,
            no_window,
            open_browser,
        }) => {
            if let Some(h) = host {
                cfg.host = h;
            }
            if let Some(p) = port {
                cfg.port = p;
            }
            run_server(paths, cfg, headless, no_window, open_browser);
        }
        None => {
            run_server(paths, cfg, false, false, false);
        }
    }
}

fn run_server(
    paths: AppPaths,
    mut cfg: AppConfig,
    headless: bool,
    no_window: bool,
    open_browser: bool,
) {
    if let Err(reason) = cfg.validate_network_exposure() {
        log_line(&format!(
            "Security guard: refusing unsafe non-loopback host '{}' ({reason}); falling back to 127.0.0.1",
            cfg.host
        ));
        cfg.host = "127.0.0.1".into();
        cfg.allow_remote = false;
    }

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let bind_addr = cfg.bind_addr();
    let wait_after_update = std::env::var_os("KOE_WAIT_AFTER_UPDATE").is_some();
    let listener = match rt.block_on(bind_with_update_retry(&bind_addr, wait_after_update)) {
        Ok(l) => l,
        Err(e) => {
            log_line(&format!("Failed to bind {bind_addr}: {e}"));
            std::process::exit(1);
        }
    };
    let actual_addr = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| bind_addr.clone());
    let base_url = format!("http://{actual_addr}");

    #[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
    let open_immediately = {
        let any_ready = inspect_engine_statuses(&paths).iter().any(|s| s.ready);
        !no_window && (cfg.open_on_start || !any_ready || wait_after_update)
    };

    let state = AppState::new(paths.clone(), cfg, actual_addr.clone());
    let router = build_router(state.clone());

    log_line(&format!(
        "Koe TTS Panel v{} listening on {} (data: {})",
        env!("CARGO_PKG_VERSION"),
        base_url,
        paths.root.display()
    ));

    #[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
    if !headless {
        let server_handle = rt.spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                log_line(&format!("HTTP server error: {e}"));
            }
        });
        if let Err(e) = desktop::run_desktop_shell(state, base_url, open_immediately) {
            log_line(&format!("Desktop shell error: {e}"));
        }
        server_handle.abort();
        return;
    }

    // Headless / Linux mode (supports both X11 and Wayland desktop sessions)
    let _ = headless;
    let has_linux_gui = cfg!(target_os = "linux")
        && (std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some());
    if open_browser || (!no_window && has_linux_gui) {
        let _ = open::that(&base_url);
    }

    let shutdown_notify = std::sync::Arc::new(tokio::sync::Notify::new());
    let notify_hook = std::sync::Arc::clone(&shutdown_notify);
    state.set_shutdown_hook(std::sync::Arc::new(move || {
        notify_hook.notify_one();
    }));

    rt.block_on(async move {
        println!("Panel & API ready at {base_url}");
        if let Err(e) = axum::serve(listener, router)
            .with_graceful_shutdown(shutdown_signal(shutdown_notify))
            .await
        {
            log_line(&format!("HTTP server error: {e}"));
        }
    });
}

async fn bind_with_update_retry(
    bind_addr: &str,
    wait_after_update: bool,
) -> std::io::Result<tokio::net::TcpListener> {
    let attempts = if wait_after_update { 24 } else { 1 };
    let mut last_err = None;
    for attempt in 0..attempts {
        match tokio::net::TcpListener::bind(bind_addr).await {
            Ok(l) => return Ok(l),
            Err(e) => {
                last_err = Some(e);
                if attempt + 1 < attempts {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            }
        }
    }
    Err(last_err.unwrap())
}

async fn shutdown_signal(notify: std::sync::Arc<tokio::sync::Notify>) {
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = notify.notified() => {}
    }
    log_line("Shutting down Koe TTS Panel...");
}
