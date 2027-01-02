//! The saved shortcut list and its file format. Plain, safe Rust with no Windows calls.
#![forbid(unsafe_code)]

pub const MAX_SHORTCUTS: usize = 50;
/// Anything larger than this is not a file we wrote.
pub const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shortcut {
    pub name: String,
    pub path: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shortcuts {
    pub visible: bool,
    pub items: Vec<Shortcut>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Shortcuts { visible: true, items: Vec::new() }
    }
}

impl Shortcuts {
    /// Add a folder unless it is already listed or the list is full.
    pub fn add(&mut self, name: &str, path: &str) -> bool {
        // Tabs and line breaks separate fields in the file.
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let (name, path) = (clean(name), clean(path));
        let listed = self.items.iter().any(|s| s.path.to_lowercase() == path.to_lowercase());
        if listed || path.is_empty() || self.items.len() >= MAX_SHORTCUTS {
            return false;
        }
        self.items.push(Shortcut { name, path });
        true
    }

    /// `visible=...` followed by one `name<TAB>path` line each. Bad lines are skipped.
    pub fn parse(text: &str) -> Shortcuts {
        let mut all = Shortcuts::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some((name, path)) = line.split_once('\t') {
                all.add(name, path);
            } else if line.trim() == "visible=false" {
                all.visible = false;
            }
        }
        all
    }

    pub fn write(&self) -> String {
        let mut text = format!("visible={}\r\n", self.visible);
        for s in &self.items {
            text += &format!("{}\t{}\r\n", s.name, s.path);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut list = Shortcuts { visible: false, ..Default::default() };
        assert!(list.add("Work", r"C:\work"));
        assert!(list.add("This PC", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        assert_eq!(Shortcuts::parse(&list.write()), list);
    }

    #[test]
    fn no_duplicates_and_no_overflow() {
        let mut list = Shortcuts::default();
        assert!(list.add("a", r"C:\A"));
        assert!(!list.add("b", r"c:\a"));
        for i in 0..100 {
            list.add("n", &i.to_string());
        }
        assert_eq!(list.items.len(), MAX_SHORTCUTS);
    }

    #[test]
    fn damaged_file_is_ignored() {
        assert_eq!(Shortcuts::parse("nonsense\n\n"), Shortcuts::default());
    }
}
