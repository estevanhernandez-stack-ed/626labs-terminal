//! What macOS asks the Terminal to open: a folder or a Markdown file dropped
//! on the Dock icon, chosen with "Open With", or given to `open -a`. Each
//! comes as an address. This turns an address into a path, and a list of them
//! into what to open. Text only, with no disk access: the path then gets the
//! checks of `--dir` and `--md` (`folder.rs`, `doc.rs`).
//!
//! The address rules: the scheme is `file`, the host is empty or `localhost`
//! (any other host is a network path), there is no query and no fragment, and
//! the percent escapes are decoded once, to UTF-8 with no control character.
//!
//! macOS alone sends these, and the tests run on every platform.

use crate::{doc, folder};

/// The most addresses of one event that are opened.
pub const MAX_OPENS: usize = 8;

const NOT_A_FILE: &str = "That address is not a file on this Mac.";

/// One thing to do for an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// A tab in this folder.
    Folder(String),
    /// A tab in the file's folder, with the file in the panel.
    Markdown { folder: String, file: String },
    /// An address that is not taken, with the words for the person.
    Refused(&'static str),
    /// How many addresses over the limit were left out.
    Dropped(usize),
}

/// The two hex digits after a `%`, as one byte.
fn escaped(rest: &[u8]) -> Option<u8> {
    let digit = |b: &u8| char::from(*b).to_digit(16);
    let value = digit(rest.first()?)? * 16 + digit(rest.get(1)?)?;
    u8::try_from(value).ok()
}

/// The escapes of an address's path, decoded once. A `%` with no two hex
/// digits after it stays as it is. An escaped `/` becomes a separator, as
/// `Url::to_file_path` reads it, and the path checks then see it as one.
fn decode(path: &str) -> Result<String, std::string::FromUtf8Error> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], escaped(&bytes[i + 1..])) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
}

/// The path that one address names, or why it is not taken.
pub fn path_of(address: &str) -> Result<String, &'static str> {
    let control = folder::Refusal::ControlCharacters.message();
    // Before the parse, which drops tabs and line ends without a word.
    if address.chars().any(char::is_control) {
        return Err(control);
    }
    let url = tauri::Url::parse(address).map_err(|_| NOT_A_FILE)?;
    if url.scheme() != "file" {
        return Err(NOT_A_FILE);
    }
    if url
        .host_str()
        .is_some_and(|h| !h.is_empty() && !h.eq_ignore_ascii_case("localhost"))
    {
        return Err(folder::Refusal::NetworkPath.message());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(NOT_A_FILE);
    }
    let mut path = decode(url.path()).map_err(|_| NOT_A_FILE)?;
    if path.chars().any(char::is_control) {
        return Err(control);
    }
    // The address of a folder ends in a slash.
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    Ok(path)
}

/// What one path leads to: the name alone says whether it is a file for the
/// panel. Anything else is taken for a folder, and the folder check refuses
/// what is none.
fn open_of(path: String) -> Open {
    if doc::kind_of(&path).is_none() {
        return Open::Folder(path);
    }
    let folder = match path.rsplit_once('/') {
        Some(("", _)) | None => "/".to_owned(),
        Some((folder, _)) => folder.to_owned(),
    };
    Open::Markdown { folder, file: path }
}

/// What the addresses of one event lead to, in their order. The first
/// `MAX_OPENS` are read; one entry at the end counts the rest.
pub fn plan<S: AsRef<str>>(addresses: &[S]) -> Vec<Open> {
    let mut opens: Vec<Open> = addresses
        .iter()
        .take(MAX_OPENS)
        .map(|a| path_of(a.as_ref()).map_or_else(Open::Refused, open_of))
        .collect();
    let dropped = addresses.len().saturating_sub(MAX_OPENS);
    if dropped > 0 {
        opens.push(Open::Dropped(dropped));
    }
    opens
}

/// The notice for what was over the limit.
pub fn dropped_message(count: usize) -> String {
    let items = if count == 1 {
        "1 item was"
    } else {
        &format!("{count} items were")
    };
    format!("{items} not opened. At most {MAX_OPENS} open at once.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_address_becomes_its_path() {
        for (address, path) in [
            ("file:///Users/someone/app", "/Users/someone/app"),
            ("file:///Users/someone/app/", "/Users/someone/app"),
            (
                "file:///Users/someone/My%20Notes/a%20plan.md",
                "/Users/someone/My Notes/a plan.md",
            ),
            (
                "file:///Users/someone/Caf%C3%A9",
                "/Users/someone/Caf\u{e9}",
            ),
            (
                "file:///Users/someone/Caf\u{e9}",
                "/Users/someone/Caf\u{e9}",
            ),
            ("file://localhost/Users/someone", "/Users/someone"),
            ("file://LocalHost/Users/someone", "/Users/someone"),
            ("file:///", "/"),
            // Decoded once: the escape of a percent sign stays one.
            ("file:///a/100%2541", "/a/100%41"),
            ("file:///a/50%", "/a/50%"),
            // An escaped slash is a separator, as `to_file_path` reads it.
            ("file:///a/b%2Fc", "/a/b/c"),
        ] {
            assert_eq!(path_of(address), Ok(path.to_owned()), "{address}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_escaped_slash_is_read_as_the_url_crate_reads_it() {
        let url = tauri::Url::parse("file:///a/b%2Fc%2F..%2Fd").unwrap();
        let theirs = url.to_file_path().unwrap();
        assert_eq!(
            path_of(url.as_str()),
            Ok(theirs.to_str().unwrap().to_owned())
        );
        // The `..` it makes is refused by the folder rules.
        assert_eq!(
            folder::check_folder_text("/a/b/c/../d"),
            Err(folder::Refusal::ParentReference)
        );
    }

    #[test]
    fn every_other_address_is_refused() {
        let network = "Network folders are not allowed.";
        let control = "The folder path has control characters.";
        for (address, why) in [
            ("file://server/share/x", network),
            ("file://127.0.0.1/x", network),
            ("file://localhost.example.com/x", network),
            ("http://example.com/a.md", NOT_A_FILE),
            ("https://example.com/", NOT_A_FILE),
            ("ftp://example.com/a", NOT_A_FILE),
            ("smb://server/share", NOT_A_FILE),
            ("data:text/plain,a", NOT_A_FILE),
            ("x-terminal:///a", NOT_A_FILE),
            ("file:///a?x=1", NOT_A_FILE),
            ("file:///a?", NOT_A_FILE),
            ("file:///a#part", NOT_A_FILE),
            ("file:///a/%00b", control),
            ("file:///a/%0Ab", control),
            ("file:///a/\nb", control),
            ("file:///a/%FF", NOT_A_FILE),
            ("/Users/someone/app", NOT_A_FILE),
            ("not an address", NOT_A_FILE),
            ("", NOT_A_FILE),
        ] {
            assert_eq!(path_of(address), Err(why), "{address:?}");
        }
    }

    #[test]
    fn a_folder_and_each_markdown_type_are_told_apart() {
        assert_eq!(
            plan(&["file:///a/app", "file:///a/app/Plan.MD", "file:///x.mmd"]),
            vec![
                Open::Folder("/a/app".to_owned()),
                Open::Markdown {
                    folder: "/a/app".to_owned(),
                    file: "/a/app/Plan.MD".to_owned(),
                },
                Open::Markdown {
                    folder: "/".to_owned(),
                    file: "/x.mmd".to_owned(),
                },
            ]
        );
        assert_eq!(
            plan(&["file:///a/b.markdown", "file:///a/notes.txt"]),
            vec![
                Open::Markdown {
                    folder: "/a".to_owned(),
                    file: "/a/b.markdown".to_owned(),
                },
                // The folder check refuses it: its folder is not opened.
                Open::Folder("/a/notes.txt".to_owned()),
            ]
        );
    }

    #[test]
    fn eight_of_ten_are_opened_and_the_rest_are_counted() {
        let list: Vec<String> = (0..10)
            .map(|i| match i % 2 {
                0 => format!("file:///a/{i}"),
                _ => format!("file:///a/{i}.md"),
            })
            .collect();
        let opens = plan(&list);
        assert_eq!(opens.len(), 9);
        assert_eq!(opens[0], Open::Folder("/a/0".to_owned()));
        assert!(matches!(opens[7], Open::Markdown { .. }));
        assert_eq!(opens[8], Open::Dropped(2));
        assert_eq!(plan(&list[..8]).len(), 8);
        assert_eq!(
            dropped_message(2),
            "2 items were not opened. At most 8 open at once."
        );
        assert_eq!(
            dropped_message(1),
            "1 item was not opened. At most 8 open at once."
        );
    }

    #[test]
    fn no_address_leads_to_nothing() {
        assert!(plan::<&str>(&[]).is_empty());
    }
}
