use super::{BackupData, ClipboardItem};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, Connection, Result};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

pub(super) const VERSION: u32 = 2;

pub(super) fn legacy_version() -> u32 {
    1
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub(super) struct Image {
    png: String,
    thumb: Option<String>,
}

pub(super) fn images(
    conn: &Connection,
    history: &[ClipboardItem],
) -> Result<BTreeMap<String, Image>> {
    let mut images = BTreeMap::new();
    let mut lookup = conn.prepare("SELECT data, thumb FROM blobs WHERE hash = ?1")?;
    for item in history.iter().filter(|item| item.content_type == "image") {
        let hash = &item.raw_content;
        if !images.contains_key(hash) {
            let image = lookup.query_row([hash], |row| {
                Ok(Image {
                    png: STANDARD.encode(row.get::<_, Vec<u8>>(0)?),
                    thumb: row
                        .get::<_, Option<Vec<u8>>>(1)?
                        .map(|v| STANDARD.encode(v)),
                })
            })?;
            images.insert(hash.clone(), image);
        }
    }
    Ok(images)
}

fn invalid(reason: &str) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(
        io::Error::new(io::ErrorKind::InvalidData, reason.to_owned()).into(),
    )
}

impl BackupData {
    pub(super) fn restore_payloads(&mut self, conn: &Connection, replace: bool) -> Result<()> {
        if self.version == 1 {
            // Old backups only recorded hashes. Reuse local bytes when available,
            // but don't import unusable image rows on a different machine.
            let mut exists = conn.prepare("SELECT 1 FROM blobs WHERE hash = ?1")?;
            let mut kept = Vec::new();
            for item in self.history.drain(..) {
                if item.content_type != "image" || exists.exists([&item.raw_content])? {
                    kept.push(item);
                }
            }
            self.history = kept;
            return Ok(());
        }
        if self.version != VERSION {
            return Err(invalid("unsupported backup version"));
        }
        let mut insert = conn.prepare(
            "INSERT INTO blobs (hash, mime, data, thumb) VALUES (?1, 'image/png', ?2, ?3)
             ON CONFLICT(hash) DO NOTHING",
        )?;
        let mut seen = std::collections::HashSet::new();
        for item in self.history.iter().filter(|i| i.content_type == "image") {
            let hash = &item.raw_content;
            if !seen.insert(hash) {
                continue;
            }
            let image = self
                .images
                .remove(hash)
                .ok_or_else(|| invalid("missing backup image"))?;
            let png = STANDARD
                .decode(image.png)
                .map_err(|_| invalid("invalid backup image"))?;
            // Capture hashes the RGBA pixels, not the encoded PNG.
            let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .map_err(|_| invalid("invalid backup PNG"))?
                .into_rgba8();
            if crate::clipboard::sha256_hex(pixels.as_raw()) != *hash {
                return Err(invalid("backup image does not match its hash"));
            }
            let thumb = image
                .thumb
                .map(|v| STANDARD.decode(v))
                .transpose()
                .map_err(|_| invalid("invalid backup thumbnail"))?;
            insert.execute(params![hash, png, thumb])?;
        }
        if !self.images.is_empty() {
            return Err(invalid("unreferenced backup image"));
        }
        // Missing means a selection, while an empty list is a full backup with no snippets.
        if let Some(snippets) = self.snippets.take() {
            if replace {
                conn.execute("DELETE FROM snippets", [])?;
            }
            let mut insert = conn.prepare(
                "INSERT INTO snippets (name, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(name) DO NOTHING",
            )?;
            for s in snippets {
                insert.execute(params![s.name, s.body, s.created_at, s.updated_at])?;
            }
        }
        Ok(())
    }
}

pub(super) fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing backup directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
