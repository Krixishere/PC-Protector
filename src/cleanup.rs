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

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(test)]
const AGE: Duration = Duration::from_secs(2 * 24 * 60 * 60);
const MAX_FILES: usize = 10_000;

const BROWSERS: &[&str] = &[
    r"Google\Chrome\User Data",
    r"Microsoft\Edge\User Data",
    r"BraveSoftware\Brave-Browser\User Data",
];

/// Keep the scan confined to these known cache locations. Never accept arbitrary
/// filesystem paths from a settings file.
pub const SOURCES: [&str; 5] = [
    "Windows temporary files",
    "Google Chrome",
    "Microsoft Edge",
    "Brave",
    "Mozilla Firefox",
];
pub const DAYS: [u64; 4] = [2, 7, 14, 30];
pub const PERIODS: [&str; 4] = ["Off", "On launch", "Daily", "Weekly"];

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub selected: [bool; 5],
    pub days: u64,
    pub schedule: usize,
    pub auto_remove: bool,
    pub last_scheduled: i64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            selected: [true; 5],
            days: 2,
            schedule: 0,
            auto_remove: false,
            last_scheduled: 0,
        }
    }
}
impl Options {
    pub fn count(self) -> usize {
        self.selected.iter().filter(|v| **v).count()
    }
    pub fn normalize(&mut self) {
        if !DAYS.contains(&self.days) {
            self.days = 7;
            self.schedule = 0;
        }
        if self.schedule >= PERIODS.len() || self.count() == 0 {
            self.schedule = 0;
        }
        if self.schedule == 0 {
            self.auto_remove = false;
        }
    }
    pub fn due(self, now: i64, on_launch: bool) -> bool {
        if self.count() == 0 {
            return false;
        }
        match self.schedule {
            1 => on_launch,
            2 | 3 => now >= self.next(),
            _ => false,
        }
    }
    pub fn next(self) -> i64 {
        self.last_scheduled
            .saturating_add(if self.schedule == 3 { 604800 } else { 86400 })
    }
}

#[derive(Default)]
pub struct Progress {
    pub cancel: AtomicBool,
    pub source: AtomicUsize,
    pub checked: AtomicUsize,
}

#[derive(Default, Clone, Copy)]
pub struct Summary {
    pub counts: [usize; 5],
    pub bytes: [u64; 5],
    pub visited: [bool; 5],
    pub limited: bool,
    pub skipped: usize,
}
impl Summary {
    pub fn count(&self) -> usize {
        self.counts.iter().sum()
    }
    pub fn can_auto_remove(&self, approved: bool) -> bool {
        approved && self.count() > 0 && !self.limited && self.skipped == 0
    }
    pub fn total(&self) -> u64 {
        self.bytes.iter().copied().fold(0, u64::saturating_add)
    }
}

#[derive(Default)]
pub struct Preview {
    pub summary: Summary,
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

pub fn scan(options: Options, progress: &Progress) -> io::Result<Preview> {
    let base = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("LocalAppData is unavailable."))?;
    scan_at(Path::new(&base), options, progress)
}

fn roots(base: &Path, source: usize) -> io::Result<Vec<PathBuf>> {
    if source == 0 {
        return Ok(directory(base, Path::new("Temp")).into_iter().collect());
    }
    let firefox = source == 4;
    let relative = if firefox {
        r"Mozilla\Firefox\Profiles"
    } else {
        BROWSERS[source - 1]
    };
    let Some(profiles) = directory(base, Path::new(relative)) else {
        return Ok(vec![]);
    };
    let mut paths = Vec::new();
    for dir in fs::read_dir(&profiles)? {
        let name = dir?.file_name();
        let label = name.to_string_lossy();
        if firefox || label == "Default" || label.starts_with("Profile ") {
            let path = PathBuf::from(name).join(if firefox {
                r"cache2\entries"
            } else {
                r"Cache\Cache_Data"
            });
            paths.extend(directory(&profiles, &path));
        }
    }
    Ok(paths)
}

fn scan_at(local: &Path, mut options: Options, progress: &Progress) -> io::Result<Preview> {
    options.normalize();
    let local = local.canonicalize()?;
    let cutoff = SystemTime::now() - Duration::from_secs(options.days * 86400);
    let mut preview = Preview::default();
    let mut inspected = 0usize;
    for (i, &enabled) in options.selected.iter().enumerate() {
        if !enabled {
            continue;
        }
        progress.source.store(i, Ordering::Relaxed);
        let mut pending = match roots(&local, i) {
            Ok(roots) => roots,
            Err(_) => {
                preview.summary.skipped += 1;
                continue;
            }
        };
        preview.summary.visited[i] = true;
        while let Some(path) = pending.pop() {
            if progress.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "Scan canceled."));
            }
            let Ok(entries) = fs::read_dir(&path) else {
                preview.summary.skipped += 1;
                continue;
            };
            for entry in entries {
                if progress.cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "Scan canceled."));
                }
                let Ok(entry) = entry else {
                    preview.summary.skipped += 1;
                    continue;
                };
                inspected += 1;
                if inspected % 64 == 0 {
                    progress.checked.store(inspected, Ordering::Relaxed);
                }
                // On Windows DirEntry carries the attributes returned by directory enumeration.
                let Ok(metadata) = entry.metadata() else {
                    preview.summary.skipped += 1;
                    continue;
                };
                if !regular(&metadata) {
                    continue;
                }
                if i != 0 && matches!(entry.file_name().to_str(), Some("index" | "index-dir")) {
                    continue;
                }
                if metadata.is_dir() {
                    pending.push(entry.path());
                } else if metadata.is_file() && metadata.modified().is_ok_and(|time| time <= cutoff)
                {
                    if preview.files.len() == MAX_FILES {
                        preview.summary.limited = true;
                        progress.checked.store(inspected, Ordering::Relaxed);
                        return Ok(preview);
                    }
                    preview.summary.counts[i] += 1;
                    preview.summary.bytes[i] =
                        preview.summary.bytes[i].saturating_add(metadata.len());
                    preview.files.push(Candidate {
                        path: entry.path(),
                        bytes: metadata.len(),
                        modified: metadata.last_write_time(),
                        created: metadata.creation_time(),
                    });
                }
            }
        }
    }
    progress.checked.store(inspected, Ordering::Relaxed);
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

        let preview = scan_at(&base, Options::default(), &Progress::default()).unwrap();
        assert_eq!(preview.count(), 2);
        assert_eq!(preview.summary.total(), 10);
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
    #[test]
    fn schedules_are_opt_in_and_skip_repeated_polls() {
        let mut options = Options::default();
        assert!(!options.due(5000000, true));
        options.schedule = 1;
        assert!(options.due(0, true));
        assert!(!options.due(0, false));
        options.last_scheduled = 1000;
        for (setting, seconds) in [(2, 86400), (3, 604800)] {
            options.schedule = setting;
            assert!(!options.due(999 + seconds, true));
            assert!(options.due(1000 + seconds, false));
        }
        options.selected = [false; 5];
        options.auto_remove = true;
        options.normalize();
        assert_eq!(options.schedule, 0);
        assert!(!options.auto_remove);
        let mut invalid = Options {
            days: 0,
            schedule: 2,
            auto_remove: true,
            ..Default::default()
        };
        invalid.normalize();
        assert!(!invalid.auto_remove && !invalid.due(i64::MAX, true));
    }

    #[test]
    fn scans_only_selected_sources_and_respects_age_and_cancellation() {
        let uid = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("pc-protector-choices-{uid}"));
        let mut folders = vec![base.join("Temp")];
        for browser in BROWSERS {
            folders.push(base.join(browser).join(r"Default\Cache\Cache_Data"));
        }
        folders.push(base.join(r"Mozilla\Firefox\Profiles\sample\cache2\entries"));
        for folder in &folders {
            fs::create_dir_all(folder).unwrap();
            write_aged(&folder.join("sample.dat"));
        }
        let index = folders[1].join("index");
        write_aged(&index);
        let mut options = Options::default();
        for i in 0..5 {
            options.selected = [false; 5];
            options.selected[i] = true;
            let single = scan_at(&base, options, &Progress::default()).unwrap();
            assert_eq!(single.count(), 1);
            assert_eq!(single.summary.bytes[i], 5);
        }
        options.selected = [true, false, true, false, true];
        options.days = 7;
        assert_eq!(
            scan_at(&base, options, &Progress::default())
                .unwrap()
                .count(),
            0
        );
        options.days = 2;
        let cancel = Progress::default();
        cancel.cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            scan_at(&base, options, &cancel).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
        let chosen = scan_at(&base, options, &Progress::default()).unwrap();
        assert_eq!(chosen.summary.counts, [1, 0, 1, 0, 1]);
        assert_eq!(chosen.remove().removed, 3);
        for (i, folder) in folders.iter().enumerate() {
            assert_eq!(folder.join("sample.dat").exists(), !options.selected[i]);
        }
        assert!(index.exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn auto_removal_requires_approval_and_a_complete_nonempty_scan() {
        let mut s = Summary::default();
        assert!(!s.can_auto_remove(true));
        s.counts[0] = 42;
        assert!(!s.can_auto_remove(false));
        assert!(s.can_auto_remove(true));
        s.limited = true;
        assert!(!s.can_auto_remove(true));
        s.limited = false;
        s.skipped = 1;
        assert!(!s.can_auto_remove(true));
    }
}
