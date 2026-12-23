// Always use the Windows GUI subsystem so launching the desktop app never
// opens a lingering console window (debug builds included).
#![windows_subsystem = "windows"]

use finestar_core::runtime::{AppPaths, AppRuntime};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

static EXITING: AtomicBool = AtomicBool::new(false);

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

/// Stop the local service (and its model process, freeing VRAM), then exit the app.
fn quit_with_service<R: tauri::Runtime>(app: tauri::AppHandle<R>, rt: Arc<AppRuntime>) {
    if EXITING.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let _ = rt.stop_service().await;
        rt.shutdown_media().await;
        app.exit(0);
    });
}

fn show_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray<R: tauri::Runtime>(app: &tauri::App<R>, rt: Arc<AppRuntime>) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let start_item = MenuItem::with_id(app, "start", "启动服务", true, None::<&str>)?;
    let stop_item = MenuItem::with_id(app, "stop", "停止服务", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 FineStar", true, None::<&str>)?;
    let sep_a = PredefinedMenuItem::separator(app)?;
    let sep_b = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&show_item, &sep_a, &start_item, &stop_item, &sep_b, &quit_item],
    )?;
    let rt_start = rt.clone();
    let rt_stop = rt.clone();
    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("FineStar")
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "start" => {
                let rt = rt_start.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = rt.start_service().await;
                });
            }
            "stop" => {
                let rt = rt_stop.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = rt.stop_service().await;
                });
            }
            "quit" => {
                quit_with_service(app.clone(), rt.clone());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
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
    let rt_media = rt.clone();
    tauri::async_runtime::spawn(async move {
        rt_media.attach_media();
    });
    let port = finestar_core::http::default_http_port();
    let ui_dir = finestar_core::http::resolve_ui_dir();
    let rt_http = rt.clone();
    tauri::async_runtime::spawn(async move {
        finestar_core::http::serve(rt_http, port, ui_dir).await;
    });
    let rt_boot = rt.clone();
    tauri::async_runtime::spawn(async move {
        rt_boot.maybe_autostart_service().await;
    });

    let url: tauri::Url = format!("http://127.0.0.1:{port}/").parse().expect("local control url");
    let rt_setup = rt.clone();
    let rt_window = rt.clone();
    let rt_run = rt.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .setup(move |app| {
            let _ = build_tray(app, rt_setup);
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
                    #[allow(unused_mut)]
                    let mut builder = WebviewWindowBuilder::new(&h2, "main", WebviewUrl::External(url))
                        .title("FineStar")
                        .inner_size(1360.0, 840.0)
                        .min_inner_size(1100.0, 840.0)
                        .center()
                        .background_color(tauri::window::Color(14, 15, 16, 255));
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    {
                        builder = builder.decorations(false);
                    }
                    let _ = builder.build();
                });
            });
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if rt_window.config().close_behavior == "tray" {
                    let _ = window.hide();
                } else {
                    quit_with_service(window.app_handle().clone(), rt_window.clone());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building FineStar")
        .run(move |app_handle, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => {
                show_main(app_handle);
            }
            tauri::RunEvent::ExitRequested { api, .. } => {
                if !EXITING.swap(true, Ordering::SeqCst) {
                    api.prevent_exit();
                    let app = app_handle.clone();
                    let rt = rt_run.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = rt.stop_service().await;
                        rt.shutdown_media().await;
                        app.exit(0);
                    });
                }
            }
            _ => {}
        });
}
