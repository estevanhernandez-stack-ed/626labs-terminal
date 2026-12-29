//! The Terminal's `stage` folder under the profile folder, and how a file is
//! put in it. The tally file (`tally.rs`), the hook's drops
//! (`stage_hook.rs`) and the hook settings file (`stage.rs`) use it.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The parts of the folder under the profile folder.
pub const FOLDER: [&str; 3] = [".626labs", "terminal", "stage"];

pub fn refused() -> std::io::Error {
    std::io::ErrorKind::InvalidInput.into()
}

/// Makes each folder of `parts` under `profile`, one at a time, and gives the
/// last. No part may be a link (a junction is one): each folder is checked
/// before the next is made. On Unix the folders below the first are 0700
/// (`.626labs` keeps its mode).
pub fn make(profile: &Path, parts: &[&str]) -> std::io::Result<PathBuf> {
    let mut folder = profile.to_path_buf();
    for (depth, part) in parts.iter().enumerate() {
        folder.push(part);
        match std::fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        if !std::fs::symlink_metadata(&folder)?.is_dir() {
            return Err(refused());
        }
        #[cfg(unix)]
        if depth > 0 {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        }
        #[cfg(not(unix))]
        let _ = depth;
    }
    Ok(folder)
}

/// The folder of `parts` under `profile`, when it is there and every part is
/// a real folder. Nothing is made, and no link is followed.
pub fn find(profile: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut folder = profile.to_path_buf();
    for part in parts {
        folder.push(part);
        if !std::fs::symlink_metadata(&folder).ok()?.is_dir() {
            return None;
        }
    }
    Some(folder)
}

/// Puts `bytes` at `file`: `temp`, a new file in the same folder, then one
/// rename. A folder or a link at `file` is refused and left as it is. On
/// Unix the file is 0600.
pub fn put(file: &Path, temp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::symlink_metadata(file).is_ok_and(|m| !m.is_file()) {
        return Err(refused());
    }
    // One left by a crash. A link here is removed, not followed.
    let _ = std::fs::remove_file(temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut new = options.open(temp)?;
    let written = new.write_all(bytes);
    drop(new);
    let done = written.and_then(|()| std::fs::rename(temp, file));
    if done.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    done
}
