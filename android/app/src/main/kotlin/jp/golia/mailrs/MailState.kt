package jp.golia.mailrs

import jp.golia.mailrs.wire.Texts
import jp.golia.mailrs.wire.SendJoin
import jp.golia.mailrs.ui.AdminRow
import jp.golia.mailrs.wire.Admin
import jp.golia.mailrs.wire.MailList
import jp.golia.mailrs.wire.MailrsClient
import jp.golia.mailrs.wire.Prefs
import jp.golia.mailrs.wire.Wire

/**
 * Everything the screens read, and the small types that make it up.
 *
 * Split out of `MailViewModel` when that file reached 1,460 lines
 * against this repo's 500-line limit — Kotlin has no partial classes, so
 * the way to shorten a view model is to stop nesting its types inside
 * it. Nothing changed but where they live.
 *
 * `UiState` is one value and the only one: a screen must not keep a
 * second copy of what a store already holds, so there is one
 * copy of every fact and the screens read it.
 */
data class UiState(
    /** The server wants the password typed again before a change goes through. */
    val confirm: ConfirmPrompt? = null,
    val signedIn: Boolean = false,
    /** What the account may do; null until the server has said, which offers no admin page. */
    val role: jp.golia.mailrs.wire.Role? = null,
    /** The reset-code form is up, for an account whose password was cleared. */
    val reset: ResetPrompt? = null,
    /** Said on the sign-in screen once a reset code set a new password. */
    val notice: String? = null,
    val server: String = "",
    val busy: Boolean = false,
    val error: String? = null,
    /** The server asked for a TOTP code; sign-in shows the field for it. */
    val needsTotp: Boolean = false,
    val administratorChallenge: Boolean = false,
    val conversations: List<Wire.Conversation> = emptyList(),
    /** The thread being read, or null for the list. */
    val open: Wire.Conversation? = null,
    val messages: List<Wire.Message> = emptyList(),
    /** The message being written, or null. */
    val composing: Draft? = null,
    val sending: Boolean = false,
    /** A send that landed: its id for Undo, until the list has said so. */
    val sent: SentNote? = null,
    /** Whose mailbox this is — reply-all must not address it back. */
    val myAddress: String = "",
    /** What the snackbar is offering to undo, or null. */
    val undo: PendingTriage? = null,
    /** What was typed into the search field. */
    val searchTerm: String = "",
    /**
     * Hits, in the server's ranking. Null means no search is on —
     * distinct from an empty list, which means this term matched
     * nothing, and the two say different things to the reader.
     */
    val results: List<Wire.Conversation>? = null,
    val searching: Boolean = false,
    /** The reader's saved searches, offered while the search field is empty. */
    val savedSearches: List<jp.golia.mailrs.wire.SavedSearch> = emptyList(),
    /**
     * Whether the search is open.
     *
     * Also what the launcher's Search shortcut sets: a durable field can
     * be written before the list is composed and still be seen when it
     * appears, so the one-shot flag that used to carry the shortcut —
     * and the effect that had to consume it — are both gone.
     *
     * Here rather than in the list screen's own `remember`, because a
     * rotation rebuilds that screen and Material's `SearchBar` reports
     * "not expanded" as it is first composed — which closed the search
     * and cleared the term while the state still said it was open. One
     * owner, and it survives a rotation and a killed process alike.
     */
    val searchOpen: Boolean = false,
    /** Which list is showing. Its axes scope both the list and the search. */
    val list: MailList = MailList.Inbox,
    /** The Inbox section showing (`reply`, `awaiting`, `new`); null is the whole Inbox. */
    val inboxSection: String? = null,
    /** The calendar page, while it is open. */
    val calendar: CalendarPage? = null,
    /** A settings page of its own, over Settings. */
    val settingsPage: SettingsPage? = null,
    /** Which label [MailList.Label] shows; null for every other list. */
    val label: jp.golia.mailrs.wire.WireTriage.Label? = null,
    /** The reader's labels, for the drawer and the label picker. */
    val labels: List<jp.golia.mailrs.wire.WireTriage.Label> = emptyList(),
    /** What a swipe on a row does, the reader's setting on the server. */
    val swipe: jp.golia.mailrs.wire.SwipeSetting = jp.golia.mailrs.wire.SwipeSetting.Standard,
    /** Whether the Inbox shows its section tabs, the reader's setting on the server. */
    val sectionedInbox: Boolean = jp.golia.mailrs.wire.SectionedInboxSetting.Standard.enabled,
    /** Deleting for good was asked for, and waits for the reader to say yes. */
    val confirmForever: List<String> = emptyList(),
    /** Both sender lists, for a message menu's Block / Unblock; null until read. */
    val senderLists: SenderLists? = null,
    /** Blocking this address was asked for, and waits for the reader to say yes. */
    val confirmBlock: String? = null,
    /** A page is on its way; the list shows a spinner at its foot. */
    val loadingMore: Boolean = false,
    /** The last page carried nothing new, so there is no more to ask for. */
    val endOfList: Boolean = false,
    /** Saved drafts, newest first, and whether their list is showing. */
    val drafts: List<jp.golia.mailrs.wire.ServerDraft> = emptyList(),
    val draftsOpen: Boolean = false,

    /**
     * What was sent, and whether it arrived, and whether its list is
     * showing.
     *
     * Not one of the folder lists: the sent axis and the delivery
     * projection are separate endpoints joined on Message-ID, and
     * neither is a mailbox. See [jp.golia.mailrs.wire.SendJoin].
     */
    val sentMail: List<SendJoin.Row> = emptyList(),
    val sentOpen: Boolean = false,

    /**
     * Mail that has not left yet, soonest first.
     *
     * Shown above what has already gone, because it is the half a
     * person can still do something about — `cancel` and `reschedule`
     * had existed for months with no caller anywhere, since nothing
     * could list what there was to cancel.
     */
    val scheduled: List<Wire.ScheduledSend> = emptyList(),
    /** A draft was just saved; the list screen says so once. */
    val draftSaved: Boolean = false,
    val savingDraftId: Int? = null,
    val unsavedDraftId: Int? = null,
    /** The operator list showing, if any, and what it holds. */
    val adminOpen: AdminSection? = null,
    /**
     * Whether the connected-mailbox screen is showing.
     *
     * Beside `adminOpen` rather than inside it: connecting a Gmail is
     * something any reader does for themselves, not an operator task.
     */
    val mailAccountsOpen: Boolean = false,
    val mergedMailOpen: Boolean = false,
    val accounts: List<Admin.Account> = emptyList(),
    val aliases: List<Admin.Alias> = emptyList(),
    val domains: List<Admin.Domain> = emptyList(),
    val queue: List<Admin.QueueJob> = emptyList(),
    val dmarc: List<Admin.DmarcReport> = emptyList(),
    /**
     * Who has been sending as these domains, per IP.
     *
     * Above the reports rather than behind another tap: a report says
     * how much passed, and this says *who* — which is the question an
     * operator opens DMARC to answer, and the one that finds a
     * forwarder breaking alignment or somebody sending as the domain
     * who should not be.
     */
    val dmarcSources: List<Wire.DmarcSource> = emptyList(),
    val audit: List<Admin.AuditEntry> = emptyList(),
    val agentKeys: List<Admin.AgentKey> = emptyList(),
    /**
     * A key just created, shown once.
     *
     * The server keeps a hash and the list returns a prefix; this is
     * the only moment the secret exists anywhere the reader can see
     * it. Held in state rather than passed to a screen so a rotation
     * mid-read does not take it away.
     */
    val newAgentKey: String? = null,
    val allowedSenders: List<String> = emptyList(),
    val blockedSenders: List<String> = emptyList(),
    val suppressed: List<String> = emptyList(),
    val groups: List<Admin.Group> = emptyList(),
    val emailGroups: List<Admin.EmailGroup> = emptyList(),
    /** The account whose side state is showing, if one is. */
    val accountDetail: AccountDetail? = null,
    /** The group whose members are showing, if one is. */
    val adminDetail: AdminDetail? = null,
    /** The raw message being read, if any. Null while it is on its way. */
    val sourceOpen: Boolean = false,
    val source: String? = null,
    /** Whether the settings screen is showing. */
    val settingsOpen: Boolean = false,
    /** Light, dark, or the phone's own answer. */
    val appearance: Prefs.Appearance = Prefs.Appearance.System,
    /** Whether the periodic new-mail check runs. */
    val notifyNewMail: Boolean = true,
    /**
     * The account's signature, appended on the way out.
     *
     * Empty until it has been fetched, and empty is a real answer —
     * an account with no signature signs nothing.
     */
    val signature: String = "",
    /** Threads picked out for a bulk action. Empty means not selecting. */
    val selected: Set<String> = emptySet(),
    /** Contact suggestions for the field named by [suggestingFor]. */
    val suggestions: List<String> = emptyList(),
    val suggestingFor: RecipientField? = null,
    /** Which attachment index is being fetched, if any. */
    val openingAttachment: Int? = null,
    /** A file ready to hand to another app. */
    val openFile: OpenedFile? = null,
    /** Where each message's unsubscribe has got to, by uid. */
    val unsubscribing: Map<Int, Unsubscribing> = emptyMap(),
)

/**
 * An operator list, and how to read it.
 *
 * The rows come out of state rather than being fetched by the
 * screen, so the one place that knows what a row says is the same
 * place that knows what deleting one names.
 */
enum class AdminSection(
    @androidx.annotation.StringRes val title: Int,
    @androidx.annotation.StringRes val emptyMessage: Int,
    @androidx.annotation.StringRes val newRow: Int,
) {
    Accounts(R.string.admin_accounts, R.string.admin_accounts_empty, R.string.admin_accounts_new),
    Aliases(R.string.admin_aliases, R.string.admin_aliases_empty, R.string.admin_aliases_new),
    Domains(R.string.admin_domains, R.string.admin_domains_empty, R.string.admin_domains_new),
    Queue(R.string.admin_queue, R.string.admin_queue_empty, R.string.admin_queue_new),
    Dmarc(R.string.admin_dmarc, R.string.admin_dmarc_empty, R.string.admin_dmarc_new),
    Audit(R.string.admin_audit, R.string.admin_audit_empty, R.string.admin_audit_new),
    AgentKeys(R.string.admin_agent_keys, R.string.admin_agent_keys_empty, R.string.admin_agent_keys_new),
    Allowed(R.string.admin_allowed, R.string.admin_allowed_empty, R.string.admin_allowed_new),
    Blocked(R.string.admin_blocked, R.string.admin_blocked_empty, R.string.admin_blocked_new),
    Suppressed(R.string.admin_suppressed, R.string.admin_suppressed_empty, R.string.admin_suppressed_new),
    Groups(R.string.admin_groups, R.string.admin_groups_empty, R.string.admin_groups_new),
    EmailGroups(R.string.admin_email_groups, R.string.admin_email_groups_empty, R.string.admin_email_groups_new);

    /**
     * Offered when the server would answer this page's list: the pages
     * that show other people's mail traffic to a super administrator, an
     * account's own agent keys and sender lists to anyone, the rest to an
     * administrator.
     */
    fun offeredTo(role: jp.golia.mailrs.wire.Role?): Boolean = when (this) {
        AgentKeys, Allowed, Blocked -> true
        Queue, Audit, Suppressed -> role?.isSuper == true && !role.managementSessionRequired
        else -> role?.isAdmin == true && !role.managementSessionRequired
    }

    fun rows(state: UiState): List<jp.golia.mailrs.ui.AdminRow> = when (this) {
        // Not deletable here: removing an account takes its mail
        // with it, and a delete button beside a list is not where
        // that decision belongs.
        Accounts -> state.accounts.map {
            jp.golia.mailrs.ui.AdminRow(
                key = it.address,
                headline = it.address,
                detail = listOfNotNull(
                    it.displayName.takeIf(String::isNotBlank),
                    if (it.active) null else "inactive",
                    // A quota of zero is *no cap*, not a full
                    // mailbox, so it is left unsaid rather than
                    // printed as "0 B".
                    it.quotaBytes.takeIf { q -> q > 0 }
                        ?.let { q -> jp.golia.mailrs.ui.humanSize(q) },
                ).joinToString(" · "),
                deletable = false,
                drillable = true,
            )
        }
        Aliases -> state.aliases.map {
            jp.golia.mailrs.ui.AdminRow(
                key = it.id.toString(),
                headline = it.sourceAddress + " → " + it.targetAddress,
                detail = it.aliasType,
                deletable = true,
            )
        }
        Domains -> state.domains.map {
            jp.golia.mailrs.ui.AdminRow(
                key = it.name,
                headline = it.name,
                detail = "",
                deletable = true,
            )
        }
        Queue -> state.queue.map { job ->
            // Asked for later is not stuck, and saying so is the
            // whole reason the row reads its own timestamps: a queue
            // where every row looks stuck is a queue nobody reads.
            val scheduled = job.scheduledAt
            val detail = when {
                scheduled != null && scheduled > System.currentTimeMillis() / 1000 ->
                    Texts.get(R.string.admin_queue_scheduled, jp.golia.mailrs.ui.RowDate.format(scheduled))
                job.lastError != null ->
                    Texts.get(R.string.admin_queue_attempt, job.attempts ?: 0, job.lastError)
                else -> job.status
            }
            jp.golia.mailrs.ui.AdminRow(
                key = job.id.toString(),
                headline = job.recipient.ifBlank { job.sender },
                detail = detail,
                deletable = false,
            )
        }
        Dmarc -> state.dmarcSources.map { s ->
            jp.golia.mailrs.ui.AdminRow(
                key = "src-${s.sourceIp}",
                headline = s.sourceIp,
                // Passing against total again, and the domains it sent
                // as: a source at 0/500 is either a forwarder or an
                // impostor, and which one depends on the domain.
                detail = Texts.get(R.string.admin_dmarc_source, s.passing, s.total, s.domains.joinToString(", ")),
                deletable = false,
            )
        } + state.dmarc.map { r ->
            jp.golia.mailrs.ui.AdminRow(
                key = r.sid,
                headline = r.orgName.ifBlank { r.sid },
                // Passing against total, because that is what a
                // report is for. A count of rows says nothing about
                // whether anybody's mail was refused.
                detail = Texts.get(R.string.admin_dmarc_report, r.passing, r.total, r.p),
                deletable = false,
            )
        }
        AgentKeys -> state.agentKeys.map { k ->
            jp.golia.mailrs.ui.AdminRow(
                key = k.id.toString(),
                headline = k.name.ifBlank { k.prefix },
                // The prefix and the scopes, because those are what
                // tell two keys apart when one has to be revoked.
                detail = (listOf(k.prefix) + k.scopes).joinToString(" · "),
                deletable = true,
            )
        }
        Allowed -> state.allowedSenders.map {
            jp.golia.mailrs.ui.AdminRow(key = it, headline = it, detail = "", deletable = true)
        }
        Blocked -> state.blockedSenders.map {
            jp.golia.mailrs.ui.AdminRow(key = it, headline = it, detail = "", deletable = true)
        }
        // Not deletable one at a time: the endpoint clears the set,
        // and a delete button that quietly emptied the list would be
        // a different action wearing the same icon.
        Suppressed -> state.suppressed.map {
            jp.golia.mailrs.ui.AdminRow(key = it, headline = it, detail = "", deletable = false)
        }
        Groups -> state.groups.map { g ->
            jp.golia.mailrs.ui.AdminRow(
                key = g.id.toString(),
                headline = g.name,
                // A builtin is cross-domain and cannot be edited
                // away, so saying which is which is the first thing
                // an operator needs from this list.
                detail = listOfNotNull(
                    groupScope(g.isBuiltin, g.domain),
                    g.description.takeIf(String::isNotBlank),
                ).joinToString(" · "),
                deletable = false,
                drillable = true,
            )
        }
        EmailGroups -> state.emailGroups.map { g ->
            jp.golia.mailrs.ui.AdminRow(
                key = g.id.toString(),
                // The address, not the name: mail is sent to the
                // address, and a list keyed on "Support" does not
                // tell an operator what to type.
                headline = g.address.ifBlank { g.name },
                detail = listOfNotNull(
                    g.name.takeIf { it.isNotBlank() && it != g.address },
                    g.description.takeIf(String::isNotBlank),
                ).joinToString(" · "),
                deletable = false,
                drillable = true,
            )
        }
        Audit -> state.audit.map { e ->
            jp.golia.mailrs.ui.AdminRow(
                key = e.id.toString(),
                headline = e.action + " " + e.target,
                detail = listOf(e.actor, jp.golia.mailrs.ui.RowDate.format(e.timestamp))
                    .filter(String::isNotBlank)
                    .joinToString(" · "),
                deletable = false,
            )
        }
    }
}

/** Which recipient line a suggestion belongs to. */
enum class RecipientField { To, Cc, Bcc }

/** A picked file the server does not keep yet: uploading, or refused with the server's reason. */
data class Attached(val uri: android.net.Uri, val filename: String, val size: Long, val refusal: String? = null)

/** How far a one-click unsubscribe has got. */
enum class Unsubscribing { Working, Done, Failed }

/**
 * One account, opened.
 *
 * The three things about an account that are kept somewhere other
 * than the account row: how much it may hold, the sieve script that
 * files its mail, and what is subscribed to its events. All three
 * are read-only here — a sieve script is a program, and a phone
 * keyboard is the wrong place to edit one.
 */
data class AccountDetail(
    val address: String,
    val quotaBytes: Long? = null,
    val sieve: String = "",
    val webhooks: List<Admin.Webhook> = emptyList(),
    val loading: Boolean = true,
)

/**
 * One group, opened.
 *
 * A group is a list with a list inside it, and the inner one is the
 * point: "Support" says nothing, "Support — lihao@golia.jp" is the
 * answer somebody came for. `grants` is only populated for a
 * permission group, where what it allows matters as much as who is
 * in it.
 */
data class AdminDetail(
    val section: AdminSection,
    val id: Long,
    val title: String,
    val members: List<String> = emptyList(),
    val grants: List<String> = emptyList(),
    val loading: Boolean = true,
)

/** A downloaded attachment, waiting for the screen to hand it on. */
data class OpenedFile(val file: java.io.File, val mimeType: String, val filename: String)

/**
 * What a back press closes while Settings is showing.
 *
 * Settings has sub-screens that are not their own [Screen], so
 * `goBack`'s single `Screen.Settings ->` arm was closing the whole
 * thing from inside one of them: opening Mail accounts and pressing
 * back dropped a person all the way out to the mail list, and
 * `closeMailAccounts` was called by nothing at all.
 *
 * A pure function so the rule can be tested; `goBack` reads its comment
 * about two copies of "which screen closes to what" drifting apart, and
 * this is that drift caught in the act.
 */
enum class SettingsBack { MailAccounts, MergedMail, Page, Settings }

fun settingsBack(state: UiState): SettingsBack = when {
    state.mailAccountsOpen -> SettingsBack.MailAccounts
    state.mergedMailOpen -> SettingsBack.MergedMail
    state.settingsPage != null -> SettingsBack.Page
    else -> SettingsBack.Settings
}

/**
 * The password prompt for a change the server asked to confirm.
 * `needsCode` once the server said the account has an authenticator;
 * `message` is the server's answer to the last try.
 */
data class ConfirmPrompt(
    val needsCode: Boolean = false,
    val message: String? = null,
    val busy: Boolean = false,
)

/**
 * The reset-code form: which server and address, whom to ask (null when it
 * was opened without a failed sign-in), and what the last try said.
 */
data class ResetPrompt(
    val server: String,
    val address: String,
    val contact: String? = null,
    val failure: String? = null,
    val busy: Boolean = false,
)

/** A permission group's scope: built in for every domain, or the one it belongs to. */
private fun groupScope(builtin: Boolean, domain: String?): String? = when (builtin) {
    true -> Texts.get(R.string.admin_group_builtin)
    false -> domain
}
