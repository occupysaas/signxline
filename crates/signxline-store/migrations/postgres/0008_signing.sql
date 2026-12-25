-- Plan 1.5: how recipients come in and sign: links, recipient views,
-- sessions, wrong access codes, saved values and adopted signatures; the
-- mails to send; and recipients as actors of audit events.
-- Of a token or a session's secret only the SHA-256 is stored. JSON is TEXT
-- here: JSONB refuses `\u0000`, which a client's text may hold.
--
-- Everything of a recipient hangs on its GUID and goes with it: a
-- `recipient_id` can be used again. The audit trail refers to nothing.

-- `auth_version` goes up when the name, address, client user ID or access
-- code changes, and ends the sessions and views made before. `link_version`
-- goes up when the address or client user ID changes, and ends the links.
ALTER TABLE recipient ADD COLUMN auth_version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE recipient ADD COLUMN link_version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE recipient ADD COLUMN delivery_ip TEXT;
ALTER TABLE recipient ADD COLUMN signing_ip TEXT;
ALTER TABLE recipient ADD COLUMN user_agent TEXT;
ALTER TABLE recipient ADD COLUMN disclosure TEXT;
ALTER TABLE recipient ADD COLUMN decline_reason TEXT;
ALTER TABLE recipient ADD COLUMN signed_hash BYTEA;
-- The access codes tried are numbered: `code_attempts` is the last number
-- given and only grows. Those up to `code_settled` don't count any more: a
-- right code came at or after them, or their lock has run out. The rest led
-- to the lock.
ALTER TABLE recipient ADD COLUMN code_attempts BIGINT NOT NULL DEFAULT 0;
ALTER TABLE recipient ADD COLUMN code_settled BIGINT NOT NULL DEFAULT 0;
ALTER TABLE recipient ADD COLUMN locked_until TIMESTAMPTZ;

CREATE TABLE signing_link (
    token_hash BYTEA PRIMARY KEY,
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    link_version INTEGER NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX signing_link_recipient ON signing_link (recipient_guid);
CREATE INDEX signing_link_expires ON signing_link (expires_at);

CREATE TABLE recipient_view (
    token_hash BYTEA PRIMARY KEY,
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    auth_version INTEGER NOT NULL,
    return_url TEXT NOT NULL,
    frame_ancestors TEXT NOT NULL,
    authentication TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ
);
CREATE INDEX recipient_view_recipient ON recipient_view (recipient_guid);
CREATE INDEX recipient_view_expires ON recipient_view (expires_at);

CREATE TABLE signing_session (
    id TEXT PRIMARY KEY,
    secret_hash BYTEA NOT NULL,
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    auth_version INTEGER NOT NULL,
    view_hash BYTEA REFERENCES recipient_view (token_hash) ON DELETE CASCADE,
    access_ok BOOLEAN NOT NULL,
    read_only BOOLEAN NOT NULL,
    ended_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL,
    last_seen_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX signing_session_recipient ON signing_session (recipient_guid);
CREATE INDEX signing_session_view ON signing_session (view_hash);
CREATE INDEX signing_session_created ON signing_session (created_at);

-- The codes being checked, by the number of the attempt. A row goes once its
-- result is known, so each is settled once: by the session that began it, or
-- as wrong once `started_at` is too long ago. Until then its session goes
-- only with the recipient. `code_hash` is what the code is compared with, and
-- `name` the recipient's at that time, for the trail.
CREATE TABLE code_attempt (
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    number BIGINT NOT NULL,
    session_id TEXT NOT NULL REFERENCES signing_session (id),
    code_hash TEXT NOT NULL,
    name TEXT NOT NULL,
    started_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (recipient_guid, number)
);
CREATE INDEX code_attempt_session ON code_attempt (session_id);
CREATE INDEX code_attempt_started ON code_attempt (started_at);

-- The locks nobody has told of yet, with the attempts that led to each. A row
-- goes when the lock is told, once none of them is open, or when one of them
-- was right. It outlives the lock itself, which is `recipient.locked_until`,
-- and any change of the recipient: `auth_version` and `name` are those of the
-- time it began.
CREATE TABLE code_lock (
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    first_number BIGINT NOT NULL,
    last_number BIGINT NOT NULL,
    auth_version INTEGER NOT NULL,
    name TEXT NOT NULL,
    began_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (recipient_guid, last_number)
);

-- What the sender had set in a tab, once a signer's finish has written over
-- it; NULL until then. For a checkbox and a radio `true` or `false`, for a
-- list the selected item's value, for a numerical tab its amount.
ALTER TABLE tab ADD COLUMN original_value TEXT;

-- What a signer has filled in so far, by the ID of the tab (the group's, for
-- radios). A `value` of NULL was cleared; its row stays, so that a late save
-- doesn't bring it back.
CREATE TABLE signing_value (
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    field_id TEXT NOT NULL REFERENCES tab (tab_id) ON DELETE CASCADE,
    seq BIGINT NOT NULL,
    value TEXT,
    PRIMARY KEY (recipient_guid, field_id)
);
CREATE INDEX signing_value_field ON signing_value (field_id);

-- Never updated: a field holds the ID of the one it was signed with.
CREATE TABLE adopted_signature (
    id TEXT PRIMARY KEY,
    recipient_guid TEXT NOT NULL REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    initials BOOLEAN NOT NULL,
    method TEXT NOT NULL,
    font TEXT,
    blob_id TEXT NOT NULL UNIQUE REFERENCES blob (id),
    sha256 BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX adopted_signature_recipient ON adopted_signature (recipient_guid);

-- The mails: to a recipient, or to the envelope's sender. No link and no text:
-- both are made when a mail is sent. `address_hash` tells whether a recipient
-- still has the address the mail was queued for. `in_doubt` counts the attempts
-- that may have been taken: one more when each starts, one less when it is
-- refused. As long as it isn't 0, the mail may have arrived.
CREATE TABLE email_outbox (
    id TEXT PRIMARY KEY,
    recipient_guid TEXT REFERENCES recipient (recipient_id_guid) ON DELETE CASCADE,
    envelope_id TEXT REFERENCES envelope (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    address_hash BYTEA,
    in_doubt INTEGER NOT NULL DEFAULT 0,
    CHECK ((recipient_guid IS NULL) <> (envelope_id IS NULL)),
    CHECK ((recipient_guid IS NULL) = (address_hash IS NULL))
);
CREATE INDEX email_outbox_recipient ON email_outbox (recipient_guid);
CREATE INDEX email_outbox_envelope ON email_outbox (envelope_id);

-- NULL: a user, or the system, as before. `recipient`: `actor_user_id` holds
-- the recipient's GUID. No old row is written, so every hash stays right.
ALTER TABLE audit_event ADD COLUMN actor_kind TEXT
    CHECK (actor_kind IS NULL OR (actor_kind = 'recipient' AND actor_user_id IS NOT NULL));
