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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-12T04:56:15.175294Z', 'cli', 'tenant_create', '\xde248404818ff213f2440197c7defe5b3ca56aacdc3d224e2f26e9679dd69cde', '\x0128aaef3205debbe587135ac097ccae9277e89680f616d117c9bb7b6e5213cd204ed76a6d89d4b582f11b4d9cf7ddc6a6b8d947c6ab21df1dd705d811', NULL, 201, 1, false, '\x92adb83235a08883', 0, '\xdca6aa4b8b426886c6d953da578eb5148f83b827fd5842ce6ebdbcefd6914969', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-12T04:56:16.59768Z', 'cli', 'key_create', '\x53cd85076e64ac0e73bb472c5cfd7ab07db1ad84c567edba3478959f3fa4ae21', '\x01b67914f9a2c1c1ec6b3681f590c4c0ae35b94b22db987ab939bcca5ec87a30dbe9491e5e0fdc9730d51466b8', NULL, 201, 1, false, '\x92adb83235a08883', 1, '\xe7a53ff708064e6d0d5c08eada05d3e8b71425bdeff48cf02656e5d2b661aafa', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-12T04:56:18.157069Z', 'cli', 'key_create', '\x7779e3a744aef13ead4cfd54e8ac505ae235871ffa3dd01ceb9c50ab5e320a0c', '\x01d5c76943967d3a577f1332b2fa8986a98d9ed270d7bb062716f6d48eb5605505cbdbf2acadd20814e91b4923', NULL, 201, 1, false, '\x92adb83235a08883', 2, '\x6af59e63baf913f621796a75d2b1a074f802d61fd676e611d3c6c0456a9b3c49', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-12T04:56:19.644264Z', 'cli', 'tenant_create', '\xce38b0cda55e815bb1189b761fabceee2a927ba4b06ee0880da99d42e42424f6', '\x01596e55f2a7e33d3380eeb269b8e1c05318c7c9c19dca07537ac4ace7ef18a5e520992616d8766b20f39c1528d330235f15998937a64e3f342cb6f613', NULL, 201, 1, false, '\x92adb83235a08883', 3, '\xf6294487575c25417729cd717f00f5bb4123522841647a7b1e9799a00356ba72', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-12T04:56:21.365727Z', 'cli', 'key_create', '\x996334d08b9b2f1a58c1584e20178eb9d37636ff1de8970e82158f4bce5b66ca', '\x01f7bf5ef9e892cd6c6623d1261b97eca443b9cf87977d436b6990351feb6a495fe3fc5663714db57eea8a3a81', NULL, 201, 1, false, '\x92adb83235a08883', 4, '\x936d14e184f890c4ec73dbdd3683d2b15eb202a3d867d9bc076bb39112663128', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-12T04:56:23.193119Z', 'cli', 'key_create', '\xce7e923808e3f3b71f5b4b6a03c7d490250ea64f27002a45dc81943b1785a1f1', '\x0113287862ed290ecce268211bd509fbe8a2f84bf3306594b964292d35fdb3011265bea9c2a784de948790567c', NULL, 201, 1, false, '\x92adb83235a08883', 5, '\x8b566b0fa8a83d00112a1f3e297762f929d63dcf65137945fad42ec46425ad72', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-12T04:56:25.000044Z', 'cli', 'key_create', '\x6de24d70c04349627c4002167275fa4f4917e0bc10ac0bbf9aa6c6f50c103c2f', '\x014eb0b0d14120849d184c3ec4675871517977d3f7bf6f306ce1681ef3538e36ece0d0c2087760133a2f764783', NULL, 201, 1, false, '\x92adb83235a08883', 6, '\xabb3af638eb4be167b0caf38705927a47cd88f6d3d1a7e56b7f5837ffdf3c32b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-12T04:56:27.692301Z', 'cli', 'user_add', '\x26e791cfde4e15e21a64509da3b0957d4b28d0520573ff88833ab16943393740', '\x01c2b4a8a270cb4c39e40d9896e6e1bfa81113fea0d2f79b1f850b121916c909716613b4634a2f797379a39a1a0ee058d0190c61c0e9708e19578f22b3', NULL, 201, 1, false, '\x92adb83235a08883', 7, '\x2fffc33147f507b576407a259d64e7bb0286324b11752bda6c16bbf2db8f3224', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-12T04:56:29.426835Z', 'cli', 'user_add', '\x7b3cfa303fcfc1fd90628fcd87b67b6fa5904b3634de947171f9eec8f21ba480', '\x0176e07546636ffc00a7fd68537acdd867f7281016b2a0641996369566e8f1f7a8522d4323dfcd3b5b333a34002b9ba40a9659bb572c461444aa5a780a', NULL, 201, 1, false, '\x92adb83235a08883', 8, '\x7b484381ce3c78377b4063b5d31003021a74eadcde01e5145b4392607cc99e5d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-12T04:56:30.979166Z', 'cli', 'membership_grant', '\x29d0644338601c42845a8ec1ae097216fa0003ccfcf783e3ae89417dd21e0b0e', '\x011babd47c022ac640fa63978246a5c061fc523b8fd7cdd5d3bdb1917119c613ae8702113d280934669e7b61bf1b07c27d8ce42ae9dafc0733ce2c929111e0a37632b3bd6d574843110cfb46b85dc5c27c80ecf11807d583055978467a28a275f394183635', NULL, 200, 1, false, '\x92adb83235a08883', 9, '\x492193274e9843e0dfc52647c17474de8a22956e544e3eb675254e61ef7852f3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-12T04:56:32.576843Z', 'cli', 'membership_grant', '\x972d31410b8138bbdb95703aa91675c5037461a46be2dd78deb3351e7b860794', '\x01b5a08090da9be50f5d16c7eee5fd1bf2f5bf66e41352a07298f1b85194852998c43ddee922972ca3892bf9930515df0b0e5cdc81491e11f7c1c01b25e269b886a21d43d33b0005d0d87ae95504f8082f0ca837b4661538782caa4762a8bce4a2d4be257efc', NULL, 200, 1, false, '\x92adb83235a08883', 10, '\x92f486f0138d34ceb3a5685413dcc83ced4168cd33e27549eb97efe0ff7dac9c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-12T04:56:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x92adb83235a08883', 11, '\x491b4f1b157c02d844b5cb1553d76457f4e51a4adba4d696f23093436792a40a', NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x92adb83235a08883', 1, '\x01cd17edd3b8aa67e7ee7d6cd72791e54550b94b4e0a346cf71c51654adc37efb012a3583a693fd0b2ba36a52f200cd51d7ace3af73402ed000ed49dff');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x556ce91674991db2', '\x201090c42b4fb57313b0f32f01a65d75', '\x754c204867f9cf5425092e4503d504eb31e78c2b09fb06619b3dc3c6ae344623', '\x01ac8b563764b9b9db419911f5320dc3ffb53916cbe82f6512185f7fc66502b5ed', '\x0124391848320d9d04a2d769b113be631b82903273f981ff2751401d60a1f9175fdecb1d3c2660b41d4ce4d0', 1797051378157069000, NULL, 1804827378000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x60cf2579f14a9318', '\x86224c3521d3068c0c5a0ec7fcc22101', '\x416d4342b1daf56020f98b59f1785439af6f5437f7bae913212ff52e84127777', '\x019c32288b2f080b45d5c9fbe5fc772f700390f112ebc4dcc5781ddfca1f8b5899', '\x01bf8eb3c27b368e81ffdb9a8c4ea2211911c674ef874c2c9a3dee5b8f55c5b72841ac7a43fdb7645c5e47a3', 1797051383193119000, NULL, 1804827383000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xa55fbeac403b1ad5', NULL, '\x48677476d3c359e65d4c92f57a0150f79570e8c0c0a8b3ea77e82b59fa08b42d', '\x01f42a6145f051adb1c391fd1adeb3a0e0415412451013b70ae2111b356bd5a55769', '\x0186af40cfe01a0d1a8ab4ec2f4537880a7481690b3666ec779717add654c92e', 1797051385000044000, NULL, 1804827385000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x150a1d0ad0cb97fc', '\x201090c42b4fb57313b0f32f01a65d75', '\x6a7097a5dc8a2c85c04a07754f02ea6721ac40e2007ccc79aa30518519431abe', '\x013c960f79773e1e52dbfbae68db494a27fff75aadcde043d77ddd18e35c5c442d20be62e31f13e8cb16a718c123ebb535c6a048577e3f9585f9', '\x011521bafce8e1c69c2d885a94c94da5738afd7af124035391bb9c5a8aedcdc99b13e2f34886d09e146cd525833e', 1797051376597680000, NULL, 1804827376000000000, 1797051360000000000);
INSERT INTO vcon.api_key VALUES ('\x4be089ea0c998926', '\x86224c3521d3068c0c5a0ec7fcc22101', '\x7297dbe236dec9abb70b38b2fd370fdd525e117d17df2d453af16f583cb1bc89', '\x016ab66091cf2c2b231eaddab7e088f988090864991c63f8f8194b736d5f7dda35d651893b8f57fc634b3ea5f20ab02e17ddb8476c24f40af570', '\x0146fdcd582512f2a0b043a21a94416e1441a5f4cc8660656e32ec2b7b643dbc38bb6206de544061fdfb82c64ff8', 1797051381365727000, NULL, 1804827381000000000, 1797051360000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 2, '2026-12-12T04:56:16.604596Z', 'cli', 'key_create', '\x32702ed7cdae3b5a1ad67a14453872a4a3c944947478275486ffb3c4000a8648', '\x018c601075f4c43e87ca515a70c979615caafa3774539efa791ef9191d8ccf5ad721eb61e79e29f1d3f2c1f452', NULL, 201, 1, false, '\xb48a105226af864b', 0, '\x8d240694581cd9676fe9d9e946af6473e45a54d8693fe8b52b1092e8ec3f729e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 4, '2026-12-12T04:56:18.163645Z', 'cli', 'key_create', '\x88116983be62543cabb5116c80d0be3ccee3258c4c53e0f3dd5e8d1021fc0249', '\x019ec29d2169f5619e1c2315dec39379516af3fd3abad733578d4e33b0a3d198babb18fbb320aa59493d6f87da', NULL, 201, 1, false, '\xb48a105226af864b', 1, '\xcfd56d3ce48f77134c332d5ab86751f72a2e215aadfd6cac13c58e30703f2840', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 6, '2026-12-12T04:56:21.375581Z', 'cli', 'key_create', '\xc53b2041c6e5d30391264bcb19d3c1da6f3aa46928cac4fcef88a2c19f4752e0', '\x0129209269a6a0b246b8c627e7d8776d9b077050f01cef6cb75f48a9375253308390dc4e3200db9dc08b10f634', NULL, 201, 1, false, '\xa1188ffac78017d9', 0, '\x7737a8e07cfd354b09fa2fb50c2bdececd2b08ab1e87dc0df614696062dadf86', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 8, '2026-12-12T04:56:23.206061Z', 'cli', 'key_create', '\xe0f9a8cfaeb7c4469f86e02723f8367ef2108c0ec2d138fb3309768683179338', '\x01d8d2de362559e87d171b791126cfe276f4cdee5cd5fe1181d7c8b80693312be96ed43bbae6af3e384344c12d', NULL, 201, 1, false, '\xa1188ffac78017d9', 1, '\xe998d7ebb466983b7f73db7e191fd63ce63d07135a9eac04ac22a0c91c31de0c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 10, '2026-12-12T04:56:30.986783Z', 'cli', 'membership_grant', '\x8153e2e6f9944229b0753daf34a7957e112963e2dcac94a9ed8c2682e97a852a', '\x0103b74ba50eb3d43edc8c34c781d90bdd6fed39daa7434b7a2aef30dc4c271c98528de1f78c1ccfaa536e12d0b2430482be9b21e3bf0c6eebf399fcfe903c8bf40e52080bd8f0303b72905db7e416fee6db11b1db5f774a759d5581b2b3d39228d8fbb271', NULL, 200, 1, false, '\xb48a105226af864b', 2, '\x5ddd1b97244f4bfbf9581af85a6f1f1328a9652701c0c2b905cc69b45c1ac0c3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 12, '2026-12-12T04:56:32.584662Z', 'cli', 'membership_grant', '\x9b85deb1ac8384e2fa48762572e20d025c617c2b11b774ee19be09582533b74a', '\x01bd1713fbfc7b58bb283fd3d20b7e7664c8b3a41508d8e4994bd4df9335fce90b417c638f98530fc85282aae15e3704ff8f91a6594ca13ddb30f61282a6e043eadf6ee89fd54a572d87d0f9ef504d4230e39d2243bee5e89886adc0334288ee9434931484f8', NULL, 200, 1, false, '\xa1188ffac78017d9', 2, '\x73a9d2c2a4858d5ec34a2c5ae3ffbac54defa5f01e22653168941f370d878716', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 14, '2026-12-12T04:56:34.478717Z', '150a1d0ad0cb97fc', 'create', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x016c001e4113ae3ad2c1e0f53965a1765ddb8bdf1f888cfff2468d67bc3ee956255e7cf067890eb587d2defde107bb7902a39bab298e32f6c33cfe4137f62a1503', '207234df66370c92b465a8d546ee6aa7', 201, 1, false, '\xb48a105226af864b', 3, '\x9a27fd9db0e367dcdf62635ae7738bd06ee324b7391b2493d1379a2e63c1b736', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 16, '2026-12-12T04:56:34.490383Z', '150a1d0ad0cb97fc', 'create', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x011e90c823bdce466ffdcc6b106188137371acc5030be29b46cc9d2c18c01c960fd224e82c95177fb18467544aa7422d2025089afec775499e15f279cb191441b9', '326649970ad5731ca707f6b2ca2007e3', 201, 1, false, '\xb48a105226af864b', 4, '\xe9013c1dcaeff81941592b8bffe682685830d3bbebe010c3baae298bc1471555', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 18, '2026-12-12T04:56:34.500094Z', '150a1d0ad0cb97fc', 'create', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x01ddebf3c049040e6ce993b534b1791e8ae24a6d00a525a1f4147a87914307d5855eace2d07740d048cebbcf7abd4d7163797bdf101e9efc2a8709f14da0e271cb', '528336219117516f754c057299dd3a2c', 201, 1, false, '\xb48a105226af864b', 5, '\x7ecd21a51fea66e93be195f331eeafd4b0363df8ac5f9344b0d2fb6289cb9daa', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 20, '2026-12-12T04:56:34.50938Z', '150a1d0ad0cb97fc', 'create', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x016e50ba4a9da99783902cb2341e6b8ec9f51359dc157a23984b4cc5fcb6eb863c51f6bef271f2840a5a7f7b4ca00aa4383377f9f66b07f59855283867ee45938f', '8e4d31047e640ed854b61d67f87e6fd1', 201, 1, false, '\xb48a105226af864b', 6, '\xea336e6abc8bc1d76855e77c57f4b7e89932b99e34020da3a48fd18d65055de7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 22, '2026-12-12T04:56:34.522089Z', '150a1d0ad0cb97fc', 'create', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x01ed9d73545a38894830b91c0a44b261233c98800c92a08b087e565ee7685dfa14042fd9ccb436efba0d5feb013b520744d002430bf8b2fb2015b61c4efa3eb571', '3150e645ee617eef40e2e2967c617e66', 201, 1, false, '\xb48a105226af864b', 7, '\xb88693d2c13c73d6f3dd5a369bfd59e55ad291c680bbb9c42317892701361f1b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 24, '2026-12-12T04:56:34.531808Z', '150a1d0ad0cb97fc', 'create', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x01ccf9bedbeaf03736fc194311e63a8faede059b100a57d8691fec402218d3e7996db0b46a567cb06597cc8d85afc5e874120e70b29ab487cda4322b28c4ff02ee', '26b21a2b4e23274de69a7eab0c004f6b', 201, 1, false, '\xb48a105226af864b', 8, '\x81fb506a9d15be161de39ba2a4efa9493cfb3b1636ba5de9f661243e26acbecf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 26, '2026-12-12T04:56:34.541213Z', '150a1d0ad0cb97fc', 'create', '\xe053a8290e5c59307e838dd04a915340026f96ab97749acb3914691f01b89572', '\x01ba68f39058a1fec9074c74f180f77ea57db289bb54aabe8c7d9db0371302723a0104dedc06541336e52b79420af3344a42a8b36687286f2af9b9579b8dadfe77', 'c72b2b332e7df75bf30f1573d4ee8749', 201, 1, false, '\xb48a105226af864b', 9, '\xb5adc2f27fe30ef6317907d545a36130205453eb2e3904af3621877fc56d34bd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 28, '2026-12-12T04:56:34.55002Z', '150a1d0ad0cb97fc', 'create', '\xf29233439eb20c37d04255b66502c6758dcfb41f9d20fceaefcc2ac9804f5b98', '\x01769493bda07ff817024a1eadf7c4c1877f961b29709506bb3c5132b082ef42b9c0e24760169410405b91b2946904b500b91526472ad5cecdfe4ff1b61a6c026b', '6ad7b7b65675407f6c104c1d84c0c942', 201, 1, false, '\xb48a105226af864b', 10, '\x285eb3a720f1d7dcd8521678e9f86005822d298d3108eda61226773b76cc24b7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 30, '2026-12-12T04:56:34.558862Z', '150a1d0ad0cb97fc', 'create', '\x688cd8cefaf833d1ebf533fa7796b52fee1bcfdad8eb1d7549f7de54438de19b', '\x01a6b14afdbe6e8a8b8127b243ad3dca920eab4c5683232cecdbeafadc6cc158083507853a0f9d495fbb145e088f6fcdc4dccab3459d322ab2d27aef3cd1862a38', 'dafc21fe6cff7c03273d182852f808c6', 201, 1, false, '\xb48a105226af864b', 11, '\x036e87fa83977e6db3a7e01356971dc3a0d3945bf9f76027a7923b8bd7d785d2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 32, '2026-12-12T04:56:34.567508Z', '150a1d0ad0cb97fc', 'create', '\xc2bd2a2d9cbb54dd7f89c437a8e5371365192d930f626a7a7de39f9ed6e69f03', '\x010e0cb164e2daffa5a097f888b86427fee4aac4932db731fe3ccaacfd40ff3955b87aae3b606bd79c308eb4071a47dbe772087942bdfd7bbe623ac06218a506ed', 'c7270942df1ba98a6aac309d7a4be6cf', 201, 1, false, '\xb48a105226af864b', 12, '\x34f0438605f81f4e213bd01c1dd5866736666d21ba158b27b25c9307be99ec9d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 34, '2026-12-12T04:56:34.576358Z', '150a1d0ad0cb97fc', 'replace', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x01ddcc74f306dd5f26e345ec37bdaee13f283596c4f42d2ce8ae650d48e59cc716a28be870690adaff706816d25d14bc4d30910f91abd2cb9ba4ae0a8ba5b4ada4', '14713f3467d1736659b12ddb60278f97', 200, 1, false, '\xb48a105226af864b', 13, '\xb71e88d590e82c5abb8b3e3a6b452c59fec0bdba51fa3546205ed8079b702dfa', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 36, '2026-12-12T04:56:34.586132Z', '150a1d0ad0cb97fc', 'replace', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x01dddc648e40f375f8e9c17f0c0e2c046264914483c5976d1bd4b2df542e21e04312664340a4170ee79a414bca8035be70d661b834d2c668b529c3928c68fb6058', '5f6ac6f8c28fe3ecc3138d7c9fc089f5', 200, 1, false, '\xb48a105226af864b', 14, '\x8bf934315792e1642ab6742ce30f39fb1eb4922de8d222a05a962454f2b440ac', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 38, '2026-12-12T04:56:34.591165Z', '150a1d0ad0cb97fc', 'delete', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x014564a6d5767d510ecd401f7a332659c301eb1033b40c661624652be0bece3c8925a0331f40ec03c4368f830e4ae2b4b25519d9b0000f59651dda7c994426264f', NULL, 204, 1, false, '\xb48a105226af864b', 15, '\x5323cfb5689971b74afde8099370955c3aeef140f5c25b38a0385e40a87fd6da', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 40, '2026-12-12T04:56:34.596716Z', '150a1d0ad0cb97fc', 'delete', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x0156be08d8ac5105b6b9810353bf07622e41c033d9487961278bedeaa18cebe6449669754ec8c259693d96b39a3cafd1c945ac9a404e36280850e5d0b90509223b', NULL, 204, 1, false, '\xb48a105226af864b', 16, '\x7132b09a0d1905d919bdb66e8531d030beb4ecb3f036d50c2668d9739cc20b16', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 42, '2026-12-12T04:56:34.602126Z', '150a1d0ad0cb97fc', 'hold', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x01e6442e1a6f407dece7c7edee3bb95c521f928007b4fd21d4749f7c20f666cc5f048da57dc14fd0865cd19dd1f7e348f013301b0b95c00f550cb95bbb897857fa', NULL, 204, 1, false, '\xb48a105226af864b', 17, '\xc9eeb4869877b05168765a382de77fca61ffac4a794191b66a9d710efa7f08d8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 44, '2026-12-12T04:56:34.60595Z', '150a1d0ad0cb97fc', 'delete', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x01b6edef1497f047fda7965e96e7a59367c541a795a197e805f27bc24104baba63b2ac430d7bc4ed342c881c0a13136b04a9d71144846d309fea792b046418d7de', NULL, 204, 1, false, '\xb48a105226af864b', 18, '\x340b3a4a1736d7ba1a8dca944a0172d7448724d73a5faf657a03c289e7e41a33', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 46, '2026-12-12T04:56:34.611091Z', '150a1d0ad0cb97fc', 'hold', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x011b3d9461aa0b2b047fb2f0ed3cbd146f85d055421f4a5e5529ecf73aa52792d1a4fc9d479dba7a1257f3c7d59ef39ecda81784962efb61c76542a38fbccde733', NULL, 204, 1, false, '\xb48a105226af864b', 19, '\x606da13b96c7f38b2fc226463b61e2d2c29b005ed410358c2d83e0e86025473d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 48, '2026-12-12T04:56:34.620226Z', '4be089ea0c998926', 'create', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x01ee8d58c66483174e81726fea1730e27ff7e1b0c51555a8705d385a01f27ae2c0549705b60456457c2b7e527e70f48f306e80ee12b1ba640f723eb0b96173bd86', 'dc0f16cb92249ae9f25cc438b4836640', 201, 1, false, '\xa1188ffac78017d9', 3, '\x7a1f597e7ec3975a8a6906c9f41edda733628a3914c2015d61de5904cfe997f2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 50, '2026-12-12T04:56:34.630119Z', '4be089ea0c998926', 'create', '\xfa6a9a74ab3c9e16fe50368225fb2c1f42a40b30d8a3e5986f0be5681bccdf66', '\x019d46468ffe87157028e5da964654d822fab1dafba54af1e9674df87a222dde288c3b428ef223d45be295de08b2201762ae17b9fe7fa38a6b0c980827ce869f3d', '5d73026171a79c01409adc5a542a50b8', 201, 1, false, '\xa1188ffac78017d9', 4, '\xbe72555d2ad4ee50b18390fd1160dc3389974af1bb7545b4dcec40451c5be81e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 52, '2026-12-12T04:56:34.639546Z', '4be089ea0c998926', 'create', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x01a3c1d4d79af1182e4f39ea369267910cc9133f1a6ec34fd927f86a13de0e3b1c3014ec7c6d53244292964929c4e27adc6dadade9428932041b49dea6c1170107', '4def9b176e1043334cc9fdb8f88656aa', 201, 1, false, '\xa1188ffac78017d9', 5, '\x9a0d56b9c29b956b4bf3e4032bfe1a91d1aadd9b99248503d62afe7b9cbd2a80', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 54, '2026-12-12T04:56:34.648506Z', '4be089ea0c998926', 'create', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01b9ecbaedb594c8e4b4fe48aeabeada3e8976ccf5c0e7f55ae9912200acbc087c7b4eaee1354d49dbb8790698c72bc311551422c31cc6100d447195e779433ba3', '1d47bdf00ab2c3273beaef71242af9ec', 201, 1, false, '\xa1188ffac78017d9', 6, '\x44694a33921fcb6073039900534f55ba646bb9753905b02a0aa28baae4e85276', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 56, '2026-12-12T04:56:34.657551Z', '4be089ea0c998926', 'create', '\x78e3de4ec97134a45947bb413efcb8d2007acaa3b1d96b9b59c9659952824eb8', '\x01e31c092ce4476a127f186af2f1863c1c5a63789ba0f70379c5ed388e8538370101dc8ab1680e486b71ef00b570cebd4adb07fa75ce9ab1959985396fbdd429cf', 'd4c4de114a8fbf7e4000d742df41c7bd', 201, 1, false, '\xa1188ffac78017d9', 7, '\xa246a308cd220b6832ccfe0f9890295a7c49229fddaadf78e1a8dfe2225e1392', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 58, '2026-12-12T04:56:34.666221Z', '4be089ea0c998926', 'create', '\xb3277ecbbf2ba55512569eed532f2215df20c183173d123fedf068352b05c39b', '\x010ae889315b60b68be1c8253bfbed6a4746d3ec940f398666315e3384c1f8bdceea22d3c3bcda71c623bae6a8a2c6afb1773bde53083400c0afb3c1d61e2de023', '66d964c5c2e622b2976ac9af11c8dede', 201, 1, false, '\xa1188ffac78017d9', 8, '\x403242cecfcf62badbca95b1ff4da094cbcc1f616f9070015ce02e568ce879c8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 60, '2026-12-12T04:56:34.674776Z', '4be089ea0c998926', 'create', '\x886e45df01c0fcc29c36919e2e39ead6b673fff17c209f4a8597b6bd696777c3', '\x0132cb0f4d72a60e8ee4a3d5aa3c69414da60a2a014299cf1bccc23fcd7e6c630edd590389b3f5ee23163473c29bbf552e3345d9bf52ef2eceacf70bc33ed90ae8', '02ceee628250f1e41661d50e76973d53', 201, 1, false, '\xa1188ffac78017d9', 9, '\xe0dd737f44c09b61dc73f4496f0e2ae4094009cfcace6f32157bf5842e41831b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 62, '2026-12-12T04:56:34.683765Z', '4be089ea0c998926', 'create', '\xd89a09d79c13317152ea9aaacdd37e01b8ff5bd0c47d04c9e57cd179eb286ccb', '\x01f8ea5bea037598d4f6fb6bca921245f17ed535a61e0c44fb84a3005730473d82dbc331a78e560f27105dfc04ef630b031e1dc997579ed9deb7296a6269b74298', '06cc17412c0ae25a183b6475f2a018a0', 201, 1, false, '\xa1188ffac78017d9', 10, '\x81697ee0d83d70c570e66bf78c006b75c3077f89b5a1aecc75c77fb5f2f516af', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 64, '2026-12-12T04:56:34.692483Z', '4be089ea0c998926', 'create', '\x47f9790bd5e62568b59113664644492c3012cc0b3facd364274556e849222af7', '\x01fba3cd29c532f2ee18da17fbbf9f88eb2cfc464dd0657e124cabeb3b43592bb3c969fcb45d07100a387b3151cdf1be74fbd24f57704573fa1b61fffe0f706222', '5b97f4d6c28d1f44a173e6f2d9a42f23', 201, 1, false, '\xa1188ffac78017d9', 11, '\x83979c0d4ff0bf7382006b0715542796f7e63c3b8a8cbfd1f94f2113a05becdd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 66, '2026-12-12T04:56:34.701675Z', '4be089ea0c998926', 'create', '\x92d893e5a939bd4c773ce71d2e6f2194f58d49396047791af9abf773ae9c9b00', '\x0159216d780df2cc04ed95200e6154e342d9ab91f876f18beca0fc8184c615c5b8c8259186bbbe61222b97e2c9b6b32d46d2ff226954a120d7abc0df40bcc638e7', '15c27b72c5512effc7541c3887db83a6', 201, 1, false, '\xa1188ffac78017d9', 12, '\xc14ae8adaae624bdbce390f7021bffaad12975c53fd9a990d045eafc63549d93', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 68, '2026-12-12T04:56:34.710727Z', '4be089ea0c998926', 'replace', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x013f368b15e2b8e17ae1322124c3c80a4b5dd2eb96382a0129306a7783a6f962a3a26034c66e42a5bf47a9d109740df1f4cb80ce1d91c2b9e41f4f1c1ee987d02c', '286a169c13f262876b936ca999984da8', 200, 1, false, '\xa1188ffac78017d9', 13, '\xe0db57dce2106856adae96c0f4fb3b555036bb29e673b0b7e4af14cd2a7b12f3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 70, '2026-12-12T04:56:34.716147Z', '4be089ea0c998926', 'delete', '\xfa6a9a74ab3c9e16fe50368225fb2c1f42a40b30d8a3e5986f0be5681bccdf66', '\x01ff8ccaebb3f05ef3691286173879a7d188cc9a6594ec7b52dc26adeef238498aa59c59ac45f26dc97c3c2c8bc5faee4b1054d708a95480937ef28a5c40ed0b6c', NULL, 204, 1, false, '\xa1188ffac78017d9', 14, '\x4a00142c6310bf30a4726be1861ae57bf10a9d0ca90ab42f77386082a7b97ef9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 72, '2026-12-12T04:56:34.718136Z', '4be089ea0c998926', 'purge', '\xfa6a9a74ab3c9e16fe50368225fb2c1f42a40b30d8a3e5986f0be5681bccdf66', '\x01995da262b33454e9ce30e4e08a18c9b7661aaffe0523f554c2251a3f746c284bfe0d1e2520e79e3eb03355179252655ef55a53c15e315cb71de1ece38c408861', '5d73026171a79c01409adc5a542a50b8', 200, 1, false, '\xa1188ffac78017d9', 15, '\x9c589ef412a19c933633c6135437b51b8ca54473dbe4fa1eea01e98d1672984b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 74, '2026-12-12T04:56:34.736641Z', '4be089ea0c998926', 'hold', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x011a5455b0f60647f386fc8af5a1becbe5e344e646ee8bbc0507b246b5bebe6a278ec514a79abb3bc2bf235a3aa07175f6992f5138d2f51a1c478c27debde0813d', NULL, 204, 1, false, '\xa1188ffac78017d9', 16, '\xc684d2c3ccbbd65949ff1d7bf2fe07484814ea9cbc9534aed76df0f1348a8508', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 76, '2026-12-12T04:56:34.740724Z', '4be089ea0c998926', 'delete', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x012af7323584e705014df1e3b9c2aa7d565c2a1d49a9669dae66e9f4009a27ea02db2dd2df430609588b03f5c782279d6dfa749c0b832a737bbb909350caba5a7d', NULL, 204, 1, false, '\xa1188ffac78017d9', 17, '\x231771cdc3b15fd69236aed9f6c606781311f61daa11190edd2f61fad629f576', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 78, '2026-12-12T04:56:34.746077Z', '4be089ea0c998926', 'hold', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01caa691e2383508d8113b0d646eb46c4d131cce9fdb626045ee7a0d4ed0dde984042abe8ac474191bfa71a479e9c8fcf00aa474585d31c51ebd609a38f7462fd8', NULL, 204, 1, false, '\xa1188ffac78017d9', 18, '\xf54055984d42f8065e9bb4b1e5d458209684cdb0d60075c03356c85977c202d2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 80, '2026-12-12T04:56:34.754941Z', '4be089ea0c998926', 'replace', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01e151e8d1b062e6da4f4529ae1691c0265ee8a5b5a2c3491612d795ea5cdd3a7746c5c0e9ef8285551f5a6dbb8154a5e35aca438fba642e8b3633cc01cb330fbc', 'c6c1efba75f50b10e067a243e009b078', 200, 1, false, '\xa1188ffac78017d9', 19, '\x2fc3ce547b952d601164573a9f04929b338b81274dee2ee1ea3f2606a4bb0fcd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 82, '2026-12-12T04:56:36.512607Z', 'sweep', 'purge', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x0108929d2f45e6a8a19322e9e08b5b4e15ce6bf9320406908034c55c62f01697be81dfa5c488669cadac2a6619355bff83758b8b71325e2010d4fcc446875c3a44', 'dc0f16cb92249ae9f25cc438b4836640', 200, 1, false, '\xa1188ffac78017d9', 20, '\x8ddf3903e26b5da0ba25945367ea35af4745b8fc52539a75bc41f6c4ff1878ad', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 84, '2026-12-12T04:56:36.855056Z', '150a1d0ad0cb97fc', 'legal_versions', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x01c35944c0ebb890c82467212638b0181ee0bdf075e29ebc7b877eb60f8afba9dfaa9efbf8ef69e8c2209b79e87081b13af8e99b5397bffe69eb7343f739b9466b', NULL, 200, 1, false, '\xb48a105226af864b', 20, '\x183352744c50b2d6448734d84029cd6cbbfb86b8aa935093a24c174c38c7b91f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 86, '2026-12-12T04:56:36.859567Z', '150a1d0ad0cb97fc', 'legal_read', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x017ebf1f724ee8351a7cdc52a33bcc73dbaa2953fe6ff879d5ce449e8b6f29c915f73222756b3d7f9f4a0e4c5f7cafd5bbc96374a0fcfcb8d73294ea79b3ff74fb', '207234df66370c92b465a8d546ee6aa7', 200, 1, false, '\xb48a105226af864b', 21, '\x6fec9d2a6adc708718c53958bafeb47b4ff9ae2bcb64361d1e41f46e80830792', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 88, '2026-12-12T04:56:36.865471Z', '150a1d0ad0cb97fc', 'legal_read', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x018d478f40dad81cdbe4c2c557d463064e1a9666ba714bb70311840cba6ff006383c3f4ca2cd20513aeca2158d8cf1142734d1132aa08d54022691c643856b35ea', '14713f3467d1736659b12ddb60278f97', 200, 1, false, '\xb48a105226af864b', 22, '\xaf35f130b1cb2aadde9bba6e25be47b66d68be5cc1ac9d89c8ad159e981a10f0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 90, '2026-12-12T04:56:36.873557Z', '150a1d0ad0cb97fc', 'legal_versions', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x0113e3707779a351a79b5180ab6065a42005ebd2eb74be852f75a7a3779dc2343f7cee6dbbfebaf51dc5c793d5592221a84139c60942e50a98e9887e646911d2b4', NULL, 200, 1, false, '\xb48a105226af864b', 23, '\x060cb2d32778220ab31d970d7bf75cea6b02f0e5ebd1a70195b122d9ccba3d41', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 92, '2026-12-12T04:56:36.878376Z', '150a1d0ad0cb97fc', 'legal_read', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x012f6591b580f6e8b20eedc06d6e07e97e26135e498f55584236083f425df0c872fd7d313fd1a793a33818834fb9dd64e44465b9f729617bc98f96f47badf2b11e', '326649970ad5731ca707f6b2ca2007e3', 200, 1, false, '\xb48a105226af864b', 24, '\xd384a574ff8f33903d5bf44ee4d02581bdc80f889a6b12e1e366214d49ac9d1f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 94, '2026-12-12T04:56:36.884038Z', '150a1d0ad0cb97fc', 'legal_read', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x01bb148e03998776a5aac4d3d764cc809e10dcc297e85be487973302dc0fbb2f46dcb9011a1ac0d8267a3df22e58c0ec8845e3234b6502b179444f00b3a429725a', '5f6ac6f8c28fe3ecc3138d7c9fc089f5', 200, 1, false, '\xb48a105226af864b', 25, '\x7a3878ed4c876e4fdf08b801643ce4e69a08e2bac0f277545a89ced2a10acf8f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 96, '2026-12-12T04:56:36.890381Z', '150a1d0ad0cb97fc', 'legal_versions', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x019320a5a4dfdb418ea53c52f3047d6a853de7b38d33f305a22568f3615600991cbd9fef852f2d417d358244c2ea4683114dbc4263ef5ff0487fcbea03ce4be258', NULL, 200, 1, false, '\xb48a105226af864b', 26, '\xf4d7129286f8957f64e4626e0acd987af7dca2e711781c399a0cd5b2b37ac44a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 98, '2026-12-12T04:56:36.894143Z', '150a1d0ad0cb97fc', 'legal_read', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x0189df58dbd71fa85cd4cf2a98de8c4f6f29d459fe9694c1ff64a6c2f8c930c84f44381efc0ca0ac83d0148c57894fbfb6254f1af9ac9c383bc3913365f3b5d441', '528336219117516f754c057299dd3a2c', 200, 1, false, '\xb48a105226af864b', 27, '\x1ed922ff093730289ba6f4a9f2399a72effb49045976d14435c7f96e55f3fb47', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 100, '2026-12-12T04:56:36.89936Z', '150a1d0ad0cb97fc', 'legal_versions', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x01ee72b4adc87c9286e370d0ac9491a7724d809e67bf185452df3908e355f52581230a6bfcb54c8b16117c76a6105d0e58a52a43f09651fc11edd36048f36e4ff5', NULL, 200, 1, false, '\xb48a105226af864b', 28, '\x9acd82cc3b1b2f9e33a0286c8ba9a3878804f7075d67ee0f1a44c684bb4f2d0a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 102, '2026-12-12T04:56:36.903103Z', '150a1d0ad0cb97fc', 'legal_read', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x01490796ced5610f7b30efb25f8ff0c0dcf44f79786ea422c308f3255e691bae9ef44db9d6a156d8301b5b2c3f2527dc4a03f7ff00648a992033918e58f8a85e9a', '8e4d31047e640ed854b61d67f87e6fd1', 200, 1, false, '\xb48a105226af864b', 29, '\xcbb7ede569c6370341c8d384bcaf9aaed30893d84f2c55429e3051c9e07d88f6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 104, '2026-12-12T04:56:36.908449Z', '150a1d0ad0cb97fc', 'legal_versions', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x016f64de41a2933a73ff1de0bde3a1538a263ae7db7ef84abba5d65848b280340dc5d148dea6dee7c38822924f732bc64e35b740d8a77cb454ee0947e3963b5a0f', NULL, 200, 1, false, '\xb48a105226af864b', 30, '\x1b0cd62ecc588fd1384b4f52730723a2a4a22e6438a0a64fe1e456c2c57662d3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 106, '2026-12-12T04:56:36.91313Z', '150a1d0ad0cb97fc', 'legal_read', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x01a04384a1e6b3383ef5eb40ddbf7dc0ad76912e094276854681511796ab04a39cae73d05a6261db77ee0cc0837a86e86fa55f6615ab1f5f8c903e293962721df8', '3150e645ee617eef40e2e2967c617e66', 200, 1, false, '\xb48a105226af864b', 31, '\xc4d3fdf2c2a5b1068b26843c8ee986921286add784c6623af519584c9ce37786', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 108, '2026-12-12T04:56:36.919973Z', '150a1d0ad0cb97fc', 'legal_versions', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x01543f7ac418dc59e8fba9991600be768dfc55f61a6d08e5bc822425772f730e4cec2272825ea271656e6bf0eebd8f9ef18c8eac50654c443aec1999e20e51f740', NULL, 200, 1, false, '\xb48a105226af864b', 32, '\xe255daabfb89694d2a3694fda8d9d9eed5d7398298adef31525b08104e6609d3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 110, '2026-12-12T04:56:36.924068Z', '150a1d0ad0cb97fc', 'legal_read', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x015a53430465bd6d5188df2e04b5c5d36e3807be2ecab3e55309044b662adee7b8e59e112c8c4f1c33ba67f2c1221253a8895fe3c780b2105ffed41d22bc74e68f', '26b21a2b4e23274de69a7eab0c004f6b', 200, 1, false, '\xb48a105226af864b', 33, '\xe96707a906f981fc8deff10655a7e2e8875cafb76ddc674dbe59624ab7ebf9a4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 112, '2026-12-12T04:56:36.929611Z', '150a1d0ad0cb97fc', 'legal_versions', '\xe053a8290e5c59307e838dd04a915340026f96ab97749acb3914691f01b89572', '\x01a80d48a29e2d69826114bdcc0fcfcc550dfb0c440f8be259f0a192f2bb515dabe02d1db29748fa8f5f9f6d0abd44e89005bd6286bc8c47b9d4279fb775b3baa2', NULL, 200, 1, false, '\xb48a105226af864b', 34, '\x537c6577f52c21968f11480665ae7499e1e373f58e6cbd7413b43e79adf315bd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 114, '2026-12-12T04:56:36.933494Z', '150a1d0ad0cb97fc', 'legal_read', '\xe053a8290e5c59307e838dd04a915340026f96ab97749acb3914691f01b89572', '\x019713dde5089813605847b9a296b6311fdf490353bb4fde8986853228087e340619884012f81f22db18a71e471703e1e535a9b717908790f16f9eb3096f4a467d', 'c72b2b332e7df75bf30f1573d4ee8749', 200, 1, false, '\xb48a105226af864b', 35, '\x7dae0672186c6437e4ffce621fd15f81cd0a58ad09195d73266d324cf5110fc9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 116, '2026-12-12T04:56:36.938826Z', '150a1d0ad0cb97fc', 'legal_versions', '\xf29233439eb20c37d04255b66502c6758dcfb41f9d20fceaefcc2ac9804f5b98', '\x01854c2fb26b37bdc7fea63d0e1ea168f2891865865433a4c9d6f48a1b22aee8c28a3a47feea284cbe500da651d0da43ebcdc14892f0b1699e6031514986b1d1da', NULL, 200, 1, false, '\xb48a105226af864b', 36, '\xb4939929407b7bb40ee0ceee8be35630433fe43260f4f9bd1f1f2a3ee1a85af4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 118, '2026-12-12T04:56:36.943807Z', '150a1d0ad0cb97fc', 'legal_read', '\xf29233439eb20c37d04255b66502c6758dcfb41f9d20fceaefcc2ac9804f5b98', '\x0164ca12737a7502681744a14a2e3044c2a1832aad93304f9ed1415ce08978fe247562368ad766c3b08f009527d9ada0cbc7e4c6d429a096905d3d9f6463a9f09e', '6ad7b7b65675407f6c104c1d84c0c942', 200, 1, false, '\xb48a105226af864b', 37, '\xcec1c0d15d7e8e7015f7391c397c80abe63cae2f0ed8ed5f6010b39bace28c31', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 120, '2026-12-12T04:56:36.949043Z', '150a1d0ad0cb97fc', 'legal_versions', '\x688cd8cefaf833d1ebf533fa7796b52fee1bcfdad8eb1d7549f7de54438de19b', '\x01801ec60d2b737b502e8e4f03dd9410d97f83761cc34f81143f6fcebd7835a4e223d6c4a0f514d87fa3595ce25d056f54d821199095ff2d671474dc97d7774fa1', NULL, 200, 1, false, '\xb48a105226af864b', 38, '\xfa98ac5e19b86b06054783c03d68f5cf9009cad6e6498dfb83caff3338962ea8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 122, '2026-12-12T04:56:36.952882Z', '150a1d0ad0cb97fc', 'legal_read', '\x688cd8cefaf833d1ebf533fa7796b52fee1bcfdad8eb1d7549f7de54438de19b', '\x014bfaae94340c031ebc7cd7ff2cee8e10e09112f2e345455220b4b7ce562130e0f362ba293d1bdf58c3aa6171e2fdac1bdfd2479a878ce1707da6c8d5b94fb40d', 'dafc21fe6cff7c03273d182852f808c6', 200, 1, false, '\xb48a105226af864b', 39, '\xd72f499a3221809d656456c9f8e60a2c0b6318790fa552d675c66d52fb20d586', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 124, '2026-12-12T04:56:36.958054Z', '150a1d0ad0cb97fc', 'legal_versions', '\xc2bd2a2d9cbb54dd7f89c437a8e5371365192d930f626a7a7de39f9ed6e69f03', '\x012be92603f12617e878d242bb21546b678eee829e7ce4edcc410e691be22ef6a9ceb6078e5d3b056cecc9067e08442bbad1a2467827d21b759f4dd594d4ca789f', NULL, 200, 1, false, '\xb48a105226af864b', 40, '\xf097141d7f86ec0821dbe12dc008f6c4af942593096352a8a91669d5e731eea4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 126, '2026-12-12T04:56:36.962232Z', '150a1d0ad0cb97fc', 'legal_read', '\xc2bd2a2d9cbb54dd7f89c437a8e5371365192d930f626a7a7de39f9ed6e69f03', '\x01fa72d7f41fc095bc996d4f3d51d84f7a3c199a3b784066a63cd56b30b24b7b7a3613311a19250704b50039d36e8b3eb656b3db7bf491d0be1aa60bac6c0a0791', 'c7270942df1ba98a6aac309d7a4be6cf', 200, 1, false, '\xb48a105226af864b', 41, '\x5eee746def6ba42b61ca112e45c878c563d97a234047991b2081f84588d81a21', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 128, '2026-12-12T04:56:36.967436Z', '4be089ea0c998926', 'legal_versions', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x01f8b6cd9232a59455ca60fc06c6dc75a10a72c6f20eb8d85ef29b9fdf3051b09423566f08a4f6231668a7305b22d039ca1060a64031f70f92dcd90a7201614741', NULL, 200, 1, false, '\xa1188ffac78017d9', 21, '\xefd85a1a9f5e89090eb5f853347366423e00c3296a40003b1ab9322be7f44f35', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 130, '2026-12-12T04:56:36.971251Z', '4be089ea0c998926', 'legal_read', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x01afb925da13bf1ad389234a11eb641f2439842f86375c45a0b51aafacce26c1f61161336da5262e28a3d786d3f29b3583103fa7bb9aaf4421c312b5ef4be06ebd', '286a169c13f262876b936ca999984da8', 200, 1, false, '\xa1188ffac78017d9', 22, '\x5e652434fefb8dc0e9eb2259073f58cac21ed315f2749d531f8ab0775ded7bd5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 132, '2026-12-12T04:56:36.976463Z', '4be089ea0c998926', 'legal_versions', '\xfa6a9a74ab3c9e16fe50368225fb2c1f42a40b30d8a3e5986f0be5681bccdf66', '\x0101bf8ef07d4fe1710eae90a7e044f6dc09e5dd4ab5e8e364492a15cfb0891668450ce03e7c3afa5f01158b697b7aa4eba68b2bc08b898c42b394fd74ef5693b2', NULL, 410, 1, false, '\xa1188ffac78017d9', 23, '\xcdf3787514545d8bf5279426121b3dbb387a773fd1bc716f170540edd002888e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 134, '2026-12-12T04:56:36.979793Z', '4be089ea0c998926', 'legal_versions', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x010fcc1a9a58baf8ece3e4fd534ecdaf7086260bfbdc1abaffe8c9c45629b90db37411b532ea9192f6b82495aed911dec0002e318cd57dd905585bd0c10ee41ab0', NULL, 200, 1, false, '\xa1188ffac78017d9', 24, '\x1d506c780b96d544d7778dab31112d232dafdb65d34bd4b6f732f68c08c69b9b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 136, '2026-12-12T04:56:36.983417Z', '4be089ea0c998926', 'legal_read', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x010e3d65cb15b4c4cd66996d8af51ca818170a75b3a0a1be2d3796be3860de2ebfe4bcc2eab85ceb88566b9fd15c5d2c75ccb19aac547052a00574a5661dfc62d8', '4def9b176e1043334cc9fdb8f88656aa', 200, 1, false, '\xa1188ffac78017d9', 25, '\x9b7bf20c4e9d0bbdfc50dd6fbca953dc9e252b49a59aeca45b13f78917622793', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 138, '2026-12-12T04:56:36.988758Z', '4be089ea0c998926', 'legal_versions', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x0133c08592da632f9dbda3f09e0554f1c187933493620c3aafc000dbae61107d4a8ec60dc2875b3b6795af0b4805e7b630076dfd8db099ab59536ca691b1bd966e', NULL, 200, 1, false, '\xa1188ffac78017d9', 26, '\xb688d1cf5b2422a2d057bf0caf6aaf43a460012356a953217fdaeca3895c775d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 140, '2026-12-12T04:56:36.992512Z', '4be089ea0c998926', 'legal_read', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01b0a3c9102944f46ae35a26f11486f827b6d229c01c66bd5d484cd1d4e433fed98aa7133f31d6f4ead89c98e3e63fd59180e43641761f56f6aa6887c8554e84f9', '1d47bdf00ab2c3273beaef71242af9ec', 200, 1, false, '\xa1188ffac78017d9', 27, '\xf40c5ca46f4c14f2f2731676bf6767690068baa1f42ae4e7d71d1d70ddddeee0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 142, '2026-12-12T04:56:36.997815Z', '4be089ea0c998926', 'legal_read', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01530e491efe32adbdb173e79394014097b13e5276d04e76d8a4d98aef3e6148f0f79e63ffa690cc289295aae3b9b5cdf6d5b33e3f608b21839cfa415922624750', 'c6c1efba75f50b10e067a243e009b078', 200, 1, false, '\xa1188ffac78017d9', 28, '\x72b1ba45649d4cfc6be2d3d3dc682a879ccf63b8c054e62dc6a5c22b87687139', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 144, '2026-12-12T04:56:37.003069Z', '4be089ea0c998926', 'legal_versions', '\x78e3de4ec97134a45947bb413efcb8d2007acaa3b1d96b9b59c9659952824eb8', '\x01db0218fd52a20f7d95b6f493dd380dc711bd03e0f1b46a4c795c42f5b33265d9b2341ebeee8d67aab12f9c79deafec090012bae3d4178b8ef90da0c1d82de909', NULL, 200, 1, false, '\xa1188ffac78017d9', 29, '\x85ce43884b6764fec9f49773427acf974c9d7af347f4f1117480166af1f18d83', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 146, '2026-12-12T04:56:37.006705Z', '4be089ea0c998926', 'legal_read', '\x78e3de4ec97134a45947bb413efcb8d2007acaa3b1d96b9b59c9659952824eb8', '\x01745b5a195aff199a3a61c4ea095c736a981a2c6d5d0eccbc7a1769954da75e874e6e6e7964f2340b9f1b63095be555bda1955dd25d68ebd411978308e790c405', 'd4c4de114a8fbf7e4000d742df41c7bd', 200, 1, false, '\xa1188ffac78017d9', 30, '\x11a4495f8514450e6d1d30e9d0aa3e50d2c46e7ad2734dcd7e3391f32fea850c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 148, '2026-12-12T04:56:37.011756Z', '4be089ea0c998926', 'legal_versions', '\xb3277ecbbf2ba55512569eed532f2215df20c183173d123fedf068352b05c39b', '\x01a648d9c201fc7d3dccad843d41fa7ec26f11bc5dd7af148df682c5af61db839eec50124c6732132670b4a0b9ec187171e1839fd58ea57408353385810c56f220', NULL, 200, 1, false, '\xa1188ffac78017d9', 31, '\x6f6040ab365f5ed50ca85a75085d8fba0088cc09eb62df751e7c7da66568a4c2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 150, '2026-12-12T04:56:37.015527Z', '4be089ea0c998926', 'legal_read', '\xb3277ecbbf2ba55512569eed532f2215df20c183173d123fedf068352b05c39b', '\x01add1573eaa71416da766cc087a56b5716cf51a30a7060f6b7550982888e9a2146795d2dea5c6e5b5b6ab5399ef31bb6d18423a2d68d1365ef21cc88260ca56b7', '66d964c5c2e622b2976ac9af11c8dede', 200, 1, false, '\xa1188ffac78017d9', 32, '\xe5c572433ebe4cf61344bf55e8d81f27f05995da31a23f3acbfd0d9757234863', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 152, '2026-12-12T04:56:37.020791Z', '4be089ea0c998926', 'legal_versions', '\x886e45df01c0fcc29c36919e2e39ead6b673fff17c209f4a8597b6bd696777c3', '\x014a385cfed7d62a623b755ae36e957e08b7ffb625147775d4838b751ff7b1f0a3b78726c825c703bba2968f6b97beb469c86d76cc05e37cef3d3f25eca67c737a', NULL, 200, 1, false, '\xa1188ffac78017d9', 33, '\x739b494ffe969628764324b0d3813d06569d3e5a21a23f428dd72b5979c29c99', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 154, '2026-12-12T04:56:37.024485Z', '4be089ea0c998926', 'legal_read', '\x886e45df01c0fcc29c36919e2e39ead6b673fff17c209f4a8597b6bd696777c3', '\x01fbe92af2d0caddfa88ff35b47116ef570ff3e4ef7f476e0eb050f8ad7cc28d80aa79fcd8bc12aea19c75d43b29c6d6f021d23bcc57daec9a9527b9a7237b7f95', '02ceee628250f1e41661d50e76973d53', 200, 1, false, '\xa1188ffac78017d9', 34, '\xa7d6d2fed92a2702aa1099dd5c680067feb3d26a9317d0b522d00ed5482a455b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 156, '2026-12-12T04:56:37.02968Z', '4be089ea0c998926', 'legal_versions', '\xd89a09d79c13317152ea9aaacdd37e01b8ff5bd0c47d04c9e57cd179eb286ccb', '\x013f6e1c1d71f04a83d30deb82027875acdd09a69aed93cfeb27427efc7de3183be219d4415905fb2d6a1b1e4b48cfaed1e5bee5c5979c243312dd24dbe48b2758', NULL, 200, 1, false, '\xa1188ffac78017d9', 35, '\xdf47cd1e8fbda00a7d2a1e5878195b3ec9735096ec0c787efd55be685044b6d1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 158, '2026-12-12T04:56:37.034055Z', '4be089ea0c998926', 'legal_read', '\xd89a09d79c13317152ea9aaacdd37e01b8ff5bd0c47d04c9e57cd179eb286ccb', '\x0178cac87f97ba3459de8fa3c6f9560ccd58e5f3014eb5dccb8a97c958d69340bc341fa80f424b4caeb1e742ddd663f1ff35bdf3830a75750e863b3869b09221fd', '06cc17412c0ae25a183b6475f2a018a0', 200, 1, false, '\xa1188ffac78017d9', 36, '\x031f8d58574e571f603552d41f462d923abc96e5d24f94a547fd5007ecac1e27', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 160, '2026-12-12T04:56:37.039773Z', '4be089ea0c998926', 'legal_versions', '\x47f9790bd5e62568b59113664644492c3012cc0b3facd364274556e849222af7', '\x01482cd3ceca84fd1014c711ff7dc456d1addefafcdddf27f1f5238ac1e596c38b5795869eec92791bf498a1cf6ce5f0037de7cc89a37c3390d452efd36455cda5', NULL, 200, 1, false, '\xa1188ffac78017d9', 37, '\x59f52cfbc155463075d2928f304135292796646dc114b456120451cc0a2c93ff', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 162, '2026-12-12T04:56:37.04359Z', '4be089ea0c998926', 'legal_read', '\x47f9790bd5e62568b59113664644492c3012cc0b3facd364274556e849222af7', '\x01bacebdab02329f94fbf986da640380ec8898115a1bce5afb57d311ed5718cbc3b3d8bb7248f28cba73fb663463e32afdc19d956f5073ac41761e031d196875e6', '5b97f4d6c28d1f44a173e6f2d9a42f23', 200, 1, false, '\xa1188ffac78017d9', 38, '\x07f4f3153dcee2080e41c722e495f665084e932b2ce413ad1514fd41f6a405fa', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 164, '2026-12-12T04:56:37.048908Z', '4be089ea0c998926', 'legal_versions', '\x92d893e5a939bd4c773ce71d2e6f2194f58d49396047791af9abf773ae9c9b00', '\x01a7387ccdff65e0a36027cc9d2c93a038040ee24fc29e0494e6f4baacfa981f5c424a24106f0bd5e907f06cb03975ab10d4cf53bafa2889ad1c78721bf79a7c45', NULL, 200, 1, false, '\xa1188ffac78017d9', 39, '\x6cb48976a9c2aa363b60c0940b932b5ea3bc095678aff6e0b5ad8c3eaceed736', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 166, '2026-12-12T04:56:37.052929Z', '4be089ea0c998926', 'legal_read', '\x92d893e5a939bd4c773ce71d2e6f2194f58d49396047791af9abf773ae9c9b00', '\x01af76a1a2b66223385ce364ec00851f6b8e18ad7a9c6373fbc3bb208234289cd45be4dc69c623572e4b248149e8b57ac2128568085c16c7b5ef239e40d80fcedd', '15c27b72c5512effc7541c3887db83a6', 200, 1, false, '\xa1188ffac78017d9', 40, '\x9479678ef62cc9b85e6daae4684012bb515d261da73d692d4fcc3f1b8f0e1f47', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 168, '2026-12-12T04:56:39.275226Z', '150a1d0ad0cb97fc', 'create', '\xff6eb2c3a7e59084c7d0f68167824c9341ae2645bf598e60952ba2648b385d26', '\x01b4672a304bcf102abcd3314b0491ca5fe00e6c7aab9472482195a1922a673d779b6b54132aad6500d1c3a45b92a02c83bfc5ee13c4586ab009011cc11e3b0584', '4b5849dba0482d1b04687e46bdb2a550', 201, 1, false, '\xb48a105226af864b', 42, '\x8d06a17bd6ac38804e81f13eaa097ca849b13fd8f73b96c95638dff86aa74788', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 170, '2026-12-12T04:56:39.286041Z', '150a1d0ad0cb97fc', 'create', '\xeb57400f23d06db6858200d568ee48e201ab0d237ae8f8bdaa115a63cf264b96', '\x01504e637a698c0ea133d08869b392011f97acb6a79668d10d3c5dba13a3ba8f0f0c67c5b288426b2b3a675aab1b7874b3febfa693f08e478c534cd86444e61de6', 'b9abba6d04ceb9db16b39f447bd4d352', 201, 1, false, '\xb48a105226af864b', 43, '\x76f8549262fd3db939261ab40fcb5ca88ac178475ea25b988f54c9e6dd9970a4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 172, '2026-12-12T04:56:39.296033Z', '4be089ea0c998926', 'create', '\x59f1583b0e61b89926e4f00f2c57c763e74d3c697a8fd36d8a7f0b0138f16526', '\x01b4f106ec3a3fda7944c49c1b1a8b4f56c89466c0b2934364df4b26edb757ec0236156d46dec33a2299f8b5508471754b88376afd3532a436b3bdbb6f6ae9083d', 'e1a8d4c2e965afee27f999dda92ec0f9', 201, 1, false, '\xa1188ffac78017d9', 41, '\xeeb9dee7b4d2afa270b4d98fa1a04ba3127f6d0327c97d4171d7738ae4554449', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 174, '2026-12-12T04:56:39.305272Z', '4be089ea0c998926', 'create', '\x147fb1e764b0b7c5e40e31b699d546bb059d11e84f8d4851ac1027f162dad2ff', '\x010963bdb8d12fd331abb850bca111e2031af213aa966d1b07aa0ca7ea3f106381e6482d14de9182630275f2c89dbc45c7753be88defdd0b295e4ac33be5fd4587', 'fe6724442c48b9c0ab7f3c347a22f0a4', 201, 1, false, '\xa1188ffac78017d9', 42, '\x3cea19e0856a2b641aa4e8ed69a2104a97fc4b89dee751a1d7090c04beeef929', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 176, '2026-12-12T04:56:39.310017Z', '150a1d0ad0cb97fc', 'legal_versions', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x01c94f248e2411735546236c84671cb9e2938c6503558fc60aa0addf418724fdbabaa342a8c8dc184bc24d5a41319d549c8c9adc9596c0d41a6ee53ed24adcc1c5', NULL, 200, 1, false, '\xb48a105226af864b', 44, '\xd52ab8b2fb67efd11e217a26df8f2a88ab8c6b543943d9d9fd8faa60b7a0192d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 178, '2026-12-12T04:56:39.3141Z', '150a1d0ad0cb97fc', 'legal_read', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x01c3dde434ee7fa17f8a679480c6267c1dcdc8f18c88161009af04d45f31843d7fdeab1f2af0096835a3a4606a7f87754b3ee94e6cf0943cd58c1514fa2a066c49', '207234df66370c92b465a8d546ee6aa7', 200, 1, false, '\xb48a105226af864b', 45, '\xf11b05302507d78ddfb0670f6c1bc34b440fd53598ee2070ae09df383c0b707e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 180, '2026-12-12T04:56:39.320567Z', '150a1d0ad0cb97fc', 'legal_read', '\x586db30f742cd4cf6e7b58e3549754717ed03e8ab4b6e33d67db4cadac687f5c', '\x011db0278eaed6c56af2753719faedca6ba3d45e7e0990499eb51e26314f5d6e7647dbb87199d27cc5fe59655c6865245435d9a8b273a3cf666ad65ad1dbac3c08', '14713f3467d1736659b12ddb60278f97', 200, 1, false, '\xb48a105226af864b', 46, '\xd74a9ebed0589ef4b00a5c3c60fe2b5a44a8df51ef81ae4f0d0154ef0b9ba96b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 182, '2026-12-12T04:56:39.325586Z', '150a1d0ad0cb97fc', 'legal_versions', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x016e58b69b30c936333c4478e74777a806429ac1eaf42f16504242f033223c1aabf88db48bbbd4fcd069624542504df0ea5c49dbbdef7ab353b9a6ed177aee4c7f', NULL, 200, 1, false, '\xb48a105226af864b', 47, '\x1b13e70698af5ffba5d48373ac009a91dd7ba6ddb3c62df3a8dbc5ac00e0d471', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 184, '2026-12-12T04:56:39.329274Z', '150a1d0ad0cb97fc', 'legal_read', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x01a45285c8fcf0f4f5ac97079ad2c656964b5ef6f240224ccae3d61ed564cee69952b56ef313b0252e6457f939d5de607e6215778b431429f9e5d653db427432b3', '326649970ad5731ca707f6b2ca2007e3', 200, 1, false, '\xb48a105226af864b', 48, '\x0ef81d2063187bfacd5042247b2f6ee43864210c351f615a92a4a419d5043081', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 186, '2026-12-12T04:56:39.334074Z', '150a1d0ad0cb97fc', 'legal_read', '\x65bb89d8f0f8d54f273c7e537d75dda07cee372215508233de775184f42ebcdc', '\x014c34d4d28f79a5259c4570e10a17fa0dd4068e8418bb48147dd78672a3be996f691dc0f5c9ef360647e665bae037892e0c0349fb5a6aeb49e481a42801cbb587', '5f6ac6f8c28fe3ecc3138d7c9fc089f5', 200, 1, false, '\xb48a105226af864b', 49, '\xb8a84cbc61acad1e02fba79d4cdc9c87fffbebaa7e0b2e5083952f28279f2158', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 188, '2026-12-12T04:56:39.338798Z', '150a1d0ad0cb97fc', 'legal_versions', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x01f718a2055523265f7d3b06cb9cb57c962484b93ba1cf2f14c85b0097d97f4a1e451230f1c83ca56cbbdf115e79b4486a999123fde5b3a5826ea3ad0da4a1b7c0', NULL, 200, 1, false, '\xb48a105226af864b', 50, '\xaa432d190ecc81323f69f2aa2114c307b69683fedf5038c1ac28e54b0ad6dca4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 190, '2026-12-12T04:56:39.342389Z', '150a1d0ad0cb97fc', 'legal_read', '\x8f76f5ce1805d11bc3caf82c74aca3909ebd2688787224a2c42086df5f0692c3', '\x0172b05f3b0db2d7cc787582cefdd15713fff38668451c694272a215f6bb84a967396108d5ba78d696c96050c719516d5d5313b86c9fee69db90bcadf346b60739', '528336219117516f754c057299dd3a2c', 200, 1, false, '\xb48a105226af864b', 51, '\x28a58232d336a0ea1f5f3ec6904411ef888b4c189820efe4e0376b18fa107007', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 192, '2026-12-12T04:56:39.347196Z', '150a1d0ad0cb97fc', 'legal_versions', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x01cdd4a6ee7e1fc3ce54ca9af55472f527b9737a54fcb434a0ad0ae931e5739f08a6da954b5b95c8a537d10faafa4c6993a00e44c3da9010b70c5717a3c35d21de', NULL, 200, 1, false, '\xb48a105226af864b', 52, '\xb7954654121f4223f8e842fc612c811374cabef9b3361ed08a19cd16d4413394', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 194, '2026-12-12T04:56:39.350698Z', '150a1d0ad0cb97fc', 'legal_read', '\x9e7454dc611fbf995a06799c7303c61e8e9d45e1f673886bbd458330ea1e4f6a', '\x0173ac00a08160ebc2915f3ec534c2a49f9de7146381f33558c1918cd6f48d3bd2782d76bbaa4e390ed29db4fde50025576e5c1d70552ef1710e1621dd6a1de78a', '8e4d31047e640ed854b61d67f87e6fd1', 200, 1, false, '\xb48a105226af864b', 53, '\x853f7d36a6fe2447c62b250ad6c2f58906448dd927041029da0abbf5b3c96efe', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 196, '2026-12-12T04:56:39.355336Z', '150a1d0ad0cb97fc', 'legal_versions', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x01d1bc0f283fabd5d38758587fc84e463a0cc2bd5b314070bbadd7ae6f026ceb72f2c616d6198b8234051c83b1639f3b0ad3e565db43a951c0cf7da3cb850feb73', NULL, 200, 1, false, '\xb48a105226af864b', 54, '\x7bb18e3ceaadcadd7e2f42e9f696bd3ca46a866991f9b9cbb6a74c6d2857d0f3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 198, '2026-12-12T04:56:39.358793Z', '150a1d0ad0cb97fc', 'legal_read', '\x5e15e69c0e4e76ba7bbf4886131e3cc489f841a2680e91529c4c9919ec9065d6', '\x011f1b8b984a96b263781d3ebfed9a1d44a8b47bc7784b9ae5404cc909044df1c68fc89978ebf48c0a0e274c8d5cd873f36993ad5e81b39316d1c920c7613b0958', '3150e645ee617eef40e2e2967c617e66', 200, 1, false, '\xb48a105226af864b', 55, '\x00cce81f8e67c3ffedc921827236e085cab2cedc71cb1b54a2a8a0c4095c67a2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 200, '2026-12-12T04:56:39.364719Z', '150a1d0ad0cb97fc', 'legal_versions', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x0131f4ba81cf004748370355c78d7b201e45f5d341b76ff46100d332b9961d81ad8289b121eed8d038d8cb3aabcb9b8fa25dc62370288e07286e654d2536a6b024', NULL, 200, 1, false, '\xb48a105226af864b', 56, '\xe6beb6d7e384b3cfb992f128c9e2f04582c8ddb62b38e02756effd3d2dcdda4d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 202, '2026-12-12T04:56:39.368243Z', '150a1d0ad0cb97fc', 'legal_read', '\xf86d13ed17b5f219118af4af26ec8f70db4ad96c3ab93ffad0286958cf5d43a6', '\x01003cb2ebc306b5ba88bf81cf4bafd8857893bcaecb01b2d59670f467fec974e36103e31ef5cdd081d5a06caa2ad0466f6dc36327fd7c26fafc442aa14552a5d9', '26b21a2b4e23274de69a7eab0c004f6b', 200, 1, false, '\xb48a105226af864b', 57, '\x4367e9adef7be6e8d340bd6b44389e22c8559bd565c1f8c80d9778b2af28d113', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 204, '2026-12-12T04:56:39.372987Z', '150a1d0ad0cb97fc', 'legal_versions', '\xe053a8290e5c59307e838dd04a915340026f96ab97749acb3914691f01b89572', '\x012e99562dd6f0cd3fafb41667e9f0ea3a8c1cccfa346cea4bd93aab29ba4507cb73fefd72dee28463fdfe9a97b5c0276962f34466adc15a91bedef7381491b666', NULL, 200, 1, false, '\xb48a105226af864b', 58, '\x8e54c74bdb5d6b5617e3a9ea038c514fbd2ac3e5622c5801063b188b1edeb2c8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 206, '2026-12-12T04:56:39.376483Z', '150a1d0ad0cb97fc', 'legal_read', '\xe053a8290e5c59307e838dd04a915340026f96ab97749acb3914691f01b89572', '\x01500c37567fdf06cfdf80f27f76fea5941e1fe4489b39b4cada7fcbf8847c70a9935521137bf539980c078a64af9f24b1bea03846e8f44f3049e26ec4b26b14d2', 'c72b2b332e7df75bf30f1573d4ee8749', 200, 1, false, '\xb48a105226af864b', 59, '\x232f60dcaead6dd7b774bc15ff0dfb2a5d177da2ca41169e3f11c18b15a33f9b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 208, '2026-12-12T04:56:39.3813Z', '150a1d0ad0cb97fc', 'legal_versions', '\xf29233439eb20c37d04255b66502c6758dcfb41f9d20fceaefcc2ac9804f5b98', '\x0168701b5d8e2a53d3f0f14296c7f57358d7c4c7ec7d306e0aa67e90a40e4438969156ea3cfb7960870e2075b6b0256b68088af2a472608244694b7b51261e281b', NULL, 200, 1, false, '\xb48a105226af864b', 60, '\xf5206d2578bcf5afcb4c338404ff887f3b48764f5a5ffa78ef52e3e52abd3fc8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 210, '2026-12-12T04:56:39.384792Z', '150a1d0ad0cb97fc', 'legal_read', '\xf29233439eb20c37d04255b66502c6758dcfb41f9d20fceaefcc2ac9804f5b98', '\x010bfbb3e6b231ff017195124fae0b5f22cc4638491e70fa5d35b0d7cfcedf44ca1d72778475d5f445bd4219fd1cf33ed5ea99049afdef08e0d1defad328538fb0', '6ad7b7b65675407f6c104c1d84c0c942', 200, 1, false, '\xb48a105226af864b', 61, '\xc169be859b38d4f629da24e0368ede394863d704d44ac2351ab42ad2ccbc76c2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 212, '2026-12-12T04:56:39.389461Z', '150a1d0ad0cb97fc', 'legal_versions', '\x688cd8cefaf833d1ebf533fa7796b52fee1bcfdad8eb1d7549f7de54438de19b', '\x017a9e4e1fd08ab648620eff45f4522c53241517eb931e586c1fa5c787cb018e5e5c57e058c88822abc4a3fb2700435d5084e5bfba9eb6ea3376537b7ba5f5937b', NULL, 200, 1, false, '\xb48a105226af864b', 62, '\xc69c0b908967b67e3c9f69727f8d6eee201a3197dbf559e5b0fa40effce3b226', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 214, '2026-12-12T04:56:39.392802Z', '150a1d0ad0cb97fc', 'legal_read', '\x688cd8cefaf833d1ebf533fa7796b52fee1bcfdad8eb1d7549f7de54438de19b', '\x0127f897052b4ab1b847456813d01ee7ecc419986a0fa21770dbda88e7aaf60afc29ab931675df4884c656014d294d439bbd00f8e7fd4ab43d5f8cf7b415508d60', 'dafc21fe6cff7c03273d182852f808c6', 200, 1, false, '\xb48a105226af864b', 63, '\x094db2a52818e3d2a265d94b7e1d963e05bb3f3b41532d32b436986e43c307ae', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 216, '2026-12-12T04:56:39.397549Z', '150a1d0ad0cb97fc', 'legal_versions', '\xc2bd2a2d9cbb54dd7f89c437a8e5371365192d930f626a7a7de39f9ed6e69f03', '\x01dd9a24d43f5e9241c07d87c47b45c664b9d748ad29da893996e952645ddb1847cca5a33604ee976773c9b6609a47e77bcf5f44c433c569ff458dfcbe7e9f0114', NULL, 200, 1, false, '\xb48a105226af864b', 64, '\x3a83811aa8a1eff8bd6b96450d7da4714ac57dfe283c2f9e533cde6b4d98799b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 218, '2026-12-12T04:56:39.400891Z', '150a1d0ad0cb97fc', 'legal_read', '\xc2bd2a2d9cbb54dd7f89c437a8e5371365192d930f626a7a7de39f9ed6e69f03', '\x012ba45a3aea32e1dddd4c13dc461ce98065644ed4b7ff7ee17a6b2206b743c1c1358e5d4be485cce95bea77540eb0958ba1ec9c0a16336f0aaa3e49b4f597f06f', 'c7270942df1ba98a6aac309d7a4be6cf', 200, 1, false, '\xb48a105226af864b', 65, '\x80a28855b5544b2dfe2094e538099ed3bed462778b96855a78510eaa4bf8f0ec', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 220, '2026-12-12T04:56:39.405425Z', '150a1d0ad0cb97fc', 'legal_versions', '\xff6eb2c3a7e59084c7d0f68167824c9341ae2645bf598e60952ba2648b385d26', '\x014d42f45860eadd53eb1e251a24ca0839babe71160e6f0d1a9b7f024bec52f38d7ef9295e336fd21d5e1a876a90e2ff2bd5151c3c2fd7fe642c5403b81b8c3f7b', NULL, 200, 1, false, '\xb48a105226af864b', 66, '\x41833c6909517e296a168a4db24b98a817e573d836aab75a9018851d96b8ef28', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 222, '2026-12-12T04:56:39.408703Z', '150a1d0ad0cb97fc', 'legal_read', '\xff6eb2c3a7e59084c7d0f68167824c9341ae2645bf598e60952ba2648b385d26', '\x013a9539a87328083c324ebdd49cf53682de6dbcba59284272da8b355acc5aaf12b14a7276eff96e53eddbdcdf2b412280dd883aaee7e4ffe43f6b147464e295aa', '4b5849dba0482d1b04687e46bdb2a550', 200, 1, false, '\xb48a105226af864b', 67, '\xb1e6dd0ad0df44b007de81f4304540e8afef04872496548a91d21f99cfdddf5e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 224, '2026-12-12T04:56:39.413706Z', '150a1d0ad0cb97fc', 'legal_versions', '\xeb57400f23d06db6858200d568ee48e201ab0d237ae8f8bdaa115a63cf264b96', '\x01239a33506f8153811199f83bab9fadfc28a53a8df5b2b93d6b53f25dbbb93422cfad447202c5167a276d31a655869462937c9cad632e1e9ef174c386ec652549', NULL, 200, 1, false, '\xb48a105226af864b', 68, '\x57a5c50aae0eae83dbd0818ff86f1dd2564e62526073e18431286a0d1a936704', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 226, '2026-12-12T04:56:39.41699Z', '150a1d0ad0cb97fc', 'legal_read', '\xeb57400f23d06db6858200d568ee48e201ab0d237ae8f8bdaa115a63cf264b96', '\x015ceb77dade6866633ce2dc27c6999a7f052307571316f1d81c8a1af013659abacfcb2e6bc81ac350708df996d2c8b2f1424d0cbad37fd21372bc8f4a1e8b9f88', 'b9abba6d04ceb9db16b39f447bd4d352', 200, 1, false, '\xb48a105226af864b', 69, '\x5e7de3c04a3279942f695db5ccc52f8a2b2e32a2880aca4b0662d952f7f75c91', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 228, '2026-12-12T04:56:39.421767Z', '4be089ea0c998926', 'legal_versions', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x0137f2bb2f09fc267d0d2b5067aec575d9776978d6f85f54dcf7797b003624a0fdbeeb2a60be3bc3555a18825974528f5543fc7077331f281595eaa6cc636e2f2a', NULL, 200, 1, false, '\xa1188ffac78017d9', 43, '\x78f79b9f29153c39dba6972304f9ca31d80c007ffd05a52c51e527ab0f7cf71c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 230, '2026-12-12T04:56:39.425058Z', '4be089ea0c998926', 'legal_read', '\x8abd55f94e48229d99490a203d00da2da24f1047d973ad2f191b7aa1699af714', '\x01873b2921785a761658d1149fb598b9c1073b926c89393baf511004cdf8fb80d21804fca9de7e1b384690e7209b2e153e830a44057a81ff1ea7649c6fd5dfb1df', '286a169c13f262876b936ca999984da8', 200, 1, false, '\xa1188ffac78017d9', 44, '\x72b44ff3c1a1ef92fa09ed0a19cfe3c229603caf39d355ac3a0ae7be62e7b846', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 232, '2026-12-12T04:56:39.430605Z', '4be089ea0c998926', 'legal_versions', '\xfa6a9a74ab3c9e16fe50368225fb2c1f42a40b30d8a3e5986f0be5681bccdf66', '\x01671b89c9a8f6ad272f05be263a23058fbab8ec517a8686359c2cd2dfadb70bd6128a114c3dec1ee8376c8cc8698c457bb8f5faed7ceb1563cf6862027bdffaa9', NULL, 410, 1, false, '\xa1188ffac78017d9', 45, '\x7537a0032804779c68002c8203f89be4d2ee580599c10a2fa883b98c96e44337', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 234, '2026-12-12T04:56:39.433629Z', '4be089ea0c998926', 'legal_versions', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x013fcf6990c89f8a780ff877da63f9febb23e2fac03c926ef7896e7af12e60d107a932fb361d1b6768c88def4755eb2cc54ff466110c26176733b55cc35430efb2', NULL, 200, 1, false, '\xa1188ffac78017d9', 46, '\xa67d00c0e232dfc08662aa0de4056d1d66ba9f438d4437ef6e8c74c4e4b7e26f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 236, '2026-12-12T04:56:39.437045Z', '4be089ea0c998926', 'legal_read', '\xcb620cf338bc9e94267cccd7109aa277768cbc567c035d567c407a0e89894c54', '\x012c03554700a366c9146027464cdbe69b5710e1e5168e1fb61009d35493ee3b247d5422cc908000906b261c70ed9020412d314f2c715708b6e766b8729ae68772', '4def9b176e1043334cc9fdb8f88656aa', 200, 1, false, '\xa1188ffac78017d9', 47, '\xc2342cfdcba4d4e16b787654b4c6af07b9b8c28cd1920e6949ae8180683f1ad6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 238, '2026-12-12T04:56:39.441745Z', '4be089ea0c998926', 'legal_versions', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x0166ee177bc991a0779db6aa69ed2c8d03e385d644194cf2e6eac4ed3895257661c872c56ef9f4ea23a5533d4eaffbcb72021915811ca2beaf461c866e46332d4b', NULL, 200, 1, false, '\xa1188ffac78017d9', 48, '\xaca285e1632078a6153f723048e944b15ee4f4f9b9a2f5dd0ec72c6fa9c21d24', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 240, '2026-12-12T04:56:39.445042Z', '4be089ea0c998926', 'legal_read', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x0151d7a4907a3be46dd3dd7e45191556ad50f46661fc771f060b6394cfc1e9482c815c3ece86ee24faf71cc2d1fc54c3af99f31b2093a5b00239ac4d1fe1316cca', '1d47bdf00ab2c3273beaef71242af9ec', 200, 1, false, '\xa1188ffac78017d9', 49, '\x617aa1de37f857fa102ef733818dbe95a827c42207d6fce6ac1685f13a647f2e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 242, '2026-12-12T04:56:39.449623Z', '4be089ea0c998926', 'legal_read', '\xb5ebf4bbb5f4106e89581fb03e3b5a61d97403a7ef613c6ff20e474f8cbc2574', '\x01ff5714017ba7e21f0dc6a83fc8ca9ecc0ef30e6ad2e6eed39724ca270b2f0f2360e763c12d56946cb99348dc9cd4e681f8bf923c6bf30d9866842e468aa8693c', 'c6c1efba75f50b10e067a243e009b078', 200, 1, false, '\xa1188ffac78017d9', 50, '\xe29d8076eae8859aa146fffdb5374374a12517edf03e92f6d91e9bfd47db9e18', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 244, '2026-12-12T04:56:39.453994Z', '4be089ea0c998926', 'legal_versions', '\x78e3de4ec97134a45947bb413efcb8d2007acaa3b1d96b9b59c9659952824eb8', '\x01ba03747d0eff4aa750de72c782fa724c07bb5bb63e107aa39e9cd87f15e1b437374b7d10957fccabfe6a7cbc1601e0e4899b1b92dc5dd61ff3212bbf69968530', NULL, 200, 1, false, '\xa1188ffac78017d9', 51, '\xed5431cd1f3d44e2822e20efe66c7efd62042425619ab6c9a0cc896c073401c5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 246, '2026-12-12T04:56:39.457286Z', '4be089ea0c998926', 'legal_read', '\x78e3de4ec97134a45947bb413efcb8d2007acaa3b1d96b9b59c9659952824eb8', '\x01e3f4608b240d69263c50f1f74ec627fc3ae6f81c32218b233adc22d4b7c9d4d9dd7423ce8f1e5e4706212a1c88641206676e5b9f437b50a105cc48f60092243a', 'd4c4de114a8fbf7e4000d742df41c7bd', 200, 1, false, '\xa1188ffac78017d9', 52, '\xb5f48ea3df7139f5333f8889ee7a0e26e773821d0bbfb02e8a05f1c38d11d0c4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 248, '2026-12-12T04:56:39.46169Z', '4be089ea0c998926', 'legal_versions', '\xb3277ecbbf2ba55512569eed532f2215df20c183173d123fedf068352b05c39b', '\x01489e35ab128b480c979ba8649549a15534deccbe652d22ee5f8508c86b2a11723c54f8a21c90208a4ae87b6d0ab67698521b500254bc6df94ef7789dedc9227b', NULL, 200, 1, false, '\xa1188ffac78017d9', 53, '\x86843b2d0e01114ffae7e78804ee23022e5f21bd34bde606b949ab61aeba6500', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 250, '2026-12-12T04:56:39.465419Z', '4be089ea0c998926', 'legal_read', '\xb3277ecbbf2ba55512569eed532f2215df20c183173d123fedf068352b05c39b', '\x018ea4d648e6467b2227b881d3ecf2e4afa1da53b3b12fcc683155bc910523a0371207dcbdc6e1e47faa98bb5beb4ab4cf2ddeafae1a6e962c2e0cd94c79f0d8fe', '66d964c5c2e622b2976ac9af11c8dede', 200, 1, false, '\xa1188ffac78017d9', 54, '\xdca948872c6b50c104ecd09690077fbaf22113e1fdc310acab437755b56ea24a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 252, '2026-12-12T04:56:39.46993Z', '4be089ea0c998926', 'legal_versions', '\x886e45df01c0fcc29c36919e2e39ead6b673fff17c209f4a8597b6bd696777c3', '\x01768aae494f1c3dfb44d87903ef5641c84557f48f355f8a38e030afa1cb30aea22df96be89c69a38bf46808ee5f39fdb443b2ad71128a398f7164659b1d0737a0', NULL, 200, 1, false, '\xa1188ffac78017d9', 55, '\xb8a6a1420e959d3386760f89259c91f18d4e19e7565da770b054e430086a0aec', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 254, '2026-12-12T04:56:39.473262Z', '4be089ea0c998926', 'legal_read', '\x886e45df01c0fcc29c36919e2e39ead6b673fff17c209f4a8597b6bd696777c3', '\x01899583fbc52b9594f6b636bca192fb5351c6cdae454eed2bf02fde8fc4ed4552d26ed968cac7d2f6ca18a0777d4643e05f2ccf3a67be023c5c291e6238e42f35', '02ceee628250f1e41661d50e76973d53', 200, 1, false, '\xa1188ffac78017d9', 56, '\xec2a0ca4eb39eb33d5f40a6f7016172035699d298f8c004275a095809837ea95', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 256, '2026-12-12T04:56:39.477786Z', '4be089ea0c998926', 'legal_versions', '\xd89a09d79c13317152ea9aaacdd37e01b8ff5bd0c47d04c9e57cd179eb286ccb', '\x017e0b06b173e702e55c6391d4fe3256ad5031aa0f251d75b101cbc766b459055123bcf85dc10e88964574ad5d7bf5cd6d22b8b0014ade76c24874fb16769df55b', NULL, 200, 1, false, '\xa1188ffac78017d9', 57, '\x4c60dd672f0eab85e53ba8d1ed10ebaad18c6d6089e165cd58479e342a417ea4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 258, '2026-12-12T04:56:39.481105Z', '4be089ea0c998926', 'legal_read', '\xd89a09d79c13317152ea9aaacdd37e01b8ff5bd0c47d04c9e57cd179eb286ccb', '\x01e5f34ebfc0a387c2de766987d12f09d8427313e74afa342a50c010c8a05ab43f4c86ed2676d76ae6be7e633778723f4a9cb96412667919b74f7b07fc60d6261a', '06cc17412c0ae25a183b6475f2a018a0', 200, 1, false, '\xa1188ffac78017d9', 58, '\xfe8afca9f94c95929ca84e8195451f5e710ddbcd4a36071095caff09f01a8e86', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 260, '2026-12-12T04:56:39.4856Z', '4be089ea0c998926', 'legal_versions', '\x47f9790bd5e62568b59113664644492c3012cc0b3facd364274556e849222af7', '\x0105e46cfa7722111f1d33bfbdb7d49880881db398146cc79a67d181c1a01d0454b24b5ce24c48685df63dea0a149cefe8b3a9a735341f99f1c1cdbf17a850f9e8', NULL, 200, 1, false, '\xa1188ffac78017d9', 59, '\x1eb55e1944ca2f1a177c0c5ee99533cd1c1266a13403d19f758d901750a40d5b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 262, '2026-12-12T04:56:39.488843Z', '4be089ea0c998926', 'legal_read', '\x47f9790bd5e62568b59113664644492c3012cc0b3facd364274556e849222af7', '\x0163e4805b036257791400f03f1ab522553e6ad5480fb1f12428917cf959c04fa90633d1c949cbf85b135944284976e2b0f256c1b4e44c671dcda88564577a334f', '5b97f4d6c28d1f44a173e6f2d9a42f23', 200, 1, false, '\xa1188ffac78017d9', 60, '\x2f71261e342d1e9cd4c35d4ca32e0ef9da1b8b515cab10b49ce3441840da39b9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 264, '2026-12-12T04:56:39.493442Z', '4be089ea0c998926', 'legal_versions', '\x92d893e5a939bd4c773ce71d2e6f2194f58d49396047791af9abf773ae9c9b00', '\x01901289b7c0c740f670545c3d6764cad0091e8515db47346535001a3790dcd79e2bd288b9a077ab1d7049b12de989beaa1ac9793ea2e2c6cfae3856faca9e1a3f', NULL, 200, 1, false, '\xa1188ffac78017d9', 61, '\xbba70631b6bd130f414fc7f93692c0f8aa46a1f8afc52a690f4c2098add8b5c0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 266, '2026-12-12T04:56:39.496671Z', '4be089ea0c998926', 'legal_read', '\x92d893e5a939bd4c773ce71d2e6f2194f58d49396047791af9abf773ae9c9b00', '\x0159f98ca063981b2d452bc117d5c1dae1df4b433dc7e8c1a1691d263469e4b25e56d584e977d2eb439cf049bdb616d1133087f3c41a0e7cbd35d7715c61be0665', '15c27b72c5512effc7541c3887db83a6', 200, 1, false, '\xa1188ffac78017d9', 62, '\xc94aa77f27135cdafad1a6689f45e4d743d5852f74e1dd257de50013c5d08809', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 268, '2026-12-12T04:56:39.501279Z', '4be089ea0c998926', 'legal_versions', '\x59f1583b0e61b89926e4f00f2c57c763e74d3c697a8fd36d8a7f0b0138f16526', '\x012bcdb22cdefd0d3b6be7d3fd95bb5b1b5161176a35437110f671ff6fc9a8b51e5629cec53bf3e47fb9ed9032e40354d3ae0392d85b55356494b55f458a508fd3', NULL, 200, 1, false, '\xa1188ffac78017d9', 63, '\x5203f69872ea2e6a1b4c252b72ed7c839b1f8018841efd6415444f42328ff4db', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 270, '2026-12-12T04:56:39.504485Z', '4be089ea0c998926', 'legal_read', '\x59f1583b0e61b89926e4f00f2c57c763e74d3c697a8fd36d8a7f0b0138f16526', '\x01657111d05b75772b1e61a638cf5269d6b6b6b20ea3497494fbea1a6f1b3d58429f807b39bf0087917a08419021532245fbc9a6a0661b1fa618b2ee1859b50bed', 'e1a8d4c2e965afee27f999dda92ec0f9', 200, 1, false, '\xa1188ffac78017d9', 64, '\x55bbec8e69c16849da715f6adbbd8237c0d6040d792bbd38bf18d1be6e8bde46', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 272, '2026-12-12T04:56:39.509037Z', '4be089ea0c998926', 'legal_versions', '\x147fb1e764b0b7c5e40e31b699d546bb059d11e84f8d4851ac1027f162dad2ff', '\x0125569fe5048ac0046a7ef23e0812419ff163acef2a9d56f37e72d352a38eec6fb4345871450441e54a89eb9bb8c668d53f15b0a9133b2413bb20a9e46d63c5d6', NULL, 200, 1, false, '\xa1188ffac78017d9', 65, '\xf5cd488e2411e54898eae6a36fe5ac6c17197d108702170b5a24aa85709a8478', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 274, '2026-12-12T04:56:39.512425Z', '4be089ea0c998926', 'legal_read', '\x147fb1e764b0b7c5e40e31b699d546bb059d11e84f8d4851ac1027f162dad2ff', '\x01e325fb43636f521c89f28e0f82cd8e1f1266d156cf1d70434451717de1258a6f66c22d90f0bee0f651fb841e5535d42d9c6f1ce78d618dfea5f4b607cfcfa64b', 'fe6724442c48b9c0ab7f3c347a22f0a4', 200, 1, false, '\xa1188ffac78017d9', 66, '\x15d8e552de7d6a657f9dd9e9fb61240f78001b1687877036035bee649d03692f', NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xb48a105226af864b', 1, '\x0120471fc984b3ed842b3f12ac4dc766b7e712fd6a8be2899155f01924a6eeb5075f802635552ef271b11e775be0432780311c9a705f7ce1721386aa26');
INSERT INTO vcon.audit_key VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xa1188ffac78017d9', 1, '\x019bf79221a536f6d286f8086f6ba9cb2f39b4f6ca4436fb705f50f8bd5cc1576363216c4731efbdc06d262958604641e51b529d8ee2cf374b65ca55c5');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x7c758378698f804f', 128);
INSERT INTO vcon.key_use VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x5dc9ee0a7dcf8d73', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', 2, 1797051399043890000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', 4, 1797051399171119000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xd498adb532c3fd7a', 2, 1797051375158840000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x0af3464d39800fbd5d6a560e78690e82', '\x201090c42b4fb57313b0f32f01a65d75', '\x01422924f2251d3efcb2008f43b25b3bfa49884abb79817c47118ad33197ae584ad2b8', 1797051390980894322);
INSERT INTO vcon.membership VALUES ('\xfd868b30b7907ba15e8cd0ecd7cfc9bb', '\x86224c3521d3068c0c5a0ec7fcc22101', '\x01aa23e9d281d6c5c83ead620e7419cd9b9d2a5c80e52a77c3a4fe461b688a9685455cc1', 1797051392578665887);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x1e2a1ed95c46732fe354913eb8e17507', '2026-12-12', 12, 12, 7401, 1797051398910981695, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xaf2bcc02d2892806b9e4667ee97a5aea', '2026-12-12', 10, 10, 6237, 1797051399063957516, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x03c2d5b198066dfb', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-12 04:56:13.385126+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-12 04:56:13.426705+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-12 04:56:13.432951+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-12 04:56:13.43356+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-12 04:56:13.435681+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-12 04:56:13.438898+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-12 04:56:13.439511+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-12 04:56:13.443999+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-12 04:56:13.446544+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-12 04:56:13.447288+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-12 04:56:13.448508+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-12 04:56:13.45272+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-12 04:56:13.45846+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-12 04:56:13.463725+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-12 04:56:13.466987+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-12 04:56:13.472191+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-12 04:56:13.473583+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-12 04:56:13.477505+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-12 04:56:13.500278+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-12 04:56:13.501013+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-12 04:56:13.501558+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '3e4c5e12b5aaf91190bf60fdfa52eee1');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xf0156d45d724bebf761378ddf456e19fc4a7ecab657e9fa62f8af4b0f67113de', '\x01803acd9790023fd51a8fd1d1b20c6e005d37b10176b2fef00b1b52afff0020ae88c6178e', NULL, NULL, 1797051375175294000, '\x7c758378698f804f', '\x015ba5e942b6c0c5de30e1e4b22b158df8ab9250423df8cf9cc8924d7f20b5c909fc1e05d8672cb8b092fceba7a2f31bbf810ec2b4f30569d82c8e8cf0', NULL, 1797051375175294000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xf694c03469d603a2f6267873f1770dbd5aeb9beca21d551d62346343d3c44656', '\x01cff8ef8d22547a420df1052f0d6552cc63e394c0f692d204568e386d6d5042e12f52b049', '\x0199ac759930ed29d56923b7206b0edf6dddd63b3ffd99713236735fcb0b94', NULL, 1797051379644264000, '\x5dc9ee0a7dcf8d73', '\x01103932a50b815757df60ef84ea065e8f582a01335fc2898d873c0efd0c2f279f71acff30fad3ea3f72f8b69f10b1c7c32b3e188e639e09cff9f168a8', NULL, 1797051379644264000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x433239a52efc95de');
INSERT INTO vcon.tenant_catalog VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x93d92afad5de4f82');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x201090c42b4fb57313b0f32f01a65d75', false);
INSERT INTO vcon.tenant_lock VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x60827e99d63720dc1c83584d2e87e30daf90c037a4fd50a15ff75b38ab77ce28', '\x012bf5d3970a561bf8937e041f6b3fe6bb0dc0d6b52b59a172e85f14c7d8db910ff5d9c81d9d25fbf5ea9ff1c3', 1797051394718136000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x0af3464d39800fbd5d6a560e78690e82', '\x0128cb17f04b1957c2c586374cbf2c18466a9c66db8355764f67404e366446441b806ed3f0ba1f78ce7c8c', NULL, NULL, 1797051387692038955, NULL);
INSERT INTO vcon.user_account VALUES ('\xfd868b30b7907ba15e8cd0ecd7cfc9bb', '\x01704af28e18d2a62024d77a64348a7aab12b2b48931baba6ffebfb8ffb5671c9ceeee4dedf979390bb17d3a', '\xbc70c57cb2e4842d82fb68469bbd9a9a6f6e36d4d64db1b0150a79588ae8a331', '\x01c3c65fa7627777b6a9aad29a440286518778e88b534f002cae53986f1a361af9196dc28752a81d8e075f377abc5e56dbf9db38b9dbcbdd6626d76b00280b14', 1797051389427406885, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xad2f04dfcc4cc0d6372ad178924297695bbd47bf59951d2635ac10d506893e67', '\x012602a277a5bf7c58f25670f4370322fd382ec4bd053ffb96d9f7d9a39cf18255b59b4b22faf6dc12b9868d47', '\xc72b2b332e7df75bf30f1573d4ee8749', NULL, 0, 1797051394541213000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xa11799b8bd1c818556a6d49366b79e4f8fd1a76167cd94c56a1bb9d7ccaac02c', '\x01ad816fa4d481b2b9dd868ad91d415736f5edc27cb29ad2b143feb15e83513eb489ed8cbe0abda856c5e0d178', '\x6ad7b7b65675407f6c104c1d84c0c942', NULL, 0, 1797051394550020000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x4e6e07064a8bec0b05b762771a02c3a355fe8b85e4130c949feb9ae755e4a78a', '\x0199f65187b68f8b462f353b73ac1c9e6b30cae6efcdad05678a1f52efbc2053b34f8a4c1ebb0377c39e47b46b', '\xdafc21fe6cff7c03273d182852f808c6', NULL, 0, 1797051394558862000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xe6b6df13d49c0ddc986e3489296ea5e81aaa6851ffe7ac3918bbbac8a0736f52', '\x018d95973a24b6371be4921958b0288e0cf6403071e96091964feac513c1270893185aa3ad5a445fb45d9a44dc', '\xc7270942df1ba98a6aac309d7a4be6cf', NULL, 0, 1797051394567508000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x7a75dd5e5d2bf8dce9778db6099e8888ad8739e1490e88fb179898e4a0a8f18d', '\x01baa1288c9fc65b3143af4f19b3e1ed2428a412cb4212afa952e4d0bdab3f715f21b12c3604ad606074758549', '\x14713f3467d1736659b12ddb60278f97', NULL, 0, 1797051394478717000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xb4c8aae86422492a6267c3a55f8ab8b954cad88b5f77d16c098c874c9ec3b7c6', '\x010fcf0cdb64c46334bfdac39f008e3ff566b8178cb0d4034539c72432145b1440ca5e4af429629c91a67e3492', '\x5f6ac6f8c28fe3ecc3138d7c9fc089f5', NULL, 0, 1797051394490383000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xe8e9f7f4d13fe36538dfbc45e4da2a34bf2fd12f45c22634e6494fe46a21e226', '\x01b616622aa6a1ee736ff2cc71ec6fda329b97787ae66e887ef4a418dbfa9e0b5c852eaa5cd80ce3ae5219b50a', NULL, 1797051394591493811, 0, 1797051394500094000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x15f9cf702a82109b6d6e76328cdebb7636be2ef3cc2a92c7b86a3d4a667bcdd0', '\x01ea33b704c1992fa61d0e659edd6c79f79eb3265dab6c414f4438021fd2d5563e3e4ee2294297d04921a60f06', NULL, 1797051394597037018, 0, 1797051394509380000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xddeb09f984aa1ee39de374e242f93c7a74b24bffd24b7bce8e8fa6038cc45242', '\x01db7534a55bb70969ea1b97d3688b47c42097a3bb4dd5da7ee156546379b4f78710a7d24ae39612a824eaf50d', NULL, 1797051394606274120, 1, 1797051394522089000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xac1683fff7321132b00049dc8e3afe20aeef983dd03a5a1a99c2b91a2d4c0f95', '\x0161132c7bc04086917b76a48373a51bdd73dbb173b915e906f1b62c761536f935003e60ec35bb7f4ab9d947e2', '\x26b21a2b4e23274de69a7eab0c004f6b', NULL, 1, 1797051394531808000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x31163146344705fe8e9f77c3651e463c80497c33a762eda5e5e60c7c3b8c546d', '\x0199fe27b2a1523584984437d8679ff738868b7245616368b0e312367074acafdea5d65623e6924e02a8a9d0f5', '\xd4c4de114a8fbf7e4000d742df41c7bd', NULL, 0, 1797051394657551000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xea772e8c2673d4282e0d0eefbfcd8a98a06e567f5ef68974ba481c992f9b30c8', '\x01325981e6f2ff3d532bdcb28de18e74a418b3cbae3dc3ad63bf0585164ec6517f8b497ca8581c7e670117f97a', '\x66d964c5c2e622b2976ac9af11c8dede', NULL, 0, 1797051394666221000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x15149361f5ca6f98b97b0e79b1dd8dd7a455ce988e58d3fdc5c088693482b1af', '\x01db9206f159e291fcfc2bb032c971f3d15f37d16528dc7af2ef97c0b44cfae9ed22b6a9ef0ad2929046a3a815', '\x02ceee628250f1e41661d50e76973d53', NULL, 0, 1797051394674776000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x1e2fd939fcaf9b949d4ca3a99fbeed8f0a371953610a0d62af509bba37d7029f', '\x01f3d6767c7cf4c02b11b6fe9f7398025009cf494bb98a47bbd62350c044933dbd8f2cb8b76af0879495e158ee', '\x06cc17412c0ae25a183b6475f2a018a0', NULL, 0, 1797051394683765000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x758a198a883853e81bc47b7b5a83b2fd2373e27d1ec933f9a2d3e35cc116d4ee', '\x011b69f78d6024dcb91845d62a12c513eb1e9e08ae458bcc48aa3150424df54b6ba535eaabf4a6c3acf41085a6', '\x5b97f4d6c28d1f44a173e6f2d9a42f23', NULL, 0, 1797051394692483000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x1a97236c167900732cb5e3be7987194cbfbdaef3e65e79cc0cf05c5c73df78ae', '\x0146c49ceacd090642ae5d6b5322dc911c40f79d0b1cf390325e60d9f29c8ac33552b9e2e0ef12b3f37785c55e', '\x15c27b72c5512effc7541c3887db83a6', NULL, 0, 1797051394701675000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x5b056b73ebfcf21c64d692ca476bc54569d5aa0fa5c125d421ecb869cba3dfb7', '\x019ed7901ec3add80075c5dd34b60fae236c194f5686b7ffa9f3893a8297bb0008a8f61671b8d2095069bfaa7a', '\x286a169c13f262876b936ca999984da8', NULL, 0, 1797051394620226000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x11faae614f1d49222f3ace8fd904db2f902ec19ddc18298b891a335d75b91ed0', '\x01d33dddeea4c1f1597d326064da4fe2ed98d5e51925340e8bf79649ad703d5add3813fb4693edb296fa2f6983', NULL, 1797051394741053583, 1, 1797051394639546000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x3e13feb0fd9e4132b9fbd86938d9a492dade45f4b24242347f93ce5bb238a125', '\x01108199d5c04ecee01fd4025fd5192eb7b6189014ae7c08f2f200907ba32a7b8dbc75cd5d62b14a826fb59641', '\xc6c1efba75f50b10e067a243e009b078', NULL, 1, 1797051394648506000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xbb7eccc48291497b6446baa505ac0b638e86f367c7cba602a5ab6eb6b53749fa', '\x01fb8264eb7cda0aacbdf4d6733d81be57d5c53efeeed78c182b4fa9a9e6eb7057eba2e30fc7c6c957c61284b4', '\x4b5849dba0482d1b04687e46bdb2a550', NULL, 0, 1797051399275226000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xbc457f75673602bce40ba08d73306e958c59aa36049beea1b3772c1a2d123379', '\x01b71914cc76a27e2e5c0bd39331c680c51deea4a07bffd199aac48c7662bd123dfc43a8e6a73a224d854b6a8a', '\xb9abba6d04ceb9db16b39f447bd4d352', NULL, 0, 1797051399286041000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x1ab31dcb29f2e081249f3ef3926e0c180dc8d8e65f6e9ecb012007a25f638bad', '\x0151c6edf092f1912475196304047de27dddbdedce4258e50371080858c676279a25b84c4ff1f3b93b1d033fae', '\xe1a8d4c2e965afee27f999dda92ec0f9', NULL, 0, 1797051399296033000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xad643aac7290b6462da384e7f19239eacf3bc736f8c66cb9968753887e58ed37', '\x01e252ab10320aea6be812107bd81b832047dca65373ff1b4c61d90d11de627c24e7600cf7f4b3eca62d0b1fb4', '\xfe6724442c48b9c0ab7f3c347a22f0a4', NULL, 0, 1797051399305272000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x4def9b176e1043334cc9fdb8f88656aa', '\x11faae614f1d49222f3ace8fd904db2f902ec19ddc18298b891a335d75b91ed0', '\x01a78987b1aed978ccf3defef74494d12821d149fba2f7b7ccfc81e0c9f0cc5ddf173b7d17', '\x01eb5e51e027d407c437797ece1bb648c5c3c461b6d68a7994d88416263a', '\x013e3e98d4ee6e00960dfd6bccb87d19859fd784f23e28d2f2c645b4f7736809d6619d783a', 1797051394639546000, 1797051394741053583, '\x5dc9ee0a7dcf8d73', '\x01d2528f48dd92a3d2c4cf4cab04bd7099f25cf2f3b86cea6f50c4df68bcc3a1e8d498b35439e3a563eb9166d53f309482ad49833707aaa9d3c1861629', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x1d47bdf00ab2c3273beaef71242af9ec', '\x3e13feb0fd9e4132b9fbd86938d9a492dade45f4b24242347f93ce5bb238a125', '\x01d6c5baa272bc923c507d8268301d177c376afa17603e10fa2c4b86d20f6392d061c43706', '\x01e21adbd952cbf797f13139b9b19ba53b7d834b75ec4d201f58ddda4844', '\x01a2e012e3d1136cf0edbe800babd6e56f4203c9cb6f401ff2303e94ee2bb1f7be3d94440a', 1797051394648506000, 1797051394754941000, '\x5dc9ee0a7dcf8d73', '\x0154e4576c03504fa344499c5e84baba57ba5dc595d163f11a9b3ee479c328db55139450efdf9766f11dca3c5884d83f8b9916f8c2db3d2957babc6671', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xd4c4de114a8fbf7e4000d742df41c7bd', '\x31163146344705fe8e9f77c3651e463c80497c33a762eda5e5e60c7c3b8c546d', '\x01b33a85e57570142ae995ecf096c7c7eb0b2f5a5d3ec29e013cf9a870c1aafcb0034e643c', '\x01f982b8aca19b74fc08a4276898b685969f5db8bddfb7c79345f00a3a8a', '\x011be327ac15bb973c71d2a07dc6e514b3d15471686c03bca6e3176dc1a901d341f7404af4', 1797051394657551000, NULL, '\x5dc9ee0a7dcf8d73', '\x01cfa7b7ae8c055bdce59a623e426abf57396d9c2b9524056cc5df904255abb07122c8de71185e0443dedec4988fa80ce1159a0066827e2c3097058caa', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x66d964c5c2e622b2976ac9af11c8dede', '\xea772e8c2673d4282e0d0eefbfcd8a98a06e567f5ef68974ba481c992f9b30c8', '\x015fe25930da01c50544584b0fec9de044099e52f692a293ecf3f26cf06df8bc078446bdd3', '\x0168012140283dfdee5174bd0f66117c2a2058af6e05bb18d63bd79e8399', '\x0158a8044da3a9508df41a024d0c1f711b76a073fcaf1d4ccfcc51486b08ee2c15c87cbe07', 1797051394666221000, NULL, '\x5dc9ee0a7dcf8d73', '\x013996e04664236b6041a3e5bfc70fa2ec7d20b9f9eb64b7b6f13ffb313670a12f8acebb7e8798007ab15b7cf1aef531ff235d36797ede9458c7f627a8', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x02ceee628250f1e41661d50e76973d53', '\x15149361f5ca6f98b97b0e79b1dd8dd7a455ce988e58d3fdc5c088693482b1af', '\x018a473908e18a22c00c598c5196589ab6f15ef985ca6127cfd6e72fad4da38cd2c4000b08', '\x01cf2881b62fdb4a78b762ed6d91427934400fce36429edc8b7883334df3', '\x015bcaa5491a4df5985a901a7ed1b2479d09788b48a1bb065698d59c41b866a8be53c33699', 1797051394674776000, NULL, '\x5dc9ee0a7dcf8d73', '\x0191d63d5a9fb8dcc3ec7b01773423e8962ac72bba35ffbb5c9988cf8f69ea1c26d943e8cd1bed47020326caf63e2788323965abae4491e9d3244c0768', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x326649970ad5731ca707f6b2ca2007e3', '\xb4c8aae86422492a6267c3a55f8ab8b954cad88b5f77d16c098c874c9ec3b7c6', '\x013ef2f5c70082cdf8a226d4ae2277d52265f3e306c009064838447693572ab05d5865adf4', '\x0116839ebbbe0ca26ad88035ed68729befab4215fab5c1d22e2acbededb1', '\x0191fc86ed668303271e71c5bc85780c9b862c774a53357043cd51e7121745dbbd261b3b5f', 1797051394490383000, 1797051394586132000, '\x7c758378698f804f', '\x018beb5726bbb92dd4368527d5b9b57769a0eb89f835883d5f9876629a5a85a14ec85df9841c58c6ef342426a913941accbbee98bc8a865c07e3997f78', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x207234df66370c92b465a8d546ee6aa7', '\x7a75dd5e5d2bf8dce9778db6099e8888ad8739e1490e88fb179898e4a0a8f18d', '\x01187f570bef53c4cdcc555256baa501b674203111c0bfb557f0021257f1ebfaac5a674d3f', '\x013ea3bc217e634872a15b652f2e846b455fd12da478f93085d2a106089e', '\x01bb83017230b43785e181cb6a9c50bc2cf56428cde91d47460f0775764a579b89cc1acec1', 1797051394478717000, 1797051394576358000, '\x7c758378698f804f', '\x01b564c58c728a94d33141d1a272264da0b52ab7a449cf746758c2a9a7e4c6b170f601912fb1eba29bca484baf231461c68beab5a64d90b0a75a21e526', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x528336219117516f754c057299dd3a2c', '\xe8e9f7f4d13fe36538dfbc45e4da2a34bf2fd12f45c22634e6494fe46a21e226', '\x01406a459d5a234f7a048c95d0b3e12862378f86d9beca9996838cb6f6be56e4217bd3dfce', '\x014d160ff5b4f0372a5fff94338d3ba0573e524597a3bf665b0faf156bda', '\x01eaf198dd57555d5bfd0d901085378659e84f71f718500adae99f61986902cb6b37a7794d', 1797051394500094000, 1797051394591493811, '\x7c758378698f804f', '\x013b03d69f15f61ef488c343c893b0d328acee58427e121033b02e2f073bea4bb48ef5093e3b165a322c859fd0195bcb53b0b521e47307528f66475df4', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x8e4d31047e640ed854b61d67f87e6fd1', '\x15f9cf702a82109b6d6e76328cdebb7636be2ef3cc2a92c7b86a3d4a667bcdd0', '\x0111f9cc602ec6579206dc4748f716a856b5251236c488bdf311413c5b9a1872bf8f7d37c2', '\x01608ce3c85e3db5ad61c0bdb1ec8c4c41474b82ee59c23da6c5d41b0e2c', '\x01569ab6ad85af2c1a2b956c9e913e72fe92638386b2536c3687906d9d86763b89878473e3', 1797051394509380000, 1797051394597037018, '\x7c758378698f804f', '\x010c16c94df302647d78b1512688d4bb96ed4eee10d4a92ac7b318e2ca7f28857f827eaaed0fd750dbe6ce9deb6121a1d9ecdb752152fc7a64a7b5e5af', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x06cc17412c0ae25a183b6475f2a018a0', '\x1e2fd939fcaf9b949d4ca3a99fbeed8f0a371953610a0d62af509bba37d7029f', '\x0137aae9d53181948d5a0d1184752bfbcb805c16d02f6b411de20cc8a575428b73f5fc8b80', '\x0162772677c3f92707d717df10de085f9606b76ec14d28bef75d52b6bcfa', '\x01c4738d0835da4b0488dd782014cd0c23a1bba3099ead3a9fa1c13f198f473cbce9bb13b2', 1797051394683765000, NULL, '\x5dc9ee0a7dcf8d73', '\x01f6bdd53607648edc1f5d3f67fe2a01f2fd7bbd0ffb42f1fbf318287c1744afd109c43bbe7b0b018d7cd9be5037f00f8e2e5a03aaf5d511529a51d73b', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x5b97f4d6c28d1f44a173e6f2d9a42f23', '\x758a198a883853e81bc47b7b5a83b2fd2373e27d1ec933f9a2d3e35cc116d4ee', '\x01aca74b5cf48fff2edb9e37e1be49b0ca22cf1a0262d62d5ba5a744acddf2e37eb27fec54', '\x014d9e3ff54e5eb645f3aa904130029b2353552bf50a89bf0a614dcd8014', '\x016e88a1f9433f117e42cffdac3176cd93b670bf6dbaec365e283f2e92843735f33199acea', 1797051394692483000, NULL, '\x5dc9ee0a7dcf8d73', '\x01cc75ee1b6f5a5ed7c31172e8bdf1cd81383ab3b9ee2d477f4fa895c1d4122ab2fcf089c5eda9755abbe2c76b183a7fa4f47ab9c6e9426e43dacf5851', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x15c27b72c5512effc7541c3887db83a6', '\x1a97236c167900732cb5e3be7987194cbfbdaef3e65e79cc0cf05c5c73df78ae', '\x010c3f9839e733669b3625ab9b667cb50c6adf9e4f1aaafb3f7fdba65d2197729834f9383f', '\x0164b601bb34cd6981c73f447fc9b27d33660b09dbf70a0d7fb8ab6dff80', '\x0136a656c19b932d05ca3832af01572998b81a735a7ec28dd18245343fa31c83da9094c7b2', 1797051394701675000, NULL, '\x5dc9ee0a7dcf8d73', '\x01acfc70ced31f31fe305cfcb9f30c3facff6a07ebfbec8302c398404fdcf3e95bcd7f8afb6e8e47f5612ed2ccbff4c9d51166060ecfe1fd855ce94466', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\x286a169c13f262876b936ca999984da8', '\x5b056b73ebfcf21c64d692ca476bc54569d5aa0fa5c125d421ecb869cba3dfb7', '\x0150bc4e2290a1c8356ba8f5be8ee08e22bb22cdb0d628bb5678d4b14164ed2d990f2a2e62', '\x0127b96f405cbbd69743adec27500460eb380bacdc2a0108ee436e0fa25f', '\x01e60a89d7585c44b2d42b47f727df563a073bd9b3c2c3e99493df3b10d9d09faac551ccb5', 1797051394710727000, NULL, '\x5dc9ee0a7dcf8d73', '\x0128bfed035c6261ed757e06104635e68c796273b9de190ada3f6855e8ecca0858b58f74a9b2324fefe555ebb3353271c280b8af56c87447d08ef0c55c', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xc6c1efba75f50b10e067a243e009b078', '\x3e13feb0fd9e4132b9fbd86938d9a492dade45f4b24242347f93ce5bb238a125', '\x01ddcd63c7665c4e2ebe2bc842edd6d1502c7bf361f03bbe5e5e640d2713e3a232ecc3d7b1', '\x01aae551683abaec77c8cb4e9ac962baaa4b9d14a3af2d1583a68333dc3e', '\x017d26c19f68f411bd6208f6d0bbade36784ddb014a4caba9c761ec096711b5721574a3dfd', 1797051394754941000, NULL, '\x5dc9ee0a7dcf8d73', '\x0106d32d795e35ff49ef92d097fcdb1d037b040d9ce47c16c75793a798b541f0885ec0c6d88d6aedbe47b0a082abb16c50ebb446e832f3534cd5e2e61b', '\xaf2bcc02d2892806b9e4667ee97a5aea', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x3150e645ee617eef40e2e2967c617e66', '\xddeb09f984aa1ee39de374e242f93c7a74b24bffd24b7bce8e8fa6038cc45242', '\x01216964f7866841d8e6e4bc3ac3278fdd4c9d38eb4f5292b6223d33e8564040465bd8de6d', '\x01449ff6b9d591da792483f5847f556593652b89b6a09125e0a6a7485145', '\x0156cfb91a058881e50e2ec974a6038554083a8905b9725db5a59a7ab186877cfe1d2bf624', 1797051394522089000, 1797051394606274120, '\x7c758378698f804f', '\x01d66f20efb8d13a1be8a76c709a0c7458c55010d53983b016770eb1f9d558e4cb23896fe5936f636b11bcde5f676ef58471feea0fd25677520aa094a5', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x26b21a2b4e23274de69a7eab0c004f6b', '\xac1683fff7321132b00049dc8e3afe20aeef983dd03a5a1a99c2b91a2d4c0f95', '\x0131723d0763fec724a09c3e680ec5fa6753f7da0b7d8419f8e75d2a8d4e18ac5c281b3583', '\x01833c892e3df5d042c8fa099cdae1a9769fa3c07a31361ce404d5d1abdf', '\x01d2e80284244596dfd42b9a7db54246d974a2f8e078f742874119e3c004e8a46d6f8d2733', 1797051394531808000, NULL, '\x7c758378698f804f', '\x01d4add833da40f9b831808a07c6204d7111d4854e944d7179ee036a061cda87785a8f1a64cfa2fe0acb0441ecbdc0e2a433394d3e3b99c3d3b38d6af2', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xc72b2b332e7df75bf30f1573d4ee8749', '\xad2f04dfcc4cc0d6372ad178924297695bbd47bf59951d2635ac10d506893e67', '\x014630d5277004265291400996af98d5fcc2656cf5d6eb5fe770c367e4f89e455947afd8de', '\x01b043b37b259243bbe8f49d58631bbcaafd01b4bbd88e4be81752689a56', '\x01865f81b96a3d7f3ea96470fac3f108d1acc3d15229b2710efb5176b1e1be2c9595b57b34', 1797051394541213000, NULL, '\x7c758378698f804f', '\x014345d8a2bc062a2944753c54c8a17dda4d34fad8b8454812b4aef7fc4f2ccb76992831ddfa1b96833063a61aab9f9f846ffba129b234a4c9a2ae8fd6', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x6ad7b7b65675407f6c104c1d84c0c942', '\xa11799b8bd1c818556a6d49366b79e4f8fd1a76167cd94c56a1bb9d7ccaac02c', '\x01f64ac2c0290bd3d2e8a834666ee59aa617e8a6f6f5611627261348e5da74bfd71831f15c', '\x019eff3e552df53b50fe679e460d0de84047c5e0f4b57f52097fed96c78e', '\x01a1d44a17b5868446c9ca72363268064b0aebe865ca2930deccbc0a90398f11576d40e1a0', 1797051394550020000, NULL, '\x7c758378698f804f', '\x011f22d32c6920a74ede85dbe9bd729d26a2ccea727e2b88fcfb1c54cc80cee61a45bbb64667c6aabb9f4b05c8fc24f01b76c42c9dfba758a661c8f849', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xdafc21fe6cff7c03273d182852f808c6', '\x4e6e07064a8bec0b05b762771a02c3a355fe8b85e4130c949feb9ae755e4a78a', '\x01d217d2c08f19cca3d1c8812da75fb66b29346cbfb0a3f394d1f94804ec591e49cdd24634', '\x01cacd15181de6acfc8c341ca5e62aeb0de62bf4a9abc2171c431b2dd0f0', '\x012ef42e0e911197514c373131756c9065a3c715995d76ff33bb62373d54a8ff49a7c2e898', 1797051394558862000, NULL, '\x7c758378698f804f', '\x019ccf49c8d8e659ecb8681c1317715754f55ed07850f34997a07a93da1c61e1e0675c8006f00a966c85484a28fbdf1871a153b3be4eaee7982d1a2437', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xc7270942df1ba98a6aac309d7a4be6cf', '\xe6b6df13d49c0ddc986e3489296ea5e81aaa6851ffe7ac3918bbbac8a0736f52', '\x01756b1e03a3cb278146cd87ed985c87def3a2db35f9df82fdc2ebaa7e579c4469c0993fe7', '\x01d321db8787a45fe836374c86a19743e90b0271b19b63ed02696964ab3d', '\x0106c62070e80129bc94554d41e0415f6088bfc3dc13bd54759caa65e9f633b7699d2abdec', 1797051394567508000, NULL, '\x7c758378698f804f', '\x01d403e5b4ee8826f0af41feaa9dde1175dc3f943f533456d9ecbf902f2f0aea1678e453ab594ae66b96975645a9acb0e07bc5251b0350619356cc62aa', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x14713f3467d1736659b12ddb60278f97', '\x7a75dd5e5d2bf8dce9778db6099e8888ad8739e1490e88fb179898e4a0a8f18d', '\x0196744e6516c678b5f0c74f0f52820450ded76ecb9889fb54e66c8c0421881399ee2b0495', '\x0191da3b7f9a74e98dee8fb074b7bcf8fc0f93f32f7d457cd472cacc067d', '\x016adba2a9fa1ffa16df628e7d5bf3cf375e51902ec74b8b3bb83bab131f1be161e4b3a06d', 1797051394576358000, NULL, '\x7c758378698f804f', '\x01bcddeef5a543703fc03e2715e1df37f4b67d6b45a49a3f32803ffcb1978bfe98dd7672cfc13367ee9e047074044b6728fb1fbc3c0d18279397a30d18', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x5f6ac6f8c28fe3ecc3138d7c9fc089f5', '\xb4c8aae86422492a6267c3a55f8ab8b954cad88b5f77d16c098c874c9ec3b7c6', '\x01ef71c49bc57999bbb1bb6a769be5fce2d2a8c579f9435ac1981f6ae9ab778ca98ecf1d83', '\x0194f45176906af6cfdc95cec2a98a61e421925f91e28b332aeb569178be', '\x01e708d3e6b00375cf3bc8574ae3d02c2736049131ed3f76d69c3ad66fe29652a1fc4fbe5f', 1797051394586132000, NULL, '\x7c758378698f804f', '\x017f9bb5616a2fab816542c7a81cdb88aed60d2d89f2e4bb824d3e4627e7120586ecfd945e11dac1a8f7fbc2af18a770d4b2e1ddc87199ced753dbcde3', '\x1e2a1ed95c46732fe354913eb8e17507', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\x4b5849dba0482d1b04687e46bdb2a550', '\xbb7eccc48291497b6446baa505ac0b638e86f367c7cba602a5ab6eb6b53749fa', '\x01886248d19a21e8ec55ffebb5e9938dd041cfed69a3afe3af3f5b2037958c34f423566d9b', '\x0145dad1583ff028932010b7ef214a8a6703d4211740f8659b1e6020943f', '\x014c24b6d4a53d442ade57efcdacfd04488dd4852bfc82098c9fdeca339b710ad414df56b8', 1797051399275226000, NULL, '\x7c758378698f804f', '\x017763517ee7fb2a8b402c6c6ec0b8933c445c4a3801e4a0b098510d06c2fa079e37b49e77b54d67dbb1a7ebcbe0b806c085ef38af41656d9269041588', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x201090c42b4fb57313b0f32f01a65d75', '\xb9abba6d04ceb9db16b39f447bd4d352', '\xbc457f75673602bce40ba08d73306e958c59aa36049beea1b3772c1a2d123379', '\x01e03e5c03a37d5412cbaf3dd9464632ea102bc5660398b4d0790402b3c0da75e21b6e957c', '\x012007fa5bbb0b55c7aa6b0c53d1cd0ef8ee5ce6d05081efc2825cea55d7', '\x01602931fe998609e6c8a9a1dd8a0fad18bed49dac9a62c57d15257f8e190b4efc4a3feeea', 1797051399286041000, NULL, '\x7c758378698f804f', '\x01284a3cc7d4adb1f5d1f374dda274df819ad5239dd41d7ddb79e2085c5c5c42ba8b559dccb43b057c30a3cdf659e8d7baef682f9302080a459696ccd5', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xe1a8d4c2e965afee27f999dda92ec0f9', '\x1ab31dcb29f2e081249f3ef3926e0c180dc8d8e65f6e9ecb012007a25f638bad', '\x012d0734d123092264b86c6a55f076aa843d7dd7a39118cc0280746e2fcacf6d7ba6ba4a2b', '\x015a3e40b5c971e2e6f89abfbb0e79c20863be25e34c3955b9b9c13596ff', '\x015aa1fe19a1eb0a1fb168cd2f8c03badc08b7e164b979587a49e1f0aedbe70f6b4d186ccc', 1797051399296033000, NULL, '\x5dc9ee0a7dcf8d73', '\x01688a043d7b29b3f22a43d562be185a436ac35a5d77f5fff74b50cdb4eb92512d04fcc37555f16de9521ec236344fa8f9f0ee400391079cfdc16b34c7', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x86224c3521d3068c0c5a0ec7fcc22101', '\xfe6724442c48b9c0ab7f3c347a22f0a4', '\xad643aac7290b6462da384e7f19239eacf3bc736f8c66cb9968753887e58ed37', '\x01df55fb1aa93c48e27099c8de77da05a3c086b8a63824272b4760c400b094733e0038e774', '\x0104f5ede521e3ee3900007eaa70fa4d16ece33a455946a15026b3530aea', '\x0146f18f99987aa8c059b4e5a18626c132fd70b54261eca37fc73b344c47569a0e8d2065fb', 1797051399305272000, NULL, '\x5dc9ee0a7dcf8d73', '\x01d97067405e4624285449fbbb6cbe79fd2e2430f7026488615f2eacb6a5531dbfbdacd20aea505933f68359ea264d6e8b94ae39d2e01b42251b9bcd04', NULL, NULL, NULL, 56);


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


