---
name: odoo
description: Prepare a manual Odoo opportunity CSV and check mapping, duplicate handling and permissions.
---

Start by reading `../../HARNESS.md` (shared invocation, safeguards, scope, resolving the plugin root, privacy), then `../../REFERENCE.md` (Workspace, CRM inputs and HubSpot import), `../../shared/playbooks/operations.md`, and the selected workspace's profile configuration. These instructions work in Claude Code and Codex; guide the operator in plain language without requiring command syntax or JSON. Always run unscoped `sales.py workspace` first and resolve names to a workspace ID yourself; never ask for slugs or scan files. Explicitly selecting or changing workspace in the same session is allowed; no fresh session is required. Default to dry mode and `$0` when unspecified; export never spends, so keep `--budget 0` here. Paid research follows HARNESS.md. Stay inside the selected workspace. Dates are `YYYY-MM-DD`; the operating day is the local time of the host.

Use the `odoo` action in this command form throughout (it is a read-only manual CSV export, writes to stdout and never calls Odoo):

```sh
python "<plugin-root>/sales.py" --workspace-id <id> --mode dry --budget 0 odoo
```

1. **Confirm scope and export.** Choose a new private filename outside the repository and check that it does not already exist. Write UTF-8 CSV only after explicit request. For example:

   ```powershell
   python "<plugin-root>/sales.py" --workspace-id <id> --mode dry --budget 0 odoo | Out-File -Encoding utf8 -NoClobber "$HOME/<profile>-odoo-opportunities.csv"
   ```

   In POSIX shells redirect stdout (`> "$HOME/<profile>-odoo-opportunities.csv"`) after confirming the destination is unused, under a restrictive umask. Never upload the file automatically, write exports inside the repository or log private paths.

2. **Know what the export contains.** `odoo.export(ctx, records)` emits one row per qualified sales opportunity with a clear ownership/suppression guard in the selected workspace/profile and campaign. It includes only stages `opportunity`, `proposal` and `won`; researched, qualified leads, contacted contacts, `discovery held`, `replied`, `later`, `lost`, closed, blocked, handed-off and suppressed records stay out. Music promotion contacts (`music`) are excluded from the sales forecast entirely, so the CLI refuses this export for the music workspace/profile. Keep promotion work and label receipts in a separate ledger linked by campaign ID; keep performance fees separate from music income.

   Columns are stable and intended for manual mapping in Odoo's import screen:

   | CSV column | Meaning / manual Odoo mapping |
   |---|---|
   | `External ID` | Stable external identifier from profile, campaign and domain; map to Odoo's External ID (`id`) for updates, never to the opportunity title. |
   | `Name` | Opportunity title (`name`); review it before import. |
   | `Contact`, `Email`, `Domain` | Contact name, email and account domain for matching/mapping; verify matches manually. |
   | `Profile` | Selected profile slug; map to the profile team, tag or custom field used for record rules. |
   | `Owner` | CRM owner; map only to an existing Odoo salesperson. |
   | `Campaign` | Campaign slug; map to the campaign field or UTM campaign. |
   | `Source`, `Signal Type` | Evidence source URL and signal type; map as source/custom fields if used. |
   | `Stage` | Raw CRM stage (`opportunity`, `proposal`, `won`); map manually to the matching Odoo CRM stage. |
   | `Expected Revenue` | Nonnegative expected value when known; map to Expected Revenue. |
   | `Research Cost (USD)` | Sum of known research charges in USD. Blank means missing or unknown, never zero; a known free/zero cost is `0`. Do not overwrite blanks with `0`. |
   | `Next Action`, `Next Action Date` | Agreed next step and due date; map to the custom next-action fields or scheduled activity. Do not silently map to expected closing date. |
   | `Guard` | Ownership/suppression guard result; only `clear` records are exported, and the column is for audit/review. |
   | `Release ID`, `Track ID`, `Catalogue Number`, `UPC`, `ISRC` | Optional release and track identifiers for music records; blank when absent. Do not create forecast rows for promotion contacts. |

   Formula-leading text values (`=`, `+`, `-`, `@`, tab or carriage return) are prefixed with `'` so spreadsheet and CSV consumers do not execute them.

3. **Import and reimport manually.** Review the row count, domains, owners, stages, costs and next actions with the operator before opening Odoo's import wizard. Select the CSV, UTF-8 encoding, comma separator and first-row headers, then map each column manually using the table above. Use `External ID` as the unique external identifier: rerunning the same import or reimporting after a stage, owner or cost change updates the same Odoo opportunity instead of creating duplicates. Never use names or email addresses as the unique key. Test on a staging database or small sample first, inspect Odoo's preview and match summary, and confirm no unintended updates or new records before completing the import. The export is a point-in-time file: it does not sync later CRM changes, replies or opt-outs, so reconcile them separately. Never upload automatically.

4. **Test permissions with a second user before real data.** Create a separate Odoo user who is not the operator, assign only one profile's team/record rules, and confirm that user can see and edit only that profile's opportunities and cannot read, export, reassign or link records from another profile. Test in both directions for every active profile, including opt-outs and suppressed contacts. Check duplicate import and reimport behaviour with this second user as well. Use read-only visibility first and review proposed changes before enabling any writes. If profile isolation cannot be verified, keep separate Odoo databases or workspaces per profile instead of sharing one; never rely on filters alone.

5. **Keep the API boundary closed until verified.** This is manual CSV only; no Odoo API connector, credentials, session URLs or network calls belong in the plugin. Do not enable an API connection until the installed Odoo version and plan have been checked against Odoo's external API documentation, manual imports and reimports pass duplicate tests, the second-user permission and isolation tests pass for every profile, opt-out/suppression handling is confirmed, and the operator explicitly approves a read-first plan with changes reviewed before writes. If any check fails or is unavailable, continue with manual CSV or separate workspaces; never guess credentials or bypass permission tests.

6. **Report.** Return the private file path, workspace/profile, campaign, row count, excluded-record summary (non-opportunity stages, Music promotion, non-clear guard, suppressed or unselected-workspace records), any blank costs, and the manual mapping/import steps. If the export has zero rows, report that empty result with the reasons and offer to check `leads` (`{}`), stages or the guard instead of fabricating rows. State explicitly that nothing was uploaded and that the Odoo API remains disabled until the checks above are verified. Use fictional examples in explanations and keep exports outside the public repository.
