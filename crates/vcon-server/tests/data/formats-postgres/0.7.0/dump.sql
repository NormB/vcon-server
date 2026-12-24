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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-24T14:16:10.44611Z', 'cli', 'tenant_create', '\xf5720ca1a003bfa40e76f5bd27baf571bb3a0ea081ac3830ee5e2ba533033726', '\x01053fb8844e95436822e658c3e9919edf1339baa3337bce08d2974d7fcc7297e607fc0d43fea0edd0689065f985c786376f8086b5a711fa8cd5c6a4b4', NULL, 201, 1, false, '\xc6c811f15a44b708', 0, '\x34e42d757618d78e3682c6f4373ef88f8239b28bf689243862fb700d994120eb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-24T14:16:11.487403Z', 'cli', 'key_create', '\x6c745b982773cc9bd9948807686713832af1a3400d51d31a57090d6647ae69d7', '\x01756744e7d34e2d0b3eb7497eaa60504976b0d4283c88cabaab20451eb51d60fae2b23da581d42476e7fb1f38', NULL, 201, 1, false, '\xc6c811f15a44b708', 1, '\xd67f51d2d2db9cb7e922d75d1bbc37dc08a1ebcf99a6700c09c842e2b27731ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-24T14:16:12.482774Z', 'cli', 'key_create', '\x100525513195b47833bd50e37d54f8ca239f7d5598096cadb075853d7852f386', '\x012d4a971a8c2a65fea401f9f95727b2f57ce95c53a2a0336082ee7410416f4657b009f6016546e23a7fbc160f', NULL, 201, 1, false, '\xc6c811f15a44b708', 2, '\x2f325d0fd69fc9b9d249983df02df500798f2a6ed9ae0fa1dec726022042cac8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-24T14:16:13.448186Z', 'cli', 'tenant_create', '\x070455c26dcfc0645c4cb5c7d69c004ddc6d2e5ee8772d07aee64925069b9748', '\x01b57d0dc0838a7fd7bb8614debd3d8ce53d8884838308311e29d1b586a44e2862106c5b788f59347e4dd362b7bb15c35de66a86b7ec9f74e9a5d0a170', NULL, 201, 1, false, '\xc6c811f15a44b708', 3, '\xe06d255e89de2df0ddab44ee2cb7094a5983358464a05c57c1d5e7acca9cee29', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-24T14:16:14.417163Z', 'cli', 'key_create', '\xb9c7752983f2c2e9d57ec4a12d99916fc372224b350ac50c8e840af9b91fcbee', '\x0180b805400ec997260e7bc18bb0bf9b2d7ac51ee8fc9e8002aa616c81c7127de5482259d2d3a3561b7107a50f', NULL, 201, 1, false, '\xc6c811f15a44b708', 4, '\x76bac25fd13892f45c2b60373750ad6d9d5b96ea56d40b4c08e027a10cb9ab95', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-24T14:16:15.468991Z', 'cli', 'key_create', '\xc032d294b9350a2a005342d3f765b712db062bc98828a719cb616d35ad1aa50c', '\x01e50cfb10b79bdbcd91d71fdd74b160ab778f6e92f4042262c9bf8a97d3c4246fbf8083c9932bca09782b2282', NULL, 201, 1, false, '\xc6c811f15a44b708', 5, '\x4a5412583284f96a669451ce393f38bc7aeca61b94f84f22ac1d59ba216a9ac7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-24T14:16:16.450495Z', 'cli', 'key_create', '\xee94baf32e43bdc259e4c2ce2402f83f667c0acc66267c4f518399d9cd356321', '\x01a974f65db8f826fe5be8d65e916804c97dcd772b4b47e3e760351ba15ecc063ea335e77951dc407cc3205035', NULL, 201, 1, false, '\xc6c811f15a44b708', 6, '\xca10fc121f2878b605cd3bc6b178e06b887c1075786a379d29773b6f712a9841', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-24T14:16:18.542662Z', 'cli', 'user_add', '\xdcf5ed5bd732e62f0017d23576c74e6ae9dbd5e50add7013a36725a2873b38f4', '\x015c618449a7aa2be50e717f4db7f823637297f0bede12f256b066264cbe87b7cfc3ad9f001c043a687dabd2781cf6c496869a1e0f98993367b2df6665', NULL, 201, 1, false, '\xc6c811f15a44b708', 7, '\xb4483990cd7db7c0e2337fae51b0f0af2f0bc7fddd6349c916ead92d3e4eb508', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-24T14:16:19.486015Z', 'cli', 'user_add', '\x7f1466eb5378d8393df3552f2f1bcdbb020e9661976aeb02d8c91a64f132e608', '\x0102e5dd56f39f99ef0af44431fe55be8ad712ca75a75799a0d76d388f13387edfdec3ed7db864435fd1eafda20e4772db54a21acdd45d44b7c0083bf8', NULL, 201, 1, false, '\xc6c811f15a44b708', 8, '\x825dd85623fafaee812757b99fa338255651262c9b951c1952a5366ad9d40d45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-24T14:16:20.47736Z', 'cli', 'membership_grant', '\xb4707231019324ae3b9b04fcc7b780865456d30053d0d3c77ed5ace87bab6f75', '\x01d121421818a1389812f665607b9b9ce1b5c594246230e7fc92cd791c0667aa9a479f41f5de37279f2525b642ee30185d4b97f915f03ada1d765ca896d2b2cb265b714f2798103e808c2277c0ed4d626a867d131d1d5cd07536253f72548e1e69e17fc7bc', NULL, 200, 1, false, '\xc6c811f15a44b708', 9, '\xf0416d504f91a3e54147445319be55b96c6d3e4e64b1f058e22ed39733134798', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-24T14:16:21.482313Z', 'cli', 'membership_grant', '\xf900d4ab35c5930577ed49317c2d0a18774ed492af566c4f7be7e5e25252b328', '\x01e19853dd6540198ad24469f9c0b6dda1b5bfa03d83c1dd55e4e1f361b827a3cf45c33d7c4ceb3dbffb1677c182762a96cc82e221923b35c2b13f33e4414a388f4d0a3868ed11eb64763077c6e226f126b28e63211da0ee505f61ac0033854eb6738fab2596', NULL, 200, 1, false, '\xc6c811f15a44b708', 10, '\xb99a36529cd61d5fb4d13a283ec57f16d4daae1d798c3fc2a9bc3303c633a8a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-24T14:16:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xc6c811f15a44b708', 11, '\x4db668d4249bf03380479705e4b063d8733b49702dbd62169075eab925cc876b', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xc6c811f15a44b708', 1, '\x017efa5141fd27a2494e90215a0aab4dac927bfb333aa4e0c74b3359145f02c30bfc5f3671cfa8faf54eacc38931d8dcc61243b799ef850c2dbe826f9d');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xf882dcbdaf9ec6fe', '\x623d3c05ff8b91573c41740b376bb918', '\x704853159d9cad8dac9bdb76efb05e4fb62744ee8e232159b8ea2f4aa20df050', '\x015496eb16d4dfb222df22e30e4a6ce67ea6a3f4a923e41b720d42120f3fb5c9fd', '\x01c943d7dcfefd109d8628e883212f6f7a56a3009c05a3c73311c42c7c4a23de8c25ed0f077d8b4d5494b66a', 1798121772482774000, NULL, 1805897772000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xcac755c83a0b9c43', '\x3e9925d354e4097572ddda1b22bc9a71', '\x51afb4d1b334020f8f8dcc8a6bb25e0edc8bd14d414dc2590131864568cffc69', '\x014f46d2f7ec0453f9b3ee92e888da5a5d54a6db6a70be8d4db8109c3f5841ba4a', '\x0194ca321633791d95de0b39556aba0776e88886787029fb26974d40a43790dd1dfe97edec5fb84e43efc679', 1798121775468991000, NULL, 1805897775000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x957b2e78dca81161', NULL, '\x4576339a69f62e8fc5cea2b01985a52a10d1390d008a6f2caa4d542bed35b90d', '\x011de4beb500c1ca4cecc199f47c46c4c040de13a53128f6f4bcb520c59a89d9de3a', '\x0134db751532207ee3ac09aff4ef19ee1ce2e031bcbd0de4f21b04a1aa8ac2af', 1798121776450495000, NULL, 1805897776000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xd94672497633638b', '\x623d3c05ff8b91573c41740b376bb918', '\xaf13075036ea399bbe32cf14d429303bf6c7430eb5d03a02076cfb1809f2ac27', '\x01a9e9e32fdae44d417599ea7885c84591cc7c4c18e764f4a2cfde907f92918794e36dbb61dab219a92e6cdf1f1b073e4cd3a69662db88ef2ee9', '\x01e919b211c637ee360540c672fe0a86808597db67ddf2972c8533ea390d7151dce87d396fc1fba6c75bf7bf34ca', 1798121771487403000, NULL, 1805897771000000000, 1798121760000000000);
INSERT INTO vcon.api_key VALUES ('\xa5fa064fb14ba7aa', '\x3e9925d354e4097572ddda1b22bc9a71', '\x052c7e2f4bc2d9b66c3a842ac21db2991b7dc036085051d3edf6c0e4ee5e64ba', '\x010808556de41b9ace1afc7e2a942cde4c81eb1b0e0f16fa54897735d5dce013c6194c95577712754a5ebad8158fea7fea0ac1f9698f82928450', '\x01226bbd3b18e6d29e684a5cb412461c713bd0001b1696c39ad393f46bd0599168cf3ab1a4e5230a06f38cb99e0e', 1798121774417163000, NULL, 1805897774000000000, 1798121760000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 2, '2026-12-24T14:16:11.49539Z', 'cli', 'key_create', '\x3872fe821891757c19e457bd01258276b60ca391b92bdd7809d309b5c1ad3742', '\x01b60973df3ce11eaeb8b9c21f7d4f6a21704ccd3222a2817f2d4962b06bfab99e47fdcffe816932c3b7844444', NULL, 201, 1, false, '\x2f1c70dbb95f7d3f', 0, '\x17cbfef55a99e1b338b47c607bed814aed24970f582aa527fbf07420cdd23c52', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 4, '2026-12-24T14:16:12.49042Z', 'cli', 'key_create', '\x8f234ef2b33f3997f5f7d087e0618a486b0f0321e072fe68c0dd3f4a191a91bb', '\x015d888f57b6e861d0485018123adcd75c3f76e5cdc16c4b588e72ed1b75ce539ddb5ff71d7582ecf505af9cdc', NULL, 201, 1, false, '\x2f1c70dbb95f7d3f', 1, '\x6dd045018a6fce7d86a48f94b144f11fa232b9cef0a530c25b9dbef9b22bebce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 6, '2026-12-24T14:16:14.424492Z', 'cli', 'key_create', '\x433acdb69fd0cbbf35c45766d354ddbe398275da028fbba8fcde8ad6ed6dbb0c', '\x01c2d2d5b3d7235992e2b0d5218e1a743d1b91fc8dc5c15c56192c61c233ee333c076d09a984880fd5713f0f7f', NULL, 201, 1, false, '\x1350eef1246774b1', 0, '\x52835283d211f47db26cdf0f9a2a1674385134f286e055aa4e176d77c8732263', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 8, '2026-12-24T14:16:15.475035Z', 'cli', 'key_create', '\x80711340b4781994084b4812ee2c23c75efb01dd2421259460d480a4bc3094f6', '\x01f04db64dda37aac1e23cc0cbfb6bb20c17a9490f3b6af7aee1db3357dba74cc8869e3db6eceaaa8531b83d9d', NULL, 201, 1, false, '\x1350eef1246774b1', 1, '\x2799ae3ceccfda34003ab0d4a3658da8fc0e289f50381bfc28c425c6002e31ac', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 10, '2026-12-24T14:16:20.486053Z', 'cli', 'membership_grant', '\xe577591088c81ac950093e641891b7ed67b3296b351ca99b0301b991eb6d59f5', '\x01b68bfe836fe673fbf9fbbae6b2b1732f6434ff5129a578092ec4aac9d58df9f80467e6ccc282fc1e9e47988170e03b13adffa58499eb326a4e06e6e49d06de29e928bfae6776de203e574c753ace0ab84466b341ea0a4446e82d9f538ecabd6a4bcdf3c1', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 2, '\xa0027c01916bef29a1277dff70734b6c0e39f6b5b5279927dcefcd419081dc22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 12, '2026-12-24T14:16:21.490261Z', 'cli', 'membership_grant', '\xa1e2ad3e7572760da94b071818d334666c0a7e93020d03bcca0659bb7bc4a3c6', '\x016703ea7d42a82d3c7f9b5d3305d43ad9aa862ab105dfac63df24e333e65870f5835d01e09a7a068589c32cbaf3a6df57301c9efb7988c4b7e491fb240eebc8b6deeda3b58dee3c72cab41f6a39ad200e0f1bc96cf7bb35ac059c080461a864f217dd12a25b', NULL, 200, 1, false, '\x1350eef1246774b1', 2, '\xd15f6414ba881e9f8d866e4131b2a6baae468df7de14dcee083238414d81777f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 14, '2026-12-24T14:16:22.969875Z', 'd94672497633638b', 'create', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x0168c0cadcd4a8ce51ea0c4f5cfc6783529f7e1892adb4e4fa98719b19513c4b6c4d3b83cdedec9280d5458429eb380363b465b4fcbbc7d27305f90379a95cc39f', '419d87375fdc5e8d831b4fde6dfaea28', 201, 1, false, '\x2f1c70dbb95f7d3f', 3, '\xb98c142053b980a545c86ee9bdb0ce7bf85541eeca56a38ad9fc90f7f40f3d76', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 16, '2026-12-24T14:16:22.995401Z', 'd94672497633638b', 'create', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x01b7665bda1d5f0f1069351e88fcfebe52d90676964072b749996e80580bcd5c25cf9f7828033341010843fd6ee3b5e42311c157dbceca2cb8a20b9a9ffa527c9d', '5d89c79c656073cb92daae4ce83cea60', 201, 1, false, '\x2f1c70dbb95f7d3f', 4, '\x3ce58e16adc4806b247fd3f17b7d30fd52fed7d21e7a5211d2e7d084301c31de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 18, '2026-12-24T14:16:23.029794Z', 'd94672497633638b', 'create', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x015b3602ef36e0d4521801592faa0a95610782c27ff3631be5b0d24b886f9e8de6911865ea703060a9624ef15f41ce396b6838f534a9abbf8554a3fac76d9a24c8', 'bcdbfffa7e8feb70123d8cb5f7c9ffc6', 201, 1, false, '\x2f1c70dbb95f7d3f', 5, '\xa90afe8ab0ecdedd7df00b440d9062ba5a2ea0a38ecb1b1d5e468884e14bcfad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 20, '2026-12-24T14:16:23.065712Z', 'd94672497633638b', 'create', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x01a9b8524f480888aab2401513ca7fd8372d8efcc138b68c27f71356afc5d67585f481c383727dcd148a6990f50403c33cc541fcf08c28b8f16c2da3bae1a62177', '85d2263bbc1fba6e0918b79d4c549abf', 201, 1, false, '\x2f1c70dbb95f7d3f', 6, '\x4d38f4c5c67f2b0d6a1c3613bd61d331931163fc9a78ce8b929b5dc40b273c5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 22, '2026-12-24T14:16:23.096794Z', 'd94672497633638b', 'create', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x01750930c5e2b1aaa4f9efaf6df39414c92931af014aa1fca008ff00d7bcd6b4698378dbded04debe1559d48ae321c6a5f7d9e9d0a2addc6c73bf1e61305cd0761', 'd80f31c5242af108dd98dced3b6b2ac0', 201, 1, false, '\x2f1c70dbb95f7d3f', 7, '\x6e148187647d92b7d3289b98d0da551e3467702233de6b08cb6a1c873a98d2c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 24, '2026-12-24T14:16:23.116856Z', 'd94672497633638b', 'create', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x018385fb8253056fe1d23ad74ec31b58eda7b6384c94f445dce8ed90bec0c86a306654d04333b97b404526f696f1d0f8d99f28fe57ccf5a39c4d0e87511d9882f6', 'ed13e947633c0b669b3265de4a7b1286', 201, 1, false, '\x2f1c70dbb95f7d3f', 8, '\x5dd76447d0ca541affa3b94174a2e426d7a4c266136b89ed471d405f784d07dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 26, '2026-12-24T14:16:23.137208Z', 'd94672497633638b', 'create', '\x99f4bcbfe9f7ceaf53bb150544231b5d40c0a232ab237ddbb8ff2669345d35ec', '\x01dbf22e58c7c3be8e180cbec0d2b5bfc29b4da5ad281f756e775c155d3f5a26ddb96ff3ec34428c5f716933b3444c800d936c4331c3cc840acabca187fc3f301c', '7e82f87f432ea18b193c490d8769d5f9', 201, 1, false, '\x2f1c70dbb95f7d3f', 9, '\x9a56644f416e3b5497e63ff42a95754fcb215818ce9dde31105b4d393a6006bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 28, '2026-12-24T14:16:23.163988Z', 'd94672497633638b', 'create', '\x289a3dadafee37d156c01180885b6de1f3817e7f959d34d2068c847403b7976b', '\x01df42aaf2a670c8b1aac7a59fbdc3b1cfcac49502f53fc7030d0967500ec56e675717410eaeca76661f3a8b20e10ede135a7b081ee34a6a70b34cb168e9233651', '8abc399385618f8a3d3b01a3617573e8', 201, 1, false, '\x2f1c70dbb95f7d3f', 10, '\xd8d5fa3ebf40ba16ef5dc4c2b54f274812b14f168311bb37ed8969c9e8345f57', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 30, '2026-12-24T14:16:23.188084Z', 'd94672497633638b', 'create', '\x5ddac0fcea120988b4121fbddca16bc10f63d88797435db678a79d5adbbed5c6', '\x017a6703b07fea4d9ade06b28086d3aa0e266797376b8bd850f6f4bbbbac17ed720c93ddc737f5df4e1d7e10f495eafaef310145abf025ac3d594e1b734fbc88b0', 'e1e33161bbb5d0a4cf3fda0259b24edf', 201, 1, false, '\x2f1c70dbb95f7d3f', 11, '\xfcaa2e291d2a2a50cdf561db42e228ac381eb08785c059a112e8f6a5fff60eaa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 32, '2026-12-24T14:16:23.212224Z', 'd94672497633638b', 'create', '\x84f529de6ea834616ab210ab2dac23d3a88651c407507306d1fca4e64ab6743c', '\x01c6457a1a91479c78ab5ea5868683a535016fe54d95d903d617904f46883fc91704949048f31f6926116fb9c9db6a631e1c5eb3218f6b8ffe45365bb91b3881cc', '7f56ccc68ef00ef20fd855b1ee4a76e9', 201, 1, false, '\x2f1c70dbb95f7d3f', 12, '\x808c0e2e9b886a11a4c4b85a6057aa1b6bc02f196ac6c19f38afb5b4c70b508c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 34, '2026-12-24T14:16:23.236141Z', 'd94672497633638b', 'replace', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x01e7c8d343ded435956dcb4759ad91836a3f34b900f2ab7ed0709ecc5cb844c7e654c9c49be2f1d77aa7308c2d6e4e6e7be75e9e69d128e17a5b4687ef8a0fa9c2', '8c76ce9eb5b40736e94d7a12c6b261c1', 200, 1, false, '\x2f1c70dbb95f7d3f', 13, '\xd117f77996a74dc81b4f5b1e28aee7ba5823f10bc6ea907818b4b1c19c40e9c9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 36, '2026-12-24T14:16:23.256956Z', 'd94672497633638b', 'replace', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x01a4031f4fb8e409f72a31f5c3516d249afad6a09571594a0fc33d3ab499240d983d52f205338eb2cf1168893913a46148beb51bbac339236c943a49d4b9cdf40f', '86f6bbeb738f95b03da382119aca4a95', 200, 1, false, '\x2f1c70dbb95f7d3f', 14, '\x92e8a21102532b339658baa062f874c3ff7b4f50a938d93fe5904ec47ed4c019', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 38, '2026-12-24T14:16:23.266161Z', 'd94672497633638b', 'delete', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x01a2b6e828d0869940031dd507d08d59cb91129da5a465ef216d0799a80cab13d58b31afd0b6413e062f28ce6ce06f3c348e41ece7fd4374800b39457b3dc57678', NULL, 204, 1, false, '\x2f1c70dbb95f7d3f', 15, '\x866a42ed80f20a89f71d4d9fbd38764fa94334f4b14911b57dae869627b03b5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 40, '2026-12-24T14:16:23.275475Z', 'd94672497633638b', 'delete', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x01fc6035afe93c8333e501be58978f4de7ab6dfef9dc0991e08361b2cabcd4d183d0ba05c07c0841842e0d89444c82431afa1d7ef6380d1147b6ce2bce4edb3b4b', NULL, 204, 1, false, '\x2f1c70dbb95f7d3f', 16, '\xe0abcb28b1ac877fb0712b32de96feb8da4729702c8a1fe9772d37a53479f4db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 42, '2026-12-24T14:16:23.284379Z', 'd94672497633638b', 'hold', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x01fc72d8ed8bcf098bbb09b4d1a0ab286109c7894724788d69901b1e3bed3df9d1a2b6222bc7bf594c89222568e83f897d778a9f35fece8c3476a71649b93b3572', NULL, 204, 1, false, '\x2f1c70dbb95f7d3f', 17, '\xfcb822245824104e3a804de541629c5eb02d119e53f3baa7b08549ec885b7e6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 44, '2026-12-24T14:16:23.291308Z', 'd94672497633638b', 'delete', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x015e53131470d6db15fce1f901fb5ea137cbeac4c7e1981eedc686cb70078abad30262fa9f9ddb6445fa9ebe2d9dd5ab035b5f0485f1ec14856ae40aaf8eb0d698', NULL, 204, 1, false, '\x2f1c70dbb95f7d3f', 18, '\x98d2b707dfa71571085867a68b4d37a06415497f6467e87b5abfeec6ead352b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 46, '2026-12-24T14:16:23.299039Z', 'd94672497633638b', 'hold', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x01c002102c0e3379daf7e9c1d258843a8d1e5d6123b01be308b4b6cfa58aa3a7fed33822fcdb365d72013b0ced620d145fd07d18455e0727b3940d42badfcde2f0', NULL, 204, 1, false, '\x2f1c70dbb95f7d3f', 19, '\x832b437d3f5fbdc3168598705baecb9e3bade2a69e1544ca93be26da766d523f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 48, '2026-12-24T14:16:23.324562Z', 'a5fa064fb14ba7aa', 'create', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x018b7ab2ebf0f0bc36be21c43d0e58ee2474bae7a06ab1edd7a23d3cd93d44b9226825cc3aa10ef06a261851c3961d5f3a8aae6797cd2ffb3b41cd3b955b0e164a', 'e484521ab1531c358c8adda413e2ad34', 201, 1, false, '\x1350eef1246774b1', 3, '\xce8004137482dfbe82eb4824585aabb28c39fd80229d1a006538ac61368e28b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 50, '2026-12-24T14:16:23.344023Z', 'a5fa064fb14ba7aa', 'create', '\xad7fe19f8b9b2da87e15abb044f511956cd2185bca0233748b9a788ec248579e', '\x01c4bd892ab73876dc1505ce94636a466719f8729780246663d2cc31086849be9cb50587bffef34d328444352630673a7ef80886b743756334ea23aeb7b8dfe258', '6f61e40eb8fcf053afe79b57c2857522', 201, 1, false, '\x1350eef1246774b1', 4, '\x3bc7ee4ab61260c3a1c2f2d5ed0c574823373d1423bb112b88b98b291935e0fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 52, '2026-12-24T14:16:23.37029Z', 'a5fa064fb14ba7aa', 'create', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x0131bc9086900fc4ba080071d7e92683c0296889f8ea28e2f6761877d5bac891662a248dce238e8a6ef9a0d26d42662ec42c5b6742145b2896b9246ee2d4b28494', 'dd3489e427542aff92a3635af298b93d', 201, 1, false, '\x1350eef1246774b1', 5, '\x687a91dd76d3d8ba97e663e217f25ae399704a390c5a2bc34e9413e791e36895', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 54, '2026-12-24T14:16:23.390999Z', 'a5fa064fb14ba7aa', 'create', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x01d645ad816564eed2115ff5878a4db1663d8a9ddf8cbd7f64bea085143278fb787ea85e244dbf722df62a6368320f4af8bb8c590618b56a8ade1879602dfb674d', 'bc4d76f28f6348ffca016fb500f089fc', 201, 1, false, '\x1350eef1246774b1', 6, '\xf51f2525597b7dfd282360bc04db680e8c41fffdb8c7cf356df4e6de2cafd6e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 56, '2026-12-24T14:16:23.410599Z', 'a5fa064fb14ba7aa', 'create', '\x20cb00ee3e1cb18a184ba8b22b6a0fcbb7ac0b81ffdd21c7615a2e751b1a133b', '\x01565de6ac533121768899a99b0fe4fa30e4c442675df750a094b365e703a6986dacef18e01289c88f26fc1e1a908e01cff3e6ad9e8b7059e4b66d35e27e2d1fa1', '996dc135545309a2b37c7f8f5fc4370b', 201, 1, false, '\x1350eef1246774b1', 7, '\x304b5bb56be6ac8adaf806d7f933e12677be43b7d35984f977dc4c43f1a2cdcf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 58, '2026-12-24T14:16:23.428502Z', 'a5fa064fb14ba7aa', 'create', '\xdf87ede89c42660e8f4513a1013b082669730499b667de02ad307a99314e99fe', '\x011274e02fdebe2f9757ac2210484045961b5474751b5a35efb2ad67005f17793fbc43b79dff2ed146334a1e0f61dcb9bb908478a00b2ba0fc2d80067e474cd86f', '8413b66bfa9119b9cac1e1a23bcfd736', 201, 1, false, '\x1350eef1246774b1', 8, '\x6b7b877e806064bd2d25f4582f62667131b395321658ac465b8c0c43e54c34ea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 60, '2026-12-24T14:16:23.448585Z', 'a5fa064fb14ba7aa', 'create', '\xef4fe7e8742ef7a4f80a036788016eff9215e960436e138f56ee69e879c69827', '\x01a2758d81a1bdf918cb797b0e9a2e9e1e91c3ad9178be36c4e0de1baaeb974f89c26a5219f16971da786001d48b026909527fd11a9a6dd04d61824d83d72af14e', '2281388179228727b5840ad203ce7fa4', 201, 1, false, '\x1350eef1246774b1', 9, '\x02ea85fe2126245cb562f1fd7e491632727f2d80df77f6162e847d2d38f52907', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 62, '2026-12-24T14:16:23.471243Z', 'a5fa064fb14ba7aa', 'create', '\x505e998e44d95a743caa177131bf328b2a2a4c432c808d063ba0ad7d21d9b235', '\x01ca49aefce30c35551c8ec906426256dc28bf875281273b110cf1cdcedaec02d0db284e3929e2ff7efc63e0518a4ede7c21aad11713fffe2d2ef917c9c1370829', '809caae4a38bd1e3f82b108899dfa5f8', 201, 1, false, '\x1350eef1246774b1', 10, '\xe7ed2f2cc56bb51e4a128437d243c9c5dc962fde9dff4eb823f3036b603ad0dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 64, '2026-12-24T14:16:23.488094Z', 'a5fa064fb14ba7aa', 'create', '\xb2dc3d5f0f6e42da1f0bfc7255c4932dc9a9a7ba4c85497e6541963e9358b8f6', '\x01996f5b6315896bb1ddc34d4b1c203f8a9f269d815f8208ad482f5eb9f104f7bc36e27d307fe15c06024c98f9f82e0492d2b097962487cecba74585ea4eb2a130', '6f905a118a5720a36cf14ca811ab4fe4', 201, 1, false, '\x1350eef1246774b1', 11, '\xa64edcccf27c784e69a853939958885a724d12cc7e443d6b5139ef5dd4b7ddb7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 66, '2026-12-24T14:16:23.509146Z', 'a5fa064fb14ba7aa', 'create', '\x0d18b1a36c40880958117b61654fc7989032cfb2d3edf305dde0e216f260ac40', '\x0127a11bbc0fe20dae4c99084a26a3c20f44e0b5ea4ede941e48dba4bc6d3bd6dda9556e9be44221c69a39db8fe6ab458eb0536ee987a944548e2933b799c216fb', '44136cc1107e9499b56d9cdf79e959c9', 201, 1, false, '\x1350eef1246774b1', 12, '\x91ed1df33742e8676009b9f09bc701bc00ab463aacdc0b0631675614708aa9b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 68, '2026-12-24T14:16:23.529608Z', 'a5fa064fb14ba7aa', 'replace', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x016c95d01010e001d74cef57d563e815bb2c6f4d7fec15ba84ef801ca5c125f2ba475e141d48271e6541636370d5e0489d76907578c3eb06b4d23ced449fda9104', '56027b0feb80605483548ea24b22f87e', 200, 1, false, '\x1350eef1246774b1', 13, '\xd693d6f0fc1a2dbfbb35bdca414cbff254951108f76cf08166467d070ec16dc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 70, '2026-12-24T14:16:23.538166Z', 'a5fa064fb14ba7aa', 'delete', '\xad7fe19f8b9b2da87e15abb044f511956cd2185bca0233748b9a788ec248579e', '\x01536e4cba9e9db0ac49964e528bdfc9cb4bbaf53149b8e58f46b46ec151d176fa423a2f1bae9f76f6a72f5ba03baaaa53da308efecb1819809013a58fcee6b204', NULL, 204, 1, false, '\x1350eef1246774b1', 14, '\x367d38fcf29864df4397bdedee244be1cef65a244d08a2a2a0366729a4f1718f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 72, '2026-12-24T14:16:23.540198Z', 'a5fa064fb14ba7aa', 'purge', '\xad7fe19f8b9b2da87e15abb044f511956cd2185bca0233748b9a788ec248579e', '\x01182832de66154faec2de618753b3c1db69e80b9517e99f27bac658379874067287384f0a42a6f4b652940c0dc37e206060f363348d8409badfab51c9d2cf7352', '6f61e40eb8fcf053afe79b57c2857522', 200, 1, false, '\x1350eef1246774b1', 15, '\x1c09e169515fa5696784beebe2e428bbeaa8041224fd80f8e8b39d8f873d38f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 74, '2026-12-24T14:16:23.596788Z', 'a5fa064fb14ba7aa', 'hold', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x01e572d58403c3b39f66570420d27be56b67b801202a12f258836db622a4488bb784ef33d11b075aaa35bab33c270b78dd827584415d845fc3f51ca7e159fee4e2', NULL, 204, 1, false, '\x1350eef1246774b1', 16, '\xaece9c94b30c56adae7e431b8a72e9334b04cc44c58f8dff8d4b936e73d93734', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 76, '2026-12-24T14:16:23.605223Z', 'a5fa064fb14ba7aa', 'delete', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x012d9643427b1bd1ec40e16372654423c6471fe0fd1b5cf56997cf03945b4f1e23a01ebb1a0c2aafdc18019deb96f666c8857f49ac070d9c071aa0a0c018198079', NULL, 204, 1, false, '\x1350eef1246774b1', 17, '\x96d8e03e18b9ff89279ebf457e4d72336a85afa1d08721ebe814da365f4240b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 78, '2026-12-24T14:16:23.617515Z', 'a5fa064fb14ba7aa', 'hold', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x0155f7068bc38dde87cc576653d4b4a5ee57108a068a40487fb24dc33f17f3e5f966cfc0e410859791f3c26edb6f38b8ff9271953e3d434eb4b5350883b6c9bc43', NULL, 204, 1, false, '\x1350eef1246774b1', 18, '\x4767a8c246609cf950c7fe90d6c139bbb92c511f400713e2e614e8880fe3d770', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 80, '2026-12-24T14:16:23.636584Z', 'a5fa064fb14ba7aa', 'replace', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x01f269e58b133c90cacd11ac5c13b852367055a2ead6386ec268c402cbf2cd67fe59fea19cdf581436aebce92fe187a91e4fca5af10d2e81aae7039e4111b3974a', 'cd0f04cac6f374c78979f8da53189526', 200, 1, false, '\x1350eef1246774b1', 19, '\xd13252bd875efec9bfbaf6c6436b33c480b3eb59216eddcace53ca9141d251f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 82, '2026-12-24T14:16:24.814786Z', 'sweep', 'purge', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x01054ae64151e54393cf6eaf5c10cc25b08f790d096d40d49cc4690d04472dcc7ba11d769495839ed700a419d913d8846fa32d19c0d49cee7e399f4afc6824f30a', 'e484521ab1531c358c8adda413e2ad34', 200, 1, false, '\x1350eef1246774b1', 20, '\xb76abaebbe20407e6333780764e89e541e4600767a7b9dfd218c501b83ee8d5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 84, '2026-12-24T14:16:25.175035Z', 'd94672497633638b', 'legal_versions', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x012658cf7bae6e8dd59509c582b40303e016e2e45607f3c231b313897c0a87274c097b6bc4fc02792a5ed828519fab6533aa7951c8d99c1da62d41b8c58a246a7a', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 20, '\xdbbec215e00bc7c377d5f97aa6021147fdbf8a34ab6f9382c2f0dc045e61dee3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 86, '2026-12-24T14:16:25.183523Z', 'd94672497633638b', 'legal_read', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x0125f705d9faef10167538321fb9b719a2aa04da7c5172ae9c5b6ea50ac93720458cba2e094d9cf4616c476828de6e0d2b70e3eda36a054439987b3e96f55086ea', '419d87375fdc5e8d831b4fde6dfaea28', 200, 1, false, '\x2f1c70dbb95f7d3f', 21, '\x3e0948a70bfd4c38da54cb007e8fd6fdd458dbba59b5bee0635c1abb281ad9c1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 88, '2026-12-24T14:16:25.193148Z', 'd94672497633638b', 'legal_read', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x010c39a3c0a5db56a3beb7c9c5659527f3a9d90fb47c26d10f0a3daed9df2218461a12438ff557ee9f7b420a244d8dd32b633128e25ac1564196d234bf4342a55d', '8c76ce9eb5b40736e94d7a12c6b261c1', 200, 1, false, '\x2f1c70dbb95f7d3f', 22, '\xd8f805815d0900b3a6aec9cb4aead976247c08df52a0b3c407559d57fb223619', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 90, '2026-12-24T14:16:25.203063Z', 'd94672497633638b', 'legal_versions', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x0196d71073552d233ca4c2a1bf2da418f5ae19844fb8c1c745622d4602ef9340368468d6a1514d6e431b20464dfe53e0e50e62a3935675c82f4d56676e40f2d389', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 23, '\x3f37aba35fd21f5ef3ac2f738361ac1d8fb9303287f5d3f553b39c6a2a52cae2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 92, '2026-12-24T14:16:25.210517Z', 'd94672497633638b', 'legal_read', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x01bcc6f607ad7a6062f7c7fb0cbdd8ee5c6052d14c0ac29d0d6c43b7410e3f6b25b7e3b57f96286fb80753134edfbbc666fddb1d3ac122d5b8114e5edfb6f907bd', '5d89c79c656073cb92daae4ce83cea60', 200, 1, false, '\x2f1c70dbb95f7d3f', 24, '\x7aaf178159db38bcb8b95aaafe78787da04c785803c58d2662e2e583fdf52375', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 94, '2026-12-24T14:16:25.219909Z', 'd94672497633638b', 'legal_read', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x011714b4c9fd0b973066bc366627b61637de06ca99624248d96226dc0cdba7403d32e65315e72e0568a86d3d364f3bbe9361b66daee504d63ccc8685262b24f968', '86f6bbeb738f95b03da382119aca4a95', 200, 1, false, '\x2f1c70dbb95f7d3f', 25, '\xe80f3d866f226d767a3b1414ce6604a602a66fded279dbdfb7f430168fe397cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 96, '2026-12-24T14:16:25.230729Z', 'd94672497633638b', 'legal_versions', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x016920f94b1ea2d8c0f0f5cbe6bb264a3c7a3493a3e8e8ca6af1e55dc63fa9680496e28f4c81f21014ac4c6a3765bbeb4c6daade08c419498595e5e7de35e0f011', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 26, '\x6288fc18a156db1c05f7a8201a5fd1c85f5766057d132d674c60288f0e925914', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 98, '2026-12-24T14:16:25.237477Z', 'd94672497633638b', 'legal_read', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x01317c37fa1a1b78bee1c3b8b665db5547990cff64d685535effefce303365419be9d4c1cb4e7d1e99652c13cfb052ce84638663de80e3167908a2ff47f3682c43', 'bcdbfffa7e8feb70123d8cb5f7c9ffc6', 200, 1, false, '\x2f1c70dbb95f7d3f', 27, '\xc022663c6bbfb7ec124928729b4098f30b188c4f3c060e33481cf04818a42d86', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 100, '2026-12-24T14:16:25.246507Z', 'd94672497633638b', 'legal_versions', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x01ae90cfd744066022ed6bcb8597b50f0190df610a1d41ab2a29f59b0a95c1b814c6d6e6460cd6ffc6da95be9366a29c935791ee85293eb841660b3c4c89cd4eeb', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 28, '\xf89a686690bac44e9014d1cea376051a061c915ba5836c76b608a3e9fa6e7bfb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 102, '2026-12-24T14:16:25.253697Z', 'd94672497633638b', 'legal_read', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x01c8765f4e7f1f0be4b02f404a2ee0fbb7c9de48996092b18ae57180bc786b276094034ffdbb973d8056102aab39df05eb4316694c31965299d88108e7f0313bdd', '85d2263bbc1fba6e0918b79d4c549abf', 200, 1, false, '\x2f1c70dbb95f7d3f', 29, '\xdbbeb6f0f6ecb91cfdde61f709ee5531f84985ed0dab12956406a0c7ad83bdab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 104, '2026-12-24T14:16:25.261954Z', 'd94672497633638b', 'legal_versions', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x0106f920ab369b461ed0adfc10c41d2c4eeaef829ef71a7b5ed7bb040630cc967cf673d469573618257e1f16fd7953481788abf02f7a55d314ba799b464bda9074', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 30, '\x94b5ee1eb4bc0baa25559110d1ff8837fc19c80b27b3810c3085006cd3b0cf41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 106, '2026-12-24T14:16:25.268304Z', 'd94672497633638b', 'legal_read', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x0122aa739bc3180c59723a1fa55469ae917c2df5ff62e628836b46143e9c4cba3cc18950cf4e7c8fc03888f52ac2638c1e76ef835dd5350866c3ea5d68a813852b', 'd80f31c5242af108dd98dced3b6b2ac0', 200, 1, false, '\x2f1c70dbb95f7d3f', 31, '\x473374b54655e56c33b2cf59f6884541272b1ca9d548dd2ffcf1f436c871de85', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 108, '2026-12-24T14:16:25.27653Z', 'd94672497633638b', 'legal_versions', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x019abfe51a83120edacfe26426b82d39717236fcea2d5e9827dc9c240701520ad0074fa3d31125ab6882e50e4fad672fe15218c7b95df06c9d78b3b5d3fc1eee6a', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 32, '\x095d7153b64ccc497c9b7478ee8cf31c4ca0ca06f1ac2242e384747d82ec7f97', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 110, '2026-12-24T14:16:25.283085Z', 'd94672497633638b', 'legal_read', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x01270cfae356a46d9640b9ed269c9007222b2a5bbeaf8a4700cca8a46dc64fd613ec27fe39cfedfe950b682ae546ba8c80ac94b8b2bf30de66f45e0cf1899dd5a6', 'ed13e947633c0b669b3265de4a7b1286', 200, 1, false, '\x2f1c70dbb95f7d3f', 33, '\xd797ad71a1c310cb3c93fc2f94d81b78b7b8734ee4d940714ddb2326a423a4b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 112, '2026-12-24T14:16:25.291511Z', 'd94672497633638b', 'legal_versions', '\x99f4bcbfe9f7ceaf53bb150544231b5d40c0a232ab237ddbb8ff2669345d35ec', '\x010de4895576ab4bb282fafb1a35daeb0289e8d14846ffe500da68e6dc4090e9b4e9b8c8264c3aca3cd845fa855701f9a5719b0d0189d98d0103ffd1765f31902e', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 34, '\x492dc19cc1d5110d926f04daf3c5b30971f79c6eb5a1ad6332109678eaec9510', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 114, '2026-12-24T14:16:25.300209Z', 'd94672497633638b', 'legal_read', '\x99f4bcbfe9f7ceaf53bb150544231b5d40c0a232ab237ddbb8ff2669345d35ec', '\x01de8798900bf6081228dff5e039a56bf4c04a139c859f5f98e3ece259d1df14c98faf9e8157b0bd237bdf1bebe4006768f26a032eaec209f5173c0c2f1314bc5c', '7e82f87f432ea18b193c490d8769d5f9', 200, 1, false, '\x2f1c70dbb95f7d3f', 35, '\x87a8c8da19b2ddccf3b26748bfd3a967bc70442c57ecee9d2d5d87eda2ff73a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 116, '2026-12-24T14:16:25.308895Z', 'd94672497633638b', 'legal_versions', '\x289a3dadafee37d156c01180885b6de1f3817e7f959d34d2068c847403b7976b', '\x010177c71d275e9642ff7a3f6f2db1515d74cfd4f44347345625a333536d3bfc2277e486821b432806e77cdf1a1bc57294c6fd6403dddbc19a39746fd0f2d8cc62', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 36, '\xe8e5688f1c9c1cd55fadea55de6a00071ea9be64749041ee11483824d6c291c1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 118, '2026-12-24T14:16:25.315773Z', 'd94672497633638b', 'legal_read', '\x289a3dadafee37d156c01180885b6de1f3817e7f959d34d2068c847403b7976b', '\x0186199a42da431e57e51063618587046728a8936b3afc6ecb32a11c48aedf0b4cf5e4b8c2cf6c8e6edc49045761f27984b1d1a459ee98849386ab273a65327816', '8abc399385618f8a3d3b01a3617573e8', 200, 1, false, '\x2f1c70dbb95f7d3f', 37, '\xa447a8383f639b7884d0683fbbf37b00f0ccade4b7e62df154bc245e93d2ba4b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 120, '2026-12-24T14:16:25.324301Z', 'd94672497633638b', 'legal_versions', '\x5ddac0fcea120988b4121fbddca16bc10f63d88797435db678a79d5adbbed5c6', '\x01b1fd53989b5e8eb90f9f7724b642768290ba55ba6ab2f22fa7c42e5b4d988cde9d9866f5c96ae328a969161536de7e28fd33d1148e7e5d1e325bdf06d9d6e75f', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 38, '\xd08dadca8968125103cc6ef215bcba556febc3ad9b21d31408b91fc9847d52da', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 122, '2026-12-24T14:16:25.330923Z', 'd94672497633638b', 'legal_read', '\x5ddac0fcea120988b4121fbddca16bc10f63d88797435db678a79d5adbbed5c6', '\x01c0f01283b53f3fcd308bea21e45be5b5a60435fdf80783828f0a4e3dce2e8213b18707ccf13bffb7773fac783266e2a29808eb39d87354fc3273c8e3493832be', 'e1e33161bbb5d0a4cf3fda0259b24edf', 200, 1, false, '\x2f1c70dbb95f7d3f', 39, '\xbbc5ecbfb2e373efd9bb3350dd6805633c11b2b64c5b0830bcc5af36d2645680', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 124, '2026-12-24T14:16:25.339267Z', 'd94672497633638b', 'legal_versions', '\x84f529de6ea834616ab210ab2dac23d3a88651c407507306d1fca4e64ab6743c', '\x0194212e944100e23c2e6bf08a8b821446e3bd792197fae87f84561f95a92bfbb3e287ab00830680d7cebd8820fe91d7065d1a752c2e5421f63c1ab6554cbf4e4e', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 40, '\x86f19f451e377c6885c907c42c97fc7244a4b5523628b79157ddacbf41998adc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 126, '2026-12-24T14:16:25.347092Z', 'd94672497633638b', 'legal_read', '\x84f529de6ea834616ab210ab2dac23d3a88651c407507306d1fca4e64ab6743c', '\x0186df1c6ef6cf6814d0541b3fcd486c0390afb7e7ccf4e83ed551103869732bdb4aa4500ce913ce569b23268f6eed2958c7625b96f6b8809de13658e7cb1f2e54', '7f56ccc68ef00ef20fd855b1ee4a76e9', 200, 1, false, '\x2f1c70dbb95f7d3f', 41, '\x8b34b4fd0f77ff785c8ce422424c9aae5967abb1a69e5c342d0323be14b0a6d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 128, '2026-12-24T14:16:25.356425Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x01563e2400b3faced20db667a9587cfdf91b4ecf43bc32392831da48ee4bb8924030e473dc9c32a8b8eeec666ca209688703c27517f74e0e0c0f8c89b9d81a6cff', NULL, 200, 1, false, '\x1350eef1246774b1', 21, '\xa87c11259a74cf78e5502f8c510a197e140a826d413a7b943de23e5f3b847d07', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 130, '2026-12-24T14:16:25.363749Z', 'a5fa064fb14ba7aa', 'legal_read', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x01bd8e82af965fb509953b2783628c42cc1a5d583727dd13245a0d058c0b1f8780c295e80a978200d1ddcfa539225c6b827591da168a66321c35981e6e7fc8d238', '56027b0feb80605483548ea24b22f87e', 200, 1, false, '\x1350eef1246774b1', 22, '\x540aed013594aea5673fd669b109f45b65b8f6684cfbc74c22efaa8bebce5b23', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 132, '2026-12-24T14:16:25.371807Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xad7fe19f8b9b2da87e15abb044f511956cd2185bca0233748b9a788ec248579e', '\x01b3457b504a4dfb3bb18624ff2f30366e8b29f5f271876b176c0f6b628549d486085d9e9240ac677ee7e07db12eea828ae89db06f6a1f7f042d5532fb7f0deb1d', NULL, 410, 1, false, '\x1350eef1246774b1', 23, '\x7182b9ead8d5181cda4d141e983f8243b4961ccc3ef1d5eaf05f061a4f152d4f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 134, '2026-12-24T14:16:25.377769Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x01097327c15fcc6dbb1a22e8b66e7af42aa53cb44c57cb420af862b3ed9c47ff5701d24e3ffa156c4b1f02054f5c37eef36a82653a7c80b1985a456282200ed380', NULL, 200, 1, false, '\x1350eef1246774b1', 24, '\x7d537f99d6cc0acc109625b049c69348045882e1af7f06cc2fa988072d4f7f61', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 136, '2026-12-24T14:16:25.384105Z', 'a5fa064fb14ba7aa', 'legal_read', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x019601889c0d80904153cb429a06af421aedfd00836be6945dd95adcfe59847b84402a7adda5e35dc54eca7e3ba5d276ff96b392af2c748afdbe415e368d7ca8c2', 'dd3489e427542aff92a3635af298b93d', 200, 1, false, '\x1350eef1246774b1', 25, '\xc252a9cf2da845f5803894b9fed638f400bddbb74a4ac29c54b40b5f46146659', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 138, '2026-12-24T14:16:25.393092Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x017eb0b6b2fdf4df373627c9f253ce858119de23b2d745d0ffd510030d83a0e2aced655a5275b846f03ae505359b2f5a00d054d6be68ae0c1201b77c177c7bb3a7', NULL, 200, 1, false, '\x1350eef1246774b1', 26, '\x82e2d6771d95012c6d587ca3ec7e8cfb6a2a7e64af9dd5b6e7de535bb82ebab9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 140, '2026-12-24T14:16:25.399538Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x018a79b1b39b64795cd2fd848d2e7fff480b06b8d2bce7a82bc4fcf822ef43788ea4f893ce3805182dd46358d6ba7a1cbed210b52ef97dd889352bcb5d29e15a8a', 'bc4d76f28f6348ffca016fb500f089fc', 200, 1, false, '\x1350eef1246774b1', 27, '\x7f6d3edc57a8558ed567e8079497386b2ed69ae586b691e75c2fe579c7e907af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 142, '2026-12-24T14:16:25.409123Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x010bf88a471213fea05ccb1671eb568fd26ff94d62984be1e7d03d7ded8c640ae6af47da6ea77adda6f1d6ededbe56cfc08770cbc80bc219b93a9c0538a667e0a3', 'cd0f04cac6f374c78979f8da53189526', 200, 1, false, '\x1350eef1246774b1', 28, '\x11b34187721e3cc1d9dd126fd6ebe3db3a2b1773c86092e4e952a667529a2496', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 144, '2026-12-24T14:16:25.419687Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x20cb00ee3e1cb18a184ba8b22b6a0fcbb7ac0b81ffdd21c7615a2e751b1a133b', '\x010934014e8edcce17f1adb289bede8b36e1174cc8954e1366f2e64c80eaff53cd4b557bea430e116670930a7b58568a379818a903e201e94566fc082fba80c9f7', NULL, 200, 1, false, '\x1350eef1246774b1', 29, '\x1ee09a1390644782e1e62a7f6aa4b1184e3f3f1f1cb46c8872741a537e632bdb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 146, '2026-12-24T14:16:25.42743Z', 'a5fa064fb14ba7aa', 'legal_read', '\x20cb00ee3e1cb18a184ba8b22b6a0fcbb7ac0b81ffdd21c7615a2e751b1a133b', '\x0177bb58776bdb832228ca5d38e97365b6bd6d1c32a53213c4d1a571455444d38f05d72422818f7c40bb75e91968b4e8877ba26af28d3571e3141e0bc3bc6cbd58', '996dc135545309a2b37c7f8f5fc4370b', 200, 1, false, '\x1350eef1246774b1', 30, '\xdf09ce71660f27808dd196e4f5784ee28c9300b66975df96e11be451e6fd973e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 148, '2026-12-24T14:16:25.436722Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xdf87ede89c42660e8f4513a1013b082669730499b667de02ad307a99314e99fe', '\x01bdfc7598d9365ea6ee2001473185169a7f93f78942504b6720cc5b54547bc951723f0c53075a9dc683c16e9826b1985527279513f946de5c35e0f5044b19bfed', NULL, 200, 1, false, '\x1350eef1246774b1', 31, '\xf524855cc8cfdc94b828fab37a088052a749c2ab4a894ee3e32697a06a44581f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 150, '2026-12-24T14:16:25.44335Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdf87ede89c42660e8f4513a1013b082669730499b667de02ad307a99314e99fe', '\x017befd36ec0e5f2a72907ec007c555122b8770f21505b1c225646761a9b15a115ae397cfe5f86ac590ec8891060f63d487b27f7df3e292838016f6b3e50779a50', '8413b66bfa9119b9cac1e1a23bcfd736', 200, 1, false, '\x1350eef1246774b1', 32, '\x23ccafc06843bbec654a8d7d37741437e909f096f3ef53201cd6563124f9b9e8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 152, '2026-12-24T14:16:25.452662Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xef4fe7e8742ef7a4f80a036788016eff9215e960436e138f56ee69e879c69827', '\x013c5a0dd9d6be5a11c00e064ceef568b2434ab4d68f0ac02fef9d41aaa8604764881a3c0a476a1d495e3fc3c737beeb9422846db54fd43376ea67dd23dc8f1676', NULL, 200, 1, false, '\x1350eef1246774b1', 33, '\xc17debedbea625c055c6f0515be24fe58ac8a16989035b54f3d96c4ae00107e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 154, '2026-12-24T14:16:25.459587Z', 'a5fa064fb14ba7aa', 'legal_read', '\xef4fe7e8742ef7a4f80a036788016eff9215e960436e138f56ee69e879c69827', '\x01eba0a75521b3a753a077832c2fa71d7b02d5216671825536b7ba0ab1a69b3d15fdd45cbdd102a06e882d5fb0dc2773c7f0c903d7b6894c8d0f87201e74a23c5e', '2281388179228727b5840ad203ce7fa4', 200, 1, false, '\x1350eef1246774b1', 34, '\x8143bcc0f1d8d35541652538402ad566fd8b5d81f95620d84d4f077a42d363af', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 156, '2026-12-24T14:16:25.467936Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x505e998e44d95a743caa177131bf328b2a2a4c432c808d063ba0ad7d21d9b235', '\x01cfb7f377fb8182f97300d97739f0536d387a342f6939d3a5bb7dc6ab9c5c01de80c0f1181d6b68a2d4cad49f09e1efde062e7d3a2bf49ceef1fa157228c663c0', NULL, 200, 1, false, '\x1350eef1246774b1', 35, '\x4396c877d576bc0b8f875d4cfad65d19918ebd76206ca20c0797829b0ce207ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 158, '2026-12-24T14:16:25.475984Z', 'a5fa064fb14ba7aa', 'legal_read', '\x505e998e44d95a743caa177131bf328b2a2a4c432c808d063ba0ad7d21d9b235', '\x015a4403560ae111f251163077857bf461d0bdd6f3de30c3083a9ed21bcf7259fca0a4b6096a0e1ee4944568a0fdfe0b56d4a16d88e5932dd731ab9cade801bd85', '809caae4a38bd1e3f82b108899dfa5f8', 200, 1, false, '\x1350eef1246774b1', 36, '\xb8fc309e877b88a8f85f8a3e2df825d2674a33c241d8b141f10220b527f5ece6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 160, '2026-12-24T14:16:25.486142Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xb2dc3d5f0f6e42da1f0bfc7255c4932dc9a9a7ba4c85497e6541963e9358b8f6', '\x01045cc451a1dd3191196bc8847e9f138672cdf3d02d5d1fd99d5e4a1547c57de69a4fd2b2b555c98f2ff447b9cf5bb63fa18da4aad174e16de131ced891ac2b1a', NULL, 200, 1, false, '\x1350eef1246774b1', 37, '\xe234052c942c9a5ecd89010764e5fbbf90b0c4a333ef2fe75a24abfbb1dc033b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 162, '2026-12-24T14:16:25.493337Z', 'a5fa064fb14ba7aa', 'legal_read', '\xb2dc3d5f0f6e42da1f0bfc7255c4932dc9a9a7ba4c85497e6541963e9358b8f6', '\x012318a2f433b93b8dd1d4e1d06d87f4650753acd8d85b8b0e2d3ebe1be3537149d4e01f3d60b61735244bfc47654c89357c4b6771a013e78e45877e6c1490432f', '6f905a118a5720a36cf14ca811ab4fe4', 200, 1, false, '\x1350eef1246774b1', 38, '\x17c43abb09072a22c39e31d5dca66970823111ebccbb48193bd7683f95755020', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 164, '2026-12-24T14:16:25.503662Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x0d18b1a36c40880958117b61654fc7989032cfb2d3edf305dde0e216f260ac40', '\x012858647d7d2603c1bdcc350be463b3d77ad3381c6862f78dc1e47b22864d66ac54f52d9e5d7cbae87315cf4f83b358d9673369670cc62eafee8bfe01b47a2747', NULL, 200, 1, false, '\x1350eef1246774b1', 39, '\x2128d7f21cfd092c5ae4ff4a70151d477f6b222ccb5fd3cd5cb94a55c7edbee3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 166, '2026-12-24T14:16:25.51245Z', 'a5fa064fb14ba7aa', 'legal_read', '\x0d18b1a36c40880958117b61654fc7989032cfb2d3edf305dde0e216f260ac40', '\x01819b65561fdddd076e9c189e20fba19235a1a37e3083d83528f44b55f5e3ab96557a9899c2e70b196c78dbe5c2e103f7d754ff363361a0e72e3989dcd1f861cd', '44136cc1107e9499b56d9cdf79e959c9', 200, 1, false, '\x1350eef1246774b1', 40, '\xe8130ec760e4dd3aff5eaf5b5abc1af6f8ea09379b03a988ee9e13e37e9e4c54', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 168, '2026-12-24T14:16:28.241149Z', 'd94672497633638b', 'create', '\x5bcdad41c67b7b8defd5abb049d2fd67281104a6929de1732577c414672d3590', '\x01d4e92f4b06507cc7ae6cab09412b25d9bde39fec9b15ab4d3f29d66e394f5d866b3c9bce976f549d732f43b6edd8512b92efd739bd33531d962814aa634b70fe', '410d8854d15fc340eb2fe1345f5a0bb4', 201, 1, false, '\x2f1c70dbb95f7d3f', 42, '\x1e20c2e1afca92f8b6615692323364203a0ae7d09cd66592760ae0bb9f811bdf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 170, '2026-12-24T14:16:28.262292Z', 'd94672497633638b', 'create', '\x658c5a1cc7b5eac6c2de56da79ae293081e43693506f44a4e8c8539a200cba31', '\x01bdd91369fe4a77ee436495147a0dfb313dfa802d846497ce104e9af3a0c3f8942a4d0d716d2823b0ae92f8627de0ec5324d737ad3b227b222fc2cd7eeb719fa5', '4e6cd049f461b1b52a90b7a5db0db8c0', 201, 1, false, '\x2f1c70dbb95f7d3f', 43, '\x8d60ed3411509062670f957dc98cf8e521d0a2605543fd91d86a3a3dbc032e2f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 172, '2026-12-24T14:16:28.280411Z', 'a5fa064fb14ba7aa', 'create', '\xd34ac8181c80dc5e42ec65a405ff422c1c749f644c681db8563031e83b942861', '\x014a7ba0f59027608727b5a4135bea340339e8ac347695193b5f6b4ff6b1bfd37f017e6fec8b1837fda39323d0e8e035e3a65a4b4de3c39571e3acaf10ce26e7a8', 'a0d9e70f79899f8118498454624f0d19', 201, 1, false, '\x1350eef1246774b1', 41, '\x591b0d2e47acc7129459aacd89e2f8f220aeb99c6acada2c74936cd40a00275c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 174, '2026-12-24T14:16:28.297695Z', 'a5fa064fb14ba7aa', 'create', '\xa3245ab966aeb0ad2e23ed6ddcc996f762bb5374f079416536d99d38c1950284', '\x01ea516dc250f9206c926d5a25542907e31f4891ab7a1cef1aab5d02189e36e5fb5c8c6d308cb74a9ac6a5c58e983402a5589f599d0cdd60d9defcfaf8aedc2724', 'ee9399d389c9d00b91b20f6be6bb38a7', 201, 1, false, '\x1350eef1246774b1', 42, '\x50e9d47852851492932b798042fa1e6f439ff6a809e809d00892da0f06a43e20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 176, '2026-12-24T14:16:28.304836Z', 'd94672497633638b', 'legal_versions', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x010a63e6c7e5dc99bd8769a288be3ecffcb0cc385c990ed97ae3c139fc7f51141e8a887b0bc0ac273252f44721682def1b64c3b2be91923fc09c738a4cef18e7d9', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 44, '\x1b33a603089287e7e0818e73a5af379ae556ed4ddcf9d1a0f019cb984dc3e831', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 178, '2026-12-24T14:16:28.313028Z', 'd94672497633638b', 'legal_read', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x0136e7fa943c8a91a44e5126adc72393d1f0d46990b8639d7b0a3ad57ed1142152f9dcd6f1460550103a4504a41c93cea93000a3e4343ec4ab4e167fcd8b62a194', '419d87375fdc5e8d831b4fde6dfaea28', 200, 1, false, '\x2f1c70dbb95f7d3f', 45, '\xa950937756cdb029f1456b643a4f0c78993c52f83d5935ae15bfbeaedbcd806c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 180, '2026-12-24T14:16:28.323042Z', 'd94672497633638b', 'legal_read', '\x06a9c7342b21bbdd71d41b9726e63df113929031947fdc216a94c7f2d4ed1143', '\x010372ba12039563dd8b2ab1812c5b3846165df5a695981ae3bf28f5789ac3ccc0e9bd97a578866adf0903bcd084e8c8beec9d4a15dbdcc7f65f9053d899bd3f27', '8c76ce9eb5b40736e94d7a12c6b261c1', 200, 1, false, '\x2f1c70dbb95f7d3f', 46, '\x015b7482daefa1e7410a50ce442f614e69857154c5e9c9f934c7374b21fe3f9e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 182, '2026-12-24T14:16:28.330772Z', 'd94672497633638b', 'legal_versions', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x0170a2de92f5970c229c0642c129dffcc3bce1a7f4d26fd4e03f73c057283da6189d9402c1e5371547652294e96832883e370621391f8b06678d92bce3f7ecc93c', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 47, '\xbf83668d673875f44a3a562a268579dc3341f3f698b864dad6ca5394425056e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 184, '2026-12-24T14:16:28.336792Z', 'd94672497633638b', 'legal_read', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x0112ed8670290bf3bc6285e0ecd9b5b2807df1fcbd953aa03b461598233cc54ea8b03a0da27cb89e91d057f34c6378d57329ae99b25227bd41c610f51fdf8809ed', '5d89c79c656073cb92daae4ce83cea60', 200, 1, false, '\x2f1c70dbb95f7d3f', 48, '\xb51477e92d0c411ebb113dc04d226b397b4667b4a0435c6e513a4d5e71c767d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 186, '2026-12-24T14:16:28.345137Z', 'd94672497633638b', 'legal_read', '\x0a213767a32dfae42c9a12e5345197594d14f0d6361fabbb76a185d5024358a0', '\x012814d31d845a160016935c3bc9ec92418286590b2cba2b6559a63103b82a72956d31d914762373ee1a7c2eb1b5a4ef25fcfee2a0441600d185eab068b4e6d691', '86f6bbeb738f95b03da382119aca4a95', 200, 1, false, '\x2f1c70dbb95f7d3f', 49, '\xca60adf8fdb3c617dce323b541145572f121b1baba7be9bd8da586c2698f0754', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 188, '2026-12-24T14:16:28.354166Z', 'd94672497633638b', 'legal_versions', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x016b53ae7de294b59de52a4320ad95e3f1979928f3836ddfeb82d20cab6cbb40a29b61b02abc122bb920c9ca2dd2923a4cf4a0ff797bd47e101b5117d5fe9701bc', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 50, '\x30b259a2fdb2365d41cb680a815fd86844f8aa595f632f4566874dcd95569216', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 190, '2026-12-24T14:16:28.361126Z', 'd94672497633638b', 'legal_read', '\xd282eb65ebf40732111e23ce6afa82dd31ecad11bacdda99d28523e90f6302a2', '\x010718f65a54d4b669e8945f2030ff49b2ff7f8ff6885f99ff3c9e96478a65aeb3d5dd5ce14e6513509a4ef771d07fa72d328af27587f8f275c7473321708efd24', 'bcdbfffa7e8feb70123d8cb5f7c9ffc6', 200, 1, false, '\x2f1c70dbb95f7d3f', 51, '\x1548f984576ef2fb14881e9e8394ce0c3b5453345f7857508a3469b935d78856', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 192, '2026-12-24T14:16:28.369083Z', 'd94672497633638b', 'legal_versions', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x016fa67ca8da54ce095cde9b05fbeb65fe4368d113a5e1172df385d3961e1db3fcdba9d534d17d298cd5480f05667e631990ed943a247ebea990045b789441c58c', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 52, '\x041c19de0ccbd33c8ba34252c3a6dc2c6977c9b6b91a3fe60fe66c0abed824a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 194, '2026-12-24T14:16:28.375162Z', 'd94672497633638b', 'legal_read', '\x20701bd6c10e1dd55de039538808f4f8a129cbcbd0c8328567190286788d2589', '\x01068d9517ce59421c7ba1b4b4593e4c0e55ee1951c086bb778e519ca3ec001b832c0bcfe0d99afb1c8691bec99aa39fbdfc0a8d4602fe08bbfd3142eba3bd5726', '85d2263bbc1fba6e0918b79d4c549abf', 200, 1, false, '\x2f1c70dbb95f7d3f', 53, '\x7cba7fcfa4dbd4c9ccef4284c0b3181bdf10253fbb1b0357ffcec7f3dfdcb799', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 196, '2026-12-24T14:16:28.382659Z', 'd94672497633638b', 'legal_versions', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x01f0f3241a13f3fb03fc21f7d0f53fd0799bae0f0eb426c3cd6c5c5ad1b005f960a4d48b7635b8e93bdf4dfae10b3ec76585e56f4d9f355b64ab376bd436f45f60', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 54, '\x3432ff1e88c7e9bdf282905cc6c7bdabf717f8b2c3b6c9dc6887e98b90f92358', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 198, '2026-12-24T14:16:28.388834Z', 'd94672497633638b', 'legal_read', '\x39f483799ac900c57830724b8ea5f45e53db008dee8c81b618617ac1651bc5be', '\x018d1fc65fb58f8c640591a8ae5c4c25f1a69b7c526101b93b00afe0e7155970e4ad98e444da174ef401f12ff836b3740a2ea15638afb54a984b60263931b3418d', 'd80f31c5242af108dd98dced3b6b2ac0', 200, 1, false, '\x2f1c70dbb95f7d3f', 55, '\xc0672b8f9fadef6fa2bd515212f088eb6e3faf4b50599f9e7909ed80f1c1e789', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 200, '2026-12-24T14:16:28.396715Z', 'd94672497633638b', 'legal_versions', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x01deda2ced6a74b79e0793109343d02f09aa937079dc21d793c720b028cabf7bd22740200ff5db6ab386e76394923301f4d0a21e3a8c63f3bcf9f1c3153b2d467c', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 56, '\xc8b6f62b9114c88f7531f95a62ced291d46a775f59ffabe412379b9c730a234d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 202, '2026-12-24T14:16:28.40455Z', 'd94672497633638b', 'legal_read', '\xb65c4b09a0d8deae7b0397329b4ff4668f55f266fe9fe7e662a11ed0b0d16443', '\x01f027fdfb2aaf2ff9f26ff84b9c4bc69b59bd4d3108c02c4d178a289566a14f0f6ff15ce9ade7608c7081fc1b5d97ce658df56b4b17a421d3ee969be1f6901008', 'ed13e947633c0b669b3265de4a7b1286', 200, 1, false, '\x2f1c70dbb95f7d3f', 57, '\xf9c066eedcdd5f8211a8ccb9bc7d75fa5aaf6eca26e4c36bd2e08e679b01bd81', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 204, '2026-12-24T14:16:28.413526Z', 'd94672497633638b', 'legal_versions', '\x99f4bcbfe9f7ceaf53bb150544231b5d40c0a232ab237ddbb8ff2669345d35ec', '\x01751d31ec6dc157147ec971aa4bacf66d42557f0fc2377569d9d634fef11d579bdb781ddee5dc4ff077fef8a1e71a79bd12c1b66ec5c63123192aab67575bc6b2', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 58, '\x6c679054e19e5cf436424a869109f850ecdf7e16b80415f883f528f9c19aa1df', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 206, '2026-12-24T14:16:28.419649Z', 'd94672497633638b', 'legal_read', '\x99f4bcbfe9f7ceaf53bb150544231b5d40c0a232ab237ddbb8ff2669345d35ec', '\x01942f6671dc63beb4dc4e918a5e9f271371a21498ce34d4aa4fb2b532c7d228f4cc223f447bdc181a71279afb475b3dbf04bb3bd672dc48e5137b69b3cfb0174a', '7e82f87f432ea18b193c490d8769d5f9', 200, 1, false, '\x2f1c70dbb95f7d3f', 59, '\x4e8ffb091b62c44201f82603ef8ad8d7aa2e583bc93333cf6d6633e3e674b5bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 208, '2026-12-24T14:16:28.427495Z', 'd94672497633638b', 'legal_versions', '\x289a3dadafee37d156c01180885b6de1f3817e7f959d34d2068c847403b7976b', '\x018b09d2ff3c1d8f1a4423424998ce349df5f3e9b6a74fb69a13eb75d35b73de41e1adb215373dd994ef871ef1d005613eb076354d149c7d37e2cb54f7fcda10fa', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 60, '\x45a5d816c73369e8851e4ec5b901b6404e0665f7d027a1879cc3569e3f76245d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 210, '2026-12-24T14:16:28.433978Z', 'd94672497633638b', 'legal_read', '\x289a3dadafee37d156c01180885b6de1f3817e7f959d34d2068c847403b7976b', '\x018adee3678cdcb50a984a85f18e17db3a78fdd996a7d1192e84b630270799a9faead3c162e2093407e9c3dbab80101369a595bf75c600351c03940b538d4bbc3c', '8abc399385618f8a3d3b01a3617573e8', 200, 1, false, '\x2f1c70dbb95f7d3f', 61, '\x1fc813cfdd739fece97c27b7d8cc8778e4303aea890dafa09aaba1f227a833aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 212, '2026-12-24T14:16:28.443052Z', 'd94672497633638b', 'legal_versions', '\x5ddac0fcea120988b4121fbddca16bc10f63d88797435db678a79d5adbbed5c6', '\x015e0616bce71818fecc69aae4763549b6d8d9089dc55ccacb6874653ee4e009158547231afdf33d94425178d2b234f2bd245603f702dba96285b79c7e8125a314', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 62, '\x4f6c95970a37a3936c3ca35fd6e2c0770628ed9d81b74ad84fc24987a7bcf2e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 214, '2026-12-24T14:16:28.450254Z', 'd94672497633638b', 'legal_read', '\x5ddac0fcea120988b4121fbddca16bc10f63d88797435db678a79d5adbbed5c6', '\x01d86946c6665173d94c4ff977021d09e3b336babd72817fab389c3a6c0aae69388ad40d722524c9bee64527529e295f64dab7524c36c8c758f23cc660026a67a9', 'e1e33161bbb5d0a4cf3fda0259b24edf', 200, 1, false, '\x2f1c70dbb95f7d3f', 63, '\x29844578e04dd0d67b8e78634cb6219140057cc178ddc2afe2bae5c624169f18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 216, '2026-12-24T14:16:28.458748Z', 'd94672497633638b', 'legal_versions', '\x84f529de6ea834616ab210ab2dac23d3a88651c407507306d1fca4e64ab6743c', '\x0156645069fa84bbfd714a6ae91dea8f49868fe2a71eb0c61f4226c70ee9a0e9fc23af897e0f3f2ba756a7f5865133a03c9b29a0de3126bfba996870477992a636', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 64, '\x906d76c8e1f530908e2826a5540596f147964ea9e67a119d21f4d6b5909e20de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 218, '2026-12-24T14:16:28.465111Z', 'd94672497633638b', 'legal_read', '\x84f529de6ea834616ab210ab2dac23d3a88651c407507306d1fca4e64ab6743c', '\x018b670421b1725f50fed646424fac86e7d8db08ca120a84f203f1ce05806d202ccaf5e2e55ce240371d82d719fe280c4075ef862bda8f828e5218733e9a0083f2', '7f56ccc68ef00ef20fd855b1ee4a76e9', 200, 1, false, '\x2f1c70dbb95f7d3f', 65, '\x5d05ec283d2f94a3af386c3a3cf354d7d1cf1a84ee710db3f1ce1db1b394837e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 220, '2026-12-24T14:16:28.474317Z', 'd94672497633638b', 'legal_versions', '\x5bcdad41c67b7b8defd5abb049d2fd67281104a6929de1732577c414672d3590', '\x01e86fd97d39a6e0871776a82a93c7fc35f133f9e252fc8d5ff916ec8657c5565f26d94dac724997e03da1a427529a1c791145f919cfe61de10536ec907056e7f2', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 66, '\x2b58267f53a8d0e9d39050adef220e906f92186d9e0c3cb496ed566bd6695772', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 222, '2026-12-24T14:16:28.480994Z', 'd94672497633638b', 'legal_read', '\x5bcdad41c67b7b8defd5abb049d2fd67281104a6929de1732577c414672d3590', '\x01022d3f42ccadc1a41f4cf2b7768fa8024f8c4fcbf56edbe3327b399068a07da73ed0dfcfb7cbef46d7be030f9d2c7378dd6e6ab07c85059b899a66f2b23c6020', '410d8854d15fc340eb2fe1345f5a0bb4', 200, 1, false, '\x2f1c70dbb95f7d3f', 67, '\x40a8b58b115f99943202437eb4c837e3b50c36bede58f0d815c82ae0cfac7729', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 224, '2026-12-24T14:16:28.490474Z', 'd94672497633638b', 'legal_versions', '\x658c5a1cc7b5eac6c2de56da79ae293081e43693506f44a4e8c8539a200cba31', '\x0157379f70bc2a78eba50fc121c036fb4da652fbbfbecf6050847240f2da410adf6f496557915bd291a91cc0ddf675e6ef29160cfb8d6b4ba96d156f30f7c38325', NULL, 200, 1, false, '\x2f1c70dbb95f7d3f', 68, '\xc7053cf50272b26a5c1cb3f3eaa21d0721d09b958f563bf1fe212cc60d28203a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 226, '2026-12-24T14:16:28.497338Z', 'd94672497633638b', 'legal_read', '\x658c5a1cc7b5eac6c2de56da79ae293081e43693506f44a4e8c8539a200cba31', '\x01687e5a31f4a78a07a35ab15f6c2a90a759594eac21964e2fa8fd097677ad0fe06f15f2ff10802d8273e8a3624593dfd68ae662de8a59ca9ef3b5d6d7541b7308', '4e6cd049f461b1b52a90b7a5db0db8c0', 200, 1, false, '\x2f1c70dbb95f7d3f', 69, '\xc9054570c602a5b4813fd0f078f63b4c7945633cc95e405fa4caf2844912fecf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 228, '2026-12-24T14:16:28.507476Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x013fecf91c5d70e8d9b757f790fa4f0ad3958cf375585346c28c83b515e6c81b1c7d58ced45d0075c6183cfc966017291631482ca9c66a7de54c5800d0e0d1bc5b', NULL, 200, 1, false, '\x1350eef1246774b1', 43, '\xb57402257e1f2875c050d446aaab7754d3ffb821718c10ecf274fc0108a83348', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 230, '2026-12-24T14:16:28.515342Z', 'a5fa064fb14ba7aa', 'legal_read', '\xcb4477da56319329eb39067377fe37a8d6654d30fd6224b7d030aee2220a0da9', '\x012fb38bd3e8157aaa7c74adccd5edcd753d980a32f14f052c29023e82734e0ada0583b861179177bf99aa0f5c0d7eeb5b1104cd84cf2a06c61cb65f69b9f88cf9', '56027b0feb80605483548ea24b22f87e', 200, 1, false, '\x1350eef1246774b1', 44, '\xd0b61b413116a1f4977bc14955acf7ecddbaaeadec1e0a8922a3ce9665f74382', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 232, '2026-12-24T14:16:28.526572Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xad7fe19f8b9b2da87e15abb044f511956cd2185bca0233748b9a788ec248579e', '\x013014a3e0c3f6d4025d7005069ffb42186c4f94118f4d9bb69749a4173bc72ba2812185ec9d436698cbf05e30863a27af6bc0186b2f15c3ce1d99fa1b7fe9ea5e', NULL, 410, 1, false, '\x1350eef1246774b1', 45, '\x74a850ff2f0478d9fe50aafd35d26ea50cf2c2a5c144575016277d2e91eed45e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 234, '2026-12-24T14:16:28.532794Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x01e8a823ecea3c987e5eb48f2f5650550c86b628aab7a161498ef143cf15d4b6dcb4c5362b03487d9e0139b6d18077fe397f03115d91bff36346d6746fcf87769e', NULL, 200, 1, false, '\x1350eef1246774b1', 46, '\x57e4cbfb91391de476b2c8e2c24b62e31485774cf1083502d6b3493d07bbbe5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 236, '2026-12-24T14:16:28.539648Z', 'a5fa064fb14ba7aa', 'legal_read', '\xfff041f8545bcdd54db7a8bb661d5251a1b2992e90c984be6229c1311ad67b68', '\x01c6d0b51fa73e87f7cdaacc960819438b311920dd9fba61d6231e9814c1d1a3a20983e1d781fe0c3bfda37fc53cf9cd0f2a8f887014270f2c5a57c150e400cc5f', 'dd3489e427542aff92a3635af298b93d', 200, 1, false, '\x1350eef1246774b1', 47, '\x6f1943ef6c08e46b1d8397d6486b0feb53c006b58123d536203f9b45e9775fca', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 238, '2026-12-24T14:16:28.547514Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x014def5e7c88d21e7a4933fb967e6d54ce0498587320d8ef723881dea3a1f5f58af6d6ad27683b8fbeb4bf4209ebbc6d6dc6b0c9566cf9f7cbb0f650b40ec104cb', NULL, 200, 1, false, '\x1350eef1246774b1', 48, '\x8a9bdf1f94259a9a0f75fc36350a30765e9612d0641806de2743d950b608f6f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 240, '2026-12-24T14:16:28.553437Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x01fffca70d45791e7b7324bf1aba4c1e9b062e3a6e4fea174d194366fad74e83911f8b7c2c49115f09eb91252eb5ec31ffe8fe076377f93f02407c278c8d5eb5ee', 'bc4d76f28f6348ffca016fb500f089fc', 200, 1, false, '\x1350eef1246774b1', 49, '\x0e3d411576917f73864648d2ca5aa26e21017cc795b278ffaaadd71b48994909', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 242, '2026-12-24T14:16:28.56076Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdd11c887b1a5f9dfa0a2917e97713e7d8aa8fb50fc61625a6d387243053582a3', '\x010d389628a39a076b942c17745dd216d3676e6c59f2ce1d5d7ec0fd67fdd6368c4f83a65dfa1fac808f0e5163ef6dd7c00009a77bebf887c4b27be463bfcd13ba', 'cd0f04cac6f374c78979f8da53189526', 200, 1, false, '\x1350eef1246774b1', 50, '\x920fbff8519fc91b5cc5cf2f29da4275a56ada7523e27b5a37294213ec376c89', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 244, '2026-12-24T14:16:28.567916Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x20cb00ee3e1cb18a184ba8b22b6a0fcbb7ac0b81ffdd21c7615a2e751b1a133b', '\x017137ec3e923600bb7bc1772e92543b45a64c699bb274310c3010af5c5420564fde1bb610f403a8cd3e2b11fd2d771b0993f461f32664e23d08f31b90f010a5df', NULL, 200, 1, false, '\x1350eef1246774b1', 51, '\xd5e7564bd8560730bd956158293592e8a4cb92f973b45f29f1e7d0725b8fdc84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 246, '2026-12-24T14:16:28.573479Z', 'a5fa064fb14ba7aa', 'legal_read', '\x20cb00ee3e1cb18a184ba8b22b6a0fcbb7ac0b81ffdd21c7615a2e751b1a133b', '\x0115b262df816b984365dcaaa67255ee42128ca5e374497e5a9e20de9d9738feca02026ec5003f8e3e63f910c1639774f0c9915e166ea93b69d27dacf06a898352', '996dc135545309a2b37c7f8f5fc4370b', 200, 1, false, '\x1350eef1246774b1', 52, '\xa5ce5a683aa7696196f899c96572afaeecb4f016a4dcd6b7e484cdb425234bd3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 248, '2026-12-24T14:16:28.580442Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xdf87ede89c42660e8f4513a1013b082669730499b667de02ad307a99314e99fe', '\x0133e2d65c79b0f055e3b2e51ec2ac91f2eaf65eeb1143334bd3905effe1e8f179aad27c7b045ddc1593b83340682a8ede487d5829b2255017747086669130aa86', NULL, 200, 1, false, '\x1350eef1246774b1', 53, '\xafdf6b29c03dc149d5352dd4e71f00c6f8882f7a830b61979572e865ea2fcfe4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 250, '2026-12-24T14:16:28.586194Z', 'a5fa064fb14ba7aa', 'legal_read', '\xdf87ede89c42660e8f4513a1013b082669730499b667de02ad307a99314e99fe', '\x0141fa3da11c4ff1a5c6155571b5c10851d55f08422c2e91de9cc54eaf17411a63a09a0b189b9b95ecd2bfad7f3b8dc08afbdc272c64b2522d5e99461e7ca76d51', '8413b66bfa9119b9cac1e1a23bcfd736', 200, 1, false, '\x1350eef1246774b1', 54, '\x12b915c5ba6a8bb98538fb24a7871fef3b0d3086a5a56a7810d9fe89ba491347', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 252, '2026-12-24T14:16:28.59427Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xef4fe7e8742ef7a4f80a036788016eff9215e960436e138f56ee69e879c69827', '\x011d80eafccfa8da62b30850de313a65cf53be7d7e717078251c4f96fc3853764f72005cf80949de9bc07dc2f4ffb082c2eba90f6e1fd0df8d013e719c48f92f93', NULL, 200, 1, false, '\x1350eef1246774b1', 55, '\xefcaaa19cc0822eeedeb30f31f55dd5b138841227c301978a631157aa700e03d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 254, '2026-12-24T14:16:28.601162Z', 'a5fa064fb14ba7aa', 'legal_read', '\xef4fe7e8742ef7a4f80a036788016eff9215e960436e138f56ee69e879c69827', '\x01fe8c3ab5355cebd3d762834198123309afa8420443c51c7233402de0e4b2cfd1bf621bf099d886c67b4d60f09d341f77070713e5d1c3a357ceb117c0ed569c57', '2281388179228727b5840ad203ce7fa4', 200, 1, false, '\x1350eef1246774b1', 56, '\x0b90ba753fe863987aaf8c2c8373479bc829fb7a1095d1e5aced8eb872bb1d28', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 256, '2026-12-24T14:16:28.610855Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x505e998e44d95a743caa177131bf328b2a2a4c432c808d063ba0ad7d21d9b235', '\x01dc33dc458c4d51191ea2237a5f8047505947b2a2e5c48b4b85df52c12de245c0db03417df300d2c7137bb37945a7b6ecaa43a02a793e9c0292e4bd0afcb2dda3', NULL, 200, 1, false, '\x1350eef1246774b1', 57, '\x6de67c1f5b940fd46c4b942a02c5ba4a90df198d9131efbe97a397c40cb7949e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 258, '2026-12-24T14:16:28.617104Z', 'a5fa064fb14ba7aa', 'legal_read', '\x505e998e44d95a743caa177131bf328b2a2a4c432c808d063ba0ad7d21d9b235', '\x01c43ffba62bddf1f4bc639859305789c886d7df9cd813750ee59e680808e2f063bc3117a6b4a30d4c28a507542e22534890e85bc7b3fd6b5c6119b5ab65dd7410', '809caae4a38bd1e3f82b108899dfa5f8', 200, 1, false, '\x1350eef1246774b1', 58, '\xbe8cf42ea18e2d66ca5ecbd60a578534a27bbbe0e3214ba512df704ca2095d19', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 260, '2026-12-24T14:16:28.625448Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xb2dc3d5f0f6e42da1f0bfc7255c4932dc9a9a7ba4c85497e6541963e9358b8f6', '\x01d649b822694b308f8d0ca885be31bdea6b413efd073c00a74359a31107b5e348b1c264f67b20b3d56bbd71ca7611c1663cf2eb643f225a30ab44d4ab632f888f', NULL, 200, 1, false, '\x1350eef1246774b1', 59, '\xf80adf144e8bf692a232be6682ac36a4b2e0aed32c5096d13c4dd0bcff54dc42', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 262, '2026-12-24T14:16:28.63208Z', 'a5fa064fb14ba7aa', 'legal_read', '\xb2dc3d5f0f6e42da1f0bfc7255c4932dc9a9a7ba4c85497e6541963e9358b8f6', '\x01efe6a3af5a4691e73f2472b9b17c68d79372b3ca936f3d1834b9f7c7a806c29eb31f9930b098229d2b5b263ef66fa9b92896f040d8d7e01eb9dd544025f96d41', '6f905a118a5720a36cf14ca811ab4fe4', 200, 1, false, '\x1350eef1246774b1', 60, '\xd5f434f95479616f4420436c274ba59bcadc5dfc4f4f822f2f3078b673b80bdc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 264, '2026-12-24T14:16:28.640439Z', 'a5fa064fb14ba7aa', 'legal_versions', '\x0d18b1a36c40880958117b61654fc7989032cfb2d3edf305dde0e216f260ac40', '\x015d05689cb822a1b29ab10c3454108f676ea0f1ba13fa9dae9276b31dab6d3d134267bef837de5c332b42401868758c3b20943a2b27d6f9cfdde913f381508dcf', NULL, 200, 1, false, '\x1350eef1246774b1', 61, '\xcb82129afd930367929c312544ee2ffd24024e7fe47852ff4e9a1876614bc2bd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 266, '2026-12-24T14:16:28.646533Z', 'a5fa064fb14ba7aa', 'legal_read', '\x0d18b1a36c40880958117b61654fc7989032cfb2d3edf305dde0e216f260ac40', '\x01a1901d09f1da23ba0357a68d633dd981fb5d34f8cefe999740606d0818b3e2413bc3f05823f1176f791ff7434fbbce21af35aeb6ac3e778845b08795daa5ebad', '44136cc1107e9499b56d9cdf79e959c9', 200, 1, false, '\x1350eef1246774b1', 62, '\x58eebf4e8cd7e546614cfd188c27b5a1a0d4e7faded7c574732871ff3a9a9ace', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 268, '2026-12-24T14:16:28.654542Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xd34ac8181c80dc5e42ec65a405ff422c1c749f644c681db8563031e83b942861', '\x01a46fa91c95f09ef4fda997a70d0c3e5f4c583cdcb7857ee5a13158dac36c50d95505afc720137bf83d38b74eaf3420d8b7de90072f9542c4dfb7aa64a5397367', NULL, 200, 1, false, '\x1350eef1246774b1', 63, '\x1e1ae0c0762d80c12307dd042e952216bfd19db69f8d5196552ee4f6905b3ad0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 270, '2026-12-24T14:16:28.660737Z', 'a5fa064fb14ba7aa', 'legal_read', '\xd34ac8181c80dc5e42ec65a405ff422c1c749f644c681db8563031e83b942861', '\x0184c42df600d7dcaf44e3b6f8e15d7c4b8dc764b89f48b424291b6efc535daa30e9478115bbe343f0f0bc28e0834e3e2a70a533642a87ce92123ade54f08db31b', 'a0d9e70f79899f8118498454624f0d19', 200, 1, false, '\x1350eef1246774b1', 64, '\x021ba3836a49352b3067a9df83b8bce36b0f5fb3c76be5baa87128233cbde84f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 272, '2026-12-24T14:16:28.668784Z', 'a5fa064fb14ba7aa', 'legal_versions', '\xa3245ab966aeb0ad2e23ed6ddcc996f762bb5374f079416536d99d38c1950284', '\x01092422e5df8c4760fefa43e566b8580c3efbcf2a6a9b18fd672c35d72040ed6aee9d065a6854c050cc78c839d7bb05f89e6f83766c20ee8c8e3d467734be9953', NULL, 200, 1, false, '\x1350eef1246774b1', 65, '\xc181ca1f6c0ff80a169e37e27358098f8759917f5f5642608f027145906a7bcd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 274, '2026-12-24T14:16:28.674893Z', 'a5fa064fb14ba7aa', 'legal_read', '\xa3245ab966aeb0ad2e23ed6ddcc996f762bb5374f079416536d99d38c1950284', '\x01fdcbe2c51e7aa690e72318d9ccec3a8f21cbee7ac5f9902d4a72ef85771bc2d6b90047697672565b6abc21a2052d6fcfb35f1cfd85f70f1f32cfb9862e975131', 'ee9399d389c9d00b91b20f6be6bb38a7', 200, 1, false, '\x1350eef1246774b1', 66, '\xf3b715680112a08792325189c61f920b98348326e6de1c47cbbde4726697a94e', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x623d3c05ff8b91573c41740b376bb918', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x2f1c70dbb95f7d3f', 1, '\x01078e1465de34447b02bd6fcc40d27fec6f1e33c9cd564f5259e0969f7996a8e38e4f714bfcc538641e1561b6854f8824f84a4a5494504cf883766f10');
INSERT INTO vcon.audit_key VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x1350eef1246774b1', 1, '\x01610ef96046274f7698e1e37522b285c9092719d07f8384e8b50fc504f4cb210fbcdf0379237ac1d3c503d769a34dcd9a8c175c62cde62ecd7d08da59');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x7c47889ad313cbd8', 128);
INSERT INTO vcon.key_use VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x00aa8da8423df1c6', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', 2, 1798121786841335000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', 4, 1798121788135707000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x8c10869acacc991d', 2, 1798121770434479000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x21ebf7fefc4d9e76c03d1ec1510ff643', '\x623d3c05ff8b91573c41740b376bb918', '\x010f504cf9b851374410360b537b3d345bc47a6a07e8ef4a86e51f4e65f84aa4ca069e', 1798121780479091205);
INSERT INTO vcon.membership VALUES ('\x8351faacc88eb8c151eb64027d03a0f6', '\x3e9925d354e4097572ddda1b22bc9a71', '\x01826315a51ec340eccc76c273e109a6cdef8b6ac0577624888705d28cccb9e8cd490a13', 1798121781483971055);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xecb672b3179dbab1edd34414f5b008d4', '2026-12-24', 12, 12, 7401, 1798121786831515108, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x2a9cae54e0a4985d8cf5be44cbea18bf', '2026-12-24', 10, 10, 6237, 1798121787618315718, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x59a0d915a132e839', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-24 14:16:09.290533+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-24 14:16:09.335688+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-24 14:16:09.343408+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-24 14:16:09.343951+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-24 14:16:09.347552+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-24 14:16:09.351222+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-24 14:16:09.352279+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-24 14:16:09.35792+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-24 14:16:09.361227+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-24 14:16:09.361756+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-24 14:16:09.362931+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-24 14:16:09.367372+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-24 14:16:09.373154+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-24 14:16:09.375733+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-24 14:16:09.378625+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-24 14:16:09.386172+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-24 14:16:09.388342+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-24 14:16:09.392696+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-24 14:16:09.415792+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-24 14:16:09.416527+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-24 14:16:09.417021+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-24 14:16:09.419026+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-24 14:16:09.41973+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'ccd769b96133a1d2d3b4ec3a92c41077');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xf17f84d23cbed90010df103ce59af580fff451dbf90b624b78241fc741cfe3bc', '\x01cdff3eff63d8f1216e899c79472056c632f1d9ac8c4510b5bac7a76553fd93b5e1f9a7a8', NULL, NULL, 1798121770446110000, '\x7c47889ad313cbd8', '\x012c4ef87c30cae222625cc42c4b01f8fb54c3dde234e859528e7fd93f391d9b42e3fda55912bb639cce74110619169eb2083c969d2fabe68ceaff07ab', NULL, 1798121770446110000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x6fbd198ca8447eba4f8e0513b795fae98f022d977554917c88f34365911b4ea3', '\x019b6f4eafc14fe1d1647bb361d138f61e66db8fe8f712f4715f66e0abc7292e9a25c5f7c5', '\x012b44a96cbbc389ec58ebd60b52962e0e9f53a00beb630610b38d9b3003af', NULL, 1798121773448186000, '\x00aa8da8423df1c6', '\x01c766b015846b9e72029389057babae1527aa96f498e73d36710d20d64df8106bfc718e3e578e9e0d9724abefedc6aabb164ddb2d7e8c56312fb817a4', NULL, 1798121773448186000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x5852fb74a5a709c4');
INSERT INTO vcon.tenant_catalog VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x9fab44631450fcd3');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x623d3c05ff8b91573c41740b376bb918', false);
INSERT INTO vcon.tenant_lock VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x6633e7ee0f809a6fab6fbd7dd0d555fd5c8f2077e7792f30e92766a3550fab3f', '\x01b103cc760d16dc22a63e432b556169f5f154d844ed31b0eaa1e77d8000fbd28afd569ac6798e6edd151a5f6e', 1798121783540198000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x21ebf7fefc4d9e76c03d1ec1510ff643', '\x01551ad2285e47022a3cbf7298c593edf0bbddbb9aa1239113e13e2ce2737221027dfa633363b942c3b024', NULL, NULL, 1798121778542469631, NULL);
INSERT INTO vcon.user_account VALUES ('\x8351faacc88eb8c151eb64027d03a0f6', '\x01bc5bda7ff02325b1f0245120184b210bbe4751edf761061bc805a353bc47dfebfe7293b70a75b7515cd16f', '\x92305a67292df008227d7bb7949836ffc024339f693e854e88693915f2c6cfe7', '\x018b76eae4d0ea3f874e36c61a94f172d5a3fa3e79ecd883aa99a913ba8de3035d3cc7cc8bd5046f0eee90b34978bae828df3c02ae4e4375c9b91d4fefc1a60a', 1798121779486563860, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xc60542b63fa0e8346e7db535f74a39f790079569ffea3cbc0201790df1cb763a', '\x01b9c4caa7d53efe96593ce8eb20843af322128977e1be995c02846d491fcbf13afb45a4e66d26d61c70492612', '\x7e82f87f432ea18b193c490d8769d5f9', NULL, 0, 1798121783137208000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x3c4419ed534bc9c9cbfafd5b8fb73f340e77e4bd08c2fbc94564b20326aa1d70', '\x019b09275bfa06c5b6d290ac501754565e47fa7904f4eacfa87f7ce7ea34c035017f7f7248a16e426750508fb7', '\x8abc399385618f8a3d3b01a3617573e8', NULL, 0, 1798121783163988000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x24c7a9eb4a94fd7338bb16db34ce3fb29530dfea7b1faa5a8f22a9215b720860', '\x01e55c4ccb7c720e08622daf32cb84c64708b409c0bb3d85960552275a451c2ba69023c7007be246e1a89fb138', '\xe1e33161bbb5d0a4cf3fda0259b24edf', NULL, 0, 1798121783188084000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x74c60de58a121056a1c4055017020491f3977058d8f7fbe522a545abebc1b800', '\x019617e35a8c1510f7fac580a4d34f6c34a10aa8991cefbdcb2769378cf26fd666802a12a7d2923d880cbd3fdb', '\x7f56ccc68ef00ef20fd855b1ee4a76e9', NULL, 0, 1798121783212224000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x81d784344287b4e0778ae1765f4aeb1b4d954bf96d38387598dd32656522f575', '\x0168ae7efcf16559dcab6aceab07087b2c742b9cbd965f0883ffd99c53b9e624c976f1051a35bce74d6725cb6e', '\x8c76ce9eb5b40736e94d7a12c6b261c1', NULL, 0, 1798121782969875000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x03707d3e0132846bdf3117b85e2eadbd10bad48cc63936bff53d4200816a4698', '\x0105e37ba6eb2ba53f2e06f09e8d0d3dd7ffe5aa54e85b2866b39f45e80b65378e3a1894f108256e5e2f02a29c', '\x86f6bbeb738f95b03da382119aca4a95', NULL, 0, 1798121782995401000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x0bde472a9829ac198eff9700ab5561e98155ccb38b7d2edacf3515383906406a', '\x01f048aeed6e3564c63ac9753a4276f1280286110085c53655a025d5e02e02a36cd90d5c6b798afc18e59d1bdf', NULL, 1798121783266512552, 0, 1798121783029794000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xa2f449d6b5a09a0512d0dfa38106b9689ff11fc96e2fe6cc39933e1b7518bffe', '\x01ada290e3a2e66cdf1cbe8a25c34db389fea23aee28b89c0afa51d225efea66c2fd081d770a19e9e27634d868', NULL, 1798121783275843455, 0, 1798121783065712000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x98a92fb664b1ef7f2397c7a828997581326d3c6f769ea7dceb17fdb4ed200a72', '\x01421f3eb91fc1e9f6bb7b4e5aab22a11644993360f96e264f9ec1740c6e2629f2f5ba9a5fe850c8567bba732b', '\x410d8854d15fc340eb2fe1345f5a0bb4', NULL, 0, 1798121788241149000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x5d60f737f7e6dabaa5511fd60273a7a389a6b1f97491cde9140aa7020ee75c96', '\x016089cddd55100c5f659103a3ac3cd88f396f7f1a43542dcc883a6e798b32f71143e66e7e9ca4a4a9f5bd7281', NULL, 1798121783291629605, 1, 1798121783096794000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xf51b7b31d9cd55481374bde325948320f46db0732d8da77e83d67aefa6a5cd1b', '\x012ead879beab83d02b9ed01dfbfcee7aea990838565185716ebf848be9ac2a74bcebaf0249f3e326ea02b8173', '\xed13e947633c0b669b3265de4a7b1286', NULL, 1, 1798121783116856000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x44c206b5bd54a313182661b750cd03fefc5dbefae5b88cdefe99610d757249d7', '\x0150e822fbef0c6b2cec981be6a4e6fb3a05f6241e3ada5a525a6faaaa7fb0efcf62ff802a5ebb1a0be2246214', NULL, 1798121783605838623, 1, 1798121783370290000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xdbb2a9caf480b3516ddb6140bfae33b4e21be2b878e2cab0d103f1c2f21b692f', '\x018f5a15c377959612bc53cc04dd362e37b5be2750a15ce9faacc620e72c13fad579cd429868bc12ce3668fa29', '\x996dc135545309a2b37c7f8f5fc4370b', NULL, 0, 1798121783410599000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x8773b7ab3f9f8a9287ca665dec69d48dc2663cf504ee35f1a3f342814f3e81b6', '\x019562689b849334fadee6e31f1259b5aeeb5d5c550f66c9e6b806987843a86f2818d11221022ce0321fb48ebd', '\x8413b66bfa9119b9cac1e1a23bcfd736', NULL, 0, 1798121783428502000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x46a980d9bdb9c522d6a90502e82999cdf56814a71ea0cbf1b7e424c08cbbb355', '\x01bef09c764c4ef4cfef880f8a299f3a43fb1efdd4cc184bb1db4841236d4ad19d90cbfd6a25174a82e987a9b4', '\x2281388179228727b5840ad203ce7fa4', NULL, 0, 1798121783448585000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x2bd8716e75833681dcf21427d86ec0255205ca16d786ab1964eecd6a35361043', '\x01263b53ab0f3c3b0164ff3de34171ef1d9a1d3ef69b69551d89eccd4c1442f9a95407fda626215849c0a922f2', '\x809caae4a38bd1e3f82b108899dfa5f8', NULL, 0, 1798121783471243000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x62c87c050a731cde1339ff0049083cffb010eeed4be5baaafbcd10856cf132ca', '\x015ce9aabd870382d8a22360bb9caa08f86da951dcf3ad416d7feb352da21e1c3273763b06be34d50d9be91e3e', '\x6f905a118a5720a36cf14ca811ab4fe4', NULL, 0, 1798121783488094000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x4ee2a90563c02b671a1cc0fe21a0111c41117f85e3dd3d155023549fc6bfe162', '\x01d0c7d776fe592eafd02501315039a32b33b3af5957129669940533c48adfd7cc97ecb2dcad40f17e72187027', '\x44136cc1107e9499b56d9cdf79e959c9', NULL, 0, 1798121783509146000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x3de185fc72bb424502d45662a05a9706eb667244d5d89b4df89313cde191256e', '\x010c5508249115201b3c7fd3f088e1c3a283ba7b0705afeb785d357e1a35d14ed60b7a404e9a5ffa5ecb077029', '\x56027b0feb80605483548ea24b22f87e', NULL, 0, 1798121783324562000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xcf0d80fc77eeddd33614eee82c9cd0ce15dde4d6f56e995a56f5df5a0c80ef7a', '\x012caf319dbabb05a37712c3ebe3dca29c3f61841a30fa3153d55d32487062b07e251688c13305f14ed377c872', '\x4e6cd049f461b1b52a90b7a5db0db8c0', NULL, 0, 1798121788262292000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x2a830fe9565ccae92a9602e59b5301d2eb2c47244ed69116d26c839854dc89b7', '\x015e6a72dcff303da31ee7e4b27571e6976107768de4adee68b384ff7b33e886dcf09201f148b16f55ec40ff27', '\xcd0f04cac6f374c78979f8da53189526', NULL, 1, 1798121783390999000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x31aa4345883543658764f80c849e9fdb414a92a8cc5e657b03f5e409406e708e', '\x01a952cff1ac6a24c81cb035abb868c5176c98e177f80befe94754ee46f154dd5d9cc426aa51b59c17855f7d47', '\xa0d9e70f79899f8118498454624f0d19', NULL, 0, 1798121788280411000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x670a4c3737a1a6b648ba5a7f67cdbe145e3c0ebaf3410858c7725be2793f9864', '\x01c011cf0768a72972cf3d73cd98813ddb83b33f65c7dc61adfa9433974b72ac9ac7b879a3e8f592771026620c', '\xee9399d389c9d00b91b20f6be6bb38a7', NULL, 0, 1798121788297695000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xdd3489e427542aff92a3635af298b93d', '\x44c206b5bd54a313182661b750cd03fefc5dbefae5b88cdefe99610d757249d7', '\x015b13aefb77c05c6c821ddf33a665d604569c7936d1b138d478c34b65d05bacfdbfe1da77', '\x01bfa0d198e2996f6a87d1518043aae75bc8a77e1324210bc30296e45d94', '\x0108873822d0296cac722aa4576e3c3c6788e1a936336f70adf993d9a5daa8421b4813fca1', 1798121783370290000, 1798121783605838623, '\x00aa8da8423df1c6', '\x01e895ea2c32fce08349e1837b10c26f9896b4c68fb4478ae24089b0f2038a61177bb53e071ee8d1ffbedce4fb74cd80728a91d306e92a845f6a838560', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xbc4d76f28f6348ffca016fb500f089fc', '\x2a830fe9565ccae92a9602e59b5301d2eb2c47244ed69116d26c839854dc89b7', '\x0113c21bb6739575baf657ccbc9efb7838f949a97c21b74182d1dc8dd05580b455721dff04', '\x01e0e2623cee71853a82c598649c0e61d43faff792d135307a8064de8eb0', '\x0196b0b021251d57f22a4b490ee7b95211896f382513771381a5940fe16520caf7e7ff231e', 1798121783390999000, 1798121783636584000, '\x00aa8da8423df1c6', '\x01657ec8c19d6f09b34de52925757a1ed2aa703db57950ec45fc59d7c0a54e0b52940215972bf9ae167dd3ae60f502a58fdc9b12e011adc7e42ac7244b', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x996dc135545309a2b37c7f8f5fc4370b', '\xdbb2a9caf480b3516ddb6140bfae33b4e21be2b878e2cab0d103f1c2f21b692f', '\x01bd848f5ae571a5f3ee45819ff6481c6dfacaedcfeb851ed3f74c87c6f4b4b9664e0ef1fb', '\x01785d23f6248aeec64a725a668cbb62faf030ec1fe9cca64e813769d186', '\x01c5ac1d1dfd016a8abf8b6f5d684eab6ef0b57ebb65f9f2518fbb8b8ec846620e09309b1d', 1798121783410599000, NULL, '\x00aa8da8423df1c6', '\x01860be5f819132614b7572ceeac11bdf9becde79ebcbfdc4f931e40ba3ef2a2ccc4b41da5f82a520294271469c65406d0789c3047a26277932bc804e3', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x8413b66bfa9119b9cac1e1a23bcfd736', '\x8773b7ab3f9f8a9287ca665dec69d48dc2663cf504ee35f1a3f342814f3e81b6', '\x01413cb38b7263e38ba73b769180cfc23d240182e6b18556a5e203b1997a69c3747b96ee04', '\x01267ad64f0dfcacd6a0bae688275f926454ad26c0b4cb68f0faa1414996', '\x013706b5b955a3608d29991239b84adb470edf189d22dd4411e27a864adeb52d1ac22bcbc5', 1798121783428502000, NULL, '\x00aa8da8423df1c6', '\x01dfbd8074296ac682753cf112578c460cbd1d1506dadeec485d478d00ede921f2fd7a9d510486f26cd7cbc64e26ca8d8d67a09f7e6e89f06741b335e8', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x2281388179228727b5840ad203ce7fa4', '\x46a980d9bdb9c522d6a90502e82999cdf56814a71ea0cbf1b7e424c08cbbb355', '\x0140a61b8ff8f057808f5a78fd6f6b59f28ab77b612b733eac5ae623409efb547bac4385f8', '\x017c27d0a151c7fb6a26208731195ad554ae5b0771e4ca083f9dd98bf12b', '\x01cd296c0692af22ea2a92a334fe12730f64ab7db03e8e68b62f77383c4c975d12feb2c69a', 1798121783448585000, NULL, '\x00aa8da8423df1c6', '\x011002dee14c8de17aa70c619f58bd1c0b89abf26e793497b886d55280f65fa7a45d88083d4fbe64bc42a6fb40d91fedb7a6ba85242f51ee551e1ade21', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x419d87375fdc5e8d831b4fde6dfaea28', '\x81d784344287b4e0778ae1765f4aeb1b4d954bf96d38387598dd32656522f575', '\x01075f00aed66382f9b104846f218a64f4350627a1a89f9ab0ffe511704572f3eb6bf39f87', '\x0154e78cab00b3de64481ea6a38462c4adf25693f0dde9ca46c5193e4041', '\x01b4bf1c84b03ae971084b6afe2e1c29476dba3d79116d7c4e1c4cbba107bf3e8b85f7665c', 1798121782969875000, 1798121783236141000, '\x7c47889ad313cbd8', '\x01613850e7a2afa6b10b7c987fd70e535c274096b3d39aabdd503577fa5e8b50e225b3e5bad018f9f67800c40aca2bd53a08111230190a93d8f7e23846', '\xecb672b3179dbab1edd34414f5b008d4', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x5d89c79c656073cb92daae4ce83cea60', '\x03707d3e0132846bdf3117b85e2eadbd10bad48cc63936bff53d4200816a4698', '\x011bed9de3969488ff4fccfa860c051bda68d5699b1dcc50a4a4ce8e862b847f3a0011d6c5', '\x014de54ad2855f14dfff3e880123d4cc402c6ff623a53a01206922b8ce0e', '\x010d00466d4756a0d56d076dcbec0c5c9e05d8e6854a54af7234b872a0943c254fd7b72da7', 1798121782995401000, 1798121783256956000, '\x7c47889ad313cbd8', '\x0193dd64e0ac6516cbf1c70978dcb5450cc2dc2377ef2cbbd3ebf99f9cc2bc4b50b3ed0d390663e3aab3408ab2741151512c641bdd7e24c09df315653d', '\xecb672b3179dbab1edd34414f5b008d4', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xbcdbfffa7e8feb70123d8cb5f7c9ffc6', '\x0bde472a9829ac198eff9700ab5561e98155ccb38b7d2edacf3515383906406a', '\x01f0e6c00ffe00be388ef9688b664ae077591beb76eabe1546fce252236f90495281fa7e88', '\x01561466eb96d8136e647b9fd87480741f2ceb9bf27c33add587908778a9', '\x010aab7da1ad80e6c288f0020ae424eaefd61770415c43414572acc647427d0538f8ca8a64', 1798121783029794000, 1798121783266512552, '\x7c47889ad313cbd8', '\x016107e714f54f1a53a4e21c530d984aa7e02dc355e17d442f14304bbe7fcd455a66a58c62eeecbd47ed114995a59375a4283ab83c50f406c2cce62817', '\xecb672b3179dbab1edd34414f5b008d4', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x85d2263bbc1fba6e0918b79d4c549abf', '\xa2f449d6b5a09a0512d0dfa38106b9689ff11fc96e2fe6cc39933e1b7518bffe', '\x01b5b9861338bc294c84494a987b44b30a67e204009a9322d4537291b72c6194cfa29b5e3c', '\x01426d57e02fd3286a859d838366a3b492ce989c765f2fc72c5facf449a1', '\x019ef850e4ab348675a8e06f6d922d16276ed33466b5e3f2ccfc0c4f83ccdd0ee4bbd8cf79', 1798121783065712000, 1798121783275843455, '\x7c47889ad313cbd8', '\x01fd9c86ff73c6b3d582383e685093fcba639cfe5183a0351e79b100e17800bd7e91447ca211495fa7858acb53f796e83ca57ed071818bac51724e89ee', '\xecb672b3179dbab1edd34414f5b008d4', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x809caae4a38bd1e3f82b108899dfa5f8', '\x2bd8716e75833681dcf21427d86ec0255205ca16d786ab1964eecd6a35361043', '\x01cb79f793bc379c2aef2411d523ac2715e696cc94479c974c2e40bd8b6e140cb388d2a33a', '\x01ff5266c7bc5800272dceddb2874066ec20735ee047e429af30e43e0ff6', '\x016ccfaeb5320d3894276fa9b75b6c1711ab21fc4021c3fc9e1a55e7488e962be5bd8c1c7d', 1798121783471243000, NULL, '\x00aa8da8423df1c6', '\x015d3c4090d5942f7077b1e63f2743cfccb0f754b2933243984e0ce91bfee1c55454c2e0b7e3da339dc3da806fe6fe22aa29e5f0d5e62f9554c08737a7', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x6f905a118a5720a36cf14ca811ab4fe4', '\x62c87c050a731cde1339ff0049083cffb010eeed4be5baaafbcd10856cf132ca', '\x01ed424a20a9f1fe1021330c39d99d502d8130132956e4a47293d58c91a9fbe251271ce85d', '\x01fbec53b656e757a80ca483270789aab4162550adbd99d8d0784be58a29', '\x0172ad0229b8f6b6cd395c0c3d14df39a8bea8d5c012f6542a2548a39a3bc52668ae0a80e4', 1798121783488094000, NULL, '\x00aa8da8423df1c6', '\x01f408b56b0bf34db8def966efb63922df3dc078fea7e7817d5b0f15a84a97bad3fb5e1fb1f9250ea268caec3bd4544227f77f469f41c111447aea800d', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x44136cc1107e9499b56d9cdf79e959c9', '\x4ee2a90563c02b671a1cc0fe21a0111c41117f85e3dd3d155023549fc6bfe162', '\x0112e276f3bb309cfeed839bd5472cf6f3fe507588eb65cc2c7ef41d05be49ae4d25273a00', '\x013c2238eb8c4a3f1cdc635b09c7e8e67eab03f82a09dad37b3e7db19c88', '\x01c9e2423706586e1bb6d0fadaffc48f914792d268d350ec072e5ad01a9a50cbcad80f8c99', 1798121783509146000, NULL, '\x00aa8da8423df1c6', '\x0153d79b970b7a718f4bd83b7ee041bd7da19e647e745d482e4428beabb28deb2dc7be2888399286361e6aec1be7632670f158d4af1e5929c0b48c44c8', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\x56027b0feb80605483548ea24b22f87e', '\x3de185fc72bb424502d45662a05a9706eb667244d5d89b4df89313cde191256e', '\x01da1330336776c8aaca2d4d2c443af09b9364a44704b5500f24d30009f41e95f8fb7d188d', '\x01cb0a3bdf20c836b1cde896164cfc6319421698cf3345b4e1ca8ca20cab', '\x01ffdbcff73f5f684a8e5fd01a5f79eb2fe78a3aa2d8d8ea772977d5a1f7e497a9cf8689fe', 1798121783529608000, NULL, '\x00aa8da8423df1c6', '\x0118c5cf008821333678b653f5a2580eec63d24da0a744fc4a6f0395b36b4bd96b27938561493f41ab0bbb12f0af0a32e3a2ea2418fd32ae87f65a64b8', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xcd0f04cac6f374c78979f8da53189526', '\x2a830fe9565ccae92a9602e59b5301d2eb2c47244ed69116d26c839854dc89b7', '\x011a9e7f5f0cd4586ce2e4035e9a05ea056b2ce84a3d09fc0c188457ad0d65531170f48348', '\x01e3558fd76554ae2edcf90383be9e02c88743fa3572400bdc895d2346c4', '\x01f34ef2aca70f17d816926777e896b7e845d70ce77facb94692c8501359b52644dd006d7d', 1798121783636584000, NULL, '\x00aa8da8423df1c6', '\x014afd9f6e3ea5fdfe7064aaf0e75a9bef5e5ad2b8e7ee1de925fbbef480cb419786646b118f6c667f76b92c69ab0764e33da4b6f986d2cf6648ef65a2', '\x2a9cae54e0a4985d8cf5be44cbea18bf', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xd80f31c5242af108dd98dced3b6b2ac0', '\x5d60f737f7e6dabaa5511fd60273a7a389a6b1f97491cde9140aa7020ee75c96', '\x0133ff1cd613815c21af5ce066e5d39f05808e162dacef0092138ee362030e23d3e0731516', '\x0179f41412bdd7f23c39ee9521383bf452b4896b4edb16d43b84c8b49709', '\x0182f39919bd6cb53d2225d4b8f8478484f69bb13c94b398c9eb29cc6508fd84391d104b0a', 1798121783096794000, 1798121783291629605, '\x7c47889ad313cbd8', '\x01c41516214a7363aff2fce6f892801339a755fe18340bbb9af8786f42c8b36bfa885c12e79d557dc649d876bfdeb8b9fb45a422ad3891da4b36a46cb2', '\xecb672b3179dbab1edd34414f5b008d4', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xed13e947633c0b669b3265de4a7b1286', '\xf51b7b31d9cd55481374bde325948320f46db0732d8da77e83d67aefa6a5cd1b', '\x015ed4ac07e64fc67747baf78b76d962b9d95d9980f7ac74ce2be3635e569c3491a1d8e93c', '\x0183f6a074f39e889153f46b1ff927d95c0913311fd78b91d1fdb792d08b', '\x01c5d130c9c3651863a16b8fb761782254a5243bc14e6bff79c90129a249cfc96f0bf93b01', 1798121783116856000, NULL, '\x7c47889ad313cbd8', '\x01765f773bcae2ebbfe05e048253f809353ac6fa583d7353be0bdaf9e05a7a3c4248182b3a8af5dc27d75a557116ee755b2b0e2c2af2447667439c6c2f', '\xecb672b3179dbab1edd34414f5b008d4', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x7e82f87f432ea18b193c490d8769d5f9', '\xc60542b63fa0e8346e7db535f74a39f790079569ffea3cbc0201790df1cb763a', '\x012b8960515d02d84cd044c9862466a63d0796cc943d35aa2e89c5964fc074f78909b235d6', '\x01ac3a8c1646f4db01e0defc0c23c5049372c87b83d927c090db3a08b366', '\x01633689758fdb200430b1eebc417cfd47c3363610f96760f107096be927b961fa0ed88a94', 1798121783137208000, NULL, '\x7c47889ad313cbd8', '\x01dc9c6122b37e071e57282f9fb19ab11aedd5face370f22a1b89ddf9c2ff368a267b8a412d219c31e01ebb9b15f709141dff6cbaff3c13e32c04d7ff3', '\xecb672b3179dbab1edd34414f5b008d4', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x8abc399385618f8a3d3b01a3617573e8', '\x3c4419ed534bc9c9cbfafd5b8fb73f340e77e4bd08c2fbc94564b20326aa1d70', '\x014afb24464185b3c8aee85feaa8987867c18cea675c129c30ad9efa580b225ea31e1476c5', '\x017b80368916e8c00ee4d254863ed9ea28818aa1bd5ce6e1815d44474e8a', '\x019e6e7ff64a8ec33050c0e05232e3e88bd3668b43f4c38512e7b57625c45082da81995eec', 1798121783163988000, NULL, '\x7c47889ad313cbd8', '\x01119aef4ea14408f3b076f0fa7447539b56e7f2d7cf69f7f820b53b501c30baeb92488becd4a5ff9364641eaf397587dcdc0798d2f31409ea03acc847', '\xecb672b3179dbab1edd34414f5b008d4', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\xe1e33161bbb5d0a4cf3fda0259b24edf', '\x24c7a9eb4a94fd7338bb16db34ce3fb29530dfea7b1faa5a8f22a9215b720860', '\x013cef8538316912e5721631184d5a84e4ac58ad9f8c5ba3a536edc96a3fc762cc443d0e76', '\x01228dceaecd318545b244f326d79598c30866e71d5734c6806ca1019abd', '\x01b5bd30efd9c4797c76119bfd6af2466d31343f21d11dd2c2fb5f8ea70982f3f7ee738b6d', 1798121783188084000, NULL, '\x7c47889ad313cbd8', '\x0197ec7c98d5cec8171522a711475e69c7624a0736de6e3e2d62d8ccece1b690a8d55494462d1fc278cc2f5f9e9c6c3bc992b5687d22b5a1ffd37b057d', '\xecb672b3179dbab1edd34414f5b008d4', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x7f56ccc68ef00ef20fd855b1ee4a76e9', '\x74c60de58a121056a1c4055017020491f3977058d8f7fbe522a545abebc1b800', '\x01ff50af249f1c16fbafe03b1417f7b0b0eccd688518fddf32c89492ca0faa9971b0ef8ed3', '\x01eb0f8f5d9298cf0f06112b2460edcd8f7e7ed088d414f3dfe861ac7ef7', '\x01a31f3f793e91fa806d7cbcbcb7aea55072439bc1d663377cbb6d5e605c2a510f880a5acc', 1798121783212224000, NULL, '\x7c47889ad313cbd8', '\x014abf6dfdafb2eb4dbc507a12253586056e2e5ec4bd0051599d55855f5310295ab478f479c637b830d3cc58f138bc5dc82ca30a4342644474020ed9ef', '\xecb672b3179dbab1edd34414f5b008d4', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x8c76ce9eb5b40736e94d7a12c6b261c1', '\x81d784344287b4e0778ae1765f4aeb1b4d954bf96d38387598dd32656522f575', '\x01211f89f4ef301639d1bf852dcfb8983bda9b92b692bba4cea40d08a720ee949ccbb5499f', '\x01d042c0ecdf081a6eb26fd3afc3ebbe992a620b4280bb8fa6aa211cf030', '\x01e7b79e1d4a615d4e3ae08d34b1bc134c254a9a193478910f269a3b6dcd9e2efe96e21f79', 1798121783236141000, NULL, '\x7c47889ad313cbd8', '\x01fd5c2010a10ab448c6830be4a830ebc1d821cf560e926c66c69fefad60386252fbb8395e9bd32ee34fc4274b9f386d8118cfb928a5ee8bb36cabcb9a', '\xecb672b3179dbab1edd34414f5b008d4', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x86f6bbeb738f95b03da382119aca4a95', '\x03707d3e0132846bdf3117b85e2eadbd10bad48cc63936bff53d4200816a4698', '\x0121f2b00e317c46a6682d32d16d0bfaf4abd39880939ecb93a8b4bf52ad6f58d3ad13eda9', '\x0103be420ebdb89fa2637d841e5d6aaecdb4a664be42d05bafa465395bbf', '\x01554d122ab91619d1c6aeb178da883c9bc1b4e5c582fd658799927b3fcb21cb6f64df20ca', 1798121783256956000, NULL, '\x7c47889ad313cbd8', '\x0162683af8ef226fdcc99f5da6cee0f8b00aa884bd68c722d5273c6faa9d1e1034a802fb0a345e5400121fd495aeafa0544d26555a2e4e7c95fc2c03da', '\xecb672b3179dbab1edd34414f5b008d4', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x410d8854d15fc340eb2fe1345f5a0bb4', '\x98a92fb664b1ef7f2397c7a828997581326d3c6f769ea7dceb17fdb4ed200a72', '\x01eac4bc639c7686fae911310fa96aea94a05cb42079bc181ba17f7f54c8525cc395c80433', '\x01ccb3083f29a788947f6a52781cb4ff8ee1e3c2881201bda789fbcf6fe9', '\x01c2f63891e7efee1466f84c572f08d7666d79bd42576bbc7d6f4e29fb27d65618c397f5fa', 1798121788241149000, NULL, '\x7c47889ad313cbd8', '\x01f555b47ff70a0ca97aaeed7c1571ec31889509798bc1e885e4b819533dbd966a6920da628fff29e390ba2c3735260ef0eedb22c51d600f1c091479a6', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x623d3c05ff8b91573c41740b376bb918', '\x4e6cd049f461b1b52a90b7a5db0db8c0', '\xcf0d80fc77eeddd33614eee82c9cd0ce15dde4d6f56e995a56f5df5a0c80ef7a', '\x0193fe5d9dfd9fcc6c6205eda10a4e9406e34ab6a5ef4fd3a95f6ce53fcf4706689d8c2970', '\x0120b3d529341a52a1a271b47e997adedc70f0c384e6c4893d68fabf1c22', '\x017d1545586c2e155ad165b94a3c004f8515f43b52444316fb6ea712569db0d1f5bacb44a3', 1798121788262292000, NULL, '\x7c47889ad313cbd8', '\x012dc1f200fa1c011904782909ff52f268247ee845d47b5f6347a092b35580adb7f7e3e94fb7fa73d9ad832c7479ba717ee6cd17a165b74cf3bbaa0cb0', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xa0d9e70f79899f8118498454624f0d19', '\x31aa4345883543658764f80c849e9fdb414a92a8cc5e657b03f5e409406e708e', '\x01776e4f2a6cd25083e48697f3a5537f834ca53778b24c01dc7242f571ae29558230a66ed2', '\x0155382f0ed5287f91ea1b316c0ae95c923347cd96c5a83f90417c7eb0cf', '\x018a6b261ab1ad470971163c584996bb2f7b183caabb6073bd6ced6ae766eedf6a3868414a', 1798121788280411000, NULL, '\x00aa8da8423df1c6', '\x01563dc40bc6d58038a9cc7aedc6a96bfff372325c38fd5348b8f11e582e8391859ce8dac24784f6eb3a722bd6fa24b33762917679fa794af0349ffc7f', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x3e9925d354e4097572ddda1b22bc9a71', '\xee9399d389c9d00b91b20f6be6bb38a7', '\x670a4c3737a1a6b648ba5a7f67cdbe145e3c0ebaf3410858c7725be2793f9864', '\x017d67d82722115a0ae3f3e47d759a736ba66edb11edd16ef5bf453559172e712c5ce80571', '\x01e82fcd2995944c16329c6a194ab07a76fcfe1f42e684ecd48334fab6bf', '\x01ee5b23a6e1342ef923ff1fbdff7fd48e7b25d8f8ded5e48ca993c5a972cbff4c907e97b3', 1798121788297695000, NULL, '\x00aa8da8423df1c6', '\x0137a464d6b8ea8ec39b1935e50d4bfcd5d29b456ce9a2df6dedef95effd41b5a66041591c7d01c72d91c62c00dbd7d5dd7601f97e36b0c16f4b4db38d', NULL, NULL, NULL, 56);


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


