use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    DISPLAY_DEVICE_STATE_FLAGS,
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
struct DisplayInfo {
    name: String,
    device: String,
    attached: bool,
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
        let found = unsafe {
            EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0)
        };

        if !found.as_bool() {
            break;
        }

        displays.push(DisplayInfo {
            name: wide_to_string(&device.DeviceString),
            device: wide_to_string(&device.DeviceName),
            attached: (device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != DISPLAY_DEVICE_STATE_FLAGS(0),
        });
        index += 1;
    }

    Ok(displays)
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
}
