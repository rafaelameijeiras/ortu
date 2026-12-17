use std::cell::RefCell;

use super::*;
use super::presentation::{FILE_PICTURES, FILE_PICTURE_MAX, code_language, relative, section, url_parts};
use chrono::TimeZone;

#[test]
fn a_file_card_gets_a_picture_only_from_a_small_image_file() {
    let dir = std::env::temp_dir().join(format!("ortu-rune-popup-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (small, big, note) = (dir.join("a.PNG"), dir.join("b.jpg"), dir.join("c.txt"));
    std::fs::write(&small, [1, 2, 3]).unwrap();
    std::fs::write(&big, vec![0; FILE_PICTURE_MAX as usize + 1]).unwrap();
    std::fs::write(&note, "x").unwrap();
    let card = |paths: &[&std::path::Path]| {
        let lines: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        Entry { files: true, preview: Preview::Text(lines.join("\n")), ..Entry::default() }
    };
    let mut read = 0;
    assert_eq!(file_picture(&card(&[&note, &small]), &mut read), Some(vec![1, 2, 3]));
    assert_eq!(file_picture(&card(&[&big]), &mut read), None);
    assert_eq!(file_picture(&card(&[&note]), &mut read), None);
    assert_eq!(file_picture(&card(&[&dir.join("missing.png")]), &mut read), None);
    let text = Entry { files: false, preview: Preview::Text(small.display().to_string()), ..Entry::default() };
    assert_eq!(file_picture(&text, &mut read), None);
    read = FILE_PICTURES;
    assert_eq!(file_picture(&card(&[&small]), &mut read), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

use std::rc::Rc;

use chrono::Utc;
use rune::{Env, Mods, Runtime};

use crate::popup_app;

/// A popup and its main window over a database of their own, linked as when running.
/// Nothing here reaches the clipboard: the window's copier only notes what it was asked.
struct Windows {
    dir: PathBuf,
    db: Arc<ClipboardDB>,
    popup: Runtime<Popup>,
    main: Runtime<Main>,
    copied: Rc<RefCell<Vec<i64>>>,
    written: Rc<RefCell<Vec<(String, bool)>>>,
    // Drop the database and runtimes before removing their files, even on panic.
    temp: tempfile::TempDir,
}

impl Windows {
    fn open(name: &str, fill: impl FnOnce(&ClipboardDB)) -> Windows {
        // macOS puts TMPDIR under /var, which the real file picker path validation rejects.
        let mut builder = tempfile::Builder::new();
        builder.prefix(name);
        let temp = if cfg!(target_os = "macos") {
            builder.tempdir_in("/tmp")
        } else {
            builder.tempdir()
        }.unwrap();
        let dir = temp.path().to_owned();
        let db = Arc::new(ClipboardDB::open(Some(&dir)).unwrap());
        fill(&db);
        let build = popup_app(dir.clone(), db.clone(), None);
        let handle = build.handle();
        let mut popup = build.headless_runtime(crate::SIZE, Env::new(true, 1.0));
        popup.state.refresh();
        popup.frame(0.0);
        let build = app(dir.clone(), db.clone(), handle, Vec::new(), false, None);
        popup.state.main_view = Some(build.handle());
        let mut main = build.headless_runtime(SIZE, Env::new(true, 1.0));
        let copied: Rc<RefCell<Vec<i64>>> = Rc::default();
        let seen = copied.clone();
        main.state.copier = Box::new(move |id| {
            seen.borrow_mut().push(id);
            Ok(())
        });
        let written: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
        let seen = written.clone();
        main.state.writer = Box::new(move |text, secret| {
            seen.borrow_mut().push((text, secret));
            Ok(())
        });
        main.frame(0.0);
        Windows { dir, db, popup, main, copied, written, temp }
    }

    /// Lets both windows take what the other sent.
    fn settle(&mut self) {
        for _ in 0..2 {
            self.main.frame(1.0 / 60.0);
            self.popup.frame(1.0 / 60.0);
        }
        self.main.frame(1.0);
    }

    fn wait_for_transfer(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while self.main.state.busy.is_some() {
            assert!(std::time::Instant::now() < deadline, "transfer did not finish");
            std::thread::sleep(Duration::from_millis(5));
            self.settle();
        }
        // The job can finish after the popup's last frame: let it hear of it.
        self.settle();
    }

    fn click(&mut self, key: &str) {
        self.main.click(key);
        self.settle();
        if key == "transfer-restore" {
            self.wait_for_transfer();
        }
    }

    fn press(&mut self, key: Key, mods: Mods) {
        self.main.key(KeyEvent { key, mods });
        self.settle();
    }

    fn plain(&mut self, key: Key) {
        self.press(key, Mods::default());
    }

    fn ctrl(&mut self, c: char) {
        self.press(Key::Command(c), crate::keymap::primary());
    }

    fn ctrl_enter(&mut self) {
        self.press(Key::Enter, crate::keymap::primary());
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.plain(Key::Text(c.to_string()));
        }
    }

    fn texts(&self) -> Vec<String> {
        self.main.elements().into_iter().filter_map(|e| e.text).collect()
    }

    fn shows(&self, wanted: &str) -> bool {
        self.texts().iter().any(|t| t == wanted)
    }

    fn id(&self, content: &str) -> i64 {
        self.db.get_history(None).unwrap().iter().find(|i| i.raw_content == content).unwrap().id
    }

    fn ids(&self) -> Vec<i64> {
        self.main.state.list.entries.iter().map(|e| e.id).collect()
    }

    fn close(self) {
        drop((self.popup, self.main, self.db));
        self.temp.close().unwrap();
    }
}

fn history(w: &Windows) -> Vec<ortu_core::db::ClipboardItem> {
    let mut items = w.db.get_history(None).unwrap();
    items.sort_by_key(|i| i.id);
    items
}

fn raw(w: &Windows, id: i64) -> String {
    w.db.get_item_payload(id).unwrap().1
}

/// Whether any database file holds the words in clear.
fn on_disk(w: &Windows, words: &str) -> bool {
    std::fs::read_dir(&w.dir).unwrap().any(|file| {
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        bytes.windows(words.len()).any(|part| part == words.as_bytes())
    })
}

fn shows_text(w: &Windows, part: &str) -> bool {
    w.texts().iter().any(|t| t.contains(part))
}

/// One masked entry, encrypted with the key of this window's own directory.
fn masked(name: &str) -> (Windows, i64) {
    let mut w = Windows::open(name, |db| {
        db.insert_item("hunter2".into(), None).unwrap();
        db.insert_item("beta".into(), None).unwrap();
    });
    let id = w.id("hunter2");
    w.click(&format!("mask-{id}"));
    (w, id)
}

impl Windows {
    /// Answers the file dialog the window is waiting on, as if `path` had been chosen.
    fn choose(&mut self, path: Option<PathBuf>) {
        self.main.resolve_file_dialog(path).unwrap();
        self.settle();
        self.wait_for_transfer();
    }

    fn asked(&self) -> Option<(rune::FileDialogKind, Option<String>, Vec<(String, Vec<String>)>)> {
        self.main.file_dialog().map(|(kind, o)| (kind, o.file_name.clone(), o.filters.clone()))
    }

    fn menu(&mut self, item: &str) {
        self.click("more");
        self.click(item);
    }
}

fn filter_of(name: &str, extension: &str) -> Vec<(String, Vec<String>)> {
    vec![(name.to_owned(), vec![extension.to_owned()])]
}

fn contents(w: &Windows) -> Vec<String> {
    let mut all: Vec<String> = history(w).into_iter().map(|i| i.raw_content).collect();
    all.sort();
    all
}

/// A backup of one entry, `new`, in a group `Moved`, written as the app writes it.
fn backup_file(w: &Windows, secure: bool) -> PathBuf {
    let path = w.dir.join("incoming.json");
    let json = format!(
        r#"{{"history": [{{"id": 0, "content_type": "text", "raw_content": "new", "category": null, "groups": ["Moved"], "is_permanent": false, "created_at": "2026-12-06 21:43:53", "description": null, "is_manual": false, "is_sensitive": false}}], "groups": [{{"id": 0, "name": "Moved", "is_system": false, "is_secure": {secure}}}], "exported_at": "x"}}"#
    );
    std::fs::write(&path, json).unwrap();
    path
}

fn two_groups(name: &str) -> Windows {
    Windows::open(name, |db| {
        for (text, group) in [("at work", "Work"), ("at home", "Home")] {
            let id = db.insert_item(text.into(), None).unwrap();
            db.create_group(group.into()).unwrap();
            db.add_to_group(id, group.into()).unwrap();
        }
    })
}

#[test]
fn the_more_menu_offers_backup_restore_and_the_text_export_above_snippets() {
    let mut w = Windows::open("transfer-menu", |_| {});
    w.click("more");
    let texts = w.texts();
    let at = |label: &str| texts.iter().position(|t| t == label).unwrap_or_else(|| panic!("no {label}"));
    assert!(at("Backup") < at("Restore") && at("Restore") < at("Export All (.txt)") && at("Export All (.txt)") < at("Snippets"));
    w.close();
}

#[test]
fn transfer_keeps_ui_responsive() {
    use std::sync::mpsc;
    let mut w = two_groups("transfer-busy");
    w.menu("menu-backup");
    let (entered, started) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let original = w.db.clone();
    let ui = std::thread::current().id();
    w.main.state.run_transfer("Exporting…", move |db| {
        entered.send((std::thread::current().id(), std::ptr::eq(db, original.as_ref()))).unwrap();
        blocked.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())
    }, |s, result| {
        result.unwrap();
        s.close_transfer();
    });
    let (worker, shared) = started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_ne!(worker, ui);
    assert!(!shared, "the worker must not hold the UI's database mutex");
    // A second submission must not start another worker or change the status.
    let duplicate = w.dir.join("duplicate.json");
    w.main.state.backup(Ok(Some(duplicate.clone())));
    assert_eq!(w.main.state.busy, Some("Exporting…"));
    w.main.state.me.update(|s, _| s.notify("UI event processed"));
    w.plain(Key::Escape);
    assert!(w.shows("UI event processed") && w.shows("Exporting…"));
    assert!(w.main.state.transfer.is_some());
    assert_eq!(w.main.request_close(), rune::CloseResponse::Defer);
    release.send(()).unwrap();
    w.wait_for_transfer();
    assert!(!duplicate.exists() && !w.shows("Exporting…"));
    assert!(w.main.state.transfer.is_none());
    w.close();
}

#[test]
fn transfer_error_allows_retry() {
    let mut w = two_groups("transfer-retry");
    w.menu("menu-backup");
    w.click("transfer-go");
    // A directory cannot be replaced with a file. This fails on the worker.
    w.choose(Some(w.dir.clone()));
    assert!(shows_text(&w, "Export failed") && w.shows("Export Data"));
    w.click("transfer-go");
    let file = w.dir.join("retry.json");
    w.choose(Some(file.clone()));
    assert!(file.is_file() && w.shows("Export successful"));
    assert!(w.main.state.busy.is_none() && w.main.state.transfer.is_none());
    w.close();
}

#[test]
fn backup_writes_all_data_to_a_dated_json_file() {
    let mut w = two_groups("backup-all");
    w.menu("menu-backup");
    assert!(w.shows("Export Data") && w.shows("All Data") && w.asked().is_none());
    w.click("transfer-go");
    let day = Utc::now().format("%Y-%m-%d");
    assert_eq!(
        w.asked(),
        Some((rune::FileDialogKind::Save, Some(format!("ortu_backup_{day}.json")), filter_of("JSON", "json")))
    );
    let path = w.dir.join("out.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("at work") && written.contains("at home"));
    assert!(w.shows("Export successful") && !w.shows("Export Data"));
    w.close();
}

#[test]
fn backup_can_hold_only_the_entries_in_no_group() {
    let mut w = two_groups("backup-ungrouped");
    w.db.insert_item("loose".into(), None).unwrap();
    w.menu("menu-backup");
    assert!(w.shows("Not in a group") && w.shows("Entries that are in no group"));
    w.click("export-check-ungrouped");
    w.click("transfer-go");
    let path = w.dir.join("loose.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("loose") && !written.contains("at work") && !written.contains("at home"));

    // Together with a group, and "All Data" clears it again.
    w.menu("menu-backup");
    w.click("export-check-ungrouped");
    w.click("export-check-Work");
    w.click("transfer-go");
    let path = w.dir.join("both.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("loose") && written.contains("at work") && !written.contains("at home"));

    w.menu("menu-backup");
    w.click("export-check-ungrouped");
    w.click("export-check-all");
    w.click("transfer-go");
    let path = w.dir.join("everything.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("loose") && written.contains("at work") && written.contains("at home"));
    w.close();
}

#[test]
fn backup_starts_on_the_open_group_and_writes_the_ticked_ones() {
    let mut w = two_groups("backup-groups");
    w.click("group-Work");
    w.menu("menu-backup");
    w.click("transfer-go");
    let path = w.dir.join("work.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("at work") && !written.contains("at home"));

    w.menu("menu-backup");
    w.click("export-check-Home");
    w.click("export-check-Work");
    w.click("transfer-go");
    let path = w.dir.join("home.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(!written.contains("at work") && written.contains("at home"));

    w.menu("menu-backup");
    w.click("export-check-all");
    w.click("transfer-go");
    let path = w.dir.join("all.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("at work") && written.contains("at home"));
    w.close();
}

#[test]
fn a_cancelled_or_failed_backup_keeps_the_dialog() {
    let mut w = two_groups("backup-fails");
    w.menu("menu-backup");
    w.click("transfer-go");
    w.choose(None);
    assert!(w.shows("Export Data") && !w.shows("Export successful"));
    w.click("transfer-go");
    w.choose(Some("/etc/ortu.json".into()));
    assert!(shows_text(&w, "Export failed: Access to system directories is restricted"));
    assert!(w.shows("Export Data"));
    w.plain(Key::Escape);
    assert!(!w.shows("Export Data"));
    w.close();
}

/// Picks `file` in the import dialog and restores it.
fn restore_file(w: &mut Windows, file: PathBuf) {
    w.click("transfer-go");
    w.choose(Some(file));
    w.click("transfer-restore");
}

/// Types into one of the dialog's fields.
fn type_in(w: &mut Windows, key: &str, text: &str) {
    w.click(key);
    w.typed(text);
}

#[test]
fn an_export_with_a_password_writes_a_protected_file_and_asks_twice() {
    let mut w = two_groups("backup-password");
    w.menu("menu-backup");
    assert!(w.shows("Password (optional)") && w.shows("Repeat password"));
    type_in(&mut w, "transfer-password", "open sesame");
    assert!(w.shows("Repeat password"));
    type_in(&mut w, "transfer-password-again", "open sesame");
    w.click("transfer-go");
    let path = w.dir.join("protected.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(crypto::is_protected_backup(&written));
    assert!(!written.contains("at work") && !written.contains("Work"));
    assert!(w.shows("Export successful") && !w.shows("Export Data"));
    w.close();
}

#[test]
fn a_password_is_masked_with_one_dot_per_letter_on_one_line() {
    let mut w = two_groups("password-one-line");
    w.menu("menu-backup");
    type_in(&mut w, "transfer-password", "abc");
    let field = &w.main.state.passwords.password;
    // On one line a hidden field draws a dot for each character; as several lines it draws a
    // fixed block of them as soon as there is any text.
    assert!(field.is_single_line() && !field.is_revealed() && field.text == "abc");
    w.close();
}

#[test]
fn the_eye_shows_and_hides_each_password_field() {
    let mut w = two_groups("password-eye");
    w.menu("menu-backup");
    type_in(&mut w, "transfer-password", "abc");
    w.click("transfer-password-eye");
    assert!(w.main.state.passwords.password.is_revealed() && !w.main.state.passwords.again.is_revealed());
    assert!(w.main.state.passwords.password.is_secure(), "it stays a secure field when shown");
    w.click("transfer-password-eye");
    assert!(!w.main.state.passwords.password.is_revealed());
    w.plain(Key::Escape);
    w.menu("menu-backup");
    assert!(!w.main.state.passwords.password.is_revealed(), "a new dialog starts hidden");
    w.close();
}

#[test]
fn the_repeat_field_is_there_but_unusable_until_a_password_is_typed() {
    let mut w = two_groups("password-repeat-disabled");
    w.menu("menu-backup");
    assert!(w.shows("Repeat password"));
    type_in(&mut w, "transfer-password-again", "zz");
    assert!(w.main.state.passwords.again.text.is_empty());
    type_in(&mut w, "transfer-password", "ab");
    type_in(&mut w, "transfer-password-again", "ab");
    assert_eq!(w.main.state.passwords.again.text, "ab");
    w.close();
}

#[test]
fn passwords_that_differ_stop_the_export_before_a_file_is_asked_for() {
    let mut w = two_groups("backup-password-differs");
    w.menu("menu-backup");
    type_in(&mut w, "transfer-password", "open sesame");
    type_in(&mut w, "transfer-password-again", "open sesamo");
    w.click("transfer-go");
    assert!(w.asked().is_none());
    // Said in the dialog, under the repeat field, and gone once something is typed.
    assert!(w.shows("The passwords do not match") && w.shows("Export Data"));
    type_in(&mut w, "transfer-password-again", "!");
    assert!(!w.shows("The passwords do not match"));
    w.close();
}

#[test]
fn clearing_the_password_after_repeating_it_exports_a_plain_file() {
    let mut w = two_groups("backup-password-cleared");
    w.menu("menu-backup");
    type_in(&mut w, "transfer-password", "ab");
    type_in(&mut w, "transfer-password-again", "ab");
    w.click("transfer-password");
    for _ in 0..2 {
        w.plain(Key::Backspace);
    }
    w.click("transfer-go");
    let path = w.dir.join("plain-after-clearing.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(!crypto::is_protected_backup(&written) && written.contains("at work"));
    w.close();
}

#[test]
fn an_export_without_a_password_stays_plain_json() {
    let mut w = two_groups("backup-no-password");
    w.menu("menu-backup");
    w.click("transfer-go");
    let path = w.dir.join("plain.json");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(!crypto::is_protected_backup(&written) && written.contains("at work"));
    w.close();
}

#[test]
fn a_protected_backup_asks_for_its_password_and_a_wrong_one_changes_nothing() {
    let mut w = two_groups("restore-password");
    let plain = std::fs::read_to_string(backup_file(&w, false)).unwrap();
    let file = w.dir.join("protected.json");
    std::fs::write(&file, crypto::seal_backup("pw", &plain).unwrap()).unwrap();
    w.menu("menu-restore");
    // No password is asked for until the file picked turns out to need one.
    assert!(!w.shows("Password of this backup"));
    w.click("mode-replace");
    w.click("transfer-go");
    w.choose(Some(file.clone()));
    assert!(w.shows("protected.json") && w.shows("Password of this backup"));
    // No password at all: the failure stays in the dialog, which is still open.
    w.click("transfer-restore");
    assert!(shows_text(&w, "Import failed: this backup is protected by a password") && w.shows("Import Data"));
    type_in(&mut w, "transfer-password", "px");
    w.click("transfer-restore");
    assert!(shows_text(&w, "Import failed: wrong password, or the file is damaged"));
    assert_eq!(contents(&w), ["at home", "at work"]);
    // The right one, typed after the wrong one is cleared, with no file to pick again.
    w.click("transfer-password");
    for _ in 0..2 {
        w.plain(Key::Backspace);
    }
    w.typed("pw");
    w.click("transfer-restore");
    assert_eq!(contents(&w), ["new"]);
    assert!(w.shows("Import successful") && !w.shows("Import Data"));
    w.close();
}

#[test]
fn a_plain_backup_never_asks_for_a_password() {
    let mut w = two_groups("restore-plain-no-password");
    let file = backup_file(&w, false);
    w.menu("menu-restore");
    w.click("mode-replace");
    restore_file(&mut w, file);
    assert_eq!(contents(&w), ["new"]);
    w.close();
    let mut w = two_groups("restore-plain-no-password-field");
    let file = backup_file(&w, false);
    w.menu("menu-restore");
    w.click("transfer-go");
    w.choose(Some(file));
    assert!(!w.shows("Password of this backup"));
    w.close();
}

#[test]
fn choosing_another_file_forgets_the_password_and_the_error() {
    let mut w = two_groups("restore-change-file");
    let plain = std::fs::read_to_string(backup_file(&w, false)).unwrap();
    let protected = w.dir.join("protected.json");
    std::fs::write(&protected, crypto::seal_backup("pw", &plain).unwrap()).unwrap();
    w.menu("menu-restore");
    w.click("transfer-go");
    w.choose(Some(protected));
    type_in(&mut w, "transfer-password", "px");
    w.click("transfer-restore");
    assert!(shows_text(&w, "Import failed: wrong password"));
    let other = w.dir.join("other.json");
    std::fs::write(&other, &plain).unwrap();
    w.click("transfer-go");
    w.choose(Some(other));
    assert!(w.shows("other.json") && !shows_text(&w, "Import failed") && !w.shows("Password of this backup"));
    w.close();
}

#[test]
fn the_typed_passwords_are_gone_when_the_dialog_closes() {
    let mut w = two_groups("password-cleared");
    w.menu("menu-backup");
    type_in(&mut w, "transfer-password", "open sesame");
    w.plain(Key::Escape);
    w.menu("menu-backup");
    assert!(w.shows("Password (optional)") && w.shows("Repeat password"));
    w.close();
}

#[test]
fn restore_merges_by_default() {
    let mut w = two_groups("restore-merge");
    let file = backup_file(&w, false);
    w.menu("menu-restore");
    for label in ["Import Data", "Merge", "Combine with existing data", "Replace", "Overwrite all existing data"] {
        assert!(w.shows(label), "{label}");
    }
    w.click("transfer-go");
    assert_eq!(w.asked(), Some((rune::FileDialogKind::Open, None, filter_of("JSON", "json"))));
    w.choose(Some(file));
    // Picking only names the file: nothing is restored until Restore is pressed.
    assert!(w.shows("incoming.json") && w.shows("Change File") && w.shows("Restore"));
    assert!(!w.shows("Password of this backup"));
    assert_eq!(contents(&w), ["at home", "at work"]);
    w.click("transfer-restore");
    assert_eq!(contents(&w), ["at home", "at work", "new"]);
    assert!(w.shows("Import successful") && !w.shows("Import Data"));
    assert!(w.shows("new") && w.shows("Moved"));
    w.close();
}

#[test]
fn restore_replaces_only_when_replace_is_chosen() {
    let mut w = two_groups("restore-replace");
    let file = backup_file(&w, false);
    w.menu("menu-restore");
    w.click("mode-replace");
    restore_file(&mut w, file);
    assert_eq!(contents(&w), ["new"]);
    assert_eq!(w.db.get_categories().unwrap(), ["Moved"]);
    // The next restore starts on Merge again.
    w.menu("menu-restore");
    let plain = w.dir.join("empty.json");
    std::fs::write(&plain, r#"{"history": [], "groups": [], "exported_at": "x"}"#).unwrap();
    restore_file(&mut w, plain);
    assert_eq!(contents(&w), ["new"]);
    w.close();
}

#[test]
fn an_invalid_backup_changes_nothing() {
    let mut w = two_groups("restore-invalid");
    let file = w.dir.join("broken.json");
    std::fs::write(&file, r#"{"history": [{"#).unwrap();
    w.menu("menu-restore");
    w.click("mode-replace");
    restore_file(&mut w, file);
    assert_eq!(contents(&w), ["at home", "at work"]);
    assert!(shows_text(&w, "Import failed: ") && w.shows("Import Data") && w.shows("Restore"));
    w.close();
}

#[test]
fn a_file_chosen_after_cancelling_is_not_restored() {
    let mut w = two_groups("restore-cancelled");
    let file = backup_file(&w, false);
    w.menu("menu-restore");
    w.click("mode-replace");
    w.click("transfer-go");
    w.click("transfer-cancel");
    w.choose(Some(file));
    assert_eq!(contents(&w), ["at home", "at work"]);
    w.close();
}

#[test]
fn restored_secrets_are_sealed_and_never_exported_in_clear() {
    let mut w = Windows::open("restore-secure", |_| {});
    let file = backup_file(&w, true);
    w.menu("menu-restore");
    restore_file(&mut w, file.clone());
    let sealed: i64 = w.db.get_history(Some("category:Moved".into())).unwrap()[0].id;
    assert!(raw(&w, sealed).starts_with("enc:v1:"));
    assert!(w.db.get_history(None).unwrap().is_empty());
    w.menu("menu-export-txt");
    assert_eq!(
        w.asked(),
        Some((rune::FileDialogKind::Save, Some("ortu_full_export.txt".into()), filter_of("Text", "txt")))
    );
    let path = w.dir.join("all.txt");
    w.choose(Some(path.clone()));
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("ORTU CLIPBOARD EXPORT") && written.contains("enc:v1:"));
    assert!(!written.contains("  new\n"));
    assert!(w.shows("Export successful"));
    w.close();
}

#[test]
fn a_group_is_exported_from_the_sidebar_and_from_the_groups_dialog() {
    let mut w = two_groups("export-group");
    for (button, file) in [("export-group-Work", "side.txt"), ("managed-export-Work", "managed.txt")] {
        if button.starts_with("managed") {
            w.click("manage-groups");
        }
        w.click(button);
        assert_eq!(
            w.asked(),
            Some((rune::FileDialogKind::Save, Some("Work_export.txt".into()), filter_of("Text", "txt")))
        );
        let path = w.dir.join(file);
        w.choose(Some(path.clone()));
        let written = std::fs::read_to_string(path).unwrap();
        assert!(written.contains("ORTU GROUP EXPORT  \u{2014}  Work"));
        assert!(written.contains("at work") && !written.contains("at home"));
        assert!(w.shows("Exported"));
    }
    w.close();
}

#[test]
fn the_export_button_of_a_group_just_renamed_is_ignored() {
    let mut w = two_groups("export-renamed");
    w.click("manage-groups");
    w.click("managed-rename-Work");
    w.typed("shop");
    w.click("managed-export-Work");
    assert!(w.asked().is_none());
    w.close();
}

#[test]
fn a_replace_forgets_what_pointed_at_the_previous_entries() {
    let mut w = two_groups("replace-forgets");
    let old = w.id("at work");
    let file = backup_file(&w, false);
    w.click("group-Work");
    w.popup.state.push_stack(old);
    w.popup.state.deleting = Some((old, "Delete?"));
    w.settle();
    w.menu("menu-restore");
    w.click("mode-replace");
    restore_file(&mut w, file);
    // The new entries take the old ids over, so neither may survive.
    assert!(w.popup.state.stack.is_empty() && w.popup.state.deleting.is_none());
    assert!(w.main.state.stack.is_empty());
    assert_eq!(w.main.state.filter, None);
    assert!(w.shows("new"));
    w.close();
}

#[test]
fn the_add_button_creates_a_manual_entry_by_hand() {
    let mut w = Windows::open("add", two);
    w.click("add-item");
    assert!(w.shows("Add Item") && w.shows("Manually add text to your library"));
    w.typed("first");
    w.plain(Key::Enter);
    w.typed("second");
    w.click("editor-label");
    w.typed("Note");
    w.click("editor-content");
    w.ctrl_enter();
    assert!(w.shows("Item added") && !w.shows("Manually add text to your library"));
    let item = history(&w).pop().unwrap();
    assert_eq!((item.raw_content.as_str(), item.description.as_deref()), ("first\nsecond", Some("Note")));
    assert!(item.is_manual && item.is_permanent && item.groups.is_empty());
    assert!(w.popup.state.list.entries.iter().any(|e| e.id == item.id));
    w.close();
}

#[test]
fn the_add_dialog_needs_content_and_escape_drops_it() {
    let mut w = Windows::open("add-empty", two);
    w.click("add-item");
    w.typed("  ");
    w.click("editor-save");
    assert!(w.shows("Manually add text to your library"));
    w.plain(Key::Escape);
    assert!(!w.shows("Manually add text to your library") && history(&w).len() == 2);
    w.close();
}

#[test]
fn a_manual_entry_for_a_secure_group_is_never_stored_in_clear() {
    let mut w = Windows::open("add-secure", |db| {
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
    });
    w.click("group-Vault");
    w.click("add-item");
    w.typed("topsecretvalue");
    w.click("editor-group");
    // The shown group is already filled in.
    w.plain(Key::Enter);
    let id = w.ids()[0];
    assert!(ortu_core::crypto::is_encrypted(&raw(&w, id)));
    assert!(!on_disk(&w, "topsecretvalue") && !shows_text(&w, "topsecretvalue"));
    w.close();
}

#[test]
fn a_built_in_name_is_refused_as_the_group_of_a_new_entry() {
    let mut w = Windows::open("add-built-in", |db| {
        db.insert_auto_grouped_content("text", "https://a.example".into(), vec![("URL".into(), 1.0)], false)
            .unwrap();
    });
    w.click("add-item");
    w.typed("words");
    w.click("editor-group");
    w.typed("url");
    w.plain(Key::Enter);
    assert!(shows_text(&w, "is a built-in group") && history(&w).len() == 1);
    w.close();
}

#[test]
fn the_edit_button_changes_content_and_label() {
    let mut w = Windows::open("edit", two);
    let id = w.id("alpha");
    w.click(&format!("edit-{id}"));
    assert!(w.shows("Edit Item") && w.shows("Changes apply immediately on save"));
    w.typed(" more  ");
    w.click("editor-label");
    w.typed(&"x".repeat(85));
    assert!(w.shows("80/80"));
    w.plain(Key::Enter);
    assert!(w.shows("Item updated") && !w.shows("Edit Item"));
    assert_eq!(raw(&w, id), "alpha more");
    let item = &w.db.get_items_by_ids(&[id]).unwrap()[0];
    assert_eq!(item.description.as_deref(), Some("x".repeat(80).as_str()));
    assert!(w.copied.borrow().is_empty());
    w.close();
}

#[test]
fn a_masked_entry_is_edited_in_clear_and_saved_sealed() {
    let (mut w, id) = masked("edit-masked");
    w.click(&format!("edit-{id}"));
    assert!(w.shows("Edit Item"));
    assert_eq!(w.main.state.editor.as_ref().unwrap().content.text, "hunter2");
    w.typed("-new");
    w.click("editor-label");
    w.plain(Key::Enter);
    assert!(w.shows("Item updated") && !w.shows("Edit Item"));
    assert!(ortu_core::crypto::is_encrypted(&w.db.get_item_payload(id).unwrap().1));
    let key = || ortu_core::crypto::get_or_create_key(&w.dir);
    assert_eq!(w.db.reveal_item(id, key), Ok("hunter2-new".to_string()));
    assert!(!shows_text(&w, "hunter2"));
    w.close();
}

#[test]
fn an_open_editor_closes_when_its_entry_is_sealed_or_deleted_elsewhere() {
    let mut w = Windows::open("edit-sealed", |db| {
        two(db);
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
    });
    let id = w.id("alpha");
    w.click(&format!("edit-{id}"));
    w.db.add_to_group_and_seal(id, "Vault", || Ok([7; 32])).unwrap();
    w.popup.state.reread();
    w.settle();
    assert!(!w.shows("Edit Item") && !shows_text(&w, "alpha"));
    let id = w.id("beta");
    w.click(&format!("edit-{id}"));
    w.db.delete_item(id).unwrap();
    w.popup.state.reread();
    w.settle();
    assert!(!w.shows("Edit Item"));
    w.close();
}

#[test]
fn mask_encrypts_and_unmask_restores_the_text() {
    let (mut w, id) = masked("mask");
    assert!(w.shows("Masked & encrypted") && !shows_text(&w, "hunter2"));
    assert!(ortu_core::crypto::is_encrypted(&raw(&w, id)) && !on_disk(&w, "hunter2"));
    w.click(&format!("mask-{id}"));
    assert!(w.shows("Unmasked") && w.shows("hunter2"));
    assert_eq!(raw(&w, id), "hunter2");
    w.close();
}

#[test]
fn an_entry_of_a_secure_group_cannot_be_unmasked() {
    let mut w = Windows::open("unmask-secure", |db| {
        let id = db.insert_item("hunter2".into(), None).unwrap();
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
        db.add_to_group(id, "Vault".into()).unwrap();
    });
    let dir = w.dir.clone();
    w.db.seal_secure_groups(|| ortu_core::crypto::get_or_create_key(&dir)).unwrap();
    w.click("group-Vault");
    let id = w.ids()[0];
    w.click(&format!("mask-{id}"));
    assert!(w.shows("Failed: This entry is in a secure group; remove it from the group first"));
    assert!(ortu_core::crypto::is_encrypted(&raw(&w, id)));
    w.close();
}

#[test]
fn reveal_shows_the_secret_until_hidden() {
    let (mut w, id) = masked("reveal");
    w.click(&format!("reveal-{id}"));
    assert!(w.shows("hunter2") && w.copied.borrow().is_empty());
    w.click(&format!("hide-{id}"));
    assert!(!shows_text(&w, "hunter2") && w.main.state.revealed.is_none());
    w.close();
}

#[test]
fn a_revealed_secret_is_dropped_when_the_selection_the_search_or_the_window_goes() {
    let (mut w, id) = masked("reveal-drop");
    let reveal = format!("reveal-{id}");
    let gone = |w: &Windows| !shows_text(w, "hunter2") && w.main.state.revealed.is_none();
    w.click(&reveal);
    let down = w.ids().iter().position(|i| *i == id) == Some(0);
    w.plain(if down { Key::Down } else { Key::Up });
    assert!(gone(&w), "selection");
    w.click(&reveal);
    w.click("nav-Text");
    assert!(gone(&w), "filter");
    w.click(&reveal);
    assert!(w.shows("hunter2"));
    w.plain(Key::Escape);
    assert!(gone(&w), "window");
    w.close();
}

#[test]
fn a_revealed_secret_is_dropped_when_its_entry_changes_elsewhere() {
    let (mut w, id) = masked("reveal-elsewhere");
    w.click(&format!("reveal-{id}"));
    w.db.set_raw_and_sensitive(id, "enc:v1:other", true).unwrap();
    w.popup.state.reread();
    w.settle();
    assert!(!shows_text(&w, "hunter2") && w.main.state.revealed.is_none());
    w.close();
}

#[test]
fn a_reveal_without_its_key_says_why() {
    let mut w = Windows::open("reveal-bad", |db| {
        let id = db.insert_item("hunter2".into(), None).unwrap();
        db.set_raw_and_sensitive(id, &ortu_core::crypto::encrypt(&[7; 32], "hunter2").unwrap(), true).unwrap();
    });
    let id = w.ids()[0];
    w.click(&format!("reveal-{id}"));
    assert!(shows_text(&w, "Couldn't reveal: ") && !shows_text(&w, "hunter2"));
    w.close();
}

#[test]
fn copy_as_transforms_the_text_without_touching_the_entry() {
    let mut w = Windows::open("copy-as", two);
    let id = w.id("alpha");
    w.click(&format!("as-{id}"));
    assert!(w.shows("Copy as\u{2026}") && w.shows("Transform, then copy to clipboard"));
    for (_, label) in crate::editor::TRANSFORMS {
        assert!(w.shows(label), "{label}");
    }
    w.click("as-uppercase");
    assert_eq!(*w.written.borrow(), [("ALPHA".to_owned(), false)]);
    assert!(w.shows("Copied as UPPERCASE") && !w.shows("Transform, then copy to clipboard"));
    assert_eq!(raw(&w, id), "alpha");
    w.click(&format!("as-{id}"));
    w.click("as-json_pretty");
    assert!(shows_text(&w, "Failed: ") && w.written.borrow().len() == 1);
    w.close();
}

#[test]
fn copy_as_is_not_offered_for_a_secret_and_closes_when_its_entry_is_masked_elsewhere() {
    let (mut w, id) = masked("copy-as-masked");
    let keys: Vec<String> = w.main.elements().into_iter().filter_map(|e| e.key).collect();
    assert!(!keys.contains(&format!("as-{id}")));
    let beta = w.id("beta");
    w.click(&format!("as-{beta}"));
    w.db.set_item_sensitive(beta, true, || Ok([7; 32])).unwrap();
    w.popup.state.reread();
    w.settle();
    assert!(!w.shows("Transform, then copy to clipboard") && w.written.borrow().is_empty());
    w.close();
}

/// The window with its snippets dialog open.
fn snippets(name: &str, fill: impl FnOnce(&ClipboardDB)) -> Windows {
    let mut w = Windows::open(name, fill);
    w.click("more");
    w.click("menu-snippets");
    w
}

fn snippet(w: &Windows, name: &str) -> ortu_core::db::Snippet {
    w.db.list_snippets().unwrap().into_iter().find(|s| s.name == name).unwrap()
}

fn save_snippet(db: &ClipboardDB, name: &str, body: &str) {
    db.upsert_snippet(name.into(), body.into()).unwrap();
}

#[test]
fn the_more_menu_opens_the_snippets_and_escape_closes_them() {
    let mut w = Windows::open("snippets-open", two);
    w.click("more");
    assert!(w.shows("Snippets"));
    w.plain(Key::Escape);
    assert!(!w.shows("Snippets"));
    w.click("more");
    w.click("menu-snippets");
    assert!(w.shows("Reusable text with smart variables"));
    assert!(w.shows("No snippets yet.") && w.shows("Create one to reuse text with variables."));
    w.plain(Key::Escape);
    assert!(!w.shows("Reusable text with smart variables"));
    assert!(w.main.state.query.focused);
    w.close();
}

#[test]
fn a_new_snippet_is_saved_by_name_and_body() {
    let mut w = snippets("snippets-new", two);
    w.click("snippet-new");
    assert!(shows_text(&w, "{{clipboard}} {{date}} {{time}} {{datetime}} {{date:%d %b %Y}} {{uuid}} {{input:Name}}"));
    w.typed(" Notes ");
    w.click("snippet-body");
    w.typed("one");
    w.plain(Key::Enter);
    w.typed("two");
    w.click("snippet-save");
    assert_eq!(snippet(&w, "Notes").body, "one\ntwo");
    assert!(w.shows("Snippet saved") && w.shows("Notes"));
    w.close();
}

#[test]
fn a_snippet_needs_a_name_and_a_body() {
    let mut w = snippets("snippets-empty", two);
    w.click("snippet-new");
    w.typed("Notes");
    w.click("snippet-save");
    assert!(w.shows("Name and body required"));
    assert!(w.db.list_snippets().unwrap().is_empty());
    w.close();
}

#[test]
fn a_snippet_is_edited_and_cancel_or_escape_drop_the_change() {
    let mut w = snippets("snippets-edit", |db| save_snippet(db, "Sign", "Bye"));
    let id = snippet(&w, "Sign").id;
    for cancel in [true, false] {
        w.click(&format!("snippet-edit-{id}"));
        w.click("snippet-body");
        w.typed("!");
        if cancel {
            w.click("snippet-cancel");
        } else {
            w.plain(Key::Escape);
        }
        assert!(w.shows("Reusable text with smart variables"));
        assert_eq!(snippet(&w, "Sign").body, "Bye");
    }
    w.click(&format!("snippet-edit-{id}"));
    w.click("snippet-body");
    w.plain(Key::End);
    w.typed("!");
    w.click("snippet-save");
    assert_eq!(snippet(&w, "Sign").body, "Bye!");
    assert_eq!(w.db.list_snippets().unwrap().len(), 1);
    w.close();
}

#[test]
fn a_snippet_is_deleted_at_once() {
    let mut w = snippets("snippets-delete", |db| save_snippet(db, "Sign", "Bye"));
    let id = snippet(&w, "Sign").id;
    w.click(&format!("snippet-delete-{id}"));
    assert!(w.db.list_snippets().unwrap().is_empty());
    assert!(w.shows("No snippets yet."));
    w.close();
}

#[test]
fn using_a_snippet_copies_it_with_the_first_entry_of_the_history() {
    let mut w = snippets("snippets-use", |db| {
        db.insert_item("alpha".into(), None).unwrap();
        save_snippet(db, "Quote", "> {{clipboard}}");
    });
    let id = snippet(&w, "Quote").id;
    w.click(&format!("snippet-use-{id}"));
    assert_eq!(*w.written.borrow(), [("> alpha".to_owned(), false)]);
    assert!(w.shows("Snippet copied to clipboard") && w.shows("Reusable text with smart variables"));
    w.close();
}

#[test]
fn a_masked_entry_never_goes_into_a_snippet() {
    let (mut w, _) = masked("snippets-secret");
    let id = w.id("beta");
    w.db.delete_item(id).unwrap();
    save_snippet(&w.db, "Quote", "[{{clipboard}}]");
    w.click("more");
    w.click("menu-snippets");
    let id = snippet(&w, "Quote").id;
    w.click(&format!("snippet-use-{id}"));
    assert_eq!(*w.written.borrow(), [("[]".to_owned(), false)]);
    assert!(!shows_text(&w, "hunter2"));
    w.close();
}

#[test]
fn a_snippet_with_inputs_asks_for_them_before_copying() {
    let body = "{{input:Name}} on {{input:Day}}, {{input:Name}}";
    let mut w = snippets("snippets-inputs", |db| save_snippet(db, "Hi", body));
    let id = snippet(&w, "Hi").id;
    w.click(&format!("snippet-use-{id}"));
    assert!(w.shows("Fill in \u{201c}Hi\u{201d}") && w.shows("Values for this snippet"));
    assert_eq!(w.texts().iter().filter(|t| *t == "Name").count(), 1);
    w.plain(Key::Escape);
    assert!(!w.shows("Values for this snippet") && w.shows("Reusable text with smart variables"));
    assert!(w.written.borrow().is_empty());
    for enter in [true, false] {
        w.click(&format!("snippet-use-{id}"));
        w.typed("Ana");
        w.click("snippet-in-1");
        w.typed("Monday");
        if enter {
            w.plain(Key::Enter);
        } else {
            w.click("snippet-copy");
        }
        assert!(!w.shows("Values for this snippet"));
        let written = w.written.borrow_mut().pop().unwrap();
        assert_eq!(written, ("Ana on Monday, Ana".to_owned(), false));
    }
    w.close();
}

#[test]
fn open_snippet_dialogs_follow_changes_made_elsewhere() {
    let mut w = snippets("snippets-elsewhere", |db| save_snippet(db, "Hi", "{{input:Name}}"));
    let id = snippet(&w, "Hi").id;
    w.click(&format!("snippet-use-{id}"));
    w.db.delete_snippet(id).unwrap();
    w.popup.state.reread();
    w.settle();
    assert!(!w.shows("Values for this snippet"));
    assert!(w.shows("No snippets yet."));
    w.close();
}

fn two(db: &ClipboardDB) {
    db.insert_item("alpha".into(), None).unwrap();
    db.insert_item("beta".into(), None).unwrap();
}

#[test]
fn the_sidebar_counts_filters_and_groups_and_marks_the_secure_ones() {
    let mut w = Windows::open("sidebar", |db| {
        two(db);
        db.insert_item("https://example.com".into(), Some("URL".into())).unwrap();
        db.create_group("Work".into()).unwrap();
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
        let id = db.insert_item("filed".into(), None).unwrap();
        db.add_to_group(id, "Work".into()).unwrap();
    });
    for label in ["All History", "URLs", "Text", "Images", "Files", "GROUPS", "Work", "Vault"] {
        assert!(w.shows(label), "no {label}");
    }
    assert!(w.main.find("secure-Vault").is_some() && w.main.find("secure-Work").is_none());
    assert!(w.shows("4") && w.shows("1"));
    w.click("group-Work");
    assert_eq!(w.ids(), [w.id("filed")]);
    w.click("nav-Images");
    assert!(w.ids().is_empty() && w.shows("Nothing in \"Images\""));
    w.click("nav-all");
    assert_eq!(w.ids().len(), 4);
    w.close();
}

#[test]
fn the_search_takes_words_and_regular_expressions_inside_the_chosen_group() {
    let mut w = Windows::open("search", |db| {
        two(db);
        db.create_group("Work".into()).unwrap();
    });
    w.typed("/^al.ha$/");
    assert_eq!(w.ids(), [w.id("alpha")]);
    assert_eq!(w.main.state.query.text, "/^al.ha$/");
    w.main.state.query.clear();
    w.typed("bet");
    assert_eq!(w.ids(), [w.id("beta")]);
    w.click("group-Work");
    assert!(w.ids().is_empty() && w.shows("No results for \"bet\""));
    w.close();
}

#[test]
fn enter_digits_and_a_click_copy_without_closing_or_pasting() {
    let mut w = Windows::open("copy", two);
    let (alpha, beta) = (w.id("alpha"), w.id("beta"));
    w.plain(Key::Enter);
    assert!(w.shows("Copied to clipboard"));
    w.ctrl('2');
    w.click(&format!("card-{beta}"));
    w.click(&format!("copy-{alpha}"));
    assert_eq!(*w.copied.borrow(), [beta, alpha, beta, alpha]);
    w.close();
}

#[test]
fn pinned_entries_come_first_and_a_click_only_selects_them() {
    let mut w = Windows::open("pin", two);
    let (alpha, beta) = (w.id("alpha"), w.id("beta"));
    w.plain(Key::Down);
    w.ctrl('p');
    assert_eq!(w.ids(), [alpha, beta]);
    assert!(w.shows("PINNED") && w.shows("TODAY"));
    assert!(w.popup.state.list.entries.iter().any(|e| e.id == alpha && e.pinned));
    w.click(&format!("card-{alpha}"));
    assert!(w.copied.borrow().is_empty());
    w.close();
}

#[test]
fn deleting_asks_for_pinned_entries_and_the_popup_follows() {
    let mut w = Windows::open("delete", two);
    let alpha = w.id("alpha");
    w.plain(Key::Delete);
    assert_eq!((w.ids(), w.popup.state.list.entries.len()), (vec![alpha], 1));
    w.ctrl('p');
    w.plain(Key::Delete);
    assert!(w.shows("Delete this pinned entry?"));
    w.click("confirm-cancel");
    assert_eq!(w.ids(), [alpha]);
    w.click(&format!("dots-{alpha}"));
    w.click("menu-delete");
    w.plain(Key::Enter);
    assert!(w.ids().is_empty() && w.copied.borrow().is_empty());
    w.close();
}

#[test]
fn the_entry_menu_copies_as_and_edits() {
    let mut w = Windows::open("entry-menu", two);
    let alpha = w.id("alpha");
    w.click(&format!("dots-{alpha}"));
    w.click("menu-copyas");
    w.click("menu-as-uppercase");
    assert_eq!(*w.written.borrow(), [("ALPHA".to_owned(), false)]);
    w.click(&format!("dots-{alpha}"));
    w.click("menu-edit");
    assert!(w.main.state.editor.is_some() && w.main.state.entry_menu.is_none());
    w.close();
}

#[test]
fn the_entry_menu_edits_a_masked_entry() {
    let (mut w, id) = masked("menu-edit-masked");
    w.click(&format!("dots-{id}"));
    w.click("menu-edit");
    assert_eq!(w.main.state.editor.as_ref().unwrap().content.text, "hunter2");
    w.close();
}

#[test]
fn changing_the_label_of_a_masked_entry_keeps_its_secret_byte_for_byte() {
    let mut w = Windows::open("label-masked", |db| {
        db.insert_item(" key\n".into(), None).unwrap();
    });
    let id = w.db.get_history(None).unwrap()[0].id;
    let dir = w.dir.clone();
    let key = || ortu_core::crypto::get_or_create_key(&dir);
    w.db.set_item_sensitive(id, true, key).unwrap();
    w.main.state.edit_entry(id);
    w.main.frame(0.0);
    w.click("editor-label");
    w.typed("Key");
    w.plain(Key::Enter);
    assert_eq!(w.db.reveal_item(id, key), Ok(" key\n".to_string()));
    w.close();
}

#[test]
fn the_paste_stack_is_the_popups() {
    let mut w = Windows::open("stack", two);
    let (alpha, beta) = (w.id("alpha"), w.id("beta"));
    w.ctrl('s');
    assert_eq!(w.popup.state.stack, [beta]);
    w.popup.update(move |s, _| s.push_stack(alpha));
    w.settle();
    assert_eq!(w.main.state.stack, [(beta, "beta".to_owned()), (alpha, "alpha".to_owned())]);
    w.click("stack-button");
    assert!(w.shows("Paste Stack (2)"));
    w.click(&format!("unstack-{beta}"));
    assert_eq!(w.popup.state.stack, [alpha]);
    w.click("stack-clear");
    assert!(w.popup.state.stack.is_empty() && w.shows("Stack is empty."));
    // Esc closes the list before the window.
    w.plain(Key::Escape);
    assert!(w.main.find("stack-panel").is_none());
    w.close();
}

#[test]
fn the_capture_pill_pauses_and_shows_a_pause_made_elsewhere() {
    let mut w = Windows::open("pause", two);
    assert!(w.shows("Capturing"));
    w.click("capture");
    assert!(w.shows("Paused"));
    assert_eq!(w.db.get_setting("capture_paused").unwrap().as_deref(), Some("1"));
    w.popup.update(|s, _| s.toggle_pause());
    w.settle();
    assert!(w.shows("Capturing"));
    w.close();
}

#[test]
fn command_c_or_the_button_adds_to_a_group_with_the_secure_rules() {
    let mut w = Windows::open("group", |db| {
        db.insert_image("hash", b"png", b"thumb").unwrap();
        db.insert_item("hunter2".into(), None).unwrap();
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
    });
    let secret = w.id("hunter2");
    let image = w.db.get_history(None).unwrap().iter().find(|i| i.content_type == "image").unwrap().id;
    w.click(&format!("file-{image}"));
    w.plain(Key::Enter);
    assert!(w.shows("Only text can go into a secure group"));
    w.plain(Key::Escape);
    w.main.state.picked = w.main.state.list.entries.iter().position(|e| e.id == secret).unwrap();
    w.ctrl('c');
    w.plain(Key::Enter);
    assert!(w.db.get_item_payload(secret).unwrap().1.starts_with("enc:v1:"));
    // Gone from both histories at once.
    assert_eq!((w.ids(), w.popup.state.list.entries.len()), (vec![image], 1));
    w.close();
}

#[test]
fn sensitive_content_is_on_no_card_preview_or_stack_list() {
    let mut w = Windows::open("secret", |db| {
        let id = db.insert_item("hunter2".into(), None).unwrap();
        db.update_item(id, "hunter2".into(), Some("Bank".into())).unwrap();
        db.create_group("Vault".into()).unwrap();
        db.add_to_group(id, "Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
        db.seal_secure_items(&[7; 32]).unwrap();
    });
    w.click("group-Vault");
    let leaked = |w: &Windows| w.texts().iter().any(|t| t.contains("hunter2") || t.contains("enc:v1"));
    assert!(w.shows("Bank") && !leaked(&w));
    w.ctrl('l');
    assert!(w.main.state.preview.is_some() && !leaked(&w));
    w.plain(Key::Escape);
    w.ctrl('s');
    w.click("stack-button");
    assert!(w.shows("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} (masked)") && !leaked(&w));
    w.close();
}

#[test]
fn an_open_preview_closes_when_its_entry_is_sealed_elsewhere() {
    let mut w = Windows::open("sealed-preview", |db| {
        db.insert_item("hunter2".into(), None).unwrap();
        db.create_group("Vault".into()).unwrap();
        db.set_group_secure("Vault", true).unwrap();
    });
    w.ctrl('l');
    w.popup.state.open_preview();
    assert!(w.main.state.preview.is_some() && w.popup.state.preview.is_some());
    let id = w.ids()[0];
    w.db.add_to_group(id, "Vault".into()).unwrap();
    w.db.seal_secure_items(&[7; 32]).unwrap();
    w.main.state.sync(Vec::new(), false);
    w.popup.state.reread();
    assert!(w.main.state.preview.is_none() && w.popup.state.preview.is_none());
    w.settle();
    assert!(!w.texts().iter().any(|t| t.contains("hunter2")));
    w.close();
}

#[test]
fn the_preview_says_enter_copies_and_zooms_images() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(400, 200).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut w = Windows::open("preview", |db| {
        db.insert_image("hash", png.get_ref(), b"thumb").unwrap();
    });
    w.ctrl('l');
    let drawn = |w: &Windows| {
        let image = w.main.elements().into_iter().find(|e| e.key.as_deref() == Some("preview-image")).unwrap();
        (image.rect[2].round(), image.rect[3].round())
    };
    assert!(w.texts().iter().any(|t| t.starts_with("Enter: copy \u{b7} Esc: back")));
    assert_eq!(drawn(&w), (400.0, 200.0));
    w.typed("+");
    assert_eq!(drawn(&w), (500.0, 250.0));
    let id = w.ids()[0];
    w.plain(Key::Enter);
    assert!(w.main.state.preview.is_none());
    assert_eq!(*w.copied.borrow(), [id]);
    w.close();
}

#[test]
fn a_capture_appears_and_keeps_the_selection() {
    let mut w = Windows::open("capture", two);
    w.plain(Key::Down);
    let alpha = w.id("alpha");
    w.db.insert_item("gamma".into(), None).unwrap();
    let host = w.popup.state.capture_host();
    ortu_core::clipboard::CaptureHost::updated(&host);
    w.settle();
    assert!(w.shows("gamma"));
    assert_eq!(w.main.state.selected(), Some(alpha));
    w.close();
}

#[test]
fn changes_made_in_the_popup_and_the_settings_reach_the_window() {
    let mut w = Windows::open("follow", |db| {
        two(db);
        db.create_group("Work".into()).unwrap();
        db.add_to_group(db.get_history(None).unwrap()[0].id, "Work".into()).unwrap();
    });
    w.db.set_setting("hide_grouped_entries", "1").unwrap();
    w.popup.update(|s, _| s.apply_settings());
    w.settle();
    assert_eq!(w.ids().len(), 1);
    w.popup.update(|s, tx| s.remove(s.list.entries[0].id, tx));
    w.settle();
    assert!(w.ids().is_empty());
    w.close();
}

#[test]
fn the_gear_command_comma_and_help_open_the_settings() {
    for (name, key) in [("gear", Some("gear")), ("help", Some("help")), ("comma", None)] {
        let mut w = Windows::open(name, |_| {});
        match key {
            Some(key) => w.click(key),
            None => w.ctrl(','),
        }
        assert!(w.popup.state.settings.is_some(), "{name}");
        w.close();
    }
}

#[test]
fn the_request_opens_the_main_window() {
    let mut w = Windows::open("request", |_| {});
    w.popup.state.main_view = None;
    w.popup.update(|s, tx| s.serve(crate::browse::Request::Main, tx));
    w.settle();
    assert_eq!(w.popup.state.main.as_ref().map(|m| m.key()), Some(WINDOW));
    w.close();
}

/// A group "Work" holding "alpha", and "beta" outside it.
fn work(db: &ClipboardDB) {
    two(db);
    db.create_group("Work".into()).unwrap();
    let alpha = db.get_history(None).unwrap().iter().find(|i| i.raw_content == "alpha").unwrap().id;
    db.add_to_group(alpha, "Work".into()).unwrap();
}

#[test]
fn the_sidebar_plus_and_command_g_open_the_groups_where_one_is_created() {
    let mut w = Windows::open("create-group", |_| {});
    assert!(w.main.find("manage-groups").is_some());
    w.click("manage-groups");
    assert!(w.shows("Manage Groups") && w.shows("No groups yet") && w.shows("Create your first group above"));
    w.typed("  Work ");
    w.plain(Key::Enter);
    assert_eq!(w.db.get_categories().unwrap(), ["Work"]);
    assert!(!w.shows("No groups yet"));
    w.typed("Home");
    w.click("create-group");
    assert_eq!(w.db.get_categories().unwrap(), ["Home", "Work"]);
    assert_eq!(w.popup.state.list.groups, ["Home", "Work"]);
    w.plain(Key::Escape);
    assert!(!w.shows("Manage Groups") && w.main.find("group-Home").is_some());
    w.ctrl('g');
    assert!(w.shows("Manage Groups"));
    w.ctrl('g');
    assert!(!w.shows("Manage Groups"));
    // The search has the keyboard again.
    w.typed("x");
    assert_eq!(w.main.state.query.text, "x");
    w.close();
}

#[test]
fn a_built_in_name_is_refused_for_a_new_or_renamed_group() {
    let mut w = Windows::open("built-in", |db| {
        work(db);
        db.insert_auto_grouped_content("text", "git status".into(), vec![("Git".into(), 1.0)], false).unwrap();
    });
    let system = "git";
    let refusal = format!("\u{201c}{system}\u{201d} is a built-in group. Choose another name.");
    w.click("manage-groups");
    w.typed(system);
    w.plain(Key::Enter);
    assert!(w.shows(&refusal));
    assert_eq!(w.db.get_categories().unwrap(), ["Work"]);
    w.plain(Key::Escape);
    w.click("rename-group-Work");
    w.ctrl('a');
    w.typed(system);
    w.plain(Key::Enter);
    assert!(w.shows(&refusal));
    assert_eq!(w.db.get_categories().unwrap(), ["Work"]);
    w.close();
}

#[test]
fn the_old_name_of_a_renamed_group_is_never_reported_deleted() {
    let mut w = Windows::open("rename-delete", work);
    w.main.state.ask_delete_group("Gone".into());
    assert!(w.main.state.deleting_group.is_none());
    w.main.state.ask_delete_group("Work".into());
    assert!(w.main.state.deleting_group.is_some());
    w.close();
}

#[test]
fn a_group_is_renamed_in_place_and_the_shown_one_follows() {
    let mut w = Windows::open("rename-group", work);
    let alpha = w.id("alpha");
    w.click("group-Work");
    w.popup.state.group = Some("Work".to_owned());
    w.click("rename-group-Work");
    w.typed("shop");
    w.plain(Key::Enter);
    assert_eq!(w.db.get_categories().unwrap(), ["Workshop"]);
    assert_eq!((w.main.state.filter.as_deref(), w.ids()), (Some("Workshop"), vec![alpha]));
    assert_eq!(w.popup.state.group, None);
    // Esc keeps the name and the window.
    w.click("rename-group-Workshop");
    w.typed("x");
    w.plain(Key::Escape);
    assert_eq!(w.db.get_categories().unwrap(), ["Workshop"]);
    assert!(w.main.find("rename-field").is_none());
    // Leaving the field renames, also from the groups dialog.
    w.click("manage-groups");
    w.click("managed-rename-Workshop");
    w.typed("2");
    w.click("create-name");
    assert_eq!(w.db.get_categories().unwrap(), ["Workshop2"]);
    w.close();
}

#[test]
fn deleting_a_group_asks_and_keeps_its_entries() {
    let mut w = Windows::open("delete-group", work);
    w.click("group-Work");
    w.click("delete-group-Work");
    assert!(w.shows("Delete group \"Work\"? Items will NOT be deleted."));
    w.plain(Key::Escape);
    assert_eq!(w.db.get_categories().unwrap(), ["Work"]);
    w.click("manage-groups");
    w.click("managed-delete-Work");
    w.plain(Key::Enter);
    assert!(w.db.get_categories().unwrap().is_empty());
    assert!(w.shows("Group \"Work\" deleted"));
    assert_eq!((w.main.state.filter.as_deref(), w.ids().len()), (None, 2));
    assert!(w.popup.state.list.groups.is_empty() && w.copied.borrow().is_empty());
    w.close();
}

#[test]
fn making_a_group_secure_encrypts_it_and_closes_what_showed_it() {
    let mut w = Windows::open("secure-group", work);
    let alpha = w.id("alpha");
    w.popup.state.picked = w.popup.state.list.entries.iter().position(|e| e.id == alpha).unwrap();
    w.popup.state.open_preview();
    w.click("lock-group-Work");
    assert_eq!(w.db.secure_groups().unwrap(), ["Work"]);
    assert!(w.db.get_item_payload(alpha).unwrap().1.starts_with("enc:v1:"));
    assert!(w.shows("Group encrypted and kept out of history"));
    assert!(w.popup.state.preview.is_none() && w.popup.state.list.entries.len() == 1);
    assert!(!w.shows("alpha") && w.main.find("secure-Work").is_some());
    w.click("lock-group-Work");
    assert!(w.db.secure_groups().unwrap().is_empty());
    assert!(w.shows("Group is no longer secure"));
    // As in the app, what was encrypted stays so.
    assert!(w.db.get_item_payload(alpha).unwrap().1.starts_with("enc:v1:") && !w.shows("alpha"));
    w.close();
}

#[test]
fn a_group_with_images_cannot_be_made_secure() {
    let mut w = Windows::open("secure-image", |db| {
        let id = db.insert_image("hash", b"png", b"thumb").unwrap();
        db.create_group("Work".into()).unwrap();
        db.add_to_group(id, "Work".into()).unwrap();
    });
    w.click("lock-group-Work");
    assert!(w.shows("Failed: Remove images and files from this group first"));
    assert!(w.db.secure_groups().unwrap().is_empty());
    w.close();
}

#[test]
fn the_shown_groups_tag_removes_the_entry_from_it() {
    let mut w = Windows::open("unfile", work);
    let alpha = w.id("alpha");
    let tag = format!("unfile-{alpha}-Work");
    assert!(w.main.find(&tag).is_none());
    w.click("group-Work");
    w.click(&tag);
    assert!(w.ids().is_empty() && w.copied.borrow().is_empty());
    assert_eq!(w.db.get_categories().unwrap(), ["Work"]);
    assert_eq!(w.db.sidebar_counts().unwrap().groups["Work"], 0);
    assert!(w.popup.state.list.entries.iter().any(|e| e.id == alpha && e.groups.is_empty()));
    w.close();
}

#[test]
fn cards_show_group_names_sections_and_what_kind_of_text_it_is() {
    let mut w = Windows::open("cards", |db| {
        db.insert_item("https://www.example.com/docs".into(), None).unwrap();
        db.insert_item("SELECT * FROM t".into(), None).unwrap();
    });
    for wanted in ["EXAMPLE.COM", "/docs", "SQL", "TODAY", "just now"] {
        assert!(w.shows(wanted), "no {wanted}");
    }
    w.db.create_group("Work".into()).unwrap();
    w.db.add_to_group(w.id("SELECT * FROM t"), "Work".into()).unwrap();
    w.popup.update(|s, _| s.reread());
    w.settle();
    w.click(&format!("pill-{}-Work", w.id("SELECT * FROM t")));
    assert_eq!(w.main.state.filter.as_deref(), Some("Work"));
    w.close();
}

#[test]
fn a_long_card_expands_and_collapses_without_copying() {
    let long = "one\ntwo\nthree\nfour";
    let mut w = Windows::open("more", |db| {
        db.insert_item(long.into(), None).unwrap();
    });
    let id = w.id(long);
    w.click(&format!("more-{id}"));
    assert!(w.shows("Show less"));
    w.click(&format!("more-{id}"));
    assert!(w.shows("Show more") && w.copied.borrow().is_empty());
    w.close();
}

#[test]
fn entries_are_sectioned_and_dated_as_in_the_app() {
    let now = Utc.with_ymd_and_hms(2026, 3, 10, 18, 0, 0).unwrap();
    for (created, title, age) in [
        ("2026-03-10 17:59:40", "Today", "just now"),
        ("2026-03-10 17:55:00", "Today", "5m ago"),
        ("2026-03-10 09:00:00", "Today", "9h ago"),
        ("2026-03-09 10:00:00", "Yesterday", "Yesterday"),
        ("2026-03-05 10:00:00", "This Week", "Thu"),
        ("2026-02-01 10:00:00", "Earlier", "Feb 1"),
    ] {
        let entry = Entry { created_at: created.to_owned(), ..Entry::default() };
        assert_eq!((section(&entry, &now), relative(created, now)), (title, age.to_owned()), "{created}");
    }
}

#[test]
fn code_and_addresses_are_recognised_as_in_the_app() {
    for (content, language) in [
        ("const a = 1", Some("JS/TS")),
        ("def f():", Some("Python")),
        ("from os import path", Some("Python")),
        ("<div>", Some("HTML")),
        ("select * from t", Some("SQL")),
        ("git status", Some("Shell")),
        (r#"{"name":"ortu"}"#, Some("JSON")),
        ("plain words", None),
    ] {
        assert_eq!(code_language(content), language, "{content}");
    }
    assert_eq!(url_parts("https://www.a.com/"), Some(("a.com".into(), String::new())));
    assert_eq!(url_parts("http://a.com:80/x?y"), Some(("a.com".into(), "/x?y".into())));
    assert_eq!(url_parts("see https://a.com"), None);
}
