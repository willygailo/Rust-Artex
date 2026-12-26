pub mod dsl;
pub mod nkey;
pub mod pg;
pub mod pg_findings;
pub mod pg_ops;
pub mod pg_tasks;
pub mod scope_match;
pub mod sql_split;
pub mod sqlite;
pub mod sqlite_ext;

pub use pg::PgStore;
pub use sqlite::{DnsQueryRow, ExchangeBodyRow, ExchangeRow, NetFlowRow, SqliteTrafficStore};

pub const PG_SCHEMA_SQL: &str = include_str!("../migrations/0001_schema.sql");
pub const SQLITE_TRAFFIC_SCHEMA_SQL: &str = include_str!("../migrations/traffic_sqlite.sql");
