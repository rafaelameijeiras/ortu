//! Group membership, classification and sealing.
use super::ClipboardDB;
use rusqlite::{params, Connection, Result};

impl ClipboardDB {
    pub(super) fn ensure_group_with_type(
        tx: &rusqlite::Transaction<'_>,
        group_name: &str,
        is_system: bool,
    ) -> Result<i64> {
        tx.execute(
            "INSERT OR IGNORE INTO groups (name, is_system) VALUES (?1, ?2)",
            params![group_name, is_system],
        )?;
        tx.query_row(
            "SELECT id FROM groups WHERE name = ?1",
            params![group_name],
            |row| row.get(0),
        )
    }

    pub fn create_group(&self, name: String) -> Result<i64> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "INSERT INTO groups (name, is_system) VALUES (?1, 0)",
            params![name],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_group(&self, name: String) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        // Set items in this group to NULL or we can delete them.
        // The user request said "merging categories and group feature",
        // usually delete group means either clearing the tag or deleting items.
        // Let's clear the tag for now to be safe.
        conn.execute(
            "UPDATE history SET category = NULL WHERE category = ?1",
            params![name],
        )?;
        conn.execute("DELETE FROM groups WHERE name = ?1", params![name])?;
        Ok(())
    }

    pub fn rename_group(&self, old_name: String, new_name: String) -> Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        // A name already taken must leave the entries' category as it was.
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE history SET category = ?1 WHERE category = ?2",
            params![new_name, old_name],
        )?;
        tx.execute(
            "UPDATE groups SET name = ?1 WHERE name = ?2",
            params![new_name, old_name],
        )?;
        tx.commit()
    }

    pub fn add_to_group(&self, item_id: i64, group_name: String) -> Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;

        // Check if item exists to avoid generic FK error
        let item_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM history WHERE id = ?1)",
            params![item_id],
            |row| row.get(0),
        )?;

        if !item_exists {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }

        // Ensure group exists
        let group_id = Self::ensure_group_with_type(&tx, &group_name, false)?;

        tx.execute(
            "INSERT OR IGNORE INTO item_groups (item_id, group_id) VALUES (?1, ?2)",
            params![item_id, group_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    /// Files an entry into a group, encrypting it at once if the group is secure.
    pub fn add_to_group_and_seal(
        &self,
        item_id: i64,
        group: &str,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        self.check_fits_group(item_id, group)?;
        self.add_to_group(item_id, group.to_string())
            .map_err(|e| e.to_string())?;
        self.seal_secure_groups(key)
    }

    /// Images and files cannot be encrypted, so secure groups only take text.
    pub fn check_fits_group(&self, item_id: i64, group: &str) -> std::result::Result<(), String> {
        let secure = self.secure_groups().map_err(|e| e.to_string())?;
        if !secure.iter().any(|name| name == group) {
            return Ok(());
        }
        match self.get_item_payload(item_id).map_err(|e| e.to_string())?.0.as_str() {
            "text" => Ok(()),
            _ => Err("Only text can go into a secure group".to_string()),
        }
    }

    /// Encrypts whatever has just landed in a secure group. `key` is only asked
    /// for when there is a secure group.
    pub fn seal_secure_groups(
        &self,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        if self.secure_groups().map_err(|e| e.to_string())?.is_empty() {
            return Ok(());
        }
        self.seal_secure_items(&key()?).map_err(|e| e.to_string())
    }

    pub fn remove_from_group(&self, item_id: i64, group_name: String) -> Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;

        let group_id_res: Result<i64> = tx.query_row(
            "SELECT id FROM groups WHERE name = ?1",
            params![group_name],
            |row| row.get(0),
        );

        if let Ok(group_id) = group_id_res {
            tx.execute(
                "DELETE FROM item_groups WHERE item_id = ?1 AND group_id = ?2",
                params![item_id, group_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_category(&self, id: i64, category: String) -> Result<()> {
        // Updated to use new Group commands for compatibility
        // But for "set_category", usually implies "move to ONLY this group" or "add tag"?
        // Given the request said "Removing from a group does not delete the item",
        // likely we are moving towards tags.
        // For backwards compatibility with the UI calls "set_category", let's treat it as ADD to group for now,
        // OR distinct logic. The user request "Groups are user-defined collections... Items can belong to Zero, One, Multiple".
        // The UI currently has "Drag to group", which usually implies "Add".
        // Let's implement set_category as: Clear old groups? No, that's destructive.
        // Let's implement it as Add To Group for now.
        // BUT, the existing UI might expect it to assume it's the *only* category if we are filtering.
        // Actually, let's keep `category` column updated for now as a "primary" category or just for backward compat
        // until we fully migrate the UI.

        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;

        // Update legacy column
        conn.execute(
            "UPDATE history SET category = ?1 WHERE id = ?2",
            params![category, id],
        )?;

        // Update new relation
        drop(conn); // Unlock to call other method
        self.add_to_group(id, category)
    }

    pub fn find_similar_category(&self, content: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        if content.len() < 5 {
            return Ok(None);
        }

        let first_word = content.split_whitespace().next().unwrap_or("");
        if first_word.is_empty() {
            return Ok(None);
        }

        let pattern = format!("{}%", first_word);

        // Prefer user-defined groups associated with similar items (most common wins)
        let mut stmt = conn.prepare(
            "SELECT g.name, COUNT(*) AS cnt
             FROM history h
             JOIN item_groups ig ON h.id = ig.item_id
             JOIN groups g ON ig.group_id = g.id
             WHERE h.raw_content LIKE ?1 AND g.is_system = 0
             GROUP BY g.name
             ORDER BY cnt DESC
             LIMIT 1",
        )?;
        let mut rows = stmt.query(params![pattern])?;
        if let Some(row) = rows.next()? {
            return Ok(Some(row.get(0)?));
        }

        // Fallback: legacy category column
        let mut stmt2 = conn.prepare(
            "SELECT category FROM history
             WHERE category IS NOT NULL AND raw_content LIKE ?1
             LIMIT 1",
        )?;
        let mut rows2 = stmt2.query(params![pattern])?;
        if let Some(row) = rows2.next()? {
            return Ok(Some(row.get(0)?));
        }

        Ok(None)
    }

    // --- Secure groups: encrypted entries that stay inside the group ---

    pub fn secure_groups(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare("SELECT name FROM groups WHERE is_secure = 1 ORDER BY name")?;
        let names = stmt.query_map([], |row| row.get(0))?;
        names.collect()
    }

    pub fn set_group_secure(&self, name: &str, secure: bool) -> Result<()> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute(
            "UPDATE groups SET is_secure = ?1 WHERE name = ?2 AND is_system = 0",
            params![secure, name],
        )?;
        Ok(())
    }

    /// Marks a group as secure, encrypting its entries at once, or stops doing so, which
    /// decrypts nothing. The key is asked for before anything changes, so that a group is
    /// never left secure with clear text in it for want of one.
    pub fn set_group_secure_and_seal(
        &self,
        name: &str,
        secure: bool,
        key: impl FnOnce() -> std::result::Result<[u8; 32], String>,
    ) -> std::result::Result<(), String> {
        if !secure {
            self.set_group_secure(name, false).map_err(|e| e.to_string())?;
            return self.seal_secure_groups(key);
        }
        if self.group_has_non_text(name).map_err(|e| e.to_string())? {
            return Err("Remove images and files from this group first".to_string());
        }
        let key = key()?;
        self.set_group_secure(name, true).map_err(|e| e.to_string())?;
        self.seal_secure_items(&key).map_err(|e| e.to_string())
    }

    /// Whether a group holds entries that cannot be encrypted (images, files).
    pub fn group_has_non_text(&self, name: &str) -> Result<bool> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM history h
                 JOIN item_groups ig ON ig.item_id = h.id
                 JOIN groups g ON g.id = ig.group_id
                 WHERE g.name = ?1 AND h.content_type != 'text'
             )",
            params![name],
            |row| row.get(0),
        )
    }

    pub fn in_secure_group(&self, item_id: i64) -> Result<bool> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM item_groups ig
                 JOIN groups g ON g.id = ig.group_id
                 WHERE ig.item_id = ?1 AND g.is_secure = 1
             )",
            params![item_id],
            |row| row.get(0),
        )
    }

    /// Encrypts every clear text entry of a secure group, drops loose clear
    /// duplicates of them and purges the old text from the database files.
    pub fn seal_secure_items(&self, key: &[u8; 32]) -> Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;
        let changed = Self::seal_in_transaction(&tx, key)?;
        tx.commit()?;
        if changed {
            Self::scrub_after_sealing(&conn);
        }
        Ok(())
    }

    pub(super) fn seal_in_transaction(tx: &Connection, key: &[u8; 32]) -> Result<bool> {
        let clear: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT h.id, h.raw_content FROM history h
                 WHERE h.content_type = 'text' AND h.raw_content NOT LIKE 'enc:v1:%'
                   AND EXISTS (
                       SELECT 1 FROM item_groups ig
                       JOIN groups g ON g.id = ig.group_id
                       WHERE ig.item_id = h.id AND g.is_secure = 1
                   )",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<_>>()?
        };
        if clear.is_empty() {
            return Ok(false);
        }
        for (id, text) in &clear {
            let sealed = crate::crypto::encrypt(key, text)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
            tx.execute(
                "UPDATE history SET raw_content = ?1, is_sensitive = 1 WHERE id = ?2",
                params![sealed, id],
            )?;
        }
        // Compared here because SQL TRIM only strips spaces.
        let secrets: std::collections::HashSet<&str> =
            clear.iter().map(|(_, text)| text.trim()).collect();
        Self::forget_loose_copies(tx, &secrets)?;
        Ok(true)
    }

    pub(super) fn scrub_after_sealing(conn: &Connection) {
        // Rewrite the search index and empty the write-ahead log, which would
        // otherwise still hold the clear text.
        let _ = conn.execute("INSERT INTO history_fts(history_fts) VALUES('optimize')", []);
        Self::empty_write_ahead_log(conn);
    }

    /// Whether `text` is already kept in a secure group.
    pub fn is_secured_text(&self, text: &str, key: &[u8; 32]) -> Result<bool> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT h.raw_content FROM history h
             JOIN item_groups ig ON ig.item_id = h.id
             JOIN groups g ON g.id = ig.group_id
             WHERE g.is_secure = 1",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let stored: String = row.get(0)?;
            if crate::crypto::decrypt(key, &stored).is_ok_and(|clear| clear.trim() == text.trim()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn get_categories(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt =
            conn.prepare("SELECT name FROM groups WHERE is_system = 0 ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        let mut categories = Vec::new();
        for cat in rows {
            categories.push(cat?);
        }
        Ok(categories)
    }

    /// The groups the classifier owns; the user cannot create one of these.
    pub fn system_categories(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare("SELECT name FROM groups WHERE is_system = 1")?;
        let names = stmt.query_map([], |row| row.get(0))?.collect();
        names
    }
}
