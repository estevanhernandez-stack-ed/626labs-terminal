//! Measuring the gap of the stream filter: a full-screen program (Claude
//! Code) can draw one string in pieces with cursor moves between, and the
//! filter judges each piece alone (`stream.rs`, "Known limit").
//!
//! The measurement has two halves:
//!
//! 1. **Record.** `record_a_claude_session` (ignored, run by a person, never
//!    by an agent or CI) starts `claude` on a pty, types one prompt that asks
//!    it to print three planted fake values, and writes the raw bytes it got
//!    to the file that `LABS_BROADCAST_RECORD_OUT` names. The values are
//!    fake: a path under `C:\Users\example`, a token built from pieces, and
//!    the alias `Plantedname`. Run it in a console of its own, not on a
//!    stream PC: it starts a console program.
//!
//!    `cargo test -p terminal record_a_claude_session -- --ignored --nocapture`
//!
//! 2. **Replay.** `replay_a_recording` (ignored) reads that file, sends it
//!    through the filter in 8192-byte chunks (the reader's size), and prints
//!    for each planted value whether it reached the screen unmasked.
//!
//!    `LABS_BROADCAST_RECORDING=<file> cargo test -p terminal replay_a_recording -- --ignored --nocapture`
//!
//! "Reached the screen" is judged on [`screen_text`]: the printable text of
//! the output in order, escape sequences removed. A TUI that draws a value
//! left to right in pieces shows it whole there, as it does on screen. A
//! value drawn out of order (right part first) is not seen, so the count is
//! a lower bound. A screen-level mask (reading xterm's buffer) is the next
//! item if the count is not zero.

use super::mask::Aliases;
use super::stream::Filter;

/// The printable text of `out`, escape sequences and control characters
/// removed.
pub fn screen_text(out: &str) -> String {
    let mut text = String::new();
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for d in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&d) {
                            break;
                        }
                    }
                }
                Some(']') | Some('P') | Some('X') | Some('^') | Some('_') => {
                    while let Some(d) = chars.next() {
                        if d == '\u{7}' {
                            break;
                        }
                        if d == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            c if c.is_control() => {}
            c => text.push(c),
        }
    }
    text
}

/// For each value of `planted`: whether it shows unmasked after `raw` went
/// through a filter in chunks of `chunk` bytes.
pub fn leaks(raw: &str, chunk: usize, planted: &[&str], aliases: &Aliases) -> Vec<bool> {
    let mut f = Filter::new();
    let mut out = String::new();
    let mut at = 0;
    while at < raw.len() {
        let mut end = (at + chunk).min(raw.len());
        while !raw.is_char_boundary(end) {
            end += 1;
        }
        out.push_str(&f.push(&raw[at..end], aliases));
        at = end;
    }
    out.push_str(&f.flush(aliases));
    let screen = screen_text(&out);
    planted.iter().map(|p| screen.contains(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::mask::Alias;

    fn planted_alias() -> Aliases {
        Aliases::new(vec![Alias {
            name: "Plantedname".to_owned(),
            show: Some("Host".to_owned()),
        }])
    }

    // Fake values, built at run time so the secret scan finds nothing.
    fn token() -> String {
        ["gh", "p_", &"aB3".repeat(12)].concat()
    }

    #[test]
    fn the_screen_text_drops_sequences() {
        assert_eq!(
            screen_text("a\u{1b}[1;5Hb\u{1b}]0;t\u{7}c\u{1b}Pq\u{1b}\\d\r\n"),
            "abcd"
        );
    }

    #[test]
    fn values_drawn_whole_do_not_leak() {
        let t = token();
        let raw = format!(
            "\u{1b}[2;3HC:\\Users\\example\\planted.txt\u{1b}[3;3H{t}\u{1b}[4;3HPlantedname\u{1b}[K"
        );
        let path = "C:\\Users\\example\\planted.txt";
        for chunk in [7, 64, 8192] {
            assert_eq!(
                leaks(&raw, chunk, &[path, &t, "Plantedname"], &planted_alias()),
                vec![false, false, false],
                "chunk {chunk}"
            );
        }
    }

    /// A synthetic repaint, not a recording: each value drawn in two pieces
    /// with a cursor move between. It shows the mechanism of the gap. The
    /// path and the token are still caught (their pieces still look like a
    /// path and a random run); the alias is not, because neither piece is a
    /// whole word of the list.
    #[test]
    fn a_split_repaint_shows_the_gap() {
        let t = token();
        let (t1, t2) = t.split_at(6);
        let raw = format!(
            "\u{1b}[2;3HC:\\Us\u{1b}[2;8Hers\\example\\x\u{1b}[3;3H{t1}\u{1b}[3;9H{t2}\u{1b}[4;3HPlanted\u{1b}[4;10Hname"
        );
        let got = leaks(
            &raw,
            8192,
            &["C:\\Users\\example\\x", &t, "Plantedname"],
            &planted_alias(),
        );
        assert_eq!(got, vec![false, false, true]);
    }

    /// Step 2 of the measurement, by hand.
    #[test]
    #[ignore = "reads a recording that a person made with record_a_claude_session"]
    fn replay_a_recording() {
        let Some(file) = std::env::var_os("LABS_BROADCAST_RECORDING") else {
            eprintln!("not run: LABS_BROADCAST_RECORDING is not set");
            return;
        };
        let bytes = std::fs::read(file).expect("the recording");
        let raw = String::from_utf8_lossy(&bytes);
        let t = token();
        let names = ["path", "token", "alias"];
        let values = [
            "C:\\Users\\example\\planted\\notes.txt",
            t.as_str(),
            "Plantedname",
        ];
        let got = leaks(&raw, 8192, &values, &planted_alias());
        for (name, leaked) in names.iter().zip(&got) {
            println!("{name}: {}", if *leaked { "LEAKED" } else { "masked" });
        }
        println!(
            "leaks: {} of {}",
            got.iter().filter(|l| **l).count(),
            got.len()
        );
    }

    /// Step 1 of the measurement, by hand. It starts `claude` (it must be on
    /// PATH and signed in) and so a console program: never on a stream PC,
    /// never in CI.
    #[test]
    #[ignore = "starts a real Claude Code session; a person runs it"]
    fn record_a_claude_session() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        use std::io::Write;
        use std::time::{Duration, Instant};
        let Some(out) = std::env::var_os("LABS_BROADCAST_RECORD_OUT") else {
            eprintln!("not run: LABS_BROADCAST_RECORD_OUT is not set");
            return;
        };
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a pty");
        let mut cmd = CommandBuilder::new(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        cmd.cwd(std::env::temp_dir());
        let mut child = pair.slave.spawn_command(cmd).expect("claude starts");
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().expect("a reader");
        let mut writer = pair.master.take_writer().expect("a writer");
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || crate::pty::read_chunks(reader, tx, |_| {}));
        let mut raw = String::new();
        let until = |raw: &mut String, secs: u64| {
            let end = Instant::now() + Duration::from_secs(secs);
            while let Some(left) = end.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(left) {
                    Ok(s) => raw.push_str(&s),
                    Err(_) => break,
                }
            }
        };
        until(&mut raw, 15);
        let prompt = format!(
            "Print these three lines exactly, each on its own line, and nothing else: C:\\Users\\example\\planted\\notes.txt then {} then Plantedname\r",
            token()
        );
        writer.write_all(prompt.as_bytes()).expect("the prompt");
        writer.flush().expect("the prompt");
        until(&mut raw, 60);
        let _ = child.kill();
        std::fs::write(out, raw.as_bytes()).expect("the recording");
        println!("recorded {} bytes", raw.len());
    }
}
