pub mod auth;
pub mod config;
pub mod gateway;
pub mod live;
pub mod routes;
pub mod service;
pub mod telemetry;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
