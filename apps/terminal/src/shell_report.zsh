# Tells Terminal 626 when a command starts and how it ended, in a
# zsh tab opened for a recipe whose result goes back. It is the .zshenv of a
# private ZDOTDIR; shell_report/unix.rs fills in the nonce and writes it with
# the other three start files. The approved command is still typed into the
# shell exactly as approved. A plain tab opened on air uses these files too,
# with an empty nonce: no marks, the short prompt only.

# The nonce stays in this shell: not exported, and the file that holds it is
# gone before any start file of the person runs.
'builtin' 'typeset' -gr +x __lab626_nonce='@NONCE@'
'builtin' 'typeset' -g __lab626_dir="$ZDOTDIR"
/bin/rm -f -- "$__lab626_dir/.zshenv"

# ZDOTDIR as the person has it: before each of their start files.
__lab626_theirs() {
  'builtin' 'unset' ZDOTDIR
  if (( __lab626_had )); then
    'builtin' 'typeset' -g ZDOTDIR="$__lab626_value"
    # Also under allexport, only as exported as it was.
    if (( __lab626_exported )); then
      'builtin' 'export' ZDOTDIR
    else
      'builtin' 'typeset' -g +x ZDOTDIR
    fi
  fi
}

# Keeps what the person's file left in ZDOTDIR and points zsh at our next
# file. Not exported, so no program gets our folder.
__lab626_ours() {
  'builtin' 'typeset' -g __lab626_had=${+ZDOTDIR} __lab626_value="${ZDOTDIR-}" __lab626_exported=0
  [[ ${(t)ZDOTDIR-} != *export* ]] || __lab626_exported=1
  'builtin' 'unset' ZDOTDIR
  'builtin' 'typeset' -g ZDOTDIR="$__lab626_dir"
}

# /etc/zshrc puts the history beside ZDOTDIR, which was our folder then.
__lab626_history() {
  [[ ${HISTFILE-} != "$__lab626_dir/.zsh_history" ]] || HISTFILE="${ZDOTDIR-$HOME}/.zsh_history"
}

# One mark as the line is about to run, and one with the exit code at the next
# prompt. A Unix pty keeps them in their place between the output.
__lab626_preexec() {
  'builtin' 'typeset' -g __lab626_busy=1
  'builtin' 'printf' '\e]6262;C;%s\a' "$__lab626_nonce" >/dev/tty
}
__lab626_precmd() {
  local code=$?
  if (( __lab626_busy )); then
    'builtin' 'typeset' -g __lab626_busy=0
    'builtin' 'printf' '\e]6262;D;%s;%d\a' "$__lab626_nonce" $code >/dev/tty
  fi
}

# A tab opened on air shows the last folder name only (~ at home). It runs
# after the person's own hooks, so it wins over a theme that sets the prompt.
__lab626_short() {
  PROMPT='%1~ %# '
  RPROMPT=
}

# After the last start file. Appended, so the person's own hooks stay and run.
__lab626_hooks() {
  emulate -L zsh
  typeset -g __lab626_busy=0
  autoload -Uz add-zsh-hook
  if [[ -n $__lab626_nonce ]]; then
    add-zsh-hook preexec __lab626_preexec
    add-zsh-hook precmd __lab626_precmd
  fi
  if [[ ${LABS_ON_AIR-} == 1 ]]; then
    add-zsh-hook precmd __lab626_short
  fi
}

# What the Terminal's own ZDOTDIR was, if it had one.
'builtin' 'typeset' -g __lab626_had=0 __lab626_value='' __lab626_exported=0
if (( ${+__LAB626_ZDOTDIR} )); then
  __lab626_had=1 __lab626_value="$__LAB626_ZDOTDIR" __lab626_exported=1
  'builtin' 'unset' __LAB626_ZDOTDIR
fi
__lab626_theirs
[[ ! -f "${ZDOTDIR-$HOME}/.zshenv" ]] || 'builtin' 'source' "${ZDOTDIR-$HOME}/.zshenv"
[[ ! ( -o interactive || -o login ) ]] || __lab626_ours
