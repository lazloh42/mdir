//! Theme data and the `.theme` file format. Plain, safe Rust with no Windows calls.
#![forbid(unsafe_code)]

/// Theme files are tiny; anything larger is rejected on import.
pub const MAX_FILE: u64 = 4096;

/// Themes built into the program: (menu name, file contents).
/// To add one, put a `.theme` file in the `themes` folder and add a line here.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("Solarized Dark", include_str!("../themes/solarized-dark.theme")),
    ("Nord", include_str!("../themes/nord.theme")),
    ("Paper", include_str!("../themes/paper.theme")),
    ("Solarized Light", include_str!("../themes/solarized-light.theme")),
    ("Dracula", include_str!("../themes/dracula.theme")),
    ("Gruvbox Dark", include_str!("../themes/gruvbox-dark.theme")),
    ("Gruvbox Light", include_str!("../themes/gruvbox-light.theme")),
    ("One Dark", include_str!("../themes/one-dark.theme")),
    ("Catppuccin Mocha", include_str!("../themes/catppuccin-mocha.theme")),
    ("Catppuccin Latte", include_str!("../themes/catppuccin-latte.theme")),
    ("Tokyo Night", include_str!("../themes/tokyo-night.theme")),
    ("Example", include_str!("../themes/example.theme")),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Auto,
    Light,
    Dark,
    Custom,
}

/// Colours as 0x00BBGGRR, the layout Windows uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Colors {
    pub dark: bool,   // dark title bar and scroll bars
    pub window: u32,  // gaps, menu and tab strip
    pub surface: u32, // file list, address bar, active tab
    pub text: u32,
    pub accent: u32,  // active tab marker and menu highlight
    pub border: u32,
}

const fn rgb(v: u32) -> u32 {
    (v >> 16) | (v & 0x00FF00) | ((v & 0xFF) << 16)
}

pub const LIGHT: Colors = Colors {
    dark: false,
    window: rgb(0xF0F0F0),
    surface: rgb(0xFFFFFF),
    text: rgb(0x1B1B1B),
    accent: rgb(0x0067C0),
    border: rgb(0xCCCCCC),
};

pub const DARK: Colors = Colors {
    dark: true,
    window: rgb(0x202020),
    surface: rgb(0x2B2B2B),
    text: rgb(0xF0F0F0),
    accent: rgb(0x2F6FB0),
    border: rgb(0x454545),
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Theme {
    pub mode: Mode,
    pub custom: Colors,
    /// Text colour for folders, if the theme sets one.
    pub folders: Option<u32>,
    /// (lower-case extension, text colour).
    pub files: Vec<(String, u32)>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme { mode: Mode::Auto, custom: DARK, folders: None, files: Vec::new() }
    }
}

impl Theme {
    /// The colours to draw with, given the current Windows app setting.
    pub fn colors(&self, windows_is_dark: bool) -> Colors {
        match self.mode {
            Mode::Light => LIGHT,
            Mode::Dark => DARK,
            Mode::Custom => self.custom,
            Mode::Auto if windows_is_dark => DARK,
            Mode::Auto => LIGHT,
        }
    }

    /// The text colour for one entry. File colours belong to custom themes.
    pub fn color_for(&self, name: &str, is_folder: bool) -> Option<u32> {
        if self.mode != Mode::Custom {
            return None;
        }
        if is_folder {
            return self.folders;
        }
        let (_, ext) = name.rsplit_once('.')?;
        let ext = ext.to_lowercase();
        self.files.iter().find(|(e, _)| *e == ext).map(|&(_, c)| c)
    }

    /// Does any entry get its own colour?
    pub fn has_file_colors(&self) -> bool {
        self.mode == Mode::Custom && (self.folders.is_some() || !self.files.is_empty())
    }

    /// Parse `key=value` lines. Unknown keys and bad values are errors.
    pub fn parse(text: &str) -> Result<Theme, String> {
        let mut theme = Theme { mode: Mode::Custom, ..Theme::default() };
        for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let bad = || format!("Line {} of the theme is not valid.", number + 1);
            let (key, value) = line.split_once('=').ok_or_else(bad)?;
            let value = value.trim();
            let c = &mut theme.custom;
            match key.trim() {
                "mode" => {
                    theme.mode = match value {
                        "auto" => Mode::Auto,
                        "light" => Mode::Light,
                        "dark" => Mode::Dark,
                        "custom" => Mode::Custom,
                        _ => return Err(bad()),
                    }
                }
                "dark" => c.dark = value.parse().map_err(|_| bad())?,
                "window" => c.window = color(value).ok_or_else(bad)?,
                "surface" => c.surface = color(value).ok_or_else(bad)?,
                "text" => c.text = color(value).ok_or_else(bad)?,
                "accent" => c.accent = color(value).ok_or_else(bad)?,
                "border" => c.border = color(value).ok_or_else(bad)?,
                "folders" => theme.folders = Some(color(value).ok_or_else(bad)?),
                key if key.starts_with("files.") => {
                    let colour = color(value).ok_or_else(bad)?;
                    for ext in key["files.".len()..].split(',') {
                        let ext = ext.trim().trim_start_matches('.').to_lowercase();
                        if ext.is_empty() {
                            return Err(bad());
                        }
                        theme.files.push((ext, colour));
                    }
                }
                _ => return Err(bad()),
            }
        }
        Ok(theme)
    }

    /// Write a theme in the format `parse` reads.
    pub fn write(&self) -> String {
        let c = self.custom;
        let mode = match self.mode {
            Mode::Auto => "auto",
            Mode::Light => "light",
            Mode::Dark => "dark",
            Mode::Custom => "custom",
        };
        let mut out = format!(
            "; Explorer Panels theme. Colours are #RRGGBB.\r\nmode={mode}\r\ndark={}\r\n\
             window=#{:06X}\r\nsurface=#{:06X}\r\ntext=#{:06X}\r\naccent=#{:06X}\r\nborder=#{:06X}\r\n",
            c.dark, rgb(c.window), rgb(c.surface), rgb(c.text), rgb(c.accent), rgb(c.border),
        );
        if let Some(folders) = self.folders {
            out += &format!("folders=#{:06X}\r\n", rgb(folders));
        }
        // Extensions that share a colour go on one line.
        for group in self.files.chunk_by(|a, b| a.1 == b.1) {
            let names: Vec<&str> = group.iter().map(|(e, _)| e.as_str()).collect();
            out += &format!("files.{}=#{:06X}\r\n", names.join(","), rgb(group[0].1));
        }
        out
    }
}

fn color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for (name, text) in BUILT_IN {
            let t = Theme::parse(text).expect(name);
            assert_eq!(Theme::parse(&t.write()).unwrap(), t);
        }
    }

    #[test]
    fn built_in_themes_fit_and_list_each_extension_once() {
        for (name, text) in BUILT_IN {
            assert!(text.len() as u64 <= MAX_FILE, "{name}");
            let t = Theme::parse(text).expect(name);
            let mut seen = std::collections::HashSet::new();
            for (ext, _) in &t.files {
                assert!(seen.insert(ext), "{name}: {ext}");
            }
        }
    }

    #[test]
    fn file_colours() {
        let t = Theme::parse("folders=#000001\nfiles.rs,.TOML=#000002").unwrap();
        assert_eq!(t.color_for("src", true), t.folders);
        assert_eq!(t.color_for("Cargo.toml", false), Some(0x020000));
        assert_eq!(t.color_for("MAIN.RS", false), Some(0x020000));
        assert_eq!(t.color_for("rs", false), None);
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["text=red", "text=#12345", "text=#+12345", "nope=1", "mode=x", "junk"] {
            assert!(Theme::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn colour_order_is_windows_order() {
        assert_eq!(color("#112233"), Some(0x332211));
    }
}
