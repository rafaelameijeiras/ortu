//! Own the file dialogs, worker lifecycle and completion callbacks for Main.
//! The transfer widgets live in crate::transfer.
use super::Main;
use crate::transfer::{self, Passwords, Picked, Transfer, Transfers};
use chrono::Utc;
use ortu_core::{crypto, db::ClipboardDB, files::validate_path};
use rune::{FileDialogResult, Tx};
use std::path::PathBuf;

impl Main {
    pub(super) fn open_transfer(&mut self, transfer: Transfer) {
        self.menu = false;
        self.open_dialog();
        self.passwords = Passwords::new();
        self.transfer = Some(transfer);
    }

    /// "Backup", with the open group already ticked.
    pub(super) fn open_backup(&mut self) {
        let group = self.filter.clone().filter(|f| self.list.groups.contains(f));
        self.open_transfer(Transfer::Backup(group.into_iter().collect(), false));
    }

    // Only the UI thread changes dialog state. The worker owns its inputs and
    // returns through Rune's event queue. A launch failure is handled inline.
    pub(super) fn run_transfer<T: Send + 'static>(
        &mut self,
        status: &'static str,
        work: impl FnOnce(&ClipboardDB) -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Main, Result<T, String>) + Copy + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.notice = None;
        self.busy = Some(status);
        let (me, db) = (self.me.clone(), self.db.clone());
        let started = std::thread::Builder::new().name("ortu-transfer".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let db = db.transfer_connection().map_err(|e| e.to_string())?;
                work(&db)
            })).unwrap_or_else(|_| Err("Transfer interrupted".into()));
            me.update(move |s, _| {
                s.busy = None;
                finish(s, result);
            });
        });
        if let Err(error) = started {
            self.busy = None;
            finish(self, Err(error.to_string()));
        }
    }

    fn chosen_path(&mut self, chosen: FileDialogResult, action: &str) -> Option<PathBuf> {
        match chosen.map_err(|e| e.to_string()).and_then(|path| path.map(validate_path).transpose()) {
            Ok(path) => path,
            Err(error) => {
                self.notify(format!("{action} failed: {error}"));
                None
            }
        }
    }

    fn write_chosen(
        &mut self,
        chosen: FileDialogResult,
        done: &'static str,
        write: impl FnOnce(&ClipboardDB, PathBuf) -> Result<(), String> + Send + 'static,
    ) {
        let Some(path) = self.chosen_path(chosen, "Export") else { return };
        self.run_transfer("Exporting…", move |db| write(db, path), move |s, result| {
            match result {
                Ok(()) => {
                    if matches!(s.transfer, Some(Transfer::Backup(..))) {
                        s.close_transfer();
                    }
                    s.notify(done);
                }
                Err(e) => s.notify(format!("Export failed: {e}")),
            }
        });
    }

    pub(super) fn export_all(&mut self, tx: &mut Tx) {
        self.menu = false;
        let options = transfer::options("Text", "txt", Some("ortu_full_export.txt".to_owned()));
        tx.save_file(options, |s: &mut Main, chosen, _| {
            s.write_chosen(chosen, "Export successful", |db, path| db.export_all_txt(path).map_err(|e| e.to_string()));
        });
    }

    pub(super) fn export_group(&mut self, group: String, tx: &mut Tx) {
        // As with deletion, leaving a rename field may just have renamed this group.
        if !self.db.get_categories().is_ok_and(|groups| groups.contains(&group)) {
            return;
        }
        let options = transfer::options("Text", "txt", Some(format!("{group}_export.txt")));
        tx.save_file(options, |s: &mut Main, chosen, _| {
            s.write_chosen(chosen, "Exported", move |db, path| db.export_group(group, path).map_err(|e| e.to_string()));
        });
    }

    /// Writes the backup, unless its dialog was cancelled while the file was being chosen.
    pub(super) fn backup(&mut self, chosen: FileDialogResult) {
        let Some(Transfer::Backup(groups, ungrouped)) = &self.transfer else { return };
        let (groups, ungrouped) = (groups.clone(), *ungrouped);
        let password = self.passwords.entered().map(str::to_owned);
        let dir = self.data_dir.clone();
        self.write_chosen(chosen, "Export successful", move |db, path| {
            db.backup_selection_to_file(&path, Some(groups), ungrouped, password.as_deref(), || crypto::get_or_create_key(&dir))
        });
    }

    /// Remembers the chosen backup and whether it asks for a password, unless its dialog was
    /// cancelled while the file was being chosen. Nothing is restored yet.
    fn pick_backup(&mut self, chosen: FileDialogResult) {
        if !matches!(self.transfer, Some(Transfer::Restore { .. })) {
            return;
        }
        let Some(path) = self.chosen_path(chosen, "Import") else { return };
        self.run_transfer("Reading backup…", move |_| {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            Ok(Picked { path, protected: crypto::is_protected_backup(&text), error: None })
        }, |s, result| match result {
            Ok(picked) => {
                s.passwords = Passwords::new();
                if let Some(Transfer::Restore { file, .. }) = &mut s.transfer {
                    *file = Some(picked);
                }
            }
            Err(e) => s.notify(format!("Import failed: {e}")),
        });
    }

    fn restore(&mut self) {
        let Some(Transfer::Restore { replace, file: Some(file) }) = &self.transfer else { return };
        let (replace, path) = (*replace, file.path.clone());
        let mode = if replace { "replace" } else { "merge" };
        let dir = self.data_dir.clone();
        let password = self.passwords.entered().map(str::to_owned);
        self.run_transfer("Restoring backup…", move |db| {
            db.restore_from_file_with(&path, mode, || crypto::get_or_create_key(&dir), password.as_deref())
        }, move |s, result| {
            if let Err(e) = result {
                // Leave the selected file in place for a retry with a new password.
                if let Some(Transfer::Restore { file: Some(file), .. }) = &mut s.transfer {
                    file.error = Some(format!("Import failed: {e}"));
                }
                return;
            }
            s.restored(replace);
        });
    }

    fn restored(&mut self, replace: bool) {
        self.close_transfer();
        // The group being shown may be gone.
        let groups = self.db.get_categories().unwrap_or_default();
        if self.filter.as_ref().is_some_and(|f| self.list.groups.contains(f) && !groups.contains(f)) {
            self.filter = None;
        }
        if replace {
            self.revealed = None;
            self.expanded.clear();
            self.popup.update(|popup, _| popup.replaced());
            self.refresh();
        } else {
            self.changed();
        }
        self.notify("Import successful");
    }
}

impl Transfers for Main {
    fn transfer(&mut self) -> &mut Option<Transfer> {
        &mut self.transfer
    }

    fn passwords(&mut self) -> &mut Passwords {
        &mut self.passwords
    }

    fn close_transfer(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.transfer = None;
        self.passwords = Passwords::new();
        self.query.focused = true;
    }

    fn choose_file(&mut self, tx: &mut Tx) {
        if self.busy.is_some() {
            return;
        }
        match self.transfer {
            Some(Transfer::Backup(..)) => {
                if !self.passwords.match_up() {
                    // Said in the dialog, under the field that has to be fixed.
                    self.passwords.mismatch = true;
                    return;
                }
                let name = format!("ortu_backup_{}.json", Utc::now().format("%Y-%m-%d"));
                tx.save_file(transfer::options("JSON", "json", Some(name)), |s: &mut Main, chosen, _| s.backup(chosen));
            }
            Some(Transfer::Restore { .. }) => {
                tx.open_file(transfer::options("JSON", "json", None), |s: &mut Main, chosen, _| s.pick_backup(chosen));
            }
            None => {}
        }
    }

    fn restore_picked(&mut self) {
        self.restore();
    }
}
