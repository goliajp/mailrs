import SwiftUI

/// Whether the Inbox shows its section tabs. Saved on the server, so the
/// web and the Android app follow the same choice.
struct SectionedInboxSettingsSection: View {
    @Environment(Session.self) private var session

    var body: some View {
        Section {
            Toggle("Sectioned inbox", isOn: Binding(
                get: { session.sectionedInbox },
                set: { on in Task { await session.saveSectionedInbox(on) } }
            ))
            .accessibilityIdentifier("settings.sectionedInbox")
        } footer: {
            Text("Show inbox tabs for mail to answer, replies you’re waiting for and new senders. This setting syncs across devices.")
        }
        .task { await session.loadSectionedInbox() }
    }
}
