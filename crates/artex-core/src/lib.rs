pub mod config;
pub mod enrich;
pub mod error;
pub mod http_identity;
pub mod llm_http;
pub mod password;
pub mod types;
pub mod webfetch;

pub use config::{Config, DatabaseConfig};
pub use error::{AppError, AppResult};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "artex";
