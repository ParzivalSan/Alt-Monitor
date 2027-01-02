use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_STATE_FLAGS, ENUM_CURRENT_SETTINGS,
};

fn main() {
    println!("CTRL+ALT+MONITOR — connected displays");
    println!("--------------------------------");

    match list_displays() {
        Ok(displays) if displays.is_empty() => {
            println!("No display devices were returned by Windows.");
        }
        Ok(displays) => {
            for (index, display) in displays.iter().enumerate() {
                println!("{}. {}", index + 1, display.name);
                println!("   Device: {}", display.device);
                println!(
                    "   Status: {}",
                    if display.attached { "Connected to desktop" } else { "Detected, not attached" }
                );
                if let Some(mode) = &display.current_mode {
                    println!("   Resolution: {} × {}", mode.width, mode.height);
                    println!("   Refresh rate: {}", format_refresh_rate(mode.refresh_rate));
                } else {
                    println!("   Current mode: unavailable");
                }
            }
            println!("\n{} display device(s) found.", displays.len());
        }
        Err(error) => {
            eprintln!("Could not enumerate displays: {error}");
            std::process::exit(1);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DisplayMode {
    width: u32,
    height: u32,
    refresh_rate: u32,
}

#[derive(Debug, PartialEq, Eq)]
struct DisplayInfo {
    name: String,
    device: String,
    attached: bool,
    current_mode: Option<DisplayMode>,
}

fn list_displays() -> windows::core::Result<Vec<DisplayInfo>> {
    let mut displays = Vec::new();
    let mut index = 0;

    loop {
        let mut device = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };

        // SAFETY: device is writable and cb contains the required structure size.
        let found = unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) };
        if !found.as_bool() {
            break;
        }

        let attached =
            (device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != DISPLAY_DEVICE_STATE_FLAGS(0);
        let current_mode = if attached {
            current_display_mode(&device.DeviceName)
        } else {
            None
        };

        displays.push(DisplayInfo {
            name: wide_to_string(&device.DeviceString),
            device: wide_to_string(&device.DeviceName),
            attached,
            current_mode,
        });
        index += 1;
    }

    Ok(displays)
}

fn current_display_mode(device_name: &[u16; 32]) -> Option<DisplayMode> {
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };

    // SAFETY: device_name is a null-terminated DISPLAY_DEVICEW name and mode is writable.
    let found = unsafe {
        EnumDisplaySettingsW(PCWSTR(device_name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
    };

    if !found.as_bool() {
        return None;
    }

    Some(DisplayMode {
        width: mode.dmPelsWidth,
        height: mode.dmPelsHeight,
        refresh_rate: mode.dmDisplayFrequency,
    })
}

fn format_refresh_rate(rate: u32) -> String {
    if rate <= 1 {
        "Unknown".to_owned()
    } else {
        format!("{rate} Hz")
    }
}

fn wide_to_string(value: &[u16]) -> String {
    let end = value.iter().position(|character| *character == 0).unwrap_or(value.len());
    OsString::from_wide(&value[..end]).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_string_stops_at_null_terminator() {
        assert_eq!(wide_to_string(&[65, 66, 0, 67]), "AB");
    }

    #[test]
    fn empty_wide_string_is_empty() {
        assert_eq!(wide_to_string(&[0]), "");
    }

    #[test]
    fn refresh_rate_is_formatted_or_unknown() {
        assert_eq!(format_refresh_rate(60), "60 Hz");
        assert_eq!(format_refresh_rate(1), "Unknown");
        assert_eq!(format_refresh_rate(0), "Unknown");
    }
}
