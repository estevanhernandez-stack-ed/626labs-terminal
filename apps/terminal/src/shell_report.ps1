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
