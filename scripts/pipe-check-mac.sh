#!/usr/bin/env bash
# The proof of the XPC transport across processes (crates/pipe/src/xpc.rs).
# It builds the stand-in program (crates/pipe/examples/pipe_check.rs), makes
# three copies and signs each under an identifier of its own: an Agent, a
# Terminal and an impostor. A requirement then names a program by that
# identifier, as a release names it by its team. The signatures are ad hoc:
# this proves the system's check, not a Developer ID.
#
# The rendezvous must be started by launchd. So this registers two scratch
# jobs with launchd, under labels that hold this run's process id, from plists
# in a temporary folder. Nothing is written under ~/Library/LaunchAgents. Both
# jobs are removed at the end, and the run fails if one is left.
#
# - The strict rendezvous trusts the Agent and the Terminal only.
# - The lax rendezvous trusts the impostor too. It stands for a rendezvous
#   that hands the Agent's endpoint to anybody: the requirement on the direct
#   connection must still refuse.
#
# The last part plays the trick that passes the socket's look at the peer
# (unix.rs): the impostor sends its hello while the Agent is held up, then
# replaces itself with the real Terminal program, and only then does the Agent
# look. It must refuse: the system names the process that sent a message, and
# not the one that has its process id now.
#
# It starts no part of the product, reaches no network and needs no window.
set -euo pipefail

if [ "$#" -ne 0 ]; then
  echo "pipe-check: no arguments." >&2
  exit 2
fi
if [ "$(uname -s)" != "Darwin" ]; then
  echo "pipe-check: macOS only." >&2
  exit 2
fi

cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --quiet -p pipe --example pipe_check
built="${CARGO_TARGET_DIR:-target}/debug/examples/pipe_check"

work="$(mktemp -d /tmp/626-pipecheck.XXXXXX)"
tag="${work#/tmp/626-pipecheck.}"
domain="gui/$(id -u)"
strict="dev.626labs.pipecheck.p$$.strict"
lax="dev.626labs.pipecheck.p$$.lax"
signed="dev.626labs.pipecheck.p$$.signed"
pids=()

finish() {
  local pid
  for pid in ${pids[@]+"${pids[@]}"}; do
    # A process that the trick stopped must run again to end.
    kill -CONT "$pid" 2>/dev/null || true
    kill "$pid" 2>/dev/null || true
  done
  # By hand here, in case the copy that takes a job off is what failed.
  launchctl bootout "$domain/$strict" 2>/dev/null || true
  launchctl bootout "$domain/$lax" 2>/dev/null || true
  launchctl bootout "$domain/$signed" 2>/dev/null || true
  # The fixed start of the name is spelled out, so this reaches no other folder.
  rm -rf "/tmp/626-pipecheck.${tag:?}"
}
trap finish EXIT
trap 'exit 130' INT TERM

id_of() { echo "dev.626labs.pipecheck.$1"; }
for who in agent terminal impostor; do
  cp "$built" "$work/$who"
  codesign --force --sign - --identifier "$(id_of "$who")" "$work/$who" 2>/dev/null
done

agent_is="identifier \"$(id_of agent)\""
terminal_is="identifier \"$(id_of terminal)\""
impostor_is="identifier \"$(id_of impostor)\""

# A job whose program is the Agent's copy as the rendezvous: $1 the label,
# $2 and $3 who may register and who may ask. The copy puts the job on with
# the code that the Agent uses for its own (crates/pipe/src/xpc/job.rs).
job() {
  "$work/agent" job-on "$1" "$work/$1.plist" "$2" "$3"
}
job "$strict" "$agent_is" "$terminal_is"
job "$lax" "$agent_is or $impostor_is" "$terminal_is or $impostor_is"

failed=0
check() {
  # $1 is the line, the rest is the test that must pass.
  local line="$1"
  shift
  if "$@"; then
    echo "pipe-check: ok: $line"
  else
    echo "pipe-check: FAILED: $line"
    failed=1
  fi
}

# Starts a copy in the background with its output in a file. Sets $started.
start() {
  local who="$1" log="$2"
  shift 2
  "$work/$who" "$@" > "$work/$log" 2>&1 &
  started=$!
  pids+=("$started")
}
# Runs a copy to its end. Sets $said (its output) and $code.
run() {
  local who="$1"
  shift
  code=0
  said="$("$work/$who" "$@" 2>&1)" || code=$?
}
# Waits up to 6 s for a line in a file.
wait_line() {
  local i
  for i in $(seq 1 60); do
    grep -qx -- "$2" "$work/$1" 2>/dev/null && return 0
    sleep 0.1
  done
  return 1
}
count() { grep -cx -- "$2" "$work/$1" 2>/dev/null || true; }
stop() {
  kill "$1" 2>/dev/null || true
  wait "$1" 2>/dev/null || true
}

# ---- 1. The strict rendezvous.

start agent agent1.log agent "$strict.register" "$agent_is" "$terminal_is" 60
agent1=$started
check "the Agent leaves its endpoint at the rendezvous" wait_line agent1.log registered

run terminal terminal "$strict.lookup" "$agent_is" "$terminal_is"
check "the Terminal and the Agent exchange a frame each way ($said, exit $code)" \
  test "$code:$said" = "0:ok"
check "the Agent saw one client and its frame" \
  test "$(count agent1.log connected):$(count agent1.log 'seen propose')" = "1:1"

run impostor terminal "$strict.lookup" "$agent_is" "$terminal_is"
check "the rendezvous gives the impostor no endpoint ($said, exit $code)" test "$code" != 0
sleep 0.5
check "the Agent saw no second client" test "$(count agent1.log connected)" = 1

# The rendezvous ends when its program is killed, and launchd starts it again
# at the next message. The Agent must leave its endpoint again by itself.
launchctl kill SIGKILL "$domain/$strict" 2>/dev/null || true
again=1
for _ in $(seq 1 40); do
  run terminal terminal "$strict.lookup" "$agent_is" "$terminal_is"
  if [ "$code:$said" = "0:ok" ]; then
    again=0
    break
  fi
  sleep 0.25
done
check "after the rendezvous was killed, the Agent is found again" test "$again" = 0

stop "$agent1"

start impostor impostor1.log agent "$strict.register" "$agent_is" "$terminal_is" 20
impostor1=$started
check "the rendezvous takes no endpoint from the impostor" wait_line impostor1.log "not registered"
run terminal terminal "$strict.lookup" "$agent_is" "$terminal_is"
check "the Terminal then finds no Agent ($said, exit $code)" test "$code:$said" = "4:no agent"
stop "$impostor1"

# ---- 2. The lax rendezvous: the endpoint reaches anybody.

start agent agent2.log agent "$lax.register" "$agent_is" "$terminal_is" 60
agent2=$started
check "the Agent leaves its endpoint at the lax rendezvous" wait_line agent2.log registered

run impostor terminal "$lax.lookup" "$agent_is" "$terminal_is"
check "the impostor has the endpoint and still gets no welcome ($said, exit $code)" test "$code" != 0
check "the Agent refused it with the word peer" wait_line agent2.log "refused peer"
check "the Agent counted no client" test "$(count agent2.log connected)" = 0

# The trick. The Agent is held up, the impostor sends its hello and becomes
# the real Terminal program, and then the Agent looks.
before="$(count agent2.log 'refused peer')"
kill -STOP "$agent2"
start impostor trick.log trick "$lax.lookup" "$agent_is" "$terminal_is" "$work/terminal"
trick=$started
check "the impostor sent its hello" wait_line trick.log "trick: the hello is sent, now the real program"
now=""
for _ in $(seq 1 40); do
  now="$(ps -p "$trick" -o comm= 2>/dev/null || true)"
  [ "$now" = "$work/terminal" ] && break
  sleep 0.1
done
check "the same process is now the real Terminal program" test "$now" = "$work/terminal"
kill -CONT "$agent2"
refused=1
for _ in $(seq 1 60); do
  if [ "$(count agent2.log 'refused peer')" -gt "$before" ]; then
    refused=0
    break
  fi
  sleep 0.1
done
check "the Agent refused the hello that the impostor sent before the change" test "$refused" = 0
check "the Agent still counted no client" test "$(count agent2.log connected)" = 0

run terminal terminal "$lax.lookup" "$agent_is" "$terminal_is"
check "the real Terminal still gets through ($said, exit $code)" test "$code:$said" = "0:ok"
stop "$trick"
stop "$agent2"

# A false Agent at the lax rendezvous: the Terminal must refuse it.
start impostor impostor2.log agent "$lax.register" "$agent_is" "$terminal_is" 20
impostor2=$started
check "the lax rendezvous takes the impostor's endpoint" wait_line impostor2.log registered
run terminal terminal "$lax.lookup" "$agent_is" "$terminal_is"
check "the Terminal refuses the impostor's listener with the word peer ($said, exit $code)" \
  test "$code:$said" = "3:refused peer"
stop "$impostor2"

# ---- 3. No rendezvous at all, and the rule of a signed build.

# A Terminal with no Agent: no job holds the name. It finds no Agent, and
# launchd has nothing to start.
run terminal terminal "$strict.none.lookup" "$agent_is" "$terminal_is"
check "with no rendezvous the Terminal finds no Agent ($said, exit $code)" \
  test "$code:$said" = "4:no agent"

# What a signed build asks of a program: a Developer ID certificate of one
# team, and the identifier. The team here is made up. These programs are
# signed ad hoc, so they must fail it: this is the half of the rule that can
# be proved with no certificate.
agent_signed="$("$work/agent" developer-id ABCDE12345 "$(id_of agent)")"
terminal_signed="$("$work/agent" developer-id ABCDE12345 "$(id_of terminal)")"
check "the rule of a signed build names the team and the identifier" \
  grep -q "identifier \"$(id_of agent)\" and .*subject.OU. = \"ABCDE12345\"" <<<"$agent_signed"
job "$signed" "$agent_signed" "$terminal_signed"
start agent agent4.log agent "$signed.register" "$agent_signed" "$terminal_signed" 20
agent4=$started
check "that rule takes no endpoint from a program with no certificate" wait_line agent4.log "not registered"
run terminal terminal "$signed.lookup" "$agent_signed" "$terminal_signed"
check "and gives none to one ($said, exit $code)" test "$code" != 0
stop "$agent4"

# ---- 4. The job is put on again over itself, and nothing is left.

# What an Agent does at each start: the old job goes and the new one is on.
job "$strict" "$agent_is" "$terminal_is"
check "a job that was on is put on again" "$work/agent" job-is-on "$strict" "$work/$strict.plist"
check "its plist is the user's alone (mode $(stat -f %Lp "$work/$strict.plist"))" \
  test "$(stat -f %Lp "$work/$strict.plist")" = 600
start agent agent3.log agent "$strict.register" "$agent_is" "$terminal_is" 20
agent3=$started
check "an Agent leaves its endpoint at the new job" wait_line agent3.log registered
stop "$agent3"

"$work/agent" job-off "$strict" "$work/$strict.plist" || true
"$work/agent" job-off "$lax" "$work/$lax.plist" || true
"$work/agent" job-off "$signed" "$work/$signed.plist" || true
check "the plists are gone with their jobs" \
  test "$(ls "$work" | grep -c '\.plist')" = 0
left=true
for label in "$strict" "$lax" "$signed"; do
  for _ in $(seq 1 30); do
    launchctl print "$domain/$label" >/dev/null 2>&1 || continue 2
    sleep 0.1
  done
  left=false
done
check "no scratch job is left with launchd" "$left"
exit "$failed"
