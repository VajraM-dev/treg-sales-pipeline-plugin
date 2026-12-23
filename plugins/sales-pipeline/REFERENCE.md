# Sales Pipeline command reference

These shared instructions work in both Claude Code and Codex. Guide the operator in plain language and run commands yourself; never require them to edit JSON or learn command syntax. The examples are fictional; never put real contacts, credentials, private URLs or exports in the public repository.

## Workspace first

Always run the unscoped workspace command first:

```sh
python sales.py workspace
```

It returns metadata-only items with `{id,profile,campaign,source,accounts,contacts,verified,outlets,spend_micro,unresolved,overdue,offer,target}`. Resolve plain-language names to the matching `id` yourself; do not ask for slugs or scan files. If no workspace exists, route to setup.

For any scoped command, replace `--profile` and `--campaign` with `--workspace-id ID`; all other flags and payloads stay the same. Original `--profile personal --campaign team-training` syntax still works. Example:

```sh
python sales.py --workspace-id ID --mode dry --budget 0 ACTION [file.json]
```

Omit the input file for commands without payload, use a private UTF-8 JSON file for one object, or supply `-` and read JSON from stdin. Use lowercase slugs beginning with a letter, up to 63 letters, digits and hyphens. Dates use `YYYY-MM-DD` and the operating day follows local host time.

Dry mode previews local changes without committing. Use `--mode live` to persist each action. Use `--budget 0` unless the user authorized paid research and stated a campaign lifetime ceiling (including music). Neither mode sends messages. Explicitly selecting or changing workspace within a session is allowed; no fresh session is required. Never read or combine another workspace unless explicitly selected.

## Agent-first guided path

1. Run `workspace` first; map the request to one workspace ID without asking for slugs. Ask only for genuinely missing intent, mode or ceiling; propose dry mode and `$0` when unspecified.
2. Run `profile` for that workspace. Use `init` then `configure` for an uninitialized workspace or first campaign; use `create_campaign` for another campaign in an initialized workspace. For music use [release](skills/release/SKILL.md).
3. Confirm state with `campaigns` and `leads`, each taking `{}` and returning arrays. Review accounts before people; research several people per company. Exclude firms already selling the same offering by default unless the operator explicitly targets partners.
4. Use `run_plan` with 1–5 requests for authorized research, free or paid. A bounded go-ahead covering amount and team/campaign intent covers the whole campaign task; show the plan briefly and do not re-ask per step. Continue through authorized research stages to saved leads. Use `quote`/`lookup` or `batch_quote`/`batch_lookup` only when a preview/manual path is requested. Stop on uncertain costs, scope changes, guard/suppression conflicts or exhausted limits.
5. Review provider output and public sources; record each person with `prospect`, including several people per company. Retain unverified people as prospects and omit uncertain email. No outreach until the normal gates in [outreach](skills/outreach/SKILL.md) pass.
6. After every live change read back with `profile`, `lead`, `leads` (`{}`) or `campaigns` (`{}`). Then offer to open the CRM with `open` (all-in-one scope picker) or `--workspace-id ID open`, never printing the session URL.

Treat an empty array (`[]`) or zero-row result as valid: check workspace, initialization, filters and `ledger`, then offer a smaller query, reviewed manual import, authorized paid plan within the ceiling, or scope change. Never fabricate records or repeat an uncertain lookup.

## Workspace

- `workspace` (no flags) returns metadata-only workspace items with `{id,profile,campaign,source,accounts,contacts,verified,outlets,spend_micro,unresolved,overdue,offer,target}`. Use it first; never manually scan storage.
- `profile` returns one selected workspace's configuration plus initialized, ready and missing, even before init.
- `campaigns` takes `{}` and outputs an array of campaigns for the selected workspace/profile, possibly `[]`.
- `leads` takes `{}` and outputs an array of lead records for the selected workspace/campaign, possibly `[]`. Use `lead` with `{"domain":"team.example"}` for one record.
- `open` with no flags launches the all-in-one local CRM with an explicit scope picker; `--workspace-id ID open` preselects a workspace. Run in a long-running background shell, never print the capability URL, and keep it local. It exits after 30 idle minutes.
- `connection` checks team, balance and free catalog access without running a provider lookup.
- `check` with `{"domain":"team.example"}` and optional email returns only the guard result.
- `serve` remains available for a private local terminal fallback; never log its URL.
- For monthly accounting and manual Odoo exports see [revenue](skills/revenue/SKILL.md) and [Odoo](skills/odoo/SKILL.md). Music campaigns use [release](skills/release/SKILL.md); music stays separate from sales campaigns.

### Campaign setup

For an uninitialized workspace or first campaign, preview `init` in dry mode, then run `init` and `configure` in live mode once authorized. Never overwrite an existing setup with `init`.

For an initialized workspace, create another campaign with `create_campaign` and this object (keep the current workspace selected and pass the new campaign slug in JSON; derive the slug from the operator's plain-language name):

```json
{"campaign":"team-workshop","offer":"An AI review exercise. A short workshop for engineering teams.","target":"Engineering teams adopting coding assistants","buyers":["CTO","Head of Engineering"]}
```

Preview in dry mode and show the diff briefly; run live when authorized (no repeated confirmation if a bounded go-ahead already covers the task). Then read back with `campaigns` or `workspace`; select the new workspace by ID (no fresh session needed) and confirm its owner/setup with `profile` and `configure`. No identity or proof is copied.

Use `task` to record completed work and set the next manual action on a monitored account, reply, discovery, opportunity, proposal, later or won deal. Example for a handled reply (omit `answered` for other stages): `{"domain":"team.example","notes":"Shared agenda","answered":true,"next_action":"Confirm meeting","next_date":"2027-01-12"}`.

Use `ledger` to list campaign research requests and costs. After checking `treg calls` and confirming a failed or ambiguous request finished at zero cost, use `resolve` with `{"request_id":"ID from ledger","confirmed_zero_cost":true}`. It closes the entry without retrying. Never resolve a pending provider job or an unexplained charge. Two bounced accounts in seven days pause new approvals; review delivery issues before resuming.

- `init` previews the destination or creates a new workspace in live mode. Existing configuration is protected. The personal, team and music profiles use named templates; other profiles use custom. Music requires an approved roster: use `configure` with `{"allowed_artists":["Artist A"]}` after confirming permissions.
- `configure` accepts a subset of the following object. Use a short first sentence in `offer` for the draft subject. Avoid changing owners after importing accounts.
- `dashboard` returns the campaign snapshot. `today` returns a compact queue of due work and unhandled replies. For the daily queue select next dates up to today, then prioritize human replies, overdue items and drafts. Address pause warnings before approval or contact.
- `weekly` returns aggregate metrics, overdue domains, objections and a recommendation. Rates are fractions or null if unavailable. Keep discovery costs without a domain separate from attributed spending.

```json
{"sender":"alex@studio.example","signature":"Alex, Studio","owner":"Alex","calendar":"https://studio.example/book","offer":"An AI review exercise. A short workshop for engineering teams."}
```

Use `configure` for target, buyers, signals, exclusions, good_fit, poor_fit, samples, holidays, tone, pricing and proposal too. Use arrays of text for buyers, signals, exclusions, examples and samples. Provide at least three of each example type and three real samples. Keep tone, pricing and proposal as plain text. Only after the owner approves the claim, add both keys together, for example:

```json
{"proof":["Our exercise covers review tests."],"proof_sources":{"Our exercise covers review tests.":"https://studio.example/exercise"},"holidays":["2027-01-01"]}
```

## Research

### Planned research (`run_plan`)

Use `run_plan` for 1–5 requests per batch. Paid research is supported, including music, when authorized. A user's explicit bounded go-ahead (amount and team/campaign intent) covers the whole campaign task; show the plan briefly and proceed when already approved.

```sh
python sales.py --workspace-id ID --mode live --budget 0.50 run_plan -
```

```json
{"approved":true,"route":"paid","requests":[{"operation":"buyer","domain":"studio.example","inputs":{"title":"Director"}}]}
```

- `--budget` is the campaign lifetime ceiling. For free plans use `--budget 0` and `"route":"free"`.
- Each request may include optional `"max_cost_usd"` as a decimal string (up to six fractional places). Without it, the remaining campaign lifetime ceiling is distributed equally within the batch.
- Do not force a free route first or switch routes/scope automatically. Stop on uncertain costs, scope change, failed guard/suppression checks or exhausted limits.
- Review provider output, then save reviewed people; continue automatically through authorized research stages to saved leads.
- When a preview or manual quote/lookup is requested, preserve the old path: pass the request to `quote` (or `batch_quote`), show team, provider, normalized inputs, call count, maximum cost, `free_remaining`, expiry and `approval_id`, then after explicit approval run `lookup`/`batch_lookup` live with the identical object plus `"approved":true` and `"approval_id"`. Quotes expire at end of local operating day.

| Operation | Example JSON | Preconditions |
|---|---|---|
| Discovery | `{"operation":"discover","inputs":{"q":"Software engineering enablement","limit":5}}` | No domain; `limit` 1–5 |
| News | `{"operation":"monitor","domain":"team.example","inputs":{"from":"2026-10-01","limit":3}}` | Same eligibility as Buyer; `limit` 1–5 |
| Buyer | `{"operation":"buyer","domain":"team.example","inputs":{"title":"CTO"}}` | Clear guard; account is `monitor`, `researched` or `qualified`, or `archived` with `fit>=15` and no exclusions/disqualifiers |
| Work email | `{"operation":"email","domain":"team.example","inputs":{"full_name":"Sam Lee"}}` | Same eligibility as buyer; never guess an address |
| Verification | `{"operation":"verify","domain":"team.example","inputs":{"email":"sam@team.example"}}` | Same eligibility; address must match the account domain |

Account-first targeting means review account evidence before researching people. Research several people per company; existing contacts do not block additional people. Exclude firms already selling the same offering by default unless the operator explicitly targets partners. Review provider output manually before recording facts through `import`, contacts through `prospect`, or account verification through `verify`. No lookup automatically changes a contact. Repeated completed requests reuse the ledger, with news keyed by day. For pending or ambiguous results inspect `treg calls` and the private research ledger; only `resolve` a finished request confirmed at zero cost. Never bypass failures with an unauthorized route. If a quote or lookup returns no rows, report the empty result, check scope/filters and `ledger`, and offer a smaller batch, reviewed manual import or an authorized plan instead of retrying blindly.

### Record reviewed people with `prospect`

Use `prospect` to record one reviewed person after checking provider output and public sources. Repeat `prospect` once per person; never combine people into one payload. Multiple people per company are expected. Required fields are `domain`, `contact`, `role` and `source_url`. Optional fields are `email` (only an observed work address on the account domain, never guessed), `verification` (only `valid`), `confirmed` (only `true` after human confirmation), `verified_date` (only today's local date) and `verification_source` (only an HTTPS URL).

```json
{"domain":"team.example","contact":"Sam Lee","role":"CTO","source_url":"https://team.example/team","email":"sam@team.example","verification":"valid","confirmed":true,"verified_date":"2026-12-22","verification_source":"https://team.example/team"}
```

Retain even unverified people as prospects: if verification is not valid or the role is not confirmed, omit the uncertain email and unconfirmed optional fields rather than inventing values; keep the person as a prospect without outreach. Known invalid or bounced addresses remain blocked and suppressed across profiles. `prospect` never sends and never authorizes drafting. No outreach until the normal gates in [outreach](skills/outreach/SKILL.md) pass.

## CRM inputs

Use `import` with this structure. Replace fictional observations with actual reviewed evidence. See [scoring](shared/qualification.md). The same domain and signal date do not create another task. Review candidates before saving; batch plans use 1–5 requests and continue automatically within an authorized campaign.

```json
{
  "rows": [{
    "domain": "team.example",
    "source_url": "https://team.example/news",
    "signal_type": "rollout",
    "signal_date": "2026-12-01",
    "fact": "Your team announced a coding assistant rollout.",
    "hypothesis": "Review practice may help new users.",
    "scores": {"fit":30,"activity":25,"problem":0,"offer":15,"role":10},
    "reasons": {"fit":"40 software engineers","activity":"Rollout announced","problem":"Unknown","offer":"Approved workshop exercise","role":"CTO identified"},
    "disqualifiers": []
  }]
}
```

Exclude firms already selling the same offering by default unless explicitly targeting partners. Each subsequent action takes one object including domain. Use human approvals only when actually received.

| Action | Example JSON |
|---|---|
| qualify | `{"domain":"team.example","review":"Confirmed team size, ownership and rollout."}` |
| prospect | `{"domain":"team.example","contact":"Sam Lee","role":"CTO","source_url":"https://team.example/team","email":"sam@team.example","verification":"valid","confirmed":true,"verified_date":"2026-12-22","verification_source":"https://team.example/team"}` |
| verify | `{"domain":"team.example","contact":"Sam Lee","role":"CTO","email":"sam@team.example","verification":"valid","verified_date":"2026-12-02"}` |
| draft | `{"domain":"team.example","proof":"Our exercise covers review tests.","question":"How do reviewers spot risky changes?","alternative":"Which changes get extra tests?","ask":"Reply for a sample exercise."}` |
| approve | `{"domain":"team.example","reviewed":true,"draft_id":"ID from the draft you reviewed"}` |
| contacted | `{"domain":"team.example","delivered":true,"draft_id":"ID of the approved draft"}` |
| reply | `{"domain":"team.example","kind":"interested","objection":"Time commitment"}` |
| stage | `{"domain":"team.example","status":"discovery held","notes":"Sponsor requested an outline.","next_action":"Prepare outline","next_date":"2027-02-08","expected_value":2500}` |
| handoff | `{"domain":"team.example","agreed":true,"to_profile":"team","to_campaign":"process-review"}` |

Only a confirmed valid work address on the account domain permits drafting. Other verdicts are invalid, catch_all, accept_all, uncertain and unknown; omit uncertain email and keep the person as a prospect. Invalid or bounced addresses stay blocked. Use `prospect` for the guided contact flow; `verify` remains the lower-level account verification action with the same evidence gates. Use `replace` with domain and review for a wrong person, failed verification or bounce before checking a new buyer. Supply exactly one question per opening and an imperative ask without a question mark. Identity and links come from configuration. Review each draft again after editing.

Record `contacted` only after an actual manual contact, with a boolean delivery outcome. For delivered touches, repeat draft, approve and contacted after four business days and then five more. Stop after three touches or any reply. Reply kinds include interested, information, wrong person, later, no, opt-out, bounce and out of office. Add a nonpast `date` for later or out of office. Include objection only if known. Opt-outs block the domain across profiles. Bounces block the address.

Record discovery held, then opportunity, proposal and won. Use lost with `loss_reason` instead of a next action and date. Use later with a dated revisit trigger. Always supply notes and use a nonnegative expected value if known. Handoff requires actual contact and buyer agreement and reserves ownership for the named receiving sales profile and campaign. The new owner starts a separate reviewed record. See [operations](shared/playbooks/operations.md).

After each live change, read back the record with `lead` and the lists with `leads` (`{}`), and open the local CRM when the operator wants to inspect it. Empty arrays are valid; recover by checking workspace scope and ledger rather than repeating an uncertain lookup.

## Email research preview

The sales dashboard requests the preview automatically. To inspect the same snapshot through the CLI, pass `{"preview_emails":true}` on stdin to `python sales.py --workspace-id ID --mode dry --budget 0 dashboard -`.

- `email_checks` counts completed verification requests across the campaign. Multiple checks can refer to one person.
- `contacts[].research_email` contains a matching lookup address, its check status and the check day when available. The preview uses `treg whoami` to identify the active team and reads completed requests locally. It makes no paid lookups. A different domain stays flagged even when the provider returned an address.
- `email_warning` explains when the team or matches could not be established. Check the selected campaign and Treg team before retrying. Missing preview data can also reflect ownership restrictions or conflicting addresses.
- `priority_if_confirmed` appears when confirmation would raise the account's priority. Previewing an address leaves the saved contact, verification, score and stage unchanged.

## Excel export

In a sales workspace, choose **Leads → Export all to Excel**. The browser downloads `<campaign>-leads-<date>.xlsx` from the private local dashboard. The export reads a fresh snapshot of the selected campaign and includes all stages regardless of the current search or filter. Companies with no people get one row with empty contact fields.

The **Leads** worksheet freezes the header and first two columns. Use its filters to narrow the list. Account scores repeat for each person, so count distinct companies when summarizing leads. CRM email and verification fields are separate from research addresses and provider checks. If the preview is unavailable, those research columns may be blank.

Store the workbook outside the repository. It can contain restricted records and unconfirmed addresses. Use the separate CSV workflow below for a reviewed HubSpot import.

## HubSpot import

Run `export` with no input. It writes a UTF-8 contact CSV to stdout for valid, unsuppressed contacts with clear ownership. Choose a new private filename. In PowerShell use UTF-8 output, for example:

```powershell
python sales.py --workspace-id ID --mode dry --budget 0 export | Out-File -Encoding utf8 -NoClobber "$HOME/personal-contacts.csv"
```

In POSIX shells redirect stdout to a private file with `>` after checking the destination is unused. Review names, domains and existing CRM ownership. Exclude any contacts that should not be imported. Verify the destination workspace and downstream automations before uploading manually.

In HubSpot import a file of contacts. Map Email as the contact identifier, then First Name, Last Name and Job Title. Skip Company Domain Name for a contacts-only import unless a matching contact property exists. For an intentional contacts-and-companies import, use Company Domain Name as the company identifier. Review matches and avoid unintended updates. See [HubSpot file requirements](https://knowledge.hubspot.com/import-and-export/set-up-your-import-file). This export does not synchronize deals, replies, or future suppressions. Reconcile changes separately.
