---
name: weekly
description: Review sales cohorts, objections and overdue work, or export contacts for manual HubSpot import.
---

Start by reading `../../HARNESS.md` (shared invocation, safeguards, scope, resolving the plugin root, privacy), then `../../REFERENCE.md` (Workspace and HubSpot import), `../../shared/playbooks/operations.md`, `../../shared/qualification.md`, and the selected workspace's profile configuration. These instructions work in Claude Code and Codex; guide in plain language without requiring command syntax or JSON. Always run unscoped `sales.py workspace` first and resolve names to a workspace ID yourself; never ask for slugs or scan files. Explicitly selecting or changing workspace in the same session is allowed; no fresh session is required. Default to dry mode and `$0` when unspecified; weekly review never spends, so keep `--budget 0` here. Paid research follows HARNESS.md. Keep other workspace records out unless explicitly selected. Dates are `YYYY-MM-DD`; the operating day is the local time of the host.

For Odoo use ../odoo/SKILL.md. Use this command form throughout (read-only commands take no input file; `export` prints CSV to stdout):

```sh
python "<plugin-root>/sales.py" --workspace-id <id> --mode dry --budget 0 ACTION
```

For monthly targets, agreed fees, collections, royalties, contribution and hours, read ../revenue/SKILL.md. Do not add opportunity values to cash.

1. **Collect the weekly snapshot.** Run `weekly`; it returns `groups`, `overdue`, `objections` (top three) and `recommendation` plus a current-month `finance` summary for this profile/campaign only. Run `today` as well when you need pause warnings or due actions behind the overdue list. Use `leads` (`{}`) if you need to confirm an empty lead array; report an empty campaign as no data yet rather than inventing zeros. Check `ledger` if research status or spending needs reconciling.
2. **Report counts beside rates.** For each group (`week`, `signal_type`) show `contacted`, `delivered`, `positive`, `meetings`, `opportunities`, `proposals`, `wins` and `spend_usd` next to `positive_rate`, `meeting_rate` and `cost_per_meeting`. Cohorts are grouped by the Monday of the first-contact week and signal type; uncontacted accounts appear under `Uncontacted`, and discovery spend with no domain stays separate under week `Unattributed` / signal `Discovery`. Rates are fractions or `null`: display `null` as "unavailable" when its denominator is zero, never as zero. Positive rate is positive replies per delivered first contact, meeting rate is discovery-held accounts per contacted account, and cost per meeting is attributed spend per meeting. Keep workshop bookings and pilot opportunities separate, and report actual spend from the ledger (including authorized paid research) against the approved ceiling.
3. **Read before recommending.** With small samples, inspect the actual replies and objections rather than over-reading percentages. List overdue domains with their next action and date. Summarize the top three objections from `objections` and any pause warnings. Make exactly one recommended change for next week, tie it to the evidence (for example the leading objection or a specific cohort pattern), note the evidence gap, and leave the decision to the operator. Do not change targeting, messages or spend automatically.
4. **Export only on explicit request.** Choose a new private filename outside the repository and confirm it does not already exist. `export` writes a UTF-8 CSV with columns `Email`, `First Name`, `Last Name`, `Job Title`, `Company Domain Name` for verified-valid, unsuppressed contacts with clear ownership in eligible stages (`verified`, `drafted`, `ready`, `contacted`, `replied`, `discovery held`, `opportunity`, `proposal`, `won`, `later`); it escapes values starting with `=`, `+`, `-` or `@`. Examples:

   ```powershell
   python "<plugin-root>/sales.py" --workspace-id <id> --mode dry --budget 0 export | Out-File -Encoding utf8 -NoClobber "$HOME/<profile>-contacts.csv"
   ```

   In POSIX shells, after confirming the destination is unused, redirect stdout to a private file (`> "$HOME/<profile>-contacts.csv"`) under a restrictive umask.
5. **Prepare the manual import.** Report the row count and file path, then have the owner review names, domains, exclusions and existing CRM ownership before any upload; exclude contacts that should not be imported. Verify the destination workspace and downstream automations. In HubSpot, map `Email` as the contact identifier, then `First Name`, `Last Name` and `Job Title`; skip `Company Domain Name` for a contacts-only import unless a matching contact property exists, and use it as the company identifier only for an intentional contacts-and-companies import. Review matches to avoid unintended updates. The export is a point-in-time file: it does not sync deals, replies or future suppressions, so reconcile those separately. Never upload automatically or log private paths and links in shared channels.
6. **Deliver the Friday review.** Order the output: headline counts and rates by cohort and signal, overdue actions, top objections, one evidence-backed recommendation, then (if requested) export details and next manual steps. Stop if a rate or total cannot be reconciled, an export destination already exists, or a report would mix workspaces without explicit selection.
