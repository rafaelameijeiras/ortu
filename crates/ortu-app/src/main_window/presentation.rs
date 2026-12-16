//! Prepare display labels, date sections and bounded file thumbnails before rendering.
use super::Line;
use crate::entry::{Entry, Preview};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone};

pub(super) fn row_key(id: i64) -> String {
    format!("row-{id}")
}

/// What the paste stack list shows for an entry.
pub(super) fn stack_label(entry: Entry) -> String {
    match entry.preview {
        Preview::Sealed => "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} (masked)".to_owned(),
        Preview::Image => "[Image]".to_owned(),
        Preview::Text(content) if !entry.files => content.split_whitespace().take(20).collect::<Vec<_>>().join(" "),
        Preview::Text(paths) => {
            let mut names = paths.lines().map(base_name);
            let first = names.next().unwrap_or("[Files]").to_owned();
            match names.count() {
                0 => first,
                more => format!("{first} +{more}"),
            }
        }
    }
}

pub(super) fn base_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The badge of a file that is not shown as a picture.
pub(super) fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && !end.is_empty() => end.chars().take(4).collect::<String>().to_uppercase(),
        _ => "FILE".to_owned(),
    }
}

/// `created_at` is UTC.
fn local<Z: TimeZone>(created_at: &str, zone: &Z) -> Option<DateTime<Z>> {
    let utc = NaiveDateTime::parse_from_str(created_at, "%Y-%m-%d %H:%M:%S").ok()?;
    Some(utc.and_utc().with_timezone(zone))
}

pub(super) fn section<Z: TimeZone>(entry: &Entry, now: &DateTime<Z>) -> &'static str {
    if entry.pinned {
        return "Pinned";
    }
    let today: NaiveDate = now.date_naive();
    let age = local(&entry.created_at, &now.timezone()).map(|d| (today - d.date_naive()).num_days());
    match age {
        Some(..=0) => "Today",
        Some(1) => "Yesterday",
        Some(2..=7) => "This Week",
        _ => "Earlier",
    }
}

/// The entries with the title of each section ahead of its first one.
pub(super) fn lines<Z: TimeZone>(entries: &[Entry], now: DateTime<Z>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut last = "";
    for (n, entry) in entries.iter().enumerate() {
        let title = section(entry, &now);
        if title != last {
            lines.push(Line::Section(title));
            last = title;
        }
        lines.push(Line::Entry(n));
    }
    lines
}

/// "just now", "5m ago", and so on.
pub(super) fn relative<Z: TimeZone>(created_at: &str, now: DateTime<Z>) -> String
where
    Z::Offset: std::fmt::Display,
{
    let Some(date) = local(created_at, &now.timezone()) else { return String::new() };
    let age = now.signed_duration_since(date.clone());
    match (age.num_minutes(), age.num_hours(), age.num_days()) {
        (..1, ..) => "just now".to_owned(),
        (m @ ..60, ..) => format!("{m}m ago"),
        (_, h @ ..24, _) => format!("{h}h ago"),
        (_, _, 1) => "Yesterday".to_owned(),
        (_, _, ..7) => date.format("%a").to_string(),
        _ => date.format("%b %-d").to_string(),
    }
}

/// The host and the rest of a web address.
pub(super) fn url_parts(content: &str) -> Option<(String, String)> {
    let content = content.trim();
    let rest = content.strip_prefix("https://").or_else(|| content.strip_prefix("http://"))?;
    if rest.contains(char::is_whitespace) {
        return None;
    }
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
    if host.is_empty() {
        return None;
    }
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    Some((host, if path == "/" { String::new() } else { path.to_owned() }))
}

/// The language badge of a text that looks like code.
pub(super) fn code_language(content: &str) -> Option<&'static str> {
    let c = content.trim();
    let starts = |words: &[&str]| words.iter().any(|w| c.starts_with(w));
    // A keyword followed by any space.
    let word = |words: &[&str]| words.iter().any(|w| c.strip_prefix(w).is_some_and(|r| r.starts_with(char::is_whitespace)));
    let from_import = c.strip_prefix("from ").is_some_and(|r| {
        let module = r.chars().take_while(|c| c.is_alphanumeric() || *c == '_').count();
        module > 0 && r[module..].starts_with(" import")
    });
    let tag = c.strip_prefix('<').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphabetic()));
    if starts(&["const", "let", "var"])
        || word(&["function", "class", "import", "export", "async"])
        || c.strip_prefix("=>").is_some_and(|r| r.trim_start().starts_with('{'))
    {
        Some("JS/TS")
    } else if from_import || starts(&["def ", "class ", "import ", "print(", "if __name__"]) {
        Some("Python")
    } else if tag || starts(&["<!DOCTYPE", "<!--"]) {
        Some("HTML")
    } else if ["select", "insert", "update", "delete", "create", "drop", "alter"].iter().any(|k| {
        c.get(..k.len()).is_some_and(|s| s.eq_ignore_ascii_case(k)) && c[k.len()..].starts_with(char::is_whitespace)
    }) {
        Some("SQL")
    } else if starts(&["git ", "npm ", "yarn ", "pip ", "brew ", "docker ", "kubectl ", "curl ", "wget ", "chmod ", "sudo "]) {
        Some("Shell")
    } else if starts(&["{", "["]) && c.len() > 10 && serde_json::from_str::<serde_json::Value>(c).is_ok() {
        Some("JSON")
    } else {
        None
    }
}

/// Largest picture file read for a card, and how many cards get one per list.
pub(super) const FILE_PICTURE_MAX: u64 = 4 * 1024 * 1024;
pub(super) const FILE_PICTURES: usize = 12;

/// The bytes of the first picture among a copied set of files, when it is small enough.
pub(super) fn file_picture(entry: &Entry, read: &mut usize) -> Option<Vec<u8>> {
    let Preview::Text(paths) = &entry.preview else { return None };
    if !entry.files || *read >= FILE_PICTURES {
        return None;
    }
    let path = paths.lines().find(|p| {
        let ext = extension(base_name(p)).to_ascii_lowercase();
        ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&ext.as_str())
    })?;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > FILE_PICTURE_MAX {
        return None;
    }
    *read += 1;
    std::fs::read(path).ok()
}
