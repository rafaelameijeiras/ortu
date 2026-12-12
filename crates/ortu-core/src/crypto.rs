// Field-level encryption for sensitive (masked) clipboard items.
//
// Only items the user marks sensitive (or auto-masked secrets) are encrypted —
// not the whole database. The key lives in a 0600 file in the app data dir.
// Encrypted values are tagged with an `enc:v1:` prefix so they're detectable
// without a separate flag. If the key is ever lost, only sensitive items become
// unreadable; everything else is untouched.

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use base64::Engine as _;
use std::path::Path;

const PREFIX: &str = "enc:v1:";
const B64: base64::engine::general_purpose::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Loads the 256-bit sensitive-item key, creating it on first use.
pub fn get_or_create_key(data_dir: &Path) -> Result<[u8; 32], String> {
    let path = data_dir.join(".sensitive_key");

    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
    }

    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, key).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

/// True if `value` is an Ortu-encrypted payload.
pub fn is_encrypted(value: &str) -> bool {
    value.starts_with(PREFIX)
}

/// Encrypts plaintext into a tagged, base64 (nonce || ciphertext) string.
pub fn encrypt(key: &[u8; 32], plaintext: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut combined = nonce.to_vec();
    combined.extend_from_slice(&ciphertext);
    Ok(format!("{}{}", PREFIX, B64.encode(combined)))
}

/// Decrypts a value produced by `encrypt`. Errors if the key is wrong/missing.
pub fn decrypt(key: &[u8; 32], stored: &str) -> Result<String, String> {
    let b64 = stored
        .strip_prefix(PREFIX)
        .ok_or_else(|| "value is not encrypted".to_string())?;
    let data = B64.decode(b64).map_err(|e| e.to_string())?;
    if data.len() < 12 {
        return Err("ciphertext too short".to_string());
    }
    let (nonce, ciphertext) = data.split_at(12);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "decryption failed (key unavailable or data corrupt)".to_string())?;
    String::from_utf8(plaintext).map_err(|e| e.to_string())
}

// Password-protected backups. The whole file is encrypted, unlike the per-item key above, so a
// backup can be opened on another machine with nothing but its password. The file stays JSON:
// a small header says how the key was derived, and the data is AES-256-GCM sealed.

const BACKUP_MARK: &str = "encrypted";
const BACKUP_VERSION: u64 = 1;
/// Authenticated with the data, so a file cannot be passed off as another format.
const BACKUP_AAD: &[u8] = b"ortu-backup-v1";
/// What a new backup costs to open: 64 MiB of memory, three passes.
const KDF_MEMORY_KIB: u32 = 65_536;
const KDF_ITERATIONS: u32 = 3;
const KDF_PARALLELISM: u32 = 1;
/// What a file may ask for. A file is not trusted: without a limit, its header could make the app
/// use gigabytes or minutes before the password is even checked.
const KDF_MEMORY_RANGE: std::ops::RangeInclusive<u64> = 8_192..=262_144;
const KDF_ITERATIONS_RANGE: std::ops::RangeInclusive<u64> = 1..=10;
const KDF_PARALLELISM_RANGE: std::ops::RangeInclusive<u64> = 1..=8;

const WRONG_PASSWORD: &str = "wrong password, or the file is damaged";

fn derive_key(password: &str, salt: &[u8], memory_kib: u32, iterations: u32, parallelism: u32) -> Result<[u8; 32], String> {
    let params = argon2::Params::new(memory_kib, iterations, parallelism, Some(32)).map_err(|e| e.to_string())?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    argon.hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| e.to_string())?;
    Ok(key)
}

/// True if `file` is a backup made with a password.
pub fn is_protected_backup(file: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(file)
        .is_ok_and(|v| v.get("ortu_backup").and_then(|m| m.as_str()) == Some(BACKUP_MARK))
}

/// Encrypts the backup's JSON with a password, giving the text of the file to write.
pub fn seal_backup(password: &str, json: &str) -> Result<String, String> {
    if password.is_empty() {
        return Err("the password is empty".to_string());
    }
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut salt).map_err(|e| e.to_string())?;
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let key = derive_key(password, &salt, KDF_MEMORY_KIB, KDF_ITERATIONS, KDF_PARALLELISM)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let data = cipher
        .encrypt(Nonce::from_slice(&nonce), aes_gcm::aead::Payload { msg: json.as_bytes(), aad: BACKUP_AAD })
        .map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&serde_json::json!({
        "ortu_backup": BACKUP_MARK,
        "version": BACKUP_VERSION,
        "kdf": "argon2id",
        "memory_kib": KDF_MEMORY_KIB,
        "iterations": KDF_ITERATIONS,
        "parallelism": KDF_PARALLELISM,
        "salt": B64.encode(salt),
        "nonce": B64.encode(nonce),
        "data": B64.encode(data),
    }))
    .map_err(|e| e.to_string())
}

/// Opens a file made by `seal_backup`, giving the backup's JSON.
pub fn open_backup(password: &str, file: &str) -> Result<String, String> {
    let header: serde_json::Value = serde_json::from_str(file).map_err(|e| e.to_string())?;
    if header.get("ortu_backup").and_then(|m| m.as_str()) != Some(BACKUP_MARK) {
        return Err("this file is not a protected backup".to_string());
    }
    if header.get("version").and_then(|v| v.as_u64()) != Some(BACKUP_VERSION) {
        return Err("this backup comes from a newer version of Ortu".to_string());
    }
    let number = |field: &str, range: &std::ops::RangeInclusive<u64>| {
        header.get(field).and_then(|v| v.as_u64()).filter(|n| range.contains(n)).map(|n| n as u32)
    };
    let refused = "the file asks for settings this app does not accept".to_string();
    let (Some(memory), Some(iterations), Some(parallelism)) = (
        number("memory_kib", &KDF_MEMORY_RANGE),
        number("iterations", &KDF_ITERATIONS_RANGE),
        number("parallelism", &KDF_PARALLELISM_RANGE),
    ) else {
        return Err(refused);
    };
    if header.get("kdf").and_then(|k| k.as_str()) != Some("argon2id") {
        return Err(refused);
    }
    let field = |name: &str| -> Result<Vec<u8>, String> {
        let text = header.get(name).and_then(|v| v.as_str()).ok_or_else(|| format!("the file has no {name}"))?;
        B64.decode(text).map_err(|e| e.to_string())
    };
    let (salt, nonce, data) = (field("salt")?, field("nonce")?, field("data")?);
    if nonce.len() != 12 || salt.len() < 8 {
        return Err("the file is damaged".to_string());
    }
    let key = derive_key(password, &salt, memory, iterations, parallelism)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let plain = cipher
        .decrypt(Nonce::from_slice(&nonce), aes_gcm::aead::Payload { msg: &data, aad: BACKUP_AAD })
        .map_err(|_| WRONG_PASSWORD.to_string())?;
    String::from_utf8(plain).map_err(|_| WRONG_PASSWORD.to_string())
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    const JSON: &str = r#"{"history": [{"raw_content": "hunter2"}], "groups": [], "exported_at": "x"}"#;

    #[test]
    fn a_protected_backup_hides_the_data_and_opens_with_the_same_password() {
        let file = seal_backup("correct horse", JSON).unwrap();
        assert!(is_protected_backup(&file));
        assert!(!file.contains("hunter2") && !file.contains("history"));
        assert_eq!(open_backup("correct horse", &file).unwrap(), JSON);
    }

    #[test]
    fn a_wrong_password_or_an_empty_one_opens_nothing() {
        let file = seal_backup("correct horse", JSON).unwrap();
        for wrong in ["correct hors", "Correct horse", ""] {
            let e = open_backup(wrong, &file).unwrap_err();
            assert_eq!(e, "wrong password, or the file is damaged", "{wrong:?}");
        }
        assert_eq!(seal_backup("", JSON).unwrap_err(), "the password is empty");
    }

    #[test]
    fn the_same_text_and_password_never_give_the_same_file() {
        let (a, b) = (seal_backup("pw", JSON).unwrap(), seal_backup("pw", JSON).unwrap());
        assert_ne!(a, b);
    }

    #[test]
    fn a_plain_backup_is_not_protected_and_is_left_alone() {
        assert!(!is_protected_backup(JSON));
        assert!(!is_protected_backup("not json at all"));
        assert!(!is_protected_backup(r#"{"ortu_backup": "something else"}"#));
    }

    #[test]
    fn a_changed_file_is_refused() {
        let file = seal_backup("pw", JSON).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&file).unwrap();
        let data = value["data"].as_str().unwrap().to_owned();
        let flipped = if data.starts_with('A') { "B" } else { "A" };
        value["data"] = format!("{flipped}{}", &data[1..]).into();
        let e = open_backup("pw", &value.to_string()).unwrap_err();
        assert_eq!(e, "wrong password, or the file is damaged");
    }

    #[test]
    fn costs_that_could_exhaust_the_machine_are_refused_before_any_work() {
        let file = seal_backup("pw", JSON).unwrap();
        for (field, value) in [("memory_kib", 4_000_000u64), ("iterations", 500), ("parallelism", 64), ("memory_kib", 1)] {
            let mut v: serde_json::Value = serde_json::from_str(&file).unwrap();
            v[field] = value.into();
            let e = open_backup("pw", &v.to_string()).unwrap_err();
            assert_eq!(e, "the file asks for settings this app does not accept", "{field}");
        }
    }

    #[test]
    fn a_header_with_a_short_salt_or_no_data_is_refused_without_panicking() {
        let file = seal_backup("pw", JSON).unwrap();
        for (field, value) in [("salt", "AAAAAAA="), ("data", ""), ("nonce", "AAAA")] {
            let mut v: serde_json::Value = serde_json::from_str(&file).unwrap();
            v[field] = value.into();
            assert!(open_backup("pw", &v.to_string()).is_err(), "{field}");
        }
    }

    #[test]
    fn a_file_from_a_newer_format_is_named_as_such() {
        let file = seal_backup("pw", JSON).unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&file).unwrap();
        v["version"] = 2.into();
        let e = open_backup("pw", &v.to_string()).unwrap_err();
        assert_eq!(e, "this backup comes from a newer version of Ortu");
    }
}
