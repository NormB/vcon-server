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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-18T23:29:59.590215Z', 'cli', 'tenant_create', '\xd2ac4ec1942bf1cf4214ec6fe3fa88c634ee5c78d959fec6f64c5acc09099232', '\x01dbf9e49902c9b2f244cbf82b4bd8c4b6d7fb7d157be58c3dfcfc1264bbcc4a208c8f26c5f1c51f7c62fe58faeadd14af735db23bd69a5aff33df10d2', NULL, 201, 1, false, '\x61a880fd657278c9', 0, '\x463f642fae757881a801e1f11c4c7e248438f9bacf2bda660bd54a1b6180c2fe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-18T23:30:01.562007Z', 'cli', 'key_create', '\x5860ab92da8284eee8a2ef7bf8ca69efdeaf0dc78ae48a5cd7dff02506526123', '\x0178af95f77d8a0f20f2c9fd5f2fbbac32bb217d9d70781e45c019e5d0e6ae4bc15edf64c8487ecb7af9edc68f', NULL, 201, 1, false, '\x61a880fd657278c9', 1, '\xb42299bd87b81a09d020451d0ecfa782b86e9546aeb547d7fccf8eab9df5ee12', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-18T23:30:03.551618Z', 'cli', 'key_create', '\x504772fce97da14e9c0b1a28e6842ad87e0a64f36d61c209a9ab2e9f3ca6b238', '\x01dcd089cec28d91d8cd22003698ad652684656f0b40c014cc755dc3caf56388303dbc4bfd33e6c80c1cc34112', NULL, 201, 1, false, '\x61a880fd657278c9', 2, '\xf9f3278a1b8c8583e667b338a9753e1ece418815593ef645aee8476247e5de20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-18T23:30:05.3168Z', 'cli', 'tenant_create', '\x34c79a1d5873737c77991c78d08926fc8e173627c8ab9bbda5a8c77daf91e07b', '\x01eb9bdb1cb2a71e103c4bafa2099ef2d794be4f7a52ffaea97686a7784def9da8c18b01c632d8aaaa17e4905453d0a286dd6cdb6ef2843dcb900b03e8', NULL, 201, 1, false, '\x61a880fd657278c9', 3, '\xae6ac20b8c918433143eb24b34ac7879675b6af0e0f2811f0677a29c43857328', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-18T23:30:07.043697Z', 'cli', 'key_create', '\x06395618486a09d292ee57f069e0ce49b0424885419da9e0a30ddac4f1f2921a', '\x013868c6ca23ccc402d0d9392f29cb6725ac62e7b941086c9fb0974754e165a76cf8973393f62010b61699da30', NULL, 201, 1, false, '\x61a880fd657278c9', 4, '\xd708502830ba8945d459194df48428bdda2e7edd2d3ee4553532e71099a36767', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-18T23:30:08.734699Z', 'cli', 'key_create', '\x97771d20f33ca528056c2a5850eb26687943e455bb1f51bf66371f7b033308da', '\x011e9e37e08f4da3e5585a4543818becfcce6986e79731cdfe80ec274b0f85973098a191d226af1a5eaba785ef', NULL, 201, 1, false, '\x61a880fd657278c9', 5, '\x56d8b7971e377514b0d1682e7368654c4f00fbdc4f0ac03c2469dd6da7dc5711', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-18T23:30:10.447278Z', 'cli', 'key_create', '\xef12d91007d39b0b2e307e4e092b9389902b7cfcf8d10f36deca853fae99d664', '\x01c8471b1f1889a11814b57c31d04c5278116d79b01dd18047d4d2a48095162a689911ec33e2ba9a5fb3f87b5a', NULL, 201, 1, false, '\x61a880fd657278c9', 6, '\x3374bd70a20b3a9d313fc5dbd260651e789ab3ce276f440f32c00c56d5828acd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-18T23:30:12.949539Z', 'cli', 'user_add', '\xba58f8afec52217e42f080a67e70868d4f9b08df820f873d9ccf18320c1db046', '\x01d5a06d9d5593f8e59d19ebcbf9c5793716db00eb9885b42308c21213742c7d21e79a2f5dae7db000336d50f3717d7d667a3df02b01db8e103fe87aff', NULL, 201, 1, false, '\x61a880fd657278c9', 7, '\xad214b7a43af9654919ff49cd99985d22f8611ffbf815c5f66eaf441991d5f71', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-18T23:30:14.477022Z', 'cli', 'user_add', '\xbf493e4ae3f395f7aa25ffdcdcadfe4e350023368f5081343eb78c4e86783be2', '\x018249bd575f69f072e4de65e2915f94dbf2eb1c748e4c82d9467741bdac03f9e2abe402efffde2dcbbb0441ee90e58a00000d20b3208d56ba1fabbe5a', NULL, 201, 1, false, '\x61a880fd657278c9', 8, '\xc3a3978b345a2f9ef043ca169acfe891a871efb756fc023293469ab7f1acd1e3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-18T23:30:16.047855Z', 'cli', 'membership_grant', '\x2a2502b4cdab3252b826a075b6ff59636bbbe9ee269f6e44ab306925662f914c', '\x01ff9f14dec8328302b953bd74d20a0460c47d575d7b1a29e9f6744a43bececa68aeec729e5735d8021ce8c06571fe847dd6d61f75ce7f5166adb3555cafc3018cebdb3236c1cbfd09a1aa0789f58963a8c1b4ce694dbe290508d6840a0b225c1f278b58b9', NULL, 200, 1, false, '\x61a880fd657278c9', 9, '\xb7171131a733f7aed6502ca87cae269737b6a7791a4d235fd48d3f467bc6fd4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-18T23:30:17.581445Z', 'cli', 'membership_grant', '\x04e8398f8a6129ab82890895f0bf1b63a157b72cf41653d76213de6cdea4068d', '\x01f7a471d257176bc2aaaa9f3b67a47dcdec315c2a4d23abb4cd80a0dc243c4b0970badfb21d4ab03a33c4aed4cbf01f1e8b829e5b1acdc39ef3b3547e84941a74484cc6d082c98b554221ca88f5208c354b0fd07be31f2bf2fd3a3e2d5a0da96b0ae80d2267', NULL, 200, 1, false, '\x61a880fd657278c9', 10, '\x1a8a924b84fb35e89a35eab8d2d76b315d6280cc931be4dc0ce601554210c8ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-18T23:30:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x61a880fd657278c9', 11, '\xddd1e2ff29e29f5016908753c09b442226ba0b6c128d1dde79e7d905f712941b', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x61a880fd657278c9', 1, '\x01347bcd65c3bc710617dd84a511c23e3673e95641093b045f00ff82293af958dd99203cfe48e0b1ed2223bfaa0f67c084bbd060c99de81d69381c0f7f');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x6864e79fdced0e31', '\x1310b844dc73edcfab4078ebd7162fcf', '\x9755341a28bb1ec1483b83e9eb1cce08fbdb97da9e8c7098d6fd577a92196e58', '\x01268bf15bb40fcbf9a425c45c38067cd307ec7bc27443cc09569f212d245c35a2', '\x010c81ac50d1a226e14ac6b4db863745f4b12a48d2d3dc1af2dc7ea619e3bebc76578941d2dc75c43767ab5a', 1797636603551618000, NULL, 1805412603000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xfbffac7bbba9b739', '\x14cf2d4cf31c854bfd9698bbc623edb8', '\x9a855282d917d7643e738020f5ca1ed19434e7e272194d9afce38bccb9c8cdf8', '\x0163990802aac9478ac9549e36fa6a3a626823d4f756af8aeecacd12547a621752', '\x01c941273c422c51e7943b10078a3862077efce1da84271ad5bb3fc5b5d5315653d43b3923ed4a5aeecca5c5', 1797636608734699000, NULL, 1805412608000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xb16d0d75beb7035c', NULL, '\x514755b47e03fb42c74d3035a59b7e147992bdddd4f5bb021139a4eb28e11b27', '\x01c63492ce1a3b0ff354896f7ad09df9b47b6cc05d129d31b918e2b51f0eb1b50b0e', '\x01c45d93ec558b75f52307c3c64157f9b8b2f92ed59a9a66699b2cfcec64c47f', 1797636610447278000, NULL, 1805412610000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x77ccf138d60f6f26', '\x1310b844dc73edcfab4078ebd7162fcf', '\x73332fe30574c160fddfbea1e24c911478485b520f5b9ba283f5cc1abc9b4f47', '\x01ebf29c73cc3dd60020148283cd4435e0ce50c3f5b1fb68025d282fefc802c13d318e9afd143379d6492e1386675ad2917669b4aeb949f8e237', '\x010135a989d0d61be7218d0129442af9ecfa9cae06dc229bbac00d38e69a2bd0ab9b2b3695cdfc0f2d5b32abaedc', 1797636601562007000, NULL, 1805412601000000000, 1797636600000000000);
INSERT INTO vcon.api_key VALUES ('\x914d3f106a57e457', '\x14cf2d4cf31c854bfd9698bbc623edb8', '\x0a89461abe37b68c171cffed66167e1d5a6cfed88da568e7e349d2bacf914fde', '\x017931952afc86eb96985b8d852ef83c4e19675cddafa387452ce1faf0174703a5b24c69b44285cd0c094e3e742410400b8490c8f6aec18f0b45', '\x01538b793c020263ac5d2eafc7a101aa230fc0e5d9d259199c142ed000fc76fa559cd5db02e76b71c97f2311f1be', 1797636607043697000, NULL, 1805412607000000000, 1797636600000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 2, '2026-12-18T23:30:01.570312Z', 'cli', 'key_create', '\xc71c5dcffe4ddb4c58a634b2385c58e7de64c91b85f40c35a07a7f34a6d5afde', '\x010fd074fdeda400b2e2523504002f9f63f28b67c192a3d7661e876ebf5cb42b5495c54883b4a5a6728b04cb90', NULL, 201, 1, false, '\x43cb66c0f62ccefe', 0, '\x2646b6c65cd440e2650ed4cae303d1907fb829093f29c3bb8c88c35145184934', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 4, '2026-12-18T23:30:03.562408Z', 'cli', 'key_create', '\xd0fd86c8868111ff64bd65fbc43a1941be2e88d71f3dc45f06fb034acda270ab', '\x019e2cb8d0307405e4c36305d0e1de4c0d50c39d81d6cced6416127c498576bb8d422fdc9611eada77fcf324d2', NULL, 201, 1, false, '\x43cb66c0f62ccefe', 1, '\x497e735c34253d2acaeacf63f8030388e46a3a2a743f85c94e3d0de7153dd50e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 6, '2026-12-18T23:30:07.05092Z', 'cli', 'key_create', '\x47455fa8377d519b0a2ceb9c6f82d824dc91d06ba725a392506da37837507609', '\x01201d44357ec8eb82bc9be11adf809fdaf7051775e89abdf0df0e8b246da83cc01cdd36e75229fa32f38ef081', NULL, 201, 1, false, '\x0831fd8be24fcb0d', 0, '\x3591bf0030464e971c18b57b6713ece8f17397bba638d109e31bc6300d03845d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 8, '2026-12-18T23:30:08.741084Z', 'cli', 'key_create', '\x2af2d84bbc57ff40c21cb968e50fa33bf7adc01840f314a5add7b3899dc25887', '\x0186f384546feed32a0394768b57a1385e36772afdd217090339de5610d1d922a038332c969401ee3f0df82fbf', NULL, 201, 1, false, '\x0831fd8be24fcb0d', 1, '\x46c2c2b46ea4e6de0ffca603c7f62b8f077ab073b3334f3ace35bdfb2325bf1f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 10, '2026-12-18T23:30:16.056709Z', 'cli', 'membership_grant', '\x961eb275dae129829003ca59b50dc1cb42de478abbd7c2e86ce399a9e7b89823', '\x0176f348ead1667b168e937546a08639081bef4bc2348f6d86a1995920606193d1ff8ef5a5a5df398f46706ee2079b7d027b204378775c77c24c19429fa7b8ee41fad91ae5b0803bf25978fbc484b73e036a5e075ca864d42b51ab73c4c78306d81a668694', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 2, '\x9d7da7920043629549fdbd03cfc5421a6b9eaa9120a271f97b1ddf9da2ceacf4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 12, '2026-12-18T23:30:17.588778Z', 'cli', 'membership_grant', '\xab477766e1ef343bc4f8efae5392a7860a2f56d12c6cdd213692f1a15dc67f0f', '\x017a79e8fe8684158364701777e5fcfc91c455d93c55a8cd5fb2d24269e6b45c857d5f1f492d9264d5c47d1abb72eb90abe00d5681865c43a0d40200124ecac56f55c329d77dbc8f9bad7af2d2e48e43c40d65b2addb903f2786944ce4da3939808dbc4f53a5', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 2, '\x12ac49cba12b975b67f302ca572c9d020d756a16e2849989cee9cbe66a4c7174', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 14, '2026-12-18T23:30:19.730006Z', '77ccf138d60f6f26', 'create', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x016ed66c4e70d360d413b60bee74d6e1771c3c96122081cf6a84487c8c3b99684e6ff5783a762957c7626a11032295b06d4877f192d76761b57aff916bad4f6110', 'aed317a38e5ef9e3a2af502ed354eabc', 201, 1, false, '\x43cb66c0f62ccefe', 3, '\xbf4df571de8621a1a69ea99f3ae7f2a4681e14190ee681ec8fbd6d7b7936dc34', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 16, '2026-12-18T23:30:19.763802Z', '77ccf138d60f6f26', 'create', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x019a4a558c8a163b4ad54fabe39bf1fc6219e084f4875a7cc8931ac69a702355449d444ccb391c5977f2cb1855bc65219d7895ae3635d6b3a82e2b8cbc877988e9', '4c77ec96b9c0f992c9b3d66f89672b2f', 201, 1, false, '\x43cb66c0f62ccefe', 4, '\x4734867a5e5577086048686d071640e1b347162528b6353e1ff01df105068466', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 18, '2026-12-18T23:30:19.816734Z', '77ccf138d60f6f26', 'create', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x010debee4d6896acedb302ad38cc20e17e39a8de9991be9d848b1df0cb79d7fa62e711267df20705154559942bf6eeb74be948d03cde42ab3dc77ecdfcf681cfc5', '0d05f6181350084cb4ed4ccc96ccdaac', 201, 1, false, '\x43cb66c0f62ccefe', 5, '\xe45f405b4d8d6e73f7c111c0fd2287363a3ee8d42b8d75eb6cb08a39f1a5e3ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 20, '2026-12-18T23:30:19.863682Z', '77ccf138d60f6f26', 'create', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x01dbfa0ad47a02c09c268c33f383db2edeafb3f6fd2c88870c01b7da93d98cca89b21c6ecf0e593e1b33990972863c23844f5a50d87e0ce8b85d3473c7bdedfc24', 'e99b72ec81b39a21b3e20472aa36047f', 201, 1, false, '\x43cb66c0f62ccefe', 6, '\x9a90681521685ad61cf06595bd8d9f6750664ca67e51c171925d4b5cfaefd034', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 22, '2026-12-18T23:30:19.889479Z', '77ccf138d60f6f26', 'create', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x01bcccc714ef16e0f918f55a579bc2de5f0be4d8726d57d8ff83b7df15fea9c516e8b92b88f0581341bcb537d84c8188939e8b34e34d87a8e4fb349671d99a5170', '474d4ccb12894b21b3e0dff5c863bfeb', 201, 1, false, '\x43cb66c0f62ccefe', 7, '\xccc4107109fa85269c8a507aa1363951a22f855aefa926f64e8ea268574fa3c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 24, '2026-12-18T23:30:19.92926Z', '77ccf138d60f6f26', 'create', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x016d6744ce0bf5801c3ca165288fcf58fa0ba957e44ee7dae4f7608e00ec43fdaf7e5dc71b811e9f78bf39e49fc4bbb48e84762fb2b29b7183593dbf7b19f34138', '8d24a1f3ae3de26cb46af60e46a7da9a', 201, 1, false, '\x43cb66c0f62ccefe', 8, '\x6ddc7d052572d4a7d1ee8d16d2828d8baac833bc96bc41500a7d60c6100432d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 26, '2026-12-18T23:30:19.963898Z', '77ccf138d60f6f26', 'create', '\x6083382e44759a3a919623047499e98bfedcec8b0979d2e88452aa39c4a06222', '\x015e3f0c3da1f1d52204fbc6dbb688407ff119f9becd9841b1f91c2a9bcd933de4e8ddd1437664b5453e106783ce616481dceabb8b39877d452758a08035370bd1', '592ff3c5f39c4837e62c342a6e9bfd87', 201, 1, false, '\x43cb66c0f62ccefe', 9, '\xa51b5d29722cdc6dedda8be06992c489bf997775c73b8d6695e8f707087d9b5a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 28, '2026-12-18T23:30:19.990688Z', '77ccf138d60f6f26', 'create', '\xb32dcfbefae7924735e5f9c5fc4096814f6cf2ad66d645edfd0fc27046f14cc8', '\x019a307fbbeeab86196bbaf2cb6fbedf5634690a952add08dbba8bb2291ad1f8112ce2c6ac2eefda7d6d6cc4b606b4ac629e1da7fa33976dd294ce88d15445c259', '913a495310834a1b171a20ffbd77529d', 201, 1, false, '\x43cb66c0f62ccefe', 10, '\xea2e34578cf633fa01650db76ad7bb6fc2360172359d37282908c5bc7faefd0f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 30, '2026-12-18T23:30:20.028326Z', '77ccf138d60f6f26', 'create', '\xa77ffc9124aaca1c8e594107ab0a1003f2f9ca0a94eb8da846664e5c1d78bef5', '\x01e7fd4faf2a413314e4c5161a6283786c18df8c02fc9cd9bd263397c114e90350cfc5d85802c258589d5c4cb89e289ebcd29074ee33f910394fb838278b3d766c', '98108e77198e5c98bb1204c26bd6c025', 201, 1, false, '\x43cb66c0f62ccefe', 11, '\xdd45a645deaf081990fa89b14e5472ecc52884dbc0be5c64e3d0e6c95dc3c41a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 32, '2026-12-18T23:30:20.063151Z', '77ccf138d60f6f26', 'create', '\xf03a55e72c68c6cb78d45651fcaae2a87fad30235417f5528e6fd1a50ad9f027', '\x016f03dd06d6e69e1ce5cac8dc73f482c1c76445565c9d0949c132537ef0f3592595a9f8951298b38209e2bb3410784ee1528fdb65347ecbb6b657e32f3755475d', 'aeafa7ca28c70eb990a7f64be2d7726c', 201, 1, false, '\x43cb66c0f62ccefe', 12, '\xc5fdc8d68c08e7110056336b4b04380b2a6b0fc213d47573585d2f6254b0e97b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 34, '2026-12-18T23:30:20.102046Z', '77ccf138d60f6f26', 'replace', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x01f5b16d4d212bf4bea81c3382256bf0a967896fc83f83d21e9a94eb8766e4fb77bba56dfb6449e953563ffda5bfca01dd52735c4640747397dcdac726e4be5583', '62a8fd071f6e56e28d277fa7d21c6038', 200, 1, false, '\x43cb66c0f62ccefe', 13, '\x4c49cc42cb0c0ddbc3a2a451a5773ec36a5890c117ba47ed34b3dbe94271806b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 36, '2026-12-18T23:30:20.130756Z', '77ccf138d60f6f26', 'replace', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x016799a03d40cfc186d56521d52acdd951a39d0352ee8f7a43980dc3ce9be9109cb2f880deccc864b95a53518bbc1df823809efc01fbb67e39a762412c77c7e9b8', 'd75a24aa75de8e326fc9cdce9bd7a0d7', 200, 1, false, '\x43cb66c0f62ccefe', 14, '\x4f1ad9e435e7374ee9ebca939bf180cd9982a7b400d41ddad5f3d06f3b3b3042', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 38, '2026-12-18T23:30:20.143821Z', '77ccf138d60f6f26', 'delete', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x01a1399017562cc1c286525c7049da1cd58bd0ef8bb63bf488fa51b96132e4b1c47b3856442cce2328dba9631f873ab815b4439f67dc2afab85703c00b8ac0ef64', NULL, 204, 1, false, '\x43cb66c0f62ccefe', 15, '\x2980255413128fd06da7816aa642f9c12a2825b831bb38b3c31f2d5f848a1778', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 40, '2026-12-18T23:30:20.163263Z', '77ccf138d60f6f26', 'delete', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x01b116e759349f890445cf0257eedd03ca005c112d81ad81efb5e37e7202ed4c7b57e24ed5f9d7be32cb1443af2ff82f41e923898ab5dc4b6b1773d0ea75339d3d', NULL, 204, 1, false, '\x43cb66c0f62ccefe', 16, '\xadb43edef4e838e0537243087c4a53cdc112f3ae41a0ffcb226b6470bb4606b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 42, '2026-12-18T23:30:20.183065Z', '77ccf138d60f6f26', 'hold', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x01b0ff993322c3c0b64038b196eadcaaa33f820484b58b59dd4dfa6fa967eb7aa6a9c90d29350cc8a28a7a1ebfb50977ff2ead9c6026efc7184e9edbc44dfc41e3', NULL, 204, 1, false, '\x43cb66c0f62ccefe', 17, '\x885aa4c131c14cf036823591c7a9847309232f8f57343ab81cd911665bda495a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 44, '2026-12-18T23:30:20.201863Z', '77ccf138d60f6f26', 'delete', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x01b9f5a64d270fb03725db27f4828793a9c822fb3e5ca23c29cf8a54ed9afd2003ac6d714663a877538fdee76d328f628e548e970448097e0bd6d9dc3621209745', NULL, 204, 1, false, '\x43cb66c0f62ccefe', 18, '\x872ac79bc92c3c62a35b6695ea32b9f771bcb304cb3c1703ddfeebf0c10cce87', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 46, '2026-12-18T23:30:20.215671Z', '77ccf138d60f6f26', 'hold', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x01e58dbde030c836807512e20a7880d5ef209dbb7a6c38c32902922c89ee06dbee23d7ac57040cccafbaba1472d31fc2c13cbdf4a3fad1fc08e7f59da7888bd322', NULL, 204, 1, false, '\x43cb66c0f62ccefe', 19, '\x5d2064ad9c3d7b23dbb0e931510d0bff07257eb20fbb487322d4cee7df643230', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 48, '2026-12-18T23:30:20.246151Z', '914d3f106a57e457', 'create', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x017194fd9d47690d0d2d77fa6374edcc518b35f9ed0bc68dd967da18c1b146734d0dce39e0bb081f2abe66f4ae3402c62c3cec2e4fab1c9ee50f3c1ab783a1131e', 'e48864d10babac3ccdc45dd5f98171b8', 201, 1, false, '\x0831fd8be24fcb0d', 3, '\x46618aca77fcdd1a7c7ec133a9c910057c49e5a6d7778e8fdcc96654c269ea95', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 50, '2026-12-18T23:30:20.295534Z', '914d3f106a57e457', 'create', '\x360ba235055453c3946c6ea378e52f670a5ae77b52809dbb18e8a52b54cb71a6', '\x0147df357cb502b0d8168f860f22b7fffd66c830687fd5794a62ae8e8b5bf9f350bb1357fef15817f3f31ef2121b04c635a5b71733a9544de5e4bfd61692ade79e', '6a2e76da5750495b25a59f641d517887', 201, 1, false, '\x0831fd8be24fcb0d', 4, '\x17c7d84f472ce24632d4788621d7ab5095b502a4469a3534481437de29510a73', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 52, '2026-12-18T23:30:20.326372Z', '914d3f106a57e457', 'create', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x01acd3b2d170b09bdb2679231b1ac0edf7650c8c2da9a00e0d4257a0ef82b1f9d68b9c421093feee0e21eea657c2225cbaa621f8dbdad208d6b05270a3dd4122a3', 'eed80ff471dff155ef63f543783e3fc1', 201, 1, false, '\x0831fd8be24fcb0d', 5, '\x4f470b1a2c22ed9c8d685982cc0bdee83a69d3b8f51e8fec91706e41d3a30331', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 54, '2026-12-18T23:30:20.355932Z', '914d3f106a57e457', 'create', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x01a00b1336ade1f011eaf9be511aec8b648e1b74d6e6cb54145cba6e92ff4c7f70647031c8c1e371c0817805c23236d190cf446d32c099213525c4f2fae041869c', '7f638e3bb40638753d28d48abe4c6bb2', 201, 1, false, '\x0831fd8be24fcb0d', 6, '\x82d8ded445ee13518aba17d9fe3c2407b79f44f7bfefd2ecfa008244cf8e577a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 56, '2026-12-18T23:30:20.391142Z', '914d3f106a57e457', 'create', '\xc5bf256ab2a0c6eae542e60e3766dd5610c54d12c017c80823e4fbb19419cec1', '\x01c15c2f2bf3d2dde8852b5e920d46451fd74d0191b2b2da6d1f759c521c0a2a27c791d05e1bc8a3655d62c835f05b059e77c314e85791f5642a2e60eb962ec993', '7a28ba826b47d42ad879645621141565', 201, 1, false, '\x0831fd8be24fcb0d', 7, '\x4e0e13009c6af5a120c499fa764ef2082bd213c0e967b52abf73a193fbb89c97', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 58, '2026-12-18T23:30:20.415524Z', '914d3f106a57e457', 'create', '\x82b8f6df1274f4a6fb7a31b23972692138422eed1da4dc3d69ad8c8053336b11', '\x01083e46b6d51f57fc7bd72fb33a41ce162b3125a6e2906ba41968e4f6889a42e731a2c1f02a9f08b6b48a750b3e40c5c5f78bd983d44a168f1e4735341aab0ea2', '512b319aedea5af315e809ff97ca983a', 201, 1, false, '\x0831fd8be24fcb0d', 8, '\x1e87442bec0511415561f240a12f1d2d26abd69f3f9fa8c112fa710f7b1e2254', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 60, '2026-12-18T23:30:20.444599Z', '914d3f106a57e457', 'create', '\xd027caa1a198950532adafa5ea2310ee9f01f516b70d076b8489e9cd8756297e', '\x01e647446053983fd98c6ce27619234c452f30101f8cb0e5ff7dec50ce7c243fd07ccc7168a2eaf770e4c4e7cf8ca3f1d1e1abe7fbd2c6e506c0139bb9f787eed6', '0b596448dab9f4442d1b7792ee487476', 201, 1, false, '\x0831fd8be24fcb0d', 9, '\x74bfdc09097722a9028bc9b07f9314cd03e82ebd40ed52b3cd8f6361b26c466a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 62, '2026-12-18T23:30:20.482135Z', '914d3f106a57e457', 'create', '\x736008a4b0bfb6baa06547ebca1b4c555a77098a7ad53ba12b52ff72391b3179', '\x0169cc58a618695227d766f6fd3fee912fb8a738d7cb6a366aa59615bcc138eab3b9aaed55867967be844006c618c75b43569bd009c61fcad289237732105b399e', '966afe777f6ab715242c59047e19ea00', 201, 1, false, '\x0831fd8be24fcb0d', 10, '\x9981205ec8d9f1280a67260802f4fc42d261618f2eeb67c3124b5e7f533f5196', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 64, '2026-12-18T23:30:20.510848Z', '914d3f106a57e457', 'create', '\x72c243f780d27f2e246bf966794598b13736612569a8f772077b813d3aa9d5d3', '\x01fd99615a0415ce08b3371d9b5e5199124ee0473f551f4117058467b582351e0e75db35b3b95c4eb1c242db23eb3ee09c47a4749ff279d7c19bf7c39b517cb095', '10ef8b885aecb350a6a7e3a44b0b0b1c', 201, 1, false, '\x0831fd8be24fcb0d', 11, '\xab6dd968c4a8b6202b8947abe4317af6cab0cb4b009a5511196f3874e75702fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 66, '2026-12-18T23:30:20.553909Z', '914d3f106a57e457', 'create', '\xd1b657c26623442b4365e6961f776474cc931b90df7219761296b5d5bec8e9f5', '\x012303fe4858f7b9b00be1c9fc96c33f2eee7aea359ed70885a450ccf78e4ef96cfccc5a83317c0965ce2fc73937c04191e2cd05d8ea93b040baf59ece95097223', 'e65c5e1885bef9f8379734dab5720af5', 201, 1, false, '\x0831fd8be24fcb0d', 12, '\x5b38811a4a7dcf1b924cbdd867f9494c12ac50d3ee42ec59473b8731f17341ec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 68, '2026-12-18T23:30:20.591243Z', '914d3f106a57e457', 'replace', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x014d4bc949b723421962cb78f5f43f551b0113ea534284d22bda51928f1a26dbbf4c3743a26ad7b1ef6fa9866cbb357388b743f491b2ab9fce7e4f530694908d61', 'a06d244dc90d193be91da631419a9936', 200, 1, false, '\x0831fd8be24fcb0d', 13, '\x43ea7e202997322fb69692be8308cee1a529e74ccdf2d93d0bdb13303461aea9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 70, '2026-12-18T23:30:20.606487Z', '914d3f106a57e457', 'delete', '\x360ba235055453c3946c6ea378e52f670a5ae77b52809dbb18e8a52b54cb71a6', '\x01e9ffa74d979b8bd5e7c125c673f07c1bb35d3ed4b4d274129f8d5d6e51b413b447205dead8ab5f4cf58564ce2859a633e15ecefea0e756bc20a85581eda3fec2', NULL, 204, 1, false, '\x0831fd8be24fcb0d', 14, '\x1be894b33e13361702d7f8acad2460bf1259a8eb70bc0c05cbd3f5e41ab46697', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 72, '2026-12-18T23:30:20.609892Z', '914d3f106a57e457', 'purge', '\x360ba235055453c3946c6ea378e52f670a5ae77b52809dbb18e8a52b54cb71a6', '\x0138d6d8e741444ad1efa3359bf1b94fbcbd1b8e85a06c862e8df2314337c124ad19434372b40e6af034e30ab49bce3d3591029669ce88b4b8ef1b468dec3cce22', '6a2e76da5750495b25a59f641d517887', 200, 1, false, '\x0831fd8be24fcb0d', 15, '\x6b618ab19011052e4d290341406836dfe48cf379199448daa830b261988d0ded', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 74, '2026-12-18T23:30:20.724012Z', '914d3f106a57e457', 'hold', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x01adc1046d09b668e0b80f0d0136b8d85e9dc051a77e62275cde1ba09ecf51da77e758630bcb5f80a4f9b29f4b9c1b535a42b9f029eb5c3e68edbf7d47854cb0ec', NULL, 204, 1, false, '\x0831fd8be24fcb0d', 16, '\x0b5fe593763b61daeb5f0d619532fafe9f0e0e9864001ab7fa7aa0df2bacaa48', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 76, '2026-12-18T23:30:20.736Z', '914d3f106a57e457', 'delete', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x012220049355b8501be8dd0170b4ba2315c86ce42dad459d5d3873b8a8df604e79a0b70b4a2347b7e6a204acd742361ef1e1f915ec0b7081b6ed0d3f1828515661', NULL, 204, 1, false, '\x0831fd8be24fcb0d', 17, '\xde81d8ea7a7bc76a80f9cb16a51b1222994400a80941e011fbc1853d4e31a221', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 78, '2026-12-18T23:30:20.749052Z', '914d3f106a57e457', 'hold', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x0177333737c40f31e3db5f48d327ed731dc9ab45ffc32f1e9d5e09c9ff9676607e2f65c17f4f5564b236b2b3cc31721f562832f6334f707066196d0d34bc435544', NULL, 204, 1, false, '\x0831fd8be24fcb0d', 18, '\x7469f8cc109a059f1e289502bcfbb8da73507d20d85c124d2029cfd50fabe985', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 80, '2026-12-18T23:30:20.792928Z', '914d3f106a57e457', 'replace', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x0117b0db0ef6d0f517b5c6af24215bcc8b4ce14a4f7ab555b4197c3e79feab37f7e4625ecc9d04004b6d428d9a86178486fe84984e16205cd7192e500ebb7eed5e', '69deb05136de20968fbf6c5b6d18f6be', 200, 1, false, '\x0831fd8be24fcb0d', 19, '\x16e2805ce9d07a5c9906437abac091d7f64734f41728d36de66a3ebe025a682d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 82, '2026-12-18T23:30:23.487618Z', 'sweep', 'purge', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x012352f63d016f407fad8bc568ec9d57e391ce75edbf4b2baed6e2dbba420b9f60ee5db6e0dfd1892db4e85837a0894e19200d679e18ad9b93d995cc34a8ebbfce', 'e48864d10babac3ccdc45dd5f98171b8', 200, 1, false, '\x0831fd8be24fcb0d', 20, '\xf12bc076bb1daf82bbb534f411cdfc3d2198a25a7404b61c6063cc0bfa2bf7d5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 84, '2026-12-18T23:30:23.775164Z', '77ccf138d60f6f26', 'legal_versions', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x0161b9eaf094f2522e77ce7f0c0646b236de557ae5e44c774851421480031acee2eaae3eb8f55bd1e3d88a254b30948fbd7fb95f4017cbd67e0b03f05c96aa2e13', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 20, '\x2ba2013978a30ac45fa1ce1f34dde9b33fb160a012452af1846e7b57080e9297', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 86, '2026-12-18T23:30:23.785751Z', '77ccf138d60f6f26', 'legal_read', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x01cdcad0a6181d8f8e21e9da69f0f2b82ec29892e008f3208cf2f17d72a6fca5fac5d7d359a8a27f3e89334a984cc86b2db3f77843af913370024c636db35fe956', 'aed317a38e5ef9e3a2af502ed354eabc', 200, 1, false, '\x43cb66c0f62ccefe', 21, '\x8965bd24a6b8656a16a35c186d63ead9c477093d94770fb5964da03db42cf09d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 88, '2026-12-18T23:30:23.796981Z', '77ccf138d60f6f26', 'legal_read', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x015eed4792222922902ef24b16cde9f3b6478ce4896cdd687162af33112aa981f8f2356cf7f565fe55f99f0a24c26ae37f02228c9cb55277d0edbbfc39ffa13d5e', '62a8fd071f6e56e28d277fa7d21c6038', 200, 1, false, '\x43cb66c0f62ccefe', 22, '\x4c10aeb9be9ee419f1962efbbf0924cf609047a82214ae02a877f4fa752cc997', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 90, '2026-12-18T23:30:23.810263Z', '77ccf138d60f6f26', 'legal_versions', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x012820f42c030d7dbb22fbf8bc91a763a9af322140216ad3ce2e278bffbdd104b74885e15172490912e14b4233aafaa34fb4ab2cabc150dbef8714ef12f2098b46', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 23, '\x8804b34bfb92f8561227bc989a5d80c5aaeed8580e9e627b8de58318333ef402', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 92, '2026-12-18T23:30:23.818926Z', '77ccf138d60f6f26', 'legal_read', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x01b0fbea70ac5e4dc4b7ce7ecf331077af97a0675a5192904cca93b54a3999c04c6c18adfccf3805ce929961f3e556d141c5da9a255a0809a27c2989fe420780c9', '4c77ec96b9c0f992c9b3d66f89672b2f', 200, 1, false, '\x43cb66c0f62ccefe', 24, '\x544252beec0923705fd3130231a26ce7b3e299df67a29194c49873fcf8660726', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 94, '2026-12-18T23:30:23.834023Z', '77ccf138d60f6f26', 'legal_read', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x01f79a62c58b4a2c0545994cc3c02702ceb51323acd15f5262561ff23e76b9a09d2c521050ffbcdd44c169bae28d52d404887a74bbf5925d83c07f999eb3c1d4d3', 'd75a24aa75de8e326fc9cdce9bd7a0d7', 200, 1, false, '\x43cb66c0f62ccefe', 25, '\xc1bbd39dbe9159457f093cd8453666c38a24b514734f5b7315ed688ada3fe79d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 96, '2026-12-18T23:30:23.844748Z', '77ccf138d60f6f26', 'legal_versions', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x010b5746859390d14c48949cd8006c3527e1ab980b50618a4906bd7cdb8be9cc14679ff7fa81b36897213a82c13e83d3c740038a0f9696bd1c4cc21eb1ac69e167', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 26, '\xa2c310befdfe36546e8a498a430eda0ce07279085056f377adcbe6921967d16f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 98, '2026-12-18T23:30:23.85845Z', '77ccf138d60f6f26', 'legal_read', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x01c1e67d3901fa22c5cc9e3edb30e5198ea676dedfd0c9cd6a48d261716420d729250e0a2b34c0cc60d108fbfcccdcaeeffd06ae17747efd28c499c99eeaf87226', '0d05f6181350084cb4ed4ccc96ccdaac', 200, 1, false, '\x43cb66c0f62ccefe', 27, '\x438d91ed9dec142c98f99f4cd5ca2e7614d566711fd30aa343565e41a5c3d748', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 100, '2026-12-18T23:30:23.869473Z', '77ccf138d60f6f26', 'legal_versions', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x018b5f850fd5af16f02b937becbcaaafd767d315581496f1a598961a8ae30dee3184462e13281d52592baf6711a30eab212ac0f5c8dba2077f902fb8198e14fdb5', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 28, '\xa0f740d74e4db6d7ee79c0d3ef41c481b8bfddb3afe19b42b65fa9d6e1962dac', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 102, '2026-12-18T23:30:23.880303Z', '77ccf138d60f6f26', 'legal_read', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x01b14e5fe61499483edbf9787f57ad5e2d692c88c743688b299ef138c7f0713d01ad4813cafbc0a523deb50d468ca30803ef2b16f4e25bee4e6c49bf0cc53f634d', 'e99b72ec81b39a21b3e20472aa36047f', 200, 1, false, '\x43cb66c0f62ccefe', 29, '\xbc0b94f58411beeecf0f200901307f9eace0c67eba50034e5da681e906995cbf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 104, '2026-12-18T23:30:23.895803Z', '77ccf138d60f6f26', 'legal_versions', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x01ce2dce2b9e52bb720b8ea3c31046bc2f4425a3228ca1b6b9528310b49285983d43636d8cec6792f539c5fed8ce1da5eebb83be725bbbb1cf273eaab841903d85', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 30, '\x7449a08e4ad4394c74da0c61568ad2a39666de4cc8d0267ded57e3c737400f82', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 106, '2026-12-18T23:30:23.908063Z', '77ccf138d60f6f26', 'legal_read', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x01f439bb9b51314cecef934f071cb65553ed01b705349fb7355e386904bd880263e2dd5e3c0d659a52b1dcb246ce56b5340f048382d9c36051d71b3f989eb0681f', '474d4ccb12894b21b3e0dff5c863bfeb', 200, 1, false, '\x43cb66c0f62ccefe', 31, '\x51d1bb7ef494dd10a90f3de571a0e7e7b011266dc5157b2655462cf59c4d642c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 108, '2026-12-18T23:30:23.921067Z', '77ccf138d60f6f26', 'legal_versions', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x01d705b192be9b9e861fa88b70513a96087be9a0bf9190b72b9aca8cedb236e7aed195398103d41f7e182982b0cb2272d32ce91704ab74a9f9be0a124d3876e612', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 32, '\xf186c30c4450f4f830befa2693c3b227bef4a16effcbb18b41f24e8c4044dea6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 110, '2026-12-18T23:30:23.932579Z', '77ccf138d60f6f26', 'legal_read', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x01a2b41655256c3cdf275f6bb9a64decad87b3d4831568b61a512e5ddd33139fa2b6a811068d5693e3fc6ad4d5ef12cfc5d9cad68ee07b0d0583a3438ab8f9dd8c', '8d24a1f3ae3de26cb46af60e46a7da9a', 200, 1, false, '\x43cb66c0f62ccefe', 33, '\x75161b2ca2b8b8611dee8c8a817a02a12f1116b6cefaf5f6e1385ebde01ffeea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 112, '2026-12-18T23:30:23.945625Z', '77ccf138d60f6f26', 'legal_versions', '\x6083382e44759a3a919623047499e98bfedcec8b0979d2e88452aa39c4a06222', '\x014ad30f404e81eea2a3fe94a3e79614d5ec62fdc3e11c662a5370e8ef820e3087de8efb35c7119d9538b220dca09d1ecff36f52bda70a690db0623d208af73fb9', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 34, '\xf4374408b18bcccf44ec6b22613382f94706ca31fa2b5cc448a39ff9e9e5cc65', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 114, '2026-12-18T23:30:23.954236Z', '77ccf138d60f6f26', 'legal_read', '\x6083382e44759a3a919623047499e98bfedcec8b0979d2e88452aa39c4a06222', '\x0106b41a457cef507f8645597d3a297af5104a274b6a691859d3f24bd969391fdb653604b8ee880d70751f668a6e51df08b91ab2e83cf163d16965579c8fa8d60e', '592ff3c5f39c4837e62c342a6e9bfd87', 200, 1, false, '\x43cb66c0f62ccefe', 35, '\x607fc129910741636767e5f60753791b2f619822ab61c02224c7564c84af6340', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 116, '2026-12-18T23:30:23.971294Z', '77ccf138d60f6f26', 'legal_versions', '\xb32dcfbefae7924735e5f9c5fc4096814f6cf2ad66d645edfd0fc27046f14cc8', '\x01a5eeba6ec585b1df27f68a12e44883d3d44adfd157a43eff729541092feb37223217e90d31f6eea89c3ccc7ce692e965aeef83e2b58fcec523d4c6725192af8f', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 36, '\x63437e2dc86f8f144d93abcdfe1213dfbb112ffdca649ff167d5d96a70655ff3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 118, '2026-12-18T23:30:23.979867Z', '77ccf138d60f6f26', 'legal_read', '\xb32dcfbefae7924735e5f9c5fc4096814f6cf2ad66d645edfd0fc27046f14cc8', '\x01dc6c82c062f827726c3dd20b18e7fd871431f14566644002bab47e7d9693f4dc7e158640a0c29b24b0476f02f580c33ddd8a908afd47d18ead094ad17389c0cb', '913a495310834a1b171a20ffbd77529d', 200, 1, false, '\x43cb66c0f62ccefe', 37, '\xae5941a06dcefc408341781f0aa2f0158ec94f27b7a2f9eff3be343a81fc7cd7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 120, '2026-12-18T23:30:23.990929Z', '77ccf138d60f6f26', 'legal_versions', '\xa77ffc9124aaca1c8e594107ab0a1003f2f9ca0a94eb8da846664e5c1d78bef5', '\x01a0c3f411f152b5bad0e3f2771113c9e244629304099813162219c2fa5eacc99f94083f2d5805eebdbea308e7c74f13346d9cd4505754210d8fa40bd5a51d0c6e', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 38, '\xbf09e95336d15c5137ba20c960bcc42aeb31adc7da86f0c85e65b4a579593291', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 122, '2026-12-18T23:30:23.999513Z', '77ccf138d60f6f26', 'legal_read', '\xa77ffc9124aaca1c8e594107ab0a1003f2f9ca0a94eb8da846664e5c1d78bef5', '\x01f8b35328795358c8d7ee6c0eb01d7dfa7b4ecb039aae39627afd737f9c9b822ead2292b083e0a3f7aded79b55dd85391223a24c10dbdd5113d128f86e2115750', '98108e77198e5c98bb1204c26bd6c025', 200, 1, false, '\x43cb66c0f62ccefe', 39, '\x1f7fb70e6ed5df514b717ffa634d5eb113ad2b26c5f7e071033840e5900cd191', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 124, '2026-12-18T23:30:24.022429Z', '77ccf138d60f6f26', 'legal_versions', '\xf03a55e72c68c6cb78d45651fcaae2a87fad30235417f5528e6fd1a50ad9f027', '\x0128ae4dbda3d942045da804ca624c5bf3798092514fb6ed4feabd9a2285bd428d56c190f61645772dc61766dc368287e9b058afb390dcd55763d53bce6ad76fe7', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 40, '\xc809b46bf987b40e8abe933011a2be1cf5b1dd699970a5a47e37198d27f54330', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 126, '2026-12-18T23:30:24.037594Z', '77ccf138d60f6f26', 'legal_read', '\xf03a55e72c68c6cb78d45651fcaae2a87fad30235417f5528e6fd1a50ad9f027', '\x01725841ecf97e111813c443f40fae1aeaa4925b90a8356b3b266ba323c7c6ac089d608cd36d45b966bca333d4c6d18593bb6303404ead8e3758aca54da01ab162', 'aeafa7ca28c70eb990a7f64be2d7726c', 200, 1, false, '\x43cb66c0f62ccefe', 41, '\xb520d71cce75a866015c9f40fbe9b654ba42b88d6f194a3fe6a7a2f09f560541', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 128, '2026-12-18T23:30:24.056276Z', '914d3f106a57e457', 'legal_versions', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x018bbcebc7834e7fad97c04b68263760b87302a35fd73e4b74e16db0390dd68ef12782ca5aa769450032e51610ef6cb15aa4e001be35f5848cdf2dd94f38d33415', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 21, '\x3f2ed609278cd348bb8ca08b3eea5d36a68c2e5b734440d5c0b9c26583401867', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 130, '2026-12-18T23:30:24.070048Z', '914d3f106a57e457', 'legal_read', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x01598e1130e58fda5b9a557b766883b9ebb9795016a06cb02cf444d8ceeba2cf5302db75c1624da86e97e49c3dae9847c2597f31e08ada4181e2b5afb2d07eea4d', 'a06d244dc90d193be91da631419a9936', 200, 1, false, '\x0831fd8be24fcb0d', 22, '\x2d95a6dc0b2075dd9a0d7c039c7636265a42041ba4e804a9798f2b5e94bbab25', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 132, '2026-12-18T23:30:24.085436Z', '914d3f106a57e457', 'legal_versions', '\x360ba235055453c3946c6ea378e52f670a5ae77b52809dbb18e8a52b54cb71a6', '\x01dbd05e6eb12ab47c20bb0242d4557372d60525fe0457c084c425e68989b5aecbbeee049ead4237d1d6b0bcebdef6ecc6e52bdce7dd6a9342e3eab166764e0cd6', NULL, 410, 1, false, '\x0831fd8be24fcb0d', 23, '\xe13e3cd110ef5c0b70f9a0a370e93266d5d21bd25b5544d9724105394617b5df', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 134, '2026-12-18T23:30:24.095649Z', '914d3f106a57e457', 'legal_versions', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x01a6221c55c1f8bef159392fdd15537b11c263ae2a19d43a30fe429b4a8a1157ac5a712ccb567e0cdfab2bcd284eb0cb46620163aae66d32ff7d5639551207ab43', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 24, '\xd95193863da91fc2c798ddca6177cbbf57fe300203798196322e5d9bd75d70dd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 136, '2026-12-18T23:30:24.107573Z', '914d3f106a57e457', 'legal_read', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x0105a9fb1074d07e7c7fb3991f051e357f059a3d003fd08e5b93d37622a3de37b602b168b328220134c5c3c08c5674738713fde35e94cad0f3159523fad0b54dda', 'eed80ff471dff155ef63f543783e3fc1', 200, 1, false, '\x0831fd8be24fcb0d', 25, '\xde285c288c90625fd5144fa974b77b04546b322fdfbfda5d643533f5a8586d46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 138, '2026-12-18T23:30:24.1218Z', '914d3f106a57e457', 'legal_versions', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x0191a4450c3e58898c36edc67d0c6c2dbc06bdbaa4b0ebf7d7d123a13348646da1f33df4c74db3b31e4472e88b687cabc89bc5c2958af6390c44c65274151ab667', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 26, '\x5368c24b6acad887966fc4d82a6627240d082cd6eda9b4b9581c96a0dac88ec1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 140, '2026-12-18T23:30:24.132901Z', '914d3f106a57e457', 'legal_read', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x01823210cebe988d5eaf0e07bf3c06e957083eb3957be48327f71c12b08a8580699a9a90a88362ff224a67009bf271dca17b27c542b588a79b371452ad8909b248', '7f638e3bb40638753d28d48abe4c6bb2', 200, 1, false, '\x0831fd8be24fcb0d', 27, '\xc0ab76807ccaae8c56c952e76124294f7878ba2692902790340e15b6e4ae428a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 142, '2026-12-18T23:30:24.147244Z', '914d3f106a57e457', 'legal_read', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x014b92bf97451edf94c05c4ab6b3dcd2348325a5c7553bfa2c7352f5aee35088f50ba8a6c4634cc3e98bdb6770ea2d440444d8f70267353bcfc04e8fd4301d5ed1', '69deb05136de20968fbf6c5b6d18f6be', 200, 1, false, '\x0831fd8be24fcb0d', 28, '\x93b7850bde2afb128baf6791b56b8b70c42527f885cf62797a55025648b12266', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 144, '2026-12-18T23:30:24.164978Z', '914d3f106a57e457', 'legal_versions', '\xc5bf256ab2a0c6eae542e60e3766dd5610c54d12c017c80823e4fbb19419cec1', '\x01b1466ac7091eaae8b20851bdd3a417ff9e3c70add19a8694dc87c9950ca2e5f0491d5a2091c23cc3089f846dc96f333b85097169b5948d630fc8af5d2ee86364', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 29, '\x406df9632fdf85e30a5630073307b5919210e8b938873039902e43e845805ff7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 146, '2026-12-18T23:30:24.177369Z', '914d3f106a57e457', 'legal_read', '\xc5bf256ab2a0c6eae542e60e3766dd5610c54d12c017c80823e4fbb19419cec1', '\x012bccbeddb6f0f70aecff100340e7d316059cab22b50982724a9710bfcd16a537eae9ef27ba421c977916b37189cc216496676c9a0068ef53cdbcf6430f619c8d', '7a28ba826b47d42ad879645621141565', 200, 1, false, '\x0831fd8be24fcb0d', 30, '\xd41a579834e7c6208fddf4c6da15647fb4074df1e41ee10e5262b768ec43250c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 148, '2026-12-18T23:30:24.204006Z', '914d3f106a57e457', 'legal_versions', '\x82b8f6df1274f4a6fb7a31b23972692138422eed1da4dc3d69ad8c8053336b11', '\x01bbb39b833caf8bd9ed08c45abd2081cfd9ca439d0b38afe4665b5b023cd38bc6837c3d51373a08837379f42b8694afde7b4f5d8e608176b527e427e443f73ba7', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 31, '\xebad9f6a2ab0f5b0822f2d91526170207c271ba2ebf2e48175f0ef53ea06ca5a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 150, '2026-12-18T23:30:24.215499Z', '914d3f106a57e457', 'legal_read', '\x82b8f6df1274f4a6fb7a31b23972692138422eed1da4dc3d69ad8c8053336b11', '\x0144ee2f02d0f3013a87ab6d7379228f76cb23c1cdb7c73963aad01e67d8a1ad5ad3fbb9457f7222dbced9322249c8b995e9059ccea1aea22f835c83572ccc21a9', '512b319aedea5af315e809ff97ca983a', 200, 1, false, '\x0831fd8be24fcb0d', 32, '\xf77deac72151437e471922a2217e9c9fd355c27e23dd7b2b4f7c8f9241ab244e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 152, '2026-12-18T23:30:24.236081Z', '914d3f106a57e457', 'legal_versions', '\xd027caa1a198950532adafa5ea2310ee9f01f516b70d076b8489e9cd8756297e', '\x0152892176e4a361684da141dc29412e025034635e8b2f44efd44c24c59463bc162e19f1783ae1670400a857e9562169bafe05f78e2ed31e34225918e83ea40b00', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 33, '\x94571268984963f91ebe5b2ddaf0a00fe06d24f87a60efeef45bca6034894fdb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 154, '2026-12-18T23:30:24.245779Z', '914d3f106a57e457', 'legal_read', '\xd027caa1a198950532adafa5ea2310ee9f01f516b70d076b8489e9cd8756297e', '\x012366cd2d923cc26fb79474e192f128bb4153b24e32e9087f17554403375f09da1f0d334524f4c572b357974e87104fcdf63110a23dedb3fc100e55cbfd83fd91', '0b596448dab9f4442d1b7792ee487476', 200, 1, false, '\x0831fd8be24fcb0d', 34, '\x2e1fc6647c404dc62c48d71602ebf9cf27de25f15a798007260ac1e923087d50', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 156, '2026-12-18T23:30:24.269758Z', '914d3f106a57e457', 'legal_versions', '\x736008a4b0bfb6baa06547ebca1b4c555a77098a7ad53ba12b52ff72391b3179', '\x0127f3a05448cca130dafaa66292d14497bc8622eb8408e5edc5521062fce105d7576c311bae02a8dda6de802bfcffb0fd56b8a352a24e4aa3c3c794c9cdcdd11e', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 35, '\xd7327b03950d18ab1b1f5537c3c1e7953598f500fd587f7f86dd8800117c2616', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 158, '2026-12-18T23:30:24.27961Z', '914d3f106a57e457', 'legal_read', '\x736008a4b0bfb6baa06547ebca1b4c555a77098a7ad53ba12b52ff72391b3179', '\x01b4bac7e05fe98569f0ae04a009bfb9386137be7e92a943ae07d4f20890d439540a511078dd96198ec63272f231eda7fd2747d57e15912ab49a007caa50b66b9f', '966afe777f6ab715242c59047e19ea00', 200, 1, false, '\x0831fd8be24fcb0d', 36, '\x00badee795bdbfee31e52390ea5e0c9ddd6ecb03867fadfc2abae27f9fb0539e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 160, '2026-12-18T23:30:24.291173Z', '914d3f106a57e457', 'legal_versions', '\x72c243f780d27f2e246bf966794598b13736612569a8f772077b813d3aa9d5d3', '\x01a823f5bfb97a75c33f5b833f51fbe8ac92c6960127e90e5aec707e68bc42913d321e3b764662d8086c4e46a12c37c4312421d6c891089490fc825aa088613cbd', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 37, '\x4e5e442d71600af9ce184747cc1dc748fc595c47d380cbda2903aa05a3a02e0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 162, '2026-12-18T23:30:24.300793Z', '914d3f106a57e457', 'legal_read', '\x72c243f780d27f2e246bf966794598b13736612569a8f772077b813d3aa9d5d3', '\x015f24aebb4dce6d37637269cc0e8b08f61610cfc746b54dfde5419222fea92edb19a392ed5eb852bccce7722001ac2f43fa4224ca95cff0690e35411cacc867c7', '10ef8b885aecb350a6a7e3a44b0b0b1c', 200, 1, false, '\x0831fd8be24fcb0d', 38, '\x05d6376f2b340d82fe0084a2e888e7077fa6df50cd85b8a071cef7570365ebfa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 164, '2026-12-18T23:30:24.312624Z', '914d3f106a57e457', 'legal_versions', '\xd1b657c26623442b4365e6961f776474cc931b90df7219761296b5d5bec8e9f5', '\x0141479cfdc603025149e726c7a020066395a8e0976d5f58e802d097e6dfa2d26733cd235db18bfb19070cf0ab2132cd686e640f1a9b0ef3355be94246891c311a', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 39, '\x0aa5a32aad4deec1a8f5e530a42e139ca9ba5d1dc0166e7c97b3317986d3b3cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 166, '2026-12-18T23:30:24.329996Z', '914d3f106a57e457', 'legal_read', '\xd1b657c26623442b4365e6961f776474cc931b90df7219761296b5d5bec8e9f5', '\x01fea3011d5c3a0c847fd4cec8a850f8770a949f8b108bb3b68071c03c49fd0e3b338254a080900ad6f7ccb1066aa4bcdda368a5cca06dbc111c63523a5390bc05', 'e65c5e1885bef9f8379734dab5720af5', 200, 1, false, '\x0831fd8be24fcb0d', 40, '\x9cdde251eee9f84a9481229484f04f091b9f44f801800bc78f3a4f524b9b5068', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 168, '2026-12-18T23:30:29.301891Z', '77ccf138d60f6f26', 'create', '\xc7ae7d63b5247a546a3dd33c166ca042444eb0fc81edc525294946b22d471381', '\x01080b49870d17dcba297819a08b11534554b352b98903acaae745da28de160da850c20464149171b13b73598f7f226126dd8ef951e4fe1d2b108e21f30f10e4d1', '8c840321f9768ebfa8b88a4a37d8688e', 201, 1, false, '\x43cb66c0f62ccefe', 42, '\x67a208fe2b0f70d49392d2da8dd632ee5a7148832d03739ffe68ecd999eccd6f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 170, '2026-12-18T23:30:29.340708Z', '77ccf138d60f6f26', 'create', '\xd42f9f21338604fcce8713dd6557eb7a9d74843fc3776c973b181eab4abc2da7', '\x0125715b307165c58e4f48f81862d5a6910dc21cedb7952b386ace31c707981b00ea936c7d7ceeac94492d92901d296736ae5dacd861536653ad5f454ed7eb4ee2', '6e6e9d6a443672c8ea1aa97845c7baf8', 201, 1, false, '\x43cb66c0f62ccefe', 43, '\xd9e4386214ce00917d9422e6326dbfeb5ce2167e3ba207c0cc8442c9e3373a62', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 172, '2026-12-18T23:30:29.386039Z', '914d3f106a57e457', 'create', '\xe0f49d53b7c5ad92d28b54d16ba8da8997ac9d3efbc45c80ee0dc4e4aae5b93d', '\x014f35adb0f37027ffde4d297c931033b52f9a4075618096e6adabb0ea83e0910f74182a0496430d11b4ad1faea59b53848996936065ab8ec1836294a92efc514d', '37bff12a42eb7563ea3e06b51189163f', 201, 1, false, '\x0831fd8be24fcb0d', 41, '\x514f4608471ace3a4bdd713a9c78e7e7d358fe829b717dc9f2a09b42b4e57323', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 174, '2026-12-18T23:30:29.4194Z', '914d3f106a57e457', 'create', '\xc5ff1bd6f959b718b2413ad192e162309ea61637fc53ac9922d4366454aa92d0', '\x012992e0de944e601d5898134549b68df8b0b6916e0061a4c0f04178cc62273b49bdfb239a1fad5da8653e3d84426cee77849bc08a269263ba6ab22b905fd82f77', '506eb97ad5299597e4f9d5fa81146172', 201, 1, false, '\x0831fd8be24fcb0d', 42, '\x828b1e718e4d12a5aea4da77e1714102438e811a4c0f840b020cdad1e73fae72', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 176, '2026-12-18T23:30:29.429374Z', '77ccf138d60f6f26', 'legal_versions', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x01b4d784db50043caf16af1c5ab2090a0d98c185c64b0dcc5265c21b7511f211e4e3619a34ce3c67a784872488ea48117c0821974aaa08841035f91b792897eae2', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 44, '\xde1cd85762abc44c8c7a268fc9dc2725ea5be23c0b49ffb7eaec0c04e7620f22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 178, '2026-12-18T23:30:29.442018Z', '77ccf138d60f6f26', 'legal_read', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x01a8ccc86e7720a94cdaae6cc540a8abe558c4cbf2681476f4b43b3645afddbb4b2943820cea17fcf0d61f9ee25fe738c99c4dda1e2fe90e4061392e8f8f439ee8', 'aed317a38e5ef9e3a2af502ed354eabc', 200, 1, false, '\x43cb66c0f62ccefe', 45, '\x99510c11543031799ce573a2ae9cdb7acb7e06da123292e67f58681832e5672d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 180, '2026-12-18T23:30:29.458172Z', '77ccf138d60f6f26', 'legal_read', '\x68215a3a54afe5909804d2e24310b42f4ada704953b1906b376f6f79f22ebc0f', '\x013c533ce0321b618a30e8bde02f143948f36f5597f44c1cfb3aa53b794ca8c485c02af9f5fa295dc8241374ab1502befeb3a0f0a6579c576a1baf3aca12b36e6a', '62a8fd071f6e56e28d277fa7d21c6038', 200, 1, false, '\x43cb66c0f62ccefe', 46, '\xe1f8f2d335d4fcdc630eebe966d3eee39d2bec7bcc7b69e8bc52ddc29dd8469a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 182, '2026-12-18T23:30:29.470044Z', '77ccf138d60f6f26', 'legal_versions', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x01f5fdde4a9394a90ffe7866147582dfb77aaabac0027f9c47dde99afd7414643c5db181ec8e7aa3e4873764cb65abae42df4db1105d110632bb9bdbf273252de7', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 47, '\x7a180d9e8cce54b7066cdfd1294af150828f568d8a28696989f9f00f35cb33a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 184, '2026-12-18T23:30:29.482137Z', '77ccf138d60f6f26', 'legal_read', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x010a7c06373362d6845f3bff021412e2316d94fcea398026214b6d36c42ccb67a817def39da273a4fcb0c974a3175c490b25e713e8b65536962c5ea8d7e0ed18ed', '4c77ec96b9c0f992c9b3d66f89672b2f', 200, 1, false, '\x43cb66c0f62ccefe', 48, '\xe96f292c737031f3a177a818a6fc3f7e8c5c6bec41a8bc2b1ed7ba5a462f5f43', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 186, '2026-12-18T23:30:29.494314Z', '77ccf138d60f6f26', 'legal_read', '\x1bc46613fe6d5cb371044d7e33293a921c29454f646ec6e991acbddc3d14f024', '\x0161f38b53f54b568ee5c967213033035b3f73d5bde4529540560f97f07212d569c33cdb427de959b5b8e888d6f43edce7150bf251ca760ce98f1fb1743bf71423', 'd75a24aa75de8e326fc9cdce9bd7a0d7', 200, 1, false, '\x43cb66c0f62ccefe', 49, '\x2b314ef3673536009e665f02ad24b4799d85eacffc045e991786d978a60cd6f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 188, '2026-12-18T23:30:29.505699Z', '77ccf138d60f6f26', 'legal_versions', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x018c8126baeabd2edf3415840e83388ef6fa54014f291030de6e4eaab59ab3b24081975d540d11529d62d331f93d3572fbea0187c518e8d6a2b977f3e6de6f2ece', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 50, '\x65c87beee7e98ab57cf1439dc4aaf3b4803ebefcc7edd292b02bb30a6909c0f1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 190, '2026-12-18T23:30:29.517346Z', '77ccf138d60f6f26', 'legal_read', '\xfb056238c19eadfc0be79e2dd56d798c24f50bbbcf1fd1d28966910cbca8af1f', '\x013a418100564ac720f88cf65ba71769db79f0b0ba81ad320098e0c98b9b62ce49d12f2090489c00e4bdcdefaac08fb226f1a9b96359d0c8d13346205aeeab81a4', '0d05f6181350084cb4ed4ccc96ccdaac', 200, 1, false, '\x43cb66c0f62ccefe', 51, '\xf0108bc1540c8fcd82d5a36d3d7277612278a843c8183f09546572eadc944954', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 192, '2026-12-18T23:30:29.536612Z', '77ccf138d60f6f26', 'legal_versions', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x01cb7fe8b9b7981e75f31317b40c8fa0df79b149b984a087d8896e87539af081fc13b3969dc1105a02ee04722de11fbd673977ef48812cbc02ac6169c69f750ddf', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 52, '\x03a7047ff3fed99d5531fa1df7680ca916b5535309127781cdc3c4fe7e9a0660', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 194, '2026-12-18T23:30:29.545687Z', '77ccf138d60f6f26', 'legal_read', '\x9ca94d9cf51d12cdea024e7f046580169f7657e0ba7290c968d6009826b5bb9d', '\x018afbad978b6764860771331d6c821c2cb06278d0c3eb75cc78f5e4a934edab78587092ababebeea88050d433b2d9c4710a9400a340fc27e9e6612bf3c1fc6d83', 'e99b72ec81b39a21b3e20472aa36047f', 200, 1, false, '\x43cb66c0f62ccefe', 53, '\xf3b259c1d73ed778e39fd484ef2cdfdb37455a26cca235019ae9af73edd9f5c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 196, '2026-12-18T23:30:29.562939Z', '77ccf138d60f6f26', 'legal_versions', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x018f296c04a8b63ee3cc0e4133e8b7d018353c53153b5eee3c5eb7198a527ad2c8c6b78a60ab4b58b2ca6891eadffd6f1725d7ef8e65c2cf6bbd6821fe3abebdee', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 54, '\x520387bcf69fef95b5d5744a02e561d879620e76c11fa8634023feb24b4c6a89', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 198, '2026-12-18T23:30:29.57179Z', '77ccf138d60f6f26', 'legal_read', '\xabc3024f7156fda3d64feb4d25a0ad4b58c83884d4e39fa4cc9320b8a9f704b6', '\x012774c350d963a76d0fc6cd220e6472b7f82ac308bcf71c9f8fed4cb4406f9de29dedf113d6d83ec3e344c4018fea68a30bd57fad5a99ccd8aefb2b7eb0a16ba9', '474d4ccb12894b21b3e0dff5c863bfeb', 200, 1, false, '\x43cb66c0f62ccefe', 55, '\x1f557447a75bbb3c8c1cc61d46dd91fad27edcebc035d34d5b79b8fdf5d50b57', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 200, '2026-12-18T23:30:29.592728Z', '77ccf138d60f6f26', 'legal_versions', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x01148a3e48b5f8135b603f793f2caf011aa0e1fc64de818cddb2d2c0c2d551352dae8cbdb1ed7ba4b506446ec7f53a8c6c9d68d5cba49cc395413cd5bef23bcf3e', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 56, '\x1a5f430fbfc6fa736aabeca181829731f239a6ecc00c3d83faf3461c81628a75', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 202, '2026-12-18T23:30:29.604235Z', '77ccf138d60f6f26', 'legal_read', '\x1fe5d017046207cee2cfc1b4a5d89ca375b6d4111ecf854a2cf515348c27dd62', '\x01e5c38695d5907cd647ee02115fa958e66cd2441fdae119b69d3d55005a4df5adc5b1426ab38345fe24b0122eb5ddbf610ddfaa789c4613834e8a38d7ad6c496e', '8d24a1f3ae3de26cb46af60e46a7da9a', 200, 1, false, '\x43cb66c0f62ccefe', 57, '\xd6adfd0843f81bbab24565847ce3fecad1506c866a4c939f80ea22e7b4caea70', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 204, '2026-12-18T23:30:29.618885Z', '77ccf138d60f6f26', 'legal_versions', '\x6083382e44759a3a919623047499e98bfedcec8b0979d2e88452aa39c4a06222', '\x013d2a17256c54bc005c3016d5df64244d06723b8dffbebc977aa6ef301b9a685b1bf42d907ccf07cfcbc08795578fc4dfe3ea43e385c55689ea3bc5712719804e', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 58, '\x9a5da584f65c7494eb7744d391c95687a7b2a92a7fd96103bf35f760858e89b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 206, '2026-12-18T23:30:29.627458Z', '77ccf138d60f6f26', 'legal_read', '\x6083382e44759a3a919623047499e98bfedcec8b0979d2e88452aa39c4a06222', '\x01fd7b2078a13adb9eaaa5b3729f3c66b9e06a8d4b246eca5325fa8ed91f1b8355da88c016b01e8e3c031106a57ffc61f4850aba842240e1b74aaf65cf71d0fa21', '592ff3c5f39c4837e62c342a6e9bfd87', 200, 1, false, '\x43cb66c0f62ccefe', 59, '\x43bb93db687dfaacfa3b105f7ebc57c2bf7d276cd216f2d5035a2c668cc5ceb1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 208, '2026-12-18T23:30:29.638797Z', '77ccf138d60f6f26', 'legal_versions', '\xb32dcfbefae7924735e5f9c5fc4096814f6cf2ad66d645edfd0fc27046f14cc8', '\x01d2fdeb0b0c346209f51349d22c3e9387b7d0c4163f25838b4436ff554f97c07a0a345a9a9de70ce95e22ac58243c113b4683407d391e75b09b59581ddb771665', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 60, '\xd7cf4f67a271486135e70ed7f04bbf3fbf5eb226d3cdf035993845db33dc5e23', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 210, '2026-12-18T23:30:29.647606Z', '77ccf138d60f6f26', 'legal_read', '\xb32dcfbefae7924735e5f9c5fc4096814f6cf2ad66d645edfd0fc27046f14cc8', '\x01ed71a7f9b54c4b0689d8a142990f4be38d828311dd57927a81f3af9e44c2c777a012ec780cb421725bdf9356154a98395173014200ecae8e74e744bdea52931b', '913a495310834a1b171a20ffbd77529d', 200, 1, false, '\x43cb66c0f62ccefe', 61, '\x4593978feef89e04d6fdeb7fd327ac6f20a0826d25e457717e7d0aaf41280302', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 212, '2026-12-18T23:30:29.659268Z', '77ccf138d60f6f26', 'legal_versions', '\xa77ffc9124aaca1c8e594107ab0a1003f2f9ca0a94eb8da846664e5c1d78bef5', '\x0127f32b69100fb2de7e11881adff37f784a26ed1dafd4434b2f5779460d8d0e58219e16c4f3c5a5f1df5a69a21879ff5d8cabb4357146540172abc09e2f05f6aa', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 62, '\x4e80562782ddf98e13556712a1188502595656d1a0ce979e19fe130bb9ddb021', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 214, '2026-12-18T23:30:29.671325Z', '77ccf138d60f6f26', 'legal_read', '\xa77ffc9124aaca1c8e594107ab0a1003f2f9ca0a94eb8da846664e5c1d78bef5', '\x01df46560fb29053c1030b01ae5821a4da91508b089d0dfad9013a321f6903c047d63f72e1cf62789367a03c0fcb8742fa31a394febac6af1662176e466dfaeb9b', '98108e77198e5c98bb1204c26bd6c025', 200, 1, false, '\x43cb66c0f62ccefe', 63, '\xd4f5187286d89401320112fa7c3994cb7740f38a98ea302f90e58f64d007bee7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 216, '2026-12-18T23:30:29.68439Z', '77ccf138d60f6f26', 'legal_versions', '\xf03a55e72c68c6cb78d45651fcaae2a87fad30235417f5528e6fd1a50ad9f027', '\x01f137cf2b18ae5e511a7b9ab9cd5ab2847361f21208ac9bed9e305a225183516743e387557d88cafd3eeb8af2bd3878fe60714a70d35ec73a63cd0245f0444dc7', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 64, '\x1aa9eb6f44d60d86b6a408e02889f4b3a2fe0ba0d4210e40ffd1df48ce9fd6c9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 218, '2026-12-18T23:30:29.695062Z', '77ccf138d60f6f26', 'legal_read', '\xf03a55e72c68c6cb78d45651fcaae2a87fad30235417f5528e6fd1a50ad9f027', '\x018893e9d4631b774d0eada66d743b41d4ce66623440667ca36d16e21ddbf82ec41fd30c26e2b48cfdeca6441bb890fc0bd13b4b7cea2770fdd7e9bc76a1753172', 'aeafa7ca28c70eb990a7f64be2d7726c', 200, 1, false, '\x43cb66c0f62ccefe', 65, '\xba4c2a5df0c109d6e5388dd62cafdcdfac241d5285faf7126261dcbcc9e83561', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 220, '2026-12-18T23:30:29.708636Z', '77ccf138d60f6f26', 'legal_versions', '\xc7ae7d63b5247a546a3dd33c166ca042444eb0fc81edc525294946b22d471381', '\x019b62b9b496bde74fbf3616ef7c410c9a1f768df28e2a0cdbe3c0772243c8e0c667b5f07227f22eaed0ab51082b0e4459c59fcd5323d2d0e972eebb45ca503edf', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 66, '\x015d1ae3a9a443a02473f9257a14c4fc23e9f0dd9b5188faf886d9b16e88639e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 222, '2026-12-18T23:30:29.726077Z', '77ccf138d60f6f26', 'legal_read', '\xc7ae7d63b5247a546a3dd33c166ca042444eb0fc81edc525294946b22d471381', '\x0138a6a650b8ee3ea3563b8af20e0521d8659a5b014b4f32db1fd289c5a6257d1d217afb5d241bf1b18c6933807cdc1db130b9143932313e5115eabb2030d6b3bd', '8c840321f9768ebfa8b88a4a37d8688e', 200, 1, false, '\x43cb66c0f62ccefe', 67, '\x7d2088d01256f8d54e605df07604f0a857fa82c46cebca64c7df5e929bc61662', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 224, '2026-12-18T23:30:29.749431Z', '77ccf138d60f6f26', 'legal_versions', '\xd42f9f21338604fcce8713dd6557eb7a9d74843fc3776c973b181eab4abc2da7', '\x0144699c32d2b05b2c7cfbc7e1e58c2cdb12ffb776a864b7e86c4e604eda56847ef7ea58deab3989ff58fc92bc172945992adcb8efa725c6a09e6debb6715e4b3a', NULL, 200, 1, false, '\x43cb66c0f62ccefe', 68, '\xda53e57c60e8d3c7b55fe97d84f858cee69fd59ae834b5fbe6d078d14303d27d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 226, '2026-12-18T23:30:29.75871Z', '77ccf138d60f6f26', 'legal_read', '\xd42f9f21338604fcce8713dd6557eb7a9d74843fc3776c973b181eab4abc2da7', '\x0117cfd3a3d042a5bdd96f38a8903070443981e0afd31b49a659e5709357ea2e522fe347ab584f91a413c8a54f0942a335e06b772f6e285171d9946427c23d0cce', '6e6e9d6a443672c8ea1aa97845c7baf8', 200, 1, false, '\x43cb66c0f62ccefe', 69, '\x88822dfcfc66b492820142103f8e396132fa5f267e96943d0d756ec03f871656', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 228, '2026-12-18T23:30:29.772399Z', '914d3f106a57e457', 'legal_versions', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x01f42e01ed5924941c27661b338e514f8a16203c62b4c5e8930bac795135f2f8608de62adb16a439069aa1e39d97b697be5b41e13b9df6387a73b87e2f759297c4', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 43, '\x3d0a11391e4985898485ec90f3f2efcb7370e41bcbcda5db61f0e73507e30358', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 230, '2026-12-18T23:30:29.781044Z', '914d3f106a57e457', 'legal_read', '\x8604b3da08efaed9016b3e90f40104282e6e6a3364bf33760c17367b5fd753b6', '\x01a9c30c74e87c77ca5c47a7d59de2c3fd0b290b47fdb9137a74d2d66c48b656fce5773168ca9631fed3e2316f43131b4bb6a7b5c2332a6b088eeaef79740a2f80', 'a06d244dc90d193be91da631419a9936', 200, 1, false, '\x0831fd8be24fcb0d', 44, '\x3d6a24bcf0d9fff6e8fced6b034e955bc720a72ef1ef84b2ad41c64633f8b6b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 232, '2026-12-18T23:30:29.793617Z', '914d3f106a57e457', 'legal_versions', '\x360ba235055453c3946c6ea378e52f670a5ae77b52809dbb18e8a52b54cb71a6', '\x01ef5d3a9b0047c5731dc1ccde88f8acb1004f1e5a6d64e1942ce406fe9b3949ddcebb4ed7f6aafc1c470dc1e54d50d0661893e274c8a6aa88c8470e77ce102513', NULL, 410, 1, false, '\x0831fd8be24fcb0d', 45, '\x43ec0b5dea7a25176bb36714246706786d9da1604b95e3852a65cc68aabf3204', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 234, '2026-12-18T23:30:29.806234Z', '914d3f106a57e457', 'legal_versions', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x0158c534168f6bcf8d20347434b27558b0d439f0f81297f54c5acb452961c1aac237bc9987b252d7ad352ef9f998b1d280a22ff75c318be6b3892b55042e0530b6', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 46, '\x18d224475b8dfbdc1a91ffee794337c45d90bf187baac3682ab41b57f01422f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 236, '2026-12-18T23:30:29.815336Z', '914d3f106a57e457', 'legal_read', '\xa9c633f1d23c3c70ecabc3a279328ba77970a81b3f9e1a0ec6175eefe7f119d1', '\x01c4cd0c0ec3eec8bd907d4cad26ca23e76a26ff8912dc1a9238b16cefb72d8df03db03f4a5147444ab1ad56bb0dae9a9dd4e3f2fdbd4e9b1d9f704c9bcbef1832', 'eed80ff471dff155ef63f543783e3fc1', 200, 1, false, '\x0831fd8be24fcb0d', 47, '\x8960c8423212a9f7ea9447163f955f5c5df49439964203fbcef7ec1e38ddc47e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 238, '2026-12-18T23:30:29.826477Z', '914d3f106a57e457', 'legal_versions', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x01ae6ada771faffa916dbc4817105559a73a511503f952a50c742c2093220b5c7226bf6e42c818e4bfca6632b6ead65deb54e74212cb52ff3a969c2151282675e0', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 48, '\x448c330ee0bbc10320d146cd8f922b3d293001d1ca3de55aab70f675f7bc84a6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 240, '2026-12-18T23:30:29.840927Z', '914d3f106a57e457', 'legal_read', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x01fbaceb93049605b842cc8aeff82ea42a07f8a255ebacdd533b55ced68afa579c9c8ea50a41b6f86be26b99b5a64275e8ee44fd179e38101da7b7aa6e952efc87', '7f638e3bb40638753d28d48abe4c6bb2', 200, 1, false, '\x0831fd8be24fcb0d', 49, '\xa57d6a55d11621058c600a78896851c7de6d949d19e810487bad8436f4f212c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 242, '2026-12-18T23:30:29.8522Z', '914d3f106a57e457', 'legal_read', '\xb5fa8892cd9f30e96d742e48cbb1487b43547353afcff14890ea2ea54108b164', '\x01c42a93df8ee0c04085b742110da71c06bdbf8b55707d42f943e07f1c741a4ed40c5e8ee89b02540411ae2e80c0708b6962c2f57ae719f4d2bec85d7b496a5e49', '69deb05136de20968fbf6c5b6d18f6be', 200, 1, false, '\x0831fd8be24fcb0d', 50, '\xe3549376319a85d470649330f9f70782fb13b145701d1d9df62da26a4a669d55', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 244, '2026-12-18T23:30:29.863082Z', '914d3f106a57e457', 'legal_versions', '\xc5bf256ab2a0c6eae542e60e3766dd5610c54d12c017c80823e4fbb19419cec1', '\x01bc1da83a0ee42808fbf1ea9eec2b728a86a46d87e28760a14b60c2e8f410aa8160a22b43b15f77469166af8f87271388412794cb0e08ae14a81e100aa2f8a529', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 51, '\x0fe781cdedbfa834b7592d53111e83c328a2e918f2bc0b751735681b4c8e0864', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 246, '2026-12-18T23:30:29.873341Z', '914d3f106a57e457', 'legal_read', '\xc5bf256ab2a0c6eae542e60e3766dd5610c54d12c017c80823e4fbb19419cec1', '\x01a9614f95940ab2b748e52715fc8a355c3b490c8df4573571f3930a99a2d6c7e394983fd8cf318fe20052c8087a979bf8e8e54f5193ff8df3f6acfd4e8376a7fe', '7a28ba826b47d42ad879645621141565', 200, 1, false, '\x0831fd8be24fcb0d', 52, '\x74b1010f6af05d1c0069a22a1fc2e1a2a7e6fc427d764386f975f2729628dcfd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 248, '2026-12-18T23:30:29.885286Z', '914d3f106a57e457', 'legal_versions', '\x82b8f6df1274f4a6fb7a31b23972692138422eed1da4dc3d69ad8c8053336b11', '\x01052c6edc9792a403fab74ab197d9d5751099733308396c1cc782f1ffab949f9f6826c878e15b2d9c9255705d310fbd62a892c5fd8ab0bf6e6e36b00b51625303', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 53, '\x739b1bccdfed0ca03bf15fc60e34daa083841130793d4278163cb2a84074b557', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 250, '2026-12-18T23:30:29.898667Z', '914d3f106a57e457', 'legal_read', '\x82b8f6df1274f4a6fb7a31b23972692138422eed1da4dc3d69ad8c8053336b11', '\x015ec2e19baad3d201b1934763f6d67f073339fcd78200e4c642e10cb75450cb2c58a415b7b2b32d9d5cd7d32a8ec470ebe2f787eead295f255121c1565b4be4c8', '512b319aedea5af315e809ff97ca983a', 200, 1, false, '\x0831fd8be24fcb0d', 54, '\xd47b417395dcd08023753a2c87b8406974148498c94ac27135c51d3849387d38', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 252, '2026-12-18T23:30:29.912036Z', '914d3f106a57e457', 'legal_versions', '\xd027caa1a198950532adafa5ea2310ee9f01f516b70d076b8489e9cd8756297e', '\x0112be05412339d26ae4baa72e7450d66c113ef57a0f746bb9802f4b299a1bc3af188160740f04357d81855f046407d3f0c7f34f293fd2ae55e00cf3820bc3c183', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 55, '\x9606a3a8280e2165ec632aec6ef2c27ec0ff2a9f48d7edb1f8047a42bb33ea00', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 254, '2026-12-18T23:30:29.921994Z', '914d3f106a57e457', 'legal_read', '\xd027caa1a198950532adafa5ea2310ee9f01f516b70d076b8489e9cd8756297e', '\x01a30540922f231ca0d877423c16a5b7697a65d503d71078ecf0553203160992ccb4e37e34deb5a6872cc0705c39f450989d45c8b399bbbc73ebe213461bcfa247', '0b596448dab9f4442d1b7792ee487476', 200, 1, false, '\x0831fd8be24fcb0d', 56, '\x3391281c97b5ccffc8d4f91fd24a9a1d0c4f66dc3c8e5854e768b219c7de1eea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 256, '2026-12-18T23:30:29.940188Z', '914d3f106a57e457', 'legal_versions', '\x736008a4b0bfb6baa06547ebca1b4c555a77098a7ad53ba12b52ff72391b3179', '\x0135fb2c0cc207c28ced4a04975ff69a2fa0c8e99e6382525e112fc4bea76ef60b207af3918a461f1cce83e9d1315ff2fd78376c51c4d76545513b679f868bcca8', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 57, '\xbb02ffda844cb93005b3bf2f2585c28cc2812e25f5ac9b407a4f85d6f79a9955', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 258, '2026-12-18T23:30:29.949601Z', '914d3f106a57e457', 'legal_read', '\x736008a4b0bfb6baa06547ebca1b4c555a77098a7ad53ba12b52ff72391b3179', '\x0146c361da3c2530296781dddc189191c02b322d5f172cb2fab13887d44895aa90e00f9122cd5698fc3541ddae71a7df5792259fb083808138fcf2f312ee4cfe46', '966afe777f6ab715242c59047e19ea00', 200, 1, false, '\x0831fd8be24fcb0d', 58, '\xc00920c321efb5bd0b07c174f2220a8591064eb998ef638eabd71fb5d2daab27', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 260, '2026-12-18T23:30:29.962461Z', '914d3f106a57e457', 'legal_versions', '\x72c243f780d27f2e246bf966794598b13736612569a8f772077b813d3aa9d5d3', '\x0134226d4faff27c61aac8df4367ee72c9f5c2e954783e890ed5d41d69eadfd8791da88b94c3499701479dc30a7a3b20830e38ed0eab47d55343e1a8a22dc6cc90', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 59, '\xafdcbed52302d6c7b7b8c0ef8273f71f449bb1e4509a22024b1cb2ff0daa40eb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 262, '2026-12-18T23:30:29.980931Z', '914d3f106a57e457', 'legal_read', '\x72c243f780d27f2e246bf966794598b13736612569a8f772077b813d3aa9d5d3', '\x01c24d7b5999946059eeba61b59e4261bdedba8da037cc477ce1e3c99969f67f35a563cfaac7ab9866c9a2b266cc0109c9f4834bf78448ece5b77b06f48bcf687a', '10ef8b885aecb350a6a7e3a44b0b0b1c', 200, 1, false, '\x0831fd8be24fcb0d', 60, '\xbcf44d8cef05ec266fef85621f91fc26d6458b0779114871eaa65b9e4738abf2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 264, '2026-12-18T23:30:29.9987Z', '914d3f106a57e457', 'legal_versions', '\xd1b657c26623442b4365e6961f776474cc931b90df7219761296b5d5bec8e9f5', '\x01281633bf4b8dae9b86355122cf0a31da16e5254d55e1445ce563a5f1b3942cfb5a75ba29eef6982e336847132b06c37178f2c09e38f3dcf680b7d5e0f504f61b', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 61, '\xad4e2c2d67865a164df9703dca01467449a4e20afa291ba099078b33de6f04ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 266, '2026-12-18T23:30:30.011989Z', '914d3f106a57e457', 'legal_read', '\xd1b657c26623442b4365e6961f776474cc931b90df7219761296b5d5bec8e9f5', '\x01607475bba755d36abbaf662121cdab15730c6a64379e11a8a2bb9ba60fa9bbff874f2a7d5f62837b73f3c471486f50a6523435165dae3994dba2921b65364064', 'e65c5e1885bef9f8379734dab5720af5', 200, 1, false, '\x0831fd8be24fcb0d', 62, '\x551e872603e784d60fe7de3289962613b911851975837cb5c5116240a1fb3f52', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 268, '2026-12-18T23:30:30.028992Z', '914d3f106a57e457', 'legal_versions', '\xe0f49d53b7c5ad92d28b54d16ba8da8997ac9d3efbc45c80ee0dc4e4aae5b93d', '\x01d198ae3c01d1e6e6ec7b2b2896e177252c5be3cffa9a3ddaba3857ef08550d37c04fb22706f0f0d8925b2e3405036fd2a39fc17d4180f73c628f75ccb3512113', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 63, '\x8c506f7b740e2e75b4d6e76c361575fa616f2c170d25a78c46c2f7c21028c18a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 270, '2026-12-18T23:30:30.042893Z', '914d3f106a57e457', 'legal_read', '\xe0f49d53b7c5ad92d28b54d16ba8da8997ac9d3efbc45c80ee0dc4e4aae5b93d', '\x01c354140e18ee799b73799b3abd656d13b7a5df7446c6d0f525d497bc4df3d9fef56e1c8f00942eb54174c6bccaefd2e939cf9aad84781014528cc36a70781742', '37bff12a42eb7563ea3e06b51189163f', 200, 1, false, '\x0831fd8be24fcb0d', 64, '\x8ee1912bd313881e33188598e01cdb2850ed86dab2853c4daffe930573645791', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 272, '2026-12-18T23:30:30.058505Z', '914d3f106a57e457', 'legal_versions', '\xc5ff1bd6f959b718b2413ad192e162309ea61637fc53ac9922d4366454aa92d0', '\x01ccfe1f1fe73d4f669245c1d8fa4ed28b97cb219760bcc48cacf809764df7454f5284fcc1205aba8141be848f68e560ad526be8ed618bb0db42bb78660100f288', NULL, 200, 1, false, '\x0831fd8be24fcb0d', 65, '\xba32184f20f3cc2ed00b2e1793b961170d717c6f8acb9ac33a19798cef81e4e8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 274, '2026-12-18T23:30:30.071254Z', '914d3f106a57e457', 'legal_read', '\xc5ff1bd6f959b718b2413ad192e162309ea61637fc53ac9922d4366454aa92d0', '\x01bb2827da669c607e5643d39914b84b4252af108c8f102c6e7ca0f50a8091ac40cd699497478662d3d7fa20df4431fa0cf6936fd6c87a18d78dc567a462eda1b4', '506eb97ad5299597e4f9d5fa81146172', 200, 1, false, '\x0831fd8be24fcb0d', 66, '\x5b1f77c5432394333d290e249594002f4a9794276d2b522c7d653bd21fcae063', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x43cb66c0f62ccefe', 1, '\x013c9f30157cd0278576460a3ac54bd00acebfcea432e1ae901877ab9063909c2e3dde307992230c4337b2fb6ada4aa0f0acb7bbcedf464270c44c511d');
INSERT INTO vcon.audit_key VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x0831fd8be24fcb0d', 1, '\x0197196bd5cfc3a767ce094607f3432f3278fe012109c75e4862021911740afa74330b3efcbbb4036c5b48c2e51a74294d9dcf7ddd61d7699931b4d099');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x02f31e2c3866ab13', 128);
INSERT INTO vcon.key_use VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xf246e5da6336f89f', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', 2, 1797636627950901000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', 4, 1797636628785055000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x3d8d65ec25546477', 2, 1797636599562189000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x3976dd5609f9a6744e594f45bddbfe71', '\x1310b844dc73edcfab4078ebd7162fcf', '\x01ce85000411781026d228d25623496f67bda18064a11a479d56bf445ffba704b70870', 1797636616049972709);
INSERT INTO vcon.membership VALUES ('\x82324885e8aa2c5433727c6c00bbd19d', '\x14cf2d4cf31c854bfd9698bbc623edb8', '\x01ebb2d7fe2dc55abcccd4de56242cfc0b45ce0dfe700b326e1f02dfebb2d9ef2d40afc0', 1797636617583117730);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x1b86fe43a739fb773abaecf39142c267', '2026-12-18', 12, 12, 7401, 1797636627029116496, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xb4b6629a7f6c758e493ad82ddf21dda2', '2026-12-18', 10, 10, 6237, 1797636628016546280, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x2517154854346d99', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-18 23:29:57.230121+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-18 23:29:57.276006+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-18 23:29:57.285588+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-18 23:29:57.286496+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-18 23:29:57.289155+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-18 23:29:57.29718+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-18 23:29:57.298202+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-18 23:29:57.306254+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-18 23:29:57.309006+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-18 23:29:57.309575+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-18 23:29:57.310762+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-18 23:29:57.321739+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-18 23:29:57.329634+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-18 23:29:57.332534+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-18 23:29:57.338937+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-18 23:29:57.345327+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-18 23:29:57.349748+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-18 23:29:57.354523+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-18 23:29:57.381484+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-18 23:29:57.382308+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-18 23:29:57.382792+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-18 23:29:57.385091+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '1b54dcc242c13d18a5a698980cc7c348');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xb7f25dedfe5efaae48701faeaa3126f7afccc1324b0f053c28d054f20e181870', '\x015f61dda2b07683f6dda51f9c08a916a71f198f77a1453bc858fa79ce3532080a1c26ca3e', NULL, NULL, 1797636599590215000, '\x02f31e2c3866ab13', '\x01e481d6d28c4c18eee7a7072ba7b5bfa91ef4f923b464750d6c8c1dae9d16945e94b120555789cba557ddfc54be7751a4ec39a2319df383c7ef971322', NULL, 1797636599590215000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x383bcb1cf90ba202c38cca694b8557f3a1b4b70c04cea4da29415196f5c90383', '\x011ca0810bc5bc7d7cdca3a78d9052dc684a6f6926b5c2f9e2fa49ee259be741f2b73b9481', '\x0127400722d16d8c72801a5794f7c0882c515ea62a70e98d9a25edb68e9c62', NULL, 1797636605316800000, '\xf246e5da6336f89f', '\x0102bb4fc6c9a0ffcf7dc80b50c93de29b7af0fb2e41209f1dc9b9f6ecb21828975d4ad9516bf402b3365aa0262895a371169dfa9b816416936e03da56', NULL, 1797636605316800000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x1f9519bb6048397d');
INSERT INTO vcon.tenant_catalog VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xd5d6cddc4d65ea24');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', false);
INSERT INTO vcon.tenant_lock VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x060d13d0f4e62d6856290aeda76f9cf1d9a0e0bd4b2a959da39af9d67dafae55', '\x015d1c22a43c7e7b61d3c49e861fe0a2bb5495539fdb6745a75d7637463936d5e39c3add705cb073bdeccce232', 1797636620609892000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x3976dd5609f9a6744e594f45bddbfe71', '\x01a961ddd8939ca0a5d6c68a8cf6e1acf78171e4c133929416147f2458c19fc435f1f2acba431a8bc56b47', NULL, NULL, 1797636612949339194, NULL);
INSERT INTO vcon.user_account VALUES ('\x82324885e8aa2c5433727c6c00bbd19d', '\x015cdb0053821c9b5e2812a3e77ad3a05f187ec25fb0cb3356be23e5c9abbb4582423a5e0df20e4183278c49', '\xdf17e7ae3ed44c0dc83cd2aa10fb2c761f2da85e77b41d8f9053d29e634d9268', '\x0179b3a11514b17d0fbeca5cd8319f0e2cbb263b17f8357eb90af046aa849a436cb1ed4d7dd0700987a5fa54e11ed27318f0e97a37034c7d8eec73b433f8f136', 1797636614477654000, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xe6f32ec9eb4851d9767d9401fa6a35a215e12ddbd4be3d11f046ed2ff844d296', '\x010a21640fc6c996d419be304c302b763a089592ae7fd1887d13eb7f404f7eeb37c09515208dce2833c1bf12e1', '\x592ff3c5f39c4837e62c342a6e9bfd87', NULL, 0, 1797636619963898000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xb91d713cddb48f9d343e18806f822ed8a5972e5e3aa286a36f555c8a1e141e57', '\x01c0d660f4f49d6c4121bbcc6ddccbe971052c8642f32239f2fe2f594cba3b63242b3e342a9951efc2260df6c1', '\x913a495310834a1b171a20ffbd77529d', NULL, 0, 1797636619990688000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x7aa27fd67747611a6fd891e0c926c32338c16ae100ba89a2fb72299321582bf5', '\x01ea56291deb8a656a845ce51803e41d53f4eb5a2ef4804bd520eea1d9a140c6050429e2f225984e6cc9fa226a', '\x98108e77198e5c98bb1204c26bd6c025', NULL, 0, 1797636620028326000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x7a1944c81972f7fc2e4cac0b9bd616e266585535d05a3749a30e2b02690ad4e6', '\x0147cf5f1e1ac45afdd88fc1990e11470841435e792b511545b52ee5edfeefaad8a479939a97c14d1c6b65895a', '\xaeafa7ca28c70eb990a7f64be2d7726c', NULL, 0, 1797636620063151000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x5beacf56ac5ac116eef63a1f2b2ceb4bb9b9e0df5e02eaa14362215fd9d6a479', '\x01020f42b487552914d7773a2c4efe7d31650c1ae1704a6f2c1bc96c04c49db5dac502b05dd12cbaecc7810d86', '\x62a8fd071f6e56e28d277fa7d21c6038', NULL, 0, 1797636619730006000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x61f7a5612990a2af0ef87d8785e8b506c6699c0c57803f29e51363329744aedd', '\x013a5d0a03deb91a8fc3d7f06bea2ac90ce3bdc6de1e0cc6b94e8617c21c45e8d18b98c857e3bba11317b26fd5', '\xd75a24aa75de8e326fc9cdce9bd7a0d7', NULL, 0, 1797636619763802000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x47ed4271f51e7c641bd620dfa50226e563e09cd3f104735859076151d822219d', '\x01d86402f30427b0694cf88e4019c1c0683fa1cc7d9b1f1a21bdac5c3b2581add002bbbf792db29f55ffb303d6', NULL, 1797636620144422044, 0, 1797636619816734000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xee8c300aff827c8e5d7c7b21b6a7ce92188aa01151489ba4b894413e8bc9399c', '\x01f140de8b51a0a64c1d24a0bd7909a2edd7c8a8db77fa0fddb3a1d7aebd942325a03b74d9a738538dda8861dd', NULL, 1797636620163869003, 0, 1797636619863682000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x36c68874981da73970dc18a9ed0784d3ed429f4f46788e8ede92b134b0d86a40', '\x01f70c9a60eee52221e6784cc133db07c86d16487f89fc577d7ef0fa5492808cc58af69a10c1eab880bbc7297d', '\x8c840321f9768ebfa8b88a4a37d8688e', NULL, 0, 1797636629301891000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x999648fd809d4329445137c97e88a1db52df96fa192e3c836ccb17b6b72ffe0d', '\x01523dda4dd02f518b769661ff158808c439a30db5b2b1a9f59e7092bea960ebf96e597fd953cfcb18e0d84ecf', NULL, 1797636620202717988, 1, 1797636619889479000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x16f2633d86b0eed81c58ec86cc52adba9e0df9eca8fe112d84f5b08a1dc1a622', '\x01a3ef98792565f857de582d4b58dc0e9916a4ce195115581ac995821de6be1c8fe69960e4fd876d04e4adb365', '\x8d24a1f3ae3de26cb46af60e46a7da9a', NULL, 1, 1797636619929260000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xb2a0943f5cf4508756b87365bddbfa6d3c0612c44b12157bdc72dd61e9339f9b', '\x016bf53f6d9f0d537815c3028efdc6e048d20731f303f34430c48ce279ab3994d46adc9b36335fb8b9b76ea31f', NULL, 1797636620736543556, 1, 1797636620326372000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x8cd48c0e9515c1c6edeaee54b81cb35a94a52f26a82e16e275ef0473e2681a3f', '\x01038ab4b409aaa8bdd84ea2a0fc4bdb050d3a71550086a741fe7887eade68e153c58461aebacdd060f557daf9', '\x7a28ba826b47d42ad879645621141565', NULL, 0, 1797636620391142000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x602bf94dac23cbd27618e7e749d369cb9bcb0c398a1b8a15a4dc5f97e9eedf05', '\x0164b53b0152375bf3daa138cca50fe97bdd007a4078fc37f29e7d5a4e85059f4c4eaa854da5cdecef7863dde4', '\x512b319aedea5af315e809ff97ca983a', NULL, 0, 1797636620415524000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xb635e02e0fd74f1bc29bd96920f11b7fa6bad92f9452182845a865713b317b9d', '\x01288e460ca681cf832620c814f2468c4c0f854e404e21916a2e2827983a5cba87c321fda98caf7704f532a0fd', '\x0b596448dab9f4442d1b7792ee487476', NULL, 0, 1797636620444599000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xd5475cd5a9ac58e164591380759d30bd8e9d28e550decd570617cab6f0422ef7', '\x0177c3808a7e92ec8d9bb0280e777360a7a8b6f065cf7d7e95dc392401da1e480854aa8ec2f2cb2eed0e3d8905', '\x966afe777f6ab715242c59047e19ea00', NULL, 0, 1797636620482135000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x07c014a0c4e2f2424b5d924c261677c5b3cfd7ef13c4226a543fcd23f77aa4f6', '\x0130b9a0fb468d8583db998b3aadbd7b36ee9a5b8b711131abd1dd7076131c20bea94ea57ed02e99baaa4859c5', '\x10ef8b885aecb350a6a7e3a44b0b0b1c', NULL, 0, 1797636620510848000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x97776f1131281679bbaf6ff2c137e69847f95123a020d29d68dd21248adeef51', '\x01406247fccc9dcca2f89d774e241aec97c98ca7d1203ad9ea1c574861e4ea2044299b20a1d9bc174039c282ae', '\xe65c5e1885bef9f8379734dab5720af5', NULL, 0, 1797636620553909000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x3de9ed9117ef5bd96d33c57e265ef5bc170c5d467994e83706fd9fd16a82a252', '\x01abe75d5e900bb1772e94a1b6e50b6b18437370e37a210b514c9f396c6e7e0c8d5a999095453d4d593873006e', '\xa06d244dc90d193be91da631419a9936', NULL, 0, 1797636620246151000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x71e9aa5b8791daa307ee2be0fe658b3878b9b6ecd9ce52135f80627537cdbaf0', '\x0168a31ba4d5506ad90c53066b9eacad7403ac24fa84f196089dfaade805fad31599164c105d438f72e41f6331', '\x6e6e9d6a443672c8ea1aa97845c7baf8', NULL, 0, 1797636629340708000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xefeb3a77a28739211c439207e61dd0464d1bda118406e46d258e1d27063e2ee3', '\x01fbc72419681f165b1b6bdf7bc855d7cf039d2f2b9b5f01e000e2c527926d5eb51d6092f20cdfbeab674b8628', '\x69deb05136de20968fbf6c5b6d18f6be', NULL, 1, 1797636620355932000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x2e52e0923d958235789122f298cb5cd929d27a3bc69520d80c77070c282c726a', '\x01e9bd1f93ab90d4902a826362771f466784f13cc5dc08d644ac8bc3a5aa462ac08a213121bfa4c743ba2ee37d', '\x37bff12a42eb7563ea3e06b51189163f', NULL, 0, 1797636629386039000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x6f1a0c42e65952d26a8c131dafc03be48d85d8fdf66595c55224c12f9e1bcdac', '\x01667b3a51ffeea8c2a05096aab41fd203db3d9fe4f7679b48b90a392eb842db6313c62c6cebd3c78f8e00bca8', '\x506eb97ad5299597e4f9d5fa81146172', NULL, 0, 1797636629419400000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xeed80ff471dff155ef63f543783e3fc1', '\xb2a0943f5cf4508756b87365bddbfa6d3c0612c44b12157bdc72dd61e9339f9b', '\x01270af5e906517d4e351bebccdf5684d6bc87dc1f3a209ea5d18b12acb822f015d212064d', '\x01c9bc18e535b89d70914e521b2ca13dccea6206c0bc859538b4b3018c3b', '\x016132809aea4323fdd8de33983b691d7abf8aa281a3c2231f5b96cca1cf993f652bed856a', 1797636620326372000, 1797636620736543556, '\xf246e5da6336f89f', '\x0146bea017c98dfec27dd632761ab80dd2cea7acc72e7464b35ca0a75ebb789739846ff7218aabe42ae4b16d5b2c930c3befaf24f958583b4f8efb8b94', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x7f638e3bb40638753d28d48abe4c6bb2', '\xefeb3a77a28739211c439207e61dd0464d1bda118406e46d258e1d27063e2ee3', '\x01445e26b6beceaa7cf283156b759ee7795cfb7922860f084192c5edf2418165b4f7fa47e2', '\x01ea6778cb25c7ab7bd2c399127730713bb2cc828a846cae71baa6b22f2c', '\x015d415a665899b71d94dcba9b04f495b715c015e50913d51e06125a8d4c1463ca84b09a80', 1797636620355932000, 1797636620792928000, '\xf246e5da6336f89f', '\x01ba99aaad09d96683b44b17221dfbc23be9d4430b0d524fa1cbc99ab781a3fad9fc58a485b64c7836969accb790ad5600d7307d8bdb03db7dcb297f40', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x7a28ba826b47d42ad879645621141565', '\x8cd48c0e9515c1c6edeaee54b81cb35a94a52f26a82e16e275ef0473e2681a3f', '\x01d14a6b62238a5e06278c93dd481e16acc623f1aaee37b4c336ba202deb30d0628b3fee47', '\x015f4d6a61f4260391722d58bf8a61b678660144a786c7283248238b37cb', '\x0101fdd10765bd25bbd1b750cc1963ddba0d6e196eceb73b7242a5e72ae13645184eedf52f', 1797636620391142000, NULL, '\xf246e5da6336f89f', '\x0121f1768eb797fc8d65e5bfed04932da86645f5c2231400c058709df98c1f2406141109e8df5320a8d92f10e920b09329a64f847d03dfa0cdbb6a22e3', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x512b319aedea5af315e809ff97ca983a', '\x602bf94dac23cbd27618e7e749d369cb9bcb0c398a1b8a15a4dc5f97e9eedf05', '\x01830c4090941b5daec4294cf28848cab4f910ef8a976b4e0c58f3e5c03e4f9b304b8dff3c', '\x01c440de7b085dbdf3a9c0de87b6f3b15e0e3b68c01c982189b75b9bccb1', '\x01f2750b685740da02a0cc9ae8180c0dbbf0d6c6e533dd472cd56aa6e5b238a1393d076309', 1797636620415524000, NULL, '\xf246e5da6336f89f', '\x014be373e6dd83d3882e77bd6690038331b30b14c32aa9dffcd62a1d5c3f38e3ef1516bac725da93e57aaba7838bc65882057c7ce3b00a635d6942620a', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x0b596448dab9f4442d1b7792ee487476', '\xb635e02e0fd74f1bc29bd96920f11b7fa6bad92f9452182845a865713b317b9d', '\x01d65736ff9a093f1ee26cbbe8b2656faa80588c03c285c3daa4865349582f10e9e054bf72', '\x014e3a0979274cc9e884fc6c2b2a99be4f6b2fc2bd74c13d94d590e1b2cf', '\x01a86d8af3cda44817d7f222bab41c9cb0b05e52be5dcf5f51f57356aca22d4586bae8b49f', 1797636620444599000, NULL, '\xf246e5da6336f89f', '\x01474f9662fc1b6f32e2341781f93b98da508d189951638f00582fca970ea9aad1cb239bc8915125360c253c1ea04684d37676818899d9b56406dada88', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xaed317a38e5ef9e3a2af502ed354eabc', '\x5beacf56ac5ac116eef63a1f2b2ceb4bb9b9e0df5e02eaa14362215fd9d6a479', '\x01be4e1fe945c23de431a995d456e8dd8bdc5acbbf7f58f1c358fe1ad4b6cf9e3b1f9d1fd3', '\x016b212af743a184a5271b893e703b392e4a1a07543ea386377d40fa9f2b', '\x0149bfdf346f73be71fe7d52da68902dc7920279b6c1de97db0a2edfe36f5832f88e395d13', 1797636619730006000, 1797636620102046000, '\x02f31e2c3866ab13', '\x018e2c103c5b63a51a3342e7e007cfd088a94fae4f6e9aa4d10487e1912a1ada86b64b1d8e0cfcfd6ff5ddad9440666ecda5308c17401b63f233cb49e5', '\x1b86fe43a739fb773abaecf39142c267', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x4c77ec96b9c0f992c9b3d66f89672b2f', '\x61f7a5612990a2af0ef87d8785e8b506c6699c0c57803f29e51363329744aedd', '\x018e9440180fa7c259f420dbb2d1773d2ea4cf887b00332c81cb9a0899e6fac7c29935e4f9', '\x0111fd9f550b54e1f82f3546406249996fe10ec17f27e8d570af33b093db', '\x01a3891e04c31c89afa3f1ddba78ea34897b376d8afebfcec4fb47a14367e16e399b2aa881', 1797636619763802000, 1797636620130756000, '\x02f31e2c3866ab13', '\x0158353ecfbc818f650a22fb250eb6f09914762a8d00cd4475bae418faefc9cebdabc1bf6becbd1a8fe564e1ed07d703157c08f2d53172e34ace99f641', '\x1b86fe43a739fb773abaecf39142c267', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x0d05f6181350084cb4ed4ccc96ccdaac', '\x47ed4271f51e7c641bd620dfa50226e563e09cd3f104735859076151d822219d', '\x0177532fc69ee9a6b0231efeb637eafa89274239e35f3b993609fc8b35bbae65f424251271', '\x011fb0cd75060d8584d0b4a064494e925e2658f7c0b787048c56b0454f83', '\x0141e4e43fa2f69c2c81b7d9d0ccea37307ddc56540c1032ec1c93aabbdad32ed1c3345f63', 1797636619816734000, 1797636620144422044, '\x02f31e2c3866ab13', '\x0102b6d40b6a583a010d01001afbecf15ef98574e741297388f1bebc7698a97c5f8591a3b8b0c63ed2d588bc604761295682b4342bf3c363ec2337f0c8', '\x1b86fe43a739fb773abaecf39142c267', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xe99b72ec81b39a21b3e20472aa36047f', '\xee8c300aff827c8e5d7c7b21b6a7ce92188aa01151489ba4b894413e8bc9399c', '\x01aaad20cd019eaec9f340516bdad824d457bd21008516be3689a57af37edf26e0a103a794', '\x01fe6d846cfd86afe0a1ed4e00f2e7e8673811d6a1e5d2ee9d729fd9c54d', '\x016608427eeab2737f4187b56896380ac4d604dc6e6b2dfeca9966cd19c98fd54dac8d91be', 1797636619863682000, 1797636620163869003, '\x02f31e2c3866ab13', '\x011a0b99dec33fa08a1f46b51724aab57bb0010bd141d99639cb3300bfb415a0cd3f1f590f8ceeb90082b0e1306fb9c0cf070eaabad0fe2c63c3d88478', '\x1b86fe43a739fb773abaecf39142c267', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x966afe777f6ab715242c59047e19ea00', '\xd5475cd5a9ac58e164591380759d30bd8e9d28e550decd570617cab6f0422ef7', '\x01b3ccbd41938ab98fed1a12eb591554ebebb19300ec3da07ca6e647ddd65d3cd1453a3145', '\x01dd84b46d150cd7861358f253de4f8a663f5f86ff23e5dcf7f844cd9307', '\x0190024de5417d8d75a6c18d0105d1658e3eb4aeef5fcea6da0a2d340a02ac8739c011c6b4', 1797636620482135000, NULL, '\xf246e5da6336f89f', '\x01d61128ee3d5dd0e4236fd72522cd08dc430cf47e561c17547df06575b2485368aea2c2b4bb7e655f1733121a532c6d30be98dac0383eac91eb824b01', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x10ef8b885aecb350a6a7e3a44b0b0b1c', '\x07c014a0c4e2f2424b5d924c261677c5b3cfd7ef13c4226a543fcd23f77aa4f6', '\x01d3cad462ed0133189352d5ac3d660cb73ba6323e92cee080fcea7dc289e87b7136ae90dd', '\x0151e1702e861a53ca32b77576d70a8bea8eaffd9ac1254259bdc9059e53', '\x0118540b47c00546024214fa9ff1c7773aadfd642d24936e673f805d18a6598774b28c1c58', 1797636620510848000, NULL, '\xf246e5da6336f89f', '\x0150488be8ef05faa1974a12dd9797ddd9b35c022fdaabd078677f8d4ae014301e0abc53f68d7fa9ab4826572b73e078fd7bbca78931c556cf57133e8b', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xe65c5e1885bef9f8379734dab5720af5', '\x97776f1131281679bbaf6ff2c137e69847f95123a020d29d68dd21248adeef51', '\x01541e41305ae309aa21708ebaa17081f85b420b51cb3862ea116679b3be62b46cc107a2cd', '\x0194889907a51a903b05e09a20e26911f930eb9a546f85e53f44a0744461', '\x017da46848bbbbe76b770a59b8f379c0039068b4d4bfbf75bbd6e0cfff2b28e71630f8750f', 1797636620553909000, NULL, '\xf246e5da6336f89f', '\x01a5c769c92b5ffb85bb39ff2be61fb78a1eac5143cb4296c6d6e8246feccb782b430b0bd6ea9da7d55390ecf680fffaa5c9c4f93e9b2f191ec09d3cbe', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\xa06d244dc90d193be91da631419a9936', '\x3de9ed9117ef5bd96d33c57e265ef5bc170c5d467994e83706fd9fd16a82a252', '\x0143f9d59a0212f742c9b484980237ab21e3bac60a7fa982244718d9ff4e86bdf4b74a1cc7', '\x0193cc4d6bda0e9bfdab251d6097e3370283e43703e5799d46c27cb62efd', '\x0197d7db12137471613431b3301edba9bcdfda4ff5333f837a147286ff3c4bece0d713d65c', 1797636620591243000, NULL, '\xf246e5da6336f89f', '\x017bcd0a813ee966d4b534ac9441daaafdc05e1c74bc4d7d55961939a1a871bc0855f0e321bb0f1c89c5e4a9967aeb904010470311e367f25b895f9695', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x69deb05136de20968fbf6c5b6d18f6be', '\xefeb3a77a28739211c439207e61dd0464d1bda118406e46d258e1d27063e2ee3', '\x01bd919aceb46aeccee0ba20209b49e376e5fabf0b02e3b89d94d0d27ea86e2fe8f05cad74', '\x0156ee9a269468d7edf3db02ea068f16853c094650c2eb66cc78a2fb5ee5', '\x01511ba65599f24bd91ab386014004956004b1e291012bb058f3f4dd1678682c6256c4db6c', 1797636620792928000, NULL, '\xf246e5da6336f89f', '\x01cc73e081a929931d11d18e195f6cfc6ce8feac0b74022fead58dbba5537aa96f142c5bf4e8a43435a90174b5b77299e1a8fe780a35a1002e20a4f9af', '\xb4b6629a7f6c758e493ad82ddf21dda2', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x474d4ccb12894b21b3e0dff5c863bfeb', '\x999648fd809d4329445137c97e88a1db52df96fa192e3c836ccb17b6b72ffe0d', '\x013a1f8812ee568c694b4100272546bed510550e444ebf6feaa23e088081b48f30ba516def', '\x0180ed403581fe20cf4d7d111a7fa8d8602343afb738f80cb011ac967caa', '\x0119720a665c6ff23413a3cb86505d59bd3dd64a1700a60c3d6a558e447fb8215301a2e2d4', 1797636619889479000, 1797636620202717988, '\x02f31e2c3866ab13', '\x010b099202b43ac56cf0b9ec86787b5afdf10e9b82ca3f5f26e45695828bff2e5da60c5d7cbf7b7b50a93077ebdc042f6cc554977d9cc7f2637a5441ab', '\x1b86fe43a739fb773abaecf39142c267', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x8d24a1f3ae3de26cb46af60e46a7da9a', '\x16f2633d86b0eed81c58ec86cc52adba9e0df9eca8fe112d84f5b08a1dc1a622', '\x01cb3dcc47810750734b02647d443b830487d152b42c957ebe58bfb0ec0485f75851df598b', '\x010647778b0382339116d30f4789c8e1d6b69500d960f09c7d5ac6d97d1c', '\x0109e922d6a8d964aa44e29c8e6390405287ca1092bf8d562a192dc3df28e9584338b292fe', 1797636619929260000, NULL, '\x02f31e2c3866ab13', '\x015d5e58d80f1130c3a165b9f3c3fbd1b2dd62e2c6f7234a73e4df54f20a6553506d903dff722d76561d0b40a96e80860d50235a30837a32cf6dfc549d', '\x1b86fe43a739fb773abaecf39142c267', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x592ff3c5f39c4837e62c342a6e9bfd87', '\xe6f32ec9eb4851d9767d9401fa6a35a215e12ddbd4be3d11f046ed2ff844d296', '\x01498816c1c26cbcc8a89bcfe98d3441fb456fa17b152f772fd127f5a8f06016960f34a7be', '\x010d6ca28a33e91475ddcddc5ba293e07579f05a5e4054a7775a6d426a20', '\x01d0297e8e10ae4500f9d36d418f582f7244ceebefeb15398b0fcfd8611999a38a48ec8241', 1797636619963898000, NULL, '\x02f31e2c3866ab13', '\x016db207ccdba70e2b31ab0e485b3c7b5b1d720ffd8cd841353c97fe3bf2d28b688025bca47d4dade86b4a8819e3da4e0cc16f221a946a74c0d1cd37ae', '\x1b86fe43a739fb773abaecf39142c267', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x913a495310834a1b171a20ffbd77529d', '\xb91d713cddb48f9d343e18806f822ed8a5972e5e3aa286a36f555c8a1e141e57', '\x01735089336189e53fcebae8b0bbfba7b3aea259ac3c7146297d8bd33fbec5628c24b48800', '\x013f62182f5843d5fc4d51399193bc4f3ad68022fb50125dfcf6979eddeb', '\x0112241d7a905791678b376f1b3f76cf0ea7e517e1198b35c0d39ac899a47e7cad98179ec7', 1797636619990688000, NULL, '\x02f31e2c3866ab13', '\x014026d2773699669791c0f4bb396afd37f33c36fe9a2f5cb576ec22f932de9a7ca5ed742c8a42af7c0b7b800bd779cc55ca59b2285858b7cca9207b09', '\x1b86fe43a739fb773abaecf39142c267', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x98108e77198e5c98bb1204c26bd6c025', '\x7aa27fd67747611a6fd891e0c926c32338c16ae100ba89a2fb72299321582bf5', '\x0113c4e5ce128873a15dd6dbde09d1e0eaa48ad1c478b94af3070e819f916f96f1f68a77c0', '\x0152711c0b1667576272f61a11a5e294d1f335f2db1e79a0c89bce0e5156', '\x01e03aa0fe8cd3410930bdd80bf9132d582a3aa6d605b3b041f944a1e3a99cf4cd62f8f0c0', 1797636620028326000, NULL, '\x02f31e2c3866ab13', '\x013c36f7cf85c363f14a3bbdae7db8195460cabb58cc702097f0de2eaa9e1880bf4f2fbb3b8c24af4cecbf14fe6992b511031fd991fddf2853299b5243', '\x1b86fe43a739fb773abaecf39142c267', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xaeafa7ca28c70eb990a7f64be2d7726c', '\x7a1944c81972f7fc2e4cac0b9bd616e266585535d05a3749a30e2b02690ad4e6', '\x012ab01dc09490ae2101a203a55545f80073cf892d871ccba0cadf883f6789245f866e1afb', '\x0157f244612437ac6a9c315fc16febddfb8c4fc21a2f02e1a06f9b9dad4c', '\x01aafbaf260fa3d736f5b53008bb3a3cc6069eef9e0fcbddeb20d1468cd54bd5dd8b872bbe', 1797636620063151000, NULL, '\x02f31e2c3866ab13', '\x0190dba4cd749b4fa911a178ee200cf871f9b9dc846589c8e278379925f5a6bb5376bfd4e3559c59d536ed5cd436c9ac390fbff3edf1fbd8e112b3f583', '\x1b86fe43a739fb773abaecf39142c267', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x62a8fd071f6e56e28d277fa7d21c6038', '\x5beacf56ac5ac116eef63a1f2b2ceb4bb9b9e0df5e02eaa14362215fd9d6a479', '\x01c86f24bc92c03f4eef32cbaab549a10d24d0bd2cea6f3b01f98b7dee71e9e496506fd50c', '\x01df2b3ad570680c0a33f9f53e6c6a65b11cf12a04fca1f3098467f3c5be', '\x0127748fea09edc26fb088bb63c5cf4c1a9f091fd63cfecbeb0948ac67e82956ad283597df', 1797636620102046000, NULL, '\x02f31e2c3866ab13', '\x01bb1534e028fd8451a09be0e8fd18cf9d5ed26fbbe3b403c1a6201fd0846dd8eb9121810bccd9ca3208f6821cf63ec4cd89d0d4adeebecba312add3b5', '\x1b86fe43a739fb773abaecf39142c267', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\xd75a24aa75de8e326fc9cdce9bd7a0d7', '\x61f7a5612990a2af0ef87d8785e8b506c6699c0c57803f29e51363329744aedd', '\x0167a5b271c829c3b5f24ce6c428db75cd2bfaf69bca051af4064489e28b920d9fa6ab75c5', '\x018e9a9c65ea35df5dfc8838154bd82d6edeeccd698a84fa12ccc8473ef1', '\x0100ab7775a6af0f7d86ee5572b5bd98daae5ac4ef06ad9c02c5cda7fb0b7076ac25b8a35b', 1797636620130756000, NULL, '\x02f31e2c3866ab13', '\x01e5a379e7d525b58bae8dec432b22822d504e5f43b8eb4055dc67845117e5e334dbd8dd3713d03f6aa999a27064a2c21addea32199e8474196df68042', '\x1b86fe43a739fb773abaecf39142c267', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x8c840321f9768ebfa8b88a4a37d8688e', '\x36c68874981da73970dc18a9ed0784d3ed429f4f46788e8ede92b134b0d86a40', '\x017d48e9525b481f52fce49439ba1a9b905aeee694d346a24a95de41ea375a90c36d546afa', '\x0146e6d933d31ec0c5695135ad20b5c133c1f7223611565e5a281cb37545', '\x01bbeb3940fce9d29c028680992a4fc5d836c180a4063ca182706933db8ace1cc134823c2c', 1797636629301891000, NULL, '\x02f31e2c3866ab13', '\x01110a75d5edd11c9e98a0d3da2385f5edfda241d850bce4cca761514d7aec25d7bf928437de594d02759818d9936331bc7d9b547c28b30bcbf5b335f1', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1310b844dc73edcfab4078ebd7162fcf', '\x6e6e9d6a443672c8ea1aa97845c7baf8', '\x71e9aa5b8791daa307ee2be0fe658b3878b9b6ecd9ce52135f80627537cdbaf0', '\x0144e1279d218eb68e0adfb41a22e7a2f21d56589165c36beadf3b28b3755e7c1cf366e196', '\x0103f9993c058ec94fd160c7ee94a5bc0ae5d63515c32a028582a5c8ddc8', '\x017c6088f0ffe970c8936af1e0bdd7f8e967b51df93ddb1431e56ace5d1afd607ca16b681f', 1797636629340708000, NULL, '\x02f31e2c3866ab13', '\x015940aa65bd92657af6b63c73742856e3326d16e8e6d43a57641541b8accc03d083e4b4b459e7e243fb1b7274541b1504e7be17df8f31f48afb475390', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x37bff12a42eb7563ea3e06b51189163f', '\x2e52e0923d958235789122f298cb5cd929d27a3bc69520d80c77070c282c726a', '\x01499a9fc52312caf2d6fa49ed21a1d4e53f437c037d22807c27a11643329a75602915e001', '\x01b21c64b35a18a602d3fd35af8641ed65b8a071da6bd8fdeb8350a1264a', '\x01afaf9fd1a45924e2444f1831c187e9c7963b7e4ab041226677ac02c2db3f84bec5f3bea8', 1797636629386039000, NULL, '\xf246e5da6336f89f', '\x01b0a50a9a89d0bd11cdf32d35cbebf03092c295098d9d0e3b118c89489d02fbdb7b40ef723a2c6f3ee84d3d7e924787ade20894f121557e70fb3e4e85', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x14cf2d4cf31c854bfd9698bbc623edb8', '\x506eb97ad5299597e4f9d5fa81146172', '\x6f1a0c42e65952d26a8c131dafc03be48d85d8fdf66595c55224c12f9e1bcdac', '\x01009d19a5f8a736668b5100deaa32623839e8cad68bd0d240cdc2500bcba4ec253508c838', '\x019dc38b795f0fc1ae0a8a6eecdfefb1f366ee85364977e35367c1fb7617', '\x01c1cbba149a0035513e068491e8596a2e97f7205756535040726316940bdb898e93bd2d43', 1797636629419400000, NULL, '\xf246e5da6336f89f', '\x01b6bd6b463709b20b9400c22304e9325dcd3c04ea6f7eca7d4ba69e0a0f18ab941a7f36beb5c354ed0b4ebcd42dc06aa700e54635ea1fae7d0eb3a541', NULL, NULL, NULL, 56);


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


