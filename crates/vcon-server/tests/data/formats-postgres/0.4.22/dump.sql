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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-04T21:26:41.737859Z', 'cli', 'tenant_create', '\x4af75954cb8fa80e51c1f2aae9efce196f0bbeaaf6f5a63f90f6d748a98f9343', '\x01b86a0119ecc14a72ced9746104cd2188720cd0b509c53507f5581c331c533b51fbc1e6af5ecb1c0c27da9ba32386da4d1b1e1d56167cadfe9d496bcc', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 0, '\x39181b1c200bb534071dc2d8efcab40438815fd8d8a574c1f8a34cd523101491', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-04T21:26:43.309196Z', 'cli', 'key_create', '\xd661b817669490dae4e8f107de25eb965d4714328cb72944c4f17ff675f597de', '\x011dd2aa2ff78cce1a02342a822fb05eab950826a420464635dcd2a2486b8b74f687f8238ef4cb7409ebc88f09', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 1, '\x3d7640a6176ae0a1183de391e6f19cb67f10c845c702abf99b69001621fb84d3', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-04T21:26:44.889504Z', 'cli', 'key_create', '\xfd84fbb460c5b28f3c49187ae6b4979d36f330940e3af4eea9580d43422bb373', '\x012dad62c10ec4b0fb6426323d84c1fb749965cd2b420cdaedc5f3d070dcd8ed19aaa9535c456210f2d67c2446', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 2, '\x54debf05b4cd2862b9b7f1ca70a8c85aab36bb97c0fc46259ee914d60dcb67a9', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-04T21:26:46.488639Z', 'cli', 'tenant_create', '\x31cfdb0c7d07a1253a201856a26743c8971d8c234beac3c62ad98258c7a9bfb4', '\x011f423fb77b194f150d754b09123aeb23199ccd59b4e06e1548ebeaf4fab3012e8223cda1955563334d8081a2a2ee96d8a314e6ab91f37ef796b60fd3', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 3, '\x0044fe9eb2e37354d7fa747a42f3690a59305a13ea1637f6c9db8dc0521fd53a', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-04T21:26:48.087213Z', 'cli', 'key_create', '\x89dcff1077707bf53cad2f9035b2f2178f615d1f5a04071a4a72e4c3a5e3db2b', '\x01142cf78fcba5ba99c2669763de7d32eba5d9869ee55e034d07380813b9cfd691f4f2d7b8863f4720a925d9ad', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 4, '\xa54731fcc4bfcf12e3a77787d2b2adf9bb2fe2cc402f2998dadc1bc0ccbf569f', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-04T21:26:49.670072Z', 'cli', 'key_create', '\x5e0b1abba0cd2de4cf17a2fd5b7d8f83d72c758c23df8c38f5125c3547df2f75', '\x0124a0273d412b1a2c4beab191f1d54f3294fd45ef276850db46520b2e64c1d521a3932ab75a71fcac32c58ff3', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 5, '\xfc45f6fe1a03cf16558b6c2b48ccf634b2c608530049ab09a8f09534e0bd0c9b', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-04T21:26:51.219408Z', 'cli', 'key_create', '\x48d557338fd9946c81f502f543f450b8650f54ec5be014088bf58a1c50f558af', '\x01a7f5771461fb4f28af2ab0c2559888ef3de57e796a0495bee999b97b3f98d0d24a8337288538bafd506e90df', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 6, '\x72539abc4d034aa4dccadd6b1bad3abb0fc974050234dc70d876745a9db8f530', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-04T21:26:53.807865Z', 'cli', 'user_add', '\x7ee546508eb5297685cacdec90335aa3e26eea9c88698f4d5e92371058ab8ee1', '\x01ceeecc7c52f73c1f93348122df08988585331009f6717b43deef11540d20b6bfbc1eb82ac55437571937cbff3bf14aee6595d0474f71fd56127cec36', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 7, '\x8f193d8eddf537ab1132162f2453589880abb5dbf889564eac02ba18fb3b178b', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-04T21:26:55.460484Z', 'cli', 'user_add', '\x03e415221718c92f1e35d4b0252e69d9c22fd210fca647d609a67757669c1a91', '\x017285387d3d3879198cd39296fbc193756f938fc36f38a05ce9fcdfa7aee330d5d3f36ff42644275f52b4ba34c7a019b899364fa9a9ed53b6a13d3eee', NULL, 201, 1, false, '\x1cb40f16e1ac7937', 8, '\x573034aba41467ff59ca08ade6bb2a10f1fbe9621ada615e45ed6455742e3592', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-04T21:26:57.252127Z', 'cli', 'membership_grant', '\xf7ffe0aa143b835afe3c006aaee4e769fe9d666ff972e0d43b58e9f3c0cbfe55', '\x01b7fd8328d37504c26c39bc00457be2699ef94d50ef7f35354d3717d140f1f5210de1d67d54492378452ad53146084922df60348f6b1e3cb7066a968b36048a0e5def512de0fd0d2b09773da7a9ed937a669b77c0cb41bf95dd1401bc0ddc7402489e515a', NULL, 200, 1, false, '\x1cb40f16e1ac7937', 9, '\x92bb736f4f1efa58201207812a717e7293156906e562d24456bfb6401e674e34', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-04T21:26:59.054423Z', 'cli', 'membership_grant', '\xbdc7d1459fb52249708e11c1b03665932c030f0a3d07cea06e0d34812cd2af70', '\x01f6cbd2e867ec59a7022c0fdb2e7fa02080f5c86491a7820ec2b3cb22a479c490e76f66bf81a6d909b8d767506a05916d38b4eecd86b0c40aefc7d724c7d38e76cf545d2326c5283a9d0aaab745ee7336237b3a0722e69e7dbce987ceda172587875db564d9', NULL, 200, 1, false, '\x1cb40f16e1ac7937', 10, '\x2b13ebd56d64b226454ddf15c9a9a5692ce8df770b1d44896bd8749dedeaa29a', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-04T21:27:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x1cb40f16e1ac7937', 11, '\xcda537df0d5e2d9e040f27d3d2689f01776b78fd9947106ed554e4fd9e1f0a45', NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x1cb40f16e1ac7937', 1, '\x01030929bebe683470deb29f15df71f8ee60833f77af900e7978217ee5d5aaa96d0fa96aa509274fce176b1388c80dcfef8aa34b026af2e6f0706fce2e');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x3f47a4aa0c53d321', '\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x1f99310e487dfd51d08cf2417bf41529ba6fad0305c716182960893baf90042d', '\x01e93a565576158e488ba1e9241c77bb99a2ce8fdc2bb640a86fa9a54e34d849f5', '\x014b18f0af37c1fc9cf9164cbffd9fcefef9ad8d25b6c2dbdfe4a98eff9de5c84763fa8e6720b532e63bd62b', 1796419604889504000, NULL, 1804195604000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x16acb387845f38db', '\xf0c06e92b2ccd393e205aff6773d0b8d', '\xca6d278ae2b1cb23ce6d20a615613515de7476af559c035c7a07bdb619908067', '\x01a2caac62d33abd4ed06b948fbf02967bd2472dd90af69127d75e2d39e4e174e1', '\x015327236a4bef560c59be29f8545a7f0a4ac3a831847c5b738d38f66d852fca55af252e0a7869ee6f376c4c', 1796419609670072000, NULL, 1804195609000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xef2c2320e279deac', NULL, '\x1676c31921a7fe1d69167f0e391a32ce768a684b1202b658dfd6ead51f952e6f', '\x01fc0543c56e219711e2c732988fbc7462324f184f9d0789c99bd0484280140f228f', '\x0100084cafff29cad053f0721a35b13a71288260006082af2b652fe8fb3de260', 1796419611219408000, NULL, 1804195611000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xd20f373333dbec9b', '\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x1952ccff7fe2a19c029039b6155c1ab894b68f018059f2e07d024f771cc22835', '\x018b2b031db07233bad9bcea46e1fca74892a3355f38c0a4d5445199803cda40769c72e297bda9e2e8146ea2178058d50ddd5ba848427bb2e448', '\x01e3df872b70479a202844a927cfa5ab565d6ae6f080f00a6459d270b8eb4dc271810bb6f7f71a94096d16006b88', 1796419603309196000, NULL, 1804195603000000000, 1796419620000000000);
INSERT INTO vcon.api_key VALUES ('\x2c6853badfedc4ca', '\xf0c06e92b2ccd393e205aff6773d0b8d', '\xf8011ac204cf6df1f3f829c47b40134b446c55d5692ab01eaa26c31c22a0b476', '\x0168512a517de91f337e2eddfd972ee9a82e3c840b83ebb1a141575b6fe42f2e246abdd8eb3b514618888c8da243f30ddcec7481684574e21ecf', '\x019a0379c1dfa61665fbdc66f4126756eea2485e6e4f734f94be59e3574178238ea964ebff13d1799f26729e3b6a', 1796419608087213000, NULL, 1804195608000000000, 1796419620000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 2, '2026-12-04T21:26:43.315421Z', 'cli', 'key_create', '\xa421ec869b9b7db23caab7f7df4793c462dd8d2d479e5dd575afb43290d4266b', '\x0191e583fbab58faf3595545534ad4adb01e1cc4d889b2fc713883eb2e6c14e0a762e1da88d9abbd9a9474987d', NULL, 201, 1, false, '\x9729a154abb75292', 0, '\x1d57561ce86e559bc85ed9463832d4ef54001d51d6ae82cc48d1800ec38b26ab', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 4, '2026-12-04T21:26:44.896038Z', 'cli', 'key_create', '\xffc80daccb487bddea03fc5d0631c1717180fdbe442d9781507d6267be684dd1', '\x0165dbb4cd41190366f1cdb4759d7513724ee2395b4a24972d9f995ee4bec70539e27917aa97df37a01e9c52e4', NULL, 201, 1, false, '\x9729a154abb75292', 1, '\x1f2eb067b79094704cfca6adf0d88f39df99601c8cc22a00b2797d0a03bbb1df', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 6, '2026-12-04T21:26:48.093211Z', 'cli', 'key_create', '\x39ac3d75303f483a95920e84589c9c931071b2f7956db77ba09defdf49cd1bbc', '\x01c2559499d41a96930c02bc26ac37596eb3da6e72b3394b8b11c85e51a14958dd6b0256995675637b9f552fe1', NULL, 201, 1, false, '\x49f6b7d783dfde6b', 0, '\xeb9e107ac03677ef94ce66f1e98ffd51f1ae254f7ba8b2f5f802287605a14090', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 8, '2026-12-04T21:26:49.675898Z', 'cli', 'key_create', '\xfa4b538da028d12722639e7d4e8c36a5fa55317222095d014c7945832332b12a', '\x010a2d40abc5fb5a14d012fd28875d3e169852908224066630d61b72a67a3615b985ce648d50b6a77052a0c4e2', NULL, 201, 1, false, '\x49f6b7d783dfde6b', 1, '\x95d0fa38f9196339cdf00c0c13624df9cf878deea4f6182dab8f8d353b931691', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 10, '2026-12-04T21:26:57.259601Z', 'cli', 'membership_grant', '\x0121c09e086f71dcea68825dedc8f7d67463bb8e6faa6b68889663d46e0b25d0', '\x016a420c232139f14c0cdee59d348d296e36bf73a41b939c86c09ccc50d1fefe19d910ceb9818e4a97d9a579c1ad6a2f852d9af7068d30acba3e650aab79708eee3462f72c1106c9a852223d5ea49fcdf1fa9e1f1367fec6280e603ab1bad780c75fd270e7', NULL, 200, 1, false, '\x9729a154abb75292', 2, '\xe70d2c328be92039f227e0501e2f6d9d08fa5f5adb656c3be3c60e8182dbf68c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 12, '2026-12-04T21:26:59.062047Z', 'cli', 'membership_grant', '\x55dbdb31d1a2c919df198e38b1f4899912fae3fb254b0207d25969d5c79ec789', '\x01ca9dc9d7fb58c0948744902cef2989e5a3758cfa135b2dc611c6f1252b87adbb995ac521b59d4a11d0871fadef41212a51c64ea53df19db6eb20e6df31f1f0551c2aadf0d9c3da5cefa6b88848519acacef05f7de0df0ad198e12ca8179d9eaf12061f416c', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 2, '\x617f9fdc7748f277315b9dc4af36aacca739471c5d77685399bad1c9be11c494', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 14, '2026-12-04T21:27:01.314262Z', 'd20f373333dbec9b', 'create', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x01ebd6122b780453b50210fbda1d48ecc86d2382a68c3b7adeb46fb511bf10774edcb833381c48f41baf9ce81c8d851cd32e4eb5daf712b7eed306f5d54b506cd8', 'c5acceff00a30b87b2dc6ad36d37811e', 201, 1, false, '\x9729a154abb75292', 3, '\xdd9e0324b644a33cd2f0cd159ca7fc8f23e3f5c9eba70205580f36b729ca5b80', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 16, '2026-12-04T21:27:01.351851Z', 'd20f373333dbec9b', 'create', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x01e629834c58a948c58f8c6e7ddaf033af638bf995a5c2bd94f847577a7fa6e86bf0fb1d98dd750a7e61cbb890251af1e85f47193c47138291d1ce05586cc9b7ba', 'ad755183f60ecbbdeb1b482295963775', 201, 1, false, '\x9729a154abb75292', 4, '\x310fd4fd3bc37ca77fec8a7ce83cea9bc1ff2fd5ca06c228f6cd179e6a61985f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 18, '2026-12-04T21:27:01.371651Z', 'd20f373333dbec9b', 'create', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x0186c0d8d0acab5227d9e8e55d55c5910f98e929fedc5d70d1d52436ceb7bbd62e2b12561b2dd5a8a75c9ee1bddadf75369da353c55bafaf96c0fb4cd774682bf1', '4d461aa7bccc59f41131ce5c8c4424c8', 201, 1, false, '\x9729a154abb75292', 5, '\x2eccea29a76fa8a7a564945352021811e41abbdd2be4b66574c264f8997108dc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 20, '2026-12-04T21:27:01.390986Z', 'd20f373333dbec9b', 'create', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x01255881fcd30969291755df12b2e0a6e50d81e2cf3dc6e4d5f3fb4d814b1c33f97b341f15d39c4b483e20422e522f007b00053e2bf9c1aa671f4d11a2681d2b1d', 'c9d9263d2b004e4ca64c915bfb32abf5', 201, 1, false, '\x9729a154abb75292', 6, '\x2d43bd5c01ec6070ef5e1a1f517a949acdb3a27732fdd65ffd4b1398b0126e6e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 22, '2026-12-04T21:27:01.435586Z', 'd20f373333dbec9b', 'create', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01f02517851ea8aaa4d76c426bb1fe1243b60822e0eb4499431136615ba6fe52d7803dc57a22454e1eef693741585aa823375b3189cef159d61ef62d3cf7a4a6ca', '5b753d1a0ee703967026e5c0b6fbe088', 201, 1, false, '\x9729a154abb75292', 7, '\x4574ea174b535874297977f4a8888c3025fe0289de413ef9af467bcfb710a317', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 24, '2026-12-04T21:27:01.472548Z', 'd20f373333dbec9b', 'create', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x01e3b5aeff2771c3d840085aee7f304b3a5454fb199eb13ab836696f23bf03e5a51ae22f228d704692e31a891f87e3d2331f1a6d829014dcf09bf056d0abe7dd36', '930afb0861ff0014c8b062412af6f335', 201, 1, false, '\x9729a154abb75292', 8, '\x95ebd7d7fea2852a5048cd1e8483f263f1b7f5266301721cdf8986e9014cd221', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 26, '2026-12-04T21:27:01.514607Z', 'd20f373333dbec9b', 'create', '\x07eedb1918a89e5715ced61de87349413a462b3cd94575dd9816836ce389de19', '\x018ce5a9efc78685d40653ec7df8b85800334768e35149f500a6aeaf7cb91f81b997155e587d18ff88183c79c5ff0c259523968927737bc9dedafc42378ac54cc8', 'a169ec5eb4aed83712c6d1928d7fa112', 201, 1, false, '\x9729a154abb75292', 9, '\x433fdcaff8a39bf5681e742ece75f4da0c66dd1bf250f5ba395577ff6e820815', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 28, '2026-12-04T21:27:01.557513Z', 'd20f373333dbec9b', 'create', '\x6ca23729e6e20f0dd57d4a3578d82bce1cd387204eaef3eaff5c913626d7d042', '\x01c576a165d0f705159d841eeb885fc2b884fa73e497af5fc8dcbc7ac533e4a6f936719c3073aadcdc41114e96423c79ac8f805055d8ec44216242f1b26d30f062', '2da4795b69fabac3cbcd5798df3fba8b', 201, 1, false, '\x9729a154abb75292', 10, '\xfc166f0ff755e782e5163a50ff4d19a4002c4973122e22ea63b65d450f893870', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 30, '2026-12-04T21:27:01.576648Z', 'd20f373333dbec9b', 'create', '\xdbce6c84a66db88a94033fadc5d27cbf8d9248d69fcc506437298e69a2915072', '\x0115a0bd1c70160315c1b536cbd8c6325615aa90e8da227f759101c065467ec8ce5af3f4c6e0e754e6f2eb148461457f68241a86c02bc731c9a40f5f588e8513d2', '7a62f033c2b6bcfaf1207501ee432a91', 201, 1, false, '\x9729a154abb75292', 11, '\x0c7739893acacb515be7109d71922e6b0f976cb7bc3e262cfbb8076f1312e392', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 32, '2026-12-04T21:27:01.595913Z', 'd20f373333dbec9b', 'create', '\xf0c1b7d87fb36e725555d0c6dcb6780a5b7007ec2ca9c7ae3a8ed3560c707acb', '\x018b5b03a297600f6acb5707c87063491d21025d35347a16b891784cb66ef92b374b76432e0977eeb103255174a5d604685dc45e38c7eae3ba6795e5ce878b365c', '6675f3600c47d843f84f321babd7c599', 201, 1, false, '\x9729a154abb75292', 12, '\x8d88f1c0610569feb083e25a9b2a2e147ed4be975d344a59b3a58763901e56f8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 34, '2026-12-04T21:27:01.615615Z', 'd20f373333dbec9b', 'replace', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x013c28fdc00d62800588e1b4ee96e0f9a9eb6be7efb6667c948361ce3687c9f2c26a76db4015cafee2e5e2f1ac9c02babbdd11ea8046afdf87f5b15e78f8d130fe', 'c15beb2b0fd1e2976b52f3626e213833', 200, 1, false, '\x9729a154abb75292', 13, '\xf6fc3e2bfc78ec87d838518b3d9d4bfa7bb8175c78baa134258b84be8c830768', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 36, '2026-12-04T21:27:01.636143Z', 'd20f373333dbec9b', 'replace', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x0135559086650bfc3e36c449785df6d6ba5a03a4b6cf03391500ffcb10d8b568bd4b367cf49fda349e96f7e32711a9fee682b1c745a4d61e1e66b526d22a525216', 'ee5d38425bc9a5a7af51083270a85d9b', 200, 1, false, '\x9729a154abb75292', 14, '\xd9b04ab886d2391b614e6abfba241fcc6118a16c8b025842eb0ae59d690731e3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 38, '2026-12-04T21:27:01.642264Z', 'd20f373333dbec9b', 'delete', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x01a7a58ede6e1c838a85925010155a40acf53a68b3ba761d20d9222f0efafbaf93d2ab1efdebb975d77c9c3f774a4bef78bfc6642f69a8ee6053c818dda41bb0c5', NULL, 204, 1, false, '\x9729a154abb75292', 15, '\x102abd437ddaeb198e3796ce41a2df1d24ec080248b0077d42fa52dd8d283110', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 40, '2026-12-04T21:27:01.648364Z', 'd20f373333dbec9b', 'delete', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x0111c7467804cbb79d7b77994e43c4cafbaa126fad9bf8b44cda9d7ebf69f4ab7657b722d31ac36859935ae7219db3b995b12dc6aafba76e660f286dacc2d2e61d', NULL, 204, 1, false, '\x9729a154abb75292', 16, '\x6b9dec1081d46418057c569a6365574965055b8515c2f29d74ec8407c17d7aa8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 42, '2026-12-04T21:27:01.653824Z', 'd20f373333dbec9b', 'hold', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01f4ae51c0b6e994aac9f3ba2df07c626d9ef36ca0854be5ca81d7ca38d77657a86076df46394e7ed73689de96e661c62bf3b35f1b9080f5b14d1f6a2363799669', NULL, 204, 1, false, '\x9729a154abb75292', 17, '\x0e23561af27c44e1c2534d8cb59c8d41ecd796a4f4043f5b99a36b6a31bbe0b8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 44, '2026-12-04T21:27:01.657768Z', 'd20f373333dbec9b', 'delete', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01a1e0603c57021e16b184176c4f4cbd94916865b888def78bf0b4c0708e2b256a8fca7133c97d783ab99a7f30b3d262a4e9dceac824af72934bc13d1836ff6ce1', NULL, 204, 1, false, '\x9729a154abb75292', 18, '\xbf44dad3777d721711ae88a62483f73f609e63f1c835bfd878df545348df7567', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 46, '2026-12-04T21:27:01.66274Z', 'd20f373333dbec9b', 'hold', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x01d14aec8e49a7d43070ced6bd2ab8c8a605afc1862de26e8538b27553de9f95de3a379ebd746a52c2f4750dd2bcd5876e40fd16724363c0089dbad6b47796e907', NULL, 204, 1, false, '\x9729a154abb75292', 19, '\x1a84472296007f853e8ad953f725ac779e529e58f8aa7006f834d8263652412b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 48, '2026-12-04T21:27:01.681473Z', '2c6853badfedc4ca', 'create', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x010e17c941ec0163e1dc080c174c72060c254d5501d080afc0fa8c28ad5f0c2a8d6d263ce771f1431d09e16b74a05b18c41eedc0d869b93f050a1bc6b9c1c05022', '21eb8e6aaf62f386f9e4b48a3a69540f', 201, 1, false, '\x49f6b7d783dfde6b', 3, '\xf3f5130fedd75d587812df1137049a6f9f9eeabba237c4429414039161fbd247', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 50, '2026-12-04T21:27:01.700557Z', '2c6853badfedc4ca', 'create', '\x88b5f96e64248336d1aab2cb9464304fd32d976c4933a125777f5a5d3cac930f', '\x01bf446e84e1e9a89c252a4310517fa07825926709f7429993fe65717ee5c1521945bced5ab94c753b01ebca5a44b967c0a1d6fc0640bfa5b68ec7615d07ca70a6', '30fb536c69de5af8f164bd358fa2bab2', 201, 1, false, '\x49f6b7d783dfde6b', 4, '\xa9f13a1a5ff4b39ebd2ebe28757df6bf459529597282900017a4c47360f6c5a8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 52, '2026-12-04T21:27:01.719772Z', '2c6853badfedc4ca', 'create', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x011098c01f572256b22c7d57fdbdbec3729344c899971248994e39f8129adebf785a26bede84f4b5354feaa7784b8570dbb38f8f1aa05db8c7eaad5ddf780dd2a5', '7c7daf91f132d2a7224f19c8e3a1f1fc', 201, 1, false, '\x49f6b7d783dfde6b', 5, '\x9d346b0b6198f9dace529ed1047d62ece31376de633f905541ee640ea4c95ec6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 54, '2026-12-04T21:27:01.738908Z', '2c6853badfedc4ca', 'create', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x01d9d185663a1b199c78da20188a515d8e9252d00c3faf3f7b59e9db2dcf1f121ffe94e9cf930b59c691dbafc814d57e88e7c87c9b6e55e9c784eaf938c2133582', '53c3457b2b5db58cccfc8c332256cc03', 201, 1, false, '\x49f6b7d783dfde6b', 6, '\xeb2a74dabb8a1a027c206a20e98cd542467152b71c9b05d5c8937bfd9d5a737d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 56, '2026-12-04T21:27:01.768692Z', '2c6853badfedc4ca', 'create', '\x7a9d5fafc2848cc5375f2ee52b9f6f9e961ac1912b0868d51c7e7d0f6881f95b', '\x0165ceb553546194aab68ca30d85e8e420d7d325b878eaafa0022db2ae2a22345fd0c1f932f2b375490fbe2c6e14aebd5692658bed8543770c01a15e2f9252bb76', 'bb0b893565a48c6a71588eb63dc0d570', 201, 1, false, '\x49f6b7d783dfde6b', 7, '\xd4186ec4e3173f4bd376d41893750c1ad507cc20bca773a825845489e571ee7d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 58, '2026-12-04T21:27:01.805106Z', '2c6853badfedc4ca', 'create', '\x9ecaf19667e4d059aee5a90075f8d0f0cf45c32831713585468339c21d625cc8', '\x01d4490b6bed60d25422e418dcc41ea37493de4fea0e9a93b8fd87f2e31a139017a1e1cc9692d88b5c55804f6a4ad0065b904d71d8ce7e81c6b5d3bef6c773cd61', 'f339bffb36e0b1e4b159ff5aad028da6', 201, 1, false, '\x49f6b7d783dfde6b', 8, '\xc7064f0598a5383797c96f67489837a834346bee8123772914e86d261ad39a63', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 60, '2026-12-04T21:27:01.844827Z', '2c6853badfedc4ca', 'create', '\x5646bd195b421faa3f3d26a9a904f227201d7a85d8e1d2e73d486d30dda8b6db', '\x01ed736dfac9ea277a0471c533fdc11f0e9d8c5568deddf6cd66fc74d6f3579465a1f4862eb16c6f40ecf24108bf223d54770553ba9eb77e149d7357d513f3da93', 'b26c9d4ba595e52a843efd1b7cd3e0d8', 201, 1, false, '\x49f6b7d783dfde6b', 9, '\x4105238efd1d403cdaf034922ed0d9471b334cfb0de2654e0933d7b8291430bc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 62, '2026-12-04T21:27:01.881977Z', '2c6853badfedc4ca', 'create', '\x273439ebbd3a43a3a19523a6d23b36baddc015c259c025d64678d1fc35441740', '\x0176599682cb640660589b3022306259a05fb1ee6c296efe90771bdf0cde2217dd02cd78ffca724ca09501eed6b1f2529b82a472ee5a2a717f4a0dab2bf1ae90bd', 'd75ecafaf70fdbaf9f5586f457a16fab', 201, 1, false, '\x49f6b7d783dfde6b', 10, '\xfd95b79142e840b8df0728c19661d3e6d3f33bd9c2e4b31590af6e38f01f4da1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 64, '2026-12-04T21:27:01.918204Z', '2c6853badfedc4ca', 'create', '\xf359093d378c5316c8a56e9c00afede969ec096b7d438edf058a0015c0b4a3b5', '\x015d7ff73249afb8266170505840fe603b44a0895618ce74e31ec6f52a9a3e2331a5ed007f41c195fcf692a0c939b5e51285cc0444f5f2388a3cb1bd575acda4fa', '4b782eece178ce14d300616e028d023d', 201, 1, false, '\x49f6b7d783dfde6b', 11, '\x2959c5f120a69716fac42cd42b7f01dd65e87481df700dd631132e11c661e9fc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 66, '2026-12-04T21:27:01.954085Z', '2c6853badfedc4ca', 'create', '\xf1970ffe7d9001c2b012c2604e461a9e5b82b2ee80663c7c530e1954bb94ab2c', '\x01b08459073b6a22398e34ad1fb8661e4778fe2e1f9d5a612a40bd97965013c78661187431399c6157d556fa9a2ec5e825281746acef6db542e5bf746e967badee', 'cd852d1d29d31bb275b196e40facef71', 201, 1, false, '\x49f6b7d783dfde6b', 12, '\xd02940b9b3e04f987b5177ee09594958870d0de26ae4473c7a774b7d97daaa58', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 68, '2026-12-04T21:27:01.990925Z', '2c6853badfedc4ca', 'replace', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x01e951afd885f7205e4927739f5473921bcb03051dd0d23172ac68a5b6081f0bfa8bf1f508f2c41ca9eaf375c9900284db2cbee013726b90be8de6cac686631eb1', 'cb3f66e04bf11061f2b3023615cf4269', 200, 1, false, '\x49f6b7d783dfde6b', 13, '\x643f44be6a1918ef5b7639828125b946b5c8b23d84d0a4762e2c38daf3f75fe2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 70, '2026-12-04T21:27:01.996621Z', '2c6853badfedc4ca', 'delete', '\x88b5f96e64248336d1aab2cb9464304fd32d976c4933a125777f5a5d3cac930f', '\x0156b1a9813db01605aa98d248421d9755127a498b2a748f4fdd4e0c436189412497643267c8c1ee7d7237b4e92ed6a822045942727eeb7c2238b71119a1d93854', NULL, 204, 1, false, '\x49f6b7d783dfde6b', 14, '\x83c295148c66035f7422835481c88ca55d10c7d86088abd65f70fe610481bdf7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 72, '2026-12-04T21:27:01.99849Z', '2c6853badfedc4ca', 'purge', '\x88b5f96e64248336d1aab2cb9464304fd32d976c4933a125777f5a5d3cac930f', '\x01b4ee5107d0f623501f371885b372db4aad97039f04897243a04445dab5aa9886027e4ac2190b82904826d268b01401c8a0b226fb6c47264e1363ce9fea4834ba', '30fb536c69de5af8f164bd358fa2bab2', 200, 1, false, '\x49f6b7d783dfde6b', 15, '\xeb9032183dab0532a34ab125cb3be82cab063b5d8965a257cc019f1ae0d9d962', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 74, '2026-12-04T21:27:02.091787Z', '2c6853badfedc4ca', 'hold', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x01294b054fcc19d2cf77112284b8e5d22cdde262bb44295668e5e3892997d3d89c999bccdc63d0740dd504e12b492f93c014008a8300303211975d37bfe4c8e19e', NULL, 204, 1, false, '\x49f6b7d783dfde6b', 16, '\x796af26135a4dcaeddc377353d25dc33594d7900c56e2b793c6843c163304c32', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 76, '2026-12-04T21:27:02.095719Z', '2c6853badfedc4ca', 'delete', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x01b6502a96672c67702016de6c4bdaa86536b12f1b02f2a14dff41366dfb8a6c6f7e4254a2bdd096633a90172934657513330f127c1a7de780794f2cce047f0284', NULL, 204, 1, false, '\x49f6b7d783dfde6b', 17, '\xa1f73edab4c4b4e4b9607371988063ca29c8e167991a1751a0c99b67c3f1beb9', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 78, '2026-12-04T21:27:02.10576Z', '2c6853badfedc4ca', 'hold', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x0192a13214cdc8d37012a53a8314dd139fb074c476ee03655b134bb30b534328561ff2829c07071316c7e8ef8809ce1da0d4cf6ac5a877ffa8df8ef0d0c3f0ad09', NULL, 204, 1, false, '\x49f6b7d783dfde6b', 18, '\x540ff5893c8e16f339e58237bf7e8f1fa8bdbcfacabf1e51e81b5f8521038205', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 80, '2026-12-04T21:27:02.123658Z', '2c6853badfedc4ca', 'replace', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x01cb41be1bcc352f524e9a84013eeeea78691d3253429aba51fea9a14ee6ca1dbef87b45b53dc929665b422fceba047535a4fe9f2390e0934769a24fadb0595d4a', '4989c2561d0411c08a4023b8cfda0589', 200, 1, false, '\x49f6b7d783dfde6b', 19, '\x0f8c90e27dca8b34835c1a2a407f288d3d36b5c440b9bf6b01b553840e0e7c98', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 82, '2026-12-04T21:27:04.218611Z', 'sweep', 'purge', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x01523c029a5e6d65d9d54a413ec4397ad2062ee493987931fbde8b01c4e51c3edb2d28703aee14f6d295f407babc9ab3ad55ee852498c6a0c6ac4b50a44f977dba', '21eb8e6aaf62f386f9e4b48a3a69540f', 200, 1, false, '\x49f6b7d783dfde6b', 20, '\x6333e6d0f7ce3493d1492de2af3f5dd143bcc47cfb0789afe8ff3951b45cd131', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 84, '2026-12-04T21:27:04.570688Z', 'd20f373333dbec9b', 'legal_versions', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x017ca3ca97d1d1f1bed958f9028c6102b73be958d9ea73088b3088caa3c06b750cf38ec2e68af0914bdbbcae9ee0ae3559aab593a9f87e8c43da1382136e2c75b8', NULL, 200, 1, false, '\x9729a154abb75292', 20, '\x160a669232b70da18cecbb61f4be9160e675568a6e793efbdafe4548c00caa2a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 86, '2026-12-04T21:27:04.577875Z', 'd20f373333dbec9b', 'legal_read', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x01d116a12b4ea571994911c863d3ce32cbf580c705c7cc8a260468af1f3d58a4493fc67f5589219c375bdc06ba6cf4a96791ca211714db6db128eadf656af932fe', 'c5acceff00a30b87b2dc6ad36d37811e', 200, 1, false, '\x9729a154abb75292', 21, '\x7b107cb2d8e6b1d91c119fca05e5418017d13754f0620ebe99a9101ab385496b', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 88, '2026-12-04T21:27:04.587012Z', 'd20f373333dbec9b', 'legal_read', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x019fd5a9ff3c95ce4bec9e61784f3413647252e11bdc7e4fd64e31affd5f6c00c943939d07251adc9783c349e7b9ff083cc837805eea3cf374657abe61abd9039b', 'c15beb2b0fd1e2976b52f3626e213833', 200, 1, false, '\x9729a154abb75292', 22, '\x984f73ae152f1ae6a447f4f2fea1208fe251d944f192bed951e72689fa6bd7c8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 90, '2026-12-04T21:27:04.593814Z', 'd20f373333dbec9b', 'legal_versions', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x0187eb6c6625ff28e5e21e338f673b9c3f05067ff0a1f05645eda3cffd5e2d45b5284b4c665d28d7de29b4cb64b6c9d6bf2c5f871432d4dd986f8b38b43454d412', NULL, 200, 1, false, '\x9729a154abb75292', 23, '\x4151d017ad15171ceab0648b31741e139a9aea6cab3f5b39355194294d19de8e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 92, '2026-12-04T21:27:04.598474Z', 'd20f373333dbec9b', 'legal_read', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x017f15054752b6c760c551e0369f41b99a7a0b9b36024825e48b14a869e429ea05e68c162ab9b0670d08c1db66b564f81207c61ae5f0e0f572913ff28adcc59969', 'ad755183f60ecbbdeb1b482295963775', 200, 1, false, '\x9729a154abb75292', 24, '\x8d727316220c267bd18d6901748b7c36e761620136232e3d21df30ce082e048c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 94, '2026-12-04T21:27:04.605598Z', 'd20f373333dbec9b', 'legal_read', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x01c887108fbc78689d30b1b9abb3e9d5e4dbda5470a766bc1de06aafc39612014dd7e53aa3f8ae1430df005d97cfe2c9f39a9eb8c65e6ae9fb6b7e127bd99a607c', 'ee5d38425bc9a5a7af51083270a85d9b', 200, 1, false, '\x9729a154abb75292', 25, '\xfb78f50aa7aa76287c094595572d5def539f8af87be194288c7d1bd8966afa1d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 96, '2026-12-04T21:27:04.612041Z', 'd20f373333dbec9b', 'legal_versions', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x0164d1f37365f790fc2bb95c7225e4baa7967f0247ad83f021fb9f80b14668f3445a4576635aee647a4c19f56bf2700674380fff06a13b59802627d9810166a86c', NULL, 200, 1, false, '\x9729a154abb75292', 26, '\x399b0b8da0f5e5153590cde6f392ef7a39b034da94d161d01827af90ac96bca8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 98, '2026-12-04T21:27:04.616426Z', 'd20f373333dbec9b', 'legal_read', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x017adf4448d947c8895fc1ba59fc3cd5bd64936a439915d243edc89344a395dc31865ca107289b1321b3e9062576a06c1e7b7c9bdd0367e17e454ff7e294ddfa7c', '4d461aa7bccc59f41131ce5c8c4424c8', 200, 1, false, '\x9729a154abb75292', 27, '\x89d0cf7a5bdb31884b47c5933bc85a17fca8020b12f1ec3f0aafd00f7ac0ecd5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 100, '2026-12-04T21:27:04.625457Z', 'd20f373333dbec9b', 'legal_versions', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x01712fd22d6cd2a7fe303c15c529fc306fc1284a3448597ce0b8e8acc01766900a4cff80583406a79089afbdeabb7c67afd7d0c72296bdf141039fbbcf6f5aa7ab', NULL, 200, 1, false, '\x9729a154abb75292', 28, '\x641412f2353607f99475bbcd9a4a1a214a5755e43f2e48d1d201ebe13d492f96', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 102, '2026-12-04T21:27:04.629893Z', 'd20f373333dbec9b', 'legal_read', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x013efcc5b2913ebeb7b463c7d69373014bdb8840640f45db0c8babd4589ad2cc64ebab29f477b97ba35365c6a821d4a2352a32318deaa76a17ee83eee75a1b81c9', 'c9d9263d2b004e4ca64c915bfb32abf5', 200, 1, false, '\x9729a154abb75292', 29, '\x6eeab0bd28bdfbcff6adce16277499195eefe0e17c491c51b44bd6cacdff6850', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 104, '2026-12-04T21:27:04.640511Z', 'd20f373333dbec9b', 'legal_versions', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01ef41926ea37b0e730fa94bc2a14d1558033b2c46ab13b2e35f7a9adb718b3a9fbdbbd8f109ad92f69857888fa74687002068262cdd35c992443db21398d48c82', NULL, 200, 1, false, '\x9729a154abb75292', 30, '\xa92a02b064913d266aebd0d2d9fdf696fae572df01f672144e95ead850fd2339', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 106, '2026-12-04T21:27:04.647776Z', 'd20f373333dbec9b', 'legal_read', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01846442cd328c3f5e06fee393e14e9609ec1b5128941f3bd7d36f8cd2f9e1a34626c3a44c8dc9bd92ceeab6d3a875742aca736dcae1bd5607f67fc787d4ea58af', '5b753d1a0ee703967026e5c0b6fbe088', 200, 1, false, '\x9729a154abb75292', 31, '\x97bdb14fb1cf43687f71bea2b59e7d44a3f2697de385d7811e8e6f32d715a89e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 108, '2026-12-04T21:27:04.658691Z', 'd20f373333dbec9b', 'legal_versions', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x0166f99b7869fe75f61b0b03b27bea0c42a4e798656ca71adab19cb001823887ed77c2532a61924412920b244bc08ef7bff9484e59cf07e979529703ceb3158e88', NULL, 200, 1, false, '\x9729a154abb75292', 32, '\x2903f2fdaae68fc461117c56747dd24aafca450c57937e33ceb291cd87ddbc09', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 110, '2026-12-04T21:27:04.662908Z', 'd20f373333dbec9b', 'legal_read', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x01a7c5f7efd249fd60ae758f186a990194e6496135ce0a5fdeed2520e906f34cfb8f3b23f7426e0800b7300e57dcceebb9da2b1925e9e825df3299d61677e0bcc9', '930afb0861ff0014c8b062412af6f335', 200, 1, false, '\x9729a154abb75292', 33, '\x15f1810d160447860783edc751876dfdc431caa24f86f34735e58283c5c26dab', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 112, '2026-12-04T21:27:04.669346Z', 'd20f373333dbec9b', 'legal_versions', '\x07eedb1918a89e5715ced61de87349413a462b3cd94575dd9816836ce389de19', '\x01e8fdd9d87e7df07ec3bad2afc6e19569e0a04ba5be8e64f8adb94d1d82da438bc8853f8abd97539b33e00898e0ce21e4377c96c7bfeabe1045d0eb785907e860', NULL, 200, 1, false, '\x9729a154abb75292', 34, '\x397c36f0b05cc91ad68cca0906e1a9f4556b9e23bd2037bd8d6b859228154880', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 114, '2026-12-04T21:27:04.673582Z', 'd20f373333dbec9b', 'legal_read', '\x07eedb1918a89e5715ced61de87349413a462b3cd94575dd9816836ce389de19', '\x017fe5d9f9f176c57e65d24280f05716b31ab83f38766e39d81f608d0a4e6fc305ed543cb67a3ff67de4a28384dc25f255ca9d354df4abcc7f78d053c3201740ff', 'a169ec5eb4aed83712c6d1928d7fa112', 200, 1, false, '\x9729a154abb75292', 35, '\xc1b24f6f20f08baae9dc80ff73db1ef881b8d2fe026ab53e93dbd4f3a9b2d9be', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 116, '2026-12-04T21:27:04.67957Z', 'd20f373333dbec9b', 'legal_versions', '\x6ca23729e6e20f0dd57d4a3578d82bce1cd387204eaef3eaff5c913626d7d042', '\x01cb8b2f9562a9313e207473f8463d4b1e47da82eaf23a100d19ebabf17ca5432e113aba906ebb3cc1b23dd4c3daa66421fce22cafb85ca8157b0f23c611608440', NULL, 200, 1, false, '\x9729a154abb75292', 36, '\x590a5d3f732b4e817070d6937e5f5df6cffbb9b1a51556c5f26b7396f5953a8d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 118, '2026-12-04T21:27:04.685942Z', 'd20f373333dbec9b', 'legal_read', '\x6ca23729e6e20f0dd57d4a3578d82bce1cd387204eaef3eaff5c913626d7d042', '\x01a83f410204f6c6226153641c0cdce8c49ef3a6eed9523e0b917692f26e2dc44f64997750ebb59ee54b096e7e5d91b3b7a500b72a95f5ed5d08e15989c68a78db', '2da4795b69fabac3cbcd5798df3fba8b', 200, 1, false, '\x9729a154abb75292', 37, '\xdfea2582b2fb7fde59798cdc911ce389aa9a3e403cf2cea94ec54e1ac46ecd15', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 120, '2026-12-04T21:27:04.691904Z', 'd20f373333dbec9b', 'legal_versions', '\xdbce6c84a66db88a94033fadc5d27cbf8d9248d69fcc506437298e69a2915072', '\x014442562841ccba514d1d45704a5bee679da5aa2b9e59491ed41a23187e72757ab66df61ec4aeaf9a65fe9b34d15386930bb95381289c668f8f30b4611e378272', NULL, 200, 1, false, '\x9729a154abb75292', 38, '\x9d343009dcf8de638a95038654c6281d270c07146b08553a5d4035766697b2b1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 122, '2026-12-04T21:27:04.696028Z', 'd20f373333dbec9b', 'legal_read', '\xdbce6c84a66db88a94033fadc5d27cbf8d9248d69fcc506437298e69a2915072', '\x019aa3b0d810b8edac24e6798e16b42bdd0d5b08e989bfa18467973088026c137f8fd82b6618f21164674eee295bb85ca2af320078046d909551b430e2e4740de2', '7a62f033c2b6bcfaf1207501ee432a91', 200, 1, false, '\x9729a154abb75292', 39, '\x657264982b08fa08d48582c2a57005548167fdda45c74fe2c8d2e1a9b6b7fda3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 124, '2026-12-04T21:27:04.702221Z', 'd20f373333dbec9b', 'legal_versions', '\xf0c1b7d87fb36e725555d0c6dcb6780a5b7007ec2ca9c7ae3a8ed3560c707acb', '\x01d52ae3cc828fd783fafec9c8303b19961a110f7372891e2047d570cf3e4012bc76ebd8b4f1aeae1ba030424f7023fb2d5d166cb3a5a5cbea3056982093c567de', NULL, 200, 1, false, '\x9729a154abb75292', 40, '\x3bd15289d1015005b2465f7135df04b39963eb19ab53f3dd2d7e7891cb94be3c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 126, '2026-12-04T21:27:04.707601Z', 'd20f373333dbec9b', 'legal_read', '\xf0c1b7d87fb36e725555d0c6dcb6780a5b7007ec2ca9c7ae3a8ed3560c707acb', '\x01d3478f5211e2e9c4a2d6540072fd659a32bd413e5288b3b168d519afca0c191fe1290ca66d200bd6fd798ef19e512464927d5178a60b206aaaf793317c4d6532', '6675f3600c47d843f84f321babd7c599', 200, 1, false, '\x9729a154abb75292', 41, '\x78ccadc0ae090049988deba217014e47ce3bd630cb2785cacdc09bc541f95c36', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 128, '2026-12-04T21:27:04.713746Z', '2c6853badfedc4ca', 'legal_versions', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x016eba0d1503cd4e4aa8a36564d939f1f0bcb267c6e377e7688e9e5b49e081387b78e02345e0fc0a87b793be0b37912720e090a0270fa7f14813c5c067829e0372', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 21, '\xa4babe5d36906645d15abbbc772373b9999a5eeae6216294420a48aa4a81a21a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 130, '2026-12-04T21:27:04.719216Z', '2c6853badfedc4ca', 'legal_read', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x01fed647ab43ffc2a46189be8f789774e24f0db2d9e8a07bc09eedc739806a43d26841ff28d3cfaaa0ba7338e28f077a2c190875f7b81a0f51fea1ea494b9e9a63', 'cb3f66e04bf11061f2b3023615cf4269', 200, 1, false, '\x49f6b7d783dfde6b', 22, '\xde4093bd42c6b0e1231c9dd6f2e62ad258c03abb023155b010613f3f3cb7c5fe', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 132, '2026-12-04T21:27:04.725799Z', '2c6853badfedc4ca', 'legal_versions', '\x88b5f96e64248336d1aab2cb9464304fd32d976c4933a125777f5a5d3cac930f', '\x01689b4517feda9db64c6de526066f50ab9afc676b400f08a2a59bf27548ee5e587d3a514f8a844d9fd51ecfe82db668d822e10886c4bfe7a1ef7587974cc9a072', NULL, 410, 1, false, '\x49f6b7d783dfde6b', 23, '\x0e66df86323089198d9f2ac1ca63cdcee2186120182119b1ced7033226863770', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 134, '2026-12-04T21:27:04.729636Z', '2c6853badfedc4ca', 'legal_versions', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x016eed300205ce12b673800bc5bc56df41ff85f92876881a1627e9b023c4c7f0a9bd7dce07a467ae37eb5172ce93e67b9ca669c949af825f14bf9c4436335ec2c6', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 24, '\x32a1dd82ee933f9caf8385c5c35fe8160cc850ee498f10353a9a82009b377c34', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 136, '2026-12-04T21:27:04.733816Z', '2c6853badfedc4ca', 'legal_read', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x0188c47061d2e0a7c1f66a6c0a2ea31beecd97b4d7ab7fd977eb579bf3ba7420101b2ab77234a3e21bae27f6962d798522173ceaf63fe10b0e689661d3b144d6f0', '7c7daf91f132d2a7224f19c8e3a1f1fc', 200, 1, false, '\x49f6b7d783dfde6b', 25, '\x9c70d60085a71d015750a419cda904ac3374138d21a002e8c163827a66306483', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 138, '2026-12-04T21:27:04.739685Z', '2c6853badfedc4ca', 'legal_versions', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x0134c3c7f365fd65e6c4889fa6c77a5af114199ee3881ab643bdcdc9307638418b9649c5eae33675def836d80330ba3a98eef1775d8fd8c93bf4fa7d20e5e51808', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 26, '\x677be3a1e3b717409d9b9e44b110e779b9a8885d15f7a78fc8d05a25f2c51242', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 140, '2026-12-04T21:27:04.743621Z', '2c6853badfedc4ca', 'legal_read', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x01bbe623a1ecb7bebd3c1ba63942bc857f5ae2c001305384025608650f1c6a320f9154de501f18de04b9ea57bf87b8e97a4078ec616cef668468ef28de89903172', '53c3457b2b5db58cccfc8c332256cc03', 200, 1, false, '\x49f6b7d783dfde6b', 27, '\x8ed79e3693af25ae168a5732d5afecc87780759f4618830ab12f14eff5f5ad6c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 142, '2026-12-04T21:27:04.749393Z', '2c6853badfedc4ca', 'legal_read', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x012dd39cbec71acc69c703409fece03f52d71a7073bf20c38a07a23d1027340c4b0094eebc12e857ae76f2a1d0133d0101e6bf17ed0967b8532a1cf104efa6d5a6', '4989c2561d0411c08a4023b8cfda0589', 200, 1, false, '\x49f6b7d783dfde6b', 28, '\xb93489dbc5da9af5945dd04a67e07ff3bf1fe46ee690245a6266c11bbb94172d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 144, '2026-12-04T21:27:04.755318Z', '2c6853badfedc4ca', 'legal_versions', '\x7a9d5fafc2848cc5375f2ee52b9f6f9e961ac1912b0868d51c7e7d0f6881f95b', '\x01c8e73af62aedfe8dc5af0d4382923a6a50c1672ab3f3933dc3eb431789a5163d88eabdcb5e245afa32b7268fdbc10cb0086f711ce9160650bcdd04f11c53b7f5', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 29, '\x484b99f1f161437ae3380427cec53d77dbc320fe0a493409bd79c63c4785a205', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 146, '2026-12-04T21:27:04.759505Z', '2c6853badfedc4ca', 'legal_read', '\x7a9d5fafc2848cc5375f2ee52b9f6f9e961ac1912b0868d51c7e7d0f6881f95b', '\x01fb41d0aac5a1ee36a3ac6f2b5a14333205ff905052d03de85c5eac97a06ea59365e9195c1fd4e77aa6a65b85b1b9e9ab480f738beab50c920229772ae7fa65e4', 'bb0b893565a48c6a71588eb63dc0d570', 200, 1, false, '\x49f6b7d783dfde6b', 30, '\xa8da49bcc73e327d83efbfdb958f456817cd56cac85620fc9517bc30f93e6d75', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 148, '2026-12-04T21:27:04.765971Z', '2c6853badfedc4ca', 'legal_versions', '\x9ecaf19667e4d059aee5a90075f8d0f0cf45c32831713585468339c21d625cc8', '\x0175bd4bcf8acba4a92fc08436f62b74ba3bdf584c19a52ab72247d87381ffce253bd40a3be531f8a75ff3ade6e197c1b36537d10dd8d4bac52e63d84809e8b9a4', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 31, '\x9800dcfa7dffcc0072fcb9a5eb25832f883c8380b81a48d248939457b349720c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 150, '2026-12-04T21:27:04.770154Z', '2c6853badfedc4ca', 'legal_read', '\x9ecaf19667e4d059aee5a90075f8d0f0cf45c32831713585468339c21d625cc8', '\x014ad8e7853f263b6bbfebe7712bd8cd53c7c50c652b1a3658386da0f5fa2fd4c421f13ac2869bc6ea02df7511629da97aacf394a52518c19fbf2835aa685c3c29', 'f339bffb36e0b1e4b159ff5aad028da6', 200, 1, false, '\x49f6b7d783dfde6b', 32, '\xd523e56f1016d9e73076f407dc6659a718319f16c52a7cf4b80e252700cd7f48', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 152, '2026-12-04T21:27:04.776074Z', '2c6853badfedc4ca', 'legal_versions', '\x5646bd195b421faa3f3d26a9a904f227201d7a85d8e1d2e73d486d30dda8b6db', '\x01d19cc577b30a0839cd5c0792de3746d6b6d89094ce6e139970a2fbffd370205cff3193d34236d98f07e804ab12a6146eb39157a03a7abed0d0d083c5c5b0f152', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 33, '\x1ad11ca8a538ed09a21c69cec4e7a6761c819e08831f0a67c67e3cc991f818b3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 154, '2026-12-04T21:27:04.780129Z', '2c6853badfedc4ca', 'legal_read', '\x5646bd195b421faa3f3d26a9a904f227201d7a85d8e1d2e73d486d30dda8b6db', '\x01a35f5fcc851913b3d47c4877af143ded961d2a4970f29c310b2e51c047923a0e776a300283e6185ee907e930e2bfcab649b66bb351dffc94a1c3b6ef383e36a4', 'b26c9d4ba595e52a843efd1b7cd3e0d8', 200, 1, false, '\x49f6b7d783dfde6b', 34, '\x8f0892a3823338c516d7517e47569d2fed32dd09b1c0df488d7697570a34a5a4', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 156, '2026-12-04T21:27:04.789403Z', '2c6853badfedc4ca', 'legal_versions', '\x273439ebbd3a43a3a19523a6d23b36baddc015c259c025d64678d1fc35441740', '\x01d75744b09f9f62373c322f8874f31f8e8f233a0da0feb364befda7532e93f472b0dd508b6ce9433695f3329158737cb4473d52c0bd6a82089091fb705d0aee45', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 35, '\x2b6ad096f84f63f4f080e028e65a19b6f57d6c1957d6413ca708d93e1d58675d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 158, '2026-12-04T21:27:04.796243Z', '2c6853badfedc4ca', 'legal_read', '\x273439ebbd3a43a3a19523a6d23b36baddc015c259c025d64678d1fc35441740', '\x01680ae96f6797af5792c1446a9915b1b923ffa26f285e5eb83381b9abffc2df7a1f93d70142bc6359b8ad0bc789ea20eecb7d963c38725f3133bdee8b1194eb82', 'd75ecafaf70fdbaf9f5586f457a16fab', 200, 1, false, '\x49f6b7d783dfde6b', 36, '\x4af17da90dd7fafa6450436cb4a0d3c40ab0fdd2bfaa73abf0d3dda087c4990e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 160, '2026-12-04T21:27:04.80269Z', '2c6853badfedc4ca', 'legal_versions', '\xf359093d378c5316c8a56e9c00afede969ec096b7d438edf058a0015c0b4a3b5', '\x018207040411df8631ab4198294752f1d384e10a1f15c83f66add2c446c2510dbac48adc8ccec4a62479da5e9526b75251301db2ac9fd94bee8a267fb990e67096', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 37, '\x15bd989ebb430222856398dec4676f7d18e2e4d7e821e8b018f7d6049edea984', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 162, '2026-12-04T21:27:04.807383Z', '2c6853badfedc4ca', 'legal_read', '\xf359093d378c5316c8a56e9c00afede969ec096b7d438edf058a0015c0b4a3b5', '\x01e64b0acd54228f40e6c24b07de0b83f0b0bcca86e76558ec5664534b05970b113eaf7dafb7e29ef0e6fa602dc74b36caed0eb0b65daeb3dc1372bcc2145dc95c', '4b782eece178ce14d300616e028d023d', 200, 1, false, '\x49f6b7d783dfde6b', 38, '\x57011aaf27181b4ded85aa8efdb878153281c59a38b3db324a26ff78e380f176', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 164, '2026-12-04T21:27:04.818655Z', '2c6853badfedc4ca', 'legal_versions', '\xf1970ffe7d9001c2b012c2604e461a9e5b82b2ee80663c7c530e1954bb94ab2c', '\x010370c338688b47094e4c353165b7470fca6bf154e124be65c6cfa054000a9292e6a5f5e336ad67340423416b96dfc934076c65cb7242d5e1a16762a84c16dd90', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 39, '\x16e3f45029edc5e9d5077d15889028f82a6290044913ad383ebddd8b53b62ebd', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 166, '2026-12-04T21:27:04.823193Z', '2c6853badfedc4ca', 'legal_read', '\xf1970ffe7d9001c2b012c2604e461a9e5b82b2ee80663c7c530e1954bb94ab2c', '\x01dd89750d6bd68c9fdf5fd13af809d371b90b1f31513f4f485c3a2201ee22c0b50b695c7722ffb9c95b8cab549e6a32d1f17fc7a22df81c25e3924ae890f580ab', 'cd852d1d29d31bb275b196e40facef71', 200, 1, false, '\x49f6b7d783dfde6b', 40, '\x78d77dd98d751a0bf2f17e39360181ac9225c5f9c0eaf02ef278fa41faf0c65c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 168, '2026-12-04T21:27:09.859671Z', 'd20f373333dbec9b', 'create', '\x4c6713bd41f4f781d200b497f1795a16e02fa899a3e5700fdbf531d863706468', '\x01479cddbcb02077fd12352ae2a8913ee6cd39d19bb2bc8c6aeb5b85970783303058a8efb79cf908c1d508f37640b39179d9bd5db3bce8d7ec1aaf3abcb33fa449', '63b8474f2e7d2cd0b3b8c630d2a87f05', 201, 1, false, '\x9729a154abb75292', 42, '\x0637b09f292d4cf023afd272b3f851f1bd632a9b8e4d29b191e0513f89fe569c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 170, '2026-12-04T21:27:09.889578Z', 'd20f373333dbec9b', 'create', '\xd4f681b2e137dc39791dc55ea3eecd69e2641c3445446ec399edc5a148ecf523', '\x012cc858d80d0ba9e95bcef0ce3ec3594f1551b89e46e77c8ca7f841e749569261e4675518d69effab0982f4f3e162a4cba5e4a9a5b8f9533a6b4e6bd63665a514', '69e342fc304e0f2bcee9f7d9f2e52518', 201, 1, false, '\x9729a154abb75292', 43, '\x3a63c1b3099788c034751ce4a89258fe5726461a1f482ac7de90dbaec7d0e5d8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 172, '2026-12-04T21:27:09.912332Z', '2c6853badfedc4ca', 'create', '\x55c1a6e82c1ce6dedfe3638e981cc92c002c82ce1fee8bd1b6531ef8cd8a930e', '\x01c16f8eaca4d7d5e0f1a72a787d2f50802d66cd3eca1b1ffe65e5ef567c1dba441529ceae71e5bdb23a28500599c71700cab4d63ad3b909adc5c4ad7be72d4af4', 'a90a661b41d38457fae28a369d82b6f6', 201, 1, false, '\x49f6b7d783dfde6b', 41, '\xcce9703021be6da1aed18c637ac40c8d8b806d01be0b9cbdf26ca27a03de7748', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 174, '2026-12-04T21:27:09.934417Z', '2c6853badfedc4ca', 'create', '\xcf10d2bc3ca309fa0053e9996912d5d3e543983039d77d3c1d52736b4fa3e0dd', '\x01086f485070cb7fadd742c614313777d151a68dc3056d7acc2cfdf19c10be6bee0a672083e3786f7af67ce522387f8df539ec9f06180a61a13113f278137cacd1', '4144a31f98ceda8f5918a167f41b22bc', 201, 1, false, '\x49f6b7d783dfde6b', 42, '\x5332922ac66754de2d40883c6c986804ed25035e0c747c839487dc5783f456b2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 176, '2026-12-04T21:27:09.940926Z', 'd20f373333dbec9b', 'legal_versions', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x01a2935f3e60e7c42af473b129802d725085a495742deb6bfee3753920970efeca72809353a06d92757ff2d4c80f185b4f89feee169e2ca95e0188b6c0e03eeb48', NULL, 200, 1, false, '\x9729a154abb75292', 44, '\xb662d4724586e05903c3892e9edadef9e387ffa79c4b3fe5b0b88d23156f12c9', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 178, '2026-12-04T21:27:09.946394Z', 'd20f373333dbec9b', 'legal_read', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x019bea910cb382674f488af096a7357b1f641e01657e75affa2882dfe38d4776d6b558329dfd1912e112f2a718c44024d4ae0895ae4c8453c7fdd262fadf8df1e2', 'c5acceff00a30b87b2dc6ad36d37811e', 200, 1, false, '\x9729a154abb75292', 45, '\x1385920310ece4d0cf97b6df069a9e3060ff86976772378b51b498176657961a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 180, '2026-12-04T21:27:09.95893Z', 'd20f373333dbec9b', 'legal_read', '\xf8b04d470b0cdc5f7599e0574e6fabed3cc7597a4d63fdde9d1bbb24e53c5320', '\x01be13afb70c12f7c76e9803dae6242275a7dff0e53ca977e97a9fde932417fc6656bfb583a680021bc7876099b62e77852bfbd2be7af8aa2596f1f5827599e8d0', 'c15beb2b0fd1e2976b52f3626e213833', 200, 1, false, '\x9729a154abb75292', 46, '\x7435d47512ff53cf9210a298e3d1f2d92456b2b1e86c05a76e81d138f8065b2f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 182, '2026-12-04T21:27:09.966036Z', 'd20f373333dbec9b', 'legal_versions', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x013ed6f4b98e26b46634ae4a03a52a6b166546a5f24400eb7dcc6cd7c996b0be334474fb56df09b564fc12a4439dfe34f7d5d83fb821e7810c3d77cbf0d36fd579', NULL, 200, 1, false, '\x9729a154abb75292', 47, '\x7552ddee1e25bf528e25d7468b2963d6db1715e4b902f7b80f802a2024358c7d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 184, '2026-12-04T21:27:09.970988Z', 'd20f373333dbec9b', 'legal_read', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x01bb8130f666f0760497929709284fee481c1c0165a67180a3a8b258b5aefde7c67746670406a06dd38c66c5ab1fe959d599116ad1537185e00ab5450322f9de97', 'ad755183f60ecbbdeb1b482295963775', 200, 1, false, '\x9729a154abb75292', 48, '\x1c8d0aa6855bec2df724b1a7c05fc11916e8a0a10c4ae192b10930fdba914a62', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 186, '2026-12-04T21:27:09.977464Z', 'd20f373333dbec9b', 'legal_read', '\x6c025037f010c40d7c21cccb242ce1465dc60eeafc801d853af471c6ac5faf38', '\x01a8579b63b26081c187ed800a8fab391bd764365a9992b2784abb1e849100f31303d78e4f32cf0c70a8b536662d0d5b4b68979cd363da69158dedd38e62f0dcd4', 'ee5d38425bc9a5a7af51083270a85d9b', 200, 1, false, '\x9729a154abb75292', 49, '\xe4073cc230eb2fe485b559444199b18f676299935b2bfb4a15a29eac16a2483e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 188, '2026-12-04T21:27:09.983945Z', 'd20f373333dbec9b', 'legal_versions', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x01441a6d2e7cbca869ce4089efa085f208d08d52045e28a0275bbcc120a111ec260ff0901f070a883375342450536d90d088e84e41cd627200a50ac23d938cdea7', NULL, 200, 1, false, '\x9729a154abb75292', 50, '\xdb3c9504c389bb8881d4e67807946e79c63cea4879a28707e9d736ac41a9634d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 190, '2026-12-04T21:27:09.993435Z', 'd20f373333dbec9b', 'legal_read', '\x10518fd10e6d234695aa513ac71b60b2e6607080a8e5db035c8aeb1bf7de37ff', '\x011f5555e34aac898809ed458eda50f4f463358d647205dfc5bbd1b9c40992e576a646926bc69f7f69d807950bf47f404952ad2c11a30a124ac2bbfd1a488f8761', '4d461aa7bccc59f41131ce5c8c4424c8', 200, 1, false, '\x9729a154abb75292', 51, '\x343754e15a36547cf74954314f56e0af8e034576018dea32633afa68b6ac55e7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 192, '2026-12-04T21:27:09.999724Z', 'd20f373333dbec9b', 'legal_versions', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x01f32a7c76b9064aea8c85bf3f015f562f8e0606847cfb1e397590db509ef5c29a2c9dbe9bf0d1906c27f8c24218c4004143c3817f47cb1736f25f7c5a5367ebf8', NULL, 200, 1, false, '\x9729a154abb75292', 52, '\xae33766b52fb85fec799f14d3b38f35f1c21ba709652b14f7887b3caf7bbbd66', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 194, '2026-12-04T21:27:10.004104Z', 'd20f373333dbec9b', 'legal_read', '\x4e31ece3ea1d7816ec0ff25e96b834183da25290643fc30680ffa04483c72a37', '\x01f8870e9587ba3e1fa8855b1a6722b40e4c07488b5551c48e2ecbe253762f2fd08bc0c56130778516f021cedf4968f0fdaf17cd15c3f3e87614facf31a54da911', 'c9d9263d2b004e4ca64c915bfb32abf5', 200, 1, false, '\x9729a154abb75292', 53, '\xb298e4b506c1a98e456bde6a12af73f7836600f601d3b3313854ac805341db30', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 196, '2026-12-04T21:27:10.01011Z', 'd20f373333dbec9b', 'legal_versions', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x0141a4eede6d719fab22c721c8dcff36f62f382d570211b4bea59d9609e47440d727270be77c0b4b9b12300d857888f112c80ca1e607309f502edca1489969ae6a', NULL, 200, 1, false, '\x9729a154abb75292', 54, '\xf7bc8fac9e80ae20d6c9590ffcf977ee79766feed354669352166103d189ef22', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 198, '2026-12-04T21:27:10.014565Z', 'd20f373333dbec9b', 'legal_read', '\x4368ddca87b96323e5f641bf4b13e33d1b6af790fbc466f2a8dcb0bb6f328cf5', '\x01b2b149972d587e24699fd26ba78b5b0de36a2b88f6b21bb46818c6d2ce879b2b3cefb28cef34f5c4560db4813dda4a6c6b94d56887313dca00f8aa2b760cffc0', '5b753d1a0ee703967026e5c0b6fbe088', 200, 1, false, '\x9729a154abb75292', 55, '\x89f6d2d66b30db8777abef0013024a741bee21a52390063c0d7d3db55a408cdb', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 200, '2026-12-04T21:27:10.022078Z', 'd20f373333dbec9b', 'legal_versions', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x01c593e09f3f0a8994080e8632127dd4ff8b483437493950d2f320c837bc57875699f89b104503fd0eb080c7d4d7ace82be9981ddeb363ce9051c26470d2186d03', NULL, 200, 1, false, '\x9729a154abb75292', 56, '\xf2e50c68b8b3e53ac9a251d22de21c936273464c7506251699a2df463ff981c6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 202, '2026-12-04T21:27:10.02655Z', 'd20f373333dbec9b', 'legal_read', '\xc41c649288a387a1d452e3104bf4848677192b04241b32b27a26d0c75124178a', '\x0168fb5e227abefb8ab8f0fe864a671c8a5aac92a1075fd54b12a965cfc5d2fc341f0a1eec5947cbd74cb4f46cbe5fcd1059596e275797a8e83bac980009c15f22', '930afb0861ff0014c8b062412af6f335', 200, 1, false, '\x9729a154abb75292', 57, '\xfa61771d6565e99177aabb66cddb61db284f2df5e4c8128ab7dbcecb2dbc5df8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 204, '2026-12-04T21:27:10.032749Z', 'd20f373333dbec9b', 'legal_versions', '\x07eedb1918a89e5715ced61de87349413a462b3cd94575dd9816836ce389de19', '\x01ddab50a9411a8fb588fdd9a41a620ecd52d5ffa221b3fca27313bc5cbf64aec5a2bd324db20a049a69b6efb3ca937c677c1312a76740f35118ca304ec9e308c3', NULL, 200, 1, false, '\x9729a154abb75292', 58, '\xc435abc152d012fca55dc3c1efeab85e7f4469fff4faeeaf80ba0ec8e98adec1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 206, '2026-12-04T21:27:10.037008Z', 'd20f373333dbec9b', 'legal_read', '\x07eedb1918a89e5715ced61de87349413a462b3cd94575dd9816836ce389de19', '\x01dca863c833e6882b772d4fbf37a676a6feedb93495cb701244b28c215f2b523e0e5144eb9ef0d4cb710754b22a72bc9e7ad0c57e48801600f004ac828e5f640e', 'a169ec5eb4aed83712c6d1928d7fa112', 200, 1, false, '\x9729a154abb75292', 59, '\x8eca0df287c03a0174c064ac89dcb07d91bb4f882bc18534dddc22939948622f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 208, '2026-12-04T21:27:10.04315Z', 'd20f373333dbec9b', 'legal_versions', '\x6ca23729e6e20f0dd57d4a3578d82bce1cd387204eaef3eaff5c913626d7d042', '\x01af2bd581a7be0801d0b76690ee484366cfc159175c9d63521b47e9472115803682e5ce0d561989c1338f6cb99be845ef7f89eda15a4acdf586f5fa012099fecb', NULL, 200, 1, false, '\x9729a154abb75292', 60, '\xbcb7a241715cba772c060b0e65e96642d4b9fd08acad0e74481b222e2d8aa921', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 210, '2026-12-04T21:27:10.047616Z', 'd20f373333dbec9b', 'legal_read', '\x6ca23729e6e20f0dd57d4a3578d82bce1cd387204eaef3eaff5c913626d7d042', '\x016f95c70edd42b881bcb598867ac97e8023c9e5626ca6f2ed6c9200d7385bde4bd47e7995e6cbe0b384c56c1f3722af441761e38d7930a24417ce857479c4053a', '2da4795b69fabac3cbcd5798df3fba8b', 200, 1, false, '\x9729a154abb75292', 61, '\x707c3f94952e5d60ec155940e2eb7b0540d46fbfbf153a0348ec8186a75cabf3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 212, '2026-12-04T21:27:10.053636Z', 'd20f373333dbec9b', 'legal_versions', '\xdbce6c84a66db88a94033fadc5d27cbf8d9248d69fcc506437298e69a2915072', '\x01dd92b137a21e15183baaaf3a347ffb923a14610553e05ada241f3db7f9cc83012de8da5bff3c22945bc92572d6220de5ed01e0e6a917f81d8b2f8b8436561591', NULL, 200, 1, false, '\x9729a154abb75292', 62, '\x73386a82693c94404c0e3b9351b17297c86f3e5578956a79faf4120680991aa5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 214, '2026-12-04T21:27:10.058062Z', 'd20f373333dbec9b', 'legal_read', '\xdbce6c84a66db88a94033fadc5d27cbf8d9248d69fcc506437298e69a2915072', '\x0194e2210bab1af60a54a4b62588a06598c97f800eb2e2cb2e46fcaa0e47f251fb3c43635b283d55413b74f29e9bc3d82869ec286bf6057cb2d48e0d564931b651', '7a62f033c2b6bcfaf1207501ee432a91', 200, 1, false, '\x9729a154abb75292', 63, '\x7c9f3f9bb9e7c0fe968c2b0476a359d205e6b91b3f4470224892cb86311af5b3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 216, '2026-12-04T21:27:10.064088Z', 'd20f373333dbec9b', 'legal_versions', '\xf0c1b7d87fb36e725555d0c6dcb6780a5b7007ec2ca9c7ae3a8ed3560c707acb', '\x01e64760f9f6b5a9488628c89b04a01b9e4ad9c9cfdf8bc082fd73dc733632be0c7b2040d81a1b602c80e4a1c0f8301db3ed8f3ac4e029201cfe23e70f81774b7a', NULL, 200, 1, false, '\x9729a154abb75292', 64, '\x10d9e35887297fd9e33fbee0e658ee88d5a31b53de25e9457c684d76c73b6654', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 218, '2026-12-04T21:27:10.068547Z', 'd20f373333dbec9b', 'legal_read', '\xf0c1b7d87fb36e725555d0c6dcb6780a5b7007ec2ca9c7ae3a8ed3560c707acb', '\x01815194838f95b394cda2905274f26270edb22ae09867965d13c9aacb39839d598eefaa79a5dcf1dbdc8084aa3850186b30f34e2e972a6fa89a4034829bc8d4f0', '6675f3600c47d843f84f321babd7c599', 200, 1, false, '\x9729a154abb75292', 65, '\xe57acd724a5b7f469542fe8d8eb74c5d896727fc637fce934fdf405acb93e7fe', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 220, '2026-12-04T21:27:10.074869Z', 'd20f373333dbec9b', 'legal_versions', '\x4c6713bd41f4f781d200b497f1795a16e02fa899a3e5700fdbf531d863706468', '\x0100f6c90fdcb0095d00f1f46eef0beafe55509ee641f94a7377aeea2f96453b5c6e286ac87af8e99edcee2e5ceb2dd29ec342247ef4d696367efafe64875360b7', NULL, 200, 1, false, '\x9729a154abb75292', 66, '\xfe06ab643c6aa148f52b09c676e95473dec906aa36c3074cb8baf03da0da1b7a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 222, '2026-12-04T21:27:10.079342Z', 'd20f373333dbec9b', 'legal_read', '\x4c6713bd41f4f781d200b497f1795a16e02fa899a3e5700fdbf531d863706468', '\x01416fb86887e78e374fdb34754ae15d6195e96bb7ac38238f2296ff14f3b7353278dd297aa6c2033f154cd37a3a6ea4bee7aa95ae4ddd1e35011fa6aa692816f4', '63b8474f2e7d2cd0b3b8c630d2a87f05', 200, 1, false, '\x9729a154abb75292', 67, '\xb2da20cc4a239bf9df03bb8fe7c8039df00d09d96a31f7c455b5b7ae475bbe39', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 224, '2026-12-04T21:27:10.085697Z', 'd20f373333dbec9b', 'legal_versions', '\xd4f681b2e137dc39791dc55ea3eecd69e2641c3445446ec399edc5a148ecf523', '\x010d80f81c185e266c8c98de073eadbe40700553345606c1b4d60f7b94c3112e7c62bc57c2773a7bc74e55be71b4b59da9c0c45588faa54d4a5434b09f31094ade', NULL, 200, 1, false, '\x9729a154abb75292', 68, '\x7b09383390c6029b0cdf1fca391ad43f6b2245d4ec5636da21d680244d5d48a7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 226, '2026-12-04T21:27:10.090205Z', 'd20f373333dbec9b', 'legal_read', '\xd4f681b2e137dc39791dc55ea3eecd69e2641c3445446ec399edc5a148ecf523', '\x013bc98492237b6e1a1a399da678a9d5fa913cb571323fa2756fef00e69981392ce31b7c497197ef1b2a609f83adaac667b3fc25e2c0f9e45b3179ce863d40c2d7', '69e342fc304e0f2bcee9f7d9f2e52518', 200, 1, false, '\x9729a154abb75292', 69, '\x5fec4feb15c47d591b884d0e4fc025a61d426dd34c2bc0b370b3c8ea582d6035', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 228, '2026-12-04T21:27:10.096671Z', '2c6853badfedc4ca', 'legal_versions', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x01b3ed8d2befd6fc579eea22ded1231f37c9ba86a4a87187e025387fa11bc3f84a97317b0110a4cf111b9635aa0f78f573821cf87b8b261b830369b3aa91ffb064', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 43, '\x040c83ee79bdafe302050513b10a9670cad6c8af631a5677b541c762ba78c815', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 230, '2026-12-04T21:27:10.101129Z', '2c6853badfedc4ca', 'legal_read', '\x09954278b2b2834fa15a800cb09753b3bc84f21730a8791998aca981fabea297', '\x01bd5946662828933c8f18394cb60ba3c6d9de93d759e5a616f566656a9881f31229c76e660839af7345343542ef52d7e646ef1a38306c9adbeb0c7a9a7203fb81', 'cb3f66e04bf11061f2b3023615cf4269', 200, 1, false, '\x49f6b7d783dfde6b', 44, '\x196496675d3085ea7dc7e03a2e75cfe4e2cf6562ccead9cd09645c34d708e359', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 232, '2026-12-04T21:27:10.108686Z', '2c6853badfedc4ca', 'legal_versions', '\x88b5f96e64248336d1aab2cb9464304fd32d976c4933a125777f5a5d3cac930f', '\x011c10b3d8d60560907d80e8c5e4509d04c498ba49b5b98705b247018a50ee79cd91ad34b05f34c0cf75396fb61fe0b66c6d352be8471aefdf8e2a496d754ad540', NULL, 410, 1, false, '\x49f6b7d783dfde6b', 45, '\x7ab937ae7c243f44e14ac7498542be39ed9591eaa0cba2a50aa1ab2c828623dc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 234, '2026-12-04T21:27:10.112668Z', '2c6853badfedc4ca', 'legal_versions', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x01869bf7b4d4decd604e5b96ebc8218843bd7374a91fa93e06f98120857b5c7cacaa812bec25d3f76a0db597c74b07690ef9c265c6139aa42f80f8dfc9281356ca', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 46, '\x8418d654bf44d02b7553009f95a9e229a465a2f73b7f38aa1122954b85afbcbd', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 236, '2026-12-04T21:27:10.11727Z', '2c6853badfedc4ca', 'legal_read', '\x170eaf082a80952caa5948611c9903874826bcfba803b0b0b2b6c26e5742fe41', '\x0126a2e7741d4554658f68dd8c4ecb4d91e23ae69f3e84ade9c1e933e212f5bd3b9a5dd8ed1a59de9f764c7138e8893a6075a43562b0157b2fe2f6042a9322bea5', '7c7daf91f132d2a7224f19c8e3a1f1fc', 200, 1, false, '\x49f6b7d783dfde6b', 47, '\x755253fd56dc6831e2ec7171454e6e27f6f83b461ac3f521aeeba90558cdcd09', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 238, '2026-12-04T21:27:10.123428Z', '2c6853badfedc4ca', 'legal_versions', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x0197c54188c2c6dac942c8d16d8a32de673066db560972007724f71c473850ccfdbcbb375c7e3e64f6a7dc2754f5f8d5ec7ae43aa1c0c9586fc125c2e63220b7da', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 48, '\xe082e6cc1fae839bee46f9cd0f33c62b553aeb033b1f8952a481ee4be23dae56', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 240, '2026-12-04T21:27:10.127994Z', '2c6853badfedc4ca', 'legal_read', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x01199ddae535d2de057eb3b1b5a5c665fd4af01b7206a1b7f14b8ff9d6a0ba155927ad53f831687a609b748e4c64a1ad471c17bc7ad296a01b3aa0cb8b77f8d0c3', '53c3457b2b5db58cccfc8c332256cc03', 200, 1, false, '\x49f6b7d783dfde6b', 49, '\xd7f979199145d23e6a4674182e5ef7616025c01d254986b20280846e674bd39a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 242, '2026-12-04T21:27:10.13418Z', '2c6853badfedc4ca', 'legal_read', '\x31c592e9e7fc40a97aaa0761acda2c83bf202512981e977bc6f4958d26b907ed', '\x015a1250deb20491169fe97be723bdde45f81475797d8a99c8418b21a2d9e1e2c229e4ce0fc744513a331ab38919e3c8048f8c7064cfdcad39626727689fd511a3', '4989c2561d0411c08a4023b8cfda0589', 200, 1, false, '\x49f6b7d783dfde6b', 50, '\xd77352fbe343dd92812cf762ac917810a2a13abaeb002e0e84369e2b5e7fbacf', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 244, '2026-12-04T21:27:10.140236Z', '2c6853badfedc4ca', 'legal_versions', '\x7a9d5fafc2848cc5375f2ee52b9f6f9e961ac1912b0868d51c7e7d0f6881f95b', '\x018c8f78ca2994807cd341144d2b354824f08c4cce3382b9683c98506e60b08fb0c823f72de779e8e957c5d854e9a253e4f830aef87539fcf0e31bc7efa018e0d4', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 51, '\x3f842036d890777f49d99a60ff54fbd6bb6b1bc45a72cc663509d8ce30420568', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 246, '2026-12-04T21:27:10.144687Z', '2c6853badfedc4ca', 'legal_read', '\x7a9d5fafc2848cc5375f2ee52b9f6f9e961ac1912b0868d51c7e7d0f6881f95b', '\x01bad40a6f19b90b86f41246fd92d120aac5a21b14b379ed20054ef50026554e3b4657e808444549ab66df620b44133c1d9aeffc9c6dac37f05fc5126881e608c2', 'bb0b893565a48c6a71588eb63dc0d570', 200, 1, false, '\x49f6b7d783dfde6b', 52, '\xab540c40546871b4a5209c1b822612f41688cce9e67d465e424893014f88ce51', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 248, '2026-12-04T21:27:10.150507Z', '2c6853badfedc4ca', 'legal_versions', '\x9ecaf19667e4d059aee5a90075f8d0f0cf45c32831713585468339c21d625cc8', '\x014dce03371043a20d990ae6f6d9c4e265a7b02f07b70732c28d650a4fa396c9bd8600f507c7e2c86948f4da6b0e5a6b0ac11c15c7f3396774da7d8cd2ee3b56d1', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 53, '\x0dd59edaae7fec59b52b4b8748fae85437308ada13caea8e913f28485ea9ac9d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 250, '2026-12-04T21:27:10.154546Z', '2c6853badfedc4ca', 'legal_read', '\x9ecaf19667e4d059aee5a90075f8d0f0cf45c32831713585468339c21d625cc8', '\x0154908e8fffa71de5128cc3f3aaafbfce6d70354f85680ceccee62981749c10a77ac9aefc37fc4cfe59999667cf05661cbb15801af5da96b491fd56a2b7e54c2f', 'f339bffb36e0b1e4b159ff5aad028da6', 200, 1, false, '\x49f6b7d783dfde6b', 54, '\x50f506de154b845ebf0c72d2c34411ba2e81c51ec9dae420d3c1268f2abc7f01', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 252, '2026-12-04T21:27:10.160305Z', '2c6853badfedc4ca', 'legal_versions', '\x5646bd195b421faa3f3d26a9a904f227201d7a85d8e1d2e73d486d30dda8b6db', '\x01514e8eabbb6d677c74b9011c7e55664a484b7623d741f514702627b5e0d85700b59a837680f11a7ee839af75bf739aaff4a826163aba553cb209c6c8f2272176', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 55, '\xe741d9b3e2081b2b0623bc62f146a8d919d0f2d4ac3ba51e1c8b158d705afd0f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 254, '2026-12-04T21:27:10.16441Z', '2c6853badfedc4ca', 'legal_read', '\x5646bd195b421faa3f3d26a9a904f227201d7a85d8e1d2e73d486d30dda8b6db', '\x015ec7da84ca76f2a647ee58a24032376c06bb77af39752b51b5db1a15ca60e30a748a4ab6c7581f63f106399b40aa603cad5b11f13295972f001dd71540793b23', 'b26c9d4ba595e52a843efd1b7cd3e0d8', 200, 1, false, '\x49f6b7d783dfde6b', 56, '\x06a7d7dc190df3c3605dd038f990e8d54acd2b0688136897b6bb50ad4be96ca1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 256, '2026-12-04T21:27:10.170178Z', '2c6853badfedc4ca', 'legal_versions', '\x273439ebbd3a43a3a19523a6d23b36baddc015c259c025d64678d1fc35441740', '\x01aa99a9858b4a2384fd4b56e39790d3756745cd41149ec6b0f8fc00323099f2666fcb8560604b02bc0df2de665c5c94a546de107244a2a5deed6879381af6b0b8', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 57, '\x3704fa2e53c818e41cb69befd5481498160095e9623a4878592fc565b2721a28', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 258, '2026-12-04T21:27:10.174377Z', '2c6853badfedc4ca', 'legal_read', '\x273439ebbd3a43a3a19523a6d23b36baddc015c259c025d64678d1fc35441740', '\x018babc47b50250893911b25ee3c4984ba3cca9c1882160eb3879b179ebba53f6a6875edf23ac8171afee4963f2aabed8ed8f4d236b4b47e9f14c94488f05696ea', 'd75ecafaf70fdbaf9f5586f457a16fab', 200, 1, false, '\x49f6b7d783dfde6b', 58, '\xa2285ff67c880c9e213b1548ef1a91e3cd00f1950464f9b975ada58ff2767285', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 260, '2026-12-04T21:27:10.180242Z', '2c6853badfedc4ca', 'legal_versions', '\xf359093d378c5316c8a56e9c00afede969ec096b7d438edf058a0015c0b4a3b5', '\x01d25fd3c88f0b23e719f7af27c7032ebcc15b500fef9235201f6b3fdf336f15656652aaf5bda970cd47a37ef530a16550eb7b354e7ad76e116920247292eab867', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 59, '\x21ddd22b136c85074243c86d7c2203eccbb9e3178be40f8af7a10b7393293d51', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 262, '2026-12-04T21:27:10.184489Z', '2c6853badfedc4ca', 'legal_read', '\xf359093d378c5316c8a56e9c00afede969ec096b7d438edf058a0015c0b4a3b5', '\x0166de798f0fe1f21d3218f06d7f88630ddaa59211f3f2a50be9fa620d9ddd368cc532a5a43cb4175bbe71e1a042d981c58cc9f680b38f7f914a735bf255c946c2', '4b782eece178ce14d300616e028d023d', 200, 1, false, '\x49f6b7d783dfde6b', 60, '\xe05ffe3b24f268df4ef2dd20848d5a6d7f4310df96cc3fd7fc2dd5e79a56f103', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 264, '2026-12-04T21:27:10.190448Z', '2c6853badfedc4ca', 'legal_versions', '\xf1970ffe7d9001c2b012c2604e461a9e5b82b2ee80663c7c530e1954bb94ab2c', '\x01f37cbb1d9dc993ba093ebe6a0d4c8dc3a8867fc95d001f2b30e2bd355ecab09c1c320c4eae9d8246804bbe3f21242c710e32c2bcb37dda92b43e201eec6dadfb', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 61, '\xd758fc2805195336e408dbc1b12000cdb4340373bd4eb7a1bb15eb5852a3c6c5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 266, '2026-12-04T21:27:10.194649Z', '2c6853badfedc4ca', 'legal_read', '\xf1970ffe7d9001c2b012c2604e461a9e5b82b2ee80663c7c530e1954bb94ab2c', '\x01195d465159ff4382463dd6f88a20a6f0e248bc5844cd580c00228b15deec7002cc6a0b5bb0d605ae311e80064367dbc15c270c1c4d62294975341b5784335154', 'cd852d1d29d31bb275b196e40facef71', 200, 1, false, '\x49f6b7d783dfde6b', 62, '\xea249838f60646e96223c21cddd3ab7321a51224fb8ace35f7b6fdebfaa6a469', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 268, '2026-12-04T21:27:10.205011Z', '2c6853badfedc4ca', 'legal_versions', '\x55c1a6e82c1ce6dedfe3638e981cc92c002c82ce1fee8bd1b6531ef8cd8a930e', '\x0147088c2c0659bcc1a3f77c7712e41ab52708afa49f6b569d4c8f12015edf969c607da76eae1f3e476732e9d7e6079b1c2d7dae9b652f9c53ee129778b224d39a', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 63, '\xb1556b89fd7c0e22ddee76fae82ee00610dd740dcf64d1cbf2ee22f414e4dc22', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 270, '2026-12-04T21:27:10.209445Z', '2c6853badfedc4ca', 'legal_read', '\x55c1a6e82c1ce6dedfe3638e981cc92c002c82ce1fee8bd1b6531ef8cd8a930e', '\x01c0aeaab030174c96a37a1f32e28073e8ab7fd5a829f39d367828cced95e5467e746c277fcce2b2636817527a4b5e8f561c4a96bb81be96aac268f60a2bd9da36', 'a90a661b41d38457fae28a369d82b6f6', 200, 1, false, '\x49f6b7d783dfde6b', 64, '\x320373d34f71e987e4763f9c5e6b775fdd24ddc369a04f9471f899105ddae298', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 272, '2026-12-04T21:27:10.215758Z', '2c6853badfedc4ca', 'legal_versions', '\xcf10d2bc3ca309fa0053e9996912d5d3e543983039d77d3c1d52736b4fa3e0dd', '\x01aa55357c3c59c590df195fcfefb527b1f068d289da2ea5017d932281ff762858405ff5dd1a4286090649679e23716e7a4417a2305b0a2aedf337058e2f30aac9', NULL, 200, 1, false, '\x49f6b7d783dfde6b', 65, '\xf2df489d6ed4d794a676d336d73fcea8267cedf1e98ebf3d754efcf8477c93fb', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 274, '2026-12-04T21:27:10.220201Z', '2c6853badfedc4ca', 'legal_read', '\xcf10d2bc3ca309fa0053e9996912d5d3e543983039d77d3c1d52736b4fa3e0dd', '\x0174de6af0406ce8093355ff4bf8806dd48db69052b2dd7554d4c70fc1d6e8d2d53e172fb16656947fe7bbb4088b68dc67a1c70f949ced30b3f26c7c99926e7ac7', '4144a31f98ceda8f5918a167f41b22bc', 200, 1, false, '\x49f6b7d783dfde6b', 66, '\x1e52dd6019a1b12cf4f57750b1d9b52d133a13af82f96779af2bb6747100d1e7', NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x9729a154abb75292', 1, '\x0133e4f81326cd43df9d156abd551f2ce90937aaf4fc8d751899ff99e5cb9173432b75a14921e372e4ef9ec06f72cdc017de8789d047d2a6d7381ed316');
INSERT INTO vcon.audit_key VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x49f6b7d783dfde6b', 1, '\x01f79c3d8fa42065c675cbcd2fe43774c8284f7f768a8bd91ace8dae7f9bc7fc163ee34faba6b87d1bd94d8e20c2e3486eb44f0cd5dc12ce3b6a2cd868');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xd85470829eefc391', 128);
INSERT INTO vcon.key_use VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x31b6952db2c1b4f9', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', 2, 1796419628490716000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', 4, 1796419629459915000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xb26ffb7be1ab8c30', 2, 1796419601724599000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x3ed6932b579b91ad29049cb343a72add', '\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x016eb99b980f3897e5a756608b7d53e6ed5a2bd7bb4b1e33fd138a077911f0337de576', 1796419617253816261);
INSERT INTO vcon.membership VALUES ('\xe559050c2404f2656b3e0893899d3ee7', '\xf0c06e92b2ccd393e205aff6773d0b8d', '\x017166a246824fad000b116d3e49e14b61cfc839c6fa003dbc5ecb83f5c49ab844cc7de3', 1796419619056155423);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x791713bee8244b5b5bee9c178cab3b13', '2026-12-04', 12, 12, 7401, 1796419627556026286, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x72d37eab187dedb231c8e40aade4f18d', '2026-12-04', 10, 10, 6237, 1796419628550422164, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xc3cbd4429e156ed8', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-04 21:26:39.965547+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-04 21:26:40.001485+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-04 21:26:40.009314+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-04 21:26:40.009942+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-04 21:26:40.013349+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-04 21:26:40.016646+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-04 21:26:40.017234+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-04 21:26:40.021717+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-04 21:26:40.024206+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-04 21:26:40.024759+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-04 21:26:40.025871+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-04 21:26:40.02962+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-04 21:26:40.035826+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-04 21:26:40.038239+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-04 21:26:40.040659+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-04 21:26:40.045715+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-04 21:26:40.04709+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-04 21:26:40.051009+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'f106043f0582d4837a49e3e4b59e43bf');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x38dc71cf625a5ef983b299da17923bdfe80190c122cf5247da2f2928af1d23ae', '\x0165cd0e2cc8148ddfb46f0d0b8c7d3128aa72303c455529424604a87ae29602422db80976', NULL, NULL, 1796419601737859000, '\xd85470829eefc391', '\x0116f6c54a1f27a75fd67b3aa14084987b9c1f34597a1af6a879e53a638884bc7213063b5c14678631dd5c696c6c1ba25f0a26556e2eff845e5e912e75', NULL, 1796419601737859000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x9d05fd86287a65c4cf1793d2bca6e3d06e2bb684b9cce253ff93c3065cc25511', '\x019f6c1147f3982d1a0cc77235b1fc8675e009771b063274fd42f7d8dd72d208214a9dd1c5', '\x0111eec953e5573d60753887eb220247dc38251013131f4d71705d36edae02', NULL, 1796419606488639000, '\x31b6952db2c1b4f9', '\x01903ddc99fc32b5e4b5aaf397b00b6eba4519f454c76b1552b56063a362e1615e477bcc73d19a57e7bfcd2dc0973e290ea7c7f16607a92654f7bd2f01', NULL, 1796419606488639000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x8be01686948b2c96');
INSERT INTO vcon.tenant_catalog VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x97213c10f070d717');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', false);
INSERT INTO vcon.tenant_lock VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xa143380af97e0b28388f2a13d255a50b51fab61ce421691bf0381e9437b426c8', '\x0146e9ace0331c4e74f0c9d050b9a1179d62f0f13c0ae0829a73820ceb1f7609bfa1b9d0ae18e1cf77bbe7dbe7', 1796419621998490000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x3ed6932b579b91ad29049cb343a72add', '\x013fe8309e49a8a42e9a655eae859460bdf49b088b627c6f15273ac71d9652d7f8b0a9a86a59bd86b4f376', NULL, NULL, 1796419613807693283, NULL);
INSERT INTO vcon.user_account VALUES ('\xe559050c2404f2656b3e0893899d3ee7', '\x01add80753e598d9689f7b57133c1fba3e78cd834928166a1881e2c875dc6d80146662409705866a3a777cbb', '\xbebaa47a549bb6b4444d40512dfe343666dc247ef19a35999161598a122200e0', '\x019c8c8341e0aa3ecbd13d83d6e9f627e988d46c2bf77c56daee3fa867e95088fc10d24fd7146a4dad9c67f0c4728c170faebc6b67e841e1e47fe89fd9240c5d', 1796419615461013093, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x39074aa20e093cfe71ffd19bb0534e64e4ddf4c0e7202f5d35cbc60f81d18a35', '\x018cfd81732f529e0d7d60606fdfb370d65257c46dd9e6df2a51995f4635a0bb373182e69e3e649bfe234f6e10', '\xa169ec5eb4aed83712c6d1928d7fa112', NULL, 0, 1796419621514607000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xe6b68d82f5482644b895c2c83f2844bc51b0fc215c150edfb6cac2487fbb1f5b', '\x012150b7ce15cc98767c112f0b80db6e4f531d2884b3c7178fc5abeef643691937a08db08b3294526b57056ea6', '\x2da4795b69fabac3cbcd5798df3fba8b', NULL, 0, 1796419621557513000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x2b7682b93dff05a15bb2b6330ca495db14f74f324252dc1ea6487d8d85835bdf', '\x015cf24a34b5e638ef98f1c78deb7b0d4b2a351d67c43ac7c34207bcb92a096a27dc24d63132161daad8ed0a0d', '\x7a62f033c2b6bcfaf1207501ee432a91', NULL, 0, 1796419621576648000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x829881bbbb49ecf98ddf08aa5275c42c8f1af1f0ce813c1738449749c3c7dda4', '\x01434ba6ed406eeda395164bfbb1b39ab8fa2d1b9f0842e5c2eeb538fe966feeba5e4cbdbeb0b4fa94fcfbe0a9', '\x6675f3600c47d843f84f321babd7c599', NULL, 0, 1796419621595913000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x8a0ff5141b1598efbd6071bdb2ca070e49f28c783af645cfa60774edff80a99a', '\x01fe80d58e5fc7fdf981633885df71c6bcafd8739a270c72dff11188875131d98aae93ec8efba973f5c8044e37', '\xc15beb2b0fd1e2976b52f3626e213833', NULL, 0, 1796419621314262000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x42ca1df8d865bd0f6c623c5a6cbcb6076ff8128fa6f5f4700f418c732521e0d0', '\x0146baffa32fea6e496e45ecd145e4b40abaa1af5e12715b3a4d7facf678b9ec2f1bc73d22a2d0ac0ed4b8f258', '\xee5d38425bc9a5a7af51083270a85d9b', NULL, 0, 1796419621351851000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x64f49f458ac5d285be0af3d8659ae74bc4af6070de5162ebb7b617b669267529', '\x012e68da3b3fabbb0a27d66ebc13dbb0050a8d95b8e73a16d9aae1379d526183b2c40258a59af251e1dae214ff', NULL, 1796419621642597471, 0, 1796419621371651000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xfff6137d44e4b7738432091780d383afe647e1f2d2ee8b5699cc89f535ad2c31', '\x0197b42bff77d954be4d81d2eb1510032430d577cf009c11ab4825110199f25b95e3cfb416a4c607b00a703222', NULL, 1796419621648682255, 0, 1796419621390986000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x3f030a971191f55a72be349418d2596c61a385d417ed07a7eaa8d436210a80b0', '\x019f3f4a69f0c106e5ec6d655d2edd1754fd3f97a27cd426f18f4479a7b7aa36676525a437a550b78097439e4f', NULL, 1796419621658079776, 1, 1796419621435586000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xd459b16099a9b074b88575a951f8cc8177f1f6933b2d89d21de77c8ffa53deaa', '\x01ff729acaa160fc828281af48c326dfd5a04d7749a9894beee13d29e04076496b1e209a8b4f57c9e5816b2b40', '\x930afb0861ff0014c8b062412af6f335', NULL, 1, 1796419621472548000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xa2b23bc168708e44e90665b6aa65bab0ae19da7a3689b9a357ba9b564631d77d', '\x01d9884939d0740f4a8f1dfaa63cc90116592949f67c506e70ebd4d07c9562754ab694f074f46ec021fcbf0043', '\xbb0b893565a48c6a71588eb63dc0d570', NULL, 0, 1796419621768692000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xb255c55bcbef9dc2dea4ece096ed889da9f7f4a879b822cb6f03e228ce114553', '\x01773a1bc50a748185044764ae3f23554235cb82b4b65f3dd80e5c214954d796084785ad9ac755083af1921f8a', '\xf339bffb36e0b1e4b159ff5aad028da6', NULL, 0, 1796419621805106000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x013ed0d8a884f9ccaf55d1f3d10cd0ebcb7fea31b1c46a665653819e78ac6f49', '\x0103c28fec6e688e7da8642ad4fef4cb78bd13fa2f6529dc9e1a2c5ba4e17fc02058f981ca9dceeb6ea86427d7', '\xb26c9d4ba595e52a843efd1b7cd3e0d8', NULL, 0, 1796419621844827000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xe8be5235f0f049eb6e05fe2fec9ef8e177c2872ed0942f2334f3f7f46811502c', '\x01b83d092361c213505360cab318b2650c2e759ffb41f9f667c99831e4c72e86f2886dc31d59b4e7cc250382d9', '\xd75ecafaf70fdbaf9f5586f457a16fab', NULL, 0, 1796419621881977000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x608530110d4ba12c9474ee8304f41f6663707b794da8dfdb37db646360a2ef09', '\x01138824576be2396b0a0581a25df9aaaa296b8756c2bc5dbaef719e914b7a81429f1c62c95e83e04382c7eef2', '\x4b782eece178ce14d300616e028d023d', NULL, 0, 1796419621918204000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xdb230dbc5198269d77abdb1a6f51a3bb19e588053e389b30c8dc8eafcd61fef8', '\x010286782d069a770ab28bc25c6332dfc6a4da3d28f255a3f904b7394b0ee604e1963f741f24010df96c32783a', '\xcd852d1d29d31bb275b196e40facef71', NULL, 0, 1796419621954085000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x927f73aa57bd8b1a1719f32b3a039cde328285d1c03947b84fd0b50351c10952', '\x018a5d0ebeb7b207a20ae5f33cf5a02d0fb29b25f0104f5dc721d935c73035b201e5941d05049fbc38b8869730', '\xcb3f66e04bf11061f2b3023615cf4269', NULL, 0, 1796419621681473000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x47f21f92da9240df6b0ce90d0918c9594363e5f9ac58248994fb82991f9f3943', '\x0157037461a743dffde59c961735775814b1e4d8a4357b71a02639400548de5f3be8fbd6f093aea85259e9209a', NULL, 1796419622096030719, 1, 1796419621719772000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x7b244e421b33a969020358c3cd3738b4843ab722f963e1e4948302f285d8c1f1', '\x0136bf552935c741e218353d47465dd1c1cf3efdea0b57cfa344fe83ac80221aa212d747343ce35903025ba02d', '\x4989c2561d0411c08a4023b8cfda0589', NULL, 1, 1796419621738908000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x332a415fae39418330823e4a334c9ec0cbfbe7ec7ba58822d6be3978a1bd701d', '\x012bacc3d9cbd5e65b6481b2155a03f5a86be6053c980d6c5825dc94a873f4bc5559dfbaf5819656aa279e9709', '\x63b8474f2e7d2cd0b3b8c630d2a87f05', NULL, 0, 1796419629859671000);
INSERT INTO vcon.vcon VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x93d5398c38f3a8e0c0241579e8084770d0adb17b734fc72f0248bcf3c58107ff', '\x01bdd0094be1128e76ca1a5b0f5834067762022abee43ee3129b67750e94bb3840f911a573fdafcce2ab954de3', '\x69e342fc304e0f2bcee9f7d9f2e52518', NULL, 0, 1796419629889578000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xfa2e6ab465cb974ed945b9fdf4aedb563c059c34c188d3d83acc95e55901edee', '\x014aa83e7d2f6b36ed974143b79309b02363a3ed2581ac2b38a71bc07465129c53b42b121bdf376dbbeaed7584', '\xa90a661b41d38457fae28a369d82b6f6', NULL, 0, 1796419629912332000);
INSERT INTO vcon.vcon VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x6f2b882156cbc43b7915e3b19a7d02795042d0d48c565bdc6aeb8a6e6492972e', '\x01ef5f73880f343958e99ff01aeba21b0fb4b934ddf6e1a5b9e773b8effe993a62687ac2d97c7d55e920573ab2', '\x4144a31f98ceda8f5918a167f41b22bc', NULL, 0, 1796419629934417000);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x7c7daf91f132d2a7224f19c8e3a1f1fc', '\x47f21f92da9240df6b0ce90d0918c9594363e5f9ac58248994fb82991f9f3943', '\x01ee65a216c30d21dfe5eb9e08e54c3f1e6b1621b9002dd122de1b2ff8e26915fe47e53b05', '\x013589e1fcc13e9678ace490bdd423b80ffe777f8cce91a2a9ed1dc36983', '\x0137707e42b853078f8233f052960b8cb84f33bffbfe1ee6b8072480e2941d1d7ce5f76538', 1796419621719772000, 1796419622096030719, '\x31b6952db2c1b4f9', '\x013e3573855a0ed93fead4ebc07e4def1c4af121a90fd78e30787aa5431c70e586e9fcbd0c0478fd8edb62b0c898a49d7c79e2ebef34a31243fb40eedd', '\x72d37eab187dedb231c8e40aade4f18d', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x53c3457b2b5db58cccfc8c332256cc03', '\x7b244e421b33a969020358c3cd3738b4843ab722f963e1e4948302f285d8c1f1', '\x0157a6cef9ff361350147ed14c43ad723c5351be94aa95bc2513f804d63cdb0f4e11a154e8', '\x0145debc8167c60d9e810bb5a26089ebad5cd8bc0a2af829b048d81fbc6c', '\x01bd003993abdebefde86dbc8a2c0f5e50bc1754c559bf801f00ce1fdcec293f7c1d5425be', 1796419621738908000, 1796419622123658000, '\x31b6952db2c1b4f9', '\x01611c1df4593aa62c7851f4ca097fe08fdd7c8f6cd643de494759db49a7ab502292f0b4b6aae7b85f68dce92f7a0a4ed17156f3410555932b36c57e39', '\x72d37eab187dedb231c8e40aade4f18d', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xbb0b893565a48c6a71588eb63dc0d570', '\xa2b23bc168708e44e90665b6aa65bab0ae19da7a3689b9a357ba9b564631d77d', '\x01dd77691f16d781b525771a383ba0df0987283324c1c76026bc83850818ca4cfab538b3bc', '\x018613035e1d29fd37a9b4830f469ae406a86d52b488e4e383986b33438d', '\x015e2f435183f3c26f5958eda5e34d974c6fdc0a0a33aa2ab5c6cdd1c85026357977d2a13a', 1796419621768692000, NULL, '\x31b6952db2c1b4f9', '\x01bd64de6b95380865cfb4be7a653e80e923584fc6947662e1764d8def71665828beda7545e9428487b6fd822ed6b0ffdfc4e1857629a148ee5ce4510e', '\x72d37eab187dedb231c8e40aade4f18d', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xf339bffb36e0b1e4b159ff5aad028da6', '\xb255c55bcbef9dc2dea4ece096ed889da9f7f4a879b822cb6f03e228ce114553', '\x0199ac5718ac4173bc26c2e4bee4075f82600ea2ae24bdea487f025100a92d719b96a439f9', '\x013508d3d3d2940a9673c760fafaa1f91740b7c583a585144231d9b643fd', '\x01ab58b6cee4cd947a749ac8c136d25bcae81faeac26c71db4b21b969abe295197ca915505', 1796419621805106000, NULL, '\x31b6952db2c1b4f9', '\x01c46d5ed210034a1125d98414e0caba035e658b409d2158e53d311978ae067fbb0bcbc5185ba8dec5e3e580765942cefc2f560a46bb2db6f7ace8dea8', '\x72d37eab187dedb231c8e40aade4f18d', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xb26c9d4ba595e52a843efd1b7cd3e0d8', '\x013ed0d8a884f9ccaf55d1f3d10cd0ebcb7fea31b1c46a665653819e78ac6f49', '\x017aee35acd1bd4f84b1633ce85d89b81e4f7065d66f6064ef63f07630682774962f974ce6', '\x0166ccd2688052c789cb15c8dcb4252e504259dda696bda942558d722211', '\x0148e3d02d731b74768ad86ead137c0b87a6fc59ab74424ab075c1013a15b96895b03d84ca', 1796419621844827000, NULL, '\x31b6952db2c1b4f9', '\x018604ebc790d61118447c3aee375f20ffac04261de5c1bbdc96ace2043bacadc0284705ec983e90a93bab1286939ed37cd1aa11c05da7402bb4c2fd83', '\x72d37eab187dedb231c8e40aade4f18d', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xad755183f60ecbbdeb1b482295963775', '\x42ca1df8d865bd0f6c623c5a6cbcb6076ff8128fa6f5f4700f418c732521e0d0', '\x019d27c570e4a12981f2c5585b4c0e5cf1beb389de82e452fb40013a3bfc5848e538b8e7b4', '\x01fa63012c9798600c345d99d4307e91c173ca7325ca1878515b207209b1', '\x014346f473754b7bf123264c13418f24c83e32242479d0c25cd4d9aeb3f008764dd78d70d8', 1796419621351851000, 1796419621636143000, '\xd85470829eefc391', '\x010c17beeee2de265f52f06e225497ecc52fe166c21fb3d12235938710f2f123a3101999db8375174ef32992a8c97bf2bbcd68f390fccc83e038683686', '\x791713bee8244b5b5bee9c178cab3b13', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xc5acceff00a30b87b2dc6ad36d37811e', '\x8a0ff5141b1598efbd6071bdb2ca070e49f28c783af645cfa60774edff80a99a', '\x0157d21a46bc71f903da0eb3b3575afc19f4ffc9f7dba11e3059caa6ffd5b576a638c3c81d', '\x01bcd56635f96980f02dffdde69a1f8998bcf8eb616500850eeb53b2a9e3', '\x01ae08ad9fe50934255e1d1a8c89e9ff210a7a18f2fc3673d6ae55a7ce70acc229f2dbdffa', 1796419621314262000, 1796419621615615000, '\xd85470829eefc391', '\x01b7711eefe2373884070dadfe9860ffb429bf64d1f60a862b0f4ab934c44b823a67e66f72d82e3ab0f9ab8c0541db50cd1233c1ef8a21bf7adf536c11', '\x791713bee8244b5b5bee9c178cab3b13', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x4d461aa7bccc59f41131ce5c8c4424c8', '\x64f49f458ac5d285be0af3d8659ae74bc4af6070de5162ebb7b617b669267529', '\x0166a1c5a84475b7a3b4a9b5e11213363865fc8be55b176f75ad8649cdd1a00a90da017c90', '\x010e6c1ce973a365439dffa7332233d648f4199f8efc52fae8d1bc2206fb', '\x01a5fce326e550b860478ae593b903682f5256265eadc2767a5b19a349c7d87ce7f53a88b4', 1796419621371651000, 1796419621642597471, '\xd85470829eefc391', '\x018f3c1e27c7562c2c6f72a085f73c740a4fc2556f555b07f70a5566e27c18eac2188187d27462ef31e7f3ab92e70cd58b872f47234297d5bcd65f13df', '\x791713bee8244b5b5bee9c178cab3b13', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xc9d9263d2b004e4ca64c915bfb32abf5', '\xfff6137d44e4b7738432091780d383afe647e1f2d2ee8b5699cc89f535ad2c31', '\x01c2bde071776730f6e951c566a21a2047af72b505c13cd9f77a9fde76a9a28aceddfcb6ec', '\x01204bcca069974ef9df9fa5a8af7ef0479a71fc4ae14e7b973f5fc1198d', '\x015d2f8e0a0af1f63822134096269335b3074649cbbc1ac339db7b3a612724e1f349ab647b', 1796419621390986000, 1796419621648682255, '\xd85470829eefc391', '\x01ef8cef1bae9df9dbb8ffa33d2cee3c44550da6f3a51a5b322b322341fb1f6446ce84ce4914bae40c4d2dbac9c829511ef2f0183cae66ceae29f9b99a', '\x791713bee8244b5b5bee9c178cab3b13', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xd75ecafaf70fdbaf9f5586f457a16fab', '\xe8be5235f0f049eb6e05fe2fec9ef8e177c2872ed0942f2334f3f7f46811502c', '\x018aa0fd98417dab278301831c76fba13e718b6a9b35bbf07d48714a914109db6c86c214c2', '\x012d32231d9c0011e1e0b668ae9090304ba065aa9a3e76bd5417ab58828f', '\x0126df29e430a1b9118ff15f86e7077ab67df7fabd45be8c985a735a3570a03d0d72aa4807', 1796419621881977000, NULL, '\x31b6952db2c1b4f9', '\x01bde122a1d49d2b573b0f75116d8ac4798ab8ddb1c350cadd7f2aebca39c9a0d55ec2b3d4d9ec5781f0dd08b05278c54e00127ebf613fd244cb36ed15', '\x72d37eab187dedb231c8e40aade4f18d', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x4b782eece178ce14d300616e028d023d', '\x608530110d4ba12c9474ee8304f41f6663707b794da8dfdb37db646360a2ef09', '\x01bfd8dfa8ef9210247dd9a47b0c24c0d3ca760fd4ea9142555ad6f6cff79cbbab005ffc9e', '\x018d3feba45d6e022b48d16173f757d7a2de0c3b5caba930a308fc8c8a22', '\x0106323b011e4384a5f70e100b10bc5be803ec4c4a2622671765e870431aba2134ff3b8247', 1796419621918204000, NULL, '\x31b6952db2c1b4f9', '\x0143b0ec174ae6480489f36247b523b875e0dd9987f9a0de44fea5123a6b1f41074f20bad54d29ae1b97f8a348092a58e25012f3ca75839f173303248b', '\x72d37eab187dedb231c8e40aade4f18d', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xcd852d1d29d31bb275b196e40facef71', '\xdb230dbc5198269d77abdb1a6f51a3bb19e588053e389b30c8dc8eafcd61fef8', '\x01c62e64868d03496aada9bed3062c8cfa2f00134d8ac1b20c764f4ab25d4614d8752009d6', '\x01cfb84660d1bf40af3c01c275dc8c679aac152ba545257b8ee3bfaddd31', '\x01b42bb7cff50de1bfdac51a57d3cb122d058cac62facca9e6fcbd1e95812d7953b81442ec', 1796419621954085000, NULL, '\x31b6952db2c1b4f9', '\x01b8e493153bac564ad8b717c41d0f6056cbd5273b53a852e3697bfaadf78107caf4948a72da02d51a0f6bd6c3caf035c5453d2a24ac6f87c3def3585b', '\x72d37eab187dedb231c8e40aade4f18d', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xcb3f66e04bf11061f2b3023615cf4269', '\x927f73aa57bd8b1a1719f32b3a039cde328285d1c03947b84fd0b50351c10952', '\x0125bcf7bbdea3ae5ce03a6a5f3281f828eb386179605704086e4a2341cffaa720c9fdce14', '\x0188ef79a6238e0e8757f5d8a2677fe897e2a7b5d3ac0e806bb2de90d978', '\x0164928bfa8f08374f3c0136cdbfac30d189f05a82f0f4d06b0c9031754acdb6419a25913e', 1796419621990925000, NULL, '\x31b6952db2c1b4f9', '\x010e709955539f2ce5429bf2a9ee3d3f02825f79e308b4324b67a225fca50ffee2954a6d5473e6606a7c826449855fe90877b8176de950d6694adf9934', '\x72d37eab187dedb231c8e40aade4f18d', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x4989c2561d0411c08a4023b8cfda0589', '\x7b244e421b33a969020358c3cd3738b4843ab722f963e1e4948302f285d8c1f1', '\x01cf5ce72ec4e1993b645a217597ed261612270cac4463f35d9f1d18e81a8e15c73cf4582c', '\x0193c77e737244d00705f996be6f33e5868e5e90c57464caf1bc6cbcaefc', '\x017032586f8258b1e06821cc85a44d792fa421c281415930e6a543714dc538fec4112e509f', 1796419622123658000, NULL, '\x31b6952db2c1b4f9', '\x010539d210260cca5844dd5a12ce55ff74ae19229e293c97f15b570640b3a278d1fc9ee62f8942bbccebdc668f9075d21773b38a7c1d991d5c5d6c3135', '\x72d37eab187dedb231c8e40aade4f18d', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x5b753d1a0ee703967026e5c0b6fbe088', '\x3f030a971191f55a72be349418d2596c61a385d417ed07a7eaa8d436210a80b0', '\x01e1af481fdda939ad9199897c8721d221957ba8bc16e1a6aa5042d2c807bfac8995fdc8bf', '\x0154850a8d1757e882ddf68d3a0743209f3458b189778b79a899bc243e6c', '\x013e0477942258d64030a0eec3cae8fd3751e9b6ba7bc77f7806a9387b6309332692bda1fb', 1796419621435586000, 1796419621658079776, '\xd85470829eefc391', '\x01a307e9eab649d4790e16f1f622ec29b002c974f72eee6e6b2cc8add9ad9fe726a51a723a98f42118b189f5925198b20bc2dd82bafda0169b041e20a6', '\x791713bee8244b5b5bee9c178cab3b13', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x930afb0861ff0014c8b062412af6f335', '\xd459b16099a9b074b88575a951f8cc8177f1f6933b2d89d21de77c8ffa53deaa', '\x011cbd77712d3c46bb02b444afad5257d687b39a30cd6d37fc9b05503c9a526a3cdaa0f3fd', '\x01e06bbd774940c5500b683fee3456ef6df417de2207c930502ac3910903', '\x0162968c7ea6e9fb3c53a0ecf22bf3a307b65bd4198fd130eb317ae8f74fd432285a7d366f', 1796419621472548000, NULL, '\xd85470829eefc391', '\x01b9a301296ff8b7479f5449d3620d664adc2db0e504bac13cf973933e13a31e28b2e267d155a108b68c32c0b238cd792accef8a8cf1cb833f584f1413', '\x791713bee8244b5b5bee9c178cab3b13', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xa169ec5eb4aed83712c6d1928d7fa112', '\x39074aa20e093cfe71ffd19bb0534e64e4ddf4c0e7202f5d35cbc60f81d18a35', '\x014e6009dbb88b7914cc1e1c7b81e3bed0b7f3294c95253dd3769cd578ab52199887e17b7f', '\x012936445127ba1ddb62087ee49f92672b4a0449c6297e46c2bc0e85f233', '\x019babdae12f9733fba66918f6e930951cca7f25a93b3a3b6bacb805740de535c2b1ebef2e', 1796419621514607000, NULL, '\xd85470829eefc391', '\x015f898095adf26b97a1d81b3ee0fa21cce2783f0dc4eda199df28a17c817acbc94256e3efe8ff115631c64464308d15c5b758d57108411ed0b18e500f', '\x791713bee8244b5b5bee9c178cab3b13', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x2da4795b69fabac3cbcd5798df3fba8b', '\xe6b68d82f5482644b895c2c83f2844bc51b0fc215c150edfb6cac2487fbb1f5b', '\x0106c2d4d18fcad5ade1d35097859c653c549dc7b94f1d19f84df04600006503e51a2e3c0d', '\x01f2075204e62ebd6f51d3896b9628832f20b5358006227d4a1437d91b15', '\x01014ca60964e9182fc3514c4998d02c73c56df07ca417e88dfe517f6c699fac8ec0f41661', 1796419621557513000, NULL, '\xd85470829eefc391', '\x018e71f2c7da785a5e20a0d05bbe1e24933e885ef2e0ff822016df8bba1e32a176a4f650e785b10a7059dec725fec8100e4361fb6d47f9334c03483512', '\x791713bee8244b5b5bee9c178cab3b13', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x7a62f033c2b6bcfaf1207501ee432a91', '\x2b7682b93dff05a15bb2b6330ca495db14f74f324252dc1ea6487d8d85835bdf', '\x01bba2d8f31cc64de730429340b04b68802e055d7d2f4c7e2890307316a0af4d9b600102f5', '\x0168c1cb962f91050b3b1be9980b9ad3b1b5a466905df6a3e8989b3fa54d', '\x0100f67bfd9420735888f0619ebdcec66f9b3f925c4730020aad3647c504411f840403fdd0', 1796419621576648000, NULL, '\xd85470829eefc391', '\x01c73f8b771331d69114196c54d0221e77d6840c5ad4b520594d77c2450721b726247c742f6271669b0aaa1317f57677bd5d561e3f51cc5aafe1b28e56', '\x791713bee8244b5b5bee9c178cab3b13', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x6675f3600c47d843f84f321babd7c599', '\x829881bbbb49ecf98ddf08aa5275c42c8f1af1f0ce813c1738449749c3c7dda4', '\x01a4fd0d4b3cf0159c9e807045aed98198201a83e69af776b3b5d16bb308dcec904ea85de3', '\x0183433db5b29c45221c4673fbd1fec42e55e4c17d9c38c86cec003627a7', '\x019d2252291d814fda03cb0f70e004a0a01113ac9443418fe1938958b0d9a5a2409f70f921', 1796419621595913000, NULL, '\xd85470829eefc391', '\x01540ceebb3ab9672b2b0eacd1ccdc40102ce941df2275b2f785875426c430d5cc19e6b73cd276629573dfda1be60d7471fb572874a0a5f8fac3030d6c', '\x791713bee8244b5b5bee9c178cab3b13', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xc15beb2b0fd1e2976b52f3626e213833', '\x8a0ff5141b1598efbd6071bdb2ca070e49f28c783af645cfa60774edff80a99a', '\x018111a234829a7505e5313ad44eedb862686bc97adfc5ced7805d4f59619b0f5c9d11312f', '\x017e508254166ba0284531a19fe5eda03816c86e052e2b54156d40d650da', '\x010f46e403954254d4d31789117a23e3e3760b59ad07ba92c18c10ba3ba780c8a0d9f637a7', 1796419621615615000, NULL, '\xd85470829eefc391', '\x0102b7f45599b8fc64ead879710db70d6c04b85c327815024b22ff3a78b95160de22eaab792a8477b8c469fdb26aff8132dccad80743e3ca3be4789a5b', '\x791713bee8244b5b5bee9c178cab3b13', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\xee5d38425bc9a5a7af51083270a85d9b', '\x42ca1df8d865bd0f6c623c5a6cbcb6076ff8128fa6f5f4700f418c732521e0d0', '\x01a900ab9d64782c0dd44a08b2b6436047f1e09a99f523776811300f15fbe7b9c7417416b1', '\x01eb327d1d8fadf9687b65a3d84d90fd562d542a133ec4cd78628fb6ed86', '\x015f026fc46fdc5dbce3c3c6d9c825224e7daa79377410e492281f970ba9f3ac335395b7d2', 1796419621636143000, NULL, '\xd85470829eefc391', '\x0188c7f68fc2ef9d2efc3497afb7a3068de0ddfc46b31839c68beb52505950a1504842e2b9e383932b60ce128f417a2772438a37f33494a3d3c20c22ec', '\x791713bee8244b5b5bee9c178cab3b13', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x63b8474f2e7d2cd0b3b8c630d2a87f05', '\x332a415fae39418330823e4a334c9ec0cbfbe7ec7ba58822d6be3978a1bd701d', '\x01ca1cd29d5e1eb86377f66f77aee906aca79be6c15ad5cf5d365deae751c1a800a94628ff', '\x01df3d2e04227fb265c6fdf5114757c20c64de75ac45d121a49506e175a9', '\x01ac5c6051b074a234b02fcab231a52ae1d26dd88cb327732ea4b1e7b4e8e12f2b99b16825', 1796419629859671000, NULL, '\xd85470829eefc391', '\x011a2bba2381e5ce15f66d93df73a5bdce2c5a9197cc892fb7923a6e171bd64346c4de16fd0d0887c4b43d99a96a46c71ae6fb025c026c2f83ebcb3ad3', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x9e2e9d98cfe5224fc4c2001c9ca55dbd', '\x69e342fc304e0f2bcee9f7d9f2e52518', '\x93d5398c38f3a8e0c0241579e8084770d0adb17b734fc72f0248bcf3c58107ff', '\x01c4ffa437af6a9b9659323cbd78b69c2a39b6d2a008cac4526f74e806c76174931fd91744', '\x01096f6a66b26d0860d1586217c9d2e7d85b9078420eab5b858bc60ac9b7', '\x018947c49452f87d3bf6e8934acc0452e3e37475b5157c9042997011d52c52e17de20d7dc4', 1796419629889578000, NULL, '\xd85470829eefc391', '\x018af1cb27edfdb018edc31f40302fc02886a0d33f1d6c20758e41ccc0e645d2c070fdffbddd7e58f5e6370553380ca72853ec01f1c8c34aef393cf0d5', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\xa90a661b41d38457fae28a369d82b6f6', '\xfa2e6ab465cb974ed945b9fdf4aedb563c059c34c188d3d83acc95e55901edee', '\x01be1035fe69b6152f816a63bb1e2ed6f686a568c98f64b412e18e89c1a73a520bfb814559', '\x01657df8e45fdf9e48e30f738ed0240a6f9838d0f3995d4ca6db4361702c', '\x011563fa1fb02df16c24dd9fb52775b784d352b89febe3c2bbc28f0afdfc60e84765fbe82d', 1796419629912332000, NULL, '\x31b6952db2c1b4f9', '\x01220338c717de80b8e2bdb83da3cd4dcbdf389d39386a88266d6aa41bf57cd5ad03e17b77b8c1beae9ae1b20d79938f79bdcf2d3f05a3182ce920cdd5', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xf0c06e92b2ccd393e205aff6773d0b8d', '\x4144a31f98ceda8f5918a167f41b22bc', '\x6f2b882156cbc43b7915e3b19a7d02795042d0d48c565bdc6aeb8a6e6492972e', '\x01cc77b9939f9bf09cecf2accd22b5a9ca6e0e38fa5d2151eccdde6e3d0e508358cef0dedc', '\x018ff549f28e0c65a88be50683f72bfd3d4bfbde7606a024b979b7a6bc2f', '\x01a2a243540518490c24db34a957c50f08ba6e089a399abca5cb5936435be52d8e66c13de1', 1796419629934417000, NULL, '\x31b6952db2c1b4f9', '\x0160105ea6b07dc5ca3a2cfa0e70c38a733d6bedc81d6f6f8c67b2cd4c589bfcba2bbf2b38727ca0d35e9d1932e6477e46fe6f0f2a088bb10bc7797efb', NULL, NULL, NULL, 56);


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


