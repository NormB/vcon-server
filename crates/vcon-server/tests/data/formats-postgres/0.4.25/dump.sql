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
    purpose text,
    signer_kid text,
    signer_alg text,
    signer_check text,
    CONSTRAINT admin_audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT admin_audit_place CHECK (((n >= 0) AND (closes >= 0))),
    CONSTRAINT admin_audit_signer_check CHECK (((signer_check IS NULL) OR ((signer_check = ANY (ARRAY['verified'::text, 'unverified'::text])) AND (signer_kid IS NOT NULL)))),
    CONSTRAINT admin_audit_signer_whole CHECK (((signer_kid IS NULL) = (signer_alg IS NULL))),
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
    purpose text,
    signer_kid text,
    signer_alg text,
    signer_check text,
    CONSTRAINT audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT audit_place CHECK (((n >= 0) AND (closes >= 0))),
    CONSTRAINT audit_signer_check CHECK (((signer_check IS NULL) OR ((signer_check = ANY (ARRAY['verified'::text, 'unverified'::text])) AND (signer_kid IS NOT NULL)))),
    CONSTRAINT audit_signer_whole CHECK (((signer_kid IS NULL) = (signer_alg IS NULL))),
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
    stored_at bigint DEFAULT 0 NOT NULL,
    consent_sealed bytea,
    renewed_at bigint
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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-13T01:02:20.5732Z', 'cli', 'tenant_create', '\x22da729c6bb49578b115eaf7355231bc14fc7c5fd54838e8472c66981f33c458', '\x01f93de1e71be6b13b22b205d5383ff3bf6cf47e06d7bbc3a29bf9940f0dac7b95060237cf7dbd648caeb662050fa501edc3d95b2c43a7acf529f183eb', NULL, 201, 1, false, '\x6b929d29d0934b04', 0, '\x9a117b04d275085996a59da995248d0d8972ca6cc4bbe56d7c625e3198075a28', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-13T01:02:25.646822Z', 'cli', 'key_create', '\xecbd72dfbdd60c7dc9643da3e27ebd36f798693cdbe6f928814d45e00748e358', '\x019131cf9e2115a9d4748369adf35f02a2ad9128a2bb0d0f0d776e9c73af7d11ed270e8009ef7a07a25acb53dd', NULL, 201, 1, false, '\x6b929d29d0934b04', 1, '\x9cc40f122008edb828baab08ce3a7848d305c35804507cf6fa2b70b4b7775179', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-13T01:02:30.576697Z', 'cli', 'key_create', '\x7bc1dda703cdf82e1eff07f5f92828bb20a1e45f25423d1308af87ade72436de', '\x01743a844346c55a0580772d4c274c8d6a7aad2c2dfaa97e383ae62757b53f597c8ea836ea747870f9c8ad92d7', NULL, 201, 1, false, '\x6b929d29d0934b04', 2, '\x96c49eaedda43bd3681478883b55a6a98605522ced0c921c82fb646ef896359f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-13T01:02:36.60185Z', 'cli', 'tenant_create', '\xe8ccee759e14d4e9d4e68a288a1bf06409a6904bca1a6a65ccb1bac6f8ba122e', '\x01c2c733e12d4152d2841fb30127f56f4e24f237a74858cc1e9d57471b9306adf825b6db3586f13ba4b656cb3a63207df6bc5eceb8646e514a3fafbd2d', NULL, 201, 1, false, '\x6b929d29d0934b04', 3, '\xca1a0aeca7025a4690a4d5ccc92ba6640f5a31117d58e1d09090b70dc1f258ae', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-13T01:02:41.000371Z', 'cli', 'key_create', '\xad39c2d3eefe2c1eb7080fe4c13b824a749f3500115462a84a3120b57b29fc82', '\x010dc30cfce759cf3430d47eb67128e0c125020c34351555ac96fcdb5cfc9f7191e021a2525b9899695591b0f6', NULL, 201, 1, false, '\x6b929d29d0934b04', 4, '\xb007a444170b48dabf211e50b4ac2337fb5e404e83e5bac28856cbd3c146afb8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-13T01:02:46.025562Z', 'cli', 'key_create', '\x11a335c4821fbd319258082f0ae077cf3615b53d2bb44849d1446caebeb2c8af', '\x014c931b816251f6e8465b5a37be7e3c778d843871fd45ce6f9d2b5376d7e20ebb3e4161a460706708459864e3', NULL, 201, 1, false, '\x6b929d29d0934b04', 5, '\xd7b3131cac2e6e4950ba7a2bb6a4b76e0fabceec3879b559cde717efa522c654', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-13T01:02:50.397808Z', 'cli', 'key_create', '\x20ff8deccbe41ef291c74f8346bfc4da5ecffbc8b255504565712eaa8a193e47', '\x0190676ea2feb12a86982b2745aed888e3947ab4f3710772c6ce4068104fca9bf0ed59ed9dd9eba07d471a09f1', NULL, 201, 1, false, '\x6b929d29d0934b04', 6, '\x6815e01ed28ab41548ae87ae0c327834165c3c86892e91014aab9775a728d74a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-13T01:02:55.034889Z', 'cli', 'user_add', '\x4cfa872c572cbee3ad0cd5aae8b2b4fb6bc5317a4f8dc99da8de3e9ac655b264', '\x012ac78bfd82d0881d0c2485c51f68b6b6ae7bd41d437f8107078f7a4582c7959ca8e57c0ddc534123d3f31ef69eae6f09822ebed4357bb477d0ea1f2a', NULL, 201, 1, false, '\x6b929d29d0934b04', 7, '\x6115cacd916ec4ab92382fa9eaf1a5b115fe7a86e73b0c9f95f26d42e030e198', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-13T01:02:57.239776Z', 'cli', 'user_add', '\xfbc5c04cb15842a1a155428c319ccbe4716625ef6d671519a5351bf8f6cdb677', '\x01d9cbad6d5c3a6838df6a8e01c38acf0581d4672c169d1d3fcb316581ee71cd0cc2c4f6494fb84754e619b983199f8f7e4836588b54c54ca5fe09cca6', NULL, 201, 1, false, '\x6b929d29d0934b04', 8, '\x8bef3a24b6aa14126a16526fd7cc29436b52dd9ed6931a7e1a2cff6c2915ecab', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-13T01:02:59.488162Z', 'cli', 'membership_grant', '\xcadacd08b735ebc6aaaa484911429d652c92976b573ec94863706075698e3ce5', '\x018b70ad6a3b7ddab345edc87b9c1a20045509e4048be5769386fd2ebfbe1503fdaf7d313e62b06b0258458c29c12944035c2ac66742aede4b353c35904c63f0d4b841a9a92b6ee97336953971de408ea47d2319ac44fe4ff9818dc6281eda79adc23898cc', NULL, 200, 1, false, '\x6b929d29d0934b04', 9, '\x3f26b520f7892647e3a7203ba77bdb11a6601675d244277d862e5da366dfc305', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-13T01:03:01.278347Z', 'cli', 'membership_grant', '\x4f0afc6a2f504407526834f7e7e7e9cb19754c1cd5bd004c83df65217075ac90', '\x0164b3999a71765f10f3bc625fc063c0e7fe46e50c3d0141542a7e06f07e1036aa9cf6192705dbbb5144177bedd7bd8daa6ceb04b1e5810044f1407dbd03de0e46e242224d426f309b9948c5e99dbee1e589d4c5a8504ae3d5d1c844286cdcfa3db7d7c8a8d6', NULL, 200, 1, false, '\x6b929d29d0934b04', 10, '\x6f08c785da4b8b04bfce0ebb19a0e62ead6462b4623a56103a61f553fc6cb10d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-13T01:03:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x6b929d29d0934b04', 11, '\x06471eef51b8a604199d99514cdb0ae1cc2b29b4c487d06c1de9e924d7ba190f', NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x6b929d29d0934b04', 1, '\x0134fba76f129559a790fc32b07cd1faeda4b59fc4b6f8fc666270ed436cccc4883a510271fc6602f1d9bc2f167846b2fbb808de99e9154f9f1fe4dc5b');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x41889650c6560b83', '\x361f22f2249eed24380282b186197e02', '\xbca01244704835c1d5562da095f8e10091607e89e69b1101883b87f401521bfc', '\x015a72eafed52f085a374ffd1a2e921d4fc0bc5d0d0f7509b7ebacc1a26a10554f', '\x01a375373b04dec4f065966e26f9a6536b87e8d717b0d9ff3041d0233db1bf876151f2e5b53f6bd536475e4c', 1797123750576697000, NULL, 1804899750000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x21bffb758517fa7c', '\xadd9940968dd4cd4e3aa59372398f4a7', '\xd14ef537cce3404adee411e67593694ab70e5502940bbae329988f5c92491659', '\x0195acf956686380a53d624a6c83c4e25c85a79b05fd597f65488a3dec667f2eb5', '\x014b8704c8d420e2e6b4b50ab7781900bc41978e125fc8b3a320d95fe8c3a4f5e237f0347e884097704ea24a', 1797123766025562000, NULL, 1804899766000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x5e3112c5b093102d', NULL, '\xc4eee0567ce5dfc4db757e4e15980c618e467af31da1a432abb228802d1c316b', '\x0199f9bd5442495ad12a8144403a103ba07606f7699b89c25b7d95743d5cea7933af', '\x012328fbf51502266d38d2063abce5ec4a2058a792bbdb3edace1fbca86761da', 1797123770397808000, NULL, 1804899770000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xdb61831fd723c348', '\x361f22f2249eed24380282b186197e02', '\x999a011d55d5fa999869772755260dc074269d437d64049ac276be3af49fd52b', '\x012497df625c4818210c5203c77259da9b31122f77168165adf6e8e68db584c4eee198478bd5fae04033b6852332c45df01db23befc451303641', '\x015c54e79b91a648767273a730b052b8e53bdd88210fcaf2275de1558b3593e2864c909d80c0193eddda861eb301', 1797123745646822000, NULL, 1804899745000000000, 1797123780000000000);
INSERT INTO vcon.api_key VALUES ('\x430ba45fe2b0ddbb', '\xadd9940968dd4cd4e3aa59372398f4a7', '\xbdbceefc6d2e1e694b8c59481b3a12d26878a394d516cb4db60f027cc2610655', '\x018615310d24a1355e89efc062287f49cd054b21eb326aad5bed939acfe0abeeb6b867686d4c92009c70d3928ef1010112d9db4f7044615aa98f', '\x012835da001979bf5d2f968731bb7a2dee441e0f0420025857a0f18e8af711f69b9576d90bdaab5ccf5eb4d63a52', 1797123761000371000, NULL, 1804899761000000000, 1797123780000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 2, '2026-12-13T01:02:25.673082Z', 'cli', 'key_create', '\x43f12f88ae387eb19fcb9b6cc6ee6b4ec6d8b7d8563edbd29b5da2a32be12236', '\x01907734f011f88e465c0472f0177ba128b616d9dc7382bbc6018ebaed6ffb789b2c8c9fc73e082c1c9466853c', NULL, 201, 1, false, '\x4cfd6d0c85834875', 0, '\xec4b7a609438b2d32f1a4c763b23a66f51e9ef574db503bb1729385584b4d509', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 4, '2026-12-13T01:02:30.690353Z', 'cli', 'key_create', '\xaf229aa7413f12abe4b39d645137e145b35bad1c200dcd6a739b1fdfbb8b03b6', '\x012c9129114ec63ab65f018447d668126e13d2661446847ee66a5452ea3be855351dbb134df5a61fe9147408c1', NULL, 201, 1, false, '\x4cfd6d0c85834875', 1, '\xd693d0ebfc57409fb3d3a32a2680225966a5651ed2570589676e4fccd892d811', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 6, '2026-12-13T01:02:41.051744Z', 'cli', 'key_create', '\x417b3327741219d5e8961fb7974941e3978f5563f35ff4a1b9f461ad6383934e', '\x015a4f6aa5bb254e9cb4e435f3855e55de46857a689a66351f045871620093aab8671d01bfd303f4e779175652', NULL, 201, 1, false, '\x3d3056fe8432ecc4', 0, '\x219e4e0681d439cc0a88bbbaf3ff8793f290a05bebbf1c4d3b6a14e204323de6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 8, '2026-12-13T01:02:46.083466Z', 'cli', 'key_create', '\xa5297761c1ee3b79055b9bbd773018e7b632464f8faaa20566fdd66d36e52116', '\x01d9dfd74fa98e726f15fe92327e3fd3106e45d84d1eaf9aa883778ef859ef4502837b806c3426e9a20a777868', NULL, 201, 1, false, '\x3d3056fe8432ecc4', 1, '\x54c3f26ffc9f064f88ec7eebfb6954d70b574ced8d3d0b71bec8b8df35eb0e92', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 10, '2026-12-13T01:02:59.501204Z', 'cli', 'membership_grant', '\x8ebfabe53af90c9cb617a5fe33251ab9b613593e7250de7672ec326999e817f0', '\x01fbf35d21ba2e3b65e9f7d29cb01dd7733a9a71dca3c9415c1fb1c65a8a152bea658bb6ed2f356d0cc72c3d4a2290018d3313a27ab03f335264b06e68105ed1282f0c612dd1991fa2df0d5e2db67fe23a64cd965d1aeefd61141fa9cea612c719dfd21f96', NULL, 200, 1, false, '\x4cfd6d0c85834875', 2, '\x483e2a75bafd32efee2bca3bb194849979a9cbcd9e4475c6ba6828368c30313e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 12, '2026-12-13T01:03:01.294302Z', 'cli', 'membership_grant', '\x7a60247147331938333f1129f222c89d1510cb5c7955875dcfae1a73712662a4', '\x01ff08ef1988400b5d02b6a44527d3c7d06b466e0f8ace196d79dedeb9fa3d43bb1504c52d757163bb3f5c108118e29216a1f8bf589e29c1c9faa6196c09bf21f2ab8a81219dbc68b8e9a15d9eb7c959417ae7ce91e66cf686cd5bcabccf9943fcb151359522', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 2, '\x8da99d5f9db7cff734de6f10de81708bf48e3ed2bbc803cb078e7ebaf6c5eeda', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 14, '2026-12-13T01:03:03.838046Z', 'db61831fd723c348', 'create', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x01ab3cbb3933a0b91d3c35994f97dcdf135bad969516730683cea620f30b198da4a0a65fa49c39c52fb4b4cfb0ba28620cdafbe7e1f09913b37906f8f56f02f1b9', 'e84e8f4a2e288e7b96ea41588121cd5e', 201, 1, false, '\x4cfd6d0c85834875', 3, '\x3cb09d9ec873051e12b90c086e920babd11053585493ed921efdf592f21a240d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 16, '2026-12-13T01:03:03.879042Z', 'db61831fd723c348', 'create', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x013339ec3ba19f4f108737c3b28fb528c6b3a633f7a9d9843a806358a834dc274b081cead3179a372e982df4dfb37369e321353ddbea79c206fac606894d274574', '67bf8c0901c17e03f2a70b7c2e39e127', 201, 1, false, '\x4cfd6d0c85834875', 4, '\x1e38204058413a2ae373de0ff212dcec5cbe3db322c97f967e862e75d7dc57f6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 18, '2026-12-13T01:03:03.91158Z', 'db61831fd723c348', 'create', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x018edb96504ec33604f2f0fb214bb7c0d29edfa0359b50de344ef246c61912dc17832b8d020833ad8b12ce6f6c6e0b94db32ef67181a79f9de474e5107160cf195', '2b8653059bff319d331df0497c141f4b', 201, 1, false, '\x4cfd6d0c85834875', 5, '\xd97e95a3d57a894f5161fe9d6242357148a73e84345a120ce021fb0cd52b5ab2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 20, '2026-12-13T01:03:03.943899Z', 'db61831fd723c348', 'create', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x014c50114d1218468fcba3a1d47e4543b4ca1ae95cc35320e567ee228127dfa19149759a24d1953542e0ff0caa0734fcb44e3da57ba94e706abef3074e32c7b482', 'c420784976cf056a608d045e490719e3', 201, 1, false, '\x4cfd6d0c85834875', 6, '\x97fdf0d3af87e40bb9f413f6564b7be2cc1fe17ee5de1dea60fc53c09fe38e7f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 22, '2026-12-13T01:03:03.988849Z', 'db61831fd723c348', 'create', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x01428f86cc789fc7927279c8580cf13903ab1c3a3376a0f00975da89a9c5207632e0aff4edbee9e6ac2def613ca3c699c2e0d45820e6cb90b3f0b391fdce1f3f19', '06830675bc0f9c663b118cd8b598a6d3', 201, 1, false, '\x4cfd6d0c85834875', 7, '\x74479cfa26dbb0919fe7b04399060021b6ec3c8a230984748052c8826b3b3417', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 24, '2026-12-13T01:03:04.027691Z', 'db61831fd723c348', 'create', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x0119d76db5a7b6949c2810b626a4b104a7d7a0427d21ce9d38dde19006c9698275dee74084f381afb18287cffb2225ffd49b6497e48cdb612f8c70922592aab2fa', '4c412d6cb16b6af9b719e79c28288caa', 201, 1, false, '\x4cfd6d0c85834875', 8, '\xafa60bb25d285c889b9781b565d99bbc501fbba276dd65121918eeefbc170213', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 26, '2026-12-13T01:03:04.066748Z', 'db61831fd723c348', 'create', '\x5966f2549f73dd75234e757d841745a466713f6c39666e4a6ba0f0cd43f5f290', '\x01803f199d3b0a3033b1cc7cc26ff8395b33fc1883575c2ad0eb7cca823db0ef3b5843fe5eacfb863ee5c3ba7c0f227110a337f7305eaf439b021576362d9bf87e', '2c866a037750e52ab63c9c833cbac5a6', 201, 1, false, '\x4cfd6d0c85834875', 9, '\x07957592ec27a68289c804c45840ec14aca568aa26cf0a0669e3d4e75e01a003', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 28, '2026-12-13T01:03:04.10019Z', 'db61831fd723c348', 'create', '\xfe53cbcd2900be498268e05a05c277227b1eff06eaa8041d6b2e352f7d4575d7', '\x011a1e17af6290a89eb6dadf2b9e350a1c554e6facf4b17b374ba40afbe992f0ac5c6759060a691b6e2db11b96f90c55cec9187c81d9c0706a38ea172e0b73e02a', 'becbb4248b6adbf286d7b38c0260e5af', 201, 1, false, '\x4cfd6d0c85834875', 10, '\x98cd8a546a42cdf670418bf7404c9fa699915331345f40df3fed36819062f834', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 30, '2026-12-13T01:03:04.139785Z', 'db61831fd723c348', 'create', '\x5b139c5d561c6683e48b6fb57156e8be2060b862dbbc8aceebee9ae8cf560ee9', '\x0118d84a753219021d26f8f0dae6ee8653f4df1dedead502d58a41cb8131d9c0938b267e8fb624b8068c11f79abb5cad31b3f3972bf07fba214f9dc8126dc3dc95', '6abd1acd3c9c1e9168ac0a24f05857c0', 201, 1, false, '\x4cfd6d0c85834875', 11, '\x090da6674189a2886e9fa8d7c58cfe0b42a1697c6d3653ac643d4dc6f3249484', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 32, '2026-12-13T01:03:04.193793Z', 'db61831fd723c348', 'create', '\xde05f37bc67dc18efcfbf97d826802c7c9b6e82b0ba114d714cd8602fc507af8', '\x0113f54b201663c01d43adc03bb665e4e3999b43ff4bc109841976dba0e9d65c2f87291a66e46514e358f42e2534bf7daab0f2be183e657c9b85dc0cc2a1e946d7', '1296ed52ccccbd9eef980fbcef71fdce', 201, 1, false, '\x4cfd6d0c85834875', 12, '\xf01e392d140ebbd15c5b26c83a9dbcb28ca715b907ea44a751f11e36af650cb9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 34, '2026-12-13T01:03:04.2244Z', 'db61831fd723c348', 'replace', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x01cdaf6deb5a056eb43a31bf2018b3c58e71bf0a0cb6d8ac446a57acc173ec07e72b41086fefef770a292ef24997de00160c7f62be29721978bf8865de2a28e28e', '1b56faf14647cda5b9a84f60f343a1f4', 200, 1, false, '\x4cfd6d0c85834875', 13, '\x4592186a8e0341ec0145d37ecb95e450c9166d867f1f224d19a334dc85543ce0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 36, '2026-12-13T01:03:04.25673Z', 'db61831fd723c348', 'replace', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01d171b7443161e2b20aa83f0d644889f094dd64fb93a2116f8e4202a584feb94af00aead18cad68a7030998b94843120baf62dcd1f60402ca1648546d6590b947', '1447dcb423d6b31488b1c15bef096ffb', 200, 1, false, '\x4cfd6d0c85834875', 14, '\x5867621726fb0bfb0f19b9740a294dee86050cbd46f95a062b1cca64a3831a25', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 38, '2026-12-13T01:03:04.269726Z', 'db61831fd723c348', 'delete', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x018468ebe3ec32f22c7d4e709cc9a91025c79650675a2bd43009cbddae5b144f9f51dd84f0a50c6f90ae3449f9e6568b88f1391d5c65b71fc2e9bced34a488d799', NULL, 204, 1, false, '\x4cfd6d0c85834875', 15, '\xe5a5b846c32ef6bf58c4429ccf300459ed3f7e1fa43ae62a8854d02d977d27cf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 40, '2026-12-13T01:03:04.287963Z', 'db61831fd723c348', 'delete', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x0160fe8608d202d2bc7410cc1568ec9b1c3e47b0670085b5947ad5d47acd48398fa63fde889ba2db9261a6e13bde46535f54810cff50b7dd662cfa4010b90e8712', NULL, 204, 1, false, '\x4cfd6d0c85834875', 16, '\x3812ae37851c4f36e6ad3338110844974470710bf908afacdbe6de08cc62adbc', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 42, '2026-12-13T01:03:04.300952Z', 'db61831fd723c348', 'hold', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x0142b119e042396f89093a4f364ec9fb319e46375724e137e0127aa6fbb6b2b65006dbdc20b370c87ec656d7d00e6cf8436661e92093787b752ab18f6b4e36e2b8', NULL, 204, 1, false, '\x4cfd6d0c85834875', 17, '\xb627bf84f40228abf8ae7ab3b1057437f79a0d68c9d4ab5d6f53d5560f8b6aef', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 44, '2026-12-13T01:03:04.310809Z', 'db61831fd723c348', 'delete', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x016091471f51bb1626443fff7cdfe0ff1b47b8f457b41a6f04f5635994b417c59bac40d2780c3871ca8e25a54e12a90437f92e716e5b98d549956f261264855200', NULL, 204, 1, false, '\x4cfd6d0c85834875', 18, '\x7369491101a4e4a87f230ae0d8cd64e7243165fb3697a6e012fad63275af794c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 46, '2026-12-13T01:03:04.325816Z', 'db61831fd723c348', 'hold', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x01adbee840e29fee033799666937d43d8ce00526a3bda97f0343cc4bc08caf056389a56500d04fd299763c4c097d00baf4f14d02084defb37f9c847917170cf4e5', NULL, 204, 1, false, '\x4cfd6d0c85834875', 19, '\x81218c1dec53b26395e8cb1f17cd08387bda01b508f63d78998de5e664a334dc', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 48, '2026-12-13T01:03:04.356964Z', '430ba45fe2b0ddbb', 'create', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x0141938820f57a8cfe68916826583d4938ef7d9f6ed61d0157a3e836998532c2fe3e79d17eea4ebb3ec4550606bb9d09bf51b77ff01660e00c4af4698c92bec97d', '71d773624edac32fc7fc74e8d095fb63', 201, 1, false, '\x3d3056fe8432ecc4', 3, '\x97034fe1430c5e355c3b5e9893aa1498f07d1d1ac25e14a6844a4274209e5a56', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 50, '2026-12-13T01:03:04.388538Z', '430ba45fe2b0ddbb', 'create', '\x5fe7132d6cac486bad26623c8dee2e3b20d5ec6d4e5d89ee731f4fef983023d6', '\x01d07b2b177a59cfd91f6d4d3aadac1feb7de1dad837e3d46c91626cabe042a80d32bdec3ab4570120f68b1edb24fcb3ab25492d854f739384ac419d97a21703a1', '0a5b2cae84eb830b169a5c24e679b0a8', 201, 1, false, '\x3d3056fe8432ecc4', 4, '\x30bf1589467be73e5cb3c4cd3ad729114ecb9c910e844d943559fa35c2f196f1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 52, '2026-12-13T01:03:04.418661Z', '430ba45fe2b0ddbb', 'create', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x01e6f4b0ed974e500c4282da338300dbd0a66a78d0a00a289ac2b5a68f2fd2b21b2c28ef5d8fe00ace393250db9c96bc68c0f1e468cdb13e7c96a6b1c20ab19732', 'ba211ba7f15ee5ba7cf206b91d3ecfe3', 201, 1, false, '\x3d3056fe8432ecc4', 5, '\xbdf98731f854fe5c762cf54cee336539a805b4e4b6dcb9c43009bd060dbc9f2e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 54, '2026-12-13T01:03:04.451103Z', '430ba45fe2b0ddbb', 'create', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x01c0d6544da2c79a4c9b3e1e406ae6300cfe01c7d4d6a218da21bf42093fe355ddc4b2ba8e5ed8d3fb858c19cf962fc6a7386f02098bbe8f7248ad1e431b85fff1', '081acaa24b6ce1feb699435ae7c279be', 201, 1, false, '\x3d3056fe8432ecc4', 6, '\x779ee14de06edf82049da53f862d8d51affa44cf578b64fd3055fba770e793f9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 56, '2026-12-13T01:03:04.473315Z', '430ba45fe2b0ddbb', 'create', '\x3d8099d6d59878aaec9c5f2cd0bb78c76438d1111c94311899f5b59f998ca4d5', '\x01e897cd547309313746ff41d694d43efbb193dddfdd7263186b44dae11632f78d3e398efe69591a5c63340736cb29456faa4d517e7bfe7feb2fc861d8166a2b27', 'b062f69e990751a1341f6e363fe938e9', 201, 1, false, '\x3d3056fe8432ecc4', 7, '\x9976c47247e75626b14fcf0f516bc6c5bb78a0c709d27cf6763bf74778d2e93b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 58, '2026-12-13T01:03:04.490452Z', '430ba45fe2b0ddbb', 'create', '\xc5da1ba6030c6965edc73174a20d3f8bd019b8b8ab902add538cca73d15284e9', '\x01df1e0b14ba33a62fca96cac6ea72f1c15147b5f06622619e611d624c3371b02e45d9f88b6ca11789b2f38c6a44fbc80eb468589d95f6b777c86349ce5fe6f8b0', '5046406ef4e1f140bd45547290d75e7e', 201, 1, false, '\x3d3056fe8432ecc4', 8, '\x408cfd777ddc096fb4ae0b3060125cff7689d08778d2d89a6639eeeb900b77ad', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 60, '2026-12-13T01:03:04.516327Z', '430ba45fe2b0ddbb', 'create', '\x355cda113170cf09caf3e18d0725a50dc3029a6a5df15ed496c93fa7f05c1f6f', '\x01fac31e17e0e5ecb38c767d487a7d262513fcb95c2f0b4305fc35a68a4f89cccd8c7b1bf4061eea907cd5e2fbab51852b170086daf858e692e70239e3bfbbaa6b', '2b12de93f68b4b9d7c3a1fcb3bf8077d', 201, 1, false, '\x3d3056fe8432ecc4', 9, '\x7bc0dd5298eef4f0a0ced98e27df6eb86620a35423689de2ecc6b7f27615f68f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 62, '2026-12-13T01:03:04.54167Z', '430ba45fe2b0ddbb', 'create', '\xbfab93a46c209dbc2e04e7a24249e0f1a3a53d757f00560cdf62828711df7950', '\x014caa35de864cef22c6f2a3c88597e4ded680c4e3867f92ff6fd9eabb4c516b1987697cfa57ddf38acdfab1cefedeea7bd39e7156747e8ba9f84b9d5820054b18', 'c27a41e2ca4c7648325e8e18c156b56c', 201, 1, false, '\x3d3056fe8432ecc4', 10, '\x972feab9903ec106f2ef906bf1beca0eebee6d670331cab0954a44ab0b0a584c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 64, '2026-12-13T01:03:04.591638Z', '430ba45fe2b0ddbb', 'create', '\x12972be84d927b97f03e1918ba0ffdaa5815cd53308c70d69b5b25ce5820bc96', '\x01457f787d9f051188b1d17361cd796bd8c06033ae316b9e2bf7daf78f573071fc84b876662300579f1010bc6e116a244097ddf7e812664cf11f42a6ecb7c4413e', 'b78db19375df7e4c22e2754b1f8c8bd9', 201, 1, false, '\x3d3056fe8432ecc4', 11, '\x0b5f059f2293b6769326b04dd785b334af37713343f43d23c187aa54a0937e4d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 66, '2026-12-13T01:03:04.633009Z', '430ba45fe2b0ddbb', 'create', '\x41adff48e811ebd8a1e136d3431be575673e6f82a2ed47147deff918c2f46f91', '\x01f372229b4d1054c3b1f93049df4481077e579815f690a9b6f0779dd0a56d4cedd817cf45e79ae5dc0f7ed7778149323eeb6fc9f3ffae4e3f1e6af8a2498816c6', '08d839911561a5383641273188ab5c82', 201, 1, false, '\x3d3056fe8432ecc4', 12, '\xdb6b6791b0383e51fa476205f0b8950f7a73628115134c69114358e913e46778', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 68, '2026-12-13T01:03:04.653314Z', '430ba45fe2b0ddbb', 'replace', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x018b778cb74b72ba35b197705700e62262d6302c007bce0c20e35281c77982b926841e09a6e6b06dc1ba282359fe15a066441f9ebc68dc5287f25b031b4708e0d4', 'f25ba6773fc75a581f6ac6c9347d85d1', 200, 1, false, '\x3d3056fe8432ecc4', 13, '\xe51a592cb103d628668032bf0d238af5e8c0b0fe5a2430c4ae8525140bacad46', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 70, '2026-12-13T01:03:04.667986Z', '430ba45fe2b0ddbb', 'delete', '\x5fe7132d6cac486bad26623c8dee2e3b20d5ec6d4e5d89ee731f4fef983023d6', '\x01a21c7fc3dc75fa32efae564aeda2c25a409175779365f4e9b037e3750fffb049042513cf6d1465c0be0f747dd312bac4e3846ef589a686bd0100cac954821f85', NULL, 204, 1, false, '\x3d3056fe8432ecc4', 14, '\xa4a6b22889f9cbb59e72583e5faa6fca41a6eebecafaf32d89c70bdc077b39df', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 72, '2026-12-13T01:03:04.674041Z', '430ba45fe2b0ddbb', 'purge', '\x5fe7132d6cac486bad26623c8dee2e3b20d5ec6d4e5d89ee731f4fef983023d6', '\x0111103f69a66be72f2dfddee9eb82a613aef738051997a6bbf8dfc20e681a46b2d6bfdb6b2ec424305676fa17586231fd0e0c8abb4ea7d99f5a5654fa5f91421f', '0a5b2cae84eb830b169a5c24e679b0a8', 200, 1, false, '\x3d3056fe8432ecc4', 15, '\x7284f4e0e2e531c932290b77295ecbf5ff8cbc3ea8595af397685d7a08224ba4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 74, '2026-12-13T01:03:04.755233Z', '430ba45fe2b0ddbb', 'hold', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x01e42f9302297f6208beaaea1bc5d2874e6dfe48057319dbf257fb407e634bd376e7ddc283a4fa8cabd4eb3c8178c0a4a027b2b7342c4c33ef8fc2ec3797a42e47', NULL, 204, 1, false, '\x3d3056fe8432ecc4', 16, '\x8b86325efd8791d12e04f4be3c0a913df5e82b51f9b8f029f5bd816c55ac848e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 76, '2026-12-13T01:03:04.770488Z', '430ba45fe2b0ddbb', 'delete', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x019a8b2b4f4a6f5007c68f3066f09bdb74695d79fc29d50fab219f394d044bda0d6232cf2d6d9ab853163968d19bc99197fcddcab0e3710198eb3b11646471588c', NULL, 204, 1, false, '\x3d3056fe8432ecc4', 17, '\xee4ad45fad7aa2056c85143e88f422ae5b3fbf75fa945db92279616fa1222403', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 78, '2026-12-13T01:03:04.784612Z', '430ba45fe2b0ddbb', 'hold', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x018aa9a4305065d39402d0faf7f5234a2ba919520ffac998e21ca37a73d98342f7a0279cd598cec5ff6bc3223010ba0bbb80ff565d66244502ec4ae5c4d4e408bb', NULL, 204, 1, false, '\x3d3056fe8432ecc4', 18, '\x510b3c9e489bf4813ee06eecc59e8c898f9aeeeab1d38c9d8c05bbb49d2cee5e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 80, '2026-12-13T01:03:04.812846Z', '430ba45fe2b0ddbb', 'replace', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x01c5def36a06405b5298cecb89e44abbd98b86154744eea01f42764325d167565aea38099d167aa373fa22fde0984669e8be6fee2f1e2b15ceb2284048238bbe01', 'c23f2a083d59c232c08c3448d61b69f9', 200, 1, false, '\x3d3056fe8432ecc4', 19, '\xc1d0fd2159adc8a7043e3d4b2dd6bacb7619b3dc4e7c4a7d4bbaf45491b554e8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 82, '2026-12-13T01:03:07.583432Z', 'sweep', 'purge', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x01a215bcb88d46bd477c6989c034c69cf2ffb0b5cab02a836e9ca10b8f09ff9dfba676e8ad043c851375ee59be64123c47a0e05efaec2de603ba255d0261680e09', '71d773624edac32fc7fc74e8d095fb63', 200, 1, false, '\x3d3056fe8432ecc4', 20, '\x22d988110e980d77ab78e191f40404ce2a1ae2050363e2a20b88d7f82120ab07', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 84, '2026-12-13T01:03:07.873843Z', 'db61831fd723c348', 'legal_versions', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x014310a64dee3b013037a7fae9456956f95820b43a6a61385b2aac7e63886b3cf75b7d0fb51f7f77bcd09ff0c6078c73ce08f7820a62c341a96783499e631d9529', NULL, 200, 1, false, '\x4cfd6d0c85834875', 20, '\xc74ad4b2ad94def95124a8f3dcf9f8a2fe8b0f9d2606993b4e9dafd5b48c5042', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 86, '2026-12-13T01:03:07.88706Z', 'db61831fd723c348', 'legal_read', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x01c30524d72527be6ece261c02a75c9dd3a816595cf5bfd65db767b16a258e1db8cadfbf8167a377913b9725ee808cf7af05a11985410c1fa4ffed913fef3a1d84', 'e84e8f4a2e288e7b96ea41588121cd5e', 200, 1, false, '\x4cfd6d0c85834875', 21, '\xea101f490407f4de22d77d158e07f342e7ba6ea5ab6e70f1484cda397ff560ea', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 88, '2026-12-13T01:03:07.903426Z', 'db61831fd723c348', 'legal_read', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x017590a262995445055380d58e75f114594094f43b077a5dba77d7334f036e3eb2489dc5822ee7e93187d779a910b97d4dd59b9782f891830757781c487f2170b3', '1b56faf14647cda5b9a84f60f343a1f4', 200, 1, false, '\x4cfd6d0c85834875', 22, '\xf5324e2aca2f2fa2e6a616d7318c489f9d8e465fd12451403d77fb8c5d59bbfd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 90, '2026-12-13T01:03:07.916952Z', 'db61831fd723c348', 'legal_versions', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x0192c8dc826cab5b96783141020dfd9ed8ecb539fafa52c2a2439284c18f2091aa7e1f234a169dc48c5e1aebe02633cca6a2e82c8c5895a314c32bb3e367d65a6b', NULL, 200, 1, false, '\x4cfd6d0c85834875', 23, '\xade7ba77e50453a4176b90006c6c79721503c15fc0113962f7afb1ad29c37378', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 92, '2026-12-13T01:03:07.928278Z', 'db61831fd723c348', 'legal_read', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01f334036d36e45541c51800666ee6f41e47295269e5896c741c6779247b8b6f79672cb6f3009a0361079cb51cee0a163e7291b15818801c257d43c85a76ff10ca', '67bf8c0901c17e03f2a70b7c2e39e127', 200, 1, false, '\x4cfd6d0c85834875', 24, '\x5dd12853515a65a18fa9b06faf0a99386b78cdd8a33762af3c4715b73ef846e8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 94, '2026-12-13T01:03:07.942063Z', 'db61831fd723c348', 'legal_read', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01243d2737003c2979a98e128cdc1b9a7ff5862edbd2492afeb5c62b207075e270b7b46c9b1c3a288e28f8e3d09bd2e78962a00430a4cc798a270ba99e3aea2d1d', '1447dcb423d6b31488b1c15bef096ffb', 200, 1, false, '\x4cfd6d0c85834875', 25, '\x16b069240821b580bbe1feeb80033411b0d142dbe949d78409d5dd9d794ba1bf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 96, '2026-12-13T01:03:07.955117Z', 'db61831fd723c348', 'legal_versions', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x012c3553b317373f4071b42ddc4e74ac5c56d4fc6f5397d10afe03bcfb41e79b0737055ec96e52223567d3e2ae9845a67c684a5bca65abfa144efdec55d27a4bbf', NULL, 200, 1, false, '\x4cfd6d0c85834875', 26, '\x06c837d2506802b36e631c49c303ec03336be5a216fa075679cbf6dea3386c57', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 98, '2026-12-13T01:03:07.961622Z', 'db61831fd723c348', 'legal_read', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x0125f9ca7107e7df41cc589804ebab9b82c86f1a06180077d6f6e79be5edf627c6f57f5c61720f3c92a0e023d0d80c211e1c6db2ab074c8b152433c794e9d65210', '2b8653059bff319d331df0497c141f4b', 200, 1, false, '\x4cfd6d0c85834875', 27, '\xd087a3348b3857a87bcc1a822d4d50ac7139e0d105e092f1cbf44ab777657a45', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 100, '2026-12-13T01:03:07.986491Z', 'db61831fd723c348', 'legal_versions', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x011182f18f9caca18e9b190d763990168058ddac7649b29f2988fb6680185379d0bdd34252db4d5280146b7906f28ddd88f1160894631f4c48b6b3c3b9bbc34c70', NULL, 200, 1, false, '\x4cfd6d0c85834875', 28, '\xc6b2f277d23c71101153ae4e5f5d1a15319cf3080d548321c9e1160c05fc92e9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 102, '2026-12-13T01:03:07.999323Z', 'db61831fd723c348', 'legal_read', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x01262b4ed5b21cc7df29a7f6d46c57f07b17ab9f4c4126d03ae89653eacab4d215bbeda0cdf9a5dca042ec41d2f31a07246536c2c345caf6f8cd58955226ab1ba5', 'c420784976cf056a608d045e490719e3', 200, 1, false, '\x4cfd6d0c85834875', 29, '\x42157fdfd07c702a4c75847a464dc45400f1b6c6014d175baf8a1b58a706b8c3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 104, '2026-12-13T01:03:08.008682Z', 'db61831fd723c348', 'legal_versions', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x01d99a28e2372ccc086046a821a80c78484d344963cdd79b7b08b0c30d3e5ea52530760d666b2fe37f7e875e6d1845e5ddcf23815fa7d39b71e5d8f116119bcead', NULL, 200, 1, false, '\x4cfd6d0c85834875', 30, '\x192436343ef605843d13a1cef75cffcb56c309dd9b1bdff307f17c4bc416b26c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 106, '2026-12-13T01:03:08.017351Z', 'db61831fd723c348', 'legal_read', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x01e090b174ad4a38439041affba69d848934bc8808e0a37f6cab9224e89f4d606d5aa97c61aa2dcec3e317b5afa5c3964b53ba674a7f494440c9e5fe523dfd1d21', '06830675bc0f9c663b118cd8b598a6d3', 200, 1, false, '\x4cfd6d0c85834875', 31, '\x510ff6ee44a9fece59fddb5f02705137ae088c1b11b7ce405b56c50e63cfea11', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 108, '2026-12-13T01:03:08.033423Z', 'db61831fd723c348', 'legal_versions', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x01b0fa456cfc31fe2767c8c6590c79e4f20ee427be68b0771f21c85b5f15f762809a9c93eb29e14f02728573b9bad1a3126d1ad5ed234872dd97aca24d75cc6cd2', NULL, 200, 1, false, '\x4cfd6d0c85834875', 32, '\x7bafa9834b175abb5e75af0b01cfb089aa3688656b4d993bbb5aa5e91d9f1310', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 110, '2026-12-13T01:03:08.039976Z', 'db61831fd723c348', 'legal_read', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x01d9220dddfc303714aafbd2f7ad48416c1df8f36849435efbfdefbf2d79fd13e3291cfd6ddea67887a033dfe87668ba9d04765f89fb8ff6e3878573eeeabe608d', '4c412d6cb16b6af9b719e79c28288caa', 200, 1, false, '\x4cfd6d0c85834875', 33, '\x49f8e660ba646e0037b3a774fb95419d302826e72bdde758a5785501dcdbe2c3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 112, '2026-12-13T01:03:08.051909Z', 'db61831fd723c348', 'legal_versions', '\x5966f2549f73dd75234e757d841745a466713f6c39666e4a6ba0f0cd43f5f290', '\x0171d96a4b713da55ceb535f5b8d45aeed76fe1157d567ac3e39114a612a44751ba4e18db6a3a2c62594d576d7cfae5cd012a1cadddc2d22f0da5b1f66be8442c3', NULL, 200, 1, false, '\x4cfd6d0c85834875', 34, '\x9967131885105d3a5dda2331b8e1a215de6f93833d9d89acc3d51d4f4d0100da', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 114, '2026-12-13T01:03:08.061052Z', 'db61831fd723c348', 'legal_read', '\x5966f2549f73dd75234e757d841745a466713f6c39666e4a6ba0f0cd43f5f290', '\x016c32eeffbbb719c68ddf590bb04f8a0c5307cd31d23632d606b92c65c973c8796d7c48159e98d266e00628ad7a6d339022f6798d32bb5d213fb815df5f387de3', '2c866a037750e52ab63c9c833cbac5a6', 200, 1, false, '\x4cfd6d0c85834875', 35, '\x62392d6bf3c97aee2e501c36e492da1f688211c2d0055201fbbf166ae932f221', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 116, '2026-12-13T01:03:08.075575Z', 'db61831fd723c348', 'legal_versions', '\xfe53cbcd2900be498268e05a05c277227b1eff06eaa8041d6b2e352f7d4575d7', '\x01f5f6ac91e9f43b67ba13cf5c010a90aaaedab43a009862e35b1aca15210efb6a0256cd86467a54c6b05cf47aed78f1021db2ff043ee6a11f45322cac9b75e27d', NULL, 200, 1, false, '\x4cfd6d0c85834875', 36, '\x012848046b8999f6b8f157caef7c49cc204e983130627352837cf868360c3ee1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 118, '2026-12-13T01:03:08.086197Z', 'db61831fd723c348', 'legal_read', '\xfe53cbcd2900be498268e05a05c277227b1eff06eaa8041d6b2e352f7d4575d7', '\x01068d16fcdb20f6392eb388776d19ff10bd550f3820dd7b8e8aefd91130257ea9a3d0e7dd4e04f02e39868da095a56c3dffa81a6675051f49098d5ebe58fda39c', 'becbb4248b6adbf286d7b38c0260e5af', 200, 1, false, '\x4cfd6d0c85834875', 37, '\x8429517282b4f80798d1d8bf9d39b2afb5c5e90619dac79c16bf9e7f5f0a1e07', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 120, '2026-12-13T01:03:08.11059Z', 'db61831fd723c348', 'legal_versions', '\x5b139c5d561c6683e48b6fb57156e8be2060b862dbbc8aceebee9ae8cf560ee9', '\x0184ff866513669afdd6152fee9d88e29237e0bf5abe7cb960be666085a44cd4ac137dd6bbd08e4255eff2d8e3b41ae73030f5146d8a038f967dadd8c5f85c60ef', NULL, 200, 1, false, '\x4cfd6d0c85834875', 38, '\x5a643e59209f2bb364f9a41af1947fe42c73f68aa7efb9519d2b45567a8633bf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 122, '2026-12-13T01:03:08.124565Z', 'db61831fd723c348', 'legal_read', '\x5b139c5d561c6683e48b6fb57156e8be2060b862dbbc8aceebee9ae8cf560ee9', '\x011c90e1cbf07f66edfb66668cea4198e5045501eb617cf5d851c6a8e81b91f36651579615ca77ea305f421fefa8e64813c6d79abdea264dd315426069e734b09a', '6abd1acd3c9c1e9168ac0a24f05857c0', 200, 1, false, '\x4cfd6d0c85834875', 39, '\xcc6f28d2c7e5276cd3990d2eec33830db483a9f6511259b72cf957d4e9b98cfb', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 124, '2026-12-13T01:03:08.134858Z', 'db61831fd723c348', 'legal_versions', '\xde05f37bc67dc18efcfbf97d826802c7c9b6e82b0ba114d714cd8602fc507af8', '\x0194ed63f07dfcb8d4def44d0ff4c9a3d1dcbb7485d19d41be2fc2bbd075c434047bfa20b332612b2b8f95b101cbb59130bff7952d758302082921b8fce7e334ce', NULL, 200, 1, false, '\x4cfd6d0c85834875', 40, '\xad1e5be6edd61923a2c7e07424fb7b56ef5dec3915e1568788b8fc3a4aed00f2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 126, '2026-12-13T01:03:08.142763Z', 'db61831fd723c348', 'legal_read', '\xde05f37bc67dc18efcfbf97d826802c7c9b6e82b0ba114d714cd8602fc507af8', '\x01bc98c0928effdb7986e8a30ae14815c97a766f2b408737eaddd08bf9912f7faa65348da8ef2f98352fbcd8bc2294f2963a19d62e697cc1358b31bfbae48b7f8a', '1296ed52ccccbd9eef980fbcef71fdce', 200, 1, false, '\x4cfd6d0c85834875', 41, '\x7f1db4ac910cd290602e2e03e39545988931c6f2dd91bf84f0a2b4c50ffcedd5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 128, '2026-12-13T01:03:08.154716Z', '430ba45fe2b0ddbb', 'legal_versions', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x01066f2bb9c9d3bb6803df11ae0ecd8126f93b389d609764825c65fc0a0f404fc624a3e67f8c821af62b0896c5655fbd479e98bc46cf4047b2c95745f05b4541d0', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 21, '\x84e1e5ac8ed55bcffe5ef2e42b2ad4afe98d648b10454140f0bb8d8a547bc1f0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 130, '2026-12-13T01:03:08.161455Z', '430ba45fe2b0ddbb', 'legal_read', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x01f7665661ddda049e7e6a23422b6d9c0d8d53e9a6398741ade1bdf1ce50d0fe447e4c1d8646340e66bdd5af256321522034bf51512a3477a4f5cfd12967417fd1', 'f25ba6773fc75a581f6ac6c9347d85d1', 200, 1, false, '\x3d3056fe8432ecc4', 22, '\x6770283ef3befa56e3b5c6149840cc09e4acfb2bba87b00c309cc67599f55907', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 132, '2026-12-13T01:03:08.179897Z', '430ba45fe2b0ddbb', 'legal_versions', '\x5fe7132d6cac486bad26623c8dee2e3b20d5ec6d4e5d89ee731f4fef983023d6', '\x014571d3551c9942d34d99bd42b199ea80bb14904b6963c9829e7e5bc7ff628dade281b7e5400b523c7a9961082c6cd5109548ebced94aa3332501c6d5ff889e97', NULL, 410, 1, false, '\x3d3056fe8432ecc4', 23, '\xd4ce74ae9562354e0beb7b2f9b74352d4978fd4218eb4e231efab80e434b95af', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 134, '2026-12-13T01:03:08.198044Z', '430ba45fe2b0ddbb', 'legal_versions', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x01ddd179a1f31acf1810a8bef720961333e55b05be0031f2508b4490d5551d7fbc623b89637dc583ab937fad1170d6031a23afcdc2b0745fbdc892e5067920aaf6', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 24, '\x4d13ba436dc659c9cbb2722e5f171efc10062cdb49383137227651ef7f3fc6cb', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 136, '2026-12-13T01:03:08.203642Z', '430ba45fe2b0ddbb', 'legal_read', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x0197a9d472788fe340882d8a8a61411cd4ec9304997a482e262abb8efa6b735124a06f8751eccf5cacd9f1c1562eaba73476e4df001431c442a3e3ae3983c628cd', 'ba211ba7f15ee5ba7cf206b91d3ecfe3', 200, 1, false, '\x3d3056fe8432ecc4', 25, '\x07817b854b8cc8c085e711d5d57602f7c2178123bb6c83d39299e6ee02186e41', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 138, '2026-12-13T01:03:08.219795Z', '430ba45fe2b0ddbb', 'legal_versions', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x011d9f107e2e256ec8c28f5c55ede6ef77a65956cdb953aa90c319f7303120d6192a491ccb96d4afe95eec80db8a6f40e1d55222da93150568e1e711a73d693712', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 26, '\x13c71b2ab46a1335c48542891d30c933ac5fc1ab1fd76978b6a75c55f04a19f4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 140, '2026-12-13T01:03:08.227261Z', '430ba45fe2b0ddbb', 'legal_read', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x014ecf8117fef7c4b7201ee35b507184c354c1ac3994ab20a17dd208ed43360eccd2e317823642e4f23829f5326bea12902388303448acdca78e20f63b9eb80618', '081acaa24b6ce1feb699435ae7c279be', 200, 1, false, '\x3d3056fe8432ecc4', 27, '\xfc90a8733790d3815314f9f5a92390d8888c0a7fcdeadaf9a558d5d10722cf99', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 142, '2026-12-13T01:03:08.240902Z', '430ba45fe2b0ddbb', 'legal_read', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x017c98f5026aab0edfb9c6e12ec943637bb80944c3df8bacfc108ebe9d68608109441fce1237a56677bff8effc79c8cc362a1a887c23f7d6cd0d4520961163b9a2', 'c23f2a083d59c232c08c3448d61b69f9', 200, 1, false, '\x3d3056fe8432ecc4', 28, '\xbd449d461d0ff493d24553709d3216c3c898766eadf565d92f175a86e7ca8ddc', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 144, '2026-12-13T01:03:08.257784Z', '430ba45fe2b0ddbb', 'legal_versions', '\x3d8099d6d59878aaec9c5f2cd0bb78c76438d1111c94311899f5b59f998ca4d5', '\x012d6b5b8c463fa5b445b56c4324f04ef9446914fc7a88d13bd98175296986e5a0448cc6356e4008502f81f6dac47edf55cc8ffab3e912894c4621ea1a6a8ef3b3', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 29, '\x380d1bb4a2328289c81d0cdf842357ae9abfa30fa4b317582b52847c22018e84', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 146, '2026-12-13T01:03:08.266765Z', '430ba45fe2b0ddbb', 'legal_read', '\x3d8099d6d59878aaec9c5f2cd0bb78c76438d1111c94311899f5b59f998ca4d5', '\x0160d0b77d37fde1829e62e4124aadcdaa091b21806ca4d42cb9b13f2236d4e8162f3a75b8cfcc1e401a77b02e16300b6908cc104764358cb1a00c7035b27c701a', 'b062f69e990751a1341f6e363fe938e9', 200, 1, false, '\x3d3056fe8432ecc4', 30, '\x6c04b1c80a3502669843d47c19493856da745c6a4cd57208a09cfb7e6180037c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 148, '2026-12-13T01:03:08.276399Z', '430ba45fe2b0ddbb', 'legal_versions', '\xc5da1ba6030c6965edc73174a20d3f8bd019b8b8ab902add538cca73d15284e9', '\x01046c1b122ab8cd84f452535dce248b87d8cfbb5aa7a517be36810de80bedab6b1a6f33efd8ebffa5dbc77bab5d327035624c6f68c3cd6ac2b4e4bce10486916c', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 31, '\x1810d1677d1a8c60f4ce2f827a1af99c884eff04086c3eb7a63fabbcc9aca039', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 150, '2026-12-13T01:03:08.284661Z', '430ba45fe2b0ddbb', 'legal_read', '\xc5da1ba6030c6965edc73174a20d3f8bd019b8b8ab902add538cca73d15284e9', '\x014336fc1af21f1116c08545a3935053be24527264289fe2563c98c1e08d200aa65e615cc02c1d1a90ee266bab77c3eaf7974c9d7ca14813c4b05ad9547f0fddb2', '5046406ef4e1f140bd45547290d75e7e', 200, 1, false, '\x3d3056fe8432ecc4', 32, '\x81cc45de9b5f51917f69109fcad208fc3bd77292c17c0742f064e10b39c58f11', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 152, '2026-12-13T01:03:08.297836Z', '430ba45fe2b0ddbb', 'legal_versions', '\x355cda113170cf09caf3e18d0725a50dc3029a6a5df15ed496c93fa7f05c1f6f', '\x014df37540c9df671eed13d305aa964c19868a0b8e95bf45ff911b263bd746c63359166ef6b341a5082d7d8bd924332747ab70dc6b396f3e2459f2f74e0d3e9555', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 33, '\x8ec93fd44f9a9e6ca506708929b04d309c41384730d56931d4822e1fcaa9ea58', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 154, '2026-12-13T01:03:08.310382Z', '430ba45fe2b0ddbb', 'legal_read', '\x355cda113170cf09caf3e18d0725a50dc3029a6a5df15ed496c93fa7f05c1f6f', '\x0127a4d2a8558995cd583b7a4cc82b7282147a03e20f535fd529d0311a5122dfdd17d6457838d61c85817faab68ff798df5147ac6c02d055b10f2bbd8bb9e36715', '2b12de93f68b4b9d7c3a1fcb3bf8077d', 200, 1, false, '\x3d3056fe8432ecc4', 34, '\x5d8f1fc96205114437d443d22c99814ec8c2473d12902d9e48ecce3fe372a43e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 156, '2026-12-13T01:03:08.327502Z', '430ba45fe2b0ddbb', 'legal_versions', '\xbfab93a46c209dbc2e04e7a24249e0f1a3a53d757f00560cdf62828711df7950', '\x01416af1efdf4fe55c4dd3de97ef0c64e39b3ec0294ca24270eb27a870099e4230c5c883c0d2600bd0765917c43c2fca3a849100dfe44d9c26dda201339c0d6b16', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 35, '\x0e80d19b4ff103db867091533b2d96097effdf478584cfd6960fd4a4d8f59c53', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 158, '2026-12-13T01:03:08.339549Z', '430ba45fe2b0ddbb', 'legal_read', '\xbfab93a46c209dbc2e04e7a24249e0f1a3a53d757f00560cdf62828711df7950', '\x01d08087fc29cc568d898be07b33c9ce08371df9a6acd96b24bc66bc2c776f4b7c04ada160cb0d58b899025bb2202ac3da100e9fb08d1a3289d96b3ecf1827b502', 'c27a41e2ca4c7648325e8e18c156b56c', 200, 1, false, '\x3d3056fe8432ecc4', 36, '\xc7930c7c2245fea158ef35f26f1ec49bc593a40ce86aec4e5086ebc4208f836b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 160, '2026-12-13T01:03:08.352621Z', '430ba45fe2b0ddbb', 'legal_versions', '\x12972be84d927b97f03e1918ba0ffdaa5815cd53308c70d69b5b25ce5820bc96', '\x01947047b8ae0632a9a0d2e9cf6d9e711bb82f471dcf88bfd01475ae3d1a8326036997c06a10f5e600ae4d5eb663a28157c98ab0eb2e89b096bda21d4f009eb32c', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 37, '\x37ae1de07ba40043a81a2b7bf4f00adf15d7b91caf1055c22d19f083e8f3586d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 162, '2026-12-13T01:03:08.360437Z', '430ba45fe2b0ddbb', 'legal_read', '\x12972be84d927b97f03e1918ba0ffdaa5815cd53308c70d69b5b25ce5820bc96', '\x0124ff7e9bd3666c0e35394a91f55e651d7ef749fe00e2f532432d10bef0e49990cfe5774b58fc198673854c8f7659e1d7827dcdba578d76ce76f93578d1ac628c', 'b78db19375df7e4c22e2754b1f8c8bd9', 200, 1, false, '\x3d3056fe8432ecc4', 38, '\xbadcca5eedafae1ac877864e89600a0ba7315ff0a2b117d3ab6b459ff37cd795', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 164, '2026-12-13T01:03:08.37513Z', '430ba45fe2b0ddbb', 'legal_versions', '\x41adff48e811ebd8a1e136d3431be575673e6f82a2ed47147deff918c2f46f91', '\x011dc91f0198a54adb36ec4e60bdc75e9911d57a48b071bd2b094476b758bd196d75a6e2e41b4ef36541b79992b7f041c11be1bc8e82fcb931d2576ac1ea8d015e', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 39, '\x28447f46dbeb208881957e920602437936a89ac9801e8658b2b039b3ff397e89', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 166, '2026-12-13T01:03:08.390088Z', '430ba45fe2b0ddbb', 'legal_read', '\x41adff48e811ebd8a1e136d3431be575673e6f82a2ed47147deff918c2f46f91', '\x014915f12baf7e15d6cdb36895bce5421e0ef4c2267bdac8a74f8b980e1d9e175539437be85f8ad8dd07e5c821264148c23b96e779bf67b02505e26231018a571b', '08d839911561a5383641273188ab5c82', 200, 1, false, '\x3d3056fe8432ecc4', 40, '\x86723342132dbea9b7ee5dff20dc69644239508507b723930d55f83131f3afa2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 168, '2026-12-13T01:03:12.518684Z', 'db61831fd723c348', 'create', '\x88a0882c2d98c711723632547ba316fec0c0a4b0ccaff22c735b8f1205e1802a', '\x01c6c04ae7f43fc32e6442eabfb6a054b5365953528af899ea2b6fa00a7a93163a4911336dfb8394b715f0f1cfbf3dcfb8279e3aaaaa3da01e1c67008a3330b307', 'eb594e24d6875fd972086c2857d88493', 201, 1, false, '\x4cfd6d0c85834875', 42, '\xc59060fb23554a44087addf33ac388d9f74382a8100dc28c556b7f253161ff83', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 170, '2026-12-13T01:03:12.547362Z', 'db61831fd723c348', 'create', '\x76adb5d2dc67f0094a984c53490d0d70cb1086b701287f70ca5c84798e8df66a', '\x01364d3698622aaa6f6195726516f32cd2636f9fb6a077a1f4aaf72dd222728189fe2ae4d27319479c72b5133d6e5ae587463a2525508f6232e31a880c1c823e10', '0d0aa2e253331fcf7e1dd21c11cd2adc', 201, 1, false, '\x4cfd6d0c85834875', 43, '\xb7c177f5a691fa43ba26981037a732bbbddf38f3fec07ca02e0f023a3244ed88', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 172, '2026-12-13T01:03:12.572116Z', '430ba45fe2b0ddbb', 'create', '\xb1ab5d21ccd4811e054b7f2f52340f17383bb24a278d585f5ab13b8a38f5f64e', '\x015058255a4bce81c76953e539262b46c74432a9c52233355a24ca32018747659c7af4cb84127807db7fc204c826ce3a1e5c309fb44a89c50cdbe04aeb09000600', 'ee899121560735f08f6874ea74a67537', 201, 1, false, '\x3d3056fe8432ecc4', 41, '\xcb46746bbc60d43fdc59d965795d998e90f948fe451b00669084f2e6318626ab', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 174, '2026-12-13T01:03:12.590777Z', '430ba45fe2b0ddbb', 'create', '\xf324d94194f2c43af0b7aeb2d45c47ebd6693dd46b2504a5373a8a8d6d619945', '\x0129a95fca90963d058daaffabef2fbcb3d21815fa29814fd56f745bc67a7e8e3dd1aa98b13c4169793ed73ff7cd9bb5c0b1d77269072feed44aaade7635a4c6f0', '2336596f5064d6db5e6ca56c72dde76b', 201, 1, false, '\x3d3056fe8432ecc4', 42, '\xe251a21354990dd36f2d741dfb48f5279c109b3f5e50c08528649d1df08c3781', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 176, '2026-12-13T01:03:12.608542Z', 'db61831fd723c348', 'legal_versions', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x016006fc20e720f7b29cbefb188358ddb55a64f92ee8f858c8e7c2b9bb276e314417ab22e03c2dfd24b395b472ad7b01662b56d24e7314d688859628bcc0029777', NULL, 200, 1, false, '\x4cfd6d0c85834875', 44, '\x5b9414bbb197d3e64643db73f7cca6f1a4a6469b46a6c0bb6d345ed6baa743c1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 178, '2026-12-13T01:03:12.622569Z', 'db61831fd723c348', 'legal_read', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x010e2a14c9713e3ca838212cecd22edf2fbeaf0b7b27926c454bdbd5a5657520a3fc00714e118f9385928c0666e26013a3c53da1d746e0d9ab0fc762958c1783a7', 'e84e8f4a2e288e7b96ea41588121cd5e', 200, 1, false, '\x4cfd6d0c85834875', 45, '\x850d6dfecf40db05fe9afacccfd73187e0da7b2d1fbdb6b76c1d5d3aa36141cb', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 180, '2026-12-13T01:03:12.636076Z', 'db61831fd723c348', 'legal_read', '\x58ad0965f94bfdabd93c8802e92f07b0ad38bb9303bd20a23193415f8bec9513', '\x018a3a8f46c79ac67e7e41b3f93bf520b5efc52e9d48e751f4c7ec86a5a6aa1039cb0adff22453c82c1a1e7ebffd3a4c8f51fe098e64367a9945428825db6a6409', '1b56faf14647cda5b9a84f60f343a1f4', 200, 1, false, '\x4cfd6d0c85834875', 46, '\x865de047a091e9c27b7818ebeb5b3d8bc7b164b75550903447bce59c8189384a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 182, '2026-12-13T01:03:12.64489Z', 'db61831fd723c348', 'legal_versions', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01091d8c07b3d5bb6ca93a7ba198fd140a8849c0f6a9efaab4ada34d7709b1a53170a3dc85362e6af51b5d48ec72d497b523a0e3a519acdc668dfe76f00795196a', NULL, 200, 1, false, '\x4cfd6d0c85834875', 47, '\xf0096037ca33037b1c04ba2c8a2ba749955b3279fb43ed4b5c071888c23fe7a6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 184, '2026-12-13T01:03:12.656884Z', 'db61831fd723c348', 'legal_read', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01d745588be191f4729c8e65782a3bba2e5d996772985c8eb54df392debd6f33a93f1b0faf091395fe7a1a6eaae711a9eea5af64be2f426b3bc6cd5f66344b6683', '67bf8c0901c17e03f2a70b7c2e39e127', 200, 1, false, '\x4cfd6d0c85834875', 48, '\x17b8f80fe4087ce844f070ae80074cfe2908e2b26fb08f2230f144c97e84a301', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 186, '2026-12-13T01:03:12.66838Z', 'db61831fd723c348', 'legal_read', '\x26e12260d2a83dbf6916fa7d039fdf0e6c6adde20c598c4a2e938d455adcda21', '\x01510e8033734070cc7e205538f41dd4bc607807c64e3e9590dcc25d11f66f8e0dbe18b15410b7c9dd05e426e00556bee54f446a6a541e0ff8080adf95ed55b772', '1447dcb423d6b31488b1c15bef096ffb', 200, 1, false, '\x4cfd6d0c85834875', 49, '\x82c5979f7801ec7affbbe924353dafdb7ffabaa558cb161ababf6054c0ebbd14', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 188, '2026-12-13T01:03:12.678881Z', 'db61831fd723c348', 'legal_versions', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x01a21163e014fa8d594118ce6ea8416b5f1527bb6cf412fd3eb5783d39fe4f924258dc503f39462595012c4218e5255803aa4024daf1bb01bdfe7ef8fea13aa69e', NULL, 200, 1, false, '\x4cfd6d0c85834875', 50, '\xdc51c221ec0daf227858e8ed46467f1c76bd20cda7de2a795c8ced67117e3509', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 190, '2026-12-13T01:03:12.688471Z', 'db61831fd723c348', 'legal_read', '\x4a7367355fb851711f151f827bd7e758863ec0c3641945d4ffc73ea6f7d9d25e', '\x013211c5d556ca61eccae6faa1d6662d38596a42a6552d71e47aaeef632f718700e63cb309c1b6d94d5edad7a47e0498eecffb19ac9fdaee419c67b71ffce7d531', '2b8653059bff319d331df0497c141f4b', 200, 1, false, '\x4cfd6d0c85834875', 51, '\xb2379215386621849e671c024cde4b44a95b1c7e1b59a61eed48332d3153ae8c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 192, '2026-12-13T01:03:12.698593Z', 'db61831fd723c348', 'legal_versions', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x011ed95104aecd868d92f81bcc8938e635e6279a191175e765c0059b7296449af41ef52eb6dbd270897ac112a03cb3e572d25f619b84ce7aa7597e067692b5f34b', NULL, 200, 1, false, '\x4cfd6d0c85834875', 52, '\xa08b85fb735902e98774f46d160312e4be89307fb266d18d59ba56c2dcdda2c1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 194, '2026-12-13T01:03:12.711004Z', 'db61831fd723c348', 'legal_read', '\xbbe78c88a6f1db912e202dce6a3805d6205ab0e01a9596e5074663df91b3308d', '\x015c8156744f5552e7de7ffbbe7ad777a38c45548f5a37637f4b1752e7747d77cadecb98abdf97acb54589160be46d861d584a6e1c79603414dc5a5e15ea63092d', 'c420784976cf056a608d045e490719e3', 200, 1, false, '\x4cfd6d0c85834875', 53, '\xfb4f7e927c745afe9f8edeafffc3ded530702a83fd0f28401c8c2f5cbfbbc251', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 196, '2026-12-13T01:03:12.73065Z', 'db61831fd723c348', 'legal_versions', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x010ac9cde0380d3715bb82e6d1dc9825453f0f3e87e17d01f6f299fa025ce1e8d62e9687a64725e8c2a8f8c3adb3d2541b83defdb43e1fe6a161a9be138faf01ea', NULL, 200, 1, false, '\x4cfd6d0c85834875', 54, '\x96cc6993f6ea02ed563377595f9b4d229cf109cb5e8629e6f0d6b7070d44aa82', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 198, '2026-12-13T01:03:12.748784Z', 'db61831fd723c348', 'legal_read', '\x5498493d9fa2f30a3972597b6379347eec9fe39c0632a18145b562a1ef5167d8', '\x0196fb64892a2ee5b82f39ae18dfc18c2461583fe66134282732d3743ef2af71ac847281abbd2d2bbed0810db2e148c5c74383f0807671e190cbc4b50d6facc0c6', '06830675bc0f9c663b118cd8b598a6d3', 200, 1, false, '\x4cfd6d0c85834875', 55, '\xccf1d767e9193d0e4aa5a2436ef2f03b9acc13cc7e103e67ff3631f4cd9dec71', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 200, '2026-12-13T01:03:12.776166Z', 'db61831fd723c348', 'legal_versions', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x012bc6a0385313d6e22d3475045e11625a57a01d55620733abb15a9ef132e4bd09e5c556351b455b05054f2016d1e1867910b868f581754b1c6631683be0252cbc', NULL, 200, 1, false, '\x4cfd6d0c85834875', 56, '\xbc208a693c36e9d42b39ce74fec2a970db0c3dbd1c7fe81c349249eb812d89fc', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 202, '2026-12-13T01:03:12.790735Z', 'db61831fd723c348', 'legal_read', '\xf329cc6f72a4cdc99ae6c1e0ecc088ac5393ed846afe6dad6974b9718a9020a6', '\x011aa090e5525f3f52f71489f1c4e2b20f4e4c8625db0de424ac4bc12123707208975cbb8d35252a4dc9c94bac75af03157cc2364887354e0bc318b6e002015af5', '4c412d6cb16b6af9b719e79c28288caa', 200, 1, false, '\x4cfd6d0c85834875', 57, '\x227f910de6a29b14f51f09a9ea529d1fdd63b5c1c0fc4f467c40ec92956d2780', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 204, '2026-12-13T01:03:12.806715Z', 'db61831fd723c348', 'legal_versions', '\x5966f2549f73dd75234e757d841745a466713f6c39666e4a6ba0f0cd43f5f290', '\x016459e5a4b5cfef67c703618d845c304a32139cbbedae0122b62a15839c9246c690e830cccd929712a361006dffc8ea8fd6440ac9e0d9b836bec147ad4cfa405f', NULL, 200, 1, false, '\x4cfd6d0c85834875', 58, '\x8e09c0132ce18a6d6950f987ffbda00c4185379ed83d895a142cb7f7540e0519', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 206, '2026-12-13T01:03:12.817403Z', 'db61831fd723c348', 'legal_read', '\x5966f2549f73dd75234e757d841745a466713f6c39666e4a6ba0f0cd43f5f290', '\x0105fe818c4e4e7b22e90cac29a7f962146c559fd2515909978b77b32f120f10dda76f17c619b180003fc2a9e6a0e00c238003b7d01712d7b0d2f76450ee1a8562', '2c866a037750e52ab63c9c833cbac5a6', 200, 1, false, '\x4cfd6d0c85834875', 59, '\x686c93813ceb63fb261da607dc71475c297b3ad6191c5a85a0d4c5d958fa9a1d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 208, '2026-12-13T01:03:12.831374Z', 'db61831fd723c348', 'legal_versions', '\xfe53cbcd2900be498268e05a05c277227b1eff06eaa8041d6b2e352f7d4575d7', '\x01a93c0bbbad662e582d91de6f7905f31001c84fe1d53a06080135d810a993f4659f4866f0f19a251afc09d762d689b3f591b35e988b4afc3e982f1e0b3c8d04e4', NULL, 200, 1, false, '\x4cfd6d0c85834875', 60, '\xd425601920f30bf7bc55809b3780287eec03bca6f5d5ac2619452220b9537577', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 210, '2026-12-13T01:03:12.843783Z', 'db61831fd723c348', 'legal_read', '\xfe53cbcd2900be498268e05a05c277227b1eff06eaa8041d6b2e352f7d4575d7', '\x012c3073550ebb855018c9364d46630124e02b25d1b8c8d8847138e6d517ce791c4c21b8d46e3b9ee2f442bed1a4a61a886282ccea814afd8a1cb8b8a26be46b45', 'becbb4248b6adbf286d7b38c0260e5af', 200, 1, false, '\x4cfd6d0c85834875', 61, '\x9382a603206de707ee5b77001fda4220d0f24be5ddc89b5cf86c0ec5837f2f04', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 212, '2026-12-13T01:03:12.857671Z', 'db61831fd723c348', 'legal_versions', '\x5b139c5d561c6683e48b6fb57156e8be2060b862dbbc8aceebee9ae8cf560ee9', '\x015e52d5fb657189ec4b8910005f467c5b167b965829df2eae75ed9da1c56295e5b7fdf65163b26095b7ab667e38fd271e081364946bd2b3f013669d177c9c0839', NULL, 200, 1, false, '\x4cfd6d0c85834875', 62, '\x2f2dc3716305819cf03620d151fc6c05e1ce01c4bfd2b4fa611257361eff1a39', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 214, '2026-12-13T01:03:12.867279Z', 'db61831fd723c348', 'legal_read', '\x5b139c5d561c6683e48b6fb57156e8be2060b862dbbc8aceebee9ae8cf560ee9', '\x0109cc2e5cec7bf761c10ec796eb72ace2aef8a1abcd629673588e67d66226d3453029012bdb53034a90df71b8aa3e743d956fe6aa6654d83f208d768c3e4228c6', '6abd1acd3c9c1e9168ac0a24f05857c0', 200, 1, false, '\x4cfd6d0c85834875', 63, '\x436abc228c5b8cdab2ab0a3c5aadc5b8c5d242b400bd82fac1c3702d31950b9a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 216, '2026-12-13T01:03:12.882044Z', 'db61831fd723c348', 'legal_versions', '\xde05f37bc67dc18efcfbf97d826802c7c9b6e82b0ba114d714cd8602fc507af8', '\x0149740d809aeaa63b02de89a9c879d69c5c673740803e8d24bf9a2b698979a3f0a914b33b64e9d7b7a74ccab6f6c99088866ff4f37148381b6afc4dfac75277a6', NULL, 200, 1, false, '\x4cfd6d0c85834875', 64, '\xfe631236194b54be446aaf786f576fa73969c896656b118ab2d1974de20f3518', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 218, '2026-12-13T01:03:12.894498Z', 'db61831fd723c348', 'legal_read', '\xde05f37bc67dc18efcfbf97d826802c7c9b6e82b0ba114d714cd8602fc507af8', '\x01bf6954e34e9b7d662a55182c9ea3b5c68da45f611151bd83bcf9ee7b911c0a6e399623c09480ec35a4f88699772eeb82ba2eb91884dc55da0395e5d034cdf8d9', '1296ed52ccccbd9eef980fbcef71fdce', 200, 1, false, '\x4cfd6d0c85834875', 65, '\x2bbf6ddbfd6da8ba0bca8211c36cb06d4bc3e8d2489df659d10ec93cb914f9e7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 220, '2026-12-13T01:03:12.90902Z', 'db61831fd723c348', 'legal_versions', '\x88a0882c2d98c711723632547ba316fec0c0a4b0ccaff22c735b8f1205e1802a', '\x01f84e0af24315236f486ec57046881c999dad0d2c3127b966395d9046f26ad1a6c1ac53f92e1605b701c052da5cb6324b05f4d9bfbff7355100bc61664fd6debb', NULL, 200, 1, false, '\x4cfd6d0c85834875', 66, '\x3529d5151cc71b8f12a5a2b757bf4e35a5a73555176a7dc369f38e38825565b3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 222, '2026-12-13T01:03:12.918432Z', 'db61831fd723c348', 'legal_read', '\x88a0882c2d98c711723632547ba316fec0c0a4b0ccaff22c735b8f1205e1802a', '\x01d43f93451811f849f57fc677b26bfeb03f050d38073eb1e2e9e2315d110870b1552e3ef353d6ab5611aec2b410a849f37fbce31f1035e2c07c190888308c7f65', 'eb594e24d6875fd972086c2857d88493', 200, 1, false, '\x4cfd6d0c85834875', 67, '\x6b2b3c59854574bcd0d27f9863e9d6a9e91193aa586fdd9f13b3c30de3ce8436', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 224, '2026-12-13T01:03:12.932548Z', 'db61831fd723c348', 'legal_versions', '\x76adb5d2dc67f0094a984c53490d0d70cb1086b701287f70ca5c84798e8df66a', '\x015f2572e78d73671a8d41f39007a96090a71be9ec53236dcd11853ada1c73083ea836c8e47d3b970479c7bca53df9b2f9be763b8c048ac82b25add068c002c980', NULL, 200, 1, false, '\x4cfd6d0c85834875', 68, '\xfc8c4231a95bcfe3962061e64805cc0e15b046450c01b4b0de8ef5e852ed3ef5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 226, '2026-12-13T01:03:12.940104Z', 'db61831fd723c348', 'legal_read', '\x76adb5d2dc67f0094a984c53490d0d70cb1086b701287f70ca5c84798e8df66a', '\x01f077533434ddc42819c66bdbde7a61b538b8fe5174ae4203f0a877fd4dbe860fa344796b31fb6aba0e214cbad1b0b3c680477218165797cac08a6da71600416d', '0d0aa2e253331fcf7e1dd21c11cd2adc', 200, 1, false, '\x4cfd6d0c85834875', 69, '\x76bd1d95368cd478d0bb6abe7e7c8481ce32ecee092cf212a885639570c5e108', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 228, '2026-12-13T01:03:12.949838Z', '430ba45fe2b0ddbb', 'legal_versions', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x01be2b332dace4f71ad029d8c48367b5cd36c33f91bca182a6714febbb65c9bbcda5cf39094c802f110500b79425536fa59e64338cdc59d1c1de78b327e4b7489b', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 43, '\x57361bca2a671117979836b72d0e1814f9b2d1797e39f1040c277c5a197426cb', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 230, '2026-12-13T01:03:12.95759Z', '430ba45fe2b0ddbb', 'legal_read', '\xe321e65b020b45f7389ba444cb8bf75cb2d6f8e7806cb899bddc70dab583e6d9', '\x01bb47d7fe5b3f19fa5d29451511c62b2afa7a29a742f89ad4e8b01e9604e0eb8c5f1cdd4e831ac1424d678d6b47e1facacaaae53d95b3173edd2492e887a97529', 'f25ba6773fc75a581f6ac6c9347d85d1', 200, 1, false, '\x3d3056fe8432ecc4', 44, '\x0819943f939068674fc10810395538bfafbdf148eb79816c480842c563fbbb65', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 232, '2026-12-13T01:03:12.969768Z', '430ba45fe2b0ddbb', 'legal_versions', '\x5fe7132d6cac486bad26623c8dee2e3b20d5ec6d4e5d89ee731f4fef983023d6', '\x01e9db91aa28b4c56ffb567488aaafc995a82755e62fc82000535559310cd706a5b56284f35a2b585407737c71f7706a4375dd1adbd20a894183fddc1c1c6644d7', NULL, 410, 1, false, '\x3d3056fe8432ecc4', 45, '\xc1cfb0f09e14dc9b5f3a4941f95c93c211e7ddd0b3072f94964c1da67e45deec', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 234, '2026-12-13T01:03:12.974972Z', '430ba45fe2b0ddbb', 'legal_versions', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x016106312e359c2f4c723b46e8e2facb623f1425b4b4f06d913a3373cd5071c7152438ca159fbe101e13ac1a377211dd4ae02a0262107a80b2ad122a2079b5ecb1', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 46, '\xbd62533e0487162907a4074e138336507bea4bb4e437f40b76a5d57c4f0149a8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 236, '2026-12-13T01:03:12.980325Z', '430ba45fe2b0ddbb', 'legal_read', '\x9d54245db53ade65078b2052f6d7fe23d4ed2a6d4af725d68ed230d67ed1dcac', '\x01749a02207d2b2552df3605c37e268046f4985811dcc70d42c44b7a79e1701a3afacefdae65df39ddf2d78916126c23e60dab97bbe3216351b6f7d6c22633394c', 'ba211ba7f15ee5ba7cf206b91d3ecfe3', 200, 1, false, '\x3d3056fe8432ecc4', 47, '\xd10ca4d458889c7a80d202b6ab17836b58f6676b9be22bd327b6c33d51a337b8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 238, '2026-12-13T01:03:12.990941Z', '430ba45fe2b0ddbb', 'legal_versions', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x01dd6b2f96986a6fd2d67a1a0892c8f07336e6f95fc92b2800d371d8aded72df33ef30756c657c25d029b985e1f5d6858fced7503dc609b73fa4f1f4e423f4c6d1', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 48, '\x3d1bfc552ff74ee131c08ed613d1920950820e22bd57fca5fe83f0ab17bf3a9b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 240, '2026-12-13T01:03:13.001925Z', '430ba45fe2b0ddbb', 'legal_read', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x0108af4ce1c7ad00ad3201e97168f0a4e3697ea734f32729b5841426526e397216162b81976e6bcc32758f654b339868867605290a1f7e1129d1fa95d9c700bad5', '081acaa24b6ce1feb699435ae7c279be', 200, 1, false, '\x3d3056fe8432ecc4', 49, '\x6fc479a79a18612b405a12e167f40e17b00355a342cfe2982c9871f6e1e767a3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 242, '2026-12-13T01:03:13.013162Z', '430ba45fe2b0ddbb', 'legal_read', '\x74c4cbfefde39d96706b8ba2303c92565ff4ffa2da026aacb772d495fe8a1afb', '\x01ffc6d27d29dcfb7187b6e5da7911b5e884ce0110aabce6c98f37ad20f1a32c1d65183770a82f75914523bd50991bd56ad0c50f109e2492bcaba6b383c0940a6f', 'c23f2a083d59c232c08c3448d61b69f9', 200, 1, false, '\x3d3056fe8432ecc4', 50, '\x373cd0bf3a26af2337ae0136fb5bcb3e044affcf5632cc11ba9c43895129aeb5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 244, '2026-12-13T01:03:13.030982Z', '430ba45fe2b0ddbb', 'legal_versions', '\x3d8099d6d59878aaec9c5f2cd0bb78c76438d1111c94311899f5b59f998ca4d5', '\x016dd26c5916386fa2df4042b7e9e89ab13630ab5072b50a1d9cdc010640da05789c4c33a932e712598823b4beb6b42e2095a305129609dcf64eb6bb979d3c8567', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 51, '\x0418343993ca9f7d3f728dba31078e3807a91028ebf29a003404c8d11c645ee9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 246, '2026-12-13T01:03:13.041548Z', '430ba45fe2b0ddbb', 'legal_read', '\x3d8099d6d59878aaec9c5f2cd0bb78c76438d1111c94311899f5b59f998ca4d5', '\x01b99c3fba2f96f5b9707504fedc2aa849b816fddd03c1f18a8239de5fd5a2bace7f5f1fc32d3f16e956c04a67c951c917cd6df865f34dddc1ef229939904fef48', 'b062f69e990751a1341f6e363fe938e9', 200, 1, false, '\x3d3056fe8432ecc4', 52, '\x7256862aef1ce49bc5a517b872a55d0bd566685e6a34459599165943f4df9cd2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 248, '2026-12-13T01:03:13.05218Z', '430ba45fe2b0ddbb', 'legal_versions', '\xc5da1ba6030c6965edc73174a20d3f8bd019b8b8ab902add538cca73d15284e9', '\x013edcca09f1d361e28b0c5d900103b76eafd7fad7780d222c68a0c86c626b3533a864b74b70b67ac86668135902af01201f51d05a6523fa2ee597604dd9ad5044', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 53, '\x9fe945ea26dcb7c7e9df6bda1aca04b806383bf51ed48d6ecbea4479ab449e98', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 250, '2026-12-13T01:03:13.062452Z', '430ba45fe2b0ddbb', 'legal_read', '\xc5da1ba6030c6965edc73174a20d3f8bd019b8b8ab902add538cca73d15284e9', '\x010ca7e58e2e48ae95ddced53ae662c9a7814e6fdd8e34c7a36bd0df7c9d84dddbf4d43f8154fcce9c13daf8aeddcf950e04eda6077a6d0a81a2d5a07453b67c4c', '5046406ef4e1f140bd45547290d75e7e', 200, 1, false, '\x3d3056fe8432ecc4', 54, '\x5a2d08bffcc376bef2e47205b523e19ede835a0a4f2dc3d80516e3ff5e974709', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 252, '2026-12-13T01:03:13.074652Z', '430ba45fe2b0ddbb', 'legal_versions', '\x355cda113170cf09caf3e18d0725a50dc3029a6a5df15ed496c93fa7f05c1f6f', '\x01edaa0c63cfe896e23c4929980ebf62100555e7f50f5e9c2bf424a9054b44b0f224b2d4f01b0f3b3a759a80a4e557e70e997243e3b0fe4aea0d0080015b4d7b4a', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 55, '\x01e8fb8bc993f5644dcdc8fe4deaa7ecdf2d363afd65436bdfa8371fe187b5a7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 254, '2026-12-13T01:03:13.086099Z', '430ba45fe2b0ddbb', 'legal_read', '\x355cda113170cf09caf3e18d0725a50dc3029a6a5df15ed496c93fa7f05c1f6f', '\x01370f15d95fe64ad568214ebdf11852980492c07325571d0ccc472088f13629ea74f558c67d69054a574431df214c8eeba71bbfe1cbac0584c9b245ae111c31ae', '2b12de93f68b4b9d7c3a1fcb3bf8077d', 200, 1, false, '\x3d3056fe8432ecc4', 56, '\xfc5ead7765348927f739dfa7fd7d4b0313bcc53b3d6b33a7740cecfe7c52d30d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 256, '2026-12-13T01:03:13.096337Z', '430ba45fe2b0ddbb', 'legal_versions', '\xbfab93a46c209dbc2e04e7a24249e0f1a3a53d757f00560cdf62828711df7950', '\x0159a1af3498c0e0060bfd2fb888b93e01033a9c5c9714918ee6b3e55a231e8cae7fce5b721b71d8d9a3bb4702d947013be72956462908764f63707f99e4a1ffc5', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 57, '\x9db3f48353608a46ff03f7773a00f82609c79697c977b91568017d9ffa47646a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 258, '2026-12-13T01:03:13.10617Z', '430ba45fe2b0ddbb', 'legal_read', '\xbfab93a46c209dbc2e04e7a24249e0f1a3a53d757f00560cdf62828711df7950', '\x01fa0e7aaca1a728e4af118b7dd6ee3afcb64813c47450f1513c5210548dc27e120e2c647b7918b9fece0dc210e84f78ea7c911084a679e782aa948bcf60b9362c', 'c27a41e2ca4c7648325e8e18c156b56c', 200, 1, false, '\x3d3056fe8432ecc4', 58, '\x62fc10873d3e23e0c17fb56e6468f32d67c4d4941fa7bac1333e0156e78879ed', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 260, '2026-12-13T01:03:13.115887Z', '430ba45fe2b0ddbb', 'legal_versions', '\x12972be84d927b97f03e1918ba0ffdaa5815cd53308c70d69b5b25ce5820bc96', '\x01ef0ed28ecd994fa27f7841e514dcac40c9e3e96e995c40982070c707ac37f87cff3a6c4b9cc138eb45d572f7a31a31028accf04b541eaee1ade76737077b28ff', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 59, '\xd2cc09472a8c9c39d2f412e7f4eb97ece1690a5f9be978f58d242dd6be0239ba', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 262, '2026-12-13T01:03:13.122435Z', '430ba45fe2b0ddbb', 'legal_read', '\x12972be84d927b97f03e1918ba0ffdaa5815cd53308c70d69b5b25ce5820bc96', '\x015e6cbf47f9dc6749847cc28b006083d6881e3095dca4664d09161b51988ad8de8c74d8e88c6ee9cd7415e162024f214055f1b50489a6eaa5cee000f764d4eaa2', 'b78db19375df7e4c22e2754b1f8c8bd9', 200, 1, false, '\x3d3056fe8432ecc4', 60, '\xc6baa734d8ad345e48809340be0e6dce6efcce1c552190cdb0442bd81d0513f0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 264, '2026-12-13T01:03:13.13623Z', '430ba45fe2b0ddbb', 'legal_versions', '\x41adff48e811ebd8a1e136d3431be575673e6f82a2ed47147deff918c2f46f91', '\x0192f0e9326910fc56b51846bcd836ebf218134202d88ede19a7e7b19e28e14aee4a533ae02b4b6ea6c2cf0e4473f6c22376dda65c79c577f77c94883319f4713b', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 61, '\x8bbdf222d2172a1a3e227c4a98f5d53c386098b2ba6dc124d3c5c21cdc065bf3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 266, '2026-12-13T01:03:13.151914Z', '430ba45fe2b0ddbb', 'legal_read', '\x41adff48e811ebd8a1e136d3431be575673e6f82a2ed47147deff918c2f46f91', '\x01bda0fa383c80adf2020c925cf1cb65d5466a40fbb57a90d65ba599abe28995a6614aae88e9f4db4ee3321de25482ba210fad0f0325ddc771857ec2b38a0355b7', '08d839911561a5383641273188ab5c82', 200, 1, false, '\x3d3056fe8432ecc4', 62, '\x124c1861bb8b69be73a10bf757425649926e6fefc8bd58f18566f5b9463ac4ff', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 268, '2026-12-13T01:03:13.167386Z', '430ba45fe2b0ddbb', 'legal_versions', '\xb1ab5d21ccd4811e054b7f2f52340f17383bb24a278d585f5ab13b8a38f5f64e', '\x0154ac6cd6f5e6fe120ca53f5a6921b076d0186966b2978f8c316a92bc298b612fd9f1553bc544f276303a504db3af1db5f55da58e0b768fba5108c0f1d85db37b', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 63, '\x63af867a47a64e7a7a508c9355b1b2581260195363f7a9098082e5ff5b782ade', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 270, '2026-12-13T01:03:13.177969Z', '430ba45fe2b0ddbb', 'legal_read', '\xb1ab5d21ccd4811e054b7f2f52340f17383bb24a278d585f5ab13b8a38f5f64e', '\x013493ad2b0cdd9f7b7c138b0538d252271c07cd5f601fa82fa0c1776c2be19d2b94cf64dc95e5e0ac806257ca64eefa8535e6af1b5b2fe12e9373475b9831f2a9', 'ee899121560735f08f6874ea74a67537', 200, 1, false, '\x3d3056fe8432ecc4', 64, '\x9ee7d9e36e623c8bdf89401b8370b58851f9209f679f8f6b42409192d7aef831', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 272, '2026-12-13T01:03:13.190235Z', '430ba45fe2b0ddbb', 'legal_versions', '\xf324d94194f2c43af0b7aeb2d45c47ebd6693dd46b2504a5373a8a8d6d619945', '\x0161ef40c9bf62b353b2741337ce476a91a0f0dbd678e4d72da87d9ef6e670f0bbd125ef22363b50f989185a9910a74ed8ffa253e2f8af02491ca00a4ce3ef4472', NULL, 200, 1, false, '\x3d3056fe8432ecc4', 65, '\x52df23b446c4dcb2703775d2fc893662b6b2bcca8bb18fb77c45e2279a3ba8c2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 274, '2026-12-13T01:03:13.200817Z', '430ba45fe2b0ddbb', 'legal_read', '\xf324d94194f2c43af0b7aeb2d45c47ebd6693dd46b2504a5373a8a8d6d619945', '\x0190e63a6e0338fb2203a0239f59132c6d5b893632826d6cd1438590f417b0c7ffdc06d61c3f18743cfff937b0f6cb8e0e147ea3dda97f1888ac045be57135d816', '2336596f5064d6db5e6ca56c72dde76b', 200, 1, false, '\x3d3056fe8432ecc4', 66, '\xcf6bc3322e0cd1e25d145f65f83d6f952f3a2f6ff5a55af1835f3cb89d1fa561', NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x361f22f2249eed24380282b186197e02', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x361f22f2249eed24380282b186197e02', '\x4cfd6d0c85834875', 1, '\x01b5cd403746f65b4464dd07aded6ded2b90dc8cfbea3f74d9a2441611bb893a7121a78f5d7f08f7a0ee4703b7702a625e4dfacc02bc4562d4af940836');
INSERT INTO vcon.audit_key VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x3d3056fe8432ecc4', 1, '\x0115b149847de44171cd27a02b2ec9de587f6f92f1cbf518feb857a57f8a42be77f850ef893cda866a1340b2c5a738d27344e443415fd46ced0ceac6c8');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x361f22f2249eed24380282b186197e02', '\x439a79717fe1959b', 128);
INSERT INTO vcon.key_use VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xae53c32c6f44f6a9', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', 2, 1797123791222558000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', 4, 1797123791715371000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x4dbdeabbb44ae43d', 2, 1797123740478646000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x84c853d33225ae473c15e1a8d240610d', '\x361f22f2249eed24380282b186197e02', '\x015f9c78cf5f129caf5e8fecdfdbd992a9585ac626ff95c4f0ab6311ffc20ebbcc7730', 1797123779490421474);
INSERT INTO vcon.membership VALUES ('\x38b98b0c90aa367e462b837430a9c479', '\xadd9940968dd4cd4e3aa59372398f4a7', '\x0184bc90c8f72957836bbffbd1dabf51c0cc11c5b83d87f5e08e46f6caa64fd25999b891', 1797123781282718567);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x361f22f2249eed24380282b186197e02', '\x9fafcee88faee06008230e50c9630438', '2026-12-13', 12, 12, 7401, 1797123791200248025, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', '2026-12-13', 10, 10, 6237, 1797123791548378150, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xc6d343f7e33ddb67', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-13 01:02:12.611196+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-13 01:02:12.651953+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-13 01:02:12.658044+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-13 01:02:12.659172+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-13 01:02:12.661254+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-13 01:02:12.664271+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-13 01:02:12.664818+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-13 01:02:12.669226+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-13 01:02:12.671639+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-13 01:02:12.672111+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-13 01:02:12.673241+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-13 01:02:12.678178+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-13 01:02:12.684679+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-13 01:02:12.691016+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-13 01:02:12.694717+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-13 01:02:12.699893+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-13 01:02:12.701909+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-13 01:02:12.706423+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-13 01:02:12.728612+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-13 01:02:12.72931+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-13 01:02:12.729742+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '35c7a56c07b0491b4592a21e1c83db23');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x361f22f2249eed24380282b186197e02', '\x37a8cef8ec1e44cbb6db2cb2ed4895edff016b1d746fcb452e125e4f7970e05e', '\x012ce127cf38fcc1a04aeb2faa82d64e3ae496b841fc70044bec885fba3db705bbbb59c83b', NULL, NULL, 1797123740573200000, '\x439a79717fe1959b', '\x015868115415541cba8cec1c000f47fb1d53e8285de392897db2f26e6cdbff2ba69769c31cb3f56bbdfab4ca1a74c1b0cf0e0ab084a16d26c93beee073', NULL, 1797123740573200000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x73ff4be926041412c64e69e7d7bd19b4e37cfa8ebd35df8057e909140ed9059f', '\x0152abca60a35a44be583644be7de312c7a631de3b41963ceec71b8a2fea9f61d042de5ae8', '\x01d25b1d79bcad597a965224f438c218fbf685e6b1f18e4ba289e2da032cc2', NULL, 1797123756601850000, '\xae53c32c6f44f6a9', '\x0126d965b345f37a3bd4d7fa159a88028ce7ddaaf725c538202641a5bf66171f5c787e4ddfd5fc611a259c679d487db296d72296f0639d511ab7eacfa4', NULL, 1797123756601850000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x361f22f2249eed24380282b186197e02', '\x2c88b577831442b7');
INSERT INTO vcon.tenant_catalog VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x2c04e775d60160e4');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x361f22f2249eed24380282b186197e02', false);
INSERT INTO vcon.tenant_lock VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xea54b811ae595e20db3847c9cb0fa240621b5952b05b77331d5191e1c5a9b8ad', '\x01de226e2ceffc66028180add59ad1c5053a9d03a108a1cbdd4a08d2cbd975b022a4849e452ac505b72f53332f', 1797123784674041000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x84c853d33225ae473c15e1a8d240610d', '\x01d7e7b8142d73d04a085c717fe5cac3098e29927e64849e4c3951e900123cebb85609fa3b02d7f6730f46', NULL, NULL, 1797123775034607991, NULL);
INSERT INTO vcon.user_account VALUES ('\x38b98b0c90aa367e462b837430a9c479', '\x01a5cd62729ca9da9095e2c7e39570b51076a26c32a7a9786e8dfc9c343cfc0c3f093fb7a265ca757fa371a0', '\x31638d87a0da582f9230da21f3d1cb116ee6bacf904b3c26b2d0d2ff0318b801', '\x012ff39919d26ded1b8ecd8e68b01ada6a5500b10c8d6ab2d3b535c69e05fc483cbc40c4aab8744f91f9fd9783d3656dba2600815239eabacd98c258c1becc70', 1797123777240596180, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xec02c773e8d4673270ce3505a230a29fc210cb825f8e25a23356b2524df90135', '\x01affcc1a433ef8c9f6ec10c968730037be3e068d9085e08ede52cd7b57f705f452799c0f368a89ed9daf07fad', '\x2c866a037750e52ab63c9c833cbac5a6', NULL, 0, 1797123784066748000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xedb38b66c8cc1f646ca76c82912fc37cc9f7d7c4c0ebbef0240715fccc7862d4', '\x017eb4b0065bc9767366878be72b5bc3f1e18ee21ee1442699994f363a1e3b8dfdbf20986b673804ecc47dcb3b', '\xbecbb4248b6adbf286d7b38c0260e5af', NULL, 0, 1797123784100190000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\x96ccbe8fdd1b6890b091e988998a05dff68d343a2c3d54eded8a47ca9c602222', '\x014014e35ed51dee1aae12827bbe52e74e646879f77d34a9289e710d2571235d4bf6ab93792c83ea742fa3c414', '\x6abd1acd3c9c1e9168ac0a24f05857c0', NULL, 0, 1797123784139785000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\x448577e09e3fff5e0513549e1c58f810424487b7690b6db0f1480d96374abd6d', '\x01f9662ce14e332d9f54924d3b80227d014f74f3b2e9953d4c252555620963707e275a0251552da16fa9bc1319', '\x1296ed52ccccbd9eef980fbcef71fdce', NULL, 0, 1797123784193793000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xa5277267607b076b8821eaa7affd11e538b70de3c71c490895389590b70e6be3', '\x01c97fcccd580455e7851b53a80b1d13f253dd31c6d0d4cac6ed7ff20b2421dcb0afac87db4e70dd94ea13b363', '\x1b56faf14647cda5b9a84f60f343a1f4', NULL, 0, 1797123783838046000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xa7a8151b6e59881f5f21f7d0fbe17e155970fa18edc4d14a49306b22ae62a19e', '\x01f9bb881221d2a67603fb421a3fde4e4efe59406928b60f3c5a604a8ce2e30f98eda8109fcc515f45af4c5450', '\x1447dcb423d6b31488b1c15bef096ffb', NULL, 0, 1797123783879042000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xb40ce5c33651c51b14d0310230de8a2be4c58695b23f240388db2305d2b6887d', '\x01823a9a396ee6b23469b1d6f886906034a7e9d491138b7f7e4ea100285da9756d9020b0212aac1cd1afdaab3c', NULL, 1797123784270357747, 0, 1797123783911580000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\x2e8f040908f50609954d351b0567a4f1915fd4959caf4551cb58ffdbdd4a12aa', '\x01b054944ebb3f3b4d8b4cdffc46f01dbb58cd37a7b2b6eed87333c89026cfc855b8258b1daf32bc99771d600e', NULL, 1797123784288565103, 0, 1797123783943899000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xfec38e4323af86f5c4edfdd7ac104498084fd7a0141a8772d68f20fa71c57c70', '\x01ebabe38fe7915398d721c9fb805b59eaa2b3daaa9adb6923e7ab9440c9e1ac4d30548a725da197b9ae0cfb12', NULL, 1797123784311358563, 1, 1797123783988849000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\x38282839ee2b670695856d6af40cb83bc838d3bc3dd27020c3fa80b6cb61f0f2', '\x01c9ebe7946d2e33c0d92aa639deef67fd0961f9a28dd6db18fd8e2118badcda370b4ea1d24cd11967df789960', '\x4c412d6cb16b6af9b719e79c28288caa', NULL, 1, 1797123784027691000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x6b6b279d8d48120ae934dbcb87157153cb1d5a9c6e496d0452527ea5fbade52d', '\x01115d4573e4554717c87befd15a6b4f7552cd22e004cac238c13f725b8a6ecb69cdd7641eb4d949bbcce5ecf7', '\xb062f69e990751a1341f6e363fe938e9', NULL, 0, 1797123784473315000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xbaacad909797edcb609fe175a7ff59af6f153b2a4447abb7944d2d94551c3be5', '\x01ce0062c967c2ee61c288a5439c4062ae3598ceb7bacd99d86939551d821691554919bc0b72d1fced1278676b', '\x5046406ef4e1f140bd45547290d75e7e', NULL, 0, 1797123784490452000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xfa9587d933a01f078c00f348d0ba00cc94b5c0a47d2cfc2ace86b17bc65f745c', '\x011812fae168e4195dd2783949a16a594c68ff1312f3be97fd903ae566c1607dc13cc1fc8a5d1dd1883e2ecff8', '\x2b12de93f68b4b9d7c3a1fcb3bf8077d', NULL, 0, 1797123784516327000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x9d5a9df51a13c3a127f6422999b24ca2acdb92e6d3e54c04442caef0b29964ba', '\x01698b490088b81baf4804daf43d324ea51e8c9b294f71ffdbe1571b3fc10bb635e6000a812e0a7b18eefe0f88', '\xc27a41e2ca4c7648325e8e18c156b56c', NULL, 0, 1797123784541670000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x093579aa30859d80d9466c546f7b77101871fd539fdf029a4033712446b3e890', '\x019720dc609cc6c44ec3b63046d7d68928bac8dc6ae564b97a67af15160c70a9570581f0129aeb871baa0ba2fb', '\xb78db19375df7e4c22e2754b1f8c8bd9', NULL, 0, 1797123784591638000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x418ec45eae2327e1e9262db6d71b876cb7c9bc593ff214a432911de6ff845ea5', '\x0128016f034bbfd528c26fbe200714ce8869fbbe6b86165688969b95188527d0042458fbbaf240dd84dcf3f9fb', '\x08d839911561a5383641273188ab5c82', NULL, 0, 1797123784633009000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x969f1f5786277d227f8fc1c9b5f1339965b6b4e0d4ad6f167c195a13d8a0897f', '\x010dc56492f47b79b7a41162c62216be1db7814d90578cc77721025c2ff7b925e59dffb22a0942d522bd48bdcb', '\xf25ba6773fc75a581f6ac6c9347d85d1', NULL, 0, 1797123784356964000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xd40abd020ec85df5918dd913c590372e8dca8c7d4274cc50c645ad47d55f9493', '\x01243c9276b5e048840ea9f566d9d159decf3acd9508ffdabd57d80cd5a84e40a2f5d96e558a2fa2b59dc122c3', NULL, 1797123784772342587, 1, 1797123784418661000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x1e858060244cd86e67491db4e6d200f0718595664803ebaa2dfef70911d0a06b', '\x012a48db8225cb8d5787a18cf3933e360062de265753f383f020d9827ac73e1db51e88a8b8a4153c934414edcd', '\xc23f2a083d59c232c08c3448d61b69f9', NULL, 1, 1797123784451103000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\xf42c372ab5e2490defef32333a064980cf373e295c10804886ae94fbc2a5abec', '\x01705465c113b2324baf57db5bccbc525c585295d84b48660e2aa6aceb26f2354430edbdb4032d6a5d2eca8f08', '\xeb594e24d6875fd972086c2857d88493', NULL, 0, 1797123792518684000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x361f22f2249eed24380282b186197e02', '\x594f7c49e2e6f959de895a3debda9b65f82f15d0c9aa59ff7b4ac5198305b9d5', '\x013ec2c272829fc700df89e8e2dd95a2f19dc251bb0367e5e89624944331e8bb103f24ad96b38a24c550a87f7e', '\x0d0aa2e253331fcf7e1dd21c11cd2adc', NULL, 0, 1797123792547362000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x651f89b4d45d12d97fd76d1eb9e75674f406f599798475c7681dd103a54f6775', '\x01b0b5addb891278c22a80ff29442c019f6ff4cb6921e181b064eb583a1ef0b3f8362e973cd00e55f38329af04', '\xee899121560735f08f6874ea74a67537', NULL, 0, 1797123792572116000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xf80731839a243f69dc3fac1db6473e1d47e36c634104dccbc39a28736c88fad6', '\x01d7514c0e35827cab3a3118fce04a7532011ecbe895506aa1ad0b8f91703cefa12aa2e868a81329deda75566c', '\x2336596f5064d6db5e6ca56c72dde76b', NULL, 0, 1797123792590777000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xba211ba7f15ee5ba7cf206b91d3ecfe3', '\xd40abd020ec85df5918dd913c590372e8dca8c7d4274cc50c645ad47d55f9493', '\x018effef18046e1759e86a1e69e9c32205da9bc7ca64f52c5099a38377c3d4c0b166687e2a', '\x01bc0a3d3ee4dc3c5392663e9a6c8fff5dfb5f56e359a499e9b76a3b1f6d', '\x01d40aff5938b1b5268e3f2390e71509bb982cb75cce764b7536e6b1f622fb08adc0dd8d65', 1797123784418661000, 1797123784772342587, '\xae53c32c6f44f6a9', '\x01e8acc3a013ba444f410056f1a4b85c5fca04f371def129c9ae05fd94060ff7b34b1eacafd0724e60c3c7c50a07bf55ae211c386c4ac0c83aa79af80f', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x081acaa24b6ce1feb699435ae7c279be', '\x1e858060244cd86e67491db4e6d200f0718595664803ebaa2dfef70911d0a06b', '\x014604bdc5563598eadb01bcb91aa38818e7f2302d417adee4f78d3e76ff45d80f0cc17351', '\x018861ce32f916934d816d9e9853b4dcb67a17329d57e52199618d2079e4', '\x0185470df4d9b2b5884791e88830f310a4f563cb0e65e05f9e09d9b98ec6119c58b3b31007', 1797123784451103000, 1797123784812846000, '\xae53c32c6f44f6a9', '\x01c912be410114adc3c9df56d1f83694a5af2c6c82375258a013bf83753fb4f89ac1b041c1dc1733cbde8fd3876ae18768ca7544aebbda8bec8efb65b8', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xb062f69e990751a1341f6e363fe938e9', '\x6b6b279d8d48120ae934dbcb87157153cb1d5a9c6e496d0452527ea5fbade52d', '\x01af3a801fdde0715b7ac609e4616539db026fd66b9717d258f7829d1605652be886b7729a', '\x01e38498d2fa7f2946b1e2348f9bb78d0a5d782d40c40549195394ef3b87', '\x01e7433a2e844117aa2e552f59d6ebac7ac41832a324009e6e418e3e995472ab78603c1111', 1797123784473315000, NULL, '\xae53c32c6f44f6a9', '\x01d3bbc3caa15ec912120bd7d013a53e2e5b6cad880a736754ae376a22b1b6374bba392b45c598288b643b684cd2aa2ab89ebc21f5d8bf4c05306d7a55', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x5046406ef4e1f140bd45547290d75e7e', '\xbaacad909797edcb609fe175a7ff59af6f153b2a4447abb7944d2d94551c3be5', '\x019b1479d1f40401db42c616d9c4347dae8d1a9922e7bf6de5b32f4b0ff5e30053c7357540', '\x01f5a8891a6722102438d175b87dd1770fc23ee66d76b9a55e7994a59ecd', '\x01430db1d02e33b79304c7f51505d58b8368f201f3b36d8cdc22e0509cfa97b2b38daf0994', 1797123784490452000, NULL, '\xae53c32c6f44f6a9', '\x01bf0cbe2a18322795365a881d369259f734d019cf0c30a64bedb35e56ffa04cdd389d3c84bce13678c3f8b6390d7a3d8c589fae9ab2a72e6bb1f7947b', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x2b12de93f68b4b9d7c3a1fcb3bf8077d', '\xfa9587d933a01f078c00f348d0ba00cc94b5c0a47d2cfc2ace86b17bc65f745c', '\x01fad287d5e0a7936c3e902c43f70aacae6d847dff4d282fd14819410a00896ac4db5cc0e1', '\x01e2428d77bb43801524b1c8be3723594bfe700a177eda6d690efc3728fd', '\x0186fe04fd9865ab3edd916d278970a34f62689cec3f3e25fc4e338c6742562f6eeb629803', 1797123784516327000, NULL, '\xae53c32c6f44f6a9', '\x0107cfb3d35bbea19970157a5e04eb250cb8fa3577cfafef7aa890d69ff8ab7adb43ac96e26af2b9a01b6c8ca85749e6ef59183fa4b021fd67903ac7fb', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x67bf8c0901c17e03f2a70b7c2e39e127', '\xa7a8151b6e59881f5f21f7d0fbe17e155970fa18edc4d14a49306b22ae62a19e', '\x01660090cbf11556600b30353b475508b9e622000a45164b05c8b150965ec5297ffab3af0e', '\x012d286070a4ab18101fe314976e4327015d167d7eba614f74d63013f2b3', '\x012464c029581f4d5888c99dea51052e89115d7f12739554e59b5deca5bd2c7c37bbc8c5ff', 1797123783879042000, 1797123784256730000, '\x439a79717fe1959b', '\x01a2f2faccfab53507d5cec517ec12e40547c036fb2dd4e2553b76d17dd9d716c2bf08ed14a642d8b34bd3d08edcf5499da5888d80c2e43cc170281e64', '\x9fafcee88faee06008230e50c9630438', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\xe84e8f4a2e288e7b96ea41588121cd5e', '\xa5277267607b076b8821eaa7affd11e538b70de3c71c490895389590b70e6be3', '\x01ae2e162aa99a69b9f0dd4b5b6d7d0f3fa5068aac8a5b3d8347a08cc5876615a8e533070d', '\x018d7952ea68be800d772a9400335ff73e1953a41055db0ede2c7ed47199', '\x013996ef8715563bca94757dd59b3c2f31198828fcd905842f23dfcc98c2f50485effe026e', 1797123783838046000, 1797123784224400000, '\x439a79717fe1959b', '\x018b0bbc4c5f6c12c51d6e0a0ad3ba55dc55339440f2d5ec0df1b4b929af25212b052d86d22ca977087d1f7e14b7de4dc044de33428cd3cb011eae1cd2', '\x9fafcee88faee06008230e50c9630438', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x2b8653059bff319d331df0497c141f4b', '\xb40ce5c33651c51b14d0310230de8a2be4c58695b23f240388db2305d2b6887d', '\x01512c4f1700c2b92e2f5cde11a4383dbe904f47b822caa693ae45a8c802209c05d89ced0e', '\x019e96155a4c21c92963ce5b1a6e4274c7b269add5ce8610c68e93d00478', '\x015f1040eb239d01c26ad3fdfbad44a2fc633bd87e57cfcb2c00eab2bac561509695a2f576', 1797123783911580000, 1797123784270357747, '\x439a79717fe1959b', '\x013067ee02937c4362c04aa6093bfedf2d75950e84ad0318a53839433b01170f50b6ca6f6b31d842690e0b6a6c08af03e9f02a8d0b412cdf6899f71284', '\x9fafcee88faee06008230e50c9630438', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\xc420784976cf056a608d045e490719e3', '\x2e8f040908f50609954d351b0567a4f1915fd4959caf4551cb58ffdbdd4a12aa', '\x01d4bd70d65cb99a3a9a942751500c3a190d1110e81f0bb59db40d8bd9dcb8838e3744cd4e', '\x018edc6e0cae3d201a71e3e7b6f0403e3b6ca6cdd892e5c9117ae182662b', '\x0165bd01462b196a21e62ab483e0e19f9e369cbe838c49a728bf46c5cedf598bd51ae2bc34', 1797123783943899000, 1797123784288565103, '\x439a79717fe1959b', '\x01970ee949a24b9ddb44ea1add324d77d9dfb3875da38f6d3c75d009be4494a5d8deeb6086c77a69a9ab516228afd333bac33355706befe74ff410853d', '\x9fafcee88faee06008230e50c9630438', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xc27a41e2ca4c7648325e8e18c156b56c', '\x9d5a9df51a13c3a127f6422999b24ca2acdb92e6d3e54c04442caef0b29964ba', '\x0184bf6bb5030b4d5037acf23cfea8a55f9ab93e2bafe9cced459e907cab4ecb14870a05c4', '\x01fa8ef23257efcd777d74e9ed2c5c1a31c49904dcab8cd83d912bacae2c', '\x01cc385acf1ad7fe637f42ec8798dcbb441fa81a9fe24deb32f42723a11d44c4eb2e4f179c', 1797123784541670000, NULL, '\xae53c32c6f44f6a9', '\x01a376029ac02bf7b646b4b3c281da4ae0bd5d4f35381f8fad82efa7af3493ffd604ec95d621f6a26153a5bb6e922e078c3960c296466a5bdc7962e19b', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xb78db19375df7e4c22e2754b1f8c8bd9', '\x093579aa30859d80d9466c546f7b77101871fd539fdf029a4033712446b3e890', '\x01a15e87787ac983c1e1dc18b8b752a77cca18063ab0a8a90da88c1a210bcd85546a7daf49', '\x0134ade7581525089bfe6aea0a358ab7b0ceea33f3e62015560d76928d75', '\x015555bde81c5f325b40ba7e7f7a6b982ae1f8c0e7396d8f201e8744b7e3f1e9a8aa8011ea', 1797123784591638000, NULL, '\xae53c32c6f44f6a9', '\x01886b187e4747d9ea7a6d8f22b65875a55adbb445ca6a737a4855c61df694ec807ea0363b00092b209734e824a022f233e076cbeb61c2c01dbc6baba4', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x08d839911561a5383641273188ab5c82', '\x418ec45eae2327e1e9262db6d71b876cb7c9bc593ff214a432911de6ff845ea5', '\x016030231ba6932d18b07eb6203036655ef9a3300cf011517d14dc766f1dea15b6b85d08ac', '\x01d5f3bae986d2868bf97c4263fd92eebf8d3882e7d001ff5d34616c7004', '\x013c59376dcf48bd8b593610c21a9410f95e2687484373b99ce4f612fece2fd0884662e87f', 1797123784633009000, NULL, '\xae53c32c6f44f6a9', '\x0129a89d24e52d3eb80e85ef3903aa92d486e823e0bb391f789d1771eac62db76f0349a95268bb5e3c4446cf3e57471bce99a67e83bf9f887807396b27', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xf25ba6773fc75a581f6ac6c9347d85d1', '\x969f1f5786277d227f8fc1c9b5f1339965b6b4e0d4ad6f167c195a13d8a0897f', '\x01a54759888f78e90ad6133c5b617d452a7818426e722e82c828b74cd5b4c04987ecc4337b', '\x01bf178aaa806273bbb4e8ea13f715a13ed396933682be60de6e454e22db', '\x011498968612cd528648967c8d31a27c103284b43454a27834a93447d51929bf1eb6c59a08', 1797123784653314000, NULL, '\xae53c32c6f44f6a9', '\x01597ff5fb21c31173673cf7d919be716164562e1b88f50dd2ed9d58b192087ccad208f6c721fa4f0122f8cd59060534785181da57a2ed89ab551ba55b', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xc23f2a083d59c232c08c3448d61b69f9', '\x1e858060244cd86e67491db4e6d200f0718595664803ebaa2dfef70911d0a06b', '\x0155227740d04edb80642b40161ce4440db99d920f4a646720f387b3898f9b7145de03a53c', '\x0181bd5b9ee3e7231b061b481ea0d01b5a2e96498b032ed544f00c184321', '\x01a0803efc29ae26c9a0588088f2f6dc91c4729adeb107d25464ac4ac29c3bb6016361852e', 1797123784812846000, NULL, '\xae53c32c6f44f6a9', '\x019f784bc208d6e775a09b65c1cd5b3813beb8e7f2d6ca49368d31f087fa02d28be7b219f5eb6ca840fc345453c294a4dc728bf77841d16ab9832191ce', '\x3696f6dae4b4b3b2a5a1bfe2e719a871', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x06830675bc0f9c663b118cd8b598a6d3', '\xfec38e4323af86f5c4edfdd7ac104498084fd7a0141a8772d68f20fa71c57c70', '\x012c733e34fb740151d09fb38a1755f0b348501d1b4bcdecba833e77013b89ad11bf3a09d3', '\x01a9bdc98865d3aa6721663f8418f486a74791f01dd7b30bb21ba4e8f010', '\x018085ff940b6be2337dd64dda861a9346be4d9e346803eea3ef15d3ab49845cfcbf9874cf', 1797123783988849000, 1797123784311358563, '\x439a79717fe1959b', '\x015943bcb28b9e3144874d01d6a201a88f1b2fab5339fde17d003ee73746d10d5c25b7e1a042087b3ac9b813efbab7d754cb4d7a06e1f92b03b891d1c1', '\x9fafcee88faee06008230e50c9630438', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x4c412d6cb16b6af9b719e79c28288caa', '\x38282839ee2b670695856d6af40cb83bc838d3bc3dd27020c3fa80b6cb61f0f2', '\x01e37dd7c2666c9657c63ed0540e11d18ec86ebd9b98138f0fbea242f46369ca8d1c8d9b80', '\x015df904146bed92fa065193f35fbbe69977b4a019f91be4c685e39c5389', '\x01807f67040d85927bf9a66c03e5dffc88e29a69aa89cea05ceb53e421cd037f204e9d9b41', 1797123784027691000, NULL, '\x439a79717fe1959b', '\x01be4f85ee82fbe245c2aed8e4aa1b69ff1a31b548bee2c5733e897545e20994ebb34863d5821d424f6d012df7ad8a35f62cf062fc167333683a9abb48', '\x9fafcee88faee06008230e50c9630438', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x2c866a037750e52ab63c9c833cbac5a6', '\xec02c773e8d4673270ce3505a230a29fc210cb825f8e25a23356b2524df90135', '\x018e5d837bac0935cdda37bdcb31d6f9abd36064b40a807e1013589dd3952431afbce3c444', '\x014f7986d9bbaa773fde4f97200fd7b08b440f5df59152eef786a9efedde', '\x01b862c80568e3c59067aa2599f746a17aac527a64fa0cbaf506ff635a9fb6a8322e383140', 1797123784066748000, NULL, '\x439a79717fe1959b', '\x0127d15d2e813ab04142f9182f1d79085d5fd9497acf61f7865a3d00673d2371a29ee628c3219083b965b8dff2fda911f10581ea9019004bcca1db29b1', '\x9fafcee88faee06008230e50c9630438', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\xbecbb4248b6adbf286d7b38c0260e5af', '\xedb38b66c8cc1f646ca76c82912fc37cc9f7d7c4c0ebbef0240715fccc7862d4', '\x01164978fb770a5c7354ad016a1a9bc4a7b41cd1b36b95e7943582df3247795e42c5c019ab', '\x016bcfeb465d75fcbb78468225745a07d359433e3bbaef0a9efdd3c19e9e', '\x0133a214a140d5440b39cf22b4a5171bf8a2fbb39e4fb2655e5cb5dbfc20eaf2cad69b2042', 1797123784100190000, NULL, '\x439a79717fe1959b', '\x01034b9b71dd8a88533b3943c205679be78810ce72c0771136fb8c673f6ae9e2e73c2ffa0f719e04b2173d97b368e8be4ed654f42e26e05ad81f20c47b', '\x9fafcee88faee06008230e50c9630438', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x6abd1acd3c9c1e9168ac0a24f05857c0', '\x96ccbe8fdd1b6890b091e988998a05dff68d343a2c3d54eded8a47ca9c602222', '\x01016b23d724512621ffe1c7849e3721755c40b439682de507dc435d5c6e8bffe12409b98a', '\x01291da6dad1712979ef48537a78512a63257021266b39be8b894ff66f36', '\x01cf54da93d48d539798cd6dc5490c59815b88e185618a4ffb628164ed7d934f56d514d22e', 1797123784139785000, NULL, '\x439a79717fe1959b', '\x012fce0fa8e15ef5715dbcf28d5d50808b70a29a9fa130488227efef1b70004474e0a0fb249a43036026b6a778d7dc5d656f00b20e9391fd8709f4a9df', '\x9fafcee88faee06008230e50c9630438', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x1296ed52ccccbd9eef980fbcef71fdce', '\x448577e09e3fff5e0513549e1c58f810424487b7690b6db0f1480d96374abd6d', '\x01d5925bd8dd569355f9df0010de8608670ae00e387cd2eb3173811a5e5568d01ac1af828d', '\x01795e56c0c380e6fc0a69b17d4274f786276be0dcaa29e874133eaec4f4', '\x01b78343beb093018ab486b532079e148176cc8f5db49f430c283fab47335100f2871a7bc6', 1797123784193793000, NULL, '\x439a79717fe1959b', '\x01022fa6f16267acc2ca90d3270eb94f24dbd79feeafde8a8ac7411f44d46a6f7b8fd99c331c9d0e325dade9c045d43739a917761f3300c4f252d17404', '\x9fafcee88faee06008230e50c9630438', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x1b56faf14647cda5b9a84f60f343a1f4', '\xa5277267607b076b8821eaa7affd11e538b70de3c71c490895389590b70e6be3', '\x0162c04bcdb0fdf5ebd35011c5c29e5f0701619b6994d714dfb26e45fb2bf397856d0daddb', '\x019843203c9c9ab8d855b159f38729011ea94efb6d6cc1f78d9bb27f55dc', '\x01011c1c542bcb0ee2d1c43585315c8642bc8f978dcbbedb5abe68319c0015752fe9732129', 1797123784224400000, NULL, '\x439a79717fe1959b', '\x012fe31ee19d5449170ce281903b51d88292c53452e91eba43fce9ce1f7e63f26b33f1d428bdc3d25a2663d2e53dc5f2200df3678ff012a432268c8ff8', '\x9fafcee88faee06008230e50c9630438', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x1447dcb423d6b31488b1c15bef096ffb', '\xa7a8151b6e59881f5f21f7d0fbe17e155970fa18edc4d14a49306b22ae62a19e', '\x01efab535100f5e21e2bbdf9b3b559c0412ad702a03b2acca685f32182fe016cce96f46695', '\x0157b3610b8c99a78f577a676d0517487a2864fcbffecddbd7446320b420', '\x010be7a8d49e8a8dee03db46630e32dbcfa3159b2026d6453b79040343c9eca9c379afb5b9', 1797123784256730000, NULL, '\x439a79717fe1959b', '\x01209db0f6cb328574286953d0e61fdac51126f28f74acba66182c34997632b93ebedd27e22f31100b498e66a8ff0839544fce5cf9f9a702e1a007237e', '\x9fafcee88faee06008230e50c9630438', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\xeb594e24d6875fd972086c2857d88493', '\xf42c372ab5e2490defef32333a064980cf373e295c10804886ae94fbc2a5abec', '\x019b87afc985d202a35d6d8a7bc5eaf2b8b36d457675251a035f15388181188eee2be28741', '\x01b36288a37a62fb9e0b511cceda34ad0a0964473081e520bae1aa2abc9e', '\x0198554c90fd21a74d67a727071003053e44bd85c7767bc6775450b8b333c07f41a1091ac3', 1797123792518684000, NULL, '\x439a79717fe1959b', '\x011edcec792ee22ff3dde061f964e9f8652500102652feab2aec4d6a00ca7c1bf801b461291b8e8b5c5c431577ec1cf8391d8d11775ea455990e0d1253', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x361f22f2249eed24380282b186197e02', '\x0d0aa2e253331fcf7e1dd21c11cd2adc', '\x594f7c49e2e6f959de895a3debda9b65f82f15d0c9aa59ff7b4ac5198305b9d5', '\x0167bf1b56af67ddef1e374aa78fcba85640bd5fbdd720949062befaf0b7192905699a03a2', '\x0145981f31a5c8d4843f585c875de73754b28806c23c1f143e6693e0ba22', '\x0176861c1435fb7354b95441fb61ee29fc6f0b9841e5933f63b799bea06378bf23d530aee2', 1797123792547362000, NULL, '\x439a79717fe1959b', '\x01b1f1a5e1c7308c80950ddd581dc1c7a3ea22640df63a363d23f0ceaad7e1ddef8ab74919f174a7b87e8ad34587b2281abc9e4951e26d9c74c7f0508b', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\xee899121560735f08f6874ea74a67537', '\x651f89b4d45d12d97fd76d1eb9e75674f406f599798475c7681dd103a54f6775', '\x012f5715deece7168322366da267ec778c066ea7e1c0b26cb987e1f0615489869121e3fc9e', '\x01db46d8a0aeb69b37cbf318117892b6d08f5cc6ae7d96fcb429895538ba', '\x01208815b517ea5663d9a95d22785644e99fd263fb06e2170cf8e9cf834308a13f686948b2', 1797123792572116000, NULL, '\xae53c32c6f44f6a9', '\x0137c17f4a97fdc52371b55b4c42a1aba86f97828c31c8a4c614f001d1a4164ce4ba71bfd07ebd60993f4a406fdade11cbf29bdb8a29c4ce96c7fc0034', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xadd9940968dd4cd4e3aa59372398f4a7', '\x2336596f5064d6db5e6ca56c72dde76b', '\xf80731839a243f69dc3fac1db6473e1d47e36c634104dccbc39a28736c88fad6', '\x018725c190c4ad739b8ea91f2350388d3e00725a905cc58b73a3f518fdd69233abef24c5e9', '\x01f947f7f36198389eb6221c03432d875431996f9b0854de04babfec3c97', '\x010ea9c155bd519d4fbf7190667d2f334a8d4cf2e68d1175c2f53183c0948cee283a2161bc', 1797123792590777000, NULL, '\xae53c32c6f44f6a9', '\x01bd7fb48a209f98429c234dc03bb6cd03abec93f874683a299c3cb1b6d4f8edd91ced96fc88d6236030f2c7fe6f30993deee3fde5006c8080652d70bd', NULL, NULL, NULL, 56);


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


