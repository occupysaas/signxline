-- The next `seq` of an envelope's tabs is one more than its highest: an
-- insert finds it here instead of reading every tab of the envelope.
CREATE INDEX tab_seq ON tab (envelope_id, seq);
