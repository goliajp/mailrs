//! What a message says on each kind of channel.

use serde_json::json;

use super::{Message, MessageKind, Sent};

impl Sent {
    /// What the notice says, in a few words.
    fn gist(&self) -> String {
        let title = self.text.title_en;
        match self.kind {
            "repeat" => format!("still: {title}"),
            "escalated" => format!("now {}: {title}", self.severity),
            "resolved" => format!("resolved: {title}"),
            "readable" => "value readable again".to_string(),
            _ => title.to_string(),
        }
    }

    fn text_line(&self, minimal: bool) -> String {
        match minimal {
            true => format!(
                "{} {} ({}) — {}",
                self.kind, self.rule, self.severity, self.object_kind
            ),
            false => format!(
                "{} {} ({}) — {} {}: {} [{}]",
                self.kind,
                self.rule,
                self.severity,
                self.object_kind,
                self.object,
                self.value,
                self.threshold
            ),
        }
    }
}

impl Message {
    /// The webhook body: every field, both languages.
    pub fn json(&self) -> serde_json::Value {
        let alerts: Vec<_> = self
            .notices
            .iter()
            .map(|n| {
                json!({
                    "rule": n.rule,
                    "state": n.kind,
                    "severity": n.severity,
                    "object_kind": n.object_kind,
                    "object": n.object,
                    "value": n.value,
                    "threshold": n.threshold,
                    "since": n.since,
                    "title": { "en": n.text.title_en, "zh": n.text.title_zh },
                    "meaning": { "en": n.text.meaning_en, "zh": n.text.meaning_zh },
                    "first_step": { "en": n.text.step_en, "zh": n.text.step_zh },
                    "filed_under": n.under,
                })
            })
            .collect();
        json!({
            "id": self.id,
            "at": self.at,
            "host": self.host,
            "kind": self.kind.as_str(),
            "summary": self.summary(),
            "link": self.link,
            "alerts": alerts,
        })
    }

    /// A one-line summary: the subject as a minimal push shows it, which
    /// names no object. Kept in the notification log.
    pub fn summary(&self) -> String {
        self.subject(true)
    }

    /// The subject line, the rule and its gist first so a list that cuts
    /// it short still shows what it is about. `minimal` names the kind of
    /// object instead of the object.
    pub fn subject(&self, minimal: bool) -> String {
        let about = match &self.kind {
            MessageKind::Alerts => self.alerts_gist(minimal),
            MessageKind::Digest { skipped } => {
                format!("digest: {skipped} alert(s) not sent one by one this hour")
            }
            MessageKind::Test => "test: channel check".into(),
            MessageKind::MaintenanceEnded { held } => {
                format!("maintenance ended: {held} notice(s) held")
            }
        };
        format!("[mailrs] {about}")
    }

    fn alerts_gist(&self, minimal: bool) -> String {
        let critical = self
            .notices
            .iter()
            .filter(|n| n.severity == "critical")
            .count();
        match self.notices.as_slice() {
            [n] => {
                let object = match minimal {
                    true => n.object_kind,
                    false => n.object.as_str(),
                };
                let level = match critical {
                    0 => "",
                    _ => " (critical)",
                };
                format!("{}{level}: {object} - {}", n.rule, n.gist())
            }
            many => {
                let mut rules: Vec<&str> = Vec::new();
                for n in many {
                    if !rules.contains(&n.rule) {
                        rules.push(n.rule);
                    }
                }
                let more = match rules.len() > 3 {
                    true => ", ...",
                    false => "",
                };
                let level = match critical {
                    0 => String::new(),
                    c => format!(" ({c} critical)"),
                };
                let listed: Vec<&str> = rules.into_iter().take(3).collect();
                format!("{} alerts{level}: {}{more}", many.len(), listed.join(", "))
            }
        }
    }

    /// The push title and body. Minimal: rule names, levels and the kind of
    /// object only; no host, object, value, reason or link (the link names
    /// the server's own domain). The full form carries the host and the link.
    pub fn push_text(&self, minimal: bool) -> (String, String) {
        let title = self.subject(minimal);
        let mut body: Vec<String> = self.notices.iter().map(|n| n.text_line(minimal)).collect();
        if !minimal {
            body.insert(0, format!("host: {}", self.host));
        }
        if let (false, Some(link)) = (minimal, &self.link) {
            body.push(link.clone());
        }
        (title, body.join("\n"))
    }

    /// The sentence a message without notices carries in its body.
    fn description(&self) -> String {
        match &self.kind {
            MessageKind::Digest { skipped } => format!(
                "{skipped} more alert(s) were not sent one by one this hour; see the admin page"
            ),
            MessageKind::Test => "test message from the mailrs ops daemon".into(),
            MessageKind::MaintenanceEnded { held } => {
                format!("maintenance ended; {held} notice(s) were held back during it")
            }
            MessageKind::Alerts => String::new(),
        }
    }

    /// Whether any notice is critical: the push priority.
    pub fn critical(&self) -> bool {
        self.notices.iter().any(|n| n.severity == "critical")
    }

    /// The relay mail's subject and plain-text body, in full.
    pub fn mail_text(&self) -> (String, String) {
        let subject = self.subject(false);
        let mut body = format!("host: {}\r\n\r\n", self.host);
        for n in &self.notices {
            body.push_str(&format!(
                "{} — {} / {}\r\n{}\r\nobject: {} ({})\r\nvalue: {}  threshold: {}\r\nsince: {}\r\n\r\n{}\r\n{}\r\n\r\nFirst step: {}\r\n第一步：{}\r\n\r\n",
                n.kind,
                n.text.title_en,
                n.text.title_zh,
                n.severity,
                n.object,
                n.object_kind,
                n.value,
                n.threshold,
                chrono::DateTime::from_timestamp(n.since, 0).map_or(n.since.to_string(), |d| d.to_rfc3339()),
                n.text.meaning_en,
                n.text.meaning_zh,
                n.text.step_en,
                n.text.step_zh,
            ));
        }
        if self.notices.is_empty() {
            body.push_str(&self.description());
            body.push_str("\r\n");
        }
        if let Some(link) = &self.link {
            body.push_str(link);
            body.push_str("\r\n");
        }
        (subject, body)
    }
}
