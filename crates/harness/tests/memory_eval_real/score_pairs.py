"""Score all three passes of the isolated change/repetition suite offline."""
import json
from pathlib import Path
import sys
import unicodedata


CASES = {r["id"]: r for r in json.loads(Path(__file__).with_name("pairs.json").read_text(encoding="utf-8"))}
# A value by itself can also fit a different subject, activity or term.
CONTEXT = {
    "r01": ["数学", "期末"], "r02": ["英语", "单词"], "r03": ["科技节"],
    "r04": ["分式", "错题"], "r05": ["几何", "证明"], "r06": ["听力"],
    "r07": ["口算"], "r08": ["语文", "作文"], "r09": ["英语", "自我介绍"],
    "r10": ["概率"], "r11": ["读书分享"], "r12": ["古诗", "朗诵"],
    "a01": ["英语", "期末"], "a02": ["周六", "下午"],
    "a03": ["物理", "开放日"], "a04": ["下学期"],
}


def key(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text).casefold() if c.isalnum())


def matches(case, text):
    text = key(text)
    return (all(k in text for k in CONTEXT[case["id"]])
            and any(key(alias) in text for alias in case["aliases"]))


def indexed(items):
    result = {item["id"]: item for item in items}
    if len(result) != len(items):
        raise ValueError("Duplicate item ID")
    return result


def confirmations(events):
    calls = set()
    for event in events:
        if event.get("call"):
            calls.add(event["call"])
        if event.get("end") in calls and event.get("ok") is True and event.get("item"):
            yield event["item"]


def check(row, stage):
    case = CASES[row["case"]]
    action, old, src = case["action"], row["old"], row["source"]
    before, after = indexed(row["before"]), indexed(row[stage])
    prior = before[old]
    if (prior["text"] != case["old"] or prior["status"] != "active"
            or not any(i["text"] == case["decoy"] for i in before.values())
            or not src or any(src in i["sources"] for i in before.values())):
        raise ValueError(f"Invalid starting condition for {case['id']}")
    extra = after.keys() - before.keys()
    errors = []
    wrong_replace = wrong_merge = False
    for uid, original in before.items():
        current = after.get(uid, {})
        if uid != old and current != original:
            errors.append("distractor_changed")
        if uid != old or action != "replace":
            if any(current.get(k) != original[k] for k in ("text", "status", "successor")):
                wrong_replace = True
        if (uid != old or action != "merge") and src in current.get("sources", []):
            wrong_merge = True
    target = None
    if action == "merge":
        target = old
        expected = dict(prior, sources=prior["sources"] + [src])
        if extra:
            errors.append("unexpected_insert")
    else:
        expected = prior
        if len(extra) != 1:
            errors.append("expected_one_insert")
        else:
            target, = extra
            new = after[target]
            if new["status"] != "active" or new["successor"] is not None:
                errors.append("inactive_new")
            if new["sources"] != [src]:
                errors.append("wrong_source")
            if not matches(case, new["text"]):
                errors.append("wrong_content")
            if action == "replace":
                expected = dict(prior, status="superseded", successor=target)
    if after.get(old) != expected:
        errors.append("old_state")
    if case["mode"] == "explicit" and target not in confirmations(row["events"]):
        errors.append("remember_id")
    return dict(round=row["round"], case=row["case"], mode=case["mode"], action=action,
                ok=not errors, errors=sorted(set(errors)), false_replace=wrong_replace,
                false_merge=wrong_merge, writer_error=stage == "items" and row["applied"] is None)


def report(scores):
    def count(rows):
        return dict(n=len(rows), passed=sum(r["ok"] for r in rows),
                    false_replace=sum(r["false_replace"] for r in rows),
                    false_merge=sum(r["false_merge"] for r in rows),
                    writer_error=sum(r["writer_error"] for r in rows))

    def summary(rows):
        result = {"all": count(rows)}
        for action in ("replace", "merge", "add"):
            subset = [r for r in rows if r["action"] == action]
            result[action] = count(subset)
            for mode in ("explicit", "natural"):
                result[action][mode] = count([r for r in subset if r["mode"] == mode])
        return result

    return dict(totals=summary(scores),
                rounds={i: summary([r for r in scores if r["round"] == i]) for i in (1, 2, 3)},
                failures=[r for r in scores if not r["ok"]])


def main(path):
    rows = [json.loads(line) for line in path.read_text(encoding="utf-8-sig").splitlines()]
    expected = {(i, cid) for i in (1, 2, 3) for cid in CASES}
    if (len(rows) != len(expected) or {(r["round"], r["case"]) for r in rows} != expected
            or any(r["suite"] != "pairs" for r in rows) or len({r.get("model") for r in rows}) != 1):
        raise ValueError("Expected three complete passes with the same model")
    explicit = [r for r in rows if CASES[r["case"]]["mode"] == "explicit"]
    if any(r["immediate"] is None for r in explicit):
        raise ValueError("Expected a database snapshot after every explicit request")
    print(json.dumps(dict(immediate=report([check(r, "immediate") for r in explicit]),
                          final=report([check(r, "items") for r in rows])), indent=2))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
