use super::*;

const PNG: &[u8] = include_bytes!("../../../../assets/icon-128.png");
const THUMB: &[u8] = include_bytes!("../../../../assets/icon-64.png");

fn image_hash() -> String {
    let rgba = image::load_from_memory(PNG).unwrap().into_rgba8();
    crate::clipboard::sha256_hex(rgba.as_raw())
}

fn db() -> ClipboardDB {
    ClipboardDB::from_connection(Connection::open_in_memory().unwrap()).unwrap()
}

// Use one process per size to measure peak memory independently of Cargo.
#[test]
#[ignore = "large synthetic transfer; run explicitly in release mode"]
fn large_history_export_round_trips_10k() {
    large_history_export_round_trips(10_000);
}

#[test]
#[ignore = "large synthetic transfer; run explicitly in release mode"]
fn large_history_export_round_trips_100k() {
    large_history_export_round_trips(100_000);
}

fn large_history_export_round_trips(count: i64) {
    use std::time::Instant;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("history.json");
    let source = ClipboardDB::open(Some(&dir.path().join("source"))).unwrap();
    let hash = image_hash();
    // Distinct labels share one image. Half the entries have a group and
    // every tenth item has two; the remaining entries are ungrouped.
    {
        let conn = source.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO blobs(hash, mime, data, thumb) VALUES (?1, 'image/png', ?2, ?3)",
            params![hash, PNG, THUMB],
        )
        .unwrap();
        conn.execute_batch("INSERT INTO groups(name) VALUES ('Even'), ('Tenth');")
            .unwrap();
        conn.execute(
            "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n < ?1)
             INSERT INTO history(id, content_type, raw_content, description)
             SELECT n, CASE WHEN n%100 = 0 THEN 'image' ELSE 'text' END,
                    CASE WHEN n%100 = 0 THEN ?2 ELSE 'note-' || n END, 'label-' || n FROM seq",
            params![count, hash],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO item_groups(item_id,group_id)
             SELECT h.id,g.id FROM history h CROSS JOIN groups g
             WHERE (g.name='Even' AND h.id%2=0) OR (g.name='Tenth' AND h.id%10=0);",
        )
        .unwrap();
    }
    let start = Instant::now();
    let result = source.backup_to_file(&file, None);
    eprintln!("{count} export: {:?}", start.elapsed());
    result.unwrap();
    drop(source);
    let dest = ClipboardDB::open(Some(&dir.path().join("destination"))).unwrap();
    for mode in ["replace", "merge"] {
        let start = Instant::now();
        dest.restore_from_file(&file, mode, || panic!("no key needed"))
            .unwrap();
        eprintln!("{count} {mode}: {:?}", start.elapsed());
        assert_eq!(dest.get_blob(&hash).unwrap(), PNG);
        let conn = dest.conn.lock().unwrap();
        let totals: (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT (SELECT count(*) FROM history), (SELECT count(*) FROM blobs),
                    (SELECT count(*) FROM history WHERE content_type='image'),
                    (SELECT count(*) FROM item_groups)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(totals, (count, 1, count / 100, count / 2 + count / 10));
    }
}

#[test]
fn merge_distinguishes_shared_prefixes_and_remembers_new_items() {
    let source = db();
    let dest = db();
    let prefix = "same beginning ".repeat(10);
    let first = format!("{prefix}A");
    let second = format!("{prefix}B");
    dest.insert_item(first.clone(), None).unwrap();
    source.insert_item(second.clone(), None).unwrap();
    let mut backup: BackupData =
        serde_json::from_str(&source.get_all_data_json(None).unwrap()).unwrap();
    backup.history.push(backup.history[0].clone());
    let json = serde_json::to_string(&backup).unwrap();
    for _ in 0..2 {
        dest.restore_from_json(&json, "merge").unwrap();
        let items = dest.get_history(None).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|i| i.raw_content == first));
        assert!(items.iter().any(|i| i.raw_content == second));
    }
}

#[test]
fn transfer_connection_keeps_ui_reads_live_and_hides_uncommitted_changes() {
    let dir = tempfile::tempdir().unwrap();
    let ui = std::sync::Arc::new(ClipboardDB::open(Some(dir.path())).unwrap());
    ui.insert_item("before".into(), None).unwrap();
    let worker = ui.transfer_connection().unwrap();
    assert!(!std::sync::Arc::ptr_eq(&worker, &ui));
    let mut conn = worker.conn.lock().unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute("DELETE FROM history", []).unwrap();
    assert_eq!(ui.get_history(None).unwrap()[0].raw_content, "before");
    tx.commit().unwrap();
    assert!(ui.get_history(None).unwrap().is_empty());

    // A fallback database has no file: never silently export an empty database.
    let memory = std::sync::Arc::new(db());
    assert!(std::sync::Arc::ptr_eq(
        &memory,
        &memory.transfer_connection().unwrap()
    ));
}

#[test]
fn full_backup_restores_on_fresh_db() {
    let source = db();
    let id = source.insert_image(&image_hash(), PNG, THUMB).unwrap();
    source.add_to_group(id, "Work".into()).unwrap();
    source.insert_item("note".into(), None).unwrap();
    source
        .upsert_snippet("Greeting".into(), "Hello".into())
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.json");
    for password in [None, Some("test password")] {
        source
            .backup_to_file_with(&file, None, password, || Ok([1; 32]))
            .unwrap();
        for mode in ["merge", "replace"] {
            let dest = db();
            dest.restore_from_file_with(&file, mode, || Ok([2; 32]), password)
                .unwrap();
            let items = dest.get_history(None).unwrap();
            assert!(items.iter().any(|i| i.raw_content == "note"));
            let image = items.iter().find(|i| i.content_type == "image").unwrap();
            assert_eq!(dest.get_item_image(image.id).unwrap(), PNG);
            assert_eq!(dest.get_blob_thumb(&image_hash()).unwrap(), THUMB);
            assert!(image.groups.contains(&"Work".to_string()));
            assert_eq!(dest.list_snippets().unwrap()[0].body, "Hello");
        }
    }
}

#[test]
fn merge_keeps_local_snippets_and_full_replace_uses_backup() {
    let source = db();
    source
        .upsert_snippet("Greeting".into(), "Hello".into())
        .unwrap();
    source.upsert_snippet("Bye".into(), "Bye!".into()).unwrap();
    let json = source.get_all_data_json(None).unwrap();
    let dest = db();
    dest.upsert_snippet("Greeting".into(), "Local".into())
        .unwrap();
    for _ in 0..2 {
        dest.restore_from_json(&json, "merge").unwrap();
        let snippets = dest.list_snippets().unwrap();
        assert_eq!(snippets.len(), 2);
        assert!(snippets.iter().any(|s| s.body == "Local"));
    }
    dest.restore_from_json(&json, "replace").unwrap();
    assert!(dest
        .list_snippets()
        .unwrap()
        .iter()
        .any(|s| s.body == "Hello"));
    dest.restore_from_json(&db().get_all_data_json(None).unwrap(), "replace")
        .unwrap();
    assert!(dest.list_snippets().unwrap().is_empty());
}

#[test]
fn selected_backup_excludes_unrelated_data() {
    let source = db();
    let id = source.insert_image(&image_hash(), PNG, THUMB).unwrap();
    source.add_to_group(id, "Work".into()).unwrap();
    source.add_to_group(id, "Personal".into()).unwrap();
    source
        .insert_image("second", b"other png", b"thumb")
        .unwrap();
    source
        .upsert_snippet("Unrelated".into(), "Private".into())
        .unwrap();
    let json = source.get_all_data_json(Some(vec!["Work".into()])).unwrap();
    let data: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(data["images"].as_object().unwrap().len(), 1);
    assert!(data.get("snippets").is_none());
    assert!(!json.contains("Personal"));
    let dest = db();
    dest.upsert_snippet("Local".into(), "Local".into()).unwrap();
    dest.restore_from_json(&json, "replace").unwrap();
    assert_eq!(dest.get_blob(&image_hash()).unwrap(), PNG);
    assert!(dest.get_blob("second").is_err());
    assert_eq!(dest.list_snippets().unwrap()[0].name, "Local");
}

#[test]
fn legacy_backup_restores_supported_data() {
    let json = r#"{"history":[
        {"id":1,"content_type":"text","raw_content":"old","groups":[],"is_permanent":false,"created_at":"2026-01-01","is_manual":false},
        {"id":2,"content_type":"image","raw_content":"pic","groups":[],"is_permanent":false,"created_at":"2026-01-01","is_manual":false}
    ],"groups":[],"exported_at":"2026-01-01"}"#;
    let dest = db();
    dest.upsert_snippet("Local".into(), "Local".into()).unwrap();
    dest.restore_from_json(json, "replace").unwrap();
    let items = dest.get_history(None).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].raw_content, "old");
    assert_eq!(dest.list_snippets().unwrap().len(), 1);
    dest.insert_image("pic", b"png", b"thumb").unwrap();
    dest.restore_from_json(json, "replace").unwrap();
    assert_eq!(dest.get_history(None).unwrap().len(), 2);
    assert_eq!(dest.get_blob("pic").unwrap(), b"png");
}

#[test]
fn failed_write_preserves_previous_backup() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.json");
    std::fs::write(&file, "original").unwrap();
    let result = backup::write_atomic(&file, |out| {
        out.write_all(b"partial")?;
        Err(std::io::Error::other("simulated failure"))
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn failed_restore_rolls_back() {
    let source = db();
    let id = source.insert_item("incoming".into(), None).unwrap();
    source.add_to_group(id, "Vault".into()).unwrap();
    source.set_group_secure("Vault", true).unwrap();
    source
        .upsert_snippet("Incoming".into(), "New".into())
        .unwrap();
    source.insert_image(&image_hash(), PNG, THUMB).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.json");
    source.backup_to_file(&file, None).unwrap();
    for mode in ["merge", "replace"] {
        let dest = db();
        dest.insert_item("original".into(), None).unwrap();
        dest.upsert_snippet("Local".into(), "Original".into())
            .unwrap();
        dest.conn
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER fail_seal BEFORE UPDATE OF raw_content ON history
             WHEN OLD.raw_content = 'incoming'
             BEGIN SELECT RAISE(ABORT, 'simulated sealing failure'); END;",
            )
            .unwrap();
        let error = dest
            .restore_from_file(&file, mode, || Ok([3; 32]))
            .unwrap_err();
        assert!(error.contains("simulated sealing failure"), "{error}");
        let items = dest.get_history(None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].raw_content, "original");
        assert!(dest.get_categories().unwrap().is_empty());
        assert!(dest.get_blob(&image_hash()).is_err());
        let snippets = dest.list_snippets().unwrap();
        assert_eq!(snippets.len(), 1);
        assert_eq!(snippets[0].name, "Local");
    }
}

#[test]
fn malformed_images_and_future_versions_do_not_replace_history() {
    let source = db();
    source.insert_image(&image_hash(), PNG, THUMB).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_str(&source.get_all_data_json(None).unwrap()).unwrap();
    let dest = db();
    dest.insert_item("original".into(), None).unwrap();
    data["version"] = 99.into();
    assert!(dest
        .restore_from_json(&data.to_string(), "replace")
        .is_err());
    data["version"] = 2.into();
    use base64::Engine;
    data["images"][image_hash()]["png"] = base64::engine::general_purpose::STANDARD
        .encode(THUMB)
        .into();
    assert!(dest
        .restore_from_json(&data.to_string(), "replace")
        .is_err());
    data["images"][image_hash()]["png"] = "invalid!".into();
    assert!(dest
        .restore_from_json(&data.to_string(), "replace")
        .is_err());
    data["images"] = serde_json::json!({});
    assert!(dest
        .restore_from_json(&data.to_string(), "replace")
        .is_err());
    assert_eq!(dest.get_history(None).unwrap()[0].raw_content, "original");
}
