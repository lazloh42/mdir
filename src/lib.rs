//! A small multi-panel, tabbed file manager built on the Windows shell.
//! Each tab hosts `IExplorerBrowser` (the file view Explorer itself uses), so
//! copy/paste, drag-and-drop, rename, delete and context menus come from Windows.
//! All four panels run the same code.
#![cfg(windows)]
#![deny(unsafe_op_in_unsafe_fn)]

mod skin;
mod theme;
use theme::Mode;

use std::cell::{Cell, RefCell};
use windows::core::{implement, w, Interface, Ref, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Start folder for new panels: "This PC".
const HOME: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
/// Posted by a browser when it finishes navigating (wparam = tab id).
const WM_NAVIGATED: u32 = WM_APP + 1;

/// Layouts as cells (x, y, width, height) on a 2x2 grid.
const LAYOUTS: [&[(i32, i32, i32, i32)]; 5] = [
    &[(0, 0, 2, 2)],
    &[(0, 0, 1, 2), (1, 0, 1, 2)],
    &[(0, 0, 2, 1), (0, 1, 2, 1)],
    &[(0, 0, 1, 1), (1, 0, 1, 1), (0, 1, 2, 1)],
    &[(0, 0, 1, 1), (1, 0, 1, 1), (0, 1, 1, 1), (1, 1, 1, 1)],
];

// Command ids. 0..5 select a layout.
const NEW_TAB: u16 = 10;
const CLOSE_TAB: u16 = 11;
const BACK: u16 = 12;
const FORWARD: u16 = 13;
const UP: u16 = 14;
const ADDRESS: u16 = 15;
const COPY_NEXT: u16 = 16;
const THEME_AUTO: u16 = 20;
const THEME_LIGHT: u16 = 21;
const THEME_DARK: u16 = 22;
const THEME_CUSTOM: u16 = 23;
const THEME_IMPORT: u16 = 24;
const THEME_EXPORT: u16 = 25;
/// Built-in themes are numbered from here.
const THEME_PRESET: u16 = 30;

/// Theme menu entries (no keyboard shortcuts).
const THEMES: [(u16, PCWSTR); 6] = [
    (THEME_AUTO, w!("Auto (follow Windows)")),
    (THEME_LIGHT, w!("Light")),
    (THEME_DARK, w!("Dark")),
    (THEME_CUSTOM, w!("Custom")),
    (THEME_IMPORT, w!("Import theme...")),
    (THEME_EXPORT, w!("Export theme...")),
];

/// Menu bar titles, numbered from `BAR`.
const BAR: u16 = 100;
const TITLES: [PCWSTR; 3] = [w!("&Layout"), w!("&Commands"), w!("&Theme")];

fn menu_label(id: usize) -> Vec<u16> {
    let preset = id.checked_sub(THEME_PRESET as usize).and_then(|i| theme::BUILT_IN.get(i));
    if let Some((name, _)) = preset {
        return name.encode_utf16().collect();
    }
    let text = COMMANDS
        .iter()
        .map(|&(i, label, ..)| (i, label))
        .chain(THEMES)
        .chain((BAR..).zip(TITLES))
        .find(|&(i, _)| i as usize == id)
        .map_or(w!(""), |(_, label)| label);
    // SAFETY: every label is a static, NUL-terminated literal.
    unsafe { text.as_wide() }.to_vec()
}

/// One table drives both the menu and the keyboard shortcuts.
const COMMANDS: [(u16, PCWSTR, ACCEL_VIRT_FLAGS, u16); 12] = [
    (0, w!("1 panel\tCtrl+1"), FCONTROL, b'1' as u16),
    (1, w!("2 side by side\tCtrl+2"), FCONTROL, b'2' as u16),
    (2, w!("2 stacked\tCtrl+3"), FCONTROL, b'3' as u16),
    (3, w!("3 panels\tCtrl+4"), FCONTROL, b'4' as u16),
    (4, w!("4 panels\tCtrl+5"), FCONTROL, b'5' as u16),
    (NEW_TAB, w!("New tab\tCtrl+T"), FCONTROL, b'T' as u16),
    (CLOSE_TAB, w!("Close tab\tCtrl+W"), FCONTROL, b'W' as u16),
    (BACK, w!("Back\tAlt+Left"), FALT, VK_LEFT.0),
    (FORWARD, w!("Forward\tAlt+Right"), FALT, VK_RIGHT.0),
    (UP, w!("Up\tAlt+Up"), FALT, VK_UP.0),
    (ADDRESS, w!("Address\tCtrl+L"), FCONTROL, b'L' as u16),
    (COPY_NEXT, w!("Copy to next panel\tF6"), ACCEL_VIRT_FLAGS(0), VK_F6.0),
];

#[derive(Clone)]
struct Tab {
    id: usize,
    host: HWND,
    browser: IExplorerBrowser,
    cookie: u32,
}

#[derive(Clone, Default)]
struct Panel {
    strip: HWND,
    address: HWND,
    tabs: Vec<Tab>,
    active: usize,
}

#[derive(Clone, Default)]
struct App {
    main: HWND,
    panels: Vec<Panel>,
    layout: usize,
    focus: usize,
}

thread_local! {
    static APP: RefCell<App> = RefCell::default();
    static NEXT_ID: Cell<usize> = const { Cell::new(1) };
}

/// Windows calls can re-enter the window procedure, so never hold a borrow
/// across one. Read through this cheap copy (handles and COM references).
fn app() -> App {
    APP.with_borrow(Clone::clone)
}

/// Change state. The closure must not call into Windows.
fn update(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(f)
}

/// Owns a shell item ID list and frees it on drop.
struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: the pointer came from the shell allocator and is freed once.
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
    }
}

impl Pidl {
    fn parse(path: &str) -> Result<Self> {
        let mut pidl = Pidl(std::ptr::null_mut());
        // SAFETY: the HSTRING is NUL terminated and outlives the call.
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut pidl.0, 0, None)? };
        Ok(pidl)
    }

    /// The folder a browser is currently showing.
    fn current(browser: &IExplorerBrowser) -> Result<Self> {
        // SAFETY: plain COM calls on live interfaces.
        unsafe {
            let view: IFolderView = browser.GetCurrentView()?;
            let folder: IPersistFolder2 = view.GetFolder()?;
            Ok(Pidl(folder.GetCurFolder()?))
        }
    }

    fn name(&self, kind: SIGDN) -> Result<HSTRING> {
        // SAFETY: the returned string is copied, then freed exactly once.
        unsafe {
            let raw: PWSTR = SHGetNameFromIDList(self.0, kind)?;
            let text = HSTRING::from_wide(raw.as_wide());
            CoTaskMemFree(Some(raw.0 as *const _));
            Ok(text)
        }
    }
}

#[implement(IExplorerBrowserEvents)]
struct Events {
    main: HWND,
    tab: usize,
}

impl IExplorerBrowserEvents_Impl for Events_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnViewCreated(&self, view: Ref<'_, IShellView>) -> Result<()> {
        // Style the list as soon as it exists, even in a panel that is hidden.
        if let Some(view) = view.as_ref() {
            skin::watch_view(view);
        }
        Ok(())
    }
    fn OnNavigationComplete(&self, _: *const ITEMIDLIST) -> Result<()> {
        // SAFETY: posting integers to our own window.
        unsafe { PostMessageW(Some(self.main), WM_NAVIGATED, WPARAM(self.tab), LPARAM(0)) }
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
}

fn scale(px: i32) -> i32 {
    // SAFETY: no arguments, no side effects.
    px * unsafe { GetDpiForSystem() } as i32 / 96
}

fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: callers pass pointers only to data that lives through this synchronous call.
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

fn child(parent: HWND, class: PCWSTR, style: u32) -> Result<HWND> {
    // SAFETY: class and title are static or null; the parent is our window.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            None,
            WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(style),
            0, 0, 0, 0,
            Some(parent),
            None,
            None,
            None,
        )
    }
}

fn set_tab_text(strip: HWND, index: usize, text: &HSTRING, insert: bool) {
    let mut wide: Vec<u16> = text.iter().copied().chain([0]).collect();
    let item = TCITEMW { mask: TCIF_TEXT, pszText: PWSTR(wide.as_mut_ptr()), ..Default::default() };
    let msg = if insert { TCM_INSERTITEMW } else { TCM_SETITEMW };
    send(strip, msg, index, &item as *const _ as isize);
    // Repaint the whole strip so a narrower caption leaves no leftovers.
    // SAFETY: our own control.
    let _ = unsafe { InvalidateRect(Some(strip), None, true) };
}

/// Open a new tab in panel `p` showing `folder`.
fn add_tab(p: usize, folder: &Pidl) -> Result<()> {
    let a = app();
    // Style 0x100 is SS_NOTIFY: the host must not be transparent to the mouse.
    let host = child(a.main, w!("STATIC"), WS_CLIPCHILDREN.0 | 0x100)?;
    let id = NEXT_ID.replace(NEXT_ID.get() + 1);
    // SAFETY: COM is initialised on this thread; all pointers are to live locals.
    let tab = unsafe {
        let browser: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)?;
        let settings = FOLDERSETTINGS { ViewMode: FVM_DETAILS.0 as u32, fFlags: 0 };
        browser.Initialize(host, &RECT::default(), Some(&settings))?;
        // The classic list view can be recoloured; the newer items view cannot.
        // If this is unavailable the view still works, just without theme colours.
        if let Ok(options) = browser.cast::<IFolderViewOptions>() {
            let _ = options.SetFolderViewOptions(FVO_VISTALAYOUT, FVO_VISTALAYOUT);
        }
        let events: IExplorerBrowserEvents = Events { main: a.main, tab: id }.into();
        let cookie = browser.Advise(&events)?;
        Tab { id, host, browser, cookie }
    };
    let index = a.panels[p].tabs.len();
    update(|a| {
        a.panels[p].tabs.push(tab.clone());
        a.panels[p].active = index;
    });
    set_tab_text(a.panels[p].strip, index, &HSTRING::from("..."), true);
    send(a.panels[p].strip, TCM_SETCURSEL, index, 0);
    layout();
    // SAFETY: the ID list is valid for the duration of the call.
    unsafe { tab.browser.BrowseToIDList(folder.0, SBSP_ABSOLUTE) }
}

/// Give the keyboard to the file view of the focused panel.
fn focus_view() {
    let a = app();
    let Some(panel) = a.panels.get(a.focus) else { return };
    let Some(tab) = panel.tabs.get(panel.active) else { return };
    // SAFETY: COM calls on a live browser.
    unsafe {
        if let Ok(view) = tab.browser.GetCurrentView::<IShellView>() {
            let _ = view.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32);
        }
    }
}

fn destroy_tab(tab: &Tab) {
    // SAFETY: each tab is destroyed once, after being removed from the state.
    unsafe {
        let _ = tab.browser.Unadvise(tab.cookie);
        let _ = tab.browser.Destroy();
        let _ = DestroyWindow(tab.host);
    }
}

fn close_tab(p: usize) {
    let panel = app().panels[p].clone();
    if panel.tabs.len() < 2 {
        return; // a panel always keeps one tab
    }
    let index = panel.active;
    let next = index.min(panel.tabs.len() - 2);
    update(|a| {
        a.panels[p].tabs.remove(index);
        a.panels[p].active = next;
    });
    send(panel.strip, TCM_DELETEITEM, index, 0);
    send(panel.strip, TCM_SETCURSEL, next, 0);
    destroy_tab(&panel.tabs[index]);
    layout();
    refresh(app().panels[p].tabs[next].id);
    focus_view();
}

/// Update the tab caption and address bar after a tab changes folder.
fn refresh(id: usize) {
    for panel in app().panels {
        let Some(i) = panel.tabs.iter().position(|t| t.id == id) else { continue };
        // SAFETY: asking a live browser for its view.
        if let Ok(view) = unsafe { panel.tabs[i].browser.GetCurrentView::<IShellView>() } {
            skin::watch_view(&view);
        }
        skin::apply_view(panel.tabs[i].host);
        let Ok(pidl) = Pidl::current(&panel.tabs[i].browser) else { return };
        if let Ok(name) = pidl.name(SIGDN_NORMALDISPLAY) {
            set_tab_text(panel.strip, i, &name, false);
        }
        if i == panel.active {
            if let Ok(path) = pidl.name(SIGDN_DESKTOPABSOLUTEEDITING) {
                // SAFETY: the HSTRING outlives the call.
                let _ = unsafe { SetWindowTextW(panel.address, &path) };
            }
        }
    }
}

/// Redraw everything in the current theme.
fn retheme() {
    let a = app();
    // SAFETY: reading our own window's menu.
    let menu = unsafe { GetMenu(a.main) };
    let checked = match skin::mode() {
        Mode::Auto => THEME_AUTO,
        Mode::Light => THEME_LIGHT,
        Mode::Dark => THEME_DARK,
        Mode::Custom => THEME_CUSTOM,
    };
    let presets = THEME_PRESET..THEME_PRESET + theme::BUILT_IN.len() as u16;
    let preset = presets.clone().find(|id| skin::is_preset((id - THEME_PRESET) as usize));
    let checked = preset.unwrap_or(checked);
    for id in (THEME_AUTO..=THEME_CUSTOM).chain(presets) {
        let state = if id == checked { MF_CHECKED } else { MF_UNCHECKED };
        // SAFETY: our own menu.
        unsafe { CheckMenuItem(menu, id as u32, (MF_BYCOMMAND | state).0) };
    }
    skin::apply_window(a.main, menu);
    a.panels.iter().flat_map(|p| &p.tabs).for_each(|t| skin::apply_view(t.host));
}

/// Position every control to match the chosen layout.
fn layout() {
    let a = app();
    let mut area = RECT::default();
    // SAFETY: `area` is a valid out pointer.
    if unsafe { GetClientRect(a.main, &mut area) }.is_err() {
        return;
    }
    let (half_w, half_h) = (area.right / 2, area.bottom / 2);
    let (strip_h, edit_h, gap) = (scale(26), scale(24), scale(2));
    let place = |hwnd: HWND, show: bool, x: i32, y: i32, w: i32, h: i32| {
        // SAFETY: moving and showing our own child windows.
        unsafe {
            let _ = MoveWindow(hwnd, x, y, w.max(0), h.max(0), true);
            let _ = ShowWindow(hwnd, if show { SW_SHOW } else { SW_HIDE });
        }
    };
    for (p, panel) in a.panels.iter().enumerate() {
        let cell = LAYOUTS[a.layout].get(p);
        let &(cx, cy, cw, ch) = cell.unwrap_or(&(0, 0, 0, 0));
        let (x, y) = (cx * half_w + gap, cy * half_h + gap);
        let (w, h) = (cw * half_w - 2 * gap, ch * half_h - 2 * gap);
        let body = h - strip_h - edit_h;
        place(panel.strip, cell.is_some(), x, y, w, strip_h);
        place(panel.address, cell.is_some(), x, y + strip_h, w, edit_h);
        for (i, tab) in panel.tabs.iter().enumerate() {
            let show = cell.is_some() && i == panel.active;
            place(tab.host, show, x, y + strip_h + edit_h, w, body);
            let rect = RECT { left: 0, top: 0, right: w.max(0), bottom: body.max(0) };
            // SAFETY: `rect` is a live local.
            let _ = unsafe { tab.browser.SetRect(None, rect) };
        }
    }
}

/// Copy the selection in panel `p` to the folder open in the next visible panel.
/// Windows shows progress, asks before overwriting and handles elevation.
fn copy_to_next(p: usize) -> Result<()> {
    let a = app();
    let visible = LAYOUTS[a.layout].len();
    if visible < 2 {
        return Ok(());
    }
    let from = &a.panels[p];
    let to = &a.panels[(p + 1) % visible];
    let target = Pidl::current(&to.tabs[to.active].browser)?;
    // SAFETY: COM calls on live interfaces; `target` outlives the call using it.
    unsafe {
        let view: IShellView = from.tabs[from.active].browser.GetCurrentView()?;
        let Ok(selection) = view.GetItemObject::<IDataObject>(SVGIO_SELECTION) else {
            return Ok(()); // nothing selected
        };
        let folder: IShellItem = SHCreateItemFromIDList(target.0)?;
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOwnerWindow(a.main)?;
        op.SetOperationFlags(FOF_ALLOWUNDO)?;
        op.CopyItems(&selection, &folder)?;
        op.PerformOperations()
    }
}

/// Navigate the active tab of panel `p` to whatever is typed in its address bar.
fn go_to_address(p: usize) -> Result<()> {
    let panel = app().panels[p].clone();
    let mut text = [0u16; 2048];
    // SAFETY: the API is bounded by the slice length.
    let len = unsafe { GetWindowTextW(panel.address, &mut text) } as usize;
    let pidl = Pidl::parse(&String::from_utf16_lossy(&text[..len]))?;
    // SAFETY: the ID list is valid for the duration of the call.
    unsafe { panel.tabs[panel.active].browser.BrowseToIDList(pidl.0, SBSP_ABSOLUTE) }
}

fn command(id: u16) -> Result<()> {
    let a = app();
    let p = a.focus;
    let panel = &a.panels[p];
    let tab = &panel.tabs[panel.active];
    let browse = |flags| {
        // SAFETY: relative navigation takes no ID list.
        unsafe { tab.browser.BrowseToIDList(std::ptr::null(), flags) }
    };
    match id {
        0..=4 => {
            update(|a| {
                a.layout = id as usize;
                if a.focus >= LAYOUTS[a.layout].len() {
                    a.focus = 0;
                }
            });
            layout();
            // Panels that were hidden until now get the theme again.
            retheme();
            focus_view();
        }
        NEW_TAB => add_tab(p, &Pidl::current(&tab.browser).or_else(|_| Pidl::parse(HOME))?)?,
        CLOSE_TAB => close_tab(p),
        BACK => browse(SBSP_NAVIGATEBACK)?,
        FORWARD => browse(SBSP_NAVIGATEFORWARD)?,
        UP => browse(SBSP_PARENT)?,
        ADDRESS => {
            send(panel.address, EM_SETSEL, 0, -1);
            // SAFETY: our own control.
            let _ = unsafe { SetFocus(Some(panel.address)) };
        }
        COPY_NEXT => copy_to_next(p)?,
        THEME_AUTO..=THEME_CUSTOM => {
            let modes = [Mode::Auto, Mode::Light, Mode::Dark, Mode::Custom];
            skin::set_mode(modes[(id - THEME_AUTO) as usize]);
            retheme();
        }
        THEME_IMPORT => {
            skin::import(a.main)?;
            retheme();
        }
        THEME_EXPORT => skin::export(a.main)?,
        THEME_PRESET.. => {
            skin::set_preset((id - THEME_PRESET) as usize);
            retheme();
        }
        _ => {}
    }
    Ok(())
}

/// Double-click on a tab closes it; on the empty strip beside the tabs, opens one.
fn tab_double_click(screen: POINT) {
    let a = app();
    for (p, panel) in a.panels.iter().enumerate().take(LAYOUTS[a.layout].len()) {
        let mut rect = RECT::default();
        let mut point = screen;
        // SAFETY: valid out pointers and our own control.
        let inside = unsafe {
            GetWindowRect(panel.strip, &mut rect).is_ok()
                && PtInRect(&rect, screen).as_bool()
                && ScreenToClient(panel.strip, &mut point).as_bool()
        };
        if !inside {
            continue;
        }
        update(|a| a.focus = p);
        let mut hit = TCHITTESTINFO { pt: point, ..Default::default() };
        let index = send(panel.strip, TCM_HITTEST, 0, &mut hit as *mut _ as isize);
        if index < 0 {
            report(command(NEW_TAB));
        } else if index as usize == app().panels[p].active {
            close_tab(p);
        }
        return;
    }
}

/// Report a failure. A cancelled operation is not worth a message.
fn report(result: Result<()>) {
    if let Err(e) = result {
        if e.code() != ERROR_CANCELLED.to_hresult() {
            let text = HSTRING::from(e.message());
            // SAFETY: the HSTRING outlives the call.
            unsafe { MessageBoxW(Some(app().main), &text, w!("Explorer Panels"), MB_ICONWARNING) };
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ready = APP.with_borrow(|a| a.panels.len() == 4 && a.panels.iter().all(|p| !p.tabs.is_empty()));
    match msg {
        WM_SIZE if ready => layout(),
        WM_COMMAND if ready && lparam.0 == 0 => report(command(wparam.0 as u16)),
        WM_SETFOCUS if ready => focus_view(),
        WM_SETTINGCHANGE if ready && skin::mode() == Mode::Auto => retheme(),
        WM_ERASEBKGND => {
            skin::erase(hwnd, HDC(wparam.0 as *mut _));
            return LRESULT(1);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => return skin::control_color(HDC(wparam.0 as *mut _)),
        WM_MEASUREITEM => {
            // SAFETY: for WM_MEASUREITEM, lparam points to a MEASUREITEMSTRUCT.
            let item = unsafe { &mut *(lparam.0 as *mut MEASUREITEMSTRUCT) };
            let label = menu_label(item.itemData);
            skin::measure_menu(item, &label, item.itemData >= BAR as usize);
            return LRESULT(1);
        }
        WM_DRAWITEM => {
            // SAFETY: for WM_DRAWITEM, lparam points to a DRAWITEMSTRUCT.
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            skin::draw_menu(item, &menu_label(item.itemData), item.itemData >= BAR as usize);
            return LRESULT(1);
        }
        WM_NAVIGATED => refresh(wparam.0),
        WM_NOTIFY => {
            // SAFETY: for WM_NOTIFY, lparam points to an NMHDR sent by our control.
            let header = unsafe { &*(lparam.0 as *const NMHDR) };
            let (from, code) = (header.hwndFrom, header.code);
            if code == TCN_SELCHANGE {
                if let Some(p) = app().panels.iter().position(|p| p.strip == from) {
                    let i = send(from, TCM_GETCURSEL, 0, 0).max(0) as usize;
                    update(|a| {
                        a.panels[p].active = i;
                        a.focus = p;
                    });
                    layout();
                    refresh(app().panels[p].tabs[i].id);
                }
            }
        }
        WM_CLOSE => {
            let mut panels = Vec::new();
            update(|a| panels = std::mem::take(&mut a.panels));
            panels.iter().flat_map(|p| &p.tabs).for_each(destroy_tab);
            // SAFETY: destroying our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        // SAFETY: ends this thread's message loop.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: default handling with the values Windows gave us.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

/// Best-effort process mitigations (Cargo feature `hardened`).
#[cfg(feature = "hardened")]
fn harden() {
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::SystemServices::*;
    use windows::Win32::System::Threading::*;
    // SAFETY: each policy struct is a live local passed with its exact size.
    unsafe {
        // Crash immediately on heap corruption.
        let _ = HeapSetInformation(None, HeapEnableTerminationOnCorruption, None, 0);
        // Never load DLLs from the current directory or PATH.
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        // Block legacy injection hooks (AppInit DLLs and the like).
        let mut ext = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
        ext.Anonymous.Flags = 1;
        let _ = SetProcessMitigationPolicy(
            ProcessExtensionPointDisablePolicy,
            &ext as *const _ as *const _,
            size_of_val(&ext),
        );
        // Refuse DLLs from network shares or low-integrity locations.
        let mut img = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
        img.Anonymous.Flags = 0b11;
        let _ = SetProcessMitigationPolicy(
            ProcessImageLoadPolicy,
            &img as *const _ as *const _,
            size_of_val(&img),
        );
    }
}

fn create_menu() -> Result<(HMENU, HACCEL)> {
    // SAFETY: owner-drawn items carry a number, not a pointer; Windows copies
    // the accelerator slice.
    unsafe {
        let bar = CreateMenu()?;
        let popups = [CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?];
        // An owner-drawn item's "string" argument is just an integer we get back.
        let data = |id: u16| PCWSTR(id as usize as *const u16);
        let ids = COMMANDS.map(|c| (usize::from(c.0 >= 5), c.0));
        for (menu, id) in ids.into_iter().chain(THEMES.map(|t| (2, t.0))) {
            AppendMenuW(popups[menu], MF_OWNERDRAW, id as usize, data(id))?;
        }
        AppendMenuW(popups[2], MF_SEPARATOR, 0, None)?;
        for id in (THEME_PRESET..).take(theme::BUILT_IN.len()) {
            AppendMenuW(popups[2], MF_OWNERDRAW, id as usize, data(id))?;
        }
        for (popup, id) in popups.into_iter().zip(BAR..) {
            AppendMenuW(bar, MF_POPUP | MF_OWNERDRAW, popup.0 as usize, data(id))?;
        }
        let keys = COMMANDS.map(|(id, _, flags, key)| ACCEL { fVirt: flags | FVIRTKEY, key, cmd: id });
        Ok((bar, CreateAcceleratorTableW(&keys)?))
    }
}

/// Create the window and run until it is closed.
pub fn run() -> Result<()> {
    #[cfg(feature = "hardened")]
    harden();

    // SAFETY: standard single-threaded Win32 start-up. Every pointer passed
    // refers to a local or static that outlives the call.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        OleInitialize(None)?; // required for drag-and-drop and the clipboard
        InitCommonControls();

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: CS_DBLCLKS, // the empty part of a tab strip clicks through to us
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("ExplorerPanels"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (menu, accelerators) = create_menu()?;
        let main = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            &HSTRING::from(concat!("Explorer Panels ", env!("CARGO_PKG_VERSION"))),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, scale(1200), scale(800),
            None,
            Some(menu),
            Some(instance),
            None,
        )?;

        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut _),
            Default::default(),
        )?;
        let font = CreateFontIndirectW(&metrics.lfMessageFont);
        skin::load(font);

        let mut panels = Vec::new();
        for _ in 0..4 {
            let strip = child(main, w!("SysTabControl32"), 0)?;
            let address = child(main, w!("EDIT"), WS_BORDER.0 | ES_AUTOHSCROLL as u32)?;
            for control in [strip, address] {
                send(control, WM_SETFONT, font.0 as usize, 1);
            }
            skin::subclass(strip);
            panels.push(Panel { strip, address, ..Default::default() });
        }
        update(|a| *a = App { main, panels, layout: 0, focus: 0 });
        let home = Pidl::parse(HOME)?;
        for p in 0..4 {
            add_tab(p, &home)?;
        }
        retheme();
        let _ = ShowWindow(main, SW_SHOW);
        layout();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let a = app();
            // Remember which panel has the keyboard focus.
            let focused = GetFocus();
            let owner = a.panels.iter().position(|p| {
                focused == p.address
                    || focused == p.strip
                    || p.tabs.iter().any(|t| IsChild(t.host, focused).as_bool())
            });
            if let Some(p) = owner {
                update(|a| a.focus = p);
            }
            let a = app();
            let Some(panel) = a.panels.get(a.focus) else {
                DispatchMessageW(&msg);
                continue;
            };
            if msg.message == WM_LBUTTONDBLCLK
                && (msg.hwnd == main || a.panels.iter().any(|p| p.strip == msg.hwnd))
            {
                tab_double_click(msg.pt);
                continue;
            }
            // Double-click in the address bar selects all of it, not just a word.
            if msg.message == WM_LBUTTONDBLCLK && a.panels.iter().any(|p| p.address == msg.hwnd) {
                send(msg.hwnd, EM_SETSEL, 0, -1);
                continue;
            }
            if msg.message == WM_KEYDOWN && msg.hwnd == panel.address && msg.wParam.0 == VK_RETURN.0 as usize {
                report(go_to_address(a.focus));
                continue;
            }
            // Our shortcuts first, then the file view's (Ctrl+C, Ctrl+V, Del, F2 ...).
            if (msg.hwnd == main || IsChild(main, msg.hwnd).as_bool())
                && TranslateAcceleratorW(main, accelerators, &msg) != 0
            {
                continue;
            }
            if let Some(tab) = panel.tabs.get(panel.active) {
                if IsChild(tab.host, msg.hwnd).as_bool() {
                    if let Ok(view) = tab.browser.GetCurrentView::<IShellView>() {
                        if view.TranslateAccelerator(&msg) == S_OK {
                            continue;
                        }
                    }
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = DeleteObject(font.into());
        OleUninitialize();
    }
    Ok(())
}
