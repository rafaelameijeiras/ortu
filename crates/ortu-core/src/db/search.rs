//! History filtering, ordering and counts for the sidebar.
use super::{ClipboardDB, ClipboardItem, SidebarCounts};
use regex::{Regex, RegexBuilder};
use rusqlite::{params, Connection, Result};
use std::collections::HashMap;

fn fuzzy_score(query: &str, text: &str) -> i32 {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return 0;
    }
    let t = text.to_lowercase();
    if t.contains(&q) {
        return 1000 - (t.find(&q).unwrap_or(0) as i32);
    }

    let mut score = 0;
    let mut last_idx = 0usize;
    for qc in q.chars() {
        if let Some(pos) = t[last_idx..].find(qc) {
            score += 8;
            last_idx += pos + 1;
        } else {
            return -1;
        }
    }
    score
}

/// Builds an FTS5 MATCH query from free user text. Each alphanumeric token
/// becomes a quoted prefix term so partial words match. Returns None when there
/// are no usable tokens (caller falls back to LIKE).
fn build_fts_query(input: &str) -> Option<String> {
    let tokens: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

/// How much of each text a regex search reads.
pub(super) const REGEX_SCAN_BYTES: usize = 256 * 1024;

/// The pattern of a `/pattern/` search term. Anything else is plain text, so
/// paths such as `/home/me/file` keep matching as typed.
fn regex_pattern(term: &str) -> Option<&str> {
    term.strip_prefix('/')?
        .strip_suffix('/')
        .filter(|pattern| !pattern.is_empty())
}

fn compile_regex(pattern: &str) -> std::result::Result<Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
}

/// Whether `term` is written as a regex but cannot be compiled, in which case
/// the history search finds nothing.
pub fn is_invalid_regex(term: &str) -> bool {
    regex_pattern(term.trim()).is_some_and(|pattern| compile_regex(pattern).is_err())
}

fn regex_finds(regex: &Regex, text: &str) -> bool {
    let mut end = text.len().min(REGEX_SCAN_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    regex.is_match(&text[..end])
}

/// Matches what the user can read of an entry: never sensitive or encrypted
/// content, nor the hash that stands for an image.
fn regex_matches_item(regex: &Regex, item: &ClipboardItem) -> bool {
    let finds = |text: &str| regex_finds(regex, text);
    if item.description.as_deref().is_some_and(finds) {
        return true;
    }
    let content = item.raw_content.as_str();
    if item.is_sensitive || item.content_type == "image" || crate::crypto::is_encrypted(content) {
        return false;
    }
    if item.content_type == "files" {
        if let Ok(paths) = serde_json::from_str::<Vec<String>>(content) {
            return paths.iter().any(|path| finds(path));
        }
    }
    finds(content)
}

impl ClipboardDB {
    /// Splits "<group> <search>". Group names may contain spaces, so the longest
    /// existing name wins; otherwise the first word is the filter.
    fn split_group_filter<'a>(conn: &Connection, filter: &'a str) -> Result<(String, &'a str)> {
        let mut stmt = conn.prepare("SELECT name FROM groups ORDER BY length(name) DESC")?;
        for name in stmt.query_map([], |row| row.get::<_, String>(0))? {
            let name = name?;
            match filter.strip_prefix(&name) {
                Some("") => return Ok((name, "")),
                Some(rest) if rest.starts_with(' ') => return Ok((name, &rest[1..])),
                _ => {}
            }
        }
        let (name, term) = filter.split_once(' ').unwrap_or((filter, ""));
        Ok((name.to_string(), term))
    }

    /// History as the user sees it: with `hide_grouped_entries` on, anything in
    /// one of their groups is left out unless a group or type filter is used.
    /// Secure groups never show outside themselves.
    pub fn get_history(&self, search: Option<String>) -> Result<Vec<ClipboardItem>> {
        let hide = self.get_setting("hide_grouped_entries")?.as_deref() == Some("1");
        self.query_history(search, hide, true)
    }

    pub fn query_history(
        &self,
        search: Option<String>,
        hide_grouped: bool,
        hide_secure: bool,
    ) -> Result<Vec<ClipboardItem>> {
        let not_secure = |table: &str| {
            if !hide_secure {
                return "1".to_string();
            }
            format!(
                "NOT EXISTS (
                    SELECT 1 FROM item_groups sig
                    JOIN groups sg ON sig.group_id = sg.id
                    WHERE sig.item_id = {table}.id AND sg.is_secure = 1
                )"
            )
        };
        // Applied in SQL so that hidden rows don't count against the LIMIT.
        let ungrouped = if hide_grouped {
            "NOT EXISTS (
                SELECT 1 FROM item_groups ig
                JOIN groups g ON ig.group_id = g.id
                WHERE ig.item_id = history.id AND g.is_system = 0
            )"
        } else {
            "1"
        };
        let visible = format!("{ungrouped} AND {}", not_secure("history"));
        let typed = not_secure("h");
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt;
        let mut rows;
        let mut fuzzy_query: Option<String> = None;
        // A regex is applied while reading the rows, so its queries select
        // everything in scope and the limit counts matches only.
        let mut regex: Option<Regex> = None;
        let mut max_matches = 100;
        // Set for a search outside any filter, which also matches these names.
        let mut group_names: Option<HashMap<i64, Vec<String>>> = None;

        if let Some(s) = search {
            if s.starts_with("group:") || s.starts_with("category:") {
                let filter = s
                    .trim_start_matches("group:")
                    .trim_start_matches("category:");
                let (group_name, search_term) = Self::split_group_filter(&conn, filter)?;
                let mut search_pattern = format!("%{}%", search_term);
                let (mut limit, mut group_limit) = (100, 1000);
                if let Some(pattern) = regex_pattern(search_term) {
                    let Ok(compiled) = compile_regex(pattern) else {
                        return Ok(Vec::new());
                    };
                    regex = Some(compiled);
                    search_pattern = "%".to_string();
                    (limit, group_limit) = (-1, -1);
                }

                if group_name.eq_ignore_ascii_case("text") {
                    stmt = conn.prepare(&format!(
                        "SELECT h.id, h.content_type, h.raw_content, h.category, h.is_permanent, h.created_at, h.description, COALESCE(h.is_manual, 0), COALESCE(h.is_sensitive, 0)
                         FROM history h
                         WHERE {typed} AND h.content_type = 'text' AND (h.raw_content LIKE ?1 OR h.description LIKE ?1)
                         ORDER BY h.is_permanent DESC, h.created_at DESC, h.id DESC
                         LIMIT {limit}"
                    ))?;
                    rows = stmt.query(params![search_pattern])?;
                } else if group_name.eq_ignore_ascii_case("images") {
                    stmt = conn.prepare(&format!(
                        "SELECT h.id, h.content_type, h.raw_content, h.category, h.is_permanent, h.created_at, h.description, COALESCE(h.is_manual, 0), COALESCE(h.is_sensitive, 0)
                         FROM history h
                         WHERE {typed} AND h.content_type = 'image' AND (h.raw_content LIKE ?1 OR h.description LIKE ?1)
                         ORDER BY h.is_permanent DESC, h.created_at DESC, h.id DESC
                         LIMIT {limit}"
                    ))?;
                    rows = stmt.query(params![search_pattern])?;
                } else if group_name.eq_ignore_ascii_case("files") {
                    stmt = conn.prepare(&format!(
                        "SELECT h.id, h.content_type, h.raw_content, h.category, h.is_permanent, h.created_at, h.description, COALESCE(h.is_manual, 0), COALESCE(h.is_sensitive, 0)
                         FROM history h
                         WHERE {typed} AND h.content_type = 'files' AND (h.raw_content LIKE ?1 OR h.description LIKE ?1)
                         ORDER BY h.is_permanent DESC, h.created_at DESC, h.id DESC
                         LIMIT {limit}"
                    ))?;
                    rows = stmt.query(params![search_pattern])?;
                } else if group_name.eq_ignore_ascii_case("url")
                    || group_name.eq_ignore_ascii_case("urls")
                {
                    stmt = conn.prepare(&format!(
                        "SELECT DISTINCT h.id, h.content_type, h.raw_content, h.category, h.is_permanent, h.created_at, h.description, COALESCE(h.is_manual, 0), COALESCE(h.is_sensitive, 0)
                         FROM history h
                         LEFT JOIN item_groups ig ON h.id = ig.item_id
                         LEFT JOIN groups g ON ig.group_id = g.id
                         WHERE {typed} AND (
                            g.name = 'URL'
                            OR h.raw_content LIKE 'http://%'
                            OR h.raw_content LIKE 'https://%'
                            OR h.raw_content LIKE 'ftp://%'
                         ) AND (h.raw_content LIKE ?1 OR h.description LIKE ?1)
                         ORDER BY h.is_permanent DESC, h.created_at DESC, h.id DESC
                         LIMIT {limit}"
                    ))?;
                    rows = stmt.query(params![search_pattern])?;
                } else {
                    if regex.is_some() {
                        max_matches = 1000;
                    }
                    stmt = conn.prepare(&format!(
                        "SELECT DISTINCT h.id, h.content_type, h.raw_content, h.category, h.is_permanent, h.created_at, h.description, COALESCE(h.is_manual, 0), COALESCE(h.is_sensitive, 0)
                         FROM history h
                         JOIN item_groups ig ON h.id = ig.item_id
                         JOIN groups g ON ig.group_id = g.id
                         WHERE g.name = ?1
                           AND ((COALESCE(h.is_sensitive, 0) = 0 AND h.raw_content LIKE ?2)
                                OR COALESCE(h.description, '') LIKE ?2)
                         ORDER BY h.is_permanent DESC, h.created_at DESC, h.id DESC
                         LIMIT {group_limit}"
                    ))?;
                    rows = stmt.query(params![group_name, search_pattern])?;
                }
            } else if let Some(pattern) = regex_pattern(&s) {
                let Ok(compiled) = compile_regex(pattern) else {
                    return Ok(Vec::new());
                };
                regex = Some(compiled);
                let mut names: HashMap<i64, Vec<String>> = HashMap::new();
                let mut named = conn.prepare(
                    "SELECT ig.item_id, g.name FROM item_groups ig
                     JOIN groups g ON ig.group_id = g.id",
                )?;
                for row in named.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
                    let (id, name) = row?;
                    names.entry(id).or_default().push(name);
                }
                group_names = Some(names);
                stmt = conn.prepare(&format!(
                    "SELECT id, content_type, raw_content, category, is_permanent, created_at, description, COALESCE(is_manual, 0), COALESCE(is_sensitive, 0)
                     FROM history
                     WHERE {visible}
                     ORDER BY is_permanent DESC, created_at DESC, id DESC"
                ))?;
                rows = stmt.query([])?;
            } else {
                fuzzy_query = Some(s.clone());
                let pattern = format!("%{}%", s);
                // Fast path: FTS5 retrieves content/description candidates; we
                // still match category/group names for parity, then the Rust
                // fuzzy reranker orders the candidate set.
                match (self.fts_enabled, build_fts_query(&s)) {
                    (true, Some(fts)) => {
                        stmt = conn.prepare(&format!(
                            "SELECT id, content_type, raw_content, category, is_permanent, created_at, description, COALESCE(is_manual, 0), COALESCE(is_sensitive, 0)
                             FROM history
                             WHERE {visible} AND (id IN (SELECT rowid FROM history_fts WHERE history_fts MATCH ?1)
                                OR category LIKE ?2
                                OR EXISTS (
                                    SELECT 1
                                    FROM item_groups ig
                                    JOIN groups g ON ig.group_id = g.id
                                    WHERE ig.item_id = history.id AND g.name LIKE ?2
                                ))
                             ORDER BY is_permanent DESC, created_at DESC, id DESC
                             LIMIT 500"
                        ))?;
                        rows = stmt.query(params![fts, pattern])?;
                    }
                    _ => {
                        // Fallback: LIKE scan (FTS unavailable or no usable tokens).
                        stmt = conn.prepare(&format!(
                            "SELECT id, content_type, raw_content, category, is_permanent, created_at, description, COALESCE(is_manual, 0), COALESCE(is_sensitive, 0)
                             FROM history
                             WHERE {visible} AND (raw_content LIKE ?1
                                OR description LIKE ?1
                                OR category LIKE ?1
                                OR EXISTS (
                                    SELECT 1
                                    FROM item_groups ig
                                    JOIN groups g ON ig.group_id = g.id
                                    WHERE ig.item_id = history.id AND g.name LIKE ?1
                                ))
                             ORDER BY is_permanent DESC, created_at DESC, id DESC
                             LIMIT 500"
                        ))?;
                        rows = stmt.query(params![pattern])?;
                    }
                }
            }
        } else {
            stmt = conn.prepare(&format!(
                "SELECT id, content_type, raw_content, category, is_permanent, created_at, description, COALESCE(is_manual, 0), COALESCE(is_sensitive, 0)
                 FROM history
                 WHERE {visible}
                 ORDER BY is_permanent DESC, created_at DESC, id DESC
                 LIMIT 100"
            ))?;
            rows = stmt.query([])?;
        }

        let mut items = Vec::new();
        let mut item_ids = Vec::new();

        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let is_sensitive: bool = row.get(8)?;
            // Sensitive items are never sent to the UI in clear; the content
            // stays encrypted at rest and is only revealed on explicit request.
            let raw_content: String = if is_sensitive {
                String::new()
            } else {
                row.get(2)?
            };
            let item = ClipboardItem {
                id,
                content_type: row.get(1)?,
                raw_content,
                category: row.get(3)?,
                groups: Vec::new(),
                is_permanent: row.get(4)?,
                created_at: row.get(5)?,
                description: row.get(6)?,
                is_manual: row.get(7)?,
                is_sensitive,
            };
            if let Some(regex) = &regex {
                let named = group_names.as_ref().is_some_and(|names| {
                    item.category
                        .iter()
                        .chain(names.get(&id).into_iter().flatten())
                        .any(|name| regex_finds(regex, name))
                });
                if !named && !regex_matches_item(regex, &item) {
                    continue;
                }
            }
            item_ids.push(id);
            items.push(item);
            if regex.is_some() && items.len() == max_matches {
                break;
            }
        }

        // Fetch groups for these items
        if !item_ids.is_empty() {
            // SQLite has a limit on the number of variables (usually 999).
            // For larger sets, we can use a temporary table or chunk the requests.
            // Since this is for a UI list (limited to 100), we are safe for now,
            // but for backup/restore we need to be careful.
            // Let's implement chunking as a safety measure.
            let mut groups_map: HashMap<i64, Vec<String>> = HashMap::new();

            for chunk in item_ids.chunks(900) {
                let placeholders: Vec<String> = chunk.iter().map(|_| "?".to_string()).collect();
                let sql = format!(
                    "SELECT ig.item_id, g.name
                     FROM item_groups ig
                     JOIN groups g ON ig.group_id = g.id
                     WHERE ig.item_id IN ({})",
                    placeholders.join(",")
                );

                let mut stmt = conn.prepare(&sql)?;
                let params = rusqlite::params_from_iter(chunk.iter());
                let mut group_rows = stmt.query(params)?;

                while let Some(row) = group_rows.next()? {
                    let item_id: i64 = row.get(0)?;
                    let group_name: String = row.get(1)?;
                    groups_map.entry(item_id).or_default().push(group_name);
                }
            }

            for item in &mut items {
                if let Some(g_list) = groups_map.get(&item.id) {
                    item.groups = g_list.clone();
                }
            }
        }

        if let Some(query) = fuzzy_query {
            let mut ranked: Vec<(i32, ClipboardItem)> = items
                .into_iter()
                .filter_map(|item| {
                    let group_text = item.groups.join(" ");
                    let combined = format!(
                        "{} {} {} {}",
                        item.raw_content,
                        item.description.clone().unwrap_or_default(),
                        item.category.clone().unwrap_or_default(),
                        group_text
                    );
                    let score = fuzzy_score(&query, &combined);
                    if score >= 0 {
                        Some((score, item))
                    } else {
                        None
                    }
                })
                .collect();
            ranked.sort_by(|a, b| b.0.cmp(&a.0));
            items = ranked.into_iter().take(100).map(|(_, item)| item).collect();
        }

        Ok(items)
    }

    /// Fetches items by id (for the paste stack), masking sensitive content and
    /// returning them in the same order as `ids`.
    pub fn get_items_by_ids(&self, ids: &[i64]) -> Result<Vec<ClipboardItem>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
        let sql = format!(
            "SELECT id, content_type, raw_content, category, is_permanent, created_at, description, COALESCE(is_manual, 0), COALESCE(is_sensitive, 0)
             FROM history WHERE id IN ({})",
            placeholders.join(",")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
            let is_sensitive: bool = row.get(8)?;
            let raw_content: String = if is_sensitive { String::new() } else { row.get(2)? };
            Ok(ClipboardItem {
                id: row.get(0)?,
                content_type: row.get(1)?,
                raw_content,
                category: row.get(3)?,
                groups: Vec::new(),
                is_permanent: row.get(4)?,
                created_at: row.get(5)?,
                description: row.get(6)?,
                is_manual: row.get(7)?,
                is_sensitive,
            })
        })?;
        let mut by_id: HashMap<i64, ClipboardItem> = HashMap::new();
        for r in rows {
            let item = r?;
            by_id.insert(item.id, item);
        }
        Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    /// Totals for the sidebar, over every entry (the lists are capped). Each one
    /// counts what its filter shows.
    pub fn sidebar_counts(&self) -> Result<SidebarCounts> {
        let hide_grouped = self.get_setting("hide_grouped_entries")?.as_deref() == Some("1");
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let linked = |condition: &str| {
            format!(
                "EXISTS (SELECT 1 FROM item_groups ig JOIN groups g ON g.id = ig.group_id
                         WHERE ig.item_id = history.id AND {condition})"
            )
        };
        let open = format!("NOT {}", linked("g.is_secure = 1"));
        let count = |condition: &str| -> Result<i64> {
            conn.query_row(
                &format!("SELECT COUNT(*) FROM history WHERE {open} AND ({condition})"),
                [],
                |row| row.get(0),
            )
        };
        let ungrouped = format!("NOT {}", linked("g.is_system = 0"));
        let url = format!(
            "{} OR raw_content LIKE 'http://%' OR raw_content LIKE 'https://%'
             OR raw_content LIKE 'ftp://%'",
            linked("g.name = 'URL'")
        );
        let groups = {
            let mut stmt = conn.prepare(
                "SELECT g.name, COUNT(ig.item_id) FROM groups g
                 LEFT JOIN item_groups ig ON ig.group_id = g.id
                 WHERE g.is_system = 0 GROUP BY g.id",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<_>>()?
        };
        Ok(SidebarCounts {
            all: count(if hide_grouped { &ungrouped } else { "1" })?,
            url: count(&url)?,
            text: count("content_type = 'text'")?,
            images: count("content_type = 'image'")?,
            files: count("content_type = 'files'")?,
            groups,
        })
    }
}
