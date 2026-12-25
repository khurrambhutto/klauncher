//! Local browser metadata and profile-specific desktop launches.
use anyhow::{Context, Result, ensure};
use gio::glib::{self, KeyFile, KeyFileFlags};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Debug, PartialEq, Deserialize, serde::Serialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

enum Browser {
    Chromium(&'static str),
    Gecko(&'static str),
}

fn browser(id: &str) -> Option<Browser> {
    use Browser::*;
    Some(match id {
        "helium.desktop" | "net.imput.helium.desktop" => Chromium("net.imput.helium"),
        "google-chrome.desktop" | "google-chrome-stable.desktop" | "com.google.Chrome.desktop" => {
            Chromium("google-chrome")
        }
        "chromium.desktop" | "chromium-browser.desktop" | "org.chromium.Chromium.desktop" => {
            Chromium("chromium")
        }
        "brave-browser.desktop" | "com.brave.Browser.desktop" => {
            Chromium("BraveSoftware/Brave-Browser")
        }
        "microsoft-edge.desktop" | "com.microsoft.Edge.desktop" => Chromium("microsoft-edge"),
        "vivaldi-stable.desktop" | "vivaldi.desktop" => Chromium("vivaldi"),
        "zen.desktop" | "zen-browser.desktop" | "app.zen_browser.zen.desktop" => Gecko(".zen"),
        "firefox.desktop" | "org.mozilla.firefox.desktop" => Gecko(".mozilla/firefox"),
        _ => return None,
    })
}

pub fn supported(id: &str) -> bool {
    browser(id).is_some()
}

pub fn discover(id: &str, desktop: &Path) -> Vec<Profile> {
    let Some(browser) = browser(id) else {
        return vec![];
    };
    let home = glib::home_dir();
    let entry = KeyFile::new();
    let flatpak = entry
        .load_from_file(desktop, KeyFileFlags::NONE)
        .ok()
        .and_then(|_| entry.string("Desktop Entry", "X-Flatpak").ok())
        .filter(|app| Some(app.as_str()) == id.strip_suffix(".desktop"))
        .map(|app| home.join(".var/app").join(app.as_str()));
    let mut profiles = match browser {
        Browser::Chromium(dir) => {
            let config = flatpak
                .map(|root| root.join("config"))
                .unwrap_or_else(glib::user_config_dir);
            chromium(&config.join(dir))
        }
        Browser::Gecko(dir) => gecko(&flatpak.unwrap_or(home).join(dir)),
    };
    profiles.sort_by_cached_key(|profile| profile.name.to_lowercase());
    profiles
}

#[derive(Deserialize)]
struct LocalState {
    profile: Cache,
}
#[derive(Deserialize)]
struct Cache {
    info_cache: BTreeMap<String, Metadata>,
}
#[derive(Deserialize)]
struct Metadata {
    name: Option<String>,
}

fn chromium(root: &Path) -> Vec<Profile> {
    let Some(state) = fs::File::open(root.join("Local State"))
        .ok()
        .and_then(|file| {
            serde_json::from_reader::<_, LocalState>(std::io::BufReader::new(file)).ok()
        })
    else {
        return vec![];
    };
    let mut profiles: Vec<_> = state
        .profile
        .info_cache
        .into_iter()
        .filter_map(|(id, data)| {
            if Path::new(&id).file_name()?.to_str()? != id
                || id.chars().any(char::is_control)
                || !root.join(&id).is_dir()
            {
                return None;
            }
            let name = data
                .name
                .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                .unwrap_or_else(|| id.clone());
            Some(Profile { id, name })
        })
        .collect();
    let mut counts = BTreeMap::new();
    for p in &profiles {
        *counts.entry(p.name.clone()).or_insert(0usize) += 1;
    }
    for p in &mut profiles {
        if counts[&p.name] > 1 {
            p.name = format!("{} ({})", p.name, p.id);
        }
    }
    profiles
}

fn gecko(root: &Path) -> Vec<Profile> {
    let ini = KeyFile::new();
    if ini
        .load_from_file(root.join("profiles.ini"), KeyFileFlags::NONE)
        .is_err()
    {
        return vec![];
    }
    ini.groups()
        .iter()
        .filter_map(|group| {
            group.strip_prefix("Profile")?.parse::<u32>().ok()?;
            let name = ini.string(group, "Name").ok()?.to_string();
            let id = ini.string(group, "Path").ok()?.to_string();
            if name.trim().is_empty()
                || name.chars().any(char::is_control)
                || id.is_empty()
                || !root.join(&id).is_dir()
            {
                return None;
            }
            Some(Profile { id, name })
        })
        .collect()
}

pub fn launch_info(id: &str, desktop: &Path, key: &str) -> Result<gio::DesktopAppInfo> {
    // Recheck before launch so Chromium cannot recreate a deleted profile.
    let profiles = discover(id, desktop);
    let profile = profiles
        .iter()
        .find(|p| p.id == key)
        .context("Profile unavailable. Choose another with Ctrl+Enter.")?;
    let argument = match browser(id).context("Unsupported browser")? {
        Browser::Chromium(_) => format!("--profile-directory={}", quote(&profile.id)),
        Browser::Gecko(_) => {
            ensure!(
                profiles.iter().filter(|p| p.name == profile.name).count() == 1,
                "Ambiguous browser profile name"
            );
            format!("-P {}", quote(&profile.name))
        }
    };
    with_argument(desktop, &argument)
}

// GIO expands field codes before parsing quoted arguments.
fn quote(value: &str) -> String {
    glib::shell_quote(value.replace('%', "%%"))
        .to_string_lossy()
        .into_owned()
}

fn with_argument(desktop: &Path, argument: &str) -> Result<gio::DesktopAppInfo> {
    let entry = KeyFile::new();
    entry.load_from_file(desktop, KeyFileFlags::NONE)?;
    let exec = entry.string("Desktop Entry", "Exec")?;
    entry.set_string("Desktop Entry", "Exec", &format!("{exec} {argument}"));
    // D-Bus activation would bypass the modified Exec. Leave the file untouched.
    entry.set_boolean("Desktop Entry", "DBusActivatable", false);
    gio::DesktopAppInfo::from_keyfile(&entry).context("Cannot open browser desktop entry")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chromium_requires_existing_direct_children() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("Profile 1")).unwrap();
        fs::write(root.join("Local State"),r#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"},"Missing":{},"..":{},"./Profile 1":{}}}}"#).unwrap();
        assert_eq!(
            chromium(root),
            vec![Profile {
                id: "Profile 1".into(),
                name: "Work".into()
            }]
        );
        fs::remove_dir(root.join("Profile 1")).unwrap();
        assert!(chromium(root).is_empty());
        fs::write(root.join("Local State"), "{").unwrap();
        assert!(chromium(root).is_empty());
    }

    #[test]
    fn gecko_reads_only_registered_profiles() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("abc")).unwrap();
        fs::write(root.join("profiles.ini"),"[InstallABC]\nName=Ignore\nPath=abc\n[Profile1]\nName=Work Team\nPath=abc\nIsRelative=1\n[Profile2]\nName=Gone\nPath=missing\n").unwrap();
        assert_eq!(
            gecko(root),
            vec![Profile {
                id: "abc".into(),
                name: "Work Team".into()
            }]
        );
    }

    #[test]
    fn gio_keeps_profile_as_one_argument_and_preserves_desktop_file() {
        use gio::prelude::*;
        let tmp = tempfile::tempdir().unwrap();
        let desktop = tmp.path().join("zen.desktop");
        let output = tmp.path().join("arguments");
        let original = format!(
            "[Desktop Entry]\nType=Application\nName=Test\nDBusActivatable=true\nExec=/bin/sh -c 'printf \"%%s\\\\n\" \"$@\" > \"$0\"' {} %c %U\n",
            quote(output.to_str().unwrap())
        );
        fs::write(&desktop, &original).unwrap();
        let name = "Team's 100%U $HOME";
        let info = with_argument(&desktop, &format!("-P {}", quote(name))).unwrap();
        info.launch(&[], None::<&gio::AppLaunchContext>).unwrap();
        let expected = format!("Test\n-P\n{name}\n");
        for _ in 0..100 {
            if fs::read_to_string(&output).ok().as_ref() == Some(&expected) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(fs::read_to_string(output).unwrap(), expected);
        assert_eq!(fs::read_to_string(desktop).unwrap(), original);
    }
}
