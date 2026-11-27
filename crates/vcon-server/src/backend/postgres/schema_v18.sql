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
