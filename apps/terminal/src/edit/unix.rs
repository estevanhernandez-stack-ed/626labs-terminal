//! The write of a save on Unix (`edit.rs`, which runs every check first).
//!
//! The same steps as on Windows: a new file beside the real one, then one
//! rename over it. A rename would give the file a new owner and new
//! permission bits, so two things are added. The new file gets the old
//! file's bits before the rename, set on the open handle. And a file that
//! another user owns, or that its owner may not write, is refused: the
//! rename needs only the folder, so it would pass where a write would not,
//! and it would take the file over. Extended attributes, ACLs and the owner
//! are not kept.

use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use super::{temp_name, Refusal, TEMP_TRIES};
use crate::doc;

/// The permission bits of a mode, the set-id and sticky bits with them.
const BITS: u32 = 0o7777;
/// The owner may write.
const OWNER_WRITE: u32 = 0o200;

/// Writes `bytes` to a new file beside `target`, then renames it over
/// `target`. `target` is a real path: links are resolved already.
pub(super) fn write_through(target: &Path, bytes: &[u8], seed: u64) -> Result<(), Refusal> {
    // SAFETY: the call takes nothing, touches no memory and cannot fail.
    let user = unsafe { libc::geteuid() };
    write_as(target, bytes, seed, user)
}

/// [`write_through`], with the user who saves passed in.
pub(super) fn write_as(target: &Path, bytes: &[u8], seed: u64, user: u32) -> Result<(), Refusal> {
    let dir = target.parent().ok_or(Refusal::Failed)?;
    let name = target
        .file_name()
        .ok_or(Refusal::Failed)?
        .to_string_lossy()
        .into_owned();
    // Not through a link: a path that became one since it was checked is
    // not the file that was read.
    let old = std::fs::symlink_metadata(target).map_err(|_| Refusal::Failed)?;
    if !old.is_file() {
        return Err(Refusal::Failed);
    }
    if old.uid() != user || old.mode() & OWNER_WRITE == 0 {
        return Err(Refusal::ReadOnly);
    }
    for n in 0..TEMP_TRIES {
        let temp = dir.join(temp_name(&name, seed.wrapping_add(n)));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            // Nobody else reads the text before the old bits are on it.
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&temp)
        {
            Ok(file) => file,
            // A file with that name is there. It is not ours: try another.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(Refusal::Failed),
        };
        // The bits after the bytes: a write can clear the set-id bits.
        let written = file
            .write_all(bytes)
            .and_then(|_| file.set_permissions(std::fs::Permissions::from_mode(old.mode() & BITS)))
            .and_then(|_| file.sync_all())
            .is_ok();
        drop(file);
        // The new file must be in the folder of the real one. A folder that
        // became a link in between is not followed.
        let placed = written
            && doc::real(&temp)
                .ok()
                .is_some_and(|real| real.parent() == Some(dir));
        if placed && std::fs::rename(&temp, target).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&temp);
        return Err(Refusal::Failed);
    }
    Err(Refusal::Failed)
}
