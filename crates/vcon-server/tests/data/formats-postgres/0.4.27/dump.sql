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
    fingerprint text,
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
    fingerprint text,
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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-15T03:03:55.524325Z', 'cli', 'tenant_create', '\x583f412de4f5c793f0aae1a3bae3d674d499de17d1acedcbc34b6725e7c75242', '\x01640570f804914efccfb3532acbbd9d5e689738499d781a490d942b207cee064211ee3304810a5b0da4be0f4a9a05dfa335f6e2b431279d4794797b5b', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 0, '\x030098c0c1b64b4166b7c1c5766e74995e0bb6125cac900b59d1aeab5dd8b0c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-15T03:03:57.222031Z', 'cli', 'key_create', '\x718f3c00fd1a0adfb1f5e48d1cb7eb29e6f76ddde2fd080e071b0b3be33dbf0b', '\x014a7778298fc55908387fc46d624606c7da1ba9bc6f78c256d19a371d4f08be96b670d52f7d4ee49b3709968d', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 1, '\x1a66d29d805e9844e7ab97e73b37db286845155ff405b8c79898dd466b66fabd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-15T03:03:58.871534Z', 'cli', 'key_create', '\x546f0f67f6c4ab1363de4a2d683ded35741e70f6972c620f1d61580048577105', '\x017566c586eeb72ef2e7681a7101d403e98e865fdbcd52a253626b84cca66fd22f36b1d30b134e02402cb51efa', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 2, '\x9cd3e8ca345205171923d67960f8ea35e648383bf74c1e1eb1d1373799379228', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-15T03:04:00.369107Z', 'cli', 'tenant_create', '\x3f9163d032b44809a1fc96bfb9a37dcc6807a78c3b409ae06497508bdf23d585', '\x01790bf998886f8d9027337a2173b7f15798baad122abaa1e9e74c959e071ab5058a6e675b1479f3fda611171be541666e971a1bc3798e0a1142393ce6', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 3, '\xd394f0953c9a935a915e81ced9bc9f858bf2a4683d70888b0e0c356d518e4878', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-15T03:04:01.907386Z', 'cli', 'key_create', '\xd50f6633895b99d71c0edc6b61b88c29922cb4abff535680fb75e7bc02f9bc4e', '\x012ae3205ccafd4ca1ebb33081d5833dcde9e3cfb44279a899f3e21dedc73ef854547b6d32f8c2549c4fdd89e7', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 4, '\x3d783bdfdd21ace42bd35524ccb054b3391d61fcdcec0be0224c43477ad2f447', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-15T03:04:03.462378Z', 'cli', 'key_create', '\xca21cec6d19bf7fa9373be0e4bcc2ef681e510abfc38f217b786a45681a995af', '\x018b7b6596bb8fa57baeb792699bdc0e5cfc6643b83b2c882a5c10638a3ee5ea790a015f39197bed5ce5d93a32', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 5, '\xc489ba5a77d0bc640134cdf9aacdb2b6dd01b0a88236f37657e67170c6673ce9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-15T03:04:05.091772Z', 'cli', 'key_create', '\x8ab12f084054fc6455285c2e38a0d06f2b4323bf0a4a63e4f3e4cfc1ebe46bc4', '\x0134362809b714b8e9daba479ac00c8f4909929887be55089ae8d507e7456e75248970d27810983100d4aa2b3f', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 6, '\xf937285f2fd6e28888976d906f329eb52fa808bbf6c235721ec9d77ca80fa6c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-15T03:04:07.604253Z', 'cli', 'user_add', '\x699d44892b61b815af5d3d548d656c5dbcffcf6bce6b280f63c778835e965c3d', '\x01a1ebea1f64013cf484240941f5da9fa899230634819e79dba5f5707930bdacf9ad24996514511ac95c0d91fb73683ef2eeae86f5267028a5ff2c42b4', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 7, '\xf9955877830b9a637cce97f00bf3aa6b2d9e0285a6420825303a5caf1313d313', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-15T03:04:09.196267Z', 'cli', 'user_add', '\xd9021773837be780d4c5a286595f66c080ef755689de00ad5491a7b20c240ee8', '\x01f4bfbf3a0ae1e7f7243419cb896d83d1ce7215884ee9ccdce992aa77f75e315b24e37c6f8c793fad3baaa12f0cca48079c28d3a132911ca5f4fe05e1', NULL, 201, 1, false, '\x75a265a7e1adb2e6', 8, '\xaccbe2cbc1046b34a3b8ffd8b1746ab2595f5b60234bcca3fcc9951e9b1d2f7f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-15T03:04:10.882252Z', 'cli', 'membership_grant', '\x10d7f7de247260ceb905583b0bcbf5023a8902f48f796f3694acc438b0a14da1', '\x01299a274f97e722e0fad5b94f8c6ca4f8f28589a0922cacfabb252642f2cb01147c3f963411ce0a1284360f0922ec77f471996b43bc2840e970d128b10a079b5e54d0cf963e6e4d1310c48d7cc163e7a456c2060274ebe01f5586510b804f6071af1dc16a', NULL, 200, 1, false, '\x75a265a7e1adb2e6', 9, '\x9db0f4dd924ad7347b21f470a25b515dd6cb4d2bf7aa4554f74337e062b61ccd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-15T03:04:12.514757Z', 'cli', 'membership_grant', '\x8b38be33e7dbb808653c159464281ff207fec56f745aee506b65e9a51a28b9ea', '\x0168889094fd959fd2d212c292f25e084ceb5b8a2c9d843def91926282d6f52b0e3b1b4a4fc878412be12b6228247a0cb4e054f600fb01ff4894c2f548ccae17477e8d483a92e45e095860a2f35238a5f487119733316d28e77175ffa8a420d046b0c08b62a4', NULL, 200, 1, false, '\x75a265a7e1adb2e6', 10, '\xf6369fc3945203afdd028ff20b652dda22997760fba9ef4e7e3108a784ad8a0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-15T03:04:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x75a265a7e1adb2e6', 11, '\xf5f2b9b57d78b03f4daa63fc21ab274fe400ee6be3ff3a66e78f6dbb8c27e0e2', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x75a265a7e1adb2e6', 1, '\x01fcf2b6c227c6dc3192e5724cb28882a747a81fcd631711f707e34ae06a02dcd6d7b33f661af0228d92158b88ea769139336228a128961d0f32ce2176');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x90950aff00154652', '\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xc47d4dfeccfb35b0ede89595b10234e49a67ca720d36fb6c03be573ee8dfabf2', '\x012503e4cb2422cf1499f088b0363a5d8d69034dc5b3a4bf503d205b85d55df8e6', '\x019b99f66416bde72679b0ccb591e2a98bcbb408bbc1b1d624d4b0814db642bf06db6240ccf9a78380cd0d25', 1797303838871534000, NULL, 1805079838000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x3b3e01d7b20255fe', '\xaced2ff3a91ee04f3f379007ccc51dc4', '\x78cfddf2da4e1b2eb95d0b3017f1c6483483e133492178f535c095eaf7739cdf', '\x017d278d885c8946ece2f5aced2e644f77df30bdb3a040f4a3ac0eb3efa379b1bd', '\x01f61def4765d321df066d33a826520977a7fe5fd5dcb3bea92ce32bf95faf8be867f211980d52fe53192fe3', 1797303843462378000, NULL, 1805079843000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x2daaf5166391ab6b', NULL, '\x8000eaa9dc979678b4f5d315cba8b02dd8b989d72e24d0c4425d8dfafba81fb1', '\x01d4d6791b48fe7830bf8e502ae0a054b6ab0368055fef7b7b71d919ac88f501783b', '\x01535afb7258db233888bf76c4499cc1b01cf751e1c8af6234e2959f27baa068', 1797303845091772000, NULL, 1805079845000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x0ceb3013dfab0530', '\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xc8f1c02ab825156ec1e1821cde231808837e9e133c77562c509c343803c1584e', '\x01bb800b1bdcfcadf5e8cf52a37fcb7fbc6653a116075d07e1833e8cb6dbf6c01c527d671a9c79b722b06e6e7a0cf74b531fcdd0cbff4d341b95', '\x01a2b8bf4f040ba7f73f808130beffbdd478b412a7f66e416fbeb60ffd703adce33338072d7ee5fb6067957a854c', 1797303837222031000, NULL, 1805079837000000000, 1797303840000000000);
INSERT INTO vcon.api_key VALUES ('\xd0961fb1fda359fb', '\xaced2ff3a91ee04f3f379007ccc51dc4', '\xd0bf60c875bebc01a8b6c85c236dac0f03772174bbb76895b7f24a7858a6e284', '\x018d19e096d566b25388f27c9a1a9b0df8b53f34a7a211e9071bae821c68803c701ddd4dc301f4d42bd7376dc4dd9fda52d5733790f857c6fb46', '\x01a44b359df02bee886ef2e0b321212e356e02acd8444fcbf5585d697fde4ee34ec73cd6e0ded8529c1dc98884d4', 1797303841907386000, NULL, 1805079841000000000, 1797303840000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 2, '2026-12-15T03:03:57.227798Z', 'cli', 'key_create', '\x567de591b30a1195f482b3919dc2aacbed53c8fda4e36f2263b07a531a71b1e4', '\x01b0d940110260643fe884c3bb07655e8015079c2710c89f6c5554abd7bec9411fd31c55418c4bb0ec8e4b53ad', NULL, 201, 1, false, '\x31b2d843e021f00e', 0, '\xbc5f415b28936d4f1cfbb57da3e270f006934775068ec3ff3bc9a234cbf59450', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 4, '2026-12-15T03:03:58.877248Z', 'cli', 'key_create', '\x52581f811a37f19e345d5a380060ac0d970ad6dc91951b763a21aba5d17848a0', '\x010d428a5d842ef6b1b72ed645f206d2341e23c02f9840c29f56988e85aa3e0273201b2bc9cc5638c2a809e24a', NULL, 201, 1, false, '\x31b2d843e021f00e', 1, '\x5203dd1751959e441ebf1e0d9371f86edfca63d9e097bb7bb4c2844cc2ac4537', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 6, '2026-12-15T03:04:01.913382Z', 'cli', 'key_create', '\x2443f2b8c8d3d92b27618ad43a51dfea15ec5df22ba066c216a58e4143f70fab', '\x010759c666920476870d3015f272c6c58944e8e628729be10b6958d749b8d4f8b9f15d8cd18a12414eb3d74c0f', NULL, 201, 1, false, '\xd9dcd68abaafa716', 0, '\xedd1efe0de1b62335b11da422e628d304ce372970eaa2df64c746daa09ac88f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 8, '2026-12-15T03:04:03.468055Z', 'cli', 'key_create', '\x05c337204524bda7d7884203b6233081235fe057033d9ce0b5c7aaba60e38292', '\x0119fc624cc99cd46f96ad09c86b0befd81183518b154b4bbd81ba518382612d8c34c8b5c8d0d348a775707743', NULL, 201, 1, false, '\xd9dcd68abaafa716', 1, '\x2bbae85e0a1a2376abd2d945c9f967e4f29e89e23bdf97c24e6a9f664fc39e03', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 10, '2026-12-15T03:04:10.89011Z', 'cli', 'membership_grant', '\x3812738071039da6da662cdfd9bea14126c4bd793ef4dff69c31d50cca0210e7', '\x01703a2c25a6a97df608e58e6249897a6c21fa0704d9e1d2cddcdeaac7499f30da0d8e92682c8c1e1f78e69cf91aca614a9daeb1cae93a44d8e6260f3a86829587c9eceb85a0c886a271dcbf0265163b2990d8a27f46ab63e5a76093bb1377719aa892448d', NULL, 200, 1, false, '\x31b2d843e021f00e', 2, '\x89b6f7d4e4ea1b0f93c7c6b61fb1da950c31f57a6b0be0d2dcd1b6215b550a0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 12, '2026-12-15T03:04:12.521307Z', 'cli', 'membership_grant', '\x35d3b1d0bdac5eee9e92268a3331544be0d5901142ce84917f19773037efb30d', '\x01d851d3b90fbde28f8277eabe8a7a08bc91ec9dd9a8360bf8061115fe1bd3685e05a8460c6c783ec083523b80544d250867cb53f209837fa582c27d4727d2fe9df498727883c063cc88f680d628f153b03a4c50234cee747532772b8a151bf267644f65be20', NULL, 200, 1, false, '\xd9dcd68abaafa716', 2, '\x390d9be1b3c901bf81e114de8c09bc3106e5569e6ad4d19957a33ef2e29d4306', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 14, '2026-12-15T03:04:14.49924Z', '0ceb3013dfab0530', 'create', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01bed26aa47e08d63c4079a3c966cafeef2a55d2d0c935861904f7fcb82d9c52846ff1c493cef92644c6dbc84ee981f94c29725dfc34837b446abb87eb9bf7a094', '1204db485494e45b23fdb85182a7bb34', 201, 1, false, '\x31b2d843e021f00e', 3, '\x5f8a87f59eabc1d22bcce16ad2794a9c33c935b33c3a7ba71b592873dd7118d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 16, '2026-12-15T03:04:14.510593Z', '0ceb3013dfab0530', 'create', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x01af38d3b82f985dba3caeb5e1d1ed59af65b509515dea59f223cd917a9ee8d66c0568a313aff70f7c1f221aafd793d8a402383f79a7f565c998c70c43d0223f7a', 'c453a47871fb509a1281ecfc44ec6d23', 201, 1, false, '\x31b2d843e021f00e', 4, '\xc3eef4f14a491a06cb6034259ebcd68be13eb5b058941b036272d6dc871d28b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 18, '2026-12-15T03:04:14.519796Z', '0ceb3013dfab0530', 'create', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x01078bf530a4eec9e3872ff9e89b8ce07515bd834898943afbef326918e090821367e138b14b0a45a7ef6c92de678e85e3589de6f2bef6e32a7b51dfea32c743da', '75f08eb28dc372750c81dd387e385d32', 201, 1, false, '\x31b2d843e021f00e', 5, '\xce10e979592b43678914f269255df9c54b6abbdbcc24b796809c7a281bb9c001', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 20, '2026-12-15T03:04:14.529019Z', '0ceb3013dfab0530', 'create', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x01b5101de93444e26806080c9ec98d48fb55c3dc560864f2aa406be99116f4f48518c03c0944f2eac8bc8c1978c3aaba28742a211ee81d13c48d0d3cae5b2322a2', '2b4778c4ad8e2b48e9f2b67da556fc4c', 201, 1, false, '\x31b2d843e021f00e', 6, '\x3a5ec0444248d84656ed9174e5a0888f8bf2661faa0d208c7defd6d852dee758', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 22, '2026-12-15T03:04:14.538496Z', '0ceb3013dfab0530', 'create', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x0106ad6964c30c0e5811bad0426d25717226495e58df741b92dc891d9aef1170f1e41ffe2063643e167fb8cb4fb7147e704840fc147647092009c7be8b0fec4603', '3f16593cdd6d10c65ef7966d62314e4a', 201, 1, false, '\x31b2d843e021f00e', 7, '\x5e85bdef0e58d856e811f5e7042431b3e693465ca2cea86c9de1978b174028fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 24, '2026-12-15T03:04:14.548457Z', '0ceb3013dfab0530', 'create', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x0154407f32ff0929dfe1a51680ea45517cbacc938d2bad55ae36ddc4179267dada6381c3999c3b517a92f35957ff75c02a2bfcdc8ac34a635914cb11c3d3ea410a', 'ff8826e9883de7db607696b084cc8c76', 201, 1, false, '\x31b2d843e021f00e', 8, '\x33439718f114491b9f3e72b25cda784b3c4b109cf39f6cc13fdc9392ee4edb3f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 26, '2026-12-15T03:04:14.55743Z', '0ceb3013dfab0530', 'create', '\xc4f31c08852b4eedec608e53d7e0b11b042771c677a209b55baf91cbd53275fe', '\x019e9c985a25886b60b50b659e4901d07fd6f59c30f96cb0d43166a8eda8f53a14e1b5c84bdf9e42e28e91e56fc69a7e3d8e5ff6c9865e9a58a72a87d516a7720e', '1676e3b9625f339087b30d8dd9ce7d8b', 201, 1, false, '\x31b2d843e021f00e', 9, '\x41f97647e070fc9b128208cb2833605971bdd866df5805daa6034cf1f153c8bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 28, '2026-12-15T03:04:14.565772Z', '0ceb3013dfab0530', 'create', '\xc4475bb6ad34133f80a50f7276f8d84409c9eb54fbfe3cce41b3f8e0ef7b2f6d', '\x016bc747b549a04fbdfabb91996083a8aa338f7c52e0aeaf0c25e598a9b5a634c89529dc5ae735216f25ff4bed53b8189c8908bcee420d53994145e0d3f6c29400', 'b89f33b7760d35302400a25047b8bb0b', 201, 1, false, '\x31b2d843e021f00e', 10, '\x8e71f58aa59dcf0507ce6ca5098ad5218420838c4c7389fe1f31b3eb1deb1144', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 30, '2026-12-15T03:04:14.573974Z', '0ceb3013dfab0530', 'create', '\x6a4f624a61cb7667fc62475a952620ab67194d43684775d970c69b5d0e03c1db', '\x01503e3d4664f9287189c9225651915282a394ec8ffdb1eae6344ab1aca3593f3a37985143ee07b743886f56ef9cce74f81c2051d9455fd75b46abb9c5e93f6993', '680b0d27bf62042b88a785d27deba1c8', 201, 1, false, '\x31b2d843e021f00e', 11, '\xa7dff49710d1271b9dd0db0ac3dbfd09c4d62e1488b05ee8952e20655ca22c1b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 32, '2026-12-15T03:04:14.582029Z', '0ceb3013dfab0530', 'create', '\xb4c54a2883f7446da0b2ff0731aad29316f3ac75f1a1e5a4deeb19d9d0d20995', '\x01ae2e29003345374583c9ac73250726b14d84f7edf64b83de20a97bc60c8c34697d26341635d77d0c8ed34d7f4a37843fd6465250d770c7e5a59f0e77d8585c28', '7c22f8bdc2ee9a30d8be853dcf6561b3', 201, 1, false, '\x31b2d843e021f00e', 12, '\x4f2bf1fef8936cbe589385d0cbc4db6ebd3e76f8b63b06bd3ea498bd1510d945', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 34, '2026-12-15T03:04:14.592328Z', '0ceb3013dfab0530', 'replace', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01374d62427fdc00d066122a2839142985f5332434a57e4f1c4fe77e0c63508b25699e0ce94b86f4bde51d151598db123bdac44d327ea1faa545bc15d7723e684d', 'f1b65081494aac551de8dbe850090041', 200, 1, false, '\x31b2d843e021f00e', 13, '\xdf784a343ac193df5b4aaffccceeb54a42965b060cba994a91a8cc111e019431', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 36, '2026-12-15T03:04:14.604714Z', '0ceb3013dfab0530', 'replace', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x015315e85c95dc3aa998d11304f35aee85b802b0ecf499b1292e5e7409368a515a846fdd22e1422a976441a42d8b15a005f1cd3a62afd897cfd1fd55053a2eb55b', '318d30cfd5712f10c39dc0916579ad54', 200, 1, false, '\x31b2d843e021f00e', 14, '\x63d67baa99122e039940e2a75096e6a0e1282c1f285bf1b72785394df1c02915', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 38, '2026-12-15T03:04:14.610905Z', '0ceb3013dfab0530', 'delete', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x01d3ec6fc36ea076934398f0316c6b1a0e86c5ac1d9903ee736367d00465f5fe7ebabc53885e2b63f4ac551a219278d34a9aaaa67cc199632505067dfc7bb4a85e', NULL, 204, 1, false, '\x31b2d843e021f00e', 15, '\x96cd7b5bce5769e04ce40197019541e56901b1138eada520588d0988642fc3f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 40, '2026-12-15T03:04:14.617147Z', '0ceb3013dfab0530', 'delete', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x0186508fe035b2056ca23da5232404d7978c951164d7363217e941fb26542f5615593701796da593a37c31dc48eb27fdd17019b9b9706e9c18c6c0c654d44d0d5b', NULL, 204, 1, false, '\x31b2d843e021f00e', 16, '\x4f1806cc01725de637c6bc0d50d098cf5c883510fa746b6a36a1719f78b35ace', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 42, '2026-12-15T03:04:14.622723Z', '0ceb3013dfab0530', 'hold', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x015288c296351e9833fd20c7283916c690a42b14731a4a7423ab1e9f3661eceb944183fa4f14aa74aca15c15a00e8ae35d3a701894f471421fdc35d9c78ed832fb', NULL, 204, 1, false, '\x31b2d843e021f00e', 17, '\xc1798fc6d4002dd5368057712baf573ca3d4aea4ae58e84c3f0d175b44f0e9c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 44, '2026-12-15T03:04:14.626883Z', '0ceb3013dfab0530', 'delete', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x016130b5ecb614b2050c33fcef47948c9d947d9e6f7a35898a50e44674cc49266bed130867ef24bfbf4f049eb72f84b24dbd4c917d849fff097c80f87934dfb3ed', NULL, 204, 1, false, '\x31b2d843e021f00e', 18, '\x7f969a1bd7aa25f9645cc78a9b681253ab37601b426bcf66204a87a4cc88f0f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 46, '2026-12-15T03:04:14.632573Z', '0ceb3013dfab0530', 'hold', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x012f01b35cfa10cb296757a368c7d0962ee1912bd8260b0eec20826f666d17df75207f4fda5c62f861c3366f1733228a364e4ad37d8670b0ac15bc4936a4f20f85', NULL, 204, 1, false, '\x31b2d843e021f00e', 19, '\x7f24591b6f02b315215b92b279c60189595f5d59c46a6bc8f25ecf12659fcef5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 48, '2026-12-15T03:04:14.641774Z', 'd0961fb1fda359fb', 'create', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x017b0895191ad236e16b55499c9b4aa4aa7a547834bb9e9271f6f9ea1c1abe7978e66da91d8db976c13bd5f0be86915ad63c4875a2b9ca80d96b464da7e9728fe8', 'd6c126683a98d958041d5a2f586a0c17', 201, 1, false, '\xd9dcd68abaafa716', 3, '\xcd4c6edaab1a6c80d1285983cc7bf102b05732317978152440654fc2457ff89e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 50, '2026-12-15T03:04:14.650599Z', 'd0961fb1fda359fb', 'create', '\x1c72ad3940c680f5297fa15701edf3129e32c06c1c6a4af4612177fddb6523f5', '\x012d542590d83f400e9bef0d3d208752f1b0e76d2f729329b6d49c054bcd178368d361bdf89db309efe67b543fb3e497bce7775fd1f61af29efea9a07d22ecc612', 'fda64aa66de47a8329bc3c1b868bbec2', 201, 1, false, '\xd9dcd68abaafa716', 4, '\x0863682c1eb11fbca3604eb4eabc21e6c6691c8f57a57dbf4d379b46f17ca130', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 52, '2026-12-15T03:04:14.659387Z', 'd0961fb1fda359fb', 'create', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01d6044804fc88d1b1bbe00831866a1f7f8c5a54396933480bd53d27762623c57110dc38e15e2cb795a381859c1b0aa102ac8198f8da7e3367eab84ff6e59c50bb', '3af8ed34f801cd0f5aee3cc9e1f961a4', 201, 1, false, '\xd9dcd68abaafa716', 5, '\x16d69f24b6bb9b04e0fbc94f5c242af299cc2f09ae083f65fabec8f24444f6ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 54, '2026-12-15T03:04:14.667797Z', 'd0961fb1fda359fb', 'create', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x01a3fecea262e8a6733d811c556ce2eead966204e145ccdb70f1c0d96c122d51225b40b0f0dd11599991f2e3d227169cd9372046ac21bcdb54c520f04e7dc7f8d7', '7a0806480aa717386d33e9ff763d12c6', 201, 1, false, '\xd9dcd68abaafa716', 6, '\x0730c986746d999bcb7b241755566c882d1001bf2549250fbe9de547ee546cb9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 56, '2026-12-15T03:04:14.676001Z', 'd0961fb1fda359fb', 'create', '\x898ec6a9b7cc6510084f11bd462d94a80643252864d11d5d74bc762681127ee8', '\x01baaa273a37b1887aea53c2b875013a29262460f74aa150e025ae082466602540094ea51ae8d7588ca4fe6c3adb67edcfdb90940128b8b9dcb91b89c4b122403c', '6b6e8a87b9876b7658e9aeb00956cd8e', 201, 1, false, '\xd9dcd68abaafa716', 7, '\x3c1f5b0bb22823197ca88bca623f8556ff11fadafbab2b1d960b981ea517a163', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 58, '2026-12-15T03:04:14.683856Z', 'd0961fb1fda359fb', 'create', '\x6429230de61fbff0c9da23f9f3ef27cfabedec04ea497d3b095a9bd1d6a9d284', '\x0143acbfe51afd719c8ce882c722fd74ed49602a9d1494b612e3f9fc2da04d4a9759631cff9a87e9c4cd80ae9608d2953d883b7d4e88b2e3285e7f001658f5b05d', 'ae2c9d7aed0aafda8318e87d067f9b00', 201, 1, false, '\xd9dcd68abaafa716', 8, '\x611e59431a8f9d5347d66923bd39fe5357134f82d03624444d47b016fa147452', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 60, '2026-12-15T03:04:14.69417Z', 'd0961fb1fda359fb', 'create', '\x23c68b848bf873654f0be46db139aef1e5bb1bf756ca635b57c926a0394a975a', '\x0148f2e032753b68a32908cbd55a823f66df7570134a088b3563a2271d77c1b6de6d9ad78b67e03dc8ea084bc9b9d2432799da1a6f4406807110ebe20a53399739', 'e15e24063bf3ea26601debce363683ce', 201, 1, false, '\xd9dcd68abaafa716', 9, '\x7836d3fcbab6f37960ea873a5423eb08bb3a379d2e76a97f1e2f1c3fc2596a87', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 62, '2026-12-15T03:04:14.702342Z', 'd0961fb1fda359fb', 'create', '\x37b2862a9547e304ba934a109f39218e7c7a8d250c410d58a39c2433c5d02765', '\x012bb84e0720026f39bff43aefa403e786229adfee9a53b2f56fc54bbc649e4bcf232a257a2b603247e995fcb71f29cb344ed178fdf998a034efc813db9057ca7d', 'bc374da901aee66cf40b9da57366bb08', 201, 1, false, '\xd9dcd68abaafa716', 10, '\x61ee0a1f3a4e79a2531f1961732666b4245895ebd916e39144d8c63215db1543', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 64, '2026-12-15T03:04:14.712237Z', 'd0961fb1fda359fb', 'create', '\xa68dcfe1ce8c82f8ea2e231de98447609278edca67286e3655ccb7f2ac62c696', '\x018aff7e12b04fc2ba8ae7f21abd3714e077f1896f56332664c15c8c14dcc1ea6e15e7cd773a3b7eac18aced53a04b71da6b831e87be7d57d4c0e74b60e7be662a', 'c6d2723b7d4a09d1e79aa9f567984672', 201, 1, false, '\xd9dcd68abaafa716', 11, '\x52010d30edc819be36bbebcbead53ae8cf50c2979e9070ceb8c448ed50a0cc3b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 66, '2026-12-15T03:04:14.720763Z', 'd0961fb1fda359fb', 'create', '\x659b38ead772f0f3b3fc10dd9021b7a22b353851c2455b61cadb3ed3d0c5446f', '\x01fba3c1466df8d9a632b9988a4be02e1c7361822ee2ab075f646bef25ba408f88bb715b190f2d7c14d818452ca71a6591788f7d7254fb9bb9ece87899084d456d', 'be5cc7a0b72c259a7d0d7cb890c4c2fd', 201, 1, false, '\xd9dcd68abaafa716', 12, '\x551210293f881b2b2225b9a5b21e5a49347db962dc76cae6f4fc32232bcbcd98', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 68, '2026-12-15T03:04:14.729415Z', 'd0961fb1fda359fb', 'replace', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x0177408ba2b11b278a064f687596d38164425ce862a861283f99e1a1afc92eee58ec6e658bc4a7c779a6624355bea1370a2bf4280daf2f364202ac1289cd4b4d53', '8a80c6dd4a15babbb5faf57ebacaee4d', 200, 1, false, '\xd9dcd68abaafa716', 13, '\xccb5a125ebcc3343f8f917a0eb01f19b057d72583c7b7942fe8a21750202d089', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 70, '2026-12-15T03:04:14.734205Z', 'd0961fb1fda359fb', 'delete', '\x1c72ad3940c680f5297fa15701edf3129e32c06c1c6a4af4612177fddb6523f5', '\x01ca6d161fdf54afd4a9a5984c357f8737309d5ced57d25c4f60c6783acfba632289ef02cd7ead3e2f0183fc459538ef0b29aef6992bc88a1eeacc1fd3dec96a0e', NULL, 204, 1, false, '\xd9dcd68abaafa716', 14, '\xfb6611d257303b8eed3bfa78e5e833fab92b8e61c5d4a5bbeaf8562ba4214d72', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 72, '2026-12-15T03:04:14.736027Z', 'd0961fb1fda359fb', 'purge', '\x1c72ad3940c680f5297fa15701edf3129e32c06c1c6a4af4612177fddb6523f5', '\x01371f8460fc3d6be034955516fdd6947a1010970ae6734cc568159bb909e07654520d1d461b4669b0f4947ff79af0fe7f5cf5565b04ac8a0a6983dfb98fa30b9e', 'fda64aa66de47a8329bc3c1b868bbec2', 200, 1, false, '\xd9dcd68abaafa716', 15, '\x2052996f3f291725055f17334f56ae4498c4cb2ecd63f3f8e3e3def1c18104db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 74, '2026-12-15T03:04:14.755557Z', 'd0961fb1fda359fb', 'hold', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01952743af5ec292f96048bc0444aeaef4b73e7e176b1f396f86cb50aa86f3ae0ae60f9fa4f861b8ab5dd3bbb17b75dacd8d7c9d466753b3dec88eaffa188bcc36', NULL, 204, 1, false, '\xd9dcd68abaafa716', 16, '\xdde0e0bacabfe0b335125a6c5e141714c8c6f8204cf601a48241dd237dc46554', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 76, '2026-12-15T03:04:14.75961Z', 'd0961fb1fda359fb', 'delete', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01104fe3da3e9954e092dc590527f47185a70d03df408abe07a727f9d5d4456f7902f4b668acbabc236adad0e318c441dda124ca87405392806f0ac098fbfcdce5', NULL, 204, 1, false, '\xd9dcd68abaafa716', 17, '\x17e6d3d5be13b04c886b39102364950e84af7fb1851b9efae6a76d3c851f8f25', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 78, '2026-12-15T03:04:14.764897Z', 'd0961fb1fda359fb', 'hold', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x015b5cdf72b2c7a7c7816eccb24ebb9280e020c7d1cfe85a7555b1d854b06e67918f0c8716aed942debb6235b4b17179bc1c77e0654ad1706878d23c7c38371568', NULL, 204, 1, false, '\xd9dcd68abaafa716', 18, '\xdf6afffdbab8d9ed3d463b2c9379bcbb135c1d5049b64005ea669bb56f497487', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 80, '2026-12-15T03:04:14.773582Z', 'd0961fb1fda359fb', 'replace', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x010a650b35ccd8d5ee0226d32770ef5ee49e1ebda357709934ce6d284ba357b0588bf102f4c032671160e4f38874e695aec72807b9f52d2afc866ea68bd8a4d2a9', '673bc7222bd2a158768dfa20b81f79f5', 200, 1, false, '\xd9dcd68abaafa716', 19, '\x8f7a9592cc8f3754a7f8c23a2b3a1a347d0e2cdf84258b2a0d88cf8eeac302d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 82, '2026-12-15T03:04:16.584426Z', 'sweep', 'purge', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x01311768b72e10027ab72e7e4d53a1f33160b3a012eb6cf1575d527ae99a655652e93d97960b08b2cbcbc4c45e364f15ef8682b697822483179f907483307a6f78', 'd6c126683a98d958041d5a2f586a0c17', 200, 1, false, '\xd9dcd68abaafa716', 20, '\x80256dce425949e13c2064f4331c19ac2c29b24c2488189674c7d32504124cef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 84, '2026-12-15T03:04:16.945376Z', '0ceb3013dfab0530', 'legal_versions', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01a9326dc6dc405ee26d40f821a5b5b6b5d62c69b457a52f456f98e4429f36cac1bc95f4e1f4929345ea8f961869af783a1ea77d044690d3a8f37a0541759f9412', NULL, 200, 1, false, '\x31b2d843e021f00e', 20, '\x311baad3a1e72222b9b8bb3fdb852c9d3134ba2775fbaa77b6a2c12db240922d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 86, '2026-12-15T03:04:16.94924Z', '0ceb3013dfab0530', 'legal_read', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x017e5f8aa589d5ba8c9df256ce3dc007aea3993f4ce6a5de757f74a875101672bec51d2bc8b95222a2f76042514c9a179299fc2d48b90f89c36242dfa366cb2c33', '1204db485494e45b23fdb85182a7bb34', 200, 1, false, '\x31b2d843e021f00e', 21, '\x18544024a0f65982e9f5ad64ac149fe986d6f375947f1a531fee4ab788846698', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 88, '2026-12-15T03:04:16.954673Z', '0ceb3013dfab0530', 'legal_read', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01a70528ef44df240593dae2f9bb71950ead092fa9d33183c0b7e884827dedf631d9417547ecaef0734b2feb7eba1cb7d275abe271cd2668c7450211993b5e6cbe', 'f1b65081494aac551de8dbe850090041', 200, 1, false, '\x31b2d843e021f00e', 22, '\x49c2d8e0d23c17ecff95f3d0a72a2f30a6741b9f5e38fe5d1fefe568e8997144', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 90, '2026-12-15T03:04:16.959558Z', '0ceb3013dfab0530', 'legal_versions', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x01855d0106aed965936ea9e5618a7a96be338c8fd63424b41d914654c7c6928550d19b56f303095ba2d92ab8b2d04a4b4b9de18d6402f8260924b8c55be7c84d23', NULL, 200, 1, false, '\x31b2d843e021f00e', 23, '\x33f75cb4dec9408f296ae187080bbacde394fe0f9577b066c4bb14fa0dc3ae7e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 92, '2026-12-15T03:04:16.962972Z', '0ceb3013dfab0530', 'legal_read', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x015b9c6a37731f90f0efd4c4286e7e078db63706d3e8ef85f8b4ae42fbcfe0ea996b809c08ff98a1276c9cedcb060c3937c6f8542b7f07efad46cd221c063d87c3', 'c453a47871fb509a1281ecfc44ec6d23', 200, 1, false, '\x31b2d843e021f00e', 24, '\xbc3d8e381727d65c06ce4e4650343d3d2b0a6ca71d3f4c4b3d15755eeebc24bd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 94, '2026-12-15T03:04:16.968345Z', '0ceb3013dfab0530', 'legal_read', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x0150a52dba9bc0c8c488bdf3e2922bd0c88071928c79de8b1441db2c2dbab0ff3b1c150a455e12740da78109a9dc2372573a482267bf89d5faa396d7aeda54795b', '318d30cfd5712f10c39dc0916579ad54', 200, 1, false, '\x31b2d843e021f00e', 25, '\x404798210708811d6badda87caac1c0aab2247e991917bc71e711b5f674c050b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 96, '2026-12-15T03:04:16.973261Z', '0ceb3013dfab0530', 'legal_versions', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x01f057546606fcb542ae42e98c76bdbc16c68278399f992ebd610425d3c074c39163947ef778c9d6d8631b3356f6cc8d6e8193f23667b3156b2c91159d3999bb98', NULL, 200, 1, false, '\x31b2d843e021f00e', 26, '\x6c8d0be0fa0333e7edaa392b851b5f4df829c45099b388dbfebc7a6d9929f051', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 98, '2026-12-15T03:04:16.976582Z', '0ceb3013dfab0530', 'legal_read', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x0147a00af0d844dff084f13a86a707b80b4f9b26243524d260ca96a7dfe3b9bb2642e081a0bd0b62a358e4c6545ef40780b32694a8b6646e9be2c283f0231b98e6', '75f08eb28dc372750c81dd387e385d32', 200, 1, false, '\x31b2d843e021f00e', 27, '\xf16a2fb86e65383de6628185f0b69c9a7ae93a29b9ae788d9aea1631ff84a958', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 100, '2026-12-15T03:04:16.981581Z', '0ceb3013dfab0530', 'legal_versions', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x0157f1d7c395d0126f2969ec94808b29ed95015c0d899650e45ea2eace8adf0992a4f1417d2354de5798aef46c93f6eb5508dd2b1a447067b3fb95f4a85d160147', NULL, 200, 1, false, '\x31b2d843e021f00e', 28, '\x51eef0d6a788ed44d10a8a6af263b6ac7812182b82e857e5ec4791fc8ce8f7e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 102, '2026-12-15T03:04:16.984872Z', '0ceb3013dfab0530', 'legal_read', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x01b81a589762fa18e475ca5c82aa693fde08d2389ac98b744f66455e63843fea1d3d3b7888453cc259be71bc438f53559a307426fb477176961c1b772201eb89d1', '2b4778c4ad8e2b48e9f2b67da556fc4c', 200, 1, false, '\x31b2d843e021f00e', 29, '\x8087a090b302657378c6d3db4dc9c874b2be23f37058429ca1b4af8102707faa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 104, '2026-12-15T03:04:16.98949Z', '0ceb3013dfab0530', 'legal_versions', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x0102db7f0a25a740a2c69f7c88f65b079b9eb9ae3eb86aeb3e84b6d91018c778c10140b6b49f4c4a3f1970f5cf799171f07363be0f09dc2d06257b03a5dfcdc1c6', NULL, 200, 1, false, '\x31b2d843e021f00e', 30, '\xb5b93100f66346851899a5c4aac9de78f8d9cf00859bce5621a4a98c3f0d552a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 106, '2026-12-15T03:04:16.992736Z', '0ceb3013dfab0530', 'legal_read', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x0178d503c089aa550a0172209320305ae8c282bf117d37a07cfdaf603555371709572c9bf36c70002a01372b700b7332113b70eca82fe19770d1028e40841a46a5', '3f16593cdd6d10c65ef7966d62314e4a', 200, 1, false, '\x31b2d843e021f00e', 31, '\x1e0d9089f5702ec7e8441c4aedd1187ad7efee5469e359a530d2cb7f7fe8cd67', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 108, '2026-12-15T03:04:16.997306Z', '0ceb3013dfab0530', 'legal_versions', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x0118909b5f4f57813528985ed9754db4f92cbdebe918f3a10053ed00d57be0399991b5a08315b6555592974c5e0b888ec5d99fe69cee1ffd09e27d0c33e521ad84', NULL, 200, 1, false, '\x31b2d843e021f00e', 32, '\xaa6d4db235e5052d8b54c654547e94fe16c644e8404efca2396d7c7b4254d084', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 110, '2026-12-15T03:04:17.000499Z', '0ceb3013dfab0530', 'legal_read', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x01f0128c390e60b5599d9c4c160f16453d3c269bc18f8903a1ebce3746da4ecc09c2a0fb4b7e8e0dbb3d79853c5726529a2cc860db53a0621e2228754be62cfa3b', 'ff8826e9883de7db607696b084cc8c76', 200, 1, false, '\x31b2d843e021f00e', 33, '\x8c026c7ffe9b12ece590f8be44e8eec4fd7703b3fc3463e87e3be46dda0bd9cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 112, '2026-12-15T03:04:17.005057Z', '0ceb3013dfab0530', 'legal_versions', '\xc4f31c08852b4eedec608e53d7e0b11b042771c677a209b55baf91cbd53275fe', '\x01a710fc98c5eba233a29cf7885075e8660b9db6a8348c4d3be557b91eb748aba4e5507586fd63895a98a2b7ee49deabe9f6fd8497c1016a5b4f04e4e89adcbdb9', NULL, 200, 1, false, '\x31b2d843e021f00e', 34, '\x322a874018a80fc8dfede88a1a2ebc75f2fee992b5eb0bb794260aa0e2f2cf13', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 114, '2026-12-15T03:04:17.00833Z', '0ceb3013dfab0530', 'legal_read', '\xc4f31c08852b4eedec608e53d7e0b11b042771c677a209b55baf91cbd53275fe', '\x0170d270570eeaa93c63637cc9eaef7a40bcfb5c6d62815ef8e93227921920ad186108d0c795083581c14b98352d52db5a993e585878f1599370f0f03edc704947', '1676e3b9625f339087b30d8dd9ce7d8b', 200, 1, false, '\x31b2d843e021f00e', 35, '\x090fd874d9b9c790aaf3295597a6921a4ac46d9e6caae6212b643f86142a32b3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 116, '2026-12-15T03:04:17.012843Z', '0ceb3013dfab0530', 'legal_versions', '\xc4475bb6ad34133f80a50f7276f8d84409c9eb54fbfe3cce41b3f8e0ef7b2f6d', '\x01394916d722a6c8fdbae8e5222f5a6efa2b1cc3dc4488257bcf19626b01dc50c5a58504a03ca103e0d4ac2a282dc58df17beb605c6964dac324627f3cab809c0b', NULL, 200, 1, false, '\x31b2d843e021f00e', 36, '\x6624760c8f3fee9349f68848d6169a393af887818ce483508e04ddac5813b8b2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 118, '2026-12-15T03:04:17.016127Z', '0ceb3013dfab0530', 'legal_read', '\xc4475bb6ad34133f80a50f7276f8d84409c9eb54fbfe3cce41b3f8e0ef7b2f6d', '\x0120e8052bb34297da6c5991f3cc1b6215e5e0af8a849d1426b5232ce8bda7731725c01ea292224feff364bc6db82ad1129932d30e453ca0223eea61fcc3c7342d', 'b89f33b7760d35302400a25047b8bb0b', 200, 1, false, '\x31b2d843e021f00e', 37, '\x8c7bc1da89acaa6129cc8d44d1b8345b4bd4135416e0f3733c75893d3147a746', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 120, '2026-12-15T03:04:17.02039Z', '0ceb3013dfab0530', 'legal_versions', '\x6a4f624a61cb7667fc62475a952620ab67194d43684775d970c69b5d0e03c1db', '\x01ee2d86d4960a8963326b6bfbfd531984acf860bae831adfdbc474ba893746701698c46992b91ddb6f01f653af6efffc1e643ec8241fd2bf5d94e9de7d441ab34', NULL, 200, 1, false, '\x31b2d843e021f00e', 38, '\x57f38305daca46c364c6824d1c23be28847c09853e77e764101310f0183beec0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 122, '2026-12-15T03:04:17.023596Z', '0ceb3013dfab0530', 'legal_read', '\x6a4f624a61cb7667fc62475a952620ab67194d43684775d970c69b5d0e03c1db', '\x01d88fa06bdad067f3738e2a3b4f9f3716bfcf410dc9da0bb322d45d16203875a59270a6f99731028acdbac53bbf3e76d750998dd8ec45577227dcbae141dc6bfe', '680b0d27bf62042b88a785d27deba1c8', 200, 1, false, '\x31b2d843e021f00e', 39, '\xc61330778e11f3a1951fd853f70276a891cb85aa5f1ebc84be4f394de41bbcac', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 124, '2026-12-15T03:04:17.028494Z', '0ceb3013dfab0530', 'legal_versions', '\xb4c54a2883f7446da0b2ff0731aad29316f3ac75f1a1e5a4deeb19d9d0d20995', '\x01541eecfbccc68ce23e7566831d28a508c8a234aa20873097ef5a11c11362601a9fc199d328c2bec835edd6b7469dc78e6d0ec9b5f35483d46ad5b25651f8da16', NULL, 200, 1, false, '\x31b2d843e021f00e', 40, '\xf29b094bc16ed7be413d0430f77ce016c45b1c755f4a9176ab079faef89d22f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 126, '2026-12-15T03:04:17.032342Z', '0ceb3013dfab0530', 'legal_read', '\xb4c54a2883f7446da0b2ff0731aad29316f3ac75f1a1e5a4deeb19d9d0d20995', '\x01b7754b2bbc5a261f00d531787ade846269e0045f957e7b7bbbeae77ef1c6f8b0f6bd94521f47c18c6dad0dcc2a0df5f7358589ca4cde8b0ec955c328227c3f69', '7c22f8bdc2ee9a30d8be853dcf6561b3', 200, 1, false, '\x31b2d843e021f00e', 41, '\xef8591f2ffcce879a186cecbdb12aed9a422cb545c3160f25f58148220fa939e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 128, '2026-12-15T03:04:17.03721Z', 'd0961fb1fda359fb', 'legal_versions', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x012ee9c88333ee470855c5f0cd2b92caa6c5baec00c5fd7e80d54bceceac4c96e0ca8743edccbd25a94c69aed84c965dc4bfb49cf6ab014992038db9b8040d8933', NULL, 200, 1, false, '\xd9dcd68abaafa716', 21, '\xcdba867cf2e2ed3a50abb60755f3479e0348b7d0841b7d3635a0e2a3f14a7e58', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 130, '2026-12-15T03:04:17.040977Z', 'd0961fb1fda359fb', 'legal_read', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x01d2336e5ecb156ff4373aeee7297031dba008a639be8f4be2c3acfc9f0ee27db54aa1dd3e7a0e5be6c89094e62e8042b3d66d94eb8fb7cafae931b5340b62e2bc', '8a80c6dd4a15babbb5faf57ebacaee4d', 200, 1, false, '\xd9dcd68abaafa716', 22, '\x417cd8498fa22e00244aa64db77469a65fcdeebff0cf1103bf2e69b989c44d0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 132, '2026-12-15T03:04:17.045807Z', 'd0961fb1fda359fb', 'legal_versions', '\x1c72ad3940c680f5297fa15701edf3129e32c06c1c6a4af4612177fddb6523f5', '\x015f83318740531b708acad3092adabb0fd2046bf56587200516eb8246ff6bf79eb46f275c0fa58591e0a87dc8432a909bbf2171ba0291286d30d44875330ac98f', NULL, 410, 1, false, '\xd9dcd68abaafa716', 23, '\x1d51239d0e504de042785c7d9e4edc24ae0644c4e0f1532ffb82e8d1c7b4cd81', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 134, '2026-12-15T03:04:17.049026Z', 'd0961fb1fda359fb', 'legal_versions', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x018e5367b473daee6fdc6236b630e62189e4911e24fb0d1c589f8902fff68624acd26c7f43b3fd8e8ed0dcd2eae1db02f5d42ad2cfb9d556f13b90db1d8d2cbfa5', NULL, 200, 1, false, '\xd9dcd68abaafa716', 24, '\x6e605f1d9a7306393062d431d499616ba9fa5f9cb575e82150efd5c77c2f5436', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 136, '2026-12-15T03:04:17.052664Z', 'd0961fb1fda359fb', 'legal_read', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01970785f2728f4566facf5323433313584abe79272c5b80fe2b4ebc9f5ee6b3392b43e36f56f9e6e2ee23345a7b97239e082449676d9e0cdf39bc9efe05fc0752', '3af8ed34f801cd0f5aee3cc9e1f961a4', 200, 1, false, '\xd9dcd68abaafa716', 25, '\xc3e7835eceb3ebac700f7b26924f1f813cbdc9cde728635092e5c12cff83f2af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 138, '2026-12-15T03:04:17.057655Z', 'd0961fb1fda359fb', 'legal_versions', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x01da2ae2507229eacef727a25f40106145d2b467ff5772bd891592f30e50e495ff95d0146fbb14c4250f25befb11ca83c28abc41febff405955cf37de536c8880e', NULL, 200, 1, false, '\xd9dcd68abaafa716', 26, '\x3011a0403535f6329f7898c632a72c1e9be4baad2389bbb6a6c8681d86e7b31b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 140, '2026-12-15T03:04:17.061286Z', 'd0961fb1fda359fb', 'legal_read', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x01c7e60c1924ace94a3afc2cf9a6ecc24d8837184b1602db3f48d6585dcf4f5c9412a77f1bcd92b3469f7c8f762521692dc005fb24110ccc59d39016b77369f0b5', '7a0806480aa717386d33e9ff763d12c6', 200, 1, false, '\xd9dcd68abaafa716', 27, '\xce892a57e46b2f55ba6373511460d9b10456d98f331232488996ccef47d9672a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 142, '2026-12-15T03:04:17.066085Z', 'd0961fb1fda359fb', 'legal_read', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x01f361950f5cf7ce24b3c8a3286fcacfe3246ba5a94a02ac6d11c2e4c2b181aa40786d55e3e28da96ed876a365a4e2e3712b96e7257bc220a47cd30daa4b757be1', '673bc7222bd2a158768dfa20b81f79f5', 200, 1, false, '\xd9dcd68abaafa716', 28, '\xfaeb96659ab9de628e69ce639ef7a9700c574ab663b5edc42fd4814374f8ec35', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 144, '2026-12-15T03:04:17.070937Z', 'd0961fb1fda359fb', 'legal_versions', '\x898ec6a9b7cc6510084f11bd462d94a80643252864d11d5d74bc762681127ee8', '\x016d2e5f6cbe74a325e73551a8d68f838fcd2bc33d27b6dcf4b51a14409dd37f904e882d36f5dbc6ee503bd374ac64811d863a6f0e5f4233d0b4f79a3c2a5900b1', NULL, 200, 1, false, '\xd9dcd68abaafa716', 29, '\xb6712cfdb17427147d9f18d60e8604db9360f20c86fb72de92232a635a72e032', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 146, '2026-12-15T03:04:17.07451Z', 'd0961fb1fda359fb', 'legal_read', '\x898ec6a9b7cc6510084f11bd462d94a80643252864d11d5d74bc762681127ee8', '\x016d61e40fb925bd710d25b745a9cebee3f023cca4e2b10c8371aca2cdf569c73cfa0429ac6c8005cf2640bf8b8ecc08ef8ae1ab9d2794787cbc2f4c6862b41c24', '6b6e8a87b9876b7658e9aeb00956cd8e', 200, 1, false, '\xd9dcd68abaafa716', 30, '\x316546bda40c54ee0ff15d1862670a062d29a746f07c56ed33e5e8f5091fd516', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 148, '2026-12-15T03:04:17.079167Z', 'd0961fb1fda359fb', 'legal_versions', '\x6429230de61fbff0c9da23f9f3ef27cfabedec04ea497d3b095a9bd1d6a9d284', '\x01449bb02da1780239daf57d3b5af5b6e1ac7fa2ab711fea86de58142be5b20b85cc11a43ee4ab36627b23816aa6b4dc6929cfe38751230f7e714aeea58e8f8ece', NULL, 200, 1, false, '\xd9dcd68abaafa716', 31, '\xd96f522017b0f8c1083a91634a2b7bb4db041badc55874b322f74bc956d30f3c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 150, '2026-12-15T03:04:17.082684Z', 'd0961fb1fda359fb', 'legal_read', '\x6429230de61fbff0c9da23f9f3ef27cfabedec04ea497d3b095a9bd1d6a9d284', '\x018b5aed110818c9d24a0b271211b324ae566d5aac1bb1660c6a06cc92a0831d13c309012ba775fe3161d34b9311826cc419004a5b568baf7306ff31448cabe175', 'ae2c9d7aed0aafda8318e87d067f9b00', 200, 1, false, '\xd9dcd68abaafa716', 32, '\xf8ffcd1f9031b055c031d2451e448f3bbf83cf897d601cc940b38ef858e6c206', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 152, '2026-12-15T03:04:17.08742Z', 'd0961fb1fda359fb', 'legal_versions', '\x23c68b848bf873654f0be46db139aef1e5bb1bf756ca635b57c926a0394a975a', '\x015b7a9c726503b5f1aa590ab1249c11c45d9b6f0b6d20b50704d27c09bcb268687a7e433281f5a8aa0c4ea9884b4b65230240633b8b42e291e76771c43b44fc88', NULL, 200, 1, false, '\xd9dcd68abaafa716', 33, '\x0490db88987f859a92f1cb6171996e6f9ae036ad4464244e2f08eebeb0f08b03', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 154, '2026-12-15T03:04:17.091169Z', 'd0961fb1fda359fb', 'legal_read', '\x23c68b848bf873654f0be46db139aef1e5bb1bf756ca635b57c926a0394a975a', '\x01c59aec45ca6b2a4b26929d45c35796046e2b80c21313686eb84797f3d60716ef99f27b8fa8c3ac45659210be508e67e1f3bdf5e3cfc9aec6422f46861f812c90', 'e15e24063bf3ea26601debce363683ce', 200, 1, false, '\xd9dcd68abaafa716', 34, '\x4fee98bacf7ad63c6f5345f050bee0fc9eb521f6f48313cd8555abba37fea019', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 156, '2026-12-15T03:04:17.095868Z', 'd0961fb1fda359fb', 'legal_versions', '\x37b2862a9547e304ba934a109f39218e7c7a8d250c410d58a39c2433c5d02765', '\x017cd335dacd60402f5b08c025e3b7de665deea5742efa295a0928ed96a70a3aca52720678eceea22af7e16b08a7fe89a2fc3079f40b8586b88f8136b706a9bd13', NULL, 200, 1, false, '\xd9dcd68abaafa716', 35, '\xe3fa8d35bc8373b271c334d388f5dbf5ab9c2c2594b34bff4201ef58e1096eef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 158, '2026-12-15T03:04:17.099425Z', 'd0961fb1fda359fb', 'legal_read', '\x37b2862a9547e304ba934a109f39218e7c7a8d250c410d58a39c2433c5d02765', '\x01ab0b506b35ec5296f818feaa44405422230ae79a973beea8d26508c0002c26f908a4b64491f1158623ce45c3dc4c55216b81d16b6550b460d838abbbab208ef8', 'bc374da901aee66cf40b9da57366bb08', 200, 1, false, '\xd9dcd68abaafa716', 36, '\x8504ddcb61907269b8cda3a119b6320db31ee71b64625ee24322ece792141bf4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 160, '2026-12-15T03:04:17.104224Z', 'd0961fb1fda359fb', 'legal_versions', '\xa68dcfe1ce8c82f8ea2e231de98447609278edca67286e3655ccb7f2ac62c696', '\x0170c262a8b63e061585a305a75d5990014ab89ab5ace1232cbc04193230d54164793bb064c955a88739cefe3ce150be294f10be6a57ef80ca61b3919992c55c92', NULL, 200, 1, false, '\xd9dcd68abaafa716', 37, '\x8e71d269658edccdd2362cffb04bc0f1a32ca0e2664d03e639b84794c4b8def1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 162, '2026-12-15T03:04:17.10816Z', 'd0961fb1fda359fb', 'legal_read', '\xa68dcfe1ce8c82f8ea2e231de98447609278edca67286e3655ccb7f2ac62c696', '\x018fc82dc1d82d0b99f8b98792b83d730385e85076245a9b30b4df5417518b36e354e34cdabf0c65f1467a1a1190861a0576ec12ff594c9f80daca2a9810773bab', 'c6d2723b7d4a09d1e79aa9f567984672', 200, 1, false, '\xd9dcd68abaafa716', 38, '\x6b94f6c648ab5cb8ef0b62a2dd2c349850625ba4d7ef6ec382f5c91147af3162', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 164, '2026-12-15T03:04:17.112792Z', 'd0961fb1fda359fb', 'legal_versions', '\x659b38ead772f0f3b3fc10dd9021b7a22b353851c2455b61cadb3ed3d0c5446f', '\x01dcb6cff18b2b9d4a111fd27113c3085319950cb7d0427225d41b4024eb08658f0efc09fb766ea8930fd1d670913c5de714e0c78709391eb8a504507bb046f0ec', NULL, 200, 1, false, '\xd9dcd68abaafa716', 39, '\x94fdf0d96baf5deadd083018ebc085c7962a8bc0bd73fd3d9c448ffb2c281aae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 166, '2026-12-15T03:04:17.116324Z', 'd0961fb1fda359fb', 'legal_read', '\x659b38ead772f0f3b3fc10dd9021b7a22b353851c2455b61cadb3ed3d0c5446f', '\x01b70497cd07100470a00724479fdbecd5ca4c0c13cf65b6ae673b914a10ec62d13365236122acd8d53ebd0d1c1131d3b1d6b6d4b5076bbfcca916f1a0ba60c45e', 'be5cc7a0b72c259a7d0d7cb890c4c2fd', 200, 1, false, '\xd9dcd68abaafa716', 40, '\x29775559b616b855f223b8b297c5c8473d0c551b8716e4c515d42b52d87b66b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 168, '2026-12-15T03:04:19.366862Z', '0ceb3013dfab0530', 'create', '\x68c2f014deeeba48d8864574ba2f098b4685fa83946ea93824216f2d09c8b26b', '\x01cf54552960232cb478f70d1071bdccecad7848cca4a6a31d9ecd8d83d2954a8f256f7fe6c93cf9ffcf5e3066002c7b16ceb19ddd29ce7671e55b291bd6b2b5eb', '9236d3943ec4d9df389aad5f51592bcb', 201, 1, false, '\x31b2d843e021f00e', 42, '\xa45c2c029543210bd1a144539d5169dbc1490242f731f1e289016a101a421bd0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 170, '2026-12-15T03:04:19.377398Z', '0ceb3013dfab0530', 'create', '\xe374adcc99e02273ceaa4f82e30fe28f901c841656ec30b7a530241b8bca0250', '\x01b3f63d4d7c702a1ab1914f01253c27c1706b56ac81151acf6fdc929d6a4af97cdcc819a069836cb4b8c3e43340f9c22c79fdb01b8cfbb8f199349d6f5e76b90f', '199cfe78370e232447bfb2e40c1c502d', 201, 1, false, '\x31b2d843e021f00e', 43, '\x8f64a7fe4d18d775e7ed606ee4b8df59c8b910949b422ec55782c8e145c40929', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 172, '2026-12-15T03:04:19.387206Z', 'd0961fb1fda359fb', 'create', '\x604d0edc78a03d28eb91f66b212a6cc13a3327df17b4172ef61864169da116da', '\x0124a72be073e67aae16210f229bcddb899103320ce5c6ce5a68922a3c8bb810722782bfa2bf4f0ea058926da1b71a50fa27a4811f5bfb5534721c8135399059fc', '33ab6cc94737649bba0fd9dec7bc5089', 201, 1, false, '\xd9dcd68abaafa716', 41, '\xf41b2b3cc2b7ea9a86e76d9c06aef6b2b872f7b988bf6f07825f877794804933', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 174, '2026-12-15T03:04:19.395945Z', 'd0961fb1fda359fb', 'create', '\x248ad49cede6504e9c7352bc288df6c466f5c079e938a8bd57727543ad66769a', '\x0128b8e3cf2f6220133000c227a4a7e30a29063caa7dc9abd11fc7be7230e222fd281990da1846968b04cfd1fda4d28fabf9d74c0c90b5f99a53ac6ca83ff31c43', '06014dc666e8af8df19163e98c1d7e4a', 201, 1, false, '\xd9dcd68abaafa716', 42, '\x8de2782a7db4552a2df46565dd85b3eb4929d291c162e26ecba5ca7658154d27', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 176, '2026-12-15T03:04:19.400095Z', '0ceb3013dfab0530', 'legal_versions', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01c3f2eafd200a186907c0bb190efb458d04a5af92458febbe53ba6ce954a658d7e197c765213a6a6726246d3353e2936fdda5eeb2942a0a78f759c9e646cbd1cd', NULL, 200, 1, false, '\x31b2d843e021f00e', 44, '\x06ab13241eed72fae4ae279d0e78ae14cb4baab091b6ea6577d5c8944dc3f8a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 178, '2026-12-15T03:04:19.403615Z', '0ceb3013dfab0530', 'legal_read', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01665f2ffa7fbacb4892554b8b253c85829dc681f2637b2b7613ef8289d86e04ddcd2d8515f97183b037ce1422425e616caeaa5b2ffef1fe4c438e902a5cd59c73', '1204db485494e45b23fdb85182a7bb34', 200, 1, false, '\x31b2d843e021f00e', 45, '\xae8665b8ac53692655b18a31f7a775495b8099ed88f87fe0209d0b3c6bf8a3e1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 180, '2026-12-15T03:04:19.409797Z', '0ceb3013dfab0530', 'legal_read', '\xf0db8105cfab87a5c2d6581f124c4cf4972bae3e809d0b977a4e536924cf22d6', '\x01c745d3d40425e62407fc100323db2097bb892fd41d303857f73ad0c24747a114756a6058c6c1aaf414c390371be1ac61a3f5e75175623abc9432033dd017928c', 'f1b65081494aac551de8dbe850090041', 200, 1, false, '\x31b2d843e021f00e', 46, '\xf2b7dddb347197ca586d9a27e0161176b354f2911150d3635d9000a7eb41ee36', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 182, '2026-12-15T03:04:19.414356Z', '0ceb3013dfab0530', 'legal_versions', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x01a1e2e69df8e8c4320ed44b6306f779adefce49787a20a3d1580793c6754b8f40a0124153b5388c58674e5314b2e529037be36a3b453d90e062e9c2c17c782344', NULL, 200, 1, false, '\x31b2d843e021f00e', 47, '\x11271ef009f0dc95286bc12b99b436be48506a4efcaf91e5f4f61f3b5d177591', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 184, '2026-12-15T03:04:19.417491Z', '0ceb3013dfab0530', 'legal_read', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x01ddb4e0b5663ab2087f3b2d120fe81632485ff148766a2bc3d3a259999446435b2e6142458f366725a5b58bee12595c5b54c185e285d99336e1c78b74129f301e', 'c453a47871fb509a1281ecfc44ec6d23', 200, 1, false, '\x31b2d843e021f00e', 48, '\x24f480c7b17fe80521206f993eacf08327b8e766a43797bbd718259fcf5f5efd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 186, '2026-12-15T03:04:19.421827Z', '0ceb3013dfab0530', 'legal_read', '\x1d7f9a3c453420c831d293ef673d65284666f445d71365388d1d1c562480dbaa', '\x0175cb86634e5e6d411342709e06f6d19e7bd8dc651477b130a574fcac141d5e1653970d7f7cff3ddd634f5d282207d4715e4b4f59a89b1d7be36b45b14a288854', '318d30cfd5712f10c39dc0916579ad54', 200, 1, false, '\x31b2d843e021f00e', 49, '\xb7af8bd2a6ae069b9fc22020ab2eb39b7fd7338a78e374b292634715ffc8b78c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 188, '2026-12-15T03:04:19.426049Z', '0ceb3013dfab0530', 'legal_versions', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x01ca616810b9da5da4aa1f6e32fe738dd94dbd5056903788404eab3b119650852a74838703d8a28680cc18548e71c9688b35a1d7e3729fb2bf69eaa70d51e82188', NULL, 200, 1, false, '\x31b2d843e021f00e', 50, '\x9d6790bd0f421ff34b7c30f7947fcca7c6ae3436d0a4aa07a347f9fb5aea8d40', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 190, '2026-12-15T03:04:19.429064Z', '0ceb3013dfab0530', 'legal_read', '\x02f6f33ee7a5117d7adb7fae481da99c6b5eefa56f6da47c267a2143e2653d85', '\x015dbdb6f309732aba7a172a77ecfae6047dc00e9e1c02494209405689a1e62cd155a465e52bc31cf383330d2405bc6a01cfb52ce8f7646e0ebfcc209e803ae603', '75f08eb28dc372750c81dd387e385d32', 200, 1, false, '\x31b2d843e021f00e', 51, '\x9f11d997c7ec42a6fbc6bed32b720e5b84015df2dbd17e31595e0cd4d89e18dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 192, '2026-12-15T03:04:19.433266Z', '0ceb3013dfab0530', 'legal_versions', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x01e0f28139848bb42ae6f3305788670a36603ba20b745be5c2fccb41b9cbf482e0a14254ad0a73f191954594ab92fb7cc430a39a493f9bbd19ddb7831637bfd884', NULL, 200, 1, false, '\x31b2d843e021f00e', 52, '\x0ca79887b6f5bf16758ea555279d06b719e951f5ae0e565e171fcd2a0e08eea4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 194, '2026-12-15T03:04:19.436279Z', '0ceb3013dfab0530', 'legal_read', '\x27ef4d3f19558e82520430e35f5fd1a40c848a7e518859371c275c8cc3eca568', '\x01c9930781da5ad5a199af037ec61f297307f84da4bb57ea0b70702493c9b800295b5994491a68966dfa8351206a398192bd1ec5bde6d7c39a633da9593f7b074d', '2b4778c4ad8e2b48e9f2b67da556fc4c', 200, 1, false, '\x31b2d843e021f00e', 53, '\xe87c24338c2d3f39a7db49c08a0f0a022c67a7286f6f547674ac654317eb38ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 196, '2026-12-15T03:04:19.440434Z', '0ceb3013dfab0530', 'legal_versions', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x0122836fc8dacafbc88cd54fac218e2ef14ec929e9e37e7d25f10bd3a81be6e26a5acb54b4ab9e56aad4e8d7adcdb1a593332c8675b506f6dc181cbfd97c9261b5', NULL, 200, 1, false, '\x31b2d843e021f00e', 54, '\xe8e41d8d97d27aefdb2ab9c6328f4331139e4a30ff087de2fff962b6c239e75a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 198, '2026-12-15T03:04:19.443501Z', '0ceb3013dfab0530', 'legal_read', '\x55d51b3fd5a2699a9d22cdabd8b5b38acbfb293d4922a86ba42a8419a8999f37', '\x0170d26525ea793e30d9c6f312318cd009f486c88f4afb179f476628a2c526ba9a387451b05b034a0b8a9873cc3797c6e9cecfa75efd5246d9567b50c30bc76fdf', '3f16593cdd6d10c65ef7966d62314e4a', 200, 1, false, '\x31b2d843e021f00e', 55, '\x8270debc8fae8036e173b43e0238e92bfa5344d4b5df60bd4bef20e0ca812e83', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 200, '2026-12-15T03:04:19.448485Z', '0ceb3013dfab0530', 'legal_versions', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x014d292f65f489b53d96b9ac9a2f00532148827cb94146451973fac00f85b9c2574e336b6da479f9e0f418f39cfc775f6e8373f80cda3b044a9909a3ef6d586aa0', NULL, 200, 1, false, '\x31b2d843e021f00e', 56, '\xe7cd7343cda71ae190ddebbabf7dc68f2036e48f4f1308392a63fbae8fc265ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 202, '2026-12-15T03:04:19.451927Z', '0ceb3013dfab0530', 'legal_read', '\xc380a6ff7fe2511302cf6549ca60b6436c852e1a61cf24b128bf3083cb02cc1c', '\x01006f655b3105f4e44af122079cb5b2a44ed624ef9bcafde45ae3ccfb74cd64b359dedcce2573de7973fb1a534c3344e63db99cfd2a922bc5513f93028ad711f1', 'ff8826e9883de7db607696b084cc8c76', 200, 1, false, '\x31b2d843e021f00e', 57, '\xd03c99a7e7c6820b8652c2a4d89738f26657af717905d143ea6ed47766a1a62b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 204, '2026-12-15T03:04:19.456186Z', '0ceb3013dfab0530', 'legal_versions', '\xc4f31c08852b4eedec608e53d7e0b11b042771c677a209b55baf91cbd53275fe', '\x01223482658b96264d6022566ea5da35514d7aee7e94e9afd073ece5061c270fa0e58760d2e1f8a34d1920a5f50e9dcc6d441beb55bc7899739a455b1291f76986', NULL, 200, 1, false, '\x31b2d843e021f00e', 58, '\x260c688ef1acdf6e2b909f6dbbefff43468f560825dda1b96eb251b442e27c33', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 206, '2026-12-15T03:04:19.459721Z', '0ceb3013dfab0530', 'legal_read', '\xc4f31c08852b4eedec608e53d7e0b11b042771c677a209b55baf91cbd53275fe', '\x019175fc436f20e43b11634bb6aca3f321d7b2552eb33b16941aed5949ffe4de95de0e314ca2e97160814ccb1f892a6258e05ee8f857bd43f4038f33dbf3794fba', '1676e3b9625f339087b30d8dd9ce7d8b', 200, 1, false, '\x31b2d843e021f00e', 59, '\xee297dbeb5b67f1d61429428be2d0a1fcf7d0cf522ea75f63d808cbf8be5bbfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 208, '2026-12-15T03:04:19.464018Z', '0ceb3013dfab0530', 'legal_versions', '\xc4475bb6ad34133f80a50f7276f8d84409c9eb54fbfe3cce41b3f8e0ef7b2f6d', '\x018e564564cd70e5c96e47b891d64713ce9dbc6e86ec14643023a8e69806bd9de5d3ef0ebb5e246b608e9b34272b7f754b4226c31da4147626c1e9dff2746faa88', NULL, 200, 1, false, '\x31b2d843e021f00e', 60, '\xd7c3cd4401ce9b1702d2f48dfa767d73034304c52b611003f276c3059b0de13c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 210, '2026-12-15T03:04:19.467043Z', '0ceb3013dfab0530', 'legal_read', '\xc4475bb6ad34133f80a50f7276f8d84409c9eb54fbfe3cce41b3f8e0ef7b2f6d', '\x017264321c79eb6c4cb5b11d224cba573fc2162a2ae2ad98ed3edf75a399487446f81d985bd5c15526cf3f42bbaf96cc9fffd5631c27deb53826a0eec5a3ec9d1e', 'b89f33b7760d35302400a25047b8bb0b', 200, 1, false, '\x31b2d843e021f00e', 61, '\x7997a6eecd238f1dfd1607965af7aa77bff3f7ef6aca8cb608a2cdfb87db93e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 212, '2026-12-15T03:04:19.471122Z', '0ceb3013dfab0530', 'legal_versions', '\x6a4f624a61cb7667fc62475a952620ab67194d43684775d970c69b5d0e03c1db', '\x014298e44d90fcc493068624d5d19d0c1c776220458a0dbb8f21d47d52924ade435d804c55684ec4db996bbdf7746fe1bf932440ef1c05e10f863c1bbedef0cfc2', NULL, 200, 1, false, '\x31b2d843e021f00e', 62, '\x79c39b183089ad91a2cb93aa9aaebc89a6d885bfe3d40f8ab700f7c04b4a09c0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 214, '2026-12-15T03:04:19.47412Z', '0ceb3013dfab0530', 'legal_read', '\x6a4f624a61cb7667fc62475a952620ab67194d43684775d970c69b5d0e03c1db', '\x01c69d33c283f1600e734c8ce64c3a9305785d6ffd1f01d42cad5440318286a0d1d9bd537a754e9c94b55b380813fd0f32c1792fe7e7394cbbd964c59691205d6b', '680b0d27bf62042b88a785d27deba1c8', 200, 1, false, '\x31b2d843e021f00e', 63, '\xea5064b41bb24f2008ce66b4e68517bc8e1db1491c198ae087c9d3a7898afd67', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 216, '2026-12-15T03:04:19.478308Z', '0ceb3013dfab0530', 'legal_versions', '\xb4c54a2883f7446da0b2ff0731aad29316f3ac75f1a1e5a4deeb19d9d0d20995', '\x015fa905b05e43e68e2387acf257a8db3ea41c08ed273b09f29d43ecb84ca611e9ea960604f8b34a2253f2dc85a113c40525663be35e68ed05db199c43d5ff24f3', NULL, 200, 1, false, '\x31b2d843e021f00e', 64, '\x91b75afd9b47190a78c1250169dc1331db0545f4673aef329e11cd5a9c847875', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 218, '2026-12-15T03:04:19.481627Z', '0ceb3013dfab0530', 'legal_read', '\xb4c54a2883f7446da0b2ff0731aad29316f3ac75f1a1e5a4deeb19d9d0d20995', '\x01c43619ce59f767903f8b4167b16a7159d932196f67433b8a04c1f99b64969bcd9a59cc92358e15a431620c70d5d2b66def880cb3b522dcb785ed900fe1f49a10', '7c22f8bdc2ee9a30d8be853dcf6561b3', 200, 1, false, '\x31b2d843e021f00e', 65, '\x54490c95d0d5a621adc7b1bc6814aef53548197684221204b462ca97d31a17f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 220, '2026-12-15T03:04:19.486071Z', '0ceb3013dfab0530', 'legal_versions', '\x68c2f014deeeba48d8864574ba2f098b4685fa83946ea93824216f2d09c8b26b', '\x01a058bb39aad133865a3e0f942d20ec49f9ff1707536b972395b1064424ad96dfe678355f05fe2bb21598cf1babf8ca85ff20dd6bd07f0368c21f48a6642878f8', NULL, 200, 1, false, '\x31b2d843e021f00e', 66, '\x0651eff60ae9e17745f0762ef69a8d11a8069fa99f85142631de5aeb3edcb742', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 222, '2026-12-15T03:04:19.489181Z', '0ceb3013dfab0530', 'legal_read', '\x68c2f014deeeba48d8864574ba2f098b4685fa83946ea93824216f2d09c8b26b', '\x01659c334de6b344cf5c19bdfaa5e3e82dbd790b552f3f07baee3b3c5e64efbed7b58ad0fa58745906bbeeb4bb69cf27dbe997688a52bd077eb32bcd5a351dd720', '9236d3943ec4d9df389aad5f51592bcb', 200, 1, false, '\x31b2d843e021f00e', 67, '\xd40dc9a1c0af10215c9b0ff69aa907022309a58bac57c76ade1dac27e85a65bf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 224, '2026-12-15T03:04:19.493865Z', '0ceb3013dfab0530', 'legal_versions', '\xe374adcc99e02273ceaa4f82e30fe28f901c841656ec30b7a530241b8bca0250', '\x015a00f39df6666178a8ba20e5c19c4e6754f968c7af19efbaf89643c1f8c431ea78d1845c29cadba4827797a3736e6803e2d3ebf19e3375ac90d1934ea49f1634', NULL, 200, 1, false, '\x31b2d843e021f00e', 68, '\x166ff1d88aa68f7c44dfa2d54b224d6991b0e3aa3cf859daca9c161667be4891', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 226, '2026-12-15T03:04:19.497534Z', '0ceb3013dfab0530', 'legal_read', '\xe374adcc99e02273ceaa4f82e30fe28f901c841656ec30b7a530241b8bca0250', '\x0143f5d4d7c73ea8fd9214c4d47802304d529d68447685bc288cfed50ca070d7999eb3dab1ab538466f159cde2240a54df26454f5bee9cf425c0eb0fdf427c9e7c', '199cfe78370e232447bfb2e40c1c502d', 200, 1, false, '\x31b2d843e021f00e', 69, '\x6f1be476be893a2ff36d6914c72c8abedd613c9f51b37c0738477af0d842030f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 228, '2026-12-15T03:04:19.502475Z', 'd0961fb1fda359fb', 'legal_versions', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x01b00497af51452587e8ef03fa8b288f808dda06bee91afadbefbbec6317561e136308f08ed925983a55aa9cd6ea49dd4b11ac5f6804d6d33d7fdf15fa8c703012', NULL, 200, 1, false, '\xd9dcd68abaafa716', 43, '\x55225b976ace49361e370b7b8066857e788daaa699b8d2459a607599449a4707', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 230, '2026-12-15T03:04:19.505595Z', 'd0961fb1fda359fb', 'legal_read', '\x752612b669c7963a5c881953ce56d27789a5b0ee64cb35b12f8a3f7329514866', '\x014f1df08203895a001e519b7d9e7ba645c7459ff1498bac9bab404bc420d752656820dcf8b16e042b4b5a0890cdb38998369c9d4ee146d1cda4c9c10a961a3301', '8a80c6dd4a15babbb5faf57ebacaee4d', 200, 1, false, '\xd9dcd68abaafa716', 44, '\x10bb6e65421cae8a555d367d2f99172f10001739d9203689d76527d070a607f0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 232, '2026-12-15T03:04:19.511336Z', 'd0961fb1fda359fb', 'legal_versions', '\x1c72ad3940c680f5297fa15701edf3129e32c06c1c6a4af4612177fddb6523f5', '\x013d72549059fc457501080413f867f94e76a21b5342196c9e10e672cdaa6827cd33a868b1881c1a8219dfbb3fdb34ca631915c35a4f030a6e5a2337d590a94587', NULL, 410, 1, false, '\xd9dcd68abaafa716', 45, '\x02f8fceea63513c0385f8e5ae87110a62f35dc610868515f7e5ea8c308813d0d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 234, '2026-12-15T03:04:19.51419Z', 'd0961fb1fda359fb', 'legal_versions', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01c64ac7df9f059c32ec506a779cf72d94c7de135cefc3dc7ceeca074ae6783eff3c2ff50d2a8d3b14eab493346751dc6aacff9ee453aabb6023a6103c419902f3', NULL, 200, 1, false, '\xd9dcd68abaafa716', 46, '\x3481b7153a16d61506606db7f3e52ef6ef61f1172b6044ba0016c5e4845e5a83', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 236, '2026-12-15T03:04:19.517402Z', 'd0961fb1fda359fb', 'legal_read', '\x0f46a60ae9509029c9ae76a5cf9913eb9680182c5025e696baf1905b7f499b24', '\x01def3926c4bdca702849588368c7917c9eac7f5f5433f29a4cb71557ff524fb04652f0277b7f97a4453a187da2b516a8b9bee02a34099ed1adeac50d29bb40a87', '3af8ed34f801cd0f5aee3cc9e1f961a4', 200, 1, false, '\xd9dcd68abaafa716', 47, '\x6b2314e52ff60d1935188c4fc1819c1b29e5713018acbbc773d94cd14cf48244', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 238, '2026-12-15T03:04:19.521644Z', 'd0961fb1fda359fb', 'legal_versions', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x01de36a552f37fe17dfc97fd095524746837ba419e1fe706b14cace58865bfc6ccc9a55c10395ca266714000d86d388c351d986c593de9612ad27d0cc68748469a', NULL, 200, 1, false, '\xd9dcd68abaafa716', 48, '\xac75213003a4ded784d2cb9cde63310e79be7ea98e26c60b5a9b4d665b209879', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 240, '2026-12-15T03:04:19.524648Z', 'd0961fb1fda359fb', 'legal_read', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x0107b760910782d8636af227ee907a298fdc05712fc516a0c3ed582533b496a3d2bc950633cf8112aaeb8124c84084f7a52ac33cf4b89255b1e8b3c1f86dcbb7cd', '7a0806480aa717386d33e9ff763d12c6', 200, 1, false, '\xd9dcd68abaafa716', 49, '\x3522c5f6f05fbc7b7aebfee67f46713482969f505c96dc5547b8abfac3eb6104', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 242, '2026-12-15T03:04:19.52877Z', 'd0961fb1fda359fb', 'legal_read', '\x6fad1c01f1751fe37004c5cbcb94a0a64375e99e72322f7124b08b4b048c3b83', '\x012c7300e1733fa5a9dcb516c474cae3186dbc9b1be61887270513c1c71f5ae79c442bd6d1b8e99f86dae4450e143b922b3326089437ed84b389274cd7afed2780', '673bc7222bd2a158768dfa20b81f79f5', 200, 1, false, '\xd9dcd68abaafa716', 50, '\x003ce21d931738047e374f358fa4617c52dcbcb09e4007e94ba6c069cc078b52', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 244, '2026-12-15T03:04:19.532793Z', 'd0961fb1fda359fb', 'legal_versions', '\x898ec6a9b7cc6510084f11bd462d94a80643252864d11d5d74bc762681127ee8', '\x015a7c1c692d36c8f5973a62de0c3d4faa70bd3bcdac6bb46ee1e302a6cbd3da119a151c95267f3db380f2bea57585f6d0d1045e558fba9a337c0acb43250f1eea', NULL, 200, 1, false, '\xd9dcd68abaafa716', 51, '\x1d9deca7148d20ae3959521713dfc351d1eead870c67859d429f5c4092268153', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 246, '2026-12-15T03:04:19.535918Z', 'd0961fb1fda359fb', 'legal_read', '\x898ec6a9b7cc6510084f11bd462d94a80643252864d11d5d74bc762681127ee8', '\x01f2b7737dedb54576895991123f6168b8419cecc5895074bb62f6046ea9340d837b8ccf1f1dfb899e12f3f88427928ac85d54a8bbc8e2a9f7177f4a46db5ac2c5', '6b6e8a87b9876b7658e9aeb00956cd8e', 200, 1, false, '\xd9dcd68abaafa716', 52, '\x1e0b728f122ff9979bf1743479accbfeda69b6cf6622e8613cf06ab9461a0e71', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 248, '2026-12-15T03:04:19.539994Z', 'd0961fb1fda359fb', 'legal_versions', '\x6429230de61fbff0c9da23f9f3ef27cfabedec04ea497d3b095a9bd1d6a9d284', '\x01b03be36f48c61cb0321eafcf4940938c5548ec9e121076ae8af11bed448f9756802d829f1712dff92861a3def5176a300e06579a4590668a10d7a172a63aad32', NULL, 200, 1, false, '\xd9dcd68abaafa716', 53, '\x03b96aad0686c54ac6f7cffbe56ad293f709b438072e9de8dc1fedb066938ee8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 250, '2026-12-15T03:04:19.542949Z', 'd0961fb1fda359fb', 'legal_read', '\x6429230de61fbff0c9da23f9f3ef27cfabedec04ea497d3b095a9bd1d6a9d284', '\x01f3bc11a994b29751aabc23419a450a25bd3e682357200bc6621df54c735f443544f197ee80cf503763cf316ce46b45b64047e5e4268d8ef6a22a7140a066db28', 'ae2c9d7aed0aafda8318e87d067f9b00', 200, 1, false, '\xd9dcd68abaafa716', 54, '\xb57d241fc3e9f735b5c4ec4eb9b77d9d9945a0f2cfcc11f5f72542a18c7a59b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 252, '2026-12-15T03:04:19.547345Z', 'd0961fb1fda359fb', 'legal_versions', '\x23c68b848bf873654f0be46db139aef1e5bb1bf756ca635b57c926a0394a975a', '\x01e728eab8928e6372f003836db09c90787556bbdba525137cba396d30e207c60a07c801ce782f899cb9c14f04f943e8b0473811cac938fdebb7066b09e4bb33ba', NULL, 200, 1, false, '\xd9dcd68abaafa716', 55, '\x420e9d85f62682f3b6a16dfb51f748860dfe64f91a9816013a20047bef4e9a5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 254, '2026-12-15T03:04:19.551802Z', 'd0961fb1fda359fb', 'legal_read', '\x23c68b848bf873654f0be46db139aef1e5bb1bf756ca635b57c926a0394a975a', '\x0136b3d6b4ee52471f85ee6e7114bca2624f3a88c508fd63523089921d3cf485ca54df82b59d7ed5a4a012c38f01c19a0cb14398a3d5aaed30e913ad89af029995', 'e15e24063bf3ea26601debce363683ce', 200, 1, false, '\xd9dcd68abaafa716', 56, '\xdfb32f641230b46a5c475814b8bf76484469a34879c9faf7eab8d0562db21e5c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 256, '2026-12-15T03:04:19.556355Z', 'd0961fb1fda359fb', 'legal_versions', '\x37b2862a9547e304ba934a109f39218e7c7a8d250c410d58a39c2433c5d02765', '\x01df870675193f1378465e2aba21a51e14ac552acf57667d90623292433297ba1ccc5d4e5731977ba7f54980202c92533bd90870f0514041a3452d561aac0c296d', NULL, 200, 1, false, '\xd9dcd68abaafa716', 57, '\x4b9e10506452fe085c093606898e0afaa49e912206290da26c3beba9c565618d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 258, '2026-12-15T03:04:19.560668Z', 'd0961fb1fda359fb', 'legal_read', '\x37b2862a9547e304ba934a109f39218e7c7a8d250c410d58a39c2433c5d02765', '\x018cdc8aa2b0288e2a773ac732a2bdeefebcd7cf53d0d94f1ef473c6f5ede018d3149e18a98b34b7e8cc8e6f2e545f5876df4744aeb2962c7cace0e9c2c7d26106', 'bc374da901aee66cf40b9da57366bb08', 200, 1, false, '\xd9dcd68abaafa716', 58, '\x45983a01bf731c00f4f3cdf658bfeafb5ddfb89b17ca6276d600d358b8e9a26b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 260, '2026-12-15T03:04:19.565268Z', 'd0961fb1fda359fb', 'legal_versions', '\xa68dcfe1ce8c82f8ea2e231de98447609278edca67286e3655ccb7f2ac62c696', '\x0185878d5db3c5ab09cf6e56a2b85f89e9012e52da646f95ae538f093f7a22452a4acfcc2985d5386c11d3ca65ff8a7ab3e4075748ddeeaa714a9ceaaee06d93c9', NULL, 200, 1, false, '\xd9dcd68abaafa716', 59, '\x956421bbed7c1e63f72895d017415e41f8d0b9e08af69bc93d0815787ff8657a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 262, '2026-12-15T03:04:19.568619Z', 'd0961fb1fda359fb', 'legal_read', '\xa68dcfe1ce8c82f8ea2e231de98447609278edca67286e3655ccb7f2ac62c696', '\x01abf96bae5aef922f86937350a17f92ad61badfd3d6b47fc111f3af384629bc478ba8b2be684b5b415bb06adb625eafac285d144bcb02b9c3eb514243cbb6d949', 'c6d2723b7d4a09d1e79aa9f567984672', 200, 1, false, '\xd9dcd68abaafa716', 60, '\xff3c4ebe0e2641312f7ad73db56f572071d9eee21a679fd0ac71afe5c67d7a83', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 264, '2026-12-15T03:04:19.573085Z', 'd0961fb1fda359fb', 'legal_versions', '\x659b38ead772f0f3b3fc10dd9021b7a22b353851c2455b61cadb3ed3d0c5446f', '\x01196c66256af31f6773e23b5ce21c2675ee36b739d8341a4312a78a75ac9c0ab5b2bc0c6c211ab9dbd31ef53f6410d9c5df749ee11b33cbd0465af6f35e3185dd', NULL, 200, 1, false, '\xd9dcd68abaafa716', 61, '\xa87a449f7f7228ee44addb48eb9de809199ff3d2ff9f9f63455b375998648e09', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 266, '2026-12-15T03:04:19.57664Z', 'd0961fb1fda359fb', 'legal_read', '\x659b38ead772f0f3b3fc10dd9021b7a22b353851c2455b61cadb3ed3d0c5446f', '\x01ef984afde86e86bc96c64c3c99257fe70c3f2379ef50f59df467ffed64d70e9293b63336c6cdbe8430a755ce261e195cb920a57388793dd370bebeafda5f8531', 'be5cc7a0b72c259a7d0d7cb890c4c2fd', 200, 1, false, '\xd9dcd68abaafa716', 62, '\x278332feebb35cf3553c9282284d3ac0754cb85ddf01a300c437eea54997dc46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 268, '2026-12-15T03:04:19.580925Z', 'd0961fb1fda359fb', 'legal_versions', '\x604d0edc78a03d28eb91f66b212a6cc13a3327df17b4172ef61864169da116da', '\x0101c33ca75588bcabeba48ab5f5e51de58a86c0809395f8407ff3c4700bc71fb7ec669ed2a1bfc260779088ff58c1494fbb4d2935147d0c102688e67b9f1609ec', NULL, 200, 1, false, '\xd9dcd68abaafa716', 63, '\x07ba3a676c95821936dd391ce2fe21168ac8163973a88d2dc4d5d368efe0ea67', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 270, '2026-12-15T03:04:19.584176Z', 'd0961fb1fda359fb', 'legal_read', '\x604d0edc78a03d28eb91f66b212a6cc13a3327df17b4172ef61864169da116da', '\x01d185476151c58d038ecceda3b41f0738db727055e11c1e9bdf9f1d425ef558a53309cbc75477b0bd33a18dfb6ef5d477d616fa5ac6f55d702daa6478fab0fcc9', '33ab6cc94737649bba0fd9dec7bc5089', 200, 1, false, '\xd9dcd68abaafa716', 64, '\xca49d2c9fa77ff1639c11b3d043cf32ef5cd60bb7b92029d556476e2c4c202ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 272, '2026-12-15T03:04:19.588447Z', 'd0961fb1fda359fb', 'legal_versions', '\x248ad49cede6504e9c7352bc288df6c466f5c079e938a8bd57727543ad66769a', '\x017058a5ab6997284f01e5e0f53f7c8c8a64cfb8a93c425e17620fbbee5e3047ab996acd98f14b6788ff54b788a248d9d9c238b8dc4b0b11d4266e02963964c014', NULL, 200, 1, false, '\xd9dcd68abaafa716', 65, '\x71a4b504f3c4a10bacd74867586faf4e1a6052901b4e9a988990f837b0339845', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 274, '2026-12-15T03:04:19.591794Z', 'd0961fb1fda359fb', 'legal_read', '\x248ad49cede6504e9c7352bc288df6c466f5c079e938a8bd57727543ad66769a', '\x01bd535982587b884073a59ee92724cdb6df3a04fb8c8ab7d888e52424756195528b27dfe1494061e3d9d824f241749a841b3ba05752f933132b6b4e100cbd4fe5', '06014dc666e8af8df19163e98c1d7e4a', 200, 1, false, '\xd9dcd68abaafa716', 66, '\xdb3ed138cbc82389a65f28fc5575be953a57be5ae96eeca90d36233d88a84fd4', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x31b2d843e021f00e', 1, '\x01573c825c59d3e336b3c3a346a64b6eedc768a026b8ce7b57d2ce4ca01132e25a3bc7e5ca8b8e3b62b13e42f43625031255d3ad7d44b845c0497e5a95');
INSERT INTO vcon.audit_key VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xd9dcd68abaafa716', 1, '\x0178cf548e2979a9c2871003e1283c6fcf780dd4280dc1661f9ab3c06189a140df65587918085e7cb27888c73184a7821d05d9c44ea78a0350ea9552f3');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x656f97aa0cdd6f0a', 128);
INSERT INTO vcon.key_use VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xb240307fb669c738', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', 2, 1797303859128786000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', 4, 1797303859254112000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x8ec4df41ec581cb5', 2, 1797303835511878000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xf3ac934730ef893c7df51f962d8afd6b', '\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x01b0be333f319a3dbfd63ee190e693f4abe2fd86f6ac9be8797950b5f50dca6fd8056c', 1797303850884020111);
INSERT INTO vcon.membership VALUES ('\x0ba8c4aede394a022884f42cf6e3fef3', '\xaced2ff3a91ee04f3f379007ccc51dc4', '\x0139610d373f1bb5aca66103a9b7f310ed63d2647711ab2067c2606abf6a647e57e44fab', 1797303852516268412);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x9c35c34d868421516a7a8fe0a641e4ac', '2026-12-15', 12, 12, 7401, 1797303858994196087, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x9fa9baef1bec792f1c6e80daa8979247', '2026-12-15', 10, 10, 6237, 1797303859147672239, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x8dfaa2c74f54931f', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-15 03:03:53.697263+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-15 03:03:53.731455+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-15 03:03:53.73673+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-15 03:03:53.737332+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-15 03:03:53.739216+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-15 03:03:53.743026+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-15 03:03:53.743547+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-15 03:03:53.747872+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-15 03:03:53.75009+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-15 03:03:53.750535+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-15 03:03:53.751531+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-15 03:03:53.754898+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-15 03:03:53.761188+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-15 03:03:53.764231+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-15 03:03:53.766474+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-15 03:03:53.771141+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-15 03:03:53.772378+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-15 03:03:53.777464+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-15 03:03:53.797628+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-15 03:03:53.798203+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-15 03:03:53.798613+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-15 03:03:53.800585+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '6e844785f5bc1e4d4446090013a03124');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xc796fc9f4ede1052d498d37ed997527a31e0a09bd6fb42963560c6b7ec0742ea', '\x01dba976d6759862786e4deea14ff8482562468fcb8cc2f5ce567274abaed92d2de9cb34c3', NULL, NULL, 1797303835524325000, '\x656f97aa0cdd6f0a', '\x01c342993c26811eadef275552369ca637984c881d625985b76c6da8e1ce2ce12932db093050905fb7c8f3dcae8c1ca3058676268d1235be5e8e4f015c', NULL, 1797303835524325000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x77683c506d195d3a93380f64761eda9275f752f0681c2ca19334d6b1073e3124', '\x01ebaaf54c36461da453490e2bc3a8b954deb8c44a8b0f5616452a217d1038af37918cea3e', '\x01ef566c74dafbd025326e52282acffc5414f7fc2a73279679049934c69add', NULL, 1797303840369107000, '\xb240307fb669c738', '\x01e0241aa078dd2e629ec8bf62380c4ef18cd9b1febcb74b0e0c5395f19f661159750d4f9bb920d0ddf3f491b7909c163391771bf0042f7c16bb338404', NULL, 1797303840369107000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x186049e2d01d511d');
INSERT INTO vcon.tenant_catalog VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xcf9a6bf53318f37b');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', false);
INSERT INTO vcon.tenant_lock VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xd30bca19bb0f99f4e589c01930624d262ce341dc0047d05b5eb5b62a86364adc', '\x018116f33512eb09b0a73f836157ad4819cd0e82c49f164b5889a1616badd25013e4eff4ce9a62e280f84bb7fc', 1797303854736027000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xf3ac934730ef893c7df51f962d8afd6b', '\x010785b78f6fb5f0bc0089c200a74dde1e22e76d3119dcb82a9197ffd5a5c10ecd825aebe4e008d22bb969', NULL, NULL, 1797303847604081491, NULL);
INSERT INTO vcon.user_account VALUES ('\x0ba8c4aede394a022884f42cf6e3fef3', '\x01d40d97a4d88d4f5247ac03f48fd0d81c565dc296f5a0cdf89c59ad6e885b7f02b9cc2915fffe316b61de61', '\xbd3ea4ac479ec7ed0b89a61b99adc4c1c667e36833eba20e8c2fcedf59f046c4', '\x01c07260b5c7d8f2aebb702ac1b7321273963f8a92eb37c7a6e1e083bd76c2408ecf4b8dd21d34b7248c2117b0cafb8a28742a205eed21257bbf65b36ae9cce6', 1797303849196810106, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x241e722f29ccc4f0e998d7385d768929002cb1278a59ead5afaf408befda7911', '\x010a269821157c4de4b11876e5e26a7f1fba247e7be2646bbb3852550cdb1f628126ef60e45e041d7219e72771', '\x1676e3b9625f339087b30d8dd9ce7d8b', NULL, 0, 1797303854557430000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x16205e273c3693a54aef61ffa13e5275e058a8958f7b89231880e3c5b2ed20ad', '\x01a2f52ad1a39d72c5f3c3dd0ea794645bcb72d9d9450d96e7c563836e677d599432955f9f4a01af70581b289a', '\xb89f33b7760d35302400a25047b8bb0b', NULL, 0, 1797303854565772000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xb12b57caa4435305692541690e87a6e494c8cd964c7454082f44b4b81c347821', '\x016cd2625d417e4bd53d34eff83f05b24091b0544d011e2e26659a8f66d127d718fc3f0972b69e1e5524e8b49d', '\x680b0d27bf62042b88a785d27deba1c8', NULL, 0, 1797303854573974000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x923b5bc4d7afcf36bf5220463b54529c6fa8932d1cddc5d29823dd43ea27e487', '\x0104e57ad40bd407afa04f8fcfc86f83c060a7bde1632d24ad71e86228eacd9d6c70672723db3219a27168c80e', '\x7c22f8bdc2ee9a30d8be853dcf6561b3', NULL, 0, 1797303854582029000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x8ededc68188493b913bd8f37a0c5b1b09b12c9c5fdc392fef80aa2e04a718539', '\x0136115da497cac5770ed800a321aefb248be7118a6cc099dce57dbadce316f1b1308f0f07e4399d3397b3ff42', '\xf1b65081494aac551de8dbe850090041', NULL, 0, 1797303854499240000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x186c271e6e1b6850ddd826fc9c8bf7a3c44e7c39b12cb8088db6c64655518e74', '\x01984b3360e2f2dc469d79b0f1b392b28acc351b95ae0e8cf7e5af092e0ee526e2e665c137a1952f4100762156', '\x318d30cfd5712f10c39dc0916579ad54', NULL, 0, 1797303854510593000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x6e7cf6abc577282444bc731a18519a3ead4f5c259b0c406a3a9040fb78363b5d', '\x01b7631fd3378358da79c67ae1b6076b38b79edf17bb8f79f315f9c7411fc8eafc29e3eab770d3d9f445a5ff43', NULL, 1797303854611287724, 0, 1797303854519796000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x846ba7f4a2f052f1c64abe819a77aeeebf3a7d8b259865c0c47c5d0bfb1b2d9c', '\x011c757738cbee7e6ae91828138140d75250421f32fb2cd13bdce1722b3c83c0d75280c8761f6cb30f5e32f167', NULL, 1797303854617554868, 0, 1797303854529019000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x5a1b4b09a1115eb2751d6defdf124e9f22052174910731e9adf525e0e1dba265', '\x01c8ddb120f468cff7d7181594fadfb9561e3b8a7f465ad1d5244901c29d5b4bd0e0fed6733d1cbc0b42ea29f1', NULL, 1797303854627350352, 1, 1797303854538496000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x6707e15ff4a5b8c032b7aec6b024b99facb15ba35f094042060c399d359053a4', '\x014e008b014258964c89e69afc426014471f5d00c43f5859aba781161f8531f384b7935062a8407167d21eb204', '\xff8826e9883de7db607696b084cc8c76', NULL, 1, 1797303854548457000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x8a8c4fb18118d13d1c661e5469089375592a040df1ff1ae2a0d80a1665aee317', '\x01172a2201f64c3c984c5e3e5a9be69326ab8daf3a88fed4172eb450823e87b7e0a0bb16f1101f5d6d6de7c972', '\x6b6e8a87b9876b7658e9aeb00956cd8e', NULL, 0, 1797303854676001000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xbda6b6c1a076d773cda9b12b9e021a75e5bc18d88864e1f18660595ff4dc8a4e', '\x01850a2943f8c7acd32f92b0e7161b41bb09ca554f6ee8cd1dec142b9a0fb777881ea406a2b4719ed4fe6a0aca', '\xae2c9d7aed0aafda8318e87d067f9b00', NULL, 0, 1797303854683856000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xbad52a7bf4598e5af3ac1bcbbded5bf6d577b439b7408fa2cf6018b2dee92dfa', '\x01a40ec5017eae9e6211a0a72fbc9a15a2862b168b276ae13ce3445e48c7348ad0d40433c5c2cc943447346dbb', '\xe15e24063bf3ea26601debce363683ce', NULL, 0, 1797303854694170000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x3f974fcd443b5872f031000f8772491f664055a40580de46792eea9e3f09dd1c', '\x01a18c8ed9eaf09af57ee5900b0783977648a3ca79b12c9600d993258eaf1af6823bec3095e88b828ff86bf1dc', '\xbc374da901aee66cf40b9da57366bb08', NULL, 0, 1797303854702342000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xee2465d4d43bf56b7dfce72f4a140be38aec63f71b7e9cdc34eadf67db33bc74', '\x01c99902bf59724500ffae5c0ffbaeddc9484332e39459794459cd004f3d477413b96a4927b9ebcc9b70e91cb9', '\xc6d2723b7d4a09d1e79aa9f567984672', NULL, 0, 1797303854712237000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x0c994a79089656a1e8c0f80ca1d797e37ae7dbddd32b7da083e053a253993cd6', '\x01f1766a7aba595117799a227f1506e1120de695a06b7ef6448ff3b1ef905fff4503d52a524fb32b5583d79ea4', '\xbe5cc7a0b72c259a7d0d7cb890c4c2fd', NULL, 0, 1797303854720763000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x3aa35e7ce69052e63b32b8525213fa5786f2698bb08d6da2dd92546ff9c91090', '\x01be727b0c01575e1c620914edad103f6ccbaaa016685b80956e0a1deb1c334228b1b0be3f9090fbbfdd5cba68', '\x8a80c6dd4a15babbb5faf57ebacaee4d', NULL, 0, 1797303854641774000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x7fdabeaaa29f9979822e3fff6c2bd18ed0890d10242b719738e52826a0fcbce7', '\x01b9a3b97b20bc119c315768d64a6273f5a449c370685af4956ccbfd13396678ccd1b42f6d53ea71bda62eec27', NULL, 1797303854760001942, 1, 1797303854659387000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x3ff0b1d107c65d353d295a8f410f6e247dfe1cd4ee1d5cd43f6eaa820d70d948', '\x01e8a9fd867a2864e5c7f1e42b5abb8b061f3b0bf0f0a0dd2fd21de0834e9ac84bed7b3d98ac3e768a14942023', '\x673bc7222bd2a158768dfa20b81f79f5', NULL, 1, 1797303854667797000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xf1500b1f8dc4eb2949403572dee348a9500a76837d16424cd66587867d0ead7b', '\x01b9eba2d1bd6a13b8ecc3c8d5e904eca0ac115bc79117173aa62dff12e76d606223ae2cd5c22922d5b740d310', '\x9236d3943ec4d9df389aad5f51592bcb', NULL, 0, 1797303859366862000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xf75a39ebd868b7e83670f41ab2ae40115bdf2d104109ae1485e557b7cb728c42', '\x0180ce9346048b3d624e0af27c9e75a97194c9918662ceccfccc5d875771b2c6cf902818fd4516c9d6f1cb33fc', '\x199cfe78370e232447bfb2e40c1c502d', NULL, 0, 1797303859377398000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xad6ca563ad4928bf99ae5d4918598b77141da72ea54a66bd2ca5aac62320c153', '\x0174a282c7a5edd25656f3903580b8dcbf9faf0b0a1153be16c6281e99bc3dd81175af43d1c03764da173f8d44', '\x33ab6cc94737649bba0fd9dec7bc5089', NULL, 0, 1797303859387206000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xf0470b13e30e186f8c8bcc1bd466a1a24a1f0edb933ab8610d4a1671c86535ef', '\x01002906198d5b41618013bf1de430adcf0440de5a5e026778cc1a62a009e2a21132bfe4c8b6707029cd7dbdfd', '\x06014dc666e8af8df19163e98c1d7e4a', NULL, 0, 1797303859395945000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x3af8ed34f801cd0f5aee3cc9e1f961a4', '\x7fdabeaaa29f9979822e3fff6c2bd18ed0890d10242b719738e52826a0fcbce7', '\x0150d7e1c44cacebe9c31c5c6a59714329a5dca09bf8e55919b6d2aef4083a7c1d7040da75', '\x01235d382286c8f2ee4b045ce4741dfc5065d6b6792b97c553be058cbbbc', '\x016b3cb4a52bb60e0666475818b3eacbd6c79bc60d33843bb38e21dba2ec98b7b771b62d45', 1797303854659387000, 1797303854760001942, '\xb240307fb669c738', '\x0157664f6be08e2fbcf82050a4e7dbfab6705f4a94f6d5f99b17cd4b50bb1ddcd5eacf42cdf3b5373e0e75b526b9ea25317bb6063c78bb705482584eb1', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x7a0806480aa717386d33e9ff763d12c6', '\x3ff0b1d107c65d353d295a8f410f6e247dfe1cd4ee1d5cd43f6eaa820d70d948', '\x012cf92060bab5641211e1faae351d6dbbccd2b6dbfed7fd266605cc3a72d2936ef1854c11', '\x01d7d6d978836c63f40e68bb919fe6a5bca8a40229837157e2b1bc2c610b', '\x01d869d35c1e805fa8f2edb71005d8c7e9e536dc7ccc96a49141542aba52c8623610dbf77e', 1797303854667797000, 1797303854773582000, '\xb240307fb669c738', '\x011ed9f070d2985d94349522cc9f575e71cd17c0402d92312964e467c2f8d1a3cf221de6aa373f376a09daa386928286e5e3762d82106a1bc998f96343', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x6b6e8a87b9876b7658e9aeb00956cd8e', '\x8a8c4fb18118d13d1c661e5469089375592a040df1ff1ae2a0d80a1665aee317', '\x0138ce74745752bf9af14342d91f8d4c3bdbc399bea029865216dd77b00a04451bb1fe269b', '\x0130dfd81d584d726254932b07aab3bc9f1d0008928a3022bb0bf038077c', '\x014bc43bc616c6f5628ba0f566f897d203daf83c96f66d58c33b5761772f775d278d650c5d', 1797303854676001000, NULL, '\xb240307fb669c738', '\x01d4e6ed620b307e9fe9e54296f5395e8b5ba42072f4554475606354613294e95e6346d56b132ffc04bc6ed5d8a23680a38161cf53046a564081329c22', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xae2c9d7aed0aafda8318e87d067f9b00', '\xbda6b6c1a076d773cda9b12b9e021a75e5bc18d88864e1f18660595ff4dc8a4e', '\x0148be4e984cf94f6c8536c64c5b93b284206f8ee78c92b21776013367084d98000c239a1a', '\x015d8d1c266850426042f35d83d4e12e1c4417f6d51893a7ade2b47f07de', '\x01350947c1936a1de7de56818bf265a24ac0ce5322be71c74b7ab85dee541eb4ddbd3d1b3e', 1797303854683856000, NULL, '\xb240307fb669c738', '\x0176ba501e48918604b63ddd7bec67878b7cfb8ad684685eda75a74dbaab7f75041f80d47ff3d71709e792c5194cfeaef5f4bea776b57bef5e35d7d8f2', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xe15e24063bf3ea26601debce363683ce', '\xbad52a7bf4598e5af3ac1bcbbded5bf6d577b439b7408fa2cf6018b2dee92dfa', '\x01582cc86f7bf5b4017fe9fa06a1c7001a6c3301c6b93bc3e6400b9c05fbebe3455f93567f', '\x01ce0b77cbfa923896927f4779cc0c6555c6820a31ffc914d29ae2b603d8', '\x01eb1e16d7852bdef62e45982dbc3faa8f474a8a1d00d65af9ea038d519516fe3edfbf3386', 1797303854694170000, NULL, '\xb240307fb669c738', '\x01112c673531f3ec3809d27d1be975d62bf10545325ffd7f5662510348707eb9dc046a479797b463535bdd50ebec19f65eff33415d44601198279ed6fa', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xc453a47871fb509a1281ecfc44ec6d23', '\x186c271e6e1b6850ddd826fc9c8bf7a3c44e7c39b12cb8088db6c64655518e74', '\x018d2c26a4892109b303520cdb92bde1f66672f58445b909e8eadaec6c9577da1795bcb45c', '\x010059954e42a668c5b160a42ad0161be804d35f28fb9230a966038382c2', '\x01a03285d0ed54908ce3a4e68fdaa3c6080f4f981d262933c2b4983c6306570a84fb580102', 1797303854510593000, 1797303854604714000, '\x656f97aa0cdd6f0a', '\x01d4403a27126e281731607012dcc02887ce3f85a071c687d9338f4054d3c34aaccf35ea41a06b5c3f817cdab77c35a794050fdae5053bf68f8635ea80', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x1204db485494e45b23fdb85182a7bb34', '\x8ededc68188493b913bd8f37a0c5b1b09b12c9c5fdc392fef80aa2e04a718539', '\x014227632029885d86fb321007e60684e74bd087ad5c009e09b05ea5ba524afea8905232c4', '\x015b6a7feeb5819a0c507198807f0099c5c976723c0b1214722192f3e541', '\x01ab9e3445f7f7eb79445d9518e1d08ae7cdd91de986420452026bed6c2aaa47b399fed5a0', 1797303854499240000, 1797303854592328000, '\x656f97aa0cdd6f0a', '\x01a68280860870701a4d38b5313e1ed10c34ddecfdac4a5fc6aaea2eaeb9220575f9bd17963bf4181ea3937919622334d12c1a514fdbcd40d5f0f31d30', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x75f08eb28dc372750c81dd387e385d32', '\x6e7cf6abc577282444bc731a18519a3ead4f5c259b0c406a3a9040fb78363b5d', '\x01e45d513d880cf032f15decb545f9adcdb07718d2b9a2ddaedfb03654ac7aba9c5d86a5d1', '\x01f913b2686490fa909f522c67c069d74572e09f90553081d19ca4535a0e', '\x01fb8dcc391680d1cb45e3acc224bccb7b08a3f46f059146de628b33838547c58f26db3941', 1797303854519796000, 1797303854611287724, '\x656f97aa0cdd6f0a', '\x01735208dc4d2f049274bbfaa774bda0699159a54d66ca392084086d7af3d328c03bd584890d395d66c361d42a1332b33d6acd78556b635498121d85b0', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x2b4778c4ad8e2b48e9f2b67da556fc4c', '\x846ba7f4a2f052f1c64abe819a77aeeebf3a7d8b259865c0c47c5d0bfb1b2d9c', '\x014bed74ed849fcd338c12d424dd89197e3aab4197be933b427db74f0d4335e96addc1ae28', '\x0100d4f0b831679628f7cf269dcfe23a8dcad1840dcc855071c8befc2824', '\x01a6fd3528abbe0b2baacc1095df909c79d9fc15c0b170555b138ee0418084c4c750d9b527', 1797303854529019000, 1797303854617554868, '\x656f97aa0cdd6f0a', '\x012ec8526d189af6931eb52c9c97d31b7eb98f17499c3d72234a47d2ddceeb6ae26b9b6e534f818e2d213b773b9f9e2558af0f5b8bc782f1a6df541396', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xbc374da901aee66cf40b9da57366bb08', '\x3f974fcd443b5872f031000f8772491f664055a40580de46792eea9e3f09dd1c', '\x018c159752e0fa18159a625ab1f8c99f8dbe31770d8d5836f510456bc51f2232e0a1dbdb63', '\x013dbe3be10dcb057c3c9fdee1deabfafc1a834b342a891a6fad5e28aeca', '\x01ae786719f0dd38d03ddd828412bc2a57aaf66493d105f5bafd73677997d8066f2731832e', 1797303854702342000, NULL, '\xb240307fb669c738', '\x01f68cdd0fcef56b2009f21cce99204b3c601c8c72f2abba71185bc494f1d96e6b5c22b9ae6949f87ea18a421d4cd768be871804804c2050b34375f8a2', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xc6d2723b7d4a09d1e79aa9f567984672', '\xee2465d4d43bf56b7dfce72f4a140be38aec63f71b7e9cdc34eadf67db33bc74', '\x01a32f43b21859102938aa79e9c9512b26cb6b8540931b691ea0546b15ff2abc33ba487f0d', '\x01133d4eca11a8aa9d261137616916ea3cf19cbeb4cdd7a526e8b88c73ae', '\x014e50e134fc6eff57ad55d9b3786b8bb89d75fbeb20d6b3dc9f2a8947b13638e2497f5ec5', 1797303854712237000, NULL, '\xb240307fb669c738', '\x01a4c6d9801bc798a11120a76f3a92831b37306e3a7e032968ef25584dae3cc307aa19bd3f71344837903b2f195cfa654e6d72489b54ab0b5d452b98fd', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\xbe5cc7a0b72c259a7d0d7cb890c4c2fd', '\x0c994a79089656a1e8c0f80ca1d797e37ae7dbddd32b7da083e053a253993cd6', '\x014e1dbbc9f0f5d6fe88c9a0f29775445c12c6b09f9794b752ce309a36b74579ad6cadaf54', '\x016524af13a35a35b2b9abfc7dfce22bc849d2df2adca6a524410e00bf2d', '\x015b79328d9ea9e90bf7aee60a4b56f1d7a05968a6bb43b628475a68ce1c8cf54f1648fc74', 1797303854720763000, NULL, '\xb240307fb669c738', '\x013ba2c823bc08be0ccd129e886f4e30c8192769ba1b6f22b7efa2ac0ee7c721426df2974773873e2685254e41a66b09be525c9d47889c9ee9e70f6207', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x8a80c6dd4a15babbb5faf57ebacaee4d', '\x3aa35e7ce69052e63b32b8525213fa5786f2698bb08d6da2dd92546ff9c91090', '\x01ade57cd00a55844b5f5d8a0e40f3036bf2c7203aa2a0c327267f9cafb476f7258f0f8ad9', '\x014d14f4f2a33e22428d697c0c53784fb24afffc85942adea18354c75d90', '\x010e1a2208b421c94c7b6118c15e9cb69748d486fbd05d9591f3baf0bbe4cc48026350d6ff', 1797303854729415000, NULL, '\xb240307fb669c738', '\x011fd0cbe285c621b6426e698faee8e1c81dfa1d15444cd728c0b094e233bb22f67b88895f3dad2fb0becb9fe8309baf270aa888ba692054b8dbdd89e6', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x673bc7222bd2a158768dfa20b81f79f5', '\x3ff0b1d107c65d353d295a8f410f6e247dfe1cd4ee1d5cd43f6eaa820d70d948', '\x011ef4f137a82dd0e73a0127c7587337b72018b571594fd4f2de7af576b170af8d0b1730c3', '\x0146cc7b6a814b28f6d63c08e42426dbe2249c2aedb3ee2894189ab74f8b', '\x01f7cb04319fa10145fa261910ee4b5fc33da3eb103cbbf9829d7044689adaee239442a1e0', 1797303854773582000, NULL, '\xb240307fb669c738', '\x01ae8fcbb87fbd4fd4c148219203e5d2dc7eca0881606c1125572dd338496e5dea9f3b9c63aa741b19f58560c5645e249f4b4aa4c7ee66e88b11a2057a', '\x9fa9baef1bec792f1c6e80daa8979247', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x3f16593cdd6d10c65ef7966d62314e4a', '\x5a1b4b09a1115eb2751d6defdf124e9f22052174910731e9adf525e0e1dba265', '\x018e65dc200407a7044b482a1f3af2d6203b83503cb09c3ac569bbd77dac5233a12c437860', '\x013d28c0b62c7c3f4a37b3c50f2e74d25238b316d7ced29ab58bbefc5944', '\x01adc8affb66370ddd265408fa2ae1fda2786d22141f4b40b0174f44aa0770cb5f181f0aea', 1797303854538496000, 1797303854627350352, '\x656f97aa0cdd6f0a', '\x014bec552f184980523f301751a892e6c5ca6aedc3e1d130d4fb517bc52cb1a0a55ffcf5791d16e7ad8572b61ed50449623126e8e8fb4a1fc39f362e40', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xff8826e9883de7db607696b084cc8c76', '\x6707e15ff4a5b8c032b7aec6b024b99facb15ba35f094042060c399d359053a4', '\x013ff9ff005230dc7db98fb77752a446e2337116256671009c645afbdc1ee39cb08b3c76c4', '\x013b749d22d48980eae9bb1beaec7076ec8f8132d6d4135caf6967c516eb', '\x01edbfab220361fa10fda01d4e48ce44346097cb6f56e7bbfab40a1dad424553dedb519d35', 1797303854548457000, NULL, '\x656f97aa0cdd6f0a', '\x012b9e9e64deb2d2bedf8ab9a82591e26fbd04832832195d44ea65f3135a9893c34272adbdb77f95252aea2ebcb47ea7952e2e18fc44b471a3ca0a391d', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x1676e3b9625f339087b30d8dd9ce7d8b', '\x241e722f29ccc4f0e998d7385d768929002cb1278a59ead5afaf408befda7911', '\x012026eceee4f8ed61294fa3a7d7722acd8f04583efd91d5a97a62b79faf196ae7ed8e36f0', '\x01334a4920878e49282a7c84d7849beeef3b5997f1e0bfe206e8f3b638e9', '\x0113cf032180397ec9644dbdd8b73a27af350662e5ff6893e1fcf86789933a7fcb604c103f', 1797303854557430000, NULL, '\x656f97aa0cdd6f0a', '\x010dbe29ea8bb605b4161724735ee44e73351c862f8d0ed38dde06d90257522f78c05ee07860231aad20cf70dde0a7471f08d6be6631d22ba6f2c760c1', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xb89f33b7760d35302400a25047b8bb0b', '\x16205e273c3693a54aef61ffa13e5275e058a8958f7b89231880e3c5b2ed20ad', '\x01e081fff69c0ef7f3057609db9df57d1422b41d941ac079c54ee9eeb37b7ee2020e21539f', '\x015be47edc86e2dbb87dec4dd3c6ba9b1bbffe4a95696a09aee6c7821fd4', '\x0176f6e6a5ed3f3c92decd753bb14097bfb1abdf783280234fe616c92b0efa4e4ac1e52900', 1797303854565772000, NULL, '\x656f97aa0cdd6f0a', '\x011c12c74c46d7a6b04278977f66ea580b4413f1a4a6b9255bc0c58630002ac15693d88dd9d9507ec5c813852780a3e176b567d8eff92946527929a113', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x680b0d27bf62042b88a785d27deba1c8', '\xb12b57caa4435305692541690e87a6e494c8cd964c7454082f44b4b81c347821', '\x013e6183bb1b2e56debbeff93b70ea39ecdfdf1226b7512931a62418449d32897e1fa407a4', '\x019b32d65c93a37952f619265793f8dfb159b6b6634c379cb57775fc74f5', '\x01277e759cf7c68ca1c093c75b8100df580eb2badb06b55987ce2843ea9f9f4a06bdd5bf87', 1797303854573974000, NULL, '\x656f97aa0cdd6f0a', '\x01320673cbe4b90d9bd310c329cde7a1db4f0668c48d688a47342ea4a0bd281cc9195e1de107e292efa761c5ade767721e37dab1d94f4379cff791c6ed', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x7c22f8bdc2ee9a30d8be853dcf6561b3', '\x923b5bc4d7afcf36bf5220463b54529c6fa8932d1cddc5d29823dd43ea27e487', '\x0175f4da7c2ed270e025705bc719b62d93137412aa50ce5517e0270996b12dc9f214d82c6c', '\x01c38467163f5696c0a74edc305c7c85c4bff0d79d74f18c200512d7a99a', '\x01018302ab3aebdba49ecbaa27c837f9a0ae9eab7004c939c15d10bba13e47d91d3fbf0971', 1797303854582029000, NULL, '\x656f97aa0cdd6f0a', '\x017e5a9076cf023c796b88bd64d08f2f28c675e66c4ec846190a8fd8f4efd13ad51d86ced3ab9595b7ff8efe5e3ec4b21a84a73495d95905dfa71731c1', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\xf1b65081494aac551de8dbe850090041', '\x8ededc68188493b913bd8f37a0c5b1b09b12c9c5fdc392fef80aa2e04a718539', '\x01c75eb32366775f43cbad74e354a5c898cf818fc537dc910c99095523b318d60e518aae2a', '\x0128c0fe09533f6ba138fa0f31bc75d9e95c2283f86c526d9ee970222af9', '\x01e715346ddb5f5d069959a06ef879bf0c7a32bffed5a1424d33bc1a446ba3d8e11120a9bd', 1797303854592328000, NULL, '\x656f97aa0cdd6f0a', '\x0187145467e17a3d0abb00a3039c88d7011452418ef90fff6839ae43254c8055270fca1e3e94bb4fe67679420dc7ddc72aea503f8493d504dcc17ee81e', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x318d30cfd5712f10c39dc0916579ad54', '\x186c271e6e1b6850ddd826fc9c8bf7a3c44e7c39b12cb8088db6c64655518e74', '\x01663e7774685c7b62040171786ffd72b6c98d3e576b6e10dc23a22e026382319063a806e5', '\x0153c8cf3c4dec2b8ba2de5f2d7ca80f47db4941581eee49aa8ef0b09086', '\x019d2c8d7876bc45b6e0cebeb44c9637185c4f923a8d5f4228b2a3122d068cd57ff07e62f8', 1797303854604714000, NULL, '\x656f97aa0cdd6f0a', '\x01ee2ed954cbe7550443c455a0fd8c819bfa25f23958f5abc862752dee5cfb42cfc6ab760c3d89c0f73f4fdefe5ff53604869e7936ae4894e7ecd5176f', '\x9c35c34d868421516a7a8fe0a641e4ac', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x9236d3943ec4d9df389aad5f51592bcb', '\xf1500b1f8dc4eb2949403572dee348a9500a76837d16424cd66587867d0ead7b', '\x01454bb37f589fe8c56a4251ee274c5fec55f8c3f5ce0646b690eab9da3b114861ff038d1d', '\x01ed123e95073ec81a52a0e16fabf1e89e4101d37424a49b9182d40d0aa4', '\x01837f09879aaff84b854d5208f27b538fb6b63d2af0781b6703bca63550dcd413189f2fff', 1797303859366862000, NULL, '\x656f97aa0cdd6f0a', '\x015c03b6af1e153829abd36e8da8e5dc7426658b0d7f47f4de81ff47f5a00560ecb7c222ac076af5ec6cb9fa921059bdf938d024206c583d310f0dd1ed', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xff3c80f4e0b2f0d0a04a42182ec449fc', '\x199cfe78370e232447bfb2e40c1c502d', '\xf75a39ebd868b7e83670f41ab2ae40115bdf2d104109ae1485e557b7cb728c42', '\x01e55025e5cdbfbbfc1ea43cd3ce98ca321913580119c36d4345199bd4625badd84d1fd169', '\x018a229b90fb5cef7c8d4272a1b4846ac265a2de96fb09693bdef5d182b0', '\x01c3584c7c6c0169d7dddca1707465632f8434cc4b3c58e26baf07772abba1f62b25b178a4', 1797303859377398000, NULL, '\x656f97aa0cdd6f0a', '\x01c6a4a2160bf8af5c853615e2f1717430790d7d9fc8dbeee5fc57bec9334e8d7ae4c8fb87ddb437a303afd41ccf7f2a3fb4620431868045505d37d923', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x33ab6cc94737649bba0fd9dec7bc5089', '\xad6ca563ad4928bf99ae5d4918598b77141da72ea54a66bd2ca5aac62320c153', '\x01bec16a36895170f3e28a96518dc4a72d49b324bf511e3facd19c029a3784bb11c04bbb87', '\x01563394d48244e8bd31d89ed88ec0d286417c07ba8ce9ae286d69a9f629', '\x01c1911bb06232341323daf27d6b42707622bf17fb78d5cf39044e206e05f7dc2da6aedc7c', 1797303859387206000, NULL, '\xb240307fb669c738', '\x0187075dc45ce71768ef2e3e61a9c1735cb48a7221630509a8e86c7467240fb80c69544996472082704599e5c92d793b290c5d43a92b29a6ab8125c313', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xaced2ff3a91ee04f3f379007ccc51dc4', '\x06014dc666e8af8df19163e98c1d7e4a', '\xf0470b13e30e186f8c8bcc1bd466a1a24a1f0edb933ab8610d4a1671c86535ef', '\x01d65d0a753213f630fe1202339f76cd2463b6f2d72a972e78693012a8f71533c5f7bcf74b', '\x01e296ed02f02d4b03d7e15a7211a9a545076c70c7c2389ae3196d9d1a73', '\x01ed35be2afba33963b7109c06a84537d47fd73063c4e8d63767f1986aa061d36e135d753d', 1797303859395945000, NULL, '\xb240307fb669c738', '\x012b3108b76d3755bdcdd0116eff8a7b974bc8b61617f8d2b5ee99aa19f54218c3e965149cf59e88dafe80ebccd44204ab3f911749fe9252829d8297f5', NULL, NULL, NULL, 56);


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


