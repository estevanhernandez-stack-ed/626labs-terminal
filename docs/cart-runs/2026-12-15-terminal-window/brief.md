# Run Brief: terminal-window

## Ask
"And please take the next large section of this. Use Vibe Cartographer to autonomously build, and don't stop until I come back."

## Source
- **Kind:** plan file (two Claude Docs)
- **Location:** "626 Labs Terminal: scope" (https://claude.ai/artifact/GwGohiHkZeTdP2h3wg8idD), sections "Recommended architecture", "Remote commands: the risky part", "Timed approvals", "MVP scope > Phase 2". "626 Labs Agent: build plan" (https://claude.ai/artifact/SnNHU68cqiz96FM7mN2Kot), section "After the MVP".

## Intent
The 626 Labs Terminal window exists as a second app beside the Agent. A sender can propose a command or ask for a named recipe; it shows in a Terminal tab's approval bar and runs only after an approval on the machine, once or for up to 30 days.

## Done when
- `apps/terminal` builds and runs a real shell (ConPTY) in xterm.js tabs, in the 626 Labs look.
- The Agent and the Terminal talk over a named pipe that only the current user can open; the Terminal never talks to the Lab.
- `proposeCommand` and `runRecipe` from the Lab reach an approval bar; nothing is typed before an approval on the machine.
- Recipes live on the machine and change only there. Timed approvals cap at 30 days, are never offered for a free-text parameter or admin, and end on any change.
- Every item has tests; `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --all --check` pass on each branch.

## Out of scope
- Push channel in place of polling: new Lab infrastructure (Cloud Run or a Firestore listener); needs Este's call on cost and hosting.
- Mac (Phase 3).
- Returning command output to the Lab: the scope says no output leaves the machine by default; a recipe flag for scrubbed last lines is left for later.
- Retiring the VS Code extension bridge: needs time on both machines first (build plan, "After the MVP").
- The Lab side (`proposeCommand`, `runRecipe` on ide_control) lives in the Lab repo and runs as its own Cart run, `lab-propose-commands`.

## Inferred
- Unattended mode, because "don't stop until I come back" says the builder is leaving (from: the ask).
- Local branches only, no PRs: the unattended rules forbid remote work; this overrides "one task per PR" from the session's first ask until Este reviews (from: unattended-run.md § Local branch layout).
- The Terminal ships in the same Velopack package as the Agent, as `terminal.exe` beside `agent.exe`; the packId `626Labs.Agent` is frozen (from: repo CLAUDE.md).
- A command outside the allowed folders is refused, not prompted: the approval bar is the one prompt, and stacking a folder prompt on it adds a second click for the riskiest case (from: scope "Safe default").
- Approval is bound to the Lab's `sender.id` as well as the sender kind, so a revoked key or grant can never match (from: mcp-server/src/tools/ide.ts line 741).

## Mode
- **Mode:** Unattended
- **Triggered by:** The ask said so ("don't stop until I come back")
