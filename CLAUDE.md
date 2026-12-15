# CLAUDE.md

The 626 Labs Agent: a small always-on Windows tray app (Tauri 2). It holds an outbound connection to the Lab and runs five safe actions on this machine: `showNotification`, `askUser`, `openFile` (allowed folders, or approved at the machine), `openTerminal` (Windows Terminal at a folder, nothing typed) and `showReport` (a Markdown report in the Agent's own window). The goal: use VS Code less and this Terminal more.

## Ground rules

These are not negotiable. Each exists because the repo is public and the Agent acts on a real machine.

1. **Employer machines are never enrolled or targeted.** work-mac stays out entirely.
2. **No key, token or code goes in the repo, a log, a settings file or chat.** The machine key lives in Windows Credential Manager.
3. **Outbound only.** Nothing listens on a network port.
4. **The sender of a command is the one the Lab stamps from the caller's key or grant.** The Agent checks that against its local policy and ignores any name in the payload.
5. **Path checks happen before any filesystem touch.** Refuse network (UNC) paths, `\\?\` and device paths, and anything that resolves outside an allowed folder through a symlink or junction.
6. **Notification and question text is plain text.** No links, no markup.
7. **Files live under `%USERPROFILE%\.626labs\agent\`, not AppData.** AppData writes are virtualized in MSIX packages (learned in Sanduhr). JSON on disk is camelCase.
8. **Each task lands as its own PR with tests.** Merges and production deploys wait on the owner's word.

## Repo map

- `apps/agent/`: the Tauri 2 app. `src/lib.rs` builds the app, `src/paths.rs` resolves the Agent home folder, `src/tray.rs` is the tray menu (Status, Missed, Sessions, Stop all sessions, Reports, Settings, the update item, Quit), `src/startup.rs` writes the per-user Run key, `src/policy.rs` is policy.json (senders by Lab stamp `oauth` and `agent`, allowed folders; path text is checked before any disk access, then links are resolved), `src/identity.rs` is the Ed25519 key (seed in Credential Manager via keyring, never on disk; signatures pinned to a Node vector), `src/enrollment.rs` is the start/finish calls and machine.json, `src/enroll_flow.rs` runs it for the Status view, `src/machine_call.rs` signs each call to `/machines/call/{tool}` (signature pinned to a Node vector), `src/connection.rs` is the loop (poll 3 s, heartbeat 30 s, backoff with jitter, 403 means revoked, the last 500 finished ids in finished.json), `src/actions.rs` checks every command (stamped sender against policy, then args: plain text, paths through policy.rs, then the folder check, where a path outside can open the approval bar) before `src/desktop.rs` acts (toasts, ShellExecute only for document and image types, VS Code's own Code.exe, `wt.exe -d .` with the folder as working directory), `src/question.rs` holds the one question the window shows (free text, or a button question whose toast body was clicked; buttons answer by index; a free-text question closes at 50 s, but the first keystroke moves that once to `TYPING_HOLD`, 75 s from receipt, so fetch (3 s) + hold + report (5 s) stays at least 7 s under the Lab's 90 s lease (the Lab pins the same sum); the window shows a countdown in the last 15 s and keeps typed text read-only when time runs out), `src/question_toast.rs` builds button questions on WinRT with a tag (removed when the question ends; the whole group cleared on start, so no dead button stays up; a body click moves the buttons to the window, or puts the toast back when the window is busy), `src/updater.rs` checks the GitHub release 2 min after start and every 6 h, downloads only (Velopack checks SHA-256 against the feed), installs at the next start or from the tray item "Restart to install", and does nothing on a dev build, `src/approval.rs` is the approval bar's prompt text, wait (45 s, 70 s when away, inside the Lab's 90 s lease), choice and cap (3 a minute per sender kind); only a real path outside the allowed folders can prompt, for openFile and openTerminal, never on a damaged policy; an action turned off in Settings stays off with no prompt, `src/missed.rs` is missed.json (the last 20 questions and approval prompts nobody answered: sender, question and options, or action and repo name, never a path; a typed draft stays in memory only); a miss shows one tagged toast that opens the Missed view, the tray item reads "Missed (N)", a missed question can be answered from that view for 23 h 55 min (checked against the entry: still missed, a question, one of its choices when it had some, 1 to 1000 characters of plain text) and goes to the Lab's signed `late_answer`, which keeps the original `[no response]` and adds the answer beside it; the Lab's error text never reaches the window, and a missed approval offers Dismiss only, never a late grant, `src/approval_history.rs` keeps the last 50 choices in approvals.json for the Status view (repo name, never a path), `src/report.rs` is showReport: limits (120-character title, 256 KB), Markdown to HTML with pulldown-cmark (raw HTML escaped, links as words plus the address, images as their alt words, Mermaid blocks as escaped source) then the ammonia allowlist, and the reports folder (last 20, re-rendered on each open), `ui/report.js` draws the Mermaid blocks with the bundled `ui/vendor/mermaid.min.js` (12.4.1, SHA-256 pinned in a test; strict mode, no HTML labels, links stripped from the SVG, at most 20 diagrams of 50,000 characters), `src/sessions.rs` starts Remote Control sessions (`claude remote-control --spawn session`) from the window only, never from the Lab: the folder must pass the path checks and hold `.git`, `claude.exe` is found in the user install or an absolute PATH folder, every argument is fixed or from a list, at most 4 run at once; the launcher calls `CreateProcessW` itself with no standard handles (Rust's `Command` passes the parent's, and `claude` then has no terminal and exits "Workspace not trusted"), suspended, in a kill-on-close Job Object, so quitting the Agent ends every session; sessions.json keeps the last 20 starts, names and times only; with "Send replies as reports" a session gets a random token (memory and the child's `AGENT_REPORT_TOKEN` only, never on disk) and `sessions\<id>\settings.json` (the exec-form Stop hook plus `autoCompactEnabled`, removed when the session ends and at Agent start), passed with `--settings` as the one quoted argument; a 1 s inbox pass in lib.rs shows a drop only with a running session's id and token (constant-time), deletes every file it reads, and saves it as report `session-<id>` with a per-session tagged toast (6 a minute); the Sessions view (`ui/sessions.js`) and the tray (Sessions with the running count, Stop all sessions) drive it, and a 5 s watcher logs sessions that end on their own, `src/report_toast.rs` is the New report toast (the last 20 kept alive so a click opens the report window), `src/settings.rs` checks and saves policy.json from the Settings window and from Always allow (the only writer; folders must exist, not be a link, and not be too broad: a drive, the profile or a folder holding it, AppData, a dot folder of the profile, system folders), `src/activity_log.rs` is the rotating log (kind and id only, by type, so a payload cannot reach it), `ui/` is the static window (views by URL hash; no inline script, the CSP blocks it; inline style is allowed for Mermaid's SVG; 626 Labs colour tokens in style.css, brand fonts not bundled), `tauri.conf.json` and `capabilities/` hold the Tauri config.
- `apps/agent/src/main.rs` runs Velopack's install, update and uninstall hooks before anything else, then exits early in hook mode (`--session-report <id>`, see `src/session_inbox.rs`: a session's Stop hook drops the reply, the id and the session token in `inbox\`, prints nothing, exits 0; no window, no tray, nothing from the hook input used as a path); the uninstall hook removes the Run key value and the toast sender, and keeps the Agent home and the machine key.
- `scripts/build-release.ps1`: builds into `target/package/` and packs with vpk. The packId `626Labs.Agent` is frozen: Velopack installs to `%LOCALAPPDATA%\626Labs.Agent\`, and a new id is a different app.
- `.claude/hooks/`: pre-commit secret scan and its installer.
- `.github/workflows/ci.yml`: CI. `.github/workflows/release.yml`: the signed release on a `v*.*.*` tag.

## Commands

Run from the repo root. In Git Bash, `cargo` may fail with "Permission denied": use PowerShell.

- Build: `cargo build`
- Test: `cargo test`
- Format check: `cargo fmt --all --check`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Run: `cargo run -p agent`
- Pack (unsigned, local test only): `pwsh scripts/build-release.ps1 -Version <Cargo version>`. Needs vpk at the version pinned in release.yml.
- Install the secret-scan hook (once per clone): `powershell -ExecutionPolicy Bypass -File .claude/hooks/install.ps1`

The frontend is static files in `apps/agent/ui/`. It has no build step, so no Tauri CLI or Node is needed for dev builds.

## CI

CI runs on GitHub-hosted `windows-latest`. Never point this public repo at the Dunder self-hosted runners.

## Releases

- Push a tag `vX.Y.Z` that equals the version in `apps/agent/Cargo.toml`. The release job makes a draft GitHub Release; publish it by hand.
- Signing is Azure Artifact Signing for 626Labs LLC. The job logs in to Azure with OIDC from the `release` environment (only main and `v*` tags may use it). No secret is stored; the IDs are environment variables.
- The job fails if agent.exe, Update.exe or Setup.exe is unsigned or signed by anyone else.
- The velopack crate and the vpk CLI stay on the same version (1.2.161).
