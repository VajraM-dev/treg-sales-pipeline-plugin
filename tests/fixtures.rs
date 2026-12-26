//! The shared examples in `web/fixtures` have exactly the keys of the view structs.

use sales_pipeline::model::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

fn same<T: Serialize + DeserializeOwned>(name: &str) {
    let text = std::fs::read_to_string(format!("web/fixtures/{name}.json")).unwrap();
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let view: T = serde_json::from_value(fixture.clone()).unwrap();
    assert_eq!(serde_json::to_value(view).unwrap(), fixture, "{name}");
}

#[test]
fn fixtures_match_views() {
    same::<StateView>("state");
    same::<TodayView>("today");
    same::<BoardView>("board");
    same::<PlanView>("plan");
    same::<BetsView>("bets");
    same::<ContactsView>("contacts");
    same::<ContactView>("contact");
}
