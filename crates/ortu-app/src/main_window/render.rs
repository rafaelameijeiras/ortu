//! Compose the history, sidebar and overlays from the current window state.
use super::presentation::{base_name, code_language, extension, relative, row_key, url_parts};
use super::{FILTERS, HEADER, LIST, Line, Main, ROW, Rename, SIDEBAR};
use crate::context_menu::{Menu, Menus};
use crate::entry::Preview;
use crate::palette::Palette;
use crate::prefs::Appearance;
use crate::transfer::Transfer;
use crate::ui::{confirm_view, icon_button, kbd, rule, small};
use crate::{context_menu, editor, icons, picker, preview, snippets, transfer};
use chrono::Local;
use rune::tok::{self, type_};
use rune::{
    Color, Cx, El, GrowthSpec, Icon, ScrollSpec, SurfaceFit, TextEdit, col, el, icon, row, text, text_input,
};

/// A pill that names a group or a kind.
fn pill(label: &str, ink: Color, p: &Palette) -> El {
    row()
        .h(17.0)
        .px(8.0)
        .radius(9.0)
        .center()
        .fill(p.overlay.alpha(0.07))
        .border(1.0, p.overlay.alpha(0.12))
        .child(text(label.to_uppercase()).font(small(9.0, 600.0)).color(ink))
}

/// The body of a card, by kind of entry as in the app. Everything comes from `Entry`, which
/// holds nothing of a sensitive one.
fn content(s: &Main, n: usize, p: &Palette) -> El {
    let entry = &s.list.entries[n];
    let open = s.expanded.contains(&entry.id);
    let body = col().w_full().min_w(0.0).gap(4.0);
    let line = tok::TextStyle::new(13.0, 400.0).lh(20.0);
    let words = |content: String, lines: usize| {
        let shown = text(content).font(line).color(p.fg.alpha(0.75)).wrap();
        if open { shown } else { shown.max_lines(lines) }
    };
    // The card's text is cut short; an expanded card shows all of it.
    let whole = || match &entry.preview {
        Preview::Text(full) if open => full.clone(),
        _ => entry.content.clone(),
    };
    let label = |description: &String| text(description.clone()).font(small(10.0, 600.0)).color(p.highlight.alpha(0.7)).truncate();
    match &entry.preview {
        Preview::Image => match s.thumbs.get(n).and_then(Option::as_ref) {
            Some(thumb) => body.child(el().size(200.0, 112.0).pixels_fit(thumb.pixels(), SurfaceFit::Fit)),
            None => body.child(words("Image".to_owned(), 1)),
        },
        Preview::Sealed => {
            let body = match &entry.description {
                Some(description) => body.child(label(description)),
                None => body,
            };
            let id = entry.id;
            let link = |key: String, label: &'static str| {
                row().key(key).label(label).child(text(label).font(small(10.0, 600.0)).color(p.accent.alpha(0.8)))
            };
            if let Some((_, clear)) = s.revealed.as_ref().filter(|(of, _)| of.id == id) {
                let secret = words(clear.clone(), 3).font(tok::TextStyle::new(13.0, 400.0).mono().lh(20.0));
                let hide = link(format!("hide-{id}"), "Hide").on_press_tx(|s: &mut Main, _| s.revealed = None);
                return body.child(secret).child(row().child(hide));
            }
            let lock = icon(&icons::LOCK, 13.0).color(p.pinned.alpha(0.7));
            let mut masked = row().gap(10.0).center_y().child(lock).child(words(entry.content.clone(), 1));
            if entry.text {
                masked = masked.child(link(format!("reveal-{id}"), "Reveal").on_press_tx(move |s: &mut Main, _| {
                    s.select(n);
                    s.reveal(id);
                }));
            }
            body.child(masked)
        }
        Preview::Text(paths) if entry.files => {
            let body = paths.lines().fold(body, |body, path| {
            let name = base_name(path);
            let badge = row()
                .size(36.0, 24.0)
                .radius(6.0)
                .center()
                .fill(p.overlay.alpha(0.05))
                .child(text(extension(name)).font(small(9.0, 700.0)).color(p.highlight.alpha(0.85)));
            let name = text(name.to_owned()).font(line).color(p.fg.alpha(0.7)).grow(1.0).min_w(0.0).truncate();
            body.child(row().w_full().gap(10.0).center_y().child(badge).child(name))
            });
            match s.thumbs.get(n).and_then(Option::as_ref) {
                Some(thumb) => body.child(el().size(200.0, 112.0).pixels_fit(thumb.pixels(), SurfaceFit::Fit)),
                None => body,
            }
        }
        Preview::Text(full) => match (&entry.description, url_parts(full), code_language(full)) {
            (Some(description), ..) => body.child(words(whole(), 2)).child(label(description)),
            (None, Some((host, path)), _) => {
                let shown = if path.is_empty() { host.clone() } else { path };
                body.child(label(&host.to_uppercase())).child(words(shown, 2))
            }
            (None, None, Some(language)) => {
                let code = words(whole(), 3).font(tok::TextStyle::new(12.0, 400.0).mono().lh(19.0));
                body.child(row().child(pill(language, p.highlight, p))).child(code)
            }
            _ => body.child(words(whole(), 3)),
        },
    }
}

fn card(s: &Main, n: usize) -> El {
    let p = s.palette();
    let entry = &s.list.entries[n];
    let (id, pinned, on) = (entry.id, entry.pinned, n == s.picked);
    let faint = p.fg.alpha(0.4);
    let button = |key: &str, drawing, name, ink| icon_button(format!("{key}-{id}"), drawing, name, ink, Color::TRANSPARENT);
    let (pin, pin_ink) = if pinned { ("Unpin", p.pinned) } else { ("Pin", faint) };
    let mut actions = row().gap(2.0).child(button("queue", &icons::STACK, "Add to paste stack", faint).on_press_tx(
        move |s: &mut Main, _| {
            s.select(n);
            s.queue();
        },
    ));
    let sealed = entry.preview == Preview::Sealed;
    if entry.text {
        if !sealed {
            actions = actions.child(button("as", &icons::COPY_AS, "Copy as\u{2026}", faint).on_press_tx(move |s: &mut Main, _| {
                s.select(n);
                s.open_copy_as(id);
            }));
        }
        let (drawing, name, ink) = match sealed {
            true => (&icons::LOCK, "Unmask & decrypt", p.pinned),
            false => (&icons::UNLOCK, "Mask & encrypt", faint),
        };
        actions = actions.child(button("mask", drawing, name, ink).on_press_tx(move |s: &mut Main, _| {
            s.select(n);
            s.set_sensitive(id, !sealed);
        }));
    }
    let actions = actions
        .child(button("pin", &icons::PIN, pin, pin_ink).on_press_tx(move |s: &mut Main, _| {
            s.select(n);
            s.pin();
        }))
        .child(button("edit", &icons::EDIT, "Edit", faint).on_press_tx(move |s: &mut Main, _| {
            s.select(n);
            s.edit_entry(id);
        }))
        .child(button("file", &icons::SAVE, "Add to group", faint).on_press_tx(move |s: &mut Main, _| {
            s.select(n);
            s.open_picker();
        }))
        .child(button("dots", &icons::MORE, "More actions", faint).on_press_tx(move |s: &mut Main, _| {
            s.select(n);
            s.open_menu(Menu::at_card(id));
        }));
    let mut body = col().grow(1.0).min_w(0.0).gap(4.0).child(content(s, n, &p));
    let long = matches!(&entry.preview, Preview::Text(t) if !entry.files && (t.lines().count() > 3 || t.len() > 250));
    if long {
        let label = if s.expanded.contains(&id) { "Show less" } else { "Show more" };
        body = body.child(
            row().key(format!("more-{id}")).child(text(label).font(small(10.0, 400.0)).color(faint)).on_press_tx(
                move |s: &mut Main, _| {
                    if !s.expanded.remove(&id) {
                        s.expanded.insert(id);
                    }
                },
            ),
        );
    }
    let mut meta = row().grow(1.0).min_w(0.0).gap(6.0).center_y().clip_rounded(0.0);
    if entry.groups.is_empty() {
        if let Some(category) = entry.category.clone().filter(|c| !c.is_empty()) {
            let key = format!("pill-{id}-{category}");
            meta = meta.child(pill(&category, p.fg.alpha(0.5), &p).key(key).on_press_tx(move |s: &mut Main, tx| {
                s.show_filter(Some(category.clone()), tx);
            }));
        }
    }
    for group in entry.groups.clone() {
        let key = format!("pill-{id}-{group}");
        let shown = s.filter.as_ref() == Some(&group);
        let name = group.clone();
        meta = meta.child(pill(&group, p.fg.alpha(0.5), &p).key(key).on_press_tx(move |s: &mut Main, tx| {
            s.show_filter(Some(name.clone()), tx);
        }));
        if shown {
            let key = format!("unfile-{id}-{group}");
            let remove = icon_button(key, &icons::CLOSE, "Remove from group", faint, Color::TRANSPARENT).size(17.0, 17.0);
            meta = meta.child(remove.on_press_tx(move |s: &mut Main, _| s.unfile(id, group.clone())));
        }
    }
    if entry.manual {
        meta = meta.child(pill("manual", p.accent, &p));
    }
    meta = meta.child(text(relative(&entry.created_at, Local::now())).font(small(10.0, 400.0)).color(faint));
    // The digit that copies this card with Ctrl or Cmd.
    if n < 9 {
        meta = meta.child(kbd((n + 1).to_string(), 9.0, &p));
    }
    let ink = if on { p.accent } else { faint };
    let copy = button("copy", &icons::COPY, "Copy", ink).on_press_tx(move |s: &mut Main, _| s.copy(n));
    let (fill, edge) = match (on, pinned) {
        (true, _) => (p.accent.alpha(0.08), p.accent.alpha(0.28)),
        (false, true) => (p.pinned.alpha(0.03), p.pinned.alpha(0.18)),
        (false, false) => (p.overlay.alpha(0.04), p.overlay.alpha(0.1)),
    };
    let mut card = col()
        .key(format!("card-{id}"))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .fill(fill)
        .border(1.0, edge)
        .child(row().w_full().gap(8.0).child(body).child(actions))
        .child(rule(p.overlay.alpha(0.07)))
        .child(row().w_full().gap(8.0).center_y().child(meta).child(copy))
        // As in the app: a click copies, except on a pinned card, which it selects.
        .on_press_tx(move |s: &mut Main, _| match pinned {
            true => s.select(n),
            false => s.copy(n),
        })
        .on_secondary_press(move |s: &mut Main, at, _| {
            s.select(n);
            s.open_menu(Menu::at_pointer(id, at));
        });
    // The mark on the left edge.
    if on || pinned {
        let mark = el().size(3.0, 32.0).radius(1.5).fill(if on { p.accent } else { p.pinned.alpha(0.5) });
        card = card.child(row().pin(Some(0.0), Some(0.0), None, Some(0.0)).center_y().child(mark));
    }
    card
}

fn line_key(s: &Main, n: usize) -> String {
    match s.lines[n] {
        Line::Section(title) => format!("section-{title}"),
        Line::Entry(n) => row_key(s.list.entries[n].id),
    }
}

fn line(s: &Main, n: usize) -> El {
    let p = s.palette();
    let content = match s.lines[n] {
        Line::Section(title) => {
            let ink = if title == "Pinned" { p.pinned.alpha(0.6) } else { p.fg.alpha(0.4) };
            col().w_full().pt(6.0).child(text(title.to_uppercase()).font(small(10.0, 600.0)).color(ink))
        }
        Line::Entry(n) => card(s, n),
    };
    col().key(line_key(s, n)).w_full().pb(6.0).child(content)
}

fn nav(key: String, drawing: Option<&'static Icon>, label: String, count: i64, on: bool, secure: bool, p: &Palette) -> El {
    let ink = p.fg.alpha(if on { 1.0 } else { 0.55 });
    let mut item = row().key(key.clone()).w_full().h(30.0).px(10.0).gap(10.0).radius(8.0).center_y();
    item = if on { item.fill(p.overlay.alpha(0.07)) } else { item.hover(p.overlay.alpha(0.05)) };
    if let Some(drawing) = drawing {
        item = item.child(icon(drawing, 13.0).color(if on { p.accent } else { p.fg.alpha(0.4) }));
    }
    item = item.child(text(label.clone()).font(tok::TextStyle::new(13.0, if on { 500.0 } else { 400.0 })).color(ink).grow(1.0).min_w(0.0).truncate());
    if secure {
        item = item.child(el().key(format!("secure-{label}")).label("Secure group").child(icon(&icons::LOCK, 11.0).color(p.accent)));
    }
    if count > 0 {
        item = item.child(text(count.to_string()).font(small(10.0, 400.0)).color(p.fg.alpha(0.32)));
    }
    item
}

/// The field a group is renamed in. Leaving it renames, as in the app.
fn rename_field(rename: &Rename, p: &Palette) -> El {
    let field = text_input(&rename.name, tok::TextStyle::new(13.0, 400.0).lh(22.0))
        .key("rename-field")
        .label("Group name")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(p.fg)
        .caret(p.fg, p.accent.alpha(0.3))
        .on_edit(|s: &mut Main| match &mut s.renaming {
            Some(rename) => &mut rename.name,
            None => &mut s.query,
        })
        .on_focus_change(|s: &mut Main, focused, _| {
            if !focused && s.renaming.is_some() {
                s.rename();
                // A refused name is dropped rather than left in a field nobody is in.
                s.renaming = None;
            }
        });
    row().w_full().h(30.0).px(10.0).radius(8.0).center_y().fill(p.overlay.alpha(0.05)).border(1.0, p.highlight.alpha(0.25)).child(field)
}

/// A button on a group's row.
fn group_button(key: String, drawing: &'static Icon, name: &'static str, ink: Color) -> El {
    icon_button(key, drawing, name, ink, Color::TRANSPARENT).size(18.0, 18.0)
}

fn sidebar(s: &Main, p: &Palette) -> El {
    let counts = s.counts.as_ref();
    let all = counts.map_or(0, |c| c.all);
    let mut built_in = col().w_full().padding(8.0).gap(1.0).child(
        nav("nav-all".into(), Some(&icons::EMPTY), "All History".into(), all, s.filter.is_none(), false, p)
            .on_press_tx(|s: &mut Main, tx| s.show_filter(None, tx)),
    );
    built_in = built_in.child(rule(p.overlay.alpha(0.07)));
    for (name, label, drawing) in FILTERS {
        let count = counts.map_or(0, |c| match name {
            "URL" => c.url,
            "Text" => c.text,
            "Images" => c.images,
            _ => c.files,
        });
        let on = s.filter.as_deref() == Some(name);
        built_in = built_in.child(
            nav(format!("nav-{name}"), Some(drawing), label.into(), count, on, false, p)
                .on_press_tx(move |s: &mut Main, tx| s.show_filter(Some(name.to_owned()), tx)),
        );
    }
    let mut groups = col().key("groups").grow(1.0).min_h(0.0).w_full().px(8.0).gap(1.0).scroll(ScrollSpec::default());
    for group in s.list.groups.clone() {
        let count = counts.and_then(|c| c.groups.get(&group).copied()).unwrap_or(0);
        let on = s.filter.as_ref() == Some(&group);
        // The dialog has the field while it is open.
        if let Some(rename) = s.renaming.as_ref().filter(|r| s.managing.is_none() && r.old == group) {
            groups = groups.child(rename_field(rename, p));
            continue;
        }
        let secure = s.secure.contains(&group);
        let item = nav(format!("group-{group}"), None, group.clone(), count, on, secure, p).grow(1.0).min_w(0.0);
        let lock = match secure {
            true => "Stop keeping this group secure",
            false => "Make secure: encrypt and keep out of history",
        };
        let faint = p.fg.alpha(0.4);
        let (locked, renamed, deleted, shown) = (group.clone(), group.clone(), group.clone(), group.clone());
        let exported = group.clone();
        let actions = row()
            .gap(1.0)
            .group_opacity(0.0, 1.0)
            .child(
                group_button(format!("lock-group-{group}"), &icons::LOCK, lock, faint)
                    .on_press_tx(move |s: &mut Main, _| s.toggle_secure(&locked)),
            )
            .child(
                group_button(format!("rename-group-{group}"), &icons::EDIT, "Rename", faint)
                    .on_press_tx(move |s: &mut Main, _| s.start_rename(&renamed)),
            )
            .child(
                group_button(format!("export-group-{group}"), &icons::DOWNLOAD, "Export", faint)
                    .on_press_tx(move |s: &mut Main, tx| s.export_group(exported.clone(), tx)),
            )
            .child(
                group_button(format!("delete-group-{group}"), &icons::DELETE, "Delete", faint)
                    .on_press_tx(move |s: &mut Main, _| s.ask_delete_group(deleted.clone())),
            );
        let item = item.on_press_tx(move |s: &mut Main, tx| s.show_filter(Some(shown.clone()), tx));
        groups = groups.child(row().w_full().center_y().hover_group().child(item).child(actions));
    }
    col()
        .w(SIDEBAR)
        .h_full()
        .child(built_in)
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(2.0)
                .center_y()
                .child(text("GROUPS").font(small(9.0, 600.0)).color(p.fg.alpha(0.38)).grow(1.0))
                .child(
                    group_button("manage-groups".into(), &icons::SAVE, "Manage groups", p.fg.alpha(0.55))
                        .on_press_tx(|s: &mut Main, _| s.toggle_groups()),
                ),
        )
        .child(groups)
}

fn header(s: &Main, p: &Palette) -> El {
    let (word, ink, fill) = match s.paused {
        true => ("Paused", p.fg.alpha(0.45), p.overlay.alpha(0.04)),
        false => ("Capturing", p.highlight, p.highlight.alpha(0.08)),
    };
    let name = if s.paused { "Resume clipboard capture" } else { "Pause clipboard capture" };
    let mut capture = row()
        .key("capture")
        .h(26.0)
        .px(10.0)
        .gap(8.0)
        .radius(13.0)
        .center_y()
        .fill(fill)
        .border(1.0, ink.alpha(0.22))
        .label(name)
        .help(name)
        .child(el().size(7.0, 7.0).radius(3.5).fill(ink))
        .child(text(word).font(small(11.0, 600.0)).color(ink))
        .on_press_tx(|s: &mut Main, _| s.popup.update(|popup, _| popup.toggle_pause()));
    let all = s.counts.as_ref().map_or(0, |c| c.all);
    if all > 0 {
        capture = capture.child(text(format!("\u{b7} {all}")).font(small(11.0, 400.0)).color(p.fg.alpha(0.3)));
    }
    let button = |key: &str, drawing, name, ink| {
        icon_button(key.to_owned(), drawing, name, ink, Color::TRANSPARENT).size(28.0, 28.0)
    };
    let queued = s.stack.len();
    let stack_ink = if queued > 0 { p.accent } else { p.fg.alpha(0.55) };
    let mut stack = row().gap(2.0).center_y().child(
        button("stack-button", &icons::STACK, "Paste stack", stack_ink)
            .on_press_tx(|s: &mut Main, _| {
                s.menu = false;
                s.stack_open = !s.stack_open;
            }),
    );
    if queued > 0 {
        stack = stack.child(text(queued.to_string()).font(small(10.0, 700.0)).color(p.accent));
    }
    row()
        .h(HEADER)
        .w_full()
        .px(16.0)
        .gap(8.0)
        .center_y()
        .child(capture)
        .child(el().grow(1.0))
        .child(stack)
        .child(
            row()
                .key("add-item")
                .h(26.0)
                .px(10.0)
                .gap(6.0)
                .radius(6.0)
                .center_y()
                .fill(p.accent)
                .label("Add")
                .child(icon(&icons::SAVE, 10.0).color(p.on_accent))
                .child(text("Add").font(small(11.0, 600.0)).color(p.on_accent))
                .on_press_tx(|s: &mut Main, _| s.add_entry()),
        )
        .child(button("gear", &icons::GEAR, "Settings", p.fg.alpha(0.55)).on_press_tx(|s: &mut Main, _| s.open_settings()))
        .child(
            button("help", &icons::HELP, "Help", p.fg.alpha(0.55))
                .on_press_tx(|s: &mut Main, _| s.popup.update(|popup, _| popup.open_help())),
        )
        .child(button("more", &icons::MORE, "More", p.fg.alpha(0.55)).on_press_tx(|s: &mut Main, _| {
            s.stack_open = false;
            s.menu = !s.menu;
        }))
}

/// The "more" menu of the top bar.
fn menu_panel(p: &Palette) -> El {
    let item = |key: &'static str, drawing: &'static Icon, label: &'static str| {
        row()
            .key(key)
            .w_full()
            .h(28.0)
            .px(10.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .hover(p.overlay.alpha(0.07))
            .label(label)
            .child(icon(drawing, 12.0).color(p.fg.alpha(0.6)))
            .child(text(label).font(small(12.0, 500.0)).color(p.fg.alpha(0.75)))
    };
    col()
        .key("menu")
        .pin(None, Some(HEADER), Some(12.0), None)
        .w(176.0)
        .padding(6.0)
        .radius(12.0)
        .fill(p.surface)
        .border(1.0, p.overlay.alpha(0.14))
        .on_press_tx(|_: &mut Main, _| {})
        .child(item("menu-backup", &icons::BACKUP, "Backup").on_press_tx(|s: &mut Main, _| s.open_backup()))
        .child(
            item("menu-restore", &icons::DOWNLOAD, "Restore")
                .on_press_tx(|s: &mut Main, _| s.open_transfer(Transfer::Restore { replace: false, file: None })),
        )
        .child(item("menu-export-txt", &icons::UPLOAD, "Export All (.txt)").on_press_tx(|s: &mut Main, tx| s.export_all(tx)))
        .child(rule(p.overlay.alpha(0.07)))
        .child(item("menu-snippets", &icons::CODE, "Snippets").on_press_tx(|s: &mut Main, _| s.open_snippets()))
}

/// The keys that queue and paste from any application.
fn global_keys() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") { ("Cmd+Ctrl+C", "Cmd+Ctrl+B") } else { ("--copy-stack", "--paste-next") }
}

fn stack_panel(s: &Main, p: &Palette) -> El {
    let note = |words: String| text(words).font(small(11.0, 400.0)).color(p.fg.alpha(0.4)).wrap();
    let (copy, paste) = global_keys();
    let mut title = row().w_full().gap(8.0).center_y().child(
        text(format!("Paste Stack ({})", s.stack.len())).font(small(11.0, 600.0)).color(p.fg.alpha(0.7)).grow(1.0),
    );
    if !s.stack.is_empty() {
        title = title.child(
            row()
                .key("stack-clear")
                .child(text("Clear all").font(small(10.0, 400.0)).color(p.fg.alpha(0.4)))
                .on_press_tx(|s: &mut Main, _| s.popup.update(|popup, _| popup.clear_stack())),
        );
    }
    let mut panel = col()
        .key("stack-panel")
        .pin(None, Some(HEADER), Some(12.0), None)
        .w(288.0)
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.surface)
        .border(1.0, p.overlay.alpha(0.14))
        .on_press_tx(|_: &mut Main, _| {})
        .child(title);
    if s.stack.is_empty() {
        panel = panel
            .child(note("Stack is empty.".to_owned()))
            .child(note(format!("Use the stack icon on an item, or press {copy} in any app to queue your selection.")));
    } else {
        let mut rows = col().key("stack-rows").w_full().max_h(256.0).gap(4.0).scroll(ScrollSpec::default());
        for (n, (id, label)) in s.stack.iter().enumerate() {
            let id = *id;
            rows = rows.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(text((n + 1).to_string()).font(small(10.0, 400.0).mono()).color(p.fg.alpha(0.3)))
                    .child(text(label.clone()).font(type_::BODY).color(p.fg.alpha(0.7)).grow(1.0).min_w(0.0).truncate())
                    .child(
                        icon_button(format!("unstack-{id}"), &icons::CLOSE, "Remove", p.fg.alpha(0.4), Color::TRANSPARENT)
                            .on_press_tx(move |s: &mut Main, _| s.popup.update(move |popup, _| popup.unqueue(id))),
                    ),
            );
        }
        panel = panel.child(rows);
    }
    panel.child(note(format!("{copy} queues your selection \u{b7} {paste} pastes the next item, in order.")))
}

fn empty(s: &Main, p: &Palette) -> El {
    let query = &s.query.text;
    let (title, hint) = if ortu_core::db::is_invalid_regex(query) {
        ("Invalid regular expression".to_owned(), "Try a different search term")
    } else if !query.is_empty() {
        (format!("No results for \"{query}\""), "Try a different search term")
    } else if let Some(filter) = &s.filter {
        (format!("Nothing in \"{filter}\""), "Copy something, then assign it to this group")
    } else {
        ("Your clipboard is empty".to_owned(), "Start copying text anywhere and it'll appear here automatically.")
    };
    let tile = row()
        .size(64.0, 64.0)
        .radius(16.0)
        .center()
        .fill(p.overlay.alpha(0.03))
        .border(1.0, p.overlay.alpha(0.06))
        .child(icon(&icons::EMPTY, 28.0).color(p.fg.alpha(0.15)));
    col()
        .w_full()
        .py(64.0)
        .gap(12.0)
        .items_center()
        .child(tile)
        .child(text(title).font(tok::TextStyle::new(14.0, 500.0)).color(p.fg.alpha(0.35)))
        .child(text(hint).font(small(12.0, 400.0)).color(p.fg.alpha(0.25)))
}

fn search_row(s: &Main, p: &Palette) -> El {
    let placeholder = match &s.filter {
        Some(filter) => format!("Search in {filter}\u{2026}"),
        None => "Search clips\u{2026}".to_owned(),
    };
    let field = text_input(&s.query, tok::TextStyle::new(13.0, 400.0).lh(26.0))
        .key("query")
        .label("Search clipboard")
        .single_line()
        .grow(1.0)
        .color(p.fg.alpha(0.85))
        .caret(p.fg, p.accent.alpha(0.3))
        .placeholder(placeholder, p.placeholder)
        .on_edit(|s: &mut Main| &mut s.query)
        .on_input_change(|s: &mut Main, tx| s.search(tx));
    let boxed = row()
        .h(38.0)
        .grow(1.0)
        .min_w(0.0)
        .px(12.0)
        .gap(8.0)
        .radius(12.0)
        .center_y()
        .fill(p.overlay.alpha(0.05))
        .border(1.0, p.overlay.alpha(0.1))
        .child(icon(&icons::SEARCH, 13.0).color(p.fg.alpha(0.35)))
        .child(field);
    let mut line = row().w_full().px(12.0).py(10.0).gap(8.0).center_y().child(boxed);
    if let Some(filter) = &s.filter {
        let chip = row()
            .key("chip")
            .h(24.0)
            .px(10.0)
            .gap(6.0)
            .radius(12.0)
            .center_y()
            .fill(p.overlay.alpha(0.06))
            .label("Clear filter")
            .child(text(filter.clone()).font(small(11.0, 500.0)).color(p.highlight))
            .child(icon(&icons::CLOSE, 10.0).color(p.fg.alpha(0.3)))
            .on_press_tx(|s: &mut Main, tx| s.show_filter(None, tx));
        line = line.child(chip);
    }
    line
}

fn groups_view(s: &Main, typed: &TextEdit, p: &Palette) -> El {
    let note = |words: &'static str, size: f32| text(words).font(small(size, 500.0)).color(p.fg.alpha(0.35));
    let title = col()
        .grow(1.0)
        .gap(2.0)
        .child(text("Manage Groups").font(tok::TextStyle::new(14.0, 600.0)).color(p.fg))
        .child(note("Create and organize your clips", 11.0));
    let close = icon_button("close-groups".into(), &icons::CLOSE, "Close", p.fg.alpha(0.4), Color::TRANSPARENT)
        .on_press_tx(|s: &mut Main, _| s.close_groups());
    let field = text_input(typed, tok::TextStyle::new(13.0, 400.0).lh(26.0))
        .key("create-name")
        .label("New group name")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(p.fg.alpha(0.85))
        .caret(p.fg, p.accent.alpha(0.3))
        .placeholder("New group name\u{2026}", p.placeholder)
        .on_edit(|s: &mut Main| match &mut s.managing {
            Some(typed) => typed,
            None => &mut s.query,
        })
        .on_input_change(|s: &mut Main, _| s.refused = None);
    let boxed = row().h(36.0).grow(1.0).min_w(0.0).px(10.0).radius(8.0).center_y().fill(p.overlay.alpha(0.05));
    let create = row()
        .key("create-group")
        .h(36.0)
        .px(16.0)
        .radius(8.0)
        .center()
        .fill(p.highlight)
        .label("Create")
        .child(text("Create").font(small(12.0, 600.0)).color(p.on_accent))
        .on_press_tx(|s: &mut Main, _| s.create_group());
    let mut panel = col()
        .w_full()
        .max_w(440.0)
        .max_h(s.size.get().1 - 80.0)
        .padding(20.0)
        .gap(12.0)
        .radius(16.0)
        .fill(p.surface)
        .border(1.0, p.overlay.alpha(0.12))
        // A click inside the panel must not close it.
        .on_press_tx(|_: &mut Main, _| {})
        .child(row().w_full().center_y().child(title).child(close))
        .child(row().w_full().gap(8.0).center_y().child(boxed.child(field)).child(create));
    if let Some(reason) = &s.refused {
        panel = panel.child(text(reason.clone()).font(type_::BODY).color(p.accent).wrap());
    }
    let mut list = col().key("managed").w_full().min_h(0.0).gap(6.0).scroll(ScrollSpec::default());
    if s.list.groups.is_empty() {
        list = list.child(
            col().w_full().py(24.0).gap(4.0).items_center()
                .child(note("No groups yet", 13.0))
                .child(note("Create your first group above", 11.0)),
        );
    }
    for group in s.list.groups.clone() {
        let mut line = row()
            .w_full()
            .h(42.0)
            .px(10.0)
            .gap(10.0)
            .radius(12.0)
            .center_y()
            .fill(p.overlay.alpha(0.03))
            .child(icon(&icons::FOLDER, 14.0).color(p.accent.alpha(0.5)));
        line = match s.renaming.as_ref().filter(|r| r.old == group) {
            Some(rename) => line.child(rename_field(rename, p).grow(1.0)),
            None => line.child(text(group.clone()).font(type_::BODY).color(p.fg.alpha(0.7)).grow(1.0).min_w(0.0).truncate()),
        };
        let faint = p.fg.alpha(0.4);
        let (renamed, deleted) = (group.clone(), group.clone());
        let exported = group.clone();
        line = line
            .child(
                icon_button(format!("managed-rename-{group}"), &icons::EDIT, "Rename", faint, Color::TRANSPARENT)
                    .on_press_tx(move |s: &mut Main, _| s.start_rename(&renamed)),
            )
            .child(
                icon_button(format!("managed-export-{group}"), &icons::DOWNLOAD, "Export", faint, Color::TRANSPARENT)
                    .on_press_tx(move |s: &mut Main, tx| s.export_group(exported.clone(), tx)),
            )
            .child(
                icon_button(format!("managed-delete-{group}"), &icons::DELETE, "Delete", faint, Color::TRANSPARENT)
                    .on_press_tx(move |s: &mut Main, _| s.ask_delete_group(deleted.clone())),
            );
        list = list.child(line);
    }
    col()
        .key("manage")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(p.scrim)
        .modal(false, Main::close_groups)
        .on_press_tx(|s: &mut Main, _| s.close_groups())
        .padding(40.0)
        .center()
        .child(panel.child(list))
}

pub(super) fn view(s: &Main, cx: &mut Cx<Main>) -> El {
    // Read here, so that a change in the settings shows at once.
    let look = Appearance::load(&s.db);
    s.dark.set(look.theme.dark(cx.system_dark()));
    s.accent.set(look.accent);
    s.size.set(cx.window_size());
    let p = s.palette();
    cx.focus_ring(2.0, 1.0, p.accent);
    let mut list = col().key(LIST).grow(1.0).min_h(0.0).w_full().px(12.0).pb(12.0).scroll(ScrollSpec::default());
    list = if s.lines.is_empty() {
        list.child(empty(s, &p))
    } else {
        list.child(col().key("rows").w_full().growth(GrowthSpec::default()).instant_changes().virtual_rows(
            s.lines.len(),
            ROW,
            |s: &Main, n| line_key(s, n).into(),
            line,
        ))
    };
    let body = row()
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .child(sidebar(s, &p))
        .child(el().w(1.0).h_full().fill(p.overlay.alpha(0.09)))
        .child(col().grow(1.0).min_w(0.0).h_full().child(search_row(s, &p)).child(list));
    let mut root = col().w_full().h_full().fill(p.app).child(header(s, &p)).child(rule(p.overlay.alpha(0.09))).child(body);
    if s.stack_open {
        root = root.child(stack_panel(s, &p));
    }
    if s.menu {
        root = root.child(menu_panel(&p));
    }
    if let Some(shown) = &s.preview {
        root = root.child(preview::view::<Main>(shown, s.palette(), s.size.get(), "copy"));
    }
    if let Some(typed) = &s.managing {
        root = root.child(groups_view(s, typed, &p));
    }
    let question = s.deleting.map(|(_, question)| question.to_owned()).or_else(|| {
        let group = s.deleting_group.as_ref()?;
        Some(format!("Delete group \"{group}\"? Items will NOT be deleted."))
    });
    if let Some(question) = question {
        root = root.child(confirm_view::<Main>(question, s.palette(), Main::cancel, Some(Main::confirm)));
    }
    if let Some(picker) = &s.picker {
        root = root.child(picker::view::<Main>(picker, &s.list, s.palette()));
    }
    if let Some(open) = &s.editor {
        root = root.child(editor::view::<Main>(open, &s.list.groups, s.palette()));
    }
    if s.copying.is_some() {
        root = root.child(editor::copy_as_view::<Main>(s.palette()));
    }
    if let Some((menu, entry)) = s.entry_menu.as_ref().zip(s.menu_entry()) {
        let [outside, panel] = context_menu::view::<Main>(menu, entry, s.palette(), s.size.get());
        root = root.child(outside).child(panel);
    }
    if let Some(open) = &s.snippets {
        root = root.child(snippets::view::<Main>(open, s.palette()));
        if let Some(filling) = &open.filling {
            root = root.child(snippets::fill_view::<Main>(filling, s.palette()));
        }
    }
    if let Some(status) = s.busy {
        let panel = col()
            .child(text(status).font(small(14.0, 600.0)).color(p.fg))
            .child(text("Keep this window open until the transfer finishes.").font(small(12.0, 400.0)).color(p.fg.alpha(0.75)).wrap());
        root = root.child(editor::dialog::<Main>("transfer-busy", panel, 380.0, &p, |_| {}));
    } else if let Some(open) = &s.transfer {
        root = root.child(transfer::view::<Main>(open, &s.list.groups, &s.passwords, s.palette()));
    }
    if let Some(notice) = &s.notice {
        let toast = row()
            .px(14.0)
            .py(8.0)
            .radius(10.0)
            .fill(p.surface)
            .border(1.0, p.overlay.alpha(0.14))
            .child(text(notice.clone()).font(small(12.0, 500.0)).color(p.fg.alpha(0.8)));
        root = root.child(row().key("toast").pin(None, Some(0.0), Some(16.0), Some(0.0)).center().child(toast));
    }
    root
}
