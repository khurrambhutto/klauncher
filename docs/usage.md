# Using klauncher

The full reference for each feature. [The README](../README.md) covers installing, the first run and everyday use.

- [Window behavior](#window-behavior)
- [Search and shortcuts](#search-and-shortcuts)
- [Browser profiles](#browser-profiles)
- [Clipboard History](#clipboard-history)
- [Status output](#status-output)
- [Updates](#updates)

## Window behavior

Type an application name, use Up and Down to select a result, and press Enter to open it. The window hides as soon as you press Enter; if the application cannot start, it reopens with the error at the bottom left. Escape clears the search, and a second Escape hides the window. Clicking or switching to another window also hides it. The process keeps running after the window hides. Ctrl+Q quits the process. The application list updates automatically when desktop entries are installed, changed, or removed, even while the window is hidden.

## Search and shortcuts

Type a name, initials like `vsc` for Visual Studio Code, or a few letters in order like `ffx` for Firefox. Case and Latin accents are ignored. You can combine terms in any order, including terms from a desktop entry’s generic name, keywords, executable or description. The result highlights the matching text. A second line shows matches outside the title.

Press **Ctrl+K** or click **Actions** to see the available commands. Use Up and Down to select an action, Enter to apply it, and Escape to go back.

| Shortcut | Action |
|---|---|
| Ctrl+F | Add or remove the selected application from Favorites |
| Ctrl+E | Set or edit the selected application's alias. Leave it blank to remove it |
| Ctrl+D | Hide the selected application from results |
| Ctrl+I | Show hidden applications and restore one with Enter |
| Ctrl+H | Recall a previous search. Up at the top of an empty search also opens history |
| Ctrl+S | Choose Strict, Balanced or Broad matching |
| Ctrl+Shift+C | Copy the query to the clipboard |

Each application can have one unique alias, up to 128 bytes. Spaces are allowed. For example, you could assign `work mail` to your email client.

**Balanced** is the default. It accepts fuzzy names and aliases and corrects one insertion, deletion, substitution or adjacent swap in a whole word for terms of 4–64 characters containing a letter. Numeric terms skip spelling correction. **Strict** keeps contiguous matches and initials. **Broad** also accepts fuzzy metadata and typos in three-character terms. If nothing matches, press Enter to show all visible applications, change sensitivity, or copy the query. These actions work locally.

With an empty search, favorites come first, followed by suggestions based on recent and frequent launches. When you type, exact aliases and names take priority. Selecting an application teaches klauncher to prefer it for that query and, to a lesser extent, shorter prefixes. Only successful launches through klauncher count.

Preferences and launch counts are stored in `$XDG_STATE_HOME/klauncher/search.json` (normally `~/.local/state/klauncher/search.json`). History keeps the latest 100 distinct successful queries of up to 512 bytes. To forget searches, counts and recent selections, choose **Actions → Clear Search and Launch History…** and confirm. This keeps favorites, aliases, hidden applications and sensitivity. The window and `--list` use the same saved preferences and ranking.

## Browser profiles

Select a browser and press **Ctrl+Enter** or click **Profiles**. Type to filter profiles, use the arrow keys to select one, and press **Enter** to open it once. **Esc** restores your application search.

Press **Ctrl+P** on a profile to make it the preferred choice for that browser in klauncher. Regular **Enter** on the browser now opens that profile. Press **Ctrl+P** on the preferred profile again, or use **Actions → Clear Preferred Profile**, to restore the browser’s own behavior. If a saved profile disappears, klauncher reports an error so you can choose another.

The picker recognizes standard Linux installations of Helium, Google Chrome, Chromium, Brave, Edge, Vivaldi, Zen and Firefox, including Zen from Flatpak. Custom data directories and some package variants may not be detected. The picker reads local profile metadata when opened. Only the preferred profile’s name and identifier are saved per desktop entry in search preferences. Profile filters stay out of search history.

## Clipboard History

Search for **Clipboard History** in klauncher, press **Ctrl+Shift+V** in application search, or run `klauncher --clipboard`. Choose **Enable Clipboard History** to start. For a global shortcut, bind `klauncher --clipboard-toggle` in the desktop's keyboard settings. Choose an unused shortcut. klauncher leaves existing bindings alone.

| Desktop | Background recording |
| --- | --- |
| GNOME 50 on Wayland | In Clipboard History, choose **Install GNOME Extension**. If prompted, sign out and back in. Reopen Clipboard History and choose **Enable Extension**. An already active extension needs no setup. Disable or remove the companion in GNOME Extensions. |
| Other Wayland compositors | Uses `ext-data-control-v1` or `zwlr_data_control_manager_v1` if advertised. |
| X11 | Uses XFixes. XWayland may see only a subset of clipboard changes. |
| Manual capture | With Clipboard History open, press **Ctrl+Shift+V** to save current text explicitly. This also works without a background provider if the window has clipboard access. |

On GNOME 50, klauncher includes the extension and checks its state when Clipboard History opens. No separate download or terminal commands are needed. If user extensions are disabled system-wide, allow them in GNOME Extensions and choose **Check Again**. klauncher never changes the global extensions switch.

Type to search content, names and available source labels. Use ↑/↓ or click to preview a clip. **Enter** or double-click copies and closes the launcher. Paste in the destination with its normal shortcut. klauncher does not send keystrokes to other applications.

| Shortcut inside Clipboard History | Action |
| --- | --- |
| Ctrl+K | Actions for the selected clip, including pause and resume |
| Ctrl+P | Filter by text, link, email, color, image or files |
| Ctrl+. | Pin or unpin |
| Ctrl+E | Rename, or submit an empty name to remove the label |
| Ctrl+Space | Mark or unmark text. Enter copies marked items in marking order with line breaks. |
| Ctrl+Enter | Copy only the current clip and close |
| Ctrl+Delete | Delete one entry |
| Ctrl+Shift+Delete | Choose a time range or delete everything, including pins. Cancel is selected initially. |
| Escape | Back out of an action, clear filters and search, or return to applications |

**Formats and helpers.** Each entry saves one representation. The capture order prefers file URI lists, then PNG images, then UTF-8 text. File entries reference paths, so moving a file can break the reference. Restoring images or files requires `wl-copy` (wl-clipboard) on Wayland or `xclip` on X11. With Tesseract and English language data installed, use **Recognize Text with Tesseract** on a PNG. Extracted text becomes searchable and can be copied from Actions. Single-line text up to 4096 bytes supports **Edit and Copy**. Hex colors support **Copy RGB** and **Copy HEX**.

**Privacy.** Clipboard History can contain passwords, tokens and private files. It skips recognized sensitive MIME hints and common password manager window classes on GNOME. Window attribution is approximate and other desktops may provide no source. These checks cannot detect every secret. Pause recording for 5 minutes, 15 minutes, an hour or until you resume before copying sensitive data. Manual saves read the current text directly, without source or format exclusions. Clearing history leaves the system clipboard unchanged.

Unpinned clips expire after seven days. The limits are 500 entries and 100 MiB of content, with 1 MiB per text or file list and 10 MiB per PNG. Pins count toward these limits. History uses AES-256-GCM with a random key in the default Secret Service keyring. The encrypted file is `$XDG_STATE_HOME/klauncher/clipboard.v1` (normally under `~/.local/state`). Only recording or pause status and any resume time go in `clipboard.mode`. When the keyring or saved file cannot be opened, **Memory only** appears. The existing file is preserved and clearing that session affects only its in-memory clips. Set `KLAUNCHER_MEMORY_ONLY=1` to skip the keyring and disk history entirely. Clipboard text and clipboard queries are excluded from application search history and `--status`.

## Status output

`--status` reports the running version, actual backend, window activation state, internal input focus, current query, selected result, and setup state. It also shows the open menu, sensitivity and any search storage error. Internal input focus can be true while the compositor denies window activation. `launch_error` describes the last application launch failure; command errors use `error` and a nonzero exit code.

## Updates

klauncher checks GitHub for a newer stable release at startup, every four hours, and when you open the window if the last check was at least 10 minutes ago. Failed checks retry after 15 minutes, or sooner if you open the window. Checks use `curl` and send no searches or application list. Install `curl` if you use the AppImage or tarball.

When a release is available, click the circled arrow at the bottom left or press Ctrl+U. Choose **What’s New** to read the release notes, **Update & Restart** to install, or Escape to dismiss. Downloads are checked against the release asset’s SHA-256 digest from GitHub.

- Debian and RPM packages use `pkexec` for desktop authorization and install with `dpkg` or `rpm`.
- Writable AppImages are replaced in place. For tarball installs in `~/.local/bin`, only the launcher executable is replaced.
- Other installs, including Arch packages and source builds, show **View Release** for manual updates.

If a package manager or manual upgrade replaces the running executable, klauncher checks for the replacement every 10 seconds and restarts in the background once the window is hidden. This works for `/usr/bin/klauncher`, `/usr/local/bin/klauncher`, `~/.local/bin/klauncher` and AppImages replaced at the same path. Builds through 0.4.2 need one manual restart after an external upgrade. Run `klauncher --quit`, then start klauncher again.
