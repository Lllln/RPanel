//! Cross-platform launch-at-login support (macOS LaunchAgent & Windows HKCU Run key).

use std::path::Path;

#[cfg(any(target_os = "macos", test))]
const MACOS_LAUNCH_AGENT_LABEL: &str = "com.rpanel.app";

#[cfg(windows)]
const WINDOWS_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const WINDOWS_STARTUP_APPROVED_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const WINDOWS_VALUE_NAME: &str = "RPanel";

/// Whether launch-at-login is supported on the current OS.
pub const fn is_supported() -> bool {
    cfg!(any(target_os = "macos", windows))
}

/// Query whether RPanel is currently registered to start automatically at login.
pub fn is_enabled() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::is_enabled()
    }

    #[cfg(windows)]
    {
        windows_impl::is_enabled()
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

/// Enable or disable automatic launch at user login for the current executable.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::set_enabled(enabled)
    }

    #[cfg(windows)]
    {
        windows_impl::set_enabled(enabled)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = enabled;
        Err("当前操作系统暂不支持开机自启动".to_string())
    }
}

#[cfg(any(target_os = "macos", test))]
fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(any(target_os = "macos", test))]
fn render_macos_launch_agent_plist(exe_path: &Path) -> String {
    let escaped_exe = xml_escape(&exe_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{MACOS_LAUNCH_AGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{escaped_exe}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
"#
    )
}

#[cfg(any(windows, test))]
fn format_windows_run_command(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let cleaned = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    format!("\"{cleaned}\"")
}

#[cfg(any(windows, test))]
fn is_startup_approved_disabled(data: &[u8]) -> bool {
    // Windows Task Manager marks disabled HKCU\...\Run entries with an odd first byte
    // (typically 0x03 or 0x07), while enabled entries use an even byte (0x02 or 0x06).
    data.first().is_some_and(|&flag| (flag & 1) == 1)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::env;
    use std::fs;
    use std::io::ErrorKind;
    use std::path::PathBuf;

    use super::{MACOS_LAUNCH_AGENT_LABEL, render_macos_launch_agent_plist};

    fn launch_agent_plist_path() -> Result<PathBuf, String> {
        let home = env::var_os("HOME").ok_or_else(|| "无法读取 HOME 环境变量".to_string())?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCH_AGENT_LABEL}.plist")))
    }

    pub fn is_enabled() -> bool {
        launch_agent_plist_path()
            .map(|path| path.is_file())
            .unwrap_or(false)
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        let plist_path = launch_agent_plist_path()?;
        if !enabled {
            match fs::remove_file(&plist_path) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
                Err(err) => {
                    return Err(format!(
                        "删除启动项配置失败（{}）: {err}",
                        plist_path.display()
                    ));
                }
            }
        }

        let exe_path =
            env::current_exe().map_err(|err| format!("获取当前程序路径失败: {err}"))?;
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("创建 LaunchAgents 目录失败: {err}"))?;
        }

        let plist = render_macos_launch_agent_plist(&exe_path);
        let tmp_path = plist_path.with_extension("plist.tmp");
        fs::write(&tmp_path, plist.as_bytes())
            .map_err(|err| format!("写入启动项配置失败: {err}"))?;
        if let Err(err) = fs::rename(&tmp_path, &plist_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("保存启动项配置失败: {err}"));
        }
        Ok(())
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::env;

    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
        RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    use super::{
        WINDOWS_RUN_SUBKEY, WINDOWS_STARTUP_APPROVED_SUBKEY, WINDOWS_VALUE_NAME,
        format_windows_run_command, is_startup_approved_disabled,
    };

    struct OwnedHkey(HKEY);

    impl Drop for OwnedHkey {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened/created via Win32 Registry APIs and is owned exclusively.
                let _ = unsafe { RegCloseKey(self.0) };
            }
        }
    }

    pub fn is_enabled() -> bool {
        let subkey = HSTRING::from(WINDOWS_RUN_SUBKEY);
        let value_name = HSTRING::from(WINDOWS_VALUE_NAME);
        let mut cb_data: u32 = 0;

        // SAFETY: Querying size only (`pvdata = None`) for a well-formed UTF-16 key & value name.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &subkey,
                &value_name,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut cb_data),
            )
        };
        // A non-empty UTF-16 REG_SZ has at least 1 character plus null terminator (> 2 bytes).
        if status != ERROR_SUCCESS || cb_data <= 2 {
            return false;
        }

        // Respect Task Manager's StartupApproved override if the user disabled it there.
        let approved_subkey = HSTRING::from(WINDOWS_STARTUP_APPROVED_SUBKEY);
        let mut approved_buf = [0u8; 32];
        let mut approved_len = approved_buf.len() as u32;
        // SAFETY: `approved_buf` is valid for `approved_len` bytes.
        let approved_status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &approved_subkey,
                &value_name,
                RRF_RT_REG_BINARY,
                None,
                Some(approved_buf.as_mut_ptr().cast()),
                Some(&mut approved_len),
            )
        };
        if (approved_status == ERROR_SUCCESS || approved_status == ERROR_MORE_DATA)
            && approved_len > 0
        {
            let slice_len = (approved_len as usize).min(approved_buf.len());
            if is_startup_approved_disabled(&approved_buf[..slice_len]) {
                return false;
            }
        }

        true
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        let subkey = HSTRING::from(WINDOWS_RUN_SUBKEY);
        let value_name = HSTRING::from(WINDOWS_VALUE_NAME);

        if enabled {
            let exe_path =
                env::current_exe().map_err(|err| format!("获取当前程序路径失败: {err}"))?;
            let command = format_windows_run_command(&exe_path);
            let utf16_bytes: Vec<u8> = command
                .encode_utf16()
                .chain(std::iter::once(0u16))
                .flat_map(u16::to_le_bytes)
                .collect();

            let mut raw_key = HKEY::default();
            // SAFETY: Valid HKEY, UTF-16 subkey, and out pointer.
            let open_status = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &subkey,
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut raw_key,
                    None,
                )
            };
            if open_status != ERROR_SUCCESS {
                return Err(format!("打开 Windows 启动项注册表失败: {:?}", open_status));
            }
            let key = OwnedHkey(raw_key);

            // SAFETY: `key.0` is an open registry key with `KEY_SET_VALUE`, and `utf16_bytes` is a
            // null-terminated UTF-16LE buffer for `REG_SZ`.
            let set_status = unsafe {
                RegSetValueExW(key.0, &value_name, None, REG_SZ, Some(&utf16_bytes))
            };
            if set_status != ERROR_SUCCESS {
                return Err(format!("写入 Windows 启动项失败: {:?}", set_status));
            }

            // Clear any previous Task Manager disabled state so re-enabling takes effect immediately.
            delete_registry_value_best_effort(WINDOWS_STARTUP_APPROVED_SUBKEY, WINDOWS_VALUE_NAME);
            Ok(())
        } else {
            let mut raw_key = HKEY::default();
            // SAFETY: Valid HKEY, UTF-16 subkey, and out pointer.
            let open_status = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    &subkey,
                    None,
                    KEY_SET_VALUE,
                    &mut raw_key,
                )
            };
            if open_status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_status != ERROR_SUCCESS {
                return Err(format!("打开 Windows 启动项注册表失败: {:?}", open_status));
            }
            let key = OwnedHkey(raw_key);

            // SAFETY: `key.0` is an open registry key with `KEY_SET_VALUE`.
            let delete_status = unsafe { RegDeleteValueW(key.0, &value_name) };
            if delete_status != ERROR_SUCCESS && delete_status != ERROR_FILE_NOT_FOUND {
                return Err(format!("移除 Windows 启动项失败: {:?}", delete_status));
            }

            delete_registry_value_best_effort(WINDOWS_STARTUP_APPROVED_SUBKEY, WINDOWS_VALUE_NAME);
            Ok(())
        }
    }

    fn delete_registry_value_best_effort(subkey_str: &str, value_str: &str) {
        let subkey = HSTRING::from(subkey_str);
        let value_name = HSTRING::from(value_str);
        let mut raw_key = HKEY::default();
        // SAFETY: Valid HKEY, UTF-16 subkey, and out pointer.
        let open_status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &subkey,
                None,
                KEY_SET_VALUE,
                &mut raw_key,
            )
        };
        if open_status == ERROR_SUCCESS {
            let key = OwnedHkey(raw_key);
            // SAFETY: `key.0` is an open registry key with `KEY_SET_VALUE`.
            let _ = unsafe { RegDeleteValueW(key.0, &value_name) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn renders_valid_macos_launch_agent_plist_with_xml_escaping() {
        let plist = render_macos_launch_agent_plist(Path::new(
            "/Applications/R&P <Test>/RPanel.app/Contents/MacOS/rpanel",
        ));
        assert!(plist.contains("<string>com.rpanel.app</string>"));
        assert!(plist.contains(
            "<string>/Applications/R&amp;P &lt;Test&gt;/RPanel.app/Contents/MacOS/rpanel</string>"
        ));
        assert!(plist.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(plist.contains("<key>KeepAlive</key>\n  <false/>"));
        assert!(plist.contains("<key>ProcessType</key>\n  <string>Interactive</string>"));
    }

    #[test]
    fn formats_windows_run_command_with_quotes_and_strips_verbatim_prefix() {
        assert_eq!(
            format_windows_run_command(Path::new(r"C:\Program Files\RPanel\rpanel.exe")),
            r#""C:\Program Files\RPanel\rpanel.exe""#
        );
        assert_eq!(
            format_windows_run_command(Path::new(r"\\?\C:\Users\Alice\RPanel\rpanel.exe")),
            r#""C:\Users\Alice\RPanel\rpanel.exe""#
        );
    }

    #[test]
    fn interprets_windows_startup_approved_flags() {
        assert!(!is_startup_approved_disabled(&[]));
        assert!(!is_startup_approved_disabled(&[0x02, 0x00, 0x00, 0x00]));
        assert!(!is_startup_approved_disabled(&[0x06, 0x00, 0x00, 0x00]));
        assert!(is_startup_approved_disabled(&[0x03, 0x00, 0x00, 0x00]));
        assert!(is_startup_approved_disabled(&[0x07, 0x00, 0x00, 0x00]));
    }
}
