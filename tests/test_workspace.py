"""Workspaces are discoverable across stores but writes are never ambient."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"plugins"/"sales-pipeline"))
import sales
import research
import workspace


class WorkspaceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        self.enterContext(patch.object(sales,"HOME",self.home))
        self.directory = workspace.Directory(self.home,sales.run,sales.slug)
        self.call = lambda action,data={}:sales.run("studio","spring","live","0",action,data)
        self.call("init")

    def test_directed_writes_and_duplicate_names(self):
        other = self.home/"second"
        self.directory.roots.append((other,"Releases"))
        sales.run("studio","spring","live","0","init",{},home=other)
        listing = self.directory.listing()
        self.assertTrue(listing["warnings"])
        one,two = [item["id"] for item in listing["items"]]
        self.assertNotEqual(one,two)
        for bad in ["../spring",None,42]:
            with self.assertRaises(ValueError):
                self.directory.execute("configure",dict(workspace_id=bad,owner="Wrong"))
        self.directory.execute("configure",dict(workspace_id=two,owner="New"))
        for selected,expected in [(one,""),(two,"New"),(one,"")]:
            board = self.directory.execute("dashboard",dict(workspace_id=selected))
            self.assertEqual(board["config"]["owner"],expected)
        self.assertNotIn('New',json.dumps(self.directory.listing()))
        self.assertFalse((self.home/"studio/spring/crm.db").exists())

    def test_no_cross_store_or_implicit_writes(self):
        sales.run("music","album","live","0","init",{})
        self.assertEqual(len(self.directory.listing()["items"]),2)
        with self.assertRaises(ValueError):
            self.directory.execute("configure",{"owner":"Sam"})
        self.directory.select(self.home,"studio","spring")
        saved=self.directory.execute("create_campaign",dict(workspace_id=self.directory.selected,
            campaign="summer",offer="Workshop",target="Teams",buyers=["Lead"]))
        self.assertTrue(saved["saved"])
        self.assertEqual(len(self.directory.listing()["items"]),3)
        self.assertEqual(self.directory.listing()["selected_id"],self.directory.selected)

    def test_one_bounded_plan_and_recovery(self):
        paid = lambda d: sales.run("studio","spring","live","0.05","run_plan",d)
        requests=[dict(operation="discover",inputs={"q":q,"limit":1}) for q in ("Design","Training")]
        calls=[]
        def provider(action,*args,body=None):
            if action=="whoami":
                return dict(registry="https://treg.to",team="fixture")
            if action=="catalog":
                return dict(endpoint=dict(kind="routed",id=args[1],daily_free=dict(left=30)))
            calls.append(args)
            return dict(_treg=dict(charged_micro=20000,http_status=200),result=dict(output=[]))
        self.enterContext(patch.object(research,"_treg",side_effect=provider))
        plan=dict(route="paid",requests=requests,approved=True)
        for bad in [dict(plan,approved=False),dict(plan,route="free")]:
            with self.assertRaises(ValueError):
                paid(bad)
        self.assertFalse(calls)
        self.assertEqual(len(paid(plan)),2)
        self.assertEqual(calls[0][0],"treg.companies.search")
        self.assertIn("X-Treg-Route-Max-Cost: 0.025000",calls[0])
        self.assertEqual(self.directory.listing()["items"][0]["spend_micro"],40000)
        with self.assertRaises(ValueError):
            paid(dict(plan,requests=[dict(operation="discover",inputs={"q":"Third"},max_cost_usd="0.02")]))
        self.assertEqual(len(calls),2)

    def test_exact_verification_only(self):
        self.call("configure",dict(owner="Sam"))
        domain = "studio.example"
        scores = dict(fit=15,activity=0,problem=0,offer=0,role=10)
        row = dict(domain=domain,signal_type="Site",signal_date="2020-01-01",scores=scores,
                   reasons={k:"Fixture" for k in scores},disqualifiers=[],fact="Studio",
                   hypothesis="Design",source_url="https://studio.example")
        self.call("import",dict(rows=[row]))
        for name in ("sam","jo"):
            self.call("prospect",dict(domain=domain,contact=name,role="Director",
                source_url=row["source_url"],email=name+"@"+domain))
        def provider(action,*args,body=None):
            if action=="whoami":
                return dict(registry="https://treg.to",team="fixture")
            if action=="catalog":
                return dict(endpoint=dict(daily_free=dict(left=3)))
            return dict(_treg=dict(charged_micro=0,http_status=200),result=dict(output=dict(valid=True,status="valid")))
        self.enterContext(patch.object(research,"_treg",side_effect=provider))
        self.call("run_plan",dict(route="free",approved=True,requests=[
            dict(operation="verify",domain=domain,inputs={"email":"jo@studio.example"})]))
        self.assertEqual(len(self.call("reconcile")["matches"]),1)
        self.assertFalse(self.call("reconcile")["matches"])
        self.assertEqual(self.directory.listing()["items"][0]["verified"],1)
        self.assertFalse(self.call("leads")[0]["approved"])
