-- Preserve existing ride and participant records while removing account requirements.
ALTER TABLE users ALTER COLUMN email DROP NOT NULL;
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;

CREATE TABLE guest_sessions (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ
);
CREATE INDEX guest_sessions_user_active_idx ON guest_sessions(user_id, expires_at)
    WHERE revoked_at IS NULL;

ALTER TABLE rides ADD COLUMN invite_code TEXT;
UPDATE rides SET invite_code = upper(encode(gen_random_bytes(8), 'hex'))
    WHERE invite_code IS NULL;
ALTER TABLE rides ALTER COLUMN invite_code SET NOT NULL;
CREATE UNIQUE INDEX rides_invite_code_idx ON rides(invite_code);
ALTER TABLE rides ADD COLUMN invite_expires_at TIMESTAMPTZ NOT NULL DEFAULT now() + interval '7 days';
ALTER TABLE rides ADD COLUMN description TEXT NOT NULL DEFAULT '';
ALTER TABLE rides ADD COLUMN is_public BOOLEAN NOT NULL DEFAULT false;

CREATE TABLE ride_join_attempts (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    attempted_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ride_join_attempts_user_time_idx ON ride_join_attempts(user_id, attempted_at);
