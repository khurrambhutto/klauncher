//! The consent file contains no clips. An inaccessible vault must never be
//! overwritten with a new key or replaced with a plaintext fallback.
use super::Entry;
use aes_gcm::{
    AeadCore, Aes256Gcm, KeyInit,
    aead::{Aead, OsRng},
};
use anyhow::{Result, ensure};
use secret_service::{EncryptionType, blocking::SecretService};
use std::{
    collections::HashMap, fs, io::Write, os::unix::fs::DirBuilderExt, path::PathBuf, sync::Arc,
};

fn path(name: &str) -> Result<PathBuf> {
    Ok(crate::search_state::state_path()?.with_file_name(name))
}

fn atomic_write(name: &str, data: &[u8]) -> Result<()> {
    let path = path(name)?;
    let dir = path.parent().unwrap();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}

/// An absent file means the user has never opted in. Zero means recording,
/// u64::MAX means paused indefinitely, other values are Unix resume times.
pub(super) fn consent() -> Option<u64> {
    let value = fs::read_to_string(path("clipboard.mode").ok()?).ok()?;
    match value.as_str() {
        "record" => Some(0),
        "pause" => Some(u64::MAX),
        other => other.strip_prefix("until ")?.parse().ok(),
    }
}
pub(super) fn set_consent(until: u64) -> Result<()> {
    let mode = match until {
        0 => "record".to_owned(),
        u64::MAX => "pause".to_owned(),
        t => format!("until {t}"),
    };
    atomic_write("clipboard.mode", mode.as_bytes())
}

const FILE: &str = "clipboard.v1";
pub(super) struct Vault(Aes256Gcm);
impl Vault {
    pub fn open() -> Result<Self> {
        anyhow::ensure!(std::env::var_os("KLAUNCHER_MEMORY_ONLY").is_none());
        let service = SecretService::connect(EncryptionType::Dh)?;
        let collection = service.get_default_collection()?;
        ensure!(!collection.is_locked()?);
        let attrs = HashMap::from([
            ("application", crate::setup::APP_ID),
            ("purpose", "clipboard-v1"),
        ]);
        let key = if let Some(item) = collection.search_items(attrs.clone())?.first() {
            item.get_secret()?
        } else {
            ensure!(!path(FILE)?.try_exists()?);
            let key = Aes256Gcm::generate_key(OsRng);
            collection.create_item(
                "klauncher clipboard history",
                attrs,
                &key,
                false,
                "application/octet-stream",
            )?;
            key.to_vec()
        };
        Ok(Self(
            Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("Invalid key"))?,
        ))
    }
    fn seal(&self, entries: &[Arc<Entry>]) -> Result<Vec<u8>> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let data = bincode::serialize(entries)?;
        let mut out = nonce.to_vec();
        out.extend(
            self.0
                .encrypt(&nonce, data.as_slice())
                .map_err(|_| anyhow::anyhow!("Cannot encrypt clipboard"))?,
        );
        Ok(out)
    }
    fn decode(&self, bytes: &[u8]) -> Result<Vec<Arc<Entry>>> {
        ensure!(bytes.len() >= 28);
        let (nonce, ciphertext) = bytes.split_at(12);
        let data = self
            .0
            .decrypt(nonce.into(), ciphertext)
            .map_err(|_| anyhow::anyhow!("Cannot unlock clipboard"))?;
        Ok(bincode::deserialize(&data)?)
    }
    pub fn save(&self, entries: &[Arc<Entry>]) -> Result<()> {
        atomic_write(FILE, &self.seal(entries)?)
    }
    pub fn load(&self) -> Result<Vec<Arc<Entry>>> {
        let path = path(FILE)?;
        if !path.try_exists()? {
            return Ok(Vec::new());
        }
        ensure!(fs::metadata(&path)?.len() <= 128 * 1024 * 1024);
        self.decode(&fs::read(path)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_round_trip_and_corruption() {
        let vault = Vault(Aes256Gcm::new(&Aes256Gcm::generate_key(OsRng)));
        let e = Entry::new("text/plain", b"private test".to_vec(), None).unwrap();
        let mut bytes = vault.seal(&[Arc::new(e)]).unwrap();
        assert!(!bytes.windows(12).any(|b| b == b"private test"));
        assert_eq!(vault.decode(&bytes).unwrap()[0].data, b"private test");
        bytes[13] ^= 1;
        assert!(vault.decode(&bytes).is_err());
        assert!(vault.decode(&[]).is_err());
    }
}
