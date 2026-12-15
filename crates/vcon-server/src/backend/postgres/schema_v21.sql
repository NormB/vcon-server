-- SPDX-License-Identifier: MIT OR Apache-2.0
-- SPDX-FileCopyrightText: The vcon-server contributors
-- Schema version 21: the purpose and the signer of an audit record.
--
-- vcon.audit and vcon.admin_audit gain the four members a record has only
-- when it has a value for them: purpose, the purpose a read named, and the
-- signer a stored vCon claimed, as signer_kid and signer_alg (the kid and
-- alg of its signature's protected header, as the vCon wrote them) and
-- signer_check (verified or unverified, when the server was checking
-- signatures). They are in the clear, as the record's actor and action
-- are: none is a vCon's content, and a record holds neither a signature
-- nor a key. The server writes them with the record, in the INSERT that
-- writes it, and they are part of the record's leaf, version 2 of its form
-- (a record that has none is hashed as it always was).
--
-- Every record there is keeps NULL in each new column: none had a purpose
-- or a signer to record. No row is read, hashed or rewritten, so the time
-- of this migration does not grow with a log. The trigger of version 18
-- already refuses every change to a record but a larger count of a counted
-- one, and compares whole rows, so it covers the new columns as it is.
-- The application role's grant on each table is the whole table's, so it
-- reads and inserts the columns as it does the others.
--
-- A signer is whole: kid and alg are both set or both NULL, and a check
-- needs a signer.
ALTER TABLE vcon.audit
    ADD COLUMN purpose text,
    ADD COLUMN signer_kid text,
    ADD COLUMN signer_alg text,
    ADD COLUMN signer_check text,
    ADD CONSTRAINT audit_signer_whole CHECK ((signer_kid IS NULL) = (signer_alg IS NULL)),
    ADD CONSTRAINT audit_signer_check CHECK (
        signer_check IS NULL
        OR (signer_check IN ('verified', 'unverified') AND signer_kid IS NOT NULL));
ALTER TABLE vcon.admin_audit
    ADD COLUMN purpose text,
    ADD COLUMN signer_kid text,
    ADD COLUMN signer_alg text,
    ADD COLUMN signer_check text,
    ADD CONSTRAINT admin_audit_signer_whole CHECK ((signer_kid IS NULL) = (signer_alg IS NULL)),
    ADD CONSTRAINT admin_audit_signer_check CHECK (
        signer_check IS NULL
        OR (signer_check IN ('verified', 'unverified') AND signer_kid IS NOT NULL));
