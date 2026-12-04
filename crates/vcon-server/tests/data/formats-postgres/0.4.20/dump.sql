--
-- PostgreSQL database dump
--


-- Dumped from database version 16.15
-- Dumped by pg_dump version 16.15

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: vcon; Type: SCHEMA; Schema: -; Owner: vcon_owner
--

CREATE SCHEMA vcon;


ALTER SCHEMA vcon OWNER TO vcon_owner;

--
-- Name: audit_append_only(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.audit_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog', 'pg_temp'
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


ALTER FUNCTION vcon.audit_append_only() OWNER TO vcon_owner;

--
-- Name: checkpoint_append_only(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.checkpoint_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog', 'pg_temp'
    AS $$
BEGIN
    RAISE EXCEPTION 'a checkpoint is not changed or deleted'
        USING ERRCODE = 'insufficient_privilege';
END
$$;


ALTER FUNCTION vcon.checkpoint_append_only() OWNER TO vcon_owner;

--
-- Name: in_registry(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.in_registry() RETURNS boolean
    LANGUAGE plpgsql STABLE
    SET search_path TO 'pg_catalog', 'pg_temp'
    AS $$
DECLARE
    value text := current_setting('vcon.tenant', true);
BEGIN
    IF value IS NULL OR value = '' THEN
        RAISE EXCEPTION 'no tenant set for this transaction'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    IF value <> 'registry' THEN
        RAISE EXCEPTION 'this transaction is a tenant''s, not the registry''s'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    RETURN true;
END
$$;


ALTER FUNCTION vcon.in_registry() OWNER TO vcon_owner;

--
-- Name: installed_version(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.installed_version() RETURNS integer
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path TO 'pg_catalog', 'pg_temp'
    AS $$ SELECT max(version) FROM vcon.schema_version $$;


ALTER FUNCTION vcon.installed_version() OWNER TO vcon_owner;

--
-- Name: number_row(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.number_row() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path TO 'pg_catalog', 'pg_temp'
    AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        NEW.seq := OLD.seq;
    ELSE
        NEW.seq := nextval(pg_get_serial_sequence(
            format('%I.%I', TG_TABLE_SCHEMA, TG_TABLE_NAME), 'seq')::regclass);
    END IF;
    RETURN NEW;
END
$$;


ALTER FUNCTION vcon.number_row() OWNER TO vcon_owner;

--
-- Name: tenant(); Type: FUNCTION; Schema: vcon; Owner: vcon_owner
--

CREATE FUNCTION vcon.tenant() RETURNS bytea
    LANGUAGE plpgsql STABLE
    SET search_path TO 'pg_catalog', 'pg_temp'
    AS $_$
DECLARE
    value text := current_setting('vcon.tenant', true);
BEGIN
    IF value IS NULL OR value = '' THEN
        RAISE EXCEPTION 'no tenant set for this transaction'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    IF value = 'registry' THEN
        RAISE EXCEPTION 'this transaction is the registry''s, not a tenant''s'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    IF value !~ '^[0-9a-f]{32}$' THEN
        RAISE EXCEPTION 'vcon.tenant is not a tenant id'
            USING ERRCODE = 'insufficient_privilege';
    END IF;
    RETURN decode(value, 'hex');
END
$_$;


ALTER FUNCTION vcon.tenant() OWNER TO vcon_owner;

SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: admin_audit; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.admin_audit (
    seq bigint NOT NULL,
    at text NOT NULL,
    actor text NOT NULL,
    action text NOT NULL,
    target_mac bytea,
    target_sealed bytea,
    version text,
    status bigint,
    count bigint NOT NULL,
    counted boolean DEFAULT false NOT NULL,
    key_id bytea,
    n bigint,
    leaf bytea,
    closes bigint,
    CONSTRAINT admin_audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT admin_audit_place CHECK (((n >= 0) AND (closes >= 0))),
    CONSTRAINT admin_audit_tree_whole CHECK (((n IS NULL) = (leaf IS NULL)))
);

ALTER TABLE ONLY vcon.admin_audit FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.admin_audit OWNER TO vcon_owner;

--
-- Name: admin_audit_chain; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.admin_audit_chain (
    one boolean DEFAULT true NOT NULL,
    legacy_max_seq bigint NOT NULL,
    legacy_count bigint NOT NULL,
    CONSTRAINT admin_audit_chain_legacy_count_check CHECK ((legacy_count >= 0)),
    CONSTRAINT admin_audit_chain_legacy_max_seq_check CHECK ((legacy_max_seq >= 0)),
    CONSTRAINT admin_audit_chain_one_check CHECK (one)
);

ALTER TABLE ONLY vcon.admin_audit_chain FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.admin_audit_chain OWNER TO vcon_owner;

--
-- Name: admin_audit_checkpoint; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.admin_audit_checkpoint (
    n bigint NOT NULL,
    frontier bytea NOT NULL,
    payload bytea NOT NULL,
    signature bytea NOT NULL,
    key_id bytea NOT NULL,
    at text NOT NULL,
    CONSTRAINT admin_audit_checkpoint_frontier_check CHECK (((octet_length(frontier) % 32) = 0)),
    CONSTRAINT admin_audit_checkpoint_key_id_check CHECK ((octet_length(key_id) = 16)),
    CONSTRAINT admin_audit_checkpoint_n_check CHECK ((n > 0)),
    CONSTRAINT admin_audit_checkpoint_signature_check CHECK ((octet_length(signature) = 64))
);

ALTER TABLE ONLY vcon.admin_audit_checkpoint FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.admin_audit_checkpoint OWNER TO vcon_owner;

--
-- Name: admin_audit_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.admin_audit_key (
    key_id bytea NOT NULL,
    ordinal bigint NOT NULL,
    wrapped bytea NOT NULL,
    CONSTRAINT admin_audit_key_ordinal_check CHECK ((ordinal > 0))
);

ALTER TABLE ONLY vcon.admin_audit_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.admin_audit_key OWNER TO vcon_owner;

--
-- Name: admin_audit_seq_seq; Type: SEQUENCE; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit ALTER COLUMN seq ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME vcon.admin_audit_seq_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: admin_audit_signing_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.admin_audit_signing_key (
    ordinal integer NOT NULL,
    key_id bytea NOT NULL,
    public bytea NOT NULL,
    wrapped bytea NOT NULL,
    CONSTRAINT admin_audit_signing_key_key_id_check CHECK ((octet_length(key_id) = 16)),
    CONSTRAINT admin_audit_signing_key_ordinal_check CHECK ((ordinal >= 0)),
    CONSTRAINT admin_audit_signing_key_public_check CHECK ((octet_length(public) = 32))
);

ALTER TABLE ONLY vcon.admin_audit_signing_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.admin_audit_signing_key OWNER TO vcon_owner;

--
-- Name: api_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.api_key (
    id bytea NOT NULL,
    tenant bytea,
    token_hash bytea NOT NULL,
    scopes_sealed bytea NOT NULL,
    label_sealed bytea NOT NULL,
    created_at bigint NOT NULL,
    revoked_at bigint,
    expires_at bigint,
    last_used_at bigint
);

ALTER TABLE ONLY vcon.api_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.api_key OWNER TO vcon_owner;

--
-- Name: audit; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit (
    tenant bytea NOT NULL,
    seq bigint NOT NULL,
    at text NOT NULL,
    actor text NOT NULL,
    action text NOT NULL,
    target_mac bytea,
    target_sealed bytea,
    version text,
    status bigint,
    count bigint NOT NULL,
    counted boolean DEFAULT false NOT NULL,
    key_id bytea,
    n bigint,
    leaf bytea,
    closes bigint,
    CONSTRAINT audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT audit_place CHECK (((n >= 0) AND (closes >= 0))),
    CONSTRAINT audit_tree_whole CHECK (((n IS NULL) = (leaf IS NULL)))
);

ALTER TABLE ONLY vcon.audit FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit OWNER TO vcon_owner;

--
-- Name: audit_chain; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit_chain (
    tenant bytea NOT NULL,
    legacy_max_seq bigint NOT NULL,
    legacy_count bigint NOT NULL,
    CONSTRAINT audit_chain_legacy_count_check CHECK ((legacy_count >= 0)),
    CONSTRAINT audit_chain_legacy_max_seq_check CHECK ((legacy_max_seq >= 0))
);

ALTER TABLE ONLY vcon.audit_chain FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit_chain OWNER TO vcon_owner;

--
-- Name: audit_checkpoint; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit_checkpoint (
    tenant bytea NOT NULL,
    n bigint NOT NULL,
    frontier bytea NOT NULL,
    payload bytea NOT NULL,
    signature bytea NOT NULL,
    key_id bytea NOT NULL,
    at text NOT NULL,
    CONSTRAINT audit_checkpoint_frontier_check CHECK (((octet_length(frontier) % 32) = 0)),
    CONSTRAINT audit_checkpoint_key_id_check CHECK ((octet_length(key_id) = 16)),
    CONSTRAINT audit_checkpoint_n_check CHECK ((n > 0)),
    CONSTRAINT audit_checkpoint_signature_check CHECK ((octet_length(signature) = 64))
);

ALTER TABLE ONLY vcon.audit_checkpoint FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit_checkpoint OWNER TO vcon_owner;

--
-- Name: audit_deployment; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit_deployment (
    one boolean DEFAULT true NOT NULL,
    id bytea NOT NULL,
    CONSTRAINT audit_deployment_id_check CHECK ((octet_length(id) = 16)),
    CONSTRAINT audit_deployment_one_check CHECK (one)
);

ALTER TABLE ONLY vcon.audit_deployment FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit_deployment OWNER TO vcon_owner;

--
-- Name: audit_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit_key (
    tenant bytea NOT NULL,
    key_id bytea NOT NULL,
    ordinal bigint NOT NULL,
    wrapped bytea NOT NULL,
    CONSTRAINT audit_key_ordinal_check CHECK ((ordinal > 0))
);

ALTER TABLE ONLY vcon.audit_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit_key OWNER TO vcon_owner;

--
-- Name: audit_seq_seq; Type: SEQUENCE; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit ALTER COLUMN seq ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME vcon.audit_seq_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: audit_signing_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.audit_signing_key (
    tenant bytea NOT NULL,
    ordinal integer NOT NULL,
    key_id bytea NOT NULL,
    public bytea NOT NULL,
    wrapped bytea NOT NULL,
    CONSTRAINT audit_signing_key_key_id_check CHECK ((octet_length(key_id) = 16)),
    CONSTRAINT audit_signing_key_ordinal_check CHECK ((ordinal >= 0)),
    CONSTRAINT audit_signing_key_public_check CHECK ((octet_length(public) = 32))
);

ALTER TABLE ONLY vcon.audit_signing_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.audit_signing_key OWNER TO vcon_owner;

--
-- Name: key_use; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.key_use (
    tenant bytea NOT NULL,
    tenant_key_id bytea NOT NULL,
    wraps bigint NOT NULL
);

ALTER TABLE ONLY vcon.key_use FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.key_use OWNER TO vcon_owner;

--
-- Name: lease; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.lease (
    name text NOT NULL,
    holder text NOT NULL,
    taken_at timestamp with time zone NOT NULL,
    expires_at timestamp with time zone NOT NULL
);

ALTER TABLE ONLY vcon.lease FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.lease OWNER TO vcon_owner;

--
-- Name: manifest; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.manifest (
    tenant bytea NOT NULL,
    seq bigint NOT NULL,
    published_at bigint
);

ALTER TABLE ONLY vcon.manifest FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.manifest OWNER TO vcon_owner;

--
-- Name: manifest_seq_seq; Type: SEQUENCE; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.manifest ALTER COLUMN seq ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME vcon.manifest_seq_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: master_key_use; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.master_key_use (
    master_key_id bytea NOT NULL,
    wraps bigint NOT NULL,
    since bigint NOT NULL
);

ALTER TABLE ONLY vcon.master_key_use FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.master_key_use OWNER TO vcon_owner;

--
-- Name: membership; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.membership (
    user_id bytea NOT NULL,
    tenant bytea,
    roles_sealed bytea NOT NULL,
    granted_at bigint NOT NULL
);

ALTER TABLE ONLY vcon.membership FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.membership OWNER TO vcon_owner;

--
-- Name: parquet_file; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.parquet_file (
    tenant bytea NOT NULL,
    file_id bytea NOT NULL,
    date text NOT NULL,
    rows bigint NOT NULL,
    live_rows bigint NOT NULL,
    bytes bigint NOT NULL,
    created_at bigint NOT NULL,
    unnamed_at bigint
);

ALTER TABLE ONLY vcon.parquet_file FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.parquet_file OWNER TO vcon_owner;

--
-- Name: pending_file; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.pending_file (
    tenant bytea NOT NULL,
    file_id bytea NOT NULL,
    started_at bigint NOT NULL
);

ALTER TABLE ONLY vcon.pending_file FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.pending_file OWNER TO vcon_owner;

--
-- Name: pending_tenant; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.pending_tenant (
    id bytea NOT NULL,
    started_at bigint NOT NULL
);

ALTER TABLE ONLY vcon.pending_tenant FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.pending_tenant OWNER TO vcon_owner;

--
-- Name: pending_write; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.pending_write (
    tenant bytea NOT NULL,
    version bytea NOT NULL,
    started_at bigint NOT NULL
);

ALTER TABLE ONLY vcon.pending_write FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.pending_write OWNER TO vcon_owner;

--
-- Name: purge_pending; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.purge_pending (
    tenant bytea NOT NULL,
    file_id bytea NOT NULL
);

ALTER TABLE ONLY vcon.purge_pending FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.purge_pending OWNER TO vcon_owner;

--
-- Name: registry_key; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.registry_key (
    one boolean DEFAULT true NOT NULL,
    catalog_key_id bytea NOT NULL,
    wrapped_root bytea,
    pending_wrapped_root bytea,
    CONSTRAINT registry_key_one_check CHECK (one)
);

ALTER TABLE ONLY vcon.registry_key FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.registry_key OWNER TO vcon_owner;

--
-- Name: schema_version; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.schema_version (
    version integer NOT NULL,
    applied_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT schema_version_version_check CHECK ((version > 0))
);


ALTER TABLE vcon.schema_version OWNER TO vcon_owner;

--
-- Name: server_checkpoint; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.server_checkpoint (
    n bigint NOT NULL,
    payload bytea NOT NULL,
    signature bytea NOT NULL,
    key_id bytea NOT NULL,
    at text NOT NULL,
    covered bytea NOT NULL,
    CONSTRAINT server_checkpoint_covered_check CHECK (((octet_length(covered) % 57) = 0)),
    CONSTRAINT server_checkpoint_key_id_check CHECK ((octet_length(key_id) = 16)),
    CONSTRAINT server_checkpoint_n_check CHECK ((n > 0)),
    CONSTRAINT server_checkpoint_signature_check CHECK ((octet_length(signature) = 64))
);

ALTER TABLE ONLY vcon.server_checkpoint FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.server_checkpoint OWNER TO vcon_owner;

--
-- Name: session; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.session (
    id_hash bytea NOT NULL,
    user_id bytea NOT NULL,
    tenant bytea,
    scopes_sealed bytea NOT NULL,
    created_at bigint NOT NULL,
    last_seen_at bigint NOT NULL,
    idle_expires_at bigint NOT NULL,
    expires_at bigint NOT NULL,
    idle_seconds bigint NOT NULL,
    amr_sealed bytea NOT NULL,
    csrf_hash bytea NOT NULL,
    CONSTRAINT session_csrf_hash_check CHECK ((octet_length(csrf_hash) = 32)),
    CONSTRAINT session_id_hash_check CHECK ((octet_length(id_hash) = 32))
);

ALTER TABLE ONLY vcon.session FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.session OWNER TO vcon_owner;

--
-- Name: storage_claim; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.storage_claim (
    one boolean DEFAULT true NOT NULL,
    claim_id text NOT NULL,
    CONSTRAINT storage_claim_claim_id_check CHECK ((claim_id ~ '^[0-9a-f]{32}$'::text)),
    CONSTRAINT storage_claim_one_check CHECK (one)
);

ALTER TABLE ONLY vcon.storage_claim FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.storage_claim OWNER TO vcon_owner;

--
-- Name: tenant; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant (
    id bytea NOT NULL,
    name_mac bytea NOT NULL,
    name_sealed bytea NOT NULL,
    retention_sealed bytea,
    metadata_sealed bytea,
    created_at bigint NOT NULL,
    tenant_key_id bytea NOT NULL,
    wrapped_tenant_key bytea NOT NULL,
    pending_wrapped_tenant_key bytea,
    key_since bigint NOT NULL,
    role_cap_sealed bytea,
    wrap_ref text,
    wrapped_kek bytea,
    pending_wrap_ref text,
    pending_wrapped_kek bytea,
    CONSTRAINT kek_whole CHECK (((wrap_ref IS NULL) = (wrapped_kek IS NULL))),
    CONSTRAINT pending_kek_whole CHECK (((pending_wrap_ref IS NULL) = (pending_wrapped_kek IS NULL)))
);

ALTER TABLE ONLY vcon.tenant FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant OWNER TO vcon_owner;

--
-- Name: tenant_catalog; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant_catalog (
    tenant bytea NOT NULL,
    catalog_key_id bytea NOT NULL
);

ALTER TABLE ONLY vcon.tenant_catalog FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant_catalog OWNER TO vcon_owner;

--
-- Name: tenant_limit; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant_limit (
    tenant bytea NOT NULL,
    name text NOT NULL,
    value_sealed bytea NOT NULL
);

ALTER TABLE ONLY vcon.tenant_limit FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant_limit OWNER TO vcon_owner;

--
-- Name: tenant_lock; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant_lock (
    tenant bytea NOT NULL,
    removing boolean DEFAULT false NOT NULL
);

ALTER TABLE ONLY vcon.tenant_lock FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant_lock OWNER TO vcon_owner;

--
-- Name: tenant_setting; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant_setting (
    tenant bytea NOT NULL,
    name text NOT NULL,
    value_sealed bytea NOT NULL
);

ALTER TABLE ONLY vcon.tenant_setting FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant_setting OWNER TO vcon_owner;

--
-- Name: tenant_usage; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tenant_usage (
    tenant bytea NOT NULL,
    bytes bigint NOT NULL,
    versions bigint NOT NULL,
    vcons bigint NOT NULL,
    CONSTRAINT tenant_usage_bytes_check CHECK ((bytes >= 0)),
    CONSTRAINT tenant_usage_vcons_check CHECK ((vcons >= 0)),
    CONSTRAINT tenant_usage_versions_check CHECK ((versions >= 0))
);

ALTER TABLE ONLY vcon.tenant_usage FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tenant_usage OWNER TO vcon_owner;

--
-- Name: tombstone; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.tombstone (
    tenant bytea NOT NULL,
    uuid_mac bytea NOT NULL,
    uuid_sealed bytea NOT NULL,
    purged_at bigint NOT NULL
);

ALTER TABLE ONLY vcon.tombstone FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.tombstone OWNER TO vcon_owner;

--
-- Name: user_account; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.user_account (
    id bytea NOT NULL,
    label_sealed bytea NOT NULL,
    identity_mac bytea,
    identity_sealed bytea,
    created_at bigint NOT NULL,
    deactivated_at bigint,
    CONSTRAINT user_account_check CHECK (((identity_mac IS NULL) = (identity_sealed IS NULL)))
);

ALTER TABLE ONLY vcon.user_account FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.user_account OWNER TO vcon_owner;

--
-- Name: vcon; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.vcon (
    tenant bytea NOT NULL,
    uuid_mac bytea NOT NULL,
    uuid_sealed bytea NOT NULL,
    current bytea,
    deleted_at bigint,
    hold bigint DEFAULT 0 NOT NULL,
    stored_at bigint DEFAULT 0 NOT NULL
);

ALTER TABLE ONLY vcon.vcon FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.vcon OWNER TO vcon_owner;

--
-- Name: version; Type: TABLE; Schema: vcon; Owner: vcon_owner
--

CREATE TABLE vcon.version (
    tenant bytea NOT NULL,
    version bytea NOT NULL,
    uuid_mac bytea NOT NULL,
    form_sealed bytea NOT NULL,
    gzip_sealed bytea NOT NULL,
    size_sealed bytea NOT NULL,
    stored_at bigint NOT NULL,
    hidden_at bigint,
    tenant_key_id bytea NOT NULL,
    wrapped_key bytea NOT NULL,
    place_file bytea,
    place_group bigint,
    place_row bigint,
    seq bigint NOT NULL
);

ALTER TABLE ONLY vcon.version FORCE ROW LEVEL SECURITY;


ALTER TABLE vcon.version OWNER TO vcon_owner;

--
-- Name: version_seq_seq; Type: SEQUENCE; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.version ALTER COLUMN seq ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME vcon.version_seq_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Data for Name: admin_audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-04T00:11:13.044436Z', 'cli', 'tenant_create', '\x25eff8812289c69a7e5f1cc55690e7527cd2f50adf3303c3b79394ff312e72e3', '\x01d52ef118cdc2809fbc0f717589474fabcf1c758ba96851fb74ec2689d4d26ffc92fac4cd6a84df7e167323866cdf955a40d6537855b47b3527cd9a03', NULL, 201, 1, false, '\x41652aa1fa4148fd', 0, '\x28f1fa64b1e468e7799d6aaa784f17af8307756488dea7a4451fcc8b9eefa7f5', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-04T00:11:14.967105Z', 'cli', 'key_create', '\x6ea5f142fb294842c9a8d1074bdae1b42628cac35d120fe77c5812703f1591a9', '\x01b57f4694d7866acff957b3834decc5be086973dfdc66ac80bbf8d01d56b7d68d9980760f4e21cd2e30d89911', NULL, 201, 1, false, '\x41652aa1fa4148fd', 1, '\x5789f952d8357530e29e46c7e8d6d4a8c2802e056d90c756b80d4bcbdeae7e24', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-04T00:11:16.958897Z', 'cli', 'key_create', '\xacf25aa42d162030d3dde1104c013acebdaa15cc7df900e5a584be6e75154e90', '\x0185a127ec01d946789c649d1cb0764d8a4442273bb0e43331b9ae6c51f5e480f9871e2f89719a9c9699e2fd11', NULL, 201, 1, false, '\x41652aa1fa4148fd', 2, '\x699ac43634f8bed75e62caff84fac31666e53d2c6bdf6569ab9ff0455e97bb2f', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-04T00:11:19.045011Z', 'cli', 'tenant_create', '\xf0ed9dfca381ba3ab2612c1e113a5a7eb78581815d605280713fe5162ec214c8', '\x014c81edaa3ca70a341256c17e071918e33de64cc991d3a738d719da8673c28e3615cc67375c4f497e64675750fc9bf277de3aebca5963333b77bd5106', NULL, 201, 1, false, '\x41652aa1fa4148fd', 3, '\x96dadb43f450502143bf32b8b9ce8c1b98829f80c91a5a264ced7d3ac9a39ed5', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-04T00:11:20.890567Z', 'cli', 'key_create', '\xe8c868f7024dd16611bf87f20ded4100a48cb6b60078555eba7de7926dd5add1', '\x01ea48e78c6e1e0117b9fb66a6bf387a13ec3320b571855a9375f28a36bc4ad5e9c80ea29a426d6d08bf12e781', NULL, 201, 1, false, '\x41652aa1fa4148fd', 4, '\x4c3f843201f511d532e4eb7d1110e0a2c6671bf8e1dcc93a5d761eda5a8238d2', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-04T00:11:22.738211Z', 'cli', 'key_create', '\x9dfeef9cbfd6774aef639d6c572ebc37eae85bdfe53acd5bde55fa12767fe6c8', '\x0117473ba50f40c82141068c8ba9df902f71b0b7c03cc648c51a5f2745484872d15a0495b750c32088320485b0', NULL, 201, 1, false, '\x41652aa1fa4148fd', 5, '\x3fd313f4b87e517d9ee1f78aa535cbc60d6367acb1a7114529980868393d9a58', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-04T00:11:24.218165Z', 'cli', 'key_create', '\x6d1dd15e2cc63831ba07b2cec63830f74ef64efb47ba2e795ac01d90c6f697ce', '\x01d13ca4c748ceabf0b47f27016f7f31ea23f2030057744e4a7740cf7799aeef60b57520994a48ca3e047af9a2', NULL, 201, 1, false, '\x41652aa1fa4148fd', 6, '\xe1e4655502c4c4f9163aaef504bd3c14517ee37a74125bde01414e7ebc1a0d77', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-04T00:11:26.726841Z', 'cli', 'user_add', '\x727b8a428307aec4f719bd096ec29ca8f08960860adaf9dbd1f2bf5a12c72096', '\x0194c4baa6e2220cfd9f3d14b679e17fabe90336b341df1555d16689e063e10e87ed59eb6518918a329d56a7f2982c5aea6a077c387c50029d9718d4bf', NULL, 201, 1, false, '\x41652aa1fa4148fd', 7, '\x3f6e47c903a8e8a00cda0ec626619d929da47a4905e1aeca8ae99d27bcf5d9a4', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-04T00:11:28.165887Z', 'cli', 'user_add', '\x4d83805b244c5cca6383082a3c819e2e7ca13581388cf443f473ffcd633c807d', '\x01c0110f9187310549d5666afbe6d0efb16f30f464bacf31e778651d2a376b3869d2a357a161aaef90a46d92643e5c36dc141d4b30261ae1d67e3c555a', NULL, 201, 1, false, '\x41652aa1fa4148fd', 8, '\x66fc401a9e2d407ab7e2721a34d6f3846a6bbfa1f45c3ededddd3e3e3609388e', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-04T00:11:29.685406Z', 'cli', 'membership_grant', '\x2a689b663bcbe6219f4ef7e3cd68c824fdcda5b23e266451d2ab3501d55d9ca2', '\x0124c61ad77d756e7b70da029f8c9a8d4d04d60fcf6574aec7a09eb716fafd4d8dd5e3d4a03a7bf83eb7105802664a53b52416d5cf0ec015e4f64102f6d773f2bb0560c5a0c549f7bb8a78ac16daf235b35e6d1b7bfbb591d5b6b1d011842c7088af80aa3d', NULL, 200, 1, false, '\x41652aa1fa4148fd', 9, '\x9a0c3aae75a8c93631340e856e60d1c40db4b6cec1362580d763e81b9128ed3e', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-04T00:11:31.237548Z', 'cli', 'membership_grant', '\x2265c17087961986ed694486f68c7595edae2b3230bd397f0d13d942fa66d960', '\x01ae51b9812ec84897d255bb5b62b078e38bbbea3d2d9e85e2d1f91ed30c5df9d8d93d26706e16a1dc3e960cdf7dc8139364111517aca117d2280f6b6c02b09057957ce93884d526b2c028815ba56b132da0ddca59ffda8a22e9a62c0f8704de85ccc3d6001a', NULL, 200, 1, false, '\x41652aa1fa4148fd', 10, '\x47a905bc81aaffdb3677675344d76d575af11f57a4fc89e417ced66f7da16425', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-04T00:11:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x41652aa1fa4148fd', 11, '\x1fd74a48951e87e57581da6b25e8bd46c69d8734521462d91b973be190c8e69c', NULL);


--
-- Data for Name: admin_audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.admin_audit_chain VALUES (true, 0, 0);


--
-- Data for Name: admin_audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: admin_audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.admin_audit_key VALUES ('\x41652aa1fa4148fd', 1, '\x0148eff1cd30113de1a154088e5b7b30de7f5124b1ab8497c2b7b5b45ce65e18bd48ff3d94aa5968b35d76c53a624da1bd0c15f889b1c2b4da0eafee97');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x3ae411617b8dd3c2', '\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x9fef0d0c930c0f32a6ea7448ea8be0f6644d65baa9207e6e28c4ba39ceea28ea', '\x013ee288924723e681e5530ba0de64eb4843ba5ecf129866282a728d49da5c5d0c', '\x01ee3f19ca184eb0f234048e8ccbb85b23b02d0424b136e2fa3c78e58224c5f383cd6beb8f6cfbbe5b99ad71', 1796343076958897000, NULL, 1804119076000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x07e92024a43bdeb5', '\x774d3e9b9c88f9113e82493abaab7605', '\x818987719f8894e055b2f7c7bbc215ca049cff0ca5af2ea480a433f14917befd', '\x01db9b0762ecf14a88b5333768ea3e0732191951cb61079c3002a9ae0003a64372', '\x01737a35484fcf83400d387d076d4dadef9f13aa97fec18ab5cc153df0c4bb7c33c890e56460db1234eb2707', 1796343082738211000, NULL, 1804119082000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x184ed2bf79d0c227', NULL, '\x00e4fc0bb33cb94bab36f09f80c7a4687b8bc751255fcca07c91a19bebed9061', '\x01c0297f69496a070df48ccbaaae6207dcbec9588a4e8e200d1de18df9771074adb9', '\x01fec7ada8be456ccc1470eda9e640fd010e01afa9d9f3df9704b9820022d8a9', 1796343084218165000, NULL, 1804119084000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xadf753f886199198', '\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x2f74015edc429f2804d325e2fbd6bae7b4c64b0580924db2e044e30a83f05215', '\x01acdf4772e666c61b8067bf583739790a54f8334742673946fb7ef5a354a4845a51b98ec5c884e0d7a61450961027488522aa1e3a057c78489c', '\x014e4793a77083c4d1e7e4e9b88e320027b82e73598b14e5e684bdcd7621c67c2c85fd5cf577508e45e9f157712a', 1796343074967105000, NULL, 1804119074000000000, 1796343060000000000);
INSERT INTO vcon.api_key VALUES ('\x30659704b65d4afd', '\x774d3e9b9c88f9113e82493abaab7605', '\x1a470a5e70ea28f00a193434faf908245b70bf16676f9a34f63c74d03f4998ea', '\x01ee8915b3766d222459604b01a83c33a51075f96e7280824587c07c282026eac9aa37768d2d63b0e4cf65eae1b9779ccdfca3a9a74b697050ca', '\x01406726b29e1080d5713178a9b35a864c2b649f9bbd0b3713f69d0696560003dbb30e2560e44b052b1d85415678', 1796343080890567000, NULL, 1804119080000000000, 1796343060000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 2, '2026-12-04T00:11:14.97342Z', 'cli', 'key_create', '\xeb92169f03d564c6b52305301335e4d290b9fc45ff6a12bbeaf72db86b8faedd', '\x0124890ee433fcf6ded171c56593fc2d834b36de3e527b32871edb4b1f05a68a85d70dd9708a5142c0edf35002', NULL, 201, 1, false, '\x6be7421e6e57812b', 0, '\x020a01babd1ef44065b6d75144e6692f34da3c1ca42de733c3e1c35299631e68', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 4, '2026-12-04T00:11:16.965948Z', 'cli', 'key_create', '\x722c44c21884dcb5f388291cebff30a297c4de23239cf8be08c79e4372299424', '\x0102096cf9e849df43d170be41bcf79262d200a8843441a3e8cc1a86e220291b713e0e520b4ad9962bbe5a3f61', NULL, 201, 1, false, '\x6be7421e6e57812b', 1, '\xd10738a0ed42e9bf962185373b70675b0181f48bb5db47b718fe10d0a67ef20a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 6, '2026-12-04T00:11:20.899683Z', 'cli', 'key_create', '\xeec3f959b93626bba834a00bd1063f14299f6f4791f7ffc78518ca10d0265438', '\x016a1a954cd1d080aa857989f01a58d319bc4a4fa8d6789d6a036eb0fe65a2be67f30c962eacba11c19643eebb', NULL, 201, 1, false, '\xb97ee08dc11c2eae', 0, '\xa5e648d415fa699cd7c7abf7bca1471b3e8528fd545b03fde5d97cd3bb0a9f35', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 8, '2026-12-04T00:11:22.745252Z', 'cli', 'key_create', '\xf2f105a6beaf6c3ffad25104d25fea31350c43bd39cd0274cb1f76fc99ac56e1', '\x01a4ea3947444177f47dfcc11538318552bf305b0211a7afce7050d6f4b04132e55f1e63501e60bd61961d216e', NULL, 201, 1, false, '\xb97ee08dc11c2eae', 1, '\x7a0f8a224c0be29304a794666231159dd27adf8afce3272d4ee828d400a64906', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 10, '2026-12-04T00:11:29.693464Z', 'cli', 'membership_grant', '\xd7b635b38d42fc0da17a6496bc091d03d1d3b5aba1ac5ec71d3ade417fc0ec4e', '\x01625600840930e186b0362e339664299dade2ebfbcf69ec2fd63caa39176e2709162664e56ad2db8c0abcb8da44190ca16ccdeb16885babeb6698ed46cd115db9f5960538b815219045cbc3f3bd3acd9ec4255fe5eaa9a58da2cee8087e6c542bac8de011', NULL, 200, 1, false, '\x6be7421e6e57812b', 2, '\x5bcca7ceb48c33418d5186bf033fd5b81a29b06c44a94035327eebf97056ffa1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 12, '2026-12-04T00:11:31.245111Z', 'cli', 'membership_grant', '\x1f705a30583c620a181e0bc9c7a25cff8dd5ad9c2431c0a30912c0470922fc48', '\x01a1911111044ebfc7c02ffc487deb74368108edcbf12877389aecb199f70ce22ff76167fc170909430cce880b085cc3b447e2bf3054fb596874775f808b1b17c17be9680072e6426ead3002ae4101ac1afeb70ab54a36538f527b1099b8305d4c5ab1f7edf1', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 2, '\xa936985cdb0d1720657c5227879e6607028ed38d2aa52d247f0d7b0ea7025a38', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 14, '2026-12-04T00:11:33.20089Z', 'adf753f886199198', 'create', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x01b0cb5e1eba7646e1116556b7d7a0def84af68672907a0843a3ec48be7d004e698dd2aa29a9318ee20c666970e07ebad29a51ca622d7b27c7601dd3735955c90a', '96e752590f15be0aa991793942039309', 201, 1, false, '\x6be7421e6e57812b', 3, '\x9300ebb3b2825bce0062c877b80bea91e89fa4b47c8145d41cae8ee944429a96', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 16, '2026-12-04T00:11:33.224861Z', 'adf753f886199198', 'create', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x01ca958749aace9a1cb519c5c21c7362792c36859fbb7233ae34b2a486b93def20c145581730f3a06a75d93f46a89636313db7bb7ab96fcf1abf00bbbe70f79e25', '7354a2a229ff01b691687b1562434d1f', 201, 1, false, '\x6be7421e6e57812b', 4, '\x6f6e96576db4e6b00cd191dd93676489bfabf14d1a0266c786a415da3e1b336d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 18, '2026-12-04T00:11:33.239942Z', 'adf753f886199198', 'create', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x0102a2a5f9ba0a49005c0ac75deef2b67acdae45ab2f88b7b4513ff6c488b1bfdf15d8ba6ee504444852667e05d191d6668255b5816f64890119223c470c1d78c2', '3f3b1d2f7b9435b0ceca7e56f45f2297', 201, 1, false, '\x6be7421e6e57812b', 5, '\xc516e58fc6b8d0d19123a5b7128fffa23814d8ef70102763b829f7b8252c715b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 20, '2026-12-04T00:11:33.263416Z', 'adf753f886199198', 'create', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x017c3edd5d131129904ea5e830d83c33076db612810d3553ea47373ddf2fc1c8ea52bb26e2af8cb86c5282026af32d7bdd39269ea490a94a7d8f1ac6eb9f55106f', '45351e00ae3087db71a5a48583737e8d', 201, 1, false, '\x6be7421e6e57812b', 6, '\x15b3f7ea3625ca7b95d138c0cc7c8ca3bfa43bf8c26461707dc7f3a77e28ebfb', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 22, '2026-12-04T00:11:33.29099Z', 'adf753f886199198', 'create', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x01b38dd8d5e360ac0c26eaab42135783ecd0746ecbb88e38680c2d6ca91d2f72d363c0eca2f4b8f0eec69173e271e1694dd46e51de56af356655504e73f58281d4', '1267a4c1248bbccab89b728b49a7e0c3', 201, 1, false, '\x6be7421e6e57812b', 7, '\xbda896f1dca93cc74ffbde6d5da45ae46f9f0fac415e9f095ef82a7eb9e3cac9', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 24, '2026-12-04T00:11:33.316652Z', 'adf753f886199198', 'create', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x01c90a4c3ae539e28db3707096241bd767085b8e07b6831295c70b652b41d9cdd6b9f8124d3f7e386a2457567cd3e3b88c71eb1a75484ccff2efcd1fe2f07754a4', '435e17d70b5d0c4551c22963809888b6', 201, 1, false, '\x6be7421e6e57812b', 8, '\xbef0f333388e5ecd95339eb7422676c51c1d337e82fd95be5b0b3767dee4d047', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 26, '2026-12-04T00:11:33.337385Z', 'adf753f886199198', 'create', '\xe139e3429ce1ea91ad8ffd667c6e0d414ff1393e71a4dbff9382631d6995dbd7', '\x0138fb012e53d50a126066b26f1ec70db64306882329d7b3f8654be95f7838d73b272a8919d960f3118e72537cef774d8c6753638f31cb2725324cc87f6d861fc4', 'e9383e64cac3f2087b99fc0fc217547d', 201, 1, false, '\x6be7421e6e57812b', 9, '\x847cbf470f6354494ec3f5047e67e344007aed29d45ed935b73fefd5c49582e1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 28, '2026-12-04T00:11:33.3528Z', 'adf753f886199198', 'create', '\x4b3f9e967951988519c8e7af2379723ea27ac276b7b5f27a3b5b8796c9bdc8a4', '\x01becaf987784208df4f14195dbc6c1defbf2bb761a285183dccbf4a9af3323f56531842ef889ffd49f48c45d9263a7e707e9873b43c0d8448b2a621504385b9a6', '2aff3a1d305ded20cfdfd8cfc9d5b91e', 201, 1, false, '\x6be7421e6e57812b', 10, '\x3a7f05c8c2f0476ca4f381c923344968b271fcbe9c334fe347cb173923b32429', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 30, '2026-12-04T00:11:33.366955Z', 'adf753f886199198', 'create', '\x2ece1f4fb1c71a17d2fd418c50cfc54731463c5d86dde7ffd8c4c65f95743759', '\x01f4fa7eb79a5658b290e65bb7391ebe62a9f45bc236aa5283051d9893a3aa19671946dcb82b9255afea1453f54d31818e1348a0224414568fb490ff699cd8984d', '41330f45422a395581a911798e472076', 201, 1, false, '\x6be7421e6e57812b', 11, '\xc380174e3d81bdd8878c7c0d44537e3c9c012793c18fbeab4f1eecbc4ef97e25', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 32, '2026-12-04T00:11:33.381214Z', 'adf753f886199198', 'create', '\x6de54f6f74f7b7d0fc3da2051439893c77c14d2f50c81e024de4c104966dc889', '\x0117b96e39314ee5138ad21d1471007385a0e33fb1fd5fcbb1d97c27f955d8c7450dce75730de75e6ac28fd5cb2b765b2b5fb00c49f1b3315da9db609d0efefe2c', 'c58f0e61f118beeb2b18a7bf612f1ff4', 201, 1, false, '\x6be7421e6e57812b', 12, '\xfd021b2c0173c40bb502dd2d3eb24416c99f2e577f919a938bc76d528933a78b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 34, '2026-12-04T00:11:33.396301Z', 'adf753f886199198', 'replace', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x012a401c6b3f7a203217ba18b400cd1abd81f55832dc365c91398b6ac210763f7d0f05c7afc700320a6fd7d3dbd149c78ce95b0983a7484a122faa46b0eb4676ad', 'a0e1ead1cca6264427532a7e189975df', 200, 1, false, '\x6be7421e6e57812b', 13, '\x9cfaccfe9ffbd44b7b429c011947847ac2a940eb38da2545684b762094a1bff6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 36, '2026-12-04T00:11:33.412142Z', 'adf753f886199198', 'replace', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x01005612bf375ef23b7a94c0ebad264b6c3b9597221ba88e7706e93b382b9562212e52cebf1af1a870988865fb6591ffb13682dfa9c07930170c4241a4f42ee993', '6de465afbf279694e5931287e2731e88', 200, 1, false, '\x6be7421e6e57812b', 14, '\x0d17f4c9ac4bf0f58ebcf00aed7c1744e64a94c97333a7d03ee13de82ebc59f7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 38, '2026-12-04T00:11:33.419733Z', 'adf753f886199198', 'delete', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x013420a562f17fc6f79a9d8754926603f85204df9183c0e51954a9329225c67415c56df793a5342e05eb0f81b7763c9c4ba37ac14728f60a2425022657bdf309b1', NULL, 204, 1, false, '\x6be7421e6e57812b', 15, '\x8b12e78eee0c882649548f3412fea87af5e063a028e658260eff83b217782b5a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 40, '2026-12-04T00:11:33.426125Z', 'adf753f886199198', 'delete', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x01b66f85619cff37b623150b5a73ae5e899ab65db34ae97680fcb1d437bb3426aab888c7a7b6a65c7f86b38bc4b5ab7180865b87c09277bf7e051d3c0cbd5726fb', NULL, 204, 1, false, '\x6be7421e6e57812b', 16, '\xea2892c746c3efe357f32b30744b7bfb13d8580c0b3e7aafb44cd785c62e271a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 42, '2026-12-04T00:11:33.432198Z', 'adf753f886199198', 'hold', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x0152db4e5ff5d242bff8504fdfd640f86012e84e14abe47eac541a765f012e213de39dc7e7c70e650746fde821f8e2967023558afcd1db100cdf9b2dce3d6c32a5', NULL, 204, 1, false, '\x6be7421e6e57812b', 17, '\xa5970faf0be387172fa6fd96e5d5a351092f4c1c861657411a621890eaded547', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 44, '2026-12-04T00:11:33.436048Z', 'adf753f886199198', 'delete', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x0158d749b3ce31e183f4974a9c905f61d544d092cf044ca29b633650f3422c3389064ceb090ba3a8ad52d56eec96620a78cc8bc0ec0bcc7fbd52c79497a77f234a', NULL, 204, 1, false, '\x6be7421e6e57812b', 18, '\x2f0ad38029b48f4126629e42dbecafba59d5b9d06bbce9ea8de8c3d54ff13e97', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 46, '2026-12-04T00:11:33.441137Z', 'adf753f886199198', 'hold', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x01bf08aebbcd62e568e279a0e37497952330ac93dade38b0ba55cc4a4943a76f77c1c218aa9cf60ac4e2d9dc06139cda5997d81ae7420426103cbbcc65b26fbf8b', NULL, 204, 1, false, '\x6be7421e6e57812b', 19, '\xe11d425469ae703605e9e1faf594cac4dd699f7b39079d8583df0d46fa6f8628', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 48, '2026-12-04T00:11:33.455187Z', '30659704b65d4afd', 'create', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x01ee667c22de6473bb9b6d6155ebe8f8f175cc6a4b38c638762d8fb44987e103fcd1a35d2d93d5a3254feee33f073b460e72027383e302378be68d9fc311572143', '4a968bd0027a224f489cf09cc6299680', 201, 1, false, '\xb97ee08dc11c2eae', 3, '\x668cb39aeec888809ded5bcf03e7102aaa2f994ebdf57edce7bc60073d485da6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 50, '2026-12-04T00:11:33.469946Z', '30659704b65d4afd', 'create', '\xc4fab0317977ab92cd53bcde4d00a28ff789330069ea1d16f3b0433d71fcf6f0', '\x011d9b5915c865b0341e1535ae66ef26ead06901f874b83f31a779d59cf3868097dbf64d47c989c09acc0ff9b6aa396b857def0709d676d0ebeac74ed9afb55f37', 'c11c62e3274b5ed4320c93f9d227b6da', 201, 1, false, '\xb97ee08dc11c2eae', 4, '\xaae5208ed7ca0745376363ad2f03443513ba287df4d16c53b7a72ce405171b6b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 52, '2026-12-04T00:11:33.488584Z', '30659704b65d4afd', 'create', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x016fc840417fffcf5e53e7ac07888f617f5451751445dcb395c2f13d620183b66b53e76aad6fb2cf8055c5546af0472466bb300e6002d2da2cfd4b422989cc0955', '2c5b0d1586282936368302328847729c', 201, 1, false, '\xb97ee08dc11c2eae', 5, '\xcdf61c9fa71d7efbb717af26c4a5de4cceeddf589bada5565088f26f8f606c76', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 54, '2026-12-04T00:11:33.505747Z', '30659704b65d4afd', 'create', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x01700aae68d8e63b30fd4e4b2da31a9f9d5ae942704412d9b810c7c84f630022c110e584265ea56f04d067005cd5f36eede9ae21f1945baa9110aa9e2cd3fa88bd', '08f362731deae81bddbf58be6960ae65', 201, 1, false, '\xb97ee08dc11c2eae', 6, '\xb664527e4852e795b548311f1768087b4ed05b982d54202b6c3ea1d2a1127755', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 56, '2026-12-04T00:11:33.519843Z', '30659704b65d4afd', 'create', '\xac78d515dfcfe082541682d8ad8cf9f811292fdeb3999604807dbfbba1062a1c', '\x01bce8e66be2045aa0918f79f194e5c383a110bceb31b3b82a3ed38fa0ccf9db7d8c3b27fb40161399871dac21dc714474d6a3de3762fb4cdce2164c8259ac968c', '157c9c6ccce58abb3a315654a0b199b6', 201, 1, false, '\xb97ee08dc11c2eae', 7, '\xfedd6155ebaf966fc5bb37d09fc18c5854103949c2531ba23d1c419885fe84c3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 58, '2026-12-04T00:11:33.534157Z', '30659704b65d4afd', 'create', '\x5b785c91e86156a911d6a232dbedd56e1881efecd34874ddcae8fcbbca0a01be', '\x019e80d5156ff59d025113a1d46a8687ab1563eedeb698b5affabdf81e7e7cc19a895b0d07d4c8d42d84f428a7bcf5dbf15b31257629bbdd17862193c6c1ffff46', 'f671c2edc46fcad9728531f1f44381b3', 201, 1, false, '\xb97ee08dc11c2eae', 8, '\x7a4f1f3aa19272f7b13bd8e7c0cac76f14a73152e40a2e39c604b7a16b15629d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 60, '2026-12-04T00:11:33.548179Z', '30659704b65d4afd', 'create', '\x490c20046482713ff68442aaa9d2a9459aa93c99b2248c37d1d12002e5a041a3', '\x01b366243d28dc3d7cc664cd899047ab38466aec079f68217a229c3a64b327533667a4f6cf455143e9f208839e77173ef40a20a24cf6ee3e5955382b25fa0ede41', 'ac08a1281ecf33dd19474e0aabd6a42d', 201, 1, false, '\xb97ee08dc11c2eae', 9, '\xa81d2ed614a11b7dca029a6e92e380e43de5184802e78167c3180f9e51a6ac3f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 62, '2026-12-04T00:11:33.562006Z', '30659704b65d4afd', 'create', '\x63d9a05decccec4b16c34eb9de71c8eeb7cc7bb1811f1a1eb7dafb449190ec1b', '\x013e91c97f90ace0af0e8a15a973a468044838e8ba0dbfc2a41a8f49a6ef26ed8996d886f6f5e5d0173487bd2e22cc3c07a40aa30c528a5e9a7efabb63d91af610', 'eb299c997f674de190ad9572fc81a869', 201, 1, false, '\xb97ee08dc11c2eae', 10, '\xee75075deba6759a554b1ab061354e64db8b130a17a4fae7f974f806cff2fb82', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 64, '2026-12-04T00:11:33.576094Z', '30659704b65d4afd', 'create', '\x91153ee8d69a198b4b2d3ae3dd02bf635cb8a8171b173a5c760ef8a6b3572f2b', '\x010245bfb31ef3b32c93148d70ac30e63350113b103a77ca915ef929d509e847e1971ea29361d0be84c1308b3ee9c4be54d5beb246dc26e10734ef08a74162aa52', 'f760add06ba8fd14e31916d7581c37c4', 201, 1, false, '\xb97ee08dc11c2eae', 11, '\x1df1689a39a1f05efa0ab1d8ded4b043b2d86ae9f44af5906f7c754f809225ff', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 66, '2026-12-04T00:11:33.589809Z', '30659704b65d4afd', 'create', '\x22c3afb34aad60e51d4a2bdcc9602df089d71c165d9deb406943fa172a713f9b', '\x0105e65e5cb0db757639a73c23c0a8f8d362afb35c22efe10d7d87d1ee01f14d15f333de9caed32f272583a67f800fab538284e26d79519e495330489b0dc4ae81', '826396410d583b0177ca153be59baf8e', 201, 1, false, '\xb97ee08dc11c2eae', 12, '\xd9c08e29dd372e2852a805bc946eca7747887139348c69f9e32530ad6bbc12ca', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 68, '2026-12-04T00:11:33.606585Z', '30659704b65d4afd', 'replace', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x019098cda81f1ecd9761300fa4d3ec8c990c8851510668387601fa5733996c4a9ead3d75e2505bee3545e01a9543411d49682f83d56ec5694ddc1e6b8ecdad6c87', 'b30a97d67a4f8b319b1ccaa2f3d6d3ef', 200, 1, false, '\xb97ee08dc11c2eae', 13, '\x205cb32be7de7e2a2bd10c40f8c2ca19a4ee08eed3135a818cb21d99a7dfbe5b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 70, '2026-12-04T00:11:33.612486Z', '30659704b65d4afd', 'delete', '\xc4fab0317977ab92cd53bcde4d00a28ff789330069ea1d16f3b0433d71fcf6f0', '\x014bae3f4482be218451e6af1bc8d7544db1bd0f6619109f1fefc7a4d67c32c1ed46491438f02a00531b981c4cc20d444701b5a18c33ad53c868c52c563c468d4d', NULL, 204, 1, false, '\xb97ee08dc11c2eae', 14, '\xb1b302a4305415260ec4b5c9c7af5c63e081ff37b67e8110d0ff805c9a86ae17', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 72, '2026-12-04T00:11:33.614301Z', '30659704b65d4afd', 'purge', '\xc4fab0317977ab92cd53bcde4d00a28ff789330069ea1d16f3b0433d71fcf6f0', '\x016097619b6e236c77053073750aa3121dfcd7f74008845a0f3715b2f4fba93d31332d1cc12dd09a088f839635ea59500b788b607b3847bde867e50c4246728d58', 'c11c62e3274b5ed4320c93f9d227b6da', 200, 1, false, '\xb97ee08dc11c2eae', 15, '\x278da1f4f14c5c79b8e5ce16728ebefd6addfe0a33da69c2c18c0b46bfacca28', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 74, '2026-12-04T00:11:33.659774Z', '30659704b65d4afd', 'hold', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x014016503c4074df247238f6e019b166bdaaeb94cbf82f1d127796608f76995572807b3e25fd8d55340bfd5bee2ad0c95e1b0ebdb9f9a663b669b310dad6f02084', NULL, 204, 1, false, '\xb97ee08dc11c2eae', 16, '\x38f420e74ad990a3b94e7167af79ff769aadf009091c438ccaaea594fd5b5f46', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 76, '2026-12-04T00:11:33.664103Z', '30659704b65d4afd', 'delete', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x0190dec8a97392c3b20219ae4b96c89171d26846cc01e1fcf307e37a2c75f123b77ab2286aa2e2cb093c50b9ff0b62b6609a1695d0fd1a95abd5f7dbc629ff0ea9', NULL, 204, 1, false, '\xb97ee08dc11c2eae', 17, '\xe66d58da678a02e5eb77b6d312d8c27b41ff4af12055a4924a8bbe2b625c8c1c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 78, '2026-12-04T00:11:33.669394Z', '30659704b65d4afd', 'hold', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x017625f439c1117d8b44f3a2e3361b67a38234cacb62b884a7622308a18e1f01d375d5f69f3e0230c714c6c8071967a44003ec80ab48cda203f7439c022b0851e3', NULL, 204, 1, false, '\xb97ee08dc11c2eae', 18, '\x593065c5326571cda9f0e50fd383f5476c2b869d9b9463e9a5cbd0f8d939e114', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 80, '2026-12-04T00:11:33.683211Z', '30659704b65d4afd', 'replace', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x01e185225f713cb2eb065a1dfa1ab9a114be96939537bb62f2ccc969c756e37e5476cca10fcb9f679c4a17e25414f0e2a9a7ac0c45ab923e234bb82da9b2b80645', 'fb45fba818ae2e87d58aa9eb0ba7c25e', 200, 1, false, '\xb97ee08dc11c2eae', 19, '\xc80362e820c718859469c4d6ede895990815acc89f79f9d721f57379760b2289', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 82, '2026-12-04T00:11:35.741121Z', 'sweep', 'purge', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x01a3d9fbc862b393adeabe3e7d124eefc9a2146d29ed4f09db63c2926cda32033edba86ac201c531e1290381224c194820e783df123d4c09cd3fe823c134dad562', '4a968bd0027a224f489cf09cc6299680', 200, 1, false, '\xb97ee08dc11c2eae', 20, '\x990c4e9a03fde96471da58f1591769d59d50795ef53634abe95984dece36b903', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 84, '2026-12-04T00:11:36.091167Z', 'adf753f886199198', 'legal_versions', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x01130610e89689efbd16a319b7b78a4b252ae40599adb5df6eb0b53db595088339a729f1f663a30f8ee80710e850eafa1b5673415182d26729ee86946f33207558', NULL, 200, 1, false, '\x6be7421e6e57812b', 20, '\x912a1edbe6df1389f08a069c33793ab3a8da58ee4d916547f4a8368f242aab09', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 86, '2026-12-04T00:11:36.096004Z', 'adf753f886199198', 'legal_read', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x01c13818a4ed60db694a4adafd91739169ffd1429947880effedf425d3fe25d514a69cdb387e570566c593c9fdf1427d26c4d16e84fa57c41b4f39d66837f796c1', '96e752590f15be0aa991793942039309', 200, 1, false, '\x6be7421e6e57812b', 21, '\xa2f44d90d26fe6c81d3bbaa12d5db0e73210ba7f30c1666acbb2ec6923d00d73', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 88, '2026-12-04T00:11:36.101974Z', 'adf753f886199198', 'legal_read', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x01a28ac2d32fe8a6c399ab1864a197f834f560f896b2642dcb1163540018704fb78bb8618025cdbcd54f0151e8d4fa66c0127da5b3a03f04df27cf720c1c55bb8b', 'a0e1ead1cca6264427532a7e189975df', 200, 1, false, '\x6be7421e6e57812b', 22, '\xfcc720e6a0ea5635a8a8ec8bf22be2748ce04f2f315381c7540000d0e56761eb', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 90, '2026-12-04T00:11:36.107629Z', 'adf753f886199198', 'legal_versions', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x016cce2bc6005a8e541fd2c9cd3b5d90cfd02f23fc3d1d61b303e47548c01b3c90ed4d948d4792702e6fe252c1a3b42257b62f934a2eadb681be978708f16b1de9', NULL, 200, 1, false, '\x6be7421e6e57812b', 23, '\x65735ab3c2d022e1553d0a1c3e8c668dea074db65bb809951fea6a5a8048eba3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 92, '2026-12-04T00:11:36.111439Z', 'adf753f886199198', 'legal_read', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x01fe373b0f2f4fa0bb0bc74c7bfe5e234a6a4f32a07df041c0634e07e44e6405fa43c8610db81cbf13b4ec54d6f14362b38226c9ce1f38b86de4df6394923a8903', '7354a2a229ff01b691687b1562434d1f', 200, 1, false, '\x6be7421e6e57812b', 24, '\x2a6e96d7f2c3eb933189213587d255759dcd7e01bfc7a36b58cf3830ad436ffc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 94, '2026-12-04T00:11:36.116983Z', 'adf753f886199198', 'legal_read', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x01f03012a07624e9d24b92d69ed537c54a77e03df2a504ffa854154bc65b5d931323294f657502adb0348b020fff8784b3bc61d378935184c14d4daeed9e488e93', '6de465afbf279694e5931287e2731e88', 200, 1, false, '\x6be7421e6e57812b', 25, '\x8e290a26ed065becbc5e1b566f7c0bb882f9f2846ca28d3c036fac971714463c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 96, '2026-12-04T00:11:36.122585Z', 'adf753f886199198', 'legal_versions', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x01263b81699824b28b4de6a07760143f5f02a509c2681906e0a71385482aef615f628fa87fb5af2b7bfad81a16c89240757de3c8e759d4b74dabcf10ebacef4090', NULL, 200, 1, false, '\x6be7421e6e57812b', 26, '\x2ff82ebd71d501ec4ebf60c2666e4314e0402e1e4ff50dbbd35e37743e2adcf3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 98, '2026-12-04T00:11:36.126427Z', 'adf753f886199198', 'legal_read', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x01b634e28f3cae9b2708cd4bdc639e553a38c68f25bfd4d65448a6b93121debbfb9eb9d13adbd5f42b2350ec8d75adb324cca569d3a3f65ed64a949ad17f64f834', '3f3b1d2f7b9435b0ceca7e56f45f2297', 200, 1, false, '\x6be7421e6e57812b', 27, '\x2de8aa9b5a21016c3b797bb7432551bbc627115df1d3c197a4758abc228c9329', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 100, '2026-12-04T00:11:36.131838Z', 'adf753f886199198', 'legal_versions', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x01501d9e3ac9c9bd0dbf916bc54858cec8845ca52d9198ba955748e82e4edce0a99123bcc047d5c63589ac29814d4560ac07adc2ed85c5486c78894da46ab3121a', NULL, 200, 1, false, '\x6be7421e6e57812b', 28, '\x2bfa933aa3da35ff4db41234dafea0bc5f8353bf20fdc91524159138b53d8e32', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 102, '2026-12-04T00:11:36.135451Z', 'adf753f886199198', 'legal_read', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x013cd1aeda40c6989a3b96d60da1fbdd7bbc03a7b28d79fe7d6edf7ab07b2192bb12530664eaf648663b51a4e3d9d56d720a56a52c42ba14ca67ed8ffff86a27e5', '45351e00ae3087db71a5a48583737e8d', 200, 1, false, '\x6be7421e6e57812b', 29, '\xd35a1d8ff009d37d69e4dee7b3913eeee2183dc8f1e3888e39312c2550140d73', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 104, '2026-12-04T00:11:36.140898Z', 'adf753f886199198', 'legal_versions', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x013e5409219223cf7f1cae63c44f2e3ce2311001432b672a6f3cf0177937db1fbdf16666356ed9bbb09e8bc1a461413533ed1fa1649c010f91febdd9a7a232a1c6', NULL, 200, 1, false, '\x6be7421e6e57812b', 30, '\xd07733e9dd5a5b9a8149239d23f0ff2f09a8ca5a116250f299387c474eb2bbc1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 106, '2026-12-04T00:11:36.144612Z', 'adf753f886199198', 'legal_read', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x012f369200b758d4337dc4bc491113ef3ed2475973fce6020cd77d7dc89f038aeb23e44b4de1d1529f4c1fb3a398857bef78df1786ce545847d9c98c936ad10bf9', '1267a4c1248bbccab89b728b49a7e0c3', 200, 1, false, '\x6be7421e6e57812b', 31, '\xd270a0ddc7e5225245929a7dd89c144c74be0319ad976a9828002cd0d3c79a9c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 108, '2026-12-04T00:11:36.149945Z', 'adf753f886199198', 'legal_versions', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x01669b35261ff0e35796c79dc0c1639d643995bc4aafcb7a0aa67d5dba65601d1c2d870acc09fa371fc91badd52256ca766565d4d4aa37ce59e63880073530d20a', NULL, 200, 1, false, '\x6be7421e6e57812b', 32, '\xb27619ba27f834c336fd0e5f5cab2a677a620f10f2d56aa1ce5cd355296c726d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 110, '2026-12-04T00:11:36.153889Z', 'adf753f886199198', 'legal_read', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x01d0a56cc29f2f2622445ea2a260b145e0f55104a506b71583e5c880ef07dce743c398b516901a78a96ce15c6eab668c17f69cf5a31324d8fc47bc690f1724c23d', '435e17d70b5d0c4551c22963809888b6', 200, 1, false, '\x6be7421e6e57812b', 33, '\x20a5e5f0a7cd78c38cd65b5ab83b5029ceedc7f3d2d795c93f2eeca1cb746baf', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 112, '2026-12-04T00:11:36.159454Z', 'adf753f886199198', 'legal_versions', '\xe139e3429ce1ea91ad8ffd667c6e0d414ff1393e71a4dbff9382631d6995dbd7', '\x01a183d9212ac199c1ec3dcddf3e5bc544c6ffda84e2bdebe54d4f5c638dd5de8fe0581aceba574c1564c00b9a9ddeb71e164d1dacc40f84bd6b66e95957bfda1d', NULL, 200, 1, false, '\x6be7421e6e57812b', 34, '\x72d9c35c616778e661c441e3d5bc04e06522655c4e48c38fae5a5abb45488a7a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 114, '2026-12-04T00:11:36.163073Z', 'adf753f886199198', 'legal_read', '\xe139e3429ce1ea91ad8ffd667c6e0d414ff1393e71a4dbff9382631d6995dbd7', '\x01905934522bcbabbc74d1d7f59e3a20d6c8be248c45e312eecc95193bd95e50a77e722f8d62537a903f0887c473effc72314bb7552be219e8bf8b816116a10929', 'e9383e64cac3f2087b99fc0fc217547d', 200, 1, false, '\x6be7421e6e57812b', 35, '\x274a29c11b922d5b49a4503c5c3270897682e02efc919487bbe98e6f8a3ece09', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 116, '2026-12-04T00:11:36.168454Z', 'adf753f886199198', 'legal_versions', '\x4b3f9e967951988519c8e7af2379723ea27ac276b7b5f27a3b5b8796c9bdc8a4', '\x015c3abcdeef1d888dc7908cfdc6225b59a088cce3964a86fc1ad0dafd570bb72f04746e7bd4d0332d8857fabe3522da197b494ddb116bf184d56bd702c58bfcba', NULL, 200, 1, false, '\x6be7421e6e57812b', 36, '\xee4d0c1da084203127a4e4f3c8ebb4f350066ef9f0c1fba9d438c766769f9f8c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 118, '2026-12-04T00:11:36.172036Z', 'adf753f886199198', 'legal_read', '\x4b3f9e967951988519c8e7af2379723ea27ac276b7b5f27a3b5b8796c9bdc8a4', '\x017da3afe00fba99806ca2caaa6baaacebf983bf96c3536d6d95d79a6dad7d166f2f28f256b0f4771282addad48d3048685a7dd31a4ddff734269304533028a049', '2aff3a1d305ded20cfdfd8cfc9d5b91e', 200, 1, false, '\x6be7421e6e57812b', 37, '\xa527650874b7cbc835f0c6dadaa0af22d1e6b6fd200decf79637df535ad44bee', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 120, '2026-12-04T00:11:36.177547Z', 'adf753f886199198', 'legal_versions', '\x2ece1f4fb1c71a17d2fd418c50cfc54731463c5d86dde7ffd8c4c65f95743759', '\x019ba3844d35539be6cca2c621593269873480646f3dc36c7b0afa7be8a285803606558008dfe29bff1a660188ed13436fc760903b5be1b5e16d96c2f2bfc2d56b', NULL, 200, 1, false, '\x6be7421e6e57812b', 38, '\xee6f454c4b5ad685467729991ce0ab26c15a7c2aac3457f43f92e48716302192', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 122, '2026-12-04T00:11:36.181257Z', 'adf753f886199198', 'legal_read', '\x2ece1f4fb1c71a17d2fd418c50cfc54731463c5d86dde7ffd8c4c65f95743759', '\x016c57328a4dd64571db7be632497e6898bf462caf9ac50febe7d382c6fa140c8a1187068a740b71685753238410f35267440b783bcd86beb91897c4d17715b407', '41330f45422a395581a911798e472076', 200, 1, false, '\x6be7421e6e57812b', 39, '\x00554a58858aac1e6d70488f3dd5309ee15b8f6ab7966f4c1fbf21dd187587f3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 124, '2026-12-04T00:11:36.186439Z', 'adf753f886199198', 'legal_versions', '\x6de54f6f74f7b7d0fc3da2051439893c77c14d2f50c81e024de4c104966dc889', '\x018f2d8cc13c5c2472c6142739fcd40912f81dda168701675ea1fd5bac4d6ec781070a1c856d76d8f6e7a39f97c667ab5a6f9ded3682c81f6e434fcba2940a51d6', NULL, 200, 1, false, '\x6be7421e6e57812b', 40, '\xadf6515ba8e72e7282b087b4851c32fe0754e3771848a26025d043a3a7514c19', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 126, '2026-12-04T00:11:36.189812Z', 'adf753f886199198', 'legal_read', '\x6de54f6f74f7b7d0fc3da2051439893c77c14d2f50c81e024de4c104966dc889', '\x0146402f6a2895ed702f7ff247052021b6c568b0b7752a096296c2aeedebb1001c5bee68596a472e71fb428782da645956e7a40acbc82294c74557a1a402ef1f7e', 'c58f0e61f118beeb2b18a7bf612f1ff4', 200, 1, false, '\x6be7421e6e57812b', 41, '\x9b8e92871871e4c01cf960e5554745c2a6efcc3ec5c80122fe73d5a624c1129a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 128, '2026-12-04T00:11:36.194756Z', '30659704b65d4afd', 'legal_versions', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x0124708ed661625eb49dfaadb40b59b30300002492e779d0294fabb7263eb757c762591097f9c779413cc0e62bcec76d3cb4da9e49145efe7e30cdc347de5e7a4c', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 21, '\x50783fffdb4448bbe630d432136c9bd5a3213031d83faac35ce48523e617d97c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 130, '2026-12-04T00:11:36.198047Z', '30659704b65d4afd', 'legal_read', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x01fd717fa26554ae848a2c017d4b9f8a975ea45345b51489e90d9789ab0330325186819fbecf35c541c73c149812e2b7c09d74817c1cc57f4f0bba55204fbd28d2', 'b30a97d67a4f8b319b1ccaa2f3d6d3ef', 200, 1, false, '\xb97ee08dc11c2eae', 22, '\x2df4ec5faf3befafd51115894ba9384862c85a0a237a90d22c8b53c83923af3c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 132, '2026-12-04T00:11:36.202918Z', '30659704b65d4afd', 'legal_versions', '\xc4fab0317977ab92cd53bcde4d00a28ff789330069ea1d16f3b0433d71fcf6f0', '\x01cbcb63701db5edc85a7b95934456db436ba8e4705e9605aacadbc2a5f034c7ccfeadfd5f7eaa4c28b658fa7ed237b93c5a8592f61439c22fab4bc8fa335eeeda', NULL, 410, 1, false, '\xb97ee08dc11c2eae', 23, '\xbbe40b101f4c70e3bcd06c62eea95348e3971bfa778ff6fa280e86e07dfb93bf', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 134, '2026-12-04T00:11:36.205984Z', '30659704b65d4afd', 'legal_versions', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x01d75514f2e591a0dd28dd56908b1ac41957eeba930f9ee0265d8b6fca473c3d1c0da60fc041cc30337ef6719598f984dd12c342c6cff27f3785fda00261998678', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 24, '\x010487c0e3550f48f0c852aa86a59db1e01f9611a546d23540189eed54bf7af1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 136, '2026-12-04T00:11:36.209201Z', '30659704b65d4afd', 'legal_read', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x01c529e6366ac6819cc59249b80b48ed42dda42a775dcc27a9b783132cfd098c4f99a0d173bede75f7b92a1758fc9f2c3d9ef1314ae96b221a7d8490d91dd23190', '2c5b0d1586282936368302328847729c', 200, 1, false, '\xb97ee08dc11c2eae', 25, '\x6cd4b07127b4ae24d8f1eb966cb42437780c5bd32fb640476c925f06459147e2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 138, '2026-12-04T00:11:36.21404Z', '30659704b65d4afd', 'legal_versions', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x0146a66a09cc915f900583805091502503e82af10beecf7059ca466b112abd99bc523bfc6310252e5a3b4aba9ff0e671651909dbe497ee134460fa62825058c54a', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 26, '\x02b040a77d18e6144bbb82131f23d39b4e45c812fc70eb0a93c46dd4ceb1b067', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 140, '2026-12-04T00:11:36.217267Z', '30659704b65d4afd', 'legal_read', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x0132e6246b3fc69804070cadbdc9c77c250f944f7c9178452e3ad91ef9f1f5dc5ded6d3dc036cb95560be4724998a9831a6700455b3734c63eb9cfa1392ab34026', '08f362731deae81bddbf58be6960ae65', 200, 1, false, '\xb97ee08dc11c2eae', 27, '\x7deb8778b63f26c63d74f42823dba029dc837f2ad75f17b06af32ba0a91b0ac1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 142, '2026-12-04T00:11:36.222054Z', '30659704b65d4afd', 'legal_read', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x01810dae8a6733b2604eedb13657758f010d14ef8624b3a894a768d070e29bf53b64ded90f42f37d95b332a3c15841b5cd99ff88e835d25ab2e2d9d8b95e8ebb8b', 'fb45fba818ae2e87d58aa9eb0ba7c25e', 200, 1, false, '\xb97ee08dc11c2eae', 28, '\xc28afa8ca13ceb1684eda98ca13d540da0d12625f133717fc249b9cd0b3bfa0c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 144, '2026-12-04T00:11:36.226777Z', '30659704b65d4afd', 'legal_versions', '\xac78d515dfcfe082541682d8ad8cf9f811292fdeb3999604807dbfbba1062a1c', '\x01c447546336bd24dcaffce61c4eb98dcdc9984ab90cc279e3861a60c6ae3804ce169d36e3b253e8e41429eec6926e4a98f19ec1646736a01af269f7c12c0defa5', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 29, '\xc8e7844369e5c5bbd338034f751696d11f3c4604531508387614a45ce6cda1cc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 146, '2026-12-04T00:11:36.230084Z', '30659704b65d4afd', 'legal_read', '\xac78d515dfcfe082541682d8ad8cf9f811292fdeb3999604807dbfbba1062a1c', '\x01da10607fa8415afb162923738046830d7c51f88a3fae203f8e99dae3d34e0f312d87006e66a0bee7485fb7fb042e376d4c671c45799b07c22c9ff044460c2215', '157c9c6ccce58abb3a315654a0b199b6', 200, 1, false, '\xb97ee08dc11c2eae', 30, '\x5651751115ba589ff4d734991419ebe127fc236f305d5e540b8c481130d4fdec', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 148, '2026-12-04T00:11:36.235055Z', '30659704b65d4afd', 'legal_versions', '\x5b785c91e86156a911d6a232dbedd56e1881efecd34874ddcae8fcbbca0a01be', '\x01d48ce5f2db41c196f715143fe475099e517543172c14574c822c689b1aa392154be804a5ea79f7d498af94951e6eb7212bbcf2ac3754e1b807b89ed485f25927', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 31, '\x77a6770c9a6e119bf81ef268177d02d4a82961d6540ab4f69890d837a474adda', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 150, '2026-12-04T00:11:36.238366Z', '30659704b65d4afd', 'legal_read', '\x5b785c91e86156a911d6a232dbedd56e1881efecd34874ddcae8fcbbca0a01be', '\x01789c54270c180ddf4a3031ed00264344b10348df7b86b2452073418232ef4bdf6915f1e97a867e5c4a5e9f6af22b3f7dbdab88009df1c540edc0dee19774e950', 'f671c2edc46fcad9728531f1f44381b3', 200, 1, false, '\xb97ee08dc11c2eae', 32, '\xaa8100ed41424e3e91c51a574ab87635fb8c055598500529ee20f9bd76e50afa', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 152, '2026-12-04T00:11:36.243392Z', '30659704b65d4afd', 'legal_versions', '\x490c20046482713ff68442aaa9d2a9459aa93c99b2248c37d1d12002e5a041a3', '\x0169594daf86395ea4be439d6d202ce0f2208ac87d00d637e87108dabb6f633d4cea5e04e9c74d281573a09f0475a30de8bdd3ba8b9a7b8589f3e3cc006549f4d5', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 33, '\x1c069d7ecb6b86a0e261ad5e07711864d1bed5130dda6e7579c5410e9b1152c2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 154, '2026-12-04T00:11:36.246726Z', '30659704b65d4afd', 'legal_read', '\x490c20046482713ff68442aaa9d2a9459aa93c99b2248c37d1d12002e5a041a3', '\x01a9ada30bde0a72d8c823871ef5a50ef0f2d4ff6eaec9c53cb689c5ef9d4a69bec72db21d136d00b64d1076dd6a942a9f8d1a416bd983c119605195e712d5f277', 'ac08a1281ecf33dd19474e0aabd6a42d', 200, 1, false, '\xb97ee08dc11c2eae', 34, '\x134d13682bfa04e1510dd3950bdb63c11189778c63bccb805b9f950f5f1bd58a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 156, '2026-12-04T00:11:36.251539Z', '30659704b65d4afd', 'legal_versions', '\x63d9a05decccec4b16c34eb9de71c8eeb7cc7bb1811f1a1eb7dafb449190ec1b', '\x01b6814a0fdc8c9790dc240f8547209a339dfc85ab999513aa06ad1ba2526a92cf3b3064ddd79f366bf8f3671c284db4fc66bc3c1c1cc2cc886a24933461553f16', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 35, '\xa02aef32217fdd2abd2d7d0360a117ff452318e591f6a77732872070e5648c3d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 158, '2026-12-04T00:11:36.254854Z', '30659704b65d4afd', 'legal_read', '\x63d9a05decccec4b16c34eb9de71c8eeb7cc7bb1811f1a1eb7dafb449190ec1b', '\x01d5f578ac6371be970f6c5df3a7ca24e3087c874adf7023bebd1dd27910846b56c36d3494db0c9342fb0e2bc746bd63ca671653569d88b07610ba237b84794703', 'eb299c997f674de190ad9572fc81a869', 200, 1, false, '\xb97ee08dc11c2eae', 36, '\x178c2b18e120d68548c71ab033785737f4c7b78fa8aff51a72eb2a52bdf9c5fc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 160, '2026-12-04T00:11:36.259944Z', '30659704b65d4afd', 'legal_versions', '\x91153ee8d69a198b4b2d3ae3dd02bf635cb8a8171b173a5c760ef8a6b3572f2b', '\x01fbe60839efe322f1dc0eccfc8c96d9962160b419f888d1d14d6df07d94d3eb60cd347dbcaeeeda13a78287dd2d54685d43489f83aa168ed357780ee14f9d6621', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 37, '\x71e2be9f5f63456a97d208ec5cdd36d8e6108c58cbfa6b6032dab63665cbbb0f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 162, '2026-12-04T00:11:36.263478Z', '30659704b65d4afd', 'legal_read', '\x91153ee8d69a198b4b2d3ae3dd02bf635cb8a8171b173a5c760ef8a6b3572f2b', '\x0186dabdfa8a28e252d04012d5aafe43c7c339b8d2ab7288bcef837c8d773f8021e1cb4a94a74dc910b1be25040ac20d5aacce174d4f2263fd37d474608f04404c', 'f760add06ba8fd14e31916d7581c37c4', 200, 1, false, '\xb97ee08dc11c2eae', 38, '\xe24994c9854ff295f2f1235e63cf7d35c702539d7f6e832938005b939db8826b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 164, '2026-12-04T00:11:36.268425Z', '30659704b65d4afd', 'legal_versions', '\x22c3afb34aad60e51d4a2bdcc9602df089d71c165d9deb406943fa172a713f9b', '\x01887323d7239199516e2b2be17571340ff301080db8bd804704b88f3ff1a7de273c014dfa4cb55a53c99ccf0b5a1da6b825e6924800c0eade22d1be3514786eaf', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 39, '\xe7fa57d6dd9e209ed7a2e14ac53a5e33fc5f5de65e8e9679ab3564c47def67d1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 166, '2026-12-04T00:11:36.272009Z', '30659704b65d4afd', 'legal_read', '\x22c3afb34aad60e51d4a2bdcc9602df089d71c165d9deb406943fa172a713f9b', '\x011957f864df3c63f813350c4e9afba7b0a0f2a13905e498c925e0966560c22884bc6ae301d798758f04d993139c0f821876034a35981e234141af67a44f1062ad', '826396410d583b0177ca153be59baf8e', 200, 1, false, '\xb97ee08dc11c2eae', 40, '\x53a5519b755369426f91df2f3501bb5a80e135741cc7436664a70c0e83d1a0f4', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 168, '2026-12-04T00:11:39.618634Z', 'adf753f886199198', 'create', '\x767d52f7f121222c276970a5469c002afd6f3b7d319de39a00749c5707cab35f', '\x0167c3daca668904d436659b374395ba299fa6eadf9337eaec2db7a8778b91d2a9a736f4044fdce335e78d564d54c43a995bf14068f6ec7a560e5f70275472c625', 'aea72f096450d673cae8362cd2194303', 201, 1, false, '\x6be7421e6e57812b', 42, '\x3c5f99bc1173584b709425d640d4dac4ddc52f0f37dd4b583272d7e865817e95', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 170, '2026-12-04T00:11:39.635476Z', 'adf753f886199198', 'create', '\xbd3157f23a49e775d8d253cc9cdc376dce0d0346bdbe7ff6f2d4733dc3e700c8', '\x0130cbd900df03ba5d3fc61012bcedb14338627cb22d4f37568d6903faeadf4e724be3d8f9326e15626b9da4aa829b566c5a15e079c0f588c8b0ad9f660249ba8b', '62ccc1e910a72ddb4af6413e862cbf07', 201, 1, false, '\x6be7421e6e57812b', 43, '\x98b67b58839711dcd326d5064a51c0d2f40182a660aac1b27e7c60a54426e6d0', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 172, '2026-12-04T00:11:39.65095Z', '30659704b65d4afd', 'create', '\x2a90d505cdc6ceec3a0f4fd25761ceb80cb03d3b78fc0c6a403b7925247ce1a0', '\x014ee3e90f1c12860f5af3205fb8810033ecc8571664790fe9d74e53a3e31acaf5ad940f5a9f4b76e72b5e05640fee81042f61bf3f8d060bdab2e467abb59e0ea0', '0ddda8712105666334ddbc8d5981e7de', 201, 1, false, '\xb97ee08dc11c2eae', 41, '\xf935252d886d53174bc727bcc65133af0b8bee626ace0960f9fb360d9950ac3a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 174, '2026-12-04T00:11:39.665816Z', '30659704b65d4afd', 'create', '\x9c1e55a830ef33ae3fdf5ade979a85dcfea262f46e0eb679bc70a5bd9af8493b', '\x01a0be54a8797505c574661d19b717c79096b13bff1e63b48265cfda5121efb7421effe54ac2e9082f6f6b657c6685391fe7ae1daea672c2c39dc23c89ab61c284', '92df450e9445561a210dade78ac80777', 201, 1, false, '\xb97ee08dc11c2eae', 42, '\x61da420223effb38c39f65c2d203016626cd7da0dd9e0aa3a48f64b9d1230317', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 176, '2026-12-04T00:11:39.670672Z', 'adf753f886199198', 'legal_versions', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x012612f2cdfa78941d92cb6eeb194b2514b87f1cb022af19871ea6aaf83f15fdc43db0eedceb3a384d2394744dc509d68a8f0bbad26b34c6ae2eee6107b3a20286', NULL, 200, 1, false, '\x6be7421e6e57812b', 44, '\x4e08178b69cedbf96404530545c9f97fb66d8f745d38569535e737fa48cc6948', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 178, '2026-12-04T00:11:39.674632Z', 'adf753f886199198', 'legal_read', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x017ec39abbfa30292d33bd143004b09a84a22104f829934ebb99f7a9979007a3f4b3c982625b8cb094c1e752e094a2132c2c0257dc82938b71ff65fb9f50189382', '96e752590f15be0aa991793942039309', 200, 1, false, '\x6be7421e6e57812b', 45, '\xf0e704809f9237df743ed12e947bdceb6b3cd1c0140bf408fd3c5b78bc77b173', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 180, '2026-12-04T00:11:39.681529Z', 'adf753f886199198', 'legal_read', '\xa69881c7319d67ba8f5ce82989c62793290508ad4896374c874ab99bd8bebb4b', '\x01fe6f9ddf4ccc437e4fbf6cc27dd87e08fa041c9b046aa761e5372f88427762567e520aa549f640512e5b621331946fe3ff8777cc92688f9184fbda3133373691', 'a0e1ead1cca6264427532a7e189975df', 200, 1, false, '\x6be7421e6e57812b', 46, '\x3e2bf9ba3e638fd86c3488c9ec8f6ed3fee4340b9ecd7634cab637bb6169053f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 182, '2026-12-04T00:11:39.686601Z', 'adf753f886199198', 'legal_versions', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x01464655ef53834391db8b43031bc48ae5f08cb4971360814813e238835b0829f68f6d008205f3acbf64cb9c3acb481add9f5abce6fe77a64f83f6c37db5fe9152', NULL, 200, 1, false, '\x6be7421e6e57812b', 47, '\x2164a957c0b5b50cb3a980b0950e37f9dd28f0368b2ac849c9e4dcddc91a7771', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 184, '2026-12-04T00:11:39.690388Z', 'adf753f886199198', 'legal_read', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x013f8a558d2b5be237810ecb86f258464c3ec6fb19ec121154dc9accbb99f9f605f6e009cec0e10146f272e1e95bfaa1b41fffb0704c82a43281edbab2ed762de4', '7354a2a229ff01b691687b1562434d1f', 200, 1, false, '\x6be7421e6e57812b', 48, '\xf0e5da836416174fea2df8dfe75fb9497afd11f3ea4f435ad04af11246ef9dd8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 186, '2026-12-04T00:11:39.695446Z', 'adf753f886199198', 'legal_read', '\x886384ec79ac62fb307980a335e065675c65c07b0db0831f86570ffdc437571c', '\x011b72245e3cb7e2814c322b9b08c6d20a2284bb42230de2b7f42702a266342025ce87cb3231a2e36c68b88cf623fc7c3722645597c596c9ce667bc3b587a4c42c', '6de465afbf279694e5931287e2731e88', 200, 1, false, '\x6be7421e6e57812b', 49, '\x73dda940d39a39c06c4ab60e4f85f46e9de56baebafbe860e0f8c060b8f2b603', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 188, '2026-12-04T00:11:39.700302Z', 'adf753f886199198', 'legal_versions', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x01c480ce9704467b67a17c5c438ebd790c89cdd5dc4c2b42e2aa20be1627639c325755fb7568616de78c6664a344a8e7cc08990c7053136273ceda20922719fbfc', NULL, 200, 1, false, '\x6be7421e6e57812b', 50, '\xa832c7de5ca7192287f02698e1adac124b67ba28c35eae735e69be3a3c82949c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 190, '2026-12-04T00:11:39.703828Z', 'adf753f886199198', 'legal_read', '\x0bd4578cc88b981d5680b408445fe37d7aad3661c5dc3424bc81b39e973d6afa', '\x011a08a81427eec1997fa68681b9ac225613e03dcef618763b4ba2ad87cff609b1d19c3f9f931135f02dc1bab327a660b31625133b039b3145d4cbddbc6f29e97f', '3f3b1d2f7b9435b0ceca7e56f45f2297', 200, 1, false, '\x6be7421e6e57812b', 51, '\x88cc42539027be068c3bfbfec68a00d83625c0b7296c8e74b4245083c1f54d19', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 192, '2026-12-04T00:11:39.708797Z', 'adf753f886199198', 'legal_versions', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x010cae26b4cec08d9de62dd33b2fca2d44d3b3b3eb4b8c6bbdf684956b2eefe9656856f9c4890fd7392c5d0fc8659fd19ecd7dab5ef7c6b506efc358a3161c32d7', NULL, 200, 1, false, '\x6be7421e6e57812b', 52, '\xba47da83c6177e7541e193e647fa8ec57ddd385320ed52b768cebfb2ae53ceee', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 194, '2026-12-04T00:11:39.712177Z', 'adf753f886199198', 'legal_read', '\x4909e43a5b845e873cb70cfcd199dedb74bc9e656f17b13cf8797f4d7ec3be5d', '\x01927ef44bcb1724b18695a870e04dc4cf801ebd1bb8e1c3814f45e13ecec3c367f7569f99e0be4d78d7fa316136391eacdb5c3f76ea3db469f8ed89ee7be3c6cf', '45351e00ae3087db71a5a48583737e8d', 200, 1, false, '\x6be7421e6e57812b', 53, '\x5166fe0d53a6f4dbab1cdee86f45f342367c67cf0f6ac1b7ab548ac78d7a124c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 196, '2026-12-04T00:11:39.716999Z', 'adf753f886199198', 'legal_versions', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x018dd6a5c25477e171319d5e5c14ad6fc091a8beb1f194023acb562799e9a5d26d643466217a88be2e33a3b74d3024056d3e9a9abfc65bfb104933d3c60afad216', NULL, 200, 1, false, '\x6be7421e6e57812b', 54, '\x082df891221f64cbbf6d84e7561f3d1067bee4d9d665365ec70ddac0f4937e21', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 198, '2026-12-04T00:11:39.720558Z', 'adf753f886199198', 'legal_read', '\xc5ad1559a45d5a4f41828c2b58ae5215ff15d5d16741d380da56334c66971039', '\x0172966e04bb9f747c0a0dfb1a669955c753e21bce973611fd7e4ffa7d9877ac79e597aeb127c4a5a7ee8cf40e9af0002e4c0434827b1d925c2ec0b78ff0797c6e', '1267a4c1248bbccab89b728b49a7e0c3', 200, 1, false, '\x6be7421e6e57812b', 55, '\x977611137765589d5b6249c107cf4598190e029e696c6bc0fcf5f003bd3f8ebd', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 200, '2026-12-04T00:11:39.725515Z', 'adf753f886199198', 'legal_versions', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x018d4db2b7338f7101317ea3622d7d445762c6643fcd47ffa0fac412dcd0ad779aff4f9089e7dfe564d304d80034c7163195a541cde76933ee6abd75d8e6e002cd', NULL, 200, 1, false, '\x6be7421e6e57812b', 56, '\x009fe6eeafea6656935bc14450ff8b3a19b8dac56398c1981720dcf8ff4c59d7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 202, '2026-12-04T00:11:39.728895Z', 'adf753f886199198', 'legal_read', '\x8f43fa9e1fba2d52ad47694598b1e0e17c0ca8219209f8dff440cccaaed4b173', '\x019e7fe3aa291e7761b2e01bd033aa025ff75c689273056ad3851ab5f32009f4b9facd5f4f3aebe91546fc40ac4b2742b0d805bcacd3f16a9ae6dba3034010001d', '435e17d70b5d0c4551c22963809888b6', 200, 1, false, '\x6be7421e6e57812b', 57, '\xf2ffd43d79777ffb0e3e8230b798b6a95e1d2f222494fb983ff8dae464578fb7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 204, '2026-12-04T00:11:39.733817Z', 'adf753f886199198', 'legal_versions', '\xe139e3429ce1ea91ad8ffd667c6e0d414ff1393e71a4dbff9382631d6995dbd7', '\x01927f8e7245480215c3376462d7c3cd743fc5abf996a6d41e98675f42023eac1698cbb0fd180265aa5e034899260acbcb6ec74fe97335fe9e04c416029ee8b635', NULL, 200, 1, false, '\x6be7421e6e57812b', 58, '\xe67c8294c64d2e08bd1a10e64471b8bab3c61c7cda8f04ab3065f1f6c82b9b36', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 206, '2026-12-04T00:11:39.737144Z', 'adf753f886199198', 'legal_read', '\xe139e3429ce1ea91ad8ffd667c6e0d414ff1393e71a4dbff9382631d6995dbd7', '\x01d595167fb3e2b09bbb30c6bc65ffd0e902d77dc03078c3f90d927c91bc959feb11a52cdb24342843e611e0db9745503e3ad92868b5c7359c233cae9de67da91d', 'e9383e64cac3f2087b99fc0fc217547d', 200, 1, false, '\x6be7421e6e57812b', 59, '\xb6b5d3eb4b8bdc30bde9652ed22708797e57f9736455ea46b90095a35173fa53', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 208, '2026-12-04T00:11:39.741979Z', 'adf753f886199198', 'legal_versions', '\x4b3f9e967951988519c8e7af2379723ea27ac276b7b5f27a3b5b8796c9bdc8a4', '\x0154efe743f03df97a489583d8dec2a8ed4c09ae7e794e1945cab7f309c8917a559153c159e20dbf40392f644a487a3b4de9200cd22737a759fcdcbbb94443c8db', NULL, 200, 1, false, '\x6be7421e6e57812b', 60, '\xb66bcb1cf8445f7bac2e52d6ad2d3fc2b6f8a6055a101e94bf3d146c3d6ca16f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 210, '2026-12-04T00:11:39.745299Z', 'adf753f886199198', 'legal_read', '\x4b3f9e967951988519c8e7af2379723ea27ac276b7b5f27a3b5b8796c9bdc8a4', '\x01a3129cc8225bb4cfd0fcf844b8cfbf3a01d7e1ef4423f64b634d705288f1d4def8abc78e2c92c83e19bfcb1b25ae70234a19b7d3928ebeb7ce8df3803e3603d1', '2aff3a1d305ded20cfdfd8cfc9d5b91e', 200, 1, false, '\x6be7421e6e57812b', 61, '\xc78eaeb8c167fe204396266c0904ddb7eca62d439c9aacc6163561c8091734e0', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 212, '2026-12-04T00:11:39.749984Z', 'adf753f886199198', 'legal_versions', '\x2ece1f4fb1c71a17d2fd418c50cfc54731463c5d86dde7ffd8c4c65f95743759', '\x0146bb1877eeba5802bc97629b89cf90dac80642b56c13cc76c645ac96a0088af0e654c2642276ebeb5bc7b24153384376640b3e2a3da327f063948535b5e2f6bd', NULL, 200, 1, false, '\x6be7421e6e57812b', 62, '\x192f77397132dfaaf942a66ec8cec80bcabdb5f9194b7e3ca18baf4285f9bba8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 214, '2026-12-04T00:11:39.75329Z', 'adf753f886199198', 'legal_read', '\x2ece1f4fb1c71a17d2fd418c50cfc54731463c5d86dde7ffd8c4c65f95743759', '\x014dbdf4777ed7e1c97433b17807aeb5f84511cc65c1fe670cdfa5a1109b41d95301661b389cf18cf2790ee0893e7a02e8ec66f4f823b1e7f7884e0c9a3606d3ae', '41330f45422a395581a911798e472076', 200, 1, false, '\x6be7421e6e57812b', 63, '\x6e38d5c67689f273ab324d79629fcfd1fecfbcda6150e62eeb8e6fef0584fe51', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 216, '2026-12-04T00:11:39.758175Z', 'adf753f886199198', 'legal_versions', '\x6de54f6f74f7b7d0fc3da2051439893c77c14d2f50c81e024de4c104966dc889', '\x01a21e1bb50f17b6ff11547f2dd7b4ef99202a8c6a9d00377aecbd59ebd06bd90f531a4cceab26612140c9660a033daf04a110e199dbb162f40098969c96630f08', NULL, 200, 1, false, '\x6be7421e6e57812b', 64, '\x3c09f87272c8e3dffa4bdbec1764e8c23a30e22a2c60566374bc4bfc3e16446d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 218, '2026-12-04T00:11:39.761535Z', 'adf753f886199198', 'legal_read', '\x6de54f6f74f7b7d0fc3da2051439893c77c14d2f50c81e024de4c104966dc889', '\x019d6322369c2533f1ac2b19eea56a64bf11523f5c4d6a3100aa95ed77c1dc9b111318b552044f3c03a61aa66c91b050ef339b5e7563379b765f2b99a295303f35', 'c58f0e61f118beeb2b18a7bf612f1ff4', 200, 1, false, '\x6be7421e6e57812b', 65, '\x36335a023f50ac793e4f081138d7055e3ec729140c04b2933dcbea7a480051c6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 220, '2026-12-04T00:11:39.766534Z', 'adf753f886199198', 'legal_versions', '\x767d52f7f121222c276970a5469c002afd6f3b7d319de39a00749c5707cab35f', '\x015399040e803298a237597bdd49be26632008b1a864a0ffefc567bdeef42524923cc304c01a362d92e21bde0c7199c0e22fc8852922008265db8da6b86d5aad41', NULL, 200, 1, false, '\x6be7421e6e57812b', 66, '\x1d2015e6137610372405a9cbe3ed2dd85542c9cad487ddfafca28fe04397416e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 222, '2026-12-04T00:11:39.770946Z', 'adf753f886199198', 'legal_read', '\x767d52f7f121222c276970a5469c002afd6f3b7d319de39a00749c5707cab35f', '\x019757477b920ab62415bda7ded58de5e3fa5c011e43a43290dee85c81b7f471739d091308e29d2fe0aa3d3ad92507c05b0219ab9a88800ccd15163772511f7e15', 'aea72f096450d673cae8362cd2194303', 200, 1, false, '\x6be7421e6e57812b', 67, '\xbb9727e938e89e563bc4a9b4babb5d6beff29d693985495d8c005c047208a6ce', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 224, '2026-12-04T00:11:39.776459Z', 'adf753f886199198', 'legal_versions', '\xbd3157f23a49e775d8d253cc9cdc376dce0d0346bdbe7ff6f2d4733dc3e700c8', '\x01af7dcd4df1c994cbe04a4466d467cd9ceebea372ac281a3ea1fd525caf3379fdabecb6149e0ec8b5cdc973106cd77dade12aedab8da021adbdafc4be814f0ed9', NULL, 200, 1, false, '\x6be7421e6e57812b', 68, '\x2ccb2a84d70765f54cc5b1a0c1a989583f0c0812bc8ca271fdcb327468b6ae11', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 226, '2026-12-04T00:11:39.780178Z', 'adf753f886199198', 'legal_read', '\xbd3157f23a49e775d8d253cc9cdc376dce0d0346bdbe7ff6f2d4733dc3e700c8', '\x01fbd379d03c7b221495031f87b3bbf000910f46853762986dea50555a9c890634c03f177a610be7de77c4ef98a502deb9c1b6d8080dde39b0042798f279f4f459', '62ccc1e910a72ddb4af6413e862cbf07', 200, 1, false, '\x6be7421e6e57812b', 69, '\x750a22bc31d9097f0f34ea1f74f87dea7be0c0cdd5701ae16a0d10f988014d6b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 228, '2026-12-04T00:11:39.785713Z', '30659704b65d4afd', 'legal_versions', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x011cc568fb659f37ed1a93a0ee16c3bbde8280a292cb107223ee7d8d6c9e0d59fc5e25cd58158a318ea93b9101f96a8f4a2b1d4b77e19c603b16bcab98fa8ebdca', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 43, '\x65c3ccfe156c40ad3377af2db95f719b114b5349e43614476e4c46da1c5c9023', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 230, '2026-12-04T00:11:39.789265Z', '30659704b65d4afd', 'legal_read', '\x822547e05879e4183c623f9bc6419bc764b75f35c5e144b7d05b725b1dd37042', '\x0105845ab712975123b0a9fd1e46e49fc841fed938be28612c08c717055c8f2278c2be38706e77271115e41ca81ff402e93cdf8e732292435f687783331111ef90', 'b30a97d67a4f8b319b1ccaa2f3d6d3ef', 200, 1, false, '\xb97ee08dc11c2eae', 44, '\x634a46509c46d8adc61755d29f774ed142f2e35cd5b1b4a7ce112f1ef40cbb0d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 232, '2026-12-04T00:11:39.795536Z', '30659704b65d4afd', 'legal_versions', '\xc4fab0317977ab92cd53bcde4d00a28ff789330069ea1d16f3b0433d71fcf6f0', '\x0143f3c09d6fc0551c7274ad2aaa0952cf01a0c1b5ae85bda8da557149a45e29dea069b817691deecbfc0d926da0d5740c56a37f7b8a37fc919288d26d5f393c28', NULL, 410, 1, false, '\xb97ee08dc11c2eae', 45, '\xa2be58330f5ff0c7d2c2fd652f989b8ae74616c80f6f1d47db292ab37350e2b2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 234, '2026-12-04T00:11:39.798767Z', '30659704b65d4afd', 'legal_versions', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x01efb5a6ffda9de0b5f7491c69bc24291562aefd1f68958b81c1db8ad0804880c68c5ee956b313bda0032e1e9e8b82d696e4b120ebf02ce8287513e6ba552e7867', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 46, '\xa55926e404187937dca4eb95dea69f149215a3ac67ae2658dcfc50af1acdfcad', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 236, '2026-12-04T00:11:39.802277Z', '30659704b65d4afd', 'legal_read', '\xb355676cacd325c8790cf6d9bcf949fb3963c6544af92aaf3796055f6872a09a', '\x018b435bae5a95d89207d3d8a7b663b7f3dcd1d875392880bed734be5b946a68282d69c43863c083d2356e25f3cd342374732f16e613c9fa21784760b7eac0c2ff', '2c5b0d1586282936368302328847729c', 200, 1, false, '\xb97ee08dc11c2eae', 47, '\xd8b48b27d93bc286a0540123ff7bdbe9f7acd9fd78f98ae9ad9c112151fa890c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 238, '2026-12-04T00:11:39.807526Z', '30659704b65d4afd', 'legal_versions', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x019e6b78fc5afa26e5f3981cc21d7a5d4495c5509ac9289023d024ccff17392ef416b45f03261a40b9fdf5feceda9306cc3f83cd98e8ee04812576516914ce5d18', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 48, '\x068e37c568c14f474209532c4dc328b74ca792d1c8859c3b5511d90290a836c5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 240, '2026-12-04T00:11:39.811295Z', '30659704b65d4afd', 'legal_read', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x0107431b5b153b6aca92fdb98598956bc0c689eddedae2051b4496ef199759a386a6472ec9a4b3c937f504e8d1aee0156d1f77ec98b2e21fc750647a887ce0911b', '08f362731deae81bddbf58be6960ae65', 200, 1, false, '\xb97ee08dc11c2eae', 49, '\xd08571302df284b8bf2bb88c2da938c4eff19d77dfcd3ef9f973d6dc88a8fc60', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 242, '2026-12-04T00:11:39.816546Z', '30659704b65d4afd', 'legal_read', '\x5b5f5dfaa7db9f7d2a1873fa1c0eeb53718bf9120ad2d425814b067813fb89b7', '\x012e7ad5f30ca921daffad6c4b2f196630046739ed0db8e6e3b7c3ec779286d500e0bae6afb1bf1214082b885d09928fd4721eb3bd097c3e0d1426c50551aadb80', 'fb45fba818ae2e87d58aa9eb0ba7c25e', 200, 1, false, '\xb97ee08dc11c2eae', 50, '\x49f7967a01f282d557dff36be4badcaf071c0db0d04c3a10aaf0a38408ef0021', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 244, '2026-12-04T00:11:39.821581Z', '30659704b65d4afd', 'legal_versions', '\xac78d515dfcfe082541682d8ad8cf9f811292fdeb3999604807dbfbba1062a1c', '\x01d81d3d8f3f75eb6e1f9f7eafa670db9515373fda5a4a8eac139be35616802806be55605010bf36c63b9e89018cee9e0dce425633f833e3de53bbae87f34bb77e', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 51, '\x79e33dc35ec83f938ea4272a8d0a07840682e738f5583961f0d5d63c3641ccb6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 246, '2026-12-04T00:11:39.82515Z', '30659704b65d4afd', 'legal_read', '\xac78d515dfcfe082541682d8ad8cf9f811292fdeb3999604807dbfbba1062a1c', '\x0199370505c2712cdee0d53fb370d9792883f042bbfac44ca856cab5bb46d8761a175f8fa1a7bc6454d9c5e64e600988962b28a93cb0f2f9884b790ea45d189411', '157c9c6ccce58abb3a315654a0b199b6', 200, 1, false, '\xb97ee08dc11c2eae', 52, '\xa6d2c8165d7127f0f7bbf0395a806a5d7f5b703de12542240126e869ce8326d4', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 248, '2026-12-04T00:11:39.830437Z', '30659704b65d4afd', 'legal_versions', '\x5b785c91e86156a911d6a232dbedd56e1881efecd34874ddcae8fcbbca0a01be', '\x019109954e4ab7c76e6f03be3ce57aa1a8d75f79ae9b6f7becd54b07a21b5a53288d872216948b0d1ef3b8d6bbb6573604ae3556862b0313deaeff69874e63161e', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 53, '\xc107746f206c40a6583455cf3663a18aa421d039832e47013f1e9d70fbe51a81', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 250, '2026-12-04T00:11:39.833928Z', '30659704b65d4afd', 'legal_read', '\x5b785c91e86156a911d6a232dbedd56e1881efecd34874ddcae8fcbbca0a01be', '\x01bc56e8bfbcbb8697389c56768782490407e5a3b42c1986ba6abb89efa4514f4b41e0e9eb57825cd99cb6c38d858c6b5d2198e9dd4ee7e41a4dfc4e65f03a691c', 'f671c2edc46fcad9728531f1f44381b3', 200, 1, false, '\xb97ee08dc11c2eae', 54, '\x1b4a2bd264d47d69e51c1539911e3b81507ea734c5a4e22c4a7c7000acb8db63', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 252, '2026-12-04T00:11:39.839139Z', '30659704b65d4afd', 'legal_versions', '\x490c20046482713ff68442aaa9d2a9459aa93c99b2248c37d1d12002e5a041a3', '\x01ec93ad6c0e70817a8210c514936a4c2da52fe99d992eab8f678e88db1d24ee91c30cfacffbf7fe815158af2b5145c85a78557f6dfe10644f25cfbe2c797f3eb3', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 55, '\x6b7f8c5bdd1f529b78a059e0234079fe5c7901c991c64e5a5741e714a743a26f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 254, '2026-12-04T00:11:39.842855Z', '30659704b65d4afd', 'legal_read', '\x490c20046482713ff68442aaa9d2a9459aa93c99b2248c37d1d12002e5a041a3', '\x016df4a9d8099a4512826ba2fa0531f01deb09a260d123ed00d23701b8af2819cac2b33fbcbe09bd1e36389f8b552374439b274eafebba9b1db8d74c767f8d9f10', 'ac08a1281ecf33dd19474e0aabd6a42d', 200, 1, false, '\xb97ee08dc11c2eae', 56, '\x0828bc87179f3badc8bdefb789eabe4a41b1de4abd7f28f3a9bf8086b86ffa98', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 256, '2026-12-04T00:11:39.84805Z', '30659704b65d4afd', 'legal_versions', '\x63d9a05decccec4b16c34eb9de71c8eeb7cc7bb1811f1a1eb7dafb449190ec1b', '\x0114e0edfd0645992a364d4096f3c401778b7aea2246b02805d89b6ac7c42591f07657247a3ddd319bec4a2114f9a5b89ea5c736090c29294483a7a1436c4952de', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 57, '\x3925d560ba18dbba56cce1179cba145a9825f7796f2bc3b7943f912f441e3b6e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 258, '2026-12-04T00:11:39.851688Z', '30659704b65d4afd', 'legal_read', '\x63d9a05decccec4b16c34eb9de71c8eeb7cc7bb1811f1a1eb7dafb449190ec1b', '\x01ccee55d5e33342cc15a36229d08ffbf6adf255ca327d998239da93bc9ec70ad068aa97ed068acc36a4e32ffeaab3d7519bbd16b2f5972b7e0284995efda08fa3', 'eb299c997f674de190ad9572fc81a869', 200, 1, false, '\xb97ee08dc11c2eae', 58, '\x621a65f82e8969e1b4b5ac96c85d45e50363e4f735a194cadd08f48c55e10737', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 260, '2026-12-04T00:11:39.857178Z', '30659704b65d4afd', 'legal_versions', '\x91153ee8d69a198b4b2d3ae3dd02bf635cb8a8171b173a5c760ef8a6b3572f2b', '\x01d5faefc323d695b10b46e93a8bd4148239fed90f45a4f3c3f0ae94e7fa057c6a6e5f6f1a9ac3c626242aed56ac154a5d383e5863fdef9ad3570d2a5975946183', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 59, '\x5f7b9dcd3d3060ff26faa3af39da7f8d93d33ace1394c13d9895ba37d8fb2e6d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 262, '2026-12-04T00:11:39.860797Z', '30659704b65d4afd', 'legal_read', '\x91153ee8d69a198b4b2d3ae3dd02bf635cb8a8171b173a5c760ef8a6b3572f2b', '\x01b22e258b1ef8393a1ca37746335c5a7b4367dab6e08549e6b3c1afca2d2619b7d18568d6bc87f7a56ffc26aaae890cc4456b1d463925430ff7fd8d1ed55162d4', 'f760add06ba8fd14e31916d7581c37c4', 200, 1, false, '\xb97ee08dc11c2eae', 60, '\x43a36fe0f902feba2fa17fa4163ce73ad135a82716a3b6b053a5ff2f5ca84352', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 264, '2026-12-04T00:11:39.866178Z', '30659704b65d4afd', 'legal_versions', '\x22c3afb34aad60e51d4a2bdcc9602df089d71c165d9deb406943fa172a713f9b', '\x0183585b3aff44704de55b58eb74f3cc3d5504ac2b389ce463b60e30039b5fa0f8a788dbb7fe0da47f3561d018e72567d29d5eb1d00079720ea2b737763cabc5ac', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 61, '\x72b943402be1c8f0ac64ac5c05a869d599927247e2a17e94925f689ecea3526d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 266, '2026-12-04T00:11:39.869816Z', '30659704b65d4afd', 'legal_read', '\x22c3afb34aad60e51d4a2bdcc9602df089d71c165d9deb406943fa172a713f9b', '\x0183b3495305937fabab7c3cd20478b981a0ffc0625237005183c1ee8c9a426b0ed761e19c438a95fb34e44ad8a110f6b75b0f96d0656558bea4c525b116c872b3', '826396410d583b0177ca153be59baf8e', 200, 1, false, '\xb97ee08dc11c2eae', 62, '\x7fec8671106732250ea4f2f0b21d9767c3d10ae7f249797149a1d6c8bf862972', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 268, '2026-12-04T00:11:39.875124Z', '30659704b65d4afd', 'legal_versions', '\x2a90d505cdc6ceec3a0f4fd25761ceb80cb03d3b78fc0c6a403b7925247ce1a0', '\x01c1daafe4f28e016b1555ab31c9b99bac87163f710172059bc123dd7352e821487a2c13c2db5c82e6cd43e9031ac588e6c0ca72b856aa501d8016a1ec11d4f8d1', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 63, '\x0f131228b6192b0743bf936785ee1a6cbf173fd6cd69edaf892f32d228d111f2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 270, '2026-12-04T00:11:39.878725Z', '30659704b65d4afd', 'legal_read', '\x2a90d505cdc6ceec3a0f4fd25761ceb80cb03d3b78fc0c6a403b7925247ce1a0', '\x01e4c0253cf093813915d33731f73e1d8f98d49ff9cb6f9371b010ac12f0222258ea2aa2c3899e9ee0def760a6d7f66ccf08a366c37ae7e1ce8cfea77df8b0913a', '0ddda8712105666334ddbc8d5981e7de', 200, 1, false, '\xb97ee08dc11c2eae', 64, '\x6b92dbf645ffdaa1fd5bf6960d36807c2acfc57ecdaca5f05f9e878234a7de13', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 272, '2026-12-04T00:11:39.884373Z', '30659704b65d4afd', 'legal_versions', '\x9c1e55a830ef33ae3fdf5ade979a85dcfea262f46e0eb679bc70a5bd9af8493b', '\x015c600daba6b00295702fc1676ed0987c3e267b086ea742c5de9d9a43722c3dee9a63f48981d63a4af79c0473b1d84ff9d18fcc460dbfbbc09e6f2a00fd8f108e', NULL, 200, 1, false, '\xb97ee08dc11c2eae', 65, '\x63a7742d942903c96241a6dc672a3fd434434235df3b8525f52686c78407874e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 274, '2026-12-04T00:11:39.888018Z', '30659704b65d4afd', 'legal_read', '\x9c1e55a830ef33ae3fdf5ade979a85dcfea262f46e0eb679bc70a5bd9af8493b', '\x017bfe99b35e6a8786861d35790c750fae3eb4a4b1869b53014a6e54536555dcb718dab94557c367c31b34adb51d7c4946b6280a90779f21c69f31e48f26518b46', '92df450e9445561a210dade78ac80777', 200, 1, false, '\xb97ee08dc11c2eae', 66, '\x892dfcf351d1f8fa739cc35314898a091408b87d09deb521742b91b0a1bbd758', NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x6be7421e6e57812b', 1, '\x0124060dbe19447eb35289a7fc97de657ecd4fdb219392930f92e9d0b7e5513e257fc21c7665b828e1a860335a545f8f051c93b173e7d16690d3c15b05');
INSERT INTO vcon.audit_key VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xb97ee08dc11c2eae', 1, '\x01bf6939f642967399e0bfb7085555d5a41fdadae5677ccec39990b6e86b82e6659a01129cfc1df016eb11fa25a1605743a6f175a7042343cc8860c804');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x7d1bc0fbafe8d2c0', 128);
INSERT INTO vcon.key_use VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xddc5e2c62eb15c74', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', 2, 1796343098678785000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', 4, 1796343099074937000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xd86df9f0213975bb', 2, 1796343073012258000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x5b0e7607962f4a18d7a04139d2e34f9f', '\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x01363bef4aa4ad1d1173604f7bc6fc35ee2e05313aecd9154d712de31f2bc41f7642cf', 1796343089687154213);
INSERT INTO vcon.membership VALUES ('\x4d9930a82a4dad46420ddd5055ce86c7', '\x774d3e9b9c88f9113e82493abaab7605', '\x014d084ed44b9da992f567566dc389ee66f05829539f8709921bb3448c100a107400a9ad', 1796343091239315378);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x577c118b2214c4ba575002dc34b489c2', '2026-12-04', 12, 12, 7401, 1796343098225891213, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x499c26eb17f3ece88f3931f9ccac0743', '2026-12-04', 10, 10, 6237, 1796343098711095508, NULL);


--
-- Data for Name: pending_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: pending_tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: pending_write; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: purge_pending; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: registry_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.registry_key VALUES (true, '\xe2fa77fd6b45ea6c', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-04 00:11:10.655439+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-04 00:11:10.691302+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-04 00:11:10.700221+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-04 00:11:10.700981+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-04 00:11:10.705266+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-04 00:11:10.708986+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-04 00:11:10.709689+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-04 00:11:10.714588+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-04 00:11:10.717374+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-04 00:11:10.717941+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-04 00:11:10.719145+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-04 00:11:10.725887+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-04 00:11:10.732477+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-04 00:11:10.735323+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-04 00:11:10.738048+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-04 00:11:10.743712+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-04 00:11:10.745303+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-04 00:11:10.750627+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'd94b3973cfed8779d1ecf8b2da6dc5bb');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x44504aa8c86c48ec1d1fc965e7a79f510bdd9b740031918b0e62205309c7cf8f', '\x01e11b3f5e440b62507d553dceba5c0fd6b9c7642ffcd5d62a0da522d96b66fb8a7efa8af4', NULL, NULL, 1796343073044436000, '\x7d1bc0fbafe8d2c0', '\x01f732b1c860302f96cf728b3b737d06aa98657572a3480d759f90d52b5b198cfb808b0239e921c28b785fb40f27fcb18a4e1c09681ed8b9aadb72bb35', NULL, 1796343073044436000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x23beee41c38c6f2299b81762d050aca0356b0ea7ed57b000f3ee8cebca7c3c6a', '\x0171eefa9f9f67b4849869188b7775893016a1e45fd0174456b7b05c454d31f58bbf2f3ca9', '\x01fff335e8c3a7f484b01c9df6a74b6ebb46d026a1c3390f4f71260d8ab26b', NULL, 1796343079045011000, '\xddc5e2c62eb15c74', '\x01d6a94308bba8b47072d45a3857ff75891ab80082ea074f16300b251fbef73751d7f8e5ae2867f59926fce061d41efab13a8ce87c4b55cb0e5b0c75f2', NULL, 1796343079045011000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x127c1cafd9852ab8');
INSERT INTO vcon.tenant_catalog VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x4fef0aa5e4333b40');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', false);
INSERT INTO vcon.tenant_lock VALUES ('\x774d3e9b9c88f9113e82493abaab7605', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xbe40b3a4083bca667513ecff5a6dd0606259f371d793876e48bd8cd027f6bcf7', '\x01aa7df4fd83500e8f0656e1d8d94b0146a604e7436e220a9e570d2c1f3d2a0247bcf2c94d89c8c7c42f5b8863', 1796343093614301000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x5b0e7607962f4a18d7a04139d2e34f9f', '\x0169278fb9f7de1ac84b78913c338244c5284fcbc7a6e29d66a7de350ed4cfb4644cf4fa8bed0b2c8f7282', NULL, NULL, 1796343086726658084, NULL);
INSERT INTO vcon.user_account VALUES ('\x4d9930a82a4dad46420ddd5055ce86c7', '\x01d877bb4bbd553991166596d2164d9044aabc6b7204b728fed91ee3154c4aad1dcd64e28fcfa6685019e30c', '\x224051bdeba92546386b41e24563ac0d2802b813fa2c98a2b284339b2e04a622', '\x01008d98734f6b496f3b58f68903a0938a1c24ba65f139028e37aac1e3628789a8248b457475fb29829db1e9b6dd27cec78dd02547415c5b7a192a88ab83ace9', 1796343088166381722, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xdbd62653c1210a92344a0ab78a5695ccef6f7326206f4370d076d38939ee7e94', '\x010725c21770b967e65ef61e423ad5e71b8551f619ed179634894edb93b8c1ebde907346cbc9af1eff9b8c5752', '\xe9383e64cac3f2087b99fc0fc217547d', NULL, 0, 1796343093337385000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x45dd28fb5b85d401f9c2c2ac0779baf3f7347b13dd66f9e687241225f7298aee', '\x01cbb10bc3ae89950b16f9ab2f1b3cceda0deb4d81d869662d9c2ae5c48e1cb6e0c2f340a2f5b5c668ab843d93', '\x2aff3a1d305ded20cfdfd8cfc9d5b91e', NULL, 0, 1796343093352800000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x7a1147273d76d0a5923d93966da7c14bb24d7ba4bc7d49b5cab68d1d7ea18622', '\x0109833bc0cac3146f8476321ff8fcce8facd96900c38a354973a5d3f4520c8a2669da83165bdd1d69eda7ed08', '\x41330f45422a395581a911798e472076', NULL, 0, 1796343093366955000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x59ce7f067aa10bc0b74ca09a4cf0ceaa437601ca7feec3de51ac688884b7983d', '\x0121aea93904e7bb37686a740b5b6e3bf8c489d8893669a53d683f208083d3d42e98d2c7a053c52754b95b46d9', '\xc58f0e61f118beeb2b18a7bf612f1ff4', NULL, 0, 1796343093381214000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xae46ae7af2fdb264182d705bdb1f489efc034c427db67d1c4d17b68854e8c3e3', '\x01eb06d2c178bda227c2f00b482fb8349bc4cd070f0fd37923210fd41f7bc922526175092de80a2ca9312d9986', '\xa0e1ead1cca6264427532a7e189975df', NULL, 0, 1796343093200890000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xd3d2e547f5411ed7edbc74a9fdf63c0555930d7d4c1fce1a83229892554922c7', '\x01d0272a92410cdf5c1d5a55f40169d6c1adb5b4a6892905388dd0534e0491840a3ae03044878c1cf49bd495b4', '\x6de465afbf279694e5931287e2731e88', NULL, 0, 1796343093224861000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xf1a4b8acba02aaa4f7bc1ad9b206abcb9055a8c8f647b3958a405b406e9d1539', '\x0180d1e8094ab72618e9dc5b4eba5fe1756a40744405d1dfa8aca0861a6d398e536e1a261a13673f7a9a4f2f79', NULL, 1796343093420052697, 0, 1796343093239942000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xbd20dbe327e60f54ef846d4562b114a1c4f28cc3805e1857ae3abdf1d4a7d4a1', '\x01e0c9691afcc4173c34357b3844022ac1632b9541d5eb1be5fe727770b00db8459b979fd09537d583d5d7b36e', NULL, 1796343093426440130, 0, 1796343093263416000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xc710327a32f7ceae28787c645a9e58357f4545fdc5607c46445bd7e03dab6306', '\x01206141f20115ab2656eeca1cf0361549f4580101998a624f4cd2bc8bb6ffb7e3a04af57bdf1d41ee154ff11e', NULL, 1796343093436365042, 1, 1796343093290990000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xe91019ebbe4fce305df319dd3f093f9782d4b0be910e8a83d0ad15156eda3bcb', '\x01613d3033eda71b1249818202317b36b2b2031f7da71d59bc3944c66c4694af6c132fb9893a8edc9b2c11af07', '\x435e17d70b5d0c4551c22963809888b6', NULL, 1, 1796343093316652000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x55597390909e557210d0754c24292b405491e0e119cb981d089cbce9a7fbf9b9', '\x01718b0678544b6466e55af94df3cd04ba46e687b6564eaf4660772b48fd69d6e6191bc27933aa9bda5f5a4a4f', '\x157c9c6ccce58abb3a315654a0b199b6', NULL, 0, 1796343093519843000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xe6b3dc5bb4604cc7a000fc201ce00ef99fb1f57a17cd4921dc23c34b5865e30f', '\x01d4af482d38f1e165b6e3acda773c2ca3307f0538a2c28528021d6839003a220992899b4ac2302d38506357c6', '\xf671c2edc46fcad9728531f1f44381b3', NULL, 0, 1796343093534157000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xc7c5877246a2aec2ba985de955c6e725d4ac2eac2272a07ec5b5c238b42e4efe', '\x0115e5c7a68af0f4e21096316f792bce5aad2ae01e8973a0f7b571ccc26f74044cbb43b1969eaeae4473e6e77d', '\xac08a1281ecf33dd19474e0aabd6a42d', NULL, 0, 1796343093548179000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x618b4cc21e518f262d02992b2c58e349f53308c63a22195592549efa259852c7', '\x0139baaae39e59b46f721f17b5e26cee3f990afd888c2ec40eccc302724c0c5dd6ced5c4cb6e710581ed0db0fe', '\xeb299c997f674de190ad9572fc81a869', NULL, 0, 1796343093562006000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xb2a4d79952dab7da9b51fa38e761cf1b8305ff07105c5ad5c2881ac5509c9586', '\x016f3ef583aa32c79aaa854cd32251a7ca47de4cf28110e8ae5aec2840e5fd92261fc82101696587f5d7eee65b', '\xf760add06ba8fd14e31916d7581c37c4', NULL, 0, 1796343093576094000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xbfbf4f238bd297cb92da5fa1829db21ff5b141db8f1dfa0ccb91d519e21f8895', '\x01ebfe022debe53da011e70e2ab00e6abcf52dfc8244b2cadf2bc57c0a6f119b70d674305ddf1437a5c8f753f3', '\x826396410d583b0177ca153be59baf8e', NULL, 0, 1796343093589809000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xf6b03fc2d64fbe24a90509950895659a85c5fdc6ba6231db27c883d076d190cc', '\x014aedb095652d00bc31aa7f3ecb00721d90833106624a523afd45ba042105e6ef5d5eab7a655b3f15b1fcfe3e', '\xb30a97d67a4f8b319b1ccaa2f3d6d3ef', NULL, 0, 1796343093455187000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x4b3c78d943befc8649dea58c2f221003474cc987a2b8acf70eb857036e4c03d4', '\x018553facbc2372220958decc4e3985070b1478feb85f08fa418a98818931598bfd793e08111add7786a14444b', NULL, 1796343093664423651, 1, 1796343093488584000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xc2806397592094caffd0ba97bddfc3a6c7b2233acdbfe4b6f9b8eb0043f7ee09', '\x012f142dbbeb017601407dc87244f32e9a66ad15702283f7ab158ba7b4ebb0a7649239997ce45e262cc6a092e0', '\xfb45fba818ae2e87d58aa9eb0ba7c25e', NULL, 1, 1796343093505747000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xbf24024c74e009648430635e6149eda3537c74c1fa9b3fe5aa91312fdd866ce8', '\x01ef5c3619ef9b4079dab7771c79a19d016a993a03ac92958afc26486e3352d66e4ce76f2e61a0143f62efd7dd', '\xaea72f096450d673cae8362cd2194303', NULL, 0, 1796343099618634000);
INSERT INTO vcon.vcon VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xe7d47c99c8edcb7d879bbda4078905be8a7f550de1096dc8afc7918accf4d987', '\x01704951bf9f295b2ec43c1043c27a483dc0f961c0e1fb731c56723b64127d7954463cc8ff7ae99026b0ed1f79', '\x62ccc1e910a72ddb4af6413e862cbf07', NULL, 0, 1796343099635476000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xc71c0a5acbba246c7ccbc9b05ee62ee9bdf9ace9eceaaf0a5477ab6503d79df1', '\x01b3fb4a0359d2039104c296d04f4d597187b4f3ab714b43b0d3673c3921803caa14455e8b0a7f886c51596c0a', '\x0ddda8712105666334ddbc8d5981e7de', NULL, 0, 1796343099650950000);
INSERT INTO vcon.vcon VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x5ccbb7984cc489144e368b4afb949b937df13eb1a66e85cb59025916f3d9d2e2', '\x017268c65410c332e05ecc4784d5a8ea673d0eaf3e17d54b5e97371f5d855d2dee0ca9a9b383dd4005b4a6b181', '\x92df450e9445561a210dade78ac80777', NULL, 0, 1796343099665816000);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x2c5b0d1586282936368302328847729c', '\x4b3c78d943befc8649dea58c2f221003474cc987a2b8acf70eb857036e4c03d4', '\x0183e378af9b5f3b939ed8a64da8590c676d705efc658d1112b81f06a9ca140e027f34d7e6', '\x01b9174924c704ac1fb2e5358b3a905442c9be16f1ef8d9d5214f2e96459', '\x01fde9cf55bef2cf39feffd17243dfd5f3a36507b5f4e4c86929f1c3a066cdf34c9abc367a', 1796343093488584000, 1796343093664423651, '\xddc5e2c62eb15c74', '\x0178d5bb54b996d4a033b964b15c2aeb411c168d2b974170eb5eac0c98ffbf5a04133277cb734f9911ba95a134955cb81335d1338605b657dcd18b9249', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x08f362731deae81bddbf58be6960ae65', '\xc2806397592094caffd0ba97bddfc3a6c7b2233acdbfe4b6f9b8eb0043f7ee09', '\x018753ebc95a917d4cb8f7142e0e8797b14de8e060baec7df436f5b5bab8641e8a7b2d056f', '\x0111d9904f12309587b558c25c33d2f9f10ede1ba2683130ccaad8824ab0', '\x0154fdaa9a3f48a37ae708d85fce652bedd129492428a3c5a6e7d807c144b688fe6cce9e55', 1796343093505747000, 1796343093683211000, '\xddc5e2c62eb15c74', '\x019ec60c1c2d19e2245d815296d58c574ba03711d214468ea6378002bfca6783de79cd049435f7a5213df64a86fbb968cdb18269a4b19f242fbb9908bf', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x157c9c6ccce58abb3a315654a0b199b6', '\x55597390909e557210d0754c24292b405491e0e119cb981d089cbce9a7fbf9b9', '\x01bf9549648e17d8c79a88a4bf1257cb683ae4356fd39100caec9687541b4d85273963744b', '\x01f6cf0a1c476c844d3ab3cf1a542e6cf18734184022c9c28ae03c7b369d', '\x01607311400f4688fe737970f8b15d2f971b8985350d6ed955b73e52e81eb2bca93360028a', 1796343093519843000, NULL, '\xddc5e2c62eb15c74', '\x01b66d0a4f35aa4c7b91fb29e5ef3ca6e2d99b38eb51085fa5e48567807ad5fe8fe7f80ad6d81c328a7cda3e3eec8c88699a1ecb41bed5e4a8a88b66a0', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xf671c2edc46fcad9728531f1f44381b3', '\xe6b3dc5bb4604cc7a000fc201ce00ef99fb1f57a17cd4921dc23c34b5865e30f', '\x013dc6a3f1ecfca65b8cd2cad79c9a878b0d6d74e415824ae0cdad33603c9b5f12afaf5cac', '\x0128e6f802fa2045060aac090a94b1b984b9e357c0b50148d0a73cda600c', '\x0182aeeb2268147eec96df5485ecffecca5b27c509ba9b4f8aa574ee345340bdc111260b2b', 1796343093534157000, NULL, '\xddc5e2c62eb15c74', '\x01cf79c922d2cbfb21cfe2fc624627d0507ee5f775272d1b86d695011acc2d27e1ca91d228dff57711cf9c87dbe741b61e2f86d09fdbd714ebca34a20f', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xac08a1281ecf33dd19474e0aabd6a42d', '\xc7c5877246a2aec2ba985de955c6e725d4ac2eac2272a07ec5b5c238b42e4efe', '\x017eefb50c883c9812ea386f7340b85b5fe3091bcbe1df7524e078855b716cc5f1f182738b', '\x019b59254c537826df5eb510246fe020cd01580bf3090b64d7bdfbcb8870', '\x01d18049ffb30698a87a2276439a87910781f9efee1525af595452cc3368ece47bd8cc87df', 1796343093548179000, NULL, '\xddc5e2c62eb15c74', '\x018819d7fc518b2231ae9872c2ee5f1ad57328eb2689ce558f2d33dfe0359a46f0e851afda74c9461f4d75fbd345387a97dd2e3607916121726d8fd413', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x7354a2a229ff01b691687b1562434d1f', '\xd3d2e547f5411ed7edbc74a9fdf63c0555930d7d4c1fce1a83229892554922c7', '\x0111317a52d6ae043ad9fb760e5c54d22ef46c0332475a97c1dfcbcd26209358c1b531284c', '\x01f0cfb7a95272d72f7fdbc4bdbad444707e3a8714b77b8c2d644d29b0bd', '\x016fa893728ae5907aaee43edea5e4f76a80fbd134e84804af1428af6a42f1d08a5588bd65', 1796343093224861000, 1796343093412142000, '\x7d1bc0fbafe8d2c0', '\x019220efa09ad696bbb1d1a3e5b7aa4388972503ba0886ddc17fbadf21e5e70b0cc633f606dc8aca963fce6ae5ba87b522adbd53361f3258c79af22456', '\x577c118b2214c4ba575002dc34b489c2', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x96e752590f15be0aa991793942039309', '\xae46ae7af2fdb264182d705bdb1f489efc034c427db67d1c4d17b68854e8c3e3', '\x0122323a6b283e759a2ee08c18fea75063324baebec4121d5c1328e6b6a5521bbd2ca21482', '\x01b1178f0799508b6b617ab1f067fbf944d1f0ff90c14b0665a9402b017b', '\x0188b29bc89b21b3e4afc51abe5a32a06bab375f39abe902b6d43b84bacea936548c0d3e88', 1796343093200890000, 1796343093396301000, '\x7d1bc0fbafe8d2c0', '\x0127ce01e6af077e844d9851e57b8e1dca227b56717bd5b344dc1f47d52cbd03a8806ddeb9629326e78bccd9915c5ec68fd31524a513f388993a1ab8e6', '\x577c118b2214c4ba575002dc34b489c2', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x3f3b1d2f7b9435b0ceca7e56f45f2297', '\xf1a4b8acba02aaa4f7bc1ad9b206abcb9055a8c8f647b3958a405b406e9d1539', '\x01b507d7fc258255c41b8c7eb7d83be03705a6a5e6198f2b2aa45dcf2eaf540ccde8a25b20', '\x01d8863b36a55ddbdd0a6babb7a7947a68dc6dd513d07e76a99414fc4193', '\x010debc4bd3b8909acbe4e27a2aedb43eab2e03d8394a84d93d47a6ab66f882e859847d9df', 1796343093239942000, 1796343093420052697, '\x7d1bc0fbafe8d2c0', '\x01e886f313176060c534a41663c63535cffdb8cd6d67b64676f1fa82429fd0c27d9d5d7f7b7135b3f52103a37c797e3edd56a20b4ad9345d4e3767cdd3', '\x577c118b2214c4ba575002dc34b489c2', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x45351e00ae3087db71a5a48583737e8d', '\xbd20dbe327e60f54ef846d4562b114a1c4f28cc3805e1857ae3abdf1d4a7d4a1', '\x01ae442d372242159c8ee74b2c48300919d74591a601843cd77c71474277329e7637b8a8c6', '\x01392bda8603360591ae6443bf053108dc4c1b627005de8c1639a794255f', '\x01249b20a999ed03fccfb6f54fd5559fa1ef6f86253a44997604ec5820812b1869236c6640', 1796343093263416000, 1796343093426440130, '\x7d1bc0fbafe8d2c0', '\x01df43a0997094ac392b2a71be24029df05463a79583894f7bfc2adb3998ba8325d77365c3fc905276a52c01487c2bd7f732dabdfa89adcfe418510364', '\x577c118b2214c4ba575002dc34b489c2', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xeb299c997f674de190ad9572fc81a869', '\x618b4cc21e518f262d02992b2c58e349f53308c63a22195592549efa259852c7', '\x015f3eaaf7f0e747a8a15734ce8cc5680c73fee3ae202f2d6a8ada6fff73ab05f275c42aea', '\x010a9413820edfeabf83664d110bb6fb106b8a9908fb98dbd832d3bd92bd', '\x0174227193af8457de05ac33a816127006a3d08a76941559d57acd3ddacf821b044146c860', 1796343093562006000, NULL, '\xddc5e2c62eb15c74', '\x01adcdd82a25ecbc7b2f445d7f780d0dc8038d830b00780faa30422c6ef3e863c162c066bde8eed551c67986a785fdba9731faaf0f7e8b98621ff1f76f', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xf760add06ba8fd14e31916d7581c37c4', '\xb2a4d79952dab7da9b51fa38e761cf1b8305ff07105c5ad5c2881ac5509c9586', '\x0138b68d017137b8ee17d174a2952b214ba9770668f4fde0fd02ef690f16d5e0a014a4adb2', '\x018334373a306981691a3d23ef72e51f5a6a7b465ec062cf008bde9272c9', '\x014d222c8860cfe264dd2f5065da5e390ec7a01d48f9a5c5fe8d1437574cedda955524d2b8', 1796343093576094000, NULL, '\xddc5e2c62eb15c74', '\x012d685c3f37602f2cd92f8b62b338b9544c0507d19dc7ee2398523f3c1b9f77ec2ce05f879842686da3c584ad04ffeefa90f7b2a4dd04f68b8f8cec38', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x826396410d583b0177ca153be59baf8e', '\xbfbf4f238bd297cb92da5fa1829db21ff5b141db8f1dfa0ccb91d519e21f8895', '\x01a496a770c256baf5953c27cbee01622909dbfa68876995d1dfc5748e14ff5d5a7ac96673', '\x01061b282d86307e5ef48e37f380547626494b04a77a0b4199714069b484', '\x018a4fec964ede382ad204b628a1735c7adfd818a71189cac50551b41e7e120a41932882cd', 1796343093589809000, NULL, '\xddc5e2c62eb15c74', '\x01afafda6cc508fcbcf91b35683c6e8f52f900770538692d65383ffa1a2aefdf6d3a3c0b9773bf74e4d80dd62801966b54a1889d1a2065d0c5b7090fc1', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xb30a97d67a4f8b319b1ccaa2f3d6d3ef', '\xf6b03fc2d64fbe24a90509950895659a85c5fdc6ba6231db27c883d076d190cc', '\x014c6b493521d5a61eaed2cb06b307603c584648850c0495d7ed7b9491183c078f3fa8c220', '\x017a130d70452178c3e47de10e76a89d30c86e01b867adb4f53f5b92505e', '\x0102064b4329350782b42b2693257bb7c9d62187a3f27b8a72b502c5d629e1b3808d435883', 1796343093606585000, NULL, '\xddc5e2c62eb15c74', '\x01656cce887dbd263e1f420ea5e99f87739348613285ec431b82656bcbe3eb73c960d3b4177b2260359df2e4d866e250594f1c00e21601ee77ce5e6d4d', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\xfb45fba818ae2e87d58aa9eb0ba7c25e', '\xc2806397592094caffd0ba97bddfc3a6c7b2233acdbfe4b6f9b8eb0043f7ee09', '\x0150c69d34b75f685d54a72a098881ef1ddb13f0b5749c4371e24e8f9d646acae8019d0774', '\x01787271ef539bb34cbbc796fc258732fc5d410fc276edb4647e0a4af8fb', '\x01224708d584515f5c16b78dcc1b4c30f49804a3a5e9a4bfe731d58aa6a67a62d01d72ef6a', 1796343093683211000, NULL, '\xddc5e2c62eb15c74', '\x01fc81449cfea04ee93719e9f8c3191dfe9bb6b8b53162ac62735f7d9a60ebaffd1a7ec12fa0b413628e64d5fa44d29f85a6c02a629172211b4406999a', '\x499c26eb17f3ece88f3931f9ccac0743', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x1267a4c1248bbccab89b728b49a7e0c3', '\xc710327a32f7ceae28787c645a9e58357f4545fdc5607c46445bd7e03dab6306', '\x0151f0abc9cd976c36505999a56015328d465064f0dec9f2f4c39ef9b87e3939ee401e312c', '\x01b2415e82dacfdc1ca6ff6d8539d1b1142f2a3495bf0a2584a04e7c814e', '\x017a3f7de31af6e8f79aa69262195fa61ccd69d751c816a63f927b2de7b91dc9756534f3d2', 1796343093290990000, 1796343093436365042, '\x7d1bc0fbafe8d2c0', '\x014d5614d49a180fab9e2d190535bdf5732d0886496c468cde51fd839b0a35be6bbed186181a6d0d43bd46340c54203c0db876c43c6a1045b549612c66', '\x577c118b2214c4ba575002dc34b489c2', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x435e17d70b5d0c4551c22963809888b6', '\xe91019ebbe4fce305df319dd3f093f9782d4b0be910e8a83d0ad15156eda3bcb', '\x01f076c294a62019c23aff7c909722dfba437f9cab6e939a186f99591a0dbca2107f3dbeab', '\x0117e2d07026b35b21b653cbef0befd661d6096a0e5c329eaac4d7c76489', '\x011d8682c80a34dfc830851125ebe1f88b4f641a5f2cfab29e1cd2fe752a6e5e4a79ecd420', 1796343093316652000, NULL, '\x7d1bc0fbafe8d2c0', '\x017fa6b7d3d618ce50a1d3775262a55c6a758c0d81f04a468d0a8ce9bcab5d769cec97e144a0b94f7d9bbac0c7f63acfeb578ab486a4fb77e86d63b1ff', '\x577c118b2214c4ba575002dc34b489c2', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xe9383e64cac3f2087b99fc0fc217547d', '\xdbd62653c1210a92344a0ab78a5695ccef6f7326206f4370d076d38939ee7e94', '\x01719db73946f453ee15fb54fe524f2d2d0cf69341934e7e24dd86287b22a8186cad6ab702', '\x0170ed5ba4a2625665cd9b8d2eac7b4a869817433b311863301bf4fab30d', '\x010a452d635ab70f9fe9c901401fff4ab0e07bde7b513e611b6a45d78cd65609b977e43cd5', 1796343093337385000, NULL, '\x7d1bc0fbafe8d2c0', '\x017bbe21b5f4e7d99055dc0ea5a480503de0abd3c134ccdffb13e24f90338ee5db70e163240c01d07ae20dc007c8d51e3db282a19e78bdda1395938dea', '\x577c118b2214c4ba575002dc34b489c2', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x2aff3a1d305ded20cfdfd8cfc9d5b91e', '\x45dd28fb5b85d401f9c2c2ac0779baf3f7347b13dd66f9e687241225f7298aee', '\x01a629c4f7be57227ae40f394c45a42cec6081c506bf5ee0eac5b656c540e59d3c60e0b04a', '\x01ca6b485a350e286cb57244f39d5bcd9f9d86f8a7950fc3212e4a6bdd09', '\x010041b10f7e856715e29d406b9202e4e79f46f846aa1b94b0a4afaa23ab52c533e517242f', 1796343093352800000, NULL, '\x7d1bc0fbafe8d2c0', '\x01fb2ba84839e2d851e525e8ebb575cab213731fd2b921a476e6001e160aab2f6786733f7f1c0cb9d294df3238df010d565654322b670b786e1fd871b2', '\x577c118b2214c4ba575002dc34b489c2', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x41330f45422a395581a911798e472076', '\x7a1147273d76d0a5923d93966da7c14bb24d7ba4bc7d49b5cab68d1d7ea18622', '\x0169f34bd7e1a32b8836d192611a99bbc31e610216cf0b577fb4018879f75a43bb6c6bc469', '\x01c181426a06a5d6284e85b9a447f596cbe1a0c9b5f7c6d1fa9f421fc5a9', '\x011dc41ff75a3fc23eee715cd00d3333e2c7114965e3231e6540860b243c28f541d2af22ab', 1796343093366955000, NULL, '\x7d1bc0fbafe8d2c0', '\x01fb6b4091364a8ccfd32a55f4f220c07d59fee916bc5b7fb7f17e6b6a324b9f1cc81bb9ebc86fa6910bd562c18120158c14516b0fefca874e6650e013', '\x577c118b2214c4ba575002dc34b489c2', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xc58f0e61f118beeb2b18a7bf612f1ff4', '\x59ce7f067aa10bc0b74ca09a4cf0ceaa437601ca7feec3de51ac688884b7983d', '\x0106da70ce5242e9b738897312167a8778980c64938cac4ab36bac50b73dd9358edb3b717d', '\x01fa9ca1401c789acaff7c85a90bb3ab11140cbaf47812f12800ca646cb7', '\x01895d542ac94ad2ffd63d3365b767644dbe0c9734b40d47ee825b040faedbd938bb5ec370', 1796343093381214000, NULL, '\x7d1bc0fbafe8d2c0', '\x01b5249d87268735843b36f3f4e6683ba943994649b55ec885fae955cc04827d17eed4ede4d8fabba52c4f1cb01ff9f33f4953823b589478d4d2f4b448', '\x577c118b2214c4ba575002dc34b489c2', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xa0e1ead1cca6264427532a7e189975df', '\xae46ae7af2fdb264182d705bdb1f489efc034c427db67d1c4d17b68854e8c3e3', '\x01118ff1cff2c359af83ae43a96dae345a81f58789e11422abd1f38159bc0edbd9af11a0b0', '\x0183dcb4efec3c84823aabbaf6baded2d6069c88cebd0cd7fd8b59765ab4', '\x01c2bcd96aa2e55393b9246f276e548377e9bde219317cf5bff0e2d440a6bdbf12360c31b6', 1796343093396301000, NULL, '\x7d1bc0fbafe8d2c0', '\x0143984c3a5fca297b717b2f39213821953bef0eaa968036a356736d158606ce4e223db026875a261eb2a2f4d76c63fc1873e980fe2a718bffabf716c8', '\x577c118b2214c4ba575002dc34b489c2', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x6de465afbf279694e5931287e2731e88', '\xd3d2e547f5411ed7edbc74a9fdf63c0555930d7d4c1fce1a83229892554922c7', '\x014c6bccd0046355095a5d6f0aad0495a745d0e63a8d64b184381dc7b59d4e2de47f142adb', '\x0122eedcd7a8fa407fc4678123016658fce9862c33acf7cb6aa0586e6cbe', '\x012311ef0abc8b7f58d7c39daf51abfdf404f5cb85588b180aa6abff6e08f6ea6b9ca0a2c8', 1796343093412142000, NULL, '\x7d1bc0fbafe8d2c0', '\x01d327f9eedb0478b5c80f6028ce63521ce981abb06935cf2a7892d04a881327e934b8ddf5ac7b0039550b2f98dbbef422fc2ef57ade1e9d4b3ec94eca', '\x577c118b2214c4ba575002dc34b489c2', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\xaea72f096450d673cae8362cd2194303', '\xbf24024c74e009648430635e6149eda3537c74c1fa9b3fe5aa91312fdd866ce8', '\x01d1bcf6f7391cd98f77f2cdc1564cb3c344a9f3e6aa74a4f5f08f051e5db0acff2d558060', '\x01516243b067258134b7829631832c77a85b606240059c445472936551e2', '\x0177f84f6df05762394b9053a7defebb76d19dc92f5f7a82145ae152b0bdb714173f6f8226', 1796343099618634000, NULL, '\x7d1bc0fbafe8d2c0', '\x01a53798613f1d93671a69620412d57ed08a5affc743710df6e9235f706a8053e05ceaaa5309b9ac9b3d27f13f503ee735f4194c2e8e61ccc1f8625265', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0c29456dea80bfb3e1aa76d8fc940b4a', '\x62ccc1e910a72ddb4af6413e862cbf07', '\xe7d47c99c8edcb7d879bbda4078905be8a7f550de1096dc8afc7918accf4d987', '\x0187425c283f3ea8156e98ed7e8dd08a821531dea5fd68a670962edbe6d5b500392ce5b7a4', '\x016f5bb7125a7b79c71da563e077f11fbc6d055daec19ead7ca54d11313f', '\x01cf201379f7cd9e8237f1021526cfb4db495fcd81f54f17c74474b045a9c3962d6dc16299', 1796343099635476000, NULL, '\x7d1bc0fbafe8d2c0', '\x0112757b7653c38c98a7a39adf4440f8361977b24b5fcc42c23b220229c6a832600eb88dbd25f4fe7df16c9623454db052719c026d2d760c15680bafdb', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x0ddda8712105666334ddbc8d5981e7de', '\xc71c0a5acbba246c7ccbc9b05ee62ee9bdf9ace9eceaaf0a5477ab6503d79df1', '\x01831c02871df70a628acc63063f132af4afce65940ba05c7c7ba573127d0b5103ac331812', '\x012e7032643c0da6ae9979dcc916cc412a8e350dda5f1b4dca09160b00e1', '\x0150589aa86c957b326efa7c7049bbdbf63ec7ef1c7672e2a4e3b59cf07a07c949c27685e1', 1796343099650950000, NULL, '\xddc5e2c62eb15c74', '\x01ce04a5ce2f70fb448d026d7cd0d16badf405fb32c2255ab1ad7fa6360fe9f7d662cae728aed48d8e8af7c146729fe116219e73ecf279f05d7078bf48', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x774d3e9b9c88f9113e82493abaab7605', '\x92df450e9445561a210dade78ac80777', '\x5ccbb7984cc489144e368b4afb949b937df13eb1a66e85cb59025916f3d9d2e2', '\x01871c6105091d27a118dc3236c46c3bf43f4bab0293c8717d7194679d8e1c7071fe4c4d1d', '\x018e0941f1a0997a4fe910989679a4635ec06f4375045e1497c2f27cd596', '\x01ccb06d5515e31c3044501667b1e2af1dc890a1acd2e6636b93f3be8a28ad3513c6aa54d2', 1796343099665816000, NULL, '\xddc5e2c62eb15c74', '\x011dc345b7db9c6d087b45324ed9d02ece95f700dc3bd08c243e3511eb88c8b6ab3b9971a36efb9f532eec65631708d80db2af6ef079a87c9ecb18d7c7', NULL, NULL, NULL, 56);


--
-- Name: admin_audit_seq_seq; Type: SEQUENCE SET; Schema: vcon; Owner: vcon_owner
--

SELECT pg_catalog.setval('vcon.admin_audit_seq_seq', 24, true);


--
-- Name: audit_seq_seq; Type: SEQUENCE SET; Schema: vcon; Owner: vcon_owner
--

SELECT pg_catalog.setval('vcon.audit_seq_seq', 274, true);


--
-- Name: manifest_seq_seq; Type: SEQUENCE SET; Schema: vcon; Owner: vcon_owner
--

SELECT pg_catalog.setval('vcon.manifest_seq_seq', 4, true);


--
-- Name: version_seq_seq; Type: SEQUENCE SET; Schema: vcon; Owner: vcon_owner
--

SELECT pg_catalog.setval('vcon.version_seq_seq', 56, true);


--
-- Name: admin_audit_chain admin_audit_chain_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_chain
    ADD CONSTRAINT admin_audit_chain_pkey PRIMARY KEY (one);


--
-- Name: admin_audit_checkpoint admin_audit_checkpoint_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_checkpoint
    ADD CONSTRAINT admin_audit_checkpoint_pkey PRIMARY KEY (n);


--
-- Name: admin_audit_key admin_audit_key_ordinal_key; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_key
    ADD CONSTRAINT admin_audit_key_ordinal_key UNIQUE (ordinal);


--
-- Name: admin_audit_key admin_audit_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_key
    ADD CONSTRAINT admin_audit_key_pkey PRIMARY KEY (key_id);


--
-- Name: admin_audit admin_audit_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit
    ADD CONSTRAINT admin_audit_pkey PRIMARY KEY (seq);


--
-- Name: admin_audit_signing_key admin_audit_signing_key_key_id_key; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_signing_key
    ADD CONSTRAINT admin_audit_signing_key_key_id_key UNIQUE (key_id);


--
-- Name: admin_audit_signing_key admin_audit_signing_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit_signing_key
    ADD CONSTRAINT admin_audit_signing_key_pkey PRIMARY KEY (ordinal);


--
-- Name: api_key api_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.api_key
    ADD CONSTRAINT api_key_pkey PRIMARY KEY (id);


--
-- Name: audit_chain audit_chain_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_chain
    ADD CONSTRAINT audit_chain_pkey PRIMARY KEY (tenant);


--
-- Name: audit_checkpoint audit_checkpoint_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_checkpoint
    ADD CONSTRAINT audit_checkpoint_pkey PRIMARY KEY (tenant, n);


--
-- Name: audit_deployment audit_deployment_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_deployment
    ADD CONSTRAINT audit_deployment_pkey PRIMARY KEY (one);


--
-- Name: audit_key audit_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_key
    ADD CONSTRAINT audit_key_pkey PRIMARY KEY (tenant, key_id);


--
-- Name: audit_key audit_key_tenant_ordinal_key; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_key
    ADD CONSTRAINT audit_key_tenant_ordinal_key UNIQUE (tenant, ordinal);


--
-- Name: audit audit_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit
    ADD CONSTRAINT audit_pkey PRIMARY KEY (tenant, seq);


--
-- Name: audit_signing_key audit_signing_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_signing_key
    ADD CONSTRAINT audit_signing_key_pkey PRIMARY KEY (tenant, ordinal);


--
-- Name: audit_signing_key audit_signing_key_tenant_key_id_key; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit_signing_key
    ADD CONSTRAINT audit_signing_key_tenant_key_id_key UNIQUE (tenant, key_id);


--
-- Name: key_use key_use_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.key_use
    ADD CONSTRAINT key_use_pkey PRIMARY KEY (tenant, tenant_key_id);


--
-- Name: lease lease_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.lease
    ADD CONSTRAINT lease_pkey PRIMARY KEY (name);


--
-- Name: manifest manifest_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.manifest
    ADD CONSTRAINT manifest_pkey PRIMARY KEY (tenant, seq);


--
-- Name: master_key_use master_key_use_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.master_key_use
    ADD CONSTRAINT master_key_use_pkey PRIMARY KEY (master_key_id);


--
-- Name: parquet_file parquet_file_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.parquet_file
    ADD CONSTRAINT parquet_file_pkey PRIMARY KEY (tenant, file_id);


--
-- Name: pending_file pending_file_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.pending_file
    ADD CONSTRAINT pending_file_pkey PRIMARY KEY (tenant, file_id);


--
-- Name: pending_tenant pending_tenant_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.pending_tenant
    ADD CONSTRAINT pending_tenant_pkey PRIMARY KEY (id);


--
-- Name: pending_write pending_write_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.pending_write
    ADD CONSTRAINT pending_write_pkey PRIMARY KEY (tenant, version);


--
-- Name: purge_pending purge_pending_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.purge_pending
    ADD CONSTRAINT purge_pending_pkey PRIMARY KEY (tenant, file_id);


--
-- Name: registry_key registry_key_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.registry_key
    ADD CONSTRAINT registry_key_pkey PRIMARY KEY (one);


--
-- Name: schema_version schema_version_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.schema_version
    ADD CONSTRAINT schema_version_pkey PRIMARY KEY (version);


--
-- Name: server_checkpoint server_checkpoint_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.server_checkpoint
    ADD CONSTRAINT server_checkpoint_pkey PRIMARY KEY (n);


--
-- Name: session session_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.session
    ADD CONSTRAINT session_pkey PRIMARY KEY (id_hash);


--
-- Name: storage_claim storage_claim_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.storage_claim
    ADD CONSTRAINT storage_claim_pkey PRIMARY KEY (one);


--
-- Name: tenant_catalog tenant_catalog_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant_catalog
    ADD CONSTRAINT tenant_catalog_pkey PRIMARY KEY (tenant);


--
-- Name: tenant_limit tenant_limit_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant_limit
    ADD CONSTRAINT tenant_limit_pkey PRIMARY KEY (tenant, name);


--
-- Name: tenant_lock tenant_lock_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant_lock
    ADD CONSTRAINT tenant_lock_pkey PRIMARY KEY (tenant);


--
-- Name: tenant tenant_name_mac_key; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant
    ADD CONSTRAINT tenant_name_mac_key UNIQUE (name_mac);


--
-- Name: tenant tenant_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant
    ADD CONSTRAINT tenant_pkey PRIMARY KEY (id);


--
-- Name: tenant_setting tenant_setting_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant_setting
    ADD CONSTRAINT tenant_setting_pkey PRIMARY KEY (tenant, name);


--
-- Name: tenant_usage tenant_usage_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tenant_usage
    ADD CONSTRAINT tenant_usage_pkey PRIMARY KEY (tenant);


--
-- Name: tombstone tombstone_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.tombstone
    ADD CONSTRAINT tombstone_pkey PRIMARY KEY (tenant, uuid_mac);


--
-- Name: user_account user_account_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.user_account
    ADD CONSTRAINT user_account_pkey PRIMARY KEY (id);


--
-- Name: vcon vcon_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.vcon
    ADD CONSTRAINT vcon_pkey PRIMARY KEY (tenant, uuid_mac);


--
-- Name: version version_pkey; Type: CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.version
    ADD CONSTRAINT version_pkey PRIMARY KEY (tenant, version);


--
-- Name: admin_audit_closes; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX admin_audit_closes ON vcon.admin_audit USING btree (closes) WHERE (closes IS NOT NULL);


--
-- Name: admin_audit_counted; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX admin_audit_counted ON vcon.admin_audit USING btree (actor, action, status, at);


--
-- Name: admin_audit_n; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE UNIQUE INDEX admin_audit_n ON vcon.admin_audit USING btree (n) WHERE (n IS NOT NULL);


--
-- Name: api_key_tenant; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX api_key_tenant ON vcon.api_key USING btree (tenant);


--
-- Name: audit_closes; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX audit_closes ON vcon.audit USING btree (tenant, closes) WHERE (closes IS NOT NULL);


--
-- Name: audit_counted; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX audit_counted ON vcon.audit USING btree (tenant, actor, action, status, at);


--
-- Name: audit_n; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE UNIQUE INDEX audit_n ON vcon.audit USING btree (tenant, n) WHERE (n IS NOT NULL);


--
-- Name: membership_as_operator; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE UNIQUE INDEX membership_as_operator ON vcon.membership USING btree (user_id) WHERE (tenant IS NULL);


--
-- Name: membership_in_tenant; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE UNIQUE INDEX membership_in_tenant ON vcon.membership USING btree (user_id, tenant) WHERE (tenant IS NOT NULL);


--
-- Name: membership_of_tenant; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX membership_of_tenant ON vcon.membership USING btree (tenant);


--
-- Name: session_in_tenant; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX session_in_tenant ON vcon.session USING btree (tenant);


--
-- Name: session_of_user; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX session_of_user ON vcon.session USING btree (user_id);


--
-- Name: user_account_identity; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE UNIQUE INDEX user_account_identity ON vcon.user_account USING btree (identity_mac) WHERE ((identity_mac IS NOT NULL) AND (deactivated_at IS NULL));


--
-- Name: vcon_listed; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX vcon_listed ON vcon.vcon USING btree (tenant, stored_at, uuid_mac);


--
-- Name: version_place; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX version_place ON vcon.version USING btree (tenant, place_file);


--
-- Name: version_uuid; Type: INDEX; Schema: vcon; Owner: vcon_owner
--

CREATE INDEX version_uuid ON vcon.version USING btree (tenant, uuid_mac);


--
-- Name: admin_audit append_only; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER append_only BEFORE DELETE OR UPDATE ON vcon.admin_audit FOR EACH ROW EXECUTE FUNCTION vcon.audit_append_only();


--
-- Name: admin_audit_checkpoint append_only; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER append_only BEFORE DELETE OR UPDATE ON vcon.admin_audit_checkpoint FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: audit append_only; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER append_only BEFORE DELETE OR UPDATE ON vcon.audit FOR EACH ROW EXECUTE FUNCTION vcon.audit_append_only();


--
-- Name: audit_checkpoint append_only; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER append_only BEFORE DELETE OR UPDATE ON vcon.audit_checkpoint FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: server_checkpoint append_only; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER append_only BEFORE DELETE OR UPDATE ON vcon.server_checkpoint FOR EACH ROW EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: admin_audit not_emptied; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.admin_audit FOR EACH STATEMENT EXECUTE FUNCTION vcon.audit_append_only();


--
-- Name: admin_audit_checkpoint not_emptied; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.admin_audit_checkpoint FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: audit not_emptied; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.audit FOR EACH STATEMENT EXECUTE FUNCTION vcon.audit_append_only();


--
-- Name: audit_checkpoint not_emptied; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.audit_checkpoint FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: server_checkpoint not_emptied; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER not_emptied BEFORE TRUNCATE ON vcon.server_checkpoint FOR EACH STATEMENT EXECUTE FUNCTION vcon.checkpoint_append_only();


--
-- Name: admin_audit number_rows; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER number_rows BEFORE INSERT OR UPDATE ON vcon.admin_audit FOR EACH ROW EXECUTE FUNCTION vcon.number_row();


--
-- Name: audit number_rows; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER number_rows BEFORE INSERT OR UPDATE ON vcon.audit FOR EACH ROW EXECUTE FUNCTION vcon.number_row();


--
-- Name: manifest number_rows; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER number_rows BEFORE INSERT OR UPDATE ON vcon.manifest FOR EACH ROW EXECUTE FUNCTION vcon.number_row();


--
-- Name: version number_rows; Type: TRIGGER; Schema: vcon; Owner: vcon_owner
--

CREATE TRIGGER number_rows BEFORE INSERT OR UPDATE ON vcon.version FOR EACH ROW EXECUTE FUNCTION vcon.number_row();


--
-- Name: admin_audit admin_audit_sealed_by; Type: FK CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.admin_audit
    ADD CONSTRAINT admin_audit_sealed_by FOREIGN KEY (key_id) REFERENCES vcon.admin_audit_key(key_id) NOT VALID;


--
-- Name: audit audit_sealed_by; Type: FK CONSTRAINT; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE ONLY vcon.audit
    ADD CONSTRAINT audit_sealed_by FOREIGN KEY (tenant, key_id) REFERENCES vcon.audit_key(tenant, key_id) NOT VALID;


--
-- Name: admin_audit; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit ENABLE ROW LEVEL SECURITY;

--
-- Name: admin_audit_chain; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit_chain ENABLE ROW LEVEL SECURITY;

--
-- Name: admin_audit_checkpoint; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit_checkpoint ENABLE ROW LEVEL SECURITY;

--
-- Name: admin_audit_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit_key ENABLE ROW LEVEL SECURITY;

--
-- Name: admin_audit_signing_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.admin_audit_signing_key ENABLE ROW LEVEL SECURITY;

--
-- Name: api_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.api_key ENABLE ROW LEVEL SECURITY;

--
-- Name: audit; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit ENABLE ROW LEVEL SECURITY;

--
-- Name: audit_chain; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit_chain ENABLE ROW LEVEL SECURITY;

--
-- Name: audit_checkpoint; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit_checkpoint ENABLE ROW LEVEL SECURITY;

--
-- Name: audit_deployment; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit_deployment ENABLE ROW LEVEL SECURITY;

--
-- Name: audit_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit_key ENABLE ROW LEVEL SECURITY;

--
-- Name: audit_signing_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.audit_signing_key ENABLE ROW LEVEL SECURITY;

--
-- Name: key_use; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.key_use ENABLE ROW LEVEL SECURITY;

--
-- Name: lease; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.lease ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant_lock lock_deletes; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY lock_deletes ON vcon.tenant_lock FOR DELETE USING ((tenant = vcon.tenant()));


--
-- Name: tenant_lock lock_inserts; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY lock_inserts ON vcon.tenant_lock FOR INSERT WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: tenant_lock lock_reads; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY lock_reads ON vcon.tenant_lock FOR SELECT USING (
CASE
    WHEN (current_setting('vcon.tenant'::text, true) = 'registry'::text) THEN true
    ELSE (tenant = vcon.tenant())
END);


--
-- Name: tenant_lock lock_updates; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY lock_updates ON vcon.tenant_lock FOR UPDATE USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: manifest; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.manifest ENABLE ROW LEVEL SECURITY;

--
-- Name: master_key_use; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.master_key_use ENABLE ROW LEVEL SECURITY;

--
-- Name: membership; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.membership ENABLE ROW LEVEL SECURITY;

--
-- Name: parquet_file; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.parquet_file ENABLE ROW LEVEL SECURITY;

--
-- Name: pending_file; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.pending_file ENABLE ROW LEVEL SECURITY;

--
-- Name: pending_tenant; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.pending_tenant ENABLE ROW LEVEL SECURITY;

--
-- Name: pending_write; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.pending_write ENABLE ROW LEVEL SECURITY;

--
-- Name: purge_pending; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.purge_pending ENABLE ROW LEVEL SECURITY;

--
-- Name: registry_key; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.registry_key ENABLE ROW LEVEL SECURITY;

--
-- Name: admin_audit registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.admin_audit USING ((vcon.in_registry() = (seq IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: admin_audit_chain registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.admin_audit_chain USING ((vcon.in_registry() = (one IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: admin_audit_checkpoint registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.admin_audit_checkpoint USING ((vcon.in_registry() = (n IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: admin_audit_key registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.admin_audit_key USING ((vcon.in_registry() = (key_id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: admin_audit_signing_key registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.admin_audit_signing_key USING ((vcon.in_registry() = (ordinal IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: api_key registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.api_key USING ((vcon.in_registry() = (id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: audit_deployment registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.audit_deployment USING ((vcon.in_registry() = (one IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: lease registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.lease USING ((vcon.in_registry() = (name IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: master_key_use registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.master_key_use USING ((vcon.in_registry() = (master_key_id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: membership registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.membership USING ((vcon.in_registry() = (user_id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: pending_tenant registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.pending_tenant USING ((vcon.in_registry() = (id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: registry_key registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.registry_key USING ((vcon.in_registry() = (catalog_key_id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: server_checkpoint registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.server_checkpoint USING ((vcon.in_registry() = (n IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: session registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.session USING ((vcon.in_registry() = (id_hash IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: storage_claim registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.storage_claim USING ((vcon.in_registry() = (claim_id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: tenant registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.tenant USING ((vcon.in_registry() = (id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: tenant_limit registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.tenant_limit USING ((vcon.in_registry() = (tenant IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: tenant_setting registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.tenant_setting USING ((vcon.in_registry() = (tenant IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: user_account registry_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY registry_rows ON vcon.user_account USING ((vcon.in_registry() = (id IS NOT NULL))) WITH CHECK (vcon.in_registry());


--
-- Name: server_checkpoint; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.server_checkpoint ENABLE ROW LEVEL SECURITY;

--
-- Name: session; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.session ENABLE ROW LEVEL SECURITY;

--
-- Name: storage_claim; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.storage_claim ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant_catalog; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant_catalog ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant_limit; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant_limit ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant_lock; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant_lock ENABLE ROW LEVEL SECURITY;

--
-- Name: audit tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.audit USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: audit_chain tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.audit_chain USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: audit_checkpoint tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.audit_checkpoint USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: audit_key tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.audit_key USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: audit_signing_key tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.audit_signing_key USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: key_use tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.key_use USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: manifest tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.manifest USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: parquet_file tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.parquet_file USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: pending_file tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.pending_file USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: pending_write tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.pending_write USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: purge_pending tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.purge_pending USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: tenant_catalog tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.tenant_catalog USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: tenant_usage tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.tenant_usage USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: tombstone tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.tombstone USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: vcon tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.vcon USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: version tenant_rows; Type: POLICY; Schema: vcon; Owner: vcon_owner
--

CREATE POLICY tenant_rows ON vcon.version USING ((tenant = vcon.tenant())) WITH CHECK ((tenant = vcon.tenant()));


--
-- Name: tenant_setting; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant_setting ENABLE ROW LEVEL SECURITY;

--
-- Name: tenant_usage; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tenant_usage ENABLE ROW LEVEL SECURITY;

--
-- Name: tombstone; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.tombstone ENABLE ROW LEVEL SECURITY;

--
-- Name: user_account; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.user_account ENABLE ROW LEVEL SECURITY;

--
-- Name: vcon; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.vcon ENABLE ROW LEVEL SECURITY;

--
-- Name: version; Type: ROW SECURITY; Schema: vcon; Owner: vcon_owner
--

ALTER TABLE vcon.version ENABLE ROW LEVEL SECURITY;

--
-- Name: SCHEMA vcon; Type: ACL; Schema: -; Owner: vcon_owner
--

GRANT USAGE ON SCHEMA vcon TO vcon_app;


--
-- Name: FUNCTION audit_append_only(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.audit_append_only() FROM PUBLIC;


--
-- Name: FUNCTION checkpoint_append_only(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.checkpoint_append_only() FROM PUBLIC;


--
-- Name: FUNCTION in_registry(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.in_registry() FROM PUBLIC;
GRANT ALL ON FUNCTION vcon.in_registry() TO vcon_app;


--
-- Name: FUNCTION installed_version(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.installed_version() FROM PUBLIC;
GRANT ALL ON FUNCTION vcon.installed_version() TO vcon_app;


--
-- Name: FUNCTION number_row(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.number_row() FROM PUBLIC;


--
-- Name: FUNCTION tenant(); Type: ACL; Schema: vcon; Owner: vcon_owner
--

REVOKE ALL ON FUNCTION vcon.tenant() FROM PUBLIC;
GRANT ALL ON FUNCTION vcon.tenant() TO vcon_app;


--
-- Name: TABLE admin_audit; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.admin_audit TO vcon_app;


--
-- Name: COLUMN admin_audit.count; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(count) ON TABLE vcon.admin_audit TO vcon_app;


--
-- Name: TABLE admin_audit_chain; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.admin_audit_chain TO vcon_app;


--
-- Name: TABLE admin_audit_checkpoint; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.admin_audit_checkpoint TO vcon_app;


--
-- Name: TABLE admin_audit_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.admin_audit_key TO vcon_app;


--
-- Name: COLUMN admin_audit_key.wrapped; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(wrapped) ON TABLE vcon.admin_audit_key TO vcon_app;


--
-- Name: TABLE admin_audit_signing_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.admin_audit_signing_key TO vcon_app;


--
-- Name: COLUMN admin_audit_signing_key.wrapped; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(wrapped) ON TABLE vcon.admin_audit_signing_key TO vcon_app;


--
-- Name: TABLE api_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.api_key TO vcon_app;


--
-- Name: TABLE audit; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit TO vcon_app;


--
-- Name: COLUMN audit.count; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(count) ON TABLE vcon.audit TO vcon_app;


--
-- Name: TABLE audit_chain; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit_chain TO vcon_app;


--
-- Name: TABLE audit_checkpoint; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit_checkpoint TO vcon_app;


--
-- Name: TABLE audit_deployment; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit_deployment TO vcon_app;


--
-- Name: TABLE audit_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit_key TO vcon_app;


--
-- Name: COLUMN audit_key.wrapped; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(wrapped) ON TABLE vcon.audit_key TO vcon_app;


--
-- Name: TABLE audit_signing_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.audit_signing_key TO vcon_app;


--
-- Name: COLUMN audit_signing_key.wrapped; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(wrapped) ON TABLE vcon.audit_signing_key TO vcon_app;


--
-- Name: TABLE key_use; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.key_use TO vcon_app;


--
-- Name: TABLE lease; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.lease TO vcon_app;


--
-- Name: TABLE manifest; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.manifest TO vcon_app;


--
-- Name: TABLE master_key_use; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.master_key_use TO vcon_app;


--
-- Name: TABLE membership; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.membership TO vcon_app;


--
-- Name: TABLE parquet_file; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.parquet_file TO vcon_app;


--
-- Name: TABLE pending_file; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE ON TABLE vcon.pending_file TO vcon_app;


--
-- Name: TABLE pending_tenant; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE ON TABLE vcon.pending_tenant TO vcon_app;


--
-- Name: TABLE pending_write; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE ON TABLE vcon.pending_write TO vcon_app;


--
-- Name: TABLE purge_pending; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.purge_pending TO vcon_app;


--
-- Name: TABLE registry_key; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.registry_key TO vcon_app;


--
-- Name: COLUMN registry_key.catalog_key_id; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(catalog_key_id) ON TABLE vcon.registry_key TO vcon_app;


--
-- Name: COLUMN registry_key.wrapped_root; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(wrapped_root) ON TABLE vcon.registry_key TO vcon_app;


--
-- Name: COLUMN registry_key.pending_wrapped_root; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT UPDATE(pending_wrapped_root) ON TABLE vcon.registry_key TO vcon_app;


--
-- Name: TABLE server_checkpoint; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.server_checkpoint TO vcon_app;


--
-- Name: TABLE session; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.session TO vcon_app;


--
-- Name: TABLE storage_claim; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT ON TABLE vcon.storage_claim TO vcon_app;


--
-- Name: TABLE tenant; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant TO vcon_app;


--
-- Name: TABLE tenant_catalog; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant_catalog TO vcon_app;


--
-- Name: TABLE tenant_limit; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant_limit TO vcon_app;


--
-- Name: TABLE tenant_lock; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant_lock TO vcon_app;


--
-- Name: TABLE tenant_setting; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant_setting TO vcon_app;


--
-- Name: TABLE tenant_usage; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tenant_usage TO vcon_app;


--
-- Name: TABLE tombstone; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.tombstone TO vcon_app;


--
-- Name: TABLE user_account; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.user_account TO vcon_app;


--
-- Name: TABLE vcon; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.vcon TO vcon_app;


--
-- Name: TABLE version; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.version TO vcon_app;


--
-- PostgreSQL database dump complete
--


