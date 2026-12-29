//! The player's position, from the names of their screenshots.
//!
//! When the player presses the screenshot key of the game in a raid, the game
//! writes the position and the direction of the camera in the file name:
//!
//! `2026-12-29[05-07]_184.10, -48.39, -119.22_0.09987, 0.45403, -0.05160, 0.88387_4.89 (0).png`
//!
//! Only the names are read, never the images. Outside a raid, the name has no
//! position.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A screenshot taken in a raid.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    /// Local time, to the minute, written like in the logs (`2026-12-29 05:07`).
    pub minute: String,
    /// Meters: `x` and `z` on the ground, `y` up.
    pub position: [f32; 3],
    /// Direction the player looks at, on the ground: radians, 0 along `+z`, a
    /// quarter turn along `+x`.
    pub heading: f32,
}

/// Reads a file name; `None` if it is not a screenshot with a position.
pub fn parse_name(name: &str) -> Option<Shot> {
    let mut parts = name.strip_suffix(".png")?.split('_');
    let (day, clock) = parts.next()?.strip_suffix(']')?.split_once('[')?;
    let (hour, minute) = clock.split_once('-')?;
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if day.len() != 10 || !digits(hour, 2) || !digits(minute, 2) {
        return None;
    }
    let position = numbers::<3>(parts.next()?)?;
    // The rotation is the last field in the older names: "0.88387 (0)".
    let [x, y, z, w] = numbers::<4>(parts.next()?.split(" (").next()?)?;
    // Where the rotation takes the forward axis (+z).
    let forward = [2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y)];
    Some(Shot { minute: format!("{day} {hour}:{minute}"), position, heading: forward[0].atan2(forward[1]) })
}

fn numbers<const N: usize>(text: &str) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    let mut values = text.split(", ");
    for v in &mut out {
        *v = values.next()?.trim().parse().ok().filter(|f: &f32| f.is_finite())?;
    }
    values.next().is_none().then_some(out)
}

/// Folder where the game puts the screenshots.
pub fn default_dir() -> Option<PathBuf> {
    Some(directories::UserDirs::new()?.document_dir()?.join("Escape from Tarkov").join("Screenshots"))
}

/// Newest screenshot with a position, created after `after`.
pub fn newest(dir: &Path, after: Option<SystemTime>) -> Option<(SystemTime, Shot)> {
    created_after(dir, after).max_by_key(|(created, _)| *created)
}

/// Screenshots with a position taken from the minute `since`, oldest first.
pub fn taken_since(dir: &Path, since: &str) -> Vec<(SystemTime, Shot)> {
    let mut out: Vec<_> = created_after(dir, None).filter(|(_, s)| s.minute.as_str() >= since).collect();
    out.sort_by_key(|(created, _)| *created);
    out
}

fn created_after(dir: &Path, after: Option<SystemTime>) -> impl Iterator<Item = (SystemTime, Shot)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        // On Windows, the dates come with the listing: no file is opened.
        .filter_map(|e| Some((e.metadata().ok()?.created().ok()?, e)))
        .filter(move |(created, _)| after.is_none_or(|a| *created > a))
        .filter_map(|(created, e)| Some((created, parse_name(e.file_name().to_str()?)?)))
}

/// Tells when files appear in a folder: the thread sleeps until then.
pub struct FolderWatch {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

// SAFETY: a wait handle can be used from any thread; it is owned by this value.
#[cfg(windows)]
unsafe impl Send for FolderWatch {}

impl FolderWatch {
    /// `None` if the folder does not exist (no screenshot taken yet).
    pub fn new(dir: &Path) -> Option<FolderWatch> {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FindFirstChangeNotificationW};
            use windows::core::HSTRING;
            let handle = FindFirstChangeNotificationW(&HSTRING::from(dir), false, FILE_NOTIFY_CHANGE_FILE_NAME).ok()?;
            Some(FolderWatch { handle })
        }
        #[cfg(not(windows))]
        {
            let _ = dir;
            None
        }
    }

    /// Waits for a change, at most `timeout`; `true` if there was one. `None`
    /// when nothing more will be told: the folder was deleted.
    pub fn wait(&self, timeout: Duration) -> Option<bool> {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::WAIT_OBJECT_0;
            use windows::Win32::Storage::FileSystem::FindNextChangeNotification;
            use windows::Win32::System::Threading::WaitForSingleObject;
            let changed = WaitForSingleObject(self.handle, timeout.as_millis().min(60_000) as u32) == WAIT_OBJECT_0;
            if changed && FindNextChangeNotification(self.handle).is_err() {
                return None;
            }
            Some(changed)
        }
        #[cfg(not(windows))]
        {
            std::thread::sleep(timeout);
            Some(false)
        }
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_position_in_the_name() {
        let s = parse_name("2026-12-29[05-07]_184.10, -48.39, -119.22_0.09987, 0.45403, -0.05160, 0.88387_4.89 (0).png").unwrap();
        assert_eq!(s.minute, "2026-12-29 05:07");
        assert_eq!(s.position, [184.10, -48.39, -119.22]);
        // Mostly a turn around the vertical axis: 2 × asin(0.454) ≈ 54°.
        assert!((s.heading.to_degrees() - 54.4).abs() < 1.5, "{}", s.heading.to_degrees());
        // Older names, without the last number.
        let old = parse_name("2026-10-01[21-30]_1.00, 2.00, 3.00_0.00000, 1.00000, 0.00000, 0.00000 (3).png").unwrap();
        assert!((old.heading.abs() - std::f32::consts::PI).abs() < 1e-3, "half turn");
    }

    #[test]
    fn other_files_are_ignored() {
        for name in [
            "2026-12-11[02-02] (0).png",
            "holiday.png",
            "",
            "2026-12-29[05-07]_184.10, -48.39_0.1, 0.4, -0.1, 0.9 (0).png",
            "2026-12-29[05-07]_NaN, 1.0, 1.0_0.1, 0.4, -0.1, 0.9 (0).png",
            "2026-12-29[05-07]_1.0, 1.0, 1.0_0.1, 0.4, -0.1, 0.9 (0).jpg",
        ] {
            assert_eq!(parse_name(name), None, "{name}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_new_file_wakes_the_watch() {
        let dir = std::env::temp_dir().join(format!("ts-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(FolderWatch::new(&dir.join("missing")).is_none());
        let watch = FolderWatch::new(&dir).unwrap();
        assert_eq!(watch.wait(Duration::from_millis(1)), Some(false));
        std::fs::write(dir.join("2026-12-29[05-07]_1.00, 2.00, 3.00_0.0, 0.0, 0.0, 1.0_4.89 (0).png"), "").unwrap();
        assert_eq!(watch.wait(Duration::from_secs(5)), Some(true));
        let (at, shot) = newest(&dir, None).unwrap();
        assert_eq!(shot.position, [1.0, 2.0, 3.0]);
        assert!(newest(&dir, Some(at)).is_none(), "already read");
        std::fs::write(dir.join("2026-12-29[05-09]_4.00, 2.00, 3.00_0.0, 0.0, 0.0, 1.0_4.89 (0).png"), "").unwrap();
        let path = |since: &str| taken_since(&dir, since).iter().map(|(_, s)| s.position[0]).collect::<Vec<_>>();
        assert_eq!((path("2026-12-29 05:07"), path("2026-12-29 05:08")), (vec![1.0, 4.0], vec![4.0]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
