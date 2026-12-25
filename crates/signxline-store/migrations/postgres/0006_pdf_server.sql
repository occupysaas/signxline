-- Plan 1.4b: the PDF engine in the server. Per-envelope and per-document
-- preparation state, each document's page list, tabs, anchor sources and
-- cached page images. No merged migration changes. Tab values, labels,
-- anchor strings and field names are stored only in `tab` and `tab_anchor`;
-- document bytes and page images only as blobs.

ALTER TABLE envelope
    ADD COLUMN envelope_id_stamping BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN preparation_error_code TEXT,
    ADD COLUMN preparation_error_document_id INTEGER,
    ADD COLUMN preparation_blocked BOOLEAN NOT NULL DEFAULT FALSE;
-- A stored error always names a document, and a document is named only
-- with an error.
ALTER TABLE envelope ADD CONSTRAINT envelope_preparation_error_pair
    CHECK ((preparation_error_code IS NULL) = (preparation_error_document_id IS NULL));

-- Every existing row gets false: 1.3 kept only the envelope's flag.
ALTER TABLE document
    ADD COLUMN transform_pdf_fields BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN assign_tabs_to_recipient_id INTEGER,
    ADD COLUMN working_blob_id TEXT REFERENCES blob (id),
    -- The build ID of the server that prepared the document; NULL is "not
    -- prepared".
    ADD COLUMN prepared_build TEXT,
    ADD COLUMN page_count INTEGER;
-- As on SQLite, where `ADD COLUMN` allows no UNIQUE; several NULLs are
-- allowed.
CREATE UNIQUE INDEX document_working_blob ON document (working_blob_id);

-- A draft whose envelope flag is set and that has a document cannot say
-- which documents asked for the transform: it is blocked with an error on
-- its first document, by order and then ID. No job is enqueued.
UPDATE envelope SET
    preparation_error_code = 'INVALID_REQUEST_PARAMETER',
    preparation_error_document_id = (
        SELECT d.document_id FROM document d
        WHERE d.envelope_id = envelope.id
        ORDER BY d.doc_order, d.document_id
        LIMIT 1),
    preparation_blocked = TRUE
WHERE status = 'created'
  AND transform_pdf_fields
  AND EXISTS (SELECT 1 FROM document d WHERE d.envelope_id = envelope.id);

-- A document's pages, displayed width and height in points. DOUBLE
-- PRECISION, not REAL (4 bytes), so an f64 reads back exactly.
CREATE TABLE document_page (
    envelope_id TEXT NOT NULL,
    document_id INTEGER NOT NULL,
    page INTEGER NOT NULL,
    page_id TEXT NOT NULL UNIQUE,
    width DOUBLE PRECISION NOT NULL,
    height DOUBLE PRECISION NOT NULL,
    rotation INTEGER NOT NULL,
    PRIMARY KEY (envelope_id, document_id, page),
    FOREIGN KEY (envelope_id, document_id)
        REFERENCES document (envelope_id, document_id) ON DELETE CASCADE
);

-- Tabs. A radio group holds its `documentId` but no page, position or
-- size; its radios are rows of their own whose `parent_tab_id` is the
-- group's `tab_id`. `seq` keeps the order tabs were made in.
CREATE TABLE tab (
    envelope_id TEXT NOT NULL,
    tab_id TEXT NOT NULL PRIMARY KEY,
    recipient_id INTEGER NOT NULL,
    tab_type TEXT NOT NULL,
    parent_tab_id TEXT REFERENCES tab (tab_id) ON DELETE CASCADE,
    origin TEXT NOT NULL CHECK (origin IN ('fixed', 'anchor', 'transform')),
    anchor_source_id TEXT,
    transform_document_id INTEGER,
    document_id INTEGER,
    page INTEGER,
    x BIGINT,
    y BIGINT,
    width INTEGER,
    height INTEGER,
    label TEXT NOT NULL,
    value TEXT NOT NULL,
    locked BOOLEAN,
    required BOOLEAN,
    tab_order INTEGER,
    props JSONB NOT NULL,
    seq BIGINT NOT NULL,
    FOREIGN KEY (envelope_id, recipient_id)
        REFERENCES recipient (envelope_id, recipient_id) ON DELETE CASCADE,
    FOREIGN KEY (envelope_id, document_id)
        REFERENCES document (envelope_id, document_id) ON DELETE CASCADE,
    CHECK ((origin = 'anchor') = (anchor_source_id IS NOT NULL)),
    CHECK ((origin = 'transform') = (transform_document_id IS NOT NULL)),
    CHECK ((page IS NULL) = (x IS NULL) AND (page IS NULL) = (y IS NULL)
       AND (page IS NULL) = (width IS NULL) AND (page IS NULL) = (height IS NULL))
);
CREATE INDEX tab_recipient ON tab (envelope_id, recipient_id);
CREATE INDEX tab_document_page ON tab (envelope_id, document_id, page);
CREATE INDEX tab_parent ON tab (parent_tab_id);

-- Anchor sources: an anchor tab as sent, placed by preparation. The
-- group's `tab_id` for an anchored radio, so the sources of its radios go
-- with the group.
CREATE TABLE tab_anchor (
    envelope_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    recipient_id INTEGER NOT NULL,
    group_tab_id TEXT REFERENCES tab (tab_id) ON DELETE CASCADE,
    tab_type TEXT NOT NULL,
    anchor JSONB NOT NULL,
    fields JSONB NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'placed', 'absent', 'deleted')),
    PRIMARY KEY (envelope_id, source_id),
    FOREIGN KEY (envelope_id, recipient_id)
        REFERENCES recipient (envelope_id, recipient_id) ON DELETE CASCADE
);
CREATE INDEX tab_anchor_group ON tab_anchor (group_tab_id);

-- Cached page images. `rendered_blob_id` (the working copy or original that
-- was rendered) has no cascade: a blob whose images are still here cannot
-- be deleted.
CREATE TABLE page_image (
    envelope_id TEXT NOT NULL,
    document_id INTEGER NOT NULL,
    rendered_blob_id TEXT NOT NULL REFERENCES blob (id),
    page INTEGER NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    blob_id TEXT NOT NULL UNIQUE REFERENCES blob (id),
    PRIMARY KEY (rendered_blob_id, page, width),
    FOREIGN KEY (envelope_id, document_id)
        REFERENCES document (envelope_id, document_id) ON DELETE CASCADE
);
CREATE INDEX page_image_document ON page_image (envelope_id, document_id);
