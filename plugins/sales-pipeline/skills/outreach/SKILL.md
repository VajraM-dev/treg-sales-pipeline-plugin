---
name: outreach
description: Draft and review sales messages, log manual contacts, classify replies and manage follow-ups. Never send.
---

Start by reading `../../HARNESS.md` (shared invocation, safeguards, scope, resolving the plugin root, privacy), then `../../REFERENCE.md` (CRM inputs and Workspace), `../../shared/playbooks/operations.md`, `../../shared/qualification.md`, and the selected workspace's profile configuration: sender, signature, calendar, owner, offer, approved `proof` with `proof_sources`, holidays and writing samples. These instructions work in Claude Code and Codex. Guide the operator in plain language and never require them to type commands or JSON.

Always run unscoped `sales.py workspace` first and resolve plain-language names to a workspace ID yourself; never ask for slugs or scan files. Explicitly selecting or changing workspace in the same session is allowed without a fresh session. Use `--workspace-id ID` in place of `--profile` and `--campaign` for scoped commands (original syntax still works). Default to dry mode and `$0` when unspecified; outreach never spends, so keep `--budget 0` here. Paid research follows the capped/authorized workflow in HARNESS.md and this skill never sends. Use only this workspace's data, identity and approved material. Dates are `YYYY-MM-DD`; the operating day is the local time of the host. Use fictional examples such as `team.example` and Sam Lee when explaining drafts.

Use this command form throughout (payload JSON goes via stdin `-` or a private UTF-8 file outside the repository; never interpolate evidence into shell commands):

```sh
python "<plugin-root>/sales.py" --workspace-id <id> --mode <dry|live> --budget 0 ACTION [file.json|-]
```

1. **Check release preconditions.** No outreach starts until every normal gate passes; a `prospect` record or import alone is not permission to draft. For inbound responses jump directly to reply handling even during a pause. For drafting or contact, run `lead` with the domain and `today`; if the lead is missing or `leads` (`{}`) returns `[]`, explain the empty result and recover through `leads`/`research` instead of inventing a record. If `pause` is non-empty, stop and resolve pause warnings first (`approve` and `contacted` are blocked while paused). Confirm the account is `verified` (or `contacted` with `next_date` due today for a follow-up), its verification is `valid` and dated, the buyer's current role was recorded through `prospect` or `verify`, ownership/conflicts/suppression are `clear`, and this is the only active conversation for the account. Never contact an account owned or suppressed in another profile; stop for manual review on conflict.
2. **Assemble the draft inputs.** Choose exactly one approved proof sentence from the profile's `proof` list (it must match verbatim and have its URL in `proof_sources`), relevant to the observed fact and buyer. Pick one relevant opening question, one alternative opening question, and one imperative ask. Keep links, emails and domain-like text out of `question`, `alternative`, `ask` and the contact name; sender, signature, calendar link and the subject (first sentence of `offer`) come from configuration only. Never invent claims, metrics, customers or readiness, and never load company proof or links into the personal profile, or vice versa.
3. **Generate the draft.** Send to `draft` in dry mode first, then live after the operator confirms the inputs:

   ```json
   {"domain":"team.example","proof":"Our exercise covers review tests.","question":"How do reviewers spot risky changes?","alternative":"Which changes get extra tests?","ask":"Reply for a sample exercise."}
   ```

   `question` and `alternative` each must contain exactly one `?`, at the end. `ask` must contain no `?` and state a single next step. The tool builds sender, recipient, subject, body, proof source, source URL and `draft_id`; status becomes `drafted`.
4. **Review, then approve only on real human review.** Present the full draft: recipient, sender, subject, body, proof and its `proof_source`, `source_url`, the opening question, alternative and ask. The human checks recipient, current role, sender identity, calendar link, dated fact, approved claim and applicable market rules. If anything changes, rerun `draft` so a new `draft_id` is issued. Only after explicit human confirmation that the latest draft is reviewed, run `approve`:

   ```json
   {"domain":"team.example","reviewed":true,"draft_id":"<latest draft_id>"}
   ```

   Status `ready` means staged for manual sending only. The plugin never sends or schedules. Approval fails if configuration changed since drafting; redraft instead of bypassing.
5. **Record only actual manual contact.** After the operator confirms what really happened (including whether it was delivered), run `contacted` with the approved `draft_id`:

   ```json
   {"domain":"team.example","delivered":true,"draft_id":"<approved draft_id>"}
   ```

   A draft never counts as contact. The first delivered touch records `first_contact` and schedules the next follow-up four business days later; a second delivered touch schedules five more business days; a third stops the sequence. Business days skip weekends and configured holidays. An undelivered touch sets `delivered: false` and schedules no follow-up.
6. **Follow up on schedule.** When a `contacted` account is due, check for any reply first; if none, draft a follow-up with new, useful input for each touch (first follow-up: share one relevant exercise or workflow example; second: ask whether the topic belongs with someone else or should be closed), then review, approve and record the actual send as above. Stop after three touches or any reply. After the second touch only a referral-or-closure question belongs; never stack email and other channels on the same day.
7. **Classify every reply and stop the sequence.** Any reply cancels follow-ups. Run `reply` with the actual `kind`; add `objection` only when known; add a non-past `date` for `later` or `out of office`:

   ```json
   {"domain":"team.example","kind":"interested","objection":"Time commitment"}
   ```

   Kinds: `interested`, `information`, `wrong person`, `later`, `no`, `opt-out`, `bounce`, `out of office`. `no`, `opt-out` and `bounce` close the account; `opt-out` and `bounce` suppress across the shared registry, and a first-touch bounce marks the touch undelivered. `replied` statuses schedule a task the next business day (or on the supplied date for `later`/`out of office`).
8. **Record the human response and next step.** Handle the reply manually within one business day: `interested` gets two meeting options and one scoping question; `information` gets the requested asset plus a reconnect date; `wrong person` asks once for a referral and any new contact is verified through `leads` before contact; `later` and `out of office` pause until the stated date; refusals and opt-outs are closed. After the human has handled it, record the next action with `task` (required `answered: true` clears the overdue-reply pause):

   ```json
   {"domain":"team.example","notes":"Shared agenda","answered":true,"next_action":"Confirm meeting","next_date":"2027-01-12"}
   ```

9. **Report and read back.** After a live draft, approval, contact or reply change, read the account back with `lead` and offer to open the CRM via ../crm/SKILL.md. Show due follow-ups, drafts awaiting review, replies needing a human response and the action taken for each (kind, suppression, next action/date), plus anything paused or blocked. Stop on pause warnings, unapproved proof, missing review confirmation, identity mismatch, ownership/suppression conflicts or an account that is not eligible to draft. Use only fictional examples and keep private data out of the public repository.
