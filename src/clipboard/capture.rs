use super::{Entry, IMAGE_LIMIT, Sink, TEXT_LIMIT};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

pub fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("WAYLAND_SOCKET").is_some()
}
pub(super) fn run(sink: Sink) {
    let result = if !wayland() {
        super::x11::run(&sink)
    } else if std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .any(|s| s.eq_ignore_ascii_case("gnome"))
    {
        gnome(&sink)
    } else {
        super::wayland::run(&sink)
    };
    if result.is_err() {
        sink.status("Manual only · Ctrl Shift V to save")
    }
}

pub(super) fn choose(types: &[String]) -> Option<&str> {
    if types.iter().any(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "x-kde-passwordmanagerhint"
                | "application/x-kde-passwordmanagerhint"
                | "application/x-keepassxc"
                | "application/x-secret"
                | "application/x-sensitive"
                | "application/x-klauncher-private"
                | "x-special/gnome-copied-files-sensitive"
                | "org.nspasteboard.concealedtype"
                | "org.nspasteboard.transienttype"
        )
    }) {
        return None;
    }
    [
        "text/uri-list",
        "image/png",
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "TEXT",
    ]
    .into_iter()
    .find_map(|mime| {
        types
            .iter()
            .find(|s| s.eq_ignore_ascii_case(mime))
            .map(String::as_str)
    })
}
pub(super) fn limit(mime: &str) -> usize {
    if mime.eq_ignore_ascii_case("image/png") {
        IMAGE_LIMIT
    } else {
        TEXT_LIMIT
    }
}

// A local, private socket instead of a session-wide signal carrying clipboard data.
// The extension sends only offer metadata until the worker accepts a MIME type.
fn gnome(sink: &Sink) -> Result<()> {
    let dir =
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").context("no runtime")?).join("klauncher");
    let path = dir.join("clipboard.sock");
    if path.try_exists()? {
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    sink.send
        .send(super::Command::Extension(super::extension::Request::Check))
        .map_err(|_| anyhow::anyhow!("Clipboard stopped"))?;
    for client in listener.incoming() {
        let _ = receive(client?, sink);
    }
    Ok(())
}
fn receive(mut socket: UnixStream, sink: &Sink) -> Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut line = String::new();
    BufReader::new((&socket).take(8192)).read_line(&mut line)?;
    let (source, types): (String, Vec<String>) = serde_json::from_str(&line)?;
    sink.status("GNOME");
    if !sink.active()
        || [
            "keepass",
            "bitwarden",
            "1password",
            "proton-pass",
            "seahorse",
            "passwordsafe",
            "enpass",
        ]
        .iter()
        .any(|app| source.to_lowercase().contains(app))
    {
        return Ok(());
    }
    let Some(mime) = choose(&types) else {
        return Ok(());
    };
    writeln!(socket, "{mime}")?;
    let mut data = Vec::new();
    socket.take(limit(mime) as u64 + 1).read_to_end(&mut data)?;
    if !data.is_empty() && data.len() <= limit(mime) {
        sink.capture(
            &mime.to_ascii_lowercase(),
            data,
            (!source.is_empty()).then_some(source),
        );
    }
    Ok(())
}

// GPUI's pinned Linux backends publish only text. Keep binary data off argv.
pub(super) fn publish(mime: &str, bytes: &[u8]) -> Result<()> {
    let mut cmd = if wayland() {
        let mut cmd = Command::new("wl-copy");
        cmd.args(["--type", mime]);
        cmd
    } else {
        let mut cmd = Command::new("xclip");
        cmd.args(["-selection", "clipboard", "-in", "-target", mime]);
        cmd
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(bytes);
    let status = child.wait()?;
    written?;
    ensure!(status.success());
    Ok(())
}
impl Entry {
    /// Explicit action only. Pass image bytes through a pipe, never a temporary file.
    pub fn recognize(&self) -> Result<String> {
        let mut child = Command::new("tesseract")
            .args(["stdin", "stdout"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().unwrap().write_all(&self.data);
        let result = child.wait_with_output()?;
        input?;
        ensure!(result.status.success() && result.stdout.len() <= TEXT_LIMIT);
        let text = String::from_utf8(result.stdout)?.trim().to_owned();
        ensure!(!text.is_empty());
        Ok(text)
    }
    pub fn publish(&self) -> Result<()> {
        publish(
            if self.kind == super::Kind::Image {
                "image/png"
            } else {
                "text/uri-list"
            },
            &self.data,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_offer_overrides_all_types() {
        let mut types = vec!["text/plain".into(), "image/png".into()];
        assert_eq!(choose(&types), Some("image/png"));
        types.push("x-kde-passwordManagerHint".into());
        assert_eq!(choose(&types), None);
    }
}
