//! Count locally observed DMARC failures by the folder category of each reader's copy.
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

#[derive(Default, serde::Serialize)]
pub struct Report {
    accounts: usize,
    hosted_domains: usize,
    messages_scanned: u64,
    file_unreadable: u64,
    dmarc_fail: u64,
    forged_hosted_domain: u64,
    landed_by_category: BTreeMap<String, u64>,
    by_domain: BTreeMap<String, u64>,
    by_user: BTreeMap<String, u64>,
    not_filed_as_junk_samples: Vec<String>,
    #[serde(skip)]
    hosted: HashSet<String>,
}

pub struct MessageCopy<'a> {
    pub user: &'a str,
    pub thread: &'a str,
    pub message: &'a str,
    pub category: &'a str,
    pub blob: &'a str,
}

impl Report {
    pub fn new(accounts: usize, hosted: HashSet<String>) -> Self {
        Self {
            accounts,
            hosted_domains: hosted.len(),
            hosted,
            ..Self::default()
        }
    }

    pub fn scan(&mut self, root: &Path, host: &str, copy: MessageCopy<'_>) {
        let MessageCopy {
            user,
            thread,
            message,
            category,
            blob,
        } = copy;
        let mut raw = Vec::new();
        self.messages_scanned += 1;
        let Some(path) = mailrs_maildir::find(root, blob).ok().flatten() else {
            self.file_unreadable += 1;
            return;
        };
        if std::fs::File::open(path)
            .and_then(|f| f.take(64 * 1024).read_to_end(&mut raw))
            .is_err()
        {
            self.file_unreadable += 1;
            return;
        }
        let Some(stamp) = mailrs_rfc5322::auth_results::written_by(&raw, host) else {
            return;
        };
        if !stamp.split(';').skip(1).any(|part| {
            part.split_whitespace()
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("dmarc=fail"))
        }) {
            return;
        }
        self.dmarc_fail += 1;
        let from = mailrs_inbound::identity::from_header(&raw);
        let Some(domain) = from_header_domains(&from)
            .into_iter()
            .find(|d| self.hosted.contains(d))
        else {
            return;
        };
        self.forged_hosted_domain += 1;
        *self.by_domain.entry(domain).or_default() += 1;
        *self.by_user.entry(user.into()).or_default() += 1;
        *self.landed_by_category.entry(category.into()).or_default() += 1;
        if category != "spam" && category != "scam" && self.not_filed_as_junk_samples.len() < 20 {
            self.not_filed_as_junk_samples
                .push(format!("{user} {thread} {message} category={category}"));
        }
    }
}
fn from_header_domains(from_line: &str) -> Vec<String> {
    let value = from_line
        .split_once(':')
        .filter(|(name, _)| name.eq_ignore_ascii_case("from"))
        .map(|(_, v)| v)
        .unwrap_or(from_line);
    mailrs_rfc5322::split_list(value)
        .filter_map(|mailbox| {
            let spec = mailrs_rfc5322::addr_spec(mailbox);
            let domain = spec.rsplit_once('@')?.1;
            let d = domain
                .trim()
                .trim_end_matches(['>', '.'])
                .to_ascii_lowercase();
            match d.is_empty() {
                true => None,
                false => Some(d),
            }
        })
        .collect()
}
#[cfg(test)]
mod spoof_landing_tests {
    use super::{MessageCopy, Report, from_header_domains};

    #[test]
    fn counts_only_receiver_verdicts_and_keeps_unreadable_copies_visible() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("new")).unwrap();
        std::fs::create_dir(root.path().join("cur")).unwrap();
        let mut report = Report::new(1, ["example.test".to_string()].into_iter().collect());
        for (id, hostname, result, sender, category) in [
            ("1", "mx.example.test", "fail", "our@example.test", "inbox"),
            ("2", "mx.example.test", "fail", "user@outside.test", "inbox"),
            ("3", "mx.other.test", "fail", "our@example.test", "inbox"),
            ("4", "mx.example.test", "pass", "our@example.test", "inbox"),
            ("5", "mx.example.test", "fail", "our@example.test", "spam"),
            ("6", "", "", "", "inbox"),
        ] {
            if !hostname.is_empty() {
                let raw = format!(
                    "Authentication-Results: {hostname};\r\n dmarc={result}\r\nReceived: from mx by {hostname} with ESMTP\r\nFrom:\r\n <{sender}>\r\nSubject: previous dmarc=fail\r\n\r\nA quoted dmarc=fail report"
                );
                std::fs::write(root.path().join("new").join(id), raw).unwrap();
            }
            report.scan(
                root.path(),
                "mx.example.test",
                MessageCopy {
                    user: "reader@example.test",
                    thread: "t",
                    message: id,
                    category,
                    blob: id,
                },
            );
        }
        assert_eq!(report.messages_scanned, 6);
        assert_eq!(report.file_unreadable, 1);
        assert_eq!(report.dmarc_fail, 3);
        assert_eq!(report.forged_hosted_domain, 2);
        assert_eq!(report.landed_by_category["spam"], 1);
        assert_eq!(
            report.not_filed_as_junk_samples,
            ["reader@example.test t 1 category=inbox"]
        );
    }

    /// The domain decides whether a DMARC failure is somebody forging one
    /// of our users or just a stranger with a broken setup, so reading it
    /// off a `From:` line is the whole judgement this route makes.
    #[test]
    fn it_reads_the_domain_out_of_the_ordinary_forms() {
        assert_eq!(
            from_header_domains("From: Netflix <takagi@golia.jp>"),
            ["golia.jp"]
        );
        assert_eq!(from_header_domains("From: takagi@golia.jp"), ["golia.jp"]);
        assert_eq!(from_header_domains("from: A B <x@GOLIA.JP>"), ["golia.jp"]);
    }

    /// A display name may itself contain an `@`, which is exactly what a
    /// sender trying to look like one of ours would put there. Reading the
    /// first `@` takes the domain from the quoted part and concludes the
    /// message forged nothing.
    #[test]
    fn a_display_name_containing_an_at_does_not_win() {
        assert_eq!(
            from_header_domains("From: \"billing@paypal.com\" <attacker@evil.example>"),
            ["evil.example"]
        );
    }

    /// The case that caught the first version: it read the *last* `@` and
    /// answered `other.com`, so a header claiming one of ours alongside a
    /// stranger counted as not ours at all. Both are claimed, so both are
    /// returned and the caller checks for any hosted one.
    #[test]
    fn every_address_in_the_header_is_returned() {
        assert_eq!(
            from_header_domains("From: a@golia.jp, b@other.com"),
            ["golia.jp", "other.com"]
        );
        assert_eq!(
            from_header_domains("From: A <a@other.com>, B <b@golia.jp>"),
            ["other.com", "golia.jp"]
        );
    }

    /// A trailing dot is the same domain (RFC 1034 root form).
    #[test]
    fn it_drops_the_root_dot_and_trailing_noise() {
        assert_eq!(from_header_domains("From: <a@golia.jp.>"), ["golia.jp"]);
        assert_eq!(from_header_domains("From: a@golia.jp\r"), ["golia.jp"]);
    }

    #[test]
    fn a_header_with_no_usable_domain_yields_nothing() {
        assert!(from_header_domains("From: not-an-address").is_empty());
        assert!(from_header_domains("From: a@").is_empty());
        assert!(from_header_domains("From:").is_empty());
    }
}
