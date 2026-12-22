---
name: deals
description: Record discovery, manage opportunities and proposals, close deals or transfer ownership.
---

Start by reading `../../HARNESS.md` (shared invocation, safeguards, scope, resolving the plugin root, privacy), then `../../REFERENCE.md` (CRM inputs and Workspace), `../../shared/playbooks/operations.md`, `../../shared/qualification.md`, and the selected workspace's profile configuration and offer. These instructions work in Claude Code and Codex; guide the operator in plain language without requiring command syntax or JSON. Always run unscoped `sales.py workspace` first and resolve names to a workspace ID yourself; never ask for slugs or scan files. Selecting or changing workspace explicitly in the same session is allowed; no fresh session is required. Default to dry mode and `$0` when unspecified; deals never spend, so keep `--budget 0` here. Paid research follows HARNESS.md. Use only this workspace's deals. Dates are `YYYY-MM-DD`; the operating day is the local time of the host.

Use this command form throughout (payload JSON goes via stdin `-` or a private UTF-8 file outside the repository; never interpolate evidence into shell commands):

```sh
python "<plugin-root>/sales.py" --workspace-id <id> --mode <dry|live> --budget 0 ACTION [file.json|-]
```

1. **Find due deals.** Run `today` for the queue and `lead` with each selected domain for detail; use `leads` (`{}`) when you need the campaign array, and treat an empty array as a valid empty deal list rather than retrying. Read `pause` first and resolve warnings before approving or recording contact. Review accounts in `replied`, `discovery held`, `opportunity`, `proposal`, `later` and `won` with a due action; show current status, notes/history, expected value and next action/date. Confirm the relevant human decision before every live change.
2. **Respect the stage path.** `stage` enforces these transitions: `discovery held` from `replied`, `contacted` or `later`; `opportunity` from `discovery held`; `proposal` from `opportunity`; `won` from `proposal`; `lost` from `replied`, `discovery held`, `opportunity`, `proposal` or `later`; `later` from `replied`, `discovery held`, `opportunity` or `proposal`. Always supply `notes` and, except for `lost`, `next_action` and a `next_date` not in the past. Supply a finite nonnegative `expected_value` when known; omit it to keep the prior value. Every stage change resets draft approval and sets today as the last touch.
3. **Cover discovery.** Personal: establish which team will attend, tools in use, what they cannot do independently, success outcome, participant count, format, preparation, exercise and fee; send a one-page workshop outline with a proposed date. Delivery team: walk through one representative case and capture volumes, handling time, rework, systems, reviewer responsibilities, validation expectations, budget owner and pilot approver; start with synthetic examples only, agree permitted data, baseline, acceptance measures, responsibilities and exit criteria, and document the limits of the trial. After the call send a reviewed summary within one business day separating confirmed requirements from assumptions, with next action, owner and date.
4. **Record the call outcome.** Preview in dry mode, then persist in live mode once confirmed:

   ```json
   {"domain":"team.example","status":"discovery held","notes":"Sponsor requested an outline.","next_action":"Prepare outline","next_date":"2027-02-08","expected_value":2500}
   ```

   Move to `opportunity` only when the buyer wants a defined engagement and the approval path is identified. Use `task` (allowed on `replied`, `discovery held`, `opportunity`, `proposal`, `won`, `later`, `monitor`) to log completed work, replace notes and set a dated next action without changing stage; `notes`, `next_action` and non-past `next_date` are required. If the call produced no agreed next step, do not advance to `opportunity` or forecast it: keep it in `later` with a dated revisit trigger, or record `lost` with a reason.
5. **Gate the proposal.** Before `proposal`, confirm the buyer agreed scope and exclusions, fees, decision date and success measures, and record that in `notes` with the next action/date. Record `won` only on buyer commitment, with delivery steps and value. Record `later` with a specific, dated revisit trigger and reason; record `lost` with `loss_reason` instead of a next action/date:

   ```json
   {"domain":"team.example","status":"lost","notes":"Budget deferred to next quarter.","loss_reason":"No budget","expected_value":2500}
   ```

   After `won`, use `task` to track delivery actions.
6. **Hand off only with buyer agreement.** When a conversation changes owner or identity (for example a workshop becomes a delivery opportunity), explain the change to the buyer, confirm the receiving owner and the buyer's agreement, then run:

   ```json
   {"domain":"team.example","agreed":true,"to_profile":"team","to_campaign":"process-review"}
   ```

   `handoff` is refused for `won`, `lost` and `closed` accounts. It closes the original sequence (`handed off`, no next action/date, approval cleared) and reserves the claim for the named sales campaign after actual contact in the shared registry. The receiving owner starts a separate reviewed record through the `research`/`leads` flow; never pitch both identities concurrently and never reopen the old sequence.
7. **Report and read back.** After each live stage, task or handoff change, read the account back with `lead` and offer to open the CRM via ../crm/SKILL.md. Return a per-deal table in plain language: status, confirmed facts versus assumptions, expected value, next action and date, owner, loss or revisit reason, and the exact proposed change. Flag anything without an agreed next step as outside the forecast, list decisions needing human confirmation, and stop on invalid transition, missing agreement, past dates, negative or non-finite value, or a paused/blocked account. Use fictional examples only and keep private records out of public files.
