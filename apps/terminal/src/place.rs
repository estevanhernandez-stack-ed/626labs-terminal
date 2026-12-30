//! Where the first window stands, and how large it is.
//!
//! The Terminal keeps the place of its first window from one run to the
//! next. A capture of a stream cuts the window by pixels, so the window has
//! to open at the size that the person gave it, also after an update.
//!
//! The file is `%USERPROFILE%\.626labs\terminal\window.json` (on macOS
//! `~/.626labs/terminal/window.json`):
//!
//! ```json
//! {"x": 120, "y": 80, "width": 846, "height": 671, "maximized": false}
//! ```
//!
//! The four numbers are pixels of the screen, not scaled ones. `x` and `y`
//! are the top left corner of the window on the desktop. `width` and
//! `height` are the room inside the window. A person can write the file by
//! hand while the Terminal is closed: a Terminal that runs writes its own
//! numbers over it.
//!
//! Only the first window has a place. A side window opens where any window
//! does. When the first window is made again in a run, it opens where the
//! first window was.
//!
//! A look at the window follows each move and each change of size. A window
//! that is large (maximized) keeps the place it had before, and opens large
//! again. A window that is small (minimized) or covers the screen changes
//! nothing. The file is written at most once in `WRITE_GAP`, on a thread of
//! its own, and once more when the window is gone.
//!
//! A file that is missing, broken, too big, a link, or that holds a number
//! out of range gives no place: the window opens as the config says. A
//! corner that is on no screen gives the size alone. The file holds five
//! values and nothing of a tab, so it is the same on air and off air.
//!
//! A smoke run (`smoke.rs`) reads and writes no place.

use crate::broadcast::stage_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Manager};

/// The parts of the path under the profile folder.
const FOLDER: [&str; 2] = [".626labs", "terminal"];
pub const FILE: &str = "window.json";
/// The largest file read, in bytes.
const MAX_BYTES: u64 = 1024;
/// The least and the most room inside the window, in pixels.
pub const MIN: (u32, u32) = (200, 120);
pub const MAX: u32 = 16384;
/// The farthest corner, in pixels from the desktop's origin. Windows puts a
/// minimized window at -32000: that is out of range.
pub const FAR: i32 = 30000;
/// How far the corner may be left of a screen or above it. A window at a
/// screen's edge can have a border that is not drawn.
pub const EDGE: i32 = 16;
/// The part of the title row that has to be on the screen, from the corner.
pub const GRIP: (i32, i32) = (160, 48);
/// The least time between two writes of the file.
pub const WRITE_GAP: Duration = Duration::from_millis(1000);

/// The place of the first window, in pixels of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

impl Place {
    /// True when every number is in range.
    pub fn good(&self) -> bool {
        (MIN.0..=MAX).contains(&self.width)
            && (MIN.1..=MAX).contains(&self.height)
            && (-FAR..=FAR).contains(&self.x)
            && (-FAR..=FAR).contains(&self.y)
    }
}

/// The file's bytes, read. Pure.
pub fn parse(bytes: &[u8]) -> Option<Place> {
    serde_json::from_slice::<Place>(bytes)
        .ok()
        .filter(Place::good)
}

/// The bytes of the file for a place. Pure.
pub fn bytes(place: Place) -> Vec<u8> {
    let mut out = serde_json::to_vec(&place).unwrap_or_default();
    out.push(b'\n');
    out
}

pub fn path_in(profile: &Path) -> PathBuf {
    FOLDER
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
        .join(FILE)
}

/// The place in the file under `profile`, or none. A link, a folder or a
/// file over the limit gives none.
pub fn read(profile: &Path) -> Option<Place> {
    let path = path_in(profile);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    parse(&std::fs::read(&path).ok()?)
}

/// Writes the file under `profile`: a temp file in the same folder, then
/// one rename. No part under the profile folder and not the file may be a
/// link (`stage_dir.rs`).
pub fn save(profile: &Path, place: Place) -> std::io::Result<()> {
    let folder = stage_dir::make(profile, &FOLDER)?;
    let temp = folder.join(format!("{FILE}.{}.626tmp", std::process::id()));
    stage_dir::put(&path_in(profile), &temp, &bytes(place))
}

/// What one look at the window gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub at: (i32, i32),
    pub size: (u32, u32),
    /// The window is large.
    pub maximized: bool,
    /// The window is small, or covers the screen.
    pub away: bool,
}

/// The place after a look. A large window keeps the place it had and is
/// marked large. A look with a number out of range changes nothing. Pure.
pub fn after(old: Option<Place>, look: Look) -> Option<Place> {
    if look.away {
        return old;
    }
    if look.maximized {
        return old.map(|place| Place {
            maximized: true,
            ..place
        });
    }
    let new = Place {
        x: look.at.0,
        y: look.at.1,
        width: look.size.0,
        height: look.size.1,
        maximized: false,
    };
    if new.good() {
        Some(new)
    } else {
        old
    }
}

/// True when a window with its corner at `at` can be taken by its title
/// row on a screen whose work area is `area` (left, top, width, height).
/// Pure.
pub fn reachable(at: (i32, i32), area: (i32, i32, u32, u32)) -> bool {
    let (x, y) = (i64::from(at.0), i64::from(at.1));
    let (left, top) = (i64::from(area.0), i64::from(area.1));
    let (right, bottom) = (left + i64::from(area.2), top + i64::from(area.3));
    x >= left - i64::from(EDGE)
        && y >= top - i64::from(EDGE)
        && x + i64::from(GRIP.0) <= right
        && y + i64::from(GRIP.1) <= bottom
}

/// Puts a place on a window's plan. The plan counts in scaled pixels, so
/// each number is divided by the scale of the screen. With `on_screen`
/// false the plan gets the size alone, and the window opens where any
/// window does. Pure.
pub fn put(config: &mut WindowConfig, place: Place, scale: f64, on_screen: bool) {
    let scale = if scale.is_finite() && (0.5..=8.0).contains(&scale) {
        scale
    } else {
        1.0
    };
    config.width = f64::from(place.width) / scale;
    config.height = f64::from(place.height) / scale;
    if on_screen {
        config.x = Some(f64::from(place.x) / scale);
        config.y = Some(f64::from(place.y) / scale);
    }
    config.maximized = place.maximized;
}

#[derive(Default)]
struct Inner {
    /// The place now.
    place: Option<Place>,
    /// The place that the file holds.
    saved: Option<Place>,
    /// A writer waits to write.
    writer: bool,
}

/// The place of the first window in this run.
#[derive(Default)]
pub struct Kept(Mutex<Inner>);

impl Kept {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }

    /// At start: what the file gave.
    pub fn start(&self, place: Option<Place>) {
        self.with(|inner| {
            inner.place = place;
            inner.saved = place;
        });
    }

    pub fn place(&self) -> Option<Place> {
        self.with(|inner| inner.place)
    }

    /// Takes a look in. True when a writer is to start: the place differs
    /// from the file and no writer waits.
    pub fn note(&self, look: Look) -> bool {
        self.with(|inner| {
            inner.place = after(inner.place, look);
            if inner.place == inner.saved || inner.writer {
                return false;
            }
            inner.writer = true;
            true
        })
    }

    /// The place to write now, when it differs from the file. No writer
    /// waits after this.
    pub fn take(&self) -> Option<Place> {
        self.with(|inner| {
            inner.writer = false;
            if inner.place == inner.saved {
                return None;
            }
            inner.saved = inner.place;
            inner.place
        })
    }
}

/// True in a smoke run of a debug build: it leaves the person's file alone.
fn off() -> bool {
    #[cfg(debug_assertions)]
    {
        crate::smoke::scenario().is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

fn profile() -> Option<PathBuf> {
    std::env::var_os(crate::folder::PROFILE_VAR)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Reads the file, once, before the first window is made.
pub fn load(app: &AppHandle) {
    if off() {
        return;
    }
    if let Some(kept) = app.try_state::<Kept>() {
        kept.start(profile().and_then(|p| read(&p)));
    }
}

/// Puts the kept place on the plan of the first window. Gives the place
/// when its corner is on a screen of now, so the window can be held to it
/// (`settle`).
pub fn set(app: &AppHandle, config: &mut WindowConfig) -> Option<Place> {
    if off() {
        return None;
    }
    let place = app.try_state::<Kept>()?.place()?;
    let screen = app
        .monitor_from_point(f64::from(place.x + EDGE), f64::from(place.y + EDGE))
        .ok()
        .flatten();
    let on_screen = screen.as_ref().is_some_and(|s| {
        let area = s.work_area();
        reachable(
            (place.x, place.y),
            (
                area.position.x,
                area.position.y,
                area.size.width,
                area.size.height,
            ),
        )
    });
    let scale = screen
        .or_else(|| app.primary_monitor().ok().flatten())
        .map_or(1.0, |s| s.scale_factor());
    put(config, place, scale, on_screen);
    on_screen.then_some(place)
}

/// Holds a new first window to its place, in pixels. The plan counts in
/// scaled pixels, and with screens of two scales the window can open on
/// the wrong one or a pixel off. A window that is where it belongs is not
/// touched. A large window is left alone.
pub fn settle(window: &tauri::WebviewWindow, wanted: Option<Place>) {
    let Some(place) = wanted.filter(|p| !p.maximized) else {
        return;
    };
    if window
        .outer_position()
        .is_ok_and(|at| (at.x, at.y) != (place.x, place.y))
    {
        let _ = window.set_position(tauri::PhysicalPosition::new(place.x, place.y));
    }
    if window
        .inner_size()
        .is_ok_and(|s| (s.width, s.height) != (place.width, place.height))
    {
        let _ = window.set_size(tauri::PhysicalSize::new(place.width, place.height));
    }
}

/// True when the window is large. On Windows the system is asked: the
/// framework learns of it only after the move that makes the window large.
#[cfg(windows)]
fn large(window: &tauri::Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;
    // SAFETY: the call takes a window handle and gives a number.
    window
        .hwnd()
        .is_ok_and(|own| unsafe { IsZoomed(own.0 as _) } != 0)
}

#[cfg(not(windows))]
fn large(window: &tauri::Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

fn look(window: &tauri::Window) -> Option<Look> {
    let at = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Look {
        at: (at.x, at.y),
        size: (size.width, size.height),
        maximized: large(window),
        away: window.is_minimized().unwrap_or(true) || window.is_fullscreen().unwrap_or(true),
    })
}

/// The size that the readout shows (`ui/size.js`): the inside of the window
/// in pixels of the screen, the two numbers that the file keeps. Nothing
/// for a window that is small, or for a size that the file would not keep.
pub fn readout(size: (u32, u32), away: bool) -> Option<(u32, u32)> {
    let kept = Place {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
        maximized: false,
    };
    (!away && kept.good()).then_some(size)
}

/// The size of the window that called, for the readout. Any window may
/// ask, the first one and a side window alike. It reads, and changes
/// nothing: no file, no place.
#[tauri::command(async)]
pub fn window_size(window: tauri::Window) -> Option<(u32, u32)> {
    let seen = look(&window)?;
    readout(seen.size, seen.away)
}

/// The first window moved or changed its size. The file follows after
/// `WRITE_GAP`, on a thread of its own.
pub fn watch(window: &tauri::Window) {
    if window.label() != crate::front::MAIN || off() {
        return;
    }
    let app = window.app_handle();
    let Some(kept) = app.try_state::<Kept>() else {
        return;
    };
    let Some(look) = look(window) else {
        return;
    };
    if kept.note(look) {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(WRITE_GAP);
            write(&app);
        });
    }
}

/// The first window is gone: its last place is written now.
pub fn gone(window: &tauri::Window) {
    if window.label() == crate::front::MAIN {
        write(window.app_handle());
    }
}

/// Writes the place when it differs from the file. One write at a time. A
/// failure is silent: the window then opens where the file says.
fn write(app: &AppHandle) {
    static WRITING: Mutex<()> = Mutex::new(());
    if off() {
        return;
    }
    let Some(kept) = app.try_state::<Kept>() else {
        return;
    };
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let (Some(place), Some(profile)) = (kept.take(), profile()) {
        let _ = save(&profile, place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The code of a file, without its tests.
    fn code(source: &str) -> String {
        packed(source.split("\nmod tests {").next().unwrap_or(source))
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("626-place-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const STREAM: Place = Place {
        x: 120,
        y: 80,
        width: 846,
        height: 671,
        maximized: false,
    };

    fn at(x: i32, y: i32, w: u32, h: u32) -> Look {
        Look {
            at: (x, y),
            size: (w, h),
            maximized: false,
            away: false,
        }
    }

    #[test]
    fn the_file_is_five_values_in_pixels() {
        assert_eq!(
            bytes(STREAM),
            b"{\"x\":120,\"y\":80,\"width\":846,\"height\":671,\"maximized\":false}\n"
        );
        assert_eq!(parse(&bytes(STREAM)), Some(STREAM));
        // By hand: spaces, another order, and no word on large.
        assert_eq!(
            parse(b"{ \"width\": 846, \"height\": 671, \"x\": 120, \"y\": 80 }"),
            Some(STREAM)
        );
        // A second screen to the left.
        let left = Place { x: -1900, ..STREAM };
        assert_eq!(parse(&bytes(left)), Some(left));
        assert_eq!(FILE, "window.json");
        assert!(path_in(Path::new("p"))
            .ends_with(Path::new(".626labs").join("terminal").join("window.json")));
    }

    #[test]
    fn a_file_that_is_wrong_gives_no_place() {
        for wrong in [
            "",
            "{ broken",
            "[]",
            "null",
            "{}",
            "{\"x\":120,\"y\":80,\"width\":846}",
            "{\"x\":120,\"y\":80,\"width\":846,\"height\":\"671\"}",
            "{\"x\":120.5,\"y\":80,\"width\":846,\"height\":671}",
            "{\"x\":120,\"y\":80,\"width\":-846,\"height\":671}",
            "{\"x\":120,\"y\":80,\"width\":846,\"height\":671,\"maximized\":1}",
            // Out of range: too small, too large, too far. Windows puts a
            // minimized window at -32000.
            "{\"x\":120,\"y\":80,\"width\":199,\"height\":671}",
            "{\"x\":120,\"y\":80,\"width\":846,\"height\":119}",
            "{\"x\":120,\"y\":80,\"width\":16385,\"height\":671}",
            "{\"x\":120,\"y\":80,\"width\":846,\"height\":16385}",
            "{\"x\":-32000,\"y\":-32000,\"width\":846,\"height\":671}",
            "{\"x\":30001,\"y\":80,\"width\":846,\"height\":671}",
            "{\"x\":120,\"y\":-30001,\"width\":846,\"height\":671}",
        ] {
            assert_eq!(parse(wrong.as_bytes()), None, "{wrong}");
        }
        // The limits themselves are in range.
        for edge in [
            "{\"x\":-30000,\"y\":30000,\"width\":200,\"height\":120}",
            "{\"x\":0,\"y\":0,\"width\":16384,\"height\":16384,\"maximized\":true}",
        ] {
            assert!(parse(edge.as_bytes()).is_some(), "{edge}");
        }
    }

    #[test]
    fn the_file_is_read_and_written_under_the_profile_folder() {
        let profile = temp("file");
        assert_eq!(read(&profile), None);
        save(&profile, STREAM).unwrap();
        assert_eq!(read(&profile), Some(STREAM));
        assert_eq!(std::fs::read(path_in(&profile)).unwrap(), bytes(STREAM));
        let large = Place {
            maximized: true,
            ..STREAM
        };
        save(&profile, large).unwrap();
        assert_eq!(read(&profile), Some(large));
        // No temp file stays.
        let names: Vec<String> = std::fs::read_dir(path_in(&profile).parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["window.json"]);
        // A file over the limit is not read.
        let mut big = bytes(STREAM);
        big.extend(std::iter::repeat_n(b' ', 1024));
        std::fs::write(path_in(&profile), &big).unwrap();
        assert_eq!(parse(&big), Some(STREAM));
        assert_eq!(read(&profile), None);
        // A folder in the file's place is not read and not written over.
        std::fs::remove_file(path_in(&profile)).unwrap();
        std::fs::create_dir(path_in(&profile)).unwrap();
        assert_eq!(read(&profile), None);
        assert!(save(&profile, STREAM).is_err());
        assert!(path_in(&profile).is_dir());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_file_s_place_is_not_read_and_not_followed() {
        let profile = temp("link");
        save(&profile, STREAM).unwrap();
        let other = profile.join("other.json");
        std::fs::write(&other, bytes(STREAM)).unwrap();
        std::fs::remove_file(path_in(&profile)).unwrap();
        std::os::unix::fs::symlink(&other, path_in(&profile)).unwrap();
        assert_eq!(read(&profile), None);
        let moved = Place { x: 5, ..STREAM };
        assert!(save(&profile, moved).is_err());
        assert_eq!(std::fs::read(&other).unwrap(), bytes(STREAM));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_look_gives_the_place_and_a_large_window_keeps_its_own() {
        // A move and a change of size.
        assert_eq!(after(None, at(120, 80, 846, 671)), Some(STREAM));
        let moved = after(Some(STREAM), at(300, 40, 846, 671));
        assert_eq!(
            moved,
            Some(Place {
                x: 300,
                y: 40,
                ..STREAM
            })
        );
        // Large: the place from before stays, marked large.
        let large = Look {
            maximized: true,
            ..at(-8, -8, 1936, 1048)
        };
        let kept = after(Some(STREAM), large);
        assert_eq!(
            kept,
            Some(Place {
                maximized: true,
                ..STREAM
            })
        );
        // With no place from before there is none to keep.
        assert_eq!(after(None, large), None);
        // Back to its own size: not large, at the place of the look.
        assert_eq!(after(kept, at(120, 80, 846, 671)), Some(STREAM));
        // Small, or over the whole screen: nothing changes.
        let away = Look {
            away: true,
            ..at(-32000, -32000, 160, 28)
        };
        assert_eq!(after(Some(STREAM), away), Some(STREAM));
        assert_eq!(after(None, away), None);
        // Also with numbers in range: a window over the whole screen.
        let whole = Look {
            away: true,
            ..at(0, 0, 1920, 1080)
        };
        assert_eq!(after(Some(STREAM), whole), Some(STREAM));
        assert_eq!(after(None, whole), None);
        // Small wins over large.
        let both = Look {
            maximized: true,
            ..whole
        };
        assert_eq!(after(Some(STREAM), both), Some(STREAM));
        // A look out of range changes nothing.
        assert_eq!(
            after(Some(STREAM), at(-32000, -32000, 846, 671)),
            Some(STREAM)
        );
        assert_eq!(after(Some(STREAM), at(120, 80, 0, 0)), Some(STREAM));
        assert_eq!(after(None, at(120, 80, 0, 0)), None);
    }

    #[test]
    fn one_writer_waits_at_a_time_and_writes_only_a_change() {
        let kept = Kept::default();
        assert_eq!(kept.place(), None);
        assert_eq!(kept.take(), None);
        // What the file gave is not written again.
        kept.start(Some(STREAM));
        assert_eq!(kept.place(), Some(STREAM));
        assert!(!kept.note(at(120, 80, 846, 671)));
        assert_eq!(kept.take(), None);
        // A drag: the first look starts the writer, the others do not.
        assert!(kept.note(at(121, 80, 846, 671)));
        assert!(!kept.note(at(160, 90, 846, 671)));
        assert!(!kept.note(at(200, 100, 846, 671)));
        // The writer takes the last place, once.
        let last = Place {
            x: 200,
            y: 100,
            ..STREAM
        };
        assert_eq!(kept.take(), Some(last));
        assert_eq!(kept.take(), None);
        // The next change starts a writer again.
        assert!(kept.note(at(200, 100, 900, 700)));
        // A window that goes back before the write: nothing is written.
        assert!(!kept.note(at(200, 100, 846, 671)));
        assert_eq!(kept.take(), None);
        // Large is a change, and so is the way back.
        let large = Look {
            maximized: true,
            ..at(0, 0, 1920, 1040)
        };
        assert!(kept.note(large));
        assert_eq!(
            kept.take(),
            Some(Place {
                maximized: true,
                ..last
            })
        );
        assert!(kept.note(at(200, 100, 846, 671)));
        assert_eq!(kept.take(), Some(last));
        // With no file, the first look is written.
        let new = Kept::default();
        assert!(new.note(at(120, 80, 846, 671)));
        assert_eq!(new.take(), Some(STREAM));
        assert_eq!(WRITE_GAP, Duration::from_millis(1000));
    }

    #[test]
    fn the_corner_has_to_be_on_a_screen_with_room_for_the_title_row() {
        let screen = (0, 0, 1920, 1040);
        assert!(reachable((120, 80), screen));
        assert!(reachable((0, 0), screen));
        // A border that is not drawn.
        assert!(reachable((-8, -8), screen));
        assert!(reachable((-16, -16), screen));
        assert!(!reachable((-17, 0), screen));
        assert!(!reachable((0, -17), screen));
        // The title row needs its grip on the screen.
        assert!(reachable((1920 - 160, 1040 - 48), screen));
        assert!(!reachable((1920 - 159, 80), screen));
        assert!(!reachable((120, 1040 - 47), screen));
        assert!(!reachable((2500, 80), screen));
        // A second screen to the left, and one above.
        assert!(reachable((-1900, 80), (-1920, 0, 1920, 1080)));
        assert!(!reachable((-100, 80), (-1920, 0, 1920, 1080)));
        assert!(reachable((300, -1000), (0, -1080, 1920, 1080)));
        // The largest numbers do not overflow.
        assert!(reachable(
            (i32::MAX - 200, i32::MAX - 200),
            (i32::MAX - 300, i32::MAX - 300, u32::MAX, u32::MAX)
        ));
        assert!(!reachable(
            (i32::MAX, i32::MAX),
            (i32::MIN, i32::MIN, 100, 100)
        ));
        assert!(!reachable(
            (i32::MIN, i32::MIN),
            (i32::MAX, i32::MAX, u32::MAX, u32::MAX)
        ));
        assert_eq!((EDGE, GRIP), (16, (160, 48)));
    }

    #[test]
    fn the_plan_gets_the_place_in_scaled_pixels() {
        let plan = || {
            let config: serde_json::Value =
                serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
            serde_json::from_value::<WindowConfig>(config["app"]["windows"][0].clone())
                .expect("the window")
        };
        let before = plan();
        assert_eq!((before.width, before.height), (960.0, 600.0));
        assert_eq!((before.x, before.y, before.maximized), (None, None, false));
        // Scale 1: the numbers as they are.
        let mut config = plan();
        put(&mut config, STREAM, 1.0, true);
        assert_eq!((config.width, config.height), (846.0, 671.0));
        assert_eq!((config.x, config.y), (Some(120.0), Some(80.0)));
        assert!(!config.maximized);
        // Scale 1.5, and back to the same pixels.
        let mut config = plan();
        put(&mut config, STREAM, 1.5, true);
        assert_eq!((config.width, config.x), (564.0, Some(80.0)));
        for n in [845u32, 846, 847, 671, 1001] {
            let odd = Place { width: n, ..STREAM };
            let mut config = plan();
            put(&mut config, odd, 1.5, true);
            assert_eq!((config.width * 1.5).round(), f64::from(n));
            put(&mut config, odd, 1.25, true);
            assert_eq!((config.width * 1.25).round(), f64::from(n));
        }
        // The corner on no screen: the size alone.
        let mut config = plan();
        put(&mut config, STREAM, 1.0, false);
        assert_eq!((config.width, config.height), (846.0, 671.0));
        assert_eq!((config.x, config.y), (None, None));
        // Large.
        let mut config = plan();
        let large = Place {
            maximized: true,
            ..STREAM
        };
        put(&mut config, large, 1.0, true);
        assert!(config.maximized);
        assert_eq!((config.width, config.x), (846.0, Some(120.0)));
        // A scale that is no scale counts as 1.
        for scale in [0.0, -1.0, 0.1, 9.0, f64::NAN, f64::INFINITY] {
            let mut config = plan();
            put(&mut config, STREAM, scale, true);
            assert_eq!((config.width, config.x), (846.0, Some(120.0)), "{scale}");
        }
        // Nothing else of the plan changes.
        let mut config = plan();
        put(&mut config, STREAM, 1.0, true);
        assert_eq!(config.label, before.label);
        assert_eq!(config.title, before.title);
        assert_eq!(config.window_classname, before.window_classname);
        assert_eq!(config.visible, before.visible);
        assert_eq!(config.focus, before.focus);
        assert_eq!(config.fullscreen, before.fullscreen);
    }

    /// The first window is made in `front.rs`, and only there does a plan
    /// get the place.
    #[test]
    fn the_first_window_opens_at_its_place_and_a_side_window_does_not() {
        let front = code(include_str!("front.rs"));
        assert!(front.contains(
            "crate::frame::apply(&mutconfig);crate::place::load(app.handle());letwanted=crate::place::set(app.handle(),&mutconfig);letbuilder=tauri::WebviewWindowBuilder::from_config(app.handle(),&config)?;"
        ));
        assert!(front
            .contains("letwindow=builder.build()?;crate::place::settle(&window,wanted);Ok(())}"));
        // A window that is made later gets the place only as the first
        // window, and it is not read from the file again.
        assert!(front.contains(
            "config.window_classname=Some(windows::SIDE_CLASS.to_owned());}else{let_=crate::place::set(app,&mutconfig);}Ok(config)}"
        ));
        assert_eq!(front.matches("place::load(").count(), 1);
        assert_eq!(front.matches("place::set(").count(), 2);
        assert_eq!(front.matches("place::settle(").count(), 1);
        let here = code(include_str!("place.rs"));
        for (name, source) in [
            ("main.rs", include_str!("main.rs")),
            ("windows.rs", include_str!("windows.rs")),
            ("tab_move.rs", include_str!("tab_move.rs")),
            ("frame.rs", include_str!("frame.rs")),
            ("agent_link.rs", include_str!("agent_link.rs")),
            ("stage_inbox.rs", include_str!("stage_inbox.rs")),
            ("menu.rs", include_str!("menu.rs")),
        ] {
            let source = code(source);
            for call in [
                "place::load(",
                "place::set(",
                "place::settle(",
                "place::save(",
            ] {
                assert!(!source.contains(call), "{name}: {call}");
            }
        }
        // The size and the corner are set in one place, and held in one.
        assert_eq!(here.matches("config.width=").count(), 1);
        assert_eq!(here.matches("config.x=").count(), 1);
        assert_eq!(here.matches(".set_position(").count(), 1);
        assert_eq!(here.matches(".set_size(").count(), 1);
        assert!(here.contains("letSome(place)=wanted.filter(|p|!p.maximized)else{return;};"));
        // The window is not moved forward, shown or hidden from here.
        for no in [
            ".show(",
            ".hide(",
            ".set_focus(",
            "set_always_on_top(",
            ".maximize(",
            ".unmaximize(",
        ] {
            assert!(!here.contains(no), "{no}");
        }
    }

    /// Only the first window is watched, and the file has one writer.
    #[test]
    fn a_move_or_a_new_size_of_the_first_window_is_kept() {
        let main = code(include_str!("main.rs"));
        assert_eq!(main.matches(".manage(place::Kept::default())").count(), 1);
        assert_eq!(
            main.matches(
                "tauri::WindowEvent::Moved(_)|tauri::WindowEvent::Resized(_)=>place::watch(window),"
            )
            .count(),
            1
        );
        assert_eq!(
            main.matches("tauri::WindowEvent::Destroyed=>{place::gone(window);")
                .count(),
            1
        );
        // The fourth is the readout's command (`size_page.rs`): it reads.
        assert_eq!(main.matches("place::").count(), 4);
        let here = code(include_str!("place.rs"));
        assert!(here.contains(
            "pubfnwatch(window:&tauri::Window){ifwindow.label()!=crate::front::MAIN||off(){return;}"
        ));
        assert!(here.contains(
            "pubfngone(window:&tauri::Window){ifwindow.label()==crate::front::MAIN{write(window.app_handle());}}"
        ));
        // The write is off the window's thread, after the gap, and one at a
        // time.
        assert!(here.contains(
            "ifkept.note(look){letapp=app.clone();std::thread::spawn(move||{std::thread::sleep(WRITE_GAP);write(&app);});}"
        ));
        assert!(here.contains(
            "let_one=WRITING.lock().unwrap_or_else(|e|e.into_inner());iflet(Some(place),Some(profile))=(kept.take(),profile()){let_=save(&profile,place);}"
        ));
        assert_eq!(here.matches("save(&profile,place)").count(), 1);
        assert_eq!(here.matches("stage_dir::put(").count(), 1);
        assert_eq!(here.matches("std::fs::write(").count(), 0);
        // On Windows the system says whether the window is large.
        assert!(here.contains(".is_ok_and(|own|unsafe{IsZoomed(own.0as_)}!=0)"));
        assert!(here.contains(
            "away:window.is_minimized().unwrap_or(true)||window.is_fullscreen().unwrap_or(true),"
        ));
        // A smoke run reads and writes no place.
        assert_eq!(here.matches("ifoff(){return;}").count(), 2);
        assert_eq!(here.matches("ifoff(){returnNone;}").count(), 1);
        assert_eq!(here.matches("||off(){return;}").count(), 1);
        assert!(here.contains(
            "fnoff()->bool{#[cfg(debug_assertions)]{crate::smoke::scenario().is_some()}#[cfg(not(debug_assertions))]{false}}"
        ));
        // Nothing of a tab, and no word on the screen.
        for no in [
            "emit",
            "println!",
            "eprintln!",
            "dbg!",
            "Sessions",
            "Broadcast",
        ] {
            assert!(!here.contains(no), "{no}");
        }
    }
}
