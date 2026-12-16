-- SPDX-License-Identifier: MIT OR Apache-2.0
-- SPDX-FileCopyrightText: The vcon-server contributors
-- Schema version 17: each tenant's storage counter.
--
-- One row a tenant at most: the bytes of every kept version as it was
-- received, the kept versions and the uuids that hold one. A write that
-- adds or purges a version changes the row in its own transaction, which
-- holds the tenant's lock row, so every server of the database keeps it
-- exact. No row means the tenant is not counted yet: this migration adds
-- none, since a version's size is sealed and only a server can open it,
-- and a server counts the tenant's rows under its lock when it first needs
-- the figure (a storage quota, or an operator reading the usage).
--
-- The counts are in the clear, as the other counts and times of the
-- catalog are.
CREATE TABLE vcon.tenant_usage (
    tenant bytea PRIMARY KEY,
    bytes bigint NOT NULL CHECK (bytes >= 0),
    versions bigint NOT NULL CHECK (versions >= 0),
    vcons bigint NOT NULL CHECK (vcons >= 0)
);

ALTER TABLE vcon.tenant_usage ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.tenant_usage FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_rows ON vcon.tenant_usage
    USING (tenant = vcon.tenant()) WITH CHECK (tenant = vcon.tenant());

GRANT SELECT, INSERT, UPDATE, DELETE ON vcon.tenant_usage TO vcon_app;

-- The limits an operator has set for each tenant: one row for each value
-- set, its name and its value sealed as tenant_setting's are. A name with
-- no row has the server's value. The rows are the registry's, as
-- tenant_setting's: a tenant's transaction cannot read or change them, so
-- a tenant does not set its own limits.
CREATE TABLE vcon.tenant_limit (
    tenant bytea NOT NULL,
    name text NOT NULL,
    value_sealed bytea NOT NULL,
    PRIMARY KEY (tenant, name)
);

ALTER TABLE vcon.tenant_limit ENABLE ROW LEVEL SECURITY;
ALTER TABLE vcon.tenant_limit FORCE ROW LEVEL SECURITY;
CREATE POLICY registry_rows ON vcon.tenant_limit
    USING (vcon.in_registry() = (tenant IS NOT NULL))
    WITH CHECK (vcon.in_registry());

GRANT SELECT, INSERT, UPDATE, DELETE ON vcon.tenant_limit TO vcon_app;
