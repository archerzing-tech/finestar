//! Native folder and file pickers used by the desktop UI.

use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Open the OS folder chooser. Returns `Ok(None)` when the user cancels.
pub async fn pick_folder(initial: Option<&str>, title: &str) -> Result<Option<String>, String> {
    let initial = initial.map(str::trim).filter(|s| !s.is_empty());
    let title = title.trim();
    let title = if title.is_empty() { "选择模型存储目录" } else { title };
    let ps_title = title.replace('\'', "''");
    let mut cmd;
    if cfg!(target_os = "windows") {
        cmd = Command::new("powershell");
        let script = format!(
            r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
Add-Type -AssemblyName System.Windows.Forms;
$d = New-Object System.Windows.Forms.FolderBrowserDialog;
$d.Description = '{ps_title}';
$d.ShowNewFolderButton = $true;
if ($env:FINESTAR_PICK_INITIAL) {{ $d.SelectedPath = $env:FINESTAR_PICK_INITIAL }}
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.SelectedPath) }}
"#
        );
        cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", &script]);
        if let Some(dir) = initial {
            cmd.env("FINESTAR_PICK_INITIAL", dir);
        }
    } else if cfg!(target_os = "macos") {
        cmd = Command::new("osascript");
        let escaped = title.replace('\\', "\\\\").replace('"', "\\\"");
        let script = if let Some(dir) = initial {
            format!("POSIX path of (choose folder with prompt \"{escaped}\" default location POSIX file \"{}\")", dir.replace('"', "\\\""))
        } else {
            format!("POSIX path of (choose folder with prompt \"{escaped}\")")
        };
        cmd.args(["-e", &script]);
    } else {
        cmd = Command::new("zenity");
        cmd.args(["--file-selection", "--directory", &format!("--title={title}")]);
        if let Some(dir) = initial {
            cmd.arg(format!("--filename={dir}/"));
        }
    }
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    crate::process::tokio_no_window(&mut cmd);
    let out = match tokio::time::timeout(Duration::from_secs(300), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("无法打开目录选择器：{e}")),
        Err(_) => return Err("目录选择器超时".into()),
    };
    if !out.status.success() {
        let err = crate::process::decode_output(&out.stderr).trim().to_string();
        // osascript returns a non-zero code when the user cancels.
        if cfg!(target_os = "macos") && err.contains("-128") {
            return Ok(None);
        }
        return Err(if err.is_empty() { "目录选择器不可用".into() } else { err });
    }
    let path = crate::process::decode_output(&out.stdout).trim().to_string();
    if path.is_empty() {
        Ok(None)
    } else {
        Ok(Some(path))
    }
}

/// Open the OS file chooser for a Tailscale installer. Returns `Ok(None)` when the user cancels.
pub async fn pick_file(initial: Option<&str>) -> Result<Option<String>, String> {
    let initial = initial.map(str::trim).filter(|s| !s.is_empty());
    let mut cmd;
    if cfg!(target_os = "windows") {
        cmd = Command::new("powershell");
        let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
Add-Type -AssemblyName System.Windows.Forms;
$d = New-Object System.Windows.Forms.OpenFileDialog;
$d.Title = '选择 Tailscale 安装包';
$d.Filter = 'Tailscale 安装包 (*.msi;*.exe)|*.msi;*.exe|所有文件 (*.*)|*.*';
$d.CheckFileExists = $true;
if ($env:FINESTAR_PICK_INITIAL) { $d.InitialDirectory = $env:FINESTAR_PICK_INITIAL }
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($d.FileName) }
"#;
        cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", script]);
        if let Some(dir) = initial {
            cmd.env("FINESTAR_PICK_INITIAL", dir);
        }
    } else if cfg!(target_os = "macos") {
        cmd = Command::new("osascript");
        let script = if let Some(dir) = initial {
            format!("POSIX path of (choose file with prompt \"选择 Tailscale 安装包\" default location POSIX file \"{}\")", dir.replace('"', "\\\""))
        } else {
            "POSIX path of (choose file with prompt \"选择 Tailscale 安装包\")".to_string()
        };
        cmd.args(["-e", &script]);
    } else {
        cmd = Command::new("zenity");
        cmd.args(["--file-selection", "--title=选择 Tailscale 安装包"]);
        if let Some(dir) = initial {
            cmd.arg(format!("--filename={dir}"));
        }
    }
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    crate::process::tokio_no_window(&mut cmd);
    let out = match tokio::time::timeout(Duration::from_secs(300), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("无法打开文件选择器：{e}")),
        Err(_) => return Err("文件选择器超时".into()),
    };
    if !out.status.success() {
        let err = crate::process::decode_output(&out.stderr).trim().to_string();
        if (cfg!(target_os = "macos") || cfg!(target_os = "linux")) && (err.contains("-128") || out.status.code() == Some(1)) {
            return Ok(None);
        }
        return Err(if err.is_empty() { "文件选择器不可用".into() } else { err });
    }
    let path = crate::process::decode_output(&out.stdout).trim().to_string();
    if path.is_empty() { Ok(None) } else { Ok(Some(path)) }
}
