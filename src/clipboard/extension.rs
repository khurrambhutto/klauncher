//! GNOME Shell integration. Install and enable only on separate user actions.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

const UUID: &str = "clipboard@klauncher.github.io";
const SOURCES: [(&str, &str); 2] = [
    (
        "metadata.json",
        include_str!("../../packaging/gnome-clipboard/metadata.json"),
    ),
    (
        "extension.js",
        include_str!("../../packaging/gnome-clipboard/extension.js"),
    ),
];
fn root() -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|h| h.join(".local/share")))
        .context("Missing data directory")?;
    Ok(data.join("gnome-shell/extensions"))
}
pub fn install() -> Result<()> {
    install_in(&root()?)
}
fn install_in(root: &Path) -> Result<()> {
    let dest = root.join(UUID);
    if dest.try_exists()? {
        for (file, source) in SOURCES {
            ensure!(
                fs::read_to_string(dest.join(file))? == source,
                "A different clipboard extension is installed. Remove it in Extensions before reinstalling."
            );
        }
        return Ok(());
    }
    fs::create_dir_all(root)?;
    let temp = tempfile::tempdir_in(root)?;
    for (name, source) in SOURCES {
        fs::write(temp.path().join(name), source)?;
    }
    fs::rename(temp.path(), dest)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Missing,
    Installed,
    Disabled,
    Active,
    Blocked,
    Unsupported,
    Failed,
    Unavailable,
    InstallFailed,
    EnableFailed,
}

impl Stage {
    pub fn instructions(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Missing => (
                "Install the GNOME extension",
                "The included extension lets klauncher record copies while hidden.",
                "Install GNOME Extension",
            ),
            Self::Installed => (
                "Extension installed",
                "Sign out and back in. Then return here to enable the extension.",
                "Check Again",
            ),
            Self::Disabled => (
                "Enable clipboard access",
                "Allow the installed extension to send copied items to klauncher on this device.",
                "Enable Extension",
            ),
            Self::Active => (
                "No clips yet",
                "Copy text, a link, an image or a file to see it here.",
                "",
            ),
            Self::Blocked => (
                "Extensions are disabled",
                "Allow user extensions in GNOME Extensions, then check again.",
                "Check Again",
            ),
            Self::Unsupported => (
                "Unsupported GNOME version",
                "The bundled extension requires GNOME Shell 50. You can still save text manually.",
                "Check Again",
            ),
            Self::Failed => (
                "GNOME could not load the extension",
                "Check klauncher Clipboard in GNOME Extensions, then try again.",
                "Check Again",
            ),
            Self::Unavailable => (
                "GNOME Shell is unavailable",
                "Check your desktop session or save clipboard text manually.",
                "Check Again",
            ),
            Self::InstallFailed => (
                "Installation failed",
                "Check your home folder permissions and available space.",
                "Retry Installation",
            ),
            Self::EnableFailed => (
                "GNOME did not enable the extension",
                "Check whether GNOME allows extensions in this session.",
                "Retry Enabling",
            ),
        }
    }
    pub fn status(self) -> &'static str {
        match self {
            Self::Active => "GNOME",
            Self::Missing | Self::InstallFailed => "GNOME · install extension",
            Self::Installed => "GNOME · sign out and back in",
            Self::Disabled | Self::EnableFailed => "GNOME · enable extension",
            _ => "GNOME · check extension",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Check,
    Install,
    Enable,
}
impl Stage {
    pub fn request(self) -> Request {
        match self {
            Self::Missing | Self::InstallFailed => Request::Install,
            Self::Disabled | Self::EnableFailed => Request::Enable,
            _ => Request::Check,
        }
    }
}

const INTERFACE: &str = "org.gnome.Shell.Extensions";
fn call(
    bus: &gio::DBusConnection,
    interface: &str,
    method: &str,
    args: gio::glib::Variant,
) -> Result<gio::glib::Variant> {
    Ok(bus.call_sync(
        Some("org.gnome.Shell"),
        "/org/gnome/Shell",
        interface,
        method,
        Some(&args),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        None::<&gio::Cancellable>,
    )?)
}

fn classify(state: Option<u32>, installed: bool, allowed: bool) -> Stage {
    match state {
        Some(1) => Stage::Active,
        Some(3 | 4) => Stage::Failed,
        _ if !allowed => Stage::Blocked,
        Some(2 | 6) => Stage::Disabled,
        None | Some(99) if installed => Stage::Installed,
        None | Some(99) => Stage::Missing,
        _ => Stage::Unavailable,
    }
}

fn detect(bus: &gio::DBusConnection) -> Result<Stage> {
    use gio::prelude::*;
    let property = |key: &str| -> Result<gio::glib::Variant> {
        call(
            bus,
            "org.freedesktop.DBus.Properties",
            "Get",
            (INTERFACE, key).to_variant(),
        )?
        .child_value(0)
        .as_variant()
        .context("Missing property")
    };
    let version = property("ShellVersion")?;
    if version.str().and_then(|s| s.split('.').next()) != Some("50") {
        return Ok(Stage::Unsupported);
    }
    let allowed = property("UserExtensionsEnabled")?
        .get::<bool>()
        .unwrap_or(false);
    let info = call(bus, INTERFACE, "GetExtensionInfo", (UUID,).to_variant())?.child_value(0);
    let dict = gio::glib::VariantDict::new(Some(&info));
    let state = dict.lookup::<f64>("state")?.map(|v| v as u32);
    let dir = root()?.join(UUID);
    let installed = SOURCES.iter().all(|(name, _)| dir.join(name).is_file());
    if installed
        && state.is_none()
        && SOURCES.iter().any(|(name, expected)| {
            fs::read_to_string(dir.join(name)).as_deref().ok() != Some(*expected)
        })
    {
        return Ok(Stage::Failed);
    }
    Ok(classify(state, installed, allowed))
}

/// Recheck before changing anything so a stale button cannot perform another action.
pub fn run(request: Request) -> Stage {
    use gio::prelude::*;
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return Stage::Unavailable;
    };
    let stage = detect(&bus).unwrap_or(Stage::Unavailable);
    if request != stage.request() || request == Request::Check {
        return stage;
    }
    match request {
        Request::Install if install().is_err() => return Stage::InstallFailed,
        Request::Enable => {
            let result = call(&bus, INTERFACE, "EnableExtension", (UUID,).to_variant());
            if !matches!(result.ok().and_then(|v| v.get::<(bool,)>()), Some((true,))) {
                return Stage::EnableFailed;
            }
        }
        _ => {}
    }
    let after = detect(&bus).unwrap_or(Stage::Unavailable);
    if request == Request::Enable && after == Stage::Disabled {
        Stage::EnableFailed
    } else {
        after
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn onboarding_stages() {
        assert_eq!(classify(None, false, true), Stage::Missing);
        assert_eq!(classify(None, true, true), Stage::Installed);
        for code in [2, 6] {
            assert_eq!(classify(Some(code), true, true), Stage::Disabled);
        }
        assert_eq!(classify(Some(1), true, true), Stage::Active);
        assert_eq!(classify(Some(2), true, false), Stage::Blocked);
        assert_eq!(classify(Some(3), true, true), Stage::Failed);
        assert_eq!(Stage::Installed.request(), Request::Check);
        assert_eq!(Stage::Disabled.request(), Request::Enable);
    }
    #[test]
    fn explicit_install_is_repeatable_and_preserves_local_edits() {
        let root = tempfile::tempdir().unwrap();
        install_in(root.path()).unwrap();
        install_in(root.path()).unwrap();
        let path = root.path().join(UUID).join("extension.js");
        fs::write(&path, "local").unwrap();
        assert!(install_in(root.path()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "local");
    }
}
