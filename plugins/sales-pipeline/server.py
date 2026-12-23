"""Loopback only. The per-launch capability is never sent in the URL path."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import secrets
import sqlite3
import time
import webbrowser
import excel

from sales import ACTIONS

ASSETS = {'/': ('index.html','text/html'), '/app.js': ('app.js','text/javascript'),
          '/style.css': ('style.css','text/css')}


def make_server(execute):
    token = secrets.token_urlsafe(32)

    class Handler(BaseHTTPRequestHandler):
        def setup(self):
            super().setup()
            self.connection.settimeout(10)

        def log_message(self, *args):
            pass

        def respond(self, status, data, mime='application/json'):
            if mime=='application/json':
                data = json.dumps(data).encode()
            self.send_response(status)
            self.send_header('Content-Type',mime if mime == excel.MIME else mime+'; charset=utf-8')
            self.send_header('Content-Length',str(len(data)))
            self.send_header('Cache-Control','no-store')
            self.send_header('X-Content-Type-Options','nosniff')
            self.send_header('Referrer-Policy','no-referrer')
            self.send_header('Content-Security-Policy',
                "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; object-src 'none'")
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.headers.get('Host') != host or self.path not in ASSETS:
                return self.respond(404,{})
            name,mime = ASSETS[self.path]
            self.respond(200,(Path(__file__).parent/'web'/name).read_bytes(),mime)

        def do_POST(self):
            # Read bounded bodies before rejection to avoid resetting a Windows loopback client.
            try:
                size = int(self.headers.get('Content-Length','0'))
            except ValueError:
                size = 0
            if not 0<size<=262144 or self.headers.get('Transfer-Encoding'):
                return self.respond(400,{'error':'Expected JSON up to 256 KiB'})
            body = self.rfile.read(size)
            if (self.headers.get('Host') != host or self.headers.get('Origin',origin) != origin or
                not secrets.compare_digest(self.headers.get('Authorization','').encode(),b'Bearer '+token.encode())):
                return self.respond(403,{'error':'Reopen the private CRM link.'})
            action = self.path.removeprefix('/api/')
            if self.path != '/api/'+action or action not in ACTIONS | {'workspace','configure','dashboard','campaigns','create_campaign','leads','excel'}:
                return self.respond(404,{'error':'Unknown action'})
            httpd.last_use = time.monotonic()
            try:
                if self.headers.get_content_type()!='application/json':
                    raise ValueError('Expected JSON up to 256 KiB')
                data = json.loads(body)
                if action=='configure' and (not isinstance(data,dict) or set(data)-{'workspace_id','owner','sender','signature','offer','calendar'}):
                    raise ValueError('Use the setup skill for proof and campaign changes')
                if action == 'excel':
                    board = execute('dashboard', {'workspace_id':data['workspace_id'], 'preview_emails':True})
                    return self.respond(200,excel.workbook(board),excel.MIME)
                result = execute(action,data)
            except ValueError as exc:
                return self.respond(400,{'error':str(exc)})
            except (KeyError,TypeError,OverflowError,RecursionError,AttributeError):
                return self.respond(400,{'error':'Invalid input or configuration'})
            except (OSError,sqlite3.Error):
                return self.respond(503,{'error':'Check local storage and profile configuration.'})
            self.respond(200,result)

    httpd = ThreadingHTTPServer(('127.0.0.1',0),Handler)
    host = f'127.0.0.1:{httpd.server_port}'
    origin = 'http://'+host
    return httpd, origin+'/#'+token


def serve(execute, launch=False):
    httpd, link = make_server(execute)
    with httpd:
        try:
            if launch:
                httpd.timeout = 5
                httpd.last_use = time.monotonic()
                if not webbrowser.open(link):
                    raise ValueError('No browser available. Run serve in a private local terminal.')
                print('Local CRM launched. Idle timeout 30 minutes.',flush=True)
                while time.monotonic()-httpd.last_use < 1800:
                    httpd.handle_request()
            else:
                print(link,flush=True)
                httpd.serve_forever()
        except KeyboardInterrupt:
            pass
