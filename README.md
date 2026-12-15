# klauncher

A native Linux application launcher built with Rust and GPUI. The first development milestone searches and opens Linux applications. Extensions, clipboard history, window management, AI, and full visual parity are still future work.

![klauncher showing the application list on GNOME Wayland](docs/screenshot.png)

## Run the launcher

The executable and its window are named `klauncher`.

Build with the pinned Rust toolchain and GPUI revision. Use the release build for everyday use:

```sh
cargo build --release --locked -j 3
./target/release/klauncher
```

The debug build (`cargo build --locked -j 3`, output in `target/debug`) compiles faster but opens its window several times more slowly.

Type an application name, use Up and Down to select a result, and press Enter to open it. Escape closes the window while the process stays running. Ctrl+Q quits the process.

The application uses native Wayland when the process environment names a Wayland display. To test its X11 backend under a Wayland desktop, quit the running instance and run:

```sh
./target/release/klauncher --quit
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET ./target/release/klauncher
```

This tests XWayland on a Wayland desktop. A native Xorg desktop remains a separate test target.

## Open it with a keyboard shortcut

Bind your desktop's custom shortcut to the absolute path of the release executable followed by `--toggle`. The first `--toggle` starts the launcher; later ones show or hide the window of the running process. No shortcut or desktop configuration is installed automatically.

On GNOME, open Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts, and add a shortcut with this command:

```sh
/path/to/klauncher/target/release/klauncher --toggle
```

Alt+Space works if nothing else uses it. GNOME binds Alt+Space to the window menu by default; clear that binding first under Settings → Keyboard → Keyboard Shortcuts → Windows, or with:

```sh
gsettings set org.gnome.desktop.wm.keybindings activate-window-menu "[]"
```

The first press starts the process and takes about a second. Later presses reuse the running process. A template desktop entry is in [packaging](packaging/dev.rearay.Launcher.desktop); it expects the executable on `PATH`.

## Control the running process

```sh
./target/release/klauncher --toggle
./target/release/klauncher --query terminal
./target/release/klauncher --hide
./target/release/klauncher --status
./target/release/klauncher --quit
```

`--list [QUERY]` lists discovered applications as JSON without opening a window. `--status` reports the actual backend, window activation state, internal input focus, current query, and selected result. Internal input focus can be true while the compositor denies window activation. `launch_error` describes the last application launch failure; command errors use `error` and a nonzero exit code.

## Show latency

On an Ubuntu GNOME 50 Wayland machine with Intel graphics, these were the medians over 10 shows of an already running process:

| Build | `--toggle` to first frame on screen |
| --- | --- |
| Debug | 573 ms |
| Release | 131 ms |

In the release build, about 6 ms is the `--toggle` client, about 60 ms is GPUI creating the window, surface, and render pipelines, about 10 ms is the first frame, and about 45 ms is waiting for the compositor's next frame request. GNOME's opening animation is not included. The pinned GPUI cannot hide a Linux window, so each show creates a new window.

Run with `RUST_LOG=klauncher=debug` to log the window-creation and first-frame timings of each show.

## Validate changes

```sh
cargo fmt --all -- --check
cargo test --locked -j 3
cargo clippy --locked -j 3 --all-targets -- -D warnings
```

The build currently requires Linux desktop libraries for GIO, GLib, XCB, xkbcommon, font discovery, and graphics. Running a window requires a working Vulkan or OpenGL driver. The build has been exercised on this Ubuntu GNOME machine; distro packages and sandbox packaging have not been validated elsewhere.

See [development status](docs/development.md) for verified behavior and remaining platform work.
