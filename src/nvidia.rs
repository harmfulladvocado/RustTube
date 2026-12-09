//! THIS JUST FIXES NVIDIA APP DETECTING THE GPUI APP AS A GAME (IT'S STUPID IG)

use std::ffi::{c_void, OsStr};
use std::fmt;
use std::path::PathBuf;

const NVAPI_OK: i32 = 0;
const NVAPI_INVALID_USER_PRIVILEGE: i32 = -137;

const SETTING_OVERLAY_FLAGS: u32 = 0x809D_5F60;
const OVERLAY_DISABLED: u32 = 0x1000_0000;

const UNICODE_STRING_MAX: usize = 2048;
const BINARY_DATA_MAX: usize = 4096;

const NVDRS_DWORD_TYPE: u32 = 0;
const NVDRS_CURRENT_PROFILE_LOCATION: u32 = 0;

/// MAKE_NVAPI_VERSION(type, ver) => sizeof(type) | (ver << 16)
const fn nvapi_version(struct_size: usize, ver: u32) -> u32 {
    (struct_size as u32) | (ver << 16)
}

type NvStatus = i32;
type SessionHandle = *mut c_void;
type ProfileHandle = *mut c_void;

type InitializeFn = unsafe extern "system" fn() -> NvStatus;
type CreateSessionFn = unsafe extern "system" fn(*mut SessionHandle) -> NvStatus;
type DestroySessionFn = unsafe extern "system" fn(SessionHandle) -> NvStatus;
type LoadSettingsFn = unsafe extern "system" fn(SessionHandle) -> NvStatus;
type SaveSettingsFn = unsafe extern "system" fn(SessionHandle) -> NvStatus;
type FindProfileByNameFn =
    unsafe extern "system" fn(SessionHandle, *const u16, *mut ProfileHandle) -> NvStatus;
type CreateProfileFn =
    unsafe extern "system" fn(SessionHandle, *mut NvDrsProfile, *mut ProfileHandle) -> NvStatus;
type CreateApplicationFn =
    unsafe extern "system" fn(SessionHandle, ProfileHandle, *mut NvDrsApplication) -> NvStatus;
type SetSettingFn =
    unsafe extern "system" fn(SessionHandle, ProfileHandle, *mut NvDrsSetting) -> NvStatus;

#[repr(C)]
struct NvDrsProfile {
    version: u32,
    profile_name: [u16; UNICODE_STRING_MAX],
    gpu_support: u32,
    is_predefined: u32,
    num_of_apps: u32,
    num_of_settings: u32,
}

#[repr(C)]
struct NvDrsApplication {
    version: u32,
    is_predefined: u32,
    app_name: [u16; UNICODE_STRING_MAX],
    user_friendly_name: [u16; UNICODE_STRING_MAX],
    launcher: [u16; UNICODE_STRING_MAX],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NvDrsBinarySetting {
    size_of_binary_data: u32,
    binary_data: [u8; BINARY_DATA_MAX],
}

#[repr(C)]
union NvDrsSettingValue {
    u32_value: u32,
    binary: NvDrsBinarySetting,
    wsz_value: [u16; UNICODE_STRING_MAX],
}

#[repr(C)]
struct NvDrsSetting {
    version: u32,
    setting_name: [u16; UNICODE_STRING_MAX],
    setting_id: u32,
    setting_type: u32,
    setting_location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined_value: NvDrsSettingValue,
    current_value: NvDrsSettingValue,
}

/// Reason the overlay opt-out could not be applied.
#[derive(Debug)]
pub enum OverlayError {
    /// NVAPI is not present (for example, no NVIDIA GPU / driver).
    Unavailable(String),
    /// NVAPI returned a non-success status.
    NvApi { message: String, status: i32 },
}

impl OverlayError {
    fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable(message.into())
    }

    fn nvapi(message: impl Into<String>, status: i32) -> Self {
        Self::NvApi {
            message: message.into(),
            status,
        }
    }

    fn is_privilege(&self) -> bool {
        matches!(
            self,
            Self::NvApi {
                status: NVAPI_INVALID_USER_PRIVILEGE,
                ..
            }
        )
    }
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => write!(f, "{message}"),
            Self::NvApi { message, status } => write!(f, "{message} (status {status})"),
        }
    }
}

impl std::error::Error for OverlayError {}

fn write_utf16(dst: &mut [u16], text: &str) {
    let limit = dst.len().saturating_sub(1);
    let mut encoded = text.encode_utf16();
    for slot in dst.iter_mut().take(limit) {
        *slot = encoded.next().unwrap_or(0);
    }
    if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

impl NvDrsProfile {
    fn new(name: &str) -> Self {
        let mut profile: Self = unsafe { std::mem::zeroed() };
        profile.version = nvapi_version(std::mem::size_of::<Self>(), 1);
        write_utf16(&mut profile.profile_name, name);
        profile
    }
}

impl NvDrsApplication {
    fn new(exe_name: &str) -> Self {
        let mut app: Self = unsafe { std::mem::zeroed() };
        app.version = nvapi_version(std::mem::size_of::<Self>(), 1);
        write_utf16(&mut app.app_name, exe_name);
        write_utf16(&mut app.user_friendly_name, "RustTube");
        app
    }
}

impl NvDrsSetting {
    fn dword(setting_id: u32, value: u32) -> Self {
        let mut setting: Self = unsafe { std::mem::zeroed() };
        setting.version = nvapi_version(std::mem::size_of::<Self>(), 1);
        setting.setting_id = setting_id;
        setting.setting_type = NVDRS_DWORD_TYPE;
        setting.setting_location = NVDRS_CURRENT_PROFILE_LOCATION;
        setting.current_value = NvDrsSettingValue { u32_value: value };
        setting
    }
}

struct NvApi {
    _library: libloading::Library,
    query_interface: unsafe extern "system" fn(u32) -> *mut c_void,
}

impl NvApi {
    fn load() -> Option<Self> {
        for name in ["nvapi64.dll", "nvapi.dll"] {
            let library = match unsafe { libloading::Library::new(name) } {
                Ok(library) => library,
                Err(_) => continue,
            };
            let query_interface = unsafe {
                match library.get::<unsafe extern "system" fn(u32) -> *mut c_void>(
                    b"nvapi_QueryInterface\0",
                ) {
                    Ok(symbol) => *symbol,
                    Err(_) => continue,
                }
            };
            return Some(Self {
                _library: library,
                query_interface,
            });
        }
        None
    }

    /// Resolves an NVAPI function pointer by its interface id.
    unsafe fn function<T: Copy>(&self, id: u32) -> Option<T> {
        let pointer = (self.query_interface)(id);
        if pointer.is_null() {
            None
        } else {
            Some(std::mem::transmute_copy(&pointer))
        }
    }
}

fn marker_path() -> Option<PathBuf> {
    let mut path = dirs::config_dir()?;
    path.push("RustTube");
    std::fs::create_dir_all(&path).ok()?;
    path.push("nvidia_overlay_disabled");
    Some(path)
}

/// Creates an NVIDIA driver profile for `exe_name` and disables the NVIDIA App overlay for it.
pub fn disable_overlay_for(exe_name: &str) -> Result<(), OverlayError> {
    let api = NvApi::load().ok_or_else(|| {
        OverlayError::unavailable("NVIDIA NVAPI is not available on this system.")
    })?;

    unsafe {
        let initialize: InitializeFn = api
            .function(0x0150_E828)
            .ok_or_else(|| OverlayError::unavailable("NVAPI initialize is unavailable."))?;
        let create_session: CreateSessionFn = api
            .function(0x0694_D52E)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS create session is unavailable."))?;
        let destroy_session: DestroySessionFn = api
            .function(0xDAD9_CFF8)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS destroy session is unavailable."))?;
        let load_settings: LoadSettingsFn = api
            .function(0x375D_BD6B)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS load settings is unavailable."))?;
        let save_settings: SaveSettingsFn = api
            .function(0xFCBC_7E14)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS save settings is unavailable."))?;
        let find_profile: FindProfileByNameFn = api
            .function(0x7E4A_9A0B)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS find profile is unavailable."))?;
        let create_profile: CreateProfileFn = api
            .function(0xCC17_6068)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS create profile is unavailable."))?;
        let create_application: CreateApplicationFn = api.function(0x4347_A9DE).ok_or_else(|| {
            OverlayError::unavailable("NVAPI DRS create application is unavailable.")
        })?;
        let set_setting: SetSettingFn = api
            .function(0x577D_D202)
            .ok_or_else(|| OverlayError::unavailable("NVAPI DRS set setting is unavailable."))?;

        let status = initialize();
        if status != NVAPI_OK {
            return Err(OverlayError::nvapi("NVAPI failed to initialize", status));
        }

        let mut session: SessionHandle = std::ptr::null_mut();
        let status = create_session(&mut session);
        if status != NVAPI_OK {
            return Err(OverlayError::nvapi(
                "NVAPI could not create a DRS session",
                status,
            ));
        }

        let result = (|| -> Result<(), OverlayError> {
            let status = load_settings(session);
            if status != NVAPI_OK {
                return Err(OverlayError::nvapi(
                    "NVAPI could not load driver settings",
                    status,
                ));
            }

            let mut profile = NvDrsProfile::new("RustTube");
            let mut profile_handle: ProfileHandle = std::ptr::null_mut();
            let status = find_profile(session, profile.profile_name.as_ptr(), &mut profile_handle);
            if status != NVAPI_OK || profile_handle.is_null() {
                let status = create_profile(session, &mut profile, &mut profile_handle);
                if status != NVAPI_OK || profile_handle.is_null() {
                    return Err(OverlayError::nvapi(
                        "NVAPI could not create the RustTube profile",
                        status,
                    ));
                }
            }

            // Adding the executable may fail if it already belongs to the profile; that is fine, we only care that the setting is applied.
            let mut application = NvDrsApplication::new(exe_name);
            let _ = create_application(session, profile_handle, &mut application);

            let mut setting = NvDrsSetting::dword(SETTING_OVERLAY_FLAGS, OVERLAY_DISABLED);
            let status = set_setting(session, profile_handle, &mut setting);
            if status != NVAPI_OK {
                return Err(OverlayError::nvapi(
                    "NVAPI could not apply the overlay setting",
                    status,
                ));
            }

            let status = save_settings(session);
            if status != NVAPI_OK {
                return Err(OverlayError::nvapi(
                    "NVAPI could not save driver settings",
                    status,
                ));
            }

            Ok(())
        })();

        destroy_session(session);
        result
    }
}

/// Applies the overlay opt-out for the current executable.
pub fn disable_overlay_for_current_exe() -> Result<(), OverlayError> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "RustTube.exe".to_string());
    disable_overlay_for(&exe)
}

/// Runs the opt-out once per install, guarded by a marker file. The first time, if writing driver settings
/// needs administrator rights, it relaunches itself elevated so the user only sees a single UAC prompt.
pub fn ensure_overlay_disabled_once() {
    let Some(marker) = marker_path() else {
        return;
    };
    if marker.exists() {
        return;
    }

    match disable_overlay_for_current_exe() {
        Ok(()) => {
            let _ = std::fs::write(&marker, b"1");
        }
        Err(err) => {
            if err.is_privilege() {
                let _ = relaunch_elevated_with_overlay_flag();
                // Remember that we handled this so the app does not nag on every aunch
                // a user can always re-run `--disable-nvidia-overlay`.
                let _ = std::fs::write(&marker, b"1");
            }
            // Non-privilege failures (no NVIDIA GPU, transient driver errors) are retried on the next launch and cost almost nothing.
        }
    }
}

#[cfg(windows)]
fn relaunch_elevated_with_overlay_flag() -> bool {
    use std::os::windows::ffi::OsStrExt;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(_) => return false,
    };

    let operation: Vec<u16> = "runas\0".encode_utf16().collect();
    let file = wide(exe.as_os_str());
    let parameters: Vec<u16> = "--disable-nvidia-overlay\0".encode_utf16().collect();
    let directory = exe.parent().map(|parent| wide(parent.as_os_str()));
    let directory_ptr = directory
        .as_ref()
        .map_or(std::ptr::null(), |dir| dir.as_ptr());

    type ShellExecuteW = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        i32,
    ) -> *mut c_void;

    unsafe {
        let shell = match libloading::Library::new("shell32.dll") {
            Ok(library) => library,
            Err(_) => return false,
        };
        let execute: ShellExecuteW = match shell.get(b"ShellExecuteW\0") {
            Ok(symbol) => *symbol,
            Err(_) => return false,
        };
        // SW_HIDE = 0. A return value greater than 32 means success.
        let result = execute(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            directory_ptr,
            0,
        );
        result as isize > 32
    }
}

#[cfg(not(windows))]
fn relaunch_elevated_with_overlay_flag() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvapi_struct_sizes_match_driver_abi() {
        // These sizes are what MAKE_NVAPI_VERSION encodes into the version field, so they must match the C definitions in nvapi.h.
        assert_eq!(std::mem::size_of::<NvDrsProfile>(), 4116);
        assert_eq!(std::mem::size_of::<NvDrsApplication>(), 12296);
        assert_eq!(std::mem::size_of::<NvDrsSetting>(), 12320);
    }
}
