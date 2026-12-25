-- Completion evidence and access to copies (Plan 1.6, §9).
ALTER TABLE account ADD COLUMN date_format TEXT NOT NULL DEFAULT 'MM/dd/yyyy';
ALTER TABLE account ADD COLUMN time_zone TEXT NOT NULL DEFAULT 'UTC';

CREATE TABLE sealed_file (
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    kind TEXT NOT NULL CHECK (kind IN ('document','combined','combined_certificate','certificate')),
    document_id BIGINT NOT NULL CHECK (
        (kind = 'document' AND document_id > 0) OR
        (kind <> 'document' AND document_id = 0)),
    blob_id TEXT NOT NULL REFERENCES blob (id),
    size BIGINT NOT NULL CHECK (size >= 0),
    sha256 BYTEA NOT NULL CHECK (length(sha256) = 32),
    PRIMARY KEY (envelope_id, kind, document_id)
);

CREATE FUNCTION refuse_sealed_file_change() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'sealed files are immutable';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER sealed_file_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON sealed_file
    FOR EACH STATEMENT EXECUTE FUNCTION refuse_sealed_file_change();

CREATE TABLE download_link (
    hash BYTEA PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    recipient_id_guid TEXT,
    link_version BIGINT,
    sender_user_id TEXT REFERENCES app_user (id),
    address TEXT,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    CHECK ((recipient_id_guid IS NOT NULL AND link_version IS NOT NULL
            AND sender_user_id IS NULL AND address IS NULL)
        OR (recipient_id_guid IS NULL AND link_version IS NULL
            AND sender_user_id IS NOT NULL AND address IS NOT NULL))
);

CREATE TABLE download_session (
    hash BYTEA PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    kind TEXT NOT NULL CHECK (kind IN ('sealed','own_copy')),
    recipient_id_guid TEXT,
    auth_version BIGINT,
    sender_user_id TEXT REFERENCES app_user (id),
    address TEXT,
    created_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    CHECK ((recipient_id_guid IS NOT NULL AND auth_version IS NOT NULL
            AND sender_user_id IS NULL AND address IS NULL)
        OR (recipient_id_guid IS NULL AND auth_version IS NULL
            AND sender_user_id IS NOT NULL AND address IS NOT NULL))
);

CREATE TABLE laid_value (
    envelope_id TEXT NOT NULL REFERENCES envelope (id) ON DELETE CASCADE,
    tab_id TEXT NOT NULL,
    area TEXT NOT NULL,
    laid TEXT NOT NULL,
    PRIMARY KEY (envelope_id, tab_id)
);

CREATE TABLE font_file (
    hash BYTEA PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    bytes BYTEA NOT NULL
);

-- NULL for working copies made before flattening at send.
ALTER TABLE document ADD COLUMN omitted_files INTEGER;
ALTER TABLE envelope ADD COLUMN completion_budget BIGINT;
