pub mod backdrop;
pub mod cert;
pub mod process;
pub mod proxy;
pub mod terminal;
pub mod watchdog;

pub use backdrop::{apply_windows_backdrop, is_windows_dark_mode, read_windows_accent_rgb};
pub use cert::{
    dpapi_protect, dpapi_unprotect, install_root_cert, install_root_cert_elevated,
    is_low_integrity_process, is_root_cert_installed, open_cert_file, uninstall_root_cert,
};
pub use process::{find_port_owner, resolve_tcp_client_process};
pub use proxy::{
    DetectedUpstream, ProxySnapshot, SystemProxyManager, detect_existing_upstream,
    restore_system_proxy_from_file,
};
pub use terminal::{
    EnvSnippets, LanInterface, allow_windows_firewall_port, env_setup_snippets,
    launch_proxy_terminal, list_lan_interfaces, local_lan_ips, remove_windows_firewall_port,
};
pub use watchdog::{WatchdogGuard, run_watchdog_main};
