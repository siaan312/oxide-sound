//! Shared matte-black & rust-orange palette plus GDI helpers used by the OSD banner and settings window.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    AlphaBlend, CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, FillRect, SelectObject, SetBkMode, SetTextColor,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    FillModeAlternate, GdipAddPathArc, GdipAddPathRectangle, GdipClosePathFigure,
    GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush,
    GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawLine, GdipDrawPath,
    GdipFillEllipse, GdipFillPath, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdiplusStartup,
    GdiplusStartupInput, PixelOffsetModeHighQuality, SmoothingModeAntiAlias, UnitPixel,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, LoadImageW, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR,
};

pub const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

pub const BG: COLORREF = rgb(17, 17, 20); // #111114
pub const TITLEBAR: COLORREF = rgb(13, 13, 16); // #0D0D10
pub const SURFACE: COLORREF = rgb(26, 26, 31); // #1A1A1F
pub const BORDER: COLORREF = rgb(44, 44, 52); // #2C2C34
pub const HOVER: COLORREF = rgb(36, 36, 43); // #24242B
pub const RUST: COLORREF = rgb(232, 93, 26); // #E85D1A
pub const RUST_HI: COLORREF = rgb(255, 115, 46); // #FF732E
pub const TEXT: COLORREF = rgb(244, 244, 246); // #F4F4F6
pub const MUTED: COLORREF = rgb(154, 154, 166); // #9A9AA6

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub const fn rc(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

/// Creates a Segoe UI font (`height` in negative pixels, `weight` e.g. 400 / 600 / 700).
pub fn make_font(height: i32, weight: i32) -> *mut c_void {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            face.as_ptr(),
        ) as *mut c_void
    }
}

pub unsafe fn fill_rect(hdc: *mut c_void, r: &RECT, color: COLORREF) {
    let brush = CreateSolidBrush(color);
    FillRect(hdc, r, brush);
    DeleteObject(brush as _);
}

fn ensure_gdiplus() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| unsafe {
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        let mut token: usize = 0;
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());
    });
}

/// COLORREF (0x00BBGGRR) to opaque GDI+ ARGB.
fn argb(color: COLORREF) -> u32 {
    let (r, g, b) = (color & 0xFF, (color >> 8) & 0xFF, (color >> 16) & 0xFF);
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

macro_rules! rounded_path {
    ($l:expr, $t:expr, $w:expr, $h:expr, $r:expr) => {{
        let (l, t, w, h, d): (f32, f32, f32, f32, f32) = ($l, $t, $w, $h, $r * 2.0);
        let mut path = std::mem::zeroed();
        GdipCreatePath(FillModeAlternate, &mut path);
        if d > 0.01 {
            GdipAddPathArc(path, l, t, d, d, 180.0, 90.0);
            GdipAddPathArc(path, l + w - d, t, d, d, 270.0, 90.0);
            GdipAddPathArc(path, l + w - d, t + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, l, t + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        } else {
            GdipAddPathRectangle(path, l, t, w, h);
        }
        path
    }};
}

/// Draws an anti-aliased (GDI+) rounded rectangle. The optional border is drawn inside the bounds.
pub unsafe fn round_rect(
    hdc: *mut c_void,
    r: &RECT,
    radius: i32,
    fill: Option<COLORREF>,
    border: Option<(COLORREF, i32)>,
) {
    ensure_gdiplus();
    let mut g = std::mem::zeroed();
    GdipCreateFromHDC(hdc, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    let (l, t) = (r.left as f32, r.top as f32);
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let rad = (radius as f32).min(w.min(h) / 2.0);

    if let Some(color) = fill {
        let path = rounded_path!(l, t, w, h, rad);
        let mut brush = std::mem::zeroed();
        GdipCreateSolidFill(argb(color), &mut brush);
        GdipFillPath(g, brush as _, path);
        GdipDeleteBrush(brush as _);
        GdipDeletePath(path);
    }
    if let Some((color, width)) = border {
        let bw = width as f32;
        let half = bw / 2.0;
        let path = rounded_path!(l + half, t + half, w - bw, h - bw, (rad - half).max(0.0));
        let mut pen = std::mem::zeroed();
        GdipCreatePen1(argb(color), bw, UnitPixel, &mut pen);
        GdipDrawPath(g, pen, path);
        GdipDeletePen(pen);
        GdipDeletePath(path);
    }
    GdipDeleteGraphics(g);
}

/// Draws an anti-aliased filled circle/ellipse inside `r`.
pub unsafe fn circle(hdc: *mut c_void, r: &RECT, color: COLORREF) {
    ensure_gdiplus();
    let mut g = std::mem::zeroed();
    GdipCreateFromHDC(hdc, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    let mut brush = std::mem::zeroed();
    GdipCreateSolidFill(argb(color), &mut brush);
    GdipFillEllipse(g, brush as _, r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    GdipDeleteBrush(brush as _);
    GdipDeleteGraphics(g);
}

/// Draws an anti-aliased 1.25px line (used for title-bar minimize and close glyphs).
pub unsafe fn line(hdc: *mut c_void, color: COLORREF, from: (i32, i32), to: (i32, i32)) {
    ensure_gdiplus();
    let mut g = std::mem::zeroed();
    GdipCreateFromHDC(hdc, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    let mut pen = std::mem::zeroed();
    GdipCreatePen1(argb(color), 1.25, UnitPixel, &mut pen);
    GdipDrawLine(g, pen, from.0 as f32, from.1 as f32, to.0 as f32, to.1 as f32);
    GdipDeletePen(pen);
    GdipDeleteGraphics(g);
}

pub unsafe fn draw_text(hdc: *mut c_void, font: *mut c_void, color: COLORREF, r: &RECT, text: &str, flags: u32) {
    let old = SelectObject(hdc, font as _);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, color);
    let w = wide(text);
    let mut rect = *r;
    DrawTextW(hdc, w.as_ptr(), -1, &mut rect, flags);
    SelectObject(hdc, old);
}

/// The embedded logo scaled to `size`×`size` as BGRA bytes (optionally pre-multiplied).
fn logo_bgra(size: u32, premultiply: bool) -> Vec<u8> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .expect("invalid icon.png")
        .into_rgba8();
    let img = image::imageops::resize(&img, size, size, image::imageops::FilterType::Lanczos3);
    let mul = |c: u8, a: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        let (r, g, b) = if premultiply { (mul(r, a), mul(g, a), mul(b, a)) } else { (r, g, b) };
        out.extend_from_slice(&[b, g, r, a]);
    }
    out
}

unsafe fn dib_from_bgra(size: i32, pixels: &[u8]) -> *mut c_void {
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB as u32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(std::ptr::null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if !bmp.is_null() && !bits.is_null() {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
    }
    bmp as *mut c_void
}

thread_local! {
    static LOGO_CACHE: RefCell<HashMap<i32, usize>> = RefCell::new(HashMap::new());
}

/// Draws the OxideSound logo with per-pixel transparency (`AlphaBlend`) at `size`×`size`.
pub unsafe fn draw_logo(hdc: *mut c_void, x: i32, y: i32, size: i32) {
    let bmp = LOGO_CACHE.with(|c| {
        *c.borrow_mut()
            .entry(size)
            .or_insert_with(|| dib_from_bgra(size, &logo_bgra(size as u32, true)) as usize)
    }) as *mut c_void;
    if bmp.is_null() {
        return;
    }
    let mem = CreateCompatibleDC(hdc);
    let old = SelectObject(mem, bmp as _);
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    AlphaBlend(hdc, x, y, size, size, mem, 0, 0, size, size, blend);
    SelectObject(mem, old);
    DeleteDC(mem);
}

/// The application icon at `size`: the embedded `.ico` resource (id 1) if present,
/// otherwise built from the embedded PNG.
pub fn app_icon(size: i32) -> HICON {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let icon = LoadImageW(hinstance, 1usize as *const u16, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        if !icon.is_null() {
            return icon as HICON;
        }
        let color = dib_from_bgra(size, &logo_bgra(size as u32, false));
        let mask = CreateBitmap(size, size, 1, 1, std::ptr::null());
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask as _,
            hbmColor: color as _,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color as _);
        DeleteObject(mask as _);
        icon
    }
}

/// Windows 11 rounded corners and an optional border colour (no-ops on older Windows).
pub fn style_window(hwnd: HWND, border: Option<COLORREF>) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: i32 = 2;
    unsafe {
        let pref = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        if let Some(color) = border {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &color as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

