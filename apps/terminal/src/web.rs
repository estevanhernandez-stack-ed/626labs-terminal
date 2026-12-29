//! A web address from a file in the panel, opened in the default browser.
//!
//! A file never opens a page by itself. The person does two things: a click
//! on the link, then "Open" in the panel's confirm, which shows the host
//! and the whole address. [`check`] is the first step and has no effect;
//! [`open`] is the second.
//!
//! The rule for an address is `mdrender::web_target`: `http` or `https`,
//! a host, no login, no space, control character or backslash. That
//! function also writes the address out again in one plain form. Here the
//! text from the window must BE that form, letter for letter, so the
//! address in the confirm is the address that opens. Any other text is
//! refused: nothing is corrected on the way to the browser.
//!
//! The start is `ShellExecuteW` with the verb `open` and the address as
//! the one thing to open: Windows gives it to the program that holds
//! `http` or `https`. No command line is built here, and no other kind of
//! text can reach that call.
//!
//! On macOS the start is `/usr/bin/open` with the address as its one
//! argument. No shell is between, and an address starts with `http://` or
//! `https://`, so it is never read as an option.

use serde::Serialize;

/// One sentence for an address that is refused.
pub const REFUSED: &str = "This address does not open from here.";
/// One sentence for a start that the system refused.
pub const NOT_STARTED: &str = "The browser did not start.";

/// What the confirm shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Web {
    /// The whole address: what `open` takes.
    pub address: String,
    /// The host, for the line in bold.
    pub host: String,
}

/// The address, when it is a web address in its plain form.
pub fn check(address: &str) -> Option<Web> {
    let web = mdrender::web_target(address)?;
    // The plain form holds none of these (the parser writes them as %xx).
    // Held here too, since the text goes to the shell as it is.
    if web
        .address
        .chars()
        .any(|c| matches!(c, '"' | '<' | '>' | '`') || !c.is_ascii_graphic())
    {
        return None;
    }
    (web.address == address).then_some(Web {
        address: web.address,
        host: web.host,
    })
}

/// The address as Windows takes it: UTF-16 with a zero at the end.
fn wide(address: &str) -> Vec<u16> {
    address.encode_utf16().chain(Some(0)).collect()
}

/// Opens the address in the default browser.
pub fn open(address: &str) -> Result<(), &'static str> {
    open_with(address, start)
}

/// `open`, with the start as a parameter: a test gives a stand-in, so no
/// test reaches Windows, also when a rule here is broken.
fn open_with(
    address: &str,
    start: impl FnOnce(&[u16]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let web = check(address).ok_or(REFUSED)?;
    start(&wide(&web.address))
}

#[cfg(windows)]
fn start(address: &[u16]) -> Result<(), &'static str> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let verb = wide("open");
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            address.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success as a value above 32.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(NOT_STARTED)
    }
}

/// The program that opens an address on macOS and its arguments, from the
/// checked address as [`open_with`] gives it. No shell reads either.
#[cfg(target_os = "macos")]
fn opener(address: &[u16]) -> Option<(&'static str, [String; 1])> {
    let text = address.strip_suffix(&[0])?;
    Some(("/usr/bin/open", [String::from_utf16(text).ok()?]))
}

#[cfg(not(windows))]
fn start(address: &[u16]) -> Result<(), &'static str> {
    #[cfg(target_os = "macos")]
    {
        let (program, arguments) = opener(address).ok_or(NOT_STARTED)?;
        match std::process::Command::new(program)
            .args(arguments)
            .stdin(std::process::Stdio::null())
            .status()
        {
            Ok(status) if status.success() => Ok(()),
            _ => Err(NOT_STARTED),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = address;
        Err(NOT_STARTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No test calls `open`: it would start a program on the machine of
    // whoever runs the tests. `open_with` takes a stand-in for the start.

    /// Runs `open_with`; says what the stand-in was given, if anything.
    fn tried(address: &str) -> (Result<(), &'static str>, Option<Vec<u16>>) {
        let mut given = None;
        let result = open_with(address, |w| {
            given = Some(w.to_vec());
            Ok(())
        });
        (result, given)
    }

    #[test]
    fn the_plain_form_passes_and_gives_the_host() {
        for (address, host) in [
            ("https://example.com/", "example.com"),
            ("http://example.com/a?b=c&d=e#f", "example.com"),
            ("http://localhost:3000/", "localhost"),
            ("https://xn--exmple-cua.com/caf%C3%A9", "xn--exmple-cua.com"),
            ("https://example.com/a%20b/'x'", "example.com"),
        ] {
            let web = check(address).unwrap_or_else(|| panic!("{address}"));
            assert_eq!(web.address, address);
            assert_eq!(web.host, host);
        }
    }

    /// A sign-in address as a program prints it: a long query with
    /// percent codes, plus signs and a second address inside it.
    #[test]
    fn a_sign_in_address_with_a_long_query_passes_as_it_is() {
        let address = "https://example.com/oauth/authorize?code=true&client_id=0a1b2c3d-0000-4000-8000-000000000000&response_type=code&redirect_uri=https%3A%2F%2Fexample.org%2Foauth%2Fcode%2Fcallback&scope=org%3Acreate+user%3Aprofile+user%3Ainference&code_challenge=AbC-dEf_123&code_challenge_method=S256&state=xYz-789_Q";
        let web = check(address).expect("plain form");
        assert_eq!(web.address, address);
        assert_eq!(web.host, "example.com");
    }

    #[test]
    fn a_text_that_is_not_the_plain_form_is_refused_and_not_corrected() {
        for address in [
            // A web address, but not as the parser writes it out.
            "https://example.com",
            "HTTPS://EXAMPLE.COM/",
            "https://example.com:443/",
            " https://example.com/",
            "https://example.com/ ",
            "https://ex\u{e4}mple.com/",
            "https://example.com/caf\u{e9}",
            "https://example.com/a/../b",
            "https://@example.com/",
            // Not a web address at all.
            "",
            "example.com",
            "https://user:pass@example.com/",
            "https://example.com@evil.example/",
            "ftp://example.com/",
            "file:///C:/Windows/System32/calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "calc.exe",
            "cmd /c calc",
            "javascript:alert(1)",
            "ms-settings:display",
            "search-ms:query=x",
            "mailto:a@example.com",
            "\\\\server\\share\\x.exe",
            "https://example.com/\u{0}",
            "https://example.com/\" --flag",
            "https://example.com/ --flag",
        ] {
            assert_eq!(check(address), None, "{address:?}");
            // Nothing is started for it.
            assert_eq!(tried(address), (Err(REFUSED), None), "{address:?}");
        }
    }

    #[test]
    fn a_plain_address_is_started_as_it_is() {
        let address = "https://example.com/a?b=c";
        let (result, given) = tried(address);
        assert_eq!(result, Ok(()));
        assert_eq!(given, Some(wide(address)));
        // What Windows says about the start is what the window hears.
        assert_eq!(open_with(address, |_| Err(NOT_STARTED)), Err(NOT_STARTED));
    }

    #[test]
    fn what_goes_to_windows_is_the_address_and_a_zero() {
        let address = "https://example.com/a?b=c";
        let w = wide(address);
        assert_eq!(w.len(), address.len() + 1);
        assert_eq!(w.last(), Some(&0));
        assert_eq!(String::from_utf16(&w[..w.len() - 1]).unwrap(), address);
        // The plain form is ASCII with no quote, space or angle bracket:
        // one unit a letter, and nothing that ends an argument early.
        for address in [
            "https://example.com/a\"c<d>e`f{g}",
            "https://example.com/?q=a\"c<d>e'f",
            "https://example.com/#a\"c<d>e`f",
            "https://ex\u{e4}mple.com/\u{1f600}",
        ] {
            let plain = mdrender::web_target(address).unwrap().address;
            let web = check(&plain).unwrap_or_else(|| panic!("{plain}"));
            assert!(
                web.address
                    .chars()
                    .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '`')),
                "{plain}"
            );
            assert!(wide(&web.address).iter().filter(|&&u| u == 0).count() == 1);
        }
    }

    // No test runs the program: this asks only what would be run.
    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_open_gets_the_address_as_its_one_argument() {
        for address in [
            "https://example.com/a?b=c&d=e",
            "https://example.com/a%20b",
            "https://example.com/a\"b",
            "http://example.com/'x'$(y);z|w",
        ] {
            // What the parser writes out: a space or a quote is `%xx` there.
            let plain = mdrender::web_target(address).unwrap().address;
            let mut given = None;
            open_with(&plain, |w| {
                given = opener(w);
                Ok(())
            })
            .unwrap();
            assert_eq!(given, Some(("/usr/bin/open", [plain.clone()])), "{address}");
            assert!(plain.starts_with("http"), "{plain}");
        }
        // Nothing that `open` would read as an option or a file passes.
        for address in [
            "-a",
            "-aCalculator",
            "--args",
            "-https://example.com/",
            "/Applications/Calculator.app",
            "file:///etc/hosts",
        ] {
            assert_eq!(tried(address), (Err(REFUSED), None), "{address}");
        }
        assert_eq!(opener(&[97, 98]), None, "no zero at the end");
    }

    #[test]
    fn the_browser_starts_in_one_place_from_a_checked_address() {
        let packed: String = include_str!("web.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap()
            .split_whitespace()
            .collect();
        assert!(packed
            .contains("pubfnopen(address:&str)->Result<(),&'staticstr>{open_with(address,start)}"));
        assert!(packed.contains(
            ")->Result<(),&'staticstr>{letweb=check(address).ok_or(REFUSED)?;start(&wide(&web.address))}"
        ));
        assert_eq!(packed.matches("fnstart(").count(), 2, "one for each system");
        assert_eq!(packed.matches("open_with(").count(), 2, "itself and `open`");
        assert!(packed.contains(
            "ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),address.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL,)"
        ));
        assert!(packed.contains("letverb=wide(\"open\");"));
        assert!(packed.contains("(web.address==address).then_some(Web{"));
        // No other file of the Terminal starts a program this way.
        for (name, text) in [
            ("main.rs", include_str!("main.rs")),
            ("doc.rs", include_str!("doc.rs")),
            ("pick.rs", include_str!("pick.rs")),
            ("mdv.rs", include_str!("mdv.rs")),
            ("paths.rs", include_str!("paths.rs")),
        ] {
            assert!(!text.contains("ShellExecute"), "{name}");
        }
    }
}
