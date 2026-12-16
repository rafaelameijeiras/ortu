//! Main window state, keyboard routing and synchronization with the popup.
//! The popup owns the paste stack and capture pause; it answers with `sync`.

mod editing;
mod presentation;
mod render;
mod snippet_actions;
mod transfers;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use ortu_core::db::{ClipboardDB, SidebarCounts};
use ortu_core::{crypto, paste};
use rune::{
    App, AppHandle, AppSpec, Icon, Image, ImageCache, Key, KeyEvent, MacWindowOptions,
    TextEdit, Tx, Waker, WindowOptions, WindowSpec,
};

use crate::context_menu::{self, Menu, Menus, Pick};
use crate::browse::{self, Action, Choice, Context, Listing, Mode};
use crate::editor::{Editor, Edits, Stored};
use crate::entry::{Entry, Preview};
use crate::palette::{Palette, palette};
use crate::picker::{self, Picker, Picks};
use crate::preview::{self, Previews, Shown};
use crate::snippets::{Snippets, Snips};
use crate::transfer::{Passwords, Transfer, Transfers};
use crate::{Popup, icons};
use presentation::{file_picture, lines, row_key, stack_label};
use render::view;

/// The window's key.
const WINDOW: &str = "ortu-main";
/// What a compositor matches its rules on.
const APP_ID: &str = "ortu-rune-main";
const SIZE: (f32, f32) = (1000.0, 700.0);
const MIN_SIZE: (f32, f32) = (640.0, 420.0);
const SIDEBAR: f32 = 192.0;
/// macOS: a standard titled window. The default draws the content under the
/// title bar, where the close, minimise and zoom buttons cover the first row.
const NATIVE_TITLEBAR: rune::Chrome = rune::Chrome { full_size_content: false, ..rune::Chrome::DEFAULT };

const HEADER: f32 = 44.0;
/// What a card takes in the list, to estimate rows not drawn yet and page jumps.
const ROW: f32 = 92.0;
const LIST: &str = "list";
/// How long a confirmation message stays.
const NOTICE: Duration = Duration::from_secs(2);
/// The built-in filters: the name the history search knows, the label and the icon.
const FILTERS: [(&str, &str, &Icon); 4] = [
    ("URL", "URLs", &icons::URL),
    ("Text", "Text", &icons::FILES),
    ("Images", "Images", &icons::IMAGES),
    ("Files", "Files", &icons::FOLDER),
];

/// A group's name being edited.
struct Rename {
    old: String,
    name: TextEdit,
}

/// A line of the list: a section's title, or the entry at this position.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    Section(&'static str),
    Entry(usize),
}

pub struct Main {
    data_dir: PathBuf,
    db: Arc<ClipboardDB>,
    popup: AppHandle<Popup>,
    me: AppHandle<Main>,
    /// Entries pinned first, as shown; `offered` stays empty.
    list: Listing,
    lines: Vec<Line>,
    /// Thumbnails, one for each of `list.entries`.
    thumbs: Vec<Option<Image>>,
    cache: Option<ImageCache>,
    counts: Option<SidebarCounts>,
    secure: Vec<String>,
    query: TextEdit,
    /// The chosen filter or group.
    filter: Option<String>,
    /// The selected entry.
    picked: usize,
    expanded: HashSet<i64>,
    preview: Option<Shown>,
    picker: Option<Picker>,
    /// Entry waiting for the deletion to be confirmed, and the question.
    deleting: Option<(i64, &'static str)>,
    /// The groups dialog, holding the name of a group to create.
    managing: Option<TextEdit>,
    /// Why the dialog did not create it.
    refused: Option<String>,
    renaming: Option<Rename>,
    /// The group waiting for its deletion to be confirmed.
    deleting_group: Option<String>,
    /// The popup's paste stack, and what to show for each of it.
    stack: Vec<(i64, String)>,
    stack_open: bool,
    paused: bool,
    notice: Option<String>,
    /// Counts the notices, so that an old timer does not remove a newer one.
    noticed: u64,
    size: Cell<(f32, f32)>,
    /// The theme in use and the chosen accent, noted while drawing because rows cannot ask.
    dark: Cell<bool>,
    accent: Cell<Option<[u8; 3]>>,
    /// Puts an entry on the clipboard. Tests replace it, to leave the real one alone.
    copier: Box<dyn Fn(i64) -> Result<(), String>>,
    /// Puts transformed text on the clipboard, flagged when secret. Tests replace it too.
    writer: Box<dyn Fn(String, bool) -> Result<(), String>>,
    /// The "Add Item" or "Edit Item" dialog.
    editor: Option<Editor>,
    /// The entry whose "Copy as" dialog is open.
    copying: Option<Stored>,
    /// The one secret shown in clear, on the selected card only.
    revealed: Option<(Stored, String)>,
    /// The "more" menu of the top bar.
    menu: bool,
    /// The open menu of an entry.
    entry_menu: Option<Menu>,
    snippets: Option<Snippets>,
    /// The "Export Data" or "Import Data" dialog.
    transfer: Option<Transfer>,
    busy: Option<&'static str>,
    passwords: Passwords,
}

impl Main {
    fn palette(&self) -> Palette {
        palette(self.dark.get(), self.accent.get())
    }

    /// Takes up the popup's paste stack and pause, and reads everything again.
    pub fn sync(&mut self, stack: Vec<i64>, paused: bool) {
        self.paused = paused;
        self.stacked(stack);
        self.refresh();
    }

    fn stacked(&mut self, ids: Vec<i64>) {
        let items = self.db.get_items_by_ids(&ids).unwrap_or_else(|e| {
            eprintln!("cannot read the paste stack: {e}");
            Vec::new()
        });
        self.stack = items.into_iter().map(|item| (item.id, stack_label(Entry::from(item)))).collect();
    }

    /// Reads again, keeping the selected entry; whatever showed a deleted one closes.
    fn refresh(&mut self) {
        let selected = self.selected();
        self.reload();
        if let Some(n) = self.list.entries.iter().position(|e| Some(e.id) == selected) {
            self.picked = n;
        }
        let db = self.db.clone();
        let gone = |id| db.get_items_by_ids(&[id]).is_ok_and(|items| items.is_empty());
        if self.preview.as_ref().is_some_and(|p| p.outdated(&db)) {
            self.close_preview();
        }
        if self.picker.as_ref().is_some_and(|p| gone(p.id)) {
            self.close_picker();
        }
        if self.deleting.is_some_and(|(id, _)| gone(id)) {
            self.deleting = None;
        }
        let edited = self.editor.as_ref().and_then(|e| e.of.as_ref());
        if edited.into_iter().chain(&self.copying).any(|of| of.outdated(&db)) {
            self.close_dialog();
        }
        if let Some(open) = &mut self.snippets {
            open.reload(&db);
        }
        let selected = self.selected();
        self.revealed.take_if(|(of, _)| Some(of.id) != selected || of.outdated(&db));
    }

    fn reload(&mut self) {
        self.list = Listing::load(&self.db, self.filter.as_deref(), &self.query.text).unwrap_or_else(|e| {
            eprintln!("cannot read the history: {e}");
            Listing::default()
        });
        // Groups are in the sidebar, not among the results.
        self.list.offered.clear();
        self.list.entries.sort_by_key(|e| !e.pinned);
        self.counts = self.db.sidebar_counts().inspect_err(|e| eprintln!("cannot count the history: {e}")).ok();
        self.secure = self.db.secure_groups().unwrap_or_default();
        self.lines = lines(&self.list.entries, Local::now());
        let mut files_read = 0;
        self.thumbs = self
            .list
            .entries
            .iter()
            .map(|e| {
                let bytes = match &e.image {
                    Some(hash) => self.db.get_blob_thumb(hash).ok()?,
                    None => file_picture(e, &mut files_read)?,
                };
                Some(self.cache.as_ref()?.load(bytes))
            })
            .collect();
        self.picked = self.picked.min(self.list.entries.len().saturating_sub(1));
    }

    fn search(&mut self, tx: &mut Tx) {
        self.picked = 0;
        self.revealed = None;
        self.reload();
        tx.scroll_to_y(LIST, 0.0);
    }

    fn show_filter(&mut self, filter: Option<String>, tx: &mut Tx) {
        self.filter = filter;
        self.search(tx);
    }

    fn selected(&self) -> Option<i64> {
        self.list.entries.get(self.picked).map(|e| e.id)
    }

    /// Selects a card; a secret shown on another one is dropped.
    fn select(&mut self, n: usize) {
        self.picked = n;
        let selected = self.selected();
        self.revealed.take_if(|(of, _)| Some(of.id) != selected);
    }

    /// Drops every clear or edited copy of an entry.
    fn forget(&mut self) {
        self.revealed = None;
        self.menu = false;
        self.snippets = None;
        self.transfer = None;
        self.close_dialog();
    }

    fn open_dialog(&mut self) {
        self.query.focused = false;
        self.stack_open = false;
        self.menu = false;
    }

    /// After a change to the history: the popup reads it again and answers with `sync`.
    fn changed(&mut self) {
        self.refresh();
        self.popup.update(|popup, _| popup.reread());
    }

    fn notify(&mut self, message: impl Into<String>) {
        self.notice = Some(message.into());
        self.noticed += 1;
        let (me, noticed) = (self.me.clone(), self.noticed);
        std::thread::spawn(move || {
            std::thread::sleep(NOTICE);
            me.update(move |s, _| {
                if s.noticed == noticed {
                    s.notice = None;
                }
            });
        });
    }

    /// Copies the entry and stays open: the main window never pastes.
    fn copy(&mut self, n: usize) {
        let Some(id) = self.list.entries.get(n).map(|e| e.id) else { return };
        self.select(n);
        self.copy_id(id);
    }

    fn copy_id(&mut self, id: i64) {
        match (self.copier)(id) {
            Ok(()) => self.notify("Copied to clipboard"),
            Err(e) => self.notify(format!("Failed: {e}")),
        }
    }

    fn pin(&mut self) {
        let Some(id) = self.selected() else { return };
        if let Err(e) = self.db.toggle_permanent(id) {
            self.notify(format!("Failed: {e}"));
        }
        self.changed();
    }

    fn delete(&mut self) {
        let Some(entry) = self.list.entries.get(self.picked) else { return };
        match browse::delete_question(entry, &self.list.groups) {
            Some(question) => self.deleting = Some((entry.id, question)),
            None => self.remove(entry.id),
        }
    }

    fn toggle_groups(&mut self) {
        match self.managing {
            Some(_) => self.close_groups(),
            None => {
                let mut name = TextEdit::new("");
                name.focused = true;
                self.managing = Some(name);
                self.query.focused = false;
                self.stack_open = false;
            }
        }
    }

    fn close_groups(&mut self) {
        self.managing = None;
        self.refused = None;
        self.renaming = None;
        self.query.focused = true;
    }

    fn create_group(&mut self) {
        let Some(typed) = &self.managing else { return };
        let name = typed.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.refused = picker::reserved(&self.list.system, &name);
        if self.refused.is_some() {
            return;
        }
        // As in the app, a name already taken is only logged and stays in the field.
        match self.db.create_group(name) {
            Ok(_) => {
                if let Some(typed) = &mut self.managing {
                    typed.clear();
                }
                self.changed();
            }
            Err(e) => eprintln!("cannot create the group: {e}"),
        }
    }

    fn start_rename(&mut self, group: &str) {
        let mut name = TextEdit::new(group);
        name.focused = true;
        self.query.focused = false;
        if let Some(typed) = &mut self.managing {
            typed.focused = false;
        }
        self.renaming = Some(Rename { old: group.to_owned(), name });
    }

    fn end_rename(&mut self) {
        self.renaming = None;
        match &mut self.managing {
            Some(typed) => typed.focused = true,
            None => self.query.focused = true,
        }
    }

    /// Renames to what is typed; on refusal the field stays, as in the app.
    fn rename(&mut self) {
        let Some(Rename { old, name }) = &self.renaming else { return };
        let (old, new) = (old.clone(), name.text.trim().to_owned());
        if new.is_empty() {
            return;
        }
        if let Some(reason) = picker::reserved(&self.list.system, &new) {
            match self.managing {
                Some(_) => self.refused = Some(reason),
                None => self.notify(reason),
            }
            return;
        }
        if let Err(e) = self.db.rename_group(old.clone(), new.clone()) {
            eprintln!("cannot rename the group: {e}");
            return;
        }
        if self.filter.as_ref() == Some(&old) {
            self.filter = Some(new);
        }
        self.refused = None;
        self.end_rename();
        self.changed();
    }

    fn ask_delete_group(&mut self, group: String) {
        // Pressing the button leaves a rename field first, which may have renamed this group.
        if !self.db.get_categories().is_ok_and(|groups| groups.contains(&group)) {
            return;
        }
        self.deleting_group = Some(group);
    }

    fn delete_group(&mut self, name: String) {
        match self.db.delete_group(name.clone()) {
            Ok(()) => {
                if self.filter.as_ref() == Some(&name) {
                    self.filter = None;
                }
                self.notify(format!("Group \"{name}\" deleted"));
            }
            Err(e) => self.notify(format!("Failed: {e}")),
        }
        self.changed();
    }

    fn toggle_secure(&mut self, group: &str) {
        let secure = !self.secure.iter().any(|g| g == group);
        let dir = &self.data_dir;
        match self.db.set_group_secure_and_seal(group, secure, || crypto::get_or_create_key(dir)) {
            Ok(()) if secure => self.notify("Group encrypted and kept out of history"),
            Ok(()) => self.notify("Group is no longer secure"),
            Err(e) => self.notify(format!("Failed: {e}")),
        }
        self.changed();
    }

    fn unfile(&mut self, id: i64, group: String) {
        if let Err(e) = self.db.remove_from_group(id, group) {
            eprintln!("cannot remove the entry from the group: {e}");
        }
        self.changed();
    }

    fn cancel(&mut self) {
        self.deleting = None;
        self.deleting_group = None;
    }

    fn confirm(&mut self) {
        if let Some(name) = self.deleting_group.take() {
            self.delete_group(name);
        } else if let Some((id, _)) = self.deleting.take() {
            self.remove(id);
        }
    }

    fn remove(&mut self, id: i64) {
        if let Err(e) = self.db.delete_item(id) {
            self.notify(format!("Failed: {e}"));
        }
        self.changed();
    }

    fn queue(&mut self) {
        let Some(id) = self.selected() else { return };
        self.popup.update(move |popup, _| popup.push_stack(id));
        self.notify("Added to paste stack");
    }

    fn open_menu(&mut self, menu: Menu) {
        self.entry_menu = Some(menu);
        self.query.focused = false;
    }

    fn open_preview(&mut self) {
        let Some(entry) = self.list.entries.get(self.picked) else { return };
        self.preview = Some(Shown::new(entry, &self.db, self.cache.as_ref()));
        self.query.focused = false;
    }

    fn open_picker(&mut self) {
        let Some(id) = self.selected() else { return };
        self.query.focused = false;
        self.picker = Some(Picker::new(id));
    }

    fn open_settings(&mut self) {
        self.popup.update(|popup, _| popup.open_settings());
    }

    fn scroll_to_picked(&self, tx: &mut Tx) {
        if let Some(entry) = self.list.entries.get(self.picked) {
            tx.scroll_into_view(row_key(entry.id));
        }
    }

    fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.busy.is_some() {
            return true;
        }
        if self.entry_menu.is_some() {
            context_menu::key(self, ev, tx);
            return true;
        }
        // Nothing acts behind the backup and restore dialogs.
        if self.transfer.is_some() {
            if ev.key != Key::Escape {
                return false;
            }
            self.close_transfer();
            return true;
        }
        // A dialog's fields keep every key but this one.
        if self.editor.is_some() || self.copying.is_some() {
            if ev.key != Key::Escape {
                return false;
            }
            self.close_dialog();
            return true;
        }
        // Escape leaves the values asked for, then the editor, then the snippets.
        if let Some(open) = &mut self.snippets {
            if ev.key != Key::Escape {
                return false;
            }
            if open.filling.take().is_none() && open.draft.take().is_none() {
                self.close_snippets();
            }
            return true;
        }
        // The menu and the stack list close before the window does.
        if (self.menu || self.stack_open) && ev.key == Key::Escape {
            self.menu = false;
            self.stack_open = false;
            return true;
        }
        // A name being typed keeps every key but these.
        if self.deleting_group.is_none() && (self.managing.is_some() || self.renaming.is_some()) {
            let list = Context { mode: Mode::List, in_group: false, query_empty: false, selection: false, repeat: false, image: false };
            match (&ev.key, browse::main_action(ev, list)) {
                (Key::Escape, _) if self.renaming.is_some() => self.end_rename(),
                (Key::Escape, _) => self.close_groups(),
                (Key::Enter, _) if tx.key_repeat() => {}
                (Key::Enter, _) if self.renaming.is_some() => self.rename(),
                (Key::Enter, _) => self.create_group(),
                (_, Some(Action::ManageGroups)) => self.toggle_groups(),
                (_, Some(Action::Settings)) => self.open_settings(),
                _ => return false,
            }
            return true;
        }
        let (from, to) = self.query.range();
        let cx = Context {
            mode: if self.picker.is_some() {
                Mode::Picker
            } else if self.deleting.is_some() || self.deleting_group.is_some() {
                Mode::Confirm
            } else if self.preview.is_some() {
                Mode::Preview
            } else {
                Mode::List
            },
            in_group: false,
            query_empty: self.query.text.is_empty(),
            selection: from != to,
            repeat: tx.key_repeat(),
            image: self.preview.as_ref().is_some_and(|p| p.image.is_some()),
        };
        let Some(action) = browse::main_action(ev, cx) else { return false };
        match action {
            Action::Select(to) => {
                let room = self.size.get().1 - HEADER - 60.0;
                let page = browse::page_size(room, ROW);
                self.select(browse::moved(self.picked, self.list.entries.len(), page, to));
                self.scroll_to_picked(tx);
            }
            Action::Activate => match self.preview.as_ref().map(|p| p.id) {
                Some(id) => {
                    self.close_preview();
                    self.copy_id(id);
                }
                None => self.copy(self.picked),
            },
            Action::UseNth(n) => self.copy(n),
            Action::Preview => self.open_preview(),
            Action::ClosePreview => self.close_preview(),
            Action::Scroll(to) => {
                if let Some(shown) = &self.preview {
                    preview::scroll(shown, to, tx);
                }
            }
            Action::Zoom(factor) => preview::zoom_by(self, factor),
            Action::ZoomFit => preview::zoom_fit(self),
            Action::Delete => self.delete(),
            Action::Menu => {
                if let Some(id) = self.selected() {
                    self.scroll_to_picked(tx);
                    self.open_menu(Menu::at_card(id));
                }
            }
            Action::Confirm => self.confirm(),
            Action::Cancel => self.cancel(),
            Action::ManageGroups => self.toggle_groups(),
            Action::Pin => self.pin(),
            Action::Stack => self.queue(),
            Action::File => self.open_picker(),
            Action::Settings => self.open_settings(),
            // This is the main window already.
            Action::Main => {}
            Action::PickMove(to) => {
                if let Some(picker) = &mut self.picker {
                    picker.move_by(&self.list, to, tx);
                }
            }
            Action::Pick => {
                if let Some(choice) = self.picker.as_ref().and_then(|p| p.choice(&self.list)) {
                    self.pick(choice, tx);
                }
            }
            Action::ClosePicker => self.close_picker(),
            Action::Close => {
                self.forget();
                tx.close_window();
            }
            // The popup's own keys, which `main_action` does not give.
            Action::Copy | Action::Filter(_) | Action::ResetSize | Action::ToggleSize | Action::LeaveGroup | Action::Ignore => {}
        }
        true
    }
}

impl Previews for Main {
    fn shown(&mut self) -> &mut Option<Shown> {
        &mut self.preview
    }

    fn window_size(&self) -> (f32, f32) {
        self.size.get()
    }

    fn close_preview(&mut self) {
        self.preview = None;
        self.query.focused = true;
    }
}

impl Picks for Main {
    fn picker(&mut self) -> &mut Option<Picker> {
        &mut self.picker
    }

    fn search_field(&mut self) -> &mut TextEdit {
        &mut self.query
    }

    fn close_picker(&mut self) {
        self.picker = None;
        self.query.focused = true;
    }

    fn pick(&mut self, choice: Choice, _: &mut Tx) {
        let Some(id) = self.picker.as_ref().map(|p| p.id) else { return };
        match picker::file(&self.db, &self.data_dir, id, &choice) {
            Ok(()) => {
                self.close_picker();
                self.changed();
            }
            Err(e) => {
                if let Some(picker) = &mut self.picker {
                    picker.error = Some(e);
                }
            }
        }
    }
}

impl Menus for Main {
    const PASTES: bool = false;

    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.entry_menu
    }

    fn menu_entry(&self) -> Option<&Entry> {
        let id = self.entry_menu.as_ref()?.id;
        self.list.entries.iter().find(|e| e.id == id)
    }

    fn close_menu(&mut self) {
        self.entry_menu = None;
        self.query.focused = true;
    }

    fn run(&mut self, pick: Pick, id: i64, _: &mut Tx) {
        match pick {
            Pick::Use | Pick::Copy => self.copy_id(id),
            Pick::As(transform, label) => {
                self.copying = Stored::read(&self.db, id);
                self.copy_as(transform, label);
            }
            Pick::Preview => self.open_preview(),
            Pick::Pin => self.pin(),
            Pick::Stack => self.queue(),
            Pick::File => self.open_picker(),
            Pick::Edit => self.edit_entry(id),
            Pick::Mask => {
                let sealed = self.list.entries.iter().any(|e| e.id == id && e.preview == Preview::Sealed);
                self.set_sensitive(id, !sealed);
            }
            Pick::Delete => self.delete(),
            Pick::CopyAs | Pick::Back => {}
        }
    }
}

fn app(
    data_dir: PathBuf,
    db: Arc<ClipboardDB>,
    popup: AppHandle<Popup>,
    stack: Vec<i64>,
    paused: bool,
    setup: Option<fn(&mut Main, Waker)>,
) -> App<Main> {
    let spec = AppSpec::<Main> { setup, ..AppSpec::new("Ortu", SIZE, || unreachable!(), view) };
    let app = App::new(spec).chrome(NATIVE_TITLEBAR).app_id(APP_ID);
    let me = app.handle();
    app.on_key_capture(Main::key)
        .init(move || {
            let (dir, clips) = (data_dir.clone(), db.clone());
            let mut query = TextEdit::new("");
            query.focused = true;
            let mut main = Main {
                data_dir,
                db,
                popup,
                me,
                list: Listing::default(),
                lines: Vec::new(),
                thumbs: Vec::new(),
                cache: None,
                counts: None,
                secure: Vec::new(),
                query,
                filter: None,
                picked: 0,
                expanded: HashSet::new(),
                preview: None,
                picker: None,
                deleting: None,
                managing: None,
                refused: None,
                renaming: None,
                deleting_group: None,
                stack: Vec::new(),
                stack_open: false,
                paused: false,
                notice: None,
                noticed: 0,
                size: Cell::new(SIZE),
                dark: Cell::new(true),
                accent: Cell::new(None),
                copier: Box::new(move |id| paste::copy_item(&clips, id, || crypto::get_or_create_key(&dir))),
                writer: Box::new(paste::put_text_on_clipboard),
                editor: None,
                copying: None,
                revealed: None,
                menu: false,
                entry_menu: None,
                snippets: None,
                transfer: None,
                busy: None,
                passwords: Passwords::new(),
            };
            main.sync(stack, paused);
            // Pasting from the popup silently does nothing without this permission.
            #[cfg(target_os = "macos")]
            if !paste::accessibility_trusted() {
                main.notify("Check paste access in Privacy & Security. See Ortu Help for your macOS version.");
            }
            main
        })
        .on_focus(|s, focused, _| {
            if focused {
                s.refresh();
            }
        })
        .on_close_request(|s, _| {
        if s.busy.is_some() { rune::CloseResponse::Defer } else { rune::CloseResponse::Close }
    })
    .on_close(|s, _| s.forget())
}

/// The window to hand to `rune::open_window`, and the way to its state.
pub fn window(
    data_dir: PathBuf,
    db: Arc<ClipboardDB>,
    popup: AppHandle<Popup>,
    stack: Vec<i64>,
    paused: bool,
) -> (WindowSpec<Main>, AppHandle<Main>) {
    let setup: fn(&mut Main, Waker) = |s, waker| {
        s.cache = Some(ImageCache::new(waker));
        s.refresh();
    };
    let app = app(data_dir, db, popup, stack, paused, Some(setup));
    let view = app.handle();
    let options = WindowOptions { min_size: Some(MIN_SIZE), ..Default::default() };
    let spec = WindowSpec::from_app(WINDOW, app).configured_options(options.macos(MacWindowOptions::default()));
    (spec, view)
}

#[cfg(test)]
mod tests;
