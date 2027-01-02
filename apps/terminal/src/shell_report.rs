//! How a tab opened for a recipe with "send the result back" learns that its
//! command ended. The command itself is typed exactly as approved; nothing
//! is wrapped around it or added to it. This is the PowerShell form; the zsh
//! and bash form is `shell_report/unix.rs`.
//!
//! PowerShell starts with `-NoExit -Command <init>`. The init
//! (`shell_report.ps1`) runs after the person's profile and wraps two
//! functions, `PSConsoleHostReadLine` and `prompt`, to leave two marks:
//! `6262;C;<nonce>;<row>;<col>` when a command line was read and is about to
//! run, and `6262;D;<nonce>;<exit code>;<row>;<col>` when the next prompt
//! comes. The exit code follows the rule of VS Code's shell integration:
//! `$?` true is 0, else a nonzero `$LASTEXITCODE`, else 1.
//!
//! A mark is the console title for 150 ms, not a private OSC sequence. ConPTY
//! passes a sequence it does not know straight on, ahead of text it has not
//! painted yet, so a private one landed in the middle of the output (seen on
//! Windows 11 build 26320 in both PowerShells). The title comes after the
//! text of the same paint. The row and column let the window check that: its
//! own cursor must be there, else nothing is sent.
//!
//! The nonce is new for each tab. It stops text that a command prints (a
//! file that holds a title sequence) from passing as the real mark. It is not
//! a secret from the command: anything that runs in that PowerShell can read
//! it.
//!
//! Without PSReadLine, or in a restricted language mode, the init leaves no
//! marks, so no result is ever sent from that tab.
//!
//! A plain tab runs the same init with an empty nonce, which leaves no
//! marks. There the init does one thing for every tab: before each prompt it
//! tells the Terminal which folder the shell is in, so the tab can come back
//! there at the next start (`folder_mark.rs`). The person's own prompt runs
//! after it, unchanged, and nothing is printed.
//!
//! A tab opened while broadcast mode is on has `LABS_ON_AIR=1` (`pty.rs`),
//! and the init then gives it a prompt with the last folder name only.
//!
//! In a plain tab, on air or off air, the init also defines a function
//! `claude`. A session tells the tab's state (`tab_state.rs`), and on air
//! shows its cards on the Stage, only when Claude Code has the Terminal's
//! settings file (`stage.rs`). A person who took a session up again with
//! `claude --continue` left the flag out, and the Stage stayed dark for the
//! whole show. The function puts `--settings` and the file first on the
//! command line of the real program. It starts nothing by itself, it keeps a
//! command line that has its own `--settings`, and it is not defined over a
//! function or an alias of the person's profile. A tab opened for a recipe
//! has no such function: there the approved command runs as it was approved.

use std::ffi::OsString;

/// The zsh and bash forms.
#[cfg(unix)]
pub mod unix;

const INIT: &str = include_str!("shell_report.ps1");

/// 128 random bits as hex. `None` when the system has no randomness; the tab
/// then starts as a plain one and sends nothing.
pub fn new_nonce() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The init script for one tab, without its comment lines.
fn init_script(nonce: &str) -> String {
    INIT.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("@NONCE@", nonce)
}

/// The PowerShell arguments for a tab that reports. Every part is fixed but
/// the nonce, which is hex.
pub fn shell_args(nonce: &str) -> Vec<OsString> {
    vec![
        "-NoExit".into(),
        "-Command".into(),
        init_script(nonce).into(),
    ]
}

/// The PowerShell arguments for a plain tab: the same init with no nonce,
/// so it leaves no marks of a command. It tells the shell's folder before
/// each prompt (`folder_mark.rs`), and in a tab opened on air it sets the
/// short prompt.
pub fn plain_args() -> Vec<OsString> {
    shell_args("")
}

/// True when `data`, as xterm.js hands it over, is only what a terminal
/// answers by itself: cursor position, device status and attributes, mode
/// and window reports, focus in and out, and colour or setting reports.
/// Everything else (keys, paste, mouse reports) counts as typing.
///
/// Shift+F3 and its kin look the same as a cursor position. They put no text
/// in a shell, so that overlap does no harm.
pub fn is_auto_reply(data: &str) -> bool {
    let mut rest = data;
    while !rest.is_empty() {
        match one_reply(rest) {
            Some(n) => rest = &rest[n..],
            None => return false,
        }
    }
    true
}

/// The length of the reply at the start of `s`, if there is one.
fn one_reply(s: &str) -> Option<usize> {
    if let Some(body) = s.strip_prefix("\x1b[") {
        let params = body
            .bytes()
            .take_while(|b| matches!(b, b'0'..=b'9' | b';' | b'?' | b'>'))
            .count();
        let has_digit = body.as_bytes()[..params].iter().any(u8::is_ascii_digit);
        let after = &body[params..];
        let last = if (params == 0 && after.starts_with(['I', 'O']))
            || (has_digit && after.starts_with(['R', 'n', 'c', 't']))
        {
            1
        } else if has_digit && after.starts_with("$y") {
            2
        } else {
            return None;
        };
        return Some(2 + params + last);
    }
    // Colour reports (OSC) and setting reports (DCS) end with ESC \.
    if s.starts_with("\x1b]") || s.starts_with("\x1bP") {
        let end = s[2..].find('\x1b')? + 2;
        return s[end..].starts_with("\x1b\\").then_some(end + 2);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_init_is_one_safe_argument() {
        let nonce = new_nonce().unwrap();
        assert_eq!(nonce.len(), 32);
        assert_ne!(nonce, new_nonce().unwrap());
        let args = shell_args(&nonce);
        assert_eq!(args[0], "-NoExit");
        assert_eq!(args[1], "-Command");
        let script = args[2].to_str().unwrap();
        assert!(script.contains(&nonce));
        assert!(!script.contains("@NONCE@"));
        // A double quote would need escaping on the command line.
        assert!(!INIT.contains('"'));
        assert!(!script.contains('\r'));
        // A dropped comment must not take code with it: none at a line end.
        assert!(!script.contains('#'));
    }

    /// The text with every space and line end removed.
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn the_powershell_prompt_on_air_shows_the_last_folder_name() {
        let script = packed(&init_script(""));
        let prompt = packed(
            r"if ($env:LABS_ON_AIR -eq '1') {
              function global:prompt {
              $here = $ExecutionContext.SessionState.Path.CurrentLocation.Path
              $name = $here.TrimEnd([char[]]'\/')
              $name = $name.Substring($name.LastIndexOfAny([char[]]'\/') + 1)
              if ($name -eq '' -or $name.EndsWith(':')) { $name = $here }
              'PS ' + $name + ('>' * ($NestedPromptLevel + 1)) + ' '
              } }",
        );
        assert_eq!(script.matches(&prompt).count(), 1);
        // Before the wrapper takes the prompt, so the marks call the short one.
        let wrapper = script.find("Prompt=$function:prompt").expect("the wrapper");
        assert!(script.find(&prompt).unwrap() < wrapper);
        // The function `claude` does not ask for the mode.
        assert_eq!(script.matches("LABS_ON_AIR").count(), 1);
        // With no nonce there are no marks.
        assert!(script.contains("if(''-and$ExecutionContext"));
        let args = plain_args();
        assert_eq!(args.len(), 3);
        assert_eq!(packed(args[2].to_str().unwrap()), script);
    }

    /// Every plain PowerShell tab tells its folder before each prompt, with
    /// the sequence that Windows Terminal reads, and prints nothing.
    #[test]
    fn a_powershell_tab_tells_its_folder_before_each_prompt() {
        let script = packed(&init_script(""));
        let block = packed(
            r"if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage') {
              $global:__Lab626Here = $function:prompt
              function global:prompt {
              $ok = $?
              try {
              $at = $ExecutionContext.SessionState.Path.CurrentLocation
              if ($at.Provider.Name -eq 'FileSystem') { [Console]::Write(('{0}]9;9;{1}{0}\' -f [char]27, $at.ProviderPath)) }
              } catch { }
              if (-not $ok) { Microsoft.PowerShell.Utility\Write-Error 'x' -ErrorAction Ignore }
              & $global:__Lab626Here
              } }",
        );
        assert_eq!(script.matches(&block).count(), 1);
        // With a nonce too: a tab opened for a recipe is the same here.
        let recipe = packed(&init_script("00ff00ff00ff00ff00ff00ff00ff00ff"));
        assert_eq!(recipe.matches(&block).count(), 1);
        // After the short prompt of a tab opened on air, so it calls that
        // one, and before the wrapper of a recipe's tab, so the marks of a
        // command come last.
        let at = script.find(&block).unwrap();
        assert!(script.find("functionglobal:prompt{$here=").unwrap() < at);
        assert!(at < script.find("Prompt=$function:prompt").unwrap());
        // The one place that writes to the console, and it writes the
        // sequence only: ESC ] 9 ; 9 ; the folder, ESC and a backslash.
        assert_eq!(script.matches("[Console]::Write(").count(), 1);
        assert_eq!(script.matches("]9;9;").count(), 1);
        // The person's prompt is called once, last, and its text is not
        // touched.
        assert_eq!(script.matches("$global:__Lab626Here").count(), 2);
        assert!(block.ends_with("&$global:__Lab626Here}}"));
        // The folder is the shell's own: nothing of the environment or of a
        // file goes into the sequence.
        assert!(!block.contains("$env:"));
        assert!(!block.to_lowercase().contains("get-content"));
        // Three prompts in the file: the short one, this one, the recipe's.
        assert_eq!(script.matches("functionglobal:prompt{").count(), 3);
        // The arguments of a plain tab are this script and no other.
        let args = plain_args();
        assert_eq!(args.len(), 3);
        assert_eq!(args[0], "-NoExit");
        assert_eq!(args[1], "-Command");
        assert_eq!(packed(args[2].to_str().unwrap()), script);
    }

    /// In a plain tab, on air or off air, a `claude` that the person starts
    /// gets the Terminal's settings file, also with `--continue` and
    /// `--resume`.
    #[test]
    fn a_claude_that_the_person_starts_in_a_plain_tab_gets_the_terminal_s_settings() {
        let script = packed(&init_script(""));
        let function = packed(
            r"if (-not '' -and $env:LABS_STAGE_SETTINGS -and -not (Get-Command -Name claude -CommandType Function, Alias -ErrorAction Ignore)) {
              function global:claude {
              $real = Get-Command -Name claude -CommandType Application, ExternalScript -ErrorAction Ignore | Select-Object -First 1
              if (-not $real) { throw 'claude was not found on PATH.' }
              $more = @($args)
              if ($env:LABS_STAGE_SETTINGS -and -not ($more -like '--settings*')) { $more = @('--settings', $env:LABS_STAGE_SETTINGS) + $more }
              if ($MyInvocation.ExpectingInput) { $input | & $real @more } else { & $real @more }
              } }",
        );
        assert_eq!(script.matches(&function).count(), 1);
        // The variable is the one that a tab gets from the Stage.
        assert_eq!(crate::stage::SETTINGS_VAR, "LABS_STAGE_SETTINGS");
        assert_eq!(script.matches("LABS_STAGE_SETTINGS").count(), 3);
        // The file's name comes from the tab's environment, and it is one
        // argument: no text is built into a command line.
        assert_eq!(script.matches("--settings").count(), 2);
        assert!(script.contains("$more=@('--settings',$env:LABS_STAGE_SETTINGS)+$more"));
        // The real program is started in one line, with the person's
        // arguments as they were, and text from a pipe goes on to it.
        assert_eq!(script.matches("&$real@more").count(), 2);
        assert_eq!(script.matches("$real").count(), 4);
        // The function starts nothing by itself, and builds no command text.
        let whole = INIT.to_lowercase();
        for word in [
            "start-process",
            "invoke-expression",
            "iex ",
            "invoke-command",
            "[scriptblock]::create",
            "start-job",
            "-encodedcommand",
        ] {
            assert!(!whole.contains(word), "{word}");
        }
        assert_eq!(script.matches("functionglobal:claude{").count(), 1);
        // A tab opened for a recipe has a nonce: the gate is then false, and
        // an approved command runs as it was approved.
        assert!(INIT.contains("\nif (-not '@NONCE@' -and $env:LABS_STAGE_SETTINGS -and -not ("));
        let recipe = packed(&init_script("00ff00ff00ff00ff00ff00ff00ff00ff"));
        assert!(recipe
            .contains("}if(-not'00ff00ff00ff00ff00ff00ff00ff00ff'-and$env:LABS_STAGE_SETTINGS"));
        // The gate does not ask for the mode: the function is there off air
        // too, and the hooks then tell the tab's state (`tab_state.rs`).
        assert!(!function.contains("LABS_ON_AIR"));
        // After the short prompt, and before the wrapper of a recipe's tab.
        let prompt = script
            .find("functionglobal:prompt{$here=")
            .expect("the prompt");
        let wrapper = script.find("Prompt=$function:prompt").expect("the wrapper");
        let at = script.find(&function).unwrap();
        assert!(prompt < at && at < wrapper);
    }

    #[test]
    fn the_zsh_prompt_on_air_shows_the_last_folder_name() {
        let script = packed(include_str!("shell_report.zsh"));
        for once in [
            "__lab626_short(){PROMPT='%1~%#'RPROMPT=}",
            "if[[${LABS_ON_AIR-}==1]];thenadd-zsh-hookprecmd__lab626_shortfi}",
            "if[[-n$__lab626_nonce]];thenadd-zsh-hookpreexec__lab626_preexec\
             add-zsh-hookprecmd__lab626_precmdfi",
        ] {
            assert_eq!(script.matches(once).count(), 1, "{once}");
        }
        assert_eq!(script.matches("PROMPT=").count(), 2);
    }

    #[test]
    fn the_bash_prompt_on_air_shows_the_last_folder_name() {
        let script = packed(include_str!("shell_report.bash"));
        for once in [
            r"__lab626_short(){localcode=$?PS1='\W\$'return$code}",
            "if[\"${LABS_ON_AIR-}\"=1];thencase$(declare-pPROMPT_COMMAND2>/dev/null)in",
            "'declare-a'*)PROMPT_COMMAND+=(__lab626_short);;",
            "*)PROMPT_COMMAND=\"${PROMPT_COMMAND:+$PROMPT_COMMAND$__lab626_nl}__lab626_short\";;",
            "if[-n\"$__lab626_nonce\"];then",
        ] {
            assert_eq!(script.matches(once).count(), 1, "{once}");
        }
        assert_eq!(script.matches("PS1=").count(), 1);
    }

    #[test]
    fn the_terminals_own_replies_are_not_typing() {
        for auto in [
            "",
            "\x1b[1;1R",
            "\x1b[24;80R",
            "\x1b[?24;80R",
            "\x1b[0n",
            "\x1b[?1;2c",
            "\x1b[>0;276;0c",
            "\x1b[I",
            "\x1b[O",
            "\x1b[?1004;1$y",
            "\x1b[8;24;80t",
            "\x1b]11;rgb:0f0f/1f1f/3131\x1b\\",
            "\x1bP1$r0m\x1b\\",
            "\x1b[I\x1b[1;1R",
        ] {
            assert!(is_auto_reply(auto), "{auto:?}");
        }
    }

    /// The page's side of the zsh and bash marks: the nonce is checked before
    /// anything, a mark of ours or not is never drawn, and only the first
    /// start counts.
    #[test]
    fn the_page_takes_a_unix_mark_only_with_the_tabs_nonce() {
        let js: String = include_str!("../ui/main.js").split_whitespace().collect();
        assert!(js.contains(
            "functiononOsc(data){varm=/^(?:(C)|(D));([0-9a-f]{32})(?:;(\\d{1,3}))?$/.exec(data);\
             if(m&&m[3]===nonce)mark(m[1],m[3],m[4],true);returntrue;}"
        ));
        assert!(js.contains(
            "if(window.Keys.isMac()){term.parser.registerOscHandler(6262,onOsc);return;}"
        ));
        assert_eq!(js.matches("registerOscHandler(6262,").count(), 1);
        assert!(js.contains("if(start===null){"));
    }

    #[test]
    fn keys_paste_and_the_mouse_are_typing() {
        for typed in [
            "a",
            "\r",
            " ",
            "\x03",
            "\x1b",
            "\x1b[A",
            "\x1bOP",
            "\x1b[3~",
            "\x1b[200~hi\x1b[201~",
            "\x1b[<0;3;4M",
            "\x1b[1;1Rls",
            "ls\x1b[1;1R",
            "\x1b[R",
            "\x1b]11;rgb:0",
            "\x1b]11;x\x1b[A",
            "\u{e9}",
        ] {
            assert!(!is_auto_reply(typed), "{typed:?}");
        }
    }
}
