use finestar_core::service::ServiceState;

fn main() {
    let state = ServiceState::Unprepared;
    let payload = serde_json::json!({
        "component": "finestar-agent",
        "version": finestar_core::APP_VERSION,
        "state": state.as_str(),
        "daemon": false,
        "note": "agent daemon is scheduled after the local MVP"
    });
    println!("{}", serde_json::to_string_pretty(&payload).unwrap());
}
