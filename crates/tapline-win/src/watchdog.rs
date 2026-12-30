use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::Result;

use crate::proxy::{backup_file_path, restore_system_proxy_from_file, sentinel_file_path};

/// Spawns a tiny same-binary watchdog child (`tapline --watchdog ...`) that
/// blocks on the parent PID handle with zero CPU. If the parent crashes or is
/// force-killed without creating the clean-exit sentinel, the watchdog restores
/// the Windows system proxy immediately so the user never loses internet.
pub struct WatchdogGuard {
    sentinel_path: PathBuf,
    child: Option<Child>,
}

impl WatchdogGuard {
    pub fn spawn() -> Result<Self> {
        let backup_path = backup_file_path();
        let sentinel_path = sentinel_file_path();
        let _ = fs::remove_file(&sentinel_path);

        let exe = std::env::current_exe()?;
        let pid = std::process::id().to_string();

        let mut cmd = Command::new(exe);
        cmd.arg("--watchdog")
            .arg(&pid)
            .arg(&backup_path)
            .arg(&sentinel_path);

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd.spawn().ok();
        Ok(Self {
            sentinel_path,
            child,
        })
    }

    pub fn mark_clean_exit(&mut self) {
        if let Some(parent) = self.sentinel_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&self.sentinel_path, b"ok");
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
        }
    }
}

impl Drop for WatchdogGuard {
    fn drop(&mut self) {
        self.mark_clean_exit();
    }
}

pub fn run_watchdog_main(parent_pid: u32, backup_path: &Path, sentinel_path: &Path) {
    wait_for_parent_exit(parent_pid);

    if sentinel_path.exists() {
        let _ = fs::remove_file(sentinel_path);
        return;
    }

    if backup_path.exists() {
        let _ = restore_system_proxy_from_file(backup_path);
    }
}

#[cfg(windows)]
fn wait_for_parent_exit(parent_pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) {
            let _ = WaitForSingleObject(handle, INFINITE);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn wait_for_parent_exit(_: u32) {}
