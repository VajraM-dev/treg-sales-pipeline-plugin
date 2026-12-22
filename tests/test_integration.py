import csv
import io
import json
import sqlite3
import sys
import tempfile
import unittest
from contextlib import contextmanager
from datetime import date, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import sales


PROFILES = {
    "personal": {
        "campaign": "team-training",
        "owner": "Alex Morgan",
        "sender": "alex@personal.example",
        "signature": "Alex Morgan",
        "calendar": "https://book.example/personal",
        "offer": "A hands-on AI coding workshop. Teams practise reviewing generated changes.",
        "proof": "Our sample exercise helps teams review generated changes.",
        "proof_source": "https://proof.example/personal-exercise",
    },
    "team": {
        "campaign": "process-review",
        "owner": "Delivery Team",
        "sender": "team@team.example",
        "signature": "Alex Morgan, Delivery team",
        "calendar": "https://book.example/team",
        "offer": "A workflow assessment. Map source tracing and human review.",
        "proof": "A synthetic process walkthrough shows source traceability.",
        "proof_source": "https://proof.example/team-process",
    },
}


class IntegrationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.previous_home = sales.HOME
        sales.HOME = Path(self.tmp.name)

    def tearDown(self):
        sales.HOME = self.previous_home
        self.tmp.cleanup()

    @contextmanager
    def fresh_home(self):
        with tempfile.TemporaryDirectory() as tmp:
            previous = sales.HOME
            sales.HOME = Path(tmp)
            try:
                yield Path(tmp)
            finally:
                sales.HOME = previous

    @staticmethod
    def other(profile):
        return "team" if profile == "personal" else "personal"

    @staticmethod
    def past_day(days):
        return (date.today() - timedelta(days=days)).isoformat()

    def act(self, profile, action, data=None, mode="live"):
        return sales.run(
            profile,
            PROFILES[profile]["campaign"],
            mode,
            0,
            action,
            {} if data is None else data,
        )

    def setup_profile(self, profile):
        cfg = PROFILES[profile]
        folder = sales.HOME / profile / cfg["campaign"]
        config_path = folder / "config.json"
        if config_path.exists():
            return cfg["campaign"], config_path
        created = self.act(profile, "init")
        config_path = Path(created["config"])
        self.act(profile, "configure", {
            key: cfg[key] for key in ("owner", "sender", "signature", "calendar", "offer")
        })
        raw = json.loads(config_path.read_text(encoding="utf-8"))
        raw["proof"] = [cfg["proof"]]
        raw["proof_sources"] = {cfg["proof"]: cfg["proof_source"]}
        config_path.write_text(json.dumps(raw, indent=2), encoding="utf-8")
        return cfg["campaign"], config_path

    def row(self, domain, signal_type="Rollout", signal_date=None):
        if signal_date is None:
            signal_date = self.past_day(4)
        scores = {"fit": 30, "activity": 25, "problem": 0, "offer": 15, "role": 10}
        reasons = {key: "Synthetic evidence" for key in scores}
        return {
            "domain": domain,
            "signal_type": signal_type,
            "signal_date": signal_date,
            "fact": "The team announced a new internal programme.",
            "hypothesis": "A structured review may help the team.",
            "source_url": "https://evidence.example/report",
            "scores": scores,
            "reasons": reasons,
        }

    def import_row(self, profile, domain, signal_type="Rollout", signal_date=None, mode="live"):
        result = self.act(
            profile,
            "import",
            {"rows": [self.row(domain, signal_type=signal_type, signal_date=signal_date)]},
            mode=mode,
        )
        return result[0]

    def qualify_verify(
        self,
        profile,
        domain,
        contact="Mira Sen",
        role="Head of Engineering",
        email=None,
        verification="valid",
        signal_type="Rollout",
        signal_date=None,
    ):
        self.import_row(profile, domain, signal_type=signal_type, signal_date=signal_date)
        self.act(profile, "qualify", {"domain": domain, "review": "Fit and ownership checked"})
        if email is None:
            email = f"{contact.split()[0].lower()}@{domain}"
        return self.act(profile, "verify", {
            "domain": domain,
            "contact": contact,
            "role": role,
            "email": email,
            "verified_date": self.past_day(2),
            "verification": verification,
        })

    def draft_payload(self, profile, domain):
        return {
            "domain": domain,
            "proof": PROFILES[profile]["proof"],
            "question": "What do reviewers check first?",
            "alternative": "Which part would help most?",
            "ask": "Reply with a good time for a short call.",
        }

    def draft(self, profile, domain):
        return self.act(profile, "draft", self.draft_payload(profile, domain))

    def approve(self, profile, domain):
        return self.act(profile, "approve", {"domain": domain, "reviewed": True, "draft_id": self.account(profile,domain)["draft_id"]})

    def contact(self, profile, domain, delivered=True):
        return self.act(profile, "contacted", {"domain": domain, "delivered": delivered, "draft_id": self.account(profile,domain)["draft_id"]})

    def account(self, profile, domain):
        matches = [
            record for record in self.act(profile, "dashboard")["accounts"]
            if record["domain"] == domain
        ]
        self.assertEqual(len(matches), 1)
        return matches[0]

    def test_replacement_and_three_profile_opt_out(self):
        self.setup_profile("personal")
        self.setup_profile("team")
        sales.run("music","single","live",0,"init",{})
        domain = "signal.example"
        self.qualify_verify("personal",domain,verification="invalid")
        self.act("personal","replace",dict(domain=domain,review="New owner confirmed"))
        self.assertEqual(self.act("personal","check",dict(domain=domain,email="mira@signal.example"))["guard"],"blocked")
        self.act("personal","verify",dict(domain=domain,email="new@signal.example",role="CTO",
                 contact="New Buyer",verified_date=self.past_day(1),verification="valid"))
        self.act("personal","reply",dict(domain=domain,kind="opt-out"))
        for profile,campaign in [("personal","team-training"),("team","process-review"),("music","single")]:
            self.assertEqual(sales.run(profile,campaign,"dry",0,"check",{"domain":domain}),{"guard":"blocked"})

    def test_registry_and_record_mismatch(self):
        _,path = self.setup_profile("personal")
        self.import_row("personal","guard.example")
        with sqlite3.connect(path.parent/"crm.db") as db:
            db.execute("UPDATE accounts SET record=json_set(record,'$.profile','other')")
        db.close()
        for action in ["dashboard","export"]:
            with self.assertRaisesRegex(ValueError,"profile mismatch"):
                self.act("personal",action)
        with sqlite3.connect(sales.HOME/"registry.db") as db:
            db.execute("UPDATE salt SET value=randomblob(32)")
        db.close()
        with self.assertRaisesRegex(ValueError,"Registry mismatch"):
            self.act("personal","dashboard")

    def test_duplicate_import_and_cross_profile_conflict(self):
        for profile in PROFILES:
            other = self.other(profile)
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    self.setup_profile(other)
                    domain = f"duplicate-{profile}.example"
                    signal_date = self.past_day(5)
                    first = self.import_row(profile, domain, signal_date=signal_date)
                    again = self.import_row(profile, domain, signal_date=signal_date)
                    self.assertEqual(first["domain"], domain)
                    self.assertEqual(len(again["history"]), 1)
                    self.assertEqual(again["history"], first["history"])

                    self.qualify_verify(profile, domain, signal_date=signal_date)
                    self.draft(profile, domain)
                    self.approve(profile, domain)
                    contacted = self.contact(profile, domain, delivered=True)
                    self.assertEqual(contacted["status"], "contacted")
                    self.assertEqual(contacted["touches"], 1)

                    before = self.account(profile, domain)
                    rerun = self.import_row(profile, domain, signal_date=signal_date)
                    self.assertEqual(rerun["status"], "contacted")
                    self.assertEqual(rerun["touches"], 1)
                    self.assertEqual(len(rerun["history"]), len(before["history"]))
                    self.assertEqual(
                        [record["domain"] for record in self.act(profile, "dashboard")["accounts"]],
                        [domain],
                    )

                    with self.assertRaisesRegex(ValueError, "review required"):
                        self.import_row(other, domain, signal_date=signal_date)
                    other_accounts = self.act(other, "dashboard")["accounts"]
                    self.assertNotIn(domain, [record["domain"] for record in other_accounts])

    def test_handoff_releases_ownership_and_blocks_original(self):
        for profile in PROFILES:
            other = self.other(profile)
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    self.setup_profile(other)
                    domain = f"handoff-{profile}.example"
                    email = f"mira@{domain}"
                    self.qualify_verify(profile, domain, email=email)

                    with self.assertRaisesRegex(ValueError, "review required"):
                        self.import_row(other, domain)

                    with self.assertRaisesRegex(ValueError, "agreement required"):
                        self.act(profile, "handoff", {"domain": domain})
                    self.assertEqual(self.account(profile, domain)["status"], "verified")

                    self.draft(profile,domain)
                    self.approve(profile,domain)
                    self.contact(profile,domain)
                    handed = self.act(profile, "handoff", {"domain": domain, "agreed": True,
                        "to_profile":other,"to_campaign":PROFILES[other]["campaign"]})
                    self.assertEqual(handed["status"], "handed off")
                    self.assertIsNone(handed["next_action"])
                    self.assertIsNone(handed["next_date"])
                    self.assertFalse(handed["approved"])
                    self.assertEqual(self.account(profile, domain)["guard"], "review required")

                    with self.assertRaisesRegex(ValueError, "review required"):
                        self.act(profile, "reply", {"domain": domain, "kind": "interested"})

                    rehomed = self.import_row(other, domain)
                    self.assertEqual(rehomed["profile"], other)
                    self.act(other, "qualify", {"domain": domain, "review": "Accepted after handoff"})
                    verified = self.act(other, "verify", {
                        "domain": domain,
                        "contact": "Mira Sen",
                        "role": "Head of Engineering",
                        "email": email,
                        "verified_date": self.past_day(2),
                        "verification": "valid",
                    })
                    self.assertEqual(verified["status"], "verified")
                    self.assertEqual(self.account(profile, domain)["status"], "handed off")

    def test_opt_out_suppresses_across_profiles(self):
        for profile in PROFILES:
            other = self.other(profile)
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    self.setup_profile(other)
                    domain = f"optout-{profile}.example"
                    email = f"mira@{domain}"
                    self.qualify_verify(profile, domain, email=email)
                    self.draft(profile, domain)
                    self.approve(profile, domain)
                    self.contact(profile, domain, delivered=True)

                    closed = self.act(profile, "reply", {"domain": domain, "kind": "opt-out"})
                    self.assertTrue(closed["suppression"])
                    self.assertEqual(closed["status"], "closed")
                    self.assertEqual(closed["reply"], "opt-out")
                    self.assertIsNone(closed["next_action"])
                    self.assertIsNone(closed["next_date"])
                    self.assertFalse(closed["approved"])
                    self.assertEqual(self.act(profile, "dashboard")["pause"], [])

                    with self.assertRaisesRegex(ValueError, "blocked"):
                        self.import_row(other, domain)
                    other_accounts = self.act(other, "dashboard")["accounts"]
                    self.assertNotIn(domain, [record["domain"] for record in other_accounts])

                    with self.assertRaisesRegex(ValueError, "blocked"):
                        self.act(profile, "handoff", {"domain": domain, "agreed": True})
                    with self.assertRaisesRegex(ValueError, "blocked"):
                        self.act(profile, "reply", {"domain": domain, "kind": "interested"})

    def test_dry_runs_roll_back_and_dry_init_writes_nothing(self):
        for profile in PROFILES:
            other = self.other(profile)
            with self.subTest(profile=profile):
                with self.fresh_home():
                    folder = sales.HOME / profile / PROFILES[profile]["campaign"]
                    planned = self.act(profile, "init", mode="dry")
                    self.assertEqual(planned, {"would_create": str(folder)})
                    self.assertFalse(folder.exists())
                    self.assertFalse((sales.HOME / "registry.db").exists())

                    _, config_path = self.setup_profile(profile)
                    original = json.loads(config_path.read_text(encoding="utf-8"))
                    saved = self.act(
                        profile, "configure", {"sender": "dry@example.org"}, mode="dry"
                    )
                    self.assertFalse(saved["saved"])
                    self.assertEqual(
                        json.loads(config_path.read_text(encoding="utf-8"))["sender"],
                        original["sender"],
                    )

                    self.setup_profile(other)
                    dry_domain = f"dry-claim-{profile}.example"
                    dry_record = self.import_row(profile, dry_domain, mode="dry")
                    self.assertEqual(dry_record["status"], "researched")
                    self.assertFalse((folder / "crm.db").exists())
                    self.assertEqual(self.act(profile, "dashboard")["accounts"], [])

                    claimed = self.import_row(other, dry_domain)
                    self.assertEqual(claimed["profile"], other)

                    live_domain = f"live-{profile}.example"
                    live_record = self.import_row(profile, live_domain)
                    self.assertEqual(live_record["status"], "researched")
                    self.assertTrue((folder / "crm.db").exists())

                    dry_qualified = self.act(
                        profile,
                        "qualify",
                        {"domain": live_domain, "review": "Dry review"},
                        mode="dry",
                    )
                    self.assertEqual(dry_qualified["status"], "qualified")
                    self.assertEqual(dry_qualified["history"][-1]["event"], "qualify")

                    unchanged = self.account(profile, live_domain)
                    self.assertEqual(unchanged["status"], "researched")
                    self.assertEqual(len(unchanged["history"]), 1)

                    live_qualified = self.act(
                        profile, "qualify", {"domain": live_domain, "review": "Live review"}
                    )
                    self.assertEqual(live_qualified["status"], "qualified")
                    self.assertEqual(len(live_qualified["history"]), 2)

    def test_approval_invalidated_by_config_change_and_new_evidence(self):
        for profile in PROFILES:
            other = self.other(profile)
            cfg = PROFILES[profile]
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    domain = f"approval-{profile}.example"
                    email = f"mira@{domain}"
                    self.qualify_verify(
                        profile, domain, email=email, signal_date=self.past_day(5)
                    )
                    drafted = self.draft(profile, domain)
                    self.assertEqual(drafted["status"], "drafted")
                    self.assertFalse(drafted["approved"])
                    self.assertEqual(drafted["draft"]["sender"], cfg["sender"])
                    self.assertEqual(drafted["draft"]["recipient"], email)
                    body = drafted["draft"]["body"]
                    self.assertIn(cfg["proof"], body)
                    self.assertIn(cfg["calendar"], body)
                    self.assertIn(cfg["signature"], body)
                    self.assertNotIn(PROFILES[other]["calendar"], body)
                    self.assertNotIn(PROFILES[other]["proof"], body)
                    self.assertNotEqual(PROFILES[other]["sender"], drafted["draft"]["sender"])

                    with self.assertRaisesRegex(ValueError, "explicit human review required"):
                        self.act(profile, "approve", {"domain": domain})
                    ready = self.approve(profile, domain)
                    self.assertEqual(ready["status"], "ready")
                    self.assertTrue(ready["approved"])

                    new_calendar = f"https://book.example/updated-{profile}"
                    self.act(profile, "configure", {"calendar": new_calendar})
                    with self.assertRaisesRegex(ValueError, "configuration changed, redraft"):
                        self.contact(profile, domain, delivered=True)

                    unchanged = self.account(profile, domain)
                    self.assertEqual(unchanged["status"], "ready")
                    self.assertTrue(unchanged["approved"])

                    redrafted = self.draft(profile, domain)
                    self.assertEqual(redrafted["status"], "drafted")
                    self.assertFalse(redrafted["approved"])
                    self.assertIn(new_calendar, redrafted["draft"]["body"])
                    self.approve(profile, domain)
                    contacted = self.contact(profile, domain, delivered=True)
                    self.assertEqual(contacted["status"], "contacted")
                    self.assertEqual(contacted["touches"], 1)
                    self.assertEqual(contacted["first_contact"], contacted["last_touch"])

                    evidence_domain = f"evidence-{profile}.example"
                    self.qualify_verify(
                        profile,
                        evidence_domain,
                        email=f"mira@{evidence_domain}",
                        signal_date=self.past_day(6),
                    )
                    self.draft(profile, evidence_domain)
                    self.approve(profile, evidence_domain)
                    newer_date = self.past_day(2)
                    updated = self.import_row(profile, evidence_domain, signal_date=newer_date)
                    self.assertEqual(updated["status"], "researched")
                    self.assertFalse(updated["approved"])
                    self.assertNotIn("draft", updated)
                    self.assertEqual(updated["signal_date"], newer_date)
                    self.assertEqual(updated["history"][-1]["event"], "research")
                    self.assertNotIn("email", updated)
                    self.qualify_verify(profile, evidence_domain, contact="New Buyer", signal_date=newer_date)
                    self.draft(profile, evidence_domain)

    def test_cohort_counts_rates_and_weekly_report(self):
        for profile in PROFILES:
            cfg = PROFILES[profile]
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    today = self.act(profile, "dashboard")["today"]
                    due = (date.fromisoformat(today) + timedelta(days=3)).isoformat()
                    alpha = f"alpha-{profile}.example"
                    beta = f"beta-{profile}.example"
                    gamma = f"gamma-{profile}.example"

                    self.qualify_verify(profile, alpha, signal_type="Rollout")
                    self.draft(profile, alpha)
                    self.approve(profile, alpha)
                    self.contact(profile, alpha, delivered=True)
                    self.act(profile, "reply", {"domain": alpha, "kind": "interested"})
                    task = self.act(profile,"task",dict(domain=alpha,answered=True,notes="Shared outline",
                                                       next_action="Meet",next_date=due))
                    self.assertTrue(task["answered"])
                    for stage in ("discovery held", "opportunity", "proposal", "won"):
                        self.act(profile, "stage", {
                            "domain": alpha,
                            "status": stage,
                            "notes": "Synthetic progression",
                            "next_action": "Agreed next step",
                            "next_date": due,
                            "expected_value": 2500,
                        })

                    self.qualify_verify(profile, beta, signal_type="Rollout")
                    self.draft(profile, beta)
                    self.approve(profile, beta)
                    self.contact(profile, beta, delivered=True)

                    self.import_row(profile, gamma, signal_type="Training")

                    board = self.act(profile, "dashboard")
                    weekly = self.act(profile, "weekly")
                    self.assertEqual(board["profile"], profile)
                    self.assertEqual(board["campaign"], cfg["campaign"])
                    self.assertEqual(weekly, board["weekly"])
                    self.assertEqual(
                        {record["domain"] for record in board["accounts"]},
                        {alpha, beta, gamma},
                    )
                    self.assertEqual(board["pause"], [])
                    self.assertEqual(
                        weekly["recommendation"],
                        "Review replies individually before changing targeting (2 accounts contacted).",
                    )

                    groups = {
                        (group["week"], group["signal_type"]): group
                        for group in weekly["groups"]
                    }
                    self.assertEqual(len(groups), 2)
                    rollout = groups[(sales.monday(today), "Rollout")]
                    for field, expected in {
                        "contacted": 2,
                        "delivered": 2,
                        "positive": 1,
                        "meetings": 1,
                        "opportunities": 1,
                        "proposals": 1,
                        "wins": 1,
                        "spend_usd": 0,
                    }.items():
                        self.assertEqual(rollout[field], expected)
                    self.assertEqual(rollout["positive_rate"], 0.5)
                    self.assertEqual(rollout["meeting_rate"], 0.5)
                    self.assertEqual(rollout["cost_per_meeting"], 0.0)

                    training = groups[("Uncontacted", "Training")]
                    for field in (
                        "contacted",
                        "delivered",
                        "positive",
                        "meetings",
                        "opportunities",
                        "proposals",
                        "wins",
                        "spend_usd",
                    ):
                        self.assertEqual(training[field], 0)
                    self.assertIsNone(training["positive_rate"])
                    self.assertIsNone(training["meeting_rate"])
                    self.assertIsNone(training["cost_per_meeting"])

    def test_csv_export_filters_and_neutralizes_formulas(self):
        header = ["Email", "First Name", "Last Name", "Job Title", "Company Domain Name"]
        for profile in PROFILES:
            other = self.other(profile)
            with self.subTest(profile=profile):
                with self.fresh_home():
                    self.setup_profile(profile)
                    self.setup_profile(other)

                    valid = f"export-{profile}.example"
                    self.qualify_verify(
                        profile, valid, contact="Mira Sen", role="Head of Engineering",
                        email=f"mira@{valid}",
                    )
                    injection = f"formula-{profile}.example"
                    self.qualify_verify(
                        profile, injection, contact="=Alex -Smith", role="@Lead",
                        email=f"+alex@{injection}",
                    )
                    catchall = f"catchall-{profile}.example"
                    self.qualify_verify(
                        profile, catchall, email=f"mira@{catchall}", verification="catch_all"
                    )
                    invalid = f"invalid-{profile}.example"
                    blocked = self.qualify_verify(
                        profile, invalid, email=f"mira@{invalid}", verification="invalid"
                    )
                    self.assertTrue(blocked["suppression"])
                    self.assertEqual(blocked["status"], "blocked")
                    opted_out = f"optout-export-{profile}.example"
                    self.qualify_verify(profile, opted_out, email=f"mira@{opted_out}")
                    self.draft(profile, opted_out)
                    self.approve(profile, opted_out)
                    self.contact(profile, opted_out, delivered=True)
                    self.act(profile, "reply", {"domain": opted_out, "kind": "opt-out"})
                    unverified = f"unverified-{profile}.example"
                    self.import_row(profile, unverified)
                    decoy = f"decoy-{other}.example"
                    self.qualify_verify(other, decoy, email=f"mira@{decoy}")

                    text = self.act(profile, "export")
                    rows = list(csv.reader(io.StringIO(text)))
                    self.assertEqual(rows[0], header)
                    self.assertEqual(len(rows), 3)
                    by_email = {row[0]: row for row in rows[1:]}
                    self.assertEqual(
                        by_email[f"mira@{valid}"],
                        [f"mira@{valid}", "Mira", "Sen", "Head of Engineering", valid],
                    )
                    injection_email = f"+alex@{injection}"
                    self.assertEqual(
                        by_email["'" + injection_email],
                        ["'" + injection_email, "'=Alex", "'-Smith", "'@Lead", injection],
                    )
                    for excluded in (catchall, invalid, opted_out, unverified, decoy):
                        self.assertNotIn(excluded, text)
                    self.assertEqual({row[4] for row in rows[1:]}, {valid, injection})

                    other_rows = list(csv.reader(io.StringIO(self.act(other, "export"))))
                    self.assertEqual(other_rows, [
                        header,
                        [f"mira@{decoy}", "Mira", "Sen", "Head of Engineering", decoy],
                    ])

    def test_budget_must_be_zero_and_unapproved_lookup_is_blocked(self):
        for profile in PROFILES:
            cfg = PROFILES[profile]
            with self.subTest(profile=profile):
                with self.fresh_home():
                    folder = sales.HOME / profile / cfg["campaign"]
                    for budget in (1, -1, "1", 0.5):
                        with self.assertRaisesRegex(ValueError, "budget 0"):
                            sales.run(profile, cfg["campaign"], "live", budget, "init", {})
                        self.assertFalse(folder.exists())
                    self.assertFalse((sales.HOME / profile).exists())
                    self.assertFalse((sales.HOME / "registry.db").exists())

                    planned = sales.run(
                        profile, cfg["campaign"], "dry", "0", "init", {}
                    )
                    self.assertEqual(planned, {"would_create": str(folder)})
                    self.assertFalse(folder.exists())

                    _, config_path = self.setup_profile(profile)
                    raw = json.loads(config_path.read_text(encoding="utf-8"))
                    self.assertEqual(raw["budget_usd"], 0)
                    before = config_path.read_text(encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, "budget 0"):
                        sales.run(
                            profile, cfg["campaign"], "live", 10, "configure",
                            {"sender": "budget@example.org"},
                        )
                    self.assertEqual(config_path.read_text(encoding="utf-8"), before)

                    lookup = {
                        "operation": "discover",
                        "inputs": {"q": "engineering", "limit": 5},
                    }
                    for mode, payload in (
                        ("dry", dict(lookup, approved=True)),
                        ("live", dict(lookup, approved=False)),
                        ("live", lookup),
                    ):
                        with self.assertRaisesRegex(
                            ValueError, "Lookup requires live mode and explicit approval"
                        ):
                            sales.run(profile, cfg["campaign"], mode, 0, "lookup", payload)
                    self.assertEqual(self.act(profile, "dashboard")["accounts"], [])


if __name__ == "__main__":
    unittest.main()
