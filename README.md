# 626 Labs Agent

A small always-on app for Windows (in the tray) and macOS (in the menu bar) that holds an outbound connection to the Lab and runs a few safe actions on the machine: show a notification, ask a question, show a report, open a file in an allowed folder, and open a terminal at a folder. With Terminal 626, it also runs a command or a recipe, but only after you approve it at the machine or on your phone. It never listens on a network port. Built with Tauri 2.

**Terminal 626** is the terminal window of this repo. It runs alone as a plain terminal. With the Agent installed, it is the connected one. Its name was 626 Labs Terminal up to version 0.16.0.

On macOS, you build it from source. It is not yet signed or released.

## Use

[docs/guide.md](docs/guide.md) takes you from the install to an agent that opens Terminal tabs with tasks, which you approve at the machine or from your phone.

- [docs/mac-parity.md](docs/mac-parity.md): what the macOS build does, what differs and what was not checked.
- [docs/plain-and-connected.md](docs/plain-and-connected.md): what the Terminal does with no Agent.

## Build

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
