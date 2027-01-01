#![cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]

use std::sync::Arc;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::Icon;
#[cfg(target_os = "windows")]
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use tray_icon::TrayIconBuilder;
use wry::WebView;
#[cfg(target_os = "windows")]
use wry::WebContext;

#[cfg(target_os = "windows")]
use crate::paths::AppPaths;
use crate::server::AppState;

enum UserEvent {
    #[cfg(target_os = "windows")]
    TrayClick,
    MenuAction(String),
}

const ID_OPEN_GUI: &str = "open_gui";
const ID_OPEN_BROWSER: &str = "open_browser";
const ID_COPY_OPENAI: &str = "copy_openai";
const ID_COPY_MIMO: &str = "copy_mimo";
const ID_RELOAD: &str = "reload";
const ID_OPEN_DIR: &str = "open_dir";
const ID_OPEN_LOG: &str = "open_log";
const ID_QUIT: &str = "quit";

pub fn run_desktop_shell(
    state: AppState,
    base_url: String,
    open_immediately: bool,
) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();

    // Hide Dock icon on macOS so Koe TTS Panel lives cleanly in the top menu bar.
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    #[cfg(target_os = "windows")]
    {
        let proxy_tray = event_loop.create_proxy();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = proxy_tray.send_event(UserEvent::TrayClick);
            }
        }));
    }

    let proxy_menu = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = proxy_menu.send_event(UserEvent::MenuAction(event.id.0));
    }));

    let status_label = format!("运行中 · {}", state.bound_addr);
    let item_status = MenuItem::with_id("status", status_label, false, None);
    let item_open_gui = MenuItem::with_id(ID_OPEN_GUI, "打开控制面板", true, None);
    let item_open_browser = MenuItem::with_id(ID_OPEN_BROWSER, "在浏览器中打开", true, None);

    let copy_menu = Submenu::new("复制 API 地址", true);
    let item_copy_openai = MenuItem::with_id(
        ID_COPY_OPENAI,
        format!("OpenAI / DSH ({base_url}/v1)"),
        true,
        None,
    );
    let item_copy_mimo = MenuItem::with_id(
        ID_COPY_MIMO,
        format!("Pot / Bob MiMo ({base_url}/v1/chat/completions)"),
        true,
        None,
    );
    let _ = copy_menu.append_items(&[&item_copy_openai, &item_copy_mimo]);

    let item_reload = MenuItem::with_id(ID_RELOAD, "重新加载音色与词典", true, None);
    let item_open_dir = MenuItem::with_id(ID_OPEN_DIR, "打开数据目录", true, None);
    let item_open_log = MenuItem::with_id(ID_OPEN_LOG, "查看日志", true, None);
    let item_quit = MenuItem::with_id(ID_QUIT, "退出 Koe TTS Panel", true, None);

    let tray_menu = Menu::new();
    let _ = tray_menu.append_items(&[
        &item_status,
        &PredefinedMenuItem::separator(),
        &item_open_gui,
        &item_open_browser,
        &copy_menu,
        &PredefinedMenuItem::separator(),
        &item_reload,
        &item_open_dir,
        &item_open_log,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);

    let tray_icon_img = generate_tray_icon();
    #[allow(unused_mut)]
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip(format!("Koe TTS Panel ({})", state.bound_addr))
        .with_icon(tray_icon_img);

    #[cfg(target_os = "macos")]
    {
        builder = builder.with_icon_as_template(true);
    }

    let _tray = builder
        .build()
        .map_err(|e| format!("failed to create tray icon: {e}"))?;

    // Active window + WebView (destroyed on close so idle RAM stays minimal ~80 MB).
    let mut active_panel: Option<(Window, WebView)> = None;
    #[cfg(target_os = "windows")]
    let mut web_context = WebContext::new(Some(AppPaths::webview_temp_dir()));

    let panel_url = format!("{base_url}/?ui={}", platform_ui_tag());
    let browser_url = format!("{base_url}/");

    if open_immediately {
        #[cfg(target_os = "windows")]
        {
            active_panel = open_or_fallback(&event_loop, &panel_url, &browser_url, &mut web_context);
        }
        #[cfg(target_os = "macos")]
        {
            active_panel = open_or_fallback(&event_loop, &panel_url, &browser_url);
        }
    }

    let engines = Arc::clone(&state.engines);
    let paths = state.paths.clone();

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Drop both WebView and Window so OS WebView memory is returned immediately.
                active_panel = None;
            }
            #[cfg(target_os = "windows")]
            Event::UserEvent(UserEvent::TrayClick) => {
                if let Some((ref win, _)) = active_panel {
                    win.set_visible(true);
                    win.set_focus();
                } else {
                    active_panel =
                        open_or_fallback(target, &panel_url, &browser_url, &mut web_context);
                }
            }
            Event::UserEvent(UserEvent::MenuAction(id)) => match id.as_str() {
                ID_OPEN_GUI => {
                    if let Some((ref win, _)) = active_panel {
                        win.set_visible(true);
                        win.set_focus();
                    } else {
                        #[cfg(target_os = "windows")]
                        {
                            active_panel = open_or_fallback(
                                target,
                                &panel_url,
                                &browser_url,
                                &mut web_context,
                            );
                        }
                        #[cfg(target_os = "macos")]
                        {
                            active_panel = open_or_fallback(target, &panel_url, &browser_url);
                        }
                    }
                }
                ID_OPEN_BROWSER => {
                    let _ = open::that(&browser_url);
                }
                ID_COPY_OPENAI => {
                    copy_to_clipboard(&format!("{base_url}/v1"));
                }
                ID_COPY_MIMO => {
                    copy_to_clipboard(&format!("{base_url}/v1/chat/completions"));
                }
                ID_RELOAD => {
                    let eng = Arc::clone(&engines);
                    std::thread::spawn(move || {
                        let _ = eng.reload_all();
                    });
                }
                ID_OPEN_DIR => {
                    let _ = paths.ensure_dirs();
                    let _ = open::that(&paths.root);
                }
                ID_OPEN_LOG => {
                    if paths.log_file.exists() {
                        let _ = open::that(&paths.log_file);
                    } else {
                        let _ = open::that(&paths.root);
                    }
                }
                ID_QUIT => {
                    active_panel = None;
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            },
            _ => {}
        }
    });
}

fn platform_ui_tag() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "windows")]
    {
        "winui"
    }
}

#[cfg(target_os = "windows")]
fn open_or_fallback(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    panel_url: &str,
    browser_url: &str,
    web_context: &mut WebContext,
) -> Option<(Window, WebView)> {
    let win = match build_panel_window(target) {
        Ok(w) => w,
        Err(e) => {
            crate::log_line(&format!("window creation failed ({e}), falling back to browser"));
            let _ = open::that(browser_url);
            return None;
        }
    };
    match wry::WebViewBuilder::new_with_web_context(web_context)
        .with_url(panel_url)
        .build(&win)
    {
        Ok(wv) => {
            win.set_focus();
            Some((win, wv))
        }
        Err(e) => {
            crate::log_line(&format!(
                "WebView2 unavailable ({e}), falling back to default browser"
            ));
            drop(win);
            let _ = open::that(browser_url);
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn open_or_fallback(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    panel_url: &str,
    browser_url: &str,
) -> Option<(Window, WebView)> {
    let win = match build_panel_window(target) {
        Ok(w) => w,
        Err(e) => {
            crate::log_line(&format!("window creation failed ({e}), falling back to browser"));
            let _ = open::that(browser_url);
            return None;
        }
    };
    match wry::WebViewBuilder::new().with_url(panel_url).build(&win) {
        Ok(wv) => {
            win.set_focus();
            Some((win, wv))
        }
        Err(e) => {
            crate::log_line(&format!(
                "WKWebView failed ({e}), falling back to default browser"
            ));
            drop(win);
            let _ = open::that(browser_url);
            None
        }
    }
}

fn build_panel_window(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) -> Result<Window, String> {
    #[allow(unused_mut)]
    let mut wb = WindowBuilder::new()
        .with_title("Koe TTS Panel")
        .with_inner_size(LogicalSize::new(980.0, 680.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0));

    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowBuilderExtMacOS;
        wb = wb
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true);
    }

    wb.build(target).map_err(|e| e.to_string())
}

fn copy_to_clipboard(text: &str) {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(text.to_string());
    }
}

/// Generates a crisp 32×32 RGBA waveform-capsule tray icon in pure Rust (zero external assets).
/// On macOS, uses monochrome black + alpha for `set_icon_as_template(true)` auto light/dark adaptation.
fn generate_tray_icon() -> Icon {
    const W: u32 = 32;
    const H: u32 = 32;
    let mut rgba = vec![0u8; (W * H * 4) as usize];

    #[cfg(target_os = "macos")]
    let (bg_r, bg_g, bg_b, fg_mode) = (0u8, 0u8, 0u8, true);
    #[cfg(not(target_os = "macos"))]
    let (bg_r, bg_g, bg_b, fg_mode) = (0x00u8, 0x67u8, 0xC0u8, false);

    // 5 vertical sound-wave bars centered in a rounded square
    let bars: [(f32, f32); 5] = [
        (7.5, 5.0),
        (11.75, 9.5),
        (16.0, 12.0),
        (20.25, 8.5),
        (24.5, 4.5),
    ];

    for y in 0..H {
        for x in 0..W {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let idx = ((y * W + x) * 4) as usize;

            let in_bar = bars.iter().any(|&(bx, half_h)| {
                let dx = (fx - bx).abs();
                let dy = (fy - 16.0).abs();
                if dx <= 1.45 && dy <= (half_h - 1.45).max(0.0) {
                    true
                } else {
                    let cap_y = if fy < 16.0 {
                        16.0 - (half_h - 1.45).max(0.0)
                    } else {
                        16.0 + (half_h - 1.45).max(0.0)
                    };
                    (fx - bx).hypot(fy - cap_y) <= 1.45
                }
            });

            if fg_mode {
                // macOS monochrome template icon: draw crisp black sound waves directly
                if in_bar {
                    rgba[idx] = 0;
                    rgba[idx + 1] = 0;
                    rgba[idx + 2] = 0;
                    rgba[idx + 3] = 255;
                }
            } else {
                // Windows Fluent badge: rounded blue tile + white waveform bars
                let rx = (fx - 16.0).abs() - 9.0;
                let ry = (fy - 16.0).abs() - 9.0;
                let dist = rx.max(0.0).hypot(ry.max(0.0)) + rx.max(ry).min(0.0) - 5.5;
                if dist <= 0.5 {
                    let alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                    if in_bar {
                        rgba[idx] = 255;
                        rgba[idx + 1] = 255;
                        rgba[idx + 2] = 255;
                        rgba[idx + 3] = alpha;
                    } else {
                        rgba[idx] = bg_r;
                        rgba[idx + 1] = bg_g;
                        rgba[idx + 2] = bg_b;
                        rgba[idx + 3] = alpha;
                    }
                }
            }
        }
    }

    Icon::from_rgba(rgba, W, H).expect("valid RGBA tray icon")
}
