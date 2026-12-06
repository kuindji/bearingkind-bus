# 01. JSON profile, hashes and shared vectors

**Goal:** the workspace exists and builds, and `bkbus-json` enforces the Appendix B JSON profile. It parses strictly, serializes canonically (RFC 8785), hashes, and encodes. Shared vectors pin the behaviour so the TypeScript SDK (section 11) can run the same cases.

**Crates:** workspace root, `.cargo/config.toml`, `xtask` (skeleton), `crates/bkbus-json`.

**Spec:** Appendix B "JSON profile" and "Encodings"; §6.5 (hashes over RFC 8785); §9.5 (bundle hash uses JCS); §14.2 (node ID uses base32, implemented in 07, not here).

**Prerequisites:** read `00-architecture.md`. Note the section's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints (from the spec, verbatim values)

- Every JSON text the bus accepts MUST be I-JSON (RFC 7493): no duplicate member names, no lone surrogates or other invalid Unicode (RFC 7493 §2.1 also forbids **noncharacters**: U+FDD0–U+FDEF and every code point ending in FFFE or FFFF, in member names and string values, whether written literally or escaped), every number finite binary64, and every integer-valued number in [−(2^53 − 1), 2^53 − 1] "however it is written (so `1e20` is rejected like `100000000000000000000`)".
- The rules apply to the tokens as parsed exactly. The standard parsers of Swift and JavaScript "drop duplicate names and round large integers silently", so the scanner is our own.
- Binary values travel as unpadded base64url in URLs and as standard padded base64 in JSON.
- A value that breaks the profile is rejected before schema validation or storage (`invalid-payload`).

## Review focus

1. **A number that is integer-valued only after exponent arithmetic** (`9.007199254740992e15`, `1e20`, `100e-2` is 1). These must be judged by value, not by spelling. Test: `profile.json` cases `int-exp-*`.
2. **Duplicate keys that differ only in their escapes** (the text `{"a":1,"\u0061":2}`, with a literal backslash escape). This is a duplicate. Test: case `dup-escaped`.
3. **Surrogate pairs written as two escapes, versus a lone high or low escape.** Pairs are accepted; lone ones are rejected. Test: cases `surrogate-pair-escaped` and `lone-high`/`lone-low`.
3a. **Noncharacters** (U+FDD0, U+FFFE, U+1FFFF), literal or escaped, in keys and values are rejected. Test: cases `nonchar-*` in both vector files.
4. **Deep nesting from untrusted input must not overflow the stack.** The parser rejects anything deeper than `MAX_DEPTH = 128`. (The validator enforces the payload limit of 32 separately, §6.4.) Test: case `depth-129`.
5. **Key sort by UTF-16 code units, not code points**, in `canonical`. Test: `jcs.json` case `sort-utf16`.

---

### Task 1: Workspace bootstrap

**Files:**
- Create: `Cargo.toml` (workspace: `resolver = "3"`, `members = ["crates/*", "xtask"]`, `exclude = ["crates/bkbus-jsrt"]`; `[workspace.package] edition = "2024", rust-version = "1.97"`; `[workspace.dependencies]` pinning `serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`, `thiserror = "2"`, `sha2 = "0.10"`, `base64 = "0.22"`, `ulid = "3"`, `ryu-js = "1"`, `hex = "0.4"`)
- Create: `rust-toolchain.toml` (`channel = "1.97"`, `targets = ["wasm32-wasip1", "wasm32-wasip2"]` (wasip1 for `bkbus-jsrt`, unit 05b; wasip2 for the fixture components), `components = ["rustfmt", "clippy"]`)
- Modify: `.gitignore` (add `/target/`, `/.tools/`)
- Create: `.cargo/config.toml` with `[alias] xtask = "run --package xtask --"`, so `cargo xtask <cmd>` works from any directory of the workspace.
- Create: `xtask/Cargo.toml`, `xtask/src/main.rs` (subcommand dispatch on `std::env::args().nth(1)`; for now only `help`, which lists the subcommands and exits 0, and an unknown subcommand exits 2. Task 4 adds `vectors`; later units add `fixtures`, `jsrt`, `sign` and `fixture-daemon`.)
- Create: `crates/bkbus-json/Cargo.toml`, `crates/bkbus-json/src/lib.rs` with **no** module declarations yet. Each later task declares its module (`mod parse;`, `mod canon;`, `mod hash;`, `pub mod b64;`) in the same commit that creates its file, so every commit builds.

`docs/plans/m1-core-slice/handoff.md` already exists (seeded by the plan sessions); this section updates it in its last commit.

- [ ] **Step 1: Verify the empty workspace builds and the alias works**

Run: `cargo build --workspace && cargo clippy --workspace -- -D warnings && cargo xtask help`
Expected: success, no warnings, the help text.

- [ ] **Step 2: Commit** — `01: workspace bootstrap`

### Task 2: Strict parser and profile vectors

**Files:**
- Create: `conformance/vectors/json/profile.json`, `conformance/vectors/json/README.md`
- Create: `crates/bkbus-json/src/parse.rs`
- Test: `crates/bkbus-json/tests/profile_vectors.rs`

**Interfaces:**
- Produces: `parse(text: &str) -> Result<Value, JsonError>`, `parse_bytes(bytes: &[u8]) -> Result<Value, JsonError>`, `check_value(v: &Value) -> Result<(), JsonError>`, `pub const MAX_DEPTH: usize = 128`, and `#[derive(thiserror::Error, Debug)] pub struct JsonError { pub kind: JsonErrorKind, pub path: String }`, where `path` is the RFC 6901 pointer of the value being parsed when the error occurred (`""` at the root and for `InvalidUtf8`/`Base64`; unit 08a puts it in JSON-RPC error data), and `pub enum JsonErrorKind { Syntax { offset: usize, msg: &'static str }, DuplicateKey { key: String }, LoneSurrogate { offset: usize }, Noncharacter { offset: usize }, InvalidUtf8, NumberRange { offset: usize }, TooDeep, Base64 }`. Test `error_path`: `{"a":[1,{"b":1,"b":2}]}` → `DuplicateKey` with `path == "/a/1/b"`.

**Vector file format** (normative, defined in 00 and shared with the TS SDK; the file itself is valid I-JSON):

```json
{ "version": 1,
  "cases": [ { "name": "dup-plain",   "text": "{\"a\":1,\"a\":2}", "accept": false },
             { "name": "dup-escaped", "text": "{\"a\":1,\"\\u0061\":2}", "accept": false },
             { "name": "int-max",     "text": "9007199254740991", "accept": true, "canonical": "9007199254740991" } ] }
```

`text` is the JSON text under test, embedded as a JSON string. **The table below shows the text under test, not the file's encoding of it.** Wherever the text contains a backslash escape (`\u0061`, `\ud83d\ude00`, `\udc00`), the vector file doubles the backslash, so the parser under test sees the escape sequence and exercises its escape branch; a literal character in its place would test nothing. `canonical`, present only when `accept` is true, is the RFC 8785 output. Byte-level cases live in `profile-bytes.json` (same shape, `"hex": "<lowercase hex of the raw bytes>"` in place of `text`); they are part of the frozen contract and the TS SDK runs them through its byte entry point.

Cases (minimum set; names are normative for both test suites; every row is a literal case in the file, including the depth cases, which are long but generated once and committed):

| name | text | accept | canonical |
|---|---|---|---|
| `dup-plain` | `{"a":1,"a":2}` | no | |
| `dup-escaped` | `{"a":1,"\u0061":2}` (escape in the text) | no | |
| `dup-nested-ok` | `{"a":{"a":1}}` | yes | `{"a":{"a":1}}` |
| `lone-high` | `"\ud800"` | no | |
| `lone-low` | `"\udc00x"` | no | |
| `nonchar-escaped-fdd0` | `"\ufdd0"` | no | |
| `nonchar-escaped-fffe` | `"\ufffe"` | no | |
| `nonchar-escaped-plane1` | `"\ud83f\udfff"` (U+1FFFF as a pair) | no | |
| `nonchar-escaped-key` | `{"\ufdd0":1}` | no | |
| `near-nonchar-ok` | `"\ufdcf\ufdf0\ufffd"` | yes | `"\ufdcf\ufdf0\ufffd"` written literally |
| `surrogate-pair-escaped` | `"\ud83d\ude00"` (escapes in the text) | yes | `"😀"` (literal) |
| `lone-high-then-char` | `"\ud800a"` | no | |
| `escaped-key-canonical` | `{"\u0062":1,"a":2}` | yes | `{"a":2,"b":1}` |
| `int-max` | `9007199254740991` | yes | `9007199254740991` |
| `int-min` | `-9007199254740991` | yes | `-9007199254740991` |
| `int-over` | `9007199254740992` | no | |
| `int-exp-1e20` | `1e20` | no | |
| `int-exp-long` | `100000000000000000000` | no | |
| `int-exp-fraction-spelling` | `9.007199254740992e15` | no | |
| `int-exp-small` | `100e-2` | yes | `1` |
| `float-ok` | `1.5` | yes | `1.5` |
| `neg-zero` | `-0` | yes | `0` |
| `neg-zero-float` | `-0.0` | yes | `0` |
| `exp-upper` | `1E2` | yes | `100` |
| `tiny` | `5e-324` | yes | `5e-324` |
| `overflow` | `1e400` | no | |
| `huge-float-integer` | `1.7976931348623157e308` | no | |
| `leading-zero` | `01` | no | |
| `trailing-comma` | `[1,]` | no | |
| `trailing-text` | `{} x` | no | |
| `bom` | U+FEFF then `{}` (the file writes `\ufeff{}`) | no | |
| `depth-128` | 128 `[` then 128 `]` | yes | (same) |
| `depth-129` | 129 `[` then 129 `]` | no | |
| `depth-129-object` | 128 nested arrays around `{"a":1}` | no | |
| `whitespace` | ` {"a" : [ 1 , 2 ] } ` | yes | `{"a":[1,2]}` |

`profile-bytes.json`: `bad-utf8-overlong` (`22c0af22`), `bad-utf8-surrogate` (`22eda08022`, UTF-8-encoded U+D800), `bad-utf8-truncated` (`22e28222`), `bad-utf8-lone-continuation` (`228022`), `bom-bytes` (`efbbbf7b7d`), `nonchar-literal-fdd0` (`22efb79022`), `nonchar-literal-plane1` (`22f09fbfbf22`, U+1FFFF), `nonchar-literal-key` (`7b22efb790223a317d`), all rejected. Literal noncharacters live only here: a literal one in `profile.json` would make the vector file itself invalid I-JSON; `utf8-two-byte-ok` (`22c3a922`, accepted, canonical `"é"`).

- [ ] **Step 0: Amendment 0005 (JSON nesting limit).** Appendix B has no nesting limit for JSON text in general (§6.4's 32 levels apply only to schema validation), yet a KV value or protocol message deeper than 128 levels would then be legal and the parser would refuse it. Write `docs/amendments/0005-json-nesting-limit.md` per `docs/amendments/README.md`: Appendix B's JSON profile gains "every JSON text the bus accepts is nested at most 128 levels (arrays and objects); deeper text is rejected like any other profile violation (`invalid-payload` inside participant data, invalid params in protocol fields)". Edit Appendix B and the spec status line. It is reviewed with the unit (Sol review below). Spec-gap row #63.
- [ ] **Step 1: Write the failing test** — `profile_vectors.rs` loads both files with `std::fs` (path from `env!("CARGO_MANIFEST_DIR")/../../conformance/vectors/json/`). It checks **acceptance only**: for each case, `parse(text).is_ok() == accept` (`parse_bytes(hex::decode(hex))` for byte cases), and for the rejected escape cases the expected `JsonErrorKind` (`DuplicateKey` for `dup-escaped`, `LoneSurrogate` for `lone-*`, `Noncharacter` for `nonchar-*`, `TooDeep` for `depth-129*`), and a `check_value_rejects_noncharacter` test on a `Value` built in memory. It never calls `canonical`, which Task 3 adds. A second test, `depth_cases_match_max_depth`, checks that the committed `depth-128`/`depth-129` texts have exactly `MAX_DEPTH` and `MAX_DEPTH + 1` levels. A third, `vector_files_are_profile_valid`, parses each vector file itself with `parse`. A fourth, `escape_cases_contain_escapes`, asserts that the texts of `dup-escaped`, `surrogate-pair-escaped`, `lone-high`, `lone-low` and `escaped-key-canonical` contain a backslash, so nobody "simplifies" them into literals.
- [ ] **Step 2: Run** `cargo test -p bkbus-json --test profile_vectors`. Expected: compile failure (no `parse`).
- [ ] **Step 3: Implement** a recursive-descent scanner in `parse.rs` over `&[u8]` (after UTF-8 validation in `parse_bytes`; `parse` takes `&str`, so it is already UTF-8). It tracks depth (error `TooDeep` above `MAX_DEPTH`) and keeps a per-object `HashSet<String>` of *decoded* keys. String escapes: `\uD800–\uDBFF` must be followed by `\uDC00–\uDFFF`, else `LoneSurrogate`. Every decoded code point of a key or string (literal or escaped) is checked: `(0xFDD0..=0xFDEF).contains(&c) || (c & 0xFFFE) == 0xFFFE` → `Noncharacter`. `check_value` applies the same check to every key and string of a `Value`. Numbers: validate the RFC 8259 grammar on the exact token, convert with `str::parse::<f64>`, reject non-finite (`NumberRange`), and reject `v.fract() == 0.0 && v.abs() > 9007199254740991.0`. Integer-valued numbers become `Value::Number(i64)`, others `Number::from_f64`, and `-0` becomes integer `0`. `check_value` walks a `Value` and applies the number rule (strings in a `Value` are already valid UTF-8).
- [ ] **Step 4: Run** the test. Expected: PASS.
- [ ] **Step 5: Commit** — `01: strict I-JSON parser and profile vectors`

### Task 3: RFC 8785 canonical serialization

**Files:**
- Create: `crates/bkbus-json/src/canon.rs`, `conformance/vectors/json/jcs.json`
- Test: `crates/bkbus-json/tests/jcs_vectors.rs` (canonical assertions for `jcs.json` **and** for the `canonical` fields of `profile.json` and `profile-bytes.json`)

**Interfaces:**
- Produces: `canonical(v: &Value) -> String`, `serialized_len(v: &Value) -> usize` (`canonical(v).len()`).

`jcs.json` has the same shape as `profile.json`, and every case has `accept: true` and `canonical`. Cases:
- **Numbers** (RFC 8785 Appendix B values that are within the profile): `0.1`→`0.1`, `1e-7`→`1e-7`, `0.000001`→`0.000001`, `333333333.33333329`→`333333333.3333333`, `4.50`→`4.5`, `2e-3`→`0.002`, `123.456e-2`→`1.23456`, `-1.5e-10`→`-1.5e-10`, `9007199254740991`→`9007199254740991`.
- **Strings** (escapes in the text under test, doubled in the file as in Task 2): `"\u0000\u001F"`→`"\u0000\u001f"` (lowercase hex escapes for controls, from an uppercase input), `"\u20ac\/"`→`"€/"` (escaped non-ASCII and escaped solidus come out literal), `"\b\f\n\r\t"` kept as short escapes, `"€/"`→`"€/"` (no escaping of `/` or of non-ASCII), `"\"\\"` escaped.
- **`sort-utf16`** (the RFC 8785 §3.2.3 example): text `{"€":1,"\r":2,"דּ":3,"1":4,"😀":5,"\u0080":6,"ö":7}`. The canonical form orders the keys `"\r"` (escaped), `"1"`, U+0080 (written literally, since only U+0000–U+001F are escaped), `"ö"`, `"€"`, `"😀"`, U+FB33 (literal), with their values: `{"\r":2,"1":4,"<U+0080>":6,"ö":7,"€":1,"😀":5,"<U+FB33>":3}`. Keys are sorted by UTF-16 code units, so U+1F600 (high surrogate D83D) precedes U+FB33. In the vector file, write the expected string with the literal characters, not placeholders.
- **`sort-nested`:** `{"b":[{"d":1,"c":2}],"a":null}` → `{"a":null,"b":[{"c":2,"d":1}]}`.
- **Literals:** `true`, `false`, `null` and `[]`/`{}` unchanged.

- [ ] **Step 1: Write the failing test.** It runs every `jcs.json` case, and every accepted `profile.json`/`profile-bytes.json` case that has `canonical`, through `canonical(&parse(text)?)` and compares. It also has `round_trip_is_stable`: for every accepted case in the three files, `parse(&canonical(&parse(t)?))? == parse(t)?`, and `canonical` of that equals `canonical` of the original.
- [ ] **Step 2: Run** `cargo test -p bkbus-json`. Expected: FAIL.
- [ ] **Step 3: Implement** `canonical` in `canon.rs`. Numbers: an integer `Number` prints as decimal `i64`; an `f64` prints with `ryu_js::Buffer::format_finite` (ECMAScript `Number.prototype.toString`), and `-0.0` prints as `0`. Strings: escape `"`, `\\`, `\b \f \n \r \t`, other U+0000–U+001F as `\u00xx` with lowercase hex, everything else literal. Objects: sort entries by `key.encode_utf16()` compared lexicographically.
- [ ] **Step 4: Run** `cargo test -p bkbus-json`. Expected: PASS.
- [ ] **Step 5: Commit** — `01: RFC 8785 canonical serialization`

### Task 4: Hash, encodings, ULID

**Files:**
- Create: `crates/bkbus-json/src/hash.rs`, `crates/bkbus-json/src/b64.rs`
- Test: `crates/bkbus-json/tests/hash_b64.rs`

**Interfaces:**
- Produces, verbatim from 00: `pub struct Hash(pub [u8; 32])` (`Display`/`FromStr` lowercase hex, `Serialize`/`Deserialize` as a hex string, plus `Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug`); `sha256(bytes: &[u8]) -> Hash`; `canonical_hash(v: &Value) -> Hash`; `b64::{std_encode, std_decode, url_encode, url_decode}`; `new_ulid() -> String`. Also `impl Hash { pub fn as_bytes(&self) -> &[u8; 32] }`.

- [ ] **Step 1: Write the failing tests:**
  - `sha256_abc`: `sha256(b"abc").to_string() == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"`.
  - `canonical_hash_ignores_key_order`: `canonical_hash(&parse(r#"{"b":1,"a":2}"#)?) == canonical_hash(&parse(r#"{"a":2,"b":1}"#)?)`.
  - `hash_hex_round_trip`: `Hash::from_str(&h.to_string())? == h`; also check that uppercase hex is rejected and that serde serializes to `"<hex>"`.
  - `b64_url_unpadded`: `url_encode(&[0xfb, 0xff]) == "-_8"`, and `url_decode("-_8=")` is an error (padding not allowed).
  - `b64_std_padded`: `std_encode(&[0xfb, 0xff]) == "+/8="`, `std_decode("+/8")` is an error, `std_decode("+/8=")` gives `[0xfb, 0xff]`.
  - `ulid_shape`: 26 characters, all in Crockford base32 (`[0-9A-HJKMNP-TV-Z]`), and two successive calls differ.
- [ ] **Step 2: Run** `cargo test -p bkbus-json --test hash_b64`. Expected: FAIL.
- [ ] **Step 3: Implement** with `sha2`, `hex`, `base64` (`STANDARD` and `URL_SAFE_NO_PAD` engines; the decoders reject non-canonical padding), and `ulid::Ulid::new().to_string()`.
- [ ] **Step 4: Run** `cargo test -p bkbus-json`. Expected: PASS, with clippy clean.
- [ ] **Step 5: Add `cargo xtask vectors`**, which parses every file under `conformance/vectors/**/*.json` with `bkbus_json::parse` and exits non-zero on failure (a guard against hand-edited vector files). Run it: exit 0.
- [ ] **Step 6: Update `handoff.md`** (section 01 done, commit range, anything 02 and 11 must know) and commit — `01: hashes, base64 encodings, ULID; xtask vectors`

---

## Section acceptance

```bash
cargo test -p bkbus-json            # all pass
cargo clippy --workspace -- -D warnings
cargo xtask vectors                 # exit 0
```

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-01.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/01-json.md (read it) against
docs/spec.md Appendix B (JSON profile, Encodings), RFC 7493 §2.1 and RFC 8785, and amendment 0005
(docs/amendments/0005-json-nesting-limit.md). Work read-only. Look for: profile cases the
scanner accepts or rejects wrongly (numbers by value, escapes, surrogates, noncharacters, duplicates after decoding, depth),
RFC 8785 deviations (number formatting, string escaping, UTF-16 key order), and vector cases that are missing
or wrong for a second implementation (the TypeScript SDK will run the same files). Report numbered findings
with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/01-sol.md`, then commit the fixes.

## Handoff

- Later sections use only the `bkbus-json` API above. Integer-valued numbers are always `Value::Number` holding an `i64`, so `==` on parsed values is value equality.
- The vector files are normative for section 11 (TypeScript SDK): same file paths, same case names, same `MAX_DEPTH = 128`, and the byte cases too.
- `xtask` has a dispatch skeleton reached through the `.cargo/config.toml` alias. Units 05a (`fixtures`), 05b (`jsrt`), 06 (`sign`) and 10b (`fixture-daemon`) add subcommands.
