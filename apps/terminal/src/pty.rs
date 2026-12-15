//! Shells on ConPTY through portable-pty. A tab is one shell. Output goes to
//! the window as the `pty-output` event; input is only what the person types.

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
struct Output {
    id: u32,
    data: String,
}

struct Tab {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

#[derive(Default)]
pub struct Sessions {
    next: Mutex<u32>,
    tabs: Mutex<HashMap<u32, Tab>>,
}

/// Picks the shell: pwsh.exe on PATH, else pwsh.exe under ProgramFiles, else
/// powershell.exe. The caller passes the PATH and ProgramFiles values.
pub fn choose_shell(path: Option<&str>, program_files: Option<&str>) -> PathBuf {
    if let Some(path) = path {
        for dir in path.split(';').filter(|d| !d.is_empty()) {
            let candidate = Path::new(dir).join("pwsh.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    if let Some(pf) = program_files {
        let candidate = Path::new(pf).join("PowerShell").join("7").join("pwsh.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("powershell.exe")
}

fn start_folder(folder: Option<String>) -> Option<PathBuf> {
    folder
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .filter(|p| p.is_dir())
}

/// Splits bytes into the longest valid UTF-8 prefix, lossy where bytes are
/// bad, and the incomplete tail of a character cut by the chunk edge.
fn decode_chunk(buf: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(buf) {
            Ok(s) => {
                out.push_str(s);
                buf.clear();
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                out.push_str(&String::from_utf8_lossy(&buf[..good]));
                match e.error_len() {
                    Some(n) => {
                        out.push('\u{fffd}');
                        buf.drain(..good + n);
                    }
                    None => {
                        buf.drain(..good);
                        return out;
                    }
                }
            }
        }
    }
}

impl Sessions {
    pub fn spawn(
        &self,
        app: AppHandle,
        folder: Option<String>,
        cols: u16,
        rows: u16,
    ) -> Result<u32, String> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())?;
        let shell = choose_shell(
            std::env::var("PATH").ok().as_deref(),
            std::env::var("ProgramFiles").ok().as_deref(),
        );
        let mut cmd = CommandBuilder::new(shell);
        if let Some(dir) = start_folder(folder) {
            cmd.cwd(dir);
        }
        let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        let id = {
            let mut next = self.next.lock().map_err(|e| e.to_string())?;
            *next += 1;
            *next
        };
        self.tabs.lock().map_err(|e| e.to_string())?.insert(
            id,
            Tab {
                master: pair.master,
                writer,
                child,
            },
        );

        std::thread::spawn(move || {
            let mut raw = [0u8; 8192];
            let mut pending: Vec<u8> = Vec::new();
            loop {
                match reader.read(&mut raw) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending.extend_from_slice(&raw[..n]);
                        let data = decode_chunk(&mut pending);
                        if !data.is_empty() && app.emit("pty-output", Output { id, data }).is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });
        Ok(id)
    }

    pub fn write(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let mut tabs = self.tabs.lock().map_err(|e| e.to_string())?;
        let tab = tabs.get_mut(&id).ok_or("no such tab")?;
        tab.writer.write_all(data).map_err(|e| e.to_string())?;
        tab.writer.flush().map_err(|e| e.to_string())
    }

    pub fn resize(&self, id: u32, cols: u16, rows: u16) -> Result<(), String> {
        let tabs = self.tabs.lock().map_err(|e| e.to_string())?;
        let tab = tabs.get(&id).ok_or("no such tab")?;
        tab.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())
    }

    pub fn kill(&self, id: u32) {
        if let Ok(mut tabs) = self.tabs.lock() {
            if let Some(mut tab) = tabs.remove(&id) {
                let _ = tab.child.kill();
            }
        }
    }

    pub fn kill_all(&self) {
        if let Ok(mut tabs) = self.tabs.lock() {
            for (_, mut tab) in tabs.drain() {
                let _ = tab.child.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_pwsh(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("pwsh.exe"), b"").unwrap();
    }

    #[test]
    fn pwsh_on_path_wins() {
        let t = tempfile_dir("path");
        let bin = t.join("bin");
        fake_pwsh(&bin);
        let pf = t.join("pf");
        fake_pwsh(&pf.join("PowerShell").join("7"));
        let path = format!("C:\\nowhere;{}", bin.display());
        let got = choose_shell(Some(&path), Some(pf.to_str().unwrap()));
        assert_eq!(got, bin.join("pwsh.exe"));
    }

    #[test]
    fn pwsh_in_program_files_is_next() {
        let t = tempfile_dir("pf");
        let pf = t.join("pf");
        fake_pwsh(&pf.join("PowerShell").join("7"));
        let got = choose_shell(Some("C:\\nowhere"), Some(pf.to_str().unwrap()));
        assert_eq!(got, pf.join("PowerShell").join("7").join("pwsh.exe"));
    }

    #[test]
    fn windows_powershell_is_the_fallback() {
        let t = tempfile_dir("none");
        let got = choose_shell(Some("C:\\nowhere"), Some(t.to_str().unwrap()));
        assert_eq!(got, PathBuf::from("powershell.exe"));
        assert_eq!(choose_shell(None, None), PathBuf::from("powershell.exe"));
    }

    #[test]
    fn a_character_cut_by_the_chunk_edge_waits_for_its_tail() {
        let bytes = "a\u{e9}".as_bytes(); // 61 c3 a9
        let mut buf = bytes[..2].to_vec();
        assert_eq!(decode_chunk(&mut buf), "a");
        buf.push(bytes[2]);
        assert_eq!(decode_chunk(&mut buf), "\u{e9}");
        let mut bad = vec![0x61, 0xff, 0x62];
        assert_eq!(decode_chunk(&mut bad), "a\u{fffd}b");
    }

    fn tempfile_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "terminal-test-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    #[test]
    fn a_pty_round_trip_reads_the_echo_back() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("ConPTY opens");
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.args(["/c", "echo 626"]);
        let mut child = pair.slave.spawn_command(cmd).expect("cmd.exe starts");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        // ConPTY asks for the cursor position (ESC [ 6 n) and waits; xterm.js answers it in the app.
        let mut writer = pair.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = String::new();
        while Instant::now() < deadline && !seen.contains("626") {
            if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) {
                let text = String::from_utf8_lossy(&chunk);
                if text.contains("\x1b[6n") {
                    writer.write_all(b"\x1b[1;1R").unwrap();
                }
                seen.push_str(&text);
            }
        }
        let _ = child.kill();
        assert!(seen.contains("626"), "no echo in {seen:?}");
    }
}
