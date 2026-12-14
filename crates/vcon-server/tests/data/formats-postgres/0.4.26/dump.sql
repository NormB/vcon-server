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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-14T12:46:08.813557Z', 'cli', 'tenant_create', '\xe8bb827f87429186c91e838dd7b771ea447fc4d41e5f762e686d02bc33526f35', '\x016142c4b3ad6edb4fbdecdec0931bb98078a69fb49b737ec46c4ac8817ea81dbb3a02f9944758c51cd5534780a12b02a11d2ee551c807ed975f121a8a', NULL, 201, 1, false, '\xf2e436134446c6bd', 0, '\xe080eb75d5db6e2ff2995560c81d9e0a68a00ce875738e7b38a60b3ce6b01b1b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-14T12:46:11.12392Z', 'cli', 'key_create', '\x3311ee9be6babb248939146e1cf81f68af1e115257748b634dbc80322227e16c', '\x01e3c616343ed1ed9e945ff937b7141e5bcd197376c7fe193139aeb4a2e27e1fed5c399783684f2dcd68b94c86', NULL, 201, 1, false, '\xf2e436134446c6bd', 1, '\x4bcc3db9098014f61745c671d8330a91a2f66a6a2acab094d50dfdfc02c67026', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-14T12:46:13.091267Z', 'cli', 'key_create', '\xa12f0cb462953e01f1453985c35e716fae662fd399b93b0dc6966859faed1e8e', '\x01b6092e98ecef11633df967d27e57e36162d7b46bebe671d3203aba2e490e4e26b3e8a5cd52a59070b643e041', NULL, 201, 1, false, '\xf2e436134446c6bd', 2, '\x67d9195a73526195c5b656a089ac14bb4a12ffede4c59ae555ee91b8c0542613', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-14T12:46:15.220807Z', 'cli', 'tenant_create', '\xef296ac08443d4b8d49ae0e7983614446ae05ba6221a013475850782067aad5c', '\x01f6772f9330f49a5d75545ee346517b8a03b525c0641bfb158eef8db2672336ce1ac0f75eb76c75dfd3aa11a0670769a3cca08fdb2568aad27514baf2', NULL, 201, 1, false, '\xf2e436134446c6bd', 3, '\xd62f0b47fc026b04f1acb6806a245db76fc507e7d647d2b3fb488368dcc7b994', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-14T12:46:17.364421Z', 'cli', 'key_create', '\xeec7cf8fbf0f12cc0dceedd4b5de7f85b2692093c5c56ad149e2b9c1ac43c84c', '\x015a816152f63836a65374a14f3891439e6055c021b4897d97074059d26ab58d6a854f4668b5b1c6e7be28bd5c', NULL, 201, 1, false, '\xf2e436134446c6bd', 4, '\x6f2edf8616f75ebafc83079d93ff561e2bf141c4d94289d134171b2078784718', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-14T12:46:19.629739Z', 'cli', 'key_create', '\x9bda0e64010f3abb05457584b2e5f67b17193f32cd9fcc843272f96661a26607', '\x01c89fbedef0a3be16d23a57a59edc3e97aaa260218bbe3b12a06190272569cead96def0fed7e57888839eb87e', NULL, 201, 1, false, '\xf2e436134446c6bd', 5, '\x1e01632ddf7e0a963fe7235a1ccd5a11f4043f217806c95575fcf2a1782877d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-14T12:46:22.239602Z', 'cli', 'key_create', '\x225e6cd08f443b23da4c78be1c6e280e979b084a4d24273fd0fa6e096c913ec7', '\x01f72ce855357cc977e85574221947b9ec42af04596bcb956c6a9f82d40adeee1ed2641204b6c5587e4e551ab0', NULL, 201, 1, false, '\xf2e436134446c6bd', 6, '\xea9e008aa860cd1e22bbb1fed6dc482bdca86502ec037fab3d0ee2eff1c8fcad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-14T12:46:25.606703Z', 'cli', 'user_add', '\x63d2d4f8c9c9d175fe88b632a96c881cdc8543f0c40951319d721dea12245e5e', '\x010d90a75407215486111efa6ff3db10ed334180971fa63ae0eae6787df995c05c7e49a9ed7e270b8f8bfe2beeac4a25546af98b9b58d4760998cad121', NULL, 201, 1, false, '\xf2e436134446c6bd', 7, '\xe8428e7a7cb26f9ad9cfa84b0b48025f69a5682364351e4f9bc9669490413663', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-14T12:46:27.705466Z', 'cli', 'user_add', '\x00fe77f63a856675dee2ac2533a5f392856748fec5e89eba54a1d31a31bf1a80', '\x018ff78f7095f85613b64d5503ce0d462ddb4d82b92071983abc4f3b9109036ae8f3bf4d5ed11e845fcf1f8011fee528552b5018f852815f4ddbd50ff5', NULL, 201, 1, false, '\xf2e436134446c6bd', 8, '\x77be4f87b253b7936c223ba8ffef169b71f898a256bb9e2bdb3f9c8bc2fd0ddb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-14T12:46:29.736313Z', 'cli', 'membership_grant', '\xb60986fa2f4446568cb7bad6941effc836093dc279bf3202b6e66254d45f7ec4', '\x01e6b090413dd05cc540e8f93732b4a73c1f7676711e89653cecd476b060b95ac6aa8d034c675121b0c87ab518feb034fb735e78354a48f8c0e616f5b2b9164d3a0dde39d7e3608f59e057f7a232ff89c9fc0fd33ab7691df944f3811c86998d32d4b7f3b0', NULL, 200, 1, false, '\xf2e436134446c6bd', 9, '\x7ef95dc2255fcfc2ae301a03f23e881553f398a23abf41c5218fc18696e7619c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-14T12:46:31.923297Z', 'cli', 'membership_grant', '\x3dcb73c185efc4f6c5e0b6659b7f39b69d128f379eec3b8bc0f65ab90be658da', '\x0140e3958f2076058064dfcee58cf59be9eb666868bfb9bc533e6fe70e49c646998f39f6720bc7059073666fe029d31d8dcb38e26a13dc852d552399d61933b24ab73ee6760cdd0b1df249341d37c3526dc015497f86fc60e7deecc73dc095bc72de99f645ae', NULL, 200, 1, false, '\xf2e436134446c6bd', 10, '\x6be90f62b99afc228cbc700dce2bfb69a4d553f62d9045a8f5c23e30899f99e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-14T12:46:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xf2e436134446c6bd', 11, '\xa5eaf5d0962eb1ac8ebb8d4150f1cd84fe6d5e35086ec65723585d585cae2039', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xf2e436134446c6bd', 1, '\x01866c08c13470abc5201428acfa23d63d2453cad28e51de3ccfa32e05541030eaf37bbfa60bc69f3350f8472bfa48381e3d6e30352b9edf235ecc047b');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xd4c0c4e941c5969a', '\x349e317b6e6337d7490b5f04f23d6b06', '\x1182fbaaa0f9219202ce84ea91f8013ed79a534d3511d71ec3084c69c36c274f', '\x017a03ebdb1f3e9b9a0423dc28fa09d040190e86ced0062662dd8feb06e246d9be', '\x01b9b860ed7fbd5a1e79c80ebc9842fd271a0107051520911db8ae29ce4e2c12981ef08176935d3a9de74f75', 1797252373091267000, NULL, 1805028373000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xce34008af8bd4b5c', '\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xd4ede5d1fd00fdf14921483fc8d2917932efa8e08a3cc7427872fb6780acc245', '\x01c4780d75b5c70413571485023a4ca46be77f54717aa9f62e4e8adbc78e62d7d0', '\x01145dcb9dfc2d8d5c4b0bfd360b57116fa31645457dabb6f331c93c17ea0698e026c10d2eb5615942255f7a', 1797252379629739000, NULL, 1805028379000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xeaa6bbb8c345994f', NULL, '\x81d04da0327f6dd35f7e8f275d4cda8240bf1b1b61be8ac0c579ce55d8a7da8c', '\x018a3a2bec408e71d253ff1ff9d1526f8447284589cabb3b606092e7bdfff943c4f8', '\x01b089b37df3bd4dc28c096f0e9803dba0577626d7bf2312ca62d125048994e8', 1797252382239602000, NULL, 1805028382000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xaff673ad5e6ce86a', '\x349e317b6e6337d7490b5f04f23d6b06', '\xd0f40d1ed0144cda09b25024b0a89eb24e651d318e059f9ffff54ec2c654bf56', '\x017b21cf807e40c922ed4b6cbb60a96d736ab9d4f4f7e40526deb8da429804224ba38832cdd3be3c69dfcfc297220aec606291b64c642f1636a2', '\x01494be0114fa0087370064822db9a3828dda72c7a71d4d7471dfab36276bb0415809a7bcf5fec9dc9da954d0843', 1797252371123920000, NULL, 1805028371000000000, 1797252360000000000);
INSERT INTO vcon.api_key VALUES ('\x0132400e05b7ec40', '\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x31d1d05532323867e42d3b8b0bcb74af965549f63f67b2fbdf937178ef8e9746', '\x016ba8437956c05cef456b09b1a1f667ec3558d08b95b7a06eb3481bea7f12b9a286c568e0df1024c37171c6a7771b721ab75dc197a0b4bfdece', '\x01b6802c4c71a3882be7e1a7fe9058c95d8ebab4df36e1bea622c43cd7e6a5ad68f1dc6c7e29ae33cda859238f37', 1797252377364421000, NULL, 1805028377000000000, 1797252360000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 2, '2026-12-14T12:46:11.131919Z', 'cli', 'key_create', '\x2756247ead265a5252691bcaf3a22b14a48e3875acaba482d5c99a17821bf491', '\x01e7b7f17023d49391d9c0b0a1fd212d66a2793f31487ddea61c6f7be7b0fee4150ac57070bae472fc9d135c41', NULL, 201, 1, false, '\x44d05958b76eef6e', 0, '\xdcc9b9392838114d72d87bac51a73ab208d643395fb88529b58ef3543dc7a569', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 4, '2026-12-14T12:46:13.11445Z', 'cli', 'key_create', '\xfc23302967358188b9e92fc16ee8ead8f66c8fb379b6f97493a26028514c27d8', '\x017f97ee1196a6378640a24b1363fcdfdef56d429d4f4c40a58079ee3b4c99141d45236e486645ca2928a5df4b', NULL, 201, 1, false, '\x44d05958b76eef6e', 1, '\x1be52abd4b0cb785974dac58a90d2fab2bd431965f8aa8389a47524704aa1752', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 6, '2026-12-14T12:46:17.373245Z', 'cli', 'key_create', '\x5026c357671aa0044a5c11a093e17d1a932f361667e5151b591ea4741526a308', '\x01c96a7dd1eae1acfae8cb44fdf4675d56ad2638b7545bcff17088471d16fce58ac0791a0c245bb3ac9156351d', NULL, 201, 1, false, '\xde40e429a3ca281a', 0, '\x439f90955355891ae13b3e0461d6dd4fa347d070d308d118224545907b5a4ab4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 8, '2026-12-14T12:46:19.637385Z', 'cli', 'key_create', '\x6f7ff91f6fc2a1c5b2df5a59a07afe7e61cace7f0d71f2ae8984d8e0ad0b4301', '\x01b615de33892662856f8559f404cb29284648704efce070fc95c2462f8cebc71f1d01c5a65589f215853b09cc', NULL, 201, 1, false, '\xde40e429a3ca281a', 1, '\x1ffd1c5b07c6046239d0be7d010c7e4a4e0459417d2b7c90931afc53f32a8d26', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 10, '2026-12-14T12:46:29.748745Z', 'cli', 'membership_grant', '\xe436f130f6d05b43c2ab1f13a52a7790988837cf1fdf099004e41ea653a600ae', '\x01b9cbeef8af03b7772f63cadb616d75da6a020e0fc9c3a2eccf8e152a5346df3f3627a080fea756be3b1902fe9d9cc3a0e8c94b11f8da5e10a856c90df4f9f171606a850b124335e6bda1010dbd55083f3db6fc15b167703d447a518dff72b1f62ad2313e', NULL, 200, 1, false, '\x44d05958b76eef6e', 2, '\xb5c784d2ae77ef7df1b3388fe5e1dc4615e1f83ab8958ac33b8899f884757fc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 12, '2026-12-14T12:46:31.942593Z', 'cli', 'membership_grant', '\xa96424fee24049fe6e572d1caf8b898d07839ce76f8f5065f73ac5a9beaa093e', '\x01632b4b75c2e2540f106fced76321e63208fdbbd1ed6b3535e37a38f257fe0ee857c43d6c878265a5f7231908bf22d719241b712bfe4864f732115b4b93938dc588c9afaebd578015d4f92fc2f331993b9b9b3356cccbbfc996118ddf668028ae9a7571f1c0', NULL, 200, 1, false, '\xde40e429a3ca281a', 2, '\x78598537d8f1504622691ea755d6057c52f438d9eb0a93cc5c8cf663f6b483ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 14, '2026-12-14T12:46:34.452013Z', 'aff673ad5e6ce86a', 'create', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x019e01a91c2dc76dbc2158b85b42b0bf21e3dc2901421dd04d4c441379077d1ca452103dec1978caecdacba6c30093f15baf285061d68e58c9a6126f0e3d53d489', 'f431120a85262c16953b649da84a76e6', 201, 1, false, '\x44d05958b76eef6e', 3, '\x56860296c4f7eac7e630037ed3d765991d18f09a6baa7d9b845820067e678bf1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 16, '2026-12-14T12:46:34.519516Z', 'aff673ad5e6ce86a', 'create', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x0197db6f048fb3e00190fba433e52bd0452cd1256feb397814a252b7df2c8fd354006c46dff1b14c0b92323520f07e50cf9fee73bd4dd21c46319ae1b0727a85e5', '668f1c094546aed9c023eb49188ff71d', 201, 1, false, '\x44d05958b76eef6e', 4, '\xf70af3743d5e96e8cfb43f685cd56a65d5dff3cb27bc73814c9e10cf3cfb902d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 18, '2026-12-14T12:46:34.546463Z', 'aff673ad5e6ce86a', 'create', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x014b4155f644f1d0d8970a9c13aa7f7f24f477d351008eb3d060a8891e4dbcbccc0e857571f756c3c1f71d69808c13b7a028c154152745863b1bc221f75188452e', 'e23c672ddf8c634588f9f2e28c9e101a', 201, 1, false, '\x44d05958b76eef6e', 5, '\x0ca35b36366ae90becda08340fa9a0db70b8ef7373fc38197c7d8926435bf8e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 20, '2026-12-14T12:46:34.575647Z', 'aff673ad5e6ce86a', 'create', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x01395f142e8fc84a282868fc8304d5acaacc3cbdec7a0724aadb723ea19312af8b32db72b6ebf13db24fa776f64908a21220332b7a08e3fc0b27d3e9b9a89f0577', '2cea241af20e6375e5e5e4393a064b06', 201, 1, false, '\x44d05958b76eef6e', 6, '\x97f6e1c13127d5d173f370a1a8116a4c2edcae9d9aadd1d1604c4c4dbd41212c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 22, '2026-12-14T12:46:34.59998Z', 'aff673ad5e6ce86a', 'create', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x01653ea3a427de02a88fce5461988d6352ecdb8020f0e3b300350f411355707d16204a84a978bfb64795686bfa1f7730c6d66fda106b4d31a2c730a0064d99313d', 'b293e01d43bda2a2426f21801bdcc27f', 201, 1, false, '\x44d05958b76eef6e', 7, '\xef9a0ac304ccfb816ce58d276059dade6c72fc3fffc55e7252ceaf5103e91334', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 24, '2026-12-14T12:46:34.62148Z', 'aff673ad5e6ce86a', 'create', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x01d0c501518f6b5652b8f608d820c590b5d4fc2998e43ef3879d0b992efa2f74fc44038e4633357f8f2648b9d30fbd5094b6c0e68e697299d541c297863657a0a9', '7fd92549aba7e7a56a0876a108d5e9b0', 201, 1, false, '\x44d05958b76eef6e', 8, '\xf6e432b1db70b39132f271926111a775bd0ca789a465eede5511be7a0a1a50f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 26, '2026-12-14T12:46:34.642603Z', 'aff673ad5e6ce86a', 'create', '\x6b67ec6f011d79b6b2ed92285c797d5db51864630192daaf3b1b3999766247c8', '\x01f39db01c99d623ed76b079bec8ca031f92f846a3d007e99ebc2bcc91f03406e3f876687dd917ced7f498ba30cfb7b7791ad2ed83f6a16ce2b8b8dbca82e2e20c', '94a7d5640a2eeddbdca1b73dc1e9278f', 201, 1, false, '\x44d05958b76eef6e', 9, '\xcba0b0c63a4a6b589caa535e53df92e00524f5e2c8c3fc96c21aea5f62db635e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 28, '2026-12-14T12:46:34.660382Z', 'aff673ad5e6ce86a', 'create', '\xf89060a779c8a15cb86e49f6723f7fd91456789171b84e88d2163c78464baee0', '\x01cbe67477c3a0317198fb96ba2119e82a3566d7efd26c004bce4a6301e3d6612a648b618b5b07c103bdafd03e6c90910c55686f0cd02b7d13c4b65d1f204d868c', '10f8e5ca2dbbb632ef6634932aeb4a6e', 201, 1, false, '\x44d05958b76eef6e', 10, '\x284cc7d7b1ea3920feba76466120a605968d5b2189a65979a379e82814a3e156', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 30, '2026-12-14T12:46:34.687615Z', 'aff673ad5e6ce86a', 'create', '\x5481e2d8956dc72edb43dac0fb5761b91fab086422535062d249891864d932ec', '\x01947375afa0b5e9c369b43e958389049090740c77873b4903ae0760e05e6e9e589369222d507808ce5a282c94463f8aa2ec843f87b534dba57f6087740548e5d4', '4bbf71ceff36a874170a9471a62122a7', 201, 1, false, '\x44d05958b76eef6e', 11, '\x72b7a460736280b886a159e834171d622549d7b9f3bfe38e708d1991e548a245', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 32, '2026-12-14T12:46:34.714627Z', 'aff673ad5e6ce86a', 'create', '\x85ac278450add331d933a9f7c52b76123975918c85cc5ba6e6fe165d6bcc98be', '\x0145a680544cdde04dddf95a4086cc4aa6cc79d9a2a726190f6c6d52d84ebdf773515b6e4ee6d0c3e5994596fe247c3c2af02e68927241af2c891e92466637cfa1', 'eff0324c99f17b1b19dbf83fa89106fc', 201, 1, false, '\x44d05958b76eef6e', 12, '\x18d1c7b7065f3b8e9a716a93dd37427277abdfffe09f297cbd9d2052b095831d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 34, '2026-12-14T12:46:34.750511Z', 'aff673ad5e6ce86a', 'replace', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x0188329d8caa83c03fb09dd7ec405fc4ec3f2f707a25dec41759df28e0f34fcc1c9d4ec118e0ce53bc16950ea99b131cfd5969180b46bb4abb17965933eafc9171', '7377ecff068f713011b11723526aeb2d', 200, 1, false, '\x44d05958b76eef6e', 13, '\x6ecdc6b0540624d0f0854e2818585d6a03747d36f5b97ce9f7321fd167092334', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 36, '2026-12-14T12:46:34.77587Z', 'aff673ad5e6ce86a', 'replace', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x01ed409ab35fe85c15827af2ae34e9fc6fbc7fcdcc3686acf1098f94d6bd5c1f71b066562d065f26af9ac8cf5b92ff84c51afb0c41ebbd3b63bf549abb6c90015c', 'e32b1e6a6c303666c92b8e1024ae5995', 200, 1, false, '\x44d05958b76eef6e', 14, '\x6a7e2cb898bbebdeb68b1a3116f0471fee6350a64893f6284caadab39b410e82', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 38, '2026-12-14T12:46:34.793727Z', 'aff673ad5e6ce86a', 'delete', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x01ddd3f062f62288d85c87737be0b4834a584ac59a2cd077248315be2bb3ffc2895519ec5d33100324ad17e3a8a301146c77fa1a3e7818bdf32144e1c394c16e49', NULL, 204, 1, false, '\x44d05958b76eef6e', 15, '\x82765efe16432f805717a3ccb7be4fc91e58125ada51948afb255e6c72a41d18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 40, '2026-12-14T12:46:34.805531Z', 'aff673ad5e6ce86a', 'delete', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x0169f5652e0c13ddea90debff20276e64fb82654ce9fd200ee14ea59f202cff587042a45bac20300633dd824192d9c40ad7f5cfb283bd6d73ad30c40e1c836fd89', NULL, 204, 1, false, '\x44d05958b76eef6e', 16, '\x1b5322a0cf575c13d45468caa1a6303798d453e2069ba706d53a58de3024e768', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 42, '2026-12-14T12:46:34.81755Z', 'aff673ad5e6ce86a', 'hold', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x01f5bbe1400258dbea936fc74d90884f395ebad1aed8fbcd7472410b57fcab8a8f885119da4d98b5976080724434e0deeedc9d7160cf9d9096de1e5659c7c93c8d', NULL, 204, 1, false, '\x44d05958b76eef6e', 17, '\xbb63ebeff7e3588d69a5c3e3c2c36acd6b03bedbf39a2dfc87803e326576c7b1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 44, '2026-12-14T12:46:34.824641Z', 'aff673ad5e6ce86a', 'delete', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x012696c960a044b08feaa350feec184c81d8f4640d5dcf88ff7353e8326c923091b1820f964367ddc94f675482030217a9720f86dbdcc6d9574cb3c519c1a03982', NULL, 204, 1, false, '\x44d05958b76eef6e', 18, '\x7be54d25fe7d8a0475b3ddbb1842c4fee91ddf7b35156cd4d624e1b68b8fb5b3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 46, '2026-12-14T12:46:34.83811Z', 'aff673ad5e6ce86a', 'hold', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x01242c8c6d2ccabe5d7df9a99e164756c0181c40be563437ddff80e0da8beda937924844b2f57281a9013dabaf9760697299ffacd29335d1d15c96618bb3d99ff0', NULL, 204, 1, false, '\x44d05958b76eef6e', 19, '\x4c1c47480aa4269a5314bc815a11494774209a3b2894560155021d2709a55ac2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 48, '2026-12-14T12:46:34.866081Z', '0132400e05b7ec40', 'create', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x01a3a0c4f82469fe051cedb3f296dd4b708edb72b0fa04740073934e80a7b86905009985fef07d7dd384d28a3081979bcaaa6b6c2cf0137f7e6cf63a96feed28b2', 'd5c91ff665dfea2684049abe96178dad', 201, 1, false, '\xde40e429a3ca281a', 3, '\x3d98d435b3f0834c337538e42f6ae04dbce95d590f1dada888f91e5e0d5f648a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 50, '2026-12-14T12:46:34.892698Z', '0132400e05b7ec40', 'create', '\x855aed21f1172f55261b8df26ef64f7e888f8e491da7a8d6ec822ce646d88449', '\x01183f756caf3531ddb539b795889550968be7956d648df2ca943d57bfb1b829f699b51967388f15bd71d12eb29546acb5f693a2196790f7de0eb79f52815e15dc', 'a9eda52dbf0635fa4df3868b115c4cf6', 201, 1, false, '\xde40e429a3ca281a', 4, '\x38eba45430e7583e41f75035262d271bdaded94cd3560749c0b8989697dc2201', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 52, '2026-12-14T12:46:34.930558Z', '0132400e05b7ec40', 'create', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x01224d06a926a5b2e9f2f189c739883ece1d345aceb1bab0a8f0e1f6eec4bfa50855cf971e78943d6223e66cd5ad1a448eb5bf7ad617dbd4b404caa9b7d0fb263a', '3b3b48780b22be997ba2bc7a2aa19914', 201, 1, false, '\xde40e429a3ca281a', 5, '\xe91e297df086b099d57d9c145088ee29cbcca7c75c495613fb3fd9fa98c0e280', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 54, '2026-12-14T12:46:34.956513Z', '0132400e05b7ec40', 'create', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x01f9abf7afa5573c15276cb806f35a0dc4dda43d514f82166d7157aaa26ef1f97c589fc78479dcff206d65997240ffbb0dbb0a57e374c1a66eb8be0f1c983cefb6', '2e23c4329cdf263df2ef64b9abf88aed', 201, 1, false, '\xde40e429a3ca281a', 6, '\xd7e4d21ae3faaee774366300ba3ee97f521407994809acbed3f53b0882809feb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 56, '2026-12-14T12:46:34.992336Z', '0132400e05b7ec40', 'create', '\x299af2ba6603b9eeebfb332ca9c6ae8aff27d6a4d4d480bb8e9baea9e75b77a5', '\x012c2ba4610de3e8c9159dddce136046dce32e0eb0b3185690469559b62c7e3c1fd6581b5aeb831ec894e204e323b7e3a03cb1bc55993f9abbe8378d84ddff6df8', '0babb2d2f8c56aaf4def78a252c0e29c', 201, 1, false, '\xde40e429a3ca281a', 7, '\x154aa3186cc90c4aaeb0089b19135a35a12a9c03774ebceeccfea6fedf67f613', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 58, '2026-12-14T12:46:35.036289Z', '0132400e05b7ec40', 'create', '\xaf1dd9b5d63bb37fdd3071213d40328a37f5ed74de667a05405931c68f7a63f8', '\x01894a7022a15fbb59cd3810d12cd3e21402e12a1debcc5e98b611bba3789a8ed258012f6da2eb6c88f450927538d3a75852e8a2c6d59ae1d22a7b765485242abc', '7e9cb7770813d9e6ba1c897d19823e5e', 201, 1, false, '\xde40e429a3ca281a', 8, '\xe50585288da830353073444612a5f535f22bb04342e3ba77515a4e2bc3a58337', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 60, '2026-12-14T12:46:35.091083Z', '0132400e05b7ec40', 'create', '\x0c33ec970d526afd0ca516f6cd8345085a865b077545582311238fd8dbb0d148', '\x0135a46fcda3e7c0da4d3d6c105aa16626b0b5c27a0d749d3d461204f7af8471839a3f7e987d8597e7fc0288c56b86daae17779d0a723fe726cdc58c8dab0fec9d', '56797faf3bdaacd57ad8df0ee1e48e60', 201, 1, false, '\xde40e429a3ca281a', 9, '\x6c8e03594e24794ec500e97d1372261bba2eb624b97f7c618b3d0e29b3f40360', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 62, '2026-12-14T12:46:35.130024Z', '0132400e05b7ec40', 'create', '\x28169656117faa100cf801aa0fef81c6bc3b9f5c2e84e0439a604cef9c307458', '\x01c961971205851840d852ae2e12048fc8ec793f1dca8bd3c66b76a8ae662143ccdcedd43f6108cdc0cf8478983dd782b7f3bfc0cd3f22387de27a9f0b1720b50e', '8e95d22b20e53165ae62fb0ff8a7d458', 201, 1, false, '\xde40e429a3ca281a', 10, '\x08837b869f4144f51264ef0812f29a1f15b1ad236d93e04d79e4ee3a85d9432d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 64, '2026-12-14T12:46:35.169467Z', '0132400e05b7ec40', 'create', '\x922902f0df66e467ddc8c9e209327461eeb9cb218f7f5f8d8807f4fd4883abae', '\x01fa8983c93c9e81cb8c1d71f271b865cdb49f535af2a46cc9b7c0a8508d1634f923cb3630df57ae4cc7a3df8800fd9a5a3fd8e2dc6c442f19458b9c703e724853', '3fb9c3b4930f530ab0ad6d0ad4a4beb3', 201, 1, false, '\xde40e429a3ca281a', 11, '\x16f0995c866113f24c64a83135be60ed4d1222981f3aa375fdb4df7f65f667a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 66, '2026-12-14T12:46:35.191578Z', '0132400e05b7ec40', 'create', '\x669c292f3f96412e43fa9afc46d66ef82fe8048f89ba0eb173c798424cb2569c', '\x017978aea560429629b0522886b1c664c8548c89918351d99701c5c30fd95eb0c73be38df95e87c8c8af8dde65b8b0916872c179fb31a1a804b79ce672c19677bd', '2d31716143d48d755a492167b1032652', 201, 1, false, '\xde40e429a3ca281a', 12, '\x62f971f14a979bd5c7b824918769fd7ec71af71540cf2eb6f71dcc927089e61f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 68, '2026-12-14T12:46:35.213041Z', '0132400e05b7ec40', 'replace', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x019687cfec86934e44a37adb4d638e0fc7460827cc1a03554ee7ac2e272d47be222ab2a31e3aa772df24f4626cbe98aa8995933f94f1c0430079ea96443d6a2be2', '4ae395180a018eb5b5ba6a0ed0c7c99c', 200, 1, false, '\xde40e429a3ca281a', 13, '\x89df2d15a2a97eacdc81187875507e70aa917cbfe1a89057ebb24fb309570a2b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 70, '2026-12-14T12:46:35.242578Z', '0132400e05b7ec40', 'delete', '\x855aed21f1172f55261b8df26ef64f7e888f8e491da7a8d6ec822ce646d88449', '\x017b20b02e95073da35d93f3a60c4742975cee7792efe318afcfb6e853b599c5c046a9f0dfb4f7eee8c8fb39494c7c172c8748c7699c376e5d31f0fc1b59a45d27', NULL, 204, 1, false, '\xde40e429a3ca281a', 14, '\xf4f35feda52c86a87d1e30c5f628a8fa046399c33e1bb021fcd72856871ea0bd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 72, '2026-12-14T12:46:35.25481Z', '0132400e05b7ec40', 'purge', '\x855aed21f1172f55261b8df26ef64f7e888f8e491da7a8d6ec822ce646d88449', '\x01fd0e45c2fe47c4b837e50ff1e1e685473745ced21a4bf4c986bf9e81823d1a1d1a08130fb2cda4054b7a703c6fe80a6169666785a619a5c3f9d28ec94c0db355', 'a9eda52dbf0635fa4df3868b115c4cf6', 200, 1, false, '\xde40e429a3ca281a', 15, '\xfa0e42fae4cc3b2603f5935a616cc3d1d5b140ac8f917d228acb595cb888696b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 74, '2026-12-14T12:46:35.29305Z', '0132400e05b7ec40', 'hold', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x01bc14552413d17d6aaaf432031b7029f57000426d08a3fce82d268f3bb848f6450486e9ff770eff593576dad448503e6f0a5aba38a9145bfe3d08bacbe066f260', NULL, 204, 1, false, '\xde40e429a3ca281a', 16, '\x30ae21886f4339f4f202f1721a084810e1c31941b9a32406f8c692e32ee1eb58', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 76, '2026-12-14T12:46:35.309577Z', '0132400e05b7ec40', 'delete', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x012cdeac25ec24ea8477f0438569ca592aa1e03cb535f10d876338cf81dd5ddf183c327647bc689115ca61aa8788004f6deee7fa6bc549fc7536193c7b991ca1af', NULL, 204, 1, false, '\xde40e429a3ca281a', 17, '\x4fb8c5885422052ec97b998f2c88e12873e91415f14ad814f86250ea1cf940d5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 78, '2026-12-14T12:46:35.323368Z', '0132400e05b7ec40', 'hold', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x01226afba07fa6b11d29bad077552382c4c0d65d174e4985920c955e289b35e09326f52989d977fb9498af9ee7e75a78f09000b3e791c873c427544d7566a85f98', NULL, 204, 1, false, '\xde40e429a3ca281a', 18, '\xf1017c9a437900025e263e9f91452075f24eae123c971390e883f934f1a77e31', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 80, '2026-12-14T12:46:35.346627Z', '0132400e05b7ec40', 'replace', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x010388b7cdf28870f952d692baf019de88b06598fe44365d862803e625c8e4d7ad382e11ae492788787720d6e9abc8ba87e328427c3a7f6d98f344f9f59b3e7c5d', '3499154b4f1909ae2459b8895be00ec9', 200, 1, false, '\xde40e429a3ca281a', 19, '\x6f542fb444deb8ccfd7c28daffc5c1f4c855377f79fc83c1bed79dce9bfa9711', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 82, '2026-12-14T12:46:38.246534Z', 'sweep', 'purge', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x01912ad281d6ebb29aa93a4860ab695a5f500391ca937d0d03197bc7d3f981b0ba504e062a935120949d2938bed9acd00ed08eee66470b1ee26bf20598cd7ad917', 'd5c91ff665dfea2684049abe96178dad', 200, 1, false, '\xde40e429a3ca281a', 20, '\x056d66e258debc11c393a614990898b410158e1976d1bfa898d8f9bfbfa20a55', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 84, '2026-12-14T12:46:38.402551Z', 'aff673ad5e6ce86a', 'legal_versions', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x01bf76d699401e486c55f577bd2cc3f062b49eb34124b11d5503b26e4886e7e9d0c01d1126ff2e3176a8f83587b49edb988d7dbed989c9462d6ea16406a5764a3e', NULL, 200, 1, false, '\x44d05958b76eef6e', 20, '\x2d9b4f2aa87d9909af8220fa783dfde3213aa1cda948c8bd542700051260e0db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 86, '2026-12-14T12:46:38.412509Z', 'aff673ad5e6ce86a', 'legal_read', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x0106aeddd5087bc74d4374526fb3b614ad89680c2a62135cedf66be0064949be166ff274fb6918deb5385d42ce7fad5e1ae65167da03d98bab2486a86209823211', 'f431120a85262c16953b649da84a76e6', 200, 1, false, '\x44d05958b76eef6e', 21, '\xa50b7cda71c8eccca9d3f84668f367d2c5b20623059071f1160a93d0ddd13d91', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 88, '2026-12-14T12:46:38.442105Z', 'aff673ad5e6ce86a', 'legal_read', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x01efb86b1d6db7c5b02f608db3ec3a7769c75bb62533e65591d0c90537eb88b73b23ea688262209dbcdb3d2c190e164ce345151d1c2ff60c322d9851fd8192d7af', '7377ecff068f713011b11723526aeb2d', 200, 1, false, '\x44d05958b76eef6e', 22, '\xe731a4af3b842d8a9017dcb53c55f0d8f831fe2fdcafc5c32770dca3e04be945', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 90, '2026-12-14T12:46:38.474321Z', 'aff673ad5e6ce86a', 'legal_versions', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x01ffb93fe42d40aa89af7ba02c805baec0ac3e1979ff62cc97d0ae78a454d7ade783041d663c626e753f783dc5936fffcd0b830a30be9d08682ae614df79fde689', NULL, 200, 1, false, '\x44d05958b76eef6e', 23, '\x8ef6f3d542967e9f8f493b70160fadb03eaae293ce32eff0ea3e878318c6b248', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 92, '2026-12-14T12:46:38.490712Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x012d883501ed44af39bc02296984f5441f3c226c9f444b60f50875ff82ab2797bc06c1c520b46810082455a64ba59a319a7133934077e687dc35e363bd0c08f309', '668f1c094546aed9c023eb49188ff71d', 200, 1, false, '\x44d05958b76eef6e', 24, '\x0cb6224758069bd0d47acf2df5b448567d7f9253d78a149ed12fd2f81a014be5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 94, '2026-12-14T12:46:38.504482Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x01548cb0beaf334811db6b5d2434b0afff22ed4dcad9cf8ff69f66b8006607702d2b5a2bbbcf243b57ec406edf711dc6ee004241fd84cf420af243bf2d9db1ba90', 'e32b1e6a6c303666c92b8e1024ae5995', 200, 1, false, '\x44d05958b76eef6e', 25, '\xffa2b10e8333fb29678fdd0e0e33827793e4c9d70c93b589a8f5ea0c15cc7112', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 96, '2026-12-14T12:46:38.515375Z', 'aff673ad5e6ce86a', 'legal_versions', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x01f60ee819fb429440568e3127306f4f5bb493ce93e219edc47a797995e71c161ac34d59cdb436d4157d7890d04b0ff3bb41a45a170db06a15ea944735e2361104', NULL, 200, 1, false, '\x44d05958b76eef6e', 26, '\x05ade87466655b5dca94ff4e5bde23e1a5295880dec036a7f31fd47c3effc917', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 98, '2026-12-14T12:46:38.529443Z', 'aff673ad5e6ce86a', 'legal_read', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x015133aa34c682334e1a568f6e9d874e9f584bb3e2dbc189b2fb8452f251bf88fa5d9c3742d7a16890a5ddd6d12f2b4d3516decca9faf4bc3900e8079de9827109', 'e23c672ddf8c634588f9f2e28c9e101a', 200, 1, false, '\x44d05958b76eef6e', 27, '\x6081f5769fde7ffa5bde1fd08361b8981899f285a8597bf638db975bbc9d7cc4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 100, '2026-12-14T12:46:38.561527Z', 'aff673ad5e6ce86a', 'legal_versions', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x01b4b124f2cca410cd8937a3f98fbf81676a3606a6cce19a9e6e3001d07258ccd403e0db4fbe83e6f53dce1526c84e5a13d65b0268f61dac5ab4afdbd72f772dd1', NULL, 200, 1, false, '\x44d05958b76eef6e', 28, '\xac890a3fa515b852daf861c811aced3c64025b43f37e078452f8ea54ebd0bb63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 102, '2026-12-14T12:46:38.58126Z', 'aff673ad5e6ce86a', 'legal_read', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x0169781f8819ff08f2ad57555e9a4ae5d38aa85da2f1681af45c9dd776901be72f9426652b36c06683b3b022aa1735383b1ce2cfc0984e2008ab37c0de7897a403', '2cea241af20e6375e5e5e4393a064b06', 200, 1, false, '\x44d05958b76eef6e', 29, '\x9964c40e0744f5e5073cafc2142d3444fb88a0f61d3dc2a35bb41973393f5206', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 104, '2026-12-14T12:46:38.59107Z', 'aff673ad5e6ce86a', 'legal_versions', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x01a2428b0a27c571825f6e2fb838276ad0fa352e9abc2b31591c976e7a6cc21920f7e723cfa95a723063081fa29ce6999183a714654c463304ebde5e47cf609666', NULL, 200, 1, false, '\x44d05958b76eef6e', 30, '\x96698c564d1319d1ee145d3854a55a5ef01ccb380e2b40c6db1f47d74a67b62b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 106, '2026-12-14T12:46:38.597997Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x01113096cf0df4f831d0ec8a1b61d4ac280fb238b520c52ab904de1dd9ad23e87c8ef153d295d0177085483184232fc8e1733aeced8f8fc87f474d55badf78817e', 'b293e01d43bda2a2426f21801bdcc27f', 200, 1, false, '\x44d05958b76eef6e', 31, '\xff61babb734385be78c975214e10116799fbd4e20746a7b21502c39381bb9f18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 108, '2026-12-14T12:46:38.629465Z', 'aff673ad5e6ce86a', 'legal_versions', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x01119d735f92aa6b4f488efb0d055f737fa7e99ee8b9860c0ad62c77f39dd1a2d857a7708d96c71658c6a6a22a40ca15f7bc2c566919c3eaa18fe1931072e1a21b', NULL, 200, 1, false, '\x44d05958b76eef6e', 32, '\x40844a57323b319ac10a92b574585ae29300d009494e44d164209c8b170a0685', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 110, '2026-12-14T12:46:38.641918Z', 'aff673ad5e6ce86a', 'legal_read', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x0135f9d0a6eab00fe1925da1eb233597f1bb5dfed3cd815081b194580803f9792c62e8e3e02770cbd483cddb8431304a3220784c23dbf1a923a7d52a7d6eed5ff7', '7fd92549aba7e7a56a0876a108d5e9b0', 200, 1, false, '\x44d05958b76eef6e', 33, '\x65ef25d1feaa6dd7c5700d20787be6107414982fc39536200a2f4bce820b0eea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 112, '2026-12-14T12:46:38.651695Z', 'aff673ad5e6ce86a', 'legal_versions', '\x6b67ec6f011d79b6b2ed92285c797d5db51864630192daaf3b1b3999766247c8', '\x0173f7b46d6822494bfb6dc5d381700009260bbe356e16a65d739ae87f9e6116333308f6bbbd18c8bf17300aa288ebfbeefa0c84e10bbbf73d1468d836f8eb79c2', NULL, 200, 1, false, '\x44d05958b76eef6e', 34, '\x117bccff9e5b6be27da923245cfea2eb5dea9f4940670d179e6fb7f91146c34d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 114, '2026-12-14T12:46:38.658097Z', 'aff673ad5e6ce86a', 'legal_read', '\x6b67ec6f011d79b6b2ed92285c797d5db51864630192daaf3b1b3999766247c8', '\x01a418a9df40825af5be2316b30da4d930110b45038149554c9ca52304554e9968f948cc6e2fa1432301d7c092f454aaf7fc60ade3ad74b40ef7122c04e2d95f00', '94a7d5640a2eeddbdca1b73dc1e9278f', 200, 1, false, '\x44d05958b76eef6e', 35, '\x72728db28eabefde48eba80579217c0935dad0e3ebf35adb566fc712c06584ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 116, '2026-12-14T12:46:38.666513Z', 'aff673ad5e6ce86a', 'legal_versions', '\xf89060a779c8a15cb86e49f6723f7fd91456789171b84e88d2163c78464baee0', '\x01975aa4cb5616476559c594ef2f4e08b159e88a965386c69d97562115a778d81759317980fbaaff25ab352dae8188366e2732dee4a4a1fd7555b7bbec7b78e166', NULL, 200, 1, false, '\x44d05958b76eef6e', 36, '\xacf0af4accf7780e223d4d229787cab91fff84127568505799c0f47ad31bc1e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 118, '2026-12-14T12:46:38.679798Z', 'aff673ad5e6ce86a', 'legal_read', '\xf89060a779c8a15cb86e49f6723f7fd91456789171b84e88d2163c78464baee0', '\x01fb25b31b1aef3ee45691e6d5b32388c8953ec0771df5720e11946062444b84b23210b02973964c843fe158ba5d1532e9acb9b66d55229a888d14cea0883e5961', '10f8e5ca2dbbb632ef6634932aeb4a6e', 200, 1, false, '\x44d05958b76eef6e', 37, '\x970982e7543820ede0909102fcdc23ed8db3778fce0b80edf6eb19c37a430080', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 120, '2026-12-14T12:46:38.691139Z', 'aff673ad5e6ce86a', 'legal_versions', '\x5481e2d8956dc72edb43dac0fb5761b91fab086422535062d249891864d932ec', '\x0135acdcbe9035407a5558e5da3e5012e2fdcc54ba01d56fce84b31aa7ec13eb38db56388a3215cfe35eb338326a97ba44f163186664d642e18b690840c30a33d4', NULL, 200, 1, false, '\x44d05958b76eef6e', 38, '\xd229c2fa36a50f7c886a799a93b6adb4c1f2ba82d94025fa7499466888fb81cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 122, '2026-12-14T12:46:38.69784Z', 'aff673ad5e6ce86a', 'legal_read', '\x5481e2d8956dc72edb43dac0fb5761b91fab086422535062d249891864d932ec', '\x01866b1532667d52cd3a14282b6f31b45004d14e3686f13c0d97709879bbb5bd8571129621ab13b3517d2591a6e7647446ea393c98f572444280bddd77011cdc51', '4bbf71ceff36a874170a9471a62122a7', 200, 1, false, '\x44d05958b76eef6e', 39, '\x206c76df6ca46bf8dbfe75c2b54a4823e408e332dedcdfc2407f86a86476e087', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 124, '2026-12-14T12:46:38.729345Z', 'aff673ad5e6ce86a', 'legal_versions', '\x85ac278450add331d933a9f7c52b76123975918c85cc5ba6e6fe165d6bcc98be', '\x01c8d1d9d2eea7d886658080d31d81dfd2cd4b547a8c0566dcb998c2f7ee02b49b4654d8508a682cf815cbe465b7a0d8fbd7e615715ebeb58dc8b7fc252243e48e', NULL, 200, 1, false, '\x44d05958b76eef6e', 40, '\x99a9e5358cd7c2c06f8b46163a5c8695066e5e98c959386119a12240eeba0817', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 126, '2026-12-14T12:46:38.744789Z', 'aff673ad5e6ce86a', 'legal_read', '\x85ac278450add331d933a9f7c52b76123975918c85cc5ba6e6fe165d6bcc98be', '\x01dcfef569450a38e5054ed65b0c259628d1382381323a260272fdca4f1672615146ff45e28657550d323ec0a98f77352d943251ef17f6da11f3ad8d724b5655ca', 'eff0324c99f17b1b19dbf83fa89106fc', 200, 1, false, '\x44d05958b76eef6e', 41, '\xc32ac7928de34fafcd9a2bfae1fa9285321759247f11a4ed4f892fd97bb8635a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 128, '2026-12-14T12:46:38.766341Z', '0132400e05b7ec40', 'legal_versions', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x0198c4563777581a70b182664aa0e37b01274d0424793018b4f5296b33251ede191d1f7fa5b603fdb9ada020667872ad071b26e00db4cd5b5320fd22de87a6f426', NULL, 200, 1, false, '\xde40e429a3ca281a', 21, '\x0a98b89860e7252ed49fd203d08526c4cd4c3597c3f0d9cd7604fe9067ee6489', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 130, '2026-12-14T12:46:38.773469Z', '0132400e05b7ec40', 'legal_read', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x01a646e2a4dd566edd25b4afebeeda389307fcbaab082912cf873e3ff9b906dab4f9e9c6ec027659e6d348c88730ba98f8ee1e83f1a7fe70e163c98ed42f4bce40', '4ae395180a018eb5b5ba6a0ed0c7c99c', 200, 1, false, '\xde40e429a3ca281a', 22, '\x62762adb63e8af6b2cbb5584790b25dc63f30e87d9845d3591005ecf99a8f584', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 132, '2026-12-14T12:46:38.789865Z', '0132400e05b7ec40', 'legal_versions', '\x855aed21f1172f55261b8df26ef64f7e888f8e491da7a8d6ec822ce646d88449', '\x01b3f1609f498a9367857491c88aa28d6c2b30ca3cfe7a918a89d292ef9b81226de3f122286e2adf8bd9c471229d35aea518a0ff18240ed42534f4a92b5fb6776a', NULL, 410, 1, false, '\xde40e429a3ca281a', 23, '\xac8c85f08181971142e8b61832dbd20663a5e811160eaf51fe162aebe71b384a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 134, '2026-12-14T12:46:38.798876Z', '0132400e05b7ec40', 'legal_versions', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x01d8ddce34d78cbd184ec0287fcbecb7897efcb4c8ef9c8be0895084d038edf17e686a176968f5897207f2f1ac58d1f45b7a4024812f3deac1dc832effe40f5a6a', NULL, 200, 1, false, '\xde40e429a3ca281a', 24, '\x953d1fdc66611c77cdd54b35e50812ac3df699e46a21c2c965609c6e6fa85c9c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 136, '2026-12-14T12:46:38.807135Z', '0132400e05b7ec40', 'legal_read', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x016fb09263db7c89017c56a9896644001b6865bb37444848ed9ccb5c75a4dc4f48a05cce32f0aa28b1ba4148a585d7f2b0dd872bae4e90076a8a1d6cc1cb2105b9', '3b3b48780b22be997ba2bc7a2aa19914', 200, 1, false, '\xde40e429a3ca281a', 25, '\x1e960f4f6f2b2721bd9444012d7bb670bcde3bec225cc026f1c13b775273872a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 138, '2026-12-14T12:46:38.829459Z', '0132400e05b7ec40', 'legal_versions', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x010c72ee2ad0f2c3603b2a06480cfb1f2dc3b6aa3820762647b9016c0c2de9e4980e06dd659a078fc765e53b4b9053c844169aeeaaecaa1fbd53f7f3cf534171b4', NULL, 200, 1, false, '\xde40e429a3ca281a', 26, '\xef722d1226ced0a40952fcaf6aeba7ec7c703aac1e3dba1616be29bfbe2507a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 140, '2026-12-14T12:46:38.841052Z', '0132400e05b7ec40', 'legal_read', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x014dde48c39b81605cc67338419dd93f2b529511a6db43d6f8b31047e63519d8aad3c7a742593772d34401efd3a10cd97840d80ba1b252f2763fcbda08f4f8a779', '2e23c4329cdf263df2ef64b9abf88aed', 200, 1, false, '\xde40e429a3ca281a', 27, '\x363797b8350e64b4be1d8427f04a18eec946872d70e3d25fa6e667ecd6f50977', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 142, '2026-12-14T12:46:38.862507Z', '0132400e05b7ec40', 'legal_read', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x01473fe5ae6edc05987fc0e928ef52d2cfa325812d0460374934c2efb6422270a58791dcae05de716445addced4c04eb51eed8d368babbd305fb61387b0d18103e', '3499154b4f1909ae2459b8895be00ec9', 200, 1, false, '\xde40e429a3ca281a', 28, '\xd2cb3642e176aa08f8441ecaf320551a6efde6451a289a10fda2d65f9a9e2316', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 144, '2026-12-14T12:46:38.871652Z', '0132400e05b7ec40', 'legal_versions', '\x299af2ba6603b9eeebfb332ca9c6ae8aff27d6a4d4d480bb8e9baea9e75b77a5', '\x014efb5e5d7d8b0c6b3a4957e9951f3c3780f6e805c006c26fe631d2e7daf9e8ed8bd2b63f2de3eb414f8b251af96e0d1cb7697b81366a15cd68af9555686c372f', NULL, 200, 1, false, '\xde40e429a3ca281a', 29, '\x7a19297db9689566af003812123391976212970c97cc14cbf531e6d8853c47f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 146, '2026-12-14T12:46:38.881517Z', '0132400e05b7ec40', 'legal_read', '\x299af2ba6603b9eeebfb332ca9c6ae8aff27d6a4d4d480bb8e9baea9e75b77a5', '\x013c45bfb08ae3e91525489f14bb86b2a6c1af831a6295bd45fe282e8cb56567c27ab7549dfb5c63adcd2f5c5db46d45df5bf04cfc7d070c1761e73014dd24cb27', '0babb2d2f8c56aaf4def78a252c0e29c', 200, 1, false, '\xde40e429a3ca281a', 30, '\x5f249fef8b0d3c5ebbe5a1c4bc3913b50a1e9452aecc0037e7fcd58aa918b3e8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 148, '2026-12-14T12:46:38.890105Z', '0132400e05b7ec40', 'legal_versions', '\xaf1dd9b5d63bb37fdd3071213d40328a37f5ed74de667a05405931c68f7a63f8', '\x010633fd3ee6295e53be617bbc416a99a18d818eae70a4bfeace05508c2f47db2fa16ec9cab1d01942a3b4eb1e7a0dbd84609f9a4ecb8ad0a7e2f3c91fbf18385e', NULL, 200, 1, false, '\xde40e429a3ca281a', 31, '\x745451258a37a0feb3d955fbc212fb8c4c877ea5fcfce3f19054f3dcbce28ab9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 150, '2026-12-14T12:46:38.895704Z', '0132400e05b7ec40', 'legal_read', '\xaf1dd9b5d63bb37fdd3071213d40328a37f5ed74de667a05405931c68f7a63f8', '\x013488edc54aaaffb1749042873b2ca1eff5ce2ea278b048850afd6d4aea9bd93e5c4a8e4390a78044cbd81b1ecc03fd87bc4edde8894aa4778b5f855c1ba742e2', '7e9cb7770813d9e6ba1c897d19823e5e', 200, 1, false, '\xde40e429a3ca281a', 32, '\xfc1f5f3a4872aa12406f2b0fac16d3f1904dd11a2390a2a294324211922bcf85', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 152, '2026-12-14T12:46:38.908292Z', '0132400e05b7ec40', 'legal_versions', '\x0c33ec970d526afd0ca516f6cd8345085a865b077545582311238fd8dbb0d148', '\x01605a67ca367f89053d007252b53d84ae4cd1cf852db0bfde70a6a3d8c04490450b024845a64ebf33da31640a5744bcf9bc900a5f6bd2db66769779cbb5f2f742', NULL, 200, 1, false, '\xde40e429a3ca281a', 33, '\x47556e0f1af3671c3705486bbed27dba0b1eb21610ac7d2209b1b838faeae1df', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 154, '2026-12-14T12:46:38.915713Z', '0132400e05b7ec40', 'legal_read', '\x0c33ec970d526afd0ca516f6cd8345085a865b077545582311238fd8dbb0d148', '\x01b0fac91d66fe045d3ab3e2968c9de98286c7e68c0997a0c9b61dbd51964eff9cd281652a0cbe9cb26e772e8716fb3ada7891cf39571fbacb50b9270812e28d45', '56797faf3bdaacd57ad8df0ee1e48e60', 200, 1, false, '\xde40e429a3ca281a', 34, '\x9e75797f91e9d25baa067932e6af3803fa2441d104365cf796205cc38104d30e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 156, '2026-12-14T12:46:38.927027Z', '0132400e05b7ec40', 'legal_versions', '\x28169656117faa100cf801aa0fef81c6bc3b9f5c2e84e0439a604cef9c307458', '\x0145f4915a1648cb13b092260cd93501a121a24eb6376416aaaac2a2dad4532e79a3a04966c27be24443877fc3de9902378cd564d849b55839c9c4ada2a36122ce', NULL, 200, 1, false, '\xde40e429a3ca281a', 35, '\x51782235846fda24c4c4f21d4ac51262f790f9e82aa549e54f591e66c858ddd6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 158, '2026-12-14T12:46:38.939172Z', '0132400e05b7ec40', 'legal_read', '\x28169656117faa100cf801aa0fef81c6bc3b9f5c2e84e0439a604cef9c307458', '\x017a2cedb35deb53fd495bc8b056587684cb180962795aa9eea8595d907383470adf5b7a54866300a388b40cd638daa01134ee5dd27cce415af299ee14ab6caa78', '8e95d22b20e53165ae62fb0ff8a7d458', 200, 1, false, '\xde40e429a3ca281a', 36, '\xd5b8b9efe4e0fb97d5751481b619123537fec04d8bd8cd02c8c81ff3542627c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 160, '2026-12-14T12:46:38.94963Z', '0132400e05b7ec40', 'legal_versions', '\x922902f0df66e467ddc8c9e209327461eeb9cb218f7f5f8d8807f4fd4883abae', '\x01163ef5656e87ee9bc4a6094446f98f220816c64ec094cb3bcbe66943a3afaf4253000b86799b30d3a1641b91127f92d30f49e866551948286af60ecf6c094adf', NULL, 200, 1, false, '\xde40e429a3ca281a', 37, '\x6bbc8b8a732561b623f6e302922ebca7f1d1ad3961373fbf2b01edc8385a3b4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 162, '2026-12-14T12:46:38.957594Z', '0132400e05b7ec40', 'legal_read', '\x922902f0df66e467ddc8c9e209327461eeb9cb218f7f5f8d8807f4fd4883abae', '\x01d56daf4674b89dd8775222aa9be908c0bb44bacd3c77e464a175bb53ff6ce3bc8fba93395cc4a41f1fcaafd6621e2d022c13d4c2fc91e915b51d262165926483', '3fb9c3b4930f530ab0ad6d0ad4a4beb3', 200, 1, false, '\xde40e429a3ca281a', 38, '\xc48b283261816230fb9d9d031b5235c3107657080389916af358889d479f34a5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 164, '2026-12-14T12:46:38.973534Z', '0132400e05b7ec40', 'legal_versions', '\x669c292f3f96412e43fa9afc46d66ef82fe8048f89ba0eb173c798424cb2569c', '\x0151a4539da631daf825616f5b321c705b2ab80ecedb3b0b8365b1e6d3bb95d0371b9f76107a8d2956af8f01877add91492564fe55f6deae3ad54284a13d0bebe3', NULL, 200, 1, false, '\xde40e429a3ca281a', 39, '\x4480ff9c9a47d07e6f72f726b6379ba13baac8993510e0fefa664805bc8fc621', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 166, '2026-12-14T12:46:38.981636Z', '0132400e05b7ec40', 'legal_read', '\x669c292f3f96412e43fa9afc46d66ef82fe8048f89ba0eb173c798424cb2569c', '\x01ad1ef52467343319ef7f371a4ef3bb9d93323ba465cfadab3de010df31603b87e6ff4ec6a3faec0c905a8169f39be902d8a440b4023f296d84bb13b467d72525', '2d31716143d48d755a492167b1032652', 200, 1, false, '\xde40e429a3ca281a', 40, '\x675fabc9d209260a31ee7b39f0d59fb4afa95c324f73afe1e88cec9bd413964b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 168, '2026-12-14T12:46:42.960348Z', 'aff673ad5e6ce86a', 'create', '\x5a51897daa7e566b4898ce9c9932859a5aecd3d160c0edf3a06569a259936b2e', '\x01459bee8cd36df32ab2a6b4fb97b39e38fa1d65cc624dc0fb7cbc6316ddd4fd9b7d4fc75e06129ff95a4d6fbaf32455cdc61a7cc425be7e136aa610dfacc77ee7', '640494094e14b0a03de8d67632b8d9a3', 201, 1, false, '\x44d05958b76eef6e', 42, '\x26aa59e447bd53a0970125c7635bd8733733108c4a700f57983c24dbc0e500fc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 170, '2026-12-14T12:46:43.020632Z', 'aff673ad5e6ce86a', 'create', '\xf2dcd83e0b35b47495cc296e6c86d0779048e7b239561cd5ed1f851ffecd006f', '\x01dd4485076afb07f2300a07dd412e50a5b5ed9600415faa8fd58e97b8c8c67cc285f80dd4e8f8138994c9ea13398f929c43a186c6cb6c47b4632145ff43eff231', '41983622550bc47fddca10451891a161', 201, 1, false, '\x44d05958b76eef6e', 43, '\x1e3dd97a33ae0cda381f6761be4e256f4a533f12d500e295eb4c9765f82e609d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 172, '2026-12-14T12:46:43.048521Z', '0132400e05b7ec40', 'create', '\x8cc7267cba78b56aba5ddb486f0e32d88d3e2b20d84cc8711b7768908cb1eab1', '\x01e42aa3ad6f77bef14673d95566705ccc2c61cc605a48229c1bc25e0175d249c7108233841bcee6d30acaad2aa5a973e7e9ff828b60a54af7396316baefed615e', '0b695d098c28c2e15e04928130b2d7f4', 201, 1, false, '\xde40e429a3ca281a', 41, '\x04e73125acfe7dc175586fdf83e37bcad43b6310e8f96abca0a83a581515bc22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 174, '2026-12-14T12:46:43.076268Z', '0132400e05b7ec40', 'create', '\xf0d3abeb27acabb5a0a6f8fcd9f8bc35e2205d7819eab51decf6b95ef708ede2', '\x0187506b1d1a142b1490fb8467444148a02df536cf5aab25312979516f277824f8d4dc4edda28ea188eea6e7335f33c9e1a30763a50258c24074f48ba43a163153', 'e6495c6d3b44380e981f30ec31261d80', 201, 1, false, '\xde40e429a3ca281a', 42, '\xd141df153764dd9609f31288a7e6a9084bee6ec45e59d19bff938e847b4a83cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 176, '2026-12-14T12:46:43.104046Z', 'aff673ad5e6ce86a', 'legal_versions', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x01b7923a2017867c645a5b846002dff33c6b74fbf6de85e9e65445e2ad595b8688b88a89755ead1247beb7a06dc9eefe02ba07d955ae14587fdb3ea42691448ac9', NULL, 200, 1, false, '\x44d05958b76eef6e', 44, '\x2167a435b3f4098d249b1075b00b37248210999a5255212325e87f64d7bf2ac3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 178, '2026-12-14T12:46:43.111623Z', 'aff673ad5e6ce86a', 'legal_read', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x0169b2c136b4ca2720ea5f57b49855daa5d90cf552dc5736ba94d76ec43002cb10b8a07abed6743a1453802cc1390d6c0212e3774dbaee322b1f2b08c585312d6c', 'f431120a85262c16953b649da84a76e6', 200, 1, false, '\x44d05958b76eef6e', 45, '\x6e470a2892c30419ab87d551f7043b53184260fbfde0c8a9c10fb474cceb379d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 180, '2026-12-14T12:46:43.123815Z', 'aff673ad5e6ce86a', 'legal_read', '\xbdf6af348635588d06bbbfa9a863222dc6f147780eded20bb3874478844dbb32', '\x01f4ebded673eba8fa531ca7d5a7296c5fb8d4ca58adb2ab8cd0f12bbb1d75d5c6982534d3116190331533e0eaa6ece20b6beb832d80ac8ba0a893fb527dbb4338', '7377ecff068f713011b11723526aeb2d', 200, 1, false, '\x44d05958b76eef6e', 46, '\xd8a81a116a29c95d3ed2bd1385f4c264067c8157a1e7d8b6342a62a78e27c5dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 182, '2026-12-14T12:46:43.133527Z', 'aff673ad5e6ce86a', 'legal_versions', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x013730ac26bc0876a5b8f3b91e50d2977f88b91b582379934fadd339407e7af335aec4fc40565dcdf1bba619a8d379aab7d5eaeec522f043235701d3a7e8126cb7', NULL, 200, 1, false, '\x44d05958b76eef6e', 47, '\x8529932d10ffa882f34cbe266fd96a6e3154224c8c840b28c72d9bbea932cbc0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 184, '2026-12-14T12:46:43.141932Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x01b35f0665b1e4aacc5e092af197ecab652ec2d9eafeb3e17017a9b453f7633cbb52427e83af0ec79225cf28661e981e92261201f589a9ef327b68a12d20472125', '668f1c094546aed9c023eb49188ff71d', 200, 1, false, '\x44d05958b76eef6e', 48, '\x076afb2fcf37314bf32d2db8b6bce1d1beb1934f0ed8c51266a9f0e2c1f56c84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 186, '2026-12-14T12:46:43.159811Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b12fee18f94e902e47d44098f7412609d914e3f97675b8cd7516f09f51a50eb', '\x01c38cf13152d08660a30ac5b611ef9725400ae348608cc7ac776f70fdf38b4c5cd4a8d340fae44d0bdde4eb63fd8495ef3c006d89c034469dd38161bb0f28c170', 'e32b1e6a6c303666c92b8e1024ae5995', 200, 1, false, '\x44d05958b76eef6e', 49, '\x57c19b06ba43d7ff0d1724c642b136b465e4581983f8b9002997126dd4b228f8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 188, '2026-12-14T12:46:43.179532Z', 'aff673ad5e6ce86a', 'legal_versions', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x01b8a0946819ac6f8869737449ba6356b8fdd95508360675a338b95d0d8b9c25236e670c01f039a38dc860030387a623a6cef44d42d93e4d148767a666deda88c0', NULL, 200, 1, false, '\x44d05958b76eef6e', 50, '\x95e2e2fa57472d8b793dee1b0d85ae086578b7f02c28d5f1affefd2c7b62bf3e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 190, '2026-12-14T12:46:43.187042Z', 'aff673ad5e6ce86a', 'legal_read', '\x8c849bc0e2744b40925ce56e65ca2173b1b01795639e752e124fcd031d911799', '\x0122f821fa7bc8cd1c4ce8aced228c76d614cfa3432de8a91540bb94b6b296ca900f6126c801c5608f2c15dfdb47ebbce429ef70fd5863e66b6ef734b0dd0bfcff', 'e23c672ddf8c634588f9f2e28c9e101a', 200, 1, false, '\x44d05958b76eef6e', 51, '\xf549a50d0b8cb579284b3fa8fd7285853615ec015f32d901a58a228759e777b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 192, '2026-12-14T12:46:43.228269Z', 'aff673ad5e6ce86a', 'legal_versions', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x01e8e6d2e4981b7296a754c19c4af84bd3a4ccd3bd3a69ad9983ab1e63d232dec0237c300f66b81cedaeef7ed3e2cf0a15393f71b08b982d1514fb516b8de669b4', NULL, 200, 1, false, '\x44d05958b76eef6e', 52, '\x61887e51b50ef7fc428ba054e2623fca275097b26df8f1ade45615bbc825a5c0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 194, '2026-12-14T12:46:43.24716Z', 'aff673ad5e6ce86a', 'legal_read', '\xe685f08d7fe16a6f476dfca6c4e8f0a609d6afe0b25c0502fe0be28dfa708bed', '\x0197961534984f32d970ccccab4bbe486a35df0a5c6fc4d13e8cacdba2c0a27784d0bf7226d72eec4c4e590fc2d0e98c53d6f2dec6b124ebd92efde8610f087603', '2cea241af20e6375e5e5e4393a064b06', 200, 1, false, '\x44d05958b76eef6e', 53, '\x5446db2c8d9735bb2712eadd0df0caa46dd83fa5380f8bec66c59e3f3eb91acd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 196, '2026-12-14T12:46:43.266461Z', 'aff673ad5e6ce86a', 'legal_versions', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x019f05abb3df98caf0a261e9626f86b1c7edb6ff7aabbe3e5aaaa2ae54e67957ada3770b86b8a3a80ed050a4dbc33a3d3c447bb28032ff6b714a05fda63581f7c5', NULL, 200, 1, false, '\x44d05958b76eef6e', 54, '\xbaa2be424ba71dbb051a109d4d1573af0c040e01e4b6c7cea0ee16ff0830055a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 198, '2026-12-14T12:46:43.273481Z', 'aff673ad5e6ce86a', 'legal_read', '\x2b5a89c34fd17f7b83b5b0f9d019beb742cd3c75f4089f3bc77b731201c0dda1', '\x01bc93142573d35fe4adccba83b19b3bf6af44da04df88328fa113036a3e20c723c1a20b310f128443add6a40ab8d2f734c95a04a6a96636ee3e481f522e2fbbe5', 'b293e01d43bda2a2426f21801bdcc27f', 200, 1, false, '\x44d05958b76eef6e', 55, '\xd424763bdf487eeb01a6e6174e3b401739d76034be178e469e13a97f40df8f4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 200, '2026-12-14T12:46:43.299335Z', 'aff673ad5e6ce86a', 'legal_versions', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x014d79c6d2b7e4c726bcff5eac0aadc5b3c1ba5b71f614d29a0b9e7b82e39cbaed57ca99d051b7061021173f80bec08467bc2c62026cefa131f8e913097fe43154', NULL, 200, 1, false, '\x44d05958b76eef6e', 56, '\xc7f62d0009c720677d8f96315016db4e9906e54d088b555682224f08d49a9583', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 202, '2026-12-14T12:46:43.311782Z', 'aff673ad5e6ce86a', 'legal_read', '\xc4c7fe7f69c77294873269192b265568152e682b0fa7dd6a4e8b6849ee460a25', '\x01ec2474a4c1da9e81830dd1ceeed62489d67e567011e8bfc2b075006720df1902663fa93515bcb38319ec6a416cb4a389d9c554c7ee88a98f8b52220ad36d0044', '7fd92549aba7e7a56a0876a108d5e9b0', 200, 1, false, '\x44d05958b76eef6e', 57, '\x68ae9fb4ad70513147353daaf8c69dd94be19e9e4871caa1ec0a98eacb0f1e5d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 204, '2026-12-14T12:46:43.321012Z', 'aff673ad5e6ce86a', 'legal_versions', '\x6b67ec6f011d79b6b2ed92285c797d5db51864630192daaf3b1b3999766247c8', '\x017a851396c96a83b0c6e20dda5076f3f839ae0606ed4c3f17a0938c77a48c14aada0b7f908987382ef5225d5eadb48d91c5ee5dad20bc3210a972c5c28e789576', NULL, 200, 1, false, '\x44d05958b76eef6e', 58, '\x525ea8b3be87fe73ef818d205a6a554e6225fd31c2a89a6bb66f0f0b95be5024', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 206, '2026-12-14T12:46:43.332056Z', 'aff673ad5e6ce86a', 'legal_read', '\x6b67ec6f011d79b6b2ed92285c797d5db51864630192daaf3b1b3999766247c8', '\x011cdf2bcf371c9f3c40b0f33a7690d7b01da2606e4fab110f905b801b102870b5e875c16b7f7d566760508d64e1301930260e1606ab2da036128ab9d77c93876a', '94a7d5640a2eeddbdca1b73dc1e9278f', 200, 1, false, '\x44d05958b76eef6e', 59, '\xe0122b05da61b54590b79ce3586922d6bed1b2c3eb5b3fbcaa61f0983ed1b3ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 208, '2026-12-14T12:46:43.340791Z', 'aff673ad5e6ce86a', 'legal_versions', '\xf89060a779c8a15cb86e49f6723f7fd91456789171b84e88d2163c78464baee0', '\x0163f6e224587691e721329a69bc0f8a1524f089694627507160314cfee32d2a5784c6e10a9f46e0fa2465899257c1be2665742f7b7a931023ca9fc6b33d48a667', NULL, 200, 1, false, '\x44d05958b76eef6e', 60, '\x0743d514c5c370c625f1568d01aaa17c1843f5bc78b5a278c9b9d269c4116d6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 210, '2026-12-14T12:46:43.349586Z', 'aff673ad5e6ce86a', 'legal_read', '\xf89060a779c8a15cb86e49f6723f7fd91456789171b84e88d2163c78464baee0', '\x01762441ede8f91f9d90f4202c292e2c2a180e475d124d002eda882ea3480d58d3cfdf51f429537708ac72e29a506b56addb4d5cae5a31c03c38d95bc2ec70de97', '10f8e5ca2dbbb632ef6634932aeb4a6e', 200, 1, false, '\x44d05958b76eef6e', 61, '\x247a1bef57b762665c1550cc48bec029549fbe694026cfaf17bbc2a2156b5332', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 212, '2026-12-14T12:46:43.362833Z', 'aff673ad5e6ce86a', 'legal_versions', '\x5481e2d8956dc72edb43dac0fb5761b91fab086422535062d249891864d932ec', '\x016f690c5d827660e5ade6f29bd82fac1f30f522c6e6da646abeedce03c0a92027213837b3e3dc952de811efb33a969edf983c806aaec6a96e1bb4a6e215c96b0d', NULL, 200, 1, false, '\x44d05958b76eef6e', 62, '\x145a9c0b501984bf5fd58156cb1709b13f9c2e7b52132fb80fe2343c67992491', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 214, '2026-12-14T12:46:43.369844Z', 'aff673ad5e6ce86a', 'legal_read', '\x5481e2d8956dc72edb43dac0fb5761b91fab086422535062d249891864d932ec', '\x014e6f761c0c37f9b668225c0d12c79484cca6fe420dc80e2b0eec36d7c01772bba3124a742d274dabd800c0d5e0e872ac2f1e8c7b03b5ec85ddcddea64df8631b', '4bbf71ceff36a874170a9471a62122a7', 200, 1, false, '\x44d05958b76eef6e', 63, '\x5043bcc54ccf1b689bab289cfaaf08fbb5d20003669ebd79812a85c9e395da55', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 216, '2026-12-14T12:46:43.380611Z', 'aff673ad5e6ce86a', 'legal_versions', '\x85ac278450add331d933a9f7c52b76123975918c85cc5ba6e6fe165d6bcc98be', '\x018e1ad2fa235fd1742480b33023ff37abcf070b9eb38605c335ef3a72bd65275152ea056f2e7b6aa8354b68c535f013c9b2a8fa95bcc0234fcb8ef0684295e7cc', NULL, 200, 1, false, '\x44d05958b76eef6e', 64, '\xffd7eef76f1c81c105169b1dba635987f3792953dbf543dae2464005f7bc5e82', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 218, '2026-12-14T12:46:43.390871Z', 'aff673ad5e6ce86a', 'legal_read', '\x85ac278450add331d933a9f7c52b76123975918c85cc5ba6e6fe165d6bcc98be', '\x013e2c5e0b5cd1c7ac5e37abe649fcb36534466a41daeade83fc666ae9b4e48025ae13798966b347ee3d99288867890c6993495be4aa5a1fb0f33331f30a9936df', 'eff0324c99f17b1b19dbf83fa89106fc', 200, 1, false, '\x44d05958b76eef6e', 65, '\x566fe9fb252d43fb66a5f99623cb01a42d32d48247962287d6c0b2be6b61b35e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 220, '2026-12-14T12:46:43.399938Z', 'aff673ad5e6ce86a', 'legal_versions', '\x5a51897daa7e566b4898ce9c9932859a5aecd3d160c0edf3a06569a259936b2e', '\x0124ae5c0dfa06330912a860d4317ecd7a48988885fdfb2146ef5bf892ebddc905f9ec5a24e2b47b85bf91c59a11180dcb0a2021ea7d6156f3aedf6de3a31bb096', NULL, 200, 1, false, '\x44d05958b76eef6e', 66, '\xce52589c901e0596d7f413763ac34347ad114591b2cdc8a963cfd01268382a48', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 222, '2026-12-14T12:46:43.406234Z', 'aff673ad5e6ce86a', 'legal_read', '\x5a51897daa7e566b4898ce9c9932859a5aecd3d160c0edf3a06569a259936b2e', '\x0146abaf846db40e8b15b60ec25ffae0f5ea66ddd5238b907fc9930eba2477631d0b31e9a6409b808d389ef85f7fe6e4d1a67826aabf6eae09b3f5c97a756f268b', '640494094e14b0a03de8d67632b8d9a3', 200, 1, false, '\x44d05958b76eef6e', 67, '\x3340363f4c792a1617c89010beeb0f9abfc1a2a523e2732a343addedaa3b15f0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 224, '2026-12-14T12:46:43.415667Z', 'aff673ad5e6ce86a', 'legal_versions', '\xf2dcd83e0b35b47495cc296e6c86d0779048e7b239561cd5ed1f851ffecd006f', '\x01d121bb62e97494a6306d22cc5832175e50c98086f12f3d989712ab8a80c8c2067f08653b771e41aebe97eae37da38311be0438b72836eb9725b66a251a2914c7', NULL, 200, 1, false, '\x44d05958b76eef6e', 68, '\xff65c2ade7fb1f729ae336eccf2cc75bc08a28cbf6cfb40f735bacda6ef6bc57', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 226, '2026-12-14T12:46:43.423105Z', 'aff673ad5e6ce86a', 'legal_read', '\xf2dcd83e0b35b47495cc296e6c86d0779048e7b239561cd5ed1f851ffecd006f', '\x01486c0ba8a48383e86e51e6125b9aff92d4f80ad3bdc2fc6bd065b5fd4a1c754fa39963c3bdf4baa0d5af4d798a2bd257317417046ac1c94b27ef11f056c70ccb', '41983622550bc47fddca10451891a161', 200, 1, false, '\x44d05958b76eef6e', 69, '\xe0e3e3ba63340fd75c7105da9de2b39e3dd6d7389ad1c5bbc44c4281d759e9cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 228, '2026-12-14T12:46:43.44116Z', '0132400e05b7ec40', 'legal_versions', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x01ceb447302ebd5d8569210e31c866ddd531e933f84c91737d71c5489d861b15d88c71d51896287c4301b83baeb6d15318ca7e56c1c5772a225b17b1a2004da8e2', NULL, 200, 1, false, '\xde40e429a3ca281a', 43, '\xea31e0797d4bb950810163998966156d7c2e7d7a3c2d28171bafc18790fc74ad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 230, '2026-12-14T12:46:43.44976Z', '0132400e05b7ec40', 'legal_read', '\x0164dfb37d205bc62f56c2aaa1b3ed362e45f5e4cde37715dd38ddba743f0df2', '\x0156ffd1897402432f54a26a185e00f302af0f5848539b17ee114e1492c08b0127d8a4daf84123df4de30f113718bb47e5fa2c4d583d9278a188d6e9fa4f11f34e', '4ae395180a018eb5b5ba6a0ed0c7c99c', 200, 1, false, '\xde40e429a3ca281a', 44, '\xb9c0b3db00802336b59e9ad9873a851a5d83b1d2bebeb283519c96fc9f09e402', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 232, '2026-12-14T12:46:43.487299Z', '0132400e05b7ec40', 'legal_versions', '\x855aed21f1172f55261b8df26ef64f7e888f8e491da7a8d6ec822ce646d88449', '\x010826164116a4d1c6ab99bea7728c1fa364505e55e21ca66a1b3dc4f0f7e433e59f2660051344ea0e8e09e537e3cc55f9587eeb66605712c5cfb21d63154af50f', NULL, 410, 1, false, '\xde40e429a3ca281a', 45, '\x59aa773dcb7077fc1d49d95a678ab93912ffd29804f2305b2158bdd1661e8a6c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 234, '2026-12-14T12:46:43.49393Z', '0132400e05b7ec40', 'legal_versions', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x017cd08fb3f87d405fd061f67bb3b128d5147fc741a44ef782adda296473a6afc6c0b89f094bc1f01b3dad31ced73e7bd2af782518331bfa37fe1ecbce0121e9fe', NULL, 200, 1, false, '\xde40e429a3ca281a', 46, '\xf967cea9fb91f911cc7c85c6b995687bc3e62501795a12ab2257c0ee00897087', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 236, '2026-12-14T12:46:43.505465Z', '0132400e05b7ec40', 'legal_read', '\xa975819b08750f8167a4382dba668391294d0abceee198955f8213ab5165d341', '\x01f2ad8708572c56f4ced4ecbe767ac4c813474e3f5bb74542cbef019f57f533698008597a0fecff0cdbf09f744fd9375fa05377990f60627f554fd5eec28f4690', '3b3b48780b22be997ba2bc7a2aa19914', 200, 1, false, '\xde40e429a3ca281a', 47, '\xbe312312a0c2c8da707222eaffd89a5eb834cc42cf551d04b47276d6aacfd2fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 238, '2026-12-14T12:46:43.527998Z', '0132400e05b7ec40', 'legal_versions', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x018f9374e70a7b8afac6c2a4cbf665a148eb058a0d12b19de09719c44f880e4440058ca817f9cf0dca2353270944bac5264fed31a0ac5c71e6cb101df36b7c8e7e', NULL, 200, 1, false, '\xde40e429a3ca281a', 48, '\x3de68bf7d7a73644608def8f512eafdb548c6e6671974b476d04bb0aa6b2d17d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 240, '2026-12-14T12:46:43.549906Z', '0132400e05b7ec40', 'legal_read', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x016ac5533c011be3fdc3718eceb213e6343b63fc60a82d1c71d380cf88152962517fa2441fe4552ecfa53e74719ff6ae8e6dd49d269e95fbbbf3471b449b8ebec4', '2e23c4329cdf263df2ef64b9abf88aed', 200, 1, false, '\xde40e429a3ca281a', 49, '\x93fc72aa15bdc208c23e2238fa1650d71d106708dd1c4905720b68b3d9898bb0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 242, '2026-12-14T12:46:43.567004Z', '0132400e05b7ec40', 'legal_read', '\x01abe3766ca1e6de88bf0fe21069fc2c69e313f57d0bd8c289694f04a41dba6a', '\x0127ba2a3b4c369049a943689d9a5f06e370aef90102b7c441833a5dc9d71b7f113c763590bfd0b679b686a487472bedfd1b486cf506e73ae7fddedfb10798593c', '3499154b4f1909ae2459b8895be00ec9', 200, 1, false, '\xde40e429a3ca281a', 50, '\x5efe69276794f958a751fce556e79a5d5f508a3669ed06df45702fccf4bd6e63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 244, '2026-12-14T12:46:43.576734Z', '0132400e05b7ec40', 'legal_versions', '\x299af2ba6603b9eeebfb332ca9c6ae8aff27d6a4d4d480bb8e9baea9e75b77a5', '\x017cd142230504f1a438ebfb214aed3fb3ea3e6e60dfbf5e4610e1209b91e425ea36347e2e937c7113e05d2df175827e992a8ea706e49fd9ebe0a0d6ccc2f35a10', NULL, 200, 1, false, '\xde40e429a3ca281a', 51, '\x6ac0271ed535d6bafd2961c11ea5ec5161922137e48909d0d5dc9335abc02313', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 246, '2026-12-14T12:46:43.590971Z', '0132400e05b7ec40', 'legal_read', '\x299af2ba6603b9eeebfb332ca9c6ae8aff27d6a4d4d480bb8e9baea9e75b77a5', '\x01ac66eeaf72917ec81b5710909e08c77935ae14828e9194a180425d7407281ea51f382e11603f1d2f2413a8ce21bbe94bc1d0f7389253ee01442cf1dfe4ef23bc', '0babb2d2f8c56aaf4def78a252c0e29c', 200, 1, false, '\xde40e429a3ca281a', 52, '\x460ef645455427fd73b3098b3f13ea695556512e8c7363877152537f898f6855', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 248, '2026-12-14T12:46:43.600996Z', '0132400e05b7ec40', 'legal_versions', '\xaf1dd9b5d63bb37fdd3071213d40328a37f5ed74de667a05405931c68f7a63f8', '\x01b3a02fe270f2240c03efbe3bb26a0927d154b53e9efc55c7019f855bdbe96671c130fa58ec8046d731b8aa0c907fbc8e57a6e0ee30f040390cd20a8b87cd1858', NULL, 200, 1, false, '\xde40e429a3ca281a', 53, '\x93edd22e0be47f239c5627c07efbb3847a34fce23f74fc64ded0ed66db1d1d2f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 250, '2026-12-14T12:46:43.607108Z', '0132400e05b7ec40', 'legal_read', '\xaf1dd9b5d63bb37fdd3071213d40328a37f5ed74de667a05405931c68f7a63f8', '\x014469a4303998367b49d47ac61ad7f5330e93177d6982d7be1c59c812b1c4a8d893c659020b05d1233fd9c01058e6f0b3f92c5578d68ed6927dc4c901c2e1cd99', '7e9cb7770813d9e6ba1c897d19823e5e', 200, 1, false, '\xde40e429a3ca281a', 54, '\xe26088dc14dd846542eb21f42cecb71c73158ef5bdfccbfbc125148cb557d808', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 252, '2026-12-14T12:46:43.631556Z', '0132400e05b7ec40', 'legal_versions', '\x0c33ec970d526afd0ca516f6cd8345085a865b077545582311238fd8dbb0d148', '\x014da0fa245a2e7826fb316e8ec445bab01e2a3dfc38a02a1c676e1f62fe2f552aaf9718e3310e358b50cf87fcf24932fd64d485318d420312878009eea82d0cc7', NULL, 200, 1, false, '\xde40e429a3ca281a', 55, '\xc11bf11c90cb5c8a9a35e357ecd08697be2a8bc03547139bb35c473837339a1e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 254, '2026-12-14T12:46:43.63832Z', '0132400e05b7ec40', 'legal_read', '\x0c33ec970d526afd0ca516f6cd8345085a865b077545582311238fd8dbb0d148', '\x01b002ff7c5df214ef5e2eeb2bb1b039eaa6809cfc969978958b7655dcd85b36d9f4678874da8b6b7a4371b3bf4c276a00b5a93684fdffc3c46d396383230670ec', '56797faf3bdaacd57ad8df0ee1e48e60', 200, 1, false, '\xde40e429a3ca281a', 56, '\x35bf9548d0b037fbce4df74976585f8d068cee110353abb801d2292c3c5ae088', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 256, '2026-12-14T12:46:43.654106Z', '0132400e05b7ec40', 'legal_versions', '\x28169656117faa100cf801aa0fef81c6bc3b9f5c2e84e0439a604cef9c307458', '\x01a64dae739f3e2da6afd0bb7ef9aca5741c6ebab9ec6814ada7305339a89d57f0323b379e1dfe8997ae9c44291a7521d61b96ba88df5aaaf77c8b45350b12f40d', NULL, 200, 1, false, '\xde40e429a3ca281a', 57, '\x77d9c28d1b11bbb28c99cb53ba9288b323d249279097912f70ab4e973b1bf1fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 258, '2026-12-14T12:46:43.66281Z', '0132400e05b7ec40', 'legal_read', '\x28169656117faa100cf801aa0fef81c6bc3b9f5c2e84e0439a604cef9c307458', '\x01b09e8a01a2d3efb23c9856c27a1cf9293e7af52454ff6597cc969362651623e15ba1f501afb2565c000abc3fee70968f4cd346879d3cd9618efb38c2538e1b9c', '8e95d22b20e53165ae62fb0ff8a7d458', 200, 1, false, '\xde40e429a3ca281a', 58, '\x2f8dd2d54bb1a21cd023546a93b58f9e55183989a644a6fa4d0bae45cb63352b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 260, '2026-12-14T12:46:43.675038Z', '0132400e05b7ec40', 'legal_versions', '\x922902f0df66e467ddc8c9e209327461eeb9cb218f7f5f8d8807f4fd4883abae', '\x01b4abd83e7aa435e84135d2a679c1edaf14f784ded7db8484ca5c1f9ba8fd27cd3d8c14737d3af8524a095325c0278a87373153b7081f7d2f9f0fbc705950f415', NULL, 200, 1, false, '\xde40e429a3ca281a', 59, '\x0a9ef6929694fd4f66d340ca74030853143a5281a315795fcb39639e7dcbfd6e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 262, '2026-12-14T12:46:43.68068Z', '0132400e05b7ec40', 'legal_read', '\x922902f0df66e467ddc8c9e209327461eeb9cb218f7f5f8d8807f4fd4883abae', '\x018745283f02e317879f1ee5bc991e1f82b8f0205365162226eb7b1b934d16269ebbea9620cb0492b836c09d4e42e23ec3eb816614b6acd1dbcf5521201bfe6c9f', '3fb9c3b4930f530ab0ad6d0ad4a4beb3', 200, 1, false, '\xde40e429a3ca281a', 60, '\xced47429700c6fb23d34a2035497736f12010385cb82658df03b4cffc0fdc4a4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 264, '2026-12-14T12:46:43.699507Z', '0132400e05b7ec40', 'legal_versions', '\x669c292f3f96412e43fa9afc46d66ef82fe8048f89ba0eb173c798424cb2569c', '\x01b5a565dabc4e3ff9472d4725010a15334da563d8164039fedbb6129acaab9ae6c10f003f44859466b5c77481e8d6547974ec141192c2c454c85b8d31f7432314', NULL, 200, 1, false, '\xde40e429a3ca281a', 61, '\x212cbbd967ce0e18e94b1ffdf9b09c6aa4f25896146326c642c7af9a5bd21550', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 266, '2026-12-14T12:46:43.711845Z', '0132400e05b7ec40', 'legal_read', '\x669c292f3f96412e43fa9afc46d66ef82fe8048f89ba0eb173c798424cb2569c', '\x01d0c87be91e3439f00e206cecb5a071abbdf9fa0f80011c29e76bdce7b458346c94e9f5aadcc6c1d4c5571bba8cccb60026580ecd433dceb3443ee334b7ab7c49', '2d31716143d48d755a492167b1032652', 200, 1, false, '\xde40e429a3ca281a', 62, '\x50bed627c4be0ae7d966183bdd594f472e8bdcdcb0cfad9e91098f55f5b8be66', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 268, '2026-12-14T12:46:43.730113Z', '0132400e05b7ec40', 'legal_versions', '\x8cc7267cba78b56aba5ddb486f0e32d88d3e2b20d84cc8711b7768908cb1eab1', '\x0137db6635fd499619482c728a23e9b11463d8e7c0585f2fc413045eab73cbc2f53b7e17311033ce8ef4bb3778965423b2556a4503be34d2babde35a5ac1ca5e56', NULL, 200, 1, false, '\xde40e429a3ca281a', 63, '\x50fe3948473fc89001f5a4d1984ae17bf9dcb302723d1f4298cf38b1b0288e60', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 270, '2026-12-14T12:46:43.740006Z', '0132400e05b7ec40', 'legal_read', '\x8cc7267cba78b56aba5ddb486f0e32d88d3e2b20d84cc8711b7768908cb1eab1', '\x01e75a1c50e111475a95ff276f2b067ad1d88ed9d38a72c68b464e1f0389b0655ec37c599203db08903069dde13fbc1dc206147c6bd5d88cf3346eede1bdf5e25d', '0b695d098c28c2e15e04928130b2d7f4', 200, 1, false, '\xde40e429a3ca281a', 64, '\x6beeab812d871971f7c90be4096d25ed8d10c0667f77cc35957ea1f30fcb0491', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 272, '2026-12-14T12:46:43.766731Z', '0132400e05b7ec40', 'legal_versions', '\xf0d3abeb27acabb5a0a6f8fcd9f8bc35e2205d7819eab51decf6b95ef708ede2', '\x015894c6ed837b0d6b304fd9eec83d31784f3fb0ef0b30a65aed34f7ddfe5497ac1dfa5b34f58a90974e0e79a3180da20f9030ec0941e20dc2185dfc4fb07c3b23', NULL, 200, 1, false, '\xde40e429a3ca281a', 65, '\x6c0348669d37ae2c678442c9a2fb8cc1efaf1d7ec17d3c177698d4bf65463a26', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 274, '2026-12-14T12:46:43.776722Z', '0132400e05b7ec40', 'legal_read', '\xf0d3abeb27acabb5a0a6f8fcd9f8bc35e2205d7819eab51decf6b95ef708ede2', '\x018b97ba89679286e766af3c7a6ffa95e6c32286471925e341a17848589f860e1d5245ae2036ffe2644af9687f6ef4dc42c94d945818dbfef992100b907ff2f675', 'e6495c6d3b44380e981f30ec31261d80', 200, 1, false, '\xde40e429a3ca281a', 66, '\xe1fa5ea359638b9ae18cf8a4b79dcaeb91c9c380140392ec3cdd7c6189164c3b', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x44d05958b76eef6e', 1, '\x01ee1abb345272f4063b16863b7ca7fc58d18f5d30c6dd510c02b86d4b8c7478c907f605f1ef6da332e14f047ac543982fe6d7004384ac4f584eb1dafe');
INSERT INTO vcon.audit_key VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xde40e429a3ca281a', 1, '\x01060134690f6fe37a435950164df8a1876c55e98f75ea2aacb97808fbc4680e6d6f5c96a3d2b03fa86de24ef8f69ff07c54f04fda2f9f87f0667c1fdf');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x4b16c087b76fdc1b', 128);
INSERT INTO vcon.key_use VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xc31d3cdc596e3342', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', 2, 1797252402144758000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', 4, 1797252402499909000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xf9ed37dba1adc676', 2, 1797252368776724000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xbd7ad5a77a81cb0d9110ef6145b75df9', '\x349e317b6e6337d7490b5f04f23d6b06', '\x01ffabec8d95b374ecc3848440f83942440b4cc1856838a14a0346feb0e28f9760195b', 1797252389739029299);
INSERT INTO vcon.membership VALUES ('\xd44c8df28a73e70da788d23a19697b21', '\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x01150f77c9ee65c39067688879aad8c398a6ddcf5d32e3fc179bb0d0141e0575754f7d51', 1797252391925946992);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x8e134659d62bd9736a9edbce7174aa0b', '2026-12-14', 12, 12, 7401, 1797252401767048046, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x5f42afa1888f7b3f9f540a4a58278205', '2026-12-14', 10, 10, 6237, 1797252402195308795, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x8dab40379e14b2e1', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-14 12:46:06.290299+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-14 12:46:06.334227+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-14 12:46:06.34103+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-14 12:46:06.341641+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-14 12:46:06.343985+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-14 12:46:06.347526+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-14 12:46:06.348165+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-14 12:46:06.355023+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-14 12:46:06.357972+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-14 12:46:06.358637+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-14 12:46:06.36163+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-14 12:46:06.366518+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-14 12:46:06.375089+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-14 12:46:06.381809+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-14 12:46:06.384872+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-14 12:46:06.390829+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-14 12:46:06.392745+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-14 12:46:06.401809+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-14 12:46:06.424444+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-14 12:46:06.425194+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-14 12:46:06.425659+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-14 12:46:06.427998+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '9b9d3d9afdf716877b3878c208f1e6db');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xe2dd85e2e3514370ed860f207bcaebd860b100f64ec1a9a5cb1fa315162738e4', '\x018f5a07f86a6571b2cf1723e88760f3e3ce018fcb6e721173ada332bd2a8fd5d8ade5a3df', NULL, NULL, 1797252368813557000, '\x4b16c087b76fdc1b', '\x0101e8d3d71faca825bbcb705c82cbdf74685ff8544681205f49149fb1af699a667f1339a0116d6b5e14af3e016592ab35bec9874b7909ace14be0522d', NULL, 1797252368813557000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xd08828d5e9350de5c904028d6e68da6a3f80c604ba533aa660bd3d3110f181da', '\x01006f39d013b050bcab21918cb60c85df3a893705329d48c0954810fbe72573aa6409271d', '\x01d03f59818c0d39cab4346de42cb672f25522bea118e18e1a37db157ea08f', NULL, 1797252375220807000, '\xc31d3cdc596e3342', '\x012e6c4225a0b80d30fbe7bf913032bc244963c5e3b3760b2fee2621d8f817c2e537ff27e067386f3bbb6af715cb916f80279a41577d8a284ac4122848', NULL, 1797252375220807000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xc16347747efc7ff5');
INSERT INTO vcon.tenant_catalog VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x227f91aa15af0367');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', false);
INSERT INTO vcon.tenant_lock VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xcb1d7ef48629b26000a857bac9c9435ac7d9f15414c32b867ecacf726954abd5', '\x0110eea944c9deedd4fcbf97bb1cf8f2c7f9708b0ecbce323650e449bb7e97a6e052127cd1e8692b573db2dd76', 1797252395254810000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xbd7ad5a77a81cb0d9110ef6145b75df9', '\x01358832d02f1610d0d145b663ae7fd6d9f816958f9f77abb21cb5650cc573e26055f72614abb2b3eff437', NULL, NULL, 1797252385606391093, NULL);
INSERT INTO vcon.user_account VALUES ('\xd44c8df28a73e70da788d23a19697b21', '\x019468675416ad5eb6adb5c89177e791b8b879b51d6aaab77057c9d9be37ea7f5494fb5018336356757985f1', '\x50fb9da1debd6b14c52f7b40b706e285cc8b83cf020cf3bfa70519c632c333f8', '\x013dc1b23f0cd1fb49722918a451c5b4b8a31936c8439c97adbca575d1fa9d002f0e0f210fcb1f58baa81fd80ea16068867f61713b3dc8ccb9ee8bf957e9a472', 1797252387706473876, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xbbb5432ff8fbed75a6cfab8a9be94f8be91c4a449a226880e89be618aabe61ba', '\x0108c2ec46bc471a92ab218a57e630a78c21fe5a240aee25bd46b92eb21f08808a7ea6c9bd677c1f86e945d966', '\x94a7d5640a2eeddbdca1b73dc1e9278f', NULL, 0, 1797252394642603000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xd82ab6e50bc6a7dd5912abdab1c83ed93b4f402137b34ea94d4527c1708bb504', '\x010b5675ba6d8fa07014f62a09cd4331c660807ac2d5c452b63db43b54d5ea801b1a80fd10e69287ff25728e74', '\x10f8e5ca2dbbb632ef6634932aeb4a6e', NULL, 0, 1797252394660382000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x6ae5b4559f1927d59fb91c4fd04108d8dd117d93c4379191fe478f970e55f713', '\x012ab8e114b7a5f5029b6b93d5d7688b03d6b1f42cf71451bf4f6f6740902fc5c0d5274c366d89436af48db08f', '\x4bbf71ceff36a874170a9471a62122a7', NULL, 0, 1797252394687615000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x6dfd662949ed5843aed843635869afd301e1168bf12788cf6378a0611ec68e1d', '\x011533b2eac56177bf4f7432d03d8bdb87a0c57b9246e803b8ab96f0cab4a1537c76c4635ebd196bc0d06eefc6', '\xeff0324c99f17b1b19dbf83fa89106fc', NULL, 0, 1797252394714627000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x74df2e58d0cdfed7b04d589a041872f66feec7f97ecb8ea356625302dbd9f238', '\x01f53822f50289fbbb25561e6bde0a2197892858efd13c0dbf72dc60ff7686e7d1f2549d1ac13695dfedf3fd1c', '\x7377ecff068f713011b11723526aeb2d', NULL, 0, 1797252394452013000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xa1b9be11c8501841c6355c0e50dde142d5084b2612af9d47d95e060810515400', '\x01334e3bd2beb4c5c70d6e51e0a6e2080827b41bae952c736214881d2b53dcafe96bf51a42d01528d02b83f871', '\xe32b1e6a6c303666c92b8e1024ae5995', NULL, 0, 1797252394519516000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xbdc38bc8f7beaad756fd911c3408bd3910f251d71d06e23f4c055c91b819e9c3', '\x01c2905e34950f460afabc95d535f10b6184eb5902e136a61610974d2713e23a9eb74dbff4073446525aee3ad4', NULL, 1797252394794384213, 0, 1797252394546463000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x83dffbe94e902f4c11b7131e16f3e8f1f170169da6920d890b53ba5ee1745989', '\x01c8e69c2aa133f1930b0476c053a88e57bef0c08f98cac569a805361e072f2f2f1cf8b9cf0a7354c327e30569', NULL, 1797252394806036753, 0, 1797252394575647000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x55c5e9c911b2b893aa4e8c76a0daa7a09c43d3ce1df60f401a51296dda4dc7cb', '\x01ecc1094f316b1959f5eb14f835ccdf78821e67ec16c83bb14319c447cbe1e3fd47c6127a64ef4b0dcd60e04a', NULL, 1797252394825555421, 1, 1797252394599980000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x134ae5ce980d4406c6662c71644057392eb9be8d6d454b000fe233e22b3d24ce', '\x0112b382f1d68036596832a1676864503c0a2957120b6b81326ac8059e567332021ba50330f44c2487d6e7445c', '\x7fd92549aba7e7a56a0876a108d5e9b0', NULL, 1, 1797252394621480000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x76967b2e03e87eedb086901902f5d8d244c0e04c0e21d45657d54784d161dfd0', '\x017b507d15315602949111890b9b490be6bca4ab599ffb0c4af873477bcf7cd3ddbbfda0ecc5284955c573d122', '\x0babb2d2f8c56aaf4def78a252c0e29c', NULL, 0, 1797252394992336000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xfb6b06a53e96ace869246b4d59434e6ad33e2b1a45d859b0cb4146712cf0953f', '\x01392d2246d619e723932bb9abd3a11b9038fe031bde568372cf4506e0fb9038189812c6318d26861fa5167a27', '\x7e9cb7770813d9e6ba1c897d19823e5e', NULL, 0, 1797252395036289000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xcc3f9658fd34fbeecc05d471b502e8a4e473a7086ac7e6c324c2a79f06e27b4e', '\x0171743fca99a3329132266283adf81df4aa60937c68bfd7ce986ed169b47211ae17744d1d9fbc6014591d9156', '\x56797faf3bdaacd57ad8df0ee1e48e60', NULL, 0, 1797252395091083000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x969fa823fb60da7b5231f78fa77ffd5aeb104a195602499927cf753d9b3a3167', '\x011c7a76f00e420b7b47657b3469e292719e15be3419bce5a66bc0dca773989182ebfc42aeaaf1df930ec74d43', '\x8e95d22b20e53165ae62fb0ff8a7d458', NULL, 0, 1797252395130024000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x24005b49cbf8c3bc727f3f2d6500ce477ed408f25db8317dede74f56b9d5f6ec', '\x01f35f84ed94680fe6409505a749773f278dd65b08db52fe5e032639daef2a8a66e39c5828afdf293321d66d60', '\x3fb9c3b4930f530ab0ad6d0ad4a4beb3', NULL, 0, 1797252395169467000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x73090192d1d961d5801b3fab0c2decfb885b20d19111fcce5388ddbdc584a009', '\x018e6ed637661c32973fb8a4be90b708287716e988c0c5152ff79c928ea87296849a2443df6fc7301a76cade03', '\x2d31716143d48d755a492167b1032652', NULL, 0, 1797252395191578000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x19e7baca94b291e6fa906dd08984f5f32ec5be32d4e3aa8ddedfec145c001d65', '\x01c9663dc22e92767b527a8250c0dfc8aa13ae6d26b9ce694536c4d26f4db45d9db5602b09d06fd240183d2c3c', '\x4ae395180a018eb5b5ba6a0ed0c7c99c', NULL, 0, 1797252394866081000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x8ffcec14c404d75966e4e01c46741cd615a2ac77d2b64af3dfbfcf3ab39388c9', '\x018a96f501f37f1fa68a6b0cccb0cb7af26ecb5297521bc3a6615f1693da05bb38627cddd965ade21bafae9652', NULL, 1797252395310667547, 1, 1797252394930558000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xa33dcc0b121de972b84cfcddc754494bcd8bb4ad48e2a0d6a6d16aa8709dc14c', '\x013bf0023e48b917505a9e05c7f9b453fc83c863433c3f23d80425f25da6f71363f5f5eb68c9f80654695f8b41', '\x3499154b4f1909ae2459b8895be00ec9', NULL, 1, 1797252394956513000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x17a08d0d1cc122f40895a6d8ce3447b04134e0dda4088f13889b6352de15f5bd', '\x0144403c0e4af0b52171c63f7dd495d276d2ca334cb2f03ab69a612e103150d59073a50c076473c6528e7f7c27', '\x640494094e14b0a03de8d67632b8d9a3', NULL, 0, 1797252402960348000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x49c7d64ce950d9eb0af77b6d2ac74c9af1fca8c639b55cf5e8ea38c7468dcf95', '\x01805978ac76535bc34819179c944fcae73ac6522aa5bb522202955bf12707489a23d1725cab10ae552d746f70', '\x41983622550bc47fddca10451891a161', NULL, 0, 1797252403020632000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xc67aa24386f16b1e495c7ce6e68e983745e9435f670c4b8ccd8b0e46c2c7af9d', '\x019f3a6d9e9aaf3b4824801b34cc329799506201da3d8e7a3c1f2b6cc0af217b0212bd6b3893ec4e9d21335653', '\x0b695d098c28c2e15e04928130b2d7f4', NULL, 0, 1797252403048521000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xed61e32ace802418807802f0bb65aa8f860f1aabca6062b630d4e01fdc92ce2c', '\x01acf10b8931d01d5fba2e9d0f86bb150a10b3da9fe69efa68aa043e0291a44cb30e43200d8bd6b163f4a2f776', '\xe6495c6d3b44380e981f30ec31261d80', NULL, 0, 1797252403076268000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x3b3b48780b22be997ba2bc7a2aa19914', '\x8ffcec14c404d75966e4e01c46741cd615a2ac77d2b64af3dfbfcf3ab39388c9', '\x016fe6c0c853b569124adfb78d014d97bbf09fec80e748e03a75fdc08c4b88c60d8b89f8b0', '\x01c94e74a64366091d0e61fcfd7db2dfe135135f74dc3ff23d9eb2fb5dd3', '\x01672ed5d0c630cba0ee2ff49eb6c6db655f4101eae569fdb2209baf3bd246b8b2428a3f41', 1797252394930558000, 1797252395310667547, '\xc31d3cdc596e3342', '\x011d120ccad662296fe1832064de3c5bc765203b0a2826fce27a6ef0330a55702c0e70998d64d4521262ed064a8772df291ceb305abdd7c4ea86141d26', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x2e23c4329cdf263df2ef64b9abf88aed', '\xa33dcc0b121de972b84cfcddc754494bcd8bb4ad48e2a0d6a6d16aa8709dc14c', '\x012e59b5d5cff350ce67bb04c4aa7406df6aea7084ca6af6f32e9139932149c9848a3fb6f9', '\x012d7d3c6882a7133c6f11083b138f2d60f9681a59358c3ebb5a5c74830c', '\x01177c5ed9408a471218c42835f83d82012e8d11af066d8e532313eb41ca8862dbe77db2a8', 1797252394956513000, 1797252395346627000, '\xc31d3cdc596e3342', '\x015a44c3cb5a00ce66ecc85a548023268541c7b5e962b13230c07f7ada168d1d21288180d73688d931bd8262b159e276ecc5a6219c6a6562bfc880b772', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x0babb2d2f8c56aaf4def78a252c0e29c', '\x76967b2e03e87eedb086901902f5d8d244c0e04c0e21d45657d54784d161dfd0', '\x01827852084ec90fd1db49b2276bb6cdee1b2bf672e5a50f9cb31576f339f9620e8a177375', '\x0176db355a1d43635b4e32e0b0e30d91b666806a73d7cbede4f1e06bde55', '\x017411f31b11437cbc4d8073261c5596ab66e1c2917ccefc82bd891df7cefbfc609eb73e36', 1797252394992336000, NULL, '\xc31d3cdc596e3342', '\x01048185fdf758e55b81a35a094f8dfb441d3f957410b19de464bb557a7fc710d66973f8f1c1c7874a532f18352b44e88b8b7087b924b3e15b929a10a5', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x7e9cb7770813d9e6ba1c897d19823e5e', '\xfb6b06a53e96ace869246b4d59434e6ad33e2b1a45d859b0cb4146712cf0953f', '\x01f46b2e680e79a26f23510fb481fea96d5842bf1d98d8527924f4bf670170e21b50e9be10', '\x01ba2f0786e93c7034f6502b9bedace6cbb419001cffe500eb4a056a5a25', '\x01e1d5cdc0c8dd64e613939206f6ffc6fb000b0fb2bc58315d4cacd34f6e76a4e08eef34ff', 1797252395036289000, NULL, '\xc31d3cdc596e3342', '\x017386013679f9d1c6c1583635ff4d21b9dc5074592491a2b0d6f5bab10f2a8e8b8fa59bc0b3ffe2be155ffd6f2a4eaca229b464d05b241a7662300205', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x56797faf3bdaacd57ad8df0ee1e48e60', '\xcc3f9658fd34fbeecc05d471b502e8a4e473a7086ac7e6c324c2a79f06e27b4e', '\x01036a7a4d3b9693d39ed0523359f70803bfa91c1c622be12b915683b4a0879674a5394453', '\x01b1d00acfe39b67da1fcbf56e369e5984454a260b3529baa8a51d5cced5', '\x0112277a65d3e9661e5967d85d428dd14d7b819b2360a9ef073aeee7d86dbfb3ddd90806f5', 1797252395091083000, NULL, '\xc31d3cdc596e3342', '\x0143a70f3c96c68e9cc695256a48ab4bf2b6e7f3e89403fc936bc351895a7996e2b4682e16b5ab958b855b0cfc5506a3cbe01e9bbe96ac14afe8c3831d', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x668f1c094546aed9c023eb49188ff71d', '\xa1b9be11c8501841c6355c0e50dde142d5084b2612af9d47d95e060810515400', '\x01b1810459cbc2d2eb9a7399d1a487947cb210a17b1c85100d378cce8fd81f545c319f16fe', '\x0139d3e7218bc2fb4ce74b06e5dee60ab4dca72c533faeb508c63eb2bd3b', '\x011ba3f0ace145a15ba4e460ad9cee1947d17527c5db965e8499bdea35db06c5d0f7bf55f5', 1797252394519516000, 1797252394775870000, '\x4b16c087b76fdc1b', '\x01a1aba85952a14608c6cc3d4d77cffdb371b20fcbeee08232d74caa7500a82cf1d2416d196c8b716657917291c42ada2ff762bc902556226180714932', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xf431120a85262c16953b649da84a76e6', '\x74df2e58d0cdfed7b04d589a041872f66feec7f97ecb8ea356625302dbd9f238', '\x0150941e73af975521c6242bdf0e20696e51d0835150f1654decd225b4bc7933ff9e50e203', '\x01736105820c0b4df4ce42a010ba57dd63d1d42b3359b3dea332238ff42a', '\x0186255dd2c63fb14f838b584061d1ee4516fd178cf57ef06040789c7865f271aa054e3ebd', 1797252394452013000, 1797252394750511000, '\x4b16c087b76fdc1b', '\x01a1600cf6c4079f509ab8c42e850653af396bd7ae2cd8338b1d832ff6976e027957c782ee6cda35388e135178a722df8241279576cd6a170df8791edb', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xe23c672ddf8c634588f9f2e28c9e101a', '\xbdc38bc8f7beaad756fd911c3408bd3910f251d71d06e23f4c055c91b819e9c3', '\x01b6543e6564f3f8290c45babaede27879132c4527b6102548e87bc368857ecd2859696cd9', '\x01f04d5087774abace5177be15ec5a689aafaafcdf031a4300c36f5f812a', '\x01b7e09a3b41aaf19a0c206b35eac46734314184fec4d099b8c28051fc68c5f4bcb0bbd143', 1797252394546463000, 1797252394794384213, '\x4b16c087b76fdc1b', '\x01afa5cb2beaba431498c6c1d738c7ecd52dd5d3f51eddcb2f646df83341e142f3a51804329551ad68a5ce688cea40b846d36ab1cdfc0bbcaa393e1518', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x2cea241af20e6375e5e5e4393a064b06', '\x83dffbe94e902f4c11b7131e16f3e8f1f170169da6920d890b53ba5ee1745989', '\x01d55d036950f0c73354e6f1c2200d2e8104dff9f8de10ef1c736cf6ccdcd08c5bd797842a', '\x01ea4b6fd71aaba9b4fcab4b1cc2fb81652c62d7531609c5fdd71b1c88ff', '\x019177bb3d4428b9b80352cf95a1676e407fabc037a6fcbbede914689cfa561144b085d56c', 1797252394575647000, 1797252394806036753, '\x4b16c087b76fdc1b', '\x012b2a551aecee706ccb3fee5e6d81ad1f004edac72285ca3138e54005836f780d760732c9c3fd4c8ac269dbc6011d80a3d5cb1b83c68966960878f72a', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x8e95d22b20e53165ae62fb0ff8a7d458', '\x969fa823fb60da7b5231f78fa77ffd5aeb104a195602499927cf753d9b3a3167', '\x0113240286a96f124468fafc7df0311ff54afb083032f1785062b13adbc869f4df66329b8f', '\x017eca404be0cec863930ce69c1a2599ddc9a8dc6819cbf0ac1d007d7b0e', '\x01cc23c54b081ffa85fd07f8bdd6afafdad3f52612f03f33ec804aed5cbe63a2e9e7e8eb14', 1797252395130024000, NULL, '\xc31d3cdc596e3342', '\x01af302d3a0d6e779020caec67eabf7e941910c33dd8c8c6fe228df447ddcd5747efaa7a037b1528bdba9946c89c06acb990ce1eea9cb5c0fac1e4837c', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x3fb9c3b4930f530ab0ad6d0ad4a4beb3', '\x24005b49cbf8c3bc727f3f2d6500ce477ed408f25db8317dede74f56b9d5f6ec', '\x01c5fd294300d7b599a1f461dd67a24189dc0a64bdeaea5cafebe3eedeaaf686e26c0e466b', '\x01e18b8d9dd3349aaf271552fa1bfb189a5b9f5c0c976426eccd38ab9555', '\x01734f243a9503a265cfa2669d87c0ff1127b38003e5d7e0794a7acd59243a71aef40872e7', 1797252395169467000, NULL, '\xc31d3cdc596e3342', '\x011ad23eaead6fc29443c7ed304b90dbb15f8e9cd665c0de31ad87fdcd8285a7195bf8b7cc9e84897b738babcd361ec3498ab30f55a172182520ac0e35', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x2d31716143d48d755a492167b1032652', '\x73090192d1d961d5801b3fab0c2decfb885b20d19111fcce5388ddbdc584a009', '\x012d755c042fa9f1885a63e99a5b5eb78a69e41efb047ff949a8d222174757ff5aae6161f7', '\x01c96a7d4c85ff2ad20969f92f7832d6dd06af6f4b75049f8b6f89f370a1', '\x0112b50deedea05f4077f82ef1b5bd95dacf9049852c972d6c2b434410647b352a89c8063f', 1797252395191578000, NULL, '\xc31d3cdc596e3342', '\x01f4c38f4c622999e4bd573bdef4596f6e3e280f6b2891dcedf8d1cc1f31ef66a1dd3300cb1cce771b6f0e89dcb185e19a2bb2ccf07a23049911b427fc', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x4ae395180a018eb5b5ba6a0ed0c7c99c', '\x19e7baca94b291e6fa906dd08984f5f32ec5be32d4e3aa8ddedfec145c001d65', '\x01b7a09b9ae4d32eaed86fa851e18f4d1e190c07460f7825f10483c405444324151a9f8aea', '\x012975e586cdca5467407535fcee77eb9566e701097259e250cc2fa14b16', '\x016c14d8fe1c1e6a37e8713e477743111a40b6789e4466db93cea632d83d21744caa8e4a58', 1797252395213041000, NULL, '\xc31d3cdc596e3342', '\x01a297fff2a386e5fde623cd8e50ff46d150099fd8a555fb7e1d997001309a3d6e6386622128c3f2f7fa26ef04b3244a0bf586f2f8f45cef74de53b533', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x3499154b4f1909ae2459b8895be00ec9', '\xa33dcc0b121de972b84cfcddc754494bcd8bb4ad48e2a0d6a6d16aa8709dc14c', '\x0157ea21433ce07dffb71d3fb2b7feb2524abe0fef73a2ea4919da9974463ce10ce81ecdcc', '\x01c9dc18c618521dee081f4bb256faf8b0ff7cc6fbfbac1ed8770afac39c', '\x01d9e6ba9374abde9af947a7e02a3df6b2c6e3ee1deb2572f50ed1f1715cb5932b4bad0ed0', 1797252395346627000, NULL, '\xc31d3cdc596e3342', '\x014cf28ed60bbc296a6f2a64d32c786682b77b43d56f2ff3bc55a1f5eef7583395fae66a3b32d32b6ec1949606607fd646eb89c366c51ab95a17aa7652', '\x5f42afa1888f7b3f9f540a4a58278205', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xb293e01d43bda2a2426f21801bdcc27f', '\x55c5e9c911b2b893aa4e8c76a0daa7a09c43d3ce1df60f401a51296dda4dc7cb', '\x01597aba0b71f0b5652b97ab986e0665714c467d9a258da430f2d43d15fffde6efef1715e2', '\x01a0fc31e7339df783bb19e263a25016562002f475b10705fe3c279498d9', '\x01f5d8b49ba0d07c9991e91aea6ba77fbc003b607cba69f91d593f815cda640aed6737fd35', 1797252394599980000, 1797252394825555421, '\x4b16c087b76fdc1b', '\x01a1aed0362d4fcd57c206ceeee22271d56c4271679bd9f73a188b8db99319ecc03195bf402652b148573c396fe2acdbb099688a7fcf00573a46303f1a', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x7fd92549aba7e7a56a0876a108d5e9b0', '\x134ae5ce980d4406c6662c71644057392eb9be8d6d454b000fe233e22b3d24ce', '\x01a0aa6b7444d2ad6a905a87bd033a3152779b860e6f9c76452f425792e7507f6bc66b2e11', '\x01b11071af5138d80a302e35dad583caa3efc55921b181ce831f4ecbadec', '\x01f7fa106e88618ae9ecaae2d5433fe08031253777dcb8c1005be9bf177ca2ade56a0988c3', 1797252394621480000, NULL, '\x4b16c087b76fdc1b', '\x01a9952a49a13ad12d9e87ca058ab1830b0937ae7cd54dbc65550107cbd83e1f215968d5114ab714534c0430b02520041d538d03fe2f9dcb1783933801', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x94a7d5640a2eeddbdca1b73dc1e9278f', '\xbbb5432ff8fbed75a6cfab8a9be94f8be91c4a449a226880e89be618aabe61ba', '\x01f163d6330a5c8cd424d91cbaddc9d32cc0910074a89afa4511345db77546a2289ebb43ad', '\x01e9fe73149a4de889c5dbd649e71acefc4d10765977f8244f4cd112d164', '\x01f84f113ebc99322bb9be45c1e2a8b28c286d2774cc7f09a75a7151e20d2d11ae945921ca', 1797252394642603000, NULL, '\x4b16c087b76fdc1b', '\x0147c43e73ab8d0566be8bc5988b8db1f8c2d3ff8af6627804ed6d8c16ad557dc653ec93dccc70299dc92811bbb2436ad892a8e7094169fccfbbf2a9a5', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x10f8e5ca2dbbb632ef6634932aeb4a6e', '\xd82ab6e50bc6a7dd5912abdab1c83ed93b4f402137b34ea94d4527c1708bb504', '\x0138236e09259e981a23ee22df8c8e52d516417d3f0057b97f7e2302de7a2dddae5e350493', '\x01af48f87c1d7cc872a1f446e612fa2f7c2a55ccf275ed4497f15bd9cd02', '\x010fa89b07720f343bf3015a1bfacd1d84aff60da7863c61f131a1a310b82bae0287f9767e', 1797252394660382000, NULL, '\x4b16c087b76fdc1b', '\x01e68d2f93b50194e08378ba5d539ae0b1e3eb28e2b69f9512bfe6e66ce2bdcbb4b3f10ad5945497da154af338ce2c034a426e3349efaf168b98dd6f3d', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x4bbf71ceff36a874170a9471a62122a7', '\x6ae5b4559f1927d59fb91c4fd04108d8dd117d93c4379191fe478f970e55f713', '\x01f96603109a201635ee17280efd99765921a127114ae3093bdd5d6fd6a2e768dbf03aaf9f', '\x010176f487fa08abaee6a4d267079e2f41f07e0eaef69cd8eb52e5f67a3a', '\x01c31130890bb98d19953d4809f0b18f8921a73d07cddfbe51e9fbfce8d6785e06ce0f03ea', 1797252394687615000, NULL, '\x4b16c087b76fdc1b', '\x010b3162912bad723f51bb59de8995b90735f002e195d1faf337097dc63adf1d9783217c59052fcb3b3d775b350fc3ce286bc7220c32b82edd41c0590e', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xeff0324c99f17b1b19dbf83fa89106fc', '\x6dfd662949ed5843aed843635869afd301e1168bf12788cf6378a0611ec68e1d', '\x014e09fb4a579215df8ab54ced6e5a143846cae2a5a119806138ceb985bf7b1ca62e23de8d', '\x016e462913e623f6cd770509ed003985c0d6337eeba6bed83174215bccf8', '\x01557206e6f476f0edd96bdc56fd98efe072ef355b4847acc66b2c0c19eed2dff29f36113c', 1797252394714627000, NULL, '\x4b16c087b76fdc1b', '\x0139cbe71e4e5c0ca14ab9107ffc0b6197d651cdfb90ed7536dd0c3b363723b273ba860e0be1efe6b480b1dc80f0035f35dffad5d603f990deafcbb161', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x7377ecff068f713011b11723526aeb2d', '\x74df2e58d0cdfed7b04d589a041872f66feec7f97ecb8ea356625302dbd9f238', '\x0130760b929abd90751975028ba7249d6e295420342e25d4d70a74db47842400c9c2d2dfac', '\x012e9030f3605983756dd326d7aa1e23405b549b5ffff92d9e912bf12515', '\x01ea2c5f8185c822871dacbba393c8463c12e7ae0c8e002336f885a9129fb9c9673f3a6326', 1797252394750511000, NULL, '\x4b16c087b76fdc1b', '\x016d852c8141509cf1b8a2d9e2a523cb3d747a5511296df7f58aadcc35a20dc686f7e8ed3727fb293b7c9bc50d3d541db3142cff815d0a66bd1fc7d51f', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\xe32b1e6a6c303666c92b8e1024ae5995', '\xa1b9be11c8501841c6355c0e50dde142d5084b2612af9d47d95e060810515400', '\x015fb717a892955b7b719d92eb313acad2da40b13afaaefbb6b2c8d9f9df8c838b34e25977', '\x013c48ccfab7d9d60173f39770b46193cacd3c75c1a8644847cda4fdc867', '\x014ba1418dc541c5a07aa2cbbcf83d6377136344c368ab555c7fa81845a873f23e4e2cde1f', 1797252394775870000, NULL, '\x4b16c087b76fdc1b', '\x01d4f8f8cefdef4e452d8c1cc61e61fd0a8006728bd59378b8e8dd76a8aac34e89b32480ea3f0298911594b9a538b773950ab911a1cb87ffb10657e4ee', '\x8e134659d62bd9736a9edbce7174aa0b', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x640494094e14b0a03de8d67632b8d9a3', '\x17a08d0d1cc122f40895a6d8ce3447b04134e0dda4088f13889b6352de15f5bd', '\x01c7b61124529fb67e7e13cfe2d8a9b336336cd22311829b9482d86f894477c6f778b63011', '\x0154241976420fdf00434c38b2c2434c5d0d2a76f1dd3b34ad02740a65ed', '\x0137ec71774591ea0dc9c6d2552b91cb5484aa50219cf3fb9e84be122da1159731b5954b78', 1797252402960348000, NULL, '\x4b16c087b76fdc1b', '\x01141c0e03f01d38c21603c184ec7c02125104802797a5ff5807c63383caa53edec5a3b4504811c84844d9ea524c31297fcc4a654d218dc80f64e37de1', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x349e317b6e6337d7490b5f04f23d6b06', '\x41983622550bc47fddca10451891a161', '\x49c7d64ce950d9eb0af77b6d2ac74c9af1fca8c639b55cf5e8ea38c7468dcf95', '\x01cf1d2e30faa1aca4f51d4a5a65bad6659aa09c2681dd3462599b8b9aa7f12e4a863aed70', '\x0192ba06cb34f8b586b58ab6e321da834f3f00e56fcf6b7c3c4318e12328', '\x01e6d40f8441ae93a933f20ce19027b1942d44135c961c1bc9570cf6bab920e40c7bb15eac', 1797252403020632000, NULL, '\x4b16c087b76fdc1b', '\x014e96b15b24e974d306b29a5d02e628ac4e735ec599ccd9b559a7803e2cd16bb668dc1266a83a225a71d5d506ad080453b8bb9f4bf4237b4e6943f858', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\x0b695d098c28c2e15e04928130b2d7f4', '\xc67aa24386f16b1e495c7ce6e68e983745e9435f670c4b8ccd8b0e46c2c7af9d', '\x014dcf9c11494d197561b74014cf9e3b2bf8b0e41572bc8a663dd6c5e242e45ef021855e27', '\x01ba109d7e89fc9bbbc153645a2e104fc1cab316808c3ea2e213e5a7e209', '\x01ed9e46d54d93d1afd28e090b6ce88b833db57956a432ebd4eab0816cd9c70e628cc86320', 1797252403048521000, NULL, '\xc31d3cdc596e3342', '\x0153e20777e8a5cfbc71c7a0486f8af7a37591dbd8d541303c9552bbed5fc61bc464af998e37493cf92d9d5b9aef0b0b3b51f86b7886aacfde982c83fc', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3afe5096d9200edffc9ef6b0b8d0a2c1', '\xe6495c6d3b44380e981f30ec31261d80', '\xed61e32ace802418807802f0bb65aa8f860f1aabca6062b630d4e01fdc92ce2c', '\x0195fdaf2c7ae34febbafaa29ce5432f102b301fa86fe751b4c8fe534240399c4bab6348a3', '\x0178280714b75b8a9c53cced02fab5ba39c8af8f149012e77c2dcb68df61', '\x01bb6cf40e00b7ea837ab5529d370a01e706d66cd7af1ddcfb0780d7ae61f26b689672e4aa', 1797252403076268000, NULL, '\xc31d3cdc596e3342', '\x012c19722c3cf898deec36d811b80fbab0b8da4306999073034d0bb5cd10062fe590aee4b40a78ffca6f7ad7d99a47f5e1b3d947683ea861b3db8e529b', NULL, NULL, NULL, 56);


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


