//! Theme data and the `.theme` file format. Plain, safe Rust with no Windows calls.
#![forbid(unsafe_code)]

/// Theme files are tiny; anything larger is rejected on import.
pub const MAX_FILE: u64 = 4096;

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

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub mode: Mode,
    pub custom: Colors,
}

impl Default for Theme {
    fn default() -> Self {
        Theme { mode: Mode::Auto, custom: DARK }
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

    /// Parse `key=value` lines. Unknown keys and bad values are errors.
    pub fn parse(text: &str) -> Result<Theme, String> {
        let mut theme = Theme { mode: Mode::Custom, custom: DARK };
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
                _ => return Err(bad()),
            }
        }
        Ok(theme)
    }

    /// Write a theme in the format `parse` reads.
    pub fn write(mode: Mode, c: Colors) -> String {
        let mode = match mode {
            Mode::Auto => "auto",
            Mode::Light => "light",
            Mode::Dark => "dark",
            Mode::Custom => "custom",
        };
        format!(
            "; Explorer Panels theme. Colours are #RRGGBB.\r\nmode={mode}\r\ndark={}\r\n\
             window=#{:06X}\r\nsurface=#{:06X}\r\ntext=#{:06X}\r\naccent=#{:06X}\r\nborder=#{:06X}\r\n",
            c.dark, rgb(c.window), rgb(c.surface), rgb(c.text), rgb(c.accent), rgb(c.border),
        )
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
        let t = Theme::parse(&Theme::write(Mode::Custom, LIGHT)).unwrap();
        assert_eq!((t.mode, t.custom), (Mode::Custom, LIGHT));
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
