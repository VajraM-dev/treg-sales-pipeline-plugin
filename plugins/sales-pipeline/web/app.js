'use strict';
const $ = s => document.querySelector(s);
const dialog = $('dialog');
const page = $('#page');
const esc = value => String(value ?? '').replace(/[&<>"']/g, c => '&#' + c.charCodeAt(0) + ';');
const token = location.hash.slice(1) || sessionStorage.getItem('pipeline');
history.replaceState(null, '', location.pathname);
if (token) sessionStorage.setItem('pipeline', token);

let db, selected, busy = false;
async function api(action, data = {}) {
  if (!token) throw Error('Open the private link printed by serve.');
  const response = await fetch('/api/' + action, {
    method: 'POST', headers: {'Content-Type':'application/json', Authorization:'Bearer ' + token},
    body: JSON.stringify(data)
  });
  const result = await response.json();
  if (!response.ok) throw Error(result.error || 'Request failed');
  return result;
}
async function refresh() {
  $('#notice').textContent = 'Loading…';
  $('#error').textContent = '';
  try {
    db = await api('dashboard');
    $('#profile').textContent = db.profile;
    $('#campaign').textContent = db.campaign;
    render();
    $('#add').disabled = false;
    $('#add').hidden = !!db.outlets;
    $('nav button:nth-child(2)').textContent = db.outlets ? 'Outlets' : 'Deals';
  } catch (error) {
    db = null;
    page.replaceChildren();
    $('#add').disabled = true;
    $('#notice').textContent = '';
    $('#error').textContent = error.message + ' Refresh before making changes.';
  }
}
$('#refresh').onclick = refresh;
$('#close').onclick = () => dialog.close();
$('nav').onclick = e => {
  if (!e.target.matches('button')) return;
  $('nav [aria-current]').removeAttribute('aria-current');
  e.target.setAttribute('aria-current','page');
  $('h1').textContent = e.target.textContent;
  if (db) render();
};

function table(headers, rows) {
  return '<div class="scroll"><table><thead><tr>' + headers.map(h => '<th>' + h + '</th>').join('') +
    '</tr></thead><tbody>' + rows.map(row => '<tr>' + row.map((v,i) =>
      '<td data-label="' + headers[i] + '">' + v + '</td>').join('') + '</tr>').join('') + '</tbody></table></div>';
}
const link = a => '<button class="link" data-account="' + esc(a.domain) + '">' + esc(a.domain) + '</button>';
const empty = text => '<div class="empty">' + esc(text) + '</div>';
const badge = text => '<span class="badge">' + esc(text) + '</span>';
function render() {
  const {config, today, accounts, weekly, pause} = db;
  $('#notice').textContent = pause.length ? 'Outreach paused · ' + pause.join(' · ') : '';
  const section = $('h1').textContent;
  if (db.outlets && ['Today','Outlets','Deals'].includes(section)) {
    const rows = db.outlets.filter(o => section !== 'Today' || (o.next_date && o.next_date <= today) || o.status==='eligible');
    page.innerHTML = '<h2>Release promotion</h2>' +
      (rows.length ? table(['Outlet','Stage','Score','Deadline','Guard','Next action'],rows.map(o =>
        [esc(o.domain),badge(o.status),esc(o.score),esc(o.deadline),esc(o.guard),esc(o.next_action)])) :
        empty('No outlets here yet. Ask the release skill to review candidates.')) +
      '<p>Use the release skill to review evidence, prepare pitches and record responses.</p>';
    return;
  }
  switch (section) {
    case 'Today': {
      const due = accounts.filter(a => (a.next_date && a.next_date <= today) ||
        (a.status==='replied' && !a.answered && !['later','out of office'].includes(a.reply)));
      const rank = a => a.status === 'replied' ? 0 : a.next_date < today ? 1 : ['drafted','ready'].includes(a.status) ? 2 : 3;
      due.sort((a,b) => rank(a)-rank(b) || a.next_date.localeCompare(b.next_date));
      page.innerHTML = '<h2>' + esc(today) + ' · ' + due.length + ' to review</h2>' +
        (due.length ? table(['Account','Stage','Next action','Due','Score'], due.map(a =>
          [link(a),badge(a.status),esc(a.next_action),esc(a.next_date),esc(a.score)])) :
          empty(accounts.length ? 'Nothing due today. See Deals for upcoming work.' : 'Set up your sender in Setup, then add your first account.'));
      break;
    }
    case 'Deals': {
      const lanes = {Research:['researched','monitor'], Preparation:['qualified','verified','drafted','ready'],
        Conversations:['contacted','replied','discovery held'], Pipeline:['opportunity','proposal','later']};
      lanes.Closed = accounts.map(a => a.status).filter(s => !Object.values(lanes).flat().includes(s));
      page.innerHTML = '<div class="board">' + Object.entries(lanes).map(([lane,states]) => {
        const rows = accounts.filter(a => states.includes(a.status));
        return '<section><h3>' + lane + ' · ' + rows.length + '</h3>' + (rows.map(a =>
          '<article>' + link(a) + badge(a.status) + '<p>' + esc(a.next_action || a.loss_reason || a.archive_reason) +
          '</p><small>' + (a.next_date ? esc(a.next_date) + ' · ' : '') + esc(a.owner) + '</small></article>').join('') || '<small>No accounts</small>') + '</section>';
      }).join('') + '</div>';
      break;
    }
    case 'Weekly': {
      const rate = n => n == null ? '—' : (n*100).toFixed(1) + '%';
      const usd = n => n == null ? '—' : '$' + Number(n).toFixed(4);
      const f = weekly.finance;
      const money = amount => amount == null ? 'Unset' : Number(amount).toLocaleString('en-IN',{style:'currency',currency:'INR'});
      page.innerHTML = '<h2>Monthly review / ' + esc(f.month) + '</h2>' +
        table(['Target','Agreed fees','Collected','Direct costs','Contribution','Hours','Per hour'], [[
          money(f.target_inr),money(f.agreed_fees_inr),money(f.cash_collected_inr),money(f.direct_costs_inr),
          money(f.contribution_inr),esc(f.hours),f.contribution_per_hour_inr==null?'Unavailable':money(f.contribution_per_hour_inr)]]) +
        '<p>Pending royalties ' + money(f.pending_royalties_inr) + ' / Performance income ' + money(f.net_performance_income_inr) + '</p>';
      if (db.outlets) {
        const channels = weekly.channels || [];
        page.innerHTML +=
          '<h2>Release channels</h2>' + (channels.length ?
          table(['Channel','Visits','Store clicks','Confirmed purchases'],channels.map(c =>
            [esc(c.channel),esc(c.visits),esc(c.store_clicks),esc(c.confirmed_purchases)])) : empty('No channel metrics recorded.'));
        break;
      }
      page.innerHTML += '<h2>First-contact cohorts</h2>' + (weekly.groups.length ?
        table(['Week','Signal','Contacted','Delivered','Positive','Meetings','Opportunities','Proposals','Wins','Spend','Per meeting'],
          weekly.groups.map(g => [esc(g.week),esc(g.signal_type),esc(g.contacted),esc(g.delivered),
            esc(g.positive) + ' · ' + rate(g.positive_rate),esc(g.meetings) + ' · ' + rate(g.meeting_rate),
            esc(g.opportunities),esc(g.proposals),esc(g.wins),usd(g.spend_usd),usd(g.cost_per_meeting)])) :
        empty('No first contacts recorded.')) + '<h3>Overdue</h3>' + esc(weekly.overdue.join(', ') || 'None') +
        '<h3>Common objections</h3>' + (Object.entries(weekly.objections).map(([k,v]) => esc(k) + ' × ' + esc(v)).join(' · ') || 'None') +
        '<h3>Next week</h3>' + esc(weekly.recommendation);
      break;
    }
    case 'Setup':
      page.innerHTML = '<h2>Campaign identity</h2>' + form('configure','Save changes',
        (db.outlets ? ['owner','sender','signature','offer'] : ['owner','sender','signature','calendar','offer']).map(k => field(k,k,k==='calendar'?'url':'text',config[k])).join('')) +
        '<h3>Approved claims</h3>' + (config.proof.map(esc).join('<br>') || 'None. Ask the setup skill to add reviewed claims and source links.');
  }
}

function field(key, label = key, type = 'text', value = '', optional = false) {
  const input = Array.isArray(type) ? '<select><option value="">Choose…</option>' +
    type.map(item => '<option ' + (item===value?'selected':'') + '>' + esc(item) + '</option>').join('') + '</select>' :
    '<input type="' + type + '" value="' + esc(value) + '"' + (type==='number'?' min="0" step="any"':'') + '>';
  return '<label>' + esc(label.replaceAll('_',' ')) + input.replace(/^<(input|select)/, '<$1 name="' + key + '"' + (optional?'':' required')) + '</label>';
}
function form(action, button, fields) {
  return '<form data-action="' + action + '">' + fields + '<button class="primary">' + button + '</button></form>';
}
function drawer(title, html) {
  $('#title').textContent = title;
  $('#problem').textContent = '';
  $('#detail').innerHTML = html;
  if (!dialog.open) dialog.showModal();
  dialog.scrollTop = 0;
}
const weights = {fit:30,activity:25,problem:20,offer:15,role:10};
$('#add').onclick = () => {
  selected = null;
  drawer('Add account',form('import','Save research', field('domain') + field('source_url','Source URL','url') +
    field('signal_date','Signal date','date') + field('signal_type') + field('fact','Observed fact') + field('hypothesis') +
    '<h3>Qualification</h3>' + Object.entries(weights).map(([k,v]) =>
      '<div class="pair">' + field(k,k,[0,v/2,v]) + field(k+'_reason','Reason') + '</div>').join('') +
    field('exclusion','Disqualifier (optional)','text','',true)));
};
page.onclick = e => {
  if (e.target.dataset.account) show(e.target.dataset.account);
};
function show(domain) {
  const a = db.accounts.find(item => item.domain === domain);
  if (!a) return dialog.close();
  selected = domain;
  const s = a.status, d = a.draft;
  let html = badge(s) + ' · ' + esc(a.owner) + '<p>' + esc(a.next_action || a.archive_reason || a.loss_reason) + ' ' + esc(a.next_date) +
    '</p><h3>Evidence · ' + esc(a.score) + '/100</h3>' + esc(a.signal_type) + ' · ' + esc(a.signal_date) +
    '<p>' + esc(a.fact) + '</p><small>' + esc(a.source_url) + '</small><p>Hypothesis · ' + esc(a.hypothesis) +
    '</p><details><summary>Score and activity</summary>' + Object.keys(weights).map(k => '<p>' + k + ' +' + esc(a.scores[k]) + ' · ' + esc(a.reasons[k]) + '</p>').join('') +
    a.history.map(h => '<p>' + esc(h.date) + ' · ' + esc(h.event) + ' ' + esc(h.notes) + '</p>').join('') + '</details>';
  if (a.contact) html += '<p>' + [a.contact,a.role,a.email,a.verification,a.verified_date].map(esc).join(' · ') + '</p>';
  if (d) html += '<h3>Draft</h3>' + esc(d.sender) + ' → ' + esc(d.recipient) + '<pre>' + esc(d.subject) + '\n\n' + esc(d.body) +
    '</pre>Alternative · ' + esc(d.alternative) + '<p>Proof · ' + esc(d.proof_source) + '</p>';
  if (a.suppression || s==='handed off' || a.guard !== 'clear')
    return drawer(domain,html + '<p>Outreach blocked · ' + esc(a.guard === 'clear' ? s : a.guard) + '</p>');
  if (s==='researched') html += form('qualify','Qualify account',field('review','Ownership, evidence and fit review'));
  if (['replied','discovery held','opportunity','proposal','won','later','monitor'].includes(s))
    html += form('task','Log work and set next action',field('notes') + field('next_action') + field('next_date','Next date','date') +
      (s==='replied' ? field('answered','I handled this reply','checkbox','yes') : ''));
  if (s==='qualified') html += form('verify','Record verification',field('contact') + field('role') + field('email','Work email','email') +
    field('verification','Verification',['valid','unknown','catch_all','invalid','uncertain','accept_all']) + field('verified_date','Verified date','date'));
  if (db.pause.length) html += '<p>Outreach paused · ' + esc(db.pause.join(' · ')) + '</p>';
  else if (s==='drafted') html += form('approve','Approve draft',field('reviewed','I reviewed the recipient, evidence, sender, links and market rules','checkbox','yes'));
  else if (s==='ready') html += form('contacted','Record manual contact',field('delivered','Delivery confirmed',['Yes','No']));
  if (['verified','drafted','ready'].includes(s) || (s==='contacted' && a.next_date && a.next_date <= db.today))
    html += db.config.proof.length ? form('draft','Prepare draft',field('proof','Approved claim',db.config.proof,d?.proof) +
      field('question','Opening question','text',d?.question) + field('alternative','Alternative question','text',d?.alternative) +
      field('ask','Next step','text',d?.ask)) : '<p>Add approved proof before drafting.</p>';
  const kinds = a.touches && ['contacted','ready','drafted','replied','later','review required'].includes(s) ?
    ['interested','information','wrong person','later','no','out of office'] : [];
  html += form('reply','Record response',field('kind','Response',[...kinds,'opt-out','bounce']) +
    field('date','Return date for later or absence','date','',true) + field('objection','Objection (optional)','text','',true));
  const choices = {contacted:['discovery held'],replied:['discovery held','lost','later'],later:['discovery held','lost'],
    'discovery held':['opportunity','lost','later'],opportunity:['proposal','lost','later'],proposal:['won','lost','later']}[s];
  if (choices) html += form('stage','Update stage',field('status','Stage',choices) + field('notes') +
    field('next_action','Next action unless lost','text','',true) + field('next_date','Next date unless lost','date','',true) +
    field('loss_reason','Reason if lost','text','',true) + field('expected_value','Expected value','number',a.expected_value));
  if (a.touches && !['won','lost','closed'].includes(s)) html += form('handoff','Close for handoff',
    field('to_profile','Receiving profile') + field('to_campaign','Receiving campaign') + field('agreed','Buyer agreed to handoff','checkbox','yes'));
  drawer(domain,html);
}
document.addEventListener('submit',async e => {
  e.preventDefault();
  if (busy) return;
  const action = e.target.dataset.action;
  const data = Object.fromEntries([...new FormData(e.target)].filter(([,v]) => v !== ''));
  const message = dialog.open ? $('#problem') : $('#error');
  if (dialog.open && selected) data.domain = selected;
  if (['approve','contacted'].includes(action)) data.draft_id = db.accounts.find(a => a.domain === selected).draft_id;
  if (action==='contacted') {
    if (!confirm('Confirm you already contacted ' + selected + ' manually today. This only records the event.')) return;
    data.delivered = data.delivered==='Yes';
  }
  if (['bounce','opt-out'].includes(data.kind) && !confirm('Block outreach across profiles?')) return;
  if (action==='approve') data.reviewed = true;
  if (data.answered) data.answered = true;
  if (action==='handoff') data.agreed = true;
  if (action==='stage') data.expected_value = Number(data.expected_value);
  if (action==='import') {
    data.scores = {};
    data.reasons = {};
    for (const key in weights) {
      data.scores[key] = Number(data[key]);
      data.reasons[key] = data[key+'_reason'];
      delete data[key];
      delete data[key+'_reason'];
    }
    data.disqualifiers = data.exclusion ? [data.exclusion] : [];
    delete data.exclusion;
  }
  busy = true;
  message.textContent = 'Saving…';
  try {
    const result = await api(action, action==='import' ? {rows:[data]} : data);
    await refresh();
    if (dialog.open && db) show(action==='import' ? result[0].domain : data.domain);
    else if (!db) dialog.close();
    else $('#notice').textContent = 'Changes saved. ' + $('#notice').textContent;
  } catch (error) { message.textContent = error.message; }
  finally { busy = false; }
});
refresh();
