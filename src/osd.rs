use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, InvalidateRect, SelectObject, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, FW_BOLD, FW_SEMIBOLD, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, KillTimer, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW,
    HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::OsdPosition;
use crate::theme::{self, rc, BG, RUST, TEXT};

const WIDTH: i32 = 370;
const HEIGHT: i32 = 84;
const MARGIN: i32 = 20;
const ALPHA: u32 = 195;
const HOLD_MS: u128 = 1000;
const FADE_MS: u128 = 2500;
const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 16;

thread_local! {
    static OSD_WINDOW: Cell<usize> = const { Cell::new(0) };
    static TEXT_BUF: RefCell<String> = const { RefCell::new(String::new()) };
    static SHOWN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    // Fonts: (header 11pt bold, device name 13pt semibold), created once.
    static FONTS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut client);

    // Double-buffer so mid-fade text updates never flicker.
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, client.right, client.bottom);
    let old = SelectObject(mem, bmp as _);

    // Matte black card; the outer rounded corners and 1px rust-orange border come from DWM.
    theme::fill_rect(mem, &client, BG);

    // 4px rounded accent bar on the left (anti-aliased via GDI+).
    theme::round_rect(mem, &rc(14, 18, 18, client.bottom - 18), 2, Some(RUST), None);

    // Logo.
    theme::draw_logo(mem, 28, (client.bottom - 42) / 2, 42);

    let (header_font, name_font) = FONTS.with(|f| f.get());
    let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
    theme::draw_text(
        mem,
        header_font as *mut c_void,
        RUST,
        &rc(84, 16, client.right - 18, 38),
        "OXIDESOUND \u{2022} AUDIO OUTPUT",
        flags,
    );
    let name = TEXT_BUF.with(|t| t.borrow().clone());
    theme::draw_text(
        mem,
        name_font as *mut c_void,
        TEXT,
        &rc(84, 40, client.right - 18, 68),
        &name,
        flags,
    );

    BitBlt(hdc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

unsafe fn on_timer(hwnd: HWND) {
    let Some(start) = SHOWN_AT.with(|s| s.get()) else {
        return;
    };
    let elapsed = start.elapsed().as_millis();
    if elapsed < HOLD_MS {
        return;
    }
    let fade = elapsed - HOLD_MS;
    if fade >= FADE_MS {
        KillTimer(hwnd, TIMER_ID);
        ShowWindow(hwnd, SW_HIDE);
        SHOWN_AT.with(|s| s.set(None));
        return;
    }
    // Ease-out fade: drops smoothly down to 0 over FADE_MS.
    let t = fade as f32 / FADE_MS as f32;
    let alpha = (ALPHA as f32 * (1.0 - t) * (1.0 - t)).round() as u8;
    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER if wparam == TIMER_ID => {
            on_timer(hwnd);
            0
        }
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Creates the (hidden) banner window. Must be called on the UI thread.
pub fn init() {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = theme::wide("OxideSoundOsdWindow");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            HEIGHT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        // Native Windows 11 rounding + rust-orange border (no HRGN clipping, so DWM stays anti-aliased).
        theme::style_window(hwnd, Some(0x001A5DE8));
        SetLayeredWindowAttributes(hwnd, 0, ALPHA as u8, LWA_ALPHA);

        // 11pt and 13pt at 96 DPI.
        let header = theme::make_font(-15, FW_BOLD as i32) as usize;
        let name = theme::make_font(-17, FW_SEMIBOLD as i32) as usize;
        FONTS.with(|f| f.set((header, name)));
        OSD_WINDOW.with(|w| w.set(hwnd as usize));
    }
}

/// Shows (or refreshes) the banner with `name` at the given screen corner.
pub fn show(name: &str, position: OsdPosition) {
    let hwnd = OSD_WINDOW.with(|w| w.get()) as HWND;
    if hwnd.is_null() {
        return;
    }
    TEXT_BUF.with(|t| *t.borrow_mut() = name.to_string());
    SHOWN_AT.with(|s| s.set(Some(Instant::now())));

    unsafe {
        let mut work: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut c_void, 0);
        let x = match position {
            OsdPosition::BottomRight | OsdPosition::TopRight => work.right - WIDTH - MARGIN,
            OsdPosition::BottomLeft | OsdPosition::TopLeft => work.left + MARGIN,
        };
        let y = match position {
            OsdPosition::BottomRight | OsdPosition::BottomLeft => work.bottom - HEIGHT - MARGIN,
            OsdPosition::TopRight | OsdPosition::TopLeft => work.top + MARGIN,
        };

        SetLayeredWindowAttributes(hwnd, 0, ALPHA as u8, LWA_ALPHA);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, WIDTH, HEIGHT, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        InvalidateRect(hwnd, std::ptr::null(), 0);
        SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None);
    }
}
