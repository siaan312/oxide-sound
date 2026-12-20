# OxideSound

A lightweight, silent Windows system tray utility written in Rust to switch default audio playback devices via global hotkey, tray menu, or CLI.

## Features
- **Instant Audio Switching:** Cycle through active playback devices with a single global hotkey (default: `Ctrl+Delete`) or pick any device directly from the right-click tray menu.
- **Settings GUI:** Double-click the tray icon to open the matte-black & rust-orange settings window—switch devices, record a new global hotkey, toggle the notification banner, and choose its screen corner.
- **OSD Notification Banner:** Always-on-top, translucent popup with smooth Windows 11 rounded corners and fade-out animation showing the newly selected output device.
- **CLI Support:** Control or inspect playback devices from the terminal without opening a console window during normal tray use.
- **Zero Setup:** Single standalone executable with embedded icons. Settings are stored automatically in `%APPDATA%\OxideSound\config.json`.

## Download & Install
1. Grab `OxideSound-v1.0.0-win-x64.zip` (or `oxide-sound.exe`) from the [Releases](https://github.com/YOUR_USERNAME/oxide-sound/releases) page.
2. Extract and run `oxide-sound.exe`—it starts silently in the system tray.
   - *(Optional)* To start with Windows, press `Win + R`, type `shell:startup`, and drop a shortcut to `oxide-sound.exe` in that folder.
3. **SmartScreen note:** Because the binary is unsigned, Windows Defender SmartScreen may show a warning on first launch. Click **More info** → **Run anyway**.

## CLI Usage
```powershell
oxide-sound.exe --list                # List active playback devices
oxide-sound.exe --switch              # Cycle to the next playback device
oxide-sound.exe --switch "<device>"   # Switch to a specific device
oxide-sound.exe --hotkey "<combo>"    # Update the global hotkey live
