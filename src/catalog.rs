use crate::scope;
use crate::search_state::{self, SearchState, Sensitivity};
use futures_util::FutureExt;
use gio::prelude::*;
use nucleo_matcher::{Matcher, Utf32Str};
use serde::Serialize;
use std::ops::Range;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Serialize)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub description: String,
    pub generic_name: String,
    pub keywords: Vec<String>,
    pub executable: String,
    pub desktop_file: PathBuf,
    pub icon: Option<String>,
}

pub const CLIPBOARD_ID: &str = "klauncher:clipboard";
pub struct Snapshot {
    pub apps: Vec<Application>,
    pub icons: Vec<Option<PathBuf>>,
    entries: Vec<Entry>,
    matcher: Matcher,
}

pub fn watch() -> async_channel::Receiver<Snapshot> {
    let (updates, receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        // GIO delivers monitor signals on the registering thread's GLib context.
        gio::glib::MainContext::new().block_on(async move {
            let monitor = gio::AppInfoMonitor::get();
            let (changed, changes) = async_channel::bounded(1);
            monitor.connect_changed(move |_| {
                let _ = changed.try_send(());
            });
            loop {
                // Enumerating again also re-arms GIO's change notification.
                let apps = discover();
                let icons = resolve_icons(&apps);
                if updates.send(Snapshot::new(apps, icons)).await.is_err() {
                    break;
                }
                futures_util::select! {
                    _ = changes.recv().fuse() => {},
                    _ = updates.closed().fuse() => break,
                }
                // Batch related desktop file writes from a package installation.
                gio::glib::timeout_future(std::time::Duration::from_millis(75)).await;
                let _ = changes.try_recv();
            }
        });
    });
    receiver
}

pub fn discover() -> Vec<Application> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for info in gio::AppInfo::all() {
        if !info.should_show() {
            continue;
        }
        let Some(id) = info.id().map(|id| id.to_string()) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(desktop) = info.clone().downcast::<gio::DesktopAppInfo>() else {
            continue;
        };
        let Some(desktop_file) = desktop.filename() else {
            continue;
        };
        apps.push(Application {
            id,
            name: info.display_name().to_string(),
            generic_name: desktop
                .generic_name()
                .map(|name| name.to_string())
                .unwrap_or_default(),
            keywords: desktop
                .keywords()
                .into_iter()
                .map(|kw| kw.to_string())
                .collect(),
            description: info
                .description()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            executable: info.executable().to_string_lossy().into_owned(),
            desktop_file,
            icon: info
                .icon()
                .and_then(|icon| gio::prelude::IconExt::to_string(&icon))
                .map(|s| s.to_string()),
        });
    }
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps
}

/// Starts an application through GIO, which interprets `Exec` field codes, quoting,
/// `Terminal=true` and D-Bus activation. The new process inherits the launcher's
/// standard streams, so no pipe is left waiting for the application to exit.
/// `scope` keeps the process out of the launcher's cgroup.
pub fn launch(app: &Application, profile: Option<&str>) -> anyhow::Result<()> {
    if let Some(key) = profile {
        let info = crate::profiles::launch_info(&app.id, &app.desktop_file, key)?;
        return scope::launch(&info, &app.id);
    }
    // GIO refuses to load an entry whose desktop file or program has gone away.
    let info = gio::DesktopAppInfo::from_filename(&app.desktop_file).ok_or_else(|| {
        anyhow::anyhow!(
            "{} can no longer be opened: its desktop entry or program is missing",
            app.name
        )
    })?;
    scope::launch(&info, &app.id)
}

/// The index is built once per GIO snapshot. Each normalized character points
/// back to a whole grapheme in the original label for GPUI's UTF-8 highlights.
struct IndexedText {
    chars: Vec<char>,
    spans: Vec<Range<usize>>,
    starts: Vec<bool>,
    initials: Vec<u32>,
}

fn fold(text: &str) -> impl Iterator<Item = char> + '_ {
    text.nfc()
        .map(|ch| {
            // Decompose Latin accents without dropping meaningful marks in other scripts.
            match ch {
                'ø' | 'Ø' => 'o',
                'ł' | 'Ł' => 'l',
                'đ' | 'Đ' => 'd',
                '\u{00c0}'..='\u{024f}' | '\u{1e00}'..='\u{1eff}' => ch.nfd().next().unwrap_or(ch),
                _ => ch,
            }
        })
        .map(nucleo_matcher::chars::to_lower_case)
}

pub fn query_key(query: &str) -> String {
    query
        .split_whitespace()
        .map(|term| fold(term).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

const PREFIX_SCORE: i64 = 800;

impl IndexedText {
    fn new(label: &str) -> Self {
        let mut result = Self {
            chars: Vec::new(),
            spans: Vec::new(),
            starts: Vec::new(),
            initials: Vec::new(),
        };
        let mut previous = ' ';
        for (offset, grapheme) in label.grapheme_indices(true) {
            let first = grapheme.chars().next().unwrap();
            let start =
                !previous.is_alphanumeric() || (previous.is_lowercase() && first.is_uppercase());
            if start && first.is_alphanumeric() {
                result.initials.push(result.chars.len() as u32);
            }
            for (i, ch) in fold(grapheme).enumerate() {
                result.chars.push(ch);
                result.spans.push(offset..offset + grapheme.len());
                result.starts.push(start && i == 0);
            }
            previous = first;
        }
        result
    }

    fn highlights(&self, mut positions: Vec<u32>) -> Vec<Range<usize>> {
        positions.sort_unstable();
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for position in positions {
            let span = &self.spans[position as usize];
            if let Some(last) = ranges.last_mut()
                && last.end >= span.start
            {
                last.end = last.end.max(span.end);
            } else {
                ranges.push(span.clone());
            }
        }
        ranges
    }

    fn match_term(
        &self,
        term: &[char],
        matcher: &mut Matcher,
        sensitivity: Sensitivity,
        metadata: bool,
    ) -> Option<(i64, Vec<u32>)> {
        // A fuzzy alignment can skip a literal match (the first f in Firefox
        // can score better for "fox"). Always prefer a contiguous occurrence.
        let mut literal = None;
        for (i, chunk) in self.chars.windows(term.len()).enumerate() {
            if chunk == term {
                if self.starts[i] {
                    literal = Some(i);
                    break;
                }
                literal.get_or_insert(i);
            }
        }
        if let Some(start) = literal {
            let score = if start == 0 {
                PREFIX_SCORE
            } else if self.starts[start] {
                700
            } else {
                550
            };
            let positions = (start..start + term.len()).map(|i| i as u32).collect();
            return Some((score, positions));
        }
        if metadata && sensitivity != Sensitivity::Broad {
            return None;
        }
        // Fuzzy scoring can prefer nearby letters inside the first word.
        // Check initials separately so "term" finds Text Editor Runtime Manager.
        if term.len() <= self.initials.len() {
            let mut positions = Vec::new();
            for &i in &self.initials {
                if self.chars[i as usize] == term[positions.len()] {
                    positions.push(i);
                    if positions.len() == term.len() {
                        let gaps = (i - positions[0]) as usize + 1 - term.len();
                        return Some((640 - gaps.min(80) as i64, positions));
                    }
                }
            }
        }
        if sensitivity == Sensitivity::Strict {
            return None;
        }
        // Nucleo uses a u16 score. Keep exceptionally long pasted terms on
        // the literal path, even if a desktop file has an equally long label.
        if term.len() > 1024 {
            return None;
        }
        let mut positions = Vec::new();
        if let Some(score) = matcher.fuzzy_indices(
            Utf32Str::Unicode(&self.chars),
            Utf32Str::Unicode(term),
            &mut positions,
        ) {
            // Nucleo rewards consecutive characters and penalizes gaps. Normalize
            // by term length so a long term can't overwhelm the other terms.
            return Some((360 + 4 * i64::from(score) / term.len() as i64, positions));
        }
        if metadata {
            return None;
        }
        let min = if sensitivity == Sensitivity::Broad {
            3
        } else {
            4
        };
        // Version numbers such as 2025 and 2026 are distinct, even one edit apart.
        if !(min..=64).contains(&term.len())
            || !term.iter().all(|c| c.is_alphanumeric())
            || !term.iter().any(|c| c.is_alphabetic())
        {
            return None;
        }
        // Only correct whole words. A short fragment in an unrelated app's
        // description should never trigger a spelling correction.
        let mut start = 0;
        for word in self.chars.split(|ch| !ch.is_alphanumeric()) {
            if let Some(skip) = single_edit(term, word) {
                let positions = (0..word.len())
                    .filter(|&i| Some(i) != skip)
                    .map(|i| (start + i) as u32)
                    .collect();
                return Some((if start == 0 { 350 } else { 320 }, positions));
            }
            start += word.len() + 1;
        }
        None
    }
}

/// One substitution, insertion, deletion or adjacent transposition. On a
/// match, return the position of an unmatched candidate character, if any.
fn single_edit(term: &[char], word: &[char]) -> Option<Option<usize>> {
    if term.len().abs_diff(word.len()) > 1 {
        return None;
    }
    let i = term.iter().zip(word).take_while(|(a, b)| a == b).count();
    match term.len().cmp(&word.len()) {
        std::cmp::Ordering::Greater => (term[i + 1..] == word[i..]).then_some(None),
        std::cmp::Ordering::Less => (term[i..] == word[i + 1..]).then_some(Some(i)),
        _ if i == term.len() => Some(None),
        _ if term[i + 1..] == word[i + 1..] => Some(Some(i)),
        _ => (i + 1 < term.len()
            && term[i] == word[i + 1]
            && term[i + 1] == word[i]
            && term[i + 2..] == word[i + 2..])
            .then_some(None),
    }
}

struct Field {
    label: String,
    index: IndexedText,
}

impl Field {
    fn new(label: &str) -> Self {
        Self {
            label: label.to_owned(),
            index: IndexedText::new(label),
        }
    }
}

enum Metadata {
    Keyword,
    Executable,
    Description,
}

impl Metadata {
    fn weight(&self, score: i64) -> i64 {
        // A desktop keyword or generic name such as "terminal" is better
        // evidence than a loose alignment buried in an unrelated title.
        match self {
            Self::Keyword => score * 2 / 3,
            Self::Executable => score / 2,
            Self::Description => score / 4,
        }
    }
}

struct Entry {
    name: IndexedText,
    alias: Option<Field>,
    metadata: Vec<(Metadata, Field)>,
}

impl Entry {
    fn new(app: &Application) -> Self {
        let metadata = std::iter::once(&app.generic_name)
            .chain(&app.keywords)
            .map(|label| (Metadata::Keyword, label))
            .chain([
                (Metadata::Executable, &app.executable),
                (Metadata::Description, &app.description),
            ])
            .filter(|(_, label)| !label.is_empty())
            .map(|(kind, label)| (kind, Field::new(label)))
            .collect();
        Self {
            name: IndexedText::new(&app.name),
            alias: None,
            metadata,
        }
    }

    fn candidate(
        &self,
        terms: &[&[char]],
        matcher: &mut Matcher,
        sensitivity: Sensitivity,
    ) -> Option<(i64, Vec<Range<usize>>, Option<Detail>)> {
        let mut total = 0;
        let mut title = Vec::new();
        let mut secondary: Vec<(&Field, Vec<u32>)> = Vec::new();
        for term in terms {
            let mut best = self
                .name
                .match_term(term, matcher, sensitivity, false)
                .map(|(score, positions)| (score, None, positions));
            if let Some(field) = &self.alias
                && let Some((score, positions)) =
                    field.index.match_term(term, matcher, sensitivity, false)
                && best.as_ref().is_none_or(|(current, ..)| score > *current)
            {
                best = Some((score, Some(field), positions));
            }
            for (kind, field) in &self.metadata {
                // Skip fields whose best possible match can't improve the result.
                if best
                    .as_ref()
                    .is_some_and(|(current, ..)| *current >= kind.weight(PREFIX_SCORE))
                {
                    continue;
                }
                if let Some((score, positions)) =
                    field.index.match_term(term, matcher, sensitivity, true)
                    && best
                        .as_ref()
                        .is_none_or(|(current, ..)| kind.weight(score) > *current)
                {
                    best = Some((kind.weight(score), Some(field), positions));
                }
            }
            let (score, field, positions) = best?;
            total += score;
            let Some(field) = field else {
                title.extend(positions);
                continue;
            };
            if let Some((_, indices)) = secondary.iter_mut().find(|(f, _)| f.label == field.label) {
                indices.extend(positions);
            } else {
                secondary.push((field, positions));
            }
        }
        let detail = (!secondary.is_empty()).then(|| Detail::from_matches(secondary));
        Some((
            total / terms.len() as i64,
            self.name.highlights(title),
            detail,
        ))
    }
}

#[derive(Debug)]
pub struct Detail {
    pub label: String,
    pub highlights: Vec<Range<usize>>,
}

impl Detail {
    fn from_matches(matches: Vec<(&Field, Vec<u32>)>) -> Self {
        let mut label = String::new();
        let mut highlights = Vec::new();
        for (field, positions) in matches {
            if !label.is_empty() {
                label.push_str(" · ");
            }
            // Leave some context but keep late description hits in view.
            let first = positions.iter().min().copied().unwrap_or_default() as usize;
            let context = first.saturating_sub(12);
            let offset = if context == 0 {
                0
            } else {
                (context..=first)
                    .find(|&i| field.index.starts[i])
                    .unwrap_or(context)
            };
            let start = field.index.spans[offset].start;
            if start > 0 {
                label.push('…');
            }
            let base = label.len();
            label.push_str(&field.label[start..]);
            for span in field.index.highlights(positions) {
                highlights.push((base + span.start - start)..(base + span.end - start));
            }
        }
        Self { label, highlights }
    }
}

#[derive(Debug)]
pub struct Hit {
    pub index: usize,
    pub highlights: Vec<Range<usize>>,
    pub detail: Option<Detail>,
    pub suggested: bool,
}

impl Snapshot {
    pub fn add_commands(&mut self) {
        let command = Application {
            id: CLIPBOARD_ID.into(),
            name: "Clipboard History".into(),
            description: "Find copied text, images and files".into(),
            generic_name: "Clipboard".into(),
            keywords: vec!["paste".into(), "clips".into()],
            executable: String::new(),
            desktop_file: PathBuf::new(),
            icon: None,
        };
        self.entries.push(Entry::new(&command));
        self.apps.push(command);
        self.icons.push(None);
    }

    fn new(apps: Vec<Application>, icons: Vec<Option<PathBuf>>) -> Self {
        let entries = apps.iter().map(Entry::new).collect();
        let mut config = nucleo_matcher::Config::DEFAULT;
        config.ignore_case = false;
        config.normalize = false;
        Self {
            apps,
            icons,
            entries,
            matcher: Matcher::new(config),
        }
    }

    pub fn list() -> Self {
        Self::new(discover(), Vec::new())
    }

    pub fn apply_aliases(&mut self, state: &SearchState) {
        for (app, entry) in self.apps.iter().zip(&mut self.entries) {
            entry.alias = state.aliases.get(&app.id).map(|label| Field::new(label));
        }
    }

    pub fn search(&mut self, query: &str, state: &SearchState) -> Vec<Hit> {
        self.search_at(query, state, search_state::now())
    }

    fn search_at(&mut self, query: &str, state: &SearchState, now: u64) -> Vec<Hit> {
        let key = query_key(query);
        let full: Vec<_> = key.chars().collect();
        // Repeated words need only one match. Borrow from the normalized
        // query and avoid rescoring the same term for every app on a paste.
        let mut seen = HashSet::new();
        let terms: Vec<_> = full
            .split(|ch| *ch == ' ')
            .filter(|term| !term.is_empty() && seen.insert(*term))
            .collect();
        let recall = state
            .history
            .iter()
            .filter(|item| !state.excluded.contains(&item.id))
            .find(|item| item.key == key)
            .or_else(|| {
                state.history.iter().find(|item| {
                    !key.is_empty()
                        && item.key.starts_with(&key)
                        && !state.excluded.contains(&item.id)
                })
            });
        let mut ranked = Vec::new();
        for (index, (app, entry)) in self.apps.iter().zip(&self.entries).enumerate() {
            if state.excluded.contains(&app.id) {
                continue;
            }
            let favorite = state.favorites.contains(&app.id);
            if app.id == CLIPBOARD_ID && terms.is_empty() && !favorite {
                continue;
            }
            let usage = state.usage.get(&app.id);
            // Frequency grows logarithmically and recency halves after one day.
            // Cap both so learned popularity cannot displace an exact name.
            let activity = usage.map_or(0, |usage| {
                let days = now.saturating_sub(usage.last_used) / 86_400;
                let recent = 60 / (1 + days);
                let frequency = usage.count.saturating_add(1).ilog2().min(10) * 10;
                recent as i64 + i64::from(frequency)
            });
            let mut hit = Hit {
                index,
                highlights: Vec::new(),
                detail: None,
                suggested: false,
            };
            let score = if terms.is_empty() {
                activity + if favorite { 500 } else { 0 }
            } else {
                let Some((quality, highlights, detail)) =
                    entry.candidate(&terms, &mut self.matcher, state.sensitivity)
                else {
                    continue;
                };
                hit.highlights = highlights;
                hit.detail = detail;
                // Explicit shortcuts and complete names always beat learned results.
                let boost = if entry
                    .alias
                    .as_ref()
                    .is_some_and(|alias| alias.index.chars == full)
                {
                    3000
                } else if entry.name.chars == full {
                    2000
                } else if let Some(item) = recall.filter(|item| item.id == app.id) {
                    if item.key == key { 1000 } else { 120 }
                } else {
                    0
                };
                quality + boost + activity + if favorite { 45 } else { 0 }
            };
            ranked.push((score, usage.map_or(0, |u| u.last_used), hit));
        }
        ranked.sort_by_key(|(score, last, hit)| (std::cmp::Reverse((*score, *last)), hit.index));
        if terms.is_empty() {
            let mut suggestions = 0;
            for (_, _, hit) in &mut ranked {
                let id = &self.apps[hit.index].id;
                if !state.favorites.contains(id) && state.usage.contains_key(id) && suggestions < 5
                {
                    hit.suggested = true;
                    suggestions += 1;
                }
            }
        }
        ranked.into_iter().map(|(_, _, hit)| hit).collect()
    }
}

fn resolve_icons(apps: &[Application]) -> Vec<Option<PathBuf>> {
    // Keep both hits and misses local to this scan so installed icons can change.
    let mut cache = HashMap::new();
    let mut dirs = None;
    apps.iter()
        .map(|app| {
            let icon = app.icon.as_deref()?;
            cache
                .entry(icon)
                .or_insert_with(|| {
                    let path = PathBuf::from(icon);
                    if path.is_absolute() && path.is_file() {
                        return Some(path);
                    }
                    resolve_icon(icon, dirs.get_or_insert_with(icon_dirs))
                })
                .clone()
        })
        .collect()
}

fn icon_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share/icons"));
    }
    roots.extend(
        [
            "/usr/share/icons",
            "/usr/local/share/icons",
            "/var/lib/flatpak/exports/share/icons",
        ]
        .map(PathBuf::from),
    );
    let mut dirs = Vec::new();
    for root in roots {
        for theme in ["hicolor", "Yaru", "Adwaita"] {
            for size in ["48x48", "scalable", "64x64", "128x128", "256x256"] {
                let dir = root.join(theme).join(size).join("apps");
                if dir.is_dir() {
                    dirs.push(dir);
                }
            }
        }
    }
    dirs
}

fn resolve_icon(icon: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for name in icon.split_whitespace() {
        let files = [format!("{name}.png"), format!("{name}.svg")];
        for dir in dirs {
            for file in &files {
                let path = dir.join(file);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        let path = PathBuf::from("/usr/share/pixmaps").join(format!("{name}.png"));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(name: &str, description: &str) -> Application {
        Application {
            id: name.into(),
            name: name.into(),
            description: description.into(),
            keywords: vec![],
            generic_name: String::new(),
            executable: name.to_lowercase(),
            desktop_file: PathBuf::new(),
            icon: None,
        }
    }
    fn search(apps: &[Application], query: &str) -> Vec<usize> {
        Snapshot::new(apps.to_vec(), vec![])
            .search(query, &SearchState::default())
            .into_iter()
            .map(|h| h.index)
            .collect()
    }
    #[test]
    fn catalog_tracks_install_and_removal() {
        // GIO caches XDG paths process-wide. Give this test a private desktop.
        let Ok(root) = std::env::var("KLAUNCHER_TEST_CATALOG_DIR") else {
            let root =
                std::env::temp_dir().join(format!("klauncher-catalog-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            std::fs::create_dir(root.join("applications")).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "catalog::tests::catalog_tracks_install_and_removal",
                ])
                .env("KLAUNCHER_TEST_CATALOG_DIR", &root)
                .env("XDG_DATA_HOME", &root)
                .env("XDG_DATA_DIRS", root.join("empty"))
                .status()
                .unwrap();
            std::fs::remove_dir_all(root).unwrap();
            assert!(status.success());
            return;
        };
        let updates = watch();
        let expect_count = |count| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Ok(mut snapshot) = updates.try_recv()
                    && snapshot.apps.len() == count
                {
                    assert_eq!(snapshot.icons.len(), count);
                    if count == 1 {
                        let hits = snapshot.search("art draw", &SearchState::default());
                        assert_eq!(hits.len(), 1);
                    }
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "expected {count} apps"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        expect_count(0);
        let file = PathBuf::from(root).join("applications/fixture.desktop");
        std::fs::write(
            &file,
            "[Desktop Entry]\nType=Application\nName=Fixture\nGenericName=Drawing\nKeywords=art;vector;\nExec=/bin/true\n",
        )
        .unwrap();
        expect_count(1);
        std::fs::remove_file(file).unwrap();
        expect_count(0);
    }

    #[test]
    fn exact_and_prefix_names_rank_above_description_matches() {
        let apps = vec![
            app("Other", "A terminal emulator"),
            app("Terminal Tools", ""),
            app("Terminal", ""),
        ];
        assert_eq!(search(&apps, "terminal"), vec![2, 1, 0]);
    }
    #[test]
    fn every_term_must_match_and_blank_query_preserves_order() {
        let apps = vec![app("Visual Studio Code", "Editor"), app("Studio", "Audio")];
        assert_eq!(search(&apps, "studio editor"), vec![0]);
        assert!(search(&apps, "studio missing").is_empty());
        assert_eq!(search(&apps, "  "), vec![0, 1]);
    }
    #[test]
    fn unicode_subsequence_does_not_split_utf8() {
        let apps = [app("Café 文書", "")];
        assert_eq!(search(&apps, "é文"), vec![0]);
        assert!(search(&apps, "文é").is_empty());
    }
    #[test]
    fn initials_and_compact_matches_beat_loose_letters_and_metadata() {
        let apps = [
            app("Other", "vsc"),
            app("Vaaaaaaaaaaaasc", ""),
            app("Vasco", ""),
            app("Visual Studio Code", ""),
        ];
        assert_eq!(search(&apps, "vsc"), vec![3, 2, 1, 0]);
        let mut catalog = Snapshot::new(apps.to_vec(), vec![]);
        let hits = catalog.search("VSC", &SearchState::default());
        assert_eq!(hits[0].highlights, [0..1, 7..8, 14..15]);
        assert!(matches!(&hits[3].detail, Some(detail) if detail.label == "vsc"));
    }

    #[test]
    fn highlights_merge_overlaps_and_keep_graphemes_whole() {
        let name = "Cafe\u{301} 文書 👩‍💻";
        let mut catalog = Snapshot::new(vec![app(name, "")], vec![]);
        let hits = catalog.search("文 CAFÉ cafe 👩", &SearchState::default());
        let parts: Vec<_> = hits[0]
            .highlights
            .iter()
            .map(|r| &name[r.clone()])
            .collect();
        assert_eq!(parts, ["Cafe\u{301}", "文", "👩‍💻"]);
        assert_eq!(query_key("  RÉSUMÉ   ÜBER "), "resume uber");
        assert_eq!(query_key("Łódź"), "lodz");
        assert_eq!(query_key("İstanbul"), "istanbul");
        assert_ne!(query_key("का"), query_key("क"));
    }

    #[test]
    fn sensitivity_controls_typos_and_fuzzy_metadata() {
        let mut catalog = Snapshot::new(vec![app("Firefox", "Browser"), app("Cat", "")], vec![]);
        let mut state = SearchState::default();
        for query in ["ffx", "firfeox", "fireffox", "firefix", "firefx"] {
            assert_eq!(catalog.search(query, &state).len(), 1, "{query}");
        }
        assert!(catalog.search("firxyox", &state).is_empty());
        assert!(catalog.search("brws", &state).is_empty());
        state.sensitivity = Sensitivity::Strict;
        assert!(catalog.search("ffx", &state).is_empty());
        assert!(catalog.search("firfeox", &state).is_empty());
        assert_eq!(catalog.search("fox", &state).len(), 1);
        assert!(catalog.search("cta", &state).is_empty());
        state.sensitivity = Sensitivity::Broad;
        assert_eq!(catalog.search("cta", &state)[0].index, 1);
        assert_eq!(catalog.search("brws", &state).len(), 1);
        assert!(catalog.search("firxyox", &state).is_empty());
    }

    #[test]
    fn numeric_versions_are_not_spelling_errors() {
        let apps = [app("Studio 2025", ""), app("Studio 2026", "")];
        assert_eq!(search(&apps, "studio 2026"), [1]);
        assert_eq!(search(&apps, "2025 2025"), [0]);
        assert!(search(&apps, "2024").is_empty());
    }

    #[test]
    fn explicit_keywords_beat_loose_title_matches_but_not_initials() {
        let mut terminal = app("Ghostty", "");
        terminal.keywords.push("terminal".into());
        let apps = [
            app("Customer Experience Program Settings", ""),
            terminal,
            app("Text Editor Runtime Manager", ""),
            app("Terminal", ""),
        ];
        assert_eq!(search(&apps, "term"), [3, 2, 1, 0]);
    }

    #[test]
    fn secondary_highlights_cover_each_matching_field_and_keep_context() {
        let mut item = app(
            "App",
            "This is a long description with an accented résumé marker",
        );
        item.generic_name = "Text Editor".into();
        let mut catalog = Snapshot::new(vec![item], vec![]);
        let hits = catalog.search("resume marker edit", &SearchState::default());
        let detail = hits[0].detail.as_ref().unwrap();
        assert!(detail.label.starts_with('…'));
        let parts: Vec<_> = detail
            .highlights
            .iter()
            .map(|span| &detail.label[span.clone()])
            .collect();
        assert_eq!(parts, ["résumé", "marker", "Edit"]);
    }

    #[test]
    fn search_can_combine_name_keywords_generic_name_and_executable() {
        let mut editor = app("Writer", "Word processor");
        editor.keywords = vec!["dócüment".into()];
        editor.generic_name = "Text editor".into();
        editor.executable = "/usr/bin/office".into();
        assert_eq!(search(&[editor], "office document edit wrt"), [0]);
    }

    #[test]
    fn history_boosts_matching_choices_but_never_overrides_an_exact_name_or_alias() {
        let mut catalog = Snapshot::new(
            vec![app("Car", ""), app("Carbon", ""), app("Card", "")],
            vec![],
        );
        let mut state = SearchState::default();
        state.record("Card".into(), "ca", 100);
        state.record("Carbon".into(), "car", 101);
        let first = |catalog: &mut Snapshot, state: &SearchState, query| {
            catalog.search_at(query, state, 101)[0].index
        };
        assert_eq!(first(&mut catalog, &state, "CA"), 2);
        assert_eq!(first(&mut catalog, &state, "c"), 1);
        assert_eq!(first(&mut catalog, &state, "car"), 0);
        state.aliases.insert("Carbon".into(), "ca".into());
        catalog.apply_aliases(&state);
        assert_eq!(first(&mut catalog, &state, "ca"), 1);
        state.excluded.insert("Carbon".into());
        assert_eq!(first(&mut catalog, &state, "ca"), 2);
        assert!(catalog.search("carbon", &state).is_empty());
        state.clear_history();
        assert_eq!(first(&mut catalog, &state, "ca"), 0);
    }

    #[test]
    fn empty_query_pins_favorites_then_suggests_by_frequency_and_recency() {
        let mut catalog = Snapshot::new(
            vec![app("A", ""), app("B", ""), app("C", ""), app("D", "")],
            vec![],
        );
        let mut state = SearchState::default();
        state.favorites.insert("D".into());
        state.record("A".into(), "", 0);
        state.record("B".into(), "", 90000);
        for _ in 0..4 {
            state.record("C".into(), "", 89999);
        }
        let hits = catalog.search_at("", &state, 90001);
        assert_eq!(
            hits.iter().map(|hit| hit.index).collect::<Vec<_>>(),
            [3, 2, 1, 0]
        );
        assert!(!hits[0].suggested);
        assert!(hits[1].suggested);
        state.excluded.insert("D".into());
        assert_eq!(catalog.search_at("", &state, 90001)[0].index, 2);
        assert!(state.history.is_empty());
    }
    #[test]
    fn launch_returns_while_the_application_keeps_running() {
        let dir = std::env::temp_dir().join(format!("klauncher-launch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("started");
        let desktop_file = dir.join("long-running.desktop");
        std::fs::write(
            &desktop_file,
            format!(
                "[Desktop Entry]\nType=Application\nName=Long running\nExec=sh -c 'echo $$ > \"$0\"; exec sleep 30' {}\n",
                marker.display()
            ),
        )
        .unwrap();
        let mut target = app("Long running", "");
        target.desktop_file = desktop_file;

        let started = std::time::Instant::now();
        launch(&target, None).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let pid = loop {
            if let Ok(pid) = std::fs::read_to_string(&marker)
                && !pid.trim().is_empty()
            {
                break pid.trim().to_owned();
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let _ = std::process::Command::new("kill").arg(pid).status();
        std::fs::remove_dir_all(dir).unwrap();

        target.desktop_file = PathBuf::from("/nonexistent/klauncher.desktop");
        assert!(launch(&target, None).is_err());
    }
}
