<div align="center">

<img src="packaging/icons/hicolor/256x256/apps/io.github.khurrambhutto.klauncher.png" alt="" width="128" height="128">

# klauncher

A native Linux application launcher built with Rust and GPUI.

</div>

Press Alt+Space, type part of an application's name, and press Enter to open it.

![klauncher showing the application list in the dark appearance](docs/screenshot.png)

- **Search that tolerates mistakes.** Initials (`vsc`), letters in order (`ffx`), typos, and your own aliases all find the application. Results adapt to what you open.
- **Browser profiles.** Open Chrome, Firefox, Brave, Zen and other browsers in a chosen profile, and set a preferred one.
- **Clipboard History.** Search and reuse copied text, links, colors, images and files. Recording is off until you enable it, and saved history is encrypted.
- **Local.** Searches, launch history and clips stay on your machine. The only network requests are update checks and downloads from GitHub.
- **Separate applications.** With systemd, each launched application runs in its own scope, so it stays open if klauncher stops and its memory is counted separately.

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

Up and Down select a result and Enter opens it. Escape clears the search, then hides the window. klauncher stays running in the background.

| Shortcut | Action |
| --- | --- |
| Ctrl+K | Actions for the selected application: favorite, alias, hide and more, each with its shortcut |
| Ctrl+Enter | Choose a profile for the selected browser |
| Ctrl+Shift+V | Open Clipboard History |
| Ctrl+U | Show an available update |
| Ctrl+Q | Quit the process |

[Using klauncher](docs/usage.md) has the full reference:

- [Search and shortcuts](docs/usage.md#search-and-shortcuts): every shortcut, match sensitivity, aliases, and where preferences and launch history are stored
- [Browser profiles](docs/usage.md#browser-profiles): supported browsers and preferred profiles
- [Clipboard History](docs/usage.md#clipboard-history): desktop support, GNOME setup, privacy, limits and encryption. Read it before you enable recording.
- [Updates](docs/usage.md#updates): what **Update & Restart** does for each package type

### Command line

```sh
klauncher --toggle            # show or hide the window, starting klauncher if needed
klauncher --query terminal    # show the window with a search
klauncher --clipboard         # open Clipboard History
klauncher --clipboard-toggle  # show or hide Clipboard History
klauncher --clipboard-pause   # pause recording in a running instance
klauncher --clipboard-resume
klauncher --background        # start without a window, as the login entry does
klauncher --hide
klauncher --status            # JSON: backend, window state, focus, query, setup
klauncher --quit
klauncher --list [QUERY]      # JSON list of matching applications, without a window
klauncher --setup             # repeat the first-run setup
klauncher --remove-setup      # undo everything setup changed
```

## Build from source

The build uses the Rust toolchain pinned in `rust-toolchain.toml` and needs the development packages for GLib, xkbcommon, XCB, Wayland, fontconfig, FreeType, and Vulkan. On Ubuntu:

```sh
sudo apt install build-essential clang pkg-config libglib2.0-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libxcb1-dev libwayland-dev libfontconfig-dev libfreetype-dev libvulkan-dev
cargo build --release --locked
./target/release/klauncher
```

The debug build (`cargo build --locked`) compiles faster but opens its window several times more slowly. Set `KLAUNCHER_SKIP_SETUP=1` when running development builds that should not change desktop settings. Use a temporary `XDG_STATE_HOME` to keep test launches and preferences separate from your regular search history.

The application uses native Wayland when the environment names a Wayland display. To test the X11 backend under a Wayland desktop, quit the running instance and run `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET ./target/release/klauncher`. This tests XWayland; a native Xorg desktop remains a separate test target.

## Validate changes

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

## Documentation

- [Using klauncher](docs/usage.md): behavior of each feature, for users and for anyone changing it
- [Development status](docs/development.md): code ownership, tested behavior, open platform gates, show latency and the release process
- [Design system](docs/design.md): rules and tokens for anything visible
- [Third-party notices](THIRD_PARTY.md)

klauncher is released under the [MIT license](LICENSE).
