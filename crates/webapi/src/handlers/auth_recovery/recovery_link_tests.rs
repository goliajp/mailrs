use super::reset_link;

#[test]
fn keeps_the_public_webmail_host_port_and_path() {
    for base in [
        "https://mail.example.org:8443/team",
        "https://mail.example.org:8443/team/",
    ] {
        let link = reset_link(base, "fixture").unwrap();
        assert_eq!(
            link.as_str(),
            "https://mail.example.org:8443/team/reset-password?token=fixture"
        );
    }
    assert_eq!(
        reset_link("https://mail.example.org", "fixture")
            .unwrap()
            .path(),
        "/reset-password"
    );
}

#[test]
fn refuses_invalid_recovery_destinations() {
    for base in [
        "https://",
        "http://mail.example.org",
        "https://user@mail.example.org/",
        "https://mail.example.org/?a=b",
        "https://mail.example.org/#mail",
    ] {
        assert!(reset_link(base, "fixture").is_none());
    }
}
