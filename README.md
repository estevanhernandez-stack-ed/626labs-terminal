# Terminal 626

A Windows terminal for running coding agents and showing them on a stream. Free, open source and signed.

![Terminal 626 on air: a WORKING badge, a release meter at 3 of 5, and message cards from Builder and Host](https://626labs.dev/assets/terminal-626/stage.png)

*The real app playing a made-up session.*

- **See which tab needs you.** A tab shows whether its session is working, done or waiting for an answer.
- **Read beside the shell.** Markdown opens in a panel, with tables and Mermaid diagrams. You can edit it and send lines to the tab's prompt.
- **Hide private text on a stream.** Broadcast mode (Ctrl+Shift+B) masks paths, addresses, keys and the names you list before they are drawn.
- **Show a session people can follow.** On air, the Stage shows Claude Code's messages as large cards.

Before you go live, add your names to the list and do a test run. The [product page](https://626labs.dev/terminal-626/) has the steps and the limits.

## Install

1. Download [`626Labs.Agent-win-Setup.exe`](https://github.com/estevanhernandez-stack-ed/626labs-terminal/releases/latest/download/626Labs.Agent-win-Setup.exe) and run it. It needs Windows 11 and no admin rights. 626Labs LLC signs it.
2. Open **Terminal 626** from the Start menu. To start in a folder, right-click the folder and choose **Open in 626 Terminal**.

Setup also installs the 626 Labs Agent, which starts when you sign in and keeps both programs updated. You need no account to use the terminal.

On macOS, you build it from source. It is not yet signed or released.

## The 626 Labs Agent

The Agent is a small app in the Windows tray or the macOS menu bar. It connects your machine to the Lab, the 626Labs server, if you enroll it with a 626Labs dashboard account. Accounts are not open to the public right now. Until you enroll, it sends the Lab nothing.

On an enrolled machine, it can show a notification, ask a question, show a report, open a file in an allowed folder and open a terminal at a folder. It also runs a command or a recipe in Terminal 626, but only after you approve it at the machine, on your phone, or ahead of time for a set period. It never listens on a network port.

## Docs

- [docs/guide.md](docs/guide.md): from the install to an agent that opens tabs with tasks you approve. It needs a dashboard account.
- [docs/plain-and-connected.md](docs/plain-and-connected.md): what the Terminal does with no Agent.
- [docs/mac-parity.md](docs/mac-parity.md): what the macOS build does, what differs and what was not checked.

## Build

Both programs are built with Tauri 2.

### Windows

Requires Rust 1.88 or newer and the WebView2 runtime (included in Windows 11).

```
cargo build
cargo test
cargo run -p agent
```

Before committing, run `cargo fmt --all --check` and `cargo clippy --all-targets -- -D warnings`. Install the pre-commit secret scan once per clone:

```
powershell -ExecutionPolicy Bypass -File .claude/hooks/install.ps1
```

### macOS

Requires Rust 1.88 or newer and the Xcode command line tools.

```
cargo build --workspace
cargo test --workspace
bash scripts/build-mac.sh
bash scripts/smoke-mac.sh
```

`scripts/build-mac.sh` makes `Terminal 626.app` in `target/package-mac/`. It does not open or install it. `scripts/smoke-mac.sh` builds the debug Terminal and shows its window for a few seconds with a temporary `HOME`. It does not come to the front, press a key or use the clipboard. Close a Terminal that is already open first. With `--full`, it takes the keyboard and the clipboard for a few seconds.

See `CLAUDE.md` for the ground rules.

## License

MIT. See `LICENSE`.
