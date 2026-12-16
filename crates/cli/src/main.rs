use finestar_core::config::AppConfig;
use finestar_core::service::ServiceState;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => println!("finestar {}", finestar_core::APP_VERSION),
        Some("status") => {
            let cfg = AppConfig::default();
            let payload = serde_json::json!({
                "version": finestar_core::APP_VERSION,
                "state": ServiceState::Unprepared.as_str(),
                "local_base_url": cfg.local_base_url(),
                "api_key_required": cfg.api_key_required,
                "remote_enabled": cfg.remote_enabled,
                "mode": "skeleton"
            });
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&payload).unwrap());
            } else {
                println!("state: {}", payload["state"].as_str().unwrap());
                println!("openai base url: {}", payload["local_base_url"].as_str().unwrap());
            }
        }
        _ => {
            eprintln!("usage: finestar status [--json] | --version");
            std::process::exit(2);
        }
    }
}
