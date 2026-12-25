//! Moves launched applications into their own systemd scope.
//!
//! A child process starts in the launcher's cgroup. Left there, its memory is
//! attributed to klauncher, and stopping or killing klauncher's scope takes the
//! application with it. GNOME Shell gives each launch a scope for the same reason.
//!
//! The new process waits between fork and exec until the move is done. Moving it
//! afterwards would miss any child it had already started.
use gio::{glib, prelude::*};
use std::{
    fs,
    io::{Read, Write},
    mem::ManuallyDrop,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    thread,
    time::{Duration, Instant},
};

const SYSTEMD: &str = "org.freedesktop.systemd1";
/// Bounds how long a stuck service manager can delay an application's start.
const TIMEOUT: Duration = Duration::from_secs(1);

/// Launches through GIO and places the new process in its own scope. Without a
/// systemd user manager the application runs in the launcher's cgroup. D-Bus
/// activated applications start no process here; the bus places those.
pub fn launch(info: &gio::DesktopAppInfo, desktop_id: &str) -> anyhow::Result<()> {
    let bus = match gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        Ok(bus) => bus,
        Err(error) => {
            log::debug!("No session bus for application scopes: {error}");
            return Ok(info.launch_uris(&[], gio::AppLaunchContext::NONE)?);
        }
    };
    // GIO otherwise ends the launcher when the shared connection closes.
    bus.set_exit_on_close(false);

    let (mut launcher, child) = UnixStream::pair()?;
    child.set_read_timeout(Some(TIMEOUT))?;
    let child_fd = child.as_raw_fd();
    thread::scope(|threads| {
        threads.spawn(move || {
            let mut pid = [0; 4];
            // Fails when the launch ends without starting a process.
            if launcher.read_exact(&mut pid).is_err() {
                return;
            }
            if let Err(error) = start(&bus, desktop_id, u32::from_ne_bytes(pid)) {
                log::debug!("Could not create a scope for {desktop_id}: {error}");
            }
            let _ = launcher.write_all(&[1]);
        });
        let result = info.launch_uris_as_manager(
            &[],
            gio::AppLaunchContext::NONE,
            glib::SpawnFlags::SEARCH_PATH,
            Some(Box::new(move || wait_for_scope(child_fd))),
            None,
        );
        // Ends the thread if no process was started.
        drop(child);
        Ok(result?)
    })
}

/// Runs in the new process between fork and exec, where only plain system calls
/// are safe. The descriptor is borrowed because GIO's binding never frees this
/// callback in the launcher; both ends of the socket close on exec.
fn wait_for_scope(fd: RawFd) {
    // SAFETY: the launcher keeps `fd` open until the launch returns, which is
    // after this process execs. ManuallyDrop leaves ownership with the launcher.
    let mut launcher = ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(fd) });
    if launcher
        .write_all(&std::process::id().to_ne_bytes())
        .is_ok()
    {
        let _ = launcher.read(&mut [0]);
    }
}

fn start(bus: &gio::DBusConnection, desktop_id: &str, pid: u32) -> Result<(), glib::Error> {
    let properties = vec![
        (
            "Description",
            "Application launched by klauncher".to_variant(),
        ),
        ("PIDs", vec![pid].to_variant()),
        ("Slice", "app.slice".to_variant()),
        ("CollectMode", "inactive-or-failed".to_variant()),
    ];
    let auxiliary: Vec<(String, Vec<(String, glib::Variant)>)> = vec![];
    let unit = unit_name(desktop_id, pid);
    let arguments = (unit.as_str(), "fail", properties, auxiliary).to_variant();
    bus.call_sync(
        Some(SYSTEMD),
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
        "StartTransientUnit",
        Some(&arguments),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        TIMEOUT.as_millis() as i32,
        gio::Cancellable::NONE,
    )?;
    // The reply only confirms that the move is queued.
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline
        && fs::read_to_string(format!("/proc/{pid}/cgroup"))
            .is_ok_and(|cgroup| !cgroup.contains(&unit))
    {
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Names the unit `app-<launcher>-<application>-<unique>.scope`, following the
/// XDG convention that system monitors use to identify the application.
fn unit_name(desktop_id: &str, pid: u32) -> String {
    let id = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    let mut escaped = String::new();
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':') {
            escaped.push(byte.into());
        } else {
            escaped.push_str(&format!("\\x{byte:02x}"));
        }
    }
    format!("app-klauncher-{escaped}-{pid}.scope")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_names_escape_the_application_id() {
        assert_eq!(
            unit_name("org.gnome.Nautilus.desktop", 42),
            "app-klauncher-org.gnome.Nautilus-42.scope"
        );
        assert_eq!(
            unit_name("my-app é.desktop", 7),
            "app-klauncher-my\\x2dapp\\x20\\xc3\\xa9-7.scope"
        );
    }
}
