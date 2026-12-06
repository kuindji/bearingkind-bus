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
  # Darwin notification between two workers of the same kind
  "$W" probe notify-listen com.bearingkind.spike.x 3 $X > /tmp/bk-spike-listen.$$ 2>&1 &
  L=$!
  sleep 1
  "$W" probe notify-post com.bearingkind.spike.x $X >/dev/null 2>&1
  wait $L
  grep PROBE /tmp/bk-spike-listen.$$ | sed 's/^PROBE /PROBE cross-worker-/'
  rm -f /tmp/bk-spike-listen.$$
done
kill $LP 2>/dev/null
rm -rf "$STORE"
