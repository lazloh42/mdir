//! Keeps the columns you choose while you browse. Windows gives every folder its
//! own default columns, so each panel remembers your change and applies it again.

use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::Result;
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

/// Call while the old folder is still showing: notes any change the user made.
pub fn leaving(panel: usize, tab: usize, browser: &IExplorerBrowser) {
    let Some(opened) = OPENED.with_borrow_mut(|o| o.remove(&tab)) else { return };
    let Ok(now) = read(browser) else { return };
    if now != opened {
        CHOSEN.with_borrow_mut(|c| c.insert(panel, now));
    }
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
