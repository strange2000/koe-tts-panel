//! Embedded Day/Night color & monochrome icon assets + OS dark-mode detection.

pub const ICON_LIGHT_64_PNG: &[u8] = include_bytes!("../assets/icons/icon-light-64.png");
pub const ICON_DARK_64_PNG: &[u8] = include_bytes!("../assets/icons/icon-dark-64.png");

#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
const ICON_LIGHT_32_PNG: &[u8] = include_bytes!("../assets/icons/icon-light-32.png");
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
const ICON_DARK_32_PNG: &[u8] = include_bytes!("../assets/icons/icon-dark-32.png");
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
const MONO_DAY_32_PNG: &[u8] = include_bytes!("../assets/icons/mono-day-32.png");
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
const MONO_NIGHT_32_PNG: &[u8] = include_bytes!("../assets/icons/mono-night-32.png");

#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
pub fn decode_png_rgba(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("png header error: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("png frame error: {e}"))?;
    let raw = &buf[..info.buffer_size()];

    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("unsupported png color type: {other:?}")),
    };
    Ok((rgba, info.width, info.height))
}

#[cfg(all(feature = "desktop", target_os = "windows"))]
fn tint_mono_white(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        if px[3] > 0 {
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
        }
    }
}

/// Detects whether the OS taskbar / menu bar is currently dark.
#[cfg(target_os = "windows")]
pub fn system_tray_is_dark() -> bool {
    read_windows_personalize_dword("SystemUsesLightTheme")
        .map(|v| v == 0)
        .unwrap_or(true)
}

/// Detects whether Windows apps are currently in dark mode.
#[cfg(target_os = "windows")]
pub fn system_app_is_dark() -> bool {
    read_windows_personalize_dword("AppsUseLightTheme")
        .map(|v| v == 0)
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn read_windows_personalize_dword(value_name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = format!("{value_name}\0").encode_utf16().collect();
    let mut data: u32 = 0;
    let mut data_size: u32 = std::mem::size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut data_size,
        )
    };
    if status == 0 { Some(data) } else { None }
}

/// Detects whether macOS is currently in Dark Mode.
#[cfg(target_os = "macos")]
pub fn system_tray_is_dark() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .map(|o| {
            o.status.success()
                && String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .eq_ignore_ascii_case("Dark")
        })
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
pub fn system_app_is_dark() -> bool {
    system_tray_is_dark()
}

/// Builds the tray / menu-bar icon strictly enforcing the user's rules:
/// - `mono`: ONLY available on tray / menu bar, ALWAYS follows system dark/light (cannot force B/W).
///   - Light system bar -> black wings-spread bird (daytime awake)
///   - Dark system bar  -> white perched bird (nighttime calm)
/// - `color_auto` / `color_light` / `color_dark`: color titanium/space-gray icons.
/// Returns `(Icon, is_macos_template)`.
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
pub fn build_tray_icon(tray_mode: &str, tray_is_dark: bool) -> Result<(tray_icon::Icon, bool), String> {
    match tray_mode {
        "color_light" => {
            let (rgba, w, h) = decode_png_rgba(ICON_LIGHT_32_PNG)?;
            let icon = tray_icon::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
            Ok((icon, false))
        }
        "color_dark" => {
            let (rgba, w, h) = decode_png_rgba(ICON_DARK_32_PNG)?;
            let icon = tray_icon::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
            Ok((icon, false))
        }
        "color_auto" => {
            let src = if tray_is_dark {
                ICON_DARK_32_PNG
            } else {
                ICON_LIGHT_32_PNG
            };
            let (rgba, w, h) = decode_png_rgba(src)?;
            let icon = tray_icon::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
            Ok((icon, false))
        }
        // Default: `mono` (strictly locked to system theme: Day=black wings-spread, Night=white perched)
        _ => {
            let src = if tray_is_dark {
                MONO_NIGHT_32_PNG
            } else {
                MONO_DAY_32_PNG
            };
            let (mut rgba, w, h) = decode_png_rgba(src)?;
            #[cfg(target_os = "windows")]
            if tray_is_dark {
                tint_mono_white(&mut rgba);
            }
            let icon = tray_icon::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
            // On macOS, `is_template = true` lets AppKit tint the silhouette black/white dynamically.
            Ok((icon, true))
        }
    }
}

/// Builds the color window / taskbar app icon (never monochrome).
#[cfg(all(feature = "desktop", any(target_os = "windows", target_os = "macos")))]
pub fn build_window_icon(
    app_icon_theme: &str,
    app_is_dark: bool,
) -> Result<tao::window::Icon, String> {
    let use_dark = match app_icon_theme {
        "dark" => true,
        "light" => false,
        _ => app_is_dark,
    };
    let src = if use_dark {
        ICON_DARK_64_PNG
    } else {
        ICON_LIGHT_64_PNG
    };
    let (rgba, w, h) = decode_png_rgba(src)?;
    tao::window::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())
}
