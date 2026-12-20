#![windows_subsystem = "windows"]

mod audio;
mod config;
mod gui;
mod osd;
mod theme;
mod tray;

use std::os::windows::io::AsRawHandle;

use clap::Parser;
use config::Config;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Console::{
    AttachConsole, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

#[derive(Parser)]
#[command(name = "oxide-sound", about = "OxideSound audio device switcher")]
struct Cli {
    /// List audio devices
    #[arg(long)]
    list: bool,
    /// Switch to the given device, or cycle to the next device if no value is given
    #[arg(long, value_name = "DEVICE", num_args = 0..=1, default_missing_value = "")]
    switch: Option<String>,
    /// Set the global hotkey combo (e.g. "Ctrl+Alt+S")
    #[arg(long, value_name = "COMBO")]
    hotkey: Option<String>,
}

struct MutexGuard(HANDLE);

impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn fail(message: &str) -> ! {
    eprintln!("Error: {message}");
    std::process::exit(1);
}

fn main() {
    if std::env::args_os().len() > 1 {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
        if let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("CONOUT$")
        {
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, file.as_raw_handle() as _);
                SetStdHandle(STD_ERROR_HANDLE, file.as_raw_handle() as _);
            }
            std::mem::forget(file);
        }

        // Start on a fresh line so output never lands on the shell prompt.
        println!();

        let cli = match Cli::try_parse() {
            Ok(cli) => cli,
            Err(err) => {
                print!("{err}");
                std::process::exit(err.exit_code());
            }
        };
        let mut cfg = Config::load();

        // Validate the hotkey before doing anything else.
        if let Some(combo) = cli.hotkey.as_deref() {
            if let Err(e) = config::parse_hotkey(combo) {
                fail(&e);
            }
        }

        if cli.list {
            match audio::list_playback_devices() {
                Ok(devices) => {
                    for d in devices {
                        if d.is_default {
                            println!("* [Default] {}", d.name);
                        } else {
                            println!("  {}", d.name);
                        }
                    }
                }
                Err(e) => fail(&e),
            }
        }

        if let Some(device) = cli.switch {
            let result = if device.is_empty() {
                audio::cycle_next_playback_device()
            } else {
                audio::set_default_playback_device(&device)
            };
            match result {
                Ok(d) => {
                    println!("Switched default playback device to: {}", d.name);
                    cfg.device = Some(d.name);
                    if let Err(e) = cfg.save() {
                        fail(&e);
                    }
                }
                Err(e) => fail(&e),
            }
        }

        if let Some(combo) = cli.hotkey {
            cfg.hotkey = Some(combo.clone());
            if let Err(e) = cfg.save() {
                fail(&e);
            }
            println!("Hotkey set to: {combo}");
            match tray::notify_reload() {
                Ok(true) => println!("Running instance updated; the new hotkey is active."),
                Ok(false) => println!("OxideSound is not running; the hotkey will be used when it starts."),
                Err(e) => fail(&e),
            }
        }
        return;
    }

    let name: Vec<u16> = "Global\\oxide-sound-mutex-{D4A3A1B2-1C2D-4E3F-89A0-B1C2D3E4F5A6}"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return;
    }
    let _guard = MutexGuard(handle);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }

    tray::run();
}
