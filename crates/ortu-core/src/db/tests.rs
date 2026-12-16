use super::*;

#[test]
fn filing_into_a_secure_group_encrypts_the_entry_at_once() {
    let (dir, db) = on_disk("group-seal");
    let secret = db.insert_item("hunter2".into(), None).unwrap();
    let plain = db.insert_item("note".into(), None).unwrap();
    db.create_group("Work".into()).unwrap();
    // Without secure groups the key is never asked for.
    db.add_to_group_and_seal(plain, "Work", || panic!("no key needed")).unwrap();
    db.create_group("Vault".into()).unwrap();
    db.set_group_secure("Vault", true).unwrap();

    db.add_to_group_and_seal(secret, "Vault", || Ok([7; 32])).unwrap();

    assert!(db.in_secure_group(secret).unwrap());
    assert!(crate::crypto::is_encrypted(&db.get_item_payload(secret).unwrap().1));
    assert_eq!(db.get_item_payload(plain).unwrap().1, "note");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn making_a_group_secure_seals_it_and_refuses_images_or_a_missing_key() {
    let (dir, db) = on_disk("group-secure");
    let secret = db.insert_item("hunter2".into(), None).unwrap();
    let image = db.insert_image("hash", b"png", b"thumb").unwrap();
    db.create_group("Vault".into()).unwrap();
    db.add_to_group(secret, "Vault".into()).unwrap();
    db.add_to_group(image, "Vault".into()).unwrap();

    let refused = db.set_group_secure_and_seal("Vault", true, || Ok([7; 32]));
    assert_eq!(refused, Err("Remove images and files from this group first".to_string()));
    db.remove_from_group(image, "Vault".into()).unwrap();
    let keyless = db.set_group_secure_and_seal("Vault", true, || Err("no key".to_string()));
    assert_eq!(keyless, Err("no key".to_string()));
    assert!(db.secure_groups().unwrap().is_empty());
    assert_eq!(db.get_item_payload(secret).unwrap().1, "hunter2");

    db.set_group_secure_and_seal("Vault", true, || Ok([7; 32])).unwrap();
    assert!(crate::crypto::is_encrypted(&db.get_item_payload(secret).unwrap().1));
    // Without secure groups the key is not asked for, and nothing is decrypted.
    db.set_group_secure_and_seal("Vault", false, || panic!("no key needed")).unwrap();
    assert!(db.secure_groups().unwrap().is_empty());
    assert!(crate::crypto::is_encrypted(&db.get_item_payload(secret).unwrap().1));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nothing_is_written_to_a_secure_group_without_its_key() {
    let db = memory_db();
    db.create_group("Vault".into()).unwrap();
    db.set_group_secure("Vault", true).unwrap();
    let no_key = || Err("no key".to_string());
    let added = db.add_manual_item_and_seal("secret".into(), None, Some(" Vault ".into()), no_key);
    assert_eq!(added, Err("no key".to_string()));
    assert!(db.get_history(None).unwrap().is_empty());

    let id = db.insert_item("old".into(), None).unwrap();
    db.add_to_group(id, "Vault".into()).unwrap();
    assert_eq!(db.edit_item(id, "new".into(), None, no_key), Err("no key".to_string()));
    assert_eq!(db.get_item_payload(id).unwrap().1, "old");
    db.edit_item(id, "new".into(), None, || Ok([7; 32])).unwrap();
    let stored = db.get_item_payload(id).unwrap().1;
    assert_eq!(crate::crypto::decrypt(&[7; 32], &stored), Ok("new".to_string()));
}

#[test]
fn a_masked_entry_is_edited_and_stays_sealed() {
    let db = memory_db();
    let id = db.insert_item("secret".into(), None).unwrap();
    let key = || Ok([7; 32]);
    db.set_item_sensitive(id, true, key).unwrap();
    let sealed = db.get_item_payload(id).unwrap().1;
    let no_key = || Err("no key".to_string());
    assert_eq!(db.edit_item(id, "new".into(), None, no_key), Err("no key".to_string()));
    assert_eq!(db.get_item_payload(id).unwrap().1, sealed);
    assert_eq!(db.edit_item(id, "  ".into(), None, key), Err("Content cannot be empty".to_string()));
    assert!(db.edit_item(id + 1, "x".into(), None, key).is_err());

    db.edit_item(id, "rotated".into(), Some("Bank".into()), key).unwrap();

    assert!(crate::crypto::is_encrypted(&db.get_item_payload(id).unwrap().1));
    assert_eq!(db.reveal_item(id, key), Ok("rotated".to_string()));
    let item = &db.get_items_by_ids(&[id]).unwrap()[0];
    assert!(item.is_sensitive);
    assert_eq!(item.description.as_deref(), Some("Bank"));
}

#[test]
fn a_secured_entry_is_edited_and_its_loose_copy_is_forgotten() {
    let db = memory_db();
    let id = secured(&db, "hunter2-password", "deploy server");
    // The new password, copied before it is written into the entry.
    let loose = add_text(&db, "rotated-password");
    let other = add_text(&db, "note");

    db.edit_item(id, "rotated-password".into(), Some("deploy server".into()), || Ok(KEY)).unwrap();

    assert_eq!(crate::crypto::decrypt(&KEY, &stored(&db, id)), Ok("rotated-password".to_string()));
    assert!(db.get_items_by_ids(&[loose]).unwrap().is_empty());
    assert_eq!(listed(&db, None), [other]);
    assert_eq!(listed(&db, Some("category:Safe")), [id]);
}

#[test]
fn a_masked_set_of_files_only_changes_its_label() {
    let db = memory_db();
    let id = db.insert_auto_grouped_content("files", r#"["/a"]"#.into(), vec![], false).unwrap();
    let key = || Ok([7; 32]);
    db.set_item_sensitive(id, true, key).unwrap();
    let sealed = stored(&db, id);

    db.edit_item(id, sealed.clone(), Some("Docs".into()), key).unwrap();

    assert_eq!(stored(&db, id), sealed);
    assert_eq!(db.get_items_by_ids(&[id]).unwrap()[0].description.as_deref(), Some("Docs"));
}

#[test]
fn a_refused_rename_changes_nothing() {
    let (dir, db) = on_disk("group-rename-taken");
    let id = db.insert_item("note".into(), None).unwrap();
    db.create_group("Work".into()).unwrap();
    db.create_group("Home".into()).unwrap();
    db.set_category(id, "Work".into()).unwrap();

    assert!(db.rename_group("Work".into(), "Home".into()).is_err());

    let item = db.get_items_by_ids(&[id]).unwrap().remove(0);
    assert_eq!(item.category.as_deref(), Some("Work"));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_secure_group_refuses_images_and_files() {
    let (dir, db) = on_disk("group-refuse");
    db.insert_image("hash", b"png", b"thumb").unwrap();
    let image = db.get_history(None).unwrap()[0].id;
    db.create_group("Vault".into()).unwrap();
    db.set_group_secure("Vault", true).unwrap();

    let refused = db.add_to_group_and_seal(image, "Vault", || Ok([7; 32]));

    assert_eq!(refused, Err("Only text can go into a secure group".to_string()));
    assert!(!db.in_secure_group(image).unwrap());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A database on disk, and whether any of its files still holds `needle`.
fn on_disk(name: &str) -> (std::path::PathBuf, ClipboardDB) {
    let dir = std::env::temp_dir().join(format!("ortu-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = ClipboardDB::from_connection(Connection::open(dir.join("t.db")).unwrap()).unwrap();
    (dir, db)
}

fn holds(dir: &std::path::Path, needle: &str) -> bool {
    ["t.db", "t.db-wal"].iter().any(|name| {
        let bytes = std::fs::read(dir.join(name)).unwrap_or_default();
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
    })
}

#[test]
fn entries_of_the_same_second_are_listed_newest_first() {
    let (dir, db) = on_disk("order");
    let ids: Vec<i64> = (0..5).map(|n| db.insert_item(format!("order {n}"), None).unwrap()).collect();
    for id in &ids {
        db.add_to_group(*id, "Work".into()).unwrap();
    }
    db.conn.lock().unwrap().execute("UPDATE history SET created_at = '2026-01-01 00:00:00'", []).unwrap();
    let newest_first: Vec<i64> = ids.iter().rev().copied().collect();
    for search in [None, Some("order".to_owned()), Some("category:Work".to_owned())] {
        let listed: Vec<i64> = db.get_history(search.clone()).unwrap().iter().map(|i| i.id).collect();
        assert_eq!(listed, newest_first, "{search:?}");
    }
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn masking_an_entry_leaves_no_clear_text_on_disk() {
    let (dir, db) = on_disk("mask");
    let id = labelled(&db, "text", "zebrafish passphrase", "label");
    db.set_raw_and_sensitive(id, "enc:v1:sealed", true).unwrap();
    let leaked = holds(&dir, "zebrafish");
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!leaked, "clear text left on disk");
}

#[test]
fn deleting_an_entry_leaves_no_clear_text_on_disk() {
    let (dir, db) = on_disk("delete");
    let id = labelled(&db, "text", "zebrafish passphrase", "label");
    labelled(&db, "text", "kept entry", "other");
    db.delete_item(id).unwrap();
    let leaked = holds(&dir, "zebrafish");
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!leaked, "clear text left on disk");
}

/// Runs `remove` over an entry already written to the database file.
fn leaves_clear_text(name: &str, remove: impl FnOnce(&ClipboardDB, i64)) -> bool {
    let (dir, db) = on_disk(name);
    let id = labelled(&db, "text", "zebrafish passphrase", "label");
    ClipboardDB::empty_write_ahead_log(&db.conn.lock().unwrap());
    remove(&db, id);
    let leaked = holds(&dir, "zebrafish");
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    leaked
}

#[test]
fn editing_an_entry_leaves_no_old_text_on_disk() {
    assert!(!leaves_clear_text("edit", |db, id| {
        db.update_item(id, "replacement".to_string(), None).unwrap();
    }));
}

#[test]
fn retention_leaves_no_clear_text_on_disk() {
    assert!(!leaves_clear_text("retention", |db, _| {
        labelled(db, "text", "newer entry", "other");
        db.set_setting("retention_max_items", "1").unwrap();
        db.prune_expired().unwrap();
    }));
}

#[test]
fn the_reboot_wipe_leaves_no_clear_text_on_disk() {
    assert!(!leaves_clear_text("reboot", |db, _| {
        db.set_setting("retention_days", "reboot").unwrap();
        assert!(db.clear_ephemeral_on_boot_change("next-boot").unwrap());
    }));
}

#[test]
fn restoring_over_the_history_leaves_no_clear_text_on_disk() {
    assert!(!leaves_clear_text("restore", |db, _| {
        db.restore_from_json(r#"{"version":1,"exported_at":"","history":[],"groups":[]}"#, "replace").unwrap();
    }));
}

#[test]
fn opening_an_older_database_scrubs_what_was_left_behind() {
    let (dir, db) = on_disk("scrub");
    let id = labelled(&db, "text", "zebrafish passphrase", "label");
    {
        // What an earlier version did: no secure delete in the index.
        let conn = db.conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO history_fts(history_fts, rank) VALUES('secure-delete', 0);
             DELETE FROM app_meta WHERE key = 'fts_scrubbed';",
        )
        .unwrap();
        conn.execute("UPDATE history SET raw_content = 'enc:v1:sealed' WHERE id = ?1", params![id])
            .unwrap();
    }
    drop(db);
    assert!(holds(&dir, "zebrafish"), "the leftover was not reproduced");
    let db = ClipboardDB::from_connection(Connection::open(dir.join("t.db")).unwrap()).unwrap();
    let leaked = holds(&dir, "zebrafish");
    let found = db.get_history(Some("label".to_string())).unwrap().len();
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!leaked, "clear text left on disk");
    assert_eq!(found, 1, "the entry is still searchable");
}


fn memory_db() -> ClipboardDB {
    ClipboardDB::from_connection(Connection::open_in_memory().unwrap()).unwrap()
}

fn labelled(db: &ClipboardDB, content_type: &str, content: &str, label: &str) -> i64 {
    let id = db
        .insert_auto_grouped_content(content_type, content.to_string(), vec![], false)
        .unwrap();
    db.conn
        .lock()
        .unwrap()
        .execute("UPDATE history SET description = ?1 WHERE id = ?2", params![label, id])
        .unwrap();
    id
}

fn listed(db: &ClipboardDB, search: Option<&str>) -> Vec<i64> {
    let items = db.get_history(search.map(str::to_string)).unwrap();
    let mut ids: Vec<i64> = items.into_iter().map(|item| item.id).collect();
    ids.sort();
    ids
}

/// A loose entry, one in a user group, and one only auto-classified.
fn with_a_group(db: &ClipboardDB) -> (i64, i64, i64) {
    let add = |content: &str, groups: Vec<(String, f32)>| {
        db.insert_auto_grouped_content("text", content.to_string(), groups, false)
            .unwrap()
    };
    let loose = add("deploy loose", vec![]);
    let grouped = add("deploy grouped", vec![]);
    db.add_to_group(grouped, "Work".to_string()).unwrap();
    let classified = add("deploy classified", vec![("Docker".to_string(), 1.0)]);
    (loose, grouped, classified)
}

#[test]
fn grouped_entries_stay_in_history_by_default() {
    let db = memory_db();
    let (loose, grouped, classified) = with_a_group(&db);
    assert_eq!(listed(&db, None), [loose, grouped, classified]);
    assert_eq!(listed(&db, Some("deploy")), [loose, grouped, classified]);
}

#[test]
fn hiding_grouped_entries_leaves_groups_and_type_filters_alone() {
    let db = memory_db();
    let (loose, grouped, classified) = with_a_group(&db);
    db.set_setting("hide_grouped_entries", "1").unwrap();

    assert_eq!(listed(&db, None), [loose, classified]);
    assert_eq!(listed(&db, Some("deploy")), [loose, classified]);
    assert_eq!(listed(&db, Some("Work")), Vec::<i64>::new());
    assert_eq!(listed(&db, Some("category:Work")), [grouped]);
    assert_eq!(listed(&db, Some("category:Work deploy")), [grouped]);
    assert_eq!(listed(&db, Some("category:Text")), [loose, grouped, classified]);
    // The sidebar still needs everything to count each group.
    assert_eq!(db.query_history(None, false, false).unwrap().len(), 3);
}

#[test]
fn a_type_filter_only_searches_that_type() {
    let db = memory_db();
    let text = labelled(&db, "text", "deploy notes", "");
    let files = labelled(&db, "files", "/tmp/deploy.log", "");
    assert_eq!(listed(&db, Some("category:Text deploy")), [text]);
    assert_eq!(listed(&db, Some("category:Files deploy")), [files]);
}

#[test]
fn groups_with_spaces_in_their_name_can_be_opened_and_searched() {
    let db = memory_db();
    let (_, grouped, _) = with_a_group(&db);
    db.add_to_group(grouped, "Work Servers".to_string()).unwrap();
    assert_eq!(listed(&db, Some("category:Work Servers")), [grouped]);
    assert_eq!(listed(&db, Some("category:Work Servers deploy")), [grouped]);
    assert_eq!(listed(&db, Some("category:Work Servers nothing")), Vec::<i64>::new());
    // A shorter group name that is a prefix of it still works on its own.
    assert_eq!(listed(&db, Some("category:Work deploy")), [grouped]);
}

#[test]
fn a_term_between_slashes_is_a_case_insensitive_regex() {
    let db = memory_db();
    let first = add_text(&db, "Deploy v12");
    let labelled_one = labelled(&db, "text", "other", "release v7");
    add_text(&db, "deploy vNext");
    assert_eq!(listed(&db, Some(r"/v\d+/")), [first, labelled_one]);
    assert_eq!(listed(&db, Some("/^deploy V1/")), [first]);
}

#[test]
fn a_regex_search_matches_category_and_group_names_like_the_normal_search() {
    let db = memory_db();
    let (_, grouped, classified) = with_a_group(&db);
    assert_eq!(listed(&db, Some("/^wor.$/")), [grouped]);
    assert_eq!(listed(&db, Some("/^dock/")), [classified]);
}

#[test]
fn a_regex_search_keeps_the_order_and_limits_only_the_matches() {
    let db = memory_db();
    let pinned = add_text(&db, "match pinned");
    db.toggle_permanent(pinned).unwrap();
    let old = add_text(&db, "match old");
    let newer: Vec<i64> = (0..99).map(|n| add_text(&db, &format!("match {n}"))).collect();
    for n in 0..20 {
        add_text(&db, &format!("unrelated {n}"));
    }
    let ids: Vec<i64> = db
        .get_history(Some("/^match/".into()))
        .unwrap()
        .into_iter()
        .map(|item| item.id)
        .collect();
    let expected: Vec<i64> = std::iter::once(pinned).chain(newer.into_iter().rev()).collect();
    assert_eq!(ids, expected);
    assert!(!ids.contains(&old));
}

#[test]
fn a_regex_search_combines_with_group_and_type_filters() {
    let db = memory_db();
    let (loose, grouped, classified) = with_a_group(&db);
    let files = labelled(&db, "files", "/tmp/deploy.log", "");
    let url = add_text(&db, "https://example.com/deploy");
    assert_eq!(listed(&db, Some("category:Work /dep.oy/")), [grouped]);
    assert_eq!(listed(&db, Some("category:Work /loose/")), Vec::<i64>::new());
    assert_eq!(listed(&db, Some("category:Text /deploy (loose|classified)/")), [loose, classified]);
    // Each path of a file entry is matched on its own.
    assert_eq!(listed(&db, Some("category:Files /^/tmp/.*\\.log$/")), [files]);
    assert_eq!(listed(&db, Some("category:URL /deploy$/")), [url]);
    assert_eq!(listed(&db, Some("category:Images /deploy/")), Vec::<i64>::new());
}

#[test]
fn a_regex_search_respects_hidden_grouped_entries() {
    let db = memory_db();
    let (loose, grouped, classified) = with_a_group(&db);
    db.set_setting("hide_grouped_entries", "1").unwrap();
    assert_eq!(listed(&db, Some("/deploy/")), [loose, classified]);
    assert_eq!(listed(&db, Some("category:Work /deploy/")), [grouped]);
}

#[test]
fn a_regex_search_never_reads_secret_content_but_reads_its_label() {
    let db = memory_db();
    let secret = secured(&db, "hunter2-password", "server login");
    let masked = labelled(&db, "text", "enc:v1:abcdef", "masked token");
    db.set_raw_and_sensitive(masked, "enc:v1:abcdef", true).unwrap();
    let flagged = labelled(&db, "text", "plain-but-sensitive", "");
    db.set_raw_and_sensitive(flagged, "plain-but-sensitive", true).unwrap();

    for search in ["/hunter2/", "/enc:v1/", "/abcdef/", "/plain-but/"] {
        assert_eq!(listed(&db, Some(search)), Vec::<i64>::new(), "{search}");
        let in_group = format!("category:Safe {search}");
        assert_eq!(listed(&db, Some(&in_group)), Vec::<i64>::new(), "{in_group}");
        let in_type = format!("category:Text {search}");
        assert_eq!(listed(&db, Some(&in_type)), Vec::<i64>::new(), "{in_type}");
    }
    assert_eq!(listed(&db, Some("/token/")), [masked]);
    // A secure group's labels only show inside it.
    assert_eq!(listed(&db, Some("/login/")), Vec::<i64>::new());
    assert_eq!(listed(&db, Some("category:Safe /log.n/")), [secret]);
}

#[test]
fn a_regex_search_does_not_read_image_hashes() {
    let db = memory_db();
    db.insert_image("abc123", b"full", b"thumb").unwrap();
    assert_eq!(listed(&db, Some("/abc/")), Vec::<i64>::new());
}

#[test]
fn a_regex_search_only_reads_the_start_of_a_huge_entry() {
    let db = memory_db();
    let filler = "é".repeat(search::REGEX_SCAN_BYTES);
    let early = add_text(&db, &format!("needle {filler}"));
    add_text(&db, &format!("x{filler} needle"));
    assert_eq!(listed(&db, Some("/needle/")), [early]);
}

#[test]
fn an_invalid_pattern_finds_nothing_without_failing() {
    let db = memory_db();
    with_a_group(&db);
    for search in ["/(/", "/[a-/", "category:Work /*/", "category:Text /(/", "/a{1000}{1000}/"] {
        assert_eq!(listed(&db, Some(search)), Vec::<i64>::new(), "{search}");
    }
    assert!(is_invalid_regex("/(/"));
    assert!(!is_invalid_regex("/(a)/"));
    assert!(!is_invalid_regex("/(unfinished"));
}

#[test]
fn a_search_not_closed_by_a_slash_stays_plain_text() {
    let db = memory_db();
    let path = add_text(&db, "/home/rafa/file.txt");
    let comment = add_text(&db, "// note");
    assert_eq!(listed(&db, Some("/home/rafa/file")), [path]);
    assert_eq!(listed(&db, Some("category:Text /home/rafa/f")), [path]);
    // Not a regex that matches everything.
    assert_eq!(listed(&db, Some("category:Text //")), [comment]);
    assert!(listed(&db, Some("/")).contains(&path));
}

const KEY: [u8; 32] = [7; 32];

fn add_text(db: &ClipboardDB, content: &str) -> i64 {
    db.insert_auto_grouped_content("text", content.to_string(), vec![], false)
        .unwrap()
}

fn stored(db: &ClipboardDB, id: i64) -> String {
    db.get_item_payload(id).unwrap().1
}

fn secured(db: &ClipboardDB, content: &str, label: &str) -> i64 {
    let id = labelled(db, "text", content, label);
    db.add_to_group(id, "Safe".to_string()).unwrap();
    db.set_group_secure("Safe", true).unwrap();
    db.seal_secure_items(&KEY).unwrap();
    id
}

#[test]
fn entries_of_a_secure_group_are_encrypted_and_only_listed_inside_it() {
    let db = memory_db();
    let loose = add_text(&db, "deploy loose");
    let secret = secured(&db, "hunter2-password", "deploy server");

    assert!(crate::crypto::is_encrypted(&stored(&db, secret)));
    assert_eq!(crate::crypto::decrypt(&KEY, &stored(&db, secret)).unwrap(), "hunter2-password");
    assert_eq!(listed(&db, None), [loose]);
    assert_eq!(listed(&db, Some("deploy")), [loose]);
    assert_eq!(listed(&db, Some("--")), Vec::<i64>::new());
    assert_eq!(listed(&db, Some("category:Text")), [loose]);
    assert_eq!(listed(&db, Some("category:Safe")), [secret]);
    assert_eq!(listed(&db, Some("category:Safe server")), [secret]);
    // The ciphertext is not searchable.
    assert_eq!(listed(&db, Some("category:Safe enc")), Vec::<i64>::new());
    assert_eq!(db.secure_groups().unwrap(), ["Safe"]);
}

#[test]
fn a_secured_entry_without_description_is_listed_in_its_group() {
    let db = memory_db();
    let secret = add_text(&db, "hunter2-password");
    db.add_to_group(secret, "Safe".to_string()).unwrap();
    db.set_group_secure("Safe", true).unwrap();
    db.seal_secure_items(&KEY).unwrap();

    assert_eq!(listed(&db, Some("category:Safe")), [secret]);
    assert_eq!(listed(&db, Some("category:Safe hunter2")), Vec::<i64>::new());
}

#[test]
fn the_preview_gets_the_full_image_not_the_thumbnail() {
    let db = memory_db();
    let image = db.insert_image("hash", b"full", b"thumb").unwrap();
    let text = add_text(&db, "not an image");

    assert_eq!(db.get_item_image(image).unwrap(), b"full");
    assert!(db.get_item_image(text).is_err());
}

#[test]
fn copying_a_secured_text_again_is_recognised() {
    let db = memory_db();
    secured(&db, "  hunter2-password\n", "");
    assert!(db.is_secured_text("hunter2-password", &KEY).unwrap());
    assert!(!db.is_secured_text("something else", &KEY).unwrap());
}

#[test]
fn securing_removes_loose_clear_duplicates() {
    let db = memory_db();
    let duplicate = add_text(&db, "hunter2-password");
    // Same text saved a second time, as an import would do.
    db.conn.lock().unwrap().execute(
        "INSERT INTO history (content_type, raw_content) VALUES ('text', 'hunter2-password')", [],
    ).unwrap();
    let copy: i64 = db.conn.lock().unwrap().last_insert_rowid();
    db.add_to_group(copy, "Safe".to_string()).unwrap();
    db.set_group_secure("Safe", true).unwrap();
    db.seal_secure_items(&KEY).unwrap();
    assert!(db.get_item_payload(duplicate).is_err());
    assert!(crate::crypto::is_encrypted(&stored(&db, copy)));
}

#[test]
fn securing_removes_loose_duplicates_that_differ_only_in_surrounding_whitespace() {
    let db = memory_db();
    let duplicate = add_text(&db, "hunter2-password");
    secured(&db, "hunter2-password\r\n", "");
    assert!(db.get_item_payload(duplicate).is_err());
}

#[test]
fn merging_keeps_entries_that_share_a_text_but_not_a_label() {
    let db = memory_db();
    let unlabelled = add_text(&db, "shared-password");
    let item = |label: &str| format!(
        r#"{{"id": 0, "content_type": "text", "raw_content": "shared-password", "category": null, "groups": ["Pass"], "is_permanent": false, "created_at": "2026-12-06 21:43:53", "description": "{label}", "is_manual": false, "is_sensitive": false}}"#
    );
    db.restore_from_json(
        &format!(
            r#"{{"history": [{}, {}, {}], "groups": [{{"id": 0, "name": "Pass", "is_system": false}}], "exported_at": "2026-12-06 21:43:55"}}"#,
            item("mail"), item("bank"), item("bank")
        ),
        "merge",
    )
    .unwrap();
    let mut labels: Vec<_> = db
        .query_history(Some("category:Pass".into()), false, true)
        .unwrap()
        .into_iter()
        .map(|i| (i.description.unwrap_or_default(), i.id == unlabelled))
        .collect();
    labels.sort();
    // The unlabelled copy takes the first label instead of being doubled.
    assert_eq!(labels, [("bank".to_string(), false), ("mail".to_string(), true)]);
}

#[test]
fn counts_cover_every_entry_and_match_what_the_filters_list() {
    let db = memory_db();
    secured(&db, "hunter2-password", "");
    // Imported rows have no category, and there are more than one list page.
    {
        let conn = db.conn.lock().unwrap();
        for i in 0..150 {
            let text = if i < 20 { format!("https://example.com/{i}") } else { format!("note {i}") };
            conn.execute("INSERT INTO history (content_type, raw_content) VALUES ('text', ?1)", [text]).unwrap();
        }
    }
    let grouped = add_text(&db, "kept");
    db.add_to_group(grouped, "Work".to_string()).unwrap();

    let counts = db.sidebar_counts().unwrap();
    assert_eq!((counts.all, counts.text, counts.url), (151, 151, 20));
    assert_eq!((counts.images, counts.files), (0, 0));
    assert_eq!(counts.groups["Work"], 1);
    assert_eq!(counts.groups["Safe"], 1);

    db.set_setting("hide_grouped_entries", "1").unwrap();
    let counts = db.sidebar_counts().unwrap();
    assert_eq!((counts.all, counts.text), (150, 151));
}

#[test]
fn securing_leaves_no_clear_text_in_the_database_files() {
    let dir = std::env::temp_dir().join(format!("ortu-seal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("seal.db");
    let db = ClipboardDB::from_connection(Connection::open(&path).unwrap()).unwrap();
    secured(&db, "zebrafish-quartz-passphrase", "label");
    let leaked = ["seal.db", "seal.db-wal"].iter().any(|name| {
        let bytes = std::fs::read(dir.join(name)).unwrap_or_default();
        let found = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        found(b"zebrafish") || found(b"quartz") || found(b"passphrase")
    });
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!leaked, "clear text left on disk");
}

#[test]
fn a_restore_that_cannot_encrypt_changes_nothing() {
    let (dir, db) = on_disk("restore-keyless");
    db.insert_item("mine".into(), None).unwrap();
    let file = dir.join("backup.json");
    std::fs::write(&file, r#"{"history": [{"id": 0, "content_type": "text", "raw_content": "imported-secret", "category": null, "groups": ["Pass"], "is_permanent": false, "created_at": "2026-12-06 21:43:53", "description": null, "is_manual": false, "is_sensitive": false}], "groups": [{"id": 0, "name": "Pass", "is_system": false, "is_secure": true}], "exported_at": "x"}"#).unwrap();
    let no_key = || Err("no key".to_string());
    for mode in ["merge", "replace"] {
        assert_eq!(db.restore_from_file(&file, mode, no_key), Err("no key".to_string()));
        assert_eq!(contents(&db), ["mine"]);
        assert!(db.get_categories().unwrap().is_empty());
    }
    // A secure group already here needs the key too, but not once a replace drops it.
    db.create_group("Vault".into()).unwrap();
    db.set_group_secure("Vault", true).unwrap();
    let plain = dir.join("plain.json");
    std::fs::write(&plain, r#"{"history": [], "groups": [], "exported_at": "x"}"#).unwrap();
    assert_eq!(db.restore_from_file(&plain, "merge", no_key), Err("no key".to_string()));
    db.restore_from_file(&plain, "replace", || panic!("no key needed")).unwrap();
    assert!(contents(&db).is_empty());

    db.restore_from_file(&file, "merge", || Ok([7; 32])).unwrap();
    let inside = listed(&db, Some("category:Pass"));
    assert!(crate::crypto::is_encrypted(&stored(&db, inside[0])));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_backup_file_holds_the_same_json_and_never_a_sealed_text_in_clear() {
    let (dir, db) = on_disk("backup-file");
    let id = db.insert_item("hunter2".into(), None).unwrap();
    db.set_item_sensitive(id, true, || Ok([7; 32])).unwrap();
    let file = dir.join("backup.json");
    db.backup_to_file(&file, Some(vec![])).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    let expected = db.get_all_data_json(Some(vec![])).unwrap();
    let undated = |json: &str| json.split("\"exported_at\"").next().unwrap().to_owned();
    assert_eq!(undated(&written), undated(&expected));
    assert!(!written.contains("hunter2"));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_backup_with_a_password_is_unreadable_and_restores_with_it() {
    let (dir, db) = on_disk("backup-password");
    db.insert_item("alpha-clear".into(), None).unwrap();
    let id = db.insert_item("hunter2".into(), None).unwrap();
    db.set_item_sensitive(id, true, || Ok([7; 32])).unwrap();
    db.create_group("Work".into()).unwrap();
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("open sesame"), || Ok([7; 32])).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(crate::crypto::is_protected_backup(&written));
    assert!(!written.contains("alpha-clear") && !written.contains("Work") && !written.contains("hunter2"));
    // Into an empty database, as on another machine.
    let (other_dir, other) = on_disk("backup-password-other");
    other.restore_from_file_with(&file, "merge", || Ok([9; 32]), Some("open sesame")).unwrap();
    assert!(contents(&other).contains(&"alpha-clear".to_string()));
    assert_eq!(other.get_categories().unwrap(), ["Work"]);
    drop((db, other));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other_dir).unwrap();
}

#[test]
fn a_backup_can_hold_only_the_entries_in_no_group_or_those_plus_some_groups() {
    let db = ClipboardDB::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    for (text, group) in [("loose", None), ("also loose", None), ("at work", Some("Work")), ("at home", Some("Home"))] {
        let id = db.insert_item(text.into(), None).unwrap();
        if let Some(group) = group {
            db.create_group(group.into()).unwrap();
            db.add_to_group(id, group.into()).unwrap();
        }
    }
    let read = |groups: Option<Vec<String>>, ungrouped: bool| {
        let backup: BackupData = serde_json::from_str(&db.get_data_json(groups, ungrouped).unwrap()).unwrap();
        let mut texts: Vec<String> = backup.history.into_iter().map(|i| i.raw_content).collect();
        texts.sort();
        let mut groups: Vec<String> = backup.groups.into_iter().map(|g| g.name).collect();
        groups.sort();
        (texts, groups)
    };
    // Only what is in no group, and no group at all.
    assert_eq!(read(Some(vec![]), true), (vec!["also loose".to_string(), "loose".to_string()], Vec::<String>::new()));
    // Those and a group, with only that group's definition.
    let (texts, groups) = read(Some(vec!["Work".into()]), true);
    assert_eq!(texts, ["also loose", "at work", "loose"]);
    assert_eq!(groups, ["Work"]);
    // What already worked: a group alone, and everything.
    assert_eq!(read(Some(vec!["Home".into()]), false).0, ["at home"]);
    assert_eq!(read(Some(vec![]), false).0.len(), 4);
    assert_eq!(read(None, false).1, ["Home", "Work"]);
}

#[test]
fn a_protected_backup_carries_the_encrypted_entries_to_another_machine() {
    let (dir, db) = on_disk("portable-a");
    let id = db.insert_item("hunter2".into(), None).unwrap();
    db.set_item_sensitive(id, true, || Ok([7; 32])).unwrap();
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("pw"), || Ok([7; 32])).unwrap();
    let (other_dir, other) = on_disk("portable-b");
    other.restore_from_file_with(&file, "merge", || Ok([9; 32]), Some("pw")).unwrap();
    let arrived = listed(&other, None);
    assert_eq!(arrived.len(), 1);
    let kept = stored(&other, arrived[0]);
    assert!(crate::crypto::is_encrypted(&kept));
    // Sealed again with the key of the machine it landed on, so it reads there.
    assert_eq!(crate::crypto::decrypt(&[9; 32], &kept).as_deref(), Ok("hunter2"));
    drop((db, other));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other_dir).unwrap();
}

#[test]
fn restoring_a_protected_backup_on_the_same_machine_does_not_duplicate_encrypted_entries() {
    let (dir, db) = on_disk("portable-same");
    let id = db.insert_item("hunter2".into(), None).unwrap();
    db.set_item_sensitive(id, true, || Ok([7; 32])).unwrap();
    db.insert_item("plain".into(), None).unwrap();
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("pw"), || Ok([7; 32])).unwrap();
    for _ in 0..2 {
        db.restore_from_file_with(&file, "merge", || Ok([7; 32]), Some("pw")).unwrap();
    }
    let ids = listed(&db, None);
    assert_eq!(ids.len(), 2);
    let sealed: Vec<String> = ids.iter().map(|id| stored(&db, *id)).filter(|c| crate::crypto::is_encrypted(c)).collect();
    assert_eq!(sealed.len(), 1);
    assert_eq!(crate::crypto::decrypt(&[7; 32], &sealed[0]).as_deref(), Ok("hunter2"));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_merged_secret_takes_the_entry_with_the_same_label_before_an_unlabelled_one() {
    let (dir, source) = on_disk("portable-label-a");
    let from = labelled(&source, "text", "hunter2", "bank");
    source.set_item_sensitive(from, true, || Ok([3; 32])).unwrap();
    let file = dir.join("protected.json");
    source.backup_to_file_with(&file, Some(vec![]), Some("pw"), || Ok([3; 32])).unwrap();
    let (other_dir, other) = on_disk("portable-label-b");
    // Two sealed copies of the same secret, as a restore of older backups can leave.
    let mut ids = Vec::new();
    for label in ["", "bank"] {
        let sealed = crate::crypto::encrypt(&[7; 32], "hunter2").unwrap();
        let conn = other.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO history (content_type, raw_content, is_permanent, created_at, description, is_manual, is_sensitive)
             VALUES ('text', ?1, 0, '2026-12-06 21:43:53', ?2, 0, 1)",
            params![sealed, label],
        )
        .unwrap();
        ids.push(conn.last_insert_rowid());
    }
    let (bare, named) = (ids[0], ids[1]);
    other.restore_from_file_with(&file, "merge", || Ok([7; 32]), Some("pw")).unwrap();
    let items = other.get_history(None).unwrap();
    assert_eq!(items.len(), 2);
    let label = |id: i64| items.iter().find(|i| i.id == id).unwrap().description.clone().unwrap_or_default();
    assert_eq!((label(bare).as_str(), label(named).as_str()), ("", "bank"));
    drop((source, other));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other_dir).unwrap();
}

#[test]
fn a_secure_group_travels_in_a_protected_backup_and_stays_secure() {
    let (dir, db) = on_disk("portable-secure");
    secured(&db, "zebrafish-quartz", "bank");
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("pw"), || Ok(KEY)).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("zebrafish") && !written.contains("Safe") && !written.contains("bank"));
    let (other_dir, other) = on_disk("portable-secure-b");
    other.restore_from_file_with(&file, "merge", || Ok([9; 32]), Some("pw")).unwrap();
    let inside = listed(&other, Some("category:Safe"));
    assert_eq!(inside.len(), 1);
    assert_eq!(crate::crypto::decrypt(&[9; 32], &stored(&other, inside[0])).as_deref(), Ok("zebrafish-quartz"));
    assert_eq!(other.secure_groups().unwrap(), ["Safe"]);
    drop((db, other));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other_dir).unwrap();
}

#[test]
fn an_entry_that_this_key_cannot_open_stops_a_protected_backup_before_a_file_is_written() {
    let (dir, db) = on_disk("portable-wrong-key");
    let id = db.insert_item("hunter2".into(), None).unwrap();
    db.set_item_sensitive(id, true, || Ok([7; 32])).unwrap();
    let file = dir.join("protected.json");
    let failed = db.backup_to_file_with(&file, Some(vec![]), Some("pw"), || Ok([1; 32]));
    assert_eq!(failed, Err("an encrypted entry cannot be read with this machine's key".to_string()));
    assert!(!file.exists());
    // Without a password nothing is opened, so the same backup still works.
    db.backup_to_file_with(&file, Some(vec![]), None, || panic!("no key needed")).unwrap();
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_protected_backup_with_nothing_encrypted_never_asks_for_a_key() {
    let (dir, db) = on_disk("portable-no-key");
    db.insert_item("plain".into(), None).unwrap();
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("pw"), || panic!("no key needed")).unwrap();
    let (other_dir, other) = on_disk("portable-no-key-b");
    other.restore_from_file_with(&file, "merge", || panic!("no key needed"), Some("pw")).unwrap();
    assert_eq!(contents(&other), ["plain"]);
    drop((db, other));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other_dir).unwrap();
}

#[test]
fn a_protected_backup_with_no_or_a_wrong_password_changes_nothing() {
    let (dir, db) = on_disk("restore-password");
    db.insert_item("alpha".into(), None).unwrap();
    let file = dir.join("protected.json");
    db.backup_to_file_with(&file, Some(vec![]), Some("right"), || Ok([7; 32])).unwrap();
    db.insert_item("mine".into(), None).unwrap();
    let before = contents(&db);
    let no_key = || -> Result<[u8; 32], String> { panic!("the key is not needed before the password") };
    for mode in ["merge", "replace"] {
        let missing = db.restore_from_file_with(&file, mode, no_key, None).unwrap_err();
        assert_eq!(missing, "this backup is protected by a password");
        let wrong = db.restore_from_file_with(&file, mode, no_key, Some("wrong")).unwrap_err();
        assert_eq!(wrong, "wrong password, or the file is damaged");
        assert_eq!(contents(&db), before);
    }
    // The old entry point cannot open it either, and says why.
    let old = db.restore_from_file(&file, "merge", no_key).unwrap_err();
    assert_eq!(old, "this backup is protected by a password");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_plain_backup_still_restores_and_ignores_a_password_typed_for_it() {
    let (dir, db) = on_disk("restore-plain-password");
    db.insert_item("alpha".into(), None).unwrap();
    let file = dir.join("plain.json");
    db.backup_to_file_with(&file, Some(vec![]), None, || panic!("no key needed")).unwrap();
    assert!(!crate::crypto::is_protected_backup(&std::fs::read_to_string(&file).unwrap()));
    db.restore_from_file_with(&file, "replace", || Ok([7; 32]), Some("unneeded")).unwrap();
    assert_eq!(contents(&db), ["alpha"]);
    assert_eq!(db.backup_to_file_with(&file, Some(vec![]), Some(""), || panic!("no key needed")), Err("the password is empty".to_string()));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_secure_flag_on_a_system_group_of_a_backup_still_seals_the_local_group() {
    let (dir, db) = on_disk("restore-system-flag");
    let id = db.insert_item("mine".into(), None).unwrap();
    db.create_group("Pass".into()).unwrap();
    db.add_to_group(id, "Pass".into()).unwrap();
    let file = dir.join("backup.json");
    std::fs::write(&file, r#"{"history": [], "groups": [{"id": 0, "name": "Pass", "is_system": true, "is_secure": true}], "exported_at": "x"}"#).unwrap();

    db.restore_from_file(&file, "merge", || Ok([7; 32])).unwrap();

    assert!(crate::crypto::is_encrypted(&stored(&db, id)));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_restored_backup_keeps_its_secure_groups() {
    let db = memory_db();
    db.restore_from_json(
        r#"{"history": [{"id": 0, "content_type": "text", "raw_content": "imported-secret", "category": null, "groups": ["Pass"], "is_permanent": false, "created_at": "2026-12-06 21:43:53", "description": "mail", "is_manual": false, "is_sensitive": false}], "groups": [{"id": 0, "name": "Pass", "is_system": false, "is_secure": true}], "exported_at": "2026-12-06 21:43:55"}"#,
        "merge",
    )
    .unwrap();
    db.seal_secure_items(&KEY).unwrap();
    assert_eq!(db.secure_groups().unwrap(), ["Pass"]);
    assert_eq!(listed(&db, None), Vec::<i64>::new());
    let inside = listed(&db, Some("category:Pass"));
    assert!(crate::crypto::is_encrypted(&stored(&db, inside[0])));
    assert!(db.get_all_data_json(None).unwrap().contains("\"is_secure\": true"));
}

#[test]
fn hidden_entries_do_not_use_up_the_list_limit() {
    let db = memory_db();
    let add = |content: String| {
        db.insert_auto_grouped_content("text", content, vec![], false)
            .unwrap()
    };
    let loose = add("old loose entry".to_string());
    for n in 0..101 {
        let id = add(format!("grouped {n}"));
        db.add_to_group(id, "Work".to_string()).unwrap();
    }
    db.set_setting("hide_grouped_entries", "1").unwrap();
    assert_eq!(listed(&db, None), [loose]);
}

#[test]
fn hiding_also_applies_when_the_search_has_no_words() {
    let db = memory_db();
    let add = |content: &str| {
        db.insert_auto_grouped_content("text", content.to_string(), vec![], false)
            .unwrap()
    };
    let loose = add("a -- b");
    let grouped = add("c -- d");
    db.add_to_group(grouped, "Work".to_string()).unwrap();
    db.set_setting("hide_grouped_entries", "1").unwrap();
    assert_eq!(listed(&db, Some("--")), [loose]);
}

fn found(db: &ClipboardDB, search: &str) -> Vec<i64> {
    let items = db.get_history(Some(search.to_string())).unwrap();
    items.into_iter().map(|item| item.id).collect()
}

fn contents(db: &ClipboardDB) -> Vec<String> {
    let mut all: Vec<String> = db
        .get_history(None)
        .unwrap()
        .into_iter()
        .map(|item| item.raw_content)
        .collect();
    all.sort();
    all
}

#[test]
fn search_matches_the_description() {
    let db = memory_db();
    let id = labelled(&db, "text", "hunter2", "office router");
    assert_eq!(found(&db, "router"), vec![id]);
}

#[test]
fn type_filters_search_the_description() {
    let db = memory_db();
    let text = labelled(&db, "text", "abc", "wanted note");
    let image = labelled(&db, "image", "0f0f", "wanted shot");
    let files = labelled(&db, "files", "[\"/tmp/a\"]", "wanted file");
    assert_eq!(found(&db, "group:images wanted"), vec![image]);
    assert_eq!(found(&db, "group:files wanted"), vec![files]);
    assert_eq!(found(&db, "group:text wanted"), vec![text]);

    let url = labelled(&db, "text", "https://example.com", "dashboard");
    assert_eq!(found(&db, "group:url dashboard"), vec![url]);
    assert_eq!(found(&db, "group:url example"), vec![url]);
    assert!(found(&db, "group:url wanted").is_empty());
}

#[test]
fn history_survives_a_reboot_by_default() {
    let db = memory_db();
    db.insert_item("kept".to_string(), None).unwrap();
    db.clear_ephemeral_on_boot_change("boot-1").unwrap();
    db.clear_ephemeral_on_boot_change("boot-2").unwrap();
    assert_eq!(contents(&db), ["kept"]);
}

#[test]
fn max_items_drops_the_oldest_as_soon_as_a_new_one_arrives() {
    let db = memory_db();
    db.set_setting("retention_max_items", "2").unwrap();
    db.add_manual_item("pinned".to_string(), None, None).unwrap();
    for content in ["first", "second", "third"] {
        db.insert_item(content.to_string(), None).unwrap();
    }
    assert_eq!(contents(&db), ["pinned", "second", "third"]);
}

#[test]
fn an_image_and_its_bytes_are_stored_together_and_rotate_together() {
    let db = memory_db();
    db.set_setting("retention_max_items", "1").unwrap();

    db.insert_image("hash-1", b"png", b"thumb").unwrap();
    assert_eq!(db.get_blob("hash-1").unwrap(), b"png");
    assert_eq!(contents(&db), ["hash-1"]);

    db.insert_item("newer".to_string(), None).unwrap();
    assert!(db.get_blob("hash-1").is_err());
    assert_eq!(contents(&db), ["newer"]);
}

/// The shape written by scripts/copyq-to-ortu.js.
#[test]
fn imports_a_copyq_export_with_its_label_and_group() {
    let db = memory_db();
    db.restore_from_json(
        r#"{"history": [{"id": 0, "content_type": "text", "raw_content": "ssh deploy@example", "category": null, "groups": ["Work"], "is_permanent": false, "created_at": "2026-12-06 21:43:53", "description": "deploy server infra", "is_manual": false, "is_sensitive": false}], "groups": [{"id": 0, "name": "Work", "is_system": false}], "exported_at": "2026-12-06 21:43:55"}"#,
        "merge",
    )
    .unwrap();

    let items = db.get_history(Some("deploy server".to_string())).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].raw_content, "ssh deploy@example");
    assert_eq!(items[0].groups, ["Work"]);

    // Grouped entries are not rotated out by the max-items limit.
    db.set_setting("retention_max_items", "1").unwrap();
    db.insert_item("a".to_string(), None).unwrap();
    db.insert_item("b".to_string(), None).unwrap();
    assert_eq!(contents(&db), ["b", "ssh deploy@example"]);
}
