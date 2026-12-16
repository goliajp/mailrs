//! What each kind of alert says: a headline, how urgent it is, what it
//! means for someone who did not design the login guard, and what to do.

use mailrs_auth_guard::alerts::{Alert, Fact, Kind};

use super::Lang;

/// How urgent an alert is, in the order a reader should see them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Act,
    Check,
    Note,
}

impl Level {
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Level::Act, Lang::Zh) => "需要处理",
            (Level::Check, Lang::Zh) => "请留意",
            (Level::Note, Lang::Zh) => "知悉即可",
            (Level::Act, Lang::En) => "Action needed",
            (Level::Check, Lang::En) => "Worth a look",
            (Level::Note, Lang::En) => "For your information",
        }
    }
}

/// The words for one alert.
pub struct Copy {
    pub level: Level,
    pub title: String,
    pub meaning: String,
    pub steps: Vec<String>,
    /// A page of the admin console that shows more, and its button text.
    pub link: Option<(String, &'static str)>,
}

fn issuer(a: &Alert) -> Option<&str> {
    a.facts.iter().find_map(|f| match f {
        Fact::IssuedBy { actor } if !actor.trim().is_empty() => Some(actor.as_str()),
        _ => None,
    })
}

fn sign_ins(lang: Lang, query: &str) -> Option<(String, &'static str)> {
    let label = match lang {
        Lang::Zh => "查看登录记录",
        Lang::En => "Open sign-in records",
    };
    Some((format!("/admin/sign-ins{query}"), label))
}

pub fn copy(a: &Alert, lang: Lang) -> Copy {
    let s = a.subject.as_str();
    let account = if mailrs_auth_guard::login::looks_like_address(s) {
        format!("?account={}", urlencode(s))
    } else {
        String::new()
    };
    match lang {
        Lang::Zh => zh(a, s, &account),
        Lang::En => en(a, s, &account),
    }
}

fn zh(a: &Alert, s: &str, account: &str) -> Copy {
    let v = |x: &[&str]| x.iter().map(|t| t.to_string()).collect();
    match a.kind {
        Kind::AccountLocked => Copy {
            level: Level::Check,
            title: format!("使用 {s} 登录多次失败"),
            meaning: "这个登录名的失败次数已达上限。如果它对应本地邮箱，限制期间使用密码登录网页还需额外验证。已登录的会话可以继续使用。".into(),
            steps: v(&["先核对邮箱是否存在，再查看登录来源和时间，排查是否有设备仍在使用旧密码。"]),
            link: sign_ins(Lang::Zh, account),
        },
        Kind::SourceLocked => Copy {
            level: Level::Note,
            title: format!("来自 {s} 的密码登录已受限"),
            meaning: "这个 IP 地址尝试了多个不同的登录名，失败次数已达上限。系统已暂时限制来自该地址的密码登录。".into(),
            steps: v(&["如果多台设备共用这个 IP 地址，请在登录记录里核对失败的来源和登录名。"]),
            link: sign_ins(Lang::Zh, &format!("?source={}", urlencode(s))),
        },
        Kind::GlobalLocked => Copy {
            level: Level::Act,
            title: "整台服务器登录失败太多，已限制近期失败过的陌生地址登录".into(),
            meaning: "全站登录失败次数已达上限。系统会暂时限制近期登录失败的陌生来源，其他来源仍可正常登录。".into(),
            steps: v(&[
                "看一下登录记录，确认是不是集中的攻击、针对的是哪些账号。",
                "如果有人反映登录不了，请他用平时用的设备登录，或者过一会儿再试。",
            ]),
            link: sign_ins(Lang::Zh, ""),
        },
        Kind::ManyNetworks => Copy {
            level: Level::Act,
            title: if account.is_empty() {
                "短时间内有多个网络登录成功".into()
            } else {
                format!("{s} 短时间内从多个网络登录成功")
            },
            meaning: "系统在短时间内记录到来自多个网络的成功登录。请核对登录时间和网络，确认是否由同一个人切换设备或网络所致。".into(),
            steps: v(&[
                "直接问账号的主人，这些登录是不是他自己。",
                "如果不是，在管理后台对这个账号做「账号被盗」重置：换密码、结束所有登录、吊销它的 agent key。",
            ]),
            link: sign_ins(Lang::Zh, account),
        },
        Kind::SessionEndedAfterFailedConfirmations => Copy {
            level: Level::Check,
            title: format!("{s} 的一个登录被强制结束了"),
            meaning: "有人用着这个账号已经登录的页面，在做敏感操作前需要再输一次密码，但连续输错了。系统已经结束了这次登录。用着它的人可能不是账号的主人。".into(),
            steps: v(&[
                "问账号的主人是不是自己输错了。",
                "如果不是，对这个账号做「账号被盗」重置。",
            ]),
            link: sign_ins(Lang::Zh, account),
        },
        Kind::ResetCodeIssued => Copy {
            level: Level::Note,
            title: match issuer(a) {
                Some(actor) => format!("{actor} 给 {s} 签发了一个重置码"),
                None => format!("{s} 的重置码已签发"),
            },
            meaning: "拿到重置码的人可以给这个账号设一个新密码。每签发一个都会发这封通知，方便你确认是不是你们安排的。".into(),
            steps: v(&[
                "如果是你们安排的，不需要处理。",
                "如果不是，马上联系签发人确认；确认不了，就对签发人的账号做「账号被盗」重置。",
            ]),
            link: None,
        },
        Kind::OutboundPaused => Copy {
            level: Level::Act,
            title: format!("{s} 的外发邮件已暂停"),
            meaning: "这个账号发出的邮件、退信或收到的投诉超过了上限（一小时或一天的发信数、一小时的退信数、当天的退信率或投诉率），系统已经暂停它往外发信。之后它发的邮件会先扣下，不会发出去。常见原因是账号被盗用来发垃圾邮件，或者批量发信的设置有误。暂停期间每天提醒一次。".into(),
            steps: v(&[
                "先确认这些邮件是不是账号的主人自己发的。",
                "确认没问题后，在「管理 → 队列 → 已暂停的发件人」里恢复，可以选择把扣下的邮件继续发出。",
                "如果是被盗用，先对这个账号做「账号被盗」重置，再恢复并选择丢弃扣下的邮件。",
            ]),
            link: Some(("/admin/queues".into(), "打开已暂停的发件人")),
        },
        Kind::BackupFailed => Copy {
            level: Level::Act,
            title: format!("{s} 的备份没有成功"),
            meaning: "每天的自动备份失败了。修好之前，新收到的邮件和改过的设置都没有备份。".into(),
            steps: v(&[
                "在服务器上看备份容器的日志：docker logs mailrs-backup",
                "修好以后，等下一次自动备份成功，会不再提醒。",
            ]),
            link: None,
        },
        Kind::AuditChainBroken => Copy {
            level: Level::Act,
            title: format!("{s} 的审计日志校验没有通过"),
            meaning: "每天的审计日志校验发现，有记录在写入之后被改过、删掉或插入，或者和保存在服务器外的副本对不上，或者副本没能写出。审计日志是管理操作的唯一记录，这通常意味着有人动过存储。".into(),
            steps: v(&[
                "看下面的详情：写着从哪一条开始对不上、原因是什么。",
                "用服务器外保存的副本核对那一段时间的管理操作，查清是谁、什么时候改的。",
                "如果是副本没能写出，检查 MAILRS_AUDIT_REPLICA_DIR 指向的目录是否存在、可写。",
            ]),
            link: Some(("/admin/audit-log".into(), "打开审计日志")),
        },
        Kind::ComplaintLimit => Copy {
            level: Level::Check,
            title: format!("{s} 今天转来的投诉超过了上限"),
            meaning: "收件人在他们的邮箱里把我们的信标记为垃圾邮件，邮件服务商会把这些投诉转给我们，我们会自动不再给投诉的人发信。今天这个服务商的投诉超过了每天处理的上限，后面的投诉只记录、不再自动处理。".into(),
            steps: v(&[
                "看一下最近谁在大量发信，是否有收件人不想收的群发。",
                "如果是正常的业务邮件，考虑在信里把退订做得更明显。",
            ]),
            link: None,
        },
        Kind::EgressRefused => Copy {
            level: Level::Check,
            title: format!("{s} 拒收了我们的信，理由提到黑名单或发信地址的信誉"),
            meaning: "对方的邮件服务器拒收时说明了原因，里面提到了黑名单或我们发信地址的信誉。发往这家的信可能大量被拒，直到对方解除。".into(),
            steps: v(&[
                "看下面对方的原话，里面一般写了是哪个名单、怎么申请解除。",
                "看最近有没有账号大量发信或被投诉；有的话先处理那个账号，再去申请解除。",
            ]),
            link: Some(("/admin/queues".into(), "打开队列")),
        },
        Kind::EgressListed => Copy {
            level: Level::Check,
            title: format!("我们的发信地址 {s} 上了黑名单"),
            meaning: "每天的黑名单自查发现我们的一个发信地址在某个名单上。用这个名单的收件方会拒收或把我们的信放进垃圾箱。只靠这一条不会暂停任何人发信。".into(),
            steps: v(&[
                "到这个名单的网站查列入原因和解除方法。",
                "看最近有没有账号大量发信、退信或被投诉；有的话先处理那个账号，再申请解除。",
            ]),
            link: None,
        },
    }
}

fn en(a: &Alert, s: &str, account: &str) -> Copy {
    let v = |x: &[&str]| x.iter().map(|t| t.to_string()).collect();
    match a.kind {
        Kind::AccountLocked => Copy {
            level: Level::Check,
            title: format!("Repeated failed sign-ins using {s}"),
            meaning: "This sign-in name reached the failure limit. If it belongs to a local mailbox, web password sign-ins temporarily require extra verification. Existing sessions continue to work.".into(),
            steps: v(&["Check whether the mailbox exists, then review the sources and times for devices using an old password."]),
            link: sign_ins(Lang::En, account),
        },
        Kind::SourceLocked => Copy {
            level: Level::Note,
            title: format!("Password sign-ins from {s} are temporarily restricted"),
            meaning: "This IP address reached the failure limit across distinct sign-in names. Password sign-ins from this address are temporarily restricted.".into(),
            steps: v(&["If several devices share this IP address, review the failed attempts and sign-in names."]),
            link: sign_ins(Lang::En, &format!("?source={}", urlencode(s))),
        },
        Kind::GlobalLocked => Copy {
            level: Level::Act,
            title: "Server-wide sign-in failure limit reached".into(),
            meaning: "Server-wide sign-in failures reached the limit. Unfamiliar sources with recent failures are temporarily throttled. Other sources can still sign in.".into(),
            steps: v(&[
                "Check the sign-in records for an attack and the accounts it targets.",
                "If someone cannot sign in, ask them to use their usual device or try again later.",
            ]),
            link: sign_ins(Lang::En, ""),
        },
        Kind::ManyNetworks => Copy {
            level: Level::Act,
            title: if account.is_empty() {
                "Successful sign-ins from several networks".into()
            } else {
                format!("{s} signed in from several networks within minutes")
            },
            meaning: "Several networks recorded successful sign-ins in a short period. Check whether the user switched devices or networks.".into(),
            steps: v(&[
                "Ask the owner whether these sign-ins were theirs.",
                "If not, use the compromised-account reset in the admin console: new password, every sign-in ended, agent keys revoked.",
            ]),
            link: sign_ins(Lang::En, account),
        },
        Kind::SessionEndedAfterFailedConfirmations => Copy {
            level: Level::Check,
            title: format!("A sign-in of {s} was ended"),
            meaning: "Someone using this account's signed-in page had to enter the password again before a sensitive change, and got it wrong repeatedly. The sign-in was ended; whoever held it may not be the owner.".into(),
            steps: v(&[
                "Ask the owner whether it was them.",
                "If not, use the compromised-account reset on this account.",
            ]),
            link: sign_ins(Lang::En, account),
        },
        Kind::ResetCodeIssued => Copy {
            level: Level::Note,
            title: match issuer(a) {
                Some(actor) => format!("{actor} issued a reset code for {s}"),
                None => format!("A reset code was issued for {s}"),
            },
            meaning: "Whoever holds a reset code can set a new password on this account. Every code issued is reported, so you can tell whether it was planned.".into(),
            steps: v(&[
                "If you arranged it, nothing needs doing.",
                "If not, contact the issuer at once; if that fails, use the compromised-account reset on the issuer's account.",
            ]),
            link: None,
        },
        Kind::OutboundPaused => Copy {
            level: Level::Act,
            title: format!("Outbound mail from {s} is paused"),
            meaning: "This account went over a limit — recipients in an hour or a day, bounces in an hour, or today's bounce or complaint rate — so its outbound mail is paused: what it sends now is held, not delivered. Usually the account was taken over to send spam, or a bulk mailing was misconfigured. You are reminded daily while it lasts.".into(),
            steps: v(&[
                "Check whether the owner sent this mail.",
                "If all is well, resume it under Admin → Queues → Paused senders, and choose to send the held mail.",
                "If the account was taken over, reset it as compromised first, then resume and discard the held mail.",
            ]),
            link: Some(("/admin/queues".into(), "Open paused senders")),
        },
        Kind::BackupFailed => Copy {
            level: Level::Act,
            title: format!("Backup of {s} failed"),
            meaning: "The daily backup did not succeed. Until it does, new mail and changed settings are not backed up.".into(),
            steps: v(&[
                "On the server, read the backup container's log: docker logs mailrs-backup",
                "Once fixed, the reminders stop with the next successful backup.",
            ]),
            link: None,
        },
        Kind::AuditChainBroken => Copy {
            level: Level::Act,
            title: format!("The audit log of {s} failed its check"),
            meaning: "The daily check of the audit log found a record changed, removed or added after it was written, or the log disagreeing with the copy kept off the server, or that copy could not be written. The audit log is the only record of admin actions, so this usually means someone touched the store.".into(),
            steps: v(&[
                "Read the details below: they say from which record it disagrees, and why.",
                "Compare that period with the copy kept off the server to find who changed what, and when.",
                "If the copy could not be written, check that the directory MAILRS_AUDIT_REPLICA_DIR names exists and is writable.",
            ]),
            link: Some(("/admin/audit-log".into(), "Open the audit log")),
        },
        Kind::ComplaintLimit => Copy {
            level: Level::Check,
            title: format!("{s} sent more complaints today than are handled"),
            meaning: "When recipients mark our mail as spam, their provider forwards the complaint and we stop mailing them. This provider passed today's limit; further complaints are recorded but not acted on.".into(),
            steps: v(&[
                "Check who has been sending a lot, and whether anyone sent mail its recipients did not want.",
                "If it is ordinary business mail, make unsubscribing easier to find.",
            ]),
            link: None,
        },
        Kind::EgressRefused => Copy {
            level: Level::Check,
            title: format!("{s} refused our mail, citing a blocklist or our address's reputation"),
            meaning: "The receiving server gave a reason for refusing our mail, and it names a blocklist or the reputation of our sending address. Mail to this provider may keep being refused until they lift it.".into(),
            steps: v(&[
                "Read their reply below; it usually names the list and how to ask for removal.",
                "Check whether any account has been sending a lot or drawing complaints; deal with it first, then ask for removal.",
            ]),
            link: Some(("/admin/queues".into(), "Open queues")),
        },
        Kind::EgressListed => Copy {
            level: Level::Check,
            title: format!("Our sending address {s} is on a blocklist"),
            meaning: "The daily blocklist check found one of our sending addresses on a list. Receivers that use it will refuse our mail or file it as spam. This alone pauses nobody.".into(),
            steps: v(&[
                "Look the address up on the list's site for the reason and how to be removed.",
                "Check whether any account has been sending, bouncing or drawing complaints; deal with it first, then ask for removal.",
            ]),
            link: None,
        },
    }
}

/// Percent-encode a query value.
fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
