//! The Explorer command behind "Open in 626 Terminal" on the Windows 11 menu.
//!
//! The Windows 11 right-click menu does not read registry entries. It shows a
//! command only from an `IExplorerCommand` class that a package names. This
//! DLL is that class. The Agent's package names it for a folder and for the
//! background of an open folder.
//!
//! It does one thing: start `terminal.exe --dir <folder>`, with the
//! `terminal.exe` that sits beside this DLL. The folder comes from Explorer
//! and goes on as one argument. This DLL never opens, lists or reads it: the
//! Terminal checks the folder as it checks every `--dir` (no network or
//! device path), and shows its own message for one it refuses.
//!
//! Windows loads the DLL in a host process of its own (`DllHost.exe`), never
//! in Explorer, and that host ends some seconds after the menu closes.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The words in the menu. The same words as the classic entry.
pub const MENU_TEXT: &str = "Open in 626 Terminal";
/// The class id. The package's manifest names the same id.
pub const CLASS_ID: u128 = 0x49dc7eb6_1457_487b_a5e3_14715d455b89;
/// The program this command starts, beside this DLL.
pub const TERMINAL_EXE: &str = "terminal.exe";

/// The class id as the manifest writes it: `8-4-4-4-12`, lower case.
pub fn class_id_text() -> String {
    let hex = format!("{CLASS_ID:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Where `terminal.exe` must be for the DLL at `module`: the same folder.
/// `None` when `module` is not a full path, so a search path is never used.
pub fn terminal_beside(module: &Path) -> Option<PathBuf> {
    if !module.is_absolute() {
        return None;
    }
    Some(module.parent()?.join(TERMINAL_EXE))
}

/// The command for a folder from Explorer: `<terminal> --dir <folder>`, the
/// folder as one argument, never as part of a command line in text. `None`
/// for no folder, or for one with a control character (a NUL would cut the
/// argument short). Every other check is the Terminal's.
pub fn launch(terminal: &Path, folder: &str) -> Option<Command> {
    if folder.is_empty() || folder.chars().any(char::is_control) {
        return None;
    }
    let mut command = Command::new(terminal);
    command.arg("--dir").arg(folder);
    Some(command)
}

/// The folder to open. The item Explorer passed wins: for a click on a
/// folder, the window's own folder is the parent, not the folder clicked.
/// The window's folder is asked for only when there is no item.
pub fn chosen_folder(
    from_items: Option<String>,
    from_window: impl FnOnce() -> Option<String>,
) -> Option<String> {
    from_items.or_else(from_window)
}

#[cfg(windows)]
mod com {
    use std::cell::RefCell;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows::core::{implement, Error, Interface, Ref, Result, BOOL, GUID, HRESULT, HSTRING};
    use windows::core::{IUnknown, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER, HMODULE,
        S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl, IServiceProvider,
    };
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
    use windows::Win32::UI::Shell::{
        IEnumExplorerCommand, IExplorerCommand, IExplorerCommand_Impl, IFolderView, IShellBrowser,
        IShellItem, IShellItemArray, SHStrDupW, SID_STopLevelBrowser, ECF_DEFAULT, ECS_ENABLED,
        ECS_HIDDEN, SIGDN_FILESYSPATH,
    };

    pub(crate) const CLSID: GUID = GUID::from_u128(super::CLASS_ID);

    /// Command objects alive plus server locks. The host may unload the DLL
    /// only at zero.
    static IN_USE: AtomicUsize = AtomicUsize::new(0);

    /// The full path of this DLL (in a test, of the test program).
    fn module_path() -> Option<PathBuf> {
        // Any address inside this module finds it.
        static ANCHOR: u8 = 0;
        let mut module = HMODULE::default();
        // SAFETY: ANCHOR lives in this module for the whole run, and with
        // these flags the name argument is read only as an address.
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR(std::ptr::addr_of!(ANCHOR).cast()),
                &mut module,
            )
            .ok()?;
        }
        let mut name = vec![0u16; 32_768];
        // SAFETY: `module` is this loaded module and `name` is a live buffer.
        let len = unsafe { GetModuleFileNameW(Some(module), &mut name) } as usize;
        if len == 0 || len >= name.len() {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&name[..len])))
    }

    /// `terminal.exe` beside this DLL, when it is there.
    fn terminal() -> Option<PathBuf> {
        super::terminal_beside(&module_path()?).filter(|p| p.is_file())
    }

    /// The file-system path of a shell item. `None` for an item with none,
    /// such as This PC.
    pub(crate) fn path_of(item: &IShellItem) -> Option<String> {
        // SAFETY: the name comes back in memory that we own and free here.
        unsafe {
            let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const c_void));
            text
        }
    }

    /// The folder Explorer selected: the first item. For a click on a
    /// folder's background, Explorer passes that folder as the one item.
    pub(crate) fn folder_of_items(items: Option<&IShellItemArray>) -> Option<String> {
        let items = items?;
        // SAFETY: plain calls on a live interface.
        unsafe {
            if items.GetCount().ok()? == 0 {
                return None;
            }
            path_of(&items.GetItemAt(0).ok()?)
        }
    }

    /// The folder open in the window that owns the menu. Used only when
    /// Explorer passed no item.
    fn folder_of_site(site: &IUnknown) -> Result<String> {
        // SAFETY: plain calls on live interfaces.
        unsafe {
            let provider: IServiceProvider = site.cast()?;
            let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
            let view: IFolderView = browser.QueryActiveShellView()?.cast()?;
            let folder: IShellItem = view.GetFolder()?;
            path_of(&folder).ok_or_else(|| Error::from(E_FAIL))
        }
    }

    /// Shown with a Terminal to start, hidden without one.
    fn state_with(terminal: bool) -> u32 {
        let state = if terminal { ECS_ENABLED } else { ECS_HIDDEN };
        state.0 as u32
    }

    fn text_for_explorer(text: &str) -> Result<PWSTR> {
        // SAFETY: SHStrDupW copies the text into memory that Explorer frees.
        unsafe { SHStrDupW(&HSTRING::from(text)) }
    }

    /// One "Open in 626 Terminal" command. The host makes one per menu and
    /// calls it on one thread (the manifest says STA), so the site needs no
    /// lock.
    #[implement(IExplorerCommand, IObjectWithSite)]
    struct OpenTerminal {
        site: RefCell<Option<IUnknown>>,
    }

    impl OpenTerminal {
        fn new() -> Self {
            IN_USE.fetch_add(1, Ordering::SeqCst);
            OpenTerminal {
                site: RefCell::new(None),
            }
        }
    }

    impl Drop for OpenTerminal {
        fn drop(&mut self) {
            IN_USE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl IExplorerCommand_Impl for OpenTerminal_Impl {
        fn GetTitle(&self, _items: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
            text_for_explorer(super::MENU_TEXT)
        }

        fn GetIcon(&self, _items: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
            match terminal().as_deref().and_then(|p| p.to_str()) {
                Some(path) => text_for_explorer(path),
                None => Err(E_NOTIMPL.into()),
            }
        }

        fn GetToolTip(&self, _items: Ref<'_, IShellItemArray>) -> Result<PWSTR> {
            Err(E_NOTIMPL.into())
        }

        fn GetCanonicalName(&self) -> Result<GUID> {
            Ok(CLSID)
        }

        /// No entry without a Terminal to start, so the menu never points at
        /// nothing.
        fn GetState(&self, _items: Ref<'_, IShellItemArray>, _slow: BOOL) -> Result<u32> {
            Ok(state_with(terminal().is_some()))
        }

        fn Invoke(&self, items: Ref<'_, IShellItemArray>, _ctx: Ref<'_, IBindCtx>) -> Result<()> {
            // Take the site out first: the calls below can run a message
            // loop, and Explorer may set the site again meanwhile.
            let site = self.site.borrow().clone();
            let folder = super::chosen_folder(folder_of_items(items.as_ref()), || {
                site.and_then(|s| folder_of_site(&s).ok())
            });
            if let (Some(folder), Some(terminal)) = (folder, terminal()) {
                if let Some(mut command) = super::launch(&terminal, &folder) {
                    // Nothing to tell Explorer when the start fails.
                    let _ = command.spawn();
                }
            }
            Ok(())
        }

        fn GetFlags(&self) -> Result<u32> {
            Ok(ECF_DEFAULT.0 as u32)
        }

        fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
            Err(E_NOTIMPL.into())
        }
    }

    impl IObjectWithSite_Impl for OpenTerminal_Impl {
        fn SetSite(&self, site: Ref<'_, IUnknown>) -> Result<()> {
            let old = self.site.replace(site.cloned());
            // Released after the borrow ends.
            drop(old);
            Ok(())
        }

        fn GetSite(&self, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
            if iid.is_null() || out.is_null() {
                return Err(E_POINTER.into());
            }
            let site = self.site.borrow().clone();
            // SAFETY: both pointers were checked, and the caller owns them.
            unsafe {
                *out = std::ptr::null_mut();
                match site {
                    Some(site) => site.query(iid, out).ok(),
                    None => Err(E_FAIL.into()),
                }
            }
        }
    }

    #[implement(IClassFactory)]
    struct Factory;

    impl IClassFactory_Impl for Factory_Impl {
        fn CreateInstance(
            &self,
            outer: Ref<'_, IUnknown>,
            iid: *const GUID,
            out: *mut *mut c_void,
        ) -> Result<()> {
            if iid.is_null() || out.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: both pointers were checked, and the caller owns them.
            unsafe {
                *out = std::ptr::null_mut();
                if outer.is_some() {
                    return Err(CLASS_E_NOAGGREGATION.into());
                }
                let command: IUnknown = OpenTerminal::new().into();
                command.query(iid, out).ok()
            }
        }

        fn LockServer(&self, lock: BOOL) -> Result<()> {
            if lock.as_bool() {
                IN_USE.fetch_add(1, Ordering::SeqCst);
            } else {
                IN_USE.fetch_sub(1, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    /// The host asks for the class factory here.
    ///
    /// # Safety
    /// COM calls this with pointers that are valid or null.
    #[no_mangle]
    #[allow(non_snake_case)]
    pub unsafe extern "system" fn DllGetClassObject(
        clsid: *const GUID,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if clsid.is_null() || iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        *out = std::ptr::null_mut();
        if *clsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(iid, out)
    }

    /// The host asks whether it may unload the DLL.
    #[no_mangle]
    #[allow(non_snake_case)]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        if IN_USE.load(Ordering::SeqCst) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
        };

        fn factory() -> IClassFactory {
            let mut out = std::ptr::null_mut();
            // SAFETY: valid pointers, and `out` takes one reference.
            unsafe {
                let hr = DllGetClassObject(&CLSID, &IClassFactory::IID, &mut out);
                assert_eq!(hr, S_OK);
                IClassFactory::from_raw(out)
            }
        }

        fn taken(text: PWSTR) -> String {
            // SAFETY: the text is ours to read and free.
            unsafe {
                let s = text.to_string().unwrap();
                CoTaskMemFree(Some(text.0 as *const c_void));
                s
            }
        }

        // One test for everything that makes a command object: the count of
        // live objects is one number for the whole DLL.
        #[test]
        fn the_class_makes_a_command_that_explorer_can_use() {
            assert_eq!(DllCanUnloadNow(), S_OK);
            let factory = factory();
            // SAFETY: plain COM calls on objects made here.
            unsafe {
                let command: IExplorerCommand = factory.CreateInstance(None).unwrap();
                assert_eq!(DllCanUnloadNow(), S_FALSE, "a live command holds the DLL");

                assert_eq!(
                    taken(command.GetTitle(None).unwrap()),
                    super::super::MENU_TEXT
                );
                assert_eq!(command.GetCanonicalName().unwrap(), CLSID);
                assert_eq!(command.GetFlags().unwrap(), ECF_DEFAULT.0 as u32);
                assert_eq!(command.GetToolTip(None).unwrap_err().code(), E_NOTIMPL);
                assert_eq!(command.EnumSubCommands().unwrap_err().code(), E_NOTIMPL);
                // A build of the whole workspace can put terminal.exe beside
                // the test program, so the state and the icon follow it.
                let beside = terminal();
                assert_eq!(
                    command.GetState(None, false).unwrap(),
                    state_with(beside.is_some())
                );
                match &beside {
                    Some(path) => assert_eq!(
                        taken(command.GetIcon(None).unwrap()),
                        path.to_str().unwrap()
                    ),
                    None => assert_eq!(command.GetIcon(None).unwrap_err().code(), E_NOTIMPL),
                }
                // No folder: nothing starts, and Explorer gets no error.
                command.Invoke(None, None).unwrap();

                let with_site: IObjectWithSite = command.cast().unwrap();
                assert_eq!(
                    with_site.GetSite::<IUnknown>().unwrap_err().code(),
                    E_FAIL,
                    "no site at the start"
                );
                with_site.SetSite(&factory).unwrap();
                let site: IClassFactory = with_site.GetSite().unwrap();
                assert_eq!(site, factory);
                with_site.SetSite(None).unwrap();
                assert_eq!(with_site.GetSite::<IUnknown>().unwrap_err().code(), E_FAIL);

                drop(with_site);
                drop(command);
                assert_eq!(DllCanUnloadNow(), S_OK, "the last release frees the DLL");

                factory.LockServer(true).unwrap();
                assert_eq!(DllCanUnloadNow(), S_FALSE, "a lock holds the DLL");
                factory.LockServer(false).unwrap();
                assert_eq!(DllCanUnloadNow(), S_OK);

                let refused = factory.CreateInstance::<_, IUnknown>(&factory);
                assert_eq!(refused.unwrap_err().code(), CLASS_E_NOAGGREGATION);
                assert_eq!(DllCanUnloadNow(), S_OK, "a refused object leaves no count");
            }
        }

        #[test]
        fn the_entry_hides_without_a_terminal() {
            assert_eq!(state_with(true), ECS_ENABLED.0 as u32);
            assert_eq!(state_with(false), ECS_HIDDEN.0 as u32);
            assert_ne!(state_with(true), state_with(false));
        }

        #[test]
        fn another_class_id_gets_no_factory() {
            let other = GUID::from_u128(super::super::CLASS_ID ^ 1);
            let mut out = std::ptr::dangling_mut::<c_void>();
            // SAFETY: valid pointers.
            let hr = unsafe { DllGetClassObject(&other, &IClassFactory::IID, &mut out) };
            assert_eq!(hr, CLASS_E_CLASSNOTAVAILABLE);
            assert!(out.is_null());
        }

        #[test]
        fn a_null_pointer_is_refused() {
            let mut out = std::ptr::null_mut();
            // SAFETY: the function checks for null before any use.
            unsafe {
                assert_eq!(
                    DllGetClassObject(std::ptr::null(), &IClassFactory::IID, &mut out),
                    E_POINTER
                );
                assert_eq!(
                    DllGetClassObject(&CLSID, std::ptr::null(), &mut out),
                    E_POINTER
                );
                assert_eq!(
                    DllGetClassObject(&CLSID, &IClassFactory::IID, std::ptr::null_mut()),
                    E_POINTER
                );
            }
        }

        #[test]
        fn the_folder_is_the_first_item_explorer_passes() {
            let folder = std::env::temp_dir().join(format!("shellext test {}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let folder = folder.canonicalize().unwrap();
            // Explorer's form: no `\\?\` prefix.
            let text = folder
                .to_str()
                .unwrap()
                .trim_start_matches(r"\\?\")
                .to_owned();
            // SAFETY: plain COM calls on objects made here.
            let found = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let item: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(text.as_str()), None).unwrap();
                let items: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item).unwrap();
                folder_of_items(Some(&items))
            };
            std::fs::remove_dir(&folder).unwrap();
            assert_eq!(found.as_deref(), Some(text.as_str()));
            assert_eq!(folder_of_items(None), None);
        }

        #[test]
        fn the_dll_finds_its_own_full_path() {
            // In a test the module is the test program.
            let module = module_path().unwrap();
            assert!(module.is_absolute());
            assert_eq!(module, std::env::current_exe().unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_class_id_text_is_the_manifest_form() {
        assert_eq!(class_id_text(), "49dc7eb6-1457-487b-a5e3-14715d455b89");
    }

    #[test]
    fn the_menu_words_are_the_classic_entrys_words() {
        assert_eq!(MENU_TEXT, "Open in 626 Terminal");
    }

    #[test]
    fn the_terminal_is_the_one_beside_the_dll() {
        let dll = Path::new(r"C:\Users\some one\AppData\Local\626Labs.Agent\current\shellext.dll");
        assert_eq!(
            terminal_beside(dll),
            Some(PathBuf::from(
                r"C:\Users\some one\AppData\Local\626Labs.Agent\current\terminal.exe"
            ))
        );
    }

    #[test]
    fn a_dll_path_that_is_not_full_finds_no_terminal() {
        for bad in ["shellext.dll", r"current\shellext.dll", ""] {
            assert_eq!(terminal_beside(Path::new(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn the_clicked_folder_wins_over_the_windows_folder() {
        let clicked = Some(r"C:\Projects\a repo".to_owned());
        let window = || Some(r"C:\Projects".to_owned());
        assert_eq!(chosen_folder(clicked.clone(), window), clicked);
        assert_eq!(
            chosen_folder(clicked.clone(), || panic!("the window is not asked")),
            clicked
        );
        assert_eq!(chosen_folder(None, window), Some(r"C:\Projects".to_owned()));
        assert_eq!(chosen_folder(None, || None), None);
    }

    #[test]
    fn the_folder_goes_on_as_one_argument() {
        let terminal = Path::new(r"C:\apps\terminal.exe");
        for folder in [
            r"C:\Users\some one\Projects\a repo",
            r"C:\",
            r"D:\a&b ; c | d",
            r#"C:\odd "name" %V"#,
            r"\\server\share\folder",
            "--dir",
        ] {
            let command = launch(terminal, folder).unwrap();
            assert_eq!(command.get_program(), terminal.as_os_str());
            let args: Vec<&OsStr> = command.get_args().collect();
            assert_eq!(
                args,
                [OsStr::new("--dir"), OsStr::new(folder)],
                "{folder:?}"
            );
        }
    }

    #[test]
    fn no_folder_or_a_control_character_starts_nothing() {
        let terminal = Path::new(r"C:\apps\terminal.exe");
        for bad in ["", "C:\\a\0b", "C:\\a\nb", "C:\\a\tb", "C:\\a\u{1b}b"] {
            assert!(launch(terminal, bad).is_none(), "{bad:?}");
        }
    }
}
