//! Shared test support: a rusqlite-backed `SqlExec` over one shared
//! in-memory connection, used by the native `SqlStore` scenarios and
//! by the conformance suite running against `SqlStore`.

use std::sync::{Arc, Mutex};

use delu_sync_server::sql_store::{SqlExec, SqlExecError, SqlValue};
use rusqlite::{Connection, types::Value};

/// rusqlite-backed executor over one shared in-memory connection.
#[derive(Clone)]
pub struct RusqliteExec(Arc<Mutex<Connection>>);

impl RusqliteExec {
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(
            Connection::open_in_memory().expect("in-memory sqlite"),
        )))
    }

    #[must_use]
    #[allow(
        dead_code,
        reason = "shared test support; used by the sql_store scenarios, not conformance"
    )]
    pub fn table_count(&self) -> i64 {
        let rows = self
            .exec(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
                &[],
            )
            .expect("count tables");
        match rows.first().and_then(|r| r.first()) {
            Some(SqlValue::Integer(n)) => *n,
            _ => -1,
        }
    }
}

impl Default for RusqliteExec {
    fn default() -> Self {
        Self::new()
    }
}

impl SqlExec for RusqliteExec {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        let conn = self.0.lock().map_err(|_| SqlExecError)?;
        let values: Vec<Value> = params
            .iter()
            .map(|p| match p {
                SqlValue::Null => Value::Null,
                SqlValue::Integer(i) => Value::Integer(*i),
                SqlValue::Text(s) => Value::Text(s.clone()),
                SqlValue::Blob(b) => Value::Blob(b.clone()),
            })
            .collect();
        let mut stmt = conn.prepare(query).map_err(|_| SqlExecError)?;
        let is_select = query
            .trim_start()
            .to_ascii_uppercase()
            .starts_with("SELECT");
        if is_select {
            let columns = stmt.column_count();
            let mut rows = stmt
                .query(rusqlite::params_from_iter(values.iter()))
                .map_err(|_| SqlExecError)?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().map_err(|_| SqlExecError)? {
                let mut converted = Vec::new();
                for i in 0..columns {
                    converted.push(match row.get::<_, Value>(i).map_err(|_| SqlExecError)? {
                        Value::Null | Value::Real(_) => SqlValue::Null,
                        Value::Integer(i) => SqlValue::Integer(i),
                        Value::Text(s) => SqlValue::Text(s),
                        Value::Blob(b) => SqlValue::Blob(b),
                    });
                }
                out.push(converted);
            }
            Ok(out)
        } else {
            stmt.execute(rusqlite::params_from_iter(values.iter()))
                .map_err(|_| SqlExecError)?;
            Ok(Vec::new())
        }
    }
}
