# 626 Labs Agent

A small always-on Windows tray app that holds an outbound connection to the Lab and runs a few safe actions on the machine: show a notification, ask a question, open a file in an allowed folder, and open Windows Terminal at a folder. It never listens on a network port and never types into a terminal. Built with Tauri 2.

## Use

[docs/guide.md](docs/guide.md) takes you from the install to an agent that opens Terminal tabs with tasks, which you approve at the machine or from your phone.

## Build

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

See `CLAUDE.md` for the ground rules.

## License

MIT. See `LICENSE`.
