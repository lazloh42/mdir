<p align="center">
  <img src="assets/Explorer_Panels.ico" alt="Explorer Panels icon" width="128">
</p>

<h1 align="center">Explorer Panels</h1>

<p align="center">A small, multi-panel, tabbed file manager for Windows, written in Rust.</p>

<p align="center">
  <a href="https://github.com/lazloh42/mdir/releases/latest"><b>Download the latest release</b></a>
</p>

## Features

- **1 to 4 panels** in 12 layouts, picked from the Layout menu or the buttons at the right of the menu bar
- **Tabs in every panel**
- **The real Windows file view** in each tab, with copy and paste, drag and drop, rename, delete and context menus
- **View options:** icon sizes, list, details, tiles, content, sorting, grouping and full screen
- **Themes:** Auto (current Windows setting), Light, Dark, built-in color themes, and import/export of your own
- **File colors:** custom themes can color folders and file types
- **Remembers your last layout**

## Using it

| To do this | Use |
| --- | --- |
| New tab | Double-click the empty space beside the tabs, or `Ctrl+T` |
| Close a tab | Double-click the tab, or `Ctrl+W` |
| Edit the address | `F6`, or double-click the address bar to select it all |
| Back / Forward | Side mouse buttons, or `Alt+Left` / `Alt+Right` |
| Up | `Alt+Up` |
| Copy selection to the next panel | `Ctrl+Shift+C` |
| Move selection to the next panel | `Ctrl+Shift+V` |
| Next tab in the panel | `Ctrl+Tab` |
| Previous tab in the panel | `Ctrl+Shift+Tab` |
| Next panel | `Tab` |
| Previous panel | `Shift+Tab` |
| Refresh | `F5` |
| Full screen | `F11` |

- Optional Shortcut bar, enable/disable from view menu.
| --- | --- |
| Add a shortcut | `Ctrl+Shift+D`, or right-click a tab |
| Open a shortcut | Click it (middle-click for a new tab) |
| Remove a shortcut | Right-click it |

## Custom themes

A theme is a small text file ending in `.theme`. Start from [`themes/example.theme`](themes/example.theme), edit the colors, then choose **Theme > Import theme...**.

## Building

You need Windows, [Rust](https://rustup.rs) and Visual Studio with the C++ build tools.

```
cargo build --release
```

The program is written to `target\release\explorer_panels.exe`.

The `hardened` feature, which turns on extra process protections, is enabled by default. To build without it:

```
cargo build --release --no-default-features
```

## Releasing

Raise `version` in `Cargo.toml`, commit and push to `master`. GitHub Actions builds the program and publishes a release, using the commit messages as the release notes.

## License

See [LICENSE](LICENSE).
