"""A new investigation, contract designer and evaluator author for offline use."""

PAGE_ORDER = "Check whether joining a complete paginated export preserves the exact ID sequence."


def page_plan():
    return {
        "kind": "proposal",
        "decision": PAGE_ORDER,
        "constraints": "Use a complete export in delivery order from one immutable snapshot.",
        "user_statements": "The question includes duplicate IDs.",
        "observations": [],
        "hypotheses": ["IDs retain their sequence.", "Some boundary changes the sequence."],
        "unknowns": "Whether a boundary causes reordering, omission or duplication.",
        "first_test": "Compare the original sequence with the joined delivery.",
        "rationale": "Equal counts alone cannot establish order.",
        "comparisons": [{
            "vary": "Partition the same export into pages.",
            "hold_fixed": "Capture source and delivered pages from one immutable snapshot.",
            "measure": "Compare original IDs to the sequence joined in delivery order.",
            "correctness": "Require recorded completion. Preserve order and every duplicate.",
            "predictions": ["The sequences match exactly.", "A boundary changes an ID position."],
        }],
        "stop": "Only decide for a complete recorded delivery.",
        "reuse": "No observations exist yet.",
        "evaluator_work": "Distinguish a mismatch from an incomplete delivery.",
        "resources": "One finite export.",
        "assumptions": "The delivery order and completion signal can be recorded.",
        "permissions": "Ask before collecting or executing anything.",
        "suggested_thresholds": "None.",
    }


def page_design(request, mode):
    field, sequence = ("private_ids_marker", "preserved") if mode == "rename" else ("ids", "sequence")
    fixed, measure, correct, stop = request["references"]
    result = {
        "kind": "contract",
        "fields": [
            {"name": "part", "kind": "text", "required": True, "unit": "role",
             "description": "One source row first, followed by page rows in delivery order.",
             "missing": "Without the row role the comparison is undefined."},
            {"name": field, "kind": "integers", "required": True, "unit": "ID",
             "description": "Ordered IDs, retaining duplicates, for this row.",
             "missing": "Missing IDs block comparison. An empty list is a measurement."},
            {"name": "complete", "kind": "boolean", "required": False, "unit": "flag",
             "description": "Only the source row records confirmation of complete delivery.",
             "missing": "Absent or false means delivery is unconfirmed. Block both checks."},
        ],
        "checks": [
            {"name": "delivery", "depends_on": [], "holds": "Complete delivery confirmed.",
             "fails": "A row has an unexpected role.",
             "blocked": "Completion, source or pages are missing.",
             "citations": "Cite all observation IDs in this capture.",
             "quantities": [], "covers": [correct]},
            {"name": sequence, "depends_on": ["delivery"],
             "holds": "Joining the pages preserves every original ID in order.",
             "fails": "A complete delivery has a different sequence.",
             "blocked": "The delivery check does not hold.",
             "citations": "Cite all observed rows, including on a blocked result.",
             "quantities": [{"name": "delivered", "unit": "IDs"}],
             "covers": [measure, correct, stop]},
        ],
        "collector": [{"duty": "Confirm both captures came from the same snapshot.",
                       "covers": [fixed, correct]}],
        "limits": "One matching export cannot prove the universal claim.",
    }
    if mode == "impossible":
        result["checks"].extend({**result["checks"][0], "name": f"extra{n}"} for n in range(9))
    if mode.startswith("limit-"):
        # One quantity-free check and nine quantity-bearing checks. All may cite plan.stop.
        result["checks"][0]["covers"].append(stop)
        result["checks"].extend({**result["checks"][1], "name": f"sequence{n}"} for n in range(8))
        if mode != "limit-fits":
            result["checks"][-1]["name"] += "xx"
        if mode == "limit-rows":
            result["fields"].append({"name": "x", "kind": "integer", "required": False,
                                     "unit": "page", "description": "Optional page index.",
                                     "missing": "The page index is unknown."})
    if mode == "gap":
        result["collector"][0]["covers"] = [correct]
    if mode == "cycle":
        result["checks"][0]["depends_on"] = [sequence]
    return result


# Data in a scripted CLI reply. No test writes a Go file or runs a Go tool.
PAGE_SOURCE = '''package main

import (
    "encoding/json"
    "os"
    "slices"
)

type row struct {
    ID, Part string
    Values []int64 `json:"FIELD"`
    Complete *bool
}

func main() {
    var in struct { Version int; Observations []row }
    read := json.NewDecoder(os.Stdin).Decode(&in)
    rows := in.Observations
    ids := []string{}
    joined := []int64{}
    delivery, sequence := "blocked", "blocked"
    quantities := []map[string]any{}
    known := read == nil && in.Version == 1 && len(rows) >= 2
    roles := true
    for i, r := range rows {
        ids = append(ids, r.ID)
        known = known && r.ID != "" && r.Values != nil
        if i == 0 {
            known = known && r.Complete != nil && *r.Complete
            roles = roles && r.Part == "source"
        } else {
            roles = roles && r.Part == "page" && r.Complete == nil
            joined = append(joined, r.Values...)
        }
    }
    if known {
        delivery = "fails"
        if roles {
            delivery = "holds"
            sequence = "fails"
            if slices.Equal(rows[0].Values, joined) { sequence = "holds" }
            quantities = append(quantities, map[string]any{
                "name":"delivered", "value":len(joined), "unit":"IDs",
            })
        }
    }
    checks := []map[string]any{
        {"name":"delivery", "state":delivery, "observations":ids},
        {"name":"CHECK", "state":sequence, "observations":ids, "quantities":quantities},
    }
    json.NewEncoder(os.Stdout).Encode(map[string]any{"version":1, "checks":checks})
}
'''


def page_evaluator(request, interface, mode):
    assert request["role"] == "evaluator"
    source = PAGE_SOURCE.replace("FIELD", interface["fields"][1]["name"])
    source = source.replace("CHECK", interface["checks"][1]["name"])
    source += "// SOURCE_ONLY" + ("_CHANGED" if mode == "changed-source" else "") + "\n"
    coverage = [{"plan": path, "by": by} for path, by in zip(request["references"], [
        {"kind": "owner", "duty": interface["collector"][0]["duty"]},
        lines(source, "joined = append", "slices.Equal"),
        lines(source, "known :=", "slices.Equal"),
        {"kind": "owner", "duty": "Leave the universal claim open after a match."},
    ], strict=True)]
    return {
        "kind": "evaluator", "source": source,
        "checks": "Check completion, then compare the joined ordered list exactly.",
        "can_answer": "Whether one recorded delivery preserved the sequence.",
        "inputs": [{k: row[k] for k in ("name", "description", "unit")}
                   for row in interface["fields"]],
        "missing_data": "Unknown completion blocks the comparison.",
        "coverage": coverage,
    }


def page_assignment(request, mode):
    role = request["role"]
    if mode == f"unable-{role}":
        return {"kind": "inability", "reason": "The approved requirements are ambiguous.",
                "missing": "Which snapshot is authoritative?"}
    if role == "contract_designer":
        return page_design(request, mode)
    contract = request["public_contract"]
    assert set(contract) == {"declaration", "guide", "format"}
    assert contract["format"] == "quantities_v1"
    interface = json.loads(contract["guide"])["interface"]
    declaration = json.loads(contract["declaration"])
    assert declaration["checks"] == [{k: c[k] for k in ("name", "quantities")}
                                     for c in interface["checks"]]
    if role == "evaluator":
        return page_evaluator(request, interface, mode)
    assert role == "control_author"
    return page_controls(request, interface, mode)
