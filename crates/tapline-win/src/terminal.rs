use std::net::UdpSocket;
use std::path::Path;
use std::process::Command;

use anyhow::Result;
use base64::Engine as _;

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

pub fn local_lan_ips() -> Vec<String> {
    let mut ips = Vec::new();
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("8.8.8.8:80").is_ok()
        && let Ok(addr) = sock.local_addr()
        && !addr.ip().is_loopback()
    {
        ips.push(addr.ip().to_string());
    }
    if ips.is_empty() {
        ips.push("127.0.0.1".into());
    }
    ips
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
}
