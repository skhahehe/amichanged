//! System identity via libc::sysctlbyname. No subprocesses.

use crate::models::SystemInfo;
use std::ffi::CString;

fn raw(name: &str) -> Option<Vec<u8>> {
    let c = CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    // SAFETY: first call only asks for the size.
    let rc = unsafe { libc::sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) };
    if rc != 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: buf has `len` bytes; the kernel writes at most `len`.
    let rc = unsafe {
        libc::sysctlbyname(c.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(len);
    Some(buf)
}

pub fn string(name: &str) -> Option<String> {
    let b = raw(name)?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    let s = String::from_utf8_lossy(&b[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Integer sysctls are 4 or 8 bytes depending on the key.
pub fn int(name: &str) -> Option<i64> {
    let b = raw(name)?;
    match b.len() {
        4 => Some(i32::from_ne_bytes(b[..4].try_into().ok()?) as i64),
        8 => Some(i64::from_ne_bytes(b[..8].try_into().ok()?)),
        _ => None,
    }
}

pub fn read() -> SystemInfo {
    let translated = int("sysctl.proc_translated") == Some(1);
    // hw.optional.arm64 exists (=1) on Apple silicon even when we run under Rosetta.
    let arch = if int("hw.optional.arm64") == Some(1) { "arm64" } else { "x86_64" };
    SystemInfo {
        hw_model: string("hw.model"),
        cpu_brand: string("machdep.cpu.brand_string"),
        mem_bytes: int("hw.memsize").map(|v| v as u64),
        os_version: string("kern.osproductversion"),
        os_build: string("kern.osversion"),
        arch: Some(arch.to_string()),
        translated,
        board_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_identity_from_this_mac() {
        if crate::no_real_hardware() {
            return eprintln!("skipped: CI runners are VMs without Mac hardware");
        }
        let s = read();
        let hw = s.hw_model.expect("hw.model");
        assert!(hw.starts_with("Mac"), "{hw}");
        assert!(s.mem_bytes.unwrap() >= 4 << 30);
        assert!(s.os_version.unwrap().contains('.'));
        assert!(s.cpu_brand.is_some());
    }

    #[test]
    fn missing_key_is_none() {
        assert_eq!(string("no.such.key"), None);
        assert_eq!(int("no.such.key"), None);
    }
}
