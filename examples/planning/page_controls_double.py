"""Only this offline control-author fixture supplies private cases."""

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
