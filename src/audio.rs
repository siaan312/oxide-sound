#![allow(non_snake_case)]

use std::ffi::c_void;

use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED, STGM_READ,
};

#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Undocumented `IPolicyConfig` interface. Only `SetDefaultEndpoint` is used;
/// the other methods are declared with opaque pointers to keep the vtable layout correct.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    unsafe fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    unsafe fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
    unsafe fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
    unsafe fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, default_period: *mut i64, min_period: *mut i64) -> HRESULT;
    unsafe fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn GetPropertyValue(&self, device: PCWSTR, fx_store: i32, key: *const c_void, value: *mut c_void) -> HRESULT;
    unsafe fn SetPropertyValue(&self, device: PCWSTR, fx_store: i32, key: *const c_void, value: *mut c_void) -> HRESULT;
    unsafe fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    unsafe fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn init_com() -> Result<(), String> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_ok() || hr == RPC_E_CHANGED_MODE {
        Ok(())
    } else {
        Err(format!("Failed to initialize COM: {hr:?}"))
    }
}

fn device_id(device: &IMMDevice) -> Result<String, String> {
    unsafe {
        let pwstr = device.GetId().map_err(|e| format!("GetId failed: {e}"))?;
        let id = pwstr.to_string().map_err(|e| format!("Invalid device ID: {e}"));
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        id
    }
}

fn device_name(device: &IMMDevice) -> Result<String, String> {
    unsafe {
        let store = device
            .OpenPropertyStore(STGM_READ)
            .map_err(|e| format!("OpenPropertyStore failed: {e}"))?;
        let mut value = store
            .GetValue(&PKEY_Device_FriendlyName)
            .map_err(|e| format!("GetValue(FriendlyName) failed: {e}"))?;
        let name = match PropVariantToStringAlloc(&value) {
            Ok(pwstr) => {
                let s = pwstr
                    .to_string()
                    .map_err(|e| format!("Invalid device name: {e}"));
                CoTaskMemFree(Some(pwstr.0 as *const c_void));
                s
            }
            Err(_) => Ok(String::from("Unknown device")),
        };
        let _ = PropVariantClear(&mut value);
        name
    }
}

pub fn list_playback_devices() -> Result<Vec<AudioDevice>, String> {
    init_com()?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("Failed to create device enumerator: {e}"))?;

        let default_id = match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            Ok(device) => Some(device_id(&device)?),
            Err(_) => None,
        };

        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(|e| format!("EnumAudioEndpoints failed: {e}"))?;
        let count = collection
            .GetCount()
            .map_err(|e| format!("GetCount failed: {e}"))?;

        let mut devices = Vec::with_capacity(count as usize);
        for i in 0..count {
            let device = collection
                .Item(i)
                .map_err(|e| format!("Item({i}) failed: {e}"))?;
            let id = device_id(&device)?;
            let name = device_name(&device)?;
            let is_default = default_id.as_deref() == Some(id.as_str());
            devices.push(AudioDevice { id, name, is_default });
        }
        Ok(devices)
    }
}

/// Switches the default playback device to the next active one, wrapping around.
pub fn cycle_next_playback_device() -> Result<AudioDevice, String> {
    let devices = list_playback_devices()?;
    if devices.is_empty() {
        return Err(String::from("No active playback devices found"));
    }
    let next = match devices.iter().position(|d| d.is_default) {
        Some(i) => (i + 1) % devices.len(),
        None => 0,
    };
    set_default_playback_device(&devices[next].id)
}

pub fn set_default_playback_device(query: &str) -> Result<AudioDevice, String> {
    let devices = list_playback_devices()?;
    let query_lower = query.to_lowercase();

    let target = if let Some(d) = devices
        .iter()
        .find(|d| d.id == query || d.name.to_lowercase() == query_lower)
    {
        d.clone()
    } else {
        let matches: Vec<&AudioDevice> = devices
            .iter()
            .filter(|d| d.name.to_lowercase().contains(&query_lower))
            .collect();
        match matches.as_slice() {
            [] => return Err(format!("No active playback device matches \"{query}\"")),
            [one] => (*one).clone(),
            many => {
                let names: Vec<String> = many.iter().map(|d| format!("  - {}", d.name)).collect();
                return Err(format!(
                    "\"{query}\" is ambiguous; it matches multiple devices:\n{}",
                    names.join("\n")
                ));
            }
        }
    };

    let id_wide: Vec<u16> = target.id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
            .map_err(|e| format!("Failed to create PolicyConfigClient: {e}"))?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy
                .SetDefaultEndpoint(PCWSTR(id_wide.as_ptr()), role)
                .ok()
                .map_err(|e| format!("SetDefaultEndpoint failed: {e}"))?;
        }
    }

    Ok(AudioDevice { is_default: true, ..target })
}
