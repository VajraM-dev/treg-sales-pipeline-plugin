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
const ACTIVE_STATUSES = ['ready', 'waiting', 'replied', 'meeting', 'snoozed'];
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
  no_bet: 'No campaign',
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
  state: null,
  today: null,
  board: null,
  bets: null,
  plan: undefined, // null when the profile has no plan
  contacts: null,
  contact: null,
  page: 'today',
  selected: null,
  selectedIndex: 0,
  externalLead: null,
  contactsQuery: { q: '', filter: 'all', page: 1 },
  loading: true,
  error: null,
  editing: false,
  pressing: false,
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
  const lead = shownLead();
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

async function copySubject(text) {
  if (!text.trim()) {
    toast('Write a subject first.');
    return;
  }
  try {
    await navigator.clipboard.writeText(text.trim());
    toast('Subject copied.');
  } catch (e) {
    toast('Could not copy the subject.');
  }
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

// Money in a plan always shows cents, so amounts line up and compare at a glance.
function planUsd(micro) {
  const text = formatUsd(micro);
  return text.includes('.') ? text : `${text}.00`;
}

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

// Returns the amount in cents, or null after saying what is wrong.
function budgetCents(value) {
  const cents = parseDollarToMinor(value);
  if (cents > 0) return cents;
  toast(cents === null ? 'Enter a budget in US dollars, like 3 or 3.00.' : 'The budget must be more than 0.');
  return null;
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

function planNotice() {
  if (S.signedOut || S.loading || S.disconnected || S.error || !S.plan) return '';
  if (S.plan.state === 'draft') return 'A plan is waiting for your approval';
  return S.plan.state === 'approved' && S.page === 'today' ? planLine(S.plan) : '';
}

function renderNotice() {
  const notice = $('#notice');
  const planText = planNotice();
  const planKey = planText && `${S.page === 'plan'} ${planText}`;
  // Drawing the same notice again would take the focus from its button and repeat it to screen readers.
  if (planKey && notice.dataset.plan === planKey) return;
  notice.dataset.plan = planKey;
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
  notice.hidden = !planText;
  notice.className = 'notice';
  if (!planText) return;
  if (S.plan.state === 'approved') {
    notice.append(el('button', { type: 'button', class: 'link', onclick: () => setPage('plan') }, planText));
    return;
  }
  notice.append(el('b', {}, planText));
  if (S.page !== 'plan') notice.append(el('button', { type: 'button', class: 'btn s', onclick: () => setPage('plan') }, 'See the plan'));
}

// The step being worked on, or the next one when Claude is between two steps.
function currentStep(plan) {
  return plan.steps.find(s => s.state === 'doing') || plan.steps.find(s => s.state === 'todo') || null;
}

function planLine(plan) {
  const step = currentStep(plan);
  const money = `${planUsd(plan.charged_micro)} of ${planUsd(plan.limit_micro)}`;
  if (!step) return `All ${plan.steps.length} steps of the plan are done. ${money}`;
  const title = step.title.charAt(0).toLowerCase() + step.title.slice(1);
  const where = `step ${step.number} of ${plan.steps.length}, ${title}. ${money}`;
  if (S.state && S.state.agent === 'away') return `Claude is not working right now. Ask it to continue the plan: ${where}`;
  return step.state === 'doing' ? `Claude is working: ${where}` : `Plan approved. Next is ${where}`;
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

function shownLead() {
  if (S.externalLead) return S.externalLead;
  const entries = todayEntries();
  const entry = entries.find(x => x.lead.lead_id === S.selected) || entries[0];
  return entry ? entry.lead : null;
}

function todayLeadForPerson(personId) {
  const entry = todayEntries().find(x => x.lead.person_id === personId && x.lead.message);
  return entry ? entry.lead : null;
}

function isLoadedLead(lead) {
  if (!lead) return false;
  if (S.externalLead === lead) return true;
  if (!S.today) return false;
  for (const key of ['replies', 'followups', 'first_messages']) {
    if ((S.today[key] || []).includes(lead)) return true;
  }
  return false;
}

function rememberLead(fresh, current) {
  if (!fresh || !fresh.lead_id) return current || null;
  const dest = current && current.lead_id === fresh.lead_id ? current : fresh;
  if (dest !== fresh) Object.assign(dest, fresh);
  if (S.externalLead && S.externalLead.lead_id === fresh.lead_id) S.externalLead = dest;
  if (S.today) {
    for (const key of ['replies', 'followups', 'first_messages']) {
      const list = S.today[key];
      if (!Array.isArray(list)) continue;
      for (let i = 0; i < list.length; i++) {
        if (list[i].lead_id === fresh.lead_id && list[i] !== dest) list[i] = dest;
      }
    }
  }
  return dest;
}

function viewNeedsRefresh(before, after) {
  if (!before || !after) return true;
  const pick = lead => [
    lead.status,
    lead.missing,
    lead.email,
    lead.message ? lead.message.kind : null,
    lead.message ? lead.message.subject : null,
    lead.message ? lead.message.fact_text : null,
    lead.message ? lead.message.footer : null,
    lead.checks || [],
    lead.rule_note || ''
  ];
  return JSON.stringify(pick(before)) !== JSON.stringify(pick(after));
}

function leaveExternalView() {
  if (!S.externalLead) return;
  S.externalLead = null;
  if (S.page === 'today') renderToday();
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
  const nobody = emptyToday();
  rail.append(el('h1', {}, entries.length ? (entries.length === 1 ? '1 person today' : `${entries.length} people today`) : nobody.rail));
  rail.append(el('p', {}, fmtLongDate(dateValue)));
  if (entries.length) rail.append(el('button', { type: 'button', class: 'btn s', onclick: () => exportExcel('today', 'pipeline-today.xlsx') }, 'Export today'));

  let group = '';
  for (const entry of entries) {
    if (entry.group !== group) {
      group = entry.group;
      const more = group === 'First message' && S.today.first_messages.length > S.today.suggested_today;
      rail.append(el('h2', {}, group, more && el('span', {}, `Suggested today: ${S.today.suggested_today}, from your weekly goal`)));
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
        // On a phone the message is below the list.
        const heading = $('#today .det h1');
        if (heading && heading.getBoundingClientRect().top > window.innerHeight * 0.6) heading.scrollIntoView({ block: 'start' });
      }
    }, el('b', {}, lead.name), el('span', {}, lead.company), el('span', {}, lead.line)));
  }

  if (S.externalLead) {
    const current = shownLead();
    if (current) renderTodayDetail(det, current, true);
    return;
  }

  if (!entries.length) {
    det.append(el('div', { class: 'clear' },
      el('h1', {}, nobody.title),
      el('p', {}, nobody.text),
      nobody.link && el('button', { type: 'button', class: 'btn', onclick: () => setPage('plan') }, 'See the plan')
    ));
    return;
  }

  const current = shownLead();
  if (current) renderTodayDetail(det, current);
}

function emptyToday() {
  const state = S.plan ? S.plan.state : S.plan === null && isAgency() ? 'none' : '';
  if (state === 'draft') {
    return { rail: 'Nobody yet', title: 'Your plan comes first', text: 'Claude looks for people after you approve the plan and its budget.', link: true };
  }
  if (state === 'approved') {
    return { rail: 'Nobody yet', title: 'Claude is looking for people', text: 'They appear here when they are ready for a first email. You read it, edit it and send it yourself.', link: true };
  }
  if (state === 'none') {
    return { rail: 'Nobody today', title: 'Nobody to write to', text: 'Tell Claude what you sell, to whom and where. It suggests a plan, and nothing is spent before you approve it.' };
  }
  return { rail: 'All done', title: 'You are done for today', text: 'To fill tomorrow’s list, ask Claude to find more people.' };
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
    const current = shownLead();
    if (!current) return;
    const old = current.status;
    startStatusChange(current, to, () => { statusSelect.value = old; });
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
  const ruleNote = msg && lead.rule_note;
  const blockReason = messageBlockReason(lead);
  const paper = el('div', {
    class: 'paper' + (checks.length || ruleNote || (msg && msg.footer && msg.footer.length) || blockReason ? ' has-foot' : '')
  });
  const leftLabel = lead.reply ? 'Your answer' : msg && msg.kind === 'followup' ? 'Your follow-up' : msg && msg.kind === 'answer' ? 'Your answer' : 'Your first message';
  paper.append(el('div', { class: 'to' }, el('span', {}, leftLabel), el('span', {}, 'Click the text to edit')));
  // A follow-up or an answer goes into the same conversation, so only the first message has a subject.
  const subject = msg && msg.kind === 'first' && !lead.reply
    ? el('input', { id: 'subject', type: 'text', maxlength: '150', placeholder: 'Write a subject', autocomplete: 'off' })
    : null;
  if (subject) {
    subject.value = msg.subject || '';
    paper.append(el('div', { class: 'subject' },
      el('label', { for: 'subject' }, 'Subject'),
      subject,
      el('button', { type: 'button', class: 'btn s', onclick: () => copySubject(subject.value) }, 'Copy subject')
    ));
  }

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
  if (!msg) {
    body.setAttribute('data-placeholder', 'Write a message, or ask Claude');
    body.setAttribute('placeholder', 'Write a message, or ask Claude');
  }
  if (msg) appendHighlighted(body, msg.body || '', msg.fact_text || '');
  if (subject) {
    subject.addEventListener('change', () => {
      const current = lead.message;
      if (!current || subject.value.trim() === (current.subject || '')) return;
      // "I sent it" waits for this, because a save after it would start another message.
      const before = body._saving || Promise.resolve();
      body._saving = before.then(async () => {
        try {
          const fresh = await api('POST', `/api/leads/${lead.lead_id}/message`, { body: messageText(body), subject: subject.value });
          if (!isLoadedLead(lead)) return null;
          toast('Subject saved.', [], undoLast);
          lastChangedLead = lead.lead_id;
          return rememberLead(fresh, lead);
        } catch (e) {
          toast(e.message);
          return null;
        }
      });
    });
  }
  body.addEventListener('focus', () => { S.editing = true; });
  body.addEventListener('blur', () => {
    S.editing = false;
    const text = messageText(body);
    const currentMsg = lead.message;
    if ((currentMsg && text === currentMsg.body) || (!currentMsg && text === '')) {
      schedulePendingReloadCheck();
      return;
    }
    const saving = (async () => {
      try {
        const fresh = await api('POST', `/api/leads/${lead.lead_id}/message`, { body: text });
        if (!isLoadedLead(lead)) return null;
        const needsRender = viewNeedsRefresh(lead, fresh);
        const updated = rememberLead(fresh, lead);
        lastChangedLead = lead.lead_id;
        if (needsRender && S.page === 'today' && shownLead() && shownLead().lead_id === updated.lead_id) renderToday();
        toast('Message saved.', [], undoLast);
        return updated;
      } catch (e) {
        toast(e.message);
        return null;
      } finally {
        schedulePendingReloadCheck();
      }
    })();
    body._saving = saving;
    schedulePendingReloadCheck();
  });
  paper.append(body);
  if (blockReason) {
    paper.append(el('div', { class: 'foot block-reason', id: 'message-block-reason' }, blockReason));
  } else if (msg && msg.footer && msg.footer.length) {
    const foot = el('div', { class: 'foot' });
    for (const line of msg.footer) foot.append(el('div', {}, line));
    paper.append(foot);
  }
  if (checks.length || ruleNote) {
    const list = el('ul', {});
    for (const check of checks) list.append(el('li', {}, check));
    paper.append(el('div', { class: 'foot check-foot' },
      checks.length > 0 && el('b', {}, 'Check before you send'),
      checks.length > 0 && list,
      ruleNote && el('p', { class: 'legal-note' }, `About this rule: ${ruleNote}`),
      el('p', { class: 'legal-note' }, 'Guidance, not legal advice.')
    ));
  }
  letter.append(paper);

  const ask = el('div', { class: 'ask' });
  const fixed = [
    ['shorten', 'Make it shorter'],
    ['another_angle', 'Try another angle'],
    ['find_more', 'Find more like this']
  ];
  const askShown = (payload) => {
    const current = shownLead();
    if (!current) return;
    askClaude({
      action: payload.action,
      personId: current.person_id,
      campaignId: current.campaign_id,
      name: current.name,
      label: payload.label,
      text: payload.text || ''
    });
  };
  for (const pair of fixed) {
    const action = pair[0];
    const label = pair[1];
    ask.append(el('button', {
      type: 'button',
      class: 'btn',
      onclick: () => askShown({ action, label })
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
    askShown({ action: 'custom', label: text, text });
  });
  ask.append(askForm);
  letter.append(ask);

  const requestsBox = personRequestsNode(lead);
  if (requestsBox) letter.append(requestsBox);

  const side = el('aside', { class: 'side' });
  const section = (title, ...kids) => {
    const box = el('section', {}, el('h2', {}, title), kids);
    side.append(box);
    return box;
  };
  const signals = lead.signals || [];
  let fact = null;
  if (signals.length) {
    fact = section('Why now');
    fact.className = 'fact';
    if (!lead.reason_now) {
      fact.append(el('p', {}, 'No recent signal'), el('h3', {}, signals.length === 1 ? 'Earlier signal' : 'Earlier signals'));
    }
    for (const item of signals) {
      const checked = item.checked_on === dateTodayForDisplay() ? 'checked today' : `checked ${fmtShortDate(item.checked_on)}`;
      fact.append(el('div', { class: 'sig' },
        el('p', {}, item.fact),
        safeLink(item.url, item.label),
        el('small', {}, `Dated ${fmtShortDate(item.dated_on)}, ${checked}`)
      ));
    }
  }
  if (lead.why_person) section('Why this person', el('p', {}, lead.why_person));
  if (lead.guess) section('Our guess, not confirmed', el('p', {}, lead.guess));

  const about = el('dl', { class: 'facts' });
  const addAbout = (label, value) => {
    if (value) about.append(el('dt', {}, label), el('dd', {}, value));
  };
  // The reason can already stand under "Why this person".
  addAbout('Fit', lead.fit && fitText(lead.fit, lead.fit_reason === lead.why_person ? '' : lead.fit_reason));
  addAbout('Industry', lead.industry);
  addAbout('Size', lead.size);
  addAbout('Location', [lead.city, lead.country].filter(Boolean).join(', '));
  addAbout('Website', lead.domain && safeLink(`https://${lead.domain}`, lead.domain));
  const route = (lead.routes || []).find(r => r.kind === 'email' && r.value === lead.email);
  addAbout('Email', route && routeResult(route));
  addAbout('Found on', foundOn(lead));
  if (about.childNodes.length || lead.warning) {
    section('About', lead.warning && el('p', { class: 'warnb' }, lead.warning), about);
  }

  if (lead.history && lead.history.length) {
    const history = el('ul', { class: 'tl' });
    for (const item of lead.history) {
      const text = item.title + (item.text ? `: ${item.text}` : '');
      history.append(el('li', {}, el('time', {}, fmtShortDate(item.at)), el('span', {}, text)));
    }
    section('History', history);
  }

  const acts = el('div', { class: 'acts' });
  const copyBtn = el('button', { type: 'button', class: 'btn p', id: 'bc' }, 'Copy message', el('kbd', {}, 'C'));
  const sentBtn = el('button', { type: 'button', class: 'btn', id: 'bs' }, 'I sent it', el('kbd', {}, 'S'));
  const snoozeBtn = el('button', { type: 'button', class: 'btn', id: 'bh' }, 'Snooze', el('kbd', {}, 'H'));
  const skipBtn = el('button', { type: 'button', class: 'btn t', id: 'bx' }, 'Skip today', el('kbd', {}, 'X'));
  copyBtn.addEventListener('click', () => {
    const current = shownLead();
    if (current) copyMessage(current);
  });
  sentBtn.addEventListener('click', () => {
    const current = shownLead();
    if (current) markSent(current);
  });
  if (blockReason) {
    copyBtn.setAttribute('aria-disabled', 'true');
    copyBtn.setAttribute('aria-describedby', 'message-block-reason');
    sentBtn.setAttribute('aria-disabled', 'true');
    sentBtn.setAttribute('aria-describedby', 'message-block-reason');
  }
  snoozeBtn.addEventListener('click', () => {
    const current = shownLead();
    if (current) openSnoozeDialog(current);
  });
  skipBtn.addEventListener('click', () => {
    const current = shownLead();
    if (current) skipLead(current);
  });
  acts.append(copyBtn, sentBtn, snoozeBtn, skipBtn, el('p', {}, 'J and K move between people'));

  det.append(head, letter, side, acts);

  const lit = (yes) => {
    if (yes) det.classList.add('lit');
    else det.classList.remove('lit');
  };
  if (fact) {
    fact.addEventListener('mouseenter', () => lit(true));
    fact.addEventListener('mouseleave', () => lit(false));
  }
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
let activeActions = 0;

function boardCard(card) {
  const days = Math.max(0, daysBetween(card.status_since, todayStr()));
  const article = el('article', {
    class: 'k' + (card.stale ? ' stale' : ''),
    draggable: 'true',
    'data-id': String(card.lead_id)
  });
  const name = el('button', { type: 'button', class: 'name' }, card.name);
  name.addEventListener('click', () => openContact(card.person_id));
  article.append(name);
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

async function applyStatusChange(lead, to, detail) {
  const undoable = !(detail && detail.type === 'reply' && detail.kind === 'opt_out');
  const wasExternal = Boolean(S.externalLead && S.externalLead.lead_id === lead.lead_id);
  lastChangedLead = lead.lead_id;
  activeActions += 1;
  try {
    const changed = await api('POST', `/api/leads/${lead.lead_id}/status`, { to, detail });
    const label = statusLabel((changed && changed.status) || to);
    await refreshAfterChange();
    if (wasExternal) leaveExternalView();
    if (undoable) toast(`${lead.name} moved to ${label}.`, [], undoLast);
    else toast(`${lead.name} moved to ${label}. They will not be contacted again.`);
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  } finally {
    activeActions -= 1;
  }
}

function fmtMoment(value) {
  const d = parseDate(value);
  if (!d) return '';
  const two = n => String(n).padStart(2, '0');
  return `${d.getDate()} ${MONTHS[d.getMonth()].slice(0, 3)} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

function renderPlan() {
  const box = $('#plan');
  const plan = S.plan;
  // An unchanged plan stays as it is, with the amount being typed and the focus.
  const drawn = JSON.stringify([plan, Boolean(S.error)]);
  if (box._drawn === drawn) return;
  box._drawn = drawn;
  const typed = $('#plan-budget', box);
  const focused = box.contains(document.activeElement) ? document.activeElement.id : '';
  clear(box);
  if (plan === undefined) {
    box.append(el('p', { class: 'none' }, S.error ? 'Could not load the plan.' : 'Loading…'));
    return;
  }
  if (plan === null) {
    box.append(el('div', { class: 'clear' },
      el('h1', {}, 'No plan yet.'),
      el('p', {}, 'Tell Claude what you sell, to whom and where.'),
      el('p', { class: 'sub' }, 'Claude then suggests campaigns and a budget here. Nothing is spent before you approve.')
    ));
    return;
  }
  if (plan.state === 'draft') renderDraftPlan(box, plan);
  else if (plan.state === 'approved') renderRunningPlan(box, plan);
  else renderEndedPlan(box, plan);
  const field = $('#plan-budget', box);
  if (typed && field && typed.dataset.plan === field.dataset.plan) {
    field.value = typed.value;
    field.dispatchEvent(new Event('input'));
  }
  const again = focused && document.getElementById(focused);
  if (again) again.focus();
}

function planHead(title, text) {
  return el('div', {}, el('h1', { id: 'plan-title', tabindex: '-1' }, title), text && el('p', { class: 'sub' }, text));
}

const STEP_LABELS = { todo: 'To do', doing: 'Doing now', done: 'Done', skipped: 'Skipped' };

function planSteps(plan, title) {
  const list = el('ol', { class: 'steps' });
  for (const step of plan.steps) {
    list.append(el('li', { class: step.state, 'aria-current': step.state === 'doing' ? 'step' : null },
      el('i', { 'aria-hidden': 'true' }, step.number),
      el('div', {},
        el('b', {}, step.title),
        el('p', {}, step.detail),
        step.note && el('p', { class: 'note' }, step.note)
      ),
      plan.state !== 'draft' && el('span', { class: 'chip' }, STEP_LABELS[step.state] || step.state)
    ));
  }
  return el('section', {}, el('h2', {}, title), list);
}

function renderDraftPlan(box, plan) {
  const campaigns = el('section', {}, el('h2', {}, plan.campaigns.length === 1 ? 'The campaign' : `The ${plan.campaigns.length} campaigns`));
  for (const c of plan.campaigns) {
    const facts = el('dl', { class: 'facts' });
    for (const [label, value] of [
      ['Companies', c.segment], ['Buyer', c.buyer], ['Countries', joinList(c.countries)], ['Why', c.evidence]
    ]) if (value) facts.append(el('dt', {}, label), el('dd', {}, value));
    campaigns.append(el('article', { class: 'card' }, el('h3', {}, c.title), facts));
  }
  const input = el('input', {
    id: 'plan-budget',
    'data-plan': `${plan.plan_id} ${plan.created_at}`,
    inputmode: 'decimal',
    autocomplete: 'off',
    value: planUsd(plan.suggested_micro).slice(1)
  });
  const reach = el('output', { class: 'field-note', for: 'plan-budget' });
  const showReach = () => {
    const count = Math.floor(Math.round(Number(input.value) * 1000000) / plan.person_micro);
    reach.textContent = !(Number(input.value) > 0) ? ''
      : count < 1 ? 'Our guess: probably not enough to find one person.'
      : `Our guess: enough to find about ${count} ${count === 1 ? 'person' : 'people'} to write to.`;
  };
  input.addEventListener('input', showReach);
  showReach();
  const button = el('button', { type: 'submit', class: 'btn p', id: 'plan-approve' }, 'Approve and start');
  const form = el('form', { class: 'card approve' },
    el('h2', {}, 'Your decision'),
    el('ul', {},
      plan.campaigns.length > 1 && el('li', {}, 'Half the budget is shared equally at first. Claude then gives more to the campaign that finds the best people.'),
      el('li', {}, 'Stops when the budget is used or no good companies are left.'),
      el('li', {}, 'Never sends anything. Never spends more than you approve.')
    ),
    el('label', { for: 'plan-budget' }, 'Budget in US dollars'),
    input,
    reach,
    button,
    el('p', { class: 'field-note' }, 'Claude then runs all the steps on its own. You can stop it at any time.')
  );
  form.addEventListener('submit', async e => {
    e.preventDefault();
    if (button.disabled) return;
    button.disabled = true;
    if (!await approvePlan(plan, input.value)) input.focus();
    button.disabled = false;
  });
  box.append(
    planHead('Here is what will happen', 'Claude suggests this plan. Nothing starts and nothing is spent until you approve it. To change it, tell Claude.'),
    el('div', { class: 'two' }, el('div', {}, campaigns, planSteps(plan, 'The steps')), form)
  );
}

async function approvePlan(plan, value) {
  const cents = budgetCents(value);
  if (cents === null) return false;
  try {
    S.plan = await api('POST', `/api/plan/${plan.plan_id}/approve`, { budget_usd: planUsd(cents * 10000).slice(1) });
    await refreshAfterChange();
    toast(`Approved, up to ${planUsd(cents * 10000)}.`);
    if ($('#plan-title')) $('#plan-title').focus();
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

// Which campaigns have their companies open, because the page is drawn again while Claude works.
const openCompanies = new Set();

function companyList(c) {
  if (!c.companies) return null;
  const list = el('ul', { class: 'cos' });
  const box = el('details', {}, el('summary', {}, 'Which companies, and why'), list);
  const load = async () => {
    try {
      const companies = await api('GET', `/api/bets/${c.campaign_id}/companies`);
      clear(list);
      const order = x => (x.fit === true ? 0 : x.fit === null ? 1 : 2);
      for (const x of companies.sort((a, b) => order(a) - order(b))) {
        const word = x.fit === true ? 'Fits' : x.fit === false ? 'Dropped' : 'Not checked yet';
        list.append(el('li', {},
          el('span', { class: 'chip' + (x.fit === true ? ' y' : x.fit === false ? ' n' : '') }, word),
          el('div', {}, el('b', {}, x.name), el('span', {}, [x.city, x.country].filter(Boolean).join(', ')), x.fit_reason && el('p', {}, x.fit_reason))
        ));
      }
    } catch (e) {
      clear(list);
      list.append(el('li', {}, e.message));
    }
  };
  box.addEventListener('toggle', () => {
    if (box.open) {
      openCompanies.add(c.campaign_id);
      load();
    } else openCompanies.delete(c.campaign_id);
  });
  if (openCompanies.has(c.campaign_id)) box.open = true;
  return box;
}

function planCampaigns(plan) {
  const box = el('section', {}, el('h2', {}, 'Campaigns'));
  for (const c of plan.campaigns) {
    const numbers = el('div', { class: 'nums' });
    for (const [value, label] of [
      [c.companies, c.companies === 1 ? 'company found' : 'companies found'],
      [c.companies_fit, 'that fit'],
      [c.people, c.people === 1 ? 'person' : 'people'],
      [c.ready, 'with a checked email'],
      [planUsd(c.charged_micro), 'spent'],
      [planUsd(c.allocated_micro), 'set aside']
    ]) numbers.append(el('div', {}, el('b', {}, value), el('span', {}, label)));
    box.append(el('article', { class: 'card' }, el('h3', {}, c.title), numbers, companyList(c)));
  }
  return box;
}

function planMoney(plan) {
  const spent = `${planUsd(plan.charged_micro)} spent of ${planUsd(plan.limit_micro)}`;
  return el('div', {},
    el('p', { class: 'sum' }, spent),
    el('progress', { max: plan.limit_micro, value: plan.charged_micro, 'aria-label': spent })
  );
}

function planLog(plan) {
  const list = el('ul', { class: 'log' });
  for (const item of plan.log) {
    list.append(el('li', {},
      el('time', {}, fmtMoment(item.at)),
      item.campaign && el('b', {}, item.campaign),
      el('p', {}, item.text)
    ));
  }
  return el('section', {}, el('h2', {}, 'What happened'), plan.log.length ? list : el('p', { class: 'none' }, 'Nothing yet.'));
}

function renderRunningPlan(box, plan) {
  const step = currentStep(plan);
  const next = step && step.state === 'todo' ? 'Next, step' : 'Step';
  const money = planMoney(plan);
  const parts = [`${planUsd(plan.left_micro)} left.`];
  if (plan.reserved_micro > 0) parts.push(`${planUsd(plan.reserved_micro)} is held for lookups that are not finished.`);
  if (plan.unallocated_micro > 0) parts.push(`${planUsd(plan.unallocated_micro)} is not set aside yet. Claude gives it to the campaign that finds the best people.`);
  money.append(el('p', { class: 'sub' }, parts.join(' ')));
  box.append(
    step
      ? planHead(`${next} ${step.number} of ${plan.steps.length}: ${step.title}`, step.detail)
      : planHead(`All ${plan.steps.length} steps are done`, 'Claude ends the plan with a short summary.'),
    el('section', { class: 'card money', 'aria-label': 'Budget' }, money,
      el('div', { class: 'actions' },
        el('button', { type: 'button', class: 'btn', id: 'plan-raise', onclick: () => openRaiseDialog(plan) }, 'Raise the budget'),
        el('button', { type: 'button', class: 'btn warnb', id: 'plan-stop', onclick: () => confirmStopPlan(plan) }, 'Stop')
      )),
    el('div', { class: 'two' }, planSteps(plan, 'The steps'), planLog(plan)),
    planCampaigns(plan)
  );
}

function renderEndedPlan(box, plan) {
  const ready = plan.campaigns.reduce((sum, c) => sum + c.ready, 0);
  const next = ready
    ? `${ready} ${ready === 1 ? 'person has' : 'people have'} a checked email. Open Today to read, edit and send.`
    : 'Nobody with a checked email was found.';
  box.append(
    planHead(plan.state === 'finished' ? 'The plan is finished' : 'The plan was stopped', plan.ended_at && `Ended ${fmtMoment(plan.ended_at)}`),
    el('section', { class: 'card money', 'aria-label': 'Result' },
      el('div', {},
        plan.summary && el('p', { class: 'summary' }, plan.summary),
        el('p', {}, el('b', {}, next), ' To find more people, ask Claude for a new plan.')
      ),
      el('div', { class: 'actions' }, el('button', { type: 'button', class: 'btn p', onclick: () => setPage('today') }, 'Go to Today'))
    ),
    plan.limit_micro ? el('section', { class: 'card' }, planMoney(plan)) : el('p', {}, 'It was never approved, so nothing was spent.'),
    planCampaigns(plan),
    planLog(plan)
  );
}

function openRaiseDialog(plan) {
  openFormDialog({
    title: 'Raise the budget',
    submitLabel: 'Approve the new total',
    closeLabel: 'Cancel',
    returnFocus: () => $('#plan-raise') || $('#plan-title'),
    build: ({ body }) => {
      body.append(
        el('p', {}, `You approved ${planUsd(plan.limit_micro)}. ${planUsd(plan.charged_micro)} is spent.`),
        el('label', { for: 'plan-total' }, 'New total in US dollars'),
        el('input', { id: 'plan-total', inputmode: 'decimal', autocomplete: 'off', value: planUsd(plan.limit_micro).slice(1) }),
        el('p', { class: 'field-note' }, 'This is the whole budget of the plan, not an extra amount.')
      );
    },
    onSubmit: async () => {
      const input = $('#plan-total');
      const cents = parseDollarToMinor(input.value);
      if (cents !== null && cents * 10000 <= plan.limit_micro) {
        toast(`Enter more than ${planUsd(plan.limit_micro)}.`);
        input.focus();
        return false;
      }
      return approvePlan(plan, input.value);
    }
  });
}

function confirmStopPlan(plan) {
  openConfirmDialog({
    title: 'Stop the plan?',
    message: 'Claude stops working on it, its campaigns stop, and nothing more is spent. The people found so far stay. This cannot be undone.',
    confirmLabel: 'Yes, stop the plan',
    returnFocus: () => $('#plan-stop') || $('#plan-title'),
    onConfirm: async () => {
      try {
        S.plan = await api('POST', `/api/plan/${plan.plan_id}/stop`);
        await refreshAfterChange();
        toast('The plan is stopped.');
      } catch (e) {
        toast(e.message);
      }
    }
  });
}

function openPlanCampaign(id) {
  if (!S.plan || !['draft', 'approved'].includes(S.plan.state)) return null;
  return S.plan.campaigns.find(c => c.campaign_id === id) || null;
}

function renderBets() {
  const container = $('#bets-list');
  clear(container);
  const opps = $('#opps');
  clear(opps);
  if (!S.bets) {
    container.append(el('p', { class: 'none' }, S.error ? 'Could not load campaigns.' : 'Loading…'));
    return;
  }
  const bets = S.bets.bets || [];
  if (!bets.length) container.append(el('p', { class: 'none' }, 'No campaigns yet. Tell Claude what you sell, to whom and where.'));
  for (const bet of bets) container.append(betArticle(bet));
  renderOpportunities(S.bets.opportunities || []);
}

function budgetUsdString(bet) {
  const match = String(bet.evidence || '').match(/\$\s?([0-9]+(?:\.[0-9]{1,2})?)/);
  if (match) return match[1];
  if (bet.budget && !bet.budget.plan_ended) {
    const minor = Math.round(bet.budget.approved_micro / 10000);
    const whole = Math.floor(minor / 100);
    const part = minor % 100;
    return part === 0 ? String(whole) : `${whole}.${String(part).padStart(2, '0')}`;
  }
  return null;
}

function betArticle(bet) {
  const article = el('article', { class: 'bet' });
  const share = openPlanCampaign(bet.campaign_id);
  const left = el('div');
  left.append(el('h2', {}, bet.title));
  const countries = joinList(bet.countries || []);
  const description = `${bet.buyer || ''}${countries ? ` in ${countries}` : ''}.${bet.offer ? ` Offer: ${bet.offer}.` : ''}`.trim();
  left.append(el('p', { class: 'm' }, description));
  if (bet.evidence && bet.state !== 'suggested') left.append(el('p', { class: 'm reason' }, `Why: ${bet.evidence}`));
  if (share) {
    left.append(el('p', { class: 'm budget' }, S.plan.state === 'draft'
      ? 'Part of the plan that waits for your approval.'
      : `Its share of the plan: ${planUsd(share.allocated_micro)}. Spent ${planUsd(share.charged_micro)}, left ${planUsd(share.left_micro)}.`));
  } else if (bet.budget && bet.budget.plan_ended) {
    const { charged_micro: charged, reserved_micro: reserved } = bet.budget;
    left.append(el('p', { class: 'm budget' },
      `Its plan has ended. Spent ${formatUsd(charged)}${reserved ? `, reserved ${formatUsd(reserved)}` : ''}.`));
  } else if (bet.budget) {
    left.append(el('p', { class: 'm budget' },
      `Approved ${formatUsd(bet.budget.approved_micro)}, spent ${formatUsd(bet.budget.charged_micro)}, ` +
      `reserved ${formatUsd(bet.budget.reserved_micro)}, left ${formatUsd(bet.budget.left_micro)}.`
    ));
  }
  const actions = el('div', { class: 'actions' });
  if (bet.state === 'running') {
    actions.append(el('button', { type: 'button', class: 'btn s', onclick: () => stopBet(bet) }, 'Stop this campaign'));
  } else if (bet.state === 'stopped' && !share) {
    actions.append(el('button', { type: 'button', class: 'btn s', onclick: () => startBet(bet) }, 'Start this campaign'));
  }
  if (share) actions.append(el('button', { type: 'button', class: 'btn s', onclick: () => setPage('plan') }, 'See the plan'));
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
    if (!share) {
      right.append(el('div', { class: 'actions' },
        el('button', { type: 'button', class: 'btn p', onclick: () => startBet(bet) }, 'Start this campaign')
      ));
    }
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
  box.append(el('p', {}, 'Found but not in a campaign yet.'));
  const list = el('ul', { class: 'opps' });
  for (const item of opportunities) {
    list.append(el('li', {}, safeLink(item.url, item.text), el('small', {}, fmtShortDate(item.dated_on))));
  }
  box.append(list);
}

function startBet(bet) {
  const amount = budgetUsdString(bet) || '';
  openFormDialog({
    title: 'Approve a budget for this campaign',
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
      const started = await performStartBet(bet, input.value.trim());
      if (!started) input.focus();
      return started;
    }
  });
}

async function performStartBet(bet, amount) {
  const cents = budgetCents(amount);
  if (cents === null) return false;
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
  try {
    await api('POST', `/api/bets/${bet.campaign_id}/stop`);
    await refreshAfterChange();
    toast(`${bet.title} stopped.`);
  } catch (e) {
    toast(e.message);
  }
}

function currentContactsView() {
  return S.contacts;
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
    const foundFor = el('td', {}, betsList.length ? betsList[0] : 'Not in a campaign yet');
    if (betsList.length > 1) {
      const earlier = betsList.length - 1;
      foundFor.append(el('small', {}, `and ${earlier} earlier ${earlier === 1 ? 'campaign' : 'campaigns'}`));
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

async function openContact(id) {
  const seq = (loadSeq.contact = (loadSeq.contact || 0) + 1);
  let contact;
  try {
    contact = await api('GET', `/api/contacts/${id}`);
  } catch (e) {
    if (loadSeq.contact !== seq) return;
    toast(e.message);
    return;
  }
  if (loadSeq.contact !== seq) return;
  S.contact = contact;
  renderContactPanel(contact);
  const dr = $('#dr');
  if (!dr.open) dr.showModal();
  if ($('#toast').classList.contains('on')) showToastOnTop();
}

function routeResult(route) {
  const date = route.checked_on ? ` ${fmtShortDate(route.checked_on)}` : '';
  return `${RESULT_LABELS[route.result] || route.result}${date}`;
}

function foundOn(c) {
  const date = c.found_on ? fmtShortDate(c.found_on) : '';
  if (!c.source_label) return date || null;
  return el('div', {}, safeLink(c.source_url, c.source_label), date && `, ${date}`);
}

function routeLine(route) {
  const box = el('div', { class: 'route-line' });
  box.append(el('div', {}, route.value));
  box.append(el('small', {}, routeResult(route)));
  if (route.consent_source) {
    box.append(el('small', {}, `Consent: ${route.consent_source}${route.consent_on ? ` on ${fmtShortDate(route.consent_on)}` : ''}`));
  }
  return box;
}

function contactLead(contact) {
  const leads = contact.leads || [];
  return leads.find(lead => ACTIVE_STATUSES.includes(lead.status)) || leads[0] || null;
}

function latestCampaignId(contact) {
  const lead = contactLead(contact);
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
    actions.append(el('button', { type: 'button', class: 'btn', id: 'd2', onclick: () => contactUseInBet(c) }, 'Use in another campaign'));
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
  addFact('Found on', foundOn(c) || 'Not recorded');
  wrap.append(dl);

  if (c.leads && c.leads.length) {
    wrap.append(el('h3', {}, 'Campaigns'));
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
    const fetched = await api('GET', `/api/leads/${saved.lead_id}`);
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
  const lead = contactLead(c);
  const multiple = (c.leads || []).length > 1;
  openReplyDialog({
    title: multiple && lead ? `Log a reply: ${lead.bet}` : 'Log a reply',
    submitLabel: 'Save reply',
    showBounce: true,
    onBounce: () => handleBounce(c),
    onSave: async detail => {
      if (!lead) {
        toast('Add them to a campaign first.');
        return false;
      }
      const to = detail && detail.type === 'meeting' ? 'meeting' : 'replied';
      return applyStatusChange({ lead_id: lead.lead_id, person_id: c.person_id, name: c.name, campaign_id: lead.campaign_id }, to, detail);
    }
  });
}

function contactSnooze(c) {
  const lead = contactLead(c);
  if (!lead) {
    toast('Add them to a campaign before snoozing.');
    return;
  }
  const multiple = (c.leads || []).length > 1;
  const title = multiple ? `Snooze: until when? — ${lead.bet}` : 'Snooze: until when?';
  openSnoozeDialog({ lead_id: lead.lead_id, person_id: c.person_id, name: c.name, campaign_id: lead.campaign_id }, null, null, title);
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
      data = await api('GET', '/api/bets');
      if (!S.bets) S.bets = data;
    } catch (e) {
      toast(e.message);
      return;
    }
  }
  const available = (data.bets || []).filter(b => !(c.bets || []).includes(b.title));
  if (!available.length) {
    toast(`Every campaign already includes ${c.name}.`);
    return;
  }
  openFormDialog({
    title: `Use ${c.name} in a campaign`,
    submitLabel: 'Add to campaign',
    build: ({ body }) => {
      const select = el('select', { id: 'ub-bet', name: 'campaign_id' },
        available.map(b => el('option', { value: String(b.campaign_id) }, b.title)));
      body.append(el('label', { for: 'ub-bet' }, 'Campaign'), select);
    },
    onSubmit: async () => {
      const fd = $('#fd');
      const campaignId = Number(fd.querySelector('#ub-bet').value);
      const bet = available.find(b => b.campaign_id === campaignId);
      const title = bet ? bet.title : '';
      try {
        await api('POST', `/api/contacts/${c.person_id}/bet`, { campaign_id: campaignId });
        await refreshAfterChange();
        toast(`${c.name} added to ${title}.`);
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
  try {
    await api('POST', '/api/requests', payload);
    if (!wasAway && S.state) {
      S.state.agent = 'working';
      renderHeader();
    }
    if (wasAway) toast(`Claude is not connected. ${label} is saved and will wait for ${name}.`);
    else toast(`Sent to Claude: ${label}, for ${name}`);
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

async function syncMessageIfNeeded(lead) {
  const bodyEl = $('#today .det .body');
  if (bodyEl && bodyEl._saving) {
    const saved = await bodyEl._saving;
    return saved || null;
  }
  if (!bodyEl) return lead;
  const text = messageText(bodyEl);
  if (lead.message && text === lead.message.body) return lead;
  try {
    const fresh = await api('POST', `/api/leads/${lead.lead_id}/message`, { body: text });
    if (!isLoadedLead(lead)) return lead;
    const needsRender = viewNeedsRefresh(lead, fresh);
    const updated = rememberLead(fresh, lead);
    if (needsRender && S.page === 'today' && shownLead() && shownLead().lead_id === updated.lead_id) renderToday();
    return updated;
  } catch (e) {
    toast(e.message);
    return null;
  }
}

async function copyMessage(lead) {
  const current = shownLead();
  if (!current) return;
  lead = current;
  const reason = messageBlockReason(lead);
  if (reason) {
    toast(reason);
    return;
  }
  activeActions += 1;
  try {
    const bodyEl = $('#today .det .body');
    let copiedText = null;
    if (lead.message) {
      const footer = lead.message.footer || [];
      let text = bodyEl ? messageText(bodyEl) : lead.message.body;
      if (footer.length) text = text + (text ? '\n\n' : '') + footer.join('\n');
      try {
        await navigator.clipboard.writeText(text);
        copiedText = text;
      } catch (e) {
        // Try again after the server answers.
      }
    }
    const updated = await syncMessageIfNeeded(lead);
    if (!updated) return;
    lead = updated;
    const footer = lead.message && lead.message.footer ? lead.message.footer : [];
    let text = lead.message ? lead.message.body : '';
    if (footer.length) text = text + (text ? '\n\n' : '') + footer.join('\n');
    try {
      if (copiedText !== text) await navigator.clipboard.writeText(text);
      toast('Message copied. Press S once you have sent it');
    } catch (e) {
      toast('Could not copy. Select the text and copy it by hand');
    }
  } finally {
    activeActions -= 1;
  }
}

async function markSent(lead) {
  const current = shownLead();
  if (!current) return;
  lead = current;
  const reason = messageBlockReason(lead);
  if (reason) {
    toast(reason);
    return;
  }
  const wasExternal = Boolean(S.externalLead && S.externalLead.lead_id === lead.lead_id);
  activeActions += 1;
  try {
    const updated = await syncMessageIfNeeded(lead);
    if (!updated) return;
    lead = updated;
    const laterReason = messageBlockReason(lead);
    if (laterReason) {
      toast(laterReason);
      return;
    }
    const kind = lead.message ? lead.message.kind : 'first';
    const days = kind === 'followup' ? 5 : 4;
    const text = `${lead.name} marked as sent. Next check in ${days} working days`;
    lastChangedLead = lead.lead_id;
    try {
      await api('POST', `/api/leads/${lead.lead_id}/sent`);
      await refreshAfterChange();
      if (wasExternal) leaveExternalView();
      toast(text, [], undoLast);
    } catch (e) {
      toast(e.message);
    }
  } finally {
    activeActions -= 1;
  }
}

async function skipLead(lead) {
  const current = shownLead();
  if (!current) return;
  lead = current;
  const wasExternal = Boolean(S.externalLead && S.externalLead.lead_id === lead.lead_id);
  const text = `${lead.name} skipped until tomorrow.`;
  lastChangedLead = lead.lead_id;
  activeActions += 1;
  try {
    await api('POST', `/api/leads/${lead.lead_id}/skip`);
    await refreshAfterChange();
    if (wasExternal) leaveExternalView();
    toast(text, [], undoLast);
  } catch (e) {
    toast(e.message);
  } finally {
    activeActions -= 1;
  }
}

async function undoLast() {
  try {
    const target = lastChangedLead;
    lastChangedLead = null;
    const result = await api('POST', '/api/undo', { lead_id: target });
    await refreshAfterChange();
    if (target && S.page === 'today' && todayEntries().some(x => x.lead.lead_id === target)) {
      S.selected = target;
      renderToday();
    }
    toast(typeof result === 'string' && result ? `Undone: ${result}` : 'Undone.');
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
    // Undo needs time to notice and reach, and does not go away under the mouse or the keyboard.
    const hide = () => {
      if (undo && box.matches(':hover, :focus-within')) {
        S.toastTimer = setTimeout(hide, 2000);
        return;
      }
      box.classList.remove('on');
      S.toastTimer = null;
    };
    S.toastTimer = setTimeout(hide, undo ? 30000 : 6000);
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
    schedulePendingReloadCheck();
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
    returnFocus: options.returnFocus,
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

function openSnoozeDialog(lead, onCancel, returnFocus, title) {
  openFormDialog({
    title: title || 'Snooze: until when?',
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

const loadSeq = { today: 0, plan: 0, pipe: 0, bets: 0, people: 0, contact: 0 };

function invalidateLoad(page) {
  loadSeq[page] = (loadSeq[page] || 0) + 1;
}

function invalidateAllLoads() {
  for (const key of Object.keys(loadSeq)) loadSeq[key] += 1;
}

function isAgency() {
  return Boolean(S.state && S.state.profile && S.state.profile.kind === 'agency');
}

async function loadPlan() {
  const seq = (loadSeq.plan += 1);
  const plan = isAgency() ? await api('GET', '/api/plan') : null;
  if (loadSeq.plan === seq) S.plan = plan;
}

// The plan comes with every page, for the notice. A plan that cannot be read does not hold back the page.
async function loadPage(page, keep, background) {
  let failed = null;
  await loadPlan().catch(e => { failed = e; });
  const fresh = await fetchPageData(page, keep, background);
  if (failed) throw failed;
  return fresh;
}

// `keep` leaves the person on screen in place when they are not in the new list, so S never marks someone else.
// `background` drops the answer when someone started typing while it was on its way.
async function fetchPageData(page, keep, background) {
  const seq = (loadSeq[page] = (loadSeq[page] || 0) + 1);
  const isCurrent = () => loadSeq[page] === seq;
  const apply = data => {
    if (!isCurrent() || (background && isEditing())) return false;
    if (page === 'today') S.today = data;
    else if (page === 'pipe') S.board = data;
    else if (page === 'bets') S.bets = data;
    else if (page === 'people') S.contacts = data;
    return true;
  };
  try {
    if (page === 'today') {
      const data = await api('GET', '/api/today');
      const shown = keep ? shownLead() : null;
      const listed = shown && ['replies', 'followups', 'first_messages']
        .some(key => (data[key] || []).some(lead => lead.lead_id === shown.lead_id));
      let outside = null;
      if (shown && !listed) {
        try {
          outside = await api('GET', `/api/leads/${shown.lead_id}`);
        } catch (e) {
          // They were deleted, so the list shows someone else.
        }
      }
      const same = shown && shownLead() === shown;
      if (!apply(data)) return false;
      if (same) {
        S.externalLead = outside;
        if (listed) S.selected = shown.lead_id;
      }
      return true;
    }
    if (page === 'pipe') return apply(await api('GET', '/api/board'));
    if (page === 'bets') return apply(await api('GET', '/api/bets'));
    if (page === 'people') {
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
  else if (S.page === 'plan') renderPlan();
  else if (S.page === 'pipe') renderBoard();
  else if (S.page === 'bets') renderBets();
  else if (S.page === 'people') renderContacts();
  renderHeader();
}

async function refreshAfterChange() {
  try {
    S.state = await api('GET', '/api/state');
    processRequestResults(S.state && S.state.requests);
  } catch (e) {
    // Keep the last known header state.
  }
  try {
    const fresh = await loadPage(S.page, Boolean(S.externalLead));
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
  // On a phone the toast could cover the button that approves money.
  if (page === 'plan') $('#toast').classList.remove('on');
  renderCurrentPage();
  try {
    const fresh = await loadPage(page);
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  renderNotice();
  renderCurrentPage();
}

async function reloadContacts() {
  try {
    const fresh = await fetchPageData('people');
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  renderNotice();
  renderContacts();
}

async function exportExcel(only, name) {
  try {
    const body = $('#today .det .body');
    if (body && body._saving) await body._saving;
    const res = await fetch(`/api/export.xlsx${only ? `?only=${only}` : ''}`, { credentials: 'omit', headers: authHeaders() });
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
    const link = el('a', { href: url, download: name });
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    toast('Excel file ready');
  } catch (e) {
    toast(e.message || 'Could not export.');
  }
}

async function switchProfile(id) {
  if (!S.state) return;
  if (S.signedOut) {
    renderHeader();
    renderNotice();
    return;
  }
  try {
    await api('POST', '/api/profile', { id });
  } catch (e) {
    renderHeader();
    renderNotice();
    toast(e.message);
    return;
  }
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
  S.plan = undefined;
  S.contacts = null;
  S.contact = null;
  S.error = null;
  try {
    S.state = await api('GET', '/api/state');
    processRequestResults(S.state && S.state.requests);
    const kind = S.state.profile ? S.state.profile.kind : 'agency';
    if (['plan', 'bets', 'people'].includes(S.page) && kind !== 'agency') S.page = 'today';
    const fresh = await loadPage(S.page);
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
  if (S.pressing) return true;
  const active = document.activeElement;
  if (active && (active.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName))) return true;
  const fd = $('#fd');
  if (fd && fd.open) return true;
  return S.editing;
}

let pollTimer = null;
let pollFailures = 0;
let pendingReload = false;
let pendingState = null;

async function reloadFromState(state) {
  S.state = state;
  pendingReload = false;
  pendingState = null;
  try {
    const fresh = await loadPage(S.page, true, true);
    if (fresh) S.error = null;
  } catch (e) {
    S.error = e.message;
  }
  if (isEditing()) {
    pendingReload = true;
    pendingState = state;
    renderHeader();
    return;
  }
  renderNotice();
  renderCurrentPage();
  await reloadOpenContact();
}

async function flushPendingReload() {
  if (!pendingReload || !pendingState || S.signedOut || S.pollBusy || isEditing()) return;
  const state = pendingState;
  S.pollBusy = true;
  try {
    await reloadFromState(state);
  } finally {
    S.pollBusy = false;
  }
}

function schedulePendingReloadCheck() {
  setTimeout(() => {
    if (pendingReload && !isEditing()) flushPendingReload();
  }, 0);
}

async function pollState() {
  if (S.signedOut || S.pollBusy) return;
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
    if (wasDisconnected || state.revision !== S.state.revision || state.today !== S.state.today) {
      pendingReload = true;
      pendingState = state;
    }
    S.state.agent = state.agent;
    S.state.week = state.week;
    S.state.requests = state.requests;
    if (pendingReload && !isEditing()) {
      await reloadFromState(pendingState || state);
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
    S.state = await api('GET', '/api/state');
    if (!S.state || !S.state.profile) {
      S.loading = false;
      renderHeader();
      renderNotice();
      renderCurrentPage();
      return;
    }
    processRequestResults(S.state.requests);
    const fresh = await loadPage(S.page);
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
  const key = String(e.key || '').toLowerCase();
  if (key === 'j' || key === 'k') {
    if (!entries.length) return;
    const ids = entries.map(item => item.lead.lead_id);
    let index = ids.indexOf(S.selected);
    if (index < 0) index = 0;
    else index = Math.max(0, Math.min(ids.length - 1, index + (key === 'j' ? 1 : -1)));
    S.externalLead = null;
    S.selected = ids[index];
    renderToday();
    e.preventDefault();
    return;
  }
  const lead = shownLead();
  if (!lead) return;
  if (key === 'c') {
    e.preventDefault();
    copyMessage(lead);
  } else if (key === 's') {
    e.preventDefault();
    markSent(lead);
  } else if (key === 'h') {
    e.preventDefault();
    openSnoozeDialog(lead);
  } else if (key === 'x') {
    e.preventDefault();
    skipLead(lead);
  }
}

function init() {
  for (const btn of $$('.top nav button')) {
    btn.addEventListener('click', () => setPage(btn.dataset.v));
  }
  $('#prof').addEventListener('change', e => switchProfile(Number(e.target.value)));
  $('#export').addEventListener('click', () => exportExcel('', 'pipeline-export.xlsx'));
  $('#export-pipe').addEventListener('click', () => exportExcel('pipeline', 'pipeline-board.xlsx'));

  const search = $('#cs');
  let searchTimer = null;
  search.addEventListener('input', () => {
    S.contactsQuery.q = search.value.trim();
    S.contactsQuery.page = 1;
    invalidateLoad('people');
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

  // A reload between press and release would replace the button, and the click would be lost.
  document.addEventListener('pointerdown', () => { S.pressing = true; }, true);
  for (const name of ['pointerup', 'pointercancel']) {
    document.addEventListener(name, () => {
      S.pressing = false;
      schedulePendingReloadCheck();
    }, true);
  }
  document.addEventListener('focusout', () => schedulePendingReloadCheck());
  window.addEventListener('keydown', onKeyDown);
  loadAll();
  pollTimer = setInterval(pollState, 2000);
}

signIn().then(init);
