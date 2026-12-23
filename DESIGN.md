# Sales Pipeline

A lightweight, light navy-and-teal CRM for nontechnical sales users. A calm paper canvas, deep navy sidebar, teal primary actions and editorial serif headings focus attention on the next human action. One dashboard serves every profile and campaign, while each selected workspace stays scoped to one profile and campaign. The CRM never sends or schedules messages.

## Information architecture

- **Header workspace selector:** an explicit profile select and campaign select. The dashboard loads only after a workspace is chosen; an initial default may be supplied by the workspace response, including none. Switching resets search, filters, forms and open dialogs, ignores stale responses and refreshes the overview.
- **Overview:** Home always includes an overview of every profile and campaign with its own scoped totals for accounts, contacts, verified contacts, outlets, research spend, unresolved research and overdue work, plus workspace warnings. Each card opens that workspace in the same dashboard. Totals are never merged across profiles.
- **Sidebar:** Home, Leads (Outlets for music), Deals (sales only), Weekly and Setup. New campaign and Refresh stay in the header; Add lead appears only inside an open sales workspace.
- **Home:** the workspace overview sits alongside the selected workspace action summary with clickable counts for replies waiting, overdue, drafts to review and ready-to-contact leads, followed by a prioritized action list. Music Home summarizes eligible outlets, follow-ups due, contacted and replies. Blocked or ownership-conflicted leads are never counted as ready to contact.
- **Campaign research** follows the Home action list. It separates saved contact totals from past provider checks and shows hot and warm research candidates, including eligible archived accounts.
- **Leads** counts companies and displays one row per person, retaining companies with no contacts. Search matches people, roles, addresses and check results. Research addresses carry a visible label. A projected priority appears when confirming a provider result would raise the account's priority. Responsive cards replace the table on small screens.
- **Export all to Excel** uses an authenticated request for a fresh, read-only dashboard snapshot. The server builds the selected campaign's workbook in memory with separate CRM and research columns. Text cells use literal strings so imported content cannot become a formula. Search and status filters stay local to the view.
- **Deals** groups discovery, opportunity, proposal, won and lost accounts with links to the same detail drawer.
- **Weekly:** finance summary, first-contact cohorts, overdue work, objections and recommendation. Music shows finance and channel results.
- **Setup:** editable identity fields, approved claims and the profile campaign list for sales profiles. Every scoped request, including dashboard, edits, imports and campaign creation, carries the selected opaque `workspace_id`; only the workspace overview request is unscoped.

## Detail and campaign flow

- Lead detail opens in an accessible native dialog/drawer with next action, blocked reason, contacts, evidence, score breakdown, activity history, draft preview and state-appropriate manual actions. Blocked, suppressed or handed-off accounts disable actions and never present a ready label. No send control exists. Forms record manual events only and confirm opt-out or bounce suppression.
- New campaign opens a dialog that creates a sibling in the selected profile via `create_campaign`, lists campaigns from the scoped dashboard response and never changes the current workspace until the user chooses it. Success refreshes the overview and offers Open campaign, so a newly created campaign can be selected immediately in the same dashboard.
- Loading, empty, blocked, error and paused states are explicit; all dynamic content is escaped and all controls are keyboard accessible.
