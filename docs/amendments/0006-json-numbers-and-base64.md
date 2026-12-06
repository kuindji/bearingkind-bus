# 0006: How numbers are converted, and which base64 is accepted

- **Finding:** Sol's review of unit 01 (`bkbus-json`, `docs/plans/m1-core-slice/reviews/01-sol.md`, findings #2 and #3).
  - Appendix B says the number rules "apply to the tokens as parsed exactly" but not in what order. An implementation that works in decimal could check whether `9007199254740991.5` is an integer before rounding it (it is not, so it is accepted), while one that converts to binary64 first gets 2^53, an integer out of range (rejected). `1e-400` has the same ambiguity: it is finite as a decimal but underflows to 0.
  - Appendix B names the base64 forms but not how strict a decoder is. Common decoders (Node's `Buffer.from`, for example) accept missing padding, the other alphabet and non-zero unused bits, so one byte string would have several accepted spellings, and the Rust bus and an SDK would disagree on which inputs are valid.
- **Change:**
  - Appendix B, "JSON profile": a number token is converted to the nearest binary64 value (round to nearest, ties to even), and the finiteness and integer rules apply to that value. `1e-400` is accepted as 0; `9007199254740991.5`, which rounds to 2^53, is rejected.
  - Appendix B, "Encodings": decoders accept only the canonical form, meaning the alphabet of RFC 4648 §4 for base64 and §5 for base64url, `=` padding exactly as the form requires (always for base64, never for base64url), and zero unused bits in the last character.
  - The status line lists 0006.
- **Why:** both rules are what the profile already implies: it judges numbers "by value", and binary64 is the only value a JSON number has in every SDK language. Canonical base64 gives each byte string one spelling, which keeps comparisons of encoded values sound. Both match `bkbus-json` as written, and the shared vectors pin the number cases (`underflow-to-zero`, `int-rounds-over`). The base64 rules are unit tests in `bkbus-json` and must be SDK tests too.
- **Review:** Sol (gpt-6.2-sol) raised both points in its review of unit 01; the wording follows its suggested fixes. The re-review of unit 01's fixes covers this text.
