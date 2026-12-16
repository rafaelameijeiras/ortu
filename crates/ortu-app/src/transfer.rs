//! The app's "Export Data" and "Import Data" dialogs, and what its file dialogs ask for.

use rune::tok;
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};

use crate::editor::{boxed, dialog};
use crate::palette::Palette;
use crate::icons;
use crate::ui::{icon_button, rule, small};

pub enum Transfer {
    /// "Backup": the ticked groups, and whether the entries in no group go too; nothing ticked
    /// means all data.
    Backup(Vec<String>, bool),
    /// "Restore": whether it replaces instead of merging, and the file picked so far.
    Restore { replace: bool, file: Option<Picked> },
}

/// The file chosen for a restore, read only enough to know whether it asks for a password.
pub struct Picked {
    pub path: std::path::PathBuf,
    /// Whether it was exported with a password.
    pub protected: bool,
    /// Why the last attempt to restore it failed, shown in the dialog.
    pub error: Option<String>,
}

/// The password fields of the dialogs. Both are masked, and a new set is made each time a dialog
/// opens or closes, so a password is not kept.
pub struct Passwords {
    pub password: TextEdit,
    /// Asked again when exporting, so a typing slip does not lock a backup for good.
    pub again: TextEdit,
    /// Set when an export was refused because the two differ; cleared by the next edit.
    pub mismatch: bool,
}

impl Passwords {
    pub fn new() -> Passwords {
        Passwords { password: TextEdit::new("").secure(), again: TextEdit::new("").secure(), mismatch: false }
    }

    /// The password typed, if any: an empty field means none.
    pub fn entered(&self) -> Option<&str> {
        Some(self.password.text.as_str()).filter(|t| !t.is_empty())
    }

    /// Whether an export may go ahead: with no password the repeat is hidden and does not count,
    /// even if something was typed in it before the first field was emptied.
    pub fn match_up(&self) -> bool {
        self.entered().is_none() || self.password.text == self.again.text
    }
}

/// A window that can show these dialogs.
pub trait Transfers: 'static {
    fn transfer(&mut self) -> &mut Option<Transfer>;
    fn passwords(&mut self) -> &mut Passwords;
    fn close_transfer(&mut self);
    /// Asks for the file to write or to read.
    fn choose_file(&mut self, tx: &mut Tx);
    /// Restores the file picked, with the password typed.
    fn restore_picked(&mut self);
}

/// A file dialog showing one kind of file, as the app's do.
pub fn options(kind: &str, extension: &str, name: Option<String>) -> FileDialogOptions {
    let mut options = FileDialogOptions::new().filter(kind, &[extension]);
    options.file_name = name;
    options
}

/// A tick box or radio button with its words.
fn choice(key: String, words: String, under: Option<&'static str>, on: bool, round: bool, p: &Palette) -> El {
    let mark = el()
        .size(12.0, 12.0)
        .radius(if round { 6.0 } else { 3.0 })
        .fill(if on { p.accent } else { Color::TRANSPARENT })
        .border(1.0, if on { p.accent } else { p.overlay.alpha(0.3) });
    let mut label = col().grow(1.0).min_w(0.0).gap(2.0);
    label = label.child(text(words.clone()).font(small(12.0, 500.0)).color(p.fg.alpha(0.75)).truncate());
    if let Some(under) = under {
        label = label.child(text(under).font(small(10.0, 400.0)).color(p.fg.alpha(0.35)));
    }
    row()
        .key(key)
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .radius(8.0)
        .center_y()
        .hover(p.overlay.alpha(0.05))
        .label(words)
        .child(mark)
        .child(label)
}

/// A masked field with its caption and an eye that shows what was typed. A field that is not
/// `usable` yet is dimmed and takes no focus.
fn secret<S: Transfers>(
    edit: &TextEdit,
    key: &'static str,
    caption: &'static str,
    usable: bool,
    pick: fn(&mut Passwords) -> &mut TextEdit,
    p: &Palette,
) -> El {
    let ink = if usable { p.fg.alpha(0.85) } else { p.fg.alpha(0.3) };
    // One line, so a masked field draws a dot per character instead of a fixed block of them.
    let field = text_input(edit, tok::TextStyle::new(13.0, 400.0).lh(22.0))
        .key(key)
        .label(caption)
        .single_line()
        .grow(1.0)
        .color(ink)
        .caret(p.fg, p.accent.alpha(0.3))
        .disabled(!usable)
        .on_edit(move |s: &mut S| {
            s.passwords().mismatch = false;
            pick(s.passwords())
        });
    let shown = edit.is_revealed();
    let (drawing, name) = if shown { (&icons::EYE_OFF, "Hide password") } else { (&icons::EYE, "Show password") };
    let eye = icon_button(format!("{key}-eye"), drawing, name, p.fg.alpha(if usable { 0.5 } else { 0.2 }), Color::TRANSPARENT)
        .disabled(!usable)
        .on_press_tx(move |s: &mut S, _| {
            let field = pick(s.passwords());
            field.set_revealed(!field.is_revealed());
        });
    col()
        .w_full()
        .gap(4.0)
        .child(text(caption).font(small(11.0, 500.0)).color(p.fg.alpha(if usable { 0.5 } else { 0.25 })))
        .child(boxed(p).child(row().w_full().gap(6.0).center_y().child(field).child(eye)))
}

pub fn view<S: Transfers>(open: &Transfer, groups: &[String], passwords: &Passwords, p: Palette) -> El {
    let (heading, go) = match open {
        Transfer::Backup(..) => ("Export Data", "Export"),
        Transfer::Restore { file: None, .. } => ("Import Data", "Select File"),
        Transfer::Restore { file: Some(_), .. } => ("Import Data", "Change File"),
    };
    let mut choices = col().key("choices").w_full().max_h(210.0).gap(1.0).scroll(ScrollSpec::default());
    match open {
        Transfer::Backup(ticked, ungrouped) => {
            let all = choice("export-check-all".into(), "All Data".into(), None, ticked.is_empty() && !ungrouped, false, &p)
                .on_press_tx(|s: &mut S, _| {
                    if let Some(Transfer::Backup(ticked, ungrouped)) = s.transfer() {
                        ticked.clear();
                        *ungrouped = false;
                    }
                });
            let loose = choice(
                "export-check-ungrouped".into(),
                "Not in a group".into(),
                Some("Entries that are in no group"),
                *ungrouped,
                false,
                &p,
            )
            .on_press_tx(|s: &mut S, _| {
                if let Some(Transfer::Backup(_, ungrouped)) = s.transfer() {
                    *ungrouped = !*ungrouped;
                }
            });
            choices = choices.child(all).child(loose).child(rule(p.overlay.alpha(0.07)));
            for group in groups {
                let name = group.clone();
                let line = choice(format!("export-check-{group}"), group.clone(), None, ticked.contains(group), false, &p);
                choices = choices.child(line.on_press_tx(move |s: &mut S, _| {
                    if let Some(Transfer::Backup(ticked, _)) = s.transfer() {
                        match ticked.iter().position(|g| *g == name) {
                            Some(n) => {
                                ticked.remove(n);
                            }
                            None => ticked.push(name.clone()),
                        }
                    }
                }));
            }
        }
        Transfer::Restore { replace, .. } => {
            let modes = [
                (false, "mode-merge", "Merge", "Combine with existing data"),
                (true, "mode-replace", "Replace", "Overwrite all existing data"),
            ];
            for (value, key, words, under) in modes {
                let line = choice(key.into(), words.into(), Some(under), *replace == value, true, &p);
                choices = choices.child(line.on_press_tx(move |s: &mut S, _| {
                    if let Some(Transfer::Restore { replace, .. }) = s.transfer() {
                        *replace = value;
                    }
                }));
            }
        }
    }
    let button = |key: &'static str, label: &'static str, ink: Color, fill: Color| {
        row().key(key).h(30.0).px(14.0).radius(8.0).center().fill(fill).label(label)
            .child(text(label).font(small(12.0, 600.0)).color(ink))
    };
    let picked = matches!(open, Transfer::Restore { file: Some(_), .. });
    let mut footer = row().w_full().gap(8.0).center_y().justify_end().child(
        button("transfer-cancel", "Cancel", p.fg.alpha(0.6), p.overlay.alpha(0.05))
            .on_press_tx(|s: &mut S, _| s.close_transfer()),
    );
    // Once a file is picked, choosing again is the lesser action and Restore the main one.
    footer = if picked {
        footer
            .child(
                button("transfer-go", go, p.fg.alpha(0.75), p.overlay.alpha(0.08))
                    .on_press_tx(|s: &mut S, tx| s.choose_file(tx)),
            )
            .child(button("transfer-restore", "Restore", p.on_accent, p.accent).on_press_tx(|s: &mut S, _| s.restore_picked()))
    } else {
        footer.child(button("transfer-go", go, p.on_accent, p.accent).on_press_tx(|s: &mut S, tx| s.choose_file(tx)))
    };
    let mut panel = col().child(text(heading).font(tok::TextStyle::new(14.0, 600.0)).color(p.fg)).child(choices);
    match open {
        Transfer::Backup(..) => {
            panel = panel.child(secret::<S>(&passwords.password, "transfer-password", "Password (optional)", true, |w| &mut w.password, &p));
            // Always there, so the dialog does not change size at the first letter.
            panel = panel.child(secret::<S>(
                &passwords.again,
                "transfer-password-again",
                "Repeat password",
                passwords.entered().is_some(),
                |w| &mut w.again,
                &p,
            ));
            if passwords.mismatch {
                panel = panel.child(text("The passwords do not match").font(small(11.0, 500.0)).color(p.danger));
            }
            let hint = if passwords.entered().is_some() {
                "The file is encrypted. Without this password it cannot be restored."
            } else {
                "Leave it empty to write a plain file."
            };
            panel = panel.child(text(hint).font(small(10.0, 400.0)).color(p.fg.alpha(0.35)));
        }
        Transfer::Restore { file: None, .. } => {}
        Transfer::Restore { file: Some(file), .. } => {
            let name = file.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            panel = panel.child(text(name).font(small(12.0, 500.0)).color(p.fg.alpha(0.75)).truncate());
            if file.protected {
                panel = panel.child(secret::<S>(
                    &passwords.password,
                    "transfer-password",
                    "Password of this backup",
                    true,
                    |w| &mut w.password,
                    &p,
                ));
            }
            if let Some(error) = &file.error {
                panel = panel.child(text(error.clone()).font(small(12.0, 500.0)).color(p.danger).wrap());
            }
        }
    }
    let panel = panel.child(footer);
    // As in the app, a click outside leaves it open.
    dialog::<S>("transfer", panel, 380.0, &p, |_| {})
}
