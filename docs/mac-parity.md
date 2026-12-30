# macOS parity with Windows

**Result:** 115 rows: 29 done, 73 done with a difference, 13 not done. "Done" means built, with a named test or smoke step that proves it. It does not mean that a person saw it work.

## How to read this

Each table has one row for each part in the repo map of [CLAUDE.md](../CLAUDE.md). **Windows** says what the Windows build does. **macOS** is the state. **Plain or connected** follows [plain-and-connected.md](plain-and-connected.md): plain works with no Agent, connected needs the Agent, both means each side uses it, and `-` is not a feature of a running program. **Item** is the item number of the run that did the work; a number in brackets is the new number of a list item that was filed again. A proof with `::` is a test. A proof that starts with `smoke-mac.sh` is a step of the Terminal's window run (`apps/terminal/ui/smoke.js`), and `(--full)` or `(--bundle)` names the form of the run that has it. A proof that starts with `smoke-agent-mac.sh` is a check line of that script. Every proof name was found on the branch. The smoke runs were not run again to write this page, and the only `--full` run that the run's ledger records was at item 4 (the Mac keys).

Five facts limit every row:

1. All of it was built on one Mac that was never enrolled. The product never called the Lab from it, and the real Keychain was never touched.
2. No real `claude` was started, no notification was posted, and the Agent ran only in the local lane through `scripts/smoke-agent-mac.sh`.
3. No release bundle was run, nothing was installed and no `.pkg` was opened.
4. Windows was type-checked from the Mac (clippy for the Windows target). It was never built, linked or tested.
5. Nothing is signed with a real identity or notarized. The bundle from `scripts/pack-mac.sh` fails `codesign --verify` until signing happens at pack time.

## Agent

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| The Agent app (`apps/agent/`) | Tray app | done, different | Menu bar app, debug start only. Never run as a release or installed. | connected | `smoke-agent-mac.sh: the system calls it a menu bar app` | 14 |
| App start and wiring (`lib.rs`) | Builds the app, shows Status | done, different | No Dock icon. A start at login shows no window. Only the local lane ran. | connected | `smoke-agent-mac.sh: it was never in front`, `tests::both_platforms_give_the_executor_the_route_to_the_approval_bar` | 14, 15, 16 |
| Start-up hooks and hook mode (`main.rs`) | Velopack hooks, Stop hook mode | done, different | No install or uninstall hook. `--uninstall-cleanup` removes the login item. It also runs a session's watcher. | connected | `sessions_unix::tests::main_is_the_watcher_before_anything_else`, `session_inbox::tests::only_the_flag_starts_the_hook_mode` | 20, 21 |
| Agent home folder (`paths.rs`) | `%USERPROFILE%\.626labs\agent` | done, different | `~/.626labs/agent`. | connected | `paths::tests::on_unix_the_profile_is_the_home_folder` | 1 |
| One file writer (`files.rs`) | Standard library calls | done, different | Folders 0700, files 0600, no write through a link. | connected | `files::tests::every_writer_makes_0700_folders_and_0600_files_under_any_umask` | 11 |
| Tray menu (`tray.rs`) | Tray menu | done, different | Menu bar item with the same menu and a template icon. A person saw the item and its menu in the local lane (hand check, 2026-12-26). Not every view was opened. | connected | `tray::tests::the_menu_is_one_list_for_every_platform`, `smoke-agent-mac.sh: the menu has 14 entries` (`--restart`) | 14, 26 (29) |
| macOS app menu (`mac_menu.rs`) | No such part | done, different | Mac only: Edit items, Cmd+W hides the window, no Quit. | connected | `tests::the_macos_menu_has_no_quit` | 14 |
| Start at login (`startup.rs`) | Run key | done, different | A LaunchAgent file, written by a release build in an installed bundle. It takes effect at the next login. Tested in a temp folder. The first start from `/Applications` wrote it for real (hand check, 2026-12-26). The next login is not yet checked. | connected | `startup::tests::login_item::the_text_for_one_path_is_exactly_this`, `startup::tests::login_item::only_an_installed_bundle_gets_a_login_item` | 14, 21 |
| Smoke run of the Agent (`smoke.rs`) | No such run | done, different | Debug builds on macOS only. | connected | `smoke::tests::only_a_local_lane_goes_on` | 14 |
| Settings and policy checks (`policy.rs`) | Windows path rules, allows `Projects` | done, different | Unix path rules. A new Mac allows no folder. Text is checked before any disk read. | connected | `policy::tests::unix::a_new_mac_allows_no_folder`, `policy::tests::unix::a_path_outside_by_its_text_is_refused_and_nothing_is_read` | 11 |
| Settings writer (`settings.rs`) | Windows broad-folder list | done, different | A macOS broad-folder list. The saved folder is the resolved one. | connected | `settings::tests::unix::refuses_the_home_folder_and_its_broad_folders` | 11 |
| Settings view (`ui/settings.js`) | Window view | done | Same page. The view was not seen on a Mac. | connected | `settings::tests::unix::saves_the_resolved_folders_lists_them_and_removes_them` | 11 |
| Machine key (`identity.rs`) | Seed in Credential Manager | done, different | Seed in the login Keychain. The real Keychain was never touched. | connected | `identity::tests::matches_the_lab_signature_format`, `identity::tests::a_store_round_trips_and_deletes` | 12 |
| Key store (`keystore.rs`) | Credential Manager | done, different | Login Keychain. A failed read never makes a new key. Tested with fakes only; the 3 Keychain tests are ignored and were never run. | connected | `keystore::tests::each_macos_status_has_its_own_plain_words`, `keystore::tests::one_place_makes_the_real_store` | 12 |
| Enrollment calls (`enrollment.rs`) | Start and finish calls | done | Shared code, fake Lab in tests. Never run against the Lab from a Mac. | connected | `enrollment::tests::start_sends_the_signed_body_the_lab_expects` | 12 |
| Enrollment flow (`enroll_flow.rs`) | Status view flow | done, different | A failed Keychain read shows why and keeps the key. A local lane refuses. | connected | `enroll_flow::tests::a_failed_read_never_leads_to_a_new_key` | 12, 13 |
| Enrollment view (`ui/enroll.js`) | Status view part | done | Same page. Not seen on a Mac. | connected | `enroll_flow::tests::shows_the_code_then_saves_the_machine_on_approval` | 12 |
| Signed calls (`machine_call.rs`) | Signs each call | done | Shared code. No call left this Mac. | connected | `machine_call::tests::signature_matches_the_labs_node_vector` | 12 |
| Connection loop (`connection.rs`) | Poll and heartbeat | done | Shared code. It never ran against the Lab from a Mac. | connected | `connection::tests::registers_first_then_polls_and_shows_connected` | 1, 13 |
| Checks on every command (`actions.rs`) | Checks, then toasts, ShellExecute, `wt.exe` | done, different | Same checks. `mac_desktop.rs` acts. The fallback reply says "Terminal". | connected | `actions::tests::a_link_out_of_the_allowed_folder_is_refused`, `actions::tests::the_626_terminal_opens_a_tab_at_the_resolved_folder` | 15 |
| Desktop acts (`mac_desktop.rs`) | `desktop.rs` on Windows | done, different | `/usr/bin/open` with fixed arguments. VS Code gets no line number. Fake runner and fake notification center only. | connected | `mac_desktop::tests::the_default_app_gets_the_resolved_path_as_one_argument`, `mac_desktop::tests::vs_code_gets_its_bundle_id_and_the_path_with_no_line` | 15 |
| Clicks on notifications (`mac_notify.rs`) | Toast click handlers | done, different | Buttons need an unlocked Mac. No notification was ever posted. | connected | `mac_notify::tests::question_action_answers_with_its_index`, `mac_notify::tests::report_toast_click_opens_that_report` | 22 (28) |
| Question window (`question.rs`) | One question, buttons on a toast | done, different | With 1 to 4 choices: buttons on the notification. No window button has focus on a Mac. | connected | `question::tests::a_button_question_is_answered_by_index_only`, `tests::no_answer_button_is_focused_on_a_mac` | 15, 22 (28) |
| Button questions (`question_toast.rs`) | WinRT toast | done, different | Windows only file. The Mac form is in `mac_desktop.rs` and `mac_notify.rs`. Not posted on a screen. | connected | `mac_desktop::tests::question_with_up_to_4_choices_is_answered_on_its_notification` | 22 (28) |
| Updater policy (`updater.rs`) | Check, download, install at next start | done, different | Channel `osx`, installed bundle only. No `osx` release exists, so no Mac can get an update yet. Never run. | connected | `updater::tests::policy::a_check_downloads_a_newer_one_and_never_installs`, `updater::tests::a_dev_build_and_a_program_not_installed_make_no_manager` | 21 |
| Approval prompt in the Agent (`approval.rs`) | Prompt, wait and cap | done, different | Shared code. Folder prompts get notification buttons; a banner can cut off the path. | connected | `approval::tests::at_most_three_prompts_a_minute_per_sender_kind` | 15, 22 (28) |
| Missed (`missed.rs`) | Last 20 missed, late answer | done, different | Shared code. A click on the notification opens Missed. The late answer never reached the Lab from a Mac. | connected | `missed::tests::a_late_answer_is_checked_before_it_is_sent`, `mac_notify::tests::missed_note_click_opens_missed` | 15, 22 (28) |
| Missed view (`ui/missed.js`) | Window view | done | Same page. Not seen on a Mac. | connected | `missed::tests::dismiss_and_answer_leave_the_count` | 15 |
| Recent approvals (`approval_history.rs`, `ui/approvals.js`) | Status view list | done | Shared code. Not seen on a Mac. | connected | `approval_history::tests::keeps_the_last_fifty_and_shows_the_newest_ten_first` | 1 |
| Reports (`report.rs`) | showReport and the reports folder | done | Shared code. The report window was not seen on a Mac. | connected | `report::tests::keeps_the_last_twenty_newest_first` | 15 |
| Report pages (`ui/report.js`, `ui/report.html`, `ui/reports.js`) | Report window and list | done | Same pages. Not seen on a Mac. | connected | `report::tests::report_html_loads_mermaid_from_the_app_only` | 15 |
| New report notice (`report_toast.rs`) | WinRT toast | done, different | Windows only file. macOS posts a notification; a click opens the report. | connected | `mac_desktop::tests::a_report_and_a_miss_are_announced_with_their_own_ids` | 15, 22 (28) |
| Sessions rules (`sessions.rs`) | `claude.exe`, Job Object | done, different | One rule code for both. The launcher is `sessions_unix.rs`. No real `claude` was started. | connected | `sessions::tests::a_session_starts_in_the_repo_with_fixed_arguments`, `session_inbox::a_reply_through_the_real_hook_is_kept_here_with_the_lane_local` | 20 |
| macOS session launcher (`sessions_unix.rs`) | No such file | done, different | A watcher process ends each session's group. No console, so the first run of a repo is by hand. A child that starts its own session stays. | connected | `sessions::an_agent_killed_with_sigkill_leaves_no_session`, `sessions_unix::tests::claude_is_looked_for_in_the_fixed_places_first_then_on_the_path` | 20 |
| Phone pairing bytes (`phone_crypto.rs`) | Vectors from Node | done | Same vector tests pass on macOS. | connected | `phone_crypto::tests::every_value_matches_the_node_vectors` | 12 |
| Pairing (`pairing.rs`) | QR code, 6 digits | done, different | The seal key goes to the login Keychain. Never tried with a phone. | connected | `pairing::tests::a_phone_is_saved_only_after_the_person_confirms` | 12 |
| Phone list (`phones.rs`, `ui/phones.js`) | `phones.json`, seal key | done, different | Seal key in the login Keychain. Fake store in tests. | connected | `phones::tests::a_seal_key_is_the_entry_phone_seal_id` | 12 |
| Phone answers (`phone_answer.rs`) | Offer and check | done | Same vector tests pass. Never tried with a phone or the Lab. | connected | `phone_answer::tests::the_bytes_match_the_node_vectors` | 12 |
| Recipes (`recipes.rs`) | PowerShell quoting | done, different | POSIX single quotes. ASCII only. A recipe file is for one platform. | connected | `recipes::tests::the_hash_is_stable_across_a_round_trip`, `recipes_unix::tests::a_value_is_a_single_quoted_literal` | 17 |
| zsh and bash quoting (`recipes_unix.rs`) | No such file | done, different | Refuses more templates than Windows. Tested in real zsh and bash. | connected | `recipes_unix::tests::a_hostile_value_reaches_the_program_as_one_argument`, `recipes_unix::tests::every_builtin_that_runs_a_quoted_argument_is_refused` | 17 |
| Timed approvals (`timed.rs`) | 1, 7 or 30 days | done, different | The admin words are the Unix ones. The folder is compared as the disk gives it. | connected | `timed::tests::every_mac_admin_pattern_offers_once_only`, `timed::tests::the_same_inputs_match_a_live_grant_on_a_mac` | 17 |
| Command and recipe flow (`propose.rs`) | proposeCommand, runRecipe | done, different | ASCII and history rules. Fake Terminal in tests. | connected | `propose::tests::a_command_that_a_mac_shell_would_change_is_refused_with_the_cause`, `propose::tests::approve_once_runs_with_the_exact_strings_of_the_propose` | 17 |
| Result to the Lab (`run_result.rs`) | `report_result` | done | Shared code. Nothing was sent to the Lab. | connected | `run_result::tests::a_result_waits_for_the_lab_to_accept_the_command` | 18 |
| Activity log (`activity_log.rs`) | Kind and id only | done | Shared code. | connected | `activity_log::tests::free_text_never_reaches_the_log` | 1 |
| Window files (`ui/`, `ui/views.js`, Tauri config) | Window | done, different | Same pages in a WKWebView. No Agent view was seen on a Mac. | connected | `tray::tests::view_hashes_are_fixed_words` | 14 |

## Terminal

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| The Terminal app (`apps/terminal/`) | Tauri app with tabs | done, different | Runs in a WKWebView. Seen only by the smoke run. | plain | `smoke-mac.sh: echo` | 1, 2, 3 |
| Tabs | Ctrl+Shift+T, Ctrl+Shift+W | done, different | Cmd+T, Cmd+W. The last tab quits the app. | plain | `smoke-mac.sh: second-tab`, `smoke-mac.sh: shortcuts` (`--full`) | 4 |
| Paste (`paste.rs`) | Ctrl+V, or Alt+V for an image | done, different | Cmd+V. An image alone sends Ctrl+V. | plain | `paste::tests::a_mac_paste_of_an_image_alone_is_the_image`, `smoke-mac.sh: paste-image` (`--full`) | 4 |
| Copy | Ctrl+Shift+C, or Ctrl+C on a selection | done, different | Cmd+C. The selection stays. Ctrl+C is always the interrupt. | plain | `smoke-mac.sh: copy` (`--full`) | 4 |
| Window keys (`ui/keys.js`) | Ctrl table | done, different | A Cmd table. A Cmd key with no action types nothing. | plain | `smoke-mac.sh: keys` | 4 |
| Menu bar (`menu.rs`) | No menu bar | done, different | Mac only: App, Edit and Window menus. Quit from the Dock does not ask about unsaved text. | plain | `edit::unix_tests::every_close_on_macos_goes_through_the_ask` | 4, 27 (30) |
| Row height face for the space character | Not needed | done, different | Mac only. A row is 18 px, as on Windows. | plain | `smoke-mac.sh: cell` | 4 |
| Tab title (`title.rs`) | Folder, then the program's title | done | Shared code. | plain | `title::tests::the_folder_name_is_the_last_part_of_a_unix_path`, `smoke-mac.sh: dir` | 1, 5 |
| Tab marks (`attention.rs`) | Dot, ring, taskbar flash | done, different | The Dock icon bounces once. A person saw the mark and the bounce (hand check, 2026-12-26). | plain | `attention::tests::a_bell_right_after_work_is_a_question` | 4 |
| Progress bar (`progress.rs`) | OSC 9;4 bar | done | Shared code. A person saw the bar on a tab (hand check, 2026-12-26). | plain | `progress::tests::each_state_of_the_table_is_read` | 1 |
| Mono face (`faces.rs`) | Bundled JetBrains Mono | done | Shared files. | plain | `smoke-mac.sh: faces` | 3 |
| Styled letters (`letters.rs`) | Bundled JuliaMono | done | Shared files. The drawing of the letters was not looked at. | plain | `letters::tests::the_face_gets_every_letter_that_the_mod_can_write` | 1 |
| Closed Claude tabs (`resume.rs`) | PowerShell tab, `claude --resume` | done, different | zsh or bash tab. No Agent home: the list lasts for this run only. No real `claude` ran. | connected | `smoke-mac.sh: resume-list`, `pty::unix_tests::the_resume_line_reaches_claude_as_its_own_arguments_in_one_write` | 19 |
| Reading a command for resume (`resume/unix.rs`) | PowerShell quoting | done, different | POSIX quoting. When in doubt nothing is kept. | connected | `resume::unix::tests::a_plain_claude_command_gives_its_id_and_mode` | 19 |
| Approval tab closes after 8 s without a run | Page rule | done | Same page code. No automated test on either platform, so only the smoke step shows the close after a withdraw. | connected | `smoke-mac.sh: approval-withdraw` | 16 |
| A shell that exits leaves its tab | `[process exited]` | done | Same page code. The test proves the exit event; the text in the tab was not looked at. | plain | `pty::unix_tests::a_pty_round_trip_reads_the_output_and_sees_the_exit` | 2 |
| Shells (`pty.rs`) | ConPTY; PowerShell 7, Windows PowerShell, cmd | done, different | A Unix pty; zsh, bash, fish, pwsh as login shells. Approval tabs are zsh, else bash. | plain | `smoke-mac.sh: echo`, `pty::unix_tests::each_shell_starts_as_a_login_shell` | 2 |
| Library search limit (`dll.rs`) | DLL search limit and static C runtime | not done | Not needed: macOS has no such DLL search. The hardened runtime is a different protection. | - | none | - |
| Console host (`host.rs`) | Newer ConPTY host shipped beside the exe | done, different | No console host. The word is `unix`: grapheme widths and pictures are on. | plain | `smoke-mac.sh: host` | 2 |
| Result marks, PowerShell (`shell_report.rs`, `shell_report.ps1`) | Title marks | not done | Windows form. The Mac form is the next row. | - | none | - |
| Result marks, zsh and bash (`shell_report/unix.rs` and 2 scripts) | No such files | done, different | OSC 6262 marks with a nonce. Some prompt setups are not tested. | connected | `smoke-mac.sh: result-marks`, `pty::unix_tests::real_shells_zsh_reports_a_result` | 18 |
| `--dir` and single instance (`folder.rs`) | Windows path rules | done, different | Unix path rules, a local disk only. One window for each Mac, whatever `HOME` is. | plain | `folder::tests::refuses_every_bad_unix_path_shape_by_text`, `smoke-mac.sh: second-launch` | 5 |
| Page files (`ui/`, xterm.js, widths, pictures, GPU) | xterm.js page | done | Same files. No smoke step draws a picture. A person drew one with the iTerm2 picture sequence (hand check, 2026-12-26). | plain | `smoke-mac.sh: renderer`, `pictures::tests::a_tab_draws_pictures_on_the_newer_host_only` | 3 |
| Link to the Agent (`agent_link.rs`) | Named pipe | done, different | Unix socket. No link to a running Agent was seen on a Mac. | connected | `agent_link::tests::an_approved_line_has_one_writer_and_two_callers`, `smoke-mac.sh: agent-link` | 10, 16 |
| Approval gate (`approval.rs`) | Bar, then PowerShell | done, different | zsh or bash. Refuses what the shell would not run as the bar shows it. No person approved a command on a Mac. | connected | `pty::unix_tests::nothing_reaches_the_pty_before_the_approval`, `smoke-mac.sh: approval-bar`, `smoke-mac.sh: approval-scripted-click` | 16, 17 |
| Markdown rules (`doc.rs`) | Windows path rules | done, different | Unix path rules, a local disk only, no blocking on a FIFO. | plain | `doc::unix_tests::only_a_regular_file_is_read_and_a_fifo_never_blocks`, `smoke-mac.sh: md-open` | 6 |
| Markdown panel (`ui/doc.js`) | Panel | done, different | Cmd keys. Same page. | plain | `smoke-mac.sh: md-open`, `smoke-mac.sh: md-link` | 6 |
| Diagrams (`ui/diagram.js`) | Mermaid | done | Same file. | plain | `smoke-mac.sh: md-diagram` | 6 |
| Paths in output (`paths.rs`) | Windows paths | done, different | Unix paths. | plain | `paths::tests::unix_paths_of_the_three_types_are_found` | 6 |
| Click on a path (`ui/paths.js`) | Ctrl+click | done, different | Cmd+click. | plain | `smoke-mac.sh: md-path` | 6 |
| `mdv` (`mdv.rs`) | `mdv.cmd` | done, different | An `sh` script in `~/.626labs/terminal/bin`. | plain | `mdv::unix_tests::the_script_has_these_bytes_and_these_modes`, `smoke-mac.sh: mdv` | 7 |
| File dialog (`pick.rs`) | Windows dialog | done, different | `NSOpenPanel`. It was never opened. | plain | `pick::tests::the_open_panel_offers_the_three_types` | 6 |
| Web links in the panel (rule and confirm) | Confirm, then the browser | done | Same rule and page. A person opened one link from the panel (hand check, 2026-12-26). | plain | `web::tests::the_plain_form_passes_and_gives_the_host` | 6 |
| Browser start (`web.rs`) | `ShellExecuteW` | done, different | `/usr/bin/open` with the address as one argument. Never run. | plain | `web::tests::on_macos_open_gets_the_address_as_its_one_argument` | 6 |
| File list (`browse.rs`) | File list | done, different | No FIFO or socket. It can list names from a volume mounted under the folder. | plain | `browse::tests::a_unix_folder_is_taken_in_name_order_whatever_the_disk_gives` | 6 |
| Panel copy (`ui/clip.js`) | Ctrl+C and Copy | done | Same page with Cmd. Nothing was copied in a test. | plain | `doc::pin_tests::a_copy_is_clean_text_and_the_source_comes_from_rust` | 4, 6 |
| Quote to tab (`quote.rs`) | `\| ` lines | done, different | The first line of a paste starts with `\| \| ` (bash 3.2). A file name with `:` or `\` gets no link. | plain | `quote::unix_tests::no_shell_runs_a_quoted_line`, `smoke-mac.sh: quote` | 7 |
| Quote list (`ui/quote.js`) | List under the text | done | Same page. | plain | `doc::pin_tests::a_quote_reaches_the_shell_through_rust_only` | 7 |
| Editor save (`edit.rs`, `edit/unix.rs`) | Save by one rename | done, different | Permission bits are kept. Extended attributes, ACLs and owner are not. | plain | `edit::unix_tests::the_new_file_has_the_permission_bits_of_the_old_one`, `smoke-mac.sh: edit-save` | 7 |
| Editor (`ui/edit.js`) | Editor, Ctrl+S | done, different | Cmd+S. | plain | `smoke-mac.sh: edit-save` | 7 |
| Code box (`ui/code.js`) | CodeMirror | done | Same files. | plain | `edit::pin_tests::the_code_editor_is_the_bundled_one_and_gets_text_only` | 7 |
| Smoke run (`smoke.rs`, `ui/smoke.js`) | No such run | done, different | Debug builds only. Default run and `--full` run. | plain | `smoke::tests::the_page_loads_the_smoke_script_first_and_it_waits_for_rust` | 3 |
| Smoke key presses (`smoke_mac.rs`) | No such file | done, different | Mac only, debug only. | plain | `smoke_mac::tests::the_bundle_step_names_the_bundle_or_says_there_is_none` | 4 |
| macOS content policy (`tauri.macos.conf.json`) | Base policy | done, different | Adds `connect-src 'self' ipc:`. | plain | `pictures::tests::on_macos_the_policy_adds_the_address_that_calls_rust` | 3 |
| Agent start from the Terminal (`agent_start.rs`) | Not needed: the installer starts the Agent | done, different | After an install or update only, or from "Start the Agent". Not run; `open` passing the first-run mark is not verified. A bundle copied by hand to `/Applications` did not start the Agent. "Start the Agent" started it on the first click, and the Terminal then connected to it over the pipe (hand check, 2026-12-26). | connected | `agent_start::tests::only_an_installed_bundle_starts_the_agent_after_an_update_or_an_install` | 21, 27 (30) |
| Connected or alone (`connected.rs`) | Always connected | done, different | See the last table. | both | `connected::tests::the_answer_for_each_layout` | 27 (30) |
| GPU renderer pins (`gpu.rs`) | WebGL, DOM fall back | done | Same page code. | plain | `smoke-mac.sh: renderer`, `gpu::tests::a_lost_context_falls_back_to_the_dom_renderer` | 3 |

## Pipe and shared crates

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| Pipe protocol and text checks (`crates/pipe/`) | Named pipe, `win.rs` | done | Shared protocol. `text.rs` adds the Unix "runs as shown" rule. | connected | `protocol::tests::every_variant_round_trips`, `text::tests::ordinary_text_is_not_hidden` | 10, 17 |
| macOS transport (`unix.rs`, `xpc.rs`) | Windows DACL and program check | done, different | A signed build: XPC, each end held to the team's signature. An unsigned build: Unix socket in the Agent home, peer user, program and audit token. Known gap of the unsigned build: see Known gaps. | connected | `unix::tests::hello_welcome_then_a_frame_each_way`, `unix::tests::a_program_in_another_place_is_refused` | 10 |
| Markdown renderer (`crates/mdrender/`) | Cleaned HTML | done | Shared code. | both | `tests::a_report_is_what_the_agent_made_before_the_move` | 1 |
| Test files, test vectors, manifests and icons | Used by both | done | The new bullets in the repo map. The Unix tests run on macOS. | - | `policy::tests::unix::the_shared_unix_path_table_holds` | 1, 25 |

## File-manager menu (Explorer on Windows, Finder on macOS)

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| Classic right-click entries (`shell_menu.rs`) | Folder, background and drive entries | not done | macOS has no right-click entry. A Services entry is not built. | connected | none | 9 |
| Menu package registration (`menu_package.rs`) | Windows 11 menu | not done | Windows only. The Mac entry points are in the last row of this table. | connected | none | - |
| Explorer command DLL (`crates/shellext/`) | `IExplorerCommand` | not done | Windows only. No Finder Sync extension (it needs an Xcode project). | connected | none | - |
| Menu package manifest (`packaging/menu/`) | MSIX manifest | not done | Windows only. | - | none | - |
| Finder entry points (`opened.rs`) | The Explorer entries above | done, different | Dock drop, "Open With" and `open -a`, at most 8. Never tried from the Finder window itself. | plain | `smoke-mac.sh: open-folder`, `smoke-mac.sh: open-md`, `smoke-mac.sh: open-event` (`--bundle`) | 9 |

## Package and updater

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| Windows package script (`scripts/build-release.ps1`) | vpk, packId `626Labs.Agent` | done, different | The Mac scripts are the next two rows. | - | `mac_package_tests::the_two_packages_cannot_be_confused` | 21 |
| Local bundle (`scripts/build-mac.sh`) | No such file | done, different | One app with the Agent as a helper inside. Ad hoc signature, this Mac's processor only. The release bundle was never started. | - | `mac_package_tests::the_script_puts_both_programs_where_the_layout_rule_looks`, `smoke-mac.sh: bundle` (`--bundle`) | 8, 21 |
| Unsigned pack (`scripts/pack-mac.sh`) | vpk pack | not done | It ran once and made a `.pkg`, a zip and a feed. The packed bundle fails `codesign --verify`. The `.pkg` was never opened. It needs signing at pack time. | - | none | 21 |
| macOS plists and entitlements (`packaging/mac/`) | No such files | done, different | Empty entitlements. Folders and Markdown, never the default app. | - | `mac_package_tests::a_folder_and_markdown_are_the_two_types_and_neither_is_a_default` | 8, 21 |

## Release

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| CI, Windows job (`.github/workflows/ci.yml`) | Format, lint, build, test | done | It passed on PR #114 for the Terminal part (items 1 to 9 and 25). It has not run on the held branches, which were only type-checked from the Mac. | - | PR #114 | - |
| CI, macOS job (`rust-macos` in `ci.yml`) | No such job | done | It passed on PR #114 for the Terminal part. It has not run on the held branches. | - | PR #114 | 1, 8 |
| Signed release (`.github/workflows/release.yml`) | Signed draft release on a tag | not done | The job `release-mac`, its dry run and `scripts/release-mac.sh` are written. No signed run happened: the Apple secrets are not set. See [mac-release.md](mac-release.md). | - | `mac_package_tests::the_macos_release_job_keeps_its_secrets_in` (the files only) | 24, 36 |
| Secret-scan hook (`.claude/hooks/`) | PowerShell installer | not done | The scan runs with bash on macOS. The hook installer is PowerShell and was not tried on a Mac. | - | none | - |
| Android widget (`apps/widget/`) | Private artifact | not done | Outside the port. It is not part of the Cargo workspace. | connected | none | - |
| Machine feed page (`apps/eyes/`) | Private artifact | not done | Outside the port. The Lab has no `macos` platform word yet. | connected | none | - |

## Things that came with the port

| Feature | Windows | macOS | Difference or what it needs | Plain or connected | Proof | Item |
|---|---|---|---|---|---|---|
| Work lane (`lane.rs`) | Read if a person writes `lane.json` | done, different | Local lane makes no key store and no Lab transport. The same code is in the Windows build. | connected | `lane::tests::a_local_lane_builds_none_of_the_real_pieces`, `lane::pin_tests::every_function_that_calls_the_lab_asks_the_gate` | 13 |
| First-run lane question (`ui/lane.js`) | None: a new machine takes the Lab path | done, different | macOS only. No default choice. A person saw the question and chose local (hand check, 2026-12-26). Which button had the focus was not noted. | connected | `lane::tests::the_choice_is_saved_once_and_only_while_undecided`, `lane::tests::the_windows_first_run_is_as_before` | 13 |
| Wall switch (`wall.rs`, `lane.rs`, `tray.rs`) | Two new tray lines, never run | done, different | Restart proven local to local only. Never taken down on a real machine. | connected | `lane::tests::the_wall_goes_up_in_one_order_write_shut_stop_end_restart`, `smoke-agent-mac.sh: the old process was gone before the new one built` (`--restart`) | 26 (29) |
| Terminal alone (`connected.rs`, `--terminal-only`) | Not offered: always connected | done, different | No Agent chrome or Agent home writes. No self-update. | plain | `smoke-mac.sh: alone`, `connected::tests::the_link_and_the_agent_home_are_behind_the_answer` | 27 (30) |

## Changes that reach Windows

None of these was built or run on Windows.

- The tray has two new lines on every machine: "Lab connection: on" and "Put the wall up" (the wall switch).
- The Resume button now ignores a click that is not a person's, and `tab_resume` writes its line through `send_line` (the same bytes).
- The window keys moved into one table, `ui/keys.js`. The Windows table is the old code moved.
- The lane is read at start. A machine with no `lane.json` takes the Lab path as before.
- The name Terminal 626 is in the window title, the header, the replies of `openTerminal` and `proposeCommand`, and the `mdv` message. The menu package's display name and "Open in 626 Terminal" keep the old words.

## Known gaps

- **The pipe's peer check, in a build with no certificate.** A build signed ad hoc (a developer's build, a smoke run) uses a Unix socket, and a process of the same user can pass its check. It connects, writes the hello, hands the socket to a helper process, and then replaces itself with the real program before the server looks. This was proven once against the server side, with the server paused by a signal. An impostor Terminal could answer approvals with no person, timed ones included. A build signed with a certificate does not use the socket. Its pipe is XPC, and the system names the process that sent each message, so the same trick is refused (`scripts/pipe-check-mac.sh` plays it). That build holds each end to a Developer ID certificate of the team and to the program's identifier. Two limits stay. No signed build has run yet, so the rule was proved with ad hoc signatures and made-up identifiers only. And any Terminal 626 that the team signed passes, an old version included: the layout rule of the socket does not apply.
- **Approved lines are typed into your shell.** On macOS a proposed command, a recipe line and a recipe value must be plain ASCII. The Terminal also refuses a tab, a history `!`, a leading `^` and a line over 1023 bytes. An accented letter or an emoji is refused.
- **The approval bar, on both platforms.** Your typing is not blocked while the bar is up, so half-typed text goes in front of the approved command. Your shell start files can change the folder, define an alias or read input before the line runs.
- **The Terminal alone cannot update itself.** The program that updates is the Agent.
- **Sessions on macOS.** The hidden flag `--session-supervisor` runs any full-path program with your own rights. If the Agent and its watcher are both killed with `SIGKILL`, `claude` stays. An npm-installed `claude` that needs `node` from a version manager does not start.
- **Result marks.** bash 3.2 sends no mark for a line that is only a subshell. Output of your own `precmd` lands inside the result. bash result tabs are not login shells. Prompt themes and plugins were not tested.
- **Unsaved text.** Quit from the Dock and a log out do not ask about it.
- **Panel.** A file name with `:` or `\` gets no link in a document. A path under an enabled `/net` mount point could mount before the local-disk check.
- **No `HOME`.** With `HOME` missing the window did not crash, but the page never reported in the smoke run. The cause was not found.
- **After Quit.** After Quit in the menu bar, only "Start the Agent" in the Terminal's app menu or the next login starts the Agent.
- **Smoke runs with the screen locked.** A locked screen keeps every app back, so such a run does not show that a window stays back. Bundle runs made that way hid one fault: a real open event brought the window forward for about half a second. The fault is fixed, and both smoke scripts now say when the screen was locked.
- **The lane covers the Agent only.** A Claude Code session whose account has the 626 Labs Dash connector can still reach the Lab.

## Not checked on a screen or a real machine

A person does these by hand, on any Mac. No agent does them. With the wall up, every group but "Enroll and the Keychain" and the steps that name the Lab works on a machine that is also used for an employer's work. The steps that need the Lab need the wall down: only the owner takes it down, by his own click, when no employer's work is under way (ground rule 1). Each step says what to do and what should show.

### Build and first run

1. Run `cargo test --workspace`. All tests should pass.
2. Run `bash scripts/smoke-mac.sh --full` and leave the Mac alone. It should exit 0, with no step skipped that needs keys or the clipboard. It takes the keyboard and the clipboard for a few seconds.
3. Run `bash scripts/build-mac.sh`. It should end with the path of the app.
4. Copy the app to `/Applications` and open it. A window with a zsh prompt should show. This is the first start of a release bundle. Note any Gatekeeper message.
5. Try `--dir` and a second start: run `open -n -a "Terminal 626" --args --dir <folder>` while it runs. A new tab should open in the same window.
6. Press Cmd+T, Cmd+W, Ctrl+Tab, Cmd+C, Cmd+V, Cmd+Shift+M, and Cmd+click a path to a `.md` file. Each should act as the guide says. Paste an image into Claude Code.
7. Open a Markdown file with the MD button. The open panel should show only `.md`, `.markdown` and `.mmd`. Edit, save, and close with unsaved text: it should ask.
8. Draw a picture and a progress bar. Ring the bell in a tab that is not in front: the tab gets a mark and the Dock icon bounces once. macOS bounces the icon only while another app is in front.

    ```sh
    printf '\033]1337;File=inline=1;size=%s:%s\a\n' "$(stat -f%z picture.png)" "$(base64 -i picture.png)"
    printf '\033]9;4;1;40\a'; sleep 5; printf '\033]9;4;0\a'
    sleep 5; printf '\a'
    ```

9. Click a web link in the panel and confirm. The browser should open the address.

**Result, 2026-12-26.** The owner did steps 4 to 9 by hand, on a Mac that is also used for an employer's work. The app was the release bundle of 0.16.0 (`bbc0647`, ad hoc signature), copied to `/Applications`. All six steps passed. No Gatekeeper message showed. The Agent did not start: no menu bar item, no process, no login item. An agent ran steps 1 and 3: 1,025 tests pass, and the build ends with the path of the app. Step 2 is open.

In step 7, the open panel does not show `/tmp`. Press Cmd+Shift+G and type the folder.

### Lanes and the wall

1. Start the Agent on a Mac that has no `lane.json` and no `machine.json`. Status should ask "Keep this Mac local" or "Connect this Mac to the Lab", with neither button in focus.
2. Choose local. Status and the menu bar should say that the Mac is local only. You should not be able to enroll.
3. With a session running, choose **Put the wall up**. Status should ask once. After yes, the session ends and the Agent restarts in the local lane.
4. Choose **Take the wall down**. Status should ask once with the caution. After yes, the Agent restarts in the Lab lane.
5. With the wall up, watch the network (for example with `nettop`). The Agent should contact no Lab host.

**Result, 2026-12-26.** The owner did steps 1 and 2 by hand, with the release bundle of 0.16.0 in `/Applications`, on a Mac that is also used for an employer's work. "Start the Agent" in the Terminal's app menu worked on the first click. Status asked, and the owner chose local. Status and the menu bar menu both read "Wall up: local only". Status offers "Take the wall down" and no way to enroll.

For step 5, an agent read the running Agent from outside for 60 seconds. It had 0 network sockets in 30 of 30 looks, and `nettop` showed no traffic for it. `lane.json` holds the local lane and only the owner can read it. There is no `machine.json` and no Keychain item. The log names no host. The Agent's only connections were its pipe and the socket that stops a second copy.

Steps 3 and 4 are open. They take the wall down, so they wait for the owner's own click at a time with no employer's work under way.

The owner found the wording awkward: Status said "Local only." a second time under the wall's line, and the switch had a long label. List item 39 changed both, and the menu's update line of a copy with no updater.

### Enroll and the Keychain

1. Run `cargo test -p agent real_keychain -- --ignored`. Three tests touch the real login Keychain and should pass.
2. Enroll from Status. Status should read "Enrolled as" and the name. Keychain Access should show the item of service `626labs-agent`.
3. Quit and start the Agent. It should still be enrolled.
4. Build again and start the new build. Note whether macOS asks for access to the Keychain item.
5. Lock the Keychain or choose Deny. Status should show why, and no new key should be made.
6. Pair a phone. Compare the 6 digits. Approve one harmless request from the phone.

### Menu bar and actions

1. The menu bar item should show, with no Dock icon. A left click opens the menu. Open every view.
2. Restart the Mac or log out and in. The Agent should start with no window.
3. From the Lab, run each of the seven actions once: a notification, a question, a file (also in VS Code), a terminal, a report, a command and a recipe. Each should act as on Windows.
4. Ask for a file outside the allowed folders. The approval should show Allow once, Always allow and Deny.

### Notifications

1. Allow notifications at the first one.
2. Send a question with 2 choices. It should show as a silent banner with no window. Answer under **Options**. Answer a second one the same way from Notification Centre.
3. With the screen locked, press a button. The Mac should ask you to unlock first.
4. Click the body of a note. The window should open at the question.
5. Send a question with 5 choices, then a text question. Each should open the window.
6. Let a question time out. Its note should go, and a "You missed" note should open Missed.
7. Quit while a question note is up and start the Agent again. The note should be gone.
8. Click a New report note. It should open that report. A note for a deleted report should do nothing.
9. With the Agent's window in front, send a note. The banner should still show.
10. With Focus on, send a question. Note whether you see it before it times out.
11. Trigger a folder approval. It shows 3 buttons. Check how much of the path you can read.
12. Deny notifications in System Settings and send a question. The window should open.

Not known: whether macOS shows the buttons for a category that was registered just before the post.

### Approvals, recipes, results and Resume

1. Approve a harmless command at the bar. Nothing should reach the tab before you approve. The command should run once.
2. Try a command with a tab, a `!` or an accented letter. It should be refused with a reason.
3. Approve for 1 day and send the same command again. It should run with no prompt. A `sudo` command should offer only **Approve once**.
4. Save a recipe with a text parameter. Run it with quotes and `;` in the value. The program should get one argument.
5. Run a recipe with **Send the result back**, with your own prompt theme. The Lab should get the exit code and the last lines.
6. Run a `claude` recipe with `--session-id`, close the tab, press **Closed**, then **Resume**. The session should come back.

### Sessions

1. Add the folder of your repos in Settings. Run `claude remote-control` by hand once in a repo and answer both questions.
2. Start a session from **Sessions**. It should show in the Claude app. Turn on "Send replies as reports" and check that a report arrives.
3. Press **Stop**, then start one again and **Quit** the Agent. No `claude` process should stay.

### Finder

1. Drop a folder on the Dock icon. A tab should open there.
2. Use **Open With** on a `.md` file. A tab should open with the file in the panel.
3. Select 10 folders and open them with the app. 8 tabs should open, with a note for the rest.

### The updater and the package

1. Run `VPK=<path to vpk> bash scripts/pack-mac.sh`. It should write `.pkg`, zip and feed files.
2. Install the `.pkg`. Note the Gatekeeper message. The Terminal should open and start the Agent.
3. After signing exists (list item 24), run `codesign --verify --deep --strict` on the installed app. It should pass.
4. With two `osx` releases published, wait 2 minutes after start. The update should download, and "Restart to install" should apply it. The Agent should come back.
5. Run the uninstall steps in the [guide](guide.md). No login item should stay.

### The Terminal alone

1. Run `bash scripts/build-mac.sh --terminal-only` and open the app. The title bar should show no Agent dot, and no menu should name an Agent.
2. Open tabs, the panel, the editor, `mdv` and Quote to tab. All should work.
3. Check that `~/.626labs/agent` was not made.

## Open questions for the owner

1. **Name and identifier of the Terminal alone.** Answered on 2026-12-25: the name is Terminal 626, for the Terminal alone and for the full package. The identifier stays `com.626labs.terminal`, and the Agent keeps its name. Open: how the Terminal alone updates. Open on Windows: the menu package's display name and the menu text "Open in 626 Terminal" keep the old words until a Windows machine checks a change.
2. **Licence** of the Terminal alone.
3. **Wording of ground rule 1.** Answered on 2026-12-25: the owner approved the new wording, and `CLAUDE.md` has it. The Status view, the guide and the hand check now say the same as the rule: the wall stays up during an employer's work.
4. **The pipe's peer check gap.** Answered on 2026-12-25: the real fix comes before the first Mac build. Built on 2026-12-28: a signed build uses XPC with a code-signing requirement on each end. A small launchd job, which is the Agent's own program, lets the two find each other and carries no traffic. Open: the first signed build must show that the Developer ID rule accepts the real programs.
5. **Command delivery by file.** Write the approved command to a private file and type one fixed ASCII line that reads it. That removes the ASCII, tab, `!` and long-line refusals. Build it?
6. **Question notifications or the window.** A question with 1 to 4 choices shows as a notification, as on Windows. With Focus on it can time out unseen. Keep this?
7. **Approvals on notifications.** Folder approvals get buttons on macOS, and a banner can cut off the path. Keep this, or ask in the window only?
8. **The folder `~/.626labs/terminal`.** `mdv` installs there. A person who has only the Terminal would probably not want that name. Change it?
9. **A Windows Terminal-only package.** Windows has none. Build one?
10. **`wincheck`.** The Windows type check ran from a script outside the repo. Adopt it in the repo?

## Findings on the Windows side

The run found these and did not change them. D numbers point to the run's decision ledger (`docs/cart-runs/2026-12-24-mac-port/decisions.md`).

- D49: a process of the same user can reach the Terminal by other means, such as injection into it.
- D55: a failed read of the machine key shows "not enrolled", and Enroll then writes a new key over the old one.
- D67: the person's typing is not blocked while the approval bar is up.
- D67: look-alike letters, non-breaking spaces and variation selectors show as they are on the bar.
- D67: folder names are not checked for hidden characters.
- D67: the person's shell start files can change the folder, define an alias or read input before the approved line runs.
- D74: the result nonce is in PowerShell's command line and in a global variable, so code in the tab could forge a result.
- D76: a refused flag written inside quotes still keeps a closed-tab record.
- D76: an id after `--` is kept although `claude` reads it as prompt text.
- D83: the Stop hook start also runs the Velopack start-up code, so a waiting update can apply in the middle of a session.
- D90: with no Agent, the Terminal still shows "Agent: not connected".
