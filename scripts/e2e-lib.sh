# The harness shared by the e2e scripts, which source it (test tooling, not shipped). A script sets
# ROOT, DPY, BIN and, for a release build, BUILD_FLAGS first; it may then change the typing and
# polling settings, and defines `fail` and `step` itself.
W=1440
H=900
TYPE_DELAY=8
POLLS_PER_SECOND=4
POLL_INTERVAL=0.25
for tool in Xvfb xdotool import git bwrap python3; do
  command -v "$tool" >/dev/null || { echo "${0##*/}: $tool is required" >&2; exit 2; }
done
[ -x "$BIN/laded" ] && [ -x "$BIN/lade-desktop" ] || {
  echo "${0##*/}: build first: ./scripts/cargo build ${BUILD_FLAGS:-}--workspace --locked" >&2
  exit 2
}
T=$(mktemp -d /tmp/le2e.XXXXXX)
STATE=$T/state
RUN=$T/run
REPO=$T/repo
pids=""
cleanup() {
  : >"$T/stop" 2>/dev/null || true
  for pid in $pids; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  [ "${E2E_KEEP:-0}" = 1 ] || rm -rf "$T"
}
trap cleanup EXIT INT TERM

export DISPLAY=$DPY
x() { xdotool "$@"; }
click() { x mousemove "$1" "$2" click 1; sleep "${3:-1}"; }
key() { x key "$@"; sleep 1; }
typ() { x type --delay "$TYPE_DELAY" "$1"; }
park() { x mousemove 700 880; sleep 0.5; }
scroll_inspector() {
  x mousemove 1280 600
  n=$1; b=5
  [ "$n" -lt 0 ] && { n=$((0 - n)); b=4; }
  i=0; while [ $i -lt "$n" ]; do x click $b; i=$((i + 1)); done; sleep 1
}
find_on_screen() { import -window root -depth 8 ppm:- | python3 -I "$ROOT/scripts/e2e-find-button.py" "$@"; }
find_button() {
  case $1 in
    primary) find_on_screen primary 1148 1383 100 900 ;;
    history) find_on_screen text red 1124 1411 100 900 ;;
    *) find_on_screen edge "$1" 1124 1411 100 900 ;;
  esac
}
start_button() { find_on_screen box 270 1100 150 750; }
click_start() {
  key ctrl+2
  tries=0
  until XY=$(start_button); do
    tries=$((tries + 1)); [ $tries -le 40 ] || fail "no Start agent button"; sleep 0.5
  done
  click ${XY% *} ${XY#* } 1
}
click_inspector() {
  scroll_inspector -20
  tries=0
  while ! y=$(find_button "$2"); do
    tries=$((tries + 1))
    [ $tries -le 16 ] || fail "no enabled button for $1"
    scroll_inspector 2
  done
  click 1280 "$y" 1
}
wait_for() {
  limit=$1; what=$2; shift 2
  n=0
  while ! "$@" >/dev/null 2>&1; do
    n=$((n + 1))
    [ $n -le $((limit * POLLS_PER_SECOND)) ] || fail "timed out waiting for $what"
    sleep "$POLL_INTERVAL"
  done
}
wt() { for d in "$STATE"/worktrees/*; do [ -d "$d" ] && echo "$d" && return 0; done; return 1; }
gone() { ! kill -0 "$1" 2>/dev/null; }
session_ready() { ls "$STATE"/sessions/*/agent >/dev/null 2>&1; }

make_repo() {
  mkdir -p "$REPO" && mkdir -m 700 "$RUN"
  git -C "$REPO" init -q -b main
  git -C "$REPO" config user.email dev@example.com
  git -C "$REPO" config user.name Developer
}
start_xvfb() {
  Xvfb "$DPY" -screen 0 "$1x24" -nolisten tcp >"$T/xvfb.log" 2>&1 &
  pids="$pids $!"
  sleep 1
}
place_window() {
  wait_for 20 "LADE window" xdotool search --onlyvisible --name '^LADE$'
  WID=$(xdotool search --onlyvisible --name '^LADE$' | head -1)
  x windowmove "$WID" 0 0 windowsize "$WID" $W $H
  sleep 2
  click 700 60 0.5
}
