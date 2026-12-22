# Sales Pipeline command reference

Run from the plugin directory or use the absolute path to sales.py. Use one identity per session. The example data below is fictional.

```sh
python sales.py --profile personal --campaign team-training --mode dry --budget 0 ACTION [file.json]
```

Replace ACTION with one command below. Omit the file for commands without input, use a private UTF-8 JSON file for one object, or supply `-` and read JSON from stdin. Use lowercase slugs beginning with a letter, up to 63 letters, digits and hyphens. Dates use YYYY-MM-DD and the operating day follows the local time of the host.

Dry mode previews local changes without committing. Use `--mode live` to persist each action. Only `--budget 0` is supported. Neither mode sends messages. Dry catalog and quote requests still use the network.

## Workspace

- `profile` returns one selected configuration plus initialized, ready and missing, even before init. It never lists other profiles.
- `open` launches the local browser without printing the capability URL. Keep the command running in the background. It exits after 30 idle minutes. Use live mode.
- `connection` checks team, balance and free catalog access without running a provider lookup.
- `lead` with {"domain":"team.example"} reads one account. `check` with the same payload and optional email returns only the guard result.
- For monthly accounting and manual Odoo exports see [revenue](skills/revenue/SKILL.md) and [Odoo](skills/odoo/SKILL.md). For Music campaigns see [release](skills/release/SKILL.md).


Use `task` to record completed work and set the next manual action on a monitored account, reply, discovery, opportunity, proposal, later or won deal. Example for a handled reply (omit answered for other stages) `{"domain":"team.example","notes":"Shared agenda","answered":true,"next_action":"Confirm meeting","next_date":"2027-01-12"}`.

Use `ledger` to list campaign research requests and costs. After checking `treg calls` and confirming a failed or ambiguous request has finished at zero cost, use `resolve` with `{"request_id":"ID from ledger","confirmed_zero_cost":true}`. It closes the entry without retrying. Never resolve a pending provider job or an unexplained charge. Two bounced accounts in seven days pause new approvals. Review delivery issues before resuming.

- `init` previews the destination or creates a new workspace in live mode. Existing configuration is protected. The personal, team and music profiles use named templates. Other profiles use custom. Music requires an approved roster. Use configure with `{"allowed_artists":["Artist A"]}` after confirming permissions.
- `configure` accepts a subset of the following object. Use a short first sentence in offer for the draft subject. Avoid changing owners after importing accounts.
- `serve` starts a live, local CRM. Open the private URL from the terminal. Stop with Ctrl+C. Do not include the URL in logs or chat.
- `dashboard` returns the campaign snapshot. `today` returns a compact queue of due work and unhandled replies. For the daily queue select next dates up to today, then prioritize human replies, overdue items and drafts. Address pause warnings before approval or contact.
- `weekly` returns aggregate metrics, overdue domains, objections and a recommendation. Rates are fractions or null if unavailable. Keep discovery costs without a domain separate from attributed spending.

```json
{"sender":"alex@studio.example","signature":"Alex, Studio","owner":"Alex","calendar":"https://studio.example/book","offer":"An AI review exercise. A short workshop for engineering teams."}
```

Use configure for target, buyers, signals, exclusions, good_fit, poor_fit, samples, holidays, tone, pricing and proposal too. Use arrays of text for buyers, signals, exclusions, examples and samples. Provide at least three of each example type and three real samples. Keep tone, pricing and proposal as plain text. Only after the owner approves the claim, add both keys together, for example:

```json
{"proof":["Our exercise covers review tests."],"proof_sources":{"Our exercise covers review tests.":"https://studio.example/exercise"},"holidays":["2027-01-01"]}
```

## Research

`catalog` takes `{"query":"company search"}`. It searches free catalog entries. For each lookup, pass one of the following objects to `quote`. Inspect team, provider, normalized inputs, call count and cost with the human. Only after explicit approval, pass the identical object plus `"approved":true` and `"approval_id":"<returned value>"` to `lookup` in live mode. Quotes expire after the operating day and are tied to the active team and request. Each lookup requests one free call. Confirm coverage after five rows.

| Operation | Example JSON |
|---|---|
| Discovery | `{"operation":"discover","inputs":{"q":"Software engineering enablement","limit":5}}` |
| News | `{"operation":"monitor","domain":"team.example","inputs":{"from":"2026-10-01","limit":3}}` |
| Buyer | `{"operation":"buyer","domain":"team.example","inputs":{"title":"CTO"}}` |
| Work email | `{"operation":"email","domain":"team.example","inputs":{"full_name":"Sam Lee"}}` |
| Verification | `{"operation":"verify","domain":"team.example","inputs":{"email":"sam@team.example"}}` |

News requires a monitored or qualified account. Discovery and news allow 1–5 results. Buyer, email and verification require a qualified account with no recorded email. Review provider output manually before recording facts through import or verification through verify. No lookup automatically changes a contact. Repeated completed requests reuse the ledger, with news keyed by day. For pending or ambiguous results inspect `treg calls` and the private research ledger before proceeding. Never bypass a failed free call by switching to a paid endpoint.

## CRM inputs

Use `import` with this structure. Replace the dates and fictional observations with actual reviewed evidence. See [scoring](shared/qualification.md) for rules. The same domain and signal date do not create another task.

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

Each subsequent action takes one object including domain. Use human approvals only when actually received.

| Action | Example JSON |
|---|---|
| qualify | `{"domain":"team.example","review":"Confirmed team size, ownership and rollout."}` |
| verify | `{"domain":"team.example","contact":"Sam Lee","role":"CTO","email":"sam@team.example","verification":"valid","verified_date":"2026-12-02"}` |
| draft | `{"domain":"team.example","proof":"Our exercise covers review tests.","question":"How do reviewers spot risky changes?","alternative":"Which changes get extra tests?","ask":"Reply for a sample exercise."}` |
| approve | `{"domain":"team.example","reviewed":true,"draft_id":"ID from the draft you reviewed"}` |
| contacted | `{"domain":"team.example","delivered":true,"draft_id":"ID of the approved draft"}` |
| reply | `{"domain":"team.example","kind":"interested","objection":"Time commitment"}` |
| stage | `{"domain":"team.example","status":"discovery held","notes":"Sponsor requested an outline.","next_action":"Prepare outline","next_date":"2027-02-08","expected_value":2500}` |
| handoff | `{"domain":"team.example","agreed":true,"to_profile":"team","to_campaign":"process-review"}` |

Only a confirmed valid work address on the account domain permits drafting. Other verdicts are invalid, catch_all, accept_all, uncertain and unknown. Invalid or bounced addresses stay blocked. Use `replace` with domain and review for a wrong person, failed verification or bounce before checking a new buyer. Supply exactly one question per opening and an imperative ask without a question mark. Identity and links come from configuration. Review each draft again after editing.

Record contacted only after an actual manual contact, with a boolean delivery outcome. For delivered touches, repeat draft, approve and contacted after four business days and then five more. Stop after three touches or any reply. Reply kinds include interested, information, wrong person, later, no, opt-out, bounce and out of office. Add a nonpast `date` for later or out of office. Include objection only if known. Opt-outs block the domain across profiles. Bounces block the address.

Record discovery held, then opportunity, proposal and won. Use lost with `loss_reason` instead of a next action and date. Use later with a dated revisit trigger. Always supply notes and use a nonnegative expected value if known. Handoff requires actual contact and buyer agreement and reserves ownership for the named receiving sales profile and campaign. The new owner starts a separate reviewed record. See [operations](shared/playbooks/operations.md).

## HubSpot import

Run `export` with no input. It writes a UTF-8 contact CSV to stdout for valid, unsuppressed contacts with clear ownership. Choose a new private filename. In PowerShell use UTF-8 output, for example:

```powershell
python sales.py --profile personal --campaign team-training --mode dry --budget 0 export | Out-File -Encoding utf8 -NoClobber "$HOME/personal-contacts.csv"
```

In POSIX shells redirect stdout to a private file with `>` after checking the destination is unused. Review names, domains and existing CRM ownership. Exclude any contacts that should not be imported. Verify the destination workspace and downstream automations before uploading manually.

In HubSpot import a file of contacts. Map Email as the contact identifier, then First Name, Last Name and Job Title. Skip Company Domain Name for a contacts-only import unless a matching contact property exists. For an intentional contacts-and-companies import, use Company Domain Name as the company identifier. Review matches and avoid unintended updates. See [HubSpot file requirements](https://knowledge.hubspot.com/import-and-export/set-up-your-import-file). This export does not synchronize deals, replies, or future suppressions. Reconcile changes separately.
