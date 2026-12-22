import json
import sqlite3
import sys
import unittest
from datetime import date
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import research


class ResearchTests(unittest.TestCase):
    def setUp(self):
        db = sqlite3.connect(":memory:", isolation_level=None)
        self.addCleanup(db.close)
        db.row_factory = sqlite3.Row
        research.setup(db)
        db.execute("CREATE TABLE accounts(domain TEXT PRIMARY KEY,campaign TEXT,record TEXT)")
        self.ctx = SimpleNamespace(db=db, profile="personal", campaign="test", today=date(2027, 1, 4),
                                   mode="live", budget=0, check=Mock(return_value="clear"))
        self.data = {"operation": "discover", "inputs": {"q": "engineering", "limit": 5}}
        self.response = {
            "result": {"output": {"companies": []}, "_treg": {"served_by": "fixture"}},
            "_treg": {"http_status": 200, "charged_micro": 0, "call_id": "example"},
        }
        self.team = "one"
        mock = patch.object(research, "_treg", side_effect=self.run_cli)
        mock.start()
        self.addCleanup(mock.stop)
        self.calls = []

    def run_cli(self, command, *args, body=None):
        if command == "catalog":
            return {"endpoint":{"daily_free":{"left":getattr(self,"remaining",1)}}}
        if command == "whoami":
            return {"team": self.team, "registry":"https://treg.to"}
        self.assertEqual(command, "call")
        self.calls.append((args, body))
        return self.response

    def approved(self):
        quote = research.handle(self.ctx, "quote", self.data)
        return dict(self.data, approved=True, approval_id=quote["approval_id"])

    def test_exhausted_after_quote(self):
        approved = self.approved()
        self.remaining = 0
        with self.assertRaisesRegex(ValueError,"free allowance"):
            research.handle(self.ctx,"lookup",approved)
        self.assertEqual(self.calls,[])

    def test_only_approved_exact_request(self):
        approved = self.approved()
        for changes in [{"approved": 1}, {"inputs": {"q": "other"}}, {"inputs": {"q": "x", "limit": 6}}]:
            with self.assertRaises(ValueError):
                research.handle(self.ctx, "lookup", approved | changes)
        self.ctx.mode = "dry"
        with self.assertRaises(ValueError):
            research.handle(self.ctx, "lookup", approved)
        self.ctx.mode = "live"
        self.team = "two"
        with self.assertRaises(ValueError):
            research.handle(self.ctx, "lookup", approved)
        self.assertEqual(self.calls, [])

    def test_once_free_only_and_ledger(self):
        approved = self.approved()
        for _ in range(2):
            self.assertEqual(research.handle(self.ctx, "lookup", approved), self.response)
        self.assertEqual(len(self.calls), 1)
        self.assertEqual(self.calls[0][0][0], "treg.companies.search:free")
        row = self.ctx.db.execute("SELECT status,provider,charged_micro FROM research").fetchone()
        self.assertEqual(tuple(row), ("done", "fixture", 0))

    def test_unexpected_cost_stops_and_is_recorded(self):
        approved = self.approved()
        self.response["_treg"]["charged_micro"] = 5
        for _ in range(2):
            with self.assertRaises(ValueError):
                research.handle(self.ctx, "lookup", approved)
        self.assertEqual(len(self.calls), 1)
        row = self.ctx.db.execute("SELECT status,charged_micro FROM research").fetchone()
        self.assertEqual(tuple(row), ("review", 5))

    def test_contact_gates(self):
        domain = "example.org"
        self.data = dict(operation="verify", domain=domain, inputs={"email": "test@example.org"})
        for status in ["verified", "archived", "monitor", "qualified"]:
            record = dict(domain=domain, status=status, profile=self.ctx.profile, campaign=self.ctx.campaign)
            self.ctx.db.execute("INSERT OR REPLACE INTO accounts VALUES (?, ?, ?)",
                                (domain, "test", json.dumps(record)))
            self.ctx.check.return_value = "blocked" if status in ("monitor","qualified") else "clear"
            with self.assertRaises(ValueError):
                self.approved()
            if status == "monitor":
                self.ctx.check.return_value = "clear"
                self.assertIn("approval_id", self.approved())
        self.ctx.check.return_value = "clear"
        approved = self.approved()
        research.handle(self.ctx, "lookup", approved)
        self.assertEqual(self.calls[0][0][0], "treg.people.email.verify:free")
        self.ctx.check.assert_called_with(domain, "test@example.org")
