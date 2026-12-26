use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, ToSpan};

use crate::Result;
use crate::model::*;
use crate::rules::{self, CountryRules};
use crate::store::{
    self, Store, contacts as contact_store, leads as lead_store, messages,
    profiles as profile_store, requests as request_store,
};

use super::{
    person_or_err, profile_or_err, record_event, record_event_at, refresh_lead_logged, usage,
    utc_date,
};

pub fn create_profile(s: &mut Store, new: NewProfile) -> Result<ProfileView> {
    let name = new.name.trim().to_string();
    if name.is_empty() {
        return Err(usage("Enter a name for the profile."));
    }
    let target = new.weekly_target.unwrap_or(20);
    if !(1..=500).contains(&target) {
        return Err(usage("The weekly target must be between 1 and 500."));
    }
    s.write(|tx| {
        if profile_store::profile_by_name(tx, &name)?.is_some() {
            return Err(usage("A profile with that name already exists."));
        }
        let is_current = profile_store::profiles(tx)?.is_empty();
        let profile = Profile {
            id: 0,
            name: name.clone(),
            kind: new.kind,
            sender_name: new.sender_name,
            signature: new.signature,
            postal_address: new.postal_address,
            weekly_target: target,
            calendar_url: new.calendar_url,
            is_current,
        };
        let id = profile_store::insert_profile(tx, &profile)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Created a profile.",
            None,
        )?;
        Ok(Profile { id, ..profile })
    })
}

pub fn update_profile(s: &mut Store, id: i64, new: NewProfile) -> Result<ProfileView> {
    s.write(|tx| {
        let existing = profile_or_err(tx, id)?;
        if new.kind != existing.kind {
            return Err(usage("A profile's kind cannot be changed."));
        }
        let name = new.name.trim().to_string();
        if name.is_empty() {
            return Err(usage("Enter a name for the profile."));
        }
        if let Some(other) = profile_store::profile_by_name(tx, &name)?
            && other.id != id
        {
            return Err(usage("A profile with that name already exists."));
        }
        let target = new.weekly_target.unwrap_or(20);
        if !(1..=500).contains(&target) {
            return Err(usage("The weekly target must be between 1 and 500."));
        }
        let updated = Profile {
            id,
            name,
            kind: existing.kind,
            sender_name: new.sender_name,
            signature: new.signature,
            postal_address: new.postal_address,
            weekly_target: target,
            calendar_url: new.calendar_url,
            is_current: existing.is_current,
        };
        profile_store::update_profile(tx, &updated)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Updated the profile.",
            None,
        )?;
        let today = crate::today();
        for lead in lead_store::leads(tx, id)? {
            refresh_lead_logged(tx, lead.id, today)?;
        }
        Ok(updated)
    })
}

pub fn switch_profile(s: &mut Store, id: i64) -> Result<ProfileView> {
    s.write(|tx| {
        profile_or_err(tx, id)?;
        profile_store::set_current_profile(tx, id)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Switched profile.",
            None,
        )?;
        profile_or_err(tx, id)
    })
}

pub fn state(s: &mut Store, profile: i64, today: Date) -> Result<StateView> {
    let conn = s.read();
    let profile_row = profile_or_err(conn, profile)?;
    let revision = store::revision(conn)?;
    let demo = matches!(store::get_meta(conn, "demo")?.as_deref(), Some("1"));
    let all_profiles = profile_store::profiles(conn)?;
    let monday = today - i64::from(today.weekday().to_monday_zero_offset()).days();
    let mut sent = 0u32;
    let mut replies = 0u32;
    let mut meetings = 0u32;
    for event in lead_store::events(conn, profile)? {
        if event.undone {
            continue;
        }
        let day = utc_date(event.at);
        if day < monday || day > today {
            continue;
        }
        match event.kind {
            EventKind::Sent => sent += 1,
            EventKind::Reply => replies += 1,
            EventKind::Meeting => meetings += 1,
            _ => {}
        }
    }
    let working = !request_store::working_requests(conn)?.is_empty();
    let agent = if working {
        AgentState::Working
    } else {
        match request_store::heartbeat(conn)? {
            Some(heartbeat) => {
                let elapsed = Timestamp::now().duration_since(heartbeat);
                if elapsed < SignedDuration::from_secs(6) {
                    AgentState::Listening
                } else {
                    AgentState::Away
                }
            }
            None => AgentState::Away,
        }
    };
    let mut waiting_working = Vec::new();
    let mut finished_today = Vec::new();
    for request in request_store::requests(conn, profile)? {
        match request.state {
            RequestState::Waiting | RequestState::Working => waiting_working.push(request),
            RequestState::Done | RequestState::Failed => {
                if request.finished_at.is_some_and(|finished| {
                    let day = utc_date(finished);
                    day == today || day == crate::today()
                }) {
                    finished_today.push(request);
                }
            }
        }
    }
    let order = |a: &Request, b: &Request| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id));
    waiting_working.sort_by(order);
    finished_today.sort_by(order);
    let mut requests = Vec::new();
    for request in waiting_working.into_iter().chain(finished_today) {
        let person = match request.person_id {
            Some(id) => contact_store::person(conn, id)?.map(|person| person.name),
            None => None,
        };
        let bet = match request.campaign_id {
            Some(id) => profile_store::campaign(conn, id)?.map(|campaign| campaign.title),
            None => None,
        };
        requests.push(RequestView {
            id: request.id,
            action: request.action,
            person_id: request.person_id,
            person,
            campaign_id: request.campaign_id,
            bet,
            text: request.text,
            state: request.state,
            result: request.result,
            created_at: request.created_at,
        });
    }
    let target = profile_row.weekly_target;
    Ok(StateView {
        revision,
        today,
        demo,
        profile: profile_row,
        profiles: all_profiles,
        week: WeekView {
            sent,
            target,
            replies,
            meetings,
        },
        agent,
        requests,
    })
}
