#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)

TABS=1
SETTLE=10
BUILD=1
KEEP=0
HIBERNATE=0
URLS=(https://example.com https://example.org https://example.net https://www.iana.org/help/example-domains https://info.cern.ch https://www.rfc-editor.org https://lite.cnn.com https://text.npr.org https://news.ycombinator.com https://danluu.com)

while [ $# -gt 0 ]; do
  case "$1" in
    -n|--tabs) TABS="$2"; shift ;;
    -s|--settle) SETTLE="$2"; shift ;;
    --no-build) BUILD=0 ;;
    --keep) KEEP=1 ;;
    --hibernate) HIBERNATE=1 ;;
    -h|--help)
      echo "usage: scripts/bench.sh [-n tabs] [-s settle_seconds] [--no-build] [--keep] [--hibernate]"
      exit 0 ;;
    *) echo "unknown arg $1"; exit 1 ;;
  esac
  shift
done

if [ "$BUILD" = 1 ]; then
  cargo build --release --quiet
fi
mkdir -p target
[ target/bench-resp -nt scripts/resp.c ] || clang -O2 -o target/bench-resp scripts/resp.c

WORK=${BENCH_DIR:-/tmp/atlas-bench-$$}
rm -rf "$WORK"
mkdir -p "$WORK/data" target/bench-rules
ln -s "$ROOT/target/bench-rules" "$WORK/data/ContentRules"
echo "{}" > "$WORK/data/session.json"
DEV="$WORK/dev"
LOG="$WORK/log"
: > "$DEV"

now_ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time*1000'; }

START=$(now_ms)
ATLAS_BACKGROUND=1 ATLAS_BENCH=1 ATLAS_DATA_DIR="$WORK/data" ATLAS_DEV="$DEV" target/bench-resp exec "$ROOT/target/release/atlas" "${URLS[0]}" > "$LOG" 2>&1 &
PID=$!

cleanup() {
  if [ "$KEEP" = 0 ]; then
    kill "$PID" 2>/dev/null || true
    wait "$PID" 2>/dev/null || true
    rm -rf "$WORK"
  else
    echo "left running: pid $PID, data $WORK"
  fi
}
trap cleanup EXIT

for _ in $(seq 1 100); do
  grep -q "^bench tab-finished" "$LOG" 2>/dev/null && break
  sleep 0.1
done

i=1
while [ "$i" -lt "$TABS" ]; do
  url=${URLS[$((i % ${#URLS[@]}))]}
  echo "{\"open\":\"$url\"}" >> "$DEV"
  i=$((i + 1))
  sleep 1.2
done

sleep "$SETTLE"

echo "startup (ms since launch)"
while read -r tag name ts; do
  [ "$tag" = bench ] || continue
  printf "  %-16s %5d\n" "$name" $((ts - START))
done < <(grep "^bench " "$LOG" | awk '!seen[$2]++')

mb() {
  footprint -p "$1" -f bytes --noCategories 2>/dev/null | awk '/phys_footprint:/ {printf "%.1f", $2/1048576; exit}'
}

measure() {
  rm -f "$WORK/pids"
  echo "{\"pids\":\"$WORK/pids\"}" >> "$DEV"
  for _ in $(seq 1 30); do
    [ -s "$WORK/pids" ] && break
    sleep 0.1
  done
  KIDS=()
  for p in $(pgrep -f com.apple.WebKit || true); do
    read -r _ resp < <(target/bench-resp "$p")
    [ "$resp" = "$PID" ] && KIDS+=("$p")
  done
  echo
  echo "$1, phys_footprint MB"
  TOTAL=0
  row "$PID" atlas
  for p in "${KIDS[@]+"${KIDS[@]}"}"; do
    name=$(ps -o comm= -p "$p" | sed 's#.*/##; s#com.apple.WebKit.##')
    role=$(awk -v p="$p" '$1 == p {printf "%s%s", sep, $2; sep=","}' "$WORK/pids" 2>/dev/null)
    [ "$name" = WebContent ] && name="WebContent ${role:-spare}"
    row "$p" "$name"
  done
  printf "  %-40s %7s\n" "total" "$TOTAL"
  awk '$1 == "#" {printf "  ui sync %-8s %5d messages %8d bytes\n", $2, $3, $4}' "$WORK/pids"
}

row() {
  local m
  m=$(mb "$1")
  m=${m:-0}
  printf "  %-40s %7s\n" "$2 ($1)" "$m"
  TOTAL=$(echo "$TOTAL + $m" | bc)
}

measure "memory with $TABS tab(s)"

PIDS="$PID${KIDS[*]+ ${KIDS[*]}}"
echo
echo "idle cpu % (3s sample)"
CPU=$(top -l 2 -s 3 -stats pid,cpu $(for p in $PIDS; do printf -- '-pid %s ' "$p"; done) | awk '/^PID/ {n++; next} n==2 && NF==2 {s += $2} END {printf "%.1f", s}')
echo "  all processes  $CPU"

if [ "$HIBERNATE" = 1 ]; then
  echo '{"cmd":"hibernateBackground"}' >> "$DEV"
  sleep 5
  measure "after hibernating background tabs"
fi

if grep -q "^\[chrome" "$LOG"; then
  echo
  echo "chrome errors"
  grep "^\[chrome" "$LOG" | head -10
fi
