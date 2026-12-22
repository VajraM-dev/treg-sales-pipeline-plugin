---
name: crm
description: Open the local sales CRM or fictional demo in a browser and explain the queue.
---

Read ../../HARNESS.md. For an explicitly requested fictional demo only, run demo.py --open from the plugin root in a background shell. The demo has no live profile and never uses Treg. Do not print the private session URL in chat. For real data follow these steps.

For the music profile, use ../release/SKILL.md for promotion and ../revenue/SKILL.md for receipts. Today and Outlets show the release queue. Weekly shows channel metrics. Keep promotion contacts outside sales opportunities.

1. Confirm one campaign and run profile. If uninitialized, use ../setup/SKILL.md first. Explain that the CRM permits local edits and never sends messages. If the user wants a read-only view, run today or weekly in dry mode and report in chat.
2. For a requested editable CRM use the harness's long-running background shell facility to run the scoped command with --mode live --budget 0 open. This opens the system browser itself. Keep the process alive and report whether it emitted the launch confirmation. Never copy the capability URL, move the server to a public interface, or expose it via a tunnel.
3. If there is no browser or persistent background shell, give the user the exact scoped command ending in serve to run in their own private local terminal. They can open the printed URL there. Do not run serve in a captured tool log. For a remote harness the user needs the plugin and private data on their own machine.
4. Explain Today for pending replies and reviews, Deals for all stages, Weekly for cohorts and Setup for sender edits. Click an account to see evidence and permitted actions. Use the setup skill for proof and audience edits. An open server exits after 30 minutes without API activity. On request stop only the specific background process started for this session.
