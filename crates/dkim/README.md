# mailrs-dkim

[![Crates.io](https://img.shields.io/crates/v/mailrs-dkim?style=flat-square&logo=rust)](https://crates.io/crates/mailrs-dkim)
[![docs.rs](https://img.shields.io/docsrs/mailrs-dkim?style=flat-square&logo=docs.rs)](https://docs.rs/mailrs-dkim)
[![License](https://img.shields.io/crates/l/mailrs-dkim?style=flat-square)](#license)

Sign and verify DKIM signatures on the raw bytes of an email message.
Mailrs uses this crate alongside [mailrs-spf](https://crates.io/crates/mailrs-spf)
to authenticate incoming mail.

## Quickstart

This example uses the default `hickory` feature and `hickory-resolver` 0.26
to look up the signing domain’s public key.

```rust,no_run
# #[cfg(feature = "hickory")]
async fn check_signature(raw_message: &[u8]) -> Result<mailrs_dkim::DkimResult, Box<dyn std::error::Error>> {
    use hickory_resolver::TokioResolver;
    use mailrs_dkim::{verify, HickoryDkimResolver};

    let dns = TokioResolver::builder_tokio()?.build()?;
    let resolver = HickoryDkimResolver::new(dns);
    Ok(verify(&resolver, raw_message).await)
}
```

## Verifying incoming mail

Pass the original message bytes to the verifier, including the headers,
blank line and body. It looks up the public key in the DNS TXT record at
`<selector>._domainkey.<domain>`. Both RSA-SHA256 (RFC 6376) and
Ed25519-SHA256 (RFC 8463) are supported, with simple or relaxed
canonicalization for headers and body.

Use `verify` for the first DKIM signature. Use `verify_all` when a
sender and a forwarding service may each have signed the same message.
It returns one result per signature in header order. For example, to
collect the signing domains whose signatures passed:

```rust
use mailrs_dkim::{verify_all, DkimResolver};

async fn verified_domains(resolver: &impl DkimResolver, message: &[u8]) -> Vec<String> {
    verify_all(resolver, message).await.iter()
        .filter(|signature| signature.is_pass())
        .map(|signature| signature.domain().to_owned())
        .collect()
}
```

For a message without a DKIM signature, `verify` returns
`DkimResult::None` and `verify_all` returns an empty list. For DMARC,
check each passing signing domain for alignment with the From domain.

## Signing outgoing mail

Supply a `DkimSigningKey` and `SignOpts` to `sign`. The result is a
complete `DKIM-Signature:` header line, including its trailing CRLF.
Prepend it to the same message bytes that you passed to the signer.

## Performance

Historical Criterion measurements on an M-series Mac with a release build:

| Operation | Median |
|---|---:|
| `DkimHeader::parse` (minimal header) | **147 ns** |
| `DkimHeader::parse` (folded header) | **405 ns** |
| `canonicalize_body` (simple) | **70 ns** |
| `canonicalize_body` (relaxed) | **140 ns** |
| `canonicalize_header` (relaxed, one header) | **85 ns** |

### DKIM header parser comparison

The following measurements used mailrs-dkim 1.1.3 and mail-auth 0.9 on the same inputs.

| Input | mailrs-dkim 1.1.3 | mail-auth 0.9 |
|---|---:|---:|
| Minimal header | 147 ns | 167 ns |
| Folded header | 405 ns | 423 ns |

On 2026-11-27, a separate Apple M6 run measured mailrs-dkim 3.2.0 and
mail-auth 0.13.3 with Rust 1.97.1. Criterion point estimates from 100 samples
per case were:

| Input | mailrs-dkim 3.2.0 | mail-auth 0.13.3 |
|---|---:|---:|
| Minimal header | 80.06 ns | 86.83 ns |
| Folded header | 237.19 ns | 225.02 ns |

Run `cargo bench --locked -p mailrs-dkim --bench compare_mail_auth` to
measure the native parse APIs. Both receive the same header value.
Mailrs retains the signature and body hash as Base64 strings for its verifier
to decode. Mail-auth decodes those fields during parsing. End-to-end DKIM
verification also requires a selector key lookup and cryptographic checks.

Production `verify` is dominated by:
- DNS lookup for the selector key (5-50 ms)
- RSA-SHA256 signature verification (~1-2 ms for 2048-bit keys)

The bench numbers above are the pure CPU pieces. Reproduce:
`cargo bench -p mailrs-dkim --bench dkim`.

## License

Apache-2.0 OR MIT.
