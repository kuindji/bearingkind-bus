# Sol review of unit 01 (`bkbus-json`): disposition

Unit 01 base commit `6b9cc02`. Sol (gpt-6.2-sol, `codex exec -s read-only`) reviewed it in four rounds on 2026-12-06. Claude checked each finding against the spec and the code before acting on it. Each round found no problem in the scanner or the canonicalizer. Every finding concerned spec wording, vector coverage, or plan text in other units.

## Round 1: `6b9cc02..4d6b3db` (6 findings, none high)

| # | Sev | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | The 128-level limit breaks KV round trips: a listener can store a 128-level value that reaches level 130 in a `kv.get` result and 131 in a `compareAndSet` request, which a conforming SDK must refuse. The counting rule was also unstated. | Fixed in amendment 0005 (`fab6833`): KV values are capped at 64 levels on their own, and the counting rule is in Appendix B. One cap leaves room for every envelope; Sol's 125 would need a count per method. The constant is `bkbus_json::MAX_KV_DEPTH` (briefly `MAX_DATA_DEPTH`; see round 2 #4), checked with `depth()`. The write-path checks belong to 05a/07b/08a, and the plan-revision session is adding them. |
| 2 | Medium | Appendix B leaves the order of the number checks open: rounding first versus checking integrality on the decimal text. | Fixed in the new amendment 0006: convert to the nearest binary64 value, then apply the rules. The scanner already worked this way. `underflow-to-zero` and `int-rounds-over` pin it. |
| 3 | Low | The spec does not say how strict base64 decoding is, or how a hash is written as text in JSON. | Base64: fixed in amendment 0006 (canonical alphabet, padding and unused bits; Rust already enforced it). Hash text form: it affects grant and entry-contract fields owned by 03/07, so it went to the plan-revision session as a spec-gaps row. |
| 4 | Low | Missing vectors: a scalar inside the 128th container, Unicode normalization, the RFC 8785 rounding tie. | Fixed: `depth-128-mixed-scalar`, `depth-129-mixed-scalar`, `no-unicode-normalization`, `num-tie-even`. |
| 5 | Low | 00's vector-format sentence says decoding the file turns `\\u0061` into `a`; unit 11 omits the noncharacter error kind. | Real, and in files the plan-revision session owns, so it was handed to that session (00 and 11). |
| 6 | Low | The handoff was not updated. | Fixed in the unit's last commit. |

## Round 2: `4d6b3db..fab6833` (4 findings, none high)

Sol confirmed the 64-level cap, the `depth()` counting and the four new vectors.

| # | Sev | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | KV depth errors are underspecified: is a deep `compareAndSet` `expected.value` an error? B.4 defines `invalid-payload` only as a schema failure. | Fixed (`fe28247`). The cap applies to the value being stored, on both interfaces. A deeper `expected.value` returns `{ ok: false }`. The B.4 row now covers profile and nesting violations. |
| 2 | Low | The old sentence "apply to the tokens as parsed exactly" still sat next to the new rounding rule. | Fixed: one number rule, stated on the rounded value. The sentence now says what the scanner is for. |
| 3 | Low | "Padding always for base64" is wrong when the input length is a multiple of three. | Fixed: the wording follows RFC 4648 §4, with a test for a complete final group. |
| 4 | Low | Amendment 0005 calls KV values the only schema-less stored data, but notification `data` is stored too. | Claude's trace was wrong: it concluded that listener-posted `data` would reach an API `action` at level 131, so the cap was widened to notification `data` (`MAX_DATA_DEPTH`). Round 3 corrected this and the change was reverted. |

## Round 3: `fab6833..fe28247`

| # | Sev | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | The `compareAndSet` exception needs a validation condition. A 65-level `value` must still be `invalid-payload`, and a 126-level `expected.value` breaks the frame limit. | Fixed (`ef0f3ee`). The exception applies only to a request that passes validation, and through the listener interface it returns `false`. |
| 2 | Low | Notification `data` cannot overflow. §10.4 returns hosted posts to the poster's own handler as a separate JSON text, and an API `action` carries `data` at the same depth as the `notify` that posted it. | Accepted after checking §10.4. The cap is KV-only again (`MAX_KV_DEPTH`), the §10.4 type comment is restored, and amendment 0005 says why `data` needs no cap. The plan-revision session was told to drop the 07c item. |
| 3 | Low | Amendment 0006's summary reads as if every number had to be an integer. | Fixed: the integer rule is stated as a condition. |

## Round 4: `fe28247..ef0f3ee` (1 finding)

Sol found nothing wrong with the KV-only cap, the reasoning about notification delivery, the B.4 row, or amendment 0006.

| # | Sev | Finding | Disposition |
|---|---|---|---|
| 1 | Medium | The `compareAndSet` exception could mask an invalid key: a 257-byte key with a deep `expected.value` passed the stated checks. | Fixed in the unit's last commit, worded as Sol asked: every other check of the request comes first, including §9.4's key rules and quota, and §9.4's `compareAndSet` bullet points to the rule. This fix was not re-reviewed, because it is the change Sol specified. |
