# Run report: terminal-window

Run date: 2026-12-15, unattended. All 9 items are built and checked. 2 items are merged into the local integration branch. 7 items are held for review. Nothing is pushed.

The companion run `lab-propose-commands` in the Lab repo has 1 item. It is held on `cart/lab-propose-commands--01-propose-and-recipe` (61a96a84) and is not deployed.

## Items

| # | Item | Branch tip | State | How it was checked |
|---|---|---|---|---|
| 1 | Terminal app: Tauri 2, xterm.js 5.5.0 (pinned), ConPTY | in `cart/terminal-window` (4382f44) | merged | Tests, a launch, a screenshot |
| 2 | Tabs, shell picker, `--dir`, single instance | in `cart/terminal-window` | merged | Tests. Live: a `--dir` tab, Ctrl+Shift+T, a UNC `--dir` refused on screen |
| 3 | Named pipe for the current user only | a2486a9 | held | Tests: a Windows integration test with a server and a client in one process |
| 4 | Approval bar | 55aaf23 | held | Live with a stand-in Agent: a real click on Approve once ran the command once. A startup bug was found and fixed |
| 5 | Recipes | 6c887fe | held | 28 tests. 13 attack inputs ran in pwsh 7.6 and PS 5.1: every value came back exact, and none ran |
| 6 | Timed approvals, 30 days at most | 04deb25 | held | 26 tests. Approval tabs run PowerShell only |
| 7 | proposeCommand and runRecipe in the Agent | 3bf4800 | held | 27 tests with a fake Terminal. A compile-time check keeps 3 + 70 + 5 s under the 90 s lease |
| 8 | openTerminal opens the 626 Terminal | 9977e52 | held | 8 tests. Live: a minimized Terminal came to the front and opened a tab |
| 9 | terminal.exe in the signed package | b060d96 | held | Script parse, YAML parse, both release exes staged. vpk pack not run |

Items 3 to 8 form one chain: each branch contains the one before it. Item 9 is built on item 2 and touches only the release scripts. At item 8 the workspace has 280 Agent tests, 20 pipe tests and 44 Terminal tests, all passing. Clippy and fmt are clean on every branch.

## What the live checks found

- **A startup race in the approval bar (item 4).** The Terminal connected to the Agent before its window listened. A proposal sent right after Hello was lost: no tab, no bar. The real Agent sends exactly then. The 39 unit tests missed it, and a stand-in Agent caught it. Fix 55aaf23 holds the pipe connection until the window calls `ui_ready`, with a 15 s backstop.
- **Quoting depends on the shell (items 5 and 6).** The recipe quoting holds only in PowerShell. Approval tabs picked PowerShell only because of list order. Item 6 makes it a rule: pwsh, then powershell, else refuse.

## Not tested

- **The full chain from the Lab through the Agent to the Terminal.** It needs the Lab item deployed and a dev Agent on this machine's key. Both are stop surfaces.
- **The vpk pack and signing of terminal.exe.** Local vpk is 1.2.0; the pin is 1.2.161. Signing happens inside `vpk pack`. The release job fails if terminal.exe is missing or unsigned, so the first tagged release proves it or stops.
- The Recipes and Timed approvals views were not clicked through in a window.

## Open doubts, for review

- D8: the pipe's peer check is by image path. It is defense in depth against processes of the same user, not a boundary.
- Item 7: the poll loop runs commands on their own threads. A turn lock in `propose.rs` refuses a second prompt while one waits.
- Item 7 adds a cap of 3 prompts a minute per sender kind, which was not in the plan.
- Item 6: the admin check is a substring match. "pseudo" also gets "once only". It errs toward refusing.
- Item 7: policy.json moves to version 2. A version 1 file loads with both new switches on.

## Decisions

D1 to D11 are in `decisions.md`. The dashboard logs for project n2GIzD2s53XQhw5FPCFW are CXWj45fi1OzOx3ybbW7m (the run plan) and 1iV3vlh8f1Zl5T8F4Hjd (the startup race).

## Next step (waits for Este)

1. Push `cart/terminal-window` and the 7 held branches. Open one PR per item, in order: 3, 4, 5, 6, 7, 8, then 9. Each PR targets the branch before it, or main after the earlier PR merges.
2. Deploy the Lab item, then do one end-to-end test: a `proposeCommand` from a connector to Neb, approved on the machine.
3. Release 0.7.0 from main after the merges. The release job's signature check proves item 9.
