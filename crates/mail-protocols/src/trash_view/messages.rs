use super::*;

impl<A: Account> TrashView<A> {
    /// Which messages of `mailbox` are in the Trash, by uid.
    pub(super) async fn hidden(&self, mailbox: &A::Mailbox) -> Result<HashSet<u32>> {
        let name = self.inner.mailbox_name(mailbox).to_string();
        let trashed = self.inner.trashed().await?;
        let mut hidden: HashSet<u32> = trashed
            .messages
            .iter()
            .filter(|t| self.inner.mailbox_name(&t.mailbox) == name)
            .map(|t| t.message.uid)
            .collect();
        hidden.extend(self.archived_in(mailbox).await?);
        Ok(hidden)
    }

    pub(super) async fn filed_messages(&self, mailbox: &A::Mailbox) -> Result<Vec<Inner<A>>> {
        let hidden = self.hidden(mailbox).await?;
        Ok(keys::visible(self.inner.messages(mailbox).await?, &hidden))
    }

    pub(super) async fn trash_messages(
        &self,
    ) -> Result<(
        Trashed<A::Mailbox, A::Key>,
        Vec<Message<ViewKey<A::Mailbox, A::Key>>>,
    )> {
        let trashed = self.inner.trashed().await?;
        let mut out: Vec<_> = trashed.messages.iter().map(trash_entry).collect();
        out.sort_by_key(|m| m.uid);
        renumber(&mut out);
        Ok((trashed, out))
    }

    pub(super) async fn inbox(&self) -> Result<A::Mailbox> {
        self.inner
            .mailbox("INBOX")
            .await?
            .ok_or_else(|| Error::Store("no INBOX".into()))
    }
}

pub(super) fn filed_in_view<M, K>(shown: Trashed<M, K>) -> Trashed<ViewMailbox<M>, ViewKey<M, K>> {
    Trashed {
        messages: shown
            .messages
            .into_iter()
            .map(|t| ShownMessage {
                mailbox: ViewMailbox::Filed(t.mailbox),
                uid: t.uid,
                message: wrap(t.message),
            })
            .collect(),
        latest: shown.latest,
    }
}
