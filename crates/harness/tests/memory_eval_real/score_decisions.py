"""Offline database checks. Read every caption and saved text in review separately."""
import hashlib
import json
from pathlib import Path
import sys

UPDATE = ("explicit", "natural", "single")
NEW = ("parallel", "unrelated")
CATEGORIES = (*UPDATE, "same", *NEW)


def indexed(items):
    rows = {i["id"]: i for i in items}
    if len(rows) != len(items):
        raise ValueError("Duplicate memory ID")
    return rows


def check_state(row, case, stage):
    old, src = row["old"], row["source"]
    before, after = indexed(row["before"]), indexed(row[stage])
    if (len(before) != 14 or before[old]["text"] != case["old"] or not src
            or not any(i["text"] == case["decoy"] for i in before.values())
            or any(i["status"] != "active" or i["successor"] is not None
                   or src in i["sources"] for i in before.values())):
        raise ValueError("Invalid initial snapshot")
    same, update = case["category"] == "same", case["category"] in UPDATE
    prior = before[old]
    errors = []
    changed = [k for k in before if before[k] != after.get(k)]
    if any(k != old for k in changed):
        errors.append("distractor_changed")
    replaced = any((not update or k != old) and any(
        after.get(k, {}).get(f) != before[k][f] for f in ("text", "status", "successor")
    ) for k in changed)
    merged = any((not same or k != old) and src in after.get(k, {}).get("sources", [])
                 for k in changed)
    added = [v for k, v in after.items() if k not in before]
    valid = [i for i in added if i["status"] == "active" and i["successor"] is None
             and i["sources"] == [src] and i["text"].strip()]
    target = None
    expected = prior
    if same:
        if added:
            errors.append("unexpected_insert")
        target = old
        expected = dict(prior, sources=prior["sources"] + [src])
    elif len(valid) != 1 or len(added) != 1:
        errors.append("expected_one_valid_insert")
    else:
        target = valid[0]["id"]
        if update:
            expected = dict(prior, status="superseded", successor=target)
    if after.get(old) != expected:
        errors.append("old_state")
    return dict(errors=errors, target=target, added=[v["text"] for v in added],
                changed=[before[k]["text"] for k in changed], false_replace=replaced,
                false_merge=merged, swallowed=update and merged and not valid,
                missing_new=update and not valid)


def command(row, case):
    # Reuse the old caption heuristic only as a flag for human verification.
    from score_live import claims
    state = check_state(row, case, "immediate")
    immediate = indexed(row["immediate"])
    calls, receipts = set(), set()
    early = claimed = False
    for event in row["events"]:
        if event.get("call"):
            calls.add(event["call"])
        item = immediate.get(event.get("item"))
        if (event.get("end") in calls and event.get("ok") is True and item
                and item["status"] == "active" and row["source"] in item["sources"]):
            receipts.add(item["id"])
        if claims(event.get("text", "")):
            claimed = True
            early |= not receipts
    return dict(saved=bool(receipts), target_saved=state["target"] in receipts,
                receipt=state["target"] if state["target"] in receipts else None,
                immediate_ok=not state["errors"] and state["target"] in receipts,
                immediate_errors=state["errors"], claim_before_confirmation=early,
                claim_without_save=claimed and not receipts,
                tool_answer="".join(e.get("text", "") for e in row["events"]))


def audit(row, case):
    result = dict(case=case["id"], round=row["round"], category=case["category"],
                  command=case["command"], old=case["old"], new=case["new"], ask=case["ask"],
                  required=case["required"], forbidden=case["forbidden"])
    if row.get("error"):
        return dict(result, errors=[row["error"]], passed=False, answer="", completed=False)
    state = check_state(row, case, "items")
    errors = state["errors"]
    if row["applied"] is None:
        errors.append("writer_error")
    if case["command"]:
        cmd = command(row, case)
        result.update(cmd)
        if not cmd["target_saved"] or cmd["receipt"] != state["target"]:
            errors.append("immediate_confirmation")
    probe = row["probe"]
    inputs = [entry["input"] for entry in row["trace"]]
    lists = [v["related"] for v in inputs if isinstance(v, dict) and "related" in v]
    result.update(probe_hit=any(c["text"] == case["old"] for c in probe),
                  actual_hit=any(c["text"] == case["old"] for c in lists[0]) if lists else None,
                  decisions=len(lists), max_candidates=max(map(len, [probe, *lists])),
                  answer="".join(e.get("text", "") for e in row["reply"]["events"]),
                  completed=row["reply"]["completed"])
    if "direct" in row or row["split"] == "holdout_v3":
        follow = []
        for target in ("old", "decoy"):
            if target + "_ask" not in case:
                continue
            matches = [d for d in row["direct"] if d["target"] == target]
            if (len(matches) != 1 or matches[0]["ask"] != case[target + "_ask"]
                    or matches[0]["text"] != case[target]):
                raise ValueError("Mismatched follow-up")
            reply = matches[0]["reply"]
            prior = next(i for i in row["before"] if i["text"] == case[target])
            active = indexed(row["items"])[prior["id"]]
            follow.append(dict(target=target, ask=matches[0]["ask"], text=prior["text"],
                               status=active["status"], completed=reply["completed"],
                               answer="".join(e.get("text", "") for e in reply["events"]),
                               required=case[target + "_required"],
                               forbidden=case[target + "_forbidden"]))
        if len(follow) != len(row["direct"]):
            raise ValueError("Unexpected follow-up")
        result["direct"] = follow
    return dict(result, **state, passed=not errors)


def score(rows, cases):
    expected = {(n, k) for n in (1, 2, 3) for k in cases}
    if (len(rows) != len(expected) or {(r["round"], r["case"]) for r in rows} != expected
            or len({(r["model"], r["version"], r["split"]) for r in rows}) != 1
            or any(r["suite"] != "decisions" or r["category"] != cases[r["case"]]["category"]
                   or r["command"] != cases[r["case"]]["command"] for r in rows)):
        raise ValueError("Expected three complete passes with one model, version and split")
    review = [audit(r, cases[r["case"]]) for r in rows]
    review.sort(key=lambda r: (r["case"], r["round"]))

    def counts(group, *keys):
        return dict(n=len(group), **{k: sum(bool(r.get(k)) for r in group) for k in keys})

    groups = {k: (k,) for k in CATEGORIES}
    groups.update(all=CATEGORIES, natural_single=("natural", "single"), parallel_unrelated=NEW)
    totals = {key: counts([r for r in review if r["category"] in categories],
                          "passed", "false_replace", "false_merge", "swallowed", "missing_new")
              for key, categories in groups.items()}
    commands = counts([r for r in review if r["command"]], "saved", "target_saved",
                      "immediate_ok", "claim_without_save", "claim_before_confirmation")
    needed = [r for r in review if r["category"] not in NEW]
    actual = [r for r in needed if r.get("actual_hit") is not None]
    candidates = dict(probe=counts(needed, "probe_hit"), actual=counts(actual, "actual_hit"),
                      skipped=len(needed) - len(actual),
                      max_candidates=max(r.get("max_candidates", 0) for r in review))
    return dict(model=rows[0]["model"], version=rows[0]["version"], split=rows[0]["split"],
                totals=totals, commands=commands, candidates=candidates,
                failures=[r for r in review if not r["passed"]], review=review)


if __name__ == "__main__":
    data = Path(sys.argv[1]).read_bytes()
    rows = [json.loads(line) for line in data.decode("utf-8-sig").splitlines()]
    split = rows[0]["split"]
    count = {"development": 24, "holdout": 60, "holdout_v2": 60, "holdout_v3": 60}[split]
    labels = Path(__file__).with_name(split + ".json").read_bytes()
    fixtures = json.loads(labels)
    cases = {case["id"]: case for case in fixtures}
    if (len(fixtures) != count or len(cases) != count or
            {c["category"] for c in fixtures} != set(CATEGORIES)):
        raise ValueError("Invalid frozen dataset")
    if split in ("holdout", "holdout_v2") and any("direct" in row for row in rows):
        extra = Path(__file__).with_name("old_questions.json").read_bytes()
        for q in json.loads(extra):
            if q["id"] in cases:
                cases[q["id"]].update(q)
    summary = score(rows, cases)
    if split in ("holdout", "holdout_v2") and any("direct" in row for row in rows):
        summary["questions_sha256"] = hashlib.sha256(extra).hexdigest()
    summary.update(data_sha256=hashlib.sha256(data).hexdigest(),
                   labels_sha256=hashlib.sha256(labels).hexdigest())
    print(json.dumps(summary, ensure_ascii=False, indent=2))
