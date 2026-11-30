-- Scheduled replies and forwards. A reply names the message it answers in the
-- same conversation (its external ID, as in a send's replyToId); a forward
-- names the conversation and message it shares, and its text is the optional
-- note. Both are resolved when the message is sent.
ALTER TABLE scheduled_messages
    ADD COLUMN reply_to text,
    ADD COLUMN forward_channel text,
    ADD COLUMN forward_message text,
    ADD CONSTRAINT scheduled_messages_forward_pair
        CHECK ((forward_channel IS NULL) = (forward_message IS NULL)),
    ADD CONSTRAINT scheduled_messages_forward_alone
        CHECK (forward_channel IS NULL OR (reply_to IS NULL AND cardinality(attachment_ids) = 0));
