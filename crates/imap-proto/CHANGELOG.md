# Changelog

All notable changes to `mailrs-imap-proto` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Sent-date searches have dedicated `SentSince`, `SentBefore` and `SentOn` variants. Downstream exhaustive matches must handle these alongside the existing internal-date variants.

## [2.0.1] - 2026-10-22

### Changed

- Documentation only: rustdoc builds without broken intra-doc links. No API or
  behaviour change.

## [2.0.0] - 2026-08-04

### Changed (breaking)

- `SearchKey` has new variants `Header(String, String)`, `Larger(u32)`,
  `Smaller(u32)`, `Or(Box<SearchKey>, Box<SearchKey>)`,
  `Not(Box<SearchKey>)` and `And(Vec<SearchKey>)`. Exhaustive `match`es
  on `SearchKey` must handle them.

### Added

- SEARCH parsing understands compound criteria: `OR`, `NOT`,
  parenthesised groups (parsed as `And`), `HEADER`, `LARGER`,
  `SMALLER`, `NEW` (as `RECENT`), `CC` (matched as a recipient),
  `SENTSINCE` / `SENTBEFORE` / `SENTON`, and `CHARSET <name>` (accepted
  and skipped).
- `special_use_flag(name)`: the RFC 6154 special-use attribute
  (`\Junk`, `\Sent`, `\Drafts`, `\Trash`, `\Archive`) for a top-level
  mailbox name, with a leading space, or an empty string.

## [1.0.5] - 2026-05-29

### Changed

- SEARCH keywords and `parse_imap_date` month names are matched without
  allocating an uppercased copy of each token. Results are unchanged.
- `command` is split into submodules; `parse_command` and the SEARCH
  types are re-exported from `command`, so existing paths keep working.

## [1.0.3] - 2026-05-22

### Added
- README `## Performance` section with measured criterion medians: `parse_command(LOGIN)` ~123 ns, `sequence_set_to_uids(4001)` ~3.0 µs. M-series Mac, release profile, 100-sample.

## [1.0.2] - 2026-05-22

### Added
- `#![deny(missing_docs)]` gate; all public items now carry rustdoc.
- Perf regression gates under `tests/perf_gate.rs` with documented budgets in `BUDGETS.md`.

### Changed
- Dropped the unenforceable `rust-version = "1.85"` declaration from `Cargo.toml`.
- Refreshed dev dependencies (criterion 0.7 → 0.8).

## [1.0.1] - 2026-05-20

### Added
- Criterion benchmarks for command parsing and response formatting hot paths.

## [1.0.0] - 2026-05-19

### Added
- Initial release. Zero-I/O IMAP4rev1 protocol parser, response formatter, and sequence-set helpers covering RFC 3501 plus the NAMESPACE, SORT, ENABLE (RFC 5161), and UNSELECT (RFC 3691) extensions.
