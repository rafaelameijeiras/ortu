//! Snapshot export and transactional restore. The backup module owns the file format.
use super::{backup, BackupData, ClipboardDB, ClipboardItem, Group};
use rusqlite::{params, OptionalExtension, Result};

impl ClipboardDB {
    pub fn get_all_data_json(&self, selected_groups: Option<Vec<String>>) -> Result<String> {
        self.get_data_json(selected_groups, false)
    }

    /// The backup's JSON of the entries in `selected_groups`, plus those in no group when
    /// `ungrouped` is set. No group and no `ungrouped` means everything.
    pub fn get_data_json(&self, selected_groups: Option<Vec<String>>, ungrouped: bool) -> Result<String> {
        serde_json::to_string_pretty(&self.backup_data(selected_groups, ungrouped)?)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
    }

    fn backup_data(&self, selected_groups: Option<Vec<String>>, ungrouped: bool) -> Result<BackupData> {
        let mut guard = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        // History, groups, snippets and blobs must come from the same snapshot
        // even if another connection captures or prunes entries mid-export.
        let conn = guard.transaction()?;

        let names = selected_groups.unwrap_or_default();
        let everything = names.is_empty() && !ungrouped;
        // NULL selects everything. A single JSON parameter also bounds the
        // variable count when the user selects a large number of groups.
        let selection = if everything {
            None
        } else {
            Some(serde_json::to_string(&names)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?)
        };
        let mut stmt = conn.prepare(
            "SELECT h.id, h.content_type, h.raw_content, h.category, h.is_permanent,
                    h.created_at, h.description, COALESCE(h.is_manual, 0),
                    COALESCE(h.is_sensitive, 0), g.name
             FROM history h
             LEFT JOIN item_groups ig ON ig.item_id = h.id
             LEFT JOIN groups g ON g.id = ig.group_id
             WHERE ?1 IS NULL OR (?2 AND ig.item_id IS NULL)
                OR g.name IN (SELECT value FROM json_each(?1))
             ORDER BY h.id, ig.group_id",
        )?;
        let mut rows = stmt.query(params![selection, ungrouped])?;
        // Memberships for one entry are contiguous. Read its payload once,
        // without collecting IDs for a second, unbounded IN (...) query.
        let mut history: Vec<ClipboardItem> = Vec::new();
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let group: Option<String> = row.get(9)?;
            if let Some(item) = history.last_mut().filter(|item| item.id == id) {
                item.groups.extend(group);
                continue;
            }
            let mut category: Option<String> = row.get(3)?;
            if !everything && category.as_ref().is_some_and(|c| !names.contains(c)) {
                category = group.clone();
            }
            history.push(ClipboardItem {
                id,
                content_type: row.get(1)?,
                raw_content: row.get(2)?,
                category,
                groups: group.into_iter().collect(),
                is_permanent: row.get(4)?,
                created_at: row.get(5)?,
                description: row.get(6)?,
                is_manual: row.get(7)?,
                is_sensitive: row.get(8)?,
            });
        }

        // Include selected groups even when they have no entries.
        let mut stmt = conn.prepare(
            "SELECT id, name, is_system, COALESCE(is_secure, 0) FROM groups
             WHERE ?1 IS NULL OR name IN (SELECT value FROM json_each(?1))",
        )?;
        let groups = stmt.query_map([selection], |row| {
            Ok(Group {
                id: row.get(0)?,
                name: row.get(1)?,
                is_system: row.get(2)?,
                is_secure: row.get(3)?,
            })
        })?.collect::<Result<Vec<_>>>()?;

        Ok(BackupData {
            version: backup::VERSION,
            images: backup::images(&conn, &history)?,
            snippets: everything.then(|| Self::read_snippets(&conn)).transpose()?,
            history,
            groups,
            exported_at: chrono::Local::now().to_rfc3339(),
        })
    }

    pub fn restore_from_json(&self, json_content: &str, mode: &str) -> Result<()> {
        let backup: BackupData = serde_json::from_str(json_content)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

        self.restore_backup(backup, mode, None)
    }

    fn restore_backup(&self, mut backup: BackupData, mode: &str, key: Option<&[u8; 32]>) -> Result<()> {
        if !matches!(mode, "replace" | "merge") {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;
        backup.restore_payloads(&tx, mode == "replace")?;

        if mode == "replace" {
            // Clear existing data
            tx.execute("DELETE FROM history", [])?;
            tx.execute("DELETE FROM groups", [])?;
        }

        // Restore groups
        {
            // use INSERT OR IGNORE to handle duplicates in merge mode
            let mut stmt =
                tx.prepare("INSERT OR IGNORE INTO groups (name, is_system) VALUES (?1, ?2)")?;

            let mut secure =
                tx.prepare("UPDATE groups SET is_secure = 1 WHERE name = ?1 AND is_system = 0")?;
            for group in backup.groups {
                stmt.execute(params![group.name, group.is_system])?;
                if group.is_secure {
                    secure.execute(params![group.name])?;
                }
            }
        }

        // Restore history
        {
            let mut insert_stmt = tx.prepare(
                "INSERT INTO history (content_type, raw_content, category, is_permanent, created_at, description, is_manual, is_sensitive)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
            )?;

            // Index candidates only for this merge (temp_store = MEMORY). A bounded
            // prefix avoids copying entire clips. Always compare the full value and
            // prefer the exact label over adopting an unlabelled entry.
            let mut lookup = if mode == "merge" {
                tx.execute_batch(
                    "CREATE TEMP TABLE merge_candidates (
                         prefix BLOB, item_id INTEGER, PRIMARY KEY(prefix, item_id)
                     ) WITHOUT ROWID;
                     INSERT INTO merge_candidates SELECT substr(CAST(raw_content AS BLOB), 1, 64), id FROM history;",
                )?;
                Some((
                    tx.prepare(
                        "SELECT h.id FROM merge_candidates m JOIN history h ON h.id = m.item_id
                         WHERE m.prefix = substr(CAST(?1 AS BLOB), 1, 64)
                           AND h.raw_content = ?1 AND h.content_type = ?3
                           AND (?2 = '' OR IFNULL(h.description, '') IN (?2, ''))
                         ORDER BY IFNULL(h.description, '') = ?2 DESC, h.id LIMIT 1",
                    )?,
                    tx.prepare("INSERT INTO merge_candidates VALUES (substr(CAST(?1 AS BLOB), 1, 64), ?2)")?,
                ))
            } else {
                None
            };
            let mut label_stmt = tx.prepare(
                "UPDATE history SET description = ?2
                 WHERE id = ?1 AND IFNULL(description, '') = '' AND ?2 != ''",
            )?;

            let mut group_stmt = tx.prepare(
                "INSERT OR IGNORE INTO item_groups (item_id, group_id)
                 SELECT ?1, id FROM groups WHERE name = ?2",
            )?;

            for item in backup.history {
                let mut item_id = -1;

                if let Some((check_stmt, _)) = &mut lookup {
                    let label = item.description.as_deref().unwrap_or("");
                    let existing = check_stmt
                        .query_row(params![item.raw_content, label, item.content_type], |row| row.get(0))
                        .optional()?;
                    if let Some(existing_id) = existing {
                        item_id = existing_id;
                        label_stmt.execute(params![existing_id, label])?;
                    }
                }

                if item_id == -1 {
                    insert_stmt.execute(params![
                        item.content_type,
                        item.raw_content,
                        item.category,
                        item.is_permanent,
                        item.created_at,
                        item.description,
                        item.is_manual,
                        item.is_sensitive
                    ])?;
                    item_id = tx.last_insert_rowid();
                    if let Some((_, remember)) = &mut lookup {
                        remember.execute(params![item.raw_content, item_id])?;
                    }
                }

                // Restore/Merge item groups
                for g_name in item.groups {
                    group_stmt.execute(params![item_id, g_name])?;
                }
            }
        }

        if mode == "replace" {
            Self::prune_orphan_blobs(&tx)?;
        } else {
            tx.execute_batch("DROP TABLE temp.merge_candidates")?;
        }
        let sealed = key.map(|k| Self::seal_in_transaction(&tx, k)).transpose()?.unwrap_or(false);
        tx.commit()?;
        if sealed {
            Self::scrub_after_sealing(&conn);
        } else if mode == "replace" {
            Self::empty_write_ahead_log(&conn);
        }
        Ok(())
    }

    /// Writes the JSON backup of every entry, or of those in `groups`.
    pub fn backup_to_file(
        &self,
        path: &std::path::Path,
        groups: Option<Vec<String>>,
    ) -> std::result::Result<(), String> {
        self.backup_to_file_with(path, groups, None, || Err("no key".to_string()))
    }

    /// As `backup_to_file`; with a password the whole file is encrypted. Then the entries sealed
    /// with this machine's key go in clear inside the encrypted file, so that another machine,
    /// which has another key, can read them after restoring. Without a password they stay as
    /// they are stored, sealed with this machine's key, and a clear secret is never written.
    pub fn backup_to_file_with(
        &self,
        path: &std::path::Path,
        groups: Option<Vec<String>>,
        password: Option<&str>,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        self.backup_selection_to_file(path, groups, false, password, key)
    }

    /// As `backup_to_file_with`, and the entries in no group too when `ungrouped` is set.
    pub fn backup_selection_to_file(
        &self,
        path: &std::path::Path,
        groups: Option<Vec<String>>,
        ungrouped: bool,
        password: Option<&str>,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        let data = self.backup_data(groups, ungrouped).map_err(|e| e.to_string())?;
        let file = match password {
            Some(password) => {
                // The password is checked first, so an empty one fails before any secret is opened.
                if password.is_empty() {
                    return Err("the password is empty".to_string());
                }
                crate::crypto::seal_backup(password, &Self::unsealed(data, key)?)?
            }
            None => serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?,
        };
        backup::write_atomic(path, |out| out.write_all(file.as_bytes())).map_err(|e| e.to_string())
    }

    /// The backup's JSON with every sealed entry opened, for putting inside an encrypted file.
    fn unsealed(
        mut backup: BackupData,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<String, String> {
        let mut key = Some(key);
        let mut opened: Option<[u8; 32]> = None;
        for item in &mut backup.history {
            if !crate::crypto::is_encrypted(&item.raw_content) {
                continue;
            }
            let k = match (opened, key.take()) {
                (Some(k), _) => k,
                (None, Some(get)) => *opened.insert(get()?),
                (None, None) => unreachable!("the key is read once and kept"),
            };
            item.raw_content = crate::crypto::decrypt(&k, &item.raw_content)
                .map_err(|_| "an encrypted entry cannot be read with this machine's key".to_string())?;
            item.is_sensitive = true;
        }
        serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())
    }

    /// The backup with the entries that came in clear (from a protected file) sealed with this
    /// machine's key. In merge mode an entry already here, sealed, is matched by its text and
    /// label as a plain one would be, and keeps its stored form so that it is not added twice.
    fn sealed_here(
        &self,
        backup: &mut BackupData,
        mode: &str,
        key: &[u8; 32],
    ) -> std::result::Result<(), String> {
        let mut here: Vec<(String, String, String)> = Vec::new();
        if mode == "merge" {
            let conn = self.conn.lock().map_err(|_| "database busy".to_string())?;
            let mut stmt = conn
                .prepare("SELECT raw_content, IFNULL(description, '') FROM history WHERE raw_content LIKE 'enc:v1:%'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            for (sealed, label) in rows.filter_map(|r| r.ok()) {
                if let Ok(clear) = crate::crypto::decrypt(key, &sealed) {
                    here.push((clear, label, sealed));
                }
            }
        }
        for item in &mut backup.history {
            if !(item.is_sensitive && item.content_type == "text" && !crate::crypto::is_encrypted(&item.raw_content)) {
                continue;
            }
            let label = item.description.clone().unwrap_or_default();
            // As the restore does for a plain entry, the one with the same label comes first.
            let same = here
                .iter()
                .find(|(clear, kept, _)| *clear == item.raw_content && *kept == label)
                .or_else(|| {
                    here.iter().find(|(clear, kept, _)| {
                        *clear == item.raw_content && (label.is_empty() || kept.is_empty())
                    })
                });
            item.raw_content = match same {
                Some((_, _, sealed)) => sealed.clone(),
                None => crate::crypto::encrypt(key, &item.raw_content)?,
            };
        }
        Ok(())
    }

    /// Restores a backup file ("merge" or "replace") and encrypts what lands in a secure group.
    pub fn restore_from_file(
        &self,
        path: &std::path::Path,
        mode: &str,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        self.restore_from_file_with(path, mode, key, None)
    }

    /// As `restore_from_file`; a file made with a password needs it, and one made without
    /// ignores it. Nothing is read from the database or changed before the file opens.
    pub fn restore_from_file_with(
        &self,
        path: &std::path::Path,
        mode: &str,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
        password: Option<&str>,
    ) -> std::result::Result<(), String> {
        let file = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let json = if crate::crypto::is_protected_backup(&file) {
            let password = password.ok_or("this backup is protected by a password")?;
            crate::crypto::open_backup(password, &file)?
        } else {
            file
        };
        let mut backup: BackupData = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        drop(json);
        // A protected file carries its sealed entries in clear, to be sealed again here.
        let arrives_clear = backup.history.iter().any(|i| {
            i.is_sensitive && i.content_type == "text" && !crate::crypto::is_encrypted(&i.raw_content)
        });
        // The key comes first: without it a secure group's entries would be written in clear.
        let secure = arrives_clear
            || backup.groups.iter().any(|g| g.is_secure)
            || (mode != "replace" && !self.secure_groups().map_err(|e| e.to_string())?.is_empty());
        let key = secure.then(key).transpose()?;
        if let Some(key) = key.as_ref().filter(|_| arrives_clear) {
            self.sealed_here(&mut backup, mode, key)?;
        }
        self.restore_backup(backup, mode, key.as_ref()).map_err(|e| e.to_string())
    }
}
