//! "Quote to tab" in the shells of a Mac tab. Each shell that is found gets
//! quoted lines whose text would make a marker file if it ran. Every shell
//! has a temp `HOME` and reads no start file of the person.

use super::*;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const PATH: &str = "/usr/bin:/bin";

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quote-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(&dir).unwrap()
}

/// The shells to try, with the arguments that keep them from any start file.
fn shells() -> Vec<(PathBuf, Vec<&'static str>)> {
    let mut found = vec![
        (PathBuf::from("/bin/zsh"), vec!["-f"]),
        (PathBuf::from("/bin/bash"), vec!["--noprofile", "--norc"]),
    ];
    let folders = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];
    if let Some(fish) = folders
        .iter()
        .map(|f| Path::new(f).join("fish"))
        .find(|p| p.is_file())
    {
        found.push((fish, vec!["--no-config"]));
    }
    found.retain(|(path, _)| path.is_file());
    found
}

/// Texts that would run `touch <marker>` in a shell that took them as code.
fn texts(marker: &Path) -> Vec<String> {
    let m = marker.display();
    vec![
        format!("touch {m}"),
        format!("; touch {m}"),
        format!("&& touch {m} || touch {m}"),
        format!("`touch {m}`"),
        format!("$(touch {m})"),
        format!("x=$(touch {m}) <(touch {m}) >(touch {m})"),
        format!("cat <<EOF\n$(touch {m})\nEOF\ntouch {m}"),
        format!("it's \"unbalanced\ntouch {m}\n'"),
        format!("touch {m} \\\ntouch {m} \\"),
        format!("!! !touch\n^a^b\n{{ touch {m}; }}\n( touch {m} )"),
        format!("> {m}\n>| {m}\n# x\ntouch {m}"),
        format!("\x1b[201~\rtouch {m}\r"),
    ]
}

/// File names that would make the marker file if a shell ran them. The
/// shells start in the marker's folder.
fn names() -> Vec<String> {
    [
        "a;touch ran;b.md",
        "a&&touch ran||touch ran;.md",
        "$(touch ran).md",
        "`touch ran`.md",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn made(marker: &Path, text: &str, bracketed: bool) -> String {
    let quote = Quote {
        path: format!("{} notes.md", marker.display()),
        first: Some(1),
        last: Some(2),
        text: text.to_owned(),
        comment: Some(format!("$(touch {}) `x", marker.display())),
    };
    build(None, &[quote], bracketed).unwrap().text
}

/// The lines a shell would get when paste mode was left on and nothing took
/// the two marks: the worst case.
fn rows(paste: &str) -> Vec<String> {
    paste
        .replace(PASTE_START, "")
        .replace(PASTE_END, "")
        .split(LINE_END)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Feeds `input` to a shell's standard input. With `interactive` the shell
/// goes on after a line it refuses, as at a prompt.
fn feed(shell: &Path, args: &[&str], home: &Path, interactive: bool, input: &str) {
    let mut cmd = Command::new(shell);
    cmd.env_clear()
        .env("HOME", home)
        .env("CFFIXED_USER_HOME", home)
        .env("HISTFILE", "/dev/null")
        .env("PATH", PATH)
        .current_dir(home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if interactive {
        cmd.arg("-i");
    }
    let mut child = cmd.spawn().expect("the shell starts");
    // A shell that stopped at the first line closes its input early.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait().expect("the shell ends");
}

#[test]
fn a_paste_holds_the_place_the_lines_and_the_comment() {
    let quote = Quote {
        path: "/Users/someone/work/docs/plan.md".to_owned(),
        first: Some(12),
        last: Some(14),
        text: "The first line.\r\nThe second line.".to_owned(),
        comment: Some("Make this shorter.".to_owned()),
    };
    let made = build(Some("/Users/someone/work"), &[quote], true).unwrap();
    assert_eq!(made.form, Form::Lines);
    assert_eq!(
        made.text,
        "\x1b[200~| | docs/plan.md, lines 12 to 14:\r| > The first line.\r| > The second line.\r| Make this shorter.\r\x1b[201~"
    );
}

#[test]
fn several_quotes_make_one_paste_with_a_bar_between_them() {
    let quote = |path: &str, line: Option<u32>, text: &str| Quote {
        path: format!("/w/{path}"),
        first: line,
        last: line,
        text: text.to_owned(),
        comment: None,
    };
    let made = build(
        Some("/w"),
        &[
            quote("a.md", Some(3), "one"),
            quote("b.md", None, "two\n\nthree"),
        ],
        true,
    )
    .unwrap();
    // Only the first line of the whole paste has the second bar.
    assert_eq!(
        rows(&made.text),
        [
            "| | a.md, line 3:",
            "| > one",
            "|",
            "| b.md:",
            "| > two",
            "| >",
            "| > three"
        ]
    );
}

#[test]
fn no_shell_runs_a_quoted_line() {
    let home = temp("lines");
    let marker = home.join("ran");
    let shells = shells();
    assert!(shells.len() >= 2, "zsh and bash are part of macOS");
    for (shell, args) in &shells {
        let name = shell.display();
        // The test can see a command run: the same words without the bar.
        feed(
            shell,
            args,
            &home,
            true,
            &format!("touch {}\n", marker.display()),
        );
        assert!(marker.exists(), "{name} runs no command here");
        fs::remove_file(&marker).unwrap();

        for text in texts(&marker) {
            let paste = made(&marker, &text, true);
            let line = made(&marker, &text, false);
            // Each row on its own, so a shell that stops at its first
            // error still sees every row.
            for row in rows(&paste) {
                feed(shell, args, &home, false, &format!("{row}\n"));
                assert!(!marker.exists(), "{name} ran {row:?}");
            }
            // All of them as one text, as a shell that takes the paste
            // whole, and line after line, as at a prompt.
            let all = format!("{}\n", rows(&paste).join("\n"));
            for input in [&all, &format!("{line}\n")] {
                for interactive in [false, true] {
                    feed(shell, args, &home, interactive, input);
                    assert!(!marker.exists(), "{name} ran {input:?}");
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&home);
}

/// A program on a real pty, with what it prints.
struct Pty {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    output: mpsc::Receiver<Vec<u8>>,
    seen: String,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

impl Pty {
    fn start(program: &Path, args: &[&str], home: &Path) -> Pty {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 200,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.env_clear();
        cmd.env("HOME", home);
        cmd.env("CFFIXED_USER_HOME", home);
        cmd.env("HISTFILE", "/dev/null");
        cmd.env("PATH", PATH);
        cmd.env("TERM", "xterm-256color");
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("PS1", "READY> ");
        cmd.cwd(home);
        let child = pair.slave.spawn_command(cmd).expect("the program starts");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let (send, output) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || send.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Pty {
            child,
            writer,
            output,
            seen: String::new(),
            _master: pair.master,
        }
    }

    fn write(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    /// Reads until the output holds `want` after byte `from`.
    fn wait_for(&mut self, want: &str, from: usize) {
        let end = Instant::now() + Duration::from_secs(15);
        while !self.seen[from.min(self.seen.len())..].contains(want) {
            let left = end.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.seen.push_str(&String::from_utf8_lossy(&bytes)),
                Err(_) => panic!("no {want:?} in {:?}", self.seen),
            }
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// zsh edits the line with bracketed paste on, and bash 3.2 of macOS has
/// none, so the two marks and the line ends reach it as keys. In both, the
/// person presses Enter on the pasted quote.
#[test]
fn enter_on_a_pasted_quote_runs_nothing_at_a_real_prompt() {
    let home = temp("prompt");
    let marker = home.join("ran");
    for (shell, args) in shells() {
        let name = shell.display().to_string();
        let mut all = args.clone();
        all.push("-i");
        let mut pty = Pty::start(&shell, &all, &home);
        // fish has a prompt of its own, and asks the terminal questions.
        if name.ends_with("fish") {
            std::thread::sleep(Duration::from_secs(2));
        } else {
            pty.wait_for("READY> ", 0);
        }
        let mut pastes: Vec<String> = texts(&marker)
            .iter()
            .map(|text| made(&marker, text, true))
            .collect();
        // A file name is in the first row, and a name can hold shell words.
        pastes.extend(names().iter().map(|path| {
            let quote = Quote {
                path: path.clone(),
                first: Some(1),
                last: Some(1),
                text: "words".to_owned(),
                comment: None,
            };
            build(None, &[quote], true).unwrap().text
        }));
        for (n, paste) in pastes.iter().enumerate() {
            pty.write(paste);
            std::thread::sleep(Duration::from_millis(100));
            // Enter, then a command whose output shows that the shell is
            // back at its prompt and has done with the lines.
            pty.write("\r");
            let from = pty.seen.len();
            pty.write(&format!("printf 'done-%s\\n' {n}\r"));
            pty.wait_for(&format!("done-{n}\r\n"), from);
            assert!(!marker.exists(), "{name} ran {paste:?}");
        }
        // The same words without the bar do run here.
        let from = pty.seen.len();
        pty.write(&format!(
            "touch {}; printf 'done-%s\\n' ran\r",
            marker.display()
        ));
        pty.wait_for("done-ran\r\n", from);
        assert!(marker.exists(), "{name}");
        fs::remove_file(&marker).unwrap();
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_multi_line_quote_crosses_the_pty_as_one_paste() {
    let home = temp("paste");
    let quote = Quote {
        path: "plan.md".to_owned(),
        first: Some(1),
        last: Some(3),
        // What a file would hold to end the paste early and run a line.
        text: "one\n\x1b[201~\rtouch ran\r\x1b[200~\nthree".to_owned(),
        comment: None,
    };
    let paste = build(None, &[quote], true).unwrap().text;
    // A program that takes the bytes as they are, as one in raw mode does.
    let script = format!(
        "stty raw -echo; printf 626ready; /bin/dd bs=1 count={} of=got 2>/dev/null; printf 626done",
        paste.len()
    );
    let mut pty = Pty::start(Path::new("/bin/sh"), &["-c", &script], &home);
    pty.wait_for("626ready", 0);
    pty.write(&paste);
    pty.wait_for("626done", 0);
    let got = String::from_utf8(fs::read(home.join("got")).unwrap()).unwrap();
    assert_eq!(got, paste);
    assert!(got.starts_with(PASTE_START) && got.ends_with(PASTE_END));
    assert_eq!(got.matches(PASTE_START).count(), 1);
    assert_eq!(got.matches(PASTE_END).count(), 1);
    assert_eq!(got.matches('\x1b').count(), 2);
    let _ = fs::remove_dir_all(&home);
}
