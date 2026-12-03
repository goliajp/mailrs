# Mailrs SwiftUI project in `macapp/`

On macOS, the sign-in screen shows the selected mail server. Click its address to use your installation’s HTTPS origin, including the port when needed. Sign out before switching a signed-in mailbox. The app remembers the selection and stores credentials separately for each origin. Existing accounts on `mail.golia.ai` keep their saved sign-in.

The iPhone, iPad and Mac release targets are defined in
[`ios/project.yml`](../ios/project.yml). For those clients, use the
[native client build and test commands](../README.md#test-the-native-clients).
The instructions below build the separate project in this directory.

## Prerequisites

- Xcode 16+ (tested with Xcode 26.4)
- [xcodegen](https://github.com/yonaskolb/XcodeGen) — `brew install xcodegen`

The `Mailrs.xcodeproj` is generated from `project.yml` — do not edit it by
hand. Regenerate with `xcodegen generate` after touching `project.yml` or
`Config/*.xcconfig`.

## Build & test (CLI)

```bash
cd macapp
xcodegen generate

# macOS (native)
xcodebuild -scheme Mailrs -destination 'platform=macOS' test

# iOS Simulator
xcodebuild -scheme Mailrs \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' test

# iPadOS (generic iOS Simulator destination covers it)
xcodebuild -scheme Mailrs \
  -destination 'generic/platform=iOS Simulator' build
```

Local builds use ad-hoc signing (no developer team required). Set
`DEVELOPMENT_TEAM` in a local override xcconfig for TestFlight / distribution.

## Source layout

- `Mailrs/Features/` contains sign-in, mailbox navigation, conversations, the message reader, compose and settings.
- `Mailrs/Core/` contains authentication, networking, realtime updates and settings persistence.
- `Mailrs/Models/` contains the API data models.

## Config

- `Config/Shared.xcconfig` — compiler flags, hardening
- `Config/Debug.xcconfig` — local dev (ad-hoc signing, no team required)
- `Config/Release.xcconfig` — release build
- The API and WebSocket endpoints are defined in `Mailrs/Core/Networking/AppConfig.swift`

## Testing notes

- Unit tests use Swift Testing (`@Test` macros, Xcode 16+).
- `MailrsTests/Networking/` — `URLProtocol` stub for `ApiClient`.
- `MailrsTests/Models/` — Codable round-trips including Unix-seconds dates.
- `MailrsTests/Auth/` — Keychain tests auto-skip when the test host lacks a
  `keychain-access-groups` entitlement (i.e. unsigned local builds). Sign the
  bundle or run on a simulator with proper entitlements to exercise them.
