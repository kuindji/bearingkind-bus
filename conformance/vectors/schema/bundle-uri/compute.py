"""Independent computation of the bundle: URI schema hashes (spec §6.5, amendment 0004).

Standard library only; run with `python3 -I compute.py` to write expected.json, or with
`--check` to recompute and compare. It shares no code with the Rust crate: it has its own
reference resolver (no urllib), pointer escaping and key encoding, schema-position walk,
closure and ordering.

Its resolver handles the fixture's references only and asserts on anything else; it is
not a general §6.4 resolver (it does not reject `%2F` or read `BUNDLE:` as the scheme).
Agreement on these vectors pins hashing, not URI conformance, which the Rust unit tests
cover.

JCS is produced with json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=False).
That equals RFC 8785 only for the values the fixture is restricted to (strings, integers,
booleans, null, arrays and objects; BMP characters; no control characters), and the script
asserts those restrictions on its input.
"""

import hashlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

# Schema positions inside a schema object (amendment 0004, decision 2).
ONE = ["items", "contains", "additionalProperties", "propertyNames", "not", "if", "then", "else"]
EACH = ["allOf", "anyOf", "oneOf", "prefixItems"]
MEMBERS = ["$defs", "properties", "patternProperties", "dependentSchemas"]

KEEP = set(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~!$&'()*+,;=:@/")


def assert_restricted(v, where="$"):
    if isinstance(v, bool) or v is None:
        return
    if isinstance(v, int):
        assert abs(v) <= 2**53 - 1, where
        return
    if isinstance(v, str):
        for ch in v:
            assert 0x20 <= ord(ch) <= 0xFFFF and not 0xD800 <= ord(ch) <= 0xDFFF, (where, v)
        return
    if isinstance(v, list):
        for i, x in enumerate(v):
            assert_restricted(x, f"{where}[{i}]")
        return
    if isinstance(v, dict):
        for k, x in v.items():
            assert_restricted(k, where)
            assert_restricted(x, f"{where}.{k}")
        return
    raise AssertionError(f"{where}: {type(v).__name__} is outside the fixture restrictions")


def pct(raw):
    out = []
    for b in raw.encode("utf-8"):
        out.append(chr(b) if b in KEEP else "%%%02X" % b)
    return "".join(out)


def unpct(s):
    buf = bytearray()
    i = 0
    while i < len(s):
        if s[i] == "%":
            buf.append(int(s[i + 1:i + 3], 16))
            i += 3
        else:
            buf.extend(s[i].encode("utf-8"))
            i += 1
    return buf.decode("utf-8")


def key(path, tokens):
    frag = "".join("/" + pct(t.replace("~", "~0").replace("/", "~1")) for t in tokens)
    return "bundle:/" + pct(path) + "#" + frag


def dots(path):
    """Removes dot segments from an absolute encoded path."""
    out = []
    segs = path.split("/")[1:]
    for i, seg in enumerate(segs):
        last = i == len(segs) - 1
        if seg == "..":
            if out:
                out.pop()
            if last:
                out.append("")
        elif seg == ".":
            if last:
                out.append("")
        else:
            out.append(seg)
    return "/" + "/".join(out)


def resolve(base_path, ref):
    before, _, frag = ref.partition("#")
    assert "?" not in before and not before.startswith("//"), ref
    if before.startswith("bundle:/"):
        path = dots(before[len("bundle:"):])
    elif before.startswith("/"):
        path = dots(before)
    elif before == "":
        path = "/" + pct(base_path)
    else:
        assert ":" not in before.split("/")[0], ref
        base = "/" + pct(base_path)
        path = dots(base[: base.rindex("/") + 1] + before)
    raw = unpct(path)[1:]
    frag = unpct(frag)
    if frag == "":
        tokens = []
    else:
        assert frag.startswith("/"), ref
        tokens = [t.replace("~1", "/").replace("~0", "~") for t in frag[1:].split("/")]
    return raw, tuple(tokens)


def at(resources, loc):
    v = resources[loc[0]]
    for t in loc[1]:
        v = v[int(t)] if isinstance(v, list) else v[t]
    return v


def positions_below(loc, value):
    """Yields every schema position at and below loc (value is its schema)."""
    yield loc, value
    if not isinstance(value, dict):
        return
    for kw in ONE:
        if kw in value:
            yield from positions_below((loc[0], loc[1] + (kw,)), value[kw])
    for kw in EACH:
        for i, s in enumerate(value.get(kw, [])):
            yield from positions_below((loc[0], loc[1] + (kw, str(i))), s)
    for kw in MEMBERS:
        for name, s in value.get(kw, {}).items():
            yield from positions_below((loc[0], loc[1] + (kw, name)), s)


def closure(resources, subject):
    seen = {subject}
    work = [subject]
    while work:
        loc = work.pop()
        for pos, v in positions_below(loc, at(resources, loc)):
            if isinstance(v, dict) and isinstance(v.get("$ref"), str):
                t = resolve(pos[0], v["$ref"])
                if t not in seen:
                    seen.add(t)
                    work.append(t)
    return seen


def jcs(v):
    return json.dumps(v, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def arrays(resources, subject):
    """(root-first array, fully sorted array) for a subject."""
    locs = closure(resources, subject)
    pairs = {key(*l): at(resources, l) for l in locs}
    assert len(pairs) == len(locs), "keys must be unique"
    first = key(*subject)
    rest = sorted((k for k in pairs if k != first), key=lambda k: k.encode("utf-8"))
    root_first = [[first, pairs[first]]] + [[k, pairs[k]] for k in rest]
    fully_sorted = [[k, pairs[k]] for k in sorted(pairs, key=lambda k: k.encode("utf-8"))]
    return root_first, fully_sorted


def digest(array):
    return hashlib.sha256(jcs(array)).hexdigest()


def resolved_root(resources, uri):
    assert uri.startswith("bundle:/")
    loc = (uri[len("bundle:/"):], ())
    while True:
        v = at(resources, loc)
        if isinstance(v, dict) and list(v) == ["$ref"]:
            loc = resolve(loc[0], v["$ref"])
        else:
            return loc


def view_hash(resources, root, fields):
    """The view schema's key and hash (amendment 0004, decision 6)."""
    topic = at(resources, root)
    props = {f: topic["properties"][f] for f in fields}
    view = {"type": "object", "properties": props}
    required = sorted({r for r in topic.get("required", []) if r in props}, key=lambda r: r.encode("utf-8"))
    if required:
        view["required"] = required
    view["additionalProperties"] = False
    vkey = "view:" + key(*root)
    seeds = set()
    for f in fields:
        floc = (root[0], root[1] + ("properties", f))
        for pos, v in positions_below(floc, at(resources, floc)):
            if isinstance(v, dict) and isinstance(v.get("$ref"), str):
                seeds.add(resolve(pos[0], v["$ref"]))
    locs = set()
    for s in seeds:
        locs |= closure(resources, s)
    pairs = {key(*l): at(resources, l) for l in locs}
    assert len(pairs) == len(locs) and vkey not in pairs
    array = [[vkey, view]] + [[k, pairs[k]] for k in sorted(pairs, key=lambda k: k.encode("utf-8"))]
    return vkey, digest(array)


def compute():
    with open(os.path.join(HERE, "resources.json"), encoding="utf-8") as f:
        fixture = json.load(f)
    assert_restricted(fixture)
    resources = {uri[len("bundle:/"):]: v for uri, v in fixture["resources"].items()}
    roots = {c["name"]: c["root"] for c in fixture["cases"]}
    views = {}
    for vc in fixture["viewCases"]:
        res = dict(resources)
        for uri, v in vc.get("replace", {}).items():
            res[uri[len("bundle:/"):]] = v
        vkey, h = view_hash(res, resolved_root(res, roots[vc["case"]]), vc["fields"])
        views[vc["name"]] = {"key": vkey, "hash": h}
    assert views["t-id"]["hash"] != views["t-id-65"]["hash"], "a bundled $ref change must change the view hash"
    assert views["t-id-tags"]["hash"] != views["t-id-tags-changed"]["hash"]
    cases = {}
    for case in fixture["cases"]:
        root = resolved_root(resources, case["root"])
        rf, _ = arrays(resources, root)
        fields = {}
        for name in sorted(at(resources, root).get("properties", {})):
            frf, _ = arrays(resources, (root[0], root[1] + ("properties", name)))
            fields[name] = digest(frf)
        cases[case["name"]] = {"hash": digest(rf), "fields": fields}

    # The readings amendment 0004 decision 1 separates.
    t_root = resolved_root(resources, "bundle:/.manifest/topic/t/schema")
    rf, fs = arrays(resources, (t_root[0], t_root[1] + ("properties", "tags")))
    assert digest(rf) != digest(fs), "tags: the root-first and sorted readings must differ"
    pa = arrays(resources, resolved_root(resources, "bundle:/.manifest/topic/pa/schema"))
    pb = arrays(resources, resolved_root(resources, "bundle:/.manifest/topic/pb/schema"))
    assert digest(pa[1]) == digest(pb[1]), "pa/pb: the fully sorted reading makes them equal"
    assert digest(pa[0]) != digest(pb[0]), "pa/pb: root-first must tell them apart"
    return {"version": 1, "cases": cases, "viewCases": views}


def main():
    out = compute()
    path = os.path.join(HERE, "expected.json")
    text = json.dumps(out, indent=2, ensure_ascii=False, sort_keys=True) + "\n"
    if "--check" in sys.argv[1:]:
        with open(path, encoding="utf-8") as f:
            if json.load(f) != out:
                print("expected.json does not match the recomputation", file=sys.stderr)
                return 1
        print("ok: expected.json matches")
        return 0
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"wrote {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
