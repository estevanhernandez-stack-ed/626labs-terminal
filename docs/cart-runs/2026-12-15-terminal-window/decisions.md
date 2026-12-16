# Decisions: terminal-window

## D1
- **Decision:** Run unattended: local branches only, no pushes, no PRs, no merges to main, no releases from this run.
- **Why:** The ask said "don't stop until I come back". The repo's ground rule 8 already holds merges and deploys for Este.
- **Alternative not taken:** One PR per item as the session's first ask said; that is remote work, which waits for the push step after review.
- **Item:** all
- **How to reverse:** At review, push `cart/terminal-window` and the held branches and open one PR per item.

## D2
- **Decision:** The Terminal is a second binary in the same workspace (`apps/terminal`) and ships inside the Agent's Velopack package, `terminal.exe` beside `agent.exe`.
- **Why:** The packId `626Labs.Agent` is frozen, one install keeps one updater, and the pipe can check the peer's image path against its own folder.
- **Alternative not taken:** A separate package and installer for the Terminal; two updaters and no shared folder to anchor the peer check.
- **Item:** 1, 3, 9
- **How to reverse:** Give the Terminal its own packId and replace the same-folder peer check with a signature check.

## D3
- **Decision:** A proposed command outside the allowed folders is refused, not prompted.
- **Why:** The approval bar is already the one prompt. A folder prompt stacked on it doubles the clicks on the riskiest case and teaches a click-through habit.
- **Alternative not taken:** Reuse the openFile/openTerminal "Allow once, Always allow" folder prompt before the approval bar.
- **Item:** 7
- **How to reverse:** Route `proposeCommand` through `place_path` and the approval prompt like `openTerminal`.

## D4
- **Decision:** A timed approval is keyed to the Lab's `sender.id` (the key or grant id) and the machine id, as well as the sender kind.
- **Why:** The scope says an approval ends when the sender's key or grant is revoked or the machine is re-enrolled. Keying on the id makes both a miss with no extra state. The Lab already stamps `sender.id` (mcp-server/src/tools/ide.ts line 741).
- **Alternative not taken:** Key on sender kind only, which would let a new key of the same kind inherit an approval.
- **Item:** 6, 7
- **How to reverse:** Drop `sender.id` from the key.

## D5
- **Decision:** Admin detection for a free-form command is a text check (`runas`, `sudo`, `gsudo`, `-Verb RunAs`, case-insensitive); a match makes the command "once only".
- **Why:** The scope says anything that asks for admin is never timed. A recipe states admin with a flag; a free command cannot, so a conservative text check is the available signal.
- **Alternative not taken:** Never offer a timed approval for any free-form command, only for recipes.
- **Item:** 6
- **How to reverse:** Restrict timed approvals to recipes only.

## D6
- **Decision:** Recipe text parameters are inserted as PowerShell single-quoted literals, and the tab's shell for a proposed command is PowerShell.
- **Why:** A single-quoted PowerShell string has no expansion; doubling `'` is its only escape. That keeps a free-text value from becoming code.
- **Alternative not taken:** Refuse text parameters entirely.
- **Item:** 5
- **How to reverse:** Change `render` to a different quoting rule.

## D7
- **Decision:** The push channel, the VS Code bridge retirement and Mac are out of this run; the Lab side of item 7 is its own run in the Lab repo.
- **Why:** The push channel needs a hosting and cost call from Este; retirement needs time on both machines; the Lab is a different repo and the run helper works per repo.
- **Alternative not taken:** Building a Firestore-listener push channel tonight.
- **Item:** run scope
- **How to reverse:** Plan them as their own runs.

## D8
- **Decision:** Accept the pipe's same-user limits: the DACL admits only the current user, and the image-path peer check is defense in depth, not a boundary against another process of that user.
- **Why:** A process already running as the user can type into any shell that user opens; the pipe adds no power it lacks. Remote clients, other users and name squatting are blocked (PIPE_REJECT_REMOTE_CLIENTS, the protected DACL, FILE_FLAG_FIRST_PIPE_INSTANCE). The worker flagged a PID-reuse race, no stop signal on the accept loop, and a silent client holding up to 4 instances for 5 s each.
- **Alternative not taken:** Authenticode-checking the peer exe on every connect (costly, and the same user can still drive the UI).
- **Item:** 3
- **How to reverse:** Add a signature check of the peer image in `crates/pipe/src/win.rs` before Hello.

## D9
- **Decision:** Recipe quoting is proven against real shells, and a text param may not sit inside quotes in the template.
- **Why:** 13 injection payloads (`'`, `';…;'`, `$()`, backticks, `|`, `;`, `&`, `"`, U+2018 to U+201B, `${env:…}`) were rendered with the recipes.rs rule and run in pwsh 7.6 and Windows PowerShell 5.1: every value came back byte for byte, and no payload ran (0 marker files). The worker added the placement rule because `'{x}'` would close the literal early and `"{x}"` would expand `$()`.
- **Alternative not taken:** Passing params as environment variables (safer still, but the command then shows `$env:` names, not the values the person approves).
- **Item:** 5
- **How to reverse:** Change `quote_text` and the placement check in `recipes.rs`.

## D10
- **Decision:** Approval runs use PowerShell only, never cmd.
- **Why:** The quoting in D9 holds only in PowerShell. Item 4's approval tab picks the first shell in the list, which is PowerShell by list order, not by rule. Item 6 makes it a rule: pwsh, else powershell, else refuse.
- **Item:** 4, fixed in 6
- **How to reverse:** Remove the PowerShell-only check in the approval tab spawn.

## D11
- **Decision:** Item 8 builds on item 7's tip, not on item 3 alone.
- **Why:** Item 7 rewrote `pipe_hub.rs` and item 4 gates the Terminal's pipe link on window ready; building on item 3 alone would conflict with both. Items 3 to 8 now form one chain; review them in order.
- **Item:** 8
- **How to reverse:** Rebase item 8 onto item 3.
