# Spike: worker runtime latency and macOS worker sandbox

Throwaway code. Findings are in `docs/spikes/worker-runtime.md`.

Prerequisites: rustup toolchain 1.97 (pinned in `rust-toolchain.toml`) with `wasm32-wasip2`, and wasi-sdk 34 for the QuickJS C sources (`WASI_SDK=<path>`).

```sh
(cd guest-rust && cargo build --release --target wasm32-wasip2)
(cd guest-js && WASI_SDK=... cargo build --release --target wasm32-wasip2)
(cd host && cargo build --release)
W=host/target/release/worker
$W compile guest-rust/target/wasm32-wasip2/release/guest_rust.wasm out/rust.cwasm
$W wizer guest-js/target/wasm32-wasip2/release/guest_js.wasm out/jsrt-wizer.wasm
$W compile out/jsrt-wizer.wasm out/jsrt-wizer.cwasm
$W jscompile out/jsrt-wizer.cwasm fixtures/lupe-mail.js out/lupe-mail.bc
$W bench out/rust.cwasm -n 1000                     # warm
$W cold out/rust.cwasm -n 50                        # cold (fresh process)
./sign.sh && ./run-probes.sh                        # sandbox probes
$W cold out/rust.cwasm --exe out/worker-sandboxed   # cold, sandboxed
```
