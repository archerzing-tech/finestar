#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn tokio_no_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Kill a child process and its descendants. On Windows the engine is started
/// through a `.cmd` wrapper, so killing only the direct child would leave the
/// model process (and its VRAM) running.
pub async fn kill_process_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        std_no_window(&mut cmd);
        let _ = cmd.status();
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

pub fn std_no_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Decode stdout/stderr captured from an external command.
///
/// Windows console tools (PowerShell, cmd, reg.exe, Python without UTF-8 mode …)
/// emit text in the system ANSI/OEM code page (CP936/GBK on Simplified Chinese
/// Windows) instead of UTF-8. Decoding those bytes as UTF-8 turns Chinese error
/// messages into mojibake, which then surfaced in the app's toast bubbles. Use
/// the native code page conversion on Windows whenever the bytes are not valid
/// UTF-8.
pub fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    #[cfg(windows)]
    {
        if let Some(text) = decode_windows_code_page(bytes) {
            return text;
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(windows)]
fn decode_windows_code_page(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{GetACP, GetOEMCP, MultiByteToWideChar};
    if bytes.is_empty() {
        return Some(String::new());
    }
    // Console output is normally OEM; some tools use the ANSI code page.
    // On most locales they are identical, and trying both keeps this robust.
    for code_page in [unsafe { GetOEMCP() }, unsafe { GetACP() }, 65001] {
        let len = bytes.len().min(i32::MAX as usize) as i32;
        let needed = unsafe {
            MultiByteToWideChar(
                code_page,
                0,
                bytes.as_ptr(),
                len,
                std::ptr::null_mut(),
                0,
            )
        };
        if needed <= 0 {
            continue;
        }
        let mut wide = vec![0u16; needed as usize];
        let written = unsafe {
            MultiByteToWideChar(
                code_page,
                0,
                bytes.as_ptr(),
                len,
                wide.as_mut_ptr(),
                needed,
            )
        };
        if written > 0 {
            wide.truncate(written as usize);
            let text = String::from_utf16_lossy(&wide);
            if !text.contains('\u{FFFD}') {
                return Some(text);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_utf8_output() {
        assert_eq!(decode_output("安装失败：hello".as_bytes()), "安装失败：hello");
    }

    #[test]
    fn lossy_fallback_never_panics() {
        let _ = decode_output(&[0xFF, 0xFE, 0x00, 0x41]);
    }
}
