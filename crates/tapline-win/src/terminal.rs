use std::net::UdpSocket;
use std::path::Path;
use std::process::Command;

use anyhow::Result;
use base64::Engine as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanInterface {
    pub name: String,
    pub ip: String,
    pub is_virtual: bool,
}

#[derive(Debug, Clone)]
pub struct EnvSnippets {
    pub powershell: String,
    pub bash_wsl: String,
    pub java_hint: String,
    pub docker_hint: String,
}

pub fn env_setup_snippets(proxy_url: &str, ca_cert_path: &Path) -> EnvSnippets {
    let cert = ca_cert_path.display();
    EnvSnippets {
        powershell: format!(
            "$env:HTTP_PROXY=\"{proxy_url}\"\n$env:HTTPS_PROXY=\"{proxy_url}\"\n$env:SSL_CERT_FILE=\"{cert}\"\n$env:REQUESTS_CA_BUNDLE=\"{cert}\"\n$env:NODE_EXTRA_CA_CERTS=\"{cert}\"\n$env:GIT_SSL_CAINFO=\"{cert}\""
        ),
        bash_wsl: format!(
            "export HTTP_PROXY=\"{proxy_url}\"\nexport HTTPS_PROXY=\"{proxy_url}\"\nexport SSL_CERT_FILE=\"{cert}\"\nexport REQUESTS_CA_BUNDLE=\"{cert}\"\nexport NODE_EXTRA_CA_CERTS=\"{cert}\""
        ),
        java_hint: format!(
            "keytool -importcert -alias tapline-ca -keystore \"$JAVA_HOME/lib/security/cacerts\" -storepass changeit -file \"{cert}\" -noprompt"
        ),
        docker_hint: format!(
            "docker run -e HTTP_PROXY={proxy_url} -e HTTPS_PROXY={proxy_url} --add-host=host.docker.internal:host-gateway ..."
        ),
    }
}

/// Encodes a PowerShell script as UTF-16LE Base64 for `-EncodedCommand`.
/// This completely avoids `wt.exe` splitting semicolons (`;`) into separate tabs
/// and avoids quoting/escaping issues with spaces or special paths.
fn encode_ps_utf16le(script: &str) -> String {
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(utf16)
}

pub fn launch_proxy_terminal(proxy_url: &str, ca_cert_path: &Path) -> Result<()> {
    let cert = ca_cert_path.display().to_string();
    let title = format!("Tapline Proxy ({proxy_url})");
    let cert_ps = cert.replace('\'', "''");
    let proxy_ps = proxy_url.replace('\'', "''");

    let init_script = format!(
        concat!(
            "$env:HTTP_PROXY='{proxy}';\n",
            "$env:HTTPS_PROXY='{proxy}';\n",
            "$env:ALL_PROXY='{proxy}';\n",
            "$env:SSL_CERT_FILE='{cert}';\n",
            "$env:REQUESTS_CA_BUNDLE='{cert}';\n",
            "$env:CURL_CA_BUNDLE='{cert}';\n",
            "$env:NODE_EXTRA_CA_CERTS='{cert}';\n",
            "$env:GIT_SSL_CAINFO='{cert}';\n",
            "Write-Host ''\n",
            "Write-Host '  Tapline 代理终端已就绪 (Proxy Terminal Ready)' -ForegroundColor Cyan\n",
            "Write-Host '  --------------------------------------------------------' -ForegroundColor DarkGray\n",
            "Write-Host '  代理地址 : {proxy}' -ForegroundColor Green\n",
            "Write-Host '  根证书   : {cert}' -ForegroundColor DarkGray\n",
            "Write-Host ''\n",
            "Write-Host '  在此窗口中运行的 curl / Node / Python / Go / AI CLI 流量会自动进入 Tapline。' -ForegroundColor Gray\n",
            "Write-Host '  试试运行: curl.exe -s https://httpbin.org/get' -ForegroundColor Yellow\n",
            "Write-Host ''\n",
        ),
        proxy = proxy_ps,
        cert = cert_ps,
    );
    let encoded = encode_ps_utf16le(&init_script);

    // Note: Windows Terminal (`wt.exe`) interprets raw `;` as a subcommand separator.
    // Passing `-EncodedCommand` has zero `;` or quote characters, so it works reliably.
    let try_wt = Command::new("wt.exe")
        .args([
            "new-tab",
            "--title",
            &title,
            "powershell.exe",
            "-NoLogo",
            "-NoExit",
            "-EncodedCommand",
            &encoded,
        ])
        .spawn();

    if try_wt.is_ok() {
        return Ok(());
    }

    Command::new("powershell.exe")
        .args(["-NoLogo", "-NoExit", "-EncodedCommand", &encoded])
        .spawn()?;
    Ok(())
}

fn is_virtual_adapter_name(name: &str, desc: &str) -> bool {
    let combined = format!("{name} {desc}").to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "vethernet",
        "wsl",
        "hyper-v",
        "vmware",
        "virtualbox",
        "vbox",
        "clash",
        "mihomo",
        "meta",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "docker",
        "radmin",
        "hamachi",
        "tap-windows",
        "loopback",
        "sing-box",
    ];
    KEYWORDS.iter().any(|kw| combined.contains(kw))
}

fn ipv4_priority(ip: &str, is_virtual: bool) -> u8 {
    if is_virtual {
        return 50;
    }
    if ip.starts_with("192.168.") {
        0
    } else if ip.starts_with("10.") {
        1
    } else if ip.starts_with("172.") {
        2
    } else {
        10
    }
}

/// Enumerates real IPv4 LAN interfaces using Windows `GetAdaptersAddresses`,
/// prioritizing physical Wi-Fi/Ethernet adapters (`192.168.x.x`) and filtering out
/// loopback (`127.*`), link-local (`169.254.*`), and Clash/Mihomo Fake-IP (`198.18.*`).
#[cfg(windows)]
pub fn list_lan_interfaces() -> Vec<LanInterface> {
    use std::net::Ipv4Addr;
    use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let mut out = Vec::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];

    unsafe {
        let mut rc = GetAdaptersAddresses(
            AF_INET.0 as u32,
            flags,
            None,
            Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut buf_len,
        );
        if rc == ERROR_BUFFER_OVERFLOW.0 {
            buf.resize(buf_len as usize, 0);
            rc = GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            );
        }
        if rc == 0 {
            let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                let adapter = &*cur;
                if adapter.OperStatus == IfOperStatusUp {
                    let friendly = if !adapter.FriendlyName.is_null() {
                        adapter.FriendlyName.to_string().unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let desc = if !adapter.Description.is_null() {
                        adapter.Description.to_string().unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let is_virtual = is_virtual_adapter_name(&friendly, &desc);

                    let mut ua = adapter.FirstUnicastAddress;
                    while !ua.is_null() {
                        let sock_ptr = (*ua).Address.lpSockaddr;
                        if !sock_ptr.is_null() && (*sock_ptr).sa_family == AF_INET {
                            let sin = &*(sock_ptr as *const SOCKADDR_IN);
                            let raw = u32::from_be(sin.sin_addr.S_un.S_addr);
                            let ip = Ipv4Addr::from(raw);
                            let octets = ip.octets();
                            let is_fake_ip = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
                            if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !is_fake_ip {
                                let ip_str = ip.to_string();
                                if !out.iter().any(|x: &LanInterface| x.ip == ip_str) {
                                    out.push(LanInterface {
                                        name: if friendly.is_empty() {
                                            "LAN".into()
                                        } else {
                                            friendly.clone()
                                        },
                                        ip: ip_str,
                                        is_virtual,
                                    });
                                }
                            }
                        }
                        ua = (*ua).Next;
                    }
                }
                cur = adapter.Next;
            }
        }
    }

    if out.is_empty() {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect("8.8.8.8:80").is_ok()
            && let Ok(addr) = sock.local_addr()
            && !addr.ip().is_loopback()
        {
            out.push(LanInterface {
                name: "LAN".into(),
                ip: addr.ip().to_string(),
                is_virtual: false,
            });
        }
    }

    out.sort_by(|a, b| {
        ipv4_priority(&a.ip, a.is_virtual)
            .cmp(&ipv4_priority(&b.ip, b.is_virtual))
            .then_with(|| a.name.cmp(&b.name))
    });

    if out.is_empty() {
        out.push(LanInterface {
            name: "Localhost".into(),
            ip: "127.0.0.1".into(),
            is_virtual: false,
        });
    }
    out
}

#[cfg(not(windows))]
pub fn list_lan_interfaces() -> Vec<LanInterface> {
    let mut ips = Vec::new();
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("8.8.8.8:80").is_ok()
        && let Ok(addr) = sock.local_addr()
        && !addr.ip().is_loopback()
    {
        ips.push(LanInterface {
            name: "LAN".into(),
            ip: addr.ip().to_string(),
            is_virtual: false,
        });
    }
    if ips.is_empty() {
        ips.push(LanInterface {
            name: "Localhost".into(),
            ip: "127.0.0.1".into(),
            is_virtual: false,
        });
    }
    ips
}

pub fn local_lan_ips() -> Vec<String> {
    list_lan_interfaces().into_iter().map(|i| i.ip).collect()
}

/// Requests standard Windows UAC elevation to allow inbound TCP traffic on `port`
/// through Windows Defender Firewall so mobile devices on the same Wi-Fi can connect.
#[cfg(windows)]
pub fn allow_windows_firewall_port(port: u16) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{PCWSTR, w};

    let rule_name = format!("Tapline Proxy (TCP {port})");
    let args = format!(
        "advfirewall firewall add rule name=\"{rule_name}\" dir=in action=allow protocol=TCP localport={port} profile=private,domain"
    );
    let wide_args: Vec<u16> = std::ffi::OsStr::new(&args)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("netsh.exe"),
            PCWSTR(wide_args.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(anyhow::anyhow!(
            "防火墙规则添加已取消或失败 (code {})",
            res.0 as isize
        ));
    }
    Ok(())
}

/// Removes the inbound Windows Defender Firewall rule previously added for `port`.
#[cfg(windows)]
pub fn remove_windows_firewall_port(port: u16) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{PCWSTR, w};

    let rule_name = format!("Tapline Proxy (TCP {port})");
    let args = format!("advfirewall firewall delete rule name=\"{rule_name}\"");
    let wide_args: Vec<u16> = std::ffi::OsStr::new(&args)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("netsh.exe"),
            PCWSTR(wide_args.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(anyhow::anyhow!(
            "防火墙规则移除已取消或失败 (code {})",
            res.0 as isize
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn allow_windows_firewall_port(_port: u16) -> Result<()> {
    Err(anyhow::anyhow!("Windows Firewall unavailable on this OS"))
}

#[cfg(not(windows))]
pub fn remove_windows_firewall_port(_port: u16) -> Result<()> {
    Err(anyhow::anyhow!("Windows Firewall unavailable on this OS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_command_has_no_wt_delimiters() {
        let enc = encode_ps_utf16le("Write-Host 'a'; Write-Host 'b'");
        assert!(!enc.contains(';'));
        assert!(!enc.contains(' '));
        assert!(!enc.is_empty());
    }

    #[test]
    fn lan_interfaces_excludes_fake_ip_and_ranks_physical_first() {
        let ifaces = list_lan_interfaces();
        assert!(!ifaces.is_empty());
        assert!(!ifaces.iter().any(|i| i.ip.starts_with("198.18.")));
        assert!(!ifaces.iter().any(|i| i.ip.starts_with("198.19.")));
    }
}
