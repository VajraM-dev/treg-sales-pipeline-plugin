# Sales Pipeline

Find the right people to contact, say something relevant, follow up, and learn which ideas lead to
conversations. Claude Code or Codex does the research and writing. A local dashboard lets you read the
results and act on them. It never sends anything: you copy each message and send it yourself.

**Version 2.0.0 is not published yet.** The download commands below will work once it is. Until then,
[build it from source](#build-from-source).

Country rules for cold email are guidance, not legal advice. Check them yourself before you send.

## Install

No administrator rights, Rust or Python needed. The installer checks the download against a SHA-256
checksum and adds `pipeline` to your PATH. Open a new terminal afterwards.

**macOS and Linux** (these builds are tested only in CI)

```sh
curl -fsSL https://raw.githubusercontent.com/VajraM-dev/treg-sales-pipeline-plugin/v2.0.0/install/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/VajraM-dev/treg-sales-pipeline-plugin/v2.0.0/install/install.ps1 | iex
```

**By hand:** from `https://github.com/VajraM-dev/treg-sales-pipeline-plugin/releases/download/v2.0.0/`,
download `SHA256SUMS` and your archive: `pipeline-x86_64-pc-windows-msvc.zip`, or `pipeline-<target>.tar.gz`
for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-musl` or
`aarch64-unknown-linux-musl`. Compare the checksum, unpack, and put the program in a folder on your PATH.

`pipeline update` installs the newest version. `pipeline uninstall` removes the program and keeps your data.

### Build from source

Needs [Rust](https://rustup.rs) 1.92 or later. From a copy of this repository:

```sh
cargo install --path . --locked --bin pipeline
pipeline doctor
```

Run it again to update. Remove it with `cargo uninstall sales-pipeline`, which keeps your data.

### With Claude Code or Codex

From a copy of this repository:

```sh
claude plugin marketplace add ./
claude plugin install sales-pipeline@sales-tools
```

```sh
codex plugin marketplace add .
codex plugin add sales-pipeline@sales-tools
```

Start a new session and ask it to set up Sales Pipeline. It tells you before installing the program.
The skills are `setup`, `campaign` and `write`.

## Your first campaign

Tell the agent: "Start a sales campaign for me." Then:

1. **You explain.** It asks what you sell, who has the problem and in which countries.
2. **It suggests.** Two or three campaigns, each with a reason. Pick one, several or all.
3. **You see the plan.** The Plan page shows the campaigns, the five steps, the cost and what it will never do.
4. **You approve once.** Set one amount for everything and press "Approve and start". The agent cannot approve it.
5. **It runs on its own.** It finds companies, checks them for free, finds the right people, checks their email
   addresses and writes the messages. You can follow each step on the Plan page, and stop at any time.
   More money goes to the campaign that finds the most good people. The total never goes over your amount.
6. **You read, edit and send.** Copy a message from Today, send it from your own mailbox, press "I sent it".
7. **You follow up.** Today shows who to answer and who needs a follow-up: after 4 working days, then after 5 more.
8. **You learn.** From 50 people contacted, review the campaign: keep it, change it or stop.

To use the "Ask Claude" buttons, tell the agent to listen for dashboard requests.

## Use it without an agent

```sh
pipeline open
pipeline open --demo
```

The first opens your dashboard. The second shows invented data. Press Ctrl+C in the terminal to stop it.
You can read, copy, mark as sent, log replies, change status and export. New research and writing need an agent.

## Menu

Run `pipeline` in a terminal. On first run it starts setup. After that:

1. Open the dashboard
2. See who to contact today
3. Log a reply
4. Find a contact
5. Budgets and spending
6. Switch or add a profile
7. Settings, import and export
8. Check that everything works

Every item is also a command. Add `--help` to a command for an example. `pipeline doctor` checks the
installation and explains each fix.

## Paid research

Lookups use your own [Treg](https://treg.to/llms.txt) sign-in. You see the likely and maximum cost and
approve one amount first. A lookup that could go over it does not run.
Everything else works without Treg.

## Opt-outs

When someone asks you to stop, log the reply as an opt-out. It blocks the person and their company in every
profile. Only a person can lift it, in a terminal, with a reason:

```sh
pipeline contact correct-optout <contact> "Logged for the wrong person"
```

A bounced address blocks only that address.

## Your data

It stays on your computer, in one database in your system's application data folder. Set
`PIPELINE_HOME` to use another folder. Deleting a contact removes their details, messages and history. If
they opted out, a one-way code of their address is kept, so they are not contacted again. `pipeline import --from <folder>` brings in 1.x agency data and
leaves the old folder unchanged.

## Music releases

2.0 does not handle music yet. Until Stage 2, use 1.4.1 (Python 3.11 or later), from a separate copy:

```sh
git clone --branch v1.4.1 https://github.com/VajraM-dev/treg-sales-pipeline-plugin.git sales-pipeline-1.4.1
cd sales-pipeline-1.4.1/plugins/sales-pipeline
python sales.py --profile music --campaign release-001 --mode live --budget 0 init
python sales.py --profile music --campaign release-001 --mode live --budget 0 serve
```

Its README explains the rest. Run it from the command line; the 2.0 plugin replaces the 1.4.1 skills.

## Licence

[MIT](LICENSE).
