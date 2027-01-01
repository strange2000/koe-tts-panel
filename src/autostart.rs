use std::path::Path;

#[cfg(target_os = "windows")]
const WIN_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(target_os = "windows")]
const WIN_VALUE_NAME: &str = "KoeTtsPanel";

#[cfg(any(target_os = "macos", test))]
const MACOS_PLIST_LABEL: &str = "io.github.strange2000.koe-tts-panel";

/// Formats the Windows `HKCU\...\Run` command line to launch silently in the tray.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn format_windows_run_command(exe: &Path) -> String {
    format!("\"{}\" serve --no-window", exe.display())
}

/// Formats a macOS `LaunchAgents` plist launching silently in the menu bar.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn format_macos_plist(exe: &Path) -> String {
    let escaped = xml_escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MACOS_PLIST_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
        <string>serve</string>
        <string>--no-window</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
    )
}

#[cfg(any(target_os = "macos", test))]
fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Formats an XDG `.desktop` autostart entry for Linux desktops.
#[cfg(any(all(not(target_os = "windows"), not(target_os = "macos")), test))]
pub(crate) fn format_linux_desktop_entry(exe: &Path) -> String {
    let escaped = exe
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=Koe TTS Panel\n\
Comment=Local offline multilingual TTS server\n\
Exec=\"{escaped}\" serve --headless\n\
Terminal=false\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

/// Returns whether auto-start at login is currently enabled for this OS user.
pub fn is_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows_is_enabled()
    }
    #[cfg(target_os = "macos")]
    {
        macos_plist_path().is_some_and(|p| p.is_file())
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        linux_desktop_path().is_some_and(|p| p.is_file())
    }
}

/// Enables or disables silent auto-start at login for the current OS user.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows_set_enabled(enabled)
    }
    #[cfg(target_os = "macos")]
    {
        macos_set_enabled(enabled)
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        linux_set_enabled(enabled)
    }
}

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn windows_is_enabled() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    let subkey = to_wide(WIN_RUN_SUBKEY);
    let val = to_wide(WIN_VALUE_NAME);
    let mut size: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    status == 0 && size > 2
}

#[cfg(target_os = "windows")]
fn windows_set_enabled(enabled: bool) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };

    let subkey = to_wide(WIN_RUN_SUBKEY);
    let val_name = to_wide(WIN_VALUE_NAME);
    let mut hkey: HKEY = std::ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_status != 0 {
        return Err(format!(
            "无法打开 Windows 启动项注册表键（错误码 {open_status}）"
        ));
    }

    let result = if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        let cmd = format_windows_run_command(&exe);
        let wide = to_wide(&cmd);
        let byte_len = (wide.len() * std::mem::size_of::<u16>()) as u32;
        let st = unsafe {
            RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                wide.as_ptr() as *const u8,
                byte_len,
            )
        };
        if st == 0 {
            Ok(())
        } else {
            Err(format!("写入 Windows 开机自启注册表失败（错误码 {st}）"))
        }
    } else {
        let st = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
        // ERROR_FILE_NOT_FOUND (2) means already removed.
        if st == 0 || st == 2 {
            Ok(())
        } else {
            Err(format!("移除 Windows 开机自启注册表失败（错误码 {st}）"))
        }
    };

    unsafe {
        RegCloseKey(hkey);
    }
    result
}

#[cfg(target_os = "macos")]
fn macos_plist_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        std::path::PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_PLIST_LABEL}.plist")),
    )
}

#[cfg(target_os = "macos")]
fn macos_set_enabled(enabled: bool) -> Result<(), String> {
    let path = macos_plist_path().ok_or_else(|| "无法定位 macOS LaunchAgents 目录".to_string())?;
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 LaunchAgents 目录失败: {e}"))?;
        }
        let plist = format_macos_plist(&exe);
        std::fs::write(&path, plist)
            .map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    } else if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|e| format!("删除 {} 失败: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn linux_desktop_path() -> Option<std::path::PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Some(
            std::path::PathBuf::from(xdg)
                .join("autostart")
                .join("koe-tts-panel.desktop"),
        );
    }
    let home = std::env::var_os("HOME")?;
    Some(
        std::path::PathBuf::from(home)
            .join(".config")
            .join("autostart")
            .join("koe-tts-panel.desktop"),
    )
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn linux_set_enabled(enabled: bool) -> Result<(), String> {
    let path =
        linux_desktop_path().ok_or_else(|| "无法定位 ~/.config/autostart 目录".to_string())?;
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 autostart 目录失败: {e}"))?;
        }
        let entry = format_linux_desktop_entry(&exe);
        std::fs::write(&path, entry)
            .map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    } else if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|e| format!("删除 {} 失败: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_run_command_quotes_unicode_path() {
        let cmd = format_windows_run_command(Path::new(r"D:\应用\koe-tts-panel\koe-tts-panel.exe"));
        assert_eq!(
            cmd,
            r#""D:\应用\koe-tts-panel\koe-tts-panel.exe" serve --no-window"#
        );
    }

    #[test]
    fn macos_plist_escapes_xml_special_chars() {
        let plist = format_macos_plist(Path::new(
            "/Volumes/My & Share/Koe TTS Panel.app/Contents/MacOS/koe-tts-panel",
        ));
        assert!(plist.contains("<string>io.github.strange2000.koe-tts-panel</string>"));
        assert!(plist.contains("My &amp; Share"));
        assert!(plist.contains("<string>--no-window</string>"));
    }

    #[test]
    fn linux_desktop_entry_contains_exec_line() {
        let entry = format_linux_desktop_entry(Path::new("/opt/koe-tts-panel/koe-tts-panel"));
        assert!(entry.contains("Exec=\"/opt/koe-tts-panel/koe-tts-panel\" serve --headless"));
        assert!(entry.contains("Type=Application"));
    }
}
