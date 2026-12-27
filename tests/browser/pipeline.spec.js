'use strict';
const { test: base, expect } = require('@playwright/test');
const { start, load } = require('./server');

// Every test gets fresh data, and fails on a script error, a blocked resource or a browser dialog.
const test = base.extend({
  app: async ({ page }, use) => {
    const app = await start();
    const problems = [];
    page.on('pageerror', e => problems.push(e.message));
    page.on('console', m => { if (/Content Security Policy/i.test(m.text())) problems.push(m.text()); });
    page.on('dialog', d => { problems.push('dialog: ' + d.message()); d.dismiss(); });
    await use(app);
    await app.stop();
    expect(problems).toEqual([]);
  }
});

const open = async (page, app) => {
  await page.goto(app.url);
  await expect(page.locator('.rail h1')).toHaveText('4 people today');
};
const signedOut = page => expect(page.locator('#notice')).toHaveText('Open the dashboard with: pipeline open', { timeout: 6000 });
const nav = (page, name) => page.getByRole('navigation').getByRole('button', { name }).click();
const heading = page => page.locator('#today .head h1');
const message = page => page.getByRole('textbox', { name: 'Message' });
const column = (page, status) => page.locator(`#pipe [data-s="${status}"]`);
const card = (page, name) => page.locator('#pipe .k', { hasText: name });
const posted = (app, path) => app.requests.filter(r => r.path === path);
const toast = page => page.locator('#toast');

async function drag(page, from, to) {
  const a = await from.boundingBox();
  const b = await to.boundingBox();
  await page.mouse.move(a.x + 20, a.y + 12);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y + 60, { steps: 12 });
  await page.mouse.up();
}

test('all five pages load', async ({ page, app }) => {
  await open(page, app);
  await expect(heading(page)).toHaveText('Ines Fabre');
  await nav(page, 'Plan');
  await expect(page.locator('#plan h1')).toHaveText('No plan yet.');
  await nav(page, 'Pipeline');
  await expect(page.locator('#pipe .k')).toHaveCount(11);
  await nav(page, 'Campaigns');
  await expect(page.locator('#bets .bet')).toHaveCount(4);
  await nav(page, 'Contacts');
  await expect(page.locator('#ct tr')).toHaveCount(app.db.contacts.people.length);
});

test('a card dragged with the mouse changes column, and Undo puts it back', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  await drag(page, card(page, 'Mara Lindqvist'), column(page, 'waiting'));
  await expect(column(page, 'waiting').locator('.k', { hasText: 'Mara Lindqvist' })).toBeVisible();
  expect(posted(app, '/api/leads/3/status')[0].body).toEqual({ to: 'waiting', detail: { type: 'none' } });
  await toast(page).getByRole('button', { name: 'Undo' }).click();
  await expect(column(page, 'ready').locator('.k', { hasText: 'Mara Lindqvist' })).toBeVisible();
  expect(posted(app, '/api/undo')).toHaveLength(1);
  expect(posted(app, '/api/undo')[0].body.lead_id).toBeGreaterThan(0);
});

test('dragging someone who is not ready to Ready is refused', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  await drag(page, card(page, 'Jonas Weil'), column(page, 'ready'));
  await expect(toast(page)).toContainText('Jonas Weil is not ready');
  expect(app.requests).toHaveLength(0);
});

const followUps = [
  ['replied', 'Log a reply', async d => d.getByLabel('What they said').fill('Send an example'), 'Save reply',
    { to: 'replied', detail: { type: 'reply', kind: 'interested', text: 'Send an example', until: null } }],
  ['meeting', 'Meeting: pick a date', async d => d.getByLabel('Date (optional)').fill('2027-01-20'), 'Save meeting',
    { to: 'meeting', detail: { type: 'meeting', on: '2027-01-20' } }],
  ['snoozed', 'Snooze: until when?', async d => d.getByLabel('Until when?').selectOption('week'), 'Snooze',
    { to: 'snoozed', detail: { type: 'snooze', until: '2027-01-19' } }],
  ['closed', 'Close this lead', async d => d.getByLabel('Deal value').fill('1200.50'), 'Save outcome',
    { to: 'closed', detail: { type: 'won', minor: 120050, currency: 'USD' } }]
];
for (const [status, title, fill, submit, body] of followUps) {
  test(`status menu: ${status} asks its follow-up question`, async ({ page, app }) => {
    await open(page, app);
    await nav(page, 'Pipeline');
    const select = page.getByLabel('Status of Mara Lindqvist');
    const dialog = page.getByRole('dialog', { name: title });
    await select.selectOption(status);
    await dialog.getByRole('button', { name: 'Close' }).click();
    await expect(select).toHaveValue('ready');
    expect(app.requests).toHaveLength(0);
    await select.selectOption(status);
    await fill(dialog);
    await dialog.getByRole('button', { name: submit }).click();
    await expect(dialog).toBeHidden();
    await expect(column(page, status).locator('.k', { hasText: 'Mara Lindqvist' })).toBeVisible();
    expect(posted(app, '/api/leads/3/status')[0].body).toEqual(body);
  });
}

test('starting a campaign asks for a budget, and Cancel sends nothing', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Campaigns');
  const bet = page.locator('.bet', { hasText: 'Manufacturers planning stock in spreadsheets' });
  await bet.getByRole('button', { name: 'Start this campaign' }).click();
  const dialog = page.getByRole('dialog', { name: 'Approve a budget for this campaign' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Nothing is spent until research runs, and never more than this');
  await expect(dialog.getByLabel('Budget in US dollars')).toHaveValue('3');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
  expect(posted(app, '/api/bets/3/start')).toHaveLength(0);
});

test('starting a campaign refuses an empty or zero budget and says why', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Campaigns');
  const bet = page.locator('.bet', { hasText: 'Manufacturers planning stock in spreadsheets' });
  await bet.getByRole('button', { name: 'Start this campaign' }).click();
  const dialog = page.getByRole('dialog', { name: 'Approve a budget for this campaign' });
  const amount = dialog.getByLabel('Budget in US dollars');
  await amount.fill('');
  await dialog.getByRole('button', { name: 'Approve and start' }).click();
  await expect(toast(page)).toContainText('Enter a budget');
  expect(posted(app, '/api/bets/3/start')).toHaveLength(0);
  await amount.fill('0');
  await dialog.getByRole('button', { name: 'Approve and start' }).click();
  await expect(toast(page)).toContainText('more than 0');
  expect(posted(app, '/api/bets/3/start')).toHaveLength(0);
  await expect(dialog).toBeVisible();
});

test('starting a campaign sends the confirmed amount', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Campaigns');
  const bet = page.locator('.bet', { hasText: 'Manufacturers planning stock in spreadsheets' });
  await bet.getByRole('button', { name: 'Start this campaign' }).click();
  const dialog = page.getByRole('dialog', { name: 'Approve a budget for this campaign' });
  await dialog.getByLabel('Budget in US dollars').fill('7.25');
  await dialog.getByRole('button', { name: 'Approve and start' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => posted(app, '/api/bets/3/start').map(r => r.body)).toEqual([{ budget_usd: '7.25' }]);
});

test('deal value uses zero decimals for JPY', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  await page.getByLabel('Status of Mara Lindqvist').selectOption('closed');
  const dialog = page.getByRole('dialog', { name: 'Close this lead' });
  await dialog.getByLabel('Deal value').fill('500');
  await dialog.getByLabel('Currency').fill('JPY');
  await dialog.getByRole('button', { name: 'Save outcome' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => posted(app, '/api/leads/3/status').map(r => r.body)).toEqual([
    { to: 'closed', detail: { type: 'won', minor: 500, currency: 'JPY' } }
  ]);
});

test('deal value keeps two decimals for EUR', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  await page.getByLabel('Status of Mara Lindqvist').selectOption('closed');
  const dialog = page.getByRole('dialog', { name: 'Close this lead' });
  await dialog.getByLabel('Deal value').fill('1200.50');
  await dialog.getByLabel('Currency').fill('EUR');
  await dialog.getByRole('button', { name: 'Save outcome' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => posted(app, '/api/leads/3/status').map(r => r.body)).toEqual([
    { to: 'closed', detail: { type: 'won', minor: 120050, currency: 'EUR' } }
  ]);
});

test('J and K move between people', async ({ page, app }) => {
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  await page.keyboard.press('k');
  await expect(heading(page)).toHaveText('Ines Fabre');
});

test('C copies, S marks sent, H snoozes, X skips', async ({ page, context, app }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);
  await page.keyboard.press('c');
  await expect(toast(page)).toContainText('Message copied');
  await page.keyboard.press('s');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  expect(posted(app, '/api/leads/1/sent')).toHaveLength(1);
  await page.keyboard.press('h');
  await expect(page.getByRole('dialog', { name: 'Snooze: until when?' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('x');
  await expect(heading(page)).toHaveText('Mara Lindqvist');
  expect(posted(app, '/api/leads/2/skip')).toHaveLength(1);
});

test('the keys do nothing while typing', async ({ page, app }) => {
  await open(page, app);
  for (const box of [message(page), page.getByLabel('Tell Claude what to change')]) {
    await box.click();
    await box.pressSequentially('jkcshx');
    await expect.poll(() => box.evaluate(n => n.value ?? n.textContent)).toContain('jkcshx');
    await expect(heading(page)).toHaveText('Ines Fabre');
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
  expect(app.requests.filter(r => !r.path.endsWith('/message'))).toHaveLength(0);
});

test('contact panel shows the whole story', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await expect(panel).toContainText('hugo@maisontellier.example');
  await expect(panel).toContainText('We started our own project in autumn');
  await panel.getByRole('button', { name: 'Close' }).click();
  await expect(panel).toBeHidden();
});

// The confirmation opens on top of the contact panel.
for (const [button, confirm, method, path] of [
  ['Do not contact again', 'Yes, stop contact', 'POST', '/api/contacts/11/optout'],
  ['Delete their data', 'Yes, delete', 'DELETE', '/api/contacts/11']
]) {
  test(`contact panel: "${button}" can be confirmed`, async ({ page, app }) => {
    await open(page, app);
    await nav(page, 'Contacts');
    await page.getByRole('button', { name: 'Hugo Perrin' }).click();
    await page.getByRole('button', { name: button }).click();
    await page.getByText(confirm).click({ timeout: 3000 });
    await expect.poll(() => posted(app, path).map(r => r.method)).toEqual([method]);
  });
}

test('search and filters', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Contacts');
  const rows = page.locator('#ct tr');
  await expect(rows).toHaveCount(app.db.contacts.people.length);
  await page.getByLabel('Search contacts').fill('kestrel');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Owen Achterberg');
  await page.getByLabel('Search contacts').fill('nobody at all');
  await expect(page.locator('#cn')).toContainText('Nobody matches');
  await page.getByLabel('Search contacts').fill('');
  await page.getByRole('button', { name: 'Never contacted' }).click();
  const never = app.db.contacts.people.filter(c => !c.last_contact).length;
  await expect(rows).toHaveCount(never);
  await expect(page.getByRole('button', { name: 'Never contacted' })).toHaveAttribute('aria-pressed', 'true');
});

test('a slow, older answer does not replace newer search results', async ({ page, app }) => {
  let release;
  let asked;
  let answered;
  const held = new Promise(done => { release = done; });
  const first = new Promise(done => { asked = done; });
  const late = new Promise(done => { answered = done; });
  await page.route(url => url.pathname === '/api/contacts' && !url.searchParams.get('q'), async route => {
    asked();
    await held;
    await route.fulfill({ response: await route.fetch() });
    answered();
  });
  await open(page, app);
  await nav(page, 'Contacts');
  await first;
  await page.getByLabel('Search contacts').fill('kestrel');
  await expect(page.locator('#ct tr')).toHaveText(/Owen Achterberg/);
  release();
  await late;
  await page.evaluate(() => new Promise(done => setTimeout(done, 1000)));
  expect(await page.locator('#ct tr').count()).toBe(1);
});

test('copy includes the footer lines and leaves out the checks', async ({ page, context, app }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);
  await page.keyboard.press('j');
  await page.getByRole('button', { name: 'Copy message' }).click();
  await expect(toast(page)).toContainText('Message copied');
  const lead = app.db.today.followups[0];
  const copied = (await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n');
  expect(copied).toBe(lead.message.body + '\n\n' + lead.message.footer.join('\n'));
  expect(lead.checks.length).toBeGreaterThan(0);
  for (const check of lead.checks) expect(copied).not.toContain(check);
});

test('Enter in the message keeps its line breaks through copy and save', async ({ page, context, app }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);
  const before = app.db.today.replies[0].message.body;
  await message(page).click();
  await page.keyboard.press('ControlOrMeta+End');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Regards,');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Alex');
  const expected = before + '\n\nRegards,\nAlex';
  await page.getByRole('button', { name: 'Copy message' }).click();
  await expect.poll(() => posted(app, '/api/leads/1/message').at(-1)?.body.body).toBe(expected);
  expect((await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n')).toBe(expected);
  await page.reload();
  await expect.poll(() => message(page).innerText()).toBe(expected);
});

test('a name that looks like HTML stays text', async ({ page, app }) => {
  const evil = '<img src=x onerror=alert(1)>';
  const { db } = app;
  for (const row of [db.today.replies[0], db.board.cards[0], db.contacts.people[0]]) row.name = evil;
  const asked = [];
  page.on('request', r => asked.push(new URL(r.url()).pathname));
  await open(page, app);
  await expect(heading(page)).toHaveText(evil);
  await nav(page, 'Pipeline');
  await expect(card(page, evil)).toBeVisible();
  await page.getByLabel(`Status of ${evil}`).selectOption('waiting');
  await expect(toast(page)).toContainText(evil);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: evil }).click();
  await expect(page.getByRole('dialog', { name: evil })).toBeVisible();
  await expect(page.locator('img')).toHaveCount(0);
  expect(asked).not.toContain('/x');
});

async function tabTo(page, locator) {
  for (let i = 0; i < 80; i++) {
    if (await locator.evaluate(n => n === document.activeElement)) return;
    await page.keyboard.press('Tab');
  }
  throw new Error('Tab never reached ' + locator);
}

test('keyboard only: change pages, open and close dialogs, focus returns', async ({ page, app }) => {
  await open(page, app);
  await tabTo(page, page.getByRole('button', { name: 'Snooze' }));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('combobox', { name: 'Until when?' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Snooze' })).toBeFocused();

  await tabTo(page, page.getByRole('navigation').getByRole('button', { name: 'Contacts' }));
  await page.keyboard.press('Enter');
  const person = page.getByRole('button', { name: 'Hugo Perrin' });
  await expect(person).toBeVisible();
  await tabTo(page, person);
  await page.keyboard.press('Enter');
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await expect(panel).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expect(person).toBeFocused();

  await tabTo(page, page.getByRole('navigation').getByRole('button', { name: 'Pipeline' }));
  await page.keyboard.press('Enter');
  const select = page.getByLabel('Status of Mara Lindqvist');
  await expect(select).toBeVisible();
  await tabTo(page, select);
  await page.keyboard.press('s'); // type-ahead picks Snoozed
  await expect(page.getByRole('dialog', { name: 'Snooze: until when?' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(select).toBeFocused();
  await expect(select).toHaveValue('ready');
});

test('keyboard only: focus returns after a dialog is saved', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  const select = page.getByLabel('Status of Mara Lindqvist');
  await select.focus();
  await page.keyboard.press('s');
  await tabTo(page, page.getByRole('dialog').getByRole('button', { name: 'Snooze' }));
  await page.keyboard.press('Enter');
  await expect(column(page, 'snoozed').locator('.k', { hasText: 'Mara Lindqvist' })).toBeVisible();
  await expect(select).toBeFocused({ timeout: 2000 });
});

test('reduced motion turns transitions off', async ({ page, app }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await open(page, app);
  const moving = await page.evaluate(() => [...document.querySelectorAll('*')]
    .filter(n => getComputedStyle(n).transitionDuration.split(',').some(d => parseFloat(d) > 0))
    .map(n => n.tagName + '.' + n.className));
  expect(moving).toEqual([]);
});

test('390 pixels wide without sideways scrolling', async ({ page, app }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, app);
  const fits = async where => {
    const wide = await page.evaluate(() => [document.documentElement, document.querySelector('.view.on'),
      ...document.querySelectorAll('dialog[open]')]
      .filter(n => n.scrollWidth > n.clientWidth).map(n => `${n.id || n.tagName} ${n.scrollWidth}>${n.clientWidth}`));
    expect.soft(wide, where).toEqual([]);
  };
  await fits('today');
  await expect(page.getByRole('navigation').getByRole('button', { name: 'Contacts' })).toBeInViewport({ ratio: 1 });
  await page.getByRole('button', { name: 'Snooze' }).click();
  await fits('snooze dialog');
  await page.keyboard.press('Escape');
  await nav(page, 'Pipeline');
  await expect(page.locator('#pipe .k').first()).toBeVisible();
  await fits('pipeline'); // the five columns scroll inside their own strip
  await nav(page, 'Campaigns');
  await expect(page.locator('#bets .bet').first()).toBeVisible();
  await fits('bets');
  await nav(page, 'Contacts');
  await expect(page.locator('#ct tr').first()).toBeVisible();
  await fits('contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  await fits('contact panel');
});

test('the agent badge changes without a new revision', async ({ page, app }) => {
  await open(page, app);
  const badge = page.locator('#lv');
  await expect(badge).toHaveText('Claude is listening');
  app.db.state.agent = 'away';
  await expect(badge).toHaveText('No agent connected', { timeout: 6000 });
});

test('the page says when the server stops and recovers when it returns', async ({ page, app }) => {
  await open(page, app);
  await app.stop();
  await expect(page.locator('#notice')).toContainText('Sales Pipeline has stopped', { timeout: 10000 });
  app.db.today.replies[0].name = 'Ines Fabre-Lund';
  await app.restart();
  await expect(page.locator('#notice')).toBeHidden({ timeout: 10000 });
  await expect(heading(page)).toHaveText('Ines Fabre-Lund');
});

test('the code leaves the address at once, and the token stays in this tab', async ({ page, context, app }) => {
  await open(page, app);
  const home = app.url.split('#')[0];
  expect(page.url()).toBe(home);
  expect(await page.evaluate(() => [document.cookie, localStorage.length, sessionStorage.getItem('pipeline-token')]))
    .toEqual(['', 0, app.token]);
  expect(await page.content()).not.toContain(app.token);
  await page.reload();
  await expect(page.locator('.rail h1')).toHaveText('4 people today');

  // The code was used, so another tab gets nothing from the same address.
  const other = await context.newPage();
  await other.goto(app.url);
  await signedOut(other);
  expect(other.url()).toBe(home);
  await expect(other.locator('body')).not.toContainText('Ines Fabre');
});

test('losing access in the middle of use keeps the text being edited', async ({ page, app }) => {
  await open(page, app);
  await message(page).fill('A half-written answer.');
  await page.route('**/api/**', route => route.fulfill({ status: 401, json: { ok: false, error: { message: 'No.' } } }));
  await signedOut(page);
  await expect(message(page)).toHaveText('A half-written answer.');
  await nav(page, 'Pipeline');
  await nav(page, 'Today');
  await signedOut(page);
  await expect(message(page)).toHaveText('A half-written answer.');
});

test('the export sends the token', async ({ page, app }) => {
  await open(page, app);
  let headers;
  await page.route('**/api/export.xlsx', route => {
    headers = route.request().headers();
    return route.fulfill({ body: 'x' });
  });
  await nav(page, 'Contacts');
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export to Excel' }).click();
  expect((await download).suggestedFilename()).toBe('pipeline-export.xlsx');
  expect(headers['x-pipeline-token']).toBe(app.token);
});

test('the demo label shows in the header on every page when data is invented', async ({ page, app }) => {
  app.db.state.demo = true;
  await open(page, app);
  const badge = page.locator('#dm');
  await expect(badge).toHaveText('Demo, invented data');
  await expect(badge).toBeVisible();
  for (const name of ['Pipeline', 'Plan', 'Campaigns', 'Contacts', 'Today']) {
    await nav(page, name);
    await expect(badge).toHaveText('Demo, invented data');
    await expect(badge).toBeVisible();
  }
});

test('the demo label is absent for real data', async ({ page, app }) => {
  app.db.state.demo = false;
  await open(page, app);
  await expect(page.locator('#dm')).toHaveCount(0);
  await nav(page, 'Campaigns');
  await expect(page.locator('#dm')).toHaveCount(0);
});

test('Today shows the email address and Copy address copies it', async ({ page, context, app }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);
  const lead = app.db.today.replies[0];
  await expect(page.locator('#today .head')).toContainText(lead.email);
  await page.getByRole('button', { name: 'Copy address' }).click();
  await expect(toast(page)).toContainText('Address copied');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(lead.email);
});

test('a missing item blocks a non-answer and shows the reason in place of the footer', async ({ page, app }) => {
  const owen = app.db.today.followups[0];
  owen.missing = 'Missing: verified email';
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  await expect(page.locator('#message-block-reason')).toHaveText('Missing: verified email');
  await expect(page.locator('#today .paper')).not.toContainText('Example Agency, 1 Sample Street');
  const copy = page.getByRole('button', { name: 'Copy message' });
  const sent = page.getByRole('button', { name: 'I sent it' });
  await expect(copy).toHaveAttribute('aria-disabled', 'true');
  await expect(copy).toHaveAttribute('aria-describedby', 'message-block-reason');
  await expect(sent).toHaveAttribute('aria-disabled', 'true');
  await expect(sent).toHaveAttribute('aria-describedby', 'message-block-reason');
  await page.keyboard.press('c');
  await expect(toast(page)).toContainText('Missing: verified email');
  await page.keyboard.press('s');
  await expect(toast(page)).toContainText('Missing: verified email');
  expect(posted(app, `/api/leads/${owen.lead_id}/sent`)).toHaveLength(0);
});

test('a missing address blocks a first message, while an answer is still allowed', async ({ page, app }) => {
  app.db.today.first_messages[0].email = null;
  app.db.today.replies[0].missing = 'Missing: verified email';
  app.db.today.replies[0].email = null;
  await open(page, app);
  await expect(page.getByRole('button', { name: 'Copy message' })).not.toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Mara Lindqvist');
  await expect(page.locator('#message-block-reason')).toHaveText('Missing: an email address');
  const copy = page.getByRole('button', { name: 'Copy message' });
  const sent = page.getByRole('button', { name: 'I sent it' });
  await expect(copy).toHaveAttribute('aria-disabled', 'true');
  await expect(sent).toHaveAttribute('aria-disabled', 'true');
  await copy.click({ force: true });
  await expect(toast(page)).toContainText('Missing: an email address');
  await page.keyboard.press('s');
  await expect(toast(page)).toContainText('Missing: an email address');
  expect(posted(app, '/api/leads/3/sent')).toHaveLength(0);
});

test('contact panel asks Claude to write only when there is no saved message', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await expect(panel.getByRole('button', { name: 'Ask Claude to write a message' })).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Open the message' })).toHaveCount(0);
});

test('Open the message for a lead not on Today loads it with a way back to the list', async ({ page, app }) => {
  app.db.contact.leads[0].has_message = true;
  app.db.contact.leads[0].message = 'Saved message for Hugo.';
  await open(page, app);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await panel.getByRole('button', { name: 'Open the message' }).click();
  await expect(panel).toBeHidden();
  await expect(heading(page)).toHaveText('Hugo Perrin');
  await expect(page.locator('#today')).toContainText("Not on today's list");
  await expect(message(page)).toHaveText('Saved message for Hugo.');
  await page.getByRole('button', { name: "Back to today's list" }).click();
  await expect(page.locator('#today')).not.toContainText("Not on today's list");
  await expect(heading(page)).toHaveText('Ines Fabre');
});

test('a finished request shows its result once per browser session', async ({ page, app }) => {
  await open(page, app);
  const request = app.db.state.requests.find(r => r.id === 2);
  request.state = 'done';
  request.result = 'Shortened the message.';
  await expect(toast(page)).toContainText('Shortened the message.', { timeout: 6000 });
  await page.reload();
  await expect(page.locator('.rail h1')).toHaveText('4 people today');
  await expect(toast(page)).not.toContainText('Shortened the message.');
});

test('waiting and failed requests show near the Ask Claude box, and a failure toasts', async ({ page, app }) => {
  await open(page, app);
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Mara Lindqvist');
  await expect(page.locator('.reqs')).toContainText('Make it shorter');
  await expect(page.locator('.reqs')).toContainText('Waiting for Claude');
  const request = app.db.state.requests.find(r => r.id === 2);
  request.state = 'failed';
  request.result = 'Could not reach the site.';
  await expect(toast(page)).toContainText('Claude could not do it: Could not reach the site.', { timeout: 6000 });
  await expect(page.locator('.reqs')).toContainText('Claude could not do it: Could not reach the site.');
  await page.keyboard.press('k');
  await page.keyboard.press('k');
  await expect(heading(page)).toHaveText('Ines Fabre');
  await expect(page.locator('.reqs')).toHaveCount(0);
});

test('undo refused shows the message from the server', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  await page.route('**/api/undo', route => route.fulfill({
    status: 409,
    contentType: 'application/json',
    body: JSON.stringify({
      ok: false, data: null,
      error: { code: 'do_not_contact', message: 'Undo is blocked by a later opt-out.' },
      next: []
    })
  }));
  await drag(page, card(page, 'Mara Lindqvist'), column(page, 'waiting'));
  await expect(column(page, 'waiting').locator('.k', { hasText: 'Mara Lindqvist' })).toBeVisible();
  await toast(page).getByRole('button', { name: 'Undo' }).click();
  await expect(toast(page)).toContainText('Undo is blocked by a later opt-out.');
});

async function openHugoOutside(page) {
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await panel.getByRole('button', { name: 'Open the message' }).click();
  await expect(panel).toBeHidden();
  await expect(heading(page)).toHaveText('Hugo Perrin');
  await expect(page.locator('#today')).toContainText("Not on today's list");
}

test('outside Today: C keeps the shown person, and S, H and X act on them and return to the list', async ({ page, context, app }) => {
  app.db.contact.leads[0].has_message = true;
  app.db.contact.leads[0].message = 'Saved message for Hugo.';
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);

  await openHugoOutside(page);
  await page.keyboard.press('c');
  await expect(toast(page)).toContainText('Message copied');
  expect((await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n')).toBe('Saved message for Hugo.');
  await expect(heading(page)).toHaveText('Hugo Perrin');
  await page.keyboard.press('s');
  await expect.poll(() => posted(app, '/api/leads/11/sent')).toHaveLength(1);
  expect(posted(app, '/api/leads/1/sent')).toHaveLength(0);
  await expect(toast(page)).toContainText('Hugo Perrin marked as sent');
  await expect(heading(page)).toHaveText('Ines Fabre');
  await expect(page.locator('#today')).not.toContainText("Not on today's list");

  await openHugoOutside(page);
  await page.keyboard.press('h');
  const snooze = page.getByRole('dialog', { name: 'Snooze: until when?' });
  await snooze.getByLabel('Until when?').selectOption('week');
  await snooze.getByRole('button', { name: 'Snooze' }).click();
  await expect.poll(() => posted(app, '/api/leads/11/status').map(r => r.body)).toEqual([
    { to: 'snoozed', detail: { type: 'snooze', until: '2027-01-19' } }
  ]);
  expect(posted(app, '/api/leads/1/status')).toHaveLength(0);
  await expect(heading(page)).toHaveText('Ines Fabre');
  await expect(page.locator('#today')).not.toContainText("Not on today's list");

  await openHugoOutside(page);
  await page.keyboard.press('x');
  await expect.poll(() => posted(app, '/api/leads/11/skip')).toHaveLength(1);
  expect(posted(app, '/api/leads/1/skip')).toHaveLength(0);
  await expect(toast(page)).toContainText('Hugo Perrin skipped');
  await expect(heading(page)).toHaveText('Ines Fabre');
  await expect(page.locator('#today')).not.toContainText("Not on today's list");
});

test('outside Today: saving and Ask Claude use the shown person and keep them open', async ({ page, app }) => {
  app.db.contact.leads[0].has_message = true;
  app.db.contact.leads[0].message = 'Saved message for Hugo.';
  await open(page, app);

  await openHugoOutside(page);
  await message(page).fill('Updated message for Hugo.');
  await message(page).evaluate(node => node.blur());
  await expect.poll(() => posted(app, '/api/leads/11/message').map(r => r.body)).toEqual([
    { body: 'Updated message for Hugo.' }
  ]);
  expect(posted(app, '/api/leads/1/message')).toHaveLength(0);
  await expect(toast(page)).toContainText('Message saved');
  await expect(toast(page).getByRole('button', { name: 'Undo' })).toBeVisible();
  await expect(heading(page)).toHaveText('Hugo Perrin');

  await page.getByRole('button', { name: 'Make it shorter' }).click();
  await expect.poll(() => posted(app, '/api/requests').length).toBeGreaterThan(0);
  const ask = posted(app, '/api/requests').at(-1).body;
  expect(ask).toMatchObject({ action: 'shorten', person_id: 11 });
  await expect(heading(page)).toHaveText('Hugo Perrin');
});

test('outside Today: J returns to the list', async ({ page, app }) => {
  app.db.contact.leads[0].has_message = true;
  app.db.contact.leads[0].message = 'Saved message for Hugo.';
  await open(page, app);
  await openHugoOutside(page);
  await page.keyboard.press('j');
  await expect(page.locator('#today')).not.toContainText("Not on today's list");
});

test('a list that changes by itself keeps the person on screen', async ({ page, app }) => {
  await open(page, app);
  const shown = await heading(page).textContent();
  const id = app.db.today.replies[0].lead_id;
  app.db.today.replies.shift();
  app.db.state.revision += 1;
  await expect(page.locator('#today')).toContainText("Not on today's list");
  await expect(heading(page)).toHaveText(shown);
  await page.keyboard.press('x');
  await expect.poll(() => posted(app, `/api/leads/${id}/skip`)).toHaveLength(1);
});

test('a lead without a saved message has a placeholder and saves before copy with its footer and checks', async ({ page, context, app }) => {
  const owen = app.db.today.followups[0];
  const footer = owen.message.footer.slice();
  owen.message = null;
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  const box = message(page);
  await expect(box).toHaveText('');
  await expect(box).toHaveAttribute('data-placeholder', 'Write a message, or ask Claude');
  await box.click();
  await page.keyboard.type('A fresh follow-up.');
  await page.getByRole('button', { name: 'Copy message' }).click();
  await expect.poll(() => posted(app, '/api/leads/2/message').map(r => r.body)).toEqual([
    { body: 'A fresh follow-up.' }
  ]);
  await expect(toast(page)).toContainText('Message copied');
  const copied = (await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n');
  expect(copied).toBe('A fresh follow-up.\n\n' + footer.join('\n'));
  await expect(page.locator('#today .paper')).toContainText(footer[0]);
  await expect(page.locator('#today .paper')).toContainText('Check before you send');
  await expect(page.locator('#today .paper')).toContainText('Guidance, not legal advice.');
});

test('a lead without a saved message saves before I sent it', async ({ page, app }) => {
  app.db.today.followups[0].message = null;
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  await message(page).click();
  await page.keyboard.type('Send this follow-up.');
  await page.getByRole('button', { name: 'I sent it' }).click();
  await expect.poll(() => posted(app, '/api/leads/2/sent')).toHaveLength(1);
  expect(posted(app, '/api/leads/2/message').map(r => r.body)).toEqual([{ body: 'Send this follow-up.' }]);
  const paths = app.requests.filter(r => r.path.startsWith('/api/leads/2/')).map(r => r.path);
  expect(paths.indexOf('/api/leads/2/message')).toBeLessThan(paths.indexOf('/api/leads/2/sent'));
  await expect(toast(page)).toContainText('Owen Achterberg marked as sent');
});

test('Use in another campaign offers no Undo', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });
  await panel.getByRole('button', { name: 'Use in another campaign' }).click();
  const dialog = page.getByRole('dialog', { name: 'Use Hugo Perrin in a campaign' });
  await dialog.getByRole('button', { name: 'Add to campaign' }).click();
  await expect.poll(() => posted(app, '/api/contacts/11/bet')).toHaveLength(1);
  await expect(toast(page)).toContainText('Hugo Perrin added to');
  await expect(toast(page).getByRole('button', { name: 'Undo' })).toHaveCount(0);
});

test('contact panel reply, call and snooze use the active lead and name its campaign', async ({ page, app }) => {
  app.db.contact.leads[0].status = 'closed';
  app.db.contact.leads[1].status = 'waiting';
  await open(page, app);
  await nav(page, 'Contacts');
  await page.getByRole('button', { name: 'Hugo Perrin' }).click();
  const panel = page.getByRole('dialog', { name: 'Hugo Perrin' });

  await panel.getByRole('button', { name: 'Log a reply or call' }).click();
  let dialog = page.getByRole('dialog', { name: /Log a reply.*Manufacturers planning stock in spreadsheets/ });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('What they said').fill('Sounds good');
  await dialog.getByRole('button', { name: 'Save reply' }).click();
  await expect.poll(() => posted(app, '/api/leads/15/status').map(r => r.body)).toEqual([
    { to: 'replied', detail: { type: 'reply', kind: 'interested', text: 'Sounds good', until: null } }
  ]);

  await panel.getByRole('button', { name: 'Log a reply or call' }).click();
  dialog = page.getByRole('dialog', { name: /Log a reply.*Manufacturers planning stock in spreadsheets/ });
  await dialog.getByLabel('They replied').selectOption('meeting');
  await dialog.getByLabel('Call date (optional)').fill('2027-01-20');
  await dialog.getByRole('button', { name: 'Save reply' }).click();
  await expect.poll(() => posted(app, '/api/leads/15/status').map(r => r.body)).toEqual([
    { to: 'replied', detail: { type: 'reply', kind: 'interested', text: 'Sounds good', until: null } },
    { to: 'meeting', detail: { type: 'meeting', on: '2027-01-20' } }
  ]);

  await panel.getByRole('button', { name: 'Snooze' }).click();
  dialog = page.getByRole('dialog', { name: /Snooze.*Manufacturers planning stock in spreadsheets/ });
  await dialog.getByLabel('Until when?').selectOption('week');
  await dialog.getByRole('button', { name: 'Snooze' }).click();
  await expect.poll(() => posted(app, '/api/leads/15/status').map(r => r.body)).toEqual([
    { to: 'replied', detail: { type: 'reply', kind: 'interested', text: 'Sounds good', until: null } },
    { to: 'meeting', detail: { type: 'meeting', on: '2027-01-20' } },
    { to: 'snoozed', detail: { type: 'snooze', until: '2027-01-19' } }
  ]);
  expect(posted(app, '/api/leads/11/status')).toHaveLength(0);
});

test('a new state.today reloads the page after editing ends, not while typing', async ({ page, app }) => {
  await open(page, app);
  await expect(page.locator('#today .rail p')).toHaveText('Tuesday 12 January');
  await message(page).fill('Still writing');
  app.db.state.today = '2027-01-13';
  app.db.today.date = '2027-01-13';
  app.db.today.replies[0].name = 'Wednesday Person';
  await page.waitForTimeout(2800);
  await expect(heading(page)).toHaveText('Ines Fabre');
  await expect(page.locator('#today .rail p')).toHaveText('Tuesday 12 January');
  await expect(message(page)).toHaveText('Still writing');
  await page.locator('#today .rail h1').click();
  await expect(heading(page)).toHaveText('Wednesday Person');
  await expect(page.locator('#today .rail p')).toHaveText('Wednesday 13 January');
});

test('Why now says No recent signal and shows an old signal under Earlier signal with its date', async ({ page, app }) => {
  const lead = app.db.today.replies[0];
  lead.reason_now = false;
  lead.signals[0].dated_on = '2026-09-01';
  await open(page, app);
  const fact = page.locator('#today .fact');
  await expect(fact).toContainText('No recent signal');
  await expect(fact).toContainText('Earlier signal');
  await expect(fact).toContainText(lead.signals[0].fact);
  await expect(fact).toContainText('1 Sep');
});

test('Check before you send says guidance is not legal advice', async ({ page, app }) => {
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  const checks = page.locator('#today .check-foot');
  await expect(checks).toContainText('Check before you send');
  await expect(checks.getByText('Guidance, not legal advice.', { exact: true })).toBeVisible();
});

test('the background of a country rule stands apart from the checks', async ({ page, app }) => {
  app.db.today.followups[0].rule_note = 'Invented background.';
  await open(page, app);
  await page.keyboard.press('j');
  const checks = page.locator('#today .check-foot');
  await expect(checks.getByText('About this rule: Invented background.')).toBeVisible();
  await expect(checks.locator('li').filter({ hasText: 'Invented background.' })).toHaveCount(0);
});

test('Undo stays for half a minute, and longer under the mouse', async ({ page, app }) => {
  await page.clock.install();
  await open(page, app);
  await page.keyboard.press('x');
  const undo = toast(page).getByRole('button', { name: 'Undo' });
  await expect(undo).toBeVisible();
  await page.clock.runFor(25000);
  await expect(undo).toBeVisible();
  await undo.hover();
  await page.clock.runFor(10000);
  await expect(undo).toBeVisible();
  await page.mouse.move(0, 0);
  await page.clock.runFor(3000);
  await expect(undo).toBeHidden();
});

test('Undo does not cover the Plan page', async ({ page, app }) => {
  await open(page, app);
  await page.keyboard.press('x');
  const undo = toast(page).getByRole('button', { name: 'Undo' });
  await expect(undo).toBeVisible();
  await nav(page, 'Plan');
  await expect(undo).toBeHidden();
});

test('a campaign whose plan has ended does not call the spent money approved', async ({ page, app }) => {
  Object.assign(app.db.bets.bets[0].budget, { approved_micro: 3120000, reserved_micro: 0, left_micro: 0, plan_ended: true });
  await open(page, app);
  await nav(page, 'Campaigns');
  const first = page.locator('.bet').first();
  await expect(first).toContainText('Its plan has ended. Spent $3.12.');
  await expect(first).not.toContainText('Approved');
});

test('a missing text of waiting for a colleague is shown like the other reasons', async ({ page, app }) => {
  const missing = 'Waiting for Petra Nyman at the same company';
  app.db.today.followups[0].missing = missing;
  app.db.board.cards.find(c => c.lead_id === 2).missing = missing;
  await open(page, app);
  await page.keyboard.press('j');
  await expect(heading(page)).toHaveText('Owen Achterberg');
  await expect(page.locator('#message-block-reason')).toHaveText(missing);
  await expect(page.locator('#today .paper')).toContainText(missing);
  await nav(page, 'Pipeline');
  await expect(card(page, 'Owen Achterberg')).toContainText(missing);
});

test('after a 401, switching the profile keeps unsaved text', async ({ page, app }) => {
  await open(page, app);
  await message(page).fill('Unsaved text that must stay.');
  await page.route('**/api/**', route => route.fulfill({
    status: 401,
    contentType: 'application/json',
    body: JSON.stringify({ ok: false, data: null, error: { code: 'usage', message: 'No.' }, next: [] })
  }));
  await signedOut(page);
  await page.locator('#prof').selectOption('2');
  await expect(message(page)).toHaveText('Unsaved text that must stay.');
  await expect(page.locator('#notice')).toHaveText('Open the dashboard with: pipeline open');
});

test('a name on the board opens the contact', async ({ page, app }) => {
  await open(page, app);
  await nav(page, 'Pipeline');
  const name = page.locator('#pipe .k .name').first();
  const text = await name.textContent();
  await name.click();
  await expect(page.getByRole('dialog').first()).toBeVisible();
  expect(text).not.toBe('');
});

const PLAN_STATES = {
  draft: { limit_micro: null, charged_micro: 0, reserved_micro: 0, left_micro: 0, unallocated_micro: 0, approved_at: null, log: [] },
  approved: {},
  finished: { summary: 'Seven people are ready. Wholesalers fit best.', ended_at: '2027-01-12T11:00:00Z' },
  stopped: { ended_at: '2027-01-12T11:00:00Z' }
};
function setPlan(app, state) {
  const plan = Object.assign(load('plan'), { state }, PLAN_STATES[state]);
  if (state === 'draft') {
    for (const step of plan.steps) Object.assign(step, { state: 'todo', note: '' });
    for (const c of plan.campaigns) {
      for (const key of Object.keys(c)) if (typeof c[key] === 'number' && key !== 'campaign_id') c[key] = 0;
    }
  }
  app.db.plan = plan;
  return plan;
}
const openPlan = async (page, app) => {
  await open(page, app);
  await nav(page, 'Plan');
};
const planPage = page => page.locator('#plan');
const budget = page => page.getByLabel('Budget in US dollars');

test('no plan says what to tell Claude, and shows no notice', async ({ page, app }) => {
  await openPlan(page, app);
  await expect(planPage(page)).toContainText('Tell Claude what you sell, to whom and where.');
  await expect(page.locator('#notice')).toBeHidden();
});

test('a draft plan explains the steps and the money, and Approve sends the amount', async ({ page, app }) => {
  const plan = setPlan(app, 'draft');
  await openPlan(page, app);
  const box = planPage(page);
  await expect(box.locator('h1')).toHaveText('Here is what will happen');
  await expect(box.locator('.steps li')).toHaveCount(5);
  for (const text of [
    plan.campaigns[0].title, 'food wholesaler', 'Head of operations, Owner', 'Ireland and France', plan.campaigns[0].evidence,
    'Stops when the budget is used or no good companies are left',
    'Never sends anything. Never spends more than you approve.',
    'Claude then runs all the steps on its own. You can stop it at any time.'
  ]) await expect(box).toContainText(text);
  await expect(budget(page)).toHaveValue('10.00');
  await expect(box).toContainText('Our guess: enough to find about 43 people to write to.');
  await budget(page).fill('0.30');
  await expect(box).toContainText('about 1 person to write to.');
  await budget(page).fill('0.10');
  await expect(box).toContainText('probably not enough to find one person.');
  for (const [wrong, why] of [['', 'Enter a budget'], ['ten', 'Enter a budget'], ['0', 'more than 0']]) {
    await budget(page).fill(wrong);
    await page.getByRole('button', { name: 'Approve and start' }).click();
    await expect(toast(page)).toContainText(why);
  }
  expect(app.requests).toHaveLength(0);
  await budget(page).fill('12.5');
  await page.getByRole('button', { name: 'Approve and start' }).click();
  await expect(box.locator('h1')).toHaveText('Next, step 1 of 5: Find companies');
  expect(app.requests).toEqual([{ method: 'POST', path: '/api/plan/1/approve', body: { budget_usd: '12.50' } }]);
  await expect(toast(page)).toContainText('Approved, up to $12.50.');
  await expect(toast(page).getByRole('button', { name: 'Undo' })).toHaveCount(0);
  await expect(page.locator('#notice')).toBeHidden();
});

test('a waiting plan shows a notice on every page, with a button to it', async ({ page, app }) => {
  setPlan(app, 'draft');
  await open(page, app);
  const notice = page.locator('#notice');
  for (const name of ['Pipeline', 'Campaigns', 'Contacts', 'Plan', 'Today']) {
    await nav(page, name);
    await expect(notice).toContainText('A plan is waiting for your approval');
  }
  await notice.getByRole('button', { name: 'See the plan' }).click();
  await expect(planPage(page).locator('h1')).toHaveText('Here is what will happen');
});

test('a running plan shows the step, the money, each campaign and what happened', async ({ page, app }) => {
  setPlan(app, 'approved');
  await openPlan(page, app);
  const box = planPage(page);
  await expect(box.locator('h1')).toHaveText('Step 3 of 5: Find the right people');
  await expect(box.locator('[aria-current=step]')).toContainText('Doing now');
  await expect(box.locator('.steps li').first()).toContainText(/24 found.*Done/);
  await expect(box.locator('.money')).toContainText('$1.20 spent of $10.00');
  await expect(box.locator('.money')).toContainText('$8.75 left');
  expect(await box.locator('progress').evaluate(n => n.position)).toBeCloseTo(0.12);
  const numbers = box.locator('.card', { hasText: 'Order desks at wholesalers' }).locator('.nums > div');
  await expect(numbers).toHaveText(['14companies found', '9that fit', '12people', '6with a checked email', '$0.90spent', '$4.00set aside']);
  await expect(box.locator('.log li')).toHaveCount(2);
  await expect(box.locator('.log')).toContainText('Moved $1.00 here');
});

test('Stop asks first, and Cancel sends nothing', async ({ page, app }) => {
  setPlan(app, 'approved');
  await openPlan(page, app);
  const dialog = page.getByRole('dialog', { name: 'Stop the plan?' });
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
  expect(app.requests).toHaveLength(0);
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await dialog.getByRole('button', { name: 'Yes, stop the plan' }).click();
  await expect(planPage(page).locator('h1')).toHaveText('The plan was stopped');
  expect(app.requests.map(r => r.path)).toEqual(['/api/plan/1/stop']);
});

test('Raise the budget takes a new total above the old one', async ({ page, app }) => {
  setPlan(app, 'approved');
  await openPlan(page, app);
  await page.getByRole('button', { name: 'Raise the budget' }).click();
  const dialog = page.getByRole('dialog', { name: 'Raise the budget' });
  const total = dialog.getByLabel('New total in US dollars');
  await expect(total).toHaveValue('10.00');
  await dialog.getByRole('button', { name: 'Approve the new total' }).click();
  await expect(toast(page)).toContainText('Enter more than $10.00.');
  expect(app.requests).toHaveLength(0);
  await total.fill('15');
  await dialog.getByRole('button', { name: 'Approve the new total' }).click();
  await expect(dialog).toBeHidden();
  await expect(planPage(page).locator('.money')).toContainText('$1.20 spent of $15.00');
  expect(posted(app, '/api/plan/1/approve').map(r => r.body)).toEqual([{ budget_usd: '15.00' }]);
});

for (const [state, title] of [['finished', 'The plan is finished'], ['stopped', 'The plan was stopped']]) {
  test(`a ${state} plan shows the result and leads to Today`, async ({ page, app }) => {
    const plan = setPlan(app, state);
    await openPlan(page, app);
    const box = planPage(page);
    await expect(box.locator('h1')).toHaveText(title);
    if (plan.summary) await expect(box).toContainText(plan.summary);
    await expect(box).toContainText('$1.20 spent of $10.00');
    await expect(box).toContainText('7 people have a checked email');
    await expect(page.locator('#notice')).toBeHidden();
    await box.getByRole('button', { name: 'Go to Today' }).click();
    await expect(heading(page)).toHaveText('Ines Fabre');
  });
}

test('the plan page follows Claude by itself', async ({ page, app }) => {
  const plan = setPlan(app, 'approved');
  await openPlan(page, app);
  await expect(planPage(page).locator('h1')).toContainText('Step 3 of 5');
  plan.steps[2].state = 'done';
  plan.steps[3].state = 'doing';
  app.db.state.revision += 1;
  await expect(planPage(page).locator('h1')).toHaveText('Step 4 of 5: Find and check emails', { timeout: 6000 });
});

test('the plan page waits while the budget is typed, and keeps the amount after', async ({ page, app }) => {
  const plan = setPlan(app, 'draft');
  await openPlan(page, app);
  await budget(page).fill('4');
  plan.campaigns[0].title = 'Order desks at bakeries';
  app.db.state.revision += 1;
  await page.waitForTimeout(2800);
  await expect(planPage(page)).toContainText('Order desks at wholesalers');
  await expect(budget(page)).toBeFocused();
  await page.locator('#plan-title').click();
  await expect(planPage(page)).toContainText('Order desks at bakeries');
  await expect(budget(page)).toHaveValue('4');
});

test('a reload does not swallow a click on Approve', async ({ page, app }) => {
  const plan = setPlan(app, 'draft');
  await openPlan(page, app);
  await budget(page).fill('4');
  plan.campaigns[0].title = 'Order desks at bakeries';
  app.db.state.revision += 1;
  await page.waitForTimeout(2800);
  await page.getByRole('button', { name: 'Approve and start' }).hover();
  await page.mouse.down();
  await page.waitForTimeout(500);
  await page.mouse.up();
  await expect.poll(() => posted(app, '/api/plan/1/approve').map(r => r.body)).toEqual([{ budget_usd: '4.00' }]);
});

test('Today says when Claude stopped working on the plan', async ({ page, app }) => {
  setPlan(app, 'approved');
  app.db.state.agent = 'away';
  await open(page, app);
  await expect(page.locator('#notice')).toContainText('Claude is not working right now. Ask it to continue the plan: step 3 of 5');
});

test('Today shows what Claude is doing, with a link to the plan', async ({ page, app }) => {
  setPlan(app, 'approved');
  await open(page, app);
  const line = page.locator('#notice').getByRole('button');
  await expect(line).toHaveText('Claude is working: step 3 of 5, find the right people. $1.20 of $10.00');
  await nav(page, 'Pipeline');
  await expect(page.locator('#notice')).toBeHidden();
  await nav(page, 'Today');
  await line.click();
  await expect(planPage(page).locator('h1')).toHaveText('Step 3 of 5: Find the right people');
});

test('an empty Today says what comes next', async ({ page, app }) => {
  for (const list of ['replies', 'followups', 'first_messages']) app.db.today[list] = [];
  for (const [state, title] of [
    [null, 'Nobody to write to'], ['draft', 'Your plan comes first'],
    ['approved', 'Claude is looking for people'], ['finished', 'You are done for today']
  ]) {
    if (state) setPlan(app, state);
    if (state === null) await page.goto(app.url);
    else await page.reload();
    await expect(page.locator('#today .clear h1')).toHaveText(title);
  }
});

test('Today lists all ready people and suggests how many to write to', async ({ page, app }) => {
  const { today } = app.db;
  for (let i = 0; i < 6; i++) today.first_messages.push({ ...today.first_messages[0], lead_id: 50 + i, person_id: 50 + i, name: `Person ${i}` });
  await page.goto(app.url);
  await expect(page.locator('.rail h1')).toHaveText('10 people today');
  await expect(page.locator('.rail .q')).toHaveCount(10);
  await expect(page.locator('.rail h2').last()).toHaveText('First messageSuggested today: 1, from your weekly goal');
  today.suggested_today = 8;
  await page.reload();
  await expect(page.locator('.rail h2').last()).toHaveText('First message');
});

test('the side column shows every signal and all that is known', async ({ page, app }) => {
  const lead = app.db.today.replies[0];
  lead.signals.push({ ...lead.signals[0], id: 90, fact: 'Opened a second office.', dated_on: '2026-12-01' });
  lead.warning = 'This address is shared by a team.';
  await open(page, app);
  const side = page.locator('#today .side');
  await expect(side.locator('h2')).toHaveText(['Why now', 'Why this person', 'Our guess, not confirmed', 'About', 'History']);
  await expect(side.locator('.sig')).toHaveCount(2);
  for (const text of [
    'Opened a second office.', 'Good fit', lead.fit_reason, lead.industry, lead.size, `${lead.city}, ${lead.country}`,
    lead.domain, 'Verified', `${lead.source_label}, 4 Jan`, lead.warning
  ]) await expect(side).toContainText(text);
  await expect(side.getByRole('link', { name: lead.domain })).toHaveAttribute('href', `https://${lead.domain}`);
});

test('the side column leaves out what is not known', async ({ page, app }) => {
  Object.assign(app.db.today.replies[0], {
    signal: null, signals: [], reason_now: false, why_person: '', guess: '', fit: null, fit_reason: '', industry: '', size: '',
    city: '', country: '', domain: null, routes: [], source_label: '', source_url: '', found_on: '', warning: null, history: []
  });
  await open(page, app);
  await expect(page.locator('#today .side section')).toHaveCount(0);
  await expect(page.locator('#today')).not.toContainText(/not recorded/i);
});

test('a campaign in an open plan shows its share, not the budget form', async ({ page, app }) => {
  const plan = setPlan(app, 'approved');
  plan.campaigns[1].campaign_id = 3; // a suggested one
  await open(page, app);
  await nav(page, 'Campaigns');
  const first = page.locator('.bet').nth(0);
  await expect(first).toContainText('Its share of the plan: $4.00. Spent $0.90, left $3.05.');
  const suggested = page.locator('.bet').nth(2);
  await expect(suggested.getByRole('button', { name: 'Start this campaign' })).toHaveCount(0);
  await suggested.getByRole('button', { name: 'See the plan' }).click();
  await expect(planPage(page).locator('h1')).toContainText('Step 3 of 5');
});

for (const [name, button, only, file] of [
  ['Today', 'Export today', 'today', 'pipeline-today.xlsx'], ['Pipeline', 'Export pipeline', 'pipeline', 'pipeline-board.xlsx']
]) {
  test(`${button} downloads that sheet`, async ({ page, app }) => {
    await open(page, app);
    await nav(page, name);
    const asked = page.waitForRequest('**/api/export.xlsx*');
    const download = page.waitForEvent('download');
    await page.getByRole('button', { name: button }).click();
    expect(new URL((await asked).url()).search).toBe(`?only=${only}`);
    expect((await asked).headers()['x-pipeline-token']).toBe(app.token);
    expect((await download).suggestedFilename()).toBe(file);
  });
}

for (const width of [1280, 390]) {
  test(`every plan state fits ${width} pixels`, async ({ page, app }, info) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(app.url);
    for (const state of [null, ...Object.keys(PLAN_STATES)]) {
      if (state) setPlan(app, state);
      await page.reload();
      for (const name of ['Today', 'Plan', 'Campaigns', 'Pipeline']) {
        await nav(page, name);
        await expect(page.locator('.view.on')).not.toContainText('Loading');
        const wide = await page.evaluate(() => [document.documentElement, document.querySelector('.view.on')]
          .filter(n => n.scrollWidth > n.clientWidth).length);
        expect.soft(wide, `${name}, ${state}`).toBe(0);
      }
    }
  });
}

test('a first message has a subject to edit and copy, and it is saved before sending', async ({ page, context, app }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const lead = app.db.today.first_messages[0];
  lead.message.subject = 'Order entry';
  await open(page, app);
  await expect(page.locator('#subject')).toHaveCount(0); // a reply comes first in the list
  await page.locator('.rail .q', { hasText: lead.name }).click();
  await expect(page.locator('#subject')).toHaveValue('Order entry');
  await page.locator('#subject').fill('How you enter orders');
  await page.getByRole('button', { name: 'I sent it' }).click();
  await expect.poll(() => posted(app, `/api/leads/${lead.lead_id}/sent`)).toHaveLength(1);
  const order = app.requests.filter(r => r.path.startsWith(`/api/leads/${lead.lead_id}/`)).map(r => r.path.split('/').pop());
  expect(order).toEqual(['message', 'sent']);
  expect(posted(app, `/api/leads/${lead.lead_id}/message`)[0].body).toEqual({ body: lead.message.body, subject: 'How you enter orders' });
});

test('the plan names its companies and why some were dropped', async ({ page, app }) => {
  setPlan(app, 'approved');
  app.db.companies = [
    { company_id: 2, name: 'Bluefen Travel', city: '', country: 'Ireland', fit: false, fit_reason: 'Sells only to consumers.' },
    { company_id: 1, name: 'Kestrel Foods', city: 'Cork', country: 'Ireland', fit: true, fit_reason: 'Takes orders by phone.' }
  ];
  await open(page, app);
  await nav(page, 'Plan');
  await page.getByText('Which companies, and why').first().click();
  const items = page.locator('.cos').first().locator('li');
  await expect(items).toHaveCount(2);
  await expect(items.first()).toContainText('Kestrel Foods');
  await expect(items.last()).toContainText('Dropped');
  await expect(items.last()).toContainText('Sells only to consumers.');
  app.db.plan.charged_micro += 10000; // Claude goes on working, and the list stays open
  app.db.state.revision += 1;
  await page.waitForTimeout(2800);
  await expect(items).toHaveCount(2);
});

test('on a phone, choosing a person on Today shows their message', async ({ page, app }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, app);
  const name = app.db.today.first_messages[0].name;
  await page.locator('.rail .q', { hasText: name }).click();
  await expect(page.locator('#today .det h1')).toHaveText(name);
  await expect(page.locator('#today .det h1')).toBeInViewport();
});
