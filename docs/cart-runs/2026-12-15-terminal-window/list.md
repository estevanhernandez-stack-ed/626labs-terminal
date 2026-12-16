# Run List: terminal-window

Shared rules for every item: the repo CLAUDE.md ground rules hold. Run cargo from PowerShell with `$env:PATH = "C:\Users\estev\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin;" + $env:PATH`. JSON on disk is camelCase. Nothing listens on a network port. Every item's check is `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --all --check` at the workspace root, plus the item's own checks. Each item updates the repo CLAUDE.md repo map for what it adds.

- [ ] **1. Terminal app: Tauri 2, xterm.js, ConPTY, one tab**
  Spec ref: `scope doc > Recommended architecture > Stack; MVP scope > Phase 2 bullet 1`
  What to build: A second workspace member `apps/terminal` (binary `terminal`, Tauri 2, identifier `com.626labs.terminal`, product name "626 Labs Terminal"). Static UI in `apps/terminal/ui/` with no build step, like the Agent. Vendor xterm.js 5.5.0 (`@xterm/xterm`, `xterm.js` and `xterm.css`) and `@xterm/addon-fit` 0.10.0 under `ui/vendor/`, fetched from the npm registry tarballs, each file's SHA-256 pinned in a Rust test like the Agent's Mermaid pin. A `pty` module on `portable-pty` (ConPTY): spawn a shell (pwsh.exe when found on PATH or in `%ProgramFiles%\PowerShell\7`, else powershell.exe) in a start folder, read output on a thread and emit it to the window as Tauri events, write keystrokes, resize, kill on window close. Tauri commands `pty_spawn`, `pty_write`, `pty_resize`, `pty_kill`. CSP with no inline script. 626 Labs look from the Agent's `ui/style.css` tokens (navy base, cyan and magenta, teal for primary). One tab for now.
  Acceptance: Done when `cargo build -p terminal` makes `target/debug/terminal.exe`; the window shows a live shell; tests cover the shell choice (pwsh, else powershell), the vendor SHA-256 pins, and a pty round trip (spawn `cmd.exe /c echo 626`, read "626" back) gated `#[cfg(windows)]`.
  Verify: Run the workspace checks; run `cargo test -p terminal` and confirm the pty round trip passes.
  Stop class: go

- [ ] **2. Tabs, shells, open at a folder**
  Spec ref: `scope doc > Two pieces (Terminal: tabs); MVP scope > Phase 2 bullet 1`
  What to build: Tabs in the Terminal window: new tab (Ctrl+Shift+T and a + button), close tab (Ctrl+Shift+W, and the shell ends), switch by click and Ctrl+Tab, a tab title from the folder name. A shell picker per new tab (PowerShell 7, Windows PowerShell, Command Prompt; only those found). `terminal.exe --dir <folder>` opens a tab there; the folder must be absolute, exist, be a directory, and not be a network (UNC), `\\?\` or device path, checked as text before any disk touch (copy the rules of `apps/agent/src/policy.rs` `check_path_text`, with tests). Single instance (`tauri-plugin-single-instance`): a second launch with `--dir` opens a tab in the running window. Fit addon on resize.
  Acceptance: Done when tabs open, close and switch; `--dir` opens a tab in that folder; a bad `--dir` (UNC, device, relative, missing) shows a plain message and opens no tab; unit tests cover the argument parse and every refused path shape.
  Verify: Run the workspace checks; `cargo test -p terminal`.
  Stop class: go (depends on 1)

- [ ] **3. Agent-Terminal named pipe, current user only**
  Spec ref: `scope doc > Two pieces ("They talk over a local pipe locked to the current user")`
  What to build: A workspace library crate `crates/pipe` used by both apps. Pipe name `\\.\pipe\626labs-agent-<current user SID>`. The Agent is the server: `CreateNamedPipeW` with a security descriptor that grants only the current user's SID (SDDL `D:P(A;;GA;;;<SID>)`), `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance (so another process cannot squat the name), at most 4 instances, a thread per client. On connect the Agent checks the client's process image (`GetNamedPipeClientProcessId`, `QueryFullProcessImageNameW`) equals `terminal.exe` in the Agent's own folder; the Terminal checks the server's image (`GetNamedPipeServerProcessId`) is `agent.exe` in its own folder. Frames: 4-byte little-endian length, then UTF-8 JSON, at most 1 MiB; camelCase. Messages, typed in the crate: `hello {version}` and `welcome {version}`; Agent to Terminal `openTab {folder}`, `propose {id, senderName, senderKind, folder, command, recipe?, choices, expiresAtMs}`, `runApproved {id, folder, command, label}`, `withdraw {id}`; Terminal to Agent `decision {id, choice}` with choice `once`, `1d`, `7d`, `30d` or `deny`. The Agent can start the Terminal (terminal.exe beside agent.exe, no arguments) and waits up to 10 s for `hello`. A refused client is logged with a fixed word, never its path. Nothing in this item acts on a message yet beyond hello.
  Acceptance: Done when frame encode and decode round-trip with tests (oversize, truncated and bad JSON refused); the SDDL is built from the SID and tested; on Windows an integration test makes a server and a client in one process on a test pipe name and exchanges hello and welcome; a second server on the same name fails (first-instance flag).
  Verify: Run the workspace checks; `cargo test -p pipe`.
  Stop class: hold (access gating: who may talk to the Agent locally) (depends on 2)

- [ ] **4. Approval bar in a Terminal tab**
  Spec ref: `scope doc > Remote commands, Safe default 2 ("It shows in the approval bar of that window ... nothing is typed into the shell until you approve it on that machine")`
  What to build: In the Terminal, on `propose`, open a new tab at the folder with a bar above the terminal: the sender words (plain text, set with textContent), the folder, the command or recipe title, and buttons Approve once, Approve for 1 day, 7 days, 30 days (only the ones in `choices`), and Deny. A countdown to `expiresAtMs`. Nothing is written to the pty before a decision; the bar sends `decision` and waits for the Agent. On `runApproved` (sent by the Agent after it records the decision, or straight away for a live timed approval), write the command and Enter to that tab's pty, and show "Approved once" or "Approved until <date>" in the bar. On `withdraw` or expiry, the bar reads "Expired, not run" and the tab stays empty. The Terminal connects to the Agent's pipe at start and reconnects with backoff; it never connects to the Lab.
  Acceptance: Done when a test pipe server can send `propose` and get back the button's `decision`; a pty write before `runApproved` is impossible by construction (unit test on the tab state machine: proposed, decided, running, expired); all text set as text, never HTML.
  Verify: Run the workspace checks; `cargo test -p terminal` covering the tab state machine.
  Stop class: hold (permissions: the gate before a command runs) (depends on 3)

- [ ] **5. Named recipes written on the machine**
  Spec ref: `scope doc > Remote commands, Safe default 3 (recipes); Per-machine allow-lists table row "Run a named recipe"`
  What to build: `apps/agent/src/recipes.rs`: `recipes.json` in the Agent home, `{version: 1, recipes: [{name, title, folder, command, params: [{name, kind: "choice"|"text", choices?}], admin}]}`. Name `^[a-z0-9-]{1,40}$`; title plain text up to 80; folder must pass the policy's allowed-folder check; command up to 2000 characters, one line, no control characters; params referenced as `{param}`; choice values `^[A-Za-z0-9._/:-]{1,100}$`; a text value is inserted as a PowerShell single-quoted literal (`'` doubled), at most 200 characters, one line. `render(recipe, params)` returns the final command or a fixed refusal. `hash(recipe)` is SHA-256 of a canonical serialization. A Recipes view in the Agent window (list, add, edit, delete) is the only writer; the Lab can never change a recipe. Tests for every validation and the quoting.
  Acceptance: Done when recipes save and load; `render` refuses a missing, extra or invalid param; quoting survives `'`, `;`, `$()`, backticks and `|` as literal text; `hash` changes when any field changes.
  Verify: Run the workspace checks; `cargo test -p agent recipes`.
  Stop class: hold (permissions: defines what may run) (depends on 4)

- [ ] **6. Timed approvals, 30 days at most**
  Spec ref: `scope doc > Timed approvals (all bullets)`
  What to build: `apps/agent/src/timed.rs`: `timed-approvals.json` in the Agent home. Entry: `{id, subject: "command"|"recipe", key, label, folder, senderKind, senderName, grantedAtMs, expiresAtMs}`. `key` is SHA-256 over subject, the canonical folder, the exact command text (or the recipe hash plus its param values), the sender kind, the Lab's `sender.id`, and the machine id; so any character of change, a re-enroll or a different key or grant misses. Durations 1, 7 and 30 days; 30 is the cap and anything longer is refused. Never offered (choices `["once"]` only) for a recipe with a text param, a recipe with `admin: true`, or a command that asks for admin (case-insensitive `runas`, `sudo`, `gsudo`, `-Verb RunAs`, `Start-Process ... -Verb`). Expired entries are dropped on load. A list in the Agent window with days left and Revoke. Each run under a timed approval shows a toast "Ran <label> under your approval, <n> days left" and writes a log line with the id only.
  Acceptance: Done when tests cover: match, miss on one changed character, miss on folder, miss on sender id, miss after re-enroll, expiry, the 30-day cap, admin and text-param refusals, revoke.
  Verify: Run the workspace checks; `cargo test -p agent timed`.
  Stop class: hold (permissions) (depends on 5)

- [ ] **7. proposeCommand and runRecipe from the Lab**
  Spec ref: `scope doc > Per-machine allow-lists rows "Propose a command into the approval bar" and "Run a named recipe"; Remote commands, Safe default 2 and 3`
  What to build: In the Agent: `CommandKind::ProposeCommand` and `RunRecipe` (Lab names `proposeCommand`, `runRecipe`). The policy's `ActionSet` gains `proposeCommand` and `runRecipe`, on by default for both sender kinds, with a policy.json version bump and a migration that keeps old files working. Args: `proposeCommand {path, command}` (path through the policy's allowed-folder check, outside refused, no folder prompt; command as in item 5); `runRecipe {name, params}`. Parse `sender.id` from the poll payload into `Command`. Flow: a live timed approval runs at once (`runApproved` to the Terminal, toast, log); otherwise start the Terminal if needed, send `propose` with `expiresAtMs` 70 s out (inside the 90 s lease), and wait for `decision`. Approve: record a timed approval when one was picked, send `runApproved`, answer "Approved on the machine; started in a new tab." Deny: rejected "Denied on the machine." No answer: `withdraw`, rejected "No answer on the machine.", and a Missed entry of kind approval (Dismiss only). Output never goes back. The log carries kind and id only.
  Acceptance: Done when tests with a fake Terminal cover approve once, approve 7 days (then a second proposal runs with no prompt), deny, timeout, an outside folder, a bad command, an unknown recipe, a bad param, a policy switch turned off, and the old policy.json migration.
  Verify: Run the workspace checks; `cargo test -p agent`.
  Stop class: hold (permissions: remote commands) (depends on 6)

- [ ] **8. openTerminal opens the 626 Terminal**
  Spec ref: `scope doc > Two pieces (Terminal "Opened by you or by the Agent")`
  What to build: When `terminal.exe` is beside `agent.exe`, `openTerminal` opens a tab in the 626 Terminal through the pipe (`openTab`), starting it if needed; otherwise it keeps today's `wt.exe -d .` route. Every existing path check stays first. Nothing is typed.
  Acceptance: Done when tests cover both routes with a fake Desktop and a fake pipe, and the path checks still run before either.
  Verify: Run the workspace checks; `cargo test -p agent`.
  Stop class: hold (depends on 3, which is held)

- [ ] **9. Ship terminal.exe in the signed package**
  Spec ref: `build plan > B8 Package; repo CLAUDE.md > Releases`
  What to build: `scripts/build-release.ps1` builds `terminal` in release mode and copies `terminal.exe` into the package folder beside `agent.exe`. `.github/workflows/release.yml`'s signature check adds `terminal.exe` to the files that must be signed by 626Labs LLC. The packId stays `626Labs.Agent`. CI builds the whole workspace.
  Acceptance: Done when the script's package folder holds both exes after a local unsigned run, and the workflow's signed-file list names terminal.exe.
  Verify: Run `pwsh scripts/build-release.ps1 -Version <Cargo version>` locally if vpk is installed (else record the substitution), and read the workflow diff.
  Stop class: hold (release signing path) (depends on 2)

## Not this run

- Push channel in place of 3 s polling (`scope doc > Connection model > Phase 2`): new Lab infrastructure with a hosting and cost call for Este.
- Retire the VS Code extension bridge (`build plan > After the MVP`): waits on time with the Agent on both machines.
- Lab side of items 7: `proposeCommand` and `runRecipe` on `ide_control` (Lab repo): its own run, `lab-propose-commands`, in `C:\Users\estev\Projects\Project-626Labs`.
