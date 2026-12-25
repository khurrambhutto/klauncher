//! Private, per-user search preferences and successful launches.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

const HISTORY_LIMIT: usize = 100;
const MAX_QUERY_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Strict,
    #[default]
    Balanced,
    Broad,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Usage {
    pub count: u64,
    pub last_used: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Recall {
    pub query: String,
    pub id: String,
    #[serde(skip)]
    pub key: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct SearchState {
    pub favorites: BTreeSet<String>,
    pub excluded: BTreeSet<String>,
    pub aliases: BTreeMap<String, String>,
    pub preferred_profiles: BTreeMap<String, crate::profiles::Profile>,
    pub sensitivity: Sensitivity,
    pub usage: BTreeMap<String, Usage>,
    pub history: Vec<Recall>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl SearchState {
    pub fn record(&mut self, id: String, query: &str, timestamp: u64) {
        let usage = self.usage.entry(id.clone()).or_default();
        usage.count = usage.count.saturating_add(1);
        usage.last_used = timestamp;
        let query = query.trim();
        if query.is_empty() || query.len() > MAX_QUERY_BYTES {
            return;
        }
        let key = crate::catalog::query_key(query);
        self.history.retain(|item| item.key != key);
        self.history.insert(
            0,
            Recall {
                id,
                query: query.to_owned(),
                key,
            },
        );
        self.history.truncate(HISTORY_LIMIT);
    }

    pub fn set_alias(&mut self, id: &str, text: &str) -> Result<(), &'static str> {
        if text.trim().len() > 128 || text.chars().any(char::is_control) {
            return Err("Use a single line of up to 128 bytes");
        }
        let alias = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if alias.is_empty() {
            self.aliases.remove(id);
            return Ok(());
        }
        let key = crate::catalog::query_key(&alias);
        if self
            .aliases
            .iter()
            .any(|(other, text)| other != id && crate::catalog::query_key(text) == key)
        {
            return Err("Another application already uses this alias");
        }
        self.aliases.insert(id.to_owned(), alias);
        Ok(())
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.usage.clear();
    }

    pub fn load() -> Result<Self> {
        Self::read(&state_path()?)
    }

    fn read(path: &Path) -> Result<Self> {
        let bytes = match fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result.with_context(|| format!("Read {}", path.display()))?,
        };
        let mut state: Self =
            serde_json::from_slice(&bytes).with_context(|| format!("Parse {}", path.display()))?;
        state.history.truncate(HISTORY_LIMIT);
        for item in &mut state.history {
            item.key = crate::catalog::query_key(&item.query);
        }
        Ok(state)
    }

    fn save(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .context("Search state has no parent directory")?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(file.as_file_mut(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

pub(crate) fn state_path() -> Result<PathBuf> {
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/state")))
        .context("Neither XDG_STATE_HOME nor HOME is set")?;
    Ok(root.join("klauncher/search.json"))
}

/// Serialize writes off the UI thread. Closing the queue drains the final snapshot
/// before releasing the single-instance lock, including on update and restart.
pub struct Writer {
    pub queue: async_channel::Sender<SearchState>,
    worker: thread::JoinHandle<()>,
}

impl Writer {
    pub fn start(status: async_channel::Sender<Option<String>>) -> Self {
        let (queue, receiver) = async_channel::bounded::<SearchState>(1);
        let worker = thread::spawn(move || {
            while let Ok(state) = receiver.recv_blocking() {
                let error = state_path()
                    .and_then(|path| state.save(&path))
                    .err()
                    .map(|err| {
                        log::warn!("Saving search data: {err:#}");
                        format!("Could not save search data: {err}")
                    });
                let _ = status.force_send(error);
            }
        });
        Self { queue, worker }
    }

    pub fn finish(self) {
        self.queue.close();
        if self.worker.join().is_err() {
            log::error!("Search data writer stopped unexpectedly");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn recall_is_bounded_distinct_and_latest_first() {
        let mut state = SearchState::default();
        for i in 0..=HISTORY_LIMIT {
            state.record("App".into(), &format!("query {i}"), i as u64);
        }
        state.record("Other".into(), "  Query  7 ", 123);
        state.record("Other".into(), " ", 124);
        state.record("Other".into(), &"x".repeat(MAX_QUERY_BYTES + 1), 125);
        assert_eq!(state.history.len(), HISTORY_LIMIT);
        assert_eq!(state.history[0].id, "Other");
        assert_eq!(state.history[0].query, "Query  7");
        assert_eq!(state.history.last().unwrap().query, "query 1");
        assert_eq!(state.usage["Other"].count, 3);
        assert_eq!(state.usage["Other"].last_used, 125);
    }

    #[test]
    fn aliases_are_unique_after_normalization_and_can_be_removed() {
        let mut state = SearchState::default();
        state.set_alias("App", "  Café   mode  ").unwrap();
        assert_eq!(state.aliases["App"], "Café mode");
        assert!(state.set_alias("Other", "CAFE MODE").is_err());
        assert!(state.set_alias("Other", "two\nlines").is_err());
        state.set_alias("App", " ").unwrap();
        state.set_alias("Other", "cafe mode").unwrap();
        assert!(!state.aliases.contains_key("App"));
    }

    #[test]
    fn private_round_trip_and_clear_preserve_preferences() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("private/search.json");
        let mut state = SearchState::read(&path).unwrap();
        state.sensitivity = Sensitivity::Broad;
        state.excluded.insert("Hidden".into());
        state.aliases.insert("App".into(), "A".into());
        state.favorites.insert("App".into());
        state.preferred_profiles.insert(
            "helium.desktop".into(),
            crate::profiles::Profile {
                id: "Profile 1".into(),
                name: "Work".into(),
            },
        );
        state.record("App".into(), "Café", 3);
        state.save(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        let mut loaded = SearchState::read(&path).unwrap();
        assert_eq!(loaded.history[0].key, "cafe");
        assert_eq!(loaded.usage["App"].count, 1);
        loaded.clear_history();
        loaded.save(&path).unwrap();
        let loaded = SearchState::read(&path).unwrap();
        assert!(loaded.history.is_empty() && loaded.usage.is_empty());
        assert_eq!(loaded.sensitivity, Sensitivity::Broad);
        assert!(loaded.favorites.contains("App"));
        assert!(loaded.excluded.contains("Hidden"));
        assert_eq!(loaded.aliases["App"], "A");
        assert_eq!(loaded.preferred_profiles, state.preferred_profiles);
        fs::write(&path, "broken").unwrap();
        assert!(SearchState::read(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}
