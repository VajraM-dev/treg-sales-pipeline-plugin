use jiff::civil::Date;

use crate::Result;
use crate::model::{BetView, BetsView, BudgetView, CampaignState, NewBet};
use crate::store::Store;

pub fn bets(s: &mut Store, profile: i64) -> Result<BetsView> {
    todo!()
}

/// `via` records how the person approved it: the dashboard, or their own words.
pub fn approve_budget(
    s: &mut Store,
    campaign_id: i64,
    micro: i64,
    via: &str,
) -> Result<BudgetView> {
    todo!()
}

/// The new bet is only suggested until a person starts it.
pub fn create_bet(s: &mut Store, profile: i64, new: NewBet) -> Result<BetView> {
    todo!()
}

/// Running needs an approved budget.
pub fn set_bet_state(s: &mut Store, campaign_id: i64, state: CampaignState) -> Result<BetView> {
    todo!()
}

pub fn add_opportunity(
    s: &mut Store,
    profile: i64,
    text: &str,
    url: &str,
    dated_on: Date,
) -> Result<()> {
    todo!()
}
