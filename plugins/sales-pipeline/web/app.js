'use strict';

const $ = selector => document.querySelector(selector);
const page = $('#page');
const dialog = $('#dialog');
const campaignDialog = $('#campaignDialog');
const esc = value => String(value ?? '').replace(/[&<>"']/g, char => '&#' + char.charCodeAt(0) + ';');
const token = location.hash.slice(1) || sessionStorage.getItem('pipeline');
history.replaceState(null, '', location.pathname);
if (token) sessionStorage.setItem('pipeline', token);

let db = null;
let workspaceItems = [];
let workspaceWarnings = [];
let selectedWorkspaceId = null;
let activeProfile = '';
let loadingWorkspace = false;
let loadingOverview = false;
let navSeq = 0;
let selectionEpoch = 0;
let lastCreatedWorkspaceKey = '';
let leads = [];
let campaigns = [];
let selected = null;
let busy = false;
let currentView = 'home';
let leadSearch = '';
let leadFilter = 'all';

const weights = {fit: 30, activity: 25, problem: 20, offer: 15, role: 10};
const LEAD_FILTERS = [
  ['all', 'All leads'],
  ['attention', 'Needs attention'],
  ['hot', 'Hot priority'],
  ['warm', 'Warm priority'],
  ['cold', 'Cold priority'],
  ['excluded', 'Excluded or closed'],
  ['replies', 'Human replies waiting'],
  ['overdue', 'Overdue'],
  ['drafted', 'Drafts to review'],
  ['ready', 'Ready to contact'],
  ['archived', 'Archived'],
  ['blocked', 'Blocked'],
  ['handed off', 'Handed off'],
  ['closed', 'Closed, lost or won'],
];

function workspaceKey(value) {
  return value === null || value === undefined ? '' : String(value);
}

function findWorkspace(idOrKey) {
  const key = workspaceKey(idOrKey);
  if (!key) return null;
  return workspaceItems.find(item => workspaceKey(item.id) === key) || null;
}

function currentWorkspace() {
  if (selectedWorkspaceId === null || selectedWorkspaceId === undefined) return null;
  return findWorkspace(selectedWorkspaceId) || null;
}

function findWorkspaceByProfileCampaign(profile, campaign) {
  return workspaceItems.find(item =>
    String(item.profile || '') === String(profile || '') &&
    String(item.campaign || '') === String(campaign || '')) || null;
}

async function api(action, data = {}) {
  if (!token) throw Error('Open the private link printed by serve.');
  const payload = {...(data || {})};
  if (action !== 'workspace') {
    const workspaceId = payload.workspace_id ?? selectedWorkspaceId;
    if (workspaceId === null || workspaceId === undefined) throw Error('Select a workspace first.');
    payload.workspace_id = workspaceId;
  } else {
    delete payload.workspace_id;
  }
  if (action === 'dashboard') payload.preview_emails = true;
  const response = await fetch('/api/' + action, {
    method: 'POST',
    headers: {'Content-Type': 'application/json', Authorization: 'Bearer ' + token},
    body: JSON.stringify(payload),
  });
  if (action === 'excel' && response.ok) return response.blob();
  let result = {};
  try {
    result = await response.json();
  } catch (error) {
    result = {};
  }
  if (!response.ok) throw Error(result.error || 'Request failed');
  return result;
}

function isMusic() {
  return Boolean(db && (db.profile === 'music' || (!db.profile && Array.isArray(db.outlets))));
}

function pretty(value) {
  return String(value ?? '').replace(/[-_]+/g, ' ').trim().replace(/^./, char => char.toUpperCase());
}

function setNotice(text) {
  $('#notice').textContent = text || '';
}

function badge(text, kind = '') {
  return '<span class="badge' + (kind ? ' ' + kind : '') + '">' + esc(pretty(text)) + '</span>';
}

function statusKind(status) {
  if (['replied', 'drafted', 'ready', 'review required', 'catch_all', 'accept_all', 'uncertain'].includes(status)) return 'attention';
  if (['blocked', 'invalid', 'opted_out'].includes(status)) return 'danger';
  if (['won', 'verified', 'opportunity', 'proposal', 'valid', 'eligible'].includes(status)) return 'positive';
  if (['contacted', 'researched'].includes(status)) return 'info';
  if (['archived', 'closed', 'lost', 'handed off', 'monitor', 'skip', 'unknown'].includes(status)) return 'muted';
  return '';
}

function statusBadge(status) {
  return badge(status || 'unknown', statusKind(status));
}

function verificationBadge(verification) {
  if (!verification) return '<span class="muted">—</span>';
  return badge(verification, statusKind(verification));
}

function guardBadge(guard) {
  if (!guard) return '<span class="muted">—</span>';
  if (guard === 'clear') return badge('Clear', 'positive');
  return badge(guard, guard === 'blocked' ? 'danger' : 'attention');
}

const TEMPERATURE_LABELS = {hot: 'Hot', warm: 'Warm', cold: 'Cold', blocked: 'Blocked'};
const TEMPERATURE_RANK = {hot: 0, warm: 1, cold: 2, blocked: 3};

function temperatureOf(item) {
  const value = String(item && item.temperature || '').toLowerCase().trim();
  return Object.prototype.hasOwnProperty.call(TEMPERATURE_LABELS, value) ? value : '';
}

function temperatureRank(item) {
  const value = temperatureOf(item);
  return value ? TEMPERATURE_RANK[value] : 4;
}

function temperatureBadge(item) {
  const value = temperatureOf(item);
  if (!value) return '';
  const label = TEMPERATURE_LABELS[value];
  return '<span class="badge temp-badge temp-' + value + '" title="Research priority: ' + esc(label) + '">' +
    esc(label) + (Number.isFinite(item.priority_score) ? ' · ' + item.priority_score : '') + '</span>';
}

function priorityReason(item) {
  return typeof item?.priority_reason === 'string' ? item.priority_reason.trim() : '';
}

function priorityAction(item) {
  return typeof item?.priority_action === 'string' ? item.priority_action.trim() : '';
}

function priorityCell(item) {
  const temp = temperatureBadge(item);
  const reason = priorityReason(item);
  const action = item.next_action ? '' : priorityAction(item);
  if (!temp && !reason && !action) return '<span class="muted">—</span>';
  return '<div class="priority-cell">' +
    (temp ? '<div class="priority-head">' + temp + '</div>' : '') +
    (item.priority_if_confirmed ? '<small class="cell-note"><b>' + esc(item.priority_if_confirmed) +
      ' if email confirmed</b></small>' : '') +
    (reason ? '<small class="cell-note priority-reason">' + esc(reason) + '</small>' : '') +
    (action ? '<small class="cell-note priority-action"><b>Next step:</b> ' + esc(action) + '</small>' : '') +
    '</div>';
}

function temperatureChip(value, count, filter) {
  const label = TEMPERATURE_LABELS[value];
  return '<button type="button" class="priority-chip temp-' + value + '" data-lead-filter="' + esc(filter) +
    '" aria-label="Show ' + esc(label) + ' leads: ' + count + '">' +
    '<span>' + esc(label) + '</span><b>' + count + '</b></button>';
}

function isBlocked(account) {
  return Boolean(account.suppression)
    || (account.guard && account.guard !== 'clear')
    || account.status === 'blocked'
    || account.status === 'handed off';
}

function effectiveStatus(account) {
  const status = account.status || 'unknown';
  if (status === 'handed off') return 'handed off';
  if (isBlocked(account) && !['archived', 'lost', 'closed', 'won'].includes(status)) return 'blocked';
  if (status === 'ready' && !isReady(account)) return 'review required';
  return status;
}

function accountStatusBadge(account) {
  return statusBadge(effectiveStatus(account));
}

function contactsOf(account) {
  const people = Array.isArray(account.contacts)
    ? account.contacts.filter(item => item && typeof item === 'object').map(item => ({...item}))
    : [];
  if (account.contact || account.email) {
    const match = account.email ? people.findIndex(person => person.email && person.email === account.email) : -1;
    if (match >= 0) {
      const existing = people[match];
      people[match] = {
        ...existing,
        contact: account.contact || existing.contact,
        role: account.role || existing.role,
        email: account.email || existing.email,
        verification: account.verification || existing.verification,
        verified_date: account.verified_date || existing.verified_date,
        source_url: existing.source_url || account.source_url,
      };
    } else {
      people.unshift({
        contact: account.contact,
        role: account.role,
        email: account.email,
        verification: account.verification,
        verified_date: account.verified_date,
        source_url: account.source_url,
      });
    }
  }
  return people;
}

function renderDeals() {
  const stages = ['discovery held', 'opportunity', 'proposal', 'won', 'lost'];
  const rows = currentLeads();
  page.innerHTML = '<div class="deal-board">' + stages.map(stage => {
    const deals = rows.filter(r => r.status === stage);
    return '<section class="panel"><h2>' + pretty(stage) + ' <span class="count-pill">' + deals.length +
      '</span></h2>' + (deals.map(r => '<article>' + link(r) + (isBlocked(r) ? ' ' + badge('blocked', 'danger') : '') +
      '<p>' + esc(r.contact || '') + '</p><strong>' +
      esc(r.expected_value ? Number(r.expected_value).toLocaleString() : '') +
      '</strong><div>' + esc(r.next_action || r.loss_reason || '') + '</div><small>' +
      esc(r.next_date || '') + '</small></article>').join('') || '<p class="hint">No deals</p>') +
      '</section>';
  }).join('') + '</div>';
}

function replyWaiting(account) {
  return !isBlocked(account) && account.status === 'replied' && !account.answered
    && !['later', 'out of office'].includes(account.reply);
}

function isTerminal(account) {
  return ['archived', 'closed', 'lost', 'won', 'handed off'].includes(account.status);
}

function isOverdue(account) {
  return !isTerminal(account) && !isBlocked(account)
    && Boolean(account.next_date && db && account.next_date < db.today);
}

function isDueToday(account) {
  return !isTerminal(account) && !isBlocked(account)
    && Boolean(account.next_date && db && account.next_date === db.today);
}

function isDrafted(account) {
  return !isBlocked(account) && account.status === 'drafted';
}

function isReady(account) {
  return !db?.pause?.length && !isBlocked(account) && account.status === 'ready'
    && account.approved === true && account.verification === 'valid' && Boolean(account.email);
}

function needsAttention(account) {
  if (isTerminal(account) || isBlocked(account)) return false;
  return replyWaiting(account) || isOverdue(account) || isDueToday(account)
    || isDrafted(account) || isReady(account) || account.status === 'review required';
}

function blockReason(account) {
  const reasons = [];
  if (account.suppression) {
    reasons.push(account.reply === 'opt-out'
      ? 'Opted out — do not contact'
      : account.reply === 'bounce'
        ? 'Bounced — do not contact'
        : 'Suppressed — do not contact');
  }
  if (account.guard && account.guard !== 'clear') {
    reasons.push(account.guard === 'blocked'
      ? 'Blocked by the shared suppression list'
      : 'Owned by another campaign — review required');
  }
  if (account.status === 'archived') reasons.push(account.archive_reason || 'Archived');
  if (account.status === 'blocked' && !account.suppression) {
    reasons.push(account.verification === 'invalid' ? 'Invalid email — blocked' : 'Blocked');
  }
  if (account.status === 'lost') reasons.push(account.loss_reason || 'Marked lost');
  if (account.status === 'handed off') reasons.push('Handed off to another campaign');
  if (account.status === 'closed') {
    reasons.push(account.reply ? 'Closed after reply: ' + pretty(account.reply) : 'Conversation closed');
  }
  if (account.status === 'review required') reasons.push('Review required — fit changed');
  return [...new Set(reasons)].join('; ');
}

function currentLeads() {
  if (Array.isArray(leads) && leads.length) return leads;
  return db && Array.isArray(db.accounts) ? db.accounts : [];
}

function empty(text) {
  return '<div class="empty">' + esc(text) + '</div>';
}

function link(account) {
  return '<button type="button" class="link" data-account="' + esc(account.domain) + '">' + esc(account.domain) + '</button>';
}

function table(headers, rows, options = {}) {
  const caption = options.caption ? '<caption class="sr-only">' + esc(options.caption) + '</caption>' : '';
  const className = options.className ? ' class="' + esc(options.className) + '"' : '';
  return '<div class="table-scroll responsive"><table' + className + '>' + caption +
    '<thead><tr>' + headers.map(header => '<th scope="col">' + esc(header) + '</th>').join('') + '</tr></thead>' +
    '<tbody>' + rows.map(row => '<tr>' + row.map((value, index) =>
      '<td data-label="' + esc(headers[index]) + '">' + value + '</td>').join('') + '</tr>').join('') +
    '</tbody></table></div>';
}

function campaignPrompt(name) {
  const profile = (db && db.profile) || activeProfile || '';
  return 'Open my "' + name + '" campaign in the "' + profile
    + '" profile with Sales Pipeline. Use mode live and budget $0.';
}

function campaignListHtml(includeHeading = false) {
  const heading = includeHeading
    ? '<div class="campaign-list-head"><p class="eyebrow">Campaigns in this profile</p><span class="badge muted">' + campaigns.length + '</span></div>'
    : '';
  if (!campaigns.length) {
    return heading + '<p class="empty-inline">No campaigns found in this profile.</p>';
  }
  const cards = campaigns.map(item => {
    const profile = (db && db.profile) || activeProfile || '';
    const current = Boolean(db && item.campaign === db.campaign);
    const prompt = campaignPrompt(item.campaign);
    const workspace = findWorkspaceByProfileCampaign(profile, item.campaign);
    return '<article class="campaign-card' + (current ? ' is-current' : '') + '">' +
      '<div class="campaign-card-head"><strong>' + esc(item.campaign) + '</strong>' + (current ? badge('Current', 'positive') : '') + '</div>' +
      '<p>' + esc(item.offer || 'No offer set yet') + '</p>' +
      '<small><b>Target:</b> ' + esc(item.target || '—') + '</small>' +
      (current ? '' : '<div class="button-row campaign-card-actions">' +
        (workspace ? '<button type="button" class="secondary small" data-open-workspace="' + esc(workspaceKey(workspace.id)) + '">Open dashboard</button>' : '') +
        '<button type="button" class="ghost small" data-copy-prompt="' + esc(prompt) + '">Copy open prompt</button>' +
        '</div>') +
      '</article>';
  }).join('');
  return heading + '<div class="campaign-cards">' + cards + '</div>';
}

function viewMeta() {
  const music = isMusic();
  if (!db) {
    if (currentView === 'home') return {title: 'Workspace overview', eyebrow: 'All profiles and campaigns'};
    if (currentView === 'leads') return {title: music ? 'Outlets' : 'Leads', eyebrow: 'Select a workspace'};
    if (currentView === 'deals') return {title: 'Deals', eyebrow: 'Select a workspace'};
    if (currentView === 'weekly') return {title: 'Weekly', eyebrow: 'Select a workspace'};
    return {title: 'Setup', eyebrow: 'Select a workspace'};
  }
  if (currentView === 'leads') {
    return music
      ? {title: 'Outlets', eyebrow: 'Promotion queue'}
      : {title: 'Leads', eyebrow: 'All accounts, including archived'};
  }
  if (currentView === 'deals') return {title: 'Deals', eyebrow: 'Sales pipeline'};
  if (currentView === 'weekly') return {title: 'Weekly', eyebrow: 'Performance and finance'};
  if (currentView === 'setup') return {title: 'Setup', eyebrow: 'Workspace settings'};
  return music
    ? {title: 'Home', eyebrow: 'Release action summary'}
    : {title: 'Home', eyebrow: 'Action summary'};
}

function syncWorkspaceWarnings() {
  const el = $('#workspaceWarnings');
  if (!el) return;
  if (!workspaceWarnings.length) {
    el.hidden = true;
    el.innerHTML = '';
    return;
  }
  el.hidden = false;
  el.innerHTML = '<div><strong>Workspace notices</strong><p>' + workspaceWarnings.map(esc).join('<br>') + '</p></div>';
}

function syncChrome() {
  $('#allWorkspaces').hidden = !db;
  const music = isMusic();
  document.querySelectorAll('#nav button[data-view]').forEach(button => {
    if (button.dataset.view === 'deals') button.hidden = music || !db;
    if (button.dataset.view === 'leads') button.textContent = music ? 'Outlets' : 'Leads';
    if (button.dataset.view === currentView && (button.dataset.view !== 'deals' || !button.hidden)) {
      button.setAttribute('aria-current', 'page');
    } else {
      button.removeAttribute('aria-current');
    }
  });
  const meta = viewMeta();
  $('#pageTitle').textContent = meta.title;
  $('#pageEyebrow').textContent = meta.eyebrow;
  $('#add').hidden = !db || music;
  $('#add').disabled = !db || music;
  $('#newCampaign').hidden = !db || music;

  const pauseBanner = $('#pauseBanner');
  const pause = db && Array.isArray(db.pause) ? db.pause : [];
  if (!pause.length) {
    pauseBanner.hidden = true;
    pauseBanner.innerHTML = '';
  } else {
    pauseBanner.hidden = false;
    pauseBanner.innerHTML = '<div><strong>Outreach paused</strong><p>' + pause.map(esc).join(' · ') +
      '</p><small>Resolve these before approving or recording manual contact.</small></div>';
  }
  syncWorkspaceWarnings();
}

function metricNumber(value) {
  if (value === null || value === undefined || value === '') return '—';
  const number = Number(value);
  return Number.isFinite(number) ? number.toLocaleString('en-US') : esc(value);
}

function formatSpendMicro(value) {
  if (value === null || value === undefined || value === '') return '—';
  const number = Number(value);
  if (!Number.isFinite(number)) return '—';
  return '$' + (number / 1_000_000).toLocaleString('en-US', {
    minimumFractionDigits: 2,
    maximumFractionDigits: 6,
  });
}

function workspaceOverviewHtml() {
  const items = Array.isArray(workspaceItems) ? workspaceItems : [];
  const current = currentWorkspace();
  let html = '<section class="panel workspace-overview" aria-labelledby="overviewTitle">' +
    '<div class="panel-head"><div><p class="eyebrow">All workspaces</p>' +
    '<h2 id="overviewTitle">Profiles and campaigns <span class="count-pill">' + items.length + '</span></h2>' +
    '<p class="hint">Each card shows totals scoped to that profile and campaign. Choose one to open it in this dashboard.</p></div></div>';
  if (!items.length) {
    html += empty('No profiles or campaigns found. Ask your agent to initialize one, then refresh.');
  } else {
    html += '<div class="workspace-cards">' + items.map(item => {
      const isCurrent = Boolean(current && workspaceKey(current.id) === workspaceKey(item.id));
      const profile = String(item.profile || '');
      const totals = [
        ...(profile === 'music' ? [
          ['Release brief', item.release ? 'Saved' : 'Missing'],
          ['Outlets', metricNumber(item.outlets)],
        ] : [
          ['Companies', metricNumber(item.accounts)],
          ['People', metricNumber(item.contacts)],
          ['Verified emails', metricNumber(item.verified)],
        ]),
        ['Research spend', formatSpendMicro(item.spend_micro)],
        ['Unresolved research', metricNumber(item.unresolved)],
        ['Overdue', metricNumber(item.overdue)],
      ];
      return '<article class="workspace-card' + (isCurrent ? ' is-current' : '') + '">' +
        '<div class="workspace-card-head"><span class="badge ' + (profile === 'music' ? 'info' : 'muted') + '">' +
        esc(pretty(profile || 'profile')) + '</span>' + (isCurrent ? badge('Current', 'positive') : '') + '</div>' +
        '<h3>' + esc(item.campaign || 'Unnamed campaign') + '</h3>' +
        '<small class="muted">Storage · ' + esc(item.source) + '</small>' +
        '<p class="workspace-offer' + (item.offer ? '' : ' muted') + '">' + esc(item.offer || 'No offer set yet') + '</p>' +
        (item.target ? '<p class="workspace-target"><b>Target:</b> ' + esc(item.target) + '</p>' : '') +
        '<dl class="workspace-totals">' + totals.map(([label, value]) =>
          '<div><dt>' + esc(label) + '</dt><dd>' + value + '</dd></div>').join('') + '</dl>' +
        (isCurrent
          ? '<span class="workspace-current-note">Selected in this dashboard</span>'
          : '<button type="button" class="primary" data-select-workspace="' + esc(workspaceKey(item.id)) + '">Open dashboard</button>') +
        '</article>';
    }).join('') + '</div>';
  }
  html += '</section>';
  return html;
}

function renderWorkspacePicker() {
  const profileSelect = $('#profileSelect');
  const campaignSelect = $('#campaignSelect');
  const items = workspaceItems;
  const profiles = [];
  for (const item of items) {
    const profile = item.profile === null || item.profile === undefined ? '' : String(item.profile);
    if (profile && !profiles.includes(profile)) profiles.push(profile);
  }
  if (activeProfile && !profiles.includes(activeProfile)) activeProfile = '';
  const current = currentWorkspace();
  if (current && current.profile) activeProfile = String(current.profile);
  if (profileSelect) {
    profileSelect.innerHTML = '<option value="">Select profile…</option>' + profiles.map(profile =>
      '<option value="' + esc(profile) + '"' + (profile === activeProfile ? ' selected' : '') + '>' +
      esc(pretty(profile)) + '</option>').join('');
    profileSelect.disabled = !profiles.length;
  }
  const profileItems = activeProfile
    ? items.filter(item => String(item.profile || '') === activeProfile)
    : [];
  if (campaignSelect) {
    campaignSelect.innerHTML = '<option value="">Select campaign…</option>' + profileItems.map(item => {
      const key = workspaceKey(item.id);
      const isSelected = current && key === workspaceKey(current.id);
      return '<option value="' + esc(key) + '"' + (isSelected ? ' selected' : '') + '>' +
        esc(item.campaign || 'Unnamed campaign') + ' · ' + esc(item.source) + '</option>';
    }).join('');
    campaignSelect.disabled = !activeProfile || !profileItems.length;
  }
  const profileEl = $('#profile');
  const campaignEl = $('#campaign');
  if (profileEl) {
    profileEl.textContent = current
      ? pretty(current.profile || 'Profile')
      : (activeProfile ? pretty(activeProfile) : 'No workspace selected');
  }
  if (campaignEl) {
    campaignEl.textContent = current
      ? current.campaign + ' · ' + current.source
      : (activeProfile ? 'Choose a campaign' : '');
  }
}

function applyWorkspaceResponse(result, options = {}) {
  const safe = result && typeof result === 'object' ? result : {};
  workspaceItems = Array.isArray(safe.items)
    ? safe.items.filter(item => item && typeof item === 'object' && item.id !== null && item.id !== undefined)
    : [];
  workspaceWarnings = Array.isArray(safe.warnings)
    ? safe.warnings.map(value => String(value)).filter(Boolean)
    : [];
  if (options.initial) {
    const found = safe.selected_id === null || safe.selected_id === undefined
      ? null
      : findWorkspace(safe.selected_id);
    selectedWorkspaceId = found ? found.id : null;
    activeProfile = found ? String(found.profile || '') : '';
  } else if (options.preserveSelection) {
    const found = selectedWorkspaceId === null || selectedWorkspaceId === undefined
      ? null
      : findWorkspace(selectedWorkspaceId);
    if (found) selectedWorkspaceId = found.id;
    else selectedWorkspaceId = null;
  }
  const profiles = [...new Set(workspaceItems.map(item => String(item.profile || '')).filter(Boolean))];
  const current = currentWorkspace();
  if (current) activeProfile = String(current.profile || activeProfile);
  else if (activeProfile && !profiles.includes(activeProfile)) activeProfile = '';
  syncWorkspaceWarnings();
}

function applyBoard(board, item) {
  const safe = board && typeof board === 'object' ? board : {};
  db = {
    ...safe,
    profile: safe.profile || (item && item.profile) || '',
    campaign: safe.campaign || (item && item.campaign) || '',
  };
  const accounts = Array.isArray(safe.accounts) ? safe.accounts : [];
  leads = accounts
    .filter(account => account && typeof account === 'object')
    .map(account => ({...account, guard: account.guard || 'clear'}));
  db.accounts = leads;
  campaigns = Array.isArray(safe.campaigns)
    ? safe.campaigns.filter(campaign => campaign && typeof campaign === 'object')
    : [];
  if (!campaigns.length && db.campaign) {
    const config = db.config && typeof db.config === 'object' ? db.config : {};
    campaigns = [{
      campaign: db.campaign,
      target: config.target || '',
      offer: config.offer || '',
    }];
  }
}

function resetCampaignForm() {
  const form = $('#campaignForm');
  if (form) {
    form.hidden = false;
    form.reset();
  }
  const success = $('#campaignSuccess');
  if (success) success.hidden = true;
  const problem = $('#campaignProblem');
  if (problem) problem.textContent = '';
  lastCreatedWorkspaceKey = '';
}

function resetOnSwitch() {
  if (dialog.open) dialog.close();
  if (campaignDialog.open) campaignDialog.close();
  selected = null;
  leadSearch = '';
  leadFilter = 'all';
  $('#problem').textContent = '';
  resetCampaignForm();
}

function clearWorkspaceSelection(options = {}) {
  navSeq += 1;
  selectionEpoch += 1;
  loadingWorkspace = false;
  resetOnSwitch();
  selectedWorkspaceId = null;
  db = null;
  leads = [];
  campaigns = [];
  if (options.clearProfile) activeProfile = '';
  $('#error').textContent = '';
  setNotice('');
  renderWorkspacePicker();
  render();
}

async function selectWorkspace(id) {
  const item = findWorkspace(id);
  if (!item) return false;
  selectionEpoch += 1;
  const epoch = selectionEpoch;
  resetOnSwitch();
  selectedWorkspaceId = item.id;
  activeProfile = String(item.profile || '');
  if (currentView === 'deals' && activeProfile === 'music') currentView = 'home';
  db = null;
  leads = [];
  campaigns = [];
  loadingWorkspace = true;
  loadingOverview = false;
  $('#error').textContent = '';
  setNotice('Loading ' + (item.campaign || 'workspace') + '…');
  const seq = ++navSeq;
  renderWorkspacePicker();
  render();
  const [boardResult, workspaceResult] = await Promise.allSettled([
    api('dashboard', {workspace_id: item.id}),
    api('workspace', {}),
  ]);
  if (seq !== navSeq || epoch !== selectionEpoch) return false;
  loadingWorkspace = false;
  if (workspaceResult.status === 'fulfilled') {
    applyWorkspaceResponse(workspaceResult.value, {preserveSelection: true});
  }
  if (boardResult.status === 'rejected') {
    db = null;
    leads = [];
    campaigns = [];
    selected = null;
    renderWorkspacePicker();
    render();
    setNotice('');
    $('#error').textContent = boardResult.reason.message + ' Refresh before making changes.';
    return false;
  }
  const still = findWorkspace(item.id);
  if (!still) {
    selectedWorkspaceId = null;
    db = null;
    leads = [];
    campaigns = [];
    selected = null;
    renderWorkspacePicker();
    render();
    setNotice('That workspace is no longer available. Choose another workspace.');
    return false;
  }
  selectedWorkspaceId = still.id;
  activeProfile = String(still.profile || '');
  applyBoard(boardResult.value, still);
  if (workspaceResult.status === 'rejected') {
    $('#error').textContent = 'Workspace overview refresh failed: ' + workspaceResult.reason.message;
  }
  renderWorkspacePicker();
  render();
  setNotice('');
  return true;
}

async function refreshAll(options = {}) {
  const workspaceId = 'workspaceId' in options ? options.workspaceId : selectedWorkspaceId;
  const epoch = 'epoch' in options ? options.epoch : selectionEpoch;
  const notice = options.notice || '';
  if (workspaceId === null || workspaceId === undefined) return false;
  const key = workspaceKey(workspaceId);
  const seq = ++navSeq;
  setNotice('Loading workspace…');
  $('#error').textContent = '';
  try {
    const workspaceResult = await api('workspace', {});
    if (seq !== navSeq || epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== key) return false;
    applyWorkspaceResponse(workspaceResult, {preserveSelection: true});
    const still = findWorkspace(workspaceId);
    if (!still) {
      selectedWorkspaceId = null;
      db = null;
      leads = [];
      campaigns = [];
      selected = null;
      loadingWorkspace = false;
      renderWorkspacePicker();
      render();
      setNotice('That workspace is no longer available. Choose another workspace.');
      return false;
    }
    selectedWorkspaceId = still.id;
    const board = await api('dashboard', {workspace_id: still.id});
    if (seq !== navSeq || epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(still.id)) return false;
    applyBoard(board, still);
    renderWorkspacePicker();
    render();
    setNotice(notice);
    return true;
  } catch (error) {
    if (seq !== navSeq || epoch !== selectionEpoch) return false;
    db = null;
    leads = [];
    campaigns = [];
    selected = null;
    loadingWorkspace = false;
    renderWorkspacePicker();
    render();
    setNotice('');
    $('#error').textContent = error.message + ' Refresh before making changes.';
    return false;
  }
}

async function boot() {
  const seq = ++navSeq;
  loadingOverview = true;
  setNotice('Loading workspace…');
  $('#error').textContent = '';
  renderWorkspacePicker();
  render();
  try {
    const workspaceResult = await api('workspace', {});
    if (seq !== navSeq) return;
    loadingOverview = false;
    applyWorkspaceResponse(workspaceResult, {initial: true});
    renderWorkspacePicker();
    render();
    if (selectedWorkspaceId === null || selectedWorkspaceId === undefined) {
      setNotice('');
      return;
    }
    loadingWorkspace = true;
    render();
    const item = currentWorkspace();
    const board = await api('dashboard', {workspace_id: selectedWorkspaceId});
    if (seq !== navSeq || !currentWorkspace() || workspaceKey(currentWorkspace().id) !== workspaceKey(item.id)) return;
    loadingWorkspace = false;
    applyBoard(board, item);
    renderWorkspacePicker();
    render();
    setNotice('');
  } catch (error) {
    if (seq !== navSeq) return;
    loadingWorkspace = false;
    loadingOverview = false;
    db = null;
    leads = [];
    campaigns = [];
    selected = null;
    renderWorkspacePicker();
    render();
    setNotice('');
    $('#error').textContent = error.message + ' Refresh before making changes.';
  }
}

function selectionPromptHtml() {
  if (loadingWorkspace && selectedWorkspaceId !== null && selectedWorkspaceId !== undefined) {
    return '<section class="panel"><p class="hint">Loading the selected dashboard…</p></section>';
  }
  if (currentView !== 'home') {
    return '<section class="panel"><p class="eyebrow">Workspace required</p><h2>Select a workspace</h2>' +
      '<p class="hint">Choose a profile and campaign in the header to view this page.</p>' +
      '<div class="button-row"><button type="button" class="primary" data-go-view="home">Open workspace overview</button></div></section>';
  }
  let message;
  if (!workspaceItems.length) {
    message = 'No profiles or campaigns are available yet. Ask your agent to initialize a profile and campaign, then refresh.';
  } else if (selectedWorkspaceId !== null && selectedWorkspaceId !== undefined) {
    message = 'The dashboard for this workspace could not be loaded. Refresh or choose another workspace below.';
  } else if (activeProfile) {
    message = 'Choose a campaign under ' + pretty(activeProfile) + ' in the header or open a workspace card below to start.';
  } else {
    message = 'Choose a profile and campaign in the header, or open a workspace card below. Nothing loads until you select one.';
  }
  return '<section class="panel"><p class="eyebrow">Workspace required</p><h2>Select a profile and campaign</h2>' +
    '<p class="hint">' + esc(message) + '</p></section>';
}

function renderNoDashboard() {
  if (loadingOverview && !workspaceItems.length) {
    page.innerHTML = '<section class="panel"><p class="hint">Loading profiles and campaigns…</p></section>';
    return;
  }
  page.innerHTML = workspaceOverviewHtml() + (loadingWorkspace || currentView !== 'home' ? selectionPromptHtml() : '');
}

function render() {
  syncChrome();
  if (!selectedWorkspaceId || !db) {
    renderNoDashboard();
    return;
  }
  if (currentView === 'home') {
    if (isMusic()) renderMusicHome();
    else renderSalesHome();
  } else if (currentView === 'leads') {
    if (isMusic()) renderOutlets();
    else renderLeads();
  } else if (currentView === 'deals' && !isMusic()) {
    renderDeals();
  } else if (currentView === 'weekly') {
    renderWeekly();
  } else {
    renderSetup();
  }
}

function actionMeta(account) {
  if (isBlocked(account)) return ['Blocked', 'danger'];
  if (replyWaiting(account)) return ['Reply waiting', 'attention'];
  if (isOverdue(account)) return ['Overdue', 'danger'];
  if (isDrafted(account)) return ['Draft to review', 'attention'];
  if (isReady(account)) return ['Ready to log contact', 'attention'];
  if (account.status === 'review required') return ['Review required', 'attention'];
  if (isDueToday(account)) return ['Due today', 'info'];
  return ['Upcoming', 'muted'];
}

function actionRank(account) {
  if (isBlocked(account)) return 7;
  if (replyWaiting(account)) return 0;
  if (isOverdue(account)) return 1;
  if (isDrafted(account)) return 2;
  if (isReady(account)) return 3;
  if (account.status === 'review required') return 4;
  if (isDueToday(account)) return 5;
  return 6;
}

function scoreNotice(rows) {
  const scores = rows[0]?.scores;
  if (rows.length < 5 || !Object.keys(weights).every(key =>
    Number.isFinite(scores?.[key]) && rows.every(row => row.scores?.[key] === scores[key]))) return '';
  return '<p class="hint"><strong>All ' + rows.length + ' companies share the same evidence breakdown.</strong> ' +
    Object.keys(weights).map(key => pretty(key) + ' ' + scores[key] + '/' + weights[key]).join(' · ') +
    '. Review the sources individually. Email confirmation affects research priority only.</p>';
}

function emailCell(person) {
  if (person.email) return esc(person.email);
  return person.research_email ? esc(person.research_email.email) +
    '<small class="cell-note">Research only</small>' : 'No address on file';
}

function checkCell(person) {
  const preview = person.research_email;
  const day = person.verification ? person.verified_date : preview?.day;
  const label = person.verification ? verificationBadge(person.verification) : esc(preview?.status || 'No saved check');
  return label + (day ? '<small class="cell-note">' + esc(day) + '</small>' : '');
}

function renderSalesHome() {
  const rows = currentLeads();
  const replies = rows.filter(replyWaiting).length;
  const overdue = rows.filter(isOverdue).length;
  const headlineDrafts = rows.filter(isDrafted).length;
  const headlineReady = rows.filter(isReady).length;
  const blocked = rows.filter(account => leadMatchesFilter(account, 'blocked')).length;
  const temperatureCounts = {hot: 0, warm: 0, cold: 0, blocked: 0};
  rows.forEach(account => {
    const value = temperatureOf(account);
    if (value) temperatureCounts[value] += 1;
  });
  const queue = rows.filter(needsAttention).sort((a, b) =>
    actionRank(a) - actionRank(b) ||
    String(a.next_date || '9999').localeCompare(String(b.next_date || '9999')) ||
    a.domain.localeCompare(b.domain));

  let html = '';
  html += '<p class="page-intro">Select a company to review the conversation and record your next step.</p>';
  html += '<div class="summary-grid">' +
    '<button type="button" class="metric-card tone-amber" data-lead-filter="replies"><span class="metric-label">Replies waiting</span><strong class="metric-value">' + replies + '</strong><span class="metric-note">People who replied and need an answer</span></button>' +
    '<button type="button" class="metric-card tone-red" data-lead-filter="overdue"><span class="metric-label">Overdue</span><strong class="metric-value">' + overdue + '</strong><span class="metric-note">Next actions past their due date</span></button>' +
    '<button type="button" class="metric-card" data-lead-filter="drafted"><span class="metric-label">Drafts to review</span><strong class="metric-value">' + headlineDrafts + '</strong><span class="metric-note">Prepared messages waiting for approval</span></button>' +
    '<button type="button" class="metric-card tone-navy" data-lead-filter="ready"><span class="metric-label">Ready to contact</span><strong class="metric-value">' + headlineReady + '</strong><span class="metric-note">Approved and not blocked or owned elsewhere</span></button>' +
    '</div>';

  html += '<section class="panel priority-panel" aria-labelledby="priorityBreakdownTitle">' +
    '<div class="priority-panel-head"><div><p class="eyebrow">Research priority</p>' +
    '<h2 id="priorityBreakdownTitle">Lead temperature</h2></div>' +
    '<p class="hint">Temperature guides research order only. Outreach eligibility is separate: ' +
    headlineReady + ' ready to contact, ' + blocked + ' blocked or guard-held.</p></div>' +
    '<div class="priority-breakdown" role="group" aria-label="Lead temperature counts">' +
    temperatureChip('hot', temperatureCounts.hot, 'hot') +
    temperatureChip('warm', temperatureCounts.warm, 'warm') +
    temperatureChip('cold', temperatureCounts.cold, 'cold') +
    '<span class="priority-divider" aria-hidden="true"></span>' +
    '<span class="priority-group-label">Excluded or closed</span>' +
    temperatureChip('blocked', temperatureCounts.blocked, 'excluded') +
    '</div></section>';

  if (blocked) {
    html += '<div class="callout danger"><div><strong>' + blocked + ' blocked ' + (blocked === 1 ? 'lead' : 'leads') +
      '</strong><p>Blocked, suppressed or ownership-conflicted leads are never counted as ready to contact.</p>' +
      '<div class="button-row"><button type="button" class="secondary small" data-lead-filter="blocked">Review blocked leads</button></div></div></div>';
  }

  html += '<section class="panel" aria-labelledby="homeQueueTitle">' +
    '<div class="panel-head"><div><p class="eyebrow">Your next moves</p><h2 id="homeQueueTitle">Action list</h2><p class="hint">Replies first, then overdue work, drafts, ready contact records and anything due today.</p></div>' +
    '<button type="button" class="ghost" data-go-view="leads">View all leads</button></div>';
  if (queue.length) {
    const queueRows = queue.map(account => {
      const [label, tone] = actionMeta(account);
      const due = account.next_date
        ? '<span' + (isOverdue(account) ? ' class="date-overdue"' : '') + '>' + esc(account.next_date) + '</span>'
        : '<span class="muted">—</span>';
      const next = account.next_action || account.archive_reason || account.loss_reason || 'Open to review';
      const person = contactsOf(account)[0];
      return [badge(label, tone), link(account) + '<small class="cell-note">' + esc(person?.contact || '') + '</small>', esc(next), due, accountStatusBadge(account)];
    });
    html += table(['Priority', 'Company', 'Next action', 'Due', 'Stage'], queueRows, {
      caption: 'Next actions that need attention',
    });
  } else if (rows.length) {
    html += empty('Nothing urgent right now. Open Leads to review all accounts or plan the next step.');
  } else {
    html += '<div class="empty"><p>No leads yet. Start with Setup, then add your first lead or ask your agent to import reviewed research.</p>' +
      '<div class="button-row"><button type="button" class="secondary" data-go-view="setup">Open Setup</button></div></div>';
  }
  html += '</section>';

  const people = rows.flatMap(contactsOf);
  const checks = db.email_checks || {};
  if (rows.length || Object.keys(checks).length) {
    html += '<section class="panel"><h2>Campaign research</h2><p>' +
      rows.length + ' companies · ' + people.length + ' contacts · ' +
      people.filter(person => person.email).length + ' saved work emails</p>';
    if (Object.keys(checks).length) {
      html += '<p class="hint">Past provider checks · ' + esc(checks.valid || 0) + ' valid · ' +
        esc(checks.catch_all || 0) + ' catch-all · ' + esc(checks.other || 0) +
        ' other. Checks can repeat and do not authorize outreach.</p>';
    }
    const research = rows.filter(row => ['hot', 'warm'].includes(temperatureOf(row)) &&
      ['archived', 'monitor', 'researched'].includes(row.status))
      .sort((a, b) => temperatureRank(a) - temperatureRank(b) || b.priority_score - a.priority_score);
    if (research.length) {
      html += scoreNotice(research);
      html += table(['Company', 'Saved contacts', 'Evidence', 'Research priority'], research.map(row => [
        link(row) + '<br>' + accountStatusBadge(row),
        contactsOf(row).map(person => '<strong>' + esc(person.contact) + '</strong> ' + esc(person.role) +
          (person.email || person.research_email ? '<small class="cell-note">' + emailCell(person) + ' · ' + checkCell(person) + '</small>' : '')).join('<br>') || 'No contacts saved',
        esc(row.score) + '/100 · ' + esc(row.fact),
        priorityCell(row),
      ]), {caption: 'Hot and warm companies for further research'});
    }
    html += '</section>';
  }

  page.innerHTML = html;
}

function outletBlocked(outlet) {
  return Boolean(outlet.guard && outlet.guard !== 'clear')
    || ['blocked', 'opted_out'].includes(outlet.status)
    || Boolean(outlet.opted_out);
}

function outletTable(rows) {
  return table(['Outlet', 'Stage', 'Research priority', 'Score', 'Deadline', 'Guard', 'Next action'], rows.map(outlet => {
    const stage = outletBlocked(outlet) && !['blocked', 'opted_out'].includes(outlet.status)
      ? statusBadge('blocked')
      : statusBadge(outlet.status);
    return [
      '<strong>' + esc(outlet.domain) + '</strong>',
      stage,
      priorityCell(outlet),
      esc(outlet.score ?? '—'),
      esc(outlet.deadline || '—'),
      guardBadge(outlet.guard),
      esc(outlet.next_action || '—'),
    ];
  }), {caption: 'Promotion outlets', className: 'outlets-table'});
}

function renderMusicHome() {
  const rows = Array.isArray(db.outlets) ? db.outlets : [];
  const eligible = rows.filter(outlet => outlet.status === 'eligible' && !outletBlocked(outlet)).length;
  const contacted = rows.filter(outlet => outlet.status === 'contacted').length;
  const replies = rows.filter(outlet => outlet.status === 'replied' && !outletBlocked(outlet)).length;
  const dueCount = rows.filter(outlet => !outletBlocked(outlet) && outlet.next_date && outlet.next_date <= db.today).length;
  const queue = rows.filter(outlet => !outletBlocked(outlet)
    && ((outlet.next_date && outlet.next_date <= db.today) || outlet.status === 'eligible'))
    .sort((a, b) => String(a.next_date || '9999').localeCompare(String(b.next_date || '9999')) || (b.score || 0) - (a.score || 0));

  let html = '';
  html += '<p class="page-intro">A clear view of release promotion work. Review outlets, record manual pitches and keep track of follow-ups — nothing sends from this CRM.</p>';
  html += '<div class="summary-grid">' +
    '<button type="button" class="metric-card" data-go-view="leads"><span class="metric-label">Eligible outlets</span><strong class="metric-value">' + eligible + '</strong><span class="metric-note">Eligible and not blocked or opted out</span></button>' +
    '<button type="button" class="metric-card tone-amber" data-go-view="leads"><span class="metric-label">Follow-ups due</span><strong class="metric-value">' + dueCount + '</strong><span class="metric-note">Next actions due today or earlier</span></button>' +
    '<button type="button" class="metric-card tone-navy" data-go-view="leads"><span class="metric-label">Contacted</span><strong class="metric-value">' + contacted + '</strong><span class="metric-note">Outlets where a manual pitch was recorded</span></button>' +
    '<button type="button" class="metric-card tone-red" data-go-view="leads"><span class="metric-label">Replies to review</span><strong class="metric-value">' + replies + '</strong><span class="metric-note">Outlet replies waiting for a human</span></button>' +
    '</div>';

  html += '<section class="panel" aria-labelledby="musicQueueTitle">' +
    '<div class="panel-head"><div><p class="eyebrow">Release promotion</p><h2 id="musicQueueTitle">Next outlet actions</h2><p class="hint">Eligible outlets and anything due today or earlier. Blocked outlets stay listed under Outlets.</p></div>' +
    '<button type="button" class="ghost" data-go-view="leads">View outlets</button></div>' +
    (queue.length ? outletTable(queue) : empty('No outlets ready or due yet. Ask the release skill to review candidates.')) +
    '</section>';
  html += '<section class="panel release-note"><h2>Release workflow</h2><p class="hint">Use the release skill with your agent to review evidence, prepare pitches and record responses. Drafts and manual contacts stay here for review; no send control exists.</p></section>';
  page.innerHTML = html;
}

function renderOutlets() {
  const rows = Array.isArray(db.outlets) ? db.outlets : [];
  page.innerHTML = '<p class="page-intro">All outlets reviewed for this release campaign, including skipped, blocked and closed outlets.</p>' +
    '<section class="panel" aria-labelledby="outletsTitle"><div class="panel-head"><div><p class="eyebrow">Promotion queue</p><h2 id="outletsTitle">Outlets <span class="count-pill">' + rows.length + '</span></h2>' +
    '<p class="hint">Use the release skill to review evidence, prepare pitches and record responses.</p></div></div>' +
    (rows.length ? outletTable(rows) : empty('No outlets here yet. Ask the release skill to review candidates.')) +
    '</section>';
}

function leadMatchesFilter(account, filter) {
  if (filter === 'excluded') return temperatureOf(account) === 'blocked';
  if (filter === 'all') return true;
  if (filter === 'hot' || filter === 'warm' || filter === 'cold') return temperatureOf(account) === filter;
  if (filter === 'attention') return needsAttention(account);
  if (filter === 'replies') return replyWaiting(account);
  if (filter === 'overdue') return isOverdue(account);
  if (filter === 'drafted') return isDrafted(account);
  if (filter === 'ready') return isReady(account);
  if (filter === 'archived') return account.status === 'archived';
  if (filter === 'blocked') {
    return account.status !== 'handed off' && (account.status === 'blocked' || Boolean(account.suppression)
      || (Boolean(account.guard) && account.guard !== 'clear'));
  }
  if (filter === 'handed off') return account.status === 'handed off';
  if (filter === 'closed') return ['closed', 'lost', 'won'].includes(account.status);
  return true;
}

function leadRank(account) {
  if (replyWaiting(account)) return 0;
  if (isOverdue(account)) return 1;
  if (isDrafted(account)) return 2;
  if (isReady(account)) return 3;
  if (account.status === 'review required') return 4;
  if (isBlocked(account)) return 7;
  if (account.status === 'archived') return 9;
  if (['closed', 'lost', 'handed off'].includes(account.status)) return 8;
  return 5;
}

function searchableContactText(item) {
  return [item.contact, item.role, item.email, item.research_email?.email, item.research_email?.status,
    item.verification, item.verified_date, item.source_url].join(' ').toLowerCase();
}

function searchableLeadText(account) {
  const contacts = contactsOf(account).map(searchableContactText).join(' ');
  return [
    account.domain, account.status, account.owner, account.next_action,
    account.fact, account.hypothesis, account.source_url, account.archive_reason,
    account.loss_reason, account.reply, blockReason(account), contacts,
    account.temperature, account.priority_reason, account.priority_action,
  ].join(' ').toLowerCase();
}

function filteredLeads() {
  const query = leadSearch.trim().toLowerCase();
  return currentLeads().filter(account => {
    if (!leadMatchesFilter(account, leadFilter)) return false;
    return !query || searchableLeadText(account).includes(query);
  }).sort((a, b) =>
    leadRank(a) - leadRank(b) ||
    temperatureRank(a) - temperatureRank(b) ||
    (b.priority_score || 0) - (a.priority_score || 0) ||
    a.domain.localeCompare(b.domain));
}

function renderLeadTable() {
  const wrap = $('#leadTable');
  const count = $('#leadCount');
  if (!wrap) return;
  const all = currentLeads();
  const rows = filteredLeads();
  if (count) {
    count.textContent = rows.length === all.length
      ? all.length + (all.length === 1 ? ' lead' : ' leads')
      : 'Showing ' + rows.length + ' of ' + all.length + ' leads';
  }
  if (!rows.length) {
    wrap.innerHTML = '<div class="empty"><p>' + (all.length
      ? 'No leads match your search and filter.'
      : 'No leads yet. Add a lead or ask your agent to import reviewed research.') + '</p>' +
      (all.length ? '<div class="button-row"><button type="button" class="secondary" data-clear-lead-filters>Clear search and filter</button></div>' : '') +
      '</div>';
    return;
  }
  const query = leadSearch.trim().toLowerCase();
  const tableRows = rows.flatMap(account => {
    const contacts = contactsOf(account);
    const matching = query ? contacts.filter(person => searchableContactText(person).includes(query)) : [];
    const reason = blockReason(account);
    const due = account.next_date
      ? '<small class="cell-note' + (isOverdue(account) ? ' date-overdue' : '') + '">Due ' + esc(account.next_date) + '</small>'
      : '';
    const nextAction = '<span class="next-action-cell">' + esc(account.next_action || priorityAction(account) || '—') + due + '</span>';
    const company = '<div class="company-cell">' + link(account) + accountStatusBadge(account) + '</div>';
    const why = reason ? '<span class="reason-tag">' + esc(reason) + '</span>' : '';
    const visible = matching.length ? matching : contacts;
    return (visible.length ? visible : [{}]).map(person => [
      company,
      priorityCell({...account, priority_action:''}),
      esc(person.contact || 'Research needed') + '<small class="cell-note">' + esc(person.role) + '</small>',
      '<span class="email-cell">' + emailCell(person) + '</span>',
      checkCell(person),
      nextAction + why,
    ]);
  });
  wrap.innerHTML = table(['Company', 'Research priority', 'Contact & role', 'Work email', 'Email check', 'Next action'], tableRows, {
    className: 'leads-table',
    caption: 'All leads in this campaign, including archived accounts',
  });
}

function renderLeads() {
  const all = currentLeads();
  const people = all.flatMap(contactsOf);
  const blocked = all.filter(account => leadMatchesFilter(account,'blocked')).length;
  const inactive = all.filter(account => isTerminal(account) && !leadMatchesFilter(account,'blocked')).length;
  const open = all.length - inactive - blocked;
  const options = LEAD_FILTERS.map(([value, label]) =>
    '<option value="' + esc(value) + '"' + (leadFilter === value ? ' selected' : '') + '>' + esc(label) + '</option>').join('');
  page.innerHTML =
    '<section class="panel" aria-labelledby="leadsTitle">' +
    '<div class="panel-head leads-toolbar"><div><h2 id="leadsTitle">All leads <span class="count-pill">' + all.length + '</span></h2>' +
    '<p class="hint">' + people.length + ' contacts · ' + people.filter(p => p.email || p.research_email).length +
    ' with addresses · ' + open + ' open · ' + blocked + ' blocked · ' + inactive + ' archived, closed or handed off</p></div>' +
    '<div class="toolbar-controls">' +
    '<label><span class="sr-only">Search leads</span><input id="leadSearch" type="search" placeholder="Search company, person, email…" value="' + esc(leadSearch) + '"></label>' +
    '<label><span class="sr-only">Filter leads</span><select id="leadFilter">' + options + '</select></label>' +
    '<span id="leadCount" class="result-count" aria-live="polite"></span>' +
    '<button type="button" class="secondary small" id="exportExcel"' + (all.length ? '' : ' disabled') + '>Export all to Excel</button>' +
    '</div></div>' + scoreNotice(all) +
    (db.email_warning ? '<p class="hint">' + esc(db.email_warning) + '</p>' : '') +
    '<div id="leadTable"></div></section>';
  renderLeadTable();
}

function formatMoney(amount) {
  return amount == null ? 'Unset' : Number(amount).toLocaleString('en-IN', {style: 'currency', currency: 'INR'});
}

function financeHtml(finance) {
  const f = finance || {};
  const items = [
    ['Target', formatMoney(f.target_inr)],
    ['Agreed fees', formatMoney(f.agreed_fees_inr)],
    ['Collected', formatMoney(f.cash_collected_inr)],
    ['Direct costs', formatMoney(f.direct_costs_inr)],
    ['Contribution', formatMoney(f.contribution_inr)],
    ['Hours', f.hours == null ? '—' : String(f.hours)],
    ['Per hour', f.contribution_per_hour_inr == null ? 'Unavailable' : formatMoney(f.contribution_per_hour_inr)],
  ];
  return '<section class="panel" aria-labelledby="financeTitle"><div class="panel-head"><div><p class="eyebrow">Finance</p>' +
    '<h2 id="financeTitle">Monthly review · ' + esc(f.month || '') + '</h2></div><span class="badge muted">INR</span></div>' +
    '<div class="finance-grid">' + items.map(([label, value]) =>
      '<div class="finance-item"><span>' + esc(label) + '</span><strong>' + esc(value) + '</strong></div>').join('') + '</div>' +
    '<div class="finance-foot"><span>Pending royalties <b>' + esc(formatMoney(f.pending_royalties_inr)) +
    '</b></span><span>Performance income <b>' + esc(formatMoney(f.net_performance_income_inr)) + '</b></span></div></section>';
}

function renderWeekly() {
  const weekly = db.weekly || {};
  const rate = value => value == null ? '—' : (Number(value) * 100).toFixed(1) + '%';
  const usd = value => value == null ? '—' : '$' + Number(value).toFixed(4);
  let html = '<p class="page-intro">Counts sit beside rates so small samples stay honest. ' +
    (isMusic() ? 'Finance and channel results for this release.' : 'Finance, first-contact cohorts and the next evidence-backed change.') + '</p>';
  html += financeHtml(weekly.finance);

  if (isMusic()) {
    const channels = weekly.channels || [];
    html += '<section class="panel" aria-labelledby="channelsTitle"><div class="panel-head"><div><p class="eyebrow">Release channels</p><h2 id="channelsTitle">Channel results</h2>' +
      '<p class="hint">Visits, store clicks and confirmed purchases are counted separately.</p></div></div>' +
      (channels.length
        ? table(['Channel', 'Visits', 'Store clicks', 'Confirmed purchases'], channels.map(item => [
          esc(item.channel), esc(item.visits), esc(item.store_clicks), esc(item.confirmed_purchases),
        ]), {caption: 'Release channel performance'})
        : empty('No channel metrics recorded.')) +
      '</section>';
    page.innerHTML = html;
    return;
  }

  const groups = weekly.groups || [];
  html += '<section class="panel" aria-labelledby="cohortsTitle"><div class="panel-head"><div><p class="eyebrow">First-contact cohorts</p><h2 id="cohortsTitle">What is working</h2>' +
    '<p class="hint">Grouped by first-contact week and signal.</p></div></div>' +
    (groups.length
      ? table(['Week', 'Signal', 'Contacted', 'Delivered', 'Positive', 'Meetings', 'Opportunities', 'Proposals', 'Wins', 'Spend', 'Per meeting'],
        groups.map(group => [
          esc(group.week), esc(group.signal_type), esc(group.contacted), esc(group.delivered),
          esc(group.positive) + ' · ' + rate(group.positive_rate),
          esc(group.meetings) + ' · ' + rate(group.meeting_rate),
          esc(group.opportunities), esc(group.proposals), esc(group.wins),
          usd(group.spend_usd), usd(group.cost_per_meeting),
        ]), {caption: 'First-contact cohorts by week and signal'})
      : empty('No first contacts recorded.')) +
    '</section>';

  const overdue = weekly.overdue || [];
  const objections = Object.entries(weekly.objections || {});
  html += '<div class="two-col">' +
    '<section class="panel" aria-labelledby="overdueTitle"><h2 id="overdueTitle">Overdue</h2>' +
    (overdue.length
      ? '<div class="chip-list">' + overdue.map(domain =>
        '<button type="button" data-account="' + esc(domain) + '">' + esc(domain) + '</button>').join('') + '</div>'
      : '<p class="empty-inline">Nothing overdue.</p>') +
    '</section>' +
    '<section class="panel" aria-labelledby="objectionsTitle"><h2 id="objectionsTitle">Common objections</h2>' +
    (objections.length
      ? '<ul class="objection-list">' + objections.map(([label, count]) =>
        '<li><span>' + esc(label) + '</span><b>× ' + esc(count) + '</b></li>').join('') + '</ul>'
      : '<p class="empty-inline">No objections recorded.</p>') +
    '</section></div>';

  html += '<section class="panel recommendation" aria-labelledby="recommendationTitle">' +
    '<p class="eyebrow">Next week</p><h2 id="recommendationTitle">One evidence-backed change</h2>' +
    '<p class="recommendation-text">' + esc(weekly.recommendation || 'No recommendation yet.') + '</p></section>';
  page.innerHTML = html;
}

function renderSetup() {
  const music = isMusic();
  const keys = music ? ['owner', 'sender', 'signature', 'offer'] : ['owner', 'sender', 'signature', 'calendar', 'offer'];
  const labels = {owner: 'Owner', sender: 'Sender email', signature: 'Signature', calendar: 'Calendar link', offer: 'Offer'};
  const configFields = keys.map(key => {
    const value = db.config && db.config[key] != null ? db.config[key] : '';
    return field(key, labels[key] || key, key === 'calendar' ? 'url' : 'text', value);
  }).join('');
  const proof = db.config && Array.isArray(db.config.proof) ? db.config.proof : [];

  let html = '<p class="page-intro">Keep the sender identity and offer used in drafts clear. Changes save only when you press Save changes.</p>' +
    '<div class="setup-grid">' +
    '<section class="panel" aria-labelledby="identityTitle"><p class="eyebrow">Identity</p><h2 id="identityTitle">Campaign identity</h2>' +
    '<p class="hint">Approved proof, targeting and buyer criteria are managed with your agent.</p>' +
    form('configure', 'Save changes', configFields) +
    '</section>' +
    '<section class="panel" aria-labelledby="claimsTitle"><p class="eyebrow">Proof</p><h2 id="claimsTitle">Approved claims</h2>' +
    (proof.length
      ? '<ul class="proof-list">' + proof.map(item => '<li>' + esc(item) + '</li>').join('') + '</ul>'
      : '<p class="empty-inline">No approved claims yet. Ask the setup skill to add reviewed proof and source links.</p>') +
    '<p class="hint">Drafts never send from here. Copy a draft and send it manually only after review.</p>' +
    '</section></div>';

  if (music) {
    html += '<section class="panel release-note" aria-labelledby="releaseSetupTitle"><h2 id="releaseSetupTitle">Release campaigns</h2>' +
      '<p class="hint">Music campaigns follow the release workflow. Use the release skill with your agent to prepare releases, outlets and pitches.</p></section>';
  } else {
    html += '<section class="panel" aria-labelledby="campaignsTitle"><div class="panel-head"><div><p class="eyebrow">Campaigns</p>' +
      '<h2 id="campaignsTitle">Campaigns in this profile</h2>' +
      '<p class="hint">Choose a campaign here or in the workspace picker to open it in this dashboard.</p></div>' +
      '<button type="button" class="secondary" data-open-new-campaign>+ New campaign</button></div>' +
      campaignListHtml(false) + '</section>';
  }
  page.innerHTML = html;
}

function field(key, label = key, type = 'text', value = '', optional = false) {
  const required = optional ? '' : ' required';
  let input;
  if (Array.isArray(type)) {
    const options = type.map(item => {
      const selected = String(item) === String(value ?? '') ? ' selected' : '';
      return '<option value="' + esc(item) + '"' + selected + '>' + esc(item) + '</option>';
    }).join('');
    input = '<select name="' + esc(key) + '"' + required + '><option value="">Choose…</option>' + options + '</select>';
  } else {
    const extra = type === 'number' ? ' min="0" step="any"' : '';
    input = '<input type="' + esc(type) + '" name="' + esc(key) + '" value="' + esc(value ?? '') + '"' + extra + required + '>';
  }
  return '<label>' + esc(String(label).replaceAll('_', ' ')) + input + '</label>';
}

function form(action, button, fields) {
  return '<form data-action="' + esc(action) + '">' + fields + '<button type="submit" class="primary">' + esc(button) + '</button></form>';
}

function actionPanel(title, hint, action, button, fields) {
  return '<section class="action-panel"><h3>' + esc(title) + '</h3>' +
    (hint ? '<p class="hint">' + esc(hint) + '</p>' : '') +
    form(action, button, fields) + '</section>';
}

function drawer(title, html) {
  $('#title').textContent = title;
  $('#problem').textContent = '';
  $('#detail').innerHTML = html;
  if (!dialog.open) dialog.showModal();
  dialog.scrollTop = 0;
}

$('#add').onclick = () => {
  if (!db || isMusic()) return;
  selected = null;
  const scoreFields = Object.entries(weights).map(([key, weight]) =>
    '<div class="pair">' + field(key, pretty(key) + ' score', [0, weight / 2, weight]) +
    field(key + '_reason', 'Reason') + '</div>').join('');
  const fields = field('domain', 'Company domain') +
    field('source_url', 'Source URL', 'url') +
    field('signal_date', 'Signal date', 'date') +
    field('signal_type', 'Signal type') +
    field('fact', 'Observed fact') +
    field('hypothesis', 'Hypothesis') +
    '<h3>Qualification</h3>' + scoreFields +
    field('exclusion', 'Disqualifier (optional)', 'text', '', true);
  drawer('Add lead', '<p class="hint">Add one reviewed account. This records research and qualification; it does not contact anyone.</p>' +
    form('import', 'Save lead', fields));
};

function show(domain) {
  const account = currentLeads().find(item => item.domain === domain) ||
    ((db && db.accounts) || []).find(item => item.domain === domain);
  if (!account) return dialog.close();
  selected = domain;
  const status = account.status || 'unknown';
  const draft = account.draft;
  const reason = blockReason(account);
  const contacts = contactsOf(account);
  const history = Array.isArray(account.history) ? account.history : [];
  const scores = account.scores || {};
  const reasons = account.reasons || {};
  const temperature = temperatureBadge(account);
  const reasonPriority = priorityReason(account);
  const actionPriority = priorityAction(account);
  let html = '<div class="detail-topline"><div class="detail-badges">' + accountStatusBadge(account) +
    (temperature ? temperature : '') + '</div>' +
    (account.owner ? '<span class="owner-line">Owner · ' + esc(account.owner) + '</span>' : '') + '</div>';

  html += '<div class="detail-callout"><p class="eyebrow">Next action</p><p class="detail-next">' +
    esc(account.next_action || account.archive_reason || account.loss_reason || 'No next action set') + '</p>' +
    (account.next_date
      ? '<p><small>Due <span' + (isOverdue(account) ? ' class="date-overdue"' : '') + '>' + esc(account.next_date) + '</span></small></p>'
      : '') +
    '</div>';

  if (temperature || reasonPriority || actionPriority) {
    html += '<section class="detail-section priority-section"><h3>Research priority ' +
      (temperature || '') + '</h3><dl class="facts">' +
      (reasonPriority ? '<div><dt>Priority reason</dt><dd>' + esc(reasonPriority) + '</dd></div>' : '') +
      (actionPriority ? '<div><dt>Practical next step</dt><dd>' + esc(actionPriority) + '</dd></div>' : '') +
      '</dl></section>';
  }

  if (reason) {
    html += '<div class="callout danger"><div><strong>Why this lead is blocked</strong><p>' + esc(reason) + '</p></div></div>';
  }

  html += '<section class="detail-section"><h3>Contact</h3>';
  if (contacts.length) {
    html += contacts.map(contact => '<article class="contact-card">' +
      '<div class="contact-head"><strong>' + esc(contact.contact || 'Unnamed contact') + '</strong>' +
      verificationBadge(contact.verification) + '</div>' +
      '<dl class="facts">' +
      '<div><dt>Role</dt><dd>' + esc(contact.role || '—') + '</dd></div>' +
      '<div><dt>Work email</dt><dd class="break">' + emailCell(contact) + '</dd></div>' +
      '<div><dt>Verification</dt><dd>' + checkCell(contact) + '</dd></div>' +
      '<div><dt>Source</dt><dd class="break">' + esc(contact.source_url || '—') + '</dd></div>' +
      '</dl></article>').join('');
  } else {
    html += '<p class="empty-inline">Ask your agent to find the buyer and verify their work email.</p>';
  }
  html += '</section>';

  html += '<section class="detail-section"><h3>Evidence · ' + esc(account.score ?? '—') + '/100</h3>' +
    '<dl class="facts">' +
    '<div><dt>Signal</dt><dd>' + esc(account.signal_type || '—') + ' · ' + esc(account.signal_date || '—') + '</dd></div>' +
    '<div><dt>Observed fact</dt><dd>' + esc(account.fact || '—') + '</dd></div>' +
    '<div><dt>Hypothesis</dt><dd>' + esc(account.hypothesis || '—') + '</dd></div>' +
    '<div><dt>Source</dt><dd class="break">' + esc(account.source_url || '—') + '</dd></div>' +
    (Array.isArray(account.disqualifiers) && account.disqualifiers.length
      ? '<div><dt>Disqualifiers</dt><dd>' + account.disqualifiers.map(esc).join('; ') + '</dd></div>'
      : '') +
    '</dl>' +
    '<details class="score-details"><summary>Score breakdown</summary>' +
    Object.keys(weights).map(key => '<div class="score-row"><span>' + esc(pretty(key)) + '</span><b>+' +
      esc(scores[key] ?? 0) + '</b><p>' + esc(reasons[key] || '—') + '</p></div>').join('') +
    '</details>' +
    '<details class="history-details"><summary>Activity history (' + history.length + ')</summary>' +
    (history.length
      ? '<ol class="timeline">' + history.map(item => '<li><span>' + esc(item.date || '') + '</span><p>' +
        esc(pretty(item.event || 'event')) + (item.notes ? ' — ' + esc(item.notes) : '') + '</p></li>').join('') + '</ol>'
      : '<p class="empty-inline">No activity recorded yet.</p>') +
    '</details></section>';

  if (draft) {
    html += '<section class="detail-section draft-section"><h3>Draft preview ' + badge('Not sent', 'muted') + '</h3>' +
      '<p class="draft-meta"><b>From</b> ' + esc(draft.sender || '—') + ' → ' + esc(draft.recipient || '—') + '</p>' +
      '<p class="draft-meta"><b>Subject</b> ' + esc(draft.subject || '—') + '</p>' +
      '<pre>' + esc(draft.body || '') + '</pre>' +
      '<dl class="facts">' +
      '<div><dt>Opening question</dt><dd>' + esc(draft.question || '—') + '</dd></div>' +
      '<div><dt>Alternative opening</dt><dd>' + esc(draft.alternative || '—') + '</dd></div>' +
      '<div><dt>Next step</dt><dd>' + esc(draft.ask || '—') + '</dd></div>' +
      '<div><dt>Approved proof</dt><dd>' + esc(draft.proof || '—') + '</dd></div>' +
      '<div><dt>Proof source</dt><dd class="break">' + esc(draft.proof_source || '—') + '</dd></div>' +
      '</dl></section>';
  }

  if (isBlocked(account)) {
    html += '<p class="empty-actions">Actions are disabled while this lead is suppressed, handed off, blocked or owned by another campaign.</p>' +
      '<p class="drawer-footnote">No messages are sent from this CRM.</p>';
    return drawer(domain, html);
  }

  if (account.can_qualify) {
    html += actionPanel('Qualify this lead', 'Confirm ownership, evidence and fit before enriching the account.',
      'qualify', 'Qualify lead', field('review', 'Decision note'));
  }

  if (['replied', 'discovery held', 'opportunity', 'proposal', 'won', 'later', 'monitor'].includes(status)) {
    html += actionPanel('Log work and set next action', 'Record what happened and when to follow up.',
      'task', 'Save next action',
      field('notes', 'Notes') + field('next_action', 'Next action') + field('next_date', 'Next date', 'date') +
      (status === 'replied' ? field('answered', 'I handled this reply', 'checkbox', 'yes') : ''));
  }

  if (status === 'qualified') {
    html += actionPanel('Record buyer and email verification', 'Enter details confirmed against the account domain.',
      'verify', 'Save verification',
      field('contact', 'Person') + field('role', 'Role') +
      field('email', 'Work email', 'email') +
      field('verification', 'Verification result', ['valid', 'unknown', 'catch_all', 'invalid', 'uncertain', 'accept_all']) +
      field('verified_date', 'Verified date', 'date'));
  }

  const proof = db.config && Array.isArray(db.config.proof) ? db.config.proof : [];
  if (['verified', 'drafted', 'ready'].includes(status) ||
      (status === 'contacted' && account.next_date && account.next_date <= db.today)) {
    html += proof.length
      ? actionPanel('Prepare a draft', 'The CRM builds the message from your configured identity and links. It never sends.',
        'draft', 'Prepare draft',
        field('proof', 'Approved claim', proof, draft ? draft.proof : '') +
        field('question', 'Opening question', 'text', draft ? draft.question : '') +
        field('alternative', 'Alternative question', 'text', draft ? draft.alternative : '') +
        field('ask', 'Next step', 'text', draft ? draft.ask : ''))
      : '<p class="empty-actions">Add approved proof in Setup or with your agent before drafting.</p>';
  }

  if (Array.isArray(db.pause) && db.pause.length) {
    html += '<div class="callout warning"><div><strong>Outreach paused</strong><p>' +
      db.pause.map(esc).join(' · ') + '</p><small>Resolve these before approving or recording manual contact.</small></div></div>';
  } else if (status === 'drafted') {
    html += actionPanel('Review and approve draft', 'Approve only after checking recipient, evidence, sender, links and market rules.',
      'approve', 'Approve draft', field('reviewed', 'I reviewed the latest draft', 'checkbox', 'yes'));
  } else if (isReady(account)) {
    html += actionPanel('Record manual contact', 'Use this only after you actually contacted the buyer outside the CRM.',
      'contacted', 'Record manual contact', field('delivered', 'Delivery confirmed', ['Yes', 'No']));
  }

  const choices = {
    contacted: ['discovery held'],
    replied: ['discovery held', 'lost', 'later'],
    later: ['discovery held', 'lost'],
    'discovery held': ['opportunity', 'lost', 'later'],
    opportunity: ['proposal', 'lost', 'later'],
    proposal: ['won', 'lost', 'later'],
  }[status];
  if (choices) {
    html += actionPanel('Update stage', 'Move the opportunity forward using the next step agreed with the buyer.',
      'stage', 'Update stage',
      field('status', 'Stage', choices) + field('notes', 'Notes') +
      field('next_action', 'Next action unless lost', 'text', '', true) +
      field('next_date', 'Next date unless lost', 'date', '', true) +
      field('loss_reason', 'Reason if lost', 'text', '', true) +
      field('expected_value', 'Expected value', 'number', account.expected_value ?? ''));
  }

  if (account.touches && !['won', 'lost', 'closed', 'handed off'].includes(status)) {
    html += actionPanel('Close for handoff', 'Requires buyer agreement and a receiving campaign. The original campaign is closed as handed off.',
      'handoff', 'Close for handoff',
      field('to_profile', 'Receiving profile') + field('to_campaign', 'Receiving campaign') +
      field('agreed', 'Buyer agreed to handoff', 'checkbox', 'yes'));
  }

  const kinds = account.touches && ['contacted', 'ready', 'drafted', 'replied', 'later', 'review required'].includes(status)
    ? ['interested', 'information', 'wrong person', 'later', 'no', 'out of office']
    : [];
  html += actionPanel('Record a reply or opt-out', 'Log a response received outside the CRM. Opt-out and bounce suppress future outreach.',
    'reply', 'Save response',
    field('kind', 'Response', [...kinds, 'opt-out', 'bounce']) +
    field('date', 'Return date for later or out of office', 'date', '', true) +
    field('objection', 'Objection (optional)', 'text', '', true));
  html += '<p class="drawer-footnote">No messages are sent from this CRM. Manual contact and replies are recorded only after they happen.</p>';
  drawer(domain, html);
}

function openCampaignDialog() {
  if (!db || isMusic()) return;
  resetCampaignForm();
  $('#campaignList').innerHTML = campaignListHtml(true);
  if (!campaignDialog.open) campaignDialog.showModal();
}

function cleanCampaignInput(value) {
  return String(value || '').toLowerCase()
    .replace(/[^a-z0-9-]+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-+/, '');
}

async function copyPrompt(text, button) {
  if (!text) return;
  const original = button.textContent;
  try {
    await navigator.clipboard.writeText(text);
    button.textContent = 'Copied';
  } catch (error) {
    button.textContent = 'Select prompt to copy';
    return;
  }
  setTimeout(() => {
    if (button.isConnected) button.textContent = original;
  }, 1600);
}

async function refresh() {
  if (busy) return;
  const wasDialogOpen = dialog.open;
  const detailDomain = selected;
  if (selectedWorkspaceId === null || selectedWorkspaceId === undefined) {
    const seq = ++navSeq;
    loadingOverview = true;
    setNotice('Loading workspace…');
    $('#error').textContent = '';
    render();
    try {
      const workspaceResult = await api('workspace', {});
      if (seq !== navSeq) return;
      loadingOverview = false;
      applyWorkspaceResponse(workspaceResult, {preserveSelection: false});
      renderWorkspacePicker();
      render();
      setNotice('');
    } catch (error) {
      if (seq !== navSeq) return;
      loadingOverview = false;
      render();
      setNotice('');
      $('#error').textContent = error.message + ' Refresh before making changes.';
    }
    return;
  }
  const epoch = selectionEpoch;
  const wsId = selectedWorkspaceId;
  const ok = await refreshAll({workspaceId: wsId, epoch});
  if (epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(wsId)) return;
  if (ok) {
    if (wasDialogOpen && detailDomain) {
      if (currentLeads().some(item => item.domain === detailDomain)) show(detailDomain);
      else dialog.close();
    } else if (wasDialogOpen) {
      dialog.close();
    }
    if (campaignDialog.open) $('#campaignList').innerHTML = campaignListHtml(true);
  } else if (dialog.open) {
    dialog.close();
  }
}

$('#refresh').onclick = refresh;
$('#close').onclick = () => dialog.close();
$('#newCampaign').onclick = openCampaignDialog;
$('#closeCampaign').onclick = () => campaignDialog.close();
$('#newCampaignAgain').onclick = () => {
  resetCampaignForm();
  const nameInput = $('#campaignNameInput');
  if (nameInput) nameInput.focus();
};
$('#openCreatedCampaign').onclick = () => {
  const workspace = findWorkspace(lastCreatedWorkspaceKey);
  if (!workspace) {
    $('#campaignProblem').textContent = 'That campaign is not listed yet. Close this dialog and refresh the workspace.';
    return;
  }
  campaignDialog.close();
  selectWorkspace(workspace.id);
};

dialog.addEventListener('click', event => {
  if (event.target === dialog) dialog.close();
});

campaignDialog.addEventListener('click', event => {
  if (event.target === campaignDialog) {
    campaignDialog.close();
    return;
  }
  const openWorkspace = event.target.closest('[data-open-workspace]');
  if (openWorkspace) {
    const workspace = findWorkspace(openWorkspace.dataset.openWorkspace);
    if (workspace) {
      campaignDialog.close();
      selectWorkspace(workspace.id);
    }
    return;
  }
  const copy = event.target.closest('[data-copy-prompt]');
  if (copy) copyPrompt(copy.dataset.copyPrompt, copy);
});

$('#allWorkspaces').addEventListener('click', () => {
  currentView = 'home';
  clearWorkspaceSelection({clearProfile:true});
});

$('#profileSelect').addEventListener('change', event => {
  const profile = event.target.value;
  activeProfile = profile;
  const current = currentWorkspace();
  if (!profile) {
    clearWorkspaceSelection({clearProfile: true});
    return;
  }
  if (current && String(current.profile || '') !== profile) {
    clearWorkspaceSelection();
    return;
  }
  renderWorkspacePicker();
  if (!db) render();
});

$('#campaignSelect').addEventListener('change', event => {
  const key = event.target.value;
  if (!key) {
    if (selectedWorkspaceId !== null && selectedWorkspaceId !== undefined) {
      clearWorkspaceSelection();
    } else {
      renderWorkspacePicker();
    }
    return;
  }
  const workspace = findWorkspace(key);
  if (workspace) selectWorkspace(workspace.id);
});

$('#nav').addEventListener('click', event => {
  const button = event.target.closest('button[data-view]');
  if (!button || button.hidden) return;
  currentView = button.dataset.view;
  render();
});

page.addEventListener('input', event => {
  if (event.target.id === 'leadSearch') {
    leadSearch = event.target.value;
    renderLeadTable();
  }
});

page.addEventListener('change', event => {
  if (event.target.id === 'leadFilter') {
    leadFilter = event.target.value;
    renderLeadTable();
  }
});

page.addEventListener('click', async event => {
  const download = event.target.closest('#exportExcel');
  if (download) {
    const filename = db.campaign + '-leads-' + db.today + '.xlsx';
    download.disabled = true;
    try {
      const file = await api('excel');
      const link = document.createElement('a');
      link.href = URL.createObjectURL(file);
      link.download = filename;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    } catch (error) {
      $('#error').textContent = error.message;
    } finally {
      download.disabled = false;
    }
    return;
  }
  const selectWorkspaceButton = event.target.closest('[data-select-workspace]');
  if (selectWorkspaceButton) {
    const workspace = findWorkspace(selectWorkspaceButton.dataset.selectWorkspace);
    if (workspace) selectWorkspace(workspace.id);
    return;
  }
  const openWorkspace = event.target.closest('[data-open-workspace]');
  if (openWorkspace) {
    const workspace = findWorkspace(openWorkspace.dataset.openWorkspace);
    if (workspace) selectWorkspace(workspace.id);
    return;
  }
  const copy = event.target.closest('[data-copy-prompt]');
  if (copy) {
    copyPrompt(copy.dataset.copyPrompt, copy);
    return;
  }
  const clear = event.target.closest('[data-clear-lead-filters]');
  if (clear) {
    leadSearch = '';
    leadFilter = 'all';
    const search = $('#leadSearch');
    const filter = $('#leadFilter');
    if (search) search.value = '';
    if (filter) filter.value = 'all';
    renderLeadTable();
    return;
  }
  const account = event.target.closest('[data-account]');
  if (account) {
    show(account.dataset.account);
    return;
  }
  const openNew = event.target.closest('[data-open-new-campaign]');
  if (openNew) {
    openCampaignDialog();
    return;
  }
  const filter = event.target.closest('[data-lead-filter]');
  if (filter) {
    leadFilter = filter.dataset.leadFilter;
    leadSearch = '';
    currentView = 'leads';
    render();
    return;
  }
  const go = event.target.closest('[data-go-view]');
  if (go) {
    currentView = go.dataset.goView;
    render();
  }
});

const campaignNameInput = $('#campaignNameInput');
campaignNameInput.addEventListener('input', () => {
  const cleaned = cleanCampaignInput(campaignNameInput.value);
  if (cleaned === campaignNameInput.value) return;
  const position = Math.min(campaignNameInput.selectionStart || cleaned.length, cleaned.length);
  campaignNameInput.value = cleaned;
  campaignNameInput.setSelectionRange(position, position);
});

$('#campaignForm').addEventListener('submit', async event => {
  event.preventDefault();
  if (busy) return;
  const form = event.target;
  const formData = new FormData(form);
  const problem = $('#campaignProblem');
  problem.textContent = '';
  const campaign = cleanCampaignInput(formData.get('campaign')).replace(/-+$/, '');
  const offer = String(formData.get('offer') || '').trim();
  const target = String(formData.get('target') || '').trim();
  const buyers = String(formData.get('buyers') || '').split(/\r?\n/).map(item => item.trim()).filter(Boolean);
  if (!/^[a-z][a-z0-9-]{0,62}$/.test(campaign)) {
    problem.textContent = 'Use a campaign name starting with a letter, with lowercase letters, numbers and hyphens.';
    return;
  }
  if (!offer || !target) {
    problem.textContent = 'Enter what you sell and who it is for.';
    return;
  }
  if (!buyers.length) {
    problem.textContent = 'Enter at least one buyer role, one per line.';
    return;
  }
  if (selectedWorkspaceId === null || selectedWorkspaceId === undefined) {
    problem.textContent = 'Select a workspace before creating a campaign.';
    return;
  }
  const wsId = selectedWorkspaceId;
  const epoch = selectionEpoch;
  const profile = (currentWorkspace() && currentWorkspace().profile) || (db && db.profile) || '';
  busy = true;
  const submit = form.querySelector('button[type="submit"]');
  if (submit) submit.disabled = true;
  try {
    const result = await api('create_campaign', {
      workspace_id: wsId, campaign, offer, target, buyers,
    });
    if (epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(wsId)) return;
    const newName = (result && result.campaign) || campaign;
    const refreshed = await refreshAll({
      workspaceId: wsId,
      epoch,
      notice: 'Campaign "' + newName + '" created. Open it from the workspace picker or the button below.',
    });
    if (epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(wsId)) return;
    let newWorkspace = null;
    if (result && result.workspace_id !== undefined && result.workspace_id !== null) {
      newWorkspace = findWorkspace(result.workspace_id);
    }
    if (!newWorkspace) newWorkspace = findWorkspaceByProfileCampaign(profile, newName);
    if (!newWorkspace) newWorkspace = workspaceItems.find(item => String(item.campaign || '') === newName) || null;
    lastCreatedWorkspaceKey = newWorkspace ? workspaceKey(newWorkspace.id) : '';
    form.hidden = true;
    $('#campaignSuccess').hidden = false;
    $('#createdCampaignName').textContent = newName;
    $('#openCreatedCampaign').disabled = !newWorkspace;
    if (!newWorkspace) {
      problem.textContent = 'Campaign created, but it is not listed in the workspace yet. Refresh to load it.';
    } else if (!refreshed) {
      problem.textContent = 'Campaign created, but the dashboard could not refresh. Use Refresh to load it.';
    }
    $('#campaignList').innerHTML = campaignListHtml(true);
    if (refreshed) setNotice('Campaign "' + newName + '" created. Open it from the workspace picker or Open campaign.');
  } catch (error) {
    if (epoch === selectionEpoch) problem.textContent = error.message;
  } finally {
    busy = false;
    if (submit && submit.isConnected) submit.disabled = false;
  }
});

document.addEventListener('submit', async event => {
  if (!event.target.matches('form[data-action]')) return;
  event.preventDefault();
  if (busy) return;
  if (selectedWorkspaceId === null || selectedWorkspaceId === undefined) return;
  const form = event.target;
  const action = form.dataset.action;
  const wsId = selectedWorkspaceId;
  const epoch = selectionEpoch;
  const data = Object.fromEntries([...new FormData(form)].filter(([, value]) => value !== ''));
  data.workspace_id = wsId;
  const message = dialog.open ? $('#problem') : $('#error');
  if (dialog.open && selected) data.domain = selected;
  if (['approve', 'contacted'].includes(action)) {
    const account = currentLeads().find(item => item.domain === selected) ||
      ((db && db.accounts) || []).find(item => item.domain === selected);
    if (account) data.draft_id = account.draft_id;
  }
  if (action === 'contacted') {
    if (!confirm('Confirm you already contacted ' + selected + ' manually today. This only records the event.')) return;
    data.delivered = data.delivered === 'Yes';
  }
  if (action === 'reply' && ['bounce', 'opt-out'].includes(data.kind)) {
    if (!confirm('Block outreach across profiles?')) return;
  }
  if (action === 'approve') data.reviewed = true;
  if (data.answered) data.answered = true;
  if (action === 'handoff') data.agreed = true;
  if (action === 'stage') {
    if ('expected_value' in data) data.expected_value = Number(data.expected_value);
    else delete data.expected_value;
  }
  if (action === 'import') {
    data.scores = {};
    data.reasons = {};
    for (const key in weights) {
      data.scores[key] = Number(data[key]);
      data.reasons[key] = data[key + '_reason'];
      delete data[key];
      delete data[key + '_reason'];
    }
    data.disqualifiers = data.exclusion ? [data.exclusion] : [];
    delete data.exclusion;
    delete data.workspace_id;
  }
  busy = true;
  message.textContent = 'Saving…';
  const submit = form.querySelector('button[type="submit"]');
  if (submit) submit.disabled = true;
  try {
    const payload = action === 'import'
      ? {workspace_id: wsId, rows: [data]}
      : data;
    const result = await api(action, payload);
    if (epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(wsId)) return;
    let domain = null;
    if (action === 'import') {
      domain = Array.isArray(result) && result[0] ? result[0].domain : null;
    } else {
      domain = data.domain;
    }
    const refreshed = await refreshAll({workspaceId: wsId, epoch, notice: 'Changes saved.'});
    if (epoch !== selectionEpoch || workspaceKey(selectedWorkspaceId) !== workspaceKey(wsId)) return;
    if (refreshed && db && domain) {
      show(domain);
    } else if (!refreshed) {
      if (dialog.open) dialog.close();
    } else if (db && action !== 'configure') {
      if (dialog.open) dialog.close();
    }
  } catch (error) {
    if (epoch === selectionEpoch) message.textContent = error.message;
  } finally {
    busy = false;
    if (submit && submit.isConnected) submit.disabled = false;
  }
});

boot();
