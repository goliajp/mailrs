use super::*;

fn conn(name: &str) -> Connection {
    Connection::connect(&format!("mem://send-limit-{name}")).unwrap()
}

const T0: i64 = 1_800_000_000;

#[test]
fn an_account_without_its_own_limits_has_the_default() {
    let mut c = conn("default");
    assert_eq!(limits(&mut c, "a@x.test").unwrap(), Limits::DEFAULT);
    assert_eq!(override_of(&mut c, "a@x.test").unwrap(), None);
}

#[test]
fn the_message_ceiling_refuses_the_next_message_until_the_oldest_ages_out() {
    let mut c = conn("messages");
    let lim = Limits {
        messages: 3,
        recipients: 1000,
    };
    set_override(&mut c, "A@x.test", lim).unwrap();
    for i in 0..3 {
        reserve(&mut c, "a@x.test", 1, T0 + i * 10, &format!("n{i}"))
            .unwrap()
            .unwrap();
    }
    let refused = reserve(&mut c, "a@x.test", 1, T0 + 100, "n4")
        .unwrap()
        .unwrap_err();
    assert_eq!(refused.exceeded, Exceeded::Messages);
    // the oldest was at T0: it leaves the window at T0 + 24h
    assert_eq!(refused.retry_after, Some(T0 + WINDOW_SECS - (T0 + 100)));
    // a refused message is not counted
    assert_eq!(used(&mut c, "a@x.test", T0 + 100).unwrap(), (3, 3));
    // once the oldest is out of the window there is room again
    reserve(&mut c, "a@x.test", 1, T0 + WINDOW_SECS + 1, "n5")
        .unwrap()
        .unwrap();
}

#[test]
fn the_recipient_ceiling_waits_for_enough_recipients_to_age_out() {
    let mut c = conn("recipients");
    set_override(
        &mut c,
        "a@x.test",
        Limits {
            messages: 100,
            recipients: 10,
        },
    )
    .unwrap();
    reserve(&mut c, "a@x.test", 4, T0, "a").unwrap().unwrap();
    reserve(&mut c, "a@x.test", 4, T0 + 50, "b")
        .unwrap()
        .unwrap();
    // 8 used; 7 more needs both to go, not just the first
    let refused = reserve(&mut c, "a@x.test", 7, T0 + 60, "c")
        .unwrap()
        .unwrap_err();
    assert_eq!(refused.exceeded, Exceeded::Recipients);
    assert_eq!(refused.retry_after, Some(T0 + 50 + WINDOW_SECS - (T0 + 60)));
    // 2 still fit
    reserve(&mut c, "a@x.test", 2, T0 + 70, "d")
        .unwrap()
        .unwrap();
}

#[test]
fn a_message_larger_than_the_ceiling_can_never_be_sent() {
    let mut c = conn("never");
    set_override(
        &mut c,
        "a@x.test",
        Limits {
            messages: 10,
            recipients: 5,
        },
    )
    .unwrap();
    let refused = reserve(&mut c, "a@x.test", 6, T0, "a")
        .unwrap()
        .unwrap_err();
    assert_eq!(refused.retry_after, None);
}

#[test]
fn refusals_are_listed_for_a_day_by_account() {
    let mut c = conn("refused");
    set_override(
        &mut c,
        "b@x.test",
        Limits {
            messages: 1,
            recipients: 10,
        },
    )
    .unwrap();
    assert_eq!(refused_recently(&mut c, T0).unwrap(), (0, vec![]));
    reserve(&mut c, "b@x.test", 1, T0, "a").unwrap().unwrap();
    reserve(&mut c, "b@x.test", 1, T0 + 1, "b")
        .unwrap()
        .unwrap_err();
    reserve(&mut c, "b@x.test", 1, T0 + 2, "c")
        .unwrap()
        .unwrap_err();
    assert_eq!(
        refused_recently(&mut c, T0 + 3).unwrap(),
        (2, vec!["b@x.test".to_string()])
    );
    assert_eq!(
        refused_recently(&mut c, T0 + 2 + WINDOW_SECS).unwrap(),
        (0, vec![])
    );
}

#[test]
fn clearing_an_override_restores_the_default_and_zero_is_refused() {
    let mut c = conn("clear");
    assert!(
        set_override(
            &mut c,
            "a@x.test",
            Limits {
                messages: 0,
                recipients: 1
            }
        )
        .is_err()
    );
    set_override(
        &mut c,
        "a@x.test",
        Limits {
            messages: 5,
            recipients: 6,
        },
    )
    .unwrap();
    assert_eq!(
        override_of(&mut c, "a@x.test").unwrap(),
        Some(Limits {
            messages: 5,
            recipients: 6
        })
    );
    clear_override(&mut c, "a@x.test").unwrap();
    assert_eq!(limits(&mut c, "a@x.test").unwrap(), Limits::DEFAULT);
}
