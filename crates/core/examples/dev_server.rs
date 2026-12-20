use finestar_core::http;
use finestar_core::runtime::{AppPaths, AppRuntime};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let data_dir = std::env::var("FINESTAR_DATA_DIR").unwrap_or_else(|_| "/tmp/finestar-dev-data".into());
    let paths = AppPaths::under(&data_dir);
    let rt = Arc::new(AppRuntime::bootstrap(paths).expect("bootstrap"));
    rt.attach_media();
    let port = http::default_http_port();
    let ui_dir = http::resolve_ui_dir();
    println!(
        "FineStar dev server: http://127.0.0.1:{port}  data={data_dir}  ui={:?}",
        ui_dir
    );
    http::serve(rt, port, ui_dir).await;
}
