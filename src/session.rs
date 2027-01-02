//! The layout file: panels, tabs, folders and columns. Plain, safe Rust with no
//! Windows calls.
#![forbid(unsafe_code)]

/// Anything larger is rejected.
pub const MAX_FILE: u64 = 64 * 1024;
pub const PANELS: usize = 4;
const MAX_TABS: usize = 30;
const MAX_COLUMNS: usize = 64;
const HEADER: &str = "explorer-panels-layout=1";
const PROFILE: &str = "%USERPROFILE%";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Column {
    pub set: u128,
    pub id: u32,
    pub width: u32,
}

impl Column {
    pub fn write(&self) -> String {
        format!("{:032x} {} {}", self.set, self.id, self.width)
    }

    pub fn parse(text: &str) -> Option<Column> {
        let mut parts = text.split_whitespace();
        let set = u128::from_str_radix(parts.next()?, 16).ok()?;
        let id = parts.next()?.parse().ok()?;
        let width: u32 = parts.next()?.parse().ok()?;
        Some(Column { set, id, width: width.min(4000) })
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Panel {
    pub tabs: Vec<String>,
    pub active: usize,
    pub columns: Vec<Column>,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Session {
    pub layout: usize,
    pub panels: [Panel; PANELS],
}

impl Session {
    pub fn write(&self) -> String {
        let mut text = format!("{HEADER}\r\nlayout={}\r\n", self.layout);
        for (i, panel) in self.panels.iter().enumerate() {
            text += &format!("panel={i}\r\nactive={}\r\n", panel.active);
            for tab in &panel.tabs {
                text += &format!("tab={tab}\r\n");
            }
            for column in &panel.columns {
                text += &format!("column={}\r\n", column.write());
            }
        }
        text
    }

    pub fn parse(text: &str) -> Result<Session, String> {
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        if lines.next().map(str::trim) != Some(HEADER) {
            return Err("That is not an Explorer Panels layout file.".into());
        }
        let mut session = Session::default();
        let mut panel = 0;
        for (number, line) in lines.enumerate() {
            if line.trim().is_empty() || line.starts_with(';') {
                continue;
            }
            let bad = || format!("Line {} of the layout file is not valid.", number + 2);
            let (key, value) = line.split_once('=').ok_or_else(bad)?;
            let number = || value.trim().parse::<usize>().map_err(|_| bad());
            let current = &mut session.panels[panel];
            match key {
                "layout" => session.layout = number()?,
                "panel" => panel = Some(number()?).filter(|&p| p < PANELS).ok_or_else(bad)?,
                "active" => current.active = number()?,
                "tab" if current.tabs.len() < MAX_TABS => current.tabs.push(value.to_string()),
                "column" if current.columns.len() < MAX_COLUMNS => {
                    current.columns.push(Column::parse(value).ok_or_else(bad)?)
                }
                _ => return Err(bad()),
            }
        }
        Ok(session)
    }
}

/// Write folders under your user folder so that they work for another user name.
pub fn to_portable(path: &str, profile: &str) -> String {
    let n = profile.len();
    let under = n > 0
        && path.get(..n).is_some_and(|start| start.eq_ignore_ascii_case(profile))
        && matches!(path.as_bytes().get(n), None | Some(b'\\'));
    if under {
        format!("{PROFILE}{}", &path[n..])
    } else {
        path.to_string()
    }
}

pub fn from_portable(path: &str, profile: &str) -> String {
    match path.strip_prefix(PROFILE) {
        Some(rest) => format!("{profile}{rest}"),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut session = Session { layout: 3, ..Default::default() };
        session.panels[1] = Panel {
            tabs: vec![r"C:\work".into(), r"D:\a = b".into()],
            active: 1,
            columns: vec![Column { set: 0xB725_F130, id: 10, width: 250 }],
        };
        assert_eq!(Session::parse(&session.write()), Ok(session));
    }

    #[test]
    fn rejects_other_files() {
        assert!(Session::parse("mode=custom").is_err());
        assert!(Session::parse("explorer-panels-layout=1\npanel=9").is_err());
    }

    #[test]
    fn user_folder_moves_between_computers() {
        let saved = to_portable(r"c:\users\ann\Docs", r"C:\Users\Ann");
        assert_eq!(saved, r"%USERPROFILE%\Docs");
        assert_eq!(from_portable(&saved, r"D:\Users\Bob"), r"D:\Users\Bob\Docs");
        assert_eq!(to_portable(r"C:\Users\Anna", r"C:\Users\Ann"), r"C:\Users\Anna");
    }
}
