# Guide: approve work on your machine, from the bar or from your phone

This guide takes you from a new install to an agent that opens Terminal tabs with tasks, which you approve from your phone. The rules behind phone approvals are in [phone-approvals.md](phone-approvals.md).

## 1. What you get

- **The Agent** sits in the Windows tray. It holds an outbound connection to the Lab and never listens on a port.
- **The Terminal** is a window with tabs. A command from the Lab runs in a new tab, after you approve it in the bar at the top.
- **The Approvals app** (Android) shows the same request on your phone. You approve once or deny with your fingerprint. The app is not public yet.

Nothing runs on your machine without your approval, at the bar or on the phone.

## 2. Install and enroll

1. Download `626Labs.Agent-win-Setup.exe` from the [latest release](https://github.com/estevanhernandez-stack-ed/626labs-terminal/releases/latest) and run it. 626Labs LLC signs it.
2. Open the Agent from the tray and choose **Status**, then **Enroll this machine**. The window shows a code.
3. In the 626 Labs dashboard, open **API Keys**, then **Machines**. Enter the code and name the machine.

The Agent updates itself. An update installs when the Agent next starts, or from the tray item **Restart to install**.

## 3. Say what is allowed

Open **Settings** from the tray.

- **Allowed folders.** Files and terminals open only inside these folders. Add each repo folder that you work in.
- **Who may do what.** Each action is on or off for each kind of sender: connected apps, and your agent keys. An action that is off stays off, with no prompt.

## 4. Approve at the bar

When a command arrives, the Terminal shows a bar with the sender, the folder and the whole command.

| Choice | Effect |
|---|---|
| Approve once | This run only. |
| Approve for 1, 7 or 30 days | The same command from the same sender runs without a prompt until then. |
| Deny | Nothing runs. |

The bar waits 70 seconds. With no answer, nothing runs, and the request goes to **Missed** in the tray.

Two rules keep a sender from flooding your screen:

- **One request waits at a time.** A second request that needs your answer is refused at once, not queued.
- **3 requests a minute** for each kind of sender. A fourth is refused until the minute is over.

A timed approval covers one exact command, or one recipe with the same parameter values. See and revoke them under **Timed approvals**.

## 5. Make a recipe

A recipe is a named command for one folder. An agent can run a recipe by name, but only you can write one. Open **Recipes** from the tray, then **New recipe**.

| Field | Rule |
|---|---|
| Name | 1 to 40 characters: lowercase letters, digits and hyphens. No capitals, no spaces. |
| Title | The label that you see. Any text up to 80 characters. |
| Folder | An allowed folder. Press **Check**. |
| Command | One line. A parameter goes in braces, such as `{task}`. |
| Parameters | Press **Add parameter** for each name in braces. |

A parameter is one of two kinds:

- **Choice:** the sender picks from your list.
- **Text:** the sender writes up to 200 characters. The Agent quotes the text, so it cannot become a second command. A text parameter must stand alone after a space, outside quotes.

Two options, both off by default:

- **Always ask once** marks an admin recipe. It never gets a timed approval, and it never goes to a phone.
- **Send the result back** sends the exit code and the last 20 lines of output to the Lab. Leave it off for a command that can print a secret.

## 6. Pair your phone

You need Android 12 or later and a fingerprint on the phone.

1. In the app, tap **Connect this phone**. Enter its code in the dashboard: **API Keys**, then **Phones**.
2. In the Agent, open **Phones** and choose **Add a phone**. Scan the QR code with the app.
3. Compare the 6 digits on both screens. If they are the same, confirm on the machine and on the phone.

From then on, a waiting request also goes to the phone. A push wakes the phone, and the notification shows no command. The first answer wins, from the bar or from the phone.

- A phone can approve once or deny. It cannot give a timed approval.
- If someone adds a fingerprint to the phone, every pairing ends. Pair again.
- To remove a phone, use **Phones** in the Agent, or revoke it in the dashboard.

## 7. Let an agent open task tabs

This is the use that the parts above build up to: an agent hands out tasks, each to its own Terminal tab, and you approve from wherever you are.

**Set up once for each repo:**

1. Make a recipe named `task-<repo>`, for example `task-my-app`.
2. Set its folder to the repo, and its command to `claude {task}`.
3. Add one parameter named `task`, of the kind Text.

**Then an agent with the Lab connector can start work:**

1. The agent runs the recipe with a task, for example "Do dashboard task 123. Open a PR." It sends one task at a time.
2. You see the folder and the whole task text. Approve it at the bar or on the phone.
3. A new tab opens in the repo with Claude at work on the task.
4. With Remote Control on in Claude Code (`remoteControlAtStartup` in its settings), the session also shows in the Claude app. Answer its questions there.

**Limits to plan for:**

| Limit | What to do |
|---|---|
| The task text holds 200 characters. | Point at a task by its id, and let the agent in the tab read the rest. |
| Each tab needs its own approval. | 5 tasks are 5 approvals. A timed approval does not help, because each task text is different. |
| One request waits at a time, and 3 a minute at most. | The agent sends one task, waits for your answer, then sends the next. 5 tasks take 2 minutes or more. |
| One recipe opens one folder. | Make a recipe for each repo. |

## 8. When something goes wrong

| What you see | What it means |
|---|---|
| "Missed (1)" in the tray | Nobody answered in time. Nothing ran. Ask the agent to send it again. |
| The agent reports "another approval is already waiting" | It sent a request while one was at the bar. It must wait for your answer first. |
| The agent reports "too many approval requests" | More than 3 requests came in one minute. It must wait a minute. |
| The phone says that it is not connected | The phone was revoked, or its key is gone. Connect and pair again. |
| "Not saved: ... name" in Recipes | The name has a capital letter, a space or another character that is not allowed. |
| No request on the phone | Check that the phone is listed as active under **Phones**. Open the app once: it asks the Lab when it opens. |
| The tray says "Revoked" | The machine was revoked in the dashboard. Enroll it again from **Status**. |
