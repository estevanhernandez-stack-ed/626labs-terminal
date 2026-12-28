# Run Report: mac-port

35 merged, 0 held, 4 parked, 1 stopped.

The macOS port is built to parity on branches. On 2026-12-25, on the owner's word, `cart/mac-port` and the 19 held branches were pushed, and PR #114 opened `cart/mac-port` into `main`. The owner said "merge" the same day: PR #114 is merged (`91daa6e`). On 2026-12-27, on the owner's word, the 25 held items went into `main` as pull requests #117 to #141 (see "Merged on 2026-12-27"). The whole port is in `main`. No macOS package is released. The 4 parked entries are a renumbering, not failures (see Parked). Read "What the run did on this Mac" before anything else if you only have two minutes.

| State | Items | What it means |
|---|---|---|
| Merged | 1 to 21, 25, 28 to 40 | The Terminal on macOS, in `main` since PR #114. The Agent, the pipe, the lanes, the wall, the package, the release job and the docs, in `main` since PR #117. |
| Held | none | All 25 held items are merged. |
| Parked | 22, 23, 26, 27 | Bookkeeping only. Filed again as 28, 31, 29, 30 and built there. |
| Stopped | 24 | Signing, notarization, the release job. Written up below. Item 36 then built the job; it has not run signed. |

## Merged on 2026-12-27 (PRs #117 to #141)

The owner said "go on the PRs", then "the faster way".

- **25 stacked pull requests.** #117 (item 10, into `main`) to #141 (item 40). Each was based on the branch before it, so each diff showed one item.
- **CI passed on all 25.** 100 of 100 checks: the Windows job, the macOS job, the secret scan and GitGuardian. This was the first run of the Windows tests on the Agent, pipe and lane code.
- **The fold.** #141 down to #118 were each merged into the branch before them. #117 then held items 10 to 40, with the same content as the old tip.
- **A conflict on the way.** While CI ran, `main` moved to 0.17.0 (the right-click menu and its release). Five manifest files conflicted, each on the version line beside the new name. `main` was merged into the branch (`911b14e`): version 0.17.0, name Terminal 626. Checked again: 1,034 tests, lint, the scan, the Windows type check, the Terminal smoke run.
- **The merge.** #117 went into `main` as `38c4896` after a green CI run on `911b14e`.
- **After it.** Windows releases 0.18.0 and 0.18.1 were tagged from `main` with the port in it. The job `release-mac` was skipped in both, as designed: the variable `MAC_RELEASE` is not set, and no Apple secret exists. No macOS package is released.

What the merge changes on Windows: the name Terminal 626 (item 33), the wall's words (item 39) and the two Resume changes (item 19) are in the Windows releases from 0.18.0 on.

Still open after the merge:

- The pipe gap of item 10 (D49). The real fix comes before a first Mac build (D95).
- The signed release: the Apple certificates, the 6 secrets, the dry run (`docs/mac-release.md`).
- The rest of the hand check (`docs/mac-parity.md`).

## Pushed on 2026-12-25 (PR #114)

- **Integration branch:** `cart/mac-port` (base `2798b24`, `main` at v0.16.0)
- **Commits:** 22 commits, 10 of them merges, one merge for each item:
  - `229aead` item 01 baseline: the workspace builds and tests on macOS
  - `d802ded` item 02 shells: zsh and bash tabs on a Unix pty
  - `a15fb08` item 03 smoke: the quiet smoke run of the window
  - `2940f1b` item 04 keys: the Mac key table, the menus, paste
  - `f9edca2` item 05 folders: folder rules and the tab title
  - `6de595b` item 06 md-panel: the Markdown panel and its file check
  - `f1bf5aa` item 07 edit-mdv: the editor, `mdv`, quote to tab
  - `3ce5fe4` item 25 windows-pins: every source pin runs on both platforms
  - `5f13beb` item 08 bundle: `626 Labs Terminal.app` from `scripts/build-mac.sh`
  - `7e53cac` item 09 finder: Dock drop, "Open With", `open -a`
- **Checks at close, on `cart/mac-port`:** `cargo fmt --all --check` clean. `cargo clippy --workspace --all-targets -- -D warnings` clean. `cargo test --workspace`: 659 passed, 0 failed. Secret scan clean. Windows type check clean. `scripts/smoke-mac.sh` exit 0, with the window in front in 0 of 13 samples.
- **Close-out gates:** not run. The vibe-test audit declines a Rust workspace, and the vibe-sec gate needs a cached audit that this repo does not have. The checks above stand in (D93). A full `/vibe-sec:audit` on the tip of the held stack is worth a session on a personal Mac.
- **Windows:** type-checked from this Mac for items 25 and later. Never built, linked or tested. CI on the PR is the first real Windows proof.

To push and open the PR:
```bash
git push -u origin cart/mac-port
gh pr create --base main --head cart/mac-port \
  --title "macOS: the Terminal (mac-port items 1 to 9 and 25)" \
  --body "The Terminal on macOS. Run report: docs/cart-runs/2026-12-24-mac-port/report.md"
```
The owner said "push it" on 2026-12-25. CI on PR #114 passed on its first run: the Windows job (`rust`, 7m44s), the macOS job (`rust-macos`), the secret scan and GitGuardian. That was the first run of the Windows tests on this work. The merge waits on the owner's word. The held branches are on the remote with no pull requests. The run folder is committed on this branch on your word (D97), without `state.json`. The repo is public: a push publishes the ledger and this report, with the open findings on the shipped Windows build.

One note for this branch: its `scripts/smoke-mac.sh` has the older way to read the front app. Commit `6c3611c` on the held stack has the form that macOS 27.3.1 needs for certain. Cherry-pick it if the stack does not merge soon.

## The held items (all merged on 2026-12-27)

This section is the review guide as it stood before the merge. One stack: each branch was built on the one above it. The tip, `cart/mac-port--40-smoke-beside-an-install`, held all of it.

- **Item 10: the pipe on a Unix socket** (`cart/mac-port--10-pipe`, `653610e`)
  - Look at: `crates/pipe/src/unix.rs`, the peer check.
  - Held because: it decides who may talk to the Agent on the machine. **Known gap (D49):** a process of the same user can pass the peer check and pose as the Terminal. Read this one first. Everything below inherits it.
  - Stacked on this hold, also held:
    - **Item 11: the Agent's path rules on macOS** (`--11-agent-paths`, `ec9e5bb`, `eb71e47`). Look at the text-first path check and the refused look-up prefixes (D51, D52). Held because it decides which folders the Agent may touch.
    - **Item 12: the machine key in the Keychain** (`--12-keychain`, `0279e6d`). Look at `apps/agent/src/keystore.rs`. Held because it is the machine's key. The 3 real-Keychain tests are ignored and were never run here.
    - **Item 13: the two lanes** (`--13-lane`, `317c07f`). Look at `apps/agent/src/lane.rs` and its two source pins. Held because it decides whether a machine may reach the Lab.
    - **Item 14: the Agent in the menu bar** (`--14-menu-bar`, `34583b3`). Look at `mac_menu.rs`, `startup.rs` (the LaunchAgent file), `scripts/smoke-agent-mac.sh`.
    - **Item 15: the Agent's actions** (`--15-actions`, `fe6c099`). Look at `mac_desktop.rs`: every act goes through `/usr/bin/open` with a fixed argument list (D61).
    - **Item 16: approval tabs** (`--16-approval-tabs`, `2a0580c`). Look at `send_line`, `check_command`, and `pty/unix_tests.rs`. Held because it is the gate before a command runs. An approved line is typed into your shell (D65).
    - **Item 17: recipes for zsh and bash** (`--17-recipes`, `8adabaa`, `35cf85a`). Look at `recipes_unix.rs` and `crates/pipe/src/text.rs`. Held because it defines what may run. **A hole was found and closed here (D70):** non-ASCII text could act as key bindings in the shell. Commands and recipe values are now ASCII only.
    - **Item 18: result marks** (`--18-results`, `b638b36`). Look at `shell_report.zsh`, `shell_report.bash`.
    - **Item 19: Resume** (`--19-resume`, `e1ee849`). Look at `resume/unix.rs`. Two changes reach Windows (D76).
    - **Item 20: Remote Control sessions** (`--20-sessions`, `6c3611c`, `9fd34b4`). Look at `sessions_unix.rs`: where `claude` is found, the watcher, the kill guard. Held because it starts programs. No real `claude` was started here.
    - **Item 21: the updater and the package** (`--21-updater-package`, `8780b4f`). Look at `updater.rs`, `agent_start.rs`, `scripts/pack-mac.sh`. The packed bundle fails `codesign --verify` until item 24 signs at pack time (D81).
    - **Item 28: notification buttons** (`--28-notify-buttons-2`, `098cae7`). Look at `mac_notify.rs`. Two behaviours to confirm (D86).
    - **Item 29: the wall switch** (`--29-wall-switch-2`, `47c5d6f`). Look at `wall.rs` and the fail-closed order. Held because it changes whether a machine may reach the Lab.
    - **Item 30: the Terminal alone** (`--30-terminal-alone-2`, `777226c`, `37756f9`). Look at `connected.rs` and `docs/plain-and-connected.md`.
    - **Item 31: guide, repo map, parity table** (`--31-docs-2`, `21b2462`). Look at `docs/mac-parity.md` first: 115 rows, 29 done, 73 done with a difference, 13 not done. Documents only. Ground rules 2 and 7 gained the macOS places; ground rule 1 is untouched.
    - **Item 32: ground rule 1** (`--32-ground-rule-1`, `74b5a76`). The wording that you approved, in `CLAUDE.md`. The module comment in `lane.rs` and `docs/phone-approvals.md` quote the rule, so they changed with it (D98).
    - **Item 33: the name Terminal 626** (`--33-terminal-626`, `3aec874`). 30 files. The bundle is `Terminal 626.app`. The window title, the header and the reply texts are shared with Windows, so they change there too. Two Windows-only places keep the old words (D99).
    - **Item 34: the quiet open event** (`--34-quiet-open-event`, `e98ce39`). Look at `menu.rs`. It fixes a fault from item 30 that a locked screen hid (D100, D101).
    - **Item 35: the caution says what rule 1 says** (`--35-rule-1-wording-in-docs`, `f091772`). The Status view, the guide and the hand check no longer tell a person not to connect an employer's machine. They say that the wall stays up during an employer's work (D102).
    - **Item 36: the signed macOS release job** (`--36-mac-release-job`, `bbc0647`). Look at `scripts/release-mac.sh` and `docs/mac-release.md` first. The job is off until you set the secrets and the variable `MAC_RELEASE`. No signed run has happened (D103).
    - **Items 37 and 38: hand check results** (`--37-hand-check-first-run`, `3ce1de5`; `--38-hand-check-lanes`, `20cdb89`). Documents only. The owner did "Build and first run" steps 4 to 9 and "Lanes and the wall" steps 1, 2 and 5 by hand on 2026-12-26. All passed (D105).
    - **Item 39: the wall's words** (`--39-wall-wording`, `5a23c70`). Look at `tray.rs` and `wall.rs`. Shorter switch labels, one state line in Status, and an update line that does not say "Up to date" for a copy with no updater. The labels change on Windows too (D106).
    - **Item 40: the Agent smoke run beside an install** (`--40-smoke-beside-an-install`, `8e478d2`). The run compares the real Agent home and login item with their state at its start (D107).

### Your decisions, in order of weight

1. **The pipe gap (D49).** A process of your own user can pose as the Terminal on the pipe. It could then answer approvals with no person, timed ones included. Every other user is refused. Accept it for a first Mac build (Windows is open to a same-user process by other means), or choose the real fix first. The real fix is another design: an XPC service with a code-signing requirement, or the Agent starting the Terminal with an inherited socket pair.
2. **Ground rule 1.** You said the real rule is the wall. Proposed text, not applied: "The wall stays up during employer work. A machine also used for an employer's work is in the local lane whenever that work is under way. Only the owner, by his own click, takes the wall down. No agent, test or build run enrolls such a machine or takes its wall down."
3. **Typed commands (D65, D70).** An approved line is typed into an interactive shell. The ASCII rule closes the known hole. The deeper fix is to deliver the command through a private file and type one fixed line. Windows PowerShell was not examined for the same class of problem.
4. **The plain Terminal as a product (D69, D90).** Public name, bundle identifier, licence, and an update path. The Terminal-only bundle cannot update itself today. These freeze at the first signed release.
5. **Questions as notifications (D86).** A question with 1 to 4 choices shows only as a notification on macOS, as on Windows. Folder approvals get buttons too. Confirm on a personal Mac, or tell me to keep the window.
6. **The wall covers the Agent only (D57).** A Claude Code session with the dashboard connector still reaches the Lab from a work machine.
7. **Adopt the Windows type check (D39)?** `wincheck.sh` lives in the run's work folder, not in the repo. It caught real breaks. It needs a small stub folder and the Windows Rust target.

### Your answers (2026-12-25)

- **The pipe gap:** the real fix comes first (D95). The gap is not accepted for a first Mac build. Recommended design: an XPC service with a code-signing requirement. It needs a signed build and a personal Mac.
- **Ground rule 1:** you approved the wording on 2026-12-25. Item 32 applies it (D98). The Status view and the guide still tell a person not to connect a machine that belongs to an employer. That caution is stricter than the rule, and I left it.
- **The name:** "Terminal 626", for the Terminal alone and for the full package (D96, D99). Item 33 applies it. The identifier stays `com.626labs.terminal`, and the Agent keeps its name. Open: the licence, the update path of the Terminal alone, and two Windows-only places (the menu package's display name, and the menu text "Open in 626 Terminal").
- **The Windows findings:** they stay in the repo (D97). This run folder is committed on `cart/mac-port`.
- **The hand check:** accepted as the next step. You then asked why it needs a personal Mac. It does not (D102): a person does it by hand on any Mac, and no agent does. The Lab steps need the wall down, by your own click.
- **Signing:** no Mac holds the certificates. CI signs and notarizes (item 36, D103).

### A correction (2026-12-25)

This report said that no bundle smoke run came to the front. For items 30 and 31 that was not a real measure. Their bundle runs happened with the screen locked, and a locked screen keeps every app back.

With the screen unlocked, the bundle from item 31 was in front in 2 of 57 samples, about 0.6 s at the end of the run. A real open event caused it. The bundles from items 21 and 29 pass with 0. The cause was the "Start the Agent" menu item of item 30, which was put into the app menu after the menu was made (D100).

Item 34 fixes it: 0 of 55, 0 of 55 and 0 of 51 samples with the screen unlocked. Both smoke scripts now say when the screen was locked (D101). On 2026-12-25 the failing runs took the keyboard focus on this Mac about 8 times, for about 0.6 s each.

### Findings on the Windows side

None of these was changed. The Windows agent should read them.

- A failed read of the machine key can lead to a new key that overwrites the old one (found in item 12; the Mac form refuses, D55).
- The result nonce is readable by code in the tab (D74).
- A refused flag in quotes still leaves a Resume record (item 19).
- The Stop hook start also runs the Velopack start-up code, so a waiting update can apply in the middle of a session (D83).
- Typing is not blocked while the approval bar is up, so half-typed text is put in front of the approved command. Look-alike letters and non-breaking spaces show raw on the bar (D67).
- The wall switch adds two tray lines on every Windows machine. The restart after a switch was never run on Windows: the named pipe may still be open when the new process starts (D88).
- The Resume button now ignores a click that is not a person's, and `tab_resume` goes through `send_line` (D76).
- `strings` misses text in a Rust program. Check the Windows release scripts for the same pattern (D91).

## Parked

None of these is a failure. I started item 22 before item 21 existed. The run helper could not make the worktree and parked the item, and a parked item cannot start again. Three items depended on it. I filed all four again with the same text (D84).

- **Item 22: notification buttons** (`cart/mac-port--22-notify-buttons`, no such branch)
  - Failure: `git worktree add` failed, because the branch it builds on did not exist yet. My mistake in the order.
  - Tried: nothing was built under this number.
  - Next move: none. Built as item 28.
  - Dependents parked with it: 26 (built as 29), 27 (built as 30), 23 (built as 31).

## Stopped

- **Item 24: signing, notarization and the macOS release job**
  - Surface: credentials, signing keys, a release.
  - What it would take:

    **What you do (about an hour, on your Apple Developer account):**
    1. Make two certificates for 626Labs LLC: Developer ID Application (signs the apps) and Developer ID Installer (signs the `.pkg`). Apple is the only issuer. The Azure signing that the Windows job uses cannot sign for macOS.
    2. Make an App Store Connect API key for the notary service (issuer id, key id, the `.p8` file).
    3. Store them as secrets of the GitHub `release` environment: the two `.p12` files as base64, their password, and the three notary values. Nothing goes in the repo, a log or a chat. This is the same pattern the Sanduhr Mac release uses.
    4. Answer decision 4 above first. The packId `626Labs.Agent`, the bundle identifiers `com.626labs.terminal` and `dev.626labs.agent`, and the channel `osx` cannot change after the first signed release without stranding installs.

    **What an agent builds in one PR (item 36 built this on 2026-12-25; the certificates stay in CI, and no Mac gets them):**
    1. A job `release-mac` in `.github/workflows/release.yml`: `runs-on: macos-latest` (GitHub-hosted, per the repo rule), `environment: release`, the same triggers as the Windows job.
    2. Steps: checkout, the pinned Rust toolchain, `cargo test --workspace`, `vpk` at the pinned `VPK_VERSION` (1.2.161 today).
    3. Import both certificates into a temporary keychain on the runner. Store the notary profile in that keychain with `xcrun notarytool store-credentials`. Delete the keychain in an `always()` step.
    4. Sign inside out. `scripts/build-mac.sh` signs ad hoc today. It needs a mode that signs with the Developer ID identity and the hardened runtime: first the Agent helper app with `packaging/mac/agent.entitlements`, then the outer app with `packaging/mac/terminal.entitlements`.
    5. Pack with `scripts/pack-mac.sh` plus the signing arguments of `vpk pack`: `--signAppIdentity`, `--signInstallIdentity`, `--notaryProfile`, `--keychain`, `--signEntitlements packaging/mac/terminal.entitlements`. **This is the step that repairs the broken seal of D81:** `vpk` adds its update helper and two version files after our signing, so the outer bundle must be signed at pack time. `--signDisableDeep` exists so that `vpk` does not sign the helper again with the wrong entitlements. I did not verify that combination. Test it on the first dry run.
    6. Fetch the prior release for deltas with `vpk download github --channel osx`, as the Windows job does for its channel.
    7. Checks that fail the job: `codesign --verify --deep --strict` on the packed bundle; `codesign -d --entitlements` on the helper shows the Agent's entitlements, not the Terminal's; `spctl -a -vv -t exec` on the app and `spctl -a -vv -t install` on the `.pkg` both say accepted and notarized; `xcrun stapler validate` on the app and the `.pkg` (the Velopack docs do not say whether `vpk` staples, so the job staples if the check fails, then checks again); the byte check that no smoke word or loopback address is in a release program (already in `build-mac.sh`, fixed in D91).
    8. Upload to the same draft GitHub Release as Windows with `vpk upload github --channel osx`. The Mac job must add to the draft, not replace it: read the `vpk upload` help for the merge option and make the Mac job `needs` the Windows job. The assets are the `.pkg`, the portable zip, the full package and `releases.osx.json` beside the Windows feed.

    **Open points for that PR:**
    - Apple silicon only, or a universal build. This run built for this Mac's own architecture only.
    - A key that an ad hoc build stored in the Keychain is tied to that build's signature. Expect a signed build to ask again or to need a new enrollment.
    - Not verified in this run, all from D83: whether `open` passes the Velopack first-run variable through, an update between two versions, and the admin prompt for an app in `/Applications`.
    - The updater adds a second TLS stack to the Mac build (`ureq` 3 with `aws-lc-rs`, a C build). Accept or replace before a release.

    **Hand check after the first signed build, on a personal Mac:** install the `.pkg`, open the app with no Gatekeeper warning, then publish a second version and confirm the update applies and the Agent comes back.

## Decisions to skim

Full ledger: `decisions.md`, D1 to D108. Highest stakes:

- D49: the pipe's peer check on macOS has a known gap for a process of the same user. Held, not fixed.
- D56, D87: one build, two lanes, fixed for the life of a process. The wall switch writes the lane and restarts, and it fails closed.
- D70: non-ASCII text could act as key bindings in zsh and bash. Commands and recipe values are ASCII only on macOS.
- D65: an approved line is typed into the person's shell, with a list of refusals for what a shell would not run as shown.
- D54, D55: the machine key lives in the login Keychain. A failed read never leads to a new key.
- D61: every act of the Agent goes through `/usr/bin/open` with a fixed argument list and no shell.
- D80, D81: one bundle with the Agent as a helper app. Velopack packs it, and the seal breaks until signing happens at pack time.
- D89, D90: the Terminal alone, and its limit: no self-update.
- D85, D86: notification buttons need the Mac unlocked. A short question no longer opens the window.
- D39, D40: the Windows type check from the Mac, and six stale pins updated and none loosened.
- D84: four items filed again under new numbers.
- D91: `strings` misses text in a Rust program. The release check now reads bytes.

## Left untouched

Uncommitted files in your tree at run start. The run cut from the last commit and did not stash, reset or check out over them.
- None. Your tree is on `main` at `2798b24`. The only new thing in it is this run folder.

## What the run did on this Mac

This Mac is an employer machine. These are all the traces and slips, stated plainly.

**Never done:** the Mac was not enrolled. The product never called the Lab. The Agent's connection loop never ran. The real Keychain was never touched. No real `claude` was started. No release bundle was run. No `.pkg` was opened and nothing was installed. No notification was posted and the notification permission was never asked for. Nothing was pushed, and no PR, tag or release was made.

**What ran:** debug builds only. The Terminal ran through `scripts/smoke-mac.sh` in a temporary home, never in front. The Agent ran only through `scripts/smoke-agent-mac.sh`, in the local lane, in a temporary home, with a menu bar icon for a few seconds each time.

**Traces left in your home, not removed:**
- 9 lines `printf 'smoke-%s\n' 626` in `~/.zsh_history`, from early smoke runs before the temporary home covered the shell (D23).
- The folders `~/Library/WebKit/terminal` and `~/Library/Caches/terminal`, from the same early runs. To remove them: `rm -r ~/Library/WebKit/terminal ~/Library/Caches/terminal`.
- Rust, installed with rustup in the home folder, with no change to a shell profile (D3).

**Traces outside your home folder tree of projects:**
- The work folder `~/.cwt/626labs-terminal-mac-port/`: the worktrees, one shared build folder, `vpk` 1.2.161 in `tools/` (installed with a tool path, not globally), the Windows type check script and its stubs. Delete it after the branches are pushed or merged; the branches live in the repo, not there.

**Slips, mine and the workers':**
- A worker's smoke script first removed its temporary folder with `rm -rf "$work"`. A safety check refused a probe of it, and the script was rewritten (D26). In item 17 a `rm -f` probe was refused in the same way.
- In item 4 a smoke step took the keyboard focus and the clipboard for a moment. The default smoke run now takes neither (D27).
- Each run of a bundle registered it with macOS as a handler for folders and Markdown. I removed the registrations after every run and checked for 0 (D43).
- I missed that 128 tests gated to Windows included source pins that should run everywhere. Item 25 fixed it and added the Windows type check (D37).
- The item 17 worker ran one `--ignored` test filter, which the rules forbid. The filter matched only its own throwaway test, so no Keychain test ran (D72).
- I ran one read-only `osascript` query of System Events while I examined a macOS change. It used an Automation permission. No script uses it.
- The Mac restarted for a macOS update to 27.3.1 during item 20. The tool that reads the front app changed its output, and I fixed both smoke scripts (D77).
- I started item 22 out of order and had to file four items again (D84).

## Milestones on the dashboard

All 10 are complete, and since 2026-12-27 all 10 are in `main`. Complete does not mean shipped: no macOS package is released.

| Milestone | Items | Where the work is |
|---|---|---|
| Mac 1: the workspace builds and tests on macOS | 1 | merged |
| Mac 2: the Terminal window runs on macOS | 2 to 5 | merged |
| Mac 3: the Markdown panel and the editor on macOS | 6, 7, 25 | merged |
| Mac 4: a local app bundle, and open from Finder | 8, 9 | merged |
| Mac 5: the user-only pipe and the Agent's path rules | 10, 11 | merged |
| Mac 6: the Keychain key and the work lane | 12, 13 | merged |
| Mac 7: the Agent in the menu bar, and its actions | 14, 15, 28 | merged |
| Mac 8: approvals, recipes, results and sessions | 16 to 20 | merged |
| Mac 9: the updater, the full package and the parity table | 21, 31 | merged |
| Mac 10: the wall switch and the Terminal alone | 29, 30 | merged |

On the dashboard, "Phase 3: Mac Agent" is done since the merge. The pipe fix and the Windows-only name places are open tasks.

## Hand check, by a person, on any Mac

The numbered walkthrough is in `docs/mac-parity.md` on the tip branch, under "Not checked on a screen or a real machine". It has 10 groups: build and first run, lanes and the wall, enroll and the Keychain, menu bar and actions, notifications, approvals and recipes, sessions, Finder, the updater and the package, the Terminal alone.

To start it (the wall stays up until you take it down yourself):
```bash
git fetch origin            # after the branches are pushed
git switch --detach cart/mac-port--40-smoke-beside-an-install
bash scripts/build-mac.sh --debug
```
Nothing on this list was seen by a person. The tests and the quiet smoke runs prove the logic. A screen proves the rest.
