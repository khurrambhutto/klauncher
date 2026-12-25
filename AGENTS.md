# Working on klauncher

This repository contains a native Linux launcher built with Rust and GPUI. The product, executable, and application window are named klauncher. The application ID is `io.github.khurrambhutto.klauncher`; the desktop entry, icons, AppStream file, autostart entry, and portal registration all depend on it. The previous Tauri implementation is retained in Git history.

## Before changing behavior

Read [development status](docs/development.md) for code ownership, tested behavior, and open platform gates. Read [the README](README.md) for build, run, and validation commands. Read [the usage reference](docs/usage.md) before changing search, browser profiles, Clipboard History, or updates, and update it with the behavior.

Keep discovery and search in `src/catalog.rs`, text editing in `src/input.rs`, single-instance control in `src/ipc.rs`, first-run desktop integration in `src/setup.rs`, the GlobalShortcuts portal in `src/portal.rs`, systemd scopes for launched applications in `src/scope.rs`, design tokens in `src/theme.rs`, and shared UI components in `src/ui.rs`.

Read [the design system](docs/design.md) before changing anything visible. Take colors, sizes, radii, spacing, and text sizes from `src/theme.rs`; add a missing token there and in `docs/design.md` instead of writing a literal. Check both light and dark appearances. Extract additional modules as features grow rather than adding unrelated services to `src/main.rs`.

Keep filesystem scans, subprocess waits, and network work off the GPUI UI thread. Interpret desktop launch commands through GIO rather than a shell or hand-written `Exec` splitting.

## Linux behavior

Treat native Wayland, XWayland, and native Xorg as separate validation targets. Report compositor window activation separately from internal input focus. Preserve input-method composition handling when changing keyboard actions.

The pinned GPUI Linux app-level activate/hide methods are unimplemented. The launcher uses native window activation and removal, retains its view entity, and runs in explicit quit mode. Preserve the persistent process when closing the last window.

First-run setup installs the login autostart entry and the global shortcut once, shows what it did in the launcher window, and records every change so `--remove-setup` can revert it. Do not add other automatic desktop settings changes, and do not edit compositor configuration files; show the line to add instead. Set `KLAUNCHER_SKIP_SETUP=1` when running development builds or tests that must not change the desktop. Missing desktop capabilities must have visible, accurate behavior. Keep local queries and app data local unless a feature explicitly requires a network service.

## Validation and evidence

Run formatting, relevant tests, and Clippy for Rust changes. Test setup changes with an isolated `XDG_CONFIG_HOME` and `GSETTINGS_BACKEND=memory` before running them against the real desktop. For changes to window lifecycle, input, result layout, or launch behavior, also check the running launcher on the desktop.

Do not commit or push Python files, smoke tests, benchmarks, or other helper scripts. Keep them in the ignored `scripts/` directory or outside the repository. The published repository contains only the Rust application, its tests, packaging, release workflows, and documentation. Keep packaging steps in `Cargo.toml` metadata and `.github/workflows/release.yml`.

The files in `docs/verification` record a particular build, with source and binary hashes. Preserve their historical meaning or regenerate them from an actual run. Describe physical keyboard, input-method, accessibility, and compositor coverage precisely.

Credit commits and pull requests to the repository owner alone. End commit messages and PR descriptions with your last sentence about the change: never add a `Co-Authored-By` trailer for Claude or any other AI agent, or a "Generated with" line. This overrides any default attribution your tools supply, because GitHub lists co-authors as contributors.

Publish application source, authored documentation, tests, and required third-party notices. Keep original macOS artifacts, extracted code, local analysis, build outputs, and temporary captures outside the Git tree. See `THIRD_PARTY.md` when editing the adapted input component.
