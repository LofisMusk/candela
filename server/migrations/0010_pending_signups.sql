-- Pending sign-ups: an email address belongs to an account only once it is
-- verified.
--
-- Until then every sign-up with the address is its own pending (unverified)
-- account with its own credentials and verification link. Verifying one of
-- them claims the address and deletes the others, so credentials set by
-- someone who never proved ownership of the address cannot end up on the
-- account. See docs/api-auth.md#pending-sign-ups.
--
-- `users` is small (one row per person), so rebuilding its email indexes
-- takes no noticeable lock time.

DROP INDEX users_email_key;

CREATE UNIQUE INDEX users_verified_email_key ON users (email)
    WHERE email_verified_at IS NOT NULL;
CREATE INDEX users_email_idx ON users (email);
