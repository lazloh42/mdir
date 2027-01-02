//! The layouts, the menu bar (including the layout buttons) and its drawing.
//! Items are owner-drawn so they follow the theme.

use crate::skin::{self, draw_text};
use std::cell::{Cell, RefCell};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A panel's place (x, y, width, height) on a 12 x 12 grid.
pub type Cell12 = (i32, i32, i32, i32);

/// Every panel arrangement, in menu and button order.
pub const LAYOUTS: [(PCWSTR, &[Cell12]); 12] = [
    (w!("Single panel"), &[(0, 0, 12, 12)]),
    (w!("Two side by side"), &[(0, 0, 6, 12), (6, 0, 6, 12)]),
    (w!("Two top and bottom"), &[(0, 0, 12, 6), (0, 6, 12, 6)]),
    (w!("3 columns"), &[(0, 0, 4, 12), (4, 0, 4, 12), (8, 0, 4, 12)]),
    (w!("3 rows"), &[(0, 0, 12, 4), (0, 4, 12, 4), (0, 8, 12, 4)]),
    (w!("2 on top, 1 below"), &[(0, 0, 6, 6), (6, 0, 6, 6), (0, 6, 12, 6)]),
    (w!("1 on top, 2 below"), &[(0, 0, 12, 6), (0, 6, 6, 6), (6, 6, 6, 6)]),
    (w!("1 left, 2 rows right"), &[(0, 0, 6, 12), (6, 0, 6, 6), (6, 6, 6, 6)]),
    (w!("2 rows left, 1 right"), &[(0, 0, 6, 6), (0, 6, 6, 6), (6, 0, 6, 12)]),
    (w!("4 columns"), &[(0, 0, 3, 12), (3, 0, 3, 12), (6, 0, 3, 12), (9, 0, 3, 12)]),
    (w!("4 rows"), &[(0, 0, 12, 3), (0, 3, 12, 3), (0, 6, 12, 3), (0, 9, 12, 3)]),
    (w!("2 x 2 grid"), &[(0, 0, 6, 6), (6, 0, 6, 6), (0, 6, 6, 6), (6, 6, 6, 6)]),
];

// Command ids.
pub const NEW_TAB: u16 = 10;
pub const CLOSE_TAB: u16 = 11;
pub const BACK: u16 = 12;
pub const FORWARD: u16 = 13;
pub const UP: u16 = 14;
pub const ADDRESS: u16 = 15;
pub const COPY_NEXT: u16 = 16;
pub const MOVE_NEXT: u16 = 17;
pub const ADD_SHORTCUT: u16 = 18;
pub const SHORTCUT_BAR: u16 = 19;
pub const SESSION_SAVE: u16 = 26;
pub const SESSION_LOAD: u16 = 27;
pub const THEME_AUTO: u16 = 20;
pub const THEME_LIGHT: u16 = 21;
pub const THEME_DARK: u16 = 22;
pub const THEME_IMPORT: u16 = 24;
pub const THEME_EXPORT: u16 = 25;
/// Layouts are numbered from here.
pub const LAYOUT: u16 = 200;
/// Named themes (built in and imported) are numbered from here.
pub const THEME_NAMED: u16 = 300;
pub const FULL_SCREEN: u16 = 400;
pub const REFRESH: u16 = 401;
pub const VIEW_MODE: u16 = 410;
pub const SORT_BY: u16 = 420;
pub const SORT_UP: u16 = 428;
pub const SORT_DOWN: u16 = 429;
pub const GROUP_BY: u16 = 430;
pub const GROUP_UP: u16 = 438;
pub const GROUP_DOWN: u16 = 439;

const CTRL_SHIFT: ACCEL_VIRT_FLAGS = ACCEL_VIRT_FLAGS(FCONTROL.0 | FSHIFT.0);

const COMMANDS: [(u16, PCWSTR, ACCEL_VIRT_FLAGS, u16); 9] = [
    (NEW_TAB, w!("New tab\tCtrl+T"), FCONTROL, b'T' as u16),
    (CLOSE_TAB, w!("Close tab\tCtrl+W"), FCONTROL, b'W' as u16),
    (BACK, w!("Back\tAlt+Left"), FALT, VK_LEFT.0),
    (FORWARD, w!("Forward\tAlt+Right"), FALT, VK_RIGHT.0),
    (UP, w!("Up\tAlt+Up"), FALT, VK_UP.0),
    (ADDRESS, w!("Address\tF6"), ACCEL_VIRT_FLAGS(0), VK_F6.0),
    (COPY_NEXT, w!("Copy to next panel\tCtrl+Shift+C"), CTRL_SHIFT, b'C' as u16),
    (MOVE_NEXT, w!("Move to next panel\tCtrl+Shift+V"), CTRL_SHIFT, b'V' as u16),
    (ADD_SHORTCUT, w!("Add shortcut\tCtrl+Shift+D"), CTRL_SHIFT, b'D' as u16),
];

enum Kind {
    Title,
    Entry,
    Submenu,
    Button(usize),
    Separator,
}

struct Item {
    text: Vec<u16>,
    kind: Kind,
}

thread_local! {
    /// What each owner-drawn item shows; an item's data is its index here.
    static ITEMS: RefCell<Vec<Item>> = RefCell::default();
    static CURRENT: Cell<usize> = const { Cell::new(0) };
}

/// Highlight the button for this layout.
pub fn set_current(layout: usize) {
    CURRENT.set(layout);
}

fn wide(text: PCWSTR) -> Vec<u16> {
    // SAFETY: only called with static, NUL-terminated literals.
    unsafe { text.as_wide() }.to_vec()
}

fn add(menu: HMENU, id: usize, flags: MENU_ITEM_FLAGS, text: Vec<u16>, kind: Kind) -> Result<()> {
    let index = ITEMS.with_borrow_mut(|items| {
        items.push(Item { text, kind });
        items.len() - 1
    });
    // SAFETY: an owner-drawn item's "string" is just a number we get back.
    unsafe { AppendMenuW(menu, MF_OWNERDRAW | flags, id, PCWSTR(index as *const u16)) }
}

fn separator(menu: HMENU) -> Result<()> {
    add(menu, 0, MF_SEPARATOR, Vec::new(), Kind::Separator)
}

/// A popup holding `entries`, numbered from `first`.
fn list(first: u16, entries: &[PCWSTR]) -> Result<HMENU> {
    // SAFETY: creating an empty menu.
    let menu = unsafe { CreatePopupMenu()? };
    for (id, &text) in (first..).zip(entries) {
        add(menu, id as usize, MF_STRING, wide(text), Kind::Entry)?;
    }
    Ok(menu)
}

fn submenu(parent: HMENU, child: HMENU, text: PCWSTR, kind: Kind) -> Result<()> {
    add(parent, child.0 as usize, MF_POPUP, wide(text), kind)
}

fn view_menu() -> Result<HMENU> {
    let view = list(FULL_SCREEN, &[w!("Full screen\tF11")])?;
    add(view, SHORTCUT_BAR as usize, MF_STRING, wide(w!("Shortcut bar")), Kind::Entry)?;
    separator(view)?;
    let modes = list(VIEW_MODE, &[
        w!("Extra large icons"), w!("Large icons"), w!("Medium icons"), w!("Small icons"),
        w!("List"), w!("Details"), w!("Tiles"), w!("Content"),
    ])?;
    let by = [w!("Name"), w!("Date modified"), w!("Type"), w!("Size")];
    let sort = list(SORT_BY, &by)?;
    let group = list(GROUP_BY, &[w!("(None)"), by[0], by[1], by[2], by[3]])?;
    for (menu, up, down) in [(sort, SORT_UP, SORT_DOWN), (group, GROUP_UP, GROUP_DOWN)] {
        separator(menu)?;
        add(menu, up as usize, MF_STRING, wide(w!("Ascending")), Kind::Entry)?;
        add(menu, down as usize, MF_STRING, wide(w!("Descending")), Kind::Entry)?;
    }
    submenu(view, modes, w!("View"), Kind::Submenu)?;
    submenu(view, sort, w!("Sort by"), Kind::Submenu)?;
    submenu(view, group, w!("Group by"), Kind::Submenu)?;
    add(view, REFRESH as usize, MF_STRING, wide(w!("Refresh\tF5")), Kind::Entry)?;
    Ok(view)
}

/// Build the menu bar. `themes` are the named themes, already in order.
pub fn create(themes: &[String]) -> Result<HMENU> {
    ITEMS.with_borrow_mut(Vec::clear);
    let names: Vec<PCWSTR> = LAYOUTS.iter().map(|l| l.0).collect();
    let layouts = list(LAYOUT, &names)?;
    separator(layouts)?;
    add(layouts, SESSION_SAVE as usize, MF_STRING, wide(w!("Save layout to file...")), Kind::Entry)?;
    add(layouts, SESSION_LOAD as usize, MF_STRING, wide(w!("Load layout from file...")), Kind::Entry)?;
    let commands = list(NEW_TAB, &[])?;
    for (id, text, ..) in COMMANDS {
        add(commands, id as usize, MF_STRING, wide(text), Kind::Entry)?;
    }
    let theme = list(THEME_AUTO, &[w!("Auto (Current Windows)"), w!("Light"), w!("Dark")])?;
    separator(theme)?;
    for (id, name) in (THEME_NAMED..).zip(themes) {
        // "&" would otherwise be read as a keyboard marker.
        let text = name.replace('&', "&&").encode_utf16().collect();
        add(theme, id as usize, MF_STRING, text, Kind::Entry)?;
    }
    separator(theme)?;
    add(theme, THEME_IMPORT as usize, MF_STRING, wide(w!("Import theme...")), Kind::Entry)?;
    add(theme, THEME_EXPORT as usize, MF_STRING, wide(w!("Export theme...")), Kind::Entry)?;

    // SAFETY: creating an empty menu.
    let bar = unsafe { CreateMenu()? };
    submenu(bar, layouts, w!("&Layout"), Kind::Title)?;
    submenu(bar, commands, w!("&Commands"), Kind::Title)?;
    submenu(bar, view_menu()?, w!("&View"), Kind::Title)?;
    submenu(bar, theme, w!("&Theme"), Kind::Title)?;
    for (i, &(text, _)) in LAYOUTS.iter().enumerate() {
        // MF_HELP right-aligns this item and everything after it.
        let flags = if i == 0 { MF_HELP } else { MF_STRING };
        add(bar, (LAYOUT as usize) + i, flags, wide(text), Kind::Button(i))?;
    }
    Ok(bar)
}

/// Show a themed context menu at `at` and return the position of the chosen entry.
pub fn popup(main: HWND, at: POINT, entries: &[PCWSTR]) -> Option<usize> {
    let before = ITEMS.with_borrow(Vec::len);
    let menu = list(1, entries).ok()?;
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        hbrBack: skin::brush(|b| b.window),
        ..Default::default()
    };
    // SAFETY: our own menu, shown for our own window and destroyed afterwards.
    let chosen = unsafe {
        let _ = SetMenuInfo(menu, &info);
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, main, None).0;
        let _ = DestroyMenu(menu);
        chosen
    };
    ITEMS.with_borrow_mut(|items| items.truncate(before));
    // Entries are numbered from 1; 0 means the menu was dismissed.
    usize::try_from(chosen - 1).ok()
}

/// Keyboard shortcuts.
pub fn accelerators() -> Result<HACCEL> {
    let mut keys: Vec<ACCEL> = COMMANDS
        .iter()
        .map(|&(cmd, _, flags, key)| ACCEL { fVirt: flags | FVIRTKEY, key, cmd })
        .collect();
    keys.push(ACCEL { fVirt: FVIRTKEY, key: VK_F5.0, cmd: REFRESH });
    keys.push(ACCEL { fVirt: FVIRTKEY, key: VK_F11.0, cmd: FULL_SCREEN });
    // SAFETY: Windows copies the slice.
    unsafe { CreateAcceleratorTableW(&keys) }
}

/// Size an owner-drawn menu item.
pub fn measure(item: &mut MEASUREITEMSTRUCT) {
    ITEMS.with_borrow(|items| {
        let Some(entry) = items.get(item.itemData) else { return };
        if matches!(entry.kind, Kind::Separator) {
            item.itemHeight = skin::scale(7) as u32;
            return;
        }
        if let Kind::Button(_) = entry.kind {
            // Windows widens every item by a check mark column; allow for it.
            // SAFETY: no side effects.
            let extra = unsafe { GetSystemMetrics(SM_CXMENUCHECK) };
            item.itemWidth = (skin::scale(22) - extra).max(1) as u32;
            item.itemHeight = skin::scale(20) as u32;
            return;
        }
        let pad = if matches!(entry.kind, Kind::Title) { 8 } else { 48 };
        let size = skin::text_size(&entry.text);
        item.itemWidth = (size.cx + skin::scale(pad)) as u32;
        item.itemHeight = (size.cy + skin::scale(8)) as u32;
    });
}

/// A small picture of a layout.
fn draw_icon(dc: HDC, area: RECT, layout: usize) {
    let side = skin::scale(15);
    let left = area.left + (area.right - area.left - side) / 2;
    let top = area.top + (area.bottom - area.top - side) / 2;
    for &(x, y, w, h) in LAYOUTS[layout].1 {
        let cell = RECT {
            left: left + x * side / 12,
            top: top + y * side / 12,
            right: left + (x + w) * side / 12 + 1,
            bottom: top + (y + h) * side / 12 + 1,
        };
        // SAFETY: the DC came with the message.
        unsafe {
            FrameRect(dc, &cell, skin::brush(|b| b.text));
        }
    }
}

/// Paint an owner-drawn menu item. A tab in the text starts the shortcut.
pub fn draw(item: &DRAWITEMSTRUCT) {
    let has = |flag: ODS_FLAGS| item.itemState.0 & flag.0 != 0;
    let hot = has(ODS_SELECTED) || has(ODS_HOTLIGHT);
    let dc = item.hDC;
    let area = item.rcItem;
    ITEMS.with_borrow(|items| {
        let Some(entry) = items.get(item.itemData) else { return };
        if matches!(entry.kind, Kind::Separator) {
            let middle = (area.top + area.bottom) / 2;
            let line = RECT { left: area.left + skin::scale(8), right: area.right - skin::scale(8), top: middle, bottom: middle + 1 };
            // SAFETY: the DC and rectangles came with the message.
            unsafe {
                FillRect(dc, &area, skin::brush(|b| b.window));
                FillRect(dc, &line, skin::brush(|b| b.border));
            }
            return;
        }
        let button = match entry.kind {
            Kind::Button(layout) => Some(layout),
            _ => None,
        };
        let current = button == Some(CURRENT.get());
        // SAFETY: the DC and rectangle came with the message.
        unsafe {
            let back = if hot || current { skin::brush(|b| b.accent) } else { skin::brush(|b| b.window) };
            FillRect(dc, &area, back);
            if let Some(layout) = button {
                draw_icon(dc, area, layout);
                return;
            }
            let font = SelectObject(dc, skin::font().into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(if hot { 0x00FF_FFFF } else { skin::text_color() }));
            let mut parts = entry.text.split(|&u| u == 9);
            let pad = skin::scale(if matches!(entry.kind, Kind::Title) { 4 } else { 24 });
            let inner = RECT { left: area.left + pad, right: area.right - skin::scale(10), ..area };
            draw_text(dc, parts.next().unwrap_or_default(), inner, DT_LEFT);
            draw_text(dc, parts.next().unwrap_or_default(), inner, DT_RIGHT);
            if has(ODS_CHECKED) {
                let dot = RECT { left: area.left + skin::scale(8), ..area };
                draw_text(dc, &[0x2022], dot, DT_LEFT);
            }
            if matches!(entry.kind, Kind::Submenu) {
                draw_text(dc, &[0x203A], inner, DT_RIGHT);
            }
            SelectObject(dc, font);
            if matches!(entry.kind, Kind::Submenu) {
                // Stop Windows painting its own (black) arrow over ours.
                ExcludeClipRect(dc, area.left, area.top, area.right, area.bottom);
            }
        }
    });
}
