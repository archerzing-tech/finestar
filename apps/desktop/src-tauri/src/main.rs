#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use finestar_core::runtime::{AppPaths, AppRuntime};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::{WebviewUrl, WebviewWindowBuilder};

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
        std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(&home).join("FineStar"))
    } else {
        std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(&home).join(".local/share"))
            .join("finestar")
    }
}

fn main() {
    let paths = AppPaths::under(data_dir());
    let rt = match AppRuntime::bootstrap(paths) {
        Ok(rt) => Arc::new(rt),
        Err(e) => {
            eprintln!("FineStar bootstrap failed: {e}");
            std::process::exit(1);
        }
    };
    let port = finestar_core::http::default_http_port();
    let ui_dir = finestar_core::http::resolve_ui_dir();
    tauri::async_runtime::spawn(async move {
        finestar_core::http::serve(rt, port, ui_dir).await;
    });

    let url: tauri::Url = format!("http://127.0.0.1:{port}/").parse().expect("local control url");
    tauri::Builder::default()
        .setup(move |app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for _ in 0..80 {
                    if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let h2 = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    let _ = WebviewWindowBuilder::new(&h2, "main", WebviewUrl::External(url))
                        .title("FineStar")
                        .inner_size(1440.0, 900.0)
                        .min_inner_size(1100.0, 720.0)
                        .build();
                });
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running FineStar");
}
