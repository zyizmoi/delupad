//! SQLite for the self-host server: one database file per vault, opened for
//! one request and closed after it, so any number of vaults holds at most one
//! file open. Everything a request writes is one transaction.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

use rusqlite::{Connection, ErrorCode, OpenFlags, types::Value};

use crate::sql_store::{SqlExec, SqlExecError, SqlValue};

/// Whether this request ran out of disk (or quota), shared by the database
/// and the blob files.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fault(Rc<Cell<bool>>);

impl Fault {
    pub(crate) fn disk_full(&self) -> bool {
        self.0.get()
    }

    pub(crate) fn note_io(&self, error: &io::Error) {
        // The kind only: no paths, no ids.
        eprintln!("delu-sync-server: disk error: {}", error.kind());
        if is_full(error) {
            self.0.set(true);
        }
    }

    fn note_sql(&self, error: &rusqlite::Error) {
        // The code only: a message could quote a statement's values.
        let code = error.sqlite_error_code();
        eprintln!("delu-sync-server: database error: {code:?}");
        if code == Some(ErrorCode::DiskFull) {
            self.0.set(true);
        }
    }
}

/// Whether an I/O error means there is no room left.
pub(crate) fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

/// [`SqlExec`] over one vault's database file. The file is created only by a
/// statement that writes, so a request that may not write leaves nothing.
#[derive(Clone)]
pub struct SqliteExec(Rc<Inner>);

struct Inner {
    path: PathBuf,
    connection: RefCell<Option<Connection>>,
    created: Cell<bool>,
    fault: Fault,
    #[cfg(test)]
    no_room: Cell<bool>,
}

impl SqliteExec {
    pub(crate) fn new(path: PathBuf, fault: Fault) -> Self {
        Self(Rc::new(Inner {
            path,
            connection: RefCell::new(None),
            created: Cell::new(false),
            fault,
            #[cfg(test)]
            no_room: Cell::new(false),
        }))
    }

    /// Makes every row written or dropped fail as SQLite does on a full disk.
    #[cfg(test)]
    pub(crate) fn run_out_of_room(&self) {
        self.0.no_room.set(true);
    }

    /// Whether this request made the database file.
    pub(crate) fn created(&self) -> bool {
        self.0.created.get()
    }

    /// Makes the request's writes permanent. On `Err` none of them are.
    pub(crate) fn commit(&self) -> Result<(), SqlExecError> {
        let Some(connection) = self.0.connection.borrow_mut().take() else {
            return Ok(());
        };
        // Dropping the connection rolls an unfinished transaction back.
        connection
            .execute_batch("COMMIT")
            .map_err(|error| self.note(&error))
    }

    /// Drops the request's writes.
    pub(crate) fn rollback(&self) {
        self.0.connection.borrow_mut().take();
    }

    fn note(&self, error: &rusqlite::Error) -> SqlExecError {
        self.0.fault.note_sql(error);
        SqlExecError
    }

    fn open(&self) -> Result<Connection, SqlExecError> {
        let inner = &self.0;
        if !inner.path.exists() {
            // Made here, not by SQLite, for the private mode; SQLite gives
            // its journal the mode of the database.
            crate::disk::create_database_file(&inner.path).map_err(|error| {
                inner.fault.note_io(&error);
                SqlExecError
            })?;
            inner.created.set(true);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection =
            Connection::open_with_flags(&inner.path, flags).map_err(|e| self.note(&e))?;
        // A rollback journal with EXTRA is durable across a power cut
        // (sqlite.org/pragma.html#pragma_synchronous); fullfsync is what
        // makes a sync reach the disk on macOS.
        connection
            .execute_batch(
                "PRAGMA journal_mode = DELETE; PRAGMA synchronous = EXTRA; \
                 PRAGMA fullfsync = ON; BEGIN IMMEDIATE",
            )
            .map_err(|e| self.note(&e))?;
        Ok(connection)
    }
}

impl SqlExec for SqliteExec {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        #[cfg(test)]
        if self.0.no_room.get()
            && ["INSERT", "UPDATE", "DELETE"]
                .iter()
                .any(|write| query.starts_with(write))
        {
            let full = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL);
            return Err(self.note(&rusqlite::Error::SqliteFailure(full, None)));
        }
        let mut slot = self.0.connection.borrow_mut();
        let connection = match &mut *slot {
            Some(connection) => connection,
            // No file and only reading: an empty database, without making one.
            None if query.starts_with("SELECT") && !self.0.path.exists() => {
                return Ok(Vec::new());
            }
            None => slot.insert(self.open()?),
        };
        run(connection, query, params).map_err(|e| self.note(&e))
    }
}

fn run(
    connection: &Connection,
    query: &str,
    params: &[SqlValue],
) -> rusqlite::Result<Vec<Vec<SqlValue>>> {
    let values = params.iter().map(|param| match param {
        SqlValue::Null => Value::Null,
        SqlValue::Integer(i) => Value::Integer(*i),
        SqlValue::Text(s) => Value::Text(s.clone()),
        SqlValue::Blob(b) => Value::Blob(b.clone()),
    });
    let mut statement = connection.prepare(query)?;
    let columns = statement.column_count();
    let mut rows = statement.query(rusqlite::params_from_iter(values))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut converted = Vec::with_capacity(columns);
        for i in 0..columns {
            converted.push(match row.get::<_, Value>(i)? {
                Value::Null | Value::Real(_) => SqlValue::Null,
                Value::Integer(i) => SqlValue::Integer(i),
                Value::Text(s) => SqlValue::Text(s),
                Value::Blob(b) => SqlValue::Blob(b),
            });
        }
        out.push(converted);
    }
    Ok(out)
}
