---
name: crm
description: Open the local all-in-one sales CRM or fictional demo in a browser, select a workspace and explain the queue in plain language.
---

Read `../../HARNESS.md` and `../../REFERENCE.md`. These shared instructions work in both Claude Code and Codex. Guide in plain language and never require the user to type commands or JSON.

Start with unscoped `sales.py workspace` (metadata only) and resolve the user's plain-language names to a workspace ID yourself; never ask for slugs or scan files. Explicitly selecting or changing workspace in the same session is allowed; no fresh session is required. For an explicitly requested fictional demo only, run `demo.py --open` from the plugin root in a background shell. The demo has no live profile and never uses Treg. Do not print the private session URL in chat.

For real data:

For sales campaigns, distinguish saved contacts from research-only addresses and provider checks. Explain conditional priority separately from the current score. For an Excel download, direct the operator to **Leads → Export all to Excel**. It includes the whole selected campaign, even filtered-out and restricted accounts. Keep downloaded files private and outside the repository. See the [export reference](../../REFERENCE.md#excel-export).

1. Confirm state with the workspace metadata and, for the chosen workspace, `profile` and `leads` (`{}` returns an array, possibly `[]`). If uninitialized, use `../setup/SKILL.md` first. Treat an empty array as a valid empty campaign, explain no accounts were saved yet, and offer setup, a reviewed small import or a research plan instead of retrying blindly. Explain that the CRM permits local edits and never sends messages. If the user wants a read-only view, run `today` or `weekly` in dry mode and report in chat.
2. For an editable all-in-one CRM, use the harness's long-running background shell to run `sales.py open` with no flags; it opens with an explicit scope picker. To preselect a workspace, use `sales.py --workspace-id ID open`. It opens the system browser itself. Keep the process alive and report whether it emitted the launch confirmation. Never copy the capability URL, move the server to a public interface or expose it via a tunnel. Open it after live changes have been written and read back so the operator sees saved state.
3. If there is no browser or persistent background shell, give the user the scoped command ending in `serve` (with `--workspace-id ID` when helpful) to run in their own private local terminal. Do not run `serve` in a captured tool log. For a remote harness the user needs the plugin and private data on their own machine.
4. Explain the explicit scope picker: Home for pending replies and reviews, Leads for every account and its contacts, Weekly for cohorts and Setup for sender edits. Click an account to see evidence and permitted actions. Use the setup skill for proof and audience edits. An open server exits after 30 minutes without API activity. On request stop only the specific background process started for this session.
5. For the music workspace, use `../release/SKILL.md` for promotion and `../revenue/SKILL.md` for receipts; paid research is supported for music when authorized. Today and Outlets show the release queue, and Weekly shows channel metrics. Keep promotion contacts outside sales opportunities.
6. Report what the operator should look at next in plain language: due replies, reviewed drafts, blocked items and one next decision. Use fictional examples such as `team.example` and Sam Lee, and never expose private session URLs or personal data in public files.
