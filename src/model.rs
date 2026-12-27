//! Shared types: one struct per table, then what callers send in, then the views sent out.
//! Dates are `YYYY-MM-DD`, times are UTC, and money is millionths of a US dollar.

use jiff::{Timestamp, civil::Date};
use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Kind};

/// An enum stored and sent as the given text, in the database, in JSON and on the command line.
macro_rules! text_enum {
    ($($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? })+) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }

        impl std::str::FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self, Error> {
                match s {
                    $($text => Ok($name::$variant),)+
                    _ => Err(Error::new(
                        Kind::Usage,
                        "usage",
                        format!("\"{s}\" is not one of: {}.", [$($text),+].join(", ")),
                    )),
                }
            }
        }

        impl ToSql for $name {
            fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
                self.as_str().to_sql(a)
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                value.as_str()?.parse().map_err(FromSqlError::other)
            }
        }
    )+};
}

text_enum! {
    ProfileKind { Agency = "agency", Label = "label" }
    CampaignKind { Bet = "bet", Release = "release" }
    CampaignState { Suggested = "suggested", Running = "running", Stopped = "stopped" }
    Status {
        NotReady = "not_ready", Ready = "ready", Waiting = "waiting", Replied = "replied",
        Meeting = "meeting", Snoozed = "snoozed", Closed = "closed",
    }
    Fit { Yes = "yes", Maybe = "maybe", No = "no" }
    RouteKind { Email = "email", Form = "form", Profile = "profile" }
    CheckResult {
        Valid = "valid", Invalid = "invalid", CatchAll = "catch_all", Risky = "risky",
        Unknown = "unknown", Unchecked = "unchecked",
    }
    ReplyKind {
        Interested = "interested", Question = "question", NotNow = "not_now",
        NotInterested = "not_interested", OptOut = "opt_out", OutOfOffice = "out_of_office",
    }
    MessageKind { First = "first", Followup = "followup", Answer = "answer" }
    /// What an entry in the history is about. For `Reply` and `OptOut`, the text is what they wrote.
    EventKind {
        Found = "found", Checked = "checked", Drafted = "drafted", Sent = "sent", Reply = "reply",
        Meeting = "meeting", Status = "status", Skipped = "skipped", Fit = "fit", OptOut = "opt_out",
        OptOutCorrected = "opt_out_corrected", Bet = "bet", Budget = "budget", Note = "note",
    }
    SuppressionKind { OptOut = "optout", Bounce = "bounce" }
    LookupState { Pending = "pending", Done = "done", Empty = "empty", Failed = "failed", Held = "held" }
    RequestAction {
        Write = "write", Shorten = "shorten", AnotherAngle = "another_angle", FindMore = "find_more",
        Refresh = "refresh", Custom = "custom",
    }
    RequestState { Waiting = "waiting", Working = "working", Done = "done", Failed = "failed" }
    ContactFilter {
        All = "all", Contacted = "contacted", NeverContacted = "never_contacted", NotAFit = "not_a_fit",
        DoNotContact = "do_not_contact",
    }
    /// The one word shown for a person in Contacts: the newest lead's status, unless something overrides it.
    ContactState {
        NoBet = "no_bet", NotReady = "not_ready", Ready = "ready", Waiting = "waiting", Replied = "replied",
        Meeting = "meeting", Snoozed = "snoozed", Closed = "closed", NotAFit = "not_a_fit",
        DoNotContact = "do_not_contact",
    }
    Verdict { TooEarly = "too_early", EnoughToReview = "enough_to_review" }
    AgentState { Listening = "listening", Working = "working", Away = "away" }
    PlanState { Draft = "draft", Approved = "approved", Finished = "finished", Stopped = "stopped" }
    StepState { Todo = "todo", Doing = "doing", Done = "done", Skipped = "skipped" }
    /// What an Excel file holds.
    Scope { All = "all", Today = "today", Pipeline = "pipeline" }
}

/// The answer to the one question asked when a status changes.
/// In JSON: `{"type":"reply","kind":"question","text":"..."}`, `{"type":"none"}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Detail {
    #[default]
    None,
    Reply {
        kind: ReplyKind,
        text: String,
        until: Option<Date>,
    },
    Meeting {
        on: Option<Date>,
    },
    /// No date means until they reply.
    Snooze {
        until: Option<Date>,
    },
    Won {
        minor: i64,
        currency: String,
    },
    Lost {
        reason: String,
    },
    NoResponse,
}

// Tables

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub key: String,
    pub value: String,
}

/// Never serialized: the salt protects the do-not-contact list.
#[derive(Clone, PartialEq)]
pub struct Salt {
    pub id: i64,
    pub value: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suppression {
    pub key_hash: String,
    pub salt_id: i64,
    pub kind: SuppressionKind,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub kind: ProfileKind,
    pub sender_name: String,
    pub signature: String,
    pub postal_address: String,
    pub weekly_target: u32,
    pub calendar_url: Option<String>,
    pub is_current: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Campaign {
    pub id: i64,
    pub profile_id: i64,
    pub kind: CampaignKind,
    pub title: String,
    pub state: CampaignState,
    pub segment: String,
    pub problem: String,
    pub buyer: String,
    pub offer: String,
    pub proof: String,
    /// Stored as a JSON list, most important first.
    pub countries: Vec<String>,
    pub evidence: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opportunity {
    pub id: i64,
    pub profile_id: i64,
    pub text: String,
    pub url: String,
    pub dated_on: Date,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Company {
    pub id: i64,
    pub profile_id: i64,
    pub name: String,
    pub domain: Option<String>,
    pub industry: String,
    pub size: String,
    pub city: String,
    pub country: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub id: i64,
    pub company_id: i64,
    pub fact: String,
    /// The name of the source, shown as the link text.
    pub label: String,
    pub url: String,
    pub dated_on: Date,
    pub checked_on: Date,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: i64,
    pub profile_id: i64,
    pub company_id: Option<i64>,
    pub name: String,
    pub role: String,
    pub city: String,
    pub country: String,
    pub source_label: String,
    pub source_url: String,
    pub found_on: Date,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub id: i64,
    pub person_id: i64,
    pub kind: RouteKind,
    pub value: String,
    pub result: CheckResult,
    pub checked_on: Option<Date>,
    pub consent_source: Option<String>,
    pub consent_on: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lead {
    pub id: i64,
    pub campaign_id: i64,
    pub person_id: i64,
    pub status: Status,
    pub status_since: Date,
    pub fit: Fit,
    pub fit_reason: String,
    pub why_person: String,
    pub guess: String,
    pub next_step: String,
    pub due_on: Option<Date>,
    pub skip_until: Option<Date>,
    pub snoozed_from: Option<Status>,
    pub sent_count: u32,
    pub close_reason: Option<String>,
    pub deal_minor: Option<i64>,
    pub deal_currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub lead_id: i64,
    pub kind: MessageKind,
    pub body: String,
    /// The words in `body` that come from the signal. The dashboard highlights them.
    pub fact_text: String,
    pub created_at: Timestamp,
    pub sent_at: Option<Timestamp>,
    pub sent_body: Option<String>,
    /// Only a first message needs one. Undo data from before it existed has none.
    #[serde(default)]
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub profile_id: i64,
    pub person_id: Option<i64>,
    pub lead_id: Option<i64>,
    pub kind: EventKind,
    pub text: String,
    pub at: Timestamp,
    pub before_json: Option<Value>,
    pub undone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    pub id: i64,
    pub campaign_id: i64,
    pub limit_micro: i64,
    pub approved_via: String,
    pub approved_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lookup {
    pub id: i64,
    pub campaign_id: i64,
    pub recipe: String,
    pub step: String,
    pub endpoint: String,
    pub idem_key: String,
    pub request_json: Value,
    pub cap_micro: i64,
    pub charged_micro: Option<i64>,
    pub state: LookupState,
    pub call_id: Option<String>,
    pub company_id: Option<i64>,
    pub person_id: Option<i64>,
    pub result_json: Option<Value>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub id: i64,
    pub profile_id: i64,
    pub state: PlanState,
    pub suggested_micro: i64,
    /// `None` until a person approves the plan.
    pub limit_micro: Option<i64>,
    /// Stored as a JSON list.
    pub steps: Vec<PlanStep>,
    pub summary: String,
    pub created_at: Timestamp,
    pub approved_via: Option<String>,
    pub approved_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
}

/// A row of `plan_campaigns`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanShare {
    pub plan_id: i64,
    pub campaign_id: i64,
    /// Charged and reserved when the plan was approved.
    pub spent_before_micro: i64,
    pub allocated_micro: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: i64,
    pub profile_id: i64,
    pub action: RequestAction,
    pub person_id: Option<i64>,
    pub campaign_id: Option<i64>,
    pub text: String,
    pub state: RequestState,
    pub result: Option<String>,
    pub created_at: Timestamp,
    pub claimed_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
}

// What callers send in

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewProfile {
    pub name: String,
    pub kind: ProfileKind,
    #[serde(default)]
    pub sender_name: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub postal_address: String,
    /// 20 when not given.
    pub weekly_target: Option<u32>,
    pub calendar_url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct NewBet {
    pub title: String,
    pub segment: String,
    pub problem: String,
    pub buyer: String,
    pub offer: String,
    pub proof: String,
    pub countries: Vec<String>,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewPlan {
    pub campaigns: Vec<i64>,
    pub suggested_usd: String,
}

/// Adding someone already known fills in or updates their details, including consent.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewContact {
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub company: String,
    pub domain: Option<String>,
    #[serde(default)]
    pub industry: String,
    #[serde(default)]
    pub size: String,
    #[serde(default)]
    pub routes: Vec<NewRoute>,
    #[serde(default)]
    pub signals: Vec<NewSignal>,
    pub source_label: String,
    pub source_url: String,
    pub found_on: Date,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRoute {
    pub kind: RouteKind,
    pub value: String,
    /// Set only from a real check. The command line must not let a caller claim one.
    #[serde(skip)]
    pub checked: Option<(CheckResult, Date)>,
    pub consent_source: Option<String>,
    pub consent_on: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSignal {
    pub fact: String,
    pub label: String,
    pub url: String,
    pub dated_on: Date,
}

/// Unknown fields are refused, so a browser request can never carry a budget or a sent mark.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRequest {
    pub action: RequestAction,
    pub person_id: Option<i64>,
    pub campaign_id: Option<i64>,
    #[serde(default)]
    pub text: String,
}

// Views. Their keys must equal those in `web/fixtures`; `tests/fixtures.rs` checks this.

pub type ProfileView = Profile;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateView {
    pub revision: i64,
    pub today: Date,
    /// True when `meta.demo` is set.
    pub demo: bool,
    pub profile: ProfileView,
    pub profiles: Vec<ProfileView>,
    pub week: WeekView,
    pub agent: AgentState,
    /// Waiting and working requests, then those finished today, newest first.
    pub requests: Vec<RequestView>,
}

/// Counts since Monday.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekView {
    pub sent: u32,
    pub target: u32,
    pub replies: u32,
    pub meetings: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestView {
    pub id: i64,
    pub action: RequestAction,
    pub person_id: Option<i64>,
    pub person: Option<String>,
    pub campaign_id: Option<i64>,
    pub bet: Option<String>,
    pub text: String,
    pub state: RequestState,
    pub result: Option<String>,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TodayView {
    pub date: Date,
    pub replies: Vec<LeadView>,
    pub followups: Vec<LeadView>,
    /// Everyone who is ready, best first.
    pub first_messages: Vec<LeadView>,
    /// How many first messages to send today to reach the weekly target.
    pub suggested_today: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadView {
    pub lead_id: i64,
    pub person_id: i64,
    pub campaign_id: i64,
    pub bet: String,
    pub name: String,
    pub role: String,
    pub company: String,
    pub city: String,
    pub country: String,
    pub status: Status,
    pub status_since: Date,
    /// One short reason to act, such as "No reply after 4 working days".
    pub line: String,
    pub next_step: String,
    pub due_on: Option<Date>,
    /// The one missing item in plain words, when Not ready.
    pub missing: Option<String>,
    pub fit: Fit,
    pub fit_reason: String,
    /// The fit reason when nothing else was saved.
    pub why_person: String,
    pub guess: String,
    pub industry: String,
    pub size: String,
    pub domain: Option<String>,
    pub source_label: String,
    pub source_url: String,
    pub found_on: Date,
    /// Newest first.
    pub signals: Vec<Signal>,
    /// Such as another profile already talking to this company.
    pub warning: Option<String>,
    pub signal: Option<Signal>,
    /// True when the signal is 0 to 90 days old.
    pub reason_now: bool,
    pub routes: Vec<Route>,
    /// The address that may be written to, from `rules::usable_email`.
    pub email: Option<String>,
    /// Their newest reply, while it is unanswered.
    pub reply: Option<ReplyView>,
    pub message: Option<MessageView>,
    /// What to check before sending: the conditions of the country rule for the usable address.
    /// Shown, never copied. Empty when there is no usable address or no rule.
    pub checks: Vec<String>,
    /// Background to that rule, such as the law it comes from. Shown apart from the checks.
    pub rule_note: String,
    pub close_reason: Option<String>,
    pub deal_minor: Option<i64>,
    pub deal_currency: Option<String>,
    pub history: Vec<HistoryItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyView {
    pub text: String,
    pub at: Timestamp,
}

/// The unsent message. `footer` holds the lines the country requires; they are copied with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageView {
    pub kind: MessageKind,
    pub subject: String,
    pub body: String,
    pub fact_text: String,
    pub footer: Vec<String>,
}

/// Newest first. `title` is what happened in plain words; `text` may be empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryItem {
    pub at: Timestamp,
    pub bet: Option<String>,
    pub kind: EventKind,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardView {
    pub cards: Vec<CardView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardView {
    pub lead_id: i64,
    pub person_id: i64,
    pub name: String,
    pub company: String,
    pub city: String,
    pub bet: String,
    pub status: Status,
    pub status_since: Date,
    pub next_step: String,
    pub missing: Option<String>,
    /// Waiting with no next step set.
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BetsView {
    pub bets: Vec<BetView>,
    pub opportunities: Vec<Opportunity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BetView {
    pub campaign_id: i64,
    pub title: String,
    pub state: CampaignState,
    pub segment: String,
    pub problem: String,
    pub buyer: String,
    pub offer: String,
    pub proof: String,
    pub countries: Vec<String>,
    /// Why it was suggested, including the budget it needs and the reason for that amount.
    pub evidence: String,
    pub contacted: u32,
    pub replied: u32,
    pub meetings: u32,
    pub verdict: Verdict,
    /// People still to contact before there is enough to review.
    pub to_go: u32,
    pub said: Vec<String>,
    pub budget: Option<BudgetView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetView {
    pub campaign_id: i64,
    pub approved_micro: i64,
    pub charged_micro: i64,
    /// Ceilings of pending and held lookups.
    pub reserved_micro: i64,
    pub left_micro: i64,
    /// The plan that set this budget has ended, so `approved_micro` is only what was charged.
    pub plan_ended: bool,
}

/// Money counts from the plan's approval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanView {
    pub plan_id: i64,
    pub state: PlanState,
    pub suggested_micro: i64,
    /// A guess at what one person who is ready to write to costs, from `recipes::person_cost`.
    pub person_micro: i64,
    pub limit_micro: Option<i64>,
    pub charged_micro: i64,
    pub reserved_micro: i64,
    pub left_micro: i64,
    /// Not set aside for a campaign yet.
    pub unallocated_micro: i64,
    pub campaigns: Vec<PlanCampaign>,
    pub steps: Vec<PlanStep>,
    /// Newest first.
    pub log: Vec<PlanLogItem>,
    pub summary: String,
    pub created_at: Timestamp,
    pub approved_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanCampaign {
    pub campaign_id: i64,
    pub title: String,
    pub segment: String,
    pub buyer: String,
    pub countries: Vec<String>,
    pub evidence: String,
    pub allocated_micro: i64,
    pub charged_micro: i64,
    pub reserved_micro: i64,
    pub left_micro: i64,
    pub companies: u32,
    pub companies_fit: u32,
    pub people: u32,
    /// Those who fit, or may fit, and have a usable email address.
    pub ready: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanStep {
    /// Counts from 1.
    pub number: u32,
    pub title: String,
    pub detail: String,
    pub state: StepState,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanLogItem {
    pub at: Timestamp,
    pub campaign_id: Option<i64>,
    pub campaign: Option<String>,
    pub text: String,
}

/// `fit` is `None` until the company was checked for this campaign.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignCompany {
    pub company_id: i64,
    pub name: String,
    pub domain: Option<String>,
    pub industry: String,
    pub size: String,
    pub city: String,
    pub country: String,
    pub fit: Option<bool>,
    pub fit_reason: String,
    pub people: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactsView {
    pub people: Vec<ContactRow>,
    pub page: u32,
    pub pages: u32,
    /// How many match the search and filter.
    pub matching: u32,
    /// How many there are in all.
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactRow {
    pub person_id: i64,
    pub name: String,
    pub role: String,
    pub company: String,
    pub industry: String,
    pub size: String,
    pub city: String,
    pub country: String,
    /// Newest first.
    pub bets: Vec<String>,
    pub last_contact: Option<Date>,
    pub state: ContactState,
    pub suggest_delete: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactView {
    #[serde(flatten)]
    pub row: ContactRow,
    pub domain: Option<String>,
    pub fit: Option<Fit>,
    pub fit_reason: String,
    pub routes: Vec<Route>,
    pub signals: Vec<Signal>,
    pub source_label: String,
    pub source_url: String,
    pub found_on: Date,
    pub opted_out_on: Option<Date>,
    /// Such as another profile already talking to this company.
    pub warning: Option<String>,
    pub leads: Vec<ContactLead>,
    pub history: Vec<HistoryItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactLead {
    pub lead_id: i64,
    pub campaign_id: i64,
    pub bet: String,
    pub status: Status,
    pub has_message: bool,
}
