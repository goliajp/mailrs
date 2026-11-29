# mailrs-spf

[![Crates.io](https://img.shields.io/crates/v/mailrs-spf?style=flat-square&logo=rust)](https://crates.io/crates/mailrs-spf)
[![docs.rs](https://img.shields.io/docsrs/mailrs-spf?style=flat-square&logo=docs.rs)](https://docs.rs/mailrs-spf)
[![License](https://img.shields.io/crates/l/mailrs-spf?style=flat-square)](#license)

Check a sending server’s IP address against the envelope sender’s SPF
policy (RFC 7208). Use the built-in Hickory DNS adapter or implement
`SpfResolver` for your own resolver.

## Quickstart

This example uses the default `hickory` feature and `hickory-resolver` 0.26.
Pass the peer IP address, HELO name and envelope sender from the SMTP session.

```rust,no_run
# #[cfg(feature = "hickory")]
async fn check_sender() -> Result<mailrs_spf::SpfResult, Box<dyn std::error::Error>> {
    use hickory_resolver::TokioResolver;
    use mailrs_spf::{verify, HickoryResolver, VerifyInput};

    let dns = TokioResolver::builder_tokio()?.build()?;
    let resolver = HickoryResolver::new(dns);
    let input = VerifyInput {
        ip: "203.0.113.42".parse()?,
        helo: "mta.example.com".into(),
        mail_from: "alice@example.com".into(),
    };

    Ok(verify(&resolver, &input).await)
}
```

An SPF check returns `Pass`, `Fail`, `SoftFail`, `Neutral`, `None`,
`PermError` or `TempError`. Use the result in your receiving policy.

## Evaluation

The verifier evaluates `all`, `ip4`, `ip6`, `a`, `mx`, `include` and
`exists` in record order. It expands domain macros before DNS lookups.
When no mechanism matches, it follows `redirect=` if present. A redirect
target without an SPF record produces `PermError`.

Evaluation limits DNS lookups and recursion. A domain publishing more
than one SPF record produces `PermError`. The parser also rejects the
deprecated `ptr` mechanism. The `exp=` modifier is ignored, so callers
receive the SPF result without a domain-supplied explanation.

For related checks, see [mailrs-dkim](https://crates.io/crates/mailrs-dkim)
and [mailrs-dmarc](https://crates.io/crates/mailrs-dmarc).

## Benchmarks

Run `cargo bench -p mailrs-spf --bench spf` to measure the parser and
verification with an in-memory resolver. For a parser comparison with
`mail-auth`, run `cargo bench -p mailrs-spf --bench compare_mail_auth`.

## License

Apache-2.0 OR MIT.
