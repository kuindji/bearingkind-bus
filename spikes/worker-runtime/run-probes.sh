#!/bin/sh
# Sandbox acceptance probes (spec §9.2). Runs each probe set unsandboxed (baseline) and in the
# signed, sandboxed worker, with and without dropping the bootstrap port.
cd "$(dirname "$0")"
STORE="$HOME/Library/Application Support/bearingkind-bus-spike"
mkdir -p "$STORE" && chmod 700 "$STORE"
echo "consent-store-fixture" > "$STORE/consent.db"
# Keychain probe disabled ("-"): legacy login-keychain items can trigger owner prompts, and the
# spec's real case (Data Protection keychain, bus access group) needs a provisioning profile (M1).
SVC=-
# Loopback listener; the baseline must connect to it for the sandboxed denial to mean anything.
python3 -c 'import socket,time;s=socket.socket();s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1);s.bind(("127.0.0.1",47899));s.listen(8);time.sleep(120)' &
LP=$!
sleep 0.5
export SPIKE_REAL_HOME="$HOME"
for variant in baseline sandboxed sandboxed-nobootstrap; do
  case $variant in
    baseline) W=host/target/release/worker; X= ;;
    sandboxed) W=out/worker-sandboxed; X= ;;
    sandboxed-nobootstrap) W=out/worker-sandboxed; X=--drop-bootstrap ;;
  esac
  echo "===== $variant"
  "$W" probe all "$STORE/consent.db" $SVC 47899 $X 2>&1
  # Darwin notification between two workers: unique name, readiness handshake, no-post control first
  N="com.bearingkind.spike.$variant.$$"
  "$W" probe notify-listen "$N.control" 2 $X 2>&1 | grep PROBE | sed 's/^PROBE /PROBE control-no-post-/'
  OUT=/tmp/bk-spike-listen.$$
  "$W" probe notify-listen "$N" 5 $X > $OUT 2>&1 &
  L=$!
  for i in 1 2 3 4 5 6 7 8 9 10; do grep -q LISTENING $OUT && break; sleep 0.2; done
  "$W" probe notify-post "$N" $X 2>&1 | grep PROBE | sed 's/^PROBE /PROBE sender-/'
  wait $L
  grep -E "PROBE|SETUP" $OUT | sed 's/^PROBE /PROBE cross-worker-/'
  rm -f $OUT
  # Named pasteboard between two workers: one writes a sentinel, a separate process reads it back
  PB="com.bearingkind.spike.pb.$variant.$$"; SENT="sentinel-$$-$variant"
  "$W" probe pb-write "$PB" "$SENT" $X 2>&1 | grep -E "PROBE|SETUP"
  "$W" probe pb-read "$PB" "$SENT" $X 2>&1 | grep -E "PROBE|SETUP"
done
kill $LP 2>/dev/null
rm -rf "$STORE"
