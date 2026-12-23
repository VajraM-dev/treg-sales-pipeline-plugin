import json
import io
import zipfile
from xml.etree import ElementTree
from pathlib import Path
import sys
import threading
import unittest
from http.client import HTTPConnection

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'plugins'/'sales-pipeline'))
import server


class ServerTests(unittest.TestCase):
    def test_excel_preserves_contacts_and_literal_text(self):
        board = dict(accounts=[dict(domain="a.example",score=32.5,contacts=[
            dict(contact="=1+2",role="A & B",research_email=dict(email="a@a.example",status="Catch-all")),
            dict(contact="Sam",email="sam@a.example")]),dict(domain="b.example")])
        with zipfile.ZipFile(io.BytesIO(server.excel.workbook(board))) as book:
            sheet = ElementTree.fromstring(book.read("xl/worksheets/sheet1.xml"))
        rows = sheet.findall(".//{*}row")
        self.assertEqual([len(row) for row in rows],[26]*4)
        self.assertIsNone(sheet.find(".//{*}f"))
        self.assertEqual([''.join(c.itertext()) for c in rows[1][:7]],
                         ['a.example','=1+2','A & B','','','a@a.example','Catch-all'])
        self.assertEqual(rows[1][12][0].text,'32.5')
        self.assertEqual(sheet.find("{*}autoFilter").get("ref"),"A1:Z4")

    def test_loopback_boundary(self):
        calls = []
        httpd, url = server.make_server(lambda action,data: calls.append(action) or data)
        self.addCleanup(httpd.server_close)
        threading.Thread(target=httpd.serve_forever,daemon=True).start()
        self.addCleanup(httpd.shutdown)
        client = HTTPConnection(*httpd.server_address,timeout=3)
        self.addCleanup(client.close)
        auth = {'Authorization':'Bearer '+url.split('#')[1],'Content-Type':'application/json'}
        for headers,path,expected in [
            ({},'excel',403), ({},'dashboard',403), (auth|{'Origin':'https://other.example'},'dashboard',403),
            (auth|{'Host':'other.example'},'dashboard',403), (auth,'lookup',404),
            (auth,'init',404),(auth,'batch_lookup',404),(auth,'result',404),
            ({},'create_campaign',403),(auth,'create_campaign',200),
            (auth,'campaigns',200),(auth,'leads',200),(auth,'dashboard',200)
        ]:
            client.request('POST','/api/'+path,'{}',headers)
            response = client.getresponse()
            self.assertEqual(response.status,expected)
            json.loads(response.read())
        self.assertEqual(calls,['create_campaign','campaigns','leads','dashboard'])
