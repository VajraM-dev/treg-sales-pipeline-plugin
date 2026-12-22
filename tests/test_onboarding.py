import copy
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"
sys.path.insert(0, str(ROOT))
import onboarding


class OnboardingTests(unittest.TestCase):
    def setUp(self):
        self.config = {
            "profile": "custom",
            "campaign": "example-campaign",
            "registry_id": "registry-value",
            "budget_usd": 0,
            "unapproved_asset": "",
            "owner": "Alex",
            "sender": "alex@example.org",
            "signature": "Alex, Example",
            "calendar": "https://example.org/book",
            "offer": "A short review workshop. Teams practise checking changes.",
            "target": "Software teams",
            "buyers": ["Engineering lead"],
            "signals": ["Training plan"],
            "exclusions": ["Individual learners"],
            "good_fit": ["Team one", "Team two", "Team three"],
            "poor_fit": ["Poor one", "Poor two", "Poor three"],
            "samples": ["Sample one", "Sample two", "Sample three"],
            "holidays": ["2027-01-01"],
            "proof": ["We run a review exercise."],
            "proof_sources": {"We run a review exercise.": "https://example.org/exercise"},
            "tone": "",
            "pricing": "",
            "proposal": "",
        }

    def test_configure_merges_allowed_fields_and_preserves_metadata(self):
        before = copy.deepcopy(self.config)
        data = {
            "owner": "Sam",
            "sender": "sam@example.org",
            "signature": "Sam, Example",
            "calendar": "https://example.org/sam",
            "offer": "Updated offer. Second sentence.",
            "target": "Updated teams",
            "buyers": ["CTO", "Head of Engineering"],
            "signals": ["Hiring", "Rollout"],
            "exclusions": ["Students"],
            "good_fit": ["Fit one", "Fit two", "Fit three", "Fit four"],
            "poor_fit": ["Poor one", "Poor two", "Poor three"],
            "samples": ["Real sample one", "Real sample two", "Real sample three"],
            "holidays": ["2027-01-01", "2027-08-15"],
            "proof": ["A second approved claim."],
            "proof_sources": {"A second approved claim.": "https://example.org/proof"},
            "tone": "Direct",
            "pricing": "Fixed fee",
            "proposal": "One-page scope",
        }
        updated = onboarding.configure(self.config, data)
        for key, value in data.items():
            self.assertEqual(updated[key], value)
        for key in ("profile", "campaign", "registry_id", "budget_usd", "unapproved_asset"):
            self.assertEqual(updated[key], before[key])
        self.assertEqual(self.config, before)

    def test_configure_validates_only_supplied_fields(self):
        config = copy.deepcopy(self.config)
        config["proof"] = ["Unusable existing claim"]
        config["proof_sources"] = {}
        updated = onboarding.configure(config, {"tone": "Warm"})
        self.assertEqual(updated["tone"], "Warm")
        self.assertEqual(updated["proof"], ["Unusable existing claim"])

    def test_configure_rejects_metadata_and_unknown_fields(self):
        for key, value in (
            ("profile", "personal"),
            ("campaign", "other"),
            ("registry_id", "other"),
            ("budget_usd", 10),
            ("unapproved_asset", "shared/other.md"),
            ("unknown", "value"),
            ("draft", "value"),
        ):
            with self.subTest(key=key):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, {key: value})
        with self.assertRaises(ValueError):
            onboarding.configure(self.config, [])
        with self.assertRaises(ValueError):
            onboarding.configure([], {})

    def test_configure_requires_strict_text_and_list_types(self):
        for field in ("owner", "sender", "signature", "calendar", "offer", "target", "tone", "pricing", "proposal"):
            for value in (1, True, ["text"], {"text": "text"}, None):
                with self.subTest(field=field, value=value):
                    with self.assertRaises(ValueError):
                        onboarding.configure(self.config, {field: value})
        for field in ("owner", "sender", "signature", "calendar", "offer", "target"):
            with self.subTest(field=field, empty=True):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, {field: "   "})
        for field in ("buyers", "signals", "exclusions", "good_fit", "poor_fit", "samples", "proof"):
            for value in ("not-a-list", {"a": "b"}, None, ["ok", 2], ["ok", {"no": "no"}]):
                with self.subTest(field=field, value=value):
                    with self.assertRaises(ValueError):
                        onboarding.configure(self.config, {field: value})
        with self.assertRaises(ValueError):
            onboarding.configure(self.config, {"buyers": ["  "]})
        with self.assertRaises(ValueError):
            onboarding.configure(self.config, {"owner": "Line\nBreak"})

    def test_configure_requires_three_examples_when_supplied(self):
        for field in ("good_fit", "poor_fit", "samples"):
            for value in ([], ["one"], ["one", "two"]):
                with self.subTest(field=field, value=value):
                    with self.assertRaises(ValueError):
                        onboarding.configure(self.config, {field: value})
            with self.subTest(field=field, valid=True):
                updated = onboarding.configure(self.config, {field: ["One", "Two", "Three"]})
                self.assertEqual(updated[field], ["One", "Two", "Three"])

    def test_authorized_roster_is_private_and_profile_specific(self):
        starter = json.loads((ROOT / "templates/music.json").read_text(encoding="utf8"))
        starter["profile"] = "music"
        self.assertEqual(starter["allowed_artists"], [])
        self.assertIn("allowed_artists", onboarding.readiness(starter)["missing"])
        roster = {"allowed_artists": ["Sample Ensemble"]}
        self.assertNotIn("allowed_artists", onboarding.readiness(onboarding.configure(starter,roster))["missing"])
        with self.assertRaises(ValueError):
            onboarding.configure({"profile":"team"},roster)

    def test_configure_validates_iso_holidays(self):
        for value in (["20270101"], ["2027-1-1"], ["2027/01/01"], ["2027-02-30"], ["2027-01-01", 3]):
            with self.subTest(value=value):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, {"holidays": value})
        updated = onboarding.configure(self.config, {"holidays": []})
        self.assertEqual(updated["holidays"], [])

    def test_configure_requires_matching_proof_and_sources(self):
        claim = "We run a review exercise."
        for data in (
            {"proof": ["Different claim."]},
            {"proof": ["Different claim."], "proof_sources": {}},
            {"proof_sources": {"We run a review exercise.": "https://example.org/other"}},
            {"proof": [claim], "proof_sources": {claim: "https://example.org/a", "Extra": "https://example.org/b"}},
            {"proof": [claim], "proof_sources": {}},
            {"proof_sources": []},
            {"proof": ["Claim."], "proof_sources": {"claim.": "https://example.org/a"}},
            {"proof": ["Claim."], "proof_sources": {"Wrong.": "https://example.org/a"}},
            {"proof": ["Claim. "], "proof_sources": {"Claim.": "https://example.org/a"}},
            {"proof": ["Claim.", "Claim."], "proof_sources": {"Claim.": "https://example.org/a"}},
        ):
            with self.subTest(data=data):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, data)
        updated = onboarding.configure(self.config, {
            "proof": ["Claim one.", "Claim two."],
            "proof_sources": {
                "Claim one.": "https://example.org/one",
                "Claim two.": "https://example.org/two",
            },
        })
        self.assertEqual(updated["proof"], ["Claim one.", "Claim two."])

    def test_configure_revokes_proof_with_matching_empty_values(self):
        revoked = onboarding.configure(self.config, {"proof": [], "proof_sources": {}})
        self.assertEqual(revoked["proof"], [])
        self.assertEqual(revoked["proof_sources"], {})
        with self.assertRaises(ValueError):
            onboarding.configure(self.config, {"proof": []})
        with self.assertRaises(ValueError):
            onboarding.configure(self.config, {"proof_sources": {}})
        empty = {"proof": [], "proof_sources": {}}
        self.assertEqual(onboarding.configure(empty, {"proof": [], "proof_sources": {}}), empty)

    def test_configure_rejects_unsafe_proof_urls(self):
        for link in (
            "http://example.org/proof",
            "ftp://example.org/proof",
            "javascript:alert(1)",
            "data:text/plain,hello",
            "//example.org/proof",
            "https://",
            "https://user:pass@example.org/proof",
            "https://example.org/proof with space",
            "https://example.org/proof\\path",
            "https://example.org:99999/proof",
            "not a url",
        ):
            with self.subTest(link=link):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, {
                        "proof": ["Claim."],
                        "proof_sources": {"Claim.": link},
                    })
        for field, value in (
            ("calendar", "example.org/book"),
            ("calendar", "javascript:alert(1)"),
            ("calendar", "https://user@example.org/book"),
            ("calendar", "https://example.org/book path"),
        ):
            with self.subTest(field=field, value=value):
                with self.assertRaises(ValueError):
                    onboarding.configure(self.config, {field: value})

    def test_configure_allows_clearing_optional_text(self):
        for field in ("tone", "pricing", "proposal"):
            updated = onboarding.configure(self.config, {field: "Something"})
            self.assertEqual(updated[field], "Something")
            cleared = onboarding.configure(updated, {field: ""})
            self.assertEqual(cleared[field], "")

    def test_readiness_starter_templates_need_setup(self):
        for name in ("personal", "team", "custom"):
            with self.subTest(template=name):
                starter = json.loads((ROOT / "templates" / f"{name}.json").read_text(encoding="utf-8-sig"))
                starter["profile"] = name if name in ("personal", "team") else "custom"
                result = onboarding.readiness(starter)
                self.assertFalse(result["ready"])
                for field in ("owner", "sender", "signature", "calendar", "samples", "proof"):
                    self.assertIn(field, result["missing"])
                if name == "custom":
                    for field in ("offer", "target", "buyers", "signals", "exclusions"):
                        self.assertIn(field, result["missing"])
                for field in ("tone", "pricing", "proposal"):
                    self.assertNotIn(field, result["missing"])

    def test_readiness_ignores_default_sample_text(self):
        config = copy.deepcopy(self.config)
        config["samples"] = json.loads(
            (ROOT / "templates" / "personal.json").read_text(encoding="utf-8-sig")
        )["samples"]
        result = onboarding.readiness(config)
        self.assertFalse(result["ready"])
        self.assertEqual(result["missing"], ["samples"])
        config["samples"] = json.loads(
            (ROOT / "templates" / "custom.json").read_text(encoding="utf-8-sig")
        )["samples"]
        result = onboarding.readiness(config)
        self.assertFalse(result["ready"])
        self.assertIn("samples", result["missing"])

    def test_readiness_ready_without_optional_fields(self):
        config = copy.deepcopy(self.config)
        for field in ("tone", "pricing", "proposal"):
            config.pop(field)
        self.assertEqual(onboarding.readiness(config), {"missing": [], "ready": True})
        config["samples"] = ["Real sample one", "Real sample two", "Real sample three"]
        self.assertEqual(onboarding.readiness(config), {"missing": [], "ready": True})

    def test_readiness_reports_missing_and_invalid_setup_fields(self):
        config = copy.deepcopy(self.config)
        for field in ("owner", "sender", "signature", "calendar", "offer", "target"):
            config[field] = ""
        config["buyers"] = []
        config["signals"] = [" "]
        config["exclusions"] = "wrong"
        config["good_fit"] = ["one", "two"]
        config["poor_fit"] = []
        config["samples"] = ["one"]
        config["holidays"] = ["2027-02-30"]
        config["proof"] = []
        config["proof_sources"] = {}
        result = onboarding.readiness(config)
        self.assertFalse(result["ready"])
        self.assertEqual(result["missing"], [
            "owner", "sender", "signature", "calendar", "offer", "target",
            "buyers", "signals", "exclusions", "good_fit", "poor_fit", "samples",
            "holidays", "proof",
        ])

    def test_readiness_flags_mismatched_proof_sources(self):
        config = copy.deepcopy(self.config)
        config["proof_sources"] = {"Other claim.": "https://example.org/other"}
        result = onboarding.readiness(config)
        self.assertFalse(result["ready"])
        self.assertEqual(result["missing"], ["proof_sources"])
        config["proof_sources"] = {"We run a review exercise.": "http://example.org/insecure"}
        result = onboarding.readiness(config)
        self.assertFalse(result["ready"])
        self.assertEqual(result["missing"], ["proof_sources"])


if __name__ == "__main__":
    unittest.main()
