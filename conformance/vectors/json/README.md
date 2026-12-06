# JSON profile vectors

Shared by the bus (`crates/bkbus-json`) and the SDKs. They pin the JSON profile of spec Appendix B (I-JSON per RFC 7493, the integer range, the nesting limit of amendment 0005) and RFC 8785 canonical serialization. File paths, case names and the depth limit (`MAX_DEPTH = 128`) are a frozen contract: change a case only together with every suite that runs it.

| File | Entry point | Contents |
|---|---|---|
| `profile.json` | text parser | acceptance of JSON texts, and `canonical` for accepted ones |
| `profile-bytes.json` | byte parser (UTF-8 check first) | invalid UTF-8, the byte order mark, literal noncharacters |
| `jcs.json` | text parser, then canonical serializer | RFC 8785 number formatting, string escaping and key order |

## Format

```json
{ "version": 1,
  "cases": [ { "name": "…", "text": "…", "accept": true, "canonical": "…" } ] }
```

- `text` is the JSON text under test, stored as a JSON string. Decode the vector file first, then run the decoded string through the parser. Where a case is about escapes, the escape is in the text under test, so the file doubles the backslash: the file's `"{\"a\":1,\"\\u0061\":2}"` decodes to a text containing a six-character backslash escape, which the parser must decode to `a` and then reject as a duplicate.
- `hex` (only in `profile-bytes.json`) is the lowercase hex of the raw bytes under test. Literal noncharacters live only here, since a literal one in a vector file would make the file itself invalid I-JSON.
- `accept` says whether the profile accepts the text.
- `canonical`, present only when `accept` is true, is the exact RFC 8785 serialization of the parsed value.

Every vector file is itself valid under the profile (`cargo xtask vectors` checks that). Every accepted case must also round-trip: parsing `canonical` gives the same value, and serializing that value gives `canonical` again.

The cases are generated once and committed literally, including the long depth cases. Edit them as data, never by regenerating from a script that might turn an escape into the character it stands for.
