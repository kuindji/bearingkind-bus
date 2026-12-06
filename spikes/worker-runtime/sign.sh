#!/bin/sh
# Sign a copy of the worker as the spec's macOS worker: Developer ID, hardened runtime,
# exactly one entitlement (com.apple.security.app-sandbox).
set -e
cd "$(dirname "$0")"
# Default: Apple Development, team 9SX8S58CA8 (the owner's team; no keychain prompts). Override with IDENTITY=...
IDENTITY="${IDENTITY:-DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5}"
mkdir -p out
cp host/target/release/worker out/worker-sandboxed
codesign --force --timestamp=none -o runtime -i com.bearingkind.bus.spike.worker \
  --entitlements host/worker.entitlements -s "$IDENTITY" out/worker-sandboxed
codesign -d --entitlements - out/worker-sandboxed 2>&1 | grep -E "Identifier|flags|app-sandbox|TeamIdentifier|Authority=Developer"
