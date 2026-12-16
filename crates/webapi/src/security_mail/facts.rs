use super::{Lang, Reader, duration, relative, when};
use mailrs_auth_guard::alerts::{Alert, Fact, Kind};

pub(super) fn facts(a: &Alert, reader: &Reader, now: u64) -> Vec<(String, String)> {
    let lang = reader.lang;
    let distinct_names = a.kind == Kind::SourceLocked;
    let zh = lang == Lang::Zh;
    let pick = |z: &str, e: &str| match zh {
        true => z.to_string(),
        false => e.to_string(),
    };
    let mins = |m: u64| duration(m * 60, lang);
    let mut out: Vec<(String, String)> = a
        .facts
        .iter()
        .map(|f| match f {
            Fact::Failures { count, minutes } => (
                if distinct_names {
                    pick("失败涉及的登录名数量", "Distinct sign-in names")
                } else {
                    pick("登录失败", "Failed sign-ins")
                },
                match zh {
                    true if distinct_names => format!("{count} 个（{}内）", mins(*minutes)),
                    true => format!("{count} 次（{}内）", mins(*minutes)),
                    false => format!("{count} within {}", mins(*minutes)),
                },
            ),
            Fact::LastAttempt { source, account }
                if !mailrs_auth_guard::login::looks_like_address(account) =>
            {
                (
                    pick("最后一次尝试", "Last attempt"),
                    match zh {
                        true => format!("来自 {source}，登录名不符合邮箱地址格式，已隐藏"),
                        false => format!(
                            "from {source}, sign-in name hidden because it was not an email address"
                        ),
                    },
                )
            }
            Fact::LastAttempt { source, account } => (
                pick("最后一次尝试", "Last attempt"),
                match zh {
                    true => format!("来自 {source}，登录名 {account}"),
                    false => format!("from {source}, as {account}"),
                },
            ),
            Fact::LockedFor { minutes } => {
                (pick("限制时长", "Restriction duration"), mins(*minutes))
            }
            Fact::Networks { list, minutes } => (
                pick("登录的网络", "Networks"),
                match zh {
                    true => format!("{}（{}内）", list.join("、"), mins(*minutes)),
                    false => format!("{} (within {})", list.join(", "), mins(*minutes)),
                },
            ),
            Fact::IssuedBy { actor } => (pick("签发人", "Issued by"), actor.clone()),
            Fact::ValidUntil { at } => (pick("有效期至", "Valid until"), when(*at, reader, now)),
            Fact::Session {
                prefix,
                source,
                failures,
            } => (
                pick("这次登录", "The sign-in"),
                match zh {
                    true => format!("编号 {prefix}…，来自 {source}，密码确认输错 {failures} 次"),
                    false => format!(
                        "id {prefix}…, from {source}, {failures} failed password confirmations"
                    ),
                },
            ),
            Fact::SendLimit { count, limit } => (
                pick("一小时内发给", "Sent in an hour"),
                match zh {
                    true => format!("{count} 位收件人（上限 {limit}）"),
                    false => format!("{count} recipients (limit {limit})"),
                },
            ),
            Fact::FailureLimit { count, limit } => (
                pick("一小时内退信", "Bounced in an hour"),
                match zh {
                    true => format!("{count} 封（上限 {limit}）"),
                    false => format!("{count} messages (limit {limit})"),
                },
            ),
            Fact::PausedSince { at } => {
                (pick("暂停开始于", "Paused since"), when(*at, reader, now))
            }
            Fact::Discarded { count } => (
                pick("已丢弃", "Discarded"),
                match zh {
                    true => format!("{count} 封扣下太久的邮件，已给发件人退信"),
                    false => format!(
                        "{count} held messages past the queue's lifetime; their senders were told"
                    ),
                },
            ),
            Fact::NoBackupFor { hours } => (
                pick("上次成功备份", "Last good backup"),
                relative(-((*hours * 3600) as i64), lang),
            ),
            Fact::Complaints { reporter, limit } => (
                pick("投诉来自", "Complaints from"),
                match zh {
                    true => format!("{reporter}，每天处理上限 {limit} 条"),
                    false => format!("{reporter}, {limit} a day are acted on"),
                },
            ),
            Fact::LatestComplaint { address } => (
                pick("最近一条投诉的人", "Latest complaint from"),
                address.clone(),
            ),
            Fact::DaySendLimit { count, limit } => (
                pick("当天（UTC）发给", "Sent today (UTC)"),
                match zh {
                    true => format!("{count} 位收件人（上限 {limit}）"),
                    false => format!("{count} recipients (limit {limit})"),
                },
            ),
            Fact::BounceRate {
                bounced,
                sent,
                limit_percent,
            } => (
                pick("当天退信", "Bounced today"),
                match zh {
                    true => format!("{sent} 位收件人中 {bounced} 位（上限 {limit_percent}%）"),
                    false => format!("{bounced} of {sent} recipients (limit {limit_percent}%)"),
                },
            ),
            Fact::ComplaintRate {
                complaints,
                sent,
                limit_per_mille,
            } => (
                pick("当天投诉", "Complaints today"),
                match zh {
                    true => format!(
                        "发给 {sent} 位收件人，{complaints} 条投诉（上限千分之 {limit_per_mille}）"
                    ),
                    false => format!(
                        "{complaints} for {sent} recipients (limit {limit_per_mille} per thousand)"
                    ),
                },
            ),
            Fact::RemoteRefusal { host, reply } => (
                pick("对方的回复", "Their reply"),
                format!("{host}: {reply}"),
            ),
            Fact::Listed { address, zone } => (pick("名单", "List"), format!("{address} @ {zone}")),
            Fact::Note { text } => (pick("系统记录", "System note"), text.clone()),
        })
        .collect();
    // queued before facts were recorded: the English line is all there is
    if out.is_empty() && !a.detail.is_empty() && !a.detail.contains(" chars, not an address>") {
        out.push((pick("详情", "Details"), a.detail.clone()));
    }
    out
}
