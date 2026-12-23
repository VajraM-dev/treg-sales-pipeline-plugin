# Sales Pipeline

A local sales CRM and shared plugin for Codex and Claude Code. Review account evidence, qualify buyers, prepare drafts, record replies and track deals from one profile at a time. The plugin never sends or schedules messages. Treg research defaults to free and needs explicit approval.

## Open the dashboard

If you have the Windows ZIP, extract it and open `plugins/sales-pipeline/SalesPipeline.exe`. The executable contains a Python runtime. From source, use `python plugins/sales-pipeline/sales.py open`. In Codex or Claude Code just say "Open Sales Pipeline, show all campaigns and find my buyers." Treg research still requires the Treg CLI and a local login.

Use `workspace` to list available campaigns and counts without reading contact details into chat. The dashboard recognizes both the primary and legacy release stores, labels duplicates, and keeps records separate. An explicit SALES_HOME restricts discovery to that directory. No automatic database migration is performed. The private browser link grants access to **all listed campaigns** on this machine. Never share it.

![Workspace overview showing three fictional campaigns](crm-preview.png)

## Review leads and export to Excel

Choose a sales campaign and open **Leads**. The lead count tracks companies. Each person gets a row, so one company may appear several times. Companies without a contact still appear. Search by company, person, role, email or check result.

**Research only** marks an address from a completed lookup. **Provider valid** describes the provider's result. You still need to review the person's role and confirm the address before saving it as verified. Catch-all results and addresses on a different domain need further review. If research addresses are missing, check the Treg login and active team, then refresh.

Choose **Export all to Excel** to download the entire selected campaign, including archived and blocked accounts. Search and filters only affect the screen. The workbook separates CRM emails from research addresses and includes check results, scores, evidence, sources and next actions. Keep it private and outside the repository. See the [Excel export reference](plugins/sales-pipeline/REFERENCE.md#excel-export) for details.

These features are available when running the current source. The v1.4.1 Windows executable predates them.

## Run your first campaign

After installation, select Sales Pipeline in a fresh session and try this prompt.

> Set up my studio profile and a spring campaign in live mode at $0. Interview me about the offer and target audience. Find five companies, then identify two relevant buyer roles at each. Quote each batch before running it. Check work emails and show the sources, missing details and next actions in Leads. Open my CRM. Do not send anything.

This example asks for quotes. For an uninterrupted run, authorize the team, campaign, route and spending ceiling up front. The agent can research people on suitable accounts that still lack buying signals. This does not qualify those accounts for outreach. Use **Leads** to review all accounts, including archived ones. Use **New campaign** to start another brief under the same profile. Each campaign has its own setup and requires an explicit selection.

For paid research give the agent a cumulative campaign ceiling and explicit permission to proceed. Each approved batch divides remaining funds between its requests unless you supply smaller limits. You can request a quote before execution. The [research instructions](plugins/sales-pipeline/HARNESS.md) explain limits and recovery. No automatic paid fallback is enabled. HubSpot synchronization remains on the roadmap.

For example, after setting up the campaign and confirming the Treg team, try this prompt.

> Use the studio profile and spring campaign on the Studio team in live mode. I authorize paid Treg research up to $0.50 total for this campaign, including previous spend. Find five potential buyers, save sourced contacts and show me the strongest leads. Stop if the cost is uncertain. Do not send anything.

## How to read lead scores

In **Leads**, filter by temperature and open a record to see why it ranked there and what to check next. The original evidence score determines the initial stage. Research priority changes as you find contacts and as evidence ages. An archived account can become Warm while it still needs qualification.

**Priority if confirmed** shows how a recent valid provider check could change the company's research priority. The email bonus counts once per company. The preview leaves the saved evidence, qualification and outreach permissions unchanged. If five or more companies share the same breakdown, compare their sources and review each score before expanding the search.

- **Hot** indicates an active buying conversation or a strong match with recent evidence of need.
- **Warm** identifies a promising account that needs more research. A verified email alone cannot establish demand.
- **Cold** means the evidence is weak. If the first five accounts look identical, revisit the target and search terms before spending more.
- **Blocked** keeps excluded or restricted records out of prospecting.

Music has separate rules. An outlet with strong genre fit can stay Warm until its submission route is confirmed open. See the [scoring rules](plugins/sales-pipeline/shared/qualification.md#research-priority-and-qualification) for weights, freshness and qualification checks. No temperature authorizes outreach.

## Work in the coding assistant

Once installed, start a new session. Select Sales Pipeline in Codex or use the Claude Code command in the table. Tell the assistant which profile and campaign to use and whether to preview or save. Start with a zero budget. Select another workspace explicitly when switching identities.

| Claude Code command | What to ask either assistant |
| --- | --- |
| `/sales-pipeline:pipeline` | Walk me through my first sales pilot. |
| `/sales-pipeline:setup` | Set up my own consulting offer under alex / advisory in live mode at $0. Interview me, preview changes and save my answers. |
| `/sales-pipeline:crm` | Open my local CRM and explain which replies need attention. |
| `/sales-pipeline:research` | Check Treg and quote a free search for five companies. Wait for my approval. |
| `/sales-pipeline:leads` | Show the morning queue. Explain the strongest lead and what evidence is missing. |
| `/sales-pipeline:outreach` | Draft one message using my approved proof. Show the source and an alternative opening. |
| `/sales-pipeline:deals` | Turn my discovery notes into confirmed requirements, assumptions and a dated next action. |
| `/sales-pipeline:weekly` | Compare cohorts, objections and overdue work. Recommend one change for next week. |
| `/sales-pipeline:revenue` | Set my INR target, log collections and compare contribution per hour for this month. |
| `/sales-pipeline:release` | Set up a music release and review eligible outlets for one track. |
| `/sales-pipeline:odoo` | Prepare a private manual opportunity import and permission checklist. |

The assistant asks for missing scope. Local actions in live mode write to your own data directory. Treat approval prompts as instructions for a trusted agent. Someone with terminal access can supply confirmation fields. This is a single-operator tool. Avoid loading sensitive records into a hosted model without appropriate permission.

## Try it without an account

Download the whole directory, open a terminal at its root and use Python 3.11 or later. No Python packages or build step are required. Substitute `python3` or `py -3.13` if needed.

```sh
python plugins/sales-pipeline/demo.py
```

Open the private loopback link printed in your terminal. In **Leads**, select a domain to review the evidence and available actions. Try **Home** and **Weekly**. The demo uses 12 fictional accounts and disables external research. Press Ctrl+C to stop and discard demo changes. Never forward or publish a server URL. It grants access to that session.

## Install the plugin

Keep the entire marketplace directory in a stable location. Use one or both command pairs from its root. If the host cannot resolve `.`, give it the absolute path to the directory containing the marketplace files.

**Codex** ([packaging guide](https://developers.openai.com/codex/plugins/build))

```sh
codex plugin marketplace add .
codex plugin add sales-pipeline@sales-tools
```

**Claude Code** ([marketplace guide](https://code.claude.com/docs/en/plugin-marketplaces))

```sh
claude plugin marketplace add ./
claude plugin install sales-pipeline@sales-tools
```

Start a fresh session. In Codex choose the Sales Pipeline plugin in the composer and request its pipeline skill. In Claude Code invoke `/sales-pipeline:pipeline`. For example, ask “Use Sales Pipeline for personal, campaign team-training, dry mode, $0 budget. Compare the proposed filters with my six examples and show a quote for five accounts.” Both hosts use the same local campaign when run under the same user and storage root.

## Starter profiles

| Profile | Example campaign | Setup |
| --- | --- | --- |
| `personal` | `team-training` | Independent training and advisory work |
| `team` | `process-review` | Service delivery and implementation |
| `music` | `release-001` | Release promotion and artist bookings. Confirm rights and configure the private artist roster first. |
| Any other slug | `first-pilot` | A blank offer for your own business |

The operating day follows your computer's local date. Financial summaries use INR. Treg lookups use a separate USD budget of zero.

## Create a private campaign

```sh
cd plugins/sales-pipeline
python sales.py --profile personal --campaign team-training --mode live --budget 0 init
python sales.py --profile personal --campaign team-training --mode live --budget 0 serve
```

1. Open the link and complete **Setup** before adding accounts. Stop the server with Ctrl+C. For the second starter, repeat both commands with `--profile team --campaign process-review`. Use `music` with one campaign per release for the label workflow. Ask the setup skill to configure the authorized roster before drafting pitches or entering bookings. Other profile slugs use the custom starter.
2. Use the setup skill to complete the profile, or edit the private `config.json` path printed by init. Replace example buyer criteria, signals, exclusions, good and poor fits, and three writing samples. Set holidays as ISO dates. Review [the exercise](plugins/sales-pipeline/shared/personal-exercise.md) or [the workflow walkthrough](plugins/sales-pipeline/shared/team-process.md) before approving any claim. Each approved sentence in `proof` needs its exact text as a key in `proof_sources` pointing to a permitted URL. Both start empty.
3. Restart serve. Use **Add lead** or the [CLI reference](plugins/sales-pipeline/REFERENCE.md) to import reviewed facts. Check replies and due work daily. Review cohorts each Friday. No recurring job is installed.

## Optional Treg research

Install the official [Treg CLI](https://treg.to/llms.txt) on PATH. Use the native Windows release on Windows. Authenticate locally and confirm the intended team.

```sh
treg login
treg whoami
treg catalog search --free "company search"
```

Never put keys in this repository or in agent prompts. Catalog and quote requests contact Treg. Live lookups share the submitted inputs with external providers. Review privacy obligations and request authorization before sharing real data. Unsupported or exhausted free routes stop the workflow. Use reviewed manual imports if needed.

## Playbook coverage

The [operating checklist](plugins/sales-pipeline/CHECKLIST.md) connects each step to a skill and explains which checks must happen outside the plugin. The coding assistant handles research, drafting, music and finance actions. The browser shows the sales queue, release outlet summaries and current-month figures. Use the assistant to update the label and financial ledgers.

## Test and package from source

From a clean Git checkout with Python 3.11 or later, run `python -B -m unittest discover -s tests`. The tests use synthetic records. To build the Windows ZIP, run these commands in PowerShell at the repository root.

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install "pyinstaller>=6,<7"
.\.venv\Scripts\python.exe build_windows.py "$HOME\Downloads\Sales-Pipeline"
```

The output directory contains an unsigned `SalesPipeline.exe` and `sales-pipeline-windows.zip`. Extract the ZIP for plugin installation. The executable alone opens the dashboard. Treg requires a separate installation and login.

## Operating boundaries

- Each campaign stores private configuration and SQLite data under `~/.sales-pipeline/<profile>/<campaign>/`. Set `SALES_HOME` to a private absolute directory before init to relocate the entire workspace. Back up the whole root including the ownership and suppression registry with servers stopped.
- This is a **single-operator** application. Profile checks cannot isolate users sharing filesystem access. Restrict the root to the owner. Never share the personal workspace with a team. Independent roots do not share suppressions. Reconcile ownership and opt-outs manually before any release across disconnected workspaces.
- Use synthetic fixtures for testing. Never commit contacts, notes, drafts, private links or exports. Sending, inbox verification, legal review and HubSpot imports remain human steps. See [manual HubSpot import](plugins/sales-pipeline/REFERENCE.md#hubspot-import).
