"""Campaign and capped Treg flows using a private temporary registry and fake provider."""
from pathlib import Path
from datetime import date
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/"plugins"/"sales-pipeline"))
import sales


class CampaignTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.enterContext(patch.object(sales, "HOME", Path(tmp.name)))
        self.call("init")
        self.charge = 0
        self.calls = []
        self.enterContext(patch("research._treg", side_effect=self.treg))
        self.items = [dict(operation="discover", inputs=dict(q=q,limit=2)) for q in ("software","hardware")]

    def call(self, action, data=None, budget="0", mode="live"):
        return sales.run("studio","spring",mode,budget,action,data or {})

    def treg(self, action, *args, body=None):
        if action == "whoami":
            return dict(team="team",registry="https://treg.to")
        if action == "catalog":
            return dict(endpoint=dict(kind="routed",id=args[1],daily_free=dict(left=2)))
        self.assertEqual(action, "call")
        self.calls.append(args)
        return dict(_treg=dict(charged_micro=self.charge,http_status=200),
                    result=dict(output={"companies":[]}))

    def test_new_campaign(self):
        fields = dict(campaign="fall",offer="Design",target="Studios",buyers=["Director"])
        self.call("configure",dict(owner="Sam"))
        self.assertFalse(self.call("create_campaign",fields,mode="dry")["saved"])
        self.assertEqual(len(self.call("campaigns")),1)
        self.assertTrue(self.call("create_campaign",fields)["saved"])
        self.assertEqual(self.call("campaigns")[0]["target"],"Studios")
        self.assertFalse(sales.run("studio","fall","dry",0,"profile",{})["config"]["owner"])
        for name in ["fall","../other",""]:
            with self.assertRaises(ValueError):
                self.call("create_campaign",dict(fields,campaign=name))

    def test_batch_approval_and_result(self):
        q = self.call("batch_quote",dict(requests=self.items),mode="dry")
        data = dict(requests=self.items,approval_id=q["approval_id"],approved=True)
        with self.assertRaises(ValueError):
            self.call("batch_lookup",dict(data,requests=self.items[::-1]))
        self.assertFalse(self.calls)
        responses = self.call("batch_lookup",data)
        self.assertEqual(self.call("batch_lookup",data),responses)
        self.assertEqual(len(self.calls),2)
        self.assertTrue(all(a[0].endswith(":free") for a in self.calls))
        key = self.call("ledger")[0]["request_id"]
        self.assertEqual(self.call("result",dict(request_id=key)),responses[0])

    def test_caps(self):
        first,second = [dict(i,max_cost_usd="0.02") for i in self.items]
        for budget,item in [("0",first),("0.01",first),("0.02",self.items[0]),("0.02",dict(first,max_cost_usd="0.0000001"))]:
            with self.assertRaises(ValueError):
                self.call("quote",item,budget)
        with self.assertRaises(ValueError):
            self.call("batch_quote",dict(requests=[first,second]),"0.03")
        q = self.call("quote",first,"0.03",mode="dry")
        self.assertEqual(q["total_micro"],20000)
        approved = dict(first,approved=True,approval_id=q["approval_id"])
        for item,budget in [(approved,"0.04"),(dict(approved,max_cost_usd="0.01"),"0.03")]:
            with self.assertRaises(ValueError):
                self.call("lookup",item,budget)
        self.assertFalse(self.calls)
        self.charge = 15000
        self.call("lookup",approved,"0.03")
        self.assertIn("X-Treg-Route-Max-Cost: 0.020000",self.calls[0])
        with self.assertRaises(ValueError):
            self.call("quote",second,"0.03")
        self.assertEqual(len(self.calls),1)

    def test_low_score_research_round_trip(self):
        self.call("configure",dict(owner="Sam"))
        domain = "studio.example"
        scores = dict(fit=15,activity=0,problem=0,offer=0,role=10)
        today = date.today().isoformat()
        source = "https://studio.example/team"
        row = dict(domain=domain,signal_type="Team page observed",signal_date=today,
                   scores=scores,reasons={k:"Fixture" for k in scores},disqualifiers=[],
                   fact="Design team",hypothesis="Possible review",source_url=source)
        self.call("import",dict(rows=[row]))
        self.assertFalse(self.call("today")["accounts"])
        email = "lee@studio.example"
        for operation,inputs in [("buyer",dict(title="Director")),
                                 ("email",dict(full_name="Lee Test")),
                                 ("verify",dict(email=email))]:
            request = dict(operation=operation,domain=domain,inputs=inputs)
            quote = self.call("quote",request,mode="dry")
            self.call("lookup",dict(request,approved=True,approval_id=quote["approval_id"]))
        self.assertEqual([a[0] for a in self.calls],["treg.people.search:free",
                         "treg.people.email.find:free","treg.people.email.verify:free"])
        self.call("prospect",dict(domain=domain,contact="Lee Test",role="Director",email=email,
                  source_url=source,verification="valid",confirmed=True,verified_date=today,
                  verification_source="https://verify.example/record"))
        account, = self.call("leads")
        self.assertEqual(account["status"],"archived")
        self.assertEqual(account["contacts"][0]["email"],email)
        self.assertFalse(account["approved"])
        with self.assertRaises(ValueError):
            self.call("draft",dict(domain=domain))
