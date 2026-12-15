//! Every key of the popup and of the main window's list that does something of its own, with
//! its default. `browse::action` asks this table instead of comparing fixed characters, so a
//! user can rebind any of them in the config file. Chords use rune's syntax: `mod+shift+t`,
//! `enter`, `pageup`, `contextmenu`; alternatives are separated by commas and `none` unbinds.

use std::sync::OnceLock;

use rune::{Chord, ChordMod, KeyEvent, KeyPlatform, Keybind};

use crate::browse::Move;

/// One thing a key can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    MoveUp,
    MoveDown,
    PageUp,
    PageDown,
    First,
    Last,
    ScrollLeft,
    ScrollRight,
    Activate,
    Back,
    LeaveGroup,
    Menu,
    Delete,
    Copy,
    Preview,
    Pin,
    Stack,
    FilterText,
    FilterImages,
    FilterFiles,
    ToggleSize,
    ResetSize,
    Settings,
    OpenMain,
    AddToGroup,
    ManageGroups,
    ZoomIn,
    ZoomOut,
    ZoomFit,
}

/// A chord as written in rune ("mod+shift+t", "ctrl+pageup") in the words of the help.
fn pretty(spec: &str, mac: bool) -> String {
    let (mods, key) = match spec.strip_suffix("++") {
        Some(rest) => (rest, "+"),
        None if spec == "+" => ("", "+"),
        None => spec.rsplit_once('+').unwrap_or(("", spec)),
    };
    let mut words: Vec<String> = mods
        .split('+')
        .filter(|m| !m.is_empty())
        .map(|m| match m {
            "mod" if mac => "Cmd".to_owned(),
            "mod" => "Ctrl".to_owned(),
            "ctrl" => "Ctrl".to_owned(),
            "alt" if mac => "Option".to_owned(),
            "alt" => "Alt".to_owned(),
            "super" if mac => "Cmd".to_owned(),
            "super" => "Super".to_owned(),
            other => capital(other),
        })
        .collect();
    words.push(match key {
        "up" => "\u{2191}".to_owned(),
        "down" => "\u{2193}".to_owned(),
        "left" => "\u{2190}".to_owned(),
        "right" => "\u{2192}".to_owned(),
        "escape" => "Esc".to_owned(),
        "pageup" => "Page Up".to_owned(),
        "pagedown" => "Page Down".to_owned(),
        "contextmenu" => "Menu".to_owned(),
        "comma" => ",".to_owned(),
        "minus" => "-".to_owned(),
        "plus" => "+".to_owned(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => capital(key),
    });
    words.join("+")
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A command, its name in the config file, its default and what it does.
pub struct Spec {
    pub command: Command,
    pub name: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
}

use Command::*;

/// The modifier of "use one of the first nine entries": the keys are this plus 1 to 9.
pub const NTH: &str = "use_nth";
pub const NTH_DEFAULT: &str = "mod";
pub const NTH_DOC: &str = "Use one of the first nine entries: this modifier plus 1 to 9";

/// The table, in the order the config file lists it.
pub const SPECS: &[Spec] = &[
    Spec { command: MoveUp, name: "move_up", default: "up, ctrl+k", doc: "Move the selection up; scroll up in the preview" },
    Spec { command: MoveDown, name: "move_down", default: "down, ctrl+j", doc: "Move the selection down; scroll down in the preview" },
    Spec { command: PageUp, name: "page_up", default: "pageup", doc: "Move a page up" },
    Spec { command: PageDown, name: "page_down", default: "pagedown", doc: "Move a page down" },
    Spec { command: First, name: "first", default: "home", doc: "Go to the first row" },
    Spec { command: Last, name: "last", default: "end", doc: "Go to the last row" },
    Spec { command: ScrollLeft, name: "scroll_left", default: "left", doc: "Scroll left in the preview" },
    Spec { command: ScrollRight, name: "scroll_right", default: "right", doc: "Scroll right in the preview" },
    Spec { command: Activate, name: "activate", default: "enter", doc: "Use the entry, open the group, or accept a dialog" },
    Spec { command: Back, name: "back", default: "escape", doc: "Leave the group, close the preview or a dialog, or hide the popup" },
    Spec { command: LeaveGroup, name: "leave_group", default: "backspace", doc: "Leave the open group while the search is empty" },
    Spec { command: Menu, name: "menu", default: "mod+enter, ctrl+enter, contextmenu, shift+f10", doc: "Every action on the entry" },
    Spec { command: Delete, name: "delete", default: "delete, super+backspace", doc: "Delete the entry" },
    Spec { command: Copy, name: "copy", default: "mod+c", doc: "Copy without pasting" },
    Spec { command: Preview, name: "preview", default: "mod+l", doc: "Open or close the full preview" },
    Spec { command: Pin, name: "pin", default: "mod+p", doc: "Pin or unpin" },
    Spec { command: Stack, name: "stack", default: "mod+s", doc: "Add to the paste stack" },
    Spec { command: FilterText, name: "filter_text", default: "mod+t", doc: "Show only text; again to show all" },
    Spec { command: FilterImages, name: "filter_images", default: "mod+i", doc: "Show only images; again to show all" },
    Spec { command: FilterFiles, name: "filter_files", default: "mod+f", doc: "Show only files; again to show all" },
    Spec { command: ToggleSize, name: "toggle_size", default: "mod+m", doc: "Maximise, and back to your size" },
    Spec { command: ResetSize, name: "reset_size", default: "mod+0", doc: "Restore the default window size" },
    Spec { command: Settings, name: "settings", default: "mod+comma", doc: "Open settings and help" },
    Spec { command: OpenMain, name: "open_main", default: "mod+.", doc: "Open the main window (from the popup)" },
    Spec { command: AddToGroup, name: "add_to_group", default: "mod+c", doc: "Add the entry to a group (main window)" },
    Spec { command: ManageGroups, name: "manage_groups", default: "mod+g", doc: "Create, rename and delete groups (main window)" },
    Spec { command: ZoomIn, name: "zoom_in", default: "+, =", doc: "Zoom an image in" },
    Spec { command: ZoomOut, name: "zoom_out", default: "-", doc: "Zoom an image out" },
    Spec { command: ZoomFit, name: "zoom_fit", default: "0", doc: "Fit the image to the window" },
];

/// The chosen key of every command.
#[derive(Clone)]
pub struct Keymap {
    binds: Vec<Keybind>,
    nth: Vec<Keybind>,
}

impl Default for Keymap {
    fn default() -> Self {
        let binds = SPECS.iter().map(|spec| with_control_alias(Keybind::new(spec.default))).collect();
        let nth = nth_binds(NTH_DEFAULT).expect("the default modifier parses");
        Keymap { binds, nth }
    }
}

/// On macOS the Control chords that were always accepted next to Cmd ones still are, for the
/// defaults only: `mod+c` is also `ctrl+c`.
fn with_control_alias(bind: Keybind) -> Keybind {
    if KeyPlatform::current() != KeyPlatform::Mac {
        return bind;
    }
    let mut chords: Vec<Chord> = bind.chords().to_vec();
    for chord in bind.chords() {
        let only_mod = chord.has(ChordMod::Primary) && !chord.has(ChordMod::Ctrl) && !chord.has(ChordMod::Alt) && !chord.has(ChordMod::Shift);
        if only_mod {
            let alias = Chord::new(chord.key()).with(ChordMod::Ctrl);
            if !chords.contains(&alias) {
                chords.push(alias);
            }
        }
    }
    Keybind::from(chords.as_slice())
}

fn nth_binds(modifier: &str) -> Result<Vec<Keybind>, String> {
    if modifier.trim().eq_ignore_ascii_case("none") {
        return Ok(vec![Keybind::default(); 9]);
    }
    (1..=9)
        .map(|n| format!("{}+{n}", modifier.trim()).parse::<Keybind>().map_err(|e| e.to_string()))
        .collect()
}

impl Keymap {
    fn index(command: Command) -> usize {
        SPECS.iter().position(|spec| spec.command == command).expect("every command is in the table")
    }

    /// Rebind the command called `name` in the config file. Fails with a reason for an unknown
    /// name or a chord that does not parse; nothing changes then.
    pub fn set(&mut self, name: &str, keys: &str) -> Result<(), String> {
        if name == NTH {
            self.nth = nth_binds(keys)?;
            return Ok(());
        }
        let Some(spec) = SPECS.iter().find(|spec| spec.name == name) else { return Err("not a key of Ortu".to_owned()) };
        let bind: Keybind = keys.parse().map_err(|e: rune::ChordError| e.to_string())?;
        self.binds[Self::index(spec.command)] = bind;
        Ok(())
    }

    /// Whether `ev` is one of the keys of `command`.
    pub fn is(&self, command: Command, ev: &KeyEvent) -> bool {
        self.binds[Self::index(command)].matches(ev)
    }

    /// The entry a "use the Nth entry" key picks, counted from zero.
    pub fn nth(&self, ev: &KeyEvent) -> Option<usize> {
        self.nth.iter().position(|bind| bind.matches(ev))
    }

    /// Where a movement key goes.
    pub fn movement(&self, ev: &KeyEvent) -> Option<Move> {
        [
            (MoveUp, Move::Up),
            (MoveDown, Move::Down),
            (PageUp, Move::PageUp),
            (PageDown, Move::PageDown),
            (First, Move::Home),
            (Last, Move::End),
        ]
        .into_iter()
        .find_map(|(command, to)| self.is(command, ev).then_some(to))
    }

    /// The keys of `command` as help writes them for macOS or for the other systems:
    /// `Cmd+C`, `Ctrl+J / Down`.
    pub fn label(&self, command: Command, mac: bool) -> String {
        let chords = self.binds[Self::index(command)].chords();
        // A Control alias of a primary-key chord (`ctrl+c` next to `mod+c`) is not worth listing.
        let alias = |chord: &Chord| {
            chords.iter().any(|other| {
                other != chord && other.has(ChordMod::Primary) && other.key() == chord.key() && chord.has(ChordMod::Ctrl) && !chord.has(ChordMod::Primary)
            })
        };
        let labels: Vec<String> = chords.iter().filter(|chord| !alias(chord)).map(|chord| pretty(&chord.to_string(), mac)).collect();
        if labels.is_empty() { "unbound".to_owned() } else { labels.join(" / ") }
    }

    /// The keys that use one of the first nine entries, as `Cmd+1 \u{2026} Cmd+9`.
    pub fn nth_label(&self, mac: bool) -> String {
        let chord = |bind: Option<&Keybind>| bind.and_then(|bind| bind.chords().first().map(|chord| pretty(&chord.to_string(), mac)));
        match (chord(self.nth.first()), chord(self.nth.last())) {
            (Some(first), Some(last)) => format!("{first} \u{2026} {last}"),
            _ => "unbound".to_owned(),
        }
    }

    /// Chords that two commands share, as `(first, second)` names, for the commands that can be
    /// pressed in the same window. The main window's own two commands may share with the popup's.
    pub fn clashes(&self) -> Vec<(&'static str, &'static str)> {
        let platform = KeyPlatform::current();
        let main_only = |command: Command| matches!(command, AddToGroup | ManageGroups);
        let mut found = Vec::new();
        for (i, a) in SPECS.iter().enumerate() {
            for b in &SPECS[i + 1..] {
                if main_only(a.command) != main_only(b.command) && (main_only(a.command) || main_only(b.command)) {
                    // A main-window command shares keys with the popup's commands on purpose.
                    continue;
                }
                let (binds_a, binds_b) = (&self.binds[Self::index(a.command)], &self.binds[Self::index(b.command)]);
                let same = binds_a.chords().iter().any(|x| binds_b.chords().iter().any(|y| x.same_keys(y, platform)));
                if same {
                    found.push((a.name, b.name));
                }
            }
        }
        found
    }

}

static KEYMAP: OnceLock<Keymap> = OnceLock::new();

/// Use this keymap for the whole run; the first call wins.
pub fn install(keymap: Keymap) {
    let _ = KEYMAP.set(keymap);
}

/// The keymap in use: the installed one, else the defaults.
pub fn current() -> &'static Keymap {
    KEYMAP.get_or_init(Keymap::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_parses_and_names_are_unique() {
        let keymap = Keymap::default();
        assert_eq!(keymap.binds.len(), SPECS.len());
        for (i, spec) in SPECS.iter().enumerate() {
            assert!(SPECS[i + 1..].iter().all(|other| other.name != spec.name), "{}", spec.name);
            assert!(spec.default.parse::<Keybind>().is_ok(), "{}", spec.name);
        }
    }

    #[test]
    fn the_defaults_clash_nowhere() {
        assert_eq!(Keymap::default().clashes(), vec![]);
    }

    #[test]
    fn set_rebinds_and_rejects_without_changing_anything() {
        let mut keymap = Keymap::default();
        keymap.set("pin", "mod+k").unwrap();
        assert!(keymap.label(Pin, false).contains('K'));
        assert!(keymap.set("pin", "mod+nonsense").is_err());
        assert!(keymap.set("nope", "mod+k").is_err());
        assert!(keymap.label(Pin, false).contains('K'));
        keymap.set("pin", "none").unwrap();
        assert_eq!(keymap.label(Pin, false), "unbound");
    }

    #[test]
    fn help_writes_the_keys_for_each_system() {
        let keymap = Keymap::default();
        assert_eq!(keymap.label(Copy, true), "Cmd+C");
        assert_eq!(keymap.label(Copy, false), "Ctrl+C");
        assert_eq!(keymap.label(Settings, false), "Ctrl+,");
        assert_eq!(keymap.label(OpenMain, true), "Cmd+.");
        assert_eq!(keymap.label(MoveDown, false), "\u{2193} / Ctrl+J");
        assert_eq!(keymap.label(Back, false), "Esc");
        assert_eq!(keymap.label(ZoomIn, false), "+ / =");
        assert_eq!(keymap.nth_label(true), "Cmd+1 \u{2026} Cmd+9");
    }

    #[test]
    fn two_commands_on_one_chord_are_reported() {
        let mut keymap = Keymap::default();
        keymap.set("pin", "mod+s").unwrap();
        assert!(keymap.clashes().contains(&("pin", "stack")));
    }
}

/// The modifiers a press of the primary key (Cmd on macOS, Ctrl elsewhere) reports here.
#[cfg(test)]
pub fn primary() -> rune::Mods {
    if cfg!(target_os = "macos") {
        rune::Mods { cmd: true, logo: true, ..rune::Mods::default() }
    } else {
        rune::Mods { cmd: true, ctrl: true, ..rune::Mods::default() }
    }
}

/// The modifiers of a press of the Control key: on macOS it is not the primary key.
#[cfg(test)]
pub fn control() -> rune::Mods {
    if cfg!(target_os = "macos") {
        rune::Mods { ctrl: true, ..rune::Mods::default() }
    } else {
        rune::Mods { cmd: true, ctrl: true, ..rune::Mods::default() }
    }
}

/// The modifiers of a press of the Super key: Cmd on macOS, the Windows or logo key elsewhere.
#[cfg(test)]
pub fn super_key() -> rune::Mods {
    if cfg!(target_os = "macos") {
        rune::Mods { cmd: true, logo: true, ..rune::Mods::default() }
    } else {
        rune::Mods { logo: true, ..rune::Mods::default() }
    }
}
