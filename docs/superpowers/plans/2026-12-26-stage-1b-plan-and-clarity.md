# Sales Pipeline 2.0, Stage 1b: one plan, shared budget, clearer screens

Date: 2026-12-26. Status: approved by the user. This changes the Stage 1 [design](../specs/2026-12-26-sales-pipeline-2-design.md) where the two differ.

**Why:** in the first real campaign the user did not know what would happen next, "bet" confused them, Today hid ready people, money was spent on people in the wrong country, a leftover budget was not used, and the first emails read like a pitch.

## Words

- Every text a person sees says **campaign**, not "bet": dashboard, command output, help, errors, export, documents.
- Rust names, JSON keys, API paths, database names and `bet` in recipe files stay as they are.
- The command is `pipeline campaign`; `pipeline bet` still works as a hidden alias. `--campaign` replaces `--bet`, which still works as a hidden alias.

## Database version 2

`schema.sql` holds the newest schema. An older database is migrated by `src/store/migrate_2.sql`, in the existing transaction, after the existing backup. A test proves that a filled version 1 database keeps all its rows and gets the same tables, columns and indexes as a new one.

```sql
CREATE TABLE plans(id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL REFERENCES profiles(id),
  state TEXT NOT NULL CHECK(state IN ('draft','approved','finished','stopped')),
  suggested_micro INTEGER NOT NULL CHECK(suggested_micro > 0), limit_micro INTEGER,
  steps TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL,
  approved_via TEXT, approved_at TEXT, ended_at TEXT) STRICT;
CREATE UNIQUE INDEX one_open_plan ON plans(profile_id) WHERE state IN ('draft','approved');
CREATE TABLE plan_campaigns(plan_id INTEGER NOT NULL REFERENCES plans(id),
  campaign_id INTEGER NOT NULL REFERENCES campaigns(id), spent_before_micro INTEGER NOT NULL DEFAULT 0,
  allocated_micro INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(plan_id,campaign_id)) STRICT;
CREATE TABLE plan_log(id INTEGER PRIMARY KEY, plan_id INTEGER NOT NULL REFERENCES plans(id),
  campaign_id INTEGER REFERENCES campaigns(id), text TEXT NOT NULL, at TEXT NOT NULL) STRICT;
ALTER TABLE campaign_companies ADD COLUMN fit TEXT CHECK(fit IN ('yes','no'));
ALTER TABLE campaign_companies ADD COLUMN fit_reason TEXT NOT NULL DEFAULT '';
```

## Money rules (the program enforces them, not the agent)

1. Only a person approves a plan: in the dashboard, or in a terminal. Without a terminal the command returns exit code 3 and changes nothing, like `budget approve`.
2. The sum of `allocated_micro` over a plan's campaigns never exceeds `limit_micro`.
3. A campaign's allocation is never less than what it has charged and reserved since the plan was approved.
4. An allocation is written as a normal `budgets` row: `limit = spent_before + allocated`, `approved_via = "plan N"`. The existing check in `recipes` then limits every call. Do not add a second check.
5. `spent_before_micro` is what the campaign had charged and reserved at approval.
6. Approval starts all the plan's campaigns and gives each an equal share of **half** the limit, rounded down. The other half stays unallocated until the agent moves it.
7. Approving an approved plan again sets a new limit. It cannot be below the sum of the allocations.
8. `approve_budget` for a campaign in an open plan is refused: "This campaign is part of a plan. Change the plan's budget instead."
9. Finishing or stopping a plan sets every allocation to what was charged and reserved, so nothing more can be spent. Stopping also stops the campaigns. Finishing leaves them running. A budget row needs a limit above 0, so use at least 1 micro.
10. Approving, finishing and stopping cannot be undone with `undo`.

## Company check before paying for people

- A company in a campaign is not checked, `yes` or `no`, always with a reason when checked.
- Lookups for each company skip `no`, and count them as skipped. In a campaign that is in an approved plan they also skip companies that are not checked. Lookups for each person skip people at a `no` company.
- A person whose known country is not in the campaign's countries is not saved and counts as skipped. A person without a known country is saved.
- `find_people` also sends the two-letter code of the company's country as `country`. The field is left out when it is not known. Today a missing placeholder skips the call; for this one field it must only drop the field.

## Service

```rust
pub fn create_plan(s, profile, NewPlan) -> Result<PlanView>;       // draft; replaces an existing draft; refused while one is approved
pub fn plan(s, profile) -> Result<Option<PlanView>>;               // the newest plan in any state
pub fn approve_plan(s, plan_id, micro, via) -> Result<PlanView>;
pub fn allocate(s, campaign_id, micro, reason) -> Result<PlanView>; // total for this campaign in the open approved plan; logged with the reason
pub fn plan_step(s, plan_id, step: u32, state: StepState, note) -> Result<PlanView>; // step counts from 1
pub fn plan_note(s, plan_id, campaign: Option<i64>, text) -> Result<PlanView>;
pub fn finish_plan(s, plan_id, summary) -> Result<PlanView>;       // summary required
pub fn stop_plan(s, plan_id) -> Result<PlanView>;
pub fn campaign_companies(s, campaign_id) -> Result<Vec<CampaignCompany>>;
pub fn set_company_fit(s, campaign_id, company_id, yes: bool, reason) -> Result<CampaignCompany>;
```

`NewPlan { campaigns: Vec<i64>, suggested_usd: String }`: 1 to 5 different suggested, running or stopped campaigns of this profile. The program writes the steps, the same for every plan:

1. "Find companies" / "Search for companies in your countries that match each campaign."
2. "Check the companies" / "Read each company's website and drop those that do not fit, before paying for people."
3. "Find the right people" / "Look up people in the right role, and check that they still work there."
4. "Find and check emails" / "Only for people who fit."
5. "Write the first emails" / "One writes, another reviews. You read, edit and send."

`PlanView`, `PlanCampaign`, `PlanStep` and `PlanLogItem` have exactly the keys in `web/fixtures/plan.json`. `ready` counts leads of the campaign with fit yes or maybe and a usable email. `people` counts its leads. `companies_fit` counts `yes`. `log` is newest first, at most 30. `charged`, `reserved` and `left` count from the plan's approval; at the plan level `left = limit - charged - reserved`.

`CampaignCompany { company_id, name, domain, industry, size, city, country, fit: Option<bool>, fit_reason, people: u32 }`.

**Today:** `first_messages` holds every Ready lead that is not skipped, in the present order, no longer cut. `TodayView` gains `suggested_today: u32`, the weekly target divided by 5, rounded up, minus first messages already sent today, not below 0.

**LeadView** gains `industry`, `size`, `domain: Option`, `source_label`, `source_url`, `found_on`, `signals: Vec<Signal>` (newest first) and `warning: Option`, as in `ContactView`. `why_person` falls back to `fit_reason` when empty.

**Footer:** the line "I found your details here: {source}." becomes "I found your details on {source}.", and "I found this address here: {source}." becomes "I found this address on {source}.", in `data/country_rules.json` and the default lines.

**Export:** `workbook(s, profile, scope)` with `Scope::{All, Today, Pipeline}`. All is unchanged. Today has one sheet, "Today": Name, Role, Company, Country, Email, Kind (Reply, Follow-up, First message), Why now, Why this person, Our guess, Message, Lines to add, Campaign. Pipeline has one sheet, "Pipeline", with every card on the board: Name, Role, Company, Country, Email, Email check, Status, Next step or what is missing, Fit, Fit reason, Message, Campaign. The present protection against formulas applies to all of them.

## Commands

| Command | Notes |
|---|---|
| `pipeline plan show` | Readable text with steps and money per campaign |
| `pipeline plan create --campaign 1 --campaign 2 --budget 10` | |
| `pipeline plan approve <usd>` | A person, in a terminal |
| `pipeline plan wait --wait 1500` | Returns when the open plan is approved, stopped or replaced, otherwise `null` at the end, like `listen` |
| `pipeline plan allocate <campaign> <usd> --reason TEXT` | |
| `pipeline plan step <number> <doing\|done\|skipped> [--note TEXT]` | |
| `pipeline plan note TEXT [--campaign ID]` | |
| `pipeline plan finish --summary TEXT` or `--file` | |
| `pipeline plan stop` | |
| `pipeline campaign companies <campaign>` | |
| `pipeline campaign check <campaign> <company> <yes\|no> --reason TEXT` or `--reason-file PATH` | |
| `pipeline export --only today\|pipeline` | |

The menu item "Budgets and spending" shows the plan first when there is one. When a draft waits, the menu heading says "A plan is waiting for your approval".

## Local server

| Method and path | Body | Calls |
|---|---|---|
| GET `/api/plan` | | `plan`; `data` is null without one |
| POST `/api/plan/{id}/approve` | `{budget_usd}` | `approve_plan` with "dashboard" |
| POST `/api/plan/{id}/stop` | | `stop_plan` |
| GET `/api/export.xlsx?only=today` or `pipeline` | | without `only`, everything |

The same guards as the other routes apply.

## Dashboard

- **Plan page**, first in the navigation after Today, for agency profiles.
  - Draft: heading "Here is what will happen", the campaigns (title, kind of company, buyer, countries, why it was suggested), the numbered steps, "Stops when the budget is used or no good companies are left", "Never sends anything. Never spends more than you approve.", a dollar field filled with the suggestion, and the button "Approve and start". Under it: "Claude then runs all the steps on its own. You can stop it at any time."
  - Approved: "Step 3 of 5: Find the right people", steps with a clear state and note, spent of limit as text and a bar, one row per campaign (companies found, that fit, people, ready, spent, set aside), the log under "What happened", a Stop button that asks first, and "Raise the budget".
  - Finished or stopped: the summary, the final numbers and a button to Today.
  - None: "No plan yet. Tell Claude what you sell, to whom and where."
- A notice on every page while a draft waits: "A plan is waiting for your approval", with a button to it. While a plan runs, Today shows one line: "Claude is working: step 3 of 5, find the right people. $1.20 of $10.00", linked to the plan.
- **Campaigns page** (was Bets): for a campaign in an open plan, show its share instead of the approve form.
- **Today rail:** all ready people, with "Suggested today: 1" beside the "First message" heading when more are ready than suggested.
- **Today detail**, the side column: Why now with every signal; Why this person; Our guess, only when there is one; "About": fit, industry, size, city and country, website, email check, where they were found and when, and any warning; then History. A section without content is left out. Never show "Not recorded yet".
- **Export** buttons on Today ("Export today") and Pipeline ("Export pipeline").

## Added after the first user journey

- A first message has a **subject**: `messages.subject`, `MessageView.subject`, `message save --subject-file`, a field with "Copy subject" on Today, and a column in both exports. A save without a subject keeps the old one.
- In an approved plan, lookups for a person skip anyone without a fit reason, because nobody judged them yet.
- `pipeline campaign fact <campaign> <company> --file` saves a dated fact before anyone is found there. Unknown keys in contact and fact files are refused.
- `plan allocate`, `plan note`, `plan step` and `lead fit` read their text from a file.
- The plan page lists each campaign's companies, with those dropped and why: GET `/api/bets/{id}/companies`.
- The first shares are rounded down to whole cents. The menu counts the same people as Today.
- A lookup that was held before approval and ends up cheaper frees that earlier-approved money for its campaign. This is money a person already approved.

## Small issues fixed on 2026-12-27

- A draft plan guesses how many people the budget reaches. `PlanView.person_micro` is the highest price of all lookups for one person, when every second company gives one.
- On a phone, all pages fit in the top bar. Undo stays for 30 seconds, and longer while the mouse or keyboard is on it. It sends `{lead_id}` and reverses only that lead, because an agent can change others meanwhile.
- When every address found is invalid, the missing item says so. `pipeline plan show` uses local time.
- `LeadView.rule_note` holds the background of a country rule, apart from `checks`.
- `BudgetView.plan_ended` is true after the plan that set the budget has ended. Campaigns then shows only what was spent, and the export leaves "Budget approved" empty.

## Left to do

- **Apple chip file:** 2.0.0 was published by hand without `pipeline-aarch64-apple-darwin.tar.gz`, because GitHub had no free macOS machine. Build it from tag `v2.0.0`, add it to the release, replace `SHA256SUMS`, and remove the notes in the README and the release.
- **After that** (each step needs the user's approval): turn on immutable releases and protection for `v*` tags on GitHub; try install, update and uninstall from the real download on Windows; ask someone with a Mac to try it; pin the release checksums in the `setup` skill.
- **Not tried yet:** a whole plan with real Treg lookups and the three subagents working together; the Codex path with subagent steps done inline.
- **Later stages:** music releases (Stage 2) and market studies (Stage 3), as in the design.

## Tasks

| Task | Who | Files |
|---|---|---|
| 30 Program | Opus agent, worktree `../sales_pipeline-task-30` | `src/`, `data/`, Rust tests |
| 31 Dashboard | Opus agent, worktree `../sales_pipeline-task-31` | `web/` except fixtures, `tests/browser/` |
| 32 Skills, subagents and documents | Orchestrator | `plugins/`, documents |
| 33 Join, full tests, user journey on the real program | Orchestrator and a new Opus agent | |
