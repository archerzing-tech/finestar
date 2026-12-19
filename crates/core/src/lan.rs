use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

/// Result of checking whether the host firewall allows inbound LAN connections
/// to the gateway. FineStar never modifies firewall rules silently; the fix is
/// only applied after the user clicks the explicit fix action and confirms the
/// Windows elevation (UAC) prompt.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LanFirewall {
    /// Current network category for the LAN adapter: Public / Private / Domain.
    pub profile: Option<String>,
    /// Whether the firewall is enabled for that profile.
    pub firewall: bool,
    /// An enabled inbound block rule covers the current executable.
    pub blocked: bool,
    /// An enabled inbound allow rule covers the gateway TCP port.
    pub allowed: bool,
    /// Copyable PowerShell command to allow the gateway port (run as admin).
    pub command: Option<String>,
}

fn ps_single_quote(text: &str) -> String {
    text.replace('\'', "''")
}

fn admin_command(exe: &str, port: u16) -> String {
    let quoted = ps_single_quote(exe);
    format!(
        "Get-NetFirewallApplicationFilter -Program '{quoted}' | Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' }} | Remove-NetFirewallRule; New-NetFirewallRule -DisplayName 'FineStar Gateway (TCP {port})' -Direction Inbound -Program '{quoted}' -Protocol TCP -LocalPort {port} -Action Allow | Out-Null"
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
fn fix_script(exe: &str, port: u16, log_path: &str) -> String {
    let exe_q = ps_single_quote(exe);
    let log_q = ps_single_quote(log_path);
    let name = format!("FineStar Gateway (TCP {port})");
    format!(
        "$ErrorActionPreference = 'Stop'\r\n\
$log = '{log_q}'\r\n\
try {{\r\n\
  $exe = '{exe_q}'\r\n\
  Get-NetFirewallApplicationFilter -Program $exe -ErrorAction SilentlyContinue |\r\n\
    Get-NetFirewallRule -ErrorAction SilentlyContinue |\r\n\
    Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' }} |\r\n\
    Remove-NetFirewallRule -ErrorAction SilentlyContinue\r\n\
  Get-NetFirewallRule -DisplayName '{name}' -ErrorAction SilentlyContinue |\r\n\
    Remove-NetFirewallRule -ErrorAction SilentlyContinue\r\n\
  New-NetFirewallRule -DisplayName '{name}' -Direction Inbound -Program $exe -Protocol TCP -LocalPort {port} -Action Allow -Profile Any -ErrorAction Stop | Out-Null\r\n\
  Set-Content -Path $log -Value 'OK' -Encoding UTF8\r\n\
  exit 0\r\n\
}} catch {{\r\n\
  Set-Content -Path $log -Value ('ERR:' + $_.Exception.Message) -Encoding UTF8\r\n\
  exit 1\r\n\
}}\r\n"
    )
}

#[cfg(windows)]
const PROBE_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$exe = '__EXE__'
$port = __PORT__
$lanIp = '__IP__'
$profile = $null
$target = 'Public'
$mask = 4
if ($lanIp) {
  $addr = Get-NetIPAddress -AddressFamily IPv4 -IPAddress $lanIp | Select-Object -First 1
  if ($addr) {
    $cp = Get-NetConnectionProfile -InterfaceIndex $addr.InterfaceIndex | Select-Object -First 1
    if ($cp) {
      $profile = $cp.NetworkCategory.ToString()
      if ($profile -eq 'DomainAuthenticated') { $profile = 'Domain' }
    }
  }
}
if ($profile -eq 'Private') { $mask = 2; $target = 'Private' }
elseif ($profile -eq 'Domain') { $mask = 1; $target = 'Domain' }
$result = [ordered]@{ ok = $false; profile = $profile; firewall = $false; blocked = $false; allowed = $false }
$fw = New-Object -ComObject HNetCfg.FwPolicy2
$enabled = $false
try { $enabled = [bool]$fw.FirewallEnabled($mask) } catch { }
$result.firewall = $enabled
$blocked = $false
$allowed = $false
$exeLower = $exe.ToLower()
foreach ($r in $fw.Rules) {
  try {
    if ([int]$r.Direction -ne 1) { continue }
    if (-not $r.Enabled) { continue }
    $rp = [int]$r.Profiles
    if (($rp -band $mask) -eq 0 -and ($rp -band 0x7fffffff) -ne 0) { continue }
    $app = "$($r.ApplicationName)".ToLower()
    if ($app -ne '' -and $app -ne $exeLower) { continue }
    $action = [int]$r.Action
    if ($action -eq 0) {
      if ($app -eq $exeLower) { $blocked = $true }
    } elseif ($action -eq 1) {
      $proto = [int]$r.Protocol
      if ($proto -eq 6 -or $proto -eq 256) {
        $ports = "$($r.LocalPorts)"
        $portMatch = (($ports -split ',') -contains "$port") -or ($ports -eq '*')
        if ($app -eq $exeLower -and $ports -eq '') { $portMatch = $true }
        if ($portMatch) { $allowed = $true }
      }
    }
  } catch { }
}
$result.blocked = $blocked
$result.allowed = $allowed
$result.ok = $true
$result | ConvertTo-Json -Compress
"#;

/// Apply the LAN firewall fix with one click: launch the generated PowerShell
/// script elevated via Windows UAC (`Start-Process -Verb RunAs`). The user must
/// explicitly confirm the elevation prompt; if it is cancelled nothing changes.
pub async fn apply_lan_firewall_fix(exe: &Path, port: u16) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (exe, port);
        Err("一键修复仅支持 Windows 防火墙，请手动配置系统防火墙放行网关端口".into())
    }
    #[cfg(windows)]
    {
        let exe_text = exe.to_string_lossy().into_owned();
        let tag = format!("{}-{}", std::process::id(), rand::random::<u32>());
        let dir = std::env::temp_dir();
        let script_path = dir.join(format!("finestar-fw-fix-{tag}.ps1"));
        let log_path = dir.join(format!("finestar-fw-fix-{tag}.log"));
        let script = fix_script(&exe_text, port, &log_path.to_string_lossy());
        std::fs::write(&script_path, script.as_bytes())
            .map_err(|e| format!("无法写入防火墙修复脚本：{e}"))?;
        let script_q = ps_single_quote(&script_path.to_string_lossy());
        let launcher = format!(
            "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoLogo','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File', ('\"' + '{script_q}' + '\"')) -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode }} catch {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}"
        );
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &launcher,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        let result = tokio::time::timeout(std::time::Duration::from_secs(180), cmd.output()).await;
        let log_text = std::fs::read_to_string(&log_path).ok().map(|s| {
            s.trim_start_matches('\u{feff}').trim().to_string()
        });
        let _ = std::fs::remove_file(&script_path);
        let _ = std::fs::remove_file(&log_path);
        match result {
            Err(_) => Err("等待管理员授权超时，防火墙未修改".into()),
            Ok(Err(e)) => Err(format!("无法启动管理员 PowerShell：{e}")),
            Ok(Ok(out)) => {
                if out.status.success() {
                    return Ok(());
                }
                if let Some(rest) = log_text.as_deref().and_then(|s| s.strip_prefix("ERR:")) {
                    return Err(format!("修复失败：{rest}"));
                }
                let stderr = crate::process::decode_output(&out.stderr);
                let stdout = crate::process::decode_output(&out.stdout);
                let msg = if !stderr.trim().is_empty() {
                    stderr.trim().to_string()
                } else {
                    stdout.trim().to_string()
                };
                let lower = msg.to_ascii_lowercase();
                if lower.contains("canceled") || lower.contains("cancelled") || msg.contains("取消") {
                    return Err("已取消管理员授权，防火墙未修改".into());
                }
                Err(format!(
                    "修复失败：{}",
                    if msg.is_empty() {
                        "权限被拒绝或命令执行失败"
                    } else {
                        &msg
                    }
                ))
            }
        }
    }
}

/// Probe the Windows firewall for the current executable. Returns `None` on
/// other platforms or when the probe cannot run; failures are non-fatal.
pub async fn diagnose_lan_firewall(
    exe: Option<PathBuf>,
    port: u16,
    lan_ip: Option<Ipv4Addr>,
) -> Option<LanFirewall> {
    #[cfg(not(windows))]
    {
        let _ = (exe, port, lan_ip);
        None
    }
    #[cfg(windows)]
    {
        let exe = exe?;
        let exe_text = exe.to_string_lossy().into_owned();
        let script = PROBE_SCRIPT
            .replace("__EXE__", &exe_text.replace('\'', "''"))
            .replace("__PORT__", &port.to_string())
            .replace("__IP__", &lan_ip.map(|ip| ip.to_string()).unwrap_or_default());
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        let out = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output())
            .await
            .ok()?
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = crate::process::decode_output(&out.stdout);
        let line = text.lines().rev().find(|l| l.trim_start().starts_with('{'))?;
        let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
        if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
            return None;
        }
        Some(LanFirewall {
            profile: v
                .get("profile")
                .and_then(|x| x.as_str())
                .map(String::from),
            firewall: v.get("firewall").and_then(|x| x.as_bool()).unwrap_or(false),
            blocked: v.get("blocked").and_then(|x| x.as_bool()).unwrap_or(false),
            allowed: v.get("allowed").and_then(|x| x.as_bool()).unwrap_or(false),
            command: Some(admin_command(&exe_text, port)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_command_escapes_quotes() {
        let cmd = admin_command(r"C:\O'Brien\finestar.exe", 18400);
        assert!(cmd.contains(r"C:\O''Brien\finestar.exe"));
        assert!(cmd.contains("-LocalPort 18400"));
        assert!(cmd.contains("Remove-NetFirewallRule"));
    }

    #[test]
    fn fix_script_removes_blocks_and_allows_port() {
        let script = fix_script(r"C:\O'Brien\finestar.exe", 18400, r"C:\Temp\fix.log");
        assert!(script.contains(r"$exe = 'C:\O''Brien\finestar.exe'"));
        assert!(script.contains(r"$log = 'C:\Temp\fix.log'"));
        assert!(script.contains("Direction -eq 'Inbound'"));
        assert!(script.contains("Action -eq 'Block'"));
        assert!(script.contains("Remove-NetFirewallRule"));
        assert!(script.contains("New-NetFirewallRule"));
        assert!(script.contains("FineStar Gateway (TCP 18400)"));
        assert!(script.contains("-Protocol TCP -LocalPort 18400 -Action Allow -Profile Any"));
        assert!(script.contains("Set-Content -Path $log -Value 'OK'"));
    }
}
