use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetMessageW,
    MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageTimeoutW,
    TranslateMessage, HWND_MESSAGE, MB_ICONERROR, MB_OK, MSG, SMTO_ABORTIFHUNG, WM_APP, WM_DESTROY,
    WM_HOTKEY, WNDCLASSW,
};

use crate::{audio, config, gui, osd};

const HOTKEY_ID: i32 = 1;
/// Sent by the CLI after `config.json` changes: re-register the hotkey.
const WM_RELOAD: u32 = WM_APP + 1;
/// Rebuild the tray menu so the checkmark follows the current default device.
const WM_REFRESH: u32 = WM_APP + 2;
/// Clean shutdown request from the Quit menu item.
const WM_QUIT_REQUEST: u32 = WM_APP + 3;
/// Tray icon double-click: open (or focus) the settings window.
const WM_OPEN_SETTINGS: u32 = WM_APP + 4;
/// Tray menu "Show Notification Banner" was clicked.
const WM_TOGGLE_OSD: u32 = WM_APP + 5;

static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// Name of the device most recently switched to off the UI thread (for the OSD banner).
static PENDING: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn class_name() -> Vec<u16> {
    wide("OxideSoundTrayWindow")
}

fn post(msg: u32) {
    let hwnd = WINDOW.load(Ordering::SeqCst) as HWND;
    unsafe {
        PostMessageW(hwnd, msg, 0, 0);
    }
}

/// Runs `job` off the UI thread; if it returns the new device name, the UI thread
/// then refreshes the menu and shows the banner.
fn run_async(job: impl FnOnce() -> Option<String> + Send + 'static) {
    std::thread::spawn(move || {
        if let Some(name) = job() {
            *PENDING.lock().unwrap() = Some(name);
        }
        post(WM_REFRESH);
    });
}

fn apply_hotkey(hwnd: HWND) -> Result<(), String> {
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_ID);
    }
    let Some(combo) = config::Config::load().hotkey else {
        return Ok(());
    };
    let (mods, vk) = config::parse_hotkey(&combo)?;
    if unsafe { RegisterHotKey(hwnd, HOTKEY_ID, mods, vk) } == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "Windows rejected hotkey \"{combo}\" (error {code}); it may be in use by another application"
        ));
    }
    Ok(())
}

/// Re-registers the hotkey from `config.json` (UI thread only).
pub fn apply_hotkey_now() -> Result<(), String> {
    apply_hotkey(WINDOW.load(Ordering::SeqCst) as HWND)
}

fn build_menu() -> Menu {
    let cfg = config::Config::load();
    let menu = Menu::new();
    if let Ok(devices) = audio::list_playback_devices() {
        for d in devices {
            let item = CheckMenuItem::with_id(format!("dev:{}", d.id), &d.name, true, d.is_default, None);
            let _ = menu.append(&item);
        }
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&CheckMenuItem::with_id("osd", "Show Notification Banner", true, cfg.show_osd, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit", true, None));
    menu
}

/// Rebuilds the tray menu from the current devices and config (UI thread only).
pub fn refresh_menu() {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            tray.set_menu(Some(Box::new(build_menu())));
        }
    });
}

/// Updates every UI surface after the default device changed (UI thread only).
pub fn after_switch(name: String) {
    refresh_menu();
    gui::refresh();
    let cfg = config::Config::load();
    if cfg.show_osd {
        osd::show(&name, cfg.osd_position);
    }
}

fn toggle_osd() {
    let mut cfg = config::Config::load();
    cfg.show_osd = !cfg.show_osd;
    let _ = cfg.save();
    refresh_menu();
    gui::refresh();
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            run_async(|| audio::cycle_next_playback_device().ok().map(|d| d.name));
            0
        }
        WM_RELOAD => {
            let ok = apply_hotkey(hwnd).is_ok();
            gui::refresh();
            ok as LRESULT
        }
        WM_REFRESH => {
            let pending = PENDING.lock().unwrap().take();
            match pending {
                Some(name) => after_switch(name),
                None => {
                    refresh_menu();
                    gui::refresh();
                }
            }
            0
        }
        WM_OPEN_SETTINGS => {
            gui::open();
            0
        }
        WM_TOGGLE_OSD => {
            toggle_osd();
            0
        }
        WM_QUIT_REQUEST => {
            UnregisterHotKey(hwnd, HOTKEY_ID);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn create_window() -> HWND {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = class_name();
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    }
}

/// Tells a running tray instance to reload the hotkey from `config.json`.
/// Returns `Ok(false)` if no tray instance is running.
pub fn notify_reload() -> Result<bool, String> {
    unsafe {
        let class = class_name();
        let hwnd = FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), class.as_ptr(), std::ptr::null());
        if hwnd.is_null() {
            return Ok(false);
        }
        let mut result: usize = 0;
        let ok = SendMessageTimeoutW(hwnd, WM_RELOAD, 0, 0, SMTO_ABORTIFHUNG, 3000, &mut result);
        if ok == 0 {
            return Err(String::from("The running OxideSound instance did not respond to the reload request"));
        }
        if result == 0 {
            return Err(String::from(
                "The running OxideSound instance could not register the hotkey (it may be in use by another application)",
            ));
        }
        Ok(true)
    }
}

/// Tray mode: builds the tray icon and runs the Win32 message loop until Quit.
pub fn run() {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .expect("invalid icon.png")
        .into_rgba8();
    let (w, h) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), w, h).expect("failed to create icon");

    let hwnd = create_window();
    WINDOW.store(hwnd as usize, Ordering::SeqCst);
    osd::init();

    MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
        let id = event.id.0.as_str();
        if id == "quit" {
            post(WM_QUIT_REQUEST);
        } else if id == "osd" {
            post(WM_TOGGLE_OSD);
        } else if let Some(device) = id.strip_prefix("dev:") {
            let device = device.to_string();
            run_async(move || audio::set_default_playback_device(&device).ok().map(|d| d.name));
        }
    })));

    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event {
            post(WM_OPEN_SETTINGS);
        }
    }));

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(build_menu()))
        .with_menu_on_left_click(false)
        .with_tooltip("OxideSound")
        .with_icon(icon)
        .build()
        .expect("failed to build tray icon");
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    if let Err(e) = apply_hotkey(hwnd) {
        let text = wide(&e);
        let caption = wide("OxideSound");
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    TRAY.with(|t| t.borrow_mut().take());
}
