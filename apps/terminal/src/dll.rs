//! Where Windows may look for a library that is asked for by name alone.
//!
//! portable-pty asks for `conpty.dll` by name: a newer console host beside
//! the program, if there is one. By default Windows then also looks in the
//! working folder and in every PATH folder. The Terminal's working folder
//! can be a folder that somebody else made (the menu entry starts it at the
//! clicked folder), so a file of that name there would run inside the
//! Terminal. After `limit`, a load by name looks in the Terminal's own
//! folder and in System32, and nowhere else.
//!
//! `limit` cannot cover an import: Windows resolves the program's import
//! table before `main` runs, with the default search. Every import must
//! then be a file that Windows itself has in System32. The Visual C++
//! runtime (`VCRUNTIME140.dll`) is not such a file, so `.cargo/config.toml`
//! links the C runtime into the program and the import does not exist.

/// Limits where a library is looked for by name, for this whole process.
/// It cannot be undone, and it can be called again. `main` calls it before
/// anything else, and a tab calls it before its shell starts.
#[cfg(windows)]
pub fn limit() -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // SAFETY: the call takes two flags and changes this process's own list.
    let done = unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if done == 0 {
        return Err(
            "Windows did not limit where libraries load from, so no shell was started.".to_owned(),
        );
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn limit() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    fn squeezed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn the_program_limits_the_search_before_anything_else() {
        let main = squeezed(include_str!("main.rs"));
        assert!(main.contains("fnmain(){let_=dll::limit();"));
        assert!(main.contains("moddll;"));
    }

    /// The call in `main` can fail without a word, so a tab does not rely
    /// on it: the limit stands, or no shell starts.
    #[test]
    fn a_tab_sets_the_limit_before_its_console_opens() {
        let pty = squeezed(include_str!("pty.rs"));
        assert!(pty.contains("crate::dll::limit()?;letpair=native_pty_system()"));
        // One place opens a console for a tab. The other three are tests.
        assert_eq!(pty.matches("native_pty_system()").count(), 4);
        assert_eq!(pty.matches("crate::dll::limit()?;").count(), 1);
    }

    /// One setting for the whole workspace, so the Agent and the menu
    /// library get it too.
    #[test]
    fn the_c_runtime_is_linked_into_every_program() {
        let config = squeezed(include_str!("../../../.cargo/config.toml"));
        assert!(config.contains(
            "[target.'cfg(all(windows,target_env=\"msvc\"))']\
             rustflags=[\"-C\",\"target-feature=+crt-static\"]"
        ));
    }

    /// A `RUSTFLAGS` variable replaces the list in `.cargo/config.toml`, and
    /// the build would then import the runtime again without a word.
    #[test]
    fn no_workflow_sets_its_own_compiler_flags() {
        for workflow in [
            include_str!("../../../.github/workflows/ci.yml"),
            include_str!("../../../.github/workflows/release.yml"),
            include_str!("../../../scripts/build-release.ps1"),
        ] {
            assert!(!workflow.contains("RUSTFLAGS"));
        }
    }

    #[cfg(windows)]
    mod windows {
        use super::super::limit;
        use std::path::{Path, PathBuf};
        use std::process::Command;

        /// How the child is to probe: `default`, `limited`, `limited-pty` or
        /// `host`.
        const MODE: &str = "LABS_DLL_PROBE";
        /// The library the child asks for by name.
        const NAME: &str = "LABS_DLL_PROBE_NAME";
        const CHILD: &str = "dll::tests::windows::the_probe_in_a_child";

        fn loads_by_name(name: &str) -> bool {
            use windows_sys::Win32::Foundation::FreeLibrary;
            use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
            let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            // SAFETY: `wide` ends with a zero and lives past the call. This
            // is the call that portable-pty makes for `conpty.dll`.
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                return false;
            }
            // SAFETY: `module` is the handle that the load gave.
            unsafe { FreeLibrary(module) };
            true
        }

        /// Not a check of its own. The limit is for a whole process and
        /// cannot be undone, so each check starts this program again with
        /// `MODE` set, and this is what runs there. Without `MODE` it does
        /// nothing.
        #[test]
        fn the_probe_in_a_child() {
            let Ok(mode) = std::env::var(MODE) else {
                return;
            };
            if mode != "default" {
                limit().expect("the limit is set");
                limit().expect("and a second call does no harm");
            }
            let answer = if mode == "host" {
                use portable_pty::{native_pty_system, PtySize};
                let size = PtySize {
                    rows: 24,
                    cols: 80,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                // The console lives until the host was looked at.
                let console = native_pty_system().openpty(size);
                match (console.is_ok(), crate::host::seen()) {
                    (false, _) => "console failed",
                    (true, crate::host::Host::New) => "new host",
                    (true, crate::host::Host::Windows) => "windows host",
                }
            } else if mode == "limited-pty" {
                use portable_pty::{native_pty_system, PtySize};
                let size = PtySize {
                    rows: 24,
                    cols: 80,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                match native_pty_system().openpty(size) {
                    Ok(_) => "console opened",
                    Err(_) => "console failed",
                }
            } else {
                let name = std::env::var(NAME).expect("a name to ask for");
                if loads_by_name(&name) {
                    "loaded"
                } else {
                    "not loaded"
                }
            };
            println!("\nPROBE:{answer}");
        }

        struct Folders {
            root: PathBuf,
            /// Holds the library. Nothing else is in it.
            planted: PathBuf,
            /// Holds nothing.
            empty: PathBuf,
            /// A name that no real library has.
            name: String,
        }

        impl Drop for Folders {
            /// A console host that a child started can hold its working
            /// folder for a moment after the child ended, so this tries
            /// for up to 3 s.
            fn drop(&mut self) {
                for _ in 0..30 {
                    let _ = std::fs::remove_dir_all(&self.root);
                    if !self.root.exists() {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }

        /// A real, harmless library under a strange name: a copy of
        /// Windows's own `version.dll`, in a folder that this test made.
        fn folders(tag: &str, name: Option<&str>) -> Folders {
            let root = std::env::temp_dir().join(format!("labs-dll-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let planted = root.join("planted");
            let empty = root.join("empty");
            std::fs::create_dir_all(&planted).unwrap();
            std::fs::create_dir_all(&empty).unwrap();
            let name = match name {
                Some(name) => name.to_owned(),
                None => format!("labs-probe-{tag}-{}.dll", std::process::id()),
            };
            let windows = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"));
            std::fs::copy(
                windows.join("System32").join("version.dll"),
                planted.join(&name),
            )
            .expect("the copy");
            Folders {
                root,
                planted,
                empty,
                name,
            }
        }

        fn probe(
            program: &Path,
            mode: &str,
            name: &str,
            cwd: &Path,
            on_path: Option<&Path>,
        ) -> String {
            let mut child = Command::new(program);
            child
                .args([CHILD, "--exact", "--nocapture", "--test-threads=1"])
                .current_dir(cwd)
                .env(MODE, mode)
                .env(NAME, name);
            if let Some(folder) = on_path {
                let mut path = std::env::var_os("PATH").unwrap_or_default();
                path.push(";");
                path.push(folder);
                child.env("PATH", path);
            }
            let out = child.output().expect("the probe runs");
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|line| line.strip_prefix("PROBE:"))
                .unwrap_or("no answer")
                .to_owned()
        }

        fn this_program() -> PathBuf {
            std::env::current_exe().expect("this program")
        }

        #[test]
        fn a_library_in_the_working_folder_is_not_loaded_by_name() {
            let f = folders("cwd", None);
            let me = this_program();
            // Without the limit Windows takes it: the probe can see a load.
            assert_eq!(probe(&me, "default", &f.name, &f.planted, None), "loaded");
            assert_eq!(
                probe(&me, "limited", &f.name, &f.planted, None),
                "not loaded"
            );
        }

        #[test]
        fn a_library_in_a_path_folder_is_not_loaded_by_name() {
            let f = folders("path", None);
            let me = this_program();
            assert_eq!(
                probe(&me, "default", &f.name, &f.empty, Some(&f.planted)),
                "loaded"
            );
            assert_eq!(
                probe(&me, "limited", &f.name, &f.empty, Some(&f.planted)),
                "not loaded"
            );
        }

        /// What must go on: Windows's own libraries, and a library that
        /// ships beside the program (a newer console host would).
        #[test]
        fn a_system_library_and_one_beside_the_program_still_load() {
            let f = folders("beside", None);
            let me = this_program();
            assert_eq!(
                probe(&me, "limited", "msimg32.dll", &f.empty, None),
                "loaded"
            );
            // The same program, started from the folder that holds the
            // library. The working folder is another one.
            let beside = f.planted.join("probe.exe");
            std::fs::copy(&me, &beside).expect("the copy of this program");
            assert_eq!(probe(&beside, "limited", &f.name, &f.empty, None), "loaded");
            // And it is the program's folder that counts, not the name.
            assert_eq!(probe(&me, "limited", &f.name, &f.empty, None), "not loaded");
        }

        /// A file named `conpty.dll` in the working folder: the console
        /// still opens, on Windows's own console host.
        #[test]
        fn a_console_opens_with_a_strange_conpty_in_the_working_folder() {
            let f = folders("conpty", Some("conpty.dll"));
            let me = this_program();
            assert_eq!(
                probe(&me, "limited-pty", &f.name, &f.planted, None),
                "console opened"
            );
        }

        /// Nothing beside the program: Windows's own host runs the console,
        /// and the Terminal knows it.
        #[test]
        fn a_console_without_the_two_files_is_seen_on_windows_s_own_host() {
            let f = folders("hostless", None);
            assert_eq!(
                probe(&this_program(), "host", &f.name, &f.empty, None),
                "windows host"
            );
        }

        /// The two files of Microsoft's newer console host beside the
        /// program: that host runs the console. `scripts/get-conpty.ps1`
        /// downloads the files and checks their pinned hashes; CI sets
        /// `LABS_CONPTY_DIR` to its folder. Without the variable this check
        /// does not run on a developer's machine, and fails in CI.
        #[test]
        fn a_console_runs_on_the_newer_host_beside_the_program() {
            let Some(source) = std::env::var_os("LABS_CONPTY_DIR") else {
                assert!(
                    std::env::var_os("CI").is_none(),
                    "LABS_CONPTY_DIR is not set in CI"
                );
                eprintln!("not run: LABS_CONPTY_DIR is not set (scripts/get-conpty.ps1)");
                return;
            };
            let source = PathBuf::from(source);
            let f = folders("host", None);
            let beside = f.planted.join("probe.exe");
            std::fs::copy(this_program(), &beside).expect("the copy of this program");
            for file in ["conpty.dll", "OpenConsole.exe"] {
                std::fs::copy(source.join(file), f.planted.join(file))
                    .unwrap_or_else(|_| panic!("{file} is in LABS_CONPTY_DIR"));
            }
            assert_eq!(probe(&beside, "host", &f.name, &f.empty, None), "new host");
            // One file alone is not the newer host.
            std::fs::remove_file(f.planted.join("conpty.dll")).expect("the library goes");
            assert_eq!(
                probe(&beside, "host", &f.name, &f.empty, None),
                "windows host"
            );
        }

        /// The library names in a 64-bit program's import table and its
        /// delay-load table, in lower case.
        fn imports(file: &[u8]) -> Vec<String> {
            let short = |at: usize| usize::from(u16::from_le_bytes([file[at], file[at + 1]]));
            let long = |at: usize| {
                u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]) as usize
            };
            let pe = long(0x3c);
            assert_eq!(&file[pe..pe + 4], b"PE\0\0", "a Windows program");
            let optional = pe + 24;
            assert_eq!(short(optional), 0x20b, "a 64-bit program");
            let sections = optional + short(pe + 20);
            let count = short(pe + 6);
            // Where an address in the loaded program is in the file.
            let place = |address: usize| {
                (0..count)
                    .map(|n| sections + 40 * n)
                    .find_map(|s| {
                        let start = long(s + 12);
                        let size = long(s + 8).max(long(s + 16));
                        (start <= address && address < start + size)
                            .then(|| long(s + 20) + address - start)
                    })
                    .expect("the address is in a section")
            };
            let name = |address: usize| {
                let at = place(address);
                let end = file[at..].iter().position(|b| *b == 0).expect("an end");
                String::from_utf8_lossy(&file[at..at + end]).to_ascii_lowercase()
            };
            let mut names = Vec::new();
            // (directory, size of one entry, where the name's address is)
            for (directory, entry, field) in [(1, 20, 12), (13, 32, 4)] {
                let table = long(optional + 112 + 8 * directory);
                if table == 0 {
                    continue;
                }
                let mut at = place(table);
                while long(at + field) != 0 {
                    names.push(name(long(at + field)));
                    at += entry;
                }
            }
            names
        }

        /// This test program is linked the same way as the Terminal: the
        /// same crate, the same build script, the same compiler flags.
        #[test]
        fn no_import_is_the_visual_c_runtime() {
            let file = std::fs::read(this_program()).expect("this program's own file");
            let names = imports(&file);
            assert!(
                names.iter().any(|name| name == "kernel32.dll"),
                "the import table was not read: {names:?}"
            );
            let runtime: Vec<&String> = names
                .iter()
                .filter(|name| name.starts_with("vcruntime") || name.starts_with("msvcp"))
                .collect();
            assert!(
                runtime.is_empty(),
                "the program imports the Visual C++ runtime: {runtime:?}"
            );
        }
    }
}
