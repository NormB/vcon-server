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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-25T22:30:44.498042Z', 'cli', 'tenant_create', '\xf5fdb6f90af537996d61217ff83252d8ecd5ec6541dc17c422cd7144d185f137', '\x015bfbd6e04d79a3a28d495345f7479ebc91192d8946f975e62b68410a4a027f03b63fa832a1fc1478a484eb748ee456e97d84862d10dfc755e17b3b98', NULL, 201, 1, false, '\xc42024ef1bc58a51', 0, '\xb284d1c1e24b2c9ff99591f87732b04ad7a1cc7d9dd58a2476e6443c6542acf4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-25T22:30:45.629453Z', 'cli', 'key_create', '\x1da8245390119209b49fd2a099d53759c40d75ae4ee88009f8cb86597218dadb', '\x0128661d3e677eb38af21ae6c684814fd8f6952bb611fd81376d1ce5079366caf3d345bed71212e467e9d1c55e', NULL, 201, 1, false, '\xc42024ef1bc58a51', 1, '\xceb600d8313d3c9c1cbd15078073ae2e4c48bda365dd027e3b0162fe4dd33f37', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-25T22:30:46.707626Z', 'cli', 'key_create', '\xdb177fca8f38f40a5069a65154bb233fd2a9f4ce3c0e6de92c8f4bee192baacb', '\x01633898497cb144e96412039ed4ad56743c5a3cd1335bed64a7a777a1ab8def0aa9aeb8b8c1524b15226e8b87', NULL, 201, 1, false, '\xc42024ef1bc58a51', 2, '\x7f5f7e69d27ea0776b5a357c00d1e47d60ed9c6cf8745ffb9990d0f1bf6bd776', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-25T22:30:47.868507Z', 'cli', 'tenant_create', '\x87d9736f92764fc87f565d019db613d9e006bc178bf13c3363a8fc78ffe6a364', '\x01f38cc15a0eb417e47785b32e20b5e92a36ede64481684952005a21a81096bb8abb1a16489b6a9f2e812ba58456362742160c2df456616297b21f53b5', NULL, 201, 1, false, '\xc42024ef1bc58a51', 3, '\x0ec4b94d5425a499e7f42848fdc3deae55bc9e3a3b21fa75bcfdc6ad2847ed1b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-25T22:30:49.000968Z', 'cli', 'key_create', '\x4562868667401a48c927fc7d2b9c130bab2e19a6d7ef77c0dc9b0d3de0490696', '\x013f46161e5e4c23095f7bf9b25f70a82c876f607e7baf9b554755e750af58825eb886f9315e0c73d4e7066077', NULL, 201, 1, false, '\xc42024ef1bc58a51', 4, '\xbd39d04d4254cdde89643795e70f61d08b2147e4eb99581ba6afcfabc8069786', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-25T22:30:50.162053Z', 'cli', 'key_create', '\xda384c417094beb84e8cd91bb9e59e5bfecf88d339146b675d06fc1a8f233cbb', '\x01ba4c50101e01e6c17914bf78d508909d84203427469adf286d564ae26b33e283ec0f21d30c7f6a170e87eb9f', NULL, 201, 1, false, '\xc42024ef1bc58a51', 5, '\xddb84e3a1175f04ac11bfad17b9d15b99d0d1a6042041d633c97333d7cd80669', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-25T22:30:51.368625Z', 'cli', 'key_create', '\xe791d6386a1b82c61034ba833b6d3c2c7a8eda33bbca41fb84246cbfa1cf7b28', '\x011f352d032c51ae78ed864ddc01ef546bac66a6ad6b0ea45b8fc75058c67c77ddb013f885b44276294199dd5e', NULL, 201, 1, false, '\xc42024ef1bc58a51', 6, '\xd3d9f70e3139f74d3b6be17d9731ae9fadea1576de779166d9404fb5bafe2664', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-25T22:30:53.628399Z', 'cli', 'user_add', '\x5843bdf3c2863105774e360e6228ceb326c9a3430261f411e6aa7fd580c54b5c', '\x014f89b50706d88968757e7c27fbc58a8955862087c9682e879496537c3bd38b0f07d1a2e5a6b8367cabdc96885ceece64f36d800f0c64161e0a3278b3', NULL, 201, 1, false, '\xc42024ef1bc58a51', 7, '\x3e1619144144d90618f2c6ae3a7e7c4a1ddb4c59d34b37db0c7e199c6c56ee18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-25T22:30:54.727237Z', 'cli', 'user_add', '\x2ab7e76c6f91dbddfc6fac5be57e208e0493ce6a0f468980de09aa827a0f82ea', '\x01a2dd123f7cc490d11cf74eda3d9507dca97fbcf0455bdab12e8005cd7eaf6e892130f3392f8825296b9ae68cce4fb6079985e75841be418d83094541', NULL, 201, 1, false, '\xc42024ef1bc58a51', 8, '\x99b505c39915cbf4b1ec53f62f7ec0962372d69bb8da8e45120bc19fd78c84ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-25T22:30:55.836379Z', 'cli', 'membership_grant', '\x53d3faecd10365daa97e4e2a83dc9d002c423e3dd68c74ab0662b0e39be37950', '\x01cae32b84dbc2bfdf087ed1f5b0041b7d12bc47047bbdaee9ce86b90ddca75a9e39f15c2e3b578ed401ac5ef0f73965b0834e5086f8801adc5d21409761f7c2495550b2c12ad36c5c2b8665402803a95b282fca1f5eec29a9b1de732b3c8d93fcb1e2ed4c', NULL, 200, 1, false, '\xc42024ef1bc58a51', 9, '\x30c2f2835e13b8d9d009d8b147d27298ace3263cdf00a4065ac43f8dd93b00cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-25T22:30:56.964046Z', 'cli', 'membership_grant', '\x6a169a8104bae5eea9ed85c334a5ab6e3598b5313f40407263f4d3eb4052fa9b', '\x0152d9fcfe59ec3f7d6ac5a89faac7c57e13bf8be868cc48fa28e78f70f19b821bca0f509dde6900127b3c7f8d064382d1ba1277aa4611021ef47500599223fcb3b5dd0100790996353f41fae405d6c9dc14c9f5ee17bd23a30927005e006f7753aae00ad765', NULL, 200, 1, false, '\xc42024ef1bc58a51', 10, '\x01f5b8f84dc0d3aa3fcd4396804ef418b7a72e429c72222341e2524955f82bc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-25T22:30:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 1, true, '\xc42024ef1bc58a51', 11, '\xa9802dfcc5898e432aca30e32d6a762419a1bb4813fa9a52e4e361ec1da67664', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (26, '2026-12-25T22:31:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 2, true, '\xc42024ef1bc58a51', 12, '\xb71d4fa55457bb5225c8e2cb478b6eb1e1f6b3d862420b96c3b32367203a5351', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xc42024ef1bc58a51', 1, '\x017a659e4592e033bbb3147da3de614fba3b9c7b54b58844bd78eff3534a25a49e92cb2ae265f3131f5795137faf3281b915cb18f6bfc5610df30bb19c');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x3b2beeed48b8fd92', '\xb8dda6a227474ade8b3fa712aee84915', '\x1d565b79a6ce8c5edbdc86fd6709bc0b6de3f876078f43ad1a93d8bc605c0f2f', '\x013f32c3d75c8d818cc38bd8c0047cb184beea85b961f219bf61807737e239c73a', '\x0136c37ef86dd0077ef6e94e34668335734737e11f0c5362f6b8b6788cc36e7ab1298411cd542544ce158a7c', 1798237846707626000, NULL, 1806013846000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x9e644be546f3009c', '\x65552f5bbc43d28169ef529162ede009', '\xccebcae0e1391ffee265c8a5c7efc15b57d6876c375aaa7786c88055cbb39585', '\x01c66aff86032aed6338dc08166da223435a1a254d8c6154964c083b9a96cb281f', '\x0143ab0288d7ccde5a9a9534feab241c8a222417f8d5104d3d6120022cda1b3257adeb72da99e0f4f2636722', 1798237850162053000, NULL, 1806013850000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xacca47a11ae41ff9', NULL, '\xaebf60673d2d5168070c0e809d18fef6e5de0f07064b0600e2f5c24bc7a784f3', '\x0199eeaae077e9df92aa0749c2c984c0f5475063c43e3fa3b25075dac75d9d1c033a', '\x01121f20593a3c43bfc62c1118f82fcdece7b09bd72f3198410d2c05aab476c3', 1798237851368625000, NULL, 1806013851000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xeb84bba487f399f7', '\xb8dda6a227474ade8b3fa712aee84915', '\xee6d3778f2e9e45159361990d116e4613b80a2e724c5217b35179497b64381ff', '\x019809e1aa04ab6adf3d2f19ea294093f4475449b16909cc663505cf0b2ed273b4558a9e46533a64bd6f8eb093b928f8a6042f8102bc9f9fa7c9', '\x0136b863b915b36e8400c3bc9e5d6cde5022988d8ac4ad734c605c3e86f09363158a001eb095bab0e628fd8cfd69', 1798237845629453000, NULL, 1806013845000000000, 1798237860000000000);
INSERT INTO vcon.api_key VALUES ('\xf0d5e1f0bdbc324c', '\x65552f5bbc43d28169ef529162ede009', '\x72a1883706f8bda678fcb84707db501b84ef36854a411037616b05ef6bb8b3bc', '\x010a11c20817f7aee7fb1f22be3cddadfa8fa4e977a62229a23429b8eb3f26d7c15303cb451870a00f7493c2d6a9c1d4a2b655311c113ef1a091', '\x01f65ecc2fb0f1c153067ca774d7aba7c3d219d884d401ac807bb01d241fa0be7a8f4f62c89b64a9886b384492e1', 1798237849000968000, NULL, 1806013849000000000, 1798237860000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 2, '2026-12-25T22:30:45.635869Z', 'cli', 'key_create', '\x97f3f498d2b0f0d8f0749d7c49f58fea47edec117c8489100be6f435888b9278', '\x0150b3ef07723aa4d49d48265e431c95918fccd64eb77d0415376f343ca64c74989b40a1645c0ee9b424f22d79', NULL, 201, 1, false, '\x00a844ab5b0f56a9', 0, '\xdb8481645386a3f3b215e46f06450e9677a4d4c7e5e8a4f10c46a7c3517decdf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 4, '2026-12-25T22:30:46.713865Z', 'cli', 'key_create', '\xff4a512e61c98e0abc907b046797c943d26b9f8764017866b75d24cdb22b28ba', '\x01bae63b23300232bed5d0640f1caa94d9a66a43f685d9dfd68463f9073a8c7a9a4b153d38fac7e10540e5cd03', NULL, 201, 1, false, '\x00a844ab5b0f56a9', 1, '\x439002af2d348484d9f3b58dcf5e51592ede307f3f45e34cf3768d2c1157838e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 6, '2026-12-25T22:30:49.006522Z', 'cli', 'key_create', '\x03238f189395b7f64823e23e0de649a6b9bc831d36b617f70b618309fcb1bcce', '\x01586a3fda64ffae16fa8bf80fcddcb266beb2f837fd3ce71859df4702a9f4b89fe890ad2a75b6633f74300ed0', NULL, 201, 1, false, '\x2e1714a883210d6d', 0, '\xc8f4def886e948056cc4f104b63ef8e81206d92e2f2b15aed810fff64d86b61c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 8, '2026-12-25T22:30:50.167925Z', 'cli', 'key_create', '\x3bdb59de63738575fb5ac3ab232b4b66cc7bc7dd5bc13626236771dff63e6dd8', '\x01b7df7a5e95338345b099099126dd3bc6b19147210c3af9a8b8a4c28e9f86bf93dafe89fb4f1c74d3f185902f', NULL, 201, 1, false, '\x2e1714a883210d6d', 1, '\x742a4385d9092dddaad043804beb347c1bc6407d6db4dd3752fa9f844651d01f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 10, '2026-12-25T22:30:55.84412Z', 'cli', 'membership_grant', '\xef0a5c3f2f527631262497924ffe36a9a603473cd86e234f28b1a31a9e997c92', '\x01567c0bbcd06721ab3fd7c262f6496b813ad6f1e0b29c25ee5b25367643dee28d9a008f7e4e05d99f98d255b2797d31701ce8f5538fe2c5ccfe2608f91ed5b98500926d61bb888da5edc4b95a2f0e740bfab3ca165e886a63916e97e1db9b89eaf7870833', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 2, '\x10dbe9dd25ca09507fa267e0e87e5764394f0490d0674f4d51d2193502ba57ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 12, '2026-12-25T22:30:56.971191Z', 'cli', 'membership_grant', '\x8fc50bfd2c661c4f7f032bd82449b4525bed54099430965abf8dee2d7b17fad1', '\x012885f4ae679629c5ef889eab4df7d35181d8ae1f0afc6097b009bb6e01d64036661ca3182fde0aca1fc0590c7b7eb838fc7e3fb5466593acb9038ae2cd7b26583a5c8ea48500473029eb3b17aeb48eb8b11d374ddd3ca081f8e694602ee303b71145248c86', NULL, 200, 1, false, '\x2e1714a883210d6d', 2, '\xb969ea66a3b073f084348e787db12e4d2218376eb480eb2664e5abeb5573ac3c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 14, '2026-12-25T22:30:58.557783Z', 'eb84bba487f399f7', 'create', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x017d2ba03732498b2702e58de78f5b7d33d8d0cbaa3633c2a04f686f031bb6231a892a5d386a5203c16fc1b802fc17eb48b9eef42b7afba33c65360795b7484669', '2f92d56b1c50e384fd3c4f4445ff04f3', 201, 1, false, '\x00a844ab5b0f56a9', 3, '\xb0d7e007596759dee9296ad3b6ac411a64eb72087a2c3a60011cf798ada3a833', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 16, '2026-12-25T22:30:58.595504Z', 'eb84bba487f399f7', 'create', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01e3255808f72b6bbf13a651588af5e93ceeb2f6143db5259b50f2c694c7c4c00dec4ca7b445f206f89294659c663347f5ca54cc6ea8d336ac9e3a094bd37f3c88', 'afd923864006f0e8d1b75c1d4fc6d14b', 201, 1, false, '\x00a844ab5b0f56a9', 4, '\x0aa0526bc17e0ff288c02dda8fd3fa3ded7e19d1957afdc5ef8b3b95036ec511', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 18, '2026-12-25T22:30:58.618866Z', 'eb84bba487f399f7', 'create', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x01858a57906570708a0605fe5cd8e6dec5953ba6d8895983448f9c44f30130b8faa8ed7efd7ecdebb0e4f61271d435300df55929477ce12ee42eac12b27f702890', '0f93f68a09c6bfcaee4eca68a08b0c80', 201, 1, false, '\x00a844ab5b0f56a9', 5, '\x0439d1030e9534a38eca79b8454dfeb2d12608273bdb6518f1a4e28ebe459720', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 20, '2026-12-25T22:30:58.640934Z', 'eb84bba487f399f7', 'create', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x01ab78667cb2abacd5011ad0c72a03a2485ee62f523841ef44dfa44377bd7ff56f86cf77e54f0d4cbe3f73b2e0da028e17ddb39fb11604992ddc1f626641fa5e1e', '988e62b6b3f98634308df72bf4014c2d', 201, 1, false, '\x00a844ab5b0f56a9', 6, '\xc421efa0d2a15a3a69e2cd55d090c3b7070b89de24172e176de1d1fce2d2bc09', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 22, '2026-12-25T22:30:58.692182Z', 'eb84bba487f399f7', 'create', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x017e9ff1e34fa9923e6102fea15c0e6a8440673da1c3655136a61c3c97d6bceac7b76ec3a4e188e330fe8b9593f67aa3b6b1c85434bfe35c39d1c9a1bdf124087b', 'd3ebc3a08714d81d3c929db42a6ce2ae', 201, 1, false, '\x00a844ab5b0f56a9', 7, '\x527dd54dd4f4101791fa5b4c37302ab3b5af63747ca07cb67a6c5011c71fa7cf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 24, '2026-12-25T22:30:58.730498Z', 'eb84bba487f399f7', 'create', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x0185e37a45d3b383d3a4222ac250b276e6faf789d8300fdde820b99e31d599969d91866e651d750c002b4d22eff2951ee69e665f368e8d5a12198191be29a44020', '034382ddd8cafffd7cd6ae40cbe84a70', 201, 1, false, '\x00a844ab5b0f56a9', 8, '\xddd23f5d024c16458e813a7e0e72454f24843ce43bf04e3d986d6c3cea3741b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 26, '2026-12-25T22:30:58.778565Z', 'eb84bba487f399f7', 'create', '\x0663b0352b51c2d5917cca464958ca3bff4f57e556e3a413fc972d258e2625d2', '\x01d0a96753f66a9df6cf4d78509565e22db90839aeba24a0121329f80e9493f2d3525fc32f8b1e9ba843b3d146ae110082b6fbf5e32721874b77ce69bea4bab08a', '6154c6196d083893c6ac02e20328fbd1', 201, 1, false, '\x00a844ab5b0f56a9', 9, '\x07ae4fe6bd9e6e857a780b16912044164cce5ba5198c425c3746ce8890634f0e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 28, '2026-12-25T22:30:58.82329Z', 'eb84bba487f399f7', 'create', '\x5b0fefc09a1b74a35e08bfb42eafec9bf1561aa193dcbb74f6d243a27d136a47', '\x01d34ce04137386aa0f2083b52d376c9152c56a54e9a4a854ae73dbcb3d73e02e0023450c9a8040e5ab36a3eaf2650e0ffce31798b823adb6a669f1d7afb5145f1', '1be4d37b0e2f5ddd2b3df306d6e6fad4', 201, 1, false, '\x00a844ab5b0f56a9', 10, '\x5e6126303d3fd699e890dc719273a82126b3ecf696b542935d5f3dcee4f0de05', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 30, '2026-12-25T22:30:58.857586Z', 'eb84bba487f399f7', 'create', '\x0fc0b351e3284519c0b9d2a5f89aa78f09aa528b23c8e8763650590e964c4287', '\x013bdae76de819c47f1f0a8fa95004c5ae5a7fcbb17e6f7cdbbc5e5a85232de6148f67f1990af3c4fff1b2b2c494dcd1f606e275dd0239728198fc0b0b7124fdce', 'a304c8573a011f8417b495b4ecb0de7b', 201, 1, false, '\x00a844ab5b0f56a9', 11, '\x323f077c31ef9d32b2297fdfa867b7b5d3e1fc7d99a3df70be2e5f083344bba4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 32, '2026-12-25T22:30:58.901293Z', 'eb84bba487f399f7', 'create', '\xe5d8e9e5af77b5bcb5f41089c93a278eb9ccc3f3ad01852fa1d0ea4c982eb2f4', '\x01e2dba0c13b35847be902943a404793fb95aa2963eae3abdf2b7eed2ac2564824302169af8c795d41e005da99f429d9f1510517d1299e32277619c9de65356cc5', '242c1fa3f420013f211210dfda3f2605', 201, 1, false, '\x00a844ab5b0f56a9', 12, '\x1bbbf06f5564085b49443447daade9c8b86a05de6638dcf0672b754d1feea216', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 34, '2026-12-25T22:30:58.925939Z', 'eb84bba487f399f7', 'replace', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x019302349cc9ab75f84f6da83a8604b5372c2066e9cec274367ee05f6f5ee78e9d0e75ab6fdb89e728f0e76470b60ace59268f190e1eaed2838adde22ac185bdad', '3ea1f04aca492ec5dc640b69a9cad7f9', 200, 1, false, '\x00a844ab5b0f56a9', 13, '\x6662c1ae177b98a2fd37421121854bc38afe0163ebb5532c44337215f76ee364', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 36, '2026-12-25T22:30:58.966946Z', 'eb84bba487f399f7', 'replace', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01c17c29b27f18da6c0318880984398d6c14886defc45022bcf7c7e0b1e3a1807f3afe8ac5671c859ac696b391ff458d6195bc89407129415a08f2ff795261c051', 'e8ed006bdb594aa353dbc0d596267bda', 200, 1, false, '\x00a844ab5b0f56a9', 14, '\x52362112c57c1bbcb1f9e4fcfa93cd8a7fea3550538353a5fb5a94fea56062b4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 38, '2026-12-25T22:30:58.975977Z', 'eb84bba487f399f7', 'delete', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x015d139cd6a8583ff743e92b50e2f9ba19e337e5fabead7c3668b21150ea2d218474e3511d1034bc9ff492505e110bee9c43a9e01517461e92e7ba8007e3bfccf1', NULL, 204, 1, false, '\x00a844ab5b0f56a9', 15, '\xc2f758baec5d17bcd66a6c436185e6f839260a5cd4063506ad7275d3b4e09186', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 40, '2026-12-25T22:30:58.986205Z', 'eb84bba487f399f7', 'delete', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x01dba1eea9485c86dd4a1a8000df0da126f89416bcd414a462b140e2714c16e9dc552ed9b31ee349e6e78faccc164a1735d52ec0b0c00fb465762e3c41c795745f', NULL, 204, 1, false, '\x00a844ab5b0f56a9', 16, '\x9c28012dc5af473485693b68b39c313ea8355cc8d43db8ffcfc837d29b1800e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 42, '2026-12-25T22:30:58.995653Z', 'eb84bba487f399f7', 'hold', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x01934e893f871b9f06ca102594a610e0840ac046eab657f6cfd85f0f9a733aa23d425bec245f69a1657d8a9e00a42a58f1dfa49aeeb3530077522206449b0fdc6a', NULL, 204, 1, false, '\x00a844ab5b0f56a9', 17, '\xd0c016fdadd7df43acb51fbb33258e4d39ce9f94c028a83d00917e7e6c6ee2e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 44, '2026-12-25T22:30:59.002564Z', 'eb84bba487f399f7', 'delete', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x0133f3c7688c2d760692c0c3604048f1032c5e5cef37625da285dab034e105ff26ba7f4452f2c94f5fead67a2eca9fce0c731743a3c8a2fc6b5dfcc6f59a500e91', NULL, 204, 1, false, '\x00a844ab5b0f56a9', 18, '\x70c83a9b2cdf3e5fa858b3473c0342fe793ec12ad4784c76ed4857031281b0bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 46, '2026-12-25T22:30:59.010498Z', 'eb84bba487f399f7', 'hold', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x0152d9c41536429825d5e5827be0a46578e0b38eb651755cb17a288de3525ad596fd5cb3cda15e58c6cd3cb9581adc1495f38f52e7e1d1b00b9edac69fefd6302b', NULL, 204, 1, false, '\x00a844ab5b0f56a9', 19, '\x947192bacd928f7648c30604d2454ccd6b3c932b34614ad4174ba58f9f25fed8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 48, '2026-12-25T22:30:59.037507Z', 'f0d5e1f0bdbc324c', 'create', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x011cdc773ad86211bf1ad9ff68e608d6747a17f2b233478c0d85c884084cd62ca12413ef60b963358465f7cf1d4213483e59efbd4b2ec51211028621112afebef3', '09a7e49bd64c07a4297d45d0e0f033ff', 201, 1, false, '\x2e1714a883210d6d', 3, '\xfe8d41c37ff5a4dd735ea7fa9c55e3f44567584b5a0e561980847aece5befbc7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 50, '2026-12-25T22:30:59.059016Z', 'f0d5e1f0bdbc324c', 'create', '\x1ded1aca883cb2053334b3b365483566acdf839c6ed9c4fe24e3dc9807139022', '\x0180032f54c6c06a5f4b97f734eed98fcc1fc850162388eb5709b6d6c720de1b2edbfac19e6ecc4b854fffba463f8ec5704ae8249f86288abbb8c3f117217f4c12', '1535b73a3b19b6ef2ae6ea6a413e7848', 201, 1, false, '\x2e1714a883210d6d', 4, '\x41cd4c3f6399db2d431b8cb802dcef73494268283c2201b04b3f692bf1e20f04', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 52, '2026-12-25T22:30:59.085494Z', 'f0d5e1f0bdbc324c', 'create', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01715caf77651618ed7c55cd06812a3e4b761dbd89d3424346187d2f8cc53c3c6bf09409959d1cdc66af615f6c853dd7a8dc3b57b2ae0bcad518487afecbfd37c0', '2d0d38831abcec8878de08d987fda795', 201, 1, false, '\x2e1714a883210d6d', 5, '\xbd77e7c237dd1be66bc323fcc6fe5cfc3d072626a8e860c5d552959087a553ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 54, '2026-12-25T22:30:59.106745Z', 'f0d5e1f0bdbc324c', 'create', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x01645e7762cd175704451f23cff23c7b46a83f008d16c35500af623fbc47be4e4adc3fb6055e396a040f72b0038d85b92c6d6a9b2d7c278f8f98f7010980e4f9fb', 'da00dd71616e09667dc78598b2b30bee', 201, 1, false, '\x2e1714a883210d6d', 6, '\x9493c7223e7778f4d355090d9cf08540bfb3d6e3c6ef6f649e08a900b6d5e4e3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 56, '2026-12-25T22:30:59.12785Z', 'f0d5e1f0bdbc324c', 'create', '\x7f016f6fa435e9cfbc3992187380565779b93dd55653f1c3c722cd25256b0af0', '\x01d361c9e06bbeec8366bfea9c5ad1b9e74b638f277faa5639c15e9fb3d8d4905445e905280d06457a13cfd69e9996d273d80a4783b133b5bb195939a4907a3eb9', '868fac12a9d3ed6f48cc52f0ed31cb26', 201, 1, false, '\x2e1714a883210d6d', 7, '\xe47b79d680f2f5ca2e1893e6ee520e50126c53c298d5a7ecdd6e6e9428fc7370', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 58, '2026-12-25T22:30:59.149153Z', 'f0d5e1f0bdbc324c', 'create', '\x6c07b4210e1e0c4360aa23f2aac3e62050f700232d21aed8d7b09caf3d480bc9', '\x01f5e305aeecbf9a093884a98fd58d4e0c1f717a97581e85d23497bec811e93edb8b2d62b29332dea8db147df4e7a03daeeb0b186b6d14cbfb58092869e51dd7fc', '2c3aa01307a0965d5704f100ae9034a5', 201, 1, false, '\x2e1714a883210d6d', 8, '\x250b0b3e9cb4eadb793b1e32bd1f0ec4da826738c26d410b2654fa58acf5f736', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 60, '2026-12-25T22:30:59.180708Z', 'f0d5e1f0bdbc324c', 'create', '\x618f0cb3659d710164d7c8ade732425206704b126fb14f8d1d445dad03731256', '\x010fdec1ef49fb2dd45111e47437ec73d5495249939d2bd9c7a3d6150623c7811c8c81e2ebbbe48c17c87a40b0e23d792de775c9f9c59b71c63e3e3d41e893d800', '149a51d06454e940801e12c6095196cb', 201, 1, false, '\x2e1714a883210d6d', 9, '\xebdc8fb0f147dbfd8a311eac3fc04d147759fdaf514b89b99285c33e928fb09b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 62, '2026-12-25T22:30:59.201467Z', 'f0d5e1f0bdbc324c', 'create', '\x65e871dcb82fafc394c065ed9dead11f41195948e32534f1bf2fa1f9425094f2', '\x01c148a35ce54f9a0aaadaaebe70bcf03914c16f632759d15aa852c5b46056fb8c4e30285afc32ca871f041885f5664651b5f2e2716256586b5e113e3a6e233165', '0683944e9ce6831cc512253d74c1e95f', 201, 1, false, '\x2e1714a883210d6d', 10, '\x407ee43f602d811342b51c2de35eeca465f1fe82cfee42179c8395249adc7033', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 64, '2026-12-25T22:30:59.222285Z', 'f0d5e1f0bdbc324c', 'create', '\xa12e234787f52f30a0e0b1ea2fe94bc1d877ecac5a2fd72d6a916f79933ab4d9', '\x01e9d3570ad768ad45d11e9cc9e86c437204f6e7ea36c905405b0e591fb1b3118dc3ba8e972af3e747b8e5fdc467b3406a8f92a42c603b64d2f7e198952b36aef5', '9ced3b486e2e9184881365cb7f9a8a95', 201, 1, false, '\x2e1714a883210d6d', 11, '\xabb567532c1aa5747b280f47042ef966f2cd1825f0a72bcc534fbec24091efc7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 66, '2026-12-25T22:30:59.244162Z', 'f0d5e1f0bdbc324c', 'create', '\x21cc9de3bb85df0a82a67ac96b0395c746681f92c79d880a4e8c351e12da175a', '\x0179a40fea4b1cd75cf14a4a854c2f3ece76083bab424a21af0331bdce058495c829474b356fa5360ca123dca6a9a733b13ef13eff067e2a27711de8b04764845f', 'c44cfd1a7a6dfee7ce7a753578d903d2', 201, 1, false, '\x2e1714a883210d6d', 12, '\xe34fdf4c748bfa2861953ce0c9ce722df0dd2153139410808c87a50caa1c6c9e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 68, '2026-12-25T22:30:59.269709Z', 'f0d5e1f0bdbc324c', 'replace', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x017a08c9be0e63115d601631f83b28e476657e7292d3d7ea76a68e6dde483649fe5e2db9249ac2357247b20a22126d3814b1b5a9fc827161f1112bef85af1fee9d', '0e7c63e5bc252206b7c1f7b8761fd6f9', 200, 1, false, '\x2e1714a883210d6d', 13, '\x7ea80ee339d6d694fe3e84fc838b3e7591b5e69b71ca42e217dbdbd16515bbd1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 70, '2026-12-25T22:30:59.277603Z', 'f0d5e1f0bdbc324c', 'delete', '\x1ded1aca883cb2053334b3b365483566acdf839c6ed9c4fe24e3dc9807139022', '\x01077a93f5fb7893853a39a812f157981b3b17a4da4ae00f5c9b4d70091268fc4e464f5f7e85e6906471bb876464db4c2c31cd4147eb9cde4b349742699d240b2e', NULL, 204, 1, false, '\x2e1714a883210d6d', 14, '\x60ba6d343caa8efad2f7e46859086076fedf5fa24eebb1ae9f024c7d7b3bfd5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 72, '2026-12-25T22:30:59.279479Z', 'f0d5e1f0bdbc324c', 'purge', '\x1ded1aca883cb2053334b3b365483566acdf839c6ed9c4fe24e3dc9807139022', '\x01245d7c6e0df7d678b21e81693e1fb494c0da8e6d793d877b228f711e5ed3815b3e5bc62d201d7dc30c1d09d7d640a19300bb03765f053355187c42e9231df9b8', '1535b73a3b19b6ef2ae6ea6a413e7848', 200, 1, false, '\x2e1714a883210d6d', 15, '\x9692848ff1c3b225eb5ca897dfb189b0cbe53687959c43368668d67fbaa7f20a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 74, '2026-12-25T22:30:59.362599Z', 'f0d5e1f0bdbc324c', 'hold', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01ac7338acbef703511bd2d603e7c74f3f9ecb7266a1a99c91b08791297ccfb75e5527e4f620e5f1c3f7182d818d0ffef15770e8c219873b00d8db39bac8d0e72c', NULL, 204, 1, false, '\x2e1714a883210d6d', 16, '\x5592e1ba4da61abe5630c4a3631cf26fb4d1f93b1819e2608e9f1f70d10e4170', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 76, '2026-12-25T22:30:59.369588Z', 'f0d5e1f0bdbc324c', 'delete', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01b8b6c43fc66bc93674ba72d08419b4f82f4e71c88e3b5ce6037970cb09932a108bfd67197660235bda1341f7c8619615ff9a5ecae5cf3f475a24e26191c9b383', NULL, 204, 1, false, '\x2e1714a883210d6d', 17, '\x3ebbf5be865cb9fbad1c0a3364479d75356bfeded772576102c46043646788ac', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 78, '2026-12-25T22:30:59.377878Z', 'f0d5e1f0bdbc324c', 'hold', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x011266890b39a05caca679a1b7274c883a631f56f0b375667104c063b667f5a5c5e2614981cee40cf88846b0d431808a5bc47971663ce8671ef56961844374b1eb', NULL, 204, 1, false, '\x2e1714a883210d6d', 18, '\xbd96b82c26a45e735d3f1dba6453db1304c326dfb5529c5bbb935662cf21511d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 80, '2026-12-25T22:30:59.398958Z', 'f0d5e1f0bdbc324c', 'replace', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x01681d0e4f3ac74e986b3518070a258d9351fd549ab8fb5a22221f76506ac91145593e51bb7b6d4557d2e8924f86bc25d9ea90f22957dbb24b0914ab919953dca6', '5e71eb83a76be3ca41c8c41c43e9bbc2', 200, 1, false, '\x2e1714a883210d6d', 19, '\x8096e82afa8acaf8a8559c0b8cca7bee501e12f898c6802dbf15316c94612a9a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 82, '2026-12-25T22:31:00.697421Z', 'sweep', 'purge', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x01e43d70b5e322fbda7c369530fc5ebfae448b7478e3743b83c5e6b2f06c11e84630e86265e49e669ab2b292c42c4bc36a00683fe51653eb0f10f883496b3cff37', '09a7e49bd64c07a4297d45d0e0f033ff', 200, 1, false, '\x2e1714a883210d6d', 20, '\xcb505c4c46d9013359195e1aad9d097b8734b1c173eb09cc39cbf32af218f163', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 84, '2026-12-25T22:31:01.0776Z', 'eb84bba487f399f7', 'legal_versions', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x01da85c4f4926775518f7d8c7678aa8642d8c6bb248e2706481013a821fc1bc4f3035ba252c5ea5d158aceda4169d246456f82fc474fcc0ddaf39cc10b14f3fd29', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 20, '\x7051532d55b67a1a21f6335b37bef770b2cd13b2526a5c88a95e5634efdb45a5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 86, '2026-12-25T22:31:01.084079Z', 'eb84bba487f399f7', 'legal_read', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x0190a65965ec7af96eb6c4e54805e7c5ae8f7d0bb0a72e8d60c89b064529a30669606bbcb2861635cb075feaf1e9f031f55d401c9d659bad4e6cce7abe9c425055', '2f92d56b1c50e384fd3c4f4445ff04f3', 200, 1, false, '\x00a844ab5b0f56a9', 21, '\x2a096806ccb86c7c5828c80693041ca5b5ecda2e4eb1d04de2b0ce1e9eb37fe1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 88, '2026-12-25T22:31:01.092461Z', 'eb84bba487f399f7', 'legal_read', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x01f430a513847e20eaef0bf4c6ff5f85dc801616a230bdbae4b78195f446cdd90b9b19f23cc0e9f836c2de43adfb875eefacbc7ee601b2f6daf2a9996574af47b5', '3ea1f04aca492ec5dc640b69a9cad7f9', 200, 1, false, '\x00a844ab5b0f56a9', 22, '\x53098fd0bc8fc495b20d9737fbb29ff88176f452acd797d779c881e53197cd9e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 90, '2026-12-25T22:31:01.100422Z', 'eb84bba487f399f7', 'legal_versions', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01733a06ab2e28730b1799675a04d2f93ba213175d3010dbcb3451c4c1369fdff4c4c904197e1a2b3a5925ca6590a48195ab06d0550bc31bf03e2c6e7e6a311fab', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 23, '\xab4666fa0fdea8b57e4d3acce72613d974df704445ce2a90b4a74de850067110', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 92, '2026-12-25T22:31:01.106362Z', 'eb84bba487f399f7', 'legal_read', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01a8cb829ccab6e791b38bda2216d74241d8ba6067a7e2d409682ddc6a09fb10388da40055f65b1017cb0e1472701e17350be54b1c8714b6047bdc485f5b59100a', 'afd923864006f0e8d1b75c1d4fc6d14b', 200, 1, false, '\x00a844ab5b0f56a9', 24, '\x108fcdd269c90d7ada5ebdc22e2e3c9b7e7a523bcb23633f2c548a28fd23df5d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 94, '2026-12-25T22:31:01.114434Z', 'eb84bba487f399f7', 'legal_read', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01ed7c19aa0cfdc19a8a299d50a1046cc9871aa03194fc43fa129fa26e2b1a567ff7335d0d33176670830c4393f5078ff64a572085a5b06943a1c6ba970a55a578', 'e8ed006bdb594aa353dbc0d596267bda', 200, 1, false, '\x00a844ab5b0f56a9', 25, '\xc3729c0605d717d66762b45cb22052a60b9dfa42ede0d3fc830214636a693c86', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 96, '2026-12-25T22:31:01.121842Z', 'eb84bba487f399f7', 'legal_versions', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x014ba1d764035eb90be84288910d1a62355eb5390dd2f6bf3ab67e8f048bfacef3b80b66fc94a4ed0342e2a52a8a0ca9079642f41c240c8f2ea86b6de0b824b261', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 26, '\x7bc54225dc4f17fa7a4e090e012c5ecbdc8a5df25dcd493fa817962699b2d576', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 98, '2026-12-25T22:31:01.127666Z', 'eb84bba487f399f7', 'legal_read', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x01f3b882c4407d0d883247155d80d35f08be41fc7403d840f9cd4fe6f0122ab26d4efe7334fbf6297990881691745ac28eb72f5daa5a50b52d591a40695b108edf', '0f93f68a09c6bfcaee4eca68a08b0c80', 200, 1, false, '\x00a844ab5b0f56a9', 27, '\x94d6cbc1014b40acd61acb840b9d82d0a056c62d2e65a3334dd85b60efa095e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 100, '2026-12-25T22:31:01.135185Z', 'eb84bba487f399f7', 'legal_versions', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x01c29b1caab95b21a12803dd1e2d8b62d43cd4c37ee593e505d7388dcf24dbb5e944af4904f4b24017f9ff4b8ea8e6871ed2fa4796496a338a7386d815784f7133', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 28, '\xb72e086e0fd6cbd6820747cfd700aad6b373ff7d04c95745ab637c56d75bb38c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 102, '2026-12-25T22:31:01.140872Z', 'eb84bba487f399f7', 'legal_read', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x019d70a78781bdf7ed06097b567a0dc8a5983c55d92afb0a20ec20be117388f27394b0ba0c52d042aa54bd02767c8edf22906c5afc71588b3305b983792ad1c3b8', '988e62b6b3f98634308df72bf4014c2d', 200, 1, false, '\x00a844ab5b0f56a9', 29, '\x7e58245765384db1a62af56ace977bd98fbd8278f88840cbc83ca119c3ff87d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 104, '2026-12-25T22:31:01.148271Z', 'eb84bba487f399f7', 'legal_versions', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x011d298f13f5b1230e9ad4a7b034cc400f4ae9e13ceda7f765fcfad45e04364baec5af39a9a10efe10d7f5a33789dc6354261c4141ed45194f645692932376e047', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 30, '\xb6ae44775b007559918d457773cb6d7cd47ea15192db62f861087384a0ec3922', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 106, '2026-12-25T22:31:01.153937Z', 'eb84bba487f399f7', 'legal_read', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x01da2189354fb0c97f12b4882ebaa1b342c85f47099afeaba991249b0bd8cef387a71e9ceeed206c4b4ef77fedbafcaa1a702248c7d122dcfcde00492410c65745', 'd3ebc3a08714d81d3c929db42a6ce2ae', 200, 1, false, '\x00a844ab5b0f56a9', 31, '\x9d4aef2964ddf7351f463d98179eeadf225c656fc1f495c0950f190da928398f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 108, '2026-12-25T22:31:01.161002Z', 'eb84bba487f399f7', 'legal_versions', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x01e16ab86e6d36e51714060c003e2f5768f6c88a0e4c3840dd7272bf31098b22b178dea46feed040a9ccbeab8f84b0b79e224c77309936d8d3d840d2dad6ac6cae', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 32, '\xb4aced7852470ebf83fc5e57b959fd557e609946e77811f5039e874ec6a9c3ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 110, '2026-12-25T22:31:01.166619Z', 'eb84bba487f399f7', 'legal_read', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x01f5ae396c83d122fe119d73a1f8e3039934046192aa34595b2ecf45088f736410ea54f677d5721446b221b977ac20c8ab464e03e52fb24c9a874382707c1531e1', '034382ddd8cafffd7cd6ae40cbe84a70', 200, 1, false, '\x00a844ab5b0f56a9', 33, '\x564bad144630268b0f96ccba6844773b69e331b5d3c7f5e78803fc95a751c233', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 112, '2026-12-25T22:31:01.173811Z', 'eb84bba487f399f7', 'legal_versions', '\x0663b0352b51c2d5917cca464958ca3bff4f57e556e3a413fc972d258e2625d2', '\x014d75b15a3e48d6a6e53533677268a08a8ea004124ae74cea885397aa4bee5001594a0d0d04bb68b36e314c106a5ce86a62c2f9bf00ab3ea41c701fdf23070163', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 34, '\x4605d796a180812214ffafe6e4b7a394f44286f667cd61ed5a7c5f4077d37cd2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 114, '2026-12-25T22:31:01.179624Z', 'eb84bba487f399f7', 'legal_read', '\x0663b0352b51c2d5917cca464958ca3bff4f57e556e3a413fc972d258e2625d2', '\x0165cf8105a424e98d293ad6b989162f86d3905c7e7814b0ee6feb1ebaee5ed2622f0e462728051387127019985c990c6ad8f031c98e80c74721f37b36336503b8', '6154c6196d083893c6ac02e20328fbd1', 200, 1, false, '\x00a844ab5b0f56a9', 35, '\x5c661a2ac2911d479d7366c078d518b3a37bdd14719658ffe48f63fe1dbd711f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 116, '2026-12-25T22:31:01.186667Z', 'eb84bba487f399f7', 'legal_versions', '\x5b0fefc09a1b74a35e08bfb42eafec9bf1561aa193dcbb74f6d243a27d136a47', '\x0198e519590cfd9f4963db5db723ec81d560035f2c73d79f620f86fab6768455e4c77b7ca4e7611ad3a1ca3660cbd776afc85b0ae9f6015671ad1e9d9622a58a31', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 36, '\xdb6c36c0b5bb1c943097191c80e61a5338ee7542477cc78fd7c79a35420cd8de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 118, '2026-12-25T22:31:01.192369Z', 'eb84bba487f399f7', 'legal_read', '\x5b0fefc09a1b74a35e08bfb42eafec9bf1561aa193dcbb74f6d243a27d136a47', '\x01f529ed1f901ac394551ee3a3a9d4b4523ae49eef6503146a8ae47e61f4b56844c2dc5edb87a4d4ec03275f1018a1728ff16125f3c7e380a597b78a108b7daa62', '1be4d37b0e2f5ddd2b3df306d6e6fad4', 200, 1, false, '\x00a844ab5b0f56a9', 37, '\x6f24bc920354b09f498d19fdb0edfbbd938149e2b27dedb34575451c54bf1d7b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 120, '2026-12-25T22:31:01.199621Z', 'eb84bba487f399f7', 'legal_versions', '\x0fc0b351e3284519c0b9d2a5f89aa78f09aa528b23c8e8763650590e964c4287', '\x012b8b914e13180ef4b0e830bdaa8d15c80e0497b1c4b1bf4368c7d25f4ce10e453594a1cfa54b032b515013244d4c192584f60a43d106eec09c7a3726274e19a5', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 38, '\x949297f10024a6e2a430ce7c16844ebae8afdc95a5b2d5e8fa79f9b0f9ebc511', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 122, '2026-12-25T22:31:01.205258Z', 'eb84bba487f399f7', 'legal_read', '\x0fc0b351e3284519c0b9d2a5f89aa78f09aa528b23c8e8763650590e964c4287', '\x01643cbfe97bac71dfc0f93952a2284cbdf5fa1c42caf989ae06b82edda56f65820c481b9d40a48757f9f1e555030a384f4e0195b6d53fcecb1d039c0bdd36bb40', 'a304c8573a011f8417b495b4ecb0de7b', 200, 1, false, '\x00a844ab5b0f56a9', 39, '\x07559f35b079ad6f2c296c80815a5466c30f84d535fb58d4e75638fc195eb225', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 124, '2026-12-25T22:31:01.212613Z', 'eb84bba487f399f7', 'legal_versions', '\xe5d8e9e5af77b5bcb5f41089c93a278eb9ccc3f3ad01852fa1d0ea4c982eb2f4', '\x01e43918a8aff97777ae73f82057ccdfc5f66e9d8b93868e96dc3cd4948eccc91382f923c8da3b311daf904300cc6cb81cc6693d9093f83d91a2f1666cff51122c', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 40, '\xa154630b685e6f1f8969cd1f7c13f2239932c8375be5814e9084db40d385ee51', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 126, '2026-12-25T22:31:01.218333Z', 'eb84bba487f399f7', 'legal_read', '\xe5d8e9e5af77b5bcb5f41089c93a278eb9ccc3f3ad01852fa1d0ea4c982eb2f4', '\x010e5dfe06c9445c0237d618d7ef702f4434c76b42b5ed9f88f562297c6473dd93df42093c737f1dd30e4ecf9eaf0a03641e7a90fb82377e5ef56a0bdb3ff38aef', '242c1fa3f420013f211210dfda3f2605', 200, 1, false, '\x00a844ab5b0f56a9', 41, '\x0a8d54e319f868fbbcff43cc852430f6a6eb24495d7c30b212117b9744d21c20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 128, '2026-12-25T22:31:01.225768Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x01750cb1c74acd36489de3505d2d865f7891acb9df0a2e52bf7ef18751da5a3ae43c87abb0c21317604298081c48802facaa81b52b5a715e1e43b709fa2d1e1a8d', NULL, 200, 1, false, '\x2e1714a883210d6d', 21, '\x340192af210345569f34eb45fb943245771ec7e5880ce20d610aa316b59ac9a2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 130, '2026-12-25T22:31:01.231927Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x01ddbf1b7aeaa8c214a1bb28395a5ef7fa7cde18fc63924f378a4262a38edd3fef1c02bcc30822f381ddf81cb19663b1103cfba3e89ab1def835634d6818503490', '0e7c63e5bc252206b7c1f7b8761fd6f9', 200, 1, false, '\x2e1714a883210d6d', 22, '\x443683d5f12b8b11a3fed3357cc9ae4232e7ea75f0478c118f250ff9743de7df', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 132, '2026-12-25T22:31:01.239359Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x1ded1aca883cb2053334b3b365483566acdf839c6ed9c4fe24e3dc9807139022', '\x01b9d40bfa48522c1495a9f8a7c6b448bbc943b501a35981ed98cf253498426776bbc9981566131d372f0d712e67fb4aaba8d5c72cd5406fb8d8189905e53cc5f4', NULL, 410, 1, false, '\x2e1714a883210d6d', 23, '\xacf3b304e158cc6f3eef4356de8e74ca904cb29fd33ed1f84ee216fb218e2435', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 134, '2026-12-25T22:31:01.244948Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01bd859321d68fb4830f2be6d1d539ea1fa35db3bbed6bfb452edd82853172c8135a5566a806605717ffc293ea4bbb53d92bd9ae6429374f9000c5466f6cacfc1c', NULL, 200, 1, false, '\x2e1714a883210d6d', 24, '\xed33a2811bee8a8b6c97b53b8e0d178478e0610525118105fa1a377818d05a12', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 136, '2026-12-25T22:31:01.250827Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01747b0e797ae0cc9fdc5962ed53ede96f8a560a5d5433c33d5f2952dd1b0f98c901032ad41740dfe034cdf896e24d25f0608a5705d6596bc5f119b522f5b32467', '2d0d38831abcec8878de08d987fda795', 200, 1, false, '\x2e1714a883210d6d', 25, '\x042ba198f5975532a5003b260fc4fa86786ef15f4870332d4baa0cb366eb94ad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 138, '2026-12-25T22:31:01.258239Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x015f33977955a7916093c261ca191942e9b710f3eba93be6e7b8cef286264f17eff164e6c1f31c0318f802ddd4551353ef2c407c51988c2e295398a7e1e259771e', NULL, 200, 1, false, '\x2e1714a883210d6d', 26, '\x9a9092f6d5409fac41f1b238846aac7453f25aa660fac7e3f3a664dab1909918', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 140, '2026-12-25T22:31:01.264124Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x017933f1b32d8ee500ad8b5f03bd7d48338034c9b797fe24bf15ac8c81436411eafdb26e63b2f7d0b0515f2afb5327e9f84d5fb09e9a264566380d7de72b80d39d', 'da00dd71616e09667dc78598b2b30bee', 200, 1, false, '\x2e1714a883210d6d', 27, '\xf0ab8a84403e011000a9aaa70fe21fb1bf7f330ea438e98431b844acfedc7b4c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 142, '2026-12-25T22:31:01.271192Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x01b88624cac2628c74c6f06f8ec5151223039c7c6caf60d4f7fe80fbc5ffaaba8afe535d2304a6f725ad73fcc19b4a2ce1dbb335a544946cf4da3d01d4a4a1ca91', '5e71eb83a76be3ca41c8c41c43e9bbc2', 200, 1, false, '\x2e1714a883210d6d', 28, '\xdae58ceb8b91831878da495cec39aa3ebee66ff1ee12c0da63ab013ad4c3575f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 144, '2026-12-25T22:31:01.278324Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x7f016f6fa435e9cfbc3992187380565779b93dd55653f1c3c722cd25256b0af0', '\x01837ad34c032665bf13ddb32624e66dfbc045d0d986f760b114d226ac9a6bf0828c3a5b31d4bcb8bd2b1a269a4f86c6738bee965a1e057b5ee20804cd3b779ceb', NULL, 200, 1, false, '\x2e1714a883210d6d', 29, '\x79633cf0168fa25ac60af128c48f05371b06e7c4af8deb419e4bd2f5387a01b2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 146, '2026-12-25T22:31:01.284185Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x7f016f6fa435e9cfbc3992187380565779b93dd55653f1c3c722cd25256b0af0', '\x01a4ccd9342997e8bb8f8f1dad844fdf59b147981c2a1a9121c7aa3ac282b7e8b49af2638436352c8e932ecbd3ca354eabd59c71cc97d98498ae45748b342f480c', '868fac12a9d3ed6f48cc52f0ed31cb26', 200, 1, false, '\x2e1714a883210d6d', 30, '\x99ca2f6f97b0e1ece4359cf11fec37d1227f12e8ea61eaa44b8457fd8c5d0e5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 148, '2026-12-25T22:31:01.291453Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x6c07b4210e1e0c4360aa23f2aac3e62050f700232d21aed8d7b09caf3d480bc9', '\x01f373501e931b2291e31f4da73e3cbb0af320c49569b7d6699a600052b9cf9ca796fb37df369978e6114dee8caee0fcba355c0d361669e0032a780a80d9d6b256', NULL, 200, 1, false, '\x2e1714a883210d6d', 31, '\xec29b215b9a91d522bf45939357540f6219d3b71158b58c251873947a703e1b2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 150, '2026-12-25T22:31:01.297283Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x6c07b4210e1e0c4360aa23f2aac3e62050f700232d21aed8d7b09caf3d480bc9', '\x019c1513734ca4c7681ab688db0045e2ded0520adb951410191a87615105580ad1f5fcaaf682f60007815c499bd8c4d1bc0fdf839da213f39a775b8c6d82ae3904', '2c3aa01307a0965d5704f100ae9034a5', 200, 1, false, '\x2e1714a883210d6d', 32, '\xdc37969e9129b71c991bf068b849e38c3c265a70f296a005da4fa1c6c5b1d112', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 152, '2026-12-25T22:31:01.3045Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x618f0cb3659d710164d7c8ade732425206704b126fb14f8d1d445dad03731256', '\x01097203b97b1c7d82cddfaf7c1337c43abcf56214152c3de60f02501f2378da46dcd522eb5abc8cfc4be4c48e9d5d9a8a48c9f793a05b4aea9fb6168e22e69d35', NULL, 200, 1, false, '\x2e1714a883210d6d', 33, '\xa77bc01df654ca567d7a81da89f793b6f6ab0eba867fec35dd19c8b03f3e68dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 154, '2026-12-25T22:31:01.310811Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x618f0cb3659d710164d7c8ade732425206704b126fb14f8d1d445dad03731256', '\x01c6b9568d6bc650480adaa3c419e45cd5de50684ac53723795ab5702d1e5e36bbc45b6f79c2971f16e54612d0df5efa72c15bd2e3ac29416a60e4e9819879632e', '149a51d06454e940801e12c6095196cb', 200, 1, false, '\x2e1714a883210d6d', 34, '\xde95a5a3c920bba2c1e945f321d24cd691456b79f0f5bcd188e2bc8dc9f5e68e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 156, '2026-12-25T22:31:01.318315Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x65e871dcb82fafc394c065ed9dead11f41195948e32534f1bf2fa1f9425094f2', '\x0199ba1e6838b367ee33c0dcc0350ef73af8089648bfb9ddfa053495e0ac41428fc962fd5d2ba59940f5ad63a021c61131f78eb3645865650123728442153531ff', NULL, 200, 1, false, '\x2e1714a883210d6d', 35, '\x756a7b607b87e19e8de96624082c7c7386d847affd8d881d7981a428de436d3d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 158, '2026-12-25T22:31:01.324057Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x65e871dcb82fafc394c065ed9dead11f41195948e32534f1bf2fa1f9425094f2', '\x0122a4c91a137845266f7a58ea39c5cadddd06e1e2daaf10656fb59cb004f082752cafa7e0a8b1157b0e79887b61250834624d820eddbb13ca2bcd8501c2ec2ab5', '0683944e9ce6831cc512253d74c1e95f', 200, 1, false, '\x2e1714a883210d6d', 36, '\xf498d3782c0f5c28aabe5fb5b3a560c9533ae07488d53890b763c7c1aa17a307', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 160, '2026-12-25T22:31:01.331641Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xa12e234787f52f30a0e0b1ea2fe94bc1d877ecac5a2fd72d6a916f79933ab4d9', '\x01a0b53b1f597b3f9faf9bf28a1df440851c2c9522399ba037e8bcd5876872157647190b334a61dbfcb8b4302c9722ee5629bdf2bc2404b2be763af32892f2eb68', NULL, 200, 1, false, '\x2e1714a883210d6d', 37, '\xbd4a021cbdd76784ac7792bd87e3eb9b38eb5b1c2d853c7a7e23f4a3175e2e19', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 162, '2026-12-25T22:31:01.337802Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xa12e234787f52f30a0e0b1ea2fe94bc1d877ecac5a2fd72d6a916f79933ab4d9', '\x0124c575fd417796d5294e63ed3cbd1081814f7b4d9014790f172fbcaec970cfa789bdc0bdb0732c59c73eeb369e06b853123b1740fc07453c63b9d7a86f2249db', '9ced3b486e2e9184881365cb7f9a8a95', 200, 1, false, '\x2e1714a883210d6d', 38, '\xdae38efc5f65cbcb7c195ff36ba440a04093c69f2593f5f6667ae7c5cd2ad51d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 164, '2026-12-25T22:31:01.345188Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x21cc9de3bb85df0a82a67ac96b0395c746681f92c79d880a4e8c351e12da175a', '\x0135e03907db3fafd8a9e54e9add7acb7c76f7b0d03299e65fcc94ef9ddcf2eee3d6523834ec7b8fc5de62878f378a6b99404214a6a602e880dd3a752f869a9216', NULL, 200, 1, false, '\x2e1714a883210d6d', 39, '\xa854d0e2fe4a72418efcf58b1009f61d5a013b4227027ee5898a3465b4777e5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 166, '2026-12-25T22:31:01.350953Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x21cc9de3bb85df0a82a67ac96b0395c746681f92c79d880a4e8c351e12da175a', '\x01437fe38ab05cade80f7f6a478cb8909ea577c719b3bf804b117180a937abd62ac4d527c4c7dcdf65c44427a52a88e452ea80b6ddf83bc5fa6f2e50df9459ab12', 'c44cfd1a7a6dfee7ce7a753578d903d2', 200, 1, false, '\x2e1714a883210d6d', 40, '\xb0850e305fe66296cbfa8db3d67ac5f9b181b2c3405aca7ff9f8a0e34f23aeea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 168, '2026-12-25T22:31:05.090155Z', 'eb84bba487f399f7', 'create', '\x3d865035d70c98edd44f084e818f39a9d5e2f9e8b04a537ab0bd456121fd54bd', '\x01e86dfbf93223e1ede7584ec669fc1a85b35d8186e73ca8492d63e600fd909b89d5d1a3fb055deb2ab8bc95f165a42814458ffb345e818642e974dceaaad2dbc5', '462a7cd0ac2b9474ed49da02fb03536d', 201, 1, false, '\x00a844ab5b0f56a9', 42, '\xd0f096a949757f50f8c03a909eb4494827d246f3ea2392eee31b4ae34a683f86', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 170, '2026-12-25T22:31:05.118869Z', 'eb84bba487f399f7', 'create', '\xc5a2439eee4e386acdeca9815021f26ee7cf53b6811765115af0eda2e2a9b63f', '\x01b6d72a926d19047e74d8c5b76f8ba664d6d69aa788d3857ddf48bf44f81932fe6a6a589fb76dc898491bfd5aff3437acd3492d317c96a64669d642c41168482a', 'f6f67c1b53b1de2fe966d2cba0ffb9eb', 201, 1, false, '\x00a844ab5b0f56a9', 43, '\xca53999e7632de7b978a0f6f0eb399aad33c7460fc5e57550840589dcf1b7e3b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 172, '2026-12-25T22:31:05.142554Z', 'f0d5e1f0bdbc324c', 'create', '\x00cbae03c273b4c4fde5583e5a970d20ed82432ae9842cb1919d686092a06c12', '\x01657dab008bbb9dd2f3eaf54a06ff1f4b4784a9caeb4bd810429c0a5a7b558e8ed16169444f090f8c16690c47c0452c343c510fafa6123ab252dd1cc617b88490', '586167cde65b9de42fec5bf6bb2aa7eb', 201, 1, false, '\x2e1714a883210d6d', 41, '\x03cf2039be0c1b7ae9a3612c871852d5e13c3e9ab1e880df34eb12e15ff43bbd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 174, '2026-12-25T22:31:05.164423Z', 'f0d5e1f0bdbc324c', 'create', '\xc5cd5c830c2a65026df0d005fa118f43ffaed9032ae1c7542e1eb1387531b675', '\x0193f4c1b74b50a4e6d6371682f6f433428d9a8ab098cf64525d356c64ca8e0a288a6b647b3644fe4ed486196dc3d61f2b5cbb1e1bf0d9aa1953c983d5b25531b5', 'afe503ad5ea110b34330200c63fe5064', 201, 1, false, '\x2e1714a883210d6d', 42, '\x62e148e58637688f3b17c07e88e0844beee16343ab9bdfcb2b51488b80bcdc03', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 176, '2026-12-25T22:31:05.171501Z', 'eb84bba487f399f7', 'legal_versions', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x01d35654ad643ae94b6f3b0e5853bcf8dd341e8120d6ddcc925c53fab3825beea2692852544527a8a1ca6dd78a653d4de15654539762ccfe02bec1bb550118a299', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 44, '\x218f05530399d3e63daa5e9d77b936c2e4dc37df8133e26531c6d812e3d4b710', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 178, '2026-12-25T22:31:05.177812Z', 'eb84bba487f399f7', 'legal_read', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x01c490f2b1c12505076772aaabd7cc726b0e461277c970adacb3505a923298f91bdc70cbe202698d01e10ef968abb96049a1e7886c5ef274b9fb63a405c356f6e7', '2f92d56b1c50e384fd3c4f4445ff04f3', 200, 1, false, '\x00a844ab5b0f56a9', 45, '\xbcf0741cccb964974ed5bcffb24c3e27f824c0844c03d9d65356838a40297cd6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 180, '2026-12-25T22:31:05.186873Z', 'eb84bba487f399f7', 'legal_read', '\x6158641d0ed9e027a5b11c7029ab51dd34eb5c1fe091d37bfeac0715ff9f22f0', '\x018d484bd19c0db42438601a68d828189ac93300607df412d9441604e0e74ea2e9b7b2336c5f046e67083118d80a2d6ba1d1aaf063ea427e30574998653b35b964', '3ea1f04aca492ec5dc640b69a9cad7f9', 200, 1, false, '\x00a844ab5b0f56a9', 46, '\x365a75d118840482b215c6e165d10de4d474fa87e5bddeb99fb9ea03e820f4d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 182, '2026-12-25T22:31:05.194305Z', 'eb84bba487f399f7', 'legal_versions', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x018cb996eb6864881368d939febc76e27ade720216f89083d95cba5ac8e6df76a563c6c962e197d9690e5668dc168e931d98dad61b95d826b35a764e54bcd9a531', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 47, '\xde4e5e34bf4d4bea4006e28a0ea64ae614acc2259c763cef420b46dd8b1f7fb5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 184, '2026-12-25T22:31:05.20069Z', 'eb84bba487f399f7', 'legal_read', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01f91e5c0d53dcef02766f888871b58665a9efe8e1b7bbfb3a50a01de60d2591ccb8788cb9adab1ae3d5f6810acb14ac6baeb010385fed1826775afd6d6eee4804', 'afd923864006f0e8d1b75c1d4fc6d14b', 200, 1, false, '\x00a844ab5b0f56a9', 48, '\x610b6d0feaee5ed0adaf849712c6a774264b345f1c289cdc54be3b48482a3542', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 186, '2026-12-25T22:31:05.208177Z', 'eb84bba487f399f7', 'legal_read', '\xf7fde493c028776d7da829c60e63de3086da82d83b9b9be5c3bbbe638d39b3cc', '\x01b6e7a3722c88d323d5d71a21f750b97c2bb0f4fc88d41a29832221e8a3fa9ef9af50878fa76418b5b5c80368453fb9cd5586f9abcb81c6e76fcc84938dae2407', 'e8ed006bdb594aa353dbc0d596267bda', 200, 1, false, '\x00a844ab5b0f56a9', 49, '\xffba30b0b1075cd9f9b4b8ba9febc8ab6e9513de8bef25de77f39a3f0c2ffe16', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 188, '2026-12-25T22:31:05.215304Z', 'eb84bba487f399f7', 'legal_versions', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x012c08b2000b724df1d13cf6103a4cadbc846a79c56b02dc1d0cf3aada96da3c1744175e8919966fa89ed63a8b075291af2275228a74bac8c0aea4871006394020', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 50, '\x02f896c87e3080cbd13f8b6fa7eec7be2456727daa2613f542c4c6ff5762cc88', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 190, '2026-12-25T22:31:05.221568Z', 'eb84bba487f399f7', 'legal_read', '\xeeceebff476d4f53e0a9db1ca48269ef43f37844abb213789862c1a20060ae92', '\x01477feadb2e7baaf56ded880369adbf818e7e7ac26f61000ad18076a12eb52c90321fbb247ba02461ddca4c12f21c7cd5d0a4acecbd379e8624a4d1267c07473f', '0f93f68a09c6bfcaee4eca68a08b0c80', 200, 1, false, '\x00a844ab5b0f56a9', 51, '\x5dcd2cd2f1ddc80b75841e504d1c3f033ab94a17ebeb01f9ad3934b2e7a0efec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 192, '2026-12-25T22:31:05.228634Z', 'eb84bba487f399f7', 'legal_versions', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x01358b63b86596ded30b5237bd04b232160f25b4cb8a3cfd0e2d9b94e09673d774b89b67358910097288c0f67e29e85ea00d8b38295760de72a4d160bd8bd0bb2a', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 52, '\xc17e9526f01a465ed3dc9c404e65ed0d42f858fbbba2e5786f49059620fbabe4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 194, '2026-12-25T22:31:05.234551Z', 'eb84bba487f399f7', 'legal_read', '\xb4a2161a2a337b0dfe8e56d952093526398c6952fe562f8ec4f49fccb5f28de4', '\x0101e3e1c26e8772c986d5a64826d6184da57940b05f4f1f48975bd12d6e359bd41b8098cdca6082484bd026b5b90ee94d9fdb9c3c05089de8779f5503915ce3af', '988e62b6b3f98634308df72bf4014c2d', 200, 1, false, '\x00a844ab5b0f56a9', 53, '\x817733063e9521c2b28feed7894bf906aa4f50371247159a4cae24f32b182ddf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 196, '2026-12-25T22:31:05.24203Z', 'eb84bba487f399f7', 'legal_versions', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x016b1f2605984425de5bb5168ff0d7b924b8aff4fbe07b6e44f3d5dd4d76eb0c87267bedde4d4138f5d0fccf98a3225dd773fd022abafaf697a23f0888b82e24f6', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 54, '\x94d5fd4d2175785d43475a139e1654365448c919de6a05a536e57ea65a4e5f20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 198, '2026-12-25T22:31:05.247994Z', 'eb84bba487f399f7', 'legal_read', '\x2c5803108c12b899cf7aca7748e604efbdb97ccf0adfba40c4232be0958cc5e7', '\x0153b2438bf385ffac814b14a2dae64f096b714aec2a2bbf78308a1c29d74bbb9495e77e317ec1daa89a4395f101a28768f74b445830ff59a32eea4e847e047075', 'd3ebc3a08714d81d3c929db42a6ce2ae', 200, 1, false, '\x00a844ab5b0f56a9', 55, '\x2426d43b5432c19198a762c39c93d8e21ef9392c18ed177f324b30da56bbad62', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 200, '2026-12-25T22:31:05.25536Z', 'eb84bba487f399f7', 'legal_versions', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x0179ce5a6c952a52f1d0e839b37fb2a441db62111d4bb0444a2eff8108c7c7d31a142d37418a56646cb7b452f6a85d28af550071ffa2e0985563744e22d62c9eac', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 56, '\xd53c9087562927adbc41c4bf1c6a2584c9c1ba332e9ecade899eaf6921e69411', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 202, '2026-12-25T22:31:05.262055Z', 'eb84bba487f399f7', 'legal_read', '\xca7ee1d36598ee73536de7a918b5f7b7da9b023c449a9bb66557609985276cd7', '\x01718f2b1e8269d81265818a094cb27c33ebdd9b600772a164675ae9ae011134e32103d6917adde2bcb10e3012a4bfc24610adf2188afd793e038b621d31c49447', '034382ddd8cafffd7cd6ae40cbe84a70', 200, 1, false, '\x00a844ab5b0f56a9', 57, '\x0632efd54353ee44aef34db88ad38e33d39d669f633aeac7701b70a97b047278', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 204, '2026-12-25T22:31:05.269286Z', 'eb84bba487f399f7', 'legal_versions', '\x0663b0352b51c2d5917cca464958ca3bff4f57e556e3a413fc972d258e2625d2', '\x01bb65a69ff38090afccc8e2dc78802111ed2f67a43e812e8df6749dab68985b1f388dee1aa42432777072294b5bed605ce626242861d7c5293aee48ae43bf9204', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 58, '\xcf8413763c17f6d7df38265be85506dff1d7b189d8de80498d9344c92a929967', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 206, '2026-12-25T22:31:05.275052Z', 'eb84bba487f399f7', 'legal_read', '\x0663b0352b51c2d5917cca464958ca3bff4f57e556e3a413fc972d258e2625d2', '\x013299e03656f26a3fc8e447c2da717873005c7184238b08d7dfff8b1476673e035a48360f94ef7972d586060aeaebb2d692090d6cb3edf04094eff0eabb901c3f', '6154c6196d083893c6ac02e20328fbd1', 200, 1, false, '\x00a844ab5b0f56a9', 59, '\x3bfbed6d51df43536a4f060546429b9a255f1a63ec25c6e5af63617c01be9c3e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 208, '2026-12-25T22:31:05.282509Z', 'eb84bba487f399f7', 'legal_versions', '\x5b0fefc09a1b74a35e08bfb42eafec9bf1561aa193dcbb74f6d243a27d136a47', '\x013e6c437d8dd3c51cd2fe7e912dc72ab2902e7ca74b170e9964b9b269ca9e7c1d6a764b7d7129b5abcfc9274a68e2815ff99bd0ab234d376d7a894c2a8a043be9', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 60, '\x08377d823b1693fe5fc99699ccffa2a1100d4f91fb0e933306681d0b79d576a4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 210, '2026-12-25T22:31:05.288231Z', 'eb84bba487f399f7', 'legal_read', '\x5b0fefc09a1b74a35e08bfb42eafec9bf1561aa193dcbb74f6d243a27d136a47', '\x01ca3e2ef08ef7fed71e976408bb2de4af3be8941777260858c3438a92d88e9b9186b6205ed7cf03ab5b157cd2000e5b90dabd61868533ba8e693a13a5fe8440be', '1be4d37b0e2f5ddd2b3df306d6e6fad4', 200, 1, false, '\x00a844ab5b0f56a9', 61, '\x1a275f510978238e002e43936fbbdfb075d0193d32bf79adfa135ced97251d0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 212, '2026-12-25T22:31:05.295283Z', 'eb84bba487f399f7', 'legal_versions', '\x0fc0b351e3284519c0b9d2a5f89aa78f09aa528b23c8e8763650590e964c4287', '\x01827b7053c949b7262d8c9eafdb8e377b2ad0698df50d38e3cc42fe1cf9575f236cb99ce129e8db0b5e7227480e25fdc630f43979cc9efade955a42959cf4fe0f', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 62, '\xbbcf692e59855e74f6f7bcec2c21d20696268adea5c451c0d93e867d141fbab0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 214, '2026-12-25T22:31:05.301022Z', 'eb84bba487f399f7', 'legal_read', '\x0fc0b351e3284519c0b9d2a5f89aa78f09aa528b23c8e8763650590e964c4287', '\x011a16976023a0afe8e00db95805772f1e95a59b87f895b92d95c6f0f1f2c5c725c2d226e075368b1b1107ee16154581e405fbe1b0b11642c59082bae855fd3a51', 'a304c8573a011f8417b495b4ecb0de7b', 200, 1, false, '\x00a844ab5b0f56a9', 63, '\xf33adb3eaff62f169764332073093f5d0392ab27ecc0d1791a2a5d5d48ac657c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 216, '2026-12-25T22:31:05.308175Z', 'eb84bba487f399f7', 'legal_versions', '\xe5d8e9e5af77b5bcb5f41089c93a278eb9ccc3f3ad01852fa1d0ea4c982eb2f4', '\x0124f1a81ab073a40ae68f94f2a110550b3f7bffbc7427a3b9d6f377255aca69d7ee1d8d145b652d782123219a7b1cdf3c32342f7bfa31d23e95cbbfc9c6722893', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 64, '\x07c23453e4ec89dd683410eb8b52309f26b6a7e753376b75410d08bcebde173b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 218, '2026-12-25T22:31:05.314006Z', 'eb84bba487f399f7', 'legal_read', '\xe5d8e9e5af77b5bcb5f41089c93a278eb9ccc3f3ad01852fa1d0ea4c982eb2f4', '\x012e3781e0b519282ea50f71d3a2c600d31a9d261b5cc2bf46d3a3363d83dda8ca156f399071a154452914f5362ac3d5be8cc58c4808ae9ab86f2832ffa2f2a4f0', '242c1fa3f420013f211210dfda3f2605', 200, 1, false, '\x00a844ab5b0f56a9', 65, '\x254a2146b818da032a79f221fed2f1317ec88a64193b9bda95c9092aadc1b1e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 220, '2026-12-25T22:31:05.321071Z', 'eb84bba487f399f7', 'legal_versions', '\x3d865035d70c98edd44f084e818f39a9d5e2f9e8b04a537ab0bd456121fd54bd', '\x01c528f45042895c87468b1ff6ad72bef38ecc443db38d18dcf301dc05639c419375a9178744513536382bd793cc75567e6d0be398700b6d0be9c2b14dfeddb99a', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 66, '\xb45bd0bd1cb33311ca662fa8304edaecbc2b8c7671be9df45d37680b28ed8835', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 222, '2026-12-25T22:31:05.327057Z', 'eb84bba487f399f7', 'legal_read', '\x3d865035d70c98edd44f084e818f39a9d5e2f9e8b04a537ab0bd456121fd54bd', '\x0144e28f78f6078ca104d8d89d947de748f3c679a2b4c2c962c56c1ff038a01825f85c61b3105c9212a5ba7a8b79a842002823163c396f5ee3c804deb790f1c309', '462a7cd0ac2b9474ed49da02fb03536d', 200, 1, false, '\x00a844ab5b0f56a9', 67, '\x927cb053296955fe7f92bbc417266d434a5600ba797dd2857a0240e4d05e2bc1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 224, '2026-12-25T22:31:05.334469Z', 'eb84bba487f399f7', 'legal_versions', '\xc5a2439eee4e386acdeca9815021f26ee7cf53b6811765115af0eda2e2a9b63f', '\x010b85258c18f8da7ab6c243c5b758923377a7da70fc29a9c3ce4dbcae7632902c8e613fac711ac636723bac8772937ac5580d7f46af8dc3a47b4339b037cbcb73', NULL, 200, 1, false, '\x00a844ab5b0f56a9', 68, '\x02dc2bbbf22b8cb83d47ce46f77c2a89023d3a20cf238c70d452f0a8bdd05942', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 226, '2026-12-25T22:31:05.340317Z', 'eb84bba487f399f7', 'legal_read', '\xc5a2439eee4e386acdeca9815021f26ee7cf53b6811765115af0eda2e2a9b63f', '\x019c2202522f42cfc5d2dc38085bcaba252a37e563fc896790eb7b28421545064547e94b4f6a4f6efa009cb9fd297d62b869f03efaf9a3bbdb357301c494b3a707', 'f6f67c1b53b1de2fe966d2cba0ffb9eb', 200, 1, false, '\x00a844ab5b0f56a9', 69, '\xb99d16c157887614bd4de1e49353d2acffb8edc950667aa9ccbb9fe7eb6bbebc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 228, '2026-12-25T22:31:05.347481Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x019b38218951b307c7cf7790e392a32675de4ddedf824470cfffec8d4c578fe31c80c5b56ff4061dcde5b8eebb072a4cc98e8c06c4630288bfbc52003e7c3c987e', NULL, 200, 1, false, '\x2e1714a883210d6d', 43, '\xdcaa9896c6bd2217b8bfdc054475a2df501999c51f96652e36a98d0a776d10fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 230, '2026-12-25T22:31:05.352959Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x394d37dc079a8031d122f16258431cb2f1945112290c652f1772e1e33b7db9b2', '\x01840f6311cf4e19921ffdff13a1f8a89e5c7b07a4a0d7e6aef4c8f42321f62abab330b685f94862649d4cdd7f1be07dfe67482aecb319b1d9a6f371efc0f2e94b', '0e7c63e5bc252206b7c1f7b8761fd6f9', 200, 1, false, '\x2e1714a883210d6d', 44, '\xa1ca4fe5fe6b3c23de6ca83429dc684ee3a2e70e87d4555c4e6eb20cc6682c78', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 232, '2026-12-25T22:31:05.360885Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x1ded1aca883cb2053334b3b365483566acdf839c6ed9c4fe24e3dc9807139022', '\x01c7ec6200071295030cb62263d4c09766449de53afa844019e39662a01a159bac90562988dabb032378ef0fe32b21df62b34b7e042d834dbf07591ad7c3af9d3b', NULL, 410, 1, false, '\x2e1714a883210d6d', 45, '\x0f80151f0a1b97b7620fbcf14bf2f7cdab50bdd99100f751904774d8fc9a9452', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 234, '2026-12-25T22:31:05.366362Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x019a2be315e0f5c96d2eb1172a23beb68934e019a0d0fc7a3c1b511920551ce4b09071843a9424cdf6499c42914e31a391b2c0b70141a3ec161596d41fce1bb54a', NULL, 200, 1, false, '\x2e1714a883210d6d', 46, '\x8560562fb3a1e894d64fdbf2b5773879936239c4df0baf0ce263a8c26368ff57', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 236, '2026-12-25T22:31:05.37229Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xaaae80aef971991e9a01b2201eaeb2011e6338165f7cf6537471c2b64b5cd443', '\x01db9f6843bf36c26b2f731ecb3d23a1145d832ad6a68f1779d6b39625c5c796decb2ec5989ee66f15b3c0dbb578a032f2feac5ff97545f349e3cce928152a29c8', '2d0d38831abcec8878de08d987fda795', 200, 1, false, '\x2e1714a883210d6d', 47, '\xd4efb0e74b6814332f97d5492d302be29e38a10cf55c524c83e9fffebbd1282e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 238, '2026-12-25T22:31:05.379238Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x01ac6207b70473c6beb48c1433075af81a4b68e4784d42ec311ff35a3f3033245543331778be912814ca76b1212534aa9f1af914d14c4656fc39a8dd656dbbd07b', NULL, 200, 1, false, '\x2e1714a883210d6d', 48, '\x0cc351982f9fa05e7a1b2360199f47ffcd4b8f137c2f8d74f219a4aa85fb5471', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 240, '2026-12-25T22:31:05.385279Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x0127efb7b0f6813a22105559a56d0c588372ccd46485d7b8b7f36dffd9b288917e99a2f1e9050fca7e64c4e35bc7d0f4ca68221ddfbe3091ee3522dad05feb0290', 'da00dd71616e09667dc78598b2b30bee', 200, 1, false, '\x2e1714a883210d6d', 49, '\x890a4a64337ec6b6eb4ecf9731cdb85753c3eb6f9aa5e266f4f58135744e9706', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 242, '2026-12-25T22:31:05.392111Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xbdbb8d884e81401e5c0c5f9bc7166f17946dac0f9e49274c3915e03835eafc7f', '\x016ede0fb5775b41325223c3f1ec521deb00c3a2f01c4c9847d5367ec864a7ea1dcfc9ff68858f5c9fd4e9664f19116db1231359b7c4c94284645b0f0a987dacf7', '5e71eb83a76be3ca41c8c41c43e9bbc2', 200, 1, false, '\x2e1714a883210d6d', 50, '\x0663f818d28062d20246a973b50a3664ae6174eb781d197884d829000057cc3d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 244, '2026-12-25T22:31:05.398692Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x7f016f6fa435e9cfbc3992187380565779b93dd55653f1c3c722cd25256b0af0', '\x017303257a593b264364e963c54edcc9208d47a2808b71993997008fc0d22e4c604141ac5436433564404c00a4dc3b4f8cfa8df752333b887d53d0220edfa7036a', NULL, 200, 1, false, '\x2e1714a883210d6d', 51, '\x0fb11e95c4da4992c6c4d37901473fa6ac768c0ea17b188d6ee978e42a67857a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 246, '2026-12-25T22:31:05.404293Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x7f016f6fa435e9cfbc3992187380565779b93dd55653f1c3c722cd25256b0af0', '\x01473d1397209fe0e91fd6f320ed183518c24bc34fa5df75851dbf6fd0e03b7b4eb7d98689dd6f58c608ad39d018f688ebd67fe299b408a1aeae8dcb6e90268507', '868fac12a9d3ed6f48cc52f0ed31cb26', 200, 1, false, '\x2e1714a883210d6d', 52, '\x2ed2a17de1cb6eaf8d817810919787d484c6eed4e711b0f8edcec01a419861b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 248, '2026-12-25T22:31:05.411343Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x6c07b4210e1e0c4360aa23f2aac3e62050f700232d21aed8d7b09caf3d480bc9', '\x0170e4e64c05d9b37522dad9525993af3043bed99e61fa4065a7760e28e27de49550707af9d4ffb72880bddb323a416590cec8df8a73b51dcf1d80f513b7043851', NULL, 200, 1, false, '\x2e1714a883210d6d', 53, '\x71c885e4c8643d57d57db94e01cd860c2afca3b3cd6cb6a25534b95dff274cf3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 250, '2026-12-25T22:31:05.416764Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x6c07b4210e1e0c4360aa23f2aac3e62050f700232d21aed8d7b09caf3d480bc9', '\x01cd1ef2ff1d4a0bbee06b18d5e37a3d495406fda9d55271482b223469f0c3279514798f40b808034489a22c5a16f2bb752a1c924ebec614c0a92d2f952149f02e', '2c3aa01307a0965d5704f100ae9034a5', 200, 1, false, '\x2e1714a883210d6d', 54, '\x60027b755e7f010e89d630d77d46377a62c4b4b3f5f5ef4c2afe580806cf7fcc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 252, '2026-12-25T22:31:05.42365Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x618f0cb3659d710164d7c8ade732425206704b126fb14f8d1d445dad03731256', '\x0126a8e25ea2dcb2b6e2b240a6fd0e054d288eb82ad1477d6aec324f1dbbbc93610529c286741807b2dd2a36ec61f4339ed18002ab79966cbab5a2317e5664e902', NULL, 200, 1, false, '\x2e1714a883210d6d', 55, '\x67fc284bda55f4e51909f376bbf559a5d9859b75e3c305ebcd6242a901177d5c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 254, '2026-12-25T22:31:05.42913Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x618f0cb3659d710164d7c8ade732425206704b126fb14f8d1d445dad03731256', '\x010b0ba58315ac10a16e202aa65d13ca43b9e7c9d61a49662d3195201af52f0519466bc84614f64ed712d3bee516d8e6b7fa44a98cf35af7a1e8d4ec03e75229cc', '149a51d06454e940801e12c6095196cb', 200, 1, false, '\x2e1714a883210d6d', 56, '\xc5f60238efe596fa2175f9fd064d849cf5e283f0059a753902cc7b1bb517819f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 256, '2026-12-25T22:31:05.436558Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x65e871dcb82fafc394c065ed9dead11f41195948e32534f1bf2fa1f9425094f2', '\x01b3da2ba32b403500c7a7dc45603a6fe010f4816bf5447a0470e07e8a1579fe0af27de4cdd7142f87f7b5303e8590d39b52846ef588623cb6a339999a218520e9', NULL, 200, 1, false, '\x2e1714a883210d6d', 57, '\x3f8b7e8df3333eeffd191281e2fc77d55c11a12490a03c18e25f89d17c553f48', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 258, '2026-12-25T22:31:05.442152Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x65e871dcb82fafc394c065ed9dead11f41195948e32534f1bf2fa1f9425094f2', '\x01dd5cdd68f4e85ebec6f466487dd76411a978fa37909f8ea97c8c2c39db293c2bfa75a73a06797781da2aaf954ed9f70c0f55b85a05b3890e0ab041b05dadb9b4', '0683944e9ce6831cc512253d74c1e95f', 200, 1, false, '\x2e1714a883210d6d', 58, '\xb3c02438f165c8769b3093f6d520e7a063e9a96e94f35837e42be43ad268221e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 260, '2026-12-25T22:31:05.448676Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xa12e234787f52f30a0e0b1ea2fe94bc1d877ecac5a2fd72d6a916f79933ab4d9', '\x01e64c9a2ef1da43ce09a35db42173d4b5e73db2bc5857180f8e4a18897dc2cbc1df9fa5abd4ad5f4085f51ca7474a9f91d1bfb8ff71bb58c83301bdd3e1438d0d', NULL, 200, 1, false, '\x2e1714a883210d6d', 59, '\xd5dfb4f69be06951341df12a07dfaf0c409ee8c26798cfb5259efcbd44e6d35b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 262, '2026-12-25T22:31:05.454266Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xa12e234787f52f30a0e0b1ea2fe94bc1d877ecac5a2fd72d6a916f79933ab4d9', '\x0189534fceb322c0c609e69f53c4870d81e9184a5236f7ec4b4a46390e311203552783412d25dde2ecddd7be2934eff032ab3432c3cc2c1d1c67fcad12c1a2f3f8', '9ced3b486e2e9184881365cb7f9a8a95', 200, 1, false, '\x2e1714a883210d6d', 60, '\xad0dfb919f9ec77dfd735f254cd0694756f54817407ffce535f3d40e6a52104c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 264, '2026-12-25T22:31:05.460663Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x21cc9de3bb85df0a82a67ac96b0395c746681f92c79d880a4e8c351e12da175a', '\x01b22bc4fbe8411be63c900f9bd73e9e5b2ea2188e295d4dda46b0a3a5844a27a677a6939a3c4ab6a7de195ce5ef4035b704289ae1ffe30fd25ffff0dcb5ff9ce4', NULL, 200, 1, false, '\x2e1714a883210d6d', 61, '\xf08c4f7403d099af419a3a47fd89b74209375f7de0f30e0e8247a421901ee3fc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 266, '2026-12-25T22:31:05.465995Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x21cc9de3bb85df0a82a67ac96b0395c746681f92c79d880a4e8c351e12da175a', '\x0198a2462161b2ff55c1f980d16f7b8596539ff20ae6c50d321ab9b672e9f64a9106f4c14a7e9ca4863e186bbd7ddcea642e48ac50ec3b560a5ce8f6c90f8f2cc6', 'c44cfd1a7a6dfee7ce7a753578d903d2', 200, 1, false, '\x2e1714a883210d6d', 62, '\xbb1e1147ced4de86fbfb7d066e865f5eedbf5f125a88b5a4f80bcde9a0d30648', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 268, '2026-12-25T22:31:05.472864Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\x00cbae03c273b4c4fde5583e5a970d20ed82432ae9842cb1919d686092a06c12', '\x01feb17b7a2d6c81e8f321c9b7bc61dba188bc860d3cb7d42f80ee02d13231d33e0c56b8dbdc2ff101dd6581e547ac3afd0e387580aaf1944e2bd9a1a24a900c1a', NULL, 200, 1, false, '\x2e1714a883210d6d', 63, '\x8f7d36c144c44f78a2c7f461d78c24d4dfb9938fa041a32e0d70f2add422ac75', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 270, '2026-12-25T22:31:05.478168Z', 'f0d5e1f0bdbc324c', 'legal_read', '\x00cbae03c273b4c4fde5583e5a970d20ed82432ae9842cb1919d686092a06c12', '\x01dda0cf58024642bf7b745005dad380cde9a1eb83446cf330d87ba18459ec067637cba4bf0c075966a1f14f4173bd0da07f8c94e89f81bfda0985569c8bd724f4', '586167cde65b9de42fec5bf6bb2aa7eb', 200, 1, false, '\x2e1714a883210d6d', 64, '\x1e095ee6cb3223fa1910f1c2a9b17ce32095247089ca707feef58f9788e7be61', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 272, '2026-12-25T22:31:05.485161Z', 'f0d5e1f0bdbc324c', 'legal_versions', '\xc5cd5c830c2a65026df0d005fa118f43ffaed9032ae1c7542e1eb1387531b675', '\x019813f41146f7bab3ec901a8142d137037bcb524aaf1d6b9e967e681b61d6f8ec5b1677c647b837b7584683159c88bb5926743fe6bbbbe9b7db59f9c4bad958bf', NULL, 200, 1, false, '\x2e1714a883210d6d', 65, '\x1abcecfc2f74f0fb22933d5127f0770485151ff5c1a6dda38d80f15ef1d322f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 274, '2026-12-25T22:31:05.491257Z', 'f0d5e1f0bdbc324c', 'legal_read', '\xc5cd5c830c2a65026df0d005fa118f43ffaed9032ae1c7542e1eb1387531b675', '\x015ad7a8912168b04bd77eda2ef41427d3f9443a8a41304f98105fbe704708f4a0e6ebec3536d3ad151f69143683292dbfd8bde514110eaccfde73d699159b371b', 'afe503ad5ea110b34330200c63fe5064', 200, 1, false, '\x2e1714a883210d6d', 66, '\xad10b44d8b78f92b45dc76fc16f6a1f3a04c0383d119c28cb0d339f8219cfa81', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x65552f5bbc43d28169ef529162ede009', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x00a844ab5b0f56a9', 1, '\x01c46153b5b9d0f62eca709dc0647d2782a4874804157eb8f208e7adef4d33e2000ec9d910728455635d9d62b545f5754a8b1710d51729ff89dbe76338');
INSERT INTO vcon.audit_key VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x2e1714a883210d6d', 1, '\x01c100ee3bc072a254fca821d293ebde4924b87aa26dabf75e93193ae2d7f8ce35195a1a10a413994c97faf6277d89b1a346a22908fdf35c59730b9922');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x09995a3dba3249ab', 128);
INSERT INTO vcon.key_use VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xdf6056c29d990795', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', 2, 1798237863589529000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', 4, 1798237864415907000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x783b07e3f14e122a', 2, 1798237844486159000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xed1b66d92635b58b1e34eb0bd9f6d417', '\xb8dda6a227474ade8b3fa712aee84915', '\x01e5c064e5d0aa6d96c246dc7438edccd5cccc35000747c89d27de3d1cb1826b4d445b', 1798237855838212912);
INSERT INTO vcon.membership VALUES ('\x5661d4ff97afd93f335334f9e7feb4c8', '\x65552f5bbc43d28169ef529162ede009', '\x013839745661b4620528bdc54e95ca2d59e50f21eb1aab22c97b084a3a13db058e7e3b25', 1798237856965704087);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x60264c5812d06b8bf86abbce71cdc0c2', '2026-12-25', 12, 12, 7401, 1798237862660114446, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x9c791c3ce6afeeb98ce22de04e947cb3', '2026-12-25', 10, 10, 6237, 1798237863629653730, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x04fe780f4e72cc98', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-25 22:30:43.214861+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-25 22:30:43.255992+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-25 22:30:43.263542+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-25 22:30:43.264197+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-25 22:30:43.26757+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-25 22:30:43.27143+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-25 22:30:43.272135+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-25 22:30:43.277012+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-25 22:30:43.279471+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-25 22:30:43.279976+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-25 22:30:43.281204+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-25 22:30:43.285151+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-25 22:30:43.292779+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-25 22:30:43.295602+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-25 22:30:43.299606+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-25 22:30:43.305691+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-25 22:30:43.307177+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-25 22:30:43.311439+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-25 22:30:43.337025+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-25 22:30:43.337753+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-25 22:30:43.338233+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-25 22:30:43.340298+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-25 22:30:43.341048+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '26557a1ce7294b099e57d7933d30e7fb');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x8c1ac6c353eb0e41eb8bf16aad76a96c50315c667af4e15b33041ebc9d7d0ad0', '\x01fa8aa2ac65425d2835f846bfbe3c5a4f042eb5db0c53f9a3c3a4b8dfff7e478f33fb6647', NULL, NULL, 1798237844498042000, '\x09995a3dba3249ab', '\x0148f79d1ce0833073081504f4268c5bd26918b1e9e505e69c8d163ea9e8d32f8c07c2155a9f108e276d9d3bcb74a1a45d6ff1805a44674b6ef4f386ff', NULL, 1798237844498042000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x54d21bc9d976c0e362abb68ce2538124ad3923cef4749efd5802d0f213031b1a', '\x01337f3f410d3bb8ccbab91c90f46201fd6060cacf0a54759b61051b403b27cde28c9708ca', '\x01d0763f61f357df8bbc28377ab8f97c67ac6309b064a77e584cf12fec9053', NULL, 1798237847868507000, '\xdf6056c29d990795', '\x017bf83ef4c431cc059e186ae96f6285b8f04064973fc661f930f9e3edb112f539f856c990743b175968a55a8ee2636e6d55be42d71a185a3d9e63f85d', NULL, 1798237847868507000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xbfb8613842bb8b29');
INSERT INTO vcon.tenant_catalog VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xd2212bc7d00f7c57');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xb8dda6a227474ade8b3fa712aee84915', false);
INSERT INTO vcon.tenant_lock VALUES ('\x65552f5bbc43d28169ef529162ede009', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xb96175a46c71d67141b485eb4f1f417603a07726f233f0a5cb4cd7ff3b030e24', '\x01d91db183875caa3bcf793f89bb804763dc9a4e4d91d92f8f715541b551baae8107779441baab6463a0346312', 1798237859279479000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xed1b66d92635b58b1e34eb0bd9f6d417', '\x016be323b4fb202d0b778b6b771a261b7175f958203b7d4ffec70362d4b502651dbcdc048224c73c9a6637', NULL, NULL, 1798237853628223593, NULL);
INSERT INTO vcon.user_account VALUES ('\x5661d4ff97afd93f335334f9e7feb4c8', '\x0191c19cf6c822efe7f92b5fbe16eba987aca89e640e5af6b836089d3366e28b77b95a97264259a43515062a', '\xbffa66e64b27850121c86964fd7c960612f16ca284be9e2594adb849eb6a92a6', '\x01b82bcec194ecd6dcba116c70d61a525c72f2cea28ebbd4afde524481e8689c6b692e5e4580cb21a68468f961f8fc271829539440755133d5685684d30bde9f', 1798237854727760494, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x7d1364c311a827fa8d8c13bc26c89525ac23bfd765e6c70fe290a992eafa095b', '\x0183c0634d372e368f928d40c6d38af8f3057aa6b6eeff10df171c0edf03a793ff02dd50653f41a37970b34973', '\x6154c6196d083893c6ac02e20328fbd1', NULL, 0, 1798237858778565000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xc15f6d4542e561e481891d1ba4ba3aa9a9212aec841d813e14330224640b3d93', '\x0146cd61e6dcfb585cbc346cb650fdbac08fb1cc611eca7804f7ee8671086e47f4f01c7236dfde9de435438303', '\x1be4d37b0e2f5ddd2b3df306d6e6fad4', NULL, 0, 1798237858823290000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x34216421aa3decd8df53f6cf08b818c96f554bdc198fb9a4ce26ea55617f0c6c', '\x012e011016668ee3ea4dab90cfa454edb243bc0c645847dab73be804ca01b0a7b2421dbcde5a22f3776ba08c79', '\xa304c8573a011f8417b495b4ecb0de7b', NULL, 0, 1798237858857586000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x8b2edb3b9cb50f39cf63e91dd65435cb68c1d257d884486609ea825752a750b7', '\x01153bcb0e74622c507912280298c05dddaada1a97d54e8a4a819a25dc24d9eae94e204f04f73452f79213c0b0', '\x242c1fa3f420013f211210dfda3f2605', NULL, 0, 1798237858901293000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xe68103c41072a90ec5be18e905f8cd52dce4776c175efec6be7c299e2bd28e1c', '\x017bfc3848c6bfb32bcfbfd017a0e512ffcae921417676cd36389b75b72f576bcec49e5a4f877ce803d6a9af05', '\x3ea1f04aca492ec5dc640b69a9cad7f9', NULL, 0, 1798237858557783000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x2739b5d80a04f4f11e7eb8dd79208aa3c3a85299800e77fcf93c165f3dd10a96', '\x01f7371f8bb01cae0fed92f1698b292c21b4bf0d3206b5132e62547cbe457e0da9f072568c2b1745de0342d5f1', '\xe8ed006bdb594aa353dbc0d596267bda', NULL, 0, 1798237858595504000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xe3c30accbb3b49fc1ba8b3bd54985682e8156a794ddab18942610de9a1c26d16', '\x01f3f7b9d073e249d446486ed143d9a0effe9c0016b0b69e517e307c4442bfc12152edebfbbd66ccef57bf5c25', NULL, 1798237858976393757, 0, 1798237858618866000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xf26d5cd81a384ef71ffbed39411b1c7453c03ff0983b8035cf70017dc0ae572c', '\x018a87bcf8891e515d17808f914120d451fc75e36f9d88a76f04b9802409008be479126b78808781359a9231e0', NULL, 1798237858986537518, 0, 1798237858640934000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x2cd9e17241b999fe29500dca271e3433a25af92f15e47c08721f776d07572a87', '\x01886d3e9204ef3c87bb733665a4b0527927377e0a20dd6e911d7bb998326f57af2b329d265591412ff941262b', '\x462a7cd0ac2b9474ed49da02fb03536d', NULL, 0, 1798237865090155000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x4df07b365332d963fd1b07841f5374d8ef5a8825143bf303d9f6169b810327bb', '\x0165fcf1e62be7d2be6552496c1e0d016d5aa90120d53ba0de50c7c3017c7e07e76151c2d32fa0bae97e2da044', NULL, 1798237859002952345, 1, 1798237858692182000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xf0724184b82921d8abeb404c90578d3e361176806bfa801ce7ebc14b18be41f1', '\x0194604f4402cc44fcec7a1822e89d18f7aeb3a400fe13e44e57a21b1b6960f35683d064616dc58d252d246201', '\x034382ddd8cafffd7cd6ae40cbe84a70', NULL, 1, 1798237858730498000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x9d6d23cafdcb044eb81f2d019a713b45ff772dd4fcfab2156c6474c3759b5ae7', '\x013312948ddd98f63367d96f150a351e3f663ced500552bf18cefea1eb3bfa40fa29cb818250151fd53272eeee', NULL, 1798237859369869331, 1, 1798237859085494000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x8096e1e0e652b537f6cb3f73d6a5e6aa7112637144446a9a483cda0b3be142b4', '\x0109458eb4af8ed97d9f7983bd9af732be2c3f3fa1300c6104f3a30d499b0294f26201b3c3ae3780e81db0a604', '\x868fac12a9d3ed6f48cc52f0ed31cb26', NULL, 0, 1798237859127850000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x121942fbee64a93267c711c70aee45976ab608840c93bf87b8fa45f567bf1f2e', '\x011098a3534b7edcb8b5a99583a67f18e6c0da4c69fa10302f4f6120ec5f973f393a4e1affcb47f99e65a734b6', '\x2c3aa01307a0965d5704f100ae9034a5', NULL, 0, 1798237859149153000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xdda35696d63dedd6e955d55486f9f0128847b962a8b3278e1d4a15a5b9dfc91e', '\x0173f72783999fd8b68e82f509bdaed9e2766b0b70fe3ed8922d72bad8f9edfccb831de5c0b4da3155e3c8441d', '\x149a51d06454e940801e12c6095196cb', NULL, 0, 1798237859180708000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x93b35da78edf68c3a42af5a1e24297679b36e09498c0d077bd3d2b52863d2614', '\x01c36380c1ccff603d980b3f2f5930bf17f676718e08619558ec803dfd233f6a9af4f299e450ebcbb4607c5689', '\x0683944e9ce6831cc512253d74c1e95f', NULL, 0, 1798237859201467000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xc8c2186a945ebc9e2712bedffc33a661c10d07af4b12fca7f550327be2e68f33', '\x01426e70a0491f60ead0bd8a21b4a69a729ddf8ca930f7f40694501e91ac02342315e703410117146c0f828148', '\x9ced3b486e2e9184881365cb7f9a8a95', NULL, 0, 1798237859222285000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xdcefcea2973c9e7c516844f8ba73d9262baf9696173239027a700f02d9075f95', '\x010bda65eb24c3858182b5a4f806cd82e1e119bf893b696d8a1f8bfa19048a0159d6600d49238e12f42e8e3a12', '\xc44cfd1a7a6dfee7ce7a753578d903d2', NULL, 0, 1798237859244162000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xcb986ca08515efb74c00ffdcd79a29ba137d5f07d117ce6cd8cfe9550e0ed59c', '\x013f1610584eb1b98b3c05925f8c5a48d23b89e496b5e69043e82a7caf790dc15899d5be1a2b59c1594ab150d9', '\x0e7c63e5bc252206b7c1f7b8761fd6f9', NULL, 0, 1798237859037507000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x0c0a4d19e9efd042e3a891d9388d0fb86e03ffaaf95c38b21c6ce3fbaccf2a84', '\x01e077a85183f2916aa1a72b97c3c9d1144d9a2c3e763f1b3d65fdf2e246b6843bdc723fa7cdc5f58c571225fa', '\xf6f67c1b53b1de2fe966d2cba0ffb9eb', NULL, 0, 1798237865118869000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xce337a7f8d0c4c145106656ddf5ebd010e3c509df0658f690ea036cd1e40e39b', '\x01093dfc82b47ac1e7a8b5c0681079fff9fa301da80964d8258580c6a73eb0ad65c72c18a92c6f41335712d73a', '\x5e71eb83a76be3ca41c8c41c43e9bbc2', NULL, 1, 1798237859106745000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x8ce5779da1e9f26e6f743928e3539970bc683acedfc135609177a584f4b6ae6a', '\x01ef5b019b20065c04212995267d8c6cd0adf64abb3a70df22fbc6788f33d4e221168102dfddc7070d64a53e7a', '\x586167cde65b9de42fec5bf6bb2aa7eb', NULL, 0, 1798237865142554000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xc874aa32e1e84a02243cf001033527598d5d151af76bf04dbbd0b6d8fa32af64', '\x019c06e108abb2d14c3275a046a6bb9fff6ccf1acf1dbed9539b098db80ab90f160a7fa48ddc74833f7ce33fb0', '\xafe503ad5ea110b34330200c63fe5064', NULL, 0, 1798237865164423000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x2d0d38831abcec8878de08d987fda795', '\x9d6d23cafdcb044eb81f2d019a713b45ff772dd4fcfab2156c6474c3759b5ae7', '\x0151fff18f20de566e46c7d66bd185c73422d3c860b6fccba34de381a8964f9f5be2c7ee7b', '\x01de155cecae479951cd9fc531111ad54156cf3ded564302a9c245b34eae', '\x019ab9b7772ae74f88081c9a4f6233163ce0a5cb25940c549e11636a706aba8f4f637f01c9', 1798237859085494000, 1798237859369869331, '\xdf6056c29d990795', '\x01607cff5e4c3649445980fdc94d2cb75f708804ecf5869f528c7a0a7b5d6c1027cd29af4b354648c8c8eb70efe9ebb0aae5e5bcc653e2e763fed4415b', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xda00dd71616e09667dc78598b2b30bee', '\xce337a7f8d0c4c145106656ddf5ebd010e3c509df0658f690ea036cd1e40e39b', '\x01a731197a8d24452b8e3ecd0a50ad2199b596d27d8647dbaa8bd491afb17e394adc3dfc70', '\x0112075dcb8e68b951e00d1ceab39ee6e3b3b4944bdd2f17271aa0b43f4a', '\x015c627b0d9efe753f1076e87de8d408c8deb5be823b4415e04902ecd9d14aab4dc202001d', 1798237859106745000, 1798237859398958000, '\xdf6056c29d990795', '\x01953c41d3b304a87e99fd8a6f4201ac3f034174b3e74bac805148d635a30e134dcd89892f04373f04caff883acebed6e39a252b37d33a176a57801c9c', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x868fac12a9d3ed6f48cc52f0ed31cb26', '\x8096e1e0e652b537f6cb3f73d6a5e6aa7112637144446a9a483cda0b3be142b4', '\x01c1f6a121a75df3703f882a34dbdb05ba4a1da20760a912bdccb87da7562836c49e420da6', '\x018e9dd88ef36235d6f668b7b35094e4bceadf491a3eaab0588f4cf7f032', '\x01eb8453344d4bddb7bfc9a56cea261ee0525b1d4998c3c86b4cc310c98d9bb327720e3f67', 1798237859127850000, NULL, '\xdf6056c29d990795', '\x011d330c06a64892eaa1d09e30b9032d32dfa107c05d0df380a21609dc94b213577e2e1fba319e7ad80161ba718b35ffd45ed23bf4d9631a5a2411496c', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x2c3aa01307a0965d5704f100ae9034a5', '\x121942fbee64a93267c711c70aee45976ab608840c93bf87b8fa45f567bf1f2e', '\x01904f835a098623fc4bef075ffed2f8c840374f46a4fbc26add4e9fe96fd329dd8a6d05d3', '\x014f90ffc5511ff72db7c007efe01efa1eaa25df5087a40b55eb1b90fc07', '\x01203d90f13fac4f96ae5e53101705ba544d31f134ef0aa92cded19df975c5310e470391fb', 1798237859149153000, NULL, '\xdf6056c29d990795', '\x016781638cf77c59dbbbcf49f16819efdec561f7293938f02af321f13288929e4d3b35b24f60f8dd4c520a217cb887d02aec0d65147baa77164e502d12', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x149a51d06454e940801e12c6095196cb', '\xdda35696d63dedd6e955d55486f9f0128847b962a8b3278e1d4a15a5b9dfc91e', '\x013f4787c02724d1296be798ca34ca7addf5c192d2653cff8a005c8c01f73baa3bf98e16c2', '\x01b92b82dd0575cf2ea5f56d34e9199045e68611982d2b3682384f465a0b', '\x01f9e7e22021e6d3783ccd4bfa24a63dc8b1796cf51bdafe9fa22dda10933af32d018cd376', 1798237859180708000, NULL, '\xdf6056c29d990795', '\x012a6cf59c67405ad99dcfe12a93c8dd9f4cedeb1d38481bf140f58a6983a521f7d4dca33831aa0655b6ff9a03f29fa4b20b9bddfee35961c858d3bbb6', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x2f92d56b1c50e384fd3c4f4445ff04f3', '\xe68103c41072a90ec5be18e905f8cd52dce4776c175efec6be7c299e2bd28e1c', '\x01bf8a59b4609dbf8bd38045f530983f98b24982427830576d749608a20d1c7ff684fb4009', '\x01ac2a1516af08187211e7b947dcd8a796d59549451e1bcfa6c46cda4d4a', '\x015e8791e2ab37f294e838fb88fd22320ee863c9fd4551fb1ac0dc7bec9c0cdf7ecaadff3a', 1798237858557783000, 1798237858925939000, '\x09995a3dba3249ab', '\x01cfe37d61776f2c8aea231521b639ab08d3fd149098fb8f076b45a94e468f8968ceb4351d499ef4e0877ab548a383d7c7165e7bd5a953a7efa670964d', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xafd923864006f0e8d1b75c1d4fc6d14b', '\x2739b5d80a04f4f11e7eb8dd79208aa3c3a85299800e77fcf93c165f3dd10a96', '\x01315fa0533d15ea8b7ac4556f1232a56745bbfee7105bb79473cbf09b64d8681530042057', '\x01510b1e60c6ad9a69ce341e0297bbcad59316e13db5d51cc1bfabd95a37', '\x01c36ca3174e73afabef303ff09dd97b872d6615b226ce4bc98079bbb1f7fc0b4d089ce803', 1798237858595504000, 1798237858966946000, '\x09995a3dba3249ab', '\x01965ed43d851cf335de0bd943c453bf731b52be34ac548393ff2b7505a65ac9aa3238f74db4ccb4ef5eaa51c72dfbf507b6da19f64d57011d1eedf3cc', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x0f93f68a09c6bfcaee4eca68a08b0c80', '\xe3c30accbb3b49fc1ba8b3bd54985682e8156a794ddab18942610de9a1c26d16', '\x017582f3eb86c2b6032c1cc969c1ed3fedf77ac26ba34de870b4798b474ae4c466fb78ee55', '\x0149b14f9c7d135b4989399ef84239fe257b486ac1fda93f28e215628b40', '\x01c950f97bad3efa8d968188982ffec20f14281605bd7e1bd6592e2d17646eb296edca1060', 1798237858618866000, 1798237858976393757, '\x09995a3dba3249ab', '\x01f67f73770f52c8a015a65e35f08dddd282e6b1ecbee5feedb5335b3fb1efb2752ffb758b1e090ceb86a2f71a0f9cad91a0e47cbe79f3de4797fac49a', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x988e62b6b3f98634308df72bf4014c2d', '\xf26d5cd81a384ef71ffbed39411b1c7453c03ff0983b8035cf70017dc0ae572c', '\x01bb74b0333399e7af5fb6e1ebb40d72920e176bd4a93e196b22b60f0fcd0e7274ca967aea', '\x0168085cb4e7574e1cebaa620ea44ffd600477c08b5340a493d6834a7f8a', '\x01930a9faa7ea060e72c82d88155b1f50ae8b817871f7d8ff54625dc95ee20709765a9da6a', 1798237858640934000, 1798237858986537518, '\x09995a3dba3249ab', '\x015a0e49d3ec00c09d070e2e47f36dc71e8a1272c35deba8bc1a1dfec3eda70c7f573c3adf347ce1b792e8d2c7382f7dce3123fb8268243372edd6e40b', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x0683944e9ce6831cc512253d74c1e95f', '\x93b35da78edf68c3a42af5a1e24297679b36e09498c0d077bd3d2b52863d2614', '\x013b2a9ee3a0e9daf81a98cc74002204830b02fcf37338d8f3210fdc681e299dafc6ee6875', '\x01990165689daa56ba3af80773e335ba19900253d3f1e274ee61211e4adc', '\x0119961af2031b4300f0935311ffff6811741d667333399c2ac91aa5cf1392a8505245cbab', 1798237859201467000, NULL, '\xdf6056c29d990795', '\x016c434085d58df3eef3ddbe88fa2a176df265c6625411f517ac91eadb8e2fa3e5e47d56b7b5e94611fa2e0753b36291931ded8260ab1d78d6e98e6821', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x9ced3b486e2e9184881365cb7f9a8a95', '\xc8c2186a945ebc9e2712bedffc33a661c10d07af4b12fca7f550327be2e68f33', '\x01098b776b39a84bbc41d56443cc0b4909d3873440e9a5dec3b5fbbd76f33a22feb3899012', '\x01cf84eb2706a313b69b14e6c23950d195124e378e5166e87170feb901c5', '\x0160e9ad2fb9e6796da6b59d9e57dcfd46d6696b1a858924c4f362ce0af315e8b2222ac014', 1798237859222285000, NULL, '\xdf6056c29d990795', '\x01a4a83b81a81c85cb3d459692d0e0906d084b911cd88dd205703b3d73a8c05af6afe6715a1a3744d186e2072ed8dfc5f90379de4254ad83638be5fa6e', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xc44cfd1a7a6dfee7ce7a753578d903d2', '\xdcefcea2973c9e7c516844f8ba73d9262baf9696173239027a700f02d9075f95', '\x014de500ea8c4339d6c805bb8666ff699b96a7baac286448d343cbb928b6080ddf4062b9d8', '\x01d262da6e0f108a615b9667311a184d5dbf9c8435141d10d3354d9e0580', '\x010f82ee01870f933bf295aedda5e5db13f6ecf207139fb112536a67243e8af9790544f7ed', 1798237859244162000, NULL, '\xdf6056c29d990795', '\x016df29e7b5148190aa54c6e67f2d68f767ffb493f04dd101cf6cd0e90e1c127e57b33b8e09da2fdcb6a52e0edfeaa4a5a605215c458f9b11047100b9e', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x0e7c63e5bc252206b7c1f7b8761fd6f9', '\xcb986ca08515efb74c00ffdcd79a29ba137d5f07d117ce6cd8cfe9550e0ed59c', '\x01700bffb8adfdacb483072b653fdd91f333cf248257faab58dac3c435a5116374b3fdca92', '\x018e93414228330c0bd0c8ff2864aade034f9daab1a2226bd7b1c36df337', '\x017669307b8b11e8ca9155a24a1e175d16f952faf402aab26a2be62e65601c2e29001227b2', 1798237859269709000, NULL, '\xdf6056c29d990795', '\x01d20898d4628e424644879065045c54697b6bf6f28f92eb765685ed39fa6d4aa5923a484d851bc1f927f0d2e541d21db4dd2c3ebee0b7084f0e741fe0', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x5e71eb83a76be3ca41c8c41c43e9bbc2', '\xce337a7f8d0c4c145106656ddf5ebd010e3c509df0658f690ea036cd1e40e39b', '\x01ca2b640cc9dec8fdbb9c1cc03881c806e82a4700976d92fc9a8c963f2eb7a229db4b2389', '\x01f40881e72855d1133c5a5be3dec924d6c7ea19be6918e6d5d6ebc7d269', '\x019cedcfab275b45929760d149c2dc8bbbd1a673fe2405d1649bdadbd6c89378733539cf6c', 1798237859398958000, NULL, '\xdf6056c29d990795', '\x0141476bdb40af154404bf774a4301871c3ab90c1b0628245a624ae75afd2f2a321f1025951f82109749d19915be3f5976b955e61a6cf28febcd0d1d21', '\x9c791c3ce6afeeb98ce22de04e947cb3', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xd3ebc3a08714d81d3c929db42a6ce2ae', '\x4df07b365332d963fd1b07841f5374d8ef5a8825143bf303d9f6169b810327bb', '\x01ef03e440ece6f9fac8b36388c8e699c9c6140ee529bc31d1be341d00032a61d55b4b984c', '\x01e0430c7d5cf4978f2fe564a823bc1f94949ad4bddd8342c4b036576bb9', '\x01c56347161a17bbc9690c83d7f94b5252e0956bd04b7e15a652880ad11585a574af6afe3a', 1798237858692182000, 1798237859002952345, '\x09995a3dba3249ab', '\x015e2788c27913f8c5a90093adac78259bcf91a06d15d9fab2f242fee65595a937c398ee6a5f54b19a906dd054b4ab50a87af325fdb9a0fdd8514e9614', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x034382ddd8cafffd7cd6ae40cbe84a70', '\xf0724184b82921d8abeb404c90578d3e361176806bfa801ce7ebc14b18be41f1', '\x012c301e563472113c6e0ce484c769361f9fe2933b4e1dff952875eb24a25b1bc19f0245f4', '\x0106a9623626aecf97efa38a2014da6bfe3ccdcd9af4450b6ca8c2314216', '\x014c9019c2aec109c803dfd12b5b0df26fe3b0a6f9706faaac2b7e73c23c97b2d66fa4d6c0', 1798237858730498000, NULL, '\x09995a3dba3249ab', '\x01c113ed4a6df33128e1944b4518d8fab73c06bdc4bdce8be79b4f57a4eeb45da0e731db81780a4a6107556595644752f1b3d0f22b6e75eb0a28122f10', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x6154c6196d083893c6ac02e20328fbd1', '\x7d1364c311a827fa8d8c13bc26c89525ac23bfd765e6c70fe290a992eafa095b', '\x010bfd425c9d98f58f0b8e0fd179cbdc89633102b18ef8f20133d16cd6dd377662929c2615', '\x01b9b0f6fceb8354ad1a94959ebc8bec1a3e979e6d1c7fe8f68e0c7d9e4d', '\x019ffde22a5156be31fa27ac656123b21f9c6e21d063b7b0b659e3ce098e76be1a8bb85e7b', 1798237858778565000, NULL, '\x09995a3dba3249ab', '\x01d5f3419df4e66e7ec25edaee8409c9c10303594daecc9be93755d4dac74ed29e0f40ec3124648a56cc6646a24e3f96b74128e6a8716c247303e764b3', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x1be4d37b0e2f5ddd2b3df306d6e6fad4', '\xc15f6d4542e561e481891d1ba4ba3aa9a9212aec841d813e14330224640b3d93', '\x012f83e26267c742a3746b84c2311681bd40a16df606d202256113ad1ddcebf6972c6c0bae', '\x01f6cdd51c957dd4a6b63f64ecff3d2b36211ce1cfaa02d37b12017a1d41', '\x01ccbd71677d2125797c35777bb4514f51f952132f9973b034522333a600022fdfad2848c8', 1798237858823290000, NULL, '\x09995a3dba3249ab', '\x012b3f6762e23db537d0eb4d4a151b6f6099c7681114f0b10701cfae504e4ad1cd435d893fe950194e7fc9a6458739bef5591ecb012ed54cf51a6c9492', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xa304c8573a011f8417b495b4ecb0de7b', '\x34216421aa3decd8df53f6cf08b818c96f554bdc198fb9a4ce26ea55617f0c6c', '\x01ee2d946ff0c93972dfa64003909f7306603f27d3620a45700454e966053dbc4ee1f69be2', '\x012f27cab292b2b14683092d22453ded452a7aa069e1c3bd519fef5a6c11', '\x01a7d813facb402997fd122730e28afcc2058664d081f5484a6a48b7b97442979799edb4f3', 1798237858857586000, NULL, '\x09995a3dba3249ab', '\x0175d9dafd457d30fa6231554ffecbd0946bea14f4e29ccab5fad88e3106bfd73cb4cd0f4a4d2503358e4f4449ac2ba4e60309556cf2258c93a295e127', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x242c1fa3f420013f211210dfda3f2605', '\x8b2edb3b9cb50f39cf63e91dd65435cb68c1d257d884486609ea825752a750b7', '\x010d31033fcbb63e26581b8d9aa351efc1eaae9f5bfad42e71d6b8d11a79c970188ba6fccd', '\x01f075478b448b73864b1886d4d7b7502253343e9569b02da70bd93b7599', '\x0108ba47a812719d179a183b8a36778aff8bddfc64a27fa133c487865cd62306d209a1ed66', 1798237858901293000, NULL, '\x09995a3dba3249ab', '\x01955b89bcd7be49b9590f6052bbee62c31a5bd579557f88218be66777d10ba01c4b54910e882548776fd6c19149f37217a50452eec5c231cc87cc8ef5', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x3ea1f04aca492ec5dc640b69a9cad7f9', '\xe68103c41072a90ec5be18e905f8cd52dce4776c175efec6be7c299e2bd28e1c', '\x01aa62f9665869f952b856b5584ea444f1ccb958f20cef3a90df3699c3612b741d67beac5f', '\x01131332251cc8e2260b461c9424c672997ed85bc2a9f6218d176f86f1a2', '\x01d83f001f7bf8961d91984b2b47a54db0468ee4b39a000af390b09cad82011b357aaaaca9', 1798237858925939000, NULL, '\x09995a3dba3249ab', '\x011e42c80473368f4bd72c02deb1d33b18b4f003e382af62b1587c2a9e80e2283c548e269003cf610b01a1fac999882b0e82d7941f346f0df592c5e980', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xe8ed006bdb594aa353dbc0d596267bda', '\x2739b5d80a04f4f11e7eb8dd79208aa3c3a85299800e77fcf93c165f3dd10a96', '\x0159a68e7d1301e6b78153e497d2dd30c9d7580b54e2784f338f5f69c30b7a74ab96e39777', '\x01c742786d97785d0a2013486af967e07565a9644062edaf495b864311a2', '\x0105f7a70c09a679d8e53cb77cf7f97f6c428ea0e088359b3ea5877bc90c9ae378c6926e0c', 1798237858966946000, NULL, '\x09995a3dba3249ab', '\x016497ba469f7198426e5b71ffa9b30bbb6881aa2fcd7feae86d6a2d932075ca6ab7f46a5f0aad9669bf1d8b67817713138aa9ad4988f19c85e0b0eca6', '\x60264c5812d06b8bf86abbce71cdc0c2', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\x462a7cd0ac2b9474ed49da02fb03536d', '\x2cd9e17241b999fe29500dca271e3433a25af92f15e47c08721f776d07572a87', '\x0117e568a3b1de82b476189a0c9fd9ad5ddf48a1c53ef7a7b43466bdbb23d5befa82c8d522', '\x013573bc7d3315517756f9406b96749bcbc7a33e4ee964853290ec947f01', '\x018f533efe0b103f9d504e9bf360d8f7fd90db9d500956f8ace394567cbb25b9339cbb29ae', 1798237865090155000, NULL, '\x09995a3dba3249ab', '\x01e9abc540ecd62aa78b43cc5f632c688341a5b56965e578e577f7dc9dc6d50bdca69e39f1b4fce824043419b08a6cee4d6f9840d16732a8a996fcbfa5', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb8dda6a227474ade8b3fa712aee84915', '\xf6f67c1b53b1de2fe966d2cba0ffb9eb', '\x0c0a4d19e9efd042e3a891d9388d0fb86e03ffaaf95c38b21c6ce3fbaccf2a84', '\x014d8450631edfa9bf80f39aa130586e5e2c22a92144025a2717f44ca0037ce4472dcb47b0', '\x01f2b983bc679041468e0e2ae3affe271115cac890b5222cf284dc0ffc51', '\x0122364df12b0efd69ab34bde9720e3fce9ee1c390b0aecaba0b043484a9708ad99a44d8e7', 1798237865118869000, NULL, '\x09995a3dba3249ab', '\x01dca135d4e020fad2c6d74e43bfa864227b09d83f3089909b486bc506b0164da8351e7e4a7220f7cd7b4319423446694d7cdbd1eae412fc3a19ed21eb', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\x586167cde65b9de42fec5bf6bb2aa7eb', '\x8ce5779da1e9f26e6f743928e3539970bc683acedfc135609177a584f4b6ae6a', '\x013d77d118f5381f78cb21db35ed4c3af14036fdf25093ac2cca7e88d2d23c14f45e64899d', '\x018c6acaa3dd9e3fd3e0aed30df7b3871791c6021b016a551ec77177341c', '\x01d81ac8ff1ed785996e9e6793ad6d3191e7527d4e693494527b970ed49e5a364d119afa35', 1798237865142554000, NULL, '\xdf6056c29d990795', '\x01449c88823b2c44579ef903a34ee3056bd677b4cfbf21e59f82b9634c5dc5777c9ff47832add26ddd8a6ddf3396d97ca84487298b551d3d28aa9742ea', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x65552f5bbc43d28169ef529162ede009', '\xafe503ad5ea110b34330200c63fe5064', '\xc874aa32e1e84a02243cf001033527598d5d151af76bf04dbbd0b6d8fa32af64', '\x01a874639e1640c8a0f984998819936c2d2db6c9db594260af7987859dc87602cfa32fbb8b', '\x0108b5f2c7f9f68c5fa2a8082386ed6b1fe48dba04fc9eb6bd433136ae39', '\x01d5a6951f5a41e04be0d7a49401436f3ef2b93bef8409f284e4d1a468b62357415ea88f9e', 1798237865164423000, NULL, '\xdf6056c29d990795', '\x0109ac110c72354762d381019163f132d2297e1c28364c9cd2c47603373e2f2af4be448905fabd58c807187feead16004cc7864678e7aee26b1bf7d4f8', NULL, NULL, NULL, 56);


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


