//! Schema initialization and upgrades for the primary connection only.
//! Transfer connections configure SQLite without replaying migrations.

use super::ClipboardDB;
use rusqlite::{Connection, Result};
use std::sync::Mutex;

const CREATE_MEMBERSHIPS: &str = "CREATE TABLE IF NOT EXISTS item_groups (
            item_id INTEGER NOT NULL,
            group_id INTEGER NOT NULL,
            PRIMARY KEY (item_id, group_id),
            FOREIGN KEY(item_id) REFERENCES history(id) ON DELETE CASCADE,
            FOREIGN KEY(group_id) REFERENCES groups(id) ON DELETE CASCADE
        )";

fn prepare_memberships(conn: &mut Connection) -> Result<()> {
    let needs_repair = conn
        .prepare(
            "SELECT 1 FROM pragma_foreign_key_list('item_groups')
             WHERE \"from\" = 'item_id' AND \"table\" = 'clipboard_items'",
        )?
        .exists([])?;
    if !needs_repair {
        return conn.execute_batch(CREATE_MEMBERSHIPS);
    }

    // A category cannot reconstruct additional memberships. Keep every pair
    // whose endpoints exist and roll back the rename if rebuilding fails.
    let tx = conn.transaction()?;
    tx.execute_batch("ALTER TABLE item_groups RENAME TO legacy_item_groups")?;
    tx.execute_batch(CREATE_MEMBERSHIPS)?;
    tx.execute_batch(
        "INSERT INTO item_groups (item_id, group_id)
         SELECT DISTINCT old.item_id, old.group_id FROM legacy_item_groups old
         JOIN history h ON h.id = old.item_id
         JOIN groups g ON g.id = old.group_id;
         DROP TABLE legacy_item_groups;",
    )?;
    tx.commit()
}

impl ClipboardDB {
    /// Prepares the schema on an open connection.
    pub(super) fn from_connection(mut conn: Connection) -> Result<Self> {
        Self::configure(&conn)?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS groups (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                is_system BOOLEAN DEFAULT 0
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY,
                content_type TEXT NOT NULL,
                raw_content TEXT NOT NULL,
                category TEXT,
                is_permanent BOOLEAN DEFAULT 0,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )?;

        prepare_memberships(&mut conn)?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS item_group_confidence (
                item_id INTEGER NOT NULL,
                group_id INTEGER NOT NULL,
                confidence REAL NOT NULL,
                PRIMARY KEY (item_id, group_id),
                FOREIGN KEY(item_id) REFERENCES history(id) ON DELETE CASCADE,
                FOREIGN KEY(group_id) REFERENCES groups(id) ON DELETE CASCADE
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS app_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS snippets (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                body TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )?;

        // Content-addressed binary store for clipboard images. A history row of
        // content_type 'image' references a blob by storing its hash in
        // raw_content; identical images are deduplicated by hash.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS blobs (
                hash TEXT PRIMARY KEY,
                mime TEXT NOT NULL,
                data BLOB NOT NULL,
                thumb BLOB,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        )?;

        // Migrate: add description, is_manual and is_sensitive columns if not present
        let _ = conn.execute("ALTER TABLE history ADD COLUMN description TEXT", []);
        let _ = conn.execute(
            "ALTER TABLE history ADD COLUMN is_manual BOOLEAN DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE history ADD COLUMN is_sensitive BOOLEAN DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE groups ADD COLUMN is_secure BOOLEAN DEFAULT 0",
            [],
        );

        // Migrate existing categories into groups table
        conn.execute(
            "INSERT OR IGNORE INTO groups (name)
             SELECT DISTINCT category FROM history WHERE category IS NOT NULL",
            [],
        )?;

        // Migrate existing category column to item_groups
        match conn.execute(
            "INSERT OR IGNORE INTO item_groups (item_id, group_id)
             SELECT h.id, g.id
             FROM history h
             JOIN groups g ON h.category = g.name
             WHERE h.category IS NOT NULL",
            [],
        ) {
            Ok(_) => {}                                         // Migration successful
            Err(e) => println!("DB: Migration warning: {}", e), // Log warning but verify app continues
        }

        // Add index for performance
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_created_at ON history(created_at DESC)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_item_groups_item_id ON item_groups(item_id)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_item_groups_group_id ON item_groups(group_id)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_item_group_confidence_item_id ON item_group_confidence(item_id)",
            [],
        )?;

        // Full-text search index (FTS5), mirroring `history` via triggers. May be
        // absent on some SQLite builds; degrade gracefully to LIKE search.
        let fts_enabled = Self::setup_fts(&conn).unwrap_or_else(|e| {
            eprintln!("DB: FTS5 unavailable, falling back to LIKE search: {}", e);
            false
        });

        Ok(ClipboardDB {
            conn: Mutex::new(conn),
            fts_enabled,
        })
    }

    /// Creates the FTS5 virtual table, sync triggers, and backfills the index
    /// once. Returns Ok(true) when FTS5 is ready.
    fn setup_fts(conn: &Connection) -> Result<bool> {
        conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
                raw_content,
                description,
                content='history',
                content_rowid='id'
            );

            CREATE TRIGGER IF NOT EXISTS history_fts_ai AFTER INSERT ON history BEGIN
                INSERT INTO history_fts(rowid, raw_content, description)
                VALUES (new.id, new.raw_content, COALESCE(new.description, ''));
            END;

            CREATE TRIGGER IF NOT EXISTS history_fts_ad AFTER DELETE ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, raw_content, description)
                VALUES ('delete', old.id, old.raw_content, COALESCE(old.description, ''));
            END;

            CREATE TRIGGER IF NOT EXISTS history_fts_au AFTER UPDATE ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, raw_content, description)
                VALUES ('delete', old.id, old.raw_content, COALESCE(old.description, ''));
                INSERT INTO history_fts(rowid, raw_content, description)
                VALUES (new.id, new.raw_content, COALESCE(new.description, ''));
            END;",
        )?;

        // One-time backfill of existing rows (idempotent rebuild).
        let built: Option<String> = conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'fts_built'",
                [],
                |row| row.get(0),
            )
            .ok();
        if built.as_deref() != Some("1") {
            conn.execute_batch("INSERT INTO history_fts(history_fts) VALUES('rebuild');")?;
            conn.execute(
                "INSERT INTO app_meta (key, value) VALUES ('fts_built', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
        }

        // Without this the index keeps the text of deleted and rewritten rows.
        conn.execute_batch(
            "INSERT INTO history_fts(history_fts, rank) VALUES('secure-delete', 1);",
        )?;

        // Once: drop what earlier versions left behind.
        let scrubbed: bool = conn
            .query_row(
                "SELECT 1 FROM app_meta WHERE key = 'fts_scrubbed'",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if !scrubbed {
            // Retried on the next start if it fails, for example on a full disk.
            let clean = conn.execute_batch(
                "INSERT INTO history_fts(history_fts) VALUES('rebuild');
                 VACUUM;",
            );
            if clean.is_ok() && Self::empty_write_ahead_log(conn) {
                conn.execute(
                    "INSERT OR IGNORE INTO app_meta (key, value) VALUES ('fts_scrubbed', '1')",
                    [],
                )?;
            }
        }

        Ok(true)
    }
}
