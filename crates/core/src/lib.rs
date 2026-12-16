pub mod auth;
pub mod autostart;
pub mod config;
pub mod gateway;
pub mod http;
pub mod install;
pub mod live;
pub mod process;
pub mod logs;
pub mod providers;
pub mod runtime;
pub mod secrets;
pub mod routes;
pub mod service;
pub mod telemetry;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
