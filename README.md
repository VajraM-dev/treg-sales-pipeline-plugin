# Sales Pipeline

A local sales CRM and shared plugin for Codex and Claude Code. Review account evidence, qualify buyers, prepare drafts, record replies and track deals from one profile at a time. The plugin never sends or schedules messages. Treg lookups require approval and a free route.

## Work in the coding assistant

Once installed, start a new session. Select Sales Pipeline in Codex or use the Claude Code command in the table. Tell the assistant which profile and campaign to use and whether to preview or save. Start with a zero budget. Use a fresh session for a different identity.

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

Open the private loopback link printed in your terminal. In **Today**, select a domain to review the evidence and available actions. Try **Deals** and **Weekly**. The demo uses 12 fictional accounts and disables external research. Press Ctrl+C to stop and discard demo changes. Never forward or publish a server URL. It grants access to that session.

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

1. Open the link and complete **Setup** before adding accounts. Stop the server with Ctrl+C. For the second starter, repeat both commands in a fresh session with `--profile team --campaign process-review`. Use `music` with one campaign per release for the label workflow. Ask the setup skill to configure the authorized roster before drafting pitches or entering bookings. Other profile slugs use the custom starter.
2. Use the setup skill to complete the profile, or edit the private `config.json` path printed by init. Replace example buyer criteria, signals, exclusions, good and poor fits, and three writing samples. Set holidays as ISO dates. Review [the exercise](plugins/sales-pipeline/shared/personal-exercise.md) or [the workflow walkthrough](plugins/sales-pipeline/shared/team-process.md) before approving any claim. Each approved sentence in `proof` needs its exact text as a key in `proof_sources` pointing to a permitted URL. Both start empty.
3. Restart serve. Use **Add account** or the [CLI reference](plugins/sales-pipeline/REFERENCE.md) to import reviewed facts. Check replies and due work daily. Review cohorts each Friday. No recurring job is installed.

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

## Operating boundaries

- Each campaign stores private configuration and SQLite data under `~/.sales-pipeline/<profile>/<campaign>/`. Set `SALES_HOME` to a private absolute directory before init to relocate the entire workspace. Back up the whole root including the ownership and suppression registry with servers stopped.
- This is a **single-operator** application. Profile checks cannot isolate users sharing filesystem access. Restrict the root to the owner. Never share the personal workspace with a team. Independent roots do not share suppressions. Reconcile ownership and opt-outs manually before any release across disconnected workspaces.
- Use synthetic fixtures for testing. Never commit contacts, notes, drafts, private links or exports. Sending, inbox verification, legal review and HubSpot imports remain human steps. See [manual HubSpot import](plugins/sales-pipeline/REFERENCE.md#hubspot-import).
