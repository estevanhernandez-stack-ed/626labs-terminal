//! "New agent tab": a tab for one Claude Code session that works in a git
//! worktree of its own, so that several sessions can work in one repository
//! and not write over each other.
//!
//! Claude Code makes the worktree itself. `claude --worktree <name>` makes
//! the folder `.claude/worktrees/<name>` at the repository's top, on a
//! branch of its own, and the session works there. The Terminal adds no git
//! code for this, and it removes nothing: not the folder, not the branch.
//! It does three small things.
//!
//! - **It checks the name.** One to [`MAX_NAME`] of the ASCII letters, the
//!   digits, `-` and `_`, and the first is a letter or a digit. Such a name
//!   is one word in PowerShell, Command Prompt, zsh and bash, with no quote
//!   around it, and it cannot start an option or leave its folder.
//! - **It puts one fixed line in the new tab's prompt**:
//!   `claude --worktree <name>`. Nothing presses Enter. The person reads
//!   the line and sends it, or not, as with a quote (`quote.rs`). No code
//!   of the Terminal starts `claude`.
//! - **It says where the worktree is**, for the Changes view
//!   (`changes.rs`): the repository's top, then `.claude`, `worktrees` and
//!   the name. The place comes from the name alone. It never comes from a
//!   hook or from what the session says. The folder must be there, in the
//!   repository's own folder of worktrees (no link leads out of it), and
//!   hold `.git`. The view then reads it by its own rules, as it reads any
//!   tab's folder.

use std::path::{Path, PathBuf};

use crate::{changes, doc, folder};

/// The most characters in a name.
pub const MAX_NAME: usize = 40;

/// Where Claude Code puts its worktrees, from the repository's top.
pub(crate) const WORKTREES: [&str; 2] = [".claude", "worktrees"];

/// The start of the one line. The name follows, and nothing else.
pub(crate) const LINE: &str = "claude --worktree ";

/// Why no agent tab opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Name,
    NoFolder,
    /// A rule of `folder.rs`, or the folder is missing.
    Folder,
    NoRepo,
    /// The worktree is not there, or it is not a worktree.
    NoWorktree,
}

impl Refusal {
    /// Plain text for the window. Never holds a path or the name.
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::Name => {
                "A name has 1 to 40 letters, digits, - or _, and starts with a letter or a digit."
            }
            Refusal::NoFolder => "This tab has no folder. Open the agent tab from a tab in a repository.",
            Refusal::Folder => "This tab's folder cannot be read.",
            Refusal::NoRepo => {
                "This tab's folder is not in a git repository. An agent tab needs one."
            }
            Refusal::NoWorktree => {
                "This agent tab's worktree is not there. Claude Code makes it when the session starts, and can remove it when the session ends."
            }
        }
    }
}

/// True for a name that the one line and the worktree's folder can hold.
pub fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first
        && name.len() <= MAX_NAME
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The one line for the tab's prompt, with no line end, or none for a name
/// that fails [`name_ok`].
pub fn line(name: &str) -> Option<String> {
    name_ok(name).then(|| format!("{LINE}{name}"))
}

/// Where a new agent tab opens: the top of the repository that holds
/// `folder`, which Claude Code also takes as the place of its worktrees.
/// The name is checked first, so a bad name opens nothing.
pub fn place(folder: Option<&str>, name: &str) -> Result<PathBuf, Refusal> {
    if !name_ok(name) {
        return Err(Refusal::Name);
    }
    let raw = folder.ok_or(Refusal::NoFolder)?;
    let asked = folder::check_folder(raw).map_err(|_| Refusal::Folder)?;
    let real = doc::real(&asked).map_err(|_| Refusal::Folder)?;
    changes::root_of(&real).ok_or(Refusal::NoRepo)
}

/// The text of the worktree's folder for `name` under the repository at
/// `root`, or none for a name that fails [`name_ok`]. No disk access: the
/// caller checks what is there ([`worktree_of`]).
pub(crate) fn worktree(root: &Path, name: &str) -> Option<PathBuf> {
    name_ok(name).then(|| {
        WORKTREES
            .iter()
            .fold(root.to_path_buf(), |at, part| at.join(part))
            .join(name)
    })
}

/// True when `root` is itself the worktree of `name`: a folder of that name
/// in `worktrees` in `.claude`. So a tab whose shell went into its own
/// worktree still reads it.
pub(crate) fn is_worktree(root: &Path, name: &str) -> bool {
    let mut up = root.components().rev().map(|part| part.as_os_str());
    name_ok(name)
        && up.next().is_some_and(|last| last == name)
        && up.next().is_some_and(|last| last == WORKTREES[1])
        && up.next().is_some_and(|last| last == WORKTREES[0])
}

/// The worktree of the agent tab `name` whose shell is in `folder`. It is
/// there, it resolves to a folder of the repository's own folder of
/// worktrees, and it holds `.git`.
pub fn worktree_of(folder: Option<&str>, name: &str) -> Result<PathBuf, Refusal> {
    let root = place(folder, name)?;
    if is_worktree(&root, name) {
        return Ok(root);
    }
    let asked = worktree(&root, name).ok_or(Refusal::Name)?;
    let real = doc::real(&asked).map_err(|_| Refusal::NoWorktree)?;
    let own = real.parent() == asked.parent();
    if !own || real.join(".git").symlink_metadata().is_err() {
        return Err(Refusal::NoWorktree);
    }
    Ok(real)
}

/// The folder that the Changes view reads for a tab: the tab's own folder,
/// or for an agent tab its worktree.
pub fn seat(folder: Option<String>, agent: Option<&str>) -> Result<Option<String>, Refusal> {
    let Some(name) = agent else {
        return Ok(folder);
    };
    let at = worktree_of(folder.as_deref(), name)?;
    Ok(Some(at.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests;
