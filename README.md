# klauncher

A native Linux application launcher built with Rust and GPUI. Press Alt+Space, type part of an application's name, and press Enter to open it. Extensions, clipboard history, window management, and AI are future work.

![klauncher showing the application list in the dark appearance](docs/screenshot.png)

## Install

Download a package for your distribution from the [latest release](https://github.com/khurrambhutto/klauncher/releases/latest). Packages are built for x86_64 and aarch64 and need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, or later).

| Distribution | Package | Install |
| --- | --- | --- |
| Debian, Ubuntu, Mint, Pop!_OS | `klauncher_VERSION_amd64.deb` | `sudo apt install ./klauncher_*.deb` |
| Fedora, openSUSE, RHEL | `klauncher-VERSION-1.x86_64.rpm` | `sudo dnf install ./klauncher-*.rpm` |
| Arch Linux | `packaging/aur/PKGBUILD` | `makepkg -si` in that directory |
| Any distribution | `klauncher-VERSION-x86_64.AppImage` | `chmod +x klauncher-*.AppImage`, then run it |
| Any distribution | `klauncher-VERSION-x86_64-linux.tar.gz` | Extract, then copy `bin` and `share` into `~/.local` or `/usr/local` |

Each release also lists SHA-256 checksums. Running a window needs a working Vulkan driver, which desktop distributions install by default.

Flatpak and Snap are not offered. Their sandboxes cannot list and start the applications installed on the host system, which is the launcher's main job.

## Updates

klauncher checks GitHub for a newer stable release at startup and every four hours. Failed checks retry after 15 minutes. Checks use `curl` and send no searches or application list. Install `curl` if you use the AppImage or tarball.

When a release is available, click the circled arrow at the bottom left or press Ctrl+U. Choose **What’s New** to read the release notes, **Update & Restart** to install, or Escape to dismiss. Downloads are checked against the release asset’s SHA-256 digest from GitHub.

- Debian and RPM packages use `pkexec` for desktop authorization and install with `dpkg` or `rpm`.
- Writable AppImages are replaced in place. For tarball installs in `~/.local/bin`, only the launcher executable is replaced.
- Other installs, including Arch packages and source builds, show **View Release** for manual updates. After upgrading manually, quit the old process with `klauncher --quit` and start klauncher again.

## First run

Open klauncher from the application menu, or run the AppImage, once. The first run does the following and shows the result at the bottom of the window:

- It starts klauncher in the background at login (`~/.config/autostart/io.github.khurrambhutto.klauncher.desktop`), so Alt+Space opens the window without a cold start.
- It sets up Alt+Space, depending on the desktop:

| Desktop | What the first run does |
| --- | --- |
| GNOME (Wayland and X11) | Adds a custom keyboard shortcut that runs `klauncher --toggle`. If an existing custom shortcut already runs klauncher, it keeps that shortcut's key. GNOME binds Alt+Space to the window menu by default, so setup removes that one binding and records it. |
| KDE Plasma 5.27+ and other desktops with the GlobalShortcuts portal | Asks the desktop for an Alt+Space shortcut through the XDG desktop portal. The desktop shows a dialog to confirm or change it. The portal shortcut works while klauncher runs, which the login entry provides. |
| Hyprland, Sway, i3, niri | Shows the line to add to the compositor configuration, such as `bind = ALT, space, exec, klauncher --toggle` for Hyprland. klauncher does not edit compositor configuration files. |
| Other desktops | Shows the command to bind in the desktop's keyboard settings: `klauncher --toggle`. |

Setup runs once. To run it again, for example after moving the AppImage, run `klauncher --setup`. To undo everything it changed, including the GNOME window-menu binding, run `klauncher --remove-setup`. Run that before uninstalling the package. The AppImage records its own file path, so move it to a permanent location before the first run.

## Use

Type an application name, use Up and Down to select a result, and press Enter to open it. The window hides as soon as you press Enter; if the application cannot start, it reopens with the error at the bottom left. Escape clears the search, and a second Escape hides the window. Clicking or switching to another window also hides it. The process keeps running after the window hides. Ctrl+Q quits the process. The application list updates automatically when desktop entries are installed, changed, or removed, even while the window is hidden.

```sh
klauncher --toggle          # show or hide the window, starting klauncher if needed
klauncher --query terminal  # show the window with a search
klauncher --background      # start without a window, as the login entry does
klauncher --hide
klauncher --status          # JSON: backend, window state, focus, query, setup
klauncher --quit
klauncher --list [QUERY]    # JSON list of matching applications, without a window
```

`--status` reports the actual backend, window activation state, internal input focus, current query, selected result, and setup state. Internal input focus can be true while the compositor denies window activation. `launch_error` describes the last application launch failure; command errors use `error` and a nonzero exit code.

## Build from source

The build uses the Rust toolchain pinned in `rust-toolchain.toml` and needs the development packages for GLib, xkbcommon, XCB, Wayland, fontconfig, FreeType, and Vulkan. On Ubuntu:

```sh
sudo apt install build-essential clang pkg-config libglib2.0-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libxcb1-dev libwayland-dev libfontconfig-dev libfreetype-dev libvulkan-dev
cargo build --release --locked
./target/release/klauncher
```

The debug build (`cargo build --locked`) compiles faster but opens its window several times more slowly. Set `KLAUNCHER_SKIP_SETUP=1` when running development builds that should not change desktop settings.

The application uses native Wayland when the environment names a Wayland display. To test the X11 backend under a Wayland desktop, quit the running instance and run `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET ./target/release/klauncher`. This tests XWayland; a native Xorg desktop remains a separate test target.

## Releases

Pushing a tag such as `v0.1.0` runs [the release workflow](.github/workflows/release.yml). It builds on Ubuntu 22.04 for x86_64 and aarch64, then publishes the `.deb`, `.rpm`, AppImage, tarball, and checksums to a GitHub release. The tag must match the version in `Cargo.toml`. Running the workflow manually builds the packages as workflow artifacts without publishing.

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
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

See [development status](docs/development.md) for verified behavior and remaining platform work.
