use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tapline_core::AppConfig;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxySnapshot {
    pub proxy_enable: u32,
    pub proxy_server: Option<String>,
    pub proxy_override: Option<String>,
    pub tapline_addr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedUpstream {
    pub host: String,
    pub port: u16,
    pub is_socks5: bool,
    pub raw: String,
}

pub fn backup_file_path() -> PathBuf {
    AppConfig::data_dir().join("proxy_backup.json")
}

pub fn sentinel_file_path() -> PathBuf {
    AppConfig::data_dir().join(format!("clean-exit-{}.flag", std::process::id()))
}

pub struct SystemProxyManager {
    backup_path: PathBuf,
    active: bool,
}

impl SystemProxyManager {
    pub fn new() -> Self {
        Self {
            backup_path: backup_file_path(),
            active: false,
        }
    }

    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// If a previous Tapline instance crashed before watchdog could restore,
    /// restore the saved Windows system proxy snapshot on startup.
    pub fn recover_if_dirty(&mut self) -> Result<bool> {
        if self.backup_path.exists() {
            restore_system_proxy_from_file(&self.backup_path)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn enable(
        &mut self,
        listen_host: &str,
        port: u16,
        capture_localhost: bool,
        extra_bypass: &[String],
    ) -> Result<Option<DetectedUpstream>> {
        let tapline_addr = format!("{listen_host}:{port}");
        let detected = detect_existing_upstream(&tapline_addr);

        if !self.backup_path.exists() {
            let snap = read_current_snapshot(&tapline_addr)?;
            if let Some(parent) = self.backup_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&self.backup_path, serde_json::to_string_pretty(&snap)?)?;
        }

        let mut overrides: Vec<String> = Vec::new();
        if capture_localhost {
            // Special WinInet/Chromium token telling clients NOT to bypass loopback.
            overrides.push("<-loopback>".into());
        } else {
            overrides.push("localhost".into());
            overrides.push("127.*".into());
            overrides.push("10.*".into());
            overrides.push("192.168.*".into());
            overrides.push("<local>".into());
        }
        for item in extra_bypass {
            let trimmed = item.trim();
            if !trimmed.is_empty() && !overrides.iter().any(|o| o.eq_ignore_ascii_case(trimmed)) {
                if capture_localhost
                    && matches!(
                        trimmed.to_ascii_lowercase().as_str(),
                        "localhost" | "127.0.0.1" | "127.*" | "::1" | "<local>"
                    )
                {
                    continue;
                }
                overrides.push(trimmed.to_string());
            }
        }
        let override_str = overrides.join(";");
        write_proxy_settings(1, Some(&tapline_addr), Some(&override_str)).map_err(|e| {
            if crate::cert::is_low_integrity_process() {
                anyhow::anyhow!(
                    "当前进程处于 Windows 低完整性模式，系统禁止修改系统代理注册表。请将 tapline.exe 复制到普通目录运行。"
                )
            } else {
                e
            }
        })?;
        self.active = true;
        Ok(detected)
    }

    pub fn disable(&mut self) -> Result<()> {
        if self.backup_path.exists() {
            restore_system_proxy_from_file(&self.backup_path)?;
        } else if self.active {
            write_proxy_settings(0, None, None)?;
        }
        self.active = false;
        Ok(())
    }
}

impl Default for SystemProxyManager {
    fn default() -> Self {
        Self::new()
    }
}

pub fn detect_existing_upstream(tapline_addr: &str) -> Option<DetectedUpstream> {
    let snap = read_current_snapshot(tapline_addr).ok()?;
    if snap.proxy_enable == 0 {
        return None;
    }
    let raw = snap.proxy_server?.trim().to_string();
    if raw.is_empty() || raw.eq_ignore_ascii_case(tapline_addr) {
        return None;
    }
    parse_wininet_proxy_server(&raw, tapline_addr)
}

pub fn parse_wininet_proxy_server(raw: &str, ignore_addr: &str) -> Option<DetectedUpstream> {
    // WinInet supports either `127.0.0.1:7890` or `http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7891`
    let mut candidate = raw.trim();
    let mut is_socks5 = false;

    if candidate.contains('=') {
        let mut chosen = None;
        for part in candidate.split(';') {
            if let Some((scheme, addr)) = part.split_once('=') {
                let s = scheme.trim().to_ascii_lowercase();
                if s == "https" || s == "http" {
                    chosen = Some((addr.trim(), false));
                    break;
                } else if s == "socks" && chosen.is_none() {
                    chosen = Some((addr.trim(), true));
                }
            }
        }
        let (addr, socks) = chosen?;
        candidate = addr;
        is_socks5 = socks;
    }

    let cleaned = candidate
        .strip_prefix("http://")
        .or_else(|| candidate.strip_prefix("https://"))
        .or_else(|| {
            if let Some(rest) = candidate.strip_prefix("socks5://") {
                is_socks5 = true;
                Some(rest)
            } else {
                None
            }
        })
        .unwrap_or(candidate)
        .trim_end_matches('/');

    if cleaned.eq_ignore_ascii_case(ignore_addr) {
        return None;
    }

    let (host, port_str) = cleaned.rsplit_once(':')?;
    let port = port_str.parse::<u16>().ok()?;
    Some(DetectedUpstream {
        host: host.trim_matches(['[', ']']).to_string(),
        port,
        is_socks5,
        raw: raw.to_string(),
    })
}

pub fn restore_system_proxy_from_file(backup_path: &Path) -> Result<()> {
    let raw = fs::read_to_string(backup_path)
        .with_context(|| format!("reading proxy backup {}", backup_path.display()))?;
    let snap: ProxySnapshot = serde_json::from_str(&raw)?;
    write_proxy_settings(
        snap.proxy_enable,
        snap.proxy_server.as_deref(),
        snap.proxy_override.as_deref(),
    )?;
    let _ = fs::remove_file(backup_path);
    Ok(())
}

#[cfg(windows)]
fn read_current_snapshot(tapline_addr: &str) -> Result<ProxySnapshot> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::core::PCWSTR;

    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let mut hkey = HKEY::default();
    unsafe {
        let err = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        );
        if err.is_err() {
            return Ok(ProxySnapshot {
                proxy_enable: 0,
                proxy_server: None,
                proxy_override: None,
                tapline_addr: tapline_addr.to_string(),
            });
        }
        let proxy_enable = query_reg_dword(hkey, "ProxyEnable").unwrap_or(0);
        let proxy_server = query_reg_sz(hkey, "ProxyServer");
        let proxy_override = query_reg_sz(hkey, "ProxyOverride");
        let _ = RegCloseKey(hkey);
        Ok(ProxySnapshot {
            proxy_enable,
            proxy_server,
            proxy_override,
            tapline_addr: tapline_addr.to_string(),
        })
    }
}

#[cfg(windows)]
fn write_proxy_settings(
    enable: u32,
    server: Option<&str>,
    override_str: Option<&str>,
) -> Result<()> {
    use windows::Win32::Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let mut hkey = HKEY::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .context("Failed to open Windows Internet Settings registry key")?;

        let name_enable = wide("ProxyEnable");
        let bytes = enable.to_le_bytes();
        let _ = RegSetValueExW(
            hkey,
            PCWSTR(name_enable.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&bytes),
        );

        let name_server = wide("ProxyServer");
        if let Some(s) = server {
            let w = wide(s);
            let b = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(name_server.as_ptr()), Some(0), REG_SZ, Some(b));
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(name_server.as_ptr()));
        }

        let name_override = wide("ProxyOverride");
        if let Some(o) = override_str {
            let w = wide(o);
            let b = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
            let _ = RegSetValueExW(
                hkey,
                PCWSTR(name_override.as_ptr()),
                Some(0),
                REG_SZ,
                Some(b),
            );
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(name_override.as_ptr()));
        }

        let _ = RegCloseKey(hkey);

        let _ = InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0);
        let _ = InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0);
    }
    Ok(())
}

#[cfg(windows)]
unsafe fn query_reg_dword(
    hkey: windows::Win32::System::Registry::HKEY,
    name: &str,
) -> Option<u32> {
    use windows::Win32::System::Registry::{REG_VALUE_TYPE, RegQueryValueExW};
    use windows::core::PCWSTR;

    let wname = wide(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut data = [0u8; 4];
    let mut len = 4u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(data.as_mut_ptr()),
            Some(&mut len),
        )
    };
    if res.is_ok() && len == 4 {
        Some(u32::from_le_bytes(data))
    } else {
        None
    }
}

#[cfg(windows)]
unsafe fn query_reg_sz(
    hkey: windows::Win32::System::Registry::HKEY,
    name: &str,
) -> Option<String> {
    use windows::Win32::System::Registry::{REG_VALUE_TYPE, RegQueryValueExW};
    use windows::core::PCWSTR;

    let wname = wide(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut len = 0u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut len),
        )
    };
    if res.is_err() || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    if res.is_err() {
        return None;
    }
    let u16s: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    Some(String::from_utf16_lossy(&u16s[..end]))
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

#[cfg(not(windows))]
fn read_current_snapshot(tapline_addr: &str) -> Result<ProxySnapshot> {
    Ok(ProxySnapshot {
        proxy_enable: 0,
        proxy_server: None,
        proxy_override: None,
        tapline_addr: tapline_addr.to_string(),
    })
}

#[cfg(not(windows))]
fn write_proxy_settings(_: u32, _: Option<&str>, _: Option<&str>) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clash_and_wininet_proxy_formats() {
        let d1 = parse_wininet_proxy_server("127.0.0.1:7890", "127.0.0.1:8899").unwrap();
        assert_eq!(d1.host, "127.0.0.1");
        assert_eq!(d1.port, 7890);
        assert!(!d1.is_socks5);

        let d2 = parse_wininet_proxy_server(
            "http=127.0.0.1:10809;https=127.0.0.1:10809",
            "127.0.0.1:8899",
        )
        .unwrap();
        assert_eq!(d2.port, 10809);

        assert!(parse_wininet_proxy_server("127.0.0.1:8899", "127.0.0.1:8899").is_none());
    }
}
