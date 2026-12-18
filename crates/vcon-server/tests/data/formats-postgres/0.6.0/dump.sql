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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-17T22:29:58.992543Z', 'cli', 'tenant_create', '\x0d4d73af582cfe975c9e2207f845b4187adea31fd0cd0c7c48945f199ff19996', '\x01a7ca82b4ce7a11936680bdac44f8ff03ca2ce26b07d8eda154f0f4e21c09d299a62fc4b7fc2d4c2ca6fb9da1521ba08a5a38fa4dc0f6d2c7d119d6f9', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 0, '\x906b5d89760e1da06a0307b6270d52a9405396e283d6e15064138b1d501e290c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-17T22:30:00.521629Z', 'cli', 'key_create', '\x1d6cc53ed5ce94a1607bd3819f46377ac401a71854f63b220f3d05401efd81f1', '\x014e4f8aef07ccc9664f9cdfdf1a5976ad9638367792a102e3840751027df56465554d54da6bdaacff8888d759', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 1, '\x8b57b2ff75f4fb3cbec3fc428a61936b398c281846eacdbea21c0535ef3e7a27', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-17T22:30:02.094826Z', 'cli', 'key_create', '\x090808a867d88ef6b66db4d883982d01f6cbb549e4c7a42c9ffd6ec15c2433a8', '\x016e756e2d03cf2265cd88114de77ea3578701f08a1bcfc54adac34515f1c9aaf6b127fb484a32ed27628e0d98', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 2, '\xa0f735c885e2334ee9317cbacbe4a93ef18bbbdc8f3af29a7203f090c71ae3d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-17T22:30:03.536719Z', 'cli', 'tenant_create', '\x9943cc7de62743c3c3d5f23ff32eebd14a63fab3dd8a0f9bb20f8d5dd3bcda91', '\x01f63097a820f237185c4ef31f7edfcee8eaf773af9f7b26b1936a67b288c9a4c9ecfc46a0b56969af87ad5c646713601f038a0740b00d972eaa66b29c', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 3, '\x305fe0dd01022f92dd2647f460af0b8f720ed4dc0cc07d2f068795106eb571fe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-17T22:30:05.081758Z', 'cli', 'key_create', '\x4695d02c38c8ddda31aff4960a973596e39df0d6dadf64421a6cf998ecea2b6f', '\x01091176c74c2635a8266c417ac277ea37eb093c09be15c0b8aaf2e809d07df1c70076c407ef2ed54f169c7ffc', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 4, '\xe63b3e93bbab6357fca3ddeacc9c06927ac08fd251822f42bca2fd877e38f18e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-17T22:30:06.755839Z', 'cli', 'key_create', '\x7eaa00bfda0a060221c56292ea05d6c29bd39364936aa756866e513036f26dd7', '\x01c5aead5f0f08bc98b48739cb3d6a0a61631de132bb3eba2bf767baef66b929831e27be88c490bc3af9cc5478', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 5, '\x4e7d1dc334677cef4e5c6bc55070d2d969ae9d01bc70c3b14c58af725ad02cd3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-17T22:30:08.278227Z', 'cli', 'key_create', '\x41caef774473260526fc951980fba7e114f283bcfe808194b4a6a34922f3c341', '\x016e422631cf7c1c875b22e9ff88d86ffd0ec0fd234dc782b9455d4539679e618fdac878e3d0fc53a0135af4f1', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 6, '\x95e6f43557a1cbb657bd9bdad53399cad5916446e0ba6ed94670b71e6c9e435a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-17T22:30:10.512296Z', 'cli', 'user_add', '\x03ad54122d2b84a715d60790e92d49f52a8a06453df380727711088898b27caa', '\x017c42c983e509367a2ff1a5359fce9a330e5e793685cf927c331f2e454d33dba81c97456ad4f43c70a67e4e6e8f87c68533ba3cc24b2806cd0ab25a10', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 7, '\x609b3e0824c4dd7105205bac3d8c250c820a8a93e2191d413579abbce239cd4e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-17T22:30:11.922033Z', 'cli', 'user_add', '\x03af1a9e93a53b25a59c247374f381e3f4641ba8c3da9c5e6d9db7f9a809fc97', '\x011bc405b47e55fd815d7331072837545942a4b61d2931698912470e653766df4426d9fe5dfc190d50bd97a356d5d6f283e436bfef9df263ffd8135ee1', NULL, 201, 1, false, '\x1ddd829dc1ea0030', 8, '\x10a6b3aa4cfa66d84752957d792fb0ff8b0a83e95479706302047d20b75c35b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-17T22:30:13.401688Z', 'cli', 'membership_grant', '\xfb74832adeb4218595b16437412af173ca6574fdaa162b3b020863aa8de7a528', '\x0198ac1fbfef10594a6d218ce08f8e6299d3255a8f0c91c3d5d2b3557df341f3db617e87c3f814b9f555de85e3b4cbcc2cdde04922e5ba55e938402b97c53144df9ff41c2c8635c94e5f9a3c14932f09f07b49b7ebad20f99217da09fc84d1bec524ef1eb6', NULL, 200, 1, false, '\x1ddd829dc1ea0030', 9, '\x36e674df29b8b1d01700df4d935111b60cb928cb64ce1a279fa8a0e8bcc2052d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-17T22:30:15.038572Z', 'cli', 'membership_grant', '\x17f1120f0dc52a6be79c8252d0b0b3fcd947ad68ccdd9c73b4c368f151dc9f33', '\x01ebfcdac86207988af00db598d801c008b1bac0b03b919db4e821d40c9f228a84592cb7ca7bd5a731471644d058c962e67715462e77fcaf963fd0b8d45c728c5bdee300739063c41ab519becc3993891b7292984388e5d5c0dc2fc4e163f7c8f0e6b894161e', NULL, 200, 1, false, '\x1ddd829dc1ea0030', 10, '\x5affcdb597e33c71a5714eee3a03f6853ea5c37ffcac81529a5f272a6d415bd2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-17T22:30:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x1ddd829dc1ea0030', 11, '\xc45a24f20d618b429af17a21d73baf51233cb7e67f39fd28171b940bc6caf74a', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x1ddd829dc1ea0030', 1, '\x01a3300c77f89d2b36493e402a879c7498b31e33af31f125073ff2c82dd2982f060df08410689acf0cf8c2efc792447f8ed4d8c64c0c94277b70e6117f');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x8262297358677919', '\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x0ca0b713b464755da30bbfac8e5faf17734a5646aa15e6cdb6b463727835f0bc', '\x01edce06af1c7aaa44495018f481f33acef0ffb901b6c69c93b0dafb4d7cc1a14f', '\x014062f3f41f0e070777ebc4a969814a74abbcbe2d7ee94ef8e5a0a13b0d68aa2229dc27faf246dd8a88d857', 1797546602094826000, NULL, 1805322602000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x92ce824831113d62', '\xfb349a89c7131a1d1fb668a349eb0ec3', '\x955ec2e1ba407d057f980e799cc834c1a078e6a0f97dd60c2b19d1dd4636422b', '\x0181676b20c96398fef725bb29acb5f1fcaa8b6913b3d7180c0767cc8409abf891', '\x013f5cbaf7f0a01e72b960949147ca260b4f253466698e45af5cbd15e599b7e0b484a5089217d52aba2ff0d3', 1797546606755839000, NULL, 1805322606000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xdac8f48789b8de89', NULL, '\x565e0e5c511f3841b6d0b94dc409fd70b5c780bfcca881c5a28fdc6b595f1cb0', '\x014e009dd350e2f8ceb7d82cb324d7cead257879e1a65e148dea05c215ec697e28ea', '\x013be2046450962687929512ef23ff24bc1c85b9826d639938c0a18956b1fad9', 1797546608278227000, NULL, 1805322608000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xbcbbde3930dd5e17', '\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xa903d348b69b5785091ddabfe13cf82db16c686048541ee2ed60d0076b3e241e', '\x01de3442367b55449dffc43ae745ed571fd4633ebcf5dfedd6e45d297bfab7b95889b4e6afd13e42f4c4bcf0fac82f961b7b95d6c228d58c5360', '\x01b6edb1d95164f760163511d79f0a88dd5c35cd5dfd57141e1c6a5c5d364e2ee090e81b0d51e61dc16db6da1d27', 1797546600521629000, NULL, 1805322600000000000, 1797546600000000000);
INSERT INTO vcon.api_key VALUES ('\xa73b735d32457997', '\xfb349a89c7131a1d1fb668a349eb0ec3', '\x519d5cec47241a59ac16407d53beea5834e45d4d4ab94bce4a005db3c9584bcc', '\x01f0c3121cc3033c5d60822c464f3a7833e08d5c4b8ca027e295318b31297f970eaa1247e5e5ba751b77dc1e3f400cf98db7a5fdf4090f35398e', '\x01d6890ceef2f5ab41fce786da9114f0d4e5145a60643ae409bfbd1a262247087d5bafa2f7249b3fa444882e8e83', 1797546605081758000, NULL, 1805322605000000000, 1797546600000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 2, '2026-12-17T22:30:00.528313Z', 'cli', 'key_create', '\x8ff2bdae85b1c8557948086d0c207c9d078c42d88dcd0910a2aa356323035895', '\x01a6236c3b6a26027ecac198b10a528353e5c871e9cb375fe4fb4b075ec7f4434d54552a1399d70c6ca1776b72', NULL, 201, 1, false, '\x6ea7ed6b39a80b81', 0, '\xe5e1d21dd271bc6c4d7af321f0af8186246bd3dc06e98bdcd29fce857028941c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 4, '2026-12-17T22:30:02.101539Z', 'cli', 'key_create', '\x63b02f70256c8b83d8221b79a74f312683565238100b6f92657caab372544771', '\x01c6e6e53e33b5b62e325778bdf6ba17434dc93fab57e4b9ba07d7e7d271585d85686e26fd970d78984b6b37fe', NULL, 201, 1, false, '\x6ea7ed6b39a80b81', 1, '\xb7ccadc1fc75b00229412166729235f021836bba4bec8d594eda5783320a5710', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 6, '2026-12-17T22:30:05.090372Z', 'cli', 'key_create', '\x3ace261e1e46f95a338f53cc109b677d18e75d1abdd199cecfb47310d99c902d', '\x011a42e2cec77f182fad3fb20f7fe99369e01792959169faad6792e94dd94f7b8b7a4372274ac2a2d0572d91af', NULL, 201, 1, false, '\xa524add7e56cb8ce', 0, '\xbe63e11abf3c71c0c39ed575967fbfc9ba57b1a715df904c5ece82377fd91fdf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 8, '2026-12-17T22:30:06.763244Z', 'cli', 'key_create', '\x8694b5eac05b4660712fa0768f004a4e157b68ffd87b964e845f4f563347d073', '\x012d74f0a40c28e11a2ee70da325b5a37191b29adbb4b5095ce549bd1faea1b5dec8d453efd73f4ad790a6578d', NULL, 201, 1, false, '\xa524add7e56cb8ce', 1, '\xdaf29aaf45e1ffc20ac0f469e12fa8110e9b6fa7f3a718d98c4827cc72b0747c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 10, '2026-12-17T22:30:13.410232Z', 'cli', 'membership_grant', '\x5cf5fb7745154b478a593c2d35b13eb2e32d3502e274e4778a1fc30ab6af31e0', '\x01ac27db3c1f968a403da82725167fa8f476067d87f02ec4c9b582716759da08bd77fdafefc0dde866538bb9b79d7851f37f1b0f416a685e3a2ec635662e09f881f6d903295e96857e6c9d2785cef0435262b9d3a3d0b54dd5246848f2d0b484a05ab55719', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 2, '\xbfd53b877d9bdeb88573429ae029b4b84b3c47c7849c48be3d633d8ecb44eb68', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 12, '2026-12-17T22:30:15.051255Z', 'cli', 'membership_grant', '\xb4a3ee2b08dd2a7c0d78ed7125b7659b09f41970b1552cd92e23082565847c77', '\x01ab50e661161f0db665161c56cbf26de457511fd26eed06933b099ffb5ebf57670e1f960983ea54d5c841be97e65ab44911abdebc3e9ebeee70255aa8d307be253b9efeae089ff369bfd55608d5a806520ea959bb83a0c6a2888380db5159059d0df356bbdb', NULL, 200, 1, false, '\xa524add7e56cb8ce', 2, '\x6b299f625a4902d38355c34e27a327a439eac8435baacc8bb0dc49ef0b3ecb05', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 14, '2026-12-17T22:30:17.049393Z', 'bcbbde3930dd5e17', 'create', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x0196528260dce180426380a24e85964371690bf78d63ee53ba59733409379a6e63c93cd3c55b856a293475a3043d0a1f3639ffec0a4cceff118ff306afc2691c69', '5a02de88761e3b3c1ce5b9cbd5f19eb1', 201, 1, false, '\x6ea7ed6b39a80b81', 3, '\xddcf997d0d9eeb5b102fb24cfb7e6f732ecf6b40a4f6298e9d7d306f9aba37ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 16, '2026-12-17T22:30:17.070172Z', 'bcbbde3930dd5e17', 'create', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x014e410ccab195f6cb69b0bfa01783952b839c25e528a24769c75fb3e25b37ac6f2dd470959404d93f301061fec214984a9e88306338a23f0101ccd66828c90ac5', '67e4700f7b1c39c1f1d68d877bd24018', 201, 1, false, '\x6ea7ed6b39a80b81', 4, '\xae0b713f65cfd26451fc508a23f933fc24169c2d5a130804f808eba98b137cb5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 18, '2026-12-17T22:30:17.091006Z', 'bcbbde3930dd5e17', 'create', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x01092d8111058962fa853cff324f9bf8ba2a5176bba5f3083e182eece8bb5c7a18485f7e1f33bf45e6c7b57b4b40b79afee082a6f01e0479371f31f17107da4455', 'd7811a5358c54019d34484795d491b64', 201, 1, false, '\x6ea7ed6b39a80b81', 5, '\x10cbd2bdf33eb0a1c80f6a889a79772b67a2cc811bd318c0e2a0c2ef6f14cee2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 20, '2026-12-17T22:30:17.113632Z', 'bcbbde3930dd5e17', 'create', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x018ef89abce9879bc12c49f794ed66cb2b7bef70204eaad54c08cbb889a8b223aecaca47510de60f3952ad33e79d7d5ea1535a530f26c6cf2078098dba9e06d0f5', '0b65bb0fa5225a255eab8587fb608ede', 201, 1, false, '\x6ea7ed6b39a80b81', 6, '\xe9cc46b06f67fc12f4ae7eaa8406849e86ddca3c0bd909f4ad00c1f20dc46f2e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 22, '2026-12-17T22:30:17.128929Z', 'bcbbde3930dd5e17', 'create', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x01d63334aca9ecb0d6ffe151bb8af2e599a86a18b1f3ac250ea779257cc3a0c7203275e688913f4188401fdc2d0d7c30e5831ac8b863d83f0bccac762f78ff6e23', 'c04e228de4e23a1d08390e78cdf41f4f', 201, 1, false, '\x6ea7ed6b39a80b81', 7, '\xc41921195ef427459d9ac3313f12b29955b4e5b8127dc3128dc4441bf6afe5f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 24, '2026-12-17T22:30:17.145796Z', 'bcbbde3930dd5e17', 'create', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x016776850e89b2bc1371f5d0915cff7b209a3b6eb7bf6a7f531bae02751bcf3e86d6c652354f65978903921ad3faed9d73bf8f65f6d2d4b4e3aec00de71dbfc670', '6fb78426bad95072613b56bf96af509a', 201, 1, false, '\x6ea7ed6b39a80b81', 8, '\xebfbd7c4e98e91d02fe665ddf88823ec1d76c835d63235c26c2019d9da9df764', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 26, '2026-12-17T22:30:17.162561Z', 'bcbbde3930dd5e17', 'create', '\xd26324600b477627fa55fd040207c19c1e812984efa04c92513cbe3840aaeb93', '\x019b03c27242f1f582fa6d7f7448972a7c6c2a5c813f155230e56e2f2480c4f666851bdd2c999842529d130c080f7c3c0f8755f2aecc57a84e8ee28dd4ca2bde2b', '5c15b6ad47417fdb43f76bb541dbbf71', 201, 1, false, '\x6ea7ed6b39a80b81', 9, '\x038f45f82ce8098c8fb9378890c62139b8e9d08e001572620cde3377e6663453', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 28, '2026-12-17T22:30:17.182504Z', 'bcbbde3930dd5e17', 'create', '\x99ede1b4bffa4f2ba211d0659a24c6c50c34536b1df128a58ec4ed50a54689ca', '\x017caee00c5a4d72d8b2da241e6d5fe20959edc98053d0a6154fd1dca3dbe9f9f0c354875d023d9b1b61651d04f11c7f1139f294785f203bf6590963d4350a85da', 'bf85a04afbe9c894e9abef6590dde349', 201, 1, false, '\x6ea7ed6b39a80b81', 10, '\x784d88b2dbf96526fdac8b1b88b7535349aee286eeed190fc12378ceab7bb6bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 30, '2026-12-17T22:30:17.204148Z', 'bcbbde3930dd5e17', 'create', '\x4f546b3489f7aa0a912a5b23bce8134de8799ac467e6ac6dca6a09c54d1396d1', '\x014a0c1452012ad839f2406d275a789b7d3041d7067c82ffca1a0953a50051c3d74a2923bb3e499405835f9940a49ab481d48d356ba8048852335dbc8b575018cb', 'eedd2ffedcaea8a07fe5624ccd8aab09', 201, 1, false, '\x6ea7ed6b39a80b81', 11, '\x69bd4f8f64dedd1d80b0db4f49fac3d898b245bafb44db5eee3ff7a5009a0f4f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 32, '2026-12-17T22:30:17.222704Z', 'bcbbde3930dd5e17', 'create', '\xb02fe18a433f86a2c34b4e3b1965fa06c4bab436014c98c77172c7f83507bdda', '\x0112b8a351961939af3bfafb1b4c393f68463f9b6ac378c7966cee48e13a0181879d1707b11fc374b324a0d7ccda411219c3077808250ae5cc3aff5e8b33ef010d', '4fad5e7852e6a009f8353bafba18525e', 201, 1, false, '\x6ea7ed6b39a80b81', 12, '\x28d28a5dd048261299404c3d6e4499a5e247ab26ca01dfc21969e73db434407e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 34, '2026-12-17T22:30:17.241703Z', 'bcbbde3930dd5e17', 'replace', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x01056b2d229e0e0f49aa93268654574036311e427fe507841e6ee3437f73b7bf095992b2ca39c4819a1540966d36c4db843ea61f19746626fee56278c2c979eefe', '50cb830b7cdedc533be48f81198a402d', 200, 1, false, '\x6ea7ed6b39a80b81', 13, '\x3fa3f5e4995484ba6767ede414de72d9ef873ef297030450f68484af6674b9ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 36, '2026-12-17T22:30:17.265885Z', 'bcbbde3930dd5e17', 'replace', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x01889c3ea4647d176c9dc8f5c9a62810bf3aba371a4d7eed4bf51539bc4213f51c5ae626ef8248825f096646d84bd6d28ab5295d936ada64a362010f5a2256c834', '6242f297a4750303251db19d36b0f0c3', 200, 1, false, '\x6ea7ed6b39a80b81', 14, '\x23c823e728052202d655e84da6b67ec35d23c8d4642ae8781745ec134bf5a88c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 38, '2026-12-17T22:30:17.27964Z', 'bcbbde3930dd5e17', 'delete', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x01df272d40fb0aa9a0f6283dbce80abda47f5188394427a7c91c0f7ba388b16644c8816f7a9ee3fe75c2d22bafc3ace7342245bc32e1a976119a5e722dee6afd18', NULL, 204, 1, false, '\x6ea7ed6b39a80b81', 15, '\x0a39468a24d468e0576fc020c63fd14fc0a57378c064273f162d61cc2c96e302', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 40, '2026-12-17T22:30:17.291651Z', 'bcbbde3930dd5e17', 'delete', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x01ff13e34381d287306bc86f35b5507a16f6d5d0c25cc2dcf64aeb1747611883445ff05dea104022c4b72a9ccd2f5892daa41634b707ae452cd6026b9c3529e9bf', NULL, 204, 1, false, '\x6ea7ed6b39a80b81', 16, '\x19e6ce4278b9b879c6136f1de7ba5b4cb24a28f3eea5c6bbb35035e6ec5a250c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 42, '2026-12-17T22:30:17.302191Z', 'bcbbde3930dd5e17', 'hold', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x01bce07571cf433913820a72229c616992add1865baad11ff1eb0b16937baf001e75e9cb5372723d3690568593aef5f28dfd1296716d4abdb8bc9a256956de2652', NULL, 204, 1, false, '\x6ea7ed6b39a80b81', 17, '\x577dfe1d269da15a2b04a4914912b50b88e4f73d5cf5732107e2bdf9283fd5a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 44, '2026-12-17T22:30:17.31098Z', 'bcbbde3930dd5e17', 'delete', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x01a61ba902c2c31869db997725420084b46478b66903fc45143eb22c394ffc295fb71b33f993cba0759820d9d5b583d8a8293d302ab1fd51e3591730612a3ba283', NULL, 204, 1, false, '\x6ea7ed6b39a80b81', 18, '\x059b5db3384f28a0082e18a578f48c4130270e3d3ceaf1e935f2952b24014018', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 46, '2026-12-17T22:30:17.321555Z', 'bcbbde3930dd5e17', 'hold', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x01933f1f71b078f838629844627115b85a01d28c7fba3bc15cf2a26c7c9c5cf1b166215e3813c5d1285f75db385d9c0f803879e96a3c59e9b73120f3a9d706ff0d', NULL, 204, 1, false, '\x6ea7ed6b39a80b81', 19, '\x802b6a4aa7ee04d92bc4578be4477fecdf34b23118d4d077c03af8eb5177c1a5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 48, '2026-12-17T22:30:17.338677Z', 'a73b735d32457997', 'create', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x01b6d00c5794e01f80364282babff40b4a83a246de26cee3b79ba17182a895ba75d86e66502dcb963f74cd52279f6f9fcdc21a2c4aca5611692620b84f8ff47ab4', 'bcdcea7d26aa276c71ef83a8552822f3', 201, 1, false, '\xa524add7e56cb8ce', 3, '\xdc041752002bf1e3da6d5342d6fe453fede143c53954cc8289c4a6157cfd8860', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 50, '2026-12-17T22:30:17.357477Z', 'a73b735d32457997', 'create', '\xed6f3cf5ae17a2e9ad5d8abc19089afac094c21f38a6c0152f3bec4b57e8147d', '\x01c57645fc331bd86d110f4bc12a0130a28af7c875ec41bf2c27fc69a259c89649483e384748cd41cbe6e500a9137e327b74f6197a59fbebd2a9cb21a0f3e2b6ba', '05d6c2cea6aff9340f0dbbd35f1582c1', 201, 1, false, '\xa524add7e56cb8ce', 4, '\x9d4fa34b45842a8fedf472fb444f5f3e93bedd1dd978f5ff8c2aeb231340d032', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 52, '2026-12-17T22:30:17.376688Z', 'a73b735d32457997', 'create', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x01b97d8f4c55b862cac1497b32dba37a07d88a04f25e07645242fa190664cb9aeb5c90aa83ebc28e745ba31838db8dc224163fa69519c0e79dcc06ba23dd2417ce', 'b88c8da6b8e6558a0e3ff487a8eccc53', 201, 1, false, '\xa524add7e56cb8ce', 5, '\x69b4a7633d1df43413c1e6a1dbfe53b1597d20f634fb1f66751d323d82844af9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 54, '2026-12-17T22:30:17.394854Z', 'a73b735d32457997', 'create', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01a0218c9a08465fc46f6adb0ead316856aadb3165860643d291007cae3c350e6c5415c5318e545d7d2a64eaee2cc6b552295ec50711c0c0f15c64f12bca7fd1b4', 'e9534779fb5a01f7d5555afb6f647176', 201, 1, false, '\xa524add7e56cb8ce', 6, '\xa825acd0338fb954b907816f5c1ed9adc9c9953ba1671afdbdd2dde3a1c9b483', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 56, '2026-12-17T22:30:17.421698Z', 'a73b735d32457997', 'create', '\x2aecf8dfa0c8ede07fb3a94536d89ec2f8b3643f91152260130ecc5adf4b8576', '\x016ff16ae5a8457bcab3a11b9cd6560c69e80efdbdd86ccfb5b65a2e189511dac9b2a7c024b80eeb94f172c391c64e916b6ce9fe4081551c43e867929418cdf913', 'a1c0e0bcafc39eac2c88f14db7fcd90d', 201, 1, false, '\xa524add7e56cb8ce', 7, '\xef4c2956df9a247d5acd9e0b06df977bc311a45c8ffb0c8ea349f3d640448e30', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 58, '2026-12-17T22:30:17.443292Z', 'a73b735d32457997', 'create', '\x7bad0b4494050c68721abe5ecd0dc78b3c72cd9e05433800fcfb14976c60e6bc', '\x018c17349e8e9d36fc39cdd89f117553e218dc9bf13d5b6d5ce1217f57fee30044171d7c1169b3bf1b7622c6b1bd0fcad95a0cf5adb73866e6f9f469fcf677a96f', 'a12337a8112675fc7ef4418fe2ce72b1', 201, 1, false, '\xa524add7e56cb8ce', 8, '\x3b4b30aa6c7f3581da78e83a78eedfb5dca4ae0d6d67658cf449a509b1619d74', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 60, '2026-12-17T22:30:17.464043Z', 'a73b735d32457997', 'create', '\xc1ebfde617ef8a3c97ec2f16d31d0b3810b582fa7930bd3e41e9e82b4439a591', '\x011d64650c3c0622c72519aa99ffebba65d2a449bbd8753189a4bb857362b717fe7fe6e08b75fb0cfeef4681edd96fb5de3e3fb89cc593e575c34512cbabbba818', 'c362dba21bff82198d3655af7fe882e1', 201, 1, false, '\xa524add7e56cb8ce', 9, '\x671ce4c07ad90ecff476f047c9a5044220ba06d205e2f041e8d7ac03284b2231', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 62, '2026-12-17T22:30:17.485267Z', 'a73b735d32457997', 'create', '\x4ce049097b53f30c93583e44f45210e4763a27dbeb1e61a8e6b51259b7798fe8', '\x01a188d8f7c20400844a490dfd472f5eb33a03ffdd2b0d6d016dfc9752624502d22056f84e99566042bb13bf06613c43c564d226baeb561adb70d85bddaadb5418', '5e163bb1b3f6fbb7ff21124342537016', 201, 1, false, '\xa524add7e56cb8ce', 10, '\xddad387dc5fb950307f92a6c6adcc409e5e1e0f4983feeb237794268b828a65f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 64, '2026-12-17T22:30:17.505208Z', 'a73b735d32457997', 'create', '\xdc792837ad71738113c4a7d2c6bd55f1f03c25053ebfa927d4664fa895b7fde0', '\x016c8af2db06d6f348142816383025f4e173faf2ede237d103d5d11e0b2c605bb13e3dea22844b1bac7a0a3b41e97c4b4d5554e6a2a06ee7a60873ecb94c8ff054', 'd0ff4e0a57ea4f14fccfbc9b83b1806c', 201, 1, false, '\xa524add7e56cb8ce', 11, '\x20ea071db7f1abc7a1d94b7134e7e156e595cc9e3a3390bc2017cd909a241c77', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 66, '2026-12-17T22:30:17.52974Z', 'a73b735d32457997', 'create', '\x9bfc5246928eb97e4f8ed5b3b2a4d977cb367132dfb99255c09686907f7e5c76', '\x01bf4a94fef3f80e1021981ff5bb74830c98194332122f51e2899b2187d8c753df19a7e3bd1097e220af7d43aa74d7d6072a9f28b911565aa07449a1e2c5d70865', '6461112fc69fb5360ad785e93a80feae', 201, 1, false, '\xa524add7e56cb8ce', 12, '\xc7d56092e186f6e9b1c8eb13c39744dfb977dce6b6822cccb1633482b08324d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 68, '2026-12-17T22:30:17.550502Z', 'a73b735d32457997', 'replace', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x0146f540fe86c1ccfaae8e36332afae758ba57b6f8f2dd91b8ead2bdb5f0fb44e6926bc5a1cc61652bef6714aa2bd88de30dddbd028ef5541317d4705456778d80', '03f2f72f9b0caade2ba2cc9ac0a7151b', 200, 1, false, '\xa524add7e56cb8ce', 13, '\xfa6e182a39146988b04cd997cc6767efc147ff8050c503f6f15eb75e52c3b8a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 70, '2026-12-17T22:30:17.562229Z', 'a73b735d32457997', 'delete', '\xed6f3cf5ae17a2e9ad5d8abc19089afac094c21f38a6c0152f3bec4b57e8147d', '\x01fbafe31c34cd6fe0674867f026360362fb89493acb6bb310dcac9fd1ffbd4b6f24c0431cbba8a6d9c94648ee2720257b2d9febc3e109b1292a77838c83664724', NULL, 204, 1, false, '\xa524add7e56cb8ce', 14, '\x7f0d4e97e866f289fc928c2876f973d47b0ad17c951cf698d9ebcf3b1429fba3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 72, '2026-12-17T22:30:17.564762Z', 'a73b735d32457997', 'purge', '\xed6f3cf5ae17a2e9ad5d8abc19089afac094c21f38a6c0152f3bec4b57e8147d', '\x0129ff3f7e3239ad921021de572ecd536ca7c3b776253a07b05e237d5f7bb9e3850595cdc8c26548b3992a5475e7f1562d21324e54f897f41e66255ca0030b6bf3', '05d6c2cea6aff9340f0dbbd35f1582c1', 200, 1, false, '\xa524add7e56cb8ce', 15, '\xf37ed71366cce5463b5a98b407c79093c0806f1640efbe85a1be7d752ceaf5c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 74, '2026-12-17T22:30:17.598687Z', 'a73b735d32457997', 'hold', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x010ebdb316dee73e056f52a761b7ef98455b13f630124f91ff4942ffa01a01039023cce348db46830ce6ec011e18b359673200df62f3b71fa329eba0748f3c92fc', NULL, 204, 1, false, '\xa524add7e56cb8ce', 16, '\x469530d8023b8cf0465c402bce3f95e4357c79ee590076ee5867c0ba541f6420', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 76, '2026-12-17T22:30:17.608628Z', 'a73b735d32457997', 'delete', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x011bd2c03370e7251aa5bda56384c815bc6fc69aba2fd0a3c6d809dfdc01f7c03c8492aba05be2503974d138ddf7d407300f8d9f783227ae8abce1186c39b69010', NULL, 204, 1, false, '\xa524add7e56cb8ce', 17, '\x81c259165d234437264986432f7ec873b4df1005ea38715d37c2d59ecc62f313', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 78, '2026-12-17T22:30:17.621379Z', 'a73b735d32457997', 'hold', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x0115bbadf0279414aee0f2a2160f58b6b85585e18db5b7c230840e54b3196f7d966c29ff7061927bf56c8647131a028886d733c55b8e586b00420477006bf224ff', NULL, 204, 1, false, '\xa524add7e56cb8ce', 18, '\x28379ea169a7554cba7d8de03e46fff75234049dc91420280d20b840a9670bfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 80, '2026-12-17T22:30:17.647254Z', 'a73b735d32457997', 'replace', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01252a368b7ed68737bc6288c4f6ec49a313c26584601bfd90f9d505407ced7c3a6f62c13b22aab2b7e9684c84034191031502cbadeae57440173e79bcd1820105', '927c45bc77744652ec58044936c6a9f8', 200, 1, false, '\xa524add7e56cb8ce', 19, '\x6f76ccf9cad2af724631df54f90253b0ff64fcc47aba0616fe1653bb602a92be', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 82, '2026-12-17T22:30:19.703426Z', 'sweep', 'purge', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x0192c027033f7e439fffcda77a96e782190353ea808b0faaf32827fad7c17f777faa7c0988bcc82a4a2d0eb18235901b0611ce32fe769f79fe9d5ca64449a3eb4c', 'bcdcea7d26aa276c71ef83a8552822f3', 200, 1, false, '\xa524add7e56cb8ce', 20, '\x0e75ecc057593dbc227bb952e08365e4f114bfec96c2fecc750b664bef25a6d9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 84, '2026-12-17T22:30:19.99097Z', 'bcbbde3930dd5e17', 'legal_versions', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x013723ddebb2dca21ec1a60c87813cc842490c2dcd05441bbc93c602ab485ccc45e33eebea8f721638e8efca5cffea11fd33d7116704cf1c0436b30d99fe4150ce', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 20, '\xb984ae0f680e4a65dc15b0bce0b310fed93c14c1a817ec15fba3976d56087bd4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 86, '2026-12-17T22:30:19.998438Z', 'bcbbde3930dd5e17', 'legal_read', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x0156a215ac2139bc2e03d3b078cc355b2599568e963020c719aa7f1e0efcfda9583fd83a94df0478df783485fb3a4cc7addf68ef51bd4cf29bb120c00c765aa991', '5a02de88761e3b3c1ce5b9cbd5f19eb1', 200, 1, false, '\x6ea7ed6b39a80b81', 21, '\x4e2704bd94a777d7f13a6ce02a22c5f6eff63a599c578778b879f2e741bbcaae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 88, '2026-12-17T22:30:20.010363Z', 'bcbbde3930dd5e17', 'legal_read', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x01265d57f9126585d38fc0e3c2bdd5b41ba778850ce008af7abab8e5301c26b557d9b93e8a8effdd5eacb56c658878f4737ea8838fbfa431964b2755172cc22615', '50cb830b7cdedc533be48f81198a402d', 200, 1, false, '\x6ea7ed6b39a80b81', 22, '\x32bf5d59bda0c8b8412ffd011a5448cd97a089735b814266a27143c49b574177', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 90, '2026-12-17T22:30:20.020353Z', 'bcbbde3930dd5e17', 'legal_versions', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x0110fb4f67a78e7e51110022c0ac3e4091e5561677c7426ef6d86514b3f95568fce9fc82a529316841074ada07fab76034681e2af8bf35b0beee27312d435ecca8', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 23, '\x9385db88a9d873896379769d0eea1cee1d36cbab5576bdc30c0c1fbba197ba2f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 92, '2026-12-17T22:30:20.029736Z', 'bcbbde3930dd5e17', 'legal_read', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x018303809387330e16e1280784dfffc8b73f57563a4eda434e52719b5456a346b6b23f5d2573c330725db6c107b0d70a14e64e9a320b1d9395e9303e4387ce2c51', '67e4700f7b1c39c1f1d68d877bd24018', 200, 1, false, '\x6ea7ed6b39a80b81', 24, '\xc1b842d7c3f57a9c5f133e5d280e0bed5c4f75753fbc69efff14cfeb8349a2ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 94, '2026-12-17T22:30:20.039328Z', 'bcbbde3930dd5e17', 'legal_read', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x01d7fe278a66fa7921e3b3a4dd8f0b5d8a3487b9f47266b31f3faddbd14a42100f71a68b7eec51ed143089c30efa6a618a073ce585d8240cf5674ea9f7a3a6fb74', '6242f297a4750303251db19d36b0f0c3', 200, 1, false, '\x6ea7ed6b39a80b81', 25, '\x4bdb5cda0d03dbe0e346b9101da01303e0cb34411d48c7f7c5d6a0d4e64f4471', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 96, '2026-12-17T22:30:20.049333Z', 'bcbbde3930dd5e17', 'legal_versions', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x018909d70952efe05aebb23e4709893ff80b72f4093f078adc892dbbe0c5b6c5d63c6263463c02b28856cd46e1b322cd4ca9dec257e313b88490db378ab20d7922', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 26, '\xe5db4006ee5b795de18850ba85e64811d2b4cb490536482d669211224adcfed2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 98, '2026-12-17T22:30:20.062996Z', 'bcbbde3930dd5e17', 'legal_read', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x01f3ee7d0c07c16fd6fcfcc5b8d713452099261a95814356f51ee58a6d26b5a7b7100392934685ac59166d2748c74856071aaf69319aa72c15dbcd313a45edde37', 'd7811a5358c54019d34484795d491b64', 200, 1, false, '\x6ea7ed6b39a80b81', 27, '\x269b42fc4c7aa0cfca2001a0499ad6382e3125f6ddf459aca6c634dcfbc84bfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 100, '2026-12-17T22:30:20.07206Z', 'bcbbde3930dd5e17', 'legal_versions', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x014779148a7672f3b6f34b0f14545c6780eb70c36e5aba13be70eca0f8690f9285bb25c338bc441e725d3c4b3f0950fb5ba102d286d6112fa15b7a5669da9a0b10', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 28, '\x3bff6dca3c41c7437be6683e44ef437598676922302f9a0ca3605a8d6911c865', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 102, '2026-12-17T22:30:20.078968Z', 'bcbbde3930dd5e17', 'legal_read', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x0169c7b56916482ef4f6a3289fad448caa865552f9fc10a8744c690e9c7825d11dfa8e57944d34f9ab4a1dff641105e7ac55607356120db6e5ef13461878419848', '0b65bb0fa5225a255eab8587fb608ede', 200, 1, false, '\x6ea7ed6b39a80b81', 29, '\x5a3c14e8b032bebdb352edf69a10a077ad99308eda503d5790299517ed5762f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 104, '2026-12-17T22:30:20.087832Z', 'bcbbde3930dd5e17', 'legal_versions', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x01b841f4c1a7eb6877b0d770a85a9d0d7b6c9e9806133c9714cff4ccf238fdabb055ac21e120324ad1d5da31d0583e5cc4494a9e7fa3f349d0a60dce9f4e98760a', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 30, '\xf81730148ff5ce4c0c676b63a552ad6ff663cd1b4770f1cdc1528732a130ef19', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 106, '2026-12-17T22:30:20.094578Z', 'bcbbde3930dd5e17', 'legal_read', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x012d29408a2f4c6bd410019073b869d97e63f4d4da5ac0f3a16e3cc0d4abb7349f5b0a84b0cf7729de1c6c455f71b8b9c775ac5b0547a0971d7e6ca78df380f05f', 'c04e228de4e23a1d08390e78cdf41f4f', 200, 1, false, '\x6ea7ed6b39a80b81', 31, '\x338d32597df648708528f1b9decfb6bab6339f15096391bd4e15d06906bad9c0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 108, '2026-12-17T22:30:20.103745Z', 'bcbbde3930dd5e17', 'legal_versions', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x0148ee3ca855b019227ec33ec53222e18a36b1f6c23a5abee27ff49453a3dbb00529d825f80ea395af6ddabc8466609576b9f35973144a54c07fe2c1a704448dbd', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 32, '\x230cbea5a175e4a8d07dfcc77e58697d6180366db415075588d3e025c6e22389', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 110, '2026-12-17T22:30:20.110656Z', 'bcbbde3930dd5e17', 'legal_read', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x010e28a08f5731407d0dd267b2d436b53fed7288d159d2ff54a821b032d3a514e6311d1f0f533598443f247ef41c24a8d6c2557e201e3c07533d2731e014a001d0', '6fb78426bad95072613b56bf96af509a', 200, 1, false, '\x6ea7ed6b39a80b81', 33, '\x4ff6dddc7766070d8bd19e7fd36aed3d9a2f2908e207694b3c3867fc4ce08d6a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 112, '2026-12-17T22:30:20.119338Z', 'bcbbde3930dd5e17', 'legal_versions', '\xd26324600b477627fa55fd040207c19c1e812984efa04c92513cbe3840aaeb93', '\x0167a32a844d1732d4393852067adf4fe16ab3b1f1c5dbe4416f0e4c6a054d5186a156e21c6d70de1f5ca2f2a0b1858c6def7a94661ca71131a772d6a59841eced', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 34, '\x9faba2277e6f237d4ff5e39bd701aeddcca9f32be0590ccbabc3b03ba3688ed2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 114, '2026-12-17T22:30:20.126224Z', 'bcbbde3930dd5e17', 'legal_read', '\xd26324600b477627fa55fd040207c19c1e812984efa04c92513cbe3840aaeb93', '\x016bf626452a2b3fceb996bbea7d6752050a07f65bed1be168d994303f9b46e5ca524e18b99463a83639988c4844988296fe290535ae7c764746a4035fe255e143', '5c15b6ad47417fdb43f76bb541dbbf71', 200, 1, false, '\x6ea7ed6b39a80b81', 35, '\x3114d0bfb2abe14f089a3b00987875e91073dead661cb145c9de782d37dce312', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 116, '2026-12-17T22:30:20.135198Z', 'bcbbde3930dd5e17', 'legal_versions', '\x99ede1b4bffa4f2ba211d0659a24c6c50c34536b1df128a58ec4ed50a54689ca', '\x0153828cae544395afe95cac875de9f2cad85c1568923120f304bdccedb39cdd9b0c1602171970585e20a749fd551ac9b18b9b4dafbc19cff0c81475834ce29409', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 36, '\x43556def104266337dcc7a96a938d04a931f12ab6ef10afc753b452806a7e9f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 118, '2026-12-17T22:30:20.142523Z', 'bcbbde3930dd5e17', 'legal_read', '\x99ede1b4bffa4f2ba211d0659a24c6c50c34536b1df128a58ec4ed50a54689ca', '\x01309b5bb35f3882c38d0658ac88938f31bb62af52bd0f4c25dbd5f4ca11e358945e32fdc5fe87f3cdff3dc3ca9d483b68f86b7632f5c789aceea19be38f528773', 'bf85a04afbe9c894e9abef6590dde349', 200, 1, false, '\x6ea7ed6b39a80b81', 37, '\xadaf01e6aafb3665ff9a3e99f4d56338ffe0030cacbb82ffc6831159136e894a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 120, '2026-12-17T22:30:20.156797Z', 'bcbbde3930dd5e17', 'legal_versions', '\x4f546b3489f7aa0a912a5b23bce8134de8799ac467e6ac6dca6a09c54d1396d1', '\x0135aba24856a01d2de63c4695420cb98616af83cf37385848ab7911b34fe99c3c6e3416719442b33c871d496f02ba4953a7c3702e3950c90603854e6367737da0', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 38, '\x8ff552a249598f40f5bb5a6592bab6820ede18c4beee4e8441f48009ced52831', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 122, '2026-12-17T22:30:20.165959Z', 'bcbbde3930dd5e17', 'legal_read', '\x4f546b3489f7aa0a912a5b23bce8134de8799ac467e6ac6dca6a09c54d1396d1', '\x0163613398599e76e8bd063b34d111477fe57e290475acb0e0c814720c1a7a4a6b58e2c075f40447894d62e00a8026595cadf5dd2d0c7314eca1637e174ae7af84', 'eedd2ffedcaea8a07fe5624ccd8aab09', 200, 1, false, '\x6ea7ed6b39a80b81', 39, '\xa6f42a01f3731c997d17bcfad14a8592e4d5d789b35e1eab82e38741a041120e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 124, '2026-12-17T22:30:20.178511Z', 'bcbbde3930dd5e17', 'legal_versions', '\xb02fe18a433f86a2c34b4e3b1965fa06c4bab436014c98c77172c7f83507bdda', '\x01dde1d3e3c5b1547f94f6dcd9804a76abe59996ac93fc0b3511ebc9c44e2eee70b6116109d4d22bd5ba5b229c95feed8ee29dbd82f32f51a173f592794bab9919', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 40, '\x7ad70cd4c05451f735fcdc11b5d103896f2e38cd6446eed7f1c5da85c0fb034c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 126, '2026-12-17T22:30:20.191145Z', 'bcbbde3930dd5e17', 'legal_read', '\xb02fe18a433f86a2c34b4e3b1965fa06c4bab436014c98c77172c7f83507bdda', '\x01209e9dfaf487a321cd9d2acc3d881ef8fcfd21c37fb37707f05782ec1aad22eed1812d510305124191029cf8124d62e2b90ddbbd62a6f41691ec33005f5c097c', '4fad5e7852e6a009f8353bafba18525e', 200, 1, false, '\x6ea7ed6b39a80b81', 41, '\x4e2a4f424c8bb5ec7dd0bcf1cbbc357cc43feaed964cef2137f1ca13e787e442', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 128, '2026-12-17T22:30:20.202181Z', 'a73b735d32457997', 'legal_versions', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x010f96a5699bf250731cbe07a223661d894b153c4ec5d61ea621432ae46401ab24d7a5657178fca843eb4b58b36534d806e5aec120ebf7610767a65778b6d6eb80', NULL, 200, 1, false, '\xa524add7e56cb8ce', 21, '\x635e6ac549dcf1b853cabe8a69e155832031cb3c9333c46f7de7a8cfbb5b6203', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 130, '2026-12-17T22:30:20.212679Z', 'a73b735d32457997', 'legal_read', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x01998e0815728fcd5318aafb74daf0fa52628ca0f93c559b70afe407bd8367a1c5cc483d4646e5caeca50cadacbbed9ef4c46ccfc5be1d3992e274ca2a0e77c3ab', '03f2f72f9b0caade2ba2cc9ac0a7151b', 200, 1, false, '\xa524add7e56cb8ce', 22, '\x5046610b8236bde4f307d80e12b371028b6e10adbf4d89ca4a5579911cc872ac', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 132, '2026-12-17T22:30:20.222479Z', 'a73b735d32457997', 'legal_versions', '\xed6f3cf5ae17a2e9ad5d8abc19089afac094c21f38a6c0152f3bec4b57e8147d', '\x01bad8adc5ddbe360dc16ee348dbc98b7aa0be111b561ff9e9d4c07be6a3ba4dbc2dbd387b86db376cdd6ecefcf9f00664c1e391574006e471f172f0dbaf881e16', NULL, 410, 1, false, '\xa524add7e56cb8ce', 23, '\x93563126837d8c27197b812d043bb9f96caaa0446b8e43d402e235cce0d9c7b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 134, '2026-12-17T22:30:20.229466Z', 'a73b735d32457997', 'legal_versions', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x012da550e3883f7110da63cb8d17ca48a58d4c09b338a555d976ff0476c6267cad88aea30e483f1303e368b00882e500b1830a8366a9393d1e56dcae86de62fe04', NULL, 200, 1, false, '\xa524add7e56cb8ce', 24, '\x5326fe3e24b63e75e40c71e3e75dcf3c4ee2827aee6869f6bcbc67bf341f91dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 136, '2026-12-17T22:30:20.236645Z', 'a73b735d32457997', 'legal_read', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x012567530542ac150f5891be469650583222e8a77cb157dd82cc7017aa0d531ef61da91bb7f87e2c11b20031320de904433f03632ffecd8421c425421e36ea41e1', 'b88c8da6b8e6558a0e3ff487a8eccc53', 200, 1, false, '\xa524add7e56cb8ce', 25, '\x330a8045aa39b039fbb7bec33873e79b9084e19ceafb1faf2acf4619484d40f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 138, '2026-12-17T22:30:20.248611Z', 'a73b735d32457997', 'legal_versions', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01f450a8b102382a083bf9b3b25177c5d09d5e33ddfed20e1839a7501ad9300f0843b0e0ecf71f6f7e6a23d47d4a65ee7a07518cb48a32fce1549cc8b16bf5c23f', NULL, 200, 1, false, '\xa524add7e56cb8ce', 26, '\x235834f533bb240ae749f958fe9196453cdf84f644052f5ca2cf00aeb8f51cc4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 140, '2026-12-17T22:30:20.258174Z', 'a73b735d32457997', 'legal_read', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01f9d3b8f4c6594682d883ee72b2d5200746d4ea5ac2beef68ccdc4a7b6188d4f6cbc020e782bdec1e408ae3da6104669b8385e2e72d17a207896d0f9ab2452066', 'e9534779fb5a01f7d5555afb6f647176', 200, 1, false, '\xa524add7e56cb8ce', 27, '\xa1aa3306a37f1007db3e3b71a975553d12d1e08c2e7d40def9bd758be4e34bd1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 142, '2026-12-17T22:30:20.267632Z', 'a73b735d32457997', 'legal_read', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x0143092682810497d3b0f696a18ce8b66fc2389d92672e504d0c2927ca2dd8f3c999160920378bec33e82e9d5ea1d87611d738e6d64d352c719ee89f9717137a13', '927c45bc77744652ec58044936c6a9f8', 200, 1, false, '\xa524add7e56cb8ce', 28, '\x6721a798d20d7cade290384beceec428626b627477a4ebe4a0c214198a5b2a23', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 144, '2026-12-17T22:30:20.282891Z', 'a73b735d32457997', 'legal_versions', '\x2aecf8dfa0c8ede07fb3a94536d89ec2f8b3643f91152260130ecc5adf4b8576', '\x015c7448956461a333b6be8d1ac33bcb463c3d05cc19d34582385407a926f0d21f5e05b3f8b8788e0d7e731976df8d54d9d2ba5f68ac5ebb6eedfdc62cd327dd49', NULL, 200, 1, false, '\xa524add7e56cb8ce', 29, '\x69abc67a0214a9c8c06b88d2545935e4d964435a425c515f535a38149ca6be07', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 146, '2026-12-17T22:30:20.291501Z', 'a73b735d32457997', 'legal_read', '\x2aecf8dfa0c8ede07fb3a94536d89ec2f8b3643f91152260130ecc5adf4b8576', '\x01595dd911f078aa609acab81543243a9998e275db3e972b109287e2b29c8fbddb47d9935f7207ba31e21938384bb41fdfe0b2c70934cdfefe29734112aafa6664', 'a1c0e0bcafc39eac2c88f14db7fcd90d', 200, 1, false, '\xa524add7e56cb8ce', 30, '\xd21ec5e866024c50e2dd4a02746944f54f625fe91d5a9aa9a8c8dd177c1a65c6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 148, '2026-12-17T22:30:20.301673Z', 'a73b735d32457997', 'legal_versions', '\x7bad0b4494050c68721abe5ecd0dc78b3c72cd9e05433800fcfb14976c60e6bc', '\x012071ea254a0e9e72bdda75564009d32dec141b84e6494c2798bc4b3b84b1b813ed94dd4da2d7d939f4625dad0ae6a453d2b4ede26e4ecfd0f31c3b117ab781c6', NULL, 200, 1, false, '\xa524add7e56cb8ce', 31, '\x32823e6fced0ed4d953f1f3636cbe57432ef193ec515e2aaa3f1ec966cc0be89', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 150, '2026-12-17T22:30:20.311364Z', 'a73b735d32457997', 'legal_read', '\x7bad0b4494050c68721abe5ecd0dc78b3c72cd9e05433800fcfb14976c60e6bc', '\x012b19ae14614dae5d31feff0204f318220ba59f165f8a8a065aa44844536d40ca8fcf4a663d5f62d11df7daa4f06256f17d4abe00fb0e2d807c984f9f542b224b', 'a12337a8112675fc7ef4418fe2ce72b1', 200, 1, false, '\xa524add7e56cb8ce', 32, '\xf2670e298d5259e56353a3bbfb38b428dc01b8105310498e5608a26ea551f188', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 152, '2026-12-17T22:30:20.326426Z', 'a73b735d32457997', 'legal_versions', '\xc1ebfde617ef8a3c97ec2f16d31d0b3810b582fa7930bd3e41e9e82b4439a591', '\x01346f0fdb7f35927bd3688bbf13b5bf1fa88d7122e6f735919cb2cbf17322e85651b071109815ec195bee82fe589ba702f6a627042aeacdb84866833d6beb1176', NULL, 200, 1, false, '\xa524add7e56cb8ce', 33, '\x7888769e6139ab3a0fb0deeeab82fad9c2c23a061a14bd27bc8efa8cabda0a21', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 154, '2026-12-17T22:30:20.336172Z', 'a73b735d32457997', 'legal_read', '\xc1ebfde617ef8a3c97ec2f16d31d0b3810b582fa7930bd3e41e9e82b4439a591', '\x016c725ab2d640678cd8a6c10c62b876a541970e13e1cfb3fcc7563ef7ced2412478325624159c8d1bfa76f7349972db205fa50efb62928f12a8d870717d4655f2', 'c362dba21bff82198d3655af7fe882e1', 200, 1, false, '\xa524add7e56cb8ce', 34, '\xc68c9e80f1da98bafbf858ee2e19f23f36a226f01156ddcd84310c7dd5fba970', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 156, '2026-12-17T22:30:20.353001Z', 'a73b735d32457997', 'legal_versions', '\x4ce049097b53f30c93583e44f45210e4763a27dbeb1e61a8e6b51259b7798fe8', '\x016623c8d398117e4f0170031aff3c3a8f2496e4feefb28d95796275caae134cfc7e4e96b37dfc855a74070f3feb56ce5bc845a5c98f84f904007fa0e9678a9917', NULL, 200, 1, false, '\xa524add7e56cb8ce', 35, '\x180180986312f722b33bac1d271504446bbfde6319a18322c044a46d10e8d9e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 158, '2026-12-17T22:30:20.361109Z', 'a73b735d32457997', 'legal_read', '\x4ce049097b53f30c93583e44f45210e4763a27dbeb1e61a8e6b51259b7798fe8', '\x01461104b483e51c51f46109bf1e33b48fbd3aa26432349e8839d9dee2f97887f783f490a9909dee99557c9bd9e11fa5e3cada2e49eecc6a435cbb0fdde725d44c', '5e163bb1b3f6fbb7ff21124342537016', 200, 1, false, '\xa524add7e56cb8ce', 36, '\x7c4e49a8da6cf8b6e7ddac82b44f698ce652cebc4f83e7d9a15e0018e4722a1a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 160, '2026-12-17T22:30:20.376073Z', 'a73b735d32457997', 'legal_versions', '\xdc792837ad71738113c4a7d2c6bd55f1f03c25053ebfa927d4664fa895b7fde0', '\x01051516ee4f0bb0d481b58f6d4dbc7cdc006399b3f5022695348977eb3bb2187104524d6a5b8c4df454cc115d8d88bbe3c226941343107d85c03dadc07746ca93', NULL, 200, 1, false, '\xa524add7e56cb8ce', 37, '\x8b2434e32c7c97b80e2512ce169b9aee59bdf99f60783a0024cdcfebe7727395', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 162, '2026-12-17T22:30:20.388085Z', 'a73b735d32457997', 'legal_read', '\xdc792837ad71738113c4a7d2c6bd55f1f03c25053ebfa927d4664fa895b7fde0', '\x018ba698f811d497a0b4b141e571901da3dd124ca19d8ef211c394e9f74010afb87d22e5f08292d8ac5f677def35e66e47b722c00e5c23bc4d955b76828653cee2', 'd0ff4e0a57ea4f14fccfbc9b83b1806c', 200, 1, false, '\xa524add7e56cb8ce', 38, '\x309805663f2685768eeb4cb9e5fb2de252ada21c2c85aa2e0e9c9d66110f9eef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 164, '2026-12-17T22:30:20.402409Z', 'a73b735d32457997', 'legal_versions', '\x9bfc5246928eb97e4f8ed5b3b2a4d977cb367132dfb99255c09686907f7e5c76', '\x0138f0fbd37724a654fd9a37fa33430630469403383151813faa55ee2fa3a80b0337a646c56b4319fea3e8367772f93a0c9d4d5281abb536ca5364b2d4df8e634d', NULL, 200, 1, false, '\xa524add7e56cb8ce', 39, '\xc35f1612722b32ca106e046c794d55ee1c827fa27f6a4e189b79323a48ddbeb4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 166, '2026-12-17T22:30:20.410929Z', 'a73b735d32457997', 'legal_read', '\x9bfc5246928eb97e4f8ed5b3b2a4d977cb367132dfb99255c09686907f7e5c76', '\x013998147d68bca4ba623b6db2d6e3e035f5351c073ccb09f04c19304eea7e72246d225f934ce1b29aa69c26e442c3189d8056d8cae42834c87208e5513642e8c5', '6461112fc69fb5360ad785e93a80feae', 200, 1, false, '\xa524add7e56cb8ce', 40, '\xb6aaacdb8f46fc204bfdbd56e2567511d505b44d15d0b44c5b93b3a249fea239', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 168, '2026-12-17T22:30:23.755112Z', 'bcbbde3930dd5e17', 'create', '\x9f4cd7724c68424628650b177a4637761e9a7699009945e6ad182adb9c5e3c20', '\x0145a470575b5cf2bea1b17bb01a975f9c51aae01dbbe465c7f13d5707b3f04875e14b9c5efb12c611d7edffc52b0fcb83a9ba6c5f75160fa4a8cc29aeed48f017', 'c5c6dfd92d3cd27d1375405b9407b0f8', 201, 1, false, '\x6ea7ed6b39a80b81', 42, '\x696553b2a18a5caa04866bcd19c49176f4251ea270a8dc859b0252da78f159ea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 170, '2026-12-17T22:30:23.777113Z', 'bcbbde3930dd5e17', 'create', '\x37baf6f0b33e75226de69bf743b3441c1d59bc0e067c289a6b5ac159d8208f4c', '\x010e4724c7e0256a76ca5d8231bd9badfbfc7a5d96d9c801588dbc0f9073dac12d795400012b91e7f1cd9038bba53f25fa5f66f5bbd9111cd659b4eabc086ba021', '1a9f7d1d5691c94bc6ecf992c9362740', 201, 1, false, '\x6ea7ed6b39a80b81', 43, '\xdf0e5e6702eccb46e0eab0e0c205db310a830e5d6cf5802090c6dba0fcdd02d6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 172, '2026-12-17T22:30:23.79324Z', 'a73b735d32457997', 'create', '\x245c6db299f7eed83572c3bd2bfa3958804be6e333e872b1e37d6aff8e077150', '\x014e2f4d1b148173175d0240b60d9e0fc548b60df6bfa29c6f0eed328e38474fe12b65fe45c1bf6a0861351f9ce51fe0fa818aa6679071c05f08d51edbc46c0337', 'f9c675de0679b4ecf16ac15be418a9c2', 201, 1, false, '\xa524add7e56cb8ce', 41, '\x71f15787f984a5867a64d6c607556f5370d473b01b8994147cbe7db8e4bae67a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 174, '2026-12-17T22:30:23.809869Z', 'a73b735d32457997', 'create', '\x217ebaea623c7c4dddc2a25e39ee3442f6989823f55e008feb19243d82ff3f86', '\x019f9c4047d23722fc2dba354d665f7443e13851b3c44642e0a705b930d0d8c116ce03e84dd702c8b20e081c3b21a3aee6245ef5cc936d8a404c4ddd14f039f878', 'e02adaa537aaae33c404c410ae5ae90f', 201, 1, false, '\xa524add7e56cb8ce', 42, '\xabf6c5142bddb0655fa5208d3daae2153c2f03d8f0065ccd3939e84e979ee3ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 176, '2026-12-17T22:30:23.81878Z', 'bcbbde3930dd5e17', 'legal_versions', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x01d1ba8cec33a839a238537b2288f289f39c637297e73ce1fc3e1ce6f9762c9b79fa1c67ce4a46744dde20655ef565e4d7e99f6544a2ea166dccdc7182f5eccb5d', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 44, '\x1c0fb60d6db6abd04f7acd77a103cb9fa731eca57e8db324b299b9a04fc2bbbc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 178, '2026-12-17T22:30:23.829814Z', 'bcbbde3930dd5e17', 'legal_read', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x0132a4459a63b9e2ba35d68152f503dc863519a686e4215416c6a56d445b466a1fd555eeac23854260d33cf0076585650d7ceb55e82db7e7510169058931a4c9a0', '5a02de88761e3b3c1ce5b9cbd5f19eb1', 200, 1, false, '\x6ea7ed6b39a80b81', 45, '\x58897771e5d021f159c0630837f75a11d5e10c12e84b0bf7eb1ab94cfb36b3cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 180, '2026-12-17T22:30:23.841105Z', 'bcbbde3930dd5e17', 'legal_read', '\x524d370ade0ec81a4b8d9a3487e0caa714c8b331f45075bbb11cc6e8ecfddd54', '\x01814affca4cb650dd0736ee57e178c7908ced6dbaa37e69bc77c31b036bea7f01928925cd6b2f3249bc166a33ea26b78dab9b950d3a808615d556c00d9ffcb9f1', '50cb830b7cdedc533be48f81198a402d', 200, 1, false, '\x6ea7ed6b39a80b81', 46, '\xbf4ee56c822ddce2a65aafb71a3d291206db90abed749001c6c0cf0d9f6eda6a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 182, '2026-12-17T22:30:23.850558Z', 'bcbbde3930dd5e17', 'legal_versions', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x01b7c0af6b5a45368032ea103ae8598f491246211e6f2d31637bd965df6d89610c27c2ddb9da6e4d162d4d93b4ecb7f077ddc81c65bf23c5c496fe2fd839124470', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 47, '\x417fbadf0964909460e4b4d5cf3c5205ffff349099ec8f29b3ab82dec21bcd6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 184, '2026-12-17T22:30:23.858311Z', 'bcbbde3930dd5e17', 'legal_read', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x0128fe44383fc279a515451d68f3e7629878d913df44ca4a0db0d1b27e9c50fc5fbedc2ca67685e6c3ac2c96e4a0ea4c54addc7e65ada3960490bc323967f91498', '67e4700f7b1c39c1f1d68d877bd24018', 200, 1, false, '\x6ea7ed6b39a80b81', 48, '\xdb2e500dfd833539110d422657f62db12848b0c29dfc31a9b96cf16d9f7653e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 186, '2026-12-17T22:30:23.868903Z', 'bcbbde3930dd5e17', 'legal_read', '\xd0d8cc1e6ecac21e1f0169751248fe49cc342ab14eab1ed2ac4b94c2d9ba1d62', '\x017c981adf36d7f62e2692924d4142c91f0eee92b26d4ece9c9cc19f82d19851a27d155200cc8e5b1e928ef9714499a7e872656e6dd41e5694cfffec54edf3a7da', '6242f297a4750303251db19d36b0f0c3', 200, 1, false, '\x6ea7ed6b39a80b81', 49, '\x952a2fffa7d680bf9db3e256250911c8fdb016efe8829a9e093456a111bc9757', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 188, '2026-12-17T22:30:23.878137Z', 'bcbbde3930dd5e17', 'legal_versions', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x0179784baf0fb9a48b13260fb2827e9a0135c52c630d4705533ebe26e96ce8f762a1165c94a3ca3112bad282ab88547e3fb3956f9e6aeecd0c11727761b4caa0a3', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 50, '\x59b07fd9e096da29351f951ec28c2ea34d4ae9768a25310b721b68338bfc668b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 190, '2026-12-17T22:30:23.885344Z', 'bcbbde3930dd5e17', 'legal_read', '\xfa89e64eb93efd62219175160b116dc5ed7b1da3785cef20ab70b09673d2c244', '\x01e6743921bb1c5d1edfe0f74dc83b0ed70ed0c3ef189b527e0707067bec18bc8678f25112ed78af57aed09c2a1ede70d2cd701a7ce414919e15a4e32c2fd50321', 'd7811a5358c54019d34484795d491b64', 200, 1, false, '\x6ea7ed6b39a80b81', 51, '\x184399bee2661cfce04cdf554e249d7831ca231bbe97ca783fa31baa4559e916', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 192, '2026-12-17T22:30:23.894436Z', 'bcbbde3930dd5e17', 'legal_versions', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x01846330dbd0fdcbbda20dfb4a529d8d738bee247505b3d158e2609a6cedf8ebb1715dabdafc9f9a6f2a11ade3e2cbf4d7e13cd33d5a07b473433f318798e2bb41', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 52, '\x3acec85e9b81d9562e543ed757556dc4e8cbe9358c4ffdab9b47649c6081128d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 194, '2026-12-17T22:30:23.906049Z', 'bcbbde3930dd5e17', 'legal_read', '\x2e4edf80a788ce37fb50821c30bad159515af14c2d85f5c00a54fbaef7453608', '\x01694c62316cfc1a6709e6c91d61661732d09257fda51341ee0a38c13a714744bead3991f8b62ce10d2934ea3eec202c560b90d645e5dfe26c52fe352936080321', '0b65bb0fa5225a255eab8587fb608ede', 200, 1, false, '\x6ea7ed6b39a80b81', 53, '\xf6073f1224a8c9e78d77c737897d46271d521f53d5921815b22c264cc43302ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 196, '2026-12-17T22:30:23.915614Z', 'bcbbde3930dd5e17', 'legal_versions', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x0193003f92030f95d4cc418f2084bb86200ff134544a465f1df9e4b2ffd5dfa13b7720e354308146df1a321edc382b7edbc398952958b61c1c0fd253ee1adb8109', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 54, '\x6ae71b69cc77f4a56c0b0888cee39628dc03442efe89803f841037f59e836451', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 198, '2026-12-17T22:30:23.924488Z', 'bcbbde3930dd5e17', 'legal_read', '\xec8f89e3edc9e055ab5a33fd8bd5c9c159cf590a078131cd04815546e16ff615', '\x012672aea6a8d3ebc213280e4cde6c428e44577a78c26685fcecda17045502912b8b1ac9c3767ae442330edd8abc2ce7c2c07e18fb8994854344ceb882beb962f2', 'c04e228de4e23a1d08390e78cdf41f4f', 200, 1, false, '\x6ea7ed6b39a80b81', 55, '\xa2792cc7550675268be18da34b976d8734a4f994388da67f2c9c8333f6826e3e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 200, '2026-12-17T22:30:23.939834Z', 'bcbbde3930dd5e17', 'legal_versions', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x01860d1d6e3fe173b3e2a4be7b8d6fdace003265707d1b876c37c609fbbe17a476cc89903f7582eaa801ccc6904b01680b07c3e8f26f851b2b43b56bfbaed5f1fe', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 56, '\xae3749718a7a6ff6f09e016007b0d3c59eeecb5a9f8324a70bba44f0d415496d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 202, '2026-12-17T22:30:23.948475Z', 'bcbbde3930dd5e17', 'legal_read', '\xb44d29884b49f712e667d086ba6190d3b999f108ce33657a25a68ffaa6671ac1', '\x0180a01d4531567d0b49bf4d9ad5d691f153b39ce18aa043c6521d388565acdbb0893df9bee8ef0fc186698b220692068256d2cb60bbedcfeb9ed28cf24ad50215', '6fb78426bad95072613b56bf96af509a', 200, 1, false, '\x6ea7ed6b39a80b81', 57, '\xda422360174a34983a73939add82e34921d99f7c4d84366269313400d7bd23b6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 204, '2026-12-17T22:30:23.959204Z', 'bcbbde3930dd5e17', 'legal_versions', '\xd26324600b477627fa55fd040207c19c1e812984efa04c92513cbe3840aaeb93', '\x01f4b418d1c81bfe004b47a8111992b8892ad0a5a32e88f88696b70887c1f044ca3fd50af667d9a25407ccca34d3a203458f21dba3834aa9009e0612d0d2cec544', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 58, '\xda3b3391f6e08e1d1e405fc116420d9c6edacf43c090202f4d2fb269c58e46ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 206, '2026-12-17T22:30:23.966633Z', 'bcbbde3930dd5e17', 'legal_read', '\xd26324600b477627fa55fd040207c19c1e812984efa04c92513cbe3840aaeb93', '\x0125745a8bc8f9aec98f1859ceb65cac8ede4845f69941b0d37650e6fde0cd07379aee9cfcc1ad7a7a38a4c95e8525ced60b7a0145f47854e9365088debc222323', '5c15b6ad47417fdb43f76bb541dbbf71', 200, 1, false, '\x6ea7ed6b39a80b81', 59, '\xdd7a36d9b8189bf7bba8f9ca4e09904cbeba8f6a84e494dfa425070dea464f2d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 208, '2026-12-17T22:30:23.976958Z', 'bcbbde3930dd5e17', 'legal_versions', '\x99ede1b4bffa4f2ba211d0659a24c6c50c34536b1df128a58ec4ed50a54689ca', '\x01b45c71367698b8e9fa0ce55cca18326fe08d56d54e3ff7f9d6e5dd8548407a6fdd06b858ed08378c5a1efafd21790cd315abe5d66a2bd74d24a75ae4bb505bd2', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 60, '\x715eb5f811ae605e48f579af30bedb259fdcc09b49d5e94a050119cf5a5fd1ea', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 210, '2026-12-17T22:30:23.989985Z', 'bcbbde3930dd5e17', 'legal_read', '\x99ede1b4bffa4f2ba211d0659a24c6c50c34536b1df128a58ec4ed50a54689ca', '\x01aa9544f9ca46397b2b06be304788054d531b9450bf0c4315024ab7c2ed97c348eb670f00ec2ab215d5b1433349ecffe16502b91b6bf913b970b8264c0e0c99c5', 'bf85a04afbe9c894e9abef6590dde349', 200, 1, false, '\x6ea7ed6b39a80b81', 61, '\x20be3b8668fbf03d9651f677816db74b5f0a68422cb433d5f8bf8c30ad53502d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 212, '2026-12-17T22:30:24.001096Z', 'bcbbde3930dd5e17', 'legal_versions', '\x4f546b3489f7aa0a912a5b23bce8134de8799ac467e6ac6dca6a09c54d1396d1', '\x01cbd8580d3286501c58073a388d2eb31c846297471ad68e99e511268d0b436618ced0eed1cfc2d2a73b3c82979e9bb857889a360949b3d292c009387bc6d6744f', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 62, '\xe567138696ead19df4b612185f605391f64289c650b834abc00852e7b7fcb444', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 214, '2026-12-17T22:30:24.013973Z', 'bcbbde3930dd5e17', 'legal_read', '\x4f546b3489f7aa0a912a5b23bce8134de8799ac467e6ac6dca6a09c54d1396d1', '\x010ff409bb5cfd2222cb29262aea13638df160af11e29eaf4329a3b696ebc42a8c06320f3debc86393097bfdbf219d890aa6d551b927dadd23d35b3f650a80cf2f', 'eedd2ffedcaea8a07fe5624ccd8aab09', 200, 1, false, '\x6ea7ed6b39a80b81', 63, '\xcd9d8c6f33a927542622713dd31325803c8a4a17c7f98e47d22225f5c4cee20b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 216, '2026-12-17T22:30:24.02391Z', 'bcbbde3930dd5e17', 'legal_versions', '\xb02fe18a433f86a2c34b4e3b1965fa06c4bab436014c98c77172c7f83507bdda', '\x0157b77cf0cbfd52537462d7644bdd980503b0317169dd14d7100dc97df6e3f570e53c38bc07b387f92873f6f107bbbe46133adac9d8311e2f2901e47d249fe568', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 64, '\xc30accf6cd41af7197facca23dbf77defd7fcd6b3298578401e9b8e482361493', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 218, '2026-12-17T22:30:24.033203Z', 'bcbbde3930dd5e17', 'legal_read', '\xb02fe18a433f86a2c34b4e3b1965fa06c4bab436014c98c77172c7f83507bdda', '\x01ffd458462917ceaeadd78ff03751f01aa5eb882cfafd046c92e18911e48dc9bd2570de6da4b0fc1d3b446cb6b031a21bdbd45e87b8f06c1fecbae255832763d5', '4fad5e7852e6a009f8353bafba18525e', 200, 1, false, '\x6ea7ed6b39a80b81', 65, '\xbd3456d478e963f4bbe0fdf83b93aaf7c95a922feb11cc5f5e7f545b77a88c7a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 220, '2026-12-17T22:30:24.046343Z', 'bcbbde3930dd5e17', 'legal_versions', '\x9f4cd7724c68424628650b177a4637761e9a7699009945e6ad182adb9c5e3c20', '\x0180ab3ddf3d7157556b260623c46be63d342b757c328527c810ee59d9713776060e19448102e61777a76eb19ed178ea4366bc25c6293e38e15682405788466880', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 66, '\x6d8753d5f148395d3563670b280fe89e49f9766d704d7ea8be95bc105e1b8dff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 222, '2026-12-17T22:30:24.058485Z', 'bcbbde3930dd5e17', 'legal_read', '\x9f4cd7724c68424628650b177a4637761e9a7699009945e6ad182adb9c5e3c20', '\x013a02e2f78564c3743db0824938de11dfd19270d0a3a47cca38535590e2c20cd5fda84d07fbb5a46c44f79742dfca5b2290642fac6cc45c339ef029da3b4f146b', 'c5c6dfd92d3cd27d1375405b9407b0f8', 200, 1, false, '\x6ea7ed6b39a80b81', 67, '\x58d252ac18685986769eb4941b8ddf26a669d1d2a6570c5a3dcbd12e29301c96', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 224, '2026-12-17T22:30:24.077943Z', 'bcbbde3930dd5e17', 'legal_versions', '\x37baf6f0b33e75226de69bf743b3441c1d59bc0e067c289a6b5ac159d8208f4c', '\x0187928d53e360b9fe3dc83b4badfe169621326a4fee6fcff29c9f6d6a416ea6e1b9af59e6742a778481a37b36a23589849962eff14970d0b9ddc80d95cadb03dc', NULL, 200, 1, false, '\x6ea7ed6b39a80b81', 68, '\xa6c6b17b3bd9e9c5f03f8dd6492a69e4199400327b9b19dff9a3d3a34bb8a550', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 226, '2026-12-17T22:30:24.088003Z', 'bcbbde3930dd5e17', 'legal_read', '\x37baf6f0b33e75226de69bf743b3441c1d59bc0e067c289a6b5ac159d8208f4c', '\x016e1b42bbdcceac18dc258bc9318362a0615b27e992856fd5b6c77f9e41e22914cb997fce112ea5154f3c634cd7e95b752e86ddf87cbb83ecd475104ff60defd8', '1a9f7d1d5691c94bc6ecf992c9362740', 200, 1, false, '\x6ea7ed6b39a80b81', 69, '\xf990532e75b649a36b49fb9d6980687db82e6e8f08f1bf44368ba89107c5fbf7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 228, '2026-12-17T22:30:24.098333Z', 'a73b735d32457997', 'legal_versions', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x013a93ffad0b1cd68e829edfeb68e174b8b6c97f00036628e603e4598500fd4231dcee4ca929a2e2b30d2245ad39bc0a200adf2a9abffac6ac424f8dae2f7994bf', NULL, 200, 1, false, '\xa524add7e56cb8ce', 43, '\x8ea6cac531b2cf510d41c971e774f8336c388f0f88ee1a414449d5f70b1616db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 230, '2026-12-17T22:30:24.106473Z', 'a73b735d32457997', 'legal_read', '\xda6ef45fda94221df55d2cb2090c45a33a6546485020cc75a5abe6e9b77a7377', '\x013b0096bc467a2108fe5e3c1f1b9bc41d3b29dd41da138f3ddf295ae3a3f341164bd0518c22b68d20726abc4c28abcfb3fe8ae06d76845331a1149ec1be5c8679', '03f2f72f9b0caade2ba2cc9ac0a7151b', 200, 1, false, '\xa524add7e56cb8ce', 44, '\x409d79a0f8dbb42691c083a2279ed1a4549eba269a7f959bfcef86a2c8fac479', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 232, '2026-12-17T22:30:24.117816Z', 'a73b735d32457997', 'legal_versions', '\xed6f3cf5ae17a2e9ad5d8abc19089afac094c21f38a6c0152f3bec4b57e8147d', '\x01105b72fd43210b4070726fb0703268d3e5c0c01642fff7478e34df1200a17fd3912d42306d885e89f813949b124b4c20fea7bedab6102696ac45e84df662d339', NULL, 410, 1, false, '\xa524add7e56cb8ce', 45, '\x9e4b710306e3030f75a9509da358e56032ddfab51fbdee4fcb6c6166417d0d21', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 234, '2026-12-17T22:30:24.125101Z', 'a73b735d32457997', 'legal_versions', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x016c55ad2d26333dc78cb96d2d1a286d101a259d168f05bde1ee056295771c599abc658a12da9f1051a8970bc8dcaee981773aa0ae8374689ba21371476a35db50', NULL, 200, 1, false, '\xa524add7e56cb8ce', 46, '\xf305426e31ac2d494ada53e6f436b70c746bf15be21c54622696c7aa4a2c9bd7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 236, '2026-12-17T22:30:24.133426Z', 'a73b735d32457997', 'legal_read', '\x9461dec1eae57f39799dccfc375dfcc3a6c50fb4e965dfd57e13ceaa40c1bab5', '\x01eb95fac986a793439ca831de61eb6fd1aed0c9bce545bf13e6dec2fa05fb654f65f87903126477bca01e1db9258c8ddea333fa0eb584fbe558535f33999b94d9', 'b88c8da6b8e6558a0e3ff487a8eccc53', 200, 1, false, '\xa524add7e56cb8ce', 47, '\xc7823490b6a47db4b281d697cdb7cfb7f9a492bfe86d38cd6e66771f81eda324', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 238, '2026-12-17T22:30:24.144301Z', 'a73b735d32457997', 'legal_versions', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01bb7d95569a75467ba417b437f3639f398f69f110d859ebe215a937865f94cb1a4054915372fc5acd8c0ad494c81eebbd1cf01d6058a5a16c0f125e2ce33dfcd1', NULL, 200, 1, false, '\xa524add7e56cb8ce', 48, '\xed35fb1637c981e1a5637379b8e879ff12ae45bcd4f1ce14435dfe7d5f44c9be', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 240, '2026-12-17T22:30:24.153325Z', 'a73b735d32457997', 'legal_read', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x01fdda2d647057ca07b43364863f00be42342e1179b6489a446ffe70fbddd9cef2d76b4ba0eadadf2d662bea1bd324e4951b3df371f9fce45500688a69d7f6e1b6', 'e9534779fb5a01f7d5555afb6f647176', 200, 1, false, '\xa524add7e56cb8ce', 49, '\x19fa06338cbf9b53162c3ab8e8d18946114de6e077d625e7ed10f94ddf041679', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 242, '2026-12-17T22:30:24.165431Z', 'a73b735d32457997', 'legal_read', '\x003d48b477a4f35eb230df239ea51a7578a54e8f0af20f200aff26017f4136dd', '\x0122f6f723389690a6dd56868a4859c702004b4fea30e3e8b4182134d7ffdeaab6a63b0e5c7b614d8f4e88e97d10833194b6396d853123bf3ef357afb358bc8500', '927c45bc77744652ec58044936c6a9f8', 200, 1, false, '\xa524add7e56cb8ce', 50, '\xa231ff8c56881a72a4cb2bc7ba1ce3ed69af7dd9b108c39e2f2e5aeb087e34bd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 244, '2026-12-17T22:30:24.176174Z', 'a73b735d32457997', 'legal_versions', '\x2aecf8dfa0c8ede07fb3a94536d89ec2f8b3643f91152260130ecc5adf4b8576', '\x01ee62f1d0abfb6689aa426e9d1c76440a68735acb4354fff53bb9f80db2ef58826ba529319d68c7c6fa6135fc823c293ab796d9b2e9197de22a657b01b5982cf0', NULL, 200, 1, false, '\xa524add7e56cb8ce', 51, '\x314b92e9c0a9f23d2d47d00dabbf2f847623930464849facd4627d1e85e96720', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 246, '2026-12-17T22:30:24.185724Z', 'a73b735d32457997', 'legal_read', '\x2aecf8dfa0c8ede07fb3a94536d89ec2f8b3643f91152260130ecc5adf4b8576', '\x01de8205ec564b96d1b76ff083d8e09d5b9ebbb9dc1f2fafb9f11de8757d16cf26e27ebdecdc7dcf42b3ad58220ab2cafb095b437c9aac041bcd91efd811fc21c8', 'a1c0e0bcafc39eac2c88f14db7fcd90d', 200, 1, false, '\xa524add7e56cb8ce', 52, '\xccc4079043350b981c2b496f9789df709578b642deeb641c2e354e8caf377f41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 248, '2026-12-17T22:30:24.197145Z', 'a73b735d32457997', 'legal_versions', '\x7bad0b4494050c68721abe5ecd0dc78b3c72cd9e05433800fcfb14976c60e6bc', '\x01d1f6d2688a7c54f2ee1b257bafd9886641a7bee0ae525d0423706972951134688d26e3b7f3c7fecfb90a65791110452305cb22d4f04ee9d666a7d2bebe699fd6', NULL, 200, 1, false, '\xa524add7e56cb8ce', 53, '\xe7aca8107caf7e92b25709bb3867cd6af65828704dbba2b5399afc13a0e0bd90', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 250, '2026-12-17T22:30:24.210743Z', 'a73b735d32457997', 'legal_read', '\x7bad0b4494050c68721abe5ecd0dc78b3c72cd9e05433800fcfb14976c60e6bc', '\x01f18b881efa2e7ddbe3ca4804ef4136eb7a544dd6682df4dc70d96e7a588fc8eac3e8f174b321eba14de9b0bcfbdd684f7c5eb33cca16d4103e6184b83a90f8ff', 'a12337a8112675fc7ef4418fe2ce72b1', 200, 1, false, '\xa524add7e56cb8ce', 54, '\x5fb005e4386b076137005e9e94eb7fd994b311990e12d4c671c95b2825919da5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 252, '2026-12-17T22:30:24.221143Z', 'a73b735d32457997', 'legal_versions', '\xc1ebfde617ef8a3c97ec2f16d31d0b3810b582fa7930bd3e41e9e82b4439a591', '\x0143f2823ab1f2210d55174ba92c098385c4f0a8f2488a6d618356a087755a19b9afa6cfa041820ffb6c0228af8c32c11eabf93b46a05bb2a9f391fbff9b1d5ea0', NULL, 200, 1, false, '\xa524add7e56cb8ce', 55, '\xceeb170027b871edeb841cf3f2951a651a1b23d437f251e2cab820cc915335e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 254, '2026-12-17T22:30:24.229396Z', 'a73b735d32457997', 'legal_read', '\xc1ebfde617ef8a3c97ec2f16d31d0b3810b582fa7930bd3e41e9e82b4439a591', '\x013710156525e51f7862e9045567e63c82efb90bfd09a22a41aef3c38893207003d57e2266e3df0cdc757ef0edd342569a61495616e3070f1c94eb6b0ff93b85c4', 'c362dba21bff82198d3655af7fe882e1', 200, 1, false, '\xa524add7e56cb8ce', 56, '\x398f4a7fa7c45703df1675b75a7fb6d703a9db7b2cc2936241117a25bd6d0557', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 256, '2026-12-17T22:30:24.241679Z', 'a73b735d32457997', 'legal_versions', '\x4ce049097b53f30c93583e44f45210e4763a27dbeb1e61a8e6b51259b7798fe8', '\x01e77b2c8285ece572969a32f87fb361f9eb4965ad5263702ddc59a8ecf7f5f78ac2f245d8335d2c093e4ca5d3fc14650d2154613279f121a2b812d0591be8631b', NULL, 200, 1, false, '\xa524add7e56cb8ce', 57, '\x2779480a5ff67f5cf8a662e5e03042bc2d68c0951000c720f855a9ea5e30f57d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 258, '2026-12-17T22:30:24.251509Z', 'a73b735d32457997', 'legal_read', '\x4ce049097b53f30c93583e44f45210e4763a27dbeb1e61a8e6b51259b7798fe8', '\x01fe04b2e3e4e1be8d5a7977d315953c3657669b0a09cfe69731b285b73e1ccfe7a38dfd55709350838ddb892c2f90f8a4c3156e9d0e43bbfb76cc9c3762a8844e', '5e163bb1b3f6fbb7ff21124342537016', 200, 1, false, '\xa524add7e56cb8ce', 58, '\x3470ad77a89c403611236e8094c6f880e15f6f6289f44f7d27f64677426ee916', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 260, '2026-12-17T22:30:24.261968Z', 'a73b735d32457997', 'legal_versions', '\xdc792837ad71738113c4a7d2c6bd55f1f03c25053ebfa927d4664fa895b7fde0', '\x01b8223226cfc3c676de2f82a2876cdb002285502182168eb3240d80b0459523d03a70c3430bc10f83863b8f17fa1f51acee11cc13f8508b79da751a36f1ef6626', NULL, 200, 1, false, '\xa524add7e56cb8ce', 59, '\x74261fffbc9ccb2d846a70e159774d9e9fbb7a4c3fec28b5421d55b1ed69570f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 262, '2026-12-17T22:30:24.28067Z', 'a73b735d32457997', 'legal_read', '\xdc792837ad71738113c4a7d2c6bd55f1f03c25053ebfa927d4664fa895b7fde0', '\x0130756d6db0f9a0575e028cc668413523efb603fe6f472bbc630a65242b40eeff231e1656e0f07b497b54967cc038b0b4d7c5f7e7d8b49ffbacd5400fac568628', 'd0ff4e0a57ea4f14fccfbc9b83b1806c', 200, 1, false, '\xa524add7e56cb8ce', 60, '\x28a89e762ce44503f33c68208b7868039d2ff79153d04b02998a78ab58f6751c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 264, '2026-12-17T22:30:24.290296Z', 'a73b735d32457997', 'legal_versions', '\x9bfc5246928eb97e4f8ed5b3b2a4d977cb367132dfb99255c09686907f7e5c76', '\x01bb2116039712df9b32c7d78b3c202f123056790dd09e477dfa960c7785f80b767c7228c2cd646b4033d147e65f8d9bdfa54fe0579b30a3661647c5ab88fe5d3b', NULL, 200, 1, false, '\xa524add7e56cb8ce', 61, '\x4da08da405b149fc888ee2d32eff16c5b2047b27d8af8cbc89aa348bbffa13e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 266, '2026-12-17T22:30:24.298167Z', 'a73b735d32457997', 'legal_read', '\x9bfc5246928eb97e4f8ed5b3b2a4d977cb367132dfb99255c09686907f7e5c76', '\x011b91d1eecc10c517743d7afdf08cfaeaa4d376df76dd06374f1b487adf59a1b6b3a50eaef5cb39e93fce47750d820625cd8ea17f6135645ba5a46c2b2f750b7f', '6461112fc69fb5360ad785e93a80feae', 200, 1, false, '\xa524add7e56cb8ce', 62, '\x5161edc30e8a90e1dc3e9446895980b60e71d3313ea49e1a6e4457a7d1ba3fa5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 268, '2026-12-17T22:30:24.31119Z', 'a73b735d32457997', 'legal_versions', '\x245c6db299f7eed83572c3bd2bfa3958804be6e333e872b1e37d6aff8e077150', '\x01c80837d7d14fece428ba1fa9f25f18bb91d36702cb3c8e305f298e288bfb11ff1c0033475fbd9000f4e86c7d004650fef94c8ff75caccec7c03479910d65284f', NULL, 200, 1, false, '\xa524add7e56cb8ce', 63, '\x97cb58d86a0b9f523f5b347fc59d24e5019a02b2c435e1dd17804add4a9aa128', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 270, '2026-12-17T22:30:24.32002Z', 'a73b735d32457997', 'legal_read', '\x245c6db299f7eed83572c3bd2bfa3958804be6e333e872b1e37d6aff8e077150', '\x018057992c69f28081b67581150291820fe9544231b164f9a8095c630f988a1a2147aabfb88c8eb0f9ae2fc17ee45dd68431e22ada4ae670e749d8ee0b79bccd18', 'f9c675de0679b4ecf16ac15be418a9c2', 200, 1, false, '\xa524add7e56cb8ce', 64, '\x0d3f473da6ace27cee80c7b5c2c9d8a94412b44f0f73132696f3bd9516497ef6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 272, '2026-12-17T22:30:24.335213Z', 'a73b735d32457997', 'legal_versions', '\x217ebaea623c7c4dddc2a25e39ee3442f6989823f55e008feb19243d82ff3f86', '\x016398aa3221680f65c2f636c3e7daaa825ebed4d82034930fecefda986e65272862f32131080c0017421b0eaa85eecd1c0c2815f33a50748fc9cf71f0383d9802', NULL, 200, 1, false, '\xa524add7e56cb8ce', 65, '\x466949f4bb3cd3ef99082b2da4b69fe99618837e92d8b4a5b20462596c37383f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 274, '2026-12-17T22:30:24.346421Z', 'a73b735d32457997', 'legal_read', '\x217ebaea623c7c4dddc2a25e39ee3442f6989823f55e008feb19243d82ff3f86', '\x0113aaccdf54b7aaa800427ea8a4486e1228184b0091ba1a9d34f440ea5c293e742e78cf990cf454f22f08f9626745d561f9afe7811b0d54595a3ea6c0d00abfde', 'e02adaa537aaae33c404c410ae5ae90f', 200, 1, false, '\xa524add7e56cb8ce', 66, '\xf03c80c54e511eaa6fba12e3d085489796d7255220a474431295df3336529d4b', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x6ea7ed6b39a80b81', 1, '\x0173ae60ae78e8a7a76130e5063a773bb0c6aaa6c10c37554fb3806f572e4ecf4546d501fc8ed756cd204c8385afd7d3d64cc1ed647153b5fd7ae03dd8');
INSERT INTO vcon.audit_key VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa524add7e56cb8ce', 1, '\x0106d08b1bae5919bf050886db8dbcf97ac7fd54314aae00aefb7769b92b58c9dc40d61247eefd3b89f92a9c62e6fddfbc7a19bec5fd49e56b4610c8e8');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xc663a26630e16c5c', 128);
INSERT INTO vcon.key_use VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x6a57f8e386aed7da', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', 2, 1797546622431888000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', 4, 1797546622786468000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x9d996cb00b5f2ea2', 2, 1797546598972802000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x24fb5b430162d809b8f3e95d7bf6ddde', '\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x0169ed287b20de7e28a595916b7b43d54379e34acd9cb0ffe73eb45bd2b4e6ab671dc2', 1797546613403832366);
INSERT INTO vcon.membership VALUES ('\x75c11911e3198d2d7452f544472d857a', '\xfb349a89c7131a1d1fb668a349eb0ec3', '\x011ccd18b4c2a87bcff88aa42628ba042ef9475a9c79dbbed50dce33c89bb2749285651a', 1797546615042152452);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', '2026-12-17', 12, 12, 7401, 1797546622425238587, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xdb91281cfba78a35b8f347b444846e7e', '2026-12-17', 10, 10, 6237, 1797546622632811250, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x44668ae53db2a78b', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-17 22:29:57.364488+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-17 22:29:57.398828+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-17 22:29:57.406642+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-17 22:29:57.407157+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-17 22:29:57.409139+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-17 22:29:57.412316+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-17 22:29:57.412845+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-17 22:29:57.417084+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-17 22:29:57.420933+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-17 22:29:57.421428+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-17 22:29:57.422458+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-17 22:29:57.426013+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-17 22:29:57.43205+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-17 22:29:57.437526+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-17 22:29:57.439936+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-17 22:29:57.445714+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-17 22:29:57.447076+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-17 22:29:57.451568+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-17 22:29:57.474554+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-17 22:29:57.475199+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-17 22:29:57.47564+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-17 22:29:57.479659+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '0e1ef4e7479ca5d8e111727fd62f0fb1');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xbd23a0cdc8ae3e6bfb81070583804e0236db8452184e6865dabc9e28a15af357', '\x01c9d0b049cbf5614db4fc86c9ea95119375d702b4e5795a918f68d4b81844a43fd41cf16e', NULL, NULL, 1797546598992543000, '\xc663a26630e16c5c', '\x012869ef3322ddf811462fd12f71b09f6a5611b485452e2a88d3c7110f0473c65acc33fbf1486b696781d5e4d461ef257d712707aa7a62fa717457d9d3', NULL, 1797546598992543000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xbf5015af06224d3ebd33e74febddb8534361db5eb01f2854a734adca3031a05c', '\x01ebd014dfc83a2156a1b394778333753b2b91d9134a1d59374529f60901ba979dc7f1f668', '\x01f8d08ca23876c982e49b313a1c597f56d19bb7c168982a81ca6a7aef4faa', NULL, 1797546603536719000, '\x6a57f8e386aed7da', '\x01dc16b4e09e51d5773537140b8fc3a158b0be5964915704d9fc37b7331eb330d10b5372935071aff27bef9c8c104e459e0cf96851f591e0d2f017ebaf', NULL, 1797546603536719000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x1ed506ccec28411d');
INSERT INTO vcon.tenant_catalog VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xc1d6f6fcfa71df4b');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', false);
INSERT INTO vcon.tenant_lock VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xd56d6b1b5b070a4fd74d94e41758c4a171aa821f7812a6f558a15951b60c1b38', '\x012d02f892a68b9cdc2e1347779d1b74c0c0727da40bcaf9d8c17cd1e7505128dbbaca6582f8493dcaf15198d5', 1797546617564762000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x24fb5b430162d809b8f3e95d7bf6ddde', '\x010025c12f37e5a4ba728304327fd121004ccda4e0acafe3bf005fd1bdd38f6256db24adf7f4864b4007a9', NULL, NULL, 1797546610512107049, NULL);
INSERT INTO vcon.user_account VALUES ('\x75c11911e3198d2d7452f544472d857a', '\x01967ac758754078dfb9df34ed8ff90f26a681a6150a2df2d76bac4b448097da499ff9f03950c533b259c3a6', '\x40f26367f68eb0b03ae3b8668d71acb73d9e01c41213230e504c34a23b7d2956', '\x016d4efffd1c7cddaeec4ff643e8232d027ff66d7a539859debe71a4d8effed2093cdb663c701620a5a4635d672838e58670a0f53637c1d685d7ed02ab866bd1', 1797546611922598516, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x1fd1ecacf0e89363c8546275e3d79d458a086e627a2143a296bdd0857898efcd', '\x01046654e2bbc52c1af555807951341619c152d30d845d6850e3650f1d70c6cdf5be25a647aba51db0a1e3a7f7', '\x5c15b6ad47417fdb43f76bb541dbbf71', NULL, 0, 1797546617162561000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xea26756db24d06ffcdcf2bc49ffd3339bfca155c921a885b58a7a1366460ad28', '\x014ce0f632370850639ef8eaf23b486f62b999bfda804a1d9ffe979e883626d2d8de8cdcd8370f330cfcdbeaaa', '\xbf85a04afbe9c894e9abef6590dde349', NULL, 0, 1797546617182504000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x20c53c69291c54e90bedc373442d1119e7d9225eaffe2322b3e0c7d971bd36ac', '\x012649a0d8fbf0e9ffac91b026a12810cae077cf0a46b5aa4000ba37495fe33728d43249fd3069305819da0650', '\xeedd2ffedcaea8a07fe5624ccd8aab09', NULL, 0, 1797546617204148000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x604e20e95721fa826faf05bfbd1dc5ceebdc9c470ab818e5523818be030e00f2', '\x015b0f78f375cfb104509d2d5f75b5774e1a9d69b35f9a217caf4bc9fd9735ca5446446076385ffbfa5f312712', '\x4fad5e7852e6a009f8353bafba18525e', NULL, 0, 1797546617222704000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x1220bd7173a90a1039b2cad2a6426447639d88fdf742ad3e7fb0441899873c0c', '\x0122270311c8810c4dc9265a65dfb7a7355b18882ba91cb692f5e5496143b16727190b48c987524270acb883a0', '\x50cb830b7cdedc533be48f81198a402d', NULL, 0, 1797546617049393000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x76647e498aca141cddc53442a5bce8ddd227f6eac6ae9e236017abf9f8ea5cce', '\x0199d1e2384e96f2d065fcb6f186e75881872c8886ccfcd7160b0111c342c94be6b65adeb23e7eb880d2811b5e', '\x6242f297a4750303251db19d36b0f0c3', NULL, 0, 1797546617070172000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x58d15020890860d8a64b1a8244b77b6980c3d355e8b8fa289083c6e683b9d96d', '\x01ff9e0f6cbc96994dfe66d3183c11e1ecf20251c46e6b9a20c25181b7d38fb486b734138414e8c436e10f4df2', NULL, 1797546617280143057, 0, 1797546617091006000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x4912b3606e07b55e144aabafdc1e6f753be854302ff338371eddff36ed4fa5c4', '\x01c98a3746b283b793ade30a43d2112ff606aa267616c669d62d1ed5c4dd3c555e946e7e593dd3a9f3f05739b1', NULL, 1797546617292075744, 0, 1797546617113632000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xb851303d17bd4981308be7f63820b65ddb7958d707812485477d28cb6ead761f', '\x018548a6295d5bf6c3c7230d03145ba81acb65f0a903e0545ee2f0ca9133e033eeb917cf98d32017ad09bfa14f', NULL, 1797546617311403631, 1, 1797546617128929000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x2b14fe53d0833d836f99daaf952b45b46216c8151c2402ba528d2ac06db59671', '\x0197a02a8981b5467cf670990aafc4de831cf5c221f275f106a8829c45a92820b17d591b403bb698235c20e0b6', '\x6fb78426bad95072613b56bf96af509a', NULL, 1, 1797546617145796000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x51d9cb58be5d5e479ec75ad61a6815e3f4c16b3e374b517628767ad364280174', '\x017e3536ed0934c81468238c3c526346466e4f170da3137380932922af1b5c9d3e6f8a95ea82f0f2f60ef8f768', '\xa1c0e0bcafc39eac2c88f14db7fcd90d', NULL, 0, 1797546617421698000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x7830b741ce1634f8afad39bd08fb592a61293b24bb369e8867fdef5f8755f7bd', '\x0154dbb3d48b64403ff482358917d5036e42ca246dd5a94f2fefed4bce4b19b45f250a18d47ee9110e5acdfe4a', '\xa12337a8112675fc7ef4418fe2ce72b1', NULL, 0, 1797546617443292000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x8c044b81449d37fded182dee3d58d5b5fd9face10d07bb86aaaa3e08ba859952', '\x01eff330a6d8489b9a3e9e9f50cb9f06af7c269134ac6eaa36ffda066183233b2bdde33a3034372a4c2fd8ed98', '\xc362dba21bff82198d3655af7fe882e1', NULL, 0, 1797546617464043000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa2e91e5e325f5a205f333a2e1424d284f65844f60f3960a70a152dc00cd56024', '\x015553b93931007001719cf55765f977cf30534dd5894fd21423815416633c512cf4f37479b10ed8f3a0060568', '\x5e163bb1b3f6fbb7ff21124342537016', NULL, 0, 1797546617485267000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x8e6245ed6e26415f4487e3705cf17b3de968edda4b853a9e1d2ae439395b9383', '\x01d81cf90c03a9d0ae64a4c263e6afe05370c8ec206374068f2bb0115531aa3cee039aff32bb2df41e54150f2b', '\xd0ff4e0a57ea4f14fccfbc9b83b1806c', NULL, 0, 1797546617505208000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa86f138814eed585c7b6500c321c6d25a4ea3cc1ff40a6b56b68eb7a41bc6c68', '\x014fc57b41b4c2a28ea910aaefe0c1d0f9f953f67cb1080f85e29427af21bfb0d750683bf8099a496168cfc96a', '\x6461112fc69fb5360ad785e93a80feae', NULL, 0, 1797546617529740000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa2676df477afdc123ddc4b7db93f583fbde3d204bee383b7f4702059ce7af01b', '\x01b9cf43941fbc3205da04054c16334fbc14d189b7cf740675f8130a333efef70e438f1946b7e3dd29e31ff7ed', '\x03f2f72f9b0caade2ba2cc9ac0a7151b', NULL, 0, 1797546617338677000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x431bb3500be6baff78551a56ddf2bcc743eeeff3043a8a6074a90f0d30fff714', '\x0171a21c6057c4010c295d2c5502d6fe558c38badff13c57bb356a2cd0ff825a3dae5fbe2da849d26f8d22bf68', NULL, 1797546617609240241, 1, 1797546617376688000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x776d8ab29220545983673433fcbcdd1dd7767706937eb8f5880b3adc38b27c5e', '\x01880ec82ae35d8d0569d0dc432033d9cf9234470f2488dedfc49e79e4b004a51c9e2a22ccbb60751715c69092', '\x927c45bc77744652ec58044936c6a9f8', NULL, 1, 1797546617394854000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x745a74ebd34227d44b8b5b8a5a528e807e4b969bd340ad92aaf57bd449dfefae', '\x018d11f21399dc060eb88004aabc2607d42c7ad38eb32f84a68752f3ad9e84cd29615e42832a04eb88308b3f0f', '\xc5c6dfd92d3cd27d1375405b9407b0f8', NULL, 0, 1797546623755112000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x7e2978f4636ac181a10db9a577442f0285800b505ce2a32eb027aadf04fdb709', '\x014ba16955c01d3621c02ebb955a20bd1d9f25ceed35c3c1880cf5259aea4b75a05918aeda66c62e210d271a1a', '\x1a9f7d1d5691c94bc6ecf992c9362740', NULL, 0, 1797546623777113000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x2e706e41cca01535877e97db26626972479b1f1796018384b13547bd91f463fc', '\x0157378638b231fe83438ba134ab462e433f335de23a96cd76418bce7825ced5bcd31d51b80b4b3a560af3a35f', '\xf9c675de0679b4ecf16ac15be418a9c2', NULL, 0, 1797546623793240000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x4319e3c96a725e1f2893fa563c242977fb49e9a43ecdd1a88f88f925db6bb16a', '\x014abf6b3ad360b9e5903254afb9f815063948a8a2fb781631dd48f1ccdfa469e366de7ddd0da07df984a5ee0f', '\xe02adaa537aaae33c404c410ae5ae90f', NULL, 0, 1797546623809869000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xb88c8da6b8e6558a0e3ff487a8eccc53', '\x431bb3500be6baff78551a56ddf2bcc743eeeff3043a8a6074a90f0d30fff714', '\x01838f849b3b479ba365ab55851b42b36cf6c71b052288fc9704d66cb057006fa5cfd2dc4b', '\x0137dd8aa529003b927710f785c4685e0f70e30ae5380073856106d35e77', '\x011ee21b682cd2265b11256b07916298588c69169749c13d3dc789de1e2ed083d2b703c812', 1797546617376688000, 1797546617609240241, '\x6a57f8e386aed7da', '\x010560628b5e55fae5542f5e95329c9867e3c2583e079387bcba2162e1387a6be40bc6cd4ec6b364fe285fc0f685b58a97c3c7014918aa36466e701363', '\xdb91281cfba78a35b8f347b444846e7e', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xe9534779fb5a01f7d5555afb6f647176', '\x776d8ab29220545983673433fcbcdd1dd7767706937eb8f5880b3adc38b27c5e', '\x013200771e4d2fe9b043e1661c8d742f77b23b70cce26eab4d9c7901fe424785ede5b3573f', '\x01b4e6a2f05c6b1248340e4d83d1bc5494dffb13cf25a0aabd4146010279', '\x01c2ec98c278cc9de1bafa74833fa1792490a1558e79c2aa38a38eb6d914e705716984c828', 1797546617394854000, 1797546617647254000, '\x6a57f8e386aed7da', '\x0144944c69da073e988fd9c5b905cc8ebc6d7526ec0a93e1a529f9eb501da817357eb4a4722d49ad9f7e6c46178d0dc8e979d51fc31f0e5b138874e193', '\xdb91281cfba78a35b8f347b444846e7e', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa1c0e0bcafc39eac2c88f14db7fcd90d', '\x51d9cb58be5d5e479ec75ad61a6815e3f4c16b3e374b517628767ad364280174', '\x014ee8aeb82c13b66b9417d6dfb64c9b10859171687e6bde30136a2285935e6ab6cd405538', '\x0199c032255a9209f6a80d46b32cfa1e381c11d02d521ae8b32b01654d30', '\x016717b6f0f902f6efae73aef388c3440185af0fc944ae109aa19842479b5749fbc1a3a405', 1797546617421698000, NULL, '\x6a57f8e386aed7da', '\x0155fbc1429a5b12a04b539af7470756fc3ffcc48c2675f1203c191065d830da55478fa63d6293c038e68d1a12726b8cb8dc9ba696615ff24674ff6919', '\xdb91281cfba78a35b8f347b444846e7e', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xa12337a8112675fc7ef4418fe2ce72b1', '\x7830b741ce1634f8afad39bd08fb592a61293b24bb369e8867fdef5f8755f7bd', '\x01bafe3b63c4c09a9a98d26c990ae70da5a6c85b677ac62d957572b07edb804dc1b061ac39', '\x0124228492ae4ef33d4ff0eed725820c4ec6aba006a43bc5bca71fbf4963', '\x011abb9bdb16452a54dcceaa5839ecdfc62efa0ddf31c9da91b18fa29247be69d0b9f57eae', 1797546617443292000, NULL, '\x6a57f8e386aed7da', '\x012a1da062f199428e7563f2196f4af2f91a7fe5463bb4733119818da72d9c5d9aaf05f7fa8ce9bbd0c49e4db9ed89a1307cff93888512e9fd44016691', '\xdb91281cfba78a35b8f347b444846e7e', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xc362dba21bff82198d3655af7fe882e1', '\x8c044b81449d37fded182dee3d58d5b5fd9face10d07bb86aaaa3e08ba859952', '\x0115da88c93dae4ae16d624b5ba2ef2119e27d41229a73a8c7a8508a860df8212f893bfce2', '\x0133184618a3f014a32e9c8be0e7fc7faf3f0fb79417aef966ecee4abc3b', '\x019cdae18e7e7dbc7c2639df61279db89b3f14ce842fdec46f8da520605dcef45ca4f0edc1', 1797546617464043000, NULL, '\x6a57f8e386aed7da', '\x0196ffe1452ca8239816f7197301d7317e529dee22da08893e2824a01a8f84868ef27f052d69f8ec573e69d150ed346bf1bb04da6f99bdc45377eb454c', '\xdb91281cfba78a35b8f347b444846e7e', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x67e4700f7b1c39c1f1d68d877bd24018', '\x76647e498aca141cddc53442a5bce8ddd227f6eac6ae9e236017abf9f8ea5cce', '\x01b5bac2a577db900e8f778373b3d03b63033711a73bbff7d6f2ff32752b6eaff102ca78f4', '\x01dec8a02d4c4215f0e40ea82b5446092a4da46c0e954ba7c3f0a3912282', '\x01d24d57ec7f80169c7e6c23cab2002b388393e326b8e6ee6b7fb93d3758d76b0794d87f11', 1797546617070172000, 1797546617265885000, '\xc663a26630e16c5c', '\x01c93b562c81efa5e0e1b50333955e3aab576c729a69b5bf858c3361dd7f30ef21a75376c06b9268336eb1e7246748d41a15c422b7e1ad2ada20f71a43', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x5a02de88761e3b3c1ce5b9cbd5f19eb1', '\x1220bd7173a90a1039b2cad2a6426447639d88fdf742ad3e7fb0441899873c0c', '\x01d594ef68a92114eb78c5dfbe21974810f0365fe33456f791aec7c611bdc8a590c14475d8', '\x019de02578b81d96b77fb5c8c734493e0f8d369e7e0ce0673e688c068c06', '\x019a7d05f27db5e9e2e567e6a7e4a2d47cfc8fbe9a34484be18dd6da1227866c412d40501e', 1797546617049393000, 1797546617241703000, '\xc663a26630e16c5c', '\x01323a52b0676c0e869bd94a0d35720d617541a268481233697cc74fe105d0d0963377cecf37cda1a50d7e3a77236e81e7bcc8eaf70f945b4be14f7456', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xd7811a5358c54019d34484795d491b64', '\x58d15020890860d8a64b1a8244b77b6980c3d355e8b8fa289083c6e683b9d96d', '\x01113475d8ca9d1ad619b28046018c485f7bf3c61adcd4c3c45279429c5ab6211abd1d3f5c', '\x012997838260d763d91e44cb70d41d2f7cf3ff64459cd39974e5c65924f5', '\x01e1d4491ad349907953e34e6ce05240c4c0e9530fdd538f378f0d23c3ed886331e0548c0d', 1797546617091006000, 1797546617280143057, '\xc663a26630e16c5c', '\x0191777e4ff8bb132a87fc78d517aedbb8c4cf2b38b0c3063fbaa9f80e5b556e6cfbbf10e1b7099cec1a4b0b285926c5adc9d215fe1710120d2eb1a9a1', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x0b65bb0fa5225a255eab8587fb608ede', '\x4912b3606e07b55e144aabafdc1e6f753be854302ff338371eddff36ed4fa5c4', '\x01c1d4701199b01c503ec99e30f2a316d7c37ee5edf70f4fadc509674ebf8791110aad1a5e', '\x01d24e6919207a6090ed971590bc8da9c2d005485b7d38dd3fd21d837c6f', '\x0183925bba714f6fa639865a451fe5a627042565f8e884d5d5e552caa7ae757b957f8cf1b9', 1797546617113632000, 1797546617292075744, '\xc663a26630e16c5c', '\x01789b450c0d0907fb8484c72eecbe6f9f5465868184ed67d4a53d7c95ae3250d1134fe230f8b53825e569a0602e1a4c1a2c0252d8d4c8ec275dd2d0e1', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x5e163bb1b3f6fbb7ff21124342537016', '\xa2e91e5e325f5a205f333a2e1424d284f65844f60f3960a70a152dc00cd56024', '\x014f64a14c6fc1899dd4e1f379df612811c27899dafa9d1dc8ebdf52a9f63882854248d35a', '\x010c01815c1224a62c7f20e96cec89241c830db426e04015ca6ad6728f06', '\x013b4b6873894e027c5ce0c75018fbe028e68017dc746cb894d6e68b888acae70d8c69cfc6', 1797546617485267000, NULL, '\x6a57f8e386aed7da', '\x01d27949eab54c977fdc3c7a838ca54fbd4780eba14145bd072bedf9c1c08100ccf09604f136a9d783801236f60ad304e365cde4ba1303679897c052cc', '\xdb91281cfba78a35b8f347b444846e7e', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xd0ff4e0a57ea4f14fccfbc9b83b1806c', '\x8e6245ed6e26415f4487e3705cf17b3de968edda4b853a9e1d2ae439395b9383', '\x01ec0502d49b16f1f2594e3bc2be491944ce633ca962a7717320fa29e594736d37b5626536', '\x01beb15909347e174d14b1ad3b89f0f5b8334a36525e2ffbe83ff0ad1a7b', '\x01e5b4474ba65c706247bd2520b17f6270507a9a757a335f716971976cd819c31dbda86cf6', 1797546617505208000, NULL, '\x6a57f8e386aed7da', '\x01e5d8d0ddff157472798c85fbdd3ba40ede4a8b2f0939ad88299760782f89877759fd5d2de49b2f38a8c310c2dcdbe9b19f358a70ed13591c10b261e4', '\xdb91281cfba78a35b8f347b444846e7e', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x6461112fc69fb5360ad785e93a80feae', '\xa86f138814eed585c7b6500c321c6d25a4ea3cc1ff40a6b56b68eb7a41bc6c68', '\x013058c614166179044dddf8d56ffe53e3138b2a4271418b73fbb7df9c4132432a64fb3953', '\x0147ec76dba523761d45aa06efaa73c23a29600403763275a879a8a2ccae', '\x014235a8879f844fc6de0fea53067aa405ffa6f11b55f76f4533fcea3db9c78c08704e0d84', 1797546617529740000, NULL, '\x6a57f8e386aed7da', '\x013cca035acf83a53d6df78f43082ea866aeb57fe58aa8f6e7a9ca3528182afc557126d6638f7484e7c5cf61861b5d6ab981b2ad68388dec584520ff67', '\xdb91281cfba78a35b8f347b444846e7e', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x03f2f72f9b0caade2ba2cc9ac0a7151b', '\xa2676df477afdc123ddc4b7db93f583fbde3d204bee383b7f4702059ce7af01b', '\x017d9e8d064ca58f1005ec5767972348c15aa6dd2194a226fb4bc29320bf99579cd4c65b7c', '\x013069d94f2ddb7209eab78069652d5e5a111a6e01f7923cdd888601b134', '\x0177f6b6f5edd263416d823e1a64606c70ff34f43135869929dffb22b1d45c9c3f086122f2', 1797546617550502000, NULL, '\x6a57f8e386aed7da', '\x01c8cce3747224d0f0626673b8b296e5c891eae2a4b6982b8cbbecd506e2ed702e592e7bb324c4457043ad95c8eac17cfa0993da1623055e62ae828316', '\xdb91281cfba78a35b8f347b444846e7e', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\x927c45bc77744652ec58044936c6a9f8', '\x776d8ab29220545983673433fcbcdd1dd7767706937eb8f5880b3adc38b27c5e', '\x012691d6658cd6997e15f31ddd57f27ec887fd40ab289e30022530123f2a492d32edc311c9', '\x01c5f24fd12c423b93a0296890f507a79b7233d03ddb54348131a9a1a425', '\x01ca134a69a6a25525e5aa063262b03fdfe89cebb50bf1882c56a9804c4f3ef4cd386b2a80', 1797546617647254000, NULL, '\x6a57f8e386aed7da', '\x011b432fbf109b4cf383f7333a9b44cdbada27bae1c508ce91a054f6777c983689bb607b4ae0560c70126061990201ac812257928292ac956ea799beed', '\xdb91281cfba78a35b8f347b444846e7e', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xc04e228de4e23a1d08390e78cdf41f4f', '\xb851303d17bd4981308be7f63820b65ddb7958d707812485477d28cb6ead761f', '\x01c9da53250ab8a6b8e92ccd580f687ddd1c75767870031323f2eeb9b1537a83b3e8dcb0cf', '\x017643e5bf81f7d662c66f8b20be54770961f3cc55556462ea3dea238a81', '\x01b5ab93f81c5f93cd43569a726b18e8488b531768c4e31ae1264111538d6f07ebd82097ca', 1797546617128929000, 1797546617311403631, '\xc663a26630e16c5c', '\x019008cd5efed3397d25edd5fc9f0ab036f36a4612228181040f494a0de09e74419c107cb78f4ace2f0ab967e9ff8eca5ad9a2905805f2eff40f1a33a1', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x6fb78426bad95072613b56bf96af509a', '\x2b14fe53d0833d836f99daaf952b45b46216c8151c2402ba528d2ac06db59671', '\x0117654e6917631818848f28c901a22c12f4a6e8cd547b784d79a0103c36d4b711895d4616', '\x016a1df56b0c70715b0e956f76cbab0bb7de57d63f5671f38cc7ef14009f', '\x014e20dfc05ffea1b2a1e5377fee33aefc95e1ad84dd1935268f22af9080d61be63d264f67', 1797546617145796000, NULL, '\xc663a26630e16c5c', '\x017af79b31ffd30a6040a8313f6097486c2b513179d9084e9f28d66aa427149339e5678907e7906e2bb53f5b7aa57ecacd774ccc82ece07ee6fa5f4488', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x5c15b6ad47417fdb43f76bb541dbbf71', '\x1fd1ecacf0e89363c8546275e3d79d458a086e627a2143a296bdd0857898efcd', '\x019966500b42bacb33428fe84193132db988be0ad3553e1549b05fa5de686c635879c9645f', '\x016688535c8292e1e3575ccacc8931ecf7a0db6921a8f7a768ea7040d471', '\x0137c98dc336b62b2dac48b82e1c11f36f5d2c375d130f38592cf2441f6df507e1aef47423', 1797546617162561000, NULL, '\xc663a26630e16c5c', '\x0162f7f4791ed08d68dba104602af37c05ba61ef265230c3cdf2baadde72e7b7a3a3688eca6ffc7a0e446c8a45dfaf6110d916ea7cd977e27cd6c0c7d1', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xbf85a04afbe9c894e9abef6590dde349', '\xea26756db24d06ffcdcf2bc49ffd3339bfca155c921a885b58a7a1366460ad28', '\x0148e44b22224d771ca913c5d8608cd1b283cde47660c6b4aa39267b36326966f17704d090', '\x011d89af9618abd9c4c182ea1125d4f0dd8db3263606e35056cc02f0c7f2', '\x01582dc05a0cb7568608d7ff1bed4a51200a5cb9f544908b46c7fff38c829f3acd938881b9', 1797546617182504000, NULL, '\xc663a26630e16c5c', '\x01631ffb82f41092b7f54231e5f0ab3b63233aa4ad492d6d47abd17044b9d738cc6891064b9ab7cbe29a55282850701778d86a2585f70ad0ab07eb63a5', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xeedd2ffedcaea8a07fe5624ccd8aab09', '\x20c53c69291c54e90bedc373442d1119e7d9225eaffe2322b3e0c7d971bd36ac', '\x01df587167ab32a7f2b548a78a5da1844c65870a2123756e42cf97f65fa77814ca7531cee8', '\x013981b3d1ba48a549a9b56173184e484fb9321567e3a8a6f85015b0f65d', '\x015787c84ec1771984eace3275797644fe37f4e3b13ede9dc7ef75862e05279e079b2e55b3', 1797546617204148000, NULL, '\xc663a26630e16c5c', '\x01029d102b9523e12fd94a6011950dd3f25cacd6bb3235e3daaed8be193503e2f322af8e8c1a41c5b802d9effcecb9a3d772b0221c3d9b3165755ceb2e', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x4fad5e7852e6a009f8353bafba18525e', '\x604e20e95721fa826faf05bfbd1dc5ceebdc9c470ab818e5523818be030e00f2', '\x0186dda5814170ab04f0e7003f295c13d163df079894d52ee54f18a776d5e2f2ce32200754', '\x01ace130771806718774f99a69423860d98dd21047b8eb364fd7321a596a', '\x0179c822b6ce1264129cb519118ab5b227e5d04eb57dc97c6abf84c0c7c00f852c312c5fc1', 1797546617222704000, NULL, '\xc663a26630e16c5c', '\x015c4b4429d6b52797306686da4e9522c936240a96c6696a9dd2207ca2ce5a5c7ef55115e6e030caba4e18eb9fc49b97521d7a827baa70822debf3ae3d', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x50cb830b7cdedc533be48f81198a402d', '\x1220bd7173a90a1039b2cad2a6426447639d88fdf742ad3e7fb0441899873c0c', '\x01ad76b580c609ed6e91d2bf512d393340dd033ebf6e6eecba208792ffc59de021e89e39ec', '\x015b6656a9b800e8961f33abf85bbe2911b73faa12f7d92df33caf1f1f12', '\x0165fc97d569b959c54edc633aae788300361c059e68814e9e91c8dfd84c8581c9e8e92785', 1797546617241703000, NULL, '\xc663a26630e16c5c', '\x01c56ce979c603a6eff12f7f5610b047042e0c1bec105a1ee9881b00cce918b463385ebe4f4927489deb38fa9cdf310b5cf273d8f8543bc1ead351389b', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x6242f297a4750303251db19d36b0f0c3', '\x76647e498aca141cddc53442a5bce8ddd227f6eac6ae9e236017abf9f8ea5cce', '\x01de7dbcac389605d86821717d3fd3a975aa85bff9281516d0aa1bc36712953c1124901fb4', '\x0154fe6fde504f87a8264193b0c55703e4bb431ceaf1c789b0495c8f5d47', '\x01eb08fcc60d69c07dcb6987db74da7a3c79867fb56087ecc64c48baba1d4d6af569d5c408', 1797546617265885000, NULL, '\xc663a26630e16c5c', '\x01ca6019622228bc5a097cdcce3a051043a6266a70160ad298625a02e610a6e9c104c38bffb95ab2fc572866082cdd948f828de532b0e9636fb7cfb69e', '\x16dca2e4aa49adaa8a6b0c4c4c61908c', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\xc5c6dfd92d3cd27d1375405b9407b0f8', '\x745a74ebd34227d44b8b5b8a5a528e807e4b969bd340ad92aaf57bd449dfefae', '\x01d272fade91a836bcbabed239360c74e0fb07da45eadf6f2773ae9e70a5a66be0810f9936', '\x01ea84823158b873cb6d2d6d3cd9163895d2364e6d503c8662dfba6a18c7', '\x01003cbaf8b159ae0921edcf0e9b2ec1d0089a11815696e93644083bfa30b4baab17313ca0', 1797546623755112000, NULL, '\xc663a26630e16c5c', '\x0168cbb07104ee95119cd66a52a01a8225d48040029d213cb5a20fad99b85910bca6abfcc4eec31744c1aba896c431dc04be2aba5f0adb61b26031df2f', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x6cb6c0d904d162fa7fc59e051e9ea6ec', '\x1a9f7d1d5691c94bc6ecf992c9362740', '\x7e2978f4636ac181a10db9a577442f0285800b505ce2a32eb027aadf04fdb709', '\x018b651194eb1f38fd54952f37c95964446dc0e3b2c167552c4517401a90d7cc22d158b9c5', '\x018bb2a828cb2dab758fa0c8cce2de5dfc085522576ccc3e5d3e287c09ef', '\x01c82439e9686685be79d6dd67f2fcf2006c92fdee3eb10991abd60e96ad6e936e313409df', 1797546623777113000, NULL, '\xc663a26630e16c5c', '\x013ca0ac386139c321fb4f1f376686442daae1b5a3b7311977152468a80966eedc82f434fe9115925dafc4cd3a17ebe33672dec96542cc7974644d96d8', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xf9c675de0679b4ecf16ac15be418a9c2', '\x2e706e41cca01535877e97db26626972479b1f1796018384b13547bd91f463fc', '\x01cbe520cbe2e23f98337a1c0e2228c9b43cee448dc827cafcd3b139e46414874156af34a5', '\x01988078dfa46910d08b61d4a9ebb2817ab159e5c4f91b150e6df075e949', '\x01c9fc01611b6a8aa8bd8c4e3e171e045a5f8c3f45f93acbd6cdb82c32d104d91956261de8', 1797546623793240000, NULL, '\x6a57f8e386aed7da', '\x01640bd351b55b07ee8aa266e48431e756abb3d1447dba5ef12868e801c01df72000487ec33e95e4e3096428c276990dcd8627ee20622a0ff36dd36e4e', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xfb349a89c7131a1d1fb668a349eb0ec3', '\xe02adaa537aaae33c404c410ae5ae90f', '\x4319e3c96a725e1f2893fa563c242977fb49e9a43ecdd1a88f88f925db6bb16a', '\x01254ad1e3b3badc0f7c9fd0b7227299af79249d5a782bd80c6fe2e0d266babbd44cefc4bd', '\x016512f4b3745be0b57616ef0bff87d0d9cba2c7f4b813690c770e220bc8', '\x01bd6ffa50bde496d296047211dd3a33794e6eacbb4c1e78692b75f2ed114b3f82edf02717', 1797546623809869000, NULL, '\x6a57f8e386aed7da', '\x01a5a33e4501618a23efdeb0b97d65dc9a28132a9ce91ef70f88e88387332855835168184011ed7753fc3219bea7a5c1fb3206538829d75989d62d217a', NULL, NULL, NULL, 56);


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


