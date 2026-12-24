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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-24T06:58:35.048903Z', 'cli', 'tenant_create', '\xc6ca4b6dd2ab7b7883900606e437720c8784bef4dbde0a7951931d01875aed72', '\x01afa7012cf55a1a7bba6089c0007f0bd939bbc9abe2509ce5bce5d603eef41711fa21bb0a56cb86c09575894ef7fdd3b5d0d6baaa27df6ccc06e734a2', NULL, 201, 1, false, '\x12be27b8e255e3fc', 0, '\x102ad8767849c26f7bf19b7f68d956c6b78abc3ad2cbd8928a3d518267b322a4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-24T06:58:36.146044Z', 'cli', 'key_create', '\x2577ae22117fd16ed044ce8517d05a719c5db954172e4cf7dee00e765e152332', '\x01909f9b0499e1c0cc8d411dc0b15288c9213e96f05e4af96d5690be27d25e0fa6d43288be168730546b571193', NULL, 201, 1, false, '\x12be27b8e255e3fc', 1, '\xecb9f4db99c78ed8c406101743c58c2e38500cba284bf6a7758320d4aa28aa50', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-24T06:58:37.264809Z', 'cli', 'key_create', '\x3b122f082f938fda4106a6395e26af152606fe6edfd6248d31728a241aadd86a', '\x011780dd33418ca8fde0a4336dda9c8725d5582a566b496d1f4c2f5d24a46aa3b194fae0207a226561d1d87f41', NULL, 201, 1, false, '\x12be27b8e255e3fc', 2, '\x50f13d08764985cbb1dde2a4fd8e0cd86e937a604537639b4fd765caff709ba7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-24T06:58:38.48608Z', 'cli', 'tenant_create', '\xca3e7891f5842cb06bf3dfea980ca1470fbd08984ab0e8f1e9484cad40be9a0b', '\x019b533a82ac3fbdb0372d56d6ec80bdd665bd34ffdd9bf60c64ccc0f2e0af804215dd1274059eb0aa92bec691b92623e5b278be242689091e9d0e9cfe', NULL, 201, 1, false, '\x12be27b8e255e3fc', 3, '\xceb49da2845176886690376f79cb51b3358496f20945e04855d270605ac775fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-24T06:58:39.551159Z', 'cli', 'key_create', '\xbeddd658ffb2251394c87519827957952cceb8183c9e9a559c0f5e2977e58115', '\x018868be5a4b6394aab9722652a2ecbee8cbf1251a65d4dcb6dd7db035d99f78aeefe951357fdf0ead12bd80f7', NULL, 201, 1, false, '\x12be27b8e255e3fc', 4, '\x471e74b5efed01c92696d577228e36483e561e5b482b29485fe352d8180d217e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-24T06:58:40.667895Z', 'cli', 'key_create', '\x24172eaf1b6283133dcd9d9fb8a4bf5d8cef767e0bb8492cbafd4820b95a04f3', '\x016f34ca70528092ec42ca6a8e2c9efec75e687f450a0ed2aeb536a60f051d157dd7b494dc17043267f4d51177', NULL, 201, 1, false, '\x12be27b8e255e3fc', 5, '\x363b67a196f887cdc22a601f53dd31ea8f6142a989942c496ae6ecf140dcb3bb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-24T06:58:41.854224Z', 'cli', 'key_create', '\xa8deb4b2975dabdb51f59017eab717a480fee2f0e124d6337e0aeb89feac3ec6', '\x011afdfc6c6fbf47bf4519d3c3d359b40460cee59a06d8d36ef859639460ac82a209213cbd5c3a4200a89f4be9', NULL, 201, 1, false, '\x12be27b8e255e3fc', 6, '\x6f0862eb46fe301abb3b168cc4ff76d4ed7f1972390940eac4312537b3790421', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-24T06:58:44.011642Z', 'cli', 'user_add', '\xc4f1884fba11cb5b6028dbcde32b9d14dd743e96d01d6bb77721049b3a28ead7', '\x01cf14089032356381c6e17147433c520d0ac16fc03ec7749b3d07a0aee991193df5ae05353808c6a0684a193a21fbfe522d2bca99b2a06d8b3b357dc9', NULL, 201, 1, false, '\x12be27b8e255e3fc', 7, '\xf3dd7c7a76ec6c15cdc13b26afd4ee15654f183ae8faf1becd48511fe8ca3998', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-24T06:58:45.083191Z', 'cli', 'user_add', '\xf8fdefa0a3b705fb09d3937dc5168ae81d336cab56942c91b70ffd5f0d5d588a', '\x015be18996bd01dde37c4908e53bf3fba8756ff5c39b121aa3bb1f6cef2dca0f6e9a3d82ca02b7e1d9b225774a7913eff61f23b9a1b40d51a01630fa9a', NULL, 201, 1, false, '\x12be27b8e255e3fc', 8, '\x95be7b40603480197c7d22cb1480efe5928c91e9a8933f587f435a53245efeb6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-24T06:58:46.240588Z', 'cli', 'membership_grant', '\x53bfa6d545feb090d49fe90ecd37183f591778f8f390d18371d7c745dda84bdc', '\x0158d643ca2b57a8c2f0309cf70b6659ffbe7977c28c7940e4e2cc3b1dba22c09a15c0f1399f361f50b36db4aac17e51c7b7087589738e1c1dccc16767df03eb22e81ed38f9b162e3df6b5c4a144a1115147e2468c892ac3dad1cf6feb4073685821cac394', NULL, 200, 1, false, '\x12be27b8e255e3fc', 9, '\x197ababe35be40de9decb1c2ad34286755586b06331caa9d3ef0424be9c277a2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-24T06:58:47.437366Z', 'cli', 'membership_grant', '\xc607e438476c04fe5680fcaa034ac1c85feb3fd93d615ca3d6fd979739ea6603', '\x0179f70d1982a11473f0ff8a69e87df5958eab1d1372997fe50981152827589666581c2d6ce4f439291fddfb8970097910e0be9ea3d4cccbd5bedd75724dc55641c45157f45ad32524558c78d8d6889a706db65fa49a4cbfb46f5009b0d27f11c55e9e9d317d', NULL, 200, 1, false, '\x12be27b8e255e3fc', 10, '\x949dcee2976a7d1ea2773e0e0901f37c0a283f018972b0fde2856b546ae2194e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-24T06:58:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x12be27b8e255e3fc', 11, '\xb614cb9b6aba337bcab52963c4312d763004c86fe872651eee5f676f33fdb6c9', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x12be27b8e255e3fc', 1, '\x01c3fb1484236613372333b476c504bf390188ade1bad5d2dec584322f26b49be0818250f240d4dd841be78808033c711861cfa871bb1e16d1897b3da7');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x3f5530f940aeafd8', '\x2d6989765b922f1d66c6e6140154b908', '\xdd1056b7e394ef5726ea3a2beb9d2c5694d5e12d0ecffc058b3db86367f2c2ee', '\x015ec73ee6e269a9da4603bf84c9fb256f43d559ae508d3a593803ce40116f5d48', '\x0128c42d7a72fe9f615ddd95e33528da388d06efb6bc39aa38d946e9f606d7ca2016fc28afcfd637229aa983', 1798095517264809000, NULL, 1805871517000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x531ef5edd9905f33', '\x52b90f68453ec74ac9c807c4e6c56869', '\xb7a7ccd8e8fd71b817546e7d71aaefb618b7b7ad4364fedc8b88d5a3d8ef107c', '\x01c6a822bad7e94d62d5e815ae63e52745dd714cebbb2ed419fc1fb62b3a2d207d', '\x01d234a3a6d78778531c3daaddca0afd51acff52de15738788f216f416ebd5def196c332e21a8adfa8966c00', 1798095520667895000, NULL, 1805871520000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x5772b86eca5bc60c', NULL, '\x1acab279c87ec33ec425f2ca59024c5e6b16980f547b5b0f70487a06b55d261c', '\x01c86ea48e9f8909ca37e442af3a6ab524b8507a39d85de708789ff2c317f6425741', '\x0142a6f356861b7d3fee6ac2905f640484d5e905bebc45a62108c352c9bf339c', 1798095521854224000, NULL, 1805871521000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x5e25881327ef96b6', '\x2d6989765b922f1d66c6e6140154b908', '\xeb7bd69dc9d6e4f379e8b8dc5cdff9c3b7427b7ec7ff0719de126a8ad7900783', '\x01d7b7d5b8a76d12cb32696cf9a776fdd9daa3ddd035d7bf651d4aa601656482260e28c65e71b1054218843a7db46e856858e500043614d36cc5', '\x01d42e676b277f0bdfab51a8613c8077030b3e6a389633b4924abbb67ab1a4aed93504dcd0204ff57531242c0f26', 1798095516146044000, NULL, 1805871516000000000, 1798095480000000000);
INSERT INTO vcon.api_key VALUES ('\x9e4149d63728f3df', '\x52b90f68453ec74ac9c807c4e6c56869', '\xb9be4bf25f92fc745f024948a022da88b591f17d69fcc23f1e412dd701acf9e2', '\x011f2376770727e0d4c8464a0f72c24b5d566d5dc53279716f366998c75a5a5b315a3648c07c17af97e40f13c02a837fb3c0b482e543de6ecfc8', '\x013e19660911e725afcc7e6899411fe445af05d8e526f569387c1137a406c3bc610a95d61591400e76a69753b98e', 1798095519551159000, NULL, 1805871519000000000, 1798095480000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 2, '2026-12-24T06:58:36.152997Z', 'cli', 'key_create', '\x82fd96853e2ead881d1d9749936e89826594b3f884178f65cffe8b63e2625544', '\x01e4c993db9a166bd965a8d14f1221d0cc31d9c9e8056071aaa34e6ee28bc95d45fa755eb6a68b2326fc7fca1f', NULL, 201, 1, false, '\xca16b9b7b782de7d', 0, '\x337e7bb4317fb4664b6f87bab891435497fdbd65d365bce60f680e04e8232eff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 4, '2026-12-24T06:58:37.271876Z', 'cli', 'key_create', '\xf8bc1d74a7adc1a3d03240b82db59d0c8729c95fc3eac5eaff2ebacd4296f056', '\x01eff9b88c3cb62aba8feb04626e019a881554d7fe09496034b0044b1ecffc2a69374a6df7f01a6a369844afe9', NULL, 201, 1, false, '\xca16b9b7b782de7d', 1, '\x5eec0cc5211c522dabda52c76913c1b2d4069f3a228095fd0281b636113b6504', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 6, '2026-12-24T06:58:39.559025Z', 'cli', 'key_create', '\x4cdc21949e1c4c9e9e6462796b1a112bb5e793d001965a4ccad0608ed0513fdc', '\x0186034b69f10554db50f0e1951537c01c8a3c0bc1a66165342107c92f7d7d0ec00c391e1a5fc4e1abf3753cdf', NULL, 201, 1, false, '\x7ec8512a5befaee5', 0, '\x47e2b16a604d213d98c325bf3c641746d4101d741ca628d326a9bc0837824077', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 8, '2026-12-24T06:58:40.677061Z', 'cli', 'key_create', '\xbace482a2fb1f6f79574d05b2a22f5bffdb5c98888ab79ae94b39bf79cf9f08b', '\x01ae4ab149c3eec32b2d3df8da970037debb6570c9f407885e90bdd8a7177365f86be5ce47f7e4de0904f37d39', NULL, 201, 1, false, '\x7ec8512a5befaee5', 1, '\x205491b7244cdcf0987caa859ed029c9cc8c71b258363a5c124eef0e123d322c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 10, '2026-12-24T06:58:46.250621Z', 'cli', 'membership_grant', '\x8a404743b5f041811565a92bd3dbb967ec6547564a063146d6a5ca22c160b7b5', '\x018356d0e14c0044f77a572003ff173b7140499b2ace195febd4e824a490b46131957aec4b3adc255725591cf30016d9fa29712d6d905b2e259e9c17730ca481757af38b2cf5a6be00c0a9a087742b4543ac6834e695e31d7e1d3ce92debc7507dd30a1d12', NULL, 200, 1, false, '\xca16b9b7b782de7d', 2, '\x1dc14ca930134dfadd6ffcba13014a2f8f700b47d44ac409a7125939e9bc1898', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 12, '2026-12-24T06:58:47.447478Z', 'cli', 'membership_grant', '\xe8e1edf5b6e5ea3f04a400c10510537d4b8e853facc86119ce81d7d50a7bd74c', '\x013dadcd0d18a910a7045f50564af26796bdff20e6d8b2d038c77f7ac587a77b150040f84bcfade54f9da7ad454cd9553809d75c7fd47e5ea102acbfc8542555955082d3fef522f4c0d952a1076fb29aa160fa2d41654d29bf433b5a73b3d335648baa21c159', NULL, 200, 1, false, '\x7ec8512a5befaee5', 2, '\x8bc6979474b29d918d6d7dded8223f1b6413ef45dfa02ff6c80cb265c099c8ad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 14, '2026-12-24T06:58:49.031324Z', '5e25881327ef96b6', 'create', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x01b1576199631e4919db7feb234ea42bd7aa19d84b9f0ee47c050a53ce49b2a801b035e4f2af5e78b90497a1549a19edf7e24e7c42d15768af972f8d3a1f2803e1', 'ad3dde65c806dcc78218f47ad7d13fbf', 201, 1, false, '\xca16b9b7b782de7d', 3, '\x792362fbe92d194cb0d051fe41d551d3b682ef041016d27730e9939e622e2a17', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 16, '2026-12-24T06:58:49.072031Z', '5e25881327ef96b6', 'create', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x01ea10c34653d5c4f17ebde76336879cfa0619891b3f41b1ce67722223a6e33e2a9c79584b84cc3075bb71ef52f14e4d10ba4d014e84e98e65b997919fc7e60c5d', '6ed32d442fc9160802652d853d942e69', 201, 1, false, '\xca16b9b7b782de7d', 4, '\x8cfec0a7c26acf6770a3b57766f57b6fe0df83395646536f825c84348448c287', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 18, '2026-12-24T06:58:49.110048Z', '5e25881327ef96b6', 'create', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x01dbf48b1d5578cea1d33712ccf1e8b58521119264d42e1e19657a5e282f4b395e225788f1886d156f834047146e22be2abd4019393517279c8bff51cc3cd05606', '0f9d80a4af861dfb71fba193be99d948', 201, 1, false, '\xca16b9b7b782de7d', 5, '\xbadb62eb55920c5c44a536bae38ff2da788c76e36319eb06aa6e8ca7dd8cd469', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 20, '2026-12-24T06:58:49.150218Z', '5e25881327ef96b6', 'create', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x0133d47b2aab5717ce6c442c15e8efe5b5ec8bf27213cb434bca07b15d412601f47b88f6469aba8805d6931833f57ee64db8e9d96c5934f25b685d91fa9b1bd092', 'ad5c702904a3259f6372aa3f76608ba2', 201, 1, false, '\xca16b9b7b782de7d', 6, '\xe942f7ace1055221d14c03a08741793299555f379f87836f2923a2051685e2e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 22, '2026-12-24T06:58:49.194022Z', '5e25881327ef96b6', 'create', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x01ec223be58522ff46f13c1781033de7b93976089843891499d51ca1e452b66068c184dd8c247f1a1ccfa631233b2e6f8d3dac24d07e06c20da5a4943c0720b192', 'd85f390c4d80493fddbd13204e7cb95b', 201, 1, false, '\xca16b9b7b782de7d', 7, '\xb8ce7b473d2f9ef1e964ae47de0d945d74d098c6ad89308a1c77b0f60b12e023', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 24, '2026-12-24T06:58:49.235155Z', '5e25881327ef96b6', 'create', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x0177f4fb282d92b5f2a00236df1e4034a53976a0de6df39b4a91efe53cdbb540281b0a32c501cf4342163e749026c76d30b0ebe14f6fa2ab108317f252146857b7', '691ddcb30fd1d2a6073159bbe7f723cb', 201, 1, false, '\xca16b9b7b782de7d', 8, '\xf13cbfac6f715b4c1d096185567c5872af91792c4a17324b31b8b84eeebf62f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 26, '2026-12-24T06:58:49.271584Z', '5e25881327ef96b6', 'create', '\x1512169eff9b1c2d3376783879be58a95014c0e2cab7b50a40bfc0c171656f65', '\x0129a04a8f21ff3f8a0208d3d05e4e2b78711287fed5b3261744bf7249f7b324fb72c13fb2c495922e092e2f67f532d5d66ab450cb72e7b9f1a11c2116cd5e1b52', '543073dc7beb67524d31c8790d28be42', 201, 1, false, '\xca16b9b7b782de7d', 9, '\x7e62acb496f35f32c014cf5901f5a33ecb1036e3e4e49e0627f071f1cf74b7a8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 28, '2026-12-24T06:58:49.306156Z', '5e25881327ef96b6', 'create', '\x28596042c63b75d84b34001e528a507d85eb22cc313414c7c780797ff7f42b49', '\x0117a3b34b709349df389f44377266279a22bd24fb3a6ec4a52ec0ebaec2e4e0d22d751d157f1c5a8f8236334d57ce200cba04177821f1e3ca2a9f174d49f15fd9', '8a14f10096e593b6f7d127cc3dec84f4', 201, 1, false, '\xca16b9b7b782de7d', 10, '\xf4b4a6a5b1815673a0f3934d7a61ad6192233c23640321ef13e5771d50d5de0d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 30, '2026-12-24T06:58:49.340552Z', '5e25881327ef96b6', 'create', '\xb77c270705888e6c275f033df53d5343d826a2cddddc5261be6634002d370c45', '\x011ae7f7289471202014275ce07b2d678a801b0d5f9b1e28c262e64f92a50646e3563b3aed9ae3373e644844e90d15bb1d10e291ec18cf4d4a768628f350ee6fc2', '94c6242f99fd7ba4da9093b9e24fcb5f', 201, 1, false, '\xca16b9b7b782de7d', 11, '\xeb785a05d7f06771d70f25a604977d6489663e4d262df86da78a53aa9561ebf9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 32, '2026-12-24T06:58:49.386272Z', '5e25881327ef96b6', 'create', '\x1b2166a36d4736d7effa08ca5baf8ea755d747cd395eb95edda53bb5ba6cc28d', '\x0127112d5a3e9d9abea6fb53109e026874a84826d873abe6066503247c3cc0e6a618422c3330bc6d5c521c907696c8d9912a66d13ed56c4f90d6931afdf4bf20bf', '1bd6dcc54bea0fa0057c93118bd81b9c', 201, 1, false, '\xca16b9b7b782de7d', 12, '\xf6329936b77c55b08cfb229055f059725ed3fe849e168db194e21a5a78820cf7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 34, '2026-12-24T06:58:49.436832Z', '5e25881327ef96b6', 'replace', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x016f928b34cc723daaaa687c2a70dd8c2ebac15b5b88a39bb473d6a3ec42c5f9dd1b8178e066ebe448d94c94f9f24d123e112ede698066f77eb0f71a0637671c84', '89298fd17e3c3e591e811177eefd2ff4', 200, 1, false, '\xca16b9b7b782de7d', 13, '\xa3a0c831538fa11209d0705d6dfd7f28d4ed8b65267c777ead5ec02b8d2c414e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 36, '2026-12-24T06:58:49.4895Z', '5e25881327ef96b6', 'replace', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x016af5e1b2d42c0e33883ad4de10e93144410d98154313b12b6b36c6478ae9ec6039da46a2c130168f13f9cbf4349ffbdea68a15e8f78dd220dfd709d40839d94b', '46ed313517df2f428c7a6455b3408d41', 200, 1, false, '\xca16b9b7b782de7d', 14, '\x4d33cd6c6874c59254e483a584d8d9d09b7a91fb2667e5e3c94fb1618ad3e27a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 38, '2026-12-24T06:58:49.510094Z', '5e25881327ef96b6', 'delete', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x01f87881f13a271278baf8ebe62d07f9bfd756723befb113c9d8447a8263f19303e4e26b5df25fd0077ed6012dacb2aaa231ad087086f7a59a44066d2cc3bbabfb', NULL, 204, 1, false, '\xca16b9b7b782de7d', 15, '\xb9e2401a8bec39aa08f816df7082650e8946af2e3345757fd10f8b1b951ea224', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 40, '2026-12-24T06:58:49.531528Z', '5e25881327ef96b6', 'delete', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x0117bd6479c517e7838e0e563b8dbefbb3d409784ef785a93dab2fba57446f265d458f8449b441812e8bef5cfe0b893fe60fcd594db9ab00b684d56a030bca5a5e', NULL, 204, 1, false, '\xca16b9b7b782de7d', 16, '\x33ca9be90a94dfe6dd45a09668e7f450f0e186c99967aafa0960b617fb191fe4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 42, '2026-12-24T06:58:49.54747Z', '5e25881327ef96b6', 'hold', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x01054a182962d55024edc2c55d981f40f59f41d21d1e0b33db71a5803f28b206dcd1ae72566e135bebbee9a1f772d7037bbecace5f762e20f33e99bac9e7ba90cf', NULL, 204, 1, false, '\xca16b9b7b782de7d', 17, '\xe3fccf72c32e4fbcef624ee419c5fc188fd78d605e04658bf9deda722777757b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 44, '2026-12-24T06:58:49.562381Z', '5e25881327ef96b6', 'delete', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x014a4665188fe88aea7742bf9c36e3212593314e7b219ec630039c65fd0f4d215818ab3404da1ac01cdc39a7096133416d9d87e61958bf97905bdac94b19bd982e', NULL, 204, 1, false, '\xca16b9b7b782de7d', 18, '\x76c820560486d3c3fa1d7715a212938aed81f54e68ea8ca123bb66a398b000d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 46, '2026-12-24T06:58:49.57769Z', '5e25881327ef96b6', 'hold', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x013d548acc17901dd21bf70bedf704a193c3a02a8e018e77a1bc0e77cfd59917408621701f55140d66a7b231b089627376cc36c7a1a5ca0b5f3c8b084b6dd7965d', NULL, 204, 1, false, '\xca16b9b7b782de7d', 19, '\xa51483f0f0e531e1adbb23f74d3b6535dd2d1658d9f6ff9fed20b72e29ec17a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 48, '2026-12-24T06:58:49.625667Z', '9e4149d63728f3df', 'create', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x01577850a17ed36ae588174784f63bef2f28afb23abdf073220927fa08c91e78632579efea8c703e0a657098f47ae64b6a952a6701eac647e59aa904321e5b4e10', '980fd25833fe0bc964a9aecea56d8e13', 201, 1, false, '\x7ec8512a5befaee5', 3, '\x5c13233a9297af58687e1695bbcb62ce8e6e3c026c1653bbc4613fe2dbe4ee51', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 50, '2026-12-24T06:58:49.668252Z', '9e4149d63728f3df', 'create', '\x691484aaabec1cfdd68cc1a0d93fda57c0b891e739985b321e1586d5616664f4', '\x0168c6b66382eb9cb2f9dd87927caca033467f7bbc97729f2310adcc56991a73cf969d6eb2b4f3efe42332101633ceb1df9754dab948ce40384349dceafc75621a', 'bb58c838d792a60d2621fe9b5b7e22bd', 201, 1, false, '\x7ec8512a5befaee5', 4, '\x5b3f86d80c9b3712c9a9220b906179ce35b377170d90d0dbf4e5650e73ef122e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 52, '2026-12-24T06:58:49.710035Z', '9e4149d63728f3df', 'create', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x016e959a5bd12a55337a52782c0d24e92666e0e06a8d3de7a21e5ec73fa979a21f78e94d16d9292ee8a25c2fe856ad50fa4bb97faa90777ba6a354cb1dcc02b4a3', '2d6688717b5805dacca62234f6f5439f', 201, 1, false, '\x7ec8512a5befaee5', 5, '\xdfa247b9ce302d730f9e44b78583c060a02d65f3f48f5edca1c972af91f21659', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 54, '2026-12-24T06:58:49.752835Z', '9e4149d63728f3df', 'create', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x01be2297539a72c98aaf1526c46b7b91b0f70e43c25f37ce62adc10971a7a265009445d337fa37ab4b61edb57cf061526b4fc0674c4fa72bfd980a42cdc99c9672', '747a535376aca725e23ade1c8b080392', 201, 1, false, '\x7ec8512a5befaee5', 6, '\x4384ebc60cb8699e9c749f1dc81fb9693376e2dc474888a7af3978eaf5a8de62', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 56, '2026-12-24T06:58:49.792277Z', '9e4149d63728f3df', 'create', '\x5f605d2fc5a35d91a8d15415d4ea30801bfad5b159c19f3b8a61cc6d3ea1227c', '\x011272cf1de0ad96d9ddfa028049fa030f0f6359ae31fe8774f3dec07274724deb54e81387af959d16b91a09948bddaf6d27383ed99ab699eb2bd3265f76287ddb', '5f547f0c01c70cd58049528629fdde9f', 201, 1, false, '\x7ec8512a5befaee5', 7, '\xdf423b41592f4dbe6007e8495b196cd7e4cf6da744f7ee49f0398b41faa13297', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 58, '2026-12-24T06:58:49.832849Z', '9e4149d63728f3df', 'create', '\xb3cf55c2c9ea8fd25558683c61bbd727fe403107e50bda463b412d1ace7f7021', '\x01a9416464ea0f97c3d104513c3be445601caf271ccf02cd0dfcc382b0b5987cc8707e853683906635cfdb4531d1c77f7e1dd2d3da4c9cb54d11c6be6d3162b79c', 'a3585c9cb48cde3bec7586ecadb31456', 201, 1, false, '\x7ec8512a5befaee5', 8, '\x8e4b8549cf944626cedcc40bca15ecef4b8a3cca92d8a1ac128d2f2fe3868bfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 60, '2026-12-24T06:58:49.871489Z', '9e4149d63728f3df', 'create', '\x504433b5ac4d18dfa265d790b2170540c71ca270022520f1f611f2f74f66decb', '\x019fccf2bb2fc90d11e2694814d5f9a16ceca70e440f8ea9a71e680e1853bed0e4dcc98beda57535cf105760e93d76f53e4e1ed3f21fd855de4eef848bcb61e9b0', 'ecc3d25e5ee4f9d6e46b6c10521c47b4', 201, 1, false, '\x7ec8512a5befaee5', 9, '\x328887a47c57c51330f86cbfb99ea34c6beb419dd07c702ebfaca4f19327794d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 62, '2026-12-24T06:58:49.912817Z', '9e4149d63728f3df', 'create', '\x33027686de300b0f3c6e507c3189e9316bab4b1516ae6c1afee88dbf9b126e4a', '\x0141055406ffc5acd06fb230a9ecf8a065787f693162e449951c0f2e6d41d387d948e93d03882e41072b148e63f6136b69036208a4e97b185473254f60da44c72b', '3114d7704a4d40615212dd55f015ac16', 201, 1, false, '\x7ec8512a5befaee5', 10, '\x813e40daf2a7eeead31c5e7cd07be8990f8057acc31b8c26bf748084d14514fe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 64, '2026-12-24T06:58:49.95431Z', '9e4149d63728f3df', 'create', '\xc78306ace22541ececa2c8d26168588ff61b2eb72f238a1ebce4e73c042c740c', '\x018185f5aee8e5c81c9297080c6403f930b6af0edba8b68a184a22a683dd288ae8d09f2c50c4a6eaf05140f942151f5b305bc9bce6fb438a5e937c016a2bb13225', 'cd396f353c1e17e20264ef92410cda2d', 201, 1, false, '\x7ec8512a5befaee5', 11, '\x7c26f96fb8242784059280ec0609347932c5fce9cd0beb8542d44c210ad1bdf5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 66, '2026-12-24T06:58:49.996061Z', '9e4149d63728f3df', 'create', '\xbe493c2bac75a63570a3479a36aded5f93d39b69742a4add4ac6ea4fc8cb2baa', '\x010f5012411298d404841d4d3316cc6362bf727539ccd91f69e120cc7a95d6b4c74b836a775fcaeec6d476f9615663ee9e513263a3bf946cdc90539897807da397', '92bea621ddf7940458bdb132158553ea', 201, 1, false, '\x7ec8512a5befaee5', 12, '\xdfa1d6a6636db7d9e6fe71939835200d8429ee44cd485e4f8400c28c0ef74f33', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 68, '2026-12-24T06:58:50.037707Z', '9e4149d63728f3df', 'replace', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x015fd53141a56aaabc4a426330ac64a3736cae131e5630be6098ce1cf1bb88bbae0ad8eb75e21ef55551b57d353ec5f8c744d3d11dae6ede4517ee1d60742475a3', '83bcf015061225c00f816ba95ee1f2a9', 200, 1, false, '\x7ec8512a5befaee5', 13, '\xf3601a09eda241ff26eae32a91360b433d894353991baf24e6d7657662e2e9ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 70, '2026-12-24T06:58:50.054489Z', '9e4149d63728f3df', 'delete', '\x691484aaabec1cfdd68cc1a0d93fda57c0b891e739985b321e1586d5616664f4', '\x01db03a26244e99d505fc19720cf17a758d8ee62eb7f66c5ab046d11af42f57c8d138c7e53fbe5ffe5f40d81701e6aa13686757ad2f2a6185285ca1d4fa02779e0', NULL, 204, 1, false, '\x7ec8512a5befaee5', 14, '\x7b163d9b3429dcc2d2f99747da0a8ce437ef83d1e99b3e11ca6c97b98915e513', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 72, '2026-12-24T06:58:50.059198Z', '9e4149d63728f3df', 'purge', '\x691484aaabec1cfdd68cc1a0d93fda57c0b891e739985b321e1586d5616664f4', '\x01d70f008b02f34b76a2f0cad090c5f4dfefdef86b5b1034dfe96266e75d6caa19e248bc604fae3e2d77a5edab9fa70f10ef3b7ae0ab50a421c9af32911f66656e', 'bb58c838d792a60d2621fe9b5b7e22bd', 200, 1, false, '\x7ec8512a5befaee5', 15, '\xcf137a3241e516cb0e378fe30acd360a7d0859980d33c66518f236cc9c99f72e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 74, '2026-12-24T06:58:50.156532Z', '9e4149d63728f3df', 'hold', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x0198b1d57c35e20152f7d160765b0b4165d15a417b4b3c2538c206fb8a93456651a6bdcc13cdc7fb3a1f041b676fdcb5037c61d705fb4c316bee607a930d893374', NULL, 204, 1, false, '\x7ec8512a5befaee5', 16, '\x3ff9c1a3eb19a0aca160b80ae81ff40fe7fae4c55e805004421b226eda6f45ce', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 76, '2026-12-24T06:58:50.170375Z', '9e4149d63728f3df', 'delete', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x01704f0ee5a5590fc9a0afb4be54050de129faf27410327d03b0bc871f18999d9bb8b45045805e8f556245d794abcc79d8d40ab892eba83703b54b7bcdd1649509', NULL, 204, 1, false, '\x7ec8512a5befaee5', 17, '\x8a219ee21aa5e83cd7ed547294c1bb775b107728b782fe265931381008bb2ed2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 78, '2026-12-24T06:58:50.185203Z', '9e4149d63728f3df', 'hold', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x017025300a5ecbed95e8afb59d0dc5c00418cc43156c472e23058db7d09acc4cb987baaeb38c2e58892d60d1945b9e142864f8375b7e6742332305d786cfced66a', NULL, 204, 1, false, '\x7ec8512a5befaee5', 18, '\xa5126310662d5f601d4b2a906b95835e5fc549d8050348cd9673c49b08446a5c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 80, '2026-12-24T06:58:50.225563Z', '9e4149d63728f3df', 'replace', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x01acd70094415112285ac3a26d70a907f48d2b75822f39ff0adb72a62bbbba7bd39e191e573aca7b0b5b1493c130b02ca7e8d37a160a9bccae5f7eec22fe2b8304', '5db3b922d5eee87c05de1621936dbb8d', 200, 1, false, '\x7ec8512a5befaee5', 19, '\xef7357b15f835a1ae6b56aa687c85da6f530ff5e177e8125435ad0598ec8030b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 82, '2026-12-24T06:58:51.756034Z', 'sweep', 'purge', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x0160933a9c2a54ce58cf9ba39dbcdfac2956fc30d34301b7e75869c219f1e8c14f3a3cbb32f77e9f1a448908a984535b7c888ecc5d0fc34d70c56320ee0c478df6', '980fd25833fe0bc964a9aecea56d8e13', 200, 1, false, '\x7ec8512a5befaee5', 20, '\x490ea8611359e65bcffc4bdb875bb09f33c578c437b89b4a5a5324b1692723a0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 84, '2026-12-24T06:58:52.087008Z', '5e25881327ef96b6', 'legal_versions', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x0112268faabe58e060195593f3c52e59a11e7b339a49916cd75f730841bbc2492bb47f1420e787a4650dc8391d9f944ae330aa50e03bd4bc5bd1f74087f6c90f0a', NULL, 200, 1, false, '\xca16b9b7b782de7d', 20, '\x622b7d30b1f3aac1e0d4bc8524b7132c08384b473756ed2f731f9f995941c6a1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 86, '2026-12-24T06:58:52.098669Z', '5e25881327ef96b6', 'legal_read', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x01cc45676db3ffc9380f04baa7ef87f8c0e3b49eb26ca18861a087baada8c8aa484b499cdc5370974ad46ee63ec4da2454422c7f21d81db501bdbfd21cd2351167', 'ad3dde65c806dcc78218f47ad7d13fbf', 200, 1, false, '\xca16b9b7b782de7d', 21, '\xadea28a2ec78e29c3c21d5585da2d28650e09e00a0500e4c02736e242a9a4995', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 88, '2026-12-24T06:58:52.112164Z', '5e25881327ef96b6', 'legal_read', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x01823140898bdd2321db358067986bf545dec8cedf9ebe2f486148276f2d7ea221b1457358a610d52bba222da5992b803b8c3c0d7a5f8705dd3dffc03b55531e7c', '89298fd17e3c3e591e811177eefd2ff4', 200, 1, false, '\xca16b9b7b782de7d', 22, '\xcac8c370c7f9671cc8ce303e7874de44c70f372b7eac7947b677c3525950cff4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 90, '2026-12-24T06:58:52.127308Z', '5e25881327ef96b6', 'legal_versions', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x019a2c6d16992887130b483a8300e10500f5aab4e7ce776dc564819e81c15a7a72a9bd884f2ee93420dd32fc6ed28280fadd6c58348e9e4e12cc131d66f57bc572', NULL, 200, 1, false, '\xca16b9b7b782de7d', 23, '\xf591e34e9d87f532a83bf79c9deddebf54f4ad876524377e0aa7696522cdc89d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 92, '2026-12-24T06:58:52.13868Z', '5e25881327ef96b6', 'legal_read', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x01282291e245a4c0dda86f533998af0f2d13696c70300e86d5d968c8e7ca1a1640f4249ad1b44f487116ebb02f93290278cbdf53e2f7ba0e5d58227c0d9dff641e', '6ed32d442fc9160802652d853d942e69', 200, 1, false, '\xca16b9b7b782de7d', 24, '\x8ff724810072b8d04e2b8d1cf5582ca31cbe209eb4503689b13e292c84590b5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 94, '2026-12-24T06:58:52.150297Z', '5e25881327ef96b6', 'legal_read', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x011cfd3f58ca7231e536b487fc56847ac72b0fa0f0192a5f5cf24ebf1d61d8cd7833ae5040da33a3b3b8cc2cfceb4fce91ec60114dc44b287f0ecb06de220c2cad', '46ed313517df2f428c7a6455b3408d41', 200, 1, false, '\xca16b9b7b782de7d', 25, '\xfe7adb91a8903cd70a359116ff4cf0410e0e1c996dd3cfb6b1a78fa0c3b600f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 96, '2026-12-24T06:58:52.161811Z', '5e25881327ef96b6', 'legal_versions', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x017155b800f30e0d5bd38c4759b1a4a9fdd46851da910e058bdf45cb3a929e2d278d397d42e3308f139eda27d0c836ebb7c7f2a7e351054c50e5b5bfe61ff07b78', NULL, 200, 1, false, '\xca16b9b7b782de7d', 26, '\x18ceda7f6111266aa394512976464e8f11dce1e3d681fa9cef3dcd931117810b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 98, '2026-12-24T06:58:52.170034Z', '5e25881327ef96b6', 'legal_read', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x0109c9982436202cf97695b9d6430588c9daaf18fb7885af855e742f5ae223aeded9286e7de7838bf93d37b5edcd8c919620aa1773be883af69c6c4aa41477ab31', '0f9d80a4af861dfb71fba193be99d948', 200, 1, false, '\xca16b9b7b782de7d', 27, '\x9879fb510760115b827bed830421d92a4c3d9529adddc2c951ed9400ce65922a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 100, '2026-12-24T06:58:52.181769Z', '5e25881327ef96b6', 'legal_versions', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x01dbc3a1104f28db9bc3d89227eef4e66b5d6c3d06cf9ac162813860996845d4950e19731b5645500b9bd89932d2862be8b043630fc1690b346021009789e991fa', NULL, 200, 1, false, '\xca16b9b7b782de7d', 28, '\x9aaef949eb059e54e4cb761bbbbc5499eb6b3bbca87275b208fca45374d062e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 102, '2026-12-24T06:58:52.191751Z', '5e25881327ef96b6', 'legal_read', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x0183330ea476f0b0d2dcbd7e6aec8869b32316c6f7cfeb5b0614b75c6c7812169a12c155e1ad5f9682cfc116bdcc9e988bc7671218924947652b91b2f045e3deb7', 'ad5c702904a3259f6372aa3f76608ba2', 200, 1, false, '\xca16b9b7b782de7d', 29, '\x18803c0db64985c62e12a07bcd6ca8ec81c34f1a1f3e3e3a9154e56df51f276b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 104, '2026-12-24T06:58:52.204161Z', '5e25881327ef96b6', 'legal_versions', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x011e4019e255fdd77cdc3d84e7a1389b5bc983a5649c50129c87f0b19c15224c6cc61da69f6eaaf4d958f3dba5a617a389c665ee86802d693ebd0e98935ff53f2d', NULL, 200, 1, false, '\xca16b9b7b782de7d', 30, '\x5781af106a72dd1a33ff298f5c1ab8ccbedbfec841359a4ca93d58a23beebabe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 106, '2026-12-24T06:58:52.213584Z', '5e25881327ef96b6', 'legal_read', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x016bb0fab856042259ba437c1f4013f7fe843b595aac3b143918edb4d602a53d6fc28a4b82ca3f66818488099a914d42445c4b81221f95239da3aad8a6a3b45960', 'd85f390c4d80493fddbd13204e7cb95b', 200, 1, false, '\xca16b9b7b782de7d', 31, '\x412ba2b660533734da1d77414ff98ed9b643e981f057c75b49e1ba1be7431aba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 108, '2026-12-24T06:58:52.227495Z', '5e25881327ef96b6', 'legal_versions', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x0195908efd7147faadb8c372c57db73aea075f7dc248a7121bb6f0e9535cdfbc786b5060cf195fe0285bb1cfb944ad0a4bcf5aca7b36583a7c99da0439c379b711', NULL, 200, 1, false, '\xca16b9b7b782de7d', 32, '\x1507abe88f34debc2e51bb3046d4dc68de9dfb2825a275ca9486b8357bca92cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 110, '2026-12-24T06:58:52.236856Z', '5e25881327ef96b6', 'legal_read', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x012ef13cd9ef8c4de25d362858ad89e1489de354ca7803aa85dda2c5c64384f8ef657ba9d0ed1e5046650c09427a697bbd9c150141096a195e74aba40044ab7d3a', '691ddcb30fd1d2a6073159bbe7f723cb', 200, 1, false, '\xca16b9b7b782de7d', 33, '\x92fb3296b303215083ae395ec15f6c2aeecb743152ec3be678f3745263956a8b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 112, '2026-12-24T06:58:52.250448Z', '5e25881327ef96b6', 'legal_versions', '\x1512169eff9b1c2d3376783879be58a95014c0e2cab7b50a40bfc0c171656f65', '\x01218d228b8db595a574a9c5ea95b4522907b85344e387fe6de0edc75201817264bc72267eb5edd34d541195367c762fbf1bcad12ea95e35288de85c57829b6d0d', NULL, 200, 1, false, '\xca16b9b7b782de7d', 34, '\x0c19819a26b63fcd82bd2a3a16203af69c6ea5c93ba4ef5af4ecf2b1ed175d0a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 114, '2026-12-24T06:58:52.260061Z', '5e25881327ef96b6', 'legal_read', '\x1512169eff9b1c2d3376783879be58a95014c0e2cab7b50a40bfc0c171656f65', '\x01a2ec6019b2616d6c5c11c7a8e8b1cf65b57811dd500766f9274e38eced211070913ea9cc97a3945fb2e9b78d7da461c7e7edf27034299ed0b8f8ae436affeab2', '543073dc7beb67524d31c8790d28be42', 200, 1, false, '\xca16b9b7b782de7d', 35, '\xde63e487cc10674d3eb747be77ca12fe816321947116b5893863b0dcfe8e9aa2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 116, '2026-12-24T06:58:52.273Z', '5e25881327ef96b6', 'legal_versions', '\x28596042c63b75d84b34001e528a507d85eb22cc313414c7c780797ff7f42b49', '\x01814bb2da03bdf4395c352368c6a3c237a18d26c0d5c8db63dabc64e03d1c9b4a7db6bb56ca53a0465a75cb265c7dfa3284580a8aabc518c9fe54e2a4f60ba152', NULL, 200, 1, false, '\xca16b9b7b782de7d', 36, '\x377233d2a3c60567d0733b762062b05661f175c7e62487414eb9c253e9d744bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 118, '2026-12-24T06:58:52.282903Z', '5e25881327ef96b6', 'legal_read', '\x28596042c63b75d84b34001e528a507d85eb22cc313414c7c780797ff7f42b49', '\x01b9bee9e46c39e80190f4ac1d08c2c30397f22fa4383b75dde1ff8517d358221e9f72a2d76448e1e777f538ee82b8f544b0ab49d856a306c148f8dae0e0394346', '8a14f10096e593b6f7d127cc3dec84f4', 200, 1, false, '\xca16b9b7b782de7d', 37, '\x2721f65eab9844f914db5a61da3d26e52053599d2c7fd10a117350a39ee6ae4b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 120, '2026-12-24T06:58:52.295133Z', '5e25881327ef96b6', 'legal_versions', '\xb77c270705888e6c275f033df53d5343d826a2cddddc5261be6634002d370c45', '\x01c3bc8216e9703c664dad92a810f38460ce6338ca95f2e2084a4c1c7518f51f03032cbb4aa305170f4d047ed00d38fcbcf147b4946b7f9994b93075084bd8f09a', NULL, 200, 1, false, '\xca16b9b7b782de7d', 38, '\xe1c6f128fa1c75754d7dda114970000e41e1975ede88178ffbbfe3a2f8ab3ed5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 122, '2026-12-24T06:58:52.305138Z', '5e25881327ef96b6', 'legal_read', '\xb77c270705888e6c275f033df53d5343d826a2cddddc5261be6634002d370c45', '\x01eaf5fa13ef56844527b72c16b39e7d56036a7c098035364aff5e0e570947fb91fd2de728b4e18fd7e28652ab62df8477fb0f665df35b1c6316a19d0be1466cf0', '94c6242f99fd7ba4da9093b9e24fcb5f', 200, 1, false, '\xca16b9b7b782de7d', 39, '\x34534fc082c22031366976277370093b6b14cef74cf72540f0dd937c3e351741', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 124, '2026-12-24T06:58:52.316506Z', '5e25881327ef96b6', 'legal_versions', '\x1b2166a36d4736d7effa08ca5baf8ea755d747cd395eb95edda53bb5ba6cc28d', '\x01c8084da99a966ea26c56d6f7863f23ab6bd60dd20e3cc9fbadded24eebe36a1e3cd5e8943214c98ff630b877f4723593f6e015ddd5522a6b37e8a93dde6f789f', NULL, 200, 1, false, '\xca16b9b7b782de7d', 40, '\xedd1566fef0bdde243381c20c2e699a8f2b74dcd467693f2bb82d61e73449be9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 126, '2026-12-24T06:58:52.32652Z', '5e25881327ef96b6', 'legal_read', '\x1b2166a36d4736d7effa08ca5baf8ea755d747cd395eb95edda53bb5ba6cc28d', '\x011ca8876463d1d93bf4aa27ffa4a428920f59e0ec2632813d4d1ae47078f2b4a7ce9472013d979f794031a248fa0b5ce914962aaa648bd7ec32c133a32e4b7acd', '1bd6dcc54bea0fa0057c93118bd81b9c', 200, 1, false, '\xca16b9b7b782de7d', 41, '\x95e5d0f1402463e07e500a21860a46aa8e906ca5888656ed2bb7df83cfc961e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 128, '2026-12-24T06:58:52.338131Z', '9e4149d63728f3df', 'legal_versions', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x012f00d9d3b9096bbc88c7c76705e723cd75b2521c9f5270ff79c007c22e9bed283e4347a85988d404808718eb595dea8fd56960c37a1edcfa079264a14e5c27ce', NULL, 200, 1, false, '\x7ec8512a5befaee5', 21, '\xfa2c5d4ad401d6b0835238e4de8021554977d3828d9760679a4e16f597a9ce54', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 130, '2026-12-24T06:58:52.346553Z', '9e4149d63728f3df', 'legal_read', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x01744bc93eeda2a66866fc3797f9184f37776119feafa2d960f536f3f46fab9f272fe15bcbdd47806cbf15709a0a35513442975d619f78f492650ffc5e5ed9bee2', '83bcf015061225c00f816ba95ee1f2a9', 200, 1, false, '\x7ec8512a5befaee5', 22, '\x59b8de8c10fc00da20440eb9f505fe06fdb8d91c583b08f1aba39a49c1ebb862', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 132, '2026-12-24T06:58:52.356534Z', '9e4149d63728f3df', 'legal_versions', '\x691484aaabec1cfdd68cc1a0d93fda57c0b891e739985b321e1586d5616664f4', '\x012041d132f52ec2fcd392243a00989ad0207b97101eb3d29be21209fd619b17843d3308df234f2cb46b27a2e8e771f3d649aa2904c5675a005a28178ed1f6cd43', NULL, 410, 1, false, '\x7ec8512a5befaee5', 23, '\x2cf48a629f9f729fb09ffa2dc476341dde3ed0e9b06dcc7e98fe3b035da7d27a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 134, '2026-12-24T06:58:52.364135Z', '9e4149d63728f3df', 'legal_versions', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x01ff5d0e143603bde93a5b99a6af45f3996f8d426cda5be7429e5c0da0a44db4ad7218edb3ce666b91eb9539d4d1d79a85ebac63c21f69b2c0e311b3b4adeacd63', NULL, 200, 1, false, '\x7ec8512a5befaee5', 24, '\x67b5e0664d312c852ec2ee71b7e993ed743c6417ea25c1107b1948cbb9d0af2c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 136, '2026-12-24T06:58:52.372184Z', '9e4149d63728f3df', 'legal_read', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x0182ef85447550862afd1904ecd05a77eeb67b85819ac1eab288d0fc9ccb7828324b193794aa86045e83ea428a88d5e49c0991f8e76502d564280737d91d844cb5', '2d6688717b5805dacca62234f6f5439f', 200, 1, false, '\x7ec8512a5befaee5', 25, '\xe7ae76dfb12def60c5d1795fdb0a8c2fd29c08631397265c6ce21e7204a81790', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 138, '2026-12-24T06:58:52.383234Z', '9e4149d63728f3df', 'legal_versions', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x01be4f2fb8fdabe67021de1e4626c375c7699dc57453887a89a9c66bc437d9300bd47ecabc3f4a01e3e3d56ea822024ce7fdd7015762ea047f95b53dff91c67a38', NULL, 200, 1, false, '\x7ec8512a5befaee5', 26, '\x8a5753f6ab72b08d8d6cb74d2c4ac278d44b8c10191586f865b9a3132c686847', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 140, '2026-12-24T06:58:52.392376Z', '9e4149d63728f3df', 'legal_read', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x0135cdbc4e776be6b727bea5f236503fd16fa0205986c263a69d370a907f5642a7126b281e0d1e68763378c2f00cdae1d4ebd9fbe8571e5616b63e03ce147e1506', '747a535376aca725e23ade1c8b080392', 200, 1, false, '\x7ec8512a5befaee5', 27, '\x03b5650c4a15edb90c901c205015a3d38b36987e8ac51258a92099a9dab9b2cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 142, '2026-12-24T06:58:52.405209Z', '9e4149d63728f3df', 'legal_read', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x01633787692ed9a107fa24d12fbe5b28fff7e626f2c41080c575e5219d7865bdadaff141c94036192d70965cb4d17fe58a84e429804666e8f487c29cacece52d77', '5db3b922d5eee87c05de1621936dbb8d', 200, 1, false, '\x7ec8512a5befaee5', 28, '\x32899478851bd79c4e408106828cd005c0fe1f87404430165cee58900ca143ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 144, '2026-12-24T06:58:52.419647Z', '9e4149d63728f3df', 'legal_versions', '\x5f605d2fc5a35d91a8d15415d4ea30801bfad5b159c19f3b8a61cc6d3ea1227c', '\x01d2f623b01ad1db3ad8c20c0fdfcc48ccacdc8243948ac64ee59c3f0d6f67881317fda25fd2a9388163de20dac0c464cdae743ca8cfcb811e6f05658ed857b8b6', NULL, 200, 1, false, '\x7ec8512a5befaee5', 29, '\x8978ac1ec795332df6df8f4fc49d972d899b91b5b5651fdf5e05b75fac14644b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 146, '2026-12-24T06:58:52.429526Z', '9e4149d63728f3df', 'legal_read', '\x5f605d2fc5a35d91a8d15415d4ea30801bfad5b159c19f3b8a61cc6d3ea1227c', '\x0174b90342f3c675bc9324d55105891651b76ac4a12c6d684c3a83c6c931e471de9ddc33a46b9d6bff9b6055087ca6757eeb119bd2692fde3bb983064be08c74be', '5f547f0c01c70cd58049528629fdde9f', 200, 1, false, '\x7ec8512a5befaee5', 30, '\xe1df77a51565f3e177630fe02a9372b78017db036151bfcc812e13514c116348', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 148, '2026-12-24T06:58:52.442632Z', '9e4149d63728f3df', 'legal_versions', '\xb3cf55c2c9ea8fd25558683c61bbd727fe403107e50bda463b412d1ace7f7021', '\x01a7a13953ea9c81be7d33f0760e29045df4421b4e85e9dbeb1c9b5e45bc6c764e7423777053714d660d97c80cf3e3b0307f0403a5e6472bf513d89779571d3a09', NULL, 200, 1, false, '\x7ec8512a5befaee5', 31, '\xf0f79ef79d5d7e93df6fee938ebab37bcf7a87cecd86a660a036f188b6821f30', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 150, '2026-12-24T06:58:52.452044Z', '9e4149d63728f3df', 'legal_read', '\xb3cf55c2c9ea8fd25558683c61bbd727fe403107e50bda463b412d1ace7f7021', '\x01f7da96b3f69130c294d61fd310b4652c37e215671f5987d5e1c8a5eb1778bfbcf20e667f3988e0ee94d9c191f221710fa0669ae1ce43394dcc6ebaf1b4a2341b', 'a3585c9cb48cde3bec7586ecadb31456', 200, 1, false, '\x7ec8512a5befaee5', 32, '\x05278fb9baf5e446e0f8506fa0fa5efcb27701effc3b94995221ad17e22f0efe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 152, '2026-12-24T06:58:52.464004Z', '9e4149d63728f3df', 'legal_versions', '\x504433b5ac4d18dfa265d790b2170540c71ca270022520f1f611f2f74f66decb', '\x013052e144d60c01c7d4feaa090f8d3c502ab628670fd56ad0f86fb044f3174f4bc28b97f3159727ec0c272eb0901560d246deb8340f6a6ce7962cf52448bb1f91', NULL, 200, 1, false, '\x7ec8512a5befaee5', 33, '\x14d1d93f595fe09649ec41639364da3c0384e34c1229879bdcba3379aee2d93b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 154, '2026-12-24T06:58:52.474804Z', '9e4149d63728f3df', 'legal_read', '\x504433b5ac4d18dfa265d790b2170540c71ca270022520f1f611f2f74f66decb', '\x013667f4f730545b47e5afc3f81dee42fe963ade92f4587693a061bd731a708dce1b1ec2b377f080aa6c4fd7c1a261de2d8918e51ff5fb4e9deb835a4dd4723f2e', 'ecc3d25e5ee4f9d6e46b6c10521c47b4', 200, 1, false, '\x7ec8512a5befaee5', 34, '\xda615a684f7c82ad716947d29cdfff6600779a2937ad5e44a0d6012f7d5b5d7a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 156, '2026-12-24T06:58:52.48878Z', '9e4149d63728f3df', 'legal_versions', '\x33027686de300b0f3c6e507c3189e9316bab4b1516ae6c1afee88dbf9b126e4a', '\x013e0ee1dc0cec3a0bc10a0baf3691814e02c7ffc2c1d7c8dec26db2afac7c1c2824b44d9635105fdc7d2d9b5583de27c52c009d1f0d863e456d1d4852bfcc99a9', NULL, 200, 1, false, '\x7ec8512a5befaee5', 35, '\x3b5bd15bab1bb91b095c55698d62293b0fcf8bdfc1a67005052d3d9b00c270a6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 158, '2026-12-24T06:58:52.499127Z', '9e4149d63728f3df', 'legal_read', '\x33027686de300b0f3c6e507c3189e9316bab4b1516ae6c1afee88dbf9b126e4a', '\x0182d915a73b61eaad6cb2a03ee5d6eb2af43ff3884b1cc6f46bb3daf0ba0bb556b80875aa7a6d2bab5227835db62a8020c5201ccd9dc6583deae10da311942abb', '3114d7704a4d40615212dd55f015ac16', 200, 1, false, '\x7ec8512a5befaee5', 36, '\xeb8b36feabcb327df722c61667c1766acc9ce47aa3541b5cf94be7fc5dcbcca1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 160, '2026-12-24T06:58:52.512254Z', '9e4149d63728f3df', 'legal_versions', '\xc78306ace22541ececa2c8d26168588ff61b2eb72f238a1ebce4e73c042c740c', '\x01ce180e4efbd820a81a569668e74eaa0dc1b81b2b455b32cdd2a4e174a728742a92b0f30f6ca0e021bd57643c8773916536b1f186718686e25b88cbe24b72bc9b', NULL, 200, 1, false, '\x7ec8512a5befaee5', 37, '\xd1440af260c2c359f9957a674d99578c885c1c1f1bf53b223d35e1220579a260', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 162, '2026-12-24T06:58:52.522754Z', '9e4149d63728f3df', 'legal_read', '\xc78306ace22541ececa2c8d26168588ff61b2eb72f238a1ebce4e73c042c740c', '\x0136b69acf73b2560416abf8cbfdb04cc2ce69c90fc009cd3ad9833aaa4a62807374cc6a9f532ee60e95f6e17c57823bfecba56890ed49c8542c334f83af9cb340', 'cd396f353c1e17e20264ef92410cda2d', 200, 1, false, '\x7ec8512a5befaee5', 38, '\x6d670698e4f38b3cde62a20c260159b8b49a6ffe44b34f0a562dd0e154625aad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 164, '2026-12-24T06:58:52.539495Z', '9e4149d63728f3df', 'legal_versions', '\xbe493c2bac75a63570a3479a36aded5f93d39b69742a4add4ac6ea4fc8cb2baa', '\x01de91270afff79b3047d1c6b339a56afe5305578cf6dbb184f8a216f910794f90942c1027f1b3f0b68210540c8040c7e5212a489711330e27570341950a31024e', NULL, 200, 1, false, '\x7ec8512a5befaee5', 39, '\x0403da67a2542928b8aa66674c72bde0a4b15e141a07ed2f3013b5facd1e5c45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 166, '2026-12-24T06:58:52.549094Z', '9e4149d63728f3df', 'legal_read', '\xbe493c2bac75a63570a3479a36aded5f93d39b69742a4add4ac6ea4fc8cb2baa', '\x0193dc77169f87df48f20c780576476004b8012e55da5a2059d69107cd53267c1b5a040153c817c05ce5506e86291a8bb7cd90143bb96fdec60246fb1945364026', '92bea621ddf7940458bdb132158553ea', 200, 1, false, '\x7ec8512a5befaee5', 40, '\xa805f56885383b778059ff71a5b747f7ea30054857f2767c7f9915a0046ea43a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 168, '2026-12-24T06:58:56.436083Z', '5e25881327ef96b6', 'create', '\x7ceb39d3b2c9e4c7256adb4b55604b478017670f67f109ef958365f27254e2d5', '\x01f946ab1567ca2c0f77de20ade480ad3f2da6911bfab7d50a463a1a51aa85bda90f576b77ba6e8f1b7afd66c26cea4e0aa0be353fe69131895d783d07519c421f', 'a48085af1ba01844821470c3cced1e78', 201, 1, false, '\xca16b9b7b782de7d', 42, '\xbb964f0c2a89e0873815d4a795b7ec343083705e9b7e02d657778fc47192e58a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 170, '2026-12-24T06:58:56.481547Z', '5e25881327ef96b6', 'create', '\x4694c1aedd4247c023ac864485d75d203dc1f3b8c6328f11beb6479474dfdc16', '\x01703d27acf5884de7656ab1c8d33edaa288ea14f97b82a4805705f8ada01f2149d734d1df4f87a7b921baa45ec8a018f120c8d180d2ddb8cbb4e4660ecc89c239', 'fc491ccaa732577c496953468e6ebb12', 201, 1, false, '\xca16b9b7b782de7d', 43, '\x204bd29dddf32e30f0927b4a6c3297b6962adc58f3a09e2096eb269839c83f2a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 172, '2026-12-24T06:58:56.519429Z', '9e4149d63728f3df', 'create', '\x0d07b13b26effae88760a1b41c662bd83f36ff9b48ae3bed82f984cbc4fbb6d2', '\x01940012466d7bcd3790dc78e830351b54d4e2a21ecc16b502a3a3077648fdd0bd10a7daeac5edc661fe8ba46b32b480851bd89b0d54d10c11569f48e69e872fa6', '328ce254ecd554cbd3ee183a3359b47b', 201, 1, false, '\x7ec8512a5befaee5', 41, '\x309e55a24da35914c7630e5c6216e149c6f042382335b1559fc39ea4fcbe0ccc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 174, '2026-12-24T06:58:56.555988Z', '9e4149d63728f3df', 'create', '\xc431b33d465790309b03677f1bed2b659d2c663ad66884f031701fd67ba93c9a', '\x01f05ec523d5fa1fba2c96713025b2e6aad6fb2126b6a6193edc597bdecdb302a7bb0487da0552ad236f486e48b748edd7b6f9148b2ce67a200afe43c6518093ff', 'c5882df6a8628ea561146d83fede7f91', 201, 1, false, '\x7ec8512a5befaee5', 42, '\xc2e393345e82c6b7413bd79ee1f9ba81bf613772735b8f031bb68bb28245fb45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 176, '2026-12-24T06:58:56.565748Z', '5e25881327ef96b6', 'legal_versions', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x0153818de0511db78a4cec481033ece78f966187782fa4e54a28a36bce5ff7adb3b3f4e1707c0fc95f50b3967a644c3a3830e14a8dfb26e9f2394b0a8793028dba', NULL, 200, 1, false, '\xca16b9b7b782de7d', 44, '\x70bceeaf13ea4932ed43cff6d201389e07571579088ed8dc0adb093082c2339e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 178, '2026-12-24T06:58:56.57431Z', '5e25881327ef96b6', 'legal_read', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x0110456d1be17e1038c5c9c729b9bc54c97a658bb9915cec2f9037f16a403d16e096ce8c86c828b6ef2a00674f0b6b09a596570a105224b8e0002592b18d48b4b1', 'ad3dde65c806dcc78218f47ad7d13fbf', 200, 1, false, '\xca16b9b7b782de7d', 45, '\xbe965813a4cf5efc2002ed18e34ae8f5093f2bdf5da75425ad1fa3036bb8c628', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 180, '2026-12-24T06:58:56.589348Z', '5e25881327ef96b6', 'legal_read', '\x442091fcb21f1e738281e5fcf3f34ec79211b917a06622a3f835fad3b152a821', '\x01135ee581c1a7b613c5294f86155de7c600d036a6901a2ceeb33cc4a4f853616d359457e6df0e7535b185c935812f57b522f17e4062c03a7ec20a46c7e94d5343', '89298fd17e3c3e591e811177eefd2ff4', 200, 1, false, '\xca16b9b7b782de7d', 46, '\x9dcc0b76d4d2821929ee77039c9f478e6807ba8d4ffc6d3cd20568c19ce0e684', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 182, '2026-12-24T06:58:56.600963Z', '5e25881327ef96b6', 'legal_versions', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x01e2c7ed2b492ec415fee89b257454af671458f93e021d4b39369e7081973f3ee0ecdb46cc712e5555adbf617262920fa900b6a78ac2f98524320e792ef0257d6c', NULL, 200, 1, false, '\xca16b9b7b782de7d', 47, '\x9f38881c3d53ec9fe468a8110401da6dd79b43d92bc2442c6e4e859a5f28d3de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 184, '2026-12-24T06:58:56.61093Z', '5e25881327ef96b6', 'legal_read', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x01a014bb3b73e22bb493721b4ba919a2a82be204c85d6a6d5ed197f0fe53e7d48bf7e269b9d09f6721212e861c5fd2b06622fbe0c28f14b9639c94a58bee6dc441', '6ed32d442fc9160802652d853d942e69', 200, 1, false, '\xca16b9b7b782de7d', 48, '\xb6d8d920df0f7befe3a336b323ce35c58fab006202ccb0c119f69b9617c55bfa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 186, '2026-12-24T06:58:56.624021Z', '5e25881327ef96b6', 'legal_read', '\xf06e705c06baea55e8664f7548a2d34b3348d3b966c92638a1af50bf4516ec44', '\x0112db9bdad19f95c6523450e16cf6b8e85ba311d8893e32250cc5220047ea95f699d75b679c3da6ee76207a9030ad680ec69195f3656306e0d7566093568a5415', '46ed313517df2f428c7a6455b3408d41', 200, 1, false, '\xca16b9b7b782de7d', 49, '\x5b3fac779520d231ae235499921fbe03e4209023b1000aedb2bf8abecb0faac6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 188, '2026-12-24T06:58:56.635498Z', '5e25881327ef96b6', 'legal_versions', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x0136a612787b8e906779bd6cd3f220d6c1d2f747b0d04fe30157bf5fe54d25a32a498d385e0809da9b7c5b7120049c3cedcf8d687c1acb9b5b59a8a5864265b01c', NULL, 200, 1, false, '\xca16b9b7b782de7d', 50, '\x1eb2a342c2924ba3a3573d579f50547e6aa726eef68f92132d7071f1db715520', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 190, '2026-12-24T06:58:56.645076Z', '5e25881327ef96b6', 'legal_read', '\x8672baa52e49d218b0be5542baee64b05504819f58c919e6b60db19cf52d7a68', '\x0158db9712023708b35f6d48122c1f1631744fa7bdf923625cca7ced120c5ee20fe1ca3298337e3d232789fc63f157beab77e51ff5182df14f4b35de67f3f113fe', '0f9d80a4af861dfb71fba193be99d948', 200, 1, false, '\xca16b9b7b782de7d', 51, '\xa458d0c83357b83adbb699a0bd7582598aedbfe465b8a4ff611a8e5ff79b23e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 192, '2026-12-24T06:58:56.65696Z', '5e25881327ef96b6', 'legal_versions', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x0113441fd582329d6a421252820bb7c801bc7d234b694c9aeb9ef79cbaa1a9621a66b2c0d466995190277668dac3966ff39bed53d436886eaaa66fd9df4d3dfcb6', NULL, 200, 1, false, '\xca16b9b7b782de7d', 52, '\xbd186e4e7a1610fd772b601038d79fcbb0277a83a00bb22857ae64665729ad6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 194, '2026-12-24T06:58:56.669087Z', '5e25881327ef96b6', 'legal_read', '\xe31b803c16fb1e0537ae2c3027464694671e8abd36c6dddda9c752799f13c995', '\x01969794fc8f7effa7640b683a59557ba348879ebeb16d60293f6c1445b2add98e26b5f6fa5ce01ae7867bd31e9c4659a45814027be52dfaf69b14449f3e13f015', 'ad5c702904a3259f6372aa3f76608ba2', 200, 1, false, '\xca16b9b7b782de7d', 53, '\x92f49ed0944c49abeb4a5ab87780c60e60eb141aed4006f258f4fcfd3814162e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 196, '2026-12-24T06:58:56.687316Z', '5e25881327ef96b6', 'legal_versions', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x0104b297d7926a9702d02b7dc83ce10d67b20d933e4624a0e30e3c60dc3e488cde722b351e6e573522cb10dbe03c064521338e0c984eae0b76c5d16bc451bcafb5', NULL, 200, 1, false, '\xca16b9b7b782de7d', 54, '\x66d893bd8ad147c678b0d752f17bd64f46d3658ba57255554cbbb7903d44dfab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 198, '2026-12-24T06:58:56.699682Z', '5e25881327ef96b6', 'legal_read', '\x164f24feba131964b88a0b4b8c74322e2f95522086d3ae722caef1ceecb2d7da', '\x01957ed32b877f388d07b9665964a573820a7409412d68ce7b13824dba6fded6233d53dcc1c0585214d8e0bc372400c5962ae9a5020720174af11140a4a372f6c0', 'd85f390c4d80493fddbd13204e7cb95b', 200, 1, false, '\xca16b9b7b782de7d', 55, '\xd2ebf810482ba61696a904db0bf7866cf73d78065149bffd2e1d9fe3721d2aa6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 200, '2026-12-24T06:58:56.714155Z', '5e25881327ef96b6', 'legal_versions', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x0171ba5f409fae14492d9751be0a654d339051d7fd83eb8e5007f87f2d93f74239d08e084e50d0101d094ae84dd08e468fec32f48d01330dbb9b208ddb99fd658c', NULL, 200, 1, false, '\xca16b9b7b782de7d', 56, '\xecc3392ac1a1698f8b574f4294ca62ad4b4e6798c2b0a8b0fafaf91a937e5c6c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 202, '2026-12-24T06:58:56.726607Z', '5e25881327ef96b6', 'legal_read', '\xd0a2a2fea9eefdd16c4938e6c0dbd21e77c2083686fa0fc99a3a565044759ecf', '\x01ca76be3b0fefd7d534bb553001246e49d2ea5413b212ed117f2471faf88f7d6b6017adbb189d2e9a147318a4700a74c9f1ef7f16bbde8b45978169f9e521f39f', '691ddcb30fd1d2a6073159bbe7f723cb', 200, 1, false, '\xca16b9b7b782de7d', 57, '\x537555975c836262655e9801a964d12d08ab94d455c41fb13db68c82188c458f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 204, '2026-12-24T06:58:56.741516Z', '5e25881327ef96b6', 'legal_versions', '\x1512169eff9b1c2d3376783879be58a95014c0e2cab7b50a40bfc0c171656f65', '\x01c93755cdfa5d7688c29814a705fd772a5f5f738f19d1ef3154cffd2a101a90c297b6f9126640dc0badda5b47ab80e8ee3b5bf9de44156c9496e92f3734876ce1', NULL, 200, 1, false, '\xca16b9b7b782de7d', 58, '\xfba775129e6d2267ef56ce43fcf92645267bad71462a86e01cda9d506a4bdb1d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 206, '2026-12-24T06:58:56.750596Z', '5e25881327ef96b6', 'legal_read', '\x1512169eff9b1c2d3376783879be58a95014c0e2cab7b50a40bfc0c171656f65', '\x01b43aa17d71c2eb80d469ea92df458459f5e48674f66d03a416211e812ee48af0e7ef6baaaa94edb5e882358f98444f739c6d838f36a72685f2420d5ae620b9d7', '543073dc7beb67524d31c8790d28be42', 200, 1, false, '\xca16b9b7b782de7d', 59, '\x2872240a3dbd9a07b221c4ac63d8610a476328398d8fa53c86c3257e913e3471', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 208, '2026-12-24T06:58:56.765245Z', '5e25881327ef96b6', 'legal_versions', '\x28596042c63b75d84b34001e528a507d85eb22cc313414c7c780797ff7f42b49', '\x0143c6ea6d77046460d5e3fd835f541fa8c043b3a363ced5041ac0fda62eb3102efc45882e2ae655fd9b5d3212d3db12e803d06e8bc4a3481da185baf0c02588d0', NULL, 200, 1, false, '\xca16b9b7b782de7d', 60, '\x8acd6e57f545de8a5d092196e9e9ca7574a9592ea7473bc5dc27f8e59e6de795', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 210, '2026-12-24T06:58:56.775139Z', '5e25881327ef96b6', 'legal_read', '\x28596042c63b75d84b34001e528a507d85eb22cc313414c7c780797ff7f42b49', '\x0197bad16b569f177a286d2c5baf61d7f66fecf1efaf0441a2a9669f5abd8e2a247cd044fdf2309d5035baf943d14a361bf90c14d6d70b587c87e169b26d873a52', '8a14f10096e593b6f7d127cc3dec84f4', 200, 1, false, '\xca16b9b7b782de7d', 61, '\x90d1f1e81326949ef45de887aaa7c61310989d2f8ad7d5f30e4cba5371ba3055', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 212, '2026-12-24T06:58:56.788951Z', '5e25881327ef96b6', 'legal_versions', '\xb77c270705888e6c275f033df53d5343d826a2cddddc5261be6634002d370c45', '\x01361200e459ddc9f20c2e966668fbb66dfb0dc58bb8b763e3d1450f7674e9699b7682b35fcfd6a0ed14905ee0a648ec714b337344c5f5f90991951785c2d818e5', NULL, 200, 1, false, '\xca16b9b7b782de7d', 62, '\x2715cd7e8c5f27cb3e5fd855d262956197a5b7acfb75a832cc3f12902328d6b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 214, '2026-12-24T06:58:56.798879Z', '5e25881327ef96b6', 'legal_read', '\xb77c270705888e6c275f033df53d5343d826a2cddddc5261be6634002d370c45', '\x01d6fa230c7ea65f87ecc879d9de977a3e33e3ec2d2638269c1131d8a4e9739348027737982054bf4bfb5d8c6996f96854b20c499f93f681cdca554739b92f4ae1', '94c6242f99fd7ba4da9093b9e24fcb5f', 200, 1, false, '\xca16b9b7b782de7d', 63, '\x64decc392c4a3fc5d07ea8f3e25d6b0dced31f4d6482b715620774675bff1e33', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 216, '2026-12-24T06:58:56.815798Z', '5e25881327ef96b6', 'legal_versions', '\x1b2166a36d4736d7effa08ca5baf8ea755d747cd395eb95edda53bb5ba6cc28d', '\x0148669ad6cf7d3d7411944016e03bd54cade39dddeedec9794cdefa2f3689ca112336eba8738fca04450c4ed44a12df78673fa826cc5d9be3ba20c44dc98e3376', NULL, 200, 1, false, '\xca16b9b7b782de7d', 64, '\xd12eeb70058b722e3faf7124c81a5be1d858ee6164775e188bfdd927a1670ee9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 218, '2026-12-24T06:58:56.826513Z', '5e25881327ef96b6', 'legal_read', '\x1b2166a36d4736d7effa08ca5baf8ea755d747cd395eb95edda53bb5ba6cc28d', '\x013ae0edb6e50adc0a46e49eca2a272e1bdc9280f540a537db4b40275aa167d19e10de81cad3e403c751366feec22c2743af5633632eaff7f139f1fc1d55024ca0', '1bd6dcc54bea0fa0057c93118bd81b9c', 200, 1, false, '\xca16b9b7b782de7d', 65, '\x55b1d47a1060b4633a0512393b0aecbea41700fdb9e726da620fda7288e25b5d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 220, '2026-12-24T06:58:56.843883Z', '5e25881327ef96b6', 'legal_versions', '\x7ceb39d3b2c9e4c7256adb4b55604b478017670f67f109ef958365f27254e2d5', '\x01db707236c06a93c14bffa8389b75b908598722e4c874db300eec3978f405d65e11cd24eed090240500d2f822eb44beb69c0dfe052273ee8040c979ed4cdc7186', NULL, 200, 1, false, '\xca16b9b7b782de7d', 66, '\x8d87468c3e8f72a098ca6926e8059c7340881f18bad6186f323dd0e2b37f0bad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 222, '2026-12-24T06:58:56.854913Z', '5e25881327ef96b6', 'legal_read', '\x7ceb39d3b2c9e4c7256adb4b55604b478017670f67f109ef958365f27254e2d5', '\x01f75ce2e3a8ca9ed165c195b816b2ab7b366df22119ada2939f246b10528e1f27409c03c9965752b254bee79f041ae3dcb3e458d9d54a81bb2fbfe4167e56a75f', 'a48085af1ba01844821470c3cced1e78', 200, 1, false, '\xca16b9b7b782de7d', 67, '\xc3d94d1272e578c990d643f4866b620485357b56f3ce7bab31a30d632cd7e1d8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 224, '2026-12-24T06:58:56.867215Z', '5e25881327ef96b6', 'legal_versions', '\x4694c1aedd4247c023ac864485d75d203dc1f3b8c6328f11beb6479474dfdc16', '\x01301f67c52b1a536ecf76e4bf70c5672092092e2f8cb0986d3cfaff9e09fa06f24a59a1f50bb15e07862970af18652629d609469524765747a0c5b36581e2b963', NULL, 200, 1, false, '\xca16b9b7b782de7d', 68, '\x8242fbcee8e35b0df0deaef257b3e572593abc4e1630a191f5218d8f3889ccbb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 226, '2026-12-24T06:58:56.876024Z', '5e25881327ef96b6', 'legal_read', '\x4694c1aedd4247c023ac864485d75d203dc1f3b8c6328f11beb6479474dfdc16', '\x01bdbfbe5b8c7bee6fcab3653e7bf1098bae7f9bb62c77e471e14f3d39dba860950032595f5ced478757bea90548fc711cbfa1c456e68249035f50fcca09498d02', 'fc491ccaa732577c496953468e6ebb12', 200, 1, false, '\xca16b9b7b782de7d', 69, '\x94a03637f2d7a0536cbc55b60ddddcc8db85a3e14e19fca72a5cb5a862f7bebb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 228, '2026-12-24T06:58:56.889992Z', '9e4149d63728f3df', 'legal_versions', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x01413d7f103be3c2f40eb1508f9beea6d687de98158a11dbed359252881291e06469aba0947888b96be11fa42f6465acb2bb365c6f50a1956c995a3847a7441f00', NULL, 200, 1, false, '\x7ec8512a5befaee5', 43, '\xaebe2197edde35f558adc529afb05e661be64af6b4155705fa71e816a478f7a2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 230, '2026-12-24T06:58:56.898561Z', '9e4149d63728f3df', 'legal_read', '\xc6d5eb9c0310592a3205b70014bed318d310aa23ff6cf7c73bf3d4aeaad08499', '\x0185a1ce4bcc4d8b3783a3992ec1c2a28dd51faaa156766c5e6067e627e6496a2a07b2467663ae3d10dc07f9bc369cf703a293d84a29ef0481e06f58c74178ee04', '83bcf015061225c00f816ba95ee1f2a9', 200, 1, false, '\x7ec8512a5befaee5', 44, '\x72ca7c05be06f77848e53fdc1f769ae0a62c479e5f4022c867e27eef90093c8d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 232, '2026-12-24T06:58:56.913082Z', '9e4149d63728f3df', 'legal_versions', '\x691484aaabec1cfdd68cc1a0d93fda57c0b891e739985b321e1586d5616664f4', '\x011d463e2fc3b9db80e57839e6c9dd572fb2b5ca6192328b85c3431f89250736b46b398d5da4c40df23683f0658ec6eded0649c4a9ffa1d80c16e541d5845dc55b', NULL, 410, 1, false, '\x7ec8512a5befaee5', 45, '\x052f662944a4de671c768ac041bd00e00641e1db480968f91398be8c99618bcd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 234, '2026-12-24T06:58:56.921873Z', '9e4149d63728f3df', 'legal_versions', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x0124326eff1afa4a1c4b94e4c081b0bb3c7d72e3e7be740779879fbf930b097450e1bf3f05952503ba2024e0ae1c1e9fa6ace895f90f43850e45313eaae47b7f8d', NULL, 200, 1, false, '\x7ec8512a5befaee5', 46, '\x941eda9396dc10c0673ead80ada1d5eee7e8af93319c5fb35e19d9456663744c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 236, '2026-12-24T06:58:56.932631Z', '9e4149d63728f3df', 'legal_read', '\x9f7c2dbc0f32d63031116eefe65f18277b4e37ff7aca8d643d54aa41ca8d96c9', '\x0173a56853f5fcf59644b4dc12104d460fba451eb2fe341fea88e12f9478b89e9e76f14ce102ee8dc700ae85bc832375f40d80788b6ab1db54b920a5608d61bd4e', '2d6688717b5805dacca62234f6f5439f', 200, 1, false, '\x7ec8512a5befaee5', 47, '\x058aea2a1bcf065d1cb16cedf90301d7947ba66f984e6df3467144f9e7ddfb4f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 238, '2026-12-24T06:58:56.945449Z', '9e4149d63728f3df', 'legal_versions', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x016e5e176538a2541d621397d157b9ca0ebd845a5253d245e0498c01bf542951a4a63fc9d1be679a01d181e0262717607a93adb640336830affc9f7dce77883b6f', NULL, 200, 1, false, '\x7ec8512a5befaee5', 48, '\x2ea2acb4650bd3a98f97dbdcaec46958d36634a9d4ad51962f4da038ac96f931', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 240, '2026-12-24T06:58:56.95368Z', '9e4149d63728f3df', 'legal_read', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x010d88f3a8d903f46ca51cad96858fb62846dd18c54232874bd5806677b8d4034557576cd7c3b7eb4c63b796b0c1e8d749959b99910cb1d6e8082a7345b897ee83', '747a535376aca725e23ade1c8b080392', 200, 1, false, '\x7ec8512a5befaee5', 49, '\x834222a5921c8626178caffcdea90c5758000870c6928fc102fae3547da6ec2f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 242, '2026-12-24T06:58:56.964794Z', '9e4149d63728f3df', 'legal_read', '\x49831cd6cfcf7d25a4f61c26cdc72533c552f51db1f524b554e2efe8ce01e0cb', '\x01eade49f0ef83a4f040e314e88ec8902ae4b47092da180da852b59544d705e193e0437afc3474fc7b0025ed13a4b6de6b0ddc7c798fc047eb529bec655703c4b5', '5db3b922d5eee87c05de1621936dbb8d', 200, 1, false, '\x7ec8512a5befaee5', 50, '\x23630e3377ad4961074fc25b9cd88f1feb10be6c60e5f9466209dd369fefc54d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 244, '2026-12-24T06:58:56.976012Z', '9e4149d63728f3df', 'legal_versions', '\x5f605d2fc5a35d91a8d15415d4ea30801bfad5b159c19f3b8a61cc6d3ea1227c', '\x0161455661a9a82184bf8d94ac23f438ab726cc5c452c19e29136a3a7bad53ac3b5b97dd88bf207b17d759ebb4290c2ceaf16daceddfa3b96bb7a705e623c05d43', NULL, 200, 1, false, '\x7ec8512a5befaee5', 51, '\x53132e3e34013ba79cc9babbd2dcc2c4aaec42891c770cfbbc82f251d8ae3388', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 246, '2026-12-24T06:58:56.983739Z', '9e4149d63728f3df', 'legal_read', '\x5f605d2fc5a35d91a8d15415d4ea30801bfad5b159c19f3b8a61cc6d3ea1227c', '\x013fb290bdee94569c3c33c3486b61a9dae6a7f2bb99b0007a81ce8b7ba653d34ae19b594d95addf5de1e4fc1b2e6da2cf615e77583ff4607353cab4bf7d2dcc0d', '5f547f0c01c70cd58049528629fdde9f', 200, 1, false, '\x7ec8512a5befaee5', 52, '\x8fc300f8948f7bd1f1ea0a87224b10edf22dcff896aaa4cc9edb5175e27ab203', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 248, '2026-12-24T06:58:56.994389Z', '9e4149d63728f3df', 'legal_versions', '\xb3cf55c2c9ea8fd25558683c61bbd727fe403107e50bda463b412d1ace7f7021', '\x01fb2ba0b5760bb2fa1e2a6da5bbd4934879f7a2b8bd1ad3450d386388a99459f1c88127a76b396a50caacdbcdc2c8bacb42eeaf3390d5b4d4a79a47b27f6131a1', NULL, 200, 1, false, '\x7ec8512a5befaee5', 53, '\xa2106d9ab51b7c3d8f1dc819a7cfabd469bd19c5cf1dd3d0cd34fdeb77cace36', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 250, '2026-12-24T06:58:57.002494Z', '9e4149d63728f3df', 'legal_read', '\xb3cf55c2c9ea8fd25558683c61bbd727fe403107e50bda463b412d1ace7f7021', '\x01a2cf65d90b64a7428cc3f7b35fe403523de8f4474b3b96ac95783031aa25aad1d5063e1d6f92fe76aeeb07a404409a952a0e253934b1ab3e4c1205ff5e13c0a5', 'a3585c9cb48cde3bec7586ecadb31456', 200, 1, false, '\x7ec8512a5befaee5', 54, '\x293f5afd82c744e05a404041427c4c44fcd75434bd502e023c08014172d986d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 252, '2026-12-24T06:58:57.013803Z', '9e4149d63728f3df', 'legal_versions', '\x504433b5ac4d18dfa265d790b2170540c71ca270022520f1f611f2f74f66decb', '\x010a74394edb912a98ded616af789b2a87163276b7b89d80f5f9dda2f19a492133cfd98e1fec938a250eee72687581dbffbc994c6ed94f427380721b3183c62567', NULL, 200, 1, false, '\x7ec8512a5befaee5', 55, '\x0fd2456b42e898f28c566e3e5d865b481347f79eb2498bb0f8983d65e314c920', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 254, '2026-12-24T06:58:57.02212Z', '9e4149d63728f3df', 'legal_read', '\x504433b5ac4d18dfa265d790b2170540c71ca270022520f1f611f2f74f66decb', '\x0140bf77a0c5fa19501d79116176b58bb5b82c7ae6372ccc96e5154e4c89a8eb08ee3ea3809aa1ba1f8232b321c0a7cd5e6c65f3b6889431727fc7897ee4a03dad', 'ecc3d25e5ee4f9d6e46b6c10521c47b4', 200, 1, false, '\x7ec8512a5befaee5', 56, '\x870e79151da2eca5e5a1749917ec42be2456dc2a6614d961719b6856b9d5ea39', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 256, '2026-12-24T06:58:57.035339Z', '9e4149d63728f3df', 'legal_versions', '\x33027686de300b0f3c6e507c3189e9316bab4b1516ae6c1afee88dbf9b126e4a', '\x01b5d5f59a8f521a690b5a9bd36dd220d10c3f7d28b97d322468f8ece60f3bf02a78c399321caffdc8861ae3bf36a168f74aeaeb29c45cb1b0d3b2b6be93bdaa71', NULL, 200, 1, false, '\x7ec8512a5befaee5', 57, '\x90aafad5fb2e7792432e72854c54b5b7891c2bd2d51cf500bcb582b9716cd1c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 258, '2026-12-24T06:58:57.043415Z', '9e4149d63728f3df', 'legal_read', '\x33027686de300b0f3c6e507c3189e9316bab4b1516ae6c1afee88dbf9b126e4a', '\x01b1bdaaee7c8731e984453a9d0a7e13909a59466e29e404f19e468eeffc6fbeadfc2056eeb462682e6a8a0edd4cd1678c596ffceebf92fc6eaca3807066bcdd67', '3114d7704a4d40615212dd55f015ac16', 200, 1, false, '\x7ec8512a5befaee5', 58, '\xf048561d133a69e960a13e5c40793886c758b436673975474bf98626d96e290f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 260, '2026-12-24T06:58:57.053574Z', '9e4149d63728f3df', 'legal_versions', '\xc78306ace22541ececa2c8d26168588ff61b2eb72f238a1ebce4e73c042c740c', '\x016d0b700330be58f84ccdc0f9838a687f3f75c4fa938bd2a195989316224ba232039d65aed86b4f2b7fbc39595ab2877442301ad13d67153b2b946b39be6e1b9e', NULL, 200, 1, false, '\x7ec8512a5befaee5', 59, '\xf2db52d0b009cbe422e07f07702fd4a136165a40ebfc9211476945b6ee55d1bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 262, '2026-12-24T06:58:57.061904Z', '9e4149d63728f3df', 'legal_read', '\xc78306ace22541ececa2c8d26168588ff61b2eb72f238a1ebce4e73c042c740c', '\x01edf28b96fdd8364ed577c1d87bf79f4f27ff2cf584a8a9477733494d05ba95bb788a0fe38faa9f220c3be3a1473db212d7bf507db3bbfbb85206d2c70e95cb2c', 'cd396f353c1e17e20264ef92410cda2d', 200, 1, false, '\x7ec8512a5befaee5', 60, '\x852b24a74adb0966bcf9543e21c646298ca5bc6647ba382cdbae1bcc6b14af72', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 264, '2026-12-24T06:58:57.072364Z', '9e4149d63728f3df', 'legal_versions', '\xbe493c2bac75a63570a3479a36aded5f93d39b69742a4add4ac6ea4fc8cb2baa', '\x0140d3b390aa603590f0e5b9f96aa1b9db13d56ecd03216bfeb4919872bffbccf762d3b8de21c8b188a76723c8b4d5497bd879363f380ffaafff871259f49d7b2f', NULL, 200, 1, false, '\x7ec8512a5befaee5', 61, '\x3f4307769706e76b4d33e241b5bb5f9eab40607914741519348743691d8e220a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 266, '2026-12-24T06:58:57.081469Z', '9e4149d63728f3df', 'legal_read', '\xbe493c2bac75a63570a3479a36aded5f93d39b69742a4add4ac6ea4fc8cb2baa', '\x015e84929188aa1fbad91e931562f45d380a7f2de4ec1526701c98d53f86ffba008896c6df0cc3daeca1b8b8a591e003fdb55d9fd4cc64b98f23d786939dc93dbc', '92bea621ddf7940458bdb132158553ea', 200, 1, false, '\x7ec8512a5befaee5', 62, '\x445efdbd4e9fd472bcc861cf8ca8ade84695da9810e63a66994bba18364f0d6f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 268, '2026-12-24T06:58:57.093484Z', '9e4149d63728f3df', 'legal_versions', '\x0d07b13b26effae88760a1b41c662bd83f36ff9b48ae3bed82f984cbc4fbb6d2', '\x01929bc6e969ab04ecc5e9f9f8f543139deb8ad8e21c06db13548c6c73bfa31dbd6e69d01b16a1e5892a5d27767556fc3017641dea96f35de2dffa54daae4a33e5', NULL, 200, 1, false, '\x7ec8512a5befaee5', 63, '\xb258b936b2688e5f0c52c82c0b12bab2bbaeb0ba2bff4afa94af502a68d98ff3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 270, '2026-12-24T06:58:57.102447Z', '9e4149d63728f3df', 'legal_read', '\x0d07b13b26effae88760a1b41c662bd83f36ff9b48ae3bed82f984cbc4fbb6d2', '\x01e801d96d7ef1ab482b7205e8f3fa060ad582773181c10ff57808d0c0262bd5df33985e71d3361d37e0f438231b09d72ff279f58368f889240c199e247d3c4b07', '328ce254ecd554cbd3ee183a3359b47b', 200, 1, false, '\x7ec8512a5befaee5', 64, '\x69a0a7b8d3edad73a041cd0cf6e4d34202d629803cf5bc956ced57557312972b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 272, '2026-12-24T06:58:57.11416Z', '9e4149d63728f3df', 'legal_versions', '\xc431b33d465790309b03677f1bed2b659d2c663ad66884f031701fd67ba93c9a', '\x0175d7628562d3c7596695f52f06854dbedc05e95477114f8ac3627bc94bc8fc604a5edc39e2f644dc00527b8505afdcd7af62e7534acf5a1d021530a58ef1f120', NULL, 200, 1, false, '\x7ec8512a5befaee5', 65, '\x540fdcb239ae123c44d05b71f8325ac707c5acefb327c05ec9301b4d376e348d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 274, '2026-12-24T06:58:57.122612Z', '9e4149d63728f3df', 'legal_read', '\xc431b33d465790309b03677f1bed2b659d2c663ad66884f031701fd67ba93c9a', '\x01fa15fd72b32ba25d2fadc3747054183d4fe5c5f599e1448f8dea8f74b870cde988f0ec5cd5e2dacd8879782cf21a21741fc1a277a2e5181ce570ae81df9eb697', 'c5882df6a8628ea561146d83fede7f91', 200, 1, false, '\x7ec8512a5befaee5', 66, '\xfe05c1029f94aeac29cf700aee8cb9bbfab93b94a1d73fbdd3a81b0e503c8450', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x2d6989765b922f1d66c6e6140154b908', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xca16b9b7b782de7d', 1, '\x011fd833566f094d8918207e8f4ed34c800666e1d9b8328b0cbd7840f30f96c587e1a5618ee152fae6c3c44ce10f87dc7f8d7e837258c02a5b13ccb050');
INSERT INTO vcon.audit_key VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x7ec8512a5befaee5', 1, '\x019dd9889fd5c4eb75702694b5ab53556fc1b4395ada45328bc0b9cf5c6f4bb86c63476ec39bbc91cc517c90d86be10ff17a24e96d6ea52c0dba0465a4');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x5e92bef229775c67', 128);
INSERT INTO vcon.key_use VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x656a5fe2ecb17776', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', 2, 1798095534876487000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', 4, 1798095535717621000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x9febca5ea024702f', 2, 1798095515030888000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xefcb7cd341039ce959b57f06e3643d8b', '\x2d6989765b922f1d66c6e6140154b908', '\x010fa9a760e7278235b5634d836c51c47b64a1e3a2ad1dbb0407a33681e8ed386bc183', 1798095526242952018);
INSERT INTO vcon.membership VALUES ('\x7dc25ad8c973b2264c2c53de158564fe', '\x52b90f68453ec74ac9c807c4e6c56869', '\x01a8a756d158253224bc8921671fab3f5973218316eeb24925ad8891ed1c7b691b0f85f8', 1798095527440131569);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x3fc478654e8a2da0c04141d3add1dc2d', '2026-12-24', 12, 12, 7401, 1798095534034179871, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x86ef65586afccba3839a4eb085e75a24', '2026-12-24', 10, 10, 6237, 1798095534961500294, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x2100c202bbbc51ed', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-24 06:58:33.86464+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-24 06:58:33.914882+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-24 06:58:33.923796+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-24 06:58:33.924344+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-24 06:58:33.927986+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-24 06:58:33.931994+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-24 06:58:33.933027+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-24 06:58:33.939359+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-24 06:58:33.942111+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-24 06:58:33.942613+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-24 06:58:33.943752+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-24 06:58:33.947924+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-24 06:58:33.954474+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-24 06:58:33.957186+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-24 06:58:33.960096+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-24 06:58:33.966989+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-24 06:58:33.968501+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-24 06:58:33.97376+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-24 06:58:34.000002+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-24 06:58:34.000699+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-24 06:58:34.001244+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-24 06:58:34.003439+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '201a10f19e74f6ddc68b9acd18f72949');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x7fe14ac36683278fc9a97f25d1090243155784c897c6e6580d0b17b42fc28387', '\x019b02719e2b59d689d719ca157340b1d3f53d05f1a7b902c09b5d01065c5a4af2c69e671e', NULL, NULL, 1798095515048903000, '\x5e92bef229775c67', '\x0191e86314a1a2a2c99e5e432c3efc45488491d223c4ed7b35ba5a8cee0d304a38e49e41ad7579be4d39216e0d81bd057e609d17427999150c2dc53063', NULL, 1798095515048903000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xe4b18fc816849666e63c12c3945fd935343cc06df322aa8bc33d2fd70512aecf', '\x01b9f14d1b0edb436ffbc2b974626b611fad8e9825be164273b42d9c5d0188e7b15c97f2a7', '\x0147cc13f4b147cec848ccee5ce8b670896a75e862c2edf2dd57b1361af6ff', NULL, 1798095518486080000, '\x656a5fe2ecb17776', '\x01b56727c4e7c412a4737b4176b09742e071a40aaa1b555b9e17373c96fd7dca3597fa890ea73b2f41ca4d9e53ff1920eee7abc52b9dfc0018c923fe79', NULL, 1798095518486080000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x05940a18c87e5029');
INSERT INTO vcon.tenant_catalog VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xa21a9b3c5b89eff4');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x2d6989765b922f1d66c6e6140154b908', false);
INSERT INTO vcon.tenant_lock VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x2047550467773927b64c4284666980c3901f0ea61112207d87c1b02e29dce9f5', '\x019788093606ffeb32962732f9c17e107869b168ceb6f6c37e67b1d0dd0172e5d3942c7d4bc18d887d782e481e', 1798095530059198000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xefcb7cd341039ce959b57f06e3643d8b', '\x0161b370f608214ef455a8e27b306ac3045fbb451ac52ca9370a7e84f738dee6d440bd7c3af40df7c17c6f', NULL, NULL, 1798095524011409977, NULL);
INSERT INTO vcon.user_account VALUES ('\x7dc25ad8c973b2264c2c53de158564fe', '\x014bc74afbd5949bce5d4882a7a25351a8fd18b466ac902729a4113545108c4259db1d4710eb31b5842e32da', '\x60687d1e33a9ef0b870ff6e161daecdea660f80de5427ff19a48a5268605f3a8', '\x010f09e874df7299a0ecc2076d425016bc13c5cc889a584773ca9d25d0de258a7eb920cda0fb6a2c63faa2dad5b377ca666157dc13a0c22f6c138b6567517fbc', 1798095525083913712, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xd9bea3227fea5f5ebc913bedd61fda8eb31546ca4c31769bd3a0739c0825f455', '\x01693ccc1871b1d3a8dc2be8aa714482b7eac5e27fbd06c0c4fdbcd2231ba064659750693828353c920afb962b', '\x543073dc7beb67524d31c8790d28be42', NULL, 0, 1798095529271584000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x43d197ea24eb4429a6cc7842f9a8edc8634f0a03bb1b3ab3c8f479c316befb95', '\x01c27f439b98216c0bb0552b5c02e3990c81378b0ea8d1dc9a940091143dcdb57cfc2f58dc6c1c4dc0d2ec40d8', '\x8a14f10096e593b6f7d127cc3dec84f4', NULL, 0, 1798095529306156000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x4ddd6e9750a663f44c29fef62018cfdc0731fb4e0b0bafdb5f36dd0afbc31c52', '\x0139568dcbada83329e8e6bab21f1d64721143b3812b9b84e46c43558a1588b69438070985dcf7b8cc40946292', '\x94c6242f99fd7ba4da9093b9e24fcb5f', NULL, 0, 1798095529340552000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xb4186fdc27dcfcf506ed4feaf2087b6a108ec97e9290420b78a0e63e1c13cc3b', '\x01ba7cf787454a4f7456f7e690a0cb53b8019be8e5794020b6b8bc58f4b8b9e26aa78ff88e0f8b5f9ee630f713', '\x1bd6dcc54bea0fa0057c93118bd81b9c', NULL, 0, 1798095529386272000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x7dc57145905edb9fb3bd6e5887c29cd30abe8033cdafd853ece99586ba3e5b13', '\x01b0f433f5f3480cfd246e31823b3bdd41a69d59a5986720fe40918a5fe4346b4a32d96be5c635277ef3ff171a', '\x89298fd17e3c3e591e811177eefd2ff4', NULL, 0, 1798095529031324000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xf57edc438c106a2e88542f2108bb3df856368445bbe3d109fea07efdf9bf2697', '\x018b7792790889ea29ad52f111c488da3d74436e87dd8b81313cff135f315184a7c17ab4c0f7430eb689182576', '\x46ed313517df2f428c7a6455b3408d41', NULL, 0, 1798095529072031000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xa1f8e1aded9214ba3ccf585ed125010320a98b734f09ab21718fe7601d594d4b', '\x012e0ae50f391978cb2695aff6216d2ea0f9de44aa358a6a0b82de24362ac6f61d06068ad59cd5144b92033539', NULL, 1798095529511789459, 0, 1798095529110048000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x54274bac421ade0f913e4684a04bdd868f18a7384a230eac3f21765efc2abf44', '\x018aeba29a6cf05dc4ada869e76813efb2100e2f907e2b90d4208819b3a62fc207ceda081adc512b916b440d41', NULL, 1798095529532135861, 0, 1798095529150218000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xd848125fa914ab8dd19786963f69aa5b2b7d12d8e558691fbe2aa6b874cb46dd', '\x010a997bdaa103c3b155585ad04abec5fc9d2acdba961feb2f5193134c52e5f71692aa83a7dfa8db7ef8374760', '\xa48085af1ba01844821470c3cced1e78', NULL, 0, 1798095536436083000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x58ae5a02566c89a96cdc74694cfe704ead46be1150d79dcaa2469008a1714102', '\x0103b7e5fd9821debc2ad98a943ccc3e18ad570e008a738023f5671616f69b158f710c07b8feac64d1062a255e', NULL, 1798095529562998618, 1, 1798095529194022000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x30de582a89b6cd7c232f2ca938ac66ee31321579159611feca2fa472e3a2c8bf', '\x0193c0eeb569bd583ae51096ea6f4320b784faf88f79daa4e95114dcc16747996a20f82beef5860134f10275b9', '\x691ddcb30fd1d2a6073159bbe7f723cb', NULL, 1, 1798095529235155000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xa3609b9f5a3d2623289bbb5fe66b778ae1091311032a75d4ad512333733c77fb', '\x01b34837e2bb2a42b3a825f526a4efb71915283314a888cb16fd2a75a6cb1a627fbcf99535e41a64594f2a87b9', NULL, 1798095530171147688, 1, 1798095529710035000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xe596e4da14b12b8065a4423b261ae814f464a7dab1b0ce371b17ec8924f5eefe', '\x017786e62ac98c7b55e9b5b829b47e0c412ba44782f5f0a8af114005fa234e12f350c50886e04a6b1e77f0dd0f', '\x5f547f0c01c70cd58049528629fdde9f', NULL, 0, 1798095529792277000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x1548e8554993c6d590fc39eea62efa018602daa691fdd9fec3d21650044f2d6c', '\x014a89ba57f5922faf344b08fcc2cfdb9a2018189cd836cc8b314a3683d58a616395ddf186833eb611ef1c2c13', '\xa3585c9cb48cde3bec7586ecadb31456', NULL, 0, 1798095529832849000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x5fa82e2df2156f3390dc98a803f9c356b9f8007f6b8a09e79b7e923867d2adae', '\x019fcde0ae53da70bd3afb236200ce9a2f495e912c4c43b08595107d24d837709fda0b05ed888e446c1665529a', '\xecc3d25e5ee4f9d6e46b6c10521c47b4', NULL, 0, 1798095529871489000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x27570fa10064d554ea4e5d2b62d1c1a04e9452d10fca840f4dc6a9d0c6b0dcc3', '\x01dc0c0ba6cd45c5d00b8395b83d7d4d505d64e5c5610441ec10d19d32e049d29a94389bf51474787ef7837bf5', '\x3114d7704a4d40615212dd55f015ac16', NULL, 0, 1798095529912817000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x5118e75f0b96d9719094e9dfa74b4036726fefd33a39720085fcd8071a4d442a', '\x01d17da21bdcf898c311d04b41f7b7a242e44400c069e38d3c6479a48872b92b7296c04419d596dd0f79a2a7b8', '\xcd396f353c1e17e20264ef92410cda2d', NULL, 0, 1798095529954310000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xdf181d143b7f587375854d20d3443d9ee29873ec95ea101e9f502b3f53c5b3bd', '\x013f65c4cd075e120ef1da3030b3e9f81378a0d88aa409fe9725a5caa0f6f3321fb3d5561701a1ddf6323c4ae1', '\x92bea621ddf7940458bdb132158553ea', NULL, 0, 1798095529996061000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xa9014546350ba138c080a371d14010ec91ff8620f2d025cce622d042f8a68285', '\x01d7939104864dbc3e4c8f6e749d4f9c5e3e89d91e0b4895fb08d436f1a83c0c290734bdfd1945b9616d810552', '\x83bcf015061225c00f816ba95ee1f2a9', NULL, 0, 1798095529625667000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x64a7194d869dc01e37135022290027f4dfdadc31d7639ef399adc443b439cab5', '\x01141af68feb7aa5daac3d44175ad87939b08171379cdf62ed80d719a07d86356a1cbb115b33f035977f1c10ef', '\xfc491ccaa732577c496953468e6ebb12', NULL, 0, 1798095536481547000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xc668dfce4f409904868eace47e16cd0d62a92ebed84e868eb1480957045a60aa', '\x01614da6e9771d0874065b090e219f08b530f78a711c03b49ec44778942782100a1da66a1bc110988b9d4c8d4b', '\x5db3b922d5eee87c05de1621936dbb8d', NULL, 1, 1798095529752835000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x33ad1ffbcb735ad8212a18be07ca836f97b6a4c47fec9446fef80c363a71efcb', '\x01019101c593462a22c22eabaffca3ee56dffde948b46e533efa5af5a9b71973d87f61ba7984aa0ec3d05f9ae1', '\x328ce254ecd554cbd3ee183a3359b47b', NULL, 0, 1798095536519429000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xb2ffaa9fa91673a68be0e54e4672c064b8069a6dc10d25d27f4cfbbfd953dedf', '\x01de41979ff4afa68621b2e98adb35f17bf138730eb2eac4788cf9d466eb491b21078e5a632b732a170082c5a6', '\xc5882df6a8628ea561146d83fede7f91', NULL, 0, 1798095536555988000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x2d6688717b5805dacca62234f6f5439f', '\xa3609b9f5a3d2623289bbb5fe66b778ae1091311032a75d4ad512333733c77fb', '\x01ed29a62c658eaa03f18947db9b39b88da53c93031ad905a640c5857138449b111a95f98f', '\x016a5cfffb5a595b0e5c41596c0786f28cfd996b33e93a2b5c4072d07f38', '\x01f958dc2fd9728a2e5f24621286e0f11693d79bd45b96b208f9e1ce2a96644c4959b4e189', 1798095529710035000, 1798095530171147688, '\x656a5fe2ecb17776', '\x01b727126de3aefe06cece7643b4fb0613beadc2a96c76889e18c54a8fd9a5a7ef9a931416cc5cd77ffec7673de8c69055574e899f8f768fbe43349dc7', '\x86ef65586afccba3839a4eb085e75a24', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x747a535376aca725e23ade1c8b080392', '\xc668dfce4f409904868eace47e16cd0d62a92ebed84e868eb1480957045a60aa', '\x010f3135ad0d3d7c880cf3cc7dee97caf0ce3956a2e390cab43d3f71a0f0c63dd2fe5b085f', '\x0162b34390c2548355a878e001deadee64a527d309ba6a08a3435310b689', '\x0109bea1ddb4440176e14f5e6bc232b254f2805245549fe54ee088d35b78393cb6e29d6f51', 1798095529752835000, 1798095530225563000, '\x656a5fe2ecb17776', '\x01b374f5c2155e5d3c6d12dfef8b897976208cccbc7568a390713736a4bfd200221d09e4a05a6e0f3b26c9539e6835d6517a366b8191496cbb5a9f25f9', '\x86ef65586afccba3839a4eb085e75a24', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x5f547f0c01c70cd58049528629fdde9f', '\xe596e4da14b12b8065a4423b261ae814f464a7dab1b0ce371b17ec8924f5eefe', '\x01f270e5146c97c188b86be03baf8658e75d6af31d738c8a3637e374776e60c3f30693a835', '\x013eb50e5b5d2fd3b9cdd2dbb6af1242a0a9a7209e500e660a2611e63009', '\x0101ff1d3486242b27283dc792100cb93182b9bf165b2b2e713b30d673209e2f434d13d864', 1798095529792277000, NULL, '\x656a5fe2ecb17776', '\x01a19bf74a3433431d0c37367a2464e35b4af68ad856af581b511c64f55850790888050a6286f3ad6264d87442da9ab7988c4c68f094c8aa492326af4d', '\x86ef65586afccba3839a4eb085e75a24', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xa3585c9cb48cde3bec7586ecadb31456', '\x1548e8554993c6d590fc39eea62efa018602daa691fdd9fec3d21650044f2d6c', '\x01031eb0cc690709b33c02bbc63406f3609fe63e956b71187fcf8333526e907cda1582f98a', '\x01659e75080216ae337d0b12f5cc467b32ab24d6e8b85a0838eb978d84d3', '\x0109e0e61fe40280aa797a1fcfdfb8e07a475c72e850287586b6e427829b0f3e98779d1522', 1798095529832849000, NULL, '\x656a5fe2ecb17776', '\x0130675dbe8d574fe1513ee715906ae3d5fb8bd66637fd62af7c059782eb9b7e7429b0076443cf0a291a8b43bb79e651758d7327abee003af101de1f31', '\x86ef65586afccba3839a4eb085e75a24', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xecc3d25e5ee4f9d6e46b6c10521c47b4', '\x5fa82e2df2156f3390dc98a803f9c356b9f8007f6b8a09e79b7e923867d2adae', '\x0135c35575e5aef7f8c3804bcd62d8c6d74eee47fa1cf5788ad95b22bdba28f530238f054a', '\x01186b4047da3ad07dbedbfb3a8bedb6f71f10a14e35a2a65826a8280b0a', '\x0124acbbca7224ba7e91d40416e454817235cd3a8de86ce6bea496e5c94f47d5dce53d6a87', 1798095529871489000, NULL, '\x656a5fe2ecb17776', '\x01837ddfc745cb2565fd88db8daa0c79fe856ead75bc13e4f2a1b3e167e9834691362094f5e0fc8b76b398465b4799d449cee828e80304a2d0727b08a9', '\x86ef65586afccba3839a4eb085e75a24', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xad3dde65c806dcc78218f47ad7d13fbf', '\x7dc57145905edb9fb3bd6e5887c29cd30abe8033cdafd853ece99586ba3e5b13', '\x0192166f26f1223d358bd8b3c870523c8def2b130115153c28578c4e91b4a5f4460faa3240', '\x012999cc756fb036bccb8a92b2188ed4d36cee273ca11a2e32758f2cf85d', '\x0138b7f7495d6566c1d77446497bed3f3602c203dbc7f752f15494d6826bcc0918752c65be', 1798095529031324000, 1798095529436832000, '\x5e92bef229775c67', '\x018ac5da3874620b8207e2e20bfef68c42034920151f2026b334614d4e69e8cea65b18d8889020de047b09d63529e7612a0ca2eee8bbfc14e107760c51', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x6ed32d442fc9160802652d853d942e69', '\xf57edc438c106a2e88542f2108bb3df856368445bbe3d109fea07efdf9bf2697', '\x01cbfd6902ac6358f432e4a9eca87b74f665b031d3a310b4fefb8e1693e0da00b158072d8c', '\x01bf54b525f0b88cac5da140b72833d2579d8a1180af8466387e8c1dad5c', '\x015d497ad021c04b864bd685df933ea10a02a3139e5bd546ab7acc09dbf744b09f6ab33bfb', 1798095529072031000, 1798095529489500000, '\x5e92bef229775c67', '\x0147d793ca43e9e3d5134606e342d4cfb2897dc07ef013f0a013a33cac1eafab4d94301524158183294ade87712c0f3b73fe97d12b28d3fa5c69ac0caf', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x0f9d80a4af861dfb71fba193be99d948', '\xa1f8e1aded9214ba3ccf585ed125010320a98b734f09ab21718fe7601d594d4b', '\x01b6f382adb68fc207d3f09f1c48d185ab7507af380d7aea6ae441e26a2f2ef32f29955bd5', '\x01db04bbf95e051dba1e50fe0adbe6c20d8289414027e6e58418b2dbce47', '\x015c547a5a9baac38d936c1e81ff2eac6cde464388993b11fd328a6d37b9badb07b4396eec', 1798095529110048000, 1798095529511789459, '\x5e92bef229775c67', '\x01af585e52a240815a55db14f36e75b01fc6863a4d5369d5da8709f6d88454e24a8adc543890a0e849b2994aaaf212c751ea66c802e92f05d6b62a69b6', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xad5c702904a3259f6372aa3f76608ba2', '\x54274bac421ade0f913e4684a04bdd868f18a7384a230eac3f21765efc2abf44', '\x01c7bad65827f2bfbf52d8737e0e7b23766fb982805d33421a6e3e9b09e78959b14e966f21', '\x0101e191f05910116e4d531c3d7347c7d9d51ab4ed2c5fdcd173a034a257', '\x0119eb16c3f2384329167af0a036fc247ad5dac076752442f103f1ee577a696b498fd383de', 1798095529150218000, 1798095529532135861, '\x5e92bef229775c67', '\x01164a780a5043e58964d0d09f071a87c2b803ae27b68a05a1236db77a95ccd63a2094faa020f3581e097ebc606b4f6ebb3b4dccbf002a371fbca80871', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x3114d7704a4d40615212dd55f015ac16', '\x27570fa10064d554ea4e5d2b62d1c1a04e9452d10fca840f4dc6a9d0c6b0dcc3', '\x0105562cf95553f0149513343246706ee03852a6cf74d619d1aca9a61f1d8ea02a015ae319', '\x01e1204d139e5e4d0d4684d0275a181f27cc0271cf642c27eba8c7d0bf9e', '\x012684a3c52f0844904a6a0287c41b817bb6c1f623e7e90019b662c152ee4f45d902e26522', 1798095529912817000, NULL, '\x656a5fe2ecb17776', '\x019f988e8205693b07834728a25f5754d23ba3d7b93204adc606c621037d7dd660fa2a7903493df708307d218d1252522fb758896c02e87a738e112355', '\x86ef65586afccba3839a4eb085e75a24', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xcd396f353c1e17e20264ef92410cda2d', '\x5118e75f0b96d9719094e9dfa74b4036726fefd33a39720085fcd8071a4d442a', '\x0191b63afb97895df1d2185ef359bf45c87a099f54aefa2b6d681991c3e6683dbcbc59aa12', '\x01ff71a7f68fd0a26ccc6616223e91ad72786b6c48b8f373646308e10b03', '\x014093ed2f32e37c27f78d58f52eaa69b52950d1fb7d0b5eec7a784ea9b9abda12508e5e3c', 1798095529954310000, NULL, '\x656a5fe2ecb17776', '\x01d1c36f4153f402f6d4ecb4978bad1d9135937fb754bf0f9e18c128ce8209f9a2c53c8cddcc2082c4a0983093c69c29d457bbb7494571a3ea9a9abdf0', '\x86ef65586afccba3839a4eb085e75a24', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x92bea621ddf7940458bdb132158553ea', '\xdf181d143b7f587375854d20d3443d9ee29873ec95ea101e9f502b3f53c5b3bd', '\x015fc87ef04d43043765080c70600582d06306e045b34e7f616c77b4360a01e91de94e88c0', '\x01ae05e929af4c5f9302fd846fbe26e896aede8d9cb81fef5fd493f72827', '\x016045b95ffb32f87ddf60fb6312f02ca026f793a8a45687c40288d6bfdc9be2fd1f48d04f', 1798095529996061000, NULL, '\x656a5fe2ecb17776', '\x0142f25b6a3d32c65f0e9794d19b1d1de22c9fc3dfb3a84547322ad9d1dcfc71c9f359fed553d8bce59175bc21c807e50250e11e2898c45d7de5a720fd', '\x86ef65586afccba3839a4eb085e75a24', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x83bcf015061225c00f816ba95ee1f2a9', '\xa9014546350ba138c080a371d14010ec91ff8620f2d025cce622d042f8a68285', '\x01fa771ad0613d5680a37289835c7bfae95d1731f644b8e9339ae42d7be910a231680caae2', '\x014a571e6e235e7224bd35a3cfeca6023c3e9d03313fd33b8e139ea334a9', '\x01819bd8ee26959067dbc644c44430415eb9c7fbf9e033b4ada600b8de7ce29cc18b0318ae', 1798095530037707000, NULL, '\x656a5fe2ecb17776', '\x0187fe1746940de88d98fab7d2cc44e1e4dafc87d5ba1bb9594f8b2b5fd9184fca17630a436b5e4fdd916b7deecfc3b49ab67add36cb968a4b9df65809', '\x86ef65586afccba3839a4eb085e75a24', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x5db3b922d5eee87c05de1621936dbb8d', '\xc668dfce4f409904868eace47e16cd0d62a92ebed84e868eb1480957045a60aa', '\x0125780e10732fd1dfff317c879f6fd88f09f817a8c5db8290782005f4ccea4ea17592ca8d', '\x01c43974d6db4021ba70a33ea3dcca8b4d90c125a552b5dc434f55af82e6', '\x010cfe89290e864edcbf3b1f1bdec93c4b9393e239dae5a2c69b0f4c98a07378fbd9d83fae', 1798095530225563000, NULL, '\x656a5fe2ecb17776', '\x01fb4937bc2ce2fed8ed713707b41c48b8b72e71861a5c56e1921d786a4ad77cdc177fd3b63cfc2ca5aa2a3145c56a1eba92837cf5b130d7b230eab6e8', '\x86ef65586afccba3839a4eb085e75a24', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xd85f390c4d80493fddbd13204e7cb95b', '\x58ae5a02566c89a96cdc74694cfe704ead46be1150d79dcaa2469008a1714102', '\x0176bc1bb718e7e98b10f2a246a9d55e2b2c94baa176bb4897aa89026111e182455839f359', '\x01be0b894290956d9200a0d941573a3055dd09a9b306bace75d1fb4c3f8a', '\x0115e2d1d16048bb3ef54470a478a28851716734db3d74c6c0699820264b3998b5c1b13133', 1798095529194022000, 1798095529562998618, '\x5e92bef229775c67', '\x017139cb6d0dc2d9c7b210e641cf03f23a3b64fdb9bbaf59cb2ecddeb263538ac1db12fe7e36388826732e75d8e3bdef26482a6645081f330bdbfc4fcb', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x691ddcb30fd1d2a6073159bbe7f723cb', '\x30de582a89b6cd7c232f2ca938ac66ee31321579159611feca2fa472e3a2c8bf', '\x01a8242942c9922bd92c019a1f8ea060b7f80229900fcf75a1887e4a5f7240810a684cadd0', '\x018ff64560ad79dc6897a12ace52cecb8177ea30e1b2376736cf9a6bc2ca', '\x01dc08ef730037ec323eb4fd70a373c486679de565f264fc33558871ea92a467df3724f31d', 1798095529235155000, NULL, '\x5e92bef229775c67', '\x0120463ed9f9c3de5cdcefcde58d466bff0285efc7fda3b9457c1388d6aa6a556ba10cb98250c2627cb1b5c07db2e7e892406cf48dcad931dd1a2fb93b', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x543073dc7beb67524d31c8790d28be42', '\xd9bea3227fea5f5ebc913bedd61fda8eb31546ca4c31769bd3a0739c0825f455', '\x01f31f01a168036680bd6300d820394adc41c42879a8cc6fe7624de8cd1711f74c25cd8f50', '\x0197df905ba601552db4fda79d0e88302d8316e7fede6d3fa2e4aba6637a', '\x01d8b15d678e6c18778ed4815b218c6bc94e88d78ea979a8df51baf96aa21c8f1b1b9abb86', 1798095529271584000, NULL, '\x5e92bef229775c67', '\x01bc2250729c794f517c1fc8e9fa33020850144f0de868fc31a0554b8fcde905b3a922988721fa36a200473fb72b892d9e5cb1d49e26fdfca2c3b21321', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x8a14f10096e593b6f7d127cc3dec84f4', '\x43d197ea24eb4429a6cc7842f9a8edc8634f0a03bb1b3ab3c8f479c316befb95', '\x019125d6ec8349c5155757498e6cadeff03bf3fead69c9a56eef787fa22d2b3c503e61dc85', '\x01bef95139764fa7e1bce694fe3ee1cc6db9a27f1edea3a204c68b99a421', '\x01931ad19a7a22754cdf366664e193dc0f455a82dc4b0db7332923b9144ae151797c593da7', 1798095529306156000, NULL, '\x5e92bef229775c67', '\x019a6a433e7c69de347b1607c90cfeb11bee144e57a0fa9f0033f8f2cab7b2f84390460b71238faf48b285847c6b7e31d4ceb0a969f398061500df81d4', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x94c6242f99fd7ba4da9093b9e24fcb5f', '\x4ddd6e9750a663f44c29fef62018cfdc0731fb4e0b0bafdb5f36dd0afbc31c52', '\x01363f08a66ae05f2b44baa2f8672b8073d9d867cb7153122479a0e37842e6c7457cd003db', '\x012bf495a4264c7f2672e0e7b4e09726f8dcafde67e0e4f0b4c250ca9033', '\x0141ca014d467231319a382205bfe095ed35226a9820edcb307d023be43e6e9bec1a86ba3a', 1798095529340552000, NULL, '\x5e92bef229775c67', '\x01c44f05a5c01f738d63211100ab1dffb2061ca623cae48189343cab7d70655a72ca3cb61859bf71292b08b9503eb29215d407cfd8ee02a3340ab5dfea', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x1bd6dcc54bea0fa0057c93118bd81b9c', '\xb4186fdc27dcfcf506ed4feaf2087b6a108ec97e9290420b78a0e63e1c13cc3b', '\x01520f7349ce265386c51c3fbe0a318f5adaa30c47c1cc39014ad915fd1056417ec2721e63', '\x012b90c9f6d0307e91461372ca28f0c8b0a65ea8e273e21b534496a07bbf', '\x01bbf9774e22378534dc8bdfbe1f3dce2a1bed24855b39890032fcaf83035240e08a3f23ed', 1798095529386272000, NULL, '\x5e92bef229775c67', '\x0142336d9ccda987c9d168fb6bd21ceb2f4bba4f21180694b16754a22b3ab0e25a16306b74c7a256b669f1f3de8b88f55ec758b2262bb9d223b542a95c', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x89298fd17e3c3e591e811177eefd2ff4', '\x7dc57145905edb9fb3bd6e5887c29cd30abe8033cdafd853ece99586ba3e5b13', '\x01ebcb4d42bd3c17356a2d3b4549710bca4560deb5930e088f2bcf634de184847ae14e9e81', '\x01c8f556d361c4fe079e12552166e50c32f7401d5ce2d850e35118c5e5f8', '\x01038ff91214e2fa72c958365f6c9505719abbd7d4c14569bd74cf2b5a3afa39c1dc6271e6', 1798095529436832000, NULL, '\x5e92bef229775c67', '\x0164c756cc18059736b64d19e49da3a08e5a4a4f0b9937540ab32b50147688f45c5ab95ddb85ab8c6123f794a3c9f565ffa9ef8cb8208c9f0019b194b7', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\x46ed313517df2f428c7a6455b3408d41', '\xf57edc438c106a2e88542f2108bb3df856368445bbe3d109fea07efdf9bf2697', '\x016d05e3e974f7cb178a59d193128ec0405e5bfe9206ee39aae10783bfe324466cb980deb2', '\x01b873996cca4f0885fd5e9d3fc2501b46e69de1b18957bf826f3648e2b9', '\x014bb8ca382f0d84a7fca9499dbd93a3ba867d773a1ad1d0f1f16e5a2e4d5670db022956c4', 1798095529489500000, NULL, '\x5e92bef229775c67', '\x01ff6428444ab51278cd2c893b247f8a16e7ec34bc03761c1eed647c86d7e334f4caaf7d2ae084479aaccb33e619b57d11a15908f9745317114271d5bd', '\x3fc478654e8a2da0c04141d3add1dc2d', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xa48085af1ba01844821470c3cced1e78', '\xd848125fa914ab8dd19786963f69aa5b2b7d12d8e558691fbe2aa6b874cb46dd', '\x01f7542ea7bc310f8a51ffd3674eba7479283ce5046e48b2219feb98b8ce6c8ba07e57bc72', '\x01ab1e056283b26d01cf19c8e1440facb035af9196e05410ed4d761654c7', '\x0188896f12dfb58705c1ad1804a14eb6ab645fd307684ca6f7a876afa8259818a78cbf02dc', 1798095536436083000, NULL, '\x5e92bef229775c67', '\x01bb9a059606ad8e59b87816aadf992db8bf935b76dbf5741ec1626b69f8acf7bd02a0a0fa7d1d5ae82ee2ef5c3d9386d629e57ac4365443db0a13292c', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x2d6989765b922f1d66c6e6140154b908', '\xfc491ccaa732577c496953468e6ebb12', '\x64a7194d869dc01e37135022290027f4dfdadc31d7639ef399adc443b439cab5', '\x01ce3ddf158f3af257e486837a60fb307217f7255f059a35261b90eb33c7402383abfcf07d', '\x011a5b153edd46dbc01e5017fccf26df1361607c1c08c7683a051357c2fc', '\x01e44e7b4c26929a91d2cabab0ca657a37d081f66c162d05b36631684a2b38f62bc4eb8355', 1798095536481547000, NULL, '\x5e92bef229775c67', '\x014a1505aec2efe0c5489f80e4a8950a525f1294bfeee2ed0df6815d22315d92b10ee45b8da044300555c2dac9c92ade669fa440c47340de377f7adae8', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\x328ce254ecd554cbd3ee183a3359b47b', '\x33ad1ffbcb735ad8212a18be07ca836f97b6a4c47fec9446fef80c363a71efcb', '\x01524421c152b48456e2dcbcbed6046686b1a3a5198f18c15f8edbc9980a9482d63604d0ae', '\x014c56b46215feba3560c669d24d04c803a8c18fa30039d873e873d8be6c', '\x014391079feac766d7b27c35dc9d5cebc01d2a6212da5adb6eaf0375e35e1cc4c6bfd72aa0', 1798095536519429000, NULL, '\x656a5fe2ecb17776', '\x012601673dfccc2ad5989113ab6b62e22a7940a250b55cf07123242426afe90a948a8da275461378af6d87fdee000dc1cbe14b9f6e698d16e74949cb8d', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x52b90f68453ec74ac9c807c4e6c56869', '\xc5882df6a8628ea561146d83fede7f91', '\xb2ffaa9fa91673a68be0e54e4672c064b8069a6dc10d25d27f4cfbbfd953dedf', '\x0174cdfb650627855bdbdf9c91b8d1a8690981e951516b4bbfda9199500e0f1a3d3a5de577', '\x0186450947a6ce905b6e9e351298f5d5891b181efb201844e4a8de28d858', '\x014b6fdc5e4507d9770f557d73915d42aba504f2341e44950a4c22a4ab05be7cb35929e18a', 1798095536555988000, NULL, '\x656a5fe2ecb17776', '\x0144a3c35eddf41b08211b7c508b3e34db671f766be2311c2459f619d035e92796ceb4744f11141939c85a4ec8e75745d63883b782d91040a1dc826bb1', NULL, NULL, NULL, 56);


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


