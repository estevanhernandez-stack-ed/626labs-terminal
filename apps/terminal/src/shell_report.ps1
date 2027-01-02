# Tells Terminal 626 when a command starts and how it ended, in a
# tab opened for a recipe whose result goes back. Runs once, after the
# profile, as -NoExit -Command. It only wraps two functions; the approved
# command is still typed into the shell exactly as approved. A plain tab
# opened on air runs this file too, with no nonce: the short prompt only.
#
# No double quotes in this file: it travels as one command-line argument.
# shell_report.rs drops comment lines and fills in the nonce.
# A tab opened on air shows the last folder name only, in place of the
# person's own prompt. A drive root has no folder name and shows whole. This
# comes first, so the wrapper below calls it and the marks stay.
if ($env:LABS_ON_AIR -eq '1') {
    function global:prompt {
        $here = $ExecutionContext.SessionState.Path.CurrentLocation.Path
        $name = $here.TrimEnd([char[]]'\/')
        $name = $name.Substring($name.LastIndexOfAny([char[]]'\/') + 1)
        if ($name -eq '' -or $name.EndsWith(':')) { $name = $here }
        'PS ' + $name + ('>' * ($NestedPromptLevel + 1)) + ' '
    }
}
# A claude that the person starts in a plain tab gets the Terminal's hooks
# (stage.rs), on air and off air: the settings file goes first on its command
# line, also with --continue and --resume. Off air the hooks tell the tab's
# state only, one of three fixed words (tab_state.rs). On air they also make
# the Stage's cards. The function starts nothing by itself, and it adds one
# flag and its file: the file is this program's own, and its name comes from
# the tab's environment. A command line that has its own --settings stays as
# it is. A function or an alias named claude from the person's profile stays
# theirs. Not in a tab opened for a recipe: an approved command runs as it
# was approved.
if (-not '@NONCE@' -and $env:LABS_STAGE_SETTINGS -and -not (Get-Command -Name claude -CommandType Function, Alias -ErrorAction Ignore)) {
    function global:claude {
        $real = Get-Command -Name claude -CommandType Application, ExternalScript -ErrorAction Ignore | Select-Object -First 1
        if (-not $real) { throw 'claude was not found on PATH.' }
        $more = @($args)
        if ($env:LABS_STAGE_SETTINGS -and -not ($more -like '--settings*')) { $more = @('--settings', $env:LABS_STAGE_SETTINGS) + $more }
        if ($MyInvocation.ExpectingInput) { $input | & $real @more } else { & $real @more }
    }
}
# Tells Terminal 626 which folder the shell is in, before each prompt, so a
# tab can come back there at the next start (folder_mark.rs). It is the
# sequence that Windows Terminal reads for the same purpose: OSC 9 ; 9 ;
# folder ST. Only a folder of the file system is told: a registry or
# certificate drive is not a place to start a shell in. The person's own
# prompt runs after it and sees $? as it was. Nothing is printed.
if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage') {
    $global:__Lab626Here = $function:prompt
    function global:prompt {
        $ok = $?
        try {
            $at = $ExecutionContext.SessionState.Path.CurrentLocation
            if ($at.Provider.Name -eq 'FileSystem') { [Console]::Write(('{0}]9;9;{1}{0}\' -f [char]27, $at.ProviderPath)) }
        } catch { }
        if (-not $ok) { Microsoft.PowerShell.Utility\Write-Error 'x' -ErrorAction Ignore }
        & $global:__Lab626Here
    }
}
# No nonce, no marks.
if ('@NONCE@' -and $ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage' -and (Test-Path -LiteralPath 'Function:\PSConsoleHostReadLine')) {
    $global:__Lab626 = @{ Prompt = $function:prompt; Read = $function:PSConsoleHostReadLine; Busy = $false; Nonce = '@NONCE@' }
    # One mark, as the console title for a moment, with the cursor's place.
    # A title reaches the window after all text written before it. A private
    # sequence does not: ConPTY sends it ahead of text it has not painted.
    $global:__Lab626.Mark = {
        param($word, $rest)
        try {
            $was = [Console]::Title
            [Console]::Title = '6262;{0};{1}{2};{3};{4}' -f $word, $global:__Lab626.Nonce, $rest, ([Console]::CursorTop - [Console]::WindowTop), [Console]::CursorLeft
            # ConPTY paints about every 16 ms, and sends only the last title.
            [Threading.Thread]::Sleep(150)
            [Console]::Title = $was
        } catch { }
    }
    function global:PSConsoleHostReadLine {
        $ok = $?
        # PSReadLine reads $? first thing, so put it back.
        if (-not $ok) { Microsoft.PowerShell.Utility\Write-Error 'x' -ErrorAction Ignore }
        $line = & $global:__Lab626.Read
        if (-not [string]::IsNullOrWhiteSpace($line)) {
            $global:__Lab626.Busy = $true
            & $global:__Lab626.Mark 'C' ''
        }
        $line
    }
    function global:prompt {
        $ok = $?
        # A prompt with no command before it, the first one included, says nothing.
        if ($global:__Lab626.Busy -and $NestedPromptLevel -eq 0) {
            $global:__Lab626.Busy = $false
            $code = 0
            if (-not $ok) {
                $code = $ExecutionContext.SessionState.PSVariable.GetValue('global:LASTEXITCODE')
                if ($code -isnot [int] -or $code -eq 0) { $code = 1 }
            }
            & $global:__Lab626.Mark 'D' (';{0}' -f $code)
        }
        # The person's own prompt sees $? and $LASTEXITCODE as they were.
        if (-not $ok) { Microsoft.PowerShell.Utility\Write-Error 'x' -ErrorAction Ignore }
        & $global:__Lab626.Prompt
    }
}
