//! Applies a theme to the window: title bar, menus, tab strips, column headers,
//! file lists. Also the theme import/export dialogs.

use crate::theme::{Colors, Mode, Theme, BUILT_IN, MAX_FILE};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// From commctrl.h (LVM_FIRST + 189); the `windows` crate does not include it.
const LVM_QUERYINTERFACE: u32 = 0x1000 + 189;

pub struct Brushes {
    pub window: HBRUSH,
    pub surface: HBRUSH,
    pub accent: HBRUSH,
    pub border: HBRUSH,
    pub text: HBRUSH,
}

thread_local! {
    static THEME: RefCell<Theme> = RefCell::default();
    /// The folder view behind each file view window, for looking up names.
    /// Named themes in menu order.
    static LIBRARY: RefCell<Vec<(String, Theme)>> = RefCell::default();
    static VIEWS: RefCell<HashMap<usize, IFolderView>> = RefCell::default();
    static COLORS: Cell<Colors> = const { Cell::new(crate::theme::LIGHT) };
    static BRUSHES: RefCell<Option<Brushes>> = const { RefCell::new(None) };
    static FONT: Cell<HFONT> = Cell::new(HFONT::default());
}

pub fn mode() -> Mode {
    THEME.with_borrow(|t| t.mode)
}

/// Folder holding the saved choices.
pub fn settings_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ExplorerPanels"))
}

/// Built-in and imported themes, sorted by name. An imported theme replaces a
/// built-in one with the same name. Returns the names for the menu.
pub fn library() -> Vec<String> {
    let mut themes: Vec<(String, Theme)> = Vec::new();
    for (name, text) in BUILT_IN {
        if let Ok(theme) = Theme::parse(text) {
            themes.push((name.to_string(), theme));
        }
    }
    let folder = settings_dir().map(|d| d.join("themes"));
    let files = folder.and_then(|f| std::fs::read_dir(f).ok());
    for path in files.into_iter().flatten().flatten().map(|e| e.path()).take(50) {
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("theme")) {
            continue;
        }
        let Some(name) = path.file_stem().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if let Ok(theme) = read_theme(&path) {
            themes.retain(|(n, _)| n.to_lowercase() != name.to_lowercase());
            themes.push((name, Theme { mode: Mode::Custom, ..theme }));
        }
    }
    themes.sort_by_cached_key(|(name, _)| name.to_lowercase());
    let names = themes.iter().map(|(name, _)| name.clone()).collect();
    LIBRARY.set(themes);
    names
}

/// Is named theme `index` the one in use?
pub fn is_current(index: usize) -> bool {
    LIBRARY.with_borrow(|l| l.get(index).is_some_and(|(_, p)| THEME.with_borrow(|t| t == p)))
}

/// Switch to named theme `index`.
pub fn choose(index: usize) {
    if let Some(theme) = LIBRARY.with_borrow(|l| l.get(index).map(|(_, t)| t.clone())) {
        THEME.set(theme);
        save();
    }
}

/// Has Windows switched between light and dark while we are following it?
pub fn windows_changed() -> bool {
    mode() == Mode::Auto && windows_is_dark() != COLORS.get().dark
}

pub fn font() -> HFONT {
    FONT.get()
}

pub fn text_color() -> u32 {
    COLORS.get().text
}

pub fn text_size(text: &[u16]) -> SIZE {
    let mut size = SIZE::default();
    // SAFETY: the screen DC is released before returning.
    unsafe {
        let dc = GetDC(None);
        let font = SelectObject(dc, FONT.get().into());
        let _ = GetTextExtentPoint32W(dc, text, &mut size);
        SelectObject(dc, font);
        ReleaseDC(None, dc);
    }
    size
}

pub fn scale(px: i32) -> i32 {
    // SAFETY: no arguments, no side effects.
    px * unsafe { GetDpiForSystem() } as i32 / 96
}

pub fn brush(pick: fn(&Brushes) -> HBRUSH) -> HBRUSH {
    BRUSHES.with_borrow(|b| b.as_ref().map(pick).unwrap_or_default())
}

fn windows_is_dark() -> bool {
    let (mut value, mut size) = (1u32, 4u32);
    // SAFETY: `value` is a 4-byte buffer and `size` says so.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut _ as *mut _),
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && value == 0
}

fn settings_file() -> Option<PathBuf> {
    Some(settings_dir()?.join("theme.txt"))
}

fn read_theme(path: &Path) -> std::result::Result<Theme, String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_FILE + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_FILE {
        return Err("That file is too large to be a theme.".into());
    }
    Theme::parse(&text)
}

/// Load the saved choice. A missing or damaged file means "auto".
pub fn load(font: HFONT) {
    FONT.set(font);
    if let Some(theme) = settings_file().and_then(|p| read_theme(&p).ok()) {
        THEME.set(theme);
    }
}

fn save() {
    if let Some(path) = settings_file() {
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, THEME.with_borrow(Theme::write));
    }
}

pub fn set_mode(mode: Mode) {
    THEME.with_borrow_mut(|t| t.mode = mode);
    save();
}

/// Recolour the window frame and menus. Call again whenever the theme changes.
pub fn apply_window(main: HWND, menu: HMENU) {
    let dark = windows_is_dark();
    let c = THEME.with_borrow(|t| t.colors(dark));
    COLORS.set(c);
    // SAFETY: brushes are created here and deleted only after being replaced.
    // Every pointer refers to a live local of the size given.
    unsafe {
        let new = Brushes {
            window: CreateSolidBrush(COLORREF(c.window)),
            surface: CreateSolidBrush(COLORREF(c.surface)),
            accent: CreateSolidBrush(COLORREF(c.accent)),
            border: CreateSolidBrush(COLORREF(c.border)),
            text: CreateSolidBrush(COLORREF(c.text)),
        };
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
            hbrBack: new.window,
            ..Default::default()
        };
        let _ = SetMenuInfo(menu, &info);
        if let Some(old) = BRUSHES.with_borrow_mut(|b| b.replace(new)) {
            for b in [old.window, old.surface, old.accent, old.border, old.text] {
                let _ = DeleteObject(b.into());
            }
        }
        // Title bar. Caption colours need Windows 11; older versions ignore them.
        let dark = BOOL::from(c.dark);
        let attributes: [(DWMWINDOWATTRIBUTE, *const std::ffi::c_void); 3] = [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _),
            (DWMWA_CAPTION_COLOR, &c.window as *const _ as _),
            (DWMWA_TEXT_COLOR, &c.text as *const _ as _),
        ];
        for (name, value) in attributes {
            let _ = DwmSetWindowAttribute(main, name, value, 4);
        }
        let _ = DrawMenuBar(main);
        let _ = RedrawWindow(Some(main), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
    }
}

fn is_class(hwnd: HWND, name: &str) -> bool {
    let mut buffer = [0u16; 64];
    // SAFETY: bounded by the buffer length.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len]).eq_ignore_ascii_case(name)
}

unsafe extern "system" fn style_list(hwnd: HWND, _: LPARAM) -> BOOL {
    if is_class(hwnd, "SysListView32") {
        let c = COLORS.get();
        let theme = if c.dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
        // SAFETY: `hwnd` is a list view that Windows just enumerated.
        unsafe {
            let _ = SetWindowTheme(hwnd, theme, None);
            let _ = SetWindowSubclass(hwnd, Some(list_proc), 2, 0);
            let send = |msg, value: isize| SendMessageW(hwnd, msg, None, Some(LPARAM(value)));
            send(LVM_SETBKCOLOR, c.surface as isize);
            send(LVM_SETTEXTBKCOLOR, c.surface as isize);
            send(LVM_SETTEXTCOLOR, c.text as isize);
            // Clear the sorted-column highlight (list_proc turns this into "none").
            send(LVM_SETSELECTEDCOLUMN, 0);
            let header = HWND(send(LVM_GETHEADER, 0).0 as *mut _);
            if !header.is_invalid() {
                subclass(header);
            }
            // The list keeps a separate colour for the sorted column; match it too.
            let mut raw = std::ptr::null_mut::<std::ffi::c_void>();
            SendMessageW(
                hwnd,
                LVM_QUERYINTERFACE,
                Some(WPARAM(&IVisualProperties::IID as *const _ as usize)),
                Some(LPARAM(&mut raw as *mut _ as isize)),
            );
            if !raw.is_null() {
                // Taking ownership releases the reference when dropped.
                let visual = IVisualProperties::from_raw(raw);
                let _ = visual.SetColor(VPCF_SORTCOLUMN, COLORREF(c.surface));
            }
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
    true.into()
}

/// Windows tints the sorted column with a light colour that hides themed text,
/// and sets it again after each sort. Turn every such request into "no column".
unsafe extern "system" fn list_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let wparam = if msg == LVM_SETSELECTEDCOLUMN { WPARAM(usize::MAX) } else { wparam };
    // SAFETY: forwarding messages for the window Windows passed in.
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(list_proc), 2);
        }
        // Catch a highlight that was set without going through the message above.
        if msg == WM_PAINT && SendMessageW(hwnd, LVM_GETSELECTEDCOLUMN, None, None).0 >= 0 {
            DefSubclassProc(hwnd, LVM_SETSELECTEDCOLUMN, WPARAM(usize::MAX), LPARAM(0));
        }
        // A new folder can create its column header late: take it over then.
        if msg == WM_PAINT {
            let header = HWND(SendMessageW(hwnd, LVM_GETHEADER, None, None).0 as *mut _);
            if !header.is_invalid()
                && !GetWindowSubclass(header, Some(paint_proc), 1, None).as_bool()
            {
                subclass(header);
            }
        }
        let result = DefSubclassProc(hwnd, msg, wparam, lparam);
        if msg == WM_PAINT && COLORS.get().dark {
            paint_groups(hwnd);
        }
        result
    }
}

/// Windows draws group headings ("Devices and drives") in a fixed dark blue.
/// In dark themes, paint them again in the theme's text colour.
fn paint_groups(list: HWND) {
    let c = COLORS.get();
    // SAFETY: each message gets a pointer to a live local of the matching type,
    // and the DC is released before returning.
    unsafe {
        let send = |msg, wparam: usize, lparam: isize| {
            SendMessageW(list, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0
        };
        if send(LVM_ISGROUPVIEWENABLED, 0, 0) == 0 {
            return;
        }
        let dc = GetDC(Some(list));
        // Never draw over the column header.
        let header = HWND(send(LVM_GETHEADER, 0, 0) as *mut _);
        let mut top = RECT::default();
        if !header.is_invalid() && IsWindowVisible(header).as_bool() {
            let _ = GetClientRect(header, &mut top);
        }
        let mut client = RECT::default();
        let _ = GetClientRect(list, &mut client);
        IntersectClipRect(dc, 0, top.bottom, client.right, client.bottom);
        let font = SelectObject(dc, FONT.get().into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(c.text));
        for index in 0..send(LVM_GETGROUPCOUNT, 0, 0).max(0) {
            let mut text = [0u16; 260];
            let mut group = LVGROUP {
                cbSize: size_of::<LVGROUP>() as u32,
                mask: LVGF_HEADER | LVGF_GROUPID,
                pszHeader: PWSTR(text.as_mut_ptr()),
                cchHeader: text.len() as i32,
                ..Default::default()
            };
            send(LVM_GETGROUPINFOBYINDEX, index as usize, &mut group as *mut _ as isize);
            // On input, `top` says which part of the group is wanted.
            let mut rect = RECT { top: LVGGR_HEADER as i32, ..Default::default() };
            if send(LVM_GETGROUPRECT, group.iGroupId as usize, &mut rect as *mut _ as isize) == 0 {
                continue;
            }
            FillRect(dc, &rect, brush(|b| b.surface));
            let len = text.iter().position(|&u| u == 0).unwrap_or(0);
            let area = RECT { left: rect.left + scale(12), ..rect };
            draw_text(dc, &text[..len], area, DT_NOPREFIX);
            let line = RECT { top: rect.bottom - 1, ..rect };
            FillRect(dc, &line, brush(|b| b.border));
        }
        SelectObject(dc, font);
        SelectClipRgn(dc, None);
        ReleaseDC(Some(list), dc);
    }
}

/// Colour the file list inside a tab's host window.
pub fn apply_view(host: HWND) {
    // SAFETY: the callback only touches windows it is handed.
    let _ = unsafe { EnumChildWindows(Some(host), Some(style_list), LPARAM(0)) };
}

/// Name of the entry at `index`, with its extension, and whether it is a folder.
fn entry(view: &IFolderView, index: usize) -> Result<(String, bool)> {
    // SAFETY: COM calls on a live view. The item ID and the name are each
    // freed exactly once.
    unsafe {
        let folder: IShellFolder = view.GetFolder()?;
        let item: *mut ITEMIDLIST = view.Item(index as i32)?;
        let mut flags = SFGAO_FOLDER.0 | SFGAO_STREAM.0;
        let _ = folder.GetAttributesOf(&[item as *const _], &mut flags);
        let mut ret = Default::default();
        let found = folder.GetDisplayNameOf(item, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut ret);
        let mut raw = PWSTR::null();
        let text = found.and_then(|()| StrRetToStrW(&mut ret, Some(item), &mut raw));
        CoTaskMemFree(Some(item as *const _));
        text?;
        let name = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const _));
        // Zip files report as folders that are also streams; treat them as files.
        let is_folder = flags & SFGAO_FOLDER.0 != 0 && flags & SFGAO_STREAM.0 == 0;
        Ok((name, is_folder))
    }
}

/// The list asks its parent (the file view) how to draw each row. Listen in so
/// rows can be coloured by file type.
pub fn watch_view(view: &IShellView) {
    // SAFETY: asking a live view for its window, then subclassing that window.
    unsafe {
        let (Ok(window), Ok(folder_view)) = (view.GetWindow(), view.cast::<IFolderView>()) else {
            return;
        };
        VIEWS.with_borrow_mut(|v| v.insert(window.0 as usize, folder_view));
        let _ = SetWindowSubclass(window, Some(view_proc), 3, 0);
        apply_view(window);
    }
}

unsafe extern "system" fn view_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: forwarding the message for the window Windows passed in. For
    // NM_CUSTOMDRAW from a list view, lparam points to an NMLVCUSTOMDRAW.
    unsafe {
        let mut result = DefSubclassProc(hwnd, msg, wparam, lparam);
        if msg == WM_NCDESTROY {
            let gone = VIEWS.with_borrow_mut(|v| v.remove(&(hwnd.0 as usize)));
            drop(gone);
            let _ = RemoveWindowSubclass(hwnd, Some(view_proc), 3);
        } else if msg == WM_NOTIFY {
            let header = &*(lparam.0 as *const NMHDR);
            if header.code == NM_CUSTOMDRAW && is_class(header.hwndFrom, "SysListView32") {
                let draw = &mut *(lparam.0 as *mut NMLVCUSTOMDRAW);
                if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
                    if THEME.with_borrow(Theme::has_file_colors) {
                        result.0 |= CDRF_NOTIFYITEMDRAW as isize;
                    }
                } else if draw.nmcd.dwDrawStage == CDDS_ITEMPREPAINT {
                    let view = VIEWS.with_borrow(|v| v.get(&(hwnd.0 as usize)).cloned());
                    let found = view.and_then(|v| entry(&v, draw.nmcd.dwItemSpec).ok());
                    let color = found.and_then(|(name, folder)| {
                        THEME.with_borrow(|t| t.color_for(&name, folder))
                    });
                    if let Some(color) = color {
                        draw.clrText = COLORREF(color);
                        result.0 |= CDRF_NEWFONT as isize;
                    }
                }
            }
        }
        result
    }
}

/// Take over painting of a tab strip or column header.
pub fn subclass(hwnd: HWND) {
    // SAFETY: repeating this with the same id is harmless.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(paint_proc), 1, 0);
        // It may already have painted itself in the standard colours.
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

pub fn draw_text(dc: HDC, text: &[u16], mut rect: RECT, flags: DRAW_TEXT_FORMAT) {
    let mut text = text.to_vec();
    if !text.is_empty() {
        // SAFETY: the slice and rectangle are live locals.
        unsafe { DrawTextW(dc, &mut text, &mut rect, flags | DT_SINGLELINE | DT_VCENTER) };
    }
}

/// Paint a tab strip or a list column header: both are a row of captioned boxes.
fn paint_strip(hwnd: HWND, dc: HDC) {
    let c = COLORS.get();
    let tabs = is_class(hwnd, "SysTabControl32");
    // SAFETY: each message gets a pointer to a live local of the matching type.
    unsafe {
        let send = |msg, wparam: usize, lparam: isize| {
            SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0
        };
        let mut all = RECT::default();
        let _ = GetClientRect(hwnd, &mut all);
        FillRect(dc, &all, brush(|b| b.window));
        let font = SelectObject(dc, FONT.get().into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(c.text));
        let count = send(if tabs { TCM_GETITEMCOUNT } else { HDM_GETITEMCOUNT }, 0, 0).max(0);
        let selected = if tabs { send(TCM_GETCURSEL, 0, 0) } else { -1 };
        for i in 0..count {
            let mut rect = RECT::default();
            let mut text = [0u16; 260];
            let mut arrow = "";
            if tabs {
                send(TCM_GETITEMRECT, i as usize, &mut rect as *mut _ as isize);
                let mut item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: PWSTR(text.as_mut_ptr()),
                    cchTextMax: text.len() as i32,
                    ..Default::default()
                };
                send(TCM_GETITEMW, i as usize, &mut item as *mut _ as isize);
            } else {
                send(HDM_GETITEMRECT, i as usize, &mut rect as *mut _ as isize);
                let mut item = HDITEMW {
                    mask: HDI_TEXT | HDI_FORMAT,
                    pszText: PWSTR(text.as_mut_ptr()),
                    cchTextMax: text.len() as i32,
                    ..Default::default()
                };
                send(HDM_GETITEMW, i as usize, &mut item as *mut _ as isize);
                if item.fmt.0 & HDF_SORTUP.0 != 0 {
                    arrow = " \u{25B2}";
                } else if item.fmt.0 & HDF_SORTDOWN.0 != 0 {
                    arrow = " \u{25BC}";
                }
            }
            let active = i == selected;
            FillRect(dc, &rect, brush(|b| b.border));
            let inner = RECT { left: rect.left, top: rect.top, right: rect.right - 1, bottom: rect.bottom - 1 };
            FillRect(dc, &inner, if active || !tabs { brush(|b| b.surface) } else { brush(|b| b.window) });
            if active {
                let mark = RECT { top: inner.bottom - scale(3), ..inner };
                FillRect(dc, &mark, brush(|b| b.accent));
            }
            let len = text.iter().position(|&u| u == 0).unwrap_or(0);
            let mut caption = text[..len].to_vec();
            caption.extend(arrow.encode_utf16());
            let area = RECT { left: inner.left + scale(6), right: inner.right - scale(4), ..inner };
            draw_text(dc, &caption, area, DT_END_ELLIPSIS | DT_NOPREFIX);
        }
        SelectObject(dc, font);
    }
}

unsafe extern "system" fn paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: standard paint handling on the window Windows passed in.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                paint_strip(hwnd, dc);
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(paint_proc), 1);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}

/// Fill the window background.
pub fn erase(hwnd: HWND, dc: HDC) {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; the DC came with the message.
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
        FillRect(dc, &rect, brush(|b| b.window));
    }
}

/// Colours for the address bar and tab hosts; returns the background brush.
pub fn control_color(dc: HDC) -> LRESULT {
    let c = COLORS.get();
    // SAFETY: the DC came with the message.
    unsafe {
        SetTextColor(dc, COLORREF(c.text));
        SetBkColor(dc, COLORREF(c.surface));
    }
    LRESULT(brush(|b| b.surface).0 as isize)
}

fn pick(owner: HWND, save_as: bool) -> Result<PathBuf> {
    let kind = COMDLG_FILTERSPEC { pszName: w!("Theme files (*.theme)"), pszSpec: w!("*.theme") };
    pick_file(owner, save_as, kind, w!("theme"))
}

/// Show the Open or Save dialog for one kind of file.
pub fn pick_file(owner: HWND, save_as: bool, kind: COMDLG_FILTERSPEC, extension: PCWSTR) -> Result<PathBuf> {
    let filter = [kind];
    // SAFETY: COM is initialised; the returned string is freed exactly once.
    unsafe {
        let dialog: IFileDialog = if save_as {
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?
        } else {
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?
        };
        dialog.SetFileTypes(&filter)?;
        dialog.SetDefaultExtension(extension)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.Show(Some(owner))?;
        let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = HSTRING::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const _));
        Ok(PathBuf::from(path.to_os_string()))
    }
}

pub fn warn(owner: HWND, text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: the HSTRING outlives the call.
    unsafe { MessageBoxW(Some(owner), PCWSTR(text.as_ptr()), w!("Theme"), MB_ICONWARNING) };
}

/// Ask for a `.theme` file, keep a copy in the themes folder and switch to it.
pub fn import(owner: HWND) -> Result<()> {
    let path = pick(owner, false)?;
    let theme = match read_theme(&path) {
        Ok(theme) => Theme { mode: Mode::Custom, ..theme },
        Err(message) => {
            warn(owner, &message);
            return Ok(());
        }
    };
    if let (Some(folder), Some(name)) = (settings_dir().map(|d| d.join("themes")), path.file_stem()) {
        let mut copy = folder.join(name);
        copy.as_mut_os_string().push(".theme");
        // Read everything first: the source may already be the copy.
        let kept = std::fs::read(&path).and_then(|text| {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(copy, text)
        });
        if let Err(e) = kept {
            warn(owner, &e.to_string());
        }
    }
    THEME.set(theme);
    save();
    Ok(())
}

/// Save the colours currently on screen as a `.theme` file.
pub fn export(owner: HWND) -> Result<()> {
    let mut theme = THEME.with_borrow(Theme::clone);
    if theme.mode != Mode::Custom {
        (theme.folders, theme.files) = (None, Vec::new());
    }
    (theme.mode, theme.custom) = (Mode::Custom, COLORS.get());
    if let Err(e) = std::fs::write(pick(owner, true)?, theme.write()) {
        warn(owner, &e.to_string());
    }
    Ok(())
}
