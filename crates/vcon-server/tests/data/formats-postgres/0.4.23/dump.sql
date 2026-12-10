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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-10T18:29:25.08044Z', 'cli', 'tenant_create', '\x6056c6efc6f7c0a46b7d75f9dc8d440971d3eb81e7fc0707f330c2db4a42552e', '\x01bc20cc6e55cbabb94cf3629de15014639e3a1e4fda56a6cc94775180bf7c233f53b01f935cff2ec05d63cfa4e4e0fef55ec92dee98062e938b1f9c60', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 0, '\x195a440ccb917e1044dc3b7d4b970289104d4743ab3c5d7eb13c2c17a208a6c6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-10T18:29:26.641881Z', 'cli', 'key_create', '\x5001a70e1e01cf3cc901cbdbaf554d15a1778d52df0b007ee3cf2aabe611febb', '\x01707999a28964d73d003518556c12810395571645c2cd65b8db20c930ed00ed621785a492d532a26b6084435b', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 1, '\xfbaba8e9bc0adaf78b546121474b29bfcb6f9e924f305f240eeb6743c5af247f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-10T18:29:28.194657Z', 'cli', 'key_create', '\xf278f18fb62a468efb037ce92df9f88d3c31072f08a90ef031e56128b7c30d34', '\x011860fc3ef2c129155114de6ed85a73d9f3a8bf9c1ab37eb9130717c238ba8287e38876dfd67d43d70db3e161', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 2, '\x63f7a30e54fd04d64b670bc468fdf840118c9588694e736d4bb6adebe39283d1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-10T18:29:29.755214Z', 'cli', 'tenant_create', '\xd1a4d14260c22db2c82ed99cccca4846c47d231bfeabf2d567b6f166c4c3e8ee', '\x015e0a9e0d80750028fa278726b6ea9d1a2ea698ab9f9c25fe12d337e090d51e3fce246e9279d2f92ce091b7ef0ce01e5660843854346740d3512f264a', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 3, '\x0a77065b809e43e00254363c795addeeb0eebcffaf842869ee6dd342fa655d83', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-10T18:29:31.298712Z', 'cli', 'key_create', '\xa4ffe25bb4984756091f146afb3f9505091d3bd7b17ec3fb5eff0b5d8b05d377', '\x016dce13e15e94ddb446ad2d6c526420ab46b1f42cf87064ece5ef7a751b81b77b0da8bb33d56c25ce129cf729', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 4, '\xde166817b49fcff22aab9056032248f48545b361e5b8dfc4897786bab1c3ba33', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-10T18:29:32.898576Z', 'cli', 'key_create', '\xc044383963e3477145198e1a53b8765c3e9f262818885d27136e49b3431c6b61', '\x01e8bec148c9c2cbec1ea9d07c64da6b7b298926f124cb1a2897dea15820428281b3b5e916470b8f1c169db5bf', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 5, '\x7ee891b7faa97f4a138953c9d8aeba68574dbde970a373ae08ad1c00e649d9fa', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-10T18:29:34.519222Z', 'cli', 'key_create', '\x3cdc9f51ac5ed480c74d368d3143ff4b856dafbcef73c9b415022618030ceb37', '\x01fc9407fc975f08a06c37a3dbf6d0c9fcbe816ef8e9deaf0af9fb8bf0e7cf7a11c8ee951cfb8d8266fafc4067', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 6, '\x08b7b7f58e7fcf60dc9ad959f3dc2f9ed12bccf4a991fc3decd2502bca9e924f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-10T18:29:36.890898Z', 'cli', 'user_add', '\xdf8e2f0b3b8a6d60efae17dde0fa17b162c6f35aec03e76eadbe3b9de3ea280f', '\x0135bf7c82b0f338e2fb76fb931af065d380f3431371fc3377e71f9b239fbd6eb37c860a97466bcd85014c060e6ae395077f5cbe0a0ad6662668cedd74', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 7, '\x58390ae9568cb7ef030316824b143d2184fae3a3c912e54b5d3a93b402f66c93', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-10T18:29:38.399532Z', 'cli', 'user_add', '\xa305ee758e45231d6b1950b548e6f94a65800bb3db8be2d6b5d93b687025fe81', '\x012e6b7abe30a3e443e8308fe948073682f95828a56457b05216e5ca1dcf2ce7d94911d544b90709396e91d84ba6669cbaacbac0d795f75cebf9e439bb', NULL, 201, 1, false, '\x29a7ecd987dfa8c3', 8, '\x0045a70073b94d538113ce1d55e2a23136741470114f18851dbd2518dac177b0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-10T18:29:39.967526Z', 'cli', 'membership_grant', '\xe7210d1425abd83b2fe8762c890bb000523e0fac550b3e6266ee5ae7413c0278', '\x014aac8978164becfe6cf31973370e913e93a12fffa2a1854ed92bef535ee429d93987505fd7c35bf6bc5f0817c5659b6b050642f214d027ca2decb34ac0663fbfe29cf88be1bfdf4b06ad51368f74322740a8affa8a7d47109844c90d8a28dd5a6eb7bc87', NULL, 200, 1, false, '\x29a7ecd987dfa8c3', 9, '\x2d3fb7d74d1412007dc7b59b84044ba5d08d79348aacebc11c22da377f5c7c9e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-10T18:29:41.601958Z', 'cli', 'membership_grant', '\x6a16d9af008d719e5c676a98e005b36e92f61ee3fd96f2e14ca079d11529530d', '\x017dcc8e258a3109e6ebac90c2818c88c14815a5420ff35517d6c13d9ace5cdfd41ddfdc983009d50d108fd0f4a317e3cf6a35b04a1e603359aa0da1dfd8782fe2559c65331536042b2a6c25340b078b32e8c263b1c05940cd165879d5c2ebc9e351f06e8266', NULL, 200, 1, false, '\x29a7ecd987dfa8c3', 10, '\x1c7042a02ef9ff188e555ddb0e571d4d812fa74c0f2a439210ddb316928e2c1a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-10T18:29:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x29a7ecd987dfa8c3', 11, '\xbbeacf611e00dcb1c2958601316ff7bb81f71e3281f8a6bc20f1d164c2f0ee5f', NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x29a7ecd987dfa8c3', 1, '\x018294c13e70021942ae0f43feb6d6d83d6bf59acb7e44589c491837c28e3cc2164e628a769e85028df8160f995074b39707baafdf52211227052a94ad');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xe415c813eaeb581c', '\xabc7515a639ca277f09d390308266058', '\xa81f2dc80f207ba19bcb33aa6d97c80420e0a8a0b87bae499d54004040e56aee', '\x014e37436a8c1e598ef1985e893af929e9129331aeb737ed6742a368510022b58b', '\x011aee19519cb7f88deee893021ed8b9aee1fa46d04222829db0e5893d5df6ce3fb5abdcc0cb03e3a0b96d85', 1796927368194657000, NULL, 1804703368000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xa48b59d1bc266a09', '\xd92a3b070fe9a2a356451b6172e3243a', '\xc6ea6a148ec900ce98d123fa5dde2842e999da6d8f3a39fc8cb7c85a6055c619', '\x01c475488a7b5e64a2e09ee5da18b7067dfafb5c4909d53128c683e4181dd62bec', '\x010914d5ff7ada75fa39b44c4d1285b0511f37e24110aae38378aa14e77ef4046de7d2f1a202691805a5f27e', 1796927372898576000, NULL, 1804703372000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xe00f31cfbf75afb8', NULL, '\xac287d31758eeb9209e1fbdc8004b781ae314411703ff1eb814d036f0bb01a7f', '\x0196cd58c06ec688a4d7f8d3e2f0b04fa978fe57de0663119789a12ba4a0ef7cfe51', '\x019aa883e11c72b9cc808e89485fff68be0d612304fd9a73ed019e50e3291674', 1796927374519222000, NULL, 1804703374000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xf800e6d4b9e20816', '\xabc7515a639ca277f09d390308266058', '\xded44ef57763d0e1bd711a9e5cfb779538d94b33be80c0cecce3d599f5147751', '\x01a86270bdeaf8b2d623cd222d24fcf3e0f06a139da381d3ed9afb9133c209ba7aa2d364bf1586a4e5758887c55717cdfb5235f2a59d0b9473bf', '\x0118134e2401b6e8c1ff9146d220b65fe57b421bf59127afeaab95f5761db1066b44fb633236adb3dd79033501ea', 1796927366641881000, NULL, 1804703366000000000, 1796927340000000000);
INSERT INTO vcon.api_key VALUES ('\x1146828caf5f454c', '\xd92a3b070fe9a2a356451b6172e3243a', '\xd3eda49e56f594bbb5c2ffa1cb846cae6fec40212bee43a22467c353132ee95e', '\x01cc30a022b48b4a91a1f45cd57f0968d5e68f7175debeac35937f70096bd6edcce33c85378f46865aab7877aef6f123d9370ac7a19be2268106', '\x01ef2290453d35d72d49f02d9cec994b962c0ee0f5f2894a015f8dab00c87e1ec5344e92014551ec61d2ea730f79', 1796927371298712000, NULL, 1804703371000000000, 1796927340000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 2, '2026-12-10T18:29:26.647353Z', 'cli', 'key_create', '\xb506ae1c9eef152ae55debb7f11a6fde3880c9322b3b69cac6b087d5ec220149', '\x01bc17afff4b183748917ed96620481bf84e8d11083ac429741be2b417755e404438f24f996f2000416a36461d', NULL, 201, 1, false, '\x4f010b0ea09b4e7f', 0, '\x609827f2e803510ae7f3dd3fa3e41a3862834f5067ac544c003fbefb97584663', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 4, '2026-12-10T18:29:28.200262Z', 'cli', 'key_create', '\xea12e4b4cd4f2e1c1980c5d9fec1963916433455cefaa5421a6a9121712c1169', '\x012ef8edbbfa39fa173ebc8d980e795415e40a3f4b79ff7fefa3c441f2a72edfc57caef3bb3efc157db2a4f435', NULL, 201, 1, false, '\x4f010b0ea09b4e7f', 1, '\x79a6ef542e438a5af19ed426454af047ff5bd5bae8ac44fddedfb493e581d4f1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 6, '2026-12-10T18:29:31.304116Z', 'cli', 'key_create', '\x9a3288049e01c86334a298084aeb9e25d6140b3cca86ff0b5ad1b895ea8d62b9', '\x01ac21e61ab879dbad5572a68069e1be01e66d2bb2ea65f27f0f661dafdfad86ec00815a453a703f7844628d78', NULL, 201, 1, false, '\xa7713f290b03716f', 0, '\x818fb113e333eca80fe6c5378e814ee03cd5f95cf0224b28347849471fa1b9b6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 8, '2026-12-10T18:29:32.903953Z', 'cli', 'key_create', '\xbe04c95f5dc3d98a8ea7a69054c09f96c1614f16c8a33406ca8de459c39463a7', '\x013a934bac8402d8917182ce2bb40005d42cd0c44b5a473e38970381bc1f68a3f57e976d8d84a95516b8811b4a', NULL, 201, 1, false, '\xa7713f290b03716f', 1, '\xe16c816167e181d200c54de29799b318ab20af2ddb15d1ec0706efdfacdb199d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 10, '2026-12-10T18:29:39.974761Z', 'cli', 'membership_grant', '\x8b6d447947cf0786c836add69320fe9c397c69c0dca4dc5ebae33f084d2e94cb', '\x01ecc85b3bed3010c852b61a73ea57c6e6eef1b32b5ce9911a20993caa4ee265230c68e98849c742747119527e578788b4716769f7f4fd3c2c101dabc8ea295b0b6165f99d346f0ea04b2b18f51ab117b4f048aec05be06c6ff26393f3352a8ce64d20ab60', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 2, '\x6a6e26ba88c0c1e803d0090da725c3d08bbb09a9bfb63a105932093517616e6a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 12, '2026-12-10T18:29:41.6097Z', 'cli', 'membership_grant', '\x4985acab7c2528e5b591ccbc125919f19a653f20c84eea0f983851b8cca703cf', '\x0194417247e223d05737111db840cff87a30a7508a7ebd3e2bda79a0da5494fc09c19e1a55950346d90e4538cad9a29c77ec038e24b561cfa7f10d06bf91c97ab259fa48df10091f10db74d3f4c0e7b2ee64033660e24388fd5eb6b88a554f71b58022ee82f5', NULL, 200, 1, false, '\xa7713f290b03716f', 2, '\x75e0fb87ef49ca4fef6da608bde227a873feddcb5281f8c2247c014c41e990cd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 14, '2026-12-10T18:29:43.660576Z', 'f800e6d4b9e20816', 'create', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x0128acbd9f20fbed239bef269c826ac7c2ba5974f8191626d30f76ffe76a57b1486945c7e7e48593134dab0387d592cac55c9734578c61d6101e34220bc179d4ec', 'f665b3e1cc153ff8d97eb10ebf8b0e7f', 201, 1, false, '\x4f010b0ea09b4e7f', 3, '\x2bdc1ec686214e5960e7ff1db37fc4ae80368f4dbe9638e2cb8ee431bbbdedb9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 16, '2026-12-10T18:29:43.672478Z', 'f800e6d4b9e20816', 'create', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x01ea047d204646af6e92ad61e4b5e4d7c45c7beef270b3d38d1c637dfe3ea3e8e02b3b212f8f9d7c1232ab64af4636a08171a323e5e10959061cc35541c8fe6400', 'e4372bb0596fa637be9e3666fba1052f', 201, 1, false, '\x4f010b0ea09b4e7f', 4, '\x0eadfc085cbb27942462fcefe5151ad1e470024f76a5f118bf506408d16ae38d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 18, '2026-12-10T18:29:43.681243Z', 'f800e6d4b9e20816', 'create', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x0171f80964b4103d49c21f783f0e06126e23a84046942b75b131823cdc0934d8e5cb2566ff636b6d6dc9c02d1ac599fc028c59275e500bb28a59e41de954dab2d7', '4d69f4f5c28d226b621b33044bcb7c8d', 201, 1, false, '\x4f010b0ea09b4e7f', 5, '\xfabdc136d12b8baf801f2983ba1850df250b2783c4ea6f09ed1fe558e9ed9bff', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 20, '2026-12-10T18:29:43.690059Z', 'f800e6d4b9e20816', 'create', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x01b425f1c9644367c25ad8664f28010e59b10634bb0d16278fefc10a648d029929fa80b5517f288d6175f2e55e71b5a43f69bf51cb7a02276ed0e0b38fc5375902', '235dea6c01581ddaac57a5404fb91327', 201, 1, false, '\x4f010b0ea09b4e7f', 6, '\x360196562a651432447d84784ce93e79a03f2b464265af2253427fa412f92d0d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 22, '2026-12-10T18:29:43.70008Z', 'f800e6d4b9e20816', 'create', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x01b14dfd9db620e2eaab8eed096bbfb1e5c21a33bad006006a6d566d1fdd10a76b6d8d3155e9ac9f3e19de4c802964ab74aa24be006406aaf7ddc04a7f18c2a23a', 'aa55a3b56f70b8fdf0110a6f7f5f2306', 201, 1, false, '\x4f010b0ea09b4e7f', 7, '\xc0720676faba43b66d6b3303872ab2bc291ac1404e7c3ecbf686bd9099d36212', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 24, '2026-12-10T18:29:43.71181Z', 'f800e6d4b9e20816', 'create', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x0178b5fc977fb1ff6af51faf664fe1cfc5b6fcbd8d6b21d6983667407a0be9e5ba01e15ce442d64f0aca8a72134bb24b765f4dc5c83a177395de332cc98eefbbae', '0ba738cd6dc2b0bd40421d014efe6892', 201, 1, false, '\x4f010b0ea09b4e7f', 8, '\x69f7435af002c661fe215ae9d058a9d621d54408e4a2897278a82883bf239a67', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 26, '2026-12-10T18:29:43.721121Z', 'f800e6d4b9e20816', 'create', '\x385553487c72c1968af7ea30e17492f9a09ff40372b44f7781f2edb21aa9ca75', '\x016518ad7b29df221b656f1e2c8f4dd3c09420f25cb9eec4c8d1a5c3358543935dac1854589c264119d912a901f8ecf8ba8ddfdbf39c4a5cd72fada3efbe6d0115', '438fa9cb64add1c0476750af5e2af0f8', 201, 1, false, '\x4f010b0ea09b4e7f', 9, '\xdf8b144e29db74238788c2b7d4163fee0f75f310f30a7b851b5dd75424e45f15', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 28, '2026-12-10T18:29:43.729644Z', 'f800e6d4b9e20816', 'create', '\xe06f51307bb77eecb0d6870bc64c6f5535623ad0187f6bf583c4a8f0e7ab5fbe', '\x01f4d069782882922453d6d0a7b85ce626b701a48048ea579286d3cb6e549e172cb993437e7762a11ac2c046082b79cb05b8bb809ed086e5650635a3ef51ffb596', '4d0e785219590ea26f7cbb7389646bf3', 201, 1, false, '\x4f010b0ea09b4e7f', 10, '\x3b8bb61d42422963becb3cf65a57c2d8b77d7fbe1769cb00e9a21872f2e9b548', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 30, '2026-12-10T18:29:43.737882Z', 'f800e6d4b9e20816', 'create', '\x4b690be72627da6837f95180e3fd08a4228d001f70dcd3058390a3d862bb07d4', '\x01e11aebebe4776ef89544508d89f4df418eaed017c47253fa2276f6c360b2ce657b283bb42ada904c9079ce5fe6a7bb5cd2e5f418cbea58d78c4355ae5abc31b0', '3dd4c0b34a893fecc5eeadb2a21d6799', 201, 1, false, '\x4f010b0ea09b4e7f', 11, '\xc245d90d93acdfaac85b7011b8ef32c479f852d89232a9dd541b052c7524b481', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 32, '2026-12-10T18:29:43.746111Z', 'f800e6d4b9e20816', 'create', '\x0a52a38145c8aeb082f8d2947cc96bc24d857ff56cbfbe89e9dcda24cc595639', '\x01a37425d2dc21d1684954d88c9cdc772c7c346ab75ec300939d84bbd1dc4dcc4ace341708cc72bf86b2c717265baee51fe84c60f6874e3dae6f7d6dcd5e71fac9', '2dfb23af0c00fb3fbd71c0b5727e4b80', 201, 1, false, '\x4f010b0ea09b4e7f', 12, '\xbd8062afbb43256fb8787718ac80d31d8374d5b66f77ef419fc69207b7428c7b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 34, '2026-12-10T18:29:43.754645Z', 'f800e6d4b9e20816', 'replace', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x01e95380aa9b217e1889266c805dc223ba501013820f1db35b1411b2dd6a460b60f7488a587550c82a7cb44e4e7c4eed7c778510d8efe24ef5e6bfb5331e51e75f', '98a84c70abf2f6deb7cf44568968036a', 200, 1, false, '\x4f010b0ea09b4e7f', 13, '\x02c020456fe784da35333a45a333337d4772a1af04e7bfde34e653aadaacb927', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 36, '2026-12-10T18:29:43.764473Z', 'f800e6d4b9e20816', 'replace', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x01663e279880d373ef4ca1c6fcbd4795b4b8fab670d3706422017ad578676ae41ae0cba0d76220fc8edbc5175e339e3096470b887845a0634ad1cfd715e1e8b664', '318d3f4ee81bea2a07d437d9ea3cda5f', 200, 1, false, '\x4f010b0ea09b4e7f', 14, '\x050513976ef8c8ac689146e1845edeaad92b78868e86a273068b8374c0bec01c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 38, '2026-12-10T18:29:43.769159Z', 'f800e6d4b9e20816', 'delete', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x01650f9e7464b93b89946ec1e9f2e7eab335d0b44580fe627680746b3f7aeef534e47b2ffe5dccedcf7d60e74b4687b695ff47f1e7f88822cd5e8307eb3e9e87d6', NULL, 204, 1, false, '\x4f010b0ea09b4e7f', 15, '\x094e175b51552c9b73138a29c4266100bcf61134d8c2d28762f2fc53b336c2f6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 40, '2026-12-10T18:29:43.774686Z', 'f800e6d4b9e20816', 'delete', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x01d620012692f6a374546660d4edf6ae739957201c123d7b8556c5059f8763ee5817af566c70932d964795b15e3d31a83e6cae7cf73d68aa932ab06329779f0115', NULL, 204, 1, false, '\x4f010b0ea09b4e7f', 16, '\x7e14260f6fabae2b2f229f97c360d8a18f099e5dd249a4ccc7e3603f3a4acbc5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 42, '2026-12-10T18:29:43.779626Z', 'f800e6d4b9e20816', 'hold', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x01ffc188f7c1b1326cd526d61d118cb1bdc97866b92957b107f2feb5f40e500ebffebb6bbada3f7168fac9d31542c80ea6c2eb4f7e8c17fe0975ade78393dd1441', NULL, 204, 1, false, '\x4f010b0ea09b4e7f', 17, '\xd25f4bceacaa03293a32a947ced7d7b5f381bf690759ce24aa8bcf6026a7c9f6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 44, '2026-12-10T18:29:43.78328Z', 'f800e6d4b9e20816', 'delete', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x016020dbe2b162dfa2f04e421c42edaa42a934d3ba1d28007b90c6449f5011cd82963bf9d43d5ecacba2d1f63bc97749850b60d3efba2ad1e585f6faf56e142ca8', NULL, 204, 1, false, '\x4f010b0ea09b4e7f', 18, '\xf279b94ee11c2306c1cd8097a009bb0380b9fa733729654faf6e3067d308eb98', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 46, '2026-12-10T18:29:43.78811Z', 'f800e6d4b9e20816', 'hold', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x014e6c852e714d79aba376f1fe0be234f3873685e10fae4f83efa90c52a220d2818e9e35310328d886fc51eb1307a3f846d088c52072deb88db3a555c28c2ea6c2', NULL, 204, 1, false, '\x4f010b0ea09b4e7f', 19, '\x80e1b3e876f1a8cf7add5fdd198df7b2ca444fedb37933154176f1de3b80caa0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 48, '2026-12-10T18:29:43.796403Z', '1146828caf5f454c', 'create', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x01c31456549a4f7f67b88b4ef9ce9334160e4a0afeec92336d3ca675efc6dc62bd5ddd29f4a82e88d93bfa417bc776e78fd81c4b6e824ca32b83f9da286e50353f', 'beae70489c430c049ea6cd9891744a12', 201, 1, false, '\xa7713f290b03716f', 3, '\x4ed5e5a26707e730678b3070845b2a3a08b9b46190eb75d0386f22a3e7544d6d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 50, '2026-12-10T18:29:43.805681Z', '1146828caf5f454c', 'create', '\xabec4a7c6e474627cd9c95c85173d75424493f810f763feceef29bca8a45bc32', '\x01dd6db5d88a5b03bd75ce35bb21154b516369826271822a75ba304610a2069d8243b04ae98a7bb0a7a6d46706fd3f154cfd4884bba6a957ac47cf3c4faccc09ce', 'f22621ac7b7123685e68329ad90823f9', 201, 1, false, '\xa7713f290b03716f', 4, '\x5800133fdaa2dc6698008f2a29b9df1c9cd77899f8178bf34c22e3d017fc3be0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 52, '2026-12-10T18:29:43.815209Z', '1146828caf5f454c', 'create', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x0180663e5feec54d4de37cd0c2dda0e0addfe80097cd5e6280c882e915c57ad71e6ca55bfbe729120327d8320ca3710debcc60a84ee24c1348e759a4535935e26c', '3e7b8f332e43d28a4072f885e5d6f6a7', 201, 1, false, '\xa7713f290b03716f', 5, '\x0c38dde6d8c60ff4080d33b9cfc6e38937878eae59e28c1991e1307e93088aed', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 54, '2026-12-10T18:29:43.823612Z', '1146828caf5f454c', 'create', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x017a33091210cb22d30656ce1ffc1a34f38311596ea99dc569fb3e58f7688541cced9f87d71b9918122b8cea1f6229aa0b8eb19d03142671ee8364fad1f5b10327', 'cf2960911cc2da66e3d9f5186ecda6da', 201, 1, false, '\xa7713f290b03716f', 6, '\x4f824c9d222fd802eaf32e763713c4c671bb69442f2e5597bae68ad3b4d4e9a0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 56, '2026-12-10T18:29:43.831746Z', '1146828caf5f454c', 'create', '\x1fba92f81b1f4adea180b6b541102ca86cb27e2586ba28a41e820b3e16fad13a', '\x01948e6d3564ef41b68d5902a9a819a36e47a6b28ebe7b4ebc5f9bc7b6a488c17382cbe23ecf0a633165b5031eba43d6706bdb301fdda49e768fc44f45881cbdc8', '41502726da8199d3331543927f20357a', 201, 1, false, '\xa7713f290b03716f', 7, '\x3b9ad5f6fa405ffd9083d239aa756a11e22e7a9ef048de9ba293de2d78eac6c4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 58, '2026-12-10T18:29:43.83973Z', '1146828caf5f454c', 'create', '\x54a632dad2c6d50f5426dc03aba866e7d8bcc3d403f781ca333fb362994911d9', '\x019ae054321a818b69c8d67da83e05014872be775486876fe070eae3549e5cd2491c800e1b64102b339c7a482d3fb95f6248215f4b3c47eafb26fa836cdaac44a6', '48b2523f865da5a39b4ce40764d1c9d1', 201, 1, false, '\xa7713f290b03716f', 8, '\x9e4a99a3e9b2f9336fd553a149808e634848996c4fc034882fe76376ddfbf297', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 60, '2026-12-10T18:29:43.847688Z', '1146828caf5f454c', 'create', '\x4d663fccaaffabd9009b5ae4aa9ddadf5869b8f74e0383b23b93f942e2432e49', '\x0186b4ba8809cba131c9578f49fec8b74728308aff3abf399ee579f6eb2d6182e8b2ad9cb41527801a5aab409da109c9ca05f9a7e11de0c7d812b88db25a24d6f5', 'c7de2fd7796bd55089fa3d4b779415f3', 201, 1, false, '\xa7713f290b03716f', 9, '\x779aad80109678f4adb611a0e5208dfcea0d8eb24c50823f0e4a6a70c5616920', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 62, '2026-12-10T18:29:43.855383Z', '1146828caf5f454c', 'create', '\x44918c36343a4ccf8daa2faee54f4b536c864d1bc022b0130533d3b0d0c52b2d', '\x017291d4ae2d0d524d1879aac96ba7cd52d37a18eaf9e44dce0038de6389cbd23f82710831e16f5df458a730e959003a0cb93b20286b6e12929ad38ba0a6607621', 'd24f983fcf7cbda7f67b9e5c74023df0', 201, 1, false, '\xa7713f290b03716f', 10, '\x9300cddb1101a575b8e83bed3ca0ad6e086cd70a89debe51ad2644b2131ffb14', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 64, '2026-12-10T18:29:43.864407Z', '1146828caf5f454c', 'create', '\x7831ca98b127800336f841af44dd2523628a884839a8116f03bcaa8618f14b3c', '\x011eb48b022db33c4aed007060a380dd2f3d1ec94adaaf9c94b308ff1b2257c6a7912d45fef7589592acb3808f3d381b615807d984057fe3f0ef2a8b81a43d997f', '87f4ad55f3b96647912d3adffbf5e79b', 201, 1, false, '\xa7713f290b03716f', 11, '\x0adf36ba78eb5fc0ca056a3b774942a8b117b38a615116fb4a89e8a6345ab3cf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 66, '2026-12-10T18:29:43.87266Z', '1146828caf5f454c', 'create', '\xa991b502c79e2cfe576b378248b2de9f06363a16da5c964407507efb6eab0e92', '\x0128577a654a8fc824e1417c1e0243c4b58a013dde6d1e9e09942dc5a5251a0fc503176671bc2ed01d91b13f484848e87f151583b86135455db7ca271c662f59fa', 'f2ab417e310cddad10e0759d9778b66e', 201, 1, false, '\xa7713f290b03716f', 12, '\x9dbf6fefe65f284b2b1d8bfe73a75096533ed5b87f253a140582d20aea024680', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 68, '2026-12-10T18:29:43.881158Z', '1146828caf5f454c', 'replace', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x012a708887a8ceae93361a2f0b1c90fbdc7a8f4167adfc965fc16f335b8fe3673df80c2db5a2a97a07ef195293422ef76fdc2ee53a682581e6752d25a6125f3bb4', '4a3367e838d137fe63033e08e22c3e5c', 200, 1, false, '\xa7713f290b03716f', 13, '\xc19937068ff6c8399d1c093fde13103518f90cb07aa61e8176012b4677ad3053', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 70, '2026-12-10T18:29:43.885841Z', '1146828caf5f454c', 'delete', '\xabec4a7c6e474627cd9c95c85173d75424493f810f763feceef29bca8a45bc32', '\x0151064629e432ded1cf14c54d58315236f82f2bab2713a331cd6df12198c10e992080ce77d9cab1288a137fe69afa14c6179f1cdfd19c9eb7d769229e0fc6a64c', NULL, 204, 1, false, '\xa7713f290b03716f', 14, '\x1caf3ca099d9aca29e1d7698b0cb23973ab5099eceb54a828eea1ed2704df799', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 72, '2026-12-10T18:29:43.887721Z', '1146828caf5f454c', 'purge', '\xabec4a7c6e474627cd9c95c85173d75424493f810f763feceef29bca8a45bc32', '\x01ec4c43b17786761b944f7049d7a46c6c63c12dc2c78008d140ea21c6ec39bbbfc9d8746864d143b657e386c00bfbed884643acfaccd45bc2591e69346c1de767', 'f22621ac7b7123685e68329ad90823f9', 200, 1, false, '\xa7713f290b03716f', 15, '\x03424ee65e36769c89a39dca214153f653819ff33ca55aed4ba09b72fe6a1105', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 74, '2026-12-10T18:29:43.905132Z', '1146828caf5f454c', 'hold', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x01ac1ec7e74c5780b770cce784a28bdd4e338caf55497f1e95bea36a56774bbf302aa92bc3a808ed64638a1bdbc2904bd0a966dbb8ed18c5293f157693268e49fd', NULL, 204, 1, false, '\xa7713f290b03716f', 16, '\xa54c2b1620feb5bfb8a912041ef00acc7c915b3a49e2c1c0940132eccd3df49b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 76, '2026-12-10T18:29:43.909399Z', '1146828caf5f454c', 'delete', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x01db1e6f2c33fd3479f86678192453edc917f2182cb667159ac69f4b316ad42bb192a303a182cfbc3f7250b07e09b900e9b8a38a4edf0201a16fed8a9297a2995d', NULL, 204, 1, false, '\xa7713f290b03716f', 17, '\x47162e110677034f7a751e1b5656f05477db7bae98014f6d8f93f36ae3cbe1cb', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 78, '2026-12-10T18:29:43.914565Z', '1146828caf5f454c', 'hold', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x01d5809c5cfc6d1ff414715e28e616152d1f45411a8065339b708ad45632cb266953bdb6447ab97f54dc322852d62cfef1ca1dada8f826a6d00f8d1d196dfd1365', NULL, 204, 1, false, '\xa7713f290b03716f', 18, '\x56a4cd7683720cdd1e7d5ac8a675564f17ed84fd932e070fb3f6b300018effa4', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 80, '2026-12-10T18:29:43.922882Z', '1146828caf5f454c', 'replace', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x019471913018b3a011eea01c11f4c8eec0999adb188075e1e3fd053692dfb0c63c61d5d1c43d93bf1803c4f54f9cb664c7477fcccb21bec6727611582770790314', 'e18eefd060a43faee2ecbbe65372bb98', 200, 1, false, '\xa7713f290b03716f', 19, '\x9f690a3dfc91fe87617622351fc58c5971afe3f8d1fd477b125c4f846f96a07b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 82, '2026-12-10T18:29:45.800383Z', 'sweep', 'purge', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x0170599b8764055b8d29a0c0c84495e9fad6a037efa2bb7a83225ac792a9810bec6b502751c7f46dea38c64f65feed8daa36a417e65873645b34519a3ecd6ee5a4', 'beae70489c430c049ea6cd9891744a12', 200, 1, false, '\xa7713f290b03716f', 20, '\x3ee3d0519923497fcc41f5d554c8e34ca318814b1102e13c87ce7b201cb41a16', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 84, '2026-12-10T18:29:46.138857Z', 'f800e6d4b9e20816', 'legal_versions', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x01293e8d4534f1526b3dd8791c161961f3ebf7052d1981751b503f3f1ba2fe03d30535fd3df9b571bd71fff4c72f75d70d26c36eb7e5cd9469efdd5de33a8be142', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 20, '\xcdf32ed344d78a54a6a479bdf11e8bd1eb56ac66f12c552f0dd1a7087aa95ec7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 86, '2026-12-10T18:29:46.142543Z', 'f800e6d4b9e20816', 'legal_read', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x019b36c3db14ed5169c01b4469c591b4ca92f958714bec931e72827eb0c49b44176897a85712c72d237885f92da62c49649605f5749cffd1c3fd9c8d9e36ab2467', 'f665b3e1cc153ff8d97eb10ebf8b0e7f', 200, 1, false, '\x4f010b0ea09b4e7f', 21, '\x97b511af533541882a6ba17351f85c0c548404a96f983157c2516e1509c28cd0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 88, '2026-12-10T18:29:46.147703Z', 'f800e6d4b9e20816', 'legal_read', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x01b4ed8949ff0bebd8e50d53cf327bbb79f98d7bc3633bdbd115c83abc8e8d3d18bc0d1caec03877c70282fa876fb0d8642848952bece79964668fb36a77b09f30', '98a84c70abf2f6deb7cf44568968036a', 200, 1, false, '\x4f010b0ea09b4e7f', 22, '\x566cdec2183fb332cf7f14e5d305fdde08779e5f11e3e3002ebce5f458c05ca8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 90, '2026-12-10T18:29:46.152369Z', 'f800e6d4b9e20816', 'legal_versions', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x013f93a7e913863534301305abdcc7e9599ce856f736f597727643e68c9d5433fa8cea433509a4668b1d160554c025e57f6c7b0b95d10849440e6d1b1cf8252095', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 23, '\x9d5da74e2855fb766f22365b68f5ea148f4d2b89d78682b497017f81b2248039', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 92, '2026-12-10T18:29:46.155562Z', 'f800e6d4b9e20816', 'legal_read', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x0143c87ad68c888a6da9cd7017433ecc579fd4eea1ceec0ac2d42701f58b3fb8cfcf813749facb09c3dad0b85071c373c4218352c1fb616358e8432512573c997f', 'e4372bb0596fa637be9e3666fba1052f', 200, 1, false, '\x4f010b0ea09b4e7f', 24, '\xccd1295383c6050a4e7dc9d972059f0ecc960f6a23ab68194a31ef8f0119ff01', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 94, '2026-12-10T18:29:46.160442Z', 'f800e6d4b9e20816', 'legal_read', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x01c5c29bf42381a45f9183087cf48c72580165f960caa6e51f65eb94d6dc7d49aaf85b57fa2d57c592e16317b2430132608374f3cc1e13560795ea6e9c25c45580', '318d3f4ee81bea2a07d437d9ea3cda5f', 200, 1, false, '\x4f010b0ea09b4e7f', 25, '\x51f70394fa1b98b9244a6113ba2e039612cc27cfd6d1d0ac250fbec5329782d0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 96, '2026-12-10T18:29:46.164857Z', 'f800e6d4b9e20816', 'legal_versions', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x015805bc49377f5f28dc2bf29f2f99fbdfbdc507d451ccaeb7e74d427ec66daac0ae296c47061dd260bedcd72ac5866735cece84b953e070cf55884189e5b440b8', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 26, '\x49c839ae3c76f81fa95f6710c7e3cf8e042b602976c8b3420d65ced3d1cf60ac', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 98, '2026-12-10T18:29:46.168015Z', 'f800e6d4b9e20816', 'legal_read', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x01eb0b211673d0cb734786dc3ddcdb5df6eb21f1c64fb440a722a9dbe0e3bba3ae273df77fff3d9d464d9dd68a427680076f351f93ffe7e4023ec577eb3de1ff3b', '4d69f4f5c28d226b621b33044bcb7c8d', 200, 1, false, '\x4f010b0ea09b4e7f', 27, '\xeef20836e00c818f7c3e33f77f604aaa49507bec7e2e833631f32389dc8978b5', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 100, '2026-12-10T18:29:46.172585Z', 'f800e6d4b9e20816', 'legal_versions', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x017f487abfa9da5cf62ed933ade86f847d6664966037d4f4b482e60d18914a971c0dd984a94e5e9b138484f8e088b94533300681ad0a829c7d1bc68b4a00225c7b', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 28, '\x94b8182047bc40cb587fc7b30d6c4fc933febb06db84e818503a5982d58719a9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 102, '2026-12-10T18:29:46.175794Z', 'f800e6d4b9e20816', 'legal_read', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x01d26a382a21d9ea54a60917f6588c7a435b845abb53b4ea5998bdc90f77db36609037645c57c427c2ea897774f340816266ee8aeeaecda8b2f5779dce0e100256', '235dea6c01581ddaac57a5404fb91327', 200, 1, false, '\x4f010b0ea09b4e7f', 29, '\x2ac90577d17c5ebcc03019b23a2bb59afe6a65b13d7118830a7136b58fd68543', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 104, '2026-12-10T18:29:46.180249Z', 'f800e6d4b9e20816', 'legal_versions', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x01365ca2d251686992c453c136e72016737dab289286c74c3aa25a2d7e42df3df592b0fd57de1da9587ade844dd782c293575f6f59385467ddfa136838d3bcfce2', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 30, '\xfc6756ce096c4ab6231f435dfba0bc41976b71791c245ed92b05f98dca0f0b72', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 106, '2026-12-10T18:29:46.183351Z', 'f800e6d4b9e20816', 'legal_read', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x01063fe740c551ad1acf9f4887990d1ae63483e19a94ac4bdf1128bff3466c0930bb3b6a5348d8e54fd6ff685b927260f54c328fdf06b1fe49ad4b9e4041abf5ea', 'aa55a3b56f70b8fdf0110a6f7f5f2306', 200, 1, false, '\x4f010b0ea09b4e7f', 31, '\x49ab20bff894be57583702ec4819703b84780a949e6ed7efcc9ce4eeeed06559', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 108, '2026-12-10T18:29:46.187663Z', 'f800e6d4b9e20816', 'legal_versions', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x01db29bc2a9e58530312e8983308de6ec4e12e19aafcf3e18d7eb3d1e1bb9ca403c7a869c6dcaf93e235c7dc2a4aae2d6370dcda8555973e19a38c4faa1d750b60', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 32, '\xbb3d8f63f53da3eb060fb746500a69cb22f6f7000d3ade0750ed7031d2de00f0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 110, '2026-12-10T18:29:46.190694Z', 'f800e6d4b9e20816', 'legal_read', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x0129f5199cb0a3e6f6cb1a33f553c484fc7bd2544a5951761b6eb5c24a77d4720cb6c70eb5d455acc9901e3aa1ded2c362866fa4b4c9f5786d7702d1448cbd20fb', '0ba738cd6dc2b0bd40421d014efe6892', 200, 1, false, '\x4f010b0ea09b4e7f', 33, '\x8ae298af4a0381b552acfb8dee946945e7f7d951f8f74fc0cdb61c74d1eea54f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 112, '2026-12-10T18:29:46.194979Z', 'f800e6d4b9e20816', 'legal_versions', '\x385553487c72c1968af7ea30e17492f9a09ff40372b44f7781f2edb21aa9ca75', '\x011f38caea110c05773b91a3ad867dfc199e9820340b709c0f2f789024dfa38c4688101bfc898a163b6081a3afc1f4aa25ac768302b82adaad8ae629bf442075d8', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 34, '\x0df2acc21d94350cbe6cdf956840f7bc653139cdb5d7978926a53bceb4855a24', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 114, '2026-12-10T18:29:46.197978Z', 'f800e6d4b9e20816', 'legal_read', '\x385553487c72c1968af7ea30e17492f9a09ff40372b44f7781f2edb21aa9ca75', '\x0183ba46f18ea5e17a9a2306e39eff75e37b861277a886972b19f5c226e69abc0da7e81dcec9c81a41038c8875d8a5037df61e4662599ab5f2db18eebbc0fc0ea1', '438fa9cb64add1c0476750af5e2af0f8', 200, 1, false, '\x4f010b0ea09b4e7f', 35, '\x96d3206244a1fcff6ded8ab80cafbf32b65fbd67da110d390b4c067b42742e9b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 116, '2026-12-10T18:29:46.202078Z', 'f800e6d4b9e20816', 'legal_versions', '\xe06f51307bb77eecb0d6870bc64c6f5535623ad0187f6bf583c4a8f0e7ab5fbe', '\x01cad30d274663913f547a71c513621d014fc04dac7d7d5ce9755de0c59926e24382c4dffbcbaffc6e2802fe119c349d7883396dab76cbe7a1df53e280172658c2', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 36, '\x53aad969244307d7fdb55fd69dc723e337699c460fcbcb091c373354cb9c8a4e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 118, '2026-12-10T18:29:46.20505Z', 'f800e6d4b9e20816', 'legal_read', '\xe06f51307bb77eecb0d6870bc64c6f5535623ad0187f6bf583c4a8f0e7ab5fbe', '\x0110540e21d385c14761099c0561bd1fa463aae20ff9ce8a678b18cb1492d667563e9080dff65f9d2d22d987a56acfaea58db4c90f290eda98111199baf9481762', '4d0e785219590ea26f7cbb7389646bf3', 200, 1, false, '\x4f010b0ea09b4e7f', 37, '\x1e5c67a0cd13e8d0b93948c1befaf236da2363e49aaf1cf28ebfba9a178268c3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 120, '2026-12-10T18:29:46.209302Z', 'f800e6d4b9e20816', 'legal_versions', '\x4b690be72627da6837f95180e3fd08a4228d001f70dcd3058390a3d862bb07d4', '\x0177f1f7a5a08753de25c0f3fb859eea7e3a00838448d9d530b7da8d8358ce092dc00f060aad11ca4c10061f7267b233440a4a02d5b5f07e0375f2d49d942cbf72', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 38, '\x0c9b0afbcf06adf0334d93fa267c256ab610884c0839d651a04c33364ba48ef6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 122, '2026-12-10T18:29:46.212291Z', 'f800e6d4b9e20816', 'legal_read', '\x4b690be72627da6837f95180e3fd08a4228d001f70dcd3058390a3d862bb07d4', '\x01750b70b8e04d47baaa1cb342c8c7a8aca17740e426d499a7d792ea3b5be4f39912e6b41ee00f0a10c419022e2277da4003ccccd7b946906ed0e65011406683e4', '3dd4c0b34a893fecc5eeadb2a21d6799', 200, 1, false, '\x4f010b0ea09b4e7f', 39, '\xfde0ce421625c8423161f9b10315fd6e08ad13698ee0b540cf990fe6fc742f32', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 124, '2026-12-10T18:29:46.216388Z', 'f800e6d4b9e20816', 'legal_versions', '\x0a52a38145c8aeb082f8d2947cc96bc24d857ff56cbfbe89e9dcda24cc595639', '\x016ca3589a4790841be8f02f2c9f57429fd6b39fd3be72c5784c3786ba989a6c1e15bda2e67898fc081d0355103c1fd1f86d8cbdf4b4a1d1c4e7c2e4141dad3100', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 40, '\xdbdc9fe5af2bcbad1ad4456f3a9ab38150b5303b8942a5ebc1c27b832d53c37f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 126, '2026-12-10T18:29:46.219355Z', 'f800e6d4b9e20816', 'legal_read', '\x0a52a38145c8aeb082f8d2947cc96bc24d857ff56cbfbe89e9dcda24cc595639', '\x01f26a8f36a7306964786afa96b7522f098fe85ad275ed44604b75d245693a34f14007b5df2e2f01cbe77983608257104a7dff2f49538cb121e122b53bc3a5a03f', '2dfb23af0c00fb3fbd71c0b5727e4b80', 200, 1, false, '\x4f010b0ea09b4e7f', 41, '\x1c2fb512f9b0116f9deb6c762bf1980c3c68ee14b48d17d3d8864241be166ebd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 128, '2026-12-10T18:29:46.223351Z', '1146828caf5f454c', 'legal_versions', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x01e662c5598de4530ab60d09d09245ed49ca25a511d599fd148d62b75f5ee9eac605aab62f1623df5d92217a63bc2a22c91f2fa83dfe3bdff2b2653bd5e1bc313f', NULL, 200, 1, false, '\xa7713f290b03716f', 21, '\xe067f1e8fc93bd33b818412880f44acaafd4a313b26790d838051af2edb5a435', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 130, '2026-12-10T18:29:46.22657Z', '1146828caf5f454c', 'legal_read', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x01e21d1fef5c3c0ab42ee75fac5dc5b5b138639f868caf8d6eb8b84794bc32d2c8e576cbbdac551bffb1b2c2d14af78195e3383e2b6557beac5ea73a4204629d65', '4a3367e838d137fe63033e08e22c3e5c', 200, 1, false, '\xa7713f290b03716f', 22, '\x6bea8159367b05a2819f871462850196ff9515644905c453f254e064e119ae75', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 132, '2026-12-10T18:29:46.230794Z', '1146828caf5f454c', 'legal_versions', '\xabec4a7c6e474627cd9c95c85173d75424493f810f763feceef29bca8a45bc32', '\x01b100537a256a533e15f2616aa8e3287b4e34fb099147f4f8f537fd78ee9a77a88ec8228b4c8b0da79bc09930e39869e8481336d11b46306854a5029da8e3f427', NULL, 410, 1, false, '\xa7713f290b03716f', 23, '\xcee1547d7f58a3a83ba6ed7e4076511afda49b190cc93677c17f63c74a1c2bc2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 134, '2026-12-10T18:29:46.23355Z', '1146828caf5f454c', 'legal_versions', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x01f09b0ccc375e57f26c4c2124a2b8598027fbc38be2e4806d4e3fbcc6502a638e33308f349287f8a036ac49ed7ec3eee89bb119cd6433b47642ae6a41f6a88b66', NULL, 200, 1, false, '\xa7713f290b03716f', 24, '\x6c42cd422bfca7cf947fc540aa0a4318a193a65c93d50bf7d636a37fa1c964d8', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 136, '2026-12-10T18:29:46.236536Z', '1146828caf5f454c', 'legal_read', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x01c72ebba66b05dd9176677ca7c015ece8a0b001b6a8c7d03a9161c792cbee159ac8b7cdc115e1109f585b99d866658fc4bb858c6a0b9fa116338dbfc0ac77e7ca', '3e7b8f332e43d28a4072f885e5d6f6a7', 200, 1, false, '\xa7713f290b03716f', 25, '\xadcd111be939513469c1e3f7190484c7b6098256e4c4ecc8fb80e1f57aef04c6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 138, '2026-12-10T18:29:46.240587Z', '1146828caf5f454c', 'legal_versions', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x01100687b9b1c2eb63f526e0fb852132178f2f338351d206be3449745a69b8c3752fe154dd7669ef0178b3363830e183b9f37478400644b2caac761922bc7724b9', NULL, 200, 1, false, '\xa7713f290b03716f', 26, '\xb21afcd2319adc6a4a8a98b922616ca94dd38da42ad0e2d4321e970e861e1a04', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 140, '2026-12-10T18:29:46.243598Z', '1146828caf5f454c', 'legal_read', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x0100c16e408cd72c4944c24f660670f34fa3e34b16a860db543225609fe1ea212c9694848ef7989faf5cbc82d38e84081fea369aad0687584182db64eacd0d1b9e', 'cf2960911cc2da66e3d9f5186ecda6da', 200, 1, false, '\xa7713f290b03716f', 27, '\x129f73ebb9a1d02281e9745dff0073969f89c92ee35b5620f81e690743aec421', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 142, '2026-12-10T18:29:46.24768Z', '1146828caf5f454c', 'legal_read', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x017cd105eaa039c7dfdd548cb0b12f8c20a9a9568e8e15cb24d07b5f7f86e6d4eec7a34c2500512457133608d63a347923455fbf953342ce8eab933393353e7d60', 'e18eefd060a43faee2ecbbe65372bb98', 200, 1, false, '\xa7713f290b03716f', 28, '\x1a511d1e903c3169611d02a6083882dbdbcc93bd09366b9c234a2adda9ebb4fe', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 144, '2026-12-10T18:29:46.251894Z', '1146828caf5f454c', 'legal_versions', '\x1fba92f81b1f4adea180b6b541102ca86cb27e2586ba28a41e820b3e16fad13a', '\x018d723b9c8205af545ce300787b65018daa21ac69f44884814aaa895cd8fc79e2072250abf9453927a4d85a6e992ca5e485513431d1d9b2bf6a7c986c7bea7b8a', NULL, 200, 1, false, '\xa7713f290b03716f', 29, '\x9273b3cf35dd8a9ffa79fa0851d21ac34d4789be4f6b8762306d5e30daf754fd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 146, '2026-12-10T18:29:46.254848Z', '1146828caf5f454c', 'legal_read', '\x1fba92f81b1f4adea180b6b541102ca86cb27e2586ba28a41e820b3e16fad13a', '\x01817bf3c63e375918b4836403548080b174c1ae0d64d5c84e7fea4bf9360f6043051b38aa57886b631ce36e0277adfe149243fc4c5b55ac5d92343151b70692aa', '41502726da8199d3331543927f20357a', 200, 1, false, '\xa7713f290b03716f', 30, '\x9c9fb15a19b1488f050b84f1c385fa0682527e9febbbee635ef7488e9865f3ff', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 148, '2026-12-10T18:29:46.258921Z', '1146828caf5f454c', 'legal_versions', '\x54a632dad2c6d50f5426dc03aba866e7d8bcc3d403f781ca333fb362994911d9', '\x0121d4aa01f9b24d2d27283d8d35f008d3a11069f5f05a8a71b65053054892fd5619544579698c7d6db1fa815e5d0b316868f4909f9e993bcbd0433c35b8c24f0a', NULL, 200, 1, false, '\xa7713f290b03716f', 31, '\x3074ddc1dbc0240a20247addc2c010352ccab0eb6e9b968c3919965949244271', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 150, '2026-12-10T18:29:46.261881Z', '1146828caf5f454c', 'legal_read', '\x54a632dad2c6d50f5426dc03aba866e7d8bcc3d403f781ca333fb362994911d9', '\x0138214e9d7c9054afa1088c2c3e3e5a4258bc519d455a73ca26b660f2f95dacf7bcc1300828cd23d3ceae1450c36348f37e61e7535dbb7114e71eb9bd199654a0', '48b2523f865da5a39b4ce40764d1c9d1', 200, 1, false, '\xa7713f290b03716f', 32, '\xc2f696358c4c2c0389994ece0d37d80fbd537f01ebf36426feb66e1e6f30aa48', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 152, '2026-12-10T18:29:46.265998Z', '1146828caf5f454c', 'legal_versions', '\x4d663fccaaffabd9009b5ae4aa9ddadf5869b8f74e0383b23b93f942e2432e49', '\x0163ff7bef6eae19c62e9e15511f3f29b308063b0cb51591161225a733a92b5c4b3ce2c92eff9640c4c4f376b468db9d5f1b92cd832b13b966c3a69f1790d84cdb', NULL, 200, 1, false, '\xa7713f290b03716f', 33, '\x28f0d1f29615c5d87305ce7eb7e97af388d2519abcb46739a656bbaba519e085', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 154, '2026-12-10T18:29:46.269091Z', '1146828caf5f454c', 'legal_read', '\x4d663fccaaffabd9009b5ae4aa9ddadf5869b8f74e0383b23b93f942e2432e49', '\x015ffbad0d71978ff9a95a570a6574cc90bcc9b980345bd13220d46fb21f9d312a02327c361fb4e875fb628eac5e23f09b1fdbe228685eb7fbbe6b2ffe601d00a9', 'c7de2fd7796bd55089fa3d4b779415f3', 200, 1, false, '\xa7713f290b03716f', 34, '\x563879f330340dad7bc0854a0c8846556b7f4b36dc2e892116f7102ccd890388', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 156, '2026-12-10T18:29:46.273495Z', '1146828caf5f454c', 'legal_versions', '\x44918c36343a4ccf8daa2faee54f4b536c864d1bc022b0130533d3b0d0c52b2d', '\x01b75c532667feb3de16589e54023eefd80113ff0bcaa69ed90a00c60c33ebbb88cc4ae94a8f49f3dc2bf63f8c7e6484f47395a0039bacc1f60b5a563ecfa69ba1', NULL, 200, 1, false, '\xa7713f290b03716f', 35, '\x6c57cd826c9317bdee9d42eaf7b620eb0519f5f8687b30a8bd70bd9919dc1a42', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 158, '2026-12-10T18:29:46.276723Z', '1146828caf5f454c', 'legal_read', '\x44918c36343a4ccf8daa2faee54f4b536c864d1bc022b0130533d3b0d0c52b2d', '\x01d1df439e59c0eea1bffd8a00d1e1f23a01e27abc0ed4268ea14c97608469972cf635206c6602cc3ebc8c5d5f3282020d880c019890c2bd529ca3e8bda57a0c29', 'd24f983fcf7cbda7f67b9e5c74023df0', 200, 1, false, '\xa7713f290b03716f', 36, '\xb93be8c8733fdadeb8fda05669d0bbd791dc7cb26fafaa676816372abb3d62a6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 160, '2026-12-10T18:29:46.280746Z', '1146828caf5f454c', 'legal_versions', '\x7831ca98b127800336f841af44dd2523628a884839a8116f03bcaa8618f14b3c', '\x01aa176037fbc53f6b67959efd05a4f070388ed87d6f487b95a49657acfa8a2953f4c29490374ec93c137a1228e6349821390521a83622b80bcf5280a90ae695ab', NULL, 200, 1, false, '\xa7713f290b03716f', 37, '\x2c846540e9b5d3038a9327740ffbf73ef95d1e314b4e838813d897b20bc73b65', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 162, '2026-12-10T18:29:46.283803Z', '1146828caf5f454c', 'legal_read', '\x7831ca98b127800336f841af44dd2523628a884839a8116f03bcaa8618f14b3c', '\x01baf63853e574e158e4bcd244b24c0faf63b321964d1a01e1ead58f6fb138b76e4194c702e519779755d6167312f0776eeb6c8146930a4d51baac8ae4d9e553dd', '87f4ad55f3b96647912d3adffbf5e79b', 200, 1, false, '\xa7713f290b03716f', 38, '\x110fb9d948f9593e13c84e3d5dcf6c63b3e00d0aeff67df87b0234670a5b310a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 164, '2026-12-10T18:29:46.287844Z', '1146828caf5f454c', 'legal_versions', '\xa991b502c79e2cfe576b378248b2de9f06363a16da5c964407507efb6eab0e92', '\x01f0b2a47138c2b482d9613d42250e4adda616f2ca25a589c58edbddb372ed7dfd89e34d2e82c828e434cb87a1387d92afe61afc1521a54c0862c0db5d0de83e5a', NULL, 200, 1, false, '\xa7713f290b03716f', 39, '\xddcd3002e64a8ba406d3596d1b5432c508304666add255be3b35ddfb74addb35', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 166, '2026-12-10T18:29:46.290988Z', '1146828caf5f454c', 'legal_read', '\xa991b502c79e2cfe576b378248b2de9f06363a16da5c964407507efb6eab0e92', '\x01a7e6ca21f48088c9a426f2640832670ffc69f10204428cf9181ff3871bbfa8f09d79abffae39467f626b80874fdbe6decc64c8558701bd25774624282edf1df5', 'f2ab417e310cddad10e0759d9778b66e', 200, 1, false, '\xa7713f290b03716f', 40, '\x5245da1674ef248b922b335cff367ec33db7bfef3d8169bacbffe722231c361b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 168, '2026-12-10T18:29:48.503468Z', 'f800e6d4b9e20816', 'create', '\x95808cb2cf778d78d8d59f461dfbfaa7214b6b44ea1ae15d1dfd131f6a1d47a5', '\x015b197f5fa0341d257be10de1a0571a3256845a28c028292aa2378a4dc6ca6db95b4375087ae7adbb19d41f5b9f1a19625b44084d1d19c22987bd1bfbcf72bf76', '821737fee267e13ccb56ed9b4b852b0a', 201, 1, false, '\x4f010b0ea09b4e7f', 42, '\x55cd5180bbd943ab6639e0c416996faca98a785bca4daa61e7caae0be7c32d75', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 170, '2026-12-10T18:29:48.515619Z', 'f800e6d4b9e20816', 'create', '\x43402457160f7acb75049771c151382b31b5b0f6246b43c60e619ad7bce18161', '\x019504b0bbde6d3f3b7dd6f812fe7491a32f8d806625720c1fabd2b1bfede4a921580d0b98ca84488db55b562d12fc30ca2a79b39e98a7ce4a3bd17008cdc06696', '239582185cbba90896f7a8ac8bdc1a68', 201, 1, false, '\x4f010b0ea09b4e7f', 43, '\xb9c1dc403306fe60c7540effb7fa293065d934b6d09309ee0c1832997528818d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 172, '2026-12-10T18:29:48.526662Z', '1146828caf5f454c', 'create', '\x2e71fc9c75cbd7a5c69ede15efccf7d596e7e4f18eef40a29b658b228368ca1a', '\x01b9e647182302a0e3001967762bbe750629ef5f468735492b2ddff90ace3499ab0d2a5ee4ea62eb212442ec7ffac3d0ddcdd01f57e1d41356661bd28c09e31692', 'd6422bf4dcf0e44852548e396bfe04e5', 201, 1, false, '\xa7713f290b03716f', 41, '\xefed556df14f42093f74a71522c6bb2c8d423561ce8b8817da75ed11ab27e0f3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 174, '2026-12-10T18:29:48.53638Z', '1146828caf5f454c', 'create', '\x3a6764a736c592ff794018d2a7c01b320767d20542c79dbe525fe9605e6482da', '\x018c88bc58f37a7d6b828910d934307478c40b6905d497f38f6697e7233457f05006273c2d547ab5e65cb1af6c90d4db8026bd5fc70223a09544d5b1d9ea7a92d2', '9d5487d77d8328fdd4c1eeaf0569dd74', 201, 1, false, '\xa7713f290b03716f', 42, '\xd5290ae227b4311c9bb41d2be665a64d33b141cc3cef2e51115d7fbe43cd5ed7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 176, '2026-12-10T18:29:48.541023Z', 'f800e6d4b9e20816', 'legal_versions', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x01f51efbfbe4bab7bf11151b25bddc9016d2d4bd66b4f48e6392020f86396aba9c4b09f17415543eb967b03c00f2695a86d337e04658fe3bf0c68cdb28fc0d524a', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 44, '\x403147d280a1cb9b257220e82780ef582aaa33c914f062a6b3cb3deb34b1e7c2', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 178, '2026-12-10T18:29:48.545117Z', 'f800e6d4b9e20816', 'legal_read', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x0117bcb5ccdf7bffa1fdda18580d65bae8ed06dfe383969b867e0567d5b2626957d2113d7244772549149448659c012201b9f675effd8fbe6600fb9c8164b2d244', 'f665b3e1cc153ff8d97eb10ebf8b0e7f', 200, 1, false, '\x4f010b0ea09b4e7f', 45, '\xc362ab65c7dfa18709106e34c1206ae0090b07eabe6c6eba1bdf02cb66b25b67', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 180, '2026-12-10T18:29:48.55134Z', 'f800e6d4b9e20816', 'legal_read', '\x090ff9d7205c3921a31dd79e24190b848524a0a01706cc095f89f4bbee39c26b', '\x01d04e48eddd2009af4643912b63aae9864d1b3d890316f089fcee59423034669d2d11c6b8d9847fbeb7edbd5848049eaddf0b84ffca21fdd759ee0b79a40395fc', '98a84c70abf2f6deb7cf44568968036a', 200, 1, false, '\x4f010b0ea09b4e7f', 46, '\x0a07160322d81c9f02fed181899f7de3cd169739f739a0cf957d6022523593e6', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 182, '2026-12-10T18:29:48.556318Z', 'f800e6d4b9e20816', 'legal_versions', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x01934eff1dd61e6154129501a16a20bb624c8df825597795854a339652761746ab54ea411ae1c0e215bd85a9ac33f015a4aecdf22c5fca5d90dade50b61437c108', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 47, '\x32033f83dc2ee9988ff1af559a4e2c7902e95baedee5317efc36e6d1749e2435', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 184, '2026-12-10T18:29:48.560072Z', 'f800e6d4b9e20816', 'legal_read', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x01aabc99e4926cd38235ed87e646093945dfaef951de76882b51a51d2ee1158ae6db170aa6daea0fd8bc51f6d3b4ce5d44c82122f515ffe4cb79a6339684a563c7', 'e4372bb0596fa637be9e3666fba1052f', 200, 1, false, '\x4f010b0ea09b4e7f', 48, '\xf98e64b057cb3e62ae67044068b45015c53a8ec30f29aa794157604fa1f9fd38', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 186, '2026-12-10T18:29:48.564811Z', 'f800e6d4b9e20816', 'legal_read', '\x8809c4580363ecb1287151e19d9dda5566e1bf0f6585da640dd63ab9447e1d30', '\x0174a5feb54de29ea69d6617e453d9c7e138cec4354b946c29817416c910a671bc53e29eb5b04b785568645942673625f241556e0b4c80c1e663f478325d549487', '318d3f4ee81bea2a07d437d9ea3cda5f', 200, 1, false, '\x4f010b0ea09b4e7f', 49, '\xce18a8638c34af4045b4d9a376bce1bdc7d11c59b68b18d3fc8fe7106eaa4b82', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 188, '2026-12-10T18:29:48.569766Z', 'f800e6d4b9e20816', 'legal_versions', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x01d6a656d556dcc4827ff65da6aa1d3eab93a98c06ee8e4fd72408971b74e51eba664fe4a0008f1782571c135f4ce1f29b489606247795f819aa4da9d7ca7bbf5f', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 50, '\x2331326b1feb071a0ef018bf937cd24ce1e0cdd250245954c970385a0369516d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 190, '2026-12-10T18:29:48.573802Z', 'f800e6d4b9e20816', 'legal_read', '\x0d6b917c16b7b152e6d6a8ebebdc42faedb7f838cd59822498fc2f281c3cc6fb', '\x01594512cb594f946af0d4b57bdd520c58924872ca3919f67f782eee985ba4fbe6161380323f0711c4fcc01008450741c5206df245f23007bdad6a4d412b34c6ae', '4d69f4f5c28d226b621b33044bcb7c8d', 200, 1, false, '\x4f010b0ea09b4e7f', 51, '\x95d295ae4ccaa3567c8e4ee3f2250f2ac6cbb35921b72db79db78116c49afb1c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 192, '2026-12-10T18:29:48.578688Z', 'f800e6d4b9e20816', 'legal_versions', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x016e0bba48b6093588a718c9ebb825656e58643c37b1be348971e048549fd4eb5e85c222a481f8d5685cae5336e992127326d5747728d0bd8808504979e16cee01', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 52, '\x6d22fdef6990a8cbfe4110e26a65b8ffe04d5964e12b1ece559add0d981560c1', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 194, '2026-12-10T18:29:48.582521Z', 'f800e6d4b9e20816', 'legal_read', '\x327a9728887782ada98ab2ac79879b448714d57bcdd50d14874a6e93d12b4cd7', '\x01d29e744273d6a71093145de82658c7a5c745ce625f569be1a72ce37fcf9c9b5320882ed7158afd0ef8d17272baf93b9f4ce8f41bb1b6a10094b73c1fd5e16dac', '235dea6c01581ddaac57a5404fb91327', 200, 1, false, '\x4f010b0ea09b4e7f', 53, '\xb8a2e52e6f5cd4c896fb2dc7dec0b32a204bc59fcc44b16dc671fabe29d99d05', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 196, '2026-12-10T18:29:48.587399Z', 'f800e6d4b9e20816', 'legal_versions', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x0150001eaf8504a64dbbda1c993d0c505c1c4eeb2daba3f80c50639916fae31acb86d83352ab1ef914e27d9b2c8a075b66c376446f697286603dade14ad12dc156', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 54, '\xed4f2e115637be7cee385daf46ab37f0708d9a2351f384cdfe10a17e06f87740', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 198, '2026-12-10T18:29:48.591046Z', 'f800e6d4b9e20816', 'legal_read', '\xfda80a13ace2a33a1afbdf826ad3aeb5288a300fa231c4af5bb99db86c63b9e7', '\x0125fef5d873ff96e325ada79d04d492155367b91f7c2c4dbff425eec43047aae4fe88e15ac777cf4211036dab8bdfe896d55ac81b68f4affb44588946d37748b7', 'aa55a3b56f70b8fdf0110a6f7f5f2306', 200, 1, false, '\x4f010b0ea09b4e7f', 55, '\x326816a4e376386633dce0ab093f41f24ccbd8d20be383af4783846fcde14fb9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 200, '2026-12-10T18:29:48.59697Z', 'f800e6d4b9e20816', 'legal_versions', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x0193547332c0384b3607055ab9912b2d2d8eb167ff39a199b3b4ee81da51ebf2128d288168a36a6ab6cc5ed10b387210ffbb506d5298b483928f788513dde6ceb1', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 56, '\xf95544e9d04181bc42b35ebef50543c248a179cdd12a0941375789ffdf9eae8b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 202, '2026-12-10T18:29:48.600638Z', 'f800e6d4b9e20816', 'legal_read', '\x716dfbe4d3ea5335cb1e5273079a3f584a9a2879ac8437db272441f89b2ac66b', '\x0188f9d6a15786073a87e49287ec2a4cedb4b292097345e2d629b1eb3fb7ba410bf8d691b228f84a2dea9269718effd21ef0e6645cca25389cca32554b34b06144', '0ba738cd6dc2b0bd40421d014efe6892', 200, 1, false, '\x4f010b0ea09b4e7f', 57, '\xa6085295a3455fac256a7f549fbdfd135cb2c20e1002fe39617dfbb228253482', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 204, '2026-12-10T18:29:48.60542Z', 'f800e6d4b9e20816', 'legal_versions', '\x385553487c72c1968af7ea30e17492f9a09ff40372b44f7781f2edb21aa9ca75', '\x0103faf6b5c2ecbcdec0c58c9bb0a428e34b413bf2f5cd9a2671de9f04e448303e5327574f63d918d1455718d5a72dd4058e0cea2feb4bacccce97f051eda96ab3', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 58, '\x35929201066d7f8b557ee2937892469a5cf3390ef4b8da6fd7cf910cbf21b15d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 206, '2026-12-10T18:29:48.609016Z', 'f800e6d4b9e20816', 'legal_read', '\x385553487c72c1968af7ea30e17492f9a09ff40372b44f7781f2edb21aa9ca75', '\x013a4584aa18b7c1c7ac40a80399b5933ccf544947643094bbb46fbb292880a4a8e1a70b8721fafccaf14b4bd5ca4904b7255b3b0449962a0ef28f2be332d85686', '438fa9cb64add1c0476750af5e2af0f8', 200, 1, false, '\x4f010b0ea09b4e7f', 59, '\xe96cf0d361b26e32c4eaf71b54c2a3dbb65fe0d1767dc816c905ea3883b27940', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 208, '2026-12-10T18:29:48.613556Z', 'f800e6d4b9e20816', 'legal_versions', '\xe06f51307bb77eecb0d6870bc64c6f5535623ad0187f6bf583c4a8f0e7ab5fbe', '\x017f0790e8641ac8517ea0ac26e36cbda1a105cf080cc16e426854339c63f882c7aaa751c5b079e71c143b217d1447de53f2193d58a7039ff2f00344f6b1576451', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 60, '\x4dcbfe22f42d14a20f19e32d6415ac1bd25462471df13bdfea63a4a17e8364a7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 210, '2026-12-10T18:29:48.617166Z', 'f800e6d4b9e20816', 'legal_read', '\xe06f51307bb77eecb0d6870bc64c6f5535623ad0187f6bf583c4a8f0e7ab5fbe', '\x017867b249b09ce132eb69c72bbfd36ce7bb80ca5d4f76b43ccef796daab5e70119130d43ae279b2a02d122a235b039ed0db606203dddfd0d6fa51966bd7196b5a', '4d0e785219590ea26f7cbb7389646bf3', 200, 1, false, '\x4f010b0ea09b4e7f', 61, '\x3e01542636313e7f440263bfa2fd6c25bead8ab6e28319b3305754b3f4c9187e', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 212, '2026-12-10T18:29:48.622081Z', 'f800e6d4b9e20816', 'legal_versions', '\x4b690be72627da6837f95180e3fd08a4228d001f70dcd3058390a3d862bb07d4', '\x0110679c4e21dfe84febf980541b4e48d5876ae0f32d2af3bbdfafc5f4b017cc4f7c10f1a6a23985967e0d56ad8a79eb6457da9b080e4226df38b89d400ee71db6', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 62, '\x85e3e4dc8bd2fcdb52a0cd6f654abd96e6b81bc7e31c0c8fc93912c36f23f9b7', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 214, '2026-12-10T18:29:48.62598Z', 'f800e6d4b9e20816', 'legal_read', '\x4b690be72627da6837f95180e3fd08a4228d001f70dcd3058390a3d862bb07d4', '\x0175df3338856f7482c5d9c4ef20ee14b72174e7b135e54b875d987fe7bba5ac5f462d3af0ea963dee33934aa94272319bbd3d8d637fcdfad284db1efb82106790', '3dd4c0b34a893fecc5eeadb2a21d6799', 200, 1, false, '\x4f010b0ea09b4e7f', 63, '\x4f4e8c39b134d59ab1f5e26b0f1e3194a5cfcc20e5c9aeb7d8c4447f56e96ca3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 216, '2026-12-10T18:29:48.631261Z', 'f800e6d4b9e20816', 'legal_versions', '\x0a52a38145c8aeb082f8d2947cc96bc24d857ff56cbfbe89e9dcda24cc595639', '\x01212ae0cd94a4cae9c2c99868fc9c914d73e71299df453c98ff15b565d6533c7596af95fb9ce2adb5c9833599371518297ca6e8528a7a5c5cc4d3f523b8f11edb', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 64, '\x220136a102bf22a10ff3ed76853ae79878a5e8a17a5e386e8074b796f484900a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 218, '2026-12-10T18:29:48.635076Z', 'f800e6d4b9e20816', 'legal_read', '\x0a52a38145c8aeb082f8d2947cc96bc24d857ff56cbfbe89e9dcda24cc595639', '\x01cdca52cdebffa4dfbbe69d9ddca4d3a1eb76d50358e8e78273bb253dbf74ccb9ffbf96acd6d3abe67dfb2252c0b75c3a3e63c0515c14b2ae91d2f582fd4961a6', '2dfb23af0c00fb3fbd71c0b5727e4b80', 200, 1, false, '\x4f010b0ea09b4e7f', 65, '\x5a917449d00e692bfb04ddc512a9f0c7ea6e1ee64dbf6fdc2cfef72017b8ccfc', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 220, '2026-12-10T18:29:48.639996Z', 'f800e6d4b9e20816', 'legal_versions', '\x95808cb2cf778d78d8d59f461dfbfaa7214b6b44ea1ae15d1dfd131f6a1d47a5', '\x01719fec311810925844eae50471ea861503fe11b38bd07829b58b32c5d1cd54d6bcf99b94db7efe63d617a43a5b8e111dffe84d3b32279ec27a3c41602f8d539c', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 66, '\xd450c55b7ee32952c9f8dadd4db746edef5827cbbe150c7dab1a8937b4a12c0f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 222, '2026-12-10T18:29:48.643667Z', 'f800e6d4b9e20816', 'legal_read', '\x95808cb2cf778d78d8d59f461dfbfaa7214b6b44ea1ae15d1dfd131f6a1d47a5', '\x0199aa010a21f2af1c767fa49cd48e37b1c5c7eafb67dab672ebc93ae97c839fe128b660f3c4977c1b3067e7245cf2a2598fabbec5d360736d34e636775d736c23', '821737fee267e13ccb56ed9b4b852b0a', 200, 1, false, '\x4f010b0ea09b4e7f', 67, '\x111c7e7261b255c5805a69b420a48701159cd90ca01e30776fe1c91357d27514', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 224, '2026-12-10T18:29:48.648878Z', 'f800e6d4b9e20816', 'legal_versions', '\x43402457160f7acb75049771c151382b31b5b0f6246b43c60e619ad7bce18161', '\x0107f2b2499d3e0cea4a0ab85a1fa6226a7009619438b21f8b996619bad8fd627b00b1f225cd4c452ef9c8d5f2444584266e840197b33c6eed7700e1d97b533cf3', NULL, 200, 1, false, '\x4f010b0ea09b4e7f', 68, '\xdedc89ad866c0545fc0289609e08c999938b6b0b33ed901209703717d4b9183a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 226, '2026-12-10T18:29:48.652742Z', 'f800e6d4b9e20816', 'legal_read', '\x43402457160f7acb75049771c151382b31b5b0f6246b43c60e619ad7bce18161', '\x01be0e2742702c567376bfe91750a179a8b24f4bcbeb0464fd0b65cd3decab3177f16392a0f99606bd073e548a2a76e426e8cce3bc39d14f32bbe6275534641957', '239582185cbba90896f7a8ac8bdc1a68', 200, 1, false, '\x4f010b0ea09b4e7f', 69, '\x959bfc69d0c29ef053d61d1ec183d20562f303c598604c6c1a16d29b616b7053', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 228, '2026-12-10T18:29:48.657686Z', '1146828caf5f454c', 'legal_versions', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x01fd77a6587bd256fdd78a0478c232314774b0c0ed6bea5d94543203c4c9ad763b66f5397d81cbd93fccbba45a51eb2d0217e7310be484437a620a08d5611ca665', NULL, 200, 1, false, '\xa7713f290b03716f', 43, '\x70fe57aaa00745b1fefb760060bfc4e0ea80a3b3ba10e9ff1fe538ac25518855', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 230, '2026-12-10T18:29:48.661432Z', '1146828caf5f454c', 'legal_read', '\x6dcf35795e86abcf47d1074730980a7da8b2fc18aa2c8953a00b19c0a82e005c', '\x0174e3c1a02988236cd148fa9b8265adacb5a7f0674eccf841a2dd75f03f0514397919268d162e345a1878b009f5165e99ae48119e5efab32694bc2b510f8ec288', '4a3367e838d137fe63033e08e22c3e5c', 200, 1, false, '\xa7713f290b03716f', 44, '\x01a1d30a39139087982f3fd13835ba72f5c5dfa52c7445ac4d25006405ca399a', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 232, '2026-12-10T18:29:48.667185Z', '1146828caf5f454c', 'legal_versions', '\xabec4a7c6e474627cd9c95c85173d75424493f810f763feceef29bca8a45bc32', '\x0103d43b255b74cf6967f2ab4b1c376f0a131407ab61c9489e8b2d3dcc5af22d3890168d8055b8def3bcf229d8829af66ca7c6817dd4ae438818f0ea24e29cf276', NULL, 410, 1, false, '\xa7713f290b03716f', 45, '\x8fb007de66f355be7765409ceb44f71eda693c04b410192d8537d2808ee0bfea', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 234, '2026-12-10T18:29:48.670566Z', '1146828caf5f454c', 'legal_versions', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x011bc61dcc72c2f59254eea77c5cc0cffaec2da84c6a2aedbade28437c02991ef3d80e7817c1a0529ad44f9409636bae8a7979b22eace8e471a101571504771fc7', NULL, 200, 1, false, '\xa7713f290b03716f', 46, '\x63f4409ceb6cdc854e2898bf1eb8db2dedcff2e896e2bc3b132ea8b04311106c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 236, '2026-12-10T18:29:48.674527Z', '1146828caf5f454c', 'legal_read', '\xa5212e14fdfe0f628bab5388b56ecd3358fd5f975d9836aa06dcabb77da8aac8', '\x01d0a82e6a598f72597336134dd2ee83da54eb729226f89945d782b4f4c0acc7880081b94e1889cc9da2a9648c80a5cb0762f5d641185bc98e38ba950e3ee7a16c', '3e7b8f332e43d28a4072f885e5d6f6a7', 200, 1, false, '\xa7713f290b03716f', 47, '\x7b3367265ab03a6f3430a1e6018b73c3a20e78cef284298d265a964e7b8594e9', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 238, '2026-12-10T18:29:48.679301Z', '1146828caf5f454c', 'legal_versions', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x011bcf55ed224c62386f68e56c0ebb5efa49ce054637e3b6a5cfb68e61560e6a1ff1751601ac9af51a8f03e5ccd2613964ab2a38e754f52e1b2f80f9462e7175d4', NULL, 200, 1, false, '\xa7713f290b03716f', 48, '\x25f2503945fea112b052de9c665578b786e6ac90fc3e48d623fa7b41608d40f3', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 240, '2026-12-10T18:29:48.682828Z', '1146828caf5f454c', 'legal_read', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x019bffd0d653ec2e088932602aa548657c0687c0144d1655fc822d0b83418c629ed39b093181828e5854208e87e3921bbe47ec5886d4230d0b985fe0f0c92182f2', 'cf2960911cc2da66e3d9f5186ecda6da', 200, 1, false, '\xa7713f290b03716f', 49, '\x466dfa41b5d21df208b5e9e3db0efccce404e7e18a552c8189cdc9baefd3f67b', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 242, '2026-12-10T18:29:48.687517Z', '1146828caf5f454c', 'legal_read', '\xa229c62a0ae438f09a24a73baa6f0a86b3872fde37e74deec52b77fb414d208e', '\x01d558f2987e27d8aba0fbc96c465d0dcec111f4406b6a9e594d33c683c4daf74c47e7c900d23e64da8fa6007e3db1cc5e3a1e4ce34b3c3604c17fb730696c147f', 'e18eefd060a43faee2ecbbe65372bb98', 200, 1, false, '\xa7713f290b03716f', 50, '\x2701837ece2d6fe92f048446e96430e75b15b763a7f10ad591e59e8daf25f9bd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 244, '2026-12-10T18:29:48.692349Z', '1146828caf5f454c', 'legal_versions', '\x1fba92f81b1f4adea180b6b541102ca86cb27e2586ba28a41e820b3e16fad13a', '\x01da7eb0b1b6fe43e0673238c2051dab1553d928e2f04af0849ba1d2d00f8323f781f6a845e69178aa36fc0259193ec75ba2cdbcd65f8e1f3921686160f6575f24', NULL, 200, 1, false, '\xa7713f290b03716f', 51, '\x7fa8d1cc265d787b2cdb879eb021f76cffb53941af65cc70c0c23feb07d76aa0', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 246, '2026-12-10T18:29:48.696031Z', '1146828caf5f454c', 'legal_read', '\x1fba92f81b1f4adea180b6b541102ca86cb27e2586ba28a41e820b3e16fad13a', '\x01f425701ba4ce7f72403b6145715f7a89a2146b8c01549b0eda17be12106dbec538e5e0c67b5b58b3283ad49bb3504904086ddc5492f7c789da36634d018d8e6d', '41502726da8199d3331543927f20357a', 200, 1, false, '\xa7713f290b03716f', 52, '\xa4412595a61723af390efeab51c6456582a27ce6f8b2b6bd9f519c7913f796bf', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 248, '2026-12-10T18:29:48.700633Z', '1146828caf5f454c', 'legal_versions', '\x54a632dad2c6d50f5426dc03aba866e7d8bcc3d403f781ca333fb362994911d9', '\x01a6cee9b49a14e895b2ce49a760b8107b1e190d1ced3643dec25268e99cc393aa493b0db60f14ee935d01de30afcfaceb4c0188898a1160ae710d3b11dd638048', NULL, 200, 1, false, '\xa7713f290b03716f', 53, '\xae70230f96f90689d06684c2d6a1cdeb7574d4e3813f565cb9bae5ac81fe0410', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 250, '2026-12-10T18:29:48.704115Z', '1146828caf5f454c', 'legal_read', '\x54a632dad2c6d50f5426dc03aba866e7d8bcc3d403f781ca333fb362994911d9', '\x01ffbf48a514a873d4f4c86bd3aa5f8990a4d105729a44c6857b7428d80d2f4cf7527ee4c60e46bb01bf339be0158533044caf5c811d5d0cbabdd8995a8c078617', '48b2523f865da5a39b4ce40764d1c9d1', 200, 1, false, '\xa7713f290b03716f', 54, '\x769bbf45e443aca55dcd7a7d1ab2578bb4fc006f4ec0f84853529bac01e86b45', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 252, '2026-12-10T18:29:48.708693Z', '1146828caf5f454c', 'legal_versions', '\x4d663fccaaffabd9009b5ae4aa9ddadf5869b8f74e0383b23b93f942e2432e49', '\x01feccd979b263106c7ccb4963d5cf47f213963f6bb2731369c21fcf88e18db49072270e92e0b72d267fade8a6c4daf1e9bab3c776675d92658c69c4f81927dbb6', NULL, 200, 1, false, '\xa7713f290b03716f', 55, '\x84fdfaf589ce5ce685354666307a7690b53afe81d63345c8450a814ad73e223d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 254, '2026-12-10T18:29:48.712257Z', '1146828caf5f454c', 'legal_read', '\x4d663fccaaffabd9009b5ae4aa9ddadf5869b8f74e0383b23b93f942e2432e49', '\x0156c1bd94acb2c8113545b99227e8a50ae0fae3fe8a6abe8dc17078c3e81702cd82ca48b6b39acefffb5547509622fdf9fbabd3de8cdf727b14cc1060b3fa03e0', 'c7de2fd7796bd55089fa3d4b779415f3', 200, 1, false, '\xa7713f290b03716f', 56, '\x47a957193d5bd90248a240b95804876cbebb411f841253278fc4274452c4bb61', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 256, '2026-12-10T18:29:48.71681Z', '1146828caf5f454c', 'legal_versions', '\x44918c36343a4ccf8daa2faee54f4b536c864d1bc022b0130533d3b0d0c52b2d', '\x01f52a4fc6a1d14fcea8759fef2b21d08c2001b6bb27292c45d4637571cb9b4535e0dead46c848f288ea1a489f8564ef3cc4016eb281583fa9c603af66e95afaf0', NULL, 200, 1, false, '\xa7713f290b03716f', 57, '\x2d186304bfc553b78aae66b530cf797caea1eef6b913b5e82ae24bcefcfd2acd', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 258, '2026-12-10T18:29:48.720541Z', '1146828caf5f454c', 'legal_read', '\x44918c36343a4ccf8daa2faee54f4b536c864d1bc022b0130533d3b0d0c52b2d', '\x013a82b600f10150cfa95c610e0a96bf6888b8208d2d7e96d81942db1c23323135ab5c6ca930ca6df46261246ff6d967dccedc00e39bd6509a40804e590ce431b6', 'd24f983fcf7cbda7f67b9e5c74023df0', 200, 1, false, '\xa7713f290b03716f', 58, '\x5f96455a29049e9351a430d34cb23fe1074471057e08d4c91991d0e54fb3c77c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 260, '2026-12-10T18:29:48.725104Z', '1146828caf5f454c', 'legal_versions', '\x7831ca98b127800336f841af44dd2523628a884839a8116f03bcaa8618f14b3c', '\x015d7d714c89dd9952da95d67700b8c95682b75cb8a87c4c52f590da74b9b863eb8c2d4d5225305d393ac1d983587bcb1fd88b5aaf611072ae0c4fb9f4c0577f5a', NULL, 200, 1, false, '\xa7713f290b03716f', 59, '\xf8232845119e297c6689f07b00e74dd50f0cd91ab3136f38ab0ed63e8fb1264d', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 262, '2026-12-10T18:29:48.728583Z', '1146828caf5f454c', 'legal_read', '\x7831ca98b127800336f841af44dd2523628a884839a8116f03bcaa8618f14b3c', '\x01b6d32211a14ec178f9b36e153f6e805dbf9e72b95f1a206dd597216660acb3a91b6450f52e2d0aab550c65c4bc596ff8ee6c2d1427cf210f46b075fb6036d339', '87f4ad55f3b96647912d3adffbf5e79b', 200, 1, false, '\xa7713f290b03716f', 60, '\x102b6d4b079b214f96ea14c1503426890d3f890b622e2934c7182ae9a727e0ca', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 264, '2026-12-10T18:29:48.732933Z', '1146828caf5f454c', 'legal_versions', '\xa991b502c79e2cfe576b378248b2de9f06363a16da5c964407507efb6eab0e92', '\x01ae798defa2ee1e93f6ce7d4db7d8f07df404014a83d6da45b3dcdabe1f3e0c0ecfd2f71733123d41f1d711790b8eec13649865ebf157d6422857fd1dd963525a', NULL, 200, 1, false, '\xa7713f290b03716f', 61, '\x1d6acea7046d42ebcf271074d990f087ffc02ed3444591a685bd2a784651e087', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 266, '2026-12-10T18:29:48.73634Z', '1146828caf5f454c', 'legal_read', '\xa991b502c79e2cfe576b378248b2de9f06363a16da5c964407507efb6eab0e92', '\x01e2bb3109c6eb0fb0fa9df33e7448932d8e012542055052cfa58eb2033580bccac42dba6ca7e178b65395171046fd7c0d9088955cdf59bca78a0a664564632aee', 'f2ab417e310cddad10e0759d9778b66e', 200, 1, false, '\xa7713f290b03716f', 62, '\xc54ff5500580be69487c96c725680e13f97d2fb54ead14f2bf6502e4337e0679', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 268, '2026-12-10T18:29:48.740946Z', '1146828caf5f454c', 'legal_versions', '\x2e71fc9c75cbd7a5c69ede15efccf7d596e7e4f18eef40a29b658b228368ca1a', '\x01886743a2d53012027bd221fc30a3e9ced50d7b04592789d2159f0fcd9d4a902f7ef602f51b4061c1b512db06d6b74fbb73ac1b2ff1c8bc648bbe74c1a37b873b', NULL, 200, 1, false, '\xa7713f290b03716f', 63, '\x89eac5d4ac01f17c45fb12015b02591b09472d9d14ff1a3105252d575c4da956', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 270, '2026-12-10T18:29:48.744323Z', '1146828caf5f454c', 'legal_read', '\x2e71fc9c75cbd7a5c69ede15efccf7d596e7e4f18eef40a29b658b228368ca1a', '\x01ce7bb645b0ee7255b493b4fa257a99c1a9e37535fc1410143b9cc3f50766dabf5589ec2c08b788e2e846fb9d76be8b45038e1934b9c85d37a154ae8d2f57b215', 'd6422bf4dcf0e44852548e396bfe04e5', 200, 1, false, '\xa7713f290b03716f', 64, '\xbb986ace92cd25dee603f116ccc8b7593949d7779c9287cc3e5397cff2726f6c', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 272, '2026-12-10T18:29:48.749158Z', '1146828caf5f454c', 'legal_versions', '\x3a6764a736c592ff794018d2a7c01b320767d20542c79dbe525fe9605e6482da', '\x016a3997a420eda77763f65d3a6a25a718460520b3aeeda0ae2778980777328564de8adffc65f1a3811a0fd8e827c57c70659867d3534c6e606cfe73f4e8f0287f', NULL, 200, 1, false, '\xa7713f290b03716f', 65, '\x072c00539333c96a22767951a3ac92379328475544e7be0d661ffc868591306f', NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 274, '2026-12-10T18:29:48.752716Z', '1146828caf5f454c', 'legal_read', '\x3a6764a736c592ff794018d2a7c01b320767d20542c79dbe525fe9605e6482da', '\x015b64caa10209dac5c34f1bfa812c8844e0ebd7e947035647e0f50cc211f8594aef5536fdf1004dcdca2189d4e2a9759f49ec052f446a4f33936572b0dd347c71', '9d5487d77d8328fdd4c1eeaf0569dd74', 200, 1, false, '\xa7713f290b03716f', 66, '\xb67755edd65f5a98e5be927d8f0181c606b7ad48a29a09e945c675e51835e1c0', NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\xabc7515a639ca277f09d390308266058', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\xabc7515a639ca277f09d390308266058', '\x4f010b0ea09b4e7f', 1, '\x01d9632e1645f8376cb9f49a20eb85f23ef0ab6bcdc7356d7b11daacbe03e22b54f83ff00d99f711bfeeb2469cf894f715bce277023da1eb8073f637fe');
INSERT INTO vcon.audit_key VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xa7713f290b03716f', 1, '\x01b8308dae0abc096f5254f236359ee90ee2da0e01127c23d3c1d9421a2d988d4b7c371398a231cc88a85ee905cb9a922d1d7cbc0c79997aba47918880');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\xabc7515a639ca277f09d390308266058', '\xedf7b1cc44c705ce', 128);
INSERT INTO vcon.key_use VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xe6e4905ba7c69a5c', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', 2, 1796927388265121000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', 4, 1796927388403046000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x3a020e1de5aeb3cc', 2, 1796927365069288000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x227d56f53f5f03dbbd601aec5333a370', '\xabc7515a639ca277f09d390308266058', '\x0119b978d49c7e2c74cdaae7247ceb87cb641745c4ca0e1d894be1b2ad4ac7b7682adf', 1796927379969149377);
INSERT INTO vcon.membership VALUES ('\xb2058c6d07b15c0af450a6f7f3966f2e', '\xd92a3b070fe9a2a356451b6172e3243a', '\x01835789ab9d9f940c79a2190c6806249204a7e78634060c11275399bd49c7c9d32661fb', 1796927381604201049);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\xabc7515a639ca277f09d390308266058', '\xc11ad3df133420d9e5710cb9f4fca1f5', '2026-12-10', 12, 12, 7401, 1796927388131227713, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x1f7a97ddf90f4752e8ad1028a2b24c87', '2026-12-10', 10, 10, 6237, 1796927388286085996, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\x113a2e9f7dc714c5', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-10 18:29:23.443387+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-10 18:29:23.476703+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-10 18:29:23.483705+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-10 18:29:23.48429+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-10 18:29:23.486318+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-10 18:29:23.489318+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-10 18:29:23.489869+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-10 18:29:23.494209+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-10 18:29:23.49655+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-10 18:29:23.497026+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-10 18:29:23.498076+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-10 18:29:23.501574+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-10 18:29:23.5083+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-10 18:29:23.510632+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-10 18:29:23.512922+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-10 18:29:23.517848+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-10 18:29:23.519426+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-10 18:29:23.523492+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-10 18:29:23.543373+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-10 18:29:23.543936+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-10 18:29:23.544355+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '32f91803210effe6751763030d96121a');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\xabc7515a639ca277f09d390308266058', '\xaadd9a70ad3e0f7f957eefed9f43968714e1f5d44aa3a193921fb2d645b997e8', '\x0182d51b4fe1fea49f9e508c04686a8d9e61246ad84a7cf8b6c7da54ad09f96f291833abe4', NULL, NULL, 1796927365080440000, '\xedf7b1cc44c705ce', '\x01d7541508253ddd2fc302596ab46380cf371303358501c63a6d1e312e8d64f61efa48ab35cf8842014ff35b45136d589baaa9def6a2c630f80304300a', NULL, 1796927365080440000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xff98985bb2743fe1da63aead0e10c3ed1df7fa2c0e6759842a1433b7715b45ad', '\x013411a44339e472880ea55bfc8aec4c0d01a366a4931c443c09e1e1139930b0622d431408', '\x013063cc19263929c3d1bd9b15576b42de8aedae6d613b410bb7c20a48d160', NULL, 1796927369755214000, '\xe6e4905ba7c69a5c', '\x01a116cfa88e3b5c73748561af2269535d815f1f6c2d86b675afd5c6f0c4e8f6f2dc921387abba1c28d48ccf3cfd130ceb3c475c8126d9dde56ed3fec9', NULL, 1796927369755214000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\xabc7515a639ca277f09d390308266058', '\x896f3edb049e5255');
INSERT INTO vcon.tenant_catalog VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x0440439c73beb471');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\xabc7515a639ca277f09d390308266058', false);
INSERT INTO vcon.tenant_lock VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x7ac3505952d2efcd732e23e860ad79c2c57403dcbbb0c74a9bfff8976433b828', '\x012823990d261374054b2e6ae5ccc4405cc59d2c9497cc3f63f3bc576373ab65fb2c194f6e810d859ed0fc4d81', 1796927383887721000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x227d56f53f5f03dbbd601aec5333a370', '\x013eed1de6f517b720fab70f216652969ed8e3f91e7de890a2c14338e0a3ce50c59625984cfb1aece5ff27', NULL, NULL, 1796927376890723425, NULL);
INSERT INTO vcon.user_account VALUES ('\xb2058c6d07b15c0af450a6f7f3966f2e', '\x0120ebc67b2d4497a0589c87f9cdbde40211dc71151f42d9604d1fe9e1771079198a814c855a7940edbcdd81', '\x7dfa8af18dea98f0fa6e29aa2f440008679136edb512a075bc95827bb360dd2d', '\x012822a7ee92954db21ef6efcb1c50f9f6e9401b7cde4cb8cc37bf3f73b56ac9732428342335d14428b658728cba4c0d671e6830c22ce507104b753e8ea3fef1', 1796927378400046857, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x0e2986fec48fdc7979972672d041891ab131104a43b20e29f7ea2c4011a7707f', '\x019f5a5e56fc0dd71ed92cc4333ea01c790a1ed1618804ef71cbf9693b4e404798b14fe81af85a355bc847a45d', '\x438fa9cb64add1c0476750af5e2af0f8', NULL, 0, 1796927383721121000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xedf10e09866f3bd3e18235f725ed1147f97964d71a85143905d5bef4fea84138', '\x018241585b3e751f46ddb67718bea63222d3c7f8412b13c40ac9f071f2c06a35a3ae11b4a9bde2fea2fcade259', '\x4d0e785219590ea26f7cbb7389646bf3', NULL, 0, 1796927383729644000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xe9fe39b0b1c4cf9922037a63b2d264465e964c235de0d76db56a1beddb2555d4', '\x014fec11d1fe307c01889bc05bc983547fdb6d1e0d6c82491f3d53659f88f97ec67ca17b0a49046ad0513cea0a', '\x3dd4c0b34a893fecc5eeadb2a21d6799', NULL, 0, 1796927383737882000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xe90658f537f57069248e5471405fd09dbfb31a12cd4d8826151a0cb45bafaf39', '\x012b4011403abd4b366049c085c475ab3cee89ea07a014b17cfd2ea566143c3d99576ea46ee6158157d501e6ca', '\x2dfb23af0c00fb3fbd71c0b5727e4b80', NULL, 0, 1796927383746111000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x4459078d7f103b25ed068380def112b5941d0074ad990379a9f91bbef926e4ba', '\x014ceae6834ecb8b56291a56c2a797bf10fa56d200b170559fa43d46c0c9840692ef302fd454febeaf02132898', '\x98a84c70abf2f6deb7cf44568968036a', NULL, 0, 1796927383660576000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xf656ab320a49cb592f9763bb8ebe16abcc08eb7bf639446a793363e58bbb6727', '\x01dff3cf99a7923aab56fc6720c8730d75e48fd2f4bece2c060a35e16b29ef838dcb82158461e705bbee34ff5e', '\x318d3f4ee81bea2a07d437d9ea3cda5f', NULL, 0, 1796927383672478000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xe77da0f88b4dfe9c5dd412dd56f332412144c15a581b0c3897d40234aeb3e365', '\x012141cc742d44c8e53eaa89366d07dce8a1880a3023f4c81bd52db637aca158b25ce4347099a6627a47995384', NULL, 1796927383769490063, 0, 1796927383681243000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\xd9aa9d60e23ec8c00117c2593cf4e6663d9f6e577098d2cb9316493f83ee88e0', '\x0100b78a617448fb2f5f02e91e7eb46be68bd0e0c7016f729f2ef7db25d4aa802579bc4d5ad4a787f69bbcb088', NULL, 1796927383775025436, 0, 1796927383690059000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x446f4c6b431474eae9d09d163405eff8e89c97878dafdc69b974ae8e061d7069', '\x01864968e2e3f323b8acb892d2f7e2560e4f03f9c7380582103f00fda69d05605063eb5f491e3880a555bcbc0b', NULL, 1796927383783598271, 1, 1796927383700080000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x0274da75df277a291db1a169c56500f88ef981b608c6771d3992886cad4b9fef', '\x01c8b88760a0a7049542959b1fb769e2be018fb64445a2b8c16f1e3edfe23d49087eb42da7548694609b5b6a51', '\x0ba738cd6dc2b0bd40421d014efe6892', NULL, 1, 1796927383711810000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x4cac7fa660e9122e9cb097e7738fb293b1f6bae1e7d8e6f2eefe668657f6cd6a', '\x01aa649a216ea6b30df08450d78508bfa2587f019aabf4965c8093b3c3a8f1f779aa387e32610258ef38460235', '\x41502726da8199d3331543927f20357a', NULL, 0, 1796927383831746000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x8f5e515f5f1fe73a5c626a6231a67fb7b650e253afdfa894cbe0e289664b3310', '\x012520e1682b9b65d50648e8624ac094e7d3ced0569feac71144f98dbd55d65bf548a33695a067d0c0770f7581', '\x48b2523f865da5a39b4ce40764d1c9d1', NULL, 0, 1796927383839730000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xde9ed315ab780d1b6f70a57f5ae5c703a1afccaa04a0ea0e414408f982aacb8c', '\x01e1ee253e59101394f0d587ab984241c62495b844ed16f3cfc677e236bc71fffa3c8e568ad04081dc0dc9be50', '\xc7de2fd7796bd55089fa3d4b779415f3', NULL, 0, 1796927383847688000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xe4176ea781db8175903405795a090f8b5f1b5a5990e660c84cd84facbcca6311', '\x01934936c15f1f8b74ecbf0b0fc6f19e9a0d01b27b145446cb073c6c7a940a801691d2ce0286a25af533f75a99', '\xd24f983fcf7cbda7f67b9e5c74023df0', NULL, 0, 1796927383855383000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xd8aec55c401110607011c4c5dbb2207667d41594646ebd94fd992a05e5f5960a', '\x01c083a68c51c7498d2c725ecf6ddc6246fcded6911a226833402c9725bd0d7be0f92400f424d46fe82c62f874', '\x87f4ad55f3b96647912d3adffbf5e79b', NULL, 0, 1796927383864407000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x11d3c92e1513eb86ff7e99b511fd1a5341b24652c2270868a4141f89a9098a32', '\x017cdc97e4e04ee3e4b3f538bf394cb4a311b7168b7b3d16c2f9809ef83d807939cdc73f77dc1a666db038ec6a', '\xf2ab417e310cddad10e0759d9778b66e', NULL, 0, 1796927383872660000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x5db3bdb9ce9fda2447137ad8afb505d32245d5a8884479a71e9dbc81f4950f9a', '\x016175ddcd834f3311c5e07344e0448421eb4c45df637a0dfd17a219f218a544c12fc9177f21915fb0f93694ca', '\x4a3367e838d137fe63033e08e22c3e5c', NULL, 0, 1796927383796403000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x2b1e603f69fb5447ea5dc59103c97fedddf1ae0a988026f3ed73099ff2fff943', '\x01c15d36c486eb45ad748812fd035cb93ce134c37518f0f828d0670583d747f040e5d646afd89b0ad1b1cf8053', NULL, 1796927383909728641, 1, 1796927383815209000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x6b84f18d97a960d73dd56a0090140ad4b3bbcc06dc22e56de754f979d84404dd', '\x014f7dc91b0862ca62762c1d6322eb6cb2aec897d668c26396f45c1001bcbeb262cc2872f59bf41acb36e2fc84', '\xe18eefd060a43faee2ecbbe65372bb98', NULL, 1, 1796927383823612000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x56889867314f3ae984e957b9b7fc066a145911585003a06df9a8a10367440c15', '\x01f59feb78f3abbffdcdba3fe2a3079aded3e078fd1be7f4e40b6121b885a3f5958c5be6a55e7e57ad4a71f6f4', '\x821737fee267e13ccb56ed9b4b852b0a', NULL, 0, 1796927388503468000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xabc7515a639ca277f09d390308266058', '\x9ad248d316f511d2013abd7533b576e66d5554552bdbb9839e04cb15cce991da', '\x016840523cc242fa281125e1abbfd72ef7251c84e4f1c65c9ff56c56f294fca9f98e822b2d1f070332590ba93c', '\x239582185cbba90896f7a8ac8bdc1a68', NULL, 0, 1796927388515619000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xd59fd0c894f6805bd1f5c5d9d595889f2a213ffdd849df4dc3556417825946db', '\x01a2a1d9f23a5565462d11e20b896e44d28b92d3ebcbf9c1fca770e41d42908658724c359f37cd893b28731bef', '\xd6422bf4dcf0e44852548e396bfe04e5', NULL, 0, 1796927388526662000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x3e6eb6ef9a7dcd4532562adf07c663c057782f5b39b70bf68171542594d6e24b', '\x0165cc6276bc5898e80eea8585a7e5b901bca3018e90c95e439266c3c6867c52279de599fa32a8dd26d2d0c588', '\x9d5487d77d8328fdd4c1eeaf0569dd74', NULL, 0, 1796927388536380000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x3e7b8f332e43d28a4072f885e5d6f6a7', '\x2b1e603f69fb5447ea5dc59103c97fedddf1ae0a988026f3ed73099ff2fff943', '\x01f128466dd7a90aef808e82cbc28bcda865e6fa19f7d57f6d803d2ab6b789073295aef022', '\x01b478dc8320ee59eec269d59d7b4c73317e2101d4619e9de8c10e6d315e', '\x01407ecc2df2d7cefd77d95d9e3c5839c531e412000d0066cac454b2b86b01902c8dc94e11', 1796927383815209000, 1796927383909728641, '\xe6e4905ba7c69a5c', '\x0186af2cd642b912a7d55c6b94465ad1c90cc69efe88abc1c0ec0fea46617b4eb529731dff7369520918c7c9ebeeb27c83c2d1f455bbc863e1f80d4d53', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xcf2960911cc2da66e3d9f5186ecda6da', '\x6b84f18d97a960d73dd56a0090140ad4b3bbcc06dc22e56de754f979d84404dd', '\x01e42647ffbde4e82f4025a4ebc66fe56a9adbe29a5c6be60d1451e6defe03862d36cde418', '\x01f5df473f659a3f5fbc4de26135364a7c89ccb09c3e65ccbdcfaf200ba1', '\x011e1372ba7e7124696605ab404432878263e8f6b78f2415b4dfbd338148f6e0b01991a9b8', 1796927383823612000, 1796927383922882000, '\xe6e4905ba7c69a5c', '\x0172b3ffb9ddee99028bd58c889cb3ce369042ee91e2ce8ba4c6a18c72bc44e31a47900a0f69c7cafc4bc2b169c1d2184cd3252d92f53a48a7507ef390', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x41502726da8199d3331543927f20357a', '\x4cac7fa660e9122e9cb097e7738fb293b1f6bae1e7d8e6f2eefe668657f6cd6a', '\x01b826674f57236ea24ee13b3dea17878c6cc40ac11f4ff0320904b45b0c70466340d9a807', '\x012038bdcc86ad0249080c6a90944505480402287e802a7b88ffd20e8914', '\x01192b83ee2fa90c321684459a2b1624f742534dd1bba42c69fd3cdb49d133556c13ef640a', 1796927383831746000, NULL, '\xe6e4905ba7c69a5c', '\x01cf79b40930d39b52c49247de7e7305fc6bd47d08119a2f6a64a9878f8b885fcd0458ab5bb155defd359c65b8280c28dc4047728357cb670c74a1f237', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x48b2523f865da5a39b4ce40764d1c9d1', '\x8f5e515f5f1fe73a5c626a6231a67fb7b650e253afdfa894cbe0e289664b3310', '\x015ec478b59482df397fdf33ff0bc4b3bd6539c819aac9d9b3857f697bfdf167c882196b33', '\x0130f9959f600521c9f82374eea9a0c799058aad3da105f2f32da81357fe', '\x014c7b56bd915fa8809bdba79c22c9f3c055a00bf96439b5a5e3ea447b576d11b89818326a', 1796927383839730000, NULL, '\xe6e4905ba7c69a5c', '\x0129556b8ddee2d739fb2e245c4f3dab5c2a6113c8d6d823bcd64f3d0cb0835b3ebd534405b52a1e537d4b82c18194fa4493223a7445f3ed9bea0cc24e', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xc7de2fd7796bd55089fa3d4b779415f3', '\xde9ed315ab780d1b6f70a57f5ae5c703a1afccaa04a0ea0e414408f982aacb8c', '\x0144ce4e6009edd77bc1acb18b1f0909877abf40309dd6c91fe62cba04e49d4ca78be0cf82', '\x017d9e0580e63362a31f5d88503f4f79a14ee1434e0a3eaa6bb7ecbb63d2', '\x0196193bd042b65a2955b428b5e7bb15e3a0e9512950d8cd76cc4679bfc53aa612e7d551b7', 1796927383847688000, NULL, '\xe6e4905ba7c69a5c', '\x019e7a9bf94637f5539e584b3d560d043cfae1a16147b3ab2303173f67e9469360981fab6a0314fba362b5779635b8db98f6335dbdc8be8b6da10e5b95', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\xe4372bb0596fa637be9e3666fba1052f', '\xf656ab320a49cb592f9763bb8ebe16abcc08eb7bf639446a793363e58bbb6727', '\x012466c70181e02f473c19830ee9fb44b8ed3ed974d9a5484240ad8a09585c7e03bb5b8950', '\x01eb16a4cca60141ad599f71912714d63387465b10d1a0d5b1b585b788b5', '\x01efdadcc16904f8ba229d27e37fdcbf41b10b6a14c5af64cc2f00d8dba7c87cc364eff7a9', 1796927383672478000, 1796927383764473000, '\xedf7b1cc44c705ce', '\x0180df6133244600721f49688c29eb7eec5171b83c3ca4aa437c6638bab2f3245c28657565fc1c728aa92225f33dd1bc426cfd81311c2ca9045fccc82d', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\xf665b3e1cc153ff8d97eb10ebf8b0e7f', '\x4459078d7f103b25ed068380def112b5941d0074ad990379a9f91bbef926e4ba', '\x01e70bd2bd76465bc5b81f0c001a0007335550ab76a170a6fb1d35de50dbf4ba4cdb34a6eb', '\x01b7f03007a521799bb49a204bdeb46d899f64c78d739692063f023e09a9', '\x01cbfa0748226098ee234c89576f56f12f0c7f16d7b44f318246e324348d0a0f82e71c65da', 1796927383660576000, 1796927383754645000, '\xedf7b1cc44c705ce', '\x01d403b3c509ebc2fefd524a0d73a5d73200b511b9c2b33921a3185eda6b57d51ec59f02604a6beea0e856852b649c31b5efacc72fb04e69524ccda16c', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x4d69f4f5c28d226b621b33044bcb7c8d', '\xe77da0f88b4dfe9c5dd412dd56f332412144c15a581b0c3897d40234aeb3e365', '\x019ea3680467d3b441fee8fa8c6bd2c6fd8b66d38fbc23e854261bae6a1a1121e2f3a55192', '\x017e43a9b2a9ee5f3bc154e8eae90d4bfeb7f52b99bf27916d11a5b366c0', '\x013658fdb25b8b5898795b7e919b358e8bb035b6f568b6e09bf45d35846f9808bd58684429', 1796927383681243000, 1796927383769490063, '\xedf7b1cc44c705ce', '\x019b2d6c32d7057d22d4bfae3e228253d0a02c51d5f93c0c6eea1674cc0a85f40a126f0bad8dc7489edc012c63e60f7a4a68646f2d9675c69b5c9fe7ce', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x235dea6c01581ddaac57a5404fb91327', '\xd9aa9d60e23ec8c00117c2593cf4e6663d9f6e577098d2cb9316493f83ee88e0', '\x011488ad22808a95cb71b29b23f371f5c37f653a6385d2a39f0714c8ee48ce7981e0b80b92', '\x017586bc3e358623f0b0fbe756a841fc04bc8075d0f3924ac7a3d8339010', '\x01671e577c5eb7607836517dabe374fe0582e50d741ad6882ceff00be67219b37fc17c8571', 1796927383690059000, 1796927383775025436, '\xedf7b1cc44c705ce', '\x01254a4e2d07dd6e036a129001519feb7832107710f7182ef0921e7344e07073f2ac62e06ee2279190f402df2ba0bd1aa2e9bca61c640d7e586e8e1e98', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xd24f983fcf7cbda7f67b9e5c74023df0', '\xe4176ea781db8175903405795a090f8b5f1b5a5990e660c84cd84facbcca6311', '\x01f801cb5f7159341f83c6763b15206dd202abacf78ab4762f54dd9b2ef41ebc2d504827fe', '\x01ac39a1ad39ec23ee9c1f6656cf7fd2a0d3de93ae5ea374f7dcae99058b', '\x010c6b1d043c9176c817190a0f78c3e1bca63647c53444345fa074d8d4037b97a3fd131724', 1796927383855383000, NULL, '\xe6e4905ba7c69a5c', '\x01a8c7ce33adcd7ff0b427ee6f654966267ea3d581359158a22c14e1a0c8ced4aaedf1c20a7e1f27fb582724c04e799be6c160576658ef5f47dae7b1ad', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x87f4ad55f3b96647912d3adffbf5e79b', '\xd8aec55c401110607011c4c5dbb2207667d41594646ebd94fd992a05e5f5960a', '\x0198b3c368c4c05131d0cd4a95edbc598c5dd83fa7727e451cfeba2ebd8cdb0ab25b0b0310', '\x017769704c38376597ab124d703966ff966efe9a56fd0d0e3561a4bacd73', '\x01f0ae325cc227fdcdfbb7d4f0c46d5f8ced9227d3fe7a74901ac6df59d354f1d76460d08b', 1796927383864407000, NULL, '\xe6e4905ba7c69a5c', '\x01c18000bd81e60a0c30bebba1527ee81374dadfcaeb68420cd0b5db5270d56c9744d0b1b52a93a012b325af2db070e2e1b530ecc97276f7f04392da2b', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xf2ab417e310cddad10e0759d9778b66e', '\x11d3c92e1513eb86ff7e99b511fd1a5341b24652c2270868a4141f89a9098a32', '\x018ca069c7c27fee3c7530d3c3ba2fd917b207b38cd22fcbc89992a30215ebd2fb2b3a7540', '\x01af7768396467b9d1c2010e016143ed6b131f3202669d6afeee6df02eca', '\x018ede8b9286faf89eb1023df61ca1ce7a062714989d64f19178fc2cff0ed2f1a3994d720b', 1796927383872660000, NULL, '\xe6e4905ba7c69a5c', '\x01c1730461d27338526492d2fd30fa7544d8c4c564b6dd69cecf7bd62b1b6d9da4d6f502f911191d22276e8a080775eaf65fc7d9fcc15f527068579f9b', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x4a3367e838d137fe63033e08e22c3e5c', '\x5db3bdb9ce9fda2447137ad8afb505d32245d5a8884479a71e9dbc81f4950f9a', '\x01a15242533be8272212bb5d273d0f7706e45b9d996c759b9e94168b5fc06caeecc772db5c', '\x01438258b6baacb7bfbd11fafb7ee26b491fda74fd3cea5d25f71649297b', '\x01f8029d93eeedc1d7d8959da9fdc8420747aa16f212e0bb6c2f692cacc8b1c92bc547b970', 1796927383881158000, NULL, '\xe6e4905ba7c69a5c', '\x0151a38302fb564322cf22e03c86c6263f3f08ede31d20a76e52474149c38116944f68d2be27f9d719582402a1859f6e910edefe456934216b2b493a19', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xe18eefd060a43faee2ecbbe65372bb98', '\x6b84f18d97a960d73dd56a0090140ad4b3bbcc06dc22e56de754f979d84404dd', '\x015b91f4949429600fa071fb94d9815f329cb06a29961935b088e42cc98efa002c1d917941', '\x011aeff65b2a27c6c12eeaa8940f40bcfe044155076fcd41683b7d48c3bf', '\x0165b97bef47c391fef08e9013161ac340952ce777b6e3b4e08f6869d1b84a581cfd00c236', 1796927383922882000, NULL, '\xe6e4905ba7c69a5c', '\x01936e4634475da68210aef561fcfd801f9f87e57ee67bc24b89e646251b39b37d80364ce4c5a454e13b557fdd96a74d63f0f8c3087902c7d2bd310b6b', '\x1f7a97ddf90f4752e8ad1028a2b24c87', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\xaa55a3b56f70b8fdf0110a6f7f5f2306', '\x446f4c6b431474eae9d09d163405eff8e89c97878dafdc69b974ae8e061d7069', '\x01ad022a031c2a8f4a6e952508334e3a1f52004c83c520a3a76e14a757169eee54135571ac', '\x012f6d6288b667c07329d64f9332bb82427964b522fc7a43d1d8ff9d5bba', '\x01f7cb0518ecff450a9cf1569a04c71d22679defbd935b2deb282ef89864975641f85ebf24', 1796927383700080000, 1796927383783598271, '\xedf7b1cc44c705ce', '\x010ace0499e7aa4e4e798b2db1d954cc7df0bc11734984455999a6db7c0f4250f3ded451013e1865dc4a99da45089d8d33042553f777ac8591ea80a5ea', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x0ba738cd6dc2b0bd40421d014efe6892', '\x0274da75df277a291db1a169c56500f88ef981b608c6771d3992886cad4b9fef', '\x011835b35e708a8fabacd75248b9f301e521903f029428dc14cbe86a7ac93245e7be6cd487', '\x018cf366d8af11bc2021f4902d617cfa48af87bf3435a0609e12d3390c94', '\x0163db8514e092967b182e6a772d89c7de387facc590c6710aadcbc764388f170460a2f5bf', 1796927383711810000, NULL, '\xedf7b1cc44c705ce', '\x0197297328f345b5447ed2e0e28291e04611ccd802514bac1e4c1912fd29467290b355ebe1fafaac8650859a47c3818b5586d8e1cf909464971ae355bf', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x438fa9cb64add1c0476750af5e2af0f8', '\x0e2986fec48fdc7979972672d041891ab131104a43b20e29f7ea2c4011a7707f', '\x0187e5b19c361aee321f423eed914c87b73e10bf430759add0737add25b4c51ec49810480a', '\x01b59307faa6f75d6455e539bb1d50b7930349818f12931be91a505daacf', '\x016f8a42d0b11e68c13112996944e57f5845a52f63c23bc093c6614fb2e63bbb37616007aa', 1796927383721121000, NULL, '\xedf7b1cc44c705ce', '\x013caaea2f0dcb4bd9d6844e52778c8e1cbb7164c8788c3973b6afb56f2ca8821a739f88b8bca9c171c9bbc4d54fe3506744e0a562ed3a5c56541f9698', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x4d0e785219590ea26f7cbb7389646bf3', '\xedf10e09866f3bd3e18235f725ed1147f97964d71a85143905d5bef4fea84138', '\x01b9bc9c8d28b31b18abe6e696154112fad307a9d027b2506308dad80d0ac83d963851c447', '\x01f503f546ae5cdae9cd3ef607b7ce975acb74837d9c1d578c845f010235', '\x0101efcdf0bb9ad5fb1ed13b3eb34b31ffa366689e1ccd83e97d14ed43b74798ebe902abd3', 1796927383729644000, NULL, '\xedf7b1cc44c705ce', '\x01af61b8747f5295d3592b3490884325f2d6745656f5ddeb4f2a01ac4226dac63c2f092a41669e1351cf927f5f4f477c7f14e3aefa0937601e140d1554', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x3dd4c0b34a893fecc5eeadb2a21d6799', '\xe9fe39b0b1c4cf9922037a63b2d264465e964c235de0d76db56a1beddb2555d4', '\x019d750d1e0c74638351be706d8e5ffc03ca1ee550580389fceb8ea63dbe5f67518b11b47c', '\x0177a73acd162f2e1cb59492a1ac57f0d454e01b907f2c3db2e98cf436a1', '\x01b9bfa179fa1ca598101d72c0c1b6236f227a5570eda8689e63447355dae9a13932632087', 1796927383737882000, NULL, '\xedf7b1cc44c705ce', '\x0110e5d005dd70cc70674e05b84208411650370cdbc8fdf1df016baaccea987f84d7ae044c78528da96a5a2430ad981b841b7900b0f59de756b0aa6e88', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x2dfb23af0c00fb3fbd71c0b5727e4b80', '\xe90658f537f57069248e5471405fd09dbfb31a12cd4d8826151a0cb45bafaf39', '\x019b003cd9e1d6bc4bc86bb1fe1c811691d0c9c0c6c0a92ef3053899c56192666275d43e52', '\x011279294ea3e12e51a4b2c558bbca7d3d5f3620a994fd0b8b1dc0b1ab6b', '\x01ec05d84a98c4cef168aacfa3866f91d82f0a2c3a0cc852638df7c0a4b9ab05ac7b57c849', 1796927383746111000, NULL, '\xedf7b1cc44c705ce', '\x01217cbd9dd37b76a9f2a5947b48e2733458e92c9e1cef104e49c832729794ad93ef86e4fbe1e966abafcac706d45257fa92f64c484d34e8b1c30c0f40', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x98a84c70abf2f6deb7cf44568968036a', '\x4459078d7f103b25ed068380def112b5941d0074ad990379a9f91bbef926e4ba', '\x01afe9918ee502885871820db1e563cb9a36532171133b5717a36fddc29e48df2a9799913f', '\x01a321f6c91c93ae9d28ba1fb6d4aa9169c0ab3aba4f8f8f8af92fb6bec1', '\x01d6edade5a5526e3f1084d2bdf678b84918b1a3004b954f2a807267b2292583fb9bfa64df', 1796927383754645000, NULL, '\xedf7b1cc44c705ce', '\x0192dd5d232ded02b31fb0e0a6074c9b1cc3bceeff6e046a48f6ff14159f7a34c648abcae834b540c88c47460516d80fd2aa3451353b1fab44fc0cfb3e', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x318d3f4ee81bea2a07d437d9ea3cda5f', '\xf656ab320a49cb592f9763bb8ebe16abcc08eb7bf639446a793363e58bbb6727', '\x0196f7c9e4b65932e37b35038d25c0eca254809ae5946a6593073958d7627be346b34c238f', '\x0189360deb2f58199ac192c703ab5cac8bb50baaf0cde0d3f23c0ab7b849', '\x01905a8425bd49bc9715ac37c24cb0e4f417e1042056e6869a592d67a2659c5587b1e7e39e', 1796927383764473000, NULL, '\xedf7b1cc44c705ce', '\x014b258fa3a72fe5bd70ce86562832573152b6d16e11f20212f0596ed146d91d1aff925b473e9daf25cfe673f5c45cb21f4948b05e62e406b7ec651c8f', '\xc11ad3df133420d9e5710cb9f4fca1f5', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x821737fee267e13ccb56ed9b4b852b0a', '\x56889867314f3ae984e957b9b7fc066a145911585003a06df9a8a10367440c15', '\x018a7bf918c42b4b3161cd7f836939648331699df71bc6a874121f7625af45445ba8e9ae1b', '\x01dde142ee2c7eb0bd631ad28b4cfacf5f74de19e186d7659afdd1fbbb86', '\x017226e59640b5b718bba9dbd0f2453bd405b1fa9ed1e36cf71f8dba8843114cb966923860', 1796927388503468000, NULL, '\xedf7b1cc44c705ce', '\x0128d1953cee6a743828504400521fb78add45b9cfd81facd4f753b475f3db406edc27be3672007421dd6af31b71fe5ef48e17f985df4144073fee203d', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xabc7515a639ca277f09d390308266058', '\x239582185cbba90896f7a8ac8bdc1a68', '\x9ad248d316f511d2013abd7533b576e66d5554552bdbb9839e04cb15cce991da', '\x01369f72404f927647b79cd23d30e376df1f4ae3364385e42b92ade41256acb10db0fa6ffa', '\x01aef8b911dd7466c20a720950d477a9d89f586511a70a98b10733777359', '\x015cb169422f1e1ec870acca9d3d8d349978cc6181a90ae5020e54002b35af768224da98a2', 1796927388515619000, NULL, '\xedf7b1cc44c705ce', '\x01e4d9f7aeac5b1bc52b9ea1be9586781f5825038c7901d97ec70164d693f5137c6ddd229ff27f427eed1d83dd504fc6a4b924e367f2fc3d2f4e69c607', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\xd6422bf4dcf0e44852548e396bfe04e5', '\xd59fd0c894f6805bd1f5c5d9d595889f2a213ffdd849df4dc3556417825946db', '\x01717e24ae2c415356cb4fc66caf8edb355054a9d4e815dff7f0c2e421c537a3e0cb0a6572', '\x01892c83c61bcac0494829af57184ad06872153936ca208779d051aa3ffd', '\x0122d1af6689c233a739229c673063534a476989adb303499c614841e3a08e109bf3f4a75f', 1796927388526662000, NULL, '\xe6e4905ba7c69a5c', '\x0180042c88bb0ac3ffb2b86bf4659d271690bf903da4e52cde63a7c76b270205c6f8047b89a7de2581c19e5812f0d392c929698fc8166d244d2a7e87fc', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xd92a3b070fe9a2a356451b6172e3243a', '\x9d5487d77d8328fdd4c1eeaf0569dd74', '\x3e6eb6ef9a7dcd4532562adf07c663c057782f5b39b70bf68171542594d6e24b', '\x0148ce9eee6710e9c758c72794ec3669419172d33ef0b2eda31cce783f75cfccf144bde864', '\x01569fc6814756d4e8309874168ce948f796f913290b324b9f4f2b8b327c', '\x015e485cd355816dcde7e9187242309391e18c7d4ee6c606fe11a26dca856f513176273f9b', 1796927388536380000, NULL, '\xe6e4905ba7c69a5c', '\x01a77bced69b812af10d59a2a53ed6c0ca1a09971038438e7107012c1d8038112032fcee5bd7e90115d57f749f0c595554651ac30fd9a4d2bcac075d3e', NULL, NULL, NULL, 56);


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


