# Run List: mac-port

Shared rules for every item.

- The repo CLAUDE.md ground rules hold. JSON on disk is camelCase. Nothing listens on a network port.
- **This Mac is an employer machine.** Never enroll it. Never call the Lab. Never start the Agent's connection loop. Never write to the real `~/.626labs`, the real Keychain or the real `~/Library/LaunchAgents`: tests use a temp folder and a fake store. A test that needs the real Keychain or a real notification is `#[ignore]` and is not run here.
- **Windows does not change.** Do not edit a line that compiles on Windows unless the item needs it. When shared code must change, Windows behaviour stays the same, and the report names each such change. New Mac code goes behind `#[cfg(target_os = "macos")]` or `#[cfg(unix)]`; Windows code stays behind `#[cfg(windows)]`. Nobody can build Windows on this Mac, so Windows CI is the proof at the push step.
- Run cargo with `export PATH="$HOME/.cargo/bin:$PATH"`. Every item's check is `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` and `SCAN_ALL=1 bash .claude/hooks/pre-commit-secret-scan.sh` at the workspace root, plus the item's own checks.
- A new dependency is target-specific (`[target.'cfg(target_os = "macos")'.dependencies]` or `cfg(unix)`), well known, and named in the report with its version. No dependency for a thing that 30 lines of code can do.
- Each item updates the repo CLAUDE.md repo map for what it adds: change a file's bullet in place, add a new file as its own bullet. Write as the file is written: short plain sentences, no em-dashes.
- One commit for each item, conventional style (`feat(terminal): ...`, `feat(agent): ...`), staged by explicit path.

## The Terminal on macOS (merge)

- [ ] **1. The workspace builds and tests on macOS, with a macOS CI job**
  Spec ref: `brief.md > Done when, line 1`
  What to build: Make `cargo build`, `cargo test --workspace`, clippy with `-D warnings` and `cargo fmt --all --check` pass on macOS with no change in behaviour on Windows. Today two things stop the build: `apps/agent/src/updater.rs` uses `velopack`, a Windows-only dependency, and `apps/terminal/src/agent_link.rs` has imports that only Windows uses. Gate them. Tests that assert Windows path forms or Windows programs get `#[cfg(windows)]`; do not delete or weaken one. Code that only Windows calls today may take `#[cfg_attr(not(windows), allow(dead_code))]` with a comment that names the later item that removes it. `apps/agent/src/paths.rs` reads `USERPROFILE`: on Unix read `HOME` (the Agent home is `~/.626labs/agent`), and do the same wherever the Terminal reads the profile. Add a job `rust-macos` to `.github/workflows/ci.yml` on GitHub-hosted `macos-latest` (format, clippy, build, test); the Windows job stays as it is. Add a "macOS" part to the Commands section of CLAUDE.md.
  Acceptance: Done when the four workspace checks pass on this Mac; the count of tests that run on macOS and the count gated to Windows are in the report; `git diff` shows no change inside a `#[cfg(windows)]` item's body; `ci.yml` has the macOS job and the Windows job is byte for byte the same.
  Verify: Run the four workspace checks. Run `git diff main -- .github/workflows/ci.yml` and confirm the Windows job did not change.
  Stop class: go

- [ ] **2. Tabs run zsh, bash, fish and PowerShell on a Unix pty**
  Spec ref: `CLAUDE.md > apps/terminal > src/pty.rs, src/host.rs`
  What to build: The Mac form of `pty.rs`. `list_shells` on Unix lists only the shells found here, from a fixed table and never from a path the page sends: zsh (`/bin/zsh`), bash (`/bin/bash`), fish and PowerShell 7 (`pwsh`) when found in `/opt/homebrew/bin`, `/usr/local/bin` or an absolute PATH folder. The default is the user's login shell when it is in the list, else zsh. A shell starts as a login shell (`-l`), because an app started from Finder has no shell PATH. The tab's shell gets `TERM=xterm-256color`, the three names the Windows tab gets (`TERM_PROGRAM`, `TERM_PROGRAM_VERSION`, `COLORTERM`), and `LANG=en_US.UTF-8` only when `LANG` and `LC_ALL` are both unset; `TERM_SESSION_ID` and the iTerm and Apple Terminal names do not reach it. Closing a tab or the window ends the shell and its process group (SIGHUP, then SIGKILL after a short wait). `pick_approval_shell` on Unix returns zsh, else bash, never fish or pwsh. `host.rs` on Unix says `unix` (a real pty passes every sequence on, so the page uses the grapheme widths and allows pictures, as on the newer console host). Tests: the shell list from fake folders, the default, the environment, the approval shell, and a pty round trip (`/bin/sh -c 'printf 626'`, read "626" back, then the exit event).
  Acceptance: Done when `cargo test -p terminal` on macOS runs the new tests green; a round-trip test spawns a real shell on a pty and reads its output; every Windows test in `pty.rs` is unchanged behind `#[cfg(windows)]`; `cargo run -p terminal` opens a window with a live zsh prompt (state in the report whether you saw it, and how).
  Verify: Run the workspace checks; `cargo test -p terminal pty`.
  Stop class: go (depends on 1)

- [ ] **3. A debug-only smoke run proves a tab in the macOS window**
  Spec ref: `brief.md > Done when, line 2`
  What to build: No tool drives a WKWebView from outside, so the window needs its own proof. In debug builds only (`#[cfg(debug_assertions)]`, and no code of it in a release build), when `LABS_SMOKE_OUT` names a file in an existing folder, the page runs a fixed scenario after the first tab is ready and Rust writes one JSON result to that file, then the app exits. Scenario v1: the faces loaded; the renderer in use (WebGL or DOM); the tab's host word; type `printf 'smoke-%s\n' 626` plus Enter into the shell through the same `pty_write` path a key takes; read the line `smoke-626` back from the xterm buffer; open a second tab and close it; the tab count at the end. The scenario text is fixed in the app; the env var gives only the output path. `scripts/smoke-mac.sh` builds the debug Terminal, runs it with a temp `HOME` and `LABS_SMOKE_OUT`, waits at most 60 s, prints the JSON and exits nonzero when a step failed. Fix what the smoke run finds wrong in the window on WKWebView (fonts, WebGL, clipboard permission, CSP).
  Acceptance: Done when `bash scripts/smoke-mac.sh` exits 0 on this Mac and its JSON shows every step true; a test shows the smoke command is absent without `debug_assertions` (a `cfg` test or a compile check, said in the report); the script is in the CLAUDE.md Commands section.
  Verify: Run the workspace checks; run `bash scripts/smoke-mac.sh` and read the JSON.
  Stop class: go (depends on 2)

- [ ] **4. Mac keys, the menu, paste and attention**
  Spec ref: `CLAUDE.md > apps/terminal > Tabs, Paste, Copy, src/paste.rs, src/attention.rs`
  What to build: On macOS the window's own keys use Command: new tab Cmd+T, close tab Cmd+W, next and previous tab Ctrl+Tab and Ctrl+Shift+Tab (and Cmd+Shift+] and Cmd+Shift+[), copy Cmd+C, paste Cmd+V, the Markdown panel Cmd+Shift+M, save in the editor Cmd+S, Back and Forward in the panel Cmd+[ and Cmd+]. Ctrl+C is always the interrupt on macOS and never a copy. One pure function in `ui/main.js` maps an event to an action from the platform, which Rust tells the page once (`platform` command: `windows` or `macos`); Windows keys do not change. The app has a macOS menu bar with the standard App, Edit and Window menus so Cut, Copy, Paste and Select All work in the panel's text boxes; a menu item must not steal a key from the shell (Cmd+K and others pass through). Paste: Cmd+V sends the clipboard text to the shell as a paste; when the clipboard holds an image and no text, the Terminal sends Ctrl+V, Claude Code's key for a clipboard image on macOS. `paste.rs` on macOS asks the pasteboard which types are there and never reads the image. Attention: a new mark bounces the Dock icon once (`request_user_attention`, the informational kind), with no sound. Option is not Meta by default. Extend the smoke scenario: the page reports its platform and its key table.
  Acceptance: Done when unit tests cover the paste choice on macOS (text, image only, both, neither) with a fake pasteboard; the key table has a test or a smoke step for each action on both platforms; `bash scripts/smoke-mac.sh` exits 0; the report lists what was checked by hand and what was not.
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`.
  Stop class: go (depends on 3)

- [ ] **5. `--dir`, a second launch and the folder rules for macOS paths**
  Spec ref: `CLAUDE.md > Ground rules > 5; apps/terminal > src/folder.rs`
  What to build: The Unix form of `check_folder_text` in `folder.rs`, text only, before any disk touch: not empty, at most 1024 characters, no control character, absolute (starts with `/`), no `..` part, no `//` at the start, not under `/dev`, `/proc` or `/Volumes/` of a network mount (the mount check comes after the text check and uses `statfs`: a folder on a file system that is not local is refused as a network folder). `~` is not expanded: a path that starts with `~` is refused as not absolute. Then the folder must exist and be a directory, as on Windows. The refusal texts are the same words, with `/Users/you/Projects` as the example of a full path on macOS. A refused `--dir` shows the plain message and the first tab opens in the home folder. Single instance and the second launch with `--dir` work as on Windows. The tab title is the folder's last segment. Tests for every refused shape and for a link that leads to a real folder.
  Acceptance: Done when `cargo test -p terminal folder` passes on macOS with a test for each refusal; the Windows tests are unchanged behind `#[cfg(windows)]`; the smoke scenario opens with `--dir` at a temp folder and reports the tab's folder; a second run of the binary with `--dir` while the first runs adds a tab (smoke step or a hand check named in the report).
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`.
  Stop class: go (depends on 4)

- [ ] **6. The Markdown panel reads macOS paths**
  Spec ref: `CLAUDE.md > apps/terminal > src/doc.rs, src/browse.rs, src/paths.rs, src/pick.rs, src/web.rs`
  What to build: The Unix forms of the panel's rules. `doc.rs`: the path's text is checked with the folder rules of item 5 plus the file rules (type `.md`, `.markdown` or `.mmd`; no name that ends in a dot or a space; `.` and `..` worked out on the text; a relative path is read from the tab's folder), then links are resolved and the real file is checked again (type, on a local file system, a regular file, at most 2 MB, UTF-8 with no zero byte); a link inside a file must stay under the tab's folder, or under the file's own folder when the file is elsewhere. `browse.rs`: the file list with the same limits, links not followed, `.git`, `node_modules` and `target` not entered. `paths.rs`: find `/abs/x.md`, `./x.md`, `docs/x.md` and `~/x.md` in a line of output (text only; `~/` is the one place where the home folder is put in, by Rust, before the same checks), never a web address. `ui/paths.js`: Cmd+click opens a path on macOS. `pick.rs`: the macOS open panel for the MD button (it gives a path only, and `doc::open` checks it like any other). `web.rs`: a web link that passed the panel's confirm opens with `/usr/bin/open` and the address as one argument, no shell; the address must still equal the plain form letter for letter. Tests for each rule; no test opens a real address.
  Acceptance: Done when `cargo test -p terminal` passes on macOS with the panel's rules covered (each refusal, the link rules, the limits); the smoke scenario opens a temp `.md` file with a heading, a link to a second file and a Mermaid block, and reports the heading text, that the link has `data-file`, and that the diagram drew; Windows tests unchanged.
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`.
  Stop class: go (depends on 5)

- [ ] **7. Editor save, Quote to tab and `mdv` on macOS**
  Spec ref: `CLAUDE.md > apps/terminal > src/edit.rs, src/quote.rs, src/mdv.rs`
  What to build: `edit.rs` on Unix: the same save (every open check again, write only when the bytes on disk still have the starting SHA-256, a new file made with create-new beside the real one, one rename), and the new file gets the old file's permission bits before the rename; extended attributes are not kept, and the module comment says so. `quote.rs`: confirm that `| ` at the start of a line runs nothing in zsh, bash and fish (a test runs each shell that is found with one quoted line and checks that the marker command did not run), and that bracketed paste works on the Unix pty. `mdv.rs` on Unix: one fixed script `mdv` in `~/.626labs/terminal/bin` (mode 0755, written when missing or different, never through a link), that folder at the end of each tab's `PATH`, the tab's number in `LABS_TERMINAL_TAB` and this Terminal's path in `LABS_TERMINAL_EXE`; the script starts `"$LABS_TERMINAL_EXE" --md "$1" --tab "$LABS_TERMINAL_TAB"` and nothing else. Window close with unsaved text asks, as on Windows.
  Acceptance: Done when tests cover the save on Unix (changed on disk, permission bits kept, link refused, create-new), the `mdv` script's exact bytes and mode, and the quote marker in each shell found; the smoke scenario edits the temp file, saves, and reports the bytes on disk; Windows tests unchanged.
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`.
  Stop class: go (depends on 6)

- [ ] **8. A local `626 Labs Terminal.app`**
  Spec ref: `brief.md > Inferred, the Mac package`
  What to build: `scripts/build-mac.sh` makes `target/package-mac/626 Labs Terminal.app` from a release build of the Terminal, for the host architecture, signed ad hoc only (`codesign -s -`), for local use. Use the Tauri CLI at a pinned version (installed with `cargo install tauri-cli --version <pin> --locked`), or a short script that writes the bundle by hand; choose one and say why in the report. The bundle has an `Info.plist` (identifier `com.626labs.terminal`, the version from Cargo, `LSMinimumSystemVersion` 13.0, document types for a folder and for `.md`, `.markdown`, `.mmd` with the rank Alternate so the Terminal never becomes the default app for Markdown), an `.icns` made from `apps/terminal/icons/icon.png`, and the hardened-runtime entitlements file that the release job will use later (kept in `packaging/mac/`, with only what xterm's WebAssembly needs). Nothing is uploaded, notarized or installed in `/Applications`.
  Acceptance: Done when `bash scripts/build-mac.sh` makes the bundle; `codesign --verify --deep` passes on it; `plutil -lint` passes on its Info.plist; a test or the script checks the plist's identifier, version and document types; the bundle starts (`open -n` with the smoke env, or a hand check named in the report).
  Verify: Run the workspace checks; run `bash scripts/build-mac.sh`, then `codesign --verify --deep --verbose=2 "target/package-mac/626 Labs Terminal.app"`.
  Stop class: go (depends on 7)

- [ ] **9. Open a folder or a Markdown file from Finder**
  Spec ref: `CLAUDE.md > apps/agent > src/shell_menu.rs; crates/shellext` (the Windows entry points)
  What to build: The Mac forms of "Open in 626 Terminal". A folder dropped on the Dock icon or opened with `open -a "626 Labs Terminal" <folder>` opens a tab there; a `.md`, `.markdown` or `.mmd` file opened with the app opens a tab at the file's folder with the file in the panel. Both come in through Tauri's opened-URLs event and go through the same checks as `--dir` and `--md` (a `file:` address only, turned into a path by Rust, then the text rules). A Services entry "New 626 Terminal Tab Here" for a folder in Finder (`NSServices` in the Info.plist plus the handler); if the handler cannot be made to work in this item, leave the plist entry out, and say so in the report. Several items at once: each folder opens a tab, at most 8.
  Acceptance: Done when unit tests cover the address-to-path rule (a `file:` address with percent escapes, a web address refused, a network path refused); with the bundle from item 8, `open -a` on a temp folder adds a tab and `open -a` on a temp `.md` shows it (smoke steps or hand checks named in the report); the Windows entry points are unchanged.
  Verify: Run the workspace checks; `bash scripts/build-mac.sh`; the two `open -a` checks.
  Stop class: go (depends on 8)

- [ ] **25. Source-pin tests run on every platform, and the Windows side is type-checked** (added during the run, runs after item 7)
  Spec ref: `CLAUDE.md > Checks`
  What to build: Item 7's worker found that 6 tests in `doc/tests.rs` and `edit/tests.rs` fail: they pin exact page or Rust source text that items 4 to 6 changed, and their modules are gated `#[cfg(all(test, windows))]`, so no macOS check ran them. Every test that only reads source text (`include_str!`) moves out from under a Windows gate into a module that runs on every platform, so `cargo test` on macOS runs it. Each failing pin is settled: the pin is updated to the new text when the new text keeps the rule the test names, or the code goes back when it does not. Then try a type check of the Windows target from this Mac (`cargo check --workspace --all-targets --target x86_64-pc-windows-msvc`), with no admin tool; if it cannot run, say why.
  Acceptance: Done when no test that only reads source is under a Windows gate; `cargo test --workspace` on macOS runs them and passes; each changed pin is listed with the rule it keeps; the Windows type check ran clean, or the report says what stopped it.
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`.
  Stop class: go (depends on 7)

## The Agent on macOS (held for the walkthrough)

- [ ] **10. The Agent-Terminal pipe on macOS, current user only**
  Spec ref: `CLAUDE.md > crates/pipe`
  What to build: `crates/pipe/src/unix.rs`, the Unix transport with the same public shape as `win.rs` (`Server::bind`, `serve`, `connect_client`, a stream with a read timeout, `sibling_exe`, `same_path`), so the two apps call one name on both platforms (a `transport` alias in `lib.rs`). A Unix domain socket at `~/.626labs/agent/pipe.sock`: the folder is made 0700 and must be owned by the user and not be a link; the socket is 0600; a second server on the name fails while the first is alive (a lock file held with `flock`, and a stale socket of a dead server is removed only under that lock). Each side checks the peer: the same user id (`getpeereid`), then the peer's process id (`LOCAL_PEERPID`) and its program path (`proc_pidpath`), which must be the expected program in the caller's own folder (canonical paths; in the bundle of item 8 the Agent accepts only the Terminal of the same bundle, and the Terminal only the Agent of the same bundle; the rule is one function with tests). A refused peer is dropped and logged as a fixed word (`peer`, `handshake`, `version`), never a path. Hello and Welcome with the same version within 5 s. At most 4 clients. Wire `agent_link.rs` and `pipe_hub.rs` to the transport on macOS (`terminal_exe_beside`, `ensure_terminal`).
  Acceptance: Done when `cargo test -p pipe` on macOS covers: a server and a client in one process exchange hello and welcome on a temp socket; a second server on the name fails; a socket folder with wrong mode or owner is refused; a peer with the wrong program path is refused with the word `peer`; the stale-socket rule. `win.rs` is unchanged.
  Verify: Run the workspace checks; `cargo test -p pipe`.
  Stop class: hold (access gating: who may talk to the Agent locally)

- [ ] **11. The Agent's path rules and Settings for macOS folders**
  Spec ref: `CLAUDE.md > Ground rules > 5; apps/agent > src/policy.rs, src/settings.rs, src/paths.rs`
  What to build: The Unix form of `check_path_text` in `policy.rs` (the same rules as item 5, shared in one place if a crate both apps use can hold them without a change on Windows; otherwise the same text in both, with a test that pins the two to one table of cases), `place_path` and `check_path` on Unix (text first, then links resolved, then inside an allowed folder; a link that leads outside is refused; a file system that is not local is refused). `default_for` on macOS allows nothing until the person adds a folder in Settings, unless the Windows default has a clear Mac form (read it and say which in the report). `broad_folder_reason` on macOS refuses `/`, the home folder or a folder holding it, `~/Library`, a dot folder of the home, `/System`, `/Library`, `/usr`, `/bin`, `/sbin`, `/etc`, `/var`, `/private`, `/Applications` and `/Volumes` itself. The Agent home and each file in it are made 0700 and 0600 on Unix. Folder names compare as the file system does (case-insensitive on a default APFS volume: compare canonical paths, do not lower-case by hand).
  Acceptance: Done when `cargo test -p agent policy settings` passes on macOS with a test for every refused shape, the link that leads outside, each broad folder, and the file modes; Windows tests unchanged.
  Verify: Run the workspace checks; `cargo test -p agent policy`; `cargo test -p agent settings`.
  Stop class: hold (access gating: which folders the Agent may touch) (depends on 10)

- [ ] **12. The machine key and the phone seal keys in the Keychain**
  Spec ref: `CLAUDE.md > Ground rules > 2; apps/agent > src/identity.rs, src/phones.rs, src/pairing.rs`
  What to build: `keyring` with the `apple-native` feature for macOS only. The machine key's seed is a generic password in the login Keychain (service `626labs-agent`, account `machine-key`), and each phone's seal key is `phone-seal-<id>`, as on Windows. The store type gets a name that fits both platforms, with the Windows name kept as an alias if code outside the module uses it. Enrollment, the signed machine call, pairing and the phone answer compile and pass their vector tests on macOS (they are pinned to Node vectors: run them). The real Keychain is touched only by `#[ignore]` tests, which are not run in this run. Nothing in this item calls the Lab.
  Acceptance: Done when `cargo test -p agent` passes on macOS with the identity, enrollment, machine-call, pairing, phones and phone-answer tests running (not gated off); the report lists the `#[ignore]` Keychain tests and states they were not run.
  Verify: Run the workspace checks; `cargo test -p agent identity`; `cargo test -p agent phone`.
  Stop class: hold (auth: the machine's key) (depends on 11)

- [ ] **13. The work lane: a Mac that is local only**
  Spec ref: `brief.md > Ask, answer 1; CLAUDE.md > Ground rules > 1`
  What to build: `apps/agent/src/lane.rs`: `lane.json` in the Agent home, `{version: 1, lane: "lab" | "local"}`. No file and a `machine.json` present means `lab`, and nothing is written (an enrolled Windows machine behaves as today). No file and no `machine.json`: on macOS the Status view asks once, "Connect this Mac to the Lab" or "Keep this Mac local", and saves the answer; on Windows the first run is as today. A damaged file means `local` (the safe side) and is not rewritten. In the local lane: the enroll flow refuses with "This machine is local only."; the connection loop, the heartbeat and every signed machine call do not start; no machine key is made or read; phone pairing is off with a line that says why; the Status view and the menu bar read "Local only"; Sessions, Reports, Recipes, Settings, the Terminal link and the updater work. There is no switch in the app: the Status view says "To connect this machine to the Lab, quit the Agent, remove lane.json from the Agent home and start it again." The Lab can never change the lane. One function answers "may this code call the Lab", and each network call site asks it; a test lists the call sites.
  Acceptance: Done when tests cover: each start state (no files, enrolled, local, damaged); the enroll flow refused in the local lane; no key store call in the local lane (a fake store that fails the test on any call); no HTTP call in the local lane (a fake transport that fails the test on any call); the Windows first run unchanged. The repo guide gets a short "Work lane" part.
  Verify: Run the workspace checks; `cargo test -p agent lane`.
  Stop class: hold (access gating: whether a machine may reach the Lab) (depends on 12)

- [ ] **14. The Agent in the menu bar, and start at login**
  Spec ref: `CLAUDE.md > apps/agent > src/tray.rs, src/startup.rs, src/main.rs`
  What to build: On macOS the Agent is a menu bar app: no Dock icon (the accessory activation policy), a template icon in the menu bar with the same menu as the Windows tray (Status, Missed, Sessions, Stop all sessions, Reports, Recipes, Timed approvals, Phones, Settings, the update item, Quit), and the window shown from the menu. `startup.rs` on macOS: start at login through a LaunchAgent, `~/Library/LaunchAgents/dev.626labs.agent.plist` (`ProgramArguments` the running executable plus `--autostart`, `RunAtLoad` true, `ProcessType` Interactive, no `KeepAlive`), written by a release build as the Run key is on Windows and removed by the uninstall path; the plist text is built by a pure function with the path XML-escaped. A debug build writes nothing. The Agent's single instance works. A start with `--autostart` shows no window.
  Acceptance: Done when tests cover the plist text (a path with `&`, `<` and a space), the write and the remove in a temp folder, and that a debug build writes nothing; `cargo build -p agent` passes; the report says whether the Agent was started on this Mac (it may be started only with a temp `HOME`, a `lane.json` that says `local`, and never with a click on anything that enrolls).
  Verify: Run the workspace checks; `cargo test -p agent startup`.
  Stop class: hold (depends on 13, which is held)

- [ ] **15. The Agent acts on macOS: notifications, files, VS Code, the Terminal**
  Spec ref: `CLAUDE.md > apps/agent > src/actions.rs, src/desktop.rs, src/approval.rs, src/question.rs, src/missed.rs, src/report.rs`
  What to build: A Mac type for the desktop trait in `desktop.rs`, and the executor wired on macOS in `lib.rs` (`executor_for`), so the seven actions run their checks and then act. `showNotification`: a plain notification (title and body as text) through the User Notifications framework when the Agent runs from a bundle, and no crash when it does not. `askUser`: the question shows in the Agent's own window (brought to the front), with a notification that says a question waits; buttons on the notification come in item 22. `openFile`: `/usr/bin/open` for the same document and image types as Windows and nothing that can run; in VS Code through `open -b com.microsoft.VSCode` when the app is installed. `openTerminal`: a tab in the 626 Labs Terminal through the pipe when the Terminal is in the same bundle (start it when needed, 10 s), else `open -a Terminal <folder>`, with the same three reply texts, "Windows Terminal" read as "Terminal". Idle time for the approval wait comes from the system (`CGEventSourceSecondsSinceLastEventType`). `showReport` and the reports folder work (the report window is built as the Windows comment in `lib.rs` says; check what macOS needs). Every check in `actions.rs` stays first and unchanged.
  Acceptance: Done when the `actions.rs` tests run on macOS with fakes; new tests cover the Mac open rules (a type not on the list is refused, the argument list for each program is exact, nothing goes through a shell); the report lists what could be checked only by hand.
  Verify: Run the workspace checks; `cargo test -p agent actions`; `cargo test -p agent desktop`.
  Stop class: hold (depends on 14, which is held)

- [ ] **16. Approval tabs on macOS**
  Spec ref: `CLAUDE.md > apps/terminal > src/approval.rs, src/agent_link.rs`
  What to build: The approval gate in the Terminal on macOS: `agent_link.rs` runs on the Unix transport, and Propose, RunApproved and Withdraw drive the same state machine. An approval tab and a timed tab always run zsh, else bash (`pick_approval_shell` from item 2), as a login shell with no user rc file skipped and nothing typed before approval. `run_in_tab` writes the command and one carriage return in one write. With no shell from the list, a Propose gets Decision deny and a notice. The bar, the countdown, focus on the bar and never on Approve, the ignored scripted click and the auto-close are as on Windows. Extend the smoke scenario with a fake Agent side only if the transport's peer check lets a test server stand in; otherwise cover the flow with unit tests on the state machine and say so.
  Acceptance: Done when the `approval.rs` tests run on macOS; a test proves no byte reaches the pty before `on_run_approved`; the approval shell is zsh then bash in tests; the Windows tests are unchanged.
  Verify: Run the workspace checks; `cargo test -p terminal approval`.
  Stop class: hold (permissions: the gate before a command runs) (depends on 15)

- [ ] **17. Recipes and timed approvals on macOS**
  Spec ref: `CLAUDE.md > apps/agent > src/recipes.rs, src/timed.rs, src/propose.rs`
  What to build: `recipes.rs` on macOS: a text value is a POSIX single-quoted literal (each `'` becomes `'\''`, typographic quotes are plain characters inside single quotes and stay), and a text placeholder must stand alone after a space outside quotes, as on Windows; a value with a line end or a control character is refused. A recipe's hash includes nothing new, so a `recipes.json` moves between machines of one platform only: the file gets no platform field, and the guide says a recipe is written for the shell of its machine. `timed.rs` on macOS: a command that asks for admin is never offered a timed approval; the words are `sudo`, `doas`, `su `, `osascript` with `administrator privileges`, and `launchctl` with `bootstrap system`; the folder in the key is the canonical path as the file system gives it. `propose.rs` runs on macOS with the fake Terminal tests. Tests for the quoting run the real zsh and bash with hostile values (`'`, `;`, `$()`, backticks, `|`, `\`, a newline attempt) and check the value arrives as one argument, unchanged.
  Acceptance: Done when `cargo test -p agent recipes timed propose` passes on macOS, with the real-shell quoting tests running; the Windows quoting tests are unchanged behind `#[cfg(windows)]`.
  Verify: Run the workspace checks; `cargo test -p agent recipes`; `cargo test -p agent timed`; `cargo test -p agent propose`.
  Stop class: hold (permissions: defines what may run) (depends on 16)

- [ ] **18. A recipe's result from a zsh or bash tab**
  Spec ref: `CLAUDE.md > apps/terminal > src/shell_report.rs, shell_report.ps1; apps/agent > src/run_result.rs`
  What to build: The Unix form of the result marks: `shell_report.zsh` and `shell_report.bash`, the init for a tab whose recipe returns its result. The shell starts with its normal start files and then the init (zsh through a temp `ZDOTDIR` that sources the user's files first, or `preexec` and `precmd` hooks added after start; choose one and say why), leaves a mark when the command starts and one with the exit code at the next prompt, each with the per-tab nonce. Use an OSC sequence of our own if the Unix pty passes it in order (it has no ConPTY to reorder it), else the title, as on Windows. Every other tab starts plain. `watchResult` in `ui/main.js` reads the text between the marks as on Windows. `run_result.rs` runs on macOS. A test like `real_shells` proves order and exit codes on the real zsh and bash (0, 1, 127, a signal).
  Acceptance: Done when the real-shell test passes on macOS (`cargo test -p terminal real_shells -- --ignored --nocapture`, run here: it touches only a pty); the marks carry the nonce; a tab the person typed in sends nothing; Windows files unchanged.
  Verify: Run the workspace checks; the ignored real-shell test.
  Stop class: hold (depends on 17, which is held)

- [ ] **19. A closed Claude Code tab comes back on macOS**
  Spec ref: `CLAUDE.md > apps/terminal > src/resume.rs`
  What to build: `resume.rs` on macOS: the same rules for what is kept (one plain `claude` command with `--session-id <uuid>` outside every quote, by POSIX quoting rules on macOS; never a bypass or skip-permissions session), `terminal-tabs.json` in the Agent home, and `tab_resume` opens a zsh tab (else bash) in the checked folder and writes the fixed text `claude --resume <uuid>` plus the same permission mode. From a click in the window only.
  Acceptance: Done when the `resume.rs` tests run on macOS, with new cases for POSIX quoting (the id inside single quotes, double quotes, after a `#`, after `;`); the Windows tests are unchanged.
  Verify: Run the workspace checks; `cargo test -p terminal resume`.
  Stop class: hold (depends on 18, which is held)

- [ ] **20. Remote Control sessions on macOS**
  Spec ref: `CLAUDE.md > apps/agent > src/sessions.rs, src/session_inbox.rs`
  What to build: The Mac launcher for `sessions.rs`: `claude` is found in `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin` or an absolute PATH folder (a regular file the user owns or root owns, not writable by others); the child starts with no terminal and no standard handles that the parent holds, in its own session and process group, and every session ends when the Agent quits (the group gets SIGTERM, then SIGKILL; a watcher covers an Agent that dies, for example a pipe the child sees close, or `kqueue` on the parent; choose one and say why). The folder rule (`.git`, the path checks), the 4-session cap, `sessions.json`, the report token (memory and the child's environment only), the per-session `settings.json` with the Stop hook in exec form, and the inbox pass work as on Windows. The hook mode in `main.rs` (`--session-report <id>`) works on macOS. This is the work lane's remote reach, so it must work with `lane.json` set to `local`. No test starts a real `claude`: a fake program stands in.
  Acceptance: Done when the `sessions.rs` and `session_inbox.rs` tests run on macOS; a test starts a fake child, quits the launcher and finds the child gone; a test covers the search for `claude` with fake folders and the ownership rule; the Windows launcher is unchanged.
  Verify: Run the workspace checks; `cargo test -p agent sessions`; `cargo test -p agent session_inbox`.
  Stop class: hold (permissions: starts programs on the machine) (depends on 19)

- [ ] **21. The updater and the full Mac package**
  Spec ref: `brief.md > Ask, answer 3; CLAUDE.md > apps/agent > src/updater.rs, main.rs; scripts/build-release.ps1`
  What to build: The `velopack` crate (the same pinned version, 1.2.161) for macOS, and `updater.rs` and the hooks in `main.rs` running on macOS: check 2 min after start and every 6 h, download only, install at the next start or from the menu item, nothing on a dev build. `scripts/build-mac.sh` grows to the full package: `626 Labs Terminal.app` with the Agent as a helper app inside it (`Contents/Helpers/626 Labs Agent.app`, `LSUIElement` true, identifier `dev.626labs.agent`), or another layout if Velopack's macOS locator needs it: read how the crate finds the bundle before choosing, and write the choice and the reason in the report. The pipe's peer rule of item 10 and `terminal_exe_beside` follow the layout. `vpk pack` for macOS (the vpk version pinned in release.yml, channel `osx`, packId `626Labs.Agent`) runs unsigned for a local test if vpk installs here without admin rights; if it does not, the script stops with a plain message and the report says so. The LaunchAgent of item 14 points at the Agent inside the installed bundle. Nothing is published.
  Acceptance: Done when the workspace checks pass with the updater compiled on macOS; `bash scripts/build-mac.sh` makes the full bundle and `codesign --verify --deep` passes (ad hoc); tests cover the bundle layout rule (which program is where, from a temp tree); the report says whether `vpk pack` ran.
  Verify: Run the workspace checks; `bash scripts/build-mac.sh`.
  Stop class: hold (depends on 20, which is held)

- [ ] **22. Buttons and clicks on macOS notifications**
  Spec ref: `CLAUDE.md > apps/agent > src/question_toast.rs, src/report_toast.rs, src/missed.rs`
  What to build: The Mac form of the tagged toasts. A button question shows as a notification with one action for each choice (a category made for the question; at most the count macOS shows, and a question with more choices opens the window); an action answers by index through the same slot as the window; a click on the body moves the question to the window. The notification is removed when the question ends, and every question notification is cleared at start. A New report notification opens that report on click; the missed notification opens the Missed view. Text is plain. All of it is behind one small trait so the logic has tests without the system; the system side is the User Notifications framework through `objc2`. It needs the bundle of item 21 and the person's permission, so the live check is by hand: write the steps in the report.
  Acceptance: Done when tests with a fake notification center cover: actions map to the right index, a stale action for an ended question does nothing, the clear at start, the click routes; the build passes; the hand-check steps are in the report.
  Verify: Run the workspace checks; `cargo test -p agent question`.
  Stop class: hold (depends on 21, which is held)

- [ ] **26. The wall switch: change lanes from the menu bar** (added during the run on the owner's word, 2026-12-24 17:23)
  Spec ref: `brief.md > Second word from the owner; decisions.md > D56, D68`
  What to build: An enrolled machine that is also used for work needs the wall up during work. The menu bar item (and the Windows tray) gets one line that says the lane now ("Lab connection: on" or "Wall up: local only") and one item that changes it: "Put the wall up (local only)" or "Take the wall down (connect to the Lab)". A click writes `lane.json` and the Agent restarts itself into the new lane, because the lane stays fixed for a process (the Lab transports and the key store are built or not built once). Only a person's click in the menu or the Status view changes the lane: no action, pipe message, deep link or flag. Taking the wall down asks once in the Status view, with the caution line; putting it up asks nothing. Running sessions are told and stopped as Quit stops them. The machine record and the key are never removed by the switch. Tests: both directions from each state, the restart request, that nothing remote reaches the writer (source pin), that a wall-up start with a machine record reads no key.
  Acceptance: Done when the lane tests pass on macOS and type-check for Windows; the Agent smoke run shows the new menu ids; a Windows machine with no `lane.json` behaves as before until someone uses the switch.
  Verify: Run the workspace checks; `cargo test -p agent lane`; `bash scripts/smoke-agent-mac.sh`.
  Stop class: hold (access gating: whether a machine may reach the Lab) (depends on 22)

- [ ] **27. The Terminal alone: a plain terminal with no Agent** (added during the run on the owner's word, 2026-12-24 17:23)
  Spec ref: `brief.md > Second word from the owner; decisions.md > D69`
  What to build: The Terminal must work as a normal terminal for a person who has no Agent and no Lab account, so it can be released to everyone. With no Agent beside it and no Agent home: no Agent chrome shows (the link dot in the title bar is hidden, not "not connected"), nothing tries the pipe more than a cheap check, no file is written in the Agent home (the closed-tab list moves to the Terminal's own folder when there is no Agent home, and is read from both), no menu or text names the Lab, and every plain feature works: tabs, shells, keys, paste, folders, the Markdown panel and editor, `mdv`, quote to tab. `scripts/build-mac.sh --terminal-only` builds the bundle with no Agent helper inside. A table in `docs/` lists each feature as plain (works alone) or connected (needs the Agent). Windows: the same rules behind the same code where the code is shared; anything that would change a Windows behaviour is listed, not changed.
  Acceptance: Done when a smoke run with no Agent proves the list above (no Agent home made, no link dot, the features' steps ok), the Terminal-only bundle passes the bundle smoke step, and the plain or connected table exists.
  Verify: Run the workspace checks; `bash scripts/smoke-mac.sh`; `bash scripts/build-mac.sh --terminal-only --debug` and the bundle smoke run.
  Stop class: hold (depends on 26, which is held)

- [ ] **23. The guide, the repo map and the parity table**
  Spec ref: `brief.md > Done when, line 5`
  What to build: `docs/mac-parity.md`: one table row for each Windows feature in CLAUDE.md's repo map (Agent, Terminal, pipe, Explorer menu, package, updater, release), with the Mac state: done, done with a difference (say it), or not done (say why and what it needs), and the item of this run that did it. Read the code on the branch for each row; do not copy this list's promises. `docs/guide.md` gets a macOS part: install from the local bundle, the two lanes, the keys, Finder, recipes written for zsh, what needs a hand check. README: the build line for macOS. CLAUDE.md: the opening line says Windows and macOS, the ground rules name the Keychain and `~/.626labs/agent`, and the map is checked against the tree (each file has its bullet).
  Acceptance: Done when the parity table has a row for every bullet of the repo map; each "done" row names a test or a smoke step that proves it; the docs pass the secret scan.
  Verify: Run the workspace checks; read `docs/mac-parity.md` against `git ls-files apps crates`.
  Stop class: hold (depends on 22, which is held)

## Stopped (written up, not built)

- [ ] **24. Signing, notarization and the macOS release job**
  Spec ref: `CLAUDE.md > Releases; task-1797295891562-e91qtj95o ("Developer ID signing and notarization")`
  What to build: Nothing in this run. The write-up covers: the Developer ID Application certificate and where its key lives (never in the repo; a GitHub environment secret or a cloud signing service), the notary credentials, a `macos-latest` job in `release.yml` behind the `release` environment, `vpk pack` with the signing and notarization arguments, the entitlements file from item 8, signing the helper app inside out, the staple and its check, the release assets and the `osx` feed beside the Windows feed, and the checks the job fails on (an unsigned or wrongly signed program, a missing staple).
  Acceptance: A write-up in `report.md`.
  Verify: None.
  Stop class: stop (credentials, signing keys, a release)

## Not this run

- A Finder Sync extension (the badge and toolbar kind of Finder entry): it needs an app extension target and Xcode project that this repo does not have.
- Running a recipe from the Agent's own window in the work lane: a new feature, not parity. Named in the report as a follow-up.
- Changes to the Lab for a `macos` platform word on a machine: the server is another repo.
- The phone app, the Android widget and the machine feed page: not in the Cargo workspace.

## Numbers that changed during the run

Item 22 was started before item 21, on which it depends. The run helper could not make its worktree and parked it, and a parked item cannot start again. The four items below were filed again with new numbers and the same text. Nothing was built under the old numbers.

| Old number | New number | Item |
|---|---|---|
| 22 | 28 | Buttons and clicks on macOS notifications |
| 26 | 29 | The wall switch: change lanes from the menu bar |
| 27 | 30 | The Terminal alone: a plain terminal with no Agent |
| 23 | 31 | The guide, the repo map and the parity table |

## Items after the owner's answers (2026-12-25)

| Number | Item | Branch | State |
|---|---|---|---|
| 32 | Ground rule 1: the approved wording | `cart/mac-port--32-ground-rule-1` | merged (2026-12-27) |
| 33 | The name Terminal 626, on the Terminal alone and the full package | `cart/mac-port--33-terminal-626` | merged (2026-12-27) |
| 34 | A real open event no longer brings a quiet smoke run forward | `cart/mac-port--34-quiet-open-event` | merged (2026-12-27) |
| 35 | The caution in Status, the guide and the hand check says what ground rule 1 says | `cart/mac-port--35-rule-1-wording-in-docs` | merged (2026-12-27) |
| 36 | The signed macOS release job (item 24, built) | `cart/mac-port--36-mac-release-job` | merged (2026-12-27) |
| 37 | Hand check results: build and first run | `cart/mac-port--37-hand-check-first-run` | merged (2026-12-27) |
| 38 | Hand check results: lanes and the wall | `cart/mac-port--38-hand-check-lanes` | merged (2026-12-27) |
| 39 | The wall's words in Status and the menu, and the update line | `cart/mac-port--39-wall-wording` | merged (2026-12-27) |
| 40 | The Agent smoke run passes beside an installed Agent | `cart/mac-port--40-smoke-beside-an-install` | merged (2026-12-27) |
