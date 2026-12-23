import json
import sqlite3
import sys
import tempfile
import unittest
from unittest.mock import patch
from contextlib import closing
from datetime import date, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import sales


PROFILE = "personal"
CAMPAIGN = "team-training"
CONFIG = {
    "owner": "Alex Morgan",
    "sender": "alex@personal.example",
    "signature": "Alex Morgan",
    "calendar": "https://book.example/personal",
    "offer": "A hands-on AI coding workshop. Teams practise reviewing generated changes.",
    "target": "Engineering teams",
    "buyers": ["CTO"],
    "signals": ["Rollout", "Training"],
    "good_fit": ["Alpha", "Beta", "Gamma"],
    "poor_fit": ["A", "B", "C"],
    "exclusions": ["Students"],
    "samples": ["Draft one", "Draft two", "Draft three"],
    "proof": ["Our sample exercise helps teams review generated changes."],
    "proof_sources": {
        "Our sample exercise helps teams review generated changes.":
            "https://proof.example/personal-exercise",
    },
}


class DashboardAccuracyTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        previous_home = sales.HOME
        sales.HOME = Path(self.tmp.name)
        self.addCleanup(setattr, sales, "HOME", previous_home)
        self.act("init")
        self.act("configure", CONFIG)
        self.act("dashboard")
        self.db_path = sales.HOME / PROFILE / CAMPAIGN / "crm.db"
        self.research_counter = 0

    def act(self, action, data=None):
        return sales.run(PROFILE, CAMPAIGN, "live", 0, action, {} if data is None else data)

    def save_record(self, domain, **fields):
        record = dict(
            domain=domain,
            campaign=CAMPAIGN,
            profile=PROFILE,
            owner=CONFIG["owner"],
            history=[],
            touches=0,
            suppression=False,
            approved=False,
            expected_value=0,
            status="contacted",
            signal_type="Rollout",
        )
        record.update(fields)
        with closing(sqlite3.connect(self.db_path)) as db, db:
            db.execute(
                "INSERT INTO accounts VALUES (?,?,?)",
                (domain, CAMPAIGN, json.dumps(record)),
            )
        return record

    def add_research(self, domain="", charged_micro=None, status="done", verdict=None):
        self.research_counter += 1
        request_id = f"synthetic-request-{self.research_counter}"
        with closing(sqlite3.connect(self.db_path)) as db, db:
            db.execute(
                "INSERT INTO research VALUES (?,?,?,?,?,?,?,?,?,?)",
                (
                    CAMPAIGN,
                    request_id,
                    domain,
                    "verify" if verdict else ("buyer" if domain else "discover"),
                    "treg.people.search:free",
                    charged_micro,
                    date.today().isoformat(),
                    status,
                    verdict,
                    None,
                ),
            )

    def test_provider_checks_are_separate_from_saved_contacts(self):
        self.save_record("alpha.example", contacts=[])
        for status in ("valid", "catch_all", "invalid"):
            self.add_research("alpha.example", verdict=json.dumps(
                {"result": {"output": {"valid": status == "valid", "status": status}}}))
        self.add_research("alpha.example", verdict="bad data")
        self.add_research("alpha.example", verdict="{}", status="pending")
        board = self.act("dashboard")
        self.assertEqual(board["email_checks"], {"valid": 1, "catch_all": 1, "other": 2})
        self.assertEqual(board["accounts"][0]["contacts"], [])

    def test_research_preview_is_scoped_and_never_saves_or_promotes(self):
        domain = "alpha.example"
        email = "sam@alpha.example"
        person = dict(contact="Sam Lee", role="Director", source_url="https://alpha.example/team")
        self.save_record(domain, status="archived", archive_reason="Score below 50",
                         scores=dict(fit=15, activity=0, problem=0, offer=7.5, role=10), contacts=[person])
        with closing(sqlite3.connect(self.db_path)) as db, db:
            for op, body, output in [
                ("email", dict(domain=domain,full_name="Sam Lee"), dict(email=email)),
                ("verify", dict(email=email), dict(valid=True,status="valid")),
            ]:
                provider = sales.research.TOOLS[op]
                key = sales.research._digest([PROFILE,CAMPAIGN,"team",provider,body,None])
                db.execute("INSERT INTO research VALUES (?,?,?,?,?,?,?,?,?,?)",
                           (CAMPAIGN,key,domain,op,provider,0,date.today().isoformat(),"done",
                            json.dumps({"result":{"output":output}}),None))
        def preview(team):
            with patch.object(sales.research, "_active_team", return_value=team):
                return self.act("dashboard", {"preview_emails":True})["accounts"][0]
        row = preview("team")
        self.assertEqual(row["contacts"][0]["research_email"]["email"],email)
        self.assertEqual((row["priority_score"],row["priority_if_confirmed"]),(32.5,42.5))
        self.assertFalse(row["can_qualify"])
        self.assertEqual(preview("other")["contacts"],[person])
        self.assertEqual(self.act("leads")[0]["contacts"],[person])

    @staticmethod
    def groups_by_key(board):
        return {
            (group["week"], group["signal_type"]): group
            for group in board["weekly"]["groups"]
        }

    def test_cohort_math_spend_rates_and_duplicate_events(self):
        event_date = "2026-01-05"
        self.save_record(
            "alpha.example",
            first_contact="2026-01-05",
            delivered=True,
            signal_type="Rollout",
            status="won",
            reply="interested",
            history=[
                {"event": "contacted", "date": event_date},
                {"event": "interested", "date": event_date},
                {"event": "interested", "date": event_date},
                {"event": "discovery held", "date": event_date},
                {"event": "discovery held", "date": event_date},
                {"event": "opportunity", "date": event_date},
                {"event": "proposal", "date": event_date},
                {"event": "won", "date": event_date},
                {"event": "won", "date": event_date},
            ],
        )
        self.save_record(
            "beta.example",
            first_contact="2026-01-06",
            delivered=False,
            signal_type="Rollout",
            status="replied",
            reply="interested",
            history=[{"event": "interested", "date": "2026-01-06"}],
        )
        self.save_record(
            "gamma.example",
            first_contact="2026-01-06",
            delivered=True,
            signal_type="Training",
            status="contacted",
        )
        self.save_record(
            "delta.example",
            first_contact="2026-01-12",
            delivered=True,
            signal_type="Rollout",
            status="contacted",
        )
        self.save_record(
            "epsilon.example",
            signal_type="Training",
            status="researched",
        )

        self.add_research("alpha.example", charged_micro=100000)
        self.add_research("beta.example", charged_micro=200000)
        self.add_research("gamma.example", charged_micro=150000)
        self.add_research("", charged_micro=400000)
        self.add_research("", charged_micro=50000)

        board = self.act("dashboard")
        self.assertEqual(
            set(board),
            {"profile", "campaign", "today", "config", "accounts", "email_checks", "weekly", "pause"},
        )
        self.assertEqual(
            set(board["weekly"]),
            {"groups", "overdue", "objections", "recommendation", "finance"},
        )
        groups = self.groups_by_key(board)
        self.assertEqual(
            set(groups),
            {
                ("2026-01-05", "Rollout"),
                ("2026-01-05", "Training"),
                ("2026-01-12", "Rollout"),
                ("Uncontacted", "Training"),
                ("Unattributed", "Discovery"),
            },
        )
        expected_group_keys = {
            "week", "signal_type", "contacted", "delivered", "positive",
            "meetings", "opportunities", "proposals", "wins", "spend_usd",
            "positive_rate", "meeting_rate", "cost_per_meeting",
        }
        for group in groups.values():
            self.assertEqual(set(group), expected_group_keys)

        rollout = groups[("2026-01-05", "Rollout")]
        self.assertEqual(rollout["contacted"], 2)
        self.assertEqual(rollout["delivered"], 1)
        self.assertEqual(rollout["positive"], 1)
        self.assertEqual(rollout["meetings"], 1)
        self.assertEqual(rollout["opportunities"], 1)
        self.assertEqual(rollout["proposals"], 1)
        self.assertEqual(rollout["wins"], 1)
        self.assertEqual(rollout["spend_usd"], 0.3)
        self.assertEqual(rollout["positive_rate"], 1.0)
        self.assertEqual(rollout["meeting_rate"], 0.5)
        self.assertEqual(rollout["cost_per_meeting"], 0.3)

        training = groups[("2026-01-05", "Training")]
        self.assertEqual(training["contacted"], 1)
        self.assertEqual(training["delivered"], 1)
        self.assertEqual(training["positive"], 0)
        self.assertEqual(training["meetings"], 0)
        self.assertEqual(training["spend_usd"], 0.15)
        self.assertEqual(training["positive_rate"], 0.0)
        self.assertEqual(training["meeting_rate"], 0.0)
        self.assertIsNone(training["cost_per_meeting"])

        next_week = groups[("2026-01-12", "Rollout")]
        self.assertEqual(next_week["contacted"], 1)
        self.assertEqual(next_week["delivered"], 1)
        self.assertEqual(next_week["spend_usd"], 0)

        uncontacted = groups[("Uncontacted", "Training")]
        self.assertEqual(uncontacted["contacted"], 0)
        self.assertEqual(uncontacted["spend_usd"], 0)
        self.assertIsNone(uncontacted["positive_rate"])
        self.assertIsNone(uncontacted["meeting_rate"])
        self.assertIsNone(uncontacted["cost_per_meeting"])

        unattributed = groups[("Unattributed", "Discovery")]
        self.assertEqual(unattributed["contacted"], 0)
        self.assertEqual(unattributed["spend_usd"], 0.45)
        self.assertIsNone(unattributed["cost_per_meeting"])
        self.assertEqual(board["pause"], [])

    def test_deals_without_complete_history_are_counted_once(self):
        self.save_record(
            "proposal.example",
            first_contact="2026-01-07",
            delivered=True,
            status="proposal",
            history=[],
        )
        self.save_record(
            "lost.example",
            first_contact="2026-01-07",
            delivered=True,
            status="lost",
            history=[
                {"event": "discovery held", "date": "2026-01-07"},
                {"event": "opportunity", "date": "2026-01-07"},
            ],
        )
        group = self.groups_by_key(self.act("dashboard"))[("2026-01-05", "Rollout")]
        self.assertEqual(group["contacted"], 2)
        self.assertEqual(group["delivered"], 2)
        self.assertEqual(group["meetings"], 2)
        self.assertEqual(group["opportunities"], 2)
        self.assertEqual(group["proposals"], 1)
        self.assertEqual(group["wins"], 0)
        self.assertEqual(group["meeting_rate"], 1.0)

    def test_overdue_boundaries_and_response_pause(self):
        today = date.today()
        yesterday = str(today - timedelta(days=1))
        self.save_record(
            "due-today.example",
            first_contact="2026-01-05",
            delivered=True,
            status="contacted",
            next_date=str(today),
        )
        self.save_record(
            "past-contacted.example",
            first_contact="2026-01-05",
            delivered=True,
            status="contacted",
            next_date=yesterday,
        )
        self.save_record(
            "past-later.example",
            first_contact="2026-01-05",
            delivered=True,
            status="replied",
            reply="later",
            answered=False,
            next_date=yesterday,
        )
        self.save_record(
            "past-ooo.example",
            first_contact="2026-01-05",
            delivered=True,
            status="replied",
            reply="out of office",
            answered=False,
            next_date=yesterday,
        )
        board = self.act("dashboard")
        self.assertEqual(
            board["weekly"]["overdue"],
            ["past-contacted.example", "past-later.example", "past-ooo.example"],
        )
        self.assertNotIn("Overdue response", board["pause"])

        self.save_record(
            "past-interested.example",
            first_contact="2026-01-05",
            delivered=True,
            status="replied",
            reply="interested",
            answered=False,
            next_date=yesterday,
        )
        board = self.act("dashboard")
        self.assertEqual(
            board["weekly"]["overdue"],
            [
                "past-contacted.example",
                "past-interested.example",
                "past-later.example",
                "past-ooo.example",
            ],
        )
        self.assertEqual(board["pause"], ["Overdue response"])

    def test_repeated_bounces_count_distinct_recent_accounts(self):
        today = date.today()
        recent = str(today - timedelta(days=1))
        old = str(today - timedelta(days=7))
        future = str(today + timedelta(days=1))
        self.save_record(
            "one.example",
            history=[
                {"event": "bounce", "date": recent},
                {"event": "bounce", "date": str(today)},
            ],
        )
        self.save_record(
            "future.example",
            history=[{"event": "bounce", "date": future}],
        )
        self.save_record(
            "old.example",
            history=[{"event": "bounce", "date": old}],
        )
        self.assertNotIn("Repeated bounces", self.act("dashboard")["pause"])

        self.save_record(
            "two.example",
            history=[{"event": "bounce", "date": recent}],
        )
        self.assertIn("Repeated bounces", self.act("dashboard")["pause"])

    def test_unresolved_research_is_paused_once_and_spend_reconciles(self):
        self.save_record(
            "alpha.example",
            first_contact="2026-01-05",
            delivered=True,
            status="contacted",
        )
        self.add_research("alpha.example", charged_micro=125000, status="review")
        self.add_research("", charged_micro=None, status="pending")
        self.add_research("", charged_micro=0, status="resolved")
        board = self.act("dashboard")
        self.assertEqual(board["pause"], ["Review unresolved research"])
        groups = self.groups_by_key(board)
        self.assertEqual(groups[("2026-01-05", "Rollout")]["spend_usd"], 0.125)
        self.assertEqual(groups[("Unattributed", "Discovery")]["spend_usd"], 0)
        self.assertIsNone(groups[("Unattributed", "Discovery")]["cost_per_meeting"])

    def test_missing_signal_and_objection_recommendation(self):
        self.save_record(
            "missing-signal.example",
            first_contact="2026-01-05",
            delivered=True,
            status="contacted",
            signal_type=None,
        )
        groups = self.groups_by_key(self.act("dashboard"))
        self.assertEqual(groups[("2026-01-05", "Unknown")]["contacted"], 1)

        for domain, objection in [
            ("a-objection.example", "Time"),
            ("b-objection.example", "Time"),
            ("c-objection.example", "Price"),
            ("d-objection.example", "Budget"),
            ("e-objection.example", "Scope"),
        ]:
            self.save_record(
                domain,
                first_contact="2026-01-05",
                delivered=True,
                status="replied",
                reply="interested",
                answered=True,
                objection=objection,
            )
        board = self.act("dashboard")
        self.assertEqual(
            board["weekly"]["objections"],
            {"Time": 2, "Price": 1, "Budget": 1},
        )
        self.assertEqual(
            board["weekly"]["recommendation"],
            "Review the leading objection before changing the opener (2 recorded).",
        )

        self.save_record(
            "z-overdue.example",
            first_contact="2026-01-05",
            delivered=True,
            status="contacted",
            next_date=str(date.today() - timedelta(days=1)),
        )
        board = self.act("dashboard")
        self.assertEqual(
            board["weekly"]["recommendation"],
            "Resolve 1 overdue actions before adding accounts.",
        )


if __name__ == "__main__":
    unittest.main()
