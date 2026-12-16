use super::ClipboardDB;
use rusqlite::Connection;
use tempfile::TempDir;

// Create the old tables directly: building them through ClipboardDB would test
// today's schema rather than the upgrade path. No access to the user's profile.
fn legacy_profile() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open(dir.path().join("ortu.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE history (
            id INTEGER PRIMARY KEY, content_type TEXT NOT NULL, raw_content TEXT NOT NULL,
            category TEXT, is_permanent BOOLEAN DEFAULT 0, created_at DATETIME DEFAULT CURRENT_TIMESTAMP
         );
         CREATE TABLE groups (
            id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, is_system BOOLEAN DEFAULT 0
         );
         CREATE TABLE item_groups (
            item_id INTEGER NOT NULL REFERENCES history(id) ON DELETE CASCADE,
            group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
            PRIMARY KEY (item_id, group_id)
         );
         INSERT INTO history (id, content_type, raw_content, category, is_permanent)
            VALUES (17, 'text', 'quartz', 'Archive', 1), (31, 'text', 'opal', NULL, 0);
         INSERT INTO groups (id, name) VALUES (9, 'Work');
         INSERT INTO item_groups VALUES (17, 9);",
    )
    .unwrap();
    dir
}

fn misdirected_memberships() -> TempDir {
    let dir = legacy_profile();
    let conn = Connection::open(dir.path().join("ortu.db")).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE item_groups;
         CREATE TABLE item_groups (
            item_id INTEGER NOT NULL REFERENCES clipboard_items(id),
            group_id INTEGER NOT NULL REFERENCES groups(id),
            PRIMARY KEY (item_id, group_id)
         );
         INSERT INTO item_groups VALUES (17, 9), (31, 9), (999, 9), (17, 999);",
    )
    .unwrap();
    dir
}

#[test]
fn repairing_legacy_foreign_key_preserves_valid_memberships() {
    let dir = misdirected_memberships();
    for _ in 0..2 {
        let db = ClipboardDB::open(Some(dir.path())).unwrap();
        let items = db.get_history(None).unwrap();
        let groups = |id| &items.iter().find(|i| i.id == id).unwrap().groups;
        assert_eq!(groups(31).as_slice(), ["Work"]);
        assert!(groups(17).iter().any(|g| g == "Work"));
        assert!(groups(17).iter().any(|g| g == "Archive"));
        let conn = db.conn.lock().unwrap();
        assert!(!conn
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap());
    }
}

#[test]
fn failed_membership_repair_leaves_the_original_table_intact() {
    let dir = misdirected_memberships();
    let path = dir.path().join("ortu.db");
    // Force the copy to fail after the original table has been renamed.
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         ALTER TABLE item_groups RENAME COLUMN group_id TO old_group_id;",
    )
    .unwrap();
    drop(conn);
    assert!(ClipboardDB::open(Some(dir.path())).is_err());
    let conn = Connection::open(path).unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(old_group_id) FROM item_groups", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(rows, 4);
}

#[test]
fn legacy_schema_upgrade_preserves_history_and_groups() {
    let dir = legacy_profile();
    let db = ClipboardDB::open(Some(dir.path())).unwrap();
    let items = db.get_history(None).unwrap();
    assert_eq!(items.len(), 2);
    let item = items.iter().find(|i| i.id == 17).unwrap();
    assert_eq!(item.raw_content, "quartz");
    assert!(item.is_permanent);
    assert!(!item.is_manual && !item.is_sensitive && item.description.is_none());
    let mut groups = item.groups.clone();
    groups.sort();
    assert_eq!(groups, ["Archive", "Work"]);
    let other = items.iter().find(|i| i.id == 31).unwrap();
    assert_eq!(other.raw_content, "opal");
    assert!(other.groups.is_empty());
    assert_eq!(db.get_history(Some("quartz".into())).unwrap().len(), 1);
}

#[test]
fn reopening_migrated_db_is_idempotent() {
    let dir = legacy_profile();
    let open = || ClipboardDB::open(Some(dir.path())).unwrap();
    let db = open();
    db.add_to_group(31, "Work".into()).unwrap();
    drop(db);
    for _ in 0..2 {
        let db = open();
        let conn = db.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT ig.item_id, g.name FROM item_groups ig JOIN groups g ON g.id = ig.group_id
                 ORDER BY ig.item_id, g.name",
            )
            .unwrap();
        let memberships = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            memberships,
            [
                (17, "Archive".into()),
                (17, "Work".into()),
                (31, "Work".into())
            ]
        );
        assert!(!conn
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap());
    }
}
