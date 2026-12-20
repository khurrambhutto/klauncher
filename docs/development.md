# Development status

The first implementation uses GPUI at Zed commit `e5bdd01cd819d6348ae764e69218adfee3d7edab` and Rust 1.97.1. It is a launcher prototype, with application discovery, ranked Unicode search, a virtualized result list, desktop icons with a letter fallback, mouse actions, keyboard actions, and a persistent process controlled through a private Unix socket.

GIO discovers desktop entries and applies visibility rules. The launcher starts applications with GIO's `DesktopAppInfo`, which handles `Exec` quoting, field codes, terminals, and D-Bus activation. Launched applications inherit the launcher's standard streams, so a long-running application cannot hold a launcher pipe open. A worker with its own GLib main context uses GIO’s AppInfoMonitor to track desktop entry changes, batch notifications for 75 ms, and rebuild the application list and icons together. The current icon lookup covers common hicolor, Yaru, and Adwaita application locations and absolute paths; it does not implement the complete icon-theme specification. GPUI reapplies the current query and retains the selected desktop ID when it still matches.

The custom input adapts GPUI's Apache-licensed input example. It retains grapheme movement, UTF-16 input-method offsets, composition ranges, selection, and clipboard operations. This preserves the framework input path but does not prove all of those behaviors on a physical keyboard or input method.

## Verified on this machine

On 2026-10-29, the launcher built and ran with native Wayland and with X11 under the current GNOME Wayland session. Both fixture smoke tests passed application discovery, hidden-entry filtering, Unicode search, empty results, hide/reopen in one process, visible launch errors, desktop launch with a quoted path and field-code expansion, and shutdown. The XWayland run additionally passed targeted synthetic key events for typing, Up/Down selection, Ctrl+A, Backspace, Escape, and Enter to launch. These events do not prove physical keyboard or native Wayland input behavior.

Evidence is saved in [Wayland results](verification/wayland.json) and [XWayland results](verification/xwayland.json), including binary and source hashes. Three search unit tests and Clippy with warnings denied also passed. A [window capture](verification/launcher-xwayland.png) records the corrected result layout on XWayland.

## Code ownership

| File | Responsibility |
| --- | --- |
| `src/main.rs` | Window lifecycle, launcher state, results, actions, command-line entry point |
| `src/catalog.rs` | GIO application discovery, ranking, icon lookup |
| `src/input.rs` | Text input, selection, clipboard, GPUI input-method interface |
| `src/ipc.rs` | Single-instance lock, private socket, bounded requests and replies |
| `src/setup.rs` | First-run login autostart and global shortcut, `--setup`, `--remove-setup` |
| `src/portal.rs` | GlobalShortcuts portal binding and activation forwarding |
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
- No native Xorg, Plasma, Hyprland, or Sway session has been exercised. XWayland evidence does not replace those environments.
- Application launch focus and startup notification need an activation-aware launch context. The current fixture proves process launch and desktop field expansion.
- Window positioning follows compositor policy. Layer-shell, multi-monitor placement, blur, and visual fidelity comparisons remain open.

The smoke tests cover this launcher milestone. Broader release checks remain open until each behavior and desktop environment has its own execution evidence.
