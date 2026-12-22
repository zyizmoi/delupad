//! Shared test support: a rusqlite-backed `SqlExec` over one shared
//! in-memory connection, used by the native `SqlStore` scenarios and
//! by the conformance suite running against `SqlStore`; and a bare HTTP/1.1
//! client for the tests that talk to a served server over loopback.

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
/// Sends `request` to a loopback server and reads the whole answer.
///
/// # Errors
/// Any socket failure, or an answer cut short (the server died).
#[cfg(feature = "axum")]
#[allow(dead_code, reason = "shared test support; not every test file serves")]
pub fn try_http(
    addr: std::net::SocketAddr,
    request: &delu_sync_server::Request,
) -> std::io::Result<delu_sync_server::Response> {
    use std::fmt::Write as _;
    use std::io::{Error, ErrorKind, Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        request.method,
        request.path,
        request.body.len()
    );
    for (name, value) in &request.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&request.body)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let cut = || Error::new(ErrorKind::UnexpectedEof, "answer cut short");
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(cut)?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| cut())?;
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(cut)?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    let body = raw[end + 4..].to_vec();
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok());
    if length.is_some_and(|length| length != body.len()) {
        return Err(cut());
    }
    Ok(delu_sync_server::Response {
        status,
        headers,
        body,
    })
}
