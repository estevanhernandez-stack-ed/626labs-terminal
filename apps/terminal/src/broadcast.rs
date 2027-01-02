//! Broadcast mode: the window as a surface that is safe to show on a live
//! stream. Text passes a mask before it is drawn, so a path, an address, an
//! id, a secret or an account name does not reach the screen.
//!
//! - `mask` is the pure function over one piece of text.
//! - `stream` is the filter over a tab's output, chunk by chunk.
//! - `file` is `broadcast.json`: the stored switch and the aliases.
//! - `cast` is the names of the Stage's roles, from the same file.
//! - `standby` is the person's Stand by for the Stage, from the same file.
//! - `theme` is the Stage's look for a show, from the same file.
//! - `pack` is the person's pictures for the Stage, in a folder beside it.
//! - `tally` is `stage\state.json`: what the tab in front does, on air.
//! - `stage_dir` is the `stage` folder, for the tally file and the stage hook.
//! - `replay` (tests only) measures what a full-screen program's repaint
//!   can get past the stream filter.
//! - [`pump`] (here) runs a tab's output through its filter before the
//!   `pty-output` emit, and fails closed.
//!
//! The mode is one switch for the whole window ([`Broadcast`]). Every tab's
//! reader reads it for each chunk, so a toggle applies to the next chunk in
//! every tab.

pub mod cast;
pub mod file;
pub mod mask;
pub mod pack;
// The measurement of the stream filter's gap: tests and a harness only.
#[cfg(test)]
mod replay;
pub mod stage_dir;
pub mod standby;
pub mod stream;
pub mod tally;
pub mod theme;

use mask::Aliases;
use serde::Serialize;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, RwLock};

/// What a tab shows in place of a chunk that the mask could not judge.
pub const MASK_LINE: &str = "\r\n[broadcast mode hid some output here]\r\n";

/// The state the window shows, and why a choice was not saved.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct View {
    pub on: bool,
    pub notice: Option<String>,
    /// The names that the person gave the Stage's roles.
    pub cast: cast::Cast,
    /// The names of the person's picture pack: no path and no bytes.
    pub pictures: Vec<String>,
    /// Stand by as the person set it for the Stage.
    pub standby: standby::Standby,
    /// The Stage's look as the person set it: checked colours and sizes.
    pub theme: theme::Look,
}

#[derive(Default)]
struct Inner {
    on: AtomicBool,
    aliases: RwLock<Arc<Aliases>>,
    cast: RwLock<cast::Cast>,
    /// The file has a `cast` that could not be used.
    cast_bad: AtomicBool,
    pictures: RwLock<Vec<String>>,
    standby: RwLock<standby::Standby>,
    /// The file has a `standby` that could not be used.
    standby_bad: AtomicBool,
    theme: RwLock<theme::Look>,
    /// The file has a `theme` that could not be used.
    theme_bad: AtomicBool,
}

/// The switch and the alias list, shared by the window and every reader.
#[derive(Clone, Default)]
pub struct Broadcast {
    inner: Arc<Inner>,
}

impl Broadcast {
    pub fn is_on(&self) -> bool {
        self.inner.on.load(Ordering::SeqCst)
    }

    pub fn set_on(&self, on: bool) {
        self.inner.on.store(on, Ordering::SeqCst);
    }

    pub fn aliases(&self) -> Arc<Aliases> {
        match self.inner.aliases.read() {
            Ok(a) => a.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    pub fn set_aliases(&self, aliases: Aliases) {
        let new = Arc::new(aliases);
        match self.inner.aliases.write() {
            Ok(mut a) => *a = new,
            Err(p) => *p.into_inner() = new,
        }
    }

    /// The names of the Stage's roles, as the file gave them at the last
    /// load or toggle.
    pub fn cast(&self) -> cast::Cast {
        match self.inner.cast.read() {
            Ok(c) => c.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    /// Takes the names of a file that was read. A `cast` of a wrong shape
    /// gives no name, and the next toggle to on says so.
    fn set_cast(&self, loaded: &file::Loaded) {
        let read = match loaded {
            file::Loaded::Good { fields, .. } => cast::read(fields),
            _ => Some(cast::Cast::default()),
        };
        self.inner.cast_bad.store(read.is_none(), Ordering::SeqCst);
        let new = read.unwrap_or_default();
        match self.inner.cast.write() {
            Ok(mut c) => *c = new,
            Err(p) => *p.into_inner() = new,
        }
    }

    /// Stand by as the file set it at the last load or toggle.
    pub fn standby(&self) -> standby::Standby {
        match self.inner.standby.read() {
            Ok(s) => s.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    /// Takes Stand by of a file that was read. A `standby` of a wrong shape
    /// sets nothing, and the next toggle to on says so.
    fn set_standby(&self, loaded: &file::Loaded) {
        let read = match loaded {
            file::Loaded::Good { fields, .. } => standby::read(fields),
            _ => Some(standby::Standby::default()),
        };
        self.inner
            .standby_bad
            .store(read.is_none(), Ordering::SeqCst);
        let new = read.unwrap_or_default();
        match self.inner.standby.write() {
            Ok(mut s) => *s = new,
            Err(p) => *p.into_inner() = new,
        }
    }

    /// The names of the picture pack, as the folder gave them at the last
    /// load or toggle.
    /// The Stage's look as the person set it (`theme.rs`).
    pub fn theme(&self) -> theme::Look {
        match self.inner.theme.read() {
            Ok(t) => t.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    /// Takes the look of a file that was read. A `theme` of a wrong shape,
    /// or one that is hard to read, sets nothing and is remembered, so the
    /// window can say so.
    fn set_theme(&self, loaded: &file::Loaded) {
        let read = match loaded {
            file::Loaded::Good { fields, .. } => theme::read(fields),
            _ => Some(theme::Look::default()),
        };
        self.inner.theme_bad.store(read.is_none(), Ordering::SeqCst);
        let new = read.unwrap_or_default();
        match self.inner.theme.write() {
            Ok(mut t) => *t = new,
            Err(p) => *p.into_inner() = new,
        }
    }

    pub fn pictures(&self) -> Vec<String> {
        match self.inner.pictures.read() {
            Ok(p) => p.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    /// Reads the names of the pack again. With no profile folder, none.
    fn set_pictures(&self, profile: Option<&Path>) {
        let new = profile.map(pack::list).unwrap_or_default();
        match self.inner.pictures.write() {
            Ok(mut p) => *p = new,
            Err(p) => *p.into_inner() = new,
        }
    }

    /// A picture of the pack for the Stage: on air only, and only for a
    /// name that the last list gave. The bytes are checked (`pack::read`).
    pub fn picture(&self, profile: Option<&Path>, name: &str) -> Option<Vec<u8>> {
        if !self.is_on() || !self.pictures().iter().any(|have| have == name) {
            return None;
        }
        pack::read(profile?, name)
    }

    /// The stored state at start: a missing or broken file is off with no
    /// aliases and no names. With no profile folder, the same.
    pub fn load(&self, profile: Option<&Path>) {
        let loaded = profile.map_or(file::Loaded::Missing, file::read);
        self.set_aliases(Aliases::new(loaded.aliases()));
        self.set_cast(&loaded);
        self.set_standby(&loaded);
        self.set_theme(&loaded);
        self.set_pictures(profile);
        self.set_on(loaded.on());
    }

    /// Turns the mode on or off for the whole window, and saves it. The
    /// aliases are read again first, so an edit of the file counts at the
    /// next toggle. The switch holds for this run even when it is not saved.
    pub fn switch(&self, profile: Option<&Path>, on: bool) -> View {
        let loaded = profile.map_or(file::Loaded::Missing, file::read);
        if let file::Loaded::Good { .. } = loaded {
            self.set_aliases(Aliases::new(loaded.aliases()));
            self.set_cast(&loaded);
            self.set_standby(&loaded);
            self.set_theme(&loaded);
        }
        // The pack is its own folder: a broken file does not hide it.
        self.set_pictures(profile);
        self.set_on(on);
        let saved = match profile {
            Some(p) => file::save(p, on),
            None => Err(file::NotSaved::Write),
        };
        // A choice that was not saved comes first. Then, going on air, the
        // names that could not be used, and then Stand by.
        let unnamed = on && self.inner.cast_bad.load(Ordering::SeqCst);
        let unset = on && self.inner.standby_bad.load(Ordering::SeqCst);
        let unthemed = on && self.inner.theme_bad.load(Ordering::SeqCst);
        View {
            on,
            notice: saved
                .err()
                .map(|e| e.message().to_owned())
                .or_else(|| unnamed.then(|| cast::NOT_USED.to_owned()))
                .or_else(|| unset.then(|| standby::NOT_USED.to_owned()))
                .or_else(|| unthemed.then(|| theme::NOT_USED.to_owned())),
            cast: self.cast(),
            pictures: self.pictures(),
            standby: self.standby(),
            theme: self.theme(),
        }
    }

    pub fn view(&self) -> View {
        View {
            on: self.is_on(),
            notice: None,
            cast: self.cast(),
            pictures: self.pictures(),
            standby: self.standby(),
            theme: self.theme(),
        }
    }

    /// `text` masked when the mode is on, as it is when it is off. For text
    /// that does not come through a tab's stream.
    pub fn display(&self, text: &str) -> String {
        if self.is_on() {
            mask::mask_text(text, &self.aliases())
        } else {
            text.to_owned()
        }
    }
}

impl Broadcast {
    /// The approval bar as it shows with the mode on: the sender, the
    /// command, its marked runs, the folder, the recipe and the label
    /// masked. The marks stay on the characters they were on: a mask is not
    /// marked as a look-alike.
    pub fn bar(&self, mut v: crate::approval::BarView) -> crate::approval::BarView {
        if !self.is_on() {
            return v;
        }
        let aliases = self.aliases();
        let m = |t: &str| mask::mask_text(t, &aliases);
        let mut pieces: Vec<crate::approval::Piece> = Vec::new();
        for (c, shown) in mask::mask_chars(&v.command, &aliases) {
            let odd = !c.is_ascii() && shown == c.to_string();
            match pieces.last_mut() {
                Some(last) if last.odd == odd => last.text.push_str(&shown),
                _ => pieces.push(crate::approval::Piece { text: shown, odd }),
            }
        }
        pieces.retain(|p| !p.text.is_empty());
        v.command = m(&v.command);
        v.command_pieces = pieces;
        v.sender_name = m(&v.sender_name);
        v.folder = m(&v.folder);
        v.recipe_title = v.recipe_title.as_deref().map(m);
        v.label = v.label.as_deref().map(m);
        v
    }

    /// The list of closed tabs as it shows with the mode on: each session's
    /// name and folder name masked. The record keeps both.
    pub fn closed(&self, mut list: Vec<crate::resume::View>) -> Vec<crate::resume::View> {
        if self.is_on() {
            let aliases = self.aliases();
            for v in &mut list {
                v.name = mask::mask_text(&v.name, &aliases);
                v.folder_name = mask::mask_text(&v.folder_name, &aliases);
            }
        }
        list
    }

    /// A tab's name as it shows with the mode on.
    pub fn title(&self, mut t: crate::title::TabTitle) -> crate::title::TabTitle {
        if self.is_on() {
            t.text = mask::mask_text(&t.text, &self.aliases());
        }
        t
    }

    /// A file of the panel as it shows with the mode on: its text is masked
    /// before it is rendered, so a path, an address or a name in it, and the
    /// link that names them, show as dots. The name in the head too.
    pub fn doc(&self, mut loaded: crate::doc::Loaded) -> crate::doc::Loaded {
        if self.is_on() {
            loaded.text = mask::mask_text(&loaded.text, &self.aliases());
        }
        loaded
    }

    /// The list of the Changes view as it shows with the mode on: the
    /// repository's name, the branch and each file's path masked. The path
    /// that goes back to Rust stays as it is, and is never drawn.
    pub fn changes(&self, mut list: crate::changes::Listing) -> crate::changes::Listing {
        if self.is_on() {
            let aliases = self.aliases();
            list.repo = mask::mask_text(&list.repo, &aliases);
            list.branch = list.branch.map(|b| mask::mask_text(&b, &aliases));
            list.base = list.base.map(|b| mask::mask_text(&b, &aliases));
            for file in &mut list.files {
                file.shown = mask::mask_text(&file.shown, &aliases);
                file.orig_shown = file
                    .orig_shown
                    .take()
                    .map(|o| mask::mask_text(&o, &aliases));
            }
        }
        list
    }

    /// One file's diff as it shows with the mode on: every line masked, and
    /// the line above each hunk, which can hold a line of the file.
    pub fn diff(&self, mut diff: crate::changes::Diff) -> crate::changes::Diff {
        if self.is_on() {
            let aliases = self.aliases();
            for hunk in &mut diff.hunks {
                hunk.head = mask::mask_text(&hunk.head, &aliases);
                for line in &mut hunk.lines {
                    line.text = mask::mask_text(&line.text, &aliases);
                }
            }
        }
        diff
    }
}

/// The filter the pump runs. A trait so a test can make one fail.
pub trait Mask {
    fn push(&mut self, chunk: &str, aliases: &Aliases) -> Result<String, String>;
    fn flush(&mut self, aliases: &Aliases) -> Result<String, String>;
    fn holds(&self) -> bool;
}

impl Mask for stream::Filter {
    fn push(&mut self, chunk: &str, aliases: &Aliases) -> Result<String, String> {
        Ok(stream::Filter::push(self, chunk, aliases))
    }

    fn flush(&mut self, aliases: &Aliases) -> Result<String, String> {
        Ok(stream::Filter::flush(self, aliases))
    }

    fn holds(&self) -> bool {
        stream::Filter::holds(self)
    }
}

/// Runs `f` on the filter. An error or a panic gives the mask line, never
/// the chunk, and a new filter: the old one's state cannot be trusted.
fn guarded<M: Mask>(
    filter: &mut M,
    make: &impl Fn() -> M,
    f: impl FnOnce(&mut M) -> Result<String, String>,
) -> String {
    match catch_unwind(AssertUnwindSafe(|| f(filter))) {
        Ok(Ok(out)) => out,
        Ok(Err(_)) | Err(_) => {
            // Kind only: the chunk is never logged.
            eprintln!("broadcast: the mask failed on a chunk; the chunk was hidden");
            *filter = make();
            MASK_LINE.to_owned()
        }
    }
}

/// A tab's output from `chunks` (decoded text, see `pty.rs`) to `emit`,
/// through a new filter from `make` while the mode is on. With the mode on
/// and text held, a chunk that does not come within [`stream::QUIET`]
/// flushes it. Ends when `chunks` ends or `emit` says the window is gone.
pub fn pump<M: Mask>(
    chunks: Receiver<String>,
    mode: Broadcast,
    make: impl Fn() -> M,
    mut emit: impl FnMut(String) -> bool,
) {
    let mut filter = make();
    let mut was_on = false;
    loop {
        let next = if was_on && filter.holds() {
            chunks.recv_timeout(stream::QUIET)
        } else {
            chunks.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let on = mode.is_on();
        let aliases = mode.aliases();
        let mut out = String::new();
        if was_on && !on {
            // Switched off: what the filter held goes out masked first.
            out.push_str(&guarded(&mut filter, &make, |f| f.flush(&aliases)));
            filter = make();
        }
        if !was_on && on {
            filter = make();
        }
        was_on = on;
        match next {
            Ok(chunk) if on => {
                out.push_str(&guarded(&mut filter, &make, |f| f.push(&chunk, &aliases)));
            }
            Ok(chunk) => out.push_str(&chunk),
            Err(RecvTimeoutError::Timeout) => {
                if on {
                    out.push_str(&guarded(&mut filter, &make, |f| f.flush(&aliases)));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                if on {
                    out.push_str(&guarded(&mut filter, &make, |f| f.flush(&aliases)));
                }
                if !out.is_empty() {
                    emit(out);
                }
                return;
            }
        }
        if !out.is_empty() && !emit(out) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::mpsc::channel;

    /// The output of a fake reader through the pump, as the window gets it.
    fn through(bytes: &[u8], mode: &Broadcast) -> String {
        let (tx, rx) = channel();
        crate::pty::read_chunks(Cursor::new(bytes.to_vec()), tx, |_| {});
        let mut got = String::new();
        pump(rx, mode.clone(), stream::Filter::new, |s| {
            got.push_str(&s);
            true
        });
        got
    }

    #[test]
    fn the_reader_masks_with_the_mode_on_and_not_with_it_off() {
        let text = b"PS C:\\Users\\example> echo hi\r\n";
        let mode = Broadcast::default();
        assert_eq!(through(text, &mode), String::from_utf8_lossy(text));
        mode.set_on(true);
        let out = through(text, &mode);
        assert_eq!(out, format!("PS {}> echo hi\r\n", mask::dots(16)));
        // The aliases reach the reader too.
        mode.set_aliases(Aliases::new(vec![mask::Alias {
            name: "example".to_owned(),
            show: Some("Host".to_owned()),
        }]));
        assert_eq!(through(b"hi Example\r\n", &mode), "hi Host   \r\n");
    }

    #[test]
    fn a_picture_reaches_the_window_only_with_the_mode_off() {
        let sixel = "\u{1b}Pq\"1;1;6;6#0;2;100;0;0#0~~~~~~\u{1b}\\";
        let inline = "\u{1b}]1337;File=inline=1;size=4:AAAA\u{7}";
        let text = format!("one {sixel}two {inline}three\r\n");
        let mode = Broadcast::default();
        assert_eq!(through(text.as_bytes(), &mode), text);
        mode.set_on(true);
        assert_eq!(through(text.as_bytes(), &mode), "one two three\r\n");
    }

    #[test]
    fn a_toggle_applies_to_the_next_chunk() {
        let mode = Broadcast::default();
        let (tx, rx) = channel();
        let (seen_tx, seen_rx) = channel();
        let m = mode.clone();
        let pumper = std::thread::spawn(move || {
            pump(rx, m, stream::Filter::new, |s| seen_tx.send(s).is_ok());
        });
        tx.send("C:\\x\r\n".to_owned()).unwrap();
        assert_eq!(seen_rx.recv().unwrap(), "C:\\x\r\n");
        mode.set_on(true);
        tx.send("C:\\x\r\n".to_owned()).unwrap();
        assert_eq!(seen_rx.recv().unwrap(), format!("{}\r\n", mask::dots(4)));
        // A prompt with no line end is shown after the quiet time.
        tx.send("user@example.com".to_owned()).unwrap();
        assert_eq!(seen_rx.recv().unwrap(), mask::dots(16));
        drop(tx);
        pumper.join().unwrap();
    }

    struct Broken {
        panic: bool,
    }

    impl Mask for Broken {
        fn push(&mut self, _: &str, _: &Aliases) -> Result<String, String> {
            if self.panic {
                panic!("a broken mask");
            }
            Err("a broken mask".to_owned())
        }
        fn flush(&mut self, _: &Aliases) -> Result<String, String> {
            Ok(String::new())
        }
        fn holds(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_filter_error_or_panic_shows_the_mask_line_never_the_chunk() {
        for panic in [false, true] {
            let mode = Broadcast::default();
            mode.set_on(true);
            let (tx, rx) = channel();
            tx.send("secret C:\\Users\\example\r\n".to_owned()).unwrap();
            drop(tx);
            let mut got = String::new();
            pump(
                rx,
                mode,
                || Broken { panic },
                |s| {
                    got.push_str(&s);
                    true
                },
            );
            assert_eq!(got, MASK_LINE);
        }
    }

    #[test]
    fn a_switch_is_saved_and_loaded_after_a_restart() {
        let profile =
            std::env::temp_dir().join(format!("626-broadcast-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile).unwrap();
        let mode = Broadcast::default();
        mode.load(Some(&profile));
        assert!(!mode.is_on());
        assert_eq!(
            mode.switch(Some(&profile), true),
            View {
                on: true,
                notice: None,
                cast: cast::Cast::default(),
                pictures: Vec::new(),
                standby: standby::Standby::default(),
                theme: theme::Look::default(),
            }
        );
        // A new window reads it back.
        let again = Broadcast::default();
        again.load(Some(&profile));
        assert!(again.is_on());
        // A broken file: the switch still works for this run, and says so.
        std::fs::write(file::path_in(&profile), b"{ broken").unwrap();
        let v = again.switch(Some(&profile), false);
        assert!(!again.is_on());
        assert_eq!(v.notice.as_deref(), Some(file::NotSaved::Broken.message()));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_names_of_the_cast_come_from_the_person_s_file() {
        let profile =
            std::env::temp_dir().join(format!("626-broadcast-cast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let folder = file::path_in(&profile);
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let put = |text: &str| std::fs::write(&folder, text.as_bytes()).unwrap();
        let names =
            |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).to_owned()).collect() };
        put(
            r#"{"on": false, "aliases": [{"name": "secretname"}], "cast": {"host": ["Howie", "Aristotle"]}}"#,
        );
        let mode = Broadcast::default();
        mode.load(Some(&profile));
        // A window reads the names at its start, on air or not.
        assert_eq!(mode.view().cast.host, names(&["Howie", "Aristotle"]));
        assert!(mode.view().cast.driver.is_empty());
        assert_eq!(mode.view().notice, None);
        // The file is read again at a toggle, and the toggle keeps `cast`.
        put(
            r#"{"on": false, "aliases": [{"name": "secretname"}], "cast": {"host": ["Howie"], "driver": ["Max"]}}"#,
        );
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.cast.host, names(&["Howie"]));
        assert_eq!(v.cast.driver, names(&["Max"]));
        assert_eq!(v.notice, None);
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&folder).unwrap()).unwrap();
        assert_eq!(kept["cast"]["driver"][0], "Max");
        assert_eq!(kept["on"], true);
        // A wrong cast: no name, and the window says so when the mode goes
        // on, not when it goes off. The aliases of the mask still count.
        put(
            r#"{"on": true, "aliases": [{"name": "secretname"}], "cast": {"host": ["<b>Howie</b>"], "driver": ["Max"]}}"#,
        );
        let off = mode.switch(Some(&profile), false);
        assert_eq!(off.cast, cast::Cast::default());
        assert_eq!(off.notice, None);
        let on = mode.switch(Some(&profile), true);
        assert_eq!(on.cast, cast::Cast::default());
        assert_eq!(on.notice.as_deref(), Some(cast::NOT_USED));
        assert!(!mode.display("ask secretname now").contains("secretname"));
        // A new window after that gets no name and no notice.
        assert_eq!(mode.view().cast, cast::Cast::default());
        assert_eq!(mode.view().notice, None);
        // A good cast again.
        put(r#"{"on": true, "cast": {"builder": ["Bo"]}}"#);
        assert_eq!(mode.switch(Some(&profile), true).notice, None);
        assert_eq!(mode.view().cast.builder, names(&["Bo"]));
        // A broken file at a toggle keeps the names of the last good read,
        // as it keeps the aliases.
        put("{ broken");
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.cast.builder, names(&["Bo"]));
        assert_eq!(v.notice.as_deref(), Some(file::NotSaved::Broken.message()));
        // A start with a broken or missing file has no name.
        let fresh = Broadcast::default();
        fresh.load(Some(&profile));
        assert_eq!(fresh.view().cast, cast::Cast::default());
        // No file is not a wrong cast: going on air says nothing.
        std::fs::remove_file(&folder).unwrap();
        let none = Broadcast::default();
        none.load(Some(&profile));
        assert_eq!(none.switch(Some(&profile), true).notice, None);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn stand_by_comes_from_the_person_s_file() {
        let profile =
            std::env::temp_dir().join(format!("626-broadcast-standby-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let folder = file::path_in(&profile);
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let put = |text: &str| std::fs::write(&folder, text.as_bytes()).unwrap();
        let some = |text: &str| Some(text.to_owned());
        let nothing = standby::Standby::default();
        put(
            r#"{"on": false, "aliases": [{"name": "secretname"}], "standby": {"title": "The Late Hatch", "picture": "standby"}}"#,
        );
        let mode = Broadcast::default();
        mode.load(Some(&profile));
        // A window reads it at its start, on air or not.
        assert_eq!(mode.view().standby.title, some("The Late Hatch"));
        assert_eq!(mode.view().standby.picture, some("standby"));
        assert_eq!(mode.view().standby.words, None);
        assert_eq!(mode.view().notice, None);
        // The file is read again at a toggle, and the toggle keeps `standby`.
        put(r#"{"on": false, "standby": {"words": "Back soon"}}"#);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.standby.words, some("Back soon"));
        assert_eq!(v.standby.title, None);
        assert_eq!(v.notice, None);
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&folder).unwrap()).unwrap();
        assert_eq!(kept["standby"]["words"], "Back soon");
        assert_eq!(kept["on"], true);
        // A wrong entry: nothing of it is used, and the window says so when
        // the mode goes on, not when it goes off. The aliases still count.
        put(
            r#"{"on": true, "aliases": [{"name": "secretname"}], "standby": {"title": "Good", "words": "see example.com"}}"#,
        );
        let off = mode.switch(Some(&profile), false);
        assert_eq!(off.standby, nothing);
        assert_eq!(off.notice, None);
        let on = mode.switch(Some(&profile), true);
        assert_eq!(on.standby, nothing);
        assert_eq!(on.notice.as_deref(), Some(standby::NOT_USED));
        assert!(!mode.display("ask secretname now").contains("secretname"));
        assert_eq!(mode.view().notice, None);
        // With a wrong cast too, the window names the cast: one notice.
        put(r#"{"on": true, "cast": {"host": ["<b>"]}, "standby": {"words": "<b>"}}"#);
        let both = mode.switch(Some(&profile), true);
        assert_eq!(both.notice.as_deref(), Some(cast::NOT_USED));
        assert_eq!(both.standby, nothing);
        // A wrong Stand by does not cost the person the names, and a wrong
        // cast does not cost Stand by.
        put(r#"{"on": true, "cast": {"host": ["Howie"]}, "standby": {"words": "<b>"}}"#);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.cast.host, vec!["Howie".to_owned()]);
        assert_eq!(v.notice.as_deref(), Some(standby::NOT_USED));
        put(r#"{"on": true, "cast": {"host": ["<b>"]}, "standby": {"words": "Back soon"}}"#);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.standby.words, some("Back soon"));
        assert_eq!(v.notice.as_deref(), Some(cast::NOT_USED));
        // A broken file at a toggle keeps Stand by of the last good read.
        put("{ broken");
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.standby.words, some("Back soon"));
        assert_eq!(v.notice.as_deref(), Some(file::NotSaved::Broken.message()));
        // A start with a broken or missing file sets nothing, and no file
        // is not a wrong entry.
        let fresh = Broadcast::default();
        fresh.load(Some(&profile));
        assert_eq!(fresh.view().standby, nothing);
        std::fs::remove_file(&folder).unwrap();
        let none = Broadcast::default();
        none.load(Some(&profile));
        assert_eq!(none.switch(Some(&profile), true).notice, None);
        // The page gets the entry under one name, with only what is set.
        put(r#"{"on": true, "standby": {"picture": "title-card"}}"#);
        let v = serde_json::to_value(mode.switch(Some(&profile), true)).unwrap();
        assert_eq!(v["standby"], serde_json::json!({"picture": "title-card"}));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_look_of_the_stage_comes_from_the_person_s_file() {
        let profile =
            std::env::temp_dir().join(format!("626-broadcast-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let folder = file::path_in(&profile);
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let put = |text: &str| std::fs::write(&folder, text.as_bytes()).unwrap();
        let some = |text: &str| Some(text.to_owned());
        let own = theme::Look::default();
        put(
            r##"{"on": false, "aliases": [{"name": "secretname"}], "theme": {"accent": "#FFB000", "workText": 24}}"##,
        );
        let mode = Broadcast::default();
        mode.load(Some(&profile));
        // A window reads it at its start, on air or not.
        assert_eq!(mode.view().theme.accent, some("#ffb000"));
        assert_eq!(mode.view().theme.work_text, Some(24));
        assert_eq!(mode.view().theme.ground, None);
        assert_eq!(mode.view().notice, None);
        // The file is read again at a toggle, and the toggle keeps `theme`.
        put(r##"{"on": false, "theme": {"ground": "#14101c"}}"##);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.theme.ground, some("#14101c"));
        assert_eq!(v.theme.accent, None);
        assert_eq!(v.theme.work_text, None);
        assert_eq!(v.notice, None);
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&folder).unwrap()).unwrap();
        assert_eq!(kept["theme"]["ground"], "#14101c");
        assert_eq!(kept["on"], true);
        // A theme that is hard to read: nothing of it is used, and the
        // window says so when the mode goes on, not when it goes off. The
        // aliases still count.
        put(
            r##"{"on": true, "aliases": [{"name": "secretname"}], "theme": {"accent": "#ffb000", "text": "#223344"}}"##,
        );
        let off = mode.switch(Some(&profile), false);
        assert_eq!(off.theme, own);
        assert_eq!(off.notice, None);
        let on = mode.switch(Some(&profile), true);
        assert_eq!(on.theme, own);
        assert_eq!(on.notice.as_deref(), Some(theme::NOT_USED));
        assert!(!mode.display("ask secretname now").contains("secretname"));
        assert_eq!(mode.view().notice, None);
        // One notice: the cast's comes first, then Stand by's, then this.
        put(
            r##"{"on": true, "cast": {"host": ["<b>"]}, "standby": {"words": "<b>"}, "theme": 7}"##,
        );
        assert_eq!(
            mode.switch(Some(&profile), true).notice.as_deref(),
            Some(cast::NOT_USED)
        );
        put(r##"{"on": true, "standby": {"words": "<b>"}, "theme": 7}"##);
        assert_eq!(
            mode.switch(Some(&profile), true).notice.as_deref(),
            Some(standby::NOT_USED)
        );
        // A wrong theme does not cost the person the names or Stand by, and
        // a wrong cast does not cost the look.
        put(
            r##"{"on": true, "cast": {"host": ["Howie"]}, "standby": {"words": "Back soon"}, "theme": {"font": "x"}}"##,
        );
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.cast.host, vec!["Howie".to_owned()]);
        assert_eq!(v.standby.words, some("Back soon"));
        assert_eq!(v.theme, own);
        assert_eq!(v.notice.as_deref(), Some(theme::NOT_USED));
        put(r##"{"on": true, "cast": {"host": ["<b>"]}, "theme": {"workText": 28}}"##);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.theme.work_text, Some(28));
        assert_eq!(v.notice.as_deref(), Some(cast::NOT_USED));
        // A broken file at a toggle keeps the look of the last good read.
        put("{ broken");
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.theme.work_text, Some(28));
        assert_eq!(v.notice.as_deref(), Some(file::NotSaved::Broken.message()));
        // A start with a broken or missing file sets nothing, and no file
        // is not a wrong entry.
        let fresh = Broadcast::default();
        fresh.load(Some(&profile));
        assert_eq!(fresh.view().theme, own);
        std::fs::remove_file(&folder).unwrap();
        let none = Broadcast::default();
        none.load(Some(&profile));
        assert_eq!(none.switch(Some(&profile), true).notice, None);
        // The page gets the look under one name, with only what is set.
        put(r##"{"on": true, "theme": {"workText": 20}}"##);
        let v = serde_json::to_value(mode.switch(Some(&profile), true)).unwrap();
        assert_eq!(
            v["theme"],
            serde_json::json!({"workText": 20, "workCell": 24, "workPulse": 28})
        );
        put(r##"{"on": true}"##);
        let v = serde_json::to_value(mode.switch(Some(&profile), true)).unwrap();
        assert_eq!(v["theme"], serde_json::json!({}));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_stage_gets_a_picture_of_the_pack_on_air_only() {
        let profile =
            std::env::temp_dir().join(format!("626-broadcast-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let folder = pack::folder_in(&profile);
        std::fs::create_dir_all(&folder).unwrap();
        let eggs = pack::tests::png_of(64, 48, &[]);
        std::fs::write(folder.join("eggs.png"), &eggs).unwrap();
        let mode = Broadcast::default();
        mode.load(Some(&profile));
        // A window knows the names at its start. Off air no picture is read.
        assert_eq!(mode.view().pictures, ["eggs"]);
        assert_eq!(mode.picture(Some(&profile), "eggs"), None);
        let v = mode.switch(Some(&profile), true);
        assert_eq!(v.pictures, ["eggs"]);
        assert_eq!(mode.picture(Some(&profile), "eggs"), Some(eggs.clone()));
        assert_eq!(mode.picture(None, "eggs"), None);
        assert_eq!(mode.picture(Some(&profile), "nope"), None);
        // A picture that came after the last toggle is not of the list yet.
        std::fs::write(folder.join("late.png"), &eggs).unwrap();
        assert_eq!(mode.picture(Some(&profile), "late"), None);
        // The list is read again at each toggle.
        assert_eq!(
            mode.switch(Some(&profile), false).pictures,
            ["eggs", "late"]
        );
        assert_eq!(mode.picture(Some(&profile), "late"), None);
        mode.switch(Some(&profile), true);
        assert_eq!(mode.picture(Some(&profile), "late"), Some(eggs));
        // A picture that left the folder since then.
        std::fs::remove_file(folder.join("eggs.png")).unwrap();
        assert_eq!(mode.picture(Some(&profile), "eggs"), None);
        // A broken broadcast.json does not hide the pack.
        std::fs::write(file::path_in(&profile), b"{ broken").unwrap();
        assert_eq!(mode.switch(Some(&profile), true).pictures, ["late"]);
        // No profile folder: no pack.
        let none = Broadcast::default();
        none.load(None);
        assert!(none.view().pictures.is_empty());
        assert!(none.switch(None, true).pictures.is_empty());
        let _ = std::fs::remove_dir_all(&profile);
    }

    fn on_with_host() -> Broadcast {
        let mode = Broadcast::default();
        mode.set_aliases(Aliases::new(vec![mask::Alias {
            name: "Example".to_owned(),
            show: Some("Host".to_owned()),
        }]));
        mode.set_on(true);
        mode
    }

    #[test]
    fn the_approval_bar_is_masked_and_keeps_its_marks() {
        let bar = crate::approval::BarView {
            id: "p1".to_owned(),
            tab: Some(1),
            sender_name: "Example".to_owned(),
            sender_words: "your agent key".to_owned(),
            command: "type C:\\Users\\x\u{a0}y".to_owned(),
            command_pieces: Vec::new(),
            folder: "D:\\work\\x".to_owned(),
            recipe_title: Some("for example".to_owned()),
            choices: Vec::new(),
            expires_at_ms: 0,
            label: None,
            state: "proposed".to_owned(),
            choice: None,
            return_result: false,
            by_phone: false,
        };
        let off = Broadcast::default().bar(bar.clone());
        assert_eq!(off.command, bar.command);
        let v = on_with_host().bar(bar);
        assert_eq!(v.sender_name, "Host   ");
        assert_eq!(v.folder, mask::dots(9));
        assert_eq!(v.recipe_title.as_deref(), Some("for Host   "));
        // The path is dots, and a dot is not marked as a look-alike; the
        // non-breaking space after it keeps its mark.
        assert_eq!(v.command, format!("type {}\u{a0}y", mask::dots(10)));
        let joined: String = v.command_pieces.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, v.command);
        let odd: Vec<&str> = v
            .command_pieces
            .iter()
            .filter(|p| p.odd)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(odd, vec!["\u{a0}"]);
    }

    #[test]
    fn the_closed_list_is_masked_with_the_mode_on() {
        let row = crate::resume::View {
            id: "00000000-0000-0000-0000-000000000000".to_owned(),
            name: "Fix C:\\Users\\someone\\a.rs".to_owned(),
            folder_name: "Example".to_owned(),
            started_at_ms: 7,
            mode: None,
        };
        let off = Broadcast::default().closed(vec![row.clone()]);
        assert_eq!(off, vec![row.clone()]);
        let on = on_with_host().closed(vec![row.clone()]);
        assert_eq!(on[0].name, format!("Fix {}", mask::dots(21)));
        assert_eq!(on[0].folder_name, "Host   ");
        assert_eq!((&on[0].id, on[0].started_at_ms), (&row.id, 7));
    }

    #[test]
    fn a_tab_title_and_a_panel_file_are_masked() {
        let mode = on_with_host();
        let t = mode.title(crate::title::tab_title("Example at C:\\x", "C:\\w"));
        assert_eq!(t.text, format!("Host    at {}", mask::dots(4)));
        let loaded = crate::doc::Loaded {
            path: std::path::PathBuf::from("C:\\Users\\example\\a.md"),
            kind: crate::doc::Kind::Markdown,
            text: "See [x](https://example.com/a) and C:\\Users\\example.".to_owned(),
            stamp: crate::doc::Stamp {
                modified_ms: 0,
                len: 0,
            },
        };
        let view = crate::doc::view(mode.doc(loaded));
        assert!(!view.html.contains("example.com"), "{}", view.html);
        assert!(!view.html.contains("Users"), "{}", view.html);
    }

    /// The on-air layout lives in the page; these pins hold its parts.
    #[test]
    fn the_on_air_layout_is_in_the_page() {
        let packed = |s: &str| -> String { s.split_whitespace().collect() };
        let page = packed(include_str!("../ui/index.html"));
        assert!(page.contains(
            "<spanclass=\"on-air\"id=\"on-air\"aria-live=\"polite\">ONAIR</span></header>"
        ));
        let css = packed(include_str!("../ui/style.css"));
        assert!(css.contains(".on-air{display:none;"));
        assert!(css.contains("body.broadcast.on-air{display:inline-block;}"));
        let paths = packed(include_str!("../ui/paths.js"));
        assert!(paths.contains(
            "onscreenaremasked.if(document.body.classList.contains(\"broadcast\")){callback(undefined);return;}"
        ));
        let main = packed(include_str!("../ui/main.js"));
        assert!(main.contains("varFONT_SIZE=14;varBROADCAST_FONT_SIZE=18;"));
        assert!(main.contains("document.body.classList.toggle(\"broadcast\",broadcast.on);"));
        assert!(main.contains("if(broadcast.on)term.options.fontSize=BROADCAST_FONT_SIZE;"));
        // A hidden tab is fitted when it is shown.
        assert!(main.contains("window.Gpu.wake(tab);refit(tab);"));
    }

    #[test]
    fn display_masks_only_with_the_mode_on() {
        let mode = Broadcast::default();
        assert_eq!(mode.display("C:\\x"), "C:\\x");
        mode.set_on(true);
        assert_eq!(mode.display("C:\\x"), mask::dots(4));
    }
}
