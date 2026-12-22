import json
from pathlib import Path
import sys
import threading
import unittest
from http.client import HTTPConnection

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'plugins'/'sales-pipeline'))
import server


class ServerTests(unittest.TestCase):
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
            ({},'dashboard',403), (auth|{'Origin':'https://other.example'},'dashboard',403),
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
