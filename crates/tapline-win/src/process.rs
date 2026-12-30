use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tapline_core::ProcessInfo;

static PID_CACHE: LazyLock<Mutex<HashMap<u32, (ProcessInfo, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn resolve_tcp_client_process(client_ip: IpAddr, client_port: u16) -> Option<ProcessInfo> {
    if !client_ip.is_loopback() {
        return None;
    }
    let pid = lookup_tcp_owner_pid(client_ip, client_port, false)?;
    resolve_pid_info(pid)
}

pub fn find_port_owner(port: u16) -> Option<ProcessInfo> {
    let pid = lookup_tcp_owner_pid(IpAddr::from([127, 0, 0, 1]), port, true)
        .or_else(|| lookup_tcp_owner_pid(IpAddr::from([0u16; 8]), port, true))?;
    resolve_pid_info(pid)
}

#[cfg(windows)]
fn lookup_tcp_owner_pid(ip: IpAddr, port: u16, listen_only: bool) -> Option<u32> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6TABLE_OWNER_PID,
        MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

    let family = match ip {
        IpAddr::V4(_) => AF_INET.0 as u32,
        IpAddr::V6(_) => AF_INET6.0 as u32,
    };

    unsafe {
        let mut size = 0u32;
        let _ = GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize + 64];
        let ret = GetExtendedTcpTable(
            Some(buf.as_mut_ptr() as *mut _),
            &mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
        if ret != 0 {
            return None;
        }

        match ip {
            IpAddr::V4(_) => {
                let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                let count = table.dwNumEntries as usize;
                let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
                for row in rows {
                    let local_port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
                    if local_port != port {
                        continue;
                    }
                    if listen_only {
                        if row.dwState == MIB_TCP_STATE_LISTEN.0 as u32 {
                            return Some(row.dwOwningPid);
                        }
                    } else if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                        return Some(row.dwOwningPid);
                    }
                }
            }
            IpAddr::V6(_) => {
                let table = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                let count = table.dwNumEntries as usize;
                let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
                for row in rows {
                    let local_port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
                    if local_port != port {
                        continue;
                    }
                    if listen_only {
                        if row.dwState == MIB_TCP_STATE_LISTEN.0 as u32 {
                            return Some(row.dwOwningPid);
                        }
                    } else if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                        return Some(row.dwOwningPid);
                    }
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn resolve_pid_info(pid: u32) -> Option<ProcessInfo> {
    if pid == 0 {
        return Some(ProcessInfo {
            pid: 0,
            name: "System".into(),
            path: None,
        });
    }
    {
        let cache = PID_CACHE.lock();
        if let Some((info, ts)) = cache.get(&pid)
            && ts.elapsed() < Duration::from_secs(15)
        {
            return Some(info.clone());
        }
    }

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    let info = unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Some(ProcessInfo {
                pid,
                name: format!("pid:{pid}"),
                path: None,
            });
        };
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);

        if ok && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let name = std::path::Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string();
            ProcessInfo {
                pid,
                name,
                path: Some(full),
            }
        } else {
            ProcessInfo {
                pid,
                name: format!("pid:{pid}"),
                path: None,
            }
        }
    };

    let mut cache = PID_CACHE.lock();
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(pid, (info.clone(), Instant::now()));
    Some(info)
}

#[cfg(not(windows))]
fn lookup_tcp_owner_pid(_: IpAddr, _: u16, _: bool) -> Option<u32> {
    None
}

#[cfg(not(windows))]
fn resolve_pid_info(_: u32) -> Option<ProcessInfo> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn finds_current_process_listening_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let owner = find_port_owner(port).unwrap();
        assert_eq!(owner.pid, std::process::id());
        assert!(!owner.name.is_empty());
    }
}
