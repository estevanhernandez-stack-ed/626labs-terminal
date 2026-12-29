//! The zsh and bash forms of the result marks (`shell_report.zsh`,
//! `shell_report.bash`). The marks are `ESC ] 6262;C;<nonce> BEL` as a typed
//! line is about to run and `ESC ] 6262;D;<nonce>;<exit code> BEL` at the
//! next prompt. A Unix pty passes them in order, so they need no title and
//! no cursor place. xterm.js handles no OSC 6262, and draws none it does
//! not know.
//!
//! zsh is given a private folder as `ZDOTDIR` with our four start files.
//! Each sources the person's file of the same name with `ZDOTDIR` as the
//! person has it, and the last one adds the hooks. bash is given our file as
//! `--init-file`. It reads the files of a login shell itself and then adds a
//! DEBUG trap and `PROMPT_COMMAND` parts.
//!
//! The nonce is written into the first file that the shell reads, and that
//! file removes itself before any start file of the person runs. It is in no
//! environment variable and no argument.
//!
//! A plain tab opened on air uses the same files with an empty nonce
//! ([`on_air`]): no marks, and the short prompt of `LABS_ON_AIR`.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const ZSH: &str = include_str!("../shell_report.zsh");
const BASH: &str = include_str!("../shell_report.bash");

/// zsh reads these from our folder after `.zshenv`.
const ZSH_STAGES: [(&str, &str); 3] = [
    (
        ".zprofile",
        "__lab626_theirs\n\
         [[ ! -f \"${ZDOTDIR-$HOME}/.zprofile\" ]] || 'builtin' 'source' \"${ZDOTDIR-$HOME}/.zprofile\"\n\
         __lab626_ours\n",
    ),
    (
        ".zshrc",
        "__lab626_theirs\n\
         __lab626_history\n\
         [[ ! -f \"${ZDOTDIR-$HOME}/.zshrc\" ]] || 'builtin' 'source' \"${ZDOTDIR-$HOME}/.zshrc\"\n\
         if [[ -o login ]]; then __lab626_ours; else __lab626_hooks; fi\n",
    ),
    (
        ".zlogin",
        "__lab626_theirs\n\
         [[ ! -f \"${ZDOTDIR-$HOME}/.zlogin\" ]] || 'builtin' 'source' \"${ZDOTDIR-$HOME}/.zlogin\"\n\
         __lab626_hooks\n",
    ),
];

/// The folder of one tab's start files. It goes when this is dropped, which
/// is when the tab ends.
#[derive(Debug)]
pub struct InitDir(PathBuf);

impl InitDir {
    /// A new folder under `temp`, for the user alone, with a name that no
    /// other tab had.
    fn new(temp: &Path) -> io::Result<InitDir> {
        let name = super::new_nonce().ok_or_else(|| io::Error::other("no randomness"))?;
        let dir = temp.join(format!("626-shell-{name}"));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(InitDir(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, text: &str) -> io::Result<PathBuf> {
        let file = self.0.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?
            .write_all(text.as_bytes())?;
        Ok(file)
    }
}

impl Drop for InitDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// How one result tab's shell starts.
#[derive(Debug)]
pub struct Init {
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub dir: InitDir,
}

/// The start of a tab whose recipe returns its result. `shell` is `zsh` or
/// `bash`, `temp` the folder for the start files and `zdotdir` the Terminal's
/// own `ZDOTDIR`.
pub fn start(shell: &str, nonce: &str, temp: &Path, zdotdir: Option<OsString>) -> io::Result<Init> {
    let dir = InitDir::new(temp)?;
    let mut args = crate::pty::approval_args(shell);
    let mut env = Vec::new();
    match shell {
        "zsh" => {
            dir.write(".zshenv", &ZSH.replace("@NONCE@", nonce))?;
            for (name, text) in ZSH_STAGES {
                dir.write(name, text)?;
            }
            env.push(("ZDOTDIR".into(), dir.path().into()));
            if let Some(theirs) = zdotdir {
                env.push(("__LAB626_ZDOTDIR".into(), theirs));
            }
        }
        "bash" => {
            let file = dir.write("init.bash", &BASH.replace("@NONCE@", nonce))?;
            args.push("--init-file".into());
            args.push(file.into());
        }
        _ => return Err(io::Error::other("no init for this shell")),
    }
    Ok(Init { args, env, dir })
}

/// The start of a tab opened on air that has no start files of its own:
/// those of [`start`] with no nonce, for the short prompt. `None` for a tab
/// opened off air, one that has its files, a shell that takes none, and
/// files that could not be written; the tab then starts as it would.
pub fn on_air(
    shell: &str,
    on_air: bool,
    has_init: bool,
    temp: &Path,
    zdotdir: Option<OsString>,
) -> Option<Init> {
    if !on_air || has_init {
        return None;
    }
    start(shell, "", temp, zdotdir).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const NONCE: &str = "00112233445566778899aabbccddeeff";

    fn temp() -> PathBuf {
        std::env::temp_dir()
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn each_tab_has_a_private_folder_that_goes_with_it() {
        let a = start("zsh", NONCE, &temp(), None).unwrap();
        let b = start("zsh", NONCE, &temp(), Some("/Users/someone/z".into())).unwrap();
        assert_ne!(a.dir.path(), b.dir.path());
        assert_eq!(mode(a.dir.path()), 0o700);
        for name in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
            assert_eq!(mode(&a.dir.path().join(name)), 0o600, "{name}");
        }
        assert_eq!(a.args, crate::pty::approval_args("zsh"));
        assert_eq!(a.env, [("ZDOTDIR".into(), a.dir.path().into())]);
        assert_eq!(b.env[1].0, "__LAB626_ZDOTDIR");
        let gone = a.dir.path().to_owned();
        drop(a);
        assert!(!gone.exists());
    }

    #[test]
    fn only_a_tab_opened_on_air_with_no_files_gets_them() {
        for shell in ["zsh", "bash"] {
            assert!(on_air(shell, false, false, &temp(), None).is_none());
            assert!(on_air(shell, true, true, &temp(), None).is_none());
            let init = on_air(shell, true, false, &temp(), None).unwrap();
            let first = if shell == "zsh" {
                ".zshenv"
            } else {
                "init.bash"
            };
            let text = fs::read_to_string(init.dir.path().join(first)).unwrap();
            assert!(!text.contains("@NONCE@"));
            assert!(text.contains("__lab626_nonce=''"));
        }
        assert!(on_air("fish", true, false, &temp(), None).is_none());
    }

    /// The nonce is in one file, which the shell removes: never in an
    /// argument or a variable.
    #[test]
    fn the_nonce_is_in_no_argument_and_no_variable() {
        for shell in ["zsh", "bash"] {
            let init = start(shell, NONCE, &temp(), None).unwrap();
            let said = format!("{:?}{:?}", init.args, init.env);
            assert!(!said.contains(NONCE), "{shell}");
            let holding: Vec<String> = fs::read_dir(init.dir.path())
                .unwrap()
                .map(|f| f.unwrap().path())
                .filter(|f| fs::read_to_string(f).unwrap().contains(NONCE))
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            let first = if shell == "zsh" {
                ".zshenv"
            } else {
                "init.bash"
            };
            assert_eq!(holding, [first]);
        }
        assert!(start("fish", NONCE, &temp(), None).is_err());
        assert!(!ZSH.contains('\r') && !BASH.contains('\r'));
    }
}
