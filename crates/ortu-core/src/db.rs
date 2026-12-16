use rusqlite::{params, Connection, Result};
use std::collections::HashMap;
use std::sync::Mutex;

mod backup;
#[cfg(test)]
mod backup_tests;
mod groups;
mod history;
#[cfg(test)]
mod migration_tests;
mod schema;
mod search;
mod snippets;
mod text;
mod transfer;

pub use search::is_invalid_regex;

pub struct ClipboardDB {
    conn: Mutex<Connection>,
    /// Whether the FTS5 full-text index is available; when false, search falls
    /// back to LIKE scans.
    fts_enabled: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ClipboardItem {
    pub id: i64,
    pub content_type: String,
    pub raw_content: String,
    pub category: Option<String>,
    pub groups: Vec<String>,
    pub is_permanent: bool,
    pub created_at: String,
    pub description: Option<String>,
    pub is_manual: bool,
    // Marked sensitive: content is encrypted at rest and masked in the UI.
    #[serde(default)]
    pub is_sensitive: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub is_system: bool,
    #[serde(default)]
    pub is_secure: bool,
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct SidebarCounts {
    pub all: i64,
    pub url: i64,
    pub text: i64,
    pub images: i64,
    pub files: i64,
    pub groups: HashMap<String, i64>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct BackupData {
    #[serde(default = "backup::legacy_version")]
    version: u32,
    #[serde(default)]
    images: std::collections::BTreeMap<String, backup::Image>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snippets: Option<Vec<Snippet>>,
    pub history: Vec<ClipboardItem>,
    pub groups: Vec<Group>,
    pub exported_at: String,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Snippet {
    pub id: i64,
    pub name: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

impl ClipboardDB {
    /// Opens `ortu.db` in the app data directory, falling back to a temporary
    /// or in-memory database when that is not possible.
    pub fn open(data_dir: Option<&std::path::Path>) -> Result<Self> {
        let conn = {
            let preferred_path = data_dir.map(|dir| dir.join("ortu.db"));

            if let Some(path) = preferred_path {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match Connection::open(&path) {
                    Ok(conn) => conn,
                    Err(e) => {
                        eprintln!(
                            "DB: failed to open preferred DB path '{}': {}. Falling back.",
                            path.display(),
                            e
                        );
                        Self::open_fallback_connection()?
                    }
                }
            } else {
                Self::open_fallback_connection()?
            }
        };

        Self::from_connection(conn)
    }

    /// Use a separate WAL connection for long transfers so that UI reads never
    /// queue behind their connection mutex. Never create or migrate a second DB.
    pub fn transfer_connection(self: &std::sync::Arc<Self>) -> Result<std::sync::Arc<Self>> {
        let path = {
            let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
            conn.path().unwrap_or_default().to_owned()
        };
        if path.is_empty() {
            // An in-memory fallback has no other connection to the same data.
            return Ok(self.clone());
        }
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Self::configure(&conn)?;
        Ok(std::sync::Arc::new(Self { conn: Mutex::new(conn), fts_enabled: self.fts_enabled }))
    }

    fn configure(conn: &Connection) -> Result<()> {
        // Performance pragmas: WAL + relaxed sync, in-memory temp tables, an
        // 8 MB page cache, 256 MB memory-mapped I/O, and bounded WAL checkpoints.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -8000;
             PRAGMA mmap_size = 268435456;
             PRAGMA wal_autocheckpoint = 256;
             PRAGMA secure_delete = ON;",
        )
    }

    /// The write-ahead log keeps earlier versions of a page, clear text included.
    /// False when another connection kept the log from being emptied.
    fn empty_write_ahead_log(conn: &Connection) -> bool {
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, i64>(0))
            .is_ok_and(|busy| busy == 0)
    }

    fn open_fallback_connection() -> Result<Connection> {
        let temp_db = std::env::temp_dir().join("ortu").join("ortu.db");
        if let Some(parent) = temp_db.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        match Connection::open(&temp_db) {
            Ok(conn) => Ok(conn),
            Err(e) => {
                eprintln!(
                    "DB: failed to open fallback DB path '{}': {}. Using in-memory DB.",
                    temp_db.display(),
                    e
                );
                Connection::open_in_memory()
            }
        }
    }

    fn get_meta_value(tx: &rusqlite::Transaction<'_>, key: &str) -> Result<Option<String>> {
        let value = tx
            .query_row(
                "SELECT value FROM app_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .ok();
        Ok(value)
    }

    fn set_meta_value(tx: &rusqlite::Transaction<'_>, key: &str, value: &str) -> Result<()> {
        tx.execute(
            "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn clear_ephemeral_on_boot_change(&self, boot_session_id: &str) -> Result<bool> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;
        let previous = Self::get_meta_value(&tx, "boot_session_id")?;
        let changed = previous.as_deref() != Some(boot_session_id);

        // "Keep history" mode (retention_days). Only "reboot" clears ephemeral
        // history on an OS reboot. Unset (forever) and "0"/"7"/"30"/"90" keep it
        // across reboots.
        let wipe_on_reboot =
            Self::get_meta_value(&tx, "retention_days")?.as_deref() == Some("reboot");

        let mut wiped = false;
        if changed {
            if wipe_on_reboot {
                // Clear ALL ungrouped + unpinned items (every content type,
                // including images/files). Pinned items and items in a user
                // (non-system) group are always kept.
                tx.execute(
                    "DELETE FROM history
                     WHERE is_permanent = 0
                       AND NOT EXISTS (
                         SELECT 1
                         FROM item_groups ig
                         JOIN groups g ON g.id = ig.group_id
                         WHERE ig.item_id = history.id
                           AND g.is_system = 0
                       )",
                    [],
                )?;
                wiped = true;
            }
            // Always advance the boot marker so each reboot is detected once,
            // regardless of the current mode.
            Self::set_meta_value(&tx, "boot_session_id", boot_session_id)?;
        }

        tx.commit()?;

        // Reclaim image blobs orphaned by the wipe.
        if wiped {
            let _ = Self::prune_orphan_blobs(&conn);
            Self::empty_write_ahead_log(&conn);
        }
        Ok(wiped)
    }

    // --- App settings (key/value in app_meta) ---

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        Ok(conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .ok())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
