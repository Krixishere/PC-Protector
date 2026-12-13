//! Preview and remove stale temporary files in the current user profile.

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES,
};

const AGE: Duration = Duration::from_secs(2 * 24 * 60 * 60);
const MAX_FILES: usize = 10_000;

const BROWSERS: &[&str] = &[
    r"Google\Chrome\User Data",
    r"Microsoft\Edge\User Data",
    r"BraveSoftware\Brave-Browser\User Data",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Temp,
    Browser,
}

pub struct Preview {
    pub scope: Scope,
    pub bytes: u64,
    pub limited: bool,
    files: Vec<Candidate>,
}

struct Candidate {
    path: PathBuf,
    bytes: u64,
    modified: u64,
    created: u64,
}

#[derive(Default)]
pub struct Outcome {
    pub removed: usize,
    pub skipped: usize,
    pub bytes: u64,
}

impl Preview {
    pub fn count(&self) -> usize {
        self.files.len()
    }

    pub fn remove(self) -> Outcome {
        let mut outcome = Outcome::default();
        for candidate in self.files {
            if candidate.remove().is_ok() {
                outcome.removed += 1;
                outcome.bytes = outcome.bytes.saturating_add(candidate.bytes);
            } else {
                outcome.skipped += 1;
            }
        }
        outcome
    }
}

impl Candidate {
    fn remove(&self) -> io::Result<()> {
        // Open exclusively to skip files in use by applications.
        let file = OpenOptions::new()
            .access_mode(DELETE | FILE_READ_ATTRIBUTES)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.path)?;
        let metadata = file.metadata()?;
        if !regular(&metadata)
            || !metadata.is_file()
            || metadata.len() != self.bytes
            || metadata.last_write_time() != self.modified
            || metadata.creation_time() != self.created
            || final_path(&file)? != self.path
        {
            return Err(io::Error::other("The file changed after scanning."));
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle().cast(),
                FileDispositionInfo,
                (&info as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

fn final_path(file: &File) -> io::Result<PathBuf> {
    let handle = file.as_raw_handle().cast();
    let mut buffer = vec![0; 512];
    loop {
        let size = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        if size < buffer.len() {
            return Ok(OsString::from_wide(&buffer[..size]).into());
        }
        buffer.resize(size + 1, 0);
    }
}

fn regular(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

fn directory(base: &Path, relative: &Path) -> Option<PathBuf> {
    let mut path = base.to_owned();
    for component in relative.components() {
        path.push(component);
        let metadata = fs::symlink_metadata(&path).ok()?;
        if !metadata.is_dir() || !regular(&metadata) {
            return None;
        }
    }
    let canonical = path.canonicalize().ok()?;
    canonical.starts_with(base).then_some(canonical)
}

pub fn scan(scope: Scope) -> io::Result<Preview> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("LocalAppData is unavailable."))?;
    scan_at(Path::new(&local_app_data), scope)
}

fn scan_at(local_app_data: &Path, scope: Scope) -> io::Result<Preview> {
    let local_app_data = local_app_data.canonicalize()?;
    let mut pending = Vec::new();
    match scope {
        Scope::Temp => pending.extend(directory(&local_app_data, Path::new("Temp"))),
        Scope::Browser => {
            for browser in BROWSERS {
                let Some(profiles) = directory(&local_app_data, Path::new(browser)) else {
                    continue;
                };
                for profile in fs::read_dir(&profiles).into_iter().flatten().flatten() {
                    let name = profile.file_name();
                    let label = name.to_string_lossy();
                    if label == "Default" || label.starts_with("Profile ") {
                        let relative = PathBuf::from(name).join(r"Cache\Cache_Data");
                        pending.extend(directory(&profiles, &relative));
                    }
                }
            }
            if let Some(profiles) =
                directory(&local_app_data, Path::new(r"Mozilla\Firefox\Profiles"))
            {
                for profile in fs::read_dir(&profiles).into_iter().flatten().flatten() {
                    let relative = PathBuf::from(profile.file_name()).join(r"cache2\entries");
                    pending.extend(directory(&profiles, &relative));
                }
            }
        }
    }

    let cutoff = SystemTime::now() - AGE;
    let mut preview = Preview {
        scope,
        bytes: 0,
        limited: false,
        files: Vec::new(),
    };
    while let Some(path) = pending.pop() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !regular(&metadata) {
                continue;
            }
            if scope == Scope::Browser
                && matches!(entry.file_name().to_str(), Some("index" | "index-dir"))
            {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() && metadata.modified().is_ok_and(|time| time <= cutoff) {
                if preview.files.len() == MAX_FILES {
                    preview.limited = true;
                    return Ok(preview);
                }
                preview.bytes = preview.bytes.saturating_add(metadata.len());
                preview.files.push(Candidate {
                    path: entry.path(),
                    bytes: metadata.len(),
                    modified: metadata.last_write_time(),
                    created: metadata.creation_time(),
                });
            }
        }
    }
    Ok(preview)
}

pub fn size(bytes: u64) -> String {
    const UNITS: &[(u64, &str)] = &[(1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    match UNITS.iter().find(|&&(unit, _)| bytes >= unit) {
        Some(&(unit, label)) => format!("{:.1} {label}", bytes as f64 / unit as f64),
        None => format!("{bytes} B"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;

    fn write_aged(path: &Path) {
        fs::write(path, b"cache").unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(SystemTime::now() - AGE * 2))
            .unwrap();
    }

    #[test]
    fn removes_only_old_files_from_the_preview_that_still_match() {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "pc-protector-cleanup-{}-{unique}",
            std::process::id()
        ));
        let temp = base.join("Temp");
        fs::create_dir_all(&temp).unwrap();
        let old = temp.join("old.dat");
        let changed = temp.join("changed.dat");
        let fresh = temp.join("fresh.dat");
        let personal = base.join("personal.dat");
        write_aged(&old);
        write_aged(&changed);
        write_aged(&personal);
        fs::write(&fresh, b"fresh").unwrap();

        let preview = scan_at(&base, Scope::Temp).unwrap();
        assert_eq!(preview.count(), 2);
        assert_eq!(preview.bytes, 10);
        fs::write(&changed, b"new contents").unwrap();
        let result = preview.remove();
        assert_eq!((result.removed, result.skipped, result.bytes), (1, 1, 5));
        assert!(!old.exists());
        for path in [changed, fresh, personal] {
            assert!(path.exists());
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(temp).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
