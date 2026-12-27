//! Which console host runs the tabs of this process.
//!
//! The package carries Microsoft's newer console host beside the program:
//! `conpty.dll` and `OpenConsole.exe`. portable-pty uses them when
//! `conpty.dll` loads, and Windows's own host when it does not. The choice
//! is made once, when the first console opens.
//!
//! The page must know which host it talks to, because the two count the
//! width of a character in different ways. The newer host counts by
//! grapheme, as the page's grapheme addon does. Windows's own host counts
//! each code point, and then the Unicode 11 addon is the closer match. A
//! wrong pair draws text in the wrong cell.
//!
//! The answer is what runs, not what is on disk: a child of this process
//! named `OpenConsole.exe` whose file is in the program's own folder.
//!
//! On Unix there is no console host. A real pty passes every sequence on,
//! so the page treats it as the newer host: grapheme widths and pictures.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    /// The newer host from the program's folder.
    #[cfg_attr(not(windows), allow(dead_code))]
    New,
    /// Windows's own host, or any other.
    #[cfg_attr(not(windows), allow(dead_code))]
    Windows,
    /// A Unix pty, with no console host.
    #[cfg(not(windows))]
    Unix,
}

/// The host of this process's consoles. Call it after a console opened.
#[cfg(windows)]
pub fn seen() -> Host {
    let Some(folder) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
    else {
        return Host::Windows;
    };
    let folder = whole(&folder);
    let beside = windows::children_named("OpenConsole.exe")
        .iter()
        .filter_map(|file| file.parent().map(whole))
        .any(|parent| same(&parent, &folder));
    if beside {
        Host::New
    } else {
        Host::Windows
    }
}

#[cfg(not(windows))]
pub fn seen() -> Host {
    Host::Unix
}

/// The path with links and short names resolved, or the path as it is.
#[cfg(windows)]
fn whole(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Windows file names do not differ by case.
#[cfg(windows)]
fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// The program files of this process's direct children with this name.
    pub fn children_named(name: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        // SAFETY: the call takes two numbers and gives a handle or the
        // invalid value.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        // SAFETY: no call here needs a pointer.
        let me = unsafe { GetCurrentProcessId() };
        // SAFETY: the entry is plain numbers and a text buffer, so zeros are
        // a valid start. The size field is set as the calls require.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `snapshot` is open and `entry` lives past each call.
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while more {
            if entry.th32ParentProcessID == me && named(&entry.szExeFile, name) {
                if let Some(file) = file_of(entry.th32ProcessID) {
                    found.push(file);
                }
            }
            // SAFETY: as above.
            more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        // SAFETY: `snapshot` is the handle that this function opened.
        unsafe { CloseHandle(snapshot) };
        found
    }

    fn named(buffer: &[u16], name: &str) -> bool {
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..end]).eq_ignore_ascii_case(name)
    }

    /// The full path of a process's program, asked with the least access.
    fn file_of(pid: u32) -> Option<PathBuf> {
        // SAFETY: the call takes three numbers and gives a handle or null.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: `process` is open, and `length` says how long `buffer` is.
        let done =
            unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
        // SAFETY: `process` is the handle that this function opened.
        unsafe { CloseHandle(process) };
        (done != 0).then(|| PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
    }
}

#[cfg(test)]
mod tests {
    use super::Host;

    fn squeezed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn the_page_gets_the_host_as_one_plain_word() {
        assert_eq!(serde_json::to_string(&Host::New).unwrap(), "\"new\"");
        assert_eq!(
            serde_json::to_string(&Host::Windows).unwrap(),
            "\"windows\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_pty_has_its_own_word() {
        assert_eq!(super::seen(), Host::Unix);
        assert_eq!(serde_json::to_string(&Host::Unix).unwrap(), "\"unix\"");
    }

    /// The host is looked at after the console opened, and before the
    /// shell starts, so it is the host of this tab's own console.
    #[test]
    fn a_tab_reports_the_host_that_its_console_runs_on() {
        let pty = squeezed(include_str!("pty.rs"));
        assert!(pty.contains(".map_err(|e|e.to_string())?;lethost=crate::host::seen();"));
        assert_eq!(pty.matches("crate::host::seen()").count(), 1);
        assert!(pty.contains("pubstructSpawned{pubid:u32,pubfolder:String,pubhost:Host,}"));
    }

    /// The two files come from one pinned package, each with its own pinned
    /// hash, and only when Microsoft signed them.
    #[test]
    fn the_console_host_is_pinned_and_must_be_microsoft_s() {
        let script = include_str!("../../../scripts/get-conpty.ps1");
        for pin in [
            "$version = '1.25.261218001'",
            "$packageSha256 = '86E2D70F26646B6D717471D31D3C66651DE9C2D96FD3E893A798E1682C9054ED'",
            "Sha256 = '0942FB3251D93A0DA10FDB14A67ADDD841ED884FA2E3198EDEBCF11A226D6A12'",
            "Sha256 = 'DF8593637A0609B291633C5652BDF887B3D7375C2E68194F56A6593525744980'",
            "if ($hash -ne $packageSha256) {",
            "if ($hash -ne $file.Sha256) { throw",
            "if ($signature.Status -ne 'Valid' -or $signer -ne 'Microsoft Corporation') {",
        ] {
            assert_eq!(script.matches(pin).count(), 1, "{pin}");
        }
        // Each check comes before the copy into the package folder.
        let copied = script.find("Copy-Item $source").unwrap();
        assert!(script.find("$file.Sha256) { throw").unwrap() < copied);
        assert!(script.find("'Microsoft Corporation') {").unwrap() < copied);
    }

    /// The release keeps Microsoft's signature on the two files: the pack
    /// does not sign them, and the release job stops if either one is not
    /// Microsoft's or is not beside the Terminal.
    #[test]
    fn the_release_ships_the_console_host_with_microsoft_s_signature() {
        let build = include_str!("../../../scripts/build-release.ps1");
        assert!(build.contains("& (Join-Path $PSScriptRoot 'get-conpty.ps1') -OutDir $stage"));
        assert!(build.contains("'--signExclude', '\\\\(conpty\\.dll|OpenConsole\\.exe)$'"));
        assert!(build.contains("'conpty.dll', 'OpenConsole.exe', 'conpty-LICENSE.txt') {"));
        let release = include_str!("../../../.github/workflows/release.yml");
        assert!(release.contains("foreach ($name in 'conpty.dll', 'OpenConsole.exe') {"));
        assert!(release.contains("$host_file = Join-Path $terminal.DirectoryName $name"));
        assert!(release.contains(
            "if ($who -ne 'Microsoft Corporation') { throw \"$name is signed by '$who', expected 'Microsoft Corporation'.\" }"
        ));
        // Our own signing helper is never given one of the two.
        for line in build.lines().filter(|l| l.contains("sign-files.ps1")) {
            assert!(!line.contains("conpty") && !line.contains("OpenConsole"));
        }
    }

    /// CI and the release job run the test that needs the two files.
    #[test]
    fn every_workflow_that_tests_gets_the_console_host_first() {
        for (name, text) in [
            ("ci.yml", include_str!("../../../.github/workflows/ci.yml")),
            (
                "release.yml",
                include_str!("../../../.github/workflows/release.yml"),
            ),
        ] {
            let got = text
                .find("\"LABS_CONPTY_DIR=$env:RUNNER_TEMP\\conpty\" | Out-File $env:GITHUB_ENV -Append")
                .unwrap_or_else(|| panic!("{name} sets LABS_CONPTY_DIR"));
            let tested = text.find("run: cargo test").expect("a test step");
            assert!(got < tested, "{name}");
        }
    }

    /// Nothing beside this test program: the console runs on Windows's own
    /// host. The case with the two files is in dll.rs, which can start this
    /// program from a folder of its own.
    #[cfg(windows)]
    #[test]
    fn no_child_has_a_name_that_no_program_has() {
        assert!(super::windows::children_named("labs-no-such-program.exe").is_empty());
    }
}
