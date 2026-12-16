use finestar_core::config::AppConfig;
use finestar_core::http;
use finestar_core::runtime::{AppPaths, AppRuntime, Snapshot};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::Command;

fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FINESTAR_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let os = std::env::consts::OS;
    if os == "macos" {
        Path::new(&home).join("Library/Application Support/FineStar")
    } else if os == "windows" {
        std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| Path::new(&home).join("FineStar"))
    } else {
        std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(&home).join(".local/share"))
            .join("finestar")
    }
}

fn socket_path() -> PathBuf {
    data_dir().join("control.sock")
}

async fn client_request(cmd: Value) -> Result<Value, String> {
    let stream = UnixStream::connect(socket_path())
        .await
        .map_err(|_| "服务控制进程未运行，请先执行 finestar up".to_string())?;
    let (read_half, mut write_half) = stream.into_split();
    let mut line = cmd.to_string();
    line.push('\n');
    write_half
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("发送命令失败：{e}"))?;
    let mut reader = BufReader::new(read_half);
    let mut response = String::new();
    reader
        .read_line(&mut response)
        .await
        .map_err(|e| format!("读取响应失败：{e}"))?;
    serde_json::from_str(response.trim()).map_err(|e| format!("无法解析响应：{e}"))
}

async fn ensure_daemon() -> Result<(), String> {
    if UnixStream::connect(socket_path()).await.is_ok() {
        return Ok(());
    }
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建数据目录：{e}"))?;
    let log_path = dir.join("logs").join("daemon.log");
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| format!("无法打开守护日志：{e}"))?;
    let log_err = log.try_clone().map_err(|e| format!("无法打开守护日志：{e}"))?;
    let exe = std::env::current_exe().map_err(|e| format!("无法定位可执行文件：{e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("__daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    cmd.spawn().map_err(|e| format!("无法启动服务控制进程：{e}"))?;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if UnixStream::connect(socket_path()).await.is_ok() {
            return Ok(());
        }
    }
    Err("服务控制进程启动超时".into())
}

fn print_json(data: &Value) {
    println!("{}", serde_json::to_string_pretty(data).unwrap_or_else(|_| "{}".into()));
}

fn connect_info(snap: &Snapshot, raw_key: Option<String>) -> Value {
    let root = snap.local_base_url.trim_end_matches("/v1").to_string();
    let key_display = if snap.api_key_required {
        raw_key.unwrap_or_else(|| "<你的 API Key>".into())
    } else {
        "not-needed".into()
    };
    let remote_root = snap
        .remote_base_url
        .as_ref()
        .map(|u| u.trim_end_matches("/v1").to_string());
    json!({
        "base_url": snap.local_base_url,
        "root_url": root,
        "remote_base_url": snap.remote_base_url,
        "remote_root_url": remote_root,
        "api_key_required": snap.api_key_required,
        "model": snap.model_name,
        "env": format!(
            "export OPENAI_BASE_URL={} OPENAI_API_KEY={}\nexport ANTHROPIC_BASE_URL={} ANTHROPIC_AUTH_TOKEN={}",
            snap.local_base_url,
            key_display,
            root,
            if snap.api_key_required { key_display.clone() } else { "not-needed".into() }
        ),
        "curl": format!(
            "curl {}/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer {}' \\\n  -d '{{\"model\":\"{}\",\"stream\":true,\"messages\":[{{\"role\":\"user\",\"content\":\"你好\"}}]}}'",
            snap.local_base_url,
            if snap.api_key_required { key_display.clone() } else { "not-needed".into() },
            snap.model_name
        )
    })
}

async fn handle_cmd(rt: &AppRuntime, req: &Value) -> Value {
    let cmd = req["cmd"].as_str().unwrap_or("");
    match cmd {
        "status" => json!({ "ok": true, "data": rt.snapshot() }),
        "up" => match rt.start_service().await {
            Ok(s) => json!({ "ok": true, "data": s }),
            Err(e) => json!({ "ok": false, "error": e, "data": rt.snapshot() }),
        },
        "down" => match rt.stop_service().await {
            Ok(s) => json!({ "ok": true, "data": s }),
            Err(e) => json!({ "ok": false, "error": e, "data": rt.snapshot() }),
        },
        "stats" => {
            let range = req["range"].as_str().unwrap_or("today");
            match rt.stats(range) {
                Ok(s) => json!({ "ok": true, "data": s }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "logs" => {
            let limit = req["limit"].as_u64().unwrap_or(50) as usize;
            json!({ "ok": true, "data": rt.recent_logs(limit) })
        }
        "share" => {
            if let Some(enabled) = req["enabled"].as_bool() {
                match rt.set_remote_enabled(enabled).await {
                    Ok(s) => json!({ "ok": true, "data": s }),
                    Err(e) => json!({ "ok": false, "error": e, "data": rt.snapshot() }),
                }
            } else {
                json!({ "ok": true, "data": rt.snapshot() })
            }
        }
        "apikey" => match req["action"].as_str().unwrap_or("status") {
            "status" => json!({
                "ok": true,
                "data": {
                    "required": rt.config().api_key_required,
                    "preview": rt.snapshot().api_key_preview,
                }
            }),
            "enable" => match rt.set_api_key(true) {
                Ok(s) => json!({ "ok": true, "data": { "required": s.api_key_required, "preview": s.api_key_preview } }),
                Err(e) => json!({ "ok": false, "error": e }),
            },
            "disable" => match rt.set_api_key(false) {
                Ok(s) => json!({ "ok": true, "data": { "required": s.api_key_required, "preview": s.api_key_preview } }),
                Err(e) => json!({ "ok": false, "error": e }),
            },
            "rotate" => match rt.rotate_api_key() {
                Ok(key) => json!({ "ok": true, "data": { "key": key } }),
                Err(e) => json!({ "ok": false, "error": e }),
            },
            "show" => json!({ "ok": true, "data": { "key": rt.raw_api_key() } }),
            other => json!({ "ok": false, "error": format!("未知操作：{other}") }),
        },
        "connect" => json!({ "ok": true, "data": connect_info(&rt.snapshot(), rt.raw_api_key()) }),
        "tailscale" => json!({ "ok": true, "data": rt.tailscale_status().await }),
        "strata_probe" => json!({ "ok": true, "data": rt.strata_probe().await }),
        "config_get" => json!({ "ok": true, "data": rt.config() }),
        "config_set" => match serde_json::from_value::<AppConfig>(req["config"].clone()) {
            Ok(cfg) => match rt.update_config(cfg) {
                Ok(s) => json!({ "ok": true, "data": s }),
                Err(e) => json!({ "ok": false, "error": e }),
            },
            Err(e) => json!({ "ok": false, "error": format!("配置格式错误：{e}") }),
        },
        other => json!({ "ok": false, "error": format!("未知命令：{other}") }),
    }
}

async fn daemon_main() {
    let paths = AppPaths::under(data_dir());
    let _ = std::fs::create_dir_all(&paths.data_dir);
    if UnixStream::connect(socket_path()).await.is_ok() {
        return;
    }
    let _ = std::fs::remove_file(socket_path());
    let rt = match AppRuntime::bootstrap(paths) {
        Ok(rt) => std::sync::Arc::new(rt),
        Err(e) => {
            eprintln!("bootstrap failed: {e}");
            return;
        }
    };
    let listener = match UnixListener::bind(socket_path()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind failed: {e}");
            return;
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(socket_path(), std::fs::Permissions::from_mode(0o600));
    }
    rt.log("INFO", "app", "DAEMON_START", format!("pid={}", std::process::id()));
    let ui_dir = http::resolve_ui_dir();
    http::spawn(rt.clone(), http::default_http_port(), ui_dir);
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => break,
            accepted = listener.accept() => {
                let (stream, _) = match accepted {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let rt = rt.clone();
                let shutdown_tx = shutdown_tx.clone();
                tokio::spawn(async move {
                    let (read_half, mut write_half) = stream.into_split();
                    let mut reader = BufReader::new(read_half);
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.is_err() {
                        return;
                    }
                    let req: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
                    if req["cmd"] == "shutdown" {
                        let _ = write_half.write_all(b"{\"ok\":true}\n").await;
                        let _ = shutdown_tx.send(());
                        return;
                    }
                    let resp = handle_cmd(&rt, &req).await;
                    let mut out = resp.to_string();
                    out.push('\n');
                    let _ = write_half.write_all(out.as_bytes()).await;
                });
            }
        }
    }
    let _ = rt.stop_service().await;
    let _ = std::fs::remove_file(socket_path());
    rt.log("INFO", "app", "DAEMON_STOP", "bye");
}

fn human_snapshot(snap: &Snapshot) {
    println!("状态：{}", snap.state);
    if !snap.model_name.is_empty() {
        println!("模型：{}", snap.model_name);
    }
    println!("本机入口：{}", snap.local_base_url);
    match (&snap.remote_base_url, &snap.remote.detail) {
        (Some(url), _) => println!("远程入口：{}", url),
        (None, Some(detail)) if snap.remote.enabled => println!("远程入口：{}（{}）", snap.remote.state, detail),
        (None, _) => println!("远程入口：{}", snap.remote.state),
    }
    println!("API Key：{}", if snap.api_key_required { "已开启" } else { "关闭" });
    if let Some(err) = &snap.error {
        println!("错误：{}", err);
    }
}

fn usage() {
    eprintln!(
        "finestar {} — 本机 LLM 推理服务\n\n用法：\n  finestar up               启动服务（自动拉起后台控制进程）\n  finestar down             停止服务\n  finestar status [--json]  查看服务状态\n  finestar stats [--range today|24h|7d|30d] [--json]\n  finestar logs [--limit N] [--json]\n  finestar connect [--json] 查看接入地址与代码片段\n  finestar share <on|off|status>  远程访问（Tailscale Serve）\n  finestar apikey <status|show|enable|disable|rotate>\n  finestar daemon <start|stop|status>\n  finestar --version",
        finestar_core::APP_VERSION
    );
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("__daemon") {
        daemon_main().await;
        return;
    }
    let json_mode = has_flag(&args, "--json");
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "--version" | "-V" | "version" => {
            println!("finestar {}", finestar_core::APP_VERSION);
            return;
        }
        "daemon" => {
            let action = args.get(1).map(String::as_str).unwrap_or("status");
            match action {
                "start" => match ensure_daemon().await {
                    Ok(()) => println!("控制进程已就绪"),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                },
                "stop" => match client_request(json!({"cmd":"shutdown"})).await {
                    Ok(_) => {
                        for _ in 0..20 {
                            if UnixStream::connect(socket_path()).await.is_err() {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                        println!("控制进程已停止");
                    }
                    Err(e) => eprintln!("{e}"),
                },
                "status" => {
                    let alive = UnixStream::connect(socket_path()).await.is_ok();
                    println!("控制进程：{}", if alive { "运行中" } else { "未运行" });
                    if !alive {
                        std::process::exit(1);
                    }
                }
                _ => usage(),
            }
            return;
        }
        "" | "help" | "-h" | "--help" => {
            usage();
            return;
        }
        _ => {}
    }

    if let Err(e) = ensure_daemon().await {
        eprintln!("{e}");
        std::process::exit(1);
    }

    let result = match cmd {
        "status" => match client_request(json!({"cmd":"status"})).await {
            Ok(resp) => {
                if json_mode {
                    print_json(&resp["data"]);
                } else if let Ok(snap) = serde_json::from_value::<Snapshot>(resp["data"].clone()) {
                    human_snapshot(&snap);
                } else {
                    print_json(&resp["data"]);
                }
                Ok(())
            }
            Err(e) => Err(e),
        },
        "up" => match client_request(json!({"cmd":"up"})).await {
            Ok(resp) => {
                if json_mode {
                    print_json(&resp);
                } else if resp["ok"].as_bool() == Some(true) {
                    if let Ok(snap) = serde_json::from_value::<Snapshot>(resp["data"].clone()) {
                        human_snapshot(&snap);
                    }
                } else {
                    eprintln!("启动失败：{}", resp["error"].as_str().unwrap_or("未知错误"));
                }
                if resp["ok"].as_bool() == Some(true) { Ok(()) } else { std::process::exit(1); }
            }
            Err(e) => Err(e),
        },
        "down" => match client_request(json!({"cmd":"down"})).await {
            Ok(resp) => {
                if json_mode {
                    print_json(&resp["data"]);
                } else if resp["ok"].as_bool() == Some(true) {
                    println!("服务已停止");
                } else {
                    eprintln!("停止失败：{}", resp["error"].as_str().unwrap_or("未知错误"));
                }
                Ok(())
            }
            Err(e) => Err(e),
        },
        "stats" => {
            let range = arg_value(&args, "--range").unwrap_or_else(|| "today".into());
            match client_request(json!({"cmd":"stats","range":range})).await {
                Ok(resp) => {
                    if json_mode {
                        print_json(&resp["data"]);
                    } else if resp["ok"].as_bool() == Some(true) {
                        let d = &resp["data"];
                        println!("区间：{}", d["range"].as_str().unwrap_or(&range));
                        println!(
                            "请求：{}（成功 {} / 错误 {}）",
                            d["requests"], d["success"], d["errors"]
                        );
                        println!(
                            "Token：输入 {} / 输出 {}（估算占比：{}）",
                            d["prompt_tokens"],
                            d["completion_tokens"],
                            d["estimated_ratio"].as_f64().map(|r| format!("{:.1}%", r * 100.0)).unwrap_or_else(|| "—".into())
                        );
                        println!(
                            "性能：decode {} tok/s · TTFT P50 {} ms / P95 {} ms",
                            d["decode_tps"].as_f64().map(|v| format!("{:.1}", v)).unwrap_or_else(|| "—".into()),
                            d["ttft_p50_ms"].as_f64().map(|v| format!("{:.0}", v)).unwrap_or_else(|| "—".into()),
                            d["ttft_p95_ms"].as_f64().map(|v| format!("{:.0}", v)).unwrap_or_else(|| "—".into())
                        );
                        println!(
                            "会话：{} · 可用率：{} · 来源：本机 {} / 组网 {} / 公网 {}",
                            d["sessions"],
                            d["availability"].as_f64().map(|v| format!("{:.1}%", v * 100.0)).unwrap_or_else(|| "—".into()),
                            d["local_requests"], d["tailnet_requests"], d["public_requests"]
                        );
                    } else {
                        eprintln!("{}", resp["error"].as_str().unwrap_or("读取统计失败"));
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        "logs" => {
            let limit = arg_value(&args, "--limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50);
            match client_request(json!({"cmd":"logs","limit":limit})).await {
                Ok(resp) => {
                    if json_mode {
                        print_json(&resp["data"]);
                    } else if let Some(rows) = resp["data"].as_array() {
                        for row in rows {
                            println!(
                                "{} {:<5} {:<10} {:<20} {}",
                                row["ts"].as_str().unwrap_or(""),
                                row["level"].as_str().unwrap_or(""),
                                row["component"].as_str().unwrap_or(""),
                                row["event"].as_str().unwrap_or(""),
                                row["message"].as_str().unwrap_or("")
                            );
                        }
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        "connect" => match client_request(json!({"cmd":"connect"})).await {
            Ok(resp) => {
                if json_mode {
                    print_json(&resp["data"]);
                } else {
                    let d = &resp["data"];
                    println!("OpenAI Base URL：{}", d["base_url"].as_str().unwrap_or(""));
                    println!("Anthropic Base URL：{}", d["root_url"].as_str().unwrap_or(""));
                    if let Some(url) = d["remote_base_url"].as_str() {
                        println!("远程 Base URL：{}", url);
                    }
                    println!("\n环境变量：\n{}", d["env"].as_str().unwrap_or(""));
                    println!("\ncurl：\n{}", d["curl"].as_str().unwrap_or(""));
                }
                Ok(())
            }
            Err(e) => Err(e),
        },
        "share" => {
            let action = args.get(1).map(String::as_str).unwrap_or("status");
            let req = match action {
                "on" => json!({"cmd":"share","enabled":true}),
                "off" => json!({"cmd":"share","enabled":false}),
                _ => json!({"cmd":"share"}),
            };
            match client_request(req).await {
                Ok(resp) => {
                    if json_mode {
                        print_json(&resp);
                    } else if resp["ok"].as_bool() == Some(true) {
                        if let Ok(snap) = serde_json::from_value::<Snapshot>(resp["data"].clone()) {
                            match &snap.remote_base_url {
                                Some(url) => println!("远程访问：已开启 · {}", url),
                                None => println!(
                                    "远程访问：{}{}",
                                    snap.remote.state,
                                    snap.remote.detail.as_ref().map(|d| format!("（{}）", d)).unwrap_or_default()
                                ),
                            }
                        }
                    } else {
                        eprintln!("操作失败：{}", resp["error"].as_str().unwrap_or("未知错误"));
                        std::process::exit(1);
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        "apikey" => {
            let action = args.get(1).map(String::as_str).unwrap_or("status");
            match client_request(json!({"cmd":"apikey","action":action})).await {
                Ok(resp) => {
                    if json_mode {
                        print_json(&resp);
                    } else if resp["ok"].as_bool() == Some(true) {
                        match action {
                            "show" => match resp["data"]["key"].as_str() {
                                Some(k) => println!("{}", k),
                                None => println!("未生成 API Key"),
                            },
                            "rotate" => println!("新 API Key：{}", resp["data"]["key"].as_str().unwrap_or("")),
                            "enable" | "disable" | "status" => {
                                println!(
                                    "API Key：{}（{}）",
                                    if resp["data"]["required"].as_bool() == Some(true) { "已开启" } else { "关闭" },
                                    resp["data"]["preview"].as_str().unwrap_or("未生成")
                                );
                            }
                            other => {
                                eprintln!("未知操作：{other}");
                                std::process::exit(2);
                            }
                        }
                    } else {
                        eprintln!("操作失败：{}", resp["error"].as_str().unwrap_or("未知错误"));
                        std::process::exit(1);
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        other => {
            eprintln!("未知命令：{other}");
            usage();
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
