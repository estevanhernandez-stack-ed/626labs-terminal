# Guide: approve work on your machine, from the bar or from your phone

This guide takes you from a new install to an AI agent that opens Terminal tabs with tasks, which you approve from your phone. The rules behind phone approvals are in [phone-approvals.md](phone-approvals.md).

The steps below are for Windows. A Mac has the same parts with some differences: read [On macOS](#on-macos) in section 2 first.

## 1. What you get

- **The Lab** is the 626 Labs server, with its dashboard. It carries requests to your machine. It cannot approve one.
- **The Agent** sits in the Windows tray. It connects out to the Lab. No other computer can connect to it.
- **The Terminal** is a window with tabs. It installs with the Agent and opens by itself when a request arrives. An approved command runs in a new tab.
- **Open in 626 Terminal** is in Explorer's right-click menu, on a folder, on the background of an open folder and on a drive. It opens a tab at that folder and types nothing. A network folder is refused. The entry shows after the Agent starts once, and an uninstall removes it.
  - **A folder, or the background of an open folder, on Windows 11.** The entry is in the right-click menu itself. The newest Windows 11 menu puts the entries of apps in a submenu, **App extensions**, and the entry is there. To put it on the main menu, open Windows **Settings > Personalization > Context menu** and choose it there. Windows lets only you make that choice, not an app.
  - **A Markdown file (`.md`, `.markdown`, `.mmd`) on Windows 11.** The entry opens a tab at the file's folder and shows the file in the panel beside it. A file on a network drive is refused. This entry comes from the menu package only: when the package is not registered, a file has no entry.
  - **A drive.** Press **Show more options** first, or hold Shift when you right-click. Windows has no place for a drive in the new menu.
  - **If the entry is not in the new menu.** Press **Show more options**. The Agent could not register its menu package on this machine, so it keeps the entry there for a folder too.
- **The 626 Labs Approvals app** (Android) shows the same request on your phone. You approve once or deny with your fingerprint.

No command from the Lab runs without your approval: at the bar, on the phone, or by a timed approval that you gave before. Notifications, questions and reports need no approval. A file or a terminal inside an allowed folder opens with no approval.

**Before you start, you need:**

- A 626 Labs dashboard account.
- Windows 11.
- For section 6: an Android phone (Android 12 or later) with a fingerprint, and the Approvals app. The app is not public yet. Its owner builds it from the private 626labs-phone repo.
- For section 7: Claude Code on the machine, and an AI agent with the 626 Labs Dash connector, such as Claude.

## 2. Install and enroll

1. Download `626Labs.Agent-win-Setup.exe` from the [latest release](https://github.com/estevanhernandez-stack-ed/626labs-terminal/releases/latest) and run it. 626Labs LLC signs it.
2. Open the Agent from the tray and choose **Status**, then **Enroll this machine**. The window shows a code.
3. In the dashboard, open **API Keys**, then **Machines**. Enter the code and name the machine.

**Status** then reads "Enrolled as" and the name.

The Agent looks for an update 2 minutes after it starts, then every 6 hours. An update installs when the Agent next starts, or from the tray item **Restart to install**. A copy that cannot update itself says **Updates: off for this copy** in that place: a build from source, or an app copied by hand without the package.

### On macOS

No download is published yet: build the app from the source and install it by hand. The Agent is a helper app inside **Terminal 626**.

The macOS build was made on one Mac and is not complete as a product. No release build of it was run and nothing was installed from it. [mac-parity.md](mac-parity.md) says what is proven, what was not checked and how to check it.

**You need:**

- macOS 13 or later.
- Rust 1.88 or newer.
- The Xcode command line tools (`xcode-select --install`).

**Build and install:**

1. On a machine that you also use for an employer's work, set the work lane first (section 9).
2. Run `bash scripts/build-mac.sh`. The app is in `target/package-mac/`, for this Mac's processor only.
3. Copy **Terminal 626.app** to `/Applications` or to `~/Applications`.
4. Start the Agent once: `open "/Applications/Terminal 626.app/Contents/Helpers/626 Labs Agent.app"`. It shows in the menu bar.

The Agent then starts at each login. It writes its login item only when it runs from one of those two folders. A copy built this way does not update itself.

For a plain terminal with no Agent, run `bash scripts/build-mac.sh --terminal-only`. The app is in `target/package-mac-terminal-only/`. It has no Lab features and it cannot update itself.

**Nothing is signed yet.** The script signs the app for local use only, with no Developer ID, and nothing is notarized. Gatekeeper behaviour was not tried. A copy that you build on the same Mac is expected to open. Expect macOS to block a copy that came from another computer or from a download. Do not turn Gatekeeper off. Build the app on the Mac that runs it.

#### First run

- A Mac with no lane file and no machine record asks once in **Status**: **Keep this Mac local** or **Connect this Mac to the Lab**. Until you answer, the Mac is local.
- Choose local on a machine where an employer's work is under way. You can take the wall down later (section 9).
- A choice of the Lab starts with the next start of the Agent. Then enroll as on Windows.
- A new Mac allows no folder. Add your folders in **Settings**.

#### The menu bar

The Agent has no Dock icon. Its menu bar item has the menu that the Windows tray has. Where this guide says "the tray", use the menu bar item. A click opens the menu. **Quit** is there and only there.

The wall is in the same menu. It moves the Agent between the Lab lane and the local lane (section 9).

#### Keys that differ from Windows

| Action | Windows | macOS |
|---|---|---|
| New tab | Ctrl+Shift+T | Cmd+T |
| Close tab | Ctrl+Shift+W | Cmd+W |
| Next and previous tab | Ctrl+Tab, Ctrl+Shift+Tab | The same, or Cmd+Shift+] and Cmd+Shift+[ |
| Copy | Ctrl+Shift+C, or Ctrl+C with a selection | Cmd+C |
| Interrupt | Ctrl+C with no selection | Ctrl+C, always |
| Paste | Ctrl+V | Cmd+V |
| Show or hide the Markdown panel | Ctrl+Shift+M | Cmd+Shift+M |
| Save in the editor | Ctrl+S | Cmd+S |
| Back and Forward in the panel | Alt+Left, Alt+Right | Cmd+[, Cmd+] |
| Open a path in the output | Ctrl+click | Cmd+click |

Option is not Meta. Cmd+Q and Cmd+Shift+W close the Terminal window, which ends every shell.

A tab runs zsh, bash, fish or PowerShell 7, as a login shell. Your login shell is the default when it is one of them, else zsh.

#### Finder

macOS has no **Open in 626 Terminal** right-click entry. Use one of these:

- Drop a folder or a Markdown file on the Terminal's Dock icon.
- Choose **Open With** on the folder or the file.
- Run `open -a "Terminal 626" <folder or file>`.

A folder opens a tab there. A Markdown file opens a tab at its folder with the file in the panel. One action opens 8 items at most. A network folder is refused. The Terminal is never the default app for these.

#### Notifications

macOS asks you to allow notifications at the first one.

- A question with 1 to 4 choices shows as a silent notification with one button for each choice. On a banner the buttons can sit under **Options**. No window opens. Click the body of the note to open the window.
- A question with 5 choices, or with a text answer, opens the window.
- A locked Mac asks you to unlock before a button works.
- With Focus on, you can miss a question. It then goes to **Missed**.
- With notifications denied, a question opens the window.

No notification was posted while this was built. Check them by hand (the steps are in [mac-parity.md](mac-parity.md)).

#### Approvals on macOS

- An approved command runs in a zsh tab, else a bash tab, with your start files.
- The command is typed into your shell, so it must be plain ASCII. The Agent and the Terminal also refuse a tab character, a history `!`, a leading `^` and a line over 1023 bytes.
- A command with `sudo`, `su`, `doas`, administrator rights through `osascript` or `launchctl bootstrap system` gets **Approve once** only.
- A recipe is written for zsh or bash (section 5).
- Sessions need one run by hand in each repo (section 9).

#### What is not built

- A signed and notarized download, and the release job that makes it.
- Updates: the updater is built, but no macOS release exists for it to find.
- A Finder right-click entry.
- Phone approval is built, but was never tried with a phone from a Mac.

**Remove it.** Do this before you move the app to the Trash.

1. Choose **Quit** in the Agent's menu bar item.
2. Run `"/Applications/Terminal 626.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent" --uninstall-cleanup`. It removes the login item.
3. Move the app to the Trash.

Quit also takes off the small background job through which a signed Terminal finds the Agent (`dev.626labs.agent.pipe`). It is not a login item: macOS forgets it at each logout, and the Agent puts it on again at its start.

`~/.626labs` and the machine key in the Keychain stay, so a new install resumes. If you skip step 2, the login item points at a program that is gone: macOS cannot start it, and nothing else happens. Delete `~/Library/LaunchAgents/dev.626labs.agent.plist` to remove it.

## 3. Say what is allowed

Open **Settings** from the tray.

- **Allowed folders.** Type a folder, press **Add**, then press **Save**. Inside these folders, files and terminals open with no prompt. For a path outside them, the Agent asks you first: **Allow once**, **Always allow** or **Deny**. Network paths are always refused.
- **Who may do what.** A sender is a connected app, such as Claude, or one of your agent keys. Each action is on or off for each kind of sender. An action that is off stays off, with no prompt.

Every chat that uses the same connected app is the same sender.

## 4. Approve at the bar

When a request arrives, the Terminal shows a bar with the sender, the folder and the whole command.

| Choice | Effect |
|---|---|
| Approve once | This run only. |
| Approve for 1, 7 or 30 days | The same command from the same sender runs with no prompt until then. |
| Deny | Nothing runs. |

The bar waits 70 seconds. With no answer, nothing runs, and the request goes to **Missed** in the tray.

**Timed approvals.** A timed approval covers one exact command, or one recipe with the same parameter values. The bar offers only **Approve once** for a recipe with a text parameter, for an admin recipe, and for a command that asks for admin rights. See and revoke timed approvals under **Timed approvals** in the tray.

Two rules keep a sender from filling your screen:

- **One request waits at a time.** A second request that needs your answer is refused at once, not queued.
- **3 requests a minute** for each kind of sender. A fourth is refused until a minute passed.

A run under a timed approval has no such limit.

## 5. Make a recipe

A recipe is a named command for one folder. A sender can run a recipe by its name. The Lab cannot write, change or delete one: you write it at the machine. Open **Recipes** from the tray and fill in the form under **New recipe**.

| Field | Rule |
|---|---|
| Name | 1 to 40 characters: lowercase letters, digits and hyphens. No capitals, no spaces. Each name once. |
| Title | The label that you see. 1 to 80 characters. |
| Folder | An allowed folder. Press **Check**. |
| Command | One line. A parameter goes in braces, such as `{task}`. |
| Parameters | Press **Add parameter** for each name in braces. |

Press **Save recipe** at the end.

A parameter is one of two kinds. A new one starts as Choice.

- **Choice:** the sender picks from your list.
- **Text:** the sender writes up to 200 characters. The Agent quotes the text, so the shell cannot read it as a second command. Put a text parameter after a space, with no quotes around it. Right: `claude {task}`. Wrong: `claude "{task}"`.

One name is built in: `{session-id}`. It needs no parameter. The Agent puts a new session id there on each run, and a sender cannot set it. Use it as `--session-id {session-id}` in a Claude Code command.

Two options, both off by default:

- **Always ask once** marks an admin recipe. It never gets a timed approval, and it never goes to a phone.
- **Send the result back** sends the exit code and the last 20 lines of output to the Lab. Leave it off for a command that can print a secret.

Try a harmless recipe first, such as `git status` in one repo.

### The shell of the machine

A recipe is written for the shell of its machine: PowerShell on Windows, zsh or bash on macOS. A recipe for one does not always run on the other.

An example for macOS: a recipe with the command `git log --oneline --grep {words}` and one Text parameter `words`. The sender writes `fix the "login" bug`. The tab runs `git log --oneline --grep 'fix the "login" bug'`.

On macOS, the Agent refuses a text value when it:

- holds a line end, a tab, a zero byte or another control character;
- holds an invisible or text-direction character;
- holds a character outside plain ASCII, such as an accented letter, a curly quote or an emoji;
- starts with a hyphen or a long dash;
- holds more than 200 characters;
- has a `!` before anything but a space, `=`, `(` or the end, because zsh and bash read it as history;
- makes the command longer than 1023 bytes, because the terminal would cut it.

On macOS, a proposed command and a recipe's command line are plain ASCII only. The command is typed into your shell, and a key binding can act on any other character and run part of the text.

The ASCII, `!`, tab and 1023-byte rules also apply to a command that an AI agent proposes.

On macOS, a command with a text parameter must be plain. The form refuses it and shows the reason when:

- a text parameter is not a word of its own, or is inside quotes, brackets, `$( )` or backticks;
- a text parameter is the name of the command, or the file of a redirection such as `>`;
- a text parameter goes to a shell command that can run its argument, such as `printf`, `test`, `[`, `eval`, `read`, `export` or `exit`. Call a program by its path instead, such as `/usr/bin/printf`;
- the command uses a form that the Agent does not read: `<<`, `$'`, `((`, `[[`, a `#` comment, or a `{` or `}` that touches a word;
- a text parameter follows `sudo`, `env`, `nice`, `exec` or `doas` with an option. Write the command without the option.

**Warning:** give no text parameter to a program that runs its argument as code, such as `sh -c`, `zsh -c`, `ssh`, `osascript -e` or `python3 -c`. The sender's text becomes code there, and quoting cannot stop it. The same is true of such programs on Windows.

## 6. Pair your phone

1. In the app, tap **Connect this phone**. Enter its code in the dashboard: **API Keys**, then **Phones**.
2. In the Agent, open **Phones** and choose **Add a phone**. In the app, tap **Scan the QR code**.
3. Compare the 6 digits on both screens. If they are the same, press **The digits match** on the machine and tap **They match** on the phone.
4. In the app, tap **Turn on notifications**. Without them, the phone shows a request only while the app is open.

From then on, a waiting request also goes to the phone. A push wakes the phone, and the notification shows no command. The push can fail: the bar on the machine always works. The first answer wins, from the bar or from the phone.

- A phone can approve once or deny. It cannot give a timed approval.
- A request that asks for admin rights never goes to a phone.
- If someone adds a fingerprint to the phone, every pairing ends. Pair again.
- To remove a phone, use **Phones** in the Agent, or revoke it in the dashboard.
- Each machine needs its own pairing and its own recipes.

**If you lose the phone,** revoke it in the dashboard first. Each Agent then stops accepting its answers.

## 7. Let an AI agent open task tabs

An AI agent hands out tasks, each to its own Terminal tab, and you approve each one from wherever you are.

**Set up once for each repo:**

1. Make a recipe named `task-<repo>`, for example `task-my-app`.
2. Set its folder to the repo, and its command to `claude {task} --worktree --permission-mode auto --session-id {session-id}`.
3. Add one parameter named `task`, and set its kind to Text.
4. Add the line `.claude/worktrees/` to the repo's `.gitignore`.

What the command does:

- `{task}` comes first. If `--worktree` stands before it, Claude Code reads the task as a name and stops.
- `--worktree` gives each tab its own copy of the repo, a git worktree, on its own branch. Tabs for the same repo do not change each other's files. The worktree starts from the remote's main branch (`origin/main`), not from the branch that the folder is on.
- `--permission-mode auto` lets the session work without asking at each step. Use `plan` for a session that must show you its plan first. You can make a second recipe for that.
- `--session-id {session-id}` gives the session an id that the Agent makes new for each run. The approval text shows it. With it, the Terminal can bring a closed tab back.

**Then the AI agent can start work:**

1. It runs the recipe with a task text. It sends one task at a time.
2. You see the folder and the whole task text. Approve it at the bar or on the phone.
3. A new tab opens, with a Claude Code session at work on the task in its own worktree.
4. With Remote Control on in Claude Code, the session also shows in the Claude app. Answer its questions there.

**See what each tab does:**

- A tab shows the session's own short name, not the folder. Hold the pointer on the tab to see the folder.
- A small dot that pulses means that the session works.
- A magenta dot and bold text mean that the session asks for you: a permission or a question.
- A teal ring means that the session is done. It shows 1 minute after the session stopped.
- If the Terminal is behind another window when a mark shows, its taskbar button flashes once. The Terminal makes no sound.
- A mark comes off when you choose the tab, click in it or press a key in it, or when the session goes on by itself.

The magenta and teal marks need one Claude Code setting, which you set once. In your Claude Code user settings file, add `"preferredNotifChannel": "terminal_bell"`. Claude Code then rings the terminal bell when it needs you, and the Terminal shows the mark. The setting applies in every terminal: another terminal rings or flashes as you set it to.

**Bring a closed tab back:**

- When you close a task tab, or the Terminal, the session's talk is not lost. A **Closed (N)** button shows beside the shell picker.
- Press it to see the closed sessions: the name, the folder's name, the start time and the permission mode.
- Press **Resume**. A new tab opens in the repo, and the Terminal types `claude --resume` with the session's id and the same permission mode. Claude Code goes back to the session's worktree by itself.
- Press **Forget** to take a session off the list. It deletes nothing: the worktree, the branch and Claude Code's own record stay.
- The list holds the last 20 sessions that an approved command started with `--session-id`. A session started in `bypassPermissions` mode is not on it.
- Resume needs no approval. The Terminal types only fixed words, the id and the mode, never the task text. Only a click in the Terminal window starts it; the Lab and the phone cannot.
- A session is on the list only when its tab is closed. If the session ended but its tab is open, close the tab first.

**What your approval covers, and what it does not:**

- You approve the text that you see. The session can do everything that your Claude Code settings allow, not only what the text says.
- **Put the whole task in the text.** If the text points at a task that lives elsewhere, such as "do task 123", you do not see that task. The session does what it says when it reads it, and other people or programs can change it after you approve.
- Never approve a text that starts with a hyphen. It is an option of the program, not a task.
- On Windows, do not use double quotes in a task text, and do not end it with a backslash. On a Windows machine without PowerShell 7, both can change what the program receives. macOS has no such limit.
- Put no secret in a task text. It passes through the Lab.

**Limits to plan for:**

| Limit | What to do |
|---|---|
| The task text holds 200 characters. | Write a short, complete task. |
| On macOS the task text is plain ASCII only. | Ask the AI agent for straight quotes and hyphens. |
| Each tab needs its own approval. | 5 tasks are 5 approvals. The bar offers no timed approval for this recipe. |
| One request waits at a time, and 3 a minute at most. | The AI agent sends a task, waits for your answer, then sends the next. 5 tasks take 1 minute or more. |
| One recipe opens one folder. | Make a recipe for each repo. |
| Each tab leaves a worktree and a branch. | They stay in `.claude/worktrees/` in the repo after the tab closes. List them with `git worktree list`. Remove one with `git worktree remove <path>` when its work is merged or dropped. |

## 8. When something goes wrong

If the Lab is down, nothing arrives and nothing runs.

| What you see | What it means |
|---|---|
| "Missed (1)" in the tray | Nobody answered in time. Nothing ran. Ask the sender to send it again. |
| The tray's tooltip says "Reconnecting" | The Agent cannot reach the Lab. Check the network and the PC's clock. If it stays, update the Agent. |
| The tray's tooltip says "Revoked" | The machine was revoked in the dashboard. Open **Status**, press **Reset enrollment**, then enroll again. Pair each phone again. |
| The sender reports "Refused: another approval is already waiting at this machine." | It sent a request while one was at the bar. It must wait for your answer first. |
| The sender reports "Refused: too many approval requests ..." | More than 3 requests came in one minute. It must wait a minute. |
| "Not saved: ... name" in Recipes | The name has a character that is not allowed, or another recipe has this name. |
| The phone says "The Lab does not know this phone any more." | The phone was revoked. Tap **Forget everything on this phone**, then connect and pair again. |
| A phone in **Phones** shows "Revoked in the dashboard." | Remove it, then pair it again here. |
| No request on the phone | Open the app once: it asks the Lab when it opens. Check that notifications are on. |

## 9. Work lane

In the work lane a machine is local only. The Agent on it does not enroll and does not call the Lab. Use it on a machine that you also use for an employer's work, for as long as that work is under way.

**What works:** Sessions, Reports, Recipes, Settings, Missed, the link to the Terminal, start at login and the update check. The update check asks GitHub for a new release, not the Lab. A release build on macOS in an Applications folder, packed with its update helper, contacts `api.github.com`, `github.com` and GitHub's download hosts under `githubusercontent.com`; it contacts no other host in this lane. A dev build and a copy elsewhere contact none. On macOS start at login begins with the next login.

**What is off:** enrollment, the connection to the Lab, commands from the Lab, phone pairing and phone approval, and late answers. **Status** reads "Wall up. The Agent sends nothing to the Lab.", and the tray or menu bar tooltip says that the machine is local only.

### The wall

The wall is the switch between the two lanes. The tray or menu bar menu shows where you are, and **Status** shows the same:

| The menu says | The action under it |
|---|---|
| Lab connection: on | Put the wall up |
| Wall up: local only | Take the wall down… |
| Not connected yet | Choose in Status… |
| Wall up: local only (lane file damaged) | The action is off |

**While you work for an employer on this machine, keep the wall up.**

**Put the wall up.** Click the action. With no session running, the Agent restarts at once. With sessions running, **Status** asks first, because they stop. After the click that writes the file, the Agent sends nothing more to the Lab. If it cannot start again, it quits, and the next start is local.

**Take the wall down.** Click the action, then answer the question in **Status**. Do it only when no employer's work is under way on this machine. The Agent restarts in the Lab lane. An enrolled machine connects as before, and another one shows **Enroll**. If the Agent cannot start again, it stays local: quit it and start it again.

**What stops:** running sessions, and the connection. **What stays:** the machine record and its key. The switch does not remove, read or change them.

Only a click by a person moves the wall. The Lab, the Terminal, a notification and a session report cannot.

**Set it before the first start.** Make the file by hand, before you run the installer on Windows (Setup starts the Agent). On macOS:

```sh
(umask 077; mkdir -p ~/.626labs/agent)
(umask 077; printf '%s' '{"version":1,"lane":"local"}' > ~/.626labs/agent/lane.json)
```

On Windows, in PowerShell:

```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\.626labs\agent" | Out-Null
Set-Content -NoNewline -Encoding ascii "$env:USERPROFILE\.626labs\agent\lane.json" '{"version":1,"lane":"local"}'
```

A Mac with no file asks on its first start: **Keep this Mac local** or **Connect this Mac to the Lab**. Until you answer, it is local. A choice of the Lab starts with the next start of the Agent. Windows does not ask.

**Remote reach** in this lane is Claude Code Remote Control: start a session from **Sessions** and follow it in the Claude app. The lane covers the Agent only: Claude Code and its connectors make their own connections.

**Sessions on macOS.** A session that the Agent starts has no console, so `claude` cannot ask you a question there.

1. Add the folder that holds your repos in **Settings**. A new Mac allows no folder.
2. Once in each repo, run `claude remote-control` by hand in a Terminal tab. Answer its two questions: whether you trust the folder, and whether to turn Remote Control on. Then stop it with Ctrl+C.
3. After that, start sessions for the repo from **Sessions**.

A session that ends at once shows **ended** with its exit code, as on Windows. Run the command by hand in the repo to see why.

The Agent looks for `claude` in `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin` and then the folders of its own PATH. It does not take a file or a folder that another user or a group can change. The log in the Agent home names the kind of place that it skipped. A `claude` from npm also needs `node` in one of these folders, so one from a version manager does not start.

**Stop** and **Quit** ask a session to end, and force it after 5 seconds. A session also ends when the Agent crashes. A program that a session starts in a process group of its own session stays.

**A damaged lane file.** A file that the Agent cannot read as one of the two forms also means local, and the Agent does not rewrite it. To repair it, quit the Agent, remove `lane.json` from the Agent home and start the Agent again.
