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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-23T02:10:09.604242Z', 'cli', 'tenant_create', '\x50da0d8bd5c7df4f97b550705a8e63ab353b6d34ed0a87cba8c2c070231f4a1c', '\x01e4c3e0e61ff5580d6bc62309aea162769929a3f2ba47bb8b8813f2710450697f8a4b2553a136b54882cc42a860030595560acbaaf9fcbb2f299a167d', NULL, 201, 1, false, '\x28c740420f52bb82', 0, '\xd11915ebf5d0dd72d25f5a3d24cb1811a3d01e5c0ebb2377bf3a77ad74286975', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-23T02:10:12.484571Z', 'cli', 'key_create', '\xe8f538155459b0d0f435a8abb325b0eac17fb6fd4f10b7595e25a19ec88e3a57', '\x01be98b512c1f2b5eb7b88a6bfe85b2b02867e7d33c33a103e6f2760a455917c68cb1246ad2af441df3ad813fe', NULL, 201, 1, false, '\x28c740420f52bb82', 1, '\x716cd0f153fbca18ffdcb5946c22fab7c17949be7a76f00fa1a717ac0e7a1122', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-23T02:10:15.393879Z', 'cli', 'key_create', '\x52b84672572662392ecb2566bbc652693e5eba017902f8d46f6bfd3dd3290e7a', '\x01d7e8b9984a980a7394e6fd7490ba02919938875488548d22b22240d520242eefc75789ea8b249a9bd34c7fb2', NULL, 201, 1, false, '\x28c740420f52bb82', 2, '\x089edad21322e1d61623c95da2ae159be2d21a540109aa41bb44711d5f221806', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-23T02:10:20.662027Z', 'cli', 'tenant_create', '\xb0170062303bf054b654ee97157fd889467a105d013d503d8b202800deac42eb', '\x01330c9f823647e7b0ff612ef4ee9a0feef512d2dcb5213d0b88927f991de519d0c3db7fdcbbf35031d8fc30ffce03392ae9be5cc78e89d1b18554f67f', NULL, 201, 1, false, '\x28c740420f52bb82', 3, '\xf4b1626d196e40d578dfc4f032e25d88f26c88b5e7ac23f3d3e863ffae065b39', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-23T02:10:25.376278Z', 'cli', 'key_create', '\x6dd39c442bf691b0a2c8b5d6387a3cc3d72b0bddde28d2d7f9af712d126f23a8', '\x0196a59af2900c69cda690cbc124ca14e4588cfac15f29991385437e6ac727b7318c81345467018553be58fb06', NULL, 201, 1, false, '\x28c740420f52bb82', 4, '\x655631bcc6e66c88629468ed28b8de313d278af2510faed38b8c3453b0d6b14b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-23T02:10:30.447764Z', 'cli', 'key_create', '\x389b5f8185a17646ef2a8eb90423a9b44a18de705970c1a64a5e8d99977f09b3', '\x01ce5de138e80565349e726dd9c8856232543e7fd94d9f67649778142357b9b7523327f7dba364f44cafd84ba3', NULL, 201, 1, false, '\x28c740420f52bb82', 5, '\x97386abde269ecb4d49d1ea12a36afe462dd1bf0693c5b3dfecf228a2401fcb2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-23T02:10:32.988097Z', 'cli', 'key_create', '\x698acfd1c0ba1a42731969be2bc208f0d26c33b8f9a46f0080b176408b68f6b8', '\x011ce43358bc52104d17bbd616801da768412c40921240db65b6425ccfa20e8827585e5f40939aed3fba87db3a', NULL, 201, 1, false, '\x28c740420f52bb82', 6, '\xbd5861eb0c1a7859aeee5d415d8010f3b6dcda2f8490f76b4846ba28004bd527', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-23T02:10:36.951017Z', 'cli', 'user_add', '\x94b690b16b88679285c9e2b6acc6d71bab825ba6c77c58dec784d7e607c07136', '\x01f34754e9f386f0cc00dd9fec3f26d5e26babb6e5d4994d1aa1aa201a7198e7a7698f2228feaaafe0a7e12962fecdb8d4df8157c8df99631582cac535', NULL, 201, 1, false, '\x28c740420f52bb82', 7, '\x1cb31ebb6434a80b1ea1f0194def591d71f82930ec3d35508d4ecfb36fb2d81a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-23T02:10:39.960331Z', 'cli', 'user_add', '\x4c6b4daf6995079ba52897369e5eb936dfb236e8248c81f06f4d25e10568b529', '\x01a475577ed462f2c5eddba92860ed848156845e06e5cc7058911639e0aab86ea459bcf913d93552d4e5860d73d3c3badc21a8f4c9ed43be9dcb83540f', NULL, 201, 1, false, '\x28c740420f52bb82', 8, '\x3383baefbee5e81db2f8e00cb7dcc79b486dd17eedab78c7349d2c31a9b11c11', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-23T02:10:42.717783Z', 'cli', 'membership_grant', '\xf0f543bd93e5df2f533d9f6188571934d392893de9ea21be2e3a78dc3e86750d', '\x0123b2c1774898546f7b5455b267d8dc033b726cf0e3860f50c88ab81c97220b05b8d20f818d18506da784ef4b50298bf1db33f4fda92998a0ee6ea90be21232e16fd9d7b2032e7dec18a9a7c227466795253e4ab118e6f353802c0048783ad2bdef6a19a4', NULL, 200, 1, false, '\x28c740420f52bb82', 9, '\x014657dc46e3aac2e711f8dd592ac9dd195e5971e4077edc8ab37b8dac84550a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-23T02:10:45.645024Z', 'cli', 'membership_grant', '\x3d3178eeca456b3022213a281ed21eae1be820473017ab59d224ccee01e441be', '\x017bab0a170331e1b9c51f766042149084ec131420a488a2b4dd68b2ecc6a46cdbe30029d8de05ead048c27ee72dbdb12e1ba355aa7478d84bb07169e6a83b643c6cbbd44e8836f9b188f7a8891a94c5a302332420a4a8761f286bddf8e0f886d2cbcb9fc384', NULL, 200, 1, false, '\x28c740420f52bb82', 10, '\x48729e04ea11e72b155819faa6c11105015c0d7099425130127f75b3d405e396', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-23T02:10:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x28c740420f52bb82', 11, '\x4a8e7f0d361ff8d6a9fc70779b3dda32c7d0638c116a779e44804e09a034fa36', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x28c740420f52bb82', 1, '\x016e913fea91cce58833e068a84e182c06691677984e7f14e3ee6da498387d3c228cbeb12cfde7f443e4fc0ee9153d4442f13aa711a386721b8e9c7833');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x5feea791b36838aa', '\x6a93f836a462a8042ce0894906d1fa46', '\x6efa7c3c1986d5f69cdb7e2ee259490ac9f3cfa394a0ae32c4422191f283be8f', '\x018206146ad7b8ad1081f0f99abfa8cefb00f84d7f3eda21c98047646b7bd77870', '\x0180176cbfe32a5016dbe7989359658e52bcaa57bf9137e296c6df4150e4f81a5b41a7675132ac21c1b98577', 1797991815393879000, NULL, 1805767815000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xb247c09a07e74843', '\x549a434690187de90b6aa903aa3976d9', '\xa458e5487f1f789113face810b73f67691d2cbdc6d7ef388fb7d4ba1f704afc7', '\x01c007a433f54b492b8bdf09f715e1e783b8cb5b9a16cbbc5954bfd7eb5c7d9769', '\x01b81d0b4685efa4ea77cb3d7458257df91ea1fbac1644a9f1564054be174a912a99dc1b073c7275f12ae9a7', 1797991830447764000, NULL, 1805767830000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x43e591b7b9dca87f', NULL, '\x86d10090e59167dec33dd91e509465b4728b29f8d9f4297151061ce6d4d3357f', '\x015e0f8c7d4375811a557d5e668131c66d35cfc107ce2d3215a408e9ea176960be78', '\x017c5014ff7a5c8cff066343a63f583c884eaeda023844a6f2cfb087dd723771', 1797991832988097000, NULL, 1805767832000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x80cc94aa74444df1', '\x6a93f836a462a8042ce0894906d1fa46', '\xef7508c18a46a40dcaa6acc30c4d8e7f8bf90b505d05c7a61e3873873fe0ee6c', '\x012a3db81125b64e34127f08a4c504832cde50f3b530b38db81db5d14502e700d8b81778c665e0303abee0c3a3632b55154d1bb06d0a9a6dc105', '\x01eeaada38c73a1185e9a720a80c3e229edd95d52bbeb6a83df15e2dbf323671e167e2d39f9a77d6b962c5704c69', 1797991812484571000, NULL, 1805767812000000000, 1797991800000000000);
INSERT INTO vcon.api_key VALUES ('\x09bbe366bc5278fd', '\x549a434690187de90b6aa903aa3976d9', '\x313113082c7ade225fba854518f1c12dd5961d855112ee20b32401674603a0c2', '\x01a32d404be528859aa57bcf60a612596bbc1f17b5f5a458def8142214bdc0aa6561f02c74e58853a4b5995e50905bc55cb7c969bf406f69fec4', '\x014f7fbe569005f0c2fad0fb618d8d738cc4e804717e468a0875fa0780e1191e9d28c305f7ac654e779aff5928fd', 1797991825376278000, NULL, 1805767825000000000, 1797991800000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 2, '2026-12-23T02:10:12.493851Z', 'cli', 'key_create', '\xbce33372111fff10cd1a50863ebd2f620957e1eddafcee84082add706b7cba18', '\x0103f0dcba414537abc29528b61782708ee3548ed0d654d1dcf988cbaa89a8d6267d809ee10f25476a2217085b', NULL, 201, 1, false, '\xa27ad39210329118', 0, '\x33de051223233b7620c1e8fef07b2b11477bd6ba2409ed1aa25a0f15dde9dc7d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 4, '2026-12-23T02:10:15.405725Z', 'cli', 'key_create', '\x0bb66835d6cd400739d4183e2048234302ceb3c73f0e48e2aee0302ce2f74d33', '\x01118db712fbf08fd8b99e01598440ece1c9997d9aa995daa9f4a8017bc2be69f748a99d6092b2880cbbbd2687', NULL, 201, 1, false, '\xa27ad39210329118', 1, '\x5aa6c081227233d158433f7323df0539ee258c1718b574a92cb9f6da1839c7aa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 6, '2026-12-23T02:10:25.384663Z', 'cli', 'key_create', '\x2749edb0f040d7f1edb9deefa840de5fef5158436e6aead5a6dfc1b806356de0', '\x018b30e7ebbc868b6cb8393f3005a1196e2043eeeb61da5d06dbee3c259906cf8550abdcdc06e993b1bbf18f4a', NULL, 201, 1, false, '\x4b51199ae81b97ad', 0, '\xc9ddfb9a4937fcfbedda23f0e84537b8d4dbd32d494860993d8240b49df7ae8c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 8, '2026-12-23T02:10:30.459954Z', 'cli', 'key_create', '\x7b7741b6366dc44fd96599923e7402f28de8a467274cb471bf83f777dad55838', '\x018250d56b431f156744b64cebe45ec09651ebb4a1f69ac18c4b1e3ee95e142a4bbd585ec73fefd2be3db15874', NULL, 201, 1, false, '\x4b51199ae81b97ad', 1, '\xb5d12238f7ccf814ad6199d66644e5b088bffbfc09042622ff07bc35d1be995a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 10, '2026-12-23T02:10:42.741893Z', 'cli', 'membership_grant', '\x1a03b053fcaad91239c49dad2df464a1e2562be5b07351a256a56c9f08de490c', '\x01f77e58cccd1f1f7c1e0ad57167a833132369de3b19615dc2ef57dddc6c368ff6d7459a23438b93bf12b2048700b9e255a14f6acba7c7759685869f2a8e9aa7c54ec19b37276795c5a87123926a23c4a2aa6ccd9c5a07e1ef88d614aeda1159ffe83de7a8', NULL, 200, 1, false, '\xa27ad39210329118', 2, '\x0f0c373b77493fb82de1b06337215e46eb91da107542f9383b891e6d97731eca', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 12, '2026-12-23T02:10:45.662414Z', 'cli', 'membership_grant', '\x35fbf311c0fe02844591c701bd70c8891dbaece8b25b4de1ae511d64ba49a84c', '\x010c50e48981b9616829e23d6b69f20dd1f1ed26edf17d6287804121c3d9b09458df37d8ae02ee37475066d6e0b0394cab3efa91b9ad1bcec3554bf2845fb99f0dd77dffef7ca1f8f9b66ed02b501380b3736fc079c854c7c931771a4bf59450b953ab438af4', NULL, 200, 1, false, '\x4b51199ae81b97ad', 2, '\x7e3ad3ebed1207b948aa5d7ce35a7f1018f974976442fa7ee7a38072a56fc95e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 14, '2026-12-23T02:10:48.657927Z', '80cc94aa74444df1', 'create', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x017a569abf59990c89d43b44a5d23041c3a153a348ecc3dd451d544c56e9fe9a102044d3670aa10d8451db6fecf4f4198a1a77e873573773b870c03b53e024bc3a', 'a2a37c1c7ce58d46dd6545fe95c3bf73', 201, 1, false, '\xa27ad39210329118', 3, '\x370688a9cf68375ed7321e45555e582b80ab19acb4ba64d88bb0c32b3119a71a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 16, '2026-12-23T02:10:48.68198Z', '80cc94aa74444df1', 'create', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x01b053a8bbd88573e67aeb765b5eefcc3e87b26f45871ccb542e1f6a01537a93beba09126822313c555470f95f7e7c7f823ffc5b80cba53be5417a7f6d7d785992', '72a0a66a681124e0dd79ad97bf7a3c0a', 201, 1, false, '\xa27ad39210329118', 4, '\xe309ecf91a6f571c72d137b5871c2247dc219c3fdedbb4a898da573071dc63c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 18, '2026-12-23T02:10:48.720951Z', '80cc94aa74444df1', 'create', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x0199b29a053a71425662f542ac1f688ab4bc430a22df349c9e740bd04b8eb891af2907b3754c53e1c83e41851ee87796002d91a2c8193101cd75db7b9b83fc0873', 'c1aacf67dade7e51331b68f1a3ba9b6e', 201, 1, false, '\xa27ad39210329118', 5, '\xdd3d347300d1512214a73d4d8600948c70147731a8e036f83f8f40261c6468f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 20, '2026-12-23T02:10:48.753649Z', '80cc94aa74444df1', 'create', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x01ba2a0594c2436cac804e86af3c615017448e1a55545301c5a44eba4a7f0398c42be56b0762d47ff508cc4c94ef3d86bc4b08d54b6af770d6746c7026c2a81178', '0532e18e2acf1ce15a3bc580cafde6f8', 201, 1, false, '\xa27ad39210329118', 6, '\xabc1a0747cdc03fe8e41c5b31d95408264509c106b6b8aeee0471d7b9040c5e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 22, '2026-12-23T02:10:48.774826Z', '80cc94aa74444df1', 'create', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x01faaf1ae2ca7ffdf8d2810b36d2f6eca6aa3bea294190a73677b5bba6183046d34177f0a17b59b57189ff2f512c724fe29fa6b4087e7d782ac82fd78d4fe51cdd', 'b461586832c6706f448220dd26b46ffe', 201, 1, false, '\xa27ad39210329118', 7, '\xb0b67e9df0dd8f6ddc0f2572d7445844700866549a1b880166ca753075e8f3ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 24, '2026-12-23T02:10:48.795946Z', '80cc94aa74444df1', 'create', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x0127c48795c5aa8292694f693814528d8e014e82081e18854f19c8ca843dfe556143fc23b74a8636fccba70344440d9a26f171735060350ce5d2196700cfb02d78', '33ee342f6265003df3ca75764401a02f', 201, 1, false, '\xa27ad39210329118', 8, '\xdb251d503524909411581afa7b5a44a93b4774fef1aa1fd79674f85ee5656bf0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 26, '2026-12-23T02:10:48.813604Z', '80cc94aa74444df1', 'create', '\x2c87219d7f08e3e3b725d4523373764524d545562b58d6adc14000fa3fb782db', '\x01828edaaf1d4805d81e65411de816762b80b5ec0a530fa89937e87563a1f2e1885c4da292c27c057b9b2cceaa0348343fc15b9a86a4f736d8ab6c9dee9354e89b', '247884dcb08ab548ef977d49208e42b7', 201, 1, false, '\xa27ad39210329118', 9, '\x0b85c0c1862c1887bc6ca9b5c9f0ba3227850f732dc750e930175d63a656ce46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 28, '2026-12-23T02:10:48.843898Z', '80cc94aa74444df1', 'create', '\xb4a92574e948d38a23e106d1058c239d8241ac8be3200d966b01621a5f4b6de2', '\x01b00639716e24ed86c6c2c41bd012f42804355e284773fe15ffd2f13c3f6e909862c332e2bd76db069c9f0d03e75c0682b3bdfb8e0a74fc33aba970498da87f48', '29bbb57e99fb006c4af581f6a7526b96', 201, 1, false, '\xa27ad39210329118', 10, '\x3ba379a6222a1222d5ac7588994257fa0ae72a71d1df8aa6246ac38460d842f0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 30, '2026-12-23T02:10:48.863173Z', '80cc94aa74444df1', 'create', '\x85f1a2925e73c27da22fbc9491b347cee87b3a074a94004c7427135f7ba7f8a1', '\x013fe86fd78880d6fc2f447debe8920c43c89d8d40e66dfc1065367c7b7420005a6dab78e5e11daa2755f931e04353f3d60b297d3c49b06dbce4d1308c76060bed', '43ecc35d3b98c7c0e11f5cc77c0f60c1', 201, 1, false, '\xa27ad39210329118', 11, '\xc181f3baf8ebd8931a81054e3c1242a8f9b26546b5081283c3175827b4625b30', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 32, '2026-12-23T02:10:48.910273Z', '80cc94aa74444df1', 'create', '\x07767877d6552a8c13d21dbf012feebd2218aecec07e523b41358c3d69e38593', '\x0187081d803b00139b47bb5c045a0623d0d33fdf59e43a306a3b1a3f19cc8b07b0f307d221530e8fe9264f4a8d3eb22aeb808342c761720ba914f65e2a68bfb669', '284eba75952a1483905a4d6823b6a967', 201, 1, false, '\xa27ad39210329118', 12, '\xebb5f4cd167cbe95e48f32d09c38f1c39ce742e9968352691177ea94e1a506f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 34, '2026-12-23T02:10:48.942908Z', '80cc94aa74444df1', 'replace', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x01d39d8f07710a03164f262836a35f327afd044a66727bf8c38d4357f3f1281d84c046d8cfd22d4de80dafbf456da0b86e0e42b4354274a0a4bbeb6566f82135a3', 'b017b35d3cca692e90569d878edea348', 200, 1, false, '\xa27ad39210329118', 13, '\x41e3025192b6b64fc7cbe9f88369850467ca0cf6d4681cf0bd809c2a183b23d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 36, '2026-12-23T02:10:48.961924Z', '80cc94aa74444df1', 'replace', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x014f418d7b95f11d05e176fc24d9324dc4f3c59e6ef0faa6cf84ea4466e4141d0d84d7bd78cff9fc034accc96e187e7dfdd816a36b197d927a11bc834300bb63e5', '6d40f4d94d3f2a85df078249f7990409', 200, 1, false, '\xa27ad39210329118', 14, '\x8506bb48821016e447a63405dc1beaf5443f10beaa913576c8d17dd127787f6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 38, '2026-12-23T02:10:48.977183Z', '80cc94aa74444df1', 'delete', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x01fc3920d1b971b38d003f0093f968d0c17fc3e8048a2bb22c67d672eaec99f39ff8f3dde847e9703e2f3f91505822663bf6af893222a72bf0502dc8924aa9beee', NULL, 204, 1, false, '\xa27ad39210329118', 15, '\xf6bf56b38ddd86efbdbeb8617f7008493690c3acac61b21cc41bee86687ad860', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 40, '2026-12-23T02:10:48.993572Z', '80cc94aa74444df1', 'delete', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x01e86da1867178fea896a1b91531d9a91531c7bf844f2970bd6613336d49ff982f85a30aafb51122c5d2090f9581ed55d71591a1ea8b41e536821721f8446c7b5d', NULL, 204, 1, false, '\xa27ad39210329118', 16, '\x6e9f941d640c8c5517b7b32cc60ee279986f24d1855822a8153e362ab2210cd0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 42, '2026-12-23T02:10:49.005278Z', '80cc94aa74444df1', 'hold', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x0195e0c3161c10a241e81bfa8f3095ffa5c6ab0d14003d981afe94ac8a2e845cec574c24fdbf87e011734948d29c8a5e7b02c201ef31a85b93e1cf9cd13ac329ec', NULL, 204, 1, false, '\xa27ad39210329118', 17, '\x98c53b0a52e80782c6a937b517af1273301c824db03926c5914014e0bd5e5ac7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 44, '2026-12-23T02:10:49.015429Z', '80cc94aa74444df1', 'delete', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x010d435331282dde1d39f75ed6dd824f4bd7819194d248db91732e6efd1e2ea51bb17d0b55bc2977fa332b2c1937d6f20d3447dbca82ac5994a7c05e51f3559463', NULL, 204, 1, false, '\xa27ad39210329118', 18, '\x921396d029fd06e738265e3d3226801622ed0d123e222fa92206d4f6a7a70f4c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 46, '2026-12-23T02:10:49.035537Z', '80cc94aa74444df1', 'hold', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x01b905a48835959fedde0f3b69e619f45f0710e5fe31bf338a277487787fac5181bde27a0ab959c2ed4e07bfbe1bdbef85cf6c39a0512f076b67a4ed42f2fe33b1', NULL, 204, 1, false, '\xa27ad39210329118', 19, '\x2749c6b37d7a83fbff3ac99a929545cf1064d3eda468a190ffeb9033502ee3eb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 48, '2026-12-23T02:10:49.052063Z', '09bbe366bc5278fd', 'create', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x01d1e314f24a28c13c7858e71170dd79b2589df18141289ba5f9274d9f19114943d3032f75ded8c41427d27e0a17a974367bf6ee8727966c2950d1dd861afc2fe6', '18e199c15527a013fb8f44ec37c69dbc', 201, 1, false, '\x4b51199ae81b97ad', 3, '\xd2e5ec5734cda5f4c8a61b89e8d6de8e9c6bd9d9cf8b090f88d6aff88caeca54', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 50, '2026-12-23T02:10:49.06994Z', '09bbe366bc5278fd', 'create', '\xc4f8035d0df1ee87aff951c76483f0b2e5ec99d277a02c44d7234c0cafd66fb6', '\x0166c0a4b936cd78039e39fb0df2b8e2839123280328a3d9a568bc225bbc8a15b7df270466f0cbbc3de534cf3df1d28738a1ace4ee270ca6dfb0598223415b2278', '44131704a5f9afe0addd26d6b7faab25', 201, 1, false, '\x4b51199ae81b97ad', 4, '\xaf214de57ad86b3b687435d22a3159690c3fca76f84a9ae6010580f5feb91f79', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 52, '2026-12-23T02:10:49.093701Z', '09bbe366bc5278fd', 'create', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x0106ded065cff7c516a11f6567d73fc895bcbf67a810e6a5ebb4075de12ee2e958a7f25c5c791419967f9a8c889bc93d108d5f5a5feaa145b6f2be48c0f66db545', '39ed5f358ba342e649ab57a95feb9c8b', 201, 1, false, '\x4b51199ae81b97ad', 5, '\x0ff6a17e601367b1c65ca1b260885c4b9b7633a1e86a9c2261d3999579a84904', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 54, '2026-12-23T02:10:49.124346Z', '09bbe366bc5278fd', 'create', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x016b8914ea4edf753442da8fe7add689f0a31daea808fa1273087bbfcd096b6c40a9a51a7dae445f1e7344ea7e05c098ec48a513102b8f0d014e120862218f1e88', 'd01ce7597b02fd040363c4c4e0b8ccaa', 201, 1, false, '\x4b51199ae81b97ad', 6, '\x98ccfe37aca9089986f0332421d221ee335b9216b0d032f4d9c05544c6c44a6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 56, '2026-12-23T02:10:49.144829Z', '09bbe366bc5278fd', 'create', '\xf56b4730d1ab0b34fdba76411e43f062795cd6d828e511c42ab8d141a1672c26', '\x0157009f780f11363d97acc61f19dbceca57d920fb83dbedaf16f9a779fdde7b312ef1142dc87939e6106d069ffbeeb6887d080d10e3ec5c3db295add0d429ca7b', '7c947407558bac63a59383bd73afe3dd', 201, 1, false, '\x4b51199ae81b97ad', 7, '\xbb67bd3e65a3f47e225db5459594680628e06ee0e00a0378b3da846bc2aba9e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 58, '2026-12-23T02:10:49.160129Z', '09bbe366bc5278fd', 'create', '\x55946a095a72c23ae653922b6e67958006b6e7d9207bfcda9fff1b58000394e2', '\x019a915eb487742d6f6b106650ab41ca187936022ce3d5432f54b019244dbab40f3857fff75abaacb779f6b9663aa01bc24fb812ba9469db239e42cb7f46971970', '2e72fbaf651c7222f1068f998b7f9847', 201, 1, false, '\x4b51199ae81b97ad', 8, '\xf45ccafd90256d646c5055a9f03df69b92686eb0b5157c2551e9490245bf088c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 60, '2026-12-23T02:10:49.179629Z', '09bbe366bc5278fd', 'create', '\xff34316a737e2f560fa5e64bf3c546bad6395fb7478ca29684329246a4816b16', '\x0129244f003beb4cb871207e2a03c79ec3819f23cb83e5e882815cf42e38f30980b5e03f7058f72fe2826dbf20a2b748548a24e685313e9a446523da63ad32e525', 'b025a978d2ea9acf44b96fbac8e20db0', 201, 1, false, '\x4b51199ae81b97ad', 9, '\x41c6bcd1eebfe6dbc87258611d60850d3e566832b09774f894f57c6b2c190b22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 62, '2026-12-23T02:10:49.199572Z', '09bbe366bc5278fd', 'create', '\xdfb7cccb4d8ce13c3d4cc4ab6deba18b38ef79b7fbe5c580642908bbc0fb7d99', '\x01fd7e2e3ecea817ef9daa38e31ca99250676c3bee2a3e9d8d0babe2683b83a5088c5433ae18e542efd11327d09cbc633b958e13341f41a8dc8cdbef0bc4d50c94', 'b7d93c42ef83e5960fe1ab66ea305998', 201, 1, false, '\x4b51199ae81b97ad', 10, '\xa1e1a1f9fcff8c1162ca2f62d767694768f4c01617e1e1f4605748040dd61451', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 64, '2026-12-23T02:10:49.217974Z', '09bbe366bc5278fd', 'create', '\x87fe89d7dd9a65fd71a8acc7d0241fc1c34f6099c19220886105198da8807315', '\x01efbe98c65d53e4a2afd9a5d9835e4c44e5ca2aeb8be004f6552c61bb3560ff0e0627bff88fc8957c20b2728945af66c2b5f1743fa334ae9fff2e68aca7d8085b', '1490c8c8849b7654d7a6abe73ac05ceb', 201, 1, false, '\x4b51199ae81b97ad', 11, '\x791b1c67ad5fbd0a8c668646fad7f2909a3b364e2015eb820f98a03d46f068c6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 66, '2026-12-23T02:10:49.238055Z', '09bbe366bc5278fd', 'create', '\x133787571643353edf4384ac228475def53019349f0b8476b9bf4e2fc2299d8a', '\x0115710e0d70d5173b2e622688cdbdb21008660a4527dc606c8f15aecf552d6f976b1b7d3509415d3fceb27c624d2ae0e5fe373e87c010482c55540f724a899853', '58897a3be8bec40239491db9e19d3749', 201, 1, false, '\x4b51199ae81b97ad', 12, '\xc88891efef75fe9249d2bd6ecd0385d7515152860bf42962e4da924e8f68e30b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 68, '2026-12-23T02:10:49.262649Z', '09bbe366bc5278fd', 'replace', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x01918a8db150b0c0c2dcb149af1acedf80765bd5b20dc2c93a48a0a068bc364407d0e74772dfa60946bf4ff408fd03d71f9a1bae350c08d5f93ff6f7c573d114bc', '279a77148a35f7710cb4f855df34a0e6', 200, 1, false, '\x4b51199ae81b97ad', 13, '\x85a34037bf4b885594f584389d7d46aff2786c7f8d6cbedd2c5bc344fc54691e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 70, '2026-12-23T02:10:49.274183Z', '09bbe366bc5278fd', 'delete', '\xc4f8035d0df1ee87aff951c76483f0b2e5ec99d277a02c44d7234c0cafd66fb6', '\x0199d7caf875d971cd73d27bd8da996ebcf05710a218c560d3e6e4ab4b39b76cedad6aebce5db0289d7d608047ea4796b8e1586bee8cedde13fcb1ed4e1a972c70', NULL, 204, 1, false, '\x4b51199ae81b97ad', 14, '\x68901dc845c6c50b66d71fb86be170cba58ef6f9f3295b9b46b74d72edf4a038', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 72, '2026-12-23T02:10:49.277237Z', '09bbe366bc5278fd', 'purge', '\xc4f8035d0df1ee87aff951c76483f0b2e5ec99d277a02c44d7234c0cafd66fb6', '\x01084fd07a4390566949170c0953065aaa6d6a2ffb883401e2c4471301e1597178266700fce43cdc173e46e913a21696af0b66f9cb7b92652057e27f3c2cb4a34b', '44131704a5f9afe0addd26d6b7faab25', 200, 1, false, '\x4b51199ae81b97ad', 15, '\xc9228ac5beb92369204ac61a96f56fb69f44c73b80b5b74bcf09d464573f4574', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 74, '2026-12-23T02:10:49.325371Z', '09bbe366bc5278fd', 'hold', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x01082ee7f0bb6b2ab986c3323416845611dc98ee0e4d716c215734dfca8eef278cdb22bb38436cfe50ade13dd1c35f25581a28b4ede473a3012253e83436b8c3ed', NULL, 204, 1, false, '\x4b51199ae81b97ad', 16, '\x0b9c15e5644c279768d46db09fa2defcb291dd316b1af92f9159cc18d767633e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 76, '2026-12-23T02:10:49.345003Z', '09bbe366bc5278fd', 'delete', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x016ea6a308211d0a552f60ab0d427f2feff3e9ca054a5350dc13b45210409dbc8e6441163901a559eb820144f9a2da05064676b9d7c7aaee8881e7e1a2b411b291', NULL, 204, 1, false, '\x4b51199ae81b97ad', 17, '\x4d1cbbf46c5b786c478c8df49499791abc352f310d9db35665d222ef43bc756d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 78, '2026-12-23T02:10:49.35991Z', '09bbe366bc5278fd', 'hold', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x01f338ac9c839b92c90688b47bfe1bf79720e0654f02df0b0014ffbff842d405493020783b0dfd2ff77231259858b0703f505f57bcaa21e91f33241f411a8403c7', NULL, 204, 1, false, '\x4b51199ae81b97ad', 18, '\x45ef6c6bddaea3dadfd883ca3deca1c48f1295ef6580f413229948d377674a36', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 80, '2026-12-23T02:10:49.377603Z', '09bbe366bc5278fd', 'replace', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x010a6c06d52f4067f393a2d41490ab272b617eceeff32777505767f40dd6e95c4a9006e90ebdef36701b73d94d84d82576d6d9b8611b15484a4fd5b5b608b780f6', '1e42f6a4cc38cdb3de719f1dc1105d27', 200, 1, false, '\x4b51199ae81b97ad', 19, '\xa1462d4a2bffd2da0ce9b2509391a9462d7c7836175c871951e6bcc733e00d41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 82, '2026-12-23T02:10:52.123041Z', 'sweep', 'purge', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x011b9feb05cfca47c02119050ff2134cd6451306e0706c644d2b8310015aaf27e01e0692ff887cbc39bd95cb68382f4642736fe6e26ff59bc512b2cbc91a6b381d', '18e199c15527a013fb8f44ec37c69dbc', 200, 1, false, '\x4b51199ae81b97ad', 20, '\x210120a39032ec3e22b696f8ea516cf701688d281493000bd5e3188a47510e10', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 84, '2026-12-23T02:10:52.396737Z', '80cc94aa74444df1', 'legal_versions', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x0102be7cf3bd11a61c06f638b0ad4a07eeafc25650899cf3428ecc4955ca56e92e470066071d412e54b05633586ba1101692fe156644a79af97967d19f5d744f2d', NULL, 200, 1, false, '\xa27ad39210329118', 20, '\xaeb743fe38000df338f8b9fc8187805e88ebfe42605c700780bee0757300dc6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 86, '2026-12-23T02:10:52.40847Z', '80cc94aa74444df1', 'legal_read', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x0128a11c4598b6da7fb0faaccec2d511a33c1ee0af2274e014421a18fa8a9d2c505a27cb6eb50972f432e92d5efe634e7e92ac1fd50876567cd3cc18fde3d4b367', 'a2a37c1c7ce58d46dd6545fe95c3bf73', 200, 1, false, '\xa27ad39210329118', 21, '\xec957aacaccb0f268b1c49860f6a50aa309a2f18b443391cb5a10f1b162348c1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 88, '2026-12-23T02:10:52.426309Z', '80cc94aa74444df1', 'legal_read', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x01e6bc68b10a070d28501241c919ca2b2aff103eb14bda6afdfee90cf2866e1a7336d37cf858a89635ad0d1c16986189dc0aef1c1c6dba0dda8714981e8e40a265', 'b017b35d3cca692e90569d878edea348', 200, 1, false, '\xa27ad39210329118', 22, '\xbb5e5470b392840818434fa8c30d4d538abbccaaeabe1ab3e0ea233c645f2d12', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 90, '2026-12-23T02:10:52.445679Z', '80cc94aa74444df1', 'legal_versions', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x012636009e9366be3110a461290737236a85cf22d17ee5560eba50b39b8dac3af6b06d5b4cd0eee366676df9433f34b59eec86d9376bc765e8b16abad78daef41e', NULL, 200, 1, false, '\xa27ad39210329118', 23, '\xa879ab4a20627ca512bca2f23c1657a31f2f2ea05692f1f0f79b21ee2e3a0687', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 92, '2026-12-23T02:10:52.458791Z', '80cc94aa74444df1', 'legal_read', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x010764641e4ced749b4f71a5fe540c10421c38dc07be22bd0aa9d3fa259d8891f3cd5f191e04ed5f3a9c5ebb090cb2dfa46c1a619b592da442c5031474627421b9', '72a0a66a681124e0dd79ad97bf7a3c0a', 200, 1, false, '\xa27ad39210329118', 24, '\x8d349b2e19ddb15df00a3f484e375731141a29d3caa49109aac4801a26e139e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 94, '2026-12-23T02:10:52.476454Z', '80cc94aa74444df1', 'legal_read', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x0144701852b0935981cbac38e3256bda2b0e41fd6b5fe3ccb0b10ed542ee848ffaa7a2dae842575ca23eb6794929e75dcc1dff5e00e7b993d0cb270bed36f5ddd4', '6d40f4d94d3f2a85df078249f7990409', 200, 1, false, '\xa27ad39210329118', 25, '\x4db94d6dddc84ba49ca95dcbd78d4a7eca5b8131934c3478e7233079fb916099', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 96, '2026-12-23T02:10:52.496304Z', '80cc94aa74444df1', 'legal_versions', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x010627ad5a9d580c69090b5b2f28a419f8f4746812e3d14cbcf1385efaa5c1a317c90f42d83f311264c290451573fbef12da2b058c388d31bd5035bc216bdf06fa', NULL, 200, 1, false, '\xa27ad39210329118', 26, '\x7682be0035c0d79d0226b5ba01e789e42d6736096ef23a7383a9f24754e20abe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 98, '2026-12-23T02:10:52.512566Z', '80cc94aa74444df1', 'legal_read', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x01b3a64d14151482b6f575fb914af790de43bd99cfe89d9894c393fca4f04aef20241ffc70aab2b1abc780c2f9d08e7479ad6491e42e60d6dd2c50543d2df70c85', 'c1aacf67dade7e51331b68f1a3ba9b6e', 200, 1, false, '\xa27ad39210329118', 27, '\x6073c73333cc20d940a4368d68168b6c43828ed67c6fc1c3ea8f6cdf402cb7e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 100, '2026-12-23T02:10:52.526201Z', '80cc94aa74444df1', 'legal_versions', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x01621c495af30ad4bd703715b81dcbf9cac0f9f222e78e32e3f3fde8a2ecb2c2640346bf3dd40d1e6f0e79d4bcf4435e3649cac8a8f3c2efa36895e7c868f09aa1', NULL, 200, 1, false, '\xa27ad39210329118', 28, '\x42152d33a4fce8c7d2cbc01e590f512fc8118c32d72c767aa4eabf72edcccad1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 102, '2026-12-23T02:10:52.539945Z', '80cc94aa74444df1', 'legal_read', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x01cf0e7f248ca95c1cbf5c007e968d38c104a5b282d2a9b44ca867a7321f648e4d6a6e5a3bf1eab6e73d01d3f35013dc45421b2cc202c54811e2cf023e08bbc032', '0532e18e2acf1ce15a3bc580cafde6f8', 200, 1, false, '\xa27ad39210329118', 29, '\x165a14234dc2185fd0356b4721029def2d3db227ee4743159be81d7ab2eef3bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 104, '2026-12-23T02:10:52.555491Z', '80cc94aa74444df1', 'legal_versions', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x014c253a0221a5af5fcee68d3ca5767c6adf9e5a612e8cf89d3cefd03520a979534f270b9acc376ea07ea60a797b52d52668de33a868580424238b5f52c0e8e22b', NULL, 200, 1, false, '\xa27ad39210329118', 30, '\x3d30d9124eddab9ccbaf491d17c86abe81fb339903bc1f797c4c21c029455857', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 106, '2026-12-23T02:10:52.572649Z', '80cc94aa74444df1', 'legal_read', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x01d58abde26f0815be9ee263fed8df477ff664c05d9b3663e82780a2e601ce4fb7e0cbd39dda4756b8ab455e13bab1276ecbe110ab165788d5e2f7c12626867521', 'b461586832c6706f448220dd26b46ffe', 200, 1, false, '\xa27ad39210329118', 31, '\x557c49cdb0cc63187a91ad5fddf835647305c5f9decc70f72ddd33723b1fd599', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 108, '2026-12-23T02:10:52.589982Z', '80cc94aa74444df1', 'legal_versions', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x0153dfbd3918ada4d68e32ac57557e39cdad45ddb11e9c6d07921fdfede035d86a7166b9ef0aa36cacc7faadf355bf55528a5bb402ab832346319c59df103598b1', NULL, 200, 1, false, '\xa27ad39210329118', 32, '\xe8f3c206dd814e41d132ea87254882a5f14ac29f287678a65b40789fad23d8f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 110, '2026-12-23T02:10:52.610932Z', '80cc94aa74444df1', 'legal_read', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x012efb4895636f3bdd744a9843f54ce9f6b63717b20e375e0b7d34759bf435c9b191d52219d11f10c8afbec3ca015ecba17b8a669326910bf88f8986f356fe39f7', '33ee342f6265003df3ca75764401a02f', 200, 1, false, '\xa27ad39210329118', 33, '\x01bcb45a476c0df4c30c54f68877ada372b445c42bbcd47a192786680e78cb0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 112, '2026-12-23T02:10:52.624063Z', '80cc94aa74444df1', 'legal_versions', '\x2c87219d7f08e3e3b725d4523373764524d545562b58d6adc14000fa3fb782db', '\x012cc3cc76fa2226420c5adc0dbd94313030dce9b498f8d5cc9fde6f114ba8a048610bca09023ca643e0ad8fc3dd68081ce34b2bc4c6e6823d029d50520d037065', NULL, 200, 1, false, '\xa27ad39210329118', 34, '\x4a7a8cea4673587cc4b2bb2eaac6588ee0da6482cb15a8d7942705633bb498a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 114, '2026-12-23T02:10:52.635767Z', '80cc94aa74444df1', 'legal_read', '\x2c87219d7f08e3e3b725d4523373764524d545562b58d6adc14000fa3fb782db', '\x015510f308f05d05b9fb6bd9e6731aad92ee6f82d73306159a1faaa0ea1eba7753d876edec7c6181780c7483c4fc6cdee35990bffa7364028a31e5aa503caec77e', '247884dcb08ab548ef977d49208e42b7', 200, 1, false, '\xa27ad39210329118', 35, '\xece827a850efa5aa3d242dd70179e38d9ddc9381ab54d622ed1fb06ed5fc4799', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 116, '2026-12-23T02:10:52.648346Z', '80cc94aa74444df1', 'legal_versions', '\xb4a92574e948d38a23e106d1058c239d8241ac8be3200d966b01621a5f4b6de2', '\x019e12c98850cbc7fd5c9f1b50d46285750da2d580d4798a266fae941e31c3301df2bb1f4fe20fca2d3fff8628988eb688e81ce47179310e847227b58bd4918a30', NULL, 200, 1, false, '\xa27ad39210329118', 36, '\xdcbd94f3622f1eee59b4fd84d5017c015ebdfca8d8d7962111f76fd768dabbfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 118, '2026-12-23T02:10:52.661995Z', '80cc94aa74444df1', 'legal_read', '\xb4a92574e948d38a23e106d1058c239d8241ac8be3200d966b01621a5f4b6de2', '\x01e702f5c1b05f96d24bc6eacc59bb81b07884a5c83db38ef80e90611301e7704eeaff09ed70e137777ab86b94f69cf2d3905834620d41938faa74d7702798deb4', '29bbb57e99fb006c4af581f6a7526b96', 200, 1, false, '\xa27ad39210329118', 37, '\xf69a6cf0860707b88231b21fca9cb95963d1d374176eb2be165a3e822354e593', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 120, '2026-12-23T02:10:52.676228Z', '80cc94aa74444df1', 'legal_versions', '\x85f1a2925e73c27da22fbc9491b347cee87b3a074a94004c7427135f7ba7f8a1', '\x01001edae687ac6f86bf55da2c996b57fabdefe2d55a0378fb5b3059b5f501668a5c4e6c5157e8e67d77daec0613b3bce7e640b3c32f28c2fc190a0e7dbcb6020e', NULL, 200, 1, false, '\xa27ad39210329118', 38, '\xd4e9898c31708765af0590fb27559df700d0838cc8540cca8d4262547cb83d08', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 122, '2026-12-23T02:10:52.685027Z', '80cc94aa74444df1', 'legal_read', '\x85f1a2925e73c27da22fbc9491b347cee87b3a074a94004c7427135f7ba7f8a1', '\x0154c8f9a08df86e0d3d625b6a141e7ab8150d2a4e912025a214a6bed242e5a648dc90cf51ffd06cd8bcf42aea8a24c1183b325f5482fb8bfdc411b348350abe85', '43ecc35d3b98c7c0e11f5cc77c0f60c1', 200, 1, false, '\xa27ad39210329118', 39, '\xa158e54642d07a6fd1b9429a86b9b5fc8f18829902ec0168d1ac5eccd0146b5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 124, '2026-12-23T02:10:52.71548Z', '80cc94aa74444df1', 'legal_versions', '\x07767877d6552a8c13d21dbf012feebd2218aecec07e523b41358c3d69e38593', '\x01fc0e23cb244c34f8a1f37a9611f78ee0bc6eca03a45bfb3ab024c482c50e0e63c0c083a0ef2e52ddb2f10abbc7a145d9c1981d36b9a5eb4d569d81d8e1895ebf', NULL, 200, 1, false, '\xa27ad39210329118', 40, '\x6565b066375518fbc0fa0a8f86c0d7fd39012186220140a73a417bcdfc3ab9bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 126, '2026-12-23T02:10:52.738951Z', '80cc94aa74444df1', 'legal_read', '\x07767877d6552a8c13d21dbf012feebd2218aecec07e523b41358c3d69e38593', '\x01422464839850b53425730e9b27ec0bb77888c457eb1a457c00a98bea7e1033dbf8044b97033f57a14d78da273d23a8ee348897cb5f1b02942fbbfff5b2f5d698', '284eba75952a1483905a4d6823b6a967', 200, 1, false, '\xa27ad39210329118', 41, '\x3d42991757f78c6c40daa7f160b6f4f956e66431cc6e3693426b2655540ef617', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 128, '2026-12-23T02:10:52.754897Z', '09bbe366bc5278fd', 'legal_versions', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x010d7451729b6b47abe1c2e7643787b8701eaa8af62f83ae93901a0e09ddd66b3f4cf882186280fe5a30eac6ca1f8d525437562b617cb97f5ae373e32df81606d4', NULL, 200, 1, false, '\x4b51199ae81b97ad', 21, '\xa99d62d4de78a703764622c58f598ba41142263b974665106f715a7c574bbdd8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 130, '2026-12-23T02:10:52.767115Z', '09bbe366bc5278fd', 'legal_read', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x0151c6aaa53ef24bd86bc77d517891e3af8ff2d06cf1601d63e1a0ea06f231601ff52deeba4844fd062c934ddfac4ec7cbef3b7b705a574fef77adbc8ebacd1dbc', '279a77148a35f7710cb4f855df34a0e6', 200, 1, false, '\x4b51199ae81b97ad', 22, '\x1ac6cdbc118821ad582b7f9c2dc672009ee604e84af28c6ca90004b6cc744edb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 132, '2026-12-23T02:10:52.77943Z', '09bbe366bc5278fd', 'legal_versions', '\xc4f8035d0df1ee87aff951c76483f0b2e5ec99d277a02c44d7234c0cafd66fb6', '\x01de9d10fd1475bd4751765eb2351c5298b56e40aee69357ea8c2cf277ca7a722b389924d368693ab7889e835f0a0fa93fb65ef01d13708878817652b9abf852e7', NULL, 410, 1, false, '\x4b51199ae81b97ad', 23, '\x05ce648704a87efbb60c079453361127996d8ab3f24a87e6a0f18849949d4440', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 134, '2026-12-23T02:10:52.79145Z', '09bbe366bc5278fd', 'legal_versions', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x01916c9d7d2d051ca1227fefcbc13fd7dc079047f7b7d60a3202eaf7d77eedaaa7e23a456f23f86bf7dbc216020a4ad99185d710c8b7e82222ca53cd374c04d592', NULL, 200, 1, false, '\x4b51199ae81b97ad', 24, '\x236edd7a41f86322787b184a1007b981696c4ca1054b4cddbe7926dae4e49f66', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 136, '2026-12-23T02:10:52.801975Z', '09bbe366bc5278fd', 'legal_read', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x01a7a14a7696da2132e5c687a36a7039a7ab35e8f91a8e9cc1da2893ae9ad366ef4c8c1cb715c005bdd3e1a818171d62fb280cc3dd12a672f4bfb48530fd5ea257', '39ed5f358ba342e649ab57a95feb9c8b', 200, 1, false, '\x4b51199ae81b97ad', 25, '\x1ef394cbf777c7d20e48049bbffc63a25141e8fbe50d22fb2c73bd12e87f0550', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 138, '2026-12-23T02:10:52.817536Z', '09bbe366bc5278fd', 'legal_versions', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x015004f2b03de94d727eac1865ff3b897758f9121cdfaeccb8bb945b2001c839109328549d669035547adfeb4146219ff7c796dedf8d4e44eb8fcdfaba782f0b57', NULL, 200, 1, false, '\x4b51199ae81b97ad', 26, '\xb338acf6e65ad7e4a2d2daebe43c3c016d3d3b3e2a558de5d36831718cd004be', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 140, '2026-12-23T02:10:52.854218Z', '09bbe366bc5278fd', 'legal_read', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x010a98e296dea7ba4ef98753121cf84d045e324bfbfc60b4c9e264f984f4b9262fbe991f607fdb2063a9a7f43aa356692bece448f31fd750b48821902bcfe1f129', 'd01ce7597b02fd040363c4c4e0b8ccaa', 200, 1, false, '\x4b51199ae81b97ad', 27, '\x4a91fca29f993bbc5e204801d83566385d93e346d3dffae1b10a8fa6d3795f8e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 142, '2026-12-23T02:10:52.87471Z', '09bbe366bc5278fd', 'legal_read', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x016d3f74fb0eb22c233ca63dcbfe01af212355e210de6f04ecde559effafcaa2e2b6d79faa224e6510eee6a89d0c8d2694fc5601a9548ea931309b31a2426bc73c', '1e42f6a4cc38cdb3de719f1dc1105d27', 200, 1, false, '\x4b51199ae81b97ad', 28, '\x8f44a41d30ee739507240e4436f94d2fb3f6306a560dc71de945560823f4d417', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 144, '2026-12-23T02:10:52.889878Z', '09bbe366bc5278fd', 'legal_versions', '\xf56b4730d1ab0b34fdba76411e43f062795cd6d828e511c42ab8d141a1672c26', '\x01ed6e56a088110eac9d417b38cf4b59c590722ff5f74c706a88dfa657807aa1539212cbd4e98b8bf60c5d9a3a4a5004a41f896de4e09c810727150135c5e26448', NULL, 200, 1, false, '\x4b51199ae81b97ad', 29, '\xc0e896fef71a5891ffe587ad2580e5445e33f80a57b8e1770d64425b3149b8a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 146, '2026-12-23T02:10:52.901421Z', '09bbe366bc5278fd', 'legal_read', '\xf56b4730d1ab0b34fdba76411e43f062795cd6d828e511c42ab8d141a1672c26', '\x01afde1112623f5987922ab220aef3b7424edfa11e5adc8958039a706cacbd4586effaeff765595a44f57bf1c6e57f2449305b49700d73af8c84850120a84e1bc8', '7c947407558bac63a59383bd73afe3dd', 200, 1, false, '\x4b51199ae81b97ad', 30, '\x556bab45b12eb40d4000b2b32b9ba988209daa2363e041adf1ef1a4dd26b5fbc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 148, '2026-12-23T02:10:52.918664Z', '09bbe366bc5278fd', 'legal_versions', '\x55946a095a72c23ae653922b6e67958006b6e7d9207bfcda9fff1b58000394e2', '\x010a9035b14009558b4c2faf1c22809dcdb426b02d69460492fff51ec5942f616073711606a9360ec48af3ac92dde3d8b4d517a3d38fd7fa7e3eed615c77b625c5', NULL, 200, 1, false, '\x4b51199ae81b97ad', 31, '\x616c4d390e876128db50b49d1da2385076b58a86f2296475c04f11acd873aa17', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 150, '2026-12-23T02:10:52.930735Z', '09bbe366bc5278fd', 'legal_read', '\x55946a095a72c23ae653922b6e67958006b6e7d9207bfcda9fff1b58000394e2', '\x01404fb6b99fe3b6ce6297ef10ed71927a179d234e8cb1e14a790ab501c98df77cd227878b29dd5854f6e75e2c68775e509e6c06464e8c671cd4ae45c1ec06913a', '2e72fbaf651c7222f1068f998b7f9847', 200, 1, false, '\x4b51199ae81b97ad', 32, '\xea8440ce23b1e9df79f2bcedf27c6a0de88e2495e7ba5202fe3d3dc7bfe25258', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 152, '2026-12-23T02:10:52.947948Z', '09bbe366bc5278fd', 'legal_versions', '\xff34316a737e2f560fa5e64bf3c546bad6395fb7478ca29684329246a4816b16', '\x015682d2d041e0c252794f15cf951ad86bc1fea13afb8182a07cdb358946d777cbefc5c46f64df0cdc59e103c878a6646b92404fddb3adb3d7090ce0cf8048ef39', NULL, 200, 1, false, '\x4b51199ae81b97ad', 33, '\xf10cb98ae0217522f519848308109c9dd49f4bdf4847e80ef8ca312abdb5ae84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 154, '2026-12-23T02:10:52.958927Z', '09bbe366bc5278fd', 'legal_read', '\xff34316a737e2f560fa5e64bf3c546bad6395fb7478ca29684329246a4816b16', '\x012715884e9831bc14f90ac60b76386aa4f3b0c5503f0bdfde99f739abee02a25290698117080467f9bf9f9cae54bbade4a13857bd9f58de89a40164f479e241f8', 'b025a978d2ea9acf44b96fbac8e20db0', 200, 1, false, '\x4b51199ae81b97ad', 34, '\x29c800b74520f7a0ff95f33a046662372c9bb78f3b7c43c5f8a123b3172b1983', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 156, '2026-12-23T02:10:53.002127Z', '09bbe366bc5278fd', 'legal_versions', '\xdfb7cccb4d8ce13c3d4cc4ab6deba18b38ef79b7fbe5c580642908bbc0fb7d99', '\x01e6c81ebb264303ffe2ecd99c0355f89331ced696dd11f7582d8889cd948b38914dba14a9ae6adf5beeebd75b76e5332993dac0d10c23c042d65c3cde60dc4365', NULL, 200, 1, false, '\x4b51199ae81b97ad', 35, '\x8d83815aa9bf2aa0a16f18c84ada32bc538f4752f01a798ae744768ab5820a79', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 158, '2026-12-23T02:10:53.027061Z', '09bbe366bc5278fd', 'legal_read', '\xdfb7cccb4d8ce13c3d4cc4ab6deba18b38ef79b7fbe5c580642908bbc0fb7d99', '\x010d1df4f4bf9251e678b0789a58d6e85b4242d3da4e67c2d849cce9a0b0c961749d6891b52bd8cbe368015683d9a2799070ffe4881e68bfee7e964b1ed01be73b', 'b7d93c42ef83e5960fe1ab66ea305998', 200, 1, false, '\x4b51199ae81b97ad', 36, '\x86a423919ba31842be963774a2b5faafd4f73884b7e177948fc79068a6527b8d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 160, '2026-12-23T02:10:53.045838Z', '09bbe366bc5278fd', 'legal_versions', '\x87fe89d7dd9a65fd71a8acc7d0241fc1c34f6099c19220886105198da8807315', '\x013a2eab90ec7ff94748081490a75fd2f33d664c1d007a012b8da72b5f383bd10f42029553a61ce2d101f8906a1655315c4aee8c399f5dcd9e1e1b88f6c08779b0', NULL, 200, 1, false, '\x4b51199ae81b97ad', 37, '\xca8ce0f55b6bd3ddd497b0a94d52272e191758fd991511b35d051a5feb5aee63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 162, '2026-12-23T02:10:53.057899Z', '09bbe366bc5278fd', 'legal_read', '\x87fe89d7dd9a65fd71a8acc7d0241fc1c34f6099c19220886105198da8807315', '\x01c54125c67f9ea7e32115ca709b86abe8e607b65157fe153b0fb124bc549ca59f7a9bbb9c323e00900501becb68e69a31b5e75100bf8ea272b8983872e3da417b', '1490c8c8849b7654d7a6abe73ac05ceb', 200, 1, false, '\x4b51199ae81b97ad', 38, '\xceecacd0374e489968cbea7d306b3f58eaad45dcd3907d208715c509c1fbe615', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 164, '2026-12-23T02:10:53.074125Z', '09bbe366bc5278fd', 'legal_versions', '\x133787571643353edf4384ac228475def53019349f0b8476b9bf4e2fc2299d8a', '\x01204477f33df4c88cec5949a049abd7e6f136b8cad6ab3608c830052939a3b72cfc156c08b9f7713efb7c7dc5e1521400b0c5e9e72f6c07e44a0a0ceedced339c', NULL, 200, 1, false, '\x4b51199ae81b97ad', 39, '\x29b3647ea383ce54bb180583959215cae6ff5ece6e6e3f9f886a4a6a379d017b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 166, '2026-12-23T02:10:53.085103Z', '09bbe366bc5278fd', 'legal_read', '\x133787571643353edf4384ac228475def53019349f0b8476b9bf4e2fc2299d8a', '\x01bd7477ab6a4e15484aa5225baa60015461fe058927c6cab4af05d4dcb0c2809bf42ef3518c07ce85448dae878a843d6fd44093eeb8309220e1a1550264c09299', '58897a3be8bec40239491db9e19d3749', 200, 1, false, '\x4b51199ae81b97ad', 40, '\x58d0d91c0c3ef1a5d93ec00d3e90c4d5d594a3dcc8af64c451b1828d7debe294', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 168, '2026-12-23T02:10:57.792256Z', '80cc94aa74444df1', 'create', '\xaceeed4d8fe2bf8221f6c3e6824dd9e579df6880d3b72108447b9758dd4cd2f5', '\x0159fe69e7207a7724006d2938f7de7ea40295a3600f5a4f740c52a61004bb0b865ef91acec6c74d1ad88433135cc0e497b671f298e6222726a52ebb470a8c9130', 'd64a09bbc0a2e418af67ce35bb120036', 201, 1, false, '\xa27ad39210329118', 42, '\x7058944956fdc773eca1447a2da356aa8e5e2d4ec108c953a0b3fcfcbcf63839', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 170, '2026-12-23T02:10:57.822706Z', '80cc94aa74444df1', 'create', '\x661a111ed49dfc7b20c0da398aa3b4e02c12c0d6cf58f4231a46e60ac934ca15', '\x01ad8e5a4be9769bf65450e45cbd3e0d5c201c1d8afb3f7b36f9ee9b5532ddcfb6b2c4584bdce88396adaf018dd1b761c01679744c1c2962dde3be80d6cf9143c7', '243c99670959c047dc2357fe3dd82d1a', 201, 1, false, '\xa27ad39210329118', 43, '\xa7a0e137c0df6df27f51efabd7ba9c4d6362c96718b8a1970a331c0cdb70520f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 172, '2026-12-23T02:10:57.857023Z', '09bbe366bc5278fd', 'create', '\x79f48f21a083c9bcccf7aff1b09d17ba1f340c513561540e639df9d41f2b019b', '\x01e9854f75c2a091e166aa72623af0de9743e63261b733fa4bf683d82a4cb1c7dab785b13493da49225a365aceb294973b0ef4f279bf03d77cad6f289cb6884fd9', '7c9bdea0323bde7b2520c0a49f2e8ad3', 201, 1, false, '\x4b51199ae81b97ad', 41, '\xc263509fd373730ccb83d8fd93878c3c33f515efc08b8368dfa57830489b3013', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 174, '2026-12-23T02:10:57.872549Z', '09bbe366bc5278fd', 'create', '\x9ae130c37f8c7f4a7657534c43cbb24092f01f485fb2b42221716b48325118d2', '\x01939f7dfceec6cd032c974b7ec10401517aa34c703f1fc9bc05ee803bb306706f7975804ed838cb7772524c5c90831dab2db53b52a1038436166da5ed72ae9d68', '9003938ccfe33af58c85ebae3d7d847f', 201, 1, false, '\x4b51199ae81b97ad', 42, '\xec3fc21a86dd75c5bf1ccea644fb7f64ef5e3d238fc423af6f702a0a9210d99e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 176, '2026-12-23T02:10:57.882482Z', '80cc94aa74444df1', 'legal_versions', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x016b103b8a8fa099c985b331d1dccb4001a2134d4279951c1c2be2f25bd70753d5a7723c161a4d61bae0e81956b284ac61d59eea27e642912095b8e5f46d8215ae', NULL, 200, 1, false, '\xa27ad39210329118', 44, '\xd51d27c0c7a92ca3238a46f8dfec86de9ff6649e3901728fb623e8a1c69d5317', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 178, '2026-12-23T02:10:57.897994Z', '80cc94aa74444df1', 'legal_read', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x0198e3bd04d538ff4aa3218ff824f731b2694c77403d36122f0a5689a095b1fc0aad0c8f8bce89272b325769a77b12fbd35c10b24344a4cb70768a424568ab153f', 'a2a37c1c7ce58d46dd6545fe95c3bf73', 200, 1, false, '\xa27ad39210329118', 45, '\xe5f7c3efb3663adb821388c987beb702349f2c4929984192a5ad9c4565abb023', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 180, '2026-12-23T02:10:57.914187Z', '80cc94aa74444df1', 'legal_read', '\x077666a4820e0856386d285f19a8b3bf218f83ba49a46a10a8b8b405f6fab8c0', '\x01863045413c0ddce2df9dc3c051aaec58b97618ff7e83d423c4f4c9e74e43d6bbc4fb990c6c8bda4fddcd47732b1751158f3a7251d86522ce37ed5c9f6ace8ce4', 'b017b35d3cca692e90569d878edea348', 200, 1, false, '\xa27ad39210329118', 46, '\x7477fedba545fb8c1830954043e0220f4f03b3c05b3d5d7376c356f4ca968033', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 182, '2026-12-23T02:10:57.924242Z', '80cc94aa74444df1', 'legal_versions', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x01f838a745db6fea9d67a3eae349258ce4686ccbe98fdff144a5d519485677599b2707fe30e9fbf398b8eecd428870163bd0d42a2e88042a61f439fc4a7fd74a67', NULL, 200, 1, false, '\xa27ad39210329118', 47, '\xbddfeef2c96e7d8aa34ba39ffd06d7bcb058f4c063457d78e35befac50b631fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 184, '2026-12-23T02:10:57.93155Z', '80cc94aa74444df1', 'legal_read', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x01c1939b82ea5e870f48ef367c6dfbecdaa01aa163e5a48e7a51a8ab7cda05e52639071bbab467216ef362584a2e7ae80a292d488da2c2f936d3ee40b785eee039', '72a0a66a681124e0dd79ad97bf7a3c0a', 200, 1, false, '\xa27ad39210329118', 48, '\x4ed82edb6d139f6fb0c17476e4723b573b5f3272b6eb46590e6950812b18c645', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 186, '2026-12-23T02:10:57.940653Z', '80cc94aa74444df1', 'legal_read', '\x4d1131ef57905f31d82b86e27c448731cbfe7728c42d10b3ff27173d88259f2e', '\x0186127cd94e3c4c34ebed7aa3f863254e3df0ab718095a3bd9dd4003c1f53cd505367d5916bfff818942585a8b1bf1b3668f5c8631066da8509443616d8a1f201', '6d40f4d94d3f2a85df078249f7990409', 200, 1, false, '\xa27ad39210329118', 49, '\x020cfd1d53f2d13e01c3e14612da7c31bf59a1ea9b34d5b966eac57ec806732a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 188, '2026-12-23T02:10:57.954226Z', '80cc94aa74444df1', 'legal_versions', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x013e484c3c8de684c9afbb1f02c0d9bb5e574ee679c9070fa8f606eb69ad73f013d32081b3e9ea1a8ceb0e19850896bb07022de213944275320edf25cc645b925d', NULL, 200, 1, false, '\xa27ad39210329118', 50, '\xe150557d52c477660987cef3c4b31e4776bf1fb72de6b538bf8223ed20dc3185', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 190, '2026-12-23T02:10:57.963976Z', '80cc94aa74444df1', 'legal_read', '\x634f56e4538aaabe4788044cedb9e78b60bb464fd2668d428330d027feb67d19', '\x01d1f1523359e9b80879c261b84266f3021025c9f6f8901d07e4c5fb0339f8e6733e9dbf5f60399ac45df924d29f868b1ba9275b99df0ae2ca64aba4741cb8991e', 'c1aacf67dade7e51331b68f1a3ba9b6e', 200, 1, false, '\xa27ad39210329118', 51, '\xbf7fd04212b54996f693e63ed9720102e3e6ecb3c109967dac444eaa775ec076', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 192, '2026-12-23T02:10:57.973789Z', '80cc94aa74444df1', 'legal_versions', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x015b1f2938d9276124d94c66ea4732b5ea965667c09c5fd9a475681cfb1333a25436f0f5dae53d7fbc139759ec4c9e345db1408d26a5fab02307f8f48882c4eb46', NULL, 200, 1, false, '\xa27ad39210329118', 52, '\x4ea4cac872874afe4ff2994a7766daf9c6699c0461550fac39cbfdcff44d01b6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 194, '2026-12-23T02:10:57.981769Z', '80cc94aa74444df1', 'legal_read', '\x1fbb183d6078212393d12179133b0a766a5116d612f570ad9a42c5da160fcf82', '\x01e8f955941aa5e26b3b7119a8df889adfed86530021075ed55044b31ffffe775b408a543e6fdb4abe83f91024080d5c6d90d4adf39bd625dc167b567943e2d213', '0532e18e2acf1ce15a3bc580cafde6f8', 200, 1, false, '\xa27ad39210329118', 53, '\x7096a985199cbe005206741bfd2e8a9fae2e0e78c370409d834d07432619306e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 196, '2026-12-23T02:10:57.992029Z', '80cc94aa74444df1', 'legal_versions', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x016b22548d751d953d69da58a618c719c910924a45c70b98b701d9d4d63b1b41121399be76297043b5c15c1890f80f64e3ae0cf0fa89311c11ee9dff14169d4831', NULL, 200, 1, false, '\xa27ad39210329118', 54, '\x72fc1087ebf60eef16f2bf529a8e6bfa415030240926a849a0210b3b5f1634f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 198, '2026-12-23T02:10:58.006715Z', '80cc94aa74444df1', 'legal_read', '\x5e4b4986f57ce26b82d7d36056e435635c167e13871f1c6fc7bb544e0aee7074', '\x017f9f46dfbcd7622f7b70ee215b20d9dc74b4adf22c759fa9c303b37c96dbff53bf90836f087e9f2fb244137c490314758cfb31f39536330c2603eaf0655a8a9a', 'b461586832c6706f448220dd26b46ffe', 200, 1, false, '\xa27ad39210329118', 55, '\x1f60061bb89f692c6d518d9891d4dce0e7f88e52036f5a7935dddd429fb71c11', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 200, '2026-12-23T02:10:58.0177Z', '80cc94aa74444df1', 'legal_versions', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x01abaedd8c0d1974a9f078b6215717ec6f103532d90c9e45a0a42a0ccac30bf272f12330937ec205d3caa893914c467c0cfbae38a4dac27be5796fea13ee24eb9f', NULL, 200, 1, false, '\xa27ad39210329118', 56, '\x26a681cb431a9d1ffdf65db799ffeccdf9d37895e2384ffd95a4d281f10e03db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 202, '2026-12-23T02:10:58.02894Z', '80cc94aa74444df1', 'legal_read', '\x115db79ec290b7ad7ca20e41d197357f169d00f0e88ddf9e91e5bf6e8aaec2a9', '\x018af81f07a6146264d50773d4c73c09bcaac71fb37e597d14e2686a3cbb213e7da3881690aec10b92e097fa83bd21c21e179f1ab9ffc30e6609e6205e24a39fa2', '33ee342f6265003df3ca75764401a02f', 200, 1, false, '\xa27ad39210329118', 57, '\x97a08baeb3d5c286ffac86393f0503b1a837eaab362a6f03c5c4765aa123ce3b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 204, '2026-12-23T02:10:58.039817Z', '80cc94aa74444df1', 'legal_versions', '\x2c87219d7f08e3e3b725d4523373764524d545562b58d6adc14000fa3fb782db', '\x01fb083637ff18f948b217659451ffda20d958e63676494cb7b06a8ee0b5cc7585a1b1057cb7d92e70e3b21f73e8fd69a5ef6a898285db14872f3dee54504dfe0f', NULL, 200, 1, false, '\xa27ad39210329118', 58, '\xb823437b0d08a0a5699978853a1a63b03436edea241c9acfb3e3896b91ace515', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 206, '2026-12-23T02:10:58.051255Z', '80cc94aa74444df1', 'legal_read', '\x2c87219d7f08e3e3b725d4523373764524d545562b58d6adc14000fa3fb782db', '\x01391b546a4343901962689f1afef0dff66681cc9edfe594eca78f16d69e05a90a2829cc4d55f792f7691461aa6ad446f5ce879f8e5688d84fdfda22e0ce8eea2f', '247884dcb08ab548ef977d49208e42b7', 200, 1, false, '\xa27ad39210329118', 59, '\xac0709f4d3ce4eafa6ff26cfe3214db801e4fa0745bb67e81ff94e95b162318b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 208, '2026-12-23T02:10:58.063419Z', '80cc94aa74444df1', 'legal_versions', '\xb4a92574e948d38a23e106d1058c239d8241ac8be3200d966b01621a5f4b6de2', '\x01e6b3a2a462354da9ff4ff8086c7d9bef81f73b6a6bb4a161611044e9ee032e6f027943ebf3d032b66095bf03689d4568488743e6e09e5608fcb6db7f011d3b5d', NULL, 200, 1, false, '\xa27ad39210329118', 60, '\xb72315b74703d57fe6b72b0672aa32b1d84d4d3b2e5d626837cdf8c1ce99b2dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 210, '2026-12-23T02:10:58.072702Z', '80cc94aa74444df1', 'legal_read', '\xb4a92574e948d38a23e106d1058c239d8241ac8be3200d966b01621a5f4b6de2', '\x0145e4def6bb276c492da4062f71494e1c450dbf64dac285b3415283637539210604ab476a8e199c2a2e24ce7e6124e420b04253829640376dab93d9c093128de8', '29bbb57e99fb006c4af581f6a7526b96', 200, 1, false, '\xa27ad39210329118', 61, '\x615416df2b83d79fa15ad9c19a45214e45e29caaf00993cce312f0db097ed768', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 212, '2026-12-23T02:10:58.085902Z', '80cc94aa74444df1', 'legal_versions', '\x85f1a2925e73c27da22fbc9491b347cee87b3a074a94004c7427135f7ba7f8a1', '\x0149269409a55702cc8c26e1e82adc523ad68c1810003ea89652cf14bc2abd146c6104dc51dca47b447d31fbcba985e426b620dfabcb9d79f4b15a4392e124912b', NULL, 200, 1, false, '\xa27ad39210329118', 62, '\x0450108eafeb0bfd24f182ab2bc84458b33df830c2e7a8574b140805e17ff7e3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 214, '2026-12-23T02:10:58.097764Z', '80cc94aa74444df1', 'legal_read', '\x85f1a2925e73c27da22fbc9491b347cee87b3a074a94004c7427135f7ba7f8a1', '\x01df112c424f1f1aacb68f70707aab93ee9a77017f24e8ae168a1ffc64d06e49a6559060d646130f30819f07abbf26a3debfa8ae227331bb6170a77053ded259bc', '43ecc35d3b98c7c0e11f5cc77c0f60c1', 200, 1, false, '\xa27ad39210329118', 63, '\xf3e191af982fc6581f7cc40db79e65e6605f3ef0caf8ab1f94b1d4c601dcd514', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 216, '2026-12-23T02:10:58.108823Z', '80cc94aa74444df1', 'legal_versions', '\x07767877d6552a8c13d21dbf012feebd2218aecec07e523b41358c3d69e38593', '\x01603d00c68729804702a00f95eb5e7e53ef1d58d428de0e3473c5d576bed757a1222a01d1081b7338482384e4d3ba0498c8ef8ae484b4e28444972efc579749c6', NULL, 200, 1, false, '\xa27ad39210329118', 64, '\xb4cfb59ffdca96a00accd3da44e20d14fbf8ad56afa7e1ad281443a0fe3ae7cf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 218, '2026-12-23T02:10:58.117017Z', '80cc94aa74444df1', 'legal_read', '\x07767877d6552a8c13d21dbf012feebd2218aecec07e523b41358c3d69e38593', '\x01190977c0b8c79f0b28e43c8c89ebb8d8d123af6a564d623aa6e304bac063618237bf4672707fe6591537c6dbf5c923bf2a06de72ac570f35904090a5986578b0', '284eba75952a1483905a4d6823b6a967', 200, 1, false, '\xa27ad39210329118', 65, '\x525074afee26e0e73bea710d1937cce863d44fc9565b0e497c131211f7b3499d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 220, '2026-12-23T02:10:58.13388Z', '80cc94aa74444df1', 'legal_versions', '\xaceeed4d8fe2bf8221f6c3e6824dd9e579df6880d3b72108447b9758dd4cd2f5', '\x0197f69aaa37c69a8fc5920b1cb50bef308dcf577d9aa3824b53a8af9747e70ca18c36f60b94023780a6373a5967427fe5aef8d91268995ae727bb24beacf5ee67', NULL, 200, 1, false, '\xa27ad39210329118', 66, '\xfea7959b8b16fe13cee7eec8e37bc5dd2862002be4438c4f274abca020187b06', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 222, '2026-12-23T02:10:58.143937Z', '80cc94aa74444df1', 'legal_read', '\xaceeed4d8fe2bf8221f6c3e6824dd9e579df6880d3b72108447b9758dd4cd2f5', '\x0116a77052b917de9d2c93d0033003f58c5de003418737c2eae435eb1277fb8b8436010ef2863f3c4b1962884a36f8ead19a7aa7abf7ba33faaf6f6067f0b870c8', 'd64a09bbc0a2e418af67ce35bb120036', 200, 1, false, '\xa27ad39210329118', 67, '\x64926ffb947cbbf9cf45e8f842177f628f6713cb79af1b447264a7d1baa85fe6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 224, '2026-12-23T02:10:58.15818Z', '80cc94aa74444df1', 'legal_versions', '\x661a111ed49dfc7b20c0da398aa3b4e02c12c0d6cf58f4231a46e60ac934ca15', '\x0127edf2ac6c5480dd7898ad9ed914f6cc9a1f2084a83718c67118c3aa59ba650f3f9a6de8587ba30b38cd14437ce9fa385a46561583cb7623a5a33640b47d8c7b', NULL, 200, 1, false, '\xa27ad39210329118', 68, '\xcac8b9a5382d3d766492deb9d61a178ef7c90b2dfb280f0d9840915a509c321c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 226, '2026-12-23T02:10:58.169219Z', '80cc94aa74444df1', 'legal_read', '\x661a111ed49dfc7b20c0da398aa3b4e02c12c0d6cf58f4231a46e60ac934ca15', '\x01bae20993a68df6557b70005bd901c017bf421f78d6bb95609c9a52b76326df32ed0e36b238981163a9dfbd391ad2f185629f5ffce3a334532c279a7d5d1019d4', '243c99670959c047dc2357fe3dd82d1a', 200, 1, false, '\xa27ad39210329118', 69, '\x88b38978d1e62c2afe9a7c9d24a69234254a7b8e974eaff734a1faf36fcaceb0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 228, '2026-12-23T02:10:58.180271Z', '09bbe366bc5278fd', 'legal_versions', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x01a4c7731c47c3482cc33b8274678e482f41d84d66218a00aff64f85dc5a8a1096d9d6c5aacd2a411b18c9ca1d7aeaa3df7d4f63711153d613cacfcfd53ea7b1ec', NULL, 200, 1, false, '\x4b51199ae81b97ad', 43, '\xc21e4f9503f8ecc7d92905d44e3b2e539250c4b5dac3cdd19bae3c12c036669d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 230, '2026-12-23T02:10:58.189431Z', '09bbe366bc5278fd', 'legal_read', '\xb34673d1cda5dca62aaf96d8eb253d71094cae968d5e247f50fcdf31e51a252c', '\x01389321c82a50cb6c2941f135f86c13b1d7b5f96198cb0bba84591cf55a3fe45e88e8316f5ae0aed1306130148c799f411a467eb77f35850399c3b0789471dea5', '279a77148a35f7710cb4f855df34a0e6', 200, 1, false, '\x4b51199ae81b97ad', 44, '\x0b78fe13d48fd043db94727193db97e317ff6b4d09cccdf015d3f1712ca75ef5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 232, '2026-12-23T02:10:58.207953Z', '09bbe366bc5278fd', 'legal_versions', '\xc4f8035d0df1ee87aff951c76483f0b2e5ec99d277a02c44d7234c0cafd66fb6', '\x0180bbd09a0e120498a4a5ef95508500754197a95ae874340fd27805ace4d99feeebc068c5e0127d55e49c61b2272458c2aa2f133062a39652a1f7f3fcafc5d7d7', NULL, 410, 1, false, '\x4b51199ae81b97ad', 45, '\x5897fa74af288a147077cfd95e29fd0019a77dcd7b39e7f8aac5627f9f581ab2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 234, '2026-12-23T02:10:58.220227Z', '09bbe366bc5278fd', 'legal_versions', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x01544102e85e55bb9a4838053ffc1d7cd1cf918b9f2f9cd323ebf49125f90faa7408c55b65f1941586e751557ec6b7ee80070945993e288a0fb02b7cd2e03afa44', NULL, 200, 1, false, '\x4b51199ae81b97ad', 46, '\x706f6499552555a82d464648f45101e3e7ad0b33ec8ff651491786d104dbdfd7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 236, '2026-12-23T02:10:58.23233Z', '09bbe366bc5278fd', 'legal_read', '\x490b163fdfc62b7aea12abf2c9f8427b694ac657440d4bb7fe137697a3167c8f', '\x01bc5aada92c1f8c05515333a660951385212adffc82c042b7e306c2d723827f3e5bec78872a99effa94e2acc867882f9890a6af42ebc27a0edb71d91b31d647b4', '39ed5f358ba342e649ab57a95feb9c8b', 200, 1, false, '\x4b51199ae81b97ad', 47, '\x1853c086d0b02e57e3bcf768c2023d6b24a67df7cb9744a760594aa618df786e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 238, '2026-12-23T02:10:58.24947Z', '09bbe366bc5278fd', 'legal_versions', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x014185876d2270298e709dbb3e0aa2c0e0c9f73e1da1a91f0670bd94542ce8c7b4277e3884ac83a742a317d20ee48029f2d7e56f131263b26a34c18c993b8c2754', NULL, 200, 1, false, '\x4b51199ae81b97ad', 48, '\xab8582e6afa5177b72761aa5e7352b85b2021dba0e9e78df9bca8ef91f60640e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 240, '2026-12-23T02:10:58.261321Z', '09bbe366bc5278fd', 'legal_read', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x019f68f018d6d1eff374823fef621abbe215bb523a6cba65999ef39b379c13cdef7384262a24866114185e14bb3b53e56cdb1d3ccdf9e8370e9873cf0f650ff714', 'd01ce7597b02fd040363c4c4e0b8ccaa', 200, 1, false, '\x4b51199ae81b97ad', 49, '\x488a48c83484abdb3784e1b63dc477d3b231cf611efb8fc3d0806efe72f495c6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 242, '2026-12-23T02:10:58.275883Z', '09bbe366bc5278fd', 'legal_read', '\xce1c47737195ab12b7053b22a8a446a3fd18816501c04dd8bf0c03922ff506f3', '\x01bc79f5036ea3b6d6a6b1d175aa3f2018e236ec5b4e1a6fcf6dcb2ff198d6e9a432c0641c0924968d004d28f32f43d73ae250f41d5c274c52d7e075e7bd59ed7c', '1e42f6a4cc38cdb3de719f1dc1105d27', 200, 1, false, '\x4b51199ae81b97ad', 50, '\x3ff9b49b21338e895d74f1db3e639b3813e239d014993a8514a0ca54a8e423fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 244, '2026-12-23T02:10:58.286018Z', '09bbe366bc5278fd', 'legal_versions', '\xf56b4730d1ab0b34fdba76411e43f062795cd6d828e511c42ab8d141a1672c26', '\x01e0ae47ccb0b070d981ed3c2e301e641e1ce4b91292b4951787e2771e220a7b481259ec68cc74b9c3a1b56dc410788e8065a04cdacf2a4994225c20f4cb463424', NULL, 200, 1, false, '\x4b51199ae81b97ad', 51, '\xa0cc58b3da3e9350110a3f183d0480f0fe14741921565b9b857c06a463dd15ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 246, '2026-12-23T02:10:58.295606Z', '09bbe366bc5278fd', 'legal_read', '\xf56b4730d1ab0b34fdba76411e43f062795cd6d828e511c42ab8d141a1672c26', '\x0178c783f4f856645dca34bb491df41078e7ecc796f8d848c24236a0a7941ad91669eb1b207c19039cf97c48cbafe916304322510b8b0a1270dfb82dfa344958bd', '7c947407558bac63a59383bd73afe3dd', 200, 1, false, '\x4b51199ae81b97ad', 52, '\x5c463700ac4cc4d5b2fb9ec17699d75744b4f53f06a593b6f14239f8c6cd8de2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 248, '2026-12-23T02:10:58.30832Z', '09bbe366bc5278fd', 'legal_versions', '\x55946a095a72c23ae653922b6e67958006b6e7d9207bfcda9fff1b58000394e2', '\x0198c42597590380016f852ee1b864436b347d175b63b8b2526aa283be66b7037fff5cc7072a6d1aa4004f3ce7f3ebbfef794bf7000f83741e784daa8fc48775d2', NULL, 200, 1, false, '\x4b51199ae81b97ad', 53, '\xc032025f81dc3c6f281f23e9c20dd84db8640fc0e57d2cacb2fd3bce293db06e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 250, '2026-12-23T02:10:58.318362Z', '09bbe366bc5278fd', 'legal_read', '\x55946a095a72c23ae653922b6e67958006b6e7d9207bfcda9fff1b58000394e2', '\x018b1949d7e18f3f5d2bcf39449d9f82912a38da3948a80d14aee12d605281a22acac8549144a733b02b97548c80f7f5c919f5a7ae1adde63e3b982086711a4119', '2e72fbaf651c7222f1068f998b7f9847', 200, 1, false, '\x4b51199ae81b97ad', 54, '\x07683aefbacdd3d7bd84b523721fd37689ee7b296f464b112e2ac97658c5244c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 252, '2026-12-23T02:10:58.333946Z', '09bbe366bc5278fd', 'legal_versions', '\xff34316a737e2f560fa5e64bf3c546bad6395fb7478ca29684329246a4816b16', '\x013101e9f63f4b1b1cc0503509964fd91bb7e619f7f6e8abb14bd976556e4e39b958a595dd097e2af77985acb8c74cb70d22b21fae41443e3fff4e61443ca7f9c3', NULL, 200, 1, false, '\x4b51199ae81b97ad', 55, '\xd40f29dec2d6c4bf9b499ef4aeba11e3639d55b77d925c3cfd5faa9306165def', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 254, '2026-12-23T02:10:58.349201Z', '09bbe366bc5278fd', 'legal_read', '\xff34316a737e2f560fa5e64bf3c546bad6395fb7478ca29684329246a4816b16', '\x0128b95b0ee1f1191ee08ef4af8a2f4cc45242a2a7ff0f2feff8ff1ac70fed94b54be968eca78622972fd37d0f76bb2e415ca7eaa9b804db3fdbc97bcf2b54d5d4', 'b025a978d2ea9acf44b96fbac8e20db0', 200, 1, false, '\x4b51199ae81b97ad', 56, '\x9a049c03b298e1b9094bbbaecba7e13e33bd9d5d8e08c3341397862ddb50735b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 256, '2026-12-23T02:10:58.362942Z', '09bbe366bc5278fd', 'legal_versions', '\xdfb7cccb4d8ce13c3d4cc4ab6deba18b38ef79b7fbe5c580642908bbc0fb7d99', '\x019df655ff1439bf08b454a2a16d53dee6c7229d7ca276545bb147fa69eebd67b4a369bcb30e767d40e6226f8a1561c09665964d399b2a6fd18218d974e8acd295', NULL, 200, 1, false, '\x4b51199ae81b97ad', 57, '\x87990f5344d1d75009d6368e54c011770a6051c137a81aecee5a5e28434ba104', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 258, '2026-12-23T02:10:58.371728Z', '09bbe366bc5278fd', 'legal_read', '\xdfb7cccb4d8ce13c3d4cc4ab6deba18b38ef79b7fbe5c580642908bbc0fb7d99', '\x010103c1b5f85a094c212037fb3dabb7de1bfc7f72b12bbc6b4444c4af17967c03258e6fe60ac7a5c9c786ca51c290fd41db13d6a69ca65f10f8009f9e2fb85539', 'b7d93c42ef83e5960fe1ab66ea305998', 200, 1, false, '\x4b51199ae81b97ad', 58, '\x8263da5e8f72dd6dfaad216d8e95a5370b783cdc4c2bacdb2154341ff3916fa7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 260, '2026-12-23T02:10:58.386846Z', '09bbe366bc5278fd', 'legal_versions', '\x87fe89d7dd9a65fd71a8acc7d0241fc1c34f6099c19220886105198da8807315', '\x01451e5e42c991901e95118af6aef4062a307bdecaf5f30c8d517c4de404d0b5afb4ad0902ddfdd98021b2b2d90d75f79c93c1055858a6da9a7f6f8bd15f4bdbf6', NULL, 200, 1, false, '\x4b51199ae81b97ad', 59, '\xbf8e3884a05580131325cf0ec3a9abb8f3b6fdcca9a332a3ef2ab2a66007b34a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 262, '2026-12-23T02:10:58.400617Z', '09bbe366bc5278fd', 'legal_read', '\x87fe89d7dd9a65fd71a8acc7d0241fc1c34f6099c19220886105198da8807315', '\x01920dbcec10eeb23a3ba8a6367ff7af4fe6409f88f04037776904cd8e401b6095a0b21277a57faefab126a7fa133047eccce015a02a38a9d7140b5deb59dc3ae7', '1490c8c8849b7654d7a6abe73ac05ceb', 200, 1, false, '\x4b51199ae81b97ad', 60, '\xc0dca89ddeb764642de8b8d7a9d4444ebf12d68f8199266fcf8d6679c2d459d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 264, '2026-12-23T02:10:58.413293Z', '09bbe366bc5278fd', 'legal_versions', '\x133787571643353edf4384ac228475def53019349f0b8476b9bf4e2fc2299d8a', '\x012313b59ff7884fb5bc9e2f19420e8251f3bffe4ac32cd5e045d2d2e034e6bea2075678ce0021d5b0a7319d24c2549a9f4061e516d2aa9e6b8c8518182ff2b64d', NULL, 200, 1, false, '\x4b51199ae81b97ad', 61, '\x9a5e7c746293b3f25c1857fab571c8c4ac2f4cf2523a4d651e93b8e91719babd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 266, '2026-12-23T02:10:58.424707Z', '09bbe366bc5278fd', 'legal_read', '\x133787571643353edf4384ac228475def53019349f0b8476b9bf4e2fc2299d8a', '\x0154304cbfcdd1c7a9d780b0d1757bb5b872ad503ada10e7f6ed20777f9eb9a444b4f13075e0e2f91aeff855c19e55311d93c1ca34b6761d9e75e4b9647500aeb5', '58897a3be8bec40239491db9e19d3749', 200, 1, false, '\x4b51199ae81b97ad', 62, '\x3bdfbf6288e24949036bf11bbd6b5f77ff9cfce72c0f558403e2328aa2e544d1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 268, '2026-12-23T02:10:58.438769Z', '09bbe366bc5278fd', 'legal_versions', '\x79f48f21a083c9bcccf7aff1b09d17ba1f340c513561540e639df9d41f2b019b', '\x015945828048853b951bc1071ff80a35621e4e779c587ded27e66f655556846e654073050168ce9c4f570af86049bc561f9ad158c642f8a0426a7d023be9b872e0', NULL, 200, 1, false, '\x4b51199ae81b97ad', 63, '\x8eaca26a41b80fc1fcd762dd915a87ebd1d37d3437c7817437dc0838569cde40', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 270, '2026-12-23T02:10:58.450082Z', '09bbe366bc5278fd', 'legal_read', '\x79f48f21a083c9bcccf7aff1b09d17ba1f340c513561540e639df9d41f2b019b', '\x01ce9ee21bacdf4c8b96db294c4085b628979ce500f16bb780ea85b3329c8efacc054aa293924f046a797ab70360be76dc04bb6faf811987936ddf37d635a6422f', '7c9bdea0323bde7b2520c0a49f2e8ad3', 200, 1, false, '\x4b51199ae81b97ad', 64, '\x09af2aae0ed42c0bf162c3c56c98caa2e2c2bcd95836b4f1ce2ccec6265c5e03', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 272, '2026-12-23T02:10:58.465783Z', '09bbe366bc5278fd', 'legal_versions', '\x9ae130c37f8c7f4a7657534c43cbb24092f01f485fb2b42221716b48325118d2', '\x015d321ec48f4eabd697c9547d4d3bb3a9df0a3348d505ea0dc7df7f2b9ddde655a51ad5dc7793e9675b6e44c58fd470ce7f79832fcf23fc97e0f40f2ce7430bc2', NULL, 200, 1, false, '\x4b51199ae81b97ad', 65, '\xc3ae2a7ae684affe145f06b06b0deb694372dc9d4569c63dee384f62b5540c80', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 274, '2026-12-23T02:10:58.48202Z', '09bbe366bc5278fd', 'legal_read', '\x9ae130c37f8c7f4a7657534c43cbb24092f01f485fb2b42221716b48325118d2', '\x0175ae7d52337149d7cf39786f2b39e8db92a1d3d8a22a936efc091c18bc5eb7524ec7d9e3d23ab6628b0a3974f4ada5bc8e0d85a945d55772c0845f2560789d55', '9003938ccfe33af58c85ebae3d7d847f', 200, 1, false, '\x4b51199ae81b97ad', 66, '\x20bd19d6f143c25e3cf5928e368a95c13117187eeee39f8d2e7e98454b70551f', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x549a434690187de90b6aa903aa3976d9', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xa27ad39210329118', 1, '\x01313427d4e39151fc1cbba3cd8467bbe0af0ccad9013c529917bb9ae8d97ec85f5ca198481fd4dd48934124287a874b1d9e5935821c1a9ad134e5b740');
INSERT INTO vcon.audit_key VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x4b51199ae81b97ad', 1, '\x019d584c60700d276e7582b7ffbb5d6faf6180d221898fb934e81d3ca55052cc61f315e6f36824d9afcdf06736133df58a7218ca33ada25a8dabdfc604');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x7d9e5f2c4a66ec70', 128);
INSERT INTO vcon.key_use VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xda3137b9c3438bc2', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', 2, 1797991856881371000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', 4, 1797991857154241000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x0c0e3cee284d6a9b', 2, 1797991809579569000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x12a9359c0327c5b48ecb3fe7936d6554', '\x6a93f836a462a8042ce0894906d1fa46', '\x0154fd40372ba6e8e15ac2d4fcf80e5418971d0f61bba94f4cc2d10ef16c0e44be8138', 1797991842720608971);
INSERT INTO vcon.membership VALUES ('\xf826279d0aaa765eb59cc2756cf31162', '\x549a434690187de90b6aa903aa3976d9', '\x01ad221197e1d3cd21ac0af1f280b7021a681c8d57d65b30978972210b2d9bc6bb7c12b7', 1797991845649234031);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x460bf848a0614ff5cee7efc223264fcd', '2026-12-23', 12, 12, 7401, 1797991856478852218, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xc91d7f93e83b0e89f1d85fed365c0381', '2026-12-23', 10, 10, 6237, 1797991856910732482, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xcd6847ae6ebdec28', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-23 02:10:03.978505+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-23 02:10:04.031503+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-23 02:10:04.039945+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-23 02:10:04.040741+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-23 02:10:04.043604+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-23 02:10:04.047887+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-23 02:10:04.048677+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-23 02:10:04.055459+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-23 02:10:04.058589+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-23 02:10:04.05925+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-23 02:10:04.060546+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-23 02:10:04.065202+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-23 02:10:04.071801+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-23 02:10:04.074843+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-23 02:10:04.07811+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-23 02:10:04.084716+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-23 02:10:04.088049+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-23 02:10:04.093205+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-23 02:10:04.120308+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-23 02:10:04.121259+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-23 02:10:04.121952+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-23 02:10:04.124434+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'c2a4fc103664829edfba4bfc157eafdb');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xbec94eb9d86ee0646f3bda748d687045f8ee0947073390122b1a0d1b68a28148', '\x011004146893b930b9cc08cc34d75a27284d5f98aa8073bd7bfda8561860ee016ce03697a5', NULL, NULL, 1797991809604242000, '\x7d9e5f2c4a66ec70', '\x0177ce5cd5fd5856e0e0e130e52c0723e927a39b16bdcce1cd735609e5d9efd80c4860b5cbdad88290b018fe7ad28482366b13cfcc2075e69d1af877d9', NULL, 1797991809604242000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x95066a69eac3d4f3a7f49e982d29ec23142d9e4cc59734b2db776eb6c7c64f39', '\x014ef7f5f7e043f58d11c992c82693cbf4709daf38dcf9f8528214dd0f3454ee1d68a015e9', '\x012d13375df8a709529b7e33a9ae5428a4c28c7427f760d2ddb30344927373', NULL, 1797991820662027000, '\xda3137b9c3438bc2', '\x0190d10dee969c029f278cbba22fb986260b13831c8747b612265dfde89367c09d3f193777000211dd921e0401603037181182d144d655332de19a3703', NULL, 1797991820662027000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x7b297ea26dd0f43d');
INSERT INTO vcon.tenant_catalog VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xbff34c5981854c4a');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x6a93f836a462a8042ce0894906d1fa46', false);
INSERT INTO vcon.tenant_lock VALUES ('\x549a434690187de90b6aa903aa3976d9', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x9e03603ece23d1293b5ce777f3613aa1e148ea3ff5a2b4978c65a9e78c32bd49', '\x019920eb374f3f06bc15883d038166743272e0f948347af934479fc91b25bbb943148057c4ad3a8e5fefbdad78', 1797991849277237000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x12a9359c0327c5b48ecb3fe7936d6554', '\x012df668ad7c4a7d75d72422abe4293a0d7037e743b532184e8d05761abd826eb51327af852e989ef36b8c', NULL, NULL, 1797991836950688873, NULL);
INSERT INTO vcon.user_account VALUES ('\xf826279d0aaa765eb59cc2756cf31162', '\x0191554f65fe1128353844e730be0204288a16c538925532d847c789e61258d935c9203f0e09a559049f1f22', '\xb47a657d9652eb7630d985f9e15ccadc7c7393edf5f73649c5342b2a1c91f306', '\x010a9f7974c3131539e29e39bad3e24a67deec6cb698ca5e47f1311a46a7ba549c8a6281f6229ef1ece4f0a015c12aff0db03d923a6089a99c6f765bb824c8ac', 1797991839961405881, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xa0b6b2a556ab563d956d83f11c2e801293dc6890ca8122215e724cb93292b2f4', '\x0130842682a66bebe073f952f1fe15526d205f1a0a8e2a39aeb94850e36662a599e1dc68baf715b11fe5e90fb6', '\x247884dcb08ab548ef977d49208e42b7', NULL, 0, 1797991848813604000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x548c329e5c2884fc52bb4e343834520887048e5a7e5936fb2e96f0f0bbc60bad', '\x012fdbfb6b5a31cb046db8f4c333de3dc09477d657403aea06084f1d48ee6c26c0225a687766fe6e454e453bdb', '\x29bbb57e99fb006c4af581f6a7526b96', NULL, 0, 1797991848843898000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x825a6b672d25577816739060210bef5a83b3da8a0b615bb4ff1d4eab9c8b434f', '\x0142026f53a6e10d43b44f8d71abcdcf7d8f2f87796a15c64fcb56777e89ece8050fcc113367c7be032160d44b', '\x43ecc35d3b98c7c0e11f5cc77c0f60c1', NULL, 0, 1797991848863173000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x6292b96630c2733f8dbed882ef265dc5ab638859336ab2601d3062ef0a8fc4d4', '\x01affbc2a3b1219b5daba5472ce65fba344dbb51aa6cdcdb8ea5493d29588a506b286c6c321703613661c2df6c', '\x284eba75952a1483905a4d6823b6a967', NULL, 0, 1797991848910273000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x90f6a07929baccc572e1c7df798b840c0ea50ef46c1f8a6b9e77894db275b5d8', '\x0150d6fb3021e20352fb91fbc62daaadaec3f5e036e19d25ba0ac65cb6a7836739620b2801e5a001aa80faec9e', '\xb017b35d3cca692e90569d878edea348', NULL, 0, 1797991848657927000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x33f5757d9ad5848785a2cd77113ef5994e54b2a7f4e8f3cebd65ef537f506a54', '\x0121dc7ec29666d62bee6c1375e48403e6e26b64505eb64f38477483115d45bec6f7dc3fd07080e88e13b04492', '\x6d40f4d94d3f2a85df078249f7990409', NULL, 0, 1797991848681980000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x92abbf5107725fff3451470a8c88d0182b78f11746be6cb423ba3bacb11ab1e4', '\x01a16e67a70e48f8ed5a93f17ed7335cc5a4aa4e894274653a289b71118415dcfdb2e35cb0d66e45a750bafa9a', NULL, 1797991848977719724, 0, 1797991848720951000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xc84dff05e8c02ef811e09a532798103cb21f7b1f49b97367fc2c428137bb7143', '\x011020b41a951414f7f0b4e1fbaa273ecd2950f7de9adbbab056cab7bdf58f6957b1267a711992a28c4d3c9312', NULL, 1797991848994040332, 0, 1797991848753649000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x317905ba634793024a4f5ba69c7e625bbdb21f3f832822c09e82350fc550bd9c', '\x01b385912015686d7be5c7cc6f9193edf03ed4fa6eb02ec63abd8ae792c14ac6eece078866a2c3b0f91f71cb80', '\xd64a09bbc0a2e418af67ce35bb120036', NULL, 0, 1797991857792256000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x14e6f695ec591d301743124210a46118169a569cd7b1e7b6727738e9049b4354', '\x0163c49ae9d1712c09614c1d55af25d4a96640c0ef1c3cf4e644f4aeba4abf25bcc3e790815d855dd1ca9dea4d', NULL, 1797991849016001182, 1, 1797991848774826000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x22996ec4f6e7dfc6474636be93b6f4fbd1fcc1b5070f85abe4f508ad3e27c948', '\x01b0b72e1fff8dc4483435e5bc98bfbd8d4621503987db86b599e0e109e8532adf7673a3926b09cf88343aa6a0', '\x33ee342f6265003df3ca75764401a02f', NULL, 1, 1797991848795946000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x4f57a54176b57400f961178c58834139b45c8fe031599b423bb48853f22e787b', '\x0104fe608c0e9233ace038a4d5b6f3bfa6543ae448e7a22f04db83e63fd36dd9d0ceb62366868a6390e3a3f5dc', NULL, 1797991849345549212, 1, 1797991849093701000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x673e2eeb605f7fd6dea460333cb441b68d05c1c32620aca5afcddd559232ab0a', '\x01e70fb203fbfdbb9206513f82a45f8b1157fcd4dfc1347dca8bc4072e722533ffeb5c781aed2757a592743d7b', '\x7c947407558bac63a59383bd73afe3dd', NULL, 0, 1797991849144829000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x730a9e28770c33b908507561c5d660521e1f879c9e7388ab9749a6555439f80b', '\x01b74351466b1977bc120d8a253d0b756618402ae6a43afe4ce2f7cf2363c11ddead664afa851412ce64559280', '\x2e72fbaf651c7222f1068f998b7f9847', NULL, 0, 1797991849160129000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xbd14feffc585b39240f04968c70279aaadbb1c1c74c3a5fa508ecc6f813de74e', '\x018e34b2786e3043a817d183d026e6a200d9baab4e643e288b616cc39b4c8a5ecc63c7be96b130b5fb12ab70f6', '\xb025a978d2ea9acf44b96fbac8e20db0', NULL, 0, 1797991849179629000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xcba50410ceb01da12c27ab3fe427e611ab4a79cfd57fbb4e399c0e60fa20d0ef', '\x01c5eceaa0878562c004d3b7d0e6d787dcce7711ce124cdfad29b381e07d0d7a3d341d1225ddc5b8b161b7a6e8', '\xb7d93c42ef83e5960fe1ab66ea305998', NULL, 0, 1797991849199572000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x55cdc48dcfe47d6500ded1e0a7a0622c4fb5759e85aa83585739030ea4636c21', '\x01e8c92015cb2a293f37ba9bcc40070d35a09ec41dcef2c57e701ac8b18dc27fe4cd3a417e84b7f11283038398', '\x1490c8c8849b7654d7a6abe73ac05ceb', NULL, 0, 1797991849217974000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x2c0ac8f80f64f4bedb1d7002f0644e718ea3e2a18dd7a98ff67a13968334f463', '\x010c3a41614e377812e6a8920de2a5e43af2ea83d27175aeab8070c5b53326ea88b42d683ca8e76c0134e40f14', '\x58897a3be8bec40239491db9e19d3749', NULL, 0, 1797991849238055000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x90c9ae99d4fa8c603a6929b9dc927d3d2b4cc5ee3ae11e859e8c2e6995309b8b', '\x0146eba7c8cb99d35838e8a0b32216f1469aeb67c86b17c14cdce2377d1ae63e044d96e7f1d46303c118d56f31', '\x279a77148a35f7710cb4f855df34a0e6', NULL, 0, 1797991849052063000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x29e049c82fe5b853a2eb3bad77be79a486fa6447bb062feb519a33aba2a97278', '\x012b3fb9f89ce3e07ace28d4efd20460aefee7d5f16ca6846f9106a3dfd93d1f9084dad1708938b96576694d55', '\x243c99670959c047dc2357fe3dd82d1a', NULL, 0, 1797991857822706000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xa741513a7b1a1eeac07510851e80264ce8ceafd8ea2cae22ee1027706c023dc2', '\x01589086ce4ee7df478bc924804746e0188ea389b7f23ebffc501735e9240840bd73f1913927cc586bef30a680', '\x1e42f6a4cc38cdb3de719f1dc1105d27', NULL, 1, 1797991849124346000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x867904f63dd230b9daab873d90248a1f206ac681ec6e544d3ea85947c8585cc3', '\x0104223c6078b588278b95a109b392710e5219b4b71dc2818da883e898b5a4a818b405c0aa57d773eff1a64552', '\x7c9bdea0323bde7b2520c0a49f2e8ad3', NULL, 0, 1797991857857023000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x2a0656b31ffeb03a4da720dee08d70c38007083bd24397cb974c7ed481bba55f', '\x01c1283f0bd6f4a7c10769786296e69d0eba5e1cc3427e5e32a84eb61278c8c22bf137f9fc1f8a5a4888261925', '\x9003938ccfe33af58c85ebae3d7d847f', NULL, 0, 1797991857872549000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x39ed5f358ba342e649ab57a95feb9c8b', '\x4f57a54176b57400f961178c58834139b45c8fe031599b423bb48853f22e787b', '\x0138115650fc4107e07f76c0dd6c6cd3829963d1a31a02f32992b4d4313650419cda33bf45', '\x0195bd14804b8c2f586edc7356f9cdb15afdd389e8ece336f751588da4d3', '\x0140c2d49efdda2acbc929d21695960951f4b9ce807425b1f54b150322a51dd8b6ee86ee9a', 1797991849093701000, 1797991849345549212, '\xda3137b9c3438bc2', '\x01d18372015a821e55efea485dc1935969544a19ee9658b5f2fec65810097afa50aef5e49c6fa069cc383e516ee59ed33f91ae5f95f6bce3cef42248ac', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xd01ce7597b02fd040363c4c4e0b8ccaa', '\xa741513a7b1a1eeac07510851e80264ce8ceafd8ea2cae22ee1027706c023dc2', '\x016489c70b0f387df99d6f90799d3320ba987959e71e943ac552264bd6a156357aa0f5c6f0', '\x014eba5deddf42fd1e4864446c8a0a624c26e22e5614c1f9037c657be421', '\x018e583142a676fb92429e6fa62ed73b6933486d09be6df4575ffded648213a80e922e13eb', 1797991849124346000, 1797991849377603000, '\xda3137b9c3438bc2', '\x0183be605cb1fed8f5f8f8e837bde594d4173aac20754e49e56bb8a55fedb80cb0d8d1bd4283f2c604e5f762778ac7a7908327bebb1c0e7fc3577029c6', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x7c947407558bac63a59383bd73afe3dd', '\x673e2eeb605f7fd6dea460333cb441b68d05c1c32620aca5afcddd559232ab0a', '\x0111ad5bedb7a46996d9deada6b23eee320b1f3bc54878c1ddd6b8c1808b211a264be9d441', '\x01c0536bc9235dfcc6c933d8db4979da20b3b5324b62db05b2dc81ee995e', '\x01b89c967a567ef06dc6f211e18929cc2d295f3608ec02122c77559449c67bb6f98a3b99e7', 1797991849144829000, NULL, '\xda3137b9c3438bc2', '\x0103c0651c4cce58d09775dcf2530d640320fc8e76d7acfc4bf46f540b3a55021975bf74f6992b1a7f13d7aa0557f3c9a0ecf9931c7ccc57dada594133', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x2e72fbaf651c7222f1068f998b7f9847', '\x730a9e28770c33b908507561c5d660521e1f879c9e7388ab9749a6555439f80b', '\x0143bdc3a98cd387c7d0285d5913c49bdba4eb85bf3b1e7ce0597b10d8797860ac118989e3', '\x01d70e78bb7de34310244e55d536eca7e34ed51bc0ad08aa046573f50fca', '\x010fddced28096c19d019c2ce5c1afb47bd5d1622a3be9db9c2eb9c35144cdd8e1c615d14e', 1797991849160129000, NULL, '\xda3137b9c3438bc2', '\x01279a0728991f829a968fae08ec3cb794b62eec0598579ee626d00e30e10b01d780b6aae01dd3cff8988e9382732f9c46e244575fdbe3baa4f9df6716', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xb025a978d2ea9acf44b96fbac8e20db0', '\xbd14feffc585b39240f04968c70279aaadbb1c1c74c3a5fa508ecc6f813de74e', '\x01d832857b34d02a792a1bb0040a338362e799498e77d3c2e8cefac3d8d477797c027d1672', '\x018656b92ce0fd4e9fcfeb9fbdb3028dbc7c2964874d479e975f38973279', '\x01a1c190d1c37b09f030ef0ade07b2d8defaf8d728f356fa19dba69eb23730d7e749db1fe7', 1797991849179629000, NULL, '\xda3137b9c3438bc2', '\x017bc44bc0674b5aa0ec63ddd73f0354cac07b959ddcae554c79d42cf31627275675b1852ef4f1554410108c4e4037a8af2fde29033155bc5a3c034ef9', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xa2a37c1c7ce58d46dd6545fe95c3bf73', '\x90f6a07929baccc572e1c7df798b840c0ea50ef46c1f8a6b9e77894db275b5d8', '\x0163e3de22775809ff56e812432d2aafa770216022c5f039f9b89785bb4669570f377cc35e', '\x01b4723d157896aba844dee885b4916652e16b23953fb9fff451549d5a8e', '\x01cb22646835c91dfa32ba3e61e48c084831d4683e4dfe7295ce2ed07f2f4eca84785340e8', 1797991848657927000, 1797991848942908000, '\x7d9e5f2c4a66ec70', '\x01f7d80cef0ce113b47dcfe6e91a4e1caa72b944aa0ce6828002a1bc5bae15bd22213548dbb4f0078a5be713e9056fb9bc9c3660f2bea533d4449578c9', '\x460bf848a0614ff5cee7efc223264fcd', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x72a0a66a681124e0dd79ad97bf7a3c0a', '\x33f5757d9ad5848785a2cd77113ef5994e54b2a7f4e8f3cebd65ef537f506a54', '\x015e67cfd00ef749ae6d93d9f08ccce0984912bb9097f3872869c417ec180ea237bc9b9c3e', '\x01d819a40cf234f2f6a2f3f8600b2bc2738488a55e08ca3f9054104b56de', '\x0155c0f4f29cc822d5723402a6d1046c60a98fdf6d04561b6e6ca652f1619c3c33053959c2', 1797991848681980000, 1797991848961924000, '\x7d9e5f2c4a66ec70', '\x01f22b43ce50c9d546cd3b4e806a491b46d1d3b3f930daa105a24fcff1c40fcbe9a1eed12e034a1c35c40e43fad961168a6142762e4006b47e61f9a85f', '\x460bf848a0614ff5cee7efc223264fcd', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xc1aacf67dade7e51331b68f1a3ba9b6e', '\x92abbf5107725fff3451470a8c88d0182b78f11746be6cb423ba3bacb11ab1e4', '\x016825cabadb89073d59060e57497b2ad66bb6795a2fd888365ee9b747a35a1995b0b511e9', '\x01a763a9ec94d8e81df0cf492475f3026839725569f1c320c68d01f07a17', '\x01a3dfab1237768fe05179362d8c3a3549962ed698bb4b3995f57cea8abf6d67ca3d62f0f3', 1797991848720951000, 1797991848977719724, '\x7d9e5f2c4a66ec70', '\x01ab734a9ea573a3bf2ee5a1e462d71f96c386571ffd29a6ec6430ce7a1fef867721a3f74309fe9eb9efac79d99fea722003b5375a6d8b41685b8ffe0c', '\x460bf848a0614ff5cee7efc223264fcd', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x0532e18e2acf1ce15a3bc580cafde6f8', '\xc84dff05e8c02ef811e09a532798103cb21f7b1f49b97367fc2c428137bb7143', '\x014cb34d819fb892fe1c7a0f63f111233b1491e393d03df56528760b974048bd964b324ef8', '\x0184a9886796bfb2e4cd17d8543b1bed3dbe710e7992601cc0f116dee689', '\x016c4056a0b7aef2044af4274b782e9b25443161043a0eb354b7633f5fc0274e5e49623fbc', 1797991848753649000, 1797991848994040332, '\x7d9e5f2c4a66ec70', '\x01ea204ec63993493e9a3297ff44aa956b72b99eeebe7a6a0f6b65c29ea873660ad124c656aec6de893987faae23b3bee94c258d5e501327d45111d1c8', '\x460bf848a0614ff5cee7efc223264fcd', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\xb7d93c42ef83e5960fe1ab66ea305998', '\xcba50410ceb01da12c27ab3fe427e611ab4a79cfd57fbb4e399c0e60fa20d0ef', '\x01aeaa1d322e636cff08e446303de772464b39e872f3c117051c1b6b96a37c288ba184055e', '\x01c1c9a73df946c892a3649110446b2d8e93f8eac9e07be48ae64fc51e39', '\x011d7446a5a600a6355170313172ccf6120298477ca10fe7ab64b3afc5ce86d3fc3938e2b8', 1797991849199572000, NULL, '\xda3137b9c3438bc2', '\x01d259095c34ee7fa84f4fded468def44f62db68625f2a70143f67be08167e720894395597ffd9518c1e2a66cad3a119e446db196c57a750f7536ddd4b', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x1490c8c8849b7654d7a6abe73ac05ceb', '\x55cdc48dcfe47d6500ded1e0a7a0622c4fb5759e85aa83585739030ea4636c21', '\x018b2ca1ce8dec913ff8abb0a0da84d27d5f9fa7bfc2fadac2e3d066313e11cef03d442169', '\x01fc16514aed7816da3bf7034db0c42024fcce72123e5244948a2a0fb9d8', '\x01f0c60f02eb6df70d8fdb8582b75e5fb4ec688b13acdbd5b591416c408a61f3d97887d323', 1797991849217974000, NULL, '\xda3137b9c3438bc2', '\x01540cbc4bac3ce4c0f884906c8401581a426929b53f0aef39ccccd916b8112dd98f2063305ee4a5eb538c292e86382439fd6cf70207ef74fd0663987d', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x58897a3be8bec40239491db9e19d3749', '\x2c0ac8f80f64f4bedb1d7002f0644e718ea3e2a18dd7a98ff67a13968334f463', '\x01cbb0aefe841ffd0e860bd6f0dcb6eef554f44849fcceb194cb86344bc44f6e73cdef0cc1', '\x0164fc6b2becab6af0d0f61fedb6e97f582cb88ef28bfc8e4b648cdfde4b', '\x010845e8ba29a75d1670110ff11747595182436da46bfabee5cdbf3bbaa28ca760275369c2', 1797991849238055000, NULL, '\xda3137b9c3438bc2', '\x017abd33fea2f2d5789ce3f1179f9316447cfc6565c6b57d7390f469cbd55ccd457e4a324d82e98d02059f69a53b8ab868a7421b90866c0904a8f14df4', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x279a77148a35f7710cb4f855df34a0e6', '\x90c9ae99d4fa8c603a6929b9dc927d3d2b4cc5ee3ae11e859e8c2e6995309b8b', '\x015850559df4a8fab3643d0e588e27599ddefe01429f7bd83d05bfd414027b1cbba8d4b139', '\x01ef4c99e2897c9f6a3b083a8643334e332b5ce3f33ebca9a3c8d47130c9', '\x015e0c7d6166f4f6b3a07c3e1fd2f049d0aa895fbb90876153a2a989338b83e22b6769e713', 1797991849262649000, NULL, '\xda3137b9c3438bc2', '\x01646bc33aa35ad779e6c9c9c69fb096e01352c4b747aab69289c495e65e41147d73e07556e529f5a96b723f7028f2900a66da1b2adb6d9488984baba7', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x1e42f6a4cc38cdb3de719f1dc1105d27', '\xa741513a7b1a1eeac07510851e80264ce8ceafd8ea2cae22ee1027706c023dc2', '\x019228dceeb8d145b4114fb9fcd12c87f206c3453b3c1d524e2200ff42470f1dcaf52b78ee', '\x0185f6666ea02b76fddf5e9d1466646c91740fb7388a5f7481ca8274f036', '\x01dda43729b2ac650b92ed7d73a68a0535012bdbb0b8725a61d8641388cd437ccc8bbd7484', 1797991849377603000, NULL, '\xda3137b9c3438bc2', '\x0154b8b7abe98ba8a42c0eee142c700ce56c7242b423e7545e33b69d9fe6e0f97dac040ce4d5a81b521ae541d109c92b8ca11b87fa613a0d9b95847e2a', '\xc91d7f93e83b0e89f1d85fed365c0381', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xb461586832c6706f448220dd26b46ffe', '\x14e6f695ec591d301743124210a46118169a569cd7b1e7b6727738e9049b4354', '\x01a55a8d6105e9939361569a81a1f9a403b9a61c295f069c67ac15e2e7f29150ccc07f7398', '\x0176d3bd918740cb4a85d94a9e7f9f3431b7dc65d288fddbd08cc23721b3', '\x01413349c7f99696a636065ee5dbfddee28a08f3b0b42ae85bc6c49d31a91456d5566eb1b2', 1797991848774826000, 1797991849016001182, '\x7d9e5f2c4a66ec70', '\x01d96df816bd0d67a74fc42034dfe659d29e64eee2588d52e4a223c4a5e63450b406a0a56bc4fb7c41e3fc244016654e1eca1b6601ee21c2ac56e8c3b1', '\x460bf848a0614ff5cee7efc223264fcd', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x33ee342f6265003df3ca75764401a02f', '\x22996ec4f6e7dfc6474636be93b6f4fbd1fcc1b5070f85abe4f508ad3e27c948', '\x015dfd6527a8860db30b7fb92a486f4534a8a6e189c27197ebcd3df4d7e3ad5fa1a50b0fca', '\x01f630f6ca8ffb553bf25241b4d2e15ffb6c6af7ec38936f8ce31ad6d99a', '\x01312be726a269515eef390d77269ac97f47c4e2fe3a0cf49482ec18919e337291a166db16', 1797991848795946000, NULL, '\x7d9e5f2c4a66ec70', '\x0114801e43eec3ca5613d1193ecd85a8ac61a4243f43bc1c0d2821ed9b7d6ac6fccd7c1f891e50388869de04c777354240f48d34238c54861e46c36425', '\x460bf848a0614ff5cee7efc223264fcd', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x247884dcb08ab548ef977d49208e42b7', '\xa0b6b2a556ab563d956d83f11c2e801293dc6890ca8122215e724cb93292b2f4', '\x01e61fac443a3c8f909e68a92fdcb9fe7f6f6a075736dd0bf58f5c8d0be14638ab45532839', '\x01bea89fd0f2c9a6c39c7798be0aa79ecf7ed3b951b84c78c632ecb63db1', '\x0180f6513f82cf8a0f07a310103c5b0116d5cdc06175498c5ba0f2ee0b7cbfa76696015bc2', 1797991848813604000, NULL, '\x7d9e5f2c4a66ec70', '\x017631cfad493c9d5a80bb17110859f52d375eeb0202f688874d93243e98e33d4056da6a7835b484886d245d65ef36bb039ef715e88f2e595462876b99', '\x460bf848a0614ff5cee7efc223264fcd', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x29bbb57e99fb006c4af581f6a7526b96', '\x548c329e5c2884fc52bb4e343834520887048e5a7e5936fb2e96f0f0bbc60bad', '\x01b7525129dd418583d1b19cdf71206ff46679eb247a4c3c30aa838c1cdd60abb51ae06ff6', '\x012db086fc179e3cc8a36c79c3b5524501dcd7b48d9cf0a264223da57acd', '\x019ae4a0a97d34194fea928efd227a58a0ff9e6f1ca09e16e100169f4fe3639e7ca60f6d75', 1797991848843898000, NULL, '\x7d9e5f2c4a66ec70', '\x01a644692d12f1d4c73339e71a6f5c3f2f208262b93823f5adf9582259a3c93255cf76451e1d8a77a21361618be4aeca2cac3fc34d9cfa72dd6fadc6b6', '\x460bf848a0614ff5cee7efc223264fcd', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x43ecc35d3b98c7c0e11f5cc77c0f60c1', '\x825a6b672d25577816739060210bef5a83b3da8a0b615bb4ff1d4eab9c8b434f', '\x01eceeacb91a9e39f46d67d31cd6a08e066e9b42e898af4668b66c6fa8f641144868e9c105', '\x01c65cf2996f706d24cb98ba4c3359f3e72438d3ce8da592331d7c3df442', '\x01c27e71087c5b1330ded03e5fef2f6fd45fee3458e0bf04f9cdddc791ba65ac5ae208b756', 1797991848863173000, NULL, '\x7d9e5f2c4a66ec70', '\x01c8e5ba9896129822bb730f37e0a6636e0cc8c586454500f707b1468db2f656548a01f92f80215eb64008aaf937a7d0d8645013ec1cb75e0bfd3751c2', '\x460bf848a0614ff5cee7efc223264fcd', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x284eba75952a1483905a4d6823b6a967', '\x6292b96630c2733f8dbed882ef265dc5ab638859336ab2601d3062ef0a8fc4d4', '\x018d96321992918c3018057f3610186fff1847fcf7a76a4ea4f782a1ff8d98ede28e566e37', '\x01e45f8da84dfd6038f5556f6834524678742cbac8d2fc26d23abaaca082', '\x013e59247919993b553fcd800acd478bd006e2bcf285758d8d2764517d6cfed4a48efe8cd9', 1797991848910273000, NULL, '\x7d9e5f2c4a66ec70', '\x01bfd41a2654ba662f7720177ce8bb4520e3b858e7470951e3138fc985378e5f56bfb09b38f9c9c70b7d34956bdcf425ddf3500313bd02ccfdd0ebacf6', '\x460bf848a0614ff5cee7efc223264fcd', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xb017b35d3cca692e90569d878edea348', '\x90f6a07929baccc572e1c7df798b840c0ea50ef46c1f8a6b9e77894db275b5d8', '\x0195543d80dd8a4a6c60f6d2d0189266928c012941cd2e5cc64d9de28daa3c7cf0b25f4fe0', '\x01981d2d54fd93c4d8ec1ca6caf599bfa1e9644c924cb27e73f7f25334b0', '\x012cedd0c62847016c258980358ae4cd8ded49462e77805e47eb169cadbbcfcc081479d045', 1797991848942908000, NULL, '\x7d9e5f2c4a66ec70', '\x01efede073bd1f4d69d120b2c7fd7f1cc2996dc8f40c11ebbc980e13ff9bf3d23db48b4e2caacb6c12eb66fb4ec38ea4f07bd8621483e3f86338eb25e5', '\x460bf848a0614ff5cee7efc223264fcd', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x6d40f4d94d3f2a85df078249f7990409', '\x33f5757d9ad5848785a2cd77113ef5994e54b2a7f4e8f3cebd65ef537f506a54', '\x01c817b7924d9050ef34d90c5694e1e3f9400263c9a849edb60f57c47ec2d24ce71bc454c1', '\x01f0152c2d16975856f32b3019e68f4da1d9b5654219860fb2fda5206353', '\x0173e44a2122a3a6e4d8ceac8f61776c637f06d698c929224040a1d82a18288e9f2908f3b8', 1797991848961924000, NULL, '\x7d9e5f2c4a66ec70', '\x01cf9280e92e802aeef174b0cc056454940a7df02f88ff23a16418776be1b7a574da5370b69864d79cec6ee454364e63576fd079c4f7303e6ac4eec6bc', '\x460bf848a0614ff5cee7efc223264fcd', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\xd64a09bbc0a2e418af67ce35bb120036', '\x317905ba634793024a4f5ba69c7e625bbdb21f3f832822c09e82350fc550bd9c', '\x01558bec0eded124301d2d26e1ee1ce81ab9a678fac5d1da14925c11f2bf35a849055282e5', '\x011f98b0ac1b978132b374c50a61cbe6cb7aadb1ab6a8b9a64efe24cafd5', '\x01a7dcc0c6ee57e90f7a261a55fc242583f42ecf485dcbe19a47f6875e8dc6580c166edc3b', 1797991857792256000, NULL, '\x7d9e5f2c4a66ec70', '\x014f9cc2c1b9ad38662d876b5ea2bdd31972598c174f49291fd163776a453521e1e29669aefcdacabb26afe57bc6f65f5c799a0bdfd595f387ab42fb89', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6a93f836a462a8042ce0894906d1fa46', '\x243c99670959c047dc2357fe3dd82d1a', '\x29e049c82fe5b853a2eb3bad77be79a486fa6447bb062feb519a33aba2a97278', '\x01298b9090e6df2ad4c2c41ba8124b44cb8e768fc3d845428b664fc00d857d49611a3c3acb', '\x012e8e769f641ceaa4ba5b8bc0ccabe0ecaa89bb3a9d32eb4190008673cc', '\x014e33e359dba70f6d5f2ba58ad74be61832cdea493382c46748ce05f46d7985722e1419bb', 1797991857822706000, NULL, '\x7d9e5f2c4a66ec70', '\x01c0dc9bb3d6e77b685c6fd6b06306b60032d1f098103401d48a7403957f1bb3ae4b44cb580dd4a6d99c679319ab91189cf0d30f4af41aa0da2203f956', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x7c9bdea0323bde7b2520c0a49f2e8ad3', '\x867904f63dd230b9daab873d90248a1f206ac681ec6e544d3ea85947c8585cc3', '\x0174e4c90aa992f8c66f4da88df6b22eb73bdc4d8f12d8e2779d4970b94220cfb379a7e537', '\x01ae373b012bcb493df202ec698325920847dff859bbea15f54bf952c423', '\x0147368e5bcd0b097d576a73bc6f95f25591c6834341ee6372f6f60d7e8bb58a1ae9ad69be', 1797991857857023000, NULL, '\xda3137b9c3438bc2', '\x01aeed20096bf79eeb439612aa783172ce3b14444b4dc1bb7a3974dfb950e2ebc641e4999725a9956f9b6274b822a9a0cf08f7023f25478f3c62bd6d64', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x549a434690187de90b6aa903aa3976d9', '\x9003938ccfe33af58c85ebae3d7d847f', '\x2a0656b31ffeb03a4da720dee08d70c38007083bd24397cb974c7ed481bba55f', '\x01d6584c9bec625d1cbbbdbee84316f4c101cb87861b473422370e7f09b1662739e1df9471', '\x01c93dfc05341255a53b174b1610a987fa26fcb2293fa54fc9e6c84efcac', '\x01d204139e94d13cd2e4a61504a3df7ab766cfe6ca691a01c8b4b6d792d0d6e13bb3f1ac5b', 1797991857872549000, NULL, '\xda3137b9c3438bc2', '\x015de9b054b2361df16fcb724deafac9f4e1dd629474913114477c7c431b375eb9bb2df7ec054d78eced2c309e0a0affde33bc2a97b5c9a3c51443f7a0', NULL, NULL, NULL, 56);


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


