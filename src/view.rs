//! The View menu: view mode, sorting, grouping, refresh and full screen.

use crate::menu::*;
use std::cell::Cell;
use windows::core::{Result, BOOL, GUID};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const fn property(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC), pid }
}

/// Name, date modified, type and size, in menu order.
const KEYS: [PROPERTYKEY; 4] = [property(10), property(14), property(4), property(12)];
const NONE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::zeroed(), pid: 0 };

/// (mode, icon size) in menu order.
const MODES: [(FOLDERVIEWMODE, i32); 8] = [
    (FVM_ICON, 256),
    (FVM_ICON, 96),
    (FVM_ICON, 48),
    (FVM_SMALLICON, 16),
    (FVM_LIST, 16),
    (FVM_DETAILS, 16),
    (FVM_TILE, 48),
    (FVM_CONTENT, 32),
];

/// Apply a View menu command to the folder a browser is showing.
pub fn run(id: u16, browser: &IExplorerBrowser) -> Result<()> {
    // SAFETY: COM calls on a live view with pointers to live locals.
    unsafe {
        let view: IFolderView2 = browser.GetCurrentView()?;
        let mut sort = [SORTCOLUMN { propkey: KEYS[0], direction: SORT_ASCENDING }];
        let mut group = NONE;
        let mut upward = BOOL::from(true);
        match id {
            VIEW_MODE..SORT_BY => {
                if let Some(&(mode, size)) = MODES.get((id - VIEW_MODE) as usize) {
                    view.SetViewModeAndIconSize(mode, size)?;
                }
            }
            SORT_BY..GROUP_BY => {
                let _ = view.GetSortColumns(&mut sort);
                match id {
                    SORT_UP => sort[0].direction = SORT_ASCENDING,
                    SORT_DOWN => sort[0].direction = SORT_DESCENDING,
                    _ => sort[0].propkey = KEYS[(id - SORT_BY) as usize % KEYS.len()],
                }
                view.SetSortColumns(&sort)?;
            }
            GROUP_BY.. => {
                let _ = view.GetGroupBy(&mut group, Some(&mut upward));
                match id {
                    GROUP_UP => upward = true.into(),
                    GROUP_DOWN => upward = false.into(),
                    GROUP_BY => group = NONE,
                    _ => group = KEYS[(id - GROUP_BY - 1) as usize % KEYS.len()],
                }
                view.SetGroupBy(&group, upward.as_bool())?;
            }
            REFRESH => browser.GetCurrentView::<IShellView>()?.Refresh()?,
            _ => {}
        }
    }
    Ok(())
}

thread_local! {
    /// Where the window was before it went full screen.
    static BEFORE: Cell<Option<WINDOWPLACEMENT>> = const { Cell::new(None) };
}

/// Fill the monitor (keeping the menu bar), or go back.
pub fn toggle_full_screen(main: HWND) -> Result<()> {
    // SAFETY: our own window; every structure has its size set.
    unsafe {
        let style = GetWindowLongPtrW(main, GWL_STYLE);
        let frame = WS_OVERLAPPEDWINDOW.0 as isize;
        if let Some(before) = BEFORE.take() {
            SetWindowLongPtrW(main, GWL_STYLE, style | frame);
            SetWindowPlacement(main, &before)?;
            SetWindowPos(main, None, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED)
        } else {
            let mut before = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            GetWindowPlacement(main, &mut before)?;
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut monitor)
                .as_bool()
            {
                return Ok(());
            }
            BEFORE.set(Some(before));
            SetWindowLongPtrW(main, GWL_STYLE, style & !frame);
            let r = monitor.rcMonitor;
            SetWindowPos(main, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top,
                SWP_FRAMECHANGED)
        }
    }
}
