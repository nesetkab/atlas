#!/bin/sh
set -u
cd "$(dirname "$0")/.."
cargo build -q 2>&1 | grep -E "^(error|warning)" && exit 1
S=$(mktemp -d /tmp/atlas-smoke.XXXXXX)
mkdir -p "$S/data" "$S/home/Downloads" "$S/www"
: > "$S/cmd"
cat > "$S/www/index.html" <<'EOF'
<!doctype html><title>Smoke Page</title><link rel="alternate" type="application/rss+xml" href="/feed.xml"><h1>Smoke</h1><a id="dl" href="/file.bin" download>file</a>
EOF
printf '<rss><channel><item><title>One</title><link>http://localhost:8799/one</link></item></channel></rss>' > "$S/www/feed.xml"
head -c 2048 /dev/urandom > "$S/www/file.bin"
(cd "$S/www" && exec python3 -m http.server 8799 >/dev/null 2>&1) &
HTTP=$!
run() { ATLAS_BACKGROUND=1 ATLAS_DATA_DIR="$S/data" ATLAS_HOME="$S/home" ATLAS_DEV="$S/cmd" ./target/debug/atlas "$@" > "$S/log" 2>&1 & PID=$!; sleep 6; }
c() { python3 -c "import json,sys;open(sys.argv[1],'a').write(json.dumps(json.loads(sys.argv[2]))+'\n')" "$S/cmd" "$1"; sleep "${2:-1.5}"; }
state() { c "{\"dumpState\":\"$S/st.json\"}"; }
check() { if python3 -c "import json,sys;d=json.load(open('$S/st.json'));sys.exit(0 if ($1) else 1)"; then echo "PASS $2"; else echo "FAIL $2"; FAILS=$((FAILS+1)); fi; }
FAILS=0
run http://localhost:8799/
c '{"cmd":"togglePin"}'
c '{"cmd":"newLiveFolder"}' 3
c '{"cmd":"littleArc","arg":"https://example.org"}' 3
c '{"tabEval":"dl.click(); 1","world":"page"}' 3
c "{\"savePage\":\"$S/page.html\",\"format\":2}" 2
state
check "any(n.get('kind')=='tab' for n in d['spaces'][0]['pinned'])" "pin tab"
check "any(n.get('feed') for n in d['spaces'][0]['pinned'] if n.get('kind')=='folder')" "live folder"
[ -s "$S/home/Downloads/file.bin" ] && echo "PASS download" || { echo "FAIL download"; FAILS=$((FAILS+1)); }
grep -q "Smoke" "$S/page.html" 2>/dev/null && echo "PASS save page" || { echo "FAIL save page"; FAILS=$((FAILS+1)); }
c '{"quit":true}' 3
kill $PID 2>/dev/null
: > "$S/cmd"
run
state
check "len(d.get('little',[]))==1 or any(t['url']=='https://example.org/' for t in d['tabs'].values())" "little atlas restored"
check "any(n.get('kind')=='tab' for n in d['spaces'][0]['pinned'])" "pin survives relaunch"
grep -a "panicked\|\[chrome" "$S/log" && { echo "FAIL errors in log"; FAILS=$((FAILS+1)); }
c '{"quit":true}' 3
kill $PID $HTTP 2>/dev/null
wait $HTTP 2>/dev/null
rm -rf "$S"
[ "$FAILS" -eq 0 ] && echo "smoke ok" || { echo "smoke: $FAILS failed"; exit 1; }
