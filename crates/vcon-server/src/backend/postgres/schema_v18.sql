-- SPDX-License-Identifier: MIT OR Apache-2.0
-- SPDX-FileCopyrightText: The vcon-server contributors
-- Schema version 18: every audit log is a hash tree.
--
-- Until this version a record of an audit log was evidence only of what
-- the rules let the roles do: the owner can drop a trigger and change a
-- record, and nothing showed it. From this version each record of a log,
-- a tenant's or the registry's, has its place n in the log's hash tree,
-- from 0 with no gap, and its leaf, the SHA-256 the server computes over
-- the place, the log and the record's fields with its target in the
-- clear. A record that closes a counted record names the counted
-- record's place in closes. The server writes the three columns with the
-- record, in the INSERT that writes it, and only when the place it names
-- is one past the log's last: a unique index holds one record at each
-- place.
--
-- vcon.audit_chain and vcon.admin_audit_chain hold one row for each log
-- whose tree has started: the largest seq and the number of the records
-- written before the tree. The server writes it with the log's first
-- record of the tree; the application role may read and insert it and
-- not change it.
--
-- The rule of version 9 becomes narrower: a count is not added to a
-- counted record that a record closes, so a closed record keeps the count
-- its close holds. Its words stay those of version 9. The server adds a
-- count only to an open counted record of the tree, so a counted record
-- from before the tree keeps the count it had when the tree started; the
-- rule does not refuse that one, and the tree's first checkpoint shows a
-- change to it. The function keeps its name, so the triggers of version 8
-- run it as they are, and CREATE OR REPLACE keeps its owner and
-- privileges.
--
-- Every record there is keeps NULL in each new column: it was written
-- before the tree. No row is read, hashed or rewritten, so the time of
-- this migration does not grow with a log. Each CHECK holds for a NULL
-- place and leaf.
ALTER TABLE vcon.audit
    ADD COLUMN n bigint,
    ADD COLUMN leaf bytea,
    ADD COLUMN closes bigint,
    ADD CONSTRAINT audit_tree_whole CHECK ((n IS NULL) = (leaf IS NULL)),
    ADD CONSTRAINT audit_leaf_size CHECK (octet_length(leaf) = 32),
    ADD CONSTRAINT audit_place CHECK (n >= 0 AND closes >= 0);
ALTER TABLE vcon.admin_audit
    ADD COLUMN n bigint,
    ADD COLUMN leaf bytea,
    ADD COLUMN closes bigint,
    ADD CONSTRAINT admin_audit_tree_whole CHECK ((n IS NULL) = (leaf IS NULL)),
    ADD CONSTRAINT admin_audit_leaf_size CHECK (octet_length(leaf) = 32),
    ADD CONSTRAINT admin_audit_place CHECK (n >= 0 AND closes >= 0);
CREATE UNIQUE INDEX audit_n ON vcon.audit (tenant, n) WHERE n IS NOT NULL;
CREATE INDEX audit_closes ON vcon.audit (tenant, closes) WHERE closes IS NOT NULL;
CREATE UNIQUE INDEX admin_audit_n ON vcon.admin_audit (n) WHERE n IS NOT NULL;
CREATE INDEX admin_audit_closes ON vcon.admin_audit (closes) WHERE closes IS NOT NULL;
CREATE TABLE vcon.audit_chain (
    tenant bytea PRIMARY KEY,
    legacy_max_seq bigint NOT NULL CHECK (legacy_max_seq >= 0),
    legacy_count bigint NOT NULL CHECK (legacy_count >= 0)
);
CREATE TABLE vcon.admin_audit_chain (
    one boolean PRIMARY KEY DEFAULT true CHECK (one),
    legacy_max_seq bigint NOT NULL CHECK (legacy_max_seq >= 0),
    legacy_count bigint NOT NULL CHECK (legacy_count >= 0)
);
ALTER TABLE vcon.audit_chain ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.audit_chain FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_rows ON vcon.audit_chain
    USING (tenant = vcon.tenant()) WITH CHECK (tenant = vcon.tenant());
ALTER TABLE vcon.admin_audit_chain ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.admin_audit_chain FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.admin_audit_chain
    USING (vcon.in_registry() = (one IS NOT NULL)) WITH CHECK (vcon.in_registry());
GRANT SELECT, INSERT ON vcon.audit_chain, vcon.admin_audit_chain TO vcon_app;
CREATE OR REPLACE FUNCTION vcon.audit_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
    AS $$
BEGIN
    IF TG_OP = 'TRUNCATE' THEN
        RAISE EXCEPTION 'an audit log is not emptied'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'an audit record is not deleted'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    IF OLD.counted AND NEW.count > OLD.count
        AND to_jsonb(NEW) - 'count' = to_jsonb(OLD) - 'count' THEN
        -- Each branch is planned only when it runs, so the registry's
        -- log, which has no tenant column, never reads one.
        IF TG_TABLE_NAME = 'audit' THEN
            IF NOT EXISTS (SELECT 1 FROM vcon.audit c
                           WHERE c.tenant = OLD.tenant AND c.closes = OLD.n) THEN
                RETURN NEW;
            END IF;
        ELSIF NOT EXISTS (SELECT 1 FROM vcon.admin_audit c WHERE c.closes = OLD.n) THEN
            RETURN NEW;
        END IF;
    END IF;
    RAISE EXCEPTION 'an audit record is not changed, but for a larger count of a counted record'
        USING ERRCODE = 'insufficient_privilege';
END
$$;
-- The checkpoints of each log: the root of its tree at n records, signed
-- by the log's key, with the subtree roots (frontier) the next checkpoint
-- folds its leaves onto. A checkpoint is written by the server's
-- checkpoint job in a transaction of its own and never changed: the
-- application role may read and insert one, and a trigger refuses every
-- UPDATE, DELETE and TRUNCATE.
--
-- The signing keys of each log, by ordinal: the public key and the
-- Ed25519 seed sealed under the tenant's column keys (the registry's for
-- the admin log), as vcon.audit_key holds the audit key. A rekey seals
-- the seed again, which is one UPDATE of wrapped.
--
-- vcon.server_checkpoint holds the server checkpoints: one root over the
-- newest checkpoint of every log, signed by the admin log's key, made
-- after each tick of the job. vcon.audit_deployment holds the
-- installation's id, made by the first tick.
CREATE TABLE vcon.audit_checkpoint (
    tenant bytea NOT NULL,
    n bigint NOT NULL CHECK (n > 0),
    frontier bytea NOT NULL CHECK (octet_length(frontier) % 32 = 0),
    payload bytea NOT NULL,
    signature bytea NOT NULL CHECK (octet_length(signature) = 64),
    key_id bytea NOT NULL CHECK (octet_length(key_id) = 16),
    at text NOT NULL,
    PRIMARY KEY (tenant, n)
);
CREATE TABLE vcon.admin_audit_checkpoint (
    n bigint PRIMARY KEY CHECK (n > 0),
    frontier bytea NOT NULL CHECK (octet_length(frontier) % 32 = 0),
    payload bytea NOT NULL,
    signature bytea NOT NULL CHECK (octet_length(signature) = 64),
    key_id bytea NOT NULL CHECK (octet_length(key_id) = 16),
    at text NOT NULL
);
CREATE TABLE vcon.audit_signing_key (
    tenant bytea NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal >= 0),
    key_id bytea NOT NULL CHECK (octet_length(key_id) = 16),
    public bytea NOT NULL CHECK (octet_length(public) = 32),
    wrapped bytea NOT NULL,
    PRIMARY KEY (tenant, ordinal),
    UNIQUE (tenant, key_id)
);
CREATE TABLE vcon.admin_audit_signing_key (
    ordinal integer PRIMARY KEY CHECK (ordinal >= 0),
    key_id bytea NOT NULL UNIQUE CHECK (octet_length(key_id) = 16),
    public bytea NOT NULL CHECK (octet_length(public) = 32),
    wrapped bytea NOT NULL
);
CREATE TABLE vcon.server_checkpoint (
    n bigint PRIMARY KEY CHECK (n > 0),
    payload bytea NOT NULL,
    signature bytea NOT NULL CHECK (octet_length(signature) = 64),
    key_id bytea NOT NULL CHECK (octet_length(key_id) = 16),
    at text NOT NULL,
    covered bytea NOT NULL CHECK (octet_length(covered) % 57 = 0)
);
CREATE TABLE vcon.audit_deployment (
    one boolean PRIMARY KEY DEFAULT true CHECK (one),
    id bytea NOT NULL CHECK (octet_length(id) = 16)
);
ALTER TABLE vcon.audit_checkpoint ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.audit_checkpoint FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_rows ON vcon.audit_checkpoint
    USING (tenant = vcon.tenant()) WITH CHECK (tenant = vcon.tenant());
ALTER TABLE vcon.audit_signing_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.audit_signing_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_rows ON vcon.audit_signing_key
    USING (tenant = vcon.tenant()) WITH CHECK (tenant = vcon.tenant());
ALTER TABLE vcon.admin_audit_checkpoint ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.admin_audit_checkpoint FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.admin_audit_checkpoint
    USING (vcon.in_registry() = (n IS NOT NULL)) WITH CHECK (vcon.in_registry());
ALTER TABLE vcon.admin_audit_signing_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.admin_audit_signing_key FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.admin_audit_signing_key
    USING (vcon.in_registry() = (ordinal IS NOT NULL)) WITH CHECK (vcon.in_registry());
ALTER TABLE vcon.server_checkpoint ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.server_checkpoint FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.server_checkpoint
    USING (vcon.in_registry() = (n IS NOT NULL)) WITH CHECK (vcon.in_registry());
ALTER TABLE vcon.audit_deployment ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.audit_deployment FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.audit_deployment
    USING (vcon.in_registry() = (one IS NOT NULL)) WITH CHECK (vcon.in_registry());
GRANT SELECT, INSERT ON vcon.audit_checkpoint, vcon.admin_audit_checkpoint,
    vcon.audit_signing_key, vcon.admin_audit_signing_key, vcon.server_checkpoint,
    vcon.audit_deployment TO vcon_app;
GRANT UPDATE (wrapped) ON vcon.audit_signing_key, vcon.admin_audit_signing_key TO vcon_app;
CREATE FUNCTION vcon.checkpoint_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
    AS $$
BEGIN
    RAISE EXCEPTION 'a checkpoint is not changed or deleted'
        USING ERRCODE = 'insufficient_privilege';
END
$$;
REVOKE ALL ON FUNCTION vcon.checkpoint_append_only() FROM PUBLIC;
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON vcon.audit_checkpoint
    FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();
CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.audit_checkpoint
    FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON vcon.admin_audit_checkpoint
    FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();
CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.admin_audit_checkpoint
    FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();
CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON vcon.server_checkpoint
    FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();
CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.server_checkpoint
    FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();
