use jiff::civil::Date;

use crate::Result;
use crate::model::{NewProfile, ProfileView, StateView};
use crate::store::Store;

pub fn create_profile(s: &mut Store, new: NewProfile) -> Result<ProfileView> {
    todo!()
}

pub fn switch_profile(s: &mut Store, id: i64) -> Result<ProfileView> {
    todo!()
}

pub fn state(s: &mut Store, profile: i64, today: Date) -> Result<StateView> {
    todo!()
}
