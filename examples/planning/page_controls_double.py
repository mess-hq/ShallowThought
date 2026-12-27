"""Only this offline control-author fixture supplies private cases."""

from copy import deepcopy
import json


def page_controls(request, interface, mode):
    ids = interface["fields"][1]["name"]
    sequence = interface["checks"][1]["name"]
    plan = request["plan"]
    cases = []
    for label, reason, pages, state in [
        ("boundary", "Repetition crosses a page boundary.", [[7], [7, 9]], "holds"),
        ("loss", "A duplicate disappeared.", [[7], [9]], "fails"),
        ("reordered", "Counts and multiplicities hide a reorder.", [[7, 9], [7]], "fails"),
        ("uncertain", "Completion is unknown.", [[7]], "blocked"),
    ]:
        source = {"id": "original", "part": "source", ids: [7, 7, 9]}
        if state != "blocked":
            source["complete"] = True
        rows = [source, *[{"id": f"p{i}", "part": "page", ids: page}
                          for i, page in enumerate(pages, 1)]]
        seen = [row["id"] for row in rows]
        count = [{"name": "delivered", "unit": "IDs", "value": sum(map(len, pages))}]
        cases.append({
            "id": label, "reason": "CONTROL_ONLY · " + reason,
            "exercises": [
                {"plan": request["references"][2], "quote": plan["comparisons"][0]["correctness"]},
                {"plan": "plan.stop", "quote": plan["stop"]},
            ],
            "target": sequence,
            "input": {"version": 1, "observations": rows},
            "expected": [
                {"name": "delivery", "observations": seen, "quantities": [],
                 "state": "blocked" if state == "blocked" else "holds"},
                {"name": sequence, "observations": seen, "state": state,
                 "quantities": count if state != "blocked" else []},
            ],
        })
    if mode == "change-id":
        cases[2]["id"] = "hidden-id"
    if mode == "change-reason":
        cases[2]["reason"] = "OTHER_PRIVATE"
    if mode == "change-target":
        cases[2]["target"] = "delivery"
    if mode == "reverse-cases":
        cases.reverse()
    if mode == "change-pages":
        rows = cases[2]["input"]["observations"]
        rows[1][ids], rows[2][ids] = [7, 7], [9]
    if mode in ("one-input", "two-inputs", "two-conflict", "three-inputs"):
        boundary, loss, _, uncertain = cases
        duplicate = dict(deepcopy(boundary), id="duplicate")
        cases = [boundary, loss, duplicate]
        if mode == "one-input":
            cases[1] = dict(deepcopy(boundary), id="another")
        if mode == "two-conflict":
            duplicate["expected"][1]["state"] = "fails"
        if mode == "three-inputs":
            cases.append(uncertain)
    if mode in ("contradiction", "equivalent"):
        duplicate = deepcopy(cases[2])
        duplicate.update(id="duplicate", reason="SECOND_PRIVATE", target="delivery")
        duplicate["expected"].reverse()
        for check in duplicate["expected"]:
            check["observations"].reverse()
        if mode == "contradiction":
            duplicate["expected"][0]["state"] = "holds"
        cases.append(duplicate)
    if mode == "impossible" or mode.startswith("limit-"):
        # A small legal proposal can still need more support than a reviewer can send.
        template = cases[3]
        cases = []
        for n in range(16):
            case = deepcopy(template)
            case.update(id=f"case-{n}", reason="Completion unknown.")
            case["exercises"] = [case["exercises"][1]]
            case["input"]["observations"] = [{"id": "a", "part": "source", ids: [n]}]
            if mode == "limit-rows":
                # The one-character field is on a different row from the shortest ID.
                case["input"]["observations"].append({"id": "bb", "part": "page", ids: [], "x": 1})
            seen = [r["id"] for r in case["input"]["observations"]]
            case["expected"] = [{"name": c["name"], "state": "blocked", "observations": seen,
                                 "quantities": []} for c in interface["checks"]]
            cases.append(case)
    if mode == "sparse":
        cases.pop()
    if mode == "wrong-quantity":
        cases[1]["expected"][1]["quantities"][0]["value"] += 1
    if mode == "different-citations":
        cases[0]["expected"][1]["observations"] = ["original"]
    if mode == "wrong-prerequisite":
        cases[1]["expected"][0]["state"] = "fails"
    if mode == "wrong":
        cases[2]["expected"][1]["state"] = "holds"
    if mode == "bad-type":
        cases[1]["input"]["observations"][1][ids] = ["wrong"]
    if mode == "bad-target":
        cases[2]["target"] = "invented"
    if mode == "oversize-cases":
        cases[0]["reason"] = "z" * 33000
    if mode == "new-labels":
        for n, case in enumerate(reversed(cases)):
            case.update(id=f"hidden-{n}", target="delivery", reason="OTHER_PRIVATE")
        cases.reverse()
    suite = json.dumps({"version": 1, "cases": cases}, ensure_ascii=False, separators=(",", ":"))
    return {"kind": "controls", "suite": suite}
