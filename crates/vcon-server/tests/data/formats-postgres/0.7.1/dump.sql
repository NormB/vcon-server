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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-25T01:57:49.067368Z', 'cli', 'tenant_create', '\x2471dbadd52e1cad62e05628704bc8f29e869cc279c0afc081f13d084deb8d26', '\x0146dc79d4feeffe6b5168d6edbcfc632a412d5026396dd20c7cf27b2b531449d78e7bf3a7c53f8139456313ce08fc260754cd1187b7cf7d44f0526512', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 0, '\x0a73de7b35fcb9de34c13d1822cf4e034caccc31d1601d28007d3046e306dc65', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-25T01:57:50.18367Z', 'cli', 'key_create', '\x73d2e0d94cb4b2674ecb7fa5622a6ea12d172d1f8ab9f058bd6a0a21248ad63a', '\x01232ed0c2f3a4e80e3a0d2c9f5d9e69d3fb8e39f5f20014b500426f43a5a63c3b823474cf0844f78423b5dbcb', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 1, '\x1cbbb3e6e0f45769ea98b1e09e3a3b1ef994c08fdcb3c7698e8f72cdeb09d6c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-25T01:57:51.289381Z', 'cli', 'key_create', '\x522432058e7fdc1a7cc51393bc312bef1a293b5d06074f8639e37f4e4bc9bea7', '\x01cbecc379ebe79d5609450379d436ca4d0f0c72c1f9e621fd557f1bc205c02ed6fd4ad5546b1228b09a8ace05', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 2, '\x5c02875b544b15d4f402e503f7c1dada09222c473732c42c71498d9f5a4d5842', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-25T01:57:52.452662Z', 'cli', 'tenant_create', '\xe3616139e6a07704dfce6b1ac38a18c00c032d3154a2ebe9ec137ba93f0a0c22', '\x012b5d5048a502c343511241d8c259a24b9141070048feb582333ab01d505d389ae53d729acc4b430c1abfcf951e819efcfcfaf50c4ea2d8ecc517e313', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 3, '\x6e07c1e0b3baaeaa61de196c8df08a9405d7adb45b289438a63ad2fbccea09c6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-25T01:57:53.52282Z', 'cli', 'key_create', '\x78439062526aa8829b42979cc130c16fcee9b5d66e42fac3e14cb4c9c4f6101e', '\x016c150942e7cbea6ac35ed529dfd3107bef95ab1876be41b4146928d7c291e57d82d39d40ac39cba36831f2eb', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 4, '\xfa8bb6aecb85621a96dbf2dc19d3932c4b2ad4566c229c63b66711be14d2a612', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-25T01:57:54.635631Z', 'cli', 'key_create', '\xb1e3a2e5e35f439f0b953ccfa77730339197ed75269f33f9cc13ff80c801a1a4', '\x01898d49980e6a611ba35fbb7dd201d64372090d73ff6d7ef83fb97c23b436f858352462f263c939fc27edac88', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 5, '\xab4b9768f9e623f5e9b33e62c4d5f73428ad6f98b2ded5d115027121a331aa73', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-25T01:57:55.759668Z', 'cli', 'key_create', '\x5ef2b11a2cdbe75e06347e3a77a00623351906b178e5b409ebb58370735ae15b', '\x0113430f181eefaf1ee5bff33e51aa2fbd59285bc7de9850905b781aac057fb7a67e72520b357ab0a1a948fb07', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 6, '\x8f369606d731384aeb5f6e27f64855b30c8f3af5f2422096803252cf4c9d021b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-25T01:57:58.015194Z', 'cli', 'user_add', '\xcf636a56118269befa7edb7de2c2375610d284bb5e954892ee438bdde070ea95', '\x0149e9370e27dd05eb62422f558ccfb45fa84331d9c8a634dfc1004ade13a721561c6ad31969ac4bd861964a5849296c906ea84406458bf88004f2a284', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 7, '\x4fff8dbcb3e37794ab828def2f809a0e9fc8cb4d394a379362b9e6da3f652e8e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-25T01:57:59.173699Z', 'cli', 'user_add', '\xa861c70a10e5c2ed06451769e8742765d75d233d96036b4d6c3785a3313757b6', '\x01179a8ee6dc3d64f9dee29226a6da38b29e9bfb8f1e78f0e9dd0300712a937d7d2cdfa7248464fbd41dcbe4d6e72eebdf2967099c2c5156c9de3cbe02', NULL, 201, 1, false, '\xc1a3d90fe334f7e1', 8, '\x2ede9877980b29adcc34cedccaaaf67891bd9274ba3e75da72b346bf217bac78', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-25T01:58:00.360565Z', 'cli', 'membership_grant', '\xbe483dc5546f85e3536256575146e04b188da439f9b922a85092478abfd35525', '\x014bbd5fc4655945274450ab0c0ce023551ca2c74098e5e57fd407be9d8ba967515c0831e594a55b2e4736553dc4469045313e958c99bf769731e054500324d53853e41f23a41f467f9d5cb2643ac0b7d96f7611a006293da459430a51b7333697681c7604', NULL, 200, 1, false, '\xc1a3d90fe334f7e1', 9, '\x836b226e9304a0351cbcabb8e180333b10c12f1502283bfe538cbc320c40a98d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-25T01:58:01.432666Z', 'cli', 'membership_grant', '\x625c06c6a390613841b89a6f9b09afcda63bddf7371d8ec491191c571e041eb0', '\x010d9af903c3480e780b84d6bb3b07a0100443155f22d5595a0ff997d801e4fa39fe28e8de71c083a5333f66b359b356630d16103f19eb8e3085a6f96cd94fdc3ae13c231271ff624ac9d1f92d9cbfc4285bf69f826651cf7ca5c39aba77668fca00420c520e', NULL, 200, 1, false, '\xc1a3d90fe334f7e1', 10, '\x27da98983cb7d448402ae1340dfff5cdd2ab8bb74fb6cf1ea901ca41b5331587', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-25T01:58:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xc1a3d90fe334f7e1', 11, '\x80b1372954f4bee07f6e4e3cb1a297890eb0d51b8bbb37c8a945b4573258d007', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xc1a3d90fe334f7e1', 1, '\x012babee95c747ac1c3bc0195308d4be3ad617563aa6d5834832640ac58a7c441263ca28630b9243fa32a9905981cc9270840ce50d88624a243b5d5f31');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x5e160046fc73cea8', '\x871af67ee00f534a342dc085ae4a42d1', '\x6841c67c85c6180e07876b78555d1419e20c2b71f34a38a4840475fa6d3d0283', '\x01a1c1bd6cfe598f3a354126cbc63c79d4843baa2e31c9b7e9dd97015d64556b18', '\x01f88cf3f822be14b26bad9b97fe5b329689d26f397f05a070e6f3a8f3892824ce3e69c6259cca0df099982e', 1798163871289381000, NULL, 1805939871000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xc09558eac314a494', '\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x2af62cd23f6a540983c411db156e8d55ae0eec81cca063d4f27a5f397ddad6b4', '\x014ebe0bdefdc11f7056ce747fa16d08b85a4d60dabf2dcb5cfc23a47ea6071fe2', '\x01b16aeb237c93577ed3088a1a43c0f0ee35fd40db792c23fdf2ac3cd16cb70b103c329c84233ccbb441e395', 1798163874635631000, NULL, 1805939874000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x883d8b420a50b393', NULL, '\xfac8da19de4fa0dacdcc441385c01988b9b1c1ea1cdafe2c2b343b165bf4236f', '\x0185ca6c025f63ccbcf4a499a837556626f47e9ed651602287a9d5a5dbc9b4a494b1', '\x01196d2e46caabf1595f35b8449c3e3009e11aa8523062ef29baabc3ffb94dd9', 1798163875759668000, NULL, 1805939875000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x566b0176755cc2bf', '\x871af67ee00f534a342dc085ae4a42d1', '\x0179a99d6730e9b8eb68dda3ead73ea2acf0684b9d0821ce2cd8d7f7e64d1bae', '\x01a2229baca502e7138eb49c15acf6e8951b59075e1ecda9deb62e90e8d3b256ce9987906b6a2818fb062085ccd5ee22b21a98725eb7d175ec09', '\x018216bb28ce80df190135ddc0c737780496ab70cf6fa65950d89415df85b764916578ef99d4148f422f84bbd0e6', 1798163870183670000, NULL, 1805939870000000000, 1798163880000000000);
INSERT INTO vcon.api_key VALUES ('\x73f141804f14f724', '\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xd700a2f03d9bba550f21f3707f77c22f17527fc353dd0fef3d2aeaa70c0b5b85', '\x01a3f0b6d6be4fbaa316f05bd3348dd7c07d2dc91bbac2336abd277f7fa261466c3a218ce0812650121a4ab4af7930f6d673e3fcd9fd1b7eb542', '\x01146b8659cff073c81a1cf15cb4b5bbb5c72ad8b2dda8c4acd41410579851a2aff1ca9a296c59d4959eb84c2441', 1798163873522820000, NULL, 1805939873000000000, 1798163880000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 2, '2026-12-25T01:57:50.189463Z', 'cli', 'key_create', '\x90fd0653c7b41bba2926402144f8a1c87379371e67efd7754547aed6d5af73da', '\x01a104b9287ae1b05f91e4864d26d592199d10e3dfb4103d212da9b4902a2c668376b6de443a83b3eb59e1ba29', NULL, 201, 1, false, '\x718e61d67084cd3c', 0, '\x0797a8eaf16166becc34f9090e31286106aa832d45707116bd8bc6907b6abcf7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 4, '2026-12-25T01:57:51.29514Z', 'cli', 'key_create', '\xab608dbabba82abb2a7bb06db2b962dd290913cd2109fd99b8066e4f05bac1e6', '\x0142c6feaa66edb67e3a95ebb556b01b78c60f4f1b8367545aed4b1c8b7d56ec442963425ae095cb295abdbde4', NULL, 201, 1, false, '\x718e61d67084cd3c', 1, '\xb24d284b71786825dfc7cfd330b3f32817fed33f39cead2444b6f75d4d7fee3f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 6, '2026-12-25T01:57:53.528757Z', 'cli', 'key_create', '\xfda40fc0409fe683ba9701f11ff68efa421429d7093c690441bcb4d8edb03503', '\x01480508012b37e30c619b804aa3e853a369b33ca18bb8006230596c7818d8aaa38897fad35d5e681cb68f68b5', NULL, 201, 1, false, '\xa7ac37390dcdb52e', 0, '\xd65901af59aa6f33715ae53abcc8b1340e561db771bc6775015d22508d0f3e8e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 8, '2026-12-25T01:57:54.641027Z', 'cli', 'key_create', '\xdfd98c5386ac7647a9de01a7659682a958bb2ad23d5ba79887c7b58d8f6c43f2', '\x0172c2f917ca0e6cc2509de44bc9dabf34dc44e6693ab49924bb61d972c5e76957bedd907581877a0a7aa5804f', NULL, 201, 1, false, '\xa7ac37390dcdb52e', 1, '\xabd35c4c9ff6a6d2103aa3191148f27d9d15ad1338b4655497f27067b13716d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 10, '2026-12-25T01:58:00.367911Z', 'cli', 'membership_grant', '\x2111a94efbfe02c69470defd1457717244ca42fb9455882f832b1a9acb613a4c', '\x0169a34d02ae4ecc83d765dafe92a4964a5b08e62da35dbe18170c594cfe1feb304773a6c322a662cfc5f3f55e45a8696a911258dd1492536d23ba7cdf3280291a5fbff8f1867ed7513894abc62a6a0c2047d0ff1051448ac4c75cd35306a272b27c34404a', NULL, 200, 1, false, '\x718e61d67084cd3c', 2, '\xeb4aa316a51ab8f18c0aae6d14270215c0786791690ef0f668c9d64543870669', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 12, '2026-12-25T01:58:01.44033Z', 'cli', 'membership_grant', '\x489ba02f21e7f818e67bb81320c6aa36da2278bc8936fe01b0d9eeae51bfcabe', '\x011b51b2b48e7845ed4eb6996f81be65e82983c99442494dc1be22b342df2b0e21aaa75c36bf58f809292970d837edaa3550a57cc4b8aadd138d91b5a83d38ed42e3d953e61dbd8cb1c195b818c8b1554ba066fe84d868a2999e028fcfc97007f4a7aca810d3', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 2, '\x01968b58cb497fcefb59519ef8f3d35d82a5b7356df631b0377a90a4efee2ae1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 14, '2026-12-25T01:58:03.030285Z', '566b0176755cc2bf', 'create', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x01f74a1ec809c05e4c505ac3990b5c839dfcb160fdf4989a1e9c55406c4721e2ec22589097566a57a06b547fc21eaf0c156bcd79852eef4839b3f032c91fa21bf8', 'dac7ed21b3384a376e17417370483295', 201, 1, false, '\x718e61d67084cd3c', 3, '\x99b956495f84af0ae3cfd107ac59cd5e5a46d352c61a870d018122326de8f1a6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 16, '2026-12-25T01:58:03.067927Z', '566b0176755cc2bf', 'create', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x0163c12ee6f45525dc26a5e7257259e62ebd272b32c54dd082be59f91a86fa5f302869b501ecf31b6031c5faec12a98d1dd7d7e15901aa1faa62ae649dc0e66782', '65650020348e9077eca14f5c62117816', 201, 1, false, '\x718e61d67084cd3c', 4, '\x8422985e116e875bdfe2491e810d2eebfc04a316efbcff9b36b1208e95d4949e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 18, '2026-12-25T01:58:03.091653Z', '566b0176755cc2bf', 'create', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x01b0d5623d54b6bf22dbc5acf58ae333125fa993258208a7e7fc780fb104cda275ee015946cb92f97e634bf42553f08fe496a7af13271a61d57b0f7fa1012a4a79', 'a3f3bbf237592bba24f3e1e074e24b4b', 201, 1, false, '\x718e61d67084cd3c', 5, '\xc2c40b2a591d4d3080acc5cbd918778f7d115e6fd97fbc80f461529fa54cd946', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 20, '2026-12-25T01:58:03.113855Z', '566b0176755cc2bf', 'create', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x013b7ba4caa4ca8d744e71ff851be76064c4ab677e7d7fc9482064bbbd855865bec3cba1a38afed0fd372c5045efd4ba93b488e49d0f88cde45338fd91c58a3a86', '1bda18f0366b1cb1bf3851edd29ba6e5', 201, 1, false, '\x718e61d67084cd3c', 6, '\x3db4eae3f635b3f28a8b4081ce69348b1a1591319f613af7d6127fa86c75977a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 22, '2026-12-25T01:58:03.160434Z', '566b0176755cc2bf', 'create', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x01293767fecab8a80e756dac1aa7d9477492c1e7a45348564d4f7d3acc6a60efdbb89a0939b1fbbdb424ca8874b32b569137494056cb790802a6a231c97e0cf39f', '35c1af0475dc9b78293d505094d40b10', 201, 1, false, '\x718e61d67084cd3c', 7, '\xad736bc7c645a5bd91352b229156bea5504e2009c6fcd1e71a38b76cd05de4ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 24, '2026-12-25T01:58:03.208793Z', '566b0176755cc2bf', 'create', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x0178490edf198191256ef97f0e738512d9a5de9f9c2b95311957c5d8cbaaf852cf5d872a2008f62a1bdb99715e5a44fa204d8c35927eb6a41a95aa422e6128cbc6', '0535fcdc57ab5b00987bef8b47b4c58f', 201, 1, false, '\x718e61d67084cd3c', 8, '\x2202fd53e2966d66f41b57ddc49b6b8a87fb4634ff3b4fda6609e3485978f9ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 26, '2026-12-25T01:58:03.245845Z', '566b0176755cc2bf', 'create', '\xc825076c0554b9a49e5e5bf98e78651f9463739ae150e51ffe9cd6b8748cd54e', '\x0170093f406ae8f290cef09ab64fa371b46444d407a2cf7bda9b8caa9f628f04e3ae16a9bec982d40d5a3ca50178c82d2d6931e1d51c1627fb2b9f7fb7b4442c80', '15bc8bcd173d9465d2e3384f33d5d542', 201, 1, false, '\x718e61d67084cd3c', 9, '\xa350fcdf79590e3a4f05648556990aa7e58facbe0b6c17daa98cea2504ecc4a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 28, '2026-12-25T01:58:03.277385Z', '566b0176755cc2bf', 'create', '\xddea47a39ed7462f744510ecee951f63a07b89afec4f8d0d753d1dfa4716594b', '\x018db9cc155005b2ccb10b2bc498d965cfc65dd843e0e5e95a91e04f62b787ee58c39a48a944b1e243e22cfebb7f70157808852ef3be43db3e7145aa0a5682c105', '1238601a07adf59ae3fa2af43782fbcc', 201, 1, false, '\x718e61d67084cd3c', 10, '\x0ee1f9140a435696ec3f9652c4f8391cd29c6da44362c87fc2ecbfebff330bda', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 30, '2026-12-25T01:58:03.315139Z', '566b0176755cc2bf', 'create', '\xc4388f62198e4044b4eec609aca46846cd2639762e51b785358116c263b938fa', '\x01a7758ed858fb5924cf3e03e011498cf87b198b013ca68cb4632c542ee81b5cefcb279972499c09171fc18afb0e06845297ffddeaaa149a350d046949f0c96c68', 'e18848ff81d2572ed59a8230687eee5b', 201, 1, false, '\x718e61d67084cd3c', 11, '\x12573e369109475d0a2da024706d4f52d603bc3262e478f1da0879f7a4d5c425', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 32, '2026-12-25T01:58:03.336949Z', '566b0176755cc2bf', 'create', '\xffe801565252027693f52f99a89cd1e99f2ae5eb277fc8e4a337a5ac4bcd4b2d', '\x01c53e7582dbf87bd9e97f0df55e6b02c4f668305820f39e53c4dbba328a396d85057c3cd3522b67c36fe8467608c30603fdb60a2ae5960f38c6c8a47abed3099e', 'dc0da6c406ff3d976faf7fe587ef7bc8', 201, 1, false, '\x718e61d67084cd3c', 12, '\x136cb71d9da90b5e5e6bcc2e28848e958306b3b0e73fd98a69ce1f970f63229c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 34, '2026-12-25T01:58:03.359521Z', '566b0176755cc2bf', 'replace', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x0190c4d3862f7c6c7d25ad6f2e008e072d390c419669540b2c896998bb9347fa287506bfafc746eb6f316cc1c2395c3def43c385103a605957b16d6e0efa695b5a', '5c74cd03672c14272996319688bd7ba9', 200, 1, false, '\x718e61d67084cd3c', 13, '\x1d6165afa0606196c625b3336175d9710a261f201296889594b3dfe6dacd5585', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 36, '2026-12-25T01:58:03.382569Z', '566b0176755cc2bf', 'replace', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x01b4236d8f417de7c698021ace14ddaa11bf7cfbd39ed20216f1baeaf960308e34219d7514f0bf0c2de0ab27fb214f9a87d1fb54a5ca8d90e4aea318fab5e55ff9', '7fdebb86eed46d2a057e4926eab1d8f6', 200, 1, false, '\x718e61d67084cd3c', 14, '\xb6e99786ec32e75bc30a13744ad0f41fd2a768c845a04a9cd919418e5eab8cb1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 38, '2026-12-25T01:58:03.38998Z', '566b0176755cc2bf', 'delete', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x01b8c9275688cf127ca54e2211861159bc94c660ddbdbd33cbc49cbffdaba079dc1776fd2f845264a193429dfe1dfdc38c81150e67d89710c195fc32bc7c0e7964', NULL, 204, 1, false, '\x718e61d67084cd3c', 15, '\x1c0d87e61af0d37c42af7ed1dbe38da938aef50723f720cfd66fdeddba38bc05', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 40, '2026-12-25T01:58:03.398953Z', '566b0176755cc2bf', 'delete', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x01692d35aa9e4c907fecbf67fef2e14abb50b3a84f6e78a14a1b1089bba4a108f898adab8b02d64b8cf8ae2c31efbac97b258c654aacc9310bfabe1948da501bb6', NULL, 204, 1, false, '\x718e61d67084cd3c', 16, '\x426d18cec24ebea5e92ea6db543a6f76a7f894e17333aeda38fe74c926c31782', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 42, '2026-12-25T01:58:03.406792Z', '566b0176755cc2bf', 'hold', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x0149bd63204f6ebbe68898398c94e88a648d47232ea8443dec776bc1692223391e517f5d497866d9f81abcebb1a36c6021b0f1cadc619358d22e43e116ed25b87a', NULL, 204, 1, false, '\x718e61d67084cd3c', 17, '\xf29f4273086ce6ad622d52f53a71599bf3c37b5397fbfca96f613e8b32387e25', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 44, '2026-12-25T01:58:03.413022Z', '566b0176755cc2bf', 'delete', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x013aec6e437a5457f914cff986c356d9824166f18a53907d04652042b4aaa7ad8991d10731bb972e9547ec75625d0e5633e3474e0cc19bffa49d1c71a5fc31fcfc', NULL, 204, 1, false, '\x718e61d67084cd3c', 18, '\x968369369f3c5a19bb99d3cf3bb6bd797467e536a3993217f456e503e0e02b96', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 46, '2026-12-25T01:58:03.420258Z', '566b0176755cc2bf', 'hold', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x01fc5a233294a8611bf5ef0060ba2d5b932d2f6aa5f2365e831f5cd88571e167a624a640f67f2064f9ce218a83eb114f80ad58fe0666f1c602cf729dabd5831d2f', NULL, 204, 1, false, '\x718e61d67084cd3c', 19, '\xac82c635ae73972db43edc59ff152701827eec3159386c076f073669d8b4532a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 48, '2026-12-25T01:58:03.442186Z', '73f141804f14f724', 'create', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x01979877f066fd9c144c91116b07475698496534680de4b51b0949f126e8ac343673a45d51613673723cc7c07929c50e1db10ebb3a48e736514b7093a74d0b2d01', '6c72dbcc1e908cf5048884ecd3db5df0', 201, 1, false, '\xa7ac37390dcdb52e', 3, '\x65297b8d37e07ee0680b8b42043f5391f195e7d50440a241cc4fc4f10376bcbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 50, '2026-12-25T01:58:03.463073Z', '73f141804f14f724', 'create', '\xc1ed5a82968880c8c5b6ee7721116cc64595546fd6e4e1e13346978c4e895fb9', '\x01f9e7cc853ef975b4deb8185bf0d7fcb6ff3f259dee2ef4e20a8d5db020d0907d276758be741823be6767d014c427864078bced0e7b46003b6f1400cdb3549a7e', 'e634fc567b8424c94594fbcd2f0fa079', 201, 1, false, '\xa7ac37390dcdb52e', 4, '\xfdb3b4a46c614c32c5ad51eac88997d5bf06a9ec1a2f70b8669424bf8d96a3ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 52, '2026-12-25T01:58:03.483539Z', '73f141804f14f724', 'create', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x0158f89e25fba6c2111e0b1cbe91d36c6ebe7b6e334c26b864d1d14f5b2b83f0a2dd1b6710e4286e3ce59d5f30aebbd7cbe694c29e9bc442e4023817471cbf9310', '387b8a962c3eead527ffd5f46658a431', 201, 1, false, '\xa7ac37390dcdb52e', 5, '\xa6aab94caeafed795fe1b94f18c53b367622a858dd30a6de00ab9aa000aecda2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 54, '2026-12-25T01:58:03.504614Z', '73f141804f14f724', 'create', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x01ad24c9a8f501338da772a1eec653882df3e3e3e49f9e11cbf345e8ac70662ce175edfcb563f6e4e441bec8382ffac8531cf04ecda2a0ec431b11ba0300be5b1c', '6de6eda4833cec2c01b9bd79e721f6ac', 201, 1, false, '\xa7ac37390dcdb52e', 6, '\xda91f5ef5cbc0549903c3b7a840030b6dbb2a5b1ce76b59c9c3e80785a87ac84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 56, '2026-12-25T01:58:03.525685Z', '73f141804f14f724', 'create', '\x7011115a834e2b26f80aa0579ec138715f814563f23eeb3dafc8ea1b25afcd96', '\x01de9c8a159f915ac45344f536dac03543f8cf7870263a883ec2e32e39fde4ca0db1489621bba6398ac42f6523a7351a0ef136222edb2008f2bc6e295e230d0ba0', 'ab8edadac18d7012eea899cd45558811', 201, 1, false, '\xa7ac37390dcdb52e', 7, '\x19d66a303ba117d8a72737feb4be8f78f7215db72f49abf5b663a582d77f244a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 58, '2026-12-25T01:58:03.546464Z', '73f141804f14f724', 'create', '\x51ac5783dfae627d3f43616836bab22638f580437577008ab499c4c219f6bf2a', '\x01e4a79f228e07c9e4eb55a154f0ea2ac2b7c3e51df9e14bcb4cc01b805bfd5bf1514d7ac8c9b919863000cea6b4c6d559bcb646cf0a1d749dc1a0757428fe100a', '84dc7faab47ae250573ccb03db86d66d', 201, 1, false, '\xa7ac37390dcdb52e', 8, '\xe52f47dd4444b2616a9c51f6288ea6ea9a260ce0bb5ab4a770e9c1dab183353f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 60, '2026-12-25T01:58:03.567019Z', '73f141804f14f724', 'create', '\xadcedb7a5511ee9cd692de3f44ed337c9a9b4025b40b2ddd07a95d0a9a5bccda', '\x01a8e30d1cf23d278cee852cee3d39733b729830ac9feb2f6083743033c1e4fdf84dc4aed12db12f507e4f45ddb15d9a3760aba2ee87260f3b9e32254a7c3232ac', 'c7c97746c11de0141f33a3fe8ae20cf2', 201, 1, false, '\xa7ac37390dcdb52e', 9, '\xd2c63b616c00509998b1ebe78eaef9fafb8c8e3706fe34dd0c81f691a478707b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 62, '2026-12-25T01:58:03.588194Z', '73f141804f14f724', 'create', '\x1d800266063b0a68e0c2d27b8aa5a49632ea07c227e48e30264551e07383dd84', '\x01a396145259b2331a4000452adf37d373741f408d5b0a61f1c57d6451d18f6c039cc898d8c42d7ebea695f6f4f92130bd55c37e24a0f53ff8d7556420a5b61e2e', 'a3355fc40925622cf472e8fbca930f70', 201, 1, false, '\xa7ac37390dcdb52e', 10, '\xc0f5868c3db1cf9af2493ac6f095c78ca06d71ab83214e3a01bf03c9a763a9fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 64, '2026-12-25T01:58:03.60976Z', '73f141804f14f724', 'create', '\x56d81cf2d38fa96924f65bdec7c563dc9321f912b8c0da63aa22049737b1bdb7', '\x01ec2114116446cffdfb2dd919527535e070e35f52bc738293611b642671018de608f91b246676eedd19ed18b51f5998738f33565715ab1b6fa82e9d6dfdfd957f', '3dd03d9345b8c88cf8ac5140e3566adc', 201, 1, false, '\xa7ac37390dcdb52e', 11, '\x8782686582c2589b90a2e267e8a8d600a1d7a5fbbb74812f4c1b084e66a2a6ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 66, '2026-12-25T01:58:03.631863Z', '73f141804f14f724', 'create', '\xc6a71344cf28d1f296f7f62efc4747dea1127c381db47586b776b10875d88a9f', '\x0165c346390704c3ef1d51ec80f541b8f4907fa04134864631edd9dac3e1142d6d688ba7ae74d1ec743bb8be272b520ee847a6677d81d801ab4ab26b886234912d', '7038efa224db23e39fd5f6ed64110fc8', 201, 1, false, '\xa7ac37390dcdb52e', 12, '\x382cc6d7b22d3470d8de1d443d11fd67a898dec7c4970fb3f841409932929d7d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 68, '2026-12-25T01:58:03.653409Z', '73f141804f14f724', 'replace', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x019cbca32d47055ebc4c19792c9a9f46f3f4a3ec9ceda468845c2538735eadd05ffdad742f763579e9c3e96deba42188b9552682846c1348e5443a6429b909233a', 'cf9e0972c66eb0a3e5737b6cb9a0839d', 200, 1, false, '\xa7ac37390dcdb52e', 13, '\x4d3b4dcfde7d4baaf0993af0a8c064dd036da9370d23ee9f16d0cb5081b1d984', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 70, '2026-12-25T01:58:03.660843Z', '73f141804f14f724', 'delete', '\xc1ed5a82968880c8c5b6ee7721116cc64595546fd6e4e1e13346978c4e895fb9', '\x01ccca63ad9660036713bb384e1cd407573179a0924be0af0d6c24f061d51c628b9b791a0f0178e2349a33992b9fb049659bdedfe75b2d2a800c2192427d962a26', NULL, 204, 1, false, '\xa7ac37390dcdb52e', 14, '\xb539340c2a81bd901367f363ed5c901c5fe2781795cc3a99951f26a561df0a3a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 72, '2026-12-25T01:58:03.662748Z', '73f141804f14f724', 'purge', '\xc1ed5a82968880c8c5b6ee7721116cc64595546fd6e4e1e13346978c4e895fb9', '\x01b67c260f1a9e24172a8177d11c8bd414ffd4e6f5c963c9c5e37c09a499104acd30c680eed9a44de5430a92b2aa8b540dea4b0248b8295604c0c94965d8951427', 'e634fc567b8424c94594fbcd2f0fa079', 200, 1, false, '\xa7ac37390dcdb52e', 15, '\x8941876259f7ec134e4ff11c68045b039aa7fe6f44b4d94cfb00750a41c7062c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 74, '2026-12-25T01:58:03.740509Z', '73f141804f14f724', 'hold', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x016330411ce63c017b4e1f45d7d3b04e97720d24618831c7a5239cec1e2f00faa8c65e82af442e78d3aec0b04d1e04194874e02399af6281de244b634c8d88c484', NULL, 204, 1, false, '\xa7ac37390dcdb52e', 16, '\x39c5f7a3f57532ea31051869829db8c9aceacfaa6219f94d06bd6c84b91d216a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 76, '2026-12-25T01:58:03.747747Z', '73f141804f14f724', 'delete', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x01bd603cfc102292c9e7a9d28609a71f54949d0cf0f82a0b6ebda37a03531dd56b2cc86c26238268b27aa9d9706aeaa34f7d925c1b14bf06b891f6cd3cc09d39d3', NULL, 204, 1, false, '\xa7ac37390dcdb52e', 17, '\x8830b2cb3a402ba3674bbb50761520a3a5a03799253d3d0a178bcb6efb23065c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 78, '2026-12-25T01:58:03.756043Z', '73f141804f14f724', 'hold', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x01e913a78c38e3c036d4fb1d262e6656d2b09acc816a50fc7787d2655f90ad245f5eaf9a3298ce6eb65261c3a405fc70e61bc1b5ae4de73d5f0f673c808e3bfbd0', NULL, 204, 1, false, '\xa7ac37390dcdb52e', 18, '\xa5377b4ca78b5e8dc1ac1e6535980ab0eb8d1342b97bc515b5e4daa624173804', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 80, '2026-12-25T01:58:03.777428Z', '73f141804f14f724', 'replace', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x01be6f6468144f7d085fd28e9e8a3d587a373f5d65892f26015c3adc2d7631b7dcda23bc37000738c3b9ea713350677cb0fd3c86cdc262d0d91e7111ad25709873', 'cbc726e5622e8b58d4c6bfbea933ae5f', 200, 1, false, '\xa7ac37390dcdb52e', 19, '\x4188546cbc295b59ac99a28b2801369fd05657b7ec61e29fd9fcb8cd9da19396', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 82, '2026-12-25T01:58:05.094747Z', 'sweep', 'purge', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x01ad9f1a6f11e68a75e6f149bc845f20b03bf1977b52d3e6d9cb6e5fab725f77775aca9bcb48529bd73a096ce409adadf891323c5032d9d6c6dfa5a10d87b61938', '6c72dbcc1e908cf5048884ecd3db5df0', 200, 1, false, '\xa7ac37390dcdb52e', 20, '\x1edd1709d07805ceb9d84fc2b897aa4ed573842819d0bceff72b6ccc8803c2d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 84, '2026-12-25T01:58:05.487495Z', '566b0176755cc2bf', 'legal_versions', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x01b2d20d0edf59dbb31121b7d3d0eb21cee26b42b5e7be79b5010111ff1758e096ecff55c6d3ee8c89280d304a3f76fdc6f49646dbe2156436c672998c88b9dd44', NULL, 200, 1, false, '\x718e61d67084cd3c', 20, '\x4e194d19e899de77a184aefa7cfd72c266a656ceec4242a8956f996abb35d120', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 86, '2026-12-25T01:58:05.494245Z', '566b0176755cc2bf', 'legal_read', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x010a51b27acc645b87fe51a002561e23d86325f5b471768bcb91583248d5fbc1eb91c8f70676b00ff78dc789d08b7a2c7e20d8d08aae142165e3798775b10f608a', 'dac7ed21b3384a376e17417370483295', 200, 1, false, '\x718e61d67084cd3c', 21, '\x9fd87b05244de8b21c80ed7fc5a6a6db61f05f57637a06b04bb0b5ab8ab354c2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 88, '2026-12-25T01:58:05.503513Z', '566b0176755cc2bf', 'legal_read', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x01cffc0cb9ce289482ab8e1ec259fc6342a2a585f72a77733623cb349bdc1c6d65334797b2c29fa23b0ead77b9adbf0ed94f20cbbeb188e432a49fdfd7e9cf706a', '5c74cd03672c14272996319688bd7ba9', 200, 1, false, '\x718e61d67084cd3c', 22, '\x474a7edbfed756acbba59641672991a7f074ef580e914cd794a4a925dd7ab30f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 90, '2026-12-25T01:58:05.511791Z', '566b0176755cc2bf', 'legal_versions', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x01d9ae34b837cda2929aced4d4b5be8a3824dd6c06ba30b6da082b8159215b83e246038c0787ef954bf9c34ca0d2cfbdd87128ef358bb93cab7fcd99d1df63671d', NULL, 200, 1, false, '\x718e61d67084cd3c', 23, '\x86536f1b0a400634e6edd0659b0b004eb0da867402b35a92096a919ca4426add', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 92, '2026-12-25T01:58:05.51777Z', '566b0176755cc2bf', 'legal_read', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x01f6a669ffe4ce8b75cab20ade89fcac76e84a39f457b460502342695484712fa518e2640ae4f69b3ca673f92baf2555b40c6bc08c36ade9bec6801685526ae391', '65650020348e9077eca14f5c62117816', 200, 1, false, '\x718e61d67084cd3c', 24, '\xb367a3ba39a4d2b4debaa914d78ac3c606dbc6cae513b8a6771ab392f4ba65f1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 94, '2026-12-25T01:58:05.525299Z', '566b0176755cc2bf', 'legal_read', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x014b82d6d9818d04ee2e1df9ff9a0d8ddb14759deb9571085cdbacde41f42106dc8e0db6d9a14c5315a921db0e1a177da663c0a0cb13bc32693dc92f1cdc9a38ff', '7fdebb86eed46d2a057e4926eab1d8f6', 200, 1, false, '\x718e61d67084cd3c', 25, '\xa44bced0c8aa71282d9c9eef146faae4db2d16d63f315de96e430efe25f85836', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 96, '2026-12-25T01:58:05.532575Z', '566b0176755cc2bf', 'legal_versions', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x01361f719767e98ce5582025846b362b2b877b2d51074bb8ac7acfecd5db9c7334bb07660fbde1bb36c0de91e54298674bb8b64d52f072c1afbd5f228c763955e7', NULL, 200, 1, false, '\x718e61d67084cd3c', 26, '\xe761a4b2504755b2e9872d9870d340bb803c4ec3d04daa707de813836204a439', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 98, '2026-12-25T01:58:05.538464Z', '566b0176755cc2bf', 'legal_read', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x01516d10a7ed2076b286a7575b2e9a60f4cd85c50411780336d0b40ecb8ac9eac63f6596e584014562c08653803d16bc99a680658d2a3d006239a9c52f02fa1052', 'a3f3bbf237592bba24f3e1e074e24b4b', 200, 1, false, '\x718e61d67084cd3c', 27, '\x370b2022356f16de2096eb04ad33e37b33829601d57c5cb5de17ce86ec57e082', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 100, '2026-12-25T01:58:05.545519Z', '566b0176755cc2bf', 'legal_versions', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x0168cfd9f220c9ecfb36e81ab2ce77c5b06ea6e5f224f797b51d0ea4e40cf8006e67684a096d917c9e7cb3046674be756da8a9ce48226f695dcc841231b0768341', NULL, 200, 1, false, '\x718e61d67084cd3c', 28, '\x7b91e4782cb65287b96c28dfe26ba25877e4a9dc5125f8802f8cac06b9427d8b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 102, '2026-12-25T01:58:05.551166Z', '566b0176755cc2bf', 'legal_read', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x01756bec09c4cf50ef6a3c6056b0a708b0169158f45cf6b1b003b37713b87d3bc4d2600c197438354fb5fbf738c7704b05b01c9726e70970babbec2295af83091c', '1bda18f0366b1cb1bf3851edd29ba6e5', 200, 1, false, '\x718e61d67084cd3c', 29, '\x3c96d8f51f9c2781d0f9298ceef43792a8b50ba95fd32a68a0ff639b9a2554d6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 104, '2026-12-25T01:58:05.558532Z', '566b0176755cc2bf', 'legal_versions', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x014aa29f075154d1490e7d4310a0458232b3b55b48b27f795e70db8a5368fc81ff87c5a02acc76e3154756c1fe8b52ce1be1b1edab46b1a56bcd107ab7c2de11bf', NULL, 200, 1, false, '\x718e61d67084cd3c', 30, '\xe1896b08befcb1cd9423e1b074ec91306b8ca2ce2cfb3b8649bda397777e8c0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 106, '2026-12-25T01:58:05.564361Z', '566b0176755cc2bf', 'legal_read', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x01899a16c434e24c0fb8fe6ba4159ef9a795ecbf167f046ba223248a1580fa51baed56e581c2748bab053e3b0e8e5b835f3f2425577ef9c3b6a044c7e2d45163bc', '35c1af0475dc9b78293d505094d40b10', 200, 1, false, '\x718e61d67084cd3c', 31, '\x6c008bdb90363294ae7412a907939cc84ebd0ac567d53126478f5e72208a1632', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 108, '2026-12-25T01:58:05.571625Z', '566b0176755cc2bf', 'legal_versions', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x010cbd0a30ebe2fcff6c8f3c554bd15a30d1b40c0eda4deeb26f7225361055dab2b89bfd69133a531390f50d4b4f690ff9897f6dc55ddcf282e49e760bdd4d759c', NULL, 200, 1, false, '\x718e61d67084cd3c', 32, '\xb2ee489540c65b172ff86950a8bc52cd631c203229050ba47037464c01b292b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 110, '2026-12-25T01:58:05.577461Z', '566b0176755cc2bf', 'legal_read', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x019d2245a6eeea9f1fde2e11aea57b82462675c561288a92f5f6f81c43e7650214b6e2208e6750c27f1a62780e402a422cff18650e70718cdfd183ffd9bedec24a', '0535fcdc57ab5b00987bef8b47b4c58f', 200, 1, false, '\x718e61d67084cd3c', 33, '\xfb3ba8b60658438549d81666029d7eed771c9899450d953ead37a14754763dc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 112, '2026-12-25T01:58:05.584462Z', '566b0176755cc2bf', 'legal_versions', '\xc825076c0554b9a49e5e5bf98e78651f9463739ae150e51ffe9cd6b8748cd54e', '\x012cf77d819043d1d52b2768cbffcf8599f115c01cb90e87e70e6df302809595bb7a2d8faad81cee887308b08153249653239efb12294f593771596d88098cc2fc', NULL, 200, 1, false, '\x718e61d67084cd3c', 34, '\x7834f8daed95650c2f77e6468e474c0a03b265496b88388562da117bf4614d3c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 114, '2026-12-25T01:58:05.590094Z', '566b0176755cc2bf', 'legal_read', '\xc825076c0554b9a49e5e5bf98e78651f9463739ae150e51ffe9cd6b8748cd54e', '\x01af7f47f5f1d18b6fb153c49d8bd1a090295b75825a323119cd103e17f2f2abbf0ec1b11024212ee4c8f65bd050c266c63005c0faa18655847d695cd25931c786', '15bc8bcd173d9465d2e3384f33d5d542', 200, 1, false, '\x718e61d67084cd3c', 35, '\xcb6df170100620cb06c56085e6d693080c8a2258fcdca15d62507f2fa9ee9729', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 116, '2026-12-25T01:58:05.597363Z', '566b0176755cc2bf', 'legal_versions', '\xddea47a39ed7462f744510ecee951f63a07b89afec4f8d0d753d1dfa4716594b', '\x012370552c4c71ded8e7bcee64d05a98b18aaca2bd246e76599c680c5d4b884248eb0d101839f7fb37534a38fdc931d5ef25ef98778a8e04ac07ac2d512ff42f84', NULL, 200, 1, false, '\x718e61d67084cd3c', 36, '\x24aee3ab5cf18c97f878e695b3635e6a09659c6473d0ec312a8b6f4b99efcddd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 118, '2026-12-25T01:58:05.603485Z', '566b0176755cc2bf', 'legal_read', '\xddea47a39ed7462f744510ecee951f63a07b89afec4f8d0d753d1dfa4716594b', '\x01135cc3a4dfcfac6e73ee627463bd146840fe5d0091030e0314fba24d42f6e382d482254aff33decc4452aa7995f46f32aa2828a3805baf2de83f7a2ccf9f4a76', '1238601a07adf59ae3fa2af43782fbcc', 200, 1, false, '\x718e61d67084cd3c', 37, '\xcd0e078312f2c468785ef0bb9d33ff73ec5eb4a0ac94e71bf5bdb52afd5d5c4f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 120, '2026-12-25T01:58:05.611106Z', '566b0176755cc2bf', 'legal_versions', '\xc4388f62198e4044b4eec609aca46846cd2639762e51b785358116c263b938fa', '\x017826e5139b25205afe22c4978f3ed42b3e850b7ae0681c8afc3f67eb8835f4ce6585f86ead97ab335fdfccdadebe401890b3026d3e257f909f79f9d4e5f19872', NULL, 200, 1, false, '\x718e61d67084cd3c', 38, '\xcdd9b2d116e9ce9c4bca844072059410550d2fee26427b426ad7138dba2c7877', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 122, '2026-12-25T01:58:05.61807Z', '566b0176755cc2bf', 'legal_read', '\xc4388f62198e4044b4eec609aca46846cd2639762e51b785358116c263b938fa', '\x0196713bec0a1f19b617a3a222e3de9272ef87028578c62d94a49bb4010c97a152d7f42e1ba5af53393ce0e7e657899d6d79aa07a09f709447fe0a017230405184', 'e18848ff81d2572ed59a8230687eee5b', 200, 1, false, '\x718e61d67084cd3c', 39, '\xcabb405661164eac7bc895a4ae16f3d43981b9c6d0e3cdf54d64aac37aba6009', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 124, '2026-12-25T01:58:05.626045Z', '566b0176755cc2bf', 'legal_versions', '\xffe801565252027693f52f99a89cd1e99f2ae5eb277fc8e4a337a5ac4bcd4b2d', '\x017f16d28ff103ac43e955284e6780a296f05ac7b22b4268b90b33dcc7b5bd537843c0140f16afc8586812d2c34b30f218b9ee4b91843f529aba26f10bae35fcfb', NULL, 200, 1, false, '\x718e61d67084cd3c', 40, '\xf2a0b082a09351126919369eea3951d7a0892a7c97a7ce53c3cf8dbc91b43927', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 126, '2026-12-25T01:58:05.631847Z', '566b0176755cc2bf', 'legal_read', '\xffe801565252027693f52f99a89cd1e99f2ae5eb277fc8e4a337a5ac4bcd4b2d', '\x01861440a3e3bf694ba8ba9b9eeb273e72c6e14e020ce2bd459979dfb12cb5550a2c9fe451a5e6fb6da43d9693e2f7ba19bd1d1878b8896e77869c5af2f7bd6f39', 'dc0da6c406ff3d976faf7fe587ef7bc8', 200, 1, false, '\x718e61d67084cd3c', 41, '\x54b99aa5694f1aae611c8881bca84fb441409136d11b529edc7732eac9c0fbe3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 128, '2026-12-25T01:58:05.638967Z', '73f141804f14f724', 'legal_versions', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x0149eab130f1483b4a4bdd6bf9bcab11b7d62b67be78206d6cfea640f5cee9240da3122d0f9850911714f399090c2d96a69cd777c1fe49a9a15fad21dc87f4bdd0', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 21, '\x88fe8793b42bf47bd2f438743e4d5af4a639db8445fc24c7543a3adbab5c5bf3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 130, '2026-12-25T01:58:05.644682Z', '73f141804f14f724', 'legal_read', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x01d20c6d3d6bb72d241e7e14a125e54481bd68c714926a63d3b5e9d5e35eadd448896efc8307b08481bedf0097350eaf6931db9775337474f584216c54a02042a6', 'cf9e0972c66eb0a3e5737b6cb9a0839d', 200, 1, false, '\xa7ac37390dcdb52e', 22, '\xec654c634f5c812b9903a929f8efc9f612d9635e7fbe1811a21e5f936a7a01b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 132, '2026-12-25T01:58:05.652009Z', '73f141804f14f724', 'legal_versions', '\xc1ed5a82968880c8c5b6ee7721116cc64595546fd6e4e1e13346978c4e895fb9', '\x01bbf49358969fd31017c9b1a59cd23c45501261d9b1a2b24be41ef1a7fc7cb25bbb74ed6fc753a4dbc1d03da4322f889f7c8417356705b2f47e0a988c37e37678', NULL, 410, 1, false, '\xa7ac37390dcdb52e', 23, '\xa0329cb5483db9782cd4391c3dc18cf947d18bfbb562061fa4bdadd8e44f602c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 134, '2026-12-25T01:58:05.657955Z', '73f141804f14f724', 'legal_versions', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x01c7ccc8c96466fdf9d876b3858f0f9cc084ea6f84fbae1c5a14daf30dde153e79e6e74610835a3edf54536061a614833abed2cc0d62c3df071ba5a984ae95a0d0', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 24, '\xe1acda2db42e967ceb1e2e5eb876652ad4cfb8d21cbbb3b153095d4ccc5701a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 136, '2026-12-25T01:58:05.664367Z', '73f141804f14f724', 'legal_read', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x01c6d2b0f44f627d07136708ec1db063c9f1aacf8246041ee0c5b8295e268577cfd6404602d497ac7d05bd8f743295c7c5ac8518b0e90ab4d72116a22f1dfbf472', '387b8a962c3eead527ffd5f46658a431', 200, 1, false, '\xa7ac37390dcdb52e', 25, '\x23ab6eeca9143811b481607d0ccc4016c6809b45243c101a3687ce435f8eb54a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 138, '2026-12-25T01:58:05.671823Z', '73f141804f14f724', 'legal_versions', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x014151f0f00b37d3d160673a0b09622129e9a90cf35f80daed44d86f8d06365fef6f4491a0197c0de86264cfc25e62ca9733da035500d8c778236027a2a63570dc', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 26, '\x362660d2f5364fd38a2c0c8bf23c8ef9957b8c6344c5b24acefd6cac62da7386', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 140, '2026-12-25T01:58:05.677965Z', '73f141804f14f724', 'legal_read', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x01f82e5a1c9980777f30979678ca599bb8b5b6a63464991ae8ff9d3edd4ecb2ab6c000d524dcfd99b37e962e77ab6a7f0f6e319c8937e0b6c5d4a91fdf77df9665', '6de6eda4833cec2c01b9bd79e721f6ac', 200, 1, false, '\xa7ac37390dcdb52e', 27, '\xa2ef8217f74392261fcd668ebfdadd801ca411490273b024b632d92566505399', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 142, '2026-12-25T01:58:05.685272Z', '73f141804f14f724', 'legal_read', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x016dfe3cf305ce9455d7841e78675eefcea5430bc94c6139556b4ac4a12835c848cfa73749f3d69527650f41f89a48e3a29c7abf374f13b9bb0461dc35ae8db019', 'cbc726e5622e8b58d4c6bfbea933ae5f', 200, 1, false, '\xa7ac37390dcdb52e', 28, '\x6435195251d915f441ac78301909f36bd2a396e9eba07fa3d7525eeab58ac808', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 144, '2026-12-25T01:58:05.692622Z', '73f141804f14f724', 'legal_versions', '\x7011115a834e2b26f80aa0579ec138715f814563f23eeb3dafc8ea1b25afcd96', '\x019a909e4755e8895a1a4609b2205639b6a8d207e9b6dc4f9d04b8178e152f1e30fd7eb070c3fbd5d1c815e7236c9d15db21d01aff904849ee35c436168e03992e', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 29, '\x41f400214c6435ba0fba214493df2f9a909c0c79aa1b6f442f4f69e278c5b3f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 146, '2026-12-25T01:58:05.698983Z', '73f141804f14f724', 'legal_read', '\x7011115a834e2b26f80aa0579ec138715f814563f23eeb3dafc8ea1b25afcd96', '\x010159cca5ccd545efb8eb676b6e1592822b7d7a30907236593cbad800dcc1764a3aa8e82aa4dc74704744ab33917c12ca31110c75152d980860536afb1799288b', 'ab8edadac18d7012eea899cd45558811', 200, 1, false, '\xa7ac37390dcdb52e', 30, '\x8db4aa77ee4f7219e22eb512f01a920cde534de5536534358adfb54c7222c939', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 148, '2026-12-25T01:58:05.706935Z', '73f141804f14f724', 'legal_versions', '\x51ac5783dfae627d3f43616836bab22638f580437577008ab499c4c219f6bf2a', '\x018707dd5100da33137a7df0ccf5c42e23b6d96cdce7d08d5b6cdb3ad0b3d8485199ad33b1f28bd80c55af8a7e9c5158d2e068b3df8953f8f50b36b1d30a9c641b', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 31, '\x080e4f96768dcf025ba55a47380392058d154b06d18301997190e064be3563e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 150, '2026-12-25T01:58:05.713225Z', '73f141804f14f724', 'legal_read', '\x51ac5783dfae627d3f43616836bab22638f580437577008ab499c4c219f6bf2a', '\x01c84924ad4f1b7aa8a02ae6e4aa1ff4794280d95c5c4dd5d76107af313c067a4131162f1201194e5e2a4c75c9c28e8e83f8e729ce8e67b4eeee64cf98a389bce1', '84dc7faab47ae250573ccb03db86d66d', 200, 1, false, '\xa7ac37390dcdb52e', 32, '\xbf4dd31b47dc06f3bc8fedb38e015cf19240985f7d12ad25ef26477e99b9e04a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 152, '2026-12-25T01:58:05.720899Z', '73f141804f14f724', 'legal_versions', '\xadcedb7a5511ee9cd692de3f44ed337c9a9b4025b40b2ddd07a95d0a9a5bccda', '\x0113cd2a57ceb270f483d06c0b28da755b2bf156f921624e2689d077cec354ddae149d9a1ae734c018e79ce72253c442ef817ae90a2a1866efb5a7e196444ddbfe', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 33, '\xe130062d66ddd6a7939d2e38801bad10490a1ed78cf7954deee14a08f54ebb63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 154, '2026-12-25T01:58:05.727235Z', '73f141804f14f724', 'legal_read', '\xadcedb7a5511ee9cd692de3f44ed337c9a9b4025b40b2ddd07a95d0a9a5bccda', '\x0126582b7a67686f0d84c733515abf8b0720591ec041765b7727bea93e7ec5578031f40212ae31aacbef4eb8422e741a40a09d99dcd1c74435bae7d3320f0ab2de', 'c7c97746c11de0141f33a3fe8ae20cf2', 200, 1, false, '\xa7ac37390dcdb52e', 34, '\xfab9eaa72dfb93972b4dfff793747fb6a6b2db4d20e79ba881a52a4038e314af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 156, '2026-12-25T01:58:05.734201Z', '73f141804f14f724', 'legal_versions', '\x1d800266063b0a68e0c2d27b8aa5a49632ea07c227e48e30264551e07383dd84', '\x01464a95ed4f1b2b47f6059793c61d8575d5d5c8e6ae960f78fb80a4a68f39930ffada2a430f0ce9c9fe1cfec72c9169fea82be3d1db1dd3b27d1897087bb5d563', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 35, '\x93eee96932d59461359fedf747f70f535e16eb5aa3af225c55be7a31c3adb9ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 158, '2026-12-25T01:58:05.739723Z', '73f141804f14f724', 'legal_read', '\x1d800266063b0a68e0c2d27b8aa5a49632ea07c227e48e30264551e07383dd84', '\x017aadf7cbac85f3588ce782f961e64f9694c3d81ea97ae45973432e0840da95d4a8aa4722c39cb4d436353e429507bdd43aded1c662846d50628eb69a68fadb8d', 'a3355fc40925622cf472e8fbca930f70', 200, 1, false, '\xa7ac37390dcdb52e', 36, '\x8119db6ad997b654be8a67763334708526d1915285b948cda0405bf1ee082b8e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 160, '2026-12-25T01:58:05.746368Z', '73f141804f14f724', 'legal_versions', '\x56d81cf2d38fa96924f65bdec7c563dc9321f912b8c0da63aa22049737b1bdb7', '\x010176e69eebbe460459af65969f1e4c3d11d9cf6d4641d9c9de48c76e59fa7b7f5d594d2d61e6f210f9cbe2e029edf6ad043511bac843d1eb2a02843d38266c8b', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 37, '\xecb4f9c4c775ff8ba49aece171eb171b9ea126040d86ecece19c73344634321b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 162, '2026-12-25T01:58:05.751787Z', '73f141804f14f724', 'legal_read', '\x56d81cf2d38fa96924f65bdec7c563dc9321f912b8c0da63aa22049737b1bdb7', '\x01e743284e8bd525fea6e705806a15d97bc6dc4f5256fe8ed8302f66d75bf284c516000ab85933e00b264e631213b6bfe3ce077cde33627aea79bcd31c80a8ff29', '3dd03d9345b8c88cf8ac5140e3566adc', 200, 1, false, '\xa7ac37390dcdb52e', 38, '\x935b477c79eb5a0b13685121e2dff4874011f74867214ad5e023c79f5f715f33', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 164, '2026-12-25T01:58:05.75881Z', '73f141804f14f724', 'legal_versions', '\xc6a71344cf28d1f296f7f62efc4747dea1127c381db47586b776b10875d88a9f', '\x014681e6b93fbeccaf80a17f5b69edb83c5f32a8c53dd22fbb35d769c872c8e524ab7d8f8bb9ce2252f35ca01b4d07c53f0caac648fd3d1dfec4d0101e5ded0ac0', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 39, '\x168ac0a81c6c7a0fbaf77d2304b52759cbec40040ebd4bf60d9c88871475a818', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 166, '2026-12-25T01:58:05.76473Z', '73f141804f14f724', 'legal_read', '\xc6a71344cf28d1f296f7f62efc4747dea1127c381db47586b776b10875d88a9f', '\x011ed71265e344429a902db33b43316cf4f947fe97064225c08b348ab7951c711a61f2881963f17fed5835417cd0d688e92eb3fff4e11b6fb1fe796f3bbeab333a', '7038efa224db23e39fd5f6ed64110fc8', 200, 1, false, '\xa7ac37390dcdb52e', 40, '\x4703bc318367f2bad5da0c61c344cd15f0138e5b0bab5f164c181f07f16da741', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 168, '2026-12-25T01:58:09.488827Z', '566b0176755cc2bf', 'create', '\x4547451fa14abec678a59010a16afea53cf4a7cbcaab1241293cb412a605e63d', '\x0198e173e26e5404e03a0dcd74e9c67d0e3f996cd1b29175d26c4c4c18179f0b698989210f9229bc8235e93e7001a9673381b572e7ca1b5f8b8e6493a0f19a0b15', 'fc6ab1649da79509e9c3c3c7f07863d3', 201, 1, false, '\x718e61d67084cd3c', 42, '\x4a89e00df4df2f8ca002d856d7afe709b98c70790c93fed40e80055123103ed7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 170, '2026-12-25T01:58:09.511632Z', '566b0176755cc2bf', 'create', '\xbad7b0e95441aa52597387d1ed469a2797b1d230ccb8b03b9264b07d6cfd3e9b', '\x01676b3375cbfbdf8bbfc1625080d841eaabb3e5e6a076080d8147eb27b7bfc5213c2798346d9c60d92ed4f9f215a8256a348961222aa631fb92f3ff0d86e3907e', 'ed7842cb373309cfb905385496dbcdb4', 201, 1, false, '\x718e61d67084cd3c', 43, '\x38acf21989ef66f5ac97b0aad59ff00c86ffb2aee93b075cb9b5b3452e4aef7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 172, '2026-12-25T01:58:09.533948Z', '73f141804f14f724', 'create', '\x127c3dd1f54bce46f90f453e7ccd4f37aa87745eec4490173a541b1583227c21', '\x0196b72ba002af1f7ddf4bfe819ff03f4c8c6035811965347b356212a1a7cf212c0becbd2f44f1fcb3c50d0cfcf6ad4bfad3666a7852f6684c2b6392754be3ce04', '6d3f074d1b733bda7b78d66e35a7305d', 201, 1, false, '\xa7ac37390dcdb52e', 41, '\x4d89fc99ff532af361e4668a1febe4e5344c407af23679dbe3d10818c54ead3c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 174, '2026-12-25T01:58:09.557195Z', '73f141804f14f724', 'create', '\x2c10474c99a381b43f991fcb164ede9d5bde1db09bf078927292fa543b0e342f', '\x0119506d39f6496381090b7b298c5ce9b6539d7281836ff2ec04ff34cc7782434a5dcbc3e0a227f8b0712acb4078c1c25e2d0b4a145a7bd6b6382dd1770179364b', '2554b683e22d47f83b6a3b7b2bf1c79a', 201, 1, false, '\xa7ac37390dcdb52e', 42, '\x2aa2caf61ce9df9a4c407c5d255c03f13459ba3548b67817a4af28907372c1aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 176, '2026-12-25T01:58:09.564076Z', '566b0176755cc2bf', 'legal_versions', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x01d3d337a0f8b0b9a606516aee2be3cc1f979039a9217ad96ea50884f76f85e227a09ec9425c71593b3aa44af08e609e2b16f3386a92aea9769751525ef9124a4e', NULL, 200, 1, false, '\x718e61d67084cd3c', 44, '\x496735ab6659156db385a0662d29e2ec2e8464bf2a9718c1c5e4999314f5121b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 178, '2026-12-25T01:58:09.570515Z', '566b0176755cc2bf', 'legal_read', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x018b0fccc46199455a2d29c603172ff294dde210ef559e328db1dc0c9f7d093d1038e4e01332dcc1ac1dd9f46de6ef75a658d761318c7840f94f44f2bead361385', 'dac7ed21b3384a376e17417370483295', 200, 1, false, '\x718e61d67084cd3c', 45, '\xef8c8732afc3e094171de74760a575a768cf42799a381fd9acc111a855a1d277', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 180, '2026-12-25T01:58:09.579314Z', '566b0176755cc2bf', 'legal_read', '\x495e4d70c2131a8230d45b5b5e9307eb151b6d1cb8525f99c92efe9210ea9b4a', '\x0195069eae8b62ce6e1c10b9ca183b16b73949758e05d1d2add337059cdf3ce93e88c1d695c3b6c7c9cf41b81a1b67ab6e04ba842476ab4db6ff48957c802a7bf1', '5c74cd03672c14272996319688bd7ba9', 200, 1, false, '\x718e61d67084cd3c', 46, '\x9d208a8905e4f41da8e7ba845a2d7e062ca45580972b41729ff25995f811a453', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 182, '2026-12-25T01:58:09.586394Z', '566b0176755cc2bf', 'legal_versions', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x019d94b9b12a760e694e6788987847dab9fc417469bd31e7eddaa66140fd3cf63fa735b9dc4fb05b925087d253e7a7f8ee129c0506871823c49a12e120758394cf', NULL, 200, 1, false, '\x718e61d67084cd3c', 47, '\x9da7dc924f995f444628039dde35a314c3bee250d745771b883103d60bb7c859', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 184, '2026-12-25T01:58:09.592138Z', '566b0176755cc2bf', 'legal_read', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x014c4f841889830c4e98efb3c69c55098aafa99550b9715270e6e0114bcadc4d0a99420fbbe83c9a8385abba9542cd5597d596688829501263f49e3796acf72433', '65650020348e9077eca14f5c62117816', 200, 1, false, '\x718e61d67084cd3c', 48, '\xeafae7d20f52d17a7def9e55a7586de7c92b392ddd911457c6b73a84e99c7ca2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 186, '2026-12-25T01:58:09.598945Z', '566b0176755cc2bf', 'legal_read', '\x56a747cd9783eca71aadf93bd47a15d1061de1537b40a2b113bf17f96db981a4', '\x01bd3ea4b38e311639455e352fcf669de59c805793e6b6a45e59051ed99abfbd6d7b72cffe1fed395fc4fb36390566aefca66572e23b01528d73a14160941d3c54', '7fdebb86eed46d2a057e4926eab1d8f6', 200, 1, false, '\x718e61d67084cd3c', 49, '\x70d991201db5d71c413bd822b41b22bab5ad455a6c552b6367c0eeb9e5ddcd9a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 188, '2026-12-25T01:58:09.60665Z', '566b0176755cc2bf', 'legal_versions', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x014f26c8b09dd616ccd22f9367cb930fc9dbadfecfc5fcb60428ace0ee8c13d8a72013cb0a3dd7e893d62d88e65e00143be4eed1cf6ec2cf32ce92de501160af16', NULL, 200, 1, false, '\x718e61d67084cd3c', 50, '\x8de27c485cf9615c4da28df6f33efebf2d7220ec873cc83e07fafc2c3420f946', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 190, '2026-12-25T01:58:09.612313Z', '566b0176755cc2bf', 'legal_read', '\xc712b99e3bfc56349257741c7928719383260b59fe40655a234cdc41199393cf', '\x01cade12d255820311ee6c9674f6c1602ed893a9cf00ee4d6c9f3222468cfcd280549ed25ee426971d3284fec1e3715f7aa083157d2bdb94fdfa6c149bd711a910', 'a3f3bbf237592bba24f3e1e074e24b4b', 200, 1, false, '\x718e61d67084cd3c', 51, '\x63231889177d7f9c3990c6b2d859a0056854fd3b822b24ecded136434f245ddc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 192, '2026-12-25T01:58:09.619738Z', '566b0176755cc2bf', 'legal_versions', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x01d4e25102043f0b639070701ad24c2beb6e7092f012c4a903189c7663207f8914ae416b48032e5943c6c6ae4cef24f0457976bae2d610e394d9d8913837dbfa03', NULL, 200, 1, false, '\x718e61d67084cd3c', 52, '\x3ef021a72fe9566cac33a22f2b6d1768744dd3a739b46846ac6b14d1f1731d34', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 194, '2026-12-25T01:58:09.625551Z', '566b0176755cc2bf', 'legal_read', '\xa3c0ae67e0209af9b3177762284235d5b35b14b22d49311105b35436e331cd01', '\x01edc030c8d1fe3dffb2ffcc556eb70583d78cc051016615579aef7ea3c11a343571cdd8b826e44d05b9a8a52fe0ff62c611415e15e2bbb6341117f5709b840222', '1bda18f0366b1cb1bf3851edd29ba6e5', 200, 1, false, '\x718e61d67084cd3c', 53, '\x34925a1701cc690def85265450b5db6d5a52a8dedc79805d4075024fcf0a7e91', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 196, '2026-12-25T01:58:09.632767Z', '566b0176755cc2bf', 'legal_versions', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x01bc4e132383593e31cd067e3c97c3a915eb87430227257c45317702c7e3384e06912a2a737c7d3d9c1af4827ad2fe69641785f2fd405d525f8245378323a741d9', NULL, 200, 1, false, '\x718e61d67084cd3c', 54, '\x65b7358761092b8cfc6f572006299f10d3d7b4d600a24d8a6a5339db5d32eb0b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 198, '2026-12-25T01:58:09.638833Z', '566b0176755cc2bf', 'legal_read', '\x459ca725af3296b42e8bae576df445021f0f1d5784cb0fd176ae24a864039dc4', '\x012fdc8289028d0ed74c9b130e90482a84f6d362728eb12f35fed06784a308f8415f1ce1a531c20f30150b36a4c0538e9e1d40b4f8cf52cae3314f6e51635d008a', '35c1af0475dc9b78293d505094d40b10', 200, 1, false, '\x718e61d67084cd3c', 55, '\x71d2f575998b2cd1a1ff4d0207dd54e566e8a91b17bcca842cbffaaf92fa2198', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 200, '2026-12-25T01:58:09.646603Z', '566b0176755cc2bf', 'legal_versions', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x013c84613bc4416570799beefe1e2e75726513e9fd20dfe5553da023127bedd8a3773b1816b946224347d43a7323ad62bac184c6f46a4bef36c6ca0eca23c0797a', NULL, 200, 1, false, '\x718e61d67084cd3c', 56, '\x72da436c3548ad71bb98b12a01ff9d7ed3f207127c413d73eacfa59f481b8e15', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 202, '2026-12-25T01:58:09.653638Z', '566b0176755cc2bf', 'legal_read', '\x950e20990b1fa29e39014d52f7cacc3f8c4294daa5a2e272b3a7b09096a6e1e5', '\x015a65c33f34751c072d14a5c91dc00becad7edfe1a312e5880cf13c965b442269c86adda446ad4ac3cae35a40f099ed8ae88ebe2f99a3c5268c7fa34ccb7725ff', '0535fcdc57ab5b00987bef8b47b4c58f', 200, 1, false, '\x718e61d67084cd3c', 57, '\x00f356d87888f7bee20bc2d890d78fece29bc32b37bf1abc5d9f6723b26d05b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 204, '2026-12-25T01:58:09.660718Z', '566b0176755cc2bf', 'legal_versions', '\xc825076c0554b9a49e5e5bf98e78651f9463739ae150e51ffe9cd6b8748cd54e', '\x01c9a5649ebf30106a386a19dd5fabfbe41a23bf478b75d776b22035b50053d0891d9d2e9aaae6fb9b99fe6e076e9fb6617f371845b7f0925f9bff4f4433dab59a', NULL, 200, 1, false, '\x718e61d67084cd3c', 58, '\x21ce8ab0d7e0aecd9d031d363716006b662dabb21ad89162416de0c850ff0c1c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 206, '2026-12-25T01:58:09.666279Z', '566b0176755cc2bf', 'legal_read', '\xc825076c0554b9a49e5e5bf98e78651f9463739ae150e51ffe9cd6b8748cd54e', '\x01ab8db26b3a91e515ebf3e395b66d907aea76ea058895e9800b68fd9134a104840cfe2d843bd50f7bfd6cbe54b81d77d9464b9a11b633bfd58cc8a38ead1a1724', '15bc8bcd173d9465d2e3384f33d5d542', 200, 1, false, '\x718e61d67084cd3c', 59, '\xd9192b171bf231bf064d5053975b310526dd858db68f47a067b3067e435ba428', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 208, '2026-12-25T01:58:09.67299Z', '566b0176755cc2bf', 'legal_versions', '\xddea47a39ed7462f744510ecee951f63a07b89afec4f8d0d753d1dfa4716594b', '\x0135d1c1175c6347d2ee3c24cbf1f55411b012829fc3f263b9f056ee826e1a5c8bb5cb77040512d537e3ee8bd03796bf75f8bfbe73be9e83d3bd8763c6c41bcb6c', NULL, 200, 1, false, '\x718e61d67084cd3c', 60, '\x4a33d9d073cba1e16ad572bd2c001f988e633d51b70028206642d42773ef6729', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 210, '2026-12-25T01:58:09.67847Z', '566b0176755cc2bf', 'legal_read', '\xddea47a39ed7462f744510ecee951f63a07b89afec4f8d0d753d1dfa4716594b', '\x0159c4d2b147b96322857fe0841d78a5c9b146fd38a96a647a1f61808681d2a9786ff9c1bdd7070cdf84465efafb41cd300c282fc14a833b618aac90fef7f137f2', '1238601a07adf59ae3fa2af43782fbcc', 200, 1, false, '\x718e61d67084cd3c', 61, '\x0a061ce3e37cde2d034cfe06801851434ffb7e353ae545e2b2b75b8649e2f02c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 212, '2026-12-25T01:58:09.685411Z', '566b0176755cc2bf', 'legal_versions', '\xc4388f62198e4044b4eec609aca46846cd2639762e51b785358116c263b938fa', '\x0190511bbfa443f40b76c79ca29a99faf86f17edf8fa8fef678100c86edc2af0347fef4fe237680c26822cdbdf608f801b1d5ac54b34a582b04c1e1f36f8678444', NULL, 200, 1, false, '\x718e61d67084cd3c', 62, '\x758dbe8873b1cd3dc57a98b89033f89f4a80e1d31369933e1d035e3527e813ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 214, '2026-12-25T01:58:09.691158Z', '566b0176755cc2bf', 'legal_read', '\xc4388f62198e4044b4eec609aca46846cd2639762e51b785358116c263b938fa', '\x015b1ebafa37113d8b1a4ab5ac86506c63c68bc07d6ea0f3cff9b285323049fe6c66abd3d826419804c1ad352ec9ea5a89dfcd72a30cecc3bbb920622e6a882548', 'e18848ff81d2572ed59a8230687eee5b', 200, 1, false, '\x718e61d67084cd3c', 63, '\x4c125215f0a41982d9bcfec755e9bfb7f4f01c57fde243e86db4cf53f5b4de06', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 216, '2026-12-25T01:58:09.698129Z', '566b0176755cc2bf', 'legal_versions', '\xffe801565252027693f52f99a89cd1e99f2ae5eb277fc8e4a337a5ac4bcd4b2d', '\x0178cdf855e37ae3079f012bd79bbf174fd2718f1e4a3b2d7d21ec52b04568baf9f6bbdab17e5d4e59695e5cc04b9e7fa012ca205e8348329893fa8130dd683cee', NULL, 200, 1, false, '\x718e61d67084cd3c', 64, '\x933bf331fada986bfd6ba593836378b0b2612da5983e5e55e1411ae91519128a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 218, '2026-12-25T01:58:09.703993Z', '566b0176755cc2bf', 'legal_read', '\xffe801565252027693f52f99a89cd1e99f2ae5eb277fc8e4a337a5ac4bcd4b2d', '\x01b166fb991610297fe52922910b694d6499b551ca1345c2a363e1b3994728a459879c42d3f25d50a5040f72b49f8098a168f752080a30e37f15f34331aab0ef60', 'dc0da6c406ff3d976faf7fe587ef7bc8', 200, 1, false, '\x718e61d67084cd3c', 65, '\x8e42635b613041999d84ed876bcbd497f0d73e82dca6f947acd41ea797ebd08f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 220, '2026-12-25T01:58:09.710962Z', '566b0176755cc2bf', 'legal_versions', '\x4547451fa14abec678a59010a16afea53cf4a7cbcaab1241293cb412a605e63d', '\x01992712492a87a132bfe1eb497569ebc37122c619dd778b8ec5661d98dc2b69b37cd0d50db94eff19a2b2dc62d17fb2dbab39c8626ff24c982391be93e1953d16', NULL, 200, 1, false, '\x718e61d67084cd3c', 66, '\x264e364473c0b57e2ade6ae83fb6f453a28a0729639a7c6b1f9ff07569e9cfba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 222, '2026-12-25T01:58:09.716652Z', '566b0176755cc2bf', 'legal_read', '\x4547451fa14abec678a59010a16afea53cf4a7cbcaab1241293cb412a605e63d', '\x016ca3eb93bb8a0850798a3a05d0d272be75972daf5e31b5d982683f49c6c477ef0e43596e15dfe9e8bb2be6f9b9ac55749a85f3ffedb470029af2683e7f3d1317', 'fc6ab1649da79509e9c3c3c7f07863d3', 200, 1, false, '\x718e61d67084cd3c', 67, '\x8ff9047258fb390734cd1327e55101da4a100ee9a90f8784f06ab7b4373b2796', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 224, '2026-12-25T01:58:09.72364Z', '566b0176755cc2bf', 'legal_versions', '\xbad7b0e95441aa52597387d1ed469a2797b1d230ccb8b03b9264b07d6cfd3e9b', '\x0144703a8a9703743d0e3fdd522469149bb7672a01a2f8e538f13879d1f531dbd1f3539e76692d72c006a875558974012824db7d4cc4002f55b0a2f82e2b2d56be', NULL, 200, 1, false, '\x718e61d67084cd3c', 68, '\x0424636a2c41eca3331dfb1690824c4f13918f78a2ba8583a3a7e7e52d81385d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 226, '2026-12-25T01:58:09.729242Z', '566b0176755cc2bf', 'legal_read', '\xbad7b0e95441aa52597387d1ed469a2797b1d230ccb8b03b9264b07d6cfd3e9b', '\x0195bdacdf76d2ea6c0273c82a1d63e3887469f076b918fbedc1b94146b863fa020021d1588727ec23e5fbe9186c4c578db78ea9d38b74817ddecae3a94485fea7', 'ed7842cb373309cfb905385496dbcdb4', 200, 1, false, '\x718e61d67084cd3c', 69, '\x9bf385100183f019fdc9591afa3df2014bd2df9fc2cc74251aecd04f57892786', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 228, '2026-12-25T01:58:09.736159Z', '73f141804f14f724', 'legal_versions', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x01a1a061131041c79ab2fbe94f01b03105fb53f4ba75beeb0355c90fabc479b2d7480ed3ef823fb344ec80792b5f3368837ea3342c72f7039cf5d2aa532fc70a22', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 43, '\x2e2765af81d8b56471d7217bffc9dfeac887f526ca749036ede89fb01217a651', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 230, '2026-12-25T01:58:09.741787Z', '73f141804f14f724', 'legal_read', '\x217596b66cd3fd03a0ef17bb299a5d7968b3224870f3546453dc3a8d2dc36f3c', '\x010a65ff982c3fa68a83f26f94b9f55356ce7769b103527013ffa2878e1562ea03b5730565b064b4f90a67b6ffa375fdc750a92b709c4e864967d3eefb56807b0b', 'cf9e0972c66eb0a3e5737b6cb9a0839d', 200, 1, false, '\xa7ac37390dcdb52e', 44, '\xffb0432f55e2a2c19d22cf9b9a7aeaf05cc64d5b4b058a00808e4f851440e2ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 232, '2026-12-25T01:58:09.749473Z', '73f141804f14f724', 'legal_versions', '\xc1ed5a82968880c8c5b6ee7721116cc64595546fd6e4e1e13346978c4e895fb9', '\x0109b22ec4e4da1b5764f8c0c89cadeb437569da2f045da206dbdc0dce2e98534e4f410e4a0b843e17293bfcae85234771ac62c7914f4a79f38feaaca0ff8c62a7', NULL, 410, 1, false, '\xa7ac37390dcdb52e', 45, '\x09d4babf29a3d3473320db27c9b1180be509f543f5bfb7cc1335e0b05d4b30b2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 234, '2026-12-25T01:58:09.754976Z', '73f141804f14f724', 'legal_versions', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x01270cc6ff648d9db5027b17f26998fcb5e92c0c73ff18d9a5fcaf277a986f8a6612dc363fd869d6751b701cac12fe5e54ca211a5b25549eaa5f39b01d05188754', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 46, '\xdcdeac3c0043f940e41e71528bb9feedba7cfc2f4a890a66d6630ec2394016f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 236, '2026-12-25T01:58:09.760823Z', '73f141804f14f724', 'legal_read', '\x22aa99ce8ea5905744a6fd9f55f7ad5bfcced583d04ec03c390d39b36e1b26ec', '\x01f558253429517cf80ac2fd09de0804c8168ec81816df7a30bb9805c0229a45c46dd212e636b4e37d8926a0971df941ad126d949e873096b13a332b26b299e6fd', '387b8a962c3eead527ffd5f46658a431', 200, 1, false, '\xa7ac37390dcdb52e', 47, '\x1d18b6e72961f16b45e6c978013a09b8292bb458cbdc35df04640d8c029206dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 238, '2026-12-25T01:58:09.768238Z', '73f141804f14f724', 'legal_versions', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x0160a20f755c3dd446ce43fe80e5840045d315e400175ca4661d358a268ad281e2e7236a91bc5e278e4e2d83186cc9165c0ec84f219214cd132291cfc01fd0f4c5', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 48, '\x8b2b2c9838d6f66a46ae8037e5f6de5b4c9303f311b6d1f09d81f4d57749d7cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 240, '2026-12-25T01:58:09.774191Z', '73f141804f14f724', 'legal_read', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x014a217f381f2d85ae8a911233901c48c8c32392194c66103cd75b7758adb0bbfb44099e4842140a05a18d4f872d31d0b47c0517b9d488576ec415408a3b74c7b9', '6de6eda4833cec2c01b9bd79e721f6ac', 200, 1, false, '\xa7ac37390dcdb52e', 49, '\x634349a692600b425bb16767cba77f4a33faafbf03e3f4ae21c67698e1701d19', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 242, '2026-12-25T01:58:09.781543Z', '73f141804f14f724', 'legal_read', '\x272036d66d6e1faecd4259945590a62a53737040f602ad04a1c1a1f8b7138a74', '\x0108bc4333bb27bd8ddf42d995702405993500cb08ca3a7d91bb0ba51de5ab73f9ac2985330936f8bae9b587ebca5fb860c6ecce43bc57543d19d1f675b4156295', 'cbc726e5622e8b58d4c6bfbea933ae5f', 200, 1, false, '\xa7ac37390dcdb52e', 50, '\x035ba01a15d08f457ac1d8aa0984ee1f42a59413e2e9ed0d7dd78015297f90e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 244, '2026-12-25T01:58:09.788285Z', '73f141804f14f724', 'legal_versions', '\x7011115a834e2b26f80aa0579ec138715f814563f23eeb3dafc8ea1b25afcd96', '\x01a2b6ba4b20254fa9ce3d9c926b09ced566d3fdd1f75ba39ada1f1422ce2e5248ce0b80d37e68c6814870e8fd6fe7eff8148aa208381493fbd2b3fd5866b8af1e', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 51, '\x5a28b95b785e1a6a9a25e56e67c88876c856d8e827c02f9784fe09ee57af16ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 246, '2026-12-25T01:58:09.794079Z', '73f141804f14f724', 'legal_read', '\x7011115a834e2b26f80aa0579ec138715f814563f23eeb3dafc8ea1b25afcd96', '\x01a86e2065940b76327d9230fca589fe70a29aefdfe0f87a41153050e2324989755efdbbb4b6e22b342a44b2cf077e701f42319a8aae29ff5bad18b1b7860e0dce', 'ab8edadac18d7012eea899cd45558811', 200, 1, false, '\xa7ac37390dcdb52e', 52, '\xe0a5a4ff771f64377029fe3cc72a1e5bc08dca6f81b40547ba1d2f1015186ddf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 248, '2026-12-25T01:58:09.800883Z', '73f141804f14f724', 'legal_versions', '\x51ac5783dfae627d3f43616836bab22638f580437577008ab499c4c219f6bf2a', '\x011e78c88216deda08edf4b17d33af51144ef125f0ce42e6339b485b9bc3021a65d502ae18fd9aafa0b7a5ea6e82e5071e39a482512f626f29c200cbe9db5285b9', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 53, '\x478c7bbf9b2477b5c02d4f5a3d7ef7661255ccf08d21be2212cd5b4c89403bcf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 250, '2026-12-25T01:58:09.806699Z', '73f141804f14f724', 'legal_read', '\x51ac5783dfae627d3f43616836bab22638f580437577008ab499c4c219f6bf2a', '\x01bc3d1d23de3c0a3596f65fcbeeb4e6433d62b6614908427eb053d20a715ee27e319c470363f5efa081ccb1a12b4a6b84503ec64f5f4dc07c8f60badcf51f909b', '84dc7faab47ae250573ccb03db86d66d', 200, 1, false, '\xa7ac37390dcdb52e', 54, '\x7071ce13935a8e9cbe05f4459372875302fd0fd7ccba71b1d5c9042ddceffec4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 252, '2026-12-25T01:58:09.814111Z', '73f141804f14f724', 'legal_versions', '\xadcedb7a5511ee9cd692de3f44ed337c9a9b4025b40b2ddd07a95d0a9a5bccda', '\x01181234c4c9757a02e65de34fb57d586362df91e85a7033ee7290db37f6353b53ad24055671a3b1a3c320db0ab93db0550a682fce49445a6c8170e832385eac6e', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 55, '\xcd299248307a1ac4267e40e3679c7ee97975852dd79d16f0baf4911e71b5535e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 254, '2026-12-25T01:58:09.820379Z', '73f141804f14f724', 'legal_read', '\xadcedb7a5511ee9cd692de3f44ed337c9a9b4025b40b2ddd07a95d0a9a5bccda', '\x01f1177936e1fd5ff2517b32700c7e85266044320fd8bc8f8cbcf85fd46328183756fb36dc734a6b7891c822d9a7c72b63d821fb9a20b5fdd02972183e6d40f37c', 'c7c97746c11de0141f33a3fe8ae20cf2', 200, 1, false, '\xa7ac37390dcdb52e', 56, '\x19d7272d773c599a1857ae0459769f313733165e3b850b5ab2a0999b6222750b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 256, '2026-12-25T01:58:09.827356Z', '73f141804f14f724', 'legal_versions', '\x1d800266063b0a68e0c2d27b8aa5a49632ea07c227e48e30264551e07383dd84', '\x01d920ef37491f00f8463e851ad4c0510e6fd33cf72ca896cf7457119313a0cf47e8cd72573f8ca050cb052c38cb99519f771084be831df2be48fa39c48d5bf652', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 57, '\xa06d8f40b7980b8e2ee92a748d4c28d082256919ef5f115e5e111df52575f08d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 258, '2026-12-25T01:58:09.83298Z', '73f141804f14f724', 'legal_read', '\x1d800266063b0a68e0c2d27b8aa5a49632ea07c227e48e30264551e07383dd84', '\x01384362156a0c6fbcee4dc9ebc2f3e7e86ef0cbd981f5c2163a92730e424e00d30ad25903e54bcb090eec4362eda0060f636ffd94b9237e46fe9d37e0cb171cbd', 'a3355fc40925622cf472e8fbca930f70', 200, 1, false, '\xa7ac37390dcdb52e', 58, '\xb3c2c190eb2d9b08d116b83d27828eaccf18b216e6182d622667fb36933713ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 260, '2026-12-25T01:58:09.839741Z', '73f141804f14f724', 'legal_versions', '\x56d81cf2d38fa96924f65bdec7c563dc9321f912b8c0da63aa22049737b1bdb7', '\x01a3274cbf5f40769c3c2785a012c5ec456df11f03b926c693b681d35beb7acf3a56e269936c998915cd7540750cedb650de1071232f58c5a7f9defb02846020d2', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 59, '\x4b3f4414d2c2cabdc7bc2110b7df1154e74648b0b18c37bf01d816543e75034a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 262, '2026-12-25T01:58:09.846836Z', '73f141804f14f724', 'legal_read', '\x56d81cf2d38fa96924f65bdec7c563dc9321f912b8c0da63aa22049737b1bdb7', '\x01eb3208076097e7215b17d656d1555ede2b9962f3cbc86af2b3fc869e642b2c83a19c247d922a676ef789d3074f2c44e473dd5988e21c9f76eada500fb5a1b441', '3dd03d9345b8c88cf8ac5140e3566adc', 200, 1, false, '\xa7ac37390dcdb52e', 60, '\x9bab33fa9ab2511ef4601a029274f20e4c0f595ee5b2dbff9b9906a7b27bdfaf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 264, '2026-12-25T01:58:09.854749Z', '73f141804f14f724', 'legal_versions', '\xc6a71344cf28d1f296f7f62efc4747dea1127c381db47586b776b10875d88a9f', '\x016a317266a856d31783bbfcb7630050364359125808fe1995db15a9b7582cf69faece9095ae7dcd5f6a55c687e4bcd7e19f8c66a4c70c81435525d4712f605cc7', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 61, '\x6c29025971ca856fa34de41308857913a53cd95502be748cef2cd2a80731e2c4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 266, '2026-12-25T01:58:09.86186Z', '73f141804f14f724', 'legal_read', '\xc6a71344cf28d1f296f7f62efc4747dea1127c381db47586b776b10875d88a9f', '\x01c9e965c89bb11fb8f09681a73affb439bec50928814f886b212aa416f533e11cbbfe8bfd941a4d812c06133d60bef644f039e8df278e186a177e19d3397d2a41', '7038efa224db23e39fd5f6ed64110fc8', 200, 1, false, '\xa7ac37390dcdb52e', 62, '\xcf64a8938bf69460355e765f54a5c2c1449c3ca7ab6e183d74fddbf2c135a4a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 268, '2026-12-25T01:58:09.869513Z', '73f141804f14f724', 'legal_versions', '\x127c3dd1f54bce46f90f453e7ccd4f37aa87745eec4490173a541b1583227c21', '\x013232fcae294dbfa3559f01f391fde9e202ff8233da413792941062a4e9e6edda4bf6d1dbfa012ab807f2cb7481ac975e3ac656c336bea275b0157e27464b295a', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 63, '\xd174d763ed01a365e6efc23fc623f0b9d49c3ade0fa3ea9c36de90ce5f27dc6f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 270, '2026-12-25T01:58:09.875625Z', '73f141804f14f724', 'legal_read', '\x127c3dd1f54bce46f90f453e7ccd4f37aa87745eec4490173a541b1583227c21', '\x01ab82ef6a40c184d177ad44230ff41e8c6862c90662debb1e84041c08ac385d1da2c5d9ab4f94cc66ba22fc91daf8e42260b3c237543b3d2e1e802c676c41eeca', '6d3f074d1b733bda7b78d66e35a7305d', 200, 1, false, '\xa7ac37390dcdb52e', 64, '\x9a008182d67895a94d5e2bd6ddcc1b0eb96ca792a9f8f329318255dbf5b6bfe8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 272, '2026-12-25T01:58:09.885278Z', '73f141804f14f724', 'legal_versions', '\x2c10474c99a381b43f991fcb164ede9d5bde1db09bf078927292fa543b0e342f', '\x01981b638ef1743f2c75a03922d3734039305463ac2c02a041316fe60d1289f7c14471e1cfacdac32eeb9a97c06d9bae348fa7345b000b0fade742880222fdc3dc', NULL, 200, 1, false, '\xa7ac37390dcdb52e', 65, '\x80651a2ed918dc17908271be7dc7baa21704ec6ce8b0aa15164fc4d04c5e84f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 274, '2026-12-25T01:58:09.891406Z', '73f141804f14f724', 'legal_read', '\x2c10474c99a381b43f991fcb164ede9d5bde1db09bf078927292fa543b0e342f', '\x01c8d4795b5f1bce1a5750c7ff578d848d277406abb59b5aba1dbc9b2144ecafd9c5bc75a4f6ba6fa623d9bdbf47ba6e7d70c4bd6911b45a319d0125fbb4030f5c', '2554b683e22d47f83b6a3b7b2bf1c79a', 200, 1, false, '\xa7ac37390dcdb52e', 66, '\x1fd71943388a28a7662180482eab9ab855e55e805bbcf9d28a1a5d92471d53d3', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x718e61d67084cd3c', 1, '\x019c2c943c828b8531530d581234ffd18e89cdd200802d3579af4ea01c6c60aef559e3b9e7f0e38f69c7a84555ec7fb819b82912c85c1af5c960c22a31');
INSERT INTO vcon.audit_key VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xa7ac37390dcdb52e', 1, '\x01fdd066aeadcb6ca493b2c295cc971016a2964e4ee99f66a8033f60caaf6762b416435b3b4ae3a3a180d82380ac6bfd87e7a617137645dc26a1b06b4c');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x6806e4125bf632d6', 128);
INSERT INTO vcon.key_use VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x08df50463503ff29', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', 2, 1798163887879283000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', 4, 1798163888627346000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x80a083b3bef5e276', 2, 1798163869053800000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x69298910b7b5f55b54ce23887a1a3911', '\x871af67ee00f534a342dc085ae4a42d1', '\x014a24fbf6f4a88b28b8a9428a26f5e99124123b904e7b943f38d8cadbe42533bbd87c', 1798163880362398646);
INSERT INTO vcon.membership VALUES ('\xfab3d362522ec1e627942966fa19a44a', '\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x0153ba805e67d955d91227e7084388f135296bfdf0263f9fd89521dadc7ea20b6d1a776c', 1798163881434398846);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x376596dfd9419a3ae2bca03258b8a662', '2026-12-25', 12, 12, 7401, 1798163887057383877, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x62acd7ca889bc71f80a23cf02324475b', '2026-12-25', 10, 10, 6237, 1798163887918474763, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x70aa09e99f80088d', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-25 01:57:47.812117+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-25 01:57:47.84906+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-25 01:57:47.855562+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-25 01:57:47.856068+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-25 01:57:47.859399+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-25 01:57:47.863223+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-25 01:57:47.863826+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-25 01:57:47.868613+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-25 01:57:47.871+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-25 01:57:47.871488+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-25 01:57:47.872555+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-25 01:57:47.877012+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-25 01:57:47.882854+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-25 01:57:47.885384+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-25 01:57:47.888145+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-25 01:57:47.894005+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-25 01:57:47.895444+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-25 01:57:47.900022+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-25 01:57:47.924521+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-25 01:57:47.92549+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-25 01:57:47.925985+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-25 01:57:47.92809+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-25 01:57:47.92885+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '473351ba07dc18072ca2c48139c22fc2');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x984d4999383cb4f16559987ac69056b80b213e92b0f0e83f40239b6fce0af5db', '\x01f15999e4d540dc72529b548feb5e919e96e12605f2c7a8f85b8ca26e4f049aac85e4cfce', NULL, NULL, 1798163869067368000, '\x6806e4125bf632d6', '\x01c64dc921e5721082e24f6f355e1c5713c763eba5f29476148033fdc37fe78554004337297baba9e11c5b21e481cfe46baf08f83b876b169357bf9513', NULL, 1798163869067368000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x829a8e403b3766977f7e62409a83b70fd6b3904376d5080da9203531f1ed474b', '\x01b87aa047a02d1fd02b5b40f6f0a460a1f61be74501568b3b864a9a55848a742771334a38', '\x013dc9680d900086a7fd0fb5fc62c63c7a9859453637fc45bdf1deb5043565', NULL, 1798163872452662000, '\x08df50463503ff29', '\x01645eaa6cecd4b19a59ea6cc2b05efaae1831be1419607adb51ac26d65d010fd34820fdda46aab40440485851c67a29fb87c1b0fa6a312e6ec17695c9', NULL, 1798163872452662000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xd4f1621653cda36f');
INSERT INTO vcon.tenant_catalog VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xfcb6a7f67682ec4c');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x871af67ee00f534a342dc085ae4a42d1', false);
INSERT INTO vcon.tenant_lock VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xcfe0ee8dd3c88f33c5bd2f10869f4431ab4baf598ce2fee2c73919c431828cc7', '\x010b0b60ac813bfe9ef9773f00d1f49618c3e0ece1aa45c23ddbae4b97918ac91e135bdda7fd5fb586d92733a3', 1798163883662748000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x69298910b7b5f55b54ce23887a1a3911', '\x01c96075fff5b8424535fe850437817d329bc1851019a54f2d862b77c631c8c0ee879f5de3e212ef0e5161', NULL, NULL, 1798163878015016889, NULL);
INSERT INTO vcon.user_account VALUES ('\xfab3d362522ec1e627942966fa19a44a', '\x01a463636f509db8c7a0724326956d40391d357bd4f8691c11276611d9722dba737e1e708da1f73be5db8a09', '\xdde3f484dcfca92e0baada2b6491188952a50078aba2c2fe361b160a1f66be23', '\x01d62e2289197e7a07848775af311e33fd73ea5251294f495dd457363776fb0b032b531dcfa0ae80dd386036ef79a3e6927da2c0c08e7077165abd7d7374dca6', 1798163879174193891, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x6e64737f9e51ff306a1c6f1e5feb062796977bfb1a47abeaec42c10952e6cf15', '\x01f278a467cf228428fe23aa8575268634bbff93fbe62e0f9e9c004f280a79a7e3b10ec875f28b0c28ac9ce0e2', '\x15bc8bcd173d9465d2e3384f33d5d542', NULL, 0, 1798163883245845000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x7274bdfae00eafcb7d59db631860b3f7f62b58280d69140aefd2601dc973e684', '\x01619376fff242b7def72f7bd92080e8d1560747fd3eea5f4393e59cb47b7c17a4b4e18e7646a86d9bb5331a19', '\x1238601a07adf59ae3fa2af43782fbcc', NULL, 0, 1798163883277385000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x18946b5a927d7864868ff97f032d42d9f8af4d1e0966a81d44dadc2e64828ef4', '\x01791ba04bea04bfc2e7ce83f02c4e1ffbe5d40c130393b4431fafd549f1d2eeaf39d1082160f47cdff0c3e27a', '\xe18848ff81d2572ed59a8230687eee5b', NULL, 0, 1798163883315139000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x1aaae9786eee5049e8c36eee75c9e5f7a957bb76e6bd278b1d205b30145725d9', '\x01a83f246210e0a43f0f4aca3618144f2e388af670a78e9a1406353262c5bcad4e699e4c3a0957767dbb5697df', '\xdc0da6c406ff3d976faf7fe587ef7bc8', NULL, 0, 1798163883336949000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x060f8687877994c6fcabbcab6e3af0faf10c72efb35337000276d0b9862e7479', '\x018c349c91fd45982b21af3569369100f4d48b4cb10cf2926319370532432d4ef5f44b85f9862269ee00696e6c', '\x5c74cd03672c14272996319688bd7ba9', NULL, 0, 1798163883030285000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x6c0dd5642a11e0cbe011f1232a14c6b56eff7ba9b519368381b46027a5fbfc27', '\x016281146df278e058f1b2ba6db283f6eb7799807ca63124080fa2079b14f004502056117778980dd7da48ad5b', '\x7fdebb86eed46d2a057e4926eab1d8f6', NULL, 0, 1798163883067927000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x707790255227c18543e12087a40d5edc4e3407382697b4183d527a163e51619d', '\x01c84a043ba177347cdd9ee3e521d1982a72eacb454ebe50983131f9862a3418d70d5e37c589bf7ba0a05a6d7a', NULL, 1798163883390375545, 0, 1798163883091653000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x753de5f89e6d2e5d0bab258d6308e6fd0a44c0bb6c7404858769c6a99cc658cd', '\x01e75b3b89faa84b836613d9764ac702689f4e0873cdca9c397cea425fad93ffbd5577f8b4c398f6a5115abed4', NULL, 1798163883399275753, 0, 1798163883113855000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xa885c379094fc0280dd4fc210843f214f0deba7d5044359677539727935efb3b', '\x017ba0062330ec801f79f06b41eea81b44f8fbe82a537cf99103cd8bc881f077183be227c1a3aa0e6a4c9bc07e', '\xfc6ab1649da79509e9c3c3c7f07863d3', NULL, 0, 1798163889488827000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xe882e336fc6c8a64c04a1a82f0795d8bc1c4e4dc4df17e936922820e1afbe548', '\x01d693e1d44d9ba7dd784420cf914ea4a9ed3a82263344f311d482f98fc65c8dcda7d8d4b12c7cbd622a4f1738', NULL, 1798163883413355299, 1, 1798163883160434000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xe6df5abff7647cc46e59c4b8456799b5757838c2aaf7799389f839fab7a33b18', '\x010bed31ccf37a2ba04ef763a3b4e263d57395494ec99a5e10c3d0f8ca1ae88d1aaea95e9e9a75e473b120e5d3', '\x0535fcdc57ab5b00987bef8b47b4c58f', NULL, 1, 1798163883208793000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x63c2d62148b37dc5aba00bd5383f5ee72b00554a6ccd95164ad4a3cff8fceae0', '\x011bfbaa4dd15967ed919c34eaf68eb3f0987b74188c72c7e0f4892c607321cf1ba09888cf145c2021d1c5911f', NULL, 1798163883748048218, 1, 1798163883483539000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x303085b2562863aeb78c564ff14733fbada572db6e80e882502a76e83f247622', '\x018f47c8715e4465c926f78b87904328f34194c65821f16c76da6119464427230251b071076fd3bdefbcdc387a', '\xab8edadac18d7012eea899cd45558811', NULL, 0, 1798163883525685000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xfe542e172d44cb864e04aa22b3fa2db8e122ff2bc23f8edfaa111954cdc4a7fc', '\x0179dea26cdd14a35ffde42866b5bc2e02c4a80900a0072d0c8dcf87cdb07b08acbfca8dd03bafa4e72eb667cf', '\x84dc7faab47ae250573ccb03db86d66d', NULL, 0, 1798163883546464000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x7374b5fce415c860b957782d0e2d81acd258117cc120e7e470b2bd0fa2c2102a', '\x0149d8f1a00a1f369ef0c28c4f44b8f23123293d1d9a5b3dfd968509e4f78ec355861eb6f7fe77a98ae15ea83b', '\xc7c97746c11de0141f33a3fe8ae20cf2', NULL, 0, 1798163883567019000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x160a085695eb3a7f6e677ea6a0899b7928972300a9a02cc8de7ce2b6a3f8f705', '\x017f3e0af6f2143570a99763e7d0dbd5795d9f9088b2b1d8ef348621ae5ca9614cd336306b9078d702e611b426', '\xa3355fc40925622cf472e8fbca930f70', NULL, 0, 1798163883588194000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x48b768e4e53a29fdc541a4b2d4b9cd650516f5e3448c3b1f0ee0fef3d617ed2b', '\x016b5454c3f03f875a81401e09730438f137e0715d7703799d5bd19499f27ff5473e0663428741ee22c039cf62', '\x3dd03d9345b8c88cf8ac5140e3566adc', NULL, 0, 1798163883609760000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x66a75c0e94db8f5154d36b37c4ed6a6c822bae11d500df91003c0e8568106d15', '\x01ca10e109806872cd6b030d7a3ab00db999ac286bd20b380bb686cf8828a7d458ffbd4a26706a23cd66c4fe8d', '\x7038efa224db23e39fd5f6ed64110fc8', NULL, 0, 1798163883631863000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x24065dd942b2d4bc943d2ff8b63b32ccb092698eae160cee13c7837eb0292b82', '\x017fe10f69aeabbd5a00d4cac24672861d93f056a5caa17b516baed91be4173f3979127462f881490f2bb1e4dc', '\xcf9e0972c66eb0a3e5737b6cb9a0839d', NULL, 0, 1798163883442186000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x291cb79ba63855753e8541a32c16dd0f9f9dbf496d8ee2022578cef27d64a0e8', '\x0164f415c54f4c2313b1c053729e627cb6e94bfd7538b8bd8785a0fa1e1bf63e4e33b408d7d075a081f786c38d', '\xed7842cb373309cfb905385496dbcdb4', NULL, 0, 1798163889511632000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xd8d474c006855e718cfbe2ebd17786204d1bd3bf27a7a927cfe79c3b67726851', '\x01cc448ce1c92e16f7ae06c28065551e0cef3002246f92486dca872693e6ddb666f498248bcf09c41c1ecc30e9', '\xcbc726e5622e8b58d4c6bfbea933ae5f', NULL, 1, 1798163883504614000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x56c1631e4b886624e1c3b1cf94473a46072a8249af21727f3746bafebccbdaaa', '\x0198ef444bd4dc9516b8133da5fbf8df8e03e9327ed8143abc9fb3b7f55bbfa24c7a2891a6c7cc2dc32f927ddb', '\x6d3f074d1b733bda7b78d66e35a7305d', NULL, 0, 1798163889533948000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xca8eaad51a8f05b3209ef6f88c14df7cbdd20cfb41cb21b5961ce9d31d4bab9d', '\x016833a0732f5f042aff516ef0827afb0946f36209e5a6e389a1c1ba0d6bcc67d4dd5567747b380783ab2e92a5', '\x2554b683e22d47f83b6a3b7b2bf1c79a', NULL, 0, 1798163889557195000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x387b8a962c3eead527ffd5f46658a431', '\x63c2d62148b37dc5aba00bd5383f5ee72b00554a6ccd95164ad4a3cff8fceae0', '\x01430aee1537c37ad9a9623c26f9cd9040bef26b6cce4c22a9f81bc9dca9bbe6d2ee58d4d5', '\x01de5650bc567994ed46f9605561045ce40cd042c1dc4c411201ef5e7c9a', '\x0175725c9c45169ada8499b62a31d6d7c36810a8f6b6bdeb3ed200bf3ccd911b5a59fc0e13', 1798163883483539000, 1798163883748048218, '\x08df50463503ff29', '\x017653226647f18162776ec3b73b13affdd7649d0f4d80a4ba9bfa9fc2b8601afcd19a72a5a032d6e766a296107cc2517708d599bfcb752d7a50b7d503', '\x62acd7ca889bc71f80a23cf02324475b', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x6de6eda4833cec2c01b9bd79e721f6ac', '\xd8d474c006855e718cfbe2ebd17786204d1bd3bf27a7a927cfe79c3b67726851', '\x010fc8b63af90f5fb3ef03cc5ebbace3fb7d63376191ec359fc8cc23429c838199595d49d5', '\x012b0402ae4e2d6cf9885dbb5113f1d33683dd7237aaf8523d831a203971', '\x018faa209da0fc26f0d19cb9771c0b4a97a70abb6d0cfe290cc8bb1c4ac31d1c63654b95df', 1798163883504614000, 1798163883777428000, '\x08df50463503ff29', '\x010c9f7f2c77baf2bcc6f36591781fdaf400b1811407edb27577fd517a2042d479f6a7473a59cc6883acdfc4f422d78af4878ff7ad71191c9b270343d1', '\x62acd7ca889bc71f80a23cf02324475b', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xab8edadac18d7012eea899cd45558811', '\x303085b2562863aeb78c564ff14733fbada572db6e80e882502a76e83f247622', '\x01371347a8bee39336a6b18722e89a5e07364541404e5b6d20cc5db8feb2114d8428b7ea6e', '\x018956b19efb2aeda1d128929eaf0ba7ac27313747c121bd7f9dfda11c4c', '\x011c593dc69b7ef6499b1d86432082a2435f0786651cf19c5b62eb7e44e0c57c8db960e69b', 1798163883525685000, NULL, '\x08df50463503ff29', '\x011a7c0c73641322e777d1e14d1402c21e2f7dc91c8c84d397b702a671fdf04a325c985b3f673fa2604d54e37d86dfb5e392a48a8ad63302e0aee28de6', '\x62acd7ca889bc71f80a23cf02324475b', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x84dc7faab47ae250573ccb03db86d66d', '\xfe542e172d44cb864e04aa22b3fa2db8e122ff2bc23f8edfaa111954cdc4a7fc', '\x01dde29dad641e937d7d7ffa220e88fdd3392ce9db8ae7108c19d789464227006d42757688', '\x01f3bd6db3201379809600e3270cea1abbf4051e3e53103aa01289d68165', '\x01ede92540aaf39dad6bfd949e14a751776942ca390b600f1da0af049397e94921f822a9bd', 1798163883546464000, NULL, '\x08df50463503ff29', '\x015a1cf70e2b1c03a07a16d90a826594a47b8e7cf5900cfc539676c36389ecd132a56b72d7aa7742e582bb5276e01220d70d33931c67a256439a009394', '\x62acd7ca889bc71f80a23cf02324475b', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xc7c97746c11de0141f33a3fe8ae20cf2', '\x7374b5fce415c860b957782d0e2d81acd258117cc120e7e470b2bd0fa2c2102a', '\x017664eab26139b418cef229951540564fdeacd9921743f1725a64c0fde6c4482d2361bc51', '\x0194df2ed7e09be8303a128336ad871e857d062d7592dbc0f997be9b1e44', '\x0139309413c3e1a8f33450c66cef80ac3dd97b370cd8452cdbd0ff6da980c257f55a832133', 1798163883567019000, NULL, '\x08df50463503ff29', '\x01c9efdd02111329695666620045391f6cd15e46e34fb002eb22db6863f966dd5b29b553541ba81308615942f316bca326bdfd0d797308556d7a28ad98', '\x62acd7ca889bc71f80a23cf02324475b', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xdac7ed21b3384a376e17417370483295', '\x060f8687877994c6fcabbcab6e3af0faf10c72efb35337000276d0b9862e7479', '\x01baa4e2abe8e9cda0e0d40e9fc4fcb637be8543d3bf0f0bb8c528abb2f129434474306382', '\x01e3a82301e7c28371fda22aa08e76f290edaee1cf492b13eaee158bd8d8', '\x0174a8bdcfa86824472f6b370b0442fa928bdc137eaf0b7c9aa16af885d3c916721663a3a4', 1798163883030285000, 1798163883359521000, '\x6806e4125bf632d6', '\x01aa3ea22c628229b2f161228e22362a0c4c4aac8e1f9ea30a45f29595c2f07706ef2b65373e672845d1210be0508b9284fbe8e78d9df0728d6c040c1e', '\x376596dfd9419a3ae2bca03258b8a662', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x65650020348e9077eca14f5c62117816', '\x6c0dd5642a11e0cbe011f1232a14c6b56eff7ba9b519368381b46027a5fbfc27', '\x01e7ce2bae550a0a24a9ec70c5223359b9e81fa4e59842257c12460b83514d39c2d290dabb', '\x01546117ca5125e465efae533148afe85841496230284ebe4195808771fa', '\x0166838f7d83d862fa19d9f14cdac22ffb24461268dfed77394de3fd2adfcfb2dd759fdb2a', 1798163883067927000, 1798163883382569000, '\x6806e4125bf632d6', '\x01fffe894c06a1f289fb54054ecf6815182616193c6d3d15f54298981980af9f723d5930f389fa3b79677e5980211abc6a8be5c0a0b7d3b41c864a5683', '\x376596dfd9419a3ae2bca03258b8a662', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xa3f3bbf237592bba24f3e1e074e24b4b', '\x707790255227c18543e12087a40d5edc4e3407382697b4183d527a163e51619d', '\x01200fcca7e992493efbd943859545b4b2cfcf3545aceb8fbe4ca6c7888162e95be2efa041', '\x018efa6f3373259c783adf242a4b1fe1e3408a846ae7375404e4cf87133b', '\x018b1296f8c9fe250909740cdb920a24ecbf935b249a10631398cf2dad6bff04f7025e8ad3', 1798163883091653000, 1798163883390375545, '\x6806e4125bf632d6', '\x01555afda3b251ce3d66bf327fde9dd5900f03a522b8a776ae6a89d953d6cc09682a3a050b74363e17aa1104fb71e3a75fca8befa036f8bd9c94db8fd4', '\x376596dfd9419a3ae2bca03258b8a662', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x1bda18f0366b1cb1bf3851edd29ba6e5', '\x753de5f89e6d2e5d0bab258d6308e6fd0a44c0bb6c7404858769c6a99cc658cd', '\x01934bf6e0e27da4c3d9952ec1185e85c66a017eb5e86ad39e7df119936ffd90199e937827', '\x01067a974ea32bb774ea70bfcb4a9d3f1ee582834e2ff3d213037714fae1', '\x014c08780c548b70ade909da296ccf57f6ee4e78ab85fd3d2d3eff832aee256770b4d16ae6', 1798163883113855000, 1798163883399275753, '\x6806e4125bf632d6', '\x01e95bece26b55eeb922d27660ae14806292b0e07bde4c25d1ce689a12551c8d04d2a05fe0c8cde7b0f17c2d8d732210610d1239880c4e460e2c9181d1', '\x376596dfd9419a3ae2bca03258b8a662', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xa3355fc40925622cf472e8fbca930f70', '\x160a085695eb3a7f6e677ea6a0899b7928972300a9a02cc8de7ce2b6a3f8f705', '\x017ad0c7941dad7f5b9447235d1b40a3b4bfae9eff1c18e33de76c0a4f6d6cf6ad18e63644', '\x01da02957c827102cf236767b5a7ada21ffdf0f8f0bb1cf3da89e54511b7', '\x014fd0b4a07dcb384d05a2fe3ec977f3b21828e389136f3fbda3103b5fefe83780551ec857', 1798163883588194000, NULL, '\x08df50463503ff29', '\x01923564d8f5aff998e7597af90ba040ce4683ec07c6aa48cc084c40f849ce18c5aef2f325a44bc2934e4996bd891a870ac6e36699b0ca5ce912c39243', '\x62acd7ca889bc71f80a23cf02324475b', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x3dd03d9345b8c88cf8ac5140e3566adc', '\x48b768e4e53a29fdc541a4b2d4b9cd650516f5e3448c3b1f0ee0fef3d617ed2b', '\x01c1b82c71ae11fb8b27ac41294d2a4467dd856a5c77376efaec5f2bee6607a993becd9d78', '\x0120c880e1e25fc64ac8ec247f08e8cc475cee15b83a84c82adc759244fe', '\x0128bec2e1112e14ab0b03aaa63e164171cc5bcdf96af10a019d0fd9f36f2d1f0748434d1f', 1798163883609760000, NULL, '\x08df50463503ff29', '\x01b29f5366c2bb21b89fb3f57534de6e584441a73623c6db43071690ed7b06002bbe0887c6cd664dcf8d1f6a64d2ac504962ec02dac38b4bcbbf106c0d', '\x62acd7ca889bc71f80a23cf02324475b', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x7038efa224db23e39fd5f6ed64110fc8', '\x66a75c0e94db8f5154d36b37c4ed6a6c822bae11d500df91003c0e8568106d15', '\x0172761021cc37b1b516723e79e4e186923d2b089a780d811d5d4397b5456876d4fde0c011', '\x01ef391c91cd0601f15bdbf3545d24cb87d5bcdc5ad0084d6895d86970b2', '\x01e553a91b9afdbe08e8905f2145da0ce200719e2733c8a44c73d1762f59933451500a65dc', 1798163883631863000, NULL, '\x08df50463503ff29', '\x016ba9da356ab49368eda09e18f882ba12ebc61975e637cfa2b5d3e66819b2f6a47a2d6666c4f11b6c58d02aa46f0ebd416861688782a81940d0e9627b', '\x62acd7ca889bc71f80a23cf02324475b', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xcf9e0972c66eb0a3e5737b6cb9a0839d', '\x24065dd942b2d4bc943d2ff8b63b32ccb092698eae160cee13c7837eb0292b82', '\x0164569648e80f5110c45e07df395a99c879cf24e86447189428d2e7ae492bec8faf459828', '\x01796b592956dbbc0960430fee13d921a456a72867fb60c1722d5faa1cad', '\x013b1a914f0414a5a7f6494339fb407869f7a1fa676c6ebb81082632e30d0885b460f28670', 1798163883653409000, NULL, '\x08df50463503ff29', '\x017f4f8956d4a5df77ca648e54dc2e0be632a27f3b537b22415ddf197a788f1c5354dde6276baffb49b54603d85b0be1ecca02a9b979cceed1c40f9b2f', '\x62acd7ca889bc71f80a23cf02324475b', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\xcbc726e5622e8b58d4c6bfbea933ae5f', '\xd8d474c006855e718cfbe2ebd17786204d1bd3bf27a7a927cfe79c3b67726851', '\x01f0c3d18a42e3b26619fc1854ffbf7f505efd3ec148239a36c9ba284de2edfff23c913cbf', '\x013c82c5aee53e2310d91e19ebf1723a3d579bb0305e9223629a34b5301f', '\x01323d91f122e452bcbbfbe0542a7d4517d20ba6d5ed0aec2c2ddfacfce9b98bb5daac64db', 1798163883777428000, NULL, '\x08df50463503ff29', '\x0121f45cd45b7ff52c774ce82a0ab412cfcf9445ad18ba10998e48e51e03eeaa1be7e2c18f25f2e66e0d93c488b918ae20755ec7d3a06cde9762c07dd1', '\x62acd7ca889bc71f80a23cf02324475b', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x35c1af0475dc9b78293d505094d40b10', '\xe882e336fc6c8a64c04a1a82f0795d8bc1c4e4dc4df17e936922820e1afbe548', '\x01763489bc8bf5269477806b020814579e2d6df579d960fd2f9599eef74fa85559e7348459', '\x017022c45b59a7ebbb4688b41a03d97df7c3d6dc7d8835ddcf842ca358ad', '\x01d62e80032ceef9116dd25430d155aa41aa965a0c3744c64d6ad966e5afb739a073bbf60b', 1798163883160434000, 1798163883413355299, '\x6806e4125bf632d6', '\x01bb6882026c679d9186dd97eef6d0d22a50b79ec1bce04f104df91245e6272503a51c2bbd4e782e5ce5e86ced569172b4e073c732f809ea81a4156be2', '\x376596dfd9419a3ae2bca03258b8a662', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x0535fcdc57ab5b00987bef8b47b4c58f', '\xe6df5abff7647cc46e59c4b8456799b5757838c2aaf7799389f839fab7a33b18', '\x0117469bdef4b867e4143b1a9ebec2f6869db6f88697f1396e9279315d20ab3192a60189cd', '\x01c10a47abcdce713ff8c19da01fb20166c3187ba0b6d63d5b009d320e7e', '\x01a568dc0d3084b0b660f36ef9dd8a39b60898c15dd171041ec682f2998bb4ae3784ab844c', 1798163883208793000, NULL, '\x6806e4125bf632d6', '\x01ef68f77020a1cd766914c2368191b1e8588c1c49213f922cd45bf6f4086421658d557721116422f7eede8d94aa08d43a118234144eeefa5b0523e69e', '\x376596dfd9419a3ae2bca03258b8a662', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x15bc8bcd173d9465d2e3384f33d5d542', '\x6e64737f9e51ff306a1c6f1e5feb062796977bfb1a47abeaec42c10952e6cf15', '\x01d6e38ecd87ccd7d56d786a51912fc379efe46821b551989fe996c01f88c39063ce2da0a0', '\x0186b6b4b19a18f3206c6475a8491411f7f23f27ab292ac3309ff88af55d', '\x018d86f43018729538338b0fb1ea497eddf4ab6c4211aa158b9666bca626695e1bc3cfc091', 1798163883245845000, NULL, '\x6806e4125bf632d6', '\x01f1a0f968ec576c9886e3a80d6678a7142d5e8820d89cd00bdc6b49f891db80aa4019c0592e2712b80a6dd715ffb140c2b146c1c2a51c1fce39c7512a', '\x376596dfd9419a3ae2bca03258b8a662', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x1238601a07adf59ae3fa2af43782fbcc', '\x7274bdfae00eafcb7d59db631860b3f7f62b58280d69140aefd2601dc973e684', '\x015c779471f96953e9ed377c0a20eb02172ee48060956289f0bbf45b2782fe4e58cdf2792f', '\x01816e8e355741d8c99a4e2569e13d9e7fc33903f850030fc377f5c51c0e', '\x01654dfaff6f655c82a2cef6db23011d7703543481fbb4b5073c392c910adcc3f7af5dc3a3', 1798163883277385000, NULL, '\x6806e4125bf632d6', '\x012ea79e5e99ee9c8b887df7241e488e7c76657ab4e686af665874f2bb645d7efd91c951fbe8abdf1047cd62e4eb6c6b1388747340fd8564d9bac67d0c', '\x376596dfd9419a3ae2bca03258b8a662', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xe18848ff81d2572ed59a8230687eee5b', '\x18946b5a927d7864868ff97f032d42d9f8af4d1e0966a81d44dadc2e64828ef4', '\x010bed18a519bcc61a5a451e7794cc5841444324fc76f1dd4fea99927f7a21d8feae7f6a60', '\x014e5d76982222952de944d81766f25e6c11da8ad95b04e9cca01d353244', '\x0138fffd0571fe72860490637086bf7f0de559995d747d54d897283ee390951907c5bf6420', 1798163883315139000, NULL, '\x6806e4125bf632d6', '\x01b7c9a8eecd59afefab8c2e3e5a47a4cdd6c9a6f949d70a177be054582fe5cfcf046aec4dc2504ae220f56457e7797a388f41c875bac16dc596e039bc', '\x376596dfd9419a3ae2bca03258b8a662', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xdc0da6c406ff3d976faf7fe587ef7bc8', '\x1aaae9786eee5049e8c36eee75c9e5f7a957bb76e6bd278b1d205b30145725d9', '\x013871e33502d31934bcb6b8395b5f05351fd561c5e2505d3bfdabef6d07e3786665f051dc', '\x01af887d8c511409d49186297bd66fedd7682d6d19c5a3a5c3313c5338b7', '\x0172e9372d44851be56a37995b6584bd59c2cd4fd0507d7810bfcb7a93f49296a6e0be4090', 1798163883336949000, NULL, '\x6806e4125bf632d6', '\x012b816cfc012aef0ac9ddc7a119f3110a091a73e442292620b97527f51119964e9e3c32ea18dca393cbf714fe4fc7fbeb0da951e8e59e0a54126d1897', '\x376596dfd9419a3ae2bca03258b8a662', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x5c74cd03672c14272996319688bd7ba9', '\x060f8687877994c6fcabbcab6e3af0faf10c72efb35337000276d0b9862e7479', '\x0178d2b57e2244a7a32a55ea6836400b41222ad6d775cd4fb4201ad1e581221423b94765a8', '\x0131c5f4a26ba7c810fbe43ab83b1cf09cd82eb3f0c76b150b57713a2d24', '\x0145e3b661dcdd5b16cfb3a0d0b55109696025f9bc22d30b28114885706c66e54566ee760d', 1798163883359521000, NULL, '\x6806e4125bf632d6', '\x01dd8c50392a019a165bba6fb188f1171d49eead76411de43f82d1d60c114d4a72213d78434062ff3038917694b34c813c0d717aebfa937e62cc7e4d4f', '\x376596dfd9419a3ae2bca03258b8a662', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\x7fdebb86eed46d2a057e4926eab1d8f6', '\x6c0dd5642a11e0cbe011f1232a14c6b56eff7ba9b519368381b46027a5fbfc27', '\x0171b584a0c5865075d0befb2823664ec1468b797e7ce7c32ead02226fc584ef5a2d65e6a5', '\x01641238195b66fce15bcf03e440c0c1a8adb6dbaa2fd0d3ca4800ccacaa', '\x0132403e5835df92688fc13262293dfbb2b0e55b7f82e736e30cc3f69737db3dde8b2be513', 1798163883382569000, NULL, '\x6806e4125bf632d6', '\x015c2fbb7a0281eb5d17d2aa50a4808c98f5534a874b30b05fcecc7b29fa840b3e2f2f76cd47502f1efd8c26d127154ec547644eb3ac56e3846be13def', '\x376596dfd9419a3ae2bca03258b8a662', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xfc6ab1649da79509e9c3c3c7f07863d3', '\xa885c379094fc0280dd4fc210843f214f0deba7d5044359677539727935efb3b', '\x013b0d8a63b0bc265bbcef29053d1b727b77c438555b3bb680a5016d9b3400b059d06d7b08', '\x012294d5bd907782280298f32c960718495aa9a28e0bd7a50c8bda4f55eb', '\x01f3f1ec701a14eacfe74d33b645bdc91b20ef61ea61ec55d9442eac8ed01693e01bc9fc46', 1798163889488827000, NULL, '\x6806e4125bf632d6', '\x015d9fea4c374be985e8b2f7516c1cbd022a05138436dbaddc959005dcf9c63469062d155ff4c7fdbe5d2bad03ec12c6012c589249ef64a3e2004b381b', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x871af67ee00f534a342dc085ae4a42d1', '\xed7842cb373309cfb905385496dbcdb4', '\x291cb79ba63855753e8541a32c16dd0f9f9dbf496d8ee2022578cef27d64a0e8', '\x01c46b9a35684b270fb5bdd92a0af4de6cc0aef4312c267846dd4e55234d993a9a94260b42', '\x01f143c28976fd708b447024dc4f7318fdb09f566ae7ca3996b2fd4489ba', '\x017f3d8bc1c586f12669f5d5222d423f4feca2530ccf0f532c1ff58832c48c5d86259b7e4f', 1798163889511632000, NULL, '\x6806e4125bf632d6', '\x01188fcc94a852d4bc70d637e1ad60d909e06ae28c4a248fa907f80522baee4411c8df522d2cc441f05d49ca085332e5523f27af2aff29054b5e51be70', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x6d3f074d1b733bda7b78d66e35a7305d', '\x56c1631e4b886624e1c3b1cf94473a46072a8249af21727f3746bafebccbdaaa', '\x01717be3e8b122d1c9007261260dc8c4c916e1bd36476c8a1a4a2f52046a645243a8b1df02', '\x010378f299a74ec389e123612b9ebdb62982608180ad92a8c4a5ed8e3cb4', '\x01b96a9d27e1e3f95dd6947fc9cf621fc59fa416086d663b45266a9616e50b7ea32c6a3148', 1798163889533948000, NULL, '\x08df50463503ff29', '\x011ea540ced15c485282d7c11c2ae760f43b860d253fe266fe586f41749561a22c106ab3610db5b477b58da3ea2bb8f2a454c2d3eeefa642a75032d985', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x316d7e7ccc9ce4f8bfdf7bcf6a173091', '\x2554b683e22d47f83b6a3b7b2bf1c79a', '\xca8eaad51a8f05b3209ef6f88c14df7cbdd20cfb41cb21b5961ce9d31d4bab9d', '\x0158f7c9ef69645748bee68c3b983ee2543a84742a30dd5ec51a82ee7ad45405286d5a9657', '\x014d73a0daac1102f001e09c1b33d1d9397f1d88fd30f80ee770ba55f2cb', '\x01beb791cb133696b205ff3d56a99fc721c4ac242c02205504e61702418092143a526992fe', 1798163889557195000, NULL, '\x08df50463503ff29', '\x018cfe8c4a85693820d27026a0b0eb7405b2772bc2041f32e917e58556e9425e463d7ca4ea35629f8f244e23fb41542366556c47f460a13c2e3e64ef80', NULL, NULL, NULL, 56);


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


