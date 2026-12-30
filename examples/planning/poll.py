"""One offline proposal, methodology response and candidate. No experiment consent.

Only the released CLI writes decisions. This scripted planning exercise
has no access to the independent cases or their answers.
"""

import json

from evaluator import ask, finished, guard, start
from review import canonical, events, plan_from
from terminal import HERE, code, draft_id, sha

ROOT = HERE.parent / "evaluator-controls/poll"
QUESTION = "Should we independently confirm a shorter Sweep listing poll or keep 50 µs for now?"
CONTEXT = ("One warm Linux ARM64 tree. Compare 10 and 25 µs with stock, holding all safeguards "
           "fixed. All planning replies are offline scripts. Require separate evaluator review "
           "and experiment approval. No project work or measurements in this planning exercise.")
SOURCE = "a0690a0bbe808cec554e2ea77c215a31cf961a4edb900b8a7466e268fd356716"


def submission():
    fields = json.loads((ROOT / "submission.json").read_bytes())
    source = (ROOT / "evaluator.go").read_bytes()
    assert sha(source) == SOURCE
    return dict(kind=fields.pop("kind"), source=source.decode(), **fields)


def script(plan):
    # The temporary clients see the public contract and candidate only.
    return f"PLAN = {plan!r}\nPROGRAM = {submission()!r}\n" + '''
def poll_answer(request):
    role = request["role"]
    if role == "propose":
        assert len(request["excerpts"]) == 4
        return dict(kind="proposal", **PLAN)
    assert request["plan"] == PLAN
    if role == "methodology":
        return dict(
            kind="assessment", decision=PLAN["decision"], outcome="supported",
            conclusion="Which cap merits independent confirmation on this warm tree.",
            limits="One machine and workload. The wider CPU gap remains unexplained.",
            alternative="Wakeups or scheduling may offset lower polling cost.",
            decision_test="Require both order medians and 10 of 12 pairs. Hold on ambiguity.",
            question="",
            findings=[dict(severity="limitation", target="plan.resources", constraint="",
                           consequence="A single host limits generalization.",
                           repair="Confirm separately before adopting a change.",
                           basis="design", citations=[])],
        )
    assert role == "evaluator" and request["version"] == 2
    checks = json.loads(request["public_contract"]["declaration"])["checks"]
    assert [c["name"] for c in checks] == [
        "block", "pass", "latency_miss", "insufficient", "inconclusive"
    ]
    return PROGRAM
'''


def prepare(lab):
    plan = json.loads((ROOT / "plan.json").read_bytes())
    assert plan["decision"] == QUESTION
    lab.install(script(plan))
    lab.mode("poll")
    guard(lab)
    window = lab.open(args=("--review", QUESTION))
    draft = draft_id(window.transcript)
    window.enter("c", "Add context")
    window.enter(CONTEXT, "Draft saved locally")
    window.grant(window.preview())
    initial = lab.assessed(draft)
    proposal = initial["inputs"]["id"]
    assert canonical(plan_from(initial)) == (ROOT / "plan.json").read_bytes()
    window.close()
    review = lab.open(lab.empty, ("--review", proposal))
    prompt = review.enter("approve", "Approve plan v1 as written?")
    review.enter(code(prompt, "confirm"), "Plan v1 · approved")
    decision = events(lab, proposal)[-1]["entry"]["decision"]
    assert decision["action"]["approve"]["evaluator_review_required"]
    prompt = ask(review, 2)
    assert "5 required checks" in prompt
    inspected = review.enter("i", "Response schema · SHA-256")
    assert code(inspected) != code(prompt)
    start(review, inspected)
    record = finished(lab, proposal)
    review.close()
    lab.stop()
    assert [call["role"] for call in lab.calls()] == [
        "select", "propose", "methodology", "evaluator"
    ]
    request = (lab.login / "4.stdin").read_bytes()
    assert sha(request) == record["inputs"]["stdin_sha256"]
    interface = json.loads(request)["public_contract"]
    for key, name in (("declaration", "contract.json"), ("guide", "contract.md")):
        assert interface[key].encode() == (ROOT / "public" / name).read_bytes()
    assert record["draft"]["source_sha256"] == SOURCE
    assert record["basis"]["decision"] == decision["id"]
    return record
