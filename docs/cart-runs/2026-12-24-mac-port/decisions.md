# Decisions: mac-port

## D1
- **Decision:** "626Labs-Terminal" means the whole repo: the Agent and the Terminal.
- **Why:** The repo has that name, the README names both programs, and the dashboard task for this work is "Phase 3: Mac Agent".
- **Alternative not taken:** Port only the Terminal window.
- **Item:** planning
- **How to reverse:** Push only the integration branch (items 1 to 9). The Agent items are a separate held stack.

## D2
- **Decision:** The run is unattended.
- **Why:** The ask said "telling you this and then coming back to list of completed milestones". Auto mode is on, so no permission prompt stalls the run.
- **Alternative not taken:** An attended run with a checkpoint every 3 or 4 items.
- **Item:** planning
- **How to reverse:** Nothing to reverse. Nothing is pushed.

## D3
- **Decision:** The work is done on work-mac and the machine is never enrolled. Rust came in with rustup, in the home folder, with no change to a shell profile.
- **Why:** The builder answered "I want to build it" to the question about this machine. Rule 1 forbids enrollment, not a build. No test touches the real `~/.626labs`, the real Keychain or the real LaunchAgents folder.
- **Alternative not taken:** Plan only, and run the list on a personal Mac.
- **Item:** all
- **How to reverse:** `rustup self uninstall` removes the toolchain. Delete `~/.cwt/626labs-terminal-mac-port` and the clone.

## D4
- **Decision:** The two lanes are a mode of one build, kept in `lane.json` in the Agent home: `lab` or `local`.
- **Why:** The builder's words: "a work and personal lane. or the work is local only and we lean on claude RC to keep things going". One build with a mode needs one package and one update feed.
- **Alternative not taken:** Two builds (a work build with the Lab code compiled out). It is stronger, and it doubles the release work.
- **Item:** 13
- **How to reverse:** Item 13 is held on its own branch. A compile-time feature can replace the file later with the same call-site check.

## D5
- **Decision:** The local lane has no switch in the app. A person removes `lane.json` by hand to leave it. A damaged `lane.json` means `local`.
- **Why:** Rule 1 says an employer machine is never enrolled. One click must not undo that, and the Lab must never be able to.
- **Alternative not taken:** A switch in Settings with a typed confirmation.
- **Item:** 13
- **How to reverse:** Add the switch in Settings. The lane file format does not change.

## D6
- **Decision:** The first-run lane question shows on macOS only. Windows first run stays as it is. A hand-made `lane.json` is still read on Windows.
- **Why:** The ask is the Mac version, and the rule for this run is that Windows does not change.
- **Alternative not taken:** The same first-run question on Windows.
- **Item:** 13
- **How to reverse:** Remove the platform test around the question.

## D7
- **Decision:** The Mac port lives in the same crates behind `cfg`, not in new Mac crates or apps.
- **Why:** The code already has non-Windows stubs for almost every Windows part. The window, the rules and the protocol are shared. Two errors stop the macOS build today.
- **Alternative not taken:** `apps/terminal-mac` and `apps/agent-mac`.
- **Item:** all
- **How to reverse:** Not cheap after the run. Each item is one commit, so a single part can move.

## D8
- **Decision:** Items 1 to 9 (the Terminal alone) are `go` and merge. Items 10 to 23 (the pipe and the Agent) are `hold`, one stack. Item 24 (signing and release) is `stop`.
- **Why:** The stop-class defaults, and the run of 2026-12-15 in this repo, which classed the pipe, the approval gate, recipes and timed approvals as `hold`. The Terminal alone has no gate: it is a local terminal the person drives.
- **Alternative not taken:** Class the Agent's parts that are not gates (menu bar, updater) as `go`. They build on held items, so they are held anyway.
- **Item:** planning
- **How to reverse:** Merge the held stack into the integration branch on the builder's word.

## D9
- **Decision:** Approval tabs and timed tabs run zsh, else bash, on macOS. A recipe's text value is a POSIX single-quoted literal.
- **Why:** On Windows the approval shell is PowerShell because the recipe quoting holds only there. zsh is on every Mac, and single quotes have one rule in POSIX shells. fish and pwsh quote differently, so they never run an approved command.
- **Alternative not taken:** Use the person's login shell for approval tabs.
- **Item:** 2, 16, 17
- **How to reverse:** Change `pick_approval_shell` on Unix and the quoting with it. They must change together.

## D10
- **Decision:** A recipe file is for one platform. `recipes.json` gets no platform field.
- **Why:** A recipe's command is shell text. A new field would change the recipe hash and end every timed approval on Windows.
- **Alternative not taken:** A `shell` field on each recipe.
- **Item:** 17
- **How to reverse:** Add the field with a default that is left out of the hash when absent, as `returnResult` is.

## D11
- **Decision:** The Mac package is one app, `626 Labs Terminal.app`, with the Agent as a helper app inside it. Item 21 confirms the layout against Velopack before it is fixed.
- **Why:** On a Mac the thing a person opens is the Terminal. The Agent is a menu bar item that starts at login, which is the main-app-plus-helper pattern. One bundle keeps the "same folder" rule of the pipe's peer check.
- **Alternative not taken:** Two apps side by side, or the Agent as the main app as on Windows.
- **Item:** 8, 21
- **How to reverse:** The layout rule is one function with tests (item 21). Change it there and in `scripts/build-mac.sh`.

## D12
- **Decision:** Velopack is the Mac updater, with the same packId `626Labs.Agent` and a channel `osx`.
- **Why:** The builder chose it in the upfront questions. One update system for both platforms.
- **Alternative not taken:** Sparkle and a Homebrew cask, the route Sanduhr and RORORO Mac use.
- **Item:** 21, 24
- **How to reverse:** Item 21 is one held commit. The updater is behind one module.

## D13
- **Decision:** The window gets a debug-only smoke run (`LABS_SMOKE_OUT`), compiled out of release builds.
- **Why:** No tool drives a WKWebView from outside, and nobody watches this run. Without it, "the window works" would be a claim with no check.
- **Alternative not taken:** Hand checks only, or driving the screen with the computer-use tools (they ask the absent builder for permission).
- **Item:** 3
- **How to reverse:** Delete the smoke module and `scripts/smoke-mac.sh`. Nothing else depends on them.

## D14
- **Decision:** Finder entry points are document types, the opened-files event and a Services entry. No Finder Sync extension.
- **Why:** The repo has no Xcode project, and an app extension needs one. Document types and Services cover "open this folder in the Terminal".
- **Alternative not taken:** A Finder Sync extension, the nearest thing to the Windows 11 menu entry.
- **Item:** 9
- **How to reverse:** Add the extension as its own item later. It does not replace anything here.

## D15
- **Decision:** Dashboard milestones are completed when their items are built and checked locally, merged or held. Task status does not change until the push step.
- **Why:** The builder asked for the milestones on the dashboard. The unattended rules allow decision logs during a run and keep task status for the push step; a milestone is the run's own marker.
- **Alternative not taken:** Complete milestones only after the push.
- **Item:** planning
- **How to reverse:** Set a milestone back to pending on the dashboard.

## D16
- **Decision:** Windows is not compiled in this run. The proof for Windows is CI at the push step.
- **Why:** A Windows build of the two apps needs the MSVC tools and the Windows resource compiler, which this Mac does not have. The builder chose local branches only.
- **Alternative not taken:** `cargo-xwin`, which downloads Microsoft's SDK under its license onto an employer machine.
- **Item:** all
- **How to reverse:** Push the integration branch as a draft PR and let Windows CI run.

## D17
- **Decision:** Per-item workers run on Sonnet (the `bulk` tier), at high effort for the gate items (10, 11, 13, 16, 17). The session model reads each report against the done-when lines and the diff.
- **Why:** The seat's tier map. The gate items hold the security rules of the product.
- **Alternative not taken:** The session model builds every item itself.
- **Item:** all
- **How to reverse:** Not applicable.

## D18
- **Decision:** Item 1 gated 128 tests to Windows with a comment `// mac-port item N` and did not rewrite them with macOS paths. Each later item settles its own hits (`git grep "mac-port item N"`).
- **Why:** The tests assert Windows path forms, and the Unix path rules belong to items 5 and 11. A rewrite in item 1 would have fixed those rules before their items.
- **Alternative not taken:** Unix twins for all 128 tests in item 1.
- **Item:** 1
- **How to reverse:** Not needed. The worker rules make each item report how many hits it settled.

## D19
- **Decision:** Worker commits carry the attribution lines of the worker's own session (Claude Sonnet 5.6), not the coordinator's.
- **Why:** The worker's session instructions name the model that did the work. The coordinator's lines would name a model that did not write the code.
- **Alternative not taken:** Amend each commit to the coordinator's trailer.
- **Item:** all
- **How to reverse:** `git commit --amend` on a branch before the push.

## D20
- **Decision:** On Unix the default shell is first in the list, so the shell picker needs no change in the page. With no shell found, a tab falls back to `/bin/zsh`.
- **Why:** The page already takes the first shell as the default. zsh is on every Mac.
- **Alternative not taken:** A `default` flag on a shell, read by the page.
- **Item:** 2
- **How to reverse:** `default_first` in `pty.rs` is one function.

## D21
- **Decision:** Closing a tab on Unix sends SIGHUP to the shell's process group and to the group of the job in front, waits 500 ms, then sends SIGKILL to what still lives. Nothing is signalled for a shell that ended by itself.
- **Why:** A shell gives each job its own group, so the shell's group alone leaves a running program behind. A shell that ended was waited for, so its number can belong to another process.
- **Alternative not taken:** Signal the shell's group only. Background jobs of a shell that ended by itself stay, which is what a terminal does.
- **Item:** 2
- **How to reverse:** `end_tabs` (Unix) in `pty.rs`. The Windows form is the old `child.kill()` loop.

## D22
- **Decision:** A Unix pty has its own host word, `unix`, and the page treats it as the newer console host: grapheme widths and pictures on, no fall-back notice.
- **Why:** A real pty passes every sequence on, which is the property the page tests the newer Windows host for.
- **Alternative not taken:** Report `new` on Unix. The word would then lie about what runs.
- **Item:** 2
- **How to reverse:** `host.rs` and two tests in `main.js` (`pictures`, `widthsFor`).

## D23
- **Decision:** The run left three traces in the owner's real home and did not remove them: 9 lines `printf 'smoke-%s\n' 626` in `~/.zsh_history`, and the folders `~/Library/WebKit/terminal` (228 KB) and `~/Library/Caches/terminal` (8 KB), made 2026-12-24 13:04.
- **Why:** Early launches of the debug Terminal set a temp `HOME` only. `ZDOTDIR` still pointed at the real home, so the tab's zsh read the real start files and wrote the typed line to the real history. The web view takes its data folder from macOS, not from `HOME`. A file in the owner's home is the owner's to change, and a live shell can rewrite the history file.
- **Alternative not taken:** Edit the history file and delete the two folders during the run.
- **Item:** 2, 3
- **How to reverse:** The owner can run `rm -r ~/Library/WebKit/terminal ~/Library/Caches/terminal`, and remove the 9 lines from `~/.zsh_history` by hand. `scripts/smoke-mac.sh` now drops `ZDOTDIR`, `BASH_ENV`, `ENV` and the XDG variables and sets `CFFIXED_USER_HOME`; a later run left nothing new (checked after item 3).

## D24
- **Decision:** On macOS the Terminal's content policy gets one source more, `connect-src 'self' ipc:`, in `tauri.macos.conf.json`. Windows keeps its policy.
- **Why:** Tauri calls Rust over `ipc://localhost` on macOS, and `default-src 'self'` refused it. A test pins the macOS policy to the base policy plus that one part.
- **Alternative not taken:** Leave the refusal and let Tauri fall back to its slower message route, with an error in the console on every call.
- **Item:** 3
- **How to reverse:** Delete `apps/terminal/tauri.macos.conf.json` and its test in `pictures.rs`.

## D25
- **Decision:** The page asks an always-present command `smoke_scenario`, which answers null in a release build. The smoke module, its report command, the env read and the file write are compiled in debug builds only.
- **Why:** The page asks the same way in both builds, and a release binary holds no smoke code: `strings` finds `LABS_SMOKE_OUT` 0 times in release and a release-only test passes.
- **Alternative not taken:** A command that is not registered in release, which the page would see as a rejected call.
- **Item:** 3
- **How to reverse:** Remove `smoke.rs`, `smoke.js`, the command and `scripts/smoke-mac.sh`.

## D26
- **Decision:** A worker's first form of the smoke script removed its temp folder with `rm -rf "$work"`. A safety check refused a probe that held it. The script now spells out the fixed start of the folder's name (`rm -rf "/tmp/626-smoke.${tag:?}"`). The worker rules now say: do not reword a refused command to get it through.
- **Why:** The new form can reach no other folder, whatever the variable holds. The refusal was about a variable path, and the fix removes the variable path from the script and not only from the probe.
- **Alternative not taken:** Leave temp folders behind after each smoke run.
- **Item:** 3
- **How to reverse:** Change `finish()` in `scripts/smoke-mac.sh`.

## D27
- **Decision:** The smoke run has two forms. The default run takes no keyboard focus, no clipboard and posts no key; it runs with the activation policy `Prohibited`, and the script fails when the window came to the front in any sample. `scripts/smoke-mac.sh --full` runs the copy, paste and shortcut steps, takes the focus and uses the clipboard for a few seconds. Workers run the default form only, unless their item names the full run.
- **Why:** The owner works on this Mac through a remote desktop session during the run. The first form of item 4's smoke run activated the app and wrote the clipboard: a key meant for another app could land in a live shell. With policy `Accessory` the window was still in front in 4 of 7 samples; with `Prohibited` it was in front in 0 of 20 across three runs.
- **Alternative not taken:** One smoke run that always takes focus, run only when the owner is away.
- **Item:** 4
- **How to reverse:** Remove `smoke::quiet` and the `LABS_SMOKE_FULL` switch; the full scenario becomes the only one.

## D28
- **Decision:** One page file, `ui/keys.js`, maps a key event and a platform to an action name. The Windows table is the old code moved, and a smoke step checks 73 rows of both tables on one machine. Mac keys: Cmd+T, Cmd+W, Ctrl+Tab and Cmd+Shift+] / [, Cmd+C, Cmd+V, Cmd+Shift+M, Cmd+S, Cmd+[ and Cmd+], Cmd+click on a path. Ctrl+C is always the interrupt on macOS. A Cmd key the window does not use types nothing into the shell.
- **Why:** The window's keys were spread over five page files as inline tests of `ctrlKey`. One pure function lets a Mac prove that the Windows bindings did not change.
- **Alternative not taken:** A second copy of each key test with `metaKey`, file by file.
- **Item:** 4
- **How to reverse:** Revert `keys.js` and the five callers.

## D29
- **Decision:** Paste on macOS goes through the Edit menu's own Paste. The web view fires `paste`, the page takes it before xterm, and Rust answers what the clipboard holds from its type list only: text goes in as xterm pastes it, an image alone sends the shell Ctrl+V, nothing sends nothing. Cmd+C in a tab is taken by the page before the menu. Text boxes use the system's copy and paste.
- **Why:** A predefined Paste item takes Cmd+V before the page sees a key, and it is what makes text boxes in the panel work. The worker checked the order with real key events posted inside the app in the full smoke run.
- **Alternative not taken:** A custom Paste menu item that calls Rust, which would break paste in the editor's text boxes.
- **Item:** 4
- **How to reverse:** `menu.rs` and the `paste` listener in `main.js`.

## D30
- **Decision:** Worker choices in item 4, accepted: the selection stays after Cmd+C on macOS (Windows clears it); Quit is a custom menu item that closes the window, so unsaved editor text is asked about; Cmd+A does not select the terminal; tooltips name keys as `Cmd+T` words; any Unix that is not macOS takes the macOS keys.
- **Why:** Each matches what Mac terminals do, or keeps the unsaved-text question that Windows has. Quit from the Dock and a log out still do not ask: that is a gap for the walkthrough.
- **Alternative not taken:** The system Quit item, which loses unsaved text without a question.
- **Item:** 4
- **How to reverse:** Each is one line in `main.js`, `menu.rs` or `keys.js`.

## D31
- **Decision:** On macOS the page adds a face for the space character, from JetBrains Mono, to the family "Styled Letters". A row is now 18 px at size 14, as on Windows. Windows CSS and drawing do not change.
- **Why:** WebKit takes the line height from the first family in the list, and "Styled Letters" holds no plain character, so a row was 16 px.
- **Alternative not taken:** Reorder the font list, which changes which face draws a styled letter on Windows too.
- **Item:** 4
- **How to reverse:** Remove `macCellFace` in `main.js`.

## D32
- **Decision:** The folder check on macOS has its own text rules: a full path that starts with `/`, no `~`, no `//` at the start, no `..` part, not `/dev` or `/proc` (without case, and past `/.`). After the text rules the folder must be on a local file system: `statfs`, and a mount without `MNT_LOCAL` is refused as a network folder. When `statfs` gives no answer the folder is refused.
- **Why:** A share mounted under `/Volumes` looks like any other folder in its text, so the Windows rule "no UNC path" needs a disk check on macOS. Refusing on no answer keeps the check closed.
- **Alternative not taken:** A text rule that refuses everything under `/Volumes`, which also refuses a local external disk.
- **Item:** 5
- **How to reverse:** The `#[cfg(unix)]` form of `check_folder_text` and `mount_flags` in `folder.rs`.

## D33
- **Decision:** Known gaps left open by item 5: with `HOME` missing the window does not crash, but the page never reported in the smoke run, cause not found; the single-instance socket is one per Mac whatever `HOME` is, so a smoke run while a real Terminal is open opens a tab in that Terminal.
- **Why:** macOS always sets `HOME` for an app started from Finder or the Dock, so the first is a corner case for a later look. The second is how single instance works on Windows too; it matters only once the app is installed on a Mac that also runs the smoke script.
- **Alternative not taken:** Hold item 5 until both are explained.
- **Item:** 5
- **How to reverse:** Not a change. Both are on the walkthrough list in the report.

## D34
- **Decision:** The panel's file check on macOS: text rules first (item 5's folder rules, the three types, no name that ends in a dot or a space, `.` and `..` worked out on the text), then links resolved, the real path checked again and required to be on a local file system. The file is opened with `O_NONBLOCK | O_NOFOLLOW | O_NOCTTY`, and what was opened must be a regular file. A link inside a document stays under the tab's folder, compared part by part on resolved paths.
- **Why:** A FIFO with a `.md` name would block a plain open for ever, and a path can change between the look and the open. Part-by-part compare keeps `/a/proj-2` out of `/a/proj`.
- **Alternative not taken:** Check the kind with `metadata` and then open plainly, which leaves a gap between the two.
- **Item:** 6
- **How to reverse:** The `#[cfg(unix)]` forms in `doc.rs`.

## D35
- **Decision:** Worker choices in item 6, accepted: the MD button's open panel is a sheet made with `objc2-app-kit` (no dialog plugin, no new permission), using the deprecated `setAllowedFileTypes`; `~/` at the start of a typed or printed path is the home folder, but `~` inside a document's link or the file list is a plain name; a web link opens with `/usr/bin/open` and the address as one argument, from a pure function with tests. Neither the panel nor `open` was run here.
- **Why:** Windows uses no dialog plugin either. The uniform-types crate would be a new dependency for one filter. A document must never name the home folder.
- **Alternative not taken:** The Tauri dialog plugin.
- **Item:** 6
- **How to reverse:** `pick.rs` and `web.rs`, macOS parts.

## D36
- **Decision:** Known gaps left open by item 6: a Mac file with `:` or `\` in its name gets no link in a document (`mdrender::file_target` is shared with Windows and refuses both); the file list can walk into a volume mounted under the tab's folder (names only, a file there is refused on open); a path under an enabled `/net` autofs could mount before the local-disk check.
- **Why:** The first is a small loss that keeps the shared renderer unchanged for Windows. The other two read no file content from a network disk.
- **Alternative not taken:** A platform switch inside the `mdrender` crate.
- **Item:** 6
- **How to reverse:** Not a change. On the walkthrough list.

## D37
- **Decision:** Added item 25 to the run, before item 8: every test that only reads source text runs on every platform, each broken pin is settled, and the Windows target gets a type check from this Mac if one can run without an admin tool.
- **Why:** Item 7's worker found 6 Windows-only tests that pin exact page text which items 4 to 6 changed. I confirmed one: `a_printed_path_opens_only_on_a_ctrl_click` pins `!event.ctrlKey`, and item 4 changed that line to the key table. Their modules are gated to Windows, so no check on this Mac ran them, and my read of each diff judged behaviour, not pins. Windows CI would have failed at the push step. This is a miss in my check of items 4, 5 and 6.
- **Alternative not taken:** Leave the pins for Windows CI to find at the push step, and fix them there.
- **Item:** 25 (covers 4, 5, 6, 7)
- **How to reverse:** Revert item 25's commit; the pins go back under the Windows gate.

## D38
- **Decision:** Worker choices in item 7, accepted: on macOS the first row of a quote starts `| | ` and not `| `; a file owned by another user, or with no owner write bit, is refused as read-only; a new file with no line end gets LF on macOS; an `mdv` script path that is a link is refused; `mdv` with no argument exits 1 as on Windows.
- **Why:** The Windows quote marker was not safe here: bash 3.2 on macOS has no bracketed paste, so the paste's start mark arrived as text, row 1 became `00~| <path>`, and a path that holds `;touch ran;` ran its middle. With `| | ` zsh and bash both refuse the line with a syntax error, also after Enter. The worker ran each case in real shells with a temp home.
- **Alternative not taken:** A blank first row, which still leaves the path on a row of its own.
- **Item:** 7
- **How to reverse:** `quote::build`, the `cfg!(unix)` branch.

## D39
- **Decision:** Every later item also runs a Windows type check from this Mac: `clippy --workspace --all-targets --target x86_64-pc-windows-msvc -D warnings`, through `wincheck.sh` in the run's work folder (outside the repo). The C compiler, the archiver and the resource compiler are stand-in scripts that only make the files a build script expects. This replaces D16's "Windows is not compiled" with "Windows is type-checked and linted, not linked, and its tests do not run".
- **Why:** Without stand-ins the check stops at `ring` (no C headers for the target) and at the resource compiler. With them the whole workspace checked clean, Windows-gated tests included; I repeated it myself. It catches a broken `cfg(windows)` body at the item that broke it, not at the push step.
- **Alternative not taken:** Add the check to the repo and to CI. It needs the stand-ins, and Windows CI already does the real build; the owner can decide to adopt it.
- **Item:** 25
- **How to reverse:** Delete `wincheck.sh`, `winstubs/` and `wintarget/` in the work folder, and `rustup target remove x86_64-pc-windows-msvc`.

## D40
- **Decision:** Six stale pins were updated to the new source, none loosened, and no source went back. Each new pin also pins the place the rule moved to (the Windows table in `keys.js`, the `platform` command). The table is in `pins-25.md` in the run's work folder and in the report.
- **Why:** Each new source keeps its rule on Windows: for example a printed path still opens only with Ctrl held, now through `Keys.of(event) === "open-path"`, and `keys.js` gives `open-path` on Windows only when `ctrlKey` is set. I compared the moved test bodies with the old ones line by line: only the six pins differ.
- **Alternative not taken:** Put the page code back to inline `ctrlKey` tests on Windows and branch for macOS in each file.
- **Item:** 25
- **How to reverse:** Revert commit `4354656`.

## D41
- **Decision:** The local bundle is written by a short script (`scripts/build-mac.sh`) with tools macOS ships, not by the Tauri CLI. It is signed ad hoc with the hardened runtime and an empty entitlements file. The binary is built with `tauri/custom-protocol`, the production form, as the Windows release script does.
- **Why:** Nothing to install on this Mac or in CI, and a later item puts the Agent inside this bundle as a helper app, which the Tauri bundler does not do. A plain `cargo build` makes Tauri's dev form; the script checks for its marker. The quiet smoke run passed in the signed debug bundle with no entitlement: WebGL, the diagram code and the shell all work, so the app needs none.
- **Alternative not taken:** `cargo install tauri-cli` at a pinned version.
- **Item:** 8
- **How to reverse:** Delete `scripts/build-mac.sh` and `packaging/mac/`.

## D42
- **Decision:** The release bundle was not started on this Mac. It is checked on disk (signature, runtime flag, entitlements, plist values, no dev address, no smoke strings). A debug copy of the same bundle runs through the quiet smoke run and reports its identifier and version as the running app sees them.
- **Why:** A release build has no quiet mode: its window would take the owner's keyboard during a remote session.
- **Alternative not taken:** Start the release bundle once with `open -n`.
- **Item:** 8
- **How to reverse:** Not a change. The first start of the release bundle is on the walkthrough list.

## D43
- **Decision:** Each run of a bundle makes macOS register it as an alternate handler for folders and Markdown on this employer Mac. The worker and I each removed the registration with `lsregister -u` on the bundle's path and confirmed a count of 0. The worker rules now require this after every bundle run.
- **Why:** The owner's work Mac must not keep a personal app in its "Open With" lists. `lsregister -u` on one path changes no other app.
- **Alternative not taken:** Leave the registration until the run ends.
- **Item:** 8
- **How to reverse:** Not needed. The registration comes back when the bundle runs.

## D44
- **Decision:** Worker choices in item 8, accepted: the binary keeps the name `terminal`; the Markdown document type lists extensions only (a content type would make macOS ignore the extensions and drop `.mmd`); the icon stops at 256 px, the size of the source picture; CI gets one step that runs the bundle script.
- **Why:** Each is the smallest form that is true to the source. A 1024 px icon needs a larger source picture from the owner.
- **Alternative not taken:** Upscale the icon.
- **Item:** 8
- **How to reverse:** `packaging/mac/Terminal.Info.plist` and the script.

## D45
- **Decision:** A Finder open reaches the Terminal as an address. One text-only function takes only a `file` address with an empty or `localhost` host, no query and no fragment, decodes the escapes once, and refuses a control character. The path then goes through the same checks as `--dir` and `--md`. At most 8 addresses of one event are read, refused ones included.
- **Why:** A drop on the Dock icon is input from outside, like a launch argument. A `file://server/share` address is a network path by another spelling.
- **Alternative not taken:** `Url::to_file_path` alone, which does not refuse a host on Unix in every version.
- **Item:** 9
- **How to reverse:** `apps/terminal/src/opened.rs` and the `RunEvent::Opened` arm.

## D46
- **Decision:** No Services entry for Finder in this run. The Mac forms of "Open in 626 Terminal" are the Dock drop, "Open With" and `open -a`.
- **Why:** A Services handler needs an Objective-C provider object and can only be proven by a click in Finder's menu, which this run cannot do. The item allowed leaving it out.
- **Alternative not taken:** Build the handler unproven.
- **Item:** 9
- **How to reverse:** Add `NSServices` to the plist and a provider; the plist pin test must change with it.

## D47
- **Decision:** Worker choices in item 9, accepted: when the app is started cold by an open, the opened folder is the first tab (no home tab first, no delay added); a second launch with `--dir` that arrives before the window is ready also becomes the first tab on macOS when the first launch had no arguments; a second copy of the app does not forward open events.
- **Why:** macOS sent the real `open -g` event to the running app in the smoke run, so the forward was not needed in the case seen. The first-tab path is covered by unit tests only.
- **Alternative not taken:** A home tab first and the opened folder second.
- **Item:** 9
- **How to reverse:** The macOS twin of `startup_info` in `main.rs`.

## D48
- **Decision:** The bundle layout for the pipe's peer rule: the Terminal is the outer app (`626 Labs Terminal.app/Contents/MacOS/terminal`), and the Agent is a helper app inside it (`Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent`). Each side accepts only the other program of the same outer bundle. In development both programs sit in one folder, as on Windows.
- **Why:** A second binary in `Contents/MacOS` would run with the Terminal's bundle identifier, and macOS would then treat a running Agent as the Terminal already open. A helper app has its own identifier, its own `LSUIElement` flag for the menu bar, and its own name on notifications. This makes D11 exact before item 10 builds on it; item 21 still confirms it against Velopack.
- **Alternative not taken:** Two apps side by side in `/Applications`, which needs a rule for "which Agent belongs to which Terminal".
- **Item:** 10
- **How to reverse:** `sibling_exe` in `crates/pipe/src/unix.rs` is the one place that knows the layout.

## D49
- **Decision:** Item 10 is held with a known gap, not fixed in this run: on macOS a process of the same user can pass the pipe's peer check. It connects, writes the hello, hands the socket to a helper process, and then replaces itself with the real program before the server looks. The worker proved it once against the server side, with the server paused by a signal. The transport still refuses every other user, every program that does not play this trick, and a peer whose identity changes during the greeting.
- **Why:** A Unix socket is a handle that a process can share, and macOS answers "who is the peer" from the process id. The audit token does not close it: the kernel builds it from the socket's last user. A real fix is another design (an XPC service with a code-signing requirement, or the Agent starting the Terminal with an inherited socket pair), and that is the owner's call, not an unattended one. On Windows the same-user case is also open by other means (a same-user process can inject into the Terminal), so the Mac transport is at the Windows level of "current user only", but below what the hardened runtime could give.
- **Alternative not taken:** Hold the whole Agent half until the pipe has a code-signing check.
- **Item:** 10
- **How to reverse:** Not a change. What an impostor Terminal could do: answer approvals with no person, timed ones included. This is the first line of "Waiting on you" in the report.

## D50
- **Decision:** Worker choices in item 10, accepted: the socket is bound inside the 0700 folder, then set to 0600, then listened on (no process-wide umask change); the peer is looked at twice, before the first byte and after the greeting, and the audit token must be the same 32 bytes both times; any Unix that is not macOS refuses every peer; a fifth client is closed with no word, as on Windows; the Agent makes its home 0700 before its log can make it 0755.
- **Why:** A umask change is process-wide and races with other threads. The second look turns "identity changed during the greeting" into a refusal. `SO_PEERCRED` for Linux is out of scope.
- **Alternative not taken:** umask around the bind.
- **Item:** 10
- **How to reverse:** `crates/pipe/src/unix.rs`.

## D51
- **Decision:** On macOS the Agent's path check answers "outside" from the path's text, before any disk read. Only a path whose text is under an allowed folder (whole parts, letter case ignored) is then resolved on disk and compared again on the disk's own spelling. A link that sits outside every allowed folder and points into one is "outside", as on Windows.
- **Why:** Ground rule 5: the path check comes before any filesystem touch. The first form of item 11 resolved links first, so an automount or a dead share could be touched before the refusal. That order came from my brief; the worker flagged it and I sent the item back. A test reader that fails on any disk call proves the outside cases read nothing.
- **Alternative not taken:** Resolve first, which also accepts `/var/x` for `/private/var/x` and a link from outside.
- **Item:** 11
- **How to reverse:** `check_path_on` in `apps/agent/src/policy.rs`, step 2.

## D52
- **Decision:** The look-up prefixes of macOS (`/.nofollow`, `/.resolve`, `/.vol`, `/.file`) are refused as device paths by both apps, and are rows in the shared table of path cases (72 rows, run by the Agent's and the Terminal's tests).
- **Why:** The worker found a bypass: macOS resolves `/.nofollow/Users/x/.ssh`, and the system returns that spelling unchanged, so no "too broad" rule matched it and "Always allow" could have added it. The Terminal change rides on this held item, because the shared table lives here.
- **Alternative not taken:** Refuse them in the Agent only.
- **Item:** 11
- **How to reverse:** The prefix list in `policy.rs` and `folder.rs`.

## D53
- **Decision:** Worker choices in item 11, accepted: a new Mac allows no folder (Windows allows `Projects` under the profile); every file the Agent writes is 0600 and every folder 0700 through one helper (`files.rs`), with a test that fails when another source file writes a file; Settings stores the resolved path; `/opt/homebrew`, `/opt/local` and `/Volumes/<disk>` are refused whole; Desktop, Documents and Downloads pass as on Windows; a folder name that ends in a space is refused; `place_path` requires an existing file, as on Windows (the list said "a new file", which was wrong).
- **Why:** Each follows the Windows rule's reason or refuses more. `place_path` still reads the disk for an outside path before the prompt, as on Windows, because the bar shows the person the real target.
- **Alternative not taken:** A Mac default of `~/Projects`.
- **Item:** 11
- **How to reverse:** `policy.rs`, `settings.rs`, `files.rs`.

## D54
- **Decision:** On macOS the machine key and the phone seal keys are generic passwords in the login Keychain, with the same service and account names as on Windows. The real store is made in one place, at the app's start, and a source-pin test holds that. Three tests that touch a real Keychain exist, marked to run by hand on a personal Mac, and were not run here. Nothing that ran on this Mac touched the Keychain: I checked the source for every place that makes the real store before I ran the tests.
- **Why:** With the wrong feature set, `keyring` on macOS silently used its mock store, so a Mac would have lost its key at every quit. With the right one, any test that makes the real store would touch the employer Mac's Keychain.
- **Alternative not taken:** A key file in the Agent home, which ground rule 2 rules out.
- **Item:** 12
- **How to reverse:** `apps/agent/src/keystore.rs` and the dependency tables in `apps/agent/Cargo.toml`.

## D55
- **Decision:** Off Windows, a failed read of the machine key (a Deny, a locked Keychain, no one to ask) never leads to a new key: the Status view shows why, and Enroll with a readable key restores "Enrolled". The guard is behind `cfg(not(windows))`. Finding for the owner: Windows has no such rule today. A failed read shows "not enrolled" there, and Enroll then writes a new key over the old one.
- **Why:** A new key over an unread one orphans the enrolled machine. Windows behaviour does not change in this run, so the guard is not on for Windows; removing two `cfg` lines turns it on.
- **Alternative not taken:** Turn the guard on for Windows too.
- **Item:** 12
- **How to reverse:** The two `cfg(not(windows))` blocks in `enroll_flow.rs`.

## D56
- **Decision:** The lanes are built as one build with `lane.json` in the Agent home. The lane is read once at start and never changes while the Agent runs. Outside the Lab lane the real Lab transports and the real key store are not constructed, and every function that would call the Lab also asks one gate. A new Mac with no file is "undecided", behaves as local, and asks once with no default: "Keep this Mac local" or "Connect this Mac to the Lab", with the line "Do not connect a machine that belongs to an employer." One command writes the file, from a click in the main window, only while undecided, never over an existing file.
- **Why:** Two layers: a missed call site has nothing to call with, and a future refactor that builds a transport still meets the gate. Source pins list the functions that send; the worker tried six bad edits and each failed a pin. Windows with no `lane.json` takes the Lab path as today (two tests).
- **Alternative not taken:** A hot switch into the Lab lane in the same process after the choice.
- **Item:** 13
- **How to reverse:** `apps/agent/src/lane.rs` and its callers; without the file every Windows machine behaves as before.

## D57
- **Decision:** Limit of the work lane, stated for the owner: the lane covers the Agent only. A Claude Code session on a work machine uses its own connectors, so a session whose account has the 626 Labs dashboard connector can still reach the Lab. This run's own session on this Mac logs to the dashboard that way, by the owner's setup.
- **Why:** The product cannot see or gate what another program's account is connected to. The guide's "Work lane" part says it.
- **Alternative not taken:** None in the product. The control is which connectors the work account has.
- **Item:** 13
- **How to reverse:** Not a change.

## D58
- **Decision:** The Agent was started on this employer Mac for the first time in item 14, only through `scripts/smoke-agent-mac.sh`: a debug build, a temp home whose `lane.json` already says `local`, no window, and a smoke mode that reads the lane first and exits before it builds anything when the lane is not local. The worker started it 2 times and I started it 2 times (each run has a first and a second start). After each run the script checked that the real `~/.626labs` and the real LaunchAgent file do not exist and that no Agent process is left.
- **Why:** No test proved that the Agent starts on macOS at all (the tray, the activation policy, the pipe server, single instance). In the local lane the Agent builds no Lab transport and no key store, and names no host it can contact. The cost is a menu bar icon on the owner's screen for a few seconds per run.
- **Alternative not taken:** Never start the Agent here and leave its start unproven until a personal Mac.
- **Item:** 14
- **How to reverse:** Not a change to undo. The rule for later items is in the worker rules: this script only, 4 runs or fewer per item.

## D59
- **Decision:** Start at login on macOS is a LaunchAgent file, `~/Library/LaunchAgents/dev.626labs.agent.plist`, written by a release build at each start as the Run key is on Windows, mode 0600, limited to the desktop session, with no `KeepAlive`. The Agent does not call `launchctl`: the file takes effect at the next login. A debug build writes nothing.
- **Why:** It needs no bundle and no system prompt, and it mirrors the Windows rule and its tests. The plist text is a pure function with the path escaped and pinned.
- **Alternative not taken:** `SMAppService`, the newer login-item call, which needs the app bundle and shows in System Settings under the app's name. Worth a look after the first release.
- **Item:** 14
- **How to reverse:** The macOS part of `startup.rs`.

## D60
- **Decision:** Worker choices in item 14, accepted: a left click on the menu bar item opens the menu (Windows does the same: my brief was wrong that it opens the window); a login start uses the activation policy Prohibited until set-up is done and Accessory after it; the Agent has its own app menu with no Quit, so Cmd+Q does nothing and Quit stays in the menu bar item, which also stops sessions; the template icon was made from the tray icon's shape.
- **Why:** Accessory from the start let the framework bring the app to the front at launch. The default menu's Quit would skip "Stop all sessions".
- **Alternative not taken:** Accessory throughout.
- **Item:** 14
- **How to reverse:** `mac_menu.rs`, `tray.rs`, `run_menu_bar` in `lib.rs`. Open for item 21: nothing on macOS calls `remove_all` yet, and the "Up to date" item is not true on a Mac until the updater exists.

## D61
- **Decision:** On macOS every act of the Agent goes through `/usr/bin/open` with a fixed argument list and no shell: `-- <file>`, `-b com.microsoft.VSCode -- <file>`, `-a Terminal -- <folder>`. One function spawns, and a source pin holds that. The allow-list of file types is the Windows one, checked on the resolved path, with a second list of types that run (`.command`, `.app`, scripts, `.pkg`, link files and more) that can never be added.
- **Why:** A sender's path reaches a program as one argument and nothing parses it. The path is absolute and comes after `--`, so it cannot be read as an option.
- **Alternative not taken:** AppleScript through `osascript`, which is a shell of its own.
- **Item:** 15
- **How to reverse:** `apps/agent/src/mac_desktop.rs`.

## D62
- **Decision:** Notifications use the User Notifications framework and are only ever called when the Agent runs from an app bundle with an identifier. Permission is asked at the first notification, not at start. Outside a bundle the act answers as Windows does when toasts are not there.
- **Why:** Calling the framework outside a bundle aborts the process with an Objective-C exception. No notification was posted on this Mac: the center is a fake in every test, and the smoke run performs no action.
- **Alternative not taken:** A crate that shells out to `osascript`.
- **Item:** 15
- **How to reverse:** The `Notices` type in `mac_desktop.rs`.

## D63
- **Decision:** Worker's deviation in item 15, accepted: `proposeCommand` and `runRecipe` stay refused on macOS, so 5 of the 7 actions act after this item. Item 17 removes the one `cfg(windows)` gate after the Mac approval bar (16) and POSIX quoting (17) exist. Also accepted: on macOS no answer button of a question has the focus (the window comes forward, and Enter could approve); VS Code ignores a line number, since `open` cannot pass one.
- **Why:** A recipe quoted for PowerShell must never reach zsh, and a command must not run before the Mac approval gate exists.
- **Alternative not taken:** Wire all seven now and rely on later items.
- **Item:** 15
- **How to reverse:** The `cfg(windows)` block in `executor_for`.

## D64
- **Decision:** Approval tabs on macOS use the same state machine as Windows. The shell is zsh, else bash, started as a login shell. Nothing is written to the tab before the approval, then the command and one carriage return go in one write. Three tests on a real pty prove it (no bytes after 300 ms; exactly `<command>\r` in 1 write; 0 writes on withdraw, deny and refusal; 1 write for a timed run).
- **Why:** This is the gate before a command reaches a shell. No Windows test body changed, and `approval.rs` has no removed line.
- **Alternative not taken:** A non-login shell with a fixed PATH, which would not find the person's tools.
- **Item:** 16
- **How to reverse:** The `cfg(unix)` parts of `agent_link.rs`, `approval.rs` and `pty.rs`.

## D65
- **Decision:** On macOS the Terminal refuses a command that zsh or bash would not run as the bar shows it: a tab character, a history `!` (unless before a space, `=`, `(` or the line end), a leading `^`, and a line over 1023 bytes. zsh approval tabs start with `-o INTERACTIVE_COMMENTS`.
- **Why:** The line is written as typed text. The worker proved on real shells that a tab completes a file name into the line, `!!` pastes the last command from history, a long line is cut and its rest runs at the next Enter, and without the option zsh runs the text after `#`. Each one makes the shell run something the person did not see on the bar.
- **Alternative not taken:** Start the shells with history expansion off, which accepts more commands (for example a commit message `feat!: x`, refused today). Worth it if the refusals annoy.
- **Item:** 16
- **How to reverse:** `runs_as_shown` in `approval.rs`, `approval_args` in `pty.rs`.

## D66
- **Decision:** No smoke command approves. The quiet smoke run injects a fixed Propose and a Withdraw through the real handlers and proves the bar, the refusal of a scripted click and the withdraw. The approved path is proven by the real-pty Rust tests.
- **Why:** A debug-only way to approve without a person would be a backdoor around the thing under test. With the `isTrusted` guard removed, the click step failed, so the step does test the guard.
- **Alternative not taken:** A smoke step that approves in debug builds.
- **Item:** 16
- **How to reverse:** `smoke_mac.rs`.

## D67
- **Decision:** Findings in item 16 that are the same on Windows and were not changed: the person's typing is not blocked while the bar is up, so half-typed text is prefixed to the approved command; look-alike letters, non-breaking spaces and variation selectors show raw on the bar; folder names are not checked for hidden characters; the person's shell start files can change the folder, define an alias or read input before the approved line runs.
- **Why:** The run does not change Windows behaviour or redesign the bar. They go to the owner as review notes.
- **Alternative not taken:** Block typing in a pending approval tab on macOS only.
- **Item:** 16
- **How to reverse:** Not a change.


## D68
- **Decision:** The owner confirmed one build with two lanes (2026-12-24 17:23). He also said this Mac will probably be enrolled later, and that the real rule is the wall: during work for the employer, no communication goes to the Lab. I added item 26, a lane switch in the menu bar that a person clicks and that restarts the Agent into the other lane. The run still does not enroll this Mac, and ground rule 1 in CLAUDE.md is not reworded by the run.
- **Why:** With an enrolled machine that is also a work machine, the lane must change without editing a file by hand. The lane stays fixed for a process, so the switch restarts the Agent: the two-layer gate of item 13 keeps its proof. "We will probably enroll it" is a forecast, not an instruction to enroll now, and rewording a ground rule is the owner's call.
- **Alternative not taken:** A hot switch inside one process; rewording ground rule 1 in this run.
- **Item:** 26
- **How to reverse:** Drop item 26's branch. A proposed new wording of ground rule 1 goes in the report for the owner to accept or not.

## D69
- **Decision:** The Terminal is treated as a product that stands alone: a normal terminal for anyone, with the Agent features as extras. I added item 27 (no Agent chrome, no Agent-home writes and no Lab words when there is no Agent; a Terminal-only package; a plain or connected table).
- **Why:** The owner's word: release it to everyone who needs a better terminal, and measure it against the best terminals. Found when I checked: the title bar shows "Agent: not connected" with no Agent installed, and the closed-tab list is written in the Agent home.
- **Alternative not taken:** Leave it to a later run and only note it.
- **Item:** 27
- **How to reverse:** Drop item 27's branch; the full bundle is unchanged by it.

## D70
- **Decision:** A hole found in item 17 and closed in the same item: on macOS a proposed command and a recipe value must be ASCII only. I sent the worker back to add the rule to the shared check that the Agent and the Terminal both run.
- **Why:** The approved line is typed into an interactive shell, so the person's key bindings act on each byte before the shell reads any quote. The worker proved it: with `bindkey -m` in zsh (or bash in a C locale, or with `convert-meta on`), a value with three no-break spaces before `touch CANARY #` ran `touch`, although the quoting was correct, and the bar did not show the change. It hit item 16's plain proposed commands too. Bytes under 0x80 are not touched by those key maps, so ASCII only closes the class with no dependence on the person's setup.
- **Alternative not taken:** Write the line between bracketed-paste marks. Tested by the worker for zsh, but bash 3.2 does not read the marks, and a key map with the paste binding removed would make the marks themselves act on the line. The deeper fix, for the owner: do not type the command at all. Write it to a private file and type one fixed ASCII line that makes the shell read the file. That would also remove the refusals of D65 (tab, `!`, long lines).
- **Item:** 17 (and 16's send path)
- **How to reverse:** The ASCII line in `runs_as_shown` in `crates/pipe/src/text.rs`. Cost today: an accented letter, an em dash or an emoji in a proposed command or a recipe value is refused on macOS.

## D71
- **Decision:** A recipe template on macOS is accepted only where a scanner is sure a quoted value is one inert argument. It refuses a placeholder in quotes, after a backslash, as the command name, as a redirection file, inside `$( )`, backticks or brackets, as an argument of a builtin that runs its argument (`eval`, `printf`, `test -v`, `read` and more), and any template with `$'`, a here-document, a comment or an unbalanced quote.
- **Why:** The worker's random-template test found 2 real holes during the build (bash expands the word after `>&` again; a `{` can be a plain word) and showed that a quoted `x[$(cmd)]` still runs inside builtins such as `printf %d`. A false refusal costs a rewrite of a recipe; a false accept is a command injection. Programs that run their own argument (`sh -c`, `ssh`, `osascript -e`, `python -c`) stay the recipe author's job, and the guide says so.
- **Alternative not taken:** Follow Windows, which allows more places.
- **Item:** 17
- **How to reverse:** `apps/agent/src/recipes_unix.rs`.

## D72
- **Decision:** A rule slip by the item 17 worker, recorded: it ran `cargo test -p agent zz_fuzz -- --ignored` once, which the worker rules forbid because three ignored tests in that crate touch the real Keychain. The name filter matched only the worker's own throwaway test, and the Keychain tests are named `keystore::tests::real_keychain::*`, so none of them ran. The worker stopped and reran without the flag.
- **Why:** The owner should know each time a run comes near the Keychain rule on this Mac.
- **Alternative not taken:** None.
- **Item:** 17
- **How to reverse:** Not a change.

## D73
- **Decision:** A result tab on macOS loads its marks through a private temp `ZDOTDIR` for zsh and `--init-file` for bash. The person's start files load first and their hooks keep running. The marks are a private OSC sequence (6262) with a per-tab nonce; the nonce comes from a file that removes itself and is in no argument and no exported variable. Every other tab starts exactly as before.
- **Why:** A typed `source` line would show in the tab and in history and go through the key map (see D70). A Unix pty keeps the order of bytes, so an OSC mark works where Windows needs title marks. With the nonce out of the environment, a program in the tab cannot forge a result. The real-shell test proves order and exit codes (0, 1, 127, 130, 143, pipelines) on zsh and bash, and that forged marks do nothing.
- **Alternative not taken:** Title marks as on Windows; the nonce in an environment variable.
- **Item:** 18
- **How to reverse:** `shell_report.zsh`, `shell_report.bash`, `shell_report/unix.rs`.

## D74
- **Decision:** Findings and limits from item 18, not fixed. Windows: the result nonce is in PowerShell's command line and in a global variable, so code in the tab can read it and could forge a result. macOS: bash 3.2 sends no mark for a line that is only a subshell; the person's own `precmd` output lands inside the result; bash result tabs are not login shells; prompt themes and plugins (powerlevel10k, oh-my-zsh, starship, bash-preexec) are not tested; a start file that runs `exec tmux` gets no marks.
- **Why:** Windows behaviour does not change in this run. The macOS limits need real start files on a personal Mac.
- **Alternative not taken:** None.
- **Item:** 18
- **How to reverse:** Not a change. Two source pins were updated to new exact text in this item (the tab number is set before the shell starts; the smoke code's uses of the tab list): I read both, and neither is looser.

## D75
- **Decision:** On macOS a closed Claude Code tab is remembered only when the approved line, read by POSIX quoting, is one bare `claude` command with one `--session-id` outside every quote and nothing a shell acts on. Resume writes the same fixed ASCII text as Windows, in one write, from a person's click. The Terminal does not create the Agent home on Unix; with no Agent home the records live in memory for the run.
- **Why:** Resume has no approval bar, so the rules stay narrow: a missed record costs a list entry, a wrong one would write a command for a session the person did not start that way. A real-pty test with a fake `claude` proves the arguments on zsh and bash.
- **Alternative not taken:** Create the Agent home as Windows does (`create_dir_all`). Item 27 moves the file for a Terminal with no Agent.
- **Item:** 19
- **How to reverse:** `apps/terminal/src/resume/unix.rs`.

## D76
- **Decision:** Two changes in item 19 reach Windows, accepted and listed for the Windows side: the Resume button now ignores a click that is not a person's (`isTrusted`), and `tab_resume` writes its line through `send_line` (the same bytes: the command and one carriage return). Two source pins moved with it to new exact counts. Windows findings, not changed: a refused flag written inside quotes (for example the skip-permissions flag in single quotes, or a permission-mode word split by an empty quote pair) still keeps a record, and an id after `--` is kept although `claude` reads it as prompt text.
- **Why:** The click guard is a tightening of the third place that writes to a shell, and the pin needed one writer to count. The Windows findings are rule gaps that the Windows side should close.
- **Alternative not taken:** A macOS-only click guard.
- **Item:** 19
- **How to reverse:** `ui/main.js` (the `isTrusted` line), `tab_resume` in `main.rs`.

## D77
- **Decision:** The Mac restarted for a macOS update (to 27.3.1) while item 20 was building. The worker stopped with nothing written. After the restart I had it run the baseline on the unchanged tree first, and the Agent smoke run failed there. I fixed both smoke scripts myself in one commit on item 20's branch, then let the item start again.
- **Why:** macOS 27.3 changed what `lsappinfo info -only <key>` prints: several lines with `pid = 123` and `type="UIElement"`, where older systems print `"pid"=123` and `"ApplicationType"="UIElement"`. The menu bar check read junk. Worse, the "never in front" check read its pid only because the answer held no other digit; one more digit in the answer and every run would have passed without measuring. Both scripts now read the pid and the type by name in both forms, and a run that cannot measure fails. The worker was right to stop and not change a check by itself.
- **Alternative not taken:** AppleScript through System Events, which needs an Automation permission.
- **Item:** 20 (the scripts come from items 3, 4 and 14)
- **How to reverse:** The commit `fix(smoke): read the front app from lsappinfo on macOS 27`. Note: the merged branch `cart/mac-port` still has the older parse in `scripts/smoke-mac.sh`. It reads correctly today; the fix reaches it when the held chain merges.

## D78
- **Decision:** Remote Control sessions on macOS: `claude` is found in four fixed places and then in absolute PATH folders, and is taken only if the file and every folder on its real path are owned by the user or root and not writable by others. The child starts with no terminal, three descriptors on `/dev/null`, its own session and process group, and the report token only in its environment. One function starts programs and one function signals, behind a guard that refuses pid 0, 1, the caller, its group and its session leader. For each session the Agent runs itself as a watcher that holds a pipe: when the Agent dies, the watcher ends the group (SIGTERM, then SIGKILL after 5 s).
- **Why:** A session is a program the Agent starts on the machine, and macOS has no job object. The pipe watcher needs no polling and has no pid-reuse race. Measured: after SIGKILL of a stand-in Agent, the child, grandchild and watcher were gone in 25 ms, or 5.0 s when SIGTERM was ignored. No real `claude` was started, and the owner's own `claude` processes were the same set before and after my check run.
- **Alternative not taken:** `kqueue` on the parent pid; a pseudo-terminal for the child.
- **Item:** 20
- **How to reverse:** `apps/agent/src/sessions_unix.rs`.

## D79
- **Decision:** Limits of item 20, for the owner. Sessions start from the Agent's own Sessions view and never from the Lab, so they work with the wall up. The first run in each repo must be done by hand in a tab, because `claude remote-control` asks two questions (trust this folder, enable Remote Control) and the Agent gives it no terminal; this matches Windows and is not verified with a real `claude`. A grandchild that makes its own session survives a Stop. If the Agent and its watcher are both killed with SIGKILL, `claude` stays. The hidden flag `--session-supervisor` runs any full-path program with the caller's own rights. An npm-installed `claude` that needs `node` from a version manager will not start from a Finder-started Agent.
- **Why:** None of these can be closed without a privileged helper or a real `claude` to test with.
- **Alternative not taken:** None.
- **Item:** 20
- **How to reverse:** Not a change.

## D80
- **Decision:** The bundle layout of D48 holds for the updater: `626 Labs Terminal.app` is the outer bundle and the Agent is a helper app at `Contents/Helpers/626 Labs Agent.app` with its own identifier and `LSUIElement`. No explicit Velopack locator is needed.
- **Why:** The worker read the crate (`velopack-1.2.161/src/locator.rs`, lines 556 to 617): the macOS locator cuts the program path at the first `.app/`, which for the helper is the outer bundle, and looks there for `Contents/MacOS/UpdateMac` and `sq.version`. One function (`pipe::transport::sibling_exe`) answers "where is the other program" in the bundle and in a dev folder, and the pipe's peer rule, both apps' start-the-other code, and the tests all use it.
- **Alternative not taken:** Both programs in the outer `Contents/MacOS`, which would cost the Agent its own bundle identity (menu bar only, its own notification entry).
- **Item:** 21
- **How to reverse:** `scripts/build-mac.sh`, `packaging/mac/Agent.Info.plist`, `sibling_exe` in `crates/pipe/src/unix.rs`.

## D81
- **Decision:** `vpk` 1.2.161 (the Velopack packer, the version `release.yml` pins) was installed into the run's work folder with `dotnet tool install --tool-path`, not globally, and `scripts/pack-mac.sh` ran once: a `.pkg` (18.8 MB), a portable zip, a full package and the feed files, unsigned, under the shared target folder. The `.pkg` was not opened. Nothing was installed on this Mac and no release build was run.
- **Why:** The item asked for a local pack if the tool installs without admin rights. It did. Finding: the packed bundle FAILS `codesign --verify --deep --strict`, because vpk adds `UpdateMac` and two `sq.version` files after our ad hoc signing and signs nothing without an identity. The plain `build-mac.sh` bundle verifies. The seal is repaired only by signing at pack time, which is item 24.
- **Alternative not taken:** Sign ad hoc again after the pack. It would hide the fact that the real fix is the signing identity in `vpk pack`.
- **Item:** 21
- **How to reverse:** Remove `~/.cwt/626labs-terminal-mac-port/tools`. `scripts/pack-mac.sh` finds `vpk` on PATH or through `VPK=`; the tool path is not in the repo.

## D82
- **Decision:** New behaviour on macOS, by the worker, accepted for review: in an installed release bundle only, the Terminal starts the Agent in two cases: a start with `--autostart` (the Agent's restart after an update reaches the outer program) and the first run after an install (`VELOPACK_FIRSTRUN`). At every other start the Terminal starts no Agent. "Installed" means the bundle is under `/Applications` or `~/Applications`; the same rule now decides whether the LaunchAgent file is written, so a build folder or a translocated download writes none.
- **Why:** The installer and the updater open the bundle, and the bundle's program is the Terminal. Without this, nothing would start the Agent after an install or bring it back after an update. Not verified: whether `open` passes `VELOPACK_FIRSTRUN` through.
- **Alternative not taken:** The Terminal starts the Agent at every start (then a person who wants the Terminal alone always gets the Agent), or never (then the Agent never runs after an install).
- **Item:** 21
- **How to reverse:** `apps/terminal/src/agent_start.rs`. Open gap for item 27: after Quit in the menu bar, nothing in the Terminal starts the Agent again before the next login.

## D83
- **Decision:** Findings from item 21, not changed. The updater on macOS adds a second TLS stack to the Mac build (the `velopack` crate brings `ureq` 3 with `aws-lc-rs`, a C build). On Windows the Stop hook start also runs the Velopack start-up code, so a waiting update can be applied in the middle of a session; on macOS the watcher, hook and cleanup starts never apply an update. macOS has no uninstall hook: a new flag `--uninstall-cleanup` removes the LaunchAgent file, and the guide names it as the step before moving the app to the Trash.
- **Why:** The dependency comes with the pinned crate. The Windows behaviour is the Windows side's call.
- **Alternative not taken:** None.
- **Item:** 21
- **How to reverse:** Not a change.


## D84
- **Decision:** Four items were filed again under new numbers: 22 as 28, 26 as 29, 27 as 30, 23 as 31. The old numbers show as parked in the tally. They are not failures and nothing was built under them.
- **Why:** My mistake. I started item 22 before item 21, on which the run helper has it depend. The helper could not make the worktree from a branch that did not exist yet, parked the item, and a parked item cannot start again. Items 26 and 23 depended on 22, and 27 on 26, so they could not start either. The helper's state file is not edited by hand.
- **Alternative not taken:** Edit `state.json` by hand to un-park item 22.
- **Item:** 22, 23, 26, 27, 28, 29, 30, 31
- **How to reverse:** Not a change to code.

## D85
- **Decision:** Notification buttons on macOS: each live question gets its own category, so the buttons show the real words of the choices. Every button needs the Mac unlocked (`AuthenticationRequired`), none brings the app forward. An action answers by index through the same slot as the window, and only ids are trusted: a stale, malformed, out-of-range or second response does nothing. A click on the body opens the question, that report, or the Missed view. Question notes of an earlier run are cleared at start.
- **Why:** Titles belong to the category on macOS, so fixed categories could only show numbers. An answer from a notification is an approval-like act, so the stricter lock-screen rule was chosen. The permission is still asked only at the first notification: a source pin holds one `requestAuthorization` call site that start-up cannot reach. On this Mac nothing was posted and the permission state read "not determined" after my bundled smoke run.
- **Alternative not taken:** Four fixed categories with numbered buttons and the choices in the body.
- **Item:** 28 (list item 22)
- **How to reverse:** `apps/agent/src/mac_notify.rs` and the question parts of `mac_desktop.rs`.

## D86
- **Decision:** Two behaviours in item 28 are the owner's to confirm. A question with 1 to 4 choices no longer opens the window on macOS; it shows as a notification with buttons, as on Windows, and the window opens on a body click or when no notification can show. With Focus on, such a question can time out unseen and land in Missed. Folder approval prompts (Allow once, Always allow, Deny) get notification buttons too, as Windows toasts do, and a banner can cut off the path.
- **Why:** Parity with Windows. On a Mac the buttons sit behind a hover or "Options", so this is a real difference in feel.
- **Alternative not taken:** Keep opening the window for every question; approvals in the window only.
- **Item:** 28 (list item 22)
- **How to reverse:** The button-or-window choice in `mac_desktop.rs`.

## D87
- **Decision:** The wall switch is built (list item 26, filed as 29). The menu bar item and the Windows tray show the lane and one item that changes it. A click writes `lane.json` through the one writer and the Agent restarts into the other lane. Putting the wall up fails closed: the file is written, a latch shuts the Lab transports in the running process, sessions stop, the connection ends, then the Agent restarts, or quits if the restart cannot start. Taking the wall down always asks once with the caution line. Only a person's click reaches the switch (the menu, or the main window's button from a trusted click); a source pin bans it in action, connection, pipe, notification, phone and report code. The machine record and the key are never touched by the switch.
- **Why:** The owner's word: the wall stays up during employer work, on a machine that will probably be enrolled. The lane stays fixed for a process, so item 13's proof still holds. The worker wrote its own restart because Tauri's exits even when the spawn fails, which would break "wall down stays Local with a message". Live proof on this Mac, local to local only: a new process, the old one gone first, the pipe bound again, the lane file with the same bytes and not rewritten, never in front.
- **Alternative not taken:** A hot switch in one process.
- **Item:** 29 (list item 26)
- **How to reverse:** `apps/agent/src/wall.rs`, the switch parts of `lane.rs` and `tray.rs`.

## D88
- **Decision:** Open points of the wall switch, for the owner. Windows now shows two new tray lines on every machine ("Lab connection: on" and "Put the wall up (local only)"). Not run on Windows: the named pipe may still be open when the new process starts, and Velopack may apply a waiting update at the restarted start. After choosing Lab on a first run, before the restart, the menu offers only "Take the wall down". A request already on the wire when the wall goes up can still finish. The trusted-click check for the window's button lives in the page, not in Rust. The wall covers the Agent only: a Claude Code session with the dashboard connector still reaches the Lab (D57).
- **Why:** These need a Windows machine, an enrolled personal Mac, or the owner's ruling.
- **Alternative not taken:** None.
- **Item:** 29 (list item 26)
- **How to reverse:** Not a change. Proposed wording for ground rule 1, not applied: "The wall stays up during employer work. A machine also used for an employer's work is in the local lane whenever that work is under way. Only the owner, by his own click, takes the wall down. No agent, test or build run enrolls such a machine or takes its wall down."

## D89
- **Decision:** The Terminal alone is built (list item 27, filed as 30). One answer, read once at start, says whether this is a connected Terminal: true when the Agent's program is where `sibling_exe` says it would be. A leftover Agent home does not count. Alone, the Terminal shows no Agent chrome, starts no link thread, never touches the pipe path or the Agent home, and shows none of the words Agent, Lab, approval, recipe, enroll or connect. `scripts/build-mac.sh --terminal-only` builds the same outer bundle with no helper app. Connected, the app menu gains "Start the Agent", enabled only while the link is down (the gap of D82). `docs/plain-and-connected.md` lists each feature as plain or connected and what a plain terminal user would miss today.
- **Why:** The owner's word: the Terminal must work as a normal terminal for everyone, and the connected features are extras. On Windows the answer is always yes in this run, so Windows behaviour is the same.
- **Alternative not taken:** A setting or a flag that hides the Agent parts; a second program.
- **Item:** 30 (list item 27)
- **How to reverse:** `apps/terminal/src/connected.rs` and its callers.

## D90
- **Decision:** Limits and open questions of the Terminal alone. First limit: the Terminal-only bundle cannot update itself, because the Agent is the program that updates. It has the same name and identifier as the full package (`com.626labs.terminal`). `mdv` still installs under `~/.626labs/terminal/bin`, a folder name a plain user would probably not want. Windows has no Terminal-only package and still shows "Agent: not connected" when alone. One string was left: "approvals are unavailable" in `pty_write` and `doc_quote`, reachable only after a poisoned lock.
- **Why:** The public name, identifier, licence and update path are the owner's and the dashboard Architect's to rule on (the bridge packet of this run asked). Changing the left string would change a Windows pin.
- **Alternative not taken:** Inventing a public name or a second updater in this run.
- **Item:** 30 (list item 27)
- **How to reverse:** Not a change.

## D91
- **Decision:** I changed the release check in `scripts/build-mac.sh` and the bundle test in `scripts/smoke-agent-mac.sh` to read the program's bytes (`grep -a`) and not the output of `strings` (commit `37756f9`, on item 30's branch, mine).
- **Why:** The item 30 worker found that `strings` lists only text that ends at a zero byte or a line end, and Rust's text has neither. I confirmed it: a debug program holds `LABS_SMOKE` 2 times in its bytes and `strings` shows 1. So the check that no smoke word or loopback address ships in a release program could pass falsely. With the byte check, all 3 release programs hold 0 of each forbidden text, and both release bundles pass the signature check.
- **Alternative not taken:** Leave it for the owner as a finding.
- **Item:** 30
- **How to reverse:** Revert the commit.

## D92
- **Decision:** Item 31 (list item 23) wrote `docs/mac-parity.md`, completed the macOS part of the guide, the README and the repo map in CLAUDE.md. The parity table has 115 rows: 29 done, 73 done with a difference, 13 not done. Ground rules 2 and 7 now name the macOS places (the login Keychain, `~/.626labs/agent/`). Ground rule 1 is untouched.
- **Why:** The brief's last "done when" line. I checked every proof name in the table myself: 105 test names against `cargo test --workspace -- --list` and 36 smoke step names against the smoke scripts, 0 missing. Only `.md` files changed. The worker also fixed 3 wrong rows in `docs/plain-and-connected.md` (the Windows shell list, the image paste key, the menu name).
- **Alternative not taken:** A table that marks a row done from the list's promise and not from a test.
- **Item:** 31 (list item 23)
- **How to reverse:** Revert `21b2462`.

## D93
- **Decision:** The close-out gates of vibe-test and vibe-sec were not run. The repo's own checks stand in, on the integration branch: fmt, clippy with warnings as errors, `cargo test --workspace` (659 pass), the secret scan, the Windows type check, and the quiet smoke run (0 of 13 samples in front).
- **Why:** Neither gate can assess this repo today. The vibe-test audit declines a repo with no JS or TS manifest as `unsupported-stack`, which its gate turns into exit 2. The vibe-sec gate reads a cached audit, the repo has none and no pinned tier, and the plugin's command-line program is not built in this seat's plugin cache. The unattended rules name this fallback.
- **Alternative not taken:** Run a full vibe-sec audit at the end of an unattended run. It is a separate piece of work, and the held stack is the surface that needs it, not the integration branch.
- **Item:** close-out
- **How to reverse:** Run `/vibe-sec:audit` on the tip of the held stack on a personal Mac.

## D94
- **Decision:** The ledger and the brief keep four statements that later entries overtook. They stay as written, with this note. D5 and the brief say the work lane has no switch in the app: D87 added the wall switch on the owner's word. The brief says Windows code paths do not change: D76, D87 and D88 list the changes that reach Windows. D89 says the Terminal alone shows none of the Agent words: D90 names the one string left. The failing signature check of the packed bundle is in D81, and D83 holds the other findings of item 21.
- **Why:** The item 31 worker listed these contradictions. A ledger is a record in time order, so I did not rewrite old entries.
- **Alternative not taken:** Edit D5, D89 and the brief.
- **Item:** close-out
- **How to reverse:** Not a change.

## D95
- **Decision:** The owner chose the real fix for the pipe gap of D49 (2026-12-25): the gap is not accepted for a first Mac build. My recommended design, to build on a personal Mac, is an XPC service that the Agent's LaunchAgent registers, with a code-signing requirement that each side sets on its connection. It was not built in this run.
- **Why:** The owner's word. Of the two designs D49 names, the socket pair needs the Agent to be the Terminal's parent, and a person starts the Terminal from the Dock or Finder. The XPC design keeps that. It needs two things this Mac must not have: a signing identity with a team (item 24) and a service registered with launchd under the real `~/Library/LaunchAgents`.
- **Alternative not taken:** Accept the gap for a first build; the Agent starts the Terminal with an inherited socket pair.
- **Item:** after the run (item 10's gap)
- **How to reverse:** Not a change yet. The order for a first Mac release becomes: item 24 (signing), then the pipe fix, then the review of the held stack from item 10 down.

## D96
- **Decision:** The plain Terminal's public name is "Terminal 626" (the owner, 2026-12-25). Not applied to code yet.
- **Why:** The owner's word, in answer to the open question of D90. Open under it: whether the full package takes the same name, the bundle identifier, and the licence. The identifier freezes at the first signed release.
- **Alternative not taken:** Keep "626 Labs Terminal" for both.
- **Item:** after the run (item 30)
- **How to reverse:** Not a change yet.

## D97
- **Decision:** The findings for the Windows side stay in the repo (the owner, 2026-12-25). The run folder (brief, list, ledger, report) is committed on `cart/mac-port`, without `state.json`.
- **Why:** The owner's word. `state.json` holds absolute paths of the build machine, so it stays untracked; the run helper still reads it at the push step. The repo is public: a push of this branch publishes the ledger and the report, with the open findings on the shipped Windows build and the pipe gap.
- **Alternative not taken:** Keep the findings on the dashboard only.
- **Item:** close-out
- **How to reverse:** Revert the commit on `cart/mac-port` before a push.

## D98
- **Decision:** Ground rule 1 has the wording that the owner approved (2026-12-25): "The wall stays up during employer work." The caution "Do not connect a machine that belongs to an employer" in the Status view and the guide stays.
- **Why:** The owner said yes to the wording. Three places quote the rule as a rule (`CLAUDE.md`, the module comment in `lane.rs`, `docs/phone-approvals.md`), so they changed together. The caution is product text for every user, tests pin it, and it is stricter than the rule. The owner approved a change to the rule, not to that text.
- **Alternative not taken:** Change the caution to match the rule.
- **Item:** 32
- **How to reverse:** Revert `74b5a76`.

## D99
- **Decision:** The name Terminal 626 goes on every surface that macOS shows and on the surfaces that Windows and macOS share (window title, header, reply texts, `mdv` message). The Windows menu package's display name and the menu text "Open in 626 Terminal" keep the old words.
- **Why:** The owner said "one name for both" (2026-12-25). A shared string cannot have two names. The two Windows-only places need a re-pack and a look at Explorer, and this Mac cannot do either. No program code depends on the bundle's name. Risk: the Lab or the dashboard could match the old reply text "Opened a tab in the 626 Labs Terminal."; that was not checked.
- **Alternative not taken:** A macOS-only name through `tauri.macos.conf.json` and a branch in the page. It would leave one product with two names.
- **Item:** 33
- **How to reverse:** Revert `3aec874`.

## D100
- **Decision:** "Start the Agent" is in the list that makes the app menu. It is not put in afterwards. A test pins that `menu.rs` has no later insert.
- **Why:** With the item put in after the submenu was made, a real open event (`open -g` to the debug bundle) brought the window to the front for about 0.6 s at the end of a default smoke run: 2 of 55 to 58 samples in 6 runs. Bundles from items 21 and 29 gave 0, the bundle from item 31 gave 2, a build with the item off gave 0, and the item built with the menu gave 0 in 3 runs. Why the framework's insert has this effect is not known.
- **Alternative not taken:** Leave the item out of quiet smoke runs. That hides the fault and does not remove it.
- **Item:** 34
- **How to reverse:** Revert `e98ce39`.

## D101
- **Decision:** A smoke run counts its looks with the screen locked and says that such a run does not show that a window stays back. It does not fail.
- **Why:** A locked screen keeps every app back, so "0 in front" then says nothing. Item 30's bundle runs passed at 21:26 on 2026-12-24 with the display off since 20:59, and the fault of D100 passed with them. The statement "0 in front" for the bundle runs of items 30 and 31 was wrong, and the report now says so. A failure would stop every unattended run, because those happen with the screen locked.
- **Alternative not taken:** Fail a run made with the screen locked.
- **Item:** 34
- **How to reverse:** Revert `e98ce39`.

## D102
- **Decision:** The hand check does not need a personal Mac. The caution "Do not connect a machine that belongs to an employer" is replaced in the Status view, the guide and the hand check by the words of ground rule 1.
- **Why:** The owner asked why a personal Mac was needed, when the 626 Labs infrastructure and his own account are on this machine. The requirement came from the old rule 1. What remains is a limit on agents, not on machines: no agent enrolls a machine, takes its wall down, touches the real Keychain or installs the app. A person does those by hand. Not judged here: an employer's own policy for its laptop.
- **Alternative not taken:** Keep the caution for other people who use the product.
- **Item:** 35
- **How to reverse:** Revert `f091772`.

## D103
- **Decision:** The signed macOS release is a CI job. `release-mac` in `release.yml` runs after the Windows job, only while the repository variable `MAC_RELEASE` is `on`. `release-mac-dry-run.yml` runs the same steps by hand from `main` and makes no tag and no release. `scripts/release-mac.sh` holds the logic and refuses to run outside GitHub Actions.
- **Why:** No Mac needs the certificates, as in Sanduhr. Apple has no login like the one that signs for Windows, so the certificates and the notary key are secrets of the `release` environment. The job is off by default so that a Windows release does not change. vpk's own program text shows that `--signDisableDeep` signs only what vpk adds and the outer app, and that vpk staples. Every check stops the job. A signing test on this Mac with a keychain and a certificate of my own making was not done: the dry run on a GitHub runner is the test.
- **Alternative not taken:** A signing step on the owner's Mac (`release.sh` style), and one workflow file with a `workflow_dispatch` trigger beside the tag.
- **Item:** 36
- **How to reverse:** Revert `bbc0647`. With `MAC_RELEASE` unset the job does nothing.

## D104
- **Decision:** On the owner's word (2026-12-25): `cart/mac-port` and the held branches 10 to 34 were pushed, PR #114 was opened and then merged into `main` (`91daa6e`), with a merge commit. The held branches have no pull requests.
- **Why:** "push it", then "merge please". CI passed twice on PR #114: the Windows job, the macOS job, the secret scan and GitGuardian. That was the first run of the Windows tests on this work. Before the push, every commit carried the GitHub noreply address, and the pushed diff held no home path, mail address or employer name.
- **Alternative not taken:** Stacked pull requests for the held branches at the same time. They wait for the hand check.
- **Item:** push step
- **How to reverse:** Revert the merge commit on `main`.

## D105
- **Decision:** The hand check started on 2026-12-26, on the Mac of the run, by the owner. Results go into `docs/mac-parity.md`, one group in each commit. "Build and first run" steps 4 to 9 pass. "Lanes and the wall" steps 1, 2 and 5 pass. Steps 3 and 4 of that group wait for the owner's own click.
- **Why:** These are the first results from a person's eyes. The release bundle opened from `/Applications` with no Gatekeeper message. The Agent stayed off until "Start the Agent". With the wall up, the running Agent had 0 network sockets in 30 looks over 60 seconds, no `machine.json` and no Keychain item. An agent read those from outside and changed nothing.
- **Alternative not taken:** One commit at the end of the whole hand check.
- **Item:** 37, 38
- **How to reverse:** Revert `3ce1de5` and `20cdb89`.

## D106
- **Decision:** The wall's words changed after the owner's first look. The switch reads "Take the wall down…" and "Put the wall up". In the local lane, Status reads "Wall up. The Agent sends nothing to the Lab." and the enrollment part no longer repeats "Local only." A copy with no updater says "Updates: off for this copy".
- **Why:** The owner called the first words "a little awkward" and approved new ones. "This Mac sends nothing" became "The Agent sends nothing": the wall covers the Agent only, and a Claude Code session with its own Lab connector is not behind it. The update library makes no updater in a bundle with no update helper, so "Up to date" was a guess there. The owner saw the new words and said they look good.
- **Alternative not taken:** Keep one state line for the menu and for Status.
- **Item:** 39
- **How to reverse:** Revert `5a23c70`.

## D107
- **Decision:** The Agent smoke run notes the state of the real `~/.626labs` and the real login item at its start, and checks that nothing changed. It no longer needs both to be absent.
- **Why:** After the owner's install the run failed 2 checks, though it had touched neither. A check that passes only on a clean machine stops being run once the product is in use. A real Agent that is running still takes the launch over, so the owner quits it first.
- **Alternative not taken:** A flag to skip the two checks.
- **Item:** 40
- **How to reverse:** Revert `8e478d2`.

## D108
- **Decision:** On the owner's word (2026-12-27) the 25 held items became 25 stacked pull requests, #117 to #141, one for each item. After CI passed on all of them, the stack was folded from the top down and #117 went into `main` (`38c4896`).
- **Why:** One pull request for each item follows ground rule 8, and a stacked base shows one item in each diff. CI at every level ran the Windows tests on this code for the first time, so a failure would have named its item. None failed. The fold was the owner's choice over 25 merges into `main` in order: each item keeps its pull request and its merge commit, and `main` got one CI run. While that CI ran, `main` moved to 0.17.0 and five version lines conflicted. The merge was pinned to its exact commit, so nothing went in until `main` was merged into the branch and CI passed again.
- **Alternative not taken:** One pull request of the tip into `main`. 25 merges into `main` in order, with a CI run for each.
- **Item:** 10 to 40
- **How to reverse:** Revert the merge commit `38c4896` on `main`.
