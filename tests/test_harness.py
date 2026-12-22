"""Installed layout, no user data, no provider requests."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1] / "plugins" / "sales-pipeline"
sys.path.insert(0, str(ROOT))
import server


class Harness(unittest.TestCase):
    def test_installed_paths_and_skills(self):
        expected = set("pipeline setup crm research leads deals outreach weekly odoo revenue release".split())
        self.assertEqual({p.parent.name for p in ROOT.glob("skills/*/SKILL.md")}, expected)
        for name in expected:
            skill = (ROOT/"skills"/name/"SKILL.md").read_text(encoding="utf8")
            self.assertIn("name: "+name, skill)
            self.assertIn("HARNESS.md", skill)
        with tempfile.TemporaryDirectory() as temp:
            def call(action, data=None, profile="custom", mode="live"):
                args = [sys.executable,"-B",str(ROOT/"sales.py"),"--profile",profile,
                        "--campaign","trial","--mode",mode,"--budget","0",action]
                if data is not None:
                    args.append("-")
                result = subprocess.run(args, cwd=temp, env=dict(os.environ, SALES_HOME=temp),
                    input=json.dumps(data),capture_output=True,text=True,timeout=12)
                self.assertEqual(result.returncode,0,result.stderr)
                return json.loads(result.stdout)

            self.assertFalse(call("profile",mode="dry")["initialized"])
            self.assertFalse((Path(temp)/"registry.db").exists())
            for name in ["custom","personal","team","music"]:
                call("init",profile=name)
                self.assertTrue(call("profile",profile=name)["initialized"])
            cfg = dict(owner="Sam",sender="sam@studio.example",signature="Sam",calendar="https://studio.example/book",
                       offer="Code review",target="Engineering teams",buyers=["CTO"],signals=["Training"],
                       good_fit=["Alpha","Beta","Gamma"],poor_fit=["A","B","C"],exclusions=["Students"],
                       samples=["Draft one","Draft two","Draft three"],proof=["Demo"],
                       proof_sources={"Demo":"https://studio.example/proof"})
            self.assertTrue(call("configure",cfg,mode="dry")["ready"])
            self.assertFalse(call("profile")["ready"])
            self.assertTrue(call("configure",cfg)["ready"])
            self.assertEqual(call("profile")["config"]["owner"],"Sam")
            self.assertEqual(call("today")["accounts"],[])
            self.assertEqual(call("check",{"domain":"studio.example"}),{"guard":"clear"})
            self.assertIn("finance",call("weekly"))

    def test_browser_launch_does_not_print_token(self):
        with patch.object(server.webbrowser,"open",return_value=True) as launch, \
             patch.object(server.time,"monotonic",side_effect=[0,1801]), \
             patch("builtins.print") as output:
            server.serve(lambda action,data:{},launch=True)
        self.assertTrue(launch.call_args.args[0].startswith("http://127.0.0.1:"))
        self.assertNotIn(launch.call_args.args[0],str(output.call_args))
