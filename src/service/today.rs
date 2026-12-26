use jiff::civil::Date;

use crate::Result;
use crate::model::{BoardView, TodayView};
use crate::store::Store;

pub fn today(s: &mut Store, profile: i64, today: Date) -> Result<TodayView> {
    todo!()
}

pub fn board(s: &mut Store, profile: i64) -> Result<BoardView> {
    todo!()
}
