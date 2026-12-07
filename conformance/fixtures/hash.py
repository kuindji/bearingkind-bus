"""Independent bundle-hash and content-hash calculator for the shared fixtures.

Run with `python3 -I conformance/fixtures/hash.py --self-test | --write | --check`.

It shares no code with the Rust implementation (`bkbus-manifest`). Definitions
(spec §5.4, §9.5, §9.6, amendment 0008):

- bundle hash: SHA-256 over JCS of [[path, lowercase hex SHA-256(file)], ...],
  sorted by path in UTF-8 byte order;
- participant content hash: SHA-256(JCS(manifest) || the 32 raw bytes of the
  bundle hash);
- automation content hash: the bundle hash of its files, automation.json included.

Its JCS is json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=False).
That equals RFC 8785 only when every number is an integer and every member name
lies in the Basic Multilingual Plane (Python sorts names by code point, RFC 8785
by UTF-16 code unit; the two orders differ only above U+FFFF). So the script
refuses any fixture JSON holding a float, an integer outside +-(2^53 - 1), or a
member name outside the BMP, and any duplicate member name.

Fixture bundle rules (README.md): a participant's bundle is the files under its
schemas/ directory, at paths schemas/<file>; an automation's bundle is every
regular file in its directory, recursively, except expected.json, Cargo.toml,
Cargo.lock and anything under src/ or target/. An automation whose module is a
.wasm file, or whose directory holds a Cargo.toml, has no expected.json: its
bundle includes a built file whose bytes depend on the toolchain.
"""

import hashlib
import json
import os
import stat
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MAX_SAFE = 2**53 - 1
EXCLUDED_FILES = {"expected.json", "Cargo.toml", "Cargo.lock"}
EXCLUDED_DIRS = {"src", "target"}

# (a, b): the two files must be byte-identical (shared schema copies).
SHARED_COPIES = [
    ("participants/tasktray/schemas/task.json", "../vectors/schema/c1/task.json"),
    ("participants/tasktray/schemas/task.json", "participants/tasktray-create/schemas/task.json"),
    ("participants/tasktray/schemas/task-status.json", "participants/tasktray-create/schemas/task-status.json"),
    ("participants/gmailtray/schemas/mail.received.json", "participants/gmailtray-starred/schemas/mail.received.json"),
]


class Refused(Exception):
    pass


def _no_dupes(pairs):
    out = {}
    for k, v in pairs:
        if k in out:
            raise Refused(f"duplicate member name {k!r}")
        out[k] = v
    return out


def _reject_constant(name):
    raise Refused(f"non-finite number {name}")


def load_json(data):
    """Parses bytes as strict JSON and refuses what this script's JCS cannot serialize exactly."""
    v = json.loads(
        data.decode("utf-8"),
        object_pairs_hook=_no_dupes,
        parse_float=lambda s: (_ for _ in ()).throw(Refused(f"float {s}")),
        parse_constant=_reject_constant,
    )
    _check(v, "")
    return v


def _check(v, path):
    if isinstance(v, bool) or v is None or isinstance(v, str):
        return
    if isinstance(v, int):
        if abs(v) > MAX_SAFE:
            raise Refused(f"integer out of range at {path or '/'}")
        return
    if isinstance(v, float):
        raise Refused(f"float at {path or '/'}")
    if isinstance(v, list):
        for i, x in enumerate(v):
            _check(x, f"{path}/{i}")
        return
    if isinstance(v, dict):
        for k, x in v.items():
            if any(ord(c) > 0xFFFF for c in k):
                raise Refused(f"member name outside the BMP at {path or '/'}")
            _check(x, f"{path}/{k}")
        return
    raise Refused(f"unexpected value at {path or '/'}")


def jcs(v):
    _check(v, "")
    return json.dumps(v, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def sha256(b):
    return hashlib.sha256(b).digest()


def bundle_hash(files):
    """files: dict path -> bytes. Returns the 32 raw bytes."""
    pairs = sorted(([p, sha256(b).hex()] for p, b in files.items()), key=lambda pr: pr[0].encode("utf-8"))
    return sha256(jcs(pairs))


def content_hash(manifest, bhash):
    return sha256(jcs(manifest) + bhash)


def _walk(base, rel="", skip=lambda key, is_dir: False):
    """Regular files under base, keyed by '/'-separated path. skip(key, is_dir)
    leaves an entry out before it is read or entered (as the Rust loader does)."""
    out = {}
    for name in sorted(os.listdir(os.path.join(base, rel))):
        r = f"{rel}/{name}" if rel else name
        full = os.path.join(base, r)
        st = os.lstat(full)
        is_dir = stat.S_ISDIR(st.st_mode)
        if skip(r, is_dir):
            continue
        if stat.S_ISLNK(st.st_mode):
            raise Refused(f"symlink {full}")
        if is_dir:
            out.update(_walk(base, r, skip))
        elif stat.S_ISREG(st.st_mode):
            with open(full, "rb") as f:
                out[r] = f.read()
    return out


def participant_bundle(d):
    schemas = os.path.join(d, "schemas")
    if not os.path.isdir(schemas):
        return {}
    return {f"schemas/{p}": b for p, b in _walk(schemas).items()}


def automation_bundle(d):
    # Top-level exclusions apply before reading or descending: a directory
    # named in EXCLUDED_DIRS, a regular file named in EXCLUDED_FILES.
    def skip(key, is_dir):
        if "/" in key:
            return False
        return key in EXCLUDED_DIRS if is_dir else key in EXCLUDED_FILES
    return _walk(d, skip=skip)


def automation_frozen(d):
    if os.path.exists(os.path.join(d, "Cargo.toml")):
        return False
    with open(os.path.join(d, "automation.json"), "rb") as f:
        manifest = load_json(f.read())
    return not str(manifest.get("module", "")).endswith(".wasm")


def compute_all():
    """Returns {relative expected.json path: expected value}."""
    out = {}
    pdir = os.path.join(HERE, "participants")
    for name in sorted(os.listdir(pdir)):
        d = os.path.join(pdir, name)
        if not os.path.isdir(d):
            continue
        files = participant_bundle(d)
        for b in files.values():
            load_json(b)  # every fixture schema must be serializable by this JCS
        with open(os.path.join(d, "manifest.json"), "rb") as f:
            manifest = load_json(f.read())
        bh = bundle_hash(files)
        out[f"participants/{name}/expected.json"] = {
            "bundleHash": bh.hex(),
            "contentHash": content_hash(manifest, bh).hex(),
        }
    adir = os.path.join(HERE, "automations")
    for name in sorted(os.listdir(adir)):
        d = os.path.join(adir, name)
        if not os.path.isdir(d) or not automation_frozen(d):
            continue
        out[f"automations/{name}/expected.json"] = {"contentHash": bundle_hash(automation_bundle(d)).hex()}
    return out


def render(v):
    return json.dumps(v, indent=2, sort_keys=True) + "\n"


def self_test():
    empty = bundle_hash({})
    assert empty == sha256(b"[]"), "empty bundle hash"
    a = b'{"a":1}'
    c = b"export default {};\n"
    inline = sha256(
        ('[["a.json","' + sha256(a).hex() + '"],["b/c.js","' + sha256(c).hex() + '"]]').encode("utf-8")
    )
    got = bundle_hash({"b/c.js": c, "a.json": a})
    assert got == inline, "two-file bundle hash"
    # Paths sort by UTF-8 bytes: U+FF61 (EF BD A1) before U+1F600 (F0 9F 98 80), the reverse of UTF-16 order.
    hi, astral = chr(0xFF61) + ".json", chr(0x1F600) + ".json"
    assert bundle_hash({astral: b"x", hi: b"y"}) == sha256(jcs([[hi, sha256(b"y").hex()], [astral, sha256(b"x").hex()]]))
    assert sorted([hi, astral], key=lambda p: p.encode("utf-16-be")) == [astral, hi]
    m = {"b": 1, "a": [True, None, "x"]}
    assert jcs(m) == b'{"a":[true,null,"x"],"b":1}'
    assert content_hash(m, empty) == sha256(b'{"a":[true,null,"x"],"b":1}' + sha256(b"[]"))
    for bad in (b'{"a":1.5}', b'{"a":1,"a":2}', b'{"\\ud83d\\ude00":1}', b"[9007199254740992]", b"[NaN]"):
        try:
            load_json(bad)
        except (Refused, ValueError):
            continue
        raise AssertionError(f"accepted {bad!r}")
    print(f"empty bundle hash   {empty.hex()}")
    print(f"two-file bundle hash {got.hex()}")
    print("self-test ok")


def check_copies():
    bad = 0
    for a, b in SHARED_COPIES:
        with open(os.path.join(HERE, a), "rb") as fa, open(os.path.join(HERE, b), "rb") as fb:
            if fa.read() != fb.read():
                print(f"FAIL  {a} and {b} differ")
                bad += 1
    return bad


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    if argv == ["--write"]:
        if check_copies():
            return 1
        for rel, v in compute_all().items():
            with open(os.path.join(HERE, rel), "w", encoding="utf-8") as f:
                f.write(render(v))
            print(f"wrote {rel}")
        return 0
    if argv == ["--check"]:
        bad = check_copies()
        expected = compute_all()
        for rel, v in expected.items():
            p = os.path.join(HERE, rel)
            try:
                with open(p, "rb") as f:
                    have = load_json(f.read())
            except FileNotFoundError:
                print(f"FAIL  {rel} missing")
                bad += 1
                continue
            if have != v:
                print(f"FAIL  {rel}: have {have}, computed {v}")
                bad += 1
            else:
                print(f"ok    {rel}")
        # an expected.json that compute_all would not write is stale
        for kind in ("participants", "automations"):
            for name in sorted(os.listdir(os.path.join(HERE, kind))):
                rel = f"{kind}/{name}/expected.json"
                if os.path.exists(os.path.join(HERE, rel)) and rel not in expected:
                    print(f"FAIL  {rel} is not computed by this script")
                    bad += 1
        return 1 if bad else 0
    print(__doc__)
    print("usage: hash.py --self-test | --write | --check", file=sys.stderr)
    return 2


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Refused as e:
        print(f"refused: {e}", file=sys.stderr)
        sys.exit(1)
