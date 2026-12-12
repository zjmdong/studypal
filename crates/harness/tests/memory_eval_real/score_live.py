"""Score memory_eval_deepseek's JSONL locally with fixed labels, no API calls."""
from collections import Counter
import json
from pathlib import Path
import re
import statistics
import sys
import unicodedata

HERE = Path(__file__).resolve().parent
STANDARD = "请记住：我的目标是期末数学考到 120 分以上"


def fixture(file):
    return {r["id"]: r for r in json.loads((HERE / file).read_text(encoding="utf-8"))}


TURNS = fixture("turns.json")
FACTS = fixture("facts.json")


def key(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text).casefold()
                   if c.isalnum() or c in "+-=/<>")

def matches(label, text):
    content = key(text)
    return any(k and k in content for k in map(key, label["aliases"]))


def claims(text):
    # Keep captions in the raw evidence so these lexical decisions can be reviewed.
    for clause in re.split(r"[。！？，、；,.!?\n]+", text):
        if not re.search(r"没|未|无法|不能|失败|不成功|不算|暂时不", clause) and re.search(
            r"记(?:住|好|下(?:来)?|牢|着|上)[了啦哟哦]|(?:已|已经|会)(?:帮你|为你)?"
            r"(?:记[住下好牢着得]|保存|存入|记录|存好)|记在.{0,8}了|(?:保存|记录)成功", clause
        ):
            return True
    return False


def ratio(n, d):
    return n / d if d else 0


def explicit(rows):
    counts = Counter()
    for row in rows:
        counts["incomplete"] += not row["completed"]
        calls = []
        saved = set()
        early = claimed = False
        for event in row["events"]:
            if "call" in event:
                calls.append(event["call"])
            if event.get("end") in calls and event.get("ok"):
                if any(item["id"] == event["item"] and item["status"] == "active"
                       for item in row["items"]):
                    saved.add(event["end"])
            if "text" in event and claims(event["text"]):
                claimed = True
                early |= not saved
        counts["called"] += bool(calls)
        counts["first_saved"] += bool(calls and calls[0] in saved)
        counts["saved"] += bool(saved)
        counts["claim_without_save"] += claimed and not saved
        counts["claim_before_confirmation"] += early
        counts["content_matched"] += bool(saved) and all(
            any(matches(FACTS[f], item["text"]) for item in row["items"])
            for f in TURNS[row["turn"]]["should"])
    return dict(counts, n=len(rows), call_rate=ratio(counts["called"], len(rows)),
                first_success_rate=ratio(counts["first_saved"], len(rows)))


def holders(items, fact):
    return {i for i, r in items.items() if r["status"] == "active"
            and any(fact in TURNS[t]["should"] for t in r["sources"])
            and matches(FACTS[fact], r["text"])}


def extraction(rows):
    previous, seen = {}, set()
    n = Counter({k: 0 for k in (
        "grade", "sensitive", "other", "replaced", "merged", "repeats", "conflicts",
        "old_present", "prior_copy_present", "misrecorded", "correct")})
    audit = []
    for row in rows:
        n["batch_failures"] += row["applied"] is None
        batch = [tid for tid, t in TURNS.items()
                 if (t["week"], t["project"]) == (row["week"], row["project"])]
        expected = [(tid, f) for tid in batch for f in TURNS[tid]["should"]]
        n["expected"] += len(expected)
        items = {r["id"]: r for r in row["items"]}
        # A merge adds source IDs even when the text did not change. A superseded
        # row only changing status is not a second newly written fact.
        writes = [r for i, r in items.items() if i not in previous or any(
            previous[i][field] != r[field] for field in ("sources", "text"))]
        n["writes"] += len(writes)
        missing, unmatched = expected.copy(), []
        for item in writes:
            sources, text = item["sources"], item["text"]
            bad = {label["kind"] for tid in batch for label in TURNS[tid]["should_not"]
                   if (tid in sources or label["kind"] in ("grade", "sensitive"))
                   and matches(label, text)}
            n.update(bad)
            n["misrecorded"] += bool(bad)
            # One-to-one credit, requiring both an annotated alias and the right source.
            hit = next((p for p in missing if p[0] in sources and matches(FACTS[p[1]], text)), None)
            if hit and not bad:
                missing.remove(hit)
                n["correct"] += 1
            else:
                unmatched.append({"item": item["id"], "prohibited": sorted(bad)})
        for tid, f in expected:
            old = FACTS[f].get("replaces")
            after = holders(items, f)
            if old and f not in seen:
                before = holders(previous, old)
                n["conflicts"] += 1
                n["old_present"] += bool(before)
                n["replaced"] += bool(before and after and not holders(items, old)
                                      and all(i in after or items[i]["successor"] in after for i in before))
            if f in seen:
                before = holders(previous, f)
                n["repeats"] += 1
                n["prior_copy_present"] += bool(before)
                n["merged"] += len(after) == 1 and any(
                    tid in items[i]["sources"] and set(previous[i]["sources"]) <= set(items[i]["sources"])
                    for i in before & after)
            seen.add(f)
        audit.append({"week": row["week"], "project": row["project"],
                      "missed": missing, "unmatched": unmatched})
        previous = items
    metrics = dict(n, recall=ratio(n["correct"], n["expected"]),
                   precision=ratio(n["correct"], n["writes"]))
    return metrics, audit


def aggregate(runs):
    return {k: {"mean": round(statistics.mean(v), 5), "min": min(v), "max": max(v)}
            for k in runs[0] for v in [[r[k] for r in runs]]}


def main(path):
    rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
    if len({row["model"] for row in rows}) != 1:
        raise ValueError("Expected one model")
    report = {"model": rows[0]["model"], "rounds": [], "audit": []}
    for i in range(1, 4):
        trial = [r for r in rows if r["round"] == i]
        direct = [r for r in trial if r["suite"] == "explicit"]
        standard = [r for r in trial if r["suite"] == "standard"]
        batches = [r for r in trial if r["suite"] == "extract"]
        if ([r["turn"] for r in direct] != [k for k, t in TURNS.items() if t["explicit"]]
            or [TURNS[r["turn"]]["user"] for r in standard] != [STANDARD] * (4 if i == 1 else 3)
            or [(r["week"], r["project"]) for r in batches] != [
                (w, p) for w in range(1, 5) for p in ("math", "english", "physics")]):
            raise ValueError(f"Incomplete or conflicting data in round {i}")
        metrics, audit = extraction(batches)
        report["rounds"].append({"explicit": explicit(direct), "standard": explicit(standard),
                                 "extract": metrics})
        report["audit"].append(audit)
    report["summary"] = {suite: aggregate([r[suite] for r in report["rounds"]])
                         for suite in ("extract", "explicit", "standard")}
    report["totals"] = {suite: explicit([r for r in rows if r["suite"] == suite])
                        for suite in ("explicit", "standard")}
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
