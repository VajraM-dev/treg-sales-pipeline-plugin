//! Every command. Each one calls one service function.

use std::ffi::OsStr;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::{Duration, Instant};

use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::menu::{self, Item};
use super::output::{Output, clean, table};
use crate::error::{Error, Kind, Result};
use crate::model::{
    BudgetView, Campaign, CampaignState, ContactFilter, Detail, Fit, MessageView, NewBet,
    NewContact, NewPlan, NewProfile, NewRequest, NewRoute, PlanState, PlanView, Profile,
    ProfileKind, ReplyKind, RequestAction, RequestView, RouteKind, Scope, Status, StepState,
};
use crate::rules::usd;
use crate::store::{self, Store};
use crate::treg::Treg;
use crate::{demo, export, import, recipes, service, treg, web};

#[derive(Parser)]
#[command(
    name = "pipeline",
    version,
    about = "Find the right people to contact, follow up, and learn what leads to conversations.",
    after_help = "Example:\n  pipeline today --json"
)]
pub struct Cli {
    /// Print one JSON result instead of text.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(
        about = "Start the dashboard and open the browser",
        after_help = "Example:\n  pipeline open --demo"
    )]
    Open {
        /// Use invented data in a temporary database.
        #[arg(long)]
        demo: bool,
    },
    #[command(
        about = "List who to contact today, and why",
        after_help = "Example:\n  pipeline today"
    )]
    Today,
    #[command(
        about = "Summarise the profile, waiting work and next step",
        after_help = "Example:\n  pipeline status --json"
    )]
    Status,
    #[command(
        about = "Create, show, list, change or switch profiles",
        after_help = "Example:\n  pipeline profile show"
    )]
    Profile {
        #[command(subcommand)]
        command: Option<ProfileCommand>,
    },
    #[command(
        about = "Show, create, approve or run the plan for your campaigns",
        after_help = "Example:\n  pipeline plan show"
    )]
    Plan {
        #[command(subcommand)]
        command: Option<PlanCommand>,
    },
    #[command(
        name = "campaign",
        alias = "bet",
        about = "Create, show, list or change campaigns",
        after_help = "Example:\n  pipeline campaign list"
    )]
    Bet {
        #[command(subcommand)]
        command: Option<BetCommand>,
    },
    #[command(
        about = "Search, show, add, edit or remove contacts",
        after_help = "Example:\n  pipeline contact search"
    )]
    Contact {
        #[command(subcommand)]
        command: Option<ContactCommand>,
    },
    #[command(
        about = "Change a lead's status, reply, snooze, close or fit",
        after_help = "Example:\n  pipeline lead status 1 ready"
    )]
    Lead {
        #[command(subcommand)]
        command: LeadCommand,
    },
    #[command(
        about = "Save, show or mark a message as sent",
        after_help = "Example:\n  pipeline message save 1 --file draft.txt"
    )]
    Message {
        #[command(subcommand)]
        command: MessageCommand,
    },
    #[command(
        about = "Estimate or run a research recipe",
        after_help = "Example:\n  pipeline research estimate find_people --campaign 1 --rows 5"
    )]
    Research {
        #[command(subcommand)]
        command: ResearchCommand,
    },
    #[command(
        about = "Show or approve budgets",
        after_help = "Example:\n  pipeline budget approve 1 3.00"
    )]
    Budget {
        #[command(subcommand)]
        command: Option<BudgetCommand>,
    },
    #[command(
        about = "Wait for and print a browser request",
        after_help = "Example:\n  pipeline listen --wait 300"
    )]
    Listen {
        /// Seconds to wait for a request.
        #[arg(long, default_value_t = 1500)]
        wait: u64,
    },
    #[command(
        about = "Add or finish browser requests",
        after_help = "Example:\n  pipeline request finish 1 --file result.txt"
    )]
    Request {
        #[command(subcommand)]
        command: RequestCommand,
    },
    #[command(
        about = "Bring in data from version 1.x",
        after_help = "Example:\n  pipeline import --from /path/to/old-data --yes"
    )]
    Import {
        /// The old data folder to read.
        #[arg(long)]
        from: PathBuf,
        /// Write the changes without a confirmation.
        #[arg(long)]
        yes: bool,
    },
    #[command(
        about = "Write the current profile to an Excel file",
        after_help = "Example:\n  pipeline export --out leads.xlsx"
    )]
    Export {
        /// Where to write the workbook.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Where to write the workbook.
        path: Option<PathBuf>,
        /// Only one page: today or pipeline.
        #[arg(long)]
        only: Option<Scope>,
    },
    #[command(
        about = "Reverse the last change",
        after_help = "Example:\n  pipeline undo"
    )]
    Undo,
    #[command(
        about = "Check the installation, database, browser, port and treg",
        after_help = "Example:\n  pipeline doctor"
    )]
    Doctor,
    #[command(
        about = "Install the newest version",
        after_help = "Example:\n  pipeline update"
    )]
    Update,
    #[command(
        about = "Generate shell completion instructions",
        after_help = "Example:\n  pipeline completions bash"
    )]
    Completions {
        /// The shell to print completions for.
        shell: Shell,
    },
    #[command(
        about = "Remove the program, keeping data unless deleted",
        after_help = "Example:\n  pipeline uninstall"
    )]
    Uninstall {
        /// Also delete all saved profiles and contacts.
        #[arg(long)]
        delete_data: bool,
        /// Confirm deleting data without a terminal.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum ProfileCommand {
    #[command(
        about = "List all profiles",
        after_help = "Example:\n  pipeline profile list"
    )]
    List,
    #[command(
        about = "Show one profile",
        after_help = "Example:\n  pipeline profile show 1"
    )]
    Show { id: Option<i64> },
    #[command(
        about = "Create a profile",
        after_help = "Example:\n  pipeline profile create --name \"My agency\" --kind agency"
    )]
    Create(NewProfileArgs),
    #[command(
        about = "Replace a profile's details",
        after_help = "Example:\n  pipeline profile update 1 --name \"My agency\" --kind agency"
    )]
    Update {
        id: i64,
        #[command(flatten)]
        new: NewProfileArgs,
    },
    #[command(
        about = "Make a profile the current one",
        after_help = "Example:\n  pipeline profile switch 1"
    )]
    Switch { id: i64 },
}

#[derive(Args)]
pub struct NewProfileArgs {
    /// Read a JSON object from this path, or - for standard input.
    #[arg(long)]
    file: Option<String>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    kind: Option<ProfileKind>,
    #[arg(long = "sender-name")]
    sender_name: Option<String>,
    #[arg(long)]
    signature: Option<String>,
    #[arg(long = "postal-address")]
    postal_address: Option<String>,
    #[arg(long = "weekly-target")]
    weekly_target: Option<u32>,
    #[arg(long = "calendar-url")]
    calendar_url: Option<String>,
}

impl NewProfileArgs {
    fn into_new(self) -> Result<NewProfile> {
        if let Some(path) = self.file {
            return read_json(&path);
        }
        let name = required(self.name, "--name")?;
        let kind = self
            .kind
            .ok_or_else(|| usage("Choose a profile kind with --kind agency or --kind label."))?;
        Ok(NewProfile {
            name,
            kind,
            sender_name: self.sender_name.unwrap_or_default(),
            signature: self.signature.unwrap_or_default(),
            postal_address: self.postal_address.unwrap_or_default(),
            weekly_target: self.weekly_target,
            calendar_url: self.calendar_url,
        })
    }

    fn into_update(self, existing: &Profile) -> Result<NewProfile> {
        if let Some(path) = self.file {
            return read_json(&path);
        }
        Ok(NewProfile {
            name: self.name.unwrap_or_else(|| existing.name.clone()),
            kind: self.kind.unwrap_or(existing.kind),
            sender_name: self
                .sender_name
                .unwrap_or_else(|| existing.sender_name.clone()),
            signature: self.signature.unwrap_or_else(|| existing.signature.clone()),
            postal_address: self
                .postal_address
                .unwrap_or_else(|| existing.postal_address.clone()),
            weekly_target: self.weekly_target.or(Some(existing.weekly_target)),
            calendar_url: self.calendar_url.or_else(|| existing.calendar_url.clone()),
        })
    }
}

#[derive(Subcommand)]
pub enum BetCommand {
    #[command(
        about = "List campaigns and opportunities",
        after_help = "Example:\n  pipeline campaign list"
    )]
    List,
    #[command(
        about = "Show one campaign",
        after_help = "Example:\n  pipeline campaign show 1"
    )]
    Show {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
    },
    #[command(
        about = "Create a suggested campaign",
        after_help = "Example:\n  pipeline campaign create --title \"Orders\" --buyer \"Head of operations\" --country Ireland"
    )]
    Create(BetArgs),
    #[command(
        about = "Change a campaign's details",
        after_help = "Example:\n  pipeline campaign update 1 --buyer \"Head of finance\""
    )]
    Update {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
        #[command(flatten)]
        new: BetArgs,
    },
    #[command(
        about = "Start a campaign with an approved budget",
        after_help = "Example:\n  pipeline campaign start 1"
    )]
    Start {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
    },
    #[command(
        about = "Stop a running campaign",
        after_help = "Example:\n  pipeline campaign stop 1"
    )]
    Stop {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
    },
    #[command(
        about = "Set a campaign's state",
        after_help = "Example:\n  pipeline campaign state 1 running"
    )]
    State {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
        state: CampaignState,
    },
    #[command(
        about = "List a campaign's companies, and whether they fit",
        after_help = "Example:\n  pipeline campaign companies 1"
    )]
    Companies { campaign: String },
    #[command(
        about = "Record whether a company fits a campaign",
        after_help = "Example:\n  pipeline campaign check 1 12 no --reason \"Sells only to consumers\""
    )]
    Check {
        campaign: String,
        /// The company number, from: pipeline campaign companies.
        company: i64,
        #[arg(value_parser = ["yes", "no"])]
        fit: String,
        #[arg(long, conflicts_with = "reason_file")]
        reason: Option<String>,
        /// Read the reason from this path, or - for standard input.
        #[arg(long = "reason-file", value_name = "PATH")]
        reason_file: Option<String>,
    },
    #[command(
        about = "Save a dated fact about a company",
        after_help = "Example:\n  pipeline campaign fact 1 12 --file fact.json\n\nThe file:\n  {\"fact\":\"\",\"label\":\"News\",\"url\":\"https://\",\"dated_on\":\"2027-01-12\"}"
    )]
    Fact {
        campaign: String,
        /// The company number, from: pipeline campaign companies.
        company: i64,
        /// Read a JSON object from this path, or - for standard input.
        #[arg(long, value_name = "PATH")]
        file: String,
    },
    #[command(
        about = "Add an opportunity",
        after_help = "Example:\n  pipeline campaign opportunity --text \"New depot\" --url https://sample.example/news --date 2027-01-12"
    )]
    Opportunity {
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        url: String,
        #[arg(long)]
        date: String,
    },
}

#[derive(Subcommand)]
pub enum PlanCommand {
    #[command(
        about = "Show the plan, its steps and its money",
        after_help = "Example:\n  pipeline plan show"
    )]
    Show,
    #[command(
        about = "Suggest a plan for a person to approve",
        after_help = "Example:\n  pipeline plan create --campaign 1 --campaign 2 --budget 10"
    )]
    Create {
        #[arg(
            long = "campaign",
            alias = "bet",
            value_name = "CAMPAIGN",
            required = true
        )]
        campaigns: Vec<String>,
        /// The suggested budget in US dollars. Nothing is spent until a person approves.
        #[arg(long, value_name = "USD")]
        budget: String,
    },
    #[command(
        about = "Approve the plan, or change its budget",
        after_help = "Example:\n  pipeline plan approve 10"
    )]
    Approve { usd: String },
    #[command(
        about = "Wait until the plan is approved, stopped or replaced",
        after_help = "Example:\n  pipeline plan wait --wait 1500"
    )]
    Wait {
        /// Seconds to wait.
        #[arg(long, default_value_t = 1500)]
        wait: u64,
    },
    #[command(
        about = "Set how much of the budget one campaign gets in total",
        after_help = "Example:\n  pipeline plan allocate 1 4.00 --reason \"Six good leads so far\""
    )]
    Allocate {
        campaign: String,
        usd: String,
        #[arg(long)]
        reason: Option<String>,
        /// Read it from this path, or - for standard input.
        #[arg(long = "reason-file")]
        reason_file: Option<String>,
    },
    #[command(
        about = "Record how far a step is",
        after_help = "Example:\n  pipeline plan step 1 done --note \"24 found\""
    )]
    Step {
        number: u32,
        /// One of: doing, done, skipped.
        state: StepState,
        #[arg(long)]
        note: Option<String>,
        /// Read it from this path, or - for standard input.
        #[arg(long = "note-file")]
        note_file: Option<String>,
    },
    #[command(
        about = "Add a line to what happened",
        after_help = "Example:\n  pipeline plan note \"Most sites have no team page\" --campaign 1"
    )]
    Note {
        text: Option<String>,
        /// Read it from this path, or - for standard input.
        #[arg(long)]
        file: Option<String>,
        #[arg(long, alias = "bet")]
        campaign: Option<String>,
    },
    #[command(
        about = "Finish the plan with a summary",
        after_help = "Example:\n  pipeline plan finish --file summary.txt"
    )]
    Finish {
        #[arg(long)]
        summary: Option<String>,
        /// Read the summary from this path, or - for standard input.
        #[arg(long)]
        file: Option<String>,
    },
    #[command(
        about = "Stop the plan and its campaigns",
        after_help = "Example:\n  pipeline plan stop"
    )]
    Stop,
}

#[derive(Args, Default, Deserialize)]
#[serde(default)]
pub struct BetArgs {
    /// Read a JSON object from this path, or - for standard input.
    #[arg(long)]
    #[serde(skip)]
    file: Option<String>,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    segment: Option<String>,
    #[arg(long)]
    problem: Option<String>,
    #[arg(long)]
    buyer: Option<String>,
    #[arg(long)]
    offer: Option<String>,
    #[arg(long)]
    proof: Option<String>,
    #[arg(long = "country")]
    countries: Vec<String>,
    #[arg(long)]
    evidence: Option<String>,
}

impl BetArgs {
    fn into_new(self) -> Result<NewBet> {
        if let Some(path) = self.file {
            return read_json(&path);
        }
        Ok(NewBet {
            title: required(self.title, "--title")?,
            segment: self.segment.unwrap_or_default(),
            problem: self.problem.unwrap_or_default(),
            buyer: self.buyer.unwrap_or_default(),
            offer: self.offer.unwrap_or_default(),
            proof: self.proof.unwrap_or_default(),
            countries: self.countries,
            evidence: self.evidence.unwrap_or_default(),
        })
    }

    /// Whatever is not given keeps its value.
    fn into_update(self, old: Campaign) -> Result<NewBet> {
        let new = match self.file {
            Some(path) => read_json(&path)?,
            None => self,
        };
        Ok(NewBet {
            title: new.title.unwrap_or(old.title),
            segment: new.segment.unwrap_or(old.segment),
            problem: new.problem.unwrap_or(old.problem),
            buyer: new.buyer.unwrap_or(old.buyer),
            offer: new.offer.unwrap_or(old.offer),
            proof: new.proof.unwrap_or(old.proof),
            countries: if new.countries.is_empty() {
                old.countries
            } else {
                new.countries
            },
            evidence: new.evidence.unwrap_or(old.evidence),
        })
    }
}

#[derive(Subcommand)]
pub enum ContactCommand {
    #[command(
        about = "List or search contacts",
        after_help = "Example:\n  pipeline contact list --query director"
    )]
    List {
        #[arg(short, long, default_value = "")]
        query: String,
        #[arg(long, default_value = "all")]
        filter: ContactFilter,
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    #[command(
        about = "Search contacts",
        after_help = "Example:\n  pipeline contact search director"
    )]
    Search {
        #[arg(default_value = "")]
        query: String,
        #[arg(long, default_value = "all")]
        filter: ContactFilter,
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    #[command(
        about = "Show one contact and their history",
        after_help = "Example:\n  pipeline contact show 1"
    )]
    Show { person: i64 },
    #[command(
        about = "Add or update a contact",
        after_help = "Example:\n  pipeline contact add --file contact.json"
    )]
    Add(ContactArgs),
    #[command(
        about = "Update a known contact",
        after_help = "Example:\n  pipeline contact edit --file contact.json\n\nThe file, where empty details keep their value:\n  {\"name\":\"\",\"role\":\"\",\"city\":\"\",\"country\":\"\",\"company\":\"\",\"domain\":\"\",\"industry\":\"\",\"size\":\"\",\n   \"routes\":[{\"kind\":\"email\",\"value\":\"\",\"consent_source\":null,\"consent_on\":null}],\n   \"signals\":[{\"fact\":\"\",\"label\":\"News\",\"url\":\"https://\",\"dated_on\":\"2027-01-12\"}],\n   \"source_label\":\"\",\"source_url\":\"\",\"found_on\":\"2027-01-12\"}"
    )]
    Edit(ContactArgs),
    #[command(
        about = "Delete a contact and their history",
        after_help = "Example:\n  pipeline contact delete 1 --yes"
    )]
    Delete {
        person: i64,
        #[arg(long)]
        yes: bool,
    },
    #[command(
        about = "Record an opt-out",
        after_help = "Example:\n  pipeline contact optout 1"
    )]
    Optout { person: i64 },
    #[command(
        about = "Record a bounced address",
        after_help = "Example:\n  pipeline contact bounce 1 sam@sample.example"
    )]
    Bounce { person: i64, email: String },
    #[command(
        about = "Correct an opt-out with a reason",
        after_help = "Example:\n  pipeline contact correct-optout 1 \"Logged for the wrong person\""
    )]
    CorrectOptout { person: i64, reason: String },
    #[command(
        about = "Use a contact in a campaign",
        after_help = "Example:\n  pipeline contact use 1 1"
    )]
    Use {
        person: i64,
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
    },
}

#[derive(Args)]
pub struct ContactArgs {
    /// Read a JSON object from this path, or - for standard input.
    #[arg(long)]
    file: Option<String>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    role: Option<String>,
    #[arg(long)]
    city: Option<String>,
    #[arg(long)]
    country: Option<String>,
    #[arg(long)]
    company: Option<String>,
    #[arg(long)]
    domain: Option<String>,
    #[arg(long)]
    industry: Option<String>,
    #[arg(long)]
    size: Option<String>,
    #[arg(long = "email")]
    emails: Vec<String>,
    #[arg(long = "consent-source")]
    consent_source: Option<String>,
    #[arg(long = "consent-on")]
    consent_on: Option<String>,
    #[arg(long = "source-label")]
    source_label: Option<String>,
    #[arg(long = "source-url")]
    source_url: Option<String>,
    #[arg(long = "found-on")]
    found_on: Option<String>,
}

impl ContactArgs {
    fn into_new(self) -> Result<NewContact> {
        if let Some(path) = self.file {
            return read_json(&path);
        }
        let consent_on = match self.consent_on {
            Some(value) => Some(parse_date(&value)?),
            None => None,
        };
        let routes = self
            .emails
            .into_iter()
            .map(|value| NewRoute {
                kind: RouteKind::Email,
                value,
                checked: None,
                consent_source: self.consent_source.clone(),
                consent_on,
            })
            .collect();
        let found_on = match self.found_on {
            Some(value) => parse_date(&value)?,
            None => crate::today(),
        };
        Ok(NewContact {
            name: required(self.name, "--name")?,
            role: self.role.unwrap_or_default(),
            city: self.city.unwrap_or_default(),
            country: self.country.unwrap_or_default(),
            company: self.company.unwrap_or_default(),
            domain: self.domain,
            industry: self.industry.unwrap_or_default(),
            size: self.size.unwrap_or_default(),
            routes,
            signals: Vec::new(),
            source_label: self.source_label.unwrap_or_default(),
            source_url: self.source_url.unwrap_or_default(),
            found_on,
        })
    }
}

#[derive(Subcommand)]
pub enum LeadCommand {
    #[command(
        about = "List leads, with what is missing",
        after_help = "Example:\n  pipeline lead list --status not_ready"
    )]
    List {
        #[arg(long)]
        status: Option<Status>,
        #[arg(long = "campaign", alias = "bet", value_name = "CAMPAIGN")]
        bet: Option<String>,
    },
    #[command(
        about = "Show one lead, with what is missing",
        after_help = "Example:\n  pipeline lead show 1"
    )]
    Show { lead: i64 },
    #[command(
        about = "Move a lead to a status",
        after_help = "Example:\n  pipeline lead status 1 ready"
    )]
    Status {
        lead: i64,
        to: Status,
        /// The detail as JSON, such as {"type":"none"}.
        #[arg(long)]
        detail: Option<String>,
    },
    #[command(
        about = "Log a reply",
        after_help = "Example:\n  pipeline lead reply 1 interested --file reply.txt"
    )]
    Reply {
        lead: i64,
        kind: ReplyKind,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        until: Option<String>,
    },
    #[command(
        about = "Snooze a lead",
        after_help = "Example:\n  pipeline lead snooze 1 --until 2027-02-01"
    )]
    Snooze {
        lead: i64,
        #[arg(long)]
        until: Option<String>,
    },
    #[command(
        about = "Close a lead",
        after_help = "Example:\n  pipeline lead close 1 --reason \"Chose a competitor\""
    )]
    Close {
        lead: i64,
        #[arg(long)]
        reason: Option<String>,
        /// The deal amount in the currency, such as 1200.00.
        #[arg(long)]
        won: Option<String>,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long = "no-response")]
        no_response: bool,
    },
    #[command(
        about = "Hide a lead from Today until tomorrow",
        after_help = "Example:\n  pipeline lead skip 1"
    )]
    Skip { lead: i64 },
    #[command(
        about = "Set fit and its reason",
        after_help = "Example:\n  pipeline lead fit 1 yes --reason \"Opened a second site\""
    )]
    Fit {
        lead: i64,
        fit: Fit,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long)]
        guess: Option<String>,
        #[arg(long = "why-person")]
        why_person: Option<String>,
        /// Read "reason", "why_person" and "guess" as a JSON object from this path, or - for standard input.
        #[arg(long)]
        file: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum MessageCommand {
    #[command(
        about = "Save the draft for a lead",
        after_help = "Example:\n  pipeline message save 1 --file draft.txt"
    )]
    Save {
        lead: i64,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long = "subject-file")]
        subject_file: Option<String>,
        #[arg(long)]
        body: Option<String>,
        /// Read the message from this path, or - for standard input.
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        fact: Option<String>,
        #[arg(long = "fact-file")]
        fact_file: Option<String>,
    },
    #[command(
        about = "Show the saved draft for a lead",
        after_help = "Example:\n  pipeline message show 1"
    )]
    Show { lead: i64 },
    #[command(
        about = "Mark the draft as sent",
        alias = "mark-sent",
        after_help = "Example:\n  pipeline message sent 1"
    )]
    Sent { lead: i64 },
}

#[derive(Subcommand)]
pub enum ResearchCommand {
    #[command(
        about = "Estimate a recipe's cost",
        after_help = "Example:\n  pipeline research estimate find_people --campaign 1 --rows 5"
    )]
    Estimate {
        recipe: String,
        #[arg(long = "campaign", alias = "bet", value_name = "CAMPAIGN")]
        bet: String,
        /// The most companies or people to look up in one run.
        #[arg(long, default_value_t = 10)]
        rows: u32,
    },
    #[command(
        about = "Run a recipe within the budget",
        after_help = "Example:\n  pipeline research run find_people --campaign 1 --rows 5"
    )]
    Run {
        recipe: String,
        #[arg(long = "campaign", alias = "bet", value_name = "CAMPAIGN")]
        bet: String,
        /// The most companies or people to look up in one run.
        #[arg(long, default_value_t = 10)]
        rows: u32,
    },
}

#[derive(Subcommand)]
pub enum BudgetCommand {
    #[command(
        about = "Show budgets and spending",
        after_help = "Example:\n  pipeline budget show 1"
    )]
    Show {
        #[arg(value_name = "CAMPAIGN")]
        bet: Option<String>,
    },
    #[command(
        about = "Approve a budget for one campaign",
        after_help = "Example:\n  pipeline budget approve 1 3.00"
    )]
    Approve {
        #[arg(value_name = "CAMPAIGN")]
        bet: String,
        usd: String,
    },
}

#[derive(Subcommand)]
pub enum RequestCommand {
    #[command(
        about = "Finish a claimed request",
        after_help = "Example:\n  pipeline request finish 1 --file result.txt"
    )]
    Finish {
        id: i64,
        #[arg(long)]
        failed: bool,
        #[arg(long)]
        result: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    #[command(
        about = "Add a request",
        after_help = "Example:\n  pipeline request add write --person 1 --campaign 1 --text \"Write a short note.\""
    )]
    Add {
        action: RequestAction,
        #[arg(long)]
        person: Option<i64>,
        #[arg(long = "campaign", alias = "bet", value_name = "CAMPAIGN")]
        bet: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    #[command(
        about = "List requests",
        after_help = "Example:\n  pipeline request list"
    )]
    List,
}

pub struct Answer {
    pub output: Output,
    pub text: String,
}

impl Answer {
    fn new(data: impl Serialize, next: &[&str], text: impl Into<String>) -> Result<Answer> {
        Ok(Answer {
            output: Output::success(data, next)?,
            text: text.into(),
        })
    }
}

pub fn execute(cli: Cli) -> Result<Answer> {
    match cli.command {
        Some(command) => {
            // Only a sign for the dashboard, so a problem here does not stop the command.
            if !io::stdin().is_terminal()
                && is_plan_work(&command)
                && let Ok(mut s) = open_store()
            {
                let _ = service::plan_work(&mut s, jiff::Timestamp::now());
            }
            dispatch(command)
        }
        None => default_command(),
    }
}

/// The commands an agent uses while it carries out a plan.
fn is_plan_work(command: &Command) -> bool {
    match command {
        Command::Plan { command } => matches!(
            command,
            Some(
                PlanCommand::Allocate { .. } | PlanCommand::Step { .. } | PlanCommand::Note { .. }
            )
        ),
        Command::Bet { command } => matches!(
            command,
            Some(BetCommand::Check { .. } | BetCommand::Fact { .. })
        ),
        Command::Research { command } => matches!(command, ResearchCommand::Run { .. }),
        Command::Lead { command } => matches!(command, LeadCommand::Fit { .. }),
        Command::Message { command } => matches!(command, MessageCommand::Save { .. }),
        Command::Contact { command } => matches!(
            command,
            Some(ContactCommand::Add(_) | ContactCommand::Edit(_))
        ),
        _ => false,
    }
}

fn dispatch(command: Command) -> Result<Answer> {
    match command {
        Command::Open { demo } => cmd_open(demo),
        Command::Today => cmd_today(),
        Command::Status => cmd_status(),
        Command::Profile { command } => {
            cmd_profile(command.unwrap_or(ProfileCommand::Show { id: None }))
        }
        Command::Plan { command } => cmd_plan(command.unwrap_or(PlanCommand::Show)),
        Command::Bet { command } => cmd_bet(command.unwrap_or(BetCommand::List)),
        Command::Contact { command } => match command {
            Some(command) => cmd_contact(command),
            None => list_contacts(String::new(), ContactFilter::All, 1),
        },
        Command::Lead { command } => cmd_lead(command),
        Command::Message { command } => cmd_message(command),
        Command::Research { command } => cmd_research(command),
        Command::Budget { command } => {
            cmd_budget(command.unwrap_or(BudgetCommand::Show { bet: None }))
        }
        Command::Listen { wait } => cmd_listen(wait),
        Command::Request { command } => cmd_request(command),
        Command::Import { from, yes } => cmd_import(&from, yes),
        Command::Export { out, path, only } => cmd_export(out.or(path), only.unwrap_or(Scope::All)),
        Command::Undo => cmd_undo(),
        Command::Doctor => cmd_doctor(),
        Command::Update => cmd_update(),
        Command::Completions { shell } => cmd_completions(shell),
        Command::Uninstall { delete_data, yes } => cmd_uninstall(delete_data, yes),
    }
}

fn open_store() -> Result<Store> {
    let dir = store::home()?;
    Store::open(&dir.join("pipeline.db"))
}

fn current_profile_id(s: &Store) -> Result<i64> {
    store::profiles::current_profile(s.read())?
        .map(|profile| profile.id)
        .ok_or_else(|| {
            Error::new(
                Kind::Failure,
                "not_found",
                "No profile yet. Create one with: pipeline profile create --name NAME --kind agency",
            )
        })
}

fn resolve_campaign(s: &mut Store, bet: &str) -> Result<i64> {
    if let Ok(id) = bet.parse::<i64>() {
        return Ok(id);
    }
    let profile = current_profile_id(s)?;
    let view = service::bets(s, profile)?;
    view.bets
        .into_iter()
        .find(|item| item.title == bet)
        .map(|item| item.campaign_id)
        .ok_or_else(|| {
            Error::new(
                Kind::Failure,
                "not_found",
                format!("No campaign named \"{bet}\" was found."),
            )
        })
}

fn usage(message: impl Into<String>) -> Error {
    Error::new(Kind::Usage, "usage", message)
}

fn plural<T: Copy + PartialEq + From<u8>>(
    count: T,
    one: &'static str,
    many: &'static str,
) -> &'static str {
    if count == T::from(1u8) { one } else { many }
}

fn required(value: Option<String>, flag: &str) -> Result<String> {
    value.ok_or_else(|| usage(format!("Pass {flag} or --file PATH.")))
}

fn parse_date(value: &str) -> Result<Date> {
    value.parse().map_err(|_| {
        usage(format!(
            "\"{value}\" is not a date. Use YYYY-MM-DD, such as 2027-01-12."
        ))
    })
}

fn currency_decimals(currency: &str) -> usize {
    match currency.to_ascii_uppercase().as_str() {
        "JPY" | "KRW" | "VND" | "CLP" | "ISK" => 0,
        "KWD" | "BHD" | "OMR" | "JOD" | "TND" => 3,
        _ => 2,
    }
}

fn parse_money(input: &str, currency: &str) -> Result<i64> {
    let decimals = currency_decimals(currency);
    let bad = || {
        usage(format!(
            "Enter a positive amount in {currency}, such as 1200.00."
        ))
    };
    let (whole, fraction) = match input.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (input, None),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let fraction = match fraction {
        Some(part) => {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            if part.len() > decimals && part[decimals..].bytes().any(|b| b != b'0') {
                return Err(bad());
            }
            if part.len() > decimals {
                &part[..decimals]
            } else {
                part
            }
        }
        None => "",
    };
    let whole: i64 = whole.parse().map_err(|_| bad())?;
    let scale = 10i64.pow(decimals as u32);
    let mut minor = whole.checked_mul(scale).ok_or_else(bad)?;
    let mut scaled = 0i64;
    for byte in fraction.bytes() {
        scaled = scaled * 10 + i64::from(byte - b'0');
    }
    for _ in fraction.len()..decimals {
        scaled *= 10;
    }
    minor = minor.checked_add(scaled).ok_or_else(bad)?;
    if minor <= 0 {
        return Err(bad());
    }
    Ok(minor)
}

fn read_file(path: &str) -> Result<String> {
    if path == "-" {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        return Ok(text);
    }
    std::fs::read_to_string(path).map_err(|error| {
        Error::new(
            Kind::Failure,
            "storage",
            format!("Could not read {path}: {error}"),
        )
    })
}

fn read_json<T: DeserializeOwned>(path: &str) -> Result<T> {
    let text = read_file(path)?;
    serde_json::from_str(&text).map_err(|error| {
        usage(format!(
            "The file does not contain the expected JSON object: {error}"
        ))
    })
}

fn prompt(label: &str) -> Result<String> {
    print!("{}: ", clean(label));
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn confirm(question: &str) -> Result<bool> {
    if !io::stdin().is_terminal() {
        return Err(Error::new(
            Kind::NeedsPerson,
            "needs_person",
            format!(
                "A person must confirm: {question} Run in a terminal or pass the required option."
            ),
        ));
    }
    let answer = prompt(&format!("{question} [y/N]"))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn text_value(
    short: Option<String>,
    file: Option<String>,
    flag: &str,
    allow_prompt: bool,
) -> Result<String> {
    if short.is_some() && file.is_some() {
        return Err(usage(format!("Use either {flag} or --file, not both.")));
    }
    if let Some(value) = short {
        return Ok(value);
    }
    if let Some(path) = file {
        return read_file(&path);
    }
    if allow_prompt && io::stdin().is_terminal() {
        return prompt(flag.trim_start_matches("--"));
    }
    Err(Error::new(
        Kind::NeedsPerson,
        "needs_person",
        format!("A person must provide the text. Pass {flag} or --file PATH."),
    ))
}

fn optional_text(short: Option<String>, file: Option<String>) -> Result<Option<String>> {
    if short.is_some() && file.is_some() {
        return Err(usage("Use either the text option or --file, not both."));
    }
    if let Some(path) = file {
        return Ok(Some(read_file(&path)?));
    }
    Ok(short)
}

fn usd_text(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let value = micro.unsigned_abs();
    let whole = value / 1_000_000;
    let frac = value % 1_000_000;
    if frac == 0 {
        format!("{sign}${whole}")
    } else {
        let mut text = format!("{frac:06}");
        while text.ends_with('0') {
            text.pop();
        }
        format!("{sign}${whole}.{text}")
    }
}

fn table_width() -> usize {
    if io::stdout().is_terminal() {
        crossterm::terminal::size()
            .map(|(w, _)| usize::from(w))
            .unwrap_or(100)
    } else {
        100
    }
}

fn cmd_open(demo_mode: bool) -> Result<Answer> {
    if !demo_mode && let Some(address) = web::running()? {
        web::show(&address).map_err(|error| {
            Error::new(
                Kind::Failure,
                "storage",
                format!("The browser could not be opened: {error}"),
            )
        })?;
        return Answer::new(
            json!({"running": true}),
            &["pipeline today"],
            "The dashboard is already running. Opened it in the browser.",
        );
    }
    let token = web::auth::new_token()?;
    let (s, demo_dir) = if demo_mode {
        let dir = std::env::temp_dir().join(format!(
            "pipeline-demo-{}-{}",
            std::process::id(),
            &token[..token.len().min(8)]
        ));
        std::fs::create_dir_all(&dir)?;
        let mut s = Store::open(&dir.join("pipeline.db"))?;
        demo::load(&mut s, crate::today())?;
        (s, Some(dir))
    } else {
        (open_store()?, None)
    };
    let store = std::sync::Arc::new(std::sync::Mutex::new(s));
    let state = web::AppState::new(store, token, 4777);
    let runtime = tokio::runtime::Runtime::new().map_err(|error| {
        Error::new(
            Kind::Failure,
            "storage",
            format!("The server could not start: {error}"),
        )
    })?;
    let result = runtime.block_on(web::serve(state, None));
    if let Some(dir) = demo_dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    result?;
    Answer::new(json!({}), &["pipeline open"], "The dashboard has stopped.")
}

fn cmd_today() -> Result<Answer> {
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let today = crate::today();
    let view = service::today(&mut s, profile, today)?;
    let not_ready = service::lead_list(&mut s, profile, Some(Status::NotReady), None, today)?.len();
    let mut lines = Vec::new();
    for (title, leads) in [
        ("Replies", &view.replies),
        ("Follow-ups", &view.followups),
        ("First messages", &view.first_messages),
    ] {
        lines.push(format!("{title}: {}", leads.len()));
        if title == "First messages" && leads.len() > view.suggested_today as usize {
            lines.push(format!("Suggested today: {}", view.suggested_today));
        }
        if !leads.is_empty() {
            let rows: Vec<Vec<String>> = leads
                .iter()
                .map(|lead| {
                    vec![
                        lead.lead_id.to_string(),
                        lead.name.clone(),
                        lead.company.clone(),
                        lead.line.clone(),
                        lead.next_step.clone(),
                    ]
                })
                .collect();
            lines.push(table(
                &["ID", "Name", "Company", "Why now", "Next step"],
                &rows,
                table_width(),
            ));
        }
    }
    lines.push(format!(
        "Not ready: {not_ready} {}. See: pipeline lead list --status not_ready",
        plural(not_ready, "lead", "leads")
    ));
    Answer::new(
        view,
        &[
            "pipeline lead list --status not_ready",
            "pipeline message save ID --file PATH",
        ],
        lines.join("\n"),
    )
}

fn cmd_status() -> Result<Answer> {
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let view = service::state(&mut s, profile, crate::today())?;
    let text = format!(
        "Profile: {} ({})\nToday: {}\nSent this week: {} of {}\nReplies this week: {}\nMeetings this week: {}\nAgent: {}",
        view.profile.name,
        view.profile.id,
        view.today,
        view.week.sent,
        view.week.target,
        view.week.replies,
        view.week.meetings,
        view.agent.as_str()
    );
    Answer::new(view, &["pipeline today"], text)
}

fn cmd_profile(command: ProfileCommand) -> Result<Answer> {
    match command {
        ProfileCommand::List => {
            let mut s = open_store()?;
            let profiles = match store::profiles::current_profile(s.read())? {
                Some(profile) => service::state(&mut s, profile.id, crate::today())?.profiles,
                None => Vec::new(),
            };
            let rows: Vec<Vec<String>> = profiles
                .iter()
                .map(|profile| {
                    vec![
                        profile.id.to_string(),
                        profile.name.clone(),
                        profile.kind.as_str().to_string(),
                        if profile.is_current {
                            "yes".into()
                        } else {
                            String::new()
                        },
                    ]
                })
                .collect();
            let text = table(&["ID", "Name", "Kind", "Current"], &rows, table_width());
            Answer::new(profiles, &["pipeline profile show ID"], text)
        }
        ProfileCommand::Show { id } => {
            let mut s = open_store()?;
            let id = match id {
                Some(id) => id,
                None => current_profile_id(&s)?,
            };
            let state = service::state(&mut s, id, crate::today())?;
            let profile = state.profile.clone();
            let text = format!(
                "{} ({}) - {}\nSender: {}\nPostal address: {}",
                profile.name,
                profile.id,
                profile.kind.as_str(),
                profile.sender_name,
                profile.postal_address
            );
            Answer::new(profile, &["pipeline profile list"], text)
        }
        ProfileCommand::Create(args) => {
            let new = args.into_new()?;
            let mut s = open_store()?;
            let view = service::create_profile(&mut s, new)?;
            let text = format!("Created profile {} ({}).", view.name, view.id);
            Answer::new(view, &["pipeline status"], text)
        }
        ProfileCommand::Update { id, new } => {
            let mut s = open_store()?;
            let existing = store::profiles::profile(s.read(), id)?.ok_or_else(|| {
                Error::new(
                    Kind::Failure,
                    "not_found",
                    "The profile could not be found.",
                )
            })?;
            let new = new.into_update(&existing)?;
            let view = service::update_profile(&mut s, id, new)?;
            let text = format!("Updated {} ({}).", view.name, view.id);
            Answer::new(view, &["pipeline profile show ID"], text)
        }
        ProfileCommand::Switch { id } => {
            let mut s = open_store()?;
            let view = service::switch_profile(&mut s, id)?;
            let text = format!("Switched to {} ({}).", view.name, view.id);
            Answer::new(view, &["pipeline status"], text)
        }
    }
}

fn render_bets(view: &crate::model::BetsView) -> String {
    let rows: Vec<Vec<String>> = view
        .bets
        .iter()
        .map(|bet| {
            vec![
                bet.campaign_id.to_string(),
                bet.title.clone(),
                bet.state.as_str().to_string(),
                format!("{} / {}", bet.contacted, bet.replied),
                bet.budget
                    .as_ref()
                    .map(|budget| usd_text(budget.left_micro))
                    .unwrap_or_default(),
            ]
        })
        .collect();
    let mut text = table(
        &["ID", "Campaign", "State", "Contacted/Replied", "Left"],
        &rows,
        table_width(),
    );
    if !view.opportunities.is_empty() {
        text.push_str("\nOpportunities:");
        for item in &view.opportunities {
            text.push_str(&format!("\n  {} {} {}", item.dated_on, item.text, item.url));
        }
    }
    text
}

fn cmd_bet(command: BetCommand) -> Result<Answer> {
    match command {
        BetCommand::List => {
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let view = service::bets(&mut s, profile)?;
            let text = render_bets(&view);
            Answer::new(view, &["pipeline campaign show ID"], text)
        }
        BetCommand::Show { bet } => {
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let id = resolve_campaign(&mut s, &bet)?;
            let view = service::bets(&mut s, profile)?;
            let item = view
                .bets
                .into_iter()
                .find(|item| item.campaign_id == id)
                .ok_or_else(|| {
                    Error::new(
                        Kind::Failure,
                        "not_found",
                        "That campaign could not be found.",
                    )
                })?;
            let text = format!(
                "{} ({})\nState: {}\nBuyer: {}\nCountries: {}",
                item.title,
                item.campaign_id,
                item.state.as_str(),
                item.buyer,
                item.countries.join(", ")
            );
            Answer::new(item, &["pipeline campaign list"], text)
        }
        BetCommand::Create(args) => {
            let new = args.into_new()?;
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let view = service::create_bet(&mut s, profile, new)?;
            let text = format!(
                "Created suggested campaign {} ({}).",
                view.title, view.campaign_id
            );
            Answer::new(
                view,
                &["pipeline plan create --campaign ID --budget USD"],
                text,
            )
        }
        BetCommand::Update { bet, new } => {
            let mut s = open_store()?;
            let id = resolve_campaign(&mut s, &bet)?;
            let old = store::profiles::campaign(s.read(), id)?.ok_or_else(|| {
                Error::new(
                    Kind::Failure,
                    "not_found",
                    "That campaign could not be found.",
                )
            })?;
            let view = service::update_bet(&mut s, id, new.into_update(old)?)?;
            let text = format!("Updated {} ({}).", view.title, view.campaign_id);
            Answer::new(view, &["pipeline campaign show ID"], text)
        }
        BetCommand::Start { bet } => set_bet(&bet, CampaignState::Running),
        BetCommand::Stop { bet } => set_bet(&bet, CampaignState::Stopped),
        BetCommand::State { bet, state } => set_bet(&bet, state),
        BetCommand::Companies { campaign } => {
            let mut s = open_store()?;
            let id = resolve_campaign(&mut s, &campaign)?;
            let companies = service::campaign_companies(&mut s, id)?;
            let rows: Vec<Vec<String>> = companies
                .iter()
                .map(|company| {
                    vec![
                        company.company_id.to_string(),
                        company.name.clone(),
                        company.domain.clone().unwrap_or_default(),
                        company.country.clone(),
                        fit_text(company.fit).into(),
                        company.fit_reason.clone(),
                        company.people.to_string(),
                    ]
                })
                .collect();
            let headers = [
                "ID", "Company", "Website", "Country", "Fits", "Reason", "People",
            ];
            let text = table(&headers, &rows, table_width());
            Answer::new(companies, &["pipeline campaign check ID COMPANY yes"], text)
        }
        BetCommand::Check {
            campaign,
            company,
            fit,
            reason,
            reason_file,
        } => {
            let reason = match reason_file {
                Some(path) => read_file(&path)?,
                None => reason.unwrap_or_default(),
            };
            let mut s = open_store()?;
            let id = resolve_campaign(&mut s, &campaign)?;
            let view = service::set_company_fit(&mut s, id, company, fit == "yes", &reason)?;
            let text = format!("{} fits: {}.", view.name, fit_text(view.fit));
            Answer::new(view, &["pipeline campaign companies ID"], text)
        }
        BetCommand::Fact {
            campaign,
            company,
            file,
        } => {
            let new = read_json(&file)?;
            let mut s = open_store()?;
            let id = resolve_campaign(&mut s, &campaign)?;
            service::add_company_fact(&mut s, id, company, new)?;
            Answer::new(
                json!({}),
                &["pipeline campaign companies ID"],
                "Saved the fact.",
            )
        }
        BetCommand::Opportunity {
            text,
            file,
            url,
            date,
        } => {
            let text = text_value(text, file, "--text", true)?;
            let dated_on = parse_date(&date)?;
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            service::add_opportunity(&mut s, profile, &text, &url, dated_on)?;
            Answer::new(
                json!({}),
                &["pipeline campaign list"],
                "Saved the opportunity.",
            )
        }
    }
}

fn fit_text(fit: Option<bool>) -> &'static str {
    match fit {
        Some(true) => "yes",
        Some(false) => "no",
        None => "not checked",
    }
}

/// `budget` is what the person is about to approve, instead of the suggestion.
fn render_plan(plan: Option<&PlanView>, budget: Option<i64>) -> String {
    let Some(plan) = plan else {
        return "No plan yet. Tell Claude what you sell, to whom and where.".into();
    };
    let mut lines = vec![format!("Plan {}: {}", plan.plan_id, plan.state.as_str())];
    match plan.limit_micro {
        Some(limit) => lines.push(format!(
            "Budget: {}. Spent {}, reserved {}, left {}, not set aside {}.",
            usd(limit),
            usd(plan.charged_micro),
            usd(plan.reserved_micro),
            usd(plan.left_micro),
            usd(plan.unallocated_micro)
        )),
        None => lines.push(format!("Suggested budget: {}.", usd(plan.suggested_micro))),
    }
    if plan.state == PlanState::Draft {
        lines.push(
            match budget.unwrap_or(plan.suggested_micro) / plan.person_micro.max(1) {
                0 => "Our guess: probably not enough to find one person.".into(),
                count => format!(
                    "Our guess: enough to find about {count} {} to write to.",
                    plural(u32::try_from(count).unwrap_or(u32::MAX), "person", "people")
                ),
            },
        );
        lines.push("It waits for your approval. Nothing is spent before that.".into());
    }
    lines.push("\nSteps:".into());
    for step in &plan.steps {
        let mut line = format!(
            "  {}. {} ({})",
            step.number,
            step.title,
            step.state.as_str()
        );
        if !step.note.is_empty() {
            line.push_str(&format!(": {}", step.note));
        }
        lines.push(line);
    }
    let rows: Vec<Vec<String>> = plan
        .campaigns
        .iter()
        .map(|item| {
            vec![
                item.campaign_id.to_string(),
                item.title.clone(),
                format!("{} of {}", item.companies_fit, item.companies),
                item.people.to_string(),
                item.ready.to_string(),
                usd(item.allocated_micro),
                usd(item.charged_micro),
                usd(item.reserved_micro),
                usd(item.left_micro),
            ]
        })
        .collect();
    let headers = [
        "ID",
        "Campaign",
        "Fit",
        "People",
        "Ready",
        "Set aside",
        "Spent",
        "Reserved",
        "Left",
    ];
    lines.push(format!("\n{}", table(&headers, &rows, table_width())));
    if !plan.log.is_empty() {
        lines.push("\nWhat happened:".into());
    }
    for item in &plan.log {
        let who = item
            .campaign
            .as_ref()
            .map(|title| format!("{title}: "))
            .unwrap_or_default();
        lines.push(format!(
            "  {} {who}{}",
            item.at
                .to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M"),
            item.text
        ));
    }
    if !plan.summary.is_empty() {
        lines.push(format!("\nSummary: {}", plan.summary));
    }
    lines.join("\n")
}

fn plan_answer(view: PlanView, next: &[&str]) -> Result<Answer> {
    let text = render_plan(Some(&view), None);
    Answer::new(view, next, text)
}

fn cmd_plan(command: PlanCommand) -> Result<Answer> {
    let budget = match &command {
        PlanCommand::Approve { usd } => crate::rules::parse_usd(usd)?,
        _ => 0,
    };
    if matches!(command, PlanCommand::Approve { .. }) && !io::stdin().is_terminal() {
        return Err(Error::new(
            Kind::NeedsPerson,
            "needs_person",
            "Only a person can approve a plan. Ask them to use the dashboard, or to run this command in their own terminal.",
        ));
    }
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let current = service::plan(&mut s, profile)?;
    let next = &["pipeline plan show"];
    match command {
        PlanCommand::Show => {
            let text = render_plan(current.as_ref(), None);
            return Answer::new(current, &["pipeline campaign list"], text);
        }
        PlanCommand::Create { campaigns, budget } => {
            let campaigns = campaigns
                .iter()
                .map(|campaign| resolve_campaign(&mut s, campaign))
                .collect::<Result<_>>()?;
            let new = NewPlan {
                campaigns,
                suggested_usd: budget,
            };
            let view = service::create_plan(&mut s, profile, new)?;
            return plan_answer(view, &["pipeline plan wait"]);
        }
        _ => {}
    }
    let current = current.ok_or_else(|| {
        Error::new(
            Kind::Failure,
            "not_found",
            "No plan yet. Create one with: pipeline plan create --campaign ID --budget USD",
        )
    })?;
    let id = current.plan_id;
    match command {
        PlanCommand::Show | PlanCommand::Create { .. } => unreachable!("answered above"),
        PlanCommand::Approve { .. } => {
            println!("{}\n", clean(&render_plan(Some(&current), Some(budget))));
            if !confirm(&format!("Approve up to {} for this plan?", usd(budget)))? {
                return Err(Error::new(
                    Kind::NeedsPerson,
                    "needs_person",
                    "No approval was given.",
                ));
            }
            plan_answer(service::approve_plan(&mut s, id, budget, "terminal")?, next)
        }
        PlanCommand::Wait { wait } => {
            let deadline = Instant::now() + Duration::from_secs(wait);
            loop {
                service::listening(&mut s, jiff::Timestamp::now())?;
                if let Some(view) = service::plan(&mut s, profile)?
                    && (view.plan_id != id || view.state != PlanState::Draft)
                {
                    return plan_answer(view, next);
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Answer::new(
                        Option::<PlanView>::None,
                        &["pipeline plan wait"],
                        "The plan was not approved before the wait ended.",
                    );
                }
                std::thread::sleep(remaining.min(Duration::from_secs(2)));
            }
        }
        PlanCommand::Allocate {
            campaign,
            usd,
            reason,
            reason_file,
        } => {
            let reason = optional_text(reason, reason_file)?.unwrap_or_default();
            let campaign = resolve_campaign(&mut s, &campaign)?;
            let micro = crate::rules::parse_usd(&usd)?;
            plan_answer(service::allocate(&mut s, campaign, micro, &reason)?, next)
        }
        PlanCommand::Step {
            number,
            state,
            note,
            note_file,
        } => {
            let note = optional_text(note, note_file)?.unwrap_or_default();
            plan_answer(service::plan_step(&mut s, id, number, state, &note)?, next)
        }
        PlanCommand::Note {
            text,
            file,
            campaign,
        } => {
            let text = optional_text(text, file)?.unwrap_or_default();
            let campaign = campaign
                .map(|campaign| resolve_campaign(&mut s, &campaign))
                .transpose()?;
            plan_answer(service::plan_note(&mut s, id, campaign, &text)?, next)
        }
        PlanCommand::Finish { summary, file } => {
            let summary = text_value(summary, file, "--summary", true)?;
            plan_answer(
                service::finish_plan(&mut s, id, &summary)?,
                &["pipeline today"],
            )
        }
        PlanCommand::Stop => plan_answer(service::stop_plan(&mut s, id)?, next),
    }
}

fn set_bet(bet: &str, state: CampaignState) -> Result<Answer> {
    let mut s = open_store()?;
    let id = resolve_campaign(&mut s, bet)?;
    let view = service::set_bet_state(&mut s, id, state)?;
    let text = format!("{} is now {}.", view.title, view.state.as_str());
    Answer::new(view, &["pipeline campaign list"], text)
}

fn cmd_contact(command: ContactCommand) -> Result<Answer> {
    match command {
        ContactCommand::List {
            query,
            filter,
            page,
        }
        | ContactCommand::Search {
            query,
            filter,
            page,
        } => list_contacts(query, filter, page),
        ContactCommand::Show { person } => {
            let mut s = open_store()?;
            let view = service::contact(&mut s, person)?;
            let text = format!(
                "{} - {} at {}\nState: {}\nRoutes: {}",
                view.row.name,
                view.row.role,
                view.row.company,
                view.row.state.as_str(),
                view.routes.len()
            );
            Answer::new(view, &["pipeline contact list"], text)
        }
        ContactCommand::Add(args) | ContactCommand::Edit(args) => {
            let new = args.into_new()?;
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let view = service::add_contact(&mut s, profile, new)?;
            let text = format!("Saved {} (contact {}).", view.row.name, view.row.person_id);
            Answer::new(view, &["pipeline contact show ID"], text)
        }
        ContactCommand::Delete { person, yes } => {
            if !yes {
                let ok = confirm(&format!(
                    "Delete contact {person} and their history? Pass --yes when there is no terminal."
                ))?;
                if !ok {
                    return Err(Error::new(
                        Kind::NeedsPerson,
                        "needs_person",
                        "Nothing was deleted.",
                    ));
                }
            }
            let mut s = open_store()?;
            let report = service::delete_person_report(&mut s, person)?;
            let text = if report.removed.is_empty() {
                format!(
                    "Deleted the contact. No backup or export copies were found. {}",
                    report.note
                )
            } else {
                format!(
                    "Deleted the contact. Removed from the data folder: {}. {}",
                    report.removed.join(", "),
                    report.note
                )
            };
            Answer::new(report, &["pipeline contact list"], text)
        }
        ContactCommand::Optout { person } => {
            let mut s = open_store()?;
            service::opt_out(&mut s, person, crate::today())?;
            Answer::new(
                json!({}),
                &["pipeline contact list"],
                "Recorded the opt-out.",
            )
        }
        ContactCommand::Bounce { person, email } => {
            let mut s = open_store()?;
            service::mark_bounced(&mut s, person, &email, crate::today())?;
            Answer::new(
                json!({}),
                &["pipeline contact show ID"],
                "Recorded the bounced address.",
            )
        }
        ContactCommand::CorrectOptout { person, reason } => {
            if reason.trim().is_empty() {
                return Err(usage("Give the reason with the command."));
            }
            if !io::stdin().is_terminal() {
                return Err(Error::new(
                    Kind::NeedsPerson,
                    "needs_person",
                    "Only a person can correct an opt-out. Ask them to run this command in their own terminal.",
                ));
            }
            if !confirm(&format!("Correct the opt-out for contact {person}?"))? {
                return Err(Error::new(
                    Kind::NeedsPerson,
                    "needs_person",
                    "No correction was recorded.",
                ));
            }
            let mut s = open_store()?;
            service::correct_opt_out(&mut s, person, &reason, "terminal")?;
            Answer::new(
                json!({}),
                &["pipeline contact show ID"],
                "Corrected the opt-out.",
            )
        }
        ContactCommand::Use { person, bet } => {
            let mut s = open_store()?;
            let campaign = resolve_campaign(&mut s, &bet)?;
            let view = service::use_in_bet(&mut s, person, campaign, crate::today())?;
            let text = format!(
                "{} is {} in this campaign.",
                view.name,
                view.status.as_str()
            );
            Answer::new(view, &["pipeline lead status ID ready"], text)
        }
    }
}

fn list_contacts(query: String, filter: ContactFilter, page: u32) -> Result<Answer> {
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let view = service::contacts(&mut s, profile, &query, filter, page)?;
    let rows: Vec<Vec<String>> = view
        .people
        .iter()
        .map(|person| {
            vec![
                person.person_id.to_string(),
                person.name.clone(),
                person.role.clone(),
                person.company.clone(),
                person.country.clone(),
            ]
        })
        .collect();
    let text = format!(
        "Page {} of {} ({} matching, {} total)\n{}",
        view.page,
        view.pages,
        view.matching,
        view.total,
        table(
            &["ID", "Name", "Role", "Company", "Country"],
            &rows,
            table_width()
        )
    );
    Answer::new(view, &["pipeline contact show ID"], text)
}

fn cmd_lead(command: LeadCommand) -> Result<Answer> {
    let mut s = open_store()?;
    let today = crate::today();
    match command {
        LeadCommand::List { status, bet } => {
            let profile = current_profile_id(&s)?;
            let campaign = match bet {
                Some(bet) => Some(resolve_campaign(&mut s, &bet)?),
                None => None,
            };
            let views = service::lead_list(&mut s, profile, status, campaign, today)?;
            let rows: Vec<Vec<String>> = views
                .iter()
                .map(|view| {
                    vec![
                        view.lead_id.to_string(),
                        view.name.clone(),
                        view.company.clone(),
                        view.status.as_str().to_string(),
                        view.missing.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            let text = table(
                &["ID", "Name", "Company", "Status", "Missing"],
                &rows,
                table_width(),
            );
            Answer::new(views, &["pipeline lead show ID"], text)
        }
        LeadCommand::Show { lead } => {
            let view = service::lead(&mut s, lead, today)?;
            let text = format!(
                "ID: {}\nName: {}\nCompany: {}\nStatus: {}\n{}",
                view.lead_id,
                view.name,
                view.company,
                view.status.as_str(),
                view.missing
                    .clone()
                    .unwrap_or_else(|| "Nothing is missing.".into())
            );
            Answer::new(view, &["pipeline lead list"], text)
        }
        LeadCommand::Status { lead, to, detail } => {
            let detail = match detail {
                Some(text) => serde_json::from_str::<Detail>(&text)
                    .map_err(|error| usage(format!("The detail is not valid JSON: {error}")))?,
                None => Detail::None,
            };
            let view = service::change_status(&mut s, lead, to, detail, today)?;
            lead_answer(view, "Changed the lead's status.")
        }
        LeadCommand::Reply {
            lead,
            kind,
            text,
            file,
            until,
        } => {
            let text = optional_text(text, file)?.unwrap_or_default();
            let until = match until {
                Some(value) => Some(parse_date(&value)?),
                None => None,
            };
            let view = service::change_status(
                &mut s,
                lead,
                Status::Replied,
                Detail::Reply { kind, text, until },
                today,
            )?;
            lead_answer(view, "Logged the reply.")
        }
        LeadCommand::Snooze { lead, until } => {
            let until = match until {
                Some(value) => Some(parse_date(&value)?),
                None => None,
            };
            let view = service::change_status(
                &mut s,
                lead,
                Status::Snoozed,
                Detail::Snooze { until },
                today,
            )?;
            lead_answer(view, "Snoozed the lead.")
        }
        LeadCommand::Close {
            lead,
            reason,
            won,
            currency,
            no_response,
        } => {
            let detail = if no_response {
                Detail::NoResponse
            } else if let Some(amount) = won {
                let currency =
                    currency.ok_or_else(|| usage("Pass --currency with --won, such as USD."))?;
                let minor = parse_money(&amount, &currency)?;
                Detail::Won { minor, currency }
            } else if let Some(reason) = reason {
                Detail::Lost { reason }
            } else {
                return Err(usage(
                    "Pass --reason, --won and --currency, or --no-response to close a lead.",
                ));
            };
            let view = service::change_status(&mut s, lead, Status::Closed, detail, today)?;
            lead_answer(view, "Closed the lead.")
        }
        LeadCommand::Skip { lead } => {
            let view = service::skip(&mut s, lead, today)?;
            lead_answer(view, "Skipped the lead until tomorrow.")
        }
        LeadCommand::Fit {
            lead,
            fit,
            reason,
            guess,
            why_person,
            file,
        } => {
            let from_file = match file {
                Some(path) => read_json::<FitText>(&path)?,
                None => FitText::default(),
            };
            let view = service::set_fit(
                &mut s,
                lead,
                fit,
                &reason.unwrap_or(from_file.reason),
                &guess.unwrap_or(from_file.guess),
                &why_person.unwrap_or(from_file.why_person),
            )?;
            lead_answer(view, "Updated the fit.")
        }
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FitText {
    reason: String,
    guess: String,
    why_person: String,
}

fn lead_answer(view: crate::model::LeadView, message: &str) -> Result<Answer> {
    let text = format!(
        "{message}\n{} at {} is {} (lead {}).",
        view.name,
        view.company,
        view.status.as_str(),
        view.lead_id
    );
    Answer::new(view, &["pipeline today"], text)
}

fn cmd_message(command: MessageCommand) -> Result<Answer> {
    match command {
        MessageCommand::Save {
            lead,
            subject,
            subject_file,
            body,
            file,
            fact,
            fact_file,
        } => {
            let body = text_value(body, file, "--body", true)?;
            let fact_text = match (fact, fact_file) {
                (Some(_), Some(_)) => {
                    return Err(usage("Use either --fact or --fact-file, not both."));
                }
                (Some(value), None) => value,
                (None, Some(path)) => read_file(&path)?,
                (None, None) => String::new(),
            };
            let mut s = open_store()?;
            let subject = optional_text(subject, subject_file)?;
            let view =
                service::save_message_with(&mut s, lead, subject.as_deref(), &body, &fact_text)?;
            lead_answer(view, "Saved the draft.")
        }
        MessageCommand::Show { lead } => {
            let mut s = open_store()?;
            let view = service::lead(&mut s, lead, crate::today())?;
            let message: MessageView = view.message.clone().ok_or_else(|| {
                Error::new(Kind::Failure, "not_found", "This lead has no saved draft.")
            })?;
            let mut lines = vec![
                message.body.clone(),
                format!("Address: {}", view.email.clone().unwrap_or_default()),
                "Footer:".to_string(),
            ];
            lines.extend(message.footer.clone());
            lines.push("Checks:".to_string());
            lines.extend(view.checks.clone());
            if !view.rule_note.is_empty() {
                lines.push(format!("About this rule: {}", view.rule_note));
            }
            Answer::new(message, &["pipeline message sent ID"], lines.join("\n"))
        }
        MessageCommand::Sent { lead } => {
            let mut s = open_store()?;
            let view = service::mark_sent(&mut s, lead, crate::today())?;
            lead_answer(view, "Marked the message as sent.")
        }
    }
}

fn find_treg() -> Result<treg::TregCommand> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    treg::TregCommand::find(OsStr::new(&path))
}

fn cmd_research(command: ResearchCommand) -> Result<Answer> {
    match command {
        ResearchCommand::Estimate { recipe, bet, rows } => {
            let mut s = open_store()?;
            let campaign_id = resolve_campaign(&mut s, &bet)?;
            let campaign = store::profiles::campaign(s.read(), campaign_id)?.ok_or_else(|| {
                Error::new(
                    Kind::Failure,
                    "not_found",
                    "That campaign could not be found.",
                )
            })?;
            let client = find_treg()?;
            let estimate = recipes::estimate(&client, &recipe, &campaign, rows)?;
            let text = format!(
                "Likely cost: {}, maximum cost: {} across {} {}.",
                usd_text(estimate.likely_micro),
                usd_text(estimate.max_micro),
                estimate.calls,
                plural(estimate.calls, "call", "calls")
            );
            Answer::new(
                estimate,
                &["pipeline plan create --campaign ID --budget USD"],
                text,
            )
        }
        ResearchCommand::Run { recipe, bet, rows } => {
            let mut s = open_store()?;
            let campaign_id = resolve_campaign(&mut s, &bet)?;
            let client = find_treg()?;
            let report = recipes::run(&mut s, &client, &recipe, campaign_id, rows, crate::today())?;
            let text = format!(
                "Saved {}, empty {}, skipped {}, held {}, unmapped {}. Charged {}.",
                report.saved,
                report.empty,
                report.skipped,
                report.held,
                report.unmapped,
                usd_text(report.charged_micro)
            );
            Answer::new(report, &["pipeline today"], text)
        }
    }
}

fn cmd_budget(command: BudgetCommand) -> Result<Answer> {
    match command {
        BudgetCommand::Show { bet } => {
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let view = service::bets(&mut s, profile)?;
            if let Some(bet) = bet {
                let id = resolve_campaign(&mut s, &bet)?;
                let item = view
                    .bets
                    .into_iter()
                    .find(|item| item.campaign_id == id)
                    .ok_or_else(|| {
                        Error::new(
                            Kind::Failure,
                            "not_found",
                            "That campaign could not be found.",
                        )
                    })?;
                let budget: BudgetView = item.budget.ok_or_else(|| {
                    Error::new(
                        Kind::Failure,
                        "budget_missing",
                        "No budget has been approved for that campaign yet.",
                    )
                })?;
                let text = if budget.plan_ended {
                    format!(
                        "The plan has ended. Charged {}, reserved {}.",
                        usd_text(budget.charged_micro),
                        usd_text(budget.reserved_micro)
                    )
                } else {
                    format!(
                        "Approved {}, charged {}, reserved {}, left {}.",
                        usd_text(budget.approved_micro),
                        usd_text(budget.charged_micro),
                        usd_text(budget.reserved_micro),
                        usd_text(budget.left_micro)
                    )
                };
                Answer::new(
                    budget,
                    &["pipeline research estimate RECIPE --campaign ID"],
                    text,
                )
            } else {
                let text = render_bets(&view);
                Answer::new(
                    view,
                    &["pipeline plan create --campaign ID --budget USD"],
                    text,
                )
            }
        }
        BudgetCommand::Approve { bet, usd } => {
            let micro = crate::rules::parse_usd(&usd)?;
            if !io::stdin().is_terminal() {
                return Err(Error::new(
                    Kind::NeedsPerson,
                    "needs_person",
                    "Only a person can approve a budget. Ask them to use the dashboard, or to run this command in their own terminal.",
                ));
            }
            if !confirm(&format!("Approve a budget of up to ${usd} for {bet}?"))? {
                return Err(Error::new(
                    Kind::NeedsPerson,
                    "needs_person",
                    "No approval was given.",
                ));
            }
            let mut s = open_store()?;
            let campaign = resolve_campaign(&mut s, &bet)?;
            let view = service::approve_budget(&mut s, campaign, micro, "terminal")?;
            let text = format!(
                "Approved {} for campaign {}.",
                usd_text(view.approved_micro),
                view.campaign_id
            );
            Answer::new(view, &["pipeline campaign start ID"], text)
        }
    }
}

fn cmd_listen(wait: u64) -> Result<Answer> {
    let mut s = open_store()?;
    let deadline = Instant::now() + Duration::from_secs(wait);
    loop {
        let now = jiff::Timestamp::now();
        if let Some(view) = service::request_claim(&mut s, now)? {
            let person = view
                .person
                .clone()
                .or_else(|| view.person_id.map(|id| id.to_string()))
                .unwrap_or_else(|| "none".into());
            let bet = view
                .bet
                .clone()
                .or_else(|| view.campaign_id.map(|id| id.to_string()))
                .unwrap_or_else(|| "none".into());
            let text = format!(
                "Request {}: {} (person {}, campaign {}): {}",
                view.id,
                view.action.as_str(),
                person,
                bet,
                view.text
            );
            return Answer::new(view, &["pipeline request finish ID --result TEXT"], text);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Answer::new(
                Option::<RequestView>::None,
                &["pipeline listen"],
                "No request arrived before the wait ended.",
            );
        }
        std::thread::sleep(remaining.min(Duration::from_secs(2)));
    }
}

fn cmd_request(command: RequestCommand) -> Result<Answer> {
    match command {
        RequestCommand::Finish {
            id,
            failed,
            result,
            file,
        } => {
            let result = text_value(result, file, "--result", true)?;
            let mut s = open_store()?;
            service::request_finish(&mut s, id, !failed, &result)?;
            Answer::new(json!({}), &["pipeline listen"], "Finished the request.")
        }
        RequestCommand::Add {
            action,
            person,
            bet,
            text,
            file,
        } => {
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let campaign_id = match bet {
                Some(bet) => Some(resolve_campaign(&mut s, &bet)?),
                None => None,
            };
            let text = optional_text(text, file)?.unwrap_or_default();
            let new = NewRequest {
                action,
                person_id: person,
                campaign_id,
                text,
            };
            let id = service::request_add(&mut s, profile, new)?;
            Answer::new(
                json!({"id": id}),
                &["pipeline listen"],
                format!("Saved request {id}."),
            )
        }
        RequestCommand::List => {
            let mut s = open_store()?;
            let profile = current_profile_id(&s)?;
            let state = service::state(&mut s, profile, crate::today())?;
            let requests = state.requests.clone();
            let rows: Vec<Vec<String>> = requests
                .iter()
                .map(|request| {
                    vec![
                        request.id.to_string(),
                        request.action.as_str().to_string(),
                        request.state.as_str().to_string(),
                        request.person.clone().unwrap_or_default(),
                        request.text.clone(),
                    ]
                })
                .collect();
            let text = table(
                &["ID", "Action", "State", "Person", "Text"],
                &rows,
                table_width(),
            );
            Answer::new(requests, &["pipeline listen"], text)
        }
    }
}

fn cmd_import(from: &Path, yes: bool) -> Result<Answer> {
    let plan = import::plan(from)?;
    let summary = format!(
        "{} {}, {} {}, {} {}, {} {}, {} {}, {} {} and {} {}; {} unresolved, {} {} skipped, {} {}.",
        plan.counts.profiles,
        plural(plan.counts.profiles, "profile", "profiles"),
        plan.counts.bets,
        plural(plan.counts.bets, "campaign", "campaigns"),
        plan.counts.companies,
        plural(plan.counts.companies, "company", "companies"),
        plan.counts.people,
        plural(plan.counts.people, "person", "people"),
        plan.counts.messages,
        plural(plan.counts.messages, "message", "messages"),
        plan.counts.lookups,
        plural(plan.counts.lookups, "lookup", "lookups"),
        plan.counts.blocked,
        plural(plan.counts.blocked, "blocked entry", "blocked entries"),
        plan.unresolved.len(),
        plan.music.len(),
        plural(plan.music.len(), "music campaign", "music campaigns"),
        plan.notes.len(),
        plural(plan.notes.len(), "note", "notes")
    );
    if !yes {
        let ok = confirm(&format!(
            "Import from {} ({summary})? Pass --yes when there is no terminal.",
            from.display()
        ))?;
        if !ok {
            return Err(Error::new(
                Kind::NeedsPerson,
                "needs_person",
                "Nothing was imported.",
            ));
        }
    }
    let mut s = open_store()?;
    let report = import::apply(&mut s, &plan)?;
    let mut text = format!("Imported {summary}");
    let mut unresolved = plan.unresolved.clone();
    for line in &report.unresolved {
        if !unresolved.contains(line) {
            unresolved.push(line.clone());
        }
    }
    if !unresolved.is_empty() {
        text.push_str("\nUnresolved matches:");
        for line in &unresolved {
            text.push_str("\n  ");
            text.push_str(line);
        }
    }
    if !plan.notes.is_empty() {
        text.push_str("\nNotes:");
        for line in &plan.notes {
            text.push_str("\n  ");
            text.push_str(line);
        }
    }
    Answer::new(report, &["pipeline contact list"], text)
}

fn write_new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)
}

fn cmd_export(target: Option<PathBuf>, scope: Scope) -> Result<Answer> {
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let bytes = export::workbook(&mut s, profile, scope)?;
    let path = match target {
        Some(path) => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            if let Err(error) = write_new_file(&path, &bytes) {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    return Err(usage(format!(
                        "The file {} already exists. Choose another name.",
                        path.display()
                    )));
                }
                return Err(error.into());
            }
            path
        }
        None => {
            let home = store::home()?;
            std::fs::create_dir_all(&home)?;
            let part = match scope {
                Scope::All => String::new(),
                _ => format!("{}-", scope.as_str()),
            };
            let base = format!("pipeline-export-{part}{profile}-{}", crate::today());
            let mut number = 1u32;
            loop {
                let name = if number == 1 {
                    format!("{base}.xlsx")
                } else {
                    format!("{base}-{number}.xlsx")
                };
                let path = home.join(name);
                match write_new_file(&path, &bytes) {
                    Ok(()) => break path,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        number = number.saturating_add(1);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
    };
    let shown = path.to_string_lossy().to_string();
    let text = format!("Wrote {shown}.");
    Answer::new(json!({"path": shown}), &["pipeline open"], text)
}

fn cmd_undo() -> Result<Answer> {
    let mut s = open_store()?;
    let profile = current_profile_id(&s)?;
    let undone = service::undo(&mut s, profile)?;
    let text = format!("Undid: {undone}");
    Answer::new(undone, &["pipeline status"], text)
}

#[derive(Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
    fix: String,
}

fn find_command(name: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(name);
        candidate.is_file()
    })
}

fn cmd_doctor() -> Result<Answer> {
    let mut checks = Vec::new();
    checks.push(Check {
        name: "version",
        ok: true,
        detail: format!("Sales Pipeline {}.", env!("CARGO_PKG_VERSION")),
        fix: String::new(),
    });

    let home = store::home()?;
    let database = home.join("pipeline.db");
    match Store::open(&database) {
        Ok(_) => checks.push(Check {
            name: "database",
            ok: true,
            detail: format!("The database at {} can be used.", database.display()),
            fix: String::new(),
        }),
        Err(error) => {
            let fix = if error.code == "newer_database" {
                "Run pipeline update to install a newer version.".to_string()
            } else {
                "Check that the data folder can be written, then run pipeline doctor again."
                    .to_string()
            };
            checks.push(Check {
                name: "database",
                ok: false,
                detail: error.message,
                fix,
            });
        }
    }

    let browser_ok = if std::env::var_os("BROWSER").is_some() {
        true
    } else if cfg!(target_os = "windows") {
        find_command("cmd.exe") || find_command("cmd")
    } else if cfg!(target_os = "macos") {
        find_command("open")
    } else {
        find_command("xdg-open")
    };
    checks.push(Check {
        name: "browser",
        ok: browser_ok,
        detail: if browser_ok {
            "A browser command is available.".into()
        } else {
            "No browser command was found.".into()
        },
        fix: if browser_ok {
            String::new()
        } else {
            "Install a web browser or set the BROWSER environment variable.".into()
        },
    });

    match std::net::TcpListener::bind(("127.0.0.1", 4777)) {
        Ok(_) => checks.push(Check {
            name: "port",
            ok: true,
            detail: "Port 4777 is free.".into(),
            fix: String::new(),
        }),
        Err(error) => checks.push(Check {
            name: "port",
            ok: false,
            detail: format!("Port 4777 is in use: {error}"),
            fix:
                "Close the program using port 4777, or let pipeline open choose the next free port."
                    .into(),
        }),
    }

    let treg = find_treg().and_then(|client| client.check());
    match treg {
        Ok(version) => checks.push(Check {
            name: "treg",
            ok: true,
            detail: format!("{version} is available."),
            fix: String::new(),
        }),
        Err(error) => {
            let fix = if error.code == "treg_missing" {
                "Install the Treg CLI from https://treg.to/llms.txt and try again."
            } else {
                "Run treg login and check the active team, then try again."
            };
            checks.push(Check {
                name: "treg",
                ok: false,
                detail: error.message,
                fix: fix.into(),
            });
        }
    }

    let rows: Vec<Vec<String>> = checks
        .iter()
        .map(|check| {
            vec![
                check.name.to_string(),
                if check.ok { "OK".into() } else { "Fix".into() },
                check.detail.clone(),
                check.fix.clone(),
            ]
        })
        .collect();
    let text = table(&["Check", "Result", "Details", "Fix"], &rows, table_width());
    Answer::new(json!({"checks": checks}), &["pipeline doctor"], text)
}

fn cmd_completions(shell: Shell) -> Result<Answer> {
    let mut command = Cli::command();
    let mut buffer = Vec::new();
    generate(shell, &mut command, "pipeline", &mut buffer);
    let script = String::from_utf8(buffer).map_err(|error| {
        Error::new(
            Kind::Failure,
            "storage",
            format!("The completion script could not be read: {error}"),
        )
    })?;
    let text = script.trim_end_matches(['\r', '\n']).to_string();
    Answer::new(
        json!({"shell": shell.to_string(), "script": script}),
        &["pipeline --help"],
        text,
    )
}

#[cfg(not(windows))]
fn run_installer() -> Result<String> {
    let script = include_str!("../../install/install.sh");
    let output = Process::new("bash")
        .arg("-c")
        .arg(script)
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::new(
                    Kind::Failure,
                    "storage",
                    "The installer needs bash, but bash was not found. Install bash and try again.",
                )
            } else {
                Error::from(error)
            }
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(Error::new(
            Kind::Failure,
            "storage",
            format!("The installer could not finish. {detail}"),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(windows)]
fn run_installer() -> Result<String> {
    let script = include_str!("../../install/install.ps1");
    let path = std::env::temp_dir().join(format!("pipeline-install-{}.ps1", std::process::id()));
    std::fs::write(&path, script)?;
    let output = Process::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    let output = output?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(Error::new(
            Kind::Failure,
            "storage",
            format!("The installer could not finish. {detail}"),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn cmd_update() -> Result<Answer> {
    let message = run_installer()?;
    let text = if message.is_empty() {
        "Updated Sales Pipeline.".to_string()
    } else {
        message
    };
    Answer::new(json!({"updated": true}), &["pipeline doctor"], text)
}

#[cfg(not(windows))]
fn installed_program() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home)
            .join(".local")
            .join("bin")
            .join("pipeline"),
        None => PathBuf::from("pipeline"),
    }
}

#[cfg(windows)]
fn installed_program() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(dir) => PathBuf::from(dir)
            .join("Programs")
            .join("sales-pipeline")
            .join("pipeline.exe"),
        None => PathBuf::from("pipeline.exe"),
    }
}

fn remove_program(path: &Path) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        let old = path.with_extension(format!("old-{}", std::process::id()));
        if std::fs::rename(path, &old).is_ok() {
            let _ = std::fs::remove_file(old);
            return Ok(true);
        }
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

fn is_program_data_file(name: &str) -> bool {
    matches!(
        name,
        "pipeline.db" | "pipeline.db-wal" | "pipeline.db-shm" | "server.json"
    ) || name.starts_with("pipeline.db.backup-")
        || (name.starts_with("pipeline-export-") && name.ends_with(".xlsx"))
}

fn cmd_uninstall(delete_data: bool, yes: bool) -> Result<Answer> {
    if delete_data && !yes {
        let home = store::home()?;
        let ok = confirm(&format!(
            "Delete all Sales Pipeline data in {}? Pass --yes when there is no terminal.",
            home.display()
        ))?;
        if !ok {
            return Err(Error::new(
                Kind::NeedsPerson,
                "needs_person",
                "Nothing was removed.",
            ));
        }
    }
    let program = installed_program();
    let removed = remove_program(&program)?;
    let mut data_removed = false;
    if delete_data {
        let home = store::home()?;
        if home.is_dir() {
            let mut removed_file = false;
            for entry in std::fs::read_dir(&home)? {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if is_program_data_file(name) {
                    std::fs::remove_file(entry.path())?;
                    removed_file = true;
                }
            }
            if std::fs::read_dir(&home)?.next().is_none() {
                std::fs::remove_dir(&home)?;
                removed_file = true;
            }
            data_removed = removed_file;
        }
    }
    let text = if removed {
        format!("Removed {}.", program.display())
    } else {
        "The program was not found in its installed location.".to_string()
    };
    let text = if data_removed {
        format!("{text} Deleted the saved data.")
    } else if delete_data {
        format!("{text} There was no saved data to delete.")
    } else {
        format!("{text} Saved data was kept.")
    };
    Answer::new(
        json!({"removed": removed, "data_removed": data_removed}),
        &["pipeline doctor"],
        text,
    )
}

fn default_command() -> Result<Answer> {
    if !io::stdin().is_terminal() {
        return cmd_status();
    }
    let mut s = open_store()?;
    if store::profiles::profiles(s.read())?.is_empty() {
        setup_profile(&mut s)?;
        if let Some(folder) = legacy_data_folder() {
            let accepted = confirm(&format!(
                "Version 1.x data was found in {}. Import it now?",
                folder.display()
            ))?;
            if accepted {
                match cmd_import(&folder, true) {
                    Ok(answer) => answer.output.print(false, &answer.text),
                    Err(error) => println!("The import failed: {}", clean(&error.message)),
                }
            }
        }
        report_treg();
        if confirm("Open the dashboard with invented demo data?")? {
            match cmd_open(true) {
                Ok(answer) => answer.output.print(false, &answer.text),
                Err(error) => {
                    println!(
                        "The demo dashboard could not start: {}",
                        clean(&error.message)
                    )
                }
            }
        }
        menu::pause()?;
    }
    menu_loop(&mut s)
}

fn legacy_data_folder() -> Option<PathBuf> {
    let folder = match std::env::var_os("SALES_HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("SALES_PIPELINE_HOME").filter(|value| !value.is_empty()))
    {
        Some(dir) => PathBuf::from(dir),
        None => {
            let home = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .or_else(|| {
                    directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
                })?;
            home.join(".sales-pipeline")
        }
    };
    if looks_like_legacy_data(&folder) {
        Some(folder)
    } else {
        None
    }
}

fn looks_like_legacy_data(folder: &Path) -> bool {
    if folder.join("registry.db").is_file() {
        return true;
    }
    let Ok(profiles) = std::fs::read_dir(folder) else {
        return false;
    };
    for profile in profiles.flatten() {
        let profile_path = profile.path();
        if !profile_path.is_dir() {
            continue;
        }
        let Ok(campaigns) = std::fs::read_dir(&profile_path) else {
            continue;
        };
        for campaign in campaigns.flatten() {
            if campaign.path().join("config.json").is_file() {
                return true;
            }
        }
    }
    false
}

fn setup_profile(s: &mut Store) -> Result<i64> {
    println!("Welcome to Sales Pipeline 2.0. Let's create your profile.");
    let name = prompt("Profile name (for example, My agency)")?;
    let name = if name.is_empty() {
        "My agency".to_string()
    } else {
        name
    };
    let kind_text = prompt("Profile kind (agency or label)")?;
    let kind = if kind_text.trim().is_empty() {
        ProfileKind::Agency
    } else {
        kind_text.parse()?
    };
    let sender = prompt("Your sender name")?;
    let address = prompt("Your postal address")?;
    let new = NewProfile {
        name,
        kind,
        signature: sender.clone(),
        sender_name: sender,
        postal_address: address,
        weekly_target: None,
        calendar_url: None,
    };
    let profile = service::create_profile(s, new)?;
    println!("Created profile {} ({}).", clean(&profile.name), profile.id);
    Ok(profile.id)
}

fn report_treg() {
    match find_treg().and_then(|client| client.check()) {
        Ok(version) => println!("{} is ready.", clean(&version)),
        Err(_) => println!(
            "treg was not found. Install it from https://treg.to/llms.txt when you need research."
        ),
    }
}

fn menu_loop(s: &mut Store) -> Result<Answer> {
    loop {
        let profile = match store::profiles::current_profile(s.read())? {
            Some(profile) => profile,
            None => {
                setup_profile(s)?;
                report_treg();
                continue;
            }
        };
        let state = service::state(s, profile.id, crate::today())?;
        let today = service::today(s, profile.id, crate::today())?;
        let total = today.replies.len() + today.followups.len() + today.first_messages.len();
        let plan = service::plan(s, profile.id)?;
        let waiting = today.replies.len();
        let mut heading = format!(
            "Sales Pipeline 2.0          Profile: {}\n\n  {} {} to contact today, {} {} waiting",
            profile.name,
            total,
            plural(total, "person", "people"),
            waiting,
            plural(waiting, "reply", "replies")
        );
        if plan
            .as_ref()
            .is_some_and(|plan| plan.state == PlanState::Draft)
        {
            heading.push_str("\n  A plan is waiting for your approval");
        }
        let items = vec![
            Item {
                key: '1',
                label: "Open the dashboard".into(),
            },
            Item {
                key: '2',
                label: "See who to contact today".into(),
            },
            Item {
                key: '3',
                label: "Log a reply".into(),
            },
            Item {
                key: '4',
                label: "Find a contact".into(),
            },
            Item {
                key: '5',
                label: "Budgets and spending".into(),
            },
            Item {
                key: '6',
                label: "Switch or add a profile".into(),
            },
            Item {
                key: '7',
                label: "Settings, import and export".into(),
            },
            Item {
                key: '8',
                label: "Check that everything works".into(),
            },
            Item {
                key: 'q',
                label: "Quit".into(),
            },
        ];
        let Some(index) = menu::choose(&heading, &items)? else {
            break;
        };
        let key = items[index].key;
        if key == 'q' {
            break;
        }
        let result = match key {
            '1' => dispatch(Command::Open { demo: false }),
            '2' => dispatch(Command::Today),
            '3' => interactive_reply(s, profile.id),
            '4' => interactive_search(),
            '5' => cmd_budget(BudgetCommand::Show { bet: None }).map(|mut answer| {
                if plan.is_some() {
                    answer.text =
                        format!("{}\n\n{}", render_plan(plan.as_ref(), None), answer.text);
                }
                answer
            }),
            '6' => interactive_profile(s, &state.profiles),
            '7' => interactive_settings(),
            '8' => dispatch(Command::Doctor),
            _ => continue,
        };
        match result {
            Ok(answer) if answer.text.is_empty() => continue,
            Ok(answer) => answer.output.print(false, &answer.text),
            Err(error) => {
                Output::failure(&error, &["pipeline --help"]).print(false, "");
            }
        }
        menu::pause()?;
    }
    Ok(Answer {
        output: Output::success(json!({}), &["pipeline"])?,
        text: "Goodbye.".into(),
    })
}

fn interactive_reply(s: &mut Store, profile: i64) -> Result<Answer> {
    let board = service::board(s, profile)?;
    let mut waiting: Vec<_> = board
        .cards
        .into_iter()
        .filter(|card| matches!(card.status, Status::Replied | Status::Waiting))
        .collect();
    waiting.sort_by_key(|card| {
        (
            if card.status == Status::Replied { 0 } else { 1 },
            card.lead_id,
        )
    });
    if waiting.is_empty() {
        return Ok(Answer {
            output: Output::success(json!({}), &["pipeline today"])?,
            text: "Nobody is waiting for a reply, so there is none to log.".into(),
        });
    } else {
        let rows: Vec<Vec<String>> = waiting
            .into_iter()
            .map(|card| {
                vec![
                    card.lead_id.to_string(),
                    card.name,
                    card.company,
                    card.status.as_str().to_string(),
                ]
            })
            .collect();
        println!("People waiting for a reply:");
        println!(
            "{}",
            table(&["ID", "Name", "Company", "Status"], &rows, table_width())
        );
    }
    let lead = prompt("Lead number")?
        .parse::<i64>()
        .map_err(|_| usage("Enter the numeric lead ID shown in Today."))?;
    let kind = prompt(
        "Reply kind (interested, question, not_now, not_interested, opt_out, out_of_office)",
    )?;
    let kind = if kind.trim().is_empty() {
        ReplyKind::Interested
    } else {
        kind.parse()?
    };
    let text = prompt("What did they say?")?;
    let until = prompt("Until date, or leave empty")?;
    let until = if until.trim().is_empty() {
        None
    } else {
        Some(parse_date(until.trim())?)
    };
    let view = service::change_status(
        s,
        lead,
        Status::Replied,
        Detail::Reply { kind, text, until },
        crate::today(),
    )?;
    lead_answer(view, "Logged the reply.")
}

fn interactive_search() -> Result<Answer> {
    let query = prompt("Search contacts for")?;
    list_contacts(query, ContactFilter::All, 1)
}

fn interactive_profile(s: &mut Store, profiles: &[crate::model::ProfileView]) -> Result<Answer> {
    let mut heading = String::from("Profiles:\n");
    for profile in profiles {
        heading.push_str(&format!("  {}  {}\n", profile.id, profile.name));
    }
    heading.push_str("\nEnter a profile number, or n for a new profile");
    let choice = prompt(&heading)?;
    if choice.eq_ignore_ascii_case("n") {
        let id = setup_profile(s)?;
        let view = service::switch_profile(s, id)?;
        report_treg();
        return Ok(Answer {
            output: Output::success(&view, &["pipeline status"])?,
            text: format!("Switched to {}.", view.name),
        });
    }
    let id = choice
        .parse::<i64>()
        .map_err(|_| usage("Enter a profile number from the list."))?;
    let view = service::switch_profile(s, id)?;
    Ok(Answer {
        output: Output::success(&view, &["pipeline status"])?,
        text: format!("Switched to {} ({}).", view.name, view.id),
    })
}

fn interactive_settings() -> Result<Answer> {
    let items = vec![
        Item {
            key: '1',
            label: "Export to Excel".into(),
        },
        Item {
            key: '2',
            label: "Import version 1.x data".into(),
        },
        Item {
            key: '3',
            label: "Back".into(),
        },
    ];
    let Some(index) = menu::choose("Settings, import and export", &items)? else {
        return Ok(Answer {
            output: Output::success(json!({}), &["pipeline"])?,
            text: String::new(),
        });
    };
    match items[index].key {
        '1' => {
            let path = prompt("Write the workbook to")?;
            let target = if path.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(path))
            };
            cmd_export(target, Scope::All)
        }
        '2' => {
            let folder = prompt("Old data folder")?;
            cmd_import(Path::new(&folder), false)
        }
        _ => Ok(Answer {
            output: Output::success(json!({}), &["pipeline"])?,
            text: String::new(),
        }),
    }
}
