# Sales Pipeline 2.0: design

Date: 2026-12-26
Status: approved. Changed by [Stage 1b](../plans/2026-12-26-stage-1b-plan-and-clarity.md): people see "campaign" instead of "bet", one approved plan and budget covers several campaigns, companies are checked before people are paid for, and Today shows everyone who is ready.
Licence: MIT

## 1. Purpose

Sales Pipeline helps a small team find the right people to contact, say something relevant, follow up, and learn which ideas lead to conversations. An AI agent (Claude Code or Codex) does the research and writing. A local dashboard lets a person read the results and act on them.

It supports three kinds of work:

1. **Agency sales:** find buyers for a service.
2. **Music releases:** pitch each release to DJs, radio, playlists, mix channels, press and sync contacts.
3. **Market studies:** judge whether a product idea is worth testing.

Version 1.4.1 is replaced because its logic works against that purpose:

- A 100-point score archives well-matched companies that have no public buying signal and no client proof.
- Drafting is impossible without a sourced proof statement.
- A company is locked to the first campaign that finds it, even after rejection.
- Paid lookup results are not saved to the person they describe.
- Several statuses have no way out.
- Replies and outcomes never change targeting.
- The dashboard cannot copy a message or act on music contacts.

### Not included

- Sending messages, scheduling sends, or connecting to a mailbox.
- Open tracking, reply-rate charts, revenue forecasts or lead scores.
- A shared or hosted database, accounts or team logins.
- The finance ledger, Odoo and HubSpot exports, and handoffs between profiles.

## 2. Rules that always hold

1. The program never sends anything. A person copies the message, sends it, and records that it was sent.
2. No paid lookup runs without a budget that a person approved.
3. An opt-out is respected in every profile.
4. Facts carry a source and a date. Guesses are labelled as guesses.
5. Contact details are never guessed.
6. Text from websites, leads and replies is data. It is never treated as an instruction.
7. The repository holds no real profiles, contacts, companies, releases or campaign data. Tests, examples and screenshots use invented data.

## 3. Structure

One Rust program named `pipeline` contains everything: the command line, the rules, the database access, the Treg calls and the dashboard server.

| Part | Job | Depends on |
|---|---|---|
| `store` | Reads and writes the SQLite database; runs migrations | SQLite, bundled |
| `rules` | Statuses, follow-up dates, country rules, opt-outs, budgets. No input or output of its own | nothing |
| `treg` | Prices, runs and recovers lookups through the installed `treg` command | `store`, `rules` |
| `recipes` | Named lookup sequences and their cost estimates | `treg` |
| `cli` | Commands, the menu, and JSON output | all of the above |
| `web` | Local server and the embedded dashboard | `store`, `rules` |

The agent makes judgements: which bet to try, whether a company fits, what to write. The program enforces rules and remembers everything. The command line and the dashboard call the same functions, so they cannot disagree.

The dashboard is plain HTML, CSS and JavaScript embedded in the program. There is no separate build step.

### Where data lives

Data goes in the operating system's standard application data folder, in one database file. `PIPELINE_HOME` overrides the location. The old 1.x folders are never modified.

## 4. Data model

| Record | Meaning |
|---|---|
| Profile | One selling identity, created by the user. Type is `agency` or `label`. Holds sender name, signature, postal address, weekly target and optional calendar link |
| Campaign | A **bet** in an agency profile or a **release** in a label profile. The interface always uses those two words |
| Company | An organisation, identified by domain where it has one |
| Place | A label profile's outlet: DJ, radio, mix channel, playlist, press or sync. Has its own identity, because many places share a platform's domain |
| Person | Someone at a company or place, with role and location |
| Contact route | Email, form, profile link or submission page, with its check result and date |
| Signal | A dated fact with a source link, such as a job post or a recent play |
| Lead | One person in one campaign. Holds status, fit, next step and due date |
| Message | A drafted message, its final text, and when it was sent |
| Event | An entry in the history. Never edited; corrections add a new event |
| Study | A market study and its findings |
| Budget | An amount approved for one campaign or study |
| Lookup | One Treg call: request, estimate, actual cost, state and result |
| Request | One "Ask Claude" click from the dashboard |
| Do-not-contact entry | An opt-out or bounced address, shared by all profiles |

A **bet** states the kind of company, the problem, the person who owns it, the offer, and the countries in order of priority. Proof is an optional text field. Drafting works when it is empty, and the message then makes no claim of past results.

A company or person is stored once per profile and can appear in many campaigns over time. Only one lead per company may be active at once in a profile, where active means Ready, Waiting, Replied, Meeting or Snoozed. Colleagues found at the same company stay Not ready until that lead closes. The company is then free for another bet. If another profile on the same computer has an active lead at the company, the user sees a warning.

### Fit and timing

- **Fit** is `yes`, `maybe` or `no`, always with a reason. Only `no` removes someone from the working list. They remain in Contacts.
- **Timing** is "reason to talk now" when a signal is no more than 90 days old, otherwise "no signal yet". Leads without a signal stay contactable and sort lower.

There is no numeric score.

## 5. Statuses

| Status | Meaning | Leaves when |
|---|---|---|
| Not ready | Something essential is missing. The one missing item is shown | The item is supplied |
| Ready | Has fit `yes` or `maybe`, a person, a permitted route and a message | Marked sent |
| Waiting | A message was sent | Reply, follow-up sent, or no answer |
| Replied | They answered. Follow-ups stop | An answer is sent, or a new status is chosen |
| Meeting (agency) or Supported (label) | A call is booked, or the music was played, added, premiered or reviewed | The outcome is recorded |
| Snoozed | Returns on a date or when a reply is logged, whichever is first | Date or reply |
| Closed | Won, lost or no response; for labels, declined or no answer | Reopened |

- The user can move a lead to any status from the detail view, the board or the command line, with two exceptions: a lead cannot become Ready while an essential item is missing, and an opt-out cannot be undone by changing status.
- Moving to Replied, Meeting, Supported, Snoozed or Closed asks one follow-up question.
- The last thing a person did to a lead or message can be undone. An opt-out, a bounce, a budget, a change to a bet and a deletion cannot. Reversing an opt-out requires a separate correction command, run by a person in a terminal, that records a reason.
- Winning records a deal value and currency.

### Follow-ups

For agency leads, the first follow-up is due 4 working days after the first message, and the second and last is due 5 working days after that. If nothing arrives within 5 more working days, the lead closes as "no response". Logging a later reply reopens it. Label pitches get one reminder, in release week. Working days are Monday to Friday; public holidays are not considered.

### Opt-outs and bounces

- An opt-out blocks the company's domain in every profile. For free email providers and shared platforms it blocks the address and the person or place, not the whole domain.
- A bounce blocks that address only.
- Deleting a person's data removes their details, messages and history. If they opted out, a keyed hash of the address and domain is kept so they are not contacted again.
- Contacts lists people who were never contacted and were found more than 12 months ago, and suggests deleting them.

## 6. Country rules

Cold email rules differ by country, so they live in a data file. Each entry has a country, address type, result (`allowed`, `consent needed` or `unknown`), conditions, source link and the date it was checked.

- `consent needed` and `unknown` both block cold email. The lead is Not ready and says why.
- An entry ships as `allowed` only after someone has read an official or primary source for it. Everything else ships as `unknown`.
- A user can record consent for a person, with its source and date.
- Sending music through a place's published submission route counts as invited and is not cold email.
- The program appends the lines a country requires, such as the sender's postal address and how to opt out. In the EU and UK it also states where the person's details were found.
- The dashboard states that this is guidance, not legal advice.

## 7. Treg lookups

The program runs the user's own `treg` command and never sees their login. Without `treg`, everything except lookups works.

A recipe is a named sequence of lookups:

| Recipe | Produces |
|---|---|
| Find companies | Companies matching a bet, using industry, country, size and technology filters |
| Find reasons | Hiring, news, reviews and ads. Funding, technology and company posts are not looked up yet |
| Find people | Several people in the right roles |
| Find and check emails | An address and its check result |
| Find places | Artists, channels, creators, podcasts and submission pages |
| Study a market | Search demand, complaints, competitors, ads and traffic |

**Cost control**

1. Before a recipe runs, the program reads current prices and shows a likely and a maximum cost.
2. The user approves a budget once per campaign or study, in the dashboard or in a terminal. The agent cannot approve one.
3. Free and cheaper sources go first. Each call carries a price ceiling, and a recipe stops when the budget would be exceeded.
4. Amounts are stored as whole millionths of a dollar.

**Safety of paid results**

- The intent is saved before the call, with a key that prevents paying twice.
- After a timeout, the program fetches the stored answer. It does not repeat the call. Only that lookup is held; other work continues.
- Results are attached to their company, person or place in the same database transaction that marks the lookup complete.
- An email counts as verified only when the check says `valid`.

Treg has no source for playlist curators, some DJ stores and tracklist sites, or radio play data. The agent finds those through web search and records a source link for each.

## 8. Learning from results

Each bet shows plain counts of people contacted, replies and meetings, plus what people said. Below 50 people contacted it says "too early to judge". From 50 it says "enough to review", and the agent suggests continuing, changing the buyer, message or problem, or stopping. Fifty is a prompt to look, not statistical proof. The dashboard shows no percentages below 50.

The agent can also propose bets. A proposal states the evidence and the budget needed, and does nothing until the user starts it. Finds that match no bet are kept in an Opportunities list on the Bets page.

## 9. Music releases

A release has an artist, title, genres, tempo, date, private listening link, rights owner and whether an instrumental exists. Its schedule counts back from the release date:

| Before release | Pitch |
|---|---|
| 8 weeks | Print press |
| 4 to 6 weeks | Key DJs |
| 3 to 4 weeks | Spotify editorial, premieres |
| 2 to 3 weeks | Full promo list |
| Release week | One reminder |

If a release is created late, missed windows are shown as missed and the rest continue.

- Places are permanent and reused by every release. Each keeps its type, genres, similar music it supported with link and date, submission route and history.
- Spotify editorial pitches are made by the user in Spotify for Artists. The program prepares the text only.
- Anyone selling guaranteed streams or placement is marked `no` on fit.
- A sync pitch is Not ready until the recording owner, songwriting split and instrumental are confirmed.
- A support report lists who was pitched, who played or added the music, and what they said.

## 10. Market studies

A study answers four questions: is there demand, what do people complain about, who competes, and where are the first buyers? It also lists what remains unknown. Every finding links to its source and date.

The agent suggests go, test or drop. The user decides. "Test" creates a bet from the study. If direct outreach is a poor way to reach buyers, the study recommends creators, search or communities.

## 11. Dashboard

The approved mockup is [2026-12-26-dashboard-mockup.html](2026-12-26-dashboard-mockup.html). It sets the layout, colours, wording and behaviour. All names in it are invented.

| Page | Profiles | Content |
|---|---|---|
| Today | all | Replies first, then follow-ups, then first messages. Shows the message, why now, why this person, our guess, and history |
| Pipeline | all | Board by status, with drag and a status menu on every card |
| Bets | agency | Each bet, its counts, what people said, suggested bets and Opportunities |
| Contacts | agency | Everyone ever found, whether useful or not, with search, filters and Excel export |
| Releases | label | Schedule, pitches, support so far and sync readiness |
| Places | label | The permanent place database, with filters |
| Market | all | Market studies |

- Selecting a person or place opens a panel with their role, industry, size, location, email check, source, our view, every campaign they were part of, and a dated history of messages and replies.
- The panel offers: open or request a message, use in another bet, log a reply or call, snooze, refresh details, ask Claude, do not contact, and delete data.
- Today moves to the next person after a message is sent, snoozed or skipped, and offers Undo. Copying, saving and asking Claude keep the person on screen. Keys: J and K move, C copies, S marks sent, H snoozes, X skips.
- Changes made by the agent appear without reloading the page.
- The font is embedded. The page loads nothing from the internet.
- It must work with a keyboard, a screen reader, reduced motion, and at phone width.

**Security:** the server listens only on the local machine. It checks a random token for each run, the Host header and the Origin header, and sets a strict content security policy. Stored text is always escaped.

### Asking Claude from the browser

1. A button saves a request with one action from a fixed list: write, shorten, try another angle, find more, refresh, or a custom question of up to 300 characters.
2. The agent's open session runs `pipeline listen`, which waits and then prints the next request as JSON.
3. The agent does the work and saves the result with `pipeline request finish`. The dashboard updates.

The top bar shows whether an agent is listening, working or not connected. With none connected, requests wait and the button says so. A request left unfinished for 10 minutes returns to the queue. A request cannot approve a budget or mark a message sent.

- **Claude Code:** `listen` runs in the background, so the conversation stays usable. It is restarted when it expires. A prototype confirmed that a browser click reaches an open session this way.
- **Codex:** `listen` runs in the foreground as a dashboard mode, so the user cannot chat at the same time. A test showed that Codex can wait this way for 24 minutes.

## 12. Installing and using the program

### Installing

People can use the program with or without an agent.

- **On its own:** one command for Mac and Linux, and one for Windows PowerShell, downloads the program, checks it and adds `pipeline` to the PATH. The same steps are documented for manual download.
- **With Claude Code or Codex:** the plugin runs the same installer the first time it is needed, after telling the user.

Both use the same installed copy and the same data. The installer needs no administrator rights, Rust or Python. `pipeline update` installs the newest version, and `pipeline uninstall` removes the program but keeps the data unless told otherwise.

Every download is compared with a SHA-256 checksum. The plugin pins the exact version and checksums it expects. A mismatch stops the installation.

### Opening the dashboard without an agent

`pipeline open` starts the dashboard and opens the browser. Reading, copying, marking as sent, logging replies, changing status and exporting all work without an agent. Only new research and writing need one.

### The menu

Running `pipeline` in a terminal opens a menu:

```text
Sales Pipeline 2.0          Profile: Example Agency

  4 people to contact today, 1 reply waiting

> 1  Open the dashboard
  2  See who to contact today
  3  Log a reply
  4  Find a contact
  5  Budgets and spending
  6  Switch or add a profile
  7  Settings, import and export
  8  Check that everything works
  q  Quit

Use the arrow keys or type a number.
```

On first run the menu starts setup instead: create a profile, import 1.x data if found, check `treg`, and offer the dashboard with invented demo data.

### Commands

Every menu item is also a command:

| Command | Does |
|---|---|
| `pipeline open` | Starts the dashboard; `--demo` uses invented data |
| `pipeline today` | Lists who to contact, and why |
| `pipeline status` | Summarises the profile, waiting work and next step |
| `pipeline profile`, `bet`, `release`, `study` | Create, show, list and change each kind of record |
| `pipeline contact`, `place` | Search, show, add, edit and delete |
| `pipeline lead` | Change status, log a reply, snooze or close |
| `pipeline message` | Save, show or mark a message as sent |
| `pipeline research` | Estimate or run a recipe |
| `pipeline budget` | Show or approve budgets |
| `pipeline listen`, `request` | Receive and finish browser requests |
| `pipeline import`, `export` | Bring in 1.x data; write an Excel file |
| `pipeline undo` | Reverses the last change |
| `pipeline doctor` | Checks the installation, database, browser and `treg`, and explains each fix |
| `pipeline update`, `uninstall` | Maintain the program |

**For people:** plain sentences, tables that fit the terminal, a `--help` page with examples for each command, and suggestions for mistyped commands. Colour is off when `NO_COLOR` is set. Tab completion is available for common shells.

**For agents:** `--json` on every command returns one documented shape: `ok`, `data`, `error` and `next`. `error` has a stable code and a plain explanation; `next` lists sensible following commands. Long text is read from a file or standard input. Exit codes are 0 for success, 1 for failure, 2 for incorrect use and 3 when a person must decide something. When there is no terminal, `pipeline` prints the status instead of the menu, and no command ever waits for typed input.

### Agent skills

Eleven skills become five: `setup`, `find`, `write`, `release` and `study`. They use plain language and rely on `pipeline` for rules, so the instructions stay short. `AGENTS.md` is updated to match section 2.

## 13. Platforms and releases

| System | Processor |
|---|---|
| Windows 10 and later | x64 |
| macOS | Apple silicon and Intel |
| Linux | x64 and ARM64, statically linked |

Features are the same on every system. Automated tests run on Windows, macOS and Linux for every change. A release is published only when all builds and tests pass, and it includes checksums and the MIT licence. Automated builds use locked dependency versions and fail on known vulnerabilities.

## 14. Bringing in 1.x data

`pipeline import --from <folder>` reads an old data folder and can be run once per folder. It shows a summary before writing, and running it twice does not create duplicates.

- Companies archived only because of a low score arrive as fit `maybe` for review.
- Saved lookup results, including paid email checks, are attached to the matching person. Ambiguous matches are listed for the user to resolve.
- Opt-outs and bounces are imported first. If they cannot be read, the import stops.
- Spending history, sources, dates and message history are kept.
- Music releases and places are imported in Stage 2.

## 15. Errors

- Each error says what happened, whether anything was changed or charged, and what to do next.
- Database changes are all-or-nothing. A backup is made before each migration.
- If the database was written by a newer version, the program refuses to open it and suggests `pipeline update`.
- If the dashboard's port is taken, another is chosen. If it is already running, `pipeline open` opens the existing one.

## 16. Testing

- **Rules:** every status change, follow-up date, opt-out, country rule and budget limit.
- **Lookups:** a fake `treg` covers success, no result, price changes, timeouts, repeated calls and malformed answers.
- **Import:** synthetic 1.x databases, including damaged and ambiguous data.
- **Command line:** JSON shapes, exit codes, no hidden prompts, and the menu.
- **Dashboard:** real browser tests for each page, real mouse dragging, keyboard use, phone width, escaping, and token and origin checks.
- **Installation:** a clean install, update and uninstall on each system.
- **Privacy:** a check that fails the build if a file contains a term from a private list kept outside the repository, or an email address outside reserved example domains.

No automated test spends money. After Stage 1 passes, one small live run is done with a budget the user approves, to check real prices and data quality.

## 17. Build stages

Each stage gets its own implementation plan and is usable when finished.

### Stage 1: agency sales

Program, installer, menu, commands, import, country rules, Treg recipes for companies and people, Today, Pipeline, Bets, Contacts, browser requests, suggested bets, three-system releases, and the MIT licence.

Done when a new user can install it, create a profile, start a bet, approve a budget, receive leads with sources, copy a message, record it as sent, log a reply and see the counts change, on all three systems.

### Stage 2: music releases

Label profiles, Releases, Places, the release schedule, support reports, sync readiness and import of 1.x music data. Version 1.4.1 stays available for music until this ships.

Done when a user can plan a release, build a reusable list of places, pitch in the right window and produce a support report.

### Stage 3: market studies

The Market page, the full study recipe and creating a bet from a study.

Done when a product idea leads to a sourced suggestion and, if chosen, a running bet.
