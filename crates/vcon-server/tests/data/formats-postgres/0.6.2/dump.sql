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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-22T04:30:19.051788Z', 'cli', 'tenant_create', '\xef928a834f79f63b51c58aa8805966b430e297df61e3234670126eebffb1da6d', '\x01bb7bad678e8893baff74d65a8230fa2af29347ce972405deb786344858b249905562d19e33cf844fce55af4bf93507b333f8dcca0349adacba199d17', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 0, '\x42aed6ecefd6615f774796f11bbd343f23fc539c548dd8b0e1f181457304e2de', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-22T04:30:22.178736Z', 'cli', 'key_create', '\xe8470a10599ac4ea267a7a05b91a475a5af5e82dcc2a704c1bef18b1fdf6e313', '\x012a1e6ea96a9376a90eee8ba8a009e8cdb4d7dfc8909d4fe009ab21f32e4bd1230ff7e6aae4be4028ada91cb8', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 1, '\x1582bc3543ab43e0974ae1cf6729acffdc6518f20108b55a1be0130214c46906', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-22T04:30:35.589552Z', 'cli', 'key_create', '\x4546422ef6c1535678b7a2e5715fd2274a1e8eb6c3ad8818cde4d572ac887e30', '\x01d40ea5fbeaaecbcdc8a6c2eb52da36226b7f7c3dcc40af5b39fe6115cb08ee974c674fb6a81688a4705c08c3', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 2, '\x560e2c31a43a46a24e5e9138550110cfc5b5ee4a53b580d44814efd8268ede17', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-22T04:30:37.684824Z', 'cli', 'tenant_create', '\xe6eaaa2ca3569e61e39b0baac03f023efeee5358974d25813bb1cfdf4630e11d', '\x011e6b6fa2792bdaac37067c0b676fac3b849cd5587afe49b486d1ebc67b43189935f81387c07f18898f5391440255b315351b4d9b0b74eed9f3bff2c7', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 3, '\xd5a8c3bafe45984db654f051fa3e72545a20c7926d3dccde7e3232181e9ea5fe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-22T04:30:39.698423Z', 'cli', 'key_create', '\xab17f1fe6e8827404d449bab7c2e4b37f244490bf051530e0b59e67d08286749', '\x0195433f2c6de05794d4777656ee2058dfe2f348fd5027ad523f5a2c76c52dfedbdd3b19749e31c99235d9b702', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 4, '\xde588f5db695edbbb18c6b89a31cad5625a6e6e79bb7802e4ce11a3d0fed53ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-22T04:30:41.959064Z', 'cli', 'key_create', '\xbd8796883125fa4331c669f162a7c291ab035cf3926f7a170fa7764b44fc6ef9', '\x017589912d7cd09003c30e336b58fe18863dc2462b26851b9703c98ca169aaad6f812224bfedfc90cd17db7c21', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 5, '\xd6b24016edbc2ce21f58729f985669b49c1fea34d3cef12e9431cb6c051d89ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-22T04:30:43.861252Z', 'cli', 'key_create', '\x2d09a847f3f82e4cad19b54dbcfa02ee463191135b80a33eefd30e71252cdaf6', '\x019102065091dac069f2a2bb034c78b0e7d8b6e5881cf978527188648eb1d4f69a456ae5d810a1a0b7e952ac5b', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 6, '\xb8400885ac0bbf3472658a87b79582dfae6300908a32346b65272cf6dcf35df7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-22T04:30:46.982765Z', 'cli', 'user_add', '\x445fb58310cdac3d6481643744cabec4fc80421ad5195bdc4003ad8a54808980', '\x012f465d07e933f05a66d6bdcdf30a836e7c414af8662756748ea4e9de3da3555b9eda71a4ff9d20525ca03016af0077cbc61f135911b9bf3b06409fc8', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 7, '\x0ff6b9e360605a32afcbfc322a68a8ee8ec48844782e52e755837d4174dc09cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-22T04:30:50.478855Z', 'cli', 'user_add', '\x72b34a3063bd26ae10e3012a7161575ef1bc51c96b3d10e65c8f9eb29433e189', '\x0194018736647d16caca92604f1c0b33ac33c6482265f752a08ea6b950b4707c2bd9021302f70b675b1c33a00847fe8159d73329141f0b77063d565d88', NULL, 201, 1, false, '\xbbaaf3f38faaed3a', 8, '\x45455eb39237235fd465da540037fdec5f9d9e486c7795c6415782143e0110b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-22T04:30:54.19106Z', 'cli', 'membership_grant', '\x9dbf129a00b5100df645556c0b90d3a0cc0c52bf9117bc7c0d4aeef7258e1ea7', '\x01090aabfb339eb0eec2dc4f6ad36fcdb438b642287488155b4493da3c911977cbba692ad4f2edcd1b0a9e4ab6ceaaff465d996debfbfc70ca80cd9cae27ac57de253778323625be5cb090acfa4c57d36c3b8ad2a3c28336bf3cc269a5181f4ebcc30535d1', NULL, 200, 1, false, '\xbbaaf3f38faaed3a', 9, '\x14ddee83c21f16d4e8871eba659c416985aa623f13440f8ef5faabf4ab18d658', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-22T04:30:57.844393Z', 'cli', 'membership_grant', '\x8949b0369be5ba266cb9ace96befa3512e17ea06b3d6b77233d58e0614a61e7a', '\x01d7ccb37979eda547d2cb7bbfdcb4901e6b5a5584af67489d252166fe54733793adfc2e32cafff30c6b8c8b637e01680ce0fcc8e96438d99cf63533c0a5622a19341331cfb51c2445d75bc50e55d5fdffb526e66152d40bc9d24f53375c798ec9f8b3ca8a8f', NULL, 200, 1, false, '\xbbaaf3f38faaed3a', 10, '\x6c02f3ac707a0596356c4374ba534af13556523f308797f62f8dec9aa556c0e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-22T04:31:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xbbaaf3f38faaed3a', 11, '\x15cc5f4dfa73f9ee134ba8cd51703f7c37a91598eb4473313ce6e97c586c1ef7', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xbbaaf3f38faaed3a', 1, '\x01a86cd189ec12ee821610eeeb9cd283887d7165b241d85b176bafb10fc933caaa24f3f338bc6525d3ea0df11f718de5d689b5cfab1f38852cd7668265');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xc8ccd0390df4c5c6', '\xd60192c9f2bcc2d7e163497abfda2ac8', '\xa68028874d409eee95b21cfaded24119df9cf794a3fe5349f6bddbf65d7c69ce', '\x01a664f1cfef3f910de2e5781ee3ec87167f1c323f0e5247d104aab7edb3018050', '\x01fec8ac992f5da498747b295d236aa1ee2c29e67d89cb12262101d2d65d0fbac90bc7cdc08c3e462452420d', 1797913835589552000, NULL, 1805689835000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x6973b9c90aaed7f6', '\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x840f6cf4e9046607f95016d65adaf6cf877d6b9a385101e24538029eaf8e5321', '\x01c5fdbaa926be2847ca19e90406314fd28bfc14cdbeb6b42b82e4205034e1045c', '\x01f4f56eac4cd418c6a43ab7214ab0c112533f8fcc457937856b604c5afbff62f7602688cbccdab34f407ea3', 1797913841959064000, NULL, 1805689841000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x9da776224473c914', NULL, '\xdb592b2f6d5d5cb2ea67fe381bb8289ccd9a7f1bf0b2d7f09bb43b83fcd23a8e', '\x01d4940cc1465bfc0151b05fab63c37ad9b85e2cae120fe019cd7540c59322344d72', '\x0193c207826be946c593e72d114c19a495e6129c0305c51b01c9f07a365c5519', 1797913843861252000, NULL, 1805689843000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x7725a7e5748ebdda', '\xd60192c9f2bcc2d7e163497abfda2ac8', '\xde6d4cbe086b769373226d9d8e1c09a3185c0fbaf86b7841b557f208ecdf59a8', '\x01128a612a4a749d8753d9000136a6af3369dfee354844f823be7b1006b267c10897a8cbb4a74f63dac3e714f7103165966560d5a80d23b0b26d', '\x0190528a5505a9184da21bfdfe1de25f5cecda6170cdfb372a2c4e526aedb39f8bbb2e607510267e90eb8e86135f', 1797913822178736000, NULL, 1805689822000000000, 1797913860000000000);
INSERT INTO vcon.api_key VALUES ('\xff2b9ae376827f38', '\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x0e1d44768b211b7b256c08685645a51d0d6d538e37c812ecb27f932f9750a9ec', '\x0141af9c938468ff9b9c751de769880e74704529147767342a77c4bd66b520d81eeb14f59db97c1b493202520361f56f4c92b08464fa730c439f', '\x0172d30e12ac12932f5f94a3835ba9f576b4258331fff2d49a6d2b38266c7b5c9231d3b76c7d8d79108822ef9e71', 1797913839698423000, NULL, 1805689839000000000, 1797913860000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 2, '2026-12-22T04:30:22.186188Z', 'cli', 'key_create', '\xc1ddb7ee84ae728cfffdc5fe97b7259aee4f06a094425a5eddf083da7b751939', '\x01d47034c895e7e6daed7583eb5d4c233c6dbfa76b8f6bc9cb215dff4537ddc7058cac72fc6d5b1f9f48b4be5c', NULL, 201, 1, false, '\x5445aacc9bc2c695', 0, '\x04372124e40f5f920b66aa9c2f5490cf9c2c7530bc04d75169d30c452e380713', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 4, '2026-12-22T04:30:35.596276Z', 'cli', 'key_create', '\x352fb52dea70cede614bf283269ecdf582d7b18cc42721ef4261fceee4878fdd', '\x01aaf90312d3ff1ea9a1ce059e9a095f48c44ffff71c74bd6cc105a8cb9753428a23c8f06b20d4da975879c060', NULL, 201, 1, false, '\x5445aacc9bc2c695', 1, '\xc4716971538034b0b3022751e321bc5603d6bacc5e51f6abb2f7c07a042a1123', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 6, '2026-12-22T04:30:39.709958Z', 'cli', 'key_create', '\xe8f04201f0f1d974a01018e8f92891a4b8bf5fa7ca8e23ee608fdd7f38c62206', '\x0161813841484d5e3f4a40cf4602f1285704fae31039783a1bddb7a775e590c7161ee63e8ac459e655405840f1', NULL, 201, 1, false, '\xc73499130cee332a', 0, '\x02aa25e66bf6dd40607af0e4399da42bdf3ca24520ea9da0a574e71367fa69a7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 8, '2026-12-22T04:30:41.967709Z', 'cli', 'key_create', '\x980fa106d9286ec57c7076339b4499c4a766a26536c23ad02d42f7c14cdb3643', '\x01c550e34cee842d13800f5a53f8453a305ed489ad962062b8dc9a3473b00b6256a7c8ef43236d825d9fde057e', NULL, 201, 1, false, '\xc73499130cee332a', 1, '\xc14ce59e3b19d2c01c918aea409f70e4be31770062b914ad2e094a85f613315c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 10, '2026-12-22T04:30:54.201858Z', 'cli', 'membership_grant', '\x00ae06dd5e6e8a61cf087acb92d82cf2c4a286f63be7f8b36a9df94b42c594bf', '\x0184f95b970ed89a2661f74d0c98c071da8e3fa562d36449349986475c490bda0e33dac7c81ce8eb33361cad4f0c50b0ec8d5a618120bede129cc7ca3ccfee5b1d6dd6609673c6c36102caf272cab6f5ac0385c6378d3312d72abf141f85b75f53da1003f0', NULL, 200, 1, false, '\x5445aacc9bc2c695', 2, '\xf714bdd8dc318e765c6c14b60cb91be86f52ceb7449914a6f3e410712948da25', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 12, '2026-12-22T04:30:57.854911Z', 'cli', 'membership_grant', '\x7d50603195de5c4a0e592a1a2b590bb0ee1c2d7f7cdea567ff16a5f6efa21b00', '\x01ad5759df859f2c159095b8b3a1bfcaea5b2c6149016f6df0185a86699c75032d0da95d2f4c0b1f4b2a83d6992d10fcf5e450813f2e1a01926d1c099e459fb91084c00c1c20d966dfac9753b98df5a54d889f4e9778cc83ba563ed753b94243c7c216158a27', NULL, 200, 1, false, '\xc73499130cee332a', 2, '\xea3a801482da7e23d129118fff12dcaa575e23995904e4b699e68f6cdca8b334', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 14, '2026-12-22T04:31:02.188646Z', '7725a7e5748ebdda', 'create', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x01b82ceb4496fc5e5a39f7747fa94860345a2aa458127bfee1a85dbc2469bc8a5313c127cda9fa159d12fd268734213217b2fc68c6b36a03ccd06f15ea50c57eaa', '462400de975785e4ae1971d3600f67eb', 201, 1, false, '\x5445aacc9bc2c695', 3, '\xd2fcf5ba7f9146b531e25deedc2a60c88f15602829d0353fb73dbbbf173cabff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 16, '2026-12-22T04:31:02.226203Z', '7725a7e5748ebdda', 'create', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x01eeff9985c7971a9ed6cf358ac6bcb0aa231267e6e7da8648c65282fae0331d5ca488039ff930227607c60fd1f36fbb583b73cb2381b295968b72aaf5054ab30f', '22379049bb7a3fad36e4fc0c0906cbab', 201, 1, false, '\x5445aacc9bc2c695', 4, '\x74d6ec7c86b25819c3108d045abd5dd6c85e746d3b23c5fe1683c5e9405852bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 18, '2026-12-22T04:31:02.252635Z', '7725a7e5748ebdda', 'create', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x01f7843295ddc05d917262b53b4d52e8d412f0fafa6cff5f67e476ad1c0c7cf98e2805a73fd519b2ab766c3c1d2b2bf12e1118e95ef49787887b664a4676330b3b', '14a429471d85070233fffd6e3f340b80', 201, 1, false, '\x5445aacc9bc2c695', 5, '\x5bc147fe8467d3fd1ad3a9e08783ff7119532ef4db3b914016d518e30af9224e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 20, '2026-12-22T04:31:02.278756Z', '7725a7e5748ebdda', 'create', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x01e06672f21bfa2de3929e73290dc1bab32e0c3a9a27734cd10ba71dff66fa71c55b8d3f5293b3194f60edd36cffffcb66e2c95fa1d12bae2c78dc81ded948d02b', 'd08880867f7077f22a00e5137da3a422', 201, 1, false, '\x5445aacc9bc2c695', 6, '\xfb7c933c9d610ede13d08f927961bc1174443c81efdb4dab3824e4e9591cd5d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 22, '2026-12-22T04:31:02.304373Z', '7725a7e5748ebdda', 'create', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x010530dbcca3f67e1cbffbce5e164cf2e37960b41ac217c0cc5320add7b87b9cfd3d30edd2474b4cbd025e584b25bc1adc34007295b3a749e3fcd3b29c68db4d04', '608352816c8ea37eb1bc45a3b18eca4b', 201, 1, false, '\x5445aacc9bc2c695', 7, '\x10c01c119f1b24b91af7aaf33d3789ab610c2cb92d22b05e570a95d74c2a6d84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 24, '2026-12-22T04:31:02.329838Z', '7725a7e5748ebdda', 'create', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x013dc974ec6927b158549f43c85260a015276e5e133a47e8312ca9bcf6f2c777f0bb8dfd60210efe04c7cba94bdab5f389db15432fc7581dd19bbc28885ec01ef0', '2f36e069c0e02ef78c7cd04959e1e9a8', 201, 1, false, '\x5445aacc9bc2c695', 8, '\x716d76b5125b7d9088ba65c1c33e74dfc136248aae931c94ac23e1787784846e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 26, '2026-12-22T04:31:02.352172Z', '7725a7e5748ebdda', 'create', '\x34f171bdf07c58c8cae421d4bf8b1e1995dece13f1e0969de04387cd778c31d8', '\x01d40b2f2a94051375eb80fbd6d00029ab578ef9a412dc033f8fb3cb8a8942f42130b9404e39f92547a1979a8a8c2462dafd7d4a82fcdf1652088e8c45bae41100', '5360164b11cb23fa55ee6211f4518040', 201, 1, false, '\x5445aacc9bc2c695', 9, '\xeafb3cdd16f51913dd9df0cc74171e8f9881745253fc25321664d7f29b9cbd01', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 28, '2026-12-22T04:31:02.379681Z', '7725a7e5748ebdda', 'create', '\xab2bb9404ca50e78c0715cdc2d848106b767e7e3884967f1c8d9c926f08d7b96', '\x01af83adaf311acf7b3cf1e6586213a864aa5628cf274ae09526e1342d27724c0fd9cc03f7269bb1ffc66f96bed74153b80e796e1555a61818c2f1f1699ea71abb', '7d495267f7ff611c71198b6a273ad175', 201, 1, false, '\x5445aacc9bc2c695', 10, '\x7411f75e0e308431c09b09ccd7bc5c69c876614b8fc3dee402bdbb83f3ad54ae', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 30, '2026-12-22T04:31:02.396878Z', '7725a7e5748ebdda', 'create', '\x644ce0646028440066fded582c963992b646d56214550a918184d62e301d8dab', '\x01c185d9f387bac2c17635d4b50c1b7c66a47d5b02d7baa6d304f4eef3a9e1d7b6ea894dd1979bfe2692c13a0be6b9a0ee0439767f6a55a81f1d5b56a8ab10f553', '82b3a41afd68c96abbcf6d742fe7fe2e', 201, 1, false, '\x5445aacc9bc2c695', 11, '\x31cd79efbabba96c1537aeb649ab77af7c3b08b681daa6d14d57a104434a412e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 32, '2026-12-22T04:31:02.420877Z', '7725a7e5748ebdda', 'create', '\xb74c1ff47c8b95fb3d01ca156a49096b9cefc3f729222e1fa8ce1be50d06d55f', '\x01f7ee67a92a1f90e3093187ec4b1a33ead5c5a511f6900b19a2997da83d57f01d0287746a0f9af1d01df7faf861bf43ec6212249bbe059337e8c46599953c3fc9', 'b9183c568cf3dad7da87ecbbb7616be8', 201, 1, false, '\x5445aacc9bc2c695', 12, '\x87739f2863dd62f74880b083bff56f474129b11581ad3bfac5d8388ce08d4495', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 34, '2026-12-22T04:31:02.443815Z', '7725a7e5748ebdda', 'replace', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x01a6ad1f547bcc82fa6fccb3094bdf756780568012885eabee9b4e83017c876a97238166b21fd7cf91ab33e93f527b6ad9e3545f6d769f9d873a24d2fff64a5f7d', '2b6396f406cefcea6204aa8d5bee53fa', 200, 1, false, '\x5445aacc9bc2c695', 13, '\xbf52ea28227eb018ea0ccccca599fe4932a0e0f853109e384d048ba7877d3d23', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 36, '2026-12-22T04:31:02.468289Z', '7725a7e5748ebdda', 'replace', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x01de34c67bb5e24ccb9d638efbfcd70b090337be146c1ba34a6653012b58afc51492c2548bb02985fe629a5517431da2f7e85adc1585248b87b5116699d09207ea', 'd3f3b83c9e3f366b183d86a46be44ee6', 200, 1, false, '\x5445aacc9bc2c695', 14, '\x7729e3476e14e7c22e6e7053967bca9dd51eb1b0a55ce8347c522c9cb7fb64f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 38, '2026-12-22T04:31:02.482732Z', '7725a7e5748ebdda', 'delete', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x01b5ea81ade6a8a0b4fe39348583c23e1b1fbdb64a2d91b2c54d7463fad0113ad5586e8bae3f012a134e442f83ac537a37af689b0dad2170ad32ddc809e4bbe7ae', NULL, 204, 1, false, '\x5445aacc9bc2c695', 15, '\xcabd4bab56e70591ec0b25b74caef62177199c214ddb4f95767250f4fffc8431', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 40, '2026-12-22T04:31:02.497057Z', '7725a7e5748ebdda', 'delete', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x019f0fb4b0d72f1ee088f0c317b4b5549ba00360dd86a661ec2530639f8ab472d593681b5d3d59e86b3ba39b4128f6c5f9944d87fc8462016f7f4dd5d6405b7f42', NULL, 204, 1, false, '\x5445aacc9bc2c695', 16, '\x8dd38a43a60a8010fb50ff58079b44d37c2e31a9e622163d8a1d8f6291446aba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 42, '2026-12-22T04:31:02.511282Z', '7725a7e5748ebdda', 'hold', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x017754ea1d9753f59c60e88373dae38f367276a700cccecb4b9b19022f30e1bb7640f49e78c1b4b683cd837462a839b5e42fa93f54b4fa71bfd505b19cb530e2f3', NULL, 204, 1, false, '\x5445aacc9bc2c695', 17, '\x43774862de856d1a9b72224edf068788cc248dc4dfdc88dd3449cd3fa4369050', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 44, '2026-12-22T04:31:02.522517Z', '7725a7e5748ebdda', 'delete', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x01e391cf59a4421cbe10761bb89679b336ac9caded8e80a563cdf2b2970fc6d402cbdff6a13f1658901e239934ca705893e27cdd6ce7b5226e317057e81a19f1f0', NULL, 204, 1, false, '\x5445aacc9bc2c695', 18, '\xfbbe81b882fa065a9d29c6ba64adfefba533fbaea7bd6e89228a22653abdb26a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 46, '2026-12-22T04:31:02.539529Z', '7725a7e5748ebdda', 'hold', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x01c6f2b3855e2ed64ef751fc854c7a200c1a305d8ea845d3d1a1bc78f763ae9cfb92f5139d3b9cc6f471bd1f469828146b07b852bacd04e67ccfb078c7ae1f652c', NULL, 204, 1, false, '\x5445aacc9bc2c695', 19, '\xccf99ae969ad2978e7c40f6366f2356adf0d591f9e47dc5d19afd5d4fd507186', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 48, '2026-12-22T04:31:02.565614Z', 'ff2b9ae376827f38', 'create', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x01ca02d30751e6b0d6c152f74056c7f42363e29f588f2ddc2cff4382259f292927a10e66781a1df56ec4f0c7092953498fe349c2f62708b9b96fe9848a97d0630f', 'f24741a7d8824dcfe1101bb3f1d6d347', 201, 1, false, '\xc73499130cee332a', 3, '\x06b07e589729d08582c81e1e753d40c50a80c2d451519efa2a9fa9747099f248', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 50, '2026-12-22T04:31:02.588904Z', 'ff2b9ae376827f38', 'create', '\x6987414ec39e9cc5df3f2972b7a088f7fc452a6946f0e269ef6e2b4524b25f71', '\x01061760e5afc66c97b03189d14322e4246d8a9b7de861865405fedec6f9731d13198c61dfe349493c882948949da8b6bc69a43f417bc1a2438886832e5d572dc3', '3d2d1cc0342d1248f00fe64833021a31', 201, 1, false, '\xc73499130cee332a', 4, '\x82a364cd2e759d4df5843e87dc01af36262c12cf97cab549a75734b486e9a6d1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 52, '2026-12-22T04:31:02.612815Z', 'ff2b9ae376827f38', 'create', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x0170fa5820a8b96b64b0d06c46ffbdba0e81705559c07a28ee6e59f8db2508952a8a2d70f2aaca12cef747b39cd3380b488731be454ccb59fe8b643635e7e3bc2b', 'f73960e075ae57183dbd8f5f2fda4985', 201, 1, false, '\xc73499130cee332a', 5, '\x4723991cffd8ea86fbf10a29425e95fbd83ece6d7c0140f2f8e5b3447f9cd92a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 54, '2026-12-22T04:31:02.633638Z', 'ff2b9ae376827f38', 'create', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x014669c06ff9a9d1b7117f7b3783ee5e174eee47f199cf7398e076deda2a9fa46886d14e7bb8d599b99044d4e042cde6365945778dac0fe7ee41c7b2925d03162c', 'a72db31802a40ae50caaeb8a07b0ea97', 201, 1, false, '\xc73499130cee332a', 6, '\x6830a4a4bf962ac6fe80af16598fef9c5ddc444fcf4fd1d150bcb491abfd0eb5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 56, '2026-12-22T04:31:02.656981Z', 'ff2b9ae376827f38', 'create', '\x78d454bb3c9ea8742caab7ab5d7f41c211212739ec4ba1fb41dccd1c79e3ed45', '\x018afdf282dfe3f00cb48056224a375d602082cf59cd49efab52cb531d5798508955b7b0187c79e2c679630e0af8bed61bc82ca4b96f0f61dff3c784c6525a9c0a', 'dcab46ce1e01347cb11cc3665386602b', 201, 1, false, '\xc73499130cee332a', 7, '\x4e936e36e3221b6e170b192b9708b0f7423ab4ff4edb4e86aa6aaf4e1faa890f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 58, '2026-12-22T04:31:02.681361Z', 'ff2b9ae376827f38', 'create', '\x91cdce65a172dd6bd0ea6e1eb0f712e490ce26eba9a858ea034e7af6519609d4', '\x011c18577bc559a8ce8fad007bd2224007370087c010d70c0cac6dc52f15c471c700d98732088b1878da2c6ef8b57a54908324b234dcf8fa3d866fb208198fa010', '77f07c6c8c7c9df79d106a873c9a3548', 201, 1, false, '\xc73499130cee332a', 8, '\x2797ee1453468c209915c6eb658e2b0fdd44694e7ca18865ca28ccfd24df5a46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 60, '2026-12-22T04:31:02.706258Z', 'ff2b9ae376827f38', 'create', '\xf9c32d29b031517d2d749a658427391cfd4babc8388a53461f65ae79b9daa3c9', '\x01e6072412375b35ab9aba584a217529a5e5f33914ec6fa629e9f55ae6cbac251e7df6b5db4f8bd11a17cfd5c89ba96c7fbf16fc6b528dc6c72ff80f5be29f00f7', '59c9bfce748bbeae6289fb7e2f1aced7', 201, 1, false, '\xc73499130cee332a', 9, '\xa01d75a26a016af16aa64466a934c6826e20e4f6658da63fdc3c2837fbda6ea7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 62, '2026-12-22T04:31:02.731349Z', 'ff2b9ae376827f38', 'create', '\x7388d635db4727d1b49594d4d2d4373da4669fc4eb299f06500c7446815ab40e', '\x0195af2935fdf194183c9e9b670cee92ac2a291cdc15ffb7f62d6a4736bd5b897dfd8bcfbe3733ce535f162685516dccbfa9dbccdfc371a6bbf340255d3f8e81e0', '27ef2d854a2d390b6575bcf4eab0bed8', 201, 1, false, '\xc73499130cee332a', 10, '\xd6b3ce27aaa51aac23797e4a104d5795cdd042827549b6a6c4ee6be05fba5794', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 64, '2026-12-22T04:31:02.757861Z', 'ff2b9ae376827f38', 'create', '\x79021b0e24848707f65d7a8d3c86d43cd1758f71cbc8120453b1505f5b3b7a4a', '\x01e4d104bcc809d20c65702df4e0f81d4e561c2593e5ae2951203c15798f941185f87df1cc73d273e259f07d6ec5cc3e1d8f4ba13a698a07ab380018781d1245e8', '3cc277a201611aa53f692e2d18889aaa', 201, 1, false, '\xc73499130cee332a', 11, '\x797e9a518829febc3461ef36c8431526fa832adb698e59eebf39159f5f95058c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 66, '2026-12-22T04:31:02.784776Z', 'ff2b9ae376827f38', 'create', '\xc6c34f7bc1164e9668e170de1abb986da614cb4e59d33dc32606e985b32ea8d3', '\x01536da1c4e2f19cc2f514e36991aad08b38bfb29269905df4c855f173183696539afce886c2f3bc970d6b3ba2494ad662383d4027577b0dd38a96c804d8ae4f2c', '9623bf6870af0d1eed5879560cfdadc0', 201, 1, false, '\xc73499130cee332a', 12, '\x48015ee6f93e6b70a8faa327c9c17d6ea48520b7cd51f6b9fce829a151a9ad6f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 68, '2026-12-22T04:31:02.81345Z', 'ff2b9ae376827f38', 'replace', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x01d4730296fa37e0ed2dbde8cfdb174240c28bd527f07652e7a07ce3eed75aa7d7c5821b3bf2f54b90dbe41c497e354f9630a7e1357f8b942c1c55598cf4b0999b', '005ef6d17458da9b3f549594275bc697', 200, 1, false, '\xc73499130cee332a', 13, '\xacba7cdb266a7ba45014bd3e94dc42343dd5281cea12f48b30d5c67cc3a1020b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 70, '2026-12-22T04:31:02.831159Z', 'ff2b9ae376827f38', 'delete', '\x6987414ec39e9cc5df3f2972b7a088f7fc452a6946f0e269ef6e2b4524b25f71', '\x01c27824b8a61caadf27ca4128838743fcc6afe71f5334757540dbcbb1fd49d23066b47537b6512325263417e9863b11b6844619ccb23ead859637fb0ff59fd0a3', NULL, 204, 1, false, '\xc73499130cee332a', 14, '\x44548c88cf33e612bc25eb5c58728573123b331e2a2a28aea85b11e8c5d353e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 72, '2026-12-22T04:31:02.83596Z', 'ff2b9ae376827f38', 'purge', '\x6987414ec39e9cc5df3f2972b7a088f7fc452a6946f0e269ef6e2b4524b25f71', '\x01f6e056ffc8d23d05386a43c07e374af7a098321d7ff8fc40d95bcc8ee772b066adfd3142ffa9c4df5fcf0c4f1cc13861d2b4339e689dcb9fb1ffa6696d19a29e', '3d2d1cc0342d1248f00fe64833021a31', 200, 1, false, '\xc73499130cee332a', 15, '\xc4a2501f420252fc9abac708860247c71762171ad889306cedc94241959451d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 74, '2026-12-22T04:31:02.892656Z', 'ff2b9ae376827f38', 'hold', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x01221cbda52bc163f780d5fd5960241337dfb4bdbcb11c3bd30b6c75ce07b3641c32db9cb03a4e3d14b89e5cf635591bcf3a4f69243e8a680ca2a0313f8630a6ca', NULL, 204, 1, false, '\xc73499130cee332a', 16, '\x7d671040725b4eceef63bf226c70d0823d30ff789551cfb6be4172e0344a1297', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 76, '2026-12-22T04:31:02.912516Z', 'ff2b9ae376827f38', 'delete', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x0108ad182395ef9090a44cda906373ea09d9e8d5b7f1fc0820b4dcd91d96f2e17517e70bace3f86dc2c43062230f0c4bffcbcd1bd4c1f199014970760b3794ae76', NULL, 204, 1, false, '\xc73499130cee332a', 17, '\x07a9b696e8a2754b1b7b987ac9961399f2956e6173d6a53151102ec10d162c21', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 78, '2026-12-22T04:31:02.932071Z', 'ff2b9ae376827f38', 'hold', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x0119d18e4a3b28dc284db99b4848fe8ffae2d68705fc5c7dd3be4509c451ff521d5e006dc48c02d298194ef923dd7c46a34845278d5f84105040f23120b8a4ea59', NULL, 204, 1, false, '\xc73499130cee332a', 18, '\xfeb0dd7074ea5df9cbf5f8e6f8e187c8b0842679945cd612dd21aa8dc1867fe3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 80, '2026-12-22T04:31:02.952315Z', 'ff2b9ae376827f38', 'replace', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x0112ccdf582f67c49d05d18f00468005a710f1a73fa4e131afc4510dbe05555aeb823d2521960c7bccc6ad410ddfde157ba13a26b4fd8c7428b7cfebc1ca43f3b4', 'b731c341ceed1fe5a4b25cd8e4884b83', 200, 1, false, '\xc73499130cee332a', 19, '\x0e5e4349e37f0ae04bfa5de0263a12cc5516c3eab4b0647c89165276bb7a0499', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 82, '2026-12-22T04:31:08.856458Z', 'sweep', 'purge', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x01f750e97da6beb5fdcd3f8d4ec5c444ae751d49da948d85a0672034e1360e1083cd690fa1de90fadc338c262441379778326ecccf078d6c5e72da37d4074be9e1', 'f24741a7d8824dcfe1101bb3f1d6d347', 200, 1, false, '\xc73499130cee332a', 20, '\xec7105de571635ab3ec20a9f821a1968df3386d953acf15be8d8944eaca97b65', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 84, '2026-12-22T04:31:09.225519Z', '7725a7e5748ebdda', 'legal_versions', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x01305b264a1c37723e73bae6716005a04d5c85f5a42e1201126bd7107311b2c669bebcc17b1251f532e62b1e629b55cf6f3bb504177a944a88b95fc14b48b56ff5', NULL, 200, 1, false, '\x5445aacc9bc2c695', 20, '\xf690bb3a9f614ab5288163d8ab1c0b21e8d17b1885155666521336b6f8321596', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 86, '2026-12-22T04:31:09.235075Z', '7725a7e5748ebdda', 'legal_read', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x01e8384311d1d7ee5158be1326f37b302fb09a9bdcd78340073c1cc22ded049bb33da67657e373e15f6569b258f3ffa76fba8351de41d56d4c808faf4b0e0a407f', '462400de975785e4ae1971d3600f67eb', 200, 1, false, '\x5445aacc9bc2c695', 21, '\xbf4c508f90adaa6d9e4096208bb65e26d9249c8629bf3b2dbc331a25eb500c4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 88, '2026-12-22T04:31:09.249905Z', '7725a7e5748ebdda', 'legal_read', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x0179ea89fe441120a295c770176d1031ce6455b025c4c70ac5571aa42e897654e9e2ba266a187dd9e9f2a8ab52c9f1e8362e7a6a9a658f2231ddc2515eefba00cf', '2b6396f406cefcea6204aa8d5bee53fa', 200, 1, false, '\x5445aacc9bc2c695', 22, '\x51eb4d9e219f8ceea37b031b90b08592d9a0b24100d21a1ca6f99bebb5207321', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 90, '2026-12-22T04:31:09.266286Z', '7725a7e5748ebdda', 'legal_versions', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x0143b95db453466fa0bba7de756d58e6dc78f9ec4524e27262a07a2a264ffa89667c289f31dd2431376237cfdc1071f502dcccab15e6a70cd36d72681e496d9f60', NULL, 200, 1, false, '\x5445aacc9bc2c695', 23, '\xa47a342fdefea9c991ddf225bf9591f3245fda8981f176b7ce0b6c351fded7cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 92, '2026-12-22T04:31:09.276892Z', '7725a7e5748ebdda', 'legal_read', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x014747e0a033a2ca13208745b80ec1967a0f5a4e17c0be51b937f6b9ab3924703fd21a23a6f8222fd872703c14593dc88388055e2ba16f43accd7c9bc5e0cf6d85', '22379049bb7a3fad36e4fc0c0906cbab', 200, 1, false, '\x5445aacc9bc2c695', 24, '\x25284746d5243151726d668cbf3868ca05847832dca2e49f70c75cc01b8e7fa7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 94, '2026-12-22T04:31:09.29503Z', '7725a7e5748ebdda', 'legal_read', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x01d630c9ae2e310a9b32a3084bb6cdfa59c089a36d175324dc916069bfe9685fa87cf69031da34209ddc04468dd4a61a032e21cd20a304564fdf9f0c19f029e82b', 'd3f3b83c9e3f366b183d86a46be44ee6', 200, 1, false, '\x5445aacc9bc2c695', 25, '\xc3554e3414204680bee6714b18e425635e9248647802cf9cdcc02b3d46163a46', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 96, '2026-12-22T04:31:09.310072Z', '7725a7e5748ebdda', 'legal_versions', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x018aeaa89f87e1eb66288115f5efb51976080bad71322fa2a8f9cb9aec07282e9f9da3a169263f5a0a2111fca878d7b669a931f0a1a1c8f498e6e7720d5d2d358e', NULL, 200, 1, false, '\x5445aacc9bc2c695', 26, '\xaa3999cfc2507b1c942d5f94e8f09c8130a08e13613ee3850e7ec74b5c56a847', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 98, '2026-12-22T04:31:09.319869Z', '7725a7e5748ebdda', 'legal_read', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x01cb036755794991f627a8f0894080129a63251f0bb5b38cef03678690be65a2e1b748bca273138905ff4c99f17e43d6f05123d934a147079814923a04a5dc98aa', '14a429471d85070233fffd6e3f340b80', 200, 1, false, '\x5445aacc9bc2c695', 27, '\x3f6a7b8a60eb8a9ccb54cd6a06cf8c88c116c088777e64eae4837da139bde5b8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 100, '2026-12-22T04:31:09.336043Z', '7725a7e5748ebdda', 'legal_versions', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x01ad08c7b9abc1f3753e3f08e877aa92d34f796debe2f8537c257010ba7f750a098c000e7ce3a2d2b6818b5b20483241c6a08651503734b6c8ff20fb8a297d8258', NULL, 200, 1, false, '\x5445aacc9bc2c695', 28, '\x7830fc738167c0c89652058d703ccb438adaa83e9fba1dd7661a44e759615b1a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 102, '2026-12-22T04:31:09.34646Z', '7725a7e5748ebdda', 'legal_read', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x0179565c4c3bae3622632bcdcc310eea30b8d8f2bd4403581a74fc312d14ca09b9575c11d97a60a769ce50543dc53cae6264851a716d9e698bfdc55babe8b7edcf', 'd08880867f7077f22a00e5137da3a422', 200, 1, false, '\x5445aacc9bc2c695', 29, '\x58bd0acb25da89466ceacfd1db38c634a1b9e1356f42923e7336dd002e60ff0d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 104, '2026-12-22T04:31:09.358448Z', '7725a7e5748ebdda', 'legal_versions', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x0107702b2a175d57c14ec87f3cf987ec9bcee43a4ad8892bc7840fdea7ef001e1c54993be76ab6b7b5067bf3ccca25f2509bb3f36c53c50be8a291da556c3d3f0e', NULL, 200, 1, false, '\x5445aacc9bc2c695', 30, '\x38817a595ca81062a1de1b26a3aad3d108767556659a0c2e98f7fa64ad37eaef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 106, '2026-12-22T04:31:09.369035Z', '7725a7e5748ebdda', 'legal_read', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x01239b8371442158dabb92c568150cc919ae4921bcf2ab6cb84a22fa0fe53597695e8ff68da3bb32be2ff3959ed681018721666c3cfee75b174a054401b9602110', '608352816c8ea37eb1bc45a3b18eca4b', 200, 1, false, '\x5445aacc9bc2c695', 31, '\xe9ef0bbe92cb23db2dfe3aa68d6f650295e0e6d7a59031de8423eff02f35e0ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 108, '2026-12-22T04:31:09.381306Z', '7725a7e5748ebdda', 'legal_versions', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x01254b014b8a4f711db7efd18c7186813652b5b958db7431bcd6a5f19b8565f37c296036d6072862a93a0502643f3ca1f51a0695dfecd5307c74c43adab78fa55f', NULL, 200, 1, false, '\x5445aacc9bc2c695', 32, '\xdf6b8c0d690432c8f9795114fa8c4014305037e0f2bb744cf494541454717b43', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 110, '2026-12-22T04:31:09.394909Z', '7725a7e5748ebdda', 'legal_read', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x0131a801d00c6015a88793c18aaa367a65006fdec63ebb4cf730afe1d8ab4db11164d6e199536326c1529e4186f9af762145a179f8962b623294fdacdc5a931814', '2f36e069c0e02ef78c7cd04959e1e9a8', 200, 1, false, '\x5445aacc9bc2c695', 33, '\xa4fc9513f69f637540c88e2700f2c68709ed38af106544622a0dea72b463411c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 112, '2026-12-22T04:31:09.416891Z', '7725a7e5748ebdda', 'legal_versions', '\x34f171bdf07c58c8cae421d4bf8b1e1995dece13f1e0969de04387cd778c31d8', '\x0125c81019dc465430e6615e5f1bb9b6f4445f7857c496e139e6de3449cb07694b91b9bcd2a31cad690f0eecc1e4778930d09a40b36a606f8d66ddd58d5c23c342', NULL, 200, 1, false, '\x5445aacc9bc2c695', 34, '\xd47735ef3466b0af6f83e7acb48daecf4782012b393259a792f83a5dcbdcf2f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 114, '2026-12-22T04:31:09.430461Z', '7725a7e5748ebdda', 'legal_read', '\x34f171bdf07c58c8cae421d4bf8b1e1995dece13f1e0969de04387cd778c31d8', '\x01bd78f74ff893411952a9aa17a936831694a2776a8ff9ba4e2d1be4f9e716b9ef5d1c836ec555a4a44262ed707ec77b8934633a430be79e9ccfb5a33034242215', '5360164b11cb23fa55ee6211f4518040', 200, 1, false, '\x5445aacc9bc2c695', 35, '\x12cddc29438c279e1e7dea99866c5f454996e8c6989b2b706a030cc0823ea6da', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 116, '2026-12-22T04:31:09.443541Z', '7725a7e5748ebdda', 'legal_versions', '\xab2bb9404ca50e78c0715cdc2d848106b767e7e3884967f1c8d9c926f08d7b96', '\x010f8d5cbab80bfee8f239bc874203f5248951d6dc998f1d56012c8305ed70f7b097e89f1e92bfbbfcb5bb09adbbb3efffd1eee799edee69a891c97fa1c797d53d', NULL, 200, 1, false, '\x5445aacc9bc2c695', 36, '\xb3f0ec687f404cbab37cfb41382fe46998f172cd620bdea40f8a8ee936c4de45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 118, '2026-12-22T04:31:09.454156Z', '7725a7e5748ebdda', 'legal_read', '\xab2bb9404ca50e78c0715cdc2d848106b767e7e3884967f1c8d9c926f08d7b96', '\x01cc7819e6f7f13532b85f3bfddf29a7da56853efdc025f6caf1e87991aa02efdaeaf299ec338fe0bb8b406412b3f4c72f107e4cf48a6a64a796e9575e4647737d', '7d495267f7ff611c71198b6a273ad175', 200, 1, false, '\x5445aacc9bc2c695', 37, '\x6451eddafee09639da974b74382247d5c1df281d26834b7ea4e0c40612e012dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 120, '2026-12-22T04:31:09.465584Z', '7725a7e5748ebdda', 'legal_versions', '\x644ce0646028440066fded582c963992b646d56214550a918184d62e301d8dab', '\x01eb011eb5cfcf84e8ac169a1d272b292357ce2edb96bfe2be107bd6674802b01f39f95e210767fb7d426e3364ef99868cadeb69562e82afe08d544acbb228cb46', NULL, 200, 1, false, '\x5445aacc9bc2c695', 38, '\xbaf7c2db9b5a215ebd4ee93bd66d109524d7ab9a87d99f22c23bfaccc8561107', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 122, '2026-12-22T04:31:09.475982Z', '7725a7e5748ebdda', 'legal_read', '\x644ce0646028440066fded582c963992b646d56214550a918184d62e301d8dab', '\x01e319ce27d50df505a1b593d131fd39da5f371e611357f03a98a2ddbe683f0963eec114987c4b24a14fd0226c18aa6bfea0c3a39e4e811826d2a83d8f51518371', '82b3a41afd68c96abbcf6d742fe7fe2e', 200, 1, false, '\x5445aacc9bc2c695', 39, '\xdccb966ace0194302911d7192e879aaad3b12d013684af57bbec86f1194aa866', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 124, '2026-12-22T04:31:09.487524Z', '7725a7e5748ebdda', 'legal_versions', '\xb74c1ff47c8b95fb3d01ca156a49096b9cefc3f729222e1fa8ce1be50d06d55f', '\x015829e56fe27ce539c1900abc61cb08e73c7b3417a5bb78a5f0cb1df624b6be1175ed2c6cfc5f0d7a904f776669b348055c854bf179d58e362a8af6c8891bdf04', NULL, 200, 1, false, '\x5445aacc9bc2c695', 40, '\x559f4ee6f62f5202dc8b8f3e75e2712fabbcfd7887f543a87a1707fc1ce2eaee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 126, '2026-12-22T04:31:09.498947Z', '7725a7e5748ebdda', 'legal_read', '\xb74c1ff47c8b95fb3d01ca156a49096b9cefc3f729222e1fa8ce1be50d06d55f', '\x0128d1400ddfd85e6974c36696237bc4fafbf4826184090684a732647887063bd97e0a7f7b923a3ef13c7d200a18987823b41f9f96af52845b37e5b9b65fde977d', 'b9183c568cf3dad7da87ecbbb7616be8', 200, 1, false, '\x5445aacc9bc2c695', 41, '\xe6ffe03ce2a1cfaea5f03e888ae9f011503f80679d565162b4f8a9f3b3fcbb93', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 128, '2026-12-22T04:31:09.522142Z', 'ff2b9ae376827f38', 'legal_versions', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x016ffc8281262c1cd4d26c0d9ecdea0f556dc80755441d4b04d1adc31760b9d26d46ef1a9986f43168ea2b473dfa86a541b9ccfac25bcce0977568e303ee958e6b', NULL, 200, 1, false, '\xc73499130cee332a', 21, '\x8429e41a97801cc40748c64377c076c1706f6a25282b3de0ed686700bf45d49b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 130, '2026-12-22T04:31:09.533554Z', 'ff2b9ae376827f38', 'legal_read', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x012b47b8a8108e91e6d075b88359de72d7aaff8c1802fbe969ae2721ed9daf9bf016b05c9fc6f044a6ed4d64e46ba88102ea7f25a26de038c7bf44ae2986c0e1bc', '005ef6d17458da9b3f549594275bc697', 200, 1, false, '\xc73499130cee332a', 22, '\x661afb523447b550781d70a80baccd21951505afbe3d03c2c4749d9f95f41a79', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 132, '2026-12-22T04:31:09.552499Z', 'ff2b9ae376827f38', 'legal_versions', '\x6987414ec39e9cc5df3f2972b7a088f7fc452a6946f0e269ef6e2b4524b25f71', '\x01a0d35be463323595372f36b12ac9946f9cd4f6cd10bf6c83250c122657621836d0b5d87491acbc37907c64a25ebe426c583356cd2e13e8f2165cefa433bfa980', NULL, 410, 1, false, '\xc73499130cee332a', 23, '\x2b5029d72a086cb701529d1954f34ce746375ce1b94c85265985b98f939023e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 134, '2026-12-22T04:31:09.562664Z', 'ff2b9ae376827f38', 'legal_versions', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x01d2a2c0d7bfd03ab7294b4881a67dc37202b656203efeb70a16e3076e569913fcf841b5d530971566304be0237e755f86ab27f5f6f393d0ffce1c4c1f26694098', NULL, 200, 1, false, '\xc73499130cee332a', 24, '\x2985091d36773d666a4360b50aac9ab684f0bca39cdf2405d35867957996f6bf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 136, '2026-12-22T04:31:09.572781Z', 'ff2b9ae376827f38', 'legal_read', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x01516ac42c1b4fd9cb3db30671ea22d8f848757de96fdf035054b07642b30e64eb98f0b2e37ff49474f5cd15b3795d3a502713added44ff0c72c972d5a92eb01e0', 'f73960e075ae57183dbd8f5f2fda4985', 200, 1, false, '\xc73499130cee332a', 25, '\x6a60f592bcfc76cbac783f811cf634d951e6542adbf98a4f87591d2613ed4564', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 138, '2026-12-22T04:31:09.590938Z', 'ff2b9ae376827f38', 'legal_versions', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x019afa5b3e98fade74db11209c720caa79920a1e952c980abf1fe934120749592bd33bf49d464d14155145bb25b19f6ad4bd610cf28cf82c0a38880f868216ac0e', NULL, 200, 1, false, '\xc73499130cee332a', 26, '\x2787477e1db9b17d32eec122a054ba44d962f23ca3e2c6a176c0a634bd5f43e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 140, '2026-12-22T04:31:09.600485Z', 'ff2b9ae376827f38', 'legal_read', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x01803c6f97e902d690de64a9849edd0471c8aeff4c70ec1fecdc8a95a0ed89c6ad5218c22a4c46a6884ada2a2f9f0d2e73f73f5cbefb73e7bd55c76d1371d942bd', 'a72db31802a40ae50caaeb8a07b0ea97', 200, 1, false, '\xc73499130cee332a', 27, '\xb2de612f66d08660e9ef690440a038109c6cfa417fea5868b66525a5146363e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 142, '2026-12-22T04:31:09.612705Z', 'ff2b9ae376827f38', 'legal_read', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x01e540c5312fb465b03f669340599052060d1963c13f41448935d6d72eceb5312d141a01cfeb696dd26527a3a317cd9f343200846b720410b2c6b0284b9c6639eb', 'b731c341ceed1fe5a4b25cd8e4884b83', 200, 1, false, '\xc73499130cee332a', 28, '\x235a7cf2e6d9da7a454ed919d254e1da51a66b62fe68a25b0ea34102c8f87c24', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 144, '2026-12-22T04:31:09.630576Z', 'ff2b9ae376827f38', 'legal_versions', '\x78d454bb3c9ea8742caab7ab5d7f41c211212739ec4ba1fb41dccd1c79e3ed45', '\x012ba0618e7cfafbff0316eee46c572266a09d2c7253562e577a67bdbbf9d0e73be84e357261b00a8511c9deef37f9e910bf5bfcd2e8ada265c0921dac5cba0eee', NULL, 200, 1, false, '\xc73499130cee332a', 29, '\xf88efdfa7c8fe864aaa1a66801e1f1444b62083ceddfa30b0c157b9251e7f1d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 146, '2026-12-22T04:31:09.641107Z', 'ff2b9ae376827f38', 'legal_read', '\x78d454bb3c9ea8742caab7ab5d7f41c211212739ec4ba1fb41dccd1c79e3ed45', '\x01adcdcb456aee5bf96b19fdbda7d7b4cf5293a2d6842bdcfd541baf1cb0685f5f038be57d3e1be1d155965ab731ee06827ef362e8b1b10e6687eac109d4d5c8eb', 'dcab46ce1e01347cb11cc3665386602b', 200, 1, false, '\xc73499130cee332a', 30, '\x382958194442d02df8be06abd0f3b40f2d1d296c0c0fd5ac87e31c423d5fccf0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 148, '2026-12-22T04:31:09.657777Z', 'ff2b9ae376827f38', 'legal_versions', '\x91cdce65a172dd6bd0ea6e1eb0f712e490ce26eba9a858ea034e7af6519609d4', '\x01870119b27c085b0c6a4495a0fe7a03bee643fc27660128220ccf77393ccbc4c759abccb409b256932732b07e6c50027632d6d7e5e2ab58e2493b77d861cdf6e6', NULL, 200, 1, false, '\xc73499130cee332a', 31, '\xb120eec228904c1c029e6cf08d8e3a6fb952b21d27922234076855ac81ee0bde', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 150, '2026-12-22T04:31:09.666264Z', 'ff2b9ae376827f38', 'legal_read', '\x91cdce65a172dd6bd0ea6e1eb0f712e490ce26eba9a858ea034e7af6519609d4', '\x012d46e9d05a8c25954d097f9a4d011ceb12fea426d5b905da2ae4c285aeaa00305f699791c2ef1d9d017ac24f23aa47d802b746a8318b03ccb28d2f1026091061', '77f07c6c8c7c9df79d106a873c9a3548', 200, 1, false, '\xc73499130cee332a', 32, '\x8825e4785a257d08b5d9c3018481c60906c11c7b0d1d44c4535f1877ab93eb8a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 152, '2026-12-22T04:31:09.676421Z', 'ff2b9ae376827f38', 'legal_versions', '\xf9c32d29b031517d2d749a658427391cfd4babc8388a53461f65ae79b9daa3c9', '\x01fcf569876248544740cbfbcb57f886f17649d9521b2d16d4d3d2f4acef85ccde6ce6ee7a70e584d1e0d9f49a564f14278d5f66d1c6db8c12afb2e2d1af03e785', NULL, 200, 1, false, '\xc73499130cee332a', 33, '\xa6122503e8e7a98352ff89ab534b4754826f3fee55a4c6bb9a839c615d5cf437', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 154, '2026-12-22T04:31:09.686262Z', 'ff2b9ae376827f38', 'legal_read', '\xf9c32d29b031517d2d749a658427391cfd4babc8388a53461f65ae79b9daa3c9', '\x010d0b54647caf3a6af42a3bc707af3bbcb094aa292fab7015f168990a717e2f9917421b2a9b0058bc440757ee1cd9badfc78101cabc671fa130cea631cf42ebc2', '59c9bfce748bbeae6289fb7e2f1aced7', 200, 1, false, '\xc73499130cee332a', 34, '\xb7b2cab1453b93da74db74a81d45493bf90ddf5cd5d251d4394aa7f932edcd32', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 156, '2026-12-22T04:31:09.7046Z', 'ff2b9ae376827f38', 'legal_versions', '\x7388d635db4727d1b49594d4d2d4373da4669fc4eb299f06500c7446815ab40e', '\x01c6d05d6fea471cd7e617871f78c22514c5c73d47253b0309cdba8a016903d2a2832b8349da2897599e89a050724d40533e001056ffd375d770e57908aae9513e', NULL, 200, 1, false, '\xc73499130cee332a', 35, '\xc26f05d0f14eda9187990229dc23234d57766c0e6e5f7ad34c5cfca55b7b1c81', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 158, '2026-12-22T04:31:09.716068Z', 'ff2b9ae376827f38', 'legal_read', '\x7388d635db4727d1b49594d4d2d4373da4669fc4eb299f06500c7446815ab40e', '\x0151fc0d1eb16ba16da7bed6cef8ebd14f1af4ce6f724671559213f3e4818f2b50f91480b91c1845184018e2b9aaffce8703da091ef1d2c95a6cf515d156217f0a', '27ef2d854a2d390b6575bcf4eab0bed8', 200, 1, false, '\xc73499130cee332a', 36, '\x587447158c3c4297da189fa448dcd030018eed582158570be0989245060f1d32', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 160, '2026-12-22T04:31:09.726113Z', 'ff2b9ae376827f38', 'legal_versions', '\x79021b0e24848707f65d7a8d3c86d43cd1758f71cbc8120453b1505f5b3b7a4a', '\x01ad3b7dd6ac713c8b6bcb22b18acb9f1db0c87a09b04d682be5fe61f353cb51592e20a4dee5fb6853cd5e1b8a53af340eee9e1b5ae48f3645efbbd92c0580939e', NULL, 200, 1, false, '\xc73499130cee332a', 37, '\x78c74ad8432c9062ec86bec79cd4eab85ade78fba21ee33c9d1174577dc8c32e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 162, '2026-12-22T04:31:09.734669Z', 'ff2b9ae376827f38', 'legal_read', '\x79021b0e24848707f65d7a8d3c86d43cd1758f71cbc8120453b1505f5b3b7a4a', '\x01da266d96f5ee0b32c0b567b61cc4d45d3833775c47ad2d35cf2b2cb0326b7b5b4958d7f170e293325f29d0a1c5e45e29c312b64896ca6928804f0c5f54ea1774', '3cc277a201611aa53f692e2d18889aaa', 200, 1, false, '\xc73499130cee332a', 38, '\xb47a7209d1880bfb07e7d7e8274301fcac320c11827decb350d1424b06861d43', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 164, '2026-12-22T04:31:09.746615Z', 'ff2b9ae376827f38', 'legal_versions', '\xc6c34f7bc1164e9668e170de1abb986da614cb4e59d33dc32606e985b32ea8d3', '\x0101d9f773f272a57ea846115db298d67082d3052be9e4803b7a4c7cbc6a2f3d61bd0b407ba3e2e7c0d2e86f882407f0cc6d5a9e54e649735b25840cd2e202cabd', NULL, 200, 1, false, '\xc73499130cee332a', 39, '\x7a2b05b252430a76ee0a6553261cfae214f426290409fecf9bf0cad2b7b45016', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 166, '2026-12-22T04:31:09.756503Z', 'ff2b9ae376827f38', 'legal_read', '\xc6c34f7bc1164e9668e170de1abb986da614cb4e59d33dc32606e985b32ea8d3', '\x015b0cd29850793b714d59d7ad132c4f50abb130e2694583452788abd210a40926832f83d38461ca628b3c482ff9683ad148585559525c314efdb47df5168516d6', '9623bf6870af0d1eed5879560cfdadc0', 200, 1, false, '\xc73499130cee332a', 40, '\xaccb9af304741f4ba70bbc54ffcdd4344e0b32912a8bdc45b13460cafaa2820b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 168, '2026-12-22T04:31:18.057422Z', '7725a7e5748ebdda', 'create', '\x0c0c377ee5dcbb1137b953566ac2d7ffffa7a9b51a91d3da7690f30d73aa74bb', '\x0136587398dbe8f811b1bbb8f55dba4ac6451dec5ae0fe596923cba24f6d65e715fa131caa040d815e3460b23a74451ec444ac8c844f7fcc030d620abdb53d67a6', '568b147b3b382793b02a96252e483f6b', 201, 1, false, '\x5445aacc9bc2c695', 42, '\xe09ac31f2900b60fd77cc10ed826e24472300516e2764c645523a74b89118ca2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 170, '2026-12-22T04:31:18.083589Z', '7725a7e5748ebdda', 'create', '\xf953406045309e83226054290d1667e6e29747bbc8ff54a552c9ebb5e0980fd7', '\x015953a36544d1c9d7b9272277c75ba1c9947cba2f3db9f303dafc1dabf51ce622d1d6a8a36a8aa69415cd49e552741970a946d30b90fba855cb3f312de439e05b', '54940f39bc954899848ae779992c07fb', 201, 1, false, '\x5445aacc9bc2c695', 43, '\x015e204412620b9c98fa66b93bb178b225c41408732915578cb62b8b60fe8d5c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 172, '2026-12-22T04:31:18.103173Z', 'ff2b9ae376827f38', 'create', '\xd0730d52d3e9bd97d67923476e392b6c0454f532ce35117b1a589b4f5242342a', '\x0117b6f0bd0a36ef229eee1f09ba359ee55694caf06f1aefa681fa31238869aab92cefe5626e6c54a2261394d0ac3ddab0ca9aff1d1c8d888569295fea2eaae9be', '5d3318b7186b4ccfa307c2c961b5585d', 201, 1, false, '\xc73499130cee332a', 41, '\x1135d42d6f7897187f16d2cb6719b01a59dec24ce17af7f12815c59d699bec8c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 174, '2026-12-22T04:31:18.121539Z', 'ff2b9ae376827f38', 'create', '\xa091e3fcc12864a28c641bf3a0e70d6d2273860d93537b898d55a11ca623f7e8', '\x0104407faf6f5b518c15faa8b9f13b1bbed710d935fc5bc91084df81aa56e8a380405ff7325c397a7bed812f2b190c3a5691f17cdb4240907f5e957d1faa9b8571', 'a63a2b96610ecb21ea32c7277a0b6737', 201, 1, false, '\xc73499130cee332a', 42, '\x910432ea19566af959af596b429ae30ed6c0c56c6b6d1b2a06cd39650cda1b19', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 176, '2026-12-22T04:31:18.13109Z', '7725a7e5748ebdda', 'legal_versions', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x019de28db611ec23c593eff83953bb2acc9d3aec52b995a0c46900f7f17c3744eb5eb5b35194ae0876c4a9c31cf7619a37ff6785d55c9683b8c67b8f1be1c4707f', NULL, 200, 1, false, '\x5445aacc9bc2c695', 44, '\x2b9889b6d81a3d15865e952718ab125ae8affd47f905da26332e68594fc2783c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 178, '2026-12-22T04:31:18.139144Z', '7725a7e5748ebdda', 'legal_read', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x0126df4e94efdb308c179764bda2dbf0d9f21eb203f9278ab503430e8f497481becf897c415828f231585946f1ffc460ea318c2cce9f849d3accb6a28f8d185be2', '462400de975785e4ae1971d3600f67eb', 200, 1, false, '\x5445aacc9bc2c695', 45, '\x34a87f78aa0ead77a01e363f50cefef0c6b877455fbf795d1d1ee921e258a8cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 180, '2026-12-22T04:31:18.150891Z', '7725a7e5748ebdda', 'legal_read', '\x7370bddbb0e5389f1cdb1ecbe8e2d5d9e0df638522ad2ecc238dc9fad2a04f9c', '\x01b4379822a1f04891e2eeea56ae7c5fd7c83950050af47bd987f7b93e1fd04cf8015529a9915b898d3f6d2bd19deb225072f585ad614d9b96a3a3a1ba1845f0d6', '2b6396f406cefcea6204aa8d5bee53fa', 200, 1, false, '\x5445aacc9bc2c695', 46, '\x7fa5a53d3d3ea36b1dc7bc712a3e2271d0ddae07c7a8249e7db4d8c509bba5df', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 182, '2026-12-22T04:31:18.162248Z', '7725a7e5748ebdda', 'legal_versions', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x01d8c3e8135b730e2f4accf65e4fedd0080ac04741d02cc65ef9cc234da55637d5ead0baa7de9765e9f0b89c0a2bc735153bcea501c6e83e959c8ac6ccd3f0f51c', NULL, 200, 1, false, '\x5445aacc9bc2c695', 47, '\x514b689c1b0a471bf3a57040519178e603878c8d2712f63f6a5b751a5386a68b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 184, '2026-12-22T04:31:18.172219Z', '7725a7e5748ebdda', 'legal_read', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x01727ee3b5e5b8bc0c46eb63f792af11a6097efbc1ee58d7e2f662a3b4bab5bfee13838b505d8364a8943717645f1f33b2a1bb8825503396f5a42babc6a739b2e7', '22379049bb7a3fad36e4fc0c0906cbab', 200, 1, false, '\x5445aacc9bc2c695', 48, '\x3b46f3989bdee895c34ecac079def8a84817f3e4bcca1d0d25a96337a5731a32', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 186, '2026-12-22T04:31:18.184554Z', '7725a7e5748ebdda', 'legal_read', '\x72c5a35a8ea5f1a5cee695c4b912e457e791ea6843f7323c750db06ce7d60cd3', '\x0197e5fcf58a65871350a4332c256b942e9c25460dd99aabd261756bb24720b9a6aae057f13ed170485196ddf35d69b7f4317e689ef5d58f992c9cf6a5c63c2480', 'd3f3b83c9e3f366b183d86a46be44ee6', 200, 1, false, '\x5445aacc9bc2c695', 49, '\x4a23f653db2c34adcd7cd897c8eec74e99ab36bbe50ca63624d66a8bf8f2c9d5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 188, '2026-12-22T04:31:18.195448Z', '7725a7e5748ebdda', 'legal_versions', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x01f9b34938b8de3a2b02ce5eeab22a49c931a4a180af851212b64f2009ce346e5fcb459031586500feb09bd5faa94722b35638baf1bbc2f41a1139b61aaa6f2ff2', NULL, 200, 1, false, '\x5445aacc9bc2c695', 50, '\xeeeeb7dacea2bbc276afba43b67009a8aa18080698d3ad6c4bbaf993a8cad329', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 190, '2026-12-22T04:31:18.205806Z', '7725a7e5748ebdda', 'legal_read', '\x7e8c3ccab92a39276bca66805fc482341f6c5bda3d575dff8350c341d71899dd', '\x01a67ced658d8cc9e9aa930484cb7ca053ff1cd13a6ccfc2c67723fc80a8fb3c2ba54bcb81e0d1484f6d54dc09411d119a0bd4638ae57b06d513f916cfba778e51', '14a429471d85070233fffd6e3f340b80', 200, 1, false, '\x5445aacc9bc2c695', 51, '\xabc47ae31f52d41e7be5adc7984c95d9704a2af7de20e7ea55ee906c82178c83', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 192, '2026-12-22T04:31:18.228844Z', '7725a7e5748ebdda', 'legal_versions', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x016ba1fa8b52ce89973e7660807feac75ee75506edce1ffdc5becbff1d35e43a67483ca907bdf3c8648ea9b9df0f76f23803842a76fda57e08511f98f5bdb82521', NULL, 200, 1, false, '\x5445aacc9bc2c695', 52, '\xf79678615a878fcde91d13f1e71f1542ec1887874be08d816d1effe0bf28f4ef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 194, '2026-12-22T04:31:18.238269Z', '7725a7e5748ebdda', 'legal_read', '\x0c4dea2ee22d6eb761482eba386efb2b5e1542c9787eefca67d47fd7a78ed2be', '\x016c87ce9d907ac3899d6b6f21d331198ba4c3553ead796cf894cfd03573cd6f85a4e73ae58c2871a310ef9f298825af442a2729d36a33e78276464f1a28d0a58a', 'd08880867f7077f22a00e5137da3a422', 200, 1, false, '\x5445aacc9bc2c695', 53, '\x03d07905c12105170f0d99fe98af951e4a902e80108b7c9c7e7a2480b3962937', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 196, '2026-12-22T04:31:18.248652Z', '7725a7e5748ebdda', 'legal_versions', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x013392a9aa7d47289fe6273eb3a69b063269d3362dcc8b9f3939bc981e999c95598cfa35702aa0fe1505c546d3fa3471ec00188e62e218e33373cca433a5d97561', NULL, 200, 1, false, '\x5445aacc9bc2c695', 54, '\x82dfe0f7838b54517d4b40121d6b75a475fcecb985a1699ff58744258220bc01', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 198, '2026-12-22T04:31:18.256598Z', '7725a7e5748ebdda', 'legal_read', '\xc3d31790bfc514269faf522ee4bcc4ecbcf28f3bd36d5977923022066ba0d2bd', '\x016dbccd1584741b2d9764ffa84b8981c93f7bbc58f2a3982dad0d6cbd9cd8ca4ca932c3473a0670b6e9d89e7755949b36b03f605804b4243e4cb6e47d2b3c3be0', '608352816c8ea37eb1bc45a3b18eca4b', 200, 1, false, '\x5445aacc9bc2c695', 55, '\xb8fd14bc5aaffd998bd48924b88e59ab4e1d1c77e1148b818555fbce309894a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 200, '2026-12-22T04:31:18.268561Z', '7725a7e5748ebdda', 'legal_versions', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x0113443f5c9c9dc933f58a12b1fd2716b57fb6fc47098660021e78bb9fbc65fd2ac9362dd45aceccdca461931a8b54c1273d47e0a8d00568ea3db3742d16266c3c', NULL, 200, 1, false, '\x5445aacc9bc2c695', 56, '\x51236d9a8fa15185ab77fdd291539a6564056df3c1ee2bd235614528635ce723', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 202, '2026-12-22T04:31:18.276523Z', '7725a7e5748ebdda', 'legal_read', '\x37f40d47445d9531b0579299626cca427100d0cb935172c6e5c499142794bfc3', '\x011627cf30ca50341c028e7775eba863edc92cea134f749630c99fcef7fb897d7401cbc842d0e5d19b0b722c68770419d58817df91f50a891c4c7315924f734f91', '2f36e069c0e02ef78c7cd04959e1e9a8', 200, 1, false, '\x5445aacc9bc2c695', 57, '\xee9399d4671c3318a5ca8bfedebe5f2bde5d69819b1379f7cd52bd0c4f80da38', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 204, '2026-12-22T04:31:18.287102Z', '7725a7e5748ebdda', 'legal_versions', '\x34f171bdf07c58c8cae421d4bf8b1e1995dece13f1e0969de04387cd778c31d8', '\x0115928c376fae6a8017a0b491a03fe30113acb33752bad330bc450bd3d1a6654cdf5a993a65e08f0e6be36a9257db86f97ba10558f0527b17010b481d9732387f', NULL, 200, 1, false, '\x5445aacc9bc2c695', 58, '\x5cf6b3fc03369865690c1066bb5ce4344084bf6056303f7654792e44bab475d5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 206, '2026-12-22T04:31:18.296988Z', '7725a7e5748ebdda', 'legal_read', '\x34f171bdf07c58c8cae421d4bf8b1e1995dece13f1e0969de04387cd778c31d8', '\x013251788238ed1eaecf9b01edebcd7e838863fc4fbde6689760029ded5a4a3f8f743edd0fbb525e1c0f501a976b1ccdc7dc18eb8b8b3a3ccd15d298d6c67f24d0', '5360164b11cb23fa55ee6211f4518040', 200, 1, false, '\x5445aacc9bc2c695', 59, '\xcd2b226e064cb183d02305cffcd884123667f4a8708fa43f096457558ee4e648', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 208, '2026-12-22T04:31:18.308575Z', '7725a7e5748ebdda', 'legal_versions', '\xab2bb9404ca50e78c0715cdc2d848106b767e7e3884967f1c8d9c926f08d7b96', '\x015fb13e11599479fd4d500d4087847b740781d0a350c944eb977ed38f77e89931e5f2a50b6027b41dd66fc4b2b7d825ea777f258f5b0c9bb4de6b1161450ee2b2', NULL, 200, 1, false, '\x5445aacc9bc2c695', 60, '\x1054d5a5120213ffb91a4858a55cb479b203a18eb2a7bb8f8283320b4a4a591e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 210, '2026-12-22T04:31:18.318714Z', '7725a7e5748ebdda', 'legal_read', '\xab2bb9404ca50e78c0715cdc2d848106b767e7e3884967f1c8d9c926f08d7b96', '\x01df84e91aab562a4e34fbf6b78fc9fe7eb40a89f0fde5d5fb4cbe0c608d14826329d0f8a8b3ec98e3290b73bdff0b20945e951cb1a79961a610e37da71be7c53f', '7d495267f7ff611c71198b6a273ad175', 200, 1, false, '\x5445aacc9bc2c695', 61, '\xb170401e5a77e1b1341cbd7521c5523ced6aa34c5b062306a6d749ee192ae711', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 212, '2026-12-22T04:31:18.331404Z', '7725a7e5748ebdda', 'legal_versions', '\x644ce0646028440066fded582c963992b646d56214550a918184d62e301d8dab', '\x01cc6ab3c1befbf4e306f001e02b46807af046f7bc70bd98e68b516d4f045a6affc63368a768f2dde71cecf3522e42d2c1a55ee313ee77b27fd08b9550df1d0a95', NULL, 200, 1, false, '\x5445aacc9bc2c695', 62, '\xc6dc61248d461ae5fc2ab881590d5816c421f77a656be26d7cd51404fad6f6d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 214, '2026-12-22T04:31:18.340351Z', '7725a7e5748ebdda', 'legal_read', '\x644ce0646028440066fded582c963992b646d56214550a918184d62e301d8dab', '\x011785cf9985da4bc0cfe3e4e773ae219ce852a7f041456274ac74afdb7138a02da35c777f358a985a3f0e4c38bc31325eeab4a3a42cbd4cbc636eec54e16146b3', '82b3a41afd68c96abbcf6d742fe7fe2e', 200, 1, false, '\x5445aacc9bc2c695', 63, '\x6a7f68dc0ecf46aa325135860c506cafba0ce020bf6f0158e4e43c3093161212', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 216, '2026-12-22T04:31:18.350567Z', '7725a7e5748ebdda', 'legal_versions', '\xb74c1ff47c8b95fb3d01ca156a49096b9cefc3f729222e1fa8ce1be50d06d55f', '\x012ecbb3d3b91889e315f633c474f0be1bfafd8823bf4db6080f6cefde21c79095c6fdeb981e023b71b18215551c4128a78a7408923836e9195c3e2e59a5f99db0', NULL, 200, 1, false, '\x5445aacc9bc2c695', 64, '\xd1e26861d02711489b2cfdec36569d67a94e5369cda499fbfa09976054b478e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 218, '2026-12-22T04:31:18.359265Z', '7725a7e5748ebdda', 'legal_read', '\xb74c1ff47c8b95fb3d01ca156a49096b9cefc3f729222e1fa8ce1be50d06d55f', '\x01f3547181e2c78e440e205c6a0c3a05ea6850b401e4d015b32a2362aa325ad3fa2e8e2312fcf6035d55d2e3f2c870237310d0049191b297a377447df9ac2d3c10', 'b9183c568cf3dad7da87ecbbb7616be8', 200, 1, false, '\x5445aacc9bc2c695', 65, '\xd4d8bdfb4a1512e694a956624e69608a73534c1d4f9f2a7ce06eb495760bce95', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 220, '2026-12-22T04:31:18.370125Z', '7725a7e5748ebdda', 'legal_versions', '\x0c0c377ee5dcbb1137b953566ac2d7ffffa7a9b51a91d3da7690f30d73aa74bb', '\x015c26d8f021378658e2d9b656085fad5cb06f00de3073e4552026c8f85a721d6a398f2faba1ffda52f2b8c70a4d354da98fc30f82964256376be809842d2f4f3d', NULL, 200, 1, false, '\x5445aacc9bc2c695', 66, '\xd0e20116c3ff9c3ef8f56403059066ff7af5b35418eacfed84e4ecf6ec349da0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 222, '2026-12-22T04:31:18.379992Z', '7725a7e5748ebdda', 'legal_read', '\x0c0c377ee5dcbb1137b953566ac2d7ffffa7a9b51a91d3da7690f30d73aa74bb', '\x01671d58b0c5152e07c14b7270791e93401a8c4af27f4801a3506f3f5e4530e6294087ca9cea55fe04a5ec999810885e2976cad604484b9542b535726d7550b982', '568b147b3b382793b02a96252e483f6b', 200, 1, false, '\x5445aacc9bc2c695', 67, '\x9b55326179cd645ba89c4cd296f1321130d783a2ad9cfc8eb85ab32957fe8a97', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 224, '2026-12-22T04:31:18.3914Z', '7725a7e5748ebdda', 'legal_versions', '\xf953406045309e83226054290d1667e6e29747bbc8ff54a552c9ebb5e0980fd7', '\x01ff7dbe6b9d5a593a0293a831956235b474e46b81cd744d3254e5ccc72c100f22fa324daa19ee1309a1e28f5b4f4b26fbdac6991d8df2a46c26e75ae22a375565', NULL, 200, 1, false, '\x5445aacc9bc2c695', 68, '\xefb89f4be428d2ea9a905c12f108570e403b71b33cc770287bd88eb9a069b6d3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 226, '2026-12-22T04:31:18.399693Z', '7725a7e5748ebdda', 'legal_read', '\xf953406045309e83226054290d1667e6e29747bbc8ff54a552c9ebb5e0980fd7', '\x01af656b93ac70052dbcc22e585aeebc2ba5fcd49700fd80930d8f8862970fd32ee8f4171b545ab2ec6b00cf1907331555a4b51649a8a8115aa678c5a9908b8eea', '54940f39bc954899848ae779992c07fb', 200, 1, false, '\x5445aacc9bc2c695', 69, '\xca4bf2a8b22220c2e553c4ae924ab611afa0a8279ff06330913485e8d7b35e1c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 228, '2026-12-22T04:31:18.410608Z', 'ff2b9ae376827f38', 'legal_versions', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x01b9ad92405df8fbb48ffd405f9997c41ebdbe6a93c70abe6eff5db35285586a890056b0515f5458dab597fda322eff7754d54a48ad4c7fb9ec9cb3fc0d94b0212', NULL, 200, 1, false, '\xc73499130cee332a', 43, '\x3c87c86aea2e10e479b61b7854d65faaeeb08c691037df77f30b441a2a376f50', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 230, '2026-12-22T04:31:18.419458Z', 'ff2b9ae376827f38', 'legal_read', '\x0d0a9fa238140a666165fd496123ceff5affe2053fa885f2afb4aa19899d10e6', '\x0166a9098d3e19a3ed8915a78130bf996c86b69f9b1a3a72fc2e5e0cdeb5c0125ad369bab831a30ee263efd86b8b54c0b268ea897602a882ceee386def0c4b719d', '005ef6d17458da9b3f549594275bc697', 200, 1, false, '\xc73499130cee332a', 44, '\xbc2e65ef4913c31926aab4914a0e720ccc66e049324c7f7305b9adf6400e7372', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 232, '2026-12-22T04:31:18.434701Z', 'ff2b9ae376827f38', 'legal_versions', '\x6987414ec39e9cc5df3f2972b7a088f7fc452a6946f0e269ef6e2b4524b25f71', '\x016396030594ba6cb6ef797cdd8a0ee66ad9045c1ac7f5d730136719e2681711b25fed570b43d30b13eb5684e5629035c527c538a3f28e4ac118efb0586cd51043', NULL, 410, 1, false, '\xc73499130cee332a', 45, '\x843e112471aabc09c1562fb3efc9ea945a3f2424d9088f7abab4a02c2a3cc155', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 234, '2026-12-22T04:31:18.442099Z', 'ff2b9ae376827f38', 'legal_versions', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x01b49989a74bf5519ce7f18b4f8c300a0d112c7cc17e53b3a721eb85d6a03a1ad468b6bdbb2a92339ae6cc13c60acdb230c069cba596a6f2961f1ca07369532295', NULL, 200, 1, false, '\xc73499130cee332a', 46, '\x853260860eef64bab1af8ab773fe98309fcb5b6cbab2f25dd6b3900defcb134b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 236, '2026-12-22T04:31:18.44996Z', 'ff2b9ae376827f38', 'legal_read', '\x634bcee8f306a8fa073bb352792771f4b60c327edf80b7ca058dedc8ef9db897', '\x01d17b24daad0bee42c0798f9a6110b14a7cdcb6621dde90fbb00947a8b4f2084a4a4629b01692f9eb8377cafa9e842dfc3bda9d7e408eeac676385eeb614a59f8', 'f73960e075ae57183dbd8f5f2fda4985', 200, 1, false, '\xc73499130cee332a', 47, '\x4ee60ab09010ce20ae192ba8c318d1ba9d459f63d9490483fe9d2ea7017977fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 238, '2026-12-22T04:31:18.466202Z', 'ff2b9ae376827f38', 'legal_versions', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x01fb80894c2618921399ebb2ba46f6f068bd45615ebcd64d5815090ec5354c9948ec58efa29d765eccc5c4b77da6870d3a7d9a6a917db7bbff3a17cf67e2f6ef49', NULL, 200, 1, false, '\xc73499130cee332a', 48, '\x9db6ecec966d639a732469f68ed7a0b24eb9bbd157a222adaa6fb5dd67ec8f70', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 240, '2026-12-22T04:31:18.476543Z', 'ff2b9ae376827f38', 'legal_read', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x01b3de1cc6f42b6460ef03a9224e3775c2164aac72b415d1cba1c383cdfbf91281b64c6bc7f2911479d10512105774d45e5fef0a1c7f617321542e143998ba5c3a', 'a72db31802a40ae50caaeb8a07b0ea97', 200, 1, false, '\xc73499130cee332a', 49, '\x57bb084f087f4419320bdc6d46cb3ff58432ac383270853152bd99ad1caca46c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 242, '2026-12-22T04:31:18.486538Z', 'ff2b9ae376827f38', 'legal_read', '\x1c1d82fd2c8c77599edca3612237ecd8e7343a73ce450ab5c3a6a2d3aca1a240', '\x0153b5b816aa5be4001e634b12ecf7940b0e94f38c8df519f3decefd4bab86f2ed7dd5c9a84ae7d731062b56db8ad35bc3b3f9d6b9df528b65ee07fffd4fc0a9b6', 'b731c341ceed1fe5a4b25cd8e4884b83', 200, 1, false, '\xc73499130cee332a', 50, '\x01e9b63f949bc87e9c9be481c70ff4acec1f075d4798f461e69e3b0c140d2b20', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 244, '2026-12-22T04:31:18.497348Z', 'ff2b9ae376827f38', 'legal_versions', '\x78d454bb3c9ea8742caab7ab5d7f41c211212739ec4ba1fb41dccd1c79e3ed45', '\x0130c50a77366e4253c3518f297ef7d94c416c859e91c6933351fb31a95269dd046f378e2b4124df4807f7261479902b552f821b7aaa1aa005647454c978ceb036', NULL, 200, 1, false, '\xc73499130cee332a', 51, '\xd80cea298135bc9200db315886109f03e7d4ed4c7f4846614519b09dd9f04459', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 246, '2026-12-22T04:31:18.504696Z', 'ff2b9ae376827f38', 'legal_read', '\x78d454bb3c9ea8742caab7ab5d7f41c211212739ec4ba1fb41dccd1c79e3ed45', '\x010d40507274213ff8dc283542b5b3df3efa7a2610ef4ab4273ae07c49032c8af62f1d386b84034155951c7c069d4aa389d5141800471daf7929cc746933d579ab', 'dcab46ce1e01347cb11cc3665386602b', 200, 1, false, '\xc73499130cee332a', 52, '\x7497776a04caaf02af1f3fcb6fa6a3a40f2e13ae7b32b71ea42d0e46908976c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 248, '2026-12-22T04:31:18.515998Z', 'ff2b9ae376827f38', 'legal_versions', '\x91cdce65a172dd6bd0ea6e1eb0f712e490ce26eba9a858ea034e7af6519609d4', '\x01dab735cebd1f8d6a13bc830b24b03c270b6d8e6f48be854750a2c0b0b869b1bfbaa83f4ad504515f0dd7a35be6662b3da2372b9924764a45a9abcb2fd0ba34ae', NULL, 200, 1, false, '\xc73499130cee332a', 53, '\x44921283373161b754e8ccafc07d023a8fe4ee00b47237b251edec855b46e904', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 250, '2026-12-22T04:31:18.524653Z', 'ff2b9ae376827f38', 'legal_read', '\x91cdce65a172dd6bd0ea6e1eb0f712e490ce26eba9a858ea034e7af6519609d4', '\x01bf1f2c962507f6d0bba2150160bf3419a13a8b46d6df725e597ac273af633a769b365f9443850eca81aed591e100f68883cf996b5a385651561ee13d3c392e6e', '77f07c6c8c7c9df79d106a873c9a3548', 200, 1, false, '\xc73499130cee332a', 54, '\x47a35f98b4b7e727101795920551378a137750dd90e695604dc5d4e172dc8f75', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 252, '2026-12-22T04:31:18.533557Z', 'ff2b9ae376827f38', 'legal_versions', '\xf9c32d29b031517d2d749a658427391cfd4babc8388a53461f65ae79b9daa3c9', '\x01274c59e273abdd20869baaaed4a232ea8aed0def8181edb4f5c13892dc43520f95d41299d0084555dab7a7349375c840e080e27495291cb1f6e10b572cc83e64', NULL, 200, 1, false, '\xc73499130cee332a', 55, '\x798054cb41729f462d7975ab779d568a0fd3e70a86f2b09f4e832fb51b13ad38', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 254, '2026-12-22T04:31:18.545144Z', 'ff2b9ae376827f38', 'legal_read', '\xf9c32d29b031517d2d749a658427391cfd4babc8388a53461f65ae79b9daa3c9', '\x0148d3f5c8cc1122bff20dc4785c426965313e361a777f9272558a6e46dc7515e287251decd209ee02e4ad6322683debf21a348025c0625a7b143109725339f666', '59c9bfce748bbeae6289fb7e2f1aced7', 200, 1, false, '\xc73499130cee332a', 56, '\xce88c0ade5b47354370bb4b4c2a8de1322b9ac04c07bcffbb64c36a6766ddf57', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 256, '2026-12-22T04:31:18.555451Z', 'ff2b9ae376827f38', 'legal_versions', '\x7388d635db4727d1b49594d4d2d4373da4669fc4eb299f06500c7446815ab40e', '\x01935a8c8e0c45200bb2855e76bf4d312e87fd3cdc1ddeb8485d767e5c2a24d251fbfbcc5090addfcc1410e37995d53c820de51ca509e8294c28de95e74262dda6', NULL, 200, 1, false, '\xc73499130cee332a', 57, '\x59805dff6108939660b302f38f4489749614fe904b28e65d85ba02eeab9842f8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 258, '2026-12-22T04:31:18.566489Z', 'ff2b9ae376827f38', 'legal_read', '\x7388d635db4727d1b49594d4d2d4373da4669fc4eb299f06500c7446815ab40e', '\x0118c78fc174834cde263741fa768e7cb0c6662be4e2c09f114fb19b73381b816bf4540e04e86fe720e65d780827009021370a09af8d63454909fe3c87a595f417', '27ef2d854a2d390b6575bcf4eab0bed8', 200, 1, false, '\xc73499130cee332a', 58, '\x5cd44b1ebf37b8c26b457b832a474affc9a948fdfe95c3201c653d4fce6764c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 260, '2026-12-22T04:31:18.57686Z', 'ff2b9ae376827f38', 'legal_versions', '\x79021b0e24848707f65d7a8d3c86d43cd1758f71cbc8120453b1505f5b3b7a4a', '\x01b7aad00eddda48a10ed3a57bc557c0c38c2735b48cb7f68e469d6718e8da7662f090dd80eb4d536fb0918063eb2005ce84950dd9d68efa5a339e32bca7864b35', NULL, 200, 1, false, '\xc73499130cee332a', 59, '\x3c1a48ae96bb313013cdf126fdd36f46eda59a8344a36bd2cd25aa4177b6d857', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 262, '2026-12-22T04:31:18.586042Z', 'ff2b9ae376827f38', 'legal_read', '\x79021b0e24848707f65d7a8d3c86d43cd1758f71cbc8120453b1505f5b3b7a4a', '\x015ec0b7a0a665df1001cad0a8e572cc84026ac48e93a11ac720bec3e3d46092086bfd6392134b60b53d3408aedcfff1b5e8991ddbf16c897705c9443e12e3de52', '3cc277a201611aa53f692e2d18889aaa', 200, 1, false, '\xc73499130cee332a', 60, '\xa7b5bbffa6ecd9b8b5ce222c08a483a32fa77dd8b66a8ef0cdcc8f24a076ccbe', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 264, '2026-12-22T04:31:18.598751Z', 'ff2b9ae376827f38', 'legal_versions', '\xc6c34f7bc1164e9668e170de1abb986da614cb4e59d33dc32606e985b32ea8d3', '\x01183aca42a1ed92ebec38d2155712b792da4483b7f5d25bf5ab8eccb1c9f66d05813d89d8737849f0738059f3c6c5a12ef4a2468e77f86683d87b59ed790c1af7', NULL, 200, 1, false, '\xc73499130cee332a', 61, '\x24fceebddde487b6e845712544cb60b4e2d40346684b53f1a35ebb913be99cb7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 266, '2026-12-22T04:31:18.609643Z', 'ff2b9ae376827f38', 'legal_read', '\xc6c34f7bc1164e9668e170de1abb986da614cb4e59d33dc32606e985b32ea8d3', '\x0186eefd9eb1f3fc1262ec067abfe41c04d87264df1992e4da6112f49082b59faaa5d20fa659f3029496a7dc3f18a74373d5391f0d9350fd72b53a1942f594ae50', '9623bf6870af0d1eed5879560cfdadc0', 200, 1, false, '\xc73499130cee332a', 62, '\x10861861f7149326ed3f901603d1a97370389a51a94d62ec0855bc5b102fd79c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 268, '2026-12-22T04:31:18.621415Z', 'ff2b9ae376827f38', 'legal_versions', '\xd0730d52d3e9bd97d67923476e392b6c0454f532ce35117b1a589b4f5242342a', '\x01a7f80787b9dfc188402d86bad0ed0f2a455bae516325fe1fe16a352b0f9ed045556473b44dcace4915f5ae5141ad869d55f1c5be1c4d1fd07aba63edffb41f21', NULL, 200, 1, false, '\xc73499130cee332a', 63, '\x5f9de2f791dae1778d96206e832e0f38270d5060504596af3333f9ed8947fab2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 270, '2026-12-22T04:31:18.629655Z', 'ff2b9ae376827f38', 'legal_read', '\xd0730d52d3e9bd97d67923476e392b6c0454f532ce35117b1a589b4f5242342a', '\x01f33add5e317282ccc1dc42311e6bc815de354163307071365013d77f9d71d35820e091c4510b6b420fabc5186cd015eb855305e574277e754904ec184f9e5003', '5d3318b7186b4ccfa307c2c961b5585d', 200, 1, false, '\xc73499130cee332a', 64, '\xa4e98509342804a22d53494275a682c49e9d1b5534fcd14ad0f9e709c39f8d32', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 272, '2026-12-22T04:31:18.642202Z', 'ff2b9ae376827f38', 'legal_versions', '\xa091e3fcc12864a28c641bf3a0e70d6d2273860d93537b898d55a11ca623f7e8', '\x01ff8202940ae7e648e5b639ad513134ed814bc5bd5fc916abae6fadedd958514560990b4762abe7c97117b8c109363ac854d7ff4d22194b1f66fed53c7ca9d121', NULL, 200, 1, false, '\xc73499130cee332a', 65, '\xd739e1d737531fff3b00681d473e98083e90c5c74d9951588cf0e62e1ffedffb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 274, '2026-12-22T04:31:18.651829Z', 'ff2b9ae376827f38', 'legal_read', '\xa091e3fcc12864a28c641bf3a0e70d6d2273860d93537b898d55a11ca623f7e8', '\x0178f2a51c7810fbc5d37c4cbd8e3d90154e3b9262dda14d1587e1c9786098952865d2b21d64f90b6d4d21144c6e865ab8a65d2e6a0097632db70a2210ee90e9b7', 'a63a2b96610ecb21ea32c7277a0b6737', 200, 1, false, '\xc73499130cee332a', 66, '\x1b1d4accd374c049b75d643b2ce6c4258b7074a69e239690bdf8e59e71e72f3a', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x5445aacc9bc2c695', 1, '\x01afa1f2854482794b044de343496fc041c0fbde779aa51304ce09bf56609bca0c8c6d7d3134a9ed52c8d93c9dd785d501ace09fb9fec807b3d46b389c');
INSERT INTO vcon.audit_key VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xc73499130cee332a', 1, '\x01a0d37099ef717cf04e6282aca6294e101582f183106eecc56e7a622332f4b08e5e74b10d708bb5954971206480cfb14a4914593626e0c86cb31ac281');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xb425ab2a22aeeba0', 128);
INSERT INTO vcon.key_use VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x1de6c913079f0c6a', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', 2, 1797913876896893000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', 4, 1797913877233972000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xadcdd30002dcdcb2', 2, 1797913819026570000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x7bd84a49ca4df27b5a02751c4e5e6b11', '\xd60192c9f2bcc2d7e163497abfda2ac8', '\x019b46eb7b749112e864ea9d1ffd3b3cdd6e66e6bf5704d916fe84427eb7b13868d421', 1797913854193335276);
INSERT INTO vcon.membership VALUES ('\x6c9aafa4e9cfb72c7a0a94d7a755aa71', '\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x01d9ff262304e4686a7fad49f487c2d209e1c391be0a53584baf410e79850a07665ba527', 1797913857846264663);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x1c8a10bc818723f1fc2a314a13127c6e', '2026-12-22', 12, 12, 7401, 1797913876585927795, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xe0178d7e04ebc7c5635348dcd62c1d5d', '2026-12-22', 10, 10, 6237, 1797913876944057749, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xddc8cf1f9d2c6a66', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-22 04:30:15.8442+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-22 04:30:15.896705+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-22 04:30:15.904966+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-22 04:30:15.905644+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-22 04:30:15.908186+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-22 04:30:15.912318+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-22 04:30:15.913033+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-22 04:30:15.918732+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-22 04:30:15.921598+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-22 04:30:15.922147+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-22 04:30:15.923319+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-22 04:30:15.927529+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-22 04:30:15.933986+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-22 04:30:15.936956+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-22 04:30:15.940102+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-22 04:30:15.950022+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-22 04:30:15.951805+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-22 04:30:15.956664+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-22 04:30:15.980798+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-22 04:30:15.989151+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-22 04:30:15.989815+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-22 04:30:15.992186+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'de078dffcc701b8a6eb56d49470c747b');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x5340bca87a0c605cfaee251cf13a1dcaaf91ebf9f58c334a571615545e9786cb', '\x0186da7391033cf67509fe8a5aa10b7891bc653639e5314d9b3a263a9c5fa180155217bd7c', NULL, NULL, 1797913819051788000, '\xb425ab2a22aeeba0', '\x01788a813335b48f7e5545e3573fb149e431e5015f472ee1d6d02cead82b84b40a305bc65d87fa6082ebdaabdd22bd77563c8b75485250ce29285b1079', NULL, 1797913819051788000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x3672a6d8b399413b3cd77c8be96f1e7cf70730376c1d13350ad444296da8eebd', '\x01aa144a68800e6f7df491afa03a81e21911981b8049ff583cdb4c501eb7976ba590859fbf', '\x01ab06dded58f94201631bdf38e310f99be8ee1a62848590971dcac5aa9350', NULL, 1797913837684824000, '\x1de6c913079f0c6a', '\x013639afe1b09e2e8cb5e75697ed9d8b709bde817ef7f2b07af38a7b8ac3c23482e15f7e36f23813b5c5bc38884ffe80f0705c98ecea2a4b30783a8eaa', NULL, 1797913837684824000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x058cb8f028f9bcce');
INSERT INTO vcon.tenant_catalog VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xe0acd5a0431a2caf');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', false);
INSERT INTO vcon.tenant_lock VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x30c6fb7b23457271f4f1bdce6c99616db14b7b3522016674d70a71a5e7d73b3f', '\x010a3cdc2e0b56908017f32a4762f383e2483fb28bfdc69fa50fcefff35e2ee187ac119a49945a7f541cd146c6', 1797913862835960000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x7bd84a49ca4df27b5a02751c4e5e6b11', '\x013d2e282ce0a7ca1bc5ba62c8a0402d8e4a47421527ffde80aa697cb551a2768c3ddf30ee54ff8040a48d', NULL, NULL, 1797913846982505631, NULL);
INSERT INTO vcon.user_account VALUES ('\x6c9aafa4e9cfb72c7a0a94d7a755aa71', '\x01c4ba33c21c9f42609f706597e6f8459529147bd35161c61ba52ae69e476d7f18f4c7cdf2fbfb426c8d38a3', '\xb28c12ac089413439fe6f582aa49d7e57bec2125f1cc29d022c170b262a7c7d0', '\x01d59b13e4735ef3da8df830977c4ea56585a7fdfe6a4821879955295861fd1d5fcb877818a024d688a6e787c300b8acc48e542afb5bc052ecc79b6b7b15e4ac', 1797913850479500860, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x62ee634cc08f84c3b4d2e74ad08b9175aae9c7420eecc408cd37b084ac41143b', '\x01f9116e93e048e3ad22a20cf79f55e9d432bd5200706fe157ae039250b24b94907f0572cac2f397248f9ee579', '\x5360164b11cb23fa55ee6211f4518040', NULL, 0, 1797913862352172000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x63364318da92384b4d80302b859ba94182c503719aa2cfd7b296a7318851caf1', '\x01e820c276262598fb0586b2f3d90f921a4974315bf095da44b06a5fc677132f8471a2cfedcc154f867e4e276e', '\x7d495267f7ff611c71198b6a273ad175', NULL, 0, 1797913862379681000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x2bf39506fff40cf984b0297d323819876453ad60a57f8e7be15f2f7d765c9195', '\x0163d7ba0f24c2a389f3214da139dac7b477d872509452714eae1ccb93d2ad8671b7746a6896ba5362e74a4d42', '\x82b3a41afd68c96abbcf6d742fe7fe2e', NULL, 0, 1797913862396878000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xddf22f1f4612e94fe1135709823e6f6018e0654301a5a3b24bfc659873845bb9', '\x017b8a271ba268cfa7001e84ad5525230e0e2e7760c10828c63072de614e39e956d350f1afe989c0094d543d8f', '\xb9183c568cf3dad7da87ecbbb7616be8', NULL, 0, 1797913862420877000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x3c65a00e1a1ca781a9aef2a8df5d047959b4907b135c029ea2f6774d3b29cc33', '\x0143dd909c5bb1a49ebd0821f47a07b2151238f9ebe7ef0bc50540955788fd48830a343f1a1c783736e0852bad', '\x2b6396f406cefcea6204aa8d5bee53fa', NULL, 0, 1797913862188646000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xdef4d3991a1558299b6a9ba48a70d4ca3e53855cddd4421097844b3a94785c33', '\x0175d3268d63cb363a6c62f353f9166d21b2a4c3479943a8489236fae5217e73cccdacd69351442cf5ef16b59a', '\xd3f3b83c9e3f366b183d86a46be44ee6', NULL, 0, 1797913862226203000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x26b275869d76310ed9dafc93883d875a7d10556ffeb0557521be52e35ca39e92', '\x0129d3c12b115f3a11980eb5f73df9de4a9996a60853b5d6d3168e46d718b23700e10eb594e1241e4734a74797', NULL, 1797913862483298639, 0, 1797913862252635000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x4da171d63c3ef3b49a5aa45c95b9336335dc12546f68c090688d5e8aeaa11fca', '\x01b19b85e65731779f2d5d7f8a9f4730a99c6d35833046c4f7b08f76919709b17e7944c7ec72bbee5945d10fb4', NULL, 1797913862498014974, 0, 1797913862278756000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x749e3186e9b36de1931066567075c65c2211c93eb111d4d60b83c0d57dfc946d', '\x01f31f9a742f254d74b3ed92ea536881bd46e75adf0bb7c63c961e6506307c3edd1b97f20094167daa238d3af4', '\x568b147b3b382793b02a96252e483f6b', NULL, 0, 1797913878057422000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x08e42962c70947ab40132814066569292d5f61829e1f8ebd625bf5cf1816bfdc', '\x01b99942ddfc8a267436a59adcf65d3f2f8f048c03596c5ac128d462b91c4da785b07c013cab706130a98952a9', NULL, 1797913862523101864, 1, 1797913862304373000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xb6c3b1706e82b95813367517f8aaf5bc78077cfa85ea0b0e4e9afca962c655b0', '\x0123eb78e72153ab4882703d808d04b9c8700b0ab46bbe4224d50997fe4fd13a5c372dbe699de8461a018a2d12', '\x2f36e069c0e02ef78c7cd04959e1e9a8', NULL, 1, 1797913862329838000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x702d7d7723589e4eb1171d018701768cf8a8326be54def9565ab0252951fd602', '\x0180b906aafb36280033e485700f61dc61ee5d39f7d32f3f390fa13c03d04e03a1cdbc6f9e276952faf8efcba1', NULL, 1797913862913813750, 1, 1797913862612815000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x52b86d8438042705f9e28d57a8bc67036fe39f710b72e68ca5ed9cb6712daec1', '\x0195726718a3ebcdca5c6d042abd94b892227b42aa2eb3915cd93ecd3905d0b1fb85dff491b073e3dc57d1dbec', '\xdcab46ce1e01347cb11cc3665386602b', NULL, 0, 1797913862656981000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xf979ff13b300ee7a8b6cb808e6463788b705facf1031e1b25382cb017f86c72e', '\x01b72896eaa8a22fcbd1968bb130f0f9e8ef6a36b2ed409f3ed8670d11963c1c3aeb2c2f3887d5d9a9cb491acc', '\x77f07c6c8c7c9df79d106a873c9a3548', NULL, 0, 1797913862681361000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x1eb710ce9dab3a5f301fa85cddae601f3d8af65963739b2ed9831c8dc593a467', '\x01d9c0a0407b7e2c48b0669fb1a7779b3ab738e111f5c961459f63dcdf563a19f1744325dbb7dde51e9d155114', '\x59c9bfce748bbeae6289fb7e2f1aced7', NULL, 0, 1797913862706258000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xdb18676a5d99bbd405d0e41b39cf02e805cfd6a12aff58dbb7c51170bf79a705', '\x012fc8cf4e1318566574d2bd6479c8d14db15bd7105b108a307532c5fe518156dc17bfa18c3eb618f683fe859f', '\x27ef2d854a2d390b6575bcf4eab0bed8', NULL, 0, 1797913862731349000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xd79d74e64ed6823426840b54394828535dc1e88f14478c99c307f060d84c0841', '\x01ed3ebf8d98e6033041c967f16afd6df086482e200c09b56fed4d7d4492adb8f37c43c28869534eb2b05efa5a', '\x3cc277a201611aa53f692e2d18889aaa', NULL, 0, 1797913862757861000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xf70460fb3283631c1d9c98fd78bafa264d9201c625fef57619653dfba8e1ed36', '\x01ccec8ab55ea2b20b7645208a7832ec7ea0a90eae80045890760cb457be569d78645dab8a4c205308296cf868', '\x9623bf6870af0d1eed5879560cfdadc0', NULL, 0, 1797913862784776000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x371ab0eefe9e7814ac5fa1390fd6e026ccb343d0af746f8f3ce586e8e30d0f0c', '\x01e2aa3650b03abca3c5c484e1cb23c5e78b9f73b0ed51a54d975c45c9d38a9ef2526fd33a5f0489e672aed155', '\x005ef6d17458da9b3f549594275bc697', NULL, 0, 1797913862565614000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xafb9c0937668a7d1ba43061fc9b95d11efe80378ae37ade2e1b5d6f77e76a0dd', '\x0155bc41b7ae30bb692a878acee986b9f6af014144f11984a14b0fb98c22fc134aa735aa19f317a8d02fe83841', '\x54940f39bc954899848ae779992c07fb', NULL, 0, 1797913878083589000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x87ec27394ba6304385d2fefe52a2eb9d41a7b831628f55c247310cee5081f751', '\x011a64a92f7e5db4becbf9cd5bd6347a366eae6b1102e5fe98557a81f5d375520f290a7465c4e1edc689d9ebe6', '\xb731c341ceed1fe5a4b25cd8e4884b83', NULL, 1, 1797913862633638000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x9f12038aa506432abf03b85b2ac0d6ac5e840b3035d39821d96f8ad898fe00a1', '\x01f7b3b0fd612279e0a0831f0908a1a8ab903e3b29b7e389d3e291d8749fb9b229d2c7e5e00fc0c314c83b765b', '\x5d3318b7186b4ccfa307c2c961b5585d', NULL, 0, 1797913878103173000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x3719d1ac4b1b5db4b93436493756a39604270b7249e4b21b6ab93093124ebe9d', '\x011cc65fb886a24fbc62a96e299797cc0965535b0d931be4d8cd37cc146b91fbd65e6f140b9eb560b02285ef0e', '\xa63a2b96610ecb21ea32c7277a0b6737', NULL, 0, 1797913878121539000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xf73960e075ae57183dbd8f5f2fda4985', '\x702d7d7723589e4eb1171d018701768cf8a8326be54def9565ab0252951fd602', '\x017503b0e608e3eb229cdaf0b54d50f8eb5fde6205c615ed4e79f304e81945d7624710fbd9', '\x01042d7b229be1fca51740fc04501b88bcac5b28527efe97f6f2f4f2538d', '\x010f5ef801c8a1cc37e9cab5cf00cd01af6f40a3e51f14f60eea9ab4461c21dce0611f8f36', 1797913862612815000, 1797913862913813750, '\x1de6c913079f0c6a', '\x0165eb0149ba5ade20569e7fe7964a47426ebb23d796b792dc99e1f54cd4a5e864404f4e7e0554abac483818b4db5c4bd82a091b517af90f88540c2597', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xa72db31802a40ae50caaeb8a07b0ea97', '\x87ec27394ba6304385d2fefe52a2eb9d41a7b831628f55c247310cee5081f751', '\x01c536e4a8ca4f5f7cb0bff4056835c6b677fb8cfa14ea0c080fdd89294d739aaabe7486de', '\x0135053b991f8b53ccb34d1df08efc382eb84978cdded0cf2385efb1d9bd', '\x01c3960dcd445bc844c7946ca3fcc6d98a50ce2920d89d890ff031e2e61b32f3583065d1f1', 1797913862633638000, 1797913862952315000, '\x1de6c913079f0c6a', '\x01b07f2cb2fbbc8fd9c5df9f662adf65104cd8cace62be40fab55ec330ff67574dff66c3afcf5068ba4da9722f153440cbcd90538b00e7878d51868f7a', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xdcab46ce1e01347cb11cc3665386602b', '\x52b86d8438042705f9e28d57a8bc67036fe39f710b72e68ca5ed9cb6712daec1', '\x01995c666431ea118dabb7e9e94fbe4d02487387aecec947d9e8a23e2c2c3821ec02bca4ec', '\x016e5971e57d0b0cf4fb2ddbfd5e36083859dd83d8434994a0a3a2699abc', '\x0105c473b65b593dc68df767e4280afd3ff69e28268f14eecc539d16e6b2cf84198da78971', 1797913862656981000, NULL, '\x1de6c913079f0c6a', '\x01e2f82354ffb47b8ae385c6b4e9e3c46ebcd83a0f6c35a1f2c5d63c0fd5a9ff3d5cb9b13c72ed8f0f13917610d3f902599aeab2a0a493e641792a2773', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x77f07c6c8c7c9df79d106a873c9a3548', '\xf979ff13b300ee7a8b6cb808e6463788b705facf1031e1b25382cb017f86c72e', '\x014b65545f019382b042a2dc98c900696f5e6f62ba4f0def88eddf614aad60085aeb281c21', '\x017e78bb827f3a1463532bec9fc7ff50385b6c60580a5bd5a5f891529e99', '\x012f5bc67cf08549485996e2c3c37e134a0134e646a71890df474bfc3add8764a6a2e5866f', 1797913862681361000, NULL, '\x1de6c913079f0c6a', '\x0177452ab99730da4293c33a7fc85a6d32916db1d971bd6dbb33a2e200f73a41ee2f27f89ef93eb0981170d749debe91e172959d6d5e9062193c2c6fa4', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x59c9bfce748bbeae6289fb7e2f1aced7', '\x1eb710ce9dab3a5f301fa85cddae601f3d8af65963739b2ed9831c8dc593a467', '\x015a1b7cbd6dc8f55def4c3faa6ebdc263267038a4e73491cf4a112d920bf62834ad594fe7', '\x0197db68847a768aa1abe4ce65c8e181e9ff885db0da7a9e113763a49531', '\x01ac72c5dfec5889beb98280f1c9aa74b1be1f5556cd58bb256f2bd06509b648c30b9dc479', 1797913862706258000, NULL, '\x1de6c913079f0c6a', '\x0117e0f6eea21a3e4a0f4d0716c76c78f5eb00cfd13304079e3ded924a45234218904a957a2ab088759f554bde6c2db2c09dfc59bbf4b2cc8fa96ecf44', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x462400de975785e4ae1971d3600f67eb', '\x3c65a00e1a1ca781a9aef2a8df5d047959b4907b135c029ea2f6774d3b29cc33', '\x01d24c04a2e37bfb1f658fae13bf5af1c349a87100507fa55c1f317b500a28753d9ddd3c1c', '\x01d48c816511020005bb828fde9696ec28e7a047cb514463bec2ed932295', '\x015bf960b4d1a8cbe966a02c96223eb7f15b2dc8db346059b67fbd06e4f52c557fa0d0fd53', 1797913862188646000, 1797913862443815000, '\xb425ab2a22aeeba0', '\x01d739547553488daf9566b293a38df862fe5a8f27bee80565404900a7697fc87851866bdc1ae8fd9f23b53a8c915b0737b6a67d3fe94666023d3bfb07', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x22379049bb7a3fad36e4fc0c0906cbab', '\xdef4d3991a1558299b6a9ba48a70d4ca3e53855cddd4421097844b3a94785c33', '\x01429fea8fe58faa1b010a3667eaf191d4c270ef5b931670aecd11190891073ecb8d5c8475', '\x011934a7e1fc6dcc3bb2ac86dfc05f87ca69ef0f095244c8393347a6f65b', '\x013474bbea0cfa64a8c8e247f3630bcc1d9bd7050638bf87e1fa2fd7593796d2ee0d5f7360', 1797913862226203000, 1797913862468289000, '\xb425ab2a22aeeba0', '\x01202f3c2677e64cf9d566bbbccfc809516ac9f3be84ff19b51f55b8c31cad2393de9fdf273104efe270d636a35988bf61652475c27829a7332ad4197d', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x14a429471d85070233fffd6e3f340b80', '\x26b275869d76310ed9dafc93883d875a7d10556ffeb0557521be52e35ca39e92', '\x0176a9a2be6865c25c803c6dab5b3a62b42b0e06a6e6d945a809d35256ae247e17e659ea36', '\x012d7a30364ad0712ad652dee0b5fe23e19bc28686113ff590e7ced95fcc', '\x01d13ea9b0964511d62f40047d1493c2833c64365036b7c378b9607127ead7ff3850454454', 1797913862252635000, 1797913862483298639, '\xb425ab2a22aeeba0', '\x01ca3a1d1024619a7d2ee442566807ff47ff25211aedfb0b831bf091c56c3b54958b239bd401d1a14af6796bcaa0d13d84cfd8f0c030bcfd8bb3f5dbeb', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xd08880867f7077f22a00e5137da3a422', '\x4da171d63c3ef3b49a5aa45c95b9336335dc12546f68c090688d5e8aeaa11fca', '\x01d82a86536c8dbfa5a11a621e3e6fc13915da4251929ece0b9a4e4bb1879693011d28741f', '\x01d276dd18786fb3b928cb4732b9fe131d384d7a547b071ff38a64fc4cc8', '\x01d1b7891dfccdc36a276fa0e310b0ddc920e9d010fdf4943a0ff25a671abafb00b40076fd', 1797913862278756000, 1797913862498014974, '\xb425ab2a22aeeba0', '\x01d130dc8c9f4fcd28f1f9f31a6ad470ce3d67938713e921bd59431ad23d9a5ce3a26e7b4667186c38b1c6a75ac6a89a5a0d4e2aea429c6ed397899fe1', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x27ef2d854a2d390b6575bcf4eab0bed8', '\xdb18676a5d99bbd405d0e41b39cf02e805cfd6a12aff58dbb7c51170bf79a705', '\x0117f14a47ada954ee528b831eb3f50971ff078223ef97d3393663ba9b650ba6d59bf86a32', '\x01f7aba8395d3aa339a808163a612dac9583f31a766150f4a1e62f3cc9e9', '\x01e3267a6173fbdaeb6b5a369e5d3672adc9154329d6a3f28c3e3e1c320861a6d5b900ae08', 1797913862731349000, NULL, '\x1de6c913079f0c6a', '\x01971380cf3656e427bb4d5524f590184a2dfa11c9f4b642cf735e937a4fbf06f2947718c37f3ebbb9582fdb4f0f55d9f409de30dcd113087841935d9d', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x3cc277a201611aa53f692e2d18889aaa', '\xd79d74e64ed6823426840b54394828535dc1e88f14478c99c307f060d84c0841', '\x0160979d66d7c1531a77510b7d77164d97c2e7d148d4fc8842d4fe2389c28af4e3934ecce0', '\x0135f14e341a6cd10bac560c969ff6259e2f74327dc5e45035a0d1d84e16', '\x017d152937647bae075d7fd6078e68cdb3e8b7bba37334a133b55368ac633b7cd5add896af', 1797913862757861000, NULL, '\x1de6c913079f0c6a', '\x012e90f7a2a9fb369e4d4758f810831ae72a476519a6214cf694f0e78a4e213cd541985c04f8a543d7da56ecc5f55e7157fdb158ff16a4d07eaf4a1e45', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x9623bf6870af0d1eed5879560cfdadc0', '\xf70460fb3283631c1d9c98fd78bafa264d9201c625fef57619653dfba8e1ed36', '\x01f0b99d236111a97a5e802d8f2ca6a0b9670b11c42dc66ac0076ddb1b30d4b6eb926add1d', '\x019dbda5df9356c3625529c4223171485494757a952b49695a33dae8a566', '\x01ffe9223a252c27007a4a88930542f99fb118c5ceda55b60711ecb3ab3ec34db7524feb59', 1797913862784776000, NULL, '\x1de6c913079f0c6a', '\x013cc979f4296b888315bef19ccc36614782cd5ed8fd7bf0150680108d3cf16cefb8dd9e165219df13a67bdd0e2819a00931706112c72613ac0b11df4b', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x005ef6d17458da9b3f549594275bc697', '\x371ab0eefe9e7814ac5fa1390fd6e026ccb343d0af746f8f3ce586e8e30d0f0c', '\x0111f5fb213c8d5d531042a12e5a368b7fd03c1ef8ceb9d0f3bb111efa597082f420aac640', '\x0138429860d5eee49155906592231feb1e88b62310709b201f0c215f8320', '\x01205f99ec7a61832f3f9a9c70831fe39c29b8e0964a7aa994a56414fdb812b0501f2dd28d', 1797913862813450000, NULL, '\x1de6c913079f0c6a', '\x0112cbe3f85cb936fa1a54f7baebca6af2e640fc1907cd1083556214f1763a49e2ea2e177d76c3b23375c79c04093e1ebd3fc96bfa349c5d135810dc71', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xb731c341ceed1fe5a4b25cd8e4884b83', '\x87ec27394ba6304385d2fefe52a2eb9d41a7b831628f55c247310cee5081f751', '\x0145da177c7d58f42abd28efaf37a6b9bcb097c9e12f5df9ddc6b9c00a3b461fdf79e64f56', '\x0169900dad3cbc632604ea38b5f37b1f3999c505855b74e65e2b1d597592', '\x0138c54c7d69f18b2d61bbe97fbfdae3408f54708515fd6fcd347506f38bb11db0ce30a135', 1797913862952315000, NULL, '\x1de6c913079f0c6a', '\x011ead910cf4c1a5deaa47614a773cbbe35e817959c62b87e760d78341db942ebe248e10c60a8f65dde25ecda926a1a588d9c8f1ba811f8a3d62f2fcb1', '\xe0178d7e04ebc7c5635348dcd62c1d5d', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x608352816c8ea37eb1bc45a3b18eca4b', '\x08e42962c70947ab40132814066569292d5f61829e1f8ebd625bf5cf1816bfdc', '\x01db331b0742bc660b23f03ae4ef58e011aa3720c81d055ecf0b4ba34edcd07a877aa33a6a', '\x010963932b6149f44da8de89ba6bf4695b666643b623bbe2ee429d37c0bf', '\x01ab0cfdf3ead7502a0da0afe8e9c665a700c93da18f01196b7bc715a783a075f8f15348c9', 1797913862304373000, 1797913862523101864, '\xb425ab2a22aeeba0', '\x01a8e05a261843e476506551d3720dc6cde58407b3c9de2b462e0a709653e1b0262f3affa0fde2f710d396c1efd2be8e402aca1868ef3dc0eda76bec29', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x2f36e069c0e02ef78c7cd04959e1e9a8', '\xb6c3b1706e82b95813367517f8aaf5bc78077cfa85ea0b0e4e9afca962c655b0', '\x014bf4d3fbc533552d56a21c242559db7f4741a8c71adf2b28d0ca17fed836fe7923842343', '\x01d3b301532763a0a0b57eb9f0a73d73dbba08c0c18fa373fcbb34c04c5d', '\x01878915756a0dd664882f9732c815ae1493c3567453bbb4d36d06d653a48fe73de54f5b4d', 1797913862329838000, NULL, '\xb425ab2a22aeeba0', '\x01d95c754dc570554f32e04121b0fdbec7e413bfa8d8b4f9ef58d82293d5a2bc9d7966eb9c99461b591d14277356806f3063b41a070280d65555079623', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x5360164b11cb23fa55ee6211f4518040', '\x62ee634cc08f84c3b4d2e74ad08b9175aae9c7420eecc408cd37b084ac41143b', '\x0176936074f0bda1e5d9bc404ea68edb8b1389bf50f9ab20d0cb381dbc06d339b58ad5c434', '\x01fd2d0d503732e8defbcf7d2fd50bc0f45fffeab8120af7c831ae07737c', '\x01b680dcfca721473e497fd175c376d36df835e83e8e97778a561686ef2081a2ba203b6bcd', 1797913862352172000, NULL, '\xb425ab2a22aeeba0', '\x0190ff47ecc951eed84384cf53e3826441479614254bcf645b54b04badee3bf1d5b72888e7763428964bb41151f783b9185ad0b94b8a81cf25379fc66c', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x7d495267f7ff611c71198b6a273ad175', '\x63364318da92384b4d80302b859ba94182c503719aa2cfd7b296a7318851caf1', '\x018169528e388bc06642a17904df894904f1e889e36004e9c37ca7a809154d59607185cf2d', '\x01cd5ba2a83b95a83cc4db1513ab02dd8ad4debef8ba97f78cc265f3ac09', '\x01df2745c66c47cb5290fb4bafe0a85b5f9423ff6324e420f0db3dde644bf4b5a2f257e641', 1797913862379681000, NULL, '\xb425ab2a22aeeba0', '\x0188c9cdc47e46443eeb3a3fb25ef3b94a31b7f5de160a85d11f7165812caece441e1a419e14e00784e145a6e6815db87044371944dcf0561d71353253', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x82b3a41afd68c96abbcf6d742fe7fe2e', '\x2bf39506fff40cf984b0297d323819876453ad60a57f8e7be15f2f7d765c9195', '\x0178d0848a85e288f649a2f9d5964acfffabdd2d4339d30e66336df5c63a55dafc2ef49814', '\x01faeaad1b024523165dfaa79f4facaacd39aae884f2e6c99c7c7ae9318f', '\x015ab7cc4a21bc9a89071621811c7cbf4bf31b6b9077f027a6290b01b1eea9f7da2253f142', 1797913862396878000, NULL, '\xb425ab2a22aeeba0', '\x010157b3db2fda1c0bd53e68e3258aa167a8f91ec380521d88ef984d0e99a4b5e8ce68ef97e6eac3465b8e43e791829b609f1e3c773e2fbdf106a999f2', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xb9183c568cf3dad7da87ecbbb7616be8', '\xddf22f1f4612e94fe1135709823e6f6018e0654301a5a3b24bfc659873845bb9', '\x0148d936d397810955ca8cd6b62428def8df6a870874d22779ada39497ce1b79dfa24f1696', '\x012cc903492edcbc0ab0f79aaaa10fe142d9c7fac0733a8497e9093a6967', '\x0190ed6a49b2c175f223128d4b54298ce8257952822c5d740dfe295bcd94f8965953f55732', 1797913862420877000, NULL, '\xb425ab2a22aeeba0', '\x017adc97b9e258b86e8b987aec66b614f2c896394428d7df3fa1a622388e47a48a4ac6ad29cb596f81f75fd33137398ce9ede7760cda9e2a728d52ef04', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x2b6396f406cefcea6204aa8d5bee53fa', '\x3c65a00e1a1ca781a9aef2a8df5d047959b4907b135c029ea2f6774d3b29cc33', '\x0107b0e45884a27e40be6e985c753958b9dd6e455eb3a09d39b6b86860764256b2bbf07425', '\x0138e1fa17e2db6ab359bb0973affcbc5aa5a44a9dc248b54595a6293e6e', '\x01714b1163fbe543ec084f675e3f3152816122ce619d2161f9942f12fa5ea95c5f5553cb01', 1797913862443815000, NULL, '\xb425ab2a22aeeba0', '\x01db67e52496ec95c1bcac2578ca3175067dc9c4c390963ca64ce39b443d2c4639a6d7b1102e39b12ef8a7ca5b07ca0bfe086999a39112ada972b4a2d4', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\xd3f3b83c9e3f366b183d86a46be44ee6', '\xdef4d3991a1558299b6a9ba48a70d4ca3e53855cddd4421097844b3a94785c33', '\x01406c3dd24479eeab96cff7a8fcfeefb940fb1c37b1a51f07205c06119a3a0d7a27e9007f', '\x01294107081916af5d96b46a89d1576ba418b43c793cbd7734bbd4bdf97f', '\x01d656007aafd99d99e12d90e8d505735d7d9c13c3b1b217bd85b3f15ea84a96c71dbf9630', 1797913862468289000, NULL, '\xb425ab2a22aeeba0', '\x01778229295cff4f59a14034c1783de23732f649eea9cdbafc0dabeba44d1f42f945a7b07ee72a31d4d9ac7889e44bbe53ce52dc08c7944e9b0e977095', '\x1c8a10bc818723f1fc2a314a13127c6e', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x568b147b3b382793b02a96252e483f6b', '\x749e3186e9b36de1931066567075c65c2211c93eb111d4d60b83c0d57dfc946d', '\x01618a67e13b88f9ddb7620528d3981033917592aaa796e5468c019735b46407a84adf671e', '\x01a62deca96d8b2cc476121ca265fe9f333990055bac2244f45ae721e431', '\x01245c98bc03f8989507a867601818b68140431cd16fb1a246444f55f691231229bc915f6e', 1797913878057422000, NULL, '\xb425ab2a22aeeba0', '\x01f37c0dfc3e35643074ac0c33e68a8d4311ad032e6162ff9faa97f69ba2e80d41e930ee8e2946dd465e156ae5e739b3abf1219744d626f2818f408f90', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd60192c9f2bcc2d7e163497abfda2ac8', '\x54940f39bc954899848ae779992c07fb', '\xafb9c0937668a7d1ba43061fc9b95d11efe80378ae37ade2e1b5d6f77e76a0dd', '\x01567f30da2b55652f2bae01835135836ea8e0aff0435519016e42985a7215fe6c6fff4f45', '\x01dfb29a164282fa2c4874fdd27f56c50b713660b89a03b2c3c190049e83', '\x01f204a8cac335c4dc27c6915f054e1adcc9ababe49add400921db46e9b37e78e03d72f60d', 1797913878083589000, NULL, '\xb425ab2a22aeeba0', '\x01e4b7b2d29f742e0a9043a82ae94e700f8b4a6a2290ed3063ec850f9b1d0ede35dcaf79ee51a52a30728d2f8faff17ae6c272b70fec96da6352c027b7', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\x5d3318b7186b4ccfa307c2c961b5585d', '\x9f12038aa506432abf03b85b2ac0d6ac5e840b3035d39821d96f8ad898fe00a1', '\x01e1c3093060f7c42f4acf21cfb4b2d00a1c25325734a83f7214371c84f5e0ddb92e088a60', '\x01ad885a3035d25696ba7b31e08c66d90a77b41791a0e8157a27d98a948d', '\x01b3a3c57851113a9785401ece5b43d0e2876a485313501f81804fd1c177b8b402e8594e53', 1797913878103173000, NULL, '\x1de6c913079f0c6a', '\x01cfae3f884ac211cd0bc12a157d24a1590449be82af45195da48163442473e7ab063584805941aacc7852b945e4da84ba4cdf988af6f7987ea3e38e4c', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb808ffd7008bbd4b59a5bbadb9e34d73', '\xa63a2b96610ecb21ea32c7277a0b6737', '\x3719d1ac4b1b5db4b93436493756a39604270b7249e4b21b6ab93093124ebe9d', '\x0181273f1158a488beb5f479a8a044d985f0b23b21914ab2ae1d75354e8da9413a61700a0a', '\x013f7b77116eb798ffe7152201dba04540414465c7f1019e28353f463cef', '\x017e618a4c983204899388d155efa658a1df20dc3f65c0d0738914e86251ecef3a932fa6b0', 1797913878121539000, NULL, '\x1de6c913079f0c6a', '\x011fd836d45d1b7293e994e3bebcdf81a2f7beaf10eac03df3c0b461ba034b9ae79709e0c7d4e2ab300f93c90a424d35f46b47df804f5839ac4ca06792', NULL, NULL, NULL, 56);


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


