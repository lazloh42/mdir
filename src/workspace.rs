//! Save the panels, tabs and folders to a file, and load them again.

use crate::session::{from_portable, to_portable, Session, MAX_FILE};
use crate::*;
use std::io::Read;
use windows::Win32::System::SystemServices::{SFGAO_FLAGS, SFGAO_FOLDER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;

fn pick(owner: HWND, save_as: bool) -> Result<std::path::PathBuf> {
    let kind = COMDLG_FILTERSPEC { pszName: w!("Layout files (*.layout)"), pszSpec: w!("*.layout") };
    skin::pick_file(owner, save_as, kind, w!("layout"))
}

fn profile() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

pub fn save(owner: HWND) -> Result<()> {
    note_columns();
    let a = app();
    let profile = profile();
    let mut session = Session { layout: a.layout, ..Default::default() };
    for (p, (panel, saved)) in a.panels.iter().zip(&mut session.panels).enumerate() {
        for (i, tab) in panel.tabs.iter().enumerate() {
            let folder = Pidl::current(&tab.browser).and_then(|f| f.name(SIGDN_DESKTOPABSOLUTEPARSING));
            let Ok(path) = folder else { continue };
            if i == panel.active {
                saved.active = saved.tabs.len();
            }
            saved.tabs.push(to_portable(&path.to_string_lossy(), &profile));
        }
        saved.columns = columns::chosen(p);
    }
    if let Err(e) = std::fs::write(pick(owner, true)?, session.write()) {
        skin::warn(owner, &e.to_string());
    }
    Ok(())
}

/// A folder that exists on this computer; anything else is refused.
fn folder(path: &str) -> Option<Pidl> {
    let pidl = Pidl::parse(path).ok()?;
    // SAFETY: the ID list is valid while the item is created from it.
    let found = unsafe {
        let item: IShellItem = SHCreateItemFromIDList(pidl.0).ok()?;
        item.GetAttributes(SFGAO_FLAGS(SFGAO_FOLDER.0)).ok()?
    };
    (found.0 & SFGAO_FOLDER.0 != 0).then_some(pidl)
}

/// Replace the tabs of panel `p`. Returns how many folders were not found.
fn fill(p: usize, panel: &session::Panel) -> usize {
    let profile = profile();
    let old = app().panels[p].tabs.len();
    let (mut missing, mut active, mut added) = (0, 0, 0);
    columns::set_chosen(p, &panel.columns);
    for (i, path) in panel.tabs.iter().enumerate() {
        match folder(&from_portable(path, &profile)) {
            Some(pidl) if add_tab(p, &pidl).is_ok() => {
                if i == panel.active {
                    active = added;
                }
                added += 1;
            }
            _ => missing += 1,
        }
    }
    // Keep what was there if none of the folders could be opened.
    if added == 0 {
        return missing;
    }
    let strip = app().panels[p].strip;
    for _ in 0..old {
        update(|a| a.panels[p].active = 0);
        close_tab(p);
    }
    update(|a| a.panels[p].active = active);
    send(strip, TCM_SETCURSEL, active, 0);
    layout();
    refresh(app().panels[p].tabs[active].id);
    missing
}

pub fn load(owner: HWND) -> Result<()> {
    let path = pick(owner, false)?;
    let mut text = String::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(MAX_FILE).read_to_string(&mut text));
    let session = match read.map_err(|e| e.to_string()).and_then(|_| Session::parse(&text)) {
        Ok(session) => session,
        Err(message) => {
            skin::warn(owner, &message);
            return Ok(());
        }
    };
    let mut missing = 0;
    for (p, panel) in session.panels.iter().enumerate() {
        if !panel.tabs.is_empty() {
            missing += fill(p, panel);
        }
    }
    if session.layout < LAYOUTS.len() {
        set_layout(session.layout);
    }
    if missing > 0 {
        skin::warn(owner, &format!("{missing} folder(s) in the layout were not found on this computer."));
    }
    Ok(())
}
