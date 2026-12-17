//! First-run desktop integration: login autostart and the global shortcut.
//!
//! GNOME gets a custom keybinding that runs `klauncher --toggle`, which works
//! on X11 and Wayland and starts the process if it is not running. Desktops
//! with the XDG GlobalShortcuts portal (KDE Plasma and others) bind the
//! shortcut from the running process through [`crate::portal`]. Other
//! compositors get the exact line to add to their configuration. Every change
//! is recorded so that `--remove-setup` can revert it.

use anyhow::{Context, Result};
use gio::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const APP_ID: &str = "io.github.khurrambhutto.klauncher";
const GNOME_BINDING: &str = "<Alt>space";
const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM_KEYBINDING: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const CUSTOM_KEYBINDINGS_DIR: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";
const WM_KEYBINDINGS: &str = "org.gnome.desktop.wm.keybindings";
const WINDOW_MENU: &str = "activate-window-menu";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Shortcut {
    /// A GNOME custom keybinding at `path`. `created` is false when an
    /// existing klauncher binding was reused, so removal leaves it in place.
    /// `window_menu` holds the original window-menu accelerators when
    /// Alt+Space had to be freed from them.
    Gnome {
        path: String,
        binding: String,
        created: bool,
        window_menu: Option<Vec<String>>,
    },
    /// The running process binds the shortcut through the portal.
    Portal,
    /// The desktop has no supported API; the user adds the shortcut.
    Manual { instructions: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub autostart: Option<PathBuf>,
    pub shortcut: Shortcut,
}

impl State {
    /// A one-line description shown in the launcher and printed by `--setup`.
    /// The first-run message: a success when the shortcut is ready, otherwise
    /// the step the user still has to take.
    pub fn toast(&self) -> crate::ui::Toast {
        match &self.shortcut {
            Shortcut::Gnome { .. } => crate::ui::Toast::success(self.summary()),
            Shortcut::Portal | Shortcut::Manual { .. } => crate::ui::Toast::info(self.summary()),
        }
    }

    pub fn summary(&self) -> String {
        match &self.shortcut {
            Shortcut::Gnome { binding, .. } => format!("{} opens klauncher", describe(binding)),
            Shortcut::Portal => "Confirm the klauncher shortcut in the system dialog".into(),
            Shortcut::Manual { instructions } => instructions.clone(),
        }
    }
}

/// Converts a GTK accelerator such as `<Alt>space` to `Alt+Space`.
fn describe(accelerator: &str) -> String {
    let mut parts = Vec::new();
    let mut rest = accelerator;
    while let Some(start) = rest.strip_prefix('<') {
        let Some((modifier, tail)) = start.split_once('>') else {
            break;
        };
        parts.push(match modifier.to_ascii_lowercase().as_str() {
            "primary" | "control" | "ctrl" => "Ctrl".to_owned(),
            "super" => "Super".to_owned(),
            other => capitalize(other),
        });
        rest = tail;
    }
    parts.push(capitalize(rest));
    parts.join("+")
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn config_dir() -> Result<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("Neither XDG_CONFIG_HOME nor HOME is set")
}

fn state_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("klauncher").join("setup.json"))
}

pub fn load() -> Option<State> {
    let text = fs::read_to_string(state_path().ok()?).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(state: &State) -> Result<()> {
    let path = state_path()?;
    fs::create_dir_all(path.parent().context("State path has no parent")?)?;
    fs::write(&path, serde_json::to_vec_pretty(state)?)?;
    Ok(())
}

/// The command that desktop integration should run. An AppImage runs from a
/// temporary mount, so use the image file itself.
pub fn executable() -> Result<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from)
        && image.is_absolute()
    {
        return Ok(image);
    }
    let exe = std::env::current_exe()?;
    Ok(fs::canonicalize(&exe).unwrap_or(exe))
}

fn is_plain(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._+-".contains(c))
}

/// Quotes a path for a shell-style command line, as GNOME keybindings use.
fn quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    if is_plain(&text) {
        return text.into_owned();
    }
    gio::glib::shell_quote(path).to_string_lossy().into_owned()
}

/// Quotes a path for a desktop entry `Exec` key, which only allows double
/// quotes, and escapes backslashes once more for the string value.
fn desktop_exec_quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    if is_plain(&text) {
        return text.into_owned();
    }
    let mut quoted = String::from("\"");
    for c in text.chars() {
        // Exec quoting escapes these with a backslash, and the string value
        // escapes each backslash again.
        match c {
            '"' | '`' | '$' => quoted.push_str("\\\\"),
            '\\' => quoted.push_str("\\\\\\"),
            _ => {}
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

fn desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Runs first-run setup if it has not run yet. Returns the new state when
/// setup ran. Set `KLAUNCHER_SKIP_SETUP=1` to keep test runs from changing
/// desktop settings.
pub fn ensure() -> Option<Result<State>> {
    if std::env::var_os("KLAUNCHER_SKIP_SETUP").is_some() || load().is_some() {
        return None;
    }
    Some(run())
}

/// Installs autostart and the global shortcut, replacing earlier setup.
pub fn run() -> Result<State> {
    let exe = executable()?;
    let previous = load();
    let autostart = match install_autostart(&exe) {
        Ok(path) => Some(path),
        Err(error) => {
            log::warn!("Could not install the login autostart entry: {error:#}");
            None
        }
    };
    let shortcut = match previous.map(|state| state.shortcut) {
        // Keep the user's binding and the original window-menu record.
        Some(Shortcut::Gnome {
            path,
            created,
            window_menu,
            ..
        }) if gnome_available() => install_gnome(&exe, Some((path, created, window_menu)))?,
        _ => choose_shortcut(&exe)?,
    };
    let state = State {
        autostart,
        shortcut,
    };
    save(&state)?;
    Ok(state)
}

fn choose_shortcut(exe: &Path) -> Result<Shortcut> {
    let desktops = desktops();
    if desktops.iter().any(|desktop| desktop == "gnome") && gnome_available() {
        return install_gnome(exe, None);
    }
    let command = format!("{} --toggle", quote(exe));
    let instructions = if desktops.iter().any(|d| d == "hyprland") {
        format!("Add to hyprland.conf: bind = ALT, space, exec, {command}")
    } else if desktops.iter().any(|d| d == "sway" || d == "i3") {
        format!("Add to your config: bindsym Mod1+space exec {command}")
    } else if desktops.iter().any(|d| d == "niri") {
        format!("Add to niri config.kdl binds: Alt+Space {{ spawn-sh \"{command}\"; }}")
    } else if crate::portal::available() {
        return Ok(Shortcut::Portal);
    } else {
        format!("Bind “{command}” to a shortcut in your desktop's keyboard settings")
    };
    Ok(Shortcut::Manual { instructions })
}

fn autostart_path() -> Result<PathBuf> {
    Ok(config_dir()?
        .join("autostart")
        .join(format!("{APP_ID}.desktop")))
}

fn install_autostart(exe: &Path) -> Result<PathBuf> {
    let path = autostart_path()?;
    fs::create_dir_all(path.parent().context("Autostart path has no parent")?)?;
    let command = desktop_exec_quote(exe);
    let try_exec = exe.display();
    fs::write(
        &path,
        format!(
            "[Desktop Entry]\nType=Application\nName=klauncher\n\
             Comment=Keep klauncher ready for its keyboard shortcut\n\
             Exec={command} --background\nTryExec={try_exec}\nIcon={APP_ID}\n\
             Terminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
        ),
    )?;
    Ok(path)
}

fn schema(id: &str) -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup(id, true)?;
    Some(gio::Settings::new(id))
}

fn gnome_available() -> bool {
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(CUSTOM_KEYBINDING, true))
        .is_some()
        && schema(MEDIA_KEYS).is_some()
}

fn custom_binding(path: &str) -> gio::Settings {
    gio::Settings::with_path(CUSTOM_KEYBINDING, path)
}

fn custom_paths(media_keys: &gio::Settings) -> Vec<String> {
    media_keys
        .strv("custom-keybindings")
        .iter()
        .map(|path| path.to_string())
        .collect()
}

fn install_gnome(
    exe: &Path,
    previous: Option<(String, bool, Option<Vec<String>>)>,
) -> Result<Shortcut> {
    let media_keys = schema(MEDIA_KEYS).context("GNOME media-keys settings are missing")?;
    let mut paths = custom_paths(&media_keys);
    let command = format!("{} --toggle", quote(exe));
    let (path, created, mut window_menu) = match previous {
        Some((path, created, window_menu)) if paths.contains(&path) => (path, created, window_menu),
        _ => {
            // Reuse a binding the user already made for klauncher.
            let existing = paths.iter().find(|path| {
                let command = custom_binding(path).string("command");
                command.contains("klauncher") || command.contains("raycast-linux")
            });
            match existing {
                Some(path) => (path.clone(), false, None),
                None => (format!("{CUSTOM_KEYBINDINGS_DIR}/klauncher/"), true, None),
            }
        }
    };
    let binding = custom_binding(&path);
    if created {
        binding.set_string("name", "klauncher")?;
        if binding.string("binding").is_empty() {
            binding.set_string("binding", GNOME_BINDING)?;
        }
    }
    binding.set_string("command", &command)?;
    if !paths.contains(&path) {
        paths.push(path.clone());
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        media_keys.set_strv("custom-keybindings", paths)?;
    }
    let accelerator = binding.string("binding").to_string();

    // GNOME binds Alt+Space to the window menu by default, which would take
    // precedence. Free it and remember the original value for removal.
    if accelerator.eq_ignore_ascii_case(GNOME_BINDING)
        && let Some(wm) = schema(WM_KEYBINDINGS)
    {
        let menu: Vec<String> = wm.strv(WINDOW_MENU).iter().map(|s| s.to_string()).collect();
        if menu
            .iter()
            .any(|key| key.eq_ignore_ascii_case(GNOME_BINDING))
        {
            let kept: Vec<&str> = menu
                .iter()
                .filter(|key| !key.eq_ignore_ascii_case(GNOME_BINDING))
                .map(String::as_str)
                .collect();
            wm.set_strv(WINDOW_MENU, kept)?;
            window_menu.get_or_insert(menu);
        }
    }
    gio::Settings::sync();
    Ok(Shortcut::Gnome {
        path,
        binding: accelerator,
        created,
        window_menu,
    })
}

/// Reverts everything recorded by setup and returns what was removed.
pub fn remove() -> Result<Vec<String>> {
    let mut removed = Vec::new();
    let state = load();
    let autostart = state
        .as_ref()
        .and_then(|state| state.autostart.clone())
        .map_or_else(autostart_path, Ok)?;
    if fs::remove_file(&autostart).is_ok() {
        removed.push(format!("Removed {}", autostart.display()));
    }
    match state.map(|state| state.shortcut) {
        Some(Shortcut::Gnome {
            path,
            created,
            window_menu,
            ..
        }) if gnome_available() => {
            if created && let Some(media_keys) = schema(MEDIA_KEYS) {
                let paths: Vec<String> = custom_paths(&media_keys)
                    .into_iter()
                    .filter(|existing| existing != &path)
                    .collect();
                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                media_keys.set_strv("custom-keybindings", paths)?;
                let binding = custom_binding(&path);
                for key in ["name", "command", "binding"] {
                    binding.reset(key);
                }
                removed.push("Removed the GNOME keyboard shortcut".into());
            }
            if let Some(menu) = window_menu
                && let Some(wm) = schema(WM_KEYBINDINGS)
            {
                let menu: Vec<&str> = menu.iter().map(String::as_str).collect();
                wm.set_strv(WINDOW_MENU, menu)?;
                removed.push("Restored the GNOME window-menu shortcut".into());
            }
            gio::Settings::sync();
        }
        Some(Shortcut::Portal) => removed.push(
            "The portal shortcut stops working when klauncher is not running; remove it in your desktop's shortcut settings"
                .into(),
        ),
        _ => {}
    }
    if let Ok(path) = state_path()
        && fs::remove_file(&path).is_ok()
    {
        removed.push(format!("Removed {}", path.display()));
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::{describe, desktop_exec_quote};
    use std::path::Path;

    #[test]
    fn quotes_desktop_exec_paths() {
        assert_eq!(
            desktop_exec_quote(Path::new("/usr/bin/klauncher")),
            "/usr/bin/klauncher"
        );
        assert_eq!(
            desktop_exec_quote(Path::new("/home/a b/k$\\\"x")),
            r#""/home/a b/k\\$\\\\\\"x""#
        );
    }

    #[test]
    fn describes_accelerators() {
        assert_eq!(describe("<Alt>space"), "Alt+Space");
        assert_eq!(describe("<Super><Shift>x"), "Super+Shift+X");
        assert_eq!(describe("<Primary>k"), "Ctrl+K");
    }
}
