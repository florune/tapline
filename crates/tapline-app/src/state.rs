use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use parking_lot::Mutex;
use tapline_core::*;
use tapline_proxy::{
    CertAuthority, McpServerHandle, ProxyController, ProxyRuntimeState, ProxyServerHandle,
    ReplayRequest, replay_once,
};
use tapline_win::{
    LanInterface, SystemProxyManager, WatchdogGuard, allow_windows_firewall_port, find_port_owner,
    install_root_cert, install_root_cert_elevated, is_low_integrity_process,
    is_root_cert_installed, launch_proxy_terminal, list_lan_interfaces, local_lan_ips,
    open_cert_file, remove_windows_firewall_port, uninstall_root_cert,
};

pub struct BackendState {
    pub rt: Arc<tokio::runtime::Runtime>,
    pub proxy_state: Arc<ProxyRuntimeState>,
    pub proxy_handle: Mutex<Option<ProxyServerHandle>>,
    pub mcp_handle: Mutex<Option<McpServerHandle>>,
    pub sys_proxy: Mutex<SystemProxyManager>,
    pub watchdog: Mutex<Option<WatchdogGuard>>,
    pub listen_port: Mutex<u16>,
    pub port_conflict_msg: Mutex<Option<String>>,
    pub cert_installed: Mutex<bool>,
    pub low_integrity: bool,
    pub lan_ips: Vec<String>,
    pub lan_interfaces: Mutex<Vec<LanInterface>>,
    pub throughput_kbps: Mutex<VecDeque<f32>>,
    pub last_io_bytes: Mutex<u64>,
}

impl BackendState {
    pub fn bootstrap() -> Result<Arc<Self>> {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("tapline-io")
                .build()
                .context("building tokio runtime")?,
        );

        let mut sys_proxy = SystemProxyManager::new();
        let _ = sys_proxy.recover_if_dirty();

        let cfg = AppConfig::load();
        let spill_dir = AppConfig::data_dir()
            .join("spill")
            .join(format!("pid-{}", std::process::id()));
        let bodies = Arc::new(
            BodyStore::new(spill_dir, cfg.spill_threshold_bytes)
                .context("initializing spill-to-disk body store")?,
        );
        let store = Arc::new(TrafficStore::new(bodies, cfg.ring_buffer_limit));

        // Crash recovery: load last auto-saved session if present
        let snap_path = AppConfig::data_dir().join("last_session.json");
        if snap_path.exists() {
            let _ = store.load_snapshot_into_active(&snap_path);
        }

        let ca = Arc::new(
            CertAuthority::load_or_create().context("loading or generating Root CA")?,
        );
        let cert_installed = is_root_cert_installed(ca.cert_der()).unwrap_or(false);
        let proxy_state =
            ProxyRuntimeState::new(cfg.clone(), store, ca).context("creating proxy runtime")?;

        let desired_port = cfg.port;
        let bind_ip = if cfg.allow_lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
        let (handle, actual_port, conflict_msg) = rt.block_on(async {
            let primary: SocketAddr = (bind_ip, desired_port).into();
            match ProxyController::start(proxy_state.clone(), primary).await {
                Ok(h) => (Some(h), desired_port, None),
                Err(err) => {
                    let owner = find_port_owner(desired_port)
                        .map(|p| format!("{} (PID {})", p.name, p.pid))
                        .unwrap_or_else(|| "another process".into());
                    // Fall back to an available ephemeral port so Tapline still starts cleanly
                    let fallback: SocketAddr = (bind_ip, 0).into();
                    match ProxyController::start(proxy_state.clone(), fallback).await {
                        Ok(h) => {
                            let new_port = h.listen_addr.port();
                            let msg = format!(
                                "Port {desired_port} is in use by {owner}. Switched to port {new_port}."
                            );
                            (Some(h), new_port, Some(msg))
                        }
                        Err(_) => (
                            None,
                            desired_port,
                            Some(format!("Port {desired_port} in use by {owner}: {err}")),
                        ),
                    }
                }
            }
        });

        let mcp_handle = if cfg.mcp.enabled {
            let mcp_port = cfg.mcp.port;
            let ps = proxy_state.clone();
            rt.block_on(async move { McpServerHandle::start(ps, mcp_port).await.ok() })
        } else {
            None
        };

        // Do NOT spawn hidden watchdog until System Proxy is actually enabled
        // (avoids triggering Windows behavioral heuristics on idle startup).
        let watchdog = None;
        let mut history = VecDeque::with_capacity(48);
        for _ in 0..48 {
            history.push_back(0.0);
        }

        Ok(Arc::new(Self {
            rt,
            proxy_state,
            proxy_handle: Mutex::new(handle),
            mcp_handle: Mutex::new(mcp_handle),
            sys_proxy: Mutex::new(sys_proxy),
            watchdog: Mutex::new(watchdog),
            listen_port: Mutex::new(actual_port),
            port_conflict_msg: Mutex::new(conflict_msg),
            cert_installed: Mutex::new(cert_installed),
            low_integrity: is_low_integrity_process(),
            lan_ips: local_lan_ips(),
            lan_interfaces: Mutex::new(list_lan_interfaces()),
            throughput_kbps: Mutex::new(history),
            last_io_bytes: Mutex::new(0),
        }))
    }

    pub fn current_port(&self) -> u16 {
        *self.listen_port.lock()
    }

    pub fn is_system_proxy_active(&self) -> bool {
        self.sys_proxy.lock().is_active()
    }

    pub fn toggle_system_proxy(&self) -> Result<bool> {
        let mut sp = self.sys_proxy.lock();
        if sp.is_active() {
            sp.disable()?;
            *self.proxy_state.detected_upstream.write() = None;
            if let Some(mut wd) = self.watchdog.lock().take() {
                wd.mark_clean_exit();
            }
            Ok(false)
        } else {
            let port = self.current_port();
            let (capture_local, bypass) = {
                let cfg = self.proxy_state.config.read();
                (cfg.capture_localhost, cfg.upstream.bypass_list.clone())
            };
            let detected = sp.enable("127.0.0.1", port, capture_local, &bypass)?;
            *self.proxy_state.detected_upstream.write() = detected;
            let mut wd = self.watchdog.lock();
            if wd.is_none() {
                *wd = WatchdogGuard::spawn().ok();
            }
            Ok(true)
        }
    }

    pub fn restart_proxy_on_port(&self, new_port: u16, allow_lan: bool) -> Result<u16> {
        let was_sys = self.is_system_proxy_active();
        if was_sys {
            let _ = self.sys_proxy.lock().disable();
        }
        if let Some(old) = self.proxy_handle.lock().take() {
            self.rt.block_on(async move { old.stop_and_wait().await });
        }
        let bind_ip = if allow_lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
        let addr: SocketAddr = (bind_ip, new_port).into();
        let ps = self.proxy_state.clone();
        let handle = self
            .rt
            .block_on(async move { ProxyController::start(ps, addr).await })?;
        let actual = handle.listen_addr.port();
        *self.proxy_handle.lock() = Some(handle);
        *self.listen_port.lock() = actual;
        *self.port_conflict_msg.lock() = None;
        {
            let mut cfg = self.proxy_state.config.write();
            cfg.port = actual;
            cfg.allow_lan = allow_lan;
            let _ = cfg.save();
        }
        if was_sys {
            let _ = self.toggle_system_proxy();
        }
        Ok(actual)
    }

    pub fn toggle_mcp(&self, enable: bool, port: u16) -> Result<bool> {
        if let Some(old) = self.mcp_handle.lock().take() {
            old.stop();
        }
        if enable {
            let ps = self.proxy_state.clone();
            let h = self
                .rt
                .block_on(async move { McpServerHandle::start(ps, port).await })?;
            *self.mcp_handle.lock() = Some(h);
        }
        {
            let mut cfg = self.proxy_state.config.write();
            cfg.mcp.enabled = enable;
            cfg.mcp.port = port;
            let _ = cfg.save();
        }
        Ok(enable)
    }

    pub fn is_mcp_running(&self) -> bool {
        self.mcp_handle.lock().is_some()
    }

    pub fn install_cert(&self) -> Result<()> {
        install_root_cert(self.proxy_state.ca.cert_der())?;
        *self.cert_installed.lock() = true;
        Ok(())
    }

    pub fn install_cert_elevated(&self) -> Result<()> {
        let cer = self.proxy_state.ca.cert_cer_path();
        install_root_cert_elevated(&cer)
    }

    pub fn open_cert_file(&self) -> Result<()> {
        let cer = self.proxy_state.ca.cert_cer_path();
        open_cert_file(&cer)
    }

    pub fn uninstall_cert(&self) -> Result<bool> {
        let removed = uninstall_root_cert(self.proxy_state.ca.cert_der())?;
        self.refresh_cert_status();
        Ok(removed)
    }

    pub fn refresh_cert_status(&self) -> bool {
        let installed = is_root_cert_installed(self.proxy_state.ca.cert_der()).unwrap_or(false);
        *self.cert_installed.lock() = installed;
        installed
    }

    pub fn launch_terminal(&self) -> Result<()> {
        let url = format!("http://127.0.0.1:{}", self.current_port());
        launch_proxy_terminal(&url, self.proxy_state.ca.cert_pem_path())
    }

    pub fn refresh_lan_interfaces(&self) -> Vec<LanInterface> {
        let list = list_lan_interfaces();
        *self.lan_interfaces.lock() = list.clone();
        list
    }

    pub fn allow_firewall_for_current_port(&self) -> Result<()> {
        allow_windows_firewall_port(self.current_port())
    }

    pub fn remove_firewall_for_current_port(&self) -> Result<()> {
        remove_windows_firewall_port(self.current_port())
    }

    pub fn replay_async(&self, req: ReplayRequest) {
        let ps = self.proxy_state.clone();
        self.rt.spawn(async move {
            let _ = replay_once(ps, req).await;
        });
    }

    pub fn sample_throughput(&self, interval_secs: f32) {
        let stats = self.proxy_state.store.stats();
        let total = stats.bytes_rx_total + stats.bytes_tx_total;
        let mut last = self.last_io_bytes.lock();
        let delta = total.saturating_sub(*last);
        *last = total;
        let kbps = (delta as f32 / 1024.0) / interval_secs.max(0.05);
        let mut hist = self.throughput_kbps.lock();
        if hist.len() >= 48 {
            hist.pop_front();
        }
        hist.push_back(kbps);
    }

    pub fn open_in_external_editor(&self, content: &str, ext: &str) -> Result<PathBuf> {
        let tmp = std::env::temp_dir().join(format!("tapline-edit-{}.{ext}", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, content)?;
        let editor = self.proxy_state.config.read().external_editor.clone();
        let cmd = if editor.trim().is_empty() {
            "notepad".to_string()
        } else {
            editor
        };
        std::process::Command::new(&cmd).arg(&tmp).spawn().or_else(|_| {
            std::process::Command::new("notepad.exe").arg(&tmp).spawn()
        })?;
        Ok(tmp)
    }

    pub fn shutdown_cleanly(&self) {
        self.proxy_state.breakpoints.resume_all();
        let _ = self.sys_proxy.lock().disable();
        if let Some(h) = self.proxy_handle.lock().take() {
            h.stop();
        }
        if let Some(m) = self.mcp_handle.lock().take() {
            m.stop();
        }
        let snap_path = AppConfig::data_dir().join("last_session.json");
        let _ = self.proxy_state.store.save_active_snapshot(&snap_path);
        let _ = self.proxy_state.config.read().save();
        if let Some(mut wd) = self.watchdog.lock().take() {
            wd.mark_clean_exit();
        }
    }
}
