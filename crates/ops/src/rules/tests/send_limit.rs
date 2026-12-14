use super::*;

#[test]
fn send_limit_holds_while_a_refusal_of_the_last_day_is_on_record() {
    let mut s = healthy(NOW);
    clear("send_limit_reached", &s, "send_limit");
    webapi(&mut s, &["send_limit", "refused_24h"], 3.into());
    webapi(
        &mut s,
        &["send_limit", "accounts"],
        serde_json::json!(["a@x.test"]),
    );
    holds("send_limit_reached", &s, "send_limit");
    let Eval::Holds { value, .. } = eval_of("send_limit_reached", &s, "send_limit") else {
        panic!()
    };
    assert!(value.contains("a@x.test"), "{value}");
}

#[test]
fn send_limit_is_unknown_when_webapi_cannot_read_it() {
    let mut s = healthy(NOW);
    webapi(&mut s, &["send_limit"], serde_json::Value::Null);
    let e = eval_of("send_limit_reached", &s, "send_limit");
    assert!(
        !matches!(e, Eval::Holds { .. } | Eval::Clear { .. }),
        "{e:?}"
    );
}
