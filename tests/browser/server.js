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
  db.plan = null; // a test sets the state it needs, from load('plan')
  const requests = []; // every POST and DELETE: { method, path, body }
  const history = []; // snapshots for undo
  let origin = '';
  db.leads = {};
  for (const l of LISTS.flatMap(k => db.today[k])) db.leads[l.lead_id] = JSON.parse(JSON.stringify(l));
  const originalFooters = new Map();
  const originalChecks = new Map();
  for (const l of LISTS.flatMap(k => db.today[k])) {
    if (l.message && Array.isArray(l.message.footer)) originalFooters.set(l.lead_id, l.message.footer.slice());
    if (Array.isArray(l.checks)) originalChecks.set(l.lead_id, l.checks.slice());
  }
  const token = crypto.randomBytes(32).toString('hex');
  const code = crypto.randomBytes(32).toString('hex');
  const codes = new Set([code]); // each works once

  const snapshot = () => history.push(JSON.stringify(db));
  const leads = () => LISTS.flatMap(k => db.today[k]);
  const dropLeads = test => { for (const k of LISTS) db.today[k] = db.today[k].filter(l => !test(l)); };
  const person = id => db.contacts.people.find(p => p.person_id === id);
  const fail = message => ({ __fail: message });

  function synthesizeLead(id) {
    const card = db.board.cards.find(c => c.lead_id === id) || null;
    let holder = null;
    let summary = null;
    if (db.contact && Array.isArray(db.contact.leads)) {
      summary = db.contact.leads.find(l => l.lead_id === id) || null;
      if (summary) holder = db.contact;
    }
    if (!card && !summary) return null;
    const personId = card ? card.person_id : holder.person_id;
    const row = person(personId) || {};
    const name = card ? card.name : row.name || '';
    const status = card ? card.status : summary.status;
    const emailRoute = holder ? (holder.routes || []).find(r => r.kind === 'email') : null;
    const summaryMessage = summary ? summary.message : null;
    const body = summaryMessage && typeof summaryMessage === 'object' ? summaryMessage.body
      : (typeof summaryMessage === 'string' ? summaryMessage : `Saved message for ${name}.`);
    const message = summary && summary.has_message ? {
      kind: status === 'replied' ? 'answer'
        : (status === 'waiting' || status === 'closed' ? 'followup' : 'first'),
      body,
      fact_text: '',
      footer: []
    } : null;
    return {
      lead_id: id,
      person_id: personId,
      campaign_id: summary ? summary.campaign_id : null,
      bet: summary ? summary.bet : (card ? card.bet : ''),
      name,
      role: row.role || '',
      company: card ? card.company : row.company || '',
      city: card ? card.city : row.city || '',
      country: row.country || '',
      status,
      status_since: card ? card.status_since : '2027-01-01',
      line: card ? card.next_step : '',
      next_step: card ? card.next_step : '',
      due_on: null,
      missing: card ? card.missing : null,
      fit: 'yes',
      fit_reason: '',
      why_person: '',
      guess: '',
      signal: null,
      reason_now: false,
      routes: holder ? holder.routes || [] : [],
      email: emailRoute ? emailRoute.value : null,
      reply: null,
      message,
      checks: [],
      rule_note: '',
      close_reason: null,
      deal_minor: null,
      deal_currency: null,
      history: []
    };
  }

  function leadFor(id) {
    const live = leads().find(l => l.lead_id === id);
    if (live) return live;
    if (db.leads && db.leads[id]) return db.leads[id];
    return synthesizeLead(id);
  }

  function defaultFooter() {
    const profile = db.state.profile || {};
    const lines = [];
    const postal = String(profile.postal_address || '').trim();
    if (postal) lines.push(`Example Agency, ${postal}`);
    lines.push('If you would rather not hear from me, reply "no thanks" and I will not write again.');
    return lines;
  }

  function saveMessage(id, body) {
    if (typeof body !== 'string' || !body.trim()) return fail('Write a message first.');
    let lead = leads().find(l => l.lead_id === id);
    if (!lead && db.leads[id] && db.leads[id].lead_id === id) lead = db.leads[id];
    if (!lead) lead = synthesizeLead(id);
    if (!lead) return fail('Lead not found.');
    if (!lead.message) {
      const kind = lead.status === 'replied' ? 'answer'
        : (lead.status === 'waiting' || lead.status === 'closed' ? 'followup' : 'first');
      const footer = originalFooters.has(id) ? originalFooters.get(id).slice() : defaultFooter();
      lead.message = { kind, body, fact_text: '', footer };
      if (!Array.isArray(lead.checks) || !lead.checks.length) {
        lead.checks = originalChecks.has(id) ? originalChecks.get(id).slice() : (lead.checks || []);
      }
    } else {
      lead.message.body = body;
    }
    if (!leads().includes(lead)) db.leads[id] = lead;
    if (db.contact && Array.isArray(db.contact.leads)) {
      const summary = db.contact.leads.find(l => l.lead_id === id);
      if (summary) summary.has_message = true;
    }
    return lead;
  }

  function contact(id) {
    if (id === db.contact.person_id) return db.contact;
    const row = person(id);
    if (!row) return null;
    const lead = leads().find(l => l.person_id === id) ||
      (db.leads ? Object.values(db.leads).find(l => l.person_id === id) : null);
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
    const live = leads().find(l => l.lead_id === id);
    if (live) db.leads[id] = { ...JSON.parse(JSON.stringify(live)), status: to };
    else if (db.leads[id]) db.leads[id].status = to;
    if (db.contact && Array.isArray(db.contact.leads)) {
      const summary = db.contact.leads.find(l => l.lead_id === id);
      if (summary) summary.status = to;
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
      if (p === '/api/plan') return db.plan;
      if ((m = p.match(/^\/api\/bets\/(\d+)\/companies$/))) return db.companies || [];
      if (p === '/api/bets') return db.bets;
      if (p === '/api/contacts') return contacts(url.searchParams);
      if ((m = p.match(/^\/api\/contacts\/(\d+)$/))) return contact(Number(m[1])) || undefined;
      if ((m = p.match(/^\/api\/leads\/(\d+)$/))) return leadFor(Number(m[1])) || undefined;
      return undefined;
    }
    if (p === '/api/undo') {
      const last = history.pop();
      if (!last) return fail('There is nothing to undo.');
      const { revision } = db.state;
      const { plan } = db; // approving and stopping cannot be undone
      Object.assign(db, JSON.parse(last), { plan });
      db.state.revision = revision + 1;
      return 'Saved a draft';
    }
    snapshot();
    db.state.revision += 1;
    if (p === '/api/requests') {
      const b = body || {};
      const maxId = (db.state.requests || []).reduce((high, r) => Math.max(high, Number(r.id) || 0), 0);
      const pid = b.person_id == null ? null : b.person_id;
      const cid = b.campaign_id == null ? null : b.campaign_id;
      const row = pid == null ? null : person(pid);
      const betRow = cid == null || !db.bets || !db.bets.bets
        ? null : db.bets.bets.find(x => x.campaign_id === cid);
      if (!Array.isArray(db.state.requests)) db.state.requests = [];
      db.state.requests.unshift({
        id: maxId + 1, action: b.action || 'custom', person_id: pid,
        person: row ? row.name : null, campaign_id: cid, bet: betRow ? betRow.title : null,
        text: b.text || '', state: 'waiting', result: null, created_at: '2027-01-12T09:00:00Z'
      });
      return {};
    }
    if ((m = p.match(/^\/api\/plan\/(\d+)\/(approve|stop)$/))) {
      const { plan } = db;
      if (!plan || plan.plan_id !== Number(m[1]) || !['draft', 'approved'].includes(plan.state)) return fail('That plan is not open.');
      const at = '2027-01-12T10:00:00Z';
      const total = key => plan.campaigns.reduce((sum, c) => sum + c[key], 0);
      if (m[2] === 'approve') {
        const micro = Math.round(Number(body.budget_usd) * 1e6);
        if (!(micro > 0)) return fail('Enter a budget above 0.');
        if (plan.state === 'draft') {
          for (const c of plan.campaigns) {
            c.allocated_micro = Math.floor(micro / 2 / plan.campaigns.length);
            c.left_micro = c.allocated_micro;
          }
          plan.approved_at = at;
        } else if (micro < total('allocated_micro')) return fail('The budget is below what the campaigns already have.');
        Object.assign(plan, { state: 'approved', limit_micro: micro });
        plan.log.unshift({ at, campaign_id: null, campaign: null, text: `Approved $${(micro / 1e6).toFixed(2)}.` });
      } else {
        for (const c of plan.campaigns) Object.assign(c, { allocated_micro: c.charged_micro + c.reserved_micro, left_micro: 0 });
        Object.assign(plan, { state: 'stopped', ended_at: at });
      }
      plan.left_micro = (plan.limit_micro || 0) - plan.charged_micro - plan.reserved_micro;
      plan.unallocated_micro = (plan.limit_micro || 0) - total('allocated_micro');
      return plan;
    }
    if (p === '/api/profile') {
      db.state.profile = db.state.profiles.find(x => x.id === body.id);
      return {};
    }
    if ((m = p.match(/^\/api\/leads\/(\d+)\/(status|message|sent|skip)$/))) {
      const id = Number(m[1]);
      if (m[2] === 'status') {
        move(id, body.to);
        return leadFor(id) || {};
      }
      if (m[2] === 'sent') {
        move(id, 'waiting');
        return leadFor(id) || {};
      }
      if (m[2] === 'skip') {
        dropLeads(l => l.lead_id === id);
        return {};
      }
      return saveMessage(id, body.body);
    }
    if ((m = p.match(/^\/api\/contacts\/(\d+)(?:\/(bet|optout|bounce))?$/))) {
      const id = Number(m[1]);
      if (method === 'DELETE') {
        db.contacts.people = db.contacts.people.filter(c => c.person_id !== id);
        db.board.cards = db.board.cards.filter(c => c.person_id !== id);
        dropLeads(l => l.person_id === id);
      } else if (m[2] === 'optout') {
        const row = person(id);
        if (row) row.state = 'do_not_contact';
        if (db.contact && db.contact.person_id === id) {
          db.contact.state = 'do_not_contact';
          db.contact.opted_out_on = db.state.today;
          for (const lead of db.contact.leads || []) lead.status = 'closed';
        }
        dropLeads(l => l.person_id === id);
      } else if (m[2] === 'bounce') {
        const contact = db.contact && db.contact.person_id === id ? db.contact : null;
        if (contact) {
          const route = (contact.routes || []).find(r => r.kind === 'email' && r.value === body.email);
          if (route) {
            route.result = 'invalid';
            route.checked_on = db.state.today;
          }
        }
      } else if (m[2] === 'bet') {
        const chosen = (db.bets.bets || []).find(b => b.campaign_id === body.campaign_id);
        const title = chosen ? chosen.title : '';
        const row = person(id);
        if (row) {
          row.bets = [title, ...(row.bets || []).filter(t => t !== title)];
          if (row.state === 'no_bet') row.state = 'not_ready';
        }
        if (db.contact && db.contact.person_id === id) {
          db.contact.bets = [title, ...(db.contact.bets || []).filter(t => t !== title)];
          const maxLead = (db.contact.leads || []).reduce((high, l) => Math.max(high, l.lead_id), id);
          db.contact.leads = db.contact.leads || [];
          db.contact.leads.unshift({
            lead_id: maxLead + 1,
            campaign_id: body.campaign_id,
            bet: title,
            status: 'not_ready',
            has_message: false
          });
        }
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
        if (url.pathname === '/api/export.xlsx') {
          const only = url.searchParams.get('only') || 'all';
          return ['all', 'today', 'pipeline'].includes(only)
            ? send(200, 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', only)
            : json(400, null, 'Export today, pipeline or everything.');
        }
        const data = handle(req.method, url, body);
        if (data === undefined) return json(404, null, 'Not found.');
        if (data && data.__fail) return json(409, null, data.__fail);
        return json(200, data);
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

module.exports = { start, load };
