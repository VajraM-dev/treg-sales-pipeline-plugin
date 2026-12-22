import sys, unittest
from pathlib import Path
from types import SimpleNamespace
from datetime import date,timedelta
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"plugins"/"sales-pipeline"))
import priority


class PriorityTests(unittest.TestCase):
    today = date(2026,12,22)

    def test_stale_signals_and_blocks(self):
        ctx = SimpleNamespace(today=self.today,check=lambda *a:"clear")
        row = dict(domain="studio.example",guard="clear",status="researched",
                   scores=dict(fit=30,activity=25,problem=20,offer=15,role=10),
                   signal_date=str(self.today))
        self.assertEqual(priority.sales(ctx,row)["temperature"],"hot")
        row["signal_date"]=str(self.today-timedelta(days=91))
        self.assertEqual(priority.sales(ctx,row)["temperature"],"warm")
        for change in (dict(guard="review required"),dict(disqualifiers=["Competitor"]),dict(suppression=True)):
            self.assertEqual(priority.sales(ctx,row|change)["temperature"],"blocked")

    def test_music_fit_does_not_grant_permission(self):
        outlet = dict(score=90,scores=dict(fit=40,activity=20,access=10),eligible=True,
                      evidence_date=str(self.today),submission_open=True,submission_route="https://label.example")
        def level(**changes):
            return priority.music(self.today,outlet|changes,"clear","eligible")["temperature"]
        self.assertEqual(level(),"hot")
        self.assertEqual(level(submission_open=False),"warm")
        self.assertEqual(level(deadline="2026-12-21"),"warm")
        self.assertEqual(level(rights_conflict=True),"blocked")
        self.assertEqual(level(score=45),"cold")
