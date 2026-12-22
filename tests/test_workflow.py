import sqlite3
import sys
import unittest
from datetime import date
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import workflow


class Workflow(unittest.TestCase):
    def setUp(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        db.execute("CREATE TABLE accounts(domain TEXT PRIMARY KEY,campaign TEXT NOT NULL,record TEXT NOT NULL)")
        config = dict(owner="Owner", sender="me@example.org", signature="Owner", calendar="https://example.org/book",
                      proof=["Exercise"], proof_sources={"Exercise": "https://example.org/demo"},
                      offer="Practice", holidays=["2027-01-06"])
        self.ctx = SimpleNamespace(db=db, today=date(2027, 1, 4), config=config, profile="example", campaign="test",
                                   claim=Mock(), release=Mock(), suppress=Mock(), check=Mock(return_value="clear"))
        self.row = dict(domain="www.Acme.example", signal_date="2027-01-01", signal_type="training",
                        fact="New training plan.", hypothesis="May need practice", source_url="https://acme.example",
                        scores=dict(workflow.WEIGHTS, problem=0), reasons={k: "synthetic" for k in workflow.WEIGHTS})
        self.verification = dict(contact="Alex", role="Lead", email="A@Acme.Example", verified_date="2027-01-02",
                                 verification="valid")
        self.copy = dict(proof="Exercise", question="How do you test?", ask="Request an example.",
                         alternative="Which tools?")

    def run_action(self, action, **data):
        if action in ("approve","contacted"):
            data.setdefault("draft_id",workflow.account(self.ctx,"acme.example").get("draft_id"))
        return workflow.handle(self.ctx, action, dict(domain="acme.example", **data))

    def test_stale_review(self):
        self.qualify()
        self.run_action("verify", **self.verification)
        old = self.run_action("draft", **self.copy)
        self.run_action("draft", **(self.copy | {"ask":"Schedule a call."}))
        with self.assertRaisesRegex(ValueError,"latest draft"):
            self.run_action("approve", reviewed=True, draft_id=old["draft_id"])

    def qualify(self):
        self.run_action("import", rows=[self.row])
        self.run_action("qualify", review="Fit checked")

    def contact(self):
        self.run_action("draft", **self.copy)
        self.run_action("approve", reviewed=True)
        return self.run_action("contacted", delivered=True)

    def start(self):
        self.qualify()
        self.run_action("verify", **self.verification)
        return self.contact()

    def test_monitor(self):
        self.row["scores"].update(activity=12.5, role=0)
        rec, = self.run_action("import", rows=[self.row])
        self.assertEqual((rec["status"], rec["score"]), ("monitor", 57.5))
        with self.assertRaises(ValueError):
            self.run_action("qualify", review="Not eligible")
        self.row.update(signal_date="2027-01-02", scores=workflow.WEIGHTS)
        rec, = self.run_action("import", rows=[self.row])
        self.assertEqual(rec["status"], "researched")
        self.ctx.check.return_value = "review required"
        with self.assertRaisesRegex(ValueError, "review required"):
            self.run_action("qualify", review="Another owner")

    def test_review_gates(self):
        self.qualify()
        self.run_action("verify", **dict(self.verification, verification="catch_all"))
        with self.assertRaises(ValueError):
            self.run_action("draft", **self.copy)
        self.run_action("verify", **self.verification)
        with self.assertRaises(ValueError):
            self.run_action("draft", **dict(self.copy, proof="Wrong"))
        with self.assertRaises(ValueError):
            self.run_action("draft", **self.copy, sender="other@example.org")
        self.run_action("draft", **self.copy)
        with self.assertRaises(ValueError):
            self.run_action("contacted", delivered=True)
        self.run_action("approve", reviewed=True)
        self.ctx.config["sender"] = "other@example.org"
        with self.assertRaises(ValueError):
            self.run_action("contacted", delivered=True)

    def test_sequence(self):
        first = self.start()
        self.assertEqual(first["next_date"], "2027-01-11")
        self.assertEqual(self.run_action("import", rows=[self.row]), [first])
        with self.assertRaises(ValueError):
            self.contact()
        self.ctx.today = date(2027, 1, 11)
        self.assertEqual(self.contact()["next_date"], "2027-01-18")
        self.ctx.today = date(2027, 1, 18)
        self.assertIsNone(self.contact()["next_date"])
        with self.assertRaises(ValueError):
            self.contact()

    def test_reply_cancels_pending_followup(self):
        self.start()
        self.ctx.today = date(2027, 1, 11)
        self.run_action("draft", **self.copy)
        self.run_action("approve", reviewed=True)
        self.run_action("reply", kind="interested")
        with self.assertRaises(ValueError):
            self.run_action("contacted", delivered=True)
        self.assertIsNone(self.run_action("reply", kind="opt-out")["next_action"])
        self.ctx.suppress.assert_called_once_with("acme.example", "a@acme.example")
        with self.assertRaises(ValueError):
            self.run_action("reply", kind="interested")

    def test_won(self):
        self.start()
        self.run_action("reply", kind="interested")
        for stage in ("discovery held", "opportunity", "proposal", "won"):
            rec = self.run_action("stage", status=stage, notes="Agreed scope",
                                  next_action="Call", next_date="2027-01-07")
            self.assertEqual(rec["history"][-1]["event"], stage)

    def test_handoff(self):
        self.start()
        with self.assertRaises(ValueError):
            self.run_action("handoff")
        self.run_action("handoff", agreed=True,to_profile="new",to_campaign="pilot")
        self.ctx.release.assert_called_once_with("acme.example", "a@acme.example","new","pilot")
        with self.assertRaises(ValueError):
            self.contact()
