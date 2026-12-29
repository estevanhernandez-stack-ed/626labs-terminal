# Tells Terminal 626 when a command starts and how it ended, in a
# bash tab opened for a recipe whose result goes back. It is the --init-file
# of that shell; shell_report/unix.rs fills in the nonce. The approved command
# is still typed into the shell exactly as approved. It must run in the bash
# 3.2 of macOS. A plain tab opened on air uses it too, with an empty nonce:
# no marks, the short prompt only.

# The nonce stays in this shell: not exported, and the file that holds it is
# gone before any start file of the person runs.
__lab626_nonce='@NONCE@'
export -n __lab626_nonce
readonly __lab626_nonce
/bin/rm -f -- "${BASH_SOURCE[0]}"

# --init-file cannot go with -l, so this does what a login shell does.
[ ! -r /etc/profile ] || . /etc/profile
if [ -r "$HOME/.bash_profile" ]; then . "$HOME/.bash_profile"
elif [ -r "$HOME/.bash_login" ]; then . "$HOME/.bash_login"
elif [ -r "$HOME/.profile" ]; then . "$HOME/.profile"
fi

# The DEBUG trap: the first command after a prompt leaves the start mark. The
# other commands of that line and of PROMPT_COMMAND leave none. It writes to
# the terminal itself, because the command's redirections are in force.
__lab626_debug() {
  [ -n "${__lab626_armed-}" ] || return 0
  [ -z "${COMP_LINE-}" ] || return 0
  case $BASH_COMMAND in __lab626_*) return 0 ;; esac
  __lab626_armed=
  __lab626_busy=1
  builtin printf '\033]6262;C;%s\007' "$__lab626_nonce" >/dev/tty
  return 0
}
# First in PROMPT_COMMAND: it takes $? before anything can change it, and
# hands it on to the person's own.
__lab626_prompt() {
  local code=$?
  __lab626_armed=
  if [ -n "${__lab626_busy-}" ]; then
    __lab626_busy=
    builtin printf '\033]6262;D;%s;%d\007' "$__lab626_nonce" "$code" >/dev/tty
  fi
  return $code
}
# Last in PROMPT_COMMAND: the next command is a typed one.
__lab626_arm() {
  local code=$?
  __lab626_armed=1
  return $code
}

__lab626_nl=$'\n'
if [ -n "$__lab626_nonce" ]; then
  PROMPT_COMMAND="__lab626_prompt$__lab626_nl${PROMPT_COMMAND:+$PROMPT_COMMAND$__lab626_nl}__lab626_arm"
  # A DEBUG trap of the person runs first, as before. trap -p writes it as
  # `trap -- '<command>' DEBUG`.
  __lab626_was=$(trap -p DEBUG)
  if [ -n "$__lab626_was" ]; then
    eval "__lab626_was=($__lab626_was)"
    __lab626_was="${__lab626_was[2]}$__lab626_nl"
  fi
  trap "${__lab626_was}__lab626_debug" DEBUG
  unset __lab626_was
fi
# A tab opened on air shows the last folder name only (~ at home). It comes
# after everything else in PROMPT_COMMAND, so it wins over a part of the
# person's that sets PS1. bash 5.1 can hold PROMPT_COMMAND as an array.
__lab626_short() {
  local code=$?
  PS1='\W \$ '
  return $code
}
if [ "${LABS_ON_AIR-}" = 1 ]; then
  case $(declare -p PROMPT_COMMAND 2>/dev/null) in
    'declare -a'*) PROMPT_COMMAND+=(__lab626_short) ;;
    *) PROMPT_COMMAND="${PROMPT_COMMAND:+$PROMPT_COMMAND$__lab626_nl}__lab626_short" ;;
  esac
fi
unset __lab626_nl
