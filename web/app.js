'use strict';

const $ = (s, root = document) => root.querySelector(s);
const $$ = (s, root = document) => Array.from(root.querySelectorAll(s));

function el(tag, attrs, ...kids) {
  const node = document.createElement(tag);
  const a = attrs || {};
  for (const key of Object.keys(a)) {
    const val = a[key];
    if (val === null || val === undefined || val === false) continue;
    if (key === 'class') node.className = val;
    else if (key === 'text') node.textContent = String(val);
    else if (key.startsWith('on') && typeof val === 'function') node.addEventListener(key.slice(2), val);
    else if (val === true) node.setAttribute(key, '');
    else node.setAttribute(key, String(val));
  }
  const list = [];
  for (const kid of kids) {
    if (Array.isArray(kid)) for (const inner of kid) list.push(inner);
    else list.push(kid);
  }
  for (const kid of list) {
    if (kid === null || kid === undefined || kid === false) continue;
    node.append(kid instanceof Node ? kid : document.createTextNode(String(kid)));
  }
  return node;
}

function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

const STATUS_VALUES = ['not_ready', 'ready', 'waiting', 'replied', 'meeting', 'snoozed', 'closed'];
const STATUS_LABELS = {
  not_ready: 'Not ready',
  ready: 'Ready',
  waiting: 'Waiting',
  replied: 'Replied',
  meeting: 'Meeting',
  snoozed: 'Snoozed',
  closed: 'Closed'
};
const CONTACT_LABELS = {
  no_bet: 'No bet',
  not_ready: 'Not ready',
  ready: 'Ready',
  waiting: 'Waiting',
  replied: 'Replied',
  meeting: 'Meeting',
  snoozed: 'Snoozed',
  closed: 'Closed',
  not_a_fit: 'Not a fit',
  do_not_contact: 'Do not contact'
};
const RESULT_LABELS = {
  valid: 'Verified',
  invalid: 'Invalid',
  catch_all: 'Catch-all',
  risky: 'Risky',
  unknown: 'Unknown',
  unchecked: 'Not checked'
};
const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const REQUEST_LABELS = {
  write: 'Write a message',
  shorten: 'Make it shorter',
  another_angle: 'Try another angle',
  find_more: 'Find more like this',
  refresh: 'Refresh details',
  custom: 'Ask Claude'
};
const SHOWN_REQUESTS_KEY = 'pipeline.request-results-shown';

const S = {
  fixtures: new URLSearchParams(location.search).has('fixtures'),
  state: null,
  today: null,
  board: null,
  bets: null,
  contacts: null,
  contact: null,
  contactCache: {},
  page: 'today',
  selected: null,
  selectedIndex: 0,
  externalLead: null,
  contactsQuery: { q: '', filter: 'all', page: 1 },
  loading: true,
  error: null,
  undoStack: [],
  editing: false,
  pollBusy: false,
  disconnected: false,
  signedOut: false,
  toastTimer: null
};

const PLAINTEXT_ONLY = (() => {
  const probe = document.createElement('div');
  probe.setAttribute('contenteditable', 'plaintext-only');
  return probe.contentEditable === 'plaintext-only';
})();

function statusLabel(value) {
  if (value === 'meeting' && S.state && S.state.profile && S.state.profile.kind === 'label') return 'Supported';
  return STATUS_LABELS[value] || value;
}

function contactLabel(value) {
  return CONTACT_LABELS[value] || value;
}

function firstName(name) {
  return String(name || '').trim().split(/\s+/)[0] || '';
}

function personRequestsNode(lead) {
  const personRequests = ((S.state && S.state.requests) || []).filter(request =>
    request.person_id === lead.person_id && (request.state === 'waiting' || request.state === 'failed')
  );
  if (!personRequests.length) return null;
  const requestsBox = el('div', { class: 'reqs', 'aria-label': 'Claude requests' });
  requestsBox.append(el('h2', {}, 'Claude requests'));
  for (const request of personRequests) {
    const failed = request.state === 'failed';
    const detail = failed
      ? `Claude could not do it: ${request.result || 'no reason given'}`
      : 'Waiting for Claude';
    requestsBox.append(el('div', { class: 'req' + (failed ? ' failed' : '') },
      el('b', {}, requestLabel(request)),
      el('span', {}, detail)
    ));
  }
  return requestsBox;
}

function updateRequestsBox() {
  const letter = $('#today .det .letter');
  if (!letter) return;
  const old = $('.reqs', letter);
  if (old) old.remove();
  const lead = S.externalLead || todayLeadById(S.selected);
  if (!lead) return;
  const box = personRequestsNode(lead);
  if (box) letter.append(box);
}

function requestLabel(request) {
  if (!request) return 'Request';
  if (request.action === 'custom' && request.text) return `Ask Claude: ${request.text}`;
  return REQUEST_LABELS[request.action] || request.action || 'Request';
}

function requestResultKey(request) {
  return `${request.id}:${request.state}:${request.result || ''}`;
}

function loadShownRequestKeys() {
  try {
    const raw = sessionStorage.getItem(SHOWN_REQUESTS_KEY);
    const list = raw ? JSON.parse(raw) : [];
    return new Set(Array.isArray(list) ? list : []);
  } catch (e) {
    return new Set();
  }
}

function saveShownRequestKeys(shown) {
  try {
    sessionStorage.setItem(SHOWN_REQUESTS_KEY, JSON.stringify(Array.from(shown)));
  } catch (e) {
    // The toast still appears once on this page.
  }
}

function processRequestResults(requests) {
  const shown = loadShownRequestKeys();
  const fresh = [];
  for (const request of requests || []) {
    if (!request || (request.state !== 'done' && request.state !== 'failed')) continue;
    const key = requestResultKey(request);
    if (shown.has(key)) continue;
    shown.add(key);
    fresh.push(request);
  }
  if (!fresh.length) return;
  fresh.sort((a, b) => {
    const at = String(a.created_at || '');
    const bt = String(b.created_at || '');
    if (at !== bt) return at < bt ? -1 : 1;
    return (Number(a.id) || 0) - (Number(b.id) || 0);
  });
  saveShownRequestKeys(shown);
  for (const request of fresh) {
    if (request.state === 'failed') {
      toast(`Claude could not do it: ${request.result || 'no reason given'}`);
    } else {
      toast(request.result || 'Claude finished.');
    }
  }
}

function nextMessageKind(lead) {
  if (lead && lead.message && lead.message.kind) return lead.message.kind;
  if (lead && lead.status === 'replied') return 'answer';
  return 'first';
}

function messageBlockReason(lead) {
  const kind = nextMessageKind(lead);
  if (kind !== 'answer' && lead.missing) return lead.missing;
  if (kind !== 'answer' && !lead.email) return 'Missing: an email address';
  return null;
}

async function copyAddress(email) {
  try {
    await navigator.clipboard.writeText(email);
    toast('Address copied.');
  } catch (e) {
    toast('Could not copy the address.');
  }
}

function parseDate(value) {
  if (!value) return null;
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return new Date(value + 'T00:00:00Z');
  const d = new Date(value);
  return isNaN(d.getTime()) ? null : d;
}

function fmtLongDate(value) {
  const d = parseDate(value);
  if (!d) return '';
  return `${WEEKDAYS[d.getUTCDay()]} ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`;
}

function fmtDayMonth(value) {
  const d = parseDate(value);
  if (!d) return '';
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`;
}

function fmtShortDate(value) {
  const d = parseDate(value);
  if (!d) return '';
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()].slice(0, 3)}`;
}

function todayStr() {
  if (S.state && S.state.today) return S.state.today;
  if (S.today && S.today.date) return S.today.date;
  return new Date().toISOString().slice(0, 10);
}

function addDaysStr(value, days) {
  const d = parseDate(value);
  if (!d) return value;
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}

function addMonthsStr(value, months) {
  const d = parseDate(value);
  if (!d) return value;
  const day = d.getUTCDate();
  const targetMonth = d.getUTCMonth() + months;
  const year = d.getUTCFullYear() + Math.floor(targetMonth / 12);
  const month = ((targetMonth % 12) + 12) % 12;
  const last = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return new Date(Date.UTC(year, month, Math.min(day, last))).toISOString().slice(0, 10);
}

function daysBetween(from, to) {
  const a = parseDate(from);
  const b = parseDate(to);
  if (!a || !b) return 0;
  return Math.round((b.getTime() - a.getTime()) / 86400000);
}

function safeLink(url, text, cls) {
  if (typeof url === 'string' && url.startsWith('https://')) {
    return el('a', { href: url, rel: 'noopener noreferrer', target: '_blank', class: cls || null }, text);
  }
  return el('span', { class: cls || null }, text);
}

function joinList(items) {
  const list = (items || []).filter(Boolean);
  if (list.length <= 1) return list.join('');
  if (list.length === 2) return `${list[0]} and ${list[1]}`;
  return `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`;
}

function formatUsd(micro) {
  if (typeof micro !== 'number' || !isFinite(micro)) return '$0';
  const negative = micro < 0;
  const cents = Math.round(Math.abs(micro) / 10000);
  const whole = Math.floor(cents / 100);
  const part = cents % 100;
  const text = part === 0 ? `${whole}` : `${whole}.${String(part).padStart(2, '0')}`;
  return `${negative ? '-' : ''}$${text}`;
}

const CURRENCY_DECIMALS = {
  JPY: 0,
  KRW: 0,
  VND: 0,
  CLP: 0,
  ISK: 0,
  KWD: 3,
  BHD: 3,
  OMR: 3,
  JOD: 3,
  TND: 3
};

function currencyDecimals(code) {
  const upper = String(code || '').trim().toUpperCase();
  return Object.prototype.hasOwnProperty.call(CURRENCY_DECIMALS, upper) ? CURRENCY_DECIMALS[upper] : 2;
}

function parseAmountToMinor(input, currency) {
  const decimals = currencyDecimals(currency);
  let raw = String(input == null ? '' : input).trim().replace(/,/g, '');
  if (raw.startsWith('$')) raw = raw.slice(1);
  if (!raw) return null;
  const pattern = decimals === 0 ? /^\d+$/ : new RegExp(`^\\d+(?:\\.\\d{1,${decimals}})?$`);
  if (!pattern.test(raw)) return null;
  const parts = raw.split('.');
  const frac = (parts[1] || '').padEnd(decimals, '0');
  const combined = (parts[0] + frac).replace(/^0+(?=\d)/, '');
  let minor;
  try {
    minor = BigInt(combined || '0');
  } catch (e) {
    return null;
  }
  if (minor > BigInt(Number.MAX_SAFE_INTEGER)) return null;
  return Number(minor);
}

function parseDollarToMinor(input) {
  return parseAmountToMinor(input, 'USD');
}

function fitText(fit, reason) {
  if (!fit) return 'Not judged yet';
  const r = reason ? `: ${reason}` : '';
  if (fit === 'yes') return `Good fit${r}`;
  if (fit === 'maybe') return `Maybe${r}`;
  return `Not a fit${r}`;
}

function appendHighlighted(node, body, fact) {
  const text = body || '';
  const markText = fact || '';
  if (!markText) {
    node.textContent = text;
    return;
  }
  const index = text.toLowerCase().indexOf(markText.toLowerCase());
  if (index < 0) {
    node.textContent = text;
    return;
  }
  node.append(document.createTextNode(text.slice(0, index)));
  node.append(el('mark', {}, text.slice(index, index + markText.length)));
  node.append(document.createTextNode(text.slice(index + markText.length)));
}

function messageText(node) {
  if (!node) return '';
  const value = typeof node.innerText === 'string' ? node.innerText : node.textContent;
  return String(value || '').replace(/\r\n?/g, '\n');
}

function insertPlainText(target, raw) {
  const text = String(raw || '').replace(/\r\n?/g, '\n');
  const selection = window.getSelection();
  if (!selection || !selection.rangeCount) return;
  let range = selection.getRangeAt(0);
  if (!target.contains(range.commonAncestorContainer)) {
    range = document.createRange();
    range.selectNodeContents(target);
    range.collapse(false);
  }
  range.deleteContents();
  const node = document.createTextNode(text);
  range.insertNode(node);
  const after = document.createRange();
  after.setStartAfter(node);
  after.collapse(true);
  selection.removeAllRanges();
  selection.addRange(after);
}

async function fixtureJson(name) {
  const res = await fetch(`fixtures/${name}.json`, { credentials: 'same-origin' });
  if (!res.ok) throw new Error(`Could not load ${name} (${res.status})`);
  return res.json();
}

function authHeaders() {
  return { 'X-Pipeline': '1', 'X-Pipeline-Token': sessionStorage.getItem('pipeline-token') || '' };
}

// Leaves the page as it is, so text being edited can still be copied.
function noteSignedOut(res) {
  if (res.status !== 401) return;
  S.signedOut = true;
  renderHeader();
  renderNotice();
}

// Swaps the one-time code in the start address for the token of this run.
async function signIn() {
  const code = new URLSearchParams(location.hash.slice(1)).get('c');
  if (!code) return;
  history.replaceState(null, '', location.pathname + location.search);
  try {
    const { token } = await api('POST', '/api/session', { code });
    sessionStorage.setItem('pipeline-token', token);
  } catch (e) {
    S.signedOut = false; // This tab may still have a token that works.
  }
}

async function api(method, path, body) {
  const opts = { method, headers: authHeaders(), credentials: 'omit' };
  if (body !== undefined) {
    opts.headers['Content-Type'] = 'application/json';
    opts.body = JSON.stringify(body);
  }
  const res = await fetch(path, opts);
  noteSignedOut(res);
  let payload = null;
  try {
    payload = await res.json();
  } catch (e) {
    if (!res.ok) throw new Error(`Request failed (${res.status})`);
    throw new Error('The server sent an unreadable answer.');
  }
  if (!res.ok || !payload || payload.ok === false) {
    const message = payload && payload.error && payload.error.message ? payload.error.message : `Request failed (${res.status})`;
    throw new Error(message);
  }
  return payload.data;
}

function snapshot() {
  return JSON.parse(JSON.stringify({
    state: S.state,
    today: S.today,
    board: S.board,
    bets: S.bets,
    contacts: S.contacts,
    contact: S.contact,
    contactCache: S.contactCache,
    selected: S.selected,
    selectedIndex: S.selectedIndex,
    externalLead: S.externalLead,
    contactsQuery: S.contactsQuery
  }));
}

function pushUndo() {
  S.undoStack.push(snapshot());
  if (S.undoStack.length > 20) S.undoStack.shift();
}

function restoreUndo() {
  const snap = S.undoStack.pop();
  if (!snap) return false;
  const copy = JSON.parse(JSON.stringify(snap));
  Object.assign(S, copy);
  S.loading = false;
  S.error = null;
  renderHeader();
  renderNotice();
  renderCurrentPage();
  if ($('#dr').open && S.contact) renderContactPanel(S.contact);
  return true;
}

function afterFixtureMutation() {
  renderHeader();
  renderCurrentPage();
  if ($('#dr').open && S.contact) {
    const cached = S.contactCache[S.contact.person_id] || S.contact;
    S.contact = cached;
    renderContactPanel(cached);
  }
}

function renderHeader() {
  const select = $('#prof');
  const state = S.state;
  clear(select);
  if (state && state.profiles && state.profiles.length) {
    for (const p of state.profiles) {
      select.append(el('option', { value: String(p.id) }, p.name));
    }
    if (state.profile) select.value = String(state.profile.id);
    select.disabled = false;
  } else {
    select.append(el('option', { value: '' }, state ? 'No profile' : 'Loading…'));
    select.disabled = true;
  }

  const kind = state && state.profile ? state.profile.kind : 'agency';
  for (const b of $$('.top nav button')) {
    const needed = b.dataset.p;
    b.hidden = Boolean(needed && needed !== kind);
    if (b.dataset.v === S.page) b.setAttribute('aria-current', 'true');
    else b.removeAttribute('aria-current');
  }

  if (state && state.demo) {
    if (!$('#dm')) select.after(el('span', { class: 'demo', id: 'dm' }, 'Demo, invented data'));
  } else {
    const dm = $('#dm');
    if (dm) dm.remove();
  }

  const wk = $('#wk');
  clear(wk);
  if (state && state.week) {
    wk.append(
      'This week: ',
      el('b', {}, String(state.week.sent)),
      ` of ${state.week.target} sent, `,
      el('b', {}, String(state.week.replies)),
      state.week.replies === 1 ? ' reply, ' : ' replies, ',
      el('b', {}, String(state.week.meetings)),
      state.week.meetings === 1 ? ' meeting' : ' meetings'
    );
  }

  const lv = $('#lv');
  if (S.disconnected || S.signedOut) {
    lv.textContent = 'Not connected';
    lv.className = 'live away';
  } else if (!state) {
    lv.textContent = 'Loading…';
    lv.className = 'live';
  } else if (state.agent === 'working') {
    lv.textContent = 'Claude is working';
    lv.className = 'live busy';
  } else if (state.agent === 'listening') {
    lv.textContent = 'Claude is listening';
    lv.className = 'live';
  } else {
    lv.textContent = 'No agent connected';
    lv.className = 'live away';
  }
}

function renderNotice() {
  const notice = $('#notice');
  clear(notice);
  if (S.signedOut) {
    notice.hidden = false;
    notice.className = 'notice error';
    notice.append('Open the dashboard with: pipeline open');
    return;
  }
  if (S.loading) {
    notice.hidden = false;
    notice.className = 'notice';
    notice.append('Loading…');
    return;
  }
  if (S.disconnected) {
    notice.hidden = false;
    notice.className = 'notice error';
    notice.append('Sales Pipeline has stopped. Run pipeline open to start it again.');
    return;
  }
  if (S.error) {
    notice.hidden = false;
    notice.className = 'notice error';
    notice.append(
      el('span', {}, `Could not load data: ${S.error}`),
      el('button', { type: 'button', class: 'btn s', onclick: () => loadAll() }, 'Retry')
    );
    return;
  }
  notice.hidden = true;
  notice.className = 'notice';
}

function todayEntries() {
  const out = [];
  if (!S.today) return out;
  const add = (list, group) => {
    for (const lead of list || []) out.push({ lead, group });
  };
  add(S.today.replies, 'Answer first');
  add(S.today.followups, 'Follow up');
  add(S.today.first_messages, 'First message');
  return out;
}

function todayLeadById(id) {
  const entry = todayEntries().find(x => x.lead.lead_id === Number(id));
  return entry ? entry.lead : null;
}

function todayLeadForPerson(personId) {
  const entry = todayEntries().find(x => x.lead.person_id === personId && x.lead.message);
  return entry ? entry.lead : null;
}

function renderToday() {
  if (S.signedOut && S.today) return; // The letter may hold text that could not be saved.
  const rail = $('#today .rail');
  const det = $('#today .det');
  clear(rail);
  clear(det);

  if (!S.today) {
    rail.append(el('h1', {}, S.error ? 'Today unavailable' : 'Loading…'));
    if (!S.error) det.append(el('div', { class: 'clear' }, el('h1', {}, 'Loading people today…')));
    return;
  }

  const entries = todayEntries();
  const ids = entries.map(e => e.lead.lead_id);
  if (!S.externalLead) {
    const previousIndex = S.selected ? ids.indexOf(S.selected) : -1;
    if (previousIndex >= 0) S.selectedIndex = previousIndex;
    if (!S.selected || previousIndex < 0) {
      if (ids.length) S.selected = ids[Math.min(S.selectedIndex || 0, ids.length - 1)];
      else S.selected = null;
    }
  }
  const dateValue = (S.state && S.state.today) || S.today.date;
  rail.append(el('h1', {}, entries.length ? (entries.length === 1 ? '1 person today' : `${entries.length} people today`) : 'All done'));
  rail.append(el('p', {}, fmtLongDate(dateValue)));

  let group = '';
  for (const entry of entries) {
    if (entry.group !== group) {
      group = entry.group;
      rail.append(el('h2', {}, group));
    }
    const lead = entry.lead;
    rail.append(el('button', {
      type: 'button',
      class: 'q',
      'aria-current': !S.externalLead && lead.lead_id === S.selected ? 'true' : null,
      onclick: () => {
        S.externalLead = null;
        S.selected = lead.lead_id;
        renderToday();
      }
    }, el('b', {}, lead.name), el('span', {}, lead.company), el('span', {}, lead.line)));
  }

  if (S.externalLead) {
    renderTodayDetail(det, S.externalLead, true);
    return;
  }

  if (!entries.length) {
    det.append(el('div', { class: 'clear' },
      el('h1', {}, 'You are done for today'),
      el('p', {}, 'To fill tomorrow’s list, ask Claude to find more people.')
    ));
    return;
  }

  const selectedEntry = entries.find(e => e.lead.lead_id === S.selected) || entries[0];
  renderTodayDetail(det, selectedEntry.lead);
}

function renderTodayDetail(det, lead, external) {
  det.classList.remove('lit');
  const head = el('div', { class: 'head' });
  const title = el('div', {},
    el('h1', {}, lead.name)
  );
  if (lead.email) {
    title.append(el('div', { class: 'mail' },
      el('span', {}, lead.email),
      el('button', { type: 'button', class: 'btn s', onclick: () => copyAddress(lead.email) }, 'Copy address')
    ));
  }
  title.append(el('p', {}, [lead.role, lead.company, lead.city].filter(Boolean).join(', ')));
  if (external) {
    title.append(el('div', { class: 'outside' },
      el('span', {}, "Not on today's list"),
      el('button', {
        type: 'button',
        class: 'btn s',
        onclick: () => {
          S.externalLead = null;
          renderToday();
        }
      }, "Back to today's list")
    ));
  }
  const statusSelect = el('select', { id: 'ss' }, STATUS_VALUES.map(v => el('option', { value: v }, statusLabel(v))));
  statusSelect.value = lead.status;
  statusSelect.addEventListener('change', () => {
    const to = statusSelect.value;
    const old = lead.status;
    startStatusChange(lead, to, () => { statusSelect.value = old; });
  });
  head.append(title, el('label', { class: 'sel' }, 'Status', statusSelect));

  const letter = el('div', { class: 'letter' });
  if (lead.reply) {
    letter.append(el('div', { class: 'said' },
      el('b', {}, `${firstName(lead.name)} wrote on ${fmtDayMonth(lead.reply.at)}`),
      el('p', {}, lead.reply.text)
    ));
  }

  const msg = lead.message;
  const checks = msg && lead.checks ? lead.checks : [];
  const blockReason = messageBlockReason(lead);
  const paper = el('div', {
    class: 'paper' + (checks.length || (msg && msg.footer && msg.footer.length) || blockReason ? ' has-foot' : '')
  });
  const leftLabel = lead.reply ? 'Your answer' : msg && msg.kind === 'followup' ? 'Your follow-up' : msg && msg.kind === 'answer' ? 'Your answer' : 'Your first message';
  paper.append(el('div', { class: 'to' }, el('span', {}, leftLabel), el('span', {}, 'Click the text to edit')));

  const body = el('div', {
    class: 'body',
    contenteditable: 'plaintext-only',
    role: 'textbox',
    'aria-multiline': 'true',
    'aria-label': 'Message',
    spellcheck: 'false'
  });
  if (!PLAINTEXT_ONLY) {
    body.setAttribute('contenteditable', 'true');
    body.addEventListener('keydown', e => {
      if (e.key !== 'Enter' || e.isComposing) return;
      e.preventDefault();
      insertPlainText(body, '\n');
    });
    body.addEventListener('paste', e => {
      e.preventDefault();
      const text = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      insertPlainText(body, text);
    });
  }
  if (msg) appendHighlighted(body, msg.body || '', msg.fact_text || '');
  body.addEventListener('focus', () => { S.editing = true; });
  body.addEventListener('blur', () => {
    S.editing = false;
    if (!msg) return;
    const text = messageText(body);
    if (text === msg.body) return;
    if (S.fixtures) {
      pushUndo();
      msg.body = text;
      lead.message.body = text;
      return;
    }
    const saving = (async () => {
      try {
        await api('POST', `/api/leads/${lead.lead_id}/message`, { body: text });
        msg.body = text;
        lead.message.body = text;
      } catch (e) {
        toast(e.message);
      }
    })();
    body._saving = saving;
  });
  paper.append(body);
  if (blockReason) {
    paper.append(el('div', { class: 'foot block-reason', id: 'message-block-reason' }, blockReason));
  } else if (msg && msg.footer && msg.footer.length) {
    const foot = el('div', { class: 'foot' });
    for (const line of msg.footer) foot.append(el('div', {}, line));
    paper.append(foot);
  }
  if (checks.length) {
    const list = el('ul', {});
    for (const check of checks) list.append(el('li', {}, check));
    paper.append(el('div', { class: 'foot' }, el('b', {}, 'Check before you send'), list));
  }
  letter.append(paper);

  const ask = el('div', { class: 'ask' });
  const fixed = [
    ['shorten', 'Make it shorter'],
    ['another_angle', 'Try another angle'],
    ['find_more', 'Find more like this']
  ];
  for (const pair of fixed) {
    const action = pair[0];
    const label = pair[1];
    ask.append(el('button', {
      type: 'button',
      class: 'btn',
      onclick: () => askClaude({ action, personId: lead.person_id, campaignId: lead.campaign_id, name: lead.name, label })
    }, label));
  }
  const askInput = el('input', {
    name: 't',
    maxlength: '300',
    'aria-label': 'Tell Claude what to change',
    placeholder: 'Or tell Claude what to change'
  });
  const askForm = el('form', {}, askInput, el('button', { type: 'submit', class: 'btn' }, 'Ask Claude'));
  askForm.addEventListener('submit', e => {
    e.preventDefault();
    const text = askInput.value.trim();
    if (!text) return;
    askInput.value = '';
    askClaude({ action: 'custom', personId: lead.person_id, campaignId: lead.campaign_id, name: lead.name, label: text, text });
  });
  ask.append(askForm);
  letter.append(ask);

  const requestsBox = personRequestsNode(lead);
  if (requestsBox) letter.append(requestsBox);

  const side = el('aside', { class: 'side' });
  const fact = el('section', { class: 'fact' }, el('h2', {}, 'Why now'));
  if (lead.signal) {
    fact.append(el('p', {}, lead.signal.fact));
    fact.append(el('div', {}, safeLink(lead.signal.url, lead.signal.label)));
    const checked = lead.signal.checked_on === dateTodayForDisplay() ? 'checked today' : `checked ${fmtShortDate(lead.signal.checked_on)}`;
    fact.append(el('small', {}, `Dated ${fmtShortDate(lead.signal.dated_on)}, ${checked}`));
  } else {
    fact.append(el('p', {}, 'No dated reason to talk now yet.'));
    fact.append(el('small', {}, 'Checked today'));
  }
  side.append(fact);
  side.append(el('section', {}, el('h2', {}, 'Why this person'), el('p', {}, lead.why_person || 'Not recorded yet.')));
  side.append(el('section', {}, el('h2', {}, 'Our guess, not confirmed'), el('p', {}, lead.guess || 'No guess recorded yet.')));

  const history = el('ul', { class: 'tl' });
  for (const item of lead.history || []) {
    const text = item.title + (item.text ? `: ${item.text}` : '');
    history.append(el('li', {}, el('time', {}, fmtShortDate(item.at)), el('span', {}, text)));
  }
  side.append(el('section', {}, el('h2', {}, 'History'), history));

  const acts = el('div', { class: 'acts' });
  const copyBtn = el('button', { type: 'button', class: 'btn p', id: 'bc' }, 'Copy message', el('kbd', {}, 'C'));
  const sentBtn = el('button', { type: 'button', class: 'btn', id: 'bs' }, 'I sent it', el('kbd', {}, 'S'));
  const snoozeBtn = el('button', { type: 'button', class: 'btn', id: 'bh' }, 'Snooze', el('kbd', {}, 'H'));
  const skipBtn = el('button', { type: 'button', class: 'btn t', id: 'bx' }, 'Skip today', el('kbd', {}, 'X'));
  copyBtn.addEventListener('click', () => copyMessage(lead));
  sentBtn.addEventListener('click', () => markSent(lead));
  if (blockReason) {
    copyBtn.setAttribute('aria-disabled', 'true');
    copyBtn.setAttribute('aria-describedby', 'message-block-reason');
    sentBtn.setAttribute('aria-disabled', 'true');
    sentBtn.setAttribute('aria-describedby', 'message-block-reason');
  }
  snoozeBtn.addEventListener('click', () => openSnoozeDialog(lead));
  skipBtn.addEventListener('click', () => skipLead(lead));
  acts.append(copyBtn, sentBtn, snoozeBtn, skipBtn, el('p', {}, 'J and K move between people'));

  det.append(head, letter, side, acts);

  const lit = (yes) => {
    if (yes) det.classList.add('lit');
    else det.classList.remove('lit');
  };
  fact.addEventListener('mouseenter', () => lit(true));
  fact.addEventListener('mouseleave', () => lit(false));
  for (const mark of $$('mark', body)) {
    mark.addEventListener('mouseenter', () => lit(true));
    mark.addEventListener('mouseleave', () => lit(false));
  }
}

function dateTodayForDisplay() {
  return (S.state && S.state.today) || (S.today && S.today.date) || '';
}

function renderBoard() {
  const cols = $('#pipe .cols');
  const shelf = $('#pipe .shelf');
  clear(cols);
  clear(shelf);
  if (!S.board) {
    cols.append(el('p', { class: 'none' }, S.error ? 'Could not load the pipeline.' : 'Loading…'));
    return;
  }
  const cards = S.board.cards || [];
  const makeColumn = (status, withClass) => {
    const list = cards.filter(c => c.status === status);
    const box = el('div', { class: withClass ? 'col' : '', 'data-s': status });
    box.append(el('h2', {}, statusLabel(status), el('span', {}, String(list.length))));
    if (!list.length) {
      const message = status === 'meeting' ? 'Booked calls appear here.' : 'Nobody here.';
      box.append(el('p', { class: 'none' }, message));
    }
    for (const card of list) box.append(boardCard(card));
    box.addEventListener('dragover', e => {
      e.preventDefault();
      box.classList.add('over');
    });
    box.addEventListener('dragleave', () => box.classList.remove('over'));
    box.addEventListener('drop', e => {
      e.preventDefault();
      box.classList.remove('over');
      const raw = e.dataTransfer ? e.dataTransfer.getData('text/plain') : '';
      const id = Number(raw || dragLeadId);
      if (id) startBoardMove(id, status);
    });
    return box;
  };
  for (const status of STATUS_VALUES.slice(0, 5)) cols.append(makeColumn(status, true));
  for (const status of STATUS_VALUES.slice(5)) shelf.append(makeColumn(status, false));
}

let dragLeadId = null;
let lastChangedLead = null;

function boardCard(card) {
  const days = Math.max(0, daysBetween(card.status_since, todayStr()));
  const article = el('article', {
    class: 'k' + (card.stale ? ' stale' : ''),
    draggable: 'true',
    'data-id': String(card.lead_id)
  });
  article.append(el('b', {}, card.name));
  article.append(el('div', {}, [card.company, card.city].filter(Boolean).join(', ')));
  if (card.missing) article.append(el('p', { class: 'warnb' }, card.missing));
  else article.append(el('p', {}, card.next_step || 'No next step set.'));
  const select = el('select', { 'aria-label': `Status of ${card.name}` }, STATUS_VALUES.map(v => el('option', { value: v }, statusLabel(v))));
  select.value = card.status;
  select.addEventListener('change', () => {
    const old = card.status;
    startBoardMove(card.lead_id, select.value, () => { select.value = old; });
  });
  article.append(el('footer', {}, el('span', {}, `${days} ${days === 1 ? 'day' : 'days'} here`), select));
  article.addEventListener('dragstart', e => {
    dragLeadId = card.lead_id;
    if (e.dataTransfer) {
      e.dataTransfer.setData('text/plain', String(card.lead_id));
      e.dataTransfer.effectAllowed = 'move';
    }
  });
  article.addEventListener('dragend', () => { dragLeadId = null; });
  return article;
}

function startBoardMove(leadId, to, onCancel) {
  if (!S.board) return;
  const card = (S.board.cards || []).find(c => c.lead_id === Number(leadId));
  if (!card) return;
  if (card.status === to) {
    renderBoard();
    if (onCancel) onCancel();
    return;
  }
  if (to === 'ready' && card.missing) {
    toast(`${card.name} is not ready: ${card.missing}`);
    if (onCancel) onCancel();
    return;
  }
  const lead = { lead_id: card.lead_id, person_id: card.person_id, name: card.name, status: card.status };
  startStatusChange(lead, to, onCancel, true);
}

function cardStatusSelect(leadId) {
  const cardEl = $$('#pipe .k').find(node => node.dataset.id === String(leadId));
  return cardEl ? $('select', cardEl) : null;
}

function startStatusChange(lead, to, onCancel, fromBoard) {
  if (to === lead.status) {
    if (onCancel) onCancel();
    return;
  }
  if (to === 'ready' && lead.missing) {
    toast(`${lead.name} is not ready: ${lead.missing}`);
    if (onCancel) onCancel();
    return;
  }
  const returnFocus = fromBoard ? () => cardStatusSelect(lead.lead_id) : null;
  if (to === 'replied') {
    openReplyDialog({
      title: 'Log a reply',
      submitLabel: 'Save reply',
      onCancel,
      returnFocus,
      onSave: detail => applyStatusChange(lead, detail && detail.type === 'meeting' ? 'meeting' : 'replied', detail)
    });
  } else if (to === 'meeting') {
    openMeetingDialog(lead, onCancel, returnFocus);
  } else if (to === 'snoozed') {
    openSnoozeDialog(lead, onCancel, returnFocus);
  } else if (to === 'closed') {
    openClosedDialog(lead, onCancel, returnFocus);
  } else {
    applyStatusChange(lead, to, { type: 'none' });
  }
}

function fixtureRemoveLeadFromToday(leadId) {
  if (!S.today) return;
  for (const key of ['replies', 'followups', 'first_messages']) {
    S.today[key] = (S.today[key] || []).filter(l => l.lead_id !== leadId);
  }
}

function fixtureApplyLeadStatus(lead, to, detail) {
  const personId = lead.person_id;
  fixtureRemoveLeadFromToday(lead.lead_id);
  if (S.board && S.board.cards) {
    const card = S.board.cards.find(c => c.lead_id === lead.lead_id);
    if (card) card.status = to;
  }
  let newState = null;
  if (detail && detail.type === 'reply' && detail.kind === 'opt_out') newState = 'do_not_contact';
  else if (to === 'meeting' || to === 'replied' || to === 'waiting' || to === 'snoozed' || to === 'closed' || to === 'not_ready' || to === 'ready') newState = to;
  if (newState && personId !== null && personId !== undefined) {
    if (S.contacts && S.contacts.people) {
      const row = S.contacts.people.find(p => p.person_id === personId);
      if (row) row.state = newState;
    }
    const applyToContact = (c) => {
      if (!c || c.person_id !== personId) return;
      c.state = newState;
      if (newState === 'do_not_contact') c.opted_out_on = todayStr();
      for (const l of c.leads || []) {
        if (l.lead_id === lead.lead_id) l.status = newState === 'do_not_contact' ? 'closed' : to;
      }
    };
    applyToContact(S.contactCache[personId]);
    applyToContact(S.contact);
  }
}

async function applyStatusChange(lead, to, detail) {
  const undoable = !(detail && detail.type === 'reply' && detail.kind === 'opt_out');
  const label = statusLabel(to);
  lastChangedLead = lead.lead_id;
  if (S.fixtures) {
    if (undoable) pushUndo();
    fixtureApplyLeadStatus(lead, to, detail);
    afterFixtureMutation();
    if (undoable) toast(`${lead.name} moved to ${label}.`, [], undoLast);
    else toast(`${lead.name} moved to ${label}. They will not be contacted again.`);
    return true;
  }
  try {
    await api('POST', `/api/leads/${lead.lead_id}/status`, { to, detail });
    await refreshAfterChange();
    if (undoable) toast(`${lead.name} moved to ${label}.`, [], undoLast);
    else toast(`${lead.name} moved to ${label}. They will not be contacted again.`);
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

function renderBets() {
  const container = $('#bets-list');
  clear(container);
  const opps = $('#opps');
  clear(opps);
  if (!S.bets) {
    container.append(el('p', { class: 'none' }, S.error ? 'Could not load bets.' : 'Loading…'));
    return;
  }
  const bets = S.bets.bets || [];
  if (!bets.length) container.append(el('p', { class: 'none' }, 'No bets yet. Start one from a suggestion or ask Claude to find a market.'));
  for (const bet of bets) container.append(betArticle(bet));
  renderOpportunities(S.bets.opportunities || []);
}

function budgetUsdString(bet) {
  const match = String(bet.evidence || '').match(/\$\s?([0-9]+(?:\.[0-9]{1,2})?)/);
  if (match) return match[1];
  if (bet.budget) {
    const minor = Math.round(bet.budget.approved_micro / 10000);
    const whole = Math.floor(minor / 100);
    const part = minor % 100;
    return part === 0 ? String(whole) : `${whole}.${String(part).padStart(2, '0')}`;
  }
  return null;
}

function betArticle(bet) {
  const article = el('article', { class: 'bet' });
  const left = el('div');
  left.append(el('h2', {}, bet.title));
  const countries = joinList(bet.countries || []);
  const description = `${bet.buyer || ''}${countries ? ` in ${countries}` : ''}.${bet.offer ? ` Offer: ${bet.offer}.` : ''}`.trim();
  left.append(el('p', { class: 'm' }, description));
  if (bet.evidence && bet.state !== 'suggested') left.append(el('p', { class: 'm reason' }, `Why: ${bet.evidence}`));
  if (bet.budget) {
    left.append(el('p', { class: 'm budget' },
      `Approved ${formatUsd(bet.budget.approved_micro)}, spent ${formatUsd(bet.budget.charged_micro)}, ` +
      `reserved ${formatUsd(bet.budget.reserved_micro)}, left ${formatUsd(bet.budget.left_micro)}.`
    ));
  }
  const actions = el('div', { class: 'actions' });
  if (bet.state === 'running') {
    actions.append(el('button', { type: 'button', class: 'btn s', onclick: () => stopBet(bet) }, 'Stop this bet'));
  } else if (bet.state === 'stopped') {
    actions.append(el('button', { type: 'button', class: 'btn s', onclick: () => startBet(bet) }, 'Start this bet'));
  }
  if (actions.childNodes.length) left.append(actions);

  const middle = el('div');
  middle.append(el('div', { class: 'nums' },
    el('div', {}, el('b', {}, String(bet.contacted)), el('span', {}, 'contacted')),
    el('div', {}, el('b', {}, String(bet.replied)), el('span', {}, 'replied')),
    el('div', {}, el('b', {}, String(bet.meetings)), el('span', {}, bet.meetings === 1 ? 'meeting' : 'meetings'))
  ));
  let verdict;
  if (bet.state === 'suggested') verdict = 'Suggested by Claude, waiting for you';
  else if (bet.verdict === 'enough_to_review') verdict = 'Enough to review';
  else verdict = bet.to_go > 0 ? `Too early to judge, ${bet.to_go} more to go` : 'Too early to judge';
  middle.append(el('p', { class: bet.verdict === 'enough_to_review' ? 'verd g' : 'verd' }, verdict));

  const right = el('div');
  if (bet.state === 'suggested') {
    right.append(el('h3', {}, 'Why Claude suggested it'));
    right.append(el('p', {}, bet.evidence || 'No reason recorded yet.'));
    right.append(el('div', { class: 'actions' },
      el('button', { type: 'button', class: 'btn p', onclick: () => startBet(bet) }, 'Start this bet')
    ));
  } else {
    right.append(el('h3', {}, 'What people said'));
    if (bet.said && bet.said.length) {
      const list = el('ul');
      for (const line of bet.said) list.append(el('li', {}, `“${line}”`));
      right.append(list);
    } else {
      right.append(el('p', { class: 'm' }, 'Nothing yet.'));
    }
  }
  article.append(left, middle, right);
  return article;
}

function renderOpportunities(opportunities) {
  const box = $('#opps');
  clear(box);
  box.append(el('h2', {}, 'Opportunities'));
  if (!opportunities.length) {
    box.append(el('p', {}, 'No opportunities saved yet.'));
    return;
  }
  box.append(el('p', {}, 'Found but not in a bet yet.'));
  const list = el('ul', { class: 'opps' });
  for (const item of opportunities) {
    list.append(el('li', {}, safeLink(item.url, item.text), el('small', {}, fmtShortDate(item.dated_on))));
  }
  box.append(list);
}

function startBet(bet) {
  const amount = budgetUsdString(bet) || '';
  openFormDialog({
    title: 'Approve a budget for this bet',
    submitLabel: 'Approve and start',
    closeLabel: 'Cancel',
    build: ({ body }) => {
      if (bet.evidence) body.append(el('p', {}, bet.evidence));
      const input = el('input', {
        id: 'sb-amount',
        name: 'budget_usd',
        placeholder: '3.00',
        inputmode: 'decimal',
        autocomplete: 'off',
        value: amount || null
      });
      body.append(el('label', { for: 'sb-amount' }, 'Budget in US dollars'), input);
      body.append(el('p', { class: 'field-note' }, 'Nothing is spent until research runs, and never more than this'));
    },
    onSubmit: async () => {
      const input = $('#fd #sb-amount');
      const value = input ? input.value.trim() : '';
      const cents = parseDollarToMinor(value);
      if (cents === null || cents <= 0) {
        toast(cents === null ? 'Enter a budget in US dollars, like 3 or 3.00.' : 'The budget must be more than 0.');
        if (input) input.focus();
        return false;
      }
      return performStartBet(bet, value);
    }
  });
}

async function performStartBet(bet, amount) {
  const cents = parseDollarToMinor(amount);
  if (cents === null || cents <= 0) {
    toast(cents === null ? 'Enter a budget in US dollars, like 3 or 3.00.' : 'The budget must be more than 0.');
    return false;
  }
  if (S.fixtures) {
    bet.state = 'running';
    const approved = cents * 10000;
    const charged = bet.budget ? bet.budget.charged_micro : 0;
    const reserved = bet.budget ? bet.budget.reserved_micro : 0;
    bet.budget = {
      campaign_id: bet.campaign_id,
      approved_micro: approved,
      charged_micro: charged,
      reserved_micro: reserved,
      left_micro: approved - charged - reserved
    };
    renderCurrentPage();
    toast(`Approved, up to ${formatUsd(approved)}. ${bet.title} is running.`);
    return true;
  }
  try {
    await api('POST', `/api/bets/${bet.campaign_id}/start`, { budget_usd: amount });
    await refreshAfterChange();
    toast(`Approved, up to ${formatUsd(cents * 10000)}. ${bet.title} is running.`);
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

async function stopBet(bet) {
  if (S.fixtures) {
    bet.state = 'stopped';
    renderCurrentPage();
    toast(`${bet.title} stopped.`);
    return;
  }
  try {
    await api('POST', `/api/bets/${bet.campaign_id}/stop`);
    await refreshAfterChange();
    toast(`${bet.title} stopped.`);
  } catch (e) {
    toast(e.message);
  }
}

function currentContactsView() {
  if (!S.fixtures) return S.contacts;
  const all = (S.contacts && S.contacts.people) || [];
  const q = S.contactsQuery.q.trim().toLowerCase();
  const filter = S.contactsQuery.filter;
  const filtered = all.filter(c => {
    let okFilter = true;
    if (filter === 'contacted') okFilter = Boolean(c.last_contact);
    else if (filter === 'never_contacted') okFilter = !c.last_contact;
    else if (filter === 'not_a_fit') okFilter = c.state === 'not_a_fit';
    else if (filter === 'do_not_contact') okFilter = c.state === 'do_not_contact';
    if (!okFilter) return false;
    if (!q) return true;
    const hay = [c.name, c.role, c.company, c.industry, c.city, c.country, ...(c.bets || [])].join(' ').toLowerCase();
    return hay.includes(q);
  });
  const perPage = 50;
  const pages = Math.max(1, Math.ceil(filtered.length / perPage));
  const page = Math.min(Math.max(1, S.contactsQuery.page), pages);
  S.contactsQuery.page = page;
  const people = filtered.slice((page - 1) * perPage, page * perPage);
  return { people, page, pages, matching: filtered.length, total: all.length };
}

function renderContacts() {
  const tbody = $('#ct');
  clear(tbody);
  const cn = $('#cn');
  const cp = $('#cp');
  if (!S.contacts) {
    tbody.append(el('tr', {}, el('td', { colspan: '6' }, S.error ? 'Could not load contacts.' : 'Loading contacts…')));
    cn.textContent = '';
    cp.hidden = true;
    return;
  }
  const view = currentContactsView();
  const rows = view.people || [];
  for (const c of rows) {
    const tr = el('tr', { class: 'go', tabindex: '0', 'data-person': String(c.person_id) });
    const personCell = el('td', {}, el('button', { type: 'button', class: 'nm' }, c.name), el('small', {}, c.role));
    if (c.suggest_delete) personCell.append(el('small', { class: 'warnb' }, 'Suggest deleting'));
    const companyCell = el('td', {}, c.company, el('small', {}, [c.city, c.country].filter(Boolean).join(', ')));
    const industryCell = el('td', {}, c.industry, el('small', {}, c.size));
    const betsList = c.bets || [];
    const foundFor = el('td', {}, betsList.length ? betsList[0] : 'Not in a bet yet');
    if (betsList.length > 1) {
      const earlier = betsList.length - 1;
      foundFor.append(el('small', {}, `and ${earlier} earlier ${earlier === 1 ? 'bet' : 'bets'}`));
    }
    const last = el('td', {}, c.last_contact ? fmtShortDate(c.last_contact) : 'Never');
    const chipClass = 'chip' + (c.state === 'replied' ? ' y' : c.state === 'do_not_contact' ? ' n' : c.state === 'not_ready' ? ' w' : '');
    const statusCell = el('td', {}, el('span', { class: chipClass }, contactLabel(c.state)));
    tr.append(personCell, companyCell, industryCell, foundFor, last, statusCell);
    tr.addEventListener('click', () => openContact(c.person_id));
    tr.addEventListener('keydown', e => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        openContact(c.person_id);
      }
    });
    tbody.append(tr);
  }
  if (view.matching > 0) cn.textContent = `${view.matching} of ${view.total} ${view.total === 1 ? 'person' : 'people'}`;
  else cn.textContent = 'Nobody matches. Clear the search, or ask Claude to find people like this.';
  if (view.pages > 1) {
    cp.hidden = false;
    $('#cpi').textContent = `Page ${view.page} of ${view.pages}`;
    $('#cpp').disabled = view.page <= 1;
    $('#cpn').disabled = view.page >= view.pages;
  } else {
    cp.hidden = true;
  }
}

async function fixtureContact(id) {
  const num = Number(id);
  if (S.contactCache[num]) return JSON.parse(JSON.stringify(S.contactCache[num]));
  try {
    const base = await fixtureJson('contact');
    if (base.person_id === num) {
      S.contactCache[num] = base;
      return JSON.parse(JSON.stringify(base));
    }
  } catch (e) {
    // Fall through to the row we already know about.
  }
  if (!S.contacts) S.contacts = await fixtureJson('contacts');
  const row = ((S.contacts && S.contacts.people) || []).find(p => p.person_id === num);
  if (!row) throw new Error('Contact not found.');
  const contact = Object.assign(JSON.parse(JSON.stringify(row)), {
    domain: null,
    fit: null,
    fit_reason: '',
    routes: [],
    signals: [],
    source_label: '',
    source_url: '',
    found_on: '',
    opted_out_on: null,
    warning: null,
    leads: [],
    history: []
  });
  S.contactCache[num] = contact;
  return JSON.parse(JSON.stringify(contact));
}

async function openContact(id) {
  const seq = (loadSeq.contact = (loadSeq.contact || 0) + 1);
  let contact;
  try {
    contact = S.fixtures ? await fixtureContact(id) : await api('GET', `/api/contacts/${id}`);
  } catch (e) {
    if (loadSeq.contact !== seq) return;
    toast(e.message);
    return;
  }
  if (loadSeq.contact !== seq) return;
  S.contact = contact;
  if (S.fixtures) S.contactCache[contact.person_id] = contact;
  renderContactPanel(contact);
  const dr = $('#dr');
  if (!dr.open) dr.showModal();
  if ($('#toast').classList.contains('on')) showToastOnTop();
}

function routeLine(route) {
  const box = el('div', { class: 'route-line' });
  box.append(el('div', {}, route.value));
  const result = route.result === 'unchecked' ? 'Not checked' : (RESULT_LABELS[route.result] || route.result);
  const date = route.checked_on ? ` ${fmtShortDate(route.checked_on)}` : '';
  box.append(el('small', {}, `${result}${date}`));
  if (route.consent_source) {
    box.append(el('small', {}, `Consent: ${route.consent_source}${route.consent_on ? ` on ${fmtShortDate(route.consent_on)}` : ''}`));
  }
  return box;
}

function latestCampaignId(contact) {
  const lead = (contact.leads || [])[0];
  return lead ? lead.campaign_id : null;
}

function renderContactPanel(c) {
  const dr = $('#dr');
  clear(dr);
  const wrap = el('div', { class: 'in' });
  wrap.append(el('button', { type: 'button', class: 'btn t x', id: 'dx', onclick: () => dr.close() }, 'Close'));
  wrap.append(el('h2', { id: 'drn' }, c.name));
  wrap.append(el('p', { class: 'sub' }, [c.role, c.company].filter(Boolean).join(', ')));

  const noContact = c.state === 'do_not_contact' || Boolean(c.opted_out_on);
  if (noContact) {
    const text = c.opted_out_on ? `Asked not to be contacted on ${fmtShortDate(c.opted_out_on)}` : 'Asked not to be contacted';
    wrap.append(el('p', { class: 'optout' }, el('span', { class: 'chip n' }, text)));
  } else {
    const actions = el('div', { class: 'do' });
    const hasMessage = (c.leads || []).some(l => l.has_message);
    actions.append(el('button', {
      type: 'button',
      class: 'btn p',
      id: 'd1',
      onclick: () => openMessageForContact(c, hasMessage)
    }, hasMessage ? 'Open the message' : 'Ask Claude to write a message'));
    actions.append(el('button', { type: 'button', class: 'btn', id: 'd2', onclick: () => contactUseInBet(c) }, 'Use in another bet'));
    actions.append(el('button', { type: 'button', class: 'btn', id: 'd3', onclick: () => openContactReplyDialog(c) }, 'Log a reply or call'));
    actions.append(el('button', { type: 'button', class: 'btn', id: 'd4', onclick: () => contactSnooze(c) }, 'Snooze'));
    actions.append(el('button', {
      type: 'button',
      class: 'btn',
      id: 'd5',
      onclick: () => askClaude({ action: 'refresh', personId: c.person_id, campaignId: latestCampaignId(c), name: c.name, label: 'Refresh details' })
    }, 'Refresh details'));
    wrap.append(actions);
  }

  if (c.warning) wrap.append(el('p', { class: 'warnb warning' }, c.warning));
  if (c.suggest_delete) wrap.append(el('p', { class: 'warnb suggest' }, 'Found over a year ago and never contacted. Consider deleting their data.'));

  const dl = el('dl', { class: 'facts' });
  const addFact = (label, value) => {
    dl.append(el('dt', {}, label), el('dd', {}, value));
  };
  addFact('Status', contactLabel(c.state));
  addFact('Our view', fitText(c.fit, c.fit_reason));
  addFact('Industry', [c.industry, c.size].filter(Boolean).join(', ') || 'Not recorded');
  addFact('Location', [c.city, c.country].filter(Boolean).join(', ') || 'Not recorded');
  const routes = c.routes || [];
  const emailRoutes = routes.filter(r => r.kind === 'email');
  if (emailRoutes.length) {
    const box = el('div');
    for (const route of emailRoutes) box.append(routeLine(route));
    addFact('Email', box);
  } else {
    addFact('Email', 'Not looked up');
  }
  const otherRoutes = routes.filter(r => r.kind !== 'email');
  if (otherRoutes.length) {
    const box = el('div');
    for (const route of otherRoutes) box.append(routeLine(route));
    addFact('Other routes', box);
  }
  const found = el('div');
  if (c.source_label) {
    if (typeof c.source_url === 'string' && c.source_url.startsWith('https://')) {
      found.append(safeLink(c.source_url, c.source_label));
    } else {
      found.append(el('span', {}, c.source_label));
    }
    if (c.found_on) found.append(document.createTextNode(`, ${fmtShortDate(c.found_on)}`));
  } else if (c.found_on) {
    found.append(fmtShortDate(c.found_on));
  } else {
    found.append('Not recorded');
  }
  addFact('Found on', found);
  wrap.append(dl);

  if (c.leads && c.leads.length) {
    wrap.append(el('h3', {}, 'Bets'));
    const list = el('ul', { class: 'st2' });
    for (const lead of c.leads) {
      list.append(el('li', {}, el('div', {},
        el('b', {}, lead.bet),
        el('span', {}, `${contactLabel(lead.status)}${lead.has_message ? ' · message drafted' : ''}`)
      )));
    }
    wrap.append(list);
  }

  if (c.signals && c.signals.length) {
    wrap.append(el('h3', {}, 'Signals'));
    const list = el('ul', { class: 'sig-list' });
    for (const signal of c.signals) {
      list.append(el('li', {},
        el('div', {}, signal.fact),
        safeLink(signal.url, signal.label),
        el('small', {}, `Dated ${fmtShortDate(signal.dated_on)}, ${signal.checked_on === todayStr() ? 'checked today' : `checked ${fmtShortDate(signal.checked_on)}`}`)
      ));
    }
    wrap.append(list);
  }

  wrap.append(el('h3', {}, 'Full history'));
  if (c.history && c.history.length) {
    const list = el('ul', { class: 'st2' });
    for (const item of c.history) {
      const inner = el('div', {}, el('b', {}, item.title));
      if (item.bet) inner.append(el('span', {}, item.bet));
      if (item.text) {
        if (item.kind === 'reply' || item.kind === 'opt_out') inner.append(el('q', {}, item.text));
        else inner.append(el('div', {}, item.text));
      }
      list.append(el('li', {}, el('time', {}, fmtShortDate(item.at)), inner));
    }
    wrap.append(list);
  } else {
    wrap.append(el('p', { class: 'none' }, 'No history yet.'));
  }

  if (!noContact) {
    const input = el('input', {
      name: 't',
      maxlength: '300',
      'aria-label': 'Ask Claude about this person',
      placeholder: 'Has anything changed at their company?'
    });
    const form = el('form', {}, input, el('button', { type: 'submit', class: 'btn' }, 'Ask'));
    form.addEventListener('submit', e => {
      e.preventDefault();
      const text = input.value.trim();
      if (!text) return;
      dr.close();
      askClaude({ action: 'custom', personId: c.person_id, campaignId: latestCampaignId(c), name: c.name, label: text, text });
    });
    wrap.append(el('h3', {}, `Ask Claude about ${firstName(c.name)}`), form);
  }

  wrap.append(el('h3', {}, 'Remove'));
  const remove = el('div', { class: 'do' });
  if (!noContact) remove.append(el('button', { type: 'button', class: 'btn warnb', id: 'd6', onclick: () => confirmOptOut(c) }, 'Do not contact again'));
  remove.append(el('button', { type: 'button', class: 'btn warnb', id: 'd7', onclick: () => confirmDelete(c) }, 'Delete their data'));
  wrap.append(remove);
  dr.append(wrap);
}

async function openMessageForContact(c, hasMessage) {
  const saved = (c.leads || []).find(l => l.has_message) || null;
  if (!hasMessage || !saved) {
    askClaude({ action: 'write', personId: c.person_id, campaignId: latestCampaignId(c), name: c.name, label: 'Write a message' });
    return;
  }
  const lead = todayLeadForPerson(c.person_id);
  if (lead) {
    const dr = $('#dr');
    if (dr.open) dr.close();
    S.externalLead = null;
    S.selected = lead.lead_id;
    if (S.page !== 'today') {
      await setPage('today');
      S.selected = lead.lead_id;
      renderToday();
    } else {
      renderToday();
    }
    return;
  }
  try {
    const fetched = S.fixtures
      ? todayEntries().map(e => e.lead).find(l => l.lead_id === saved.lead_id)
      : await api('GET', `/api/leads/${saved.lead_id}`);
    if (!fetched) throw new Error('The saved message could not be opened.');
    const dr = $('#dr');
    if (dr.open) dr.close();
    S.externalLead = fetched;
    if (S.page !== 'today') await setPage('today');
    else renderToday();
  } catch (e) {
    toast(e.message);
  }
}

function openContactReplyDialog(c) {
  openReplyDialog({
    title: 'Log a reply',
    submitLabel: 'Save reply',
    showBounce: true,
    onBounce: () => handleBounce(c),
    onSave: async detail => {
      const lead = (c.leads || [])[0];
      if (!lead) {
        toast('Add them to a bet first.');
        return false;
      }
      const to = detail && detail.type === 'meeting' ? 'meeting' : 'replied';
      return applyStatusChange({ lead_id: lead.lead_id, person_id: c.person_id, name: c.name, campaign_id: lead.campaign_id }, to, detail);
    }
  });
}

function contactSnooze(c) {
  const lead = (c.leads || [])[0];
  if (!lead) {
    toast('Add them to a bet before snoozing.');
    return;
  }
  openSnoozeDialog({ lead_id: lead.lead_id, person_id: c.person_id, name: c.name, campaign_id: lead.campaign_id });
}

function handleBounce(c) {
  const emails = (c.routes || []).filter(r => r.kind === 'email');
  if (!emails.length) {
    toast(`No email address is recorded for ${c.name}.`);
    return;
  }
  if (emails.length === 1) {
    markBounced(c, emails[0].value);
    return;
  }
  openFormDialog({
    title: 'Which email address bounced?',
    submitLabel: 'Email bounced',
    build: ({ body }) => {
      const select = el('select', { id: 'bn-email', name: 'email' }, emails.map(r => el('option', { value: r.value }, r.value)));
      body.append(el('label', { for: 'bn-email' }, 'Email address'), select);
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const select = fd.querySelector('#bn-email');
      markBounced(c, select.value);
      return true;
    }
  });
}

async function markBounced(c, email) {
  if (S.fixtures) {
    const cache = S.contactCache[c.person_id];
    if (cache) {
      const route = (cache.routes || []).find(r => r.kind === 'email' && r.value === email);
      if (route) {
        route.result = 'invalid';
        route.checked_on = todayStr();
      }
      S.contact = cache;
    }
    afterFixtureMutation();
    toast(`${email} marked as bounced. They will not be contacted at that address.`);
    return;
  }
  try {
    await api('POST', `/api/contacts/${c.person_id}/bounce`, { email });
    await refreshAfterChange();
    toast(`${email} marked as bounced. They will not be contacted at that address.`);
  } catch (e) {
    toast(e.message);
  }
}

async function contactUseInBet(c) {
  let data = S.bets;
  if (!data) {
    try {
      data = S.fixtures ? await fixtureJson('bets') : await api('GET', '/api/bets');
      if (!S.bets) S.bets = data;
    } catch (e) {
      toast(e.message);
      return;
    }
  }
  const available = (data.bets || []).filter(b => !(c.bets || []).includes(b.title));
  if (!available.length) {
    toast(`Every bet already includes ${c.name}.`);
    return;
  }
  openFormDialog({
    title: `Use ${c.name} in a bet`,
    submitLabel: 'Add to bet',
    build: ({ body }) => {
      const select = el('select', { id: 'ub-bet', name: 'campaign_id' },
        available.map(b => el('option', { value: String(b.campaign_id) }, b.title)));
      body.append(el('label', { for: 'ub-bet' }, 'Bet'), select);
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const campaignId = Number(fd.querySelector('#ub-bet').value);
      const bet = available.find(b => b.campaign_id === campaignId);
      const title = bet ? bet.title : '';
      if (S.fixtures) {
        pushUndo();
        if (!c.bets) c.bets = [];
        c.bets.unshift(title);
        const row = ((S.contacts && S.contacts.people) || []).find(p => p.person_id === c.person_id);
        if (row) {
          row.bets = c.bets.slice();
          if (row.state === 'no_bet') row.state = 'not_ready';
        }
        const cache = S.contactCache[c.person_id];
        if (cache) {
          cache.bets = c.bets.slice();
          if (!cache.leads) cache.leads = [];
          cache.leads.unshift({ lead_id: Date.now(), campaign_id: campaignId, bet: title, status: 'not_ready', has_message: false });
          S.contact = cache;
        }
        afterFixtureMutation();
        toast(`${c.name} added to ${title}.`, [], undoLast);
        return true;
      }
      try {
        await api('POST', `/api/contacts/${c.person_id}/bet`, { campaign_id: campaignId });
        await refreshAfterChange();
        toast(`${c.name} added to ${title}.`, [], undoLast);
        return true;
      } catch (e) {
        toast(e.message);
        return false;
      }
    }
  });
}

function confirmOptOut(c) {
  openConfirmDialog({
    title: 'Stop contacting?',
    message: `${c.name} will not be contacted again. Confirm?`,
    confirmLabel: 'Yes, stop contact',
    onConfirm: () => doOptOut(c)
  });
}

async function doOptOut(c) {
  if (S.fixtures) {
    const row = ((S.contacts && S.contacts.people) || []).find(p => p.person_id === c.person_id);
    if (row) row.state = 'do_not_contact';
    const cache = S.contactCache[c.person_id];
    if (cache) {
      cache.state = 'do_not_contact';
      cache.opted_out_on = todayStr();
      for (const lead of cache.leads || []) lead.status = 'closed';
      S.contact = cache;
    }
    if (S.board && S.board.cards) {
      for (const card of S.board.cards) if (card.person_id === c.person_id) card.status = 'closed';
    }
    if (S.today) {
      for (const key of ['replies', 'followups', 'first_messages']) {
        S.today[key] = (S.today[key] || []).filter(l => l.person_id !== c.person_id);
      }
    }
    afterFixtureMutation();
    toast(`${c.name} will not be contacted again.`);
    return;
  }
  try {
    await api('POST', `/api/contacts/${c.person_id}/optout`);
    await refreshAfterChange();
    toast(`${c.name} will not be contacted again.`);
  } catch (e) {
    toast(e.message);
  }
}

function confirmDelete(c) {
  openConfirmDialog({
    title: 'Delete their data?',
    message: `Delete everything about ${c.name}?`,
    confirmLabel: 'Yes, delete',
    onConfirm: () => doDelete(c)
  });
}

async function doDelete(c) {
  if (S.fixtures) {
    if (S.contacts && S.contacts.people) S.contacts.people = S.contacts.people.filter(p => p.person_id !== c.person_id);
    delete S.contactCache[c.person_id];
    if (S.contact && S.contact.person_id === c.person_id) S.contact = null;
    if (S.today) {
      for (const key of ['replies', 'followups', 'first_messages']) {
        S.today[key] = (S.today[key] || []).filter(l => l.person_id !== c.person_id);
      }
    }
    if (S.board) S.board.cards = S.board.cards.filter(card => card.person_id !== c.person_id);
    const dr = $('#dr');
    if (dr.open) dr.close();
    renderHeader();
    renderCurrentPage();
    toast(`${c.name} deleted.`);
    return;
  }
  try {
    const report = await api('DELETE', `/api/contacts/${c.person_id}`);
    const dr = $('#dr');
    if (dr.open) dr.close();
    S.contact = null;
    await refreshAfterChange();
    toast(`${c.name} deleted. ${(report && report.note) || ''}`.trim());
  } catch (e) {
    toast(e.message);
  }
}

async function askClaude({ action, personId = null, campaignId = null, name = '', label = '', text = '' }) {
  const payload = { action, person_id: personId, campaign_id: campaignId, text: text || '' };
  const wasAway = Boolean(S.state && S.state.agent === 'away');
  if (S.fixtures) {
    if (!wasAway && S.state) {
      S.state.agent = 'working';
      renderHeader();
    }
    if (wasAway) toast(`Claude is not connected. ${label} is saved and will wait for ${name}.`);
    else toast(`Sent to Claude: ${label}, for ${name}`);
    return;
  }
  try {
    await api('POST', '/api/requests', payload);
    if (!wasAway && S.state) {
      S.state.agent = 'working';
      renderHeader();
    }
    if (wasAway) toast(`Claude is not connected. ${label} is saved and will wait for ${name}.`);
    else toast(`Sent to Claude: ${label}, for ${name}`);
  } catch (e) {
    toast(e.message);
  }
}

async function syncMessageIfNeeded(lead) {
  if (!lead.message) return;
  const bodyEl = $('#today .det .body');
  if (bodyEl && bodyEl._saving) await bodyEl._saving;
  if (!bodyEl || !lead.message) return;
  const text = messageText(bodyEl);
  if (text === lead.message.body) return;
  if (S.fixtures) {
    lead.message.body = text;
    return;
  }
  await api('POST', `/api/leads/${lead.lead_id}/message`, { body: text });
  lead.message.body = text;
}

async function copyMessage(lead) {
  const reason = messageBlockReason(lead);
  if (reason) {
    toast(reason);
    return;
  }
  let text = lead.message ? lead.message.body : '';
  const bodyEl = $('#today .det .body');
  if (bodyEl) text = messageText(bodyEl);
  const footer = lead.message && lead.message.footer ? lead.message.footer : [];
  if (footer.length) text = text + (text ? '\n\n' : '') + footer.join('\n');
  try {
    await navigator.clipboard.writeText(text);
    toast('Message copied. Press S once you have sent it');
  } catch (e) {
    toast('Could not copy. Select the text and copy it by hand');
  }
}

async function markSent(lead) {
  const reason = messageBlockReason(lead);
  if (reason) {
    toast(reason);
    return;
  }
  try {
    await syncMessageIfNeeded(lead);
  } catch (e) {
    toast(e.message);
    return;
  }
  const kind = lead.message ? lead.message.kind : 'first';
  const days = kind === 'followup' ? 5 : 4;
  const text = `${lead.name} marked as sent. Next check in ${days} working days`;
  lastChangedLead = lead.lead_id;
  if (S.fixtures) {
    pushUndo();
    fixtureRemoveLeadFromToday(lead.lead_id);
    if (S.board && S.board.cards) {
      const card = S.board.cards.find(c => c.lead_id === lead.lead_id);
      if (card) {
        card.status = 'waiting';
        card.next_step = `Follow-up due in ${days} working days`;
        card.stale = false;
      }
    }
    if (S.contacts && S.contacts.people) {
      const row = S.contacts.people.find(p => p.person_id === lead.person_id);
      if (row) {
        row.state = 'waiting';
        row.last_contact = todayStr();
      }
    }
    const cache = S.contactCache[lead.person_id];
    if (cache) {
      cache.state = 'waiting';
      cache.last_contact = todayStr();
      for (const l of cache.leads || []) if (l.lead_id === lead.lead_id) { l.status = 'waiting'; l.has_message = false; }
      if (S.contact && S.contact.person_id === lead.person_id) S.contact = cache;
    }
    afterFixtureMutation();
    toast(text, [], undoLast);
    return;
  }
  try {
    await api('POST', `/api/leads/${lead.lead_id}/sent`);
    await refreshAfterChange();
    toast(text, [], undoLast);
  } catch (e) {
    toast(e.message);
  }
}

async function skipLead(lead) {
  const text = `${lead.name} skipped until tomorrow.`;
  lastChangedLead = lead.lead_id;
  if (S.fixtures) {
    pushUndo();
    fixtureRemoveLeadFromToday(lead.lead_id);
    afterFixtureMutation();
    toast(text, [], undoLast);
    return;
  }
  try {
    await api('POST', `/api/leads/${lead.lead_id}/skip`);
    await refreshAfterChange();
    toast(text, [], undoLast);
  } catch (e) {
    toast(e.message);
  }
}

async function undoLast() {
  if (S.fixtures) {
    lastChangedLead = null;
    if (!restoreUndo()) {
      toast('Nothing to undo.');
      return;
    }
    toast('Undone.');
    return;
  }
  try {
    const target = lastChangedLead;
    lastChangedLead = null;
    const result = await api('POST', '/api/undo');
    await refreshAfterChange();
    if (target && S.page === 'today' && todayLeadById(target)) {
      S.selected = target;
      renderToday();
    }
    toast(typeof result === 'string' && result ? result : 'Undone.');
  } catch (e) {
    toast((e && e.message) || 'Could not undo.');
  }
}

function showToastOnTop() {
  const box = $('#toast');
  if (!box || typeof box.showPopover !== 'function') return;
  try {
    if (box.matches(':popover-open')) box.hidePopover();
    box.showPopover();
  } catch (e) {
    // The toast still works as a fixed element.
  }
}

function toast(text, buttons, undo) {
  const box = $('#toast');
  clear(box);
  if (S.toastTimer) {
    clearTimeout(S.toastTimer);
    S.toastTimer = null;
  }
  box.append(el('span', {}, text));
  const list = buttons || [];
  for (const item of list) {
    box.append(el('button', {
      type: 'button',
      onclick: () => {
        box.classList.remove('on');
        if (item.run) item.run();
      }
    }, item.label));
  }
  if (undo) {
    box.append(el('button', {
      type: 'button',
      onclick: () => {
        box.classList.remove('on');
        undo();
      }
    }, 'Undo'));
  }
  showToastOnTop();
  box.classList.add('on');
  if (!list.length) {
    S.toastTimer = setTimeout(() => {
      box.classList.remove('on');
      S.toastTimer = null;
    }, 6000);
  }
}

function openFormDialog(options) {
  const fd = $('#fd');
  const opener = document.activeElement;
  clear(fd);
  const form = el('form', {});
  const closeBtn = el('button', { type: 'button', class: 'btn t x', id: 'fdx' }, options.closeLabel || 'Close');
  const title = el('h2', { id: 'fdn' }, options.title || '');
  const body = el('div');
  const actions = el('div', { class: 'form-actions' });
  const submitBtn = el('button', { type: 'submit', class: 'btn p' }, options.submitLabel || 'Save');
  actions.append(submitBtn);
  for (const extra of options.extraButtons || []) actions.append(extra);
  if (options.build) options.build({ body, actions, submitBtn });
  form.append(closeBtn, title, body, actions);
  let restored = false;
  const restoreFocus = () => {
    if (restored) return;
    restored = true;
    let target = null;
    if (typeof options.returnFocus === 'function') {
      try {
        target = options.returnFocus();
      } catch (e) {
        target = null;
      }
    }
    if ((!target || !target.isConnected) && opener && opener.isConnected) target = opener;
    if ((!target || !target.isConnected) && $('#dr').open) target = $('#dr #dx');
    if (target && target.isConnected && typeof target.focus === 'function') target.focus();
  };
  const closeDialog = cancelled => {
    if (fd.open) fd.close();
    if (cancelled && options.onCancel) options.onCancel();
    restoreFocus();
  };
  closeBtn.addEventListener('click', () => closeDialog(true));
  fd.onclick = e => {
    if (e.target === fd) closeDialog(true);
  };
  fd.oncancel = () => {
    if (options.onCancel) options.onCancel();
  };
  fd.onclose = () => {
    restoreFocus();
  };
  form.addEventListener('submit', async e => {
    e.preventDefault();
    if (submitBtn.disabled) return;
    submitBtn.disabled = true;
    try {
      const result = await options.onSubmit({ body, actions, submitBtn });
      if (result !== false && fd.open) {
        fd.close();
        restoreFocus();
      }
    } catch (err) {
      toast(err && err.message ? err.message : String(err));
    } finally {
      submitBtn.disabled = false;
    }
  });
  fd.append(form);
  if (!fd.open) fd.showModal();
  if ($('#toast').classList.contains('on')) showToastOnTop();
  if (options.initialFocus === 'close') {
    closeBtn.focus();
  } else {
    const first = fd.querySelector('input,select,textarea');
    if (first) first.focus();
  }
}

function openConfirmDialog(options) {
  openFormDialog({
    title: options.title,
    submitLabel: options.confirmLabel,
    closeLabel: 'Cancel',
    initialFocus: 'close',
    build: ({ body }) => {
      body.append(el('p', {}, options.message));
    },
    onSubmit: async () => {
      await options.onConfirm();
      return true;
    }
  });
}

function openReplyDialog(options) {
  const extra = options.showBounce ? [
    el('button', {
      type: 'button',
      class: 'btn',
      id: 'fd-bounce',
      onclick: () => {
        const fd = $('#fd');
        if (fd.open) fd.close();
        if (options.onBounce) options.onBounce();
      }
    }, 'Email bounced')
  ] : [];
  openFormDialog({
    title: options.title || 'Log a reply',
    submitLabel: options.submitLabel || 'Save reply',
    onCancel: options.onCancel,
    returnFocus: options.returnFocus,
    extraButtons: extra,
    build: ({ body }) => {
      const kind = el('select', { id: 'rf-kind', name: 'kind' }, [
        ['interested', 'Interested'],
        ['question', 'Asked a question'],
        ['not_now', 'Not now'],
        ['not_interested', 'Not interested'],
        ['out_of_office', 'Out of office'],
        ['opt_out', 'Asked not to be contacted'],
        ['meeting', 'Booked a call']
      ].map(pair => el('option', { value: pair[0] }, pair[1])));
      const text = el('textarea', { id: 'rf-text', name: 'text', placeholder: 'What they wrote or said' });
      const textField = el('div', {},
        el('label', { for: 'rf-text' }, 'What they said'),
        text
      );
      const until = el('input', { id: 'rf-until', name: 'until', type: 'date' });
      const untilLabel = el('label', { for: 'rf-until' }, 'Follow up on (optional)');
      const note = el('p', { class: 'field-note' }, 'A date makes Not now or Out of office snooze until then.');
      const syncKind = () => {
        const booked = kind.value === 'meeting';
        textField.hidden = booked;
        note.hidden = booked;
        untilLabel.textContent = booked ? 'Call date (optional)' : 'Follow up on (optional)';
      };
      kind.addEventListener('change', syncKind);
      syncKind();
      body.append(
        el('label', { for: 'rf-kind' }, 'They replied'),
        kind,
        textField,
        untilLabel,
        until,
        note
      );
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const kind = fd.querySelector('#rf-kind').value;
      const untilValue = fd.querySelector('#rf-until').value || null;
      if (kind === 'meeting') {
        const ok = await options.onSave({ type: 'meeting', on: untilValue });
        return ok !== false;
      }
      const text = fd.querySelector('#rf-text').value.trim();
      const ok = await options.onSave({ type: 'reply', kind, text, until: untilValue });
      return ok !== false;
    }
  });
}

function openMeetingDialog(lead, onCancel, returnFocus) {
  openFormDialog({
    title: 'Meeting: pick a date',
    submitLabel: 'Save meeting',
    onCancel,
    returnFocus,
    build: ({ body }) => {
      const input = el('input', { id: 'mt-on', name: 'on', type: 'date' });
      body.append(el('label', { for: 'mt-on' }, 'Date (optional)'), input);
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const value = fd.querySelector('#mt-on').value || null;
      return applyStatusChange(lead, 'meeting', { type: 'meeting', on: value });
    }
  });
}

function openSnoozeDialog(lead, onCancel, returnFocus) {
  openFormDialog({
    title: 'Snooze: until when?',
    submitLabel: 'Snooze',
    onCancel,
    returnFocus,
    build: ({ body }) => {
      const select = el('select', { id: 'sn-until', name: 'until' }, [
        ['week', '1 week'],
        ['month', '1 month'],
        ['reply', 'Until they reply']
      ].map(pair => el('option', { value: pair[0] }, pair[1])));
      body.append(el('label', { for: 'sn-until' }, 'Until when?'), select);
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const choice = fd.querySelector('#sn-until').value;
      let until = null;
      if (choice === 'week') until = addDaysStr(todayStr(), 7);
      else if (choice === 'month') until = addMonthsStr(todayStr(), 1);
      return applyStatusChange(lead, 'snoozed', { type: 'snooze', until });
    }
  });
}

function openClosedDialog(lead, onCancel, returnFocus) {
  let outcomeSelect;
  let wonBox;
  let lostBox;
  let amountInput;
  let currencyInput;
  let reasonInput;
  openFormDialog({
    title: 'Close this lead',
    submitLabel: 'Save outcome',
    onCancel,
    returnFocus,
    build: ({ body }) => {
      outcomeSelect = el('select', { id: 'cl-out' }, [
        ['won', 'Won'],
        ['lost', 'Lost'],
        ['no_response', 'No response']
      ].map(pair => el('option', { value: pair[0] }, pair[1])));
      amountInput = el('input', { id: 'cl-amount', name: 'amount', placeholder: '1200.00', inputmode: 'decimal', autocomplete: 'off' });
      currencyInput = el('input', { id: 'cl-currency', name: 'currency', value: 'USD', maxlength: '3', autocomplete: 'off' });
      wonBox = el('div', {},
        el('label', { for: 'cl-amount' }, 'Deal value'),
        amountInput,
        el('label', { for: 'cl-currency' }, 'Currency'),
        currencyInput
      );
      reasonInput = el('input', { id: 'cl-reason', name: 'reason', placeholder: 'Why it was lost' });
      lostBox = el('div', {},
        el('label', { for: 'cl-reason' }, 'Why lost'),
        reasonInput
      );
      body.append(el('label', { for: 'cl-out' }, 'Outcome'), outcomeSelect, wonBox, lostBox);
      const sync = () => {
        const value = outcomeSelect.value;
        wonBox.hidden = value !== 'won';
        lostBox.hidden = value !== 'lost';
      };
      outcomeSelect.addEventListener('change', sync);
      sync();
    },
    onSubmit: async () => {
      const outcome = outcomeSelect.value;
      if (outcome === 'won') {
        const currency = currencyInput.value.trim().toUpperCase();
        if (!/^[A-Z]{3}$/.test(currency)) {
          toast('Enter a three-letter currency code, such as USD.');
          currencyInput.focus();
          return false;
        }
        const decimals = currencyDecimals(currency);
        const minor = parseAmountToMinor(amountInput.value, currency);
        if (minor === null) {
          toast(decimals === 0
            ? `Enter a deal value in ${currency} with no decimal places, like 500.`
            : `Enter a deal value in ${currency} with up to ${decimals} decimal places.`);
          amountInput.focus();
          return false;
        }
        return applyStatusChange(lead, 'closed', { type: 'won', minor, currency });
      }
      if (outcome === 'lost') {
        const reason = reasonInput.value.trim();
        if (!reason) {
          toast('Say why it was lost.');
          reasonInput.focus();
          return false;
        }
        return applyStatusChange(lead, 'closed', { type: 'lost', reason });
      }
      return applyStatusChange(lead, 'closed', { type: 'no_response' });
    }
  });
}

const loadSeq = { today: 0, pipe: 0, bets: 0, people: 0, contact: 0 };

function invalidateLoad(page) {
  loadSeq[page] = (loadSeq[page] || 0) + 1;
}

function invalidateAllLoads() {
  for (const key of Object.keys(loadSeq)) loadSeq[key] += 1;
}

async function fetchPageData(page) {
  const seq = (loadSeq[page] = (loadSeq[page] || 0) + 1);
  const isCurrent = () => loadSeq[page] === seq;
  const apply = data => {
    if (!isCurrent()) return false;
    if (page === 'today') S.today = data;
    else if (page === 'pipe') S.board = data;
    else if (page === 'bets') S.bets = data;
    else if (page === 'people') S.contacts = data;
    return true;
  };
  try {
    if (page === 'today') {
      if (S.fixtures) {
        if (!S.today) return apply(await fixtureJson('today'));
        return isCurrent();
      }
      return apply(await api('GET', '/api/today'));
    }
    if (page === 'pipe') {
      if (S.fixtures) {
        if (!S.board) return apply(await fixtureJson('board'));
        return isCurrent();
      }
      return apply(await api('GET', '/api/board'));
    }
    if (page === 'bets') {
      if (S.fixtures) {
        if (!S.bets) return apply(await fixtureJson('bets'));
        return isCurrent();
      }
      return apply(await api('GET', '/api/bets'));
    }
    if (page === 'people') {
      if (S.fixtures) {
        if (!S.contacts) return apply(await fixtureJson('contacts'));
        return isCurrent();
      }
      const params = new URLSearchParams();
      params.set('q', S.contactsQuery.q);
      params.set('filter', S.contactsQuery.filter);
      params.set('page', String(S.contactsQuery.page));
      return apply(await api('GET', `/api/contacts?${params.toString()}`));
    }
    return true;
  } catch (e) {
    if (!isCurrent()) return false;
    throw e;
  }
}

async function reloadOpenContact() {
  if (!$('#dr').open || !S.contact) return;
  const personId = S.contact.person_id;
  const seq = (loadSeq.contact = (loadSeq.contact || 0) + 1);
  try {
    const contact = await api('GET', `/api/contacts/${personId}`);
    if (loadSeq.contact !== seq) return;
    if ($('#dr').open && S.contact && S.contact.person_id === personId) {
      S.contact = contact;
      renderContactPanel(contact);
    }
  } catch (e) {
    // Leave the open panel as it was.
  }
}

function renderCurrentPage() {
  for (const view of $$('.view')) view.classList.toggle('on', view.id === S.page);
  for (const btn of $$('.top nav button')) {
    if (btn.dataset.v === S.page) btn.setAttribute('aria-current', 'true');
    else btn.removeAttribute('aria-current');
  }
  if (S.page === 'today') renderToday();
  else if (S.page === 'pipe') renderBoard();
  else if (S.page === 'bets') renderBets();
  else if (S.page === 'people') renderContacts();
  renderHeader();
}

async function refreshAfterChange() {
  if (S.fixtures) {
    afterFixtureMutation();
    return;
  }
  try {
    S.state = await api('GET', '/api/state');
    processRequestResults(S.state && S.state.requests);
  } catch (e) {
    // Keep the last known header state.
  }
  try {
    const fresh = await fetchPageData(S.page);
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  renderNotice();
  renderCurrentPage();
  await reloadOpenContact();
}

async function setPage(page) {
  const btn = $$('.top nav button').find(b => b.dataset.v === page);
  if (btn && btn.hidden) return;
  if (S.page === page) {
    renderCurrentPage();
    return;
  }
  if (page !== 'today') S.externalLead = null;
  S.page = page;
  renderCurrentPage();
  try {
    const fresh = await fetchPageData(page);
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  renderNotice();
  renderCurrentPage();
}

async function reloadContacts() {
  if (S.fixtures) {
    renderContacts();
    return;
  }
  try {
    const fresh = await fetchPageData('people');
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  renderNotice();
  renderContacts();
}

async function exportExcel() {
  const btn = $('#export');
  if (S.fixtures) {
    btn.textContent = 'Excel file ready';
    toast('Excel file ready');
    return;
  }
  const original = 'Export to Excel';
  try {
    const res = await fetch('/api/export.xlsx', { credentials: 'omit', headers: authHeaders() });
    noteSignedOut(res);
    if (!res.ok) {
      let message = `Export failed (${res.status})`;
      try {
        const payload = await res.json();
        if (payload && payload.error && payload.error.message) message = payload.error.message;
      } catch (e) {
        // Keep the status message.
      }
      throw new Error(message);
    }
    const blob = await res.blob();
    const url = URL.createObjectURL(blob);
    const link = el('a', { href: url, download: 'pipeline-export.xlsx' });
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    btn.textContent = 'Excel file ready';
    toast('Excel file ready');
  } catch (e) {
    btn.textContent = original;
    toast(e.message || 'Could not export.');
  }
}

async function switchProfile(id) {
  if (!S.state) return;
  invalidateAllLoads();
  const dr = $('#dr');
  if (dr.open) dr.close();
  const fd = $('#fd');
  if (fd.open) fd.close();
  $('#toast').classList.remove('on');
  S.contactsQuery = { q: '', filter: 'all', page: 1 };
  const search = $('#cs');
  if (search) search.value = '';
  for (const btn of $$('#cf button')) btn.setAttribute('aria-pressed', btn.dataset.filter === 'all' ? 'true' : 'false');
  S.selected = null;
  S.selectedIndex = 0;
  S.externalLead = null;
  S.today = null;
  S.board = null;
  S.bets = null;
  S.contacts = null;
  S.contact = null;
  S.contactCache = {};
  S.undoStack = [];
  S.error = null;
  if (S.fixtures) {
    const chosen = (S.state.profiles || []).find(p => p.id === id);
    if (chosen) {
      S.state.profile = chosen;
      for (const p of S.state.profiles) p.is_current = p.id === id;
    }
    const kind = S.state.profile ? S.state.profile.kind : 'agency';
    if ((S.page === 'bets' || S.page === 'people') && kind !== 'agency') S.page = 'today';
    try {
      await fetchPageData(S.page);
    } catch (e) {
      S.error = e.message;
    }
    processRequestResults(S.state.requests);
    renderNotice();
    renderCurrentPage();
    return;
  }
  try {
    await api('POST', '/api/profile', { id });
    S.state = await api('GET', '/api/state');
    processRequestResults(S.state && S.state.requests);
    const kind = S.state.profile ? S.state.profile.kind : 'agency';
    if ((S.page === 'bets' || S.page === 'people') && kind !== 'agency') S.page = 'today';
    const fresh = await fetchPageData(S.page);
    if (fresh) S.error = null;
    renderNotice();
    renderCurrentPage();
  } catch (e) {
    S.error = e.message;
    renderNotice();
    toast(e.message);
  }
}

function isEditing() {
  const active = document.activeElement;
  if (active && (active.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName))) return true;
  const fd = $('#fd');
  if (fd && fd.open) return true;
  return S.editing;
}

let pollTimer = null;
let pollFailures = 0;
let pendingReload = false;
async function pollState() {
  if (S.fixtures || S.signedOut || S.pollBusy) return;
  S.pollBusy = true;
  try {
    let state;
    try {
      state = await api('GET', '/api/state');
    } catch (e) {
      pollFailures += 1;
      if (pollFailures >= 2) {
        S.disconnected = true;
        renderHeader();
        renderNotice();
      }
      return;
    }
    pollFailures = 0;
    const wasDisconnected = S.disconnected;
    S.disconnected = false;
    if (!S.state) {
      S.state = state;
      processRequestResults(S.state.requests);
      renderHeader();
      renderNotice();
      return;
    }
    const requestsBefore = JSON.stringify(S.state.requests || []);
    const requestsAfter = JSON.stringify(state.requests || []);
    const requestsChanged = requestsBefore !== requestsAfter;
    processRequestResults(state.requests);
    if (wasDisconnected) pendingReload = true;
    if (state.revision !== S.state.revision) pendingReload = true;
    S.state.agent = state.agent;
    S.state.week = state.week;
    S.state.requests = state.requests;
    if (pendingReload && !isEditing()) {
      S.state = state;
      pendingReload = false;
      try {
        const fresh = await fetchPageData(S.page);
        if (fresh) S.error = null;
      } catch (e) {
        S.error = e.message;
      }
      renderNotice();
      renderCurrentPage();
      await reloadOpenContact();
    } else {
      renderHeader();
      if (wasDisconnected) renderNotice();
      if (requestsChanged && S.page === 'today') updateRequestsBox();
    }
  } finally {
    S.pollBusy = false;
  }
}

async function loadAll() {
  S.loading = true;
  S.error = null;
  renderHeader();
  renderNotice();
  renderCurrentPage();
  try {
    if (S.fixtures) S.state = await fixtureJson('state');
    else S.state = await api('GET', '/api/state');
    if (!S.state || !S.state.profile) {
      S.loading = false;
      renderHeader();
      renderNotice();
      renderCurrentPage();
      return;
    }
    processRequestResults(S.state.requests);
    const fresh = await fetchPageData(S.page);
    S.loading = false;
    if (fresh) S.error = null;
    renderNotice();
    renderCurrentPage();
  } catch (e) {
    S.loading = false;
    S.error = e && e.message ? e.message : String(e);
    renderHeader();
    renderNotice();
    renderCurrentPage();
  }
}

function onKeyDown(e) {
  const dr = $('#dr');
  const fd = $('#fd');
  if ((dr && dr.open) || (fd && fd.open)) return;
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const target = e.target;
  if (target && (target.isContentEditable || /^(SELECT|INPUT|TEXTAREA)$/.test(target.tagName))) return;
  if (S.page !== 'today') return;
  const entries = todayEntries();
  if (!entries.length) return;
  const key = String(e.key || '').toLowerCase();
  if (key === 'j' || key === 'k') {
    const ids = entries.map(item => item.lead.lead_id);
    let index = ids.indexOf(S.selected);
    if (index < 0) index = 0;
    else index = Math.max(0, Math.min(ids.length - 1, index + (key === 'j' ? 1 : -1)));
    S.selected = ids[index];
    renderToday();
    e.preventDefault();
    return;
  }
  if (key === 'c') {
    e.preventDefault();
    const lead = todayLeadById(S.selected);
    if (lead) copyMessage(lead);
  } else if (key === 's') {
    e.preventDefault();
    const lead = todayLeadById(S.selected);
    if (lead) markSent(lead);
  } else if (key === 'h') {
    e.preventDefault();
    const lead = todayLeadById(S.selected);
    if (lead) openSnoozeDialog(lead);
  } else if (key === 'x') {
    e.preventDefault();
    const lead = todayLeadById(S.selected);
    if (lead) skipLead(lead);
  }
}

function init() {
  for (const btn of $$('.top nav button')) {
    btn.addEventListener('click', () => setPage(btn.dataset.v));
  }
  $('#prof').addEventListener('change', e => switchProfile(Number(e.target.value)));
  $('#export').addEventListener('click', exportExcel);

  const search = $('#cs');
  let searchTimer = null;
  search.addEventListener('input', () => {
    S.contactsQuery.q = search.value.trim();
    S.contactsQuery.page = 1;
    invalidateLoad('people');
    if (S.fixtures) {
      renderContacts();
      return;
    }
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => reloadContacts(), 150);
  });
  for (const btn of $$('#cf button')) {
    btn.addEventListener('click', () => {
      S.contactsQuery.filter = btn.dataset.filter;
      S.contactsQuery.page = 1;
      invalidateLoad('people');
      for (const other of $$('#cf button')) other.setAttribute('aria-pressed', other === btn ? 'true' : 'false');
      reloadContacts();
    });
  }
  $('#cpp').addEventListener('click', () => {
    if (S.contactsQuery.page > 1) {
      S.contactsQuery.page -= 1;
      invalidateLoad('people');
      reloadContacts();
    }
  });
  $('#cpn').addEventListener('click', () => {
    const view = currentContactsView();
    if (view && S.contactsQuery.page < view.pages) {
      S.contactsQuery.page += 1;
      invalidateLoad('people');
      reloadContacts();
    }
  });

  const dr = $('#dr');
  dr.addEventListener('click', e => {
    if (e.target === dr) dr.close();
  });

  window.addEventListener('keydown', onKeyDown);
  loadAll();
  pollTimer = setInterval(pollState, 2000);
}

signIn().then(init);
