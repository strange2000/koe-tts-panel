#![cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]

use std::sync::Arc;
use std::time::Duration;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
#[cfg(target_os = "windows")]
use tao::window::Theme;
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::TrayIconBuilder;
#[cfg(target_os = "windows")]
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use wry::WebView;
#[cfg(target_os = "windows")]
use wry::WebContext;

use crate::icons::{
    build_tray_icon, build_window_icon, system_app_is_dark, system_tray_is_dark,
};
#[cfg(target_os = "windows")]
use crate::paths::AppPaths;
use crate::server::AppState;

enum UserEvent {
    #[cfg(target_os = "windows")]
    TrayClick,
    MenuAction(String),
    RefreshIcons,
    QuitApp,
}

const ID_OPEN_GUI: &str = "open_gui";
const ID_OPEN_BROWSER: &str = "open_browser";
const ID_COPY_OPENAI: &str = "copy_openai";
const ID_COPY_MIMO: &str = "copy_mimo";
const ID_RELOAD: &str = "reload";
const ID_OPEN_DIR: &str = "open_dir";
const ID_CHECK_UPDATE: &str = "check_update";
const ID_OPEN_LOG: &str = "open_log";
const ID_QUIT: &str = "quit";

pub fn run_desktop_shell(
    state: AppState,
    base_url: String,
    open_immediately: bool,
) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();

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

    // Live hook: whenever settings are saved in the web/GUI panel, refresh tray & window icons immediately.
    let proxy_cfg = event_loop.create_proxy();
    state.set_config_changed_hook(Arc::new(move || {
        let _ = proxy_cfg.send_event(UserEvent::RefreshIcons);
    }));

    // Graceful shutdown hook (used by in-place self-updater before respawning new version).
    let proxy_quit = event_loop.create_proxy();
    state.set_shutdown_hook(Arc::new(move || {
        let _ = proxy_quit.send_event(UserEvent::QuitApp);
    }));

    // Lightweight OS theme watcher: updates adaptive monochrome & auto color icons within 2s of OS theme switch.
    let proxy_theme = event_loop.create_proxy();
    std::thread::spawn(move || {
        let mut last_tray_dark = system_tray_is_dark();
        let mut last_app_dark = system_app_is_dark();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let cur_tray = system_tray_is_dark();
            let cur_app = system_app_is_dark();
            if cur_tray != last_tray_dark || cur_app != last_app_dark {
                last_tray_dark = cur_tray;
                last_app_dark = cur_app;
                if proxy_theme.send_event(UserEvent::RefreshIcons).is_err() {
                    break;
                }
            }
        }
    });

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
    let item_check_update = MenuItem::with_id(ID_CHECK_UPDATE, "检查更新...", true, None);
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
        &item_check_update,
        &item_open_log,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);

    let initial_cfg = state.config.blocking_read().clone();
    let (initial_tray_icon, initial_is_template) =
        build_tray_icon(&initial_cfg.tray_icon_mode, system_tray_is_dark())?;

    #[allow(unused_mut)]
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip(format!("Koe TTS Panel ({})", state.bound_addr))
        .with_icon(initial_tray_icon);

    #[cfg(target_os = "macos")]
    {
        builder = builder.with_icon_as_template(initial_is_template);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = initial_is_template;

    let tray = builder
        .build()
        .map_err(|e| format!("failed to create tray icon: {e}"))?;

    // Active window + WebView (destroyed on close so idle RAM stays minimal ~80 MB).
    let mut active_panel: Option<(Window, WebView)> = None;
    #[cfg(target_os = "windows")]
    let mut web_context = WebContext::new(Some(AppPaths::webview_temp_dir()));

    let panel_url = format!("{base_url}/?ui={}", platform_ui_tag());
    let browser_url = format!("{base_url}/");

    if open_immediately {
        let app_theme = initial_cfg.app_icon_theme.clone();
        #[cfg(target_os = "windows")]
        {
            active_panel = open_or_fallback(
                &event_loop,
                &panel_url,
                &browser_url,
                &app_theme,
                &mut web_context,
            );
        }
        #[cfg(target_os = "macos")]
        {
            active_panel = open_or_fallback(&event_loop, &panel_url, &browser_url, &app_theme);
        }
    }

    // Dynamic Dock presence on macOS: show Dock icon while the control panel is open,
    // and hide it (Accessory) when running silently in the top menu bar.
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(if active_panel.is_some() {
            ActivationPolicy::Regular
        } else {
            ActivationPolicy::Accessory
        });
    }

    let engines = Arc::clone(&state.engines);
    let paths = state.paths.clone();
    let config_arc = Arc::clone(&state.config);

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Drop both WebView and Window so OS WebView memory is returned immediately.
                active_panel = None;
                #[cfg(target_os = "macos")]
                set_macos_dock_visible(target, false);
            }
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } => {
                if let Some((ref win, _)) = active_panel {
                    win.set_minimized(false);
                    win.set_visible(true);
                    win.set_focus();
                } else {
                    let app_theme = config_arc.blocking_read().app_icon_theme.clone();
                    active_panel =
                        open_or_fallback(target, &panel_url, &browser_url, &app_theme);
                    if let Some((ref win, _)) = active_panel {
                        set_macos_dock_visible(target, true);
                        win.set_focus();
                    }
                }
            }
            Event::UserEvent(UserEvent::QuitApp) => {
                active_panel = None;
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::RefreshIcons) => {
                let cfg = config_arc.blocking_read().clone();
                let tray_dark = system_tray_is_dark();
                let app_dark = system_app_is_dark();
                if let Ok((new_icon, is_template)) = build_tray_icon(&cfg.tray_icon_mode, tray_dark)
                {
                    let _ = tray.set_icon(Some(new_icon));
                    #[cfg(target_os = "macos")]
                    tray.set_icon_as_template(is_template);
                    #[cfg(not(target_os = "macos"))]
                    let _ = is_template;
                }
                if let Some((ref win, _)) = active_panel {
                    #[cfg(target_os = "windows")]
                    {
                        win.set_theme(Some(if app_dark { Theme::Dark } else { Theme::Light }));
                        let _ = window_vibrancy::apply_mica(win, Some(app_dark));
                    }
                    if let Ok(win_icon) = build_window_icon(&cfg.app_icon_theme, app_dark) {
                        win.set_window_icon(Some(win_icon));
                    }
                }
            }
            #[cfg(target_os = "windows")]
            Event::UserEvent(UserEvent::TrayClick) => {
                if let Some((ref win, _)) = active_panel {
                    win.set_visible(true);
                    win.set_focus();
                } else {
                    let app_theme = config_arc.blocking_read().app_icon_theme.clone();
                    active_panel = open_or_fallback(
                        target,
                        &panel_url,
                        &browser_url,
                        &app_theme,
                        &mut web_context,
                    );
                }
            }
            Event::UserEvent(UserEvent::MenuAction(id)) => match id.as_str() {
                ID_OPEN_GUI => {
                    if let Some((ref win, _)) = active_panel {
                        win.set_minimized(false);
                        win.set_visible(true);
                        win.set_focus();
                    } else {
                        let app_theme = config_arc.blocking_read().app_icon_theme.clone();
                        #[cfg(target_os = "windows")]
                        {
                            active_panel = open_or_fallback(
                                target,
                                &panel_url,
                                &browser_url,
                                &app_theme,
                                &mut web_context,
                            );
                        }
                        #[cfg(target_os = "macos")]
                        {
                            active_panel =
                                open_or_fallback(target, &panel_url, &browser_url, &app_theme);
                            if let Some((ref win, _)) = active_panel {
                                set_macos_dock_visible(target, true);
                                win.set_focus();
                            }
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
                ID_CHECK_UPDATE => {
                    if let Some((ref win, ref wv)) = active_panel {
                        win.set_minimized(false);
                        win.set_visible(true);
                        win.set_focus();
                        let _ = wv.evaluate_script(
                            "window.openUpdateSection && window.openUpdateSection(true);",
                        );
                    } else {
                        let app_theme = config_arc.blocking_read().app_icon_theme.clone();
                        let update_panel_url = format!("{panel_url}#update");
                        let update_browser_url = format!("{browser_url}#update");
                        #[cfg(target_os = "windows")]
                        {
                            active_panel = open_or_fallback(
                                target,
                                &update_panel_url,
                                &update_browser_url,
                                &app_theme,
                                &mut web_context,
                            );
                        }
                        #[cfg(target_os = "macos")]
                        {
                            active_panel = open_or_fallback(
                                target,
                                &update_panel_url,
                                &update_browser_url,
                                &app_theme,
                            );
                            if let Some((ref win, _)) = active_panel {
                                set_macos_dock_visible(target, true);
                                win.set_focus();
                            }
                        }
                    }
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

fn append_material_query(url: &str, material: &str) -> String {
    if let Some((base, hash)) = url.split_once('#') {
        let sep = if base.contains('?') { '&' } else { '?' };
        format!("{base}{sep}material={material}#{hash}")
    } else {
        let sep = if url.contains('?') { '&' } else { '?' };
        format!("{url}{sep}material={material}")
    }
}

#[cfg(target_os = "windows")]
fn try_enable_win11_mica(win: &Window, app_dark: bool) -> bool {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
    use windows_sys::Win32::UI::Controls::MARGINS;

    // 1. Apply Windows 11 DWM Mica (fails gracefully on Windows 10 without altering the frame).
    if window_vibrancy::apply_mica(win, Some(app_dark)).is_err() {
        return false;
    }

    // 2. Extend the DWM glass frame across the entire client area AND set tao's WM_ERASEBKGND
    //    brush to black (0,0,0,0) instead of default white COLOR_WINDOW so DWM composites Mica
    //    behind the transparent WebView2 instead of showing a solid white background.
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(win.hwnd() as _, &margins);
    }
    win.set_background_color(Some((0, 0, 0, 0)));
    true
}

#[cfg(target_os = "windows")]
fn open_or_fallback(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    panel_url: &str,
    browser_url: &str,
    app_icon_theme: &str,
    web_context: &mut WebContext,
) -> Option<(Window, WebView)> {
    let win = match build_panel_window(target, app_icon_theme) {
        Ok(w) => w,
        Err(e) => {
            crate::log_line(&format!("window creation failed ({e}), falling back to browser"));
            let _ = open::that(browser_url);
            return None;
        }
    };

    // Apply genuine Windows 11 Mica backdrop; gracefully stays opaque WinUI 3 on Windows 10.
    let app_dark = system_app_is_dark();
    let has_mica = try_enable_win11_mica(&win, app_dark);
    let target_url = if has_mica {
        append_material_query(panel_url, "mica")
    } else {
        panel_url.to_string()
    };

    match wry::WebViewBuilder::new_with_web_context(web_context)
        .with_transparent(has_mica)
        .with_url(&target_url)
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
    app_icon_theme: &str,
) -> Option<(Window, WebView)> {
    let win = match build_panel_window(target, app_icon_theme) {
        Ok(w) => w,
        Err(e) => {
            crate::log_line(&format!("window creation failed ({e}), falling back to browser"));
            let _ = open::that(browser_url);
            return None;
        }
    };

    // Build the transparent WKWebView FIRST (`wry`'s `transparent` feature sets
    // `drawsBackground = NO`), and apply `NSVisualEffectMaterial::Sidebar` AFTER `.build(&win)`.
    // `wry::WebViewBuilder::build(&win)` calls `ns_window.setContentView(parent_view)`, which
    // would discard any `NSVisualEffectView` attached to `tao`'s initial `contentView` beforehand.
    let target_url = append_material_query(panel_url, "vibrancy");

    match wry::WebViewBuilder::new()
        .with_transparent(true)
        .with_url(&target_url)
        .build(&win)
    {
        Ok(wv) => {
            if window_vibrancy::apply_vibrancy(
                &win,
                window_vibrancy::NSVisualEffectMaterial::Sidebar,
                Some(window_vibrancy::NSVisualEffectState::FollowsWindowActiveState),
                None,
            )
            .is_err()
            {
                let _ = wv.load_url(panel_url);
            }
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
    app_icon_theme: &str,
) -> Result<Window, String> {
    let app_dark = system_app_is_dark();
    #[allow(unused_mut)]
    let mut wb = WindowBuilder::new()
        .with_title("Koe TTS Panel")
        .with_inner_size(LogicalSize::new(980.0, 680.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0));

    #[cfg(target_os = "windows")]
    {
        wb = wb.with_theme(Some(if app_dark { Theme::Dark } else { Theme::Light }));
    }

    if let Ok(icon) = build_window_icon(app_icon_theme, app_dark) {
        wb = wb.with_window_icon(Some(icon));
    }

    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowBuilderExtMacOS;
        wb = wb
            .with_transparent(true)
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true);
    }

    wb.build(target).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn set_macos_dock_visible(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    visible: bool,
) {
    use tao::platform::macos::{ActivationPolicy, EventLoopWindowTargetExtMacOS};
    target.set_activation_policy_at_runtime(if visible {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
}

fn copy_to_clipboard(text: &str) {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(text.to_string());
    }
}
