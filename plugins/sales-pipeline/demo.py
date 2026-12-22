"""Launch an isolated fictional workshop pipeline, discarded on exit."""
from datetime import date, timedelta
import json
from pathlib import Path
from tempfile import TemporaryDirectory

import sales


def seed():
    if (sales.HOME / "demo").exists():
        raise ValueError("Demo requires a fresh workspace")

    def execute(action, data):
        if action in sales.RESEARCH:
            raise ValueError("External research is disabled in the demo")
        return sales.run("demo", "code-review", "live", "0", action, data)

    path = Path(execute("init", {})["config"])
    cfg = json.loads(path.read_text(encoding="utf8"))
    proof = "Our practice exercise includes a generated patch and a failing test."
    cfg.update(owner="Sam Rao", sender="sam@studio.example", signature="Sam Rao",
               calendar="https://studio.example/book", offer="A code review exercise for your team",
               target="Engineering teams adopting AI coding assistants",
               buyers=["Head of Engineering"], signals=["Rollout", "Training"],
               exclusions=["No engineering team"], proof=[proof],
               proof_sources={proof: "https://studio.example/exercise"})
    path.write_text(json.dumps(cfg, indent=2), encoding="utf8")
    today = date.fromisoformat(execute("dashboard", {})["today"])
    for i, (company, name, goal) in enumerate([
        ("lakefield", "Mira Sen", "replied"),
        ("fernhill", "Jan Lee", "information"),
        ("daybridge", "Tara Roy", "drafted"),
        ("orbitlane", "Dan Quinn", "ready"),
        ("maplebyte", "Ana Ray", "qualified"),
        ("northmill", "Alex Park", "researched"),
        ("tidecode", "Kiran Patel", "contacted"),
        ("redkite", "Kim Ross", "opportunity"),
        ("goldcrest", "Jay Shah", "proposal"),
        ("pineworks", "Leah Ng", "won"),
        ("birchlens", "Dev Joshi", "monitor"),
        ("sunbrook", "Eva Wong", "opt-out"),
    ]):
        domain = company + ".example"
        signal, fact = (("Training", "Your engineering blog announced an AI training week.") if i % 2
                        else ("Rollout", "Your team announced a coding assistant pilot."))
        scores = dict(fit=30, activity=25, problem=0, offer=15, role=10)
        reasons = dict(fit="Local engineering team of 80", activity=fact, problem="No reported issue",
                       offer="Patch review fits a team session", role="Engineering leader listed")
        if goal == "monitor":
            scores.update(role=0, offer=7.5)
            reasons.update(role="Unknown owner", offer="Format still unclear")
        row = dict(domain=domain, signal_type=signal, signal_date=str(today - timedelta(days=i + 1)),
                   fact=fact, hypothesis="Review practice may help new users.",
                   source_url=f"https://{domain}/engineering", scores=scores, reasons=reasons)
        execute("import", {"rows": [row]})
        if goal in ("monitor", "researched"):
            continue
        steps = [
            ("qualified", "qualify", dict(review="Confirmed rollout and team size")),
            ("verified", "verify", dict(contact=name, role="Head of Engineering",
                email=f"{name.split()[0].lower()}@{domain}", verification="valid", verified_date=str(today))),
            ("drafted", "draft", dict(proof=proof, question="How do reviewers check generated code?",
                alternative="What does the team test first?", ask="Reply for a copy of the exercise.")),
            ("ready", "approve", dict(reviewed=True)),
            ("contacted", "contacted", dict(delivered=True)),
            ("replied", "reply", dict(kind="interested")),
        ]
        if goal in ("information", "opt-out"):
            steps[-1] = (goal, "reply", dict(kind=goal))
        for stage, task in [("discovery held", "Share session outline"),
                            ("opportunity", "Confirm sponsor and fee"),
                            ("proposal", "Review scope with sponsor"),
                            ("won", "Schedule workshop")]:
            steps.append((stage, "stage", dict(status=stage, next_action=task,
                          notes="Engineering lead requested a session for 12 developers.",
                          expected_value=2500, next_date=str(today + timedelta(days=1 + i % 5)))))
        for status, action, payload in steps:
            if action in ("approve","contacted"):
                payload["draft_id"] = record["draft_id"]
            record = execute(action, dict(domain=domain, **payload))
            if status == goal:
                break
    return execute


if __name__ == "__main__":
    import server
    import sys
    with TemporaryDirectory() as tmp:
        sales.HOME = Path(tmp)
        seed()
        directory = sales.workspace.Directory(sales.HOME,sales.run,sales.slug)
        directory.select(sales.HOME,'demo','code-review')
        server.serve(directory.execute, launch='--open' in sys.argv)
