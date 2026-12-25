# Development status

The first implementation uses GPUI at Zed commit `e5bdd01cd819d6348ae764e69218adfee3d7edab` and Rust 1.97.1. It is a launcher prototype, with application discovery, ranked Unicode search, a virtualized result list, desktop icons with a letter fallback, mouse actions, keyboard actions, and a persistent process controlled through a private Unix socket.

GIO discovers desktop entries and applies visibility rules. The launcher starts applications with GIO's `DesktopAppInfo`, which handles `Exec` quoting, field codes, terminals, and D-Bus activation. Launched applications inherit the launcher's standard streams, so a long-running application cannot hold a launcher pipe open. Where a systemd user manager is running, each launched process waits before exec until it is in its own `app-klauncher-ID-PID.scope`, so its memory is not attributed to klauncher and stopping klauncher's scope does not stop it. D-Bus activated applications are placed by the bus instead. If systemd is unavailable or does not answer within about a second, the application starts in klauncher's cgroup. A worker with its own GLib main context uses GIO’s AppInfoMonitor to track desktop entry changes, batch notifications for 75 ms, and rebuild the application list and icons together. The current icon lookup covers common hicolor, Yaru, and Adwaita application locations and absolute paths; it does not implement the complete icon-theme specification. GPUI reapplies the current query and retains the selected desktop ID when it still matches. Mouse and accessibility clicks resolve the displayed ID against the latest results, so a delayed click cannot open the app that took its position.

The catalog worker builds a Unicode search index alongside the icon list. The matcher checks contiguous text and initials, then scores fuzzy alignments with nucleo and checks whole-word spelling errors. Each normalized position maps back to the original grapheme for rendering. Every query term must match. Favorites, launch frequency, recency and remembered queries adjust the ordering of eligible apps by desktop ID. Exclusions apply before ranking. Preferences and history use a single background writer that atomically replaces a private JSON file and drains on normal shutdown. A malformed state file is preserved and the launcher warns that changes are temporary.

The custom input adapts GPUI's Apache-licensed input example. It retains grapheme movement, UTF-16 input-method offsets, composition ranges, selection, and clipboard operations. This preserves the framework input path but does not prove all of those behaviors on a physical keyboard or input method.

## Verified on this machine

On 2026-10-29, the launcher built and ran with native Wayland and with X11 under the current GNOME Wayland session. Both fixture smoke tests passed application discovery, hidden-entry filtering, Unicode search, empty results, hide/reopen in one process, visible launch errors, desktop launch with a quoted path and field-code expansion, and shutdown. The XWayland run additionally passed targeted synthetic key events for typing, Up/Down selection, Ctrl+A, Backspace, Escape, and Enter to launch. These events do not prove physical keyboard or native Wayland input behavior.

Evidence is saved in [Wayland results](verification/wayland.json) and [XWayland results](verification/xwayland.json), including binary and source hashes. Three search unit tests and Clippy with warnings denied also passed. A [window capture](verification/launcher-xwayland.png) records the corrected result layout on XWayland.

### Search checks on 2026-12-20

In isolated application catalogs on GNOME Wayland and XWayland, AT-SPI actions opened the menu, added a favorite and launched a Unicode-named fixture. A failed launch showed an error and left the launch count and history unchanged. Both backends reported internal input focus on reopen. The Wayland window initially reported inactive while the XWayland window reported active.

A separate virtual X11 display (Xvfb) covered synthetic keys and mouse input in light and dark mode, including aliases, hiding and restoring applications, sensitivity, query copying, clearing history and preserving settings across restart. Replaying an AT-SPI click across a query change targeted the same app after reordering and ignored a result that no longer matched. These checks do not establish physical keyboard, input method, screen reader or native Xorg support. The October verification files above still describe their original build.

### Clipboard History checks on 2026-12-25

The opt-in service runs separately from application search. Its workers handle desktop offers, bounded transfers, thumbnails, keyring access and atomic encrypted storage. The UI receives snapshots and retains the selected entry by ID. GNOME Shell sends an offer to a socket in the private launcher runtime directory. The worker requests one representation only while recording. Control IPC has no command to list or export clipboard content.

- Isolated Xvfb sessions covered synthetic keys, light and dark appearance, background text capture, pinning, search, filtering, rename, pause/resume, clearing, marked text, PNG and file URI round trips. Local Tesseract recognized text in a fixture screenshot. A temporary Secret Service keyring covered encrypted save and reopen.
- On isolated headless GNOME Shell 50.1, AT-SPI clicks installed the bundled extension and, after restarting the isolated Shell session, enabled it. Shell reported ACTIVE. Reopening the launcher detected the active extension before the first copy, and disabling it externally restored the enable button on reopen. In a separate test, a Shell fixture changed the clipboard while the launcher was hidden. The companion transferred the sample and AT-SPI exposed its row after reopening. The window reported internal input focus but no compositor activation. Real application attribution, physical keyboard behavior and GNOME paste into another application remain unverified.
- Headless Sway 1.11 exposed both data-control protocols. With Mesa lavapipe and a virtual keyboard, the preferred ext backend captured changes while hidden. Arrow and Enter restored the selected text, verified by wl-paste. Both activation and internal focus were true with the virtual keyboard connected. This does not exercise the wlr-only fallback, Plasma, native Xorg or XWayland clipboard bridging.

Use an isolated display, session bus, `XDG_RUNTIME_DIR`, `XDG_STATE_HOME`, `XDG_DATA_HOME` and `XDG_CONFIG_HOME` for recording tests. Set `GSETTINGS_BACKEND=memory`, `KLAUNCHER_SKIP_SETUP=1` and `KLAUNCHER_MEMORY_ONLY=1` unless explicitly testing a temporary keyring. Never use real clipboard data as a fixture.

## Code ownership

| File | Responsibility |
| --- | --- |
| `src/main.rs` | Window lifecycle, launcher state, results, actions, command-line entry point |
| `src/catalog.rs` | GIO application discovery, index, matching, ranking, highlights, icon lookup |
| `src/profiles.rs` | Browser profile metadata and GIO desktop launch arguments |
| `src/search_state.rs` | Preferences, successful launch history and local persistence |
| `src/search_ui.rs` | Search actions, alias editing, result labels, menus and empty state |
| `src/clipboard/` | History, desktop capture, restoration, GNOME companion installation and encrypted storage |
| `src/clipboard_ui.rs` | Clipboard mode, filters, preview, selection and actions |
| `packaging/gnome-clipboard/` | Optional GNOME Shell 50 companion embedded in the executable |
| `src/input.rs` | Text input, selection, clipboard, GPUI input-method interface |
| `src/ipc.rs` | Single-instance lock, private socket, bounded requests and replies |
| `src/setup.rs` | First-run login autostart and global shortcut, `--setup`, `--remove-setup` |
| `src/portal.rs` | GlobalShortcuts portal binding and activation forwarding |
| `src/scope.rs` | A systemd scope for each launched application |
| `src/update.rs` | GitHub release selection, download verification, package installation |
| `src/update_ui.rs` | Background checks, update popover and restart request |
| `src/theme.rs` | Design tokens: palettes, derived colors, fonts, text sizes, spacing, radii, component sizes |
| `src/ui.rs` | Shared components: pills, action buttons, keycaps, toasts |
| `assets/fonts/` | Bundled Inter font files |
| `packaging/` | Desktop entry, AppStream metadata, icons, AUR recipe |
| `.github/workflows/` | CI checks and the tagged release build |

Linux GPUI's app-level activate/hide methods are unimplemented in the pinned source. This launcher instead activates a native window, removes it to hide, retains the view entity, and creates a new window to show it again. GPUI uses explicit quit mode so closing the last window does not stop the command endpoint. Requests wake the UI through an asynchronous channel; the control path has no polling timer. The window hides when it loses activation for 150 ms. The delay keeps an X11 key grab, such as the shortcut itself, from hiding and reopening the window; on Wayland activation follows keyboard focus.

## Remaining platform gates

- GNOME can deny focus after reopening. External activation tokens received by the existing process are not forwarded to its native surface. The initial process uses GPUI's startup activation path.
- First-run setup was exercised on GNOME 50 Wayland, reusing an existing custom shortcut, and with an isolated configuration and in-memory GSettings for a fresh GNOME profile, Sway, Hyprland, and portal selection. Portal binding and activation have not been exercised on KDE Plasma or another portal desktop.
- The search field exposes its role and value through AccessKit. The pinned Unix adapter does not provide the AT-SPI EditableText interface. Full screen-reader input, selected-result announcements, and Orca navigation are incomplete.
- Physical keyboard input on native Wayland, IME preedit/commit, first-keystroke delivery after a shortcut, clipboard round trips, and mixed-scale displays require dedicated validation. Input rendering also needs long-query horizontal scrolling and a caret blink policy.
- No native Xorg, Plasma, Hyprland or physical Sway session has been exercised. XWayland evidence does not replace those environments.
- Application launch focus and startup notification need an activation-aware launch context. The current fixture proves process launch and desktop field expansion.
- Window positioning follows compositor policy. Layer-shell, multi-monitor placement, blur, and visual fidelity comparisons remain open.

The smoke tests cover this launcher milestone. Broader release checks remain open until each behavior and desktop environment has its own execution evidence.

## Show latency

On an Ubuntu GNOME 50 Wayland machine with Intel graphics, these were the medians over 10 shows of an already running process:

| Build | `--toggle` to first frame on screen |
| --- | --- |
| Debug | 573 ms |
| Release | 131 ms |

In the release build, about 6 ms is the `--toggle` client, about 60 ms is GPUI creating the window, surface, and render pipelines, about 10 ms is the first frame, and about 45 ms is waiting for the compositor's next frame request. GNOME's opening animation is not included. The pinned GPUI cannot hide a Linux window, so each show creates a new window.

Run with `RUST_LOG=klauncher=debug` to log the window-creation and first-frame timings of each show.

## Releases

Pushing a tag such as `v0.1.0` runs [the release workflow](../.github/workflows/release.yml). It builds on Ubuntu 22.04 for x86_64 and aarch64, then publishes the `.deb`, `.rpm`, AppImage, tarball, and checksums to a GitHub release. The tag must match the version in `Cargo.toml`. Running the workflow manually builds the packages as workflow artifacts without publishing.
