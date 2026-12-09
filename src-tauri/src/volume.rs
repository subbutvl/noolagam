//! Drive identity. External drives change letters (E: today, F: tomorrow),
//! so each library root remembers its volume serial and label, and the path
//! below the volume root. When the old path is gone, we look for the same
//! serial on another letter.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub serial: u32,
    pub label: String,
    /// Volume root, e.g. `E:\`.
    pub root: PathBuf,
}

/// Split `E:\Books\Tamil` into (`E:\`, `\Books\Tamil`).
pub fn split_volume(path: &Path) -> Option<(PathBuf, String)> {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let root = PathBuf::from(format!("{}:\\", (bytes[0] as char).to_ascii_uppercase()));
        let rest = s[2..].to_string();
        let rest = if rest.is_empty() { "\\".to_string() } else { rest };
        return Some((root, rest));
    }
    None
}

#[cfg(windows)]
pub fn volume_info(path: &Path) -> Option<VolumeInfo> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;

    let (root, _) = split_volume(path)?;
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut label = [0u16; 261];
    let mut serial: u32 = 0;
    // SAFETY: buffers are sized as the API documents; null pointers are allowed
    // for the outputs we don't need.
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = label.iter().position(|&c| c == 0).unwrap_or(label.len());
    Some(VolumeInfo {
        serial,
        label: String::from_utf16_lossy(&label[..len]),
        root,
    })
}

#[cfg(not(windows))]
pub fn volume_info(_path: &Path) -> Option<VolumeInfo> {
    None
}

/// Find the drive letter that currently holds the volume with this serial.
/// Skips A: and B: so we never touch floppy-era devices.
pub fn find_volume_by_serial(serial: u32) -> Option<VolumeInfo> {
    for letter in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        if !root.exists() {
            continue;
        }
        if let Some(info) = volume_info(&root) {
            if info.serial == serial {
                return Some(info);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_drive_paths() {
        let (root, rest) = split_volume(Path::new(r"e:\Books\Tamil")).unwrap();
        assert_eq!(root, PathBuf::from(r"E:\"));
        assert_eq!(rest, r"\Books\Tamil");
        let (_, rest) = split_volume(Path::new("E:")).unwrap();
        assert_eq!(rest, r"\");
        assert!(split_volume(Path::new(r"\\server\share")).is_none());
    }
}
