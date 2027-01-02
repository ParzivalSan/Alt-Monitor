// CCD profile capture and restore.
// The approach follows the documented Windows CCD API workflow used by Monitor Profile Switcher.
// Windows display configuration structures are persisted as versioned raw records so the full
// path and mode graph (including positions, rotations, scaling and refresh rates) is retained.
use serde::{Deserialize, Serialize};
use windows::Win32::Devices::Display::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcdSnapshot {
    pub version: u32,
    pub path_records: Vec<u8>,
    pub mode_records: Vec<u8>,
}

fn records_to_bytes<T: Copy>(records: &[T]) -> Vec<u8> {
    let len = std::mem::size_of_val(records);
    // SAFETY: the source slice is valid for len bytes; we immediately copy it.
    unsafe { std::slice::from_raw_parts(records.as_ptr().cast::<u8>(), len).to_vec() }
}

fn records_from_bytes<T: Copy + Default>(bytes: &[u8], label: &str) -> Result<Vec<T>, String> {
    let size = std::mem::size_of::<T>();
    if size == 0 || bytes.is_empty() || bytes.len() % size != 0 {
        return Err(format!("El perfil contiene datos CCD inválidos ({label})."));
    }
    let count = bytes.len() / size;
    let mut records = vec![T::default(); count];
    // SAFETY: destination is a properly aligned T allocation with exactly count elements.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), records.as_mut_ptr().cast::<u8>(), bytes.len());
    }
    Ok(records)
}

fn query(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), String> {
    for _ in 0..3 {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        let sized = unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) };
        if sized.0 != 0 {
            return Err(format!("GetDisplayConfigBufferSizes falló: {}", sized.0));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let result = unsafe {
            QueryDisplayConfig(flags, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None)
        };
        if result.0 == 122 { continue; } // ERROR_INSUFFICIENT_BUFFER: topology changed during query.
        if result.0 != 0 {
            return Err(format!("QueryDisplayConfig falló: {}", result.0));
        }
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        return Ok((paths, modes));
    }
    Err("La topología de pantallas cambió repetidamente durante la consulta.".to_owned())
}

pub fn capture() -> Result<CcdSnapshot, String> {
    let (paths, modes) = query(QDC_ONLY_ACTIVE_PATHS)?;
    if paths.is_empty() || modes.is_empty() {
        return Err("Windows no devolvió ninguna ruta de pantalla activa.".to_owned());
    }
    Ok(CcdSnapshot {
        version: 1,
        path_records: records_to_bytes(&paths),
        mode_records: records_to_bytes(&modes),
    })
}

pub fn apply(snapshot: &CcdSnapshot) -> Result<(), String> {
    if snapshot.version != 1 {
        return Err(format!("Versión de perfil CCD no compatible: {}.", snapshot.version));
    }
    let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = records_from_bytes(&snapshot.path_records, "rutas")?;
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = records_from_bytes(&snapshot.mode_records, "modos")?;

    // Adapter LUIDs are not stable across all driver/system restarts. Rebind saved
    // routes to the currently enumerated paths using the source/target identifiers,
    // as Monitor Profile Switcher does before calling SetDisplayConfig.
    let (current_paths, _) = query(QDC_ALL_PATHS)?;
    for saved in &mut paths {
        if let Some(current) = current_paths.iter().find(|candidate| {
            candidate.sourceInfo.id == saved.sourceInfo.id
                && candidate.targetInfo.id == saved.targetInfo.id
        }) {
            saved.sourceInfo.adapterId = current.sourceInfo.adapterId;
            saved.targetInfo.adapterId = current.targetInfo.adapterId;
        }
    }

    // Rebind mode records to the adapter IDs selected above.
    for mode in &mut modes {
        match mode.infoType {
            DISPLAYCONFIG_MODE_INFO_TYPE_TARGET => {
                if let Some(path) = paths.iter().find(|path| path.targetInfo.id == mode.id) {
                    mode.adapterId = path.targetInfo.adapterId;
                }
            }
            DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE => {
                if let Some(path) = paths.iter().find(|path| path.sourceInfo.id == mode.id) {
                    mode.adapterId = path.sourceInfo.adapterId;
                }
            }
            _ => {}
        }
    }

    let base_flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE | SDC_NO_OPTIMIZATION;
    let first = unsafe { SetDisplayConfig(Some(&paths), Some(&modes), base_flags) };
    if first == 0 {
        return Ok(());
    }

    // Some drivers require Windows to reconcile compatible timings/topology changes.
    let fallback_flags = base_flags | SDC_ALLOW_CHANGES;
    let second = unsafe { SetDisplayConfig(Some(&paths), Some(&modes), fallback_flags) };
    if second == 0 {
        Ok(())
    } else {
        Err(format!("Windows no pudo restaurar el perfil de pantallas (errores CCD: {first} y {second})."))
    }
}

/// Returns Windows' EDID-derived friendly monitor names keyed by the GDI source
/// name (for example \\.\DISPLAY2). This is more reliable than the legacy
/// EnumDisplayDevices child DeviceString, which often reports "Generic PnP Monitor".
pub fn monitor_friendly_names() -> std::collections::HashMap<String, String> {
    let mut names = std::collections::HashMap::new();
    let Ok((paths, _)) = query(QDC_ONLY_ACTIVE_PATHS) else { return names };

    for path in paths {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 {
            continue;
        }

        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != 0 {
            continue;
        }

        let source_name = String::from_utf16_lossy(
            &source.viewGdiDeviceName[..source.viewGdiDeviceName.iter().position(|c| *c == 0).unwrap_or(source.viewGdiDeviceName.len())]
        );
        let friendly = String::from_utf16_lossy(
            &target.monitorFriendlyDeviceName[..target.monitorFriendlyDeviceName.iter().position(|c| *c == 0).unwrap_or(target.monitorFriendlyDeviceName.len())]
        );
        if !source_name.is_empty() && !friendly.trim().is_empty() {
            names.insert(source_name.to_ascii_uppercase(), friendly);
        }
    }
    names
}
