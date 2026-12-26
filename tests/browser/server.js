'use strict';
// Stand-in for the real server: web/ plus /api/* from web/fixtures, changes kept in memory.
// start() is the only place that launches the app. To test the real program, make it
// run "pipeline open --demo" and return that address as url.
const crypto = require('node:crypto');
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');

const WEB = path.join(__dirname, '..', '..', 'web');
const POLICY = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; connect-src 'self'; " +
  "img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2' };
const LISTS = ['replies', 'followups', 'first_messages'];

const load = name => JSON.parse(fs.readFileSync(path.join(WEB, 'fixtures', name + '.json'), 'utf8'));

async function start() {
  const db = {};
  for (const name of ['state', 'today', 'board', 'bets', 'contacts', 'contact']) db[name] = load(name);
  const requests = []; // every POST and DELETE: { method, path, body }
  const history = []; // snapshots for undo
  let origin = '';
  const token = crypto.randomBytes(32).toString('hex');
  const code = crypto.randomBytes(32).toString('hex');
  const codes = new Set([code]); // each works once

  const snapshot = () => history.push(JSON.stringify(db));
  const leads = () => LISTS.flatMap(k => db.today[k]);
  const dropLeads = test => { for (const k of LISTS) db.today[k] = db.today[k].filter(l => !test(l)); };
  const person = id => db.contacts.people.find(p => p.person_id === id);

  function contact(id) {
    if (id === db.contact.person_id) return db.contact;
    const row = person(id);
    if (!row) return null;
    const lead = leads().find(l => l.person_id === id);
    return {
      ...row, domain: null, fit: null, fit_reason: '', routes: lead ? lead.routes : [], signals: [],
      source_label: '', source_url: '', found_on: '', opted_out_on: null, warning: null, history: [],
      leads: lead ? [{ lead_id: lead.lead_id, campaign_id: lead.campaign_id, bet: lead.bet, status: lead.status, has_message: !!lead.message }] : []
    };
  }

  function contacts(query) {
    const q = (query.get('q') || '').toLowerCase();
    const filter = query.get('filter') || 'all';
    const keep = {
      all: () => true, contacted: c => c.last_contact, never_contacted: c => !c.last_contact,
      not_a_fit: c => c.state === 'not_a_fit', do_not_contact: c => c.state === 'do_not_contact'
    }[filter];
    const people = db.contacts.people.filter(c => keep(c) &&
      [c.name, c.company, c.industry, ...c.bets].join(' ').toLowerCase().includes(q));
    return { people, page: 1, pages: 1, matching: people.length, total: db.contacts.people.length };
  }

  function move(id, to) {
    const card = db.board.cards.find(c => c.lead_id === id);
    if (card) {
      card.status = to;
      const row = person(card.person_id);
      if (row) row.state = to;
    }
    dropLeads(l => l.lead_id === id);
  }

  // Returns the response data, or undefined for an unknown route.
  function handle(method, url, body) {
    const p = url.pathname;
    let m;
    if (method === 'GET') {
      if (p === '/api/state') return db.state;
      if (p === '/api/today') return db.today;
      if (p === '/api/board') return db.board;
      if (p === '/api/bets') return db.bets;
      if (p === '/api/contacts') return contacts(url.searchParams);
      if ((m = p.match(/^\/api\/contacts\/(\d+)$/))) return contact(Number(m[1])) || undefined;
      return undefined;
    }
    if (p === '/api/undo') {
      const last = history.pop();
      if (!last) return 'Nothing to undo.';
      const revision = db.state.revision;
      Object.assign(db, JSON.parse(last));
      db.state.revision = revision + 1;
      return 'Undone.';
    }
    snapshot();
    db.state.revision += 1;
    if (p === '/api/requests') return {};
    if (p === '/api/profile') {
      db.state.profile = db.state.profiles.find(x => x.id === body.id);
      return {};
    }
    if ((m = p.match(/^\/api\/leads\/(\d+)\/(status|message|sent|skip)$/))) {
      const id = Number(m[1]);
      if (m[2] === 'status') move(id, body.to);
      else if (m[2] === 'sent') move(id, 'waiting');
      else if (m[2] === 'skip') dropLeads(l => l.lead_id === id);
      else for (const l of leads()) if (l.lead_id === id) l.message.body = body.body;
      return {};
    }
    if ((m = p.match(/^\/api\/contacts\/(\d+)(?:\/(bet|optout|bounce))?$/))) {
      const id = Number(m[1]);
      if (method === 'DELETE') {
        db.contacts.people = db.contacts.people.filter(c => c.person_id !== id);
        db.board.cards = db.board.cards.filter(c => c.person_id !== id);
        dropLeads(l => l.person_id === id);
      } else if (m[2] === 'optout') {
        person(id).state = 'do_not_contact';
        dropLeads(l => l.person_id === id);
      }
      return {};
    }
    const bet = (m = p.match(/^\/api\/bets\/(\d+)\/(start|stop)$/)) && db.bets.bets.find(b => b.campaign_id === Number(m[1]));
    if (bet) {
      bet.state = m[2] === 'start' ? 'running' : 'stopped';
      return {};
    }
    return undefined;
  }

  const server = http.createServer((req, res) => {
    const headers = {
      'Content-Security-Policy': POLICY, 'X-Content-Type-Options': 'nosniff',
      'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer'
    };
    const send = (status, type, content) => {
      res.writeHead(status, { ...headers, 'Content-Type': type });
      res.end(content);
    };
    const json = (status, data, message) => send(status, 'application/json', JSON.stringify(
      { ok: !message, data: message ? null : data, error: message ? { code: 'usage', message } : null, next: [] }));
    const url = new URL(req.url, origin);
    const chunks = [];
    req.on('data', c => chunks.push(c));
    req.on('end', () => {
      if (url.pathname.startsWith('/api/')) {
        const text = Buffer.concat(chunks).toString('utf8');
        const body = text ? JSON.parse(text) : undefined;
        const signIn = url.pathname === '/api/session';
        if (!signIn && req.headers['x-pipeline-token'] !== token) return json(401, null, 'Open the dashboard with: pipeline open');
        if (req.method !== 'GET') {
          if (req.headers.origin !== origin || req.headers['x-pipeline'] !== '1') return json(403, null, 'Forbidden.');
          if (signIn) return codes.delete(body.code) ? json(200, { token }) : json(401, null, 'Open the dashboard with: pipeline open');
          requests.push({ method: req.method, path: url.pathname, body });
        }
        const data = handle(req.method, url, body);
        return data === undefined ? json(404, null, 'Not found.') : json(200, data);
      }
      const file = path.join(WEB, url.pathname === '/' ? 'index.html' : path.basename(url.pathname));
      fs.readFile(file, (err, content) => err
        ? send(404, 'text/plain', 'Not found')
        : send(200, TYPES[path.extname(file)] || 'application/octet-stream', content));
    });
  });

  const listen = port => new Promise(done => server.listen(port, '127.0.0.1', done));
  await listen(0);
  const { port } = server.address();
  origin = `http://127.0.0.1:${port}`;
  const stop = () => new Promise(done => { server.close(() => done()); server.closeAllConnections(); });
  return { url: `${origin}/#c=${code}`, token, db, requests, stop, restart: () => listen(port) };
}

module.exports = { start };
