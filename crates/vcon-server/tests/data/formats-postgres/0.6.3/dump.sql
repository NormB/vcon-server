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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-22T18:37:54.829039Z', 'cli', 'tenant_create', '\x6164571165d5910f46b3fddf5f3704ef20d5ffde568491c58391dca60558151f', '\x013dba452db4e31f45204d7399a17e000357581f2c25347047fb552718cc2f9a24a3448ff7dac79d4b97f930b2e40a6d8b748d69ecce3cfc2be0132d08', NULL, 201, 1, false, '\xd86514e479ea92ff', 0, '\x3bad70858173b62b2b84e2718abc33d14652d7f39a765b05d01f9ef90e5cac76', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-22T18:37:56.818715Z', 'cli', 'key_create', '\x79e89a1e5f6023b4578a72d7755a70a52b4f6e92275ddde2acd28c090d99d027', '\x0167975d262cb176b5abb9317aac2f30d288c1f208ce96b09e8cac11460affc360f73bb3aa06c53e7db2530f48', NULL, 201, 1, false, '\xd86514e479ea92ff', 1, '\x5d515ca552fd9fbf503f551a24219c8f9f2a9def125edd3743264722819b6b2d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-22T18:37:58.810171Z', 'cli', 'key_create', '\x908765d7bfab4fc884b1c4f962d0d7cfc7924b62e8ee0aa1180d7de87d18f5cd', '\x01f988a86b2c14c2364c1909b95b6929346f9f0f32a586f4a9f9a5c38b1bde0dfc35a7a38c79ba26e4182b96bb', NULL, 201, 1, false, '\xd86514e479ea92ff', 2, '\xf77d8170474b8f114c6a5b85d29fddfaa76cfdc2349e694b62729f5e0908baee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-22T18:38:00.889197Z', 'cli', 'tenant_create', '\xcb774246b191a0b13a6e6140d739f6c27d17e3812dbb76ddfff961c92c97cbe8', '\x01e979b4e62daab9f1acc1b9ad2744d4ca55822a2576e471f8444c90f5158a5e42d0cc52dc3f5db7c7785dd8bd75c87bb136e9b533e008c99978cc93de', NULL, 201, 1, false, '\xd86514e479ea92ff', 3, '\x5f10b1f2fed415616d2c8c70336f29c9deeb2c65b7c8c1382d62a65db05117fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-22T18:38:02.739277Z', 'cli', 'key_create', '\x8affd3c289274131d8c889df200c3a70f8b103a554eaf589862e5bcbcdb1e5b5', '\x01d464895df5573479eda54a4d0162d5a6d4c23e37598617d7e364256cdb62b68e7758c1910eb978045f90529a', NULL, 201, 1, false, '\xd86514e479ea92ff', 4, '\xf640380d45a63088b7f3278a00a777f86a8f47598ede51a7a33b10ed20fc2072', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-22T18:38:04.620645Z', 'cli', 'key_create', '\x3f5de6189971e8cf672dcf2d7dcac47f2e9c55dd981ea3ea694ae1b3ae8c2181', '\x01f5837af3c1168a6e1e3b26777a6e030160e0c4ed3840c102192c33e0c711f048ca5ed1b20ea0f422753b77b1', NULL, 201, 1, false, '\xd86514e479ea92ff', 5, '\xe839ba0754d789a5384aad5cc057238eee9c705bebcc879eea1a0e500834655b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-22T18:38:06.634536Z', 'cli', 'key_create', '\x72c429dc9ab1d5c571d6d0174f3a17cbc741c7681981218fa249ee32c0803c57', '\x01154599db6169c3eb83c74e9904393f2032d903663899472dd9afbf5087c6fb2ba3eb36d6e4ea3382b8a92fa7', NULL, 201, 1, false, '\xd86514e479ea92ff', 6, '\x9677f4883f16424a8212c16a02eee57869c90bc89b6798456eedaf5752a47a82', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-22T18:38:09.379456Z', 'cli', 'user_add', '\xb001ccd5ac24df3b14051b5fa992e671d0a5dab43d81958740434744ac16935a', '\x01f58ab07e0c92a66bac201bc080348adde10e722cf8c045ca32aec0c664ee48a0f081f5c42a84a4ac05a672cffb83e63dfcc75d8dafa88e3a64e3774f', NULL, 201, 1, false, '\xd86514e479ea92ff', 7, '\xdde69229f373ecde01535ab633ff25002937ed9eebe1dacb5fb2343422822a0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-22T18:38:10.925603Z', 'cli', 'user_add', '\x1e34be19b8917294bdb4da918a376f1e92e289c6271a0a272d26d0d61ae74ae3', '\x0137501db249e78b59f3299adcfd562d281345bc531b46be17c6fb2d3dd759b549edb0e8b4fe3bee86e858080d1e15caf40e405faa77ad967e05f7c6b5', NULL, 201, 1, false, '\xd86514e479ea92ff', 8, '\xf9cef06798d99a65252995cc782cff7b720bb19ffc65d4596bd63cc4467e2a5e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-22T18:38:12.351797Z', 'cli', 'membership_grant', '\x184f97662b8e5bd8f7c5b853028b3e176c1c0c9114ed2ee50dfaccac92f0ca94', '\x018437a8d3bc9e6ed49c3aaedd70e3b456ad6bf23c97cd710758291e1e26672d87c37b779ed328e01ec77640794da55c03fdd569fcbf29ca9c78e53c12fb9c1883d21ae5fadf55b88b7dd9f8c107d023a5f7f0bba863ebe9828db4369866c78afe5fef538b', NULL, 200, 1, false, '\xd86514e479ea92ff', 9, '\xd907af3d98ee3d5568115442b6e7a2ee49c5e5bbddcd071de22254491ee7e543', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-22T18:38:14.043225Z', 'cli', 'membership_grant', '\x6e86b75b43e8b5d65c55b09763a0d6995f12cbf4a54fca7ded9da94bfed3342d', '\x0137dee4d9055b3fd847e261c3ef39468322d98fccbe8c844b1b9f88d6a85ca5183d827705719d36903cba3ffad20034719fe60fbf8da28d689461fae0a6929a174e0fd376b9e758aa55e170930e1706c6bc7c824d9d1be8eb04c14726340d49c2f4fe2a7bbd', NULL, 200, 1, false, '\xd86514e479ea92ff', 10, '\xbcfcf19549c8af3da160900835369312c42c6c16145514e6b3a4d54512736df1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-22T18:38:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xd86514e479ea92ff', 11, '\x694cc8e2c1a0985ec33b5331d66bac5a13e0c675ba057e39b0c4505ca1992250', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xd86514e479ea92ff', 1, '\x016c7fed540abffab0e55c373ef02f40b1494ff1f92655f06cd1a4e40a401bd0b10c35230febfe05ff45be819747b3a00791a244869ebd7b8347cf604e');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xc3f28df6e9f551df', '\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x419aece63712de9229fa1e6cde5c7faf46717651a960d168cc4e7244721aeb30', '\x01b7457941021f8dc1841833c6230a9bd54d651125190341b8fb41981140414545', '\x01e851c8beafe393384bcc06c2cca13aacc650a27f411853bca731833ae03193ce4570804eefa6274354b3fd', 1797964678810171000, NULL, 1805740678000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xa810d96cde5ac75b', '\xae7247b8a912799925e3fbedee3a93ab', '\x190a0056a2e57e4e042a029378bcc408f0288022b7e85dd82a4aaffa35de4243', '\x01839007eb055fd2257829483b4cb8f8e91c703a5bef149dba1f89418e5a643604', '\x01d759d41fd2cf57d9cab7af427ed3704e252e80709a0064873dc2192e71192b6b39c3ebe5b3b1c809c3ef21', 1797964684620645000, NULL, 1805740684000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x46c6edd3159a9b9f', NULL, '\x9605d3c71c1381de6b78187331fbcd35365d3c40d299a006346d2373f0418e62', '\x01f3ebe1972f80e710ba73252a6a3d87e13778544fe9d26503f69a659882b4d73eb1', '\x01ea841320e80da61907e9f708fc816338db9b7027f7fd096b4e66f741f1fc84', 1797964686634536000, NULL, 1805740686000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xcc62c47291c42839', '\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x5690e1c198a81641c66db6987f2b94e6bdff320ee4039e9b0201fdbbf56b37a3', '\x01a380e24ee7025e08017e8bf8a1dfe2110e0a13b53ea6db4830438e9bcd4f32cc375009c88afbb39f18b87a76d982d98758db631a14d4bbc738', '\x01d7e3a2656fdb81bd1a8d1f782b8d90e1aead4cc7cd29f8b1ae60961ac428eee3382103d1507c09339b5a253496', 1797964676818715000, NULL, 1805740676000000000, 1797964680000000000);
INSERT INTO vcon.api_key VALUES ('\xbb572cd7bfcf3ad3', '\xae7247b8a912799925e3fbedee3a93ab', '\xbedaac3636c5e841de3a4bf937674bfc0f2f33a9be6b32dbf84b581018d0dee2', '\x01aa960b93b0ec23512b405f26ace2a3aeb254711c297708a0154a7624c7a21f014eb3fc1e9fc5805e7b7e905085fccd67ab5a2bc10521f94710', '\x0148855119b3929a3556a8bee3ca7573d05c215e6213ec57d3c269c8e0633fd28f409aa251654e90d0eaba6bf33e', 1797964682739277000, NULL, 1805740682000000000, 1797964680000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 2, '2026-12-22T18:37:56.827672Z', 'cli', 'key_create', '\x047f02d12a1883ce8f5e38ed8f53b1d373e1b6af4c0d19a02187758f43272de2', '\x01bc91bdfb7ce3ea5bb598f80a735f0f5b59b712251d4b6c3ca4946efe3ff04c5f41764c1accae06911ef0b9c6', NULL, 201, 1, false, '\xa02657a1b1b77ec4', 0, '\x464525eeda2a4aa811d0c180072f22f980a4283a329a88e70d3985aa3a725fbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 4, '2026-12-22T18:37:58.820312Z', 'cli', 'key_create', '\xbd600d569e0a946f62d727ed3e52c04ad2cb103ff34055fe475f2ae5ab35e36a', '\x01d0befe6178c95d34f64032b8b0fd4351273973c14447535c193b6688f92c6c699d332256a2333fcc03208d3e', NULL, 201, 1, false, '\xa02657a1b1b77ec4', 1, '\xc6f19b15d1af4402099bfb858d1ed12c4f5ef37e68b4503a8063a7bc8c8f860b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 6, '2026-12-22T18:38:02.747362Z', 'cli', 'key_create', '\xb12dfe8f3421cf0da81032a26c808022c9aacab0d236766c053802946cf2877a', '\x01e97d5497497234487a06e104e6a46e90aaa3e07c8b19b5be69546566dc86c37f5b767376ffd783c4bb908151', NULL, 201, 1, false, '\x93450d4e282306a1', 0, '\x285c5277e7dc08e24b586befb72afb003627573ad3ea952aa02304208ff88876', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 8, '2026-12-22T18:38:04.627395Z', 'cli', 'key_create', '\x727ac25c75df55c70dabec398e01fd0f16bc5511132faa792162f5edda77da86', '\x01b8b4637049d32e1e8142070be0a2e5c8ef25dd4d7e8c0f852f925b6b67b3e8f79287dc16ecd727013f93ddc0', NULL, 201, 1, false, '\x93450d4e282306a1', 1, '\x7e2e7926f8ae39bf87801b36a5d57f2e867cd2fbd007fafc16c5a1bc6fac42ca', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 10, '2026-12-22T18:38:12.364694Z', 'cli', 'membership_grant', '\xdf7a03aae2c056e95092112fc69a7f77556214027d4b60082b897f4365883c81', '\x01aa1cfd259e2a20d069f9f0ec4087ebf478d0b35227b739854c7d7cc033bd0134df7a244b307448341ccd054a7854ac5508182382a20ca7ddedbf57a8db75f1bae0989959e7ec0deeffd18ef2af6f3fc0ea5a84cb3c22a5fc1d76346a80197c8535a20251', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 2, '\xebe874a7cccae203ad0e362dc3c54c3f6580b633d42b9af81617dd3452faa78b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 12, '2026-12-22T18:38:14.068163Z', 'cli', 'membership_grant', '\x2a080b4230193994def46f1ec9fcb9e5bbb66b27a5063714883292ecd8e7ec24', '\x01f68ebc42cdbff1c89b5e9f41bcbea3d79aee99fa865725b9b230988b47bb0508940916258eb813b8d70e03bab18465b93e4b3a5b6532015e0df20d3e7c2f66c252f6e1c5143259dbb780ff16ddf826d7bcf8c838b4bf8601f7cc6040181ed76ec81efcb557', NULL, 200, 1, false, '\x93450d4e282306a1', 2, '\x763ea7382a4c6ccd2af2eeb84e145f3d44e7c0e8eb0f8eaa10751e6f137c8a68', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 14, '2026-12-22T18:38:16.292217Z', 'cc62c47291c42839', 'create', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x01af4d20f501ae1bf244625f34cd1f325d110c385f18476ac1f8afd3e55a2bd441b63cf3fc69dde9a69e655969bc0a52f0f164ffa4de38594360100d7fe2711e9d', 'c5d052bee899d24f1fbcccfefe42e792', 201, 1, false, '\xa02657a1b1b77ec4', 3, '\x0d86786baefc4d145a07ba53aa7f8441d9c721a19b86737efc4922d4b3c4a177', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 16, '2026-12-22T18:38:16.313964Z', 'cc62c47291c42839', 'create', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x013dc68fa666e36f8942e93a28f5757ee69ee9e355e63012e325f7736c0a4bb640c14eb36f6b2c7d05ee8896be135632b8cc3a4bbeca973e27264140d4f637f003', '4ba75a8a572920735488238de1554e09', 201, 1, false, '\xa02657a1b1b77ec4', 4, '\x653e48c0a49b75f577824281c48a0c2a589cf9960bf82e6d2a1fe259c58772fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 18, '2026-12-22T18:38:16.332325Z', 'cc62c47291c42839', 'create', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x0183a5932d2e87e4b592e915e7e5983d235cc22dd21f1a827c5cb6cf5b1a3cb4e31f03ba97cb92f118fe2eaed9f73dc8f6a9b71b975023af7442cf20a4b6d75285', 'f6573ab637f0230e2b39449e11e4eb1d', 201, 1, false, '\xa02657a1b1b77ec4', 5, '\xb777d9c3d46fe4f3b15eeb269f02406f876b4d66ef50642361bd5fd00df652fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 20, '2026-12-22T18:38:16.354809Z', 'cc62c47291c42839', 'create', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x01a29425226bddf6e8afa9f0a3527327057431d92bc3274e632d547c0fb5ea0011fa53505853e7bbbbe4533f1b8abcce5935ada12ec2205f9228a17bc814063522', '2334600433610f9ea20b2017640c9b7f', 201, 1, false, '\xa02657a1b1b77ec4', 6, '\xdea40b32bd29c880b1de790aec3141eeeebc76d235bcea917ed05c048b0448c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 22, '2026-12-22T18:38:16.378671Z', 'cc62c47291c42839', 'create', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x01376572a79f37483f9a372df540e4773012c3387d24a1350fff5ec1a2f95df3cd33cb685aeeef7be376d5d606038ab9bcfae0e0258cddba311be159b6dbe3378c', 'ee37d70952f7035a7738d7d9bd9e85d4', 201, 1, false, '\xa02657a1b1b77ec4', 7, '\x87e6ab19b50d929f67c2747cf7e109cf871e8082caaee88d12bb328279107515', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 24, '2026-12-22T18:38:16.401056Z', 'cc62c47291c42839', 'create', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x018b297e24502f64fd3841070d9c052638a376492769d1ee1b8b31f561f97f7283a3b64e6724c7cf52fd72fce023ce507e0176c5468ff4d3862bcfa6e549d2049e', 'd44dc1413ec96456be024f620f324adc', 201, 1, false, '\xa02657a1b1b77ec4', 8, '\x928ad3f7821e6bfd76522b458bd03864eb2d20913edc0d836ebc37a4640a6279', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 26, '2026-12-22T18:38:16.425792Z', 'cc62c47291c42839', 'create', '\x24a71bdf301283ec1f7012835ffefe97d6a30e232e7fc6a582d50817e56d9b0e', '\x018e4691d70d6c2bf4400c1069362ca17b567216a32bcb068e328e771a5b4b20f759d34a11ea58699f0676c986e05cb64a6cd810445d67dd00ca9522c05e8c7e3c', '0d1f90222516da744d5b6ac5d541aba0', 201, 1, false, '\xa02657a1b1b77ec4', 9, '\xb16ce12514e797446a520814bcb1409e696ce3dfa04a6cb11d7244d486e79242', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 28, '2026-12-22T18:38:16.444505Z', 'cc62c47291c42839', 'create', '\xb9e229608b799fa1d14882efdbaf0de1dfcf1c01fd460aa78cb8ebce2526785b', '\x01c959b55c4c82a1a26e2cb9e6769643f6f138caa97c9bc5048efafdfef498351c164d2d43fafc99914bc05407cf8246d6b7ecb30fa6e3565a81e51c75b1b9e6d8', '20e0ee86c60c332bc6f8d1f772dac74e', 201, 1, false, '\xa02657a1b1b77ec4', 10, '\xb4d091eae45148965158285d693cb759cc63f488670dadbe1916fd88a73006da', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 30, '2026-12-22T18:38:16.466012Z', 'cc62c47291c42839', 'create', '\x272ee66d5658a850918b8399ee8961d5f38b380e22f9619a8b1adeb0f2afad38', '\x0191c87f529407022d53111130ae585348467b928932d628c553828a5f1381c9884f2b90ffff3ae39e91cfb9ad605e460b72010a13092ff9ac3dc3278c4be856a7', '609213d20f7439fc52fe5bfd838b7fa2', 201, 1, false, '\xa02657a1b1b77ec4', 11, '\x13533b5ea200c4b1550973d3cfaf4e760e589fd75db4a6cf97fca06a0c7b1c05', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 32, '2026-12-22T18:38:16.486188Z', 'cc62c47291c42839', 'create', '\xa854c0e8c5a914c1b3efaacb0753ffb1374248a102c7c60795eb769a566bdc77', '\x0141071dcf5c887b8187337e756b2653bad7cf56087ec364e1d51aed58429d1500864d51de4b7007cc2ade3f840864c98bd9df7262de4016d18ecac2f9a5b2f0a0', 'd59cbda16a77d2ee7aa3320e61dfe111', 201, 1, false, '\xa02657a1b1b77ec4', 12, '\xeea950229a0a215ddf0001e82725da720dc366ff1c254ac4cda3a067ed839c63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 34, '2026-12-22T18:38:16.509394Z', 'cc62c47291c42839', 'replace', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x013801f045b7469d1582f74543ed2186083c03df44447fbc7cec7064ea43f9f5ceb380ae15593f247b94547b84a8a12315b9eb58a8ebad2d35c9dff684c694d5c9', 'cfd04cbe1dc37f9d8f05ca4240049465', 200, 1, false, '\xa02657a1b1b77ec4', 13, '\x8dc7852575644170999e90eb23b480b42cf4bc6f0bd57b85fad6064dca63615a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 36, '2026-12-22T18:38:16.532623Z', 'cc62c47291c42839', 'replace', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x0166b5ab5c864a17d4fc4e47765514d4ca61e7f07b26060f0707a2091bb1c1ce2955f975f1fddc9e4cec5502e8a9fd75e9c3740a06c95957fb983b3820a1d902a9', 'fddc17219166963b9699a7b9c16fc1f2', 200, 1, false, '\xa02657a1b1b77ec4', 14, '\x493197fd139aa88a2e389b6abe439757fd5e3ba04a8a7166b18a2f7416a08137', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 38, '2026-12-22T18:38:16.543778Z', 'cc62c47291c42839', 'delete', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x0165a8dd40e97f814f2f5cbe6e42634388a0bbd27a7f65fb17b511584279b7a7880a342a72131819e5662352624287d1215c6418aab93b896e79d7202abdb58f2e', NULL, 204, 1, false, '\xa02657a1b1b77ec4', 15, '\x748ef8689e102717a1a7ff6f0642218061ccbe2a76f019b522caeef95a89b3d8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 40, '2026-12-22T18:38:16.558221Z', 'cc62c47291c42839', 'delete', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x01ab2a09c47fe4c6a2e185bf1aad2736c69e8c5a6c90b17b9eb3d03b4854491801135be669ddd8a5fa5356624aa11c1798f461000876d571f3c237871cad5d10e9', NULL, 204, 1, false, '\xa02657a1b1b77ec4', 16, '\x18eeb1e9a74d87a8b373026e9c84c02b98a9c69f186094a71c56e38f541df3ea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 42, '2026-12-22T18:38:16.569607Z', 'cc62c47291c42839', 'hold', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x01db07f7ef5d8637f4e5eeec4a2b4006679855eba5fda7a3fd061c32addde232ed27bbe4bba67ee5169c56c5c435a60c513b46fe3b9baa32e2d5e43e274227f2b2', NULL, 204, 1, false, '\xa02657a1b1b77ec4', 17, '\x7275bfb5505ed1b9143fd83ec22a685c6fa2523d1a7c3b354c8bbd782b40519b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 44, '2026-12-22T18:38:16.579934Z', 'cc62c47291c42839', 'delete', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x0159712c2c9834c5facc27efdce526d7f5bd55a7eafecc7943a374b48a4e950f3c874f47f5e1ab53f2422e6963a90a08014454082709b1c46d5964e80f607d28b8', NULL, 204, 1, false, '\xa02657a1b1b77ec4', 18, '\xa4e1baa2c63d295264148575cef2b24d79276ea3f6d3f1cf3a4c3827b8ba2046', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 46, '2026-12-22T18:38:16.591507Z', 'cc62c47291c42839', 'hold', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x01ad6594449a7069fe6d904aa771e2c587d31b74a081c3fc0582998d5d40878a9076caca1e4737b31c2f686711727027707ec01855de58127a19d76d835002bf75', NULL, 204, 1, false, '\xa02657a1b1b77ec4', 19, '\x54452f52c26789a3e439cf92967f04dac563d1375f008fe69d49ee12d6cb3a69', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 48, '2026-12-22T18:38:16.61376Z', 'bb572cd7bfcf3ad3', 'create', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x010ea94ed6fd1c54753e8ac2bafbfa2913da7ec9384d56d7442b14f69457a1d7c454e8fe447d19f96f64988758fb2e2ee50d67ccc01486fe06cf47293b961dba3a', 'd7a4387f58062324a8272d570d384918', 201, 1, false, '\x93450d4e282306a1', 3, '\x94e7162fe80eb98e7d88ba8ed401bb4b4c3707c255ad0b746c98771bbaaf9844', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 50, '2026-12-22T18:38:16.635512Z', 'bb572cd7bfcf3ad3', 'create', '\x78bec081749a891327cb65954d907c32cfe447fe02a81cd6136a69cfe3633a74', '\x012d7bba20036e04e5d2dc7ce3a4dbc6c722197235c8aca75aebd993724ae011cc86d6c0818f141b9f96218addb3fd190e2f86dfe10318a50dc5508ed2e077c630', '22ff4c891bf9b43b3034ca5eca8fba25', 201, 1, false, '\x93450d4e282306a1', 4, '\xbc54effcaf1cd4d4daa823a7b0ec46c0f4aeb53bcc132df6928821a2736f7f4e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 52, '2026-12-22T18:38:16.662999Z', 'bb572cd7bfcf3ad3', 'create', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x0179a68340e6e3c118932a922a8c744fae1e8cb2917f5382c124fb8b9defbac9598192b4c1839d95f7432f94a5291f75630a6829728625a1fac76091cf2b0b3029', '9651d8bc88f867e93c0a5b972d3f5c80', 201, 1, false, '\x93450d4e282306a1', 5, '\x31868c44d69215a49c26ddf29278bfd1fcdf0e76b3e396a1043746a4d55d517e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 54, '2026-12-22T18:38:16.69035Z', 'bb572cd7bfcf3ad3', 'create', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x0178f2c2e5ae005047528c985969c9d60c57af70b4be24e8d7fe310085b0edf73d13f0c9e6c7ab9ef57bb9881f18680a089e3083d56374ba8e781fbbff591c6a01', '9853dcce9e2240dc1e09d201c302d58a', 201, 1, false, '\x93450d4e282306a1', 6, '\xc3cdb071aecc5a0cec7d0640238baface5dc1544e21d6eb522980b0d4a76f61b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 56, '2026-12-22T18:38:16.713938Z', 'bb572cd7bfcf3ad3', 'create', '\xdce418c4b0bd3028050e906f233a166063acb4032be6138fdd202bd7c9d22512', '\x010f98e3db28c0f548135cb60b6e4320dc9dbdd90e5e03ac413ceeb2e0ef2fd42056e1139f45c337e9eb6dbf4dc8d6e61d7d7773b5a2689e65ed2137876a08249a', '38668d37dfe31f676898b2018a05062b', 201, 1, false, '\x93450d4e282306a1', 7, '\x08c0773a41c5bf7c87a988f3f3a5026847a8b0c7c0dc66dbfcb61a8e40859d66', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 58, '2026-12-22T18:38:16.736754Z', 'bb572cd7bfcf3ad3', 'create', '\x73800354d661290a9d662ac157f36163ab480aec03031458234fb7e64e2a9aea', '\x0134a379047a66e4c75fcc15088bd9f3f72f1a0d954ef8d104378c7d8aeec378080fc054ca65f1e1912ced492bb0cc43a6040365ee05e3eea900a1da7f9c8bfe5e', '6c5b3edbf5561335d054358847fbbbfc', 201, 1, false, '\x93450d4e282306a1', 8, '\xd489b815e300a53dc71896806ff453fbbe890c58ecaf63997d00e6b24dae405c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 60, '2026-12-22T18:38:16.761816Z', 'bb572cd7bfcf3ad3', 'create', '\x3ae72ef47ad21802c10ba8c1492c6085cfd9f6e79e20c9113ae4e58d0b351af8', '\x01a5706ed1d3716960df13175cd69883ad95bc1638fe516491d01fcafa5dfbe6e060fd7a1b2dd29b975323e2002b34220f01c26274dce0fe41f3c5c145416ec9eb', 'd5e9d0e9164b166a6d023088ec18fc73', 201, 1, false, '\x93450d4e282306a1', 9, '\xfc25c7efad21b0f05e3c2384029fd2b6c1de136b3287ec21173b9871a42c2bcf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 62, '2026-12-22T18:38:16.789573Z', 'bb572cd7bfcf3ad3', 'create', '\xfd075157e3b5f4b89a5a4f495acebe464bba26f88597f62335406ea6209d19e8', '\x018b9ad4101529d8dae9dd1958f1114c950a241cf56e0d7e79a5223e33dd7d7d50a46cbc660c3157bb356ef097445f5fe7f18b4092db94da88ed6b7240e06013ea', 'c1806ffa3f0cb7c01364139d0e79e602', 201, 1, false, '\x93450d4e282306a1', 10, '\x0152f362f27d183adf7577808a99d266011fb691492db4f3e407589b214c2dcb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 64, '2026-12-22T18:38:16.810456Z', 'bb572cd7bfcf3ad3', 'create', '\x6d6f5dc8ba8e683978c7c8e51c4665e724c176b84fa4f604ef59640c5b62ddc5', '\x0138ddc13bd2a1ccd342b50350ae1fdbf87db774feb353f28c70c79b50f75d0bb05f93a4d4eadbf9b2d28f26bf91b5271995e64a6b23b5a97c65965dc0c30d39b4', 'eba05f17b7499334ad9055063f007ae4', 201, 1, false, '\x93450d4e282306a1', 11, '\x174fee16209250512f4481e60a44275c468d23ffb10148dfe8a2f82f5989f651', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 66, '2026-12-22T18:38:16.828836Z', 'bb572cd7bfcf3ad3', 'create', '\xc9cf9ce2d7f0fe65ac35d32edce94534520210fe12d41100f256369a20ea63a3', '\x01e594205b1d72495afa48219b490792d0510624e21bdb4731409590fa8c03d369908985ee29c25b9fb9c3ddaf4bcd0fc274fec0fc52af29fc33b3ccbdf1a1b725', '8843339378d20f0aebe51ad87fe19afe', 201, 1, false, '\x93450d4e282306a1', 12, '\xcae67afee5bf2c9ab76bdcd2cbd71dd4437f88d3d056ee64f20e9dfaf171d01e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 68, '2026-12-22T18:38:16.84985Z', 'bb572cd7bfcf3ad3', 'replace', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x01dce038738ecbfa78482eb793d99c1215ad129c3d8e7fe38228b8fbadef48de5f58727a1f6ed63221e84b94b0f5a37dab9e28603c898cdcb975b6036247fc34a9', '0ce3f85d361834f26da952cb8f84bc24', 200, 1, false, '\x93450d4e282306a1', 13, '\x79aaed6f6fe564fa536eff1901de3544315ec91de5df0ae4be3ae7cd4e490d51', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 70, '2026-12-22T18:38:16.862166Z', 'bb572cd7bfcf3ad3', 'delete', '\x78bec081749a891327cb65954d907c32cfe447fe02a81cd6136a69cfe3633a74', '\x01a103e695ccee16f58f766c86163e483f3eee1486bd55085b4e77809bf581497aaf80bf75f1f25b03b14b4db03a609f49d9d0b1c3e557ae8e5dbd27cacda5ba85', NULL, 204, 1, false, '\x93450d4e282306a1', 14, '\xdddf96dbe90fbf70df1d6b4208c648c78f52e4b0c929ddcfa6b878b9b82a073a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 72, '2026-12-22T18:38:16.865444Z', 'bb572cd7bfcf3ad3', 'purge', '\x78bec081749a891327cb65954d907c32cfe447fe02a81cd6136a69cfe3633a74', '\x01c56f836de34b1820f627dd68f30229586fc19e858aca605cf86d7932745aa9764f212ab7ff4250c262a947ea2f6f8e3ee05669be64bc46954b6377f152f1d0d1', '22ff4c891bf9b43b3034ca5eca8fba25', 200, 1, false, '\x93450d4e282306a1', 15, '\xc3779e29710fab58b932183cd21fdfeb475935d72ecfb55d9580a78585119917', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 74, '2026-12-22T18:38:16.899459Z', 'bb572cd7bfcf3ad3', 'hold', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x011b6f3dbd063b5b87a70874be97830fe6042d155eb5d4209cd206f56f7ea29d312572e6b25dd994b1443c98258704ae6150040365941ec571c1b1fd3fb48284be', NULL, 204, 1, false, '\x93450d4e282306a1', 16, '\x071e78ea1537fce710a8fd435065d17422c32dff49d566dafb4bfb89fe8b51e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 76, '2026-12-22T18:38:16.913764Z', 'bb572cd7bfcf3ad3', 'delete', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x0155304e539aff251c0a440f417bae6e8b944f3901aef8d7edc214d62bc4dbc93d54d63dc3ee046298bde8b6fdfde9ee0dab374ad3516912a0966dad99f2c0d3aa', NULL, 204, 1, false, '\x93450d4e282306a1', 17, '\xcd52d3157d16c80d6a254d520acaa83853d8bcce25598949e848446ba5699652', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 78, '2026-12-22T18:38:16.927726Z', 'bb572cd7bfcf3ad3', 'hold', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x011eb769b3d405a596dffd2886f75c3af2426b51a51d70c6609c54abd8f383597b4450daa3fea9ec8675f44694120d982bcf7f0dae1c68e0a56586e79d35edf0e9', NULL, 204, 1, false, '\x93450d4e282306a1', 18, '\x784695d0564a9171695634cc417056398ba2ea26d0c797c18c08e6e861baee10', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 80, '2026-12-22T18:38:16.947768Z', 'bb572cd7bfcf3ad3', 'replace', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x01fef8a5f3b285faee4b26b5d755e91ed98ac51abeb37a3b4daf81ccf867c5dc61d9f35c2367599975627aaaa3c751441fba724470096fa0c3c458056199825073', '555ee7bb402db57e8b22a4158bff499c', 200, 1, false, '\x93450d4e282306a1', 19, '\x15dcdcb1f4e31d26b1c4518ef223ebb5fc8028238dfaa14d73dd8c69c2be06d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 82, '2026-12-22T18:38:18.833516Z', 'sweep', 'purge', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x01429a092260c87bb8a5bbdbecaa2d835961b576fd01117a72ebd7c2691ec395affa9186b9ca63592cf3fc1a48fdf8d2c16bfc9f4e65eec7306e00b48cf6d6f9f9', 'd7a4387f58062324a8272d570d384918', 200, 1, false, '\x93450d4e282306a1', 20, '\x8d48123ad7d14bde0522f2ba3646cd75ffeeb5f94f01b92520c9dff25d22d931', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 84, '2026-12-22T18:38:19.174955Z', 'cc62c47291c42839', 'legal_versions', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x019a50f60028d6d940f4f554f2a4c6fd528e1b665a28d137d622d391c5f7f31a28bfa4753e5046c26d49b91274e7a6486d6af4cd4a1e821ab36b66239d6f33a9af', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 20, '\x2966c81c5e4e0c99349f539b62bf5fc0b8b7d18bec6e2e07f9f723310e636798', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 86, '2026-12-22T18:38:19.182456Z', 'cc62c47291c42839', 'legal_read', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x01e77a71f654d1c2f00883a18c256748540d64c2643b1bfc71327dc90fe9fb38cbf742c08adc7e735ee980f6b9821697c3c6c1a65c064e06754a22d4613c7f86e1', 'c5d052bee899d24f1fbcccfefe42e792', 200, 1, false, '\xa02657a1b1b77ec4', 21, '\x3e26033066117de41ae3baf103ad3631f2faa476307da66152bf2e4eecb6c2a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 88, '2026-12-22T18:38:19.192438Z', 'cc62c47291c42839', 'legal_read', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x0157c91210daab2cd5e5c8e68ea9e92c8cc349f9b503d857399a2332d574f23fbfccc0e8d3c50a2748c23abf931ec9ab6ec7ec5152de863e6cbb037c0daa55a41b', 'cfd04cbe1dc37f9d8f05ca4240049465', 200, 1, false, '\xa02657a1b1b77ec4', 22, '\x5c66ce0475a6f62eda4a447bdfa5f733803dd5e3172c0aaeaeffbc06af08a72b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 90, '2026-12-22T18:38:19.202648Z', 'cc62c47291c42839', 'legal_versions', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x01f69ff32d45b80d9e3680aeaa876c429f84102a8a2c48b44401b3a8f19ba41a108fd40ae61a8a99420e66ee55a48e4ca1e4e96a8ed2343efcbebf55644d61a202', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 23, '\xefcaa8d53a2fd2b04823478a4c823343bca6c40a7a72b1c318a003bb3b6f431d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 92, '2026-12-22T18:38:19.210033Z', 'cc62c47291c42839', 'legal_read', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x01a4293d4bf50ca99eceeaf64a95a576d67495f4c81bf4c97f4108ace59b145f767b08f202e2b3db02105333598c43020ac5a1cb5e52e438e0b43e82c2272cca41', '4ba75a8a572920735488238de1554e09', 200, 1, false, '\xa02657a1b1b77ec4', 24, '\xd0d4f159eb0c10954de99fc8f6e701cd7ad2ed3109caed62071c6c1b6b88d05d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 94, '2026-12-22T18:38:19.222878Z', 'cc62c47291c42839', 'legal_read', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x010c22f4fdec103ce212b34f540766976b0b9469086c5e8d4b7fc9847bd33d642cd23ef70d57453f82656c40a0f64eb65f65411e1e70843642fd26772bf96c4862', 'fddc17219166963b9699a7b9c16fc1f2', 200, 1, false, '\xa02657a1b1b77ec4', 25, '\x7a5e8c150b547da4574e5ac1c3a315124f7de0f3f89a5a92d349d7dd375d8bf7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 96, '2026-12-22T18:38:19.235838Z', 'cc62c47291c42839', 'legal_versions', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x01c6a1b5acd903077f52910cfc9c55721806f4fe0e5c97494c90ab95978517fee98781d7441db8b85aa2daff3fb0d781df4e62e16290814dab6ac13cec34a89b76', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 26, '\x676e5e8480a15e69e7121ec816f3db503e44093d2723ad30786a34a267bf4fcf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 98, '2026-12-22T18:38:19.24384Z', 'cc62c47291c42839', 'legal_read', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x01aadec70fa8386e27b205419faaf4ee08e2d7b78914d1b1ebc50000092718052720da70430ea6dddf5f052e2d84df02fd129b059c01fcd6793255defc2b07531d', 'f6573ab637f0230e2b39449e11e4eb1d', 200, 1, false, '\xa02657a1b1b77ec4', 27, '\x3233fe081c7f9e5ecb9596abb928bfc7b5337346b86622a13e9ed94d690f1dbf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 100, '2026-12-22T18:38:19.252926Z', 'cc62c47291c42839', 'legal_versions', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x01f6f3701d04bb6503dd8f0392923778daf49d315671d737b36b49b28f6b6d13754ed7350a711f01a7b3658a0636414ba9f5a73bb632a15fbd253c2da7ac91b86e', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 28, '\x76a4a2bc594cce1d86948c08a6a02015f93c167ea2ebef045bf29efdbfbbb0d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 102, '2026-12-22T18:38:19.264999Z', 'cc62c47291c42839', 'legal_read', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x01b62b1528ba304ee274323b8fd2ad00ee0bd960a6cbc4ccc9f63a25fd39c91df72d89ec83ff0fb392c44a03496dfd9287470c384f935d5318f628e7f0ea63e2f8', '2334600433610f9ea20b2017640c9b7f', 200, 1, false, '\xa02657a1b1b77ec4', 29, '\xd3a613a0d0e98cc5250acc297e97f606e03a447ea8c6be25513705688d780372', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 104, '2026-12-22T18:38:19.2749Z', 'cc62c47291c42839', 'legal_versions', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x01837036c475a1e1ac3921a3a0d958404a437ca2a79e2bc5b8e404b66c001e812ca8507477c02246a9af66faeae5a231e28ec1a9bcdf5bca2401f3a1ed2917118b', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 30, '\x541c31f495a277f85244aac4a491c44d3ad731197c63b74345921f783382886a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 106, '2026-12-22T18:38:19.284805Z', 'cc62c47291c42839', 'legal_read', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x01b9d6eb8082b596982304253520e70155d6144eae31f7439981023cfd65f25e43689325a2f605fc071bb8cf18e1d9ee64618cbc3ceb63b195df13aabb609d4cb5', 'ee37d70952f7035a7738d7d9bd9e85d4', 200, 1, false, '\xa02657a1b1b77ec4', 31, '\x300e5dd869a0a667d6679fc096a8a487503bd352372e669d3d8935d5e84d8464', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 108, '2026-12-22T18:38:19.294111Z', 'cc62c47291c42839', 'legal_versions', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x01e81569e2b93657341395dd10e4f8133ccce9732c0c09da8c85a52754e5236584a7bc42fc5b6e500e6ba9118ea7451d5c40a04e2ceaf8cde0e96abfa288839e98', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 32, '\x7c78bca2549977131b2fa5fe79cbebc34b7d03d8b7cd390a349d24d34a49d494', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 110, '2026-12-22T18:38:19.30116Z', 'cc62c47291c42839', 'legal_read', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x0149119c1a14315a157089f33099d0d9579b4e217e2c6ac641cec08d0f0f23048433842dec5e6b4a78b6cbfada3f1e0fa8f266ff79689dc4b09fc8b0e90c6d161f', 'd44dc1413ec96456be024f620f324adc', 200, 1, false, '\xa02657a1b1b77ec4', 33, '\x35ca161a04f8e208646d3b42fe43a7eaf32fd9e00f38a38176c639d2d5bbbf26', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 112, '2026-12-22T18:38:19.310612Z', 'cc62c47291c42839', 'legal_versions', '\x24a71bdf301283ec1f7012835ffefe97d6a30e232e7fc6a582d50817e56d9b0e', '\x01c56dca0bbad05db0fbd38b71132af5e175ca51c2b6a06386cf1b9b705e9c0667a55fd71cb5c5b63471056ccfe717b72d75005310320aae5c0910c0fe0a5daf0c', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 34, '\x254253efa2e3b5adc493d2a7e07184507dc278bbc6eb806d794451cf0301ee18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 114, '2026-12-22T18:38:19.317934Z', 'cc62c47291c42839', 'legal_read', '\x24a71bdf301283ec1f7012835ffefe97d6a30e232e7fc6a582d50817e56d9b0e', '\x01af117277cd56eec3517e1b2c056deeada1ba82e150b382866d4f0b9d2e5132c0cad46e3492b92ba0ac8029afaec0e6c4b207fa17d85ab6a513ff3ed5942e1542', '0d1f90222516da744d5b6ac5d541aba0', 200, 1, false, '\xa02657a1b1b77ec4', 35, '\xf0b478183acc4095bd97d8421d7bc784524dd3e208dfdfdece75feb7ed8ad715', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 116, '2026-12-22T18:38:19.327343Z', 'cc62c47291c42839', 'legal_versions', '\xb9e229608b799fa1d14882efdbaf0de1dfcf1c01fd460aa78cb8ebce2526785b', '\x01aecda4428a58d63d1d82e4bc70b9c633203faa65d726d18914c4a80e42cb0316b8895225fc6b8583b4c561db2937909d28d25004f2b579c3758146f179751184', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 36, '\x24c85ce911243e0c15370c3e93292afd353a3b5a3967228b5c61c8017e1a577e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 118, '2026-12-22T18:38:19.335986Z', 'cc62c47291c42839', 'legal_read', '\xb9e229608b799fa1d14882efdbaf0de1dfcf1c01fd460aa78cb8ebce2526785b', '\x0189ed9c34a77a6faec136065ba8b1ede4f46207e812fe2019e798d8f09efbc3bb3fa78f8e98fc0786ed821982d1b4d69aa9acdaa816da315f99223f46984c83d4', '20e0ee86c60c332bc6f8d1f772dac74e', 200, 1, false, '\xa02657a1b1b77ec4', 37, '\xa0cb1473f3fd38a4b3c19cda84c3637f4a2f1e4d00a15026cb9f9a056ce351b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 120, '2026-12-22T18:38:19.346884Z', 'cc62c47291c42839', 'legal_versions', '\x272ee66d5658a850918b8399ee8961d5f38b380e22f9619a8b1adeb0f2afad38', '\x01f4b38fb6c4b61a3e3230747c799fc13626c84dc26e05375b6449d244327861860ca85c37067f43ef7acba03807a4889643db7162b5b2bf1d1424559afea92b43', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 38, '\x26e96913cbaee3bd49aa62c97043fe96d9dacb212b8b0d59cbaa0df0e2b91bb7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 122, '2026-12-22T18:38:19.353454Z', 'cc62c47291c42839', 'legal_read', '\x272ee66d5658a850918b8399ee8961d5f38b380e22f9619a8b1adeb0f2afad38', '\x01b3e60408720b562e33a13474149855f1f67727c3618da52a4afe7b0b0d124b430f01192a9f2140e60235f543bd27d43e6d993a98598f3d84633fb3f38b9a1388', '609213d20f7439fc52fe5bfd838b7fa2', 200, 1, false, '\xa02657a1b1b77ec4', 39, '\xfafb7f86d458501f3036a665932366723af836aec6091d2d4fb8801996dbacdd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 124, '2026-12-22T18:38:19.363765Z', 'cc62c47291c42839', 'legal_versions', '\xa854c0e8c5a914c1b3efaacb0753ffb1374248a102c7c60795eb769a566bdc77', '\x015655a49485b47dba80605c5129d6ca2d34e5194dbdb17e0c18e2874fc9fdd86f4a5e986c8dda22c3164bf6970a809251ca0747e0538ca0dce936708cb30b07a0', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 40, '\x867d11ec7f3b32ba2e83380ccecd5e2c63eeb40c7087af9f2f596e01ef610c0b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 126, '2026-12-22T18:38:19.37041Z', 'cc62c47291c42839', 'legal_read', '\xa854c0e8c5a914c1b3efaacb0753ffb1374248a102c7c60795eb769a566bdc77', '\x01e30612e0ab67e7b93e892a390796ecc94320f5bfb870d2d197b2bfa1003a193a73cdb02aa8c93e7001af1e841f2e7027aa944dfc4d60b74becfe5a123c6991da', 'd59cbda16a77d2ee7aa3320e61dfe111', 200, 1, false, '\xa02657a1b1b77ec4', 41, '\x2d680ea70d7fa4524192bc928a2e45ac0c37fefbe95b80711729ffb4415c740b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 128, '2026-12-22T18:38:19.379517Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x01bdca47fb2ed336ca871690acc77dc75505d9e4b6d93c666126f5b6e3a2720984b27809005a5082773b1b1572e6a3cb99eff8e9e069f7e7b95066165d738916c2', NULL, 200, 1, false, '\x93450d4e282306a1', 21, '\xc3f3c5658a6911e7fdfb4470ecd55e4e18c2f78ce6dedae826bc16b9db4a2132', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 130, '2026-12-22T18:38:19.386914Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x016589f0b41dc07b8742ba50d270fcd483cfa95ec253b8635d9ae7812aa02a62036b6efa187ca9f4f0ee1f8d9cda88af571130aeed94ec2fda9b2df160ff78c0cb', '0ce3f85d361834f26da952cb8f84bc24', 200, 1, false, '\x93450d4e282306a1', 22, '\xf78467bc7a06a126f1e8cc194e4fe2d7620a47b6876b748c307c4a99a5430a0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 132, '2026-12-22T18:38:19.395628Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x78bec081749a891327cb65954d907c32cfe447fe02a81cd6136a69cfe3633a74', '\x016c000b62bdeb091ae5b67f78dfeb40d019d59ed2e49275b0cff58d0b0762ca11426c04650e06c4e2adc16a53737a2ab2ba1f3c08e52d84936b3e89bc58086108', NULL, 410, 1, false, '\x93450d4e282306a1', 23, '\x611e87fb5be6eac591b24dcec396c4ebf6a1a9bf865ff43375c95109373b114e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 134, '2026-12-22T18:38:19.401919Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x01d8b5968416126c464eea1238a270ea75dbda624a0cbb1e2c3d3ea37dc6190537db4a13f2c7cc6809e832732caa204d77df0cd25b6a0686b795b9f19c45cb7f60', NULL, 200, 1, false, '\x93450d4e282306a1', 24, '\x494481771ec8c561a1d7f5172cc7a795f966f8528d3a09d4fbf1a98cf2c3efb8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 136, '2026-12-22T18:38:19.408419Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x01a563be0222195d0b611fd3f060fe4b23871ec585e713d9e69ba953b781169555bb97cc0d4da4e635f27a92977be300b70518091cfe84dae88c78dacdac2d8fb0', '9651d8bc88f867e93c0a5b972d3f5c80', 200, 1, false, '\x93450d4e282306a1', 25, '\x634b17f754a3b06c56dce18d5bacb72223aaae3dcabf8b2207d066f42ad32654', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 138, '2026-12-22T18:38:19.41709Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x0129a5103769078c70d5b4ae4eaac87745d068c2f7093100db2a629bf85400714228ed034f4d8d1a3bad5f3bab7e2e9be2c22e0bfe89b3f90fa056ca092a99d558', NULL, 200, 1, false, '\x93450d4e282306a1', 26, '\xec531b05783f0029e3fa9294cfb193f30c6949a425b27f05b6ed5a80dc9cf24d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 140, '2026-12-22T18:38:19.424563Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x01f0ab39f2c5b5fc937b1d734798cb7bd5d1f40cf22ab0d1db4991c9a96c3a1cb52485657727aba5c59504fac88b0fa120404a7d1df371c23664f66c91efd6a507', '9853dcce9e2240dc1e09d201c302d58a', 200, 1, false, '\x93450d4e282306a1', 27, '\xfac17fd83f4f3cf951c85b417bf4a859975cd66055cf3bbc27735933a18ccc6e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 142, '2026-12-22T18:38:19.433812Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x012d76958e3b0b93431b65cc07736d165db128a3532c171a611a618450d55e5b22de9aacd2a3164ac35a7858c287574368e1795ab4101e49f4daca67c2171780a8', '555ee7bb402db57e8b22a4158bff499c', 200, 1, false, '\x93450d4e282306a1', 28, '\xc845a03f4a034b18cbbc1fabbc2a8d5efa8c5229f9cf54845478e12bed444988', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 144, '2026-12-22T18:38:19.442812Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xdce418c4b0bd3028050e906f233a166063acb4032be6138fdd202bd7c9d22512', '\x016ac14d283862562f1ae8d52a779d9ab608f8a7149af3b08dbc374b557f509a1be86a82d8f9fce421df5c992030a7296d0c753af409f23bd7261b226fa4f97d97', NULL, 200, 1, false, '\x93450d4e282306a1', 29, '\x73a123d47a3adf905a0d7a986d70a80cde22bf898ae49d2aa329da6166f92c2a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 146, '2026-12-22T18:38:19.449512Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xdce418c4b0bd3028050e906f233a166063acb4032be6138fdd202bd7c9d22512', '\x017efb15076a088ee30ee6bf908f9cd8c97889d6137c2873590913161dd1e1324b2d87ce65ed53be83556ff6e9ff8a0a2e06a1426211072634a3d8a1f8a2b64170', '38668d37dfe31f676898b2018a05062b', 200, 1, false, '\x93450d4e282306a1', 30, '\x394d51e3ff79bc10818f34d36e359ac81e0e196a0059aa519e29b136a96b3205', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 148, '2026-12-22T18:38:19.458575Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x73800354d661290a9d662ac157f36163ab480aec03031458234fb7e64e2a9aea', '\x011eb8afcd749f15c14ee6a15ffece78d7d0a63ddf9978b824c409678981cdfa048e2857aba10dd7f3ee4c84eb878c423d585ce78ece720ab978a9dd6a0d23fbd9', NULL, 200, 1, false, '\x93450d4e282306a1', 31, '\x589d10bada1148c427aab8c993c923001da760ed83883518ad1f3c332183c05e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 150, '2026-12-22T18:38:19.466236Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x73800354d661290a9d662ac157f36163ab480aec03031458234fb7e64e2a9aea', '\x01feb4bfc35cb66cde90d5f081767d4fe59f8aaf8416cd4161a8bba2b0e7cfa203e9baa8ddfc382b16859b0f18790f6f8e980e7807c87ff48cdafea253f783281b', '6c5b3edbf5561335d054358847fbbbfc', 200, 1, false, '\x93450d4e282306a1', 32, '\x95e2e08598cc276c8b3225158363b1a8f2be516f1bfcf0ed18e09bfcb042c690', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 152, '2026-12-22T18:38:19.476033Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x3ae72ef47ad21802c10ba8c1492c6085cfd9f6e79e20c9113ae4e58d0b351af8', '\x018dd8bd93873c8403ca2e63ac7e08ca575594da20f5d0739baf5616b3232b8f0b6151aec1214fe5872fa5698ae6bb6f475dd0ad8108830b52e1127471c50a11ad', NULL, 200, 1, false, '\x93450d4e282306a1', 33, '\x6e917c4c42a0696a7ba2b219a579bb2de3dd686287c19e2d9f11609d8da0d22c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 154, '2026-12-22T18:38:19.483896Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x3ae72ef47ad21802c10ba8c1492c6085cfd9f6e79e20c9113ae4e58d0b351af8', '\x0194ff69e8a8acd15203570cdf6ac206aea5f6c5dca777294afa346c498a654b27fc5582f9539dcc3d8cdc57e9dd8ce735b23daf80959b71101ad463095bdcc151', 'd5e9d0e9164b166a6d023088ec18fc73', 200, 1, false, '\x93450d4e282306a1', 34, '\x8a9f1894df0ea25ebef964c8b3a41be0527dbbe07352232f327c55ca5547cd76', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 156, '2026-12-22T18:38:19.492968Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xfd075157e3b5f4b89a5a4f495acebe464bba26f88597f62335406ea6209d19e8', '\x0110d20bdf6203d171a397d40aa6805a8d0646a5ce848e5444b903323363270fd404f0e9d69d2a0aef51e81806f71b00c6304253673e69c5b469eed47c3873f595', NULL, 200, 1, false, '\x93450d4e282306a1', 35, '\xb07e91200bf37e4089d53e57e5e7791cda4bada57250081613bc113e647ad900', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 158, '2026-12-22T18:38:19.500022Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xfd075157e3b5f4b89a5a4f495acebe464bba26f88597f62335406ea6209d19e8', '\x01eab18c815fc506d2a7106000899732ebcee4422a2ddac2133fbd2c4ca5300220eebba0576600c13d8b2fed9978e569992af0ec18792d55248fb4526fe7220be3', 'c1806ffa3f0cb7c01364139d0e79e602', 200, 1, false, '\x93450d4e282306a1', 36, '\x94f22de28bb5d467480a0def405ab9b70a5588150df49d24b6bccf3b209a1d28', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 160, '2026-12-22T18:38:19.508876Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x6d6f5dc8ba8e683978c7c8e51c4665e724c176b84fa4f604ef59640c5b62ddc5', '\x017319fe29b463fd0d92fee65868d0eb9d45bb83a6dd88be2eef87e566faefe08f42780d540b0703e2f84ee2df55eff67367f856fed1bd0dab1a7d807c02b13747', NULL, 200, 1, false, '\x93450d4e282306a1', 37, '\x753297e91ae82cdb742e114961de12af0cade17bfe74e5fd77255944c85bf1b1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 162, '2026-12-22T18:38:19.5155Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x6d6f5dc8ba8e683978c7c8e51c4665e724c176b84fa4f604ef59640c5b62ddc5', '\x01f89ea9ae02292a903ece1fdd365e0ac202562baa302d23de7b1d617e6e17851c729f095686ca8040997f4343b5ed1805f441a1387c387bdbda6d272ccd46ec08', 'eba05f17b7499334ad9055063f007ae4', 200, 1, false, '\x93450d4e282306a1', 38, '\x89b9510464006ab2789cab37475090e0d646e406f9ad28f52692cd3f12d9e24f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 164, '2026-12-22T18:38:19.524525Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xc9cf9ce2d7f0fe65ac35d32edce94534520210fe12d41100f256369a20ea63a3', '\x011adadd3e6a958fdd1abceeb2c9f80683a553bccf4839be19b91d3865feb9051dc7fcf2ba55a57eb699c1844ab086ccb744e4f04bfbdb96a8c1ac46e08e96150b', NULL, 200, 1, false, '\x93450d4e282306a1', 39, '\x30607f1f076b970509e0981158b6140d9b547716d8b0b33626df6e335b53dce9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 166, '2026-12-22T18:38:19.531795Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xc9cf9ce2d7f0fe65ac35d32edce94534520210fe12d41100f256369a20ea63a3', '\x014e4a5ca6d2dc36eb33a3c88e22b87a2176a9ac4ba3136fc236a259fbfbc0a75cdd059f0e9400080b0e7cf9959cf0ebf91b1718a46f6bbbb1fe6651d1eaf5b766', '8843339378d20f0aebe51ad87fe19afe', 200, 1, false, '\x93450d4e282306a1', 40, '\x991262e34bd44241832d3f43080a01919d2aada5d0a55b959dee6cffa6d83b92', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 168, '2026-12-22T18:38:22.731655Z', 'cc62c47291c42839', 'create', '\x593b7cc1f026dcee77907ae8b8214f11d9f7bd639e07671ff8661a6082a52372', '\x01d83411d39ad7bc6663bccaece30d85be605de68bf372a096a6bf4a4d9145ce1dd993aefac834c7d360f84b889a22e09bc0b14cf49cc517579f1a2c27cbf8a92c', '885c0f2961a2a35f0e3d79c81d5c51a2', 201, 1, false, '\xa02657a1b1b77ec4', 42, '\xf33bffe5956ac5449c69b2ea468e9527d8ade9fbbe3887d4e7f103bf6fbb8a2d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 170, '2026-12-22T18:38:22.747298Z', 'cc62c47291c42839', 'create', '\x9ea51265bed11e9b1fe95aa921cc67d6e4333e412a4b7ac03d490e8db35d9315', '\x01010360a9d1d161932eae417d23bd44eb0b35cb4d97c07d0c02380ff1804caa10e6ba7780970f49e4899eaab01056e58bfdc9b9dc4c83ae5497f7376f02b2574d', 'aea3ad055bb8a9aee555b6694e17cf5b', 201, 1, false, '\xa02657a1b1b77ec4', 43, '\x4d2df3a5888e99f358cbaa00aa2ceb16568f64732d8dd434df5f09413adfdcbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 172, '2026-12-22T18:38:22.761714Z', 'bb572cd7bfcf3ad3', 'create', '\x50d74dbcebd6a2ded6b230e7bf37721ee0a2e24cc40d1ccc5e3053e2d121286d', '\x016c15258d718855901dd596a37770b2978206910add12e593e271aec6a8bac0872b9adb433da186ccfa430a6b7a0fbedb12400b24679cd080c2fa023562c969aa', '07ec83c92b52153c9d885cc69624f800', 201, 1, false, '\x93450d4e282306a1', 41, '\x4289e17773a156de637f04bda6de5bc007aee31da6085bc4e1d4c296bff5f2e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 174, '2026-12-22T18:38:22.775254Z', 'bb572cd7bfcf3ad3', 'create', '\x023663b486ecacd2bf6b1f0ed5952662931c5d9f89e8905a5982ce0621818f38', '\x018e40e93bf688e10515e512e3bacc375abf42926a1e2898ca959fced931eb70012bc29da886b4bf2c492b7189cea991013584a2caf141e9a122eccf68e96286fb', '3e245e8782ab10738e50b731eb96b178', 201, 1, false, '\x93450d4e282306a1', 42, '\x252b541e6b0d1237ae431943982ff8298b45a6db2b13be286e95be091176d325', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 176, '2026-12-22T18:38:22.782874Z', 'cc62c47291c42839', 'legal_versions', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x01aa84b7fd90627e9791cfbe4f1b855825f165c827da4aa45718d789e30adb32861a8ce30d50b9b8cce1853c8128ec0dbab8de7f2d81f81d8b5bf6d7285a442da8', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 44, '\xf4e74b7c423baa4dd941b392b27cf6a530f2f8c642dc8c8dd798f28839667702', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 178, '2026-12-22T18:38:22.78964Z', 'cc62c47291c42839', 'legal_read', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x01e32c2c9c6a9735c51b03f6f13d31704078c42a1b1353de48ea372dafab411cc9c97fa36dcd14c7effb309e2c485fa36b0e18fe2051ddac988e5f923425feef0a', 'c5d052bee899d24f1fbcccfefe42e792', 200, 1, false, '\xa02657a1b1b77ec4', 45, '\x0f0454af61c157d9493c1d4a51be5b645c78991af6a368d3b9de10281bd4fa63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 180, '2026-12-22T18:38:22.799494Z', 'cc62c47291c42839', 'legal_read', '\xed87c452f0c384e7a976a3b0cf77f4c780b3215bbfbbe4b8e5f8082adb4c75e5', '\x01f30483fa61188c0f33065f0ff62461856be8bd71319c40dec159d4db4dea8268105533ba1434a60e0ba7344f05e2f9afc9e39f11177dd3ec6fe1ca2ff6107e46', 'cfd04cbe1dc37f9d8f05ca4240049465', 200, 1, false, '\xa02657a1b1b77ec4', 46, '\x53475553a3e3b092432afee9578afcc1e8d7f020510b0d37174a60b27296b3f1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 182, '2026-12-22T18:38:22.808288Z', 'cc62c47291c42839', 'legal_versions', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x01a48c857d196af8fd3c5dbedc5c58864dece1e3d96be29168836ea46e69c4f4d4669749701f2dbd893e66a9633e9a83f3accd08c48f191dc99981f5a99fa68d0c', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 47, '\x0b9194d46017b49d6bd753031b5486b07fe40a481cc0a39b45e8cc179c2f4f7f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 184, '2026-12-22T18:38:22.815028Z', 'cc62c47291c42839', 'legal_read', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x01359b15f0310aa0204867f9ce471f07777e7c995cdc0baddafd3446fa424ecb30982b5cc20ead096b5eb7afebb2288e45e3920c4cf6e628d7e898191d307415fa', '4ba75a8a572920735488238de1554e09', 200, 1, false, '\xa02657a1b1b77ec4', 48, '\xfd12d30350a13db95d62b0aad6eb0820afeafc9e66e55733dc3638eb3a5e2311', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 186, '2026-12-22T18:38:22.823386Z', 'cc62c47291c42839', 'legal_read', '\xfd90cfa28ce0102c5f28ff4e79156bda30c5b5b31ba87b8067af39cb87910a9d', '\x01734ef42adfb2ef7dea843ada0e930587c831cdf90ccbd036143101f4cbadac08f83e9bd9a86878e22c63a05037bc8345ff730b9fc2fffbeba2a481495ce22d44', 'fddc17219166963b9699a7b9c16fc1f2', 200, 1, false, '\xa02657a1b1b77ec4', 49, '\x9b4c786913c3245a7759b16442c0c6335960f5779055cfd877a0747397696fd9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 188, '2026-12-22T18:38:22.834182Z', 'cc62c47291c42839', 'legal_versions', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x012d18d8e649ebef500873fb1c212b17eed2c77c5568a1ce36ea443101c2cf281ec769070f6800cd717a1d64562354cd4ac325200e6663e441ef41eee6d8962e64', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 50, '\x2ac9edc21191eaaa4a6812e2bce12993df04dd20310b51bdcd06c81efaa99383', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 190, '2026-12-22T18:38:22.84209Z', 'cc62c47291c42839', 'legal_read', '\xa381d1a5ef4c6496787d0a38572f050ff310a28f5cdfe5579e9164418d88b758', '\x01edd4428f4dae1b7a4668ed3158a18f107b7a17c630f737ff26a76d80447293faa12004059b2501fc1ad8b1783543000ac233036642eead1870320affbad8bfe8', 'f6573ab637f0230e2b39449e11e4eb1d', 200, 1, false, '\xa02657a1b1b77ec4', 51, '\x8ff20ad8bab638c77321d48950548590d139e025d23f1e26a83ae7a3780e7dec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 192, '2026-12-22T18:38:22.852645Z', 'cc62c47291c42839', 'legal_versions', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x0193f81818e8cd1245fa0b555e562a6eae4f6b715645a7ad38c14382723af07f8c5c10bdeb4c3cdb73a5e4c9536f4fb51900136ec434f8645e1c330de815d17345', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 52, '\xce2f6fb39518c1e35610580bd20832494097eb9e67fa7a52c62b15ded399e207', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 194, '2026-12-22T18:38:22.859607Z', 'cc62c47291c42839', 'legal_read', '\x00d1e690893bbd897f7204f1cd97019aa6c10763a88fa032bb2e457180cecea2', '\x01dd931f5c01860f2b108182e7bfcf302fc15fbd93587e00ac6611543938bfe501cc047dae9b85fada00e210a28c1169b2463c1ac04fc9c1e6ec5e71a24172491e', '2334600433610f9ea20b2017640c9b7f', 200, 1, false, '\xa02657a1b1b77ec4', 53, '\xd7e3b3a330f15c1396a654aa361d1d5c9839e99b3514ac76bcf618db32d27ad0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 196, '2026-12-22T18:38:22.868041Z', 'cc62c47291c42839', 'legal_versions', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x01fd41ad1ac304dc1aa5a2c85e3379cdc2e9f660b2e352ca17e4ee594d275690540691dfdd8ddc8c37fa70e2ef32be770507bf012c757d11af750c6acde08dab7c', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 54, '\xdceaf85fb00effd78509aff739881def0e1d2f6f714c5a5e55861df331493371', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 198, '2026-12-22T18:38:22.874552Z', 'cc62c47291c42839', 'legal_read', '\x2a1c17c677b297f215e88e7ac1117cf18b9f46d87550a529b68085fb6d3cf049', '\x014f773aa41c43decc61083572e73e0e48a27902e0ca09b3a3de76dab8fbf71aaa1aa8a2ff834b82d05ef3efa2bed563d2feb485972785757190a38f41212800ea', 'ee37d70952f7035a7738d7d9bd9e85d4', 200, 1, false, '\xa02657a1b1b77ec4', 55, '\xe8e7e1088db57463752d62d258bbbc293243a3f975f5aac4142e952d61c6e9b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 200, '2026-12-22T18:38:22.88298Z', 'cc62c47291c42839', 'legal_versions', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x0117fd999ee58aaa6b27b0cf4c5448c8a70966fec7d6be1fe832cd7c4b6ba89c1b3028d9ee1396a1da759f93ed13ccf9be1020d343c0cb2da19c4fac6a730d2161', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 56, '\x61cad5b5850ee8dbf5c8b88aa34684ca08cab5cf5a108ddbef0abccc34e06a80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 202, '2026-12-22T18:38:22.891175Z', 'cc62c47291c42839', 'legal_read', '\xa1a25d1f036eb70badbf1e0aabaeba6eb8a29894f0b751d20c31dafe78054eca', '\x01dd730e9bac9145fc2c9b12e7a278b6ea69c671e8474f390c1e1bc609ba5bb6678eb9dcac475209e7bb49f9889f8ef2a30c27c00fbef5005f024c4a662368b45f', 'd44dc1413ec96456be024f620f324adc', 200, 1, false, '\xa02657a1b1b77ec4', 57, '\x8f96e40090dd837db860d56de2bda92a61de9c6fedaeed00f7aab20e62405ad2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 204, '2026-12-22T18:38:22.900927Z', 'cc62c47291c42839', 'legal_versions', '\x24a71bdf301283ec1f7012835ffefe97d6a30e232e7fc6a582d50817e56d9b0e', '\x0167dec87758899ac55cf625b215f099b4d45cfa59e1dcd3981ffe66238f2ed442097812c7c0accd19d6c0c7dfe362646555b36d1fe1b4168ce8c264f9ab0efb17', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 58, '\x09feddec1aa7192d8e6cfb6839945303c57ed9eaaa01bf4a60a4967797065a33', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 206, '2026-12-22T18:38:22.908828Z', 'cc62c47291c42839', 'legal_read', '\x24a71bdf301283ec1f7012835ffefe97d6a30e232e7fc6a582d50817e56d9b0e', '\x012f33e5a477ecb95f312ad4b3fb2f5486abb6c6ee22ebffb9feb27e2daccb5f4ba323d1179e74c03e79f8044c8288b428211b01cce65ddbbf2e72b2c3272c55e6', '0d1f90222516da744d5b6ac5d541aba0', 200, 1, false, '\xa02657a1b1b77ec4', 59, '\x06416336d4876004446e4f9b669092a07ab626ba9eb9b47e4e2f266c39b50029', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 208, '2026-12-22T18:38:22.91792Z', 'cc62c47291c42839', 'legal_versions', '\xb9e229608b799fa1d14882efdbaf0de1dfcf1c01fd460aa78cb8ebce2526785b', '\x01a5b74485c1237acae745dccee4cf7095f480d8730801ce34237a0f63b76072ec1689c5245556d196b91d418a01bd1247498402e9830fe19e9245da243e9ba06c', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 60, '\xb8c12b34fe78b62b9116bccfa4b633212452ec64d14c192f978076b9a889ed98', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 210, '2026-12-22T18:38:22.924756Z', 'cc62c47291c42839', 'legal_read', '\xb9e229608b799fa1d14882efdbaf0de1dfcf1c01fd460aa78cb8ebce2526785b', '\x0174a0cd99613d5148516ebe94c84dc597d107cbae677e9adb2a4c231332a63ebf85e129ba85d8bbf81f8986a71e23a07d589f3e3f832218d7777e9ef81f8243b0', '20e0ee86c60c332bc6f8d1f772dac74e', 200, 1, false, '\xa02657a1b1b77ec4', 61, '\x3e4f0c960281a23dc34c3bfa06dbc35f73f4181a1b48d0d92e47cfe6b56909f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 212, '2026-12-22T18:38:22.933596Z', 'cc62c47291c42839', 'legal_versions', '\x272ee66d5658a850918b8399ee8961d5f38b380e22f9619a8b1adeb0f2afad38', '\x014dbd6441b18c54e497bc3e6cf5dc28c07036ef9d33211247de22234e0792d0ef132a1f4240a246b17abf2e8db66eb42a6c52dff7c05012d7db26b25db7b0a0bd', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 62, '\xd0950c4805176e2fef2aa7d28413039fc667e87ce4c17aeeb282034ebec98607', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 214, '2026-12-22T18:38:22.941306Z', 'cc62c47291c42839', 'legal_read', '\x272ee66d5658a850918b8399ee8961d5f38b380e22f9619a8b1adeb0f2afad38', '\x01d5351af9b2c30ee4355b0d237ee6aa467912dc3169b5288c47c8044bb7f813ea08557c4050d17d1ec7e58c9c03a970de02177d7b6b8d4dba012d8e0f8978a973', '609213d20f7439fc52fe5bfd838b7fa2', 200, 1, false, '\xa02657a1b1b77ec4', 63, '\x4a96aaad7c04b12e1de0ef3342efed494cba4a2828f5aa8c879ac6031b0a0e0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 216, '2026-12-22T18:38:22.953199Z', 'cc62c47291c42839', 'legal_versions', '\xa854c0e8c5a914c1b3efaacb0753ffb1374248a102c7c60795eb769a566bdc77', '\x019884abe7b345df87a6b580aae322def5498539121d51396ba66ee23c94944f841509b1e90f3f3970e59773a7b030c87837fbf5e048652c6befcd7f50288897c6', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 64, '\x546fd2c0c39c9621c41d07472c26c5d2889cad9323e4d775367346ba9821e4cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 218, '2026-12-22T18:38:22.960593Z', 'cc62c47291c42839', 'legal_read', '\xa854c0e8c5a914c1b3efaacb0753ffb1374248a102c7c60795eb769a566bdc77', '\x0113f0ad3bb83383eaa58d68c18decd2ea6f3ec00bb2337453591eb9ac1a9c7b7193bc296fc0c3e6cce0ef43c6829b4ef18c482be43324f081af2846b32847c1a9', 'd59cbda16a77d2ee7aa3320e61dfe111', 200, 1, false, '\xa02657a1b1b77ec4', 65, '\xbc974aa886a4bea89f3f1df4c09a319f952a32e03c6d482756ab66bd9cc3d9ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 220, '2026-12-22T18:38:22.970374Z', 'cc62c47291c42839', 'legal_versions', '\x593b7cc1f026dcee77907ae8b8214f11d9f7bd639e07671ff8661a6082a52372', '\x01881b9071c230209e85e62e508838b54b3e8cca0dbe8d610b7212ae8d873d8e0128b09374778047720c49f38885c1bee00b4bd37036dfc4d4fa3a17520f0609e5', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 66, '\xdeaf0d3ebdec7a1bd0ea830dfb8bb30693f550639e37c6d4528ec02999f36dc4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 222, '2026-12-22T18:38:22.977159Z', 'cc62c47291c42839', 'legal_read', '\x593b7cc1f026dcee77907ae8b8214f11d9f7bd639e07671ff8661a6082a52372', '\x01affc94340d2c876ca635d4b9e442223f5fffafdc218baf60903d9df069e181cf5802dc0906a58566c508d76cab7c386985d7b5893cd524d3b16bd527c855fcd6', '885c0f2961a2a35f0e3d79c81d5c51a2', 200, 1, false, '\xa02657a1b1b77ec4', 67, '\xab406e4ac4dbd36e550941aec15647b417055b3345eb3c1957fcd1dde4548bbf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 224, '2026-12-22T18:38:22.986069Z', 'cc62c47291c42839', 'legal_versions', '\x9ea51265bed11e9b1fe95aa921cc67d6e4333e412a4b7ac03d490e8db35d9315', '\x01d15ba918aefc45013f175cf9c263cacd4e4c3a54e0ce75acf45f6d817ad359b986c9996a7b4063f9ba51de7e5c286c0b4f6c77f73a2cd44934b1c14c68324049', NULL, 200, 1, false, '\xa02657a1b1b77ec4', 68, '\x5a3e4719d2856db76c56a50a39949ae95d2e09346e3e06550723949e44410dc4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 226, '2026-12-22T18:38:22.993256Z', 'cc62c47291c42839', 'legal_read', '\x9ea51265bed11e9b1fe95aa921cc67d6e4333e412a4b7ac03d490e8db35d9315', '\x0158014f14968485c11fd86fee7040b44e426d408614b6cdbed38110c4a043928dc1bba0bdea5fdf8d977eece885f1b7c10d392f908551af1bd4404b1df5e7b9e3', 'aea3ad055bb8a9aee555b6694e17cf5b', 200, 1, false, '\xa02657a1b1b77ec4', 69, '\x0533604c9d7aaf6df10d2612abb71957683e93c4eafe5bec2201dcca2ff5d650', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 228, '2026-12-22T18:38:23.004164Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x018e5ebef9145d1d5797a547e2a14586ebf60cd8abeb65dc3960dcdd0d418a78b9a57721f494188d067320cc1ddbbf7690af78d1b8620788f36925bee078380449', NULL, 200, 1, false, '\x93450d4e282306a1', 43, '\x1844eb8cee68e022cf821ed8c216e9b854ad532fa6fe3c9d098dbc0a7261bb46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 230, '2026-12-22T18:38:23.011169Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x4b15ec115809da69699f67a43137c4426bfb3cf30aa0012302929185500630c8', '\x01a176ed2805b49a0e37560b1d388f0ade7df2bf021263f53e47d31a217c8360196cd2e4d027707b264f88b36973ca3f87bb1a5e07d057e7350286b2e5fcd08f74', '0ce3f85d361834f26da952cb8f84bc24', 200, 1, false, '\x93450d4e282306a1', 44, '\x4f4824e52150ce4a2eedf86e8f9b00fb59b9af309eb3379e11d836ec382ee977', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 232, '2026-12-22T18:38:23.02174Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x78bec081749a891327cb65954d907c32cfe447fe02a81cd6136a69cfe3633a74', '\x016eefd87b8f875e44dcdc053d1020692204a552e65d7f8d07a5b8c7191a7f877bc22334bec9bfd9bfdc322719f601aec8b7c5b772dfff6c7fec4072d4b2cb00c6', NULL, 410, 1, false, '\x93450d4e282306a1', 45, '\xeb9c3c84e24b5470c864601131face976e8d987bfd924fcaa98e4f5cece3b465', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 234, '2026-12-22T18:38:23.028172Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x0192e084a733c2e968c3b33c96d4877e549ae678b40ec0181e9584a096322f44b7526ccad2b6f9b825d36591d0477c9644f0c7f9e29befbb50dc477d24587f6343', NULL, 200, 1, false, '\x93450d4e282306a1', 46, '\xd8c7022707cec372f48e657f1e2c757d5134cb98fb4ce2a746543cffbedd2c8a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 236, '2026-12-22T18:38:23.035019Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x3e2d822478119c548968a0b0e98255a29997d725aef71f4f1f82762864c2617b', '\x0189864f5acdde6481c798b4eeac64426f9ae98e07e184f534a8cac0518aac9c87eec957af754667cce3445d27ecd3b4d9b5d0914084e56152af0f0ddaa9a47f0e', '9651d8bc88f867e93c0a5b972d3f5c80', 200, 1, false, '\x93450d4e282306a1', 47, '\xfb70e7391a6f86a635ceac6f1eb16c0126d0bddc577823bdfea3cc5c22605391', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 238, '2026-12-22T18:38:23.043673Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x01bc6411a7f48728fc6ea8b9f4588607069bf7c5b4c92ac56f0489150a3676eb11011fe2fa82886000d6e1438b2769cfdebc72aae2ff586fbdb49a21ca2b44f6a5', NULL, 200, 1, false, '\x93450d4e282306a1', 48, '\xed95008aa765f3389aaa164ff9038894e89a6adf41bbf14c0ddc2e7acce05c5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 240, '2026-12-22T18:38:23.050736Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x015200fc3c316c1cade51504cb4a11ac82d47c201c00af67e0240235d399dc19986c5f2016ae9b379cfa6255f539f5361351b5f3a0b543c8aebfeb600dea534b34', '9853dcce9e2240dc1e09d201c302d58a', 200, 1, false, '\x93450d4e282306a1', 49, '\xd6a90edcfccc58c213b4146ee49dc29f46b6ec7faa8a989c69dccc4bf2b8fbbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 242, '2026-12-22T18:38:23.059369Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x0bdee970d9b38712d1693dc1749602aba441fd0b8bd188d2c1cc631fc3264661', '\x010166d78c6d72b1026b5ba9fa1aa3e93b606ff796b98319607d3ef9c25ebef0af0869d97f5983b92b42885f16b222f4a0ed5a9b17383892e1a8d4bbce613a4fe2', '555ee7bb402db57e8b22a4158bff499c', 200, 1, false, '\x93450d4e282306a1', 50, '\x82595a9a325bb7be928424e063e3ee28a13e4369eefcd9ef007a6dbe45bb76ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 244, '2026-12-22T18:38:23.068238Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xdce418c4b0bd3028050e906f233a166063acb4032be6138fdd202bd7c9d22512', '\x017721599216a7cad29b25c18184517e98754a5fdf8aea82cb71cd2a140cb686aa30d4072f28d5ffc5548dcbc4f58851d806eef6240df4f043d328eca4b5c96be3', NULL, 200, 1, false, '\x93450d4e282306a1', 51, '\x4646940f788c56ed8b1dfb1715500c53c114b0b85b5e081d437f4f3db11afd10', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 246, '2026-12-22T18:38:23.075828Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xdce418c4b0bd3028050e906f233a166063acb4032be6138fdd202bd7c9d22512', '\x01b49dd9a01ff4d7ef126f757f4947db7156e32fe0df3d5fcf8f1e6db7b9ce788a3ac765662f449b2db5a43bca3707011961be6384e36fdcb6357ac672379dca01', '38668d37dfe31f676898b2018a05062b', 200, 1, false, '\x93450d4e282306a1', 52, '\x48abf5c17a0ece6bb3134a12333d6669da6e128bf06f0c65ecc081b97831d1e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 248, '2026-12-22T18:38:23.085486Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x73800354d661290a9d662ac157f36163ab480aec03031458234fb7e64e2a9aea', '\x010147725e84f1f0ee190095243fea98078bb452551a7602c5804d7c3d875e2fb7ee7292a56a9fa0e8e92e56580ccbee55ce67c67e88b88b7be06fcee5480b0cea', NULL, 200, 1, false, '\x93450d4e282306a1', 53, '\x5cf8a0c3e13795381d4dd64096d75e44ee86626617c5f3f212bb31a00f72456b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 250, '2026-12-22T18:38:23.092788Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x73800354d661290a9d662ac157f36163ab480aec03031458234fb7e64e2a9aea', '\x014da292b12d3256cb9b95147a9ad6f92b5aae06a27eb3812d9503907708ff985bd508f2f6a827a0c666d0d64f7128482a717d67434fc04afb7836ec1f04452491', '6c5b3edbf5561335d054358847fbbbfc', 200, 1, false, '\x93450d4e282306a1', 54, '\x5ebc36f8e0beb2c7f4ac51ceaecd275545b6b44ee74834c8300bfa61b9b06284', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 252, '2026-12-22T18:38:23.10336Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x3ae72ef47ad21802c10ba8c1492c6085cfd9f6e79e20c9113ae4e58d0b351af8', '\x01cb8c4f90710db5fa39e9071e9f16ffa34882cd1c5e8dc5d2b984000cf5107ce090c0d1a8dce6b9af6726b8afc4f42e601b45c70bb675ec7a47904c9db5ceb87d', NULL, 200, 1, false, '\x93450d4e282306a1', 55, '\x3b6dada3d0d55bb4dbbbb9579eb878eba637a364438c6d979abbd94977b3f994', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 254, '2026-12-22T18:38:23.110376Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x3ae72ef47ad21802c10ba8c1492c6085cfd9f6e79e20c9113ae4e58d0b351af8', '\x0154480ced707c1a1686c9af8cd6fb32f27f2c87453a4579c1a37a7caf94a51e0cb39d38fa1e24f5bf8799d5bd0cb1d740aa595c50140b593af9960e97a2f0fe1b', 'd5e9d0e9164b166a6d023088ec18fc73', 200, 1, false, '\x93450d4e282306a1', 56, '\x544f8046717753dc844a14970a145f7ab866a02edfeff5279d3c50b1233e2ccd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 256, '2026-12-22T18:38:23.119119Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xfd075157e3b5f4b89a5a4f495acebe464bba26f88597f62335406ea6209d19e8', '\x01816a7830a9c75b15c10067b7fcf3b103396c6fe6fac60869319fc9b7a2431534dfce930a955755e5f9168db36865f7d0983821a70fb4879915a55f4d0f47fd45', NULL, 200, 1, false, '\x93450d4e282306a1', 57, '\xa434f555384076bfa0bd52663bcebb359411ba4a9a228b63784468ad9010422d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 258, '2026-12-22T18:38:23.126219Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xfd075157e3b5f4b89a5a4f495acebe464bba26f88597f62335406ea6209d19e8', '\x0188b97c50b242d553677110cfe8367b35d06f2ded4e2a73057c27045b8ae56a41301102f7239ebb5e245fc0db6daac40a759a2448c8d800329b5ab140f01fe7b7', 'c1806ffa3f0cb7c01364139d0e79e602', 200, 1, false, '\x93450d4e282306a1', 58, '\xc41ee78f4918613df3365e3f70630f09b0ea6740d68a5ba2fba6b125e937489a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 260, '2026-12-22T18:38:23.135287Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x6d6f5dc8ba8e683978c7c8e51c4665e724c176b84fa4f604ef59640c5b62ddc5', '\x01172671c1e4954a910cba773e4874bddd8dda9b09044870f245df404efc2c4db57c1a725d9a69ea3763652119ba8539038c7ef4caa2247f0acb579e55c8c374c5', NULL, 200, 1, false, '\x93450d4e282306a1', 59, '\x7b15f1f023715e8d2ea32c3dec77e5090039266f02598bdd8fffe44c159ffc95', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 262, '2026-12-22T18:38:23.142692Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x6d6f5dc8ba8e683978c7c8e51c4665e724c176b84fa4f604ef59640c5b62ddc5', '\x01c144202fc24074112602408c25fa41abfed452092a6cbf967e230c168cbcc396fdf034f8fe053c05dd240677682fddcc2b5ff5746c10992f392a97e49d89f747', 'eba05f17b7499334ad9055063f007ae4', 200, 1, false, '\x93450d4e282306a1', 60, '\x47c578d32f283900f7109b9e36e895fb28a15c9b6f427d95bf56df14bfbab6a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 264, '2026-12-22T18:38:23.15311Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\xc9cf9ce2d7f0fe65ac35d32edce94534520210fe12d41100f256369a20ea63a3', '\x011f43c7cd4c3408468a385d1163d798798189a886e0cb3b7bd1d3f9ab7ec5acba3b8ebe78e26c906dd3b2a0855b27dbec31b1f7d11bac26642b16d8bc18569f5a', NULL, 200, 1, false, '\x93450d4e282306a1', 61, '\x07d7dbf9e04c54040b79077cdc81b92dfb4cff53a6fac3ff3c899a02ab0a30cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 266, '2026-12-22T18:38:23.160872Z', 'bb572cd7bfcf3ad3', 'legal_read', '\xc9cf9ce2d7f0fe65ac35d32edce94534520210fe12d41100f256369a20ea63a3', '\x015dab203a536f496d6411ba261277d77e685556aaa6dadb0c6d57336953d7acd7c43fc5f2414294bae37df0a01e6eb7e0a103418146d0a78dcc5f2461ffcfc8ed', '8843339378d20f0aebe51ad87fe19afe', 200, 1, false, '\x93450d4e282306a1', 62, '\xc12e6fd36dd6ae4d13fdd6c0a31daa98cbc99aa97cc969c957fc71da3de793d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 268, '2026-12-22T18:38:23.170554Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x50d74dbcebd6a2ded6b230e7bf37721ee0a2e24cc40d1ccc5e3053e2d121286d', '\x01c3a05cb8ffc39c8531a828db63bf2143f0477b7795f622388529b1d9a3be1b74fc36002f201dbc3f3b884d0fa98395a46b0032850ba7b2e79b41456ad3b6456e', NULL, 200, 1, false, '\x93450d4e282306a1', 63, '\x8f798183ef24159065e585a36a50bcccc75472732e0340e4c875f9200fde50d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 270, '2026-12-22T18:38:23.177646Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x50d74dbcebd6a2ded6b230e7bf37721ee0a2e24cc40d1ccc5e3053e2d121286d', '\x01b28a5019fb8dbf0d56aec7d437c0daa9284f02ec1614adec450619db00329435fcb718db30fe265dcd98b17cbc19586a7b1a337584093484de56b635790ca9cd', '07ec83c92b52153c9d885cc69624f800', 200, 1, false, '\x93450d4e282306a1', 64, '\xb077006738ce0860effd89de1d17f9becb0c3049aae2442796449bae3de80419', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 272, '2026-12-22T18:38:23.188555Z', 'bb572cd7bfcf3ad3', 'legal_versions', '\x023663b486ecacd2bf6b1f0ed5952662931c5d9f89e8905a5982ce0621818f38', '\x010ed86ed7daa1f91478fd805c1a91bf4896cb7153626e9d657a4ac35a42ccf7f4b7f3dfc82f240f6ac991755eb6f25e29aa52792c646cb70d574aeacfdbbf66e4', NULL, 200, 1, false, '\x93450d4e282306a1', 65, '\x4a29cfbc1c43915a56c574b3b12c04ac1d07f7a81069f2ea9717a63a07d583a5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 274, '2026-12-22T18:38:23.197531Z', 'bb572cd7bfcf3ad3', 'legal_read', '\x023663b486ecacd2bf6b1f0ed5952662931c5d9f89e8905a5982ce0621818f38', '\x019e05cf31d1b058b7db38509a5f044f3ed8c8e2487a8f36e936a1540eb6fdbdd00cb2b69b71027e876800f4326c66c2384079aaf79001b0b5da70e6f1f20f1d84', '3e245e8782ab10738e50b731eb96b178', 200, 1, false, '\x93450d4e282306a1', 66, '\x24e88106cc552e761726392088b44f413f02b5c77b033d0b27accd5e71e50330', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xa02657a1b1b77ec4', 1, '\x01429af69f11a26e97518a6e9f5e9aaa043d20e90ebce0b975b7ee1f83cd53b15439d6090c0f2cad6b870263222224133e8400ead0ad7dd6c19d0b3345');
INSERT INTO vcon.audit_key VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x93450d4e282306a1', 1, '\x01af34d64860611b31ff370d92decc0b7088028057fbb9b756e001330854787b2ffad73a89f4031f44da8682024dda13dae51a39dfc7c87e228fe77f95');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x69055b5abdb10243', 128);
INSERT INTO vcon.key_use VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x4cd518917ec664f9', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', 2, 1797964701527778000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', 4, 1797964701712435000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x6cf25bb09c4e391b', 2, 1797964674805407000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x2de37744cdb742211461d61a1081db16', '\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x011db584e4548a6e087ed281962d5d3a58a66b2bf944312c8c1b0194f33e1cc3bc6b2e', 1797964692353944735);
INSERT INTO vcon.membership VALUES ('\x76bd97526cdbd89cfea437f4529ecffd', '\xae7247b8a912799925e3fbedee3a93ab', '\x01226a001be04e5ce0638531c37c3ffffead00acfb38da103873a5b08a387590e23bd466', 1797964694049750812);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x882c2a7ba501bcafc269c2ccd0081f34', '2026-12-22', 12, 12, 7401, 1797964701355541696, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xc9b2cbead1c51c1e640a84d0c655d4f7', '2026-12-22', 10, 10, 6237, 1797964701555059531, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x18f4edbd520b8d07', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-22 18:37:52.539125+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-22 18:37:52.586166+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-22 18:37:52.595525+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-22 18:37:52.596204+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-22 18:37:52.599195+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-22 18:37:52.603688+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-22 18:37:52.60437+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-22 18:37:52.611117+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-22 18:37:52.615803+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-22 18:37:52.61641+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-22 18:37:52.617674+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-22 18:37:52.622237+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-22 18:37:52.641461+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-22 18:37:52.64766+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-22 18:37:52.651288+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-22 18:37:52.660105+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-22 18:37:52.661823+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-22 18:37:52.66664+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-22 18:37:52.695115+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-22 18:37:52.695886+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-22 18:37:52.696428+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-22 18:37:52.698951+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'cad3771b3ffd38b07d015f194797ee64');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x8af1563647622f3692f81bea7cc70cec159b5345e05ffd314eb2302f49fd0480', '\x011d510185991390f6fb208bc6caaeef539b5918bdd78211eb4e5fd8abfaf1d87b7687c0c8', NULL, NULL, 1797964674829039000, '\x69055b5abdb10243', '\x01dbb9dfba318fb33798a6108cd115e2694931edc4a9e33e1fe08ac4ea4673addf3990c02efba2fcbb68cba18c70e9c04606f110a964fe88f9719b6b80', NULL, 1797964674829039000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x9d549236d4245825e80327c6121cc38a4b7e4c75767b24843fa369e05c0a296a', '\x014da43b614c6b7ad82c0baa16c5eac239f73e80078594540e45d9b06a6360c9d133712fae', '\x011332696218bb071ba1189871fd71349a69f32bd53349377238863c31ff8a', NULL, 1797964680889197000, '\x4cd518917ec664f9', '\x01a35f3dc686aad0f8f18e28ea201eb08288a47e1c5390a6d45fb29dd709153c5a3f28ff5d5cf0c8acaf3e172527aefe03069cf719aab4d626b550c069', NULL, 1797964680889197000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x323995baaef1c315');
INSERT INTO vcon.tenant_catalog VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x256859043969821a');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', false);
INSERT INTO vcon.tenant_lock VALUES ('\xae7247b8a912799925e3fbedee3a93ab', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x6fecd588f332585b365e90cc1c1a25ac0d3f1d0d23767e18e1c923e517b73b8a', '\x01de31b74efa7bbffc954b456a46cc42f0bdd31e3e1562637a744b00cad9c8f24fae48400694db1f09657c998c', 1797964696865444000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x2de37744cdb742211461d61a1081db16', '\x0152067e3fdcb2754760b8a094f384d3bc44527702e0fea969620bcb2d1ed32f926c2314a527241c9b28dc', NULL, NULL, 1797964689379154015, NULL);
INSERT INTO vcon.user_account VALUES ('\x76bd97526cdbd89cfea437f4529ecffd', '\x018041f882ca46b02677a7131bc3cb125cfeec9ef4652e8d44ebf98d3f30310093fefeaf5d52225bb944c0ec', '\x48eb61a5d0b79beea85e39cad0d253aca6a2bad9751d69f19052ea3d5caf6228', '\x019169c09902a864a67b995381289750c2c68fe2c86fb4299373f7b6cb5ece0a571ecdea10b6aacc88096ca3a6847a8eb5a79bd95f92c72f359a8655cc4bd5ca', 1797964690926278466, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xcda5c46743b566d944ef26af4408c0a002adce7443fe82b90d0a30bbe497b859', '\x0153786f96300222021fc0b7308dca7adc591f45474aa8b62453b891e3de6a4bb5ae11e60f14888fb1e487829e', '\x0d1f90222516da744d5b6ac5d541aba0', NULL, 0, 1797964696425792000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xc29ce5c7e07a7e3e577b3c5fb6e89fb8ff59a45792f1361f79dcad80768cebe0', '\x01a6c242fb912bfe4a2ee8ed4dabf63775b268c0d23d55713184aa56e5daae9707d9fcdd24bad7c06d636e4edb', '\x20e0ee86c60c332bc6f8d1f772dac74e', NULL, 0, 1797964696444505000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x7c421ef1e5dbb2bc697a5ac20fd7c0730a1aeddecc34e147ccb0b7af12c0bc9e', '\x01f6e836e15af27bd1542acc09953cec8b4076112f05ca3895fb1d9265f92775246f0207e2701277aeafb3c677', '\x609213d20f7439fc52fe5bfd838b7fa2', NULL, 0, 1797964696466012000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xf87338a6dc282e2ca45c5f89adffe4a72efa17895e0884429fb41ed58257678c', '\x017cb77ab052c00407eb445aefd04b11f508991eefd66b3586e59e6d378eed1a31c05a788cd471aeb95624af0a', '\xd59cbda16a77d2ee7aa3320e61dfe111', NULL, 0, 1797964696486188000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x435dbfbca6f49f6d34d88d168fe39dd4a57d53cbb652b9346ae62595ce5e97d1', '\x01c9cf2cb272a4aac6f436cc2528a25bae93070780d6513a8674d864fc538ca59fb7957285a7767154b85c21af', '\xcfd04cbe1dc37f9d8f05ca4240049465', NULL, 0, 1797964696292217000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x15b5328abe65e4c7fa726424c12c9090cff33d5f8aef17cfdcb9072b3f4b6252', '\x01cc8ab4aa515b23819effefc8dcb3e643c98dc3bb776d078a3904a6334e390d0a7c66c310c3bd60e171344630', '\xfddc17219166963b9699a7b9c16fc1f2', NULL, 0, 1797964696313964000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xde189729674903f1b3fbf2ab9b1a02e3a2c5a8f529551d2b2b82485424ebd820', '\x01a149ab6f60913f34b54823333297c0de44921e5eaa91711a6ee5b63b7a21ad3ff3e40c5063f7306956be828e', NULL, 1797964696544438650, 0, 1797964696332325000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x288417cdd3cf739bb975122a1fbda6019a763ec44c53ee77204540e45371e170', '\x01f9e52501ba9b64988b850af412a387f657fb0cb658d0df522902b009a2f5b0fe655a583fcb6453c3821aca27', NULL, 1797964696558730713, 0, 1797964696354809000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x421ac7e2c9d4d5580185f19d5d20282816704702df04a2c2d7ea443d75554239', '\x018c1fd28da8648a233f4998c007edddc5b68ef24e3b256deb48633a411e4cdd22d5278f5f71e91988c95c9f32', '\x885c0f2961a2a35f0e3d79c81d5c51a2', NULL, 0, 1797964702731655000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x1ade0b941144f5eb41250784c46c8c144413d6062af2dea56177e108932c6aca', '\x014368b761e47cc2b335ed4294c4664a6e22122bc6f464074fa5d772b72eebe029498231f68b41e7059fd7b496', NULL, 1797964696580362299, 1, 1797964696378671000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x239827ed3b4170f4c28240075aee3e89b77bbb2996b4a1a9bc289c1b45282e4c', '\x01104018db3fe4f7163eda7ef6b5a1d25df38c2498a2243d457de994d4e83ae9d9fc03a315f572d3439bbd9a8c', '\xd44dc1413ec96456be024f620f324adc', NULL, 1, 1797964696401056000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x7310e477280d989c02e829678eec13d600c72031dbb7813aae18ebb8ec91220c', '\x01b4e5354e1f28b6f15435c947c9d5e144c8060c26ed71145b4c5aebcd46dbf4a8844ee0fdbfd09d9ab4070188', NULL, 1797964696914340246, 1, 1797964696662999000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x82922073917f2d11d4ef100754855d410c8f367b67e36db86548fc1ee9dd18ed', '\x015c14861daf00978a58a5fd53ebb258eb866834e0dd9e1000e1ffcfa546c9f1c730fb553840e655218b1ada30', '\x38668d37dfe31f676898b2018a05062b', NULL, 0, 1797964696713938000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xb61e024b8e307be7a165c893b93cf33d65cf2a1d7f070085fe943d115a0e4d63', '\x019d867605dc71c2795417d0dcff8ac244fc257d587b3cabbfbbd253c81568f9f8d65a37105a7a1cc5e4a28756', '\x6c5b3edbf5561335d054358847fbbbfc', NULL, 0, 1797964696736754000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x430f71716641d980a363a5fbd7197fca410a642de765d44c0c550bd10e5deacd', '\x01fec12caf91513a313703e96da6703b8716e158208d1c2e063b42f65b5dc690f0409775bdc0fb3ca8ad61c442', '\xd5e9d0e9164b166a6d023088ec18fc73', NULL, 0, 1797964696761816000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xa87a3e861f96067421caad39d5bc926e516229e325e0ed2aab8ff558139f0946', '\x0192d5eac61debbf0f620d9b88cb2293e9e6255376816b80bf05df578ed24ac96526e72624bf89b18a921d6d5b', '\xc1806ffa3f0cb7c01364139d0e79e602', NULL, 0, 1797964696789573000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xb47c7db83c91d56bc732e29b7816ed797a0ab513bd94ce33a810aa3c7bfa8b96', '\x01c472fcb4b9b8a856e282aa770efb3a714125e9b50e068893850429744ed6e62a8893f2acb69d9c63b512341f', '\xeba05f17b7499334ad9055063f007ae4', NULL, 0, 1797964696810456000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xefbd2618121ae1716bccdcbd277e1497612f70f77ece6eada73f04e53cf1d982', '\x01019b73eaa24d5c0505a8b1ef7e8e83881f59bf93b0122794a98e5591d34eb3a51654925a45091372c4437894', '\x8843339378d20f0aebe51ad87fe19afe', NULL, 0, 1797964696828836000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x7bfd33f1b6c51d3505d91bb7aa4882b8a6c446652b05fec944862a2861de67a0', '\x01b13fb34f84286c53438b6acae6f0d476939d6da133e1b9be548e6f1e90c274e470eee0c47fb1ab56a7a2b427', '\x0ce3f85d361834f26da952cb8f84bc24', NULL, 0, 1797964696613760000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x24c0ac0c6ed11e482a3ad6d4ecb60b0807465cce16bdc57c0d333a4e1703e623', '\x013f118264065d351c45442f3bd13873a413291e247293833ab1bfaece02376b2ee4d81d3b36451bb88c621883', '\xaea3ad055bb8a9aee555b6694e17cf5b', NULL, 0, 1797964702747298000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xe8e178d9d7d70179cf04d1fc82d9756a2d46d2a0d4024c5aa9e3d44f5eeb4f57', '\x012bbbee18a9527024aed3e962ad4333c04af80722ad612d46a19191a86aa40fec1f9025f5112412d45310f48f', '\x555ee7bb402db57e8b22a4158bff499c', NULL, 1, 1797964696690350000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xd72377acd5b4ac99038a18a62b3438a33fbefd5c7d57ab0f4383febcb6692477', '\x0136773c0aeccab457d42befe9dcd183554e288be317ef321c1d214831c7c56f3c10cf948e7773543d0cf4139f', '\x07ec83c92b52153c9d885cc69624f800', NULL, 0, 1797964702761714000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xf0b3943da7841b1c92ff09b2d306c0dd8ff9b899352a910e21f37a46a3d4190a', '\x017e79c5e3d4a7d5c3c83a4a7ac5c49b096126bef4fcefc6f0d9213478bf71e08595a87cb71e516a229f94e5cf', '\x3e245e8782ab10738e50b731eb96b178', NULL, 0, 1797964702775254000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x9651d8bc88f867e93c0a5b972d3f5c80', '\x7310e477280d989c02e829678eec13d600c72031dbb7813aae18ebb8ec91220c', '\x018232f826734f3b71d5db94d56305910d56a21897d77e36828154f158efcb126149ed1c10', '\x0125e778247607d69216ae81e76f76a5829563158f2590d86c4777889773', '\x013c5c7b753c94058deb58843ce5bfbba823dd3f7bf03cd2c5ae7fd8c358efeb686d7a42d8', 1797964696662999000, 1797964696914340246, '\x4cd518917ec664f9', '\x018784a819d4f1ddf0072564b6935f4400eb8024aa83488cdfa842ae3838049a77b61f6556170bdb8032c17855b178e3de8e94a18c277e5924255c67a5', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x9853dcce9e2240dc1e09d201c302d58a', '\xe8e178d9d7d70179cf04d1fc82d9756a2d46d2a0d4024c5aa9e3d44f5eeb4f57', '\x01d5c20a1a7b86537adbba7e9d6b0c411929dd58c526ee27ff6b5aad820323bf261978ba53', '\x01b4c4c8a27f9bf5baa54a16e2b440a73376a36a0200b6e8260ce7308816', '\x0114738abcdde91a5f964d4fa0e97cd5a3c0b1e0a5fc51609ee9c2487b6d53a456f55ed5bf', 1797964696690350000, 1797964696947768000, '\x4cd518917ec664f9', '\x013286198db2c60eabc7859d85a3c57dd80892c917368054988938af6a6cba76fecb7635f9f708a27219e04935c006ffa9edf77a05326006095b047be6', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x38668d37dfe31f676898b2018a05062b', '\x82922073917f2d11d4ef100754855d410c8f367b67e36db86548fc1ee9dd18ed', '\x01a02092cc9ec8754f88ec1d1c62ce87c1f4e7b7c8a1846d8669d21b4acfa89e8e0a628581', '\x01489caba5c81b7cb106120cb41dbc8750488d51ae2f1e59b5c14240e79f', '\x018dd77a649d280c61abd9d0afc5d8e52849610b787e7c3b2a857b0666e71939354ded6d7b', 1797964696713938000, NULL, '\x4cd518917ec664f9', '\x01f90223b51fa926c55e6455a0bf5144e4f378b0b4755459dacbad3c83818ab0c3f54dd5063ba11e9365ef385ccb933658196dc5e95d54c9d4b5369f26', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x6c5b3edbf5561335d054358847fbbbfc', '\xb61e024b8e307be7a165c893b93cf33d65cf2a1d7f070085fe943d115a0e4d63', '\x019449fc0a64598da2e1738c7b7389b190de77cc98ef711cbedb05a928f92428b4b39424a8', '\x01472107b28a00f69e7a0fd7451f4c6dd6af1790098e622ac9269a413555', '\x0102246e387074b41a330514797c9abc25392145551352cbf7b232a09025d97976defa4e33', 1797964696736754000, NULL, '\x4cd518917ec664f9', '\x01092b469cbdad6cc0e66a727ac19c322cf067a9ced9c8bb59ecb89fde38baf3e113ab82441da2d8fa5acbbccaacef96613ca815df6ec892ff82168588', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xd5e9d0e9164b166a6d023088ec18fc73', '\x430f71716641d980a363a5fbd7197fca410a642de765d44c0c550bd10e5deacd', '\x0114157862145f7858767b55724db5b0d11aebeea9374d2cbc635937f36158bb7ccd18be50', '\x0192fa3a57d3b5100d644a0a1a3087c72a7d0f33aef988146e60726b46d3', '\x015d011be89cbfc6e5c6bcf8971400bc11600116436b5caec903b98419964eb254fd749f31', 1797964696761816000, NULL, '\x4cd518917ec664f9', '\x01441ba850fe5f878e17068688944c67f66c42bc1c5b30e507f6c2f588616e6f15f1a63e8d7225dc55859059030985d5b06f0a4876feb2aaeec91a8870', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xc5d052bee899d24f1fbcccfefe42e792', '\x435dbfbca6f49f6d34d88d168fe39dd4a57d53cbb652b9346ae62595ce5e97d1', '\x01bbca9fa38cb0eaedc8c958b187bbe460b1666a8412f5ed012f6d8340daf62345fca56f51', '\x011f2438ea8b928ec1f9a7850e0dc63618be923fa0d0b43da8cf884eb7cb', '\x0170e925eeaa587333d40421224f280dfc7d054605937b087dd56abf57c9ef2a414788af8f', 1797964696292217000, 1797964696509394000, '\x69055b5abdb10243', '\x01ff7ade19a69993c15f0d557add6250e3484b174c11fa7e5f3357164a7760804528cbc1322ba624d5ad40632a1d47a000d7cbf017a6b4a21c0105a18c', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x4ba75a8a572920735488238de1554e09', '\x15b5328abe65e4c7fa726424c12c9090cff33d5f8aef17cfdcb9072b3f4b6252', '\x01d69479e2c9fbb9acf68be7c7ff23fb051920d902f5e5f94480a5366292d4b951763b5060', '\x0173f815294771c7b0b5a5a18fd4b34896f5ba4101f33540a722dd141916', '\x01d9c7dfa22db00080780f18ae8cc1e885779d2e6c447771eb156e61af7fb05e5122992152', 1797964696313964000, 1797964696532623000, '\x69055b5abdb10243', '\x01a71a83da6c7e8ef7468cb3bcf385286619430ad37ece83715fd77d36a6e155458af203d51b93f98818ce6dc392907af1c9afb2c31ea8d6030ac1796a', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xf6573ab637f0230e2b39449e11e4eb1d', '\xde189729674903f1b3fbf2ab9b1a02e3a2c5a8f529551d2b2b82485424ebd820', '\x012fa2f06aad15e7373b197ef3f11650789a63f9d8eadd2e224d4e7b79e1f39e32ee7120a7', '\x019c2886b0f3aba1ff2b5c7c6b2c341e5d783613c613725c7cf9182dfce4', '\x01b4e48d8f9f0389e0324e50eca1b8f324d05d8dff127beac75823e4d9af976434b57e16fd', 1797964696332325000, 1797964696544438650, '\x69055b5abdb10243', '\x01ed177792d3591b6ebef6116fed8cfd60e3410fdc0c194199ccaae00224213bfe4f4670a1791183f5a33b03b4aab3dfa056db1a3652a03e9af452a1a7', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x2334600433610f9ea20b2017640c9b7f', '\x288417cdd3cf739bb975122a1fbda6019a763ec44c53ee77204540e45371e170', '\x01b8cd981d6b11a5aa4afad9c3b4b353569ef89b1ef2ba73629fbd5b123fc21c4e04297545', '\x014646eb7db91d2db711ee39273699f26a69a65c4c66b21776cdc4cfd903', '\x01144488dcd8997840145f752210744b1b9bc02e3fae0a7c797cf4b685b1aa907a8450ed45', 1797964696354809000, 1797964696558730713, '\x69055b5abdb10243', '\x01ccbb62654062e38133990d8530a8da75d28940ff2c426936f2f872a2c95742ede251310d070c54d1920daec6654dddf710a6a4447e9ddb35a01dea8d', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xc1806ffa3f0cb7c01364139d0e79e602', '\xa87a3e861f96067421caad39d5bc926e516229e325e0ed2aab8ff558139f0946', '\x015bc3ff70c627791d83fe6c08ec6fa81d467ff489254ca7a1bcf6645d3db37cf4abc1c74d', '\x018ad8278541eacb3e1bd3ea5863d192565a23ced64008fbb50d3b5577d2', '\x01d7c467a8722bd4f1ea8cb99f0dc62f82486cb9e3fb5a2a395fe0ea3db482c92d2bf525af', 1797964696789573000, NULL, '\x4cd518917ec664f9', '\x01e92bda3518636a71438dcabc5f27708be9af31bdcdde263b614c2b2a5aad48005b99e1928e5b1c87d91e73106a2ce89e609f7b7f29e2f414b267451a', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\xeba05f17b7499334ad9055063f007ae4', '\xb47c7db83c91d56bc732e29b7816ed797a0ab513bd94ce33a810aa3c7bfa8b96', '\x0103073360915452672edeff443eda128099af974c0a37af6e2ee741b6050fb591d5a6b9bf', '\x0159178e23a7efb38f2b7608ddf7af832450c8da5ec2899f2bdaf0927e87', '\x01bfba6166ff52eb726c1908aa48c7284d266f6a1673668284071e27d133c04acccc7c42e1', 1797964696810456000, NULL, '\x4cd518917ec664f9', '\x01b69df090614540ddcce35760910aa475e494462858f48909fd2251325b81bd4a2e40a297ab4bdf61787679db9de286196eb19a26e5e727851e3f9ee0', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x8843339378d20f0aebe51ad87fe19afe', '\xefbd2618121ae1716bccdcbd277e1497612f70f77ece6eada73f04e53cf1d982', '\x01ec2c2a7aa0d7f3a4eebc64041c3539c717707f67072897c9d8c5450a007fd6adc7701147', '\x015e660712cefde3a0f2b29fc6d0350827b814ff5d83848ba92ba8b50f34', '\x018b25c1967679c4efb2a806177b8ac9da07b99e4ca0592efcf5f639992493d53b8d10dc1a', 1797964696828836000, NULL, '\x4cd518917ec664f9', '\x012d84b2bbcc8508219350e4452cbc09ccb89ee101e006e159f2256892eafabd86da3434505a6dba804b060c1306b5aa8cbb5df150b20d65735973f2b4', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x0ce3f85d361834f26da952cb8f84bc24', '\x7bfd33f1b6c51d3505d91bb7aa4882b8a6c446652b05fec944862a2861de67a0', '\x0151501fb98a8af1997a85e360dee328b614da2300a39a8aed126ad90c1c59352464426ff8', '\x01c079b8ddeb898463cad93ae7042024b0f3f725ecf9c5ea5b255f3705d4', '\x01c22ae56ffe820b47f0bda938080fe802626894ba54d8890d614a9e23671ffe95509a31df', 1797964696849850000, NULL, '\x4cd518917ec664f9', '\x01e8c33bc373e98f48a9287a76afdbecf16ea84d2713f6180f9da3a4f50529b535ad1e108088b297156f6b02dbd3dd4b10404374926b1865f546f7aeb1', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x555ee7bb402db57e8b22a4158bff499c', '\xe8e178d9d7d70179cf04d1fc82d9756a2d46d2a0d4024c5aa9e3d44f5eeb4f57', '\x01bf38802b97ea862685e0577b2d95ebd7043730678b8bf7beb4052b676e99e75643c1e707', '\x01c8cbfa83767dff9e835d5ebb70398d55c216743c10d83d6544c6ccc882', '\x010f56fbbe54a5f0262fbe28186571622a4a86514f6e60e9368f3559bc4eb715ec3bd5cafb', 1797964696947768000, NULL, '\x4cd518917ec664f9', '\x016dd636032561328f0f27590195a57f46f128d0c64f88f5794fa55b7d2ff6793c9a536c2a51136170fd72a732957bcb36fab5d744eae583672ec5d41e', '\xc9b2cbead1c51c1e640a84d0c655d4f7', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xee37d70952f7035a7738d7d9bd9e85d4', '\x1ade0b941144f5eb41250784c46c8c144413d6062af2dea56177e108932c6aca', '\x012c9bba9305601c7696793d9909e478a04494f7b1b238756fa78bdfd80b2ffa2c2c67dea0', '\x01f736f2021911cccd66885e6228f1ff0ebab07b1a224712840f4a845ce1', '\x01ea9d5cc49f9c0487e764803ba1e72700ae5ed2777bcaf26025892e43817bc123053ce591', 1797964696378671000, 1797964696580362299, '\x69055b5abdb10243', '\x01daddd06476e6135c738ff2e3b0040f4b00d748c40150c2104067d4a1b75920f93a555a3c9eaf019d292495be72f6062c7466ac37f2ef41366ad7bf9f', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xd44dc1413ec96456be024f620f324adc', '\x239827ed3b4170f4c28240075aee3e89b77bbb2996b4a1a9bc289c1b45282e4c', '\x01dd9b5dff4bccfdd3b3144d82248624528ebc9537f5c92442af74f137366110311701fecc', '\x012f3300ad85774388606d7441d08a909f5c5bc0c090f95e124b604e20e0', '\x01ad02708826bf6c136623dad08db0f320f69f5c1f5027d35dde93c99999e2998070190419', 1797964696401056000, NULL, '\x69055b5abdb10243', '\x017c08d0d066b01af75c60d401dceeb79d9ed6f5c6b8950a7ac7bdb65843e24e7025ed6e26952d05438826c0d7d42795566a27a267ef74e4c1476c2a8a', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x0d1f90222516da744d5b6ac5d541aba0', '\xcda5c46743b566d944ef26af4408c0a002adce7443fe82b90d0a30bbe497b859', '\x0147995e6dc75f6c8749e79268b6fd19a40a68e77a2755af7dd6c5d711eeebe178091cf79f', '\x0169f62ee042ffba15d9ec374724baabebe112759a75f81dee8b5f93f81d', '\x01378cc8d162281c8b90f9e75cc7405685aec0b91bbb152d075621defddb820f4ae1f4e041', 1797964696425792000, NULL, '\x69055b5abdb10243', '\x01062b70d35260ae77fb8e774833968abcdd54a3246b8d8339fb8a7a4e3d4b50ccd540b1e6ab067919108200554e2291ca64ef2cb7d5954f24791ab34e', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x20e0ee86c60c332bc6f8d1f772dac74e', '\xc29ce5c7e07a7e3e577b3c5fb6e89fb8ff59a45792f1361f79dcad80768cebe0', '\x01e798934d19120ae1bcb46c599593bd0fe548f623db810f57d1d18a91f817e3651f02965d', '\x01357cace93ded0fc9ced7a79cd1bffb6cd022a83bbfca706102b832fde7', '\x01352f6a9bfd3b37f0f81fb298c1e74cdae5ff0956c26e72a278fcf7e5172a20cfc0a7ee86', 1797964696444505000, NULL, '\x69055b5abdb10243', '\x014f0cf805169363bd633433e549d0e9e665f70446bed2869c3e109dd4f209acd66e005bc86ca05fde0ec05b056c2ffc8a365c8bd33146121f30148a4b', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x609213d20f7439fc52fe5bfd838b7fa2', '\x7c421ef1e5dbb2bc697a5ac20fd7c0730a1aeddecc34e147ccb0b7af12c0bc9e', '\x01672a236109cf6e3543a64ccad70914da00b3a45f80ad2ca36cb889b8a275add8ac35e659', '\x01ace7c5dad40903f1abcd188c74c3246eeea90781d4b6fe3170014b672f', '\x01d51216f19ee20eabd604fbf9fa097059dec033f6858a37e222a4095961a7036640b5fe1f', 1797964696466012000, NULL, '\x69055b5abdb10243', '\x01c32888226dd4cf5a32861442e1e695803da442a614b29fe0756f89eb9563cc6dd6ecd3828cd4dbd9d17083e523ef49497fc8bebdc71639026f703a0b', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xd59cbda16a77d2ee7aa3320e61dfe111', '\xf87338a6dc282e2ca45c5f89adffe4a72efa17895e0884429fb41ed58257678c', '\x01a2bedb690dd9502ae795c705ecc99b41061b4e927e88eda739e80d3f913d6159def7ba99', '\x01ceaf1c5c0db77615d1d618733a08c466881c52f3c77848989b52872330', '\x01e640df8cda6a52a999618dbf244f6cea319cbc05a81295173df1e72a8390dca60c4c68c5', 1797964696486188000, NULL, '\x69055b5abdb10243', '\x016baeee679bcba7d45f59eac3ca27c91acfc568fd47627ec16bda6fdce85e0b005cf0e4f1864cc8470fbbefab1fa675eef3411b48f617551db7e5f238', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xcfd04cbe1dc37f9d8f05ca4240049465', '\x435dbfbca6f49f6d34d88d168fe39dd4a57d53cbb652b9346ae62595ce5e97d1', '\x01910984d184052548b1feafadec38ea5123d4f764b23cc493388f7cb33a4aa7f8643f2bfe', '\x016c57615196eb76b3e0b1eb1b5842b550417f44a2bed3308ead34408220', '\x013971dfc3fcbd3fa4bff16f553170b3bbd6c66e1f61554094c075aae714f331f47f34266b', 1797964696509394000, NULL, '\x69055b5abdb10243', '\x01f6a256be614cdbec8b5f8182ebd79c5aa92745b9983125d1c01f712ce9f0287e4dc12a71698ed4d445e2bf0d6ba76d59a6b90e9bd829b7306a1bda8f', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xfddc17219166963b9699a7b9c16fc1f2', '\x15b5328abe65e4c7fa726424c12c9090cff33d5f8aef17cfdcb9072b3f4b6252', '\x0117a7a43f4f2c8066d2cedbe51de4d6e6a4c4e81ab2db3d7d36e1bd436137719ae43151f8', '\x0144f448688ec099cbacc72798aafd14538a207dcbfe9f8ca32b243d4068', '\x012822c86b54e295346c5928bf4d6f482ea0c32b8dcfc16afc499f04516553a82a22accd6f', 1797964696532623000, NULL, '\x69055b5abdb10243', '\x01b6b628942c301d4c00dc68e3481d19873e72ece78045999b85249035b1e9fcf11aeeee57a4ade010a9ee18c0a43117994e5edd4124f5f96e80a225de', '\x882c2a7ba501bcafc269c2ccd0081f34', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\x885c0f2961a2a35f0e3d79c81d5c51a2', '\x421ac7e2c9d4d5580185f19d5d20282816704702df04a2c2d7ea443d75554239', '\x016b50bcc1119f0731d09b32b03c18a10de0a3f7330e1e2f713b0b76d9f0a66ee64d6e33e1', '\x011f1b83e0a6536b917a1587392b0329f61be2b987d8d9c828aea78b7454', '\x0162a706ce82f83857e5b9d64ad443147477896b61e309ef5f8808c68d2cf7a5c817f99b00', 1797964702731655000, NULL, '\x69055b5abdb10243', '\x01376124c5265f3cf8ce96f3d1d701cbb5f8c8c9d04b0b9e6232875fd3747b0fcfc45df11c1810034d0f9eb4c675b022e79007deb60617585d2c3219f5', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xc1a3488e67d6ba9e04a1955b7ebf3971', '\xaea3ad055bb8a9aee555b6694e17cf5b', '\x24c0ac0c6ed11e482a3ad6d4ecb60b0807465cce16bdc57c0d333a4e1703e623', '\x013a8200a9f4368e78f268f2970c054ef4f82ea2a2d3e72dda59a31f514fc0f712ceb6a193', '\x01ea58e92b656c9cfba441ebf84bf13cec2d2e67755b2fc8d9cc9d0ed8e3', '\x01dca729e67d3303dec11b24e61259da4942c4962d15c0a340588d2269c4c0bae6ad1292b4', 1797964702747298000, NULL, '\x69055b5abdb10243', '\x01da1f2e24123403a3e28567ce11ef2df8e0664f417395acee7570ccee04e0a077e814d1773b7c5968bf382aa41caa4ba7207658e9bdf563e320dcb61f', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x07ec83c92b52153c9d885cc69624f800', '\xd72377acd5b4ac99038a18a62b3438a33fbefd5c7d57ab0f4383febcb6692477', '\x010b4104fa1a178d897167ac806224964054d754d0699b336f79aa9f77b2691319f3b867ab', '\x01f84c1b5163140f54ea0a53f15866bafe81476f3b67d43947c504ba2f8c', '\x0180dfea296f557916029a2153f718d75690d27f1588c547894fe7183c97a012aae950ea64', 1797964702761714000, NULL, '\x4cd518917ec664f9', '\x016ef93ebb091d3196078929a65ce42557fe5a3d6528e7938f5364b8d801be940eccf9248eae1494ac021dfdf53a38f8cc772f8a3404088b0390840d7b', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xae7247b8a912799925e3fbedee3a93ab', '\x3e245e8782ab10738e50b731eb96b178', '\xf0b3943da7841b1c92ff09b2d306c0dd8ff9b899352a910e21f37a46a3d4190a', '\x015e084e3b7e65c2118fcf5574425d1400ce65dfd24d01f023983620cc8c386112c94390b3', '\x01fe6acc95d2e8146328ad061859b639bd1d905a6c267f69353f865dfce9', '\x011d8e3628ae14b428eb2e9d28a1072071f40094bff8f2baa91cb67329633e40e999fc94d0', 1797964702775254000, NULL, '\x4cd518917ec664f9', '\x01af1688980a12bfede46f2c8bbc2839d6c061b9169b6c5a6186ff16666506a6c468a2d3601adf7a0cce9197b8453a00a0cf88af17fe44587efc358df6', NULL, NULL, NULL, 56);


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


