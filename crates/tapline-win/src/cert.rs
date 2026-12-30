use std::path::Path;

use anyhow::{Result, anyhow};

/// Returns `true` when the current process runs below Medium Integrity
/// (e.g. `SECURITY_MANDATORY_LOW_RID = 0x1000`).
///
/// On Windows, any `.exe` that inherits an NTFS `Mandatory Label\Low Mandatory Level`
/// from a sandboxed folder is automatically launched at Low Integrity, where Windows
/// Mandatory Integrity Control blocks writes to `CurrentUser\ROOT`, WinInet system proxy
/// registry keys, and `%LOCALAPPDATA%` with `ERROR_ACCESS_DENIED (0x80070005)`.
#[cfg(windows)]
pub fn is_low_integrity_process() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut needed);
        let is_low = if needed > 0 {
            let mut buf = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenIntegrityLevel,
                Some(buf.as_mut_ptr() as *mut _),
                needed,
                &mut needed,
            )
            .is_ok()
            {
                let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
                let sid = label.Label.Sid;
                if !sid.is_invalid() {
                    let count_ptr = GetSidSubAuthorityCount(sid);
                    if !count_ptr.is_null() && *count_ptr > 0 {
                        let last_idx = (*count_ptr - 1) as u32;
                        let rid_ptr = GetSidSubAuthority(sid, last_idx);
                        if !rid_ptr.is_null() {
                            // SECURITY_MANDATORY_MEDIUM_RID = 0x2000
                            *rid_ptr < 0x2000
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        let _ = CloseHandle(token);
        is_low
    }
}

#[cfg(windows)]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| anyhow!("DPAPI CryptProtectData failed: {e}"))?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            output.pbData as *mut _,
        )));
        Ok(result)
    }
}

#[cfg(windows)]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| anyhow!("DPAPI CryptUnprotectData failed: {e}"))?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            output.pbData as *mut _,
        )));
        Ok(result)
    }
}

#[cfg(windows)]
fn is_cert_in_system_root(der: &[u8], store_location_flag: u32) -> Result<bool> {
    use windows::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE,
        CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W, CERT_STORE_READONLY_FLAG,
        CertCloseStore, CertEnumCertificatesInStore, CertFreeCertificateContext, CertOpenStore,
    };
    use windows::core::w;

    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            CERT_QUERY_ENCODING_TYPE(0),
            None,
            CERT_OPEN_STORE_FLAGS(store_location_flag)
                | CERT_STORE_READONLY_FLAG
                | CERT_STORE_OPEN_EXISTING_FLAG,
            Some(w!("ROOT").as_ptr() as *const _),
        )?;
        let mut prev: *const CERT_CONTEXT = std::ptr::null();
        let mut found = false;
        loop {
            let next = CertEnumCertificatesInStore(store, Some(prev));
            if next.is_null() {
                break;
            }
            let encoded =
                std::slice::from_raw_parts((*next).pbCertEncoded, (*next).cbCertEncoded as usize);
            if encoded == der {
                found = true;
                let _ = CertFreeCertificateContext(Some(next));
                break;
            }
            prev = next;
        }
        let _ = CertCloseStore(Some(store), 0);
        Ok(found)
    }
}

/// Checks both `CurrentUser\ROOT` and `LocalMachine\ROOT` (read-only) so certificates
/// installed via either one-click user install, UAC machine install, or Windows wizard
/// are detected accurately — even if the process runs at Low Integrity.
#[cfg(windows)]
pub fn is_root_cert_installed(der: &[u8]) -> Result<bool> {
    use windows::Win32::Security::Cryptography::{
        CERT_SYSTEM_STORE_CURRENT_USER, CERT_SYSTEM_STORE_LOCAL_MACHINE,
    };

    if let Ok(true) = is_cert_in_system_root(der, CERT_SYSTEM_STORE_CURRENT_USER) {
        return Ok(true);
    }
    if let Ok(true) = is_cert_in_system_root(der, CERT_SYSTEM_STORE_LOCAL_MACHINE) {
        return Ok(true);
    }
    Ok(false)
}

/// Installs the Tapline Root CA into `CurrentUser\ROOT`.
/// Requires no UAC elevation; Windows shows its standard user confirmation prompt once.
#[cfg(windows)]
pub fn install_root_cert(der: &[u8]) -> Result<()> {
    use windows::Win32::Security::Cryptography::{
        CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE, CERT_STORE_ADD_REPLACE_EXISTING,
        CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_CURRENT_USER,
        CertAddEncodedCertificateToStore, CertCloseStore, CertOpenStore, PKCS_7_ASN_ENCODING,
        X509_ASN_ENCODING,
    };
    use windows::core::w;

    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            CERT_QUERY_ENCODING_TYPE(0),
            None,
            CERT_OPEN_STORE_FLAGS(CERT_SYSTEM_STORE_CURRENT_USER) | CERT_STORE_OPEN_EXISTING_FLAG,
            Some(w!("ROOT").as_ptr() as *const _),
        )
        .or_else(|_| {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                CERT_QUERY_ENCODING_TYPE(0),
                None,
                CERT_OPEN_STORE_FLAGS(CERT_SYSTEM_STORE_CURRENT_USER),
                Some(w!("ROOT").as_ptr() as *const _),
            )
        })
        .map_err(|e| {
            if is_low_integrity_process() {
                anyhow!(
                    "当前进程处于 Windows 低完整性沙箱模式（所在目录继承了 Low Mandatory Label），系统禁止直接写入受信任根证书库 (0x80070005)。请将 tapline.exe 复制到普通目录运行，或在「设置」中点击「管理员安装」/「打开证书文件」导入。"
                )
            } else {
                anyhow!("无法打开当前用户根证书库 CurrentUser\\ROOT: {e}")
            }
        })?;
        let res = CertAddEncodedCertificateToStore(
            Some(store),
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            der,
            CERT_STORE_ADD_REPLACE_EXISTING,
            None,
        );
        let _ = CertCloseStore(Some(store), 0);
        res.map_err(|e| anyhow!("证书安装已取消或失败: {e}"))?;
        Ok(())
    }
}

/// Launches Windows' native Certificate Viewer / Import Wizard for the `.cer` file.
#[cfg(windows)]
pub fn open_cert_file(cer_path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    if !cer_path.exists() {
        return Err(anyhow!("证书文件不存在: {}", cer_path.display()));
    }
    let wide: Vec<u16> = cer_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(anyhow!("无法打开证书文件向导 (code {})", res.0 as isize));
    }
    Ok(())
}

/// Requests standard Windows UAC elevation to run `certutil -addstore Root "<cer>"`,
/// installing the CA into `LocalMachine\ROOT`.
#[cfg(windows)]
pub fn install_root_cert_elevated(cer_path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    if !cer_path.exists() {
        return Err(anyhow!("证书文件不存在: {}", cer_path.display()));
    }
    let args = format!("-addstore Root \"{}\"", cer_path.display());
    let wide_args: Vec<u16> = std::ffi::OsStr::new(&args)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("certutil.exe"),
            PCWSTR(wide_args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(anyhow!(
            "管理员安装已取消或启动失败 (code {})",
            res.0 as isize
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn uninstall_root_cert(der: &[u8]) -> Result<bool> {
    use windows::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE,
        CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_CURRENT_USER,
        CertCloseStore, CertDeleteCertificateFromStore, CertEnumCertificatesInStore, CertOpenStore,
    };
    use windows::core::w;

    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            CERT_QUERY_ENCODING_TYPE(0),
            None,
            CERT_OPEN_STORE_FLAGS(CERT_SYSTEM_STORE_CURRENT_USER) | CERT_STORE_OPEN_EXISTING_FLAG,
            Some(w!("ROOT").as_ptr() as *const _),
        )
        .map_err(|e| {
            if is_low_integrity_process() {
                anyhow!(
                    "当前进程处于 Windows 低完整性模式，无法卸载根证书 (0x80070005)。请将 tapline.exe 复制到普通目录运行。"
                )
            } else {
                anyhow!("无法打开 CurrentUser\\ROOT 证书库: {e}")
            }
        })?;
        let mut prev: *const CERT_CONTEXT = std::ptr::null();
        let mut removed = false;
        loop {
            let next = CertEnumCertificatesInStore(store, Some(prev));
            if next.is_null() {
                break;
            }
            let encoded =
                std::slice::from_raw_parts((*next).pbCertEncoded, (*next).cbCertEncoded as usize);
            if encoded == der {
                let _ = CertDeleteCertificateFromStore(next);
                removed = true;
                break;
            }
            prev = next;
        }
        let _ = CertCloseStore(Some(store), 0);
        Ok(removed)
    }
}

#[cfg(not(windows))]
pub fn is_low_integrity_process() -> bool {
    false
}

#[cfg(not(windows))]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    Ok(plaintext.to_vec())
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    Ok(ciphertext.to_vec())
}

#[cfg(not(windows))]
pub fn is_root_cert_installed(_: &[u8]) -> Result<bool> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn install_root_cert(_: &[u8]) -> Result<()> {
    Err(anyhow!("Windows cert store unavailable on this OS"))
}

#[cfg(not(windows))]
pub fn open_cert_file(_: &Path) -> Result<()> {
    Err(anyhow!("Windows shell unavailable on this OS"))
}

#[cfg(not(windows))]
pub fn install_root_cert_elevated(_: &Path) -> Result<()> {
    Err(anyhow!("Windows UAC unavailable on this OS"))
}

#[cfg(not(windows))]
pub fn uninstall_root_cert(_: &[u8]) -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip() {
        let secret = b"tapline-private-key-material-test";
        let enc = dpapi_protect(secret).unwrap();
        assert_ne!(enc.as_slice(), secret);
        let dec = dpapi_unprotect(&enc).unwrap();
        assert_eq!(dec.as_slice(), secret);
    }

    #[test]
    fn readonly_root_store_check_succeeds() {
        // Non-existent dummy DER must cleanly return Ok(false) without AccessDenied.
        let found = is_root_cert_installed(b"tapline-nonexistent-cert-probe").unwrap();
        assert!(!found);
        // Just verify integrity query does not panic.
        let _ = is_low_integrity_process();
    }
}
