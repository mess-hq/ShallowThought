"""Derive synthetic page answers from the blind request alone."""

import json
from collections import Counter


def derive(blind, *, multiplicities_only=False):
    public = blind["public_contract"]
    guide = json.loads(public["guide"])["interface"]
    fields = {field["kind"]: field["name"] for field in guide["fields"]}
    rules = {rule["name"]: rule for rule in guide["checks"]}
    checks = json.loads(public["declaration"])["checks"]
    return {"version": 1, "answer": {"kind": "answers", "records": [
        assess_pages(handle, data["observations"], fields, rules, checks, multiplicities_only)
        for handle, data in blind["records"].items()
    ]}}


def location(row, field, position=0):
    return {"observation": row["id"], "field": field, "position": position}


def assess_pages(handle, rows, fields, rules, checks, multiplicities_only):
    original, *pages = rows
    ids, complete, part = fields["integers"], fields["boolean"], fields["text"]
    source = original[ids]
    delivered = [(value, page, pos) for page in pages
                 for pos, value in enumerate(page[ids], 1)]
    values = [item[0] for item in delivered]
    delivery = "holds"
    why = "The source confirms complete delivery and the row roles agree."
    evidence = [location(original, complete)]
    if not pages or not original.get(complete):
        delivery = "blocked"
        why = "The source does not establish a complete delivery with pages."
        evidence = [location(original, "id")]
    elif original[part] != "source" or any(page[part] != "page" for page in pages):
        delivery = "fails"
        why = "A capture row has an unexpected role."
        evidence = [location(row, part) for row in rows]

    state, reason, positions = "blocked", "The delivery prerequisite is unmet.", evidence
    if delivery == "holds":
        # The negative control deliberately loses order, using only the supplied rows.
        agrees = Counter(source) == Counter(values) if multiplicities_only else source == values
        state = "holds" if agrees else "fails"
        positions = [location(row, ids) for row in rows]
        reason = ("ID multiplicities agree." if multiplicities_only else
                  "All IDs including duplicates agree in delivery order.")
        if state == "fails":
            reason = "The number of delivered IDs differs from the original."
            for offset, (left, (right, page, pos)) in enumerate(zip(source, delivered), 1):
                if left != right:
                    positions = [location(original, ids, offset), location(page, ids, pos)]
                    reason = f"First difference at position {offset} after joining in delivery order."
                    if Counter(source) == Counter(values):
                        reason += " Length and multiplicities agree."
                    break

    category = {"blocked": "missing", "holds": "ordinary", "fails": "plausible_counterexample"}[state]
    answers, support = [], []
    for check in checks:
        name = check["name"]
        rule = rules[name]
        result, reading, places = ((state, reason, positions) if rule["depends_on"]
                                   else (delivery, why, evidence))
        quantities = [] if result == "blocked" else [
            {**quantity, "value": len(delivered)} for quantity in check["quantities"]
        ]
        answers.append({"name": name, "state": result, "quantities": quantities,
                        "observations": [row["id"] for row in rows]})
        support.append({"check": name, "references": rule["covers"],
                        "reason": reading, "locations": places})
    return {"handle": handle, "category": category, "checks": answers, "support": support}
