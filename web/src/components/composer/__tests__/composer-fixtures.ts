export const DRAFT = {
  bcc: '',
  body: 'saved earlier',
  cc: '',
  created_at: null,
  from: 'alias@example.com',
  id: 7,
  reply_to_thread_id: 'thread-1',
  // a whole minute: the schedule field holds minutes
  scheduled_at: 1_899_999_960,
  subject: 'Re: Test Subject',
  to: 'alice@example.com',
  updated_at: null,
}

export const CTX = {
  lastMessageId: 'msg-1',
  originalBody: 'Original body',
  originalDate: '2024-01-01 10:00',
  originalFrom: 'alice@example.com',
  replyAllRecipients: 'alice@example.com, bob@example.com',
  replyRecipients: 'alice@example.com',
  subject: 'Test Subject',
  threadId: 'thread-1',
}
