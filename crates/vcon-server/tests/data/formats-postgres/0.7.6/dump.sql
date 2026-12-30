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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-30T10:24:21.084381Z', 'cli', 'tenant_create', '\xe628c5929788b5ff98a9aa66679bca3d55df97543312b831a03893e3778ffc9a', '\x016be36dde608299d2b5c0a74bb75bb563b27451b9384de07943c99fe8e5baa02798ca6da5f95ce7ecac55687391b7f4f8e618f7524a8b716e802b594a', NULL, 201, 1, false, '\x7f9499467a81b652', 0, '\x57c087e89e91fbe4f614f267244b58c2f9d79b32d760405e83605450b7331cec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-30T10:24:27.832782Z', 'cli', 'key_create', '\x36ce2af39cbc12145d9899a9a5afc1d827dfe0403ce309695aa5df026664069d', '\x0159d274116f2a5bac5ca4102517e3e33287f0348fcd5e45ea8be7100975ae3520d58b41e68fdc7425482048df', NULL, 201, 1, false, '\x7f9499467a81b652', 1, '\x0dfb0d2af5c37b08c27d26eb3b5e1a731514b681956f54133d55ff1893f5c9d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-30T10:24:33.565409Z', 'cli', 'key_create', '\x967c080aaa02feccea5944d6ef959df8d20546d5b8f583d6909b2bbb6c7f4289', '\x01c6580b4952f36615078303245255a7af24d10cbb8c9ac4953a6a9b5a6256e47813d3515a6ddc5604cd4600ab', NULL, 201, 1, false, '\x7f9499467a81b652', 2, '\xd5bb6832dd9dfa29b01dd5f645c75c33c14e0737151c28a469af68973d2700de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-30T10:24:38.802475Z', 'cli', 'tenant_create', '\x2cd26a2e8c674e6754bfe0720fe8c1edbb204f0b11c5d19bb766c060f5bd1a91', '\x01737c5bb65284d8ea4e324b2224177f3a7d92ebb2089c5a66ab7650194666ec839736b9445bab213326bc145181e8d3db8c541d4216169ca97ebd2e0e', NULL, 201, 1, false, '\x7f9499467a81b652', 3, '\x78e8e640a6f38c383d96f931e959e277442fc026411264383cdf24e32c1e3fb6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-30T10:24:43.274485Z', 'cli', 'key_create', '\xf0dfad395f9dd51d93e00058df5ce0e77fe912ae2429ce99240e4dfaf421bf67', '\x012cf93d2a3d8d39acffa92d31e394f47ac5e5f98c759ebd9dfefa4c4e1bc9eb0662169f59649013d52c180b03', NULL, 201, 1, false, '\x7f9499467a81b652', 4, '\x98698250fd3b5b6567e04cb4776291fb645ac97a444901d38d90dee656571567', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-30T10:24:44.717795Z', 'cli', 'key_create', '\x28700ff8b5f67c57f1dfaeef859ed10931203736688e303ca1d0ceb6927d5e43', '\x01505043dd0442a5d9a56c06f88e3d611fc9767875e45bfa82dba4b752629d2feb16667c2a0863ea2412b7aca6', NULL, 201, 1, false, '\x7f9499467a81b652', 5, '\x00ac1f5235c1bd9c7c7b794b14aa494a6ec8aed911280cbdbad1b017509056e6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-30T10:24:46.282395Z', 'cli', 'key_create', '\x45633d9c864f3b86710032fb487ea35e433c3b5d91e8736a378edae27a913c06', '\x0168a690a25cdd905ca2443f1c8c3772fb08e9e794a30a22bc1bd73fda69f0d8645e1e34619651650235556ddd', NULL, 201, 1, false, '\x7f9499467a81b652', 6, '\x31b982eecac57678dc9da0ef6536be3801189fcb0ca79ede146f279c01bc9988', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-30T10:24:49.470838Z', 'cli', 'user_add', '\xd9e47b5c7064852c35cc5a5d01caeefab6d38dd0d1086a699a75ada1528f9611', '\x013f58a7a980f1265e5d38f4536e4499ddbd497c06ac965334c69999b17b9a6cf58791b2d363c5a1c808143f831561842805d0a0a9ddd0fb2547383138', NULL, 201, 1, false, '\x7f9499467a81b652', 7, '\x52efe0239ccf4b9bb812d5ec20182c6393ee1b5e03f44f155602c58ffac37c55', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-30T10:24:51.162992Z', 'cli', 'user_add', '\xa434315a4bed924944974e22b2d00c21be0bde3a270c3ebfda2df85075e37aea', '\x0123385693cec0e4aebe7f3d2113ccd7e43492c581ce22e4dcdc9bfffe6be43bc96b4689f7719f05c20b19270f3d8371c5ef69a4312c0b988df2ddf7d9', NULL, 201, 1, false, '\x7f9499467a81b652', 8, '\x711772db72f4ce9083947d66e5addcd3520b97a1a6b7ec0a03866c472a1b0e62', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-30T10:24:53.26305Z', 'cli', 'membership_grant', '\x86f2d04b9958821c95b3628476c4c50ed40d6a85a1adfa9d28cb5aea23058abf', '\x01e43773f27f4b45b7000d76d112ccb6b07c47386549456154dc220b90b688996ddc9e6aec68755703ee9a7aaca713e84578ba6eba0d55af03b2380dd5b35298a756e06be42fae2bc8b31b1f71445d342d9cf10d3393131214d95f3c4c6675e28fe955f06c', NULL, 200, 1, false, '\x7f9499467a81b652', 9, '\xf4d07848a4c4a56552a5ee3973bf7a88dcbfff0d1d0a6248da203769c46ab4e1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-30T10:24:55.168811Z', 'cli', 'membership_grant', '\x0ad91cd706572c8a6a3ba1c056e0a48398b4f3a8abd6ab4050556a847fd11812', '\x019679c875ffc2b4f212f63c41011890ea1b35ebe8bff9c09c17e1724f756f42dc1c6062a8d11f8315920e344a07a379fb919f3b89f746b90776ab3a864be8f49db55f31219d0eaf83df83fbda446c70172c62a657fa96fd41f4e48b5b1662f3e61d9a960fc8', NULL, 200, 1, false, '\x7f9499467a81b652', 10, '\xf5e840fc7baa9a4adb81f15773b3c0063fee3795f652f1a6a2bdf33fb8b77ffc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-30T10:24:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 1, true, '\x7f9499467a81b652', 11, '\x3a91be7a069eec52fd297b39ba14cce8feffe5e40746c435913f91c15d5f94c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (26, '2026-12-30T10:25:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 2, true, '\x7f9499467a81b652', 12, '\xea09df79ca55c8e6f8fba69150d821c38d53831ca2b962a0bb861f69c6e374a4', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x7f9499467a81b652', 1, '\x018f241fa04e15c0ac2e2f76b781fa81d000b1092df83120009458653499f8a91b332a2232a2f7360ed88416a6f861eb5648b57a1e982b69a0e92946a6');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x79130002e510baf5', '\xb4199a3621577847b1e6920986f98004', '\x973563349c1246befc0f51de9ac578ba64f0af8dab7dfffa501ef706b74dfae3', '\x0157e4a0614b272455c1f8bf367515d509384aa920dfe5eb9739e4e11fdaf68d53', '\x011b2239a40fd3be8c006c5c602ad11c00680a4ced4c5350e42645b754e55cc11f42a3a7af74d39cf8389067', 1798626273565409000, NULL, 1806402273000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xc3f34b3a459a081a', '\xda88a969485c75836213c8514cc6e612', '\xb12d9c61d1db6655c00789c7b5abcf3f20772e186aa938a8c8a5820ab550a5bd', '\x017e9028cf8812183abf8852ba20c6374a15fdc1b466c305e275c1da72355d600a', '\x01d4881d8d9ebb4232781f675998177054540b6d60ad760da2e674115ce976129961325a67962ae3cfb27dbb', 1798626284717795000, NULL, 1806402284000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x871641494f099297', NULL, '\x5291097c9e3c589bf48f29138b6798c1f81e746be0ffc1ced522f27b536f62a1', '\x01ac1d7111c27bc09258c99245b564827a438e0fb6a2b56eaa96d330fc65d80c66ef', '\x016df1197dcce2fdceae5960a2b2bd761baa5603d05e1891b84d7727a684f9d1', 1798626286282395000, NULL, 1806402286000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xf1f7a11a9c2fdc34', '\xb4199a3621577847b1e6920986f98004', '\x7e19718d3fbcc69c5176224d0c5734b1b6a216afd6492368bb155f8d56544128', '\x0177d7a97a8ddc367214f18d1ba0a6abe9b472609d812597522681b0a10b6d278fa822b5cf0940f9d60bce26808bd637e9203becc1367acdff73', '\x0136a26f8eff176340f4292948dad34b06ffadd054d9f182d2ac54746da0021704d32e82a9a6368ff84b70b828a6', 1798626267832782000, NULL, 1806402267000000000, 1798626300000000000);
INSERT INTO vcon.api_key VALUES ('\x305ad9c58ccd4d39', '\xda88a969485c75836213c8514cc6e612', '\x21cc2e2a413b2d3f4cd33aede11536e408ee179a4a098ccb2cbf0542227aa995', '\x0110776b8c0e9e8a4efdaf5916af489563a01bf9e2b52dc4784f00a674a48b0c820f652fb14a2abf081fc3e1e67fc698012b7d68a8938f07b204', '\x0172c0ed9925b5e72041320994eaa2f3712bce4b8681b208213dcd54335abec4435f5f5836eb145fd3912ed84711', 1798626283274485000, NULL, 1806402283000000000, 1798626300000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 2, '2026-12-30T10:24:27.845816Z', 'cli', 'key_create', '\x8d38fb34ed6fec1c26aed6523f1f2c6f990a2740c499454ff1c6203d9f7198ab', '\x01a9f825621e50f8a8a921623c24f5af2b7a720f86e7b384b20c895f219f26e1281789ab938a4d65e0cb21bcf8', NULL, 201, 1, false, '\x6a713971d84d6a98', 0, '\xac308ce15976eae43c01677665d0ecebbad3c452c5eaba1a17f4e8080a4fe920', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 4, '2026-12-30T10:24:33.573084Z', 'cli', 'key_create', '\x9fcb57610e16ed88d9598fbe808af451eff9c218bd5b4ae046c9ecfffd5624f0', '\x01557e63d65d61c9cc6af0be1f91560258960c9fb71f873608ec5f1d35d89870d4b517c7f53e3676bd102bf621', NULL, 201, 1, false, '\x6a713971d84d6a98', 1, '\x94782968fd2a21ed7a2bfd4ae1ee5bf557dff5203f47b737fd3e29a640376a06', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 6, '2026-12-30T10:24:43.282343Z', 'cli', 'key_create', '\x2170396822c94959000813b2020d78c82885cc1b05b7345d96734222caf2c977', '\x015e53c14ae566a69bac258a9358545cfa2214eba637fb42f9f49f396283c6b39473f807953c74795fbcc4ab44', NULL, 201, 1, false, '\x09c9ca11109bd3f2', 0, '\x274ec1b5c7a775713d2407a3da714cced7c56b423cf063114ffe7a4c3cee0e7e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 8, '2026-12-30T10:24:44.728775Z', 'cli', 'key_create', '\x463409b553dce7d128aeca02e747ca9840a6bf7e3d1c329eda866997cd173146', '\x01843a310051a7bd4b8f1b7a860f583faef6bca0eef49dce426998afbb8433753192700da542aac0c12f96ec08', NULL, 201, 1, false, '\x09c9ca11109bd3f2', 1, '\xb5a6dbf15010c09fee3cac9307f17fabfe88b3a117a1a61615de06c19421a82d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 10, '2026-12-30T10:24:53.284521Z', 'cli', 'membership_grant', '\x7d1498c2c048597b7328026a222fa6e4705d4f4dd609863fd556a3614c68dcb7', '\x0149164209bf3ab3d88a7859fff7ef91a943effcffc9e31d1d743883272ea800e39875742a914a2e719f3b931fac56239d99c847e9e718ab4fced63d54f8ec085176e9afcc169108dec847bac9bba76b03e2bb7e576089f2f358ac6647f26e538244d6f7cd', NULL, 200, 1, false, '\x6a713971d84d6a98', 2, '\x739940539b93da0b9b0c0b149e9fdda2e43a5b46f58e8ddd53a8c87faff68469', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 12, '2026-12-30T10:24:55.182363Z', 'cli', 'membership_grant', '\x771ee94bf6d20cdc79d6df05d26f5cf07cc082df2f5c7d7746d3b76aebba14b8', '\x0173697cdb87014605cf2ba640ac9506dcbcdc57e20f1c6c1370dfc951284588a60b1c8f0643bad1614a2e3d681bc6d0d7d735c4e0549ade893d6e305524dcb3e9b85ea919ba5d535e6e31fa83fb0d829d5c55fa49bef01b6c4182d47d3077fcd58d376716c3', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 2, '\x381a0dec4d7e066601ee37baf2f29d52800e57861719e9eba2b290269cf37a4a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 14, '2026-12-30T10:24:57.807226Z', 'f1f7a11a9c2fdc34', 'create', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01bcebc431d7b44bb42f89816a7174dabfeb89b8b2c05929accf952f45447a4ea78d85dc3a06723b8a142efbf6f4a748caaf1459577a88aacb3c01475b4ff33fe3', '8b9497b03609660fc8cd9463b2b9d8e2', 201, 1, false, '\x6a713971d84d6a98', 3, '\x822d5aa84fb89f40729af7b22641e876c5a61a7c6545fa9d728c3fd680491ffe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 16, '2026-12-30T10:24:57.846358Z', 'f1f7a11a9c2fdc34', 'create', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x01ded1db4835abb8362158bff1374f7c61dd666701e32e05dbac9037820ed60eb393732f5fa87f2aac66fd36b685924a140005559ac5b7313c0798d3db2056a9b8', '925c014ff85feddd4bb96e19da263a58', 201, 1, false, '\x6a713971d84d6a98', 4, '\x15d3d50f9584f5ddc37fef2efeafed44a332b2a95d89c68acb092fa85f7e086b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 18, '2026-12-30T10:24:57.880664Z', 'f1f7a11a9c2fdc34', 'create', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x0176fff23ad141d0f604c03923edf4637854a2a6617e58c3a4df4eacd227279a8b524b20b7d073abf3981fa4a3137f8c4c64f191b459d4068357caf60d3a4451eb', '6fb5acf66f7ee67fad527c4ad5cb9c29', 201, 1, false, '\x6a713971d84d6a98', 5, '\xab2400ae4b53ba81ac86a940148349314687571c513b706b453ec0f2a98c72af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 20, '2026-12-30T10:24:57.910363Z', 'f1f7a11a9c2fdc34', 'create', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x017f8246046c8639f4e5137dcc0021a5bd62005dab20bea0edc8436e061a99d7fb085f8a22d42b7266712a05983154ef88d59349042a7672dfa40d3adfac192e35', '390e4ee4b9123b245f61c58496ebfb98', 201, 1, false, '\x6a713971d84d6a98', 6, '\x2c8162a7b03e6afc4963f7fa395f55681d85a18cf97c2eb42ada6865e647a3bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 22, '2026-12-30T10:24:57.938517Z', 'f1f7a11a9c2fdc34', 'create', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01613846360185e863dfee8f4462094df53a7038e64a3b64f0c2c59bf0a475c3962045e2e49677cc2832f4220bc54f8991e7dd756503944a4d2e57c3933ec0a5f4', 'fc5ddd5c49bd5228ad86599e1959b0c9', 201, 1, false, '\x6a713971d84d6a98', 7, '\x1175aa9d35b069fc535a12c93bae49e34742937d4930215f9f43da9472f16ee7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 24, '2026-12-30T10:24:57.966674Z', 'f1f7a11a9c2fdc34', 'create', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x0142222aa67b48b1a646c23402ccce8e31e0fbd755167fef44cd213115f58290e4184503513aac90dd5eb7ba1ad1df143c9492aeb9e0fc47fcd705c04939b656be', '676ceaaa150cbd7e1903ea49ae4ac182', 201, 1, false, '\x6a713971d84d6a98', 8, '\xcba596b20e2476e14c5e0e859ca2253c99e4ec421ddf8003597243565873bab4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 26, '2026-12-30T10:24:57.993746Z', 'f1f7a11a9c2fdc34', 'create', '\x073d715abc2e185cb8363f012d1d219b52f2addbe5e372b743cab78dafb9fcbb', '\x01d28de2a5be6e2589097949ae3e2523418c7fc4e24ce75d703a38c4deb82d4402fa6c46029c7f3110545ef37f813a0274624aaa4a65812c80c51d622826d6a5d7', '5395a4c386e44707723667339ec75e71', 201, 1, false, '\x6a713971d84d6a98', 9, '\x9ca9a77eee997e402f5035537bc9177f8c73c40e76f6b712f8634ea6b3dd086a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 28, '2026-12-30T10:24:58.031635Z', 'f1f7a11a9c2fdc34', 'create', '\x51ff98cc5c640251959531532e600fbd81c01a15704201aaae1a6de62a5e5f2e', '\x01cfcd12da93388d88ef8f0b8c71fa338d04ea628ca7bf9203537396e3f615e0bc0f89bf14418d101657714f8c35b6337b44334a5f00bce9cdc2e299368e5cbd6f', 'f37db1cd2f2cfa9e137b44eb9553efbc', 201, 1, false, '\x6a713971d84d6a98', 10, '\xe2a1b268bc2fec2633e7e8f39bbfa5ccb5a654c3a468a447937e1f76f558fa26', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 30, '2026-12-30T10:24:58.060804Z', 'f1f7a11a9c2fdc34', 'create', '\xd0e61fe0b8c06fded23442048a570fa97775bd1bb90a4098f8b19ec03e459c42', '\x019123252eb6c98cd22633a26b1bad2b372a3a149562cee827d004f63996392972d59b0f15d245669428b33167a30b8cec2b01add0fdf3a9bdd85bf24d4ce4e474', 'e62cbc6e7090b5b78843d7ec87365dac', 201, 1, false, '\x6a713971d84d6a98', 11, '\x637c4490923a74367ad36b9bfe6d99787281840f624929cd215c9653e2cb9f4e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 32, '2026-12-30T10:24:58.090448Z', 'f1f7a11a9c2fdc34', 'create', '\xc088d47797ebd76c8838558aaf8ae38504cd4efa6669e0881207c5b58618b665', '\x01e3a53645b2571fe1e2b0ee190181230f7453a9ce01789771108f9985a962f2f5aa72823a66f84a5ca15269b1e8e4b003923b9d7f6078d563d628fb5544592eba', 'a2bd03a319dc469e1dcfbd428b8c38db', 201, 1, false, '\x6a713971d84d6a98', 12, '\x1fc26ab8832fcb3dbb372ed58f68a29e47ebed24df273bcddc6b4ad9312d1308', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 34, '2026-12-30T10:24:58.116829Z', 'f1f7a11a9c2fdc34', 'replace', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01633927a3527b9245ce59d5c2ce57db1af530a0236893116c86581ca5222d8331823cf6a0709c7ce7249f973e32cf4dc3f57b2db0224b06f702a02d9f44375029', '37fd236dd98ed51f1fcb22d8c7aad1bf', 200, 1, false, '\x6a713971d84d6a98', 13, '\xa0d3d9c33ed833cf0d3c9809901c8d7b0af09791df50fd411e3667f09b6c94f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 36, '2026-12-30T10:24:58.145844Z', 'f1f7a11a9c2fdc34', 'replace', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x016ce8067f347b62e0419d3c338568528767b6031062291e0d700d0497eef73769d6c8f5a93b33530788ce1655c5357e68346f72d7f88784cf5db3fd7d2745c317', '8dc7a893ea7d006a7f832804322268cf', 200, 1, false, '\x6a713971d84d6a98', 14, '\x9a069c0014cb269f8bb6f5bca1f46d97365ec05a386511707f309c96e7dd63bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 38, '2026-12-30T10:24:58.163385Z', 'f1f7a11a9c2fdc34', 'delete', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x013c60019d698853658637a37e9404dfd0243eb4a4f4927b3633a732513ee0d4b8ab607199f7798c3f6c012321d60c26b805e5fbbcdca07176a2612cc445d8be5e', NULL, 204, 1, false, '\x6a713971d84d6a98', 15, '\x64933e94f0dca84cb5357745f25399ae0dbca876c315d4e15d1fec98fe344228', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 40, '2026-12-30T10:24:58.193813Z', 'f1f7a11a9c2fdc34', 'delete', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x011760071dd9d3b92c9b0218ce81b61f6ca69ab8c3086516383d4f6afa11217adab46d7cb17913f2593e05f53bd3facf5b8ce8857455139b553926221dcde1184d', NULL, 204, 1, false, '\x6a713971d84d6a98', 16, '\xfc0086406860602b1db7fcd61004f20a32d069711a15e47b40b0dead0b3b50c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 42, '2026-12-30T10:24:58.215477Z', 'f1f7a11a9c2fdc34', 'hold', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01d7cd0ccde3eef7f3595b686da1a38ffa2fb3a660059ac564428a2447de607a8c58a52d411496f345be03f0e65e2e40d65b9ee8273656bff24d19e60ae9333d52', NULL, 204, 1, false, '\x6a713971d84d6a98', 17, '\x4ec71ca2743d817ede7c08db98f5aff09dc9cbe157992886f6377f9ad0639216', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 44, '2026-12-30T10:24:58.226582Z', 'f1f7a11a9c2fdc34', 'delete', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x016a46899f8b65999436fd0acaa5143d845388362a86801e7a7a5fd4d887b34ca23741b7ba317c9b4afa55cc723fbe4c46b5fd710c58e4dca466f04b25847fbe20', NULL, 204, 1, false, '\x6a713971d84d6a98', 18, '\xf0e19f6cf4ee199f79cd59a6cd987de55e0a6b4cc860a18db06343030c7c677b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 46, '2026-12-30T10:24:58.246544Z', 'f1f7a11a9c2fdc34', 'hold', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x015118ec7c94ab6ee695bb641b01a47268d4c9d425044e6b10a88d8e7a4cfb06a8583fb5e320a6d86b83ba84cdfbb0fd7d2cab4f4f9c8b3ee6578ecaeab5b6ab16', NULL, 204, 1, false, '\x6a713971d84d6a98', 19, '\x142bb392dd4a707df43c5349f2f83aad0ee2f6d537aff72f3d1ee11d283d3ffb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 48, '2026-12-30T10:24:58.288171Z', '305ad9c58ccd4d39', 'create', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x013316fa44cbb48f8f81f89424279fe543096b029f70a298c4cebe07faea1c4b74dfe3d94304236d167ee818684a9392525b0c0c04765c1e8a25f04cd363f60435', 'b7def1355e49f1107094759b756af877', 201, 1, false, '\x09c9ca11109bd3f2', 3, '\x7589bf5d475b9b977ae6dd8da7927473863c618d25aafbab9a72f42d3483d79f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 50, '2026-12-30T10:24:58.329937Z', '305ad9c58ccd4d39', 'create', '\x111ff708eb40a847cf2132a6ff30fa9f48d93e4aad2ebdf44c26ddb95d1a274c', '\x0171cbc2831fce6fb151d88df9c82007bc196e176e0de1f93a543782fb025db10562308f3af3da38d5e090b0a510b98ea4eace76484827f228edd46745ebe937bf', '5c15b65d009ac1643e4d2a71e50055ec', 201, 1, false, '\x09c9ca11109bd3f2', 4, '\xa165b6674d5340796a72d5091d9382d708b50d7bdd85e7f78c9f4d83b517ed06', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 52, '2026-12-30T10:24:58.358287Z', '305ad9c58ccd4d39', 'create', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x0158078af5aec5a693be7dcd30b87e2b47489121fc90c0ea2406b0f7a4b5ca571b6367bc4da65225607b8e88380c86000d4fd740ef94ac8c409bb61eef053978d7', '0fb3815e5b31a8e9385d0102172acbf8', 201, 1, false, '\x09c9ca11109bd3f2', 5, '\x47888e0f0375a2cbe71ca00bb928e41337122b8198cb7b5cfdc4785c315c2129', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 54, '2026-12-30T10:24:58.390101Z', '305ad9c58ccd4d39', 'create', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x0189d959d090ce3de7e83f8f9e6b3f29789b22a9f3010ce2a4f45c634e22a173090a9350d9fc769721ce62dbac4dbe2065acff61a3cec0b723d8ac8e6bd075b113', '7e083261c924bf9e8ca3ac877e7419d0', 201, 1, false, '\x09c9ca11109bd3f2', 6, '\x4f2c8ca017dc2610952d3d860bae16bab7fabaeeff35c31c577ea9b485e87f0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 56, '2026-12-30T10:24:58.418207Z', '305ad9c58ccd4d39', 'create', '\xb243c8dfdb7133af17836fe8d5e27f8449204ade9204ed40e741db69e04b9ff6', '\x0129da6dd90e0c79f8fca1b91e02d483e79492544e3f0ca9ea95ee20c3fe732b82a7a40be0a9f9872dbe119168c5afb3c012e9fca23d4a90c50aba158efc3962d2', '1f321f58593ee56db2dadf7d68590e77', 201, 1, false, '\x09c9ca11109bd3f2', 7, '\x1bb9a8e4619955f7066fdb67b4fb1eb348a34793fed71ec441f8e3a9b032039f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 58, '2026-12-30T10:24:58.447256Z', '305ad9c58ccd4d39', 'create', '\xb4856ae1cc4a22a315090ade89da475173d38cba7610ceb8476a69ca4e370c14', '\x01f65c26a17490e2af7b9943418146017e21c8a2932265774ddff49deb0ffb9e48eefd064198bfbefe64b5598841b7cef219531774594439a2542c92ce877ab5b4', '706fd31b6160d715142d499c80c09e40', 201, 1, false, '\x09c9ca11109bd3f2', 8, '\x5735c70c90b422a526502446d8d5b110b874d1a0891bb42357fa9e423a642c22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 60, '2026-12-30T10:24:58.482839Z', '305ad9c58ccd4d39', 'create', '\x30c3fa597031dc4c2a56b49712fbcd95c22dac80908518493674da1f213919fc', '\x011f87dab99393845b3cbd2dabab9195749d26155ff50f88a051edfb3c773117104950cc025825bbd3ca35a91727f385a099db84ab737d821f6f9ecfe6d3a07fef', '3d538f619f035fa9304a303727331692', 201, 1, false, '\x09c9ca11109bd3f2', 9, '\x2678cf8f04fbc33929ccefc8dae20c688f76c4030542f2603fd3ef437b43dea4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 62, '2026-12-30T10:24:58.506914Z', '305ad9c58ccd4d39', 'create', '\x73ba1e3aab7fb5ef315122a0b98c510200432e37368f651ed5a7f71981fdbc09', '\x017679d27ed2a03ad1277ae0ac2d8f8675da9d1f3f6aac7da36ce3f0a7e7e242c90d995e7ebbd3af6f1047698dc66e629bab606abea93aaba2084a69036b74ff9b', '056a2ed4335b340f81a5889a95706843', 201, 1, false, '\x09c9ca11109bd3f2', 10, '\x2b0242a9dc136b305c532c8c1095e971bf6865257772c6f2d7054bb4b1337bab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 64, '2026-12-30T10:24:58.533599Z', '305ad9c58ccd4d39', 'create', '\x36e7731283af9e7d00919cd53835f6afd906afd25d7027261e4802f9159e9e01', '\x0198c56d70afed46003dbf9a027e6eae5f537785a2c12277db4559b0ff4dbd5411908f428f81952c7ef0f58c327daee358e39673d9d69430bf49a73bee552c26fa', '083aa8032c80e55a091b375ddbe1aaff', 201, 1, false, '\x09c9ca11109bd3f2', 11, '\x4901498ebdb8c7b6e0802eac4b53ba5a84cb17faaa5bed93d178d22c5390765a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 66, '2026-12-30T10:24:58.563709Z', '305ad9c58ccd4d39', 'create', '\xaafe7632e09b4ad81d0197e320f60c2c92b9e60c7f1c029c03c341c4ed677c6f', '\x019ec42ee84ef3a987e06e6e57196a6348d93dcc20bd613e9225b6e81f92f9a6ed749e8fa843306cde273171cf69839b67411a22a7c9973a6f350213453e5da057', 'b5021b5b05b7328c44b9ebbaa36ee2b2', 201, 1, false, '\x09c9ca11109bd3f2', 12, '\xa646395899bee443673c3ba296210fd83b54112bfe3355662f00e0c86b1d71bd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 68, '2026-12-30T10:24:58.59226Z', '305ad9c58ccd4d39', 'replace', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x0152a21989e9acd3e3ba95766aaee5947e4d8a409a78f56464395be5754397aa1a82cc76fb8b76a192a915936564632ff26d0a50f4914bd3976751dde356c12c2a', '13063fa03bb56db5911611caada3a5cf', 200, 1, false, '\x09c9ca11109bd3f2', 13, '\x0e8f478ca85130dfe97aa3904aab6fa57aec1958e4d85de1a6794a0533856f40', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 70, '2026-12-30T10:24:58.616789Z', '305ad9c58ccd4d39', 'delete', '\x111ff708eb40a847cf2132a6ff30fa9f48d93e4aad2ebdf44c26ddb95d1a274c', '\x0178b1c03e13f3a73e8348d5b0f243ed5a9278c1b7eaff6a58726345c1a9519669f4cb00dd04c2c9fb6dca558885c59685c0b7db83dcf4cffddc5986a8323ca98f', NULL, 204, 1, false, '\x09c9ca11109bd3f2', 14, '\x53f8d0311404be397922c7bf2db96191163b8097d759fe0ad1fe98f51ee1aa18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 72, '2026-12-30T10:24:58.619754Z', '305ad9c58ccd4d39', 'purge', '\x111ff708eb40a847cf2132a6ff30fa9f48d93e4aad2ebdf44c26ddb95d1a274c', '\x01660a9bef7ead19ffd4870745a66c412b742e4de94def71944da6e0fddd6fe547a5360ac04d347c3d25501eabb43be662b3289c9e1ae584f4812fcfa42d3ec352', '5c15b65d009ac1643e4d2a71e50055ec', 200, 1, false, '\x09c9ca11109bd3f2', 15, '\x54fc4b474590e501b57fa79bb0bddd806cd4806d8769acbbab71e4f5470ca3f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 74, '2026-12-30T10:24:58.686332Z', '305ad9c58ccd4d39', 'hold', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x016e30ef65c4f85355cb4143472262f909677ca053128eba9b7fea2c1efe7fc685c47802436a05b9aa0612e97d75803d8d9028ac50544026860c013e388dc63097', NULL, 204, 1, false, '\x09c9ca11109bd3f2', 16, '\xafc6162f4a4072db818deac4603fbefe237be5dfeaeac2c684cf734b5c798c80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 76, '2026-12-30T10:24:58.701541Z', '305ad9c58ccd4d39', 'delete', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x0133ec4011167c331c1972f6fb3b61367eb3fa3d2f17289653a94802a715454e1f6aabbaa44fd6ba1182c234db6eb88d83c9e2ad87df78c306037a92c4b487fa48', NULL, 204, 1, false, '\x09c9ca11109bd3f2', 17, '\x9f8c4a65a698e687abce13c882d83e4e2583ac2b0fc58d8f68b716c38bce29db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 78, '2026-12-30T10:24:58.724105Z', '305ad9c58ccd4d39', 'hold', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x01c4cea70cfa6f3caf30f65a1608b50e0c762bc673812fac1650d3b4ef45cfacb025c9bb8a0cc304b67efe878ce5165ce8bcadeda965808df2cb7498943172d476', NULL, 204, 1, false, '\x09c9ca11109bd3f2', 18, '\x494a40e91a2e97c93e99b9abeb4ca50fb8ad6eeb6599bdb2baf352f6fa99ceb8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 80, '2026-12-30T10:24:58.748315Z', '305ad9c58ccd4d39', 'replace', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x01dbff105d493ba0ecfbbb45ffe7d1d9eab1675846b48d819cb8be6687417bcae55eefe0ff7e215d478c612bec019811cef3247e73b910410f03a77ef35a7dac7a', '6c3c502f4cabcac0fcfcd89f8bef4af7', 200, 1, false, '\x09c9ca11109bd3f2', 19, '\x0e6225c5da6cd00c097865bcb723eb5bd8152d23b7054c16ff2851506504b1fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 82, '2026-12-30T10:25:01.253317Z', 'sweep', 'purge', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x0110c5abd900109cccb8eaf27e936e0b71918e2e18b35a514fca2b3b010a5f3ab015e164379341dce67ac03506d66aea8d67e375ec654e5dd8ae16c8dbd30d9e90', 'b7def1355e49f1107094759b756af877', 200, 1, false, '\x09c9ca11109bd3f2', 20, '\x1692e5576e111fd3d3016e1856434f0b732845b3844ca3754b69a3c343da605b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 84, '2026-12-30T10:25:01.565689Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01ab708d7c52d62420c8fbe1926c5ae49b893652e9a95ce14cbceae7ab90addc81283d5e2d99daffbc6cdd1c4279bb11111297d75d9aae00bc4127a8c51f612f49', NULL, 200, 1, false, '\x6a713971d84d6a98', 20, '\x7c41e85b83f485e4ef1366cc4151a6f62d8c90533d348233ef431a7a27e59256', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 86, '2026-12-30T10:25:01.589245Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01859379f496d28070b4681b7ca9324e709ac10148f3def58540e4d6a09d8f4e79ec25a85cfe6577fed8615a8054646016c65fedc0039e73360f4a0c360100be40', '8b9497b03609660fc8cd9463b2b9d8e2', 200, 1, false, '\x6a713971d84d6a98', 21, '\x351ab689a47f599384951e426d5059431b7c08681693f856897aa532f22765a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 88, '2026-12-30T10:25:01.619049Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x013847fb5c55a9ad9fbc6e7e22886481ea63bb56a40654015059b442f2332e5ecb91cea5ab6c44e92c27359f04a819271bc21ee16425b9522bb6ed5a1362c2ca35', '37fd236dd98ed51f1fcb22d8c7aad1bf', 200, 1, false, '\x6a713971d84d6a98', 22, '\xf900c83e9729803b204748c7f8814445833c193eded99109632223a760599292', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 90, '2026-12-30T10:25:01.637832Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x012785a3ce1bb36165122bdb7ae293330d2a1e18c496522939687c9598ae5e06b8907ed37ed41f144372880f695417308ff6a61e5ca0a6030012a99158dd1b5140', NULL, 200, 1, false, '\x6a713971d84d6a98', 23, '\x04d9e9a048cfce19610340bd8cdeec3b9babd4280bf885d1406f19971ab167bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 92, '2026-12-30T10:25:01.648291Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x017fd72fa7d70a31a0180ea123887e54007d42340bbe210cd4d0516025bc61cb2e22d18fbbf2453e3898d55a192ec0324c4cbc6529dbb0916547d4e18e7e653170', '925c014ff85feddd4bb96e19da263a58', 200, 1, false, '\x6a713971d84d6a98', 24, '\xc6ee7249234ce88716de81d5f5a5cc5025de911ddd1a04fba48b20efbb64f670', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 94, '2026-12-30T10:25:01.661711Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x0151f8f2f29e370cd2ded2ffaeb62bc9665801bea0c52d9dd15681e7f9cfd89885c1d3e46e22f4ff1853ce8e770ad36be8637a836c81dbbbb9587cbc7be950d601', '8dc7a893ea7d006a7f832804322268cf', 200, 1, false, '\x6a713971d84d6a98', 25, '\xfa7545d43236acfbcfa718f21bea6771a6a95003a808102081fb630867c8e7d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 96, '2026-12-30T10:25:01.681631Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x018ab70abd3bcc63ebe5ecc0f41967603bee44cc5323d36a9a5872a6b18b8c9b667ebc0bac0bab5fd23fb82670b718d5bd72dae9f001621f6b92957e9488114306', NULL, 200, 1, false, '\x6a713971d84d6a98', 26, '\x959e9c1a95cf523c72bc2aab63199f157fda578b4f1e0547e0a5420a72880c7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 98, '2026-12-30T10:25:01.692161Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x01558db659f86ca958b4567e1642935bf186328a14fc0d470426d147921bcebefd499d7ba3d54d48d92bc51a4d20d3333426d201c054fa49f2eaded02e5fc46cab', '6fb5acf66f7ee67fad527c4ad5cb9c29', 200, 1, false, '\x6a713971d84d6a98', 27, '\xe0a2ad3f56c62fb519510990989ae92face95728b1961f14878662d196f0cfa7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 100, '2026-12-30T10:25:01.709561Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x014edc81eaeac67306c618bd40980f17ae5bf7979845cba1ddad0faa92f9b6ae46c344030162062f9b366693749d9a26aacd1ea7599a0003fe5d3493b905213086', NULL, 200, 1, false, '\x6a713971d84d6a98', 28, '\xab93893c9defab4229f6eadda615f4067f1d8cc8bf1cdc078e08a2117223a4e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 102, '2026-12-30T10:25:01.720512Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x01e26b04177bbeef470dda25728a52354b6e74d8cc7f8a45c591fdd4463e6d8582df8bc6f31c05760846a687a773ffbfa4a9cbb1989b9053defd15c9a1e169c751', '390e4ee4b9123b245f61c58496ebfb98', 200, 1, false, '\x6a713971d84d6a98', 29, '\x7df0dbfa10e3dcd0c02ac7929c22a1e157c1ed1b42bb7d7e77a65bb39ba4dde9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 104, '2026-12-30T10:25:01.735061Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01883f81c64f89b6c210bda471e60c630ed97eeda94e1d8ff9e597a65d20e594e4dcb983fec925403da04fce57f413217e298a92a3a3c4c46754ce0626abc93ef6', NULL, 200, 1, false, '\x6a713971d84d6a98', 30, '\xd25c85318726b289cefca7c21a89628112dd3858e5f33fef540e1cdb7ae8371d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 106, '2026-12-30T10:25:01.750453Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01abdf67348419b7a4201bd23f9fe0a607e0c2458fe0d92ad20517d22545b525edc75b0f0d398eb43604603fea3b01a33351ab9facccd7b5a01bcf0278d520be2e', 'fc5ddd5c49bd5228ad86599e1959b0c9', 200, 1, false, '\x6a713971d84d6a98', 31, '\xf48b6fbcd2f9c6340dee6bf057e72d20340ab824c58ebf4a5958b048365a2190', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 108, '2026-12-30T10:25:01.770852Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x01ca3248f4509cc7d588c667fe9f800650b52a442d73472ad8bb8b7773c57433cfbffe876b28f6bfefa9856d8efd6063bd12a0cc49e6624a7c55e79d5dc36dddc6', NULL, 200, 1, false, '\x6a713971d84d6a98', 32, '\x2d64e6ad68deaaff9d21719ce5a2cfbde194af7f3652c11896fb2e6b4575f4dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 110, '2026-12-30T10:25:01.7857Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x018040b50062d261d37f732a95581460804a9b5895d802cf12af2feeebbacf8b9b9250747467b83b4e9a0fd0bc39cb62ff1a11528522722b32b504333bbb6400c9', '676ceaaa150cbd7e1903ea49ae4ac182', 200, 1, false, '\x6a713971d84d6a98', 33, '\x4c5723b2d1ca3fdc3b0ff07012549f05f379aabbd3b6c6c6b13be244f006e67f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 112, '2026-12-30T10:25:01.804104Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x073d715abc2e185cb8363f012d1d219b52f2addbe5e372b743cab78dafb9fcbb', '\x01a63856ad80a9f52970d76954f1a9e574b0db2b0b45bf7de3bc5c376a758634239c5c20e4f069596cb60569ef49fd675e6cf390c26983d18b53506a0c53050a06', NULL, 200, 1, false, '\x6a713971d84d6a98', 34, '\x3cd3a6b41a9895452898c39aaa3f8421e6d805e4084c92f1e678743e6bd17038', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 114, '2026-12-30T10:25:01.820327Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x073d715abc2e185cb8363f012d1d219b52f2addbe5e372b743cab78dafb9fcbb', '\x01930cf0f56a24a1ba526dce176507642a4f24715bd141f62bbbffb62f03b5eb1f66ccc37cb49127af439e1a4834c2ef97baf5bdaaa05dc1249eab7c1957fa4e33', '5395a4c386e44707723667339ec75e71', 200, 1, false, '\x6a713971d84d6a98', 35, '\x4ac1e0c0c933f2638a34459c7b02b1023868514c736c747b8770dda053b7dc44', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 116, '2026-12-30T10:25:01.836531Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x51ff98cc5c640251959531532e600fbd81c01a15704201aaae1a6de62a5e5f2e', '\x01ad42e8a5057427c3123c8708f63861a56ca20a4bf388b0cfdf192767d3d939166a4b21cc613d0269dece2c4888c05ae3b4d9f1da014c20249166527588b58d14', NULL, 200, 1, false, '\x6a713971d84d6a98', 36, '\xec8e996e8b44030b5b7e516a740d3eb3d08044baf412c54ec8176d7edaa06a7e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 118, '2026-12-30T10:25:01.88113Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x51ff98cc5c640251959531532e600fbd81c01a15704201aaae1a6de62a5e5f2e', '\x0149b3588fc8429268b0f1c489cf23839eb39b45da256e7e59f3a4e6a8f009ddc908a20c44d5c64d7e5310b776651b9c091e8c4b3997c57cff307889ad3cdc5225', 'f37db1cd2f2cfa9e137b44eb9553efbc', 200, 1, false, '\x6a713971d84d6a98', 37, '\xb0ff429366f40ece68444acca97a4871fb98ccb06f1f96b09cb4a8f11209e785', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 120, '2026-12-30T10:25:01.900973Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xd0e61fe0b8c06fded23442048a570fa97775bd1bb90a4098f8b19ec03e459c42', '\x017a58602dfaa7ee7be16ed7eff3edbdaed539761b854cb36a34867262b05f584c1275a13655a657029eedb93b474f27568e4afa600d718f83634c77affa327d8d', NULL, 200, 1, false, '\x6a713971d84d6a98', 38, '\x065225a36272844b876f0dca7da2b086ee42030a1c4f4cb9d712be7e4ef37ea3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 122, '2026-12-30T10:25:01.915052Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xd0e61fe0b8c06fded23442048a570fa97775bd1bb90a4098f8b19ec03e459c42', '\x010478553a448e9b3255c49234180b9c817d07e77351d6c2947ce101635e3f0adb70794d8409607b20b231db7b447694a95ff4036ba7fada79b7c3c76a69a09c41', 'e62cbc6e7090b5b78843d7ec87365dac', 200, 1, false, '\x6a713971d84d6a98', 39, '\x627b9c4b623046d5f75170819d1dbf232e4ef0c515040a1c2c6162b721a395ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 124, '2026-12-30T10:25:01.936187Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xc088d47797ebd76c8838558aaf8ae38504cd4efa6669e0881207c5b58618b665', '\x01c80c613a9fc7a2902052a8b8a8febb908f05bf99f11bbc761f961b9a1dc2a27974cf88facd26704995315d978e415bece9893112c8b39afb8826f86a8487eb13', NULL, 200, 1, false, '\x6a713971d84d6a98', 40, '\xb42c9c8691e50ae4d0d7348aaaac12eae59abc8257fb628130115e84d089e864', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 126, '2026-12-30T10:25:01.956508Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xc088d47797ebd76c8838558aaf8ae38504cd4efa6669e0881207c5b58618b665', '\x01237a67a0d9362c24a5bac6c394744bae9d0129fddc661bc1e25d22131ab27a84f122d3d673e80ec71e1921b7da74379de618a8869f72aa83c51462ac31aeb6a7', 'a2bd03a319dc469e1dcfbd428b8c38db', 200, 1, false, '\x6a713971d84d6a98', 41, '\x95669ca96826182d0c8599c0124bc5ada51cf631458503c34afc8274a1def490', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 128, '2026-12-30T10:25:01.976904Z', '305ad9c58ccd4d39', 'legal_versions', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x01599f48d5d2e86e3b10d3119e23eb8f59ef94c7b4e65f086a1caeca56574561c50546150eb926c698b064ecd3d9cd6ab9d8f0de2ddb620d2f6804719c936b3978', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 21, '\x4fff0258ad9b687a9bedc88f94ad083ae618fb0bd7020058942c7a91cdf9aa8d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 130, '2026-12-30T10:25:01.989618Z', '305ad9c58ccd4d39', 'legal_read', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x017f7924b0a7a88866beaf42927ec6e465e396dee9010815f3e6634e3bb2a2e63a67df7a74982f146bb2be74200df802de01049d2f93519f0fc4107aa81308e4d5', '13063fa03bb56db5911611caada3a5cf', 200, 1, false, '\x09c9ca11109bd3f2', 22, '\x191a930ade7408532008a06e3b0def6e9dc9808c7278ccd8e73dd1b32ff48221', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 132, '2026-12-30T10:25:02.017976Z', '305ad9c58ccd4d39', 'legal_versions', '\x111ff708eb40a847cf2132a6ff30fa9f48d93e4aad2ebdf44c26ddb95d1a274c', '\x01fa39b2a472f22bdb2cb9bbd23f4bdc30d57ccc307c49a8845e93bca1be2a5a948be1468b09262791198eb53aeea53a710cd6cb8a0fcbbac4039cc3e9f4099a86', NULL, 410, 1, false, '\x09c9ca11109bd3f2', 23, '\xe627c4a9cf79595a4a7d60e200336d2ff6f00fa3b3289bfbf556c16f139f587c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 134, '2026-12-30T10:25:02.030489Z', '305ad9c58ccd4d39', 'legal_versions', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x013ebca3bc86c96090f01f4e1761d6d93ccb187bf9f6b81ad5891a137a98b1edcb01f727ac93ed36635e0a1f58a73f1a2525b6bee5038a3c5c578969038cdce1b7', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 24, '\x4075fed4b14a3bf8ea88acd81d10c8bace9567446857794749441e317626aa56', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 136, '2026-12-30T10:25:02.04168Z', '305ad9c58ccd4d39', 'legal_read', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x017632dbe833799e75253060462235185c082d697013973e68fafc20d3a480c154592bfcf72a5328ed77c2115664575c625cbcbb9ed19b2299a982de28042ee4f4', '0fb3815e5b31a8e9385d0102172acbf8', 200, 1, false, '\x09c9ca11109bd3f2', 25, '\xee27f956326ff8689d835990f8cb28813a809b63f35d70b202d75fbebc15a7bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 138, '2026-12-30T10:25:02.061015Z', '305ad9c58ccd4d39', 'legal_versions', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x01c4096301d86f3329291636e1a1e826823cf4a9748146b59e083dbe88f5fa82681efb9e6a24191e294de3786bc3294408234ece1bd0088b47ba77d19927c01dcd', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 26, '\x6b2a4e942989e6445d69d1860cdd176784f68fdefeb46e25dca3f5766cf3c9d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 140, '2026-12-30T10:25:02.078914Z', '305ad9c58ccd4d39', 'legal_read', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x0191ef413bfe756d5a70fc2322c78dad9d8f50b44fc291d18c86e05cac4efd5af8ea8b6a8f5600afeef7bf331434e6b3e851e306283f6871d6757612d24116751e', '7e083261c924bf9e8ca3ac877e7419d0', 200, 1, false, '\x09c9ca11109bd3f2', 27, '\xa5ec0f7a390a09fd7da42ae42e9364c6d01aa72e6ba36417d6b3be5ba5d793a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 142, '2026-12-30T10:25:02.099423Z', '305ad9c58ccd4d39', 'legal_read', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x01144ffc0c727178c199699c2afd4c5defdb62aa5d612493529d919dea9c3db569437f3d0bdcf144aed57bf203b09d4834a9a3f4295ebf19ef6c5ec13eb470775c', '6c3c502f4cabcac0fcfcd89f8bef4af7', 200, 1, false, '\x09c9ca11109bd3f2', 28, '\x4991ce8037cc27088a85eb62662cc7557b5bad57d808733fd65e5dd4ca908663', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 144, '2026-12-30T10:25:02.124558Z', '305ad9c58ccd4d39', 'legal_versions', '\xb243c8dfdb7133af17836fe8d5e27f8449204ade9204ed40e741db69e04b9ff6', '\x011994bc3ea2907178792c48163e10860f06988495a81d7e4226c2352a9e96065d99d858db76496f5795eabbf568063d09929646d3e00e88c67db8c706a88632fa', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 29, '\xce55a1e019797081f8e41f1dd17b68b1abac9df4bd6e9692a9daef649f65a72b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 146, '2026-12-30T10:25:02.136818Z', '305ad9c58ccd4d39', 'legal_read', '\xb243c8dfdb7133af17836fe8d5e27f8449204ade9204ed40e741db69e04b9ff6', '\x01d0b1518e3161f8877e5035d638597f590592f090ab6465e62398afc3eb044c709ba30a003a59fcce65f1d54734d631c008d0f420ddbf2f44e3e620338102dbef', '1f321f58593ee56db2dadf7d68590e77', 200, 1, false, '\x09c9ca11109bd3f2', 30, '\xae3db709b63f318f57fc9f635afebb600a9b39e81427da612897440cf14cb9b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 148, '2026-12-30T10:25:02.155588Z', '305ad9c58ccd4d39', 'legal_versions', '\xb4856ae1cc4a22a315090ade89da475173d38cba7610ceb8476a69ca4e370c14', '\x01180703a73e5194a53db96ee390d38d7c7253fca2b8b1c0b043d68299f3cff8ec6deaa90c161536d7e20548a4281b91bc3a0f29fa70375e216066eb1c2534771c', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 31, '\xd2c2454a9cb9bf7e68abb0ee9be010111ca58bf5a0e49a2ec74acde1fe3aaae8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 150, '2026-12-30T10:25:02.16905Z', '305ad9c58ccd4d39', 'legal_read', '\xb4856ae1cc4a22a315090ade89da475173d38cba7610ceb8476a69ca4e370c14', '\x0198bf9fa21736a0e25ddf43df893134d1cd39f7371c4cb788a0f0961d84fef4699f0d521453e17e869c12db1beda48c54827a4608aba0118e9f9fd5e503671c90', '706fd31b6160d715142d499c80c09e40', 200, 1, false, '\x09c9ca11109bd3f2', 32, '\x65c8bf70ba2c3e2f888591481dbc2715339f1ba1e1704c39a81e53d30f27fbae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 152, '2026-12-30T10:25:02.185264Z', '305ad9c58ccd4d39', 'legal_versions', '\x30c3fa597031dc4c2a56b49712fbcd95c22dac80908518493674da1f213919fc', '\x016876fa742ab15a5021a1d48dbc6576d1d9a11d383b514089ff8b7b6aa7ab1ed8fdc07fb76b19ddc9d52181cb033ce08018486824d5a67715cc437e25e4f82a0c', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 33, '\xea767821ea4092bdc1180af7a01cd07f1f7c76abda23b09fe24c59ec74684e65', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 154, '2026-12-30T10:25:02.200623Z', '305ad9c58ccd4d39', 'legal_read', '\x30c3fa597031dc4c2a56b49712fbcd95c22dac80908518493674da1f213919fc', '\x013472b08fee77b3ac0cf436282278799ad42c0cd154a9e2eec05b92db98c88a4f3150b117fea89093a46a7b04e6777fa37fe7d0848db73a9d5c8cedc6fc87f2ad', '3d538f619f035fa9304a303727331692', 200, 1, false, '\x09c9ca11109bd3f2', 34, '\xdf33402341691b929b87161379d51064aea83041dc280830cbe56c9e303552a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 156, '2026-12-30T10:25:02.219387Z', '305ad9c58ccd4d39', 'legal_versions', '\x73ba1e3aab7fb5ef315122a0b98c510200432e37368f651ed5a7f71981fdbc09', '\x018a3dd11f17ac391e4677ceaeb9d7df34f99ef2c9de2e582790081080ee8290961f74fdbe9f6cd7d888f96df7a1e1f6cf8c28f7bcdfe9b43b7e8ad7312bf0b2fc', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 35, '\x5273d38042e0d9888850fac00e2de642bdf72d1dee4930cf57f0531bdafd908a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 158, '2026-12-30T10:25:02.233884Z', '305ad9c58ccd4d39', 'legal_read', '\x73ba1e3aab7fb5ef315122a0b98c510200432e37368f651ed5a7f71981fdbc09', '\x01d76d923ef386f328d7876bfca127106956ef165ceff6616a1b3e9a25e275c3de0ec79cabd68cc62fee9bf3f2b7abe4955019cdd747c8ba2f827d858992c3ed31', '056a2ed4335b340f81a5889a95706843', 200, 1, false, '\x09c9ca11109bd3f2', 36, '\x67ce730956505ba34cf85dd984dfa06bcb93bc2ba584dca0a92bc91f3839675b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 160, '2026-12-30T10:25:02.24927Z', '305ad9c58ccd4d39', 'legal_versions', '\x36e7731283af9e7d00919cd53835f6afd906afd25d7027261e4802f9159e9e01', '\x0131c988175f1b91e652fec7724630875eba1ef1ae5236edd8b302dd01a08cb4a7560bcd5fb240d0826d77444a7ad8e5383d12be1c079b852f7401d7ddaf5fdd80', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 37, '\x9b1182a85cc84c2102237a3a7626487ccb6f650b9abaa50d352ff00492526575', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 162, '2026-12-30T10:25:02.263542Z', '305ad9c58ccd4d39', 'legal_read', '\x36e7731283af9e7d00919cd53835f6afd906afd25d7027261e4802f9159e9e01', '\x0151ec798127b0bcf62799cec11fb17fc1a4261277775087efecbd2b7742c995c6250b6060cab4375a948b34f75448ece61a5aa9ef5bb1076dfe1e5cec95c1885a', '083aa8032c80e55a091b375ddbe1aaff', 200, 1, false, '\x09c9ca11109bd3f2', 38, '\x858d91a3f06cd19b5b0efd7ec2b4a36ea4fc0ee48b78727f4223f5fdcf5bc4ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 164, '2026-12-30T10:25:02.280912Z', '305ad9c58ccd4d39', 'legal_versions', '\xaafe7632e09b4ad81d0197e320f60c2c92b9e60c7f1c029c03c341c4ed677c6f', '\x01f931b5313ebe6d07be24c928d5257f330892b93f98a1b6459c0d74598eb3f965d499fa8b5d2be6b4c6bcf858561a5f28d8b7952150ae173b3d6d3edb63969ac3', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 39, '\x17ea8ad085190049d05f6c24af5489fd3c42da4bce413b929d8326fdc11ce429', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 166, '2026-12-30T10:25:02.298903Z', '305ad9c58ccd4d39', 'legal_read', '\xaafe7632e09b4ad81d0197e320f60c2c92b9e60c7f1c029c03c341c4ed677c6f', '\x0117274e4ac9d00b4194a29e2987473f66f74dfc761b1018c8a8c9629f674cf8004eb63e9a31ad7f51c8a10506e0eb637f31e7f90eb3deff4bbb55331dcd71af1a', 'b5021b5b05b7328c44b9ebbaa36ee2b2', 200, 1, false, '\x09c9ca11109bd3f2', 40, '\x717e7e72c0d5cd26518c525ff2276505ebafeb31b59f4375dc123dfd7d36e998', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 168, '2026-12-30T10:25:06.017572Z', 'f1f7a11a9c2fdc34', 'create', '\x649dc6a8a20a03ba4fb065e77c3ab419cc74a072f702848f6ca1e8ad974f9502', '\x01bedf0fb99c3ac573d46eb2ab455c5e137d4c33cc766f3f0a971350a991a633cbaa8632e43ff4ee9e925fb6c4b7689c3681a769fcae5d7b273dc2e09c403e95d0', '5bffa62f810519b0eb79058c812f4d85', 201, 1, false, '\x6a713971d84d6a98', 42, '\x76004d0d43f0727bb54e360d2b73ec036220592df1d4dff9bce9da991ff1b97b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 170, '2026-12-30T10:25:06.050208Z', 'f1f7a11a9c2fdc34', 'create', '\x625bbe90660d0a664e4dccd5aa744a835f2c2df57f1704a4d641fb35bb399f6f', '\x011cd5ee0ba73b07544bf23485588014367e4193a747a09fa40fa88775f4189d45c47463d9140ec37a0f925369cfcd5909a6b7e43bbe85a7a0e3f148990916ff42', '9448a560f01760509d6b9b11d9d8a031', 201, 1, false, '\x6a713971d84d6a98', 43, '\x2ffbc4a8d1a8280e47ccdfab82e728737e65db99558f55a940b72ba1dae41aeb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 172, '2026-12-30T10:25:06.081658Z', '305ad9c58ccd4d39', 'create', '\xc005bef932f07787696916ee78a6a8d95b6001722fbe53ec9059f126f22247a9', '\x0192357830602e7d6e3558d72deb59d49da44b6c5b005589659a60406b1e52ed30426ff51d74c5a3d02550957321c218de667f0435e09090b8248b5b31b4f5e447', '9496b9e424032ad5d97fb18666c6c756', 201, 1, false, '\x09c9ca11109bd3f2', 41, '\x3d2a803ded9924d1cab3da76bd3145233d2d2deb831751ca925681f75ca2a3ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 174, '2026-12-30T10:25:06.118835Z', '305ad9c58ccd4d39', 'create', '\xc4ebea834593008f90e2cf45103a98b5a2a59b4546b3d617d54968564e15d63e', '\x0101d29e21a1c08f6416db75305552655aa5f87de1d943377a52f703e7c57d0b4f02f4555be282148319816545674d7b743fa0b9cd74f9bd3c827bfa53d1404ce0', '417cb7fa4de8562dadb5b9b76b7d06e9', 201, 1, false, '\x09c9ca11109bd3f2', 42, '\xf2bb5fd5e5222515c03b17f9933ef28d1fda1594dada8a4434e800af7979c217', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 176, '2026-12-30T10:25:06.137161Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01fcb5d35e3df578a1b26d550935e847cf86c945f4adef295662ce9fd48767a9f5714235ce0c10bc541c4ae3f874a2f3b9f5505cf80e929e97c51dad4abd75a6d7', NULL, 200, 1, false, '\x6a713971d84d6a98', 44, '\x401bc955aff1a75f8e3b364cea65e35ec25b03102f1998ecd441cb1d28d8e86c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 178, '2026-12-30T10:25:06.163125Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x011563ce66d90ffc3e07634c7c3dbac07ffb9c7783c2edb22c5d1f48e7e3e568daf3b8d5f1285cc30b23e24688723f946acc8e1b0f991b74ea0e6bd41db7983149', '8b9497b03609660fc8cd9463b2b9d8e2', 200, 1, false, '\x6a713971d84d6a98', 45, '\x0bcc539cbb1911b7324259dfdaffe390f212337ebb4ff718da55157b5537424e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 180, '2026-12-30T10:25:06.181495Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xe9f60a62acb0443033c472a7ec72d87aee5ee414a7685e5af5887020be0f13e3', '\x01e4b25df10e2ccd1d9651f4fed5080f5380c0c79ef63700094cee0951d1e5ba1bdcd499d192a5185f9c250f9dbfb8fe1aedd3a4f80f163880bb82b82a9e7d0892', '37fd236dd98ed51f1fcb22d8c7aad1bf', 200, 1, false, '\x6a713971d84d6a98', 46, '\xad722d47b790764b71f28df5b3e89b3939c8d27d6a0ceaef369f353353eba1f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 182, '2026-12-30T10:25:06.195888Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x01b8b91f779e90cedfee97330b7a91ef874f5301351a6072bb9fa632dd35a5396a8f4e5a34f70ccdee9dcdc6b42e92ee29c082100e13b401231bba982f5460aee2', NULL, 200, 1, false, '\x6a713971d84d6a98', 47, '\xd6c16c91e003f5d863e03f6610bd1cd3feb0d803881b587cdd0cc6e908979fef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 184, '2026-12-30T10:25:06.210602Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x01ddbc8e0bff92daf4ff39d3414cac59e5360eedea9b40ab9858d493689b32234f55d6b930df0f5f6b3ae149fbce7a58891c50aecf78d9d019589eeff52a59abe7', '925c014ff85feddd4bb96e19da263a58', 200, 1, false, '\x6a713971d84d6a98', 48, '\x2b8f69fecf97ca0ec9f640076cad88ee796e6a831be0cb0b7c89be0a58f54ea8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 186, '2026-12-30T10:25:06.229787Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x3753de6b2d24c9b3c9d50eea7658b745a55a07f76772b2c24f20331fe3ceae40', '\x01f2e5d2738693661d271b73f59dacaa72c00f7eb01a083d10a7542b2ae21bad601cdc54c7f6bb05ff06b7169b7d03d2f3e85a6b57b0ad237fe7ebd5951387a624', '8dc7a893ea7d006a7f832804322268cf', 200, 1, false, '\x6a713971d84d6a98', 49, '\x7ca2deefa87f6e56f05894f1a4745723530e3ead64bdd0dad839de237c4d2778', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 188, '2026-12-30T10:25:06.250063Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x0151ba0a508e792528df1399ef8ec14561c59d6e7b6a85e0a08f1b21650210db0bd4ec3377b6dd0de87adac6ff2956a9e588fa0c772af9a78cb4c29f8689e151b6', NULL, 200, 1, false, '\x6a713971d84d6a98', 50, '\xf7fbf8ee7e4a694a195af3e59aed6a56e36d0c89909e4659d2c35aab1a58fb41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 190, '2026-12-30T10:25:06.261464Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x444460a4811a5656c2e41932e990af2ae500410d3b9c42874f9aab909c0ccc74', '\x015694b829c4cbd615f0022c6b727e15d2c47ce53dadbb7516fbabef30d616c85b306690185963839a7736f2a30d3428806b25897a6f6226952bc842c413ba853b', '6fb5acf66f7ee67fad527c4ad5cb9c29', 200, 1, false, '\x6a713971d84d6a98', 51, '\x60acea2be838a84fc3bc57172f5082b2d66cc9c808c2e5e569accd9049d036cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 192, '2026-12-30T10:25:06.278014Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x01778a4aed47ba91c37932d61a106010aa9d95262fdf6ecf4d09ad83f729d65f093be9198ebc7dc62b2f323a027793669a3a4f2a74f1e887485993d25e19a284f3', NULL, 200, 1, false, '\x6a713971d84d6a98', 52, '\x99980b9522e9ae5db1e795d502ff474bd6d4248e10ed7dc159a2a9ce43e480b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 194, '2026-12-30T10:25:06.310938Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x1832ea2a655caf8a8ec2e3a51710e85c0c97bdeb4f2e94f48bf7adb8cb198e08', '\x01e12ccea2e62a641ff4c3f751ff8556a0e6cec56f2e384ff11a7e719281d6e425f61bcd2e3b3578b21be852ba007fbd20eccde5ad056a23c53c90177bf7309dee', '390e4ee4b9123b245f61c58496ebfb98', 200, 1, false, '\x6a713971d84d6a98', 53, '\xc3dd5a200af4add1be204b70b345dc8bbcb98b0030c2ac90dcf2eaf4d929ed8e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 196, '2026-12-30T10:25:06.337663Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01c82d204e2ebc2fd10a42663aac72d1faeee2fcb6fb3ea100c07515a9dfebe1e1c090e36d284995a7e7389c36db1aef512274ed45c6166509958fb2090cefb638', NULL, 200, 1, false, '\x6a713971d84d6a98', 54, '\x9830be7ad51c3dcabd21aa54a39e0cd7a4bcf3e9305815c263aca1cdd6a8fefe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 198, '2026-12-30T10:25:06.370579Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x7e6c55defa83b0e5661f5705552748c544faead89eb4642d0d2130c76f61007b', '\x01f77b9025533d15c6c090c3aa4c50a294c1697eaffb9a32801f5e7af1346d78394aa4b9c5997d28e997200d13d4d7621571e8c1562ee0f85341962672af82b5a0', 'fc5ddd5c49bd5228ad86599e1959b0c9', 200, 1, false, '\x6a713971d84d6a98', 55, '\xdc27befb14697ce9fc666d631f1b0c7e6a68afa46a6d2299b3683083e41e414f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 200, '2026-12-30T10:25:06.397163Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x01160916b6c649bfe770fab837b416c8cb8257b46f0f8eae791e25eebea2005a344eab0049bbbd36a8034cbe5c08995017d9a230e82b7c007137aede0b620498e2', NULL, 200, 1, false, '\x6a713971d84d6a98', 56, '\x0cbac9ee5b254025d6e9a8b83d70fd185dcf8acf4a51326b30079799d2ae4f8f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 202, '2026-12-30T10:25:06.414795Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x9791138bf44a78b481a0992afb5909f8dc0a4b0c3f09284b01d39306e1e22f0f', '\x01ecfbe9ae0c950ada1a3ecddcdcf15df8110e06605f8fddce171e260ec3c1e0dc5e6fca375532146742b973e7b70ecc1455ac8238b92a71118bdd9b8bbce2ac66', '676ceaaa150cbd7e1903ea49ae4ac182', 200, 1, false, '\x6a713971d84d6a98', 57, '\x37a8cf54c66b975b93f97c408dfaba0440a600209af456826cbb2000d3f4080e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 204, '2026-12-30T10:25:06.439811Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x073d715abc2e185cb8363f012d1d219b52f2addbe5e372b743cab78dafb9fcbb', '\x01581be66238ff1c3d12dff86768bea7c0cdce996d5ec45834901055c9d877386e7f8600552c0f1708b472d0a6a8b4734c97b950183d76c2dc794edf1a6d6c3bc4', NULL, 200, 1, false, '\x6a713971d84d6a98', 58, '\x3d5eba36a30a194c0ce16721055cfab348801396cb9e4dadf9efb094adf0634e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 206, '2026-12-30T10:25:06.458921Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x073d715abc2e185cb8363f012d1d219b52f2addbe5e372b743cab78dafb9fcbb', '\x01b60455abc53c536f4c3cbb56cca14ce84ba1030542c661a760894fa96479d5bbbe066e3bac748dfbd5b11ec039af9899bebeaa6836cab6e68ed0729307fc8799', '5395a4c386e44707723667339ec75e71', 200, 1, false, '\x6a713971d84d6a98', 59, '\x8c1954c222df8ff73e01f8e6f3930a09be3da19a2b1329024829702ffb34c84e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 208, '2026-12-30T10:25:06.476696Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x51ff98cc5c640251959531532e600fbd81c01a15704201aaae1a6de62a5e5f2e', '\x01fabcfbeb08ac54be02c75a2704f8bd66b87729341732c644ed2f99a8c1f52186fbb35a9072ed4333dfc5997952d063069e9c63ad95a2f6e1e29629cf121fbfe1', NULL, 200, 1, false, '\x6a713971d84d6a98', 60, '\xd296cc149472da627dd44da86f7fb08d32fdd81d43a88a18fb79b744cb08a511', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 210, '2026-12-30T10:25:06.489306Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x51ff98cc5c640251959531532e600fbd81c01a15704201aaae1a6de62a5e5f2e', '\x018e4d1e77603b709cac8bffe5b1be4fb562fa53ac1de5e4b934fe1d62b169f668a38427d87a1aae38c98d708c2453c90edd2b85600c73d52fc83ad88368c2ec00', 'f37db1cd2f2cfa9e137b44eb9553efbc', 200, 1, false, '\x6a713971d84d6a98', 61, '\xeaea10c80851419d38df8384f6298b1e6edcf70a66c33553cae9bfaf83b54323', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 212, '2026-12-30T10:25:06.507996Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xd0e61fe0b8c06fded23442048a570fa97775bd1bb90a4098f8b19ec03e459c42', '\x012f4264a7f7d4d94a5210c9957998ac72c97e6894d71dd1a54b9817ac1bc21ddbb76bc34551ea2c29ada5d896435349f9be72ccb5738fd66f6283104b5a386328', NULL, 200, 1, false, '\x6a713971d84d6a98', 62, '\x670351dd89ee4a9d7adae04b0261bdde73cc0dbc00d56f144d22dc437c9caf11', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 214, '2026-12-30T10:25:06.51951Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xd0e61fe0b8c06fded23442048a570fa97775bd1bb90a4098f8b19ec03e459c42', '\x01556c64bb1f3d66c5c1b4211c9050682850e5ecf8d6331114a144017995f2e1b0fed4e86e7b6a74a4d2f01e17bc76854280caefb66865f057ae1775438cc21622', 'e62cbc6e7090b5b78843d7ec87365dac', 200, 1, false, '\x6a713971d84d6a98', 63, '\x4fa4a97cde593a5ddcefe79eccc025488cd4b26156513316aa8921ee26f24e80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 216, '2026-12-30T10:25:06.534164Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\xc088d47797ebd76c8838558aaf8ae38504cd4efa6669e0881207c5b58618b665', '\x010ca06a6f27186ab8fa6304648641813743cdcbab75e575d39efd8790d09ed8b3f718ed027c629b54ad062a5f602c0a64cd401989ef88a74a6d8e57b9604079a6', NULL, 200, 1, false, '\x6a713971d84d6a98', 64, '\x9470fa27d22852f643876c00307f7a0311060105fffb63cdc4fa28186789482b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 218, '2026-12-30T10:25:06.545274Z', 'f1f7a11a9c2fdc34', 'legal_read', '\xc088d47797ebd76c8838558aaf8ae38504cd4efa6669e0881207c5b58618b665', '\x01efbca108ef4accdef3f12b22752ec67c4b567eb46f9cf294612d09d799dad597ef0cdbf6f0e9fcc9186c65ba485a44f5d988ee398e4afd06bcba5efe5dbf06ca', 'a2bd03a319dc469e1dcfbd428b8c38db', 200, 1, false, '\x6a713971d84d6a98', 65, '\x660d94b1f4a9312c269bac44d787b2948be33da0ef528c5859456048ee4c0de9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 220, '2026-12-30T10:25:06.557914Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x649dc6a8a20a03ba4fb065e77c3ab419cc74a072f702848f6ca1e8ad974f9502', '\x01501239e510b43b3f98ea0277d4ad51d36908c64484e003de47504d53b906b5a3aa1bde313205f477c41897e8bae55e9cb0979a4850942434470880b71a42462b', NULL, 200, 1, false, '\x6a713971d84d6a98', 66, '\x3396f23bb3371ba62a44d1f99a3eb48ac0e4fd5c3f1632aaeeaf3758afafff41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 222, '2026-12-30T10:25:06.569869Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x649dc6a8a20a03ba4fb065e77c3ab419cc74a072f702848f6ca1e8ad974f9502', '\x017982bc31c3943acf2b4cd4d64bdc97fc59f8b40215fd022f264d58e926f6e99a07a38e0346cc025818924480e182c4de446ecfc21cf4bbac42411c11f41ed092', '5bffa62f810519b0eb79058c812f4d85', 200, 1, false, '\x6a713971d84d6a98', 67, '\xadc2c95ff1516fb2b67aba4b1bb95d1f82ffe121857e0ab27eefd3c82a521eb1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 224, '2026-12-30T10:25:06.58521Z', 'f1f7a11a9c2fdc34', 'legal_versions', '\x625bbe90660d0a664e4dccd5aa744a835f2c2df57f1704a4d641fb35bb399f6f', '\x011728a305e5112bc66be189f6cf433ad03db72614677c04da8361e0aae7a52b27589627fda27f2c9e5230ca068ef90a0b0a71adfa9f848a5e0f90c120fa057f2b', NULL, 200, 1, false, '\x6a713971d84d6a98', 68, '\xab8d91cdeb1b3e817938a70523e4aece5e2dab728dc9dfdfa842b3bb8a783c3f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 226, '2026-12-30T10:25:06.598065Z', 'f1f7a11a9c2fdc34', 'legal_read', '\x625bbe90660d0a664e4dccd5aa744a835f2c2df57f1704a4d641fb35bb399f6f', '\x013f6084bf60814694c1d2f72672180ef1f3c799e9656b40ec515256e04c45a8c9afab12fcfabce64fe82e5ca7ac462009f3e0b120160fb351f7be51c1fbc43cf3', '9448a560f01760509d6b9b11d9d8a031', 200, 1, false, '\x6a713971d84d6a98', 69, '\x643e918b152b493c79848a52457f6c3f3d7f2fcc4d5405bfcd24650c481e31f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 228, '2026-12-30T10:25:06.615233Z', '305ad9c58ccd4d39', 'legal_versions', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x016430d76c86078214ced6775b13cb0ec75780ef3dfbb8ea7064152272b8910b6a9d4e3ee4a6fd762ed2144f2e69e686d0f4c823fcee0d3acf2b27149e939e9dbe', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 43, '\x3a2cb4266524a8ca9e377149801dcf50ec6e11cedef054307a61f7f2132c4bb7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 230, '2026-12-30T10:25:06.630372Z', '305ad9c58ccd4d39', 'legal_read', '\x7bffdaad6f43c30167a10c18f17a62f3a42591fa70c8234bbfddf1f4f8f12836', '\x01f3e4e00498c40c9c61139b26c4604f369a2c90f001c22a9c8255f98bcff18ac451971d8c9844f247714a5b589c1c8de15471c8968a9f4545e9d2e8ece45793ac', '13063fa03bb56db5911611caada3a5cf', 200, 1, false, '\x09c9ca11109bd3f2', 44, '\x38f09909acb9ae7d2095168eeb743f331e5320833bc699beb62f53d1ae9e1fe8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 232, '2026-12-30T10:25:06.650793Z', '305ad9c58ccd4d39', 'legal_versions', '\x111ff708eb40a847cf2132a6ff30fa9f48d93e4aad2ebdf44c26ddb95d1a274c', '\x01518ea3aec2c4fd1572ef50ede2bd2ae5a72daf310cf73ecc5f6d2f8ab310d0295047584d19e3f7b4b0db1d05d55630e166c216ebf48883a676aa2a102f13611f', NULL, 410, 1, false, '\x09c9ca11109bd3f2', 45, '\x9556168b7aa2047526d049928cca735a26932a12d9368f3abc20ff2735a714ea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 234, '2026-12-30T10:25:06.660791Z', '305ad9c58ccd4d39', 'legal_versions', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x01bc8d58d7a5904ef85956aa310e7fcb1dc2aab4f6821bac44543ad68ea9d850e996166df71e046a30c866121b11bf983df08a9057fd633bf0fc4c83facf86a13a', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 46, '\x5110d46cb9aeaef2ce4048f8f1b66ad70096a292f90c6e444d41d945c964e173', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 236, '2026-12-30T10:25:06.699287Z', '305ad9c58ccd4d39', 'legal_read', '\x9b579af85b800a1f061400df22f87818b69c61eae6f8f5ce9fa86d029fb80b33', '\x015a41096ad38f65b99b79c95c6886d21e8f12f643eb4ec5175b642289a62dd4e9b3f9d45138db98ce1110c1398f5fb310711ef8ebc34d033bc5281a3900eb1579', '0fb3815e5b31a8e9385d0102172acbf8', 200, 1, false, '\x09c9ca11109bd3f2', 47, '\x90b4fac409722c5ee3b3aa3743322a71f9e7853b244f468b7a26f7b9582efc2e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 238, '2026-12-30T10:25:06.725652Z', '305ad9c58ccd4d39', 'legal_versions', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x0162372318cc26c7adb205b589bf75407d741c89faab73ad1166f3bf4f9e005f02167fb05eab1d69c892e5e57e952137aec42ca3262749a9f1413f19d8c9245114', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 48, '\x39e0df1a81577ead14a968dcc72cc76425947cf2cb39d1dc20acef2c5dcde1ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 240, '2026-12-30T10:25:06.751147Z', '305ad9c58ccd4d39', 'legal_read', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x019b89fd162084cfd36148287865874fd7c099033f76222e69cdc8d3e0f85cf109959a047184068b6401a576ae570ba964b6b7c3eb26a35f43c16b780a8c787241', '7e083261c924bf9e8ca3ac877e7419d0', 200, 1, false, '\x09c9ca11109bd3f2', 49, '\xa7e5492d3e4e4c5a422df1fdfaf18cee8ee61a588be497fb35e4be2c072d4b90', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 242, '2026-12-30T10:25:06.776672Z', '305ad9c58ccd4d39', 'legal_read', '\x329dc179adf2bbe429fd6d21e927a86f854ff4953389aff501b927187ebfaabc', '\x01eb1db28156d35f6726799cb6a2e73ab61f88ab91c6a26505497b6767e87bd096b8aa4e5793ab963065cea57e88e9e9858aa8e0b7837f5a90508a318352fea8a2', '6c3c502f4cabcac0fcfcd89f8bef4af7', 200, 1, false, '\x09c9ca11109bd3f2', 50, '\x137c7cbd4601bafae40627fde113858b9e09506e844ae7fea33c373126583516', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 244, '2026-12-30T10:25:06.79407Z', '305ad9c58ccd4d39', 'legal_versions', '\xb243c8dfdb7133af17836fe8d5e27f8449204ade9204ed40e741db69e04b9ff6', '\x0146ff3dd79d69dbc5e79b2c257fe0493e45b67e84bad59a697b69000383e1fddde0667b52cd5886b8d11dd4761d046b4aa5c9b236a56e93e99d081f7a0cf36da7', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 51, '\x02933493d656e46420cc6193297f90233b17c5d96af5f09175a0ad3ce47a0474', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 246, '2026-12-30T10:25:06.805882Z', '305ad9c58ccd4d39', 'legal_read', '\xb243c8dfdb7133af17836fe8d5e27f8449204ade9204ed40e741db69e04b9ff6', '\x01ffd64f82e6ea5ba9533e7cefa6e55d21f3135ec70edd820aac5cdaf84867fdfd7943683baaf50fe5b27be1ea6a2372f51129ffe156b789c68e9b65f7a64a2452', '1f321f58593ee56db2dadf7d68590e77', 200, 1, false, '\x09c9ca11109bd3f2', 52, '\xd6fd575a41c1b3fbce5b5cc78f634f7d280e138a295040d6cc97cf395c8d0639', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 248, '2026-12-30T10:25:06.820876Z', '305ad9c58ccd4d39', 'legal_versions', '\xb4856ae1cc4a22a315090ade89da475173d38cba7610ceb8476a69ca4e370c14', '\x019d81a656ac96d2af27dc60a2614af0caeda3f7e533211cc867c25a92a2e87b7a865290a3577dfae10ffa37035bddfb9347555c5508e7b3a48b5f2bf1654af1e9', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 53, '\xcd9419b03959085ff97c204e66f547eb84bd63ca723b37330bdb99bbf6231a6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 250, '2026-12-30T10:25:06.835597Z', '305ad9c58ccd4d39', 'legal_read', '\xb4856ae1cc4a22a315090ade89da475173d38cba7610ceb8476a69ca4e370c14', '\x0174e4ce6a60e933a1fe29ccd0909ecd1fb999054d6e0ae71e8ac91c97135d831bf976574628422397197e10a0e6ab4bc7b4518b96f284b9d992c5e26cfb9d839b', '706fd31b6160d715142d499c80c09e40', 200, 1, false, '\x09c9ca11109bd3f2', 54, '\x448a8da6293227e0cfd5738f9250e781d5a519c27aebe9d5becea5d82e06fe6c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 252, '2026-12-30T10:25:06.850661Z', '305ad9c58ccd4d39', 'legal_versions', '\x30c3fa597031dc4c2a56b49712fbcd95c22dac80908518493674da1f213919fc', '\x01b3704d44355e791122fd4e24cb28f29214505bc8659f2b503a1b9669ff9a4ff02780eeaf9d2e8a7d1b80e6f78e5ad6f9076a6ecf4f07cdb7a4aa9b9213ddd913', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 55, '\x92cd4362eb2d0b44f4653b7e5b2a81fa86f3b0dbb3cfc89e6b4fe691d1f0bce5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 254, '2026-12-30T10:25:06.864058Z', '305ad9c58ccd4d39', 'legal_read', '\x30c3fa597031dc4c2a56b49712fbcd95c22dac80908518493674da1f213919fc', '\x0140a25de63be62240ea007bdbf45296f5fc77df17e193357fc6b10d281d928b5b49a4517fc12202eeb4cbf4fd5d65862c2970405e03c180866a605d781e165bd7', '3d538f619f035fa9304a303727331692', 200, 1, false, '\x09c9ca11109bd3f2', 56, '\x911bbaf1f8572f3ba43805219e0a0de811a827051cbf13977b06feb590eadab2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 256, '2026-12-30T10:25:06.876577Z', '305ad9c58ccd4d39', 'legal_versions', '\x73ba1e3aab7fb5ef315122a0b98c510200432e37368f651ed5a7f71981fdbc09', '\x01c053d90b005f67966ae6bbfc9746c39a958913239d3ad0f758e49b237dbf6b10c7bf38d3eb4243d407e11546a1b81e7d2fa3e1750d07d26460a1905066e963d4', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 57, '\x81c1ca3ac1288a5dadba4aa53384a00a2fbafe616b726219ca3734dd3ed42c6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 258, '2026-12-30T10:25:06.890513Z', '305ad9c58ccd4d39', 'legal_read', '\x73ba1e3aab7fb5ef315122a0b98c510200432e37368f651ed5a7f71981fdbc09', '\x01b3fc36ef38ab101b0cbb6354b2d847cf2ac0aab7e5a64b25ca13491ea08caab223356690f952dcb72dc1244a2318b11bc9a6d56cecc34fc9e309f065f79518c1', '056a2ed4335b340f81a5889a95706843', 200, 1, false, '\x09c9ca11109bd3f2', 58, '\x5a095dab049b6a8fb268bf5ddd23cbd0f52de790915846e349ab30884417731b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 260, '2026-12-30T10:25:06.912682Z', '305ad9c58ccd4d39', 'legal_versions', '\x36e7731283af9e7d00919cd53835f6afd906afd25d7027261e4802f9159e9e01', '\x011b43669a36f5caa4d2791f5ad518d3d7fd8707aafe0e71538f2989ae5b4c7431f6f20422f66860590afa89782a1b42f45c823f6b0ee9efaf8fe469b1887ebe61', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 59, '\xd974d9a37b8d5d24bce678478390788e829d0e028de437a61db8552ee2297e9e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 262, '2026-12-30T10:25:06.924737Z', '305ad9c58ccd4d39', 'legal_read', '\x36e7731283af9e7d00919cd53835f6afd906afd25d7027261e4802f9159e9e01', '\x01d3a3ca138b79e36b3eaae8e85e3099cd4fa8bbdb2b2d6c51786831e9484abb780b7da028ecd7ee6d1011f50b8c3d4b34400c2fa2600d9f13857bcf1dea10992b', '083aa8032c80e55a091b375ddbe1aaff', 200, 1, false, '\x09c9ca11109bd3f2', 60, '\x50c5570a421c05775c9d9b8b5a05dcbf135ecff0cb4efa86c2ffac336277e55f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 264, '2026-12-30T10:25:06.941706Z', '305ad9c58ccd4d39', 'legal_versions', '\xaafe7632e09b4ad81d0197e320f60c2c92b9e60c7f1c029c03c341c4ed677c6f', '\x01bc49f579a3fdcaba32b81bea4a233b61d09fb623af6ea16c0e42825821681eba5b24a443ce2ae5d05ac4c92e7133f034368a1739f6096956200abd89f08e6e77', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 61, '\x7b180d4b9a273133799a2792254ac1ed710294f0c546a3881751b936db60eb2a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 266, '2026-12-30T10:25:06.951845Z', '305ad9c58ccd4d39', 'legal_read', '\xaafe7632e09b4ad81d0197e320f60c2c92b9e60c7f1c029c03c341c4ed677c6f', '\x01ae0f96ed5e828dd59052b8aa620edf1a4157318f7c9662e8b2028ecfc796e3a87f48bf610624492a2cd3e27926756884039e537453ab519f8bbc8381eb8992b1', 'b5021b5b05b7328c44b9ebbaa36ee2b2', 200, 1, false, '\x09c9ca11109bd3f2', 62, '\xf26fd18b7014f99434c9901c4e30b8dade211a7217da77e6c135c1fabfbefa63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 268, '2026-12-30T10:25:06.967337Z', '305ad9c58ccd4d39', 'legal_versions', '\xc005bef932f07787696916ee78a6a8d95b6001722fbe53ec9059f126f22247a9', '\x0170a52fea4f13f89bdb0f188f349561d7de69e15ff45c66129cc5b015cf379d585439d9fb79ff94f4ac642bc259266f98ea5cad3293c3ac55aa1c42ba9354e4d8', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 63, '\xd6f2de1e49135715e61efa535cebdec7970ba568c1aec906b77a3eb5b455d0ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 270, '2026-12-30T10:25:06.98496Z', '305ad9c58ccd4d39', 'legal_read', '\xc005bef932f07787696916ee78a6a8d95b6001722fbe53ec9059f126f22247a9', '\x012b0884ad33ea9a8d8ce91218f7fddf39a75c2b74e5935f074c94c4a8a57f87bd660dab0c07f2af592425e44237707fdde3136c8c6ee6a4fb42e492d7d47e7150', '9496b9e424032ad5d97fb18666c6c756', 200, 1, false, '\x09c9ca11109bd3f2', 64, '\x2c1dedd1128e780f538d6244aa23712bb06e9d6de527bfa32371148232828948', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 272, '2026-12-30T10:25:06.999729Z', '305ad9c58ccd4d39', 'legal_versions', '\xc4ebea834593008f90e2cf45103a98b5a2a59b4546b3d617d54968564e15d63e', '\x01060cd71eed83f8a012d9104b1f137595114e80ecf080637b6be73d1e90fd284f757f4a997ae7db182c8ac74d0723e05d85e67d5fabe1ec63c825328db571feae', NULL, 200, 1, false, '\x09c9ca11109bd3f2', 65, '\xc77b28b6b566e19eb8d8474aed96e1babad2e02b4b4e4bd17e27e2de906cdbf2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 274, '2026-12-30T10:25:07.010672Z', '305ad9c58ccd4d39', 'legal_read', '\xc4ebea834593008f90e2cf45103a98b5a2a59b4546b3d617d54968564e15d63e', '\x01d85b5294ef8ef0f53178aa0f0c41013d0e45f02f48739fb5b89e8644a9709b93fd1e6a836f9a24003dfc3c1ca320f12b4710501b471289bd8a6452d06ac9218f', '417cb7fa4de8562dadb5b9b76b7d06e9', 200, 1, false, '\x09c9ca11109bd3f2', 66, '\x772698f971ba8bf18e44eb9aa336b536c740b366affcd6cb315ca9380d9e4e75', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xb4199a3621577847b1e6920986f98004', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xda88a969485c75836213c8514cc6e612', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xb4199a3621577847b1e6920986f98004', '\x6a713971d84d6a98', 1, '\x019a974a7bc1a6ca2c55aeb40239e2c0d4ab6263bd522c3415d1d00a0503300885022644bf3a7d4a1743b0ff37c974065bb31b4e40d867ddfacbfbeb00');
INSERT INTO vcon.audit_key VALUES ('\xda88a969485c75836213c8514cc6e612', '\x09c9ca11109bd3f2', 1, '\x01f9fe67eff69ce467853ee0828c1c13ea426f7fbf274deee7cda26c6267afb807abff99a51ba9c8960660ad87ea42847dd66cedbb08aa2794a9d6c877');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xb4199a3621577847b1e6920986f98004', '\x0dd17fe67edbe38f', 128);
INSERT INTO vcon.key_use VALUES ('\xda88a969485c75836213c8514cc6e612', '\x0b80117ce961ca65', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', 2, 1798626305063003000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', 4, 1798626305490080000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xd0ecce2adbf1fa42', 2, 1798626261031398000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xe333c6307121c7aaab87e7b37258fb40', '\xb4199a3621577847b1e6920986f98004', '\x0153b96872a1dad4a645683f0121d1887b653d725c93008ff93cb89dbad9c354e9fc08', 1798626293271873164);
INSERT INTO vcon.membership VALUES ('\xea96fc1b8450227d6ddf63d45c368843', '\xda88a969485c75836213c8514cc6e612', '\x0183811a179d21896744405467e764adbfecd51ab79651674122b0f47f3ca87f8fbbcfa2', 1798626295171471842);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xb4199a3621577847b1e6920986f98004', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', '2026-12-30', 12, 12, 7401, 1798626304689375410, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xda88a969485c75836213c8514cc6e612', '\x59c1460b72ecd09a7e85e2675b650a83', '2026-12-30', 10, 10, 6237, 1798626305168933509, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x718ea793ad6a4bca', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-30 10:24:13.870207+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-30 10:24:13.979538+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-30 10:24:13.988714+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-30 10:24:13.99152+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-30 10:24:13.994763+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-30 10:24:14.003603+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-30 10:24:14.004607+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-30 10:24:14.010812+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-30 10:24:14.014042+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-30 10:24:14.01474+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-30 10:24:14.01599+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-30 10:24:14.02044+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-30 10:24:14.028483+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-30 10:24:14.031369+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-30 10:24:14.034773+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-30 10:24:14.041115+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-30 10:24:14.049207+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-30 10:24:14.05438+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-30 10:24:14.084177+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-30 10:24:14.085022+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-30 10:24:14.085589+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-30 10:24:14.087968+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-30 10:24:14.088833+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'd62bfb9b79c5c07fe0590be8d423c8c1');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xb4199a3621577847b1e6920986f98004', '\xe65cc9d9f8dacb8ca9e17ca3ea38fccd839d5cc84b5dbc1cc9d88b15d9564f55', '\x0141d3513760beeb3230f916a29e25f09e6635b6730962a6231075038976d5b61be0ec83ae', NULL, NULL, 1798626261084381000, '\x0dd17fe67edbe38f', '\x01199955cd3e2cede272bc693bd07496bb46e1fd8061cfeaca8bb0ac5649bf984395fd84a6e58c98f1814dcc086532e20edf1b884e1497e9bd78556ec0', NULL, 1798626261084381000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xda88a969485c75836213c8514cc6e612', '\x0b9b6281526ad6d502a9c8b2422a9761747cfeafdf00db458704077a5501b5d4', '\x01f55c83ce80977c310169d7fab011cd94b2a3c7acc9af17bd6f99a34a487ddd988f84cd92', '\x0131dc90ea26b1cb679cd7cc76e827a0b608d7dad6dd83a1bb99cf66516afc', NULL, 1798626278802475000, '\x0b80117ce961ca65', '\x01fda91f59acd325877d10f2e05e37a011386390fd56d93d96ce5770fbae9a201ecaabfdeecde25da2acd7724b63ac8bdfe8d038f0a47b1b90a1437a19', NULL, 1798626278802475000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xb4199a3621577847b1e6920986f98004', '\xc1c38f56295a90be');
INSERT INTO vcon.tenant_catalog VALUES ('\xda88a969485c75836213c8514cc6e612', '\xe1252586d848db87');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xb4199a3621577847b1e6920986f98004', false);
INSERT INTO vcon.tenant_lock VALUES ('\xda88a969485c75836213c8514cc6e612', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xda88a969485c75836213c8514cc6e612', '\x9ad2c862fa0aa66d62a40368c605dc3333b10544c399bbd3756590150f35f712', '\x01653524df39bafe30c9750f04476ea04a18c431ec75598a438dd8f9e28f0c97255bdbcebd18fd265c4966c820', 1798626298619754000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xe333c6307121c7aaab87e7b37258fb40', '\x0165cad0b6c0cda589c12d0dc477e1b50fcb06237832d48c2ec6a5173e3d866ed27c0281d45edc53021f93', NULL, NULL, 1798626289470018462, NULL);
INSERT INTO vcon.user_account VALUES ('\xea96fc1b8450227d6ddf63d45c368843', '\x0197fdd42e39bdf09dfcee87b7311686b7c42be6ed8faf7f6e92a499a763248ac2467082c2f883abf7f8a529', '\x0084b194d5bccac4c6e08155851d4b0e872a40ce1dffdcaab0555a144e8da781', '\x0160a4242425f5326b5286466219e8adf6f95cbf031c8b7f3506ab8c6a99d8557b1b3730cae0c9d2fed527a3d65f134e716d9d5b9cb380ef92c2648f49ac017f', 1798626291163690192, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x602c9f6ffade5abe87db109485db70e8bc3295bd289675167991c06eec8708bc', '\x0123197dfc3f6d3a97950fc3616fc59e07d40ebc345e8032616b6f1d829e22cdf7a729c26c03b6a1b746c50537', '\x5395a4c386e44707723667339ec75e71', NULL, 0, 1798626297993746000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x10d9f34d7901453339ec338aafdff616910a0cf9c013ed49805fc8841f3379c1', '\x0117b6a41ef29c8d20cdf44cf89f8451690ee73cd2dbc2619710b1e57b4064c8d5802a98419daf70988e9822a3', '\xf37db1cd2f2cfa9e137b44eb9553efbc', NULL, 0, 1798626298031635000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x1067190f3034ed475f6c59a319fb52967cc687f3d7d09ddf48939978babfeac9', '\x01d239fb1a274f188f716bbee4837ebeff725556590d9646d983f714f416f1c083f50a9451a33b8c345742c51c', '\xe62cbc6e7090b5b78843d7ec87365dac', NULL, 0, 1798626298060804000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x69a85e8f012c8a8467bea22efac71119b41414ae9d5ef30ccd76ef3beb8ac07c', '\x01efdfbfd5e82d9db3aaa7f92d9b77f9593e6f60671a8ef5cb931d2295210f770e1b01e95ec27a8fb9936b1cb5', '\xa2bd03a319dc469e1dcfbd428b8c38db', NULL, 0, 1798626298090448000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\xfebb4a3cd518026226cbc353c5b4f34ea3d59b67e7cdb4ad0745f5983875621f', '\x018f0d62555613c1233b3440d2110ceb719cd4f6ace3ed405d74fc1e4724adc1204464fe40943cc512f4cbe451', '\x37fd236dd98ed51f1fcb22d8c7aad1bf', NULL, 0, 1798626297807226000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x32326060f5eb5168c718ef71e6ab4e68f8dbc9e14b82e805c4ab5948e92941c6', '\x01939a99e7bd2074d4b9cc128ef577b9ddbd7eadb84349c196bd870139008c31f1de071c1dbf7cf3831ec8e837', '\x8dc7a893ea7d006a7f832804322268cf', NULL, 0, 1798626297846358000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x691ad40abbf8a390ba9b50887674c5578d2335ab5a1f29927d1086a5f6ff9888', '\x01eafd54bfd0cbea31026505b8a191905fe76a5d4b80dd0977cdce9986114b0b25d031911bfc31d1a3a568d369', NULL, 1798626298163834541, 0, 1798626297880664000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\xc04cc38f6637abbb9d62c9723f6d69090321a4fce5367f8200a0fdeac1784e7e', '\x017f7cff4a35fc9f45cf854401b3187caebbb115564a32288b74f2b2ad5065f6adc043a2143acb24b5a3938b2d', NULL, 1798626298194504828, 0, 1798626297910363000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\xac98e9d4f4a7ccf66e006701a82bb729f913dbcda71c7fa53b57d1537dec56b9', '\x013c7bb966252ba01467f5f866de470729832063dfb04bbe8a55d62aa6c50ff3f89839ccb3ec63a50171125476', '\x5bffa62f810519b0eb79058c812f4d85', NULL, 0, 1798626306017572000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x4b7ecc481a06ef6427d6eff2d888081c7829b9fc2c3eba3afea6baaf69f3a450', '\x01fd8098645fc4d498ae7ea79f1609903346830aaeab065dcf423f373a1aa7463ae9681117ed2d4243991b4edf', NULL, 1798626298227145195, 1, 1798626297938517000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x1ff561e4dfa72826027c74641e8f2ba4258f680d79309d4d3649d622c23f3cdb', '\x010a1614cf4d03dc3b71dac99afff70f47781eb96e85b1f0796de95f6c81e85c1027d7ce0785d8bcfc936b7421', '\x676ceaaa150cbd7e1903ea49ae4ac182', NULL, 1, 1798626297966674000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xf1f95c4201c918110f9ee1b9659b1c11a7d008646a50db24c5d207201dee15bc', '\x016705aae06448b99c7b49ff37f2f44e850377564cc880f85d82e9b2fe95a941470acbb35c624aae45f0939fba', NULL, 1798626298702647327, 1, 1798626298358287000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xa286b6f42870d61d90cce285f03b595bd1022d13578545c521ecd14086a1ba30', '\x01348c6a0baa256d63d044715e523ab48409fbfbee8c87871ae351365c0b12890af5379af99735549018d6889f', '\x1f321f58593ee56db2dadf7d68590e77', NULL, 0, 1798626298418207000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xd3f2df9134939cc47c69e77ffb66bb669734972bdff4b6aacb0252363eb6baac', '\x016114ae82de94bcba83570414da99e6c01026dd0f20c17258e4c4b30e5b9457340be2e4d4eaf0ffdd66b9dc99', '\x706fd31b6160d715142d499c80c09e40', NULL, 0, 1798626298447256000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xf073b407f68b1675fa9e721e65bc7915b0f97fe5d7e05ea61dee1dda21076a86', '\x012d862ab075eaced9c631a2967f62d2c35f8b10564d0691c3d15219843e73bcc22543e0cb77041ac7121ebd72', '\x3d538f619f035fa9304a303727331692', NULL, 0, 1798626298482839000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xad92b2ebb749f879dc100ac787773badf1ef7ddede2b3a07c64789236afa4be4', '\x01f80c2525a88822f2d09695aa6a4dc8adcf747d55c0bbe9e51426a07fd22a125edd5243c52d736706286cd500', '\x056a2ed4335b340f81a5889a95706843', NULL, 0, 1798626298506914000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\x4ec494895a4816ea8dc9e0e1a1f3b2d5c8a2ae6e085ed3cab7240dbb3171fed5', '\x018311ad0ea0f790a53a893cd9f7e5b2247962ef5a715ba5fa6908059a83cde450373061c90e76220ce69b0d33', '\x083aa8032c80e55a091b375ddbe1aaff', NULL, 0, 1798626298533599000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xb104675019e382a5b52015fd89b15f28b84eaff00d474e13442472d382f4eb87', '\x013003f9a8bcd8d6af88c927aaaf5040d68497b0656d7b3dc541a543523fa379045ca0c3c45c5835cca93d9e84', '\xb5021b5b05b7328c44b9ebbaa36ee2b2', NULL, 0, 1798626298563709000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\x2c7749b46ef4a10152cb7fad74b4887eb351e667790df6549196784a5c9628ac', '\x016e448f46acf71b8317167b03c7bb6c09249ed263d08b72e58b7c723025c6d47f82ba8737f3fe45b70eecb721', '\x13063fa03bb56db5911611caada3a5cf', NULL, 0, 1798626298288171000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb4199a3621577847b1e6920986f98004', '\x4b584ec4b1954f3d75651942830d77a886e9b8764e252711a38a1058ec5aad91', '\x01b8f23c7db063702c5422f958bd62dace02f2cdb2481bf999fb2213b8e7d8f97e84eb8f65792203f530331cd0', '\x9448a560f01760509d6b9b11d9d8a031', NULL, 0, 1798626306050208000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xae13b8c6661652e4b89a0f5de2c21dcbf32e4d8fe9f378644f18c6c4200e4ce2', '\x018f95b7e8b6e2043c1cb36da8c186be379fcf8692817c3b8f7feed181732f659b1c419cf46db03ad68af3fbe6', '\x6c3c502f4cabcac0fcfcd89f8bef4af7', NULL, 1, 1798626298390101000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xaceb4694275a7f9cdca6f60bd431a29c9868c313cdc1797f896904f4607faf3d', '\x01395e4235e1db237cbd2793e04d99d8cb5eef1fbd365048e870243e3b28070bc15ec19484ca9e16e0acd1a42b', '\x9496b9e424032ad5d97fb18666c6c756', NULL, 0, 1798626306081658000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xda88a969485c75836213c8514cc6e612', '\xba28ac3a53b2c087869140faaff9dbbc70c78092215c77159a4d202c3fab11fe', '\x015e0724f04f80350dbe890cee1e435444605cced5a661cb123b98c65be79cfa9d03d01842727b14f48be90344', '\x417cb7fa4de8562dadb5b9b76b7d06e9', NULL, 0, 1798626306118835000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x0fb3815e5b31a8e9385d0102172acbf8', '\xf1f95c4201c918110f9ee1b9659b1c11a7d008646a50db24c5d207201dee15bc', '\x0140f6f9eab0c5e66fed8598257f2e7f30fa986f035a124e7566d060be75f7ce86425bf448', '\x014731bfc19343176e685c1fdbf8cd0216b4a3724def644820a05e38654e', '\x015003e8e8fdc88c630929c6619fa0dcd7aa9f9261270b56bd104ca6ca691661a506fb5f9c', 1798626298358287000, 1798626298702647327, '\x0b80117ce961ca65', '\x01c6bb7c4e505d7a1a136aa6ff44531541e9a33999f67624ccd8926502a300260476d756a4e9f4878246ffe580aa409415f12dc90440c68f79c2e2a159', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x7e083261c924bf9e8ca3ac877e7419d0', '\xae13b8c6661652e4b89a0f5de2c21dcbf32e4d8fe9f378644f18c6c4200e4ce2', '\x01d883a83ff8d4b81b05b0f1feb9c06493cf30c6220499a6953a6a4d297bd454238c0d303a', '\x01a54d04f4b608d78a5eb920ac481a92c5dd2abd6c2c3b5f57924cf006ac', '\x01765750586cbf2ab939b063a86b4ca13e1dc23816c14afb062fe9707c4595db71d5ef22e5', 1798626298390101000, 1798626298748315000, '\x0b80117ce961ca65', '\x018fa9b38ff4e9969295d65d35e115a4c2739e5c4999c388f74d434279a60f56c9cd437cf384cd3d64c4519db4e8bd8ca242c504ef91dfcd44b94d3ca6', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x1f321f58593ee56db2dadf7d68590e77', '\xa286b6f42870d61d90cce285f03b595bd1022d13578545c521ecd14086a1ba30', '\x01250a93727e9a16cd917af88c05d043a6b01308badd3a5831cf301270f6987fe5c0687ba5', '\x01bdb358164193ae9dc952c5e4c99345fbbf0af3cdb44ec113c2b8623654', '\x01f3e142d80833e4ad076c8d3c560860938659a5f69b5ebde6c1f974fdcb1ed69d08c6870a', 1798626298418207000, NULL, '\x0b80117ce961ca65', '\x014578f1005bb0d13bcb21646808e198b3b0d7a3256a319e0fcdbb5d48da6a2f2c7b8a03e2492337cb107026ce7bc918827f279da64b3a53e01dd11335', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x706fd31b6160d715142d499c80c09e40', '\xd3f2df9134939cc47c69e77ffb66bb669734972bdff4b6aacb0252363eb6baac', '\x015aeceba2d330e153f43ac87f1e61e5f270d5ddcd79f473c752ab061c2de8f7768c489f39', '\x01ef8851206dc2aadae6ed2179bae1b36570c2ac25f549d5fe53198f0845', '\x01a34e03c2cc57c3cb9bbf164a081923d0188dad09ff2207b6336dd5937c0e48fdc3ba13c1', 1798626298447256000, NULL, '\x0b80117ce961ca65', '\x01431ace8dd7fae65c06e6e6bfdae96b00f042a881ef67e9ae7c236aeb5fa2608b9cce29796575ceff9c0d97f98f72fd4a3f00564785de0dde7c98ed11', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x3d538f619f035fa9304a303727331692', '\xf073b407f68b1675fa9e721e65bc7915b0f97fe5d7e05ea61dee1dda21076a86', '\x01cfa54fabf975085f1aa938ecaa1788c54ced1f4f6f9e5d0f3501c7dbfc09aa803df271b9', '\x014fbb3ee256931d222302e549c09854879a10e5dde7e6633bbcac0883b6', '\x014039e64e2d028da96925fbe17f3c95b2e320de954cbd408675456de35570362dd45651f3', 1798626298482839000, NULL, '\x0b80117ce961ca65', '\x0193c9c68435fe1966b655970988e2588f3663e3890c964d4cd3e5f44b7ea3036dbd8d61a9e79a89593493ccd349928eb5f454c83797ab3a4aff59e0ca', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x8b9497b03609660fc8cd9463b2b9d8e2', '\xfebb4a3cd518026226cbc353c5b4f34ea3d59b67e7cdb4ad0745f5983875621f', '\x01beac197072a9332170108d6f841d894a47d4f4f1858df306f45887bbf7ae4462a39e05e1', '\x01e85db8c709a8a290f8b97ee49d3ce4db3e43c53b9bff857857acb14ad8', '\x01e498fb9a8f84f39aaecba283b394f615be41bbeb0f0271bb655e7b84c7c77dbfc9c63021', 1798626297807226000, 1798626298116829000, '\x0dd17fe67edbe38f', '\x01017a54105d568d22f6d65fb3346f0f3a20b0a720321dad2515df3c1af0e3e97a8fc922bf3edb7fe7594e3ebded85ff865fb18bb23fe6f0f491213997', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x925c014ff85feddd4bb96e19da263a58', '\x32326060f5eb5168c718ef71e6ab4e68f8dbc9e14b82e805c4ab5948e92941c6', '\x01fd802f7d84e40699a8872a527143dab9181774de1ffec39dbbfb3126be9bfce5bc61dc73', '\x014e94568fc2f5530f3a714c7bf1fb881b759b1e54374dd3cb8103713840', '\x0139b88b55735a314543d620895e1b0e864e86a0de651a73d8985d2a6d33b091a908f95358', 1798626297846358000, 1798626298145844000, '\x0dd17fe67edbe38f', '\x0149b23a290f773b9995bb6b7869f71b4dd5c0b6231cd79ed2147f40b51b89d25afc17eab80f5f426724d9068fe07b4e242bdbe297643a082365cb8ace', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x6fb5acf66f7ee67fad527c4ad5cb9c29', '\x691ad40abbf8a390ba9b50887674c5578d2335ab5a1f29927d1086a5f6ff9888', '\x01485cec9fc10df0ff65b8b61e37a9629d8062843849a6721518ea0db5ad076146c28a8b55', '\x0138b7b2577d04f3abc24b7a73dce6d17e0bc840424e10235873bc4bd937', '\x010602de37fb75761daaa2c66af438567a952e86d4d4150dfd60cd88d79580fda1d4d73356', 1798626297880664000, 1798626298163834541, '\x0dd17fe67edbe38f', '\x01cad11e24bcb4114f53a1ab5b293cffc32bb8bc826f4c67eb1e450dbd33112b9e02e1dcba39744708e23a6280a37373ac754d41ecb1a356374b7ce85d', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x390e4ee4b9123b245f61c58496ebfb98', '\xc04cc38f6637abbb9d62c9723f6d69090321a4fce5367f8200a0fdeac1784e7e', '\x013d0f2a80aca129c4258ede222107a64bf2c27ba5ecedb5cca917c841a3858fd1cdc92721', '\x01480681c3a8c48cf44cd1e5d175972b4266f613ffefc086fc3a5a7fcc64', '\x01892705842d8fcce7257db07bfcfd8376835e1f5f23a021ef95df4bb3d4c4b3150b1799c8', 1798626297910363000, 1798626298194504828, '\x0dd17fe67edbe38f', '\x015dbdaed9b48900c8186b6502166d7e8051ffb80f8c860f0f475feeb5572b024e1fce02f373fe6d1171714acbff8c3115e579b9e50c90a0665f0d49ac', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x056a2ed4335b340f81a5889a95706843', '\xad92b2ebb749f879dc100ac787773badf1ef7ddede2b3a07c64789236afa4be4', '\x01bbc14f3059336d9e5aca94ba98d76a2e589059a4498ba0a0a2a6a3c6c1c13db0364c7fe8', '\x019a669c61b37a39f99add98501e7ec4d4d0171c9ef5dad24bd0f0249b4b', '\x010bcc309030d67f097aa349d713d365dcc62794d63ae6d5705524c0438dc7d0feed4b67fe', 1798626298506914000, NULL, '\x0b80117ce961ca65', '\x018e04a40bbd08ed87e0d6f1fdb43b337bedf95019c1975e795b4b7759a38ef21423ddf11a43d49c00110ec775045981df45a5fc2ebb7ad46b8b08f6b9', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x083aa8032c80e55a091b375ddbe1aaff', '\x4ec494895a4816ea8dc9e0e1a1f3b2d5c8a2ae6e085ed3cab7240dbb3171fed5', '\x01763a95d99a1c9f33f38f11fee63c495de960f97822d2ae1c3d8cc8957000b06ce03ca387', '\x0142c0642bab76bf763ffde414cfc3bd3cc16a1b9acc3c41f302622d77ee', '\x01e0a3daf87aa295a28f35a9c3cb9cd99a10f7bf1b5736328fa3b7d14e2133aaaa9f3d2d47', 1798626298533599000, NULL, '\x0b80117ce961ca65', '\x01be035c10291b4e5af9c146cef2affa437487ecc25fffb67194a89fd78ab39ad6ae6944440e8457dd87007960051aade2192feb4b7e54a62a4578186f', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\xb5021b5b05b7328c44b9ebbaa36ee2b2', '\xb104675019e382a5b52015fd89b15f28b84eaff00d474e13442472d382f4eb87', '\x019a77763d284f61a0878b2cb203445f95eefa63b30a0321fedf65aa68a763b0ea2ce1bd25', '\x018d59bc6bffbed3ca606a5f887825412a3bdd1e089f1b7f72e55ae4301e', '\x017c23187e618c231c51b71376ce2850fff2fd7c5f9ebfc4cfe318a6d8534a72118474c212', 1798626298563709000, NULL, '\x0b80117ce961ca65', '\x01049ce9c51befd78969a4204cbd8c609900c175c7d701dc3d1f1edb14ae847bffa756b8da3fa92c5fe3bbb90e52648404cf3deabe6a60d1c3f8ba81cc', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x13063fa03bb56db5911611caada3a5cf', '\x2c7749b46ef4a10152cb7fad74b4887eb351e667790df6549196784a5c9628ac', '\x01da2da18d81dd6310bd25236f9ac3b5e59e9b0e9f0498d040f01c3def166d9ffd4f9c1fc4', '\x01e7f8fe437682f11f37c1b101769849542274ffb4fa1a919e5d8a16332b', '\x01975eaef0a40a626e2d40fe312ea116055d87555a40ef5f0f8191efa93c71209e3836f67d', 1798626298592260000, NULL, '\x0b80117ce961ca65', '\x019a4122960b80c312a4031bd65924bc5b71f8d5276b11e585f5b57f36233748373bea3ce931c0c2f5ca350cb79984d89147997878a4bcc2e326f4130c', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x6c3c502f4cabcac0fcfcd89f8bef4af7', '\xae13b8c6661652e4b89a0f5de2c21dcbf32e4d8fe9f378644f18c6c4200e4ce2', '\x01aa73431c3607f5c04395c0534bf3ce4bddb1c0b348fdc18916ea7b379a804b34f07b0f27', '\x0148583589a0fdb9f8fb6bd8c486349f16db6b0ed92816a19d9d44ed2054', '\x01ee0490fd4cec1bfc2c94c9dcb25dc23db105ecff982ff0ad867dfd5a59b7c2cf62942eba', 1798626298748315000, NULL, '\x0b80117ce961ca65', '\x01e18e14858c2e1d5e9c3ec795e492f25eb31220b4e0ffed8bfad4d473309fffbf9b1e2ac23b8187eb134da416fecc787a9712a0e2aa7e439705d736b0', '\x59c1460b72ecd09a7e85e2675b650a83', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\xfc5ddd5c49bd5228ad86599e1959b0c9', '\x4b7ecc481a06ef6427d6eff2d888081c7829b9fc2c3eba3afea6baaf69f3a450', '\x01ed2cfe4ed5ce370b70701732df7798e3030cd75969f80c9378714e35c59746d452ac6cbb', '\x0117351ef6e2aba46dbdc924d24a9f140c3afcc6923189c35020e9d52bd9', '\x0144f4bdfcd1271ebbed245b674960e71d1fc910097058d348fdf48bc4e3488604fd849dc8', 1798626297938517000, 1798626298227145195, '\x0dd17fe67edbe38f', '\x01337b652f784526aae426a2526215135b5e06249ca7c02cedbb715cee81be4fb940f32fde6894ac99402bd5e2c87dcba512dc7fb52eb8d0ac61df355e', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x676ceaaa150cbd7e1903ea49ae4ac182', '\x1ff561e4dfa72826027c74641e8f2ba4258f680d79309d4d3649d622c23f3cdb', '\x01c59c0371c348bd601b2417e299ecd91acfa1786103118d263ae324743e9bc09e2bba116e', '\x0199cc2a3fb23c66ebbf538a67b6f92655d07fbf4f24927b05a1f78dae6b', '\x01c302a988e93d572dba779f274422269a037309be207f2295aa482fb8161efe7fb5f81a78', 1798626297966674000, NULL, '\x0dd17fe67edbe38f', '\x01e3c50de2ff3fb3e2766ca79338f955641b14c3216708dbd1a9b0afe79a23cce0404bc3889f105d794c8a8efb2767bebf388eb6c8a412f9f4db12e309', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x5395a4c386e44707723667339ec75e71', '\x602c9f6ffade5abe87db109485db70e8bc3295bd289675167991c06eec8708bc', '\x019bf9001c28fcbf7bfd94202f6dc204e9df57f7a26c937d95a20dad7d53b4517241a35ade', '\x0147dd9c641228ac0dc2fecd5a2b4f7bb346dd3b2c617f45c250702418b3', '\x0133476eb77a42ae091ee0b4f1f0664f19237e4f1101f1ffee21cad17850562b4ff23df42d', 1798626297993746000, NULL, '\x0dd17fe67edbe38f', '\x01a8635ec60e369021e5134c3ff7421d24b5c55d8fef85a8af5e8a5b55cc10614b30eccda659c275eaef121e644e60e64fc4f4bf776f9367d91cbd9f0e', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\xf37db1cd2f2cfa9e137b44eb9553efbc', '\x10d9f34d7901453339ec338aafdff616910a0cf9c013ed49805fc8841f3379c1', '\x018f9499fd82f8212935413b57a7aeb75ba16796d934c779ddb1e7456933b4b47069b23ee8', '\x0103e61357106bab48c514abf69eb3156ebd9f92d3e7e01b5ba9794d0320', '\x017f8df0e098501ddaa36a76591bad3df6e29c0775e380002b11ee6ccfac403610f36a0617', 1798626298031635000, NULL, '\x0dd17fe67edbe38f', '\x017990950118b06fe3a35e5ebf67fc0af876867322613ca31f5f18edcc1c918c2cdd8d7931f5a3432af1375ba8cd093ff6a4278ed3728e9d222fcf6121', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\xe62cbc6e7090b5b78843d7ec87365dac', '\x1067190f3034ed475f6c59a319fb52967cc687f3d7d09ddf48939978babfeac9', '\x01cded995eea3d1bb4517cc7832186e518e5f117c85e845c444c5a6a4adeca6cd5fbc296af', '\x0107405e985bea0c6db9cd3db9d095e3e230c50223f0fde876623e72ad86', '\x01762fa9d788bdbe5cf281680a514e6566a7cc560218be73f083fc5502eecc1d26432e0112', 1798626298060804000, NULL, '\x0dd17fe67edbe38f', '\x01937921ea55d7908d28bf25c742e65ca465eeca4495db006637e85bb80f53b3b24ebbe5e545f552de839f441ee3ea511ac10bef55712556f2163bc389', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\xa2bd03a319dc469e1dcfbd428b8c38db', '\x69a85e8f012c8a8467bea22efac71119b41414ae9d5ef30ccd76ef3beb8ac07c', '\x01747d38526083a03a8d2ef7dea19a06d511d187c7194d376d78158db98b16789611bfb385', '\x0126355e65c61fe316c97bf627762fdd60f71d787aa44bf6a7e46e5c5732', '\x0196b3097be85270557475c4b8615c866b03dda98186f0ef289c931d8916c7079e683d667b', 1798626298090448000, NULL, '\x0dd17fe67edbe38f', '\x01d1cfcd00110b397c3f467dd87a0ad5e92cbf783b1212a164a49d76e908b5b73f91eb89cdbeaa790f06c0f7b9f0fe4096101fec280fee0d2b60541ea8', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x37fd236dd98ed51f1fcb22d8c7aad1bf', '\xfebb4a3cd518026226cbc353c5b4f34ea3d59b67e7cdb4ad0745f5983875621f', '\x01b39a8a74ab62b1fa2232155335a22e2fec97bbd6906a22d3804adbf422d94b745a2fd57a', '\x01a74f9177c750e6703c68e156fadd3e55fc71e8306505c509ad65eca5d3', '\x0134ee5b7f7474685ce5881e75eda0ee8a67c2c90382b5635372d9838b2ebab2e9f0c14994', 1798626298116829000, NULL, '\x0dd17fe67edbe38f', '\x01b570919541902b4a93c902b7da5243cef0cc06102837e21f1eb121536a5c6c2dc39918e0abd7c26809ef36e8c51fdbec63745a890f028179d9059069', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x8dc7a893ea7d006a7f832804322268cf', '\x32326060f5eb5168c718ef71e6ab4e68f8dbc9e14b82e805c4ab5948e92941c6', '\x01338b4002712edd55dd8a6e0c188a74a04ca3fa3e9c1ca462b17929912f7114cce9fce818', '\x0169eb849020c3ee0a60fd5c0ae4e2d8b547f5743c240eab8c5e36c305e1', '\x01e2cfbdce952e1aa2cf616d6ec35aeaf116c727ff0391d2610f517c106183e4ddda5667d2', 1798626298145844000, NULL, '\x0dd17fe67edbe38f', '\x016211b7a1d518b4391ad6bdc4121779d9c1384de7e3a895fca3e1ae85bae9db9a54f239346053a2be8781ed5f71664243324bb588595984183a8f3c9c', '\x03957c1fa5c73fb7bca00a7c3a0d34d8', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x5bffa62f810519b0eb79058c812f4d85', '\xac98e9d4f4a7ccf66e006701a82bb729f913dbcda71c7fa53b57d1537dec56b9', '\x01073b79e71bb2f53d10b5ef4f8bb65467b5d71805b4e7e9743967fea0e1347d245b47c4ac', '\x01d7f359e3da3aa87c29f66f880be2a582453d0e47d793c50990db15333c', '\x019de6e7a314ba8b433f2a57c6993644eb02b88fd883b0bac5124b4d58f6a2b6b58883d35c', 1798626306017572000, NULL, '\x0dd17fe67edbe38f', '\x01ecab12e4b066e7912b1b033f814dd7b27c6ced9942f147cc711cbb93f80a75fedf95e30cb2d315a40bfc8fb86c7dd13936b0a66245d78778a422626f', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb4199a3621577847b1e6920986f98004', '\x9448a560f01760509d6b9b11d9d8a031', '\x4b584ec4b1954f3d75651942830d77a886e9b8764e252711a38a1058ec5aad91', '\x0127cfa9bc57d53d7c4c4d17d463ebe154a2ae25357fc82916225bc04017097baa1a45ad3a', '\x012207247152c192acdbcc85e0859aef6505f596d5eb7245b6a2ec4397d8', '\x01b3104f9ef1e2a9c9d6683109c8ddd4a434e105bfdd72e62f30f90df6b747275a4e4bab5a', 1798626306050208000, NULL, '\x0dd17fe67edbe38f', '\x013c21979fac1b1f4b3ae92994841fd02ac3cc26205e53e97a909d411199277edb74fb850aafa1fc1a7bf94e2ea75f61b483c35b6114ec7ed1eb18a44e', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x9496b9e424032ad5d97fb18666c6c756', '\xaceb4694275a7f9cdca6f60bd431a29c9868c313cdc1797f896904f4607faf3d', '\x016ea462b09b1302dfddb4d0f819d23d0458c68cd0570188aa8711229d5bf67cd9ec2a05d0', '\x01ddc0abbadcfba84ecefaab2f08f84a6c2e7d20f45a3bce08de40a741d4', '\x018b76f97b20361e1c4b00c70465a875bc3971ca50def88aaf4408eaa7059743883a40680f', 1798626306081658000, NULL, '\x0b80117ce961ca65', '\x01c952d4b10c911e93a23ce36117768c06dea74ff1487fd57209203f22fa873758bee8fc8553628005a355aa282d02e0ae0e59aa6dfddfc6fb6f4f8b37', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xda88a969485c75836213c8514cc6e612', '\x417cb7fa4de8562dadb5b9b76b7d06e9', '\xba28ac3a53b2c087869140faaff9dbbc70c78092215c77159a4d202c3fab11fe', '\x010ccf6856b3b320c1e59901fb435c206ecd0ff061fb2b6c9d44b79c5236196fde15d5b2d9', '\x01457d277b84680f5bd2e744cd49968bd39f10f4d06501933bc6ff12ebff', '\x01f8082dceb1b665d46659ab6c58ce3b20f088163638456d0be08bf42e53ec77a46c9097f1', 1798626306118835000, NULL, '\x0b80117ce961ca65', '\x01b98c49297b88dacc32149b0d6925efa1a7637a26c01c57199203635bb6c746b97eafe37872778c2cbf15e4299fa411e775649e7b1cacb9dba3dd776b', NULL, NULL, NULL, 56);


--
-- Name: admin_audit_seq_seq; Type: SEQUENCE SET; Schema: vcon; Owner: vcon_owner
--

SELECT pg_catalog.setval('vcon.admin_audit_seq_seq', 26, true);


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


