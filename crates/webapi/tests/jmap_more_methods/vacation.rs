//! The vacation reply over JMAP, and the web's settings reading the same
//! record.

use reqwest::Method;
use serde_json::json;

use super::{live, one};

pub(super) async fn vacation(live: &live::Live, alice: &str) {
    let got = one(
        live,
        alice,
        json!(["VacationResponse/get", { "ids": null }, "0"]),
    )
    .await;
    assert_eq!(got["list"][0]["id"], "singleton", "{got}");
    assert_eq!(got["list"][0]["isEnabled"], false);
    let set = one(
        live,
        alice,
        json!(["VacationResponse/set", { "update": { "singleton": {
            "isEnabled": true, "subject": "Away", "textBody": "Back on Monday",
            "toDate": "2026-12-01T00:00:00Z"
        } } }, "0"]),
    )
    .await;
    assert!(set["updated"].get("singleton").is_some(), "{set}");
    assert_ne!(set["oldState"], set["newState"]);
    // the web's settings read the same record
    let (_, web) = live
        .call(Method::GET, "/api/settings/vacation", alice, None)
        .await;
    assert_eq!(web["enabled"], true, "{web}");
    assert_eq!(web["body"], "Back on Monday");
    assert_eq!(web["end"], 1_796_083_200);
    let refused = one(
        live,
        alice,
        json!(["VacationResponse/set", {
            "update": { "singleton": { "htmlBody": "<p>x</p>" } },
            "create": { "c": {} },
            "destroy": ["singleton"]
        }, "0"]),
    )
    .await;
    assert_eq!(
        refused["notUpdated"]["singleton"]["type"], "invalidProperties",
        "{refused}"
    );
    assert_eq!(refused["notCreated"]["c"]["type"], "singleton");
    assert_eq!(refused["notDestroyed"]["singleton"]["type"], "singleton");
}
