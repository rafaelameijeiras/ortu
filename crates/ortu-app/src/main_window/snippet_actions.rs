//! Snippet actions and clipboard handoff for the main window.
use super::Main;
use crate::snippets::{Filling, Snippets, Snips};
use ortu_core::snippets as core_snippets;
use rune::TextEdit;
use std::collections::HashMap;

impl Main {
    pub(super) fn open_snippets(&mut self) {
        self.menu = false;
        self.open_dialog();
        let mut open = Snippets::default();
        open.reload(&self.db);
        self.snippets = Some(open);
    }

    /// Renders a snippet and copies it; the list of snippets stays.
    fn copy_snippet(&mut self, body: &str, inputs: HashMap<String, String>) {
        let clip = core_snippets::clipboard_value(&self.db);
        let copied = core_snippets::render(body, &clip, &inputs).and_then(|out| (self.writer)(out, false));
        match copied {
            Ok(()) => {
                if let Some(open) = &mut self.snippets {
                    open.filling = None;
                }
                self.notify("Snippet copied to clipboard");
            }
            Err(e) => self.notify(format!("Failed: {e}")),
        }
    }
}

impl Snips for Main {
    fn snippets(&mut self) -> &mut Option<Snippets> {
        &mut self.snippets
    }

    fn unused_field(&mut self) -> &mut TextEdit {
        &mut self.query
    }

    fn save_snippet(&mut self) {
        let Some(draft) = self.snippets.as_ref().and_then(|open| open.draft.as_ref()) else { return };
        let (name, body) = (draft.name.text.trim().to_owned(), draft.body.text.clone());
        if name.is_empty() || body.trim().is_empty() {
            return self.notify("Name and body required");
        }
        match self.db.upsert_snippet(name, body) {
            Ok(()) => {
                if let Some(open) = &mut self.snippets {
                    open.draft = None;
                    open.reload(&self.db);
                }
                self.notify("Snippet saved");
            }
            Err(e) => self.notify(format!("Failed: {e}")),
        }
    }

    fn use_snippet(&mut self, id: i64) {
        let Some(open) = &mut self.snippets else { return };
        let Some(snippet) = open.list.iter().find(|s| s.id == id) else { return };
        match Filling::of(snippet) {
            Some(filling) => open.filling = Some(filling),
            None => {
                let body = snippet.body.clone();
                self.copy_snippet(&body, HashMap::new());
            }
        }
    }

    fn fill_snippet(&mut self) {
        let Some(filling) = self.snippets.as_ref().and_then(|open| open.filling.as_ref()) else { return };
        let inputs = filling.fields.iter().map(|(label, typed)| (label.clone(), typed.text.clone())).collect();
        let body = filling.body.clone();
        self.copy_snippet(&body, inputs);
    }

    fn delete_snippet(&mut self, id: i64) {
        if let Err(e) = self.db.delete_snippet(id) {
            self.notify(format!("Failed: {e}"));
        }
        if let Some(open) = &mut self.snippets {
            open.reload(&self.db);
        }
    }

    fn close_snippets(&mut self) {
        self.snippets = None;
        self.query.focused = true;
    }
}
