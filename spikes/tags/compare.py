import json
import sys
import tomllib
from collections import defaultdict

spec_path, reads_path = sys.argv[1], sys.argv[2]
spec = tomllib.load(open(spec_path, "rb"))
expected = {}
for case in spec["case"]:
    for f in case.get("file", []):
        if f.get("kind"):
            continue
        expected[f["path"]] = (case["id"], f)

reads = defaultdict(dict)
for line in open(reads_path, encoding="utf-8"):
    r = json.loads(line)
    reads[r["path"]][r["reader"]] = r


def as_list(v):
    return v if isinstance(v, list) else [v]


def number(v):
    return v.split("/")[0].strip() if v else v


score = defaultdict(lambda: [0, 0])
for path in sorted(reads):
    case_id, f = expected.get(path, ("?", {}))
    should_fail = f.get("content") in ("garbage", "empty") or f.get("mode") == "unreadable"
    for reader in ("lofty", "symphonia"):
        r = reads[path].get(reader)
        errors = []
        failed = any(n.startswith("error") for n in r["note"])
        if should_fail:
            if not failed:
                errors.append("should fail but read fine")
        elif failed:
            errors.append("failed: " + "; ".join(r["note"]))
        else:
            want_tags = f.get("tag") != "none"
            for key in ("title", "artist", "album", "album_artist"):
                want = as_list(f[key]) if want_tags and key in f else []
                got = r[key]
                if got != want:
                    errors.append(f"{key}: want {want} got {got}")
            for key in ("track", "disc"):
                want = [number(str(f[key]))] if want_tags and key in f else []
                got = [number(v) for v in r[key]]
                if key == "disc" and not want and got in (["1"], []):
                    continue
                if got != want:
                    errors.append(f"{key}: want {want} got {got}")
            secs = f.get("seconds", 4)
            if r["seconds"] is None or abs(r["seconds"] - secs) > 0.1:
                errors.append(f"length: want {secs} got {r['seconds']}")
        score[reader][0] += not errors
        score[reader][1] += 1
        if errors:
            print(f"{reader:9} {case_id:16} {path}")
            for e in errors:
                print(f"          - {e}")

print()
for reader, (ok, total) in score.items():
    print(f"{reader}: {ok}/{total} files fully right")
