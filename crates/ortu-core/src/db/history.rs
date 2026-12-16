//! Entry writes, image blobs and retention.
use super::ClipboardDB;
use rusqlite::{params, Connection, Result};

impl ClipboardDB {
    pub fn insert_item(&self, content: String, category: Option<String>) -> Result<i64> {
        let mut groups: Vec<(String, f32)> = Vec::new();
        if let Some(cat) = category.clone() {
            groups.push((cat, 1.0));
        }
        self.insert_item_with_groups("text", content, category, groups, false, false, None)
    }

    pub fn insert_auto_grouped_content(
        &self,
        content_type: &str,
        content: String,
        groups: Vec<(String, f32)>,
        is_sensitive: bool,
    ) -> Result<i64> {
        let primary = groups.first().map(|(name, _)| name.clone());
        self.insert_item_with_groups(content_type, content, primary, groups, true, is_sensitive, None)
    }

    /// Stores a PNG and the history row that references it by hash in one
    /// transaction, so a concurrent retention pass never sees the bytes as
    /// orphaned.
    pub fn insert_image(&self, hash: &str, png: &[u8], thumb: &[u8]) -> Result<i64> {
        self.insert_item_with_groups(
            "image",
            hash.to_string(),
            Some("Images".to_string()),
            vec![("Images".to_string(), 1.0)],
            true,
            false,
            Some((png, thumb)),
        )
    }

    fn insert_item_with_groups(
        &self,
        content_type: &str,
        content: String,
        primary_category: Option<String>,
        groups: Vec<(String, f32)>,
        system_groups: bool,
        is_sensitive: bool,
        image: Option<(&[u8], &[u8])>,
    ) -> Result<i64> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;

        if let Some((png, thumb)) = image {
            tx.execute(
                "INSERT OR IGNORE INTO blobs (hash, mime, data, thumb) VALUES (?1, 'image/png', ?2, ?3)",
                params![content, png, thumb],
            )?;
        }

        let existing_item_id: Option<i64> = tx
            .query_row(
                "SELECT id FROM history WHERE raw_content = ?1 ORDER BY created_at DESC LIMIT 1",
                params![content],
                |row| row.get(0),
            )
            .ok();

        let item_id = if let Some(id) = existing_item_id {
            tx.execute(
                "UPDATE history
                 SET created_at = CURRENT_TIMESTAMP,
                     category = COALESCE(?1, category),
                     content_type = ?2,
                     is_sensitive = ?3
                 WHERE id = ?4",
                params![primary_category, content_type, is_sensitive, id],
            )?;
            id
        } else {
            tx.execute(
                "INSERT INTO history (content_type, raw_content, category, is_manual, is_sensitive) VALUES (?1, ?2, ?3, 0, ?4)",
                params![content_type, content, primary_category, is_sensitive],
            )?;
            tx.last_insert_rowid()
        };

        for (group_name, confidence) in groups {
            let trimmed = group_name.trim();
            if trimmed.is_empty() {
                continue;
            }
            let group_id = Self::ensure_group_with_type(&tx, trimmed, system_groups)?;
            tx.execute(
                "INSERT OR IGNORE INTO item_groups (item_id, group_id) VALUES (?1, ?2)",
                params![item_id, group_id],
            )?;
            tx.execute(
                "INSERT INTO item_group_confidence (item_id, group_id, confidence)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(item_id, group_id) DO UPDATE SET confidence = excluded.confidence",
                params![item_id, group_id, confidence.max(0.0)],
            )?;
        }

        tx.commit()?;
        drop(conn);

        // Enforce the retention limits now rather than at the next hourly pass,
        // so the oldest entry rotates out as the new one arrives.
        let _ = self.prune_expired();
        Ok(item_id)
    }

    pub fn update_item(
        &self,
        id: i64,
        content: String,
        description: Option<String>,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "UPDATE history SET raw_content = ?1, description = ?2 WHERE id = ?3",
            params![content, description, id],
        )?;
        Self::empty_write_ahead_log(&conn);
        Ok(())
    }

    pub fn delete_item(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute("DELETE FROM history WHERE id = ?1", params![id])?;
        let _ = Self::prune_orphan_blobs(&conn);
        Self::empty_write_ahead_log(&conn);
        Ok(())
    }

    pub fn get_item_payload(&self, id: i64) -> Result<(String, String)> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.query_row(
            "SELECT content_type, raw_content FROM history WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    /// Replaces an item's stored content and sets its sensitive flag. Used when
    /// marking (store ciphertext) or unmarking (store plaintext) an item.
    pub fn set_raw_and_sensitive(&self, id: i64, content: &str, is_sensitive: bool) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "UPDATE history SET raw_content = ?1, is_sensitive = ?2 WHERE id = ?3",
            params![content, is_sensitive, id],
        )?;
        if is_sensitive {
            Self::empty_write_ahead_log(&conn);
        }
        Ok(())
    }

    /// Marks an entry sensitive, encrypting its content, or clears the mark and
    /// restores the text.
    pub fn set_item_sensitive(
        &self,
        id: i64,
        sensitive: bool,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        let (_content_type, raw_content) = self.get_item_payload(id).map_err(|e| e.to_string())?;
        let key = key()?;

        if sensitive {
            if crate::crypto::is_encrypted(&raw_content) {
                return Ok(()); // already encrypted
            }
            let enc = crate::crypto::encrypt(&key, &raw_content)?;
            self.set_raw_and_sensitive(id, &enc, true).map_err(|e| e.to_string())
        } else {
            if self.in_secure_group(id).map_err(|e| e.to_string())? {
                return Err("This entry is in a secure group; remove it from the group first".to_string());
            }
            let plain = if crate::crypto::is_encrypted(&raw_content) {
                crate::crypto::decrypt(&key, &raw_content)?
            } else {
                raw_content
            };
            self.set_raw_and_sensitive(id, &plain, false).map_err(|e| e.to_string())
        }
    }

    /// The plaintext of an entry, for an explicit reveal.
    pub fn reveal_item(
        &self,
        id: i64,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<String, String> {
        let (_content_type, raw_content) = self.get_item_payload(id).map_err(|e| e.to_string())?;
        crate::paste::plaintext(&raw_content, key)
    }

    /// Replaces an entry's content and label, from clear text. A sensitive entry,
    /// or a text one in a secure group, is encrypted before it is written, so the
    /// clear text never reaches the file. An image or a set of files that is
    /// sensitive keeps what is stored.
    pub fn edit_item(
        &self,
        id: i64,
        content: String,
        description: Option<String>,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        if content.trim().is_empty() {
            return Err("Content cannot be empty".to_string());
        }
        let items = self.get_items_by_ids(&[id]).map_err(|e| e.to_string())?;
        let item = items.first().ok_or_else(|| "This entry no longer exists".to_string())?;
        let secure = self.in_secure_group(id).map_err(|e| e.to_string())?;
        let (content_type, stored) = self.get_item_payload(id).map_err(|e| e.to_string())?;
        let text = content_type == "text";
        if !item.is_sensitive && !(secure && text) {
            self.update_item(id, content, description).map_err(|e| e.to_string())?;
            return self.seal_secure_groups(key);
        }
        let key = key()?;
        let raw = if text { crate::crypto::encrypt(&key, &content)? } else { stored };
        let kept_secret = (secure && text).then(|| content.trim());
        self.update_sealed(id, raw, description, kept_secret).map_err(|e| e.to_string())?;
        self.seal_secure_groups(|| Ok(key))
    }

    /// Writes an entry that stays sensitive. `secret` is its clear text when it
    /// belongs to a secure group: loose copies of it go, as when it is sealed.
    fn update_sealed(
        &self,
        id: i64,
        raw: String,
        description: Option<String>,
        secret: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE history SET raw_content = ?1, description = ?2, is_sensitive = 1 WHERE id = ?3",
            params![raw, description, id],
        )?;
        if let Some(secret) = secret {
            Self::forget_loose_copies(&tx, &std::collections::HashSet::from([secret]))?;
        }
        tx.commit()?;
        let _ = conn.execute("INSERT INTO history_fts(history_fts) VALUES('optimize')", []);
        Self::empty_write_ahead_log(&conn);
        Ok(())
    }

    /// Deletes the unpinned text entries outside every user group whose text,
    /// trimmed, is one of `secrets`.
    pub(super) fn forget_loose_copies(
        conn: &Connection,
        secrets: &std::collections::HashSet<&str>,
    ) -> Result<()> {
        let loose: Vec<(i64, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, raw_content FROM history
                 WHERE content_type = 'text' AND is_permanent = 0
                   AND NOT EXISTS (
                       SELECT 1 FROM item_groups ig
                       JOIN groups g ON g.id = ig.group_id
                       WHERE ig.item_id = history.id AND g.is_system = 0
                   )",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<_>>()?
        };
        for (id, text) in &loose {
            if secrets.contains(text.trim()) {
                conn.execute("DELETE FROM history WHERE id = ?1", params![id])?;
            }
        }
        Ok(())
    }

    // --- Image blob store ---

    /// Full binary payload for a blob hash.
    pub fn get_blob(&self, hash: &str) -> Result<Vec<u8>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.query_row("SELECT data FROM blobs WHERE hash = ?1", params![hash], |row| {
            row.get(0)
        })
    }

    /// Full PNG of an image entry.
    pub fn get_item_image(&self, id: i64) -> Result<Vec<u8>> {
        let (content_type, hash) = self.get_item_payload(id)?;
        if content_type != "image" {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        self.get_blob(&hash)
    }

    /// Thumbnail for a blob hash, falling back to the full data.
    pub fn get_blob_thumb(&self, hash: &str) -> Result<Vec<u8>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.query_row(
            "SELECT COALESCE(thumb, data) FROM blobs WHERE hash = ?1",
            params![hash],
            |row| row.get(0),
        )
    }

    /// Removes blobs no longer referenced by any image history row.
    pub(super) fn prune_orphan_blobs(conn: &Connection) -> Result<()> {
        conn.execute(
            "DELETE FROM blobs WHERE hash NOT IN (
                 SELECT raw_content FROM history WHERE content_type = 'image'
             )",
            [],
        )?;
        Ok(())
    }

    pub fn toggle_permanent(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "UPDATE history SET is_permanent = NOT is_permanent WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn prune_expired(&self) -> Result<()> {
        // Configurable retention (settings in app_meta). Pinned items are always
        // kept and never count toward the max-items limit.
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let get_int = |key: &str| -> Option<i64> {
            conn.query_row(
                "SELECT value FROM app_meta WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
        };

        // Retention only ever removes "ephemeral" items: NOT pinned and NOT in
        // any user-defined (non-system) group. Pinned and grouped items are
        // kept forever.
        let not_curated = "is_permanent = 0
             AND NOT EXISTS (
                 SELECT 1 FROM item_groups ig
                 JOIN groups g ON g.id = ig.group_id
                 WHERE ig.item_id = history.id AND g.is_system = 0
             )";

        let mut removed = 0;

        // Age-based: delete ephemeral items older than N days (0 = keep forever).
        if let Some(days) = get_int("retention_days") {
            if days > 0 {
                removed += conn.execute(
                    &format!(
                        "DELETE FROM history
                         WHERE {not_curated}
                           AND created_at < datetime('now', '-{days} days')"
                    ),
                    [],
                )?;
            }
        }

        // Count-based: keep only the newest N ephemeral items (0 = unlimited).
        if let Some(max) = get_int("retention_max_items") {
            if max > 0 {
                removed += conn.execute(
                    &format!(
                        "DELETE FROM history
                         WHERE {not_curated}
                           AND id NOT IN (
                             SELECT id FROM history h2
                             WHERE h2.is_permanent = 0
                               AND NOT EXISTS (
                                 SELECT 1 FROM item_groups ig
                                 JOIN groups g ON g.id = ig.group_id
                                 WHERE ig.item_id = h2.id AND g.is_system = 0
                               )
                             ORDER BY h2.created_at DESC, h2.id DESC
                             LIMIT ?1
                           )"
                    ),
                    params![max],
                )?;
            }
        }

        let _ = Self::prune_orphan_blobs(&conn);
        if removed > 0 {
            Self::empty_write_ahead_log(&conn);
        }
        Ok(())
    }

    /// Adds an entry typed by hand, encrypting it at once if its group is secure;
    /// without the key nothing is written there.
    pub fn add_manual_item_and_seal(
        &self,
        content: String,
        description: Option<String>,
        group_name: Option<String>,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<i64, String> {
        let secure = self.secure_groups().map_err(|e| e.to_string())?;
        let into_secure = group_name.as_deref().is_some_and(|g| secure.iter().any(|s| s == g.trim()));
        let add = || self.add_manual_item(content, description, group_name).map_err(|e| e.to_string());
        if into_secure {
            let key = key()?;
            let id = add()?;
            self.seal_secure_items(&key).map_err(|e| e.to_string())?;
            Ok(id)
        } else {
            let id = add()?;
            self.seal_secure_groups(key)?;
            Ok(id)
        }
    }

    pub fn add_manual_item(
        &self,
        content: String,
        description: Option<String>,
        group_name: Option<String>,
    ) -> Result<i64> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;

        tx.execute(
            "INSERT INTO history (content_type, raw_content, description, is_manual, is_permanent)
             VALUES ('text', ?1, ?2, 1, 1)",
            params![content, description],
        )?;
        let item_id = tx.last_insert_rowid();

        if let Some(group) = group_name {
            let trimmed = group.trim();
            if !trimmed.is_empty() {
                let group_id = Self::ensure_group_with_type(&tx, trimmed, false)?;
                tx.execute(
                    "INSERT OR IGNORE INTO item_groups (item_id, group_id) VALUES (?1, ?2)",
                    params![item_id, group_id],
                )?;
            }
        }

        tx.commit()?;
        Ok(item_id)
    }
}
