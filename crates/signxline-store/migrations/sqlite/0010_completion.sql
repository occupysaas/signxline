-- Completion evidence and access to copies (Plan 1.6, §9).
ALTER TABLE account ADD COLUMN date_format TEXT NOT NULL DEFAULT 'MM/dd/yyyy';
ALTER TABLE account ADD COLUMN time_zone TEXT NOT NULL DEFAULT 'UTC';

CREATE TABLE sealed_file (
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    kind TEXT NOT NULL CHECK (kind IN ('document','combined','combined_certificate','certificate')),
    document_id INTEGER NOT NULL CHECK (
        (kind = 'document' AND document_id > 0) OR
        (kind <> 'document' AND document_id = 0)),
    blob_id TEXT NOT NULL REFERENCES blob (id),
    size INTEGER NOT NULL CHECK (size >= 0),
    sha256 BLOB NOT NULL CHECK (length(sha256) = 32),
    PRIMARY KEY (envelope_id, kind, document_id)
) WITHOUT ROWID;

-- REPLACE can delete a conflicting row without firing delete triggers.
CREATE TRIGGER sealed_file_no_replace BEFORE INSERT ON sealed_file
WHEN EXISTS (SELECT 1 FROM sealed_file WHERE envelope_id = NEW.envelope_id
    AND kind = NEW.kind AND document_id = NEW.document_id)
BEGIN
    SELECT RAISE(ABORT, 'sealed files are immutable');
END;

CREATE TRIGGER sealed_file_no_update BEFORE UPDATE ON sealed_file
BEGIN
    SELECT RAISE(ABORT, 'sealed files are immutable');
END;

CREATE TRIGGER sealed_file_no_delete BEFORE DELETE ON sealed_file
BEGIN
    SELECT RAISE(ABORT, 'sealed files are immutable');
END;

CREATE TABLE download_link (
    hash BLOB PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    recipient_id_guid TEXT,
    link_version INTEGER,
    sender_user_id TEXT REFERENCES app_user (id),
    address TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    CHECK ((recipient_id_guid IS NOT NULL AND link_version IS NOT NULL
            AND sender_user_id IS NULL AND address IS NULL)
        OR (recipient_id_guid IS NULL AND link_version IS NULL
            AND sender_user_id IS NOT NULL AND address IS NOT NULL))
);

CREATE TABLE download_session (
    hash BLOB PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    envelope_id TEXT NOT NULL REFERENCES envelope (id),
    kind TEXT NOT NULL CHECK (kind IN ('sealed','own_copy')),
    recipient_id_guid TEXT,
    auth_version INTEGER,
    sender_user_id TEXT REFERENCES app_user (id),
    address TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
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
    hash BLOB PRIMARY KEY NOT NULL CHECK (length(hash) = 32),
    bytes BLOB NOT NULL
);

-- NULL for working copies made before flattening at send.
ALTER TABLE document ADD COLUMN omitted_files INTEGER;
ALTER TABLE envelope ADD COLUMN completion_budget BIGINT;
