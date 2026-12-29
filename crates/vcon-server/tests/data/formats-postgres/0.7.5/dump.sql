--
-- PostgreSQL database dump
--


-- Dumped from database version 18.6
-- Dumped by pg_dump version 18.6

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET transaction_timeout = 0;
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
    CONSTRAINT admin_audit_checkpoint_signature_check CHECK ((octet_length(signature) = ANY (ARRAY[64, 2420, 3309, 4627])))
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
    CONSTRAINT admin_audit_signing_key_public_check CHECK ((octet_length(public) = ANY (ARRAY[32, 1312, 1952, 2592])))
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
    CONSTRAINT audit_checkpoint_signature_check CHECK ((octet_length(signature) = ANY (ARRAY[64, 2420, 3309, 4627])))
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
    CONSTRAINT audit_signing_key_public_check CHECK ((octet_length(public) = ANY (ARRAY[32, 1312, 1952, 2592])))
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
    CONSTRAINT server_checkpoint_signature_check CHECK ((octet_length(signature) = ANY (ARRAY[64, 2420, 3309, 4627])))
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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-28T23:10:06.87649Z', 'cli', 'tenant_create', '\x3b8cc8742d921b01a213f14e4f4bd1a7e0f0acedd292f124dc1fb58779f52295', '\x010a7b695c79d97f9e9fd29df5e8cb7e90f6bf5982020fe5b3ae88194e25a1b44021148157c6c7a8cbbe9bf40d46301b63c87395530b537102bb1bd963', NULL, 201, 1, false, '\x8b7a99f26868c852', 0, '\x1704390ce7e4f6c74df280fa7b206cd68e4dd18333e20947737b99f3b4669d76', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-28T23:10:07.944868Z', 'cli', 'key_create', '\x1dc98d4b50d3a11e6044a3a146569b1ed09190f851031e324da74e32167e9045', '\x01448310ad96916e3d019b427d859af30bdca2315a5c15ef2b8f67237b0c45fbf5620fde03f5e7df6fe3416666', NULL, 201, 1, false, '\x8b7a99f26868c852', 1, '\x3c8db6aa07a4175ecd57a1ca61be1bb967a0892ead6501509f02dff5c4c00f67', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-28T23:10:09.033781Z', 'cli', 'key_create', '\xd77c12d3d14df7626aaf565e4ab681e2ed7d47b8bac04589f47221322703c9a8', '\x01d4dd17d39b291430b65fd8dc2bc89b9b7a667d4ae85d283e325d5cc2fb6d31c615715cae2b74a664ff66e7aa', NULL, 201, 1, false, '\x8b7a99f26868c852', 2, '\x4f2797b7e702e433fb4e67ca10e3674d1fd5c064aa4af0b94ee1d1564adb37b3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-28T23:10:10.143297Z', 'cli', 'tenant_create', '\xbe6b6adc918010388ac42a6cd718a1e26f14ae077f45577cfc4a176edc9b45a8', '\x01545c487b127f23f10a586e86c81ee584a0ef6d38dcafcbaa175ceebcf6e8c7cb737848ecb68b89c40b0bc0b9d1fb778fbcec7838ea242f8661fa6813', NULL, 201, 1, false, '\x8b7a99f26868c852', 3, '\xe3a13c9912e62b6415a0363851f7e8ab406b2c639e3720068537383abad20b43', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-28T23:10:11.184995Z', 'cli', 'key_create', '\xbb4614c4c4839ccf85d0aa170f14636d6cfbd769fdfacd230ff94615325c75d5', '\x01704f69696d93afa9126bd77245275c91b057ebe54be00018339c0a14b5445fa396b2327297ed1085f9a63910', NULL, 201, 1, false, '\x8b7a99f26868c852', 4, '\x01f3ec6487269f6f78ce00ed26bd693e10e7d855a40c26e657f9d4c0f7576211', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-28T23:10:12.275127Z', 'cli', 'key_create', '\x46d476634bf0d8a10f52e7044ef6f6bd0251dbffa007302dc105bd6156dfde50', '\x01b10a4174aafa2e17782c8b6ac6daa426366b8ee49f48cf62fed8682c2e0f100a6dfcb2cd0b7dc0cd9bc682af', NULL, 201, 1, false, '\x8b7a99f26868c852', 5, '\xa660c8f44eff09671c6d14fcdca4f3abb144b525e663efa7ef8631a2f0ffd680', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-28T23:10:13.255534Z', 'cli', 'key_create', '\xabd5592811292ac0a028c6ba14cfc29fa36388256d53d32362451d44919a52de', '\x0116fa327b4c2bb4e23e169a8b6a263f6c54f1f5fc7a89a6fd35b8378c34c376ab4d487347ba759dfbb2c8c4cd', NULL, 201, 1, false, '\x8b7a99f26868c852', 6, '\x67b5f3e5af2b460148463a623965c23737d504a8118aa928ca95d326bb8d672c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-28T23:10:15.22963Z', 'cli', 'user_add', '\x00f6bf9ed6af6e2e567994d38dbdd57c089c84a7d20c9d06cfd9d59138bf9695', '\x01048d7dc96864111a78bbf5443bf007eaced47f6915ede275b266b739496250270b1874906f2303706673e643f834c5ac333c0ac74dd68ce9d06f4e59', NULL, 201, 1, false, '\x8b7a99f26868c852', 7, '\x03fc04e715388b356b1714b8ac4ec8f7d7bdb61e7e73c5122e4029de3d7ce44b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-28T23:10:16.232387Z', 'cli', 'user_add', '\xbaf2184cd58a715a3f5e73c92872444b7a8beebffd840c51b4381bb5ab0a714a', '\x011b5c3c15d9819ca7c683812bd0b4629aa93bfd18f360abca164a1adc52a8db090e95f85ade5397aa8d91cf3be2770bbffc8e125929a4326a31dfdd4e', NULL, 201, 1, false, '\x8b7a99f26868c852', 8, '\xa3898101573419c501f530bbea6dd49b553ce1f656265ecbea703172c684fbfe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-28T23:10:17.172886Z', 'cli', 'membership_grant', '\x5270dc8f6776bea7c9297738ff3e945e0b860584781ce067f2a499aadb9b2c62', '\x017214c0d8b82ef8f97976db76062d98d39d6d6cbdc8719492faa70c6d167e34cd5c8e04720d94ff7b43d9af8cbf74c7a571ebdbb843bf61712107b9a815c043e078a52b3cf2a7ea5125664e0d381c6349a6f5282a965f798813f85b43701871e1b1094a2d', NULL, 200, 1, false, '\x8b7a99f26868c852', 9, '\x38b11e26908879a0afa646c9741e53334615e8d966f64bd3e7ebbfaf0ec9bddc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-28T23:10:18.133467Z', 'cli', 'membership_grant', '\x018628e320f7abbf2032caa0979bde60e20915ac265e9baa15976dc7ba03c66c', '\x013e2f69e125e6c0fbad2c0ed55fcc63f9b652f46ac2ae994f66b02affe9233dd61d707e85078838d7e198147b76672c492bccbfbd1813675905b09100f23e95f5711fadb21ec6ffe937e1a54fe6a170248da358239a32de0e1ac2e0f9707b94b1498c840296', NULL, 200, 1, false, '\x8b7a99f26868c852', 10, '\xca387fca088f5c9a055012a3f91141796627954af29b36a19eda755957b2acc0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-28T23:10:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x8b7a99f26868c852', 11, '\xb688be1ee8afc2392a994b15d8005c83c4d344dbe7051465fcdfecadaf6b9d48', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x8b7a99f26868c852', 1, '\x015ab74e23c706b57735edc6e88b82cb56878c355ab597a9009ea29349be52aaf51d22f5ec72ad54d596fcc3f8c9403fd8b4af419f3f7a3446c385de25');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x4c7a3bd3ec322f6f', '\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xb6657cd44636a4f1ebcaa5b0dde4fb6fa3aef544803f34bd222ebd05db2851c0', '\x0108fc8ec47aac2e3596638d9f2375f8b146ba7fcd7df06fb6db0b8e050aa28af7', '\x01fa09ee07b624a7fa05361425c677312b61042ab93d7a9713b493129778589fd1ccf387b9c82f5ab684fe98', 1798499409033781000, NULL, 1806275409000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x093b8b3ee3b7c579', '\xd6444504db026bc9cd60fcd1dea27067', '\xb5f6de9d86ca8652d504ec94cad249e458e2654d61ed884d4e0b3b9fc38b9c74', '\x01bdae8823e5cddd8f93cc08b549f839bab510098ea3d9cc73698dfe126c923783', '\x013796cde243c395b03dd5911bdeff9d8306749e243b5bf43bf22c6378392d14c372c777f1bb73d1546e90a2', 1798499412275127000, NULL, 1806275412000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xca9259c2dfac312c', NULL, '\x9d0260a11cccea40be387473d8a2e66acd35e36125b546d9c8cef2a36f26cbed', '\x014f1e06faaf5db0c9678edf9ca742880ba72399968516ed93f1378dcdcfceeef273', '\x0175f8e28a49af260acace8971c967e052b5632b01904bf123a9438527fc404b', 1798499413255534000, NULL, 1806275413000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xd23852481df90840', '\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xd01871e9904dac81d3182c9fafd5cd63767a3a6ede17fd273015ba358fb0e6eb', '\x01d335272cd558b35a432dd16475ab2a45c5e12e536cebfe1e86518212f6f334fa83a83e4415c145d659b8b4b328d55ae12286496945db467c06', '\x0127dd5fef5c7a3fd8528c2474b5e417bc4c4aa4e65fa3f78d97987f3b2e8677af7485e76e51c67d90d0ea2b3e89', 1798499407944868000, NULL, 1806275407000000000, 1798499400000000000);
INSERT INTO vcon.api_key VALUES ('\x7a71c43acd0772ba', '\xd6444504db026bc9cd60fcd1dea27067', '\x4a8b2d16f64ce7730791dc620ca72ce0eb597691eef8fbcb2301daad4ea6e3a7', '\x01a219be7a539587d2b87127505495962858757ae19c850dc77011971dd0089bdc7d7f5ba8957e2ef8d425b4ec68da84b3120a574048fc2ab426', '\x01bd4775b114acca52d497336f930d0d924dc3e475625976d232d732becd70c6303450c4b9fed43830e441546cb6', 1798499411184995000, NULL, 1806275411000000000, 1798499400000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 2, '2026-12-28T23:10:07.966295Z', 'cli', 'key_create', '\xc489bac6b07ce576e08ba7178b022465b1fd1668d5a41b86d918426f93a2c21e', '\x011fd35373ef70f4d2df747ddeb655f4337394d3e717cbe711a9ba709902e07472ebaa211b7a700f765eed37bb', NULL, 201, 1, false, '\xfaa36fb94af95400', 0, '\xa3643b4617f1a600c3804038ff2ad9528472e63797320bc532039c7d2b105730', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 4, '2026-12-28T23:10:09.040785Z', 'cli', 'key_create', '\xd4c4205dd7cf3b258f99218af9f06c61ba15ca4b6623e25cd210c883fac1953d', '\x01c6dc15ab5f640bf2374e0b9f9d54b75bb60f2e9a3dd1e68bda8e60bc37a8b1182182958a7ea360258fab251b', NULL, 201, 1, false, '\xfaa36fb94af95400', 1, '\x1b7326e6f5a2b2ef5144ed89967c35e9431130121b46280f7bf0a0ec9243804c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 6, '2026-12-28T23:10:11.197089Z', 'cli', 'key_create', '\xc3b81f58c8994a8e380527ed5abe60740d64d32ff595514024177290e68924ab', '\x01086203d35d518604f9c0a2f470bb7cb7f2362709a32f100f9e839a836815585976ff24217c1062995807069a', NULL, 201, 1, false, '\xb2b8e96fbdf59cbd', 0, '\xc81c942111a4a7b81af015a3f3ec4f46f1285b526a7ac64d59826ee6c0147dfe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 8, '2026-12-28T23:10:12.284482Z', 'cli', 'key_create', '\x54fd4d0ac07bb09df59fdfe62e6d7a16455b725dceb89993380c91d4732c042d', '\x010ca8029af06cc079b1713b408f3519576bd2d1a3e20cd77d80526de18f0f48000ec29d8b5377ad573bd5c264', NULL, 201, 1, false, '\xb2b8e96fbdf59cbd', 1, '\xe795d81a722a990bb0da7eaf6f4af23d61652516f677befa013d8eee3d60ecc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 10, '2026-12-28T23:10:17.181056Z', 'cli', 'membership_grant', '\xc01119c195a04b336e005a7fbbcc75ab443b3443c3f4558d11ab7bed5c1206d0', '\x018e17321a728470332d642e9a0ebed1995b364cacc1c02ad742def45f729176feea9d70ce83ae7ccea28aff45e506bc5b8705ef0f525ed2767abec334a473b3a8185f5f6abcd3bdf4bed9c62a28b1891bddaf63e32b20f711b35bd170a03947f8186cf727', NULL, 200, 1, false, '\xfaa36fb94af95400', 2, '\x31465165f46557eeea8305079316683b79aae374020748ef360e888f4ffcff0c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 12, '2026-12-28T23:10:18.141385Z', 'cli', 'membership_grant', '\x9c033f7e6c45d2590ade77aa56635ceb594f59b20f4060911afd2deb1119a73f', '\x01731798d0d6081fc8d23eddc860c2df4847d00c9dcdd8bea81ced6740508382f316b524d17957ea85a2a318e61e7ef001d0fa52be2a8e20f5f7ceed33c7d1a68369bfe47378db42944dbd424360515d4f75b1f20d9056d332dd779c740578ca32c7632c86cf', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 2, '\xa69868bdbaaf187795463c5fd20ec3b4d96353053dc3b4eced2ecc5e01b8fdf8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 14, '2026-12-28T23:10:19.593533Z', 'd23852481df90840', 'create', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x01ab7a23390c47172a8a53d282a73c36ad8200a2919eeb801612104679aa27f5a42da8b4c909f22fec947d361eaaefdca5d5c68792ff929ab4c598e0df13d50785', 'f6925dc5c959bdbb3067c45191b99b5a', 201, 1, false, '\xfaa36fb94af95400', 3, '\xb3b504b0eb6cac6cd16708d2b952bd5dc86d17465663bffc136ccb6361d8f8aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 16, '2026-12-28T23:10:19.611345Z', 'd23852481df90840', 'create', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x01dedd3365c2778aa8c9f01ac05aa248cc2554a8cfa88707273fbe3c24e230e3ae36da19f1954463e41b1850942975b51330d602cda1432758043e85462972a7ee', 'a116dc5ac71437ffa41afa0be46c0aae', 201, 1, false, '\xfaa36fb94af95400', 4, '\xf64ada7eac52240108b044a220340e22b16725dbd76f9d3d9e3cb3db14f8d0f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 18, '2026-12-28T23:10:19.630936Z', 'd23852481df90840', 'create', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x01a0f960a4bb556cb8b9761705b822359e6dffe75ab454e1f8c8c65778360bfaa905043c05b3eeda8649b5f139f75d6762851fe1b5a91f757e4fdafa44536f870b', 'f450410a340c681d52fe7bb7c0b71d01', 201, 1, false, '\xfaa36fb94af95400', 5, '\x8367c8a46e0b6ffe3541b8ed7c744c2a9acc1a2d2ea04d75c3b57f9e71feaa40', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 20, '2026-12-28T23:10:19.651486Z', 'd23852481df90840', 'create', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x013819e30fd2a2a78a5893e172bbc12a33b000e57880d11bd1da6181099fca1f3f78435f7fb5e022b6db10cf6520b3ba375d298003c71953c107aca431ccf7bc29', '10838b6251c7edce75b09ed3acbcc0ce', 201, 1, false, '\xfaa36fb94af95400', 6, '\xf3d44325e635f67e2ff54fe7d248a2f71012d38c787da1e14ef24321bb4be8ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 22, '2026-12-28T23:10:19.6656Z', 'd23852481df90840', 'create', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x01d489b820a000564e6506670b7046a1d2d5c6a1dab1b45498592d4b8fbaf62b7d450bbdb4e118a526554545b84f6700fa0660a7723388622b9842867457d0195b', '3b1325f6f6ff0087ed3cce94a5ed2b76', 201, 1, false, '\xfaa36fb94af95400', 7, '\xdd7ecb9f4a08c280251f97c491157d9aa48e5b49cf1ee04263b2cd3dd1231f30', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 24, '2026-12-28T23:10:19.679981Z', 'd23852481df90840', 'create', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x014aea4bae78fc3c8bf0df95d1d70e342e4d6210dc1302e30b3ddb9047d17e8e8dc3b533dd66988114af42a73f6197eb98f3baed375fe2b47c3a30fce42af82ab2', '475eda5f84a9c0e312fda966523cd5b1', 201, 1, false, '\xfaa36fb94af95400', 8, '\x22d3143274f371f584fcd0cdf24525de2880d4fc90f535262018eef993c43981', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 26, '2026-12-28T23:10:19.694366Z', 'd23852481df90840', 'create', '\xc48dc33822efba5bfaf034adca53e6bf455224939679a7d1dda3784570d409df', '\x0143ad898ab1cfaabe74b06fc18640d29a3b4afc37a594897bba3fd6bdd4de86962df3ad0a08046e40a474f183972a2f371cfef516684d24259c0c4d9c3b570b4b', '4f7fa0e83cef76b6f8d5aba126de2b6a', 201, 1, false, '\xfaa36fb94af95400', 9, '\xf7b7075c85da7b3d12cf401cd3060345eae4d8b3198a077ac201d6b7f63056fe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 28, '2026-12-28T23:10:19.710002Z', 'd23852481df90840', 'create', '\x8e6cb4adfdbcdb5fb4e9e3ce24cb8703413294f6f3008c2b3be6f73218a30f9f', '\x019da9cbacf6bb1a0545a2162fd19263d75baea5bae08cf43e1b0eaea078ae21c15fac6e0c9d12230d55ce71ed0594499a36e9a44586aab375e5a1dbf35e1e362f', 'b8608d0b6db74090511e48962abb10ef', 201, 1, false, '\xfaa36fb94af95400', 10, '\x077de6aca0cf5f79c4db6a6c76f6987ccf63eb61dba92a8ed233700a1efb86c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 30, '2026-12-28T23:10:19.723894Z', 'd23852481df90840', 'create', '\x8885f8b30a8984df4f1e6b1a98047e7fd1270faa748d19d6e57d58f77556af3d', '\x01d995c51aff702beb8d1dda2ddaf56ca6f5c3ae34cd409e0516bb998d91123578bea53dbc70520f4df9c1c7a762f29e6977092181053b3acb370433c1e727cc28', 'dc8ac4565c701405f088465b9d0b4daf', 201, 1, false, '\xfaa36fb94af95400', 11, '\xa9927986629f00fc64b9b03a3742b0ac0af9860d7c9d01b5be5d4ead8fc33a78', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 32, '2026-12-28T23:10:19.741056Z', 'd23852481df90840', 'create', '\xeca538cada982c492e4c8c5437e7d9842dc4996df86a96334634eb6a9538d650', '\x0146170ac9d3ff2415ecb8d4e893684572ca8ba73e1cbe3ffef4d7497dfa261997bc138cdacca5c25a3136e0427d9f9e759ad98062e83108e4dcf4c284020fd127', '6fd927f4a2bdf7502eb47e51a5f52aca', 201, 1, false, '\xfaa36fb94af95400', 12, '\x4aec009b152e218151e04336bb4de625f6df1908873ecd7ec37e77b6273c7fe8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 34, '2026-12-28T23:10:19.768659Z', 'd23852481df90840', 'replace', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x01c7f208e8a82b159b2f1ad75c4027825f042c9e24a76b689de5feb4771aaceb7939d26faf2bf4ff4fb3a4a8c6281a11c22e8f4e4cefc7c0d0c511eb3f542b4e24', '867c0274ae9f509f6df93edfc4083f0e', 200, 1, false, '\xfaa36fb94af95400', 13, '\xa373214b900344db68eded2a4288d37d0c9fe48394c4bd1124b304b4e7693c35', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 36, '2026-12-28T23:10:19.787253Z', 'd23852481df90840', 'replace', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x018f9b841f5fc5ee04b864b10643b3689245cb71b5cb8f72d2ca37ea446a9eef30e61a0ca5ea7e136a627c60947bacf1fef8749c98000056ebf2793a4def06bf1e', '5caaf7741449cceec7c4e1c5521187e4', 200, 1, false, '\xfaa36fb94af95400', 14, '\x22b544587debe3c17ce77c5ee6e840da0a5c11447ba038736dad773acc6c75f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 38, '2026-12-28T23:10:19.797612Z', 'd23852481df90840', 'delete', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x0154d756fb561f7c8b11808166fffc7c25018b3cb3ff90e1a62d1e6a8fa3d8f73076806acd7a010453887d020e58e1ad9f93ea2e75a8b69ff1a62649cb128e03a2', NULL, 204, 1, false, '\xfaa36fb94af95400', 15, '\x0f51942c837aff12be4faace37992e2f03dee79c32073a5471fa0b8b221e6f97', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 40, '2026-12-28T23:10:19.809761Z', 'd23852481df90840', 'delete', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x015ad9fe90c8d3be9f8dd91efae20d29325cdcac9444be1fc5e4124e89317781b64c10a948bbb83936315ff7f0fb62a1ba57c6f17d4d5ec6b4272e8dc933aeb0c3', NULL, 204, 1, false, '\xfaa36fb94af95400', 16, '\xe7dff0cea0bae3de28bb90ef4ff38425bb93db029ea764ce8f85f967607946b1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 42, '2026-12-28T23:10:19.82073Z', 'd23852481df90840', 'hold', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x013db0ff85cc721c6d8a723e223ca12fea7503bb89ba94f8ff4a07221575879aae35ddb0ab483916e9342dbda4e6689521ddc5679542096342e7059798f5629009', NULL, 204, 1, false, '\xfaa36fb94af95400', 17, '\x10da3a70c113d36c1b43db8c93db15ef60d8972e3f31ddc5f89c3db9ee386553', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 44, '2026-12-28T23:10:19.829067Z', 'd23852481df90840', 'delete', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x018c5fc6784304903bb0ba2308dd6606affcb6be24ff55ba341434f6109ce3447ccce632f84a5f07dd40727e760fba3124a491a425fb583fdedb0f5d37576491bf', NULL, 204, 1, false, '\xfaa36fb94af95400', 18, '\x69d1b8313f97392c17049930eee2acdc7cf344b0c552135e7f23446154b4af17', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 46, '2026-12-28T23:10:19.841597Z', 'd23852481df90840', 'hold', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x019e15532387212a3851ba23feae7746a88692961ea8694be6da92f525fc79974ae1a86a6788ae9458aa23ff8441aa4169e557be9894e7ea2ce5460405a548117e', NULL, 204, 1, false, '\xfaa36fb94af95400', 19, '\x81af96d727761aa19e99416c80ee956bc92edc6ba5e84b2469bba126cb4464ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 48, '2026-12-28T23:10:19.857467Z', '7a71c43acd0772ba', 'create', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x0124e563f0a6e14f1151c9697baaad388a51bc89511952e37bef29f71bbfef9b6643c8e19d78f1d42dd3633c6fa348eef8f1ff0d39d4f2dabdfe7da19ba06f4d7a', 'c525e78d6fbc35a96c1c8901c96eb0de', 201, 1, false, '\xb2b8e96fbdf59cbd', 3, '\x19cbd68515019c5100115fb422075f25db385e90f235b6ff4fcd0802cf3c23f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 50, '2026-12-28T23:10:19.872659Z', '7a71c43acd0772ba', 'create', '\x4c1502f752a54dda89198ef310e3f36b0b898e4311dc2d513dcef8c7eb4e4372', '\x013b4d70513b993ced98dd3cac130764221bff414d7b0b0bba00a58e98a55c8b7e029aefd1029225681b077784a44715d6effddfccd279e0bbb307b6626ec5980c', '92c8a6a80119f268a60fd8475c54cda9', 201, 1, false, '\xb2b8e96fbdf59cbd', 4, '\xeb59b4e6e96d5b25d51926017595eba56366e8054b16afa41acb2bb30d4f4abf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 52, '2026-12-28T23:10:19.888062Z', '7a71c43acd0772ba', 'create', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x01c3f801c8ec4d4c55b65f00cc769b80eb43c74f104af5dd0109b9fb5014c8b77e20ddd8f45374feb7ce25be304689cfb10f1003a4f282ef7e3710d2a0897b96f1', 'fe7a16be11750092a6414748117668c7', 201, 1, false, '\xb2b8e96fbdf59cbd', 5, '\x215b5b1e04800f0809669d251a47cba8177cc60eafa515088fdeb9e07aaab304', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 54, '2026-12-28T23:10:19.904713Z', '7a71c43acd0772ba', 'create', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01aabd33f64adfd962a58eda8618240b3074e30d51d2661d5bfc0245746f4fe5ecc0e6b81d62e7bc49745eac7d85023c814e7dc964b5f230e3174887c41fba94b6', '28419f47602f5c69dfb28902cc62d830', 201, 1, false, '\xb2b8e96fbdf59cbd', 6, '\xb35cb2a7badcaae6ccfac88e69904e4de3f9881dd5a2137057d842f353a01ad5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 56, '2026-12-28T23:10:19.919713Z', '7a71c43acd0772ba', 'create', '\x3c87f2fc56e65bf0388ff22f60922a2e25137eeb7c0e2ca3995782f90706d0f9', '\x01a1f4e7017b79a273b04d4acf36f47f8926a7de185c409f23429179852612b4d0d042804efd5e5dcb6614caf0cf8807762727e48c5fad9603357437d05594fbcd', '8fdf62ac845655a7c852fe1120adf4cb', 201, 1, false, '\xb2b8e96fbdf59cbd', 7, '\x897f0017e2a9ae8fa703e129d584295307d043fb2cdfca107cffeb275c6e6f0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 58, '2026-12-28T23:10:19.934719Z', '7a71c43acd0772ba', 'create', '\x21714d02be0a5e47b9182d33c11df86f5bc677bab222f46ee119261170eba4ca', '\x01b6e74ba376edb7998cd2e839568dc251f416eada186092b102136b8f5d01fdf9c441a0521224a5a96dfba7cf461134a5a9299649e934562c5b86e06475e59aaa', '558959ab8016ef474f615f18795d497f', 201, 1, false, '\xb2b8e96fbdf59cbd', 8, '\xa26790b1d7631854a5d037f6664e4c04be0d80baf4089035476c23387d4010b4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 60, '2026-12-28T23:10:19.949478Z', '7a71c43acd0772ba', 'create', '\x1377701c5f16a7dfa3ca04cfe4636034dd1dd971a42aabe3ad0ae86a151e7a1f', '\x013c32840fcd4fd6158e54be816c9622e2c27f213691e165eec368d6f13b56ae674b553a82fead8374369c68b42b15a5d308000e1c6319943e2e2b5d378f2df43b', '157afd1fdc30ba09f05c27c77c8b580a', 201, 1, false, '\xb2b8e96fbdf59cbd', 9, '\x0cb135ddb0622f5a15d162c54d0ea44ac6c72c5508a5262c4c545c8eb45c69e3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 62, '2026-12-28T23:10:19.963855Z', '7a71c43acd0772ba', 'create', '\x637c9626d96e811deedcbd191f0419ae5b91e3916a5bf3d31c2f81c90760d964', '\x01f896deeedaa512f044548b10ce0efed52e71838b3403c20cb04124d639f3ef3b01c72071763417f9a633f450582be7776eb7c4a68b60b02f9b831b23775736ee', '13bee513d36871661f5ff27c7ec86941', 201, 1, false, '\xb2b8e96fbdf59cbd', 10, '\x5ecc2af9626e3400dac78e7d59599706f2974c351bef2d2c8c774ba880b39f4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 64, '2026-12-28T23:10:19.978205Z', '7a71c43acd0772ba', 'create', '\x7f4fe04c2bfa76f87a2d102e791f579fb9e99e8309762f56058c406bb141f4b1', '\x014e669967571c1e15be0f275f683f76b2ee9d22c2c61b2fae3938fdf3f5bb835b85fddc264f9748edc20cccc3f7d70839c9622681978b6646f3c00c4916fdadc6', '3c2e32c1638bc87e720fe936f9bf3a56', 201, 1, false, '\xb2b8e96fbdf59cbd', 11, '\x331892bf00b7d0dec69193f3fc196d2347c31cc2a5207ac10a30451a98d66978', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 66, '2026-12-28T23:10:19.992703Z', '7a71c43acd0772ba', 'create', '\x205071e81f4f8141609342093ee8bec174aec21a931a0191c751a90b4b3a6275', '\x01bd5a7285b90e6c55e18a1353406dd2cc16b845d8ad3a23260658f328ab61a3d47963945f7bf1867fb8813a03956cca18bb1c86e3af89752a155a37ae00288433', '47c13b8092432f9eba7fc0f11496a4bd', 201, 1, false, '\xb2b8e96fbdf59cbd', 12, '\x1e821e092285142478617db20c7eaf2ffcd18a9e105ac40cf0b2c613221bea24', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 68, '2026-12-28T23:10:20.008813Z', '7a71c43acd0772ba', 'replace', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x012db321262c5ea0207492cf420493b41cc442fd3c7af799f9c7bdfeb7149a27ef03db7456347b0cff37a3553390ec91543d4cd455a33c75f5315d53098c67a25d', 'ce579156ad3d6a406d3b13f52f5d49bf', 200, 1, false, '\xb2b8e96fbdf59cbd', 13, '\xe105332150333f3d8e3cccfc9be97a4fdf2aedc25946c710f8a897478a3a99ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 70, '2026-12-28T23:10:20.019238Z', '7a71c43acd0772ba', 'delete', '\x4c1502f752a54dda89198ef310e3f36b0b898e4311dc2d513dcef8c7eb4e4372', '\x01c49b8f8b315814ae9b1806f653147af9bf1d4a1d93323e3ed50011f4a7806651ec974c735abcff8b1fc95076547eb1f32d95746fe5a9decb1b4ca4b490e8365a', NULL, 204, 1, false, '\xb2b8e96fbdf59cbd', 14, '\xdef3e7338237fdcdd628b8758d040a7bb96c61b6ab29f3927073e1098fd1623b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 72, '2026-12-28T23:10:20.022505Z', '7a71c43acd0772ba', 'purge', '\x4c1502f752a54dda89198ef310e3f36b0b898e4311dc2d513dcef8c7eb4e4372', '\x016d4d0347b37037016b97eebac59520d6d2d3eb608441ba4cffb373ea89a9c977eabd505481f18becf29d8cf47803bcec526c374886c09c37cdf1127d9b2695b7', '92c8a6a80119f268a60fd8475c54cda9', 200, 1, false, '\xb2b8e96fbdf59cbd', 15, '\xe8e15f8b7c2c6496675e663d0ab66cd43ad1550df4dd2e5980b3c85fcd534799', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 74, '2026-12-28T23:10:20.051046Z', '7a71c43acd0772ba', 'hold', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x01a26ab79beab0ca107adcdc90909aa203d70be6008e4decdbf4cc0395a07b8c775af41d5e3adb44e9854ab91f4096f6d810878150fc35cdbb250ac94aeda900bd', NULL, 204, 1, false, '\xb2b8e96fbdf59cbd', 16, '\x014f55b96f3b31937c97d543137b26e6c469ea9eafbf3c0fd6357a8dddc17571', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 76, '2026-12-28T23:10:20.062026Z', '7a71c43acd0772ba', 'delete', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x017247bb0ea8b67538affad4f395d2df3467934f63f9cb991c3a85fb4f13c6704ed4233d21d961e4cea25694b6338efcaa09a94e73376e9d656a5caff815ce206d', NULL, 204, 1, false, '\xb2b8e96fbdf59cbd', 17, '\x15eb04373bc2b5e8858e799663cb30611a76e6d699761d287b4edaf550eb217a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 78, '2026-12-28T23:10:20.076797Z', '7a71c43acd0772ba', 'hold', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01c30dc2ff4ee6622916968ab626b1cd50913d6a7cb166f5578e39e3bc882539a24fde3d1218d14d8275fe40e79d81826cd26573bd506db3cd29815212d428d64e', NULL, 204, 1, false, '\xb2b8e96fbdf59cbd', 18, '\xdd04699ed6222d3b562b185c98c6acbb3808795c2f6380a3bd39023f1c8cb4f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 80, '2026-12-28T23:10:20.093383Z', '7a71c43acd0772ba', 'replace', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x016e4bf681b3b9e442a2848fec98fe104f97a3edf94d4a179f3ec626f6cea58f3b591b8b310b3af68254ed857d5c0e75cb5cc85a14771bb495e149e075a3dfdf50', '4fe703d3f2a37974a5812e75f34066f4', 200, 1, false, '\xb2b8e96fbdf59cbd', 19, '\xc8736ecbd06ccb834e7a473437d6307908ea77d55c65169f4283daeed155646f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 82, '2026-12-28T23:10:21.177705Z', 'sweep', 'purge', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x013a538b50c105bd08e9a4276c2f8ff3feff99da7c38a9343843ade1625b503c8245cf7bf4d408cfb3fa57dd2ffd862e79bb83db734f58a30dc479bd570e42f91d', 'c525e78d6fbc35a96c1c8901c96eb0de', 200, 1, false, '\xb2b8e96fbdf59cbd', 20, '\x2c8edf795decbbd85f25e58fd04c2b7a660a63226968615c93f75a7cffd5c391', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 84, '2026-12-28T23:10:21.565667Z', 'd23852481df90840', 'legal_versions', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x01d7d04e9f6c91a09270cbd7e814595f81479ad82bce3d3afad89706f654b346dea720728631274875f4c3e42686dbf744feb02526aa704d18204752138e8eb7a4', NULL, 200, 1, false, '\xfaa36fb94af95400', 20, '\xa3d8f14e9a4cf5d48160307e7a79de4722b3b6da9fc9406ed4f7d4b2d9b696bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 86, '2026-12-28T23:10:21.572739Z', 'd23852481df90840', 'legal_read', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x013b7efd219a39f86190a32e63c30c823534aca781510045efd457ba8cd0f16926b038f5d0039f5ab14d441900cd380fdde1b19c6aa531f1a06540606be42cab2e', 'f6925dc5c959bdbb3067c45191b99b5a', 200, 1, false, '\xfaa36fb94af95400', 21, '\xfbd332569d7887d97199f871496870350eb0961404fcf5c86b76ce69376d7ba1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 88, '2026-12-28T23:10:21.581228Z', 'd23852481df90840', 'legal_read', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x019e9b3bda0dc0ada463d9c0a992b21de11df6c968298669168563d4aca57d05fea0d42ea307c0f8acf35413e208ed372d798e1ff275ca2ec8426f4b2d1115b502', '867c0274ae9f509f6df93edfc4083f0e', 200, 1, false, '\xfaa36fb94af95400', 22, '\x97bbe0140cbdcfdc56a142bd4381d79f7f8abde7c6b863a692ae8f946ca3382d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 90, '2026-12-28T23:10:21.590196Z', 'd23852481df90840', 'legal_versions', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x0199d6948c8df3a895a516b2605d3e12684cb6ff9e312ac0a7499687ba6ae19f7daa52924ce2baa6cadee3f5fc012a55da5b3f46b446c333f4efe138c095526894', NULL, 200, 1, false, '\xfaa36fb94af95400', 23, '\x6714e2d8065b5c979270368a8f61a3f7e2cc3522f8789c322c1b82feac9fa23d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 92, '2026-12-28T23:10:21.596568Z', 'd23852481df90840', 'legal_read', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x014c57ad845501f960186b588d8837bd8be76c2d81b4f703476f639caa7f4d7a6f08c6098d538b19ca764bdf5a1c5eca862193423afb23c77a60427093f227e138', 'a116dc5ac71437ffa41afa0be46c0aae', 200, 1, false, '\xfaa36fb94af95400', 24, '\xf9ab42e93f8bf4f3bf6c75c70789c14d588c0fc25967e0f50d75e9ed02965e98', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 94, '2026-12-28T23:10:21.60494Z', 'd23852481df90840', 'legal_read', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x014f342cb8707c2abe46acc0b16a71e181b72063ba6005ae97876e43757649a72642ac1ee29f7dd81467a8821ad16a0f760a3f115efdb0c0619e050336b7b5971e', '5caaf7741449cceec7c4e1c5521187e4', 200, 1, false, '\xfaa36fb94af95400', 25, '\xd24cea28972aadf33b1cba4b92f610bfbda212d8438ee3978ed0231e64fc8859', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 96, '2026-12-28T23:10:21.614359Z', 'd23852481df90840', 'legal_versions', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x017c51ea15d7008077a7dcdc77d78dcb432e0235a9428b822ca324e1dee4c6412044285a1a9c4dd6e01cc7f154701afd7f8aea10dcd3b5dcf68456724a2badfa79', NULL, 200, 1, false, '\xfaa36fb94af95400', 26, '\x1cbaf3e9be83fd778959c926be1f1da2348e71d12e8eabe1a5dc20625f958261', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 98, '2026-12-28T23:10:21.621981Z', 'd23852481df90840', 'legal_read', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x01d9920cb9ccec92b5f1a4e7c09d6065c0b326e4af242d8723afab5b75cdaea951725d8cd28c60a9df681ae9514e5f13e5634d5378c1a50255fc7f39bce2c131c7', 'f450410a340c681d52fe7bb7c0b71d01', 200, 1, false, '\xfaa36fb94af95400', 27, '\xb00860588948bbbf37a746be2a46709b69dac14d3b85a645409069c7166272d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 100, '2026-12-28T23:10:21.630527Z', 'd23852481df90840', 'legal_versions', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x01d1fda7fe4f28d953a07bb3a2aefb51ccfe8738c54b4e87b3552c247b77c2bad5953b80c377e8c7dae981defd800bdd8c0d43620a8238d437d843113e2e4d54fe', NULL, 200, 1, false, '\xfaa36fb94af95400', 28, '\x510c37d25c5753bb9f73c89eca1d8087048fded80275b597d81531950a8c7f61', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 102, '2026-12-28T23:10:21.637126Z', 'd23852481df90840', 'legal_read', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x01858afeba5ab5fb6c9397cec1fd13f2426f0b4b904ff08ee924cbb3a5946f4f7962a09dd8913dad436a1194358414bf88dc1584e10933eb6a555883d556137411', '10838b6251c7edce75b09ed3acbcc0ce', 200, 1, false, '\xfaa36fb94af95400', 29, '\x4e6a32913c33db226a08727e502ab0445e2a1a2320dadbec25ab808d2a0e8979', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 104, '2026-12-28T23:10:21.646397Z', 'd23852481df90840', 'legal_versions', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x01f347e430f5a900c987498c4684dd33d1d58052026f89eb6a3c3810f614de1aafd13a22c339ea0b4ca781233f4da6d21dcbb688a1ae0ab6dbced1d2f403fe5d30', NULL, 200, 1, false, '\xfaa36fb94af95400', 30, '\x6d03abfbe53109463824ae4d3e8ae88b8f02fb6d6e452caf6eacf50ff701afe5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 106, '2026-12-28T23:10:21.653007Z', 'd23852481df90840', 'legal_read', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x01c2c421cf8952ca8e24523b1696a5dc162ca1c88f1678d5d97ba9c926364778bc33c6cbe59435e4de631506e96f6c979a3c6975372da348150b44a1ad8df94bed', '3b1325f6f6ff0087ed3cce94a5ed2b76', 200, 1, false, '\xfaa36fb94af95400', 31, '\xa0621898f95cd93bb12722eb97b1ff0eb0e65fa607e69070a4c062485f0042bf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 108, '2026-12-28T23:10:21.661158Z', 'd23852481df90840', 'legal_versions', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x013ff7e39115a4db0d392053dea191b4365f414d533e48dff39e809597235c572f128c1367f3d1266780d05b7473680c2c5078c022d12ea2082411cce54590d4bc', NULL, 200, 1, false, '\xfaa36fb94af95400', 32, '\xc547847b1ca06a80bdfa59e4d17b9b1420808038e382299703577a75cdeaa352', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 110, '2026-12-28T23:10:21.667278Z', 'd23852481df90840', 'legal_read', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x012c8487f78edd4002befe908857d51f34a3f317a30ab7cd133518ae4639dc8bb02f1518c5d89b0d497c3a28699884f60be1024c9477986074a6ba59b6367a6ea9', '475eda5f84a9c0e312fda966523cd5b1', 200, 1, false, '\xfaa36fb94af95400', 33, '\x62b68e619d00b40012924eb43ae40c960586015e3f0e90d5f57c1bd89cda8aad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 112, '2026-12-28T23:10:21.675121Z', 'd23852481df90840', 'legal_versions', '\xc48dc33822efba5bfaf034adca53e6bf455224939679a7d1dda3784570d409df', '\x010c5aaa69d182caf1b857ae2dcd319f9e86fbad5fbe26e0e7278d1e0e2da029e58a01a96c9eb1e088f3f72943487c56af7db7623a2964ecb96eaa8f947c2a064f', NULL, 200, 1, false, '\xfaa36fb94af95400', 34, '\xa1cccbc945e3423304fe593d8a144169a6db5dd2f0c35218c81c7cf7b141c104', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 114, '2026-12-28T23:10:21.681385Z', 'd23852481df90840', 'legal_read', '\xc48dc33822efba5bfaf034adca53e6bf455224939679a7d1dda3784570d409df', '\x01b2cd740d03b7916779acceee6be8b9da4bebacfffe26eb1efa3cf09e6186a80474bb149c545003a6433a890412a792b9a8805ea06e2ee840f4d8ff95f7f79f24', '4f7fa0e83cef76b6f8d5aba126de2b6a', 200, 1, false, '\xfaa36fb94af95400', 35, '\x2e1f5cf8885378736de46fe4572e4c66ed5620ba896665c0a7bd7d838ac4a563', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 116, '2026-12-28T23:10:21.690159Z', 'd23852481df90840', 'legal_versions', '\x8e6cb4adfdbcdb5fb4e9e3ce24cb8703413294f6f3008c2b3be6f73218a30f9f', '\x017a5a6a0abc37313dae7ed6164cd0acf37116ce6aa1d0a33bc632d3305d7999540934b689846eb313f8b56a6c033544299975f5ba6e94e9b597e6cd9a0a5a3193', NULL, 200, 1, false, '\xfaa36fb94af95400', 36, '\x20635888e06dd02040c4126a1e81cf8f15296add72276dc322781b5c323748da', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 118, '2026-12-28T23:10:21.696928Z', 'd23852481df90840', 'legal_read', '\x8e6cb4adfdbcdb5fb4e9e3ce24cb8703413294f6f3008c2b3be6f73218a30f9f', '\x0114d0653f6c71184d3ecf9fd92117661c9977ff33f67291f7e808e106a75925a082465ea61cf2a1ec3a412b2f2895db6baee61cb2ae3a1ba8ba04fb9e50efe7a0', 'b8608d0b6db74090511e48962abb10ef', 200, 1, false, '\xfaa36fb94af95400', 37, '\x897281bea3becd783e345072b94377e5bac6189d0b397a419eeb3e8f14a634ca', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 120, '2026-12-28T23:10:21.705306Z', 'd23852481df90840', 'legal_versions', '\x8885f8b30a8984df4f1e6b1a98047e7fd1270faa748d19d6e57d58f77556af3d', '\x01218f6eb728205a48bbd7129dac2d324144ae9f80095eea79882e2a8e26cc5757ac43a37ae976045ba9effea5ee0b3d0f4a3f8bf28c7f5b147a147fa95d43688f', NULL, 200, 1, false, '\xfaa36fb94af95400', 38, '\x4bcef4e3b2085414c2290a96e3339cb521021a19e9623de638b781781f29dbf9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 122, '2026-12-28T23:10:21.711419Z', 'd23852481df90840', 'legal_read', '\x8885f8b30a8984df4f1e6b1a98047e7fd1270faa748d19d6e57d58f77556af3d', '\x01b8039ffd4616fee0deb1700d3566e53eea3e81d140e0d7723af192a0576ae3ba3b07528ed6976ece2000c73ab9b9c211d917b45b22a4b3a368b7fb6bc7ee2038', 'dc8ac4565c701405f088465b9d0b4daf', 200, 1, false, '\xfaa36fb94af95400', 39, '\x0ab21cb6c49e89113538e9d3ae8a1cae318d1e4f93500411313c9b3364025568', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 124, '2026-12-28T23:10:21.719726Z', 'd23852481df90840', 'legal_versions', '\xeca538cada982c492e4c8c5437e7d9842dc4996df86a96334634eb6a9538d650', '\x016726815148676fd1be07003d54ce78634cf8175a308d685386125fb3fa2416464b470fb253a307bb690de374ca1b46351993df4a9eed0ab99de2b87157b781ab', NULL, 200, 1, false, '\xfaa36fb94af95400', 40, '\x6251e3a6ff2da97411a7d4ec717c86cff30ad2cb9bf8a8c76ae67bec793ca05b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 126, '2026-12-28T23:10:21.726865Z', 'd23852481df90840', 'legal_read', '\xeca538cada982c492e4c8c5437e7d9842dc4996df86a96334634eb6a9538d650', '\x01a168697a627ea6de802072268a4fbebdbb987e3eb0475a577515addb58f4c97468c1bdac2195cdd82a3f66111ae8f41260a5afaa8e522ef02a9218e8913da6b3', '6fd927f4a2bdf7502eb47e51a5f52aca', 200, 1, false, '\xfaa36fb94af95400', 41, '\xe68a97491282f18a810a855fea4eb28e76106b2676cb6e91fd9493f607f47595', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 128, '2026-12-28T23:10:21.735495Z', '7a71c43acd0772ba', 'legal_versions', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x0196564903c814866e40ddcaf9d3313d7ed69e539f06711c732fcd7ca6ebb231f2fce32247cc320ce8d2decf6b8576f057a20fd1be7db7d9d6d707fe975e24cce3', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 21, '\xf31965277bf0d93c087f0f18aada17ffb02475699c56779aeb55c816a2c942e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 130, '2026-12-28T23:10:21.742Z', '7a71c43acd0772ba', 'legal_read', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x0172d93910752859ae3f9aae2ea42503c7dc3e3f3c84fc120071f2e6e9dda2affcf4ed0bf82544a19aa0bec9b4182631e73e92919b1965a67d85f217d18adf0ef0', 'ce579156ad3d6a406d3b13f52f5d49bf', 200, 1, false, '\xb2b8e96fbdf59cbd', 22, '\xb7efe81d0006eb52402a25103d11d5bf6f7dc237ff026852f5af66a911ec31fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 132, '2026-12-28T23:10:21.750059Z', '7a71c43acd0772ba', 'legal_versions', '\x4c1502f752a54dda89198ef310e3f36b0b898e4311dc2d513dcef8c7eb4e4372', '\x0190c0271ecaa24e1baf434d05a9cf8ae2fd46cd6e3d1a60f5c0c1ad886b56cf3e371cef276e73373d3ac1f92210e93820c2225c0c7ee774288bcc8973679fa6e4', NULL, 410, 1, false, '\xb2b8e96fbdf59cbd', 23, '\xf9384b949e768534f2869e0d6d21906e7399d6e9f0afe1b8a4778ba90e126660', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 134, '2026-12-28T23:10:21.755977Z', '7a71c43acd0772ba', 'legal_versions', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x01d7e18b4b6df6aa87d92b7a80c1ad89547f8ae599ff4db2dd351a8e587ea419c430f5d2276ddf78a1656f73320c5b821e82346ad2ad7c3d375314dd29e91be7e8', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 24, '\x5403085c1bea3698c4b04465c9c94ec56f9d7a4b722d1da55da6b1c22aa7ad30', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 136, '2026-12-28T23:10:21.762258Z', '7a71c43acd0772ba', 'legal_read', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x019f6b1e7e802f230e2d8220023f8468283976eec40b8b68df9ad1beccda62e4d5afb58fcd2101b12afc1c81d3ff386944f41a3d3dde78d14e17a75d4e6073e678', 'fe7a16be11750092a6414748117668c7', 200, 1, false, '\xb2b8e96fbdf59cbd', 25, '\xf6df4b014a850df1ffc312924c082fcdd959f81ef98268fdecace507519c65f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 138, '2026-12-28T23:10:21.770313Z', '7a71c43acd0772ba', 'legal_versions', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01cd3886ccc6d19890f6201ef35b8c07b16197100b20f4a49e756fabcc76566bd7c889834075f5d2066b93c1fddcf4f1d048acb628ab01ccbf60a9f310774825cf', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 26, '\xe43f59f75b34fa9b1e34bfaef325de1e399078ffe15d04de0cb3463028a79341', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 140, '2026-12-28T23:10:21.776415Z', '7a71c43acd0772ba', 'legal_read', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01db9d6bb833a4f1a51c364d233ed2dc535329774071c45e395705d8551ab227f9d732296ff3f23d4618d3a29e585a1ec7053f2ed38213f6f79bb28896b64252bf', '28419f47602f5c69dfb28902cc62d830', 200, 1, false, '\xb2b8e96fbdf59cbd', 27, '\x94dc158ea6367d8dfeca2efc69de3625b33a80244f3becd3bcf524df005fb898', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 142, '2026-12-28T23:10:21.784315Z', '7a71c43acd0772ba', 'legal_read', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01c8b3b360ffb2d75ca9965e410deabd5b9fba7a70cd1c8df3d135e9aa9ab06d39b0d65121b3f93eab22861e4b8212729688de86fef0e9164a109ce0ae6f9be659', '4fe703d3f2a37974a5812e75f34066f4', 200, 1, false, '\xb2b8e96fbdf59cbd', 28, '\x0e809a271e3c31d51b5e1d5e8685e1d80407c132a63a65f84fb55134d73cebf1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 144, '2026-12-28T23:10:21.793085Z', '7a71c43acd0772ba', 'legal_versions', '\x3c87f2fc56e65bf0388ff22f60922a2e25137eeb7c0e2ca3995782f90706d0f9', '\x0162d3d77fe46ca2e1d5bbd29e2c42131d6c6a1542d52562b124da72d81b580d31b7d8185ba849a8c86b0fe30aa47d5691fc7f196df37bd93e4d8680145776eeb8', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 29, '\xcf3333ee480f763f52ac0aaa0d4bca93d289dfa3585a2f5c4dbedeb29f5747c9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 146, '2026-12-28T23:10:21.800035Z', '7a71c43acd0772ba', 'legal_read', '\x3c87f2fc56e65bf0388ff22f60922a2e25137eeb7c0e2ca3995782f90706d0f9', '\x013912a687dd2326be857492ef196ed15b8a00e9d0b0d4069389bc602b7b3ab43736864cad9a8dc5f34454c5bc828f2a2b9b1f0c132e9afd4300917d4ad64cd513', '8fdf62ac845655a7c852fe1120adf4cb', 200, 1, false, '\xb2b8e96fbdf59cbd', 30, '\x1693a14af40d0e81bd1764d8295113f3eaa836c9fd4eee546787324fcd666e5d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 148, '2026-12-28T23:10:21.808553Z', '7a71c43acd0772ba', 'legal_versions', '\x21714d02be0a5e47b9182d33c11df86f5bc677bab222f46ee119261170eba4ca', '\x01b452ff3f16221669435951b3367168cd2854487f6b954baa5911c74e9325281ede553c8672b9c688f8e94ae57b8de54a7aaaff507cbdd7aa9777a5de41040570', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 31, '\xa0190c2ce28d0cd2066905dec6f6b96bb71bdd3fbffb8bf36c490422bec9a8aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 150, '2026-12-28T23:10:21.81497Z', '7a71c43acd0772ba', 'legal_read', '\x21714d02be0a5e47b9182d33c11df86f5bc677bab222f46ee119261170eba4ca', '\x011e041790f68ec181c26e289e01ecf4113c12aeaf8c7ee2637b07fa83165354ad7024aeabc99f921b38077ba545ac57e4aece3e7867c5d93e583df0eb3bd9c93c', '558959ab8016ef474f615f18795d497f', 200, 1, false, '\xb2b8e96fbdf59cbd', 32, '\x6c4cfc7a53af9e837e3ef3c7efc879b9e927134436ae608ca0bdbb123286b5d1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 152, '2026-12-28T23:10:21.823288Z', '7a71c43acd0772ba', 'legal_versions', '\x1377701c5f16a7dfa3ca04cfe4636034dd1dd971a42aabe3ad0ae86a151e7a1f', '\x0177bdb07ecbb7a072d92dced47e3e16bbfe025c23bd50054730554945ce97b2c26866b793d30853b550c08f80622dfcb1ffe4332403633c7ad567aa7e156d817b', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 33, '\x55f0c9834cdb38b54ea7f65e6233c36772fc6fd7340d9cee7baec05d9f312214', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 154, '2026-12-28T23:10:21.830936Z', '7a71c43acd0772ba', 'legal_read', '\x1377701c5f16a7dfa3ca04cfe4636034dd1dd971a42aabe3ad0ae86a151e7a1f', '\x0182dec4c956e8d107a8f58a0402a6a806de916d5be9649666a19c9fa80b7a481ef38a8f16df6c45b13d049e505b6d1c2a4f417d0267f8b5172ebd25c20ae5e88a', '157afd1fdc30ba09f05c27c77c8b580a', 200, 1, false, '\xb2b8e96fbdf59cbd', 34, '\xaa3da9dcd92502c2e057c74b703989d43bd4de15605f1bc2e622e96b3e6cb73f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 156, '2026-12-28T23:10:21.839307Z', '7a71c43acd0772ba', 'legal_versions', '\x637c9626d96e811deedcbd191f0419ae5b91e3916a5bf3d31c2f81c90760d964', '\x01b07467631d3c8b8bbbf4b9a3a673842b7c893020acd148895147dcc7dabb23345874affe150e2c7236c309dc6831b7f842e6601fafbc5a8815e15def78ef00e5', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 35, '\x85fa5d4ef4e120fd75b3ba6b5367319afc111aadf09b21d81a714d7f231579aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 158, '2026-12-28T23:10:21.845585Z', '7a71c43acd0772ba', 'legal_read', '\x637c9626d96e811deedcbd191f0419ae5b91e3916a5bf3d31c2f81c90760d964', '\x01f660d70fddec627fe8506acb3f9bd3f241cc32a235749180da1d62c076ae0fa91d0a296f3ea22597304390497fd7b5027a176e111b7620b941f6ede5a257a65c', '13bee513d36871661f5ff27c7ec86941', 200, 1, false, '\xb2b8e96fbdf59cbd', 36, '\xa3e5645612c16e9955a42fddad184718ae0ebbbd70a4ebe6f9212109552fcc10', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 160, '2026-12-28T23:10:21.853659Z', '7a71c43acd0772ba', 'legal_versions', '\x7f4fe04c2bfa76f87a2d102e791f579fb9e99e8309762f56058c406bb141f4b1', '\x0171d88eeed0a04e565e0e380188a3d9bca6c398c78382a20f80919cebf6d86cb5e515c8c1eb6fa9b014d3a2604622ae400935fec3c49e3a65ffd27f0f325f973f', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 37, '\x3ced0539575ae9625c44e223e49dec37e7d18f5d7506a9f653b62628ecce2314', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 162, '2026-12-28T23:10:21.859903Z', '7a71c43acd0772ba', 'legal_read', '\x7f4fe04c2bfa76f87a2d102e791f579fb9e99e8309762f56058c406bb141f4b1', '\x01529916af5c3b15551ed181f2a4cf1fb12a7f0bf710690c8e3ea013a33b0fc3db15cba2e16870e148959aa1085d5e3b3b7b844a9224aa980ebc5dbe50fad96883', '3c2e32c1638bc87e720fe936f9bf3a56', 200, 1, false, '\xb2b8e96fbdf59cbd', 38, '\x797d1ce86964e90fb912e25b31b6275db26b94dfa651c5bc8219baea34c471dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 164, '2026-12-28T23:10:21.868173Z', '7a71c43acd0772ba', 'legal_versions', '\x205071e81f4f8141609342093ee8bec174aec21a931a0191c751a90b4b3a6275', '\x0185a660018a0ee5189564ea297cf8c151099e7c1d581435cf1b82595875524b6bc5b683d2d7e69b6531931c1dde044f14bcd4422797b90ae8cead162741223d3f', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 39, '\x890ce30ad73964f607912033788b1368475dcfb54ac3e6da64ce7b07d31d1331', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 166, '2026-12-28T23:10:21.875381Z', '7a71c43acd0772ba', 'legal_read', '\x205071e81f4f8141609342093ee8bec174aec21a931a0191c751a90b4b3a6275', '\x01fb480ef0a11ae7a032dd3dee8cf0620f0657e528782db494d418ea4758902ef96f3fe3d5608b40eb263dca71f68bcf1cb69d431e3ca0ad4bc762406ad881ad90', '47c13b8092432f9eba7fc0f11496a4bd', 200, 1, false, '\xb2b8e96fbdf59cbd', 40, '\x4a7b72f8d434155c30c2542ee6ff8878713b0f0a5309a67cc71af0b988ebc076', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 168, '2026-12-28T23:10:23.444223Z', 'd23852481df90840', 'create', '\x6b2cc83d5396372f8660261ffff66be14a3c240f3ce2ee8c1b96c311483f55cc', '\x016091b384daa24d2356707adaa5bccb32b5eb6ab2e8289b25bc5d13ce1754540f2ccb4731c3c97eab8ade41cbf4df2aa01017cb023386f3540c82c33e32f8fd39', '358df6d39df467610618ae9d80824b1b', 201, 1, false, '\xfaa36fb94af95400', 42, '\x29108b785087ac7525c5c2b55d461a0eb194960e5351da50e5dc0c5a4a4a04c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 170, '2026-12-28T23:10:23.461092Z', 'd23852481df90840', 'create', '\x9b0df2af7a748f461f3c1c601411b9578764ceee558981208e57ff6943f9b234', '\x01dc19b02284eb4224cb585fd2b8dcc3016146a7d6e849f9db4c4984e6103ee5e6d46d804cc5295ae12a01756f9a7e12aa88717ede4de7b2553050041df9337a4a', '30da53235d8e1d84bc139ad448d182dd', 201, 1, false, '\xfaa36fb94af95400', 43, '\x46acdd997d31c646f969e2df15850743ee077c8dcc813573a057531383f613ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 172, '2026-12-28T23:10:23.476649Z', '7a71c43acd0772ba', 'create', '\xe1c4a41ab049fd65aa44343038709c3c69e2c40bb351008cf9626a4bc791a345', '\x01a2d659aeff78ad9cd654230921e29c20936325f8b395a3cd7b8164985ceb49878da3344363dd3ab862a6cfa1dc5e7931e4bdec507774ea21254eb84c3da8d507', '73330964fae0172655137f81c252f630', 201, 1, false, '\xb2b8e96fbdf59cbd', 41, '\xc6ce74ebb4e882eae7a4c176d26d06e684188aae6dd173cccf040906212d9c82', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 174, '2026-12-28T23:10:23.490417Z', '7a71c43acd0772ba', 'create', '\xc48268c3027501b047f527261918db3c45df841292f3f0ae8a5072c2d9781386', '\x01463205004c1982c2fd63b6dbb26dc90f9f1d2ae118c778085ac5986491cacff992e1439b72586403ee78190768bb76a5c378e65f5da78bc18d16b2631cc7b6cb', 'c012b17bb63ffcffc176a69f78b51aec', 201, 1, false, '\xb2b8e96fbdf59cbd', 42, '\xd540d7931f6a32ccd2fc295f0829ed3861cbb8136ec4129a97112ea57236a3d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 176, '2026-12-28T23:10:23.498731Z', 'd23852481df90840', 'legal_versions', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x0142bcf4f7e0c7ffdc74ff40595a7af7d9adea5c31fddf2d22b769a0ee7f052362ad6b7c715fcf55d4dadbe14d08250ff6191566e06bdd01f5963e24c4275fb426', NULL, 200, 1, false, '\xfaa36fb94af95400', 44, '\x551613835a09996b7af9e32f7503d12c9ae57c85162b9e38039ba808a2700288', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 178, '2026-12-28T23:10:23.50692Z', 'd23852481df90840', 'legal_read', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x017501ba0a69a52ee9f191c4a3a64798d33c41f0a89c83ece4a2398cabca4e85deb324c5e7db5aadf8db46660996bf9c2cb2a2a1cc157d587f2a38ce3097a07ba1', 'f6925dc5c959bdbb3067c45191b99b5a', 200, 1, false, '\xfaa36fb94af95400', 45, '\x5dfcf00bc3195ad5d3522a8a56814eccb9d6c0943e38db4abd454eddb3c36f15', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 180, '2026-12-28T23:10:23.517749Z', 'd23852481df90840', 'legal_read', '\x1e05df6500ab19a3a15c9889fc83de60ac9f80bfa782f8730d495c017cc072b1', '\x01a70ecaa628d02f62964ebbd9b63f5009ec3adce689fcbd8393499e1d2c711ef9c2ad2ba41362966eac1a52613f5ec71df816672455344d196cb6d5a9cd1f6440', '867c0274ae9f509f6df93edfc4083f0e', 200, 1, false, '\xfaa36fb94af95400', 46, '\x7d156ef4bf9b3f5bd48a54b0a40a245f0544be8e5bf5f64ff34a4cd711c7b042', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 182, '2026-12-28T23:10:23.527541Z', 'd23852481df90840', 'legal_versions', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x01bb89421284bfdc3db9616e7aee0848681239fe189d8b4b9f72eb367f3c6df0f02dd1cdbb2ece0d4ac0e845eccfa02a55f9b82f5627c61cbc073032d337121ef4', NULL, 200, 1, false, '\xfaa36fb94af95400', 47, '\x6d97696ede46da6b6167a07eff8cbf51949f84b6b751e9448a253aa3fbfe2dbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 184, '2026-12-28T23:10:23.535039Z', 'd23852481df90840', 'legal_read', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x016f00ccdad86bf3bf85e4288047dc173ec4be97d2d88033dc51b4fb98817a795dbad0a6947e5f0408667c8d83deeb99f169f753a3ac578645632ccbfd492755f3', 'a116dc5ac71437ffa41afa0be46c0aae', 200, 1, false, '\xfaa36fb94af95400', 48, '\x0f538c5b4fea089822b3257a7a8ef919c5603feeae78ff7e0527262355538fee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 186, '2026-12-28T23:10:23.543879Z', 'd23852481df90840', 'legal_read', '\x7d27a45ec5f27710571433563339dd0d526dd2d6b970ddfa4cf3d3caf72e9462', '\x019a80b1f308c6edfbe898d4ca4c9544418645780326da25516920ef4498408ff5af4d08a68d7588528b78796d96fa4cc6c7f9cdd857cade21cd382521e02c3e2b', '5caaf7741449cceec7c4e1c5521187e4', 200, 1, false, '\xfaa36fb94af95400', 49, '\xffb1c259932a063d467004f445da8f3112638ab247afd5eb9c45898d2e77cfa7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 188, '2026-12-28T23:10:23.552719Z', 'd23852481df90840', 'legal_versions', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x0117f96f3285fc48d9db647c4598297d83da623056a5c56f64221b247d2a875275fe76fcca69d6ab1dbe6904b4e30d9d1e9ae1ce5e674be1538f358ec074a669a8', NULL, 200, 1, false, '\xfaa36fb94af95400', 50, '\xd88b5b6dc68afaf1e563cad21388ad0100a7ff3d8ba37adac60101d0f83db390', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 190, '2026-12-28T23:10:23.559812Z', 'd23852481df90840', 'legal_read', '\x44bf21477fc4efcb422324758bf2731e9671173c7f899b8e391645dd2191ed83', '\x0164a364b2efcb3ab95062865f0cb1f2511f2f7ad8b976495c81d40746e4bd5be0092055bd945be73c03926b19e5cb3ab9add25b6b50eb105a182fd01ac9cf8f9d', 'f450410a340c681d52fe7bb7c0b71d01', 200, 1, false, '\xfaa36fb94af95400', 51, '\x0dbb47701cf3c31f067fac9ac480e8a91f7e2f717224181eafcf7e3bf945200b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 192, '2026-12-28T23:10:23.568775Z', 'd23852481df90840', 'legal_versions', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x01e10adfe227344fed6c66bb82d77fd3e4f3cc7ce674a6b236822841f94f36899b439fc07615bb19052c922401403096e4215567e35ca21e8629e55d7ed3681231', NULL, 200, 1, false, '\xfaa36fb94af95400', 52, '\xe5a524928578136efa15fba31c753eaed8b95fe91186502f0e5abf13be1ade1b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 194, '2026-12-28T23:10:23.57604Z', 'd23852481df90840', 'legal_read', '\xcb18a446aa38a78877f13caa315ee46c9b8c552c118d39d73ba53be2206d27fa', '\x017cd2ab8e6d7bd880a715ba29525e316db5c903743581a43bc7562341b8a71e4770b54dc9e96ff28ef8f55d2acdd32ebe579d060de0463304803c15d6dfc356bd', '10838b6251c7edce75b09ed3acbcc0ce', 200, 1, false, '\xfaa36fb94af95400', 53, '\x2a08ba6e3e2f43b3378d4cb2c22751db5cb40938a1db8999dc3fffc3a099546e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 196, '2026-12-28T23:10:23.58498Z', 'd23852481df90840', 'legal_versions', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x0181f225e099a27c7161472e52b44f5630f89e73562ae2f8ff8b453d332451b5342d82f2132437102bde53ce5b1c4719cc18b30638874c1427ae2949f5d07e61a8', NULL, 200, 1, false, '\xfaa36fb94af95400', 54, '\xcc30d720ac6a64d67233258ff8f2fe4de48565f52a1b4ead3c540af0b2a60711', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 198, '2026-12-28T23:10:23.59191Z', 'd23852481df90840', 'legal_read', '\x22e589c87794ab147093caeb19ffedd3fca1abffbf375c71811cc6e1d21623c7', '\x01c3d00beed57cd598908077a4d288bca396a87b3a75faaebf92cde6aefc7b0e8c80de341a8f73cf174357e847408a2ea8c4f9f906a667a8133f3562d344bc9f3b', '3b1325f6f6ff0087ed3cce94a5ed2b76', 200, 1, false, '\xfaa36fb94af95400', 55, '\x2c6f4a61b30a4ecfb00ab86da9d31acd54236a82f23fdb0bd68c1fb5d0da5142', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 200, '2026-12-28T23:10:23.600398Z', 'd23852481df90840', 'legal_versions', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x014deeeea66f2f864c03f504684e858db86ac925c14c42554d18159e7a0dd651ef384253e2ff409b2ad410ba979c8d1ccafe2d69852f16a973d2137bd3f9699428', NULL, 200, 1, false, '\xfaa36fb94af95400', 56, '\x0af237c9d9e2bb50d8f780d147626b6af701c93cd68146a2462bb6bdb3d3141f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 202, '2026-12-28T23:10:23.608783Z', 'd23852481df90840', 'legal_read', '\x4af1f16431b76a64084b40e9a7436bb8fdcfe6ba7f27e1f7dd5c637a419c542d', '\x01b78e77622dce4a2bdf2a07a5d8adc855843fe863a1ce27619128f5886a29dbd9d2804ff63954ed1b142b0fcd2f8e0730955201564ed04383a4305a12bd81eb31', '475eda5f84a9c0e312fda966523cd5b1', 200, 1, false, '\xfaa36fb94af95400', 57, '\x9fc2a78246d1df81f3ebaf4bf93067ece2c43ede7837562ee263f86dcbf30f01', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 204, '2026-12-28T23:10:23.617612Z', 'd23852481df90840', 'legal_versions', '\xc48dc33822efba5bfaf034adca53e6bf455224939679a7d1dda3784570d409df', '\x01217ead54ddd1fc59149cea666793746c2a4bc103ccfe67183c213e7c7fb79e241ed7a33d7d2e6790eb5ee25896a03cb5657298d1be3fbf22b68c60c485097b11', NULL, 200, 1, false, '\xfaa36fb94af95400', 58, '\x45b41407f56b59d90de2fe4c5c9d8fd9f19de59fa35287ffce45f0cffdb4a7ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 206, '2026-12-28T23:10:23.624567Z', 'd23852481df90840', 'legal_read', '\xc48dc33822efba5bfaf034adca53e6bf455224939679a7d1dda3784570d409df', '\x01943af625a3186355edfe71867c121e9e3078e0c8d78d87657cb4b7a7465f40f3667c59ff9d92e0cbd7871a752790d2e0071e3b5f35776ab4af609278f1ea2732', '4f7fa0e83cef76b6f8d5aba126de2b6a', 200, 1, false, '\xfaa36fb94af95400', 59, '\x142bc3739efc197903ddea4a79f6dd9cc79787d78e371c0ab4bf4084b3927b79', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 208, '2026-12-28T23:10:23.633299Z', 'd23852481df90840', 'legal_versions', '\x8e6cb4adfdbcdb5fb4e9e3ce24cb8703413294f6f3008c2b3be6f73218a30f9f', '\x01c07434d61da23858cc4587d771f086b807190410d5caebc072df0634c3f777a4bfefb5eb170e2659b042812e1d0b78b8a8551701b87c2485ff0f4944ec1da8d8', NULL, 200, 1, false, '\xfaa36fb94af95400', 60, '\x3635fb4345d434db5dd7dae60fea1b35f060933074cd6c9198e7e52032c2e7db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 210, '2026-12-28T23:10:23.640696Z', 'd23852481df90840', 'legal_read', '\x8e6cb4adfdbcdb5fb4e9e3ce24cb8703413294f6f3008c2b3be6f73218a30f9f', '\x01a04ea01c5090d788242a881b43aa557c78d54eb3ee12ddd4c6d57eb9c33c47d86de99ad3a6d13adb2f2b7c1250a6ddc6e1cb9608583119f3fad11aabb1c43cab', 'b8608d0b6db74090511e48962abb10ef', 200, 1, false, '\xfaa36fb94af95400', 61, '\xbbcd4f9a89331586fadfc64c9d6b4b77afa69092044bf111d261db213041532b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 212, '2026-12-28T23:10:23.649732Z', 'd23852481df90840', 'legal_versions', '\x8885f8b30a8984df4f1e6b1a98047e7fd1270faa748d19d6e57d58f77556af3d', '\x01761482631b5769df88b90082236c75aff44ad0f368c38df6cd327e5d2e97cbe61fa51500bbe004f1bd81128c6f154de9ef472c17938b212982bbfce08566c1a4', NULL, 200, 1, false, '\xfaa36fb94af95400', 62, '\x9b210c79f071013b1183f37e8fe1f84a514bb1a09477d0844cca0b8901c2f835', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 214, '2026-12-28T23:10:23.657435Z', 'd23852481df90840', 'legal_read', '\x8885f8b30a8984df4f1e6b1a98047e7fd1270faa748d19d6e57d58f77556af3d', '\x01825b37cadfe15996c80ceb812644bbaa66a78f5540cfe1155f8382f517511cac32e419e211fb9f1a4f23c9bd0c40e13b3105762b64beee70bb93381b1e721c0b', 'dc8ac4565c701405f088465b9d0b4daf', 200, 1, false, '\xfaa36fb94af95400', 63, '\x556144dcdcc3a139274c7c39d95a074919e442721efb78727f94462f62e92cd3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 216, '2026-12-28T23:10:23.666077Z', 'd23852481df90840', 'legal_versions', '\xeca538cada982c492e4c8c5437e7d9842dc4996df86a96334634eb6a9538d650', '\x01540d41961faea3533a55a7c107fd0f480635b7be1a9adf7a3504f44f284b33e14563a9e69754d5af6cb457dd3cd8fb9fb8601364d3bfae47cfb138433ebca960', NULL, 200, 1, false, '\xfaa36fb94af95400', 64, '\xba94197f5e176c1c5343282bb7da79615dc0ce1452c4395ca1393554656bc681', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 218, '2026-12-28T23:10:23.672954Z', 'd23852481df90840', 'legal_read', '\xeca538cada982c492e4c8c5437e7d9842dc4996df86a96334634eb6a9538d650', '\x017131fbb231e5bb072624d10893824a37449ede90dd0c905d9ae29492bb79db61f222de0f7067c3b22d7c3726d31124d3791e5bc269d57edb969d7ade915ff468', '6fd927f4a2bdf7502eb47e51a5f52aca', 200, 1, false, '\xfaa36fb94af95400', 65, '\x390ad995f91d5f49e6b8216bf23e28d88a395df736048c03aaa9b0dfcbdd9bb1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 220, '2026-12-28T23:10:23.682378Z', 'd23852481df90840', 'legal_versions', '\x6b2cc83d5396372f8660261ffff66be14a3c240f3ce2ee8c1b96c311483f55cc', '\x01b9390fc6df575e168f9ed739814387ac0150d052210849796d01483eda955af16ff883ac9fd06d1d487bd0d14047e62e156f17d88d801f660360320c8af0ea4b', NULL, 200, 1, false, '\xfaa36fb94af95400', 66, '\x89384298badb0e5ac02730ac8a701d04a61ed4316a1a74a5aab699f7dc6a64c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 222, '2026-12-28T23:10:23.69162Z', 'd23852481df90840', 'legal_read', '\x6b2cc83d5396372f8660261ffff66be14a3c240f3ce2ee8c1b96c311483f55cc', '\x019c5d3bfd082261138283fef01862b545c11b75b8494513bd7e6dd8272ce317638adfabce50360ec1598746e63b1b33265b651980a100042a9f58e6e462f103f5', '358df6d39df467610618ae9d80824b1b', 200, 1, false, '\xfaa36fb94af95400', 67, '\x12802f8db6db28219bd050ef470d4290ea1f856e753025348d28ef9d3eda6312', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 224, '2026-12-28T23:10:23.70297Z', 'd23852481df90840', 'legal_versions', '\x9b0df2af7a748f461f3c1c601411b9578764ceee558981208e57ff6943f9b234', '\x01e39b2ab730226c5d5d0005f321a222b547a6408b62680a721c8dde365fdcaf359d1fd2aa389b88c733af93e099945b913b7c72291f2df8c8e4fa59ffade4da8f', NULL, 200, 1, false, '\xfaa36fb94af95400', 68, '\xa3a9f8e90f6b41fda81d9980dce2f4288462e7d19312ab7c183fd2e11944029f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 226, '2026-12-28T23:10:23.71054Z', 'd23852481df90840', 'legal_read', '\x9b0df2af7a748f461f3c1c601411b9578764ceee558981208e57ff6943f9b234', '\x01ba5b8627140a168c5f3ceb5545a98de45f8016daa6f8d9229cd660b2be62a4b223c16b1e6bd61fd909a11e73bc0cca66677f6ba9dc6845745086356eca13b254', '30da53235d8e1d84bc139ad448d182dd', 200, 1, false, '\xfaa36fb94af95400', 69, '\x1ea903fb7b8594907658f6c2380e5f3a49fc7b822c6d91c97031544c323b7066', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 228, '2026-12-28T23:10:23.720174Z', '7a71c43acd0772ba', 'legal_versions', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x014493980204958394862495b0053db1e90198ed9ada8f78ed5530c58a959182aecd494eeb91402244635e3984f514c08ade3a386082be9a2a3cd5812a3661c52d', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 43, '\xbcb159917d0e67777dd94717f1a0550d98aafb75676b96d0a95d4fcc4611d8ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 230, '2026-12-28T23:10:23.727348Z', '7a71c43acd0772ba', 'legal_read', '\x24bed2c7ccead856a278f07526f203b800cdbea6b62d41858518b16ab58a2b36', '\x0192e9bfb7363597586fa075485198a911e82aa3bbdec83c15a86aa8695ec777290920db2fb3b08d0758587cc6f949cb19a896b5156e5cf55b140196ee4e761e1f', 'ce579156ad3d6a406d3b13f52f5d49bf', 200, 1, false, '\xb2b8e96fbdf59cbd', 44, '\xc64be66d573563c66c44d77ef66e1584e0b59af3b3e18cbcf64410cdb50d0f6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 232, '2026-12-28T23:10:23.737759Z', '7a71c43acd0772ba', 'legal_versions', '\x4c1502f752a54dda89198ef310e3f36b0b898e4311dc2d513dcef8c7eb4e4372', '\x01c2f334bb7bbbfdd32d44f40d392007a3afdd5a883006043fb706038b8afe2b2a4d7500cd05ef5de846b1857e208ff462044e00535545817172db6d14b6d33664', NULL, 410, 1, false, '\xb2b8e96fbdf59cbd', 45, '\x454d28d673a14a14d48e33397d06435cc7ce0ab2b0c94e54d5b18207c6741fd4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 234, '2026-12-28T23:10:23.744515Z', '7a71c43acd0772ba', 'legal_versions', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x01b69151e845c1d61ef3e2bbd2ffe2f2edd0aaf92085249adfa4101d0ed2bfd64138332bec1c1620b2752fec1e2c1b2c6f5c97c327ddebcfb5284ba92144597935', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 46, '\xef11025c513567bb3b63fc3eccc63191847987940990e02448136b2c7362e778', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 236, '2026-12-28T23:10:23.751301Z', '7a71c43acd0772ba', 'legal_read', '\x001ddbab0960587e6c7833160ca4edff6911afa928261bfd406fe5e446476370', '\x0123cf14b054467132a39b22c2e771bea72812da0ef07dc8e59197318d21ae33e75e42c83ac452289a8c94d3cf000d801a787f279cddbb226ef3802063ab2a4ebb', 'fe7a16be11750092a6414748117668c7', 200, 1, false, '\xb2b8e96fbdf59cbd', 47, '\xfa8c2ca6b02e4dba116402ef081ccdf91f3ef8a03e89861e467ff27ab712b69f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 238, '2026-12-28T23:10:23.760954Z', '7a71c43acd0772ba', 'legal_versions', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01c2682ad1b9dd62da207b09c8ac7a63bb3a821fc28bbff6dd75fa783601f6dabe3be6e6bac248e734f9c68e9c7f50aac768533bee8e755ea08fc6a2c519309622', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 48, '\xe3b75ade762cd9364979bf6d9a1588e1b80ee352870503b94b9880b5b37a6d9a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 240, '2026-12-28T23:10:23.768142Z', '7a71c43acd0772ba', 'legal_read', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x0112237d6510228578e3d85dcc7786746c55ec8caf41e4fc15cde9ae308ec35f3affb5b2690cb731918b980f5293e5ab1c1e3cd3230138b7c9c83229e3cd97f72a', '28419f47602f5c69dfb28902cc62d830', 200, 1, false, '\xb2b8e96fbdf59cbd', 49, '\x4d80283cbf7ea4c88f5017911e8ba9a4f6ae7f95d075ac3e9dd03e6be33a3850', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 242, '2026-12-28T23:10:23.776559Z', '7a71c43acd0772ba', 'legal_read', '\x9917a983a73c925b0489d42c91196188ff31ab1c4ed291ec4a16988b476c09ac', '\x01a722572e11a05c196299e158d602cfcc561b43131ae7a4c6da1d66faebed7dcc0fb552a295173c3e5c537ff8fda61c431b71021c218eaae04bf64d5c74678c89', '4fe703d3f2a37974a5812e75f34066f4', 200, 1, false, '\xb2b8e96fbdf59cbd', 50, '\xdbf66a3041c4fd09bff268cca7079b20352c38c94999e43d713758539cb7ceaf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 244, '2026-12-28T23:10:23.785216Z', '7a71c43acd0772ba', 'legal_versions', '\x3c87f2fc56e65bf0388ff22f60922a2e25137eeb7c0e2ca3995782f90706d0f9', '\x019f2d2e276dbf61b671d1cc0474db945287f58ea09470b8a60cac259edf6f9437cbc7f15c41011d61862f2e58730fec9a6aa1a3f16a607744a7c8ece813d1c751', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 51, '\x153bdad0a353c482834377c0b703f5676d7f920d198c795f131b13714c71e4bf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 246, '2026-12-28T23:10:23.792153Z', '7a71c43acd0772ba', 'legal_read', '\x3c87f2fc56e65bf0388ff22f60922a2e25137eeb7c0e2ca3995782f90706d0f9', '\x019c89d6e81e23ec5a9c0696c528270808ee6fb3f3ae4ea1c92c095753ec6d4bf03008419d110d0483a2c396a2c489057bb20f838138de80591cb8889735406f17', '8fdf62ac845655a7c852fe1120adf4cb', 200, 1, false, '\xb2b8e96fbdf59cbd', 52, '\xbeb517f489379d29437067c6c119167f05a474c6177af7daa603fec38d30dc68', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 248, '2026-12-28T23:10:23.802265Z', '7a71c43acd0772ba', 'legal_versions', '\x21714d02be0a5e47b9182d33c11df86f5bc677bab222f46ee119261170eba4ca', '\x0166062d5cd1a6c516203b9288289e40561240658447bd0fa998e444d7da02c4b53ee3ff02c88ca27fad8e2977ae2bab20d10360cf55083d6f3d1d9e7ec45a04a9', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 53, '\xe34398f17b1939b823015a9940c31b413a8498c2bf1b5593bedaa573a88e35c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 250, '2026-12-28T23:10:23.809729Z', '7a71c43acd0772ba', 'legal_read', '\x21714d02be0a5e47b9182d33c11df86f5bc677bab222f46ee119261170eba4ca', '\x01079a4c1d246c475c2e7e430b6e7ed740841d27dcb62a63df54860c58cba1c7d68f6419397fcc1c499c63b4dd75efc3c3fc98dcd19f71d1a4eb83ed406ec77f5f', '558959ab8016ef474f615f18795d497f', 200, 1, false, '\xb2b8e96fbdf59cbd', 54, '\xa6f9e6ca20d5b08272e1e631cb79f69079a464700ec94071bfb198d202edb7c9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 252, '2026-12-28T23:10:23.8195Z', '7a71c43acd0772ba', 'legal_versions', '\x1377701c5f16a7dfa3ca04cfe4636034dd1dd971a42aabe3ad0ae86a151e7a1f', '\x01abe8976d22262b1df57b965ebff49aead0756f6c2a1d1f3b69670fd2a4a8690c9e62d8a30c1e46091aad6ddeb5f2cb1d73ae9e757025d38adf69cda30bf3be53', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 55, '\xd95c3c04adb1e6c760b84eed73221fb722762ea946a467ed4f0f55051d675026', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 254, '2026-12-28T23:10:23.82676Z', '7a71c43acd0772ba', 'legal_read', '\x1377701c5f16a7dfa3ca04cfe4636034dd1dd971a42aabe3ad0ae86a151e7a1f', '\x01d97d9a29e3707c8c3bd669b8b02f6269c0babbf20bc7ba439010eb337a67d1969e38fc4709689b89c31692889b4d5a17bda5d73e826c711854aae7e3dfe5c78f', '157afd1fdc30ba09f05c27c77c8b580a', 200, 1, false, '\xb2b8e96fbdf59cbd', 56, '\xe7fefb1b717b6c34a280d1ccfa8b5b02ee76a7a60b2f3563916a2af7b39c5d80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 256, '2026-12-28T23:10:23.835888Z', '7a71c43acd0772ba', 'legal_versions', '\x637c9626d96e811deedcbd191f0419ae5b91e3916a5bf3d31c2f81c90760d964', '\x0181e2952b8c6ee69465e44bb9a491b37a44d470dc116134a19e3f4240902a318375544b810a8dedf55752101ee73c05afd1ef22fa4306f23d664633b6f337a5d8', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 57, '\xa48001163cc423beac2003a5dfae25c85e01fffe53312cbc2930c00a0364325d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 258, '2026-12-28T23:10:23.842924Z', '7a71c43acd0772ba', 'legal_read', '\x637c9626d96e811deedcbd191f0419ae5b91e3916a5bf3d31c2f81c90760d964', '\x0116e150a32f6baf358ca40d71359383c8958b7039229e4986c6c6925a5c0c68dc0b6848b23369bb17738c47fecc74885439eb8624c518e2a91c7410d45386d14a', '13bee513d36871661f5ff27c7ec86941', 200, 1, false, '\xb2b8e96fbdf59cbd', 58, '\x2f7c075aa5259ebb7b26e5b239a73400efb68ed1f79517e21d442efea6c3f484', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 260, '2026-12-28T23:10:23.851806Z', '7a71c43acd0772ba', 'legal_versions', '\x7f4fe04c2bfa76f87a2d102e791f579fb9e99e8309762f56058c406bb141f4b1', '\x0112d700a65005f07c3cdebb834656f0373dbb37dc860c07db80589faa21a1e6261b2b8696246ddba9a33ecb3d69f0f67e571a160ec2c7a3a23209d95bbcc56cb5', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 59, '\x816e1db746cc9d8546fa83dd8536016e3da696f1e47e229101e47e29760536b2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 262, '2026-12-28T23:10:23.861751Z', '7a71c43acd0772ba', 'legal_read', '\x7f4fe04c2bfa76f87a2d102e791f579fb9e99e8309762f56058c406bb141f4b1', '\x01c45e5622875a0051f593973b300dc7721ec0c4a274dfb88d7e0c47baed75ee573553da7547b29df2bbf074163538369da78897846d5fd3ea9bfb17fa57dad663', '3c2e32c1638bc87e720fe936f9bf3a56', 200, 1, false, '\xb2b8e96fbdf59cbd', 60, '\x81ffbc453467b257bd02277cf921031cb25b194de77a5d005ae62dcb67aaad56', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 264, '2026-12-28T23:10:23.871092Z', '7a71c43acd0772ba', 'legal_versions', '\x205071e81f4f8141609342093ee8bec174aec21a931a0191c751a90b4b3a6275', '\x0188d9636db5b2fc28cb1a37ea951daae71c88bd4fbef2971fa39b7391290b3c1688788be99f2790b4dd2a6c96d43221133a798622f4a13534cef1a72ac2dff8a1', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 61, '\x9f378bdce31768bae136e555089de3ca9579311dda47d8586226b5b19a4844f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 266, '2026-12-28T23:10:23.87845Z', '7a71c43acd0772ba', 'legal_read', '\x205071e81f4f8141609342093ee8bec174aec21a931a0191c751a90b4b3a6275', '\x01bae3c640c99d3795c27e196bdde539430f990fd480f4b93b30ae8bc9066e23eec4e4f10b253847cd8609c5e3e563856085f23ff039da8dfb71daff017c5ad3f8', '47c13b8092432f9eba7fc0f11496a4bd', 200, 1, false, '\xb2b8e96fbdf59cbd', 62, '\xb254500b6484bc4afd9249d027bf01fc160062daabdf5d76c5da8109f5909f1e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 268, '2026-12-28T23:10:23.887471Z', '7a71c43acd0772ba', 'legal_versions', '\xe1c4a41ab049fd65aa44343038709c3c69e2c40bb351008cf9626a4bc791a345', '\x018d1043250d4bba7627898c53299dfae1c080fd34a3dfb702cc3f9c11d5172eae097326c74e7ffc430bdf227cd39f8b4b640fbdaee006a16640fd4487b8c0ab43', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 63, '\xad0bcada0daafa245f48176e274a451623ad45a668d10455d31cc629436b2690', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 270, '2026-12-28T23:10:23.894577Z', '7a71c43acd0772ba', 'legal_read', '\xe1c4a41ab049fd65aa44343038709c3c69e2c40bb351008cf9626a4bc791a345', '\x0179b292ba01ffa956ae06dc1115cdb8ebeee1d6bb20d3f75a0ad90d2ef6d084f07a6b8bfe22de367a8bae28aceebea3f38a1e432534454cd0f799a29fd161be2d', '73330964fae0172655137f81c252f630', 200, 1, false, '\xb2b8e96fbdf59cbd', 64, '\xa2a9f1db288abdb38c7d05b0c6641de0de30209fec9b328d91cb3d47bb21a8af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 272, '2026-12-28T23:10:23.906153Z', '7a71c43acd0772ba', 'legal_versions', '\xc48268c3027501b047f527261918db3c45df841292f3f0ae8a5072c2d9781386', '\x01ecba9db60aa0a26ef930c662df52af41059c1a37f17e9a5c59a2ff7d5836a062efd99201acbb464e4222f4b3b98380ae14efebead2d1a0746a252c654acb9b30', NULL, 200, 1, false, '\xb2b8e96fbdf59cbd', 65, '\x92665c3397f307b7a6461052310ea27adf61f54814ae5205b128fe2659a1d403', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 274, '2026-12-28T23:10:23.914206Z', '7a71c43acd0772ba', 'legal_read', '\xc48268c3027501b047f527261918db3c45df841292f3f0ae8a5072c2d9781386', '\x017f48b9d1ea5b767ab386229fbfdd9a0f521427c7e9eb9bbeb3acebe51364b1da439832a7add53902a724fbfdea970a77d6f01766d5cea24ea2db2e3cd5044f51', 'c012b17bb63ffcffc176a69f78b51aec', 200, 1, false, '\xb2b8e96fbdf59cbd', 66, '\x92444fb6e538dd23e9db81bcd41abba12360588d72e4a6a84fd47e1008b7c7f2', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xfaa36fb94af95400', 1, '\x016ae24ac7971a017c91c9c75d46c068769a34098e9ea180349f2d88242a46f1585ff7063294796d723a8a818169a0541ae25f90915e9d85db0d99b729');
INSERT INTO vcon.audit_key VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xb2b8e96fbdf59cbd', 1, '\x014ff4295548e625d436277f55b711339ed41cdb38f924c725a93f67a90d4b5bbde5834356c5ed21adac94a7f9a9707972f0d0355b5d3c96ffc479f173');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xf38219839adf2deb', 128);
INSERT INTO vcon.key_use VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xf2f3dd5b5390f71b', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', 2, 1798499423067412000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', 4, 1798499423366300000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x9d57cdb261bb5300', 2, 1798499406859994000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x155eea8d5e9687341d6a7af792229ae6', '\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x011258b0faaf325e59ccbed0547e609fea6306d504e7d9110ccb6984810e7ca786ff42', 1798499417174864188);
INSERT INTO vcon.membership VALUES ('\xb9f757cd5e2c661614091acbf9dbbec0', '\xd6444504db026bc9cd60fcd1dea27067', '\x014dbc7badc1b7c6e59abfd00a28811c35ba32ea33101e041323aa2b89300eb1335c30aa', 1798499418135216161);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x0841daf67e2650f24928fb76f35ed3ae', '2026-12-28', 12, 12, 7401, 1798499423050446672, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x172a90e17cc57489a4cf0e03862bb6da', '2026-12-28', 10, 10, 6237, 1798499423243211651, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x36ce54aa8d59eeb1', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-28 23:10:05.514766+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-28 23:10:05.563911+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-28 23:10:05.57196+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-28 23:10:05.572715+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-28 23:10:05.575302+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-28 23:10:05.579432+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-28 23:10:05.580144+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-28 23:10:05.593342+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-28 23:10:05.600151+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-28 23:10:05.600848+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-28 23:10:05.602203+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-28 23:10:05.608287+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-28 23:10:05.614677+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-28 23:10:05.619106+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-28 23:10:05.622699+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-28 23:10:05.62997+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-28 23:10:05.631794+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-28 23:10:05.637264+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-28 23:10:05.664504+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-28 23:10:05.665508+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-28 23:10:05.666869+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-28 23:10:05.670896+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-28 23:10:05.671804+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'e0ba58198b7d90568937f2b4c7faa0a9');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xad615043a6e096a08d0e0f4a5d3974484dfe0be0bffd514e9fe079fd547f545f', '\x012c7074c59de1af1d0e541c24ca6470d02db2d27a37519e2212aface06902f12f4c884d3c', NULL, NULL, 1798499406876490000, '\xf38219839adf2deb', '\x01105086651d29c44b6fbb4921ba5a2e57b0a5c738da59c66e68ddb59b2715c7bafe9b14a91ade7c804aeec858a0a57aca24fce45d9d835748afe31bf9', NULL, 1798499406876490000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x7e61ecfbe474def2e4011f6db9a12da540dd0f7117651b76161f8c5cce740d36', '\x013eb652dfe03dfe7488c5ce5744b600fde854a18609c63f5921a07716ec1c51b1578b1711', '\x01e91b7f54329bb20acbc7b8128d91a5df6d8dabfce153cd79047589d3c7b1', NULL, 1798499410143297000, '\xf2f3dd5b5390f71b', '\x016115ac79ba9989fe50036b5e698fbf69dea8ad674749f447bf3118c647a64a55a3d1178a71e06cbadf90ddd3085d51f53724e87293caf8b8e0602d45', NULL, 1798499410143297000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x7cdd9719e0b7c99c');
INSERT INTO vcon.tenant_catalog VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x6b69c98f67080def');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', false);
INSERT INTO vcon.tenant_lock VALUES ('\xd6444504db026bc9cd60fcd1dea27067', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x31b9cce49d3d24b780096b635749e05cc2bc54655391fe05beccb80dc47288b8', '\x0173ab1be42c2b92de8904eaf049d57009c51349493e4c22e542166e9a958651a338ebf7a7ed06999a68da59a1', 1798499420022505000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x155eea8d5e9687341d6a7af792229ae6', '\x01bbd003a50df064a490849e105c7fa35dce09c0daec0f48d2dd8ff2e51cbff7eb4039c1974bd22361ab9c', NULL, NULL, 1798499415228610142, NULL);
INSERT INTO vcon.user_account VALUES ('\xb9f757cd5e2c661614091acbf9dbbec0', '\x01ad28e3ee398f043bc7c81e43145fadaf93ea5efddc69cf8fc0b257a8c80f610e46954069c827e93676f33c', '\x613c9a3d465fc35667f285fb72fdeb922fccdd599d60fd7b744a2df56411433e', '\x01bf83836e9d38d3aed14cca5a0401e64f72d8f44fcc1f849b6bef7539b4a22af2563cf7c6998c23736497739840c6b4339c54da1cb07bcbcb4b0022599087ca', 1798499416232911238, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x79d2107d2375087b6abf2665fe84fd4a3105749f80fbf84692cb6902d3c8242f', '\x012ecdd472c997bf6d6eb7d11f44deb9ebc0ca64a51c88d86fc243776d946f79a9e1bc88fea718a34ca9a53127', '\x4f7fa0e83cef76b6f8d5aba126de2b6a', NULL, 0, 1798499419694366000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xcf77ac143e8086db911f64b7abc86292bfc62763419c7c15519286f21e730fc2', '\x010de835c76fa95686364af8bbe372149360a5856a6feb4bff5f386299e41c86e4b323255bdea70718e04b7019', '\xb8608d0b6db74090511e48962abb10ef', NULL, 0, 1798499419710002000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xd287344faee06e4acd340c8fd487ce2bfcfdb1c688095e931936e461b7e4d3c9', '\x010d0b1f03d904f0232ee52f913fad7aa37af13e4979d375e510851dd486c6a72416db3154f05b6e3eb35eaa7c', '\xdc8ac4565c701405f088465b9d0b4daf', NULL, 0, 1798499419723894000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x49cd612e4470fb9c8f4015c180c902a64c6e3a8ede17807a97927bd565888258', '\x012b29e94f903d450423e0e16ecb1d610afb216542b5c3049f4abb87e8eda572507c642683d4443cc5ee34d7c6', '\x6fd927f4a2bdf7502eb47e51a5f52aca', NULL, 0, 1798499419741056000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xe2d5d34db2ea3614d329723121f1792fd85e6f1bb7e44787444f22ab7c7a70db', '\x013b90412026c58a4a9e227f9bcd4ce7642b992d454c0a8d881141ac5c4f0633eb68f8f0d75c1a9631b33bc384', '\x867c0274ae9f509f6df93edfc4083f0e', NULL, 0, 1798499419593533000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x86db886f0a8c3a869bcccb8f24adb9ec7407d66dcd59daad735e4f9dc0381599', '\x013b412632740f9c30cdcdb86e047fe5e81efe2bf99ac0fcbd7b59a25c582d5ee995d2408b77f07868de45eef3', '\x5caaf7741449cceec7c4e1c5521187e4', NULL, 0, 1798499419611345000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x71ebe732c62a8b24acd8c64b3dc6233bbac9ce706ad2d63f112c2863e515e28e', '\x010807366ed6e64e21f4f6cec5cca54989536980d7d6522a7c68b1faf8bf24974bca4ea02a46041b2e155ac325', NULL, 1798499419798299118, 0, 1798499419630936000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x0500fd98355a0e1bcba78c4f41e85cd0a467ca198c6f3bfbc70113210a2b53ab', '\x01f74b3ee49cd13361cef95622cfefab365c0638d0666979febc0603747549aa88935ed292164e48e685d6421d', NULL, 1798499419810336537, 0, 1798499419651486000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x7f4d1cd0f1bbae7c074011832811d272ee7c8d54b28d911628d8e9bd939c7239', '\x01cd230919f2f1f2dd4a74d2a27c93f1598859edbfeeed199a9bc476198357b71dd7c83f426dc1792ff96f7f7b', '\x358df6d39df467610618ae9d80824b1b', NULL, 0, 1798499423444223000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xf1564d17a89699ae838d10ea6f2fe689f1d57cee9a9935c294e96f010bb3e9e6', '\x018d44e4f62d52a66bc7488079aeee954c338699da88706a013efb412a845c27d45732141fbe7828dfe0d1fb9d', NULL, 1798499419829860598, 1, 1798499419665600000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x7da760c6bfe7f92d2e1e535005f59b9b08b756fdab629af53466094674cbba7b', '\x0192e0472ac1a7e214b74c7120bb02a29a01c9e4a708fd4ce56d613107641a9eb271b9822e2cf9ec6c10432e92', '\x475eda5f84a9c0e312fda966523cd5b1', NULL, 1, 1798499419679981000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xbc79ab59a3632983cd8b63214c3ae8d8fe1896d31e59870139b792d2eef43dfa', '\x016f65a21da1904fc538b6778aefcc1953417f99bfafd0dc2d9f52b61badaa22e752b92d2f8fa58e0b4a8d9e0c', NULL, 1798499420062571445, 1, 1798499419888062000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x9926948f853b2fa4adb1cee02a56b3be10c84a3caa7ca997576b82dc8c775f16', '\x01778ce8aa91fb1bd108deb8f8ddb0f70b890c2e252a7a2ccd0bc9faf8690c6d264ff7b90050622c5607f97dfa', '\x8fdf62ac845655a7c852fe1120adf4cb', NULL, 0, 1798499419919713000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x614501bab2e5b0deb8d277f96939e50dc9483553664bb77b3f626503558d4ba7', '\x0177d94190b89213b93c7ad052f5fb24c98ff9a34acad973e855a7583371efaf4f48fb079062545d1084b5c090', '\x558959ab8016ef474f615f18795d497f', NULL, 0, 1798499419934719000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x4418c571b3dbbb9a82d938e9feafa43ab34d6d202607bea9bae2bf6533f49e66', '\x01859c15e565926f1dccb03c55c4916c97d01887d9176288bd5876d9cce47ea87ecdef49e97d8854487f91b56a', '\x157afd1fdc30ba09f05c27c77c8b580a', NULL, 0, 1798499419949478000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xf53cdb2fb292b7c3314354e52e6e9303125c4638f9a973591e894fad196367c0', '\x013607a83f0af411367edf218d3a58af55e98ba19218242d909c0456ee4f04b67bb3bb6ef43a68e55af468a4da', '\x13bee513d36871661f5ff27c7ec86941', NULL, 0, 1798499419963855000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x82053bd55051047d658c0d17725fc484a807eb186b508d175d3be80f565345f6', '\x0192b197e2547ff15f7141579abb1a6f772a679341fe9e098f8f4a94e1231fddb3d97937bd7e249a1e6632186d', '\x3c2e32c1638bc87e720fe936f9bf3a56', NULL, 0, 1798499419978205000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xb1b9e072e628c2971d42f7732952fa720c39fe23309c7c898e4d6a5c61c9c285', '\x0190d438abb6068f9e255886830ebbcf8cb119e85ac8d601e6e61af0d72a7514d68170de236dbeceb0e1a15fae', '\x47c13b8092432f9eba7fc0f11496a4bd', NULL, 0, 1798499419992703000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x194a692b7d5acb2ec06cf78ccf5c25dc0948938ead4a655339406676af0037e5', '\x0178ff95dda8cdc7a31b31751b4ab4486cc78cec9d7c903ff296294b5a88e453e40771d0301500494b46004a90', '\xce579156ad3d6a406d3b13f52f5d49bf', NULL, 0, 1798499419857467000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x6216327dd8e9f928bfeb94dd1958eb95c1c96c58e0adbba7bda6ce49edf5c67d', '\x015e20370cfe3300d1fa24f99bf0f6d12a739d6e7ec9d751bcc23e89934e3e946a8091271f8c52e9e0ef6f99d2', '\x30da53235d8e1d84bc139ad448d182dd', NULL, 0, 1798499423461092000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x31308b39feb76b43a758779c4716fad04764835298e765403a3deed069c2c5ed', '\x01b9b89c1979beff98facf9de2efa8f5509adc3c7cf43c0da75e1c7b96cefb6756b8b4053487fe9d98ffe0c343', '\x4fe703d3f2a37974a5812e75f34066f4', NULL, 1, 1798499419904713000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x1f3e036283b026e53aa0e14521f5d2fe13ea8f43bf4e27f4b95c5b1ff602f5be', '\x016f776a73fda5435143ccfd09c83ef941cf6bb2d2a3eff7a14d8989940bebbe96d54d66e8c8d7d08ba4a67de4', '\x73330964fae0172655137f81c252f630', NULL, 0, 1798499423476649000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xcbc06b22bc5c8722c1064954c89bedef5ec935aa322757e4d0e63adacf7bc34b', '\x017f4d357cbd5017e975dc0846b7d2f256398cbcc27c0ad55e3b9905503d7637603adbb56882db68c089fc7f7f', '\xc012b17bb63ffcffc176a69f78b51aec', NULL, 0, 1798499423490417000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xfe7a16be11750092a6414748117668c7', '\xbc79ab59a3632983cd8b63214c3ae8d8fe1896d31e59870139b792d2eef43dfa', '\x0131fd5906027462b92bc436ec2a185dbb4dc0d41e8fd6b0399ca7b2ba1f9ed81471da4df2', '\x01c58cbd291a66562ba05b60baad66bf289c96a61697de3d3f1a810f85d5', '\x017ef40b3dba41aa76fddf2223fb40231838bfa09a2ae701b341d69ff6289a56188973b6e8', 1798499419888062000, 1798499420062571445, '\xf2f3dd5b5390f71b', '\x01bcf66608cb83154da35bf812f16daf9ebbd748c657b2716eb7a02d3849afd3d6a7a6e71928710537a9bd0c6165b54c34fb1dd85d80352482d2e6faad', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x28419f47602f5c69dfb28902cc62d830', '\x31308b39feb76b43a758779c4716fad04764835298e765403a3deed069c2c5ed', '\x0134168367def6e1dd4ffb4d0e79e85d5b6c841c2e57458263b60c06ad13d7e2d3bcdf1d28', '\x014f660778af242edce4ba49514358fee74b21a0b68c3d4feb96972b9a00', '\x0165417b4644d8b2ceee318903aa27d31eea6341e046bd135e455ed03d8fa3dca173f8d41b', 1798499419904713000, 1798499420093383000, '\xf2f3dd5b5390f71b', '\x0118be30313a4a6c1ada2462a1fa76a6b0a2dd32c1ffa06465e302ca8885f559586b35fb9abb566c437fec21a051bbcfc84a67862bb5c53440b1e8d6f1', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x8fdf62ac845655a7c852fe1120adf4cb', '\x9926948f853b2fa4adb1cee02a56b3be10c84a3caa7ca997576b82dc8c775f16', '\x011b72491c52d663c672928fbea6a7af7e90b156d0b8c0f9c33870c6524b06ea5c3aaf7cfd', '\x010b6af01184a73a002ed67c67e400f90263aacb04d2031ef528586d4b0a', '\x01cb053bfb3609222845caa44dcfd189f15190f58d6a30acb9fcdee918b627097f5dae433f', 1798499419919713000, NULL, '\xf2f3dd5b5390f71b', '\x0111d26ab8b5358ae689828603b0720170d45832248ed608fa58612fd0ef0d634752877cf83b88e1d9de8fbda542b30bd044b330d7cd0308b20b4b2ab2', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x558959ab8016ef474f615f18795d497f', '\x614501bab2e5b0deb8d277f96939e50dc9483553664bb77b3f626503558d4ba7', '\x017b223bb8f64ae13124cf72533d0c85d5effe3d9d456929d392ee08842878417c510b3751', '\x01a036e1fefdcecb4930d799dd2739ff992341c64a23a356cab87f611bdc', '\x01da6ec5b5cc1640b88e217f7f1ac5dc30e30a68ee2cad7821f71fe4c6c678f8d966956012', 1798499419934719000, NULL, '\xf2f3dd5b5390f71b', '\x01a135ad4d277cd6b0b4898a3bc34d4fcdbf197c055acf010bffc6e265941f853265ac3d9f59eec6e31c5aa8efc258980ab4348975c080d2329c162ad0', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x157afd1fdc30ba09f05c27c77c8b580a', '\x4418c571b3dbbb9a82d938e9feafa43ab34d6d202607bea9bae2bf6533f49e66', '\x017b51f5ea72b760240ce65898e1539aee5c6bfc0e2a3e561e766cc97ba08cbf39cc83adaa', '\x01569ad6dd3a5c04fd5aca493a7c962bb51fa91d22e64f6687183b86bc0c', '\x01182d839da0c2f1aa58652ce93aecc3dc8aaed77367a214fb4ac6d9e0253e5f7a1bcd6e39', 1798499419949478000, NULL, '\xf2f3dd5b5390f71b', '\x01335b6970953468a887495b503ce1c70ffc49a43a08ca8e47e6d9128d45ad4b963e4e8ce5aae35f15aedecb3e1c52bc5eb3a5b9f79705dc539abacc33', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xf6925dc5c959bdbb3067c45191b99b5a', '\xe2d5d34db2ea3614d329723121f1792fd85e6f1bb7e44787444f22ab7c7a70db', '\x01a9de0e5cdbdb40e43cca075b5624b4dde5eb0d2401ecc8c140c9b5ac955201984b06af0e', '\x01bbc6fee02c7124d84979fb54a9bc0ace81692b3ceb1caf9b45f3ace05c', '\x01dd4f14501788f4243b06ee77c3c0a96ec7751d4dc7da51ebae8c008d9ff05a7ad5caa72c', 1798499419593533000, 1798499419768659000, '\xf38219839adf2deb', '\x018942cb9084b72d1fe7a59d97c67cb77293c79aabca2219141ff4631ed2af00dcbc8477deb5d58b5f2dc157c7344f8233c900bae02a43dcdf13044c8b', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xa116dc5ac71437ffa41afa0be46c0aae', '\x86db886f0a8c3a869bcccb8f24adb9ec7407d66dcd59daad735e4f9dc0381599', '\x01b10d0c7d48c198e4032220a630b54fcb6c659192b5bd67f9829cb580baf39d6da61c8fce', '\x01e411246c94575f3632543c6f85a34149046d13d6e2d60ec154df935e5f', '\x01869988ebba5e38023ebda4d99f70edfdb209c172cffae828cd857f0ac9b566025f69ba58', 1798499419611345000, 1798499419787253000, '\xf38219839adf2deb', '\x01f5a2812f51f1cd51c378e07585d47b41647889a844bdc7c295930a4a3a227940b890ec0527bf3d37fcb9aca59dca4c4a0c83f3398d9e9631a135e96a', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xf450410a340c681d52fe7bb7c0b71d01', '\x71ebe732c62a8b24acd8c64b3dc6233bbac9ce706ad2d63f112c2863e515e28e', '\x0109b451fc0d8ceb9f9a312df2c37e5548997b574f6c1ae37cfaf3b46342f102aa27edc575', '\x010ff9fd88405bd2e05327040ee1387fde12bfbafb7054171f9f5bf6867f', '\x0141596a379c339cbc07740aea55dc9c01c01dae5c8c1747757d747a30c9a83fc1852fe25c', 1798499419630936000, 1798499419798299118, '\xf38219839adf2deb', '\x01851f243a9ba4a66ec6e5e7167f7f7257d7c69b8e2070e0de56fa01b72b3a3bdf0b66e5128ef5834048ffdb8f12e73309da7894ba3575d3ab12a05f6e', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x10838b6251c7edce75b09ed3acbcc0ce', '\x0500fd98355a0e1bcba78c4f41e85cd0a467ca198c6f3bfbc70113210a2b53ab', '\x0180a79128cb4670c46720bca099b315453d4d4e9e5d7be5ba507cbab42718aabe3041d2a1', '\x0155f58b7036e3d7cf99c9473e7a0608d672fac526453c46d87cb25fd74b', '\x014779dbb05242ff90ac2fc83fed51cec8bab7afa75792833e11d58b6c0cfccb773607516e', 1798499419651486000, 1798499419810336537, '\xf38219839adf2deb', '\x01c645171e03e81a6188cb229574f9ec014094a228c6028b0382b69719862758748ac937e27565e3824a430b0b2bf8e122df67ad4014589b581ccc5c77', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x13bee513d36871661f5ff27c7ec86941', '\xf53cdb2fb292b7c3314354e52e6e9303125c4638f9a973591e894fad196367c0', '\x01e5b79a83b152e7ba6964d513aecbc8708f133d8c4b38565eb9283918e5bd663af8ce1be5', '\x01bbef44eb4ffe1fd8264a2ffce77b0db00f6c4b358f925b3343eeb64d0d', '\x014b36b6ef4f3a66cbc7668ee7f03c3e16ba13d4bb27e4627e687eb1182c3548c7cc3ff871', 1798499419963855000, NULL, '\xf2f3dd5b5390f71b', '\x01a38fa0e99e2e6e749a996dcc890e132283fedd1be393b1a24308c6ea270ec369d7ef2e42d688c135300fb5e3f324d93789a3bbf161cd668bc06f18de', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x3c2e32c1638bc87e720fe936f9bf3a56', '\x82053bd55051047d658c0d17725fc484a807eb186b508d175d3be80f565345f6', '\x010c1997e45dc543b80f42e753d81d1811e7fd0408d61e0e90489e947dec4f98574782f977', '\x0146ce16569096bebeda8c9e46d9ea22927482b8ff9bdbf3bf04e3329635', '\x0118e1cded80d61979663bb253c511a289b144a5682c5dd838c4b1981f22d83b2534780881', 1798499419978205000, NULL, '\xf2f3dd5b5390f71b', '\x01dc7211595f9b44ced6722158566506f87ab75f06430f2bc888b428d2b46681df7cc97918fe9e23d2e56c71ad9328d4fbf5455984bf92c42a707dbe83', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x47c13b8092432f9eba7fc0f11496a4bd', '\xb1b9e072e628c2971d42f7732952fa720c39fe23309c7c898e4d6a5c61c9c285', '\x01d924ccb7a644c86f064bf494567587d302bf47e06f894ef4b5a6fe29ea3690e7d74952bf', '\x01df23318a5ab2a6a1b4001789f65b72fb403b332cc4c1132fd9dda50c59', '\x013498a3fdf36aef06425204c77d027b33425f626a0239708c0aadad6b815edda1147e63cc', 1798499419992703000, NULL, '\xf2f3dd5b5390f71b', '\x019f3849b560db8b3a3922d994650eb974d0a4001fbce1df6da4ee178a7c789c03670cfb24ac61806a86633582c4eefb89c6897b3cc766f1418283a99e', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xce579156ad3d6a406d3b13f52f5d49bf', '\x194a692b7d5acb2ec06cf78ccf5c25dc0948938ead4a655339406676af0037e5', '\x011ce691d6c6faf9c98bc8b4286348aab6c1e0c09e794f417eb6d256bf875b34e16c8055ad', '\x01f63f6dec9b9c8aaa86f681db17dbc9d0cd2ae2e423abb6f97935e384d1', '\x01f20df2ec3abc8495f9130a9ab240ef560f3776da73a1253abfc066237735a211bb154241', 1798499420008813000, NULL, '\xf2f3dd5b5390f71b', '\x01f54fbe825c4bd2a5ad5d700cd5dd63b1c40d36dbd726ce2e5f21d5a7d457a3e6e7c862f412f71f9ff341d8aa1a55df172a6bef5ced7cc468ee3bb9cb', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x4fe703d3f2a37974a5812e75f34066f4', '\x31308b39feb76b43a758779c4716fad04764835298e765403a3deed069c2c5ed', '\x01252cbfad1d5195c51ef0c00155e84778da184a596d5c74269fad75d4ad091ddb69857b0f', '\x0191e7678ee7b5be32c3107cd8925e69453440c5025d4ece6cab767bdfcf', '\x015acd0c9fe4f31afb8c2c1fc73052291985af1d5e9e94591bc9f83612b8cf132831f1907b', 1798499420093383000, NULL, '\xf2f3dd5b5390f71b', '\x01bc18ae651a359c9fa4ded1be021b2979fc105cef4d2e183e87c92890d17943b027f81993a4dd412777b3dcfc6dccb495bc26cfbaa0b26b08bae95961', '\x172a90e17cc57489a4cf0e03862bb6da', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x3b1325f6f6ff0087ed3cce94a5ed2b76', '\xf1564d17a89699ae838d10ea6f2fe689f1d57cee9a9935c294e96f010bb3e9e6', '\x0174b3e586fe181b7f8ae11a8ee556b41e728e79b7c59664dafeb49fa23bc13a20326070b0', '\x0171c62bd3485e56e37bcc3d40ce52cd2039750ae87c11349f60b215e489', '\x0102ff4e9a100d5d750b26c7a650dbc005328e39542c2050cf4200f6d7f16085f4f43d44f0', 1798499419665600000, 1798499419829860598, '\xf38219839adf2deb', '\x01804b6207894034119b28808ac419a3cfb69ce67d28dc1859bebecac19ee2d3388363b249407d1c684cc7d8050668a6e9b2200cc355acfbf7c88d600a', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x475eda5f84a9c0e312fda966523cd5b1', '\x7da760c6bfe7f92d2e1e535005f59b9b08b756fdab629af53466094674cbba7b', '\x01f0ec6252ca45b558ec80e9643123f40601a56d5600331619d95f6a3af4673f008c22eb96', '\x01e053a1739f4450f1cd665f05abf2a0df0b0041edd7cddf3d1320615905', '\x01a075bce984d73fcbf5c4b6fe1c168f1c5730eb0985ba75943a51fccb63563db3bad41404', 1798499419679981000, NULL, '\xf38219839adf2deb', '\x0175a05a3e5237ca0df45b8c7895d9ef71fde35cbc1de7f1277db885b8028498743653e484707b4a0c54abdc67cc7d0aa0bf48e2c980cfeaee27113a6d', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x4f7fa0e83cef76b6f8d5aba126de2b6a', '\x79d2107d2375087b6abf2665fe84fd4a3105749f80fbf84692cb6902d3c8242f', '\x01d33b152ad2b9c3fd073d36046b8fa8c8cfba59c596a1350357c878a87daf4ec328f51f62', '\x01ae425a3c088d3e9a0ab23591c6fb33ad37d5e1f2d57807a1cb32d55165', '\x01efda747ac2063c08072f15e8807fce4ae01d41d4b7d3d618042dad64bb721fc9f163058b', 1798499419694366000, NULL, '\xf38219839adf2deb', '\x0178d52f60549b6933b0a9382e1f0a012537d827260aba37e88351931df6e3524c410382680ea8b2833ae2b2666dba698c9d6db4cfde3e3333b2914cb5', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xb8608d0b6db74090511e48962abb10ef', '\xcf77ac143e8086db911f64b7abc86292bfc62763419c7c15519286f21e730fc2', '\x0162f53ba132b2d5a6a5b8d11e3aefdee67184007c6cf3ca2f87c3f1ab83ef1943af875be5', '\x01652435cf7dcf3004aa7db50b0784caa6e8e7e0ca0391ce785c566876e1', '\x01166868637562a544aa61ae1b789a9a9054a58041cd0ffe08d464ef97c428a4285e94c2a3', 1798499419710002000, NULL, '\xf38219839adf2deb', '\x01d99300ef51933d364fa508985efc1bec99dc651280eaade7a041b117e35524beb8b286b1e6614e05ca9416f9ebc16fd2492515329650efc36b9fd87e', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\xdc8ac4565c701405f088465b9d0b4daf', '\xd287344faee06e4acd340c8fd487ce2bfcfdb1c688095e931936e461b7e4d3c9', '\x01428fc1fad91e29d716ba887159b235e8509ac40ece6ff589e352e342ba60e68d5e3cedbe', '\x016add79b592b4e5f1962f7ac24ea1d31b8e988d363f10c26dcee6ded48b', '\x0134df69027d0402f28ea24389b244de4284cd9db25008ebf13173da33be2a8dd750a8341d', 1798499419723894000, NULL, '\xf38219839adf2deb', '\x01e170deae8e2dac7b7cd5351c362ba0815a768778aaefda9211836959266451beb66889fb621a62a2b189c339ebe5ca1b4c8902ad5360e118a38a35f2', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x6fd927f4a2bdf7502eb47e51a5f52aca', '\x49cd612e4470fb9c8f4015c180c902a64c6e3a8ede17807a97927bd565888258', '\x0189a04eb517ad84a77b435db9741e4591c8cf338c129d8b90ad82dfa18bd7426f8e2f13d6', '\x016d84eb5b7ad4781479398a3f2229be546450c2542c7ba67a5993cb9324', '\x0135afac3e428e750b77a0c4097598eea117ed3141eae80861152906d79d5b90494cdfd95a', 1798499419741056000, NULL, '\xf38219839adf2deb', '\x01b164495b0d035cf8b1be41324e66e22a183c668ed806dbaf826d47968c3d41ce8ef4b6fbeee60a7af61e84a4e6a28c3ee05f94815a8f4c75508e016e', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x867c0274ae9f509f6df93edfc4083f0e', '\xe2d5d34db2ea3614d329723121f1792fd85e6f1bb7e44787444f22ab7c7a70db', '\x011468d2c964452d0a556c8fb5c153e1fbb1686c84cc1ba910fcdb566b559c4936603ca917', '\x01e76878890ba7e27fbf46080d166e75fb3ecb8b93c9634f2c67a2d8ef62', '\x012e27cfdbbef02b43d7de2fc681fe5c7a07f47835f83b951e1ff934a7f33944ab509ad495', 1798499419768659000, NULL, '\xf38219839adf2deb', '\x010351c7866768bf8b490a3af0ca4f17fda79ed4954bf32b3b6ec8e87dfc1cd7d8fc9410161b673d3441210c8568b20626a203e42f9cdeb765c7c3d33f', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x5caaf7741449cceec7c4e1c5521187e4', '\x86db886f0a8c3a869bcccb8f24adb9ec7407d66dcd59daad735e4f9dc0381599', '\x016ba1a11b671a33371a3a7aad27bfe9fffb1010503f6770939e02bad991d448ef509a3339', '\x01b0f0e8db840ed743fe4bd7f92656e8d9b0b67465b7d68af96b24a5b89b', '\x0196582dfcff2d13c72b2f0700c7e42e08dfc5eeafc37fa244e46e9cba8b81bf4ce24641d5', 1798499419787253000, NULL, '\xf38219839adf2deb', '\x01bd504c59a42173d40e4fc3a3ebcb773ecbac6c9a4453478f298b250946ca3fc76b992df16a997e7402e618c22b49356b1711875e6fb761eb40cea2af', '\x0841daf67e2650f24928fb76f35ed3ae', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x358df6d39df467610618ae9d80824b1b', '\x7f4d1cd0f1bbae7c074011832811d272ee7c8d54b28d911628d8e9bd939c7239', '\x01a7faceb430dea48d3a18bb288520a9edca3ddab5db7a20906e645fdd33b99ab197f12a8a', '\x0184c328af2a131ac684cb8c0edd141537837c2d59a2f09b6ace61eb9164', '\x018e900dfac35b1bd39c5df1888941c4cfd3e294a7196c5a77f25a9d279152baef49b8fdb2', 1798499423444223000, NULL, '\xf38219839adf2deb', '\x01563de178c3f90532ad552f6abce535164a0d78afd3110595b99ff4fc708b0bcb94cdf05ab33240583b78a52c07a10aa457b70360f560e3310a7f12c4', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0ab7eac3d3b63f6f4c2ee6e264bcb84f', '\x30da53235d8e1d84bc139ad448d182dd', '\x6216327dd8e9f928bfeb94dd1958eb95c1c96c58e0adbba7bda6ce49edf5c67d', '\x01f9f98b01243ab7ffbb58204b42ca6c0dd6f25882be78fdbaded0957196e55b47dd5ba935', '\x01f0d8806b60f00d13f9cf188bdfc9ac3db27f7c64dc891a18eba012534c', '\x017404664bdc3b6a38e4809db70ba124ce72ad2743a2da86c5a5f3e046c96f0d0270ba6cb9', 1798499423461092000, NULL, '\xf38219839adf2deb', '\x010af2dfe0ab12aa85c1e904dc1309c69e7dd3ed3cacbb62a9bc79ac32d1f71b17f94d74e256574251ffcdb6948fd1904047f876a9789d4463ef3ca7a1', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\x73330964fae0172655137f81c252f630', '\x1f3e036283b026e53aa0e14521f5d2fe13ea8f43bf4e27f4b95c5b1ff602f5be', '\x01552a8e2f751a246125867b4e29d78d30d4908926660163e60f26b4d4925442ba5c60b22b', '\x0130102f3b25760182c48391149fd37b660b86c2472e52189a3eddf8279d', '\x01b0f202fc352f41f907228435077165a7eecd216a1cfcdbe090bf4583be399c53bf6c3823', 1798499423476649000, NULL, '\xf2f3dd5b5390f71b', '\x01067b539c32ec73c7b725491b0ac0cf2955ca76a72a3ef665b68c605b27ef7af1e4fd340ef89ddfa79b16a5dc7dc54eea14890f2dc2b85ee052eb18ed', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd6444504db026bc9cd60fcd1dea27067', '\xc012b17bb63ffcffc176a69f78b51aec', '\xcbc06b22bc5c8722c1064954c89bedef5ec935aa322757e4d0e63adacf7bc34b', '\x0100772b13b775dd68342272079c600fa9c6c91262843c796fd88652301f8d5b5f0289a1e1', '\x015a0aac44d2bfceeb8ad16188e18a465fa7b881b505a3c8be53960ba235', '\x01ffa27e746313cd764f83422c2a855a48fcfacc38f6afddf64783b5eeb3e106f694a5cc41', 1798499423490417000, NULL, '\xf2f3dd5b5390f71b', '\x0132c098501ff693a62e39c5333a121bb1383c9538e8197afa19aa39ed85698816da4da9f870d0898277421150ae5ed9160e0f05a7f0a9441cd66f2e14', NULL, NULL, NULL, 56);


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

GRANT SELECT,INSERT,DELETE,MAINTAIN,UPDATE ON TABLE vcon.tombstone TO vcon_app;


--
-- Name: TABLE user_account; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vcon.user_account TO vcon_app;


--
-- Name: TABLE vcon; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,MAINTAIN,UPDATE ON TABLE vcon.vcon TO vcon_app;


--
-- Name: TABLE version; Type: ACL; Schema: vcon; Owner: vcon_owner
--

GRANT SELECT,INSERT,DELETE,MAINTAIN,UPDATE ON TABLE vcon.version TO vcon_app;


--
-- PostgreSQL database dump complete
--


