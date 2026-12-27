# Run Brief: mac-port

## Ask
"hello, it is time to start on our mac version of 626Labs-Terminal. But I want to show off my automated infra by telling you this and then coming back to list of completed milestones. Use vibe-cart and take on an autonomous run. Give me any questions upfront and then list any decisions you had to make along the way. Let's aim for full parity when you are done"

Answers to the four questions asked before the run (2026-12-24):

1. This machine: "I want to build it so we have a work and personal lane. or the work is local only and we lean on claude RC to keep things going"
2. Milestones: on the dashboard and in the report.
3. Mac updates: Velopack, like Windows.
4. Push limit: local branches only.

## Source
- **Kind:** one-line ask, plus the dashboard task "Phase 3: Mac Agent" (`task-1797295891562-e91qtj95o`) on project 626 Labs Terminal (`n2GIzD2s53XQhw5FPCFW`).
- **Location:** pasted in chat. The Windows product at `main` (`2798b24`, version 0.16.0) is the parity reference.

## Intent
The Agent and the Terminal run on macOS and do what the Windows build does. A Mac has two lanes: a personal lane that enrolls with the Lab, and a work lane that is local only and uses Claude Remote Control for remote reach.

## Done when
- `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --all --check` pass on macOS.
- The Terminal window runs on macOS: tabs, shells, the Markdown panel, the editor, Finder entry points.
- The Agent builds for macOS with a Mac form of each Windows part: the user-only pipe, the path rules, the Keychain key, the menu bar item, start at login, notifications, the seven actions, approvals, recipes, timed approvals, sessions and the updater.
- The work lane exists: a Mac in that lane never enrolls and never calls the Lab.
- Each Windows feature has a line in `docs/mac-parity.md`: done, done with a difference, or not done with the reason.
- Windows code paths do not change. Windows CI proves that at the push step.

## Out of scope
- Signing, notarization and the macOS release job. They need credentials. Item 24 is a write-up only.
- Enrollment of this Mac. It is an employer machine (rule 1). No machine key, no call to the Lab, no LaunchAgent and no file in the real `~/.626labs` comes from this run.
- Changes to the Lab. The run does not touch the server.
- The Android widget, the machine feed page and the phone app. They are not part of the Cargo workspace.
- A Finder Sync extension. Finder entry points use document types and a Services entry.
- Any push, pull request, tag or release.

## Inferred
Each line is something the builder did not say. Each is also in `decisions.md`.
- "626Labs-Terminal" means the whole repo: the Agent and the Terminal. (from: the repo name, the README and the dashboard task "Phase 3: Mac Agent")
- The run is unattended. (from: "telling you this and then coming back to list of completed milestones")
- The two lanes are a mode of one build, kept in `lane.json`, and not two builds. (from: the answer to question 1)
- The work lane has no switch in the app. A person removes `lane.json` by hand to leave it. (from: rule 1, "Employer machines are never enrolled or targeted")
- The Mac port lives in the same crates behind `cfg`, and not in new Mac crates. (from: the non-Windows stubs already in the code)
- The Terminal items merge and the Agent items are held, as in the run of 2026-12-15. (from: `docs/cart-runs/2026-12-15-terminal-window/list.md`)
- Approval tabs run zsh on macOS, and a recipe's text value is a POSIX single-quoted literal. (from: `pick_approval_shell`, which takes PowerShell on Windows because the quoting holds only there)
- The Mac package is one app, `626 Labs Terminal.app`, with the Agent as a helper app inside it. (from: the macOS pattern for a main app with a login item; item 8 and item 21 confirm it against Velopack)
- Milestones on the dashboard are completed when their items are built and checked locally, merged or held. (from: the answer to question 2 and the push limit)

## Mode
- **Mode:** Unattended
- **Triggered by:** The ask said so. Auto mode is on in the session, so the permission preflight passes.


## Second word from the owner (2026-12-24, 17:23)

- One build with two lanes is right.
- This Mac will probably be enrolled later. What matters is the wall: while the owner works for the employer, the wall stays up and the Agent shares no communication with the Lab. The run does not enroll this Mac; the owner does that himself when he decides.
- The Terminal part must work as a normal terminal without the Agent, so it can be released to everyone who needs a better terminal. The aim for later iterate and competitor passes: the best terminal there is, with the connected features as extras for the owner and for people who join his site.

What the run did with it: items 26 (the wall switch) and 27 (the Terminal alone) were added; item 21 also builds a Terminal-only package; item 23's parity table marks each feature plain or connected.
