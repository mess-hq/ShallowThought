"""Independent observer of the scripted CLIs. None of this enters either double."""

import json

from review import canonical, events, identity, plan_from
from terminal import HERE, sha

CONTROLS = HERE.parent / "evaluator-controls"
SCHEMA = HERE.parents[1] / "src/experiment/planning/review/evaluator/evaluator.schema.json"
FIELDS = [
    "version", "role", "instructions", "brief", "revision", "plan", "corrections", "excerpts",
    "methodology_limits", "references",
]


def baseline():
    data = (HERE / "evaluator-92/reversal-v1.json").read_bytes()
    assert sha(data) == "901341f72c0bbcfa79106e6143b3fb3771fa543737850b32475c189e6cc43dd8"
    return json.loads(data)


def generic(request):
    """Same approved texts in the field order and instructions captured on main."""
    earlier = {k: request[k] for k in FIELDS}
    earlier.update(version=1, instructions=baseline()["stdin"]["instructions"])
    return canonical(earlier)


def interface(request, inputs):
    """Compare bytes, including the final newlines, and recompute the host binding."""
    plan = canonical(request["plan"])
    assert request["role"] == "evaluator"
    assert request["references"] == [
        f"plan.comparisons[{i}].{key}" for i in range(1, 1 + len(request["plan"]["comparisons"]))
        for key in ("hold_fixed", "measure", "correctness")
    ] + ["plan.stop"]
    for domain, label, count in (("sweep", "Sweep #92", 13), ("reversal", "List reversal", 3)):
        root = CONTROLS / domain
        if plan != (root / "plan.json").read_bytes():
            continue
        assert request["version"] == 2 and list(request) == FIELDS + ["public_contract"]
        files = request["public_contract"]
        declaration = (root / "public/contract.json").read_bytes()
        guide = (root / "public/contract.md").read_bytes()
        assert files == {
            "declaration": declaration.decode(), "guide": guide.decode(), "format": "quantities_v1",
        }
        assert len(json.loads(declaration)["checks"]) == count
        assert inputs["binding"] == {
            "name": label, "version": 1, "checks": count,
            "plan_content_sha256": sha(plan), "contract_sha256": sha(declaration),
            "guide_sha256": sha(guide), "format": "quantities_v1",
        }
        for word in ("stdin", "stdout", "holds", "fails", "blocked", "observations", "quantities",
                     "{name, value, unit}", "integer", "collector", "inability"):
            assert word in request["instructions"], word
        return
    assert list(request) == FIELDS and request["version"] == 1 and "binding" not in inputs
    assert generic(request) == canonical(request)


def verify_draft(record, raw, schema, approval):
    """Check the grant, the raw response and both identities, including frozen v1."""
    basis, inputs = record["basis"], record["inputs"]
    version = record["version"]
    request = json.loads(raw)
    assert raw == canonical(request) and len(raw) <= 192 * 1024
    assert version == request["version"] and sha(raw) == inputs["stdin_sha256"]
    assert schema == SCHEMA.read_bytes() and sha(schema) == inputs["schema_sha256"]
    decision = approval["entry"]["decision"]
    assert basis["source"] == approval["stamp"]["source"]
    assert basis["revision"] == decision["revision"] == request["revision"]
    assert basis["plan_sha256"] == approval["stamp"]["plan_sha256"] == decision["plan_sha256"]
    assert basis["decision"] == decision["id"]
    assert basis["decision_sha256"] == sha(canonical(approval))
    assert basis["assessment"] == decision["action"]["approve"]["assessment"]
    assert record["grant"] == {
        "name": f"evaluator-author-v{version}", "inputs_sha256": sha(canonical([basis, inputs])),
    }
    assert record["attempt"]["sent_ms"] is not None
    response = json.loads(record["attempt"]["completion"]["message"]["Ok"])
    assert response["version"] == 1
    answer = response["answer"]
    assert record["draft"] == {
        "version": version, "source_sha256": sha(answer["source"].encode()),
        "submission_sha256": sha(canonical([version, basis, inputs, record["grant"], record["attempt"]])),
    }
    return request, answer


def preparation_id(basis, inputs):
    key = [basis, inputs["number"], inputs["stdin_sha256"], inputs["schema_sha256"],
           inputs["settings"], inputs.get("binding")]
    return "prepare-" + sha(canonical(key))[:32]


def check_draft(lab, record, call, approval, inspected=None):
    """Compare the approved revision and the preview with the provider's actual inputs."""
    raw = (lab.login / f"{call}.stdin").read_bytes()
    schema = (lab.login / f"{call}.schema-bytes").read_bytes()
    assert (lab.login / f"{call}.schema").read_text() == sha(schema)
    request, answer = verify_draft(record, raw, schema, approval)
    basis, inputs = record["basis"], record["inputs"]
    interface(request, inputs)
    source = basis["source"]
    proposal = lab.settled(source["draft"], source["number"])
    assert sha(canonical(proposal)) == source["record_sha256"]
    assert request["brief"] == proposal["inputs"]["brief"]
    assert request["excerpts"] == proposal["selected"]
    first = identity(source, plan_from(proposal), [])
    parent = None if request["revision"] == 1 else sha(canonical(first))
    revision = identity(source, request["plan"], request["corrections"], parent)
    assert sha(canonical(revision)) == basis["plan_sha256"]
    history = events(lab, source["proposal"])
    assessment = next(e["entry"]["completion"] for e in history
                      if e["entry"].get("completion", {}).get("id") == basis["assessment"]["review"])
    assert assessment["assessment_sha256"] == basis["assessment"]["sha256"]
    critique = json.loads(assessment["result"]["message"]["Ok"])["answer"]
    assert request["methodology_limits"] == critique["limits"]
    assert inputs["id"] == preparation_id(basis, inputs)
    if inspected is not None:
        check_inspection(inspected, raw, schema)
    return request, answer


def check_inspection(text, raw, schema):
    """The display before consent and after a cold read reproduces both byte streams."""
    shown_schema = "  │ " + schema.decode().replace("\n", "\n  │ ")
    assert (f"stdin · SHA-256 {sha(raw)}\n  │ {raw.decode()}\n"
            f"Response schema · SHA-256 {sha(schema)}\n{shown_schema}\n") in text


def check_history(history, record):
    values = [record["inputs"], record["inputs"].get("binding", {}), record["basis"],
              record["grant"], record["draft"]]
    for item in values:
        for key, value in item.items():
            if key.endswith("_sha256"):
                assert value in history, key
    assert record["grant"]["name"] in history
    assert f"Author request v{record['version']} · Reply received · counted draft" in history
