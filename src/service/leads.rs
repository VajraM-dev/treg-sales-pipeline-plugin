use jiff::civil::Date;

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::*;
use crate::rules::{self, CountryRules};
use crate::store::{Store, leads as lead_store, messages};

use super::{
    before_state, campaign_or_err, company_busy, explain_missing, failure, lead_or_err,
    message_footer, message_kind, missing_text, opt_out_person_except, person_or_err,
    profile_of_campaign, ready_suppressed, record_event_at, refresh_lead, timestamp_for_date,
    usable_rule, usage, view_lead,
};

pub fn change_status(
    s: &mut Store,
    lead_id: i64,
    to: Status,
    detail: Detail,
    today: Date,
) -> Result<LeadView> {
    s.write(|tx| {
        let lead = lead_or_err(tx, lead_id)?;
        let person = person_or_err(tx, lead.person_id)?;
        let routes = super::load_routes(tx, person.id)?;
        let campaign = campaign_or_err(tx, lead.campaign_id)?;
        let profile = profile_of_campaign(tx, &campaign)?;
        let rules = CountryRules::shipped();
        let draft = messages::draft(tx, lead.id)?;
        let raw_missing = rules::missing(&lead, &person, &routes, draft.is_some(), &rules);
        let next = rules::change(&lead, to, &detail, raw_missing.as_ref(), today)?;
        if next.status == Status::Ready
            && raw_missing.is_none()
            && super::needs_postal(usable_rule(&person, &routes, &rules))
            && profile.postal_address.trim().is_empty()
        {
            return Err(Error::new(
                Kind::Failure,
                "not_ready",
                "Add your postal address before sending.",
            ));
        }
        let active = matches!(
            next.status,
            Status::Ready | Status::Waiting | Status::Replied | Status::Meeting | Status::Snoozed
        );
        if active && ready_suppressed(tx, &person, &routes)? {
            return Err(Error::new(
                Kind::Failure,
                "do_not_contact",
                "This contact is on the do-not-contact list.",
            ));
        }
        if active && company_busy(tx, profile.id, person.company_id, Some(lead.id))? {
            return Err(Error::new(
                Kind::Failure,
                "company_busy",
                "Another lead at this company is already active in this profile.",
            ));
        }
        let is_optout = matches!(
            &detail,
            Detail::Reply {
                kind: ReplyKind::OptOut,
                ..
            }
        );
        if is_optout {
            opt_out_person_except(tx, &person, today, Some(lead.id))?;
        }
        let (kind, text) = match &detail {
            Detail::Reply { text, .. } => (EventKind::Reply, text.clone()),
            Detail::Meeting { on } => (
                EventKind::Meeting,
                on.map(super::format_short_date).unwrap_or_default(),
            ),
            Detail::Snooze { until } => (
                EventKind::Status,
                until
                    .map(|date| format!("Until {}", super::format_day_month(date)))
                    .unwrap_or_else(|| "Until they reply".into()),
            ),
            Detail::Won { .. } => (EventKind::Status, "Won".into()),
            Detail::Lost { reason } => (EventKind::Status, reason.clone()),
            Detail::NoResponse => (EventKind::Status, "No response".into()),
            Detail::None => (EventKind::Status, String::new()),
        };
        lead_store::update_lead(tx, &next)?;
        let before = if is_optout {
            None
        } else {
            Some(before_state(&lead, draft.as_ref())?)
        };
        record_event_at(
            tx,
            timestamp_for_date(today),
            profile.id,
            Some(person.id),
            Some(lead.id),
            kind,
            &text,
            before,
        )?;
        view_lead(tx, lead.id, today)
    })
}

/// An empty `fact_text` keeps the saved one while the new body still contains it.
pub fn save_message(s: &mut Store, lead_id: i64, body: &str, fact_text: &str) -> Result<LeadView> {
    if body.trim().is_empty() {
        return Err(usage("Write a message first."));
    }
    s.write(|tx| {
        let lead = lead_or_err(tx, lead_id)?;
        let person = person_or_err(tx, lead.person_id)?;
        let campaign = campaign_or_err(tx, lead.campaign_id)?;
        let profile = profile_of_campaign(tx, &campaign)?;
        let draft = messages::draft(tx, lead.id)?;
        let old_draft = draft.clone();
        match draft {
            Some(mut message) => {
                let keep = fact_text.is_empty()
                    && !message.fact_text.is_empty()
                    && body.contains(&message.fact_text);
                let previous_fact = message.fact_text.clone();
                message.kind = message_kind(&lead);
                message.body = body.to_string();
                message.fact_text = if fact_text.is_empty() {
                    if keep { previous_fact } else { String::new() }
                } else {
                    fact_text.to_string()
                };
                messages::update_message(tx, &message)?;
                message
            }
            None => {
                let message = Message {
                    id: 0,
                    lead_id: lead.id,
                    kind: message_kind(&lead),
                    body: body.to_string(),
                    fact_text: fact_text.to_string(),
                    created_at: super::now(),
                    sent_at: None,
                    sent_body: None,
                };
                let id = messages::insert_message(tx, &message)?;
                Message { id, ..message }
            }
        };
        refresh_lead(tx, lead.id, crate::today())?;
        record_event_at(
            tx,
            timestamp_for_date(crate::today()),
            profile.id,
            Some(person.id),
            Some(lead.id),
            EventKind::Drafted,
            "",
            Some(before_state(&lead, old_draft.as_ref())?),
        )?;
        view_lead(tx, lead.id, crate::today())
    })
}

pub fn mark_sent(s: &mut Store, lead_id: i64, today: Date) -> Result<LeadView> {
    s.write(|tx| {
        let lead = lead_or_err(tx, lead_id)?;
        let person = person_or_err(tx, lead.person_id)?;
        let campaign = campaign_or_err(tx, lead.campaign_id)?;
        let profile = profile_of_campaign(tx, &campaign)?;
        let routes = super::load_routes(tx, person.id)?;
        let rules = CountryRules::shipped();
        if lead.status == Status::NotReady {
            let draft = messages::draft(tx, lead.id)?;
            let text = missing_text(&lead, &person, &routes, draft.is_some(), &rules, &profile)
                .unwrap_or_else(|| "Finish the missing item first.".into());
            return Err(Error::new(Kind::Failure, "not_ready", text));
        }
        if ready_suppressed(tx, &person, &routes)? {
            return Err(Error::new(
                Kind::Failure,
                "do_not_contact",
                "This contact is on the do-not-contact list.",
            ));
        }
        if company_busy(tx, profile.id, person.company_id, Some(lead.id))? {
            return Err(Error::new(
                Kind::Failure,
                "company_busy",
                "Another lead at this company is already active in this profile.",
            ));
        }
        let draft = messages::draft(tx, lead.id)?
            .ok_or_else(|| failure("not_ready", "Draft a message first."))?;
        let kind = message_kind(&lead);
        let usable = rules::usable_email(&person, &routes, &rules);
        if kind != MessageKind::Answer && usable.is_none() {
            let text = rules::missing(&lead, &person, &routes, true, &rules)
                .map(|missing| explain_missing(&missing))
                .unwrap_or_else(|| "Add a usable email address before sending.".into());
            return Err(Error::new(Kind::Failure, "not_ready", text));
        }
        let next = rules::mark_sent(&lead, kind, today)?;
        let before = before_state(&lead, Some(&draft))?;
        lead_store::update_lead(tx, &next)?;
        let footer = message_footer(&person, &rules, &profile, kind, usable);
        let sent_body = if footer.is_empty() {
            draft.body.clone()
        } else {
            let mut text = draft.body.clone();
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&footer.join("\n"));
            text
        };
        let at = timestamp_for_date(today);
        let mut sent = draft.clone();
        sent.kind = kind;
        sent.sent_at = Some(at);
        sent.sent_body = Some(sent_body);
        messages::update_message(tx, &sent)?;
        record_event_at(
            tx,
            at,
            profile.id,
            Some(person.id),
            Some(lead.id),
            EventKind::Sent,
            &draft.fact_text,
            Some(before),
        )?;
        view_lead(tx, lead.id, today)
    })
}

/// Hides the lead from Today until tomorrow.
pub fn skip(s: &mut Store, lead_id: i64, today: Date) -> Result<LeadView> {
    s.write(|tx| {
        let lead = lead_or_err(tx, lead_id)?;
        let person = person_or_err(tx, lead.person_id)?;
        let campaign = campaign_or_err(tx, lead.campaign_id)?;
        let profile = profile_of_campaign(tx, &campaign)?;
        let draft = messages::draft(tx, lead.id)?;
        let mut next = lead.clone();
        next.skip_until = Some(
            today
                .tomorrow()
                .map_err(|_| failure("storage", "The date could not be used."))?,
        );
        let before = before_state(&lead, draft.as_ref())?;
        lead_store::update_lead(tx, &next)?;
        record_event_at(
            tx,
            timestamp_for_date(today),
            profile.id,
            Some(person.id),
            Some(lead.id),
            EventKind::Skipped,
            "",
            Some(before),
        )?;
        view_lead(tx, lead.id, today)
    })
}

pub fn set_fit(
    s: &mut Store,
    lead_id: i64,
    fit: Fit,
    reason: &str,
    guess: &str,
    why_person: &str,
) -> Result<LeadView> {
    s.write(|tx| {
        let lead = lead_or_err(tx, lead_id)?;
        let person = person_or_err(tx, lead.person_id)?;
        let campaign = campaign_or_err(tx, lead.campaign_id)?;
        let profile = profile_of_campaign(tx, &campaign)?;
        let draft = messages::draft(tx, lead.id)?;
        let mut next = lead.clone();
        next.fit = fit;
        next.fit_reason = reason.to_string();
        next.guess = guess.to_string();
        next.why_person = why_person.to_string();
        let today = crate::today();
        let before = before_state(&lead, draft.as_ref())?;
        lead_store::update_lead(tx, &next)?;
        refresh_lead(tx, lead.id, today)?;
        record_event_at(
            tx,
            timestamp_for_date(today),
            profile.id,
            Some(person.id),
            Some(lead.id),
            EventKind::Fit,
            reason,
            Some(before),
        )?;
        view_lead(tx, lead.id, today)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service;
    use crate::store::Store;
    use jiff::civil::date;

    const TODAY: Date = date(2027, 1, 12);

    fn setup() -> (tempfile::TempDir, Store, i64, i64) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let profile = service::create_profile(
            &mut s,
            NewProfile {
                name: "A".into(),
                kind: ProfileKind::Agency,
                sender_name: "Alex Sample".into(),
                signature: "Alex Sample".into(),
                postal_address: "1 Sample Street, Dublin, Ireland".into(),
                weekly_target: None,
                calendar_url: None,
            },
        )
        .unwrap()
        .id;
        let bet = service::create_bet(
            &mut s,
            profile,
            NewBet {
                title: "Orders".into(),
                countries: vec!["Ireland".into()],
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(&mut s, bet, 1_000_000, "dashboard").unwrap();
        service::set_bet_state(&mut s, bet, CampaignState::Running).unwrap();
        let person = service::add_contact(
            &mut s,
            profile,
            NewContact {
                name: "Ines Fabre".into(),
                role: "Operations Director".into(),
                city: "Dublin".into(),
                country: "Ireland".into(),
                company: "Kestrel Foods".into(),
                domain: Some("kestrelfoods.example".into()),
                industry: String::new(),
                size: String::new(),
                routes: vec![NewRoute {
                    kind: RouteKind::Email,
                    value: "ines@kestrelfoods.example".into(),
                    checked: Some((CheckResult::Valid, date(2027, 1, 11))),
                    consent_source: Some("Asked us to write".into()),
                    consent_on: Some(date(2027, 1, 10)),
                }],
                signals: vec![],
                source_label: "Directory".into(),
                source_url: "https://directory.example/team".into(),
                found_on: date(2027, 1, 8),
            },
        )
        .unwrap()
        .row
        .person_id;
        let lead = service::use_in_bet(&mut s, person, bet, TODAY)
            .unwrap()
            .lead_id;
        service::set_fit(&mut s, lead, Fit::Yes, "Fit", "", "").unwrap();
        (dir, s, profile, lead)
    }

    #[test]
    fn save_message_auto_ready_is_restored_with_the_draft() {
        let (_dir, mut s, profile, lead) = setup();
        let view = service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        assert_eq!(view.status, Status::Ready);
        service::undo(&mut s, profile).unwrap();
        assert_eq!(
            lead_store::lead(s.read(), lead).unwrap().unwrap().status,
            Status::NotReady
        );
        let messages: i64 = s
            .read()
            .query_row(
                "SELECT count(*) FROM messages WHERE lead_id=?1",
                [lead],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(messages, 0);
    }

    #[test]
    fn draft_kind_and_footer_follow_the_lead() {
        let (_dir, mut s, _profile, lead) = setup();
        let first = service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        assert_eq!(first.message.unwrap().kind, MessageKind::First);
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        let followup = service::save_message(&mut s, lead, "Hi again.", "").unwrap();
        let message = followup.message.unwrap();
        assert_eq!(message.kind, MessageKind::Followup);
        assert!(!message.footer.is_empty());
        let replied = service::change_status(
            &mut s,
            lead,
            Status::Replied,
            Detail::Reply {
                kind: ReplyKind::Question,
                text: "How does it work?".into(),
                until: None,
            },
            TODAY,
        )
        .unwrap();
        let message = replied.message.unwrap();
        assert_eq!(message.kind, MessageKind::Answer);
        assert!(message.footer.is_empty());
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        let (kind, sent_body): (String, Option<String>) = s
            .read()
            .query_row(
                "SELECT kind, sent_body FROM messages
                 WHERE lead_id=?1 AND sent_at IS NOT NULL ORDER BY id DESC LIMIT 1",
                [lead],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kind, "answer");
        assert_eq!(sent_body.as_deref(), Some("Hi again."));
    }
    #[test]
    fn history_omits_noise_and_names_each_sent_message() {
        let (_dir, mut s, profile, lead) = setup();
        service::save_message(&mut s, lead, "Hi, first.", "").unwrap();
        service::change_status(&mut s, lead, Status::Waiting, Detail::None, TODAY).unwrap();
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        service::save_message(&mut s, lead, "Hi, follow up one.", "").unwrap();
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        service::save_message(&mut s, lead, "Hi, follow up two.", "").unwrap();
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        service::change_status(
            &mut s,
            lead,
            Status::Replied,
            Detail::Reply {
                kind: ReplyKind::Question,
                text: "How does it work?".into(),
                until: None,
            },
            TODAY,
        )
        .unwrap();
        service::save_message(&mut s, lead, "Hi, here is the answer.", "").unwrap();
        let view = service::mark_sent(&mut s, lead, TODAY).unwrap();
        let titles: Vec<&str> = view
            .history
            .iter()
            .map(|item| item.title.as_str())
            .collect();
        for title in [
            "You sent the first message",
            "You sent follow-up 1",
            "You sent follow-up 2",
            "You sent an answer",
        ] {
            assert!(titles.contains(&title), "{title} missing from {titles:?}");
        }
        assert!(!titles.contains(&"You sent a message"), "{titles:?}");
        for item in &view.history {
            assert_ne!(item.kind, EventKind::Drafted, "{item:?}");
            assert!(
                item.kind != EventKind::Status || !item.text.is_empty(),
                "{item:?}"
            );
        }
        let person_id = crate::store::leads::lead(s.read(), lead)
            .unwrap()
            .unwrap()
            .person_id;
        let contact = service::contact(&mut s, person_id).unwrap();
        let titles: Vec<&str> = contact
            .history
            .iter()
            .map(|item| item.title.as_str())
            .collect();
        assert!(titles.contains(&"You sent follow-up 2"), "{titles:?}");
        for item in &contact.history {
            assert_ne!(item.kind, EventKind::Drafted, "{item:?}");
            assert!(
                item.kind != EventKind::Status || !item.text.is_empty(),
                "{item:?}"
            );
        }
        let _ = profile;
    }
}
