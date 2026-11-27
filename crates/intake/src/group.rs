//! A recipient that is an email group's address is delivered to the
//! group's members: local members like any recipient, outside members
//! forwarded through the outbound queue with SRS. A member that is itself
//! a group is expanded once, never further, so groups that name each
//! other cannot loop.

use std::collections::HashSet;

use mailrs_core_sidestate::families::email_groups::Group;
use mailrs_core_sidestate::families::shared_inbox::{self, ConvRef};

use crate::drain::{Copies, Core, Inbound};
use crate::maildir::{canonical_recipient, ensure_maildir};
use crate::outbound::enqueue_redirect;
use crate::route::{Directory, local_mailbox};
use crate::spool::attempts::Attempt;

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct GroupDelivery {
    id: i64,
    shared: bool,
    members: Vec<Target>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum Target {
    Local { member: String, mailbox: String },
    Outside(String),
    Unresolved(String),
}

enum Class {
    Target(Target),
    /// a mailbox an earlier member already reaches
    Duplicate,
    /// on a local domain with no mailbox: a nested group, or nobody
    Unknown(String),
}

/// Every distinct member, nested groups flattened one level. A mailbox
/// reached through two members (an address and its alias) appears once.
pub(crate) fn targets<D: Directory + ?Sized>(
    dir: &D,
    group: &Group,
) -> std::io::Result<Vec<Target>> {
    let mut seen: HashSet<String> = HashSet::from([canonical_recipient(&group.address)]);
    let mut mailboxes: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for member in &group.members {
        let member = canonical_recipient(member.trim());
        if !seen.insert(member.clone()) {
            continue;
        }
        match classify(dir, member, &mut mailboxes)? {
            Class::Target(t) => out.push(t),
            Class::Duplicate => {}
            Class::Unknown(member) => match dir.group(&member)? {
                Some(nested) => {
                    for inner in &nested.members {
                        let inner = canonical_recipient(inner.trim());
                        if !seen.insert(inner.clone()) {
                            continue;
                        }
                        match classify(dir, inner, &mut mailboxes)? {
                            Class::Target(t) => out.push(t),
                            Class::Duplicate => {}
                            Class::Unknown(inner) => out.push(Target::Unresolved(inner)),
                        }
                    }
                }
                None => out.push(Target::Unresolved(member)),
            },
        }
    }
    Ok(out)
}

fn classify<D: Directory + ?Sized>(
    dir: &D,
    member: String,
    mailboxes: &mut HashSet<String>,
) -> std::io::Result<Class> {
    if let Some(mailbox) = local_mailbox(dir, &member)? {
        if !mailboxes.insert(mailbox.clone()) {
            return Ok(Class::Duplicate);
        }
        return Ok(Class::Target(Target::Local { member, mailbox }));
    }
    let outside = member
        .rsplit_once('@')
        .is_some_and(|(_, d)| !dir.local_domains().iter().any(|l| l == d));
    if outside {
        return Ok(Class::Target(Target::Outside(member)));
    }
    Ok(Class::Unknown(member))
}

impl<C: Core + ?Sized> Inbound<'_, C> {
    /// Deliver to the members of `group`, whose address is `fwd`.
    pub(crate) fn deliver_to_group(
        &self,
        fwd: &str,
        group: &Group,
        mut attempt: Option<&mut Attempt>,
    ) -> Copies {
        let plan = GroupDelivery {
            id: group.id,
            shared: group.shared,
            members: match targets(self.core, group) {
                Ok(members) => members,
                Err(error) => {
                    tracing::warn!(group = %fwd, %error, "group lookup incomplete; deferring delivery");
                    return Copies::missed(fwd);
                }
            },
        };
        if let Some(a) = attempt.as_deref_mut()
            && let Err(error) = a.remember_group(fwd, &plan)
        {
            tracing::warn!(group = %fwd, %error, "could not save group recipients before delivery");
            return Copies::missed(fwd);
        }
        self.deliver_group_plan(fwd, &plan, attempt)
    }

    pub(crate) fn deliver_group_plan(
        &self,
        fwd: &str,
        plan: &GroupDelivery,
        mut attempt: Option<&mut Attempt>,
    ) -> Copies {
        let mut out = Copies::none();
        let team = match plan.shared {
            true => self.team_conversation(plan.id),
            false => None,
        };
        for planned in &plan.members {
            let resolved;
            let target = match planned {
                Target::Unresolved(member) if self.retry => {
                    if let Ok(Some(mailbox)) = local_mailbox(self.core, member) {
                        resolved = Target::Local {
                            member: member.clone(),
                            mailbox,
                        };
                        &resolved
                    } else {
                        planned
                    }
                }
                other => other,
            };
            let destination = match &target {
                Target::Local { mailbox, .. } => mailbox,
                Target::Outside(member) | Target::Unresolved(member) => member,
            };
            let step = self.once("group-member", fwd, destination);
            if attempt.as_ref().is_some_and(|a| a.is_done(&step)) {
                out.delivered += 1;
                continue;
            }
            let consumed = match target {
                Target::Local { member, mailbox } => {
                    if ensure_maildir(self.core.maildir_root(), mailbox)
                        && self.deliver_resolved(member, mailbox)
                    {
                        self.forward_locally(mailbox);
                        if let Some(team) = &team {
                            self.tag_team_copy(team, mailbox);
                        }
                        true
                    } else {
                        out.unresolved.push(mailbox.clone());
                        false
                    }
                }
                Target::Outside(member) => {
                    let once = self.once("group", fwd, member);
                    let queued = enqueue_redirect(
                        fwd,
                        member,
                        self.body,
                        &self.env.reverse_path,
                        Some(&once),
                    );
                    match queued {
                        Ok(()) => true,
                        Err(e) => {
                            tracing::warn!(group = %fwd, %member, error = %e,
                                "email group forward enqueue failed");
                            out.unresolved.push(member.clone());
                            false
                        }
                    }
                }
                Target::Unresolved(member) => {
                    out.unresolved.push(member.clone());
                    false
                }
            };
            if consumed {
                out.delivered += 1;
                if let Some(a) = attempt.as_deref_mut() {
                    a.done(&step);
                }
            }
        }
        if out.delivered == 0 {
            out.unresolved.push(fwd.to_string());
        }
        tracing::info!(group = %fwd, delivered = out.delivered, "email group expanded");
        out
    }
}

/// The team conversation a message a team inbox received belongs to, and
/// what each member's copy is tagged with.
pub(crate) struct TeamCopy {
    conv: ConvRef,
    message_id: String,
    assignee: String,
}

impl<C: Core + ?Sized> Inbound<'_, C> {
    /// The team conversation this message joins, `None` when it has no
    /// Message-ID to thread on or the network kevy cannot be reached: the
    /// members still get their copies, only untied.
    fn team_conversation(&self, gid: i64) -> Option<TeamCopy> {
        let head = &self.body[..self.body.len().min(16 * 1024)];
        let (message_id, in_reply_to, references, ..) = crate::headers::extract_headers(head);
        if message_id.is_empty() {
            return None;
        }
        let mut conn = self.core.net_conn()?;
        let found =
            shared_inbox::conv_for_arrival(&mut conn, gid, &message_id, &in_reply_to, &references)
                .and_then(|conv| Ok((conv, shared_inbox::assign::current(&mut conn, conv)?)));
        match found {
            Ok((conv, assignee)) => Some(TeamCopy {
                conv,
                message_id,
                assignee: assignee.unwrap_or_default(),
            }),
            Err(e) => {
                tracing::warn!(gid, error = %e, "team inbox: conversation not found; copies left untied");
                None
            }
        }
    }

    /// Tie `mailbox`'s copy to the team conversation: the tag and current
    /// assignee on their thread, and their thread on the conversation.
    fn tag_team_copy(&self, team: &TeamCopy, mailbox: &str) {
        let tag = team.conv.tag();
        let Some(tid) = self
            .core
            .tag_shared(mailbox, &team.message_id, &tag, &team.assignee)
        else {
            return;
        };
        let recorded = self
            .core
            .net_conn()
            .map(|mut c| shared_inbox::record_copy(&mut c, team.conv, mailbox, &tid));
        if let Some(Err(e)) = recorded {
            tracing::warn!(%mailbox, %tag, error = %e, "team inbox: copy not recorded");
        }
    }
}
