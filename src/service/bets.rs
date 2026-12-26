use jiff::civil::Date;

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::*;
use crate::store::{Store, lookups, plans, profiles};

use super::{bet_view, budget_view, campaign_or_err, now, profile_or_err, record_event, usage};

pub fn bets(s: &mut Store, profile: i64) -> Result<BetsView> {
    let conn = s.read();
    profile_or_err(conn, profile)?;
    let mut views = Vec::new();
    for campaign in profiles::campaigns(conn, profile)? {
        views.push(bet_view(conn, &campaign)?);
    }
    Ok(BetsView {
        bets: views,
        opportunities: profiles::opportunities(conn, profile)?,
    })
}

/// `via` records how the person approved it: the dashboard, or their own words.
pub fn approve_budget(
    s: &mut Store,
    campaign_id: i64,
    micro: i64,
    via: &str,
) -> Result<BudgetView> {
    if micro <= 0 {
        return Err(usage("Approve a positive amount."));
    }
    s.write(|tx| {
        let campaign = campaign_or_err(tx, campaign_id)?;
        if plans::open_plan_of(tx, campaign_id)?.is_some() {
            return Err(usage(
                "This campaign is part of a plan. Change the plan's budget instead.",
            ));
        }
        lookups::insert_budget(
            tx,
            &Budget {
                id: 0,
                campaign_id,
                limit_micro: micro,
                approved_via: via.to_string(),
                approved_at: now(),
            },
        )?;
        record_event(
            tx,
            campaign.profile_id,
            None,
            None,
            EventKind::Budget,
            "Budget approved.",
            None,
        )?;
        budget_view(tx, campaign_id)?
            .ok_or_else(|| Error::new(Kind::Failure, "storage", "The budget could not be read."))
    })
}

/// The new bet is only suggested until a person starts it.
pub fn create_bet(s: &mut Store, profile: i64, new: NewBet) -> Result<BetView> {
    let title = new.title.trim().to_string();
    if title.is_empty() {
        return Err(usage("Enter a title for the campaign."));
    }
    s.write(|tx| {
        profile_or_err(tx, profile)?;
        if profiles::campaign_by_title(tx, profile, &title)?.is_some() {
            return Err(usage("A campaign with that title already exists."));
        }
        let campaign = Campaign {
            id: 0,
            profile_id: profile,
            kind: CampaignKind::Bet,
            title,
            state: CampaignState::Suggested,
            segment: new.segment,
            problem: new.problem,
            buyer: new.buyer,
            offer: new.offer,
            proof: new.proof,
            countries: new.countries,
            evidence: new.evidence,
            created_at: now(),
        };
        let id = profiles::insert_campaign(tx, &campaign)?;
        record_event(
            tx,
            profile,
            None,
            None,
            EventKind::Bet,
            "Created a campaign.",
            None,
        )?;
        let saved = campaign_or_err(tx, id)?;
        bet_view(tx, &saved)
    })
}

/// Replaces the details. The budget and state stay.
pub fn update_bet(s: &mut Store, campaign_id: i64, new: NewBet) -> Result<BetView> {
    let title = new.title.trim().to_string();
    if title.is_empty() {
        return Err(usage("Enter a title for the campaign."));
    }
    s.write(|tx| {
        let old = campaign_or_err(tx, campaign_id)?;
        if profiles::campaign_by_title(tx, old.profile_id, &title)?
            .is_some_and(|other| other.id != campaign_id)
        {
            return Err(usage("A campaign with that title already exists."));
        }
        let campaign = Campaign {
            title,
            segment: new.segment,
            problem: new.problem,
            buyer: new.buyer,
            offer: new.offer,
            proof: new.proof,
            countries: new.countries,
            evidence: new.evidence,
            ..old
        };
        profiles::update_campaign(tx, &campaign)?;
        record_event(
            tx,
            campaign.profile_id,
            None,
            None,
            EventKind::Bet,
            "Changed a campaign.",
            None,
        )?;
        bet_view(tx, &campaign)
    })
}

/// Running needs an approved budget.
pub fn set_bet_state(s: &mut Store, campaign_id: i64, state: CampaignState) -> Result<BetView> {
    s.write(|tx| {
        let mut campaign = campaign_or_err(tx, campaign_id)?;
        if state == CampaignState::Running && lookups::latest_budget(tx, campaign_id)?.is_none() {
            return Err(Error::new(
                Kind::NeedsPerson,
                "budget_missing",
                "Approve a budget before starting this campaign.",
            ));
        }
        campaign.state = state;
        profiles::update_campaign(tx, &campaign)?;
        let text = match state {
            CampaignState::Suggested => "Campaign suggested.",
            CampaignState::Running => "Campaign started.",
            CampaignState::Stopped => "Campaign stopped.",
        };
        record_event(
            tx,
            campaign.profile_id,
            None,
            None,
            EventKind::Bet,
            text,
            None,
        )?;
        bet_view(tx, &campaign)
    })
}

pub fn add_opportunity(
    s: &mut Store,
    profile: i64,
    text: &str,
    url: &str,
    dated_on: Date,
) -> Result<()> {
    s.write(|tx| {
        profile_or_err(tx, profile)?;
        profiles::insert_opportunity(
            tx,
            &Opportunity {
                id: 0,
                profile_id: profile,
                text: text.to_string(),
                url: url.to_string(),
                dated_on,
            },
        )?;
        record_event(
            tx,
            profile,
            None,
            None,
            EventKind::Note,
            "Added an opportunity.",
            None,
        )?;
        Ok(())
    })
}
