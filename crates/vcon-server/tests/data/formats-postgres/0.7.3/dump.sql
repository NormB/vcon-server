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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-26T14:40:55.976221Z', 'cli', 'tenant_create', '\x8bba91f82e7551d4259385f40b8f30957b08e19f8a44a2a192b824e2498f9778', '\x016cc266195830b2bcd7705e745b5d1f38dc0b516985e3da62861376b4c73d39275c3cf84d0198dd28c03047b649e3cee6ed978c8e8f765b575f1f4d92', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 0, '\xba32c45fef9ea40cd9419dcf6e3ab8a5e7a58d9db5917c1e099b2b4e996f7bb3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-26T14:40:57.134135Z', 'cli', 'key_create', '\x1faa60c8b4c6b67611018f14f3fefa4a03defc4c6bfbcf7c6858444d2666a72b', '\x012d3d58ad450a9b7e7e8ca745933487f1f402902dc8187e9ab7ae31504ebb385294f432afc160526a452b5e82', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 1, '\x0f7342c1f86c094383508ea9d1c46e46395f579761c9e4d8b6565fa1ad7d80fc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-26T14:40:58.422611Z', 'cli', 'key_create', '\x585fdb0ba99bf3d53383ec8731f5d4ba0c84bd452ab00aa57bf463ab7dccbdd3', '\x01918f4db4bde12489a8be1fdac7eb280a1c2d95b33bd722d0fa356b94e47192481f9b4ad785b92b960249c63d', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 2, '\xa1bc9a1a74f97aedde5e7ca9e71d66a161741d83b86d3c6d0b94b89bbc9302d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-26T14:40:59.780886Z', 'cli', 'tenant_create', '\x4106de731af41cabb37c8d753f508a83da4f354a20930a24aafbfde09c755b21', '\x011895be9f21a42f7aa804f436b724adeab226ddc5e9c51f0ab40d452d693671116eb54e13b1eb5914c66033ae27e2f4040d5f4ed2df844405eb262cd9', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 3, '\x6a69066055ac5bbd762943bf6814a233b3dcf2cb743eadb3c81d44e2b90ad58c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-26T14:41:01.019051Z', 'cli', 'key_create', '\x260aa08ddc93968a87dcc0f004a8b38aaec47eae57e42d647da8677d9b5551a9', '\x016b1ba440cc294d83ecabcd295f44b493824226cb4112caafdf1a1d3d92fa2ecc3f3acb0402293f7bae1fe208', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 4, '\x23b828118ff3a00d64ed35dcb1d2750524218021718c7b369b238a5f6fc5b81d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-26T14:41:02.145067Z', 'cli', 'key_create', '\x6a2fe46b805e24a2f297f9a77122eed986a291ae9b38484a558f3d50b1dec632', '\x01b426f00a5f7203c49e830039894fc8657cf53780532f22391855c681f8b739f1aa0a8ddb467eddd278ff5f78', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 5, '\x265247fdad427021e91960b5302dd7e5b8679f68bdcc24af37a2f85a06d6cd42', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-26T14:41:03.252941Z', 'cli', 'key_create', '\x303c69360480178b963eacfe0d8770ce70dbea6e79500fd5105f44a3ebbe8226', '\x01d5401118bf04cf39a5e94eae31430ca3ccc2fab193da4efecdace8f7e293d2e519983cdc860f001219f5a509', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 6, '\x7230dd8b4ee570b914cf9e85f5a1e3b26b592906311875abfb88d27914a18887', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-26T14:41:05.467074Z', 'cli', 'user_add', '\x4a92e55c1762bb90439531c8c5c571dcb1f4acea7e5d3dd57684ae517781a851', '\x01b27d79b9a9be5e7ffa62570e026284f1164230b0da6848e16cef458cfb01b6ab684d0621a520fad5a092170120aa84ac6b3a9c317e3e73ff8e5b46c0', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 7, '\x47df9c7be5b868a759f46ae5ed43e76152d8d69b8668e903feb62ef015bad1f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-26T14:41:06.636038Z', 'cli', 'user_add', '\x23f478ba8a0cf2935fb8a4802b7386bcb860bc107fa758575ef6d78de43d4504', '\x018b6b1f910d902ea8dcbaad58de6ba2713047ee463e1ccc885dfc068bd8c5d0d2ced03709d9be1f33172e1f0e6b05d613e6c121d191ccc976c33a44ee', NULL, 201, 1, false, '\x3b6bfd3fe4a0091b', 8, '\xc77c6aa3fee0c8ad1318218f2b5a1eeee63298896f909b0ce68094d1a010d2fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-26T14:41:07.770323Z', 'cli', 'membership_grant', '\x0894d4ca49e4b27e5672102e8d164328b0c86964ad718accbeb38236a966e22c', '\x015c977d48027a3ecc0bc86e9ab446079dfa407f74bbebf33ec9e8c5fc1f2f375be83c08a6973042d2bf01913811c4b3d2f4dbb0f5e66778f65587e69689aff65249c2864a25f93301108cdbb56a6443a80152486b4376cb30705c306af83b88ab2f204ac9', NULL, 200, 1, false, '\x3b6bfd3fe4a0091b', 9, '\x659d62bd745f02d36717680c003ebf15cb9276c3737f4b32c488dc6ef0500e4c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-26T14:41:08.977314Z', 'cli', 'membership_grant', '\xbf36043b7efd6f4090df83fdfb3f781f5315ecd31454180b67cbf5357ce5ed9f', '\x010168c46ab9c42c0b8ae8230be46d858585f2904ce7d234ff95eb265977f2c84f02b5c31827aae43228658b2262e437b6a4c49aa4c2b51905fcfd27bbe0ae16bd2fa9d6875c8d39fae36f2782a835d4fa7c27e639801777f706d14277a9e55b89684a5059fa', NULL, 200, 1, false, '\x3b6bfd3fe4a0091b', 10, '\x4c2f2098a813d46f0caed88cbc1757a31c0e58f631467b10aa42af84f3028124', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-26T14:41:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x3b6bfd3fe4a0091b', 11, '\xb5e7ef6f8ebefa69a4a0a4df5852426808bdbb46b61e11e4ffee6fdca5249ef5', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x3b6bfd3fe4a0091b', 1, '\x017f0a569e24fcbb1bdbec25bc98ed7a150f6b75f9351d7572d7804667474151d85300f9c502ad576cb6dd6c4447199588049436f1566872fb7b0328c9');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x653e0423ba8f952b', '\x5c4e3277223b8e4bb7927b3ab5455653', '\x5ebe202cbedcfa9ed8b03d90dc54df60cc17aee4d6287027bd8779170ad1ad5e', '\x0130635a9bd6f21a915b5ebb7db3c761db26e3607bba367462dc3ba837ba952da2', '\x013b254072445ee0f2d69f49c4c72af7084a4c44b0bb156eff3898091d572cb43620d92fe41881429f091273', 1798296058422611000, NULL, 1806072058000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x7e6d451e0beceabd', '\x414a8a151d41d81ccf2242073cb9ba55', '\x82bac5a3d6ce1d7a3bbe1e33a316a7d481b18e26cce925db81f0744932a05582', '\x01077a0f1323bd5f1166c6cd3d2d1bb65863f331a4d5949069fa46f1916afd720d', '\x01ed62e24999f8a8edfc4defd73265b0d7cd6a502f025d29aa4c0c4eccddf6401e5a26bed4c7aa192f82c708', 1798296062145067000, NULL, 1806072062000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xdec86a95d3d974b3', NULL, '\x52801079cf9624005f9a87d393f0dfd2097b3d6cab8dea326aea43950ba41f49', '\x0170599e20e455adc2d334f181c0e31f9c6d8c84cc79b5034bc570548f676712f432', '\x017f211f0b78ecdb26b21263d33d5b22d8541d997e5e6ad2bd0ef97d7292b897', 1798296063252941000, NULL, 1806072063000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x6b67fbaa7f0dd507', '\x5c4e3277223b8e4bb7927b3ab5455653', '\x1d4bee114135d6f05f2377c1b588ca7fce4c57222d1efed9cd61d5ed5d9b017b', '\x016706400660dfa1413b6fb66f4ba599c8a82fc9119269deb52d8cdff046fb8901dce227bc1e2980606c96ff3d85e40044de4d4e2a35a17fd316', '\x01aaca2d6ee09f21d34b212d9e48d7507e2908d47ca297833b11422f52d91ceb30bd2f7eca644fc2aa89f786d3a6', 1798296057134135000, NULL, 1806072057000000000, 1798296060000000000);
INSERT INTO vcon.api_key VALUES ('\x7e297e26afa972a8', '\x414a8a151d41d81ccf2242073cb9ba55', '\xc83ec01c879debd0f93bd4634fb67878d3045f56e51f319697013016e19f89cc', '\x011e0113a0860849ddcb1bbeb7142924f46836c0358219c4671914808dbac1531de4688f973e435c98eb0ec75cbc23c5d7a55b55061f3d6a6684', '\x012941e1eebd49f9dddcb34aa8d026c0480180beafb7dca7c8a69b14bf8894e6efaa1740cc425644127fb78cb155', 1798296061019051000, NULL, 1806072061000000000, 1798296060000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 2, '2026-12-26T14:40:57.141388Z', 'cli', 'key_create', '\xe490b747639d0f7fffc069565d344f896cb6a9a7e6cc0203564bc42882837812', '\x0169abaf9931bab559d62aa466a125f4bca955765cba635022bd5033443c9fcb55462212b2df48fc72c0af4fdc', NULL, 201, 1, false, '\x2d3f139f52c66b3a', 0, '\x57d84c3b35d3c71843885681636b22f16b05aad776485b3f838e84428a661b12', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 4, '2026-12-26T14:40:58.430162Z', 'cli', 'key_create', '\x3d904256f40b1b949ccf958cfe5bd6f4f82020222e2d7eb853b5af1888a52a21', '\x0187fa70d70c313b8605a32f8317644a258f0c51c555e47d8d472ef94010b69aeadec33b2ae174b0022d58af0e', NULL, 201, 1, false, '\x2d3f139f52c66b3a', 1, '\xc936b15d0973bbe20b3301a1eaab900ce9a30bf38a03dd161091ca7a375c6993', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 6, '2026-12-26T14:41:01.027528Z', 'cli', 'key_create', '\x65856f2e9d08c919d39500120d58184ea37f5f6d4060f78541279ea803eb0733', '\x01efaf62d472532c277b2a81c716f13c2f967d331366cef0e872d8af788f0f503b91341157ea8bb89ae5c72c3c', NULL, 201, 1, false, '\x7cd7d130876c24db', 0, '\x5a369fb5d5b8de04bde6182c83955f4d4eb53516be953a20ab19aff1fca7789d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 8, '2026-12-26T14:41:02.152228Z', 'cli', 'key_create', '\x5113e8a32c4ec216cae2d89955a2d09e9171e376e0989096b595a73e05c86ec9', '\x019adea6e46985e20adb5e46a339a61462431fa3cfc017122888187ffb5587bfe66888e9bda53fa0859abf4d11', NULL, 201, 1, false, '\x7cd7d130876c24db', 1, '\x7bd35b6245b8e77e44a4005e6dfd3832705bb39a7247485d32a5428c9cae4b3d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 10, '2026-12-26T14:41:07.778317Z', 'cli', 'membership_grant', '\xcaaa80f23e32365348e5eaa178ac8a48a93357a6b09f91f85ea91097c2f32af2', '\x018fee0340a6bae75a932c1d3a19da0411001a81105adadd673f21fc1aab1eaf3e02bb14792a35cd976a4b84a2d91173caac3f7feebd7822c1e97186cc4b60e06c6bda02a55741c6d3cbe4ebeb9f0dea5c4454cba3c55ad5085645768e3a9a3ce9445c9273', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 2, '\x32bec35f7b3c3b4254737cc90a68c78e63d96f8882e06bda539151ddebd2ccb0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 12, '2026-12-26T14:41:08.984993Z', 'cli', 'membership_grant', '\x7cf2e073eb4412b20258e5067e400c63e7ea5d970dcfd64b6300cbb032b696a8', '\x01834bc01073f5e987df0a54841e8f668c168b636584d32e6cb442006ee56d0697ee5aa6445f8a0db74de4b2ade8cc6d2d862d376af36dc615c4840fd2e64b16a059044618d4915b87bacad714273453405a596f1b363264d0647f719ec57d1e9b3bea8420eb', NULL, 200, 1, false, '\x7cd7d130876c24db', 2, '\xc85c87e141e5e1fde76e649eefe0d987a1c8af3bbbdbfc11594c07195e903443', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 14, '2026-12-26T14:41:10.570201Z', '6b67fbaa7f0dd507', 'create', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x01cdc2cf478960c6ef81d1acb264a178ddf68e0ef7cf29af7ab93bb90aacb4bbdcec7ad3e49ee3cc84e35c6aa80c4d00b382d08f41894f64229731e2293769fba9', '2fd961ea02551cd7d55c6888a2dc6989', 201, 1, false, '\x2d3f139f52c66b3a', 3, '\x15c4669aee9dc9f3a46776fd3fc26d0fdcc6bc67bf57d5cc6e49f6ee4a40a634', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 16, '2026-12-26T14:41:10.591452Z', '6b67fbaa7f0dd507', 'create', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x019bef24159cd6adb00dba5048bc4fe7ef2491c789953c22beda93149ed1fda174ed9c6347ef7a36ce22012e3d119d1b6efe35fe007fe28a2575cd7d88e5c3d92d', 'f3df89d52919bd2e57865f389fc9ef0a', 201, 1, false, '\x2d3f139f52c66b3a', 4, '\x83289595417adaed7d491718c2a9269f7f4fc4a2707adb174e08cba671d8bbce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 18, '2026-12-26T14:41:10.622032Z', '6b67fbaa7f0dd507', 'create', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x01d841fca05b418039a3d2b1609f0cc20004dc88680e8217f2b46c536e4e833d36258fb724f438370b5851208aa29fa8a5525b779d2b0684f2908ff508662d73e3', '49bc4d03a8c939859ab0bed4344535d2', 201, 1, false, '\x2d3f139f52c66b3a', 5, '\xf6c369d9a92ad3f4c97e1fe0e65b5f26ac2a437eef4a41a2290bdcd5af3319c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 20, '2026-12-26T14:41:10.657109Z', '6b67fbaa7f0dd507', 'create', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x01c922782e9f28057758d50883fbf7e0cdd4f94379c23c83ae8cde303816b87b59a4b578660a8d0675c5fe1d7f6a9802754bf94c920701bff0dbaebe718f9a3a69', 'f57a7972a996665c71bc6b21042b2dcc', 201, 1, false, '\x2d3f139f52c66b3a', 6, '\xab2e7e223ee3fbcbddb9c7dae22c4412d730328d580942555fe8b0a064000860', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 22, '2026-12-26T14:41:10.685883Z', '6b67fbaa7f0dd507', 'create', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x01ca43dba14f5b91649f6ca5f96f7dde526a461a4a5546f9e3fc8a100b3b575a06cca2f316cf8d7fec37d3155ff5a1626a44b8f0a9adbb8fc3ba297e09ecdd35f3', 'bc2eb4e500ed021488289fd5777e115b', 201, 1, false, '\x2d3f139f52c66b3a', 7, '\x905b2bebe77a87c0aa42ddb777b7c36a692fa1233e110c8b679feb3f46dc0772', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 24, '2026-12-26T14:41:10.705408Z', '6b67fbaa7f0dd507', 'create', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x0151d93e96a24cc168c393d1f964a831619af2f1a6f9c961dbdaa98db9f7ba1a71797906469ec49996e4e1fd699a544f48377c4d78858e92ef60dc560a05c0b85e', 'f40d218a2d8ab4f7abf5b1f224b601bb', 201, 1, false, '\x2d3f139f52c66b3a', 8, '\x4073d3978961d45d7251677cad4e84f63851802e07bff753e93e8397ba38143e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 26, '2026-12-26T14:41:10.729131Z', '6b67fbaa7f0dd507', 'create', '\x5fde50f80add238febd34beb5b0474e70d7fa6ef5bf717263836bd5d9331a895', '\x01d5762af8c9099ff63c722d11e6d3f8641d25679a1ddf96c72f32cc6bffc670d551d56ecc0d17e8b2e3cb2852a55d43a102aaa0e436aefbf66d6f937fab407221', '174674a6653d5f787eb1cbb051adfc8e', 201, 1, false, '\x2d3f139f52c66b3a', 9, '\x7e1a1c66bbadf7d489ba0b535f4f3cfea26ef650c6f4b265d042f6423781f5ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 28, '2026-12-26T14:41:10.74817Z', '6b67fbaa7f0dd507', 'create', '\x01bb23044ae819ef62be67dabf12f02e090532a9a0d83b059bc71a1af60ce8e7', '\x01fcdd29e9b7029954079722a72735f377817951bfe8c5cbae90585761224432791c8d85c6c73b2ca09ec25273801d0f25a8854228cf460c4ad011f74fbad3e576', '46b777863ee38f8af677b570dea40d8e', 201, 1, false, '\x2d3f139f52c66b3a', 10, '\xc918aa438967af7712647bfb077205048b1b460fc2c03ced5057b7e15ca9992a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 30, '2026-12-26T14:41:10.766619Z', '6b67fbaa7f0dd507', 'create', '\xc78f027e7af24b610c6c2b1db0ad3d09a7c5ebacf1dea7f379a222488a6486c4', '\x01cf781fb2ac0ce4c32d2a972861ee5c8da5500825530d4fc7a0ac9fe8d23b9dcf5e2e6dee65fc0bbc8034243b46ebaf7c7cb72f2e3e58e2cb60b1ef0230cd2d89', 'e5436a32d5aced299839b477ad4d676a', 201, 1, false, '\x2d3f139f52c66b3a', 11, '\x15eaa3dea24993b530a7d6d9950088c496f5e2ecb640e9c3d30e69286e8e7556', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 32, '2026-12-26T14:41:10.794413Z', '6b67fbaa7f0dd507', 'create', '\x07256f8e0ec6de775a91043e325951bcd52e41848d8c2df1982bd085d1aab016', '\x01cc4094ca68c589b81e4eab0822644d9645344e102a0cc8b8d6a2e69aaba5c1f592707d12fa1908fb1b63ddffb1b5fa9d3a5cc167bcc910a799474c7c60f1267e', 'db279b1c6c7758f45b7469330dd605ed', 201, 1, false, '\x2d3f139f52c66b3a', 12, '\xf0edace3bd1bf6d0baa6fd12b2c25ddb3b8ddb2f0a5c4b9ba311fdb89866f98d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 34, '2026-12-26T14:41:10.815065Z', '6b67fbaa7f0dd507', 'replace', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x0134d9e17898ca356c8b61c1e878b4e070890504fb62d4dd2972492d413f38ff5296e19d989746144c29ecd2db2980dbc37a8d525a55b87bdc05f4c7f0e2412bad', '84862a3eae56d97ddf30db64620c3306', 200, 1, false, '\x2d3f139f52c66b3a', 13, '\x2f5a798dcc8305f5d8ab6c0d98a24782db2410a693820e2524530755d53661a4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 36, '2026-12-26T14:41:10.835615Z', '6b67fbaa7f0dd507', 'replace', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x01f092887f30cdc23c074b3bbfec92448db6b91363bce64206d9001d4efe935c18eaf7e020f07d87abc3361062c3c09fbaf0693e0efa94479a45d22e8a27792b39', '225b63568035fa4f9acec6e6fbe06e4b', 200, 1, false, '\x2d3f139f52c66b3a', 14, '\x182d307d0a459cf8f3bd9cc9bfb48a35ea5ac7c501b05e01d823976fdc0293ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 38, '2026-12-26T14:41:10.84918Z', '6b67fbaa7f0dd507', 'delete', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x01ba388a03493c1e6c21b9fbb5a2385cc73fef61c3042174dfa17d65301102d523c3cc40afd014723c128981681998a53a02141b5af561a741355e3dd065f91993', NULL, 204, 1, false, '\x2d3f139f52c66b3a', 15, '\xf3b49e0af334b7ec2d5c901f98da4fcaff67f1f3e414323ca649427983db8de6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 40, '2026-12-26T14:41:10.859922Z', '6b67fbaa7f0dd507', 'delete', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x01e88b5396b08b1aa4aa66d3b1f26867d4896688b63587008fd5f6c9f4d8a0c54435c960e3cbb58e3b358e60f8306297bd7035e00c03996d0b687d5b942724c542', NULL, 204, 1, false, '\x2d3f139f52c66b3a', 16, '\x04c14433cfbc6d0d67554da47e730e13c86a9a6211cecbb67886a7544124d7d1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 42, '2026-12-26T14:41:10.868611Z', '6b67fbaa7f0dd507', 'hold', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x01002e43b93824136bba12b7734469c0d7b225b29f18a9daa1be50f2a6907bc3f4b83c76e52dd9e0ed2333c533eefbc05b993978f9ff7745a05f2dfe438f777850', NULL, 204, 1, false, '\x2d3f139f52c66b3a', 17, '\x5181fe8fe13bd27e41d2762e2a6616c0647fc94cf349064d309899929d197fdf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 44, '2026-12-26T14:41:10.87608Z', '6b67fbaa7f0dd507', 'delete', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x01e2d6649ae5c1be4177ab3e63a842f49d310379da3189c8441e0d9d104cf9b5927e63400d57305c1e2b430598d64abef42d7db73f8783a6b6881bf506c875a31c', NULL, 204, 1, false, '\x2d3f139f52c66b3a', 18, '\x15d6f326b59cf0425e8d9910f463527accbfdc0ac3a135e68f442533a7044215', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 46, '2026-12-26T14:41:10.884665Z', '6b67fbaa7f0dd507', 'hold', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x017eed49fa912f6999d51204c820f9bac251b0210127a186f6ce0a89e734e67ba49ff70754cb6e6fe11c3d0c9b9e46264ea955715ed7fa4c9a173b9b7a4a470773', NULL, 204, 1, false, '\x2d3f139f52c66b3a', 19, '\xb9c6d8b9a5694c9ffd097eda6d62b9b020db85a67eb1024bcf705baee9329636', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 48, '2026-12-26T14:41:10.90378Z', '7e297e26afa972a8', 'create', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x01e50c3bf20fdcb2c46077292a188ec5dce62bb9ab3cb9d338ff07512f03bfd4e36e097babddf2560fdf876dbd003f83c3f7b1cc7b2f202dd59aee1c827e86958f', '0df9b68f5e14fafd68d326d69e6b1b5a', 201, 1, false, '\x7cd7d130876c24db', 3, '\xb4cc669c0fcc16daff6ec398aac30afb4ca2ff8195f5fc1efa462e65c1bd8458', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 50, '2026-12-26T14:41:10.923337Z', '7e297e26afa972a8', 'create', '\x98e47d35032526e4dc2cd94251bda6358a3cade5f98f2888b5217513a70c0a06', '\x013ff8084e1e2b0934947a8b1b2e29c932b943ddc15ee40fe008960194338e858e28f60b3f0a2c75a87f9c313610ef0e51c9d25fc3e81137989ea0f5b0a97b4ae4', '8e2e02aeb0bd2a32e5036fbd259a5f80', 201, 1, false, '\x7cd7d130876c24db', 4, '\xdbd728b823f0814288cc5c3774cdf5d149f7e49109692ce9d2796ace76f6aeb8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 52, '2026-12-26T14:41:10.957119Z', '7e297e26afa972a8', 'create', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x018ea5f09f75284190ec0e8b05e732e9926d236da63ad3161e129be4d9f3dde106bc06992c78a6ef256c3db7ecf316c3426dc7e601831f22b082d11caa6ba6b9dc', 'd7b1d0e92c381a47c36bdba61a4c3dc7', 201, 1, false, '\x7cd7d130876c24db', 5, '\xf58fef2d246b906d4ce232d1d2bafbde95e19792c8dcc76722f6378887725d6c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 54, '2026-12-26T14:41:10.978358Z', '7e297e26afa972a8', 'create', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x0149f97da6cfb160a41a5329b66c82e01ae116563b175758a67d33348fe4e87660da615ca8a390e94db4283df20da1fd1e91bedcf8d717cbf14c6ebf21ab11f997', 'f64e9b41d4f4ff770a51a24e5a79af7d', 201, 1, false, '\x7cd7d130876c24db', 6, '\xc2581a4cab902dbaebfb58a4193e01eedc9cec9f95a2df1197a7ec297cb72b5e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 56, '2026-12-26T14:41:10.998031Z', '7e297e26afa972a8', 'create', '\x2152bbc9fddab9855ef3de5984531c7032af94e375c1ef4de133f689b6895ff1', '\x01c1ff12818c56325cf3fed40cdce39aab3dab2e212f90aaec1480ad38f71ae562af122c398086d4f629fc392c36885991676abd4d7c17a5320378db8bcbed8fe3', '08cf8f4065d0b34dbb27d87cf5b74e6f', 201, 1, false, '\x7cd7d130876c24db', 7, '\x038dfe3811ac30a733d371fe4a6adec8021cdd85301af8adf82b319c621bb270', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 58, '2026-12-26T14:41:11.018447Z', '7e297e26afa972a8', 'create', '\x55239b633e69de716eaee3bb7029e4c4dfd1e3dfe111432576dbc4e68f591520', '\x015fe53196d32ed62b8fa4850b899636fb10f33e48ba5eed2a763e8e81a1417cbf04400883b844fbb7af3b5de2634de68e5f8148a76845ec6758d827e1ad8c2499', '6f4d53f237f31581a873ddf82daf22d7', 201, 1, false, '\x7cd7d130876c24db', 8, '\xab3a1a3b5f3a316d669c9349cd8f35c6aed3db322894e4c7c7bcef90f8875daf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 60, '2026-12-26T14:41:11.037185Z', '7e297e26afa972a8', 'create', '\x6137408072ed7b3c02fec7918391c408ce25a0dda19372dfe160d3223a9a94d6', '\x012f8f8762e615f78791069d9c7ce7a36ee259415ed72601010b1e7c9d36034e9a17e7d9a03bbf7ba02ba7483b62dbd2d997f5284d04a29c467a1254c6463297cf', '56451282a851fd378ad6a40e5c4cca9d', 201, 1, false, '\x7cd7d130876c24db', 9, '\x50ec40ab0bcedcd7763fd99c1ce85ee1a9716708aa69d8b86533400fde654823', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 62, '2026-12-26T14:41:11.055777Z', '7e297e26afa972a8', 'create', '\xdda330c515576dfc9fa196a0fa543f0dd96e9f2b8d646121eec0feda575d046c', '\x01055a807a9c0639a4cd455c9dc4791c20b21ab7c55fedf75611a90cb31a7f1b6f827799c3aca969c21242529f316e26189264ec051e160dae5ad66f55c4975337', '9cbbe3270ddcfa0bdeacdee026dcb76a', 201, 1, false, '\x7cd7d130876c24db', 10, '\x7cc3cd5f43a3803d51329f298f9058dca495ecf875fb24c9c79ee214f807c7c1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 64, '2026-12-26T14:41:11.073488Z', '7e297e26afa972a8', 'create', '\x49371fb06de7990b0ba6589228090df5aef2eeffc1dfadddc786b605c8ed0391', '\x019999d87b9544a5b419e6bad0d51f715bffd0b948a5f0824353d0d717a514a7b8f215fdf898377609766678627c5eb890ab5f87a56fae9f3ecb0588481c81faf4', '51add592a75920925a51ed7e9a9c5413', 201, 1, false, '\x7cd7d130876c24db', 11, '\xc742926ca51d950d176df0a5cb07ecccb6c39802e4b90f7cd1719e51abbafced', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 66, '2026-12-26T14:41:11.093183Z', '7e297e26afa972a8', 'create', '\x21dbc2a0c32f8df1bd153eddbfcb750531963282ddf508226c941b81e49f78ff', '\x015c63ff5ccb7d26fcea87a38819661bec81cade70434fdc82f58dac8fa0d8bc4c67b0650528546ab0c2ea10b4b2afdb07f037ed1a0c75f581c91e29601515149c', 'c556cfd0cd8d4097d97bbe336de9b5e1', 201, 1, false, '\x7cd7d130876c24db', 12, '\x88a1c1f1413ab14da8c3fa732ff5601304cf597f618357d631f66710c0f43ecd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 68, '2026-12-26T14:41:11.111612Z', '7e297e26afa972a8', 'replace', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x0162386a675daf8e3481a08f92ef54832a7696f21948706d23df0a8bf40be053841ca65a41dda892582468c19d8422e5057601d975ac98796ed58be42a51620b28', 'dc66329fc0d4c5d10059ab45c6be7590', 200, 1, false, '\x7cd7d130876c24db', 13, '\xe0e0f257e557a24dec3eb28a86b7ee23a052b05eaeb20f329c35f226bcd95f65', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 70, '2026-12-26T14:41:11.120456Z', '7e297e26afa972a8', 'delete', '\x98e47d35032526e4dc2cd94251bda6358a3cade5f98f2888b5217513a70c0a06', '\x019f926c6d74dd5225b7fd0481430dc7c7761fc6b23df903703a26d7d7e0eedf810f8704fd7737db2dc10a8faf57ff18de3f312ec52c58a3aa167e4b60caef30e2', NULL, 204, 1, false, '\x7cd7d130876c24db', 14, '\x439b413ae85c8db14fd0897aeab75f240a96efaaa8a9acde7e20744f1475b931', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 72, '2026-12-26T14:41:11.122502Z', '7e297e26afa972a8', 'purge', '\x98e47d35032526e4dc2cd94251bda6358a3cade5f98f2888b5217513a70c0a06', '\x01a8eae008b68c3046c5d5a3e8dfe0a55e65eb9c6c25f4ded590ee245faef5a5f603cf3dede136394f486a043ba0e3a8cc63fc623325e3d4bd938b5373a2c606ed', '8e2e02aeb0bd2a32e5036fbd259a5f80', 200, 1, false, '\x7cd7d130876c24db', 15, '\x0d38c5be204a23f97cc5e7e88fa5e12399b97b774a19eff54b90d37e834449ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 74, '2026-12-26T14:41:11.180661Z', '7e297e26afa972a8', 'hold', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x0152cb3808142972b8d3842ecd4b572775fd50cbd803170d5a75ea3b489f61cb16270484efd3b0f08209671dc315b6713f9d81fc3d72e757c38f46f7300f6f1704', NULL, 204, 1, false, '\x7cd7d130876c24db', 16, '\xd7e4c36f0670c3401432a0f68d0a550cdd069e5867a5733ec2ae7b73327e9a6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 76, '2026-12-26T14:41:11.191786Z', '7e297e26afa972a8', 'delete', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x0110af23f72287ec0976bdaa2c09c8f1215b2e338d69e0ae5a5bf0e8e1beb4230a2381527aa2e1f31c1b40bf3d5b42923053c4b41ca02cd134e392848bc7a3c715', NULL, 204, 1, false, '\x7cd7d130876c24db', 17, '\x7fe7c5b3e609b3a73c014cd06bd63698e04135977af766e44157869364bda022', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 78, '2026-12-26T14:41:11.200955Z', '7e297e26afa972a8', 'hold', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01617a0d607e5f19bcc66653f866ff156080caa6ac4913670d5d72fb8921ae0465a1480ec8efcda04cb7c0baccbbb1e72a90fe950ab624e2ddf20f2e4ceef45b7d', NULL, 204, 1, false, '\x7cd7d130876c24db', 18, '\x03ff8c884159c93b6feb47000c794d5e74f2af38ea8fb6af38049f4d17d67aa6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 80, '2026-12-26T14:41:11.221757Z', '7e297e26afa972a8', 'replace', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01a3cf3912e1a2e9d39121f24dfd8632d5cc16cdcf2c8800b3007965a3e1522264824bf21efa75f7d0e8fadb1020dd2b7fb59e70d1e7232162841c2fe0c2305d99', '43bf685061074fa72f0cf4dcae3af1d5', 200, 1, false, '\x7cd7d130876c24db', 19, '\x7dcfc3ec49fd201c88511155a420364d2004b85e3aa655ac809d10252cbeca68', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 82, '2026-12-26T14:41:12.470179Z', 'sweep', 'purge', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x01451299883de1a8538efded0fadb8a3e78b1f4a7f6c1438acfed27469165f284bd400f0f429a0921cdd3e89cc34bc1901a2c0ed7835e83da7059482601362b348', '0df9b68f5e14fafd68d326d69e6b1b5a', 200, 1, false, '\x7cd7d130876c24db', 20, '\x3845e2d55ca569878b9993d59415ca2a21711f324cee6d1b44bd656378ab1e6a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 84, '2026-12-26T14:41:12.832766Z', '6b67fbaa7f0dd507', 'legal_versions', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x01333c0d3ca976f80160634801c0060b7487eabdcdee6e0f3b8c86f7521808f286bd77c511a5d234e88792600b635227957e5b4396711bf771aad771eb220ed80a', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 20, '\x3dceecc3350cff52fefafc3e15c9766aed1c8efe240b522f0289ce4e752dbe59', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 86, '2026-12-26T14:41:12.840279Z', '6b67fbaa7f0dd507', 'legal_read', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x019e8b6b555d43028c38e6d31a28a3bcca67e06c98dc7b6af7c5f9c2af56e5eb136bc46797ffc5960d8195d92e613f914fb8956e6c2315a154e3bc2aa6d0fed6a3', '2fd961ea02551cd7d55c6888a2dc6989', 200, 1, false, '\x2d3f139f52c66b3a', 21, '\xb1114a4497b13373d84f146dabe485cc8620dfcf7a04bc8d4c33b46c7593f071', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 88, '2026-12-26T14:41:12.849506Z', '6b67fbaa7f0dd507', 'legal_read', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x010d8d4680f426df36bca043fa16ce29a6970e6a33445de25a95064e4ca3e945edab32c65165c1005d1cd23989435133a655f4080d316a1cc3dc1a0e2e175aedbe', '84862a3eae56d97ddf30db64620c3306', 200, 1, false, '\x2d3f139f52c66b3a', 22, '\xcfc010b18526c2340fcf96761e43f215615ad60f11f3e230fd6cafecd3e6ebbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 90, '2026-12-26T14:41:12.859174Z', '6b67fbaa7f0dd507', 'legal_versions', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x0128a9c06e8fa98af723fc4ff6ff8e30f553276cb29ab57982c9b02a3f494f7bd5d79d907767262694499508272bdbb21ee1a556a2799851f7720c37b7358c511c', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 23, '\xaa07d8d2cfca61e7be63535d4968492a7f649394c1f8131705d832209715e558', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 92, '2026-12-26T14:41:12.866218Z', '6b67fbaa7f0dd507', 'legal_read', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x01ad19dfc76f8f4fdb5772d9f2ef56eeb62e4ecf68eb28b3b31153e2d27d73e8ea1ecad2da18980020de478436894ba8e25fd694bd2ed584646d25d1649cd945b4', 'f3df89d52919bd2e57865f389fc9ef0a', 200, 1, false, '\x2d3f139f52c66b3a', 24, '\x884aa17437a8779a5e730e80b03a20a3332662027e356a3d600f02076100559e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 94, '2026-12-26T14:41:12.874026Z', '6b67fbaa7f0dd507', 'legal_read', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x019d17f3500516df7bf383290edcfc9584391b060bfc3a6936acb553c5f256ac54d66d9ce3648293683049af5ec1731643d5c008649d7a87b796f38d8cc3627d08', '225b63568035fa4f9acec6e6fbe06e4b', 200, 1, false, '\x2d3f139f52c66b3a', 25, '\xcf9a0a8a83af0efed08034700dd1b357abd52eb6d6dd8b780043c5b775ab227c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 96, '2026-12-26T14:41:12.881624Z', '6b67fbaa7f0dd507', 'legal_versions', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x018fb9712d5e4e9c4038a69d0d5668e33b1f2c1f365d0f9bf27a7f6f873049d20cab8d21b008701f5d127d43791ce9532da9d5cef52705272e774d41929b9405c8', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 26, '\x75f8b8879b6fc579fe5a1bc3a07b51282490a0c5f82d11bf052a08cb0fc5407f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 98, '2026-12-26T14:41:12.887487Z', '6b67fbaa7f0dd507', 'legal_read', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x0169019d117f22b0ac43b51a8e666b09ad05d2f802f0a55396224615772a9278644fe28fbc77b0494fce45f113fe9a93371533e6d7f63534eec69fba40d8a2f5c3', '49bc4d03a8c939859ab0bed4344535d2', 200, 1, false, '\x2d3f139f52c66b3a', 27, '\x2ec9432b720a3550380bf03fe5946c49b0f2ce6ab145d7c6fef0b336aa119cc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 100, '2026-12-26T14:41:12.895082Z', '6b67fbaa7f0dd507', 'legal_versions', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x0184f61245e67c39bcc587256a4540536cd69a13aa1424a8382ce1c2fa3bf62b80133e088c9c12b9497b4aff830ce79da9da5d0ab7ab5d6c51634cb3fae0091713', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 28, '\x34ac9aab180dc79c33f082e2b5ef16dcf719f51a07420b787fafe512fe9b4308', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 102, '2026-12-26T14:41:12.900937Z', '6b67fbaa7f0dd507', 'legal_read', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x015ca27d8d56c7714298fe3831a7fd63048e7ab6f4c3f99f68f971dfb86f641567484ff71163de66cadc9011ca3f3a5a90fa0bc73640302fac2024b1dc4a5fe8ce', 'f57a7972a996665c71bc6b21042b2dcc', 200, 1, false, '\x2d3f139f52c66b3a', 29, '\x8bbb4193db5ed8be56c2e883adf5b5a143aa5b8116f810c33312759294730d12', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 104, '2026-12-26T14:41:12.909446Z', '6b67fbaa7f0dd507', 'legal_versions', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x01630216f02a7726c0c44aa477dfa4ae38a75a437df78a0c542ee12d59bb16c1d403575da397efedff07ba4f5219601d493b8c306fadbf272dca1543d332b43216', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 30, '\x787b44133b5502d5e3802917f5ce201f354f5e5414f13f18d514c1a81badb30c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 106, '2026-12-26T14:41:12.915608Z', '6b67fbaa7f0dd507', 'legal_read', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x013d113b110de65bc0316d84db9957af8e9a6cc3a71d62f3fc25d0464651ef6e0541f536248661c217c85b9d85b5eb780c663b9bc93dae0af570609583b2bef83b', 'bc2eb4e500ed021488289fd5777e115b', 200, 1, false, '\x2d3f139f52c66b3a', 31, '\xf6612c098c1efe42931f93535cc8327b8d821c66afda280e73e6318fcc00972b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 108, '2026-12-26T14:41:12.923333Z', '6b67fbaa7f0dd507', 'legal_versions', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x0168c3fa656d288366ac510507399014014a0ea50e95882e1e5379034518eb6b6c695de04c62717301559f77d515877a32672cd53879557a3991204223ba365a21', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 32, '\xb616fd6bbacb45db12f7a1e29ca4d5614cfe74404f6ac8bcbce8a91321549473', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 110, '2026-12-26T14:41:12.929236Z', '6b67fbaa7f0dd507', 'legal_read', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x019cc8e027783060e35369e05e81a703e73ebe81b5dae61d151063555e131853b8d3ee918d6d6700790ac2670678af00827b538faa4e255e4f2a3ae9166faa14f4', 'f40d218a2d8ab4f7abf5b1f224b601bb', 200, 1, false, '\x2d3f139f52c66b3a', 33, '\xf37f4b531145f00f6aee60883312e75e494c680cacb223c71d04b018e5f8f8fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 112, '2026-12-26T14:41:12.936864Z', '6b67fbaa7f0dd507', 'legal_versions', '\x5fde50f80add238febd34beb5b0474e70d7fa6ef5bf717263836bd5d9331a895', '\x01096d645c619eb05a8de4842b1ba6e90ee47a16e8335a05063940c6a3e9533b54b41316633edc35a54849612d386b616080013a19db185641801cc0db47936ef9', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 34, '\x993b3cb0c03b323a580650be838499e4be77b874f75c3c0fff3a7bb465b99d5a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 114, '2026-12-26T14:41:12.942828Z', '6b67fbaa7f0dd507', 'legal_read', '\x5fde50f80add238febd34beb5b0474e70d7fa6ef5bf717263836bd5d9331a895', '\x0143e50c72b226d182cea9254d226905909f53364b08593f53e9df523d74dc48a25521043e5ddfa0f66fe6439ce82270a26d13ef6851bffc95d22929e8759fd01a', '174674a6653d5f787eb1cbb051adfc8e', 200, 1, false, '\x2d3f139f52c66b3a', 35, '\xc4b560f8dc839144f5a42495ec0d13ddae660e67bd800bc57b588afebbdba086', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 116, '2026-12-26T14:41:12.950126Z', '6b67fbaa7f0dd507', 'legal_versions', '\x01bb23044ae819ef62be67dabf12f02e090532a9a0d83b059bc71a1af60ce8e7', '\x013869d3bad3c6aa764678c198a26000b85ae58ea1e319daece9af96ddf68d42e5d1d9356687a1211b1264f5fec0913f03be9827d9aab8fc624bff57bb21da1076', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 36, '\xd8e6e4347938b5486c7edf68c2027df40acb4d7580cdafa52df9df5f8c98890e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 118, '2026-12-26T14:41:12.956506Z', '6b67fbaa7f0dd507', 'legal_read', '\x01bb23044ae819ef62be67dabf12f02e090532a9a0d83b059bc71a1af60ce8e7', '\x01cf6fa37a627cea3a740ee9872d49bcd8999b64a807d87f1f97467705f099b9a26feeebf87e96e257d2bf533c4ac06c11cda3b6f9cc9ee5c98157fe19512d3dab', '46b777863ee38f8af677b570dea40d8e', 200, 1, false, '\x2d3f139f52c66b3a', 37, '\xe64826627047491285b1d0557ae972a16801f02db0922eb7123eb77d96d34b7f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 120, '2026-12-26T14:41:12.964471Z', '6b67fbaa7f0dd507', 'legal_versions', '\xc78f027e7af24b610c6c2b1db0ad3d09a7c5ebacf1dea7f379a222488a6486c4', '\x016089857cdcffc61ccf273a71b6c59f155178f2a644fa2ffdb584af9728ea77487d85e41b805d81a23f790a985fa12a12fa4f25efbbe3d29701ced6924e407ad1', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 38, '\xc430754593dcc3985713f84977cf873d8814cf0f2f75a7fcf5bdf71aa4502789', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 122, '2026-12-26T14:41:12.970637Z', '6b67fbaa7f0dd507', 'legal_read', '\xc78f027e7af24b610c6c2b1db0ad3d09a7c5ebacf1dea7f379a222488a6486c4', '\x0114630ea3b1ed66ecf86c46153b3bf814c4900cd51962bd784790463adb413386ecb3a90930aca7b24469e24152b461685c8fc14a1f11ec5505e8a5c9324f8833', 'e5436a32d5aced299839b477ad4d676a', 200, 1, false, '\x2d3f139f52c66b3a', 39, '\x1d14621b5d02f7c0e938c3800bafce8b7c3ef636c18f6958a5d3e0a7d2b080a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 124, '2026-12-26T14:41:12.978187Z', '6b67fbaa7f0dd507', 'legal_versions', '\x07256f8e0ec6de775a91043e325951bcd52e41848d8c2df1982bd085d1aab016', '\x01888ac810fe1c8d53c87a2817ab83296ef09dd4074fce3943bc412ab2ebdc1dae6313464f4203d0cef96f4b884ff7c604acc0d586ad3c93f9326afb7656c67adc', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 40, '\xb4377e5e7026a1ceb0a19f36ba775d1e7540035f39fdc1645654d2e07a35960b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 126, '2026-12-26T14:41:12.99277Z', '6b67fbaa7f0dd507', 'legal_read', '\x07256f8e0ec6de775a91043e325951bcd52e41848d8c2df1982bd085d1aab016', '\x01430c8aeeb4db68a9c5c2f6fa47e5c4fa904c6e830a8962237538180a63fd13f21a297a5f1b46879664fe7fd8b79c9950d33ba1f48bfc05f607708c32965f3dee', 'db279b1c6c7758f45b7469330dd605ed', 200, 1, false, '\x2d3f139f52c66b3a', 41, '\x78051a8c8ef47b0fc024792d20a7a0cccc2ca3ed7524696f766b3c418b9253f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 128, '2026-12-26T14:41:13.003006Z', '7e297e26afa972a8', 'legal_versions', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x0104da5cb9538a058618c18f43934f7aab5190a0dbe957faa8f14913738051585082500edc2f1f96397d2d7e2635ad11202f701421a5fe979ab1b35e770b708bc7', NULL, 200, 1, false, '\x7cd7d130876c24db', 21, '\xba80167a027f62ce31aa7100eeee00403999e71ced8160e9b161a16c5a9b6a36', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 130, '2026-12-26T14:41:13.010074Z', '7e297e26afa972a8', 'legal_read', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x011c237508825c199ea13568260da1854ad6bf19d6c744e5fca8c993273ab41a02a4c2ca48cc4e2a8b6a0d5f717452bfd089d2ac9f4b2af2f37959cdae4eff0c0c', 'dc66329fc0d4c5d10059ab45c6be7590', 200, 1, false, '\x7cd7d130876c24db', 22, '\x6d80411c08cda00b93fa17cbc0bed7a078f53588fdd92bb14f352054acf0264b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 132, '2026-12-26T14:41:13.020964Z', '7e297e26afa972a8', 'legal_versions', '\x98e47d35032526e4dc2cd94251bda6358a3cade5f98f2888b5217513a70c0a06', '\x013bf90486fc321367ef3764bbcf21dfd45c832cc0c3a314b9e4015ad7d76650f6b043e07ce0a5f417a48bf41a2ab061dd37abf7a879bee0a49282187dc445056d', NULL, 410, 1, false, '\x7cd7d130876c24db', 23, '\x85a12e4a764b09b03daec21417bb12af41cad18b19ae5e86b64d42d9e9d75169', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 134, '2026-12-26T14:41:13.028723Z', '7e297e26afa972a8', 'legal_versions', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x01b6bf9fd20c285cd4c5164b5e6cd2e755881b35471dc7a621e09e4150a7ae0d73f1f75c1b027aaf4f198acad6a23d82f642e90feb45f79e56fa8c597f80cecfbe', NULL, 200, 1, false, '\x7cd7d130876c24db', 24, '\xf1a235f635bf91faad5b7e1c6d14fad4efa55d4e727ebcf83ad8aed3838af017', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 136, '2026-12-26T14:41:13.035106Z', '7e297e26afa972a8', 'legal_read', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x01a777913669db898db3af47a9bec591b1aec14bd0e1921652c566e4c6d73cb21538959e8a17aa3a74b70d73dd7965658c79654ff73aa1986692c56a7ebc4cbd90', 'd7b1d0e92c381a47c36bdba61a4c3dc7', 200, 1, false, '\x7cd7d130876c24db', 25, '\x9522909b5152f5f503f2f2a29c8faff1ccacad57116092d23e69c354a7aec16c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 138, '2026-12-26T14:41:13.043065Z', '7e297e26afa972a8', 'legal_versions', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x010554339c51eb8ac7ec84b2e645aafa49374a73ceabe120ce1ad16774e645d29d8e1dde80e65f4e86a46b724181e457bf2d4b4919837abd8e0397fd71f8882317', NULL, 200, 1, false, '\x7cd7d130876c24db', 26, '\x219bb139db1fc3f4922dcb71eb538df3a64f86b283ee00b2e5f6618c2b9c99bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 140, '2026-12-26T14:41:13.04933Z', '7e297e26afa972a8', 'legal_read', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01dee58595355711f9496796affc4978eb0016326b68e0c1db9d7b71492ef04eeca618bb32421b21543a2514413a638f80b71613092d18daea5bf4fcdfb7c14fb8', 'f64e9b41d4f4ff770a51a24e5a79af7d', 200, 1, false, '\x7cd7d130876c24db', 27, '\x165a89b7853f66ee034bf707011493b187674ee412438fa1b184d83e21855956', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 142, '2026-12-26T14:41:13.058702Z', '7e297e26afa972a8', 'legal_read', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x0106460d2f9c486d0492c84a128d677bd5eaad6e7de850dd1064c70da977ef09e7ab6f54e44747be8cfd1808483f46972090f4c9631fb4f3a48325aad1de1e4414', '43bf685061074fa72f0cf4dcae3af1d5', 200, 1, false, '\x7cd7d130876c24db', 28, '\x8f7a2cffdd54686e242cefb4a9c599c4bd9b62b6ea15810c806bc51c265327e8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 144, '2026-12-26T14:41:13.070814Z', '7e297e26afa972a8', 'legal_versions', '\x2152bbc9fddab9855ef3de5984531c7032af94e375c1ef4de133f689b6895ff1', '\x01714be625474f291192f0fc1da54685b4668967e93d8e72436d4a66b8204df1e52d098b361f85fe734037e6049cf58308dc7ce1ae8fabf77b15ae01a1d2034023', NULL, 200, 1, false, '\x7cd7d130876c24db', 29, '\x5a5c609b060a6e3365327fb71853bf11e737ff036456fb3d226c52e173ad8e41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 146, '2026-12-26T14:41:13.077483Z', '7e297e26afa972a8', 'legal_read', '\x2152bbc9fddab9855ef3de5984531c7032af94e375c1ef4de133f689b6895ff1', '\x015b15f2f744d3a3375cdc6970d4bd62c030067534c4980085a59b1de10872c3603b3238c752e77b790fa8f26638208de0f30518e679d80f0d1fecc4542ba9d771', '08cf8f4065d0b34dbb27d87cf5b74e6f', 200, 1, false, '\x7cd7d130876c24db', 30, '\x538c7d918d40737d5ad3ef471cdffe598be06f625090b93018b663af6fcac08d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 148, '2026-12-26T14:41:13.087157Z', '7e297e26afa972a8', 'legal_versions', '\x55239b633e69de716eaee3bb7029e4c4dfd1e3dfe111432576dbc4e68f591520', '\x01f6b8d8f5c50e478429ad9a64f0ceeac2ddffbb80dce52f2bab9138edc6a49f010b9d08939e5765cfe21c50f31823faa9f6a6a7ea0f2ab3dc18904cde62be7c53', NULL, 200, 1, false, '\x7cd7d130876c24db', 31, '\xcb363a99598d1ba7dbb4905ce3ee40dcab2e2c1978e60dc6b45456f7b608be52', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 150, '2026-12-26T14:41:13.095921Z', '7e297e26afa972a8', 'legal_read', '\x55239b633e69de716eaee3bb7029e4c4dfd1e3dfe111432576dbc4e68f591520', '\x016e1be008abfac8a70fb72679c8b2c89290d532be57f99cbc4ec194774cb2b23a2c86394c022cf92f0ac29f3d5a3edbbd7f7de7596ea63a0a3e168eff5b0e68f2', '6f4d53f237f31581a873ddf82daf22d7', 200, 1, false, '\x7cd7d130876c24db', 32, '\x72440af3ebd8768600ee31e1eea469aaa6750542e43c6285cc911f38962d0b7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 152, '2026-12-26T14:41:13.105491Z', '7e297e26afa972a8', 'legal_versions', '\x6137408072ed7b3c02fec7918391c408ce25a0dda19372dfe160d3223a9a94d6', '\x018ba5bf772ac4379be3616c73a4ab7f3a557ffd9c7f1267865681d98ccb6e3bc0cfa771313417a9fc327bf1760bdb91f478bdda2dd7853409c7ba51081aeb0720', NULL, 200, 1, false, '\x7cd7d130876c24db', 33, '\x028d61af9fea06b188413a3faeab520c9ec83ff4b4cb2ff244af37ca50cf8adf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 154, '2026-12-26T14:41:13.113777Z', '7e297e26afa972a8', 'legal_read', '\x6137408072ed7b3c02fec7918391c408ce25a0dda19372dfe160d3223a9a94d6', '\x01251fa00589984f5e6c6d7541a5dfc09bdb6488f548d1190d8769a626d24641f4e16c5fcbd1c8fbc0c10514b40b465e309a46b2489582b073d218db55195217d4', '56451282a851fd378ad6a40e5c4cca9d', 200, 1, false, '\x7cd7d130876c24db', 34, '\x235e2b937ec091ed8750efeea73c4625e0bf5781c9eec2ee7392141db5a0b3a6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 156, '2026-12-26T14:41:13.12467Z', '7e297e26afa972a8', 'legal_versions', '\xdda330c515576dfc9fa196a0fa543f0dd96e9f2b8d646121eec0feda575d046c', '\x01763781bc235e2139cc78e21f9e719fcabcf3dc10a06312007a2e230e1aab4ad9c04d633d235b3eef61f41ab9e5c338ca900db9ef252c6f04595c4eb4712c0a3c', NULL, 200, 1, false, '\x7cd7d130876c24db', 35, '\x9557f8b8144522d95bc62aaa3eb91fac44279b7469dc3f77cad633afca208353', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 158, '2026-12-26T14:41:13.131988Z', '7e297e26afa972a8', 'legal_read', '\xdda330c515576dfc9fa196a0fa543f0dd96e9f2b8d646121eec0feda575d046c', '\x01e6909cd9a356d2d85b5e3064c1b991ee1c4260015473c42a2d927f1b3b5bb399aa1e05a66f63be361282a485c4a38139a59971fee9780e8b3a60ddf04645d861', '9cbbe3270ddcfa0bdeacdee026dcb76a', 200, 1, false, '\x7cd7d130876c24db', 36, '\x7807dc525586e1e3d54ffb451fedf1b3dd46e4f5e15840a85f831901d67f08fc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 160, '2026-12-26T14:41:13.13985Z', '7e297e26afa972a8', 'legal_versions', '\x49371fb06de7990b0ba6589228090df5aef2eeffc1dfadddc786b605c8ed0391', '\x012b131240ca6596d3e1e567c2d36fbc9adb24f9943c21a472f4a71ecd2fe372dc5cd65a505ee17f57909014a858ba37a6d69b077f72cbf003450f2dbff7371c68', NULL, 200, 1, false, '\x7cd7d130876c24db', 37, '\x8abbadb98160685d15284d7469ece2dd757c8abcd1602527924b637804d93eae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 162, '2026-12-26T14:41:13.146307Z', '7e297e26afa972a8', 'legal_read', '\x49371fb06de7990b0ba6589228090df5aef2eeffc1dfadddc786b605c8ed0391', '\x015790d96140c363f4ff5692b919aa47fc91d5edc4b5231a45de3c89f875bf22030c174bcc4f00ab0e1596e731be24f16cdc207ae31675fc2c1b4dbc36ce975144', '51add592a75920925a51ed7e9a9c5413', 200, 1, false, '\x7cd7d130876c24db', 38, '\x2c0fbfaec4e52ab676670655d4fd572d78b342516bee72aad4c77b20f8f8a1bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 164, '2026-12-26T14:41:13.154497Z', '7e297e26afa972a8', 'legal_versions', '\x21dbc2a0c32f8df1bd153eddbfcb750531963282ddf508226c941b81e49f78ff', '\x01445b08ba4628c834c2f75a44a1b36afd67a5247cdcced5f181692cbd7158807260e49618bc04350094737a329c857598fe2e7face702ef15e4ce6c9ff839e116', NULL, 200, 1, false, '\x7cd7d130876c24db', 39, '\x6b294e08b58822feee4936469be8e553419deff79dbdce0a1a629837352827d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 166, '2026-12-26T14:41:13.16136Z', '7e297e26afa972a8', 'legal_read', '\x21dbc2a0c32f8df1bd153eddbfcb750531963282ddf508226c941b81e49f78ff', '\x0143cac00bc15d383c6db30f8be16e417d8603cf2f087be03eb1f6ae474c13e852094096f4d204d80649e678425bd705998838ef153b0716f74a517b377f548887', 'c556cfd0cd8d4097d97bbe336de9b5e1', 200, 1, false, '\x7cd7d130876c24db', 40, '\xac4f75247e0737bcfd44d1633718211bb7fc183fc346a7372627710638b3b627', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 168, '2026-12-26T14:41:15.810549Z', '6b67fbaa7f0dd507', 'create', '\xb9a7e1a5079e84b76065fa4ad7fc46705b4cd245e0590541c0821785d4bdd45d', '\x01dd83ec7e09e1c31ee6b07ceebf510c201a121e98583e90746f8bb9a64a26dd3f630bd603949ff19672a0abe89e64932d5675d89a6e60a16ecb0370346ad58006', '3c6a93f54349a0b95da21809c16294e6', 201, 1, false, '\x2d3f139f52c66b3a', 42, '\xae753895af3d7943f1b08284be095deb87290df37e5b15ea9f67f59439aad6d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 170, '2026-12-26T14:41:15.841368Z', '6b67fbaa7f0dd507', 'create', '\x8ebe1f59b391b8a15156baae28fc5526402edc774fc59bba65f318a68ecf2afa', '\x016d948e7caf95a49b120fd0efd6464b100c62d67508156a930ac3e310c87d9cc7f2f97335944610ab78bd4b6795075314716c62dd88cf9104a5901d37287f0d25', 'f13924c74befa31d649cc1b546996c89', 201, 1, false, '\x2d3f139f52c66b3a', 43, '\x162a55ee3b8101a87c13f1880b520cddd1f5536063ac940b1e434238e57bb2f8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 172, '2026-12-26T14:41:15.868069Z', '7e297e26afa972a8', 'create', '\x157fba26bdc2776b874d084cc64e4954f37ce7681793d91145877659edf616d0', '\x0155126d7519258ed6c8bcd85084581594b0f7cd74f86db4dbe1cf39c5089714727cacf764f7fb8a1deadf7eb1d93c0163d1813c94d7978fb448b901dae717f1c6', 'b3fba485d84c8efe00001fced3bebe08', 201, 1, false, '\x7cd7d130876c24db', 41, '\xf8d0d55141d0946618be8d5867876730a74102b8c1a32a39dcb591f4746fc115', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 174, '2026-12-26T14:41:15.900125Z', '7e297e26afa972a8', 'create', '\x8020006875c16e76a8138f7ab1f21dbafe8792ed138f0413ba40404d833c7ffe', '\x01310f2e108bcc24ec0092822883a5620d80bc9a0bbbce205e0321814522f124cb1f03fb9f765dfff047e5eae42c889c72c1b2ee2eb653186927c0f8b83ce60825', '90b68798349a266ca7377b7d88ad2bdf', 201, 1, false, '\x7cd7d130876c24db', 42, '\x465e75e53866a8e0c4e897e88b9c752ade3c19d27e139398b178a75e15d003e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 176, '2026-12-26T14:41:15.909604Z', '6b67fbaa7f0dd507', 'legal_versions', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x016f3b6760bb12d30373e054a4a79d538f784d7a1dafbe2a444bd20054d4295aad49f244d3a16c1a3751e1edb0fffb26e5fa8e80b31192099bb128db1cc2007dec', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 44, '\xaf13b525e7a70e5437809330d129f079174d22b3802b256fa91fb9553aa69059', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 178, '2026-12-26T14:41:15.918145Z', '6b67fbaa7f0dd507', 'legal_read', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x01fe5d6f5d41b623ba0e4e3eee48ae552a7ba8b729eed5b9cb622f0816f3d525d9ca9b311a50f3b651c5e0072c594493d6fd31f8407c00ec830957f78b82a3eae0', '2fd961ea02551cd7d55c6888a2dc6989', 200, 1, false, '\x2d3f139f52c66b3a', 45, '\x24493559c525929ac0dbab97abb9dc4e62d2d4c43b20abf47c977f7d89d9fd93', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 180, '2026-12-26T14:41:15.932838Z', '6b67fbaa7f0dd507', 'legal_read', '\x97dfd289a30a1d5440b8fb718c11ed39a3ca7134fa530e42a5b5709f4ee2f598', '\x01ca8fbe82950006e697d78124665798187ad4322c011b2e4538bcb615fa742d0e710fdf775ec38fe35162444bc29cbf53941c540e008b2c5f49aa659b9efde0e9', '84862a3eae56d97ddf30db64620c3306', 200, 1, false, '\x2d3f139f52c66b3a', 46, '\xa2c0d88072a53edc0d2eb928e23f7ce62bf894ab5c8eefe858f6808eebd411fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 182, '2026-12-26T14:41:15.950092Z', '6b67fbaa7f0dd507', 'legal_versions', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x01fc2cab62559af657bf7d0ad51ed7f7257b623610311bc93a3bf641a7ad27a2fcaa2725f523535ee0898837113e836c734259c24c9e1dcb130c252dea343973a3', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 47, '\x7b42b79fefe64a2bcf24f6635d38b3406ca7c5f7a1bcebd407f41a1bfbc0b664', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 184, '2026-12-26T14:41:15.962621Z', '6b67fbaa7f0dd507', 'legal_read', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x0186b674c873d5b3acce72a25ba3a89e814e02d5d843f56cf5e5928edff4c8c67244306a7db19a5d18bb0b3dd51e19439218757591b16458b7fd02d571225aceba', 'f3df89d52919bd2e57865f389fc9ef0a', 200, 1, false, '\x2d3f139f52c66b3a', 48, '\x30d8e4e795ace8511b2b2750bb9aba02160d80e2530d0e1696e3888b3538e55f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 186, '2026-12-26T14:41:15.972498Z', '6b67fbaa7f0dd507', 'legal_read', '\x1fa6a1c20ac303435a6f5d028b68011d89f3e67666804d6c3c11f377a42a899f', '\x01c5f1afeac3e3ab6c139c22a96555f047480a94888ee368027e9311e76a481e7c0fcaa3be7d2199693e9ae3e1c89ee13c4b2b0c4dd08565fbc39897833eb0cdbd', '225b63568035fa4f9acec6e6fbe06e4b', 200, 1, false, '\x2d3f139f52c66b3a', 49, '\x0f9eac399453918fb8e554500ef0662dae8ffdae95bf7f63ab452a9fd29976bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 188, '2026-12-26T14:41:15.983171Z', '6b67fbaa7f0dd507', 'legal_versions', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x0166ea8b373634729843e6c9dd98ef7572e3f8db41bc2a488b020c74da7b23700fac3f243cd032be659d4ce9641f639ee913d41d70c8f7a2aac81784983726fc7a', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 50, '\x56e9a8c37afd3badcfea35e1bf95c7d7369951bd7d24ed5c985707b91128018a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 190, '2026-12-26T14:41:15.990592Z', '6b67fbaa7f0dd507', 'legal_read', '\xbb5aeb277c649b8de7f1ef7b735cd888b1130d16ab1c4d12e6182c56902d8015', '\x01e6a6cd4b7a0616c2fd80c6a575adadce5e39b9efdd3823d3592e6eaa01373c1d3c1d80dac8019d4c1484d735cf9a22477e7695d113bb899f830a119b3737336a', '49bc4d03a8c939859ab0bed4344535d2', 200, 1, false, '\x2d3f139f52c66b3a', 51, '\xdc0bc4af29bcc30afa256905b6990be980eb9e13018c950d3f8e0f1d2281218f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 192, '2026-12-26T14:41:16.000837Z', '6b67fbaa7f0dd507', 'legal_versions', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x015219b9155f2117bac3af63a6da221cef57b2dba2f96f319b55cb0779fe5b0ba46a3d00f2abdb0a01b0635c89e8b482577f17b153c5ad3c84577f83ead9958604', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 52, '\x1f861116d6d4f5486ebc3cfa221ce9328cb0656fd8e77ed01923796e2fa32384', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 194, '2026-12-26T14:41:16.007946Z', '6b67fbaa7f0dd507', 'legal_read', '\xc5e6ac816f0b870b0382aa3a9f40dfc2357b70763a2449d2f9a29f48f016f09f', '\x0138c009a8fa8f61a86fdba7aff5e1e085f0e0c311750c2da51d5537097d4493a9434315452add589fcf11771965064e0751cc808cbfb7365b872899bef333ce7b', 'f57a7972a996665c71bc6b21042b2dcc', 200, 1, false, '\x2d3f139f52c66b3a', 53, '\x45afd2218ea88e2f7956ce274b64c7a3a4810df734fd7d2701438b850a873672', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 196, '2026-12-26T14:41:16.019525Z', '6b67fbaa7f0dd507', 'legal_versions', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x0129ab8c7977d23dfc4c184c678af36372809364d2b2d063b981634d64e39213389ff91c76b4fcc1dbd644543eb1d3acf7d2406719db756d2e0dc1c64c980bc713', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 54, '\xcccca7f2f252c972302da5ca9e66432f79dca95e29eaad97d7d1babff5ee3f06', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 198, '2026-12-26T14:41:16.032865Z', '6b67fbaa7f0dd507', 'legal_read', '\x3b568143f1b2bafb0a8aaaff5fb8e555fec05aa335dbe317112c233a8b804042', '\x01c70857928aaad4e6e3e60fc670869584588a6b9938dd395af2a2f71e281f7c0ee11c273e123e50cdd68c806a61173478a3286e8548793045d11292cb33ffe247', 'bc2eb4e500ed021488289fd5777e115b', 200, 1, false, '\x2d3f139f52c66b3a', 55, '\x0e66068dcd71f7ac0b480175edaacfd9a109a65065f320c1deacb256cb31d9a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 200, '2026-12-26T14:41:16.047423Z', '6b67fbaa7f0dd507', 'legal_versions', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x01f837deca387e2a84b2a237dd532571851c76874a938a68bbb70b154175985bc1e27b0cab6e3da760294ee70781a0cd5d59ea9122dd64acbc8478244e870bf614', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 56, '\x5c869e88285c53aad391ab85eefc6987f14e17dd3ee83c930ce8131feab2d670', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 202, '2026-12-26T14:41:16.058831Z', '6b67fbaa7f0dd507', 'legal_read', '\x9158f52b4577189aff3fa3994708be9d23240459baa3013bb1392ea86d9aaf0d', '\x01623d2555857409575c945ae6a7277b5e922643a1fd33d32a06ef007f2b22a331c48c28f297584941b2132cf00e7282de508450d72c92032785804e9eae8018df', 'f40d218a2d8ab4f7abf5b1f224b601bb', 200, 1, false, '\x2d3f139f52c66b3a', 57, '\x97b1cbd1b8204771e1f2aa3261854d2aa497651b3dc5a6ac63dc3812747a396c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 204, '2026-12-26T14:41:16.069681Z', '6b67fbaa7f0dd507', 'legal_versions', '\x5fde50f80add238febd34beb5b0474e70d7fa6ef5bf717263836bd5d9331a895', '\x014cd5e562d07a8f0ca7ae82a220ae275504b4aa41985110bddf37d89df98418e1413f0a4bf3819e2afd18dcc0bd8c748a9304162bec8e89ace61aceb3bde3b24a', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 58, '\x4b4c0c4f89701dba3f231348baddc79ef31164960cfa4fbd73e9413c67e26e5e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 206, '2026-12-26T14:41:16.084406Z', '6b67fbaa7f0dd507', 'legal_read', '\x5fde50f80add238febd34beb5b0474e70d7fa6ef5bf717263836bd5d9331a895', '\x0194f70822a1216b2e100671c517c1d8e7a7eb629b533c2c2502e9ea36540b0d9f4b4993f7b73c96ededd5e618086c494a894429ded5ac771f559d6d3afd4aaaf7', '174674a6653d5f787eb1cbb051adfc8e', 200, 1, false, '\x2d3f139f52c66b3a', 59, '\x143e40da3e1287166e27d5bbcae1ee0fc0898e94753b4acbb7690d6a3b962f81', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 208, '2026-12-26T14:41:16.096665Z', '6b67fbaa7f0dd507', 'legal_versions', '\x01bb23044ae819ef62be67dabf12f02e090532a9a0d83b059bc71a1af60ce8e7', '\x015fecbba17c94e2dd21d3cdc33ab54d44cff03444c4e472f4f5d7ed6f51cda16ba6c8231feeb7c0ad6bebb06b9d705f51dfa9dc60ea17d6ba11185812209b3b2a', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 60, '\x93d42dda83f804ced36ebf5c8456e66832c52fe06a4557173fc865ba5eadd953', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 210, '2026-12-26T14:41:16.105404Z', '6b67fbaa7f0dd507', 'legal_read', '\x01bb23044ae819ef62be67dabf12f02e090532a9a0d83b059bc71a1af60ce8e7', '\x01b2e86fc98a210bdc0a9e0e61d1e4d8a0c0e17659c7b91f573235064dceb85cfaaaccdf808e209d958fafdb65e13f7ab861324a24e3694c333ec642d3bf05b61a', '46b777863ee38f8af677b570dea40d8e', 200, 1, false, '\x2d3f139f52c66b3a', 61, '\x5269b3b1b65576e5941d593c17db646be44510ab656c4001b097633e99137914', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 212, '2026-12-26T14:41:16.12024Z', '6b67fbaa7f0dd507', 'legal_versions', '\xc78f027e7af24b610c6c2b1db0ad3d09a7c5ebacf1dea7f379a222488a6486c4', '\x01e131346673555fa93037073d6e8ad424f3abbef391efee9dd2da61ce8031c09ef824a55b349c29b2eddb3a7e016d07b23c7225f27b2f76159ceb6dd3ebf2eb81', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 62, '\xf633c8543c280a598705acf9ef3f61339fce4dfb31e97049cb514ae85d184d0d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 214, '2026-12-26T14:41:16.12815Z', '6b67fbaa7f0dd507', 'legal_read', '\xc78f027e7af24b610c6c2b1db0ad3d09a7c5ebacf1dea7f379a222488a6486c4', '\x0123724174017c4eedba242d1c317362111e8421e78b28585f2291b2845fec089b999f7102d0ca4b4a9240c1429b6ce05ad95d6d0c1dddb72aebb09e8e3671295a', 'e5436a32d5aced299839b477ad4d676a', 200, 1, false, '\x2d3f139f52c66b3a', 63, '\xf8deb54265df400c0a727da18f1fcb7d9b50cf057708ecffd9841503585d7571', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 216, '2026-12-26T14:41:16.140464Z', '6b67fbaa7f0dd507', 'legal_versions', '\x07256f8e0ec6de775a91043e325951bcd52e41848d8c2df1982bd085d1aab016', '\x0174d4275fa12f47a18dd5e4d98f5934bbdebf0e14749ba56e3d736f763bd9dc0432633383a052467eaef60391bb2c801a1aea62914d7e385aa2823fb4c2ae7eaa', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 64, '\xb561e8773347d368a17665a5e4a6c3baecc79b9dfa30fc1157f29db9724ed81f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 218, '2026-12-26T14:41:16.149926Z', '6b67fbaa7f0dd507', 'legal_read', '\x07256f8e0ec6de775a91043e325951bcd52e41848d8c2df1982bd085d1aab016', '\x014823499db41d07d96d0e294c37401081b64c16ea8724b160ca62d04a1e28049b3c539477e8f5f6744c95a82a7938286d0cb59983007732e74214641e1fa42080', 'db279b1c6c7758f45b7469330dd605ed', 200, 1, false, '\x2d3f139f52c66b3a', 65, '\x3f50896070699bd86511a1bf8d3df791f1a738a7bf26c230c6464eb72ed4b6c0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 220, '2026-12-26T14:41:16.166032Z', '6b67fbaa7f0dd507', 'legal_versions', '\xb9a7e1a5079e84b76065fa4ad7fc46705b4cd245e0590541c0821785d4bdd45d', '\x01f4ed375f6fca33d9a2cc312f9f11fe428007c8613ff1cd1c22ec9315900e2d41f31ea1846b21367a924940b4816c6a9fdbd19b127c9be7b1659ec55883acaace', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 66, '\xcb0efb4dcff2490ad0057239ce6966539dd47231773d2f79c37fd325120a0d85', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 222, '2026-12-26T14:41:16.17675Z', '6b67fbaa7f0dd507', 'legal_read', '\xb9a7e1a5079e84b76065fa4ad7fc46705b4cd245e0590541c0821785d4bdd45d', '\x01448405217d189e71f70f96a1083c4a40fec0b0fa7e6d5d36cd6e64173478990cb059efa316739dd681ccfbd5f68c7ad953c3ea33b8f4b645f680fab7b314a31b', '3c6a93f54349a0b95da21809c16294e6', 200, 1, false, '\x2d3f139f52c66b3a', 67, '\xb0fe09e3465cb4d1697935a32e145dcd90b80b3384b01896da8d2b520ae0d50e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 224, '2026-12-26T14:41:16.190328Z', '6b67fbaa7f0dd507', 'legal_versions', '\x8ebe1f59b391b8a15156baae28fc5526402edc774fc59bba65f318a68ecf2afa', '\x01e71978322df21e49eede5cae4811baf6f142db25bc7d13265352448f593b54e679faae6805e3d0119b4890df959a9402a4f3330f7baecb1f04548c0a10de7527', NULL, 200, 1, false, '\x2d3f139f52c66b3a', 68, '\x06146cdd1be655267d0778cce7e84ae15416fc8fccccd48c0023db38ade7fdbd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 226, '2026-12-26T14:41:16.199678Z', '6b67fbaa7f0dd507', 'legal_read', '\x8ebe1f59b391b8a15156baae28fc5526402edc774fc59bba65f318a68ecf2afa', '\x019ce3cce103ec25e48b79b944435881493ab60635faf6a90eb4a8d4ae112e51f401e9cbe506c7ee94e22c18975c4fb3c02d3e7f095a751be651ebb7f62a61c42b', 'f13924c74befa31d649cc1b546996c89', 200, 1, false, '\x2d3f139f52c66b3a', 69, '\xf04e5509a1b6a1962532a4dd3e014d6d19c7e74004be7d6dd1dfd3eeeb835669', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 228, '2026-12-26T14:41:16.211265Z', '7e297e26afa972a8', 'legal_versions', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x01bbb9701dbdde56c3bf6944378c35ffac2fe30755c5c17ca06c14b17acc3d6cb074ff526ee84c3e30871e0f2d875ea6473a9735ce8aa543382d1bd7ebbf94dff7', NULL, 200, 1, false, '\x7cd7d130876c24db', 43, '\xe082c6d4919a3ffae5a040c8cd32f2bc8c31e37aa7a5702676ec2069b086d3b3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 230, '2026-12-26T14:41:16.220314Z', '7e297e26afa972a8', 'legal_read', '\xca46b0a933d9391fd00bab8835a48adf751302fa191bf9b431b9ca35b3b1830e', '\x0119b6cfd7e4d2292f3bf0441d7c1322f119bcdded7bdc6856f4fc4b909f05ea0db2de7e84d166ccbfc915363ec7a6b7c3e5e2045b765dbf0a78f7f36e34646f93', 'dc66329fc0d4c5d10059ab45c6be7590', 200, 1, false, '\x7cd7d130876c24db', 44, '\x853aeed16ff1854d420c99077540f7def74cdecd0bff7468539288a4ae80ff41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 232, '2026-12-26T14:41:16.233041Z', '7e297e26afa972a8', 'legal_versions', '\x98e47d35032526e4dc2cd94251bda6358a3cade5f98f2888b5217513a70c0a06', '\x01d6a18dbbb578edfd15b9c3fe6658347a0b190e1018445a7466cb81c286ba15ca306c37f89368c11947e34abbd48cd8322f8ae771f95742f08913731cbb5ff94b', NULL, 410, 1, false, '\x7cd7d130876c24db', 45, '\xb9f05047aacd7841605e1358a8a586e56e90326f4e147a45c5867cb9c8494717', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 234, '2026-12-26T14:41:16.246373Z', '7e297e26afa972a8', 'legal_versions', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x0182233afdf770d10155594fade7c2df3ba5b5e2003f7d791c9d27988615dce17b8097c95d5febb4cb4a6b8075e9e82787070bb23844707fce3f7983c377e447b3', NULL, 200, 1, false, '\x7cd7d130876c24db', 46, '\x91c4557d6bfcf8753fbec49f728f1085fece370cd7b0d46eed7cfac02f3ee120', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 236, '2026-12-26T14:41:16.256792Z', '7e297e26afa972a8', 'legal_read', '\x4059f0a03da00968d904f71efac46294c5eb4d6e5b2af49b0fa75c15255888ba', '\x0184fb7c5f2d5ddec4b1109727fa6575c0fcc11299d505adbef0c25a0e2b5eb34c04ccdb67d4e18593e6a9a1031bdc24f435d21014396359e19256b5fe42a301da', 'd7b1d0e92c381a47c36bdba61a4c3dc7', 200, 1, false, '\x7cd7d130876c24db', 47, '\x14069c86424bfb75bac30e3e6e9ed0ec73ccf156cf4342ba5c5cf9890cfe4a7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 238, '2026-12-26T14:41:16.267642Z', '7e297e26afa972a8', 'legal_versions', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01665b2f37a90b883f944da3fede4352b0e42ede54d283f96fb558d63c6d40c87838e814d557332d74bc58cd661c648be79f069c029ff2887a903bd6d842563ce9', NULL, 200, 1, false, '\x7cd7d130876c24db', 48, '\x5416f4552d040ed90f0431e0c1b6fc9738336f567f0a92ef32fc987f9c7842d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 240, '2026-12-26T14:41:16.277352Z', '7e297e26afa972a8', 'legal_read', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01487f1e76612783ba43a4087b3e8616a219a96243b10c9c264d7318ec2dba4aea592abea3416a9120b4fb25c54f4239667fd84fc7d3bcdf1989d732b6be2d3da5', 'f64e9b41d4f4ff770a51a24e5a79af7d', 200, 1, false, '\x7cd7d130876c24db', 49, '\x444dd65bd15c2d7f6eebff6de452e6f7b2e13c05c6899575d203a3f564dca728', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 242, '2026-12-26T14:41:16.291367Z', '7e297e26afa972a8', 'legal_read', '\x1db24fcefb9865b91ff2418a4aab5a88181ca98a4c03af9f5608b8652f351e0e', '\x01ddddf23fa66d4fdf9b9166de2a16f605d66c30411b8074ce0a0a6d3a486e4aeda462ab0086fb6a9a8d8b1fdaf308e76fc13c902c86f9be1e613755fd6747d41c', '43bf685061074fa72f0cf4dcae3af1d5', 200, 1, false, '\x7cd7d130876c24db', 50, '\xbed66148fa31d6bd37cd2e9200bba9f4fe9fae1405835249ea7905c70ee37d20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 244, '2026-12-26T14:41:16.309788Z', '7e297e26afa972a8', 'legal_versions', '\x2152bbc9fddab9855ef3de5984531c7032af94e375c1ef4de133f689b6895ff1', '\x0108b4d1d10aec291a38e468ed326ab504820a356bd21f52b63bdba4c23ea2826dc22b8a132b9e61d5a2fd88d012fee20b809374a53f7d8d69755e1f97de0830ce', NULL, 200, 1, false, '\x7cd7d130876c24db', 51, '\x8123a68029a5ab279aac240bd9d1769d44b861c06ef001c3d7a1d048905ed6e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 246, '2026-12-26T14:41:16.327077Z', '7e297e26afa972a8', 'legal_read', '\x2152bbc9fddab9855ef3de5984531c7032af94e375c1ef4de133f689b6895ff1', '\x0126ace511009cccf49a39c318319ebb11e550aafa2a0af77cbd5e18f9a0ee7db2686294d9b04011bb40cf627e254d46ca4948fcad7d7373111d88b7d9d7db2174', '08cf8f4065d0b34dbb27d87cf5b74e6f', 200, 1, false, '\x7cd7d130876c24db', 52, '\xb54b9e03c36ff3152cf1ea6d8066cf662db232d6023b96b304e79f651dc12bb3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 248, '2026-12-26T14:41:16.337866Z', '7e297e26afa972a8', 'legal_versions', '\x55239b633e69de716eaee3bb7029e4c4dfd1e3dfe111432576dbc4e68f591520', '\x01f8970e4923bacb8f835248a128191a258ff9afe8eb6bd403108c2ef58fa43c4be69ac19e0a45dae704685ceca5da3af36f6735182bd9cba5c6153aa7391a9d93', NULL, 200, 1, false, '\x7cd7d130876c24db', 53, '\x734c36e4cdeb25fc4a80563f419d821813b024dc92df5bd2d81680c6fae44d0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 250, '2026-12-26T14:41:16.34597Z', '7e297e26afa972a8', 'legal_read', '\x55239b633e69de716eaee3bb7029e4c4dfd1e3dfe111432576dbc4e68f591520', '\x01f83464d51ddb1ff0fe0be993655bb7fd58daf9548f6af398e839ba2ba04cfedd5a0aa954a8dff7293e96db177fb71c378229d802f147942611f999f4b1c70060', '6f4d53f237f31581a873ddf82daf22d7', 200, 1, false, '\x7cd7d130876c24db', 54, '\x9c637dda29ada8bf86af06ef3a77fab4c61899d232dffeb5051a51a82dde04b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 252, '2026-12-26T14:41:16.35622Z', '7e297e26afa972a8', 'legal_versions', '\x6137408072ed7b3c02fec7918391c408ce25a0dda19372dfe160d3223a9a94d6', '\x0168480b94e68ba81783622ea8ba589c335d9371bfb33f9d00273cbcf9c1b1108a97e680c97a51c481f90b3902d7273c3e3ae21ec200577e9fee27b286903ecc4a', NULL, 200, 1, false, '\x7cd7d130876c24db', 55, '\xf62cef129f77259df428d86f60b9e2ab311a919b6de293af12bdac2bb654b096', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 254, '2026-12-26T14:41:16.366027Z', '7e297e26afa972a8', 'legal_read', '\x6137408072ed7b3c02fec7918391c408ce25a0dda19372dfe160d3223a9a94d6', '\x01080d810dd9c6dd3a856d20268c56944c0036eb39d705337dc99f6f969b0fac1915701b4d876966472c3bb9538b67b7af2e0f60a39f338e5dcbf2ea09ca6c1af1', '56451282a851fd378ad6a40e5c4cca9d', 200, 1, false, '\x7cd7d130876c24db', 56, '\xa45cfdedb830f7246c6746211718327b31db4f2cf80e1b2c0aaeca49d82cc391', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 256, '2026-12-26T14:41:16.376244Z', '7e297e26afa972a8', 'legal_versions', '\xdda330c515576dfc9fa196a0fa543f0dd96e9f2b8d646121eec0feda575d046c', '\x016ff864d432c2b56c6b9a13fbe78c7e3826534627519596adec7e12deaf64178038f379957b3ac64bd814e7eeb7887ecc4d7dddb934f186ce629897bf355ca90e', NULL, 200, 1, false, '\x7cd7d130876c24db', 57, '\xc919e1c4c324ffa69949d1f17c3d6dd82ff2e9b0836b90e3dd58d4fd3a53aa7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 258, '2026-12-26T14:41:16.38721Z', '7e297e26afa972a8', 'legal_read', '\xdda330c515576dfc9fa196a0fa543f0dd96e9f2b8d646121eec0feda575d046c', '\x01ac50795bb6608a4a0690e1829e4c92405b65e2af073e34a10099635368a3c5d47b4be1b71b1ac3fb3ddd519f1e37817da5a8e69a374b4551939e46370ba38aa2', '9cbbe3270ddcfa0bdeacdee026dcb76a', 200, 1, false, '\x7cd7d130876c24db', 58, '\x30bf241558a262096df5611586983134331252a48d19a1a036761b06509e3fb0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 260, '2026-12-26T14:41:16.397701Z', '7e297e26afa972a8', 'legal_versions', '\x49371fb06de7990b0ba6589228090df5aef2eeffc1dfadddc786b605c8ed0391', '\x010c5274e1d92bf0865c6b438e96249c3570f756461b85de38eeec73ceb1e13faae7e73de57a686b4e2bd5eefbde1c202c02c262fbd335cacf0be606fdfaa1f61f', NULL, 200, 1, false, '\x7cd7d130876c24db', 59, '\xc6721eac1b3c5610fff4759e227c178626311196ac4f9ab80e1ea33c7dabaf7e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 262, '2026-12-26T14:41:16.406557Z', '7e297e26afa972a8', 'legal_read', '\x49371fb06de7990b0ba6589228090df5aef2eeffc1dfadddc786b605c8ed0391', '\x013b196a70d62b37967a6be9e339cb7fd574d82f3b801fd0c41af49c748b92824b336221f92d850f7d7d090dd1fc705c9fa89f434a736d9e17dfb69a971605ea43', '51add592a75920925a51ed7e9a9c5413', 200, 1, false, '\x7cd7d130876c24db', 60, '\x506dae14ffcd9f28edc5e053109fd859411df855500b14d796829a09b17891f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 264, '2026-12-26T14:41:16.418432Z', '7e297e26afa972a8', 'legal_versions', '\x21dbc2a0c32f8df1bd153eddbfcb750531963282ddf508226c941b81e49f78ff', '\x0170b4a7c1c246c369bc6623fe7edf6105bfb09fc4ea08b94706ee3b6d147d7fb8b1060535b907b0e72c1438d5185e52b0ec9077092f8d030a7079a52ebe6e078b', NULL, 200, 1, false, '\x7cd7d130876c24db', 61, '\xbe2de60c4d835b684399ff59264b39317c62a3b2f7773b1becb2440e15ca96ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 266, '2026-12-26T14:41:16.426627Z', '7e297e26afa972a8', 'legal_read', '\x21dbc2a0c32f8df1bd153eddbfcb750531963282ddf508226c941b81e49f78ff', '\x012915372f06bb014e89808c501d5b67e1d5b1e251c607cba2b03f89cc4986ecdd0176b35b4440811d1e0127cfcea54b6d4e31c0075e5ee06ed28538971edef45b', 'c556cfd0cd8d4097d97bbe336de9b5e1', 200, 1, false, '\x7cd7d130876c24db', 62, '\x4d28cefba724e54bff8d9ebd7038afd5045e393a18ba882cdcb514138bbebeab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 268, '2026-12-26T14:41:16.438199Z', '7e297e26afa972a8', 'legal_versions', '\x157fba26bdc2776b874d084cc64e4954f37ce7681793d91145877659edf616d0', '\x01b74a4e9903ef724ea3d1fe4000a3d98b5c633fe3cf942882a2cd467a77cc7cafa88db2c282ed544bac843ff136cc47288a97cd7f6c74b9696d667b4b3dc651be', NULL, 200, 1, false, '\x7cd7d130876c24db', 63, '\xdf05baec484c08a4c30348e32bb206721452da5cfd30f87de9a5322f2bc8c529', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 270, '2026-12-26T14:41:16.450487Z', '7e297e26afa972a8', 'legal_read', '\x157fba26bdc2776b874d084cc64e4954f37ce7681793d91145877659edf616d0', '\x01ac0df021e7462ec68cc523803b26581e238357e2f3c37465180c11bd27a6defb8729453d80df1f2a11d7f04b16714e8994421f6a6df935b55b7a656ef026f3fc', 'b3fba485d84c8efe00001fced3bebe08', 200, 1, false, '\x7cd7d130876c24db', 64, '\x8237b171b4c31d443277e9862101605fd98029ea00b09c1547f735f720e98c80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 272, '2026-12-26T14:41:16.461354Z', '7e297e26afa972a8', 'legal_versions', '\x8020006875c16e76a8138f7ab1f21dbafe8792ed138f0413ba40404d833c7ffe', '\x019ea5543dce1ccfe6fefeb4b19e2c9f9be1adf55c05a3ae0db5f97986c5b0b36c69959b8a35fe69974958c88898b4fc2f7a4517f60018f96af1ef2032df00fb7d', NULL, 200, 1, false, '\x7cd7d130876c24db', 65, '\x15cd1ba428a8af56d7c33168efad4c40cb0172120fc564fc7fde9d237aed5927', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 274, '2026-12-26T14:41:16.470641Z', '7e297e26afa972a8', 'legal_read', '\x8020006875c16e76a8138f7ab1f21dbafe8792ed138f0413ba40404d833c7ffe', '\x01ee90bef58d53d01d7de4043b58751d265da4d3fa4415794e8c05a6340d787b535659d3b1a023f0bf988b2f3a67383d7b88312d8a83dddc8d61ec2c0c901d7bbb', '90b68798349a266ca7377b7d88ad2bdf', 200, 1, false, '\x7cd7d130876c24db', 66, '\xe108c06a7e7930e9ca8534d065d69ec89ab02917f5a53f3010682233672df049', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x2d3f139f52c66b3a', 1, '\x01c937c01258023af06b0c605b601bf90c43d24a2df6fbc02e1e33cb60a27bb57b46ea73adf97aa02135e60b9d5501e79ae51c75fb5126ab9ab463e9e9');
INSERT INTO vcon.audit_key VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x7cd7d130876c24db', 1, '\x01eac05216c01d9a061835b42c1a0f86fa5d7e2aa5d3224a5b33ab3427e642f267044ef27c5e1bb35c22be5c271faa88dc342ce2d865c348c0d9a3c4d4');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x79f6de400dd27c11', 128);
INSERT INTO vcon.key_use VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x5099e668d76258ff', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', 2, 1798296074991678000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', 4, 1798296075587376000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x0403800f3e07fe07', 2, 1798296055961440000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x81cfee04aa672e58f65f7393101c5d8e', '\x5c4e3277223b8e4bb7927b3ab5455653', '\x01e9370578d2233374a8df9f192868a024db94e69c443f39f4a620b01906098625402f', 1798296067772166079);
INSERT INTO vcon.membership VALUES ('\xcdd200d00c5fb588f93f6eb00f85a094', '\x414a8a151d41d81ccf2242073cb9ba55', '\x01b7ed59b6b0d0ec463ec3d51fbad328381194bddf121b79bdd7093d608ff4b2a80a9cfe', 1798296068979118154);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', '2026-12-26', 12, 12, 7401, 1798296074411679093, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xfae144d58d91d5f009f140055e7fe2ea', '2026-12-26', 10, 10, 6237, 1798296075039508382, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x06802a3d8fa2d0c8', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-26 14:40:54.713927+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-26 14:40:54.759047+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-26 14:40:54.767024+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-26 14:40:54.767609+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-26 14:40:54.769891+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-26 14:40:54.775046+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-26 14:40:54.775675+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-26 14:40:54.780491+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-26 14:40:54.783089+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-26 14:40:54.783571+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-26 14:40:54.784786+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-26 14:40:54.789913+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-26 14:40:54.795828+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-26 14:40:54.801559+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-26 14:40:54.804786+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-26 14:40:54.810675+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-26 14:40:54.81215+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-26 14:40:54.816983+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-26 14:40:54.841228+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-26 14:40:54.841979+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-26 14:40:54.84363+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-26 14:40:54.845874+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-26 14:40:54.846629+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '76bda43e11aaae91a041393c233e7e69');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x50b85100c2ee5370d73fd23089e711495be401e6183e0a94354f54b3ac96de74', '\x011d8f267f0233b8c945f46963a914aa8a11871b98e35c2c5a1db97b605ca9880321482a0e', NULL, NULL, 1798296055976221000, '\x79f6de400dd27c11', '\x0171df1df7e8cabceb6326c28b78622525237053e1662765f03930a26f79ad3a8ad74378a86283a0bc5cefc91d93cf5113a36cd71563e6fc560b08816b', NULL, 1798296055976221000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x0fd69dc95fed85c5c0e1e312017549e0958c3041450ebd9b155891d12bd558ae', '\x01c8a2861a2cf2ebc8a2ad774cbc4790bb1d11bec520d25bed8f8e6145f56d4e2a5cf48503', '\x018e09bba6162a39b483630c56c3c0d1d9d4a2f93cde85f7bcb6f3acc35b1d', NULL, 1798296059780886000, '\x5099e668d76258ff', '\x0160ba81a9595f953978223110d6c3510e85964b972ceb340d92933a422055454374d814969c54b5351442c9b7491e0eba48244970a6584e909c767344', NULL, 1798296059780886000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x379087a388c02c64');
INSERT INTO vcon.tenant_catalog VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x1bcb27520f1cfd55');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', false);
INSERT INTO vcon.tenant_lock VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x8d6ada4f6c75964c7e876c66a4d412715ffc585489ec8e6667f9e4827228c0f5', '\x01a167f15b78f25b9502d0368efb7a81846d1e1ff11f43dbdd454a7e0872e0af9648e0d9bd87840a0039260409', 1798296071122502000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x81cfee04aa672e58f65f7393101c5d8e', '\x01f67b97098bc34ad371dfc764d1654ab9afe8a113046774c76149ecf3c000cafc614eb47d9804260ae4f2', NULL, NULL, 1798296065466869359, NULL);
INSERT INTO vcon.user_account VALUES ('\xcdd200d00c5fb588f93f6eb00f85a094', '\x01245c702b4e8304cd2fd59d1be684f79006998d8d6a425606218eff6c60de90aa139739a8771f3b23ada3cc', '\xdfea43a3e954b12b36bf45339d9173a99a4b448e28f31ca7aeef64ca821921a3', '\x01237dcc715863db3788a1db79bf464363e33512fb547d90668963d957bb1540a6db318efaf59df62cc4fb36b0dfe9e80e89bb6386bde0cf8699e1799f18fa93', 1798296066636959241, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xaba1dde65c4c5b192dd4bd28a9f83ba51005beef75ab843b942f971397c4dab7', '\x017fa2c97d9caadfeb2e5cbc947c0216ee42a00814f9d195f72cd30a2b42c4424d0f3da869e3505b667138df91', '\x174674a6653d5f787eb1cbb051adfc8e', NULL, 0, 1798296070729131000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x4611af1ca22b558c58be931f8fd0ab7e5874b68f0cf5a43cf129e19b84e2e0c9', '\x01f0b37c6b7c4360ef2a5b46dd8e6be525ade4d398ab84660a68737e5a560c3b29bb1457ce78799980537a51a3', '\x46b777863ee38f8af677b570dea40d8e', NULL, 0, 1798296070748170000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xadac7b571e5c1ce7568686672c99b365de9052fa4508411c09e04055eceb97d9', '\x0118acb65bd2822f8497b7f94e950c8e2d8246c9c8140c844e33baba3070d23f0d99efe9ad4a13101eb73251a4', '\xe5436a32d5aced299839b477ad4d676a', NULL, 0, 1798296070766619000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x99aae3c85c8a21888f5eb08609de1dfa542e37572b6d0f93dedac97f59d492c5', '\x0132cbcbc091e5c463065110f8b0dbc7c841a5f897d87dd6f0e2397836688fc11e79ac0b80cd59b2734979971c', '\xdb279b1c6c7758f45b7469330dd605ed', NULL, 0, 1798296070794413000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x96271e36c88d520b5894868233b07981dc5e2b58bef16730209867b8c18b2cbc', '\x01fb695e31e8b666a505bc13decc4eb57cc5d37970715c1025a03511b67fb74306ee3c40eaf4d0c25aaf550e16', '\x84862a3eae56d97ddf30db64620c3306', NULL, 0, 1798296070570201000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xfe157ab746bdb688bcd4fcf3974c7578a2db40917733c6d8043231f8d39cb0bb', '\x012e30ce982bf130c23ecd793cda13e13d7ad24d7838e291fd01cdc0417bd873b4240e24a9649aff00c5005e39', '\x225b63568035fa4f9acec6e6fbe06e4b', NULL, 0, 1798296070591452000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xef228a4c33fbc91b14ac30bcf7164d67d7833dea35ab50ec6be0fceb7161676a', '\x01189242caa8b8b42c8260c5efded2721241bf1b81a366ed461036e454d6063c654e7bd1ed0e7e95f758cd1a45', NULL, 1798296070849581799, 0, 1798296070622032000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x4771ec99a311701de34171117c6952254d9b89a76d2547feb30c3220d3f89eb9', '\x012cc3951f58cb8c842cd841ec4610e253a890a962f9c5698a5915b55af0944ceead3dccb308ca7abcc47dc22f', NULL, 1798296070860313864, 0, 1798296070657109000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xed7097988e64bc3ee32f69c7c0ad0740fcb9bc72b57fb81d5617958b58b5753e', '\x0155fd1f0b3b73dd649ad54d0dde3af8983beff9a534cc18ae5b48138d78295761df8dc5c2d2e59b1e8b8e41b5', '\x3c6a93f54349a0b95da21809c16294e6', NULL, 0, 1798296075810549000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x14d7a7e907e96ccdbb4300378a95ce8740375e2d4e0438684c3590366b47390e', '\x0145c8711735dc64a622188e7d615c97de5b466e7d6b5b6c3f22518fdb99d45ebe93c17648748f4bb36fc3a904', NULL, 1798296070876509307, 1, 1798296070685883000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xae15f3f98b96246e4684586cf52d184916c4145a3f98de228b4b76ba9d3c39b0', '\x01b281cea12bdadfe95a8034ab2805150ba97774bebe27541a041a4c1cfe55f58cc075e0445f818c5d6e1dece0', '\xf40d218a2d8ab4f7abf5b1f224b601bb', NULL, 1, 1798296070705408000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xa82660309e6aac6f47eb9496dce1dc0bf38abcaeed0bcad3978c2260bdae86ea', '\x01e77ad6470f4cb90852c141ed85470e22f92bd40f59ae5fd38992b4a3a97a6cf2a01d8dd41858034f19d6abcf', NULL, 1798296071192103211, 1, 1798296070957119000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x3e6122caa372113e9f96a4dec523aa5fc453732bf2193ae0f4525a798f80a81b', '\x0178133394cc2f3c27e223737073458fa9c06d79658c01a3f083ca43e736878a4df07eeb5b48ef6214f3a86a79', '\x08cf8f4065d0b34dbb27d87cf5b74e6f', NULL, 0, 1798296070998031000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x1425120eda00985fbec3a705f89bbc3a3302372b74641ca1f84677bdb422a1ca', '\x01fe499881b41e9594d1e3063c0a485b7584a0ec212fe45705da156178da55f784357b5c992d3f73c1e4af9212', '\x6f4d53f237f31581a873ddf82daf22d7', NULL, 0, 1798296071018447000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x962dc651edfa44eb3a1a74028fd7210f939e5ced321684b530da7076b7e092ed', '\x0125cfa1e5d0ed566d849459c0ad515858cde59915f247382169ba49deb072275334eaf51ad593042e059e26de', '\x56451282a851fd378ad6a40e5c4cca9d', NULL, 0, 1798296071037185000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xadddcccfa17688a81a6cc294e171c326ecf5d9e71da1e8ad8bdb55087e106b59', '\x01fb272004219612641eaa5a0fb5201490743fabf73501b1ffed765b2234499a98d100510ce40b41535f7e5a3e', '\x9cbbe3270ddcfa0bdeacdee026dcb76a', NULL, 0, 1798296071055777000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x18778b715759c82cf2d66c3d50962154846eee06a380ccc7f3559fd19dd85352', '\x01331f1a5d38456b1ec286f0043cb62408cf0e16c9747b732253995dbd046561649d69b0fc2c77c2ef2af974b9', '\x51add592a75920925a51ed7e9a9c5413', NULL, 0, 1798296071073488000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x4df0a466fe6330dfd80062ef81f71e5ad6385bd398fa8612bbae7073c753a5f3', '\x0133c0c9363cd637696342fcf9997f8712e485ca8f2fe9166b4695095dfb2ca24bf16d9fbb9283d098fa72b67f', '\xc556cfd0cd8d4097d97bbe336de9b5e1', NULL, 0, 1798296071093183000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x77c0ffad30fedfbecb78b45438be81ea355f7100eaca590b7757cf1ecc581ea3', '\x01110ca8ded2beece2482c002aa95e45b2a52955418001c74aab3cd7a61b91d976a76dce68b26dee743e729131', '\xdc66329fc0d4c5d10059ab45c6be7590', NULL, 0, 1798296070903780000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x829d48ec9808a75860836852a86458e2acfd9fefc7c371a34abc1a0a9fb44a03', '\x01a8850b6b6568c0ec2febf0b03b48c766b9cdf1a99b7a2e29a5064a792af4f11e2c8878debc12d3a380d8e301', '\xf13924c74befa31d649cc1b546996c89', NULL, 0, 1798296075841368000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x1a02f13a313fe8f5a481da837ab9f3bc782e5ca05c326b1063cf135e11b8b343', '\x01e4a88762528d844e31601a0563f2cd02dd673562fbc8c2c37e38838879985482ba4bbec004b6c55340e06d45', '\x43bf685061074fa72f0cf4dcae3af1d5', NULL, 1, 1798296070978358000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x2c555963a1b0c2ee1b41f9703b8d8897b746ad97e83a5c5a5946fdf54411ea14', '\x0197403747045355afbc8f453ab497db17f4825e4d20bca002abcea350fac06e541207ac541de759b994d50e1a', '\xb3fba485d84c8efe00001fced3bebe08', NULL, 0, 1798296075868069000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x38d240419d80f19ad1504651d841d6a076c392f9afebee883b2b03efed6f08a3', '\x017c5a69c47253855484175039bf879771ed802b83683a7cc6be5de0eb7692f5a036dd54bdde54c808bd01be4b', '\x90b68798349a266ca7377b7d88ad2bdf', NULL, 0, 1798296075900125000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xd7b1d0e92c381a47c36bdba61a4c3dc7', '\xa82660309e6aac6f47eb9496dce1dc0bf38abcaeed0bcad3978c2260bdae86ea', '\x012986c3e6d0699feea8677fbd70dbdeb5e7c5b8c8eab4970b20997ee579bcd481e8247bc3', '\x01732fc3050912296b24b8a62d0b9f25cae5932e5fd53ee275296faf4eef', '\x0172d9949d6f6619d31706eb5bb8bafc7209ce4966243fd49a52a6bcd98e41fc07370ef54e', 1798296070957119000, 1798296071192103211, '\x5099e668d76258ff', '\x010ff183e6da989976f839fd806c98bbe41b90d443d3271662a7125e01bd10f10ae052839ab03411afe53533d35443e11c5915a7badd3b0884dc9c8d27', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xf64e9b41d4f4ff770a51a24e5a79af7d', '\x1a02f13a313fe8f5a481da837ab9f3bc782e5ca05c326b1063cf135e11b8b343', '\x01610720fd06d8ffa050a86f22bdd01d334af2fb69c223239c4cb1990a5a372de82355ec15', '\x01213a110715966f31a759dbc58ada77ef7f43b2122efc844d495f763fcf', '\x01f34808d116195017e2af3f72101aa3e0174f7ee68d0896fd704eb28361ef00d07ebc62cc', 1798296070978358000, 1798296071221757000, '\x5099e668d76258ff', '\x0123d2eac84caabceb7f11d8ef5344d81a9b9c29a90164ecb100d402a76f6410aa05144c08aa09ac8817dca2965fa6a8d7dce22366d313fed9682cd991', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x08cf8f4065d0b34dbb27d87cf5b74e6f', '\x3e6122caa372113e9f96a4dec523aa5fc453732bf2193ae0f4525a798f80a81b', '\x0176ca7397ba39eaf81d9288617c1a8398f662e1877bc43d4adf3b96e354d0826deae0103c', '\x01eaf8a77133aa48d38a71bc1b486b84f31448164970ae1bed70fc74b7cc', '\x010aa04f1bc861263f543a0cbf9c2c25791c3b9f1da0ccdf19c3cf7e8219cb75be30434dd4', 1798296070998031000, NULL, '\x5099e668d76258ff', '\x01de04da45d73cddc327d91c0af34832b438ce08ea1163fa4c48162f0dc15a7c336a0d5952e98b772faeb77ef6df1900a71b9f8405d83bbd9a443ce055', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x6f4d53f237f31581a873ddf82daf22d7', '\x1425120eda00985fbec3a705f89bbc3a3302372b74641ca1f84677bdb422a1ca', '\x01cd78e343845089029909a958cd80b12d73e93e8a70d890048aaff19e32a0751796ad4610', '\x01adf49e499508d5fd753a96dfa5bd31f056c77049d62d887f07c30e4ac0', '\x01a382bc8a0aa7d0e40c730adf8373b4b032ff54b2091c509a22d91b4127facd9695956ec3', 1798296071018447000, NULL, '\x5099e668d76258ff', '\x01db0ca579aabb2c19de076e0f4a3d17e29b84b7fab5af22200b611130878b16f37de5b32c6167fe4e7a75274f0a258684854789a2ed19ddef90ca8ba8', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x56451282a851fd378ad6a40e5c4cca9d', '\x962dc651edfa44eb3a1a74028fd7210f939e5ced321684b530da7076b7e092ed', '\x01010f9eca06f955dc0195b9c1ac33ac23a82627cf9954c3740fae2e11d3dd19e7448b57dd', '\x01c416b5dd0f0463b15b621557b76085456651482b84ea29c8503e9c0753', '\x01ff270e200a68e715e214fe4ec4c64b9a5569dc378030f0a9827f09f35f55913905d28cff', 1798296071037185000, NULL, '\x5099e668d76258ff', '\x01a5a02f8050e9256dd772311bc9756cdea85af7fe58a48e7780518d9bb58aa857820f7e24712c580cbe59443d08623bef33c5266a1bbf9632e1773e01', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x2fd961ea02551cd7d55c6888a2dc6989', '\x96271e36c88d520b5894868233b07981dc5e2b58bef16730209867b8c18b2cbc', '\x0133541b49800a4b6903e2c30c362269d156d41bcf2f6ff5af59175abf953bb8eb10d8d9f3', '\x010fcfa24a87f4931b2108bfb599c6f18a2c9d671fed2d8ef871bb7e9f23', '\x012cf6f22c66dcc52291c28d3727255ae1bd5fa45262419a34707db5d3b82722a022d03e75', 1798296070570201000, 1798296070815065000, '\x79f6de400dd27c11', '\x0133c68404fc488f77f7a30626b07c37c6cc93dc360868f64299d99797f51e4597fde1514ada15473b19b37aa5bc4bfca5859fe566b18e5b8be899895e', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xf3df89d52919bd2e57865f389fc9ef0a', '\xfe157ab746bdb688bcd4fcf3974c7578a2db40917733c6d8043231f8d39cb0bb', '\x01ffd80c288b9ef4593c090f09adf1a87fac71be6845c4a2cfcda4144d785196cee0bc63bc', '\x016b7c3c38a13ec5ee374d1f90764dc2227f995cdffe1a4ca62604cf1202', '\x013d029e20eec603c3454f4387201aa0f6228e1bcb031cc87174f431250437cdcb3c2311fe', 1798296070591452000, 1798296070835615000, '\x79f6de400dd27c11', '\x01aecfe2e15bc45c794abb9fcdb2da09bdbd9ed67a982cd5f48b86fd80d44e7279a4aad8d03acab2e1309f08623bd55a41c48b7d27cee8fc073d6dc847', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x49bc4d03a8c939859ab0bed4344535d2', '\xef228a4c33fbc91b14ac30bcf7164d67d7833dea35ab50ec6be0fceb7161676a', '\x01a1ddbb21ffab652442fe8d35469c19a2b960ef0c6c8a919bef5b9936f376562ced4d1f13', '\x01eb82619e91e3223a0b870094bdbc366731625af04e952e50a666faa356', '\x017206b963623df6c0f6bc3dc3c097b2c29235aa6910460bceecb583e8efa5a9f26f1ed6e7', 1798296070622032000, 1798296070849581799, '\x79f6de400dd27c11', '\x016564a424c07d720d88a9826ebab31ca84eaaa1c18180153c104c94fecf9f8364e7d8eedbe7a23cbc18748ddaa5f5b7bde953f08eeddd9b9ca0b4a895', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xf57a7972a996665c71bc6b21042b2dcc', '\x4771ec99a311701de34171117c6952254d9b89a76d2547feb30c3220d3f89eb9', '\x015383b25c31b1da3f4e49eb79e2bf3b4552aa7447d6b8e7c34456e9b2593934a0cce21cc3', '\x01119b69c0c120981cc5243b4bfdf9353a818aa7ee6f71e0fe2ca9969248', '\x016ca8c584556f0a9bd34cde9969ba33ed6988dcf9eba6502e9b0db749e85f4c0efc92c0fa', 1798296070657109000, 1798296070860313864, '\x79f6de400dd27c11', '\x01416413caa15ba90afbd9361d711dd81ab7619a783956f48fed90cc3e8c75fd4b3369cc7e772ba3379822565002f4cd52d393add5c1833ad78905e10a', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x9cbbe3270ddcfa0bdeacdee026dcb76a', '\xadddcccfa17688a81a6cc294e171c326ecf5d9e71da1e8ad8bdb55087e106b59', '\x015139dfaae90285b50622b60a9f838bca0e91f7c61034b927c6823f59c91f961dfbc58e21', '\x01de44a7e6c59207f2393a9da395e656f37b34854fbc5cab1b07b7750745', '\x01b2f1651355199d5039705d433acebb9589eaf5d20f063f81a5bf896b8b66a18aeed8260a', 1798296071055777000, NULL, '\x5099e668d76258ff', '\x01031a77e60f6f1f2ac386844f81f8ecf338d619de64edb125a47319e0b5d332654b08cc6c5d81a6808f2e869a3255b5ce6d500ada86b6fe8d56882cda', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x51add592a75920925a51ed7e9a9c5413', '\x18778b715759c82cf2d66c3d50962154846eee06a380ccc7f3559fd19dd85352', '\x017325330a45988862ba2100ad95db302ff6a3144cb212a0f41fa1d54f2d5894c7739ae289', '\x01ca45181fcbdd2558a0443b27b410d63eca1569949538828b7b4261990d', '\x018108a95f4543dc02ce12b1a5a308a43929c294a08fd782816915a074a1761e509c44bb10', 1798296071073488000, NULL, '\x5099e668d76258ff', '\x0164bf377f23caebb1e391ed677f00f8e61dcf83529d552b78c67b54d679b0edc9915e75172cd6aebd28cb0e9e89f96d679d42303edae43375065ad335', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xc556cfd0cd8d4097d97bbe336de9b5e1', '\x4df0a466fe6330dfd80062ef81f71e5ad6385bd398fa8612bbae7073c753a5f3', '\x01228e7e97701fb7d45f43e7a837c4110a73c96e956ffa8cafd8bfc80d695a563f41725dcb', '\x01b688abb532fd1561eb1ffe3c188e2fe9b72849c044e5a369210aa16b58', '\x013232c5b257b3d122a5408f0d774bd3382d477c6abf237b761bdee1c65787a6aa5b6c4bad', 1798296071093183000, NULL, '\x5099e668d76258ff', '\x0195fa7573fa12da67419fe34b27753cea0625af8f3b0696e94bc67ccad7fce1507cc8f951bf212b015771ea21043757e8d9ceeb7ac7909434a6fdbb71', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xdc66329fc0d4c5d10059ab45c6be7590', '\x77c0ffad30fedfbecb78b45438be81ea355f7100eaca590b7757cf1ecc581ea3', '\x013861d64648eee4a1adb36644d116be3583d106e0e2396472d023d9510d0a371ec96c28cb', '\x018cd0e291ecfb3cbf4089a3756ffcc7426a755d4a34736bcfde4af93c82', '\x01d7be275f1857244ca20ed28fc1824de2a73137994b2d3e84aa70c3aa1a9b7a7b3944d1cb', 1798296071111612000, NULL, '\x5099e668d76258ff', '\x01675676d0768cfe4b3b708c4dfc9f9bbc859b23f1a17bf729fce44b3788b07a6f9fa4bc00cbeae27101eab4a5b2201a1b5dc4a6b2f387d48b872db483', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x43bf685061074fa72f0cf4dcae3af1d5', '\x1a02f13a313fe8f5a481da837ab9f3bc782e5ca05c326b1063cf135e11b8b343', '\x01ef2e60f3beb0d3c226087af901cdbf3006189f9dc7bf7e6210a4a0322e61a93220f949c9', '\x01ad9bf547aa55babe500e20ac5514bae599e35703dbe217cb2e09da51a9', '\x0173d5e1f4145dd3d3926d7c90f16d2215c6bb820e7aedf996dc7f48bea3f6f74f5e283c86', 1798296071221757000, NULL, '\x5099e668d76258ff', '\x015646399db70002f43cec0c508016dbd8f79bdb06b204ac2a9ab381245945a403ef35ca3bb995a51c354476997039866464a9d0939c088ef84fa0ed7a', '\xfae144d58d91d5f009f140055e7fe2ea', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xbc2eb4e500ed021488289fd5777e115b', '\x14d7a7e907e96ccdbb4300378a95ce8740375e2d4e0438684c3590366b47390e', '\x01d9c0bdcce56210f9b58a90e6723ff91e67e383aab6f4b3ee72a70c45f8fd0799c1e150e0', '\x0112281b8ea4b6c09795f9eb4edbdbe4ab60bc7923a889b1eeedf143070b', '\x01efa314c4826386ebad8757b83aa30db4a5584eae0234e601dcfadbe1091c0a382cc3b78b', 1798296070685883000, 1798296070876509307, '\x79f6de400dd27c11', '\x01e33e30a1885764be5fcb12dcff4224607d801f58f8e8500e6d72f4e5e6a3b0f13d0312e70f50d133dfa2ff95e5d6e2e7ca896a2bfd77539ae3b93aa2', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xf40d218a2d8ab4f7abf5b1f224b601bb', '\xae15f3f98b96246e4684586cf52d184916c4145a3f98de228b4b76ba9d3c39b0', '\x01c6cd9af70ba55ce8a9a31b0c96e7461eb1da5237701d86bf79f2a73fbcbd3d5d8f0d49fc', '\x01e6f002a7df650ab2d70919204b69dd67734382992bf9e65bb56cfc31b6', '\x01e9f2ee184c0acd58af67023dc9ddda4ba637b58d47a2c2ba41150fae9fe3bf23cda2b3e9', 1798296070705408000, NULL, '\x79f6de400dd27c11', '\x0193c182425ca059232ba52665f6130e60eb3512b16bc88fc0cf2c721114a44378c8634ed9e729debb4c21ca2317a53db913884f0b832526af903b5c43', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x174674a6653d5f787eb1cbb051adfc8e', '\xaba1dde65c4c5b192dd4bd28a9f83ba51005beef75ab843b942f971397c4dab7', '\x016e401c5cd4fd952c89e27f743c5c0fe5afbc0cf4ab5e7ca80d49b010e826450ecf85090f', '\x01bc2df33649e6d743e97319817847fe1ca3d1c9988240921cad7dde9342', '\x0135e521d505e4470ef2fa22c85a96a261d947db83bdbbccab751f9586fe0221340a20a26b', 1798296070729131000, NULL, '\x79f6de400dd27c11', '\x0128ca3805e818c5a832711f704d0fc3c9f8ff05a89a26bdabf47ec6dd9aea3e62680241478c21c28c8724449872aacc5a8bb8c26ece358ae326d5c17a', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x46b777863ee38f8af677b570dea40d8e', '\x4611af1ca22b558c58be931f8fd0ab7e5874b68f0cf5a43cf129e19b84e2e0c9', '\x01da97c8040126705f4a431e0a03526c377e7797b28687055e98df0cb2cee6fd4658618d23', '\x01659f7c6a018c456f5aa97b5102665282daa2e8f7d7e58568b046b2901e', '\x01810f5c0581ab3c034bf5dfec59711327dc3b6bc489d081c53d8af1d0d0fff5fbf8fe72b7', 1798296070748170000, NULL, '\x79f6de400dd27c11', '\x01562799620f3cf523a248728f902aabfe5e1a43893246135a17720ba17a472d901fcb7fb2f867c2f0774cfea3966a75cec8d96005567f73133f20d1a3', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xe5436a32d5aced299839b477ad4d676a', '\xadac7b571e5c1ce7568686672c99b365de9052fa4508411c09e04055eceb97d9', '\x01844eb83f5af46c9a31147976b22186644e3aefacde3713b3f83d05a74e4b6aceda721b5c', '\x011aa54e6b56f900dd466bb3f79ce27c7ee84e0800bdb64cf09073860ffc', '\x011b6b8c42c2f05e4e654525e5d58f38bb536a6028b56f63a32f13290dfc598f981ff26012', 1798296070766619000, NULL, '\x79f6de400dd27c11', '\x01d7c04be569cd164cb7122962862f4f454ec85e81c4dc218b984bf276f1e808798d4384e44b88d593b1e946962d4671044b19482e4f6c20101a37d50b', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xdb279b1c6c7758f45b7469330dd605ed', '\x99aae3c85c8a21888f5eb08609de1dfa542e37572b6d0f93dedac97f59d492c5', '\x016db62cfbbbe255f767e75923a9ad59d22220708f65cbce2fc55e763122cdd1d0d6a32800', '\x0120d7fd739270ce5a91979a5047a29ed1ebf1a3460be4f0ddd85e70cb03', '\x0151d95a93bd2ceec9d56a67c9f390bd1582dc401cb419b0b1e6e140ca62ea4968a2dc426a', 1798296070794413000, NULL, '\x79f6de400dd27c11', '\x014b7223f5f0ec994b2c8ccc302d07cd483a186b7fed24b522608b475ffdf43fde5dc1237536f9613e958a2982519b93b807049836a01e0c0fc239b928', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x84862a3eae56d97ddf30db64620c3306', '\x96271e36c88d520b5894868233b07981dc5e2b58bef16730209867b8c18b2cbc', '\x01380813262c5c15ae2f594429b9a577ca28ef68efa16590c6c252a864383a8573c70623aa', '\x01396bd95c51e97acb945ba91601c66b4e69bcdc20e8cf8264ca7df8175d', '\x012751af458daa6a87b1bd6ce20b392fbd69ab853c1ec5fb9783dca0e40e5d5065b01d6ccc', 1798296070815065000, NULL, '\x79f6de400dd27c11', '\x01b6cf1f4b5c2722cd480a9293a2a17cd5dd2c607fcee69df5299f045826dd5f74fe3352fb7b390c00abeeb75aec1944b7ff1fa5f0bcf5467ee64737dd', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x225b63568035fa4f9acec6e6fbe06e4b', '\xfe157ab746bdb688bcd4fcf3974c7578a2db40917733c6d8043231f8d39cb0bb', '\x011585040986976966ad435dd366b619855ce8f5baaba1e990851011b57f62ae50b177e722', '\x01abe53cdd285e6360ac61c278748a578360c2849e10b93d582077304800', '\x01ce3de8df3e3354a4eb04191f0f384b0e10824eb6d5ddd42d8d9c19dc99e4d3b1fd2c161d', 1798296070835615000, NULL, '\x79f6de400dd27c11', '\x012c6e7af2b2bbf2d18f31ab44a095880701e4b36aade72e481efa22e36781dd60eafd5dec0f360eca6c46e1136ce6eab02f719fd0833427ca94eb82c4', '\xbfb8cfc249eefaf27ac5bce122b9a0f1', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\x3c6a93f54349a0b95da21809c16294e6', '\xed7097988e64bc3ee32f69c7c0ad0740fcb9bc72b57fb81d5617958b58b5753e', '\x01e174e4fd34d21f0c83539ccdffeb79dbdc74c9426d65d7009b18722051601e5bea2dacae', '\x01d0ee3e048474f9a9bed0c0aeaa716ca86e12accae6f22ca370175eacd1', '\x01c97c84b8b8ff71215bc0e8bf8ad1e4e2b1adba4cc1d6b127e1b81ea0f14735782be603b3', 1798296075810549000, NULL, '\x79f6de400dd27c11', '\x01ac942aba35adf16b369bd2ef757cda4fcd65ec5579abaa2a0eefd94f09bb1f4e04c2802c7cdbb4367994131d5809972395127381880827d1760bda0a', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x5c4e3277223b8e4bb7927b3ab5455653', '\xf13924c74befa31d649cc1b546996c89', '\x829d48ec9808a75860836852a86458e2acfd9fefc7c371a34abc1a0a9fb44a03', '\x0137f6c5d9dfb4895e2b08cabfd27a7bcc65ee38a6bf6858ea4cc9a17f808d8c5d2684519f', '\x01b5db686bdd37589369443b9ad5ae19a95f3d27c4e7e1dc164c75e9166a', '\x01a3a75a88d8df8fe5396a802aaef58e50ccc549376e2424ffe500b968472887f50bd64000', 1798296075841368000, NULL, '\x79f6de400dd27c11', '\x0192efb5da2bbb4694a8331d6c3f0b75ff61678da6da3e1ebc91d053a263c422f392761579b634c194c67c6b5ea80402275ac47cbb05e47eda776dc182', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\xb3fba485d84c8efe00001fced3bebe08', '\x2c555963a1b0c2ee1b41f9703b8d8897b746ad97e83a5c5a5946fdf54411ea14', '\x016714f98d2eee504046e4d3ec02f4b66781dc4e51864e01d59362cf9a09298745f8875211', '\x01e6ade4a33ca85b22e5c5db4769aae21a387e32472899339e9c2468d303', '\x011b132a6490fc8515a58d6bfcff97189bdd9fd0294a604837ddf9a9b925d03040bc90a8e4', 1798296075868069000, NULL, '\x5099e668d76258ff', '\x014bbc6d765ffceb16813739ef58f491490f49cdcd4d0ea71fdc221a24f0cac4460a42c018538e814ddf4803380996a33979a7c0694b60a4bc02d3bf76', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x414a8a151d41d81ccf2242073cb9ba55', '\x90b68798349a266ca7377b7d88ad2bdf', '\x38d240419d80f19ad1504651d841d6a076c392f9afebee883b2b03efed6f08a3', '\x0192accc6ef23070283dbeceb0b8039a84628fab8c1b16826af2acbfef3304947696b10bb4', '\x012fd0ed864912737fc35c519d83214f7975b552100f37145cda9594c1e9', '\x015e899634580969c20907df3b8c314abd040d402293f80cce1017dcdcbe35673a67c68b2c', 1798296075900125000, NULL, '\x5099e668d76258ff', '\x01ae31b453e441e31ba4bd428894e1a6fb39463430b23acae93beb8a1ecc8731ccf14d13b25fdd7dfec9ba1f6f61b430dbfd94648453c199ed537fb2c0', NULL, NULL, NULL, 56);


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


