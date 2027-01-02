//! The shortcut bar: a row of folder buttons under the menu. It is a tab
//! control that never keeps a selection, so it is themed like the tab strips.

use crate::shortcuts::{Shortcuts, MAX_FILE};
use crate::skin;
use std::cell::RefCell;
use std::io::Read;
use std::path::PathBuf;
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HINT: &str = "Right-click a tab, or press Ctrl+Shift+D, to add a shortcut";

thread_local! {
    static LIST: RefCell<Shortcuts> = RefCell::default();
}

fn file() -> Option<PathBuf> {
    Some(skin::settings_dir()?.join("shortcuts.txt"))
}

fn save() {
    if let Some(path) = file() {
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, LIST.with_borrow(Shortcuts::write));
    }
}

/// Read the saved list and fill the bar.
pub fn load(bar: HWND) {
    let mut text = String::new();
    let read = file()
        .and_then(|p| std::fs::File::open(p).ok())
        .and_then(|f| f.take(MAX_FILE).read_to_string(&mut text).ok());
    if read.is_some() {
        LIST.set(Shortcuts::parse(&text));
    }
    fill(bar);
}

fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: callers pass pointers only to data that lives through this synchronous call.
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

fn fill(bar: HWND) {
    let mut names: Vec<String> = LIST.with_borrow(|l| l.items.iter().map(|s| s.name.clone()).collect());
    if names.is_empty() {
        names.push(HINT.into());
    }
    send(bar, TCM_DELETEALLITEMS, 0, 0);
    for (i, name) in names.iter().enumerate() {
        let mut wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let item = TCITEMW { mask: TCIF_TEXT, pszText: PWSTR(wide.as_mut_ptr()), ..Default::default() };
        send(bar, TCM_INSERTITEMW, i, &item as *const _ as isize);
    }
    // No button stays pressed.
    send(bar, TCM_SETCURSEL, usize::MAX, 0);
    // SAFETY: our own control.
    let _ = unsafe { InvalidateRect(Some(bar), None, true) };
}

pub fn visible() -> bool {
    LIST.with_borrow(|l| l.visible)
}

pub fn set_visible(visible: bool) {
    LIST.with_borrow_mut(|l| l.visible = visible);
    save();
}

/// Add a folder and make sure the bar is showing it.
pub fn add(bar: HWND, name: &str, path: &str) {
    LIST.with_borrow_mut(|l| {
        l.add(name, path);
        l.visible = true;
    });
    save();
    fill(bar);
}

pub fn remove(bar: HWND, index: usize) {
    LIST.with_borrow_mut(|l| {
        if index < l.items.len() {
            l.items.remove(index);
        }
    });
    save();
    fill(bar);
}

/// The shortcut under a point given in screen coordinates: (position, folder).
pub fn hit(bar: HWND, screen: POINT) -> Option<(usize, String)> {
    let mut point = screen;
    // SAFETY: a valid point and our own control.
    if !unsafe { ScreenToClient(bar, &mut point) }.as_bool() {
        return None;
    }
    let mut test = TCHITTESTINFO { pt: point, ..Default::default() };
    let index = send(bar, TCM_HITTEST, 0, &mut test as *mut _ as isize);
    let index = usize::try_from(index).ok()?;
    LIST.with_borrow(|l| l.items.get(index).map(|s| (index, s.path.clone())))
}
