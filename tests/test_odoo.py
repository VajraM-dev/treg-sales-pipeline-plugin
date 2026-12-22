import csv
import io
import sqlite3
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import odoo
import research


class OdooTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        research.setup(self.db)
        self.ctx = SimpleNamespace(
            profile="personal",
            campaign="team-training",
            db=self.db,
            check=Mock(return_value="clear"),
        )

    def record(self, **changes):
        base = {
            "domain": "acme.example",
            "profile": self.ctx.profile,
            "campaign": self.ctx.campaign,
            "owner": "Alex Morgan",
            "status": "opportunity",
            "contact": "Mira Sen",
            "email": "mira@acme.example",
            "role": "Head of Engineering",
            "source_url": "https://acme.example/news",
            "signal_type": "Rollout",
            "expected_value": 2500,
            "next_action": "Send proposal",
            "next_date": "2027-01-12",
            "suppression": False,
            "history": [],
        }
        base.update(changes)
        return base

    def add_cost(self, domain, micro, campaign=None):
        self.db.execute(
            """INSERT INTO research
               (campaign, request_id, domain, operation, provider, charged_micro, day, status)
               VALUES (?,?,?,?,?,?,?,?)""",
            (
                self.ctx.campaign if campaign is None else campaign,
                f"{domain}:{micro}:{campaign}",
                domain,
                "discover",
                "treg.companies.search:free",
                micro,
                "2027-01-04",
                "done" if micro is not None else "pending",
            ),
        )

    def rows(self, ctx=None, records=None):
        ctx = ctx or self.ctx
        text = odoo.export(ctx, [self.record()] if records is None else records)
        return text, list(csv.DictReader(io.StringIO(text)))

    def test_only_qualified_sales_opportunities_with_clear_guard(self):
        self.ctx.check = Mock(
            side_effect=lambda domain, email: "review required" if domain == "conflict.example" else "clear"
        )
        stages = [
            "researched",
            "monitor",
            "archived",
            "qualified",
            "verified",
            "drafted",
            "ready",
            "contacted",
            "replied",
            "discovery held",
            "opportunity",
            "proposal",
            "won",
            "lost",
            "later",
            "closed",
            "blocked",
            "handed off",
        ]
        records = [
            self.record(
                domain=f"{stage.replace(' ', '-')}.example",
                email=f"mira@{stage.replace(' ', '-')}.example",
                status=stage,
            )
            for stage in stages
        ]
        records += [
            self.record(domain="conflict.example", email="mira@conflict.example", status="opportunity"),
            self.record(domain="suppressed.example", email="mira@suppressed.example", suppression=True),
            self.record(domain="other-profile.example", email="mira@other-profile.example", profile="team"),
            self.record(domain="other-campaign.example", email="mira@other-campaign.example", campaign="other"),
        ]
        _, rows = self.rows(records=records)
        self.assertEqual([row["Stage"] for row in rows], ["opportunity", "proposal", "won"])
        self.assertEqual(
            {row["Domain"] for row in rows},
            {"opportunity.example", "proposal.example", "won.example"},
        )
        for row in rows:
            self.assertEqual(row["Guard"], "clear")
        self.ctx.check.assert_any_call("opportunity.example", "mira@opportunity.example")
        self.ctx.check.assert_any_call("conflict.example", "mira@conflict.example")

    def test_music_promotion_excluded_from_forecast(self):
        self.ctx.profile = "music"
        self.ctx.campaign = "release-001"
        records = [
            self.record(domain="dj.example", email="dj@dj.example", status="opportunity"),
            self.record(domain="radio.example", email="radio@radio.example", status="won"),
            self.record(
                domain="other.example",
                profile="personal",
                campaign="team-training",
                email="mira@other.example",
            ),
        ]
        text, rows = self.rows(records=records)
        self.assertEqual(rows, [])
        self.assertEqual(list(csv.reader(io.StringIO(text))), [odoo.HEADERS])

        self.ctx.profile = "personal"
        self.ctx.campaign = "team-training"
        _, rows = self.rows(
            records=[
                self.record(domain="promo.example", email="mira@promo.example", profile="music"),
                self.record(domain="sales.example", email="mira@sales.example"),
            ]
        )
        self.assertEqual([row["Domain"] for row in rows], ["sales.example"])

    def test_stable_external_id_across_reimports_and_changes(self):
        first = self.record(domain="acme.example", email="mira@acme.example", status="opportunity")
        other = self.record(domain="beta.example", email="mira@beta.example", status="proposal")
        text_one, rows_one = self.rows(records=[other, first])
        text_two, rows_two = self.rows(records=[first, other])
        self.assertEqual(text_one, text_two)
        ids_one = {row["Domain"]: row["External ID"] for row in rows_one}
        ids_two = {row["Domain"]: row["External ID"] for row in rows_two}
        self.assertEqual(ids_one, ids_two)
        self.assertNotEqual(ids_one["acme.example"], ids_one["beta.example"])
        for part in ("personal", "team-training", "acme.example"):
            self.assertIn(part, ids_one["acme.example"])

        changed = self.record(
            domain="acme.example",
            email="mira@acme.example",
            status="won",
            owner="Another Owner",
            next_action="Start delivery",
            next_date="2027-02-01",
            expected_value=4000,
        )
        _, changed_rows = self.rows(records=[changed, other])
        ids_changed = {row["Domain"]: row["External ID"] for row in changed_rows}
        self.assertEqual(ids_changed["acme.example"], ids_one["acme.example"])
        self.assertEqual(ids_changed["beta.example"], ids_one["beta.example"])

        self.ctx.profile = "team"
        self.ctx.campaign = "process-review"
        _, other_profile_rows = self.rows(
            records=[self.record(domain="acme.example", email="mira@acme.example")]
        )
        self.assertNotEqual(other_profile_rows[0]["External ID"], ids_one["acme.example"])

    def test_manual_column_mapping_and_optional_release_identifiers(self):
        self.ctx.profile = "team"
        self.ctx.campaign = "process-review"
        mapped = self.record(
            domain="service.example",
            email="mira@service.example",
            status="proposal",
            owner="Delivery Team",
            source_url="https://service.example/report",
            signal_type="Rollout",
            expected_value=1500.5,
            next_action="Confirm pilot scope",
            next_date="2027-01-20",
            release_id="REL-42",
            track_id=["TRK-1", "TRK-2"],
            catalogue_number="CAT-009",
            upc="012345678905",
            isrcs=["USX112345678", "USX112345679"],
        )
        plain = self.record(
            domain="plain.example",
            email="mira@plain.example",
            status="opportunity",
            expected_value=0,
        )
        _, rows = self.rows(ctx=self.ctx, records=[mapped, plain])
        self.assertEqual(list(rows[0].keys()), odoo.HEADERS)
        by_domain = {row["Domain"]: row for row in rows}
        row = by_domain["service.example"]
        self.assertEqual(row["Name"], "Mira Sen - service.example")
        self.assertEqual(row["Contact"], "Mira Sen")
        self.assertEqual(row["Email"], "mira@service.example")
        self.assertEqual(row["Profile"], "team")
        self.assertEqual(row["Owner"], "Delivery Team")
        self.assertEqual(row["Campaign"], "process-review")
        self.assertEqual(row["Source"], "https://service.example/report")
        self.assertEqual(row["Signal Type"], "Rollout")
        self.assertEqual(row["Stage"], "proposal")
        self.assertEqual(row["Expected Revenue"], "1500.5")
        self.assertEqual(row["Next Action"], "Confirm pilot scope")
        self.assertEqual(row["Next Action Date"], "2027-01-20")
        self.assertEqual(row["Guard"], "clear")
        self.assertEqual(row["Release ID"], "REL-42")
        self.assertEqual(row["Track ID"], "TRK-1; TRK-2")
        self.assertEqual(row["Catalogue Number"], "CAT-009")
        self.assertEqual(row["UPC"], "012345678905")
        self.assertEqual(row["ISRC"], "USX112345678; USX112345679")

        blank = by_domain["plain.example"]
        self.assertEqual(blank["Expected Revenue"], "0")
        for column in ("Release ID", "Track ID", "Catalogue Number", "UPC", "ISRC"):
            self.assertEqual(blank[column], "")

    def test_research_costs_blank_for_missing_or_unknown_not_zero(self):
        self.add_cost("zero.example", 0)
        self.add_cost("sum.example", 1_500_000)
        self.add_cost("sum.example", 2_000_000)
        self.add_cost("unknown.example", None)
        self.add_cost("mixed.example", 0)
        self.add_cost("mixed.example", None)
        self.add_cost("other-campaign.example", 0, campaign="other-campaign")
        records = [
            self.record(domain=domain, email=f"mira@{domain}")
            for domain in (
                "zero.example",
                "sum.example",
                "unknown.example",
                "mixed.example",
                "missing.example",
                "other-campaign.example",
            )
        ]
        _, rows = self.rows(records=records)
        costs = {row["Domain"]: row["Research Cost (USD)"] for row in rows}
        self.assertEqual(costs["zero.example"], "0")
        self.assertEqual(costs["sum.example"], "3.5")
        self.assertEqual(costs["unknown.example"], "")
        self.assertEqual(costs["mixed.example"], "")
        self.assertEqual(costs["missing.example"], "")
        self.assertEqual(costs["other-campaign.example"], "")
        self.assertNotEqual(costs["unknown.example"], "0")
        self.assertNotEqual(costs["missing.example"], "0")

    def test_export_without_research_table_leaves_costs_blank(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        ctx = SimpleNamespace(
            profile="personal",
            campaign="team-training",
            db=db,
            check=Mock(return_value="clear"),
        )
        _, rows = self.rows(ctx=ctx, records=[self.record()])
        self.assertEqual(rows[0]["Research Cost (USD)"], "")

    def test_formula_safety_and_mapping_guard_arguments(self):
        self.add_cost("acme.example", 0)
        rec = self.record(
            email="+mira@acme.example",
            contact=" =Alex ",
            owner="@Owner",
            source_url="+https://evidence.example",
            signal_type="-Rollout",
            next_action="-Call buyer",
            release_id="=REL-1",
            upc="@012345678905",
            expected_value=2500,
        )
        _, rows = self.rows(records=[rec])
        row = rows[0]
        self.assertEqual(row["Contact"], "'=Alex")
        self.assertEqual(row["Name"], "'=Alex - acme.example")
        self.assertEqual(row["Email"], "'+mira@acme.example")
        self.assertEqual(row["Owner"], "'@Owner")
        self.assertEqual(row["Source"], "'+https://evidence.example")
        self.assertEqual(row["Signal Type"], "'-Rollout")
        self.assertEqual(row["Next Action"], "'-Call buyer")
        self.assertEqual(row["Release ID"], "'=REL-1")
        self.assertEqual(row["UPC"], "'@012345678905")
        self.assertEqual(row["Expected Revenue"], "2500")
        self.assertEqual(row["Research Cost (USD)"], "0")
        self.assertEqual(row["Next Action Date"], "2027-01-12")
        self.assertTrue(row["External ID"].startswith("sales-pipeline:"))

        missing_email = self.record(domain="no-email.example", status="opportunity")
        missing_email.pop("email")
        self.rows(records=[missing_email])
        self.ctx.check.assert_any_call("no-email.example", "")


if __name__ == "__main__":
    unittest.main()
