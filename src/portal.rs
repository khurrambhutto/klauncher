//! Global shortcut through the XDG desktop portal (KDE Plasma 5.27+,
//! GNOME 48+, Hyprland and other desktops whose portal backend implements
//! GlobalShortcuts). The portal delivers the shortcut only while this
//! process is running, which the login autostart entry provides.

use crate::setup::APP_ID;
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};

const TOGGLE: &str = "toggle";

pub enum Event {
    Toggle,
    Notice(crate::ui::Toast),
    Setup(Option<crate::setup::State>),
}

static LISTENING: AtomicBool = AtomicBool::new(false);

/// Reports whether the session portal implements GlobalShortcuts.
pub fn available() -> bool {
    async_io::block_on(async {
        match GlobalShortcuts::new().await {
            Ok(portal) => portal.version() > 0,
            Err(_) => false,
        }
    })
}

/// Binds the toggle shortcut on a background thread and forwards
/// activations until the process exits. Later calls do nothing.
pub fn listen(events: async_channel::Sender<Event>) {
    if LISTENING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("global-shortcut".into())
        .spawn(move || {
            if let Err(error) = async_io::block_on(run(&events)) {
                log::warn!("Global shortcut portal failed: {error}");
                LISTENING.store(false, Ordering::SeqCst);
                let _ = events.send_blocking(Event::Notice(crate::ui::Toast::failure(format!(
                    "The global shortcut is unavailable: {error}"
                ))));
            }
        });
    if let Err(error) = spawned {
        log::warn!("Could not start the global shortcut thread: {error}");
    }
}

async fn run(events: &async_channel::Sender<Event>) -> ashpd::Result<()> {
    let connection = ashpd::zbus::Connection::session().await?;
    // Host (unsandboxed) apps must claim their app ID so the portal can
    // match them to the installed desktop entry. Older portals lack this.
    match APP_ID.parse() {
        Ok(app_id) => {
            if let Err(error) =
                ashpd::register_host_app_with_connection(connection.clone(), app_id).await
            {
                log::info!("Portal host registration unavailable: {error}");
            }
        }
        Err(error) => log::warn!("Invalid app ID {APP_ID}: {error}"),
    }
    let portal = GlobalShortcuts::with_connection(connection).await?;
    let session = portal.create_session(Default::default()).await?;
    let shortcuts =
        [NewShortcut::new(TOGGLE, "Show or hide klauncher").preferred_trigger("ALT+space")];
    let bound = portal
        .bind_shortcuts(&session, &shortcuts, None, Default::default())
        .await?
        .response()?;
    let trigger = bound
        .shortcuts()
        .iter()
        .find(|shortcut| shortcut.id() == TOGGLE)
        .map(|shortcut| shortcut.trigger_description().to_owned())
        .filter(|trigger| !trigger.is_empty());
    let _ = events
        .send(Event::Notice(match trigger {
            Some(trigger) => crate::ui::Toast::success(format!("{trigger} opens klauncher")),
            None => crate::ui::Toast::info(
                "Assign a klauncher shortcut in your desktop's shortcut settings",
            ),
        }))
        .await;
    let mut activated = portal.receive_activated().await?;
    while let Some(activation) = activated.next().await {
        if activation.shortcut_id() == TOGGLE && events.send(Event::Toggle).await.is_err() {
            break;
        }
    }
    Ok(())
}
