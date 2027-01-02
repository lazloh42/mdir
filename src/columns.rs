//! Keeps the columns you choose while you browse. Windows gives every folder its
//! own default columns, so each panel remembers your change and applies it again.

use crate::session::{Column, MAX_FILE};
use crate::skin;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use windows::core::{Result, GUID};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_STREAM};
use windows::Win32::UI::Shell::*;

/// Columns from left to right: (which property, width).
type Columns = Vec<(PROPERTYKEY, u32)>;

thread_local! {
    /// What each tab's view looked like when it opened.
    static OPENED: RefCell<HashMap<usize, Columns>> = RefCell::default();
    /// The columns the user last chose in each panel.
    static CHOSEN: RefCell<HashMap<usize, Columns>> = RefCell::default();
}

fn file() -> Option<PathBuf> {
    Some(skin::settings_dir()?.join("columns.txt"))
}

/// One `panel<TAB>column` line per column.
fn save() {
    let Some(path) = file() else { return };
    let mut text = String::new();
    for panel in 0..crate::session::PANELS {
        for column in chosen(panel) {
            text += &format!("{panel}\t{}\r\n", column.write());
        }
    }
    let _ = path.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(path, text);
}

/// Read the columns chosen last time.
pub fn load() {
    let mut text = String::new();
    let read = file()
        .and_then(|p| std::fs::File::open(p).ok())
        .and_then(|f| f.take(MAX_FILE).read_to_string(&mut text).ok());
    if read.is_none() {
        return;
    }
    CHOSEN.with_borrow_mut(|all| {
        for line in text.lines() {
            let Some((panel, column)) = line.split_once('\t') else { continue };
            if let (Ok(panel), Some(c)) = (panel.parse::<usize>(), Column::parse(column)) {
                let key = PROPERTYKEY { fmtid: GUID::from_u128(c.set), pid: c.id };
                all.entry(panel).or_default().push((key, c.width));
            }
        }
    });
}

/// The panel's choice, in the form kept in files.
pub fn chosen(panel: usize) -> Vec<Column> {
    CHOSEN.with_borrow(|all| {
        let columns = all.get(&panel).into_iter().flatten();
        columns.map(|(key, width)| Column { set: key.fmtid.to_u128(), id: key.pid, width: *width }).collect()
    })
}

/// Replace a panel's choice, as when a layout file is loaded.
pub fn set_chosen(panel: usize, columns: &[Column]) {
    let columns: Columns = columns
        .iter()
        .map(|c| (PROPERTYKEY { fmtid: GUID::from_u128(c.set), pid: c.id }, c.width))
        .collect();
    CHOSEN.with_borrow_mut(|all| all.insert(panel, columns));
    save();
}

/// Only ordinary folders: "This PC", Control Panel, zip files and the like have
/// columns of their own, which must not be mixed with these.
fn is_ordinary_folder(browser: &IExplorerBrowser) -> Result<bool> {
    // SAFETY: COM calls on live interfaces; the ID list is freed exactly once.
    unsafe {
        let view: IFolderView = browser.GetCurrentView()?;
        let folder: IPersistFolder2 = view.GetFolder()?;
        let pidl = folder.GetCurFolder()?;
        let item: Result<IShellItem> = SHCreateItemFromIDList(pidl);
        CoTaskMemFree(Some(pidl as *const _));
        let mask = SFGAO_FILESYSTEM.0 | SFGAO_STREAM.0;
        let found = item?.GetAttributes(windows::Win32::System::SystemServices::SFGAO_FLAGS(mask))?;
        Ok(found.0 & mask == SFGAO_FILESYSTEM.0)
    }
}

fn info() -> CM_COLUMNINFO {
    CM_COLUMNINFO {
        cbSize: size_of::<CM_COLUMNINFO>() as u32,
        dwMask: CM_MASK_WIDTH.0 as u32,
        ..Default::default()
    }
}

fn read(browser: &IExplorerBrowser) -> Result<Columns> {
    // SAFETY: the slice has exactly the length asked for, and every other
    // pointer refers to a live local.
    unsafe {
        let view: IColumnManager = browser.GetCurrentView()?;
        let count = view.GetColumnCount(CM_ENUM_VISIBLE)?;
        let mut keys = vec![PROPERTYKEY::default(); count as usize];
        view.GetColumns(CM_ENUM_VISIBLE, &mut keys)?;
        keys.into_iter()
            .map(|key| {
                let mut column = info();
                view.GetColumnInfo(&key, &mut column)?;
                Ok((key, column.uWidth))
            })
            .collect()
    }
}

fn write(browser: &IExplorerBrowser, columns: &Columns) -> Result<()> {
    let keys: Vec<PROPERTYKEY> = columns.iter().map(|c| c.0).collect();
    // SAFETY: live slices and locals.
    unsafe {
        let view: IColumnManager = browser.GetCurrentView()?;
        view.SetColumns(&keys)?;
        for (key, width) in columns {
            let column = CM_COLUMNINFO { uWidth: *width, ..info() };
            view.SetColumnInfo(key, &column)?;
        }
    }
    Ok(())
}

/// Record any change the user has made to the columns of this tab.
pub fn note(panel: usize, tab: usize, browser: &IExplorerBrowser) {
    let Some(opened) = OPENED.with_borrow(|o| o.get(&tab).cloned()) else { return };
    let Ok(now) = read(browser) else { return };
    if now != opened {
        OPENED.with_borrow_mut(|o| o.insert(tab, now.clone()));
        CHOSEN.with_borrow_mut(|c| c.insert(panel, now));
        save();
    }
}

/// Call while the old folder is still showing.
pub fn leaving(panel: usize, tab: usize, browser: &IExplorerBrowser) {
    note(panel, tab, browser);
    forget(tab);
}

pub fn forget(tab: usize) {
    OPENED.with_borrow_mut(|o| o.remove(&tab));
}

/// Call once the new folder is showing: applies the panel's choice.
pub fn arrived(panel: usize, tab: usize, browser: &IExplorerBrowser) {
    if !matches!(is_ordinary_folder(browser), Ok(true)) {
        return;
    }
    if let Some(chosen) = CHOSEN.with_borrow(|c| c.get(&panel).cloned()) {
        // A view without columns (icons, say) just keeps what it has.
        let _ = write(browser, &chosen);
    }
    if let Ok(now) = read(browser) {
        OPENED.with_borrow_mut(|o| o.insert(tab, now));
    }
}
