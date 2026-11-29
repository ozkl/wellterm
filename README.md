# wellterm

A fast, self-contained terminal emulator written in Rust.

![wellterm screenshot](docs/screenshot.png)

- **One executable.** The font is embedded and there's nothing to install next to it.
  The Linux binary only links against libc; X11/Wayland and the GPU driver are loaded at runtime.
- **Solid terminal core.** VT parsing, scrollback and PTY handling come from
  [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal), the battle-tested core of
  Alacritty (also used by Zed's terminal).
- **egui UI.** Rendering, tabs and menus are drawn with [egui](https://github.com/emilk/egui),
  not native widgets, so it looks the same on every platform.
- **JetBrains Mono** and **Noto Color Emoji** built in, with fallback to the system's installed fonts
  for CJK and other scripts.

## Features

- xterm-256color + truecolor, bold/italic/underline/strikethrough/dim/inverse
- Tabs in the window (not OS tabs), titles follow the running program (OSC 0/2)
- Mouse selection (drag, double-click word, triple-click line), scrollback with the wheel
- Right-click menu: Copy, Paste, Select All, New Tab, Close Tab, Settings
- Settings window with live preview that saves to the config file
- Mouse reporting for TUI apps (vim, htop, tmux…); hold **Shift** to select text anyway
- Bracketed paste, OSC 52 clipboard writes, Alt-as-Meta, application cursor keys
- Color emoji, including flags, skin tones and ZWJ sequences (👨‍👩‍👧)
- Zoom in/out

## Keyboard shortcuts

On Linux and Windows, app shortcuts use **Ctrl+Shift** so plain Ctrl keys still reach the shell.
On macOS they use **⌘**.

| Action | Linux / Windows | macOS |
|---|---|---|
| Copy | Ctrl+Shift+C | ⌘C |
| Paste | Ctrl+Shift+V, Shift+Insert | ⌘V |
| Select all | Ctrl+Shift+A | ⌘A |
| New tab | Ctrl+Shift+T | ⌘T |
| Close tab | Ctrl+Shift+W | ⌘W |
| Settings | Ctrl+Shift+, | ⌘, |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+PgDn / Ctrl+PgUp, Ctrl+Shift+] / [ | ⌘] / ⌘[ |
| Scroll a page | Shift+PgUp / Shift+PgDn | Shift+PgUp / Shift+PgDn |
| Zoom in / out / reset | Ctrl+= / Ctrl+Shift+- / Ctrl+0 | ⌘= / ⌘- / ⌘0 |

Middle-click on a tab closes it, and so does exiting the shell. The window closes with its last tab.

## Building

You only need a stable Rust toolchain (1.85+, edition 2024):

```sh
cargo build --release
./target/release/wellterm
```

The release binary is at `target/release/wellterm` (`wellterm.exe` on Windows). Copy it anywhere.

The embedded color emoji font adds about 5 MB. To leave it out and use the system's emoji font
instead (Segoe UI Emoji, Apple Color Emoji, or Noto Color Emoji on most Linux desktops):

```sh
cargo build --release --no-default-features
```

### Linux user install

Run `scripts/install-linux.sh` from the checkout to build the release binary and
install it in `~/.local/bin` without root privileges. The script also installs
the Wellterm application launcher and icons under `$XDG_DATA_HOME` (default
`~/.local/share`). Launch Wellterm from the applications menu, or run `wellterm`
with `~/.local/bin` on your `PATH`. Rerun the script to update.

### macOS app bundle

```sh
scripts/bundle-macos.sh               # target/bundle/wellterm.app for this Mac
scripts/bundle-macos.sh --universal   # one app for Apple Silicon + Intel
scripts/bundle-macos.sh --dmg         # also build a .dmg with an Applications link
```

The app is ad-hoc signed for local use; set `SIGN_IDENTITY` to a Developer ID to sign it for
distribution, and `BUNDLE_ID` to change the bundle identifier.

wellterm starts your login shell (`$SHELL`, or the passwd entry; `cmd.exe` on Windows) with
`TERM=xterm-256color`.

### Linux runtime requirements

These are the same as any desktop GUI app, and are present on every desktop install:
an X11 or Wayland session, `libxkbcommon` (+ `libxkbcommon-x11` on X11) and an OpenGL driver (Mesa or vendor).

## Configuration

The easiest way is the **Settings** window: right-click → *Settings…* (or Ctrl+Shift+, / ⌘,).
Changes show up in the terminal right away; **Save** writes them to the config file and
**Cancel** (or closing the window) puts back what was saved.

Settings live in an optional JSON file that you can also edit by hand. Changes apply while
wellterm runs; just save the file.

| OS | Location |
|---|---|
| Linux / macOS | `$XDG_CONFIG_HOME/wellterm/config.json`, else `~/.config/wellterm/config.json` |
| Windows | `%APPDATA%\wellterm\config.json` |

`--config <path>` or the `WELLTERM_CONFIG` environment variable override the location, and
`wellterm --help` prints the path it uses. Every field is optional. Start from the defaults with:

```sh
mkdir -p ~/.config/wellterm && wellterm --print-config > ~/.config/wellterm/config.json
```

Example:

```json
{
  "font_size": 15,
  "window_padding": { "x": 12, "y": 8 },
  "colors": {
    "background": "#1e1e2e",
    "foreground": "#cdd6f4",
    "cursor": "#f5e0dc"
  },
  "bell": { "flash": true, "duration_ms": 150 },
  "allow_title_change": true
}
```

| Key | Default | Description |
|---|---|---|
| `font_size` | `14` | Font size in points. Ctrl+0 / ⌘0 resets zoom to this. |
| `window_padding` | `{ "x": 6, "y": 6 }` | Space between the window edges and the text. A single number sets both. |
| `colors.foreground` / `colors.background` | dark theme | Default text and background colors, as `"#rrggbb"`. |
| `colors.cursor` | `#f0c674` | Cursor color (also the active tab's accent). |
| `colors.selection_background` / `colors.selection_foreground` | | Colors of selected text. |
| `colors.palette` | built-in | The 16 ANSI colors: black, red, green, yellow, blue, magenta, cyan, white, then the bright versions. A shorter list overrides only the first entries. |
| `bell.flash` | `true` | Flash the terminal when a program rings the bell (`\a`). A bell in a background tab marks the tab with 🔔. |
| `bell.duration_ms` | `150` | How long the flash takes to fade out. |
| `bell.color` | foreground | Flash color. |
| `allow_title_change` | `true` | Let programs set the tab/window title (OSC 0/2). |
| `allow_clipboard_write` | `true` | Let programs copy to the clipboard (OSC 52). Programs can never read the clipboard. |
| `scrollback_lines` | `10000` | History kept per tab. |
| `cursor_style` | `"block"` | `"block"`, `"beam"` or `"underline"`. Programs can still change it. |
| `bold_is_bright` | `true` | Show bold text in bright colors. |
| `shell` | login shell | `{ "program": "/bin/zsh", "args": ["-l"] }`. Used for new tabs. |

Mistakes in the file (bad JSON, unknown keys, invalid colors) show as a red banner at the bottom
of the window with the line and column, and wellterm keeps the last working settings.

## Known limitations

- No input-method (IME) composition yet.
- No inline images (kitty graphics / sixel) or ligatures.
- Emoji in a multi-codepoint sequence (families, flags) are drawn as one glyph, but the shell
  still reserves columns for every part, so a gap follows them. Text symbols made emoji with
  VS16 (❤️, ⚠️) take one column and can overlap the next cell.

## Icon

The icon (`assets/icon/`) is original artwork made for wellterm and shares its MIT license:
looking down into a well, a glossy teal water surface inside a stone rim with a shell prompt
floating on it. `wellterm.svg` is the full design and `wellterm-small.svg` a simplified one for
16–32 px. The PNGs in `assets/icon/png` are rendered from them, for example with
[resvg](https://github.com/linebender/resvg): `resvg -w 512 -h 512 assets/icon/wellterm.svg out.png`.

## Project layout

| File | Purpose |
|---|---|
| `src/main.rs` | Command line, window setup |
| `src/config.rs` | JSON config file, defaults, file watching |
| `src/settings.rs` | Settings window |
| `src/app.rs` | Tabs, keyboard/mouse handling, context menu |
| `src/terminal.rs` | A session: PTY + `alacritty_terminal::Term` |
| `src/render.rs` | Paints the cell grid with egui |
| `src/input.rs` | Keys/mouse → xterm escape sequences |
| `src/colors.rs` | Color palette |
| `src/fonts.rs` | Embedded fonts (JetBrains Mono, Noto Color Emoji) |

## License

MIT, see [LICENSE](LICENSE). Bundled third-party components and their licenses are listed in
[THIRD_PARTY.md](THIRD_PARTY.md).
