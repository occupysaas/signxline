-- Plan 1.6: the authorities and keys that seal finished files, and each
-- authority's revocation list.
-- Private keys are sealed under the master key.

CREATE TABLE seal_authority (
    id TEXT PRIMARY KEY,
    certificate BYTEA NOT NULL,
    private_key JSONB NOT NULL,
    not_before TIMESTAMPTZ NOT NULL,
    not_after TIMESTAMPTZ NOT NULL,
    replaced_at TIMESTAMPTZ,
    crl_number BIGINT NOT NULL,
    crl BYTEA,
    crl_this_update TIMESTAMPTZ,
    crl_next_update TIMESTAMPTZ,
    CHECK ((crl IS NULL) = (crl_this_update IS NULL) AND (crl IS NULL) = (crl_next_update IS NULL))
);
CREATE UNIQUE INDEX seal_authority_one_current ON seal_authority ((replaced_at IS NULL)) WHERE replaced_at IS NULL;

-- A revoked key always has `replaced_at` too.
CREATE TABLE seal_key (
    id TEXT PRIMARY KEY,
    authority_id TEXT NOT NULL REFERENCES seal_authority (id),
    account_id TEXT NOT NULL REFERENCES account (id),
    serial BYTEA NOT NULL,
    certificate BYTEA NOT NULL,
    private_key JSONB NOT NULL,
    not_before TIMESTAMPTZ NOT NULL,
    not_after TIMESTAMPTZ NOT NULL,
    replaced_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    UNIQUE (authority_id, serial),
    CHECK (revoked_at IS NULL OR replaced_at IS NOT NULL)
);
CREATE UNIQUE INDEX seal_key_one_current ON seal_key (account_id) WHERE replaced_at IS NULL;

ALTER TABLE account ADD COLUMN seal_key_id TEXT REFERENCES seal_key (id);
