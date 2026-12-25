//! Local clipboard history. Only the worker owns the vault, parses offers and
//! changes the history. Views receive immutable snapshots with stable IDs.
mod capture;
pub mod extension;
mod store;
mod wayland;
mod x11;

use crate::search_state::now;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const TEXT_LIMIT: usize = 1024 * 1024;
pub const IMAGE_LIMIT: usize = 10 * TEXT_LIMIT;
const BUDGET: usize = 100 * TEXT_LIMIT;
const MAX_ITEMS: usize = 500;
const WEEK: u64 = 7 * 86400;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Link,
    Email,
    Color,
    Image,
    Files,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::Link,
        Self::Email,
        Self::Color,
        Self::Image,
        Self::Files,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Link => "Link",
            Self::Email => "Email",
            Self::Color => "Color",
            Self::Image => "Image",
            Self::Files => "Files",
        }
    }
    pub fn plain(self) -> bool {
        !matches!(self, Self::Image | Self::Files)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub recognized: String,
    pub source: Option<String>,
    pub copied: u64,
    pub count: u64,
    pub pinned: bool,
    pub kind: Kind,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
    #[serde(skip)]
    pub index: String,
    #[serde(skip)]
    pub preview: Option<Arc<gpui::Image>>,
}

pub fn color(value: &str) -> Option<u32> {
    let hex = value.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok(),
        3 => u32::from_str_radix(&hex.chars().flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
        _ => None,
    }
}
fn classify(text: &str) -> Kind {
    let value = text.trim();
    if color(value).is_some() {
        return Kind::Color;
    }
    if value.len() <= 8192 && !value.contains(char::is_whitespace) {
        if let Ok(url) = url::Url::parse(value)
            && matches!(url.scheme(), "http" | "https")
            && url.has_host()
        {
            return Kind::Link;
        }
        if let Some((user, host)) = value.split_once('@')
            && !user.is_empty()
            && !host.contains('@')
            && host.contains('.')
            && !host.starts_with('.')
            && !host.ends_with('.')
        {
            return Kind::Email;
        }
    }
    Kind::Text
}

impl Entry {
    pub(crate) fn new(mime: &str, mut data: Vec<u8>, source: Option<String>) -> Option<Self> {
        let kind = if mime == "image/png" {
            if data.len() > IMAGE_LIMIT {
                return None;
            }
            Kind::Image
        } else {
            if data.len() > TEXT_LIMIT {
                return None;
            }
            while data.last() == Some(&0) {
                data.pop();
            }
            let text = std::str::from_utf8(&data).ok()?;
            if text.trim().is_empty() || text.contains('\0') {
                return None;
            }
            if mime == "text/uri-list" && text.lines().any(|s| s.starts_with("file://")) {
                Kind::Files
            } else {
                classify(text)
            }
        };
        let mut e = Self {
            id: 0,
            name: String::new(),
            recognized: String::new(),
            source,
            copied: now(),
            count: 1,
            pinned: false,
            kind,
            data,
            index: String::new(),
            preview: None,
        };
        e.prepare()?;
        Some(e)
    }
    pub fn rgb_text(&self) -> Option<String> {
        let c = self.swatch()?;
        Some(format!("rgb({}, {}, {})", c >> 16, c >> 8 & 255, c & 255))
    }
    pub fn swatch(&self) -> Option<u32> {
        if self.kind == Kind::Color {
            color(self.text())
        } else {
            None
        }
    }
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.data).unwrap_or_default()
    }
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if self.kind == Kind::Image {
            return format!(
                "Image ({} × {})",
                u32::from_be_bytes(self.data[16..20].try_into().unwrap()),
                u32::from_be_bytes(self.data[20..24].try_into().unwrap())
            );
        }
        self.text()
            .trim()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect()
    }
    fn reindex(&mut self) {
        self.index = format!(
            "{} {} {} {} {}",
            self.recognized,
            self.name,
            self.kind.label(),
            self.source.as_deref().unwrap_or_default(),
            if self.kind == Kind::Image {
                ""
            } else {
                self.text()
            }
        )
        .to_lowercase();
    }
    fn prepare(&mut self) -> Option<()> {
        if self.kind == Kind::Image {
            use image::{ImageFormat, ImageReader};
            let mut reader =
                ImageReader::with_format(std::io::Cursor::new(&self.data), ImageFormat::Png);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(16384);
            limits.max_image_height = Some(16384);
            limits.max_alloc = Some(96 * 1024 * 1024);
            reader.limits(limits);
            let image = reader.decode().ok()?;
            let mut small = std::io::Cursor::new(Vec::new());
            image
                .thumbnail(640, 360)
                .write_to(&mut small, ImageFormat::Png)
                .ok()?;
            self.preview = Some(Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                small.into_inner(),
            )));
        }
        self.reindex();
        Some(())
    }
}

#[derive(Clone, Default)]
pub struct State {
    pub items: Vec<Arc<Entry>>,
    pub enabled: bool,
    pub paused: bool,
    pub backend: String,
    pub extension: Option<extension::Stage>,
    pub warning: Option<&'static str>,
    pub memory: bool,
}

impl State {
    fn trim(&mut self, time: u64) {
        let mut bytes = 0;
        let mut count = 0;
        self.items.sort_by_key(|e| !e.pinned);
        self.items.retain(|e| {
            let size = e.data.len() + e.recognized.len();
            if (!e.pinned && time.saturating_sub(e.copied) >= WEEK)
                || count >= MAX_ITEMS
                || bytes + size > BUDGET
            {
                return false;
            }
            bytes += size;
            count += 1;
            true
        });
    }
    fn insert(&mut self, mut e: Entry, next: &mut u64) {
        if let Some(i) = self
            .items
            .iter()
            .position(|old| old.kind == e.kind && old.data == e.data)
        {
            let old = self.items.remove(i);
            e.id = old.id;
            e.count = old.count.saturating_add(1);
            e.name.clone_from(&old.name);
            e.recognized.clone_from(&old.recognized);
            e.pinned = old.pinned;
            e.reindex();
        } else {
            e.id = *next;
            *next += 1;
        }
        self.items.insert(0, Arc::new(e));
        self.trim(now());
    }
}

pub enum Command {
    Enable,
    Pause(bool),
    PauseFor(u64),
    Pin(u64),
    Delete(u64),
    Clear(Option<u64>),
    Rename(u64, String),
    Recognized(u64, String),
    Capture(String, Vec<u8>, Option<String>),
    Restoring(u64),
    Backend(String),
    Extension(extension::Request),
    Stop,
}
#[derive(Clone)]
struct Sink {
    active: Arc<AtomicBool>,
    send: mpsc::SyncSender<Command>,
}
impl Sink {
    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
    fn status(&self, msg: &str) {
        let _ = self.send.send(Command::Backend(msg.to_owned()));
    }
    fn capture(&self, mime: &str, bytes: Vec<u8>, source: Option<String>) {
        if self.active() {
            let _ = self
                .send
                .try_send(Command::Capture(mime.into(), bytes, source));
        }
    }
}
pub struct Service {
    pub send: mpsc::SyncSender<Command>,
    pub updates: async_channel::Receiver<State>,
    thread: thread::JoinHandle<()>,
}
impl Service {
    pub fn start() -> Self {
        let (send, rx) = mpsc::sync_channel(16);
        let sink = Sink {
            active: Arc::new(AtomicBool::new(false)),
            send: send.clone(),
        };
        let (tx, updates) = async_channel::bounded(1);
        let thread = thread::spawn(move || worker(rx, tx, sink));
        Self {
            send,
            updates,
            thread,
        }
    }
    pub fn finish(self) {
        let _ = self.send.send(Command::Stop);
        let _ = self.thread.join();
    }
}
fn worker(rx: mpsc::Receiver<Command>, tx: async_channel::Sender<State>, sink: Sink) {
    use Command::*;
    let mut state = State::default();
    let mut next = 1;
    let mut vault = None;
    let mut restoring = None;
    let mut until = 0;
    let mut initial = store::consent().map(|resume| {
        if resume > now() {
            until = resume;
            state.paused = true;
        }
        Enable
    });
    loop {
        let command = if let Some(command) = initial.take() {
            Ok(command)
        } else if state.paused && until != u64::MAX {
            let remaining = until.saturating_sub(now());
            if remaining == 0 {
                Ok(Pause(false))
            } else {
                rx.recv_timeout(Duration::from_secs(remaining.min(60)))
            }
        } else if state.items.is_empty() {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(Duration::from_secs(60))
        };
        let mut dirty = true;
        match command {
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Stop) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let len = state.items.len();
                state.trim(now());
                if len == state.items.len() {
                    continue;
                }
            }
            Ok(Enable) if !state.enabled => {
                if store::set_consent(until).is_err() {
                    state.warning = Some("Cannot save clipboard preferences");
                }
                state.enabled = true;
                if let Ok(store) = store::Vault::open()
                    && let Ok(entries) = store.load()
                {
                    let len = entries.len();
                    state.items = entries;
                    state.trim(now());
                    state
                        .items
                        .retain_mut(|e| Arc::make_mut(e).prepare().is_some());
                    next = state.items.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                    dirty = len != state.items.len();
                    vault = Some(store);
                }
                state.memory = vault.is_none();
                sink.active.store(!state.paused, Ordering::Release);
                state.backend = "Connecting…".into();
                let sink = sink.clone();
                thread::spawn(move || capture::run(sink));
            }
            Ok(Extension(request)) if state.enabled => {
                let stage = extension::run(request);
                state.extension = Some(stage);
                state.backend = stage.status().into();
                dirty = false;
            }
            Ok(Backend(s)) => {
                if s == "GNOME" {
                    state.extension = Some(extension::Stage::Active);
                } else {
                    state.extension = None;
                }
                if state.backend == s {
                    continue;
                }
                state.backend = s;
                dirty = false;
            }
            Ok(command @ (Pause(_) | PauseFor(_))) if state.enabled => {
                until = match command {
                    Pause(true) => u64::MAX,
                    PauseFor(seconds) => now().saturating_add(seconds),
                    _ => 0,
                };
                state.paused = until > 0;
                sink.active.store(!state.paused, Ordering::Release);
                state.warning = store::set_consent(until)
                    .err()
                    .map(|_| "Cannot save clipboard preferences");
                dirty = false;
            }
            Ok(Capture(mime, data, source)) if sink.active() => {
                if let Some((id, until)) = restoring.take()
                    && Instant::now() < until
                    && state.items.iter().any(|e| e.id == id && e.data == data)
                {
                    continue;
                }
                let Some(e) = Entry::new(&mime, data, source) else {
                    continue;
                };
                state.insert(e, &mut next);
            }
            Ok(Restoring(id)) => {
                restoring = Some((id, Instant::now() + Duration::from_secs(2)));
                continue;
            }
            Ok(Delete(id)) => state.items.retain(|e| e.id != id),
            Ok(Clear(seconds)) => state
                .items
                .retain(|e| seconds.is_some_and(|s| now().saturating_sub(e.copied) > s)),
            Ok(Pin(id)) => {
                if let Some(e) = state.items.iter_mut().find(|e| e.id == id) {
                    Arc::make_mut(e).pinned = !e.pinned
                }
                state
                    .items
                    .sort_by_key(|e| (!e.pinned, std::cmp::Reverse(e.copied)));
            }
            Ok(Recognized(id, text)) => {
                if let Some(e) = state
                    .items
                    .iter_mut()
                    .find(|e| e.id == id && e.kind == Kind::Image)
                {
                    let e = Arc::make_mut(e);
                    e.recognized = text;
                    e.reindex();
                    state.trim(now());
                } else {
                    continue;
                }
            }
            Ok(Rename(id, name)) => {
                if let Some(e) = state.items.iter_mut().find(|e| e.id == id) {
                    let e = Arc::make_mut(e);
                    e.name = name.trim().chars().take(128).collect();
                    e.reindex();
                }
            }
            _ => continue,
        }
        if dirty
            && let Some(v) = &vault
            && v.save(&state.items).is_err()
        {
            state.warning = Some("Could not save clipboard changes")
        }
        let _ = tx.force_send(state.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clip(text: &str) -> Entry {
        Entry::new("text/plain", text.as_bytes().to_vec(), None).unwrap()
    }
    #[test]
    fn classifies_without_rewriting_content() {
        for (s, kind) in [
            ("  #f80\n", Kind::Color),
            ("https://example.org/ø", Kind::Link),
            ("user@example.org", Kind::Email),
            ("a@b", Kind::Text),
            (" #12z", Kind::Text),
            ("first\nsecond", Kind::Text),
        ] {
            let e = clip(s);
            assert_eq!(e.kind, kind);
            assert_eq!(e.text(), s);
        }
        assert_eq!(color("#f80"), Some(0xff8800));
        let files = b"file:///tmp/one\r\nfile:///tmp/two\r\n";
        let e = Entry::new("text/uri-list", files.to_vec(), None).unwrap();
        assert_eq!(e.kind, Kind::Files);
        assert_eq!(e.data, files);
    }
    #[test]
    fn rejects_empty_corrupt_and_oversized_offers() {
        for data in [
            vec![],
            vec![0xff],
            b"\t  \n".to_vec(),
            b"abc\0def".to_vec(),
            vec![b'a'; TEXT_LIMIT + 1],
        ] {
            assert!(Entry::new("text/plain", data, None).is_none());
        }
        assert!(Entry::new("image/png", b"not a png".to_vec(), None).is_none());
    }
    #[test]
    fn duplicate_preserves_pin_name_and_identity() {
        let mut state = State::default();
        let mut next = 1;
        let mut first = clip("Hello 世界");
        first.name = "Demo".into();
        first.pinned = true;
        state.insert(first, &mut next);
        state.insert(clip("unrelated"), &mut next);
        state.insert(clip("Hello 世界"), &mut next);
        assert_eq!(state.items.len(), 2);
        let e = &state.items[0];
        assert!(e.pinned);
        assert_eq!(e.count, 2);
        assert_eq!(e.id, 1);
        assert!(e.index.contains("demo") && e.index.contains("世界"));
    }
    #[test]
    fn retention_preserves_pins_and_bounds_item_count() {
        let mut state = State::default();
        let mut first = clip("pin");
        first.pinned = true;
        first.copied = 0;
        state.items.push(Arc::new(first));
        let mut old = clip("expired");
        old.copied = 1;
        state.items.push(Arc::new(old));
        state.trim(WEEK + 1);
        assert_eq!(state.items.len(), 1);
        for i in 0..MAX_ITEMS {
            state.items.push(Arc::new(clip(&i.to_string())));
        }
        state.trim(now());
        assert_eq!(state.items.len(), MAX_ITEMS);
        assert!(state.items[0].pinned);
    }
}
