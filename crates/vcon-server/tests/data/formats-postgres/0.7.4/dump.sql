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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-28T13:14:41.432616Z', 'cli', 'tenant_create', '\x05ac6e23b37840933a02432ccef1bd743e86f5de249d1840c9571cfef9f50a57', '\x01b0a5cf95e6e827ec4c4cebbed4a85cf5ef582db6747bb458b6afd6b404b367466247e5860508317a710691ea29ccc5a8048fceb2d848d45e866bee98', NULL, 201, 1, false, '\x435a18b9c58ba714', 0, '\xd71eecc4f88a4559c4e6b74ab495f62505d106efc4d53467c39d97fd9f6777b1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-28T13:14:42.453464Z', 'cli', 'key_create', '\x2032fc729815a4e363eeaa89ced1b90d5a81fd62072c40add96add8fe7e37b92', '\x0158c84a817305b6e9e10fb0f81cc5c21488c80e0732f84dae0056bd4d17251367c2df069daa63003d50bbcdbc', NULL, 201, 1, false, '\x435a18b9c58ba714', 1, '\x383f046ac4811dc5b1907bd7e14bb12cc283c5dc71c46772b137958ff631133e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-28T13:14:43.56754Z', 'cli', 'key_create', '\x306453fc2bf213660ce6fd64610a9db94fbf19361199189dcd2eb56edddb9ca0', '\x01b5e18016fa2ce21fbd1fedd6ebb8a1bc1368a662ffa2087463aa39bf369e66dec25293b329b447cedc47f577', NULL, 201, 1, false, '\x435a18b9c58ba714', 2, '\xbafa3e86085dc91d2d35dbf08b1421e4e5b654aeadf223dff1cd51e0cefdc2f0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-28T13:14:44.686749Z', 'cli', 'tenant_create', '\x0ef11cd418344bb25b7e4ec6427bf1f309bac5247c945737aa8d8139c6de4787', '\x018d575ffe8cd0bec337e62aa2cb681b6070ec71e872390f9d86a970d7666996eb95aecaef78646df7c7ed644e91f2cd465d690d1087fea5efc48d1c5e', NULL, 201, 1, false, '\x435a18b9c58ba714', 3, '\x1957e37a1d0ca9a2780639b444c2a53cc6d39564a4eaf9996d2343be55296d3c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-28T13:14:45.756596Z', 'cli', 'key_create', '\xbcecd3454be5cf354cbb47f2f520bad66105cd2e77e89d00b6d02d5ae32c90a0', '\x017ae11615a9d5ce7e3233c6ad05d289677d8017617a0b464309c8d079b4aeafda6b4f84e315e4fc86f40d97fa', NULL, 201, 1, false, '\x435a18b9c58ba714', 4, '\xfbe64c89ffca4d421070094511b5907511baed145c2a333cd5fbad30e9d56d63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-28T13:14:46.806989Z', 'cli', 'key_create', '\x40fa32903ec111a3da65a035cab58e69b7d534c221b6f1b220deabdbcfb2b0ce', '\x0152dc6ec66e66b9f520a5503da01b9bf572d3e7d43f60862a6d049a420ed48fc078fa56f1569685ac59bf57c4', NULL, 201, 1, false, '\x435a18b9c58ba714', 5, '\xf1993458b9b53a951fc41002f569f574d8c1513cfb58b67629534919a03e60f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-28T13:14:47.854844Z', 'cli', 'key_create', '\x0aeb5eea3ce604c9de9616d4ba6d0a8f82db359c5b9954f63e11ed89c9a7b809', '\x01150362f3aef1ec8c9c6e6cbdd1f39c666212398f66cf2e9550b3bb425a64987d04ba10b20972988d7b5927ba', NULL, 201, 1, false, '\x435a18b9c58ba714', 6, '\x7153d1ccfdeced2c3462d78586256c7d786d93a5cf0e7a02f924f31cf0090678', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-28T13:14:49.715642Z', 'cli', 'user_add', '\x36df99eac8f74289b9f8da087c82e5e0e8e2a776587ec0d2b1e6cdfec8810636', '\x01e3f33538826359c1c4382d2b4da6e27a76c5029a37af53550c5fd9099252e7d9bce1158adf08d2290442fceeca43c24bcb7e2574be3b94d82b522837', NULL, 201, 1, false, '\x435a18b9c58ba714', 7, '\xf053a31032352cf2e70c841d8bd2cda3d8211913cafcc39811d08275a2c85d50', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-28T13:14:50.703234Z', 'cli', 'user_add', '\x32152f60af14af28d47e2bf8bbb12b4f6397caaf360cbe5bbc8c4e92503c7e74', '\x01dbacbed557d933e8cc6224cb959e75ab184c41aceb5c07dd991ca46ebd17d5106f734c65b250aa58cace8eb3ed251faf00bfa78a8e14774f1fe1f88a', NULL, 201, 1, false, '\x435a18b9c58ba714', 8, '\xc29f3fd71c2264aac55fa351d9b42f4fad6dc553db1ed08b73b173fde6bae87a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-28T13:14:51.664083Z', 'cli', 'membership_grant', '\x07db5b2959da16e898e106ff9ac39aaafe8e6c7748497e3fde26636401458bcd', '\x0191aa484a2b381f7b838ac5792454aa73b52e4d542a565596481f2884d4e50865e7e83c2967728a7bca1a9854f222e9096bcfdca0a934e68e857a1054db495b0356d1542459b74c90dca4e4a06cb833c9af084a2fed2f16e7c5fd2234bb9ce09eb94bc964', NULL, 200, 1, false, '\x435a18b9c58ba714', 9, '\x789c3ed44722b495149d44f55491540422bc0f68389d3671b95e1fe38b76652a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-28T13:14:52.643303Z', 'cli', 'membership_grant', '\x53cb555f115acea5c97fd6d280568c3314bcbf0dfbbfba8e6fb8d767bae1a05f', '\x01dcd2ff0f711d70613edb0dd3bea534991d2e78517fc0eca794ad5281a4a0ce8cbdc41fd7780321e63729244f03f8e5bffb4315e1d5cc0939cee8ce4b6fb823620bacba6d0e6b2ae59a0315bdeea15cc675de3c43d1901b7fe9b303da0f77e1063b02942c5e', NULL, 200, 1, false, '\x435a18b9c58ba714', 10, '\xf1bacbabd9f9581fd25ae0d9179766304930e14297e628b4ad523055647d9e2b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-28T13:14:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x435a18b9c58ba714', 11, '\x909b0920f2df114fb27ea18545650538a7386c1567adda34bd447f495a5c559a', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x435a18b9c58ba714', 1, '\x01e847e3a1450f5a7d7f4064c17658b9f6bee0dcb06a54be476d0c812fe41b00479e956d3278a23dad5fe1f3499519ff67b6a07366b111981cdcba9f73');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x8ddf37985527e375', '\x0d18750c9d1e91d1bdb350e9246d9b89', '\x2543c6024eb900938231d8e33ac57d031780cb566dc6bfe380929ad8e4e5a09f', '\x0161310333b0b84ce046c3ad855717f4b21339bb9f6b20efcfbe5ec9ed64f54b8e', '\x018bbb10fd958d0ad5dd5d9d60a065a17fc44b0832125f6c3483b8dc1fceb374b87271eb17c7d4d15389139c', 1798463683567540000, NULL, 1806239683000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x6c8cdbc0d1e485c7', '\x560f4d1fcb30f28186bdadc8046cff58', '\xd94c3d4618e28c73789eb849e6f464c6178ca5eb504aa5f8be03c112f3935b32', '\x01384e483155f86c28360c6e9fb11d5a42e3d8fb5b713fac2907aa490d628be571', '\x011e28adbc3aab8df27c72c61d692577a74f2288a015cdc1a28d677e599dd3a7ad77a8c5257f244858dc8069', 1798463686806989000, NULL, 1806239686000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x735d752c7fb3e1e3', NULL, '\x25175ce3c9a82b5578a65206092cabc37e2b1075bf310a375557560ed709d74f', '\x018e5ac1ac0d24e0a00086ed4d94c8e4662275520eb503d758cd927f0a036fe77793', '\x013e9888c371cd9c417012474b431c146fb5425f32bb49978cdcc393500def62', 1798463687854844000, NULL, 1806239687000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xef9f3fefcbdc040c', '\x0d18750c9d1e91d1bdb350e9246d9b89', '\xd010f27b1e07c9e688248501f93c19bd21c1de857033c5ac4582762402fd4251', '\x01c7419339423cc73263511d10ace32708ee5577956246445ac37d272b41f5331a5d571c0c90adefcd17373c2eea24ff3edd6d201b285b34b9db', '\x0121c0cd7f76bd6343ad78a45db55f58cf071a022dcd83b63b89d3c66482a234a3d108f987d4db4f5b5a9fcb7513', 1798463682453464000, NULL, 1806239682000000000, 1798463640000000000);
INSERT INTO vcon.api_key VALUES ('\x6ec3e87e4cf524d8', '\x560f4d1fcb30f28186bdadc8046cff58', '\x942d34987e54edb2c0a9afbfbe87e1c4b03ffd2253a961afc2ba5d7c9b4c1560', '\x0121acd5bd981fecbc4bfd50da6af55f2cbf8e2964eff048136e85f78037ca496b435ee3c7053baf345223115c2ff638401b0da790e0b563370f', '\x01a59a890d76e55cf859524e2323d657eb85e21025f93ce0c22e9ca9b0894b540b2b3b62cf08a2ed9d5ae9e53ca0', 1798463685756596000, NULL, 1806239685000000000, 1798463640000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 2, '2026-12-28T13:14:42.460485Z', 'cli', 'key_create', '\x2e1985c12b5dd9d9406ee0171f4dc02022bc6564d8bcf45e4c60e1c2c5daa6b7', '\x0195d48d4001188d5ede11046d6a1df7a1c63c7f2fdac783cff70f77cca8101d601b311e9448a489fff23f6e79', NULL, 201, 1, false, '\xd01862144eebd6c7', 0, '\x97f2b3a7ea83e332fb0d6d5be48892d809ba57b41f5cf9fc4ae4058187a062f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 4, '2026-12-28T13:14:43.57385Z', 'cli', 'key_create', '\xcbe96359ca282a31c3567d29ada7f841244e7794547e966abf4f952e4f583119', '\x01a017251ee7b81976d76589fe2a174e6d4ab44c2fb757216d6b80150105c54c387cae56c751e2bc2c13a8ea37', NULL, 201, 1, false, '\xd01862144eebd6c7', 1, '\x17b07ac773c9596b3edba3478a50a33c6a95e60ff3b49d67357f8659973dde36', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 6, '2026-12-28T13:14:45.76428Z', 'cli', 'key_create', '\x1d4e2115596f95870d753d111e39e5750fbac09869689d2615252163a2b9ff23', '\x01d90704c30d21d7d90b796079e6ac373f6a9499ab06aca4e64921c1ac2ec4267d91474763365b54e7e75ee27b', NULL, 201, 1, false, '\x03a10ccfce8e85ac', 0, '\xa5b9c93cc1623e3651e325ffca2e42a9785d9385be2509cee99f916cf0ea83fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 8, '2026-12-28T13:14:46.814923Z', 'cli', 'key_create', '\x620a418487c1ed8e02e9588b8c849a224d55c21cccf4a36d39a4d51a930f80d2', '\x01f965e8534a4247ba7ae2a48a9e0d5fdc1d2e41a90a7497d7c577c323ebb8fd0d3385aa839a80f90cd10d9de5', NULL, 201, 1, false, '\x03a10ccfce8e85ac', 1, '\x02fdc015eb00beaea144f128d388b5dee3433587a77c8872cb3d7e8501d9a674', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 10, '2026-12-28T13:14:51.672344Z', 'cli', 'membership_grant', '\x52b4f5d0eecc4cf979a0fb203cf16b4139ed181a5ddae1b14ae2baa441035c4d', '\x0125b1bff28d6042bf215147edf5de8b1ec9dc0cc0785406f60e5980250e0f08fccb43372812f848be12acd9d1be279439b060be1e4e0a3068c4c026f5352491ce872ba45106a774208dbf1437d4e1e90c8871ba52e6b834f1a19da13ca8e484c5e23a48df', NULL, 200, 1, false, '\xd01862144eebd6c7', 2, '\x58326617c23d53d93cb3bb0853c004f9c2d83ea54d2a513b60bb629b79dd9bb6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 12, '2026-12-28T13:14:52.650995Z', 'cli', 'membership_grant', '\xcb12b1d7b3b6bdbae4f12377f082b69894c725a02fd5f721dc9151ed69b64f21', '\x01e3f5fb99f576fa7bb5211c603dff3875ee0bd6a9ea716a81801d7473cc0e69ee4718b10ef0ab3f3c890ee085e90a5daa543cd4768c5403ea0e8c1bafadf15a3b74fce8bae08c1ab4d4a370e4cc5e2b98a4e07311d207d2a6e61acc0fb2f40e553d10ad658f', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 2, '\x2736bda139701a57b24f9179568365e0d784330b9fffe57b0bd0ef01e255919e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 14, '2026-12-28T13:14:54.1803Z', 'ef9f3fefcbdc040c', 'create', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x01fd56ccab06102c6329b70712efffcee7df39cc76346d6486ce5a1a7d31a2c33abfbed8baa1af0bd88bc2914dd1ee26a16e3ee79cbcb32f047e55237ef0153617', 'd3a114f702f924e2299b43eb0d90a16e', 201, 1, false, '\xd01862144eebd6c7', 3, '\x348a8ad35a1bbe9f66c932192e557dae478570b3d6ab98710ca29a0b93f824d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 16, '2026-12-28T13:14:54.200644Z', 'ef9f3fefcbdc040c', 'create', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x01e97f6326a05b04ecf5887bcfaa9a1f144ca4ac35ab859e311fea81e89957bd2cb0bb51dc2501de4014a227844d53d1c5e207a7c3074f238e8408301df762d42c', '477efe6635f1796172787f55ee446224', 201, 1, false, '\xd01862144eebd6c7', 4, '\xc5281e519ad613503af5aa343fdf0b47b0f2d9b9e613cc5c0c2fc230ec879a58', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 18, '2026-12-28T13:14:54.220657Z', 'ef9f3fefcbdc040c', 'create', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x0129575d6be50885c9fb78bf8a331b33330b0c31822d79cff127a36d0a3e55b5ac45a05e03219a32e8eedc6d707d93b98df128ec2656d315a85153b90666807f30', '91d1199fd7459e0f25bd9672301df46b', 201, 1, false, '\xd01862144eebd6c7', 5, '\x8a4ab68716561d5a0ed9eb54a48ec85a1f382b8df56de66243e33d27c99738b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 20, '2026-12-28T13:14:54.240183Z', 'ef9f3fefcbdc040c', 'create', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x0138fe9612da2e82174c095317e21a2dd81cc2a6ac72cbd5159d9c4acd46437cb28e71a8a6c8e93e58e598b3fa9d1fb451f67d6f75fd74d6dbe5c13386b442a21a', '06678defe75fba00a624c9787a519252', 201, 1, false, '\xd01862144eebd6c7', 6, '\x5ab2b15ec3a854840c9489dcc42f34ef2457f93354e9d7edd0daa150a31d1295', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 22, '2026-12-28T13:14:54.25763Z', 'ef9f3fefcbdc040c', 'create', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x019b2c00b2c9250f10b86f11f5ed070ba10733911318c7b68511e7d97bce4df4c096f7580747c595b9b7553bf88215765ef1d0d9a7b865203904f285d7cfc72a97', '2f9beb18ac7c68b5eb33e29b8ee494d6', 201, 1, false, '\xd01862144eebd6c7', 7, '\xb4c09c35f9330f732f2f6d7d3dc345016acc005c9de5f9d3a64f19a261da75d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 24, '2026-12-28T13:14:54.283435Z', 'ef9f3fefcbdc040c', 'create', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x0198778a79e3355286522e332cf111840277fc83e948688f458f93999494ab284660656112db0a48818bbf5be32310db49de0391bbcfd51103f86010783111c9fe', '0ed5e947114a49fa725f92b32669d024', 201, 1, false, '\xd01862144eebd6c7', 8, '\xa759c36af10efb6a6249800707f291ad52477c286742b5f4428b7ac51a0f3d0e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 26, '2026-12-28T13:14:54.303293Z', 'ef9f3fefcbdc040c', 'create', '\x7c3c214c6654d78c9a5ab3d59bccf0ac4382d6148bf1044a703d1fe2489740e6', '\x018966a4a1d3ad9c5a968bbd1b1fe64ec223d952132b6332585e2a1e71d02512cd85913e2d644b8455aa3b0ab7a71019c63e51fde895eed7aafff82e9e3511f811', '2eb1a9a235631cd37c3ba9452043839a', 201, 1, false, '\xd01862144eebd6c7', 9, '\xb86d2412b7346052e3d814a9ed66de96c13260943a00743a2ace3d249ecbe176', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 28, '2026-12-28T13:14:54.323124Z', 'ef9f3fefcbdc040c', 'create', '\xe3c0fd81701c39ac971f3abace9131190388ffdcf758fd015b0aa8f42d0d0609', '\x011ded0edd6637d98b5bba107e0f0b4f7c59c14d09bf9101895b0716233bd860d3c88ad97c4200b0aeccbef02d673890c6ae770e84e90a8207cac59f5e038ce54c', '1f6783b7c23c65a0bee4344c83c44438', 201, 1, false, '\xd01862144eebd6c7', 10, '\x8185e4468510356be6561063f88f9bd51a26571e94e26d6d3181076157f2801d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 30, '2026-12-28T13:14:54.339421Z', 'ef9f3fefcbdc040c', 'create', '\xa1fd06fefeefd325a89cf0bc0e81225b960fe25aad1969b1e31e2e8fd8ef8748', '\x01bf5795b20ba91a868bd254cec9a096007615ea7b9d4ba607f2ce7be2ccd208b06e18672ca653b7f563dd1be0f945d7cbd343e1f74ec8b8cb46f0a35a839cbd06', '92ea36d060496a94ddd8908a0fcc0243', 201, 1, false, '\xd01862144eebd6c7', 11, '\xf249f2bd02027fa8a7afc9dfc540c5719f284337d8584f417ad4eae1bc3d998f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 32, '2026-12-28T13:14:54.357788Z', 'ef9f3fefcbdc040c', 'create', '\x7c5d22e4adaf17d3c699d53669bce24705139effd3f4dd1c09af196ca2fd1fae', '\x018d47e96b0edac41b68c45c302ecdb3a7fd26728f7bc75b0d01a26939f12e99907f9953d31c4a8b7d7d597ed12a810b9b8e191d044a0bcf6c35846729ba5579ca', 'e40f84491debc52d5e14c397f363bb80', 201, 1, false, '\xd01862144eebd6c7', 12, '\x3f1a96a6465c9b21aa678e6ec693d5df27065e969799cc816abf761cab7d57de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 34, '2026-12-28T13:14:54.377959Z', 'ef9f3fefcbdc040c', 'replace', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x018771f22ec40774f48851835f9f9f2249acc103329a3a158ab8af9905a1ba0119fb3fcc290dde4da8bab65c153b79fc0117ed4e539b21de83865514af1e7e2279', 'fd6297ed284cb2bc568b9328c1d50475', 200, 1, false, '\xd01862144eebd6c7', 13, '\xbefc19f907f03d48215fc608a1c2684966fe8ecdf9d784719ab201c0c689541a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 36, '2026-12-28T13:14:54.402817Z', 'ef9f3fefcbdc040c', 'replace', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x01d2d415896e51a51a8b8e8e89c833fc18a35512d876e147b8327834ba7ff9bf03d38624b2fd66559ae2e01b49ddd99e36bdfdbc184431e35e55819262884b54c1', '7a8853a872db8efb5db44cc906307fce', 200, 1, false, '\xd01862144eebd6c7', 14, '\x71c3a86e3959b7531379bae401bb2be98d6ebe742cddedc68e709a0e69076921', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 38, '2026-12-28T13:14:54.413395Z', 'ef9f3fefcbdc040c', 'delete', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x01512c51ecd40729a6e148b93bfedfd39ce146ebbac9ec4ddf72aacb4654dccc92480c758e75d1e6bfe80bded208e4c9eccfa70f8dbe871b2e473469f28de7db6b', NULL, 204, 1, false, '\xd01862144eebd6c7', 15, '\xc5f0869feb802ae561be8c8a895b8e54209c9ed9f6ae07ebce8bc7c9a5ad1bf3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 40, '2026-12-28T13:14:54.429714Z', 'ef9f3fefcbdc040c', 'delete', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x01a71d2a3d388c2f8320fb90f4ae1ac5f7fe446b3f55bd8e12dcb8cb732ef03156628cfbc0c2e7f3822fb2aa57ef469cd8c9af3e3cdcfee8fdfc8b45eda673dfa1', NULL, 204, 1, false, '\xd01862144eebd6c7', 16, '\x032f49c872b432ce42a5903aafea982da430f10e63e31cc25a61b848f55683a6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 42, '2026-12-28T13:14:54.441713Z', 'ef9f3fefcbdc040c', 'hold', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x01156a7d8a7fbf2b8566ad0383dd2b1e03bbed0d9877e487c890fe6b545a955e3509770a85b5ccc7302c180deaa09b71a591102b5e1dc5e4187f9b28a88a80697c', NULL, 204, 1, false, '\xd01862144eebd6c7', 17, '\xb0afd8dd01670e57fed70a369a990eb10798e3aaefdea6592713d024b26801e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 44, '2026-12-28T13:14:54.450628Z', 'ef9f3fefcbdc040c', 'delete', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x01989ad2e6602ad73f387b94154e70476c845d7212ec33793639da4b0884b7c7fe62623849bfb53861587da1c7c97d6a92110f91940fb450522c1c824f3323395c', NULL, 204, 1, false, '\xd01862144eebd6c7', 18, '\xe6c6dc79dd701fb69ed9b2d7700adb04ee0b28c120d65de1e2a4b77973b9acc7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 46, '2026-12-28T13:14:54.461693Z', 'ef9f3fefcbdc040c', 'hold', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x016ff52a9597d74225b81568df32e8252fbd1f7d58dbcc64be2014ceb91ec14414a42f7c124565406a110dd9302b0656714c367c0b594aa821905cbd46bb2fca36', NULL, 204, 1, false, '\xd01862144eebd6c7', 19, '\xa3295aaa25e28a673f6c4bdb17e0499d25535624a7f4c5cc75081caaafcf1f44', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 48, '2026-12-28T13:14:54.477773Z', '6ec3e87e4cf524d8', 'create', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x01499e1f9ede54c62c738434c6c459ba9da73d6d0d278977dede6eef50aceb351a08d857fb834a904f086d0144e4f0f6145b55529e52b876a39dde8b8afacd81b5', '6298ed06a58adc9f587f80d8b97f4371', 201, 1, false, '\x03a10ccfce8e85ac', 3, '\xea310e050257d10e5ee3d8399679b8bd4582e79f7fd9cdcf4f362484ecebde2e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 50, '2026-12-28T13:14:54.49787Z', '6ec3e87e4cf524d8', 'create', '\xc18b220175c3c55a5a8cdfd97df11a2e348df88ead437422562b04e3ec8307f0', '\x01023ff97d9adeb1626e9b128e51403f83ff9e0b2fb31df4dc8af081f1f6b67c1c61233222ae1426cd6578e946fd5952f87b9ef09f495d9fe4cd69480664933592', 'c89dbfa971602f3f3d9fcac8f833fa0e', 201, 1, false, '\x03a10ccfce8e85ac', 4, '\x92e172f0dae3f1b381f0e7d1f52ff98101e802146a837332272a0f88be364523', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 52, '2026-12-28T13:14:54.515928Z', '6ec3e87e4cf524d8', 'create', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x01b4b993c972516af086179dc433066240ee7d8b043fa34ea0f19c5e7b7366e15bdba24f5c4f3c71dc27cb4df9caa36534809d9dc49cc1266ad49313683b81725b', '0c4d260f1b2512107cfcaa88c98d5edb', 201, 1, false, '\x03a10ccfce8e85ac', 5, '\xe7ac818e6c9e4c00c55b7483efad44421b075091f21b96355be6fe9e993b0d26', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 54, '2026-12-28T13:14:54.54049Z', '6ec3e87e4cf524d8', 'create', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01787b2697cc147f0c8cface35c055ee0dc4b7fb0b8ce1569062f2110f2c47e06fe4508b453e18c249b01dee3d3ecaa3d2e36bd7e74e658b4dcbab51adb7685a42', 'f195cae2cfdaf6df17baceab64e4ca2d', 201, 1, false, '\x03a10ccfce8e85ac', 6, '\x1d5fd82ca62c00bede79484700d38a489f08cfc879c317ada00100114de430fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 56, '2026-12-28T13:14:54.558343Z', '6ec3e87e4cf524d8', 'create', '\xc352f8c84d46cfe5ba64834c986802e0f048ac69f5fab6a12d78fc9b58a2effe', '\x012750a2575432f999c07fb918336337a405036e1b26ad9fd31f093553d2089fa41d973673adff1f8129f70723bc6b25b1d6f089e90c5136dba078f14b9fa7a964', '427fb2a8c8761bec4a79d56289a3a01c', 201, 1, false, '\x03a10ccfce8e85ac', 7, '\x242d021f764fd7ba2d2d9d7990807ef64662664884baaa2666f983d0bfb92ca5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 58, '2026-12-28T13:14:54.574878Z', '6ec3e87e4cf524d8', 'create', '\xc9444549c8eae3655a4e7a6d7e82be44f9023f47978e5f9e9b50ebfd2a57b894', '\x0126d683d65d7de18be006b4d87097e353d0e90989eeb08acbc1af464e471670ff41ea6449abf1964f67f151a74d7bdf3f28de1ec901f4047dcf13802a15f4d265', '8f747bb1db153d13127fcbe23ae75379', 201, 1, false, '\x03a10ccfce8e85ac', 8, '\xac361e4845d57c92ac452233140b926bfa92878327c7cec6df279d3b52bf7cf5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 60, '2026-12-28T13:14:54.593879Z', '6ec3e87e4cf524d8', 'create', '\x5be60456af8888b4ee3429ce30c1f37085ed5a2135a9ecf8b4deb50adad777da', '\x018825dbe745d3a14f9866d2ee5ea63635b95174f120d7b649c69a852f2b6800f5cfdd7ad7faf31272339ed70c8f42965fd6b8540bf2f962d5703c137f595add85', 'd37ddff07fe8dcf9efb60f56d0438a8c', 201, 1, false, '\x03a10ccfce8e85ac', 9, '\x055928b91d147fbe1ab6cace33ba4cc679eb2fbc174b446ee1cfa59b8ab43547', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 62, '2026-12-28T13:14:54.610861Z', '6ec3e87e4cf524d8', 'create', '\x7e2a67b9542f0db2cf34c9d50ec3abe17a43613126375f1fcbff5f089b40105c', '\x01aec0e3a1edadf23cc91d4193c8f60140b7ba0de75bdb4184fae2eefb3ef75df243ba6cd714c4b37b6fd8ccbf1dd9b8113750ce26706852aa06c90d00b9f5728d', 'f4c395ba994777c16216413cfccd9993', 201, 1, false, '\x03a10ccfce8e85ac', 10, '\x3dcf593407a1b5e13612c640aff00abaa92332f39217263696619392d91a05b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 64, '2026-12-28T13:14:54.629572Z', '6ec3e87e4cf524d8', 'create', '\x87e2af33a052d11c638a43091e88958f73de6b83f825320ff51a4631815e2b34', '\x0148db8a3a0152193ab7bf392b48ec5ea25a843eb05b0459846fbaa7a773980e4e8ab1b19879770ec0ed4a4cdd29cf7415a50718a4b5d10ab1415c10d9bc44029b', '6e5015fcbf031376db03270cc1c15588', 201, 1, false, '\x03a10ccfce8e85ac', 11, '\x92eb8682338564a347a105a818c6944962b3f30f0a3b121489a5092a611f0a53', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 66, '2026-12-28T13:14:54.647235Z', '6ec3e87e4cf524d8', 'create', '\x368c409a6720618adbb85bbc8e749f6530e9341adbc52f1fc2fc4a7fea15a40a', '\x018a11b435ad00d81a4cd324999ca7aed18e92c6a1a8ad49d658af3f138bacd5e01d9161069af11ae1a925657f309f5f55c9e662080972fdd141b7c5c8f59ab09c', '54528c6781e16cb8e47859583038ea7d', 201, 1, false, '\x03a10ccfce8e85ac', 12, '\x3ceff485237d861b6a341eaa842356108cdb00ec11b89bb6929ce127dccd4461', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 68, '2026-12-28T13:14:54.666849Z', '6ec3e87e4cf524d8', 'replace', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x01571edd13fa02a4b5a8243f11348a9425d956475f62bd1756bfbf3c6cd3f66c0f5178656803da52b7b567b8003cc2f25468955589ec610250bbcd84863e055a20', '18ab72fb90e71439dfe05b4d68bd9dc9', 200, 1, false, '\x03a10ccfce8e85ac', 13, '\x373ff3d8e8017af2e3e16ecc29e220806122e7654e1a4bbb4d3d0d78e5d9b974', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 70, '2026-12-28T13:14:54.677373Z', '6ec3e87e4cf524d8', 'delete', '\xc18b220175c3c55a5a8cdfd97df11a2e348df88ead437422562b04e3ec8307f0', '\x01d66027b53b75c9a034ff630a14ea5fa56549a547923f9a8d345ce82cc982c91ba7bef58f783cefb61084b339830e3620a5aecd5e0504764140632ec96fe7bc21', NULL, 204, 1, false, '\x03a10ccfce8e85ac', 14, '\x534492321da0f2f46d0e016fe137b613d9abcc3cdc0b09c38189fc6e8ab1cc6c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 72, '2026-12-28T13:14:54.680614Z', '6ec3e87e4cf524d8', 'purge', '\xc18b220175c3c55a5a8cdfd97df11a2e348df88ead437422562b04e3ec8307f0', '\x012a89bcb2269051e162c65949fb936ed3e18615d72a4f301817878a7f36606173fbc6e6737e650bbd2b265ea5f9dc9f8bc1daf0358af76ab813ee7f6fb19250fd', 'c89dbfa971602f3f3d9fcac8f833fa0e', 200, 1, false, '\x03a10ccfce8e85ac', 15, '\x183114a1a999c57efbae1b70bb7c578d288ffe24d0de0286bf6046321bd0d9f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 74, '2026-12-28T13:14:54.714685Z', '6ec3e87e4cf524d8', 'hold', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x017937dbf2b71c767da7135fb795d3ba3736fc904f066f53e392ddcfb74d28394d1f82b20883ff1618d55be7193ebb4e791ad2ce38659d4caa43d900b6d2369cc5', NULL, 204, 1, false, '\x03a10ccfce8e85ac', 16, '\x79ac8d386929771c0e623c169fccecd5e010d53964ee1f14adec5b76b822e566', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 76, '2026-12-28T13:14:54.725586Z', '6ec3e87e4cf524d8', 'delete', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x01a3dff40b025c52754cb3f4d60d37289602262fcb2c102e0aabfd92a6c9c767cdcc3b77ec68990797f4096c3699e59410df7933d154b839b83cc10694798f1292', NULL, 204, 1, false, '\x03a10ccfce8e85ac', 17, '\x0eb3f15bddb77a0762e72392587bfb5a6dc9dfb8b6df494356c9f3da58ddb2dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 78, '2026-12-28T13:14:54.739849Z', '6ec3e87e4cf524d8', 'hold', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x016246d252dbf0eaea90f7efb01e9bada16d14acfee4dc4f6972b8bd32349172c0b1b56efee8c94213bb9f79fb035937d5f1126060d6571f510a6aa87197961693', NULL, 204, 1, false, '\x03a10ccfce8e85ac', 18, '\x06004a73c3da9318ff07e386f81f5538f9566be80db6ee7bcd9b90820ebacb7c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 80, '2026-12-28T13:14:54.762081Z', '6ec3e87e4cf524d8', 'replace', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01ddcb8d1c16a1fd818f0a526b89c2423808c3d7a466f36103802f544b58cfe2559f73c8c20782ad7ddef437a998ade16e995ad178f35397c500257df65b9f0aa4', 'bd62e68f00d515b5e5000939a3081deb', 200, 1, false, '\x03a10ccfce8e85ac', 19, '\x0ce1b46cd535a775887d9610fb9f99739c9c7af6d30ca0d46e788e081edbe3ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 82, '2026-12-28T13:14:56.117158Z', 'sweep', 'purge', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x0109ec64f149c256f2fdfb9a682a3d6cb1d32aeda7f85c16bda25d316fc44f789ffd4e10343a3039abd982a9d15619988f690e448b959a80968daa4d7d5717a1ef', '6298ed06a58adc9f587f80d8b97f4371', 200, 1, false, '\x03a10ccfce8e85ac', 20, '\xed6a624a8c152fc9b79bb6f15b7d932aaf19637d30f4db90435abf465779811e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 84, '2026-12-28T13:14:56.45022Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x01e2c990031b44b93d0454c4401aad0cd8954ee45add65675a8607977ae3a81e3806b43f7c1f71144ab6598e304c51bd0be897ee7961f05e0d1169fdf6da0cd972', NULL, 200, 1, false, '\xd01862144eebd6c7', 20, '\x2df0ef57c9f4206afc29695c27999536b3d931adcee8f47e6cee1608775d129b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 86, '2026-12-28T13:14:56.45832Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x0108c771ca59ee08fd5cc4568e8bc0baf26af11b4b5e9a45a0a6a92ce36df9e3bc1aa21b530a937b3b8122ee4244fd1104ac4b8038af78f93b2dbd7cb5a1c29cec', 'd3a114f702f924e2299b43eb0d90a16e', 200, 1, false, '\xd01862144eebd6c7', 21, '\xa9f3fbfea48d9fe2c674922eb00a5e4045d8f6e4efd90fdbd687a0646117bdfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 88, '2026-12-28T13:14:56.468088Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x01b854c135b2c2fa847045a89dc8054869b9eefe48af6a576658cd9a5b0bfeeb983aa88074e110dd74553f4862afa02ee5410ec18e22a0941fcde988cd526e171e', 'fd6297ed284cb2bc568b9328c1d50475', 200, 1, false, '\xd01862144eebd6c7', 22, '\xf4eb905edb1936e3194cd66b7d2de542952c034c9d5de37545a3301bb3afd2a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 90, '2026-12-28T13:14:56.478285Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x0170046db9ff10e394a641e03fb1d480f01dddc55accf7232d702f4dede683627739b2c94d1b746deb2e02ebbcd904d2d3f9e3b5e5d9ac57babbf370c61447503b', NULL, 200, 1, false, '\xd01862144eebd6c7', 23, '\x93702d889624b1e9b8a2e1f2771612f15fc62712d7e832efd16d8bf335761bcb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 92, '2026-12-28T13:14:56.485373Z', 'ef9f3fefcbdc040c', 'legal_read', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x010c3c6130b667d2d57929858c8c6414041be064ebf32cb0bbc4a494f97086aa4376063c45a4a41b87962c10c18d6c79466b2fa3b5c1eaa38961d113eaf1db0c67', '477efe6635f1796172787f55ee446224', 200, 1, false, '\xd01862144eebd6c7', 24, '\xa870d4a902cbf57acc0689f44bad328ccbd4178b469f61ea7afc3481774e631a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 94, '2026-12-28T13:14:56.494702Z', 'ef9f3fefcbdc040c', 'legal_read', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x01b4458eed729dfa37cd83910157962c0061dfe8cf4215d1b78df7515ed22105f2084f2c9d1654851ac78db272eb071c65b2b46ed380dcc121f721dcb18488960f', '7a8853a872db8efb5db44cc906307fce', 200, 1, false, '\xd01862144eebd6c7', 25, '\x6a65488f17c22c4fb1b80a29980a91f00fd4f8ea368d161131998a62dccdf386', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 96, '2026-12-28T13:14:56.504074Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x01741edf6b1e34ca8fb4e98699ac35a659f3313be2ebfde625593b229a2cbc1196e88aadc042b4611f6ca105ff9fc2e2d8285e25cf52609876e4e5cdad68b5db7d', NULL, 200, 1, false, '\xd01862144eebd6c7', 26, '\xfdd8167be2a3f544c196b1f7fafee77041787d3084a0dc1944bbc8944ba2f296', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 98, '2026-12-28T13:14:56.51134Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x014f726ae1be7e5736d8b67b6a82a0ec48ec436b86b4269161d0cc61b1b26bb7f9f17787ad2fce312df8e633d48ddd97e093f729a120abbdb7e70991a4e40f74f4', '91d1199fd7459e0f25bd9672301df46b', 200, 1, false, '\xd01862144eebd6c7', 27, '\xa3a4f8a7d4d59cf3dcd49869d68c7f69badd4443ad8a2ed981ea2e725b792dd6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 100, '2026-12-28T13:14:56.520502Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x01642782527d7986f6f99cdce4ab5349e2df4addf5313bdcbea3d9fe2cea29fe997edb82783dd5867204e09bb9c5d83f600a9af746c744a413ed244d547d1dbd28', NULL, 200, 1, false, '\xd01862144eebd6c7', 28, '\xcf80560df42e7502e1268b7ed3acac6c1d94cc7d1023d28fbb52b5e36fa4566e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 102, '2026-12-28T13:14:56.5284Z', 'ef9f3fefcbdc040c', 'legal_read', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x01260b635c1232d862abe30fbbb5cfc24d6f954631509e9bcf14bca0312725fab414ee460d16f2e4abe598c6fe4d629e50fe253ea14148b78e983e039eabbad7c9', '06678defe75fba00a624c9787a519252', 200, 1, false, '\xd01862144eebd6c7', 29, '\xa95d248dc0382a7b79a5ccdf25497bfaa4334b6b57cc9d719a0b407463d83f29', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 104, '2026-12-28T13:14:56.538655Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x0171c1e51b5ab81f98d950908b2655c8acc1f2fe27c7a11aeb7969b4f0e25ac61bd714111bea0ab0b87a06bfa7d71e1ad9d6bf96d419df70aec9dd3ba3affcfef2', NULL, 200, 1, false, '\xd01862144eebd6c7', 30, '\x21bb2261e56f3f37b16b710cd8ffe109f7a9b5bd82ce7ff43c3024dabd833107', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 106, '2026-12-28T13:14:56.545834Z', 'ef9f3fefcbdc040c', 'legal_read', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x0197103b71009826e9f3016689b13e93ea2d1e2827dc13482786888ec61021d18e94b8ebfb57f433c998285193e5da4f7c9006472b21eb26488f2ce9413feb3da9', '2f9beb18ac7c68b5eb33e29b8ee494d6', 200, 1, false, '\xd01862144eebd6c7', 31, '\x26f75e8b850f6a477a4994977a0db0d8dfe93ce39990ca26121d185ee53ecc5a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 108, '2026-12-28T13:14:56.55783Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x011c0081e34925d96e31f49fbba853d4d7f2be30a8eedea924678344b99c4716a2c27c92d0b9378b882364652f4119f2a1d317fec7477945ef47df95f5ded0f415', NULL, 200, 1, false, '\xd01862144eebd6c7', 32, '\xd6bfa18cfa6ee9c277bd5ebcbd9eb394a669024cd4bf445c48dd30b3d60dc741', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 110, '2026-12-28T13:14:56.567539Z', 'ef9f3fefcbdc040c', 'legal_read', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x01a07752c71570fbbaa1a068020142ca1a2a88cfcf5a9104345ee7ad26c343c4fd18027e0a1dd8d00aa6ff9a089dd8c2b190fca07b3788c380ebcd2705e25a9afb', '0ed5e947114a49fa725f92b32669d024', 200, 1, false, '\xd01862144eebd6c7', 33, '\x1dc45e3b7efd1fa0616c15a4afcbd8047228e9db7538c8a81777a518cb130fd2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 112, '2026-12-28T13:14:56.579322Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x7c3c214c6654d78c9a5ab3d59bccf0ac4382d6148bf1044a703d1fe2489740e6', '\x0167562b5827be2ebcf861f9960952b27b3dcfc7e9e5cc6fdd6e0d31164cc47760ee7d914a1ccffdf0c4c443f6652815056ca79b9379e490cb50422d87aafd69e7', NULL, 200, 1, false, '\xd01862144eebd6c7', 34, '\x58d2a932be41568dc9c2512fb9a5b57e46a18e4739ce03f86d36ab600911c1b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 114, '2026-12-28T13:14:56.589084Z', 'ef9f3fefcbdc040c', 'legal_read', '\x7c3c214c6654d78c9a5ab3d59bccf0ac4382d6148bf1044a703d1fe2489740e6', '\x01d21f6b7edd55f3dee6b46b470b1c4829b99955aa04aa95877632c9f3e039a2600742b72a6946f51ed8c6e4aa1e55b26217fa28573571f18bb236d945942e78b8', '2eb1a9a235631cd37c3ba9452043839a', 200, 1, false, '\xd01862144eebd6c7', 35, '\x3cce7ffe1a965d579fe61648afc86c2174cb3d27ad629e20b8162b80a9e058e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 116, '2026-12-28T13:14:56.600594Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xe3c0fd81701c39ac971f3abace9131190388ffdcf758fd015b0aa8f42d0d0609', '\x01b43df0aaa4795936e6603d3d33b609e1b3ca52226e9fbd3d04bab5c297fa0933850c28c7872abae108402645a83c50a43fb571d22703c1e5b2c33032caa2bea7', NULL, 200, 1, false, '\xd01862144eebd6c7', 36, '\x90af12b9293ab708aa6c30eb3fe1817127114433e575c29772c24da816d4a0c1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 118, '2026-12-28T13:14:56.608246Z', 'ef9f3fefcbdc040c', 'legal_read', '\xe3c0fd81701c39ac971f3abace9131190388ffdcf758fd015b0aa8f42d0d0609', '\x0190b7c9da774da5bab24cb911fd6ac523297f4da0b042fb2d4cf0ea8cb471f5833daab8427f49943ffa4545c79651188e3bc6d4d2948e93e877c922d90c46ae9c', '1f6783b7c23c65a0bee4344c83c44438', 200, 1, false, '\xd01862144eebd6c7', 37, '\x7b1cbd65b9f0ba172da59f8e322a57a10fe1c2789133b408d616cc0f437d80d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 120, '2026-12-28T13:14:56.617401Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xa1fd06fefeefd325a89cf0bc0e81225b960fe25aad1969b1e31e2e8fd8ef8748', '\x0171d730432aa4f009f0783436635e9eee701f0860a59051f9cb577e4b48d4578857de199676f6d3a24be3023a337d2908d8c27821b190e48fbfc1e8d6f3edd814', NULL, 200, 1, false, '\xd01862144eebd6c7', 38, '\x6a798bd5beb3bb3a5eb5f087160f25739c46c52e7590c8c2a56a123561af0b63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 122, '2026-12-28T13:14:56.624779Z', 'ef9f3fefcbdc040c', 'legal_read', '\xa1fd06fefeefd325a89cf0bc0e81225b960fe25aad1969b1e31e2e8fd8ef8748', '\x010d8ac8ab60fa41fe44e9f8afd31108c571ed96a7b48f4634e4c195cde8d28fb9176bd48989802c9ada69bdc3f7018454be9a0ba8682ac1764ea2d2c4106e3b95', '92ea36d060496a94ddd8908a0fcc0243', 200, 1, false, '\xd01862144eebd6c7', 39, '\x561377404038219b92a1a4d122d80bc25f2da8e7f620d24fdbd036f9d7b68ff3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 124, '2026-12-28T13:14:56.634163Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x7c5d22e4adaf17d3c699d53669bce24705139effd3f4dd1c09af196ca2fd1fae', '\x019a0287658812c8f8b6d8d6aba07e0b7fd8ba6d6dd225e8a90dc713f62d46dcd3d7ed1b236d8a1144ad4f81b1554e0fe0e5e10e8e1ec86a2ad945b046c57cb6e3', NULL, 200, 1, false, '\xd01862144eebd6c7', 40, '\xc7d6254b9e8a5d8c822e5f9700d81dcae5bc8445711652ddc799e55ff009de02', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 126, '2026-12-28T13:14:56.641937Z', 'ef9f3fefcbdc040c', 'legal_read', '\x7c5d22e4adaf17d3c699d53669bce24705139effd3f4dd1c09af196ca2fd1fae', '\x015c73707015a9a2048e426436bab277e1428bf28061e6d2baba9363de89bd23c36631b75b4d40408df6e372a7d429040efc8b9625e9ab125d79aadc8dba7ad277', 'e40f84491debc52d5e14c397f363bb80', 200, 1, false, '\xd01862144eebd6c7', 41, '\x861326b9ada24f71eed46fc7856e4329c2e57cfc91caefce892a07de7e93df6f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 128, '2026-12-28T13:14:56.650943Z', '6ec3e87e4cf524d8', 'legal_versions', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x01d74501e44fdfae3cfde710964617c0abdefd3c0e1727d887b56a0af26b85f14d97cfc7e5666316ff6c384c2fe0ae1b65a6c5e7568fc0c6477ee7c8f1e04b05eb', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 21, '\xb91b0b6b9f9dd13834cd2d85308d440bf08d7270e4b077046d4da3ab55079e2d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 130, '2026-12-28T13:14:56.658379Z', '6ec3e87e4cf524d8', 'legal_read', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x01608ebb543b1068aa3eb1b2dab7a29019f4ae42d2069849e0bdcfd90a6affb8d3703598b264dff6c30fa653de94ce8dd112cad1f6c0ebb0ae26a538c7ed5d6289', '18ab72fb90e71439dfe05b4d68bd9dc9', 200, 1, false, '\x03a10ccfce8e85ac', 22, '\xd0d9913dae2ea6ea3a5944646ef8b3ef5be262dafb6ff606e3d82d08fdfe5d4c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 132, '2026-12-28T13:14:56.667554Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc18b220175c3c55a5a8cdfd97df11a2e348df88ead437422562b04e3ec8307f0', '\x017481f34d70bd57ed609d7fd943c0f86d91dce42b247bf18030a8d9095f698e1a38baabad8e4bfd7c9c04ba15d95261fc5d2e0cde3e0376508bbdea445630c5b1', NULL, 410, 1, false, '\x03a10ccfce8e85ac', 23, '\x11e5f70476a0fa4aab705ac35b61eaa80824633d481f1432549babc719c1cd49', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 134, '2026-12-28T13:14:56.67533Z', '6ec3e87e4cf524d8', 'legal_versions', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x012ccad37818ff7903bbcdbe54b859fcb0d08322bb96b8da5f7044e31c61dff04dcb8eefecd4526bc2346eecfa6f6df3ba39b91c3b69f5c471a30c78dbfc059dc2', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 24, '\xd629564b70d81f5ecac44808f004e3cd8cc2aded5aab4cde3763a78dab06ddc8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 136, '2026-12-28T13:14:56.68258Z', '6ec3e87e4cf524d8', 'legal_read', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x015a2ac346e0c4862bb73f1c4792ab3fff1b9509ec877a283fbcdb09e0714835a904769402ab176fe8a82f01c71eacc61d19885099446afcfdf331445adfbcb64a', '0c4d260f1b2512107cfcaa88c98d5edb', 200, 1, false, '\x03a10ccfce8e85ac', 25, '\x3a523bf5d15d13cbc6e4976476238ce78c6d4542a5fbd66fed521b089af4e7cf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 138, '2026-12-28T13:14:56.691908Z', '6ec3e87e4cf524d8', 'legal_versions', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01835f80501345a31a4453814d2d419ef262d090b691a3b36931c7f9eb71d6201f06c830c2a3fffb029a9cd6998e89049656e8a83c16c93e7fd36e72dd659d735a', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 26, '\x93f93115f54582c9bf1171f4a5dff0bd35a2701f3d7083c81cc7c720045e2a18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 140, '2026-12-28T13:14:56.700007Z', '6ec3e87e4cf524d8', 'legal_read', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01a13cd4eaaf55988219eb06f5738db9642e4188f2d477b2c30554bdb743c82ec4db123d8d8c15106d1f11cd9270033d27f5a8c81c864e15cf99d49e6d787d57d5', 'f195cae2cfdaf6df17baceab64e4ca2d', 200, 1, false, '\x03a10ccfce8e85ac', 27, '\xed65ea629d70664de75d552b68b4b055e59956d258eaa71f847b8050c268bda9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 142, '2026-12-28T13:14:56.710012Z', '6ec3e87e4cf524d8', 'legal_read', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x016d6b6d52a6893aadcad6b7feced269415d433368e4165b97f278ea4b528b525b3618455b275b3144e39f2ac5e3862c6321cfc9284bbe6e1aa36cd8f098c9f536', 'bd62e68f00d515b5e5000939a3081deb', 200, 1, false, '\x03a10ccfce8e85ac', 28, '\x951f2980f988ad73f580d9353e0c32d4de81f206fbcd76e6411b2d756006a907', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 144, '2026-12-28T13:14:56.720457Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc352f8c84d46cfe5ba64834c986802e0f048ac69f5fab6a12d78fc9b58a2effe', '\x012b7cdc597481c850affdd665a8f68a3f714323e90f6cc49cf0691f188f1a9703116953082e32d2344be02ff4c0d61e0e72e29011c9e84bcb9f2155f2be3f0cc5', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 29, '\x2ee68bb79753790da985f6519c4729b15bcc15aa4981015d0a1f1eb9ff5c79e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 146, '2026-12-28T13:14:56.728685Z', '6ec3e87e4cf524d8', 'legal_read', '\xc352f8c84d46cfe5ba64834c986802e0f048ac69f5fab6a12d78fc9b58a2effe', '\x011ce73013014bc24849253c3ac4127726835f49b59a6149f60651928ab247057b9b85a6a2e76c4b5d1f7a1572d54e3631d97632c4b57b48bb1f9ebaf373fd9333', '427fb2a8c8761bec4a79d56289a3a01c', 200, 1, false, '\x03a10ccfce8e85ac', 30, '\x9c4c5adbad8ef34e127bbe6784a81ddac85734308d19f5ea24d379c86cd33e08', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 148, '2026-12-28T13:14:56.738657Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc9444549c8eae3655a4e7a6d7e82be44f9023f47978e5f9e9b50ebfd2a57b894', '\x01da58ac358df377c5d406e767e5c718f6f9c2414a785627add11c26c75d8ae56be23c3769db6a13cc089e33edd40bb858b675d95cfa99b9a68a89f71b315a4458', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 31, '\x3577af5959325a4357312fdfec4afed1a0b8d49cd4b6cc5c87bbe4336707dd6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 150, '2026-12-28T13:14:56.74577Z', '6ec3e87e4cf524d8', 'legal_read', '\xc9444549c8eae3655a4e7a6d7e82be44f9023f47978e5f9e9b50ebfd2a57b894', '\x012f9587f32ac048f64ad2ef66ad341a8a39357818f30689f107657b0f9c5880074399d3975c99baa76262188d6d01954c5f3f3b374b34302f22cfeb8fa7fd887f', '8f747bb1db153d13127fcbe23ae75379', 200, 1, false, '\x03a10ccfce8e85ac', 32, '\x7adf6463bfe5fa4b16936ff073be30073dbc91c00d9310094265badeba5e6b9a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 152, '2026-12-28T13:14:56.75535Z', '6ec3e87e4cf524d8', 'legal_versions', '\x5be60456af8888b4ee3429ce30c1f37085ed5a2135a9ecf8b4deb50adad777da', '\x011c90c2b48445768fea1dd98aa3b6de4bfa763928c989533be0319fb8367c6c8b6ce18fda06abe7851c898640829c22576d7b900f840193315b6d56ae0b5a45d0', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 33, '\xe2a7fb91fb88cffaaeba21ecdcfb7abf01c9b04010242e76a269a4903ac1c747', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 154, '2026-12-28T13:14:56.766442Z', '6ec3e87e4cf524d8', 'legal_read', '\x5be60456af8888b4ee3429ce30c1f37085ed5a2135a9ecf8b4deb50adad777da', '\x01816572b8dcbb09fb2b6e6156ba4dc3a2f245d55c699012bc674664d7ae64293cb07dfaf1a6b5eae19bb7d01f6f5f1addbea66201e8a15c97ef8d9d85f426ce45', 'd37ddff07fe8dcf9efb60f56d0438a8c', 200, 1, false, '\x03a10ccfce8e85ac', 34, '\x9de99ceeea5712342228775b0713d36b2c8534a2db7abd3889b1526e07ae0b7e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 156, '2026-12-28T13:14:56.776465Z', '6ec3e87e4cf524d8', 'legal_versions', '\x7e2a67b9542f0db2cf34c9d50ec3abe17a43613126375f1fcbff5f089b40105c', '\x0174ed6b6784432d1a035faada7fb150150fa21bf702a38c3a5e3300b8bc71159995edc550985a766aeed8c7cb6d07d014631cb9a52bb7a5127dc2795831ab8bac', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 35, '\x0217e1ecccb059f5ea205c0bc23780b98c0ab1da0fbade8d7f6bb5261e8cb4db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 158, '2026-12-28T13:14:56.78365Z', '6ec3e87e4cf524d8', 'legal_read', '\x7e2a67b9542f0db2cf34c9d50ec3abe17a43613126375f1fcbff5f089b40105c', '\x015bc25e4a4bcccb9726a38782fdc6f549e47e593cee2da2dfbfa47fd53d6ded53a1f55028d954538fe0364543c4b40cdae07b44210725f6d7973ad58001187f0d', 'f4c395ba994777c16216413cfccd9993', 200, 1, false, '\x03a10ccfce8e85ac', 36, '\x2760a1e8272014bdcdde15d8fe5f3eca8383b601ce7cca3f30b2b16ab79d5793', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 160, '2026-12-28T13:14:56.794712Z', '6ec3e87e4cf524d8', 'legal_versions', '\x87e2af33a052d11c638a43091e88958f73de6b83f825320ff51a4631815e2b34', '\x01379da5ca32d15a3478752543cf19d676b9d2ae98bb93fcbf979d0e3f20e4750b9ad7daf3ce8e7557120e541d158ef4dd34924d808e6f45e9e9bce45ec5464eef', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 37, '\x7bcebb9aa83efbf7a84a620c7d2a88efedf3e3b60a254525b796266f71250f67', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 162, '2026-12-28T13:14:56.803021Z', '6ec3e87e4cf524d8', 'legal_read', '\x87e2af33a052d11c638a43091e88958f73de6b83f825320ff51a4631815e2b34', '\x01f780b512a2f9170c2b708f4006921d167aa83063f02011331504fb2f8df3cd36ca4e337d069b4fe63ac90cbade2c9a9a07029e13619d4147af823dbe022b41e6', '6e5015fcbf031376db03270cc1c15588', 200, 1, false, '\x03a10ccfce8e85ac', 38, '\x1fee4436e9e48e01e8108abfa869db0c3a6b8adae2cb62c79c863141787e2304', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 164, '2026-12-28T13:14:56.812922Z', '6ec3e87e4cf524d8', 'legal_versions', '\x368c409a6720618adbb85bbc8e749f6530e9341adbc52f1fc2fc4a7fea15a40a', '\x01cc3c3e1d690d962d36e2eea76f5ec09829814fd179a9bffe2d2e122841ee2082253aa53959600501f784cd93708e4d60d92961a3686339a8c38178d6bed79f98', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 39, '\xa2cff2564f8fc10d3b48f91c48312300edd716074bd2117cc052fffd55fc092d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 166, '2026-12-28T13:14:56.820715Z', '6ec3e87e4cf524d8', 'legal_read', '\x368c409a6720618adbb85bbc8e749f6530e9341adbc52f1fc2fc4a7fea15a40a', '\x018ceb3fd1ad606fc391f8db8dda355153e7d55fa8ab814bdc54fdd6a93b1414a1b798c72953e7e238325344683d3407c0d55cfd3581ef8514aefe32f02d24c54a', '54528c6781e16cb8e47859583038ea7d', 200, 1, false, '\x03a10ccfce8e85ac', 40, '\xa0f23d72ba0e596e1f10d59e26e9ba8e302faa97d10bcc3da91663e62d5bcce5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 168, '2026-12-28T13:14:59.437099Z', 'ef9f3fefcbdc040c', 'create', '\x6de0a17734543ccf90224a58a06fe1d7c9290f9400270516683e333d07f1b23c', '\x01060c5005f707ceb7978314f3a408e9a020c590e2b999fae18f342f0965b397a5606a5c40bfdc922e9db8bb2157a1a7bac7bd0bef07cbcb5bdbcc6ddc01b90466', 'b1ebd0323a26561c89686cb56f77e256', 201, 1, false, '\xd01862144eebd6c7', 42, '\x6cf6bf00fa7c191a86186aafba3962923b624cde9e543dada2a0e0864c941666', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 170, '2026-12-28T13:14:59.453094Z', 'ef9f3fefcbdc040c', 'create', '\x36047ef28245124a17cc8011b9c4908fcddede4e091bbe6681c6132c6bffc016', '\x012ad50e9d67d581d42163713c3223585f5fd79fec85b36b8b853f0eed3e88711d66e99763ca45a92a2631c76075ea2e341c5a6648a46fae4ccb9905117634665c', 'e4ed6787e9b4973cb4467a65d8076f03', 201, 1, false, '\xd01862144eebd6c7', 43, '\x618bbd9ef70de579900db7eea65e22a1b699f2b0f63842382297618a2d9b371a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 172, '2026-12-28T13:14:59.468067Z', '6ec3e87e4cf524d8', 'create', '\x4e3b9845e5f404575e06bb872a9ef3b47e855a4659ea7e2ab03ae788c76e0704', '\x0169fc2e083c3b93d7a008a956513ef325291e65227ec18da93dcc2be71cd5a08829002a56e0d36bbbbb7e3b57209109080c3d4c3e40534ddc14ed1428a9ed334a', 'd481065379ad622b7b092ca75d1e7c3c', 201, 1, false, '\x03a10ccfce8e85ac', 41, '\xd17f6d5a1f9da0c50c22fb60d362edf3b6b091655fcacccf9bc7c6e9151e4769', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 174, '2026-12-28T13:14:59.484188Z', '6ec3e87e4cf524d8', 'create', '\xb5b382e6ff9ac23253d91b43f6b08a3663a3bb8170f68bad7ce334d183a31a12', '\x01831a4ce4d81cd43ced2b3dd09fc5f87784b5cce3f19c280a25b99dc420afccf51cb4ecfa60b179bb69a06587ab10360d607aa8a3c243296de3783c9a717f1ea1', '8ced4ba7daa1df6c20e6f5194c0249c5', 201, 1, false, '\x03a10ccfce8e85ac', 42, '\x15bd7dce397582216086e9204dfe842db978b0504c7c78f98aa7b787347cc10f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 176, '2026-12-28T13:14:59.492147Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x01c349ed83a595d862b7869e22f573d2e419c0eb859dcc0a25e488e3aa9ea82a34f653d8f6d2df266cd05b9709d3b3996d5804bcadecb7b1c737c6ea633afa643b', NULL, 200, 1, false, '\xd01862144eebd6c7', 44, '\x0937dafa7b7b86b094c06c9b2db86abe0064538b56ddbdb34218ead2abbd27b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 178, '2026-12-28T13:14:59.499655Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x01f832e0542e6f0fe9d78a38ac5f67b6d0d3a47be92a03a3621de1c93c07d376a66cc1cd47c2c39466798fe326cc80323d961429128436153926b7adf1d23d541e', 'd3a114f702f924e2299b43eb0d90a16e', 200, 1, false, '\xd01862144eebd6c7', 45, '\x58849f24c0f707ed7e6e0ed20dd5027529f4282cd3df21bcdcebdd244904b927', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 180, '2026-12-28T13:14:59.511842Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd7817e01c37ced53cebc1d10ac76eb94caaafaf0b92e7cee12047bab3a580554', '\x013b6495a1bcf9794e904b161e91e3ec0253d7e2cd2e2d8aed35f24e66205faea0e0eb261cb92733c9eaa546c0d891add3c2cffaba0880a501a56a425ea7cfb679', 'fd6297ed284cb2bc568b9328c1d50475', 200, 1, false, '\xd01862144eebd6c7', 46, '\x371122891aba2363330beca2175e11b8aa968aa6eebfa0d8eb47d5db10c48b93', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 182, '2026-12-28T13:14:59.521746Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x014f609d6aa0c3f563ca20475f92f6b8e4e45dc710117f7ed91cddeddc3b3eeb55f01fb24760258ae1fc03cbf067dfa046d766dfd59b0128cf57d1e21de01b99af', NULL, 200, 1, false, '\xd01862144eebd6c7', 47, '\xc2861b89017f8c626e0b005c6ab17749ad571bf555c496967734c49c8053e5f1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 184, '2026-12-28T13:14:59.531395Z', 'ef9f3fefcbdc040c', 'legal_read', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x01444734de9a9cc7718bf7ae5f76e1e8aa9f757d3aae61fd74e928af3c21637db949a17e34a3cf241dc13e5d2808a44d994d501317399b42ba0050dbdcbbee444b', '477efe6635f1796172787f55ee446224', 200, 1, false, '\xd01862144eebd6c7', 48, '\x4eff3870d2e49e9e38ecfb01704331f2d375de153130e2eaf9a4fc5d5a51c70c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 186, '2026-12-28T13:14:59.54143Z', 'ef9f3fefcbdc040c', 'legal_read', '\x2670a3cb04b14ffcccf5e23f89b07ff239680235179e628ad69f20c4834b17fc', '\x01c247e53b2b816b26dd2d839832512b7eac8bb22115ddb8198fea630100bfc503c6e170223be7e44e823872396e8b53109440d56c9416efb701471230da93b031', '7a8853a872db8efb5db44cc906307fce', 200, 1, false, '\xd01862144eebd6c7', 49, '\xe1426931585a14f78e2dcf7524f898fba2881eb900bc6bfb10c64e2eafda6c8f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 188, '2026-12-28T13:14:59.551962Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x01ec48f1b56cbeb38a0a55e6583afe280ac6adb94d28b134cf938e221e26e0e9814eae11f8e2107956c7b084aae992becf939dcf48c0d2dff707cd3fed0dd41b0c', NULL, 200, 1, false, '\xd01862144eebd6c7', 50, '\x57a8cb8f4a11c737c4cec11a1afcc21d59ddfda21d725320754d79101e3d04cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 190, '2026-12-28T13:14:59.560031Z', 'ef9f3fefcbdc040c', 'legal_read', '\xd5708b077b6d6a764ad4bf2cdc08829d72da4291cd9cbca5621ee725e6dbd120', '\x01417ac89f863b05abebe9c44848d83945b22e3778ac7bc6014e9cb635aa15ad0d18b029cccc2c0d911f6b59d4abdbd82815677513b627c18099868a399372a11a', '91d1199fd7459e0f25bd9672301df46b', 200, 1, false, '\xd01862144eebd6c7', 51, '\xc4021bc0a7d4c812da5df024c325dcb00ea243a172f715c43f053d230ec4a2c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 192, '2026-12-28T13:14:59.569384Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x01e8454b925fd15795d635556a5b078c66dd39f1fcef70e905fe09f739276316e35cf497f9c296c6f7de70c96dca979cfaf52bfadf16b6cac2b61174c8b59dcca4', NULL, 200, 1, false, '\xd01862144eebd6c7', 52, '\x53d8f615c70a3dcbf0c6c50a57a199ee0e739b11592fb2ffcc8d97d9e8c257b4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 194, '2026-12-28T13:14:59.576265Z', 'ef9f3fefcbdc040c', 'legal_read', '\xfe30902350569be146ac7a5004176ae9eb9ddf40d066dd95eaa6a886a9bebf07', '\x018229182e5ed2f4decb145ba66e43eb8f854e5c52fd96966bbcdf5c094e10c98d604187e8c543044fb79431a93b8a97e47ccee39d4a9b9af65f68ed0ae97c8413', '06678defe75fba00a624c9787a519252', 200, 1, false, '\xd01862144eebd6c7', 53, '\x2485926c7f0eeb5c1c35db9e2d092fc2aadcaf7f058fb2768547098ffb89a854', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 196, '2026-12-28T13:14:59.585179Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x01d0377c03a5dbfcb5c42c27edca1bfb579650dfd678677c4c692f78096e3aed966b574faf044cf0560c32cc75264da00a21a6d84d11686d622189a2286d789416', NULL, 200, 1, false, '\xd01862144eebd6c7', 54, '\x80082b7759b4a0de90bdbb0a6afa3bd9718eb738dffeebd9a1011f5e63f6c383', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 198, '2026-12-28T13:14:59.592153Z', 'ef9f3fefcbdc040c', 'legal_read', '\x54b6f0cd01749a88d0ede9d06041407aef049cbfc9334806b351bd14a8d4310e', '\x011ce834569dc1776ed184b3510e5f68626993a28098d94b56c5aa68b74b343f5d5247e49023b4869feac090972896804331ae51bfd1f8d49d44cd114c29eece61', '2f9beb18ac7c68b5eb33e29b8ee494d6', 200, 1, false, '\xd01862144eebd6c7', 55, '\xe28cc57ac6269134e2d6d27dc7ab4dd0d77a7ea38e762995fc570a0fd56d7e2c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 200, '2026-12-28T13:14:59.603001Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x01bce3426b65d88e2b3bd25fee28b2846ce54f6a9701c0f759f72816391dd15fb3dc646bae38be2ef782dc62da4e6d3eb1379ba62ff879c088f4c10dbb2c8a38ff', NULL, 200, 1, false, '\xd01862144eebd6c7', 56, '\x8bc25bd344311b5528b1f40522caa1d92c3873701a6f1f99b5b4ac411e7ef464', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 202, '2026-12-28T13:14:59.614103Z', 'ef9f3fefcbdc040c', 'legal_read', '\x8d0381df11b372bfe506b0fa56fcf535ba6e4f520c7bf3d69806658b8197a854', '\x015a86a64f0beb8f4a397b7922352ac9ced37ae0ea5f97ed568c6db1dc0b8bc04c7558d51714750bc0d07f561671a5371138a1e5bd514b42e05a75e6faef9d818f', '0ed5e947114a49fa725f92b32669d024', 200, 1, false, '\xd01862144eebd6c7', 57, '\xc5404695f004c5e313504bca536e408125f22f10b6d53d08a3f54027998ee319', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 204, '2026-12-28T13:14:59.624971Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x7c3c214c6654d78c9a5ab3d59bccf0ac4382d6148bf1044a703d1fe2489740e6', '\x01eeebcd632032fa141ef5ddc00c7a302a71261fd58bae47fa6c1939d66dd6dd0749a31d05e9b506398e35b3a21556c1568fb6f93fa2087dcd0e98fd79eda98c4f', NULL, 200, 1, false, '\xd01862144eebd6c7', 58, '\xbcc5482da85ba1b2e6fe64118ccb8c99664ae48894613d8095329f96dae68d45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 206, '2026-12-28T13:14:59.633929Z', 'ef9f3fefcbdc040c', 'legal_read', '\x7c3c214c6654d78c9a5ab3d59bccf0ac4382d6148bf1044a703d1fe2489740e6', '\x0161665bfe86cc15d2229dc2338759f2cda60430547bd71399fc82942edaca38e1a4eddf1f110d828a02d459fa94eca4c25d05dbd3b4ab25d3a0c6cac6d5ab0330', '2eb1a9a235631cd37c3ba9452043839a', 200, 1, false, '\xd01862144eebd6c7', 59, '\x9cba6d39e4f3b0a4f29adbc071c36425fbcd7aeecf070946524f41739e77f752', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 208, '2026-12-28T13:14:59.645479Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xe3c0fd81701c39ac971f3abace9131190388ffdcf758fd015b0aa8f42d0d0609', '\x0108f3ace9f5c09f27caf7ccf3463471ca59f66d924e4d662cf3d63c262d8e36ed99c38045435b9bc2159043e785b7ca497119170c7ce051a905d12f7827877a9f', NULL, 200, 1, false, '\xd01862144eebd6c7', 60, '\x55afecef18fbf9b50658ea332362d2894c73ba639b18ee0b516b9d9291bee4a8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 210, '2026-12-28T13:14:59.654197Z', 'ef9f3fefcbdc040c', 'legal_read', '\xe3c0fd81701c39ac971f3abace9131190388ffdcf758fd015b0aa8f42d0d0609', '\x0189b661053e15a43f1e48da72a4d1a5d56bd01e4f01693bde3006b8493569f59308c9e0abbd9f09baaa2e0d1b60c19345b73a6465827496c11482358a4686173d', '1f6783b7c23c65a0bee4344c83c44438', 200, 1, false, '\xd01862144eebd6c7', 61, '\x369c7a317f5c2faa2925df601bcdabe7a0f5a4e35b32fe4aab43766951a087ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 212, '2026-12-28T13:14:59.666285Z', 'ef9f3fefcbdc040c', 'legal_versions', '\xa1fd06fefeefd325a89cf0bc0e81225b960fe25aad1969b1e31e2e8fd8ef8748', '\x01bf6411843b56b9f67369f41bda73d692d42eec1f9ae04a78b5338036dacfa35c84638603127d289f68395bbad5e66254e5c380a8e1f8c6e6cbd5da68ba42a02b', NULL, 200, 1, false, '\xd01862144eebd6c7', 62, '\x545bf836a4804983129476ab96a07b5eab73d05378e0068b9d049548ba907347', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 214, '2026-12-28T13:14:59.675069Z', 'ef9f3fefcbdc040c', 'legal_read', '\xa1fd06fefeefd325a89cf0bc0e81225b960fe25aad1969b1e31e2e8fd8ef8748', '\x019a5e191881ed668045c96dc0aa5001ace6596d1ca0315cb0cd6476ed425b87118d9e1a9634f1b85639a06bffa1146b71c8f5aa015cd0ab766d4493d9b8139109', '92ea36d060496a94ddd8908a0fcc0243', 200, 1, false, '\xd01862144eebd6c7', 63, '\xec880919c15e1929b06b2156da2c0aea6004eb30f03d21ed5bb6ace119289d8f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 216, '2026-12-28T13:14:59.685294Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x7c5d22e4adaf17d3c699d53669bce24705139effd3f4dd1c09af196ca2fd1fae', '\x01ae7ff935fa732a5163de56a6246cfdfe6ec14f44c1a29c239b35e277c9a2446b84d1f43d470d41c6748b53236d221c9622cb887731b78d7a5e5c3d77a5b1323e', NULL, 200, 1, false, '\xd01862144eebd6c7', 64, '\xb518932985291b4540de2c900b68382341ec87f485750f111e50fff414135c78', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 218, '2026-12-28T13:14:59.693251Z', 'ef9f3fefcbdc040c', 'legal_read', '\x7c5d22e4adaf17d3c699d53669bce24705139effd3f4dd1c09af196ca2fd1fae', '\x01bbef7874b6f325900039a57983f1f6895f77722bcdc1a07a46e11ed80efc794b8867784be1e0663e9bef468a6e4287fe0bca2bdb407cf454ed1ca491d916fdc2', 'e40f84491debc52d5e14c397f363bb80', 200, 1, false, '\xd01862144eebd6c7', 65, '\xbc03491d3e13ea395671406ebf94d479319844f3401ea3868823caba7bc8b82c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 220, '2026-12-28T13:14:59.7025Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x6de0a17734543ccf90224a58a06fe1d7c9290f9400270516683e333d07f1b23c', '\x0112e53ab546430ba89455a38f30c2aa3cdaf976e45378d88958e143e1e4191fa725f9757dfa1b6ed7f6f8d87f5542cc4220a4c659bf885b11659e2c8c1e5f0ae1', NULL, 200, 1, false, '\xd01862144eebd6c7', 66, '\x3e6fb7b6a45e8dcc4219ed6b2e77055a6afaac239976e58607d74f4c1b31f8ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 222, '2026-12-28T13:14:59.711331Z', 'ef9f3fefcbdc040c', 'legal_read', '\x6de0a17734543ccf90224a58a06fe1d7c9290f9400270516683e333d07f1b23c', '\x018d6faa01a3a41c5139f867e5b0e604f39cb834cb8ff292ecbabacdcb88aacd1e0fa08b9261b3067597baa2d94a947d6a33a873294efe8e5c65169b18f4d9eeff', 'b1ebd0323a26561c89686cb56f77e256', 200, 1, false, '\xd01862144eebd6c7', 67, '\x919c0f1d4768d7a5718735ab13fc9ae4838ec42f5d00e365a98d92b58f63e30d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 224, '2026-12-28T13:14:59.723556Z', 'ef9f3fefcbdc040c', 'legal_versions', '\x36047ef28245124a17cc8011b9c4908fcddede4e091bbe6681c6132c6bffc016', '\x01db26054b2e5832224c26cd35638c6098fd7fd8dd9d1741d79ee6478e52f4c63d133c3bf9c449138e76376b68811108f86eb044c6924a9603948693f327071511', NULL, 200, 1, false, '\xd01862144eebd6c7', 68, '\x1f7c39141423e319e117d7f0688660d46b4648af78fff60b623e4cf7daa097ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 226, '2026-12-28T13:14:59.732182Z', 'ef9f3fefcbdc040c', 'legal_read', '\x36047ef28245124a17cc8011b9c4908fcddede4e091bbe6681c6132c6bffc016', '\x016df6266c7a874cf1f0d961c50d56d50a19311952ab5ddad47418ccd109134ab1de2ff8fe2f02a575391f396aeb1dcf22df1e86b55c7ea3a3037566c99ffb417a', 'e4ed6787e9b4973cb4467a65d8076f03', 200, 1, false, '\xd01862144eebd6c7', 69, '\x17ceed8088dc36066fd4fe155b8229fe5c820368a1b9869cb60a13f60a0eff35', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 228, '2026-12-28T13:14:59.742298Z', '6ec3e87e4cf524d8', 'legal_versions', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x013b28d9ac29021bede50d475db58fe0a01d4d50d4dfb140fe87c6e1f300d0d85ee67bb2ec0e873f64fba61d19c165772d979a0a553a728bf080159d8e7ad35de9', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 43, '\x74ec3f701b905a8f20fcfe3d6e22f10306c89bef9ff5f28cf69eac88bb27b575', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 230, '2026-12-28T13:14:59.7496Z', '6ec3e87e4cf524d8', 'legal_read', '\x964ada538b2de54940c71877ded3c17ca5c409f29ec4b21c8790f78f2fcf54ea', '\x011496edb1805fbbc5bf9f0e2d524a75c91cf45de419e6f4cb99fdc8e325c823ac14e6ed17c797d22dbe31fc7524b8f73b9b651d11b69ac9132be860f892325157', '18ab72fb90e71439dfe05b4d68bd9dc9', 200, 1, false, '\x03a10ccfce8e85ac', 44, '\x0c21730b5f6f2a190190399de5e50df83e454a861c8e597cba3583aaed568e00', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 232, '2026-12-28T13:14:59.761963Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc18b220175c3c55a5a8cdfd97df11a2e348df88ead437422562b04e3ec8307f0', '\x013bccdb10725e1d9f2f5e20bc8ccf26550997699f713e21cbc44e78ee57a8777a5e5d1c1fb0f232fdf1fc3ace08dd7183444d82a99deb28ffdd70eedb883c7fef', NULL, 410, 1, false, '\x03a10ccfce8e85ac', 45, '\x5c9a8e2608833af10e6f49c85e8aa6cd45222b5ee08e0313cd663e6508af9043', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 234, '2026-12-28T13:14:59.769366Z', '6ec3e87e4cf524d8', 'legal_versions', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x019ee54ce77169b7d5d87c1a041f9134cbdc5ab9622ffc2479eae9dc9a0c2e06f24e82acb29dac23139ca5592a5789fc35d41dc18d04ab38f458da8deffe06f435', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 46, '\x4af95722b0f81d4acec944cb7143554cde51d88a93bba838079337f5eb3c4cc5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 236, '2026-12-28T13:14:59.776895Z', '6ec3e87e4cf524d8', 'legal_read', '\x8c7ef831ed01e848d4cc4acaf8f37ff31d73eecd5839a8f14bfa07c84950df14', '\x018a3ae5e23b82491e60b86372d5108019cb23945e791f5ef16ae272fd315e26aa948f39919b7d58cdd5aec5ca213233459ce639859ea5692952f9118ef257219e', '0c4d260f1b2512107cfcaa88c98d5edb', 200, 1, false, '\x03a10ccfce8e85ac', 47, '\xf7fa7556fc8a5c9dc5e6e3d6681a17ac35eab429af688c302311e0563e20fdbf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 238, '2026-12-28T13:14:59.78813Z', '6ec3e87e4cf524d8', 'legal_versions', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01f9949fcb77a6c0fc200fbf33a90e9dfc5eb56d16f943d7f4351cc6eadd5090702fce1acd6a15c1d61ce9f9bb261d599af641aefa6afc628ca864c3e57bc456d0', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 48, '\x356d47055e8215e1549eb23ed2682ca61426e7e3f7d388390c5109ae0de337d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 240, '2026-12-28T13:14:59.79816Z', '6ec3e87e4cf524d8', 'legal_read', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x01be1cd0e4db50a21ff25328c1e2c733f7106569ccfcaf7862bfa4937485163f8f17dee09a68431a68d1ca183fcfc1ccdf3782d9fc9b3a276d2faa6a600fbbef2c', 'f195cae2cfdaf6df17baceab64e4ca2d', 200, 1, false, '\x03a10ccfce8e85ac', 49, '\x47848f54123d30a31a89669c198f9ba463727e8588e34921666034ff990ff3f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 242, '2026-12-28T13:14:59.811948Z', '6ec3e87e4cf524d8', 'legal_read', '\x2b62d966f0341c1e12b3a53b298156327cc1d7961cbb17a9a9b744e77701262d', '\x014ca815da388a34dba98aabf8c3a914142028a8460c2d61762028bddca8adc7b4213834ccd9d9bf0135012f75fa7cfe8bb0c7c788f1dae4b41a605c56d1d6f18c', 'bd62e68f00d515b5e5000939a3081deb', 200, 1, false, '\x03a10ccfce8e85ac', 50, '\xc6a19fe7008c6a8e5f062dd2c29365a795cb974eb2bbea691d1b7c23fadcc895', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 244, '2026-12-28T13:14:59.827272Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc352f8c84d46cfe5ba64834c986802e0f048ac69f5fab6a12d78fc9b58a2effe', '\x018c87656d174090f00fff83baea090a6cbf624db8d7cfac88c583fc14c829b4a970f29871a86bc1ea0ab762299aea66ebf63d1cdd3ddaf23abe46517ef5907ae5', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 51, '\x03b7883a515c7d49c896363b825dfdebbf209b42a8b1af8e13a86dcb50b6595b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 246, '2026-12-28T13:14:59.836705Z', '6ec3e87e4cf524d8', 'legal_read', '\xc352f8c84d46cfe5ba64834c986802e0f048ac69f5fab6a12d78fc9b58a2effe', '\x01c80d68e33f202877db6fba05899e2978ebf7821e4c55ee80a4489164c2000a21ac1da32b4b87da255c8032679137ee5bf293d12f9225212448d1dc641c641db9', '427fb2a8c8761bec4a79d56289a3a01c', 200, 1, false, '\x03a10ccfce8e85ac', 52, '\x93e45201c787ba3fc2419fa7b8e1f135e7e98d0a81c6b3782d573a13c3776291', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 248, '2026-12-28T13:14:59.846929Z', '6ec3e87e4cf524d8', 'legal_versions', '\xc9444549c8eae3655a4e7a6d7e82be44f9023f47978e5f9e9b50ebfd2a57b894', '\x018cc0ecd9bab97580741ac603d9416625bc23104bc19a96ff0c57013e5ed7c53929723b5625f478fdeaa5ffadb4e61aed8eef186d153cee2e9d58b730cb24c307', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 53, '\x8958fbc87d5101d706d48aabd544d45b8896fc5816b8c52cb97760ecc6b462a5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 250, '2026-12-28T13:14:59.854455Z', '6ec3e87e4cf524d8', 'legal_read', '\xc9444549c8eae3655a4e7a6d7e82be44f9023f47978e5f9e9b50ebfd2a57b894', '\x01575111ecfbe5f3fbb248163b5508cfb67586150ecad62611cf4c651f5ecea46baaddf85f25e3e2fbd94618c16549c3902a1375b63b2ca56fc6d3e07b7fb034c6', '8f747bb1db153d13127fcbe23ae75379', 200, 1, false, '\x03a10ccfce8e85ac', 54, '\xe9888e83f77eeb3c132edbb34dda69ba80b36e460e8082123878d9097192effd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 252, '2026-12-28T13:14:59.864107Z', '6ec3e87e4cf524d8', 'legal_versions', '\x5be60456af8888b4ee3429ce30c1f37085ed5a2135a9ecf8b4deb50adad777da', '\x015a400e3152fc9f8f00aa73eff30eb68f01ec2b0266b461412a72de2de58d7a41cc9398d896eb8f8caace2e05e85126001a66f85573b319e82721df9a4ab16f22', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 55, '\xd44b9abc1c0fd4ad915464ed6b88c58c2789f4f3a705ac3e44ad8e879ae9ee95', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 254, '2026-12-28T13:14:59.871379Z', '6ec3e87e4cf524d8', 'legal_read', '\x5be60456af8888b4ee3429ce30c1f37085ed5a2135a9ecf8b4deb50adad777da', '\x01e8f1c3f231ea87018f929d3b6af7aec7373a981a0bf21fcc695585d5e7f24d2f5ad046d9ba490fa115e85ef15f5695f787fb942d14bbeaeaabdaa69f502b8af0', 'd37ddff07fe8dcf9efb60f56d0438a8c', 200, 1, false, '\x03a10ccfce8e85ac', 56, '\x88cc3a539c6c27d39815c5c13231ee6ff7b018142bf27f74999c454f3e355b94', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 256, '2026-12-28T13:14:59.88175Z', '6ec3e87e4cf524d8', 'legal_versions', '\x7e2a67b9542f0db2cf34c9d50ec3abe17a43613126375f1fcbff5f089b40105c', '\x016baacc9224eadbb40f01882de0b81265561c0e4ae365e529858463bc571c762085cf762e5112bd45ddd1f2cfc8770e3d42ead6a9c1b4e7e57ee9f9f12cf93057', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 57, '\x53c79e03c62de0d51341694372cc2e524b82a911d533b447a98402e85267695d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 258, '2026-12-28T13:14:59.889053Z', '6ec3e87e4cf524d8', 'legal_read', '\x7e2a67b9542f0db2cf34c9d50ec3abe17a43613126375f1fcbff5f089b40105c', '\x01b3b1dfc320f7d8146224e23f2618017f6717d7f9a6263cef531bb4ac67b6422d3b5add14e77ad36a8f00f98306706523e49979a2fa461e60fd9040237978a2be', 'f4c395ba994777c16216413cfccd9993', 200, 1, false, '\x03a10ccfce8e85ac', 58, '\xd7a0452578b49c51cae6782f8d3b06cfdbad297a5c21d793f0163aab268728d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 260, '2026-12-28T13:14:59.898357Z', '6ec3e87e4cf524d8', 'legal_versions', '\x87e2af33a052d11c638a43091e88958f73de6b83f825320ff51a4631815e2b34', '\x01a284fc4d3dffbcfb107de40e6582b25c6c7fa08be2144f23445227de2ed4806168d21b7742159e1fb9a91fafb3956b1bda269e8cb8c60d6906365dc38a9b172b', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 59, '\xabdc88b6e2f685ea3d3bcdc737a7d636cec27efb65f5cc8570eae506c78114ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 262, '2026-12-28T13:14:59.906672Z', '6ec3e87e4cf524d8', 'legal_read', '\x87e2af33a052d11c638a43091e88958f73de6b83f825320ff51a4631815e2b34', '\x014b1b9e69ea7261d24d33663ee4fa68703b71b5238576cea6afc7e3f1874db494acd38af9fde06bb446b714b85585fbe5a6be2720b2dcd4b16d09205ef3ae63cf', '6e5015fcbf031376db03270cc1c15588', 200, 1, false, '\x03a10ccfce8e85ac', 60, '\xc6f431edd3163e48cdd2d90971499f54dfae1f2f28c66961ecb2b4bd74a9412f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 264, '2026-12-28T13:14:59.916597Z', '6ec3e87e4cf524d8', 'legal_versions', '\x368c409a6720618adbb85bbc8e749f6530e9341adbc52f1fc2fc4a7fea15a40a', '\x0139046d5a227f46708e4cccacfeeef6d33d1bec369cc0c3ead8cb796b892fdf0d20c11058715c8995576a93939ab29e64dcc9d3ef1e97749efb90fb20c32bfcf9', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 61, '\x193641423fee7e1fa9c3304d9aea221503565e4d0c776a77cbb52740f2e641ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 266, '2026-12-28T13:14:59.925016Z', '6ec3e87e4cf524d8', 'legal_read', '\x368c409a6720618adbb85bbc8e749f6530e9341adbc52f1fc2fc4a7fea15a40a', '\x0199060bbb59e46ab23b5029aec1dd6183cd5c4f6e6a45b88070d45ec8c3a570d51e9580f804bfe6089dbfd6bb13f7e8daa9f5d1bf8230d4e62010fb0632accdbb', '54528c6781e16cb8e47859583038ea7d', 200, 1, false, '\x03a10ccfce8e85ac', 62, '\x252c48431111c79fc87e31b859cb12bcd3f794989fbb9ccee9d68277b68cbda9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 268, '2026-12-28T13:14:59.935439Z', '6ec3e87e4cf524d8', 'legal_versions', '\x4e3b9845e5f404575e06bb872a9ef3b47e855a4659ea7e2ab03ae788c76e0704', '\x013f9df089eb33a2dadc503a4b81298db4cc8ead206100a22c0bc017ee7268869403cb135594fe2b02ec2484b7470adc46562735cd9c97db91cdc59a5c965d3851', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 63, '\x518f15fec7040e2067ae1b77d495c13fded75279cc5d26f77d3558d160ab1f93', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 270, '2026-12-28T13:14:59.943848Z', '6ec3e87e4cf524d8', 'legal_read', '\x4e3b9845e5f404575e06bb872a9ef3b47e855a4659ea7e2ab03ae788c76e0704', '\x01653666fe59f5146571f208a3078a85c182e5d2a0fa3a4b33471df7f5acaea2754e7970183915be65ec464cfd20c01c56f471ef967e4e1e2c8844d2f917c53265', 'd481065379ad622b7b092ca75d1e7c3c', 200, 1, false, '\x03a10ccfce8e85ac', 64, '\xeb1213352cc41004e47d68cfd4481fc417f25bc28df827acb9e7b8d16d5360a8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 272, '2026-12-28T13:14:59.9548Z', '6ec3e87e4cf524d8', 'legal_versions', '\xb5b382e6ff9ac23253d91b43f6b08a3663a3bb8170f68bad7ce334d183a31a12', '\x01ff4321f53b17ef5949e313b0cc73951839a47d5002963ce0d88eb6a5d7a44233ddf69a8770d90c86a77740eb58627a19c46d9d456a52418940057542725b7d55', NULL, 200, 1, false, '\x03a10ccfce8e85ac', 65, '\x9970a1a69fb755ac22943f5104369f2c5df89d701eb2422844af2b9858a1a6a4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 274, '2026-12-28T13:14:59.965831Z', '6ec3e87e4cf524d8', 'legal_read', '\xb5b382e6ff9ac23253d91b43f6b08a3663a3bb8170f68bad7ce334d183a31a12', '\x01427f343e25fa9047540fca363332c5cbab0947f16b741d51e512b2efeaf6377dac61984d3e4ea8617e69f6bf5506d1d5c9de27c8df15fe19d00b977ec5c565ba', '8ced4ba7daa1df6c20e6f5194c0249c5', 200, 1, false, '\x03a10ccfce8e85ac', 66, '\x52551c419b46e70a08f8f4e5e19ec4abe7e05230fafbac64ce8ab974e8b53ac3', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xd01862144eebd6c7', 1, '\x017e7e923fd565eb9f3ba6cf279f0206a72ccdb7bbba742a9947fdd2e92379fbf867c8ee07f53ae517b902cb649828e76f60170a725aed03216f80ab86');
INSERT INTO vcon.audit_key VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x03a10ccfce8e85ac', 1, '\x01a029ca08f21bcf1bd49fdcb15bacd74908fedb8f996f3c40abe8a08e93a2310a49db6ee64593af36294d4d9a6bc388835799cce679c613444374e904');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x982e834cf8a9beea', 128);
INSERT INTO vcon.key_use VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xdb7fbe211a9465db', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', 2, 1798463698237877000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', 4, 1798463698438836000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x5b8cce314ac299cd', 2, 1798463681413743000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xdeda9ab169c27f101207a4d0cfd641e7', '\x0d18750c9d1e91d1bdb350e9246d9b89', '\x015d876f5e4e8491963c8d75d46994822dee28f4cb62b6b856456c12db975cde3f5ec8', 1798463691665870779);
INSERT INTO vcon.membership VALUES ('\x08375aab0803eb751a0720dc2a273ba0', '\x560f4d1fcb30f28186bdadc8046cff58', '\x012aefb4af114c0d0d5c849ac0c9b74d85ba9b997fc5488b9c4b974163c6672da2c10b28', 1798463692644986302);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xd755be5b5b6f2f1395b34315a932a6a2', '2026-12-28', 12, 12, 7401, 1798463698041454203, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xc850364ad195f673b1d6433e6b0f96b8', '2026-12-28', 10, 10, 6237, 1798463698272976216, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x6627bdd5b900272e', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-28 13:14:40.202796+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-28 13:14:40.257863+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-28 13:14:40.267134+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-28 13:14:40.267774+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-28 13:14:40.272154+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-28 13:14:40.276553+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-28 13:14:40.277268+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-28 13:14:40.282751+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-28 13:14:40.285657+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-28 13:14:40.286209+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-28 13:14:40.287417+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-28 13:14:40.292077+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-28 13:14:40.298999+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-28 13:14:40.302071+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-28 13:14:40.305157+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-28 13:14:40.312605+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-28 13:14:40.314771+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-28 13:14:40.319567+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-28 13:14:40.346316+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-28 13:14:40.347121+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-28 13:14:40.347667+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-28 13:14:40.349986+00');
INSERT INTO vcon.schema_version VALUES (23, '2026-12-28 13:14:40.350878+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'e25ad345fe79438d82b7ac8be193bfc8');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xe1eb0aeea92e8d4b31282acdf21e41e0f5a318f3f97e2670d90de2ec68ec22a7', '\x014e4a7997bb8d29ed6f20df29a46538aa7a72d77408c9088a91fb3b388b2c24b89bf63528', NULL, NULL, 1798463681432616000, '\x982e834cf8a9beea', '\x0144b8b35de8dff7f88a2d151d48b6fdd68654f5ff16ba80bc8158025771f03849fcf7f58797ee6c051f3984aae4d78c83ec29ce87ee578c5de56c550c', NULL, 1798463681432616000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x7243bafcc14e08c951385d4f2ea9779110f94eed239d720b0f81a9ba6ef34e27', '\x01d8cd85f7de47456b9ab8bb67ee4b866e45ecc0d2ee129f68b874e7d89e53c680f933974f', '\x0176d028b8e91e85adf9f43c583228532735ca26690038234ecb8fd640b174', NULL, 1798463684686749000, '\xdb7fbe211a9465db', '\x0150dc6b763e0f1cd3bacfb4d63efe795584163a290949dc624234702474117e0bd218239f10a5c3cb539e7d26c00bca2429a22d364bdb5115bb66530a', NULL, 1798463684686749000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x3f62e4270700db6d');
INSERT INTO vcon.tenant_catalog VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xc2e9c5d39edaa592');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', false);
INSERT INTO vcon.tenant_lock VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x27c5debaa5b9b0bdc525bc3641f41cdf80b785aa32ce5e16fab54b3fb51f0954', '\x01905f168808542f2acf856207306a957c6724b5a6a21be2a44d2bfd0b8619f86e05c6827135a857c7db26c68a', 1798463694680614000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xdeda9ab169c27f101207a4d0cfd641e7', '\x013bf0f850a51ff060fadd3018e5bf7e5683446ebe2a44df63ecf6f15516885a0b5abaf199931a013846a8', NULL, NULL, 1798463689715194693, NULL);
INSERT INTO vcon.user_account VALUES ('\x08375aab0803eb751a0720dc2a273ba0', '\x01310771bab38508b1b05841bbcf8fc90776f347d595e13d3d8617959673dd6ec7868ec5922e0a3f2b81143a', '\x2d2802d7428259b3aa811282d516de0fcc847e90ff1c29bd0598be2641a50650', '\x01ca9e7b02eafea51ea3404dca693d065cfc20852c6d01ebe84924c0be3a7d79663ce89b3b3704a7db12b0b86e6dce7566065839d44fb0a0ffc231098404e936', 1798463690703769594, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x9ababaa9b575bfe01fb5b8f45c4caab199112894cd6df1e5ec9a0c05af8d9611', '\x018b7df192b7175cf213b17a4dda4a3f9de3f3f3d5508cf9b439565e6071a18c7ea8b130a0b05ca62ee8f6759a', '\x2eb1a9a235631cd37c3ba9452043839a', NULL, 0, 1798463694303293000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xb4e30e5f6228552eff505399888e6bca3b6c62097631242e01ec830b9e32332d', '\x01c7b4ca1a64ed73c9d476338ec0b483976422fd23fa3be7154b92af120241df7f599a5842bd4ca2da5fb3c463', '\x1f6783b7c23c65a0bee4344c83c44438', NULL, 0, 1798463694323124000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x06ba424e4ca5731ca3147bcedd0c5d3247b93a35f2747b1f143ce4e09e7e0c7a', '\x01a131cb542c5aeeb515b0cedeb8fcbc7634d305abf7e981f81323896d8b1ac70b488fad99be807a7db407c44c', '\x92ea36d060496a94ddd8908a0fcc0243', NULL, 0, 1798463694339421000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x795ef0cb8565084c844d082de59c752ed553d22c83c985a7c2f3660456adc882', '\x01cef9df94399308c19199e90859bb7cdaecedb0353c8ab6ecc8f7858967cb14185b92b615389547565c3724ce', '\xe40f84491debc52d5e14c397f363bb80', NULL, 0, 1798463694357788000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x10ee726a2588d66f0f0e49b1e27708bf65b93ee17b43673a69f63cbcc877dd43', '\x010b36b41336e6a341330c367cccf8b7a2448ba25cf2ed0160f81da97095032b7660d6a9eee2163366e623d191', '\xfd6297ed284cb2bc568b9328c1d50475', NULL, 0, 1798463694180300000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xc6c374f0a60337d1f9921bb10b0a8bf1bb14daa62ee6633bb26a80eb2b267051', '\x01a58382041794b4fcc802e53d0e6e931866f37b5459f888b285843b786eb0db38a9ceccf9ccc21135c3064f90', '\x7a8853a872db8efb5db44cc906307fce', NULL, 0, 1798463694200644000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xc4a702c57d03776fa61035d55285c6f61a4de1a65d7f36d90a0a0ebdaba78961', '\x011318f296dba83e277507d9cb34b58dbaa0615a4926ca69738ed9ff0ed2dcd041f61a7771a635500c66ba7f1b', NULL, 1798463694413819559, 0, 1798463694220657000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xbca9a860f6cefe4d7c49983b3afc867071dd1df769638571d75ff8f441d1b0be', '\x01d0474907252a0ec521c95d9c15dd33ecc975913925569b3eafe3774aa7fd6dc99ee73bad80a6bbb4030e8f15', NULL, 1798463694430198323, 0, 1798463694240183000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x07b69178aa65ca0e186a89f9c5f23a34a1e08ddacfcff9f59d699a57535acf8e', '\x0190d4faab45e6d6e5f71a980739d22328646cb8a1a57e382ce85d71d5ef3c6e9f68346f3c4b67fbfd60d59d10', '\xb1ebd0323a26561c89686cb56f77e256', NULL, 0, 1798463699437099000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x79dc144de80ef53e1e2c9fad7ba434c18744fbd47aceb1b584a6a70c0761b895', '\x01a11ec07abcc8eeca74b8d58bee4dd1e9038265f6b6b35a2ee70b828438fdcc7a0a621ec545e92c8620f992fc', NULL, 1798463694451041625, 1, 1798463694257630000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x246b2377f052cf313a4a2e6b899e09484789a6a096969177f6d3005d43bca8cc', '\x01c5965a609e40035d8618f152b4c71cf3750bdeef96171b613522c014856ee328b0b3742472006f1681f407ea', '\x0ed5e947114a49fa725f92b32669d024', NULL, 1, 1798463694283435000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x1a29b5287137e93fcabe031a576bc59184068bcae45d0625863bb0907a79b040', '\x01bdc15b7ff87b7d71d2a6e5d4c09f0836ac79867a9183a66c044b14de05d320ff81562d10f1cd5ffc0f93e782', NULL, 1798463694726007869, 1, 1798463694515928000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xf85427ca0a1e693a3929277a52c77df2b7d41370fe5daf9362e431abf3d6e7d7', '\x01798d37a94e6fef7a8c11cb5a0be72356b546a5618c1ff471935c2e65042070af1a9fe1ddbd5afaf97410ee31', '\x427fb2a8c8761bec4a79d56289a3a01c', NULL, 0, 1798463694558343000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xbd93b50e6be5f0231dee0306c629f51fe9d2ac313fb5af2728ed0b94693a9574', '\x016eec2f31c3ecdc55749e96c6d0ee5899cff3dfab9d2fd6f87dc4e6f40c7d77d97b10c6111190c6eb1b959279', '\x8f747bb1db153d13127fcbe23ae75379', NULL, 0, 1798463694574878000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x1207786b6446af52d6d00f3c239ed90057083e3935fbdce4e014b7ea15d291dc', '\x019e958f61cdbf9100f54bf5549d9cd49466d4889f7e5cc6458d20b64a9d37bcd2cd4309c744e0ce838793d318', '\xd37ddff07fe8dcf9efb60f56d0438a8c', NULL, 0, 1798463694593879000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xeecf4012b018edcb911f503fd1a0149ace736eebad18eea2f8da33466e190c25', '\x01ab480a98efea26a63e0c46fe07054a7b57f7c11d2daa7039b58e501f5f7cb725d4ff0e69c9f92912fb3c2564', '\xf4c395ba994777c16216413cfccd9993', NULL, 0, 1798463694610861000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xc38cc8a8a983f8c00f795bc8470e19aaf2bf8716f90830490ee9f6b47a98ee9f', '\x01e51aad491c5bc49fa6821f3c0a479850b3e941ed1f4fa7cf12f753ab367f36893a24cf42c3e546c2160f72ff', '\x6e5015fcbf031376db03270cc1c15588', NULL, 0, 1798463694629572000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xcff6125a7162e9ca5c1f7c30830ac0b2195c17980b75b297bc55b1281817144b', '\x013ce6e93cc7610bc198f0e7b0f8f9e6aa5e61c06db886099f026dc01d22dbcb83cf1c25c6598385edaaf67f68', '\x54528c6781e16cb8e47859583038ea7d', NULL, 0, 1798463694647235000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x82bf97ef4e1e749b50611d82f810abe096d41579286049a06398dcea17a1b4a9', '\x0167bdd582e5d117e52959f344437d1faa42399f0c26862116388c07f7988df514dbf7ad3c761aee7b613f53bf', '\x18ab72fb90e71439dfe05b4d68bd9dc9', NULL, 0, 1798463694477773000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xba72326657a7a410cc227b493754dc5ab41aeef14daf2d0a395e69d65cb740e1', '\x019ef083cdd0d87ab322c99d41c46eae4e7be6f82c4e528a77945311291c67197f1b1ba149ffc5c5f483ad21c6', '\xe4ed6787e9b4973cb4467a65d8076f03', NULL, 0, 1798463699453094000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xf5db3a8e23f1875191e9085847a60ff51ca8f126a9dae28b677a775aeccee62c', '\x0109a0e52e84d4ea733d201dc53ca059707675135def5070c8a5b70822e1cb6417fa782a6ebcd27526f94f9552', '\xbd62e68f00d515b5e5000939a3081deb', NULL, 1, 1798463694540490000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x0e108c6b9b928ae97572a4af2d9b30d7f6fafde411d6b1e978331d206730028f', '\x011b84d15f26da6751bd9b0d030028fc8ae8352bcef6a9481f170e394eccb8dea78b0912ae268bb7bf9a6f2461', '\xd481065379ad622b7b092ca75d1e7c3c', NULL, 0, 1798463699468067000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x151972af653a1c74035f1cb7987dca800a25bb5607d2c230e468b161eb68bd70', '\x0145dde226b9b42b7891e983daa3522781d8a335488c995db62d311b5e369de04a4038efd7c3043649e5646f4b', '\x8ced4ba7daa1df6c20e6f5194c0249c5', NULL, 0, 1798463699484188000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x0c4d260f1b2512107cfcaa88c98d5edb', '\x1a29b5287137e93fcabe031a576bc59184068bcae45d0625863bb0907a79b040', '\x0157f67d60d672630a4d39a68d8e37a554844763088bd791c22cbb36d2932205d1e54f2b59', '\x013398cce24f350f090596f7fa6971ed39755d3457aae3a71c4aa15a8dc9', '\x0160a588eeca1e7e602516d38e65a1b6354e73b6dc352bc91c0be1d95c32059a3a91b89827', 1798463694515928000, 1798463694726007869, '\xdb7fbe211a9465db', '\x017a6ba6e9180f5b71061e9f792e5cdb0081c1d5516de1f80bec37dea7017b14253ea15fbf4137239534ad4c9d992c6e7b94fad8b97c54ea0e4395dc82', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xf195cae2cfdaf6df17baceab64e4ca2d', '\xf5db3a8e23f1875191e9085847a60ff51ca8f126a9dae28b677a775aeccee62c', '\x018c0ecfb195510f184417871ea52ab98c4e27f66a17c62dc994d3bb67562e2f2b94866f01', '\x014e7b8f5ce4e688283f66619f5a3367f05f081107f4a23c2d430e5eabcb', '\x01d4de5478016f13dcc4588553cc691a9fc9c3db8fab1885dd704d7bbdac7318036b5d8789', 1798463694540490000, 1798463694762081000, '\xdb7fbe211a9465db', '\x0119d8058dddbb27f70a78442c0826f1cba0763c88b84a3aec732d9e39a12d276e4915ece20331fa780f50671948aad0a575c7644ac6ac8911d86e31a8', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x427fb2a8c8761bec4a79d56289a3a01c', '\xf85427ca0a1e693a3929277a52c77df2b7d41370fe5daf9362e431abf3d6e7d7', '\x01a0ba9689b73d39241c29dc2af6ea8473c68fcbf856e272ffa14999f4fc4fdb8bbfb9ba02', '\x01c1a6faea2aea4d5cae575f239bfe6bf7767228a52b3d562d1e9c1eac25', '\x016156dc77003e4cee762a206d53cbba07eb3e7a9e0fa292066530b684964ac433110cdc2c', 1798463694558343000, NULL, '\xdb7fbe211a9465db', '\x01c9e5dbe00f9077454a340f0caf616db8a4e57c9ad5e5eeaae306f49eaf3cc172698fa19e340cdfb01ea586d313245589cd25c0a138bef9fa6da4a356', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x8f747bb1db153d13127fcbe23ae75379', '\xbd93b50e6be5f0231dee0306c629f51fe9d2ac313fb5af2728ed0b94693a9574', '\x012f4737985daa2d790d0ca6678d164cb14ce6cefc45d308f72265ee894184ea457091d13f', '\x01e747f9778054e4f8365814fba64820226e00d9922add8bb6899506f60f', '\x017246a63a8f111599f6bfb36291a6ab0840802b3c3be82b31ebddddd4a8886574656fff75', 1798463694574878000, NULL, '\xdb7fbe211a9465db', '\x01ab7a125c552568bdd3d4cdb79193847c3d887f7f3aafa9122a8f880c0027c8595a7ab48c8698ea39652cb8563122b1a774159eacfd1941d035c30287', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xd37ddff07fe8dcf9efb60f56d0438a8c', '\x1207786b6446af52d6d00f3c239ed90057083e3935fbdce4e014b7ea15d291dc', '\x01b92a6c947762f37682506744d0f65d3e38f7b52a8ff73411d4a125777a49b189ea470c13', '\x01f8e7c5828eafb38252cde944e6aa67c86b8c2aec569dfc6a9c8431f57e', '\x010eca4536ef771e107dffaea20b082836e088723492214c3cd75e76880c17c15c250ec41c', 1798463694593879000, NULL, '\xdb7fbe211a9465db', '\x0157642c4415c2d8cd4e16fb87b44f3f82106ee2d347f2fb327bdb656ee4ae8618f689196a97077389b0011425c4f4ccdd4d58c8b1fd87306d27d5bb05', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xd3a114f702f924e2299b43eb0d90a16e', '\x10ee726a2588d66f0f0e49b1e27708bf65b93ee17b43673a69f63cbcc877dd43', '\x0119f0c46639360d64643f3b7a703e15f899ba3988ed3a1286def8926a06b93e012dfdb999', '\x010f733af238abeb2f86711ad4e269fbabd2ca16b04112d1b25aa10084bf', '\x01d4db4a6877e7a89e1c4f7b29b9726d50f9fcd1478ce8416b855f322b8814cbb242e2dc02', 1798463694180300000, 1798463694377959000, '\x982e834cf8a9beea', '\x01c61c5ec15c54b30ccfbaf3def459ebebf10977aedcec431222b57227f84c06d377a0ef6e90b540d16d179b13e98dd118b0bedffea6a015cb76a1a627', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x477efe6635f1796172787f55ee446224', '\xc6c374f0a60337d1f9921bb10b0a8bf1bb14daa62ee6633bb26a80eb2b267051', '\x01e6473a21e63873f89feedde1addbd40de55549755cf46b4266edaf2e20c945535efb4783', '\x017e0c8e9846c5e300255860a934f3782fc3d348e4e8512dece81628def2', '\x0176cc375731281be8bf65e0874a57648cb8f9abc0da160abe733e77e0245481347b3bf3fd', 1798463694200644000, 1798463694402817000, '\x982e834cf8a9beea', '\x015138d157e51b1aa2cf240ea697bbc098b49fca827ceb8c3e4008263784b9b6e353bfaa1696f322bdc8c861b99a8522f27eddbbfbb74015abecf8d8e5', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x91d1199fd7459e0f25bd9672301df46b', '\xc4a702c57d03776fa61035d55285c6f61a4de1a65d7f36d90a0a0ebdaba78961', '\x01c4a438b426a96846dae5f4dda222f1cb5ecf9fc3452900946dc563c23bfe63128416f7c0', '\x01a57bcc2d9acecbb741d99a240da16d7354af941436ed4280702d76bc44', '\x0163be04c899e8bc0e88ce235d57725962395fa67e06f2bd17bb322e3951dc5c84fdc66501', 1798463694220657000, 1798463694413819559, '\x982e834cf8a9beea', '\x014bbba30130926ca871599f9de4f8314096db6a0f659da3a712b3fdbf82eaef63f1af586075c415baa7737ffd81b186727246dc26b95dccac7487ce53', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x06678defe75fba00a624c9787a519252', '\xbca9a860f6cefe4d7c49983b3afc867071dd1df769638571d75ff8f441d1b0be', '\x0155b5e6430491ab41af6414a552ae22cd9939ecb8aa3d137f1603eaa3840aaae00fb7c642', '\x0120d0d1b438dbcfad299faf828c6bef96a3818925503f31aef556665f7c', '\x016129ab2c0ef6f341f81c381124b079dd617e1bcc71131ab2b13db66ee6ba75e79c055dfe', 1798463694240183000, 1798463694430198323, '\x982e834cf8a9beea', '\x0169143c2e262150015d5975c91a9466661c8f5109c31be98ae530f94cac1b5b392a5f6c5d9ae1d185295b85a81677916b9bcb4760d6b420169ec2f90c', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xf4c395ba994777c16216413cfccd9993', '\xeecf4012b018edcb911f503fd1a0149ace736eebad18eea2f8da33466e190c25', '\x014dba91f86d8d9dc5341e91efbe5b8dd7f5ca6b64c50d262d4c7a9a3713ad0f7f383b5356', '\x01f048d1a669dd84bc8c1eb378e18677f858f4506ad674b286218a708391', '\x01460d838bef71986cd5513ce971da136278f7ce9c69ba47648fcf622f12b60afcd7b88676', 1798463694610861000, NULL, '\xdb7fbe211a9465db', '\x01ee9eaf046b4a32acea4fe24cb40492385fe41d1dd37d5ed33636d6cdaa68830fe0a2cc6bcfd3959aa10e99375222772465ec6e43f2ef97de958e8de1', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x6e5015fcbf031376db03270cc1c15588', '\xc38cc8a8a983f8c00f795bc8470e19aaf2bf8716f90830490ee9f6b47a98ee9f', '\x01b32c6b9457754efa8c06c7ccb531fec77e33ccbe7bdcf4cc830d72c1cda7919da8d60189', '\x014f6aa4558a70c8435f53d17f845e4cbe8d0ae182517996b75f2c7c0cd6', '\x01dccd55349523a40f3fd232b5ad7d6278fb5789d62a0d5bd18601cef3852fabb832989fbe', 1798463694629572000, NULL, '\xdb7fbe211a9465db', '\x01c90bb291c13ec664ba06f189ebf16da83dd47f69dbd88de2197c502c1dc797c8de3f769e3cc2a0dfcaf2827600d11656056537ff860fb962d57af2d4', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x54528c6781e16cb8e47859583038ea7d', '\xcff6125a7162e9ca5c1f7c30830ac0b2195c17980b75b297bc55b1281817144b', '\x01b87640aae57dd87e2882e667a66d4a68de469e34330ea63f59a1f0417ad06d15eac3cf2a', '\x01aee50744ca59d198bdfbee17d67eae118ab119af06129bd200df1d28b3', '\x01276912f73e1200f1b40ec17546a675652fe452acc9c737e466872027e4bb98128ccc002d', 1798463694647235000, NULL, '\xdb7fbe211a9465db', '\x019eaacd46974f7545501318056611bb9e27169741762c2fdc4e3e50f2c0d9252032540671ce45fd21e470563de59b87fda679b88e450d27f2880a19dc', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x18ab72fb90e71439dfe05b4d68bd9dc9', '\x82bf97ef4e1e749b50611d82f810abe096d41579286049a06398dcea17a1b4a9', '\x01864dd8bbd10ac3a8a1f859fa3f09bf6e8529b3ee502cb44ad09c598bacc4bed536cb52e4', '\x01a350ed15b66c2473874df1f3ec70ea829c227be47531c66f1a4db99f13', '\x01e4bfc31cf6baa00812fa2fcdc5e4b9bf96ac0c4a316dec6d88e0679ab371d29646ce963c', 1798463694666849000, NULL, '\xdb7fbe211a9465db', '\x014249b1a0f31b309e65f30c3a9d82873e585e3de6a590b264e9d9f685d805ea689efd91a761204961d1bdbe96bd907eaabc4683549cfc6d5287e4e497', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xbd62e68f00d515b5e5000939a3081deb', '\xf5db3a8e23f1875191e9085847a60ff51ca8f126a9dae28b677a775aeccee62c', '\x01c521fa49982737842b875872e8f9ede1994871358ab1dd68b51b11951d720574e8082664', '\x01b0f65f884fb4ca95a13910a29079be50e24446981ee3cb90618e49ab8a', '\x01e5eee44bb56b0173276bcaad8d24b3bdafdbcef1a0bcd1c9b2557485a7ca99c05eb3843d', 1798463694762081000, NULL, '\xdb7fbe211a9465db', '\x01781f3609ab8dc836e3369c11f8ddab3afbf3841b5b33eef47afae095345059a73f609a30ca8e25ad427cef05d29b5f1415d0dc3ee8f9ed8dc5b6697f', '\xc850364ad195f673b1d6433e6b0f96b8', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x2f9beb18ac7c68b5eb33e29b8ee494d6', '\x79dc144de80ef53e1e2c9fad7ba434c18744fbd47aceb1b584a6a70c0761b895', '\x016716b9da2b133a6a48af315791e102f30fa068657a5cd0ce3d94caedf034602a43532191', '\x019a665a982d0423037e9cebc7eb2e34a1c8e55902eb4dff8c3639aec2f3', '\x01f03743ea0c3da5461efd178599ed48ba958f471863b962d5f4f359c22d9d70ea8438b75c', 1798463694257630000, 1798463694451041625, '\x982e834cf8a9beea', '\x01994e295e3e7071e3aca2b9d07d249ab91f8023a3748790ff6d34e24c48df414630d8aa94cec84799ddd3d8ae47b6cafdb758a3dc0aa8a38850612576', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x0ed5e947114a49fa725f92b32669d024', '\x246b2377f052cf313a4a2e6b899e09484789a6a096969177f6d3005d43bca8cc', '\x014df43c48be4a41d9313ae476b2a3061825c7a9b1798bce3ed7d78bb307a4ed3417a70b07', '\x01c799120eba1d5890f3d05896272467faf6979a0c35621e8303c6106333', '\x01d6eff35ac422e16b5d5c117908faf62c084895e610e6e449f642e66fb0f5cea6e1ea01cd', 1798463694283435000, NULL, '\x982e834cf8a9beea', '\x01dea82bb890317453d46ee7f64bb01f27df2ef7bf0fc61c3feee777ed086122a2a8cd387ae0abf01eefc7c8fbc879fcb097743302a41c693795312a9b', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x2eb1a9a235631cd37c3ba9452043839a', '\x9ababaa9b575bfe01fb5b8f45c4caab199112894cd6df1e5ec9a0c05af8d9611', '\x01ef77e79fee99b85e3e9b091c669ff56ca21467d13b86ba6258a57a8ce5db2e6868e127be', '\x01f0b13507530523c2289e24cdcc9b09a1f54442ff3e6be0cd5c4c0e47e9', '\x01f20ede8cd93a51153e36fa2f0eaee2b6296b6641edda3c300850e30cfdfc02975a9c6d01', 1798463694303293000, NULL, '\x982e834cf8a9beea', '\x0178ebf93f1aa2e6f928add70baa024cca8da28ea2979c5b50cc15a918d80c73955910d2a98c2029fd1379ef7ac6effbd74289065d2590f0ca67e43daa', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x1f6783b7c23c65a0bee4344c83c44438', '\xb4e30e5f6228552eff505399888e6bca3b6c62097631242e01ec830b9e32332d', '\x01f5b20834c816e485a931e462369b5fe5d5c7cf87b5f58effb3a2b351587f9ecd749ccf2a', '\x01dc1501650362ad723466e6359d434ba8d43209749495942ff48428336b', '\x018f41af34fa9d85a9aa097b3903906173e0bc8eca24d7e4cd9bb84feb4e5a6d0efca1bcfd', 1798463694323124000, NULL, '\x982e834cf8a9beea', '\x018203f42a578c0e0a1ed84e343795888fa4435ee09fea60276c4d0dc0d7f9d569e6665111f20aea7f7c46786d004e1ff24dba40c3ecf768740f32a300', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x92ea36d060496a94ddd8908a0fcc0243', '\x06ba424e4ca5731ca3147bcedd0c5d3247b93a35f2747b1f143ce4e09e7e0c7a', '\x0158bf4e9d0aff6129f06ac616d3c79cf7827dd238aa6b3dc6de56f286c42cfd689699393d', '\x019954ab397737dc22217e823c3d7f29f35b65cfae162e61df43bf5d6ec3', '\x01159cb5d5d392acc71d80b94effb7e72d165f93e05df3a74e77a2c6c90bd96185862ef16c', 1798463694339421000, NULL, '\x982e834cf8a9beea', '\x01db3cfdb22fa724a458bfb972317f50fc680f3b5c67cca74c3eb6424f235dc62c0cf419fceca8a420b7e7d291b1b999df83253edae5382ebd7aa40c07', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xe40f84491debc52d5e14c397f363bb80', '\x795ef0cb8565084c844d082de59c752ed553d22c83c985a7c2f3660456adc882', '\x0102c856ad79b0830850a8a4e573d5718371d1dd10147701c276236641b873011c27cdb82e', '\x01309c79a450e876446ec5b02d99ff8a38a7865813208c2a34d3f08c4536', '\x01fb5e6d97d9899394307eebfb137fcdb8ea7dda5a9f265f34fd92ff471a2a772d5fa7488c', 1798463694357788000, NULL, '\x982e834cf8a9beea', '\x014ef21996edd43e7bce35995b7c0af3316d703ab9d3e9f66e6ba3525f108a184f83de82b8d881a1d033a6f508311dcc9c28acb23f9c57c615bdc34327', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xfd6297ed284cb2bc568b9328c1d50475', '\x10ee726a2588d66f0f0e49b1e27708bf65b93ee17b43673a69f63cbcc877dd43', '\x0112fef1a9a403da2e7140ba5389ce65dea2194ad9047db59bbcc17c6cc95f29f90b4dca12', '\x014e3fe2e9333152175a63bd946b51443e1e17272de8fcbc6e9354efbdd1', '\x01d9ff5c14da9251da95bf4b948b3b5bd7283a4619d17d0389620a3a27cbc4eb5aa604f032', 1798463694377959000, NULL, '\x982e834cf8a9beea', '\x013ad5cd095ecaf4ef14c79a9b9be78be62ec0c7ee2ec93843b63917b74b6809727e473a2db3857b376b362d0ddd14ecc1630f36b0f95386746e4c662b', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\x7a8853a872db8efb5db44cc906307fce', '\xc6c374f0a60337d1f9921bb10b0a8bf1bb14daa62ee6633bb26a80eb2b267051', '\x016135a07e31246bbaee0841b9372f569fa383c08291bdd6fe27f8e37c2137b84cff1070ac', '\x01df0172d2903edcf8c0babe85bde5e6326cbe2d6e29605ec223373754ed', '\x0171a2686dff14906c2e9acf52b61a9a738ac397af1cfc322f1f3b29fdd29dcbbe5f595a79', 1798463694402817000, NULL, '\x982e834cf8a9beea', '\x0109a06dad0ffc52d16110588ec266e9e76c7eddd5f92f75b1ecd76eacf3320e47e3fdad6f00512fa977a237350f21f00c755639704e6838fbce8e5f65', '\xd755be5b5b6f2f1395b34315a932a6a2', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xb1ebd0323a26561c89686cb56f77e256', '\x07b69178aa65ca0e186a89f9c5f23a34a1e08ddacfcff9f59d699a57535acf8e', '\x01907d77162683e1210d16e4ef3bcaedbe84e54909333e2525ccfc576bae69640ce65a2040', '\x01cb41c4be34a083d71de3df0e12a68eeb7038599d2816354f862c6e8215', '\x01971ecdc74748eb3beb66a9e026895db3451fb2ef97bf7f4fb351ac0af4f60853146555dc', 1798463699437099000, NULL, '\x982e834cf8a9beea', '\x01f254ac368fbfadca84471c3a4a3fec681c21191841810529ad582bcbc74ec50b701b830960326ef20b0e28e825a063ebeade41e3dd14e08e9d589a44', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x0d18750c9d1e91d1bdb350e9246d9b89', '\xe4ed6787e9b4973cb4467a65d8076f03', '\xba72326657a7a410cc227b493754dc5ab41aeef14daf2d0a395e69d65cb740e1', '\x015dc913f804d414053b4eaa4a60a358d0a1424c0b6094f7525aa2ed8bf4a3648befbe9895', '\x01dd44e5dcc155c7aed84a2d8d606f14de2eff31a595f2045ae76d6888f6', '\x01882c8b49437b642507643337fb86f27f9cd0eae05e329dce3f16db8742678b398fb51079', 1798463699453094000, NULL, '\x982e834cf8a9beea', '\x016bc7de0a2ec313285a62351504796b0fe237f1321cd56aa5335348618e231d47819aa6abc7324bc0278e472eaa24719d6539eebf491857279df59b89', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\xd481065379ad622b7b092ca75d1e7c3c', '\x0e108c6b9b928ae97572a4af2d9b30d7f6fafde411d6b1e978331d206730028f', '\x01c6d97da7a54e15ee2fe815e0d79362f017a80abf4c06a60a45d8747a2e0652319e89a5c8', '\x0139a160f56b70f726aa7b7af9685dc8a5fd33194f38c5832fd88c6b7f94', '\x01c52ae7bff9368ef44ac913cb10c0a14ba94570369e42c94f056e8104e5466f53892e987f', 1798463699468067000, NULL, '\xdb7fbe211a9465db', '\x01a399e26e2ba761859615c599f90361ae9bf820bbc1d9b94283c19f7e79ce0b850d6cefdb32934f250d72ec89c6ce79af41b0299f6ee8059f5dfa0c23', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x560f4d1fcb30f28186bdadc8046cff58', '\x8ced4ba7daa1df6c20e6f5194c0249c5', '\x151972af653a1c74035f1cb7987dca800a25bb5607d2c230e468b161eb68bd70', '\x01efebaafe8c70323c27e76f830cd2e2c4bc854b23048a5ea1d052e9963474d5338268aff9', '\x01a95e5792b39be6607694b0bae5c801af93e4b4130fb642cd5accbab580', '\x01996ed822bee95d877a6d1953d0e49b17599036607598760eabf43d84423a53853302bd65', 1798463699484188000, NULL, '\xdb7fbe211a9465db', '\x0101c64c3f41f76f07cd781d73d8c9c38a6be4253a7ca66268e62fcae1425c474e5f762ad4d29ac3548da7d3da5528ece32248bf5e60d308ed62164f4b', NULL, NULL, NULL, 56);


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


