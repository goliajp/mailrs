# mailrs-auth-guard performance budgets

Regression budgets in `tests/perf_gate.rs`. Run
`cargo test --release -p mailrs-auth-guard --test perf_gate` to check.
Run `cargo bench -p mailrs-auth-guard --bench guard` for the full
criterion baseline.

## Path taxonomy

These timings cover the in-memory `AuthGuard` operation before password verification. Measuring a complete sign-in also requires the shared login guard, credential verification and any second factor enabled for the account.

## Measured (criterion, M-series Mac, release, 100-sample median)

| Operation | Median |
|---|---:|
| `check` — empty map (success path) | **43 ns** |
| `check` — below threshold, still allowed | **46 ns** |
| `check` — IP locked out | **51 ns** |
| `record_failure` — fresh (IP, username) key | **127 ns** |
| `record_failure` — repeat same key | **75 ns** |
| `record_success` — clears account counter | **62 ns** |

## Regression budgets

| Operation | Maximum median |
|---|---:|
| `check` with an empty map | 5 µs |
| `check` for a locked source | 5 µs |
| `record_failure` for a previously seen key | 10 µs |
| `cleanup_stale` with 1,024 active entries | 5 ms |

Each release test measures elapsed wall time for 200 calls and requires the median to be strictly below the listed limit. The Criterion benchmark above produces the separate historical measurements.

## When to re-measure

- Touching the DashMap shard count default in newer dashmap versions.
- IPv6 normalization changing (e.g. switching to /48 prefix).
- New `AuthGuardConfig` defaults if they change `*_window_secs`.
