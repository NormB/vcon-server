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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-23T11:31:44.330271Z', 'cli', 'tenant_create', '\xefe343091cd19c7e1ea5ed89fb36c7e94b0887d7ce72810ff3c78f6ddb3a2f25', '\x019c08e1b36aa87fe6f55dcc68d6e8b5c59d5292b85e7077bbed9ba6304f855d313e8ac10896be270f356bba1cf620832106d14ba083c480428b9ad7f6', NULL, 201, 1, false, '\x351d7dfe7d820459', 0, '\x5fe58c80c7e0bdde9f1a7e400dc1f8e9dda3dfbd14e741e2fcdae941776c6427', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-23T11:31:46.15564Z', 'cli', 'key_create', '\x45143278a4b9a2813c28f11d7ffb66cb00563d006d24b6860581dca194edc441', '\x01b0aeb0fa5cf74f80fc626e3159f68c91a3051f2931553fa2b987cafad8ecc2726bbeb9d2cd0a9b50e0ff9690', NULL, 201, 1, false, '\x351d7dfe7d820459', 1, '\x2e22646cb7fae96be86a3561c7fd1d80df166afa941182a3a17cb1f0a45b8f5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-23T11:31:48.187006Z', 'cli', 'key_create', '\xe996de5cf6a30173a4052daacc2ad6535a46a6193d8b417d01b6f4fde20c1958', '\x017c2500bdb77bc589f0b4c04eb89b9aee2c546280f2b72ab8cb1d1a52d0e11dc9614598bea8be857266859ae4', NULL, 201, 1, false, '\x351d7dfe7d820459', 2, '\x1912a2fb1a810fda2d98855f4f909d961189d5165be971f327058cc953f55420', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-23T11:31:50.055338Z', 'cli', 'tenant_create', '\x80ec44f84e3a72d4956838113e02cfafbd58924b62bdf09349b33a38316d8058', '\x0123a836074707734e189ef45a5a9874b22d713c563572ca518591bee0cd95a8d5b375d683ea8e9ac783de5dbc5721588812d54dc68a1459f845a32ce5', NULL, 201, 1, false, '\x351d7dfe7d820459', 3, '\x464de3caa15ef1c28c960492af960312529946231ffc3beba6c10c21b0d059d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-23T11:31:51.796485Z', 'cli', 'key_create', '\xafd585222c70e0f3eb112e618c2f341ed060cafde866c29371152c4c6d59e1bd', '\x01fb9129118e0b67d2eed8000268c7b08f405d1173c848043e148bb8e9a3887d1d7ee92c3f0950d852d8acef7c', NULL, 201, 1, false, '\x351d7dfe7d820459', 4, '\x465b710cc426dc75f1cb2759944ce2ff017dcba50b6fe19eaf697396a4187731', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-23T11:31:53.654305Z', 'cli', 'key_create', '\x0a1174f64b4f383831754809ffecb343bf381f5356ce3db3623934fc042cab29', '\x01ecac3cf566dc2ae4d9b58ee95bbbe3c1889a7d451ab9c9ba937f8f09e50fb383fe3f977ebadbadd0220a2020', NULL, 201, 1, false, '\x351d7dfe7d820459', 5, '\x4516859a22349c8c27d8170ae2361042870e3a13b9813b59caaeb1ef8ca180c7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-23T11:31:55.470933Z', 'cli', 'key_create', '\x5af0efaab88ce6e712dcf24b8f09365d43c0e4176a745c372763cd4ac8c7e06c', '\x012e877011f46d3e0c015c170b7ad3841852a1cef84177cc7bfe9e1fc5c2b69c1db2b46ec2d891e26960c96e12', NULL, 201, 1, false, '\x351d7dfe7d820459', 6, '\x29ce84e417c8ffa9d11655aa5c72831264e006865c1ff0d80bfb85cf7ee2d99e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-23T11:31:58.187204Z', 'cli', 'user_add', '\xa9eb65d000c383235c42712249e52b11e988ed09e0754662b24aaaff946d5da2', '\x01a1f25497c65ef7522a0e628a6afbf8f995c9125d148247564e7af9f42fe2f7b05ca981f7a1084d1210a174170ec4b8bc67047c8e700307ac9f311d5e', NULL, 201, 1, false, '\x351d7dfe7d820459', 7, '\xd6d7f2549116b4dbaaf522782e8450342156f2127cfa40614274a3dab748ceab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-23T11:31:59.741366Z', 'cli', 'user_add', '\xe34a219dec5647316c79de8b870099e0fbe811b01755dc780b85d7e519dda447', '\x01a95accbb606296be033e696519f203fa050a8b06fcba2c30bde5eafc6b6fb6164375b244351e55a34e6f4077ae6137517a4b2a3d7cec06e8b5d6b5e3', NULL, 201, 1, false, '\x351d7dfe7d820459', 8, '\xe3978d2713b492fcb0fccda508d6eb1668cef833231899cf715c9d09ef93f2fb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-23T11:32:01.369203Z', 'cli', 'membership_grant', '\xb5e5324b4e6ffa36b2d6438fec2bda49d0fcf614e72c4cb3041e97493270feac', '\x016f43ebef3517bbcf6000c2b9b265ab1cfd39e832a7bb7d6f41edd929500ec46fa63b19314102cca5ff4bef46495ebe28833f7b899bbe0276846571e7cf7df5665ebe62345c149aed3815dceeeb771f8f0dbcd84f0bf6e6ef248be79024b9495b1dee6e57', NULL, 200, 1, false, '\x351d7dfe7d820459', 9, '\x1483823e6b44bb17af2ac50d20f4e31eb001a23bf7c869c9f855502ccaffadfd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-23T11:32:03.996685Z', 'cli', 'membership_grant', '\xcaac9fe9fa77dc2b2691771056ef9954b9d3aee225f992fb4173344e6c5e567d', '\x01227aa049b8d805feff7c47276d6ab05c138ee96a0f42a7f65d4b94c1fe2de0f56f3138587101495d8ff33663141ed48c2034c02cf2306c91f0b88882c7f44e47db77b76b828ea13c4ab86b8f56b75a186329bb641e51a756f724a4837dcc18ad8892563cd8', NULL, 200, 1, false, '\x351d7dfe7d820459', 10, '\x90bd013a02d6b6e4ef4ded636c3b23817ebf1bed4d2af269b0ff95bea2694cb3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-23T11:32:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x351d7dfe7d820459', 11, '\xc70e6ace94561124f4da677ca6b41b21f842480d91057beb9a87083e13cde8ce', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x351d7dfe7d820459', 1, '\x01d2f35ad61501809279960b1c083776e0235bebc13a72276cf70175372bab58dfc1cb74ec907247ba7606fd8002e9669c0f47c2bc9dad23da999eaa48');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x355bea1ebbbab79f', '\xd2cb94c1efa568a59a156437e807af15', '\x0c6c3622bc18d0700e319f4eae9ac6ef2586ec0830922fecfafe4a3ced999ef4', '\x010836aa2fbb62e4510d3346504b452c2dbbf4a4e888a66ed97ca6a9532a24b532', '\x0148a59f54563e988ddbef5a6e634fc7c3b4f1e72c65887f51812da951fe9b61f729734f07d39cddf6b2c9f1', 1798025508187006000, NULL, 1805801508000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x3b9b1568c5f79d02', '\xb2133c08df3d889aa31b3c104c0fcf3c', '\xe305943db784ddb35efceed5561b551bebe2cf6eb28982344ab3fe977b6d72c1', '\x0127f942cd047759a06d2e281e3bfab7031c2c1d7fb583fe802c74a7599e0503c8', '\x01dcea4d6b9da66e8f88234536ceef6ad03188fb3648db6192669156f3c01126641c42a5bf725e740265cb5a', 1798025513654305000, NULL, 1805801513000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xfc39959455201714', NULL, '\x8bde40fe1b1ac1c4f8d17c2bb9bae3f982dea0dedd194522862157d4407cb973', '\x012083f70d70e7bdcd5b86cf0e7d6a3706207df6c883ff831e2db0ba03715b4b625a', '\x01029a846c6b9c0b2ec4843bf2c373e2dd50d08129ac244ae8966a52448f5db7', 1798025515470933000, NULL, 1805801515000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x11f4f40f9e9b24e5', '\xd2cb94c1efa568a59a156437e807af15', '\x6a3ec7b143c07586bb716a1311b00d5cb7fbbc141bdc670b41cb7ca269fb6378', '\x013743a41a6266712b3f825c3f08e4c1d7f1c688fa235551f136ca087c6831454db6e3aba010209c8c0dc43b17da65dcbd28adecb9457ae073ea', '\x01037f5bd17d5117709d454a35fe5ac2ff4599160cecbde8c9a5049207556aea6bc364d4033a2a7cbea410dad662', 1798025506155640000, NULL, 1805801506000000000, 1798025520000000000);
INSERT INTO vcon.api_key VALUES ('\x0983112967a7d542', '\xb2133c08df3d889aa31b3c104c0fcf3c', '\xb9a265c766eff27788ff0727665c61151308a354be730c1fec06a11991d08b37', '\x01a83d7aaaf9a448f3815a11db5b653cba65f2fa12f683b5884435b73e0671ee3f2fba67a0073fb7279b98bc3b6d46dfcd4fa31cd52443e66510', '\x014e5af9d7880da6f5a9a0125ff47ceff9263de479fa59bcd832bdbf4e0126374c4f214181dc90118ac2ca54dda6', 1798025511796485000, NULL, 1805801511000000000, 1798025520000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 2, '2026-12-23T11:31:46.163397Z', 'cli', 'key_create', '\x88b55a4d3fd9f92fa762b4c7c6e6c5b2233469f44ef063127892aae6fd9e622d', '\x01c7ec5f9369e8403506e4d7ee2bacc12488ad94f1d42f45a9e81bd439d9a1e0b758cb9f6289405b1c74339a54', NULL, 201, 1, false, '\x55fe91c5751a0684', 0, '\xf75d9894329366add9aa3c0f1b5da6d2322166424dc109a40fde54cb2e5c50cb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 4, '2026-12-23T11:31:48.198934Z', 'cli', 'key_create', '\x35e67ccc4441331817609a53112388e9c0647d44d61fe0ff239807e112033f87', '\x012a20214668743de54b74fac6e018f4ee28c592d072353567151e971cc11b025b77d1b808904aa01b0841d273', NULL, 201, 1, false, '\x55fe91c5751a0684', 1, '\x4a6842924c234206740ceaf517fdbd93909b0865a9528653858db3b5033b88b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 6, '2026-12-23T11:31:51.803683Z', 'cli', 'key_create', '\xa86e702a308b749035949ebf3c2da9243dcabbd5321b676ef04190dde5770318', '\x0159e886030937b5cb96fa565b524d7f466752f6d0af839f2c5de0669439f0c7d643ac30d2732df1c8b09d6837', NULL, 201, 1, false, '\x788e8dd7444e3aab', 0, '\xabe21be4492143c929824033c33b7a40223964d567cad4350522eb6641a61b72', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 8, '2026-12-23T11:31:53.666185Z', 'cli', 'key_create', '\x670f565609221ef44b73464ff0cd1ab6713c7f4daba4f421f44f1067d9ca1a71', '\x011791fa49814c1a0e59dcae43d39ca9f65e9e2c378aacec031d8112d7310483a8da54a69e8b47e464f323404f', NULL, 201, 1, false, '\x788e8dd7444e3aab', 1, '\x5b4a3badba3be7ad969264ed37dfb1513990e39f0e30b20e37b23efea007b525', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 10, '2026-12-23T11:32:01.377052Z', 'cli', 'membership_grant', '\xba2301946d6de343808f97cd9f44db27eb88f9424a8e3abe76edb5ccb1b8b775', '\x01df8c308c1492580538488e8231a890d2715d7e01ffd0a11a76cf61bdfe02d1d13797ed83c9816623c54b32f12916ccebe0dacda6dd3c9ddbabdcef0eccb5aa600420c7e74a9a00879423cd3d403d566ce6d92ba8f3b9dc7b4dce711d9c01fe5b58607e18', NULL, 200, 1, false, '\x55fe91c5751a0684', 2, '\xcebdbebbd1b7efa4c1867a518688872b194553ee0ce801d8d494cf6f0ce6b986', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 12, '2026-12-23T11:32:04.003699Z', 'cli', 'membership_grant', '\xdd29e941ddbfbc9ed5b5e15853f0835eaac03e7d9ff8f026762c9f1ef5e44e8a', '\x0115d82b5f7a0f56b59daabe7d1df33dd2f1ba1446c7414a035746c20bbda0750a8682ef18644cb05d67f51a6fe5bd8bfa11492c9c8d7fa89bd83dae24c196c3ee2ffe7c974043a43458e1afeab9369e841b8903cb6e4b9446961cd4471bcd089434216fdd27', NULL, 200, 1, false, '\x788e8dd7444e3aab', 2, '\xda2745e71d6d39acb593db4e3c4cd06d6d0e4474c059fe32b03e55a966f55cfa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 14, '2026-12-23T11:32:06.091845Z', '11f4f40f9e9b24e5', 'create', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x01989f7291d0cf2a278a1bce4fc2a55f54a82c635384cf88f619f0f9c21b411f07e4eba3ca745a55c54a4b209a2617465502787282b413443a60333914efaafdbd', '58f6d31bf0c8d1d397a024be198dc8e7', 201, 1, false, '\x55fe91c5751a0684', 3, '\xb8b9db067b39a0a4aa722c0556a4aa898474320fd07350c23c667a04c4934066', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 16, '2026-12-23T11:32:06.106779Z', '11f4f40f9e9b24e5', 'create', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x011e16e8e9cb5b64d5bc990be535fedeef66be1eb031024dabbdf911854ab8094a41a29cbf4c1cc09933f5061ce16a6470fd1c718d47a447fc91f287b7297609f6', 'ec5f66dd732e659910e04b60f2ae88d7', 201, 1, false, '\x55fe91c5751a0684', 4, '\x31d62ec42ea84e1ebfeca6735d45a3ad9bb559ab00b780655843000f259378e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 18, '2026-12-23T11:32:06.119953Z', '11f4f40f9e9b24e5', 'create', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x01867a1e6655e96f66ca00a165942c30dc9198468edcc524b0229f735ee92dc016fdbbefca6e3d4184539bc911139529997f01b6dfc8412676e473ba15f73301e7', '9bc045784dcfcfec8bf6e2a6d309bf12', 201, 1, false, '\x55fe91c5751a0684', 5, '\xf876a44215f12bee097c59012ce22a4c0b6ee27dd388c3564fea0555c7e9205a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 20, '2026-12-23T11:32:06.134571Z', '11f4f40f9e9b24e5', 'create', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x010ce6b231f65d1ccd770713313b0ea953470daf25d2deab043e54178c9cc788d613181da3f9fd230d27c5d767216b90476b2a31221ddb15c359a200145ec90c51', 'd74b3815b342617f11c899be7452ed87', 201, 1, false, '\x55fe91c5751a0684', 6, '\x54e1f462ab5a4b5a775a1555bf8952b4539739d800d518e087ea5b279563c532', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 22, '2026-12-23T11:32:06.146514Z', '11f4f40f9e9b24e5', 'create', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x01e7bd074854de17a87854fe41a301c023d02ebcce9a2c31a11f67d0b2446d2dd22d79135dd888f6b2d213a711c0bb18a26d15400bfd24f1415e74141305bd0eab', 'ec009f41a4372d4dea270c86e418a535', 201, 1, false, '\x55fe91c5751a0684', 7, '\xb72b725639f2f4627f7ab13a11cc7582fc5e086f47181de131b10a0bbf72d111', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 24, '2026-12-23T11:32:06.159139Z', '11f4f40f9e9b24e5', 'create', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x0108ae460eb4ee61e2aca8ed78daa2e6073aebdc91f281ac9cdc00f7611f72b467a81651ea8559394d84dc75548ac052466d04b8820dfe6e53f45dd945ee4d0dfb', '04d1a56998053962ced6a3124a7536b4', 201, 1, false, '\x55fe91c5751a0684', 8, '\x06c864ba3c2dd52450baa9fa62102c16393691c416d9caf66a42c401ed38281b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 26, '2026-12-23T11:32:06.17272Z', '11f4f40f9e9b24e5', 'create', '\xed45679a865746c739c9c2dfb544fee306745410c577a29169099f8953e5b1f0', '\x01218c619b98cd2ecd04d0926367154d61f281c0587909b334b1e71648f0a06f97f2208ae226ca00bcdb4ebf887a6c5f952e153ac920e3ef75849c555ee527a265', 'bd37130c7cf08b02d6fd7a0b768c2903', 201, 1, false, '\x55fe91c5751a0684', 9, '\xe2c7f35e0a9f376c62d79c5717b462d27b705642cbc7e853289f3eba14938415', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 28, '2026-12-23T11:32:06.185041Z', '11f4f40f9e9b24e5', 'create', '\xec7519d382218b1c8fd409e64f2a725bb56be9f5a74c2882437c390447b14369', '\x0145af2b3e0816171da79b65d62fb58ad56e520c894e7e096da4a245912a5be6666d08c525431fbe09529ad277db5122fc6b65bc7f978ccf97cfa18956459065c5', '11a97a2714652d85baa8f5a3171a5398', 201, 1, false, '\x55fe91c5751a0684', 10, '\x19255f626c3f35ea7ffbc7993e85bb62eb4906f44e39ba3ce4444e84b18c919d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 30, '2026-12-23T11:32:06.197126Z', '11f4f40f9e9b24e5', 'create', '\xb2fd0abace179e3bfc6f8dc54709e13b44a19124741b7856f07dff919cff2778', '\x01230da648b1aadabcaea88a051fff4d1f5e70b65bd966b7182a983a8e044acaba2b79c219acb9b1511915cf825352f3db0e22608ea31f1ca799ec229258b383cb', '729f30932a279d0e069a7b3ea92cc9e6', 201, 1, false, '\x55fe91c5751a0684', 11, '\x148c843f5a4b7cf37195239f4553872b7b7c3b72603d0af90222fcc9f5e9e25c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 32, '2026-12-23T11:32:06.209212Z', '11f4f40f9e9b24e5', 'create', '\x1670cd03744b7cbee0448dd998f7c4b606ac1158a1822d3e4a0c98bd5c0a093e', '\x01fc7fc9c96c110cca8be54afdfe97abc909fe724b6519123f9564d4e0855c71ff7af7e9d1681acb0b6e76512c23864ff09d8bbb8c17578f781d48db5bfb042295', '49fd0a53e2a4a2928499a68f0294927d', 201, 1, false, '\x55fe91c5751a0684', 12, '\x5a5e59118ae9c4dbefa1cab0c5136e36e954c3b2269d75ccb09d3b14f5aedd2c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 34, '2026-12-23T11:32:06.221994Z', '11f4f40f9e9b24e5', 'replace', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x015c095221ed5621b245e2d49f9a2341e2f9acfdd8f2968c94c5fc68e7b4c1c792af4167738afc644529689b4f3b74f464315b10ec94b4afc6fdc315f1da0d90c0', '62c010af7f76a1f66353deb257037a15', 200, 1, false, '\x55fe91c5751a0684', 13, '\xb60cba8ddba3e028fce58f96e920783f3fee229804210c52f556126e6b46ebf7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 36, '2026-12-23T11:32:06.235322Z', '11f4f40f9e9b24e5', 'replace', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x01310223e4fb94c6cbb62d1ac5b7f4486d6e152707d84df765e668a40ba73eb18bfad60c50ae8fb29d2ecefdf5646c16f44e231ae5a1d4677105dbd218939d5a26', '1de93a3ca480e2107b23d3ff0a85b1f3', 200, 1, false, '\x55fe91c5751a0684', 14, '\x3dbac2cfa29054a645b0cc58e0806a6209219a84786d6c8c9add2b2ac70b2913', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 38, '2026-12-23T11:32:06.243607Z', '11f4f40f9e9b24e5', 'delete', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x013b79eef665377892583ff1992153b73ee64a7728df4e10c8954727c152d8d20cf80658c41e909062cca83c37c8ac39ef70d808b9137bbfeba255e95c9a5d9406', NULL, 204, 1, false, '\x55fe91c5751a0684', 15, '\x790e0399f5a464da600a29b2013ae8d61039f875d09156827f8e962501d6aa3f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 40, '2026-12-23T11:32:06.252347Z', '11f4f40f9e9b24e5', 'delete', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x0140e3485b81c65c1cd5373a18568aef317aa13b6ec00159d746c4cc7c6e8734f9ad9a741b0bcf767d262d27e86b62e59540cb9ebef1cefd32622327657adfe034', NULL, 204, 1, false, '\x55fe91c5751a0684', 16, '\x8e0fdf5a2ac6ed57433518a27283aa8314baee27b891e1226e27b6f3fbf49096', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 42, '2026-12-23T11:32:06.259915Z', '11f4f40f9e9b24e5', 'hold', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x018084253cdea5eba2d5604c30493b2e689d64e835d6b6a64ce82c48b24ade5610a880e91d5c3c75db835862be97ef71b41ac980626cf13b5e27c20f87cbcea59c', NULL, 204, 1, false, '\x55fe91c5751a0684', 17, '\x8bf94c5da6b1b08b6da2a7a31ff513c87b82335378488e8afb4938b58a4ca71d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 44, '2026-12-23T11:32:06.266218Z', '11f4f40f9e9b24e5', 'delete', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x01d0d695487c71ddc4f3364768c877f04a9d2a55b5a496c6fa96c11fcc19404847f699594f581e422bf22cbebf2a3d90d3d48dc4f4514962eca3941db46e5364e3', NULL, 204, 1, false, '\x55fe91c5751a0684', 18, '\x1a826f34119e0b5b5ac845b9b92cca53b834cd24876f1e9db2a467d0d8294708', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 46, '2026-12-23T11:32:06.27456Z', '11f4f40f9e9b24e5', 'hold', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x01c1e3760d774c1a831eb19bf5aef8de1342625a0c67893daa3950e13e386eca3cdd7ab629a23e6cb5c818f6abeb2c1243cb2c8a39cd6ccbbb9c9d2be79166a767', NULL, 204, 1, false, '\x55fe91c5751a0684', 19, '\x36b2254a4a7193047d2a3193f9d287e0caa46d82a4ecd9de2b6e0ade4fff4687', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 48, '2026-12-23T11:32:06.286999Z', '0983112967a7d542', 'create', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x011f15639e9caaae505bf015d251470c6dcf3e480edee2ed636f0070984bae9e8e5566fa99f250d072cf0dff21431bba40b23f524b2c62601e23b1c55160e64e4d', 'd5a277202943e36bab6c9a0945863990', 201, 1, false, '\x788e8dd7444e3aab', 3, '\xc980e532472d5230249440b0439b5155118f39b84d47d70e70760424e7833269', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 50, '2026-12-23T11:32:06.301534Z', '0983112967a7d542', 'create', '\x351f91049ede503376fd111b947baae27740685513673df8a79e514ba71cb9b7', '\x0124dbb5cb4ff8296889194d5cd1fbbd2f04edd614957326425fa82257a6c95e2047161471878f5560e84f4c959faa4d5c2e0c7b53ec4a0d782f1b15fede5c60eb', '5d2a3b40ac251877c75a68d3e49c8cb6', 201, 1, false, '\x788e8dd7444e3aab', 4, '\x39329f39fe435a4b659ea970bd4c3b1fa916800b4354f8353e0ec222452bd9cd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 52, '2026-12-23T11:32:06.318656Z', '0983112967a7d542', 'create', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x01821c7de39abe31ade54a56726e270a4e6bddd4d60472ba4dae0578e738728d89e2e739ebb4efa2b72edf5ad338546ef10df79b9a7d64223060a9bdc7726b6cca', '982f01610c789a681b7814b589c30668', 201, 1, false, '\x788e8dd7444e3aab', 5, '\x73f3de15f06cfc7f998939c3b10f97ade2b07def4bb36cbbd98efcc8398f86f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 54, '2026-12-23T11:32:06.332099Z', '0983112967a7d542', 'create', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x01a6514553b354b5c58a05dab121e63b1028dead90bbea6d6a8de243bfb5dea2910a9265ce04616a9db52af4e06d64fbd10ec47233df0eb490a5e6aa84ed1ca78d', '6fe3b6a2712a2940d8907609331c928d', 201, 1, false, '\x788e8dd7444e3aab', 6, '\x59314eecc842b9715807f27abed0313d298b4cc0179fbc42b761db935ef091b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 56, '2026-12-23T11:32:06.344946Z', '0983112967a7d542', 'create', '\x4946bab526a296773764b90e2cff055bcc969f86ee942cdd07f9cbac6c27f995', '\x01401ec24866f5943cd7dfe702c95729aa69cc771968f8190a2e23e4f7499157f254c5a2bb6fb6fcf11e2711ffd21f27d738e069ff9d7e66119bcb7bba8702267a', '1a01d75b6cb8fdb51605d1cb3414e594', 201, 1, false, '\x788e8dd7444e3aab', 7, '\xa67760c1b29ce80e64091a56a42a613e1a17f7a130471b3d5ff41984cb2261da', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 58, '2026-12-23T11:32:06.35678Z', '0983112967a7d542', 'create', '\x5bd08ae72c0f18c056a67fa797741eb65589ef0780bce36fe504963919393a12', '\x01b3f9fd09155f350c9a640b4ad297ad953598db212f52973cd99fbeecafae2ffb20cea41e35de19b70a9b6eff5b7b43cdeee7e34b5d08296f7ad0caf197fe9275', 'b4069fe3bd4484ce485bc4d1efaf713b', 201, 1, false, '\x788e8dd7444e3aab', 8, '\x3cf3596cf275be3306472a5a7025c65badbbc79a79318b55c8f99ef5320f30c8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 60, '2026-12-23T11:32:06.369638Z', '0983112967a7d542', 'create', '\x2649b7c492972fece5dcfec3b7ee087ebaa1a25dff02d7c2a13c039954fd29c4', '\x01ab5fb7de3dbf4fc8318b008c37e69ffaced42d23c753e8a8f8a0811f209cccd48962ad89750aec3ee03460d3c6960442d38ff0a914d976a8eb2f2ac6436b0229', 'b3298117e31c841f050675d568a9cb11', 201, 1, false, '\x788e8dd7444e3aab', 9, '\xd1868321384620046f3006591df21e7653fe6bd020b111fd0ca07d48d2c119c4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 62, '2026-12-23T11:32:06.39031Z', '0983112967a7d542', 'create', '\x45104b5c96cbaa8de7e5eb7917353da20bf1f2af35cdc49d7a1ae408d6d65159', '\x01584ac7078776d07659cfec07288331abfc265d0def8af76d420d707837499897901fda5c035df407eedd50c44bbc11c7651821090bf2adbe655a4d98b7662f17', '70c20cd6cea18bb4ecc0715604115bb2', 201, 1, false, '\x788e8dd7444e3aab', 10, '\xad4798d3c777d19bdf76d330d1e3fa3ba3ceeced8fc35be272b5b35c8ca7453c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 64, '2026-12-23T11:32:06.404138Z', '0983112967a7d542', 'create', '\x4a5d78aed90b36f7d4451e86557dc34373e6037a053d096b9b3f7007751e0867', '\x015d38a89bae1e582dc11e205bb2ee531507607cbe2537dfea579932730f59adcaa4e8f2bbf0f0a9085691786b6cd91b20f2c1ea07fbbf3b4c9d7877e85770e6d6', '63571e446c02320ab08e4352f9fe3980', 201, 1, false, '\x788e8dd7444e3aab', 11, '\xbd03656920b91889b4cd261e109ce9c9b2a20cac8ffedbba146b0a7c2634fb75', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 66, '2026-12-23T11:32:06.41691Z', '0983112967a7d542', 'create', '\xdeab353f27a21c098581f4bd24c2e7dc4545470c24ba35d67aa653b2f3775821', '\x01bf08d1551e3dd43039d0ffd887b7c6fe38e0fa5efc34d581429d851ec1b7c765ac0253a3a1c37da043ba145a65ab8bd11bbfcfee513783e5d856b314f9065452', 'e79cdf277d4250fa0263366b5841593e', 201, 1, false, '\x788e8dd7444e3aab', 12, '\x1c77aa6a2d408dc8d8cc7ae2bbe20a6d8f44f8342a9f87181a1f479baff8c6e0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 68, '2026-12-23T11:32:06.430682Z', '0983112967a7d542', 'replace', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x0132d7333b7fa147f3e2a4e2523a8b4bef2abe2891aee62a6d15bb8984cc6bbdb880110323f3557fe897403d7a59d4eb8d1ec90cde0b4cf5527142797d1e5c285a', '798fa6e556f0d2600ea879aaf0c9be4a', 200, 1, false, '\x788e8dd7444e3aab', 13, '\xeb294ad906b31b2a8533a20c39476f2188a9b68b7f10eae68a16325292a98bc0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 70, '2026-12-23T11:32:06.439609Z', '0983112967a7d542', 'delete', '\x351f91049ede503376fd111b947baae27740685513673df8a79e514ba71cb9b7', '\x01419423c5cbee1d2ec5bcfc41705cf5f93a4dce5517df885b815933234ad9b34b2064646d472820cfd658dadfd5bf4dbda12a3fc7af7c264891c4a53ff29f53e4', NULL, 204, 1, false, '\x788e8dd7444e3aab', 14, '\x818d77881008a7f9dd781f1ebcb9f073796b40a0a5bf28f7e4aadac0a0f6362f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 72, '2026-12-23T11:32:06.4418Z', '0983112967a7d542', 'purge', '\x351f91049ede503376fd111b947baae27740685513673df8a79e514ba71cb9b7', '\x0177c9f4bafa935e0d0db24801198da7ac0a33fbccfa9b156b25ca4e272d5fb2a9fedbfd91e29cf512b95f0a35aaa7b20ab6c88ef32d583470d5eee6d40bacc81d', '5d2a3b40ac251877c75a68d3e49c8cb6', 200, 1, false, '\x788e8dd7444e3aab', 15, '\x4399bebe335e52181289f0dffff1132d91ddd9df54ddc2f0c0196f75a44648f2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 74, '2026-12-23T11:32:06.467752Z', '0983112967a7d542', 'hold', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x015a6012b920a61f62593c001f93f063703522b76fc00b19138aff2044b6ece4e156bd2a3f54109a51b2a724bd2ee7b27f04d483703237186e73213547fbd034b2', NULL, 204, 1, false, '\x788e8dd7444e3aab', 16, '\xafd29adf2ae0393d460c328f26b946c86d7a27056dc77c42fe9e4c5e03213d14', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 76, '2026-12-23T11:32:06.475672Z', '0983112967a7d542', 'delete', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x01e46703ddfa4a2fba7773b585b122e2cf40f3165a702fddd11fe71694ae42378945c6a6650cbb51d19d70c6853bc55291c3b697ff146c539d712893e8a1d1630a', NULL, 204, 1, false, '\x788e8dd7444e3aab', 17, '\xbc3e08b68648718dce94acf8479c355f16fc65d6b0bd874438e9ebf0ac706748', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 78, '2026-12-23T11:32:06.485367Z', '0983112967a7d542', 'hold', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x017217022a4c45da0053f3cb060df3c6cb2eb87b9fa4aa2f380d3c0ff0cd9ce8d7afb3d24e6038f31dd0e60816cff84aca06896d7fdee86787c23c42c9bfdb4bad', NULL, 204, 1, false, '\x788e8dd7444e3aab', 18, '\xb4c830276908c8b5a90351e4f2cd1ab4e509ffb0c207217c35b7b61b843d6aad', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 80, '2026-12-23T11:32:06.498062Z', '0983112967a7d542', 'replace', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x01f5b76e7b1768a0a8975f5f8e06dd4430060547e467c62ced62fe08ef13ca64c6eb45fcc9d857a0bbedaa6982f5b6fcd6593ef2e78c28a9b32094633d14516630', 'cc4438567a658c023ee678fedcee1709', 200, 1, false, '\x788e8dd7444e3aab', 19, '\x210081260ea71d159eef25c7d388bcc2ab77484d41c596744d7068f2e41eba86', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 82, '2026-12-23T11:32:08.603748Z', 'sweep', 'purge', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x019f3d9222ab5d1eb7ac40eac096fa94d5327228f100e936096d9a7e34605d57408f4b3c11c44f6bb3e9a7c44f14675419a9ba7df98ec83e623397edd0bfb51368', 'd5a277202943e36bab6c9a0945863990', 200, 1, false, '\x788e8dd7444e3aab', 20, '\xb56479b023742442d3c5cfcc02ebbe0445f7959941822a9e4fd1b0ef97dd86f3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 84, '2026-12-23T11:32:08.954431Z', '11f4f40f9e9b24e5', 'legal_versions', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x017b080ca3009c0a455143e6d0e5ab4d359777abe9e36ceab8a24de40b0b56ca4f42102cc353f2859c96113f6fa9dd3d330e90385efbbea8c721965da91b3e4a77', NULL, 200, 1, false, '\x55fe91c5751a0684', 20, '\x86e8269e0a21dac63d5eebb8225dc8be0b233ace8af53d40c900b61fc3c1dd8f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 86, '2026-12-23T11:32:08.960931Z', '11f4f40f9e9b24e5', 'legal_read', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x018d94e5e2677b695bff21d3f9bf102554a60e649489f48e81a7996c4f6be8ef11a1f11ee40bf067e908d68d24e0d9580f65ff524d1c1c5fcddfdee608f6cbd919', '58f6d31bf0c8d1d397a024be198dc8e7', 200, 1, false, '\x55fe91c5751a0684', 21, '\x5cc5bf0260476cd7b791a6f3400b9e68a6cc1d81228135bf1340bcc69923e573', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 88, '2026-12-23T11:32:08.968757Z', '11f4f40f9e9b24e5', 'legal_read', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x01a61c5a0cffb41dfcf2096a32173acd930916c46f4a53183c0fabd6e557474c75f072161f1ef4a181ed4dc5304a71443c4a7799e49305b468580fdd86354d9321', '62c010af7f76a1f66353deb257037a15', 200, 1, false, '\x55fe91c5751a0684', 22, '\x1b9eff182a00068f92b1f501f0608fcc584b54bcb79eb6510a14785c24a845a2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 90, '2026-12-23T11:32:08.97644Z', '11f4f40f9e9b24e5', 'legal_versions', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x01ceea8e8b80f757103667d706dd9d3052e76fbb0857bcafd61afa895b7904485938aeb1e10c7b5184ff9bf8135ed1a77d2afb8443b0d26ac853acb0924fdccbc0', NULL, 200, 1, false, '\x55fe91c5751a0684', 23, '\x71f0aef3c6c2313e8e1f89d2d9b46fc7bd88c4eab68b082c38e0fd4aabd2216d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 92, '2026-12-23T11:32:08.983604Z', '11f4f40f9e9b24e5', 'legal_read', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x01b9e233910784062556791bd9f71cd116f6f740455d956a7bd0f3633d8054af9659438c391b64fb418c7d2d0251eec8c9cc9608e980ff4d9af8b08469a7662ff4', 'ec5f66dd732e659910e04b60f2ae88d7', 200, 1, false, '\x55fe91c5751a0684', 24, '\x4d713e4b70cc4eeb2b02c966d3e31f212151d5a60492649043e138a16578b7f9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 94, '2026-12-23T11:32:08.991024Z', '11f4f40f9e9b24e5', 'legal_read', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x0157cdc2165ff636818a2ae7294a28b8dcc9aca8e903b9a63b6104ee9cdaaff0fbda4b3a5ba5bbf0d081b22588865a481d5fd759603d64ff4f03ca621c31033b16', '1de93a3ca480e2107b23d3ff0a85b1f3', 200, 1, false, '\x55fe91c5751a0684', 25, '\x321169c4a7b7d267143c2f6a520478094d58687e0ca17353b5edb3e23f1267a8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 96, '2026-12-23T11:32:08.998768Z', '11f4f40f9e9b24e5', 'legal_versions', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x01526ebd3fadf044f65771044429a9cd945edfb4504f31a3b29df2488780aaad6e9413784193d6621b47ab82de82dd48057e869adbeaf573186843505da19d87ba', NULL, 200, 1, false, '\x55fe91c5751a0684', 26, '\x41b8f35461005b83f58b2562ce73e3b9e0176068fbe226c1f135475b903d9409', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 98, '2026-12-23T11:32:09.004716Z', '11f4f40f9e9b24e5', 'legal_read', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x0109fa0f20a67801d76416c764786a4d5a17fa6dc0f75d12016b69ec2845f3e70dddd8f2d96cb2ec2ea2d71dcb43cf90902f61cd29bcce15ab5e7d8c6c4c33ef57', '9bc045784dcfcfec8bf6e2a6d309bf12', 200, 1, false, '\x55fe91c5751a0684', 27, '\xcc088b96aafdb9b63f3cf55f2a13aebcec07d1693e27c1c1c46bf586bfc0b484', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 100, '2026-12-23T11:32:09.013452Z', '11f4f40f9e9b24e5', 'legal_versions', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x01c85bdf84afe99d9b3f50da3664b681d1b025837c207c22535adf1362154b5d0f78d4bc65f5b98a83d6df21a6b6b677b9c18fe2a0ebc5faefa4451e3926e40472', NULL, 200, 1, false, '\x55fe91c5751a0684', 28, '\x30c361104921608c5772cad612375f37679a8acc2027f1a7865c9a2bdb35e44c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 102, '2026-12-23T11:32:09.019671Z', '11f4f40f9e9b24e5', 'legal_read', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x0197f2e34b6349aad6e068b27e45340dcd8c63940b6143ccb6b6df34318205282137c422686d151a88c41cc36c9c373d80d2853ab7e2b6c48bfb2e9d41d1406680', 'd74b3815b342617f11c899be7452ed87', 200, 1, false, '\x55fe91c5751a0684', 29, '\xd0beae51b787a1663f1f1896e2f0216d296c1289e5787aa7319a48a510f046ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 104, '2026-12-23T11:32:09.030288Z', '11f4f40f9e9b24e5', 'legal_versions', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x0163941614fe70cae9b0b6d5ecc4b160525e1c1e9f1914c2c0e971fed4cf177be8602ac11d0872dcc150743b8791b2e94061a2d439dee949008f84beb1d864fb2d', NULL, 200, 1, false, '\x55fe91c5751a0684', 30, '\x5ed34f4570008710970eb779caed49c9c4c79f0f58fca62486dc219651342a56', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 106, '2026-12-23T11:32:09.037504Z', '11f4f40f9e9b24e5', 'legal_read', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x011df8a21ff91d78fe06f128db84fb87268da2efe62c5f32349d8218d1da2bb22e02d70109e25c4862812683cf143d61c4b07e0f5d54663cd7ac078deb86797237', 'ec009f41a4372d4dea270c86e418a535', 200, 1, false, '\x55fe91c5751a0684', 31, '\x532cdfa5b14c774e4fddaf3ed7fd37f9ef4478378c1858fc252db877bdea92bc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 108, '2026-12-23T11:32:09.045714Z', '11f4f40f9e9b24e5', 'legal_versions', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x01d368ca629d562a7187a74822dfef8c419d681d27c751b1cd242d76cb4c4e4b3ed98ef31ad4859de3e958fa35a8a37fbd36d8c85820f66f9fee4b26b278bb6397', NULL, 200, 1, false, '\x55fe91c5751a0684', 32, '\x647ca76801181c7904e9b152806a295021538626c0c2c8660c421dd1e94ce5a8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 110, '2026-12-23T11:32:09.051659Z', '11f4f40f9e9b24e5', 'legal_read', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x0155903050a330bff52db04d4364e462a8ef4396d272c3735f648cf3628898d727c559b7cbcb4f0f262af499aee218b9c83c9edbf830bd4115d9ddfb51de7e0004', '04d1a56998053962ced6a3124a7536b4', 200, 1, false, '\x55fe91c5751a0684', 33, '\xc4e8a5b27a53dd913eb0d8afc559cf512d21954d400faafa91fc1e926ba3b361', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 112, '2026-12-23T11:32:09.05982Z', '11f4f40f9e9b24e5', 'legal_versions', '\xed45679a865746c739c9c2dfb544fee306745410c577a29169099f8953e5b1f0', '\x01ead2caba2566386706a4f6a4ce9de0327c4928405c63ff92910e052413a536bafdf1f2a1df645dc47b5e4c0cb0e077873ef83d9547a08c7336a0593a38a03a90', NULL, 200, 1, false, '\x55fe91c5751a0684', 34, '\x0ffe338f4843e13d3c20143133bcc36ee637c709c1a3249b80840f188e0fe4dc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 114, '2026-12-23T11:32:09.067194Z', '11f4f40f9e9b24e5', 'legal_read', '\xed45679a865746c739c9c2dfb544fee306745410c577a29169099f8953e5b1f0', '\x01ade28b8d4abf57ac888251d650ad68e544782abbd0cec7a0089105a21aa28387f62a51aaa1cf193ca63e557118a58f49ac770cec5caad711e9ed8abddab4e3c1', 'bd37130c7cf08b02d6fd7a0b768c2903', 200, 1, false, '\x55fe91c5751a0684', 35, '\x58235afa16aa38232fa6ca23df9ae678ab289e51abc7b3bdc897799f93f39ef5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 116, '2026-12-23T11:32:09.081718Z', '11f4f40f9e9b24e5', 'legal_versions', '\xec7519d382218b1c8fd409e64f2a725bb56be9f5a74c2882437c390447b14369', '\x012e7e819ef6fe82a87304aa3941116258a02935a8a2e2dfdc8bb7f7258a5b47e52ebe0df8d7f53b468f1856c22dd829352378cff75795136318be3c88d0eca290', NULL, 200, 1, false, '\x55fe91c5751a0684', 36, '\x45bd67bc8a44916ad4dc8d0b09d246d3191af168f58e44b1d26b7ba5985ada08', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 118, '2026-12-23T11:32:09.088721Z', '11f4f40f9e9b24e5', 'legal_read', '\xec7519d382218b1c8fd409e64f2a725bb56be9f5a74c2882437c390447b14369', '\x01a83bf4aaabf6f62c4d364057f6d74f15b0ff7db8f53ee21b3c226d6dd70d34bc33cc00d26f9b58f66e2d250ba8ed21cd88eb3e2598c271430441fdcc21350240', '11a97a2714652d85baa8f5a3171a5398', 200, 1, false, '\x55fe91c5751a0684', 37, '\x8ad1d09e7525036d8ba7f869a3d93b5c021e12b3504069b97f34b190db441095', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 120, '2026-12-23T11:32:09.097933Z', '11f4f40f9e9b24e5', 'legal_versions', '\xb2fd0abace179e3bfc6f8dc54709e13b44a19124741b7856f07dff919cff2778', '\x010e3d0c55f68de4f1d52d6857423bceb94ae22d04057584641fc69089e56ce519decdc5cfd638bd898815f5eb9097521485602377c630ae1c64cb3da5d905c278', NULL, 200, 1, false, '\x55fe91c5751a0684', 38, '\x5eeb6abc5a657f37785821dbdba3d6c0f7b49efebdd35abfc4b4ad415a52645e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 122, '2026-12-23T11:32:09.105384Z', '11f4f40f9e9b24e5', 'legal_read', '\xb2fd0abace179e3bfc6f8dc54709e13b44a19124741b7856f07dff919cff2778', '\x01ae4a47731f01deb24d6340d3dc60d0b1acf21775472c65f95d3ed5839262eb725632d9cf16c3b740350efe3d3bfb481fde1086940ec6a53fb79dffee783231bc', '729f30932a279d0e069a7b3ea92cc9e6', 200, 1, false, '\x55fe91c5751a0684', 39, '\x0af952854418f217d2e3aeeeb23069a42041fb28ae56dc76305b85fe8f174e4b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 124, '2026-12-23T11:32:09.114507Z', '11f4f40f9e9b24e5', 'legal_versions', '\x1670cd03744b7cbee0448dd998f7c4b606ac1158a1822d3e4a0c98bd5c0a093e', '\x0125063b019d398ab31e10a0569b17de852a3e6342c163270dbd316cc952c634cfd61042772c8da05c1a96531b85d52ecb94eb41143e40661003aba34b90cea8c9', NULL, 200, 1, false, '\x55fe91c5751a0684', 40, '\x6d9b6b6f14fe9e1d703a10050383030dea875832830120461b7a45fff40e5242', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 126, '2026-12-23T11:32:09.121698Z', '11f4f40f9e9b24e5', 'legal_read', '\x1670cd03744b7cbee0448dd998f7c4b606ac1158a1822d3e4a0c98bd5c0a093e', '\x0147c0c2dda9decf8420be7af66651f1432621419629bda9573f7e4eb76de9436336e7b1ad9cfad1bfbe96cd729a84d991612075b70effca90103231ff6e86e9f3', '49fd0a53e2a4a2928499a68f0294927d', 200, 1, false, '\x55fe91c5751a0684', 41, '\x6b2649bdfa477437ad6b53e7eb028206d3760456f58812a908512f6c8d2b83a9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 128, '2026-12-23T11:32:09.131877Z', '0983112967a7d542', 'legal_versions', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x014357e6ed7fd6bfe6a8c465c5b1b3fee0f04dc539e291ab807f275a0e5af176d7e3a5c1d5a000e6b6c10cf8f7319f3fc8d05bd57814a4a99fe0ab8a2d946b7344', NULL, 200, 1, false, '\x788e8dd7444e3aab', 21, '\x2e786452a4afaefdc93fe38659fd80cc183dc1bc0bbe3cdc936255e4194e3442', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 130, '2026-12-23T11:32:09.138979Z', '0983112967a7d542', 'legal_read', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x01d03e65a3020197d1cb243a86f2c80e01047cb5eb71a2cf07a3734571f6b7b59bb4fa2c25b1379a4764f76757ac6c0b7de93ecec339732af07b6bf229e34a8972', '798fa6e556f0d2600ea879aaf0c9be4a', 200, 1, false, '\x788e8dd7444e3aab', 22, '\x1de328caafbc9ecaca075d9aff2ed789f76c7b0ded992ea6c7cf5a1cd2a4a0cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 132, '2026-12-23T11:32:09.14782Z', '0983112967a7d542', 'legal_versions', '\x351f91049ede503376fd111b947baae27740685513673df8a79e514ba71cb9b7', '\x01b90e877d35fbef6b626e1d23cf0d342ef57ef43bebefcc28121683612611abc98ad571ed2b11dc92c05efb7e7687cd77b71e4c6060bf90845e8de46323784f85', NULL, 410, 1, false, '\x788e8dd7444e3aab', 23, '\xee49059869d6bda4dfeb724074d9fdaa911acf10d6eefe5f98ce908d217620ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 134, '2026-12-23T11:32:09.154215Z', '0983112967a7d542', 'legal_versions', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x019519cfb1e49e09bea7eb50a4655dd7bec5ae4d0d7be1013112a035f50b77ee1c9efa31aa9c8fb57652343cba3bfd54817e1f94d417d51ec3931ee3d6dee96ec8', NULL, 200, 1, false, '\x788e8dd7444e3aab', 24, '\x159d6f71b4f4cd1f284add943f32cc1959ce7d9aaf8f2ffa8dfc47334f5e2e73', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 136, '2026-12-23T11:32:09.160801Z', '0983112967a7d542', 'legal_read', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x010396018a9c9c04a3bdba19fbeb756d5d6f19bce9012faa8fd39b026a8f8cf55eb15180445415e19fc870a6fd7718c795153818095a69ec6b0a23ed472e1eb2de', '982f01610c789a681b7814b589c30668', 200, 1, false, '\x788e8dd7444e3aab', 25, '\x147367382135d6db8ffc300e567d4cc4029979cc88b7155e35cdacd7719152e9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 138, '2026-12-23T11:32:09.16945Z', '0983112967a7d542', 'legal_versions', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x0148646684e47c33ab7ce2506c47966ddf61f0416a33e0c9bc6162d2ff10db6eef1e3a569070c8783d59c789906eee5ff0cee77323e793f1b5959a72e43bcd2a0e', NULL, 200, 1, false, '\x788e8dd7444e3aab', 26, '\x1547b79acc981ac4ff82413ae951a63c249af367b1eb40ae33e71bc031ca2521', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 140, '2026-12-23T11:32:09.178119Z', '0983112967a7d542', 'legal_read', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x01c3622ccfb56b697c8b7cc67eeed0edc6ef2e102c57b35c42733566ad000ae9baff4b65eacb9b7411a98ec58f40f629911871a5672554dd21eaed6f289d680df5', '6fe3b6a2712a2940d8907609331c928d', 200, 1, false, '\x788e8dd7444e3aab', 27, '\x825d7b20e49beb13ae3b42368559d08d30780e735589eab1fe32cc4c20bd5fd0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 142, '2026-12-23T11:32:09.189571Z', '0983112967a7d542', 'legal_read', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x010b4af6b43918e993a025f73b8b8c6f63eaf764a7b4d6991f577f3f08082fc83f686c90fb816ecc0121cecc7ead25873d75c681be9183b3df844e2fc6e28d30c4', 'cc4438567a658c023ee678fedcee1709', 200, 1, false, '\x788e8dd7444e3aab', 28, '\x7a49e257f6a175a3a02cdd543b6c84c46426084717d29324da4a17405d8b80d7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 144, '2026-12-23T11:32:09.198213Z', '0983112967a7d542', 'legal_versions', '\x4946bab526a296773764b90e2cff055bcc969f86ee942cdd07f9cbac6c27f995', '\x01b14d90b516820f503e7787b867614053e96a10710e60a0fcf4226d172d0910e0b57ed98071075ebfb7d2aa6a289d2537abf1c982f76f678d634eea0c7adde440', NULL, 200, 1, false, '\x788e8dd7444e3aab', 29, '\xb555754cec51622f95951e38e5f3e1f69ff8401e2cbfe3f58dff694752277de4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 146, '2026-12-23T11:32:09.205768Z', '0983112967a7d542', 'legal_read', '\x4946bab526a296773764b90e2cff055bcc969f86ee942cdd07f9cbac6c27f995', '\x01959de3f8c5f298bba10cfb39a925e91f2dd315f0acd3fa14bd8f87d21b5bca76edff917d9e638ad3f69b8ea5d66c9e3257bc39e105c7d70eb91e2e0e6bb3f69c', '1a01d75b6cb8fdb51605d1cb3414e594', 200, 1, false, '\x788e8dd7444e3aab', 30, '\xff90fef2fbdb39e4f7f6b6993c58d7ab14bf0d7918de2efe8d46b650cc3f2961', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 148, '2026-12-23T11:32:09.216936Z', '0983112967a7d542', 'legal_versions', '\x5bd08ae72c0f18c056a67fa797741eb65589ef0780bce36fe504963919393a12', '\x0129ba9dab96b422a652a9b70e46f3e290c8a3b76ada67f388e0afe3ec749362556966f10b536e1c0112bd899d504afeabcd21c60597dcd69e884a26bc16367d2c', NULL, 200, 1, false, '\x788e8dd7444e3aab', 31, '\xa34763fbceb7fcd29add70d40ddb945f665e1ce8093d06a4c87df20f5cde7397', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 150, '2026-12-23T11:32:09.223467Z', '0983112967a7d542', 'legal_read', '\x5bd08ae72c0f18c056a67fa797741eb65589ef0780bce36fe504963919393a12', '\x012660ca8b405d4ded368861de92da8a284de64694fd2a98758616f72886c2f566093f19624c030b39b2760a2f09f7e902abc283110053e5f041405e8810786678', 'b4069fe3bd4484ce485bc4d1efaf713b', 200, 1, false, '\x788e8dd7444e3aab', 32, '\x28d7390a25ea96272d85133daf7f9df149a100cc1efc8b551fd394980b9a12db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 152, '2026-12-23T11:32:09.233581Z', '0983112967a7d542', 'legal_versions', '\x2649b7c492972fece5dcfec3b7ee087ebaa1a25dff02d7c2a13c039954fd29c4', '\x0129eba7686fe85297f3fe0d7d5b3733a129a53fa6df701247b01b727f982a66ae7a09d66bac32b05b69cb53ec252206a9033f7196a0cdc5b07f9c37fcdda75c7e', NULL, 200, 1, false, '\x788e8dd7444e3aab', 33, '\xf06427640b6d9a4404c2a53e8295f9ac1ae8bc5c09b37acf47f4146129c7dd48', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 154, '2026-12-23T11:32:09.240435Z', '0983112967a7d542', 'legal_read', '\x2649b7c492972fece5dcfec3b7ee087ebaa1a25dff02d7c2a13c039954fd29c4', '\x01442929d9a1db67dda13f0d45d25ba125a4b85a35b10f21b12f0cf23bdff3f3a315a5e9693d4f550d1c6cc1adcd5bf33a33989d3815bcfb3068cda5edba238d4d', 'b3298117e31c841f050675d568a9cb11', 200, 1, false, '\x788e8dd7444e3aab', 34, '\x4d9836dc53c96526b10078b7d722ea8f3509881b8489c3685b7c32d52ef82c22', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 156, '2026-12-23T11:32:09.248542Z', '0983112967a7d542', 'legal_versions', '\x45104b5c96cbaa8de7e5eb7917353da20bf1f2af35cdc49d7a1ae408d6d65159', '\x018af0890ef93600daf26ab9e1c32afc05e6ad6bafbf504274bf9ecf98898ce03356e03b2dd7162f9b80fc765bea421cb27cf462329592e9127c88441095320759', NULL, 200, 1, false, '\x788e8dd7444e3aab', 35, '\xadf15106c89dcc629a1dbf0f0df0758cd56f8beb0c57735430750a4ec45a0e9c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 158, '2026-12-23T11:32:09.254446Z', '0983112967a7d542', 'legal_read', '\x45104b5c96cbaa8de7e5eb7917353da20bf1f2af35cdc49d7a1ae408d6d65159', '\x01e4d2db504565ed16cb6545083dffc1b03722446f6e9ec8bd3adfe209c76a24d73ba2be998b3100606888fedde4b8137897890552b4cdaa665ee9f94bd881daef', '70c20cd6cea18bb4ecc0715604115bb2', 200, 1, false, '\x788e8dd7444e3aab', 36, '\x517501d93265084d7a8065ec3901499280ca9822fcc8ea8bd2af760fb720d4eb', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 160, '2026-12-23T11:32:09.262288Z', '0983112967a7d542', 'legal_versions', '\x4a5d78aed90b36f7d4451e86557dc34373e6037a053d096b9b3f7007751e0867', '\x015437d575848a5092a481b529edcceddb2ca49324ed616b64a6d5b99b9cdc89bcafe1125384d19ffb2a1008f6c5dc77f2d4c0bcd228f2507ba50dbda5a169e6e6', NULL, 200, 1, false, '\x788e8dd7444e3aab', 37, '\xaa9e2bb72a4393fa199ec5599151aab827fcc5e2f88d6e9586414cc663ba0ff7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 162, '2026-12-23T11:32:09.269055Z', '0983112967a7d542', 'legal_read', '\x4a5d78aed90b36f7d4451e86557dc34373e6037a053d096b9b3f7007751e0867', '\x01483652645a6e9e923b207ede6505b9631701e72456c8fcaf52337cd4236a1b57834fbd1a6ae2c153975e4eb20df3717e4ada916e0f36cf4a80e5d7e7b33eed2c', '63571e446c02320ab08e4352f9fe3980', 200, 1, false, '\x788e8dd7444e3aab', 38, '\x3b7eeecf3a26a11d1c964d58618be91344481581007f052997a9f59941bfe0e2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 164, '2026-12-23T11:32:09.278028Z', '0983112967a7d542', 'legal_versions', '\xdeab353f27a21c098581f4bd24c2e7dc4545470c24ba35d67aa653b2f3775821', '\x015ee779a8a66d90948bb1c8690b1c6cac5436ee7e912be37b2370d3d097d88fa4fc9b01450e1bfd97e38d2b40800a907d7ce34647e61d9f127c6f3ac101d9bfca', NULL, 200, 1, false, '\x788e8dd7444e3aab', 39, '\x95686eca88be5cb626aac61979d5a81b4dc23938cfc529321863a4c5d36c706f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 166, '2026-12-23T11:32:09.284397Z', '0983112967a7d542', 'legal_read', '\xdeab353f27a21c098581f4bd24c2e7dc4545470c24ba35d67aa653b2f3775821', '\x01fa78b07783ef1d673bc66c36a3b0136b681b8907c5fce497304f462bee2236e7d24b9d561ea379a762257fcc3151a0997e7a6c464a6c79ee7138d0344c4c074d', 'e79cdf277d4250fa0263366b5841593e', 200, 1, false, '\x788e8dd7444e3aab', 40, '\x27649dec88b8b92383590895cbd35c2f9ba37e13fb1ba172496df491a4e0adf1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 168, '2026-12-23T11:32:11.603974Z', '11f4f40f9e9b24e5', 'create', '\xb1fbdb20fed517f59781425bb25e960c0f36eb8e7309db341cd45eac0f140ca2', '\x018b26ae5564295f85715cf93fb3a1849db4c1f9c592403742a974b9e724c0ce706c5d15f2e307300318fcc7c887fa57cc91e00eea830f0b40d2073ef3df9fb269', 'fbe5780470308b661c81ebbabc97d66a', 201, 1, false, '\x55fe91c5751a0684', 42, '\x7f45cbff1e3de7331af156a10c2a1a59444a0a1343b86afe1d0d21055c4d3a5f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 170, '2026-12-23T11:32:11.618478Z', '11f4f40f9e9b24e5', 'create', '\x14569c2dea36b47e9bd8effb0af4401ffb4cbacbc2ef266657bc9bfa7e274cf2', '\x01757f1c54da79e1a5bed0728b0f1b342e5c8c9632035b7cb8805570a7de8d8f11f3b4eeb22de60fb743714630eec914dd673d4ba986b036416ed92d8efc4e09af', '4f59cfec4ebebd2d667dc3d22f045783', 201, 1, false, '\x55fe91c5751a0684', 43, '\x69d1a023e95f831a5651cc6237a524993336cff24f2dc47bc44192d1e73b7bec', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 172, '2026-12-23T11:32:11.635534Z', '0983112967a7d542', 'create', '\x91a57c23ba5f2bb56c9701362cd59bec5433ae00de2c21aa78b5b73c36d6a5f4', '\x018d5ec0b0e3591aef926b3e3a453208bac62f0c1e392701fa3d97a6c3adf69b29202a91bfc922ee01a956a36253577797456115af4260c58fac000e4939014bab', '7d31500a9efd0a676328aa04284d70a1', 201, 1, false, '\x788e8dd7444e3aab', 41, '\x9bd4b096c065d14e23a79e1f9e889555eb8d7f845d1517ab81e39be2da8fcaef', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 174, '2026-12-23T11:32:11.647534Z', '0983112967a7d542', 'create', '\xecdcb3f4cf638857e90ee80da19f26f1269481ef1d27150aff75a84dba876b90', '\x01eaa45d90a44bb54f566345964e69bf54be3737769bafb23f6610ed02b75d521cad94d921d754b4d757c6afc934b59a33c5f723260eb73f23c7bd1d4a8154e035', '2f8af4668076a91f8aecc274a9fbd564', 201, 1, false, '\x788e8dd7444e3aab', 42, '\x819c63d3057e9c17d5c26ba79b4e3c12b1000576ec5b0c69073aa2d55fd8f61c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 176, '2026-12-23T11:32:11.654337Z', '11f4f40f9e9b24e5', 'legal_versions', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x016a61f2c5c64aa05ff404da03c038d26cd30a23feb759ee6b6defa3d81290f3d866418d6a1eed472aff1b06a1bbffa79635e6a55bff68cecb00fd26578b8cd4d4', NULL, 200, 1, false, '\x55fe91c5751a0684', 44, '\x72811d825b1e7b0cb7fedf55b63f217bdd0cec3f284a39a1d504677f4313051e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 178, '2026-12-23T11:32:11.66045Z', '11f4f40f9e9b24e5', 'legal_read', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x01c6c9283ead303434a19598f5f58258ab7d41783c6333c483a4e578211613a6c89ae5bfb6b9bcd5189a2dd627233cebfaaea96a68f4bd17c9f87fb57083b940bf', '58f6d31bf0c8d1d397a024be198dc8e7', 200, 1, false, '\x55fe91c5751a0684', 45, '\xa03eae7f1fd7aba632635accc77163609a1d0fa4e371c13949140fb16d93ff85', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 180, '2026-12-23T11:32:11.671407Z', '11f4f40f9e9b24e5', 'legal_read', '\x3d08fabb050a2ea4fcb5ef511bd840ecd1a8ea274595a68eb34c973c58865da3', '\x017977d0363d4a5a395a378e90f8febded4766d1088211c112a043ed22fac91caa4f6aa88cb07b25e823f491f56592537eb8c99fcdbfb7eb31b1f6fc2e52feb385', '62c010af7f76a1f66353deb257037a15', 200, 1, false, '\x55fe91c5751a0684', 46, '\x23f954ab95c81dcfd425c672f47f7fd2b9855f9071f59b5b6ec3ad3c00e72b73', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 182, '2026-12-23T11:32:11.679507Z', '11f4f40f9e9b24e5', 'legal_versions', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x0142a6416aed0ab04e6a407666d89671bb3160580a3703d6b1c359d11818e73ac18a3dc5b27a0eef0bd6755b04580396e15ebcb530a956b51f5c0e5a0e495f7023', NULL, 200, 1, false, '\x55fe91c5751a0684', 47, '\x59d3ebf469082a64592654bd3b8376ed702284b77b250303989ed224995d4f0c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 184, '2026-12-23T11:32:11.686039Z', '11f4f40f9e9b24e5', 'legal_read', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x018ee4d91a2b402485f2d9f1eda10fb747767d2150a7469e58aee6d02654be6224096c373af03db40f6ccb7fdb74651faba2f88659983fb8092c72212787a14f31', 'ec5f66dd732e659910e04b60f2ae88d7', 200, 1, false, '\x55fe91c5751a0684', 48, '\xcffc9f41d42f11eb08b76a55d5f61e0bb0700854b99d844b3342776ab059a627', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 186, '2026-12-23T11:32:11.693573Z', '11f4f40f9e9b24e5', 'legal_read', '\xde5fbd8e3ee04bc08553b24f1de2f214fb1c116ba7faf636ae0b24ec743a704f', '\x016d9d0ac20e328eb5f346ffd964c0ca237c9aa3e3ad6128d7e180b1647c9ac4e5fde8c905168bce1d4c823fbeec67c525e200014f0b5cfe8ed193606b26acab5f', '1de93a3ca480e2107b23d3ff0a85b1f3', 200, 1, false, '\x55fe91c5751a0684', 49, '\xe334d3b3846b72fb4e55c02a3d2b318fcb9f304e9311284783a7990cb0d1c09b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 188, '2026-12-23T11:32:11.701344Z', '11f4f40f9e9b24e5', 'legal_versions', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x015944c952ef36da19036baa01a2ff2d58f2642137c52b9d91da5dc76a6f19db45a4f283ceff82eb82f7fe407db63df656c95761eed775933388dac9aab915736f', NULL, 200, 1, false, '\x55fe91c5751a0684', 50, '\x64bfbdc1b2d0f67a71ea23e1c94fb49f2538777ed314d4bae4aa3d729d23715e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 190, '2026-12-23T11:32:11.708471Z', '11f4f40f9e9b24e5', 'legal_read', '\x24f49684da1994ecaa3b0730e4f3fb14b1e8a8435b3303b376279411b802a8dc', '\x01f9e472e5cc032a1e0a733f1b0d20d9e49958a0109a43bb86e9764780a4cf3f3d9fbe8f31105b5fbc74b0afca445400d7e7a034a369edf8276db1956a068ded85', '9bc045784dcfcfec8bf6e2a6d309bf12', 200, 1, false, '\x55fe91c5751a0684', 51, '\x8b151e5cacadf2fa2bdbbf806ecbe2a19a2b40dc68357cc3a32ad130efb67649', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 192, '2026-12-23T11:32:11.716224Z', '11f4f40f9e9b24e5', 'legal_versions', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x01f902ae19ebd69740bd4042a59f15cdec82bde6b90a6fcb7871e644673f524bd3eb1120c0e7e2d952027916616558f3d5613624608883b9c0f71197db69f8d04f', NULL, 200, 1, false, '\x55fe91c5751a0684', 52, '\xcab4baa0df4c8fff586437d477635e3d29461017f8fb5947c6001c1a742e5b2e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 194, '2026-12-23T11:32:11.722478Z', '11f4f40f9e9b24e5', 'legal_read', '\x718f991e85cc022ce48861685bcbf21bfb99d7d3871890a68829a810a69fb966', '\x019e18ef4740e43424d425f10fbc9941a189c1a555597f3ef5b5f4ed95c64a1bd0e32698e08dd2509668ecfecf868e09fb067d505e097607d2fed7c8331b087bd7', 'd74b3815b342617f11c899be7452ed87', 200, 1, false, '\x55fe91c5751a0684', 53, '\x12c13c36ef100b4ba50dee9e7c0707ca477879aed33201622bf9e5cba264e200', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 196, '2026-12-23T11:32:11.729877Z', '11f4f40f9e9b24e5', 'legal_versions', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x01fa2ffde0edf5f3cab1353478816403ed3fbc3ec446c17abcea5b4bcd333cadffe53bd5c9afab87ec8b1c25216313e63e3ef66c49801a078826470e59d1a878b9', NULL, 200, 1, false, '\x55fe91c5751a0684', 54, '\x9432fab25ee0664e36b05d8c6fe230464fb1e01fac78db5024706c90a0935109', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 198, '2026-12-23T11:32:11.735657Z', '11f4f40f9e9b24e5', 'legal_read', '\xf7ccb2398b640bfad0a5f1377fac88156cd65f9c1318bcd79449514194d346e9', '\x01cb054fa7388d1a2a0a6d2312d6666afdc7409174d30c112649357c46430840775e228d2e4c90b14ad77edae420602930392e78cdaf4142d68740a62c1db1a3c4', 'ec009f41a4372d4dea270c86e418a535', 200, 1, false, '\x55fe91c5751a0684', 55, '\xce76cb99e47b80c79fb5fdb80278be1ec22b37a2c1b650f478c88ee33e2d3dba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 200, '2026-12-23T11:32:11.74292Z', '11f4f40f9e9b24e5', 'legal_versions', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x01bc512123c7c74caaff4c55074e51325971788798b0b494b38339dae79fe627e7d76606218b655261b015e20a5c35ec15e3c1fc96ce9aff2661b72b67f77c1480', NULL, 200, 1, false, '\x55fe91c5751a0684', 56, '\x4a0c1a5c99891f21dae5386cb6358e17b21ccc80f884f62b1c67964c7377c471', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 202, '2026-12-23T11:32:11.749637Z', '11f4f40f9e9b24e5', 'legal_read', '\xc5dda74ec66cf06cb9eaab9ec6df05929186b6359acafb13fe4c9735cef7cd95', '\x0131a5b2f7198b03a470569c8d7a28331fbba742ae5030d16fe56d82a5e597873819d7f6ee989f828f07f53565de2a93acde4e4680e14401d21d72a255bb609feb', '04d1a56998053962ced6a3124a7536b4', 200, 1, false, '\x55fe91c5751a0684', 57, '\x577edb479ce1b1cda4bd531bed491f8a6968ab7bd1e889082d615faa5f5283b3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 204, '2026-12-23T11:32:11.756672Z', '11f4f40f9e9b24e5', 'legal_versions', '\xed45679a865746c739c9c2dfb544fee306745410c577a29169099f8953e5b1f0', '\x01bbdfdef0f1bc58ef9d514d2c97119294b61023976075155c8a32fdb4244fcb56efa245df9792eefa5926e1e3e5cc47b37f77dd365080e3e11bc2012025b8c533', NULL, 200, 1, false, '\x55fe91c5751a0684', 58, '\xf6c73c55fd7ea5e12121db809bad1c99e60e1da575e4f399f78a9b124a0c4131', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 206, '2026-12-23T11:32:11.762566Z', '11f4f40f9e9b24e5', 'legal_read', '\xed45679a865746c739c9c2dfb544fee306745410c577a29169099f8953e5b1f0', '\x0189efbadcb17c03f7700ce5234c1a9348f116a5e5112316d11b1e5c31e55a49670efdf780bc7f15624ce89065805d49d41e01de3cd4d41178ed9e092cadb64cd8', 'bd37130c7cf08b02d6fd7a0b768c2903', 200, 1, false, '\x55fe91c5751a0684', 59, '\xd8ea952c45bf158750bc6a0911c66c6e014f251856d905d62d214220c33a58ee', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 208, '2026-12-23T11:32:11.770518Z', '11f4f40f9e9b24e5', 'legal_versions', '\xec7519d382218b1c8fd409e64f2a725bb56be9f5a74c2882437c390447b14369', '\x012c491ec977ada41f90d49c627affcc92c3df22d35b5aa40a7af207fd7ab727a3f825adb9198c6420edf13fdd738ca6e916b3d4c1cba62aee77602a8d9760b484', NULL, 200, 1, false, '\x55fe91c5751a0684', 60, '\x787806989b6c47c2e41d2e62719748f75a1949dfe8004d6350cfd9313b6bc536', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 210, '2026-12-23T11:32:11.776624Z', '11f4f40f9e9b24e5', 'legal_read', '\xec7519d382218b1c8fd409e64f2a725bb56be9f5a74c2882437c390447b14369', '\x019a01cf54f89c8f1f128b7e5699a0e1bb9d0b7ba686005f2b758e7cb17bbbb263bd8d4a6c4c2fa5496f48c631967e5638214fd18d577e4f43947a73eb19ffcc61', '11a97a2714652d85baa8f5a3171a5398', 200, 1, false, '\x55fe91c5751a0684', 61, '\x34bd21b80258754166d67a581159e37e21668b9202936e55e8d9666b523a5130', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 212, '2026-12-23T11:32:11.783929Z', '11f4f40f9e9b24e5', 'legal_versions', '\xb2fd0abace179e3bfc6f8dc54709e13b44a19124741b7856f07dff919cff2778', '\x01ca3006463ef4d6c54f396bef3704efee28acb579aee768bc6e08aa9f7fddd5ad772796ec891896da5cd6cef42e6be134f9fe03ea4b885506d166fc4b97981bac', NULL, 200, 1, false, '\x55fe91c5751a0684', 62, '\x8a63ad2ac8aa58268216b4a04da5c6732bef30a26cf3cccfa5c3dd2492d1e142', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 214, '2026-12-23T11:32:11.790086Z', '11f4f40f9e9b24e5', 'legal_read', '\xb2fd0abace179e3bfc6f8dc54709e13b44a19124741b7856f07dff919cff2778', '\x01c1a70cf535f9da687dce17e9ca64140ec9edbeef89ce89f890787136f2f79eb50b05d5081a64bd4159a86c3732d22182dac5ed650e7e16176aa8cbd9a2fdd331', '729f30932a279d0e069a7b3ea92cc9e6', 200, 1, false, '\x55fe91c5751a0684', 63, '\x3df00ec24a8c88570d690c137b7bcd29a189f83eaa2dec9fc97dabb3c012c26e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 216, '2026-12-23T11:32:11.797112Z', '11f4f40f9e9b24e5', 'legal_versions', '\x1670cd03744b7cbee0448dd998f7c4b606ac1158a1822d3e4a0c98bd5c0a093e', '\x018e6cae33768aa90d5c2e91741d93a870c9b3037fa0b0233394ee5d568832b2b5bee7e8595e3b74ea83a4867d24bb2428178c32097f76e4763a6f508b673223ad', NULL, 200, 1, false, '\x55fe91c5751a0684', 64, '\x7d9919eefccb4d1ed9f86d48d81d44431d3d1b6951459b6c18186fb84bf1ed0b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 218, '2026-12-23T11:32:11.802986Z', '11f4f40f9e9b24e5', 'legal_read', '\x1670cd03744b7cbee0448dd998f7c4b606ac1158a1822d3e4a0c98bd5c0a093e', '\x013ebba6b9a50cc68350c08ed37dff8d27f09c369d4d51864cca2fcf0cb1ee66b01e568f93efc74919a31d90ed059938875b5661ee056012a2325d1e7200f46124', '49fd0a53e2a4a2928499a68f0294927d', 200, 1, false, '\x55fe91c5751a0684', 65, '\xf035a2b0393b879e6778a9c28b815dee059d19cf4a37df8e88ca582a3b7c9a60', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 220, '2026-12-23T11:32:11.814095Z', '11f4f40f9e9b24e5', 'legal_versions', '\xb1fbdb20fed517f59781425bb25e960c0f36eb8e7309db341cd45eac0f140ca2', '\x01d460dc657f2c46e26f2e9534c1f70a5a11ff9f17f7301908cc8838ac3c52e76b589a6747c64dd5f5efd15135948272de91ccaadb9684d528eeb9fde238b9be75', NULL, 200, 1, false, '\x55fe91c5751a0684', 66, '\x67fee9c8efef1fcb4fd2733855116c632c81483c2d001cc947579c40ee3961e1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 222, '2026-12-23T11:32:11.834937Z', '11f4f40f9e9b24e5', 'legal_read', '\xb1fbdb20fed517f59781425bb25e960c0f36eb8e7309db341cd45eac0f140ca2', '\x018f94a7a73084c9dd624572fe71e5c17c5e419d3c0dad39c921b27a4e62c7b669a44b40f4cc7de4ccb9576f8161807139ceb3f153df8c90261763fe22eaa5d383', 'fbe5780470308b661c81ebbabc97d66a', 200, 1, false, '\x55fe91c5751a0684', 67, '\x241d6650f2d026fe36b06864c85cbac09873a3fcdf5ee4e00f32c9051d5b7a1d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 224, '2026-12-23T11:32:11.844878Z', '11f4f40f9e9b24e5', 'legal_versions', '\x14569c2dea36b47e9bd8effb0af4401ffb4cbacbc2ef266657bc9bfa7e274cf2', '\x011a748e13a949821353c895c2de4734a9f78d1db994bbbe85098442f72178ef120414dd06a3723644acac49f593efb82e6c7d07e5a6908c3fa646f6f306f23bdf', NULL, 200, 1, false, '\x55fe91c5751a0684', 68, '\x806dc277734f7bae935034b3ec035a9ef27870afbdd0e54b124b0ea96cb0d9f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 226, '2026-12-23T11:32:11.852759Z', '11f4f40f9e9b24e5', 'legal_read', '\x14569c2dea36b47e9bd8effb0af4401ffb4cbacbc2ef266657bc9bfa7e274cf2', '\x016d4b740e26ef134fbbfd7822e7527e82de57a43fa140100578fdc223f7c3987b20325576e74ecba7795e2fe3e1eebcd35f2b25ccd10c3374bc712a3edf6f303c', '4f59cfec4ebebd2d667dc3d22f045783', 200, 1, false, '\x55fe91c5751a0684', 69, '\x08aef1f4a4fe63c8aaeecdb34da8b432d8011ce8d817ac5ccd58217a46001945', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 228, '2026-12-23T11:32:11.861218Z', '0983112967a7d542', 'legal_versions', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x01ac0422887ee84f158c7f570a02fd158dece0e56d795bedf8138c0dce2f6129ccdf87badfd04dd174392ec0ba59ea78d389afa998e4f39c0d7bcae95d36c60b19', NULL, 200, 1, false, '\x788e8dd7444e3aab', 43, '\xb4ba4fbb39a490f006e275c3930b5c4bfd7514fad4ef7bb40213effd1d48674e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 230, '2026-12-23T11:32:11.867724Z', '0983112967a7d542', 'legal_read', '\x68056444e1d201f67e83933914469ebeb12a88f296ff59f29368513c1c240397', '\x0191e666c4f244e716b5c166ed6de9c7e315cb58a6eaffa45437efb70a5880a5412d2e36418e9418693c6fc4ba090e839ede84f0370048ef072ea1724ad60cec08', '798fa6e556f0d2600ea879aaf0c9be4a', 200, 1, false, '\x788e8dd7444e3aab', 44, '\xe968943b8198d57ab8bc4fbbaaa43bad883e1fc44b42ea7b0e030f361ef50277', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 232, '2026-12-23T11:32:11.878318Z', '0983112967a7d542', 'legal_versions', '\x351f91049ede503376fd111b947baae27740685513673df8a79e514ba71cb9b7', '\x01d21935fee06a4c5a24c908a0681a521d66009b7075de3b8bfc8bb61fee63f66c352a61096ca1de3226f3a3ddef3db804a02a098ce1acf3e0d0214ec2ce09f4c0', NULL, 410, 1, false, '\x788e8dd7444e3aab', 45, '\xde5db1ccfd6b4cf54736f481e6c4fb59f09dc9ada46c5ef381055eb46c5ba726', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 234, '2026-12-23T11:32:11.884841Z', '0983112967a7d542', 'legal_versions', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x01f120b1be695fb0a4338e3bf7127a8273a5408ea04dacf3c844a60f4407b8ec15c9fe2f8b954b714d58b41b45449030f0dbd9346430c617c6a35511c0e0778f9f', NULL, 200, 1, false, '\x788e8dd7444e3aab', 46, '\x39580b717baf5089150bc91a2e9e065f008f2ff27e49c25353decc345c5a6ad9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 236, '2026-12-23T11:32:11.891354Z', '0983112967a7d542', 'legal_read', '\xda154244a9a352f8ced01e78d9390c1c637ce0d10090a1e28ed0843ba6d41fb9', '\x018435d5293e4bdeffbace994ec24161452dabc8b5ad5100ea00193b0975afb04489abd255c648c2d4d6a7f79a882a1e764de846c04c00652932a92702740e7ecb', '982f01610c789a681b7814b589c30668', 200, 1, false, '\x788e8dd7444e3aab', 47, '\xcb42e2fa6f60f9633a717e99ab9c4348f0fca5bb6c9aea60df9ddabbe47ba98b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 238, '2026-12-23T11:32:11.899715Z', '0983112967a7d542', 'legal_versions', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x01bddc4fb299090dea4ba7872442f66298736b8b5feb4a3054e8303705bf3180a137a45d4ea2a29f9efba9abc20a8147870bd8fa9856e909b96c5d25a73c809153', NULL, 200, 1, false, '\x788e8dd7444e3aab', 48, '\x7400ff4954143636b20397c02fa800b6d4c4f3f48e026603f8bd05546db41d05', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 240, '2026-12-23T11:32:11.906784Z', '0983112967a7d542', 'legal_read', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x0141b036a9f7f7f29c2b59716b3080f8f1dc833d526a3c21ea3049c1147abaa19a494ba32cb816f4167c5fab76ebb0c256695debc294c063800e7f8dc7b9d40ce8', '6fe3b6a2712a2940d8907609331c928d', 200, 1, false, '\x788e8dd7444e3aab', 49, '\xcef02c6edb36e0b4a1b88d468b9cc49f63b2ef653c2ec915c7ca29db9a6f2bff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 242, '2026-12-23T11:32:11.915517Z', '0983112967a7d542', 'legal_read', '\x4462fd15a97279988f95d9812b1a7f6b371904d02d294dcb2e50d5486203e96d', '\x0124e886fad00a75bc58dd8cd84c26118c9fc9cd945da4a7a0727fd6f0949595c2b9e4d5d4cb935b815db023dc2531ccf4f0dd0c9c8927374d18da8341f5dc6e05', 'cc4438567a658c023ee678fedcee1709', 200, 1, false, '\x788e8dd7444e3aab', 50, '\xfc0076f34455aa5c3d3fc05898ae141c7ea50aaab56bdaa2c52b76f668d8d787', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 244, '2026-12-23T11:32:11.925702Z', '0983112967a7d542', 'legal_versions', '\x4946bab526a296773764b90e2cff055bcc969f86ee942cdd07f9cbac6c27f995', '\x01da7043753eddb6e19ce39f4ea95ceb2657aaa092aa58a0213e2d307fb545f84493eaa185ccb95747dea85eda7ce6c15a2d118352d5c3c40417355f96a8fc408f', NULL, 200, 1, false, '\x788e8dd7444e3aab', 51, '\xbabf0281cd7720a3598633bfcb8e4e63ee4b274f7cf88c0918c7ea726daf4485', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 246, '2026-12-23T11:32:11.932656Z', '0983112967a7d542', 'legal_read', '\x4946bab526a296773764b90e2cff055bcc969f86ee942cdd07f9cbac6c27f995', '\x0136ff0facc3408dea97a3e348b0fd9a90bb88262fbd6a1dd9cfa441d367d16b14b2eca43af0d713fd505133596180c355f885fc85d95b32149fba494b144c3baa', '1a01d75b6cb8fdb51605d1cb3414e594', 200, 1, false, '\x788e8dd7444e3aab', 52, '\xa3907f2e7a3fcebdfa93aaaf360e38ef349d1e37f0746dd5d6889f0c96199e9f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 248, '2026-12-23T11:32:11.940819Z', '0983112967a7d542', 'legal_versions', '\x5bd08ae72c0f18c056a67fa797741eb65589ef0780bce36fe504963919393a12', '\x01c373108bc1c7a20c7987ce2ed5c9d881d8d5a9b93b188084edb4525c1d9ee2f3822eb2f2c1d57794a06367cd4cc8cecde3b35f62020779e6bf35bc6a14ca53be', NULL, 200, 1, false, '\x788e8dd7444e3aab', 53, '\x31ad38e451865bc382f531a97528f9154578b9028dfecfc0234ef05535f16657', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 250, '2026-12-23T11:32:11.947405Z', '0983112967a7d542', 'legal_read', '\x5bd08ae72c0f18c056a67fa797741eb65589ef0780bce36fe504963919393a12', '\x01a7220f27baf18d95eca459a13530c8bba86716c3b18fcde775f6b376fea52f1d2812eb11782a821003636fdf9180717728a1960bb8be24d60eb5e8be431bedc1', 'b4069fe3bd4484ce485bc4d1efaf713b', 200, 1, false, '\x788e8dd7444e3aab', 54, '\xaf73b820689135dd0029877dd8e43003f31683a8624ac41ace07e00f90b96ff5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 252, '2026-12-23T11:32:11.955212Z', '0983112967a7d542', 'legal_versions', '\x2649b7c492972fece5dcfec3b7ee087ebaa1a25dff02d7c2a13c039954fd29c4', '\x0136483251eef1a43b33b83d496ccf3bfb2e63fce17f9d1b433a6005536e926f839be9fe019e2e5d894aaf190ed68c2c9032274c30134a14b8ec53dccbca33cf7d', NULL, 200, 1, false, '\x788e8dd7444e3aab', 55, '\x632403e8abf2618bb38b1f1b24fcda1fe77dc4eaf44cdc4802c52a3996ae80e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 254, '2026-12-23T11:32:11.961528Z', '0983112967a7d542', 'legal_read', '\x2649b7c492972fece5dcfec3b7ee087ebaa1a25dff02d7c2a13c039954fd29c4', '\x013c8bc08aba140aa348b9b6402c4d2d885182d635c17685330ccc485868b492e23d96757baa84e9dc0b955775ea90b331adf0f8b846662b60db134c7b1df64e39', 'b3298117e31c841f050675d568a9cb11', 200, 1, false, '\x788e8dd7444e3aab', 56, '\x167f416144c023eb018416bba895a3a862e4de922e96f08c6c439240140a71fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 256, '2026-12-23T11:32:11.969545Z', '0983112967a7d542', 'legal_versions', '\x45104b5c96cbaa8de7e5eb7917353da20bf1f2af35cdc49d7a1ae408d6d65159', '\x013d2d3428c118cffa2e16189b71cbe43a0924f412fdb4c76270b73227cdab6d4339ee16bdfc6294a69080e92ba719e32c34bd195133599f49827edb7292d44a84', NULL, 200, 1, false, '\x788e8dd7444e3aab', 57, '\x77c9b7f9dc02963a04457777febc42fc6516414fce8ad1ec06cff2c37b5e914a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 258, '2026-12-23T11:32:11.976127Z', '0983112967a7d542', 'legal_read', '\x45104b5c96cbaa8de7e5eb7917353da20bf1f2af35cdc49d7a1ae408d6d65159', '\x012f44df072a7a88fb29c9fb7c065ba95509c807eb19a0f64cc8998348c8eebe695579a59237d2ffcd8dc83d9c6bcd6aaa9fb734c529ee982f4e250bdb333e6794', '70c20cd6cea18bb4ecc0715604115bb2', 200, 1, false, '\x788e8dd7444e3aab', 58, '\x41be0bbee1d93f52aba49e49793078bb5c2f3457d7ca483f5417b35d28d0dde5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 260, '2026-12-23T11:32:11.983607Z', '0983112967a7d542', 'legal_versions', '\x4a5d78aed90b36f7d4451e86557dc34373e6037a053d096b9b3f7007751e0867', '\x017ce55f6bb1899b42a911b5b23913d3929cc571f76f35f6d55db8576f26fcb9348fbc10eb7d07c208049ce8446235c5bde551b45c433a43e0d53707e25813883b', NULL, 200, 1, false, '\x788e8dd7444e3aab', 59, '\x9e242ed853c8c3a1422f7224e2c233dd19fc08ad4b9bde08c23b430b2b3f3c45', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 262, '2026-12-23T11:32:11.98999Z', '0983112967a7d542', 'legal_read', '\x4a5d78aed90b36f7d4451e86557dc34373e6037a053d096b9b3f7007751e0867', '\x013ff9360119a7ede31612e3e9181e44750de3e645be69fed08d66b149ab061af18e71ad3653a0a1e443e05a6f45aa3fd58103518aa90244ad57d300250db5ea25', '63571e446c02320ab08e4352f9fe3980', 200, 1, false, '\x788e8dd7444e3aab', 60, '\xbfba604713adcadd5b61f29e46001156636ccb494149ba07d01c2f2e31efe373', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 264, '2026-12-23T11:32:11.997454Z', '0983112967a7d542', 'legal_versions', '\xdeab353f27a21c098581f4bd24c2e7dc4545470c24ba35d67aa653b2f3775821', '\x01c7c66a15b097f3122a083c7b4074a6d18b3151ade94bab3add5cd73e22ca18878d866ec684edad02b6ef7673c83350b34eff572fca7cfb37d271dbdb15dc9c71', NULL, 200, 1, false, '\x788e8dd7444e3aab', 61, '\x60b083460a014b60b6cb81c223c8a6a8dbc48246c18274023910063d6c0e8f21', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 266, '2026-12-23T11:32:12.003529Z', '0983112967a7d542', 'legal_read', '\xdeab353f27a21c098581f4bd24c2e7dc4545470c24ba35d67aa653b2f3775821', '\x017bda3841295fb11be0157bf50fd950cc4672107bfa7d83e9fb10d58f8564734ecf252cdb264d483b4acff1ee3fd2352a60c0df46bd5331e892454b41a42d864f', 'e79cdf277d4250fa0263366b5841593e', 200, 1, false, '\x788e8dd7444e3aab', 62, '\x1cef7cb79606837176fd9758c591ef2a2baf8ea44f6df84732947ce35528fe18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 268, '2026-12-23T11:32:12.010852Z', '0983112967a7d542', 'legal_versions', '\x91a57c23ba5f2bb56c9701362cd59bec5433ae00de2c21aa78b5b73c36d6a5f4', '\x01bc2113275fa7b05506145096d3df3039d4ed0f8030f2a6684e3e1b7b3a430d66a29dff1d2a293bfdc185f44ed18b20f877deca9bdcf5bf5e9920e846efd71660', NULL, 200, 1, false, '\x788e8dd7444e3aab', 63, '\xc1412821ac154ea4e31eaa435b95ed373ac09374fe536a6e04f4bf46939c57f7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 270, '2026-12-23T11:32:12.017462Z', '0983112967a7d542', 'legal_read', '\x91a57c23ba5f2bb56c9701362cd59bec5433ae00de2c21aa78b5b73c36d6a5f4', '\x012865219b2fc0777c2e49e52fb4710bfcb915f0e868d8a2f51c14dfabda73b342b499e19f04204ed8d69fdf43332cd7a23b41c7a2e43d9d7f1685e6fa1e904d70', '7d31500a9efd0a676328aa04284d70a1', 200, 1, false, '\x788e8dd7444e3aab', 64, '\x30b8e6f83cca2798ea20241911679fe7f528407c40c601053f429332913101b4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 272, '2026-12-23T11:32:12.025996Z', '0983112967a7d542', 'legal_versions', '\xecdcb3f4cf638857e90ee80da19f26f1269481ef1d27150aff75a84dba876b90', '\x01f50fd27d835186182bd20594f52ed42b3b3056d53f1756aceb2165fe304daeb94bd44a4caea9327e0788c6c6a8323d938bd4da2197aa04b24a41a1ce1776d77a', NULL, 200, 1, false, '\x788e8dd7444e3aab', 65, '\x708839c9eaba2773db91a2d05cd9e2ef9c7f58e93297340b1fb1775c15e217e5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 274, '2026-12-23T11:32:12.032327Z', '0983112967a7d542', 'legal_read', '\xecdcb3f4cf638857e90ee80da19f26f1269481ef1d27150aff75a84dba876b90', '\x01d22c552969d6375a1c79dbc97436bd162ebebcaae641c16d5b5911c658757aa32d87cb5ec751dff53ab910a3903d0e4e97be6ba4ceb696aba3bc9c2a21e1c9a3', '2f8af4668076a91f8aecc274a9fbd564', 200, 1, false, '\x788e8dd7444e3aab', 66, '\x1bedc07fb6be900f6ea3807277f0cbd1b2a11d06ddeb8a7b0bef4dddadad4f17', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xd2cb94c1efa568a59a156437e807af15', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x55fe91c5751a0684', 1, '\x01b72a39fded88ba03160bf8326e40ebb199362c972c07f0748e4f24330c5c92607e66bab72bac9471c4a3087acec2a09bdb69cb567a5dd64b8eb74348');
INSERT INTO vcon.audit_key VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x788e8dd7444e3aab', 1, '\x01a3d242982f1305ff5b10312cbdb6a66e1f75437750fe71cf4ebb2b4a08b5605e74d13e363f1765063701f9f58169c5fd9fd10f0626999d37c1ef76e1');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x93633502cb550bea', 128);
INSERT INTO vcon.key_use VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xdd85ccd78a780b2c', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', 2, 1798025531437674000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', 4, 1798025531580237000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x69948dcef0c26726', 2, 1798025504310184000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x2125831ab5b037d3a8d3dd1354ca9719', '\xd2cb94c1efa568a59a156437e807af15', '\x019f702cf3e9f9d51eb9fa317188a57b2a57967189900e68a359d2c76162a96962ca2e', 1798025521371082772);
INSERT INTO vcon.membership VALUES ('\xe2d794f011255b4b5ec6703a733f6684', '\xb2133c08df3d889aa31b3c104c0fcf3c', '\x01290880fd293a20db45f1ce9a61a13ce5c54d51b516ba956d4515676b5e812a3e222f53', 1798025523998324475);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x6c36cc95e9fa50bf41b8e3050fb073c0', '2026-12-23', 12, 12, 7401, 1798025531259032206, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x3fe396cd567fd229cb9f5cf0ba9d1267', '2026-12-23', 10, 10, 6237, 1798025531458477181, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xd779664db95c1080', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-23 11:31:42.155467+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-23 11:31:42.206846+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-23 11:31:42.218581+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-23 11:31:42.219502+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-23 11:31:42.223166+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-23 11:31:42.230841+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-23 11:31:42.233407+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-23 11:31:42.239414+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-23 11:31:42.242264+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-23 11:31:42.242847+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-23 11:31:42.244084+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-23 11:31:42.248588+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-23 11:31:42.254979+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-23 11:31:42.258106+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-23 11:31:42.261369+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-23 11:31:42.268475+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-23 11:31:42.270245+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-23 11:31:42.275726+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-23 11:31:42.302318+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-23 11:31:42.303097+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-23 11:31:42.303641+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-23 11:31:42.306669+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '01511267852c362e792497dbb5ba1d8d');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xa166ee53a8bf871f297fb511c25f17db1217e882aaedfd6a78507b7c010bd6c0', '\x014dc00eb8697f5ce9991f2e3f9c11b00b581c8d0b0f03b24a3e29c77470d00183d4830120', NULL, NULL, 1798025504330271000, '\x93633502cb550bea', '\x014557256883b83d70c9f694bcea5141306dbb8bf6d5659ccb8702d5161f2d8c558226e2b8a6264c3c60d9c715e78c678d7e699f127cdd09d120115650', NULL, 1798025504330271000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x3dcf9aa810c906a26b40aa7aae86ad7424bb15e86dcee46008d9547ea1839410', '\x0157fa1ee349c66f46fc0bcad9947e299557a5d517008611fa0288028e07e22ebab8b1be76', '\x01d97ebf4a592faab54998aa0cf4e7eb9cd061720c89ae3c6257056d44191e', NULL, 1798025510055338000, '\xdd85ccd78a780b2c', '\x01ea2354b4963ffcf1e2a5b3b8d9711f3634cf32075303bbceec362327d54228bfb379a6dfbd250b0250ad155c6cdca0380c7e0e28301c51e136a25b77', NULL, 1798025510055338000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x5901ae0bf44c0193');
INSERT INTO vcon.tenant_catalog VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xe70b0b8446d4a36d');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xd2cb94c1efa568a59a156437e807af15', false);
INSERT INTO vcon.tenant_lock VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xc069d683352c508d3cf7b88bd7b39ab376d192a006bf21e367fdca03565c94f8', '\x019ac6f54d39c749ab11fda16ba85ff877eff1fa517bdf4e3d63b1bb05977028f8b6d07d2fa125f44f57e1fcfa', 1798025526441800000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x2125831ab5b037d3a8d3dd1354ca9719', '\x011311932efb0eb118cd83a6061c86f9fc935e574e3616f54ed982fa4c058a3632ec3a904a6911c4a9e1f3', NULL, NULL, 1798025518187018868, NULL);
INSERT INTO vcon.user_account VALUES ('\xe2d794f011255b4b5ec6703a733f6684', '\x013a456b778f6ce27ea90baf954153319c7282871fad3c8ee5817f13e424dca7a840e398e36d6f5c22fbdc5f', '\x64879cc1cb8aee15a8cda634bd4634d0632821628cfcfba930e8f1accd51ea31', '\x0130cd376d98a4fdfd4c2d1ff089f171ca3b3a84898ae1d85e96b8f97dc8a52ab504adb3387731860c79091d7de9e29a538bbc10688ea39059bab4e2f1d59216', 1798025519741938631, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xbc7fe526cbf42e4a5e10e56d7e99fd970671299d94c9814adddd2423cd87742b', '\x01611cbdd76875ea3c59add92bfc417e72d1da3421865a8bbb24008217d1fe699aaea67b55448d0953f9f5d9d6', '\xbd37130c7cf08b02d6fd7a0b768c2903', NULL, 0, 1798025526172720000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xa357f32ba4863cb883bbbc5cfbf3c19a408836298b8b4999f296fdec31b70bf5', '\x01b70da7c9d101a3f18892b847efc533d217f8198b662d379ac24fae3e001d7fef49648a187d08ec49ab8070a0', '\x11a97a2714652d85baa8f5a3171a5398', NULL, 0, 1798025526185041000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xaa088cde16bc83f7924209e8497f66e4eb859f81bd77607d62ea81bceab33d9f', '\x01aeba7b115e1188d3b48ba103e800bf2a80201ddefd3ba012194e3ea586e6be04040a61cc3236c03ad75dfa50', '\x729f30932a279d0e069a7b3ea92cc9e6', NULL, 0, 1798025526197126000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x581e826cfcd49adf38e1de781ae47bcd97f442aadbc37c0059f484abd2415a38', '\x016904c4fb78191ff177c03fa097efa6076425f43a730e2dfdd0ff1cb90034aaff179688bfc5c6a89757bb9145', '\x49fd0a53e2a4a2928499a68f0294927d', NULL, 0, 1798025526209212000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x0c1972aff2c362dbecc5061845210c2f4fa78bca5787c5d3a2ee83bd6e1899e7', '\x01ed5b9ad56ffd301b4de49d75426207f6cf39e8e0f368f71fdd40f15040ccbff471c4c6d1208a418d854e5915', '\x62c010af7f76a1f66353deb257037a15', NULL, 0, 1798025526091845000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xc2596613f639600c954a5c0439e007eb0ae7f10aed99c0dd9656330d0603d197', '\x0122af6708177783f9dbe6518a0c52eddb44ec8037b1e5664de7438ab5e63cd1bcc90ba6122c63eadc7ca3a99e', '\x1de93a3ca480e2107b23d3ff0a85b1f3', NULL, 0, 1798025526106779000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xa6344c61a9ae6af225ff68f101b88c61e3916d130b481fb578768ca985e2aaf5', '\x013f8637df2244dda305b054a9e49c670478a23f464a0b27872933389f116f7516c735e1b7a52e51bc0656f425', NULL, 1798025526243932349, 0, 1798025526119953000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x0dbbf6f2ebe441bab7233e01aa16d464f3740c0f2a70042f5fe9186ace4034ad', '\x0110b2fc212117d77773be8381590b879c7dd75a05781c1b53521ed6cd56e3a3610bc56aa021ddced6e17bd633', NULL, 1798025526252665477, 0, 1798025526134571000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x65c76dc3c3391552d815b7be2921b526667864d75815216e96a351bf9bec0095', '\x01c182ddc42ba3bebc3bf9ccd05fb97a0ceae44f0b7e68cc61d0670fadd33d92a6b54bb91ecb08c26beeb889ef', '\xfbe5780470308b661c81ebbabc97d66a', NULL, 0, 1798025531603974000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x0a0af3920de371844cd5bcd86694d331b840a348cbcaccca0fb6a8e44fea3dc2', '\x01eb97722b4a9c23fbecfcc88c0a15bd7f87fc9ef0333c21b1b84c13a483657afece10afdb533dfbee506038da', NULL, 1798025526266543242, 1, 1798025526146514000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x8df44c05c1ce6d31369ea43c17203a02cd4a88dea69694d4b7d569a0e3f06c9c', '\x0116f4aa3862866fbff92f05be625c380d9699cbb118a4ed989adf8854e742b54db9e7dee3ff5ffd707b85c161', '\x04d1a56998053962ced6a3124a7536b4', NULL, 1, 1798025526159139000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xcd79036fb9a5c3a265010ab4d7db8ab479e9156e65d685ce200cad2a2583eb7a', '\x01b46f9485b49ddd7811ef174f3f8d195ab07ff2e9d0532663ad3fa02701650b82aba60ec2de58bab3c023b2bb', NULL, 1798025526475981516, 1, 1798025526318656000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x7b4a5e1461e9469df49d6d7770015335ab9bef311d5a90269ff9326a8fa3c0c3', '\x0109b412388daaabe454a9dcff766967d2c680a2782e75b5887ade0abe8fd2041e324208368687e57a20a67413', '\x1a01d75b6cb8fdb51605d1cb3414e594', NULL, 0, 1798025526344946000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x6113b7759e9f79cff8b45380ec11b58048b7080f4f03d4b3323d761508cde88f', '\x0139e0946ff7c1b8e2c59ba753c7667b0742b0e25ba8237ba31c307272f5886aada950ac6b878b6dfef0a5bb56', '\xb4069fe3bd4484ce485bc4d1efaf713b', NULL, 0, 1798025526356780000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x944e2fa4c5087ecae10e274814acecb3c32aa18ce601ecb87cfbf2e402487211', '\x01fe3f8ac9e4d9778e43279e0d27e2835bd681726a436b66d97f1525d9aa5e808a5f6282fd809022d79ce39867', '\xb3298117e31c841f050675d568a9cb11', NULL, 0, 1798025526369638000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x4e184a8d0c7773f570b8259713fdf6929fd16e0c57839b60f7d6e40ec1dd0cb5', '\x01de48cc5cc3428aafae8ca016c78b436bab22c8721c6947f426ebd6e82ebd0fc72140572218e491950abd07d9', '\x70c20cd6cea18bb4ecc0715604115bb2', NULL, 0, 1798025526390310000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xa50fa2245af9916f9ed3579b482c7c0f719fdd1b19b2a7f2eafd9290450d2a31', '\x0193946e66bf0accc32f6906c9ea38f6d75f6db3d48abfed8924c01dc622ae9f7b704a426857f8e9364e70c354', '\x63571e446c02320ab08e4352f9fe3980', NULL, 0, 1798025526404138000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x5b4d2e6bb5041f88ba88ac7f0b5dce915cca9e36787fab3fb32478dd63a5037a', '\x01ad171f29e1db46c5e37255bb66faf1c5d6c5654635ff8ce4a95b84a8bf32c0f70c9b9a5966c274c7e7a37b5d', '\xe79cdf277d4250fa0263366b5841593e', NULL, 0, 1798025526416910000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x582a69d7fe8c155112a996ccb4bb9b20d45d0a2aac237f98de9433684fb7278d', '\x01e5fa3db225043a06242ca6d4d06bddb9d8123936e603cb1555c9a2e500646e53ea0f8ee8d92d3dd626b5f54f', '\x798fa6e556f0d2600ea879aaf0c9be4a', NULL, 0, 1798025526286999000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xad832af68db16a6382700ad0fac2cfa112f2f0e21730a88d9cb8008398e718fe', '\x01a7fa7974ed7b7c347931325a630b293bb5090e0a9b11b757de7216aebbd8a13d1188a4473f10c3b255bf3f5b', '\x4f59cfec4ebebd2d667dc3d22f045783', NULL, 0, 1798025531618478000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x3b012dae0c3bea792d32bdfc54dbb5b937160c35b2ec575c32beeedbe697bc3e', '\x01aa7d42eb998a7f8abb0c4c7795d8e9689b04ee1dc7467b6254dfa31383aa63d4db410e7e7f4368287dcec4bc', '\xcc4438567a658c023ee678fedcee1709', NULL, 1, 1798025526332099000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x2bcf2c5059f9cf00363419aaa7730d65e3850a55dab93769cfb7b0b43652687b', '\x01e8b6263d0c1a9d2e7a1617973cc579bed762e5e18c01f74d770dd22a0f5b5936b0fb9ca23c5ebad0a43c5270', '\x7d31500a9efd0a676328aa04284d70a1', NULL, 0, 1798025531635534000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x096ec113db458478deffbb792c70244555f6cfa1599d6f4560012ccf8a48ac76', '\x01dbedc60413b0e9cc766b11c9e64a9567e17303ce66a5e3e4162da60160f480235a090e5e60d98684b01e319e', '\x2f8af4668076a91f8aecc274a9fbd564', NULL, 0, 1798025531647534000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x982f01610c789a681b7814b589c30668', '\xcd79036fb9a5c3a265010ab4d7db8ab479e9156e65d685ce200cad2a2583eb7a', '\x011678544a4976f540c375c80540addfa37c4be01c10a66c27815488c59732ddbeb73815aa', '\x01173ca2a64479efcc3e22208c0b44304bbb3f7de82d816b71699ef859b7', '\x01884e6c150a8fec273c881ed70affb024429a3e7b906db34b5151a2f246a76ecb3455679f', 1798025526318656000, 1798025526475981516, '\xdd85ccd78a780b2c', '\x01ff1923de44142bb5f282687dcade091087212e119113a8dbfa2149b0bbe6a822475cc91eb8e8d3e759c2a171f45472afcf0b046f94911980e6176082', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x6fe3b6a2712a2940d8907609331c928d', '\x3b012dae0c3bea792d32bdfc54dbb5b937160c35b2ec575c32beeedbe697bc3e', '\x011b8d33da53e031a039c7a0e079d7f355b4aa4e772d4a2ea5a330c845ee35a99401e2791a', '\x01fc148d74f8577579e70c136093a6472127f694bfab3d64c2638be732b3', '\x010b5f0cb180922d47309aeb59da30ae89ce6b9ac56bf2c3353c6e8e51858073debacc9d4e', 1798025526332099000, 1798025526498062000, '\xdd85ccd78a780b2c', '\x0101d6847c1659fe7bc6474da87a14bff1ebb7003395a1ff08f90b75093b42614e0c6713e9ba560b99e8f1858b2304942b2e95e43362dfa8b063f173f7', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x1a01d75b6cb8fdb51605d1cb3414e594', '\x7b4a5e1461e9469df49d6d7770015335ab9bef311d5a90269ff9326a8fa3c0c3', '\x01c27ce36eafa4b5f1b23412216b17b31212f3bfe4ab54722d22019a90a8cc08adda81df1c', '\x0169372b5373d441f899e6f089c269a533ebf93b3fbc3a63cb1e416c5f9a', '\x0130160c962044b999d966a49b54c1df02d491cfc2d5525577392552c82e99d9ca96b304a2', 1798025526344946000, NULL, '\xdd85ccd78a780b2c', '\x010407ab0932b7d23e797de12ba52bcb6be3f045691726a1fe3f52d690e0aae7387ffc114353ff63cab17f700af419f2eed293c2c9355b270be156ca8f', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xb4069fe3bd4484ce485bc4d1efaf713b', '\x6113b7759e9f79cff8b45380ec11b58048b7080f4f03d4b3323d761508cde88f', '\x010631a470a073841a900f0dd25be059b39b8dca24646306bc0fe0c59d459295b97a5620b2', '\x015d5590fd07e28f2c0c0478da5562667df77c4d55395fbca2eaf858b00c', '\x01c381e1819c22eced4245741128ec5808b2285c37351f76a6428e88210ee011820733386e', 1798025526356780000, NULL, '\xdd85ccd78a780b2c', '\x01c47643adbebd66277c48c1e1d305a48a4107f5013ba414070eaae20358e524d69027d0acd81c128c828216462dcca4884ea7594227c1182c21914c45', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xb3298117e31c841f050675d568a9cb11', '\x944e2fa4c5087ecae10e274814acecb3c32aa18ce601ecb87cfbf2e402487211', '\x012deb7bb8add3398b7e26809e72a8f15c4bc0bdd309102bf961b170fba262584ad598fa41', '\x016600ac6bf4f321f7eec435879568244c1ceea3728dd009bdc6ccba2a2a', '\x016812b49aeb85605c42e12fd7e8907a96cb5383d306bdd51a2f37bdc11d44529d4e9ef24e', 1798025526369638000, NULL, '\xdd85ccd78a780b2c', '\x0117e423ff3147819a3d0f8d50a83f4c3fc900753ff8b2abd91eb571eca579994d0188f04061282166109653585ff95b4103ab6ab8022b59be48eeaa2f', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x58f6d31bf0c8d1d397a024be198dc8e7', '\x0c1972aff2c362dbecc5061845210c2f4fa78bca5787c5d3a2ee83bd6e1899e7', '\x01d26f810480d32f7260256820753335d0ce6b0a5d48fa40f858fdd179d9b44e74c6aacc82', '\x01a1cb0b0c51c988e51e284fca795875f000f572ce46357110ed246d419a', '\x01081848c65add5c29daad8d166fd14c633a4b15ac2cbf352f3cf84fb089f08836abcb67a2', 1798025526091845000, 1798025526221994000, '\x93633502cb550bea', '\x01f79c876b2e647790a7e775cdad381cd8976fe99c2358ea1d1b37bc47b661f48a5826baec9f23177412c2f89274c26b4b379a8878c5d983ad3c6219eb', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xec5f66dd732e659910e04b60f2ae88d7', '\xc2596613f639600c954a5c0439e007eb0ae7f10aed99c0dd9656330d0603d197', '\x01216774199f3dd099b635192d3b7754b16aadc3cc601af3b88f3e9e0494597a0a011faea6', '\x01c29a991d1d4e9da806c56ff7b09cb518dd547d0253aaeece6d4953ad2c', '\x0193c5e859d7718cf0c4e372df6cc3ad073be54825a418c217c224d68e3a3520ad3ecf6b64', 1798025526106779000, 1798025526235322000, '\x93633502cb550bea', '\x01292cad4711f4b4310a2005e0c644449a6eee825c7ccc881fedebce6d03d06d169d2ea5d5bb7ef1c7f6a8ba709acf1febfb2c42c1f1fcf974befc18ac', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x9bc045784dcfcfec8bf6e2a6d309bf12', '\xa6344c61a9ae6af225ff68f101b88c61e3916d130b481fb578768ca985e2aaf5', '\x0159f862c4bc2604c54dbe90badc3a6eb67175bd28c5a13e51b532238b1c857366d3a26453', '\x01957e4b9841db8a382950c10a8d8edfb4170b6ede3a6a13988a701ac809', '\x011d9bc1f3e2e3b67a1f74935ab43f42faedf7322a5f9d9ffbfb37c19670741fefc1e15952', 1798025526119953000, 1798025526243932349, '\x93633502cb550bea', '\x01e7553180db1c704f6afb5a799cb2d2f1ea1b6602e258a17001fb3cbd5f4ad523fc0b34426413e324c4383e234b19839b080a123ee330e3da9656de5a', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xd74b3815b342617f11c899be7452ed87', '\x0dbbf6f2ebe441bab7233e01aa16d464f3740c0f2a70042f5fe9186ace4034ad', '\x013ce1252787eeeb678b5dbae4ae58374ef0c01deccac529df6fffc928590ba0feec5c1e77', '\x01d21ef9e3fd15caab9c964070bc20dd4d16d5aa118e00a5394a14e65e56', '\x019818d68449d33d763a3da92c4d057d5fb213ac19cb8198bccf67c7979eb556a3b4f94a3c', 1798025526134571000, 1798025526252665477, '\x93633502cb550bea', '\x013c277d3adf9553e329aee75dabb4715f99f416b001257b2c99280419a3bb2dd6337258e99f36a41453b784f143ff3b6b6f63f450d4b2fba339ba6da4', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x70c20cd6cea18bb4ecc0715604115bb2', '\x4e184a8d0c7773f570b8259713fdf6929fd16e0c57839b60f7d6e40ec1dd0cb5', '\x0196abca51534bcdda0427a1e87b729f109069535a417b4f419ff1b95a2cba6a1bd53b950a', '\x01a5db6fecf04e0e0661f80c63ebf07fb22a0f072bba94b09861cec38cf6', '\x01b7f3e0fbe8f936b9f9b79559692f91f36d213ab4f65d056c2804097dc85f4fc8160ef586', 1798025526390310000, NULL, '\xdd85ccd78a780b2c', '\x019aca3519d44658da6c278467b3b6deec5ac3b020199511339362810147f934676391272f1a54ac097d46bfaf2b564233995d42cb2a1d1b612caed9a5', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x63571e446c02320ab08e4352f9fe3980', '\xa50fa2245af9916f9ed3579b482c7c0f719fdd1b19b2a7f2eafd9290450d2a31', '\x01d949e56b1775435f16a99380672d25ba54a38be8ba3e4273a1b241c8148135492b922d4a', '\x01ae84f487fd0932d8ffcb8c47d4d5cd9e7dde7196e307303e794e0d9338', '\x01ea975f624fa58f4e06e7a1af0aa6b0d30797b7914230d3653f4d476b20ce42e4d747f0c0', 1798025526404138000, NULL, '\xdd85ccd78a780b2c', '\x0111ea13e79e69f5f96471f6eaec83f45a399404b1e64380dfe38fe309c180d0fd6378687d7500312b2d3795231a310c487819bf60bdb99400540ff810', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xe79cdf277d4250fa0263366b5841593e', '\x5b4d2e6bb5041f88ba88ac7f0b5dce915cca9e36787fab3fb32478dd63a5037a', '\x0164ceff0dae12d2e97b6605e603b45a4ee71b452048c207da51f101f981ccfed50e1c5863', '\x01ef79b7af46df0464969497a8fff233673b6b8846a84814b5dc85a5261d', '\x01e445bfa121b85c4f875b8195c332abf2ebcf3499ac9a966657068daf58d20920c4bf4a0a', 1798025526416910000, NULL, '\xdd85ccd78a780b2c', '\x01a4d80bccc84212ae8dc6864749c5fc80a497cf2d02223e14c3bde575dd56046484dda7afab19e9c8e6391ac543c7e9e60a5547d7ec3a21c75a5ffd88', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x798fa6e556f0d2600ea879aaf0c9be4a', '\x582a69d7fe8c155112a996ccb4bb9b20d45d0a2aac237f98de9433684fb7278d', '\x0193a8fce5667e6477660a028de57ec2df0a32dea573120e32a395a0cf1a78e97ee7d2891f', '\x0161e804caf71057cd0139cbc19e16e67ed897693965f88c01a5c102f897', '\x01dade4d5f869e274147450f5eacaaf130e74e0d16f911c590a31acac26db99fe9e5ab83a6', 1798025526430682000, NULL, '\xdd85ccd78a780b2c', '\x01fee8c62830ac58b1a9273df8bab8d0018875b4d8b61c8b85596ae9399ce830d92f552f68b67ff805077a8546f4ff6453c935852f92d9470409cfcaa9', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\xcc4438567a658c023ee678fedcee1709', '\x3b012dae0c3bea792d32bdfc54dbb5b937160c35b2ec575c32beeedbe697bc3e', '\x0177c98d3d237bb6480421932bbd67af008ff645c54ff40b0f1e1493697a5d2ff0a08342ae', '\x0178959f81c71df37d3efbc6ee4ddffdb207a313581eeee9fa63473083ef', '\x012c155ba31a5882795d3375968a816835f0500d736312fc14cfb18f78044c33672711d9e4', 1798025526498062000, NULL, '\xdd85ccd78a780b2c', '\x016fd864b058cc72c07251ded0614666c6d8fca6ea7ae536d74457007b5a60d640e4a0d27a2fd1084dceb01ca71c4d34f425ee60fb95f516887b8f9822', '\x3fe396cd567fd229cb9f5cf0ba9d1267', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xec009f41a4372d4dea270c86e418a535', '\x0a0af3920de371844cd5bcd86694d331b840a348cbcaccca0fb6a8e44fea3dc2', '\x01c574b0f9ce1f6bcb4d452f6627b85d65ed13e0d41c39730de18630a543555510cebe6d9f', '\x01312de590442ec12e02e43ef24711ce8835b64e7c0c067efee6ab0ca07b', '\x016d9b482fa6fb582ed1b1df21f760f96993881d827cfd1dff4e3972707869aab93ee7fb55', 1798025526146514000, 1798025526266543242, '\x93633502cb550bea', '\x01ab71be28ef493cdbd0cdce9b12b8fd24548a6f9e630102123ac3b781ad721f879af154cf61baeee6202d286a37f26fd51475035648ad647d60404ab5', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x04d1a56998053962ced6a3124a7536b4', '\x8df44c05c1ce6d31369ea43c17203a02cd4a88dea69694d4b7d569a0e3f06c9c', '\x01882fcb8becf6c9af039a463edd70a1e29f7fc0f4c49fb8b20bf3df77d34e76f11b4f3800', '\x0147d486ab298c3b86ad4a848646c3f5f71eb409d8a01d75e5f2aa046bb5', '\x010d8e1234e3811de2df07275833e0870dc55ded85b27f345d5cac8361f1e223d8f304c0b8', 1798025526159139000, NULL, '\x93633502cb550bea', '\x018c6efa2dfabff247f9866b1a1c45c387230a271ccc1edae3f5d3d9e5f1afd23cb4c553c8032486f4609b22ddad0ef5a975c28e8116bd1bdd8b53093d', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xbd37130c7cf08b02d6fd7a0b768c2903', '\xbc7fe526cbf42e4a5e10e56d7e99fd970671299d94c9814adddd2423cd87742b', '\x016234bf8349f7b587b8c9771e46af7e9fa72030485f90600e73f1752acaf8ae6c5a05160a', '\x0170a62d4730b54e58123717f896afdc83f40a2aeafdb863cd6c0d6a18ae', '\x01aa1005fc89aa3b54ff279f46eeaf9f62438975f94eef522cdc2fd86d843382fc54551f3e', 1798025526172720000, NULL, '\x93633502cb550bea', '\x01a19de22cc82835fecb44056f41c878df67a98d9800d50d4daeeead5ce39a58c13b33ab04140d7de1cb819ec9473fbfaf67f4964ac1f7588cd4be15d8', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x11a97a2714652d85baa8f5a3171a5398', '\xa357f32ba4863cb883bbbc5cfbf3c19a408836298b8b4999f296fdec31b70bf5', '\x01e312ce1f6d21f7a2f1310711b5f80b24ee391ffb21178a3e9d2bec9ceb8b8e806d94311e', '\x0164e2300dae15f45534f395eadf5ed3d54224dba52186dfb29a01a1513c', '\x01b13632078a2fb7dab2a944348810272c1222f2bad3b7d1267c2ef555458c8dc643690a04', 1798025526185041000, NULL, '\x93633502cb550bea', '\x01541bbe7108f730b7ede8be780af8fc865148bb4f5808bf3dab8acfc51f8eb7d86dfac92da86574283f57645976ed754feaab2476207b227abf622db2', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x729f30932a279d0e069a7b3ea92cc9e6', '\xaa088cde16bc83f7924209e8497f66e4eb859f81bd77607d62ea81bceab33d9f', '\x01675bc619d60f5d60fdf3e1eb10b541140bce378ed45205c514ba785fa9f46991adfdf5ac', '\x01b71c1cb73cd7eeda3407be0975d12280233a1e50bd4941033157bb35ad', '\x01b447ef7c2c62e10ab27500be64f8980a77787c5d442f8bd010cff62c4b467d2061054c60', 1798025526197126000, NULL, '\x93633502cb550bea', '\x01c0492ae030d58ababb0995e21c6c6525400e0947a9eeb45a6fa3a56b975c18ac5240f2fa70d6e8095564aaed957d036774e2fca4d64774297b99f441', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x49fd0a53e2a4a2928499a68f0294927d', '\x581e826cfcd49adf38e1de781ae47bcd97f442aadbc37c0059f484abd2415a38', '\x01738844db37c9cfced6a66e97164b36c3e2c33bfe756fe40a997500cea82fb71c222246ad', '\x01bd160ebb46b1e77c51bde91876f89884ce1d8225ff06eb7eb37977b704', '\x01da3f31a55dc6b0c2d4bee3ce4959b9b460eeaeef6432024d32711e5a923799f69161af87', 1798025526209212000, NULL, '\x93633502cb550bea', '\x0175e71c75568f08b885d21a2ca806bba05e5a51466f62796aacbe43b827597f609de17b01642c52d5cf9b793653ae98573eac6a9a2aa7130393509411', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x62c010af7f76a1f66353deb257037a15', '\x0c1972aff2c362dbecc5061845210c2f4fa78bca5787c5d3a2ee83bd6e1899e7', '\x01318687d17b0ce0addc9877eed0c797ac7b746f52e51caa5ecfca51e128fda2e3288df350', '\x01e903e34e392a506eacd441843ca7ffacd91b76af1a5c118f846a0483f0', '\x0183fc3eabbdd916480cd9c2613681ba7f6506c6aacfc5bfbad7d75abe1061d83138bb2c2b', 1798025526221994000, NULL, '\x93633502cb550bea', '\x0134b46630f591208d8785c31845197efb468c0b5128dd84dc0fb47efd53f8b96e0cbff6e4dbfbe1fb8735db35cf12ddd9c87950cc6b902bd11030282c', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x1de93a3ca480e2107b23d3ff0a85b1f3', '\xc2596613f639600c954a5c0439e007eb0ae7f10aed99c0dd9656330d0603d197', '\x017931a543b72d19269706a6e7f5003dde6af079afa09571e42b836a5ba19a0c3434d0ef63', '\x018fb57388240cc48dbfc73d10dac08cb886b6663e1ecaff7e04daccfed5', '\x018a03ba30cead71ec9834b3826cb78dc644215a46be9701e2073be1e500251550baed584f', 1798025526235322000, NULL, '\x93633502cb550bea', '\x01ae0a5de27dafdff639165b8f3e62edec22449616ddaca004da3b295088984993c51fb9a47dae55a0698a1264bb29c20d4a87e355913be303f49afe9c', '\x6c36cc95e9fa50bf41b8e3050fb073c0', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\xfbe5780470308b661c81ebbabc97d66a', '\x65c76dc3c3391552d815b7be2921b526667864d75815216e96a351bf9bec0095', '\x014523a06789566514a92b1a96b2fd05312fe728020cfadceeda08a308546c7e59caad019b', '\x012a9bb0f6b221697fd1b28d5d356e23d7790a89501c8bd1e556cbba1f21', '\x01f28d2add69b10dec07911cf8dcff65eaf4b263f4bc7dd3d2f78ec86e67834dca8c6e96f2', 1798025531603974000, NULL, '\x93633502cb550bea', '\x0195941873e080fb03496c795912d2c6d3e0130d5edf1e12da8a0ffb4231c0f2e0361d9bae8e86a22fe449cd995722026a0c4680bfb60f833d6493e842', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd2cb94c1efa568a59a156437e807af15', '\x4f59cfec4ebebd2d667dc3d22f045783', '\xad832af68db16a6382700ad0fac2cfa112f2f0e21730a88d9cb8008398e718fe', '\x017b229653dec0b03c37236ee6297ce5d2effc46d026c1d0783799656003ee26488e887e14', '\x01570d75ff489b181ce891e7d6abc2f39046448d4c82de4cc5f807b76839', '\x01b385af9a9f06d31532d9b2848a728a455ec976a2410ce75df4e129bafb683273f0728e8b', 1798025531618478000, NULL, '\x93633502cb550bea', '\x016248f7d908ae9bad7609eed0310bd027079a333ec85e000ebe87ecaa93bde1695afcf39b8cda2de4858ed777c0e391ea436ec44d7c4273677d4af382', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x7d31500a9efd0a676328aa04284d70a1', '\x2bcf2c5059f9cf00363419aaa7730d65e3850a55dab93769cfb7b0b43652687b', '\x016532d407c91b4747ecd90df876c0e3a2e38123c356102814c6cf6780cc29210f16e0da27', '\x01ab492a64b001d97c4e227305a47d03ecb4d40447d429f8391164a01ec8', '\x0124989a5b7db42e5b7c0c99879b365481120a074d1475da778add1c5ea352941d437526fa', 1798025531635534000, NULL, '\xdd85ccd78a780b2c', '\x01a480073ec58a7c13fc741b39388480b3a35c08ba896d66b8bf07bcad74a5504978ce97c813016048686bb8e5548ed903bdda64e90c172ce1392fd6c6', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xb2133c08df3d889aa31b3c104c0fcf3c', '\x2f8af4668076a91f8aecc274a9fbd564', '\x096ec113db458478deffbb792c70244555f6cfa1599d6f4560012ccf8a48ac76', '\x017862a493f1436bb433d2af16df334ffaf64efe7c7eb6c352952d608604a9aed5499a34f5', '\x0173b0392350a2e77c294c48c44a7507732ce00723b5b210cbaefe07ed6c', '\x01ba2eeb8a76c9065bf95e16b3eb6bc7cb84201612691b7ac6ff93525804ac0a9d2ca3185f', 1798025531647534000, NULL, '\xdd85ccd78a780b2c', '\x01180ed62d8f30be1f480f3f91b03f8bdd29b87006e393b5717b0e1778f373df9c4af8f5d72aa99be9c278ae43498c74d8aeee01b656e73540377b180d', NULL, NULL, NULL, 56);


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


