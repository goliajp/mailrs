//! What each alert says, in English and Chinese: a title, what it means,
//! and the first thing to do. The title and the first step are also in
//! Japanese, for the admin page.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Text {
    pub title_en: &'static str,
    pub title_zh: &'static str,
    pub title_ja: &'static str,
    pub meaning_en: &'static str,
    pub meaning_zh: &'static str,
    pub step_en: &'static str,
    pub step_zh: &'static str,
    pub step_ja: &'static str,
}

pub const QUARANTINED: Text = Text {
    title_en: "Mail was quarantined",
    title_zh: "有信被隔离",
    title_ja: "メールが隔離されました",
    meaning_en: "A spool file stopped the core three times in a row and was set aside so other mail keeps arriving. It has not been delivered.",
    meaning_zh: "有一封信连续三次让核心进程在投递时退出，已被挪到隔离区，其他信照常投递。这封信还没有投递。",
    step_en: "Read the quarantine record (envelope only). Confirm the build that crashed on it is fixed, then move the file back to incoming/new/ by hand. Do not retry it on an unfixed build.",
    step_zh: "看隔离记录（只有信封信息）。确认引起崩溃的版本已修好，再由人把文件挪回 incoming/new/。不要在没修好的版本上重投。",
    step_ja: "隔離記録（エンベロープ情報のみ）を確認します。クラッシュの原因となったビルドが修正済みであることを確かめてから、人の手でファイルを incoming/new/ に戻します。修正前のビルドで再投入しないでください",
};

pub const MISSING_FILES: Text = Text {
    title_en: "A message file cannot be read",
    title_zh: "有邮件的原文文件读不到",
    title_ja: "メール本文のファイルを読めません",
    meaning_en: "The weekly check found a message row in fastcore whose maildir file cannot be read, so the message cannot be opened. The check only reads; nothing was moved or deleted.",
    meaning_zh: "每周检查发现 fastcore 里有一条邮件记录，它在 maildir 里的原文文件读不到，这封信打不开。检查只读，没有挪动或删除任何东西。",
    step_en: "Look for the file under the user's maildir by its blob_ref (new/, cur/, with or without flags) and in the backups. Restore it if found; the next check drops the record once it reads. If it cannot be found, delete the conversation in the web app: deleting removes the row first and a missing file does not fail it, so the next check drops the record.",
    step_zh: "按 blob_ref 在该用户的 maildir（new/、cur/，带不带标记后缀都要找）和备份里找这个文件，找到就放回去；下一次检查读到文件后会删掉这条记录。找不到就在网页上删掉这个会话：删除时先删记录，文件不存在不算失败，下一次检查就不会再报。",
    step_ja: "blob_ref を手がかりに、そのユーザーの maildir（new/ と cur/、フラグ付きの名前も含む）とバックアップでファイルを探します。見つかれば戻してください。次回の検査で読めればこの記録は消えます。見つからない場合は Web でその会話を削除してください。削除は先に記録を消し、ファイルがなくても失敗しないため、次回の検査で報告されなくなります",
};

pub const UNRESOLVED: Text = Text {
    title_en: "Mail is awaiting delivery recovery",
    title_zh: "有邮件等待恢复投递",
    title_ja: "再配信が必要なメールがあります",
    meaning_en: "Mailrs retained mail that still had outstanding recipients after a week.",
    meaning_zh: "部分邮件经过一周仍有收件人未能收到，原信已保留。",
    step_en: "Check the core log for the unresolved recipient. Repair delivery, then move the file from unresolved/ to incoming/new/ with its original name and keep its attempts/ record.",
    step_zh: "在核心日志中查找未收到邮件的地址。修复投递问题后，将 unresolved/ 中的原信按原文件名移回 incoming/new/，保留 attempts/ 中的投递记录。",
    step_ja: "コアのログで未配信の宛先を確認します。原因を解消したら、attempts/ の配信記録を残したまま、unresolved/ のファイルを元の名前で incoming/new/ に戻してください。",
};

pub const CORE_MEMORY: Text = Text {
    title_en: "Core memory is high",
    title_zh: "核心内存高",
    title_ja: "コアのメモリ使用量が高い",
    meaning_en: "fastcore uses 85% or more of its container memory limit.",
    meaning_zh: "fastcore 用掉了容器内存上限的 85% 以上。",
    step_en: "Check whether a re-judge or backfill is running. If it keeps rising, plan a restart in a quiet hour and review mem_limit.",
    step_zh: "看是不是在跑重判或回填；持续上涨时准备在安静时段重启，并检查 mem_limit。",
    step_ja: "再判定やバックフィルが走っていないか確認します。上がり続ける場合は空いている時間帯の再起動を計画し、mem_limit を見直します",
};

pub const KEVY_MEMORY: Text = Text {
    title_en: "kevy-server memory is high",
    title_zh: "kevy-server 内存高",
    title_ja: "kevy-server のメモリ使用量が高い",
    meaning_en: "kevy-server's resident memory is 85% or more of MAILRS_KEVY_SERVER_MEMORY_LIMIT.",
    meaning_zh: "kevy-server 的常驻内存达到 MAILRS_KEVY_SERVER_MEMORY_LIMIT 的 85% 以上。",
    step_en: "Find which key family is growing. Do not restart kevy-server on a whim: read the BGREWRITEAOF note above it in the compose file first.",
    step_zh: "看哪一族键在涨；不要直接重启 kevy-server（先读 compose 里它上方关于 BGREWRITEAOF 的注释）。",
    step_ja: "どのキー群が増えているかを調べます。kevy-server を安易に再起動しないでください（先に compose ファイルの BGREWRITEAOF に関する注記を読みます）",
};

pub const NO_QUOTA: Text = Text {
    title_en: "Accounts without a quota",
    title_zh: "有账号没设限额",
    title_ja: "容量制限のないアカウントがある",
    meaning_en: "Some accounts have no storage limit, so nothing stops one of them from filling the data volume.",
    meaning_zh: "有账号没有设存储限额，其中任何一个都可能把数据卷写满。",
    step_en: "Set a limit on these accounts.",
    step_zh: "给这些账号设限额。",
    step_ja: "これらのアカウントに容量制限を設定します",
};

pub const QUOTA_80: Text = Text {
    title_en: "Accounts over 80% of their quota",
    title_zh: "账号用量超过 80%",
    title_ja: "容量の 80% を超えたアカウントがある",
    meaning_en: "At least one account has used 80% or more of its storage limit; mail to it will be refused once it is full.",
    meaning_zh: "至少有一个账号用掉了限额的 80% 以上；满了以后发给它的信会被拒收。",
    step_en: "Tell the user to clean up, or raise the limit.",
    step_zh: "通知用户清理，或者调高限额。",
    step_ja: "利用者に整理を依頼するか、容量制限を引き上げます",
};

pub const NEW_DOMAINS: Text = Text {
    title_en: "Burst of newly seen sender domains",
    title_zh: "新域名突增",
    title_ja: "初めて見る送信ドメインが急増",
    meaning_en: "More sender domains than usual were seen for the first time in the last 24 hours.",
    meaning_zh: "过去 24 小时里第一次见到的发信域名比平时多。",
    step_en: "Check for a batch of look-alike domains.",
    step_zh: "看是否有成批的仿冒域名。",
    step_ja: "なりすましドメインがまとめて現れていないか確認します",
};

pub const VOLUME: Text = Text {
    title_en: "Data volume is running out of space",
    title_zh: "数据卷剩余空间少",
    title_ja: "データボリュームの空き容量が少ない",
    meaning_en: "The mailrs-data volume has less than 10 GB free (critical under 2 GB).",
    meaning_zh: "mailrs-data 卷剩余空间不到 10 GB（不到 2 GB 为 critical）。",
    step_en: "Find whether maildir, kevy or the spool is growing. Before the space runs out the receiver should start refusing mail temporarily.",
    step_zh: "看 maildir、kevy、spool 哪个在涨；空间耗尽前 receiver 应开始临时拒收。",
    step_ja: "maildir、kevy、spool のどれが増えているかを調べます。容量が尽きる前に receiver は一時的に受信を拒否し始めるはずです",
};

pub const FRAUD_HITS: Text = Text {
    title_en: "Fraud rule counts cannot be read",
    title_zh: "读不到诈骗规则的命中计数",
    title_ja: "詐欺ルールのヒット数を読み取れない",
    meaning_en: "webapi answers, but its fraud_hits block (hits per enforced fraud rule, today and over 30 days) is missing, null or older than 15 minutes, so a rule firing too often or never cannot be seen.",
    meaning_zh: "webapi 有回答，但其中的 fraud_hits（每条生效诈骗规则今天和 30 天的命中数）缺失、为 null 或已超过 15 分钟没更新，规则命中过多或从不命中都看不出来。",
    step_en: "Check whether webapi can read kevy-server and whether the receiver is writing its daily fraud counters.",
    step_zh: "看 webapi 能不能读 kevy-server，以及 receiver 有没有在写每天的诈骗命中计数。",
    step_ja: "webapi が kevy-server を読めるか、receiver が日ごとの詐欺ヒット数を書き込んでいるかを確認します",
};

pub const SEND_LIMIT: Text = Text {
    title_en: "An account reached its daily send limit",
    title_zh: "有账号达到了每天的发信上限",
    title_ja: "1 日の送信上限に達したアカウントがある",
    meaning_en: "In the last 24 hours at least one message was refused because its account had already sent its limit of messages or recipients in 24 hours (default 2000 messages, 10000 recipients). The sender got 429 or an SMTP 451 and nothing was queued.",
    meaning_zh: "最近 24 小时里至少有一封信被拒，因为发信账号 24 小时内的封数或收件人数已到上限（默认 2000 封、10000 个收件人）。发信方收到了 429 或 SMTP 451，信没有进队列。",
    step_en: "Ask the account's owner whether the volume is expected. If it is, raise the account's limit on the host with `mailrs-webapi send-limit set`; if not, check whether the account is compromised.",
    step_zh: "问账号主人这个发信量是否正常。正常就在宿主机上用 `mailrs-webapi send-limit set` 调高这个账号的上限；不正常就查账号是不是被盗了。",
    step_ja: "アカウントの持ち主にこの送信量が想定どおりか確認します。想定どおりならホストで `mailrs-webapi send-limit set` を使い上限を上げ、そうでなければアカウントの乗っ取りを疑います",
};

pub const SPOOL_STALLED: Text = Text {
    title_en: "The spool is not moving",
    title_zh: "spool 不再推进",
    title_ja: "spool が進んでいない",
    meaning_en: "The oldest waiting spool file is over 5 minutes old and the drain has delivered nothing for 5 minutes. No new mail reaches any mailbox.",
    meaning_zh: "最老的待投信超过 5 分钟，而且 5 分钟里一封都没投出去。所有新信都进不了信箱。",
    step_en: "Look in fastcore's log for the file the drain stopped at, and whether the quarantine count is rising.",
    step_zh: "看 fastcore 日志里 drain 停在哪封信、隔离数是否在涨。",
    step_ja: "fastcore のログで drain がどのファイルで止まっているか、隔離数が増えていないかを確認します",
};

pub const SET_ASIDE: Text = Text {
    title_en: "Work was set aside",
    title_zh: "有被搁置的工作",
    title_ja: "保留された作業がある",
    meaning_en: "A background loop gave up on items after the process died on them each time.",
    meaning_zh: "后台循环在某些条目上每次都让进程退出，已经放弃处理它们。",
    step_en: "Follow the notes of the feature named in the object (attachment text, fraud backfill or the sender).",
    step_zh: "按对象里写的功能（附件文字、诈骗回填或发信）的说明处理。",
    step_ja: "対象に書かれた機能（添付ファイルの文字、詐欺の再判定、送信）の説明に従って対応します",
};

pub const PARSING: Text = Text {
    title_en: "Parse failures are rising",
    title_zh: "解析失败增多",
    title_ja: "解析の失敗が増えている",
    meaning_en: "A process's parse workers failed on 20 or more messages in an hour, or a worker has been held back for over 5 minutes after dying repeatedly.",
    meaning_zh: "某个进程的解析 worker 一小时内失败 20 次以上，或者有 worker 因为反复死掉被暂停超过 5 分钟。",
    step_en: "See in `failures` which parser and which way it died. If one message keeps failing, find that message.",
    step_zh: "看 failures 里是哪个解析器、哪种死法；同一封信反复失败时找出这封信。",
    step_ja: "failures でどのパーサーがどのように落ちたかを確認します。同じメールで繰り返し失敗する場合はそのメールを特定します",
};

pub const CRASH_LOOP: Text = Text {
    title_en: "A process is restarting in a loop",
    title_zh: "进程循环崩溃",
    title_ja: "プロセスが再起動を繰り返している",
    meaning_en: "The process started 3 or more times in 15 minutes (counting starts only its counter shows), or it started and has not said it is ready.",
    meaning_zh: "这个进程 15 分钟内启动了 3 次以上（含只从启动计数补出来的启动），或者启动后一直没有就绪。",
    step_en: "Read its last log lines and any panic line. If it is running out of memory, mem_limit is deployment configuration and a person changes it. Do not add restarts on top.",
    step_zh: "看这个进程最后的日志行和 panic 行；内存超限时改 mem_limit 是部署配置，要人改。不要再叠加重启。",
    step_ja: "そのプロセスの最後のログ行と panic の行を確認します。メモリ不足なら mem_limit はデプロイ設定なので人が変更します。再起動を重ねないでください",
};

pub const DAMAGED: Text = Text {
    title_en: "The core's store came up damaged",
    title_zh: "内嵌库启动报告损坏",
    title_ja: "コアの内蔵ストアが破損と報告",
    meaning_en: "fastcore's boot replay reported DAMAGED: it is serving fewer keys than its files held.",
    meaning_zh: "fastcore 启动 replay 报告 DAMAGED：它提供的键比文件里的少。",
    step_en: "Do NOT restart it. Recover by hand following the kevy AOF damage procedure.",
    step_zh: "不要重启。按 kevy AOF 损坏的恢复步骤由人处理。",
    step_ja: "再起動しないでください。kevy AOF 破損の復旧手順に従って人が対応します",
};

pub const VERSIONS: Text = Text {
    title_en: "Processes run different builds",
    title_zh: "各进程版本不一致",
    title_ja: "プロセスごとにビルドが異なる",
    meaning_en: "Outside an upgrade, at least one process reports a version or commit different from the others.",
    meaning_zh: "不在升级过程中，而有进程报告的版本或 commit 和其他进程不同。",
    step_en: "Check the binary each container actually runs. Image tags are not proof (2026-07-15).",
    step_zh: "核对每个容器实际跑的二进制；镜像 tag 不可信（2026-07-15 事故）。",
    step_ja: "各コンテナが実際に動かしているバイナリを確認します。イメージのタグは当てになりません（2026-07-15 の事故）",
};

pub const OUTBOUND_STUCK: Text = Text {
    title_en: "Outbound mail is stuck",
    title_zh: "出站卡住",
    title_ja: "送信が止まっている",
    meaning_en: "Jobs are waiting and the sender has not taken one for 10 minutes, or the oldest waiting job is over an hour old.",
    meaning_zh: "有任务在等，而 sender 10 分钟没取过任务；或者最老的待发任务超过 1 小时。",
    step_en: "Check whether the sender is alive and whether every job is in backoff; read the remote refusals.",
    step_zh: "看 sender 是否活着、是否所有任务都在退避；看对方拒收的回复。",
    step_ja: "sender が動いているか、すべてのジョブが待機中でないかを確認し、相手サーバーの拒否応答を読みます",
};

pub const CHANNEL: Text = Text {
    title_en: "A notification channel is failing",
    title_zh: "通知渠道失败",
    title_ja: "通知チャネルが失敗している",
    meaning_en: "Three sends in a row on this channel failed; this notice comes through the other channels.",
    meaning_zh: "这个渠道连续 3 次发送失败；这条通知经其他渠道发出。",
    step_en: "Check the channel's configuration and the service it sends to.",
    step_zh: "检查这个渠道的配置和对方服务。",
    step_ja: "このチャネルの設定と送信先のサービスを確認します",
};

pub const UNWATCHED: Text = Text {
    title_en: "Nothing outside watches the ops daemon",
    title_zh: "运维进程没有外部看护",
    title_ja: "運用デーモンを外部から見守るものがない",
    meaning_en: "Neither MAILRS_OPS_HEARTBEAT_URL nor MAILRS_OPS_EXTERNAL_WATCH is set, so if this daemon or the whole host stops, nobody is told.",
    meaning_zh: "MAILRS_OPS_HEARTBEAT_URL 和 MAILRS_OPS_EXTERNAL_WATCH 都没有配；这个守护进程或者整台机器停了，没有人会知道。",
    step_en: "Configure an external \"alert when silent\" check URL, or set MAILRS_OPS_EXTERNAL_WATCH to the id of an outside watch on /api/health's ops_daemon.",
    step_zh: "配一个外部的「到时间没收到就报警」的检查地址；或者外部已有检查 /api/health 里 ops_daemon 的 watch 时，把它的 id 配给 MAILRS_OPS_EXTERNAL_WATCH。",
    step_ja: "外部の「一定時間届かなければ通知する」チェックの URL を設定します",
};

pub const MAINTENANCE_LONG: Text = Text {
    title_en: "Maintenance has been on too long",
    title_zh: "维护状态开得太久",
    title_ja: "メンテナンス状態が長く続いている",
    meaning_en: "One stretch of maintenance has been open for more than the configured hours. While it is on, notifications are held back.",
    meaning_zh: "一次维护状态累计开着超过了设定的小时数。维护期间通知都被压住。",
    step_en: "Confirm someone is still working on it; if not, end maintenance.",
    step_zh: "确认还有没有人在处理；没有就结束维护状态。",
    step_ja: "まだ誰かが作業しているか確認し、いなければメンテナンスを終了します",
};

pub const SOURCE: Text = Text {
    title_en: "Cannot read a source",
    title_zh: "读不到一个来源",
    title_ja: "情報源を読み取れない",
    meaning_en: "The daemon has not been able to read this source for the unknown wait. Its rules are unknown, not ok.",
    meaning_zh: "守护进程在等待时间里一直读不到这个来源；它下面的规则是「未知」，不是正常。",
    step_en: "Check whether the process is running and reachable from the ops container; for a process that pushes reports, check its MAILRS_OPS_URL and key.",
    step_zh: "看这个进程是否在运行、从 ops 容器能不能连到；对推报告的进程，查它的 MAILRS_OPS_URL 和报告密钥。",
    step_ja: "そのプロセスが動いていて ops コンテナから接続できるかを確認します。レポートを送るプロセスなら MAILRS_OPS_URL と鍵を確認します",
};

pub const FIELD: Text = Text {
    title_en: "Cannot read a value",
    title_zh: "读不到一个值",
    title_ja: "値を読み取れない",
    meaning_en: "The source answers, but this rule's value has been missing for the unknown wait.",
    meaning_zh: "来源有回答，但这条规则要的值在等待时间里一直读不到。",
    step_en: "Check the field in the source's health answer and what it depends on.",
    step_zh: "查来源健康信息里的这个字段，以及它依赖的东西。",
    step_ja: "情報源のヘルス応答にあるこのフィールドと、それが依存するものを確認します",
};

pub const KEVY_DOWN: Text = Text {
    title_en: "kevy-server is unavailable",
    title_zh: "kevy-server 不可用",
    title_ja: "kevy-server が使えない",
    meaning_en: "webapi cannot reach kevy-server and no process has completed an operation on it recently. Sessions, the outbound queue and side state are affected; alerts that read through it are filed under this one.",
    meaning_zh: "webapi 连不上 kevy-server，最近也没有进程在它上面完成过操作。会话、出站队列和各种旁路状态都受影响；经它读到的告警归到这一条下面。",
    step_en: "Check the kevy-server container and its log. Do not restart it before reading the BGREWRITEAOF note in the compose file.",
    step_zh: "看 kevy-server 容器和它的日志。读过 compose 里关于 BGREWRITEAOF 的注释之前不要重启它。",
    step_ja: "kevy-server のコンテナとログを確認します。compose ファイルの BGREWRITEAOF に関する注記を読むまでは再起動しないでください",
};

pub const NO_REPORTS: Text = Text {
    title_en: "No process reports arrive",
    title_zh: "收不到任何进程的报告",
    title_ja: "どのプロセスからもレポートが届かない",
    meaning_en: "None of the processes that push reports has been heard from. Most likely the daemon's own network or report port is the problem, not every process at once.",
    meaning_zh: "所有推报告的进程都没有消息。多半是守护进程这一侧的网络或接收端口出了问题，而不是所有进程同时出了事。",
    step_en: "Check the ops container's network and that MAILRS_OPS_BIND is reachable from the other containers.",
    step_zh: "查 ops 容器的网络，以及别的容器能不能连到 MAILRS_OPS_BIND。",
    step_ja: "ops コンテナのネットワークと、ほかのコンテナから MAILRS_OPS_BIND に接続できるかを確認します",
};
