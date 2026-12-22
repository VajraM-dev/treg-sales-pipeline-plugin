import sqlite3
import sys
import unittest
from datetime import date
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import finance


class FinanceTests(unittest.TestCase):
    def setUp(self):
        db = sqlite3.connect(":memory:", isolation_level=None)
        self.addCleanup(db.close)
        db.row_factory = sqlite3.Row
        self.db = db
        self.ctx = SimpleNamespace(db=db, profile="personal", campaign="team-training",
                                   today=date(2027, 1, 31))

    def target(self, **changes):
        data = {"month": "2027-01", "target_inr": "100000", "max_spend_inr": "20000",
                "available_hours": "40"}
        data.update(changes)
        return finance.handle(self.ctx, "targets", data)

    def entry(self, ctx=None, **changes):
        data = {"kind": "receipt", "idempotency_key": "r-1", "date": "2027-01-05",
                "amount": "1000.10", "currency": "INR", "fx_date": "2027-01-05"}
        data.update(changes)
        return finance.handle(ctx or self.ctx, "entry", data)

    def report(self, month="2027-01", ctx=None):
        return finance.handle(ctx or self.ctx, "revenue", {"month": month})

    def test_monthly_targets_are_inr_spend_and_hours_with_upsert(self):
        saved = self.target()
        self.assertEqual(saved["target_inr"], "100000.00")
        self.assertEqual(saved["max_spend_inr"], "20000.00")
        self.assertEqual(saved["available_hours"], "40.00")
        self.assertEqual(self.target(target_inr="125000.50", max_spend_inr="0",
                                     available_hours="12.5")["target_inr"], "125000.50")
        read = finance.handle(self.ctx, "targets", {"month": "2027-01"})
        self.assertEqual(read["target_inr"], "125000.50")
        self.assertEqual(read["max_spend_inr"], "0.00")
        self.assertEqual(read["available_hours"], "12.50")
        rows = self.db.execute("SELECT * FROM finance_targets").fetchall()
        self.assertEqual(len(rows), 1)

    def test_target_rejects_invalid_values(self):
        for changes in [
            {"month": "2027-13"},
            {"target_inr": "-1"},
            {"max_spend_inr": "-0.01"},
            {"available_hours": "-4"},
            {"target_inr": None},
        ]:
            data = {"month": "2027-01", "target_inr": "100000", "max_spend_inr": "20000",
                    "available_hours": "40"}
            data.update(changes)
            with self.assertRaises(ValueError):
                finance.handle(self.ctx, "targets", data)

    def test_exact_decimal_amounts_fx_date_and_idempotency(self):
        first = self.entry(idempotency_key="fx-1", amount="100.00", currency="USD",
                           fx_date="2027-01-06", fx_rate="83.25", date="2027-01-07")
        self.assertEqual(first["amount"], "100.00")
        self.assertEqual(first["currency"], "USD")
        self.assertEqual(first["fx_date"], "2027-01-06")
        self.assertEqual(first["fx_rate"], "83.25")
        self.assertEqual(first["amount_inr"], "8325.00")
        again = self.entry(idempotency_key="fx-1", amount="100.00", currency="USD",
                           fx_date="2027-01-06", fx_rate="83.25", date="2027-01-07")
        self.assertEqual(first, again)
        self.assertEqual(self.db.execute("SELECT count(*) FROM finance_entries").fetchone()[0], 1)
        with self.assertRaises(ValueError):
            self.entry(idempotency_key="fx-1", amount="101.00", currency="USD",
                       fx_date="2027-01-06", fx_rate="83.25", date="2027-01-07")

        self.entry(idempotency_key="a", amount="0.10", date="2027-01-08")
        self.entry(idempotency_key="b", amount="0.20", date="2027-01-09")
        self.entry(idempotency_key="c", amount="100.10", currency="USD",
                   fx_rate="83.25", fx_date="2027-01-10", date="2027-01-10")
        report = self.report()
        self.assertEqual(report["revenue"], "16658.63")
        self.assertEqual(report["revenue_inr"], "16658.63")

    def test_entry_validation_currency_and_fx(self):
        cases = [
            {"currency": "USD", "fx_date": None},
            {"currency": "USD", "fx_date": "2027-01-05", "fx_rate": None},
            {"currency": "USD", "fx_date": "2027-02-30", "fx_rate": "80"},
            {"currency": "us", "fx_date": "2027-01-05"},
            {"currency": "INR", "fx_rate": "2"},
            {"amount": "-1"},
            {"amount": "0"},
            {"date": "2027-02-30"},
            {"kind": "unknown"},
        ]
        for changes in cases:
            data = {"kind": "receipt", "idempotency_key": "bad", "date": "2027-01-05",
                    "amount": "10", "currency": "INR", "fx_date": "2027-01-05"}
            data.update(changes)
            for key, value in list(data.items()):
                if value is None:
                    data.pop(key)
            with self.assertRaises(ValueError):
                finance.handle(self.ctx, "entry", data)

    def test_duplicate_without_explicit_key_is_still_idempotent(self):
        data = {"kind": "cost", "date": "2027-01-05", "amount": "10.00",
                "currency": "INR", "fx_date": "2027-01-05", "description": "Domain"}
        first = finance.handle(self.ctx, "entry", data)
        second = finance.handle(self.ctx, "entry", data)
        self.assertEqual(first, second)
        self.assertEqual(self.db.execute("SELECT count(*) FROM finance_entries").fetchone()[0], 1)

    def test_revenue_report_separates_fees_invoices_receipts_costs_and_hours(self):
        self.target()
        self.entry(idempotency_key="fee", kind="fee", amount="50000.00")
        self.entry(idempotency_key="inv", kind="invoice", amount="30000.00")
        self.entry(idempotency_key="r1", kind="receipt", amount="7500.10")
        self.entry(idempotency_key="r2", kind="receipt", amount="2500.20")
        self.entry(idempotency_key="c1", kind="cost", amount="1500.50")
        self.entry(idempotency_key="c2", kind="cost", amount="300.00", deducted=True)
        self.entry(idempotency_key="h1", kind="hours", hours="10.25")
        self.entry(idempotency_key="h2", kind="hours", hours="2.75")
        self.entry(idempotency_key="feb", kind="receipt", amount="9999.00", date="2027-02-01",
                   fx_date="2027-02-01")
        report = self.report()
        self.assertEqual(report["fees"], "50000.00")
        self.assertEqual(report["invoices"], "30000.00")
        self.assertEqual(report["receipts"], "10000.30")
        self.assertEqual(report["revenue"], "10000.30")
        self.assertEqual(report["direct_costs"], "1800.50")
        self.assertEqual(report["deducted_costs"], "300.00")
        self.assertEqual(report["costs_not_deducted"], "1500.50")
        self.assertEqual(report["contribution"], "8499.80")
        self.assertEqual(report["hours"], "13.00")
        self.assertEqual(report["contribution_per_hour"], "653.83")
        self.assertEqual(report["remaining_target_inr"], "89999.70")
        self.assertEqual(report["remaining_spend_inr"], "18199.50")
        self.assertEqual(report["remaining_hours"], "27.00")
        self.assertEqual(len(report["entries"]), 8)
        self.assertEqual(self.report("2027-02")["revenue"], "9999.00")

    def test_zero_hours_has_unavailable_contribution_per_hour(self):
        self.target()
        self.entry(kind="receipt", amount="100.00")
        report = self.report()
        self.assertIsNone(report["contribution_per_hour"])
        self.assertEqual(report["bookings"]["net_performance_income"], "0.00")

    def test_pending_royalty_then_payout_is_counted_once(self):
        music = SimpleNamespace(db=self.db, config={"allowed_artists":["Artist B"]}, profile="music", campaign="release-001",
                               today=date(2027, 1, 31))
        royalty = {"kind": "royalty", "idempotency_key": "stmt-1", "date": "2027-01-15",
                   "amount": "1000.00", "currency": "INR", "fx_date": "2027-01-15",
                   "release": "release-001", "status": "pending", "statement_id": "ST-1",
                   "track": "ISRC-1", "store": "Example Distributor", "territory": "IN", "period": "2027-01"}
        pending = self.entry(ctx=music, **royalty)
        self.assertEqual(pending["status"], "pending")
        self.assertEqual(self.entry(ctx=music, **royalty), pending)
        report = self.report(ctx=music)
        self.assertEqual(report["revenue"], "0.00")
        self.assertEqual(report["pending_royalties"], "1000.00")
        paid = finance.handle(music, "entry", {"idempotency_key": "stmt-1", "status": "paid",
                                              "payout_date": "2027-01-28"})
        self.assertEqual(paid["status"], "paid")
        self.assertEqual(paid["payout_date"], "2027-01-28")
        retry = self.entry(ctx=music, **dict(royalty, idempotency_key="stmt-1-paid",
                                            status="paid", payout_date="2027-01-28"))
        self.assertEqual(retry["entry_id"], pending["entry_id"])
        report = self.report(ctx=music)
        self.assertEqual(report["revenue"], "1000.00")
        self.assertEqual(report["paid_royalties"], "1000.00")
        self.assertEqual(report["pending_royalties"], "0.00")
        self.assertEqual(self.db.execute("SELECT count(*) FROM finance_entries").fetchone()[0], 1)

    def test_music_release_rules(self):
        with self.assertRaises(ValueError):
            self.entry(kind="royalty", release="release-001")
        music = SimpleNamespace(db=self.db, config={"allowed_artists":["Artist B"]}, profile="music", campaign="release-001",
                               today=date(2027, 1, 31))
        with self.assertRaises(ValueError):
            self.entry(ctx=music, kind="royalty", release="release-002")
        entry = self.entry(ctx=music, kind="receipt", release="release-001", amount="25.00")
        self.assertEqual(entry["release_id"], "release-001")
        with self.assertRaises(ValueError):
            self.entry(ctx=music, kind="receipt", release="release-002")

    def test_artist_booking_requires_agreement_and_required_fields_and_is_separate(self):
        music = SimpleNamespace(db=self.db, config={"allowed_artists":["Artist B"]}, profile="music", campaign="release-001",
                               today=date(2027, 1, 31))
        booking = {"kind": "booking", "idempotency_key": "booking-1", "artist": "Artist B",
                   "agreement": True, "promoter": "Blue Room", "event_date": "2027-01-20",
                   "date": "2027-01-05", "fee": "50000", "travel_costs": "5000",
                   "deposit": "15000", "balance": "35000", "currency": "INR",
                   "fx_date": "2027-01-05"}
        self.entry(ctx=music, kind="receipt", amount="5000.00")
        saved = self.entry(ctx=music, **booking)
        self.assertEqual(saved["net_performance_income"], "45000.00")
        self.assertEqual(saved["net_performance_income_inr"], "45000.00")
        self.assertEqual(self.entry(ctx=music, **booking), saved)
        report = self.report(ctx=music)
        self.assertEqual(report["revenue"], "5000.00")
        self.assertEqual(report["bookings"]["count"], 1)
        self.assertEqual(report["bookings"]["fee_inr"], "50000.00")
        self.assertEqual(report["bookings"]["travel_costs_inr"], "5000.00")
        self.assertEqual(report["bookings"]["deposit_inr"], "15000.00")
        self.assertEqual(report["bookings"]["balance_inr"], "35000.00")
        self.assertEqual(report["bookings"]["net_performance_income_inr"], "45000.00")
        for changes in [{"agreement": False}, {"agreement": "yes"}, {"artist": "Artist A"},
                        {"promoter": None}, {"event_date": None}, {"fee": None},
                        {"travel_costs": None}, {"deposit": None}, {"balance": None}]:
            data = dict(booking, idempotency_key="bad-booking")
            data.update(changes)
            for key, value in list(data.items()):
                if value is None:
                    data.pop(key)
            with self.assertRaises(ValueError):
                finance.handle(music, "entry", data)

    def test_booking_foreign_currency_conversion(self):
        music = SimpleNamespace(db=self.db, config={"allowed_artists":["Artist B"]}, profile="music", campaign="release-001",
                               today=date(2027, 1, 31))
        saved = self.entry(ctx=music, kind="booking", idempotency_key="booking-usd",
                           artist="Artist B", agreement=True, promoter="Hall",
                           event_date="2027-01-21", fee="100", travel_costs="10",
                           deposit="30", balance="70", currency="USD",
                           fx_date="2027-01-05", fx_rate="83.25")
        self.assertEqual(saved["net_performance_income_inr"], "7492.50")
        self.assertEqual(saved["fee_inr"], "8325.00")

    def test_profile_and_campaign_isolation(self):
        self.target()
        self.entry(kind="receipt", amount="1000.00")
        other = SimpleNamespace(db=self.db, profile="team", campaign="process-review",
                                today=date(2027, 1, 31))
        other_report = self.report(ctx=other)
        self.assertIsNone(other_report["targets"])
        self.assertEqual(other_report["revenue"], "0.00")
        other_entry = self.entry(ctx=other, amount="5.00", idempotency_key="r-1")
        self.assertEqual(other_entry["amount_inr"], "5.00")
        self.assertEqual(self.report()["revenue"], "1000.00")
        self.assertEqual(self.report(ctx=other)["revenue"], "5.00")

    def test_handle_does_not_commit_caller_transaction(self):
        self.db.execute("BEGIN IMMEDIATE")
        self.target()
        self.assertTrue(self.db.in_transaction)
        self.db.execute("ROLLBACK")
        with self.assertRaises(ValueError):
            finance.handle(self.ctx, "targets", {"month": "2027-01"})

    def test_invalid_action_and_payload(self):
        for action, data in [("unknown", {}), ("revenue", []), ("entry", {})]:
            with self.assertRaises(ValueError):
                finance.handle(self.ctx, action, data)


if __name__ == "__main__":
    unittest.main()
