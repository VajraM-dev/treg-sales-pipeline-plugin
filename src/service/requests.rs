use jiff::Timestamp;

use crate::Result;
use crate::model::{NewRequest, RequestView};
use crate::store::Store;

pub fn request_add(s: &mut Store, profile: i64, new: NewRequest) -> Result<i64> {
    todo!()
}

/// Called every 2 seconds while listening. Records the heartbeat in `meta` and claims the oldest
/// waiting request. The revision changes only when a request is claimed or returned to the queue.
pub fn request_claim(s: &mut Store, now: Timestamp) -> Result<Option<RequestView>> {
    todo!()
}

pub fn request_finish(s: &mut Store, id: i64, ok: bool, result: &str) -> Result<()> {
    todo!()
}
