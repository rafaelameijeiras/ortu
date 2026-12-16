//! Entry editing, masking and copy-as actions for the main window.
use super::Main;
use crate::editor::{Editor, Edits, Stored};
use crate::entry::{Entry, Preview};
use crate::picker;
use ortu_core::{crypto, paste};
use rune::TextEdit;

impl Main {
    pub(super) fn add_entry(&mut self) {
        self.open_dialog();
        // A built-in filter is no group to file into.
        let group = self.filter.as_ref().filter(|f| self.list.groups.contains(f));
        self.editor = Some(Editor::add(group.map_or("", String::as_str)));
    }

    /// Also asked by the popup, for an entry that may not be on screen here.
    pub fn edit_entry(&mut self, id: i64) {
        if self.busy.is_some() {
            return;
        }
        let item = self.db.get_items_by_ids(&[id]).ok().and_then(|mut items| items.pop());
        let Some(entry) = item.map(Entry::from) else { return };
        let text = entry.text;
        let Some(of) = Stored::read(&self.db, id) else { return };
        // A sealed text is edited in clear; saving seals it again.
        let content = if text && entry.preview == Preview::Sealed {
            let dir = &self.data_dir;
            match self.db.reveal_item(id, || crypto::get_or_create_key(dir)) {
                Ok(clear) => Some(clear),
                Err(e) => return self.notify(format!("Failed to edit: {e}")),
            }
        } else {
            text.then(|| of.raw.clone())
        };
        self.open_dialog();
        self.editor = Some(Editor::edit(of, content));
    }

    pub(super) fn open_copy_as(&mut self, id: i64) {
        self.copying = Stored::read(&self.db, id);
        self.open_dialog();
    }

    pub(super) fn set_sensitive(&mut self, id: i64, sensitive: bool) {
        let dir = &self.data_dir;
        let done = self.db.set_item_sensitive(id, sensitive, || crypto::get_or_create_key(dir));
        self.revealed = None;
        match done {
            Ok(()) if sensitive => self.notify("Masked & encrypted"),
            Ok(()) => self.notify("Unmasked"),
            Err(e) => self.notify(format!("Failed: {e}")),
        }
        self.changed();
    }

    pub(super) fn reveal(&mut self, id: i64) {
        let dir = &self.data_dir;
        match self.db.reveal_item(id, || crypto::get_or_create_key(dir)) {
            Ok(clear) => self.revealed = Stored::read(&self.db, id).map(|of| (of, clear)),
            Err(e) => self.notify(format!("Couldn't reveal: {e}")),
        }
    }
}

impl Edits for Main {
    fn editor(&mut self) -> &mut Option<Editor> {
        &mut self.editor
    }

    fn spare_field(&mut self) -> &mut TextEdit {
        &mut self.query
    }

    fn save_entry(&mut self) {
        let Some(editor) = &mut self.editor else { return };
        let label = Some(editor.label.text.trim().to_owned()).filter(|l| !l.is_empty());
        let content = match &editor.of {
            Some(of) if !editor.text => of.raw.clone(),
            // A secret keeps its spaces and final newline, which may be part of it.
            Some(of) if crypto::is_encrypted(&of.raw) => editor.content.text.clone(),
            _ => editor.content.text.trim().to_owned(),
        };
        if content.trim().is_empty() {
            return;
        }
        let dir = &self.data_dir;
        let key = || crypto::get_or_create_key(dir);
        let (saved, done, failed) = match &editor.of {
            Some(of) => (self.db.edit_item(of.id, content, label, key), "Item updated", "Failed to update"),
            None => {
                let group = editor.group.text.trim().to_owned();
                editor.error = picker::reserved(&self.list.system, &group);
                if editor.error.is_some() {
                    return;
                }
                let group = Some(group).filter(|g| !g.is_empty());
                let added = self.db.add_manual_item_and_seal(content, label, group, key);
                (added.map(|_| ()), "Item added", "Failed to add")
            }
        };
        match saved {
            Ok(()) => {
                self.close_dialog();
                self.notify(done);
            }
            Err(e) => self.notify(format!("{failed}: {e}")),
        }
        self.changed();
    }

    fn close_dialog(&mut self) {
        self.editor = None;
        self.copying = None;
        self.query.focused = true;
    }

    fn copy_as(&mut self, transform: &'static str, label: &'static str) {
        let Some(id) = self.copying.as_ref().map(|of| of.id) else { return };
        let dir = &self.data_dir;
        let copied = paste::transformed_item(&self.db, id, transform, || crypto::get_or_create_key(dir))
            .and_then(|(out, secret)| (self.writer)(out, secret));
        match copied {
            Ok(()) => {
                self.close_dialog();
                self.notify(format!("Copied as {label}"));
            }
            Err(e) => self.notify(format!("Failed: {e}")),
        }
    }
}
