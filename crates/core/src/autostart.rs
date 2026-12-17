use std::path::{Path, PathBuf};

const MAC_LABEL: &str = "com.finestar.app";
const LINUX_FILE: &str = "finestar.desktop";
#[cfg(windows)]
const WIN_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const WIN_VALUE: &str = "FineStar";

pub fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

fn mac_plist_path(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{MAC_LABEL}.plist"))
}

fn linux_desktop_path(home: &Path) -> PathBuf {
    home.join(".config/autostart").join(LINUX_FILE)
}

fn mac_plist(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MAC_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
</dict>
</plist>
"#,
        exe.display()
    )
}

fn linux_desktop(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=FineStar\nComment=FineStar local LLM service\nExec={}\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    )
}

fn target_path(home: &Path) -> Option<PathBuf> {
    match std::env::consts::OS {
        "macos" => Some(mac_plist_path(home)),
        "linux" => Some(linux_desktop_path(home)),
        _ => None,
    }
}

#[cfg(windows)]
fn win_run_command(args: &[&str]) -> Option<std::process::Output> {
    let mut cmd = std::process::Command::new("reg");
    cmd.args(args);
    crate::process::std_no_window(&mut cmd);
    cmd.output().ok()
}

#[cfg(windows)]
fn win_query_enabled() -> bool {
    win_run_command(&["query", WIN_RUN_KEY, "/v", WIN_VALUE])
        .map(|out| out.status.success() && crate::process::decode_output(&out.stdout).contains(WIN_VALUE))
        .unwrap_or(false)
}

#[cfg(windows)]
fn win_set_enabled(enabled: bool, exe: &Path) -> Result<(), String> {
    if enabled {
        let quoted = format!("\"{}\"", exe.display());
        let Some(out) = win_run_command(&["add", WIN_RUN_KEY, "/v", WIN_VALUE, "/t", "REG_SZ", "/d", &quoted, "/f"]) else {
            return Err("无法执行 reg.exe".into());
        };
        if out.status.success() {
            Ok(())
        } else {
            Err(crate::process::decode_output(&out.stderr).trim().to_string())
        }
    } else {
        let Some(out) = win_run_command(&["delete", WIN_RUN_KEY, "/v", WIN_VALUE, "/f"]) else {
            return Err("无法执行 reg.exe".into());
        };
        if out.status.success() || !win_query_enabled() {
            Ok(())
        } else {
            Err(crate::process::decode_output(&out.stderr).trim().to_string())
        }
    }
}

pub fn is_enabled_at(home: &Path) -> bool {
    #[cfg(windows)]
    {
        let _ = home;
        win_query_enabled()
    }
    #[cfg(not(windows))]
    {
        target_path(home).map(|p| p.is_file()).unwrap_or(false)
    }
}

pub fn set_enabled_at(home: &Path, enabled: bool, exe: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = home;
        win_set_enabled(enabled, exe)
    }
    #[cfg(not(windows))]
    {
        let Some(path) = target_path(home) else {
            return Err("当前平台不支持自启动".into());
        };
        if enabled {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("无法创建自启动目录：{e}"))?;
            }
            let content = if std::env::consts::OS == "macos" {
                mac_plist(exe)
            } else {
                linux_desktop(exe)
            };
            std::fs::write(&path, content).map_err(|e| format!("无法写入自启动文件：{e}"))?;
        } else if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("无法删除自启动文件：{e}"))?;
        }
        Ok(())
    }
}

pub fn is_enabled() -> bool {
    is_enabled_at(&home_dir())
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前可执行文件：{e}"))?;
    set_enabled_at(&home_dir(), enabled, &exe)
}

pub fn path_for(home: &Path) -> Option<PathBuf> {
    target_path(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enables_and_disables_at_temp_home() {
        let home = std::env::temp_dir().join(format!("finestar-autostart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        assert!(!is_enabled_at(&home));
        set_enabled_at(&home, true, Path::new("/Applications/FineStar.app/Contents/MacOS/finestar-desktop")).unwrap();
        assert!(is_enabled_at(&home));
        if let Some(path) = path_for(&home) {
            let content = std::fs::read_to_string(&path).unwrap();
            assert!(content.contains("/Applications/FineStar.app/Contents/MacOS/finestar-desktop"));
        }
        set_enabled_at(&home, false, Path::new("/x")).unwrap();
        assert!(!is_enabled_at(&home));
        let _ = std::fs::remove_dir_all(&home);
    }
}
