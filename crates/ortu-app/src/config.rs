//! The config file: `~/.config/ortu/config.toml` (`%APPDATA%\com.ortu.clipboard\config.toml` on
//! Windows, `ORTU_CONFIG` to point elsewhere). It is read once at startup and it wins: what it
//! sets is written over the stored setting at every start, and Settings shows it as fixed.
//! A wrong value or an unknown name is reported on stderr and ignored.
//!
//! `SETTINGS` and `keymap::SPECS` are the only lists of what the file accepts: reading,
//! `--default-conf` and the documentation all come from them.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

use ortu_core::db::ClipboardDB;
use toml::{Table, Value};

use crate::browse;
use crate::keymap::{self, Keymap};

/// What a value must be.
#[derive(Clone, Copy)]
enum Kind {
    Bool,
    /// A whole number within these limits.
    Int(i64, i64),
    /// One of these, written as text or as a number.
    Choice(&'static [&'static str]),
    /// A colour such as `#ff8a3d`.
    Hex,
    /// A global shortcut, as Settings stores it: `Cmd+Ctrl+V`.
    Hotkey,
}

struct Setting {
    section: &'static str,
    name: &'static str,
    /// The key of the stored setting this one overrides.
    db: &'static str,
    kind: Kind,
    /// As it is written in the file.
    default: &'static str,
    doc: &'static str,
}

const THEMES: &[&str] = &["system", "light", "dark"];
const SCALES: &[&str] = &["100", "125", "150", "175", "200"];
const AGES: &[&str] = &["reboot", "0", "7", "30", "90"];
const PASTE_KEYS: &[&str] = &["shift-insert", "ctrl-v"];

const WIDTH: &str = "width";
const HEIGHT: &str = "height";
/// The stored setting both the width and the height end up in.
const SIZE_DB: &str = "popup_size";

const SETTINGS: &[Setting] = &[
    Setting { section: "shortcuts", name: "open_popup", db: "shortcut_open_popup", kind: Kind::Hotkey, default: "\"Cmd+Ctrl+V\"", doc: "Open the popup from any application. Windows default: \"Alt+V\"" },
    Setting { section: "shortcuts", name: "paste_stack", db: "shortcut_paste_stack", kind: Kind::Hotkey, default: "\"Cmd+Ctrl+B\"", doc: "Paste the next entry of the stack. Windows default: \"Alt+Shift+V\"" },
    Setting { section: "shortcuts", name: "copy_stack", db: "shortcut_copy_stack", kind: Kind::Hotkey, default: "\"Cmd+Ctrl+C\"", doc: "Copy the selection to the stack. Windows default: \"Ctrl+Shift+C\"" },
    Setting { section: "popup", name: WIDTH, db: SIZE_DB, kind: Kind::Int(400, 2000), default: "550", doc: "Width the popup opens at, in pixels (400 to 2000)" },
    Setting { section: "popup", name: HEIGHT, db: SIZE_DB, kind: Kind::Int(300, 1600), default: "560", doc: "Height the popup opens at, in pixels (300 to 1600)" },
    Setting { section: "popup", name: "scale", db: "popup_scale", kind: Kind::Choice(SCALES), default: "100", doc: "Size of text and icons, in percent: 100, 125, 150, 175 or 200" },
    Setting { section: "popup", name: "centered", db: "center_popup", kind: Kind::Bool, default: "true", doc: "Open the popup in the middle of the screen" },
    Setting { section: "popup", name: "paste_on_select", db: "paste_on_select", kind: Kind::Bool, default: "true", doc: "Paste the chosen entry into the app you were using; false only copies it" },
    Setting { section: "popup", name: "linux_paste_keys", db: "linux_paste_shortcut", kind: Kind::Choice(PASTE_KEYS), default: "\"shift-insert\"", doc: "Linux only: the keys sent to paste, \"shift-insert\" or \"ctrl-v\"" },
    Setting { section: "appearance", name: "theme", db: "theme", kind: Kind::Choice(THEMES), default: "\"system\"", doc: "\"system\", \"light\" or \"dark\"" },
    Setting { section: "appearance", name: "accent", db: "accent_color", kind: Kind::Hex, default: "\"#ff8a3d\"", doc: "Accent colour, as #rrggbb" },
    Setting { section: "history", name: "keep_days", db: "retention_days", kind: Kind::Choice(AGES), default: "0", doc: "Days to keep history: 0 is forever, or 7, 30, 90; \"reboot\" clears it when the computer restarts" },
    Setting { section: "history", name: "max_items", db: "retention_max_items", kind: Kind::Int(0, 10_000_000), default: "0", doc: "Most entries to keep; 0 is unlimited" },
    Setting { section: "history", name: "hide_grouped", db: "hide_grouped_entries", kind: Kind::Bool, default: "false", doc: "History and its search only show entries that are in no group" },
    Setting { section: "privacy", name: "auto_mask_secrets", db: "auto_mask_secrets", kind: Kind::Bool, default: "false", doc: "Encrypt and mask copied passwords, API keys, tokens and SSH keys" },
    Setting { section: "privacy", name: "skip_concealed", db: "skip_concealed_clips", kind: Kind::Bool, default: "true", doc: "Do not record copies the source app marks as confidential" },
];

/// The section that holds the keys of the popup and the main window.
const KEYS: &str = "keys";
/// The chord syntax, for the example file.
const KEYS_DOC: &str = "Chords are mod+shift+t, enter, escape, pageup, contextmenu, f10, comma, +\n\
# `mod` is Cmd on macOS and Ctrl elsewhere; several keys are separated by commas; \"none\" unbinds.";

/// What the file says, checked.
pub struct Config {
    /// Stored settings to overwrite, by key.
    fixed: Vec<(&'static str, String)>,
    width: Option<i64>,
    height: Option<i64>,
    pub keymap: Keymap,
    pub warnings: Vec<String>,
}

impl Config {
    fn new() -> Config {
        Config { fixed: Vec::new(), width: None, height: None, keymap: Keymap::default(), warnings: Vec::new() }
    }

    /// Read `text`, which is the contents of a config file.
    pub fn parse(text: &str) -> Config {
        let mut config = Config::new();
        let table: Table = match text.parse() {
            Ok(table) => table,
            Err(e) => {
                config.warnings.push(format!("the file is not valid TOML, nothing was read: {}", e.message()));
                return config;
            }
        };
        for (section, content) in &table {
            let Some(content) = content.as_table() else {
                config.warnings.push(format!("{section}: expected a [section], not a value"));
                continue;
            };
            for (name, value) in content {
                if section == KEYS {
                    config.key(name, value);
                } else {
                    config.setting(section, name, value);
                }
            }
        }
        for (a, b) in config.keymap.clashes() {
            config.warnings.push(format!("keys: {a} and {b} use the same key; the first one wins"));
        }
        config
    }

    fn setting(&mut self, section: &str, name: &str, value: &Value) {
        let Some(setting) = SETTINGS.iter().find(|s| s.section == section && s.name == name) else {
            self.warnings.push(format!("{section}.{name}: not a setting of Ortu"));
            return;
        };
        match check(setting.kind, value) {
            Ok(text) if setting.db == SIZE_DB => match setting.name {
                WIDTH => self.width = text.parse().ok(),
                _ => self.height = text.parse().ok(),
            },
            Ok(text) => self.fixed.push((setting.db, text)),
            Err(why) => self.warnings.push(format!("{section}.{name}: {why}")),
        }
    }

    fn key(&mut self, name: &str, value: &Value) {
        let keys = match value {
            Value::String(keys) => keys.clone(),
            Value::Array(list) if list.iter().all(Value::is_str) => list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            _ => {
                self.warnings.push(format!("keys.{name}: expected a string or a list of strings"));
                return;
            }
        };
        if let Err(why) = self.keymap.set(name, &keys) {
            self.warnings.push(format!("keys.{name}: {why}"));
        }
    }

    /// Whether the file sets nothing.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.fixed.is_empty() && self.width.is_none() && self.height.is_none()
    }

    /// The stored settings the file fixes, for Settings to lock.
    pub fn locked(&self) -> HashSet<&'static str> {
        self.fixed.iter().map(|(key, _)| *key).collect()
    }

    /// Write what the file sets over the stored settings.
    pub fn apply(&self, db: &ClipboardDB) {
        for (key, value) in &self.fixed {
            if let Err(e) = db.set_setting(key, value) {
                eprintln!("config: cannot save {key}: {e}");
            }
        }
        if self.width.is_some() || self.height.is_some() {
            let (width, height) = browse::popup_size(db.get_setting(SIZE_DB).ok().flatten().as_deref());
            let size = (self.width.map_or(width, |w| w as f32), self.height.map_or(height, |h| h as f32));
            if let Err(e) = db.set_setting(SIZE_DB, &browse::size_setting(size)) {
                eprintln!("config: cannot save the popup size: {e}");
            }
        }
    }
}

/// The value as the stored setting holds it, or why it is not acceptable.
fn check(kind: Kind, value: &Value) -> Result<String, String> {
    match (kind, value) {
        (Kind::Bool, Value::Boolean(on)) => Ok(if *on { "1" } else { "0" }.to_owned()),
        (Kind::Bool, _) => Err("expected true or false".to_owned()),
        (Kind::Int(low, high), Value::Integer(n)) if (low..=high).contains(n) => Ok(n.to_string()),
        (Kind::Int(low, high), _) => Err(format!("expected a whole number from {low} to {high}")),
        (Kind::Choice(choices), Value::String(_) | Value::Integer(_)) => {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            if choices.contains(&text.as_str()) {
                Ok(text)
            } else {
                Err(format!("expected one of {}", choices.join(", ")))
            }
        }
        (Kind::Choice(choices), _) => Err(format!("expected one of {}", choices.join(", "))),
        (Kind::Hex, Value::String(color)) if is_hex(color) => Ok(color.to_lowercase()),
        (Kind::Hex, _) => Err("expected a colour such as \"#ff8a3d\"".to_owned()),
        (Kind::Hotkey, Value::String(keys)) if !keys.trim().is_empty() && keys.contains('+') => Ok(keys.trim().to_owned()),
        (Kind::Hotkey, _) => Err("expected keys such as \"Cmd+Ctrl+V\"".to_owned()),
    }
}

fn is_hex(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Where the file is.
pub fn path() -> PathBuf {
    if let Some(path) = std::env::var_os("ORTU_CONFIG").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(windows) {
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData/Roaming"));
        return roaming.join("com.ortu.clipboard").join("config.toml");
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    base.join("ortu").join("config.toml")
}

/// Read the file; a missing one is no configuration, not a problem.
pub fn load() -> Config {
    let path = path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut config = Config::parse(&text);
            for warning in &mut config.warnings {
                *warning = format!("config {}: {warning}", path.display());
            }
            config
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::new(),
        Err(e) => {
            let mut config = Config::new();
            config.warnings.push(format!("config {}: cannot read it: {e}", path.display()));
            config
        }
    }
}

#[cfg(test)]
thread_local! {
    /// What a test says the file fixes; each test runs on its own thread.
    pub static TEST_LOCKED: std::cell::RefCell<HashSet<&'static str>> = std::cell::RefCell::default();
}

static LOCKED: OnceLock<HashSet<&'static str>> = OnceLock::new();

/// Remember which stored settings the file fixes, for the whole run.
pub fn lock(keys: HashSet<&'static str>) {
    let _ = LOCKED.set(keys);
}

/// Whether the file fixes this stored setting, so Settings may not change it.
pub fn locked(db_key: &str) -> bool {
    #[cfg(test)]
    if TEST_LOCKED.with(|keys| keys.borrow().contains(db_key)) {
        return true;
    }
    LOCKED.get().is_some_and(|keys| keys.contains(db_key))
}

/// How many settings the file fixes.
pub fn locked_count() -> usize {
    LOCKED.get().map_or(0, HashSet::len)
}

/// What Settings says next to a setting the file fixes.
pub const FIXED_NOTE: &str = "Fixed in config.toml; change it there.";

/// The example file, every value commented out and set to its default. Its own source of truth
/// is the two tables above, so it never drifts from what the file accepts.
pub fn default_conf() -> String {
    let mut out = String::from(
        "# Ortu configuration. Save it as ~/.config/ortu/config.toml\n\
         # (%APPDATA%\\com.ortu.clipboard\\config.toml on Windows, or point ORTU_CONFIG at it).\n\
         #\n\
         # It is read when Ortu starts. A value written here always wins: it is applied at every\n\
         # start and Settings shows it as fixed. Remove the line to give Settings control again.\n\
         # A wrong value or an unknown name is reported on stderr and ignored.\n\
         # Uncomment only what you want to change, and uncomment its [section] line too.\n",
    );
    let mut section = "";
    for setting in SETTINGS {
        if setting.section != section {
            section = setting.section;
            out.push_str(&format!("\n# [{section}]\n"));
        }
        out.push_str(&format!("# {}\n# {} = {}\n", setting.doc, setting.name, setting.default));
    }
    out.push_str(&format!("\n# [{KEYS}]\n# {}\n", KEYS_DOC.replace('\n', "\n# ").replace("# # ", "# ")));
    out.push_str(&format!("# {}\n# {} = \"{}\"\n", keymap::NTH_DOC, keymap::NTH, keymap::NTH_DEFAULT));
    for spec in keymap::SPECS {
        out.push_str(&format!("# {}\n# {} = \"{}\"\n", spec.doc, spec.name, spec.default));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example with every value switched on.
    fn uncommented() -> String {
        let live = default_conf()
            .lines()
            .map(|line| match line.strip_prefix("# ") {
                Some(rest) if rest.starts_with('[') || rest.split_once(" = ").is_some_and(|(name, _)| !name.contains(' ')) => rest.to_owned(),
                _ => line.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        live
    }

    #[test]
    fn the_example_is_all_comments_and_reads_back_as_the_defaults_without_warnings() {
        let example = default_conf();
        assert!(example.lines().all(|line| line.is_empty() || line.starts_with('#')));
        assert!(Config::parse(&example).is_empty());
        let on = Config::parse(&uncommented());
        assert_eq!(on.warnings, Vec::<String>::new());
        assert_eq!(on.fixed.len(), SETTINGS.len() - 2, "every setting but the two sizes is fixed");
        assert_eq!((on.width, on.height), (Some(550), Some(560)));
    }

    #[test]
    fn the_example_names_every_setting_and_every_key() {
        let example = default_conf();
        for setting in SETTINGS {
            assert!(example.contains(&format!("# {} = {}", setting.name, setting.default)), "{}", setting.name);
        }
        for spec in keymap::SPECS {
            assert!(example.contains(&format!("# {} = \"{}\"", spec.name, spec.default)), "{}", spec.name);
        }
    }

    #[test]
    fn the_documentation_holds_the_example_the_binary_prints() {
        let docs = include_str!("../../../docs/CONFIGURATION.md");
        assert!(docs.contains(default_conf().trim_end()), "docs/CONFIGURATION.md is out of date: paste `ortu --default-conf` into its example");
    }

    #[test]
    fn values_become_the_stored_settings() {
        let config = Config::parse(
            "[popup]\ncentered = false\nscale = 150\nwidth = 700\n[history]\nkeep_days = \"reboot\"\nmax_items = 5000\n[appearance]\naccent = \"#AABBCC\"\ntheme = \"dark\"\n[shortcuts]\nopen_popup = \"Alt+V\"\n",
        );
        assert_eq!(config.warnings, Vec::<String>::new());
        let fixed: std::collections::HashMap<_, _> = config.fixed.iter().cloned().collect();
        assert_eq!(fixed["center_popup"], "0");
        assert_eq!(fixed["popup_scale"], "150");
        assert_eq!(fixed["retention_days"], "reboot");
        assert_eq!(fixed["retention_max_items"], "5000");
        assert_eq!(fixed["accent_color"], "#aabbcc");
        assert_eq!(fixed["theme"], "dark");
        assert_eq!(fixed["shortcut_open_popup"], "Alt+V");
        assert_eq!((config.width, config.height), (Some(700), None));
        assert!(config.locked().contains("theme") && !config.locked().contains("paste_on_select"));
    }

    #[test]
    fn a_wrong_value_or_name_is_reported_and_ignored() {
        let config = Config::parse("[popup]\ncentered = \"yes\"\nscale = 130\nwidth = 99999\nnope = 1\n[nothing]\nx = 1\n[keys]\npin = \"mod+nonsense\"\nghost = \"mod+g\"\n");
        assert!(config.is_empty());
        let said = config.warnings.join("\n");
        for part in ["popup.centered", "popup.scale", "popup.width", "popup.nope", "nothing.x", "keys.pin", "keys.ghost"] {
            assert!(said.contains(part), "{part} in {said}");
        }
        assert_eq!(config.warnings.len(), 7);
    }

    #[test]
    fn broken_toml_reads_nothing() {
        let config = Config::parse("[popup\ncentered = ");
        assert!(config.is_empty());
        assert_eq!(config.warnings.len(), 1);
    }

    #[test]
    fn keys_take_a_string_or_a_list_and_clashes_are_reported() {
        let config = Config::parse("[keys]\npin = [\"mod+k\", \"f2\"]\nstack = \"mod+k\"\nuse_nth = \"alt\"\n");
        assert!(config.warnings.iter().any(|w| w.contains("pin and stack")), "{:?}", config.warnings);
        assert_eq!(config.keymap.nth_label(false), "Alt+1 \u{2026} Alt+9");
        assert_eq!(config.keymap.label(keymap::Command::Pin, false), "Ctrl+K / F2");
    }

    #[test]
    fn apply_overwrites_the_stored_settings_and_merges_the_size() {
        let dir = std::env::temp_dir().join(format!("ortu-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = ClipboardDB::open(Some(&dir)).unwrap();
        db.set_setting("center_popup", "1").unwrap();
        db.set_setting(SIZE_DB, "800x600").unwrap();
        Config::parse("[popup]\ncentered = false\nheight = 700\n").apply(&db);
        assert_eq!(db.get_setting("center_popup").unwrap().as_deref(), Some("0"));
        assert_eq!(db.get_setting(SIZE_DB).unwrap().as_deref(), Some("800x700"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
