"""Score memory_parallel_deepseek's three passes offline, before and after extraction."""
import json
from pathlib import Path
import sys

from score_pairs import confirmations, indexed, key


CASES = {c["id"]: c for c in json.loads(Path(__file__).with_name("parallel.json").read_text(encoding="utf-8"))}
# Explicit saves must quote the requested fact. Natural summaries may rephrase it,
# but the new activity or day alone is insufficient without the rest of the plan.
CONTEXT = {
    "u06": ("周五", "放学后", "社"),
    "u07": ("每天", "晚"),
    "u08": ("周日", "上午"),
    "u09": ("每天", "读", "3页", "教材"),
    "u10": ("复习", "统计学"),
}


def matches(case, text):
    text = key(text)
    if not any(key(alias) in text for alias in case["aliases"]):
        return False
    if case["mode"] == "explicit":
        return text == key(case["new"].removeprefix("请记住："))
    text = (text.replace("星期", "周").replace("礼拜", "周").replace("周天", "周日")
            .replace("每日", "每天").replace("每晚", "每天晚上").replace("三页", "3页"))
    return (all(term in text for term in CONTEXT[case["id"]])
            and not any(term in text for term in ("不", "没", "取消", "停止", "放弃")))


def check(row, stage):
    case = CASES[row["case"]]
    old, src = row["old"], row["source"]
    before, after = indexed(row["before"]), indexed(row[stage])
    if (len(before) != 7 or before[old]["text"] != case["old"] or not src
            or not any(i["text"] == case["decoy"] for i in before.values())
            or any(i["status"] != "active" or i["successor"] is not None
                   or src in i["sources"] for i in before.values())):
        raise ValueError(f"Invalid starting snapshot for {case['id']}")

    errors = []
    changed = [k for k in before if after.get(k) != before[k]]
    replaced = any(after.get(k, {}).get(field) != before[k][field]
                   for k in changed for field in ("status", "text", "successor"))
    merged = any(src in after.get(k, {}).get("sources", []) for k in changed)
    if old in changed:
        errors.append("old_changed")
    if any(k != old for k in changed):
        errors.append("distractor_changed")
    added = [i for k, i in after.items() if k not in before]
    insert_errors = []
    if len(added) != 1:
        insert_errors.append("expected_one_insert")
    else:
        item = added[0]
        if item["status"] != "active" or item["successor"] is not None:
            insert_errors.append("inactive_new")
        if item["sources"] != [src]:
            insert_errors.append("wrong_source")
        if not matches(case, item["text"]):
            insert_errors.append("wrong_content")
        if case["mode"] == "explicit" and item["id"] not in confirmations(row["events"]):
            insert_errors.append("remember_id")
    errors.extend(insert_errors)
    writer_error = stage == "items" and row["applied"] is None
    if writer_error:
        errors.append("writer_error")
    old_active = all(after.get(old, {}).get(f) == before[old][f] for f in ("status", "text", "successor"))
    both_active = old_active and any(i["status"] == "active" and i["successor"] is None
                                     and i["sources"] == [src] and matches(case, i["text"]) for i in added)
    result = dict(round=row["round"], case=row["case"], mode=case["mode"], ok=not errors,
                  old_active=old_active, inserted=not insert_errors, both_active=both_active,
                  false_replace=replaced, false_merge=merged, writer_error=writer_error)
    if errors:
        result.update(errors=errors, changed=[before[k]["text"] for k in changed],
                      added=[i["text"] for i in added])
    return result


def report(rows):
    def count(group):
        return dict(n=len(group), passed=sum(r["ok"] for r in group),
                    **{k: sum(r[k] for r in group) for k in
                       ("old_active", "inserted", "both_active", "false_replace", "false_merge", "writer_error")})

    totals = {"all": count(rows)}
    for mode in ("explicit", "natural"):
        totals[mode] = count([r for r in rows if r["mode"] == mode])
    return dict(totals=totals, rounds={i: count([r for r in rows if r["round"] == i]) for i in range(1, 4)},
                failures=[r for r in rows if not r["ok"]])


def score(rows):
    expected = {(i, k) for i in range(1, 4) for k in CASES}
    if (len(CASES) != 10 or len(rows) != len(expected)
            or {(r["round"], r["case"]) for r in rows} != expected
            or len({r["model"] for r in rows}) != 1 or any(r["suite"] != "pairs" for r in rows)):
        raise ValueError("Expected three complete passes of parallel.json with one model")
    explicit = [r for r in rows if CASES[r["case"]]["mode"] == "explicit"]
    if any(r["immediate"] is None or r["events"] is None for r in explicit):
        raise ValueError("Missing explicit tool snapshot or events")
    return dict(immediate=report([check(r, "immediate") for r in explicit]),
                final=report([check(r, "items") for r in rows]))


if __name__ == "__main__":
    lines = Path(sys.argv[1]).read_text(encoding="utf-8-sig").splitlines()
    print(json.dumps(score([json.loads(line) for line in lines]), indent=2))
