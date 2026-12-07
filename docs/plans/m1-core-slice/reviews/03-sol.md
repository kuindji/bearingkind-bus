# Unit 03 code review (Sol)

Reviewer: Sol (gpt-6.2-sol), through `codex exec`, read-only. Target: `594c087..a5e7e8b` (the whole unit: amendment 0008, the fixtures, `bkbus-proto`, `bkbus-manifest`), against `03-manifest.md`, 00's `bkbus-proto` and `bkbus-manifest` blocks, and spec §5.3, §5.4, §6.2–§6.5, §8.3, §9.5, §9.6, §10.1, §11.1, §11.3, §12.2, §13.7, §20 and Appendices A, B, C and E. The prompt also listed the implementer's nine deliberate deviations from the plan text and asked Sol to judge each.

Stopping rule (owner, 2026-12-07): close the unit after a Sol round with no high finding; record the remaining minor findings as deferred.

## Round 1 dispositions

Sol found no mismatch in the content-hash byte layout, the bundle-hash formula, the entry `doc` and contract hashes, `change_from`, the B.2/B.3 trace warnings, the wake and action delivery shapes, or masked errors. It confirmed that the fixtures match the spec verbatim, exist before their consumers, and that `hash.py` matches the formulas independently. It judged deviations 1, 2, 4, 6, 8 and 9 sound, 3 right (fields are property names), 5 in need of a recorded archive profile (gap #68), and 7 in need of full case folding (finding 3).

Claude checked each finding against the code and the spec. Twelve are accepted, one is declined.

1. **High, accepted. Directory entries bypassed the entry count and the path rules.** Confirmed: `from_zip` skipped `is_dir()` entries before counting or checking them, so 257 directory entries passed, and the `zip` crate treats a name ending in `\` as a directory. §9.5 limits *entries* and requires every entry path to stay inside the bundle. Now every central-directory entry counts against `max_entries`, and a directory entry must end in one `/` and pass the path rules without it. Tests: `zip_directory_entries_count_and_are_checked` (255 directories and a file pass, 256 do not; `../` and `ab\` directory entries rejected).
2. **High, accepted (hardening). Local headers could disagree with the central directory.** The bus names and hashes files by the central directory and reads data from the local header's offset; nothing compared the two. `from_zip` now runs `ZipArchive::validate_header_consistency()` before extracting, and rejects a file whose actual length differs from its declared length (the crate already rejected longer data). Test: `zip_local_and_central_names_must_agree`. Recorded with the other archive rules in spec-gaps #68.
3. **High, accepted. Lowercasing is not case folding.** Confirmed: `Straße` and `STRASSE` gave different skeletons. `name_skeleton` is now skeleton, full Unicode case folding (`caseless::default_case_fold_str`), skeleton. Test: `skeleton_folds_confusables` adds the `ß` case.
4. **High, accepted. `docsUrl` accepted strings with no host.** Confirmed for `https://?x`. The check now parses the URL (`url` crate: scheme `https`, a non-empty host), and also requires the authority as written to be non-empty and free of userinfo, because WHATWG parsing reads `https:///path` as host `path`, and `https://bearingkind.com@evil.example` shows one host and opens another. The submitted string is kept unchanged for the content hash. Test: `docs_url_http_rejected`.
5. **High, accepted. Empty projections were rejected.** §6.2 only requires that a view's fields exist, and §7.2 makes `fields` a subset of the view; neither sets a minimum. `views` and subscription `fields` may now be empty (still no duplicates). The plan's non-empty rule for `fields` is corrected. Tests: `empty_view_allowed`, `subscription_shapes`.
6. **High, declined. "`declared_form()` loses whether a fixed default was omitted."** True as stated: an omitted `triggerableBy` and an explicit `"publisher-only"` give the same snapshot and contract hash, and likewise `bands`. That is the intended behaviour. §6.5 records defaults symbolically "so changing a bus-wide setting never invalidates grants"; its examples (`bus-max`, `all-compatible`) are exactly the defaults that depend on the bus or on another part of the declaration, and those stay symbolic. `publisher-only`, `["normal"]`, `skip`, `false`, `full` and 64 KiB are fixed by §6.3 and cannot change without a spec change, so the explicit value and the omission mean the same policy. Recording the omission would make a no-op edit (writing the default out) change the contract hash and suspend grants, which §6.5 is written to avoid. `grantableViews` is concrete for the same reason, and §6.5 already compares it by inclusion of the grant's view, not as a value.
7. **High, accepted. Timeout caps were checked against the default bus maxima.** §8.5 takes the smallest of the listener's `timeoutMs`, the topic's `maxListenerTimeoutMs` and the bus maximum, and lets the owner change the maxima; the spec sets no upper bound on the declared values. `maxListenerTimeoutMs`, `maxTotalTimeoutMs` and an automation's `timeoutMs` now need only be ≥ 1. 07b computes the deadline as that minimum. Tests: `timeouts_default_bus_max`, `timeout_5001_rejected` (now accepts 5001).
8. **High, accepted. The catalogue policy omitted fields Appendix A requires.** Appendix E's `policy: TopicPolicy` is Appendix A's type, with every field required, "with defaults filled in". `bkbus_proto::TopicPolicy` now has every field required, and `ValidatedTopic::catalogue_policy(bus_max_listener_ms, bus_max_total_ms)` fills them: declared values, the bus's current maxima for `bus-max`, the compatible strategies for `all-compatible` (empty for a topic without a result schema), and the §6.3 defaults for fields outside the topic's mode. 10a uses it. Test: `catalogue_policy_fills_every_field`.
9. **Medium, accepted. The dry-run result type allowed invalid states.** `DryRunHandlerResult` is now `CollectAnswer(Value)` (`null` is an answer), `CollectAbstain`, or `Pipe { patch: Option<Map>, … }`, with hand-written serde that rejects both or neither of `answer`/`abstain`, members of the other mode, and a non-object `patch`. Test: `dry_run_shapes`.
10. **Medium, accepted. `mail.starred.subject` allowed 1 000 characters, `task.create.title` 500.** The verbatim §17.4 handler forwards the subject as the title, so a valid event of 501 characters made an invalid wake. `mail.starred.subject` is now `maxLength: 500`; `gmailtray-starred/expected.json` was rewritten by `hash.py --write` (no consumer existed yet), and `fixture_hashes_frozen` agrees.
11. **Medium, accepted. Amendment 0008's inventory was incomplete.** The list now names `Grant.approvedForVersion` when it holds an automation content hash, `ProposeResult.replaces`, and the hashes of `bkbus automation export` and `propose --replaces`. `ProposeResult.replaces` is `Option<Hash>`. The 0006 decoding sentence in Appendix B now begins "Base64 and base64url decoders", so it cannot be read as covering hex.
12. **Medium, accepted. The fixture loader read excluded build output.** `automation_fixture` now applies the top-level exclusions (`src/`, `target/`, `expected.json`, `Cargo.toml`, `Cargo.lock`) before reading or descending, so 05a's crate-backed fixtures never walk their build tree.
13. **Low, accepted. `listeners: []` differed from the plan's wording.** Accepting an empty array is intended: it declares no hosted listener. The plan (Task 5 check 5) and spec-gaps #5 now say so.

Fixes: commit "03: Sol round 1 fixes". Sol's report is `reviews/03-sol-round1.md`.

## Round 2 dispositions

Target: the round-1 fixes, `a5e7e8b..924314d`, with the whole unit in the working tree. Sol confirmed the rest of the round-1 fixes: header consistency and file lengths, empty projections, the complete catalogue policy, the `mail.starred` limit and refrozen hash, 0008's inventory and wording, `ProposeResult.replaces`, the loader's exclusions and `listeners: []`. Its report is `reviews/03-sol-round2.md`. Claude checked each finding. Eight are accepted, one is deferred.

1. **High, accepted (reverses round-1 #6). Fixed defaults lost their declaration state.** Sol quoted the sentence the round-1 decline had read by its purpose: §6.5, "Policy values are compared as declared: a value the publisher left at its default is recorded symbolically." Read literally, omitting `triggerableBy` and writing `"publisher-only"` are different declarations, and an `observe` grant compares `triggerableBy` as declared. The literal reading only ever sends more changes to the owner, never fewer, so it is the safe one. `EffectivePolicy` now keeps the declaration (`declared: PartialTopicPolicy`), and `declared_form()` records each omitted field symbolically: `"bus-max"` (timeouts), `"all-compatible"` (`strategies`), `"default"` (every fixed §6.3 default, `grantableViews` included; §6.5 compares `grantableViews` by whether the effective list still allows the grant's view, so the effective list is kept for that). The topic contract hash follows. Recorded as spec-gaps #69. Tests: `explicit_default_is_a_policy_change`, `grantable_views_default_recorded`, `timeouts_default_bus_max`, `abort_needs_allow_abort`.
2. **High, accepted. Directory markers skipped the type, encryption and size checks.** Confirmed: a `x/` entry with symlink mode was skipped as a directory, and a file `a` could sit beside a marker `a/`. Every entry is now checked for encryption first; a directory marker must have directory or unspecified type and size 0; explicit directories are checked against file paths. Test: `zip_directory_markers_are_plain`.
3. **High, accepted. One key cannot fold case and confusables both.** Confirmed: the skeleton maps capital `I` to `l` before folding, so `Invoice` and `invoice` got different keys, while folding first sends Cyrillic `т` to `ᴛ`. `name_skeleton` is replaced by `name_keys(s) -> NameKeys { folded: skeleton(casefold(s)), confusable: skeleton(casefold(skeleton(s))) }`; two names collide when either key is equal (`NameKeys::collides`). 00, 03, 04 (two indexed columns, `name_key_owners`), 07a and 08b are updated. Test: `skeleton_folds_confusables` (`Invoice`/`invoice`/`lnvoice`, `Straße`/`STRASSE`, the Cyrillic case).
4. **High, accepted. The catalogue turned `bands: []` into `["normal"]`.** `catalogue_policy` fills `["normal"]` only for dispatch, where bands do not apply. Test: `catalogue_keeps_empty_bands`.
5. **High, accepted. Serde read structs from positional arrays.** Confirmed: `[1, "com.example.app", "Example", "1", "Description"]` deserialized as a `Manifest`. Before deserializing, every position where Appendix C has an object (the root, components, launch and its platforms, topics and their policy, listeners and their subscriptions and retry, wake entries, requests; for automations the root, subscriptions, requests, topics, policy, retry) must hold an object. Test: `positional_arrays_are_not_objects`, plus a positional subscription in `automation_requests_and_header`.
6. **High, accepted. `docsUrl` parser recovery.** Confirmed for `https://\docs.example`. The automated security review on commit `924314d` flagged the same class. A backslash is now rejected, and the authority as written must equal the parsed host (and port, `:443` allowed), so userinfo, percent-decoding, IDNA and every other repair fail. Test: `docs_url_http_rejected` (backslash, `\@`, `%64ocs`, a bad port; mixed case and explicit ports accepted).
7. **High, accepted. Timeout caps had a `u32` ceiling.** `maxListenerTimeoutMs`, `maxTotalTimeoutMs` and `timeoutMs` (automation and listener) are `u64`, so any positive JSON integer is accepted; the run-time minimum of §8.5 applies. Version numbers stay `u32` (wire and runtime types use it); a version above 2^32 − 1 is `invalid-manifest`. Tests: `timeouts_default_bus_max`, `timeout_5001_rejected`.
8. **Medium, accepted. Dry-run decoding read `null` as absent.** The repr's optional members now deserialize their declared type when present (`present::some`), so `patch: null` and `abstain: null` are errors; `answer: null` stays an answer. Test: `dry_run_shapes`.
9. **Medium, deferred. `Grant.approvedForVersion` is not checked as a hash for automation grantees on decode.** The bus is the only writer (07a writes `Hash::to_string()`) and 04 reads back its own records, so no input from outside reaches this decoder. Checking it needs a decoder that sees `grantee` and the field together; recorded as hardening for whoever first decodes grants from outside the bus.

Fixes: commit "03: Sol round 2 fixes".

## Round 3 dispositions

Target: the round-2 fixes, `924314d..d4152ee`, with the whole unit in the working tree. Sol confirmed the symbolic policy record and its use in the contract hash, the catalogue's empty bands, and the object shapes at the manifest entry points. It agreed that round-2 #9 can stay deferred for M1, and asked that the grant round-trip test use a conforming hash (done: `approvedForVersion` is now 64 hex characters there). Its report is `reviews/03-sol-round3.md`. Claude checked each finding. All seven are accepted.

1. **High, accepted. Directory markers: deeper paths and actual data.** Confirmed: a file `a` with a marker `a/b/` passed, and a marker's data was never read. Every directory path and each of its ancestors is now checked against the files (`Bundle::checked(files, dirs)`), and each marker is opened and must produce no byte (a one-byte bounded read). Test: `zip_directory_markers_are_plain` (`a` + `a/b/`, `d/` holding data).
2. **High, accepted. Name keys ignored the sanitizer.** `name_keys` now runs on `sanitize_display(s)`, the name as shown, so `Sys\ntem` and `Sys\u{202E}tem` collide with `System`. Test: `skeleton_folds_confusables`.
3. **High, accepted. The consuming plans left name checks out.** One reserved-name check, `bkbus_manifest::is_reserved_name` over `RESERVED_NAMES` (spec-gaps #70), with test `reserved_names`. 08b uses it at reveal and for a local name. §5.3's local-name path is now in 08b: `PendingPairing.name_collides` and the dev row's `nameCollides`; `confirm_pairing(.., local_name)` (00, 10a's stub, 10b's `--local-name`) refuses an approval whose shown name collides and lets the owner retry; owner-approved, uncommitted pairings count as taken names; the commit re-checks and, on a new collision, clears the owner's decision without refusing the participant. 07a checks reserved names and uniqueness against shown names (a `local_name` when set) for proposals (members against each other too) and renames. 04 stores the keys of the shown name, and `name_key_owners` is `folded = ? OR confusable = ?`.
4. **High, accepted. `docsUrl` rejected valid authorities.** The written authority is now parsed structurally (`host[:port]` or `[v6][:port]`), the port as a number (`:0443` is 443), and the host compared by kind: an ASCII domain name compared without case, a dotted IPv4 address as written, an IPv6 literal as an address. Userinfo, percent-encoding, IDNA, numeric-host repair, empty or oversized ports and backslashes still fail. Test: `docs_url_http_rejected` (Sol's two URLs and `127.0.0.1` accepted; `0x7f.1`, `bücher.example`, `:99999`, `:`, `[::1]x` rejected).
5. **High, accepted. Plan types still held `u32` timeouts.** 04's `ListenerRow.timeout_ms` is `Option<u64>`, and 03's `EffectivePolicy` signature has `Sym<u64>`, `mode` and `declared`. The delivery `timeout_ms` fields stay `u32`: they carry the computed minimum, never above the bus maximum.
6. **High, accepted. Wire inputs could still be positional.** The object check moved into `bkbus-proto` as `decode::<T: Inbound>`: `Inbound::OBJECTS` lists each type's object positions, and `decode` checks them and then deserializes, reporting a JSON pointer. It is implemented for both manifests, every B.2 params type and the dry-run types; `bkbus-manifest` decodes through it. `DryRunInput.source` is a closed `DryRunSource` (`deny_unknown_fields`, typed when present). 00 makes `decode` the rule for decoding from outside; 08b's `route`, 10a's owner params (new test `positional_objects_rejected`) and 10b's `methods::decode` use it. Tests: `decode_requires_objects` (Sol's `wakeEntries` case, `expected`, a positional request), `dry_run_input_source_is_closed`.
7. **Medium, accepted. `result: null` and a positional result.** `DryRunResult.result` is typed when present (`result: null` is an error), and `/result` is an object position. Test: `dry_run_result_shape` (also a would-accept and a refused call; `/calls/*/result` is not an object position, since `"would-accept"` is a string).

Fixes: commit "03: Sol round 3 fixes".

## Round 4 dispositions

Target: the round-3 fixes, `d4152ee..40dcf6f`, with the whole unit in the working tree. Sol confirmed the ZIP ancestor check and the bounded marker read, the sanitized keys and the shared reserved list, `DryRunSource`, and the object checks on the documented component and owner routes; the fixture hashes and 0008 found no new mismatch. Its report is `reviews/03-sol-round4.md`. Claude checked each finding. All ten are accepted.

1. **High, accepted. `--local-name` stopped at the owner socket.** `DevConfirmPairingParams` (00, 10b) gains `local_name: Option<String>`, and `dev_confirm_pairing` forwards it. New 10b test `confirm_pairing_local_name`, through the CLI and the owner socket.
2. **High, accepted. The stored keys could describe a name not shown.** A re-pair after removal now sets the names approved at that pairing: `restore_participant(id, approved_name, local_name, &keys)` (04, 08b), so the stored keys are always those of the shown name. 07a's `ParticipantView` carries `local_name` and `shown_name()`, and 10a's catalogue forms both show it. 04's `rebind_within_30_days_clears_tombstone` pins the old name freed and the new name held.
3. **High, accepted. Activation did not re-check names.** 07a's deciding turn now re-checks every activating member's name like the proposal check (reserved, collision with current shown names and with the other activating members); a collision refuses the decision with nothing written.
4. **High, accepted. `docsUrl` still rejected valid authorities.** The written host is now parsed alone by the WHATWG host parser (`url::Host::parse`: IDNA, IPv4 and IPv6 forms) and must equal the URL's host; the port is any decimal digit string naming the URL's port. The test list accepts `bücher.example`, `:000443` and `[::1]:8443` and still refuses userinfo, a second port, an unterminated IPv6 literal, an empty authority and the backslash cases. Hosts that differ only in notation (`%64ocs`, `0x7f.1`) now pass: they open the host they denote.
5. **High, accepted. Wire durations stopped at `u32`.** `PublishParams.expiresInMs`, `CollectParams.timeoutMs`, `PipeParams.timeoutMs` and `HostCall::Publish.expires_in_ms` (`bkbus-types`, 00) are `u64`. 07b clamps before any arithmetic. Test: `durations_cover_json_integers`.
6. **High, accepted. `Envelope` carried the projected trace.** `Envelope.trace` is now `EnvelopeTrace { traceId, generation, causedBy, hops, chain: [ChainEntry] }`, and `signature` is always written (`null` unless bridged); `EnvelopeSource`, `Envelope` and the trace are closed. 07b builds it so, and the projection to `DeliveredEnvelope` is unchanged. Test: `envelope_has_full_trace_and_signature` (§7.1's example round-trips exactly).
7. **High, accepted. `Notification` was open, with no hosted decoder.** `Notification` and `NotificationButton` have `deny_unknown_fields`, as 00 already listed. `Notification` implements `Inbound`, and 07b decodes hosted `notify` with `decode::<Notification>`. Test: `notification_is_closed`.
8. **High, accepted. Export could merge case-distinct paths.** Bundle paths stay case-sensitive (§9.5). 10b's export writes into a fresh staging directory with `create_new`, reads it back and compares the bundle hash, then renames it into place; any collision fails with nothing at `--out`. New 10b test `export_refuses_case_collision`.
9. **Medium, accepted. A positional refusal decoded.** `CallJudgement` takes the string `"would-accept"` or an object; anything else is refused. Test: `judgement_forms`.
10. **Low, accepted. Unescaped pointer keys.** Both the object check and serde's path use RFC 6901 escaping. Test: `pointer_keys_are_escaped` (`/topics/0/views/a~1b~0c`).

Sol also noted that the marker test declared a non-zero size and never reached the read. It now uses a deflated `d/` whose sizes say 0 and whose mode says directory; the bounded read rejects it.

Fixes: commit "03: Sol round 4 fixes".

## Automated security review of `f486e50`

**Medium, accepted. Round 4's `docsUrl` host check accepted every spelling that parses to the URL's host.** `%64ocs.example`, `0x7f.1` and IDNA mapping (full-width letters, look-alike characters that fold) would be shown to the owner as one string and open another. The written host must now be a canonical spelling: the parser's ASCII host up to ASCII case; the Unicode form of its punycode (`idna::domain_to_unicode`) up to case, each label in one script (`unicode_security::MixedScript`); or an IPv6 literal naming the same address. That keeps Sol's round-4 cases (`bücher.example`, `[2001:0db8:0:0:0:0:0:1]`, `:000443`) and refuses `%64ocs`, `0x7f.1`, `127.1`, full-width `ｄocs`, Cyrillic-Latin `аpple.com` and an ideographic full stop. Test: `docs_url_http_rejected`. Commit "03: docsUrl canonical host (security review)".

**Medium, accepted (security review of `1254242`). Whole-script confusables passed.** An all-Cyrillic label such as `аррӏе` is single-script yet reads as `apple`. A non-ASCII label must now also have a UTS #39 skeleton that is not all ASCII, so it cannot pass for an ASCII label; `bücher`, `пример` and `日本` still pass. Test: `docs_url_http_rejected`. Commit "03: docsUrl refuses whole-script confusables (security review)".

## Round 5 dispositions

Target: the round-4 fixes, `40dcf6f..f486e50`; finding 9 covers the two security-review commits that landed during the review. Sol confirmed the participant restore and `shown_name()` contracts, `CallJudgement`, and the marker test reaching the bounded read; no fixture or 0008 mismatch. Its report is `reviews/03-sol-round5.md`. Claude checked each finding. All nine are accepted.

1. **High, accepted. 08b's tests still called the three-argument `confirm_pairing`.** Every call now passes `None`. The registry keeps the owner's decision as `OwnerDecision { approve, local_name }` until the commit, which may come later from `pairConfirm`.
2. **High, accepted. Activation did not write the automation's new name.** The deciding turn now writes the automation row with the version's name and `name_keys` (`upsert_automation`) in the same transaction. New 07a test `activation_moves_the_name`.
3. **High, accepted. Hosted JS `publish` lowered `expiresInMs` to D.1's `option<u32>`.** D.1 is the spec's WIT and stays. 05b's binding takes a positive safe integer and lowers `min(expiresInMs, 86_400_000)`, the 24-hour maximum the bus applies anyway (§7.1), so nothing valid is truncated or refused. New 05b test `publish_large_expiry_clamped`.
4. **High, accepted. `causedBy` and `signature` were optional, and `signature` was any JSON.** Both are required and nullable (`present::nullable`: `null` is `None`). `signature` is `EventSignature { keyId, alg: "ES256", value }`, closed. `Inbound` gains `?` patterns (an object or `null`) for it. The §14.2 export envelope is a separate type for bridges (M2). Test: `envelope_has_full_trace_and_signature`.
5. **High, accepted. A valid token could outlive its chain names.** 04 gains `chain_names` (ChainKey → grantee and listener ID, `last_seen_ms`), written by 07b's `log_node` in the same transaction and purged after the longest token TTL, independent of trace-log eviction. Child envelopes and trace records take their names from it; a key without a row (impossible for an authenticated token) makes the token stale. New 07b test `token_names_survive_trace_eviction`.
6. **High, accepted. `body: null` and `actions: null` decoded.** Both use `present::some`; `data: null` stays a value. Test: `notification_is_closed`.
7. **High, accepted. `--force` export could not rename over a non-empty directory.** 10b now moves the old `--out` to a backup name, renames the staging directory in, and removes the backup, restoring it if the second rename fails. The case-collision message is kept for collisions and hash mismatches. New 10b test `export_force_replaces_non_empty`.
8. **Low, accepted. The null-member check wrote unescaped pointers.** It uses `bkbus_proto::decode::escape`. Test: `null_member_pointer_is_escaped`.
9. **High, accepted. A decomposed `ü` failed the canonical-host comparison.** The written host is NFC-normalized (canonical equivalence only, no compatibility folding, so full-width letters stay refused) before it is compared with IDNA's Unicode form. Test: `docs_url_http_rejected` accepts `bu\u{308}cher.example`.

Fixes: commit "03: Sol round 5 fixes".

## Round 6 dispositions

Target: `f486e50..a893a62` (the two `docsUrl` security commits and the round-5 fixes). Sol confirmed `OwnerDecision` and the `None` call sites, the activation name write, the 05b clamp, the required nullable envelope members and typed signature, the `?` object patterns, the notification nulls, and the round-5 `docsUrl` cases; no fixture or 0008 mismatch. Its report is `reviews/03-sol-round6.md`. Claude checked each finding. All six are accepted.

1. **High, accepted. A held wake's token could outlive its chain names.** `log_node` refreshed them at acceptance, but 09 issues the token at delivery, up to 60 s later. `TraceState::touch_chain` (04 `chain_names_touch`) now refreshes the chain's rows in every issuing transaction; 09 calls it beside `issue_token`, and 00's `issue_token` comment says so. New 09 test `held_wake_token_keeps_chain_names`.
2. **High, accepted. `docsUrl` compared the host as one string.** It now compares label by label: an ASCII label (`xn--` included) up to ASCII case, a Unicode label after NFC and per-character lowercasing (IDNA's `Σ` → `σ`, not the final `ς` of string lowercasing). `BÜCHER.xn--wgv71a.example` and `ΔΟΚΙΜΗΣ-1.example` pass.
3. **High, accepted. `null` in typed optional B.2 params read as absent.** Every `Option` member in `wire.rs` with the plain default attribute now uses `present::some`, so `expiresInMs: null`, `bundle: null`, `wakeEntries: null` and the like are invalid params (`DecodeError`, mapped to -32602 by 08b's `route`); members declared as arbitrary JSON keep `null`. Test: `typed_optional_params_refuse_null`.
4. **Medium, accepted. The confusable check ran only on the decoded label.** It now runs on the written (NFC) label too, so `ТЕСТ` (skeleton `TECT`) is refused. ASCII labels, `xn--` ones included, are shown literally and so cannot pass for another name; the doc comment says so.
5. **Medium, accepted. `--force` export had no commit point.** The rename of the staging directory onto `--out` is the commit point; a failed backup removal after it still exits 0 and adds a warning naming the kept backup.
6. **Low, accepted. Two manifest checks wrote unescaped keys.** View names and component keys go through `decode::escape`. Test: `null_member_pointer_is_escaped` covers the identifier-check path too.

Fixes: commit "03: Sol round 6 fixes".

## Round 7 dispositions

Target: `a893a62..eef2c56`. Sol confirmed the null refusal in typed optional params and its -32602 mapping, the escaped view and component keys, the round-6 `docsUrl` cases and the export commit point; no fixture or 0008 mismatch. Its report is `reviews/03-sol-round7.md`. Claude checked each finding. All four are accepted.

1. **High, accepted. Listener envelopes had no `source.node`.** Appendix A's `Envelope.source` and D.1's `event-source` both carry `node`; `DeliveredEnvelope` reused the two-field `EventSource` of B.3 wakes. `EnvelopeSource { node, participant, verified }` moved to `bkbus-types`, `DeliveredEnvelope.source` uses it (re-exported by `bkbus-proto`; `EventSource` stays for wakes), 07b's projection keeps `source` whole, and 10a's dry-run envelope gets the local node ID. 00 is updated. Tests: `postcard_roundtrip_every_type` and `reexports_are_types_crate` with the new field.
2. **High, accepted. A held wake could still lose its chain names.** Refreshing existing rows did not help once a wall-clock jump let the purge delete them. `chain_names` now records `keep_until_ms`, written by `chain_names_keep` with `max(existing, new)`; a pending wake keeps its chain names in its record (`WakeRec.chain_names`), and the delivery transaction keeps them until the new token's expiry (`keep_chain_names`, 07b). The purge deletes only rows past their `keep_until_ms`. 09's test now jumps the wall clock past the old horizon.
3. **High, accepted. Lowercasing could leave a composable pair.** `J` + caron lowercases to `j` + caron, which IDNA composes to `ǰ`. The written label is NFC-normalized again after lowercasing. Test: `docs_url_http_rejected` accepts `J\u{30c}urnal.example`.
4. **Medium, accepted. The export warning overstated what remains.** It now says that removing the previous export failed and that files may remain at the backup path.

Fixes: commit "03: Sol round 7 fixes".

## Round 8 dispositions

Target: `eef2c56..7eed6a9`. Sol confirmed `source.node` through projection and dry runs, NFC after lowercasing, the export warning, and the 09 delivery path keeping its own names through the token's expiry; no fixture or 0008 mismatch. Its report is `reviews/03-sol-round8.md`. Claude checked each finding. All four are accepted.

1. **High, accepted. 07c's stub wake token left its new chain key without a name row.** `stub_wake_token` now keeps the chain's names until the token's expiry in the same transaction as `issue_token`, as 09 does, so `caused_by == W1` and `hops == 2` hold.
2. **High, accepted. Pairing could store a launch target registration would refuse.** `validate_launch` is public (`bkbus_manifest::validate_launch`, listed in 00), and 08b's `pair` runs it on a primary's `launch` after charging the window (`invalid-manifest`, `Refusal::Keep`). Tests: `launch_rules_callable_alone` here, `pair_launch_target_validated` in 08b.
3. **Medium, accepted. 07b's name test needed the token codec, which arrives in 07c.** It now seeds a `TraceParent::Token` and the name rows; the real token round trip is 09's test.
4. **Medium, accepted. The 09 test text was not updated in round 7** (the replacement missed, which the round-7 disposition did not notice). It now holds the wake, jumps the wall clock past the old horizon, runs the purge, asserts the rows are gone, then delivers and checks the trace, hops and names.

Also fixed: a stray backtick in 08b's state-machine line from round 5.

Fixes: commit "03: Sol round 8 fixes".

## Round 9 dispositions

Target: `7eed6a9..1872251`. Sol confirmed `validate_launch` on both paths and the repaired 08b line, and found no defect in the crates, fixtures or 0008. Its report is `reviews/03-sol-round9.md`. Claude checked each finding. All three are accepted; all are plan text in later units.

1. **High, accepted. Nothing could read chain names or downgrade a token.** `derive_child` and 07c's `resolve_token` have no store access. 07b now owns the one store-backed step, `TraceState::attach_names(tx, &mut Resolved)`: right after `resolve_token`, in the same turn and before any child is derived, it fills `TraceParent::Token.names` from `chain_names` (00 and 07a's `TraceParent` gain `names`), or turns the parent `Stale` with state `Stale` when a key has no row. 07b's publish, 07c's notify and 09's wake arm call it; 00 notes it beside `resolve_token`. 07b's seeded test now drives `attach_names`, both ways.
2. **High, accepted. 07c's flow expected wake nodes its stub never writes.** `mail_to_review_path` now asserts the persisted nodes (`E1`–`E3`, `N1`, `A1`) and token records through `dev_trace`, and `W1`/`W2` from the captured requests and their derived contexts; the persisted wake nodes stay with 09 and 11.
3. **Medium, accepted. The held-wake test sat in Task 4, before holds exist.** It moved to Task 5 (`wake_hold.rs`): a non-empty chain, a connected primary that has not served, rows asserted present, the wall clock jumped, the purge run, rows asserted gone, then delivery within the hold and a child with the trace, hops and names.

Fixes: commit "03: Sol round 9 fixes".

## Round 10 dispositions

Target: `1872251..2f0a239`. Sol confirmed 07c's revised flow assertions and found no mismatch in the checked-in hashes or 0008. Its report is `reviews/03-sol-round10.md`. Claude checked each finding. All five are accepted.

1. **High, accepted. `derive_child` returned keys but not names.** It now returns `Derived { ctx, names }`, the parent's names (Node's, or Token's after `attach_names`) plus the listener. The envelope's chain, the trace record, 09's `WakeRec.chain_names` and every `keep_chain_names` take them from there; 07c's stub uses `d.names`, and its live-token constructor and `token_roundtrip` test spell `names: Vec::new()`.
2. **Medium, accepted. The held-wake test did not pin the parent.** It now asserts `caused_by == wake_id` and the wake's generation as well.
3. **High, accepted. The manifest-size limit was hard-coded.** §13.7 makes it owner-configurable. `validate_manifest` and `validate_automation` take `max_manifest_bytes` (07a passes `Limits::manifest_bytes`, at its precheck and to both validators; `MAX_MANIFEST_BYTES` is the default). Test: `manifest_size_limit_is_the_callers`.
4. **High, accepted. Empty command arguments were refused.** Appendix C types `command` as `string[]`; only the program must be non-empty. Tests: `launch_empty_command_rejected` (empty program), `launch_command_may_pass_empty_arguments`.
5. **Medium, accepted. `hash.py` read excluded files and dropped a regular file named `src`.** Its walk now takes the same `skip(key, is_dir)` predicate as the Rust loader, applied before reading or descending, with `lstat` to tell directories, regular files and symlinks apart. Checked with an unreadable `target/artifact` (never opened) and a regular file `src` (kept, as in Rust); `--self-test` and `--check` pass.

Fixes: commit "03: Sol round 10 fixes".

## Round 11 dispositions

Target: `2f0a239..89e94e1`. Sol confirmed the held-wake parent assertion, `Derived` supplying context and names to 07b, 07c and 09, and `hash.py`'s traversal; no mismatch in the frozen hashes or 0008. Its report is `reviews/03-sol-round11.md`. Claude checked each finding. All five are accepted.

1. **High, accepted. 09 used a bare `?` on `derive_child`.** `WakePort::accept` returns `TurnResult`, and there is no `From<BusError> for Refusal`. It is `.keep()?`, so a hop-limit refusal's owner notice runs.
2. **High, accepted. 03's plan still ordered a fixed 262 144-byte check.** Its check 1 now names `max_manifest_bytes`, and 07a passes `limits.manifest_bytes` at registration preparation and proposal preparation, 10a at the owner check. New tests run a manifest over the default through both validators: `manifest_size_limit_is_the_callers` (32 topics with three ~3 KB examples, about 290 KB) and `automation_size_limit_is_the_callers`.
3. **High, accepted. 03's Task 5 text still required non-empty arguments.** It now requires a named program and allows empty later arguments, as the code does.
4. **High, accepted. The bundle limits were hard-coded too.** §13.7 makes bundle size owner-configurable. 07a's `Limits` gains `bundle: BundleLimits`; the base64 precheck is `ceil(limits.bundle.max_compressed / 3) × 4`, and `Bundle::from_zip`, `Bundle::from_files` and 10a's `draft_bundle(f, &Node::limits().bundle)` use it; 00 adds `Node::limits()`.
5. **Low, accepted. Round 10 committed `__pycache__`.** Removed, and `__pycache__/` is ignored.

Fixes: commit "03: Sol round 11 fixes".

## Round 12 dispositions

Target: `89e94e1..33dfe44`. Sol confirmed `.keep()?` in 09, the 03 size and command text, the configured manifest and bundle limits at 07a's registration and proposal paths and at 10a's check and dry-run bundle step, and the removed bytecode; no discrepancy in the frozen hashes or 0008. Its report is `reviews/03-sol-round12.md`. Claude checked each finding. All four are accepted.

1. **High, accepted. 10b read `OwnerOps`'s private `node`.** `OwnerOps::limits()` is public (00's list), and 10b calls `draft_bundle(&p.automation, &ops.limits().bundle)`.
2. **High, accepted. The dry run never validated the automation.** After the charge and `draft_bundle`, 10a now calls `validate_automation(bundle, &node.limits().manifest())`, which gives the `ValidatedAutomation` the recorder and compile use.
3. **High, accepted. Topic and wake-entry counts were fixed.** §13.7 makes both configurable. The validators now take `ManifestLimits { max_manifest_bytes, max_topics, max_wake_entries }` (`Default` = 256 KiB, 64, 32) in place of the bare size; 07a's `Limits::manifest()` builds it from the configured values, and every call site passes it. 03's summary marks these as defaults. Test: `topic_count_limit_is_the_callers` (65 topics refused by default, accepted at 128).
4. **Medium, accepted. `bkbus guide` omitted the manifest cap.** Its `limits` now include `manifestBytes` and the topic count, all read from `Node::limits()`.

Also corrected: 03's summary called the listener count fixed; §13.7 lists it too (M1 accepts only `listeners: []`).

Fixes: commit "03: Sol round 12 fixes".

## Round 13 dispositions

Target: `33dfe44..00640a6`. Sol confirmed the 10a dry-run sequence (charge, configured bundle, `validate_automation` before projection), the 00 signatures, `Limits::manifest()` and its call sites; no discrepancy in the frozen hashes or 0008. Its report is `reviews/03-sol-round13.md`. Claude checked each finding. All five are accepted.

1. **High, accepted. `OwnerOps::limits` would have stayed `todo!()`.** 10a Task 1 now implements it (`self.node.limits()`) with test `limits_are_the_nodes` on a non-default bundle limit.
2. **High, accepted. The null check skipped any member named `schema`, `resultSchema` or `examples`.** A component keyed `schema` with `macosSigningIdentifier: null` passed. The walker now tracks its path and exempts only the data positions (`/topics/*/schema`, `/topics/*/resultSchema`, `/topics/*/examples`, `/wakeEntries/*/schema`, `/wakeEntries/*/examples`). Test: `null_is_refused_under_a_member_named_like_data` (and `null` inside a schema `enum` still allowed).
3. **Medium, accepted. The guide's limits were incomplete, and the dry run used fixed values.** The guide adds `kvListPage`, `publishPerSecond` and `notifications`, every value read from `Node::limits()` (test `guide_reports_configured_limits` on non-default settings); the dry-run deadline uses `limits.dispatch_default_ms` and `limits.dispatch_max_ms`.
4. **Medium, accepted. Count limits were tested for participant topics only.** New tests `wake_entry_count_limit_is_the_callers` (33 entries) and `automation_topic_count_limit_is_the_callers` (65 topics), each refused by default and accepted when raised; 03 Task 6 names the `automation.json` size and topic checks.
5. **Medium, accepted. Two codes for one bundle limit.** B.4 gives `invalid-bundle` for a bundle that is too large. 07a's base64 precheck now refuses with `InvalidBundle`, as `Bundle::from_zip` does; `TooLarge` stays the manifest's.

Fixes: commit "03: Sol round 13 fixes".

## Round 14 dispositions

Target: `00640a6..7c23049`. Sol confirmed every round-13 fix and found no further defect in the crates, the shared fixtures or 0008. Its report is `reviews/03-sol-round14.md`. Claude checked each finding. All three are accepted; all are plan text in later units.

1. **High, accepted. Live dispatch kept fixed deadlines while the dry run used configured ones.** 07b's invocation start (events and hosted actions) now computes `min(timeoutMs or limits.dispatch_default_ms, topic cap, limits.dispatch_max_ms)`, actions without the topic cap; 10a's checklist says `limits.dispatch_max_ms`. New 07b test `configured_dispatch_max_applies`.
2. **Medium, accepted. The guide could report settings that enforcement ignores.** 07b's publish rates and payload size, KV list paging, 07c's notification bucket and window, and the dry-run window (new `Limits::dry_runs_per_hour`) now read `Limits`; the guide reports the same fields, including `dispatchTimeoutMs`, `dryRunsPerHour` and `proposalsPerHour`. Enforcement with non-default values is tested where it runs (`kv_list_cap_is_configured`, `dry_run_window_is_configured`, `configured_dispatch_max_applies`), and the guide test checks each reported value against its setting.
3. **Medium, accepted. The guide lacked §6.5's `schemaVersion` warning.** The guide's TypeScript, which is the SDK's `index.d.ts`, documents on `Envelope.schemaVersion` that it is the active version, possibly outside the subscription's range, and must not be branched on.

Fixes: commit "03: Sol round 14 fixes".

## Round 15 dispositions

Target: `7c23049..c2da026`. Sol confirmed the round-14 fixes and, for the third round running, found no defect in the two crates, the shared fixtures or 0008. Its report is `reviews/03-sol-round15.md`. Claude checked each finding. All six are accepted. Findings 1, 2, 5 and 6 follow from unit 03's configurable-limits changes; 3 and 4 were already in the 10a and 07b plans and are fixed here because the change is small.

1. **High, accepted. The CLI applied the default bundle limits.** `read_automation_dir` takes the limits: draft commands use the node's `limits.bundle` from `guide`, and export verification uses the exported bundle's own size and compares the file set and content hash. New 10b test `draft_uses_node_bundle_limits`.
2. **High, accepted. Event dry runs ignored the topic cap.** 10a's dry-run deadline is 07b's live formula, with the topic cap for events and without it for actions. New test `dry_run_deadline_uses_topic_cap`.
3. **High, accepted (pre-existing in 10a). `automation check` looked only in the snapshot.** Subscriptions resolve the draft's own topics first, as 07a's proposal check does.
4. **High, accepted (pre-existing in 07b). A decodable cursor the bus never issued reached the store.** A cursor must decode to a valid key (non-empty, at most `kv_key_bytes`, UTF-8), else invalid params before any query. New test `list_cursor_never_issued_refused`.
5. **Medium, accepted. Dry-run judging used a fixed 64 KiB.** 07c's step-0 sizes use `limits.payload_bytes` and `limits.kv_key_bytes` through the live size checks.
6. **Medium, accepted. More guide fields than consumers read `Limits`.** KV rate, key size and quota, the invocation bucket, and the proposal window now read `Limits`; linear memory is reported as fixed in the slice (06's 16 MiB). New boundary tests: `publish_buckets_are_configured`, `kv_list_default_is_configured` (07b), `notify_limits_are_configured` (07c).

Fixes: commit "03: Sol round 15 fixes".

## Round 16 dispositions

Target: `c2da026..2977008`. From this round the prompt states the unit's scope (its crates, the `bkbus-types` changes, the fixtures, 0008, and every plan passage unit 03's review changed, with its consequences) and asks Sol to label each finding "unit 03" or "later unit, pre-existing"; the stopping rule is judged on "unit 03" findings, and pre-existing ones are still fixed or recorded for their unit. Sol confirmed the round-15 fixes and found no defect in `bkbus-manifest`, the `bkbus-types` changes, the fixtures or 0008. Its report is `reviews/03-sol-round16.md`. Claude checked each finding: eight accepted, one declined.

1. **High · unit 03, accepted. A well-formed cursor the bus never issued passed.** B.2: "an unknown cursor is invalid params". 07b's cursor is now `base64url(tag ‖ last key)` with an 8-byte HMAC tag over grantee, prefix and last key (key derived from the trace key, label `kv-cursor`); an unverified cursor is invalid params before any query, and a verified one seeks after its key even if deleted. Tests: `list_cursor_never_issued_refused`, `list_cursor_survives_deleted_key`.
2. **High · unit 03, accepted. An approvable bundle could exceed the export frame.** 07a's proposal preparation now checks each member's serialized `automation.export` response against the new `limits.ws_message_bytes` (§13.7 "WebSocket message"), `InvalidBundle` otherwise. Test `export_bound_checked_at_proposal` at the boundary.
3. **High · unit 03, accepted. Dry-run sizes disagreed with live ones.** `judge` takes `&Limits` (10a passes `Node::limits()`), and each step-0 size goes through the live function: publish `limits.payload_bytes`, wake the new `limits.wake_payload_bytes` (§13.7's separate "Wake payload"; 09's step 0 uses the same function), notify §10.4's fixed 64 KiB. Test `judge_sizes_match_live`.
4. **High · unit 03, accepted. A dropped own topic could still resolve.** 07a states one own-namespace rule: names under `owner/<id>/` resolve only from the draft's declarations, the draft as enabled publisher; 07c's `judge` and 10a's check and dry run use it. Test `dropped_own_topic_is_unknown`.
5. **High · unit 03, declined. "Status can emit `trap`."** Appendix E's `AutomationStatus.recent` outcome union is `"ok" | "error" | "trap" | "timeout" | "refused-downstream"`, which includes `"trap"`; `RecentOutcome` reusing `RunOutcome` matches it.
6. **Medium · unit 03, accepted. The `guide` preflight contradicted the "no connection" tests.** 10b's tests now allow the `guide` preflight and assert that no draft request follows a local refusal; the group bound reads the node's `ownerMessageBytes`.
7. **High · later unit, pre-existing, accepted. KV refused the empty key.** §9.4 sets no minimum. 07b allows `""` (test `empty_key_round_trips`); cursor validity is the tag's, independent of key length.
8. **Medium · later unit, pre-existing, accepted. Proposal group size and byte window were literal.** 07a reads `limits.proposal_group_max` and `limits.proposal_bytes_per_hour`. Test `proposal_limits_are_configured`.
9. **Medium · later unit, pre-existing, accepted. Linear memory is fixed while §13.7 lists it as configurable.** Recorded in 00's slice simplifications (06 passes 16 MiB; the Owner UI plan adds the setting).

Fixes: commit "03: Sol round 16 fixes".

## Round 17 dispositions

Target: `2977008..ef6b7b4`. Sol confirmed the round-15 and round-16 fixes and withdrew round-16 finding 5 (Appendix E lists `trap` in status). Its report is `reviews/03-sol-round17.md`. Claude checked each finding: nine accepted (one deferred), none declined.

1. **High · unit 03, accepted. Admission, server and CLI used different message limits.** One value, `limits.ws_message_bytes`, now governs all three: 07a's export bound counts the complete JSON-RPC frame with a 64-byte id (10b refuses longer string ids); the server applies it to every frame; the CLI reads `ownerMessageBytes` from `guide` and reconnects with it for drafts and export. Test `export_at_raised_message_limit` (9 MiB node, propose through export).
2. **High · unit 03, accepted. 10a and 00 still called the old `judge`.** Both pass `&Limits`; the recorder is built with `Node::limits()`.
3. **High · unit 03, accepted. NUL separators made the cursor tag ambiguous.** The HMAC input is length-prefixed (4-byte big-endian lengths). The never-issued test adds a NUL-prefix cursor presented under another prefix.
4. **High · unit 03, accepted (code). `Envelope.mode` and `DeliveredEnvelope.mode` were open strings.** `TopicMode` moved to `bkbus-types` (re-exported by `bkbus_proto::manifest`); both envelopes use it. Test `envelope_mode_is_closed` (the three spellings decode, `"event"`, `"Dispatch"`, `"action"` and `""` are refused, the projection serializes `"collect"`); the `bkbus-types` fixture no longer uses `"event"`.
5. **High · unit 03, accepted. The group setting could exceed §13.6's 10.** The effective cap is `min(proposal_group_max, 10)`; the test sets 11 and is still refused at 11.
6. **High · later unit, pre-existing, deferred to 10a/10b.** A full catalogue can exceed one owner message (Sol measured 9.2 MiB of examples within every per-item limit). Bounded delivery of the unfiltered catalogue (paging, or an examples-free full form with per-topic reads) is a design choice for 10a; recorded in the handoff's open items for 10a. 10b's raised-limit plumbing from finding 1 does not solve it at the default.
7. **High · later unit, pre-existing, accepted. `bkbus catalogue --json`.** Accepted as an alias (output is JSON either way); `agent_flow.rs` runs it first, as §17.4 does.
8. **High · later unit, pre-existing, accepted. A whole-notification 64 KiB cap §10.4 does not have.** 07c's step 0 applies §10.4's own limits through `check_notification` (`data` ≤ 4 KiB, actions, labels); title and body are cut, never refused. Test `long_body_is_cut_not_refused`, live and dry run.
9. **Medium · unit 03, accepted. A submission larger than the whole byte budget had no retry time.** It is refused with `TooLarge` before the window; the retry case is tested separately (1.5× budget).
10. **Medium · unit 03, accepted. The wake cap was missing from `guide` and untested live.** `guide` reports `wakePayloadBytes` (and `ownerMessageBytes`); 07c's judge test sets the two caps apart; 09 adds `wake_payload_cap_is_configured`.

Fixes: commit "03: Sol round 17 fixes".

## Round 18 dispositions

Target: `ef6b7b4..d608e14`. Sol confirmed the closed `TopicMode`, `--json`, the group cap, the oversize-submission refusal and the wake cap. Its report is `reviews/03-sol-round18.md`. Claude checked each finding. All ten are accepted.

1. **High · unit 03, accepted, by reverting.** Making the owner-socket message size configurable kept producing transport mismatches (and a lowered cap could not carry `guide` itself). The message size is now fixed at 8 MiB in the slice: `bkbus_proto::WS_MESSAGE_BYTES`, recorded in 00's slice simplifications. 07a's export bound, 10b's server and client and `guide` use the constant; `Limits::ws_message_bytes`, the CLI reconnect and the duplicate `ownerMessageBytes` are gone. Test `ws_message_bytes_is_8_mib`.
2. **High · unit 03, accepted. JSON escaping was unaccounted for in the id bound.** 10b limits an `id` by its serialized token (as the response serializer writes it, quotes and escapes included) to 64 bytes, and 07a's bound uses the same serializer with a 64-byte token. Test `escaped_id_bound`.
3. **High · unit 03, accepted. `judge` contract.** 10a's interface list has the `&Limits` argument; the recorder holds an owned `Limits` clone and the snapshot `Arc`.
4. **High · unit 03, accepted. Notification checks had two stages.** 07c's step 0 has no notification size check; §10.4's action and `data` limits are 07b's step 9 only (`InvalidPayload`), live and in `judge`. 10a's `judging_codes` now expects a 70 000-character body to be `would-accept` and cut, and 5 KiB of `data` to be `invalid-payload`.
5. **High · later unit, pre-existing, accepted. The dry run skipped the wake key length.** 09's step 0 and `judge` share `check_wake_input` (payload size and the 128-character key). Tests `wake_key_128_ok_129_refused` (09) and `judge_wake_key_length` (07c).
6. **High · later unit, pre-existing, accepted. A member with no grant rows was bound to no shown content.** Every group member gets a `version` row carrying its content hash, compared like any row; a member activates only when it is approved. Tests `zero_request_member_needs_version_row`, `standalone_zero_request_proposal`.
7. **High · later unit, pre-existing, accepted. Empty groups and duplicate IDs.** Turn A requires at least one member; preparation refuses two members with one automation ID (`InvalidManifest`). Tests `empty_group_refused`, `group_duplicate_id_refused`.
8. **Medium · unit 03, accepted. The cursor test could not obtain its cursor.** It now issues a genuine cursor under prefix `"a\u0000"` and presents it under `"a"`; unit test `cursor_mac_input_is_injective` checks the HMAC input directly.
9. **Medium · unit 03, accepted (code). Status reasons shared one enum.** `SubscriptionInactiveReason` and `RequestInactiveReason` follow Appendix E's two sets. Test `status_reasons_are_per_field`.
10. **Medium · later unit, pre-existing, accepted. Two 10a tests contradicted 04 and 07a.** The window test proposes distinct content (`single_variant`); the supersession test proposes changed content and asserts the sibling stays pending and approvable.

Fixes: commit "03: Sol round 18 fixes".

## Round 19 dispositions

Target: `d608e14..e4612ab`. Sol confirmed the remaining round-18 fixes (judge and the owned limits, the one notification stage, the wake input check, empty and duplicate groups, the cursor tests, the split status reasons). Its report is `reviews/03-sol-round19.md`. Claude checked each finding: seven accepted, two deferred.

1. **High · unit 03, accepted. The version row was missing from the shared contract.** 00's `ShownHashes` defines it (approvable while the member is pending, counted by approval completeness, never in `AutomationStatus.rows`); 07a's fixture description includes it; 07a's tests now go through completeness (`not-permitted` without it, `stale` with a wrong hash); 10a's approval test expects it in `applied`.
2. **High · unit 03, accepted. The export bound used a serializer from a later crate.** 07a Task 7 adds `AutomationExport`, `RpcId` (`MAX_ID_TOKEN_BYTES = 64`) and `owner::encode_result` to `bkbus_proto::owner`; 07a's bound, 10a and 10b's server use them, and 10b's envelope decoder parses `id` through `RpcId`. 10a's owner-wire amendment states the id rule. `escaped_id_bound` uses NUL.
3. **High · unit 03, accepted. `bkbus-cli` could not name `BundleLimits`.** 00 lets `bkbus-cli` depend on `bkbus-manifest`; export verification uses `Bundle::from_files(..).hash()`, the bus's own hash.
4. **High · unit 03, accepted (code). `maxPerHour: 0` was refused.** §10.1 says only "at most 3 600". The validator accepts `0..=3600`; `max_per_hour_3601_rejected` accepts 0 and refuses 3601, -1 and 1.5; `entry_change_lower_max_per_hour_is_narrowing` covers 1 → 0. 09 adds `zero_max_per_hour_refuses_every_wake`.
5. **High · later unit, pre-existing, deferred to 07a.** `Limits.participants` and `Limits.automations` (200 each) are declared but no plan enforces them. Choosing the refusal code and where the count is taken (activation, registration) is 07a's; recorded in the handoff's open items.
6. **High · later unit, pre-existing, deferred to 10a/10b with round-17 finding 6.** A dry-run report can exceed one owner message (Sol measured 129 × 64 KiB publish payloads at 8.47 MB). Same design item as the full catalogue: bounded delivery of large owner responses.
7. **Medium · unit 03, accepted. The supersession test could not run as written.** It moves to `owner_approved.rs` (`dev-approval`), reads the superseded version by hash through the test store, and approves the sibling through `dev_decide`.
8. **Medium · unit 03, accepted. A single draft can exceed the message size with raised bundle limits.** 10b's request bound covers every draft command (test `single_draft_over_message_refused`); 10b, 08a and `guide` name `WS_MESSAGE_BYTES`.
9. **Medium · later unit, pre-existing, accepted. The decline test omitted `state`.** It sends `{kind, rowKey, state}` from the listed `shown`.

Fixes: commit "03: Sol round 19 fixes".

## Round 20 dispositions

Target: `e4612ab..0af836e`. Sol confirmed the version row in 00 and the fixture, the CLI's manifest dependency and shared bundle hash, and the `maxPerHour` code change; the deferred items stay deferred. Its report is `reviews/03-sol-round20.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted. A zero wake limit had no valid refusal.** `rate-limited` requires `retryAfterMs`, which no window can give at 0. 09's step 10(b) refuses with `policy-forbids` after the idempotency check (spec-gaps #71, implementation choice); 09's test re-registers with a changed label and the same version, and checks a fresh wake and a repeated key.
2. **High · unit 03, accepted. The shared encoder could not write errors.** `bkbus_proto::owner` has `encode_result` for successes and `encode_error(Option<&RpcId>, ..)` for errors (`"id": null` for an unreadable or refused id). `RpcId::decode` and `escaped_id_bound` move to 10b Task 2, the envelope task.
3. **High · later unit, pre-existing, accepted. `check` could clear a trigger request that proposal rejects.** 10a's check calls 07a's proposal step 2 function, `check_request`; §9.6's rule (no automation `trigger` on collect or pipe, whatever `triggerableBy` says) is in it once. Test `check_refuses_trigger_proposal_refuses`.
4. **Medium · unit 03, accepted. Approval retries omitted the version row.** 10a selects rows by member, kind and capability, never by index; every "all rows of a member" includes its version row; the decline test targets the changed `wake` row.
5. **Medium · unit 03, accepted. Helpers returned the wrong type.** `group`, `single` and `single_variant` return `ProposeParams`.
6. **Medium · unit 03, accepted. A literal 8 MiB in 10b Task 1.** It names `WS_MESSAGE_BYTES`; gap #59's title covers single drafts.
7. **Medium · later unit, pre-existing, accepted. Fixtures missing for `lupe-mail-js`.** 10a's approval tests register `taskflow`; the consent test builds its targets from the manifest IDs.

Fixes: commit "03: Sol round 20 fixes".

## Round 21 dispositions

Target: `0af836e..436607a`. Sol confirmed `check_request`, the version rows in the approval retries, the decline test, the Taskflow setup for groups, the helpers and `WS_MESSAGE_BYTES`. Its report is `reviews/03-sol-round21.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted. A zero wake limit departs from §13.7.** Gap #71 is now an amendment row: 09's Task 0 amendment states the `policy-forbids` exception. 09's test changes the manifest `version` label with the entry version kept, and starts from a delivered keyed wake so the retained key is exercised.
2. **High · unit 03, accepted. `encode_error` took only `BusError`.** It takes `RpcError` (`Protocol { code: ParseError | InvalidRequest | MethodNotFound | InvalidParams, message }` or `Bus(BusError)`); the id is kept whenever it was read and valid, `null` only for a parse error or an unreadable or refused id.
3. **High · unit 03, accepted (code). `collect.maxAnswerBytes: 0` was refused.** §6.3 sets only the upper bound. The validator accepts `0..=65 536`; `timeouts_default_bus_max` checks an explicit 0 is kept and shown, and 65 537 refused. Claude also checked the crate's other lower bounds. The spec states none for `schemaVersion`, an entry's `version`, or the timeouts, so their minimum of 1 is an implementation choice, now recorded as spec-gaps #72 (with the reasons); the launch and version-label lengths are non-empty strings.
4. **Medium · unit 03, accepted. The stale-target test still named row 1.** It derives the `wake` row's index from the listing, before and after the refresh.
5. **Medium · later unit, pre-existing, accepted. A participant cannot register an `observe` request.** The test seeds the pending `observe` row with a new `TestNode::seed_pending_request` (07a) and registers the `wake` request normally.
6. **Medium · later unit, pre-existing, accepted. 10a Task 2 proposed `agent-tasks` without Taskflow.** Its setup registers the `taskflow` fixture.
7. **Medium · later unit, pre-existing, accepted. 07a's group stale test expected one stale row.** Both members request `agent.run`, so both `wake` rows are stale; the retry approves every pending row of both members, version rows included.

Fixes: commit "03: Sol round 21 fixes".

## Round 22 dispositions

Target: `436607a..dde7eb8`. Sol confirmed `RpcError` and the encoders, `collect.maxAnswerBytes: 0` through policy and catalogue, the 10a and 07a test fixes, and found no spec contradiction in gap #72. Its report is `reviews/03-sol-round22.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted (code). Collision depended on capitalization.** The `confusable` key applied the skeleton before case folding, so `INVOICE` / `lnvoice` and `L1NUX` / `LINUX` passed. It is now skeleton(casefold(skeleton(uppercase(s)))); both keys are case-invariant, and `folded` still catches lowercase confusables (`rn` / `m`). The store keeps its two columns. Tests: `skeleton_folds_confusables` checks every pair of six variants of Invoice, `rnail` / `MAIL` and Cyrillic small te; `reserved_names` adds `L1NUX`, `Llnux`, `0wner`. Reserved names, pairing, renames and automation names all go through `name_keys`.
2. **Medium · unit 03, accepted, by changing gap #71's code.** A zero limit is a rate limit; with `policy-forbids` a handler ending on it counted against the breaker. 09 now refuses with `rate-limited` **without** `retryAfterMs`, which §8.6 treats as refused downstream; the amendment states the one exception to §13.7's `retryAfterMs` rule.
3. **Medium · unit 03, accepted. The dry run accepted a zero-cap wake.** `judge` reports a declared `maxPerHour: 0` as `rate-limited` (static, whatever the window holds) and still ignores window usage; gap #30 says so. Test `judge_zero_max_per_hour`, beside the exhausted-window case.
4. **Medium · unit 03, accepted. The zero-cap test ran before idempotency existed.** It moves to Task 3's `wake_limits` and asserts the repeat returns the original `wakeId` with no second delivery or rate charge.
5. **Medium · unit 03, accepted. `seed_pending_request` could not describe a derived row.** It is `seed_pending_subscription(grantee, listener_id, topic, view, fields)`, building the crate-private `DerivedRequest::Subscription` and storing it through the normal request-key path, then publishing the snapshot.
6. **Medium · later unit, pre-existing, accepted. The compile-race test missed `agent-tasks`' stale `wake` row.** Its shares change from 10 each to 20 alone; the test asserts that row stale too and retries from the refreshed listing.
7. **Medium · later unit, pre-existing, accepted. 10b's socket test hard-coded `[1]`.** It looks the row up by member and capability, and the re-registration carries a fresh manifest label.

Fixes: commit "03: Sol round 22 fixes".

## Round 23 dispositions

Target: `dde7eb8..bab946e`. Sol confirmed the zero-cap test in Task 3, `seed_pending_subscription`, the compile-race test and the socket stale test. Its report is `reviews/03-sol-round23.md`. Claude checked each finding. All eight are accepted.

1. **High · unit 03, accepted (code). Round 22's key lost a UTS #39 match.** `ſile` and `file` share a skeleton, but uppercasing first turns `ſ` into `S`. `NameKeys` now has three keys (`folded`, `confusable` as before round 22, and `upper`), colliding when any is equal, so every match of each earlier version is kept; 04 adds the `name_upper` column and index, and `name_key_owners` queries it. Spec-gaps #73 records the definition and why the relation cannot be transitive (`sile` / `file` must not collide). Test: `ſile` / `file` collide, `sile` / `file` do not, beside the round-22 cases.
2. **High · later unit, pre-existing, accepted. Registration without a bundle.** 07a's preparation uses `Bundle::default()` when `bundle_b64` is absent. Test `register_without_bundle`.
3. **High · later unit, pre-existing, accepted. A revision left its dropped topics live.** Activation sends every topic the new version no longer declares through registration's dropped-topic path in the same transaction. Test `revision_dropping_topic_removes_it`.
4. **Medium · unit 03, accepted. `check_rate` still promised a retry time for a zero cap.** It checks a zero cap or share first and refuses without `data` and without a window call; the retry time is for positive caps only.
5. **Medium · unit 03, accepted. The Appendix E amendment text, 00 and 10a still excluded the zero-cap check.** All three state the one static exception (after authorization and payload validation; an exhausted window stays `would-accept`).
6. **Medium · unit 03, accepted (code). A Unicode Path extra field could replace a CP437 header name.** The pinned `zip` swaps the field's UTF-8 name into `name_raw()`. `Bundle::from_zip` refuses any entry carrying a Unicode Path field (local and central headers agree on it); gap #68 says so. Test `zip_unicode_path_field_refused` (CP437 `caf\x82.txt` with a matching `café.txt` field, and a field repeating a UTF-8 name); it fails without the check.
7. **Medium · unit 03, accepted. 10a's narrowing reused the fixture label.** A shared helper, `narrow_task_create`, re-registers with a fresh manifest label, keeps the entry version and asserts success.
8. **Medium · unit 03, accepted. The local-name CLI test ran before its binaries existed.** Task 3 tests it over the owner socket; Task 5's `dev_cli.rs` adds the end-to-end CLI case.

Fixes: commit "03: Sol round 23 fixes".

## Round 24 dispositions

Target: `bab946e..dd8227f`. Sol confirmed the empty-bundle registration, `check_rate`'s zero branch, the Unicode Path refusal and `narrow_task_create`. Its report is `reviews/03-sol-round24.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted (code). Comparing key *k* only with key *k* still leaked.** `ſILE` and `file` shared no corresponding key. `NameKeys` is now a set: `skeleton(casefold(s))` and `skeleton(casefold(skeleton(t)))` for each case form `t` (as written, lowercase, uppercase, folded); names collide when the sets share any key. It contains every key each earlier version used, so no earlier match is lost, and every case variant shares three of its keys. 04 stores the keys as rows of a `name_keys` table (indexed on `key`) instead of per-key columns; `name_key_owners` is one `key IN (…)` query. Gap #73 and 00 are updated. Tests: `ſILE`, `ſiLE`, `ſIle` collide with `file` and `FILE`; `SILE` / `file` and `Sile` / `FILE` do not.
2. **High · unit 03, accepted. A group row could be approved against a topic a sibling's revision removes.** Within a group, names under another pending member's prefix resolve from that member's pending declarations (the activation's projection) for listing and both rechecks, and from the snapshot once it is declined or superseded. Test `group_row_on_topic_dropped_by_sibling`.
3. **High · later unit, pre-existing, accepted. A removed topic re-declared at its old version.** §6.5: the version increases "also across removal". The shared topic-install check refuses a re-declaration after removal unless its version is above the highest recorded, even with an identical contract (rollback is M2). Test `redeclared_topic_needs_higher_version`.
4. **Medium · unit 03, accepted. The automation drop path skipped request re-evaluation and `grantsChanged`.** Activation applies steps 11 and 12's effects for the dropped topics; the removal test checks a connected grantee's `grantsChanged` and a pending request's re-evaluation.
5. **Medium · unit 03, accepted. The zero-cap rule text conflicted.** 07c's amendment text and 10a's summary both place the check after authorization and payload validation, and "within limits" names it; the guide and help sentence mentions it.
6. **Medium · unit 03, accepted. The local-name socket test still needed Task 5.** It runs in Task 3's `dev_socket.rs` on `bkbus_owner::serve`.
7. **Low · unit 03, accepted. A stale `TooLarge` in a 07a test.** It expects `InvalidBundle`.

Fixes: commit "03: Sol round 24 fixes".

## Round 25 dispositions

Target: `dd8227f..c139282`. Sol confirmed the removal re-declaration guard, the drop path's effects, the zero-cap text, the local-name socket test and the `InvalidBundle` test. Its report is `reviews/03-sol-round25.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted (code), by replacing the keys.** Whole-string keys cannot cover a name that mixes cases (`тaſile` meets `Tafile` only with `Т` uppercase and `ſ` kept). `NameKeys` now holds, per character after NFD, the pieces `skeleton(casefold(skeleton(v)))` over the character's case forms; `collides` tests whether the two names' automata share a string (a search over state pairs). This includes every whole-string form, so no earlier match is lost, and it keeps `sile` / `file` apart. As the relation is pairwise, 04 drops the `name_keys` table: `name_key_owners` reads every shown name (at most a few hundred) and tests each, and the writers no longer take keys. 00, 03 Task 3 (which now points at 00's contract) and gap #73 are updated. Tests: `Тaſile`, `тaſile`, `тAſILE` collide with `Tafile` in both directions; `Tasile` does not.
2. **High · unit 03, accepted. Admission refused what the projection test expected to list.** Admission resolves a sibling's target from the snapshot (installed and permitted → admitted; missing everywhere → refused at once); listing and the rechecks use the projection.
3. **High · unit 03, accepted. A grant on a sibling's revised topic recorded the old version.** Turn C installs every activating member's topics first, then builds grants against the turn's staged state, then reconciles earlier grants against the final topic set. Test `group_grant_on_revised_sibling_topic`, both member orders.
4. **High · later unit, pre-existing, accepted. A fresh label could roll a live topic back.** Every version transition needs a version above the highest recorded, even for a recorded identical contract; only the active version may repeat. Test `live_version_cannot_roll_back`.
5. **Medium · later unit, pre-existing, accepted. Proposal validation skipped field membership.** `check_request` checks that a subscription's `fields` belong to its view, for proposal, `check` and the rechecks. Test `subscription_field_outside_view_refused`.
6. **Medium · unit 03, accepted. Activation's effects covered only dropped topics.** They apply to every own topic that appeared, changed version or was removed. Tests `waiting_request_approvable_on_first_declaration`, `version_change_sends_grants_changed`.
7. **Low · unit 03, accepted. 03 Task 3 named the old two keys.** It points at 00's contract.

Fixes: commit "03: Sol round 25 fixes".

## Round 26 dispositions

Target: `c139282..5499179`. Sol confirmed the `тaſile` fix, the sibling-drop admission, the rollback rule, activation's effects and 04's keyless lookup. Its report is `reviews/03-sol-round26.md`. Claude checked each finding. All eight are accepted.

1. **High · unit 03, accepted (code). Combining marks reordered across characters.** A skeleton can change a mark's combining class (cedilla to comma below), and canonical ordering then moves it, so per-character pieces missed `Ç\u031B` / `c\u031B\u0326`. Pieces are now computed per unit, a starter with the combining marks after it (ordering never crosses a starter), over every combination of the unit's case forms (capped at 256, then whole-unit forms). Gap #73 says so. Test: that pair, both directions; it fails without units.
2. **High · unit 03, accepted. Admission refused requests a sibling's draft makes valid.** A request on a sibling's prefix is admitted when either the installed target or the sibling's projected declaration permits it, refused only when neither does. Tests `group_request_on_sibling_first_declaration`, `group_request_permitted_only_by_sibling_v2`.
3. **High · unit 03, accepted. Turn C could suspend a grant it had just approved.** Turn C is one ordered recipe: stage topic changes; write decided grants (each replacing the grantee's earlier grant for that request key); `contract_check` only surviving grants the decision did not replace; then the topic-change effects. The regression starts with B holding the v1 grant. (Round 25's insertion had also left the drop-path details attached to the wrong clause; the rewrite fixes that.)
4. **High · later unit, pre-existing, accepted. Proposals did not store their bundles.** Step 5 calls `put_bundle` in the same transaction. Test `proposal_survives_reopen_then_exports`.
5. **High · later unit, pre-existing, accepted. Proposals bypassed `pending_per_grantee`.** Each member's derived capability requests (version row excluded) are counted. Test `proposal_64_requests_ok_65_refused`.
6. **High · later unit, pre-existing, accepted. A dispatch subscription could carry `band`.** `DerivedRequest::Subscription` carries `band`, and `check_request` refuses it on a dispatch topic (own topics included). Test `dispatch_subscription_with_band_refused`.
7. **Medium · unit 03, accepted. 10a's check had its own subscription check.** It routes subscriptions through `check_request`, then adds its version diagnostics.
8. **Medium · later unit, pre-existing, accepted. `unregister` skipped re-evaluation and `grantsChanged`.** It applies steps 11 and 12's effects. Test `unregister_reevaluates_and_notifies`.

Fixes: commit "03: Sol round 26 fixes".

## Automated security review after round 26

The commit security review flagged `unit_forms`' fallback (medium): past 256 case-form combinations a unit fell back to four whole-unit forms, comparing fewer forms than the rule promises, so a name could stack case-variant marks to slip past the uniqueness and reserved-name checks. Accepted. The fallback is gone: such a unit marks the name `overlong`, and an overlong name collides with every name (as amended in round 27 #2: it also counts as reserved, so it is refused at pairing and for automations). Gap #73 says so. Test: `Notes` with twelve U+0345 marks collides with an unrelated name and is reserved. Commit "03: name check fails closed on over-long units".

## Round 27 dispositions

Target: `5499179..ab73460`, and the follow-up `05a1891`. Sol confirmed the cedilla-and-horn pair, admission against installed or projected contracts, the stored proposal bundles, 10a's shared subscription check and unregister's effects. Its report is `reviews/03-sol-round27.md`. Claude checked each finding. All nine are accepted.

1. **High · unit 03, accepted (code). A starter the skeleton deletes split a unit.** `Ç\u034F\u031B` / `c\u031B\u0326`: U+034F has combining class 0 but its skeleton is empty, so the marks around it still reorder. A character now starts a unit only if it stays a starter after mapping (every case form's piece non-empty and beginning with a starter); otherwise it joins the unit before it. Gap #73 says so. Test: the pair, both directions; it fails under the old boundary.
2. **High · unit 03, accepted. The over-long rule cut off pairing's local-name path.** Rather than a third result, the plan makes the choice explicit: an unanalysable name is refused like a reserved name at pairing and for automations (08b step 3, gap #73), because its collisions cannot be computed; the local-name path is for computed collisions. The security-review entry above is amended to match.
3. **High · unit 03, accepted. The proposal cap counted implicit subscriptions.** It counts only requests that need consent (not `Implicit`, not the `version` row). Test `own_topic_subscriptions_not_counted`.
4. **High · unit 03, accepted. Turn C gave no hook for a topic version change.** Step (1) calls `on_topic_version(topic, Some(new))` for each changed own topic; the sibling-revision test asserts B's queued v1 event is dropped.
5. **Medium · unit 03, accepted. Supersession promised approvable siblings.** Remaining members stay pending and their rows' eligibility is recomputed. Test `supersession_recomputes_sibling_rows`.
6. **Medium · unit 03, accepted. `derive_requests` had no `band` source.** It derives from the submitted `bkbus_proto::Subscription` (with `band`) before storage, for proposal, `check` and the rechecks.
7. **Medium · unit 03, accepted. Stored proposal bundles were never released.** Decline, supersession and activation (for the previous active version) call `release_bundle`, which keeps shared bundles. Test `declined_proposal_bundle_released`.
8. **Medium · later unit, pre-existing, accepted. `unregister` left the active bundle.** It releases it in the same transaction. Tests for the last-reference and shared cases.
9. **Medium · later unit, pre-existing, accepted. A lowered share in a group approval sent no `grantsChanged`.** Turn C queues it for every grantee whose grants changed in the turn, lowered shares included. Test `group_lowering_share_notifies`.

Fixes: commit "03: Sol round 27 fixes".

## Round 28 dispositions

Target: `ab73460..5b94903`. Sol confirmed the mapped-starter boundary, the over-long refusal at pairing, Turn C's hooks and notifications, and unregister's bundle release; for the first time in seven rounds it found nothing new in the name check. Its report is `reviews/03-sol-round28.md`. Claude checked each finding. All eight are accepted.

1. **High · unit 03, accepted. `derive_requests` lost the listener ID and `reason`.** It takes `(listener ID, Subscription)` pairs; `DerivedRequest::Subscription` carries `reason` through storage, both rechecks and the grant.
2. **High · unit 03, accepted. An explicit `trigger` on the draft's own topic counted toward the cap.** The ownership rule (own-topic subscriptions and explicit `trigger` on an own dispatch topic are `Implicit`) runs before counting. Test `own_topic_requests_not_counted` covers both.
3. **High · later unit, pre-existing, accepted. An active automation's suspended grant had no re-approval row.** Activation stores the automation's derived requests; `dev_requests` lists one `Consent` request per active automation as for participants, bound to its installed content hash. Test `active_automation_suspended_grant_reapproved`.
4. **Medium · unit 03, accepted. 07a's regression needed 07b's queue.** 07a asserts the hook call; 07b's `new_topic_version_drops_old_events` adds the group-activation case where only `on_topic_version` can drop the event.
5. **Medium · unit 03, accepted. Bundle cleanup gaps.** No `put_bundle` for a member stored declined at once; activation releases the old bundle after switching `active_content_hash`.
6. **Medium · unit 03, accepted. Gap #47 still said "approvable".** It says the rows' eligibility is recomputed; the older supersession test uses independent members.
7. **Medium · later unit, pre-existing, accepted. A reverted name left its rename open.** A `name` equal to the approved one clears the pending name. Test `reverted_name_clears_pending_rename`.
8. **Low · unit 03, accepted. 00 still described per-character pieces.** It points at gap #73's units and fail-closed cap.

Fixes: commit "03: Sol round 28 fixes".

## Round 29 dispositions

Target: `5b94903..c5a0927`. Sol confirmed listener-ID propagation, implicit own triggers, both bundle-cleanup cases, gap #47, reverted renames and 00's wording; no finding in the crates, fixtures or 0008. Its report is `reviews/03-sol-round29.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. The submitted reason had no stable home.** 04's `requests` row gets `submitted_reason` (written only from the manifest or draft), separate from the state `reason`; the consent row, rechecks and grant read it. Test `submitted_reason_survives_restart_and_state_change`.
2. **High · unit 03, accepted. A participant's explicit self-wake counted toward the cap.** The ownership rule also makes an explicit `wake` on the grantee's own entry `Implicit` (entries in the incoming manifest included), before counting, at registration and proposal. Test `own_wake_request_not_counted`.
3. **High · unit 03, accepted. Re-approval could restore a grant the policy now forbids.** A row's `approvable` comes from resolving the stored request against the current target and policy, when listing and again at approval. Tests `suspended_grant_reapproved_when_still_permitted`, `suspended_grant_forbidden_after_policy_narrows`.
4. **Medium · unit 03, accepted. 07a's activation tests published before 07b exists.** 07a checks the snapshot, grants, notifications and hooks; 07b's `new_topic_version_drops_old_events` runs the live publishes.
5. **Medium · later unit, pre-existing, accepted. The view-hash test ignored M1's suspension.** It confirms the suspension, re-approves with `seed_grant`, then checks delivery of v2 envelopes.
6. **Medium · later unit, pre-existing, accepted. The catalogue test compared an enum to a string.** It compares `TriggerableBy::PublisherOnly` and finds TaskTray by ID.

Fixes: commit "03: Sol round 29 fixes".

## Round 30 dispositions

Target: `c5a0927..b152f68`. Sol confirmed the submitted-reason storage, the view-hash test and the typed catalogue assertion. Its report is `reviews/03-sol-round30.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted. Re-approval used a narrower view predicate than dispatch.** Listing and approval use 07b step 6's predicate (the named view or `full`). Tests: `["headers", "full"]` → `["full"]` stays re-approvable; → `[]` is forbidden.
2. **High · unit 03, accepted. The ownership rule read installed entries.** `derive_requests` takes `OwnObjects`, the incoming manifest's or draft's complete own topics and entries; registration derives once, counts that result and stores the same dispositions. Tests `own_wake_request_not_counted` (an entry declared for the first time), `dropped_own_entry_wake_counts`.
3. **High · unit 03, accepted (code). Repeated versions were refused.** The spec and 03's plan require only non-empty lists of versions ≥ 1; the uniqueness check was an addition of Claude's. `schemaVersions` and `entryVersions` accept repeats (kept as submitted for the content hash); 03's plan says so. Tests: `[1, 1]` in a subscription and in a `wake` request are accepted.
4. **Medium · unit 03, accepted. B's live publish needs hosted `act.publish`.** The assertions move to 07b Task 5 (`revised_and_dropped_own_topic_live`), with an admitted invocation and an explicit `trigger` grant; Task 4 keeps the queue assertion.
5. **Medium · unit 03, accepted. The submitted-reason test had no runnable home.** It is in Task 5's `approval.rs`; `seed_pending_subscription` takes the reason.
6. **Medium · later unit, pre-existing, accepted. The notify-only test's request had no reason.** It has one.
7. **Medium · later unit, pre-existing, accepted. 10a restated decision ordering wrongly.** 10a forwards the decision and defers comparison, ordering and eligibility to 07a (eligibility for approvals only).

Fixes: commit "03: Sol round 30 fixes".

## Round 31 dispositions

Target: `b152f68..fb3879f`. Sol confirmed the repeated-version fix (arrays kept for hashing), the 07b Task 5 live test, the notify-only reason and 10a's forwarding; no finding in the crates, fixtures or 0008. Its report is `reviews/03-sol-round31.md`. Claude checked each finding. All five are accepted.

1. **High · unit 03, accepted. Re-approval could offer a deleted view.** The stored request is first resolved against the current version (named view still declared, requested fields in it; otherwise `WaitingObject` with no projection), then the view-or-`full` predicate applies. Test `suspended_grant_on_deleted_view_not_reapprovable`.
2. **Medium · unit 03, accepted. Registration still derived twice.** Step 7 derives once against the incoming `OwnObjects` and counts; step 11 persists those consent rows (no `Implicit` ones); the two cap tests run in Task 4 through `Session::register`.
3. **Medium · unit 03, accepted. 10a's helper call lacked the new `reason` argument.** It passes one.
4. **Medium · later unit, pre-existing, accepted. The removed-target test had no topic to observe.** A test participant declares `ping`, the `observe` row is seeded, and the publisher re-registers without it under a fresh label.
5. **Low · later unit, pre-existing, accepted. The summary test assumed TaskTray first.** It selects TaskTray by ID.

Fixes: commit "03: Sol round 31 fixes".

## Round 32 dispositions

Target: `fb3879f..c9e430b`. Sol confirmed the view-and-field resolution before the predicate, registration's single derivation, and the three test fixes; no finding in the crates, fixtures or 0008. Its report is `reviews/03-sol-round32.md`. Claude checked each finding. All five are accepted.

1. **High · unit 03, accepted. The registration cap counted requests carried grants cover.** The cap counts only rows that would be stored `Pending`, `WaitingObject` or `Forbidden` after resolving carried grants and declines (§13.7 is about pending requests). Test `carried_grants_not_counted`.
2. **High · unit 03, accepted. A dropped request came back for approval.** Step 11 replaces the request set atomically: rows the new manifest no longer derives are deleted with their declines, and their grants are revoked without the revocation's re-offer. Automation activation uses the same rule. Test `dropped_request_not_reoffered`.
3. **High · unit 03, accepted. The CLI would hash different files from the fixture rule.** Claude confirmed that the automation fixture directories hold `expected.json`, which the bundle rule excludes. 11's `fx(name)` stages the bundle-rule files into a fresh directory and the test asserts the returned `contentHash` against `expected.json`.
4. **High · later unit, pre-existing, accepted. A removed-then-restored entry skipped the schema check.** `Incompatible` and 00/07b's step-8 exception apply to a suspended `wake` grant whatever the suspension reason once the entry is active again. Tests `restored_entry_new_schema_incompatible` (07a), `step8_restored_entry_incompatible` (07b).
5. **Medium · later unit, pre-existing, accepted. The status test compared enums to strings.** It uses `AutomationState::Proposed` and `catalogue::RowState::Pending`.

Fixes: commit "03: Sol round 32 fixes".

## Round 33 dispositions

Target: `c9e430b..de9588a`. Sol confirmed the resolved-row cap, the atomic request replacement, `fx` staging for §17.1 and the status test's enums; no finding in the crates, fixtures or 0008. Its report is `reviews/03-sol-round33.md`. Claude checked each finding. All seven are accepted; #2 is resolved by an explicit rule (gap #74) rather than a new queue state.

1. **High · unit 03, accepted. Dropping a request erased its decline.** Obsolete request rows are deleted but their `request_declines` stay until they expire (§11.3). Test `dropped_and_readded_decline_still_suppressed`.
2. **High · unit 03, accepted (as gap #74). Revocation could push the queue past 64.** Claude's reading: §13.7's cap bounds what a grantee submits; a request the owner's revocation or an expiry returns is listed even past the cap, bounded by the grants the owner approved, and the grantee's next submission counts all of them. A hidden overflow state would add a fourth place requests can sit for no protective gain. Test `revoked_request_returns_past_full_queue`.
3. **High · unit 03, accepted. 11 Task 6 still copied whole fixture directories.** Sol verified the hash change. `writeAutomation` goes through `fx()` and asserts `expected.json`, for both `starred-to-task` and the probe.
4. **Medium · unit 03, accepted. 00 and 07b still enumerated suspension reasons.** All three places state the reason-independent rule; 07b's test expects step 8 for an incompatible request under any suspension reason and step 7 for a compatible one.
5. **High · later unit, pre-existing, accepted. A revoked incompatible grant made its request approvable.** `Incompatible` covers a `wake` request with no grant whose explicit `entryVersions` share no schema hash with the active entry. Test `revoked_incompatible_grant_request_stays_incompatible`.
6. **High · later unit, pre-existing, accepted. Removal suspensions never ended.** Tick deletes a `removed` suspension past `suspended_until_ms` while the target is absent; until then restoration and `wake_allocation` ignore it. Tests `removal_suspension_expires_after_30_days`, `late_restore_ignores_expired_removal_suspension`.
7. **Medium · later unit, pre-existing, accepted. A decline marked every row declined.** The version's decline is recorded in `automation_versions.state`; only the named rows become `Declined`. Test `decline_identifies_row_in_status`.

Fixes: commit "03: Sol round 33 fixes".

## Round 34 dispositions

Target: `de9588a..ae97029`. Sol confirmed kept declines, `fx()` for both §17.4 fixtures, per-row decline status and the reason-independent wake rule; no finding in the crates, fixtures or 0008 (all 11 frozen hash files recomputed). Its report is `reviews/03-sol-round34.md`. Claude checked each finding. All seven are accepted.

1. **High · unit 03, accepted. Gap #74 let the queue exceed 64.** Revised: revocation and expiry stay immediate and the request is kept, but `dev_requests` lists at most `pending_per_grantee` open rows per grantee (oldest first); a kept request is listed as a slot opens. Test `revoked_request_waits_for_a_slot`.
2. **High · unit 03, accepted. `wake_request_compatible` required a grant.** It takes `Option<&GrantView>`; explicit versions are compared regardless, an omitted list uses the grant's recorded version or, with no grant, the active one. Two grantless tests.
3. **High · unit 03, accepted. A late re-declaration could keep an overdue removal grant.** A late re-declaration deletes overdue `removed` grants before reactivating the target; a timely one clears `suspended_until_ms` and keeps the grant for review. Tests for both, including the original grantee's view.
4. **High · later unit, pre-existing, accepted. Default `dev approve` sent a declined member's rows.** The CLI's default and the TS driver skip declined members; the router's completeness check is unchanged. Test `approve_after_declining_a_member`.
5. **Medium · unit 03, accepted. Expiry precedence at step 7.** The step-8 exception needs an unexpired grant (00, 07b). Test at 1 ms before and at `expiresAt`.
6. **Medium · later unit, pre-existing, accepted. Declines had no expiry transition.** Tick deletes declines past 30 days and re-resolves still-submitted requests; the test runs across a store reopen.
7. **Medium · unit 03, accepted. §17.4 discarded the hash.** Both proposals assert `proposals[0].contentHash` against the source fixture's `expected.json` (`expectedHash`).

Fixes: commit "03: Sol round 34 fixes".

## Round 35 dispositions

Target: `ae97029..2c2e4d6`. Sol confirmed the optional-grant compatibility rule, the step-8 expiry boundary, the default approve rows and the timely re-declaration; the frozen hashes and 0008 are unchanged. Its report is `reviews/03-sol-round35.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. Gap #74's listing cap still stored 65 pending rows.** Replaced by a `Deferred` request state (04): a request revocation, expiry, decline expiry or a returning target would reopen past the cap is kept but not open; the oldest are promoted as the open count drops. Test `revoked_request_deferred_then_promoted`.
2. **High · unit 03, accepted. The listing cap could hide a required row.** With #1 the listing is no longer capped; an automation's `version` row is never counted or deferred. Test `proposal_64_requests_listed_and_activated`.
3. **High · unit 03, accepted. Deleting an overdue removal grant stranded its request in `Approved`.** Tick's deletion makes the request `WaitingObject`; a late re-declaration re-resolves it against the new contract. Tests in both orders.
4. **High · unit 03, accepted (code). Versions had a 32-bit ceiling.** The spec types versions as JSON numbers within its integer profile (≤ 2^53 − 1). `bkbus_types::ContractVersion = u64` now types every schema and entry version in `bkbus-types` and `bkbus-proto` (manifest, contract, grant, catalogue, envelope, wire), and the plans' store, router and wake interfaces use it. Protocol versions (`hello`), counters and `maxPerHour` stay `u32`. Test `versions_above_32_bits_accepted` (2^32 and 2^53 − 1 for a schema version, an entry version and `entryVersions`); without the change it does not compile. Fixture hashes are unchanged.
5. **Medium · later unit, pre-existing, accepted. Decline expiry had no Tick path.** `prune_request_declines` returns the deleted keys; Tick re-resolves surviving requests in the same transaction; the restart regression is in Task 6's lifecycle tests.
6. **Medium · unit 03, accepted. Hash checks in 11 were comments.** §17.1's setup asserts each proposal with an `expected.json` (matched by ID); the probe test asserts its hash in code.

Fixes: commit "03: Sol round 35 fixes".

## Round 36 dispositions

Target: `2c2e4d6..445cfc2`. Sol confirmed the Rust widening was complete and the 64-plus-`version` listing; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round36.md`. Claude checked each finding. All seven are accepted; #4 and #5 are resolved by reversing round 35's widening.

1. **High · unit 03, accepted. Tick's removal expiry wrote a 65th open request.** One function, `reopen_request`, resolves every reopened request and stores `Deferred` at the cap; revocation, expiry, decline expiry, removal-grant deletion, `reevaluate_waiting` and promotion all call it. Test `removal_expiry_at_cap_defers`.
2. **High · unit 03, accepted. An automation's installed version and its draft had separate budgets.** Proposal admission counts the draft's consent rows plus the grantee's open and deferred requests of its installed version; later reopens past that budget defer.
3. **High · unit 03, accepted. Activation skipped the restoration deadline rules.** `install_topics`/`install_entries` own the rule (delete overdue removal grants, clear the deadline on timely ones), so registration and activation share it. Tests for automation restoration before and after the deadline.
4–5. **High · unit 03, accepted, resolved by a cap. Interfaces and the hosted WIT were still `u32`.** Claude checked the spec: Appendix D.1's normative WIT types `schema-version` as `u32` in the envelope and `act.publish`. Widening the WIT would amend the spec for versions no real topic reaches; the spec-consistent reading is that versions are at most `u32::MAX`. `ContractVersion` is now `u32`; manifests and drafts refuse a larger version (`invalid-manifest`); gap #72 records the bound; 03's plan states it; 04, 07a and 07b's remaining interfaces use the `ContractVersion` name. Tests `versions_capped_at_u32` (`u32::MAX` accepted, `u32::MAX + 1` refused as a schema version, an entry version and in `entryVersions`) and a subscription `schemaVersions` case. This supersedes round 35 #4's `u64`.
6. **Medium · later unit, pre-existing, accepted. Decisions did not update the request row.** The decision transaction sets `Approved` or `Declined` with `set_request_state` and promotes deferred requests; Task 1's Tick runs Task 6's list.
7. **Medium · unit 03, accepted. Hash assertions had gaps.** §17.1 asserts the exact ID set and each expected hash by ID (only the Rust build exempt); the probe test has its own setup and executable approval and publish steps.

Fixes: commit "03: Sol round 36 fixes".

## Round 37 dispositions

Target: `445cfc2..a4f8cff`. Sol confirmed the shared restoration rule, the decision state writes, the installed `ContractVersion` matching the WIT, and 11's §17.1 checks and fresh probe; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round37.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. `reopen_request` could defer a row that already held a slot.** Capacity is checked only when a transition adds an open slot (from `Approved`, `Declined` or `Deferred`); a `WaitingObject` row whose target appears keeps its slot. Test `waiting_row_at_cap_becomes_pending`.
2. **High · unit 03, accepted. A suspension's review row bypassed the budget.** The suspension stays immediate; its `SuspendedForReview` row counts as an open slot and is listed only once one frees. Test `suspension_review_row_waits_when_budget_full`.
3. **High · unit 03, accepted (code). The cap turned a version mismatch into `-32602`.** Installed versions stay `ContractVersion` (`u32`, the WIT's type). Versions a caller names in a request are `bkbus_types::RequestedVersion` (`i64`, any JSON-profile integer) in `PublishParams`, `CollectParams`, `PipeParams` and `WakeParams`, so they decode and reach step 8 after the grant check; 07b's `Op`, `entry_version_accepted`, 00/07a's `WakeRequest` and 09's `WakeRec` use it. Tests `requested_versions_cover_json_integers` (2^32, 2^53 − 1, 0, −1 decode in all four) and 08b's socket tests for the granted mismatch and the grant-check ordering.
4. **Medium · unit 03, accepted. Freed draft reservations did not promote deferred rows.** Every proposal state change (decline, supersession, activation) recomputes the open count, with reservations only for pending members, and promotes in the same transaction; activation stores the approved rows as `Approved`. Test `declined_draft_frees_slots_for_deferred`.
5. **Medium · unit 03, accepted. The §17.4 selectors used an unspecified `grantee`.** Both select the one `automation-group` request whose rows name the member, asserting exactly one.
6. **Medium · later unit, pre-existing, accepted. Example edits were not audited by topic.** `install_topics` updates changed examples under an unchanged contract and audits `topic.examples-changed`, for participants and automations. Test `example_only_edit_audited`.

Fixes: commit "03: Sol round 37 fixes".

## Round 38 dispositions

Target: `a4f8cff..b25f261`. Sol confirmed the slot-adding rule, promotion after proposal changes, `Approved` rows on activation, the §17.4 selectors, and `RequestedVersion` through all four params, 07b's `Op`, `WakeRequest` and 09; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round38.md`. Claude checked each finding. All five are accepted.

1. **High · unit 03, accepted. The ungranted socket test expected `not-permitted`.** §11.5 masks a stranger's call as `not-granted` (`-32010`). The 08b test expects that.
2. **High · unit 03, accepted. Review rows were admitted only in the listing.** A new stored request state `Review` (04): every suspension, whatever its reason or display (`SuspendedForReview` or `Incompatible`), reopens the request as `Review` through `reopen_request`, or `Deferred` at the cap; counting, listing, decisions and promotion read it. Tests for a widening, a schema change and a timely restoration at the cap.
3. **Medium · unit 03, accepted. The wake socket cases ran against `StubWakes`.** 08b keeps the `publish` cases; 09's `wake_api.rs` has `wire_wake_oversized_entry_version` with real `Wakes`.
4. **Medium · unit 03, accepted. Examples were audited only under an unchanged contract.** They are compared with the previous active version's independently of the contract hash. Test `version_bump_with_new_examples_audited`.
5. **Medium · later unit, pre-existing, accepted. The install audit had no changed files.** `manifest.installed` carries `changedFiles {added, changed, removed}` from the old and new path-hash maps, computed before the old bundle is released. Test `install_audit_lists_changed_files`.

Fixes: commit "03: Sol round 38 fixes".

## Round 39 dispositions

Target: `b25f261..9e88b66`. Sol confirmed the masked `not-granted` test, the wake socket cases in 09, the independent example comparison and `changedFiles`; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round39.md`. Claude checked each finding. All four are accepted.

1. **High · unit 03, accepted. Registration did not count `Review` rows.** One predicate, `RequestState::is_open()` (04: `Pending`, `WaitingObject`, `Forbidden`, `Review`), serves registration, proposal admission, `reopen_request`, promotion and listing; registration counts the requests open after the install plus deferred ones. Gap #74 names the predicate. Test `reregister_at_cap_counts_review`.
2. **High · unit 03, accepted. A second suspension reopened a declined request.** A suspension leaves a request with an unexpired decline `Declined`; at the decline's expiry Tick resolves it against the current target and the surviving suspended grant. Test `second_suspension_keeps_decline`.
3. **Medium · later unit, pre-existing, accepted. A malformed `manifest.id` was an identity mismatch.** Step 4 checks presence, type and `ParticipantId` grammar first (`InvalidManifest`), then compares. Test `malformed_manifest_id_is_invalid_manifest`.
4. **Medium · later unit, pre-existing, accepted. 00 said contract changes fail in-flight wakes.** It now matches 09 and gap #56: held and re-offer-pending wakes fail; a sent delivery finishes.

Fixes: commit "03: Sol round 39 fixes".

## Round 40 dispositions

Target: `9e88b66..a709860`. Sol confirmed registration's count of `Review` and `Deferred` rows, the manifest-ID check and 00's wake rule; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round40.md`. Claude checked each finding. All four are accepted.

1. **High · unit 03, accepted. Revocation or expiry of a suspended grant bypassed a live decline.** `reopen_request` checks the stored decline first, for every caller, before resolving the target or allocating a slot. Tests for revocation and expiry after a review decline, each offered once the decline expires.
2. **High · later unit, pre-existing, accepted. An expired grant lowered a new waker's share.** `wake_allocation` counts only unexpired grants by the authorization cutoff, displayed and committed alike. Test `approval_at_expiry_before_tick_gets_full_share`.
3. **Medium · later unit, pre-existing, accepted. A close could exceed the 32-wake backlog.** The close path caps re-offers at the backlog; an attempt beyond it is finalled `ConnectionLost` at once (key kept), using the existing final rather than a new one. Test `close_with_33_unacked_caps_reoffers`.
4. **Medium · later unit, pre-existing, accepted. A close after a contract change kept a stale key.** After the ack-deadline check the close path compares the bound contract; a change finals `ContractChanged` and releases the key. Test `close_after_contract_change_finals_contract_changed`.

Fixes: commit "03: Sol round 40 fixes".

## Round 41 dispositions

Target: `a709860..a085108`. Sol confirmed the decline check in `reopen_request`, the expiry cutoff rule and the close path's contract check; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round41.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. A full backlog blocked an immediate re-offer.** The close path re-offers at once through Task 4's send checks when another connection serves the bound version; the backlog cap applies only to a wake that must wait. Test `immediate_reoffer_ignores_full_backlog`.
2. **High · unit 03, accepted (code). An unknown large offered version hid a supported one.** `HelloParams.versions` is `Vec<i64>` (any JSON-profile integer), so negotiation sees every offer. Tests: `hello_offers_cover_json_integers` (bkbus-proto) and 08a's `hello_offer_with_unknown_large_version` (`[1, 2^32]` → 1; `[2^32]` → `unsupported-version`).
3. **Medium · unit 03, accepted. The allocation had no clock.** `wake_allocation` and `shown_for` take `now_ms`, the turn's wall time, for listing, comparison and grant writes. Test `shown_share_stale_at_expiry`.
4. **Medium · unit 03, accepted. Revocation and expiry summaries still said `Pending`.** Both bullets and gap #44 point to `reopen_request`.
5. **Medium · later unit, pre-existing, accepted. An idle secondary kept a held wake alive.** "Primary gone" checks primary presence and serving of the bound entry version. Test `primary_gone_with_idle_secondary_fails_held`.
6. **Medium · later unit, pre-existing, accepted. A revoked wake could be queued on close.** The close path rechecks authorization before admitting a re-offer; a denial finals `Revoked` with the key kept. Test `close_after_revocation_finals_revoked`.

Fixes: commit "03: Sol round 41 fixes".

## Round 42 dispositions

Target: `a085108..d09dabe`. Sol confirmed the `i64` hello offers and both 08a outcomes, `shown_for`'s clock, the `reopen_request` pointers and the close path's order; frozen hashes and 0008 unchanged. Its report is `reviews/03-sol-round42.md`. Claude checked each finding. All four are accepted.

1. **High · unit 03, accepted. Narrowing still called `wake_allocation` without the clock.** Both recipes pass `ctx.now_ms`. Test `narrowing_at_expiry_before_tick`.
2. **High · later unit, pre-existing, accepted. `hello` escaped the unpaired 16 KiB limit.** 08a's connection loop applies 16 KiB to the complete message before dispatch while the key is unpaired, `hello` included. Tests at 16 384 and 16 385 bytes.
3. **Medium · unit 03, accepted. The no-replacement branch could queue a wake past its window.** After the contract and authorization checks, `now ≥ accepted_at + 60 s` finals `ConnectionLost` (key kept, no slot) before sending or queueing. Test `close_at_window_end_finals_connection_lost`.
4. **Medium · unit 03, accepted. Removal-expiry recipes ignored a live decline.** Both defer to `reopen_request` for the state. Test `late_restore_with_live_decline` in both orders.

Fixes: commit "03: Sol round 42 fixes".

## Round 43 dispositions

Target: `d09dabe..1929f6a`. Sol confirmed the narrowing clock, the window check on close and the two-order decline test; no defect in the crates, fixtures or 0008. Its report is `reviews/03-sol-round43.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. The 16 KiB limit followed the state, catching paired keys.** `AwaitHello { paired }` carries step 4's result; the limit applies to an unpaired key's complete message before dispatch, `hello` included, and 08b's slot relies on it. Tests at 16 384 and 16 385 bytes unpaired, and a paired control at 16 385.
2. **High · later unit, pre-existing, accepted. `is_paired` called `is_some()` on a `Result`.** `Node::is_paired` returns `Result<bool, StoreError>` (00), true only for `Ok(Some(_))`; a store error closes the connection (1011) before admission; 08b's tests unwrap it. Test `is_paired_store_error_refuses`.
3. **High · later unit, pre-existing, accepted. Silence before `hello` escaped the reveal deadline.** The timer is armed at TLS completion for every unpaired key, in `AwaitHello` and `Unpaired`. Test `silent_unpaired_closes_at_reveal_deadline`.
4. **Medium · unit 03, accepted. The Tick-first sentence still said `WaitingObject`.** It defers to `reopen_request` in both orders, including the return.
5. **Medium · unit 03, accepted. Expired grants still got narrowing revisions.** The installer computes the allocation once per entry and writes no revision for an expired grant; `contract_check` remains the coverage decision. The boundary test asserts it.
6. **Medium · unit 03, accepted. The close-retry rule re-offered past the window.** A retry judges the ack deadline by the first `closed_at` and the re-offer window by `ctx.now`. Test `close_retry_past_reoffer_window_connection_lost`.

Fixes: commit "03: Sol round 43 fixes".

## Round 44 dispositions

Target: `1929f6a..9798723`. Sol confirmed the reveal timer from TLS completion; no defect in the crates, fixtures or 0008. Its report is `reviews/03-sol-round44.md`. Claude checked each finding. All six are accepted.

1. **High · unit 03, accepted. The `is_paired` recipe still swallowed store errors.** It is `component_by_key(spki).map(|row| row.is_some())`.
2. **High · unit 03, accepted. An empty projected set divided by zero.** `n = 0` yields the empty allocation without calling `share_for`. Test `narrowing_after_sole_grant_expired`.
3. **High · later unit, pre-existing, accepted. The loop closed on a Pong.** Control frames are the protocol layer's; only a binary data message closes. Test `pong_answer_keeps_connection`.
4. **Medium · unit 03, accepted. Re-evaluation could reopen an approved request.** `reevaluate_waiting` goes through `reopen_request` for open, deferred and declined rows only; `requests_naming` (04) never returns `approved` or `review`. Test `narrowing_keeps_approved_request`.
5. **Medium · unit 03, accepted. The re-offer summary used the close time.** It requires the close turn or its retry to run before `accepted_at + 60 s` by `ctx.now`.
6. **Low · unit 03, accepted. 08b's slot still checked frame sizes.** It refers to 08a's complete-message check.

Fixes: commit "03: Sol round 44 fixes".

## Round 45 dispositions: unit closed

Target: `9798723..38a9386`. **No high findings**, so the stopping rule agreed with the owner is met and unit 03 closes here. Sol confirmed the `is_paired` mapping, the empty allocation and 08b's reliance on 08a's size check; no defect in the crates, fixtures or 0008; 145 tests and all 11 frozen hashes pass. Its report is `reviews/03-sol-round45.md`. Claude checked each finding. All four are small and were fixed rather than deferred; no further Sol round was run on them.

1. **Medium · unit 03, fixed. 04's test excluded `Declined` from `requests_naming`.** `declined_disposition_kept` expects it listed; `requests_naming_states` covers the five included states and excludes `approved` and `review`.
2. **Medium · unit 03, fixed. The Pong test needed paired routing.** 08a checks that the client stays connected past the Pong deadline; 08b's `pong_then_rpc_succeeds` adds the RPC.
3. **Medium · later unit, pre-existing, fixed. `expected.found` was treated as payload.** The payload prefix is `/params/expected/value`; a profile violation in `found` is `-32602`. Test `cas_expected_found_profile_error_is_invalid_params`.
4. **Low · unit 03, fixed. The re-offer summary ignored a full backlog.** It waits only with a free slot and otherwise finishes `ConnectionLost` per the close rule.

Fixes: commit "03: Sol round 45 fixes".

## Deferred at close

- Catalogue and dry-run report delivery when either exceeds one owner message (`WS_MESSAGE_BYTES`): 10a/10b design.
- `Limits.participants` and `Limits.automations` caps are not enforced: 07a.
- Rounds 22–45 also edited later units' plans (07a, 07b, 08a, 08b, 09, 10a, 10b, 11) extensively; those units' own reviews should re-read their plans whole rather than trust the accumulated patches.
