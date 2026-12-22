import hmac
import json
import sqlite3
import sys
import tempfile
import unittest
from datetime import date, timedelta
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import prospects
import sales


PROFILE = "personal"
CAMPAIGN = "team-training"
CONFIG = {
    "owner": "Alex Morgan",
    "sender": "alex@personal.example",
    "signature": "Alex Morgan",
    "calendar": "https://book.example/personal",
    "offer": "A hands-on AI coding workshop for engineering teams.",
}


class ProspectsTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.previous_home = sales.HOME
        sales.HOME = Path(self.tmp.name)
        self.act("init")
        self.act("configure", CONFIG)

    def tearDown(self):
        sales.HOME = self.previous_home
        self.tmp.cleanup()

    def act(self, action, data=None, mode="live"):
        return sales.run(PROFILE, CAMPAIGN, mode, 0, action, {} if data is None else data)

    def prospect(self, data, mode="live"):
        return sales.run(PROFILE, CAMPAIGN, mode, 0, "prospect", data)

    def row(self, domain, scores=None, disqualifiers=None):
        return {
            "domain": domain,
            "signal_type": "Rollout",
            "signal_date": (date.today() - timedelta(days=2)).isoformat(),
            "fact": "Synthetic rollout announcement.",
            "hypothesis": "Synthetic review hypothesis.",
            "source_url": "https://evidence.example/report",
            "scores": scores or {"fit": 30, "activity": 25, "problem": 0, "offer": 15, "role": 10},
            "reasons": {key: "Synthetic evidence" for key in ("fit", "activity", "problem", "offer", "role")},
            "disqualifiers": disqualifiers or [],
        }

    def add_account(self, domain, scores=None, disqualifiers=None):
        self.act("import", {"rows": [self.row(domain, scores, disqualifiers)]})
        return self.account(domain)

    def account(self, domain):
        matches = [rec for rec in self.act("dashboard")["accounts"] if rec["domain"] == domain]
        self.assertEqual(len(matches), 1)
        return matches[0]

    def contact(self, domain, **overrides):
        data = {
            "domain": domain,
            "contact": "Mira Sen",
            "role": "Head of Engineering",
            "source_url": "https://evidence.example/mira",
        }
        data.update(overrides)
        return data

    def registry_key(self, value):
        db = sqlite3.connect(sales.HOME / "registry.db")
        try:
            salt = db.execute("SELECT value FROM salt WHERE id=1").fetchone()[0]
        finally:
            db.close()
        return hmac.digest(salt, value.strip().lower().encode(), "sha256").hex()

    def test_research_priority_tracks_contacts_without_inventing_demand(self):
        domain = "fixture.example"
        self.add_account(domain, dict(fit=15,activity=0,problem=0,offer=7.5,role=10))
        def lead():
            return self.act("lead",dict(domain=domain))
        self.assertEqual(lead()["temperature"],"cold")
        self.prospect(self.contact(domain))
        self.assertEqual(lead()["temperature"],"warm")
        self.prospect(self.contact(domain,email="mira@fixture.example",verification="valid",
                                   confirmed=True,verified_date=str(date.today()),
                                   verification_source="https://verify.example/test"))
        self.assertEqual(lead()["priority_score"],42.5)
        self.assertEqual(lead()["temperature"],"warm")
        self.assertFalse(lead()["can_qualify"])
        self.assertEqual(self.act("today")["research"][0]["domain"],domain)
        self.assertEqual(lead()["score"],32.5)

    def test_recent_need_and_verified_decision_maker_unlock_review_only(self):
        domain = "priority.example"
        self.add_account(domain, dict(fit=15,activity=0,problem=20,offer=7.5,role=10))
        self.assertFalse(self.act("lead",dict(domain=domain))["can_qualify"])
        self.prospect(self.contact(domain,email="mira@priority.example",verification="valid",
                                   confirmed=True,verified_date=str(date.today()),
                                   verification_source="https://verify.example/test"))
        lead = self.act("lead",dict(domain=domain))
        self.assertEqual(lead["temperature"],"hot")
        self.assertTrue(lead["can_qualify"])
        self.assertFalse(lead["approved"])
        self.act("qualify",dict(domain=domain,review="Synthetic buyer review"))
        with self.assertRaises(ValueError):
            self.act("draft",dict(domain=domain))

    def set_registry(self, value, owner=None, blocked=None):
        hashed = self.registry_key(value)
        db = sqlite3.connect(sales.HOME / "registry.db")
        try:
            with db:
                if owner is not None:
                    db.execute("UPDATE guard SET owner=? WHERE key=?", (owner, hashed))
                if blocked is not None:
                    db.execute("UPDATE guard SET blocked=? WHERE key=?", (blocked, hashed))
        finally:
            db.close()

    def edit_record(self, domain, changes):
        path = sales.HOME / PROFILE / CAMPAIGN / "crm.db"
        db = sqlite3.connect(path)
        try:
            with db:
                raw = db.execute("SELECT record FROM accounts WHERE domain=?", (domain,)).fetchone()[0]
                record = json.loads(raw)
                record.update(changes)
                db.execute("UPDATE accounts SET record=? WHERE domain=?", (json.dumps(record), domain))
        finally:
            db.close()

    def test_records_multiple_contacts_and_never_promotes_outreach(self):
        domain = "alpha.example"
        before = self.add_account(domain)
        self.assertEqual(before["status"], "researched")

        saved = self.prospect(self.contact(domain, email="mira@alpha.example"))
        self.assertEqual(saved["status"], "researched")
        self.assertFalse(saved.get("approved", False))
        self.assertNotIn("draft", saved)
        self.assertNotIn("email", saved)
        self.assertEqual(saved["contacts"], [{
            "contact": "Mira Sen",
            "role": "Head of Engineering",
            "source_url": "https://evidence.example/mira",
            "email": "mira@alpha.example",
        }])
        self.assertEqual(saved["history"][-1]["event"], "prospect")

        saved = self.prospect({
            "domain": domain,
            "contact": "Sam Lee",
            "role": "CTO",
            "source_url": "https://evidence.example/sam",
        })
        self.assertEqual(len(saved["contacts"]), 2)
        self.assertEqual(saved["contacts"][1]["contact"], "Sam Lee")
        self.assertNotIn("email", saved["contacts"][1])
        self.assertEqual(saved["status"], "researched")

        stored = self.account(domain)
        self.assertEqual(stored["contacts"], saved["contacts"])
        self.assertEqual(stored["status"], "researched")

    def test_batch_payload_and_preserve_existing_source_on_update(self):
        domain = "batch.example"
        self.add_account(domain)
        saved = self.prospect({
            "domain": domain,
            "contacts": [
                {"contact": "Mira Sen", "role": "Head of Engineering",
                 "source_url": "https://evidence.example/mira", "email": "mira@batch.example"},
                {"contact": "Sam Lee", "role": "CTO",
                 "source_url": "https://evidence.example/sam"},
            ],
        })
        self.assertEqual([c["contact"] for c in saved["contacts"]], ["Mira Sen", "Sam Lee"])

        updated = self.prospect({
            "domain": domain,
            "contact": "Mira Sen",
            "role": "VP Engineering",
            "source_url": "https://evidence.example/updated",
        })
        self.assertEqual(len(updated["contacts"]), 2)
        mira = updated["contacts"][0]
        self.assertEqual(mira["role"], "VP Engineering")
        self.assertEqual(mira["email"], "mira@batch.example")
        self.assertEqual(mira["source_url"], "https://evidence.example/mira")

    def test_allowed_statuses_and_archived_score_exception(self):
        cases = {
            "monitor.example": {"fit": 30, "activity": 12.5, "problem": 0, "offer": 15, "role": 10},
            "researched.example": None,
            "qualified.example": None,
            "archived-ok.example": {"fit": 15, "activity": 0, "problem": 0, "offer": 0, "role": 0},
        }
        for domain, scores in cases.items():
            with self.subTest(domain=domain):
                self.add_account(domain, scores)
                if domain == "qualified.example":
                    self.act("qualify", {"domain": domain, "review": "Synthetic review"})
                status = self.account(domain)["status"]
                saved = self.prospect(self.contact(domain))
                self.assertEqual(saved["status"], status)
                self.assertEqual(len(saved["contacts"]), 1)
                self.assertEqual(saved["history"][-1]["event"], "prospect")

    def test_rejects_disallowed_statuses_and_archived_exceptions(self):
        low_fit = "low-fit.example"
        self.add_account(low_fit, {"fit": 0, "activity": 0, "problem": 0, "offer": 0, "role": 0})
        self.assertEqual(self.account(low_fit)["status"], "archived")
        with self.assertRaisesRegex(ValueError, "not eligible for enrichment"):
            self.prospect(self.contact(low_fit))
        self.assertNotIn("contacts", self.account(low_fit))

        disqualified = "disqualified.example"
        self.add_account(disqualified, {"fit": 30, "activity": 0, "problem": 0, "offer": 0, "role": 0},
                         disqualifiers=["Students"])
        self.assertEqual(self.account(disqualified)["status"], "archived")
        with self.assertRaisesRegex(ValueError, "not eligible for enrichment"):
            self.prospect(self.contact(disqualified))
        self.assertNotIn("contacts", self.account(disqualified))

        other_reason = "other-reason.example"
        self.add_account(other_reason, {"fit": 15, "activity": 0, "problem": 0, "offer": 0, "role": 0})
        self.edit_record(other_reason, {"archive_reason": "Manual archive"})
        with self.assertRaisesRegex(ValueError, "not eligible for enrichment"):
            self.prospect(self.contact(other_reason))
        self.assertNotIn("contacts", self.account(other_reason))

        verified = "verified.example"
        self.add_account(verified)
        self.act("qualify", {"domain": verified, "review": "Synthetic review"})
        self.act("verify", {
            "domain": verified, "contact": "Mira Sen", "role": "Head of Engineering",
            "email": f"mira@{verified}", "verification": "valid",
            "verified_date": (date.today() - timedelta(days=1)).isoformat(),
        })
        self.assertEqual(self.account(verified)["status"], "verified")
        with self.assertRaisesRegex(ValueError, "not eligible for enrichment"):
            self.prospect(self.contact(verified))

    def test_eligible_checks_guard_and_exceptions_directly(self):
        ctx = SimpleNamespace(check=Mock(return_value="clear"))
        for status in ("monitor", "researched", "qualified"):
            record = {"domain": "fit.example", "status": status}
            self.assertIs(prospects.eligible(ctx, record), record)
        archived = {
            "domain": "fit.example", "status": "archived",
            "scores": {"fit": 15}, "disqualifiers": [], "archive_reason": "Score below 50",
        }
        self.assertIs(prospects.eligible(ctx, archived), archived)
        for change in (
            {"scores": {"fit": 0}},
            {"disqualifiers": ["Students"]},
            {"archive_reason": "Other"},
            {"status": "verified"},
            {"suppression": True},
        ):
            with self.subTest(change=change):
                with self.assertRaises(ValueError):
                    prospects.eligible(ctx, dict(archived, **change))
        ctx.check.return_value = "review required"
        with self.assertRaisesRegex(ValueError, "review required"):
            prospects.eligible(ctx, {"domain": "fit.example", "status": "researched"})

    def test_ownership_and_suppression_validation(self):
        domain = "guarded.example"
        self.add_account(domain)
        self.set_registry(domain, owner="other/other")
        with self.assertRaisesRegex(ValueError, "review required"):
            self.prospect(self.contact(domain))
        self.assertNotIn("contacts", self.account(domain))

        blocked_domain = "blocked.example"
        self.add_account(blocked_domain)
        self.set_registry(blocked_domain, blocked=1)
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.prospect(self.contact(blocked_domain))
        self.assertNotIn("contacts", self.account(blocked_domain))

        email = "mira@email-blocked.example"
        self.add_account("email-blocked.example")
        db = sqlite3.connect(sales.HOME / "registry.db")
        try:
            with db:
                db.execute("INSERT OR REPLACE INTO guard VALUES(?,?,1)",
                           (self.registry_key(email), "other/other"))
        finally:
            db.close()
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.prospect(self.contact("email-blocked.example", email=email))
        self.assertNotIn("contacts", self.account("email-blocked.example"))

    def test_verification_requires_explicit_today_confirmation_and_https(self):
        domain = "verify.example"
        self.add_account(domain)
        today = date.today().isoformat()
        base = self.contact(domain, email=f"mira@{domain}", verification="valid",
                            confirmed=True, verified_date=today,
                            verification_source="https://verify.example/check")
        failures = [
            dict(base, verification="invalid"),
            dict(base, verification="unknown"),
            {k: v for k, v in base.items() if k != "confirmed"},
            dict(base, confirmed=False),
            dict(base, confirmed=1),
            dict(base, verified_date=(date.today() - timedelta(days=1)).isoformat()),
            dict(base, verified_date=(date.today() + timedelta(days=1)).isoformat()),
            dict(base, verification_source="http://verify.example/check"),
            dict(base, verification_source="ftp://verify.example/check"),
            dict(base, verification_source="not a url"),
            {k: v for k, v in base.items() if k != "verification_source"},
            {k: v for k, v in base.items() if k != "verified_date"},
            {k: v for k, v in base.items() if k != "verification"},
        ]
        for payload in failures:
            with self.subTest(payload=payload):
                with self.assertRaises(ValueError):
                    self.prospect(payload)
        self.assertNotIn("contacts", self.account(domain))

        with self.assertRaises(ValueError):
            self.prospect({k:v for k,v in base.items() if k != "email"})
        saved = self.prospect(base)
        with self.assertRaises(ValueError):
            self.prospect(self.contact(domain, email=f"changed@{domain}"))
        self.assertEqual(saved["status"], "researched")
        self.assertEqual(saved["contacts"], [{
            "contact": "Mira Sen",
            "role": "Head of Engineering",
            "source_url": "https://evidence.example/mira",
            "email": f"mira@{domain}",
            "verification": "valid",
            "verified_date": today,
            "verification_source": "https://verify.example/check",
        }])

    def test_does_not_overwrite_email_of_another_person(self):
        domain = "people.example"
        self.add_account(domain)
        self.prospect(self.contact(domain, email=f"mira@{domain}"))
        with self.assertRaisesRegex(ValueError, "email"):
            self.prospect({
                "domain": domain,
                "contact": "Sam Lee",
                "role": "CTO",
                "source_url": "https://evidence.example/sam",
                "email": f"mira@{domain}",
            })
        stored = self.account(domain)
        self.assertEqual(len(stored["contacts"]), 1)
        self.assertEqual(stored["contacts"][0]["contact"], "Mira Sen")
        self.assertEqual(stored["contacts"][0]["email"], f"mira@{domain}")

        primary = "primary.example"
        self.add_account(primary)
        self.edit_record(primary, {"contact": "Sam Lee", "email": f"sam@{primary}"})
        with self.assertRaisesRegex(ValueError, "email"):
            self.prospect(self.contact(primary, email=f"sam@{primary}"))
        saved = self.prospect(self.contact(primary, email=f"mira@{primary}"))
        self.assertEqual(saved["contact"], "Sam Lee")
        self.assertEqual(saved["email"], f"sam@{primary}")
        self.assertEqual(saved["contacts"][0]["email"], f"mira@{primary}")

    def test_dry_mode_and_strict_payload_fields(self):
        domain = "strict.example"
        self.add_account(domain)
        planned = self.prospect(self.contact(domain, email=f"mira@{domain}"), mode="dry")
        self.assertEqual(len(planned["contacts"]), 1)
        self.assertNotIn("contacts", self.account(domain))

        for payload in (
            self.contact(domain, status="qualified"),
            self.contact(domain, approved=True),
            {"domain": domain, "contacts": [self.contact(domain)], "status": "qualified"},
            {"domain": domain, "contacts": []},
            self.contact(domain, email="mira@other.example"),
        ):
            with self.subTest(payload=payload):
                with self.assertRaises(ValueError):
                    self.prospect(payload)
        self.assertNotIn("contacts", self.account(domain))
        with self.assertRaises(ValueError):
            prospects.handle(SimpleNamespace(), "other", {})


if __name__ == "__main__":
    unittest.main()
