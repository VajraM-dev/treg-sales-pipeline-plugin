import json
import sqlite3
from contextlib import closing
import sys
import tempfile
import unittest
from datetime import date
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"))
import music


class Guard:
    """Stable Music owner across all releases, matching the harness contract."""

    def __init__(self):
        self.owner = "music"
        self.owners = {}
        self.blocked = set()

    def _keys(self, domain, email):
        return [key for key in (domain, email) if key]

    def check(self, domain, email=""):
        result = "clear"
        for key in self._keys(domain, email):
            if key in self.blocked:
                return "blocked"
            if key in self.owners and self.owners[key] != self.owner:
                result = "review required"
        return result

    def claim(self, domain, email=""):
        status = self.check(domain, email)
        if status != "clear":
            raise ValueError(status)
        for key in self._keys(domain, email):
            self.owners.setdefault(key, self.owner)

    def suppress(self, domain, email=""):
        for key in self._keys(domain, email):
            self.blocked.add(key)


class MusicTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.registry_path = Path(self.tmp.name) / "registry.db"
        with closing(sqlite3.connect(self.registry_path)) as db:
            db.execute(
                "CREATE TABLE IF NOT EXISTS guard "
                "(key TEXT PRIMARY KEY, owner TEXT, blocked INTEGER NOT NULL)"
            )
        self.guard = Guard()
        self.connections = []

    def tearDown(self):
        for db in self.connections:
            db.close()
        self.tmp.cleanup()

    def open_db(self, name):
        path = Path(self.tmp.name) / f"{name}.db"
        db = sqlite3.connect(path, isolation_level=None)
        db.row_factory = sqlite3.Row
        db.execute("ATTACH DATABASE ? AS registry", (str(self.registry_path),))
        self.connections.append(db)
        return db

    def config(self, **overrides):
        cfg = {
            "owner": "Label Owner",
            "sender": "promo@music.example",
            "signature": "Music label",
            "calendar": "",
            "holidays": ["2027-01-06"],
            "allowed_artists": ["Artist A", "Artist B"],
            "followup_business_days": 4,
            "budget_usd": 0,
        }
        cfg.update(overrides)
        return cfg

    def make_ctx(self, campaign="rel-2027", *, db=None, today=date(2027, 1, 4),
                 profile="music", **config_overrides):
        db = db or self.open_db(campaign)
        return SimpleNamespace(
            db=db,
            profile=profile,
            campaign=campaign,
            today=today,
            config=self.config(**config_overrides),
            check=self.guard.check,
            claim=self.guard.claim,
            suppress=self.guard.suppress,
        )

    def call(self, ctx, action, data, *, commit=True):
        ctx.db.execute("BEGIN IMMEDIATE")
        try:
            result = music.handle(ctx, action, data)
        except Exception:
            ctx.db.execute("ROLLBACK")
            raise
        ctx.db.execute("COMMIT" if commit else "ROLLBACK")
        return result

    def brief(self, campaign, **overrides):
        data = {
            "release_id": campaign,
            "artist": "Artist A",
            "title": "Night Signal",
            "catalogue_number": "CAT001",
            "release_date": "2027-01-15",
            "upc": "012345678905",
            "genre": "techno",
            "bpm": 132,
            "tracks": [
                {"title": "Analog Pulse", "isrc": "USABC2600001"},
                {"title": "Low Orbit"},
            ],
            "rights_confirmed": True,
            "territories": ["Worldwide"],
            "stores": ["Bandcamp", "Example Distributor"],
            "royalty_reporting": "Example Distributor monthly statements",
            "private_promo_link": "https://private.example/cat001",
            "purchase_links": ["https://store.example/cat001"],
            "shareable_assets": ["artwork", "credits"],
        }
        data.update(overrides)
        return data

    def outlet_payload(self, domain="dj.example", **overrides):
        data = {
            "domain": domain,
            "name": f"Outlet {domain}",
            "type": "dj",
            "email": f"promo@{domain}",
            "source_url": "https://evidence.example/recent-set",
            "evidence_date": "2027-01-02",
            "recent_activity": "Played comparable independent tracks in a recent set.",
            "relevant_track": "Analog Pulse",
            "reason_to_pitch": "Recent set matches the release percussion and tempo.",
            "submission_route": "https://dj.example/demos",
            "deadline": "2027-01-20",
            "submission_open": True,
            "rights_conflict": False,
            "followup_allowed": True,
            "disqualifiers": [],
            "scores": {key: weight for key, weight in music.CRITERIA.items()},
            "reasons": {key: "Synthetic evidence" for key in music.CRITERIA},
        }
        data.update(overrides)
        return data

    def draft_payload(self, domain="dj.example", **overrides):
        data = {
            "step": "draft",
            "domain": domain,
            "track": "Analog Pulse",
            "observation": "Your recent set featured a comparable percussion-driven track.",
            "ask": "Let me know if it fits an upcoming set.",
        }
        data.update(overrides)
        return data

    def approve_payload(self, domain, draft_id, **overrides):
        data = {
            "step": "approve",
            "domain": domain,
            "reviewed": True,
            "draft_id": draft_id,
        }
        data.update(overrides)
        return data

    def contacted_payload(self, domain, draft_id, **overrides):
        data = {
            "step": "contacted",
            "domain": domain,
            "delivered": True,
            "draft_id": draft_id,
        }
        data.update(overrides)
        return data

    def save_release(self, ctx, **overrides):
        return self.call(ctx, "release", self.brief(ctx.campaign, **overrides))

    def save_outlet(self, ctx, domain="dj.example", **overrides):
        return self.call(ctx, "outlet", self.outlet_payload(domain, **overrides))

    def prepare_pitch(self, ctx, domain="dj.example", **outlet_overrides):
        self.save_outlet(ctx, domain, **outlet_overrides)
        drafted = self.call(ctx, "pitch", self.draft_payload(domain))
        approved = self.call(ctx, "pitch", self.approve_payload(domain, drafted["draft_id"]))
        return approved

    def contact_pitch(self, ctx, domain="dj.example", **outlet_overrides):
        approved = self.prepare_pitch(ctx, domain, **outlet_overrides)
        return self.call(
            ctx, "pitch", self.contacted_payload(domain, approved["draft_id"])
        )

    def registry_row(self, ctx, domain):
        row = ctx.db.execute(
            "SELECT domain,name,outlet_type,status,score,opted_out,last_release,"
            "first_seen,last_contact,last_reply,updated,history "
            "FROM registry.outlets WHERE domain=?",
            (domain,),
        ).fetchone()
        return dict(row) if row is not None else None

    def test_release_save_read_and_boundaries(self):
        ctx = self.make_ctx()
        with self.assertRaisesRegex(ValueError, "music profile required"):
            self.call(self.make_ctx(profile="personal"), "release", self.brief("rel-2027"))
        with self.assertRaisesRegex(ValueError, "release brief not found"):
            self.call(ctx, "release", {})
        with self.assertRaisesRegex(ValueError, "match campaign"):
            self.call(ctx, "release", self.brief("rel-2027", release_id="other"))
        with self.assertRaisesRegex(ValueError, "allowlisted"):
            self.call(ctx, "release", self.brief("rel-2027", artist="External Act"))
        with self.assertRaisesRegex(ValueError, "rights confirmation"):
            self.call(ctx, "release", self.brief("rel-2027", rights_confirmed=False))
        with self.assertRaisesRegex(ValueError, "tracks required"):
            self.call(ctx, "release", self.brief("rel-2027", tracks=[]))
        with self.assertRaisesRegex(ValueError, "invalid release_date"):
            self.call(ctx, "release", self.brief("rel-2027", release_date="2027/01/15"))
        with self.assertRaisesRegex(ValueError, "public purchase links"):
            self.call(
                ctx, "release",
                self.brief("rel-2027", release_date="2026-12-20", purchase_links=[]),
            )
        with self.assertRaisesRegex(ValueError, "unknown action"):
            self.call(ctx, "ledger", {})

        saved = self.save_release(ctx)
        self.assertEqual(saved["release_id"], "rel-2027")
        self.assertEqual(saved["artist"], "Artist A")
        self.assertTrue(saved["rights_confirmed"])
        self.assertEqual(self.call(ctx, "release", {}), saved)

    def test_outlet_scoring_evidence_upsert_and_private_registry(self):
        ctx = self.make_ctx()
        self.save_release(ctx)
        half = {"fit": 20, "activity": 10, "independence": 15,
                "audience": 7.5, "access": 5}
        rec = self.save_outlet(ctx, "monitor.example", scores=half)
        self.assertEqual(rec["score"], 57.5)
        self.assertEqual((rec["status"], rec["eligible"]), ("monitor", False))
        with self.assertRaisesRegex(ValueError, "invalid fit score"):
            self.save_outlet(ctx, "badscore.example", scores=half | {"fit": 12})
        reasons = {key: "Synthetic evidence" for key in music.CRITERIA}
        reasons.pop("fit")
        with self.assertRaisesRegex(ValueError, "scores and reasons required"):
            self.save_outlet(ctx, "badreason.example", reasons=reasons)
        with self.assertRaisesRegex(ValueError, "future evidence date"):
            self.save_outlet(ctx, "future.example", evidence_date="2027-01-05")
        closed = self.save_outlet(ctx, "closed.example", deadline="2027-01-01")
        self.assertEqual((closed["status"], closed["eligible"]), ("skip", False))
        self.assertEqual(closed["skip_reason"], "closed submission")
        conflict = self.save_outlet(ctx, "conflict.example", rights_conflict=True)
        self.assertEqual(conflict["skip_reason"], "rights conflict")

        eligible = self.save_outlet(ctx, "dj.example")
        self.assertEqual(eligible["score"], 100)
        self.assertEqual((eligible["status"], eligible["eligible"]), ("eligible", True))
        self.assertEqual(eligible["relationship_history"][-1]["release"], "rel-2027")
        updated = self.save_outlet(ctx, "dj.example", name="Updated DJ Outlet")
        self.assertEqual(updated["name"], "Updated DJ Outlet")
        self.assertEqual(len(music.queue(ctx,{})),4)
        item = music.queue(ctx,{"domain":"dj.example"})
        self.assertEqual(item["outlet"]["name"], "Updated DJ Outlet")
        self.assertEqual(item["guard"], "clear")

        main = json.loads(ctx.db.execute(
            "SELECT record FROM outlets WHERE domain=?", ("dj.example",)
        ).fetchone()["record"])
        self.assertEqual(main["source_url"], "https://evidence.example/recent-set")
        self.assertEqual(main["submission_route"], "https://dj.example/demos")
        reg = self.registry_row(ctx, "dj.example")
        self.assertEqual(reg["domain"], "dj.example")
        self.assertEqual(reg["last_release"], "rel-2027")
        self.assertEqual(reg["opted_out"], 0)
        flat = " ".join(str(value) for value in reg.values())
        for secret in ("https://", "promo@", "source_url", "submission_route",
                       "evidence.example", "dj.example/demos"):
            self.assertNotIn(secret, flat)

        self.guard.owners["owned.example"] = "personal/campaign"
        with self.assertRaisesRegex(ValueError, "review required"):
            self.save_outlet(ctx, "owned.example")
        self.guard.blocked.add("blocked.example")
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.save_outlet(ctx, "blocked.example")

    def test_pitch_rights_dates_human_review_and_manual_contact(self):
        ctx = self.make_ctx()
        self.save_release(ctx)
        self.save_outlet(ctx, "dj.example")

        with self.assertRaisesRegex(ValueError, "unknown track"):
            self.call(ctx, "pitch", self.draft_payload("dj.example", track="Missing"))
        with self.assertRaisesRegex(ValueError, "use configured links only"):
            self.call(ctx, "pitch", self.draft_payload(
                "dj.example", observation="See https://other.example/preview"))
        with self.assertRaisesRegex(ValueError, "exclusivity"):
            self.call(ctx, "pitch", self.draft_payload(
                "dj.example", observation="We can promise exclusive rights."))

        drafted = self.call(ctx, "pitch", self.draft_payload("dj.example"))
        self.assertEqual(drafted["status"], "drafted")
        self.assertFalse(drafted["approved"])
        self.assertEqual(drafted["touches"], 0)
        self.assertEqual(drafted["draft"]["sender"], "promo@music.example")
        self.assertEqual(drafted["draft"]["link_kind"], "private_preview")
        self.assertIn("https://private.example/cat001", drafted["draft"]["body"])
        self.assertNotIn("https://store.example/cat001", drafted["draft"]["body"])
        self.assertIn("Music label", drafted["draft"]["body"])
        reg_flat = " ".join(
            str(value) for value in self.registry_row(ctx, "dj.example").values()
        )
        self.assertNotIn("private.example", reg_flat)
        self.assertNotIn("Hey ", reg_flat)
        self.assertNotIn("promo@music.example", reg_flat)

        with self.assertRaisesRegex(ValueError, "approve draft first"):
            self.call(ctx, "pitch", self.contacted_payload(
                "dj.example", drafted["draft_id"]))
        with self.assertRaisesRegex(ValueError, "explicit human review required"):
            self.call(ctx, "pitch", self.approve_payload(
                "dj.example", drafted["draft_id"], reviewed=False))
        with self.assertRaisesRegex(ValueError, "latest draft"):
            self.call(ctx, "pitch", self.approve_payload("dj.example", "stale-id"))
        redrafted = self.call(ctx, "pitch", self.draft_payload(
            "dj.example", ask="Reply if this fits your next set."))
        self.assertNotEqual(redrafted["draft_id"], drafted["draft_id"])
        with self.assertRaisesRegex(ValueError, "latest draft"):
            self.call(ctx, "pitch", self.approve_payload(
                "dj.example", drafted["draft_id"]))
        ready = self.call(ctx, "pitch", self.approve_payload(
            "dj.example", redrafted["draft_id"]))
        self.assertEqual((ready["status"], ready["approved"]), ("ready", True))

        ctx.config["sender"] = "other@music.example"
        with self.assertRaisesRegex(ValueError, "configuration changed, redraft"):
            self.call(ctx, "pitch", self.contacted_payload(
                "dj.example", ready["draft_id"]))
        ctx.config["sender"] = "promo@music.example"
        with self.assertRaisesRegex(ValueError, "delivery record required"):
            self.call(ctx, "pitch", self.contacted_payload(
                "dj.example", ready["draft_id"], delivered="yes"))
        contacted = self.call(ctx, "pitch", self.contacted_payload(
            "dj.example", ready["draft_id"]))
        self.assertEqual(contacted["status"], "contacted")
        self.assertEqual(contacted["touches"], 1)
        self.assertFalse(contacted["approved"])
        self.assertEqual(contacted["first_contact"], "2027-01-04")
        self.assertEqual(contacted["next_date"], "2027-01-11")

        released_ctx = self.make_ctx("rel-released")
        self.save_release(
            released_ctx,
            release_date="2026-12-20",
            purchase_links=["https://music.example/buy/cat001"],
        )
        self.save_outlet(released_ctx, "press.example", type="press")
        released = self.call(released_ctx, "pitch", self.draft_payload("press.example"))
        self.assertEqual(released["draft"]["link_kind"], "purchase")
        self.assertIn("https://music.example/buy/cat001", released["draft"]["body"])
        self.assertNotIn("https://private.example/cat001", released["draft"]["body"])

        self.save_outlet(ctx, "closed-pitch.example", deadline="2027-01-01")
        with self.assertRaisesRegex(ValueError, "not eligible"):
            self.call(ctx, "pitch", self.draft_payload("closed-pitch.example"))

    def test_one_followup_reply_cancellation_and_optout(self):
        ctx = self.make_ctx()
        self.save_release(ctx)
        first = self.contact_pitch(ctx, "dj.example")
        self.assertEqual(first["next_date"], "2027-01-11")
        with self.assertRaisesRegex(ValueError, "follow-up not due"):
            self.call(ctx, "pitch", {
                "step": "followup",
                "domain": "dj.example",
                "observation": "Following up once as a brief reminder.",
                "ask": "Let me know if it fits an upcoming set.",
            })
        ctx.today = date(2027, 1, 11)
        followup = self.call(ctx, "pitch", {
            "step": "followup",
            "domain": "dj.example",
            "observation": "Following up once as a brief reminder.",
            "ask": "Let me know if it fits an upcoming set.",
        })
        self.assertEqual(followup["draft"]["kind"], "followup")
        self.assertEqual(followup["touches"], 1)
        ready = self.call(ctx, "pitch", self.approve_payload(
            "dj.example", followup["draft_id"]))
        self.assertEqual(ready["status"], "ready")
        final = self.call(ctx, "pitch", self.contacted_payload(
            "dj.example", ready["draft_id"]))
        self.assertEqual(final["touches"], 2)
        self.assertEqual(final["followup_count"], 1)
        self.assertEqual(final["status"], "contacted")
        self.assertIsNone(final["next_date"])
        with self.assertRaisesRegex(ValueError, "one follow-up allowed only"):
            self.call(ctx, "pitch", {
                "step": "followup",
                "domain": "dj.example",
                "observation": "Trying a second follow-up.",
                "ask": "Please reply.",
            })

        self.contact_pitch(ctx, "radio.example", type="radio")
        ctx.today = date(2027, 1, 15)
        due_followup = self.call(ctx, "pitch", {
            "step": "followup",
            "domain": "radio.example",
            "observation": "Following up once as a brief reminder.",
            "ask": "Let me know if it fits your show.",
        })
        ready_followup = self.call(ctx, "pitch", self.approve_payload(
            "radio.example", due_followup["draft_id"]))
        replied = self.call(ctx, "pitch", {
            "step": "reply", "domain": "radio.example", "kind": "interested",
        })
        self.assertEqual(replied["status"], "replied")
        self.assertFalse(replied["approved"])
        self.assertEqual(replied["next_date"], "2027-01-18")
        with self.assertRaisesRegex(ValueError, "approve draft first"):
            self.call(ctx, "pitch", self.contacted_payload(
                "radio.example", ready_followup["draft_id"]))
        with self.assertRaisesRegex(ValueError, "no active contact"):
            self.call(ctx, "pitch", {
                "step": "followup", "domain": "radio.example",
                "observation": "Following up again.", "ask": "Reply please.",
            })

        self.contact_pitch(ctx, "late.example", type="press")
        with self.assertRaisesRegex(ValueError, "past return date"):
            self.call(ctx, "pitch", {
                "step": "reply", "domain": "late.example",
                "kind": "out of office", "date": "2027-01-10",
            })
        later = self.call(ctx, "pitch", {
            "step": "reply", "domain": "late.example",
            "kind": "later", "date": "2027-02-01",
        })
        self.assertEqual(later["next_date"], "2027-02-01")

        self.contact_pitch(ctx, "declined.example", type="curator")
        declined = self.call(ctx, "pitch", {
            "step": "reply", "domain": "declined.example", "kind": "declined",
        })
        self.assertEqual((declined["status"], declined["suppression"]), ("closed", False))

        self.contact_pitch(ctx, "optout.example", type="community")
        opted_out = self.call(ctx, "pitch", {
            "step": "reply", "domain": "optout.example", "kind": "opt-out",
        })
        self.assertEqual((opted_out["status"], opted_out["suppression"]), ("closed", True))
        self.assertEqual(self.guard.check("optout.example", "promo@optout.example"), "blocked")
        self.assertEqual(self.registry_row(ctx, "optout.example")["opted_out"], 1)
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.call(ctx, "pitch", {
                "step": "reply", "domain": "optout.example", "kind": "interested",
            })

        self.save_outlet(ctx, "direct.example", type="supporter")
        direct = self.call(ctx, "pitch", {"step": "opt-out", "domain": "direct.example"})
        self.assertTrue(direct["suppression"])
        self.assertEqual(self.guard.check("direct.example", "promo@direct.example"), "blocked")
        self.assertEqual(self.registry_row(ctx, "direct.example")["status"], "opted_out")

    def test_cross_release_history_and_global_optout(self):
        ctx_one = self.make_ctx("rel-one", today=date(2027, 1, 4))
        self.save_release(ctx_one)
        self.contact_pitch(ctx_one, "shared.example", type="curator")
        self.call(ctx_one, "pitch", {
            "step": "reply", "domain": "shared.example", "kind": "interested",
        })
        row_one = self.registry_row(ctx_one, "shared.example")
        self.assertEqual(row_one["last_release"], "rel-one")
        self.assertEqual(row_one["last_reply"], "interested")
        self.assertEqual(row_one["opted_out"], 0)
        history_one = json.loads(row_one["history"])
        self.assertTrue(any(item["release"] == "rel-one" and item["event"] == "outlet"
                            for item in history_one))
        flat_one = " ".join(str(value) for value in row_one.values())
        for secret in ("https://", "promo@", "Hey ", "private.example", "draft_id",
                       "observation", "body"):
            self.assertNotIn(secret, flat_one)

        ctx_two = self.make_ctx(
            "rel-two", db=self.open_db("rel-two"), today=date(2027, 1, 5)
        )
        self.save_release(ctx_two)
        second = self.save_outlet(
            ctx_two, "shared.example", type="curator",
            evidence_date="2027-01-05",
            source_url="https://shared.example/new-evidence",
        )
        self.assertTrue(any(item["release"] == "rel-one"
                            for item in second["relationship_history"]))
        self.assertTrue(any(item["release"] == "rel-two"
                            for item in second["relationship_history"]))
        row_two = self.registry_row(ctx_two, "shared.example")
        self.assertEqual(row_two["last_release"], "rel-two")
        self.assertEqual(row_two["first_seen"], "2027-01-04")
        self.assertEqual(len(json.loads(row_two["history"])),
                         len(json.loads(row_one["history"])) + 1)
        drafted = self.call(ctx_two, "pitch", self.draft_payload("shared.example"))
        approved = self.call(ctx_two, "pitch", self.approve_payload(
            "shared.example", drafted["draft_id"]))
        self.call(ctx_two, "pitch", self.contacted_payload(
            "shared.example", approved["draft_id"]))
        self.call(ctx_two, "pitch", {"step": "opt-out", "domain": "shared.example"})
        self.assertEqual(self.registry_row(ctx_two, "shared.example")["opted_out"], 1)
        self.assertEqual(self.guard.check("shared.example"), "blocked")

        ctx_three = self.make_ctx(
            "rel-three", db=self.open_db("rel-three"), today=date(2027, 1, 6)
        )
        self.save_release(ctx_three)
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.save_outlet(ctx_three, "shared.example", type="curator")
        with self.assertRaisesRegex(ValueError, "blocked"):
            self.save_outlet(
                ctx_three, "shared.example", type="curator",
                email="new-contact@shared.example",
            )

    def test_channel_metrics_keep_clicks_separate_and_no_ledger(self):
        ctx = self.make_ctx()
        self.save_release(ctx)
        dj = self.call(ctx, "channel", {
            "channel": "dj",
            "domain": "dj.example",
            "link": "https://track.example/rel-2027/dj",
            "visits": 100,
            "store_clicks": 20,
            "confirmed_purchases": 2,
        })
        self.assertEqual(dj["visits"], 100)
        self.assertEqual(dj["store_clicks"], 20)
        self.assertEqual(dj["confirmed_purchases"], 2)
        self.assertAlmostEqual(dj["click_rate"], 0.2)
        self.assertAlmostEqual(dj["purchase_rate"], 0.02)
        updated = self.call(ctx, "channel", {
            "channel": "dj", "domain": "dj.example", "visits": 120,
        })
        self.assertEqual((updated["visits"], updated["store_clicks"],
                          updated["confirmed_purchases"]), (120, 20, 2))
        self.assertEqual(updated["link"], "https://track.example/rel-2027/dj")
        radio = self.call(ctx, "channel", {
            "channel": "radio", "visits": 50, "store_clicks": 5,
            "confirmed_purchases": 0,
        })
        self.assertEqual(radio["store_clicks"], 5)
        self.assertEqual(radio["confirmed_purchases"], 0)
        self.assertEqual(radio["purchase_rate"], 0.0)

        board = self.call(ctx, "channel", {})
        self.assertEqual([item["channel"] for item in board["channels"]], ["dj", "radio"])
        self.assertEqual(board["totals"]["visits"], 170)
        self.assertEqual(board["totals"]["store_clicks"], 25)
        self.assertEqual(board["totals"]["confirmed_purchases"], 2)
        self.assertAlmostEqual(board["totals"]["purchase_rate"], 2 / 170)
        self.assertEqual(set(board["totals"]) & {"revenue", "cost", "royalty"}, set())
        filtered = self.call(ctx, "channel", {"channel": "dj"})
        self.assertEqual(filtered["visits"], 120)
        self.assertEqual(len(filtered["records"]), 1)
        one_domain = self.call(ctx, "channel", {
            "channel": "dj", "domain": "missing.example",
        })
        self.assertEqual(one_domain["visits"], 0)
        self.assertIsNone(one_domain["purchase_rate"])

        for bad in ({"channel": "dj", "visits": -1},
                    {"channel": "dj", "visits": True},
                    {"channel": "dj", "visits": "10"}):
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "invalid visits"):
                self.call(ctx, "channel", bad)
        with self.assertRaisesRegex(ValueError, "financial ledger"):
            self.call(ctx, "channel", {
                "channel": "dj", "visits": 10, "revenue": 100,
            })
        tables = {
            row["name"] for row in ctx.db.execute(
                "SELECT name FROM sqlite_master WHERE type='table'"
            )
        }
        self.assertEqual(tables, {"releases", "outlets", "pitches", "channels"})

    def test_caller_controls_transaction_rollback(self):
        ctx = self.make_ctx("rollback")
        planned = self.call(ctx, "release", self.brief("rollback"), commit=False)
        self.assertEqual(planned["release_id"], "rollback")
        with self.assertRaisesRegex(ValueError, "release brief not found"):
            self.call(ctx, "release", {})
        tables = ctx.db.execute(
            "SELECT name FROM sqlite_master WHERE type='table'"
        ).fetchall()
        self.assertEqual(tables, [])


if __name__ == "__main__":
    unittest.main()
