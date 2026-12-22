---
name: pipeline
description: Guide a first sales campaign in plain language for Claude Code or Codex, from setup through reviewed research batches and CRM review.
---

Read ../../shared/qualification.md. Report research temperature and the next evidence gap separately from eligibility. Use the returned priority fields. Never promote an outlet or contact on temperature alone. Check target conflicts and repeated scores before extending a search.

Read `../../HARNESS.md` and `../../REFERENCE.md` first. These instructions are shared by Claude Code and Codex. For help, show the relevant examples below without accessing private data. For an actual request, read the matching sibling `SKILL.md` and carry it out. Never require the user to learn command syntax, edit JSON or supply slugs.

Always run unscoped `sales.py workspace` first and resolve the user's plain-language names to a workspace ID yourself; never manually scan files or ask for slugs. For scoped commands use `--workspace-id ID` in place of `--profile` and `--campaign` (original syntax still works). Explicitly selecting or changing workspace in the same session is allowed; no fresh session is required. Default to dry mode and `$0` when mode or budget is unspecified, but accept an authorized bounded research budget including music and stop on uncertain costs or scope changes. A user's explicit bounded go-ahead (amount/team/campaign intent) covers the whole campaign task without re-asking per step. Use fictional examples such as `team.example` and Sam Lee; never put live contacts or private data in the repository.

## Guided path

1. **Understand the outcome in plain language.** Ask what they sell, who buys and what they want next. Run `workspace` to find an existing workspace or route to setup. For music, use `../release/SKILL.md` with the music workspace; music release work remains separate from sales campaigns and prospects.
2. **Prepare one campaign.** Use `profile` for the chosen workspace without loading contacts. If uninitialized or first campaign, follow `../setup/SKILL.md` and preview `init` then `configure`. For another campaign in an initialized workspace, preview `create_campaign` with `{"campaign":"team-workshop","offer":"An AI review exercise. A short workshop for engineering teams.","target":"Engineering teams adopting coding assistants","buyers":["CTO","Head of Engineering"]}` in dry mode; show the plan/diff briefly and proceed live when already approved or authorized, without re-asking per step. Read back with `campaigns` and select the new workspace by ID without a fresh session.
3. **Research in small planned batches.** Confirm state with `leads` (`{}` returns an array, possibly `[]`). Use `run_plan` with 1–5 requests per batch; show the plan briefly and proceed when already approved. Do not force manual quote/lookup unless a preview is requested. Continue automatically through authorized research stages to saved leads within the approved scope and ceiling; do not pause for repeated per-step confirmation.
4. **Target accounts before people.** Import reviewed account evidence and scores first (see `../research/SKILL.md`). Exclude firms already selling the same offering by default unless the user explicitly targets partners. Then research contacts with `buyer`, `email` and `verify` using `run_plan` or, when preview requested, `quote`/`lookup`: for `monitor`, `researched` or `qualified` accounts, or `archived` with `fit>=15` and no exclusions/disqualifiers, with a clear guard. Research several people per company; existing contacts do not block additional people. Paid research is supported including music when authorized; never guess an email and stop on uncertain costs, guard conflicts or scope changes.
5. **Record reviewed people with `prospect`.** Repeat `prospect` once per person with required `domain`, `contact`, `role` and `source_url`, plus only verified optional fields (`email`, `verification:"valid"`, `confirmed:true`, `verified_date` set to today, HTTPS `verification_source`). Retain even unverified people as prospects, omitting uncertain email and unconfirmed optional fields. No outreach yet: normal gates in `../outreach/SKILL.md` still require valid confirmed verification, current role, clear ownership/suppression, no pause warnings, a reviewed draft, explicit approval and an actual manual contact record. Never send or schedule.
6. **Read back and open the CRM.** After every live change, read the selected record back with `lead`, `profile`, `leads` or `campaigns`. Report what changed, what is blocked and one next decision. Offer `sales.py open` (all-in-one CRM with explicit scope picker) or `sales.py --workspace-id ID open` for preselection, in a background shell, never printing the capability URL. For a complete sales pilot, aim for five reviewed drafts per identity or explain the shortfall; never assume a message was sent.
7. **Recover from empty results.** If `campaigns`, `leads`, a plan/lookup or an import returns `[]` or no rows, treat it as valid and do not loop, guess or fabricate. Check workspace selection, initialization, filters/exclusions and `ledger`; offer a smaller batch, reviewed manual import, authorized plan or setup next step.

## Route the request

| Request | Instructions |
| --- | --- |
| Set up my offer, identity, evidence and Treg | ../setup/SKILL.md |
| Create another campaign under my profile | ../setup/SKILL.md |
| Open the CRM or try a demo | ../crm/SKILL.md |
| Find companies, monitor signals, import research | ../research/SKILL.md |
| Review leads, qualify an account, research buyers | ../leads/SKILL.md |
| Draft, review a reply or log a manual contact | ../outreach/SKILL.md |
| Discovery, proposals, wins, losses or transfer | ../deals/SKILL.md |
| Friday sales review or manual HubSpot export | ../weekly/SKILL.md |
| Monthly targets, collections, royalties or contribution | ../revenue/SKILL.md |
| Prepare a manual Odoo import | ../odoo/SKILL.md |
| Music label, release planning, outlet review and promotional pitches | ../release/SKILL.md |

Music uses the release and revenue skills with the music workspace; never use sales prospects or stages for release work. Paid research is supported for music when authorized. When ownership between identities is uncertain, ask for the human assignment before proceeding. Use only synthetic records for workflow rehearsals. End each session with what changed, what remains blocked and one next decision.
