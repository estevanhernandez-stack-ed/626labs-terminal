//! The built DLL, loaded from another program as Windows' host loads it.
//!
//! The unit tests run inside the test program, where "this module" is the
//! program itself. Only a real load shows that the DLL finds `terminal.exe`
//! beside the DLL, not beside the program that loaded it, and that the two
//! entry points have the names the host looks for.
#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows::core::{s, Interface, GUID, HRESULT, HSTRING};
use windows::Win32::Foundation::{FreeLibrary, E_NOTIMPL, S_OK};
use windows::Win32::System::Com::{CoTaskMemFree, IClassFactory};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{IExplorerCommand, ECS_ENABLED, ECS_HIDDEN};

/// The ids the package's manifest names: the command for a folder, and the
/// command for a Markdown file. Written out here, so a change to an id in
/// the DLL alone fails this test.
const CLSIDS: [GUID; 2] = [
    GUID::from_u128(0x49dc7eb6_1457_487b_a5e3_14715d455b89),
    GUID::from_u128(0x88ddc919_7158_4254_b3c1_e8975ea7c7de),
];

type GetClassObject =
    unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type CanUnloadNow = unsafe extern "system" fn() -> HRESULT;

/// Every `shellext.dll` under `folder`, with the time it was written.
fn dlls_under(folder: &Path, found: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // Large, and never holds the DLL.
            if entry.file_name() != "incremental" && entry.file_name() != ".fingerprint" {
                dlls_under(&path, found);
            }
        } else if entry.file_name() == "shellext.dll" {
            if let Ok(written) = entry.metadata().and_then(|m| m.modified()) {
                found.push((written, path));
            }
        }
    }
}

/// The DLL that this test run built. Cargo builds it with the library, just
/// before the tests, but where it puts the file differs between cargo
/// versions. So: the newest `shellext.dll` under this profile's folder of
/// the target folder.
fn built_dll() -> PathBuf {
    // Cargo gives integration tests `<target>/tmp`.
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    let test_program = std::env::current_exe().unwrap();
    let profile = test_program
        .strip_prefix(target)
        .ok()
        .and_then(|rest| rest.components().next())
        .map(|first| target.join(first))
        .unwrap_or_else(|| target.to_path_buf());
    let mut found = Vec::new();
    dlls_under(&profile, &mut found);
    found.sort();
    let newest = found.pop();
    newest
        .map(|(_, path)| path)
        .unwrap_or_else(|| panic!("no shellext.dll under {profile:?}"))
}

#[test]
fn the_loaded_dll_uses_the_terminal_beside_itself() {
    let built = built_dll();
    assert!(built.is_file(), "the DLL is not built: {built:?}");

    // A folder of its own, with a stand-in for the Terminal. Nothing in this
    // test starts it: Invoke is never called.
    let folder = std::env::temp_dir().join(format!("shellext loaded {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let dll = folder.join("shellext.dll");
    let terminal = folder.join("terminal.exe");
    std::fs::copy(&built, &dll).unwrap();
    std::fs::write(&terminal, b"not a program").unwrap();
    let terminal_full = terminal.canonicalize().unwrap();

    // SAFETY: the two entry points have these signatures, and every object
    // is released before the DLL is freed.
    unsafe {
        let module = LoadLibraryW(&HSTRING::from(dll.as_os_str())).unwrap();
        let get: GetClassObject =
            std::mem::transmute(GetProcAddress(module, s!("DllGetClassObject")).unwrap());
        let can_unload: CanUnloadNow =
            std::mem::transmute(GetProcAddress(module, s!("DllCanUnloadNow")).unwrap());

        for clsid in &CLSIDS {
            std::fs::write(&terminal, b"not a program").unwrap();
            let mut out = std::ptr::null_mut();
            assert_eq!(get(clsid, &IClassFactory::IID, &mut out), S_OK);
            let factory = IClassFactory::from_raw(out);
            let command: IExplorerCommand = factory.CreateInstance(None).unwrap();
            assert_eq!(command.GetCanonicalName().unwrap(), *clsid);

            let icon = command.GetIcon(None).unwrap();
            let icon_path = PathBuf::from(icon.to_string().unwrap());
            CoTaskMemFree(Some(icon.0 as *const c_void));
            assert_eq!(
                icon_path.canonicalize().unwrap(),
                terminal_full,
                "the icon is the Terminal beside the DLL"
            );
            assert_eq!(command.GetState(None, false).unwrap(), ECS_ENABLED.0 as u32);

            // Without the Terminal the entry hides.
            std::fs::remove_file(&terminal).unwrap();
            assert_eq!(command.GetState(None, false).unwrap(), ECS_HIDDEN.0 as u32);
            assert_eq!(command.GetIcon(None).unwrap_err().code(), E_NOTIMPL);

            drop(command);
            drop(factory);
            assert_eq!(can_unload(), S_OK, "nothing holds the DLL any more");
        }
        FreeLibrary(module).unwrap();
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
