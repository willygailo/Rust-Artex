pub mod dsl;
pub mod nkey;
pub mod pg;
pub mod scope_match;
pub mod sql_split;
pub mod sqlite;

pub use pg::PgStore;
pub use sqlite::{DnsQueryRow, ExchangeBodyRow, ExchangeRow, NetFlowRow, SqliteTrafficStore};

pub const PG_SCHEMA_SQL: &str = include_str!("../migrations/0001_schema.sql");
pub const SQLITE_TRAFFIC_SCHEMA_SQL: &str = include_str!("../migrations/traffic_sqlite.sql");
