//! Settings window: a fully custom-painted, borderless matte-black & rust-orange UI.
//! There are no native child controls, so no light-themed Win32 control can leak through.

use std::cell::RefCell;
use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, GetTextExtentPoint32W, InvalidateRect, SelectObject, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
    PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetFocus, TrackMouseEvent, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, LoadCursorW,
    RegisterClassExW, SendMessageW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, IDC_HAND, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WNDCLASSEXW, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

use crate::audio::{self, AudioDevice};
use crate::config::{self, Config, OsdPosition};
use crate::theme::{self, rc, BG, BORDER, HOVER, MUTED, RUST, RUST_HI, SURFACE, TEXT, TITLEBAR};
use crate::{osd, tray};

const W: i32 = 452;
const TITLE_H: i32 = 38;
const PAD: i32 = 16;
const MAX_ROWS: usize = 6;
const ROW_H: i32 = 34;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_SETICON: u32 = 0x0080;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const SC_KEYMENU: usize = 0xF100;
const HTCAPTION: usize = 2;
const HTCLIENT: isize = 1;
const TME_LEAVE: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Minimize,
    Close,
    Device(usize),
    Hotkey,
    Toggle,
    Position(usize),
}

#[derive(Clone)]
struct Gui {
    hwnd: usize,
    /// title, body, body semibold, section label, small, small semibold
    fonts: [usize; 6],
    devices: Vec<AudioDevice>,
    cfg: Config,
    hover: Hit,
    recording: bool,
    status: String,
}

struct Layout {
    height: i32,
    cards: [RECT; 3],
    rows: Vec<RECT>,
    hotkey: RECT,
    toggle_row: RECT,
    toggle: RECT,
    pills: [RECT; 4],
    status: RECT,
    minimize: RECT,
    close: RECT,
}

thread_local! {
    static STATE: RefCell<Option<Gui>> = const { RefCell::new(None) };
    static ICONS: RefCell<(usize, usize)> = const { RefCell::new((0, 0)) };
}

fn layout(device_count: usize) -> Layout {
    let (l, r) = (PAD, W - PAD);
    let rows_n = device_count.clamp(1, MAX_ROWS);

    let c1_top = TITLE_H + PAD;
    let rows: Vec<RECT> = (0..rows_n as i32)
        .map(|i| rc(l + 8, c1_top + 34 + i * (ROW_H + 2), r - 8, c1_top + 34 + i * (ROW_H + 2) + ROW_H))
        .collect();
    let c1 = rc(l, c1_top, r, rows.last().map_or(c1_top + 34, |x| x.bottom) + 10);

    let c2_top = c1.bottom + 12;
    let hotkey = rc(l + 12, c2_top + 34, r - 12, c2_top + 34 + 40);
    let c2 = rc(l, c2_top, r, hotkey.bottom + 12);

    let c3_top = c2.bottom + 12;
    let toggle_row = rc(l + 12, c3_top + 32, r - 12, c3_top + 32 + 30);
    let toggle = rc(toggle_row.right - 42, toggle_row.top + 4, toggle_row.right, toggle_row.top + 26);
    let pill_w = (r - l - 22 - 3 * 6) / 4;
    let pill_top = toggle_row.bottom + 8;
    let pills = std::array::from_fn(|i| {
        let x = l + 11 + i as i32 * (pill_w + 6);
        rc(x, pill_top, x + pill_w, pill_top + 32)
    });
    let c3 = rc(l, c3_top, r, pill_top + 32 + 12);

    let status = rc(l + 4, c3.bottom + 8, r - 4, c3.bottom + 28);
    Layout {
        height: status.bottom + 12,
        cards: [c1, c2, c3],
        rows,
        hotkey,
        toggle_row,
        toggle,
        pills,
        status,
        minimize: rc(W - 92, 0, W - 46, TITLE_H),
        close: rc(W - 46, 0, W, TITLE_H),
    }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(lay: &Layout, device_count: usize, x: i32, y: i32) -> Hit {
    if inside(&lay.close, x, y) {
        return Hit::Close;
    }
    if inside(&lay.minimize, x, y) {
        return Hit::Minimize;
    }
    for (i, row) in lay.rows.iter().enumerate() {
        if i < device_count && inside(row, x, y) {
            return Hit::Device(i);
        }
    }
    if inside(&lay.hotkey, x, y) {
        return Hit::Hotkey;
    }
    if inside(&lay.toggle_row, x, y) {
        return Hit::Toggle;
    }
    for (i, p) in lay.pills.iter().enumerate() {
        if inside(p, x, y) {
            return Hit::Position(i);
        }
    }
    Hit::None
}

fn with_gui<R>(f: impl FnOnce(&mut Gui) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn gui_hwnd() -> Option<HWND> {
    STATE.with(|s| s.borrow().as_ref().map(|g| g.hwnd as HWND))
}

fn invalidate(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

fn set_status(hwnd: HWND, text: &str) {
    with_gui(|g| g.status = text.to_string());
    invalidate(hwnd);
}

fn text_width(hdc: *mut c_void, font: usize, s: &str) -> i32 {
    unsafe {
        let old = SelectObject(hdc, font as _);
        let w = theme::wide(s);
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, w.as_ptr(), w.len() as i32 - 1, &mut size);
        SelectObject(hdc, old);
        size.cx
    }
}

// ---------------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------------

unsafe fn paint_ui(hdc: *mut c_void, g: &Gui, w: i32, h: i32) {
    let [f_title, f_body, f_semi, f_label, f_small, f_small_semi] = g.fonts.map(|f| f as *mut c_void);
    let lay = layout(g.devices.len());
    let line = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;

    // Window background; Windows 11 DWM renders the rounded outer corners and 1px rust-orange border.
    theme::fill_rect(hdc, &rc(0, 0, w, h), BG);

    // Title bar.
    theme::fill_rect(hdc, &rc(0, 0, w, TITLE_H), TITLEBAR);
    theme::fill_rect(hdc, &rc(0, TITLE_H - 1, w, TITLE_H), BORDER);
    theme::draw_logo(hdc, 14, 10, 18);
    theme::draw_text(hdc, f_title, TEXT, &rc(40, 0, 200, TITLE_H - 1), "OxideSound", line);
    let title_w = text_width(hdc, g.fonts[0], "OxideSound");
    let sub_w = text_width(hdc, g.fonts[3], "Settings");
    let pill = rc(40 + title_w + 10, 10, 40 + title_w + 10 + sub_w + 18, 28);
    theme::round_rect(hdc, &pill, 9, None, Some((RUST, 1)));
    theme::draw_text(hdc, f_label, RUST, &pill, "Settings", line | DT_CENTER);

    // Minimize / close buttons.
    if g.hover == Hit::Minimize {
        theme::fill_rect(hdc, &lay.minimize, HOVER);
    }
    let (mx, my) = ((lay.minimize.left + lay.minimize.right) / 2, TITLE_H / 2);
    theme::line(hdc, TEXT, (mx - 5, my), (mx + 5, my));
    if g.hover == Hit::Close {
        theme::fill_rect(hdc, &lay.close, RUST);
    }
    let (cx, cy) = ((lay.close.left + lay.close.right) / 2, TITLE_H / 2);
    theme::line(hdc, TEXT, (cx - 5, cy - 5), (cx + 5, cy + 5));
    theme::line(hdc, TEXT, (cx - 5, cy + 5), (cx + 5, cy - 5));

    // Cards.
    let titles = ["OUTPUT DEVICE", "GLOBAL HOTKEY", "NOTIFICATION BANNER"];
    for (card, title) in lay.cards.iter().zip(titles) {
        theme::round_rect(hdc, card, 12, Some(SURFACE), Some((BORDER, 1)));
        theme::draw_text(hdc, f_label, RUST, &rc(card.left + 14, card.top + 8, card.right - 14, card.top + 28), title, line);
    }

    // Output devices.
    if g.devices.is_empty() {
        let r = &lay.rows[0];
        theme::draw_text(hdc, f_body, MUTED, &rc(r.left + 6, r.top, r.right, r.bottom), "No active playback devices", line);
    }
    for (i, d) in g.devices.iter().enumerate().take(MAX_ROWS) {
        let row = &lay.rows[i];
        let hovered = g.hover == Hit::Device(i);
        if d.is_default {
            theme::round_rect(hdc, row, 8, Some(BG), Some((RUST, 1)));
        } else if hovered {
            theme::round_rect(hdc, row, 8, Some(HOVER), None);
        }
        let name_color = if d.is_default || hovered { TEXT } else { MUTED };
        let font = if d.is_default { f_semi } else { f_body };
        theme::draw_text(hdc, font, name_color, &rc(row.left + 12, row.top, row.right - 92, row.bottom), &d.name, line);
        let badge = rc(row.right - 84, row.top + 7, row.right - 10, row.bottom - 7);
        if d.is_default {
            theme::round_rect(hdc, &badge, 10, Some(RUST), None);
            theme::draw_text(hdc, f_label, TEXT, &badge, "ACTIVE", line | DT_CENTER);
        } else if hovered {
            theme::round_rect(hdc, &badge, 10, None, Some((RUST_HI, 1)));
            theme::draw_text(hdc, f_label, RUST_HI, &badge, "Switch", line | DT_CENTER);
        }
    }

    // Hotkey pill.
    let hk_hover = g.hover == Hit::Hotkey;
    let border = if g.recording { (RUST, 2) } else if hk_hover { (RUST_HI, 1) } else { (BORDER, 1) };
    theme::round_rect(hdc, &lay.hotkey, 10, Some(BG), Some(border));
    let hk = &lay.hotkey;
    if g.recording {
        theme::draw_text(hdc, f_semi, RUST, &rc(hk.left + 14, hk.top, hk.right - 110, hk.bottom), "Press the new key combination\u{2026}", line);
        theme::draw_text(hdc, f_small, MUTED, &rc(hk.left, hk.top, hk.right - 14, hk.bottom), "Esc to cancel", line | DT_RIGHT);
    } else {
        match g.cfg.hotkey.as_deref() {
            Some(combo) => theme::draw_text(hdc, f_semi, TEXT, &rc(hk.left + 14, hk.top, hk.right - 110, hk.bottom), combo, line),
            None => theme::draw_text(hdc, f_body, MUTED, &rc(hk.left + 14, hk.top, hk.right - 110, hk.bottom), "Not set", line),
        }
        theme::draw_text(hdc, f_small, MUTED, &rc(hk.left, hk.top, hk.right - 14, hk.bottom), "Click to change", line | DT_RIGHT);
    }

    // Banner toggle.
    let tr = &lay.toggle_row;
    theme::draw_text(hdc, f_body, TEXT, &rc(tr.left, tr.top, tr.right - 56, tr.bottom), "Show OSD notification banner", line);
    let on = g.cfg.show_osd;
    let track = if on { RUST } else { BORDER };
    theme::round_rect(hdc, &lay.toggle, 11, Some(if g.hover == Hit::Toggle && on { RUST_HI } else { track }), None);
    let knob_x = if on { lay.toggle.right - 19 } else { lay.toggle.left + 4 };
    theme::circle(hdc, &rc(knob_x, lay.toggle.top + 4, knob_x + 15, lay.toggle.top + 19), TEXT);

    // Position pills (anti-aliased via GDI+, sized so all 4 labels fit with zero ellipsis).
    let pill_flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_CENTER;
    for (i, pos) in OsdPosition::ALL.iter().enumerate() {
        let r = &lay.pills[i];
        let selected = *pos == g.cfg.osd_position;
        let hovered = g.hover == Hit::Position(i);
        if selected {
            theme::round_rect(hdc, r, 16, Some(RUST), None);
            theme::draw_text(hdc, f_small_semi, TEXT, r, pos.label(), pill_flags);
        } else if hovered {
            theme::round_rect(hdc, r, 16, Some(HOVER), Some((RUST_HI, 1)));
            theme::draw_text(hdc, f_small, TEXT, r, pos.label(), pill_flags);
        } else {
            theme::round_rect(hdc, r, 16, Some(BG), Some((BORDER, 1)));
            theme::draw_text(hdc, f_small, MUTED, r, pos.label(), pill_flags);
        }
    }

    // Status line.
    theme::draw_text(hdc, f_small, MUTED, &lay.status, &g.status, line);
}

unsafe fn on_paint(hwnd: HWND) {
    let Some(g) = STATE.with(|s| s.borrow().clone()) else {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        BeginPaint(hwnd, &mut ps);
        EndPaint(hwnd, &ps);
        return;
    };
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut client);
    let (w, h) = (client.right, client.bottom);

    // Double-buffer to avoid flicker.
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, bmp as _);
    paint_ui(mem, &g, w, h);
    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

// ---------------------------------------------------------------------------------------------
// Behaviour
// ---------------------------------------------------------------------------------------------

/// Re-syncs the window with the current audio state and `config.json`.
pub fn refresh() {
    let Some(hwnd) = gui_hwnd() else {
        return;
    };
    let devices = audio::list_playback_devices().unwrap_or_default();
    let cfg = Config::load();
    let height = layout(devices.len()).height;
    with_gui(|g| {
        g.devices = devices;
        g.cfg = cfg;
    });
    unsafe {
        resize(hwnd, height);
    }
    invalidate(hwnd);
}

unsafe fn resize(hwnd: HWND, height: i32) {
    let mut client: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut client);
    if client.bottom != height {
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, W, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

unsafe fn switch_device(hwnd: HWND, index: usize) {
    let Some(id) = with_gui(|g| g.devices.get(index).filter(|d| !d.is_default).map(|d| d.id.clone())).flatten() else {
        return;
    };
    match audio::set_default_playback_device(&id) {
        Ok(d) => {
            tray::after_switch(d.name.clone());
            set_status(hwnd, &format!("Switched to: {}", d.name));
        }
        Err(e) => set_status(hwnd, &e),
    }
}

fn apply_hotkey(hwnd: HWND, combo: String) {
    if let Err(e) = config::parse_hotkey(&combo) {
        set_status(hwnd, &e);
        return;
    }
    let mut cfg = Config::load();
    if cfg.hotkey.as_deref() == Some(combo.as_str()) {
        set_status(hwnd, &format!("Hotkey is already {combo}"));
        return;
    }
    let old = cfg.hotkey.clone();
    cfg.hotkey = Some(combo.clone());
    if let Err(e) = cfg.save() {
        set_status(hwnd, &e);
        return;
    }
    match tray::apply_hotkey_now() {
        Ok(()) => {
            refresh();
            set_status(hwnd, &format!("Hotkey set to: {combo}"));
        }
        Err(e) => {
            cfg.hotkey = old;
            let _ = cfg.save();
            let _ = tray::apply_hotkey_now();
            set_status(hwnd, &e);
        }
    }
}

unsafe fn key_down(hwnd: HWND, vk: u32) -> bool {
    if !with_gui(|g| g.recording).unwrap_or(false) {
        return false;
    }
    let is_modifier = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
    if is_modifier {
        return true;
    }
    if vk == VK_ESCAPE as u32 {
        with_gui(|g| g.recording = false);
        set_status(hwnd, "Hotkey change cancelled");
        return true;
    }
    let down = |k: u16| GetKeyState(k as i32) < 0;
    let mut parts: Vec<String> = Vec::new();
    if down(VK_CONTROL) {
        parts.push("Ctrl".into());
    }
    if down(VK_MENU) {
        parts.push("Alt".into());
    }
    if down(VK_SHIFT) {
        parts.push("Shift".into());
    }
    if down(VK_LWIN) || down(VK_RWIN) {
        parts.push("Win".into());
    }
    let Some(key) = config::key_name(vk) else {
        set_status(hwnd, "That key is not supported for hotkeys");
        return true;
    };
    if parts.is_empty() {
        set_status(hwnd, "Include at least one of Ctrl, Alt, Shift or Win");
        return true;
    }
    parts.push(key);
    with_gui(|g| g.recording = false);
    apply_hotkey(hwnd, parts.join("+"));
    true
}

unsafe fn on_click(hwnd: HWND, x: i32, y: i32) {
    let hit = with_gui(|g| hit_test(&layout(g.devices.len()), g.devices.len(), x, y)).unwrap_or(Hit::None);
    if hit != Hit::Hotkey && with_gui(|g| std::mem::replace(&mut g.recording, false)).unwrap_or(false) {
        invalidate(hwnd);
    }
    match hit {
        Hit::None => {
            if y < TITLE_H {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
            }
        }
        Hit::Minimize => {
            ShowWindow(hwnd, SW_MINIMIZE);
        }
        Hit::Close => {
            DestroyWindow(hwnd);
        }
        Hit::Device(i) => switch_device(hwnd, i),
        Hit::Hotkey => {
            with_gui(|g| {
                g.recording = true;
                g.status = String::from("Recording\u{2026} press your new shortcut");
            });
            SetFocus(hwnd);
            invalidate(hwnd);
        }
        Hit::Toggle => {
            let mut cfg = Config::load();
            cfg.show_osd = !cfg.show_osd;
            if let Err(e) = cfg.save() {
                set_status(hwnd, &e);
            }
            tray::refresh_menu();
            refresh();
        }
        Hit::Position(i) => {
            let pos = OsdPosition::ALL[i];
            let mut cfg = Config::load();
            cfg.osd_position = pos;
            if let Err(e) = cfg.save() {
                set_status(hwnd, &e);
            }
            refresh();
            osd::show("Banner position preview", pos);
        }
    }
}

unsafe fn on_mouse_move(hwnd: HWND, x: i32, y: i32) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    TrackMouseEvent(&mut tme);
    let changed = with_gui(|g| {
        let hit = hit_test(&layout(g.devices.len()), g.devices.len(), x, y);
        let changed = g.hover != hit;
        g.hover = hit;
        changed
    });
    if changed == Some(true) {
        invalidate(hwnd);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = ((lparam & 0xFFFF) as i16 as i32, ((lparam >> 16) & 0xFFFF) as i16 as i32);
    match msg {
        WM_PAINT => {
            on_paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd, x, y);
            0
        }
        WM_MOUSELEAVE => {
            with_gui(|g| g.hover = Hit::None);
            invalidate(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            on_click(hwnd, x, y);
            0
        }
        WM_SETCURSOR => {
            let hand = (lparam & 0xFFFF) as isize == HTCLIENT
                && with_gui(|g| g.hover != Hit::None).unwrap_or(false);
            let cursor = LoadCursorW(std::ptr::null_mut(), if hand { IDC_HAND } else { IDC_ARROW });
            SetCursor(cursor);
            1
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if key_down(hwnd, wparam as u32) {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SYSCOMMAND if (wparam & 0xFFF0) == SC_KEYMENU => 0,
        WM_KILLFOCUS => {
            if with_gui(|g| std::mem::replace(&mut g.recording, false)).unwrap_or(false) {
                invalidate(hwnd);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if let Some(g) = STATE.with(|s| s.borrow_mut().take()) {
                for f in g.fonts {
                    DeleteObject(f as _);
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Opens the settings window, or brings it to the front if it is already open.
pub fn open() {
    if let Some(hwnd) = gui_hwnd() {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
        return;
    }

    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let (big, small) = ICONS.with(|i| {
            let mut i = i.borrow_mut();
            if i.0 == 0 {
                *i = (theme::app_icon(32) as usize, theme::app_icon(16) as usize);
            }
            *i
        });

        let class = theme::wide("OxideSoundSettingsWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: big as _,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: small as _,
        };
        RegisterClassExW(&wc); // fails harmlessly if already registered

        let devices = audio::list_playback_devices().unwrap_or_default();
        let height = layout(devices.len()).height;
        let x = (GetSystemMetrics(SM_CXSCREEN) - W) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        let title = theme::wide("OxideSound Settings");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
            if x < 0 { CW_USEDEFAULT } else { x },
            if y < 0 { CW_USEDEFAULT } else { y },
            W,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        SendMessageW(hwnd, WM_SETICON, 1, big as LPARAM);
        SendMessageW(hwnd, WM_SETICON, 0, small as LPARAM);
        // Rust-orange border (COLORREF 0x00BBGGRR = 0x001A5DE8) and Windows 11 DWM rounded corners.
        theme::style_window(hwnd, Some(0x001A5DE8));

        let fonts = [
            theme::make_font(-14, FW_SEMIBOLD as i32),
            theme::make_font(-15, FW_NORMAL as i32),
            theme::make_font(-15, FW_SEMIBOLD as i32),
            theme::make_font(-12, FW_BOLD as i32),
            theme::make_font(-13, FW_NORMAL as i32),
            theme::make_font(-13, FW_SEMIBOLD as i32),
        ]
        .map(|f| f as usize);

        STATE.with(|s| {
            *s.borrow_mut() = Some(Gui {
                hwnd: hwnd as usize,
                fonts,
                devices,
                cfg: Config::load(),
                hover: Hit::None,
                recording: false,
                status: String::from("Double-click the tray icon any time to reopen this window"),
            });
        });
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        invalidate(hwnd);
    }
}
