use futures_util::FutureExt;
use gio::prelude::*;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Debug, Serialize)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub description: String,
    pub executable: String,
    pub desktop_file: PathBuf,
    pub icon: Option<String>,
}

pub struct Snapshot {
    pub apps: Vec<Application>,
    pub icons: Vec<Option<PathBuf>>,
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
                if updates.send(Snapshot { apps, icons }).await.is_err() {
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
pub fn launch(app: &Application) -> anyhow::Result<()> {
    // GIO refuses to load an entry whose desktop file or program has gone away.
    let info = gio::DesktopAppInfo::from_filename(&app.desktop_file).ok_or_else(|| {
        anyhow::anyhow!(
            "{} can no longer be opened: its desktop entry or program is missing",
            app.name
        )
    })?;
    info.launch_uris(&[], None::<&gio::AppLaunchContext>)?;
    Ok(())
}

pub fn search(apps: &[Application], query: &str) -> Vec<usize> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return (0..apps.len()).collect();
    }
    let mut matches: Vec<(usize, i64)> = apps
        .iter()
        .enumerate()
        .filter_map(|(index, app)| {
            let name = app.name.to_lowercase();
            let executable = app.executable.to_lowercase();
            let description = app.description.to_lowercase();
            let mut score = 0;
            for term in &terms {
                score += if name == *term {
                    1000
                } else if name.starts_with(term) {
                    700
                } else if name.split_whitespace().any(|word| word.starts_with(term)) {
                    500
                } else if name.contains(term) {
                    300
                } else if executable.contains(term) {
                    150
                } else if description.contains(term) {
                    50
                } else if subsequence(term, &name) {
                    20
                } else {
                    return None;
                };
            }
            Some((index, score))
        })
        .collect();
    matches.sort_by(|(left, ls), (right, rs)| rs.cmp(ls).then_with(|| left.cmp(right)));
    matches.into_iter().map(|(index, _)| index).collect()
}

fn subsequence(needle: &str, haystack: &str) -> bool {
    let mut remaining = needle.chars();
    let mut next = remaining.next();
    for ch in haystack.chars() {
        if next == Some(ch) {
            next = remaining.next();
        }
    }
    next.is_none()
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
            executable: name.to_lowercase(),
            desktop_file: PathBuf::new(),
            icon: None,
        }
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
                if let Ok(snapshot) = updates.try_recv()
                    && snapshot.apps.len() == count
                {
                    assert_eq!(snapshot.icons.len(), count);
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
            "[Desktop Entry]\nType=Application\nName=Fixture\nExec=/bin/true\n",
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
        assert!(subsequence("é文", "Café 文書"));
        assert!(!subsequence("文é", "Café 文書"));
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
        launch(&target).unwrap();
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
        assert!(launch(&target).is_err());
    }
}
