# The Terminal: plain features and connected features

The Terminal's public name is **Terminal 626**, with the Agent or without it.

A feature is **plain** when the Terminal does it alone, with no Agent and no Lab account. It is **connected** when it needs the Agent. The Terminal is connected when the Agent's program is where its layout puts it (`apps/terminal/src/connected.rs`). `bash scripts/build-mac.sh --terminal-only` makes the macOS app with no Agent in it.

How to read the table:

- **macOS** "yes" means the named proof passed on a Mac. "Full run" means the proof is a step that only `bash scripts/smoke-mac.sh --full` runs, and it was not run when this table was written.
- **Windows** was not built or run when this table was written. "code" means the same code serves Windows. Windows is always connected, and it has no package without the Agent.
- A proof that is a plain name is a smoke step (`apps/terminal/ui/smoke.js`). A proof with `::` is a test.

| Feature | Plain or connected | macOS | Windows | Proof | Limit |
|---|---|---|---|---|---|
| Tabs: open, close, switch | plain | yes | code | `second-tab`, `tab-count`; `shortcuts` (full run) | No rename, no reorder, no tab by number. |
| Shell in a tab, and the shell picker | plain | yes: zsh, bash, fish, pwsh when found | yes: PowerShell 7, Windows PowerShell and Command Prompt, code | `echo`, `host`; `pty` tests | No profiles and no custom command for a shell. |
| Keys for tabs and the panel | plain | yes | code | `keys` | The keys are fixed. |
| Copy | plain | full run | code | `copy` | No copy on select. |
| Paste, and an image on the clipboard sent as a key | plain | full run | code | `paste`, `paste-image`, `text-box`; `paste::tests` | The image goes to the program as Ctrl+V on macOS and as Alt+V on Windows. The program must read the clipboard itself. |
| Open at a folder (`--dir`), one window | plain | yes | code | `dir`, `second-launch` | One window only. A second launch adds a tab. |
| Open a folder or a Markdown file from Finder | plain | yes | not on Windows (see the next row) | `open-folder`, `open-md`, `open-event` (a bundle run) | The app is never the default for either. |
| Start menu entry "Terminal 626" | connected | not on macOS (the app is in Applications) | yes, code | `apps/agent/src/start_menu.rs` tests | The Agent makes the entry, once. |
| Explorer menu "Open in 626 Terminal" | connected | not on macOS | yes, code | `apps/agent/src/shell_menu.rs` tests | The Agent writes the menu. |
| Tab title from the folder and from the program | plain | yes | code | `dir`; `title::tests` | The folder is where the tab started. A `cd` does not change it. |
| Tab mark, and the Dock bounce or taskbar flash | plain | yes (bounce needs eyes) | code | `attention::tests` | No sound and no system notification. |
| Progress bar on a tab (OSC 9;4) | plain | yes | code | `progress::tests` | OSC 9;4 only. |
| Bundled fonts, styled letters, emoji widths | plain | yes | code; widths depend on the console host | `faces`, `cell`; `faces::tests`, `letters::tests`, `width::tests` | One mono font, one size (14). No ligatures in a tab; the code of a rendered Markdown file has them. |
| GPU drawing, with a fallback | plain | yes | code | `renderer`; `gpu::tests` | None known. |
| Pictures in a tab (Sixel, iTerm2 inline) | plain | yes | code, newer console host only | `pictures::tests` | No smoke step draws a picture. |
| Markdown panel, file list, links | plain | yes | code | `md-open`, `md-link`; `browse::tests` | `.md`, `.markdown` and `.mmd` only. |
| Mermaid diagrams in the panel | plain | yes | code | `md-diagram` | Panel only. |
| Modifier and click on a path in the output | plain | yes | code | `md-path`; `doc::pin_tests` | Paths to Markdown files only. Web addresses in the output are not marked. |
| Edit a Markdown file and save | plain | yes | code | `edit-save`; `edit` tests | Markdown only. |
| `mdv <file>` | plain | yes | code (`mdv.cmd`) | `mdv`; `mdv::tests` | Writes `~/.626labs/terminal/bin`. |
| Quote to tab | plain | yes | code | `quote`; `quote::tests` | It never presses Enter. |
| Link state in the title bar | connected | yes | code | `alone`, `agent-link` | Windows shows "Agent not connected" with no Agent. |
| "Start the Agent" in the app menu | connected | yes, by a person's click | no app menu | `connected::tests` | No smoke step clicks it. A person clicked it, and the Agent started (hand check, 2026-12-26). |
| Approval bar for a proposed command or a recipe | connected | yes | code | `approval-bar`, `approval-scripted-click`, `approval-withdraw` | Needs the Agent. |
| Result of a recipe sent back | connected | yes | code | `result-marks` | Needs the Agent and the Lab. |
| Resume a closed Claude Code tab | connected | yes | code | `resume-list` | Only a session that an approved command started. |

## What a plain terminal user would miss today

Each line names where the absence was checked. "Absent" means the code has no such thing.

- **No self-update.** The program that updates is the Agent. A Terminal-only app stays at its version until the person installs a newer one (`scripts/build-mac.sh`, `apps/agent/src/updater.rs`).
- **No signed, notarized download for macOS.** The bundle is signed ad hoc, for this Mac's processor only (`scripts/build-mac.sh`).
- **No settings window and no settings file** (`apps/terminal/src`, `ui/index.html`).
- **No themes, and no choice of font or size.** Colours, font and size 14 are fixed. There is no zoom key (`ui/main.js`, `ui/keys.js`).
- **No split panes.** A tab holds one shell (`ui/main.js`).
- **No search in scrollback.** No search add-on is bundled (`ui/vendor`, `ui/keys.js`).
- **A short scrollback that cannot be set.** The xterm.js default of 1000 lines applies (`ui/main.js`).
- **No clear-screen key** such as Cmd+K (`ui/keys.js`).
- **No profiles** (`apps/terminal/src/pty.rs`).
- **No restore of tabs after a restart** (`ui/main.js`, `src/main.rs`).
- **No second window, and a tab cannot be dragged out** (`src/main.rs`, single instance).
- **No question before a tab or the window closes with a program running.** Only unsaved editor text asks (`ui/main.js`, `src/edit.rs`).
- **No web links in the output** to click (`ui/vendor`, `ui/paths.js`).
- **No drag and drop of a file into a tab** (`ui/main.js`).
- **No new tab in the current folder** of the tab in front. A new tab starts with no folder given (`ui/main.js`).
- **No Option-as-Meta setting** on macOS (`ui/main.js`).
- **No screen reader mode** (`ui/main.js`).
- **No global hotkey** to show the window (`src/main.rs`).
