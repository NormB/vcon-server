-- SPDX-License-Identifier: MIT OR Apache-2.0
-- SPDX-FileCopyrightText: The vcon-server contributors
-- Schema version 23: audit checkpoints signed with ML-DSA.
--
-- Version 18 held each signature to the 64 bytes and each public key to the
-- 32 bytes of Ed25519. A signature is now as long as one of Ed25519,
-- ML-DSA-44, ML-DSA-65 or ML-DSA-87, and so is a public key; the length of
-- a key says which it is. The server writes the longer ones only when
-- audit.signature_algorithm asks for them.
--
-- Only the constraints change. Each table is read once to hold its rows to
-- the new one, which every row there is keeps, and no row is rewritten.
ALTER TABLE vcon.audit_checkpoint
    DROP CONSTRAINT audit_checkpoint_signature_check,
    ADD CONSTRAINT audit_checkpoint_signature_check
        CHECK (octet_length(signature) IN (64, 2420, 3309, 4627));
ALTER TABLE vcon.admin_audit_checkpoint
    DROP CONSTRAINT admin_audit_checkpoint_signature_check,
    ADD CONSTRAINT admin_audit_checkpoint_signature_check
        CHECK (octet_length(signature) IN (64, 2420, 3309, 4627));
ALTER TABLE vcon.server_checkpoint
    DROP CONSTRAINT server_checkpoint_signature_check,
    ADD CONSTRAINT server_checkpoint_signature_check
        CHECK (octet_length(signature) IN (64, 2420, 3309, 4627));
ALTER TABLE vcon.audit_signing_key
    DROP CONSTRAINT audit_signing_key_public_check,
    ADD CONSTRAINT audit_signing_key_public_check
        CHECK (octet_length(public) IN (32, 1312, 1952, 2592));
ALTER TABLE vcon.admin_audit_signing_key
    DROP CONSTRAINT admin_audit_signing_key_public_check,
    ADD CONSTRAINT admin_audit_signing_key_public_check
        CHECK (octet_length(public) IN (32, 1312, 1952, 2592));
