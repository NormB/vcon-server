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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-16T15:47:30.468733Z', 'cli', 'tenant_create', '\x59e0c17bfd577a34910ed4e4230051c1dea0764d900c354d3d7e1db21b67d84b', '\x01808d0129a56da1663fb87f7ddb195e8459ef84541a313b20d93312af30b262690b9b1421cc2f4eb5e193b77859f21d4cc726fb44c1a663e2509e7557', NULL, 201, 1, false, '\xc23f829b00cf8863', 0, '\x887b6f860dcd348ca8b46127ab5fb583c807a090f38fee5d9fc019eb6957fcd2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-16T15:47:32.186578Z', 'cli', 'key_create', '\xf7a2662d396e81ac8a590fe7f0a0f276e5672e3a06c2d6a337016f983930866a', '\x010080d86365be1a8fd026052d014e36ca7ea6e0b3b32a394d1e5f5f8e8244f5b38948da9c62d23874dc49a34f', NULL, 201, 1, false, '\xc23f829b00cf8863', 1, '\xe4c6288c9fc5215866f9d57222ff6b1670b11813a4394d72802ac4e69d9a5e3f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-16T15:47:33.888261Z', 'cli', 'key_create', '\xb9de620f0b4833a9d4b7482229fe1a15700579666f03cfaac2c984945ac54114', '\x019ceb580a8f191abd134f4ccdeced4ad822700eda8e707c452225ce6762cbd4287fbd8b3d3aeeab8f6f16ae7d', NULL, 201, 1, false, '\xc23f829b00cf8863', 2, '\x1bf0b783182d984a67649b9d13a82b1d18f85f5df60f753b35363af4a245cd09', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-16T15:47:35.545837Z', 'cli', 'tenant_create', '\x041fbf37c18f1f10230a4048e66070f315155856dd73a9a4f01c7da0e4cb7a9a', '\x01fc36b753c88ca37af6a9ea5cb6aa65c8b3c1128aadfd1e656580eb7058e1f60e4416da1244303a9da5ef8a0bd5ea3ff7dc30af686ea03e42c4c61c89', NULL, 201, 1, false, '\xc23f829b00cf8863', 3, '\x81e9cf1f93be9fd6052ffb3aca5a573ce36a937cf4ef23ea5a46607acf3c5e6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-16T15:47:39.747029Z', 'cli', 'key_create', '\x7a13b49c44e180e721788ebc273a4525875134142b1f94901b149cfb8d5d8f6b', '\x015d6138c751ea5fa9a762a3e0ff71150c619afba9fc18c87979b120b942f4f94cb748c9243af073b075c56b93', NULL, 201, 1, false, '\xc23f829b00cf8863', 4, '\x5d2a5ea87b75ea553f902f17c3a50aac1f83c71cf22b3a34d6feb3dd339a1f88', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-16T15:47:41.462037Z', 'cli', 'key_create', '\xa49f1923656bb7694a80064653db1718fc461cc1590f908c16ff3084160ce1f2', '\x01086aafe3cde722cc1ee90b4be1eca24c9bbde74be04add03d21e213cd423b20aa6d1bc9d305a7cc9bb387bfa', NULL, 201, 1, false, '\xc23f829b00cf8863', 5, '\x8ee01ce6879f30c3eae1db6b6c7a8d0cc910c2423043883d11f2f5b535d3951e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-16T15:47:44.343587Z', 'cli', 'key_create', '\xa241653c15fba20b72e4dae299355372373e038e8c76f2da956975c23b8337bd', '\x01ea7a9426d5caf701bec71d08cefe3bfd66fd0c910475a2a1dbb963c8680b35da8f927b5ef937a0ea6023ebbb', NULL, 201, 1, false, '\xc23f829b00cf8863', 6, '\x17fb9144493b2f4af48eb488b09dcbb49a096d4dd532b0a864ff60d31735ef18', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-16T15:47:46.838011Z', 'cli', 'user_add', '\x6f6656e1fcc3ab4d3808424e7137271bfc419bfda3e017d3edf9f6b0f779f5a1', '\x017b1c040f5f137e0a1dd6de61a33fa6af049046b49582532a3f92e210e36be07558ace459193aad9bb83f423a0d54c2e6aa07aca9b6f7c6549d3ef844', NULL, 201, 1, false, '\xc23f829b00cf8863', 7, '\x45a90cacd183e55a8e234874d28d5f02a72eb6e1a7183f5085702da959001718', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-16T15:47:48.420171Z', 'cli', 'user_add', '\x48b5c7a13ce3eae6599a556a96a7f7b356aa1330de1750a8d4445185f140c715', '\x01cb91d7449854d510e9ac24778fb4882bfbd2f439791e5b6bd8967fc3e680e9df193b68479bddea1d5620653221332693e25f666bae048c848bab1dcc', NULL, 201, 1, false, '\xc23f829b00cf8863', 8, '\xc9f51a269779ffc46c4762b185d081e24058bdf16c8807e02c7a3f8186f8e0f6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-16T15:47:50.021221Z', 'cli', 'membership_grant', '\xf68656b8312ca65a9489f91b8c331a56920566777aa1622ab3018896f433ace6', '\x011c10b516c11f5ebf08a14f9e7e65e4c5033dd4f803e3800de7f556f98b308cc42fec2652798c58d5b8168eb888adabd584c842e822d65106221ec14b4ce6f6375591ffa501c583754bff35c3f5ba8d7b6b8cc744205a6feb9497f35c4289328197cd6b25', NULL, 200, 1, false, '\xc23f829b00cf8863', 9, '\x33b807324f650b6749a97aa5d44043fe8213f6b9a5e7c943ff761fe2593f4817', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-16T15:47:51.679117Z', 'cli', 'membership_grant', '\xfc7d482c657560965ccdaadc8f3e13c6ed7ca08983d787e55b4ab1790c7b53cb', '\x01807a15cfd2106cf48d7e41d78d118e196406fca668ce87ff99457f350ba57e53a6fdc1e8198700c42d13df0de489f2c3027e290a189bdb84724bf37a70ed941710a1f49431bb915a8d8c617855d09f85d697f74b967eed74f5ca499475caff47be67ca142a', NULL, 200, 1, false, '\xc23f829b00cf8863', 10, '\x1337f69202fff29b36635b0cd9838b83aeb8e499c5fc6d203f77b3b707f413f1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-16T15:47:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\xc23f829b00cf8863', 11, '\x58fb1523832fe6080a954df50cabcf08f0ecb5c13784caed17e54c565ff1fdcf', NULL, NULL, NULL, NULL, NULL, NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\xc23f829b00cf8863', 1, '\x01f798322bdf6e3642b61601bf297f8ff4cfb165934d51dc046ede36c1e568f36744e3893f5c7e223d20cc386aa48d84a9c44d63b01e43cc2af8c8e542');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\xc4a7d215d6f75782', '\x684c3db4fb796b3261081f608bd597ce', '\xcb44c00968c1a6000460d0d698835f22b08faf1ab543a4cd5c088d710232fa89', '\x018c669ac70a7e2830ea8f8848fc111089e81c7c5e98138afa3c1d85b69cd0539c', '\x01fe2906a763753312b1dff3328706dedb73ee58055905cf458780b11e73f385982aa43d06f08eb859021594', 1797436053888261000, NULL, 1805212053000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xaea99dbf1c738e89', '\xed8d37106ffc51c811180ddbdfebc76c', '\xde75625d0e99cc0d791c129c10afc59aaf195941567144e5eb1ddfb044f17c5a', '\x0129df008f89d890b075cc660347577d63f3a4dcf917669266026f315e44fbde57', '\x01cefbd3c72175337aaaf57a59971d1ed16e436365d063e8d26ad2e430c31866ff702d82a558516136041bcd', 1797436061462037000, NULL, 1805212061000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\x8c787cabfa2746a3', NULL, '\x995d8b12ffeffd1326c0fa29f529a5fcff07694c54e165cf456fe636b2d6ebb4', '\x0138e1ae1e262e172cf26b77f9f4839f674e858373e7c8dd232775ccc7b017bdeeef', '\x019cd77532e9180ad087a20d5f424326af84d5f8f36a8694ee736b5e51f0d29b', 1797436064343587000, NULL, 1805212064000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xdbf10bbdc32f9a0a', '\x684c3db4fb796b3261081f608bd597ce', '\xeff7f416588625878bcfae40219cfd068e43c5b35e626a3ab7f2996bb861e777', '\x01b51e490621b7f2fc651c78c39d46a673bd7aed6aba24a80285eb9059d7b58b22f8a1322c5cf06f3b985692a41568b0384bfa2852c2e82e289c', '\x01f4993e91feeda9408615b6ac0867e0f14bf617b21a665351f7ac1ac55a5f0f40b5983c657712fef5dcb172b791', 1797436052186578000, NULL, 1805212052000000000, 1797436020000000000);
INSERT INTO vcon.api_key VALUES ('\xe4a56a870ece682a', '\xed8d37106ffc51c811180ddbdfebc76c', '\x0935c2782dc8303c03c97d9b46b489f4321b770d95b27be1b0fd39997ce23f9c', '\x019773ca7dc4f1003c58e4bbf6ffdea4ab5ac184509a2501e28ef6561f939bef2b433973e1b02208c192c4b82a7b400c5bf01b010f7267c2ed03', '\x01652791107e9d8a53ac790532c1978c5d5cad540461a1cc280aa252777cb21ed807bc7650decef6463f0d91e900', 1797436059747029000, NULL, 1805212059000000000, 1797436020000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 2, '2026-12-16T15:47:32.19234Z', 'cli', 'key_create', '\x4a97b4a682de1a578fe354807ff1b1e5a169570385a1d3ac4b116586daf0b895', '\x014279fe91f518f11854a53affc05f961d89b09ed0cfa717378367151248ed3adf9fc96c5d504ec95082cb47cb', NULL, 201, 1, false, '\xb0f8faa988329357', 0, '\xb2956135685c095abec5ec41f7d5eadf9f385d3efe1afd766fcdb55823c4bf69', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 4, '2026-12-16T15:47:33.894698Z', 'cli', 'key_create', '\x2520be9f02c7ab535de61de71f5abf755aa9d74eb14720b5f0676f793f050a8e', '\x01d3115dd2594b4226ed95729646d3fbde0bdc7df1e6b0ff06446156daeab095b0b08b9293b569b1f241ee74be', NULL, 201, 1, false, '\xb0f8faa988329357', 1, '\xb1a6b2cd450a4638193ab35671dcdf7a74f9132560f5f24a51bc84d02d10e139', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 6, '2026-12-16T15:47:39.752336Z', 'cli', 'key_create', '\x701bb9e8a31f779b23d6c1395a6011ca8edf6706294e17e0698a5ce7d160fde7', '\x01081e56fc17ad4e3847596357cfc3b1b308834a6dd599f12e590d3aa8d6e10003512ff18d5342fccbce652e68', NULL, 201, 1, false, '\xb858a7cd695a2346', 0, '\x6aef5322c1292c56a6a8cdae482b5a84eb7ef38e3a9e232723be8fed499659f4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 8, '2026-12-16T15:47:41.467638Z', 'cli', 'key_create', '\x25203f7a790daf090144df76039f6938fc467120f91ccae3079c2841f496b47f', '\x01baf2e8940772786452e7ef6c8bec174a6a96f1b3f83f2752fa1017f1e3d5a3e1933cd46c17c074bb630d5ed3', NULL, 201, 1, false, '\xb858a7cd695a2346', 1, '\xb7364d32c317ac153aea3450741bab4360db7871f30c4bad3f7ab4f17d626760', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 10, '2026-12-16T15:47:50.028637Z', 'cli', 'membership_grant', '\xc7f1ac470e56ec6d4d10e789101cbb3111d32104dbd3df18ae73265137211b2d', '\x0105b4477291149574fed3152110c4deb77481754ad2f99324be6b12805644f808925520fdc668a1a8c417215d8a0b53c16f6e065f974c9cdbfc282b63346a3ec2e0f93a082e1fd91a8af59d1680cbdd85123bb823ba1486a0860c95c627a8fe72793ff42f', NULL, 200, 1, false, '\xb0f8faa988329357', 2, '\xe5be5caa4be6e7c211731a20c5ceaabf54e85ec3a827ee50e0a89b5d93f3509f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 12, '2026-12-16T15:47:51.68636Z', 'cli', 'membership_grant', '\xb2b7a0b08ec7622e24f0e8d503ba2d961e4f769bea9b928c56c3395e6e1de5c3', '\x018b34e179bd8841d725d78badbed5090aacec0318cfe21b18a996d4b762065c76889e0bf6a2d14cf5ab967f269cf12c1c4b582007ce1070b57eed86d3c2826316ea80a7236ad77b7f4bbdfa14ab736a2fb2d1f5db3f325f35c731608188f7ca92f7f4d2a1d5', NULL, 200, 1, false, '\xb858a7cd695a2346', 2, '\x952a45f028031a64b7c1e0610b0e188314f268681a68196a3b4a3b9a3130950a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 14, '2026-12-16T15:47:53.811409Z', 'dbf10bbdc32f9a0a', 'create', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01d647894c8efd7671202204df458dc6394667abd7c58192ffb7e1c91ae0754a1bdf607933ec93917f0d035fecb9f069e685cca9c32b1bfe311f588338c5112313', '7b423a69f71ab1d7ce7921381278a465', 201, 1, false, '\xb0f8faa988329357', 3, '\x23966ee2967537d95e63a92b3177f20a2a8ddd20d2689ccb5e6dc815e79832c3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 16, '2026-12-16T15:47:53.825514Z', 'dbf10bbdc32f9a0a', 'create', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x01dc0c3237b07bec19f168634e72e818d02d073d487d3fbfd311e0b45b06e4bb7d6ff68eb7889225b3b8df52ec41e8406e532e63fbd05b54504b3cddab215cf0b6', 'fffc064c2b98b62bda0fe8e6e17e8c31', 201, 1, false, '\xb0f8faa988329357', 4, '\x798e58670fdca0a1ea08a4e1e6e152388b4f58567bb8ded32631296572ac2381', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 18, '2026-12-16T15:47:53.837647Z', 'dbf10bbdc32f9a0a', 'create', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x018491894d8a4eb02035e60e80b9a046573e2de3991b1412c9eb9941bd53309517ea37e7aed4576da86ed127952d28998f0f3856b1c5f4876e28f05eb0c431a765', '217f8086acbaf7bae6b592ecc1f49d7a', 201, 1, false, '\xb0f8faa988329357', 5, '\xd182239a079a5bff3629ea4b8e39b1375fc746db8be563eef9934196890357c9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 20, '2026-12-16T15:47:53.851116Z', 'dbf10bbdc32f9a0a', 'create', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x014f10f21ffcad024660b773096f888f365c1d330e71d2e094a15321e6e8b40b361f09a49768e67f16795db4908f5fbfe87400c90047200e9b4434857a5f6470b7', '6ac1bec96547a5b48953038c08f36b92', 201, 1, false, '\xb0f8faa988329357', 6, '\xc9f63e81b6ec82a5e7e868ce8e6dc70038f7dbcf418f35dc03c26c5875aa4f10', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 22, '2026-12-16T15:47:53.862181Z', 'dbf10bbdc32f9a0a', 'create', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x014a450b909f04ec11c8de53edaf6ff732251ef5fc29693c16b08afed93a9555cdf2400c3276ba066600c0a6c6d52e51b4873906121fe433a6d4c0a6669f61b510', '3385a71e0891c9e6810ac9112c4aa5ac', 201, 1, false, '\xb0f8faa988329357', 7, '\x908c0a562d1c6fd37a64d54d23954ce4f8bbf3b0c9db1b57a7024390d706573c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 24, '2026-12-16T15:47:53.873673Z', 'dbf10bbdc32f9a0a', 'create', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x01c0e0b344050036897afc229b10a9a6f78dcc69b92a197ea003d63d414a7108e68cb55802258ebb1eb49ef1a83c3859c8bfbcab9f608caedebdc458aa4dedd883', '3f232dd7c0cbb6410e16bd1ce601a96f', 201, 1, false, '\xb0f8faa988329357', 8, '\xfcfaf9d9ffed3a413a88bf85299497b13ce10796b0febdde393107ef29d9aa2e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 26, '2026-12-16T15:47:53.884616Z', 'dbf10bbdc32f9a0a', 'create', '\xeec6331419b345a5d5502e043b596c1c2f0bd9a2f89c3f0b589df5a771cabb1d', '\x0106c847c64935cffd98919fff9215e37bf03ce8d3f528bdd35dd146e1df5c26fe85de5e1ab7a57ce0d1e1cf24b8479c9f5f2b99422dc3d9b9dc05f35c567f448f', '9928295506ab981eb24feb14e222270a', 201, 1, false, '\xb0f8faa988329357', 9, '\x927445a63d434fd3f65986c838a94fb20adb9ac38fa108923697872f517f666e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 28, '2026-12-16T15:47:53.895319Z', 'dbf10bbdc32f9a0a', 'create', '\x136f721a2ea5cf97f1591a69eb24f21e264052b57981c4f56f9e78330b121a0d', '\x01c708e2644d4823988a2b4b1982e25dda04f3f04a8b00f72e6fb0ed54e22d3a3f74d952af3177e912c3eb6cb77a5701c3f3b9094a2fbb3a30d397f7aa3a874a21', '3c0933c3b2f38926570cd01dafa8579e', 201, 1, false, '\xb0f8faa988329357', 10, '\xbc895b6f941bf2dd0ba5f697c3ad756f89368959753379eb39da5e9976f18b47', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 30, '2026-12-16T15:47:53.905861Z', 'dbf10bbdc32f9a0a', 'create', '\x2854570214c5a84de75ca3cdb1f29de07e42ae6233ae61f9891ffe82a572f8fd', '\x01e8cf8ddfe14e4c924e64132137f5f011ffd943dd5bcff62db90718db4ff22ec42fa2230e5f982878368e97796a63272e7f23a81251cb219221867911bfb485d5', '80cff1ffe2ce00f4aed727ade6de8fe1', 201, 1, false, '\xb0f8faa988329357', 11, '\xe0060bc90421d3c4a4653c665c040953facd5204fc35eb8d5fa2148944062a4d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 32, '2026-12-16T15:47:53.916611Z', 'dbf10bbdc32f9a0a', 'create', '\x2a6d1c8dcad2f024783c3a692af313bbf44401db6791b4f151d063f8e96b8838', '\x01bdbeae3e7f5e29647dca2854b5f2de0d3cf49e17a0a3999dd5fc6ee62bfd579e6120c4663a5e84aee283c785a6dbbced9e2dfa3c497542ecf1bbeb1d472dfa45', 'c663161481aa24ef61b14eed0ce44114', 201, 1, false, '\xb0f8faa988329357', 12, '\xfd983050f1e4e9b239c2c2c1060ac1aa8ac7db6b798574a103d3b3aa4cad8080', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 34, '2026-12-16T15:47:53.92815Z', 'dbf10bbdc32f9a0a', 'replace', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01f10b1a14726df62b2b00d9c6e6cd06226673e9b718ffe9e28e1661b8bdc661809bae53d94c42c12702f99e9481d63c57be8be14cea0227384252f6bc6145b3ba', '00e792529f966e279046d4759c498ae0', 200, 1, false, '\xb0f8faa988329357', 13, '\xbd77f12da9d5adf3d29391ddf191921b46ef17d43e20d1d0b651825843e081ab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 36, '2026-12-16T15:47:53.940647Z', 'dbf10bbdc32f9a0a', 'replace', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x011cb96826f8c5c69699196d5ec32e5cec890a30ebae2b1887d29cf2ba5525e27c71a5211e56ad50882983bda855499e9201dc126a3bb9560fd4fad466e9937be7', 'f811dc260ee4d84f69cbcce1a4f380be', 200, 1, false, '\xb0f8faa988329357', 14, '\x247a6f9dce897ac08373a6a371ed3d8088b6070bfc94f492539cd98e25fc47b0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 38, '2026-12-16T15:47:53.94789Z', 'dbf10bbdc32f9a0a', 'delete', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x0159bf34df691bad0c5ea29abed11c30fc391b4ad8d298795927942880d769c14f9a42ea3587f9201ba769affa55e2de543fa13f9e45bd3f801150cb67f3051f41', NULL, 204, 1, false, '\xb0f8faa988329357', 15, '\x2430acac34de4bfb533dc4529ffe5f57fcb7efad9a8bf6dae0d3fa054aa61d6d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 40, '2026-12-16T15:47:53.955633Z', 'dbf10bbdc32f9a0a', 'delete', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x01eace419255e85b12d75c53ba22fdf84e565d55b32d9ab32146bb5c3e56d935865be9f7dcddfbd17a196eeff0d909d120ed663076ad01b2b5f23e280ac36d2b8c', NULL, 204, 1, false, '\xb0f8faa988329357', 16, '\x83dc4326811fc59315f65568d105557dbcbf79aa3d4fff63a16440d80613a4ed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 42, '2026-12-16T15:47:53.962703Z', 'dbf10bbdc32f9a0a', 'hold', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x0129510691ebf3c5e2f176281826679c33e098303c2407a585bf6de0aae38a38da5df84ee53111f6c6707549d4512b9acdbecf9f32ee229b64fd0b1b6061f33e4e', NULL, 204, 1, false, '\xb0f8faa988329357', 17, '\xb860bd8bb30370d93f92fe97c0a0a9913b52e001e3a1770b4f66716c9e7e4997', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 44, '2026-12-16T15:47:53.968377Z', 'dbf10bbdc32f9a0a', 'delete', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x0153b599317722919a70ac7a58ba7a19ae718da8ce6fdd517df71a0d42c087ee7fd416c011a6df81ac45e6aef935e87973f0be020f1c5f25f9c1f6b0320b3b1a87', NULL, 204, 1, false, '\xb0f8faa988329357', 18, '\x645282fa4db9ec1a48ee02412b70bf89f63944ae64c2136e08077c87c7c19ec0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 46, '2026-12-16T15:47:53.975528Z', 'dbf10bbdc32f9a0a', 'hold', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x01e264a495da06acd92b8bc1e78fc720b6fb690b745a779df4901c84536c8a5336291a48f3ffeea739d92a08573c91cb0c48c7e8422f54b4fc272f320931224e8c', NULL, 204, 1, false, '\xb0f8faa988329357', 19, '\x2a76cef1765a99872e91b5a3f86dbaddaaa0bb4439b0bd225ccb691ecaef00ff', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 48, '2026-12-16T15:47:53.986403Z', 'e4a56a870ece682a', 'create', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x01db786d58b2de0c7be41bdf3b977841e065efa04678f869491eedbb09ebcc30e6a04f3d85b4651b150d82202cb40afdeb94aebb2c38d2b316752ff4551c41bbe8', 'da9f9e3367e76b5d56c73fd5f98b175e', 201, 1, false, '\xb858a7cd695a2346', 3, '\x390498d43e5ba9ed8633c1c440d532e90399a27241d8609e3753253f04fb9ae5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 50, '2026-12-16T15:47:53.996785Z', 'e4a56a870ece682a', 'create', '\x1c560e99961c38e548c458ee4ff2b7fdc63f706ff7d24a4a4fecb83aa31cc882', '\x013fcb8647e86df6bbdf15bdccfe548b5b8602d068750f3699ea9d6e08e052c23c3e55d008f6ab3bcd6eab1353e7fe50712bde945501b879be91adaccc9528491d', '3699cd094f5f02f857f58ef64759491b', 201, 1, false, '\xb858a7cd695a2346', 4, '\xbaf9abdb989858198519e34e5a4849bcef29d24ace223eefb7b22ec251cfceed', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 52, '2026-12-16T15:47:54.007358Z', 'e4a56a870ece682a', 'create', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x01f3f9653b35f38618e264e88001823bdab417870f2e45078f9ff59f31cdaef5559220a43d2aea2caa05daa59290559404a2b0e8afeeb5d09d06aeefdc9f1adada', '4d68d0ad0c03310768efa1eb65117288', 201, 1, false, '\xb858a7cd695a2346', 5, '\x0c866ecdf6a3865d1348028c697a34ce7d33956aaa12b74f3a9c660474e70e2f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 54, '2026-12-16T15:47:54.017943Z', 'e4a56a870ece682a', 'create', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x01d86e5460233c3c7916499975bcaf4e539b7d257b3a5002d375bff8e929aa0a9b15207b1cf53cf31c79272e0a15b69ee38ef4103f2d22bd5eb1d424b112e0f72c', 'cc9b78cc1e2a40f1319f5bd0392e1f73', 201, 1, false, '\xb858a7cd695a2346', 6, '\x799ebe38dcf946c6299a067cb7d16ff47ed69806700339445f1d520843949bb7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 56, '2026-12-16T15:47:54.028868Z', 'e4a56a870ece682a', 'create', '\xf5796e5a964fba2eb2cb681a145fdf28e76815dbbac82c39846df42b9c5d7553', '\x017e4347c28a76a4769be158a91a5bb670ca76f4e340b8542c6771825af20712a3e6cdf28776140456ebf39b7cd8e1d83cd21c6294ee35955379d8a41adbcb0aa9', 'fbbff8c9ddc9584d266d05d07575ccff', 201, 1, false, '\xb858a7cd695a2346', 7, '\xacae1fbb85d1442bdf645e2c30d6568ada3e3a341dd1947b1a5d5cfd1be45a5d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 58, '2026-12-16T15:47:54.040071Z', 'e4a56a870ece682a', 'create', '\x01108cecf9448c2d6abb7b990c8bfe50eb175c461b7cffb7ebb3b56033453eef', '\x0165ad7d318380e5474bafb180c3bcb192a7946c1d264cc43c3d4fec14e691f1e9757ada462885d474a28ac6aa5a171211016532dd21e558e96ba56a4869ac1e31', '40d1afcf21b25c1c42bdb89561f4980f', 201, 1, false, '\xb858a7cd695a2346', 8, '\x00ebe09867947fb5577fac85c60c439d45948d081369d59bfaa0972526be1bfc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 60, '2026-12-16T15:47:54.051135Z', 'e4a56a870ece682a', 'create', '\x5d8ac18b4abe3ceead50563883c0eb3e2244a3af8495a7ce8a94077799f20c40', '\x011d93355f7abc494f8305707f763f1afd7c6a8aa9853fd54d2bf320a7b5b912b2b7ce179a161371fd10ec254fcca7f8b11b008d760b52d9a9f086e8cf946d5e4d', '1a5885c424a3bfcb58fec2158a017bad', 201, 1, false, '\xb858a7cd695a2346', 9, '\x3f1b36636b9adad6d58adda62cdecf558c64658db2fccc045e4a4b19594cd915', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 62, '2026-12-16T15:47:54.062443Z', 'e4a56a870ece682a', 'create', '\x186ebb42a6eaaf481f445ad8acc7166d193da8a77d7445c4c79ea432732d7af6', '\x01f21bee8a81351f8d186bdc5bc31be2cc706ace5d165ca73691a21c1bc399cf323c4a7c6d9e1c7da3a9c090e3103c6f0f7a71d03a8681f902bb670d1251472329', '2c13ed3f0247073f9049f652a897104a', 201, 1, false, '\xb858a7cd695a2346', 10, '\xa268106f8494a422b362732d47b2bc66c22a22ebfe4d0042a71a5a849774e678', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 64, '2026-12-16T15:47:54.073141Z', 'e4a56a870ece682a', 'create', '\x571a4304648efdb6cf44455e5b0dbc7efa233673f97c815edf2f42e2a629aa0b', '\x01b44367ea385d0cec2ef9565b586e97e3262bb5f6c8adc361eef40d89a76f9391cf5f4b774b41bc38b0a86b050bb85f6f1b3e62a22683d58519a72d34353d54c6', '40444121f87afe068bea6181d991de0b', 201, 1, false, '\xb858a7cd695a2346', 11, '\x0bb739ca12984b2d7aecd9839fae8a295edb4aa288202a8fb6d67c30990d017b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 66, '2026-12-16T15:47:54.084002Z', 'e4a56a870ece682a', 'create', '\x0a4401726a9521918568cd4f6a68f5c920fd5e55acdb822e8b434235a8cd0a0e', '\x0151e97a4ec7e26c350f2d47b2f4b100d6fc114f039032e3d908aded835680587763584a0bea94d9e60e2decd8325591b69e7b747e312e4c4e839610987fd00a33', '46aa6838fa43c829dbbf9df83770dc0a', 201, 1, false, '\xb858a7cd695a2346', 12, '\x8dfda5a66b2a7ce3d0778e75a87dfa88c7be1d9a87c4deb4020e6e1a650bf684', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 68, '2026-12-16T15:47:54.095489Z', 'e4a56a870ece682a', 'replace', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x01aee7cb70adc05dc3b121416244cb28793fb20c28049c7cfded5ce7f602db5723b643915dadea3e59b2ba3a3d609148a60b17de036542bceb49a59498bce6861f', '21a5f327be1f6f5e8f8d86f491a4cd64', 200, 1, false, '\xb858a7cd695a2346', 13, '\x7c6990a8cd1055ca8ead4fe159b9f87fe0d3fe24dcc9ad370cac2a93bad11216', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 70, '2026-12-16T15:47:54.102994Z', 'e4a56a870ece682a', 'delete', '\x1c560e99961c38e548c458ee4ff2b7fdc63f706ff7d24a4a4fecb83aa31cc882', '\x01c5ec0379aafce6a2bc0dd8ae9e8c093a58bfb5aaa1af3a0c61110e5f3731d810a190ecc3bc04ded002b5ae0ff8c3e0919109444709150300e933cf72dc5474ea', NULL, 204, 1, false, '\xb858a7cd695a2346', 14, '\xfe3ad8bd295d60f20d9892b85a2e15011472c797ce8dbb0e88f67d09fa83225d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 72, '2026-12-16T15:47:54.105347Z', 'e4a56a870ece682a', 'purge', '\x1c560e99961c38e548c458ee4ff2b7fdc63f706ff7d24a4a4fecb83aa31cc882', '\x01e152578801f34f3c6feabd308904b97098db2d944fc34b751ad5809480cb1bb57a9055285847a20ff7f712a9d6d9786c49eac2e3eb1d8411f4bdf763296ef055', '3699cd094f5f02f857f58ef64759491b', 200, 1, false, '\xb858a7cd695a2346', 15, '\x2088f2c7e496d4620a26faaf4dff1e81c5d32d8a30ca2c6d19ca2cac53b26170', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 74, '2026-12-16T15:47:54.127096Z', 'e4a56a870ece682a', 'hold', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x01747f643cde0047914dcfc220667b48ef8437e322be4b037960ae5b16168c3925887458a8e7266aa1856a08a82484bdc7341e14ec75d26a59eaf1b915e2fdd11d', NULL, 204, 1, false, '\xb858a7cd695a2346', 16, '\x6761805a0b94c7516e8de895691f33d43b1bdebbb6ac1727f9e37489f40692b5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 76, '2026-12-16T15:47:54.133596Z', 'e4a56a870ece682a', 'delete', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x01d7c33fbe4bfc1fb82a6f6409b9774e63128e19c93b98a3f0715d6c1b9ec033460bf0a1ed1b9d282a5b481c1fac6966343a5d7e7fcf5028c8ce8bdf3672db7ccd', NULL, 204, 1, false, '\xb858a7cd695a2346', 17, '\x5914ed3f2143c251b13c3548fad9a6b6ce704bbef95111572d097178e732823a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 78, '2026-12-16T15:47:54.141667Z', 'e4a56a870ece682a', 'hold', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x015f014874f1837de8d70ac077b83a77f023279909ca46485aafa884e30d1254a1c5bb10bf8c8812ed400cbd4b3776cbdbcdfe2299f0663b2aec60f46d951273b6', NULL, 204, 1, false, '\xb858a7cd695a2346', 18, '\xd0cfaa789ae321215d7477475e5c95c1d6dbcd9edc1fa48d0617233f22fa6627', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 80, '2026-12-16T15:47:54.152671Z', 'e4a56a870ece682a', 'replace', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x01844310e736686593dbdc42b835422326a7095c86e3353ab654eacc55e8865f10da99349891a03a60568d48d7923ac2deacff9f3cd4fa207fe43c07efd3074794', '945e98e0ab0d0da28eed4ba0c1369a87', 200, 1, false, '\xb858a7cd695a2346', 19, '\xe4678865a7991591f76a1c9ddf28fddf05cabfd250ea1ef499cb21cdd96fcc41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 82, '2026-12-16T15:47:56.125042Z', 'sweep', 'purge', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x011fcec340ba62675507a89c6d9a2b7b41fbfa35838091d81e748f23281b709750547677a159e7bd631b447ea529137c471a757497b4c634bde34aa86b02e28579', 'da9f9e3367e76b5d56c73fd5f98b175e', 200, 1, false, '\xb858a7cd695a2346', 20, '\xaf42c4d780f3e937f02618187224ba135af7c10a6cc9fcf30f67de29899b3adf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 84, '2026-12-16T15:47:56.488226Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01ea171978c92743d434c68c8a324a0ed9a5c2712947cae8cc9a82a28b1cc29bd8fe143f7628e74327eb52e2f27bea9421ba4405670885f4fc7273797f63aeba7a', NULL, 200, 1, false, '\xb0f8faa988329357', 20, '\x46c1155f8cc1dd056b688da043558c2a2c581dd16bbba0dbcd1b42ca84987fab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 86, '2026-12-16T15:47:56.494669Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x0150c377425c191cab81112a8180913abaf31c49aa474551c3195f9daa8ad91eee70cfd8b8d07412bbe682714121374a3aa7cee08fc517e01621aaaa3f7bcdbe30', '7b423a69f71ab1d7ce7921381278a465', 200, 1, false, '\xb0f8faa988329357', 21, '\xad53f541ab7aea8f698668b1b077d8576c38dcf07350aa9d0767d1232c4643fd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 88, '2026-12-16T15:47:56.502543Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01c6a0899574c0b2e124e653304e5327bfc3542f4e669874ff350bf93294b7346056d04e37554161d084823a3e25aefd7b966768ccc8e3db02b5bd41afc6a5e26d', '00e792529f966e279046d4759c498ae0', 200, 1, false, '\xb0f8faa988329357', 22, '\x37f10c567815e60af6df3d00023238f106541214ebe328053c22f770715a43f5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 90, '2026-12-16T15:47:56.510152Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x017e5de463c7966be4786a8201174689a8c05cf92dacbb6a8c87e2456e7de017c21d6d392f53eee045c1743b0cfcc534e41dc69d36b7281d56989e8b48533d2f8c', NULL, 200, 1, false, '\xb0f8faa988329357', 23, '\x7ee06c7c83d305e0b8aebd40d5c2408557fb194cc8ffa58ce8704f75b67f0a63', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 92, '2026-12-16T15:47:56.515927Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x017f3cf6e3bd091586e8ecd761e3175cc627f74480c57aadad2470c103d8a5407afb6fb39dc10fe3efb16cc62a5107ce6086231756939230e6dc7e538cadb3452a', 'fffc064c2b98b62bda0fe8e6e17e8c31', 200, 1, false, '\xb0f8faa988329357', 24, '\x437123ad3c5b5e3eeabaf61cf147c840d6427128fd5b8b571ad3349266b414fa', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 94, '2026-12-16T15:47:56.523237Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x01cbb4f7fa589dddf39d8dd914c544a78c7cff625c8da428d29065610af87505f97cf7a5707c57386ab5dd7e68f0504be15ea6b6c8e99adcd69d9d6c8e611f7188', 'f811dc260ee4d84f69cbcce1a4f380be', 200, 1, false, '\xb0f8faa988329357', 25, '\x076e925bd7d7509156c80e0decf4423ec1530e9454313d02b30a3693d6c962b7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 96, '2026-12-16T15:47:56.53007Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x01ecbba14aeb69c09fe755a7cb7f57529caed5b68f39555f0090186ba82b34ff978fb8e31f71c377034894139fa43e8892c2ff3ba0fefc4ca2aaa09754c5ff156e', NULL, 200, 1, false, '\xb0f8faa988329357', 26, '\x22139424038069c2a41e751ae78e2b890af0fc21238eb887e653e183f4599884', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 98, '2026-12-16T15:47:56.535576Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x01779ba7183f7fed8802b1b15dd86f4fa09db098ecd3b6302c8ddcf10f4842cdc53f8ce62a9e0b6b75d0e576e20a138564d5ffef8ed53cf8eaea44c26baf550061', '217f8086acbaf7bae6b592ecc1f49d7a', 200, 1, false, '\xb0f8faa988329357', 27, '\x61985c6230dff4639524feb3241c06d75106cc11a83b50d7f3f553516ddf5c4b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 100, '2026-12-16T15:47:56.542464Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x01c9871363c906900e88c750615951d44c10f319e2405bf8386a3c30a0eb87e5c0c8370b3d0466d70337f052fe952dd79eb0af264327b49d14ccf32baef59a5596', NULL, 200, 1, false, '\xb0f8faa988329357', 28, '\x53031436f7104fa3e2303231dc6113c8a1ef3e6339f1b9fced382cc262b5b3d2', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 102, '2026-12-16T15:47:56.54806Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x01646781d496411c138d5d3412e036e5487b80dadcbe98b9a768b337981a6b6d02f62058a875233af4ee324430a6b2bd4d2ac0553f22d1a1b35c45fda8eb5e2350', '6ac1bec96547a5b48953038c08f36b92', 200, 1, false, '\xb0f8faa988329357', 29, '\x3c6e0304c0355a77b4765e182988e532914992a7219f03d7c882456bd8f581db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 104, '2026-12-16T15:47:56.555054Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x0152a7c190808b3cf18269f77bea1aa0c53fbda13d3de20222de37eddd5b51d0b3a88050ec5eeca6ef2ac2eed11a2c724547ff9a891e1dd6e918c0d1cbac21fb1d', NULL, 200, 1, false, '\xb0f8faa988329357', 30, '\x39d5d43ddaf285f66024edde7702a9697e6059caeb75b4a4dfb0d2083551da5b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 106, '2026-12-16T15:47:56.56061Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x01a9237d09a414857a99410a64cca2b4330658ae4dac6ad031d8d00be3a10fe7f24e50ba3034cbb155a9c2d6e6e94ce686d26b25721b78579895222f335f1455e2', '3385a71e0891c9e6810ac9112c4aa5ac', 200, 1, false, '\xb0f8faa988329357', 31, '\x729d50d927fc1c48b8cf53507b294e59957ff045c00353a4c231a4e98e76ae8b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 108, '2026-12-16T15:47:56.567293Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x0167dd1c55a26a333ebe22715de3efe10125fa18e9fd6d49eba325f331b37dd07138e8b406608de3d4cbb6d81d791bd7303b209164e270c4bd13d28d9339e567b6', NULL, 200, 1, false, '\xb0f8faa988329357', 32, '\xd5ae5598af812c530ebc549b7aeb2ed18564ba12eb4e33cd108c302bc006be4c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 110, '2026-12-16T15:47:56.572726Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x01b1a96c4070d190c2e96a3e7070737bde856de9f3688c62ed50ee61e4d47c9b8042dff5a3dd33ee637f737fd84a62dc452704c2fd1b5001636a395eb32511715a', '3f232dd7c0cbb6410e16bd1ce601a96f', 200, 1, false, '\xb0f8faa988329357', 33, '\x4cc8777672e22219f27b2f5054d15f2ac9be630021c7ef5cc2888e21ad47fec8', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 112, '2026-12-16T15:47:56.579608Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\xeec6331419b345a5d5502e043b596c1c2f0bd9a2f89c3f0b589df5a771cabb1d', '\x017738307b1e54a4d5cd74bba55690bd4bd33a7518847978569e8bf5c1ff613f8d3f9205fd0368a7a85a58e30a389c960d4326677b41f329ed1f69e6bd2933af07', NULL, 200, 1, false, '\xb0f8faa988329357', 34, '\x06bfac82045d6c4b73c2896aed7c34ab35f1ed7bc071354c0caed1132c412cc3', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 114, '2026-12-16T15:47:56.585141Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xeec6331419b345a5d5502e043b596c1c2f0bd9a2f89c3f0b589df5a771cabb1d', '\x01cfef3d92a4c36d42051aefd729097564cbc87c05e2c8231b8ca0638aa8d176428a1282e44f3b24eed287bc4006632bc3b03cde0d7d9475848a8e3ddce1eeaf44', '9928295506ab981eb24feb14e222270a', 200, 1, false, '\xb0f8faa988329357', 35, '\x289d593e40730dfc85d168ebddd61514c129ea8f5ab3db8b3bef5d61293b7877', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 116, '2026-12-16T15:47:56.592087Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x136f721a2ea5cf97f1591a69eb24f21e264052b57981c4f56f9e78330b121a0d', '\x017a0ec9cd189e3bae00ff1fe98d147c3a18773ab75c91cd401c557887a08d98696dcf28fb8162ff49f288c917d53985f395bb13261657b7449294e36935c4355d', NULL, 200, 1, false, '\xb0f8faa988329357', 36, '\x33773e5eac77ee0496e3f2004aa49fcef406cd131355ee2de252296a7265dbb4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 118, '2026-12-16T15:47:56.597719Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x136f721a2ea5cf97f1591a69eb24f21e264052b57981c4f56f9e78330b121a0d', '\x0116c92dd2a5c59329f7ddf6092da0d885833db989d7422488729f4ee23dfff27e3ce702e70b8581126640490dc3d62d9f2b88caf51f74f7e8d8ea2f2e893d4959', '3c0933c3b2f38926570cd01dafa8579e', 200, 1, false, '\xb0f8faa988329357', 37, '\x8f8467523d8763f90b4f5a5cb7aead07135b9dd37034d46a977fe35828d9ffd1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 120, '2026-12-16T15:47:56.60437Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x2854570214c5a84de75ca3cdb1f29de07e42ae6233ae61f9891ffe82a572f8fd', '\x01b42f097d2ff1310650fb21ad20aba799226074ade8ee8d1b625bc94a9a6ad0e04ec264337bfcd61cdf5ed0bb9152f02284a9d4574692d690c240eefb09821965', NULL, 200, 1, false, '\xb0f8faa988329357', 38, '\x57118ac823bf932ae4a3588f56c8f70dd253af155ad2a06d31d482c9c7d2874d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 122, '2026-12-16T15:47:56.610112Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x2854570214c5a84de75ca3cdb1f29de07e42ae6233ae61f9891ffe82a572f8fd', '\x01625d0bd784a7226facbbec4d9e96882d3829e6232318d052a443e9467d306ee80b6ce442b740d50b9f4523825e03c3890bd423fd6a81397d9852c293615cc479', '80cff1ffe2ce00f4aed727ade6de8fe1', 200, 1, false, '\xb0f8faa988329357', 39, '\xde079e4cd1df8723ff5efdad498f39c99570ff2b87eac6c1cce8712aae563396', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 124, '2026-12-16T15:47:56.617162Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x2a6d1c8dcad2f024783c3a692af313bbf44401db6791b4f151d063f8e96b8838', '\x01060949e19b31308b3fce191b26b655fb1116fc3480c3c4f4c56a82cee60011a5ea893f99f4d83d886f616797b482e491ffbd4b52da63fe747cb5485c34b0b236', NULL, 200, 1, false, '\xb0f8faa988329357', 40, '\x547ec6ea4d689dc32a4e5bb5c8306afa13fcdef739af058a619f05e627bfd966', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 126, '2026-12-16T15:47:56.622867Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x2a6d1c8dcad2f024783c3a692af313bbf44401db6791b4f151d063f8e96b8838', '\x01436761df3559457518ef5ae935d773207bf3d3b581989e3c98158ab7831aea146500854d2d47c067b0169775599530e66346c3be016f074095d632c1d7c0bffd', 'c663161481aa24ef61b14eed0ce44114', 200, 1, false, '\xb0f8faa988329357', 41, '\x8739ea6008f5c7be9164ade867b088cd8e9b89ea4c9cf63a8c6c6539360f4501', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 128, '2026-12-16T15:47:56.629692Z', 'e4a56a870ece682a', 'legal_versions', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x01509c3b0c1a80f40015e801575e2f13cf89a644a8234e2e6d165841c8bac1c1ab3ef17ea2570a4426d2710f9c6ada61355cd8cc66e6769d4d51f54e8878d68372', NULL, 200, 1, false, '\xb858a7cd695a2346', 21, '\x4dd72c63496f2bd8b6bb158cd91f8ee9c6ca000b2ef9763513085466786b0355', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 130, '2026-12-16T15:47:56.63546Z', 'e4a56a870ece682a', 'legal_read', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x0104ceb1cc9a745b612a57a8ce9e59fd751519a977ea10833aa1a669d8869b3fb5e59c1fad93484e47f53e7ed92c25c8b646a85e96ea522f06ce8e74dae203a0af', '21a5f327be1f6f5e8f8d86f491a4cd64', 200, 1, false, '\xb858a7cd695a2346', 22, '\x5e5fe5553b7ffd626eb90eb702c72807b14aa979ca33e27b05505d1352c0c815', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 132, '2026-12-16T15:47:56.642191Z', 'e4a56a870ece682a', 'legal_versions', '\x1c560e99961c38e548c458ee4ff2b7fdc63f706ff7d24a4a4fecb83aa31cc882', '\x017818dd3bf415d1472e778692b3bb8514ae8ca356f09c5737525c1d26c4de1a397be20e79563c7651d2a47b729d3a66d163b3745f363cfbb9c7e00d543f524042', NULL, 410, 1, false, '\xb858a7cd695a2346', 23, '\xce7da4936c4f3a2b0187b22809d0635c9bdc9a7151beba80e88bf4d643d908db', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 134, '2026-12-16T15:47:56.647303Z', 'e4a56a870ece682a', 'legal_versions', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x015ced6512c39a358f7fe11afd9201a5ca71f53bd0152b7d51df3f8eca6997e19f068122bfb5257342efda89f61be0239987980afcdfc81475b07d8bcbb9ef7558', NULL, 200, 1, false, '\xb858a7cd695a2346', 24, '\x97a0e7874fb6f8374cba8e96f99d6237046c2a922ca3101ec7cd6c17b46209f0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 136, '2026-12-16T15:47:56.652668Z', 'e4a56a870ece682a', 'legal_read', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x011b69553bab4ac70371447b160ec691bf9469c912b75c113025bb25d9fe268101dc608fe209788d8e4f5f91f8599f07bc7725ba01b4ca1b2c57f70917dea5fbf8', '4d68d0ad0c03310768efa1eb65117288', 200, 1, false, '\xb858a7cd695a2346', 25, '\x7d8269f6d9b7d049500abab8d6ea3047a54a00e8f515852959f688caa295131d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 138, '2026-12-16T15:47:56.659469Z', 'e4a56a870ece682a', 'legal_versions', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x0194344d2941158ccce03e3f8c066afc11f41b1238ead48508bb1800fb6c6270fd98bb05cff1501227610c18b3a10410c3317e631f30352130ec0bd85f1e9308d5', NULL, 200, 1, false, '\xb858a7cd695a2346', 26, '\x6b328714f3b61cbc3dc0d9301335fb58f08cd9537f07427d528f03f1c72bc474', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 140, '2026-12-16T15:47:56.664934Z', 'e4a56a870ece682a', 'legal_read', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x01ea1df8d658bb83068b2e85f33957fbaf9eb2d140da80e0c9fcf9a3f21b84c73e15e31f0f50317e7c6f73555510f0ce7c46a91c6bc664dab53527965ee3c90cca', 'cc9b78cc1e2a40f1319f5bd0392e1f73', 200, 1, false, '\xb858a7cd695a2346', 27, '\xb56f197f6b92448fb77e20ca494e8dc756f2f791611ae90986bd94085942518a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 142, '2026-12-16T15:47:56.671634Z', 'e4a56a870ece682a', 'legal_read', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x01febdc28577a2b709096e7169a90729a8609d365d741e0293584d0996f5c1871d7b74e27dc48d8c4b5ba7116cbe0f38a657d68ebe2e7b0a74e3ac0095f664d800', '945e98e0ab0d0da28eed4ba0c1369a87', 200, 1, false, '\xb858a7cd695a2346', 28, '\xc04684a226db4915aa564f0c51123a9d75ad4fa81aab257a8532bdd059012ae9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 144, '2026-12-16T15:47:56.678284Z', 'e4a56a870ece682a', 'legal_versions', '\xf5796e5a964fba2eb2cb681a145fdf28e76815dbbac82c39846df42b9c5d7553', '\x01646285f1226e1946f1c9ab675379a853d1aa24cd058a592bd01981d5d87a7f55b65ee2e441918aa4e0ff7cdd9b06504edb243f8c456d1b953a09a73088ff7834', NULL, 200, 1, false, '\xb858a7cd695a2346', 29, '\xa458a1eb006825671ae83dd498f67f1bc5fb4bfec1b4ef5ad4fa9a11f0d0497f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 146, '2026-12-16T15:47:56.68367Z', 'e4a56a870ece682a', 'legal_read', '\xf5796e5a964fba2eb2cb681a145fdf28e76815dbbac82c39846df42b9c5d7553', '\x0130d92f3b2e69857a144333398245f41051160fa01ea0632930fac65e29aa0647458afef853da47f4246c3dd85f873d442b76d35ee6a2ee8cfb259b916f79ba76', 'fbbff8c9ddc9584d266d05d07575ccff', 200, 1, false, '\xb858a7cd695a2346', 30, '\x06bac785c41e4bdc82190ed00c6dd9af4812855012b46b8f1dfc54627b224583', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 148, '2026-12-16T15:47:56.690388Z', 'e4a56a870ece682a', 'legal_versions', '\x01108cecf9448c2d6abb7b990c8bfe50eb175c461b7cffb7ebb3b56033453eef', '\x0153f7afd37619febb68c97ffedce0733246df1236a8fc1dca974652d6510ae57ad98fa2ecebf4c31496085b3b3d4efae358fb37233f48be1cdb15f2d28da15565', NULL, 200, 1, false, '\xb858a7cd695a2346', 31, '\x425580a55678ad10e099c4a74672c12a277a2e22af04c20bd35d89bce12bad38', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 150, '2026-12-16T15:47:56.695707Z', 'e4a56a870ece682a', 'legal_read', '\x01108cecf9448c2d6abb7b990c8bfe50eb175c461b7cffb7ebb3b56033453eef', '\x0154d2bea6bc12255ebdb57213a400d4bd557d42faa472bb2911c0d68abf591c84bbffbcba218a5d3684c94197fdaa86ba575e26d774077361e8324c1cb45f19d2', '40d1afcf21b25c1c42bdb89561f4980f', 200, 1, false, '\xb858a7cd695a2346', 32, '\x6a75c12bd2f04161004062b5dddd1272b9113c7544c7996d0a4a1fd4be259f84', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 152, '2026-12-16T15:47:56.702208Z', 'e4a56a870ece682a', 'legal_versions', '\x5d8ac18b4abe3ceead50563883c0eb3e2244a3af8495a7ce8a94077799f20c40', '\x01292135153545d3b596ea0d04650a90236f0b1712e6ba4144d353c21b2787ad0e5a520baa55b3dd5f94122f1a7c21914c13905272a51d9cc38759f9b4790b3fc6', NULL, 200, 1, false, '\xb858a7cd695a2346', 33, '\xfae3afee54b645d8bae2a0119fa1973ebd3950a37236af90c4e85723b47c612e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 154, '2026-12-16T15:47:56.707941Z', 'e4a56a870ece682a', 'legal_read', '\x5d8ac18b4abe3ceead50563883c0eb3e2244a3af8495a7ce8a94077799f20c40', '\x010a49388efc4d7729c2ea68326efdeb81187ba70f000bc2e5a91e02393a5ca33346a63de4434ed6f4f05b72396d582772ccfd3ed9a82ad500d3716764ae262115', '1a5885c424a3bfcb58fec2158a017bad', 200, 1, false, '\xb858a7cd695a2346', 34, '\x2f27128fa9e81460795feedcbbcdf8384b95db50b0df20d0dcad548a1cc63b49', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 156, '2026-12-16T15:47:56.714818Z', 'e4a56a870ece682a', 'legal_versions', '\x186ebb42a6eaaf481f445ad8acc7166d193da8a77d7445c4c79ea432732d7af6', '\x018c8789803c85e809ae3ee6e8ed6dbb3a1c7880832813608ae722b3b0fc87e49d6b7482570eb6d814f9bbbae4791bfe7056f59bf6662da0ca31abd1d814b3e141', NULL, 200, 1, false, '\xb858a7cd695a2346', 35, '\xd291d4d61f154e4b21c2ab2be8a92bd6a083b4bd50ca2520091412064ee5ab7f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 158, '2026-12-16T15:47:56.720348Z', 'e4a56a870ece682a', 'legal_read', '\x186ebb42a6eaaf481f445ad8acc7166d193da8a77d7445c4c79ea432732d7af6', '\x013aedeab30fbc27904de89d185ac0bae868f751f96a3435eeaf1b4691ea5942901ff5d1935c708a4167c7db7fd237575a2412392d903441e80e33ae657f952902', '2c13ed3f0247073f9049f652a897104a', 200, 1, false, '\xb858a7cd695a2346', 36, '\xd0a5964866c23ce8e9992d2a61b3294715dc026e3c5560932d34eeb26ad3939f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 160, '2026-12-16T15:47:56.726891Z', 'e4a56a870ece682a', 'legal_versions', '\x571a4304648efdb6cf44455e5b0dbc7efa233673f97c815edf2f42e2a629aa0b', '\x01c39f6ee3f7c8c9a8463288e3bf078cd7269413dff7fac6200257fbc46c27f4c603be5bea72cabc7710520f33d501a4fe5928a3a71c09483e7aadf3440ca99c7d', NULL, 200, 1, false, '\xb858a7cd695a2346', 37, '\x661dc49609bde6d9f0a39cbe402060c95fd3fa68706afc956b258fbe00f0348f', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 162, '2026-12-16T15:47:56.732464Z', 'e4a56a870ece682a', 'legal_read', '\x571a4304648efdb6cf44455e5b0dbc7efa233673f97c815edf2f42e2a629aa0b', '\x01594b3f138001872cb34e29473735ae2fd9e785a57d704b25dc254c22c8a3353e871f2ef22b8d4deac32abc6f01bbe1a0d4254cfcdca66425328dd5c51f126cc0', '40444121f87afe068bea6181d991de0b', 200, 1, false, '\xb858a7cd695a2346', 38, '\x6ce897df98fe4ffd9209e6b54a295324428cd9cfaa604ca85d7f2b3a7010cb38', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 164, '2026-12-16T15:47:56.739377Z', 'e4a56a870ece682a', 'legal_versions', '\x0a4401726a9521918568cd4f6a68f5c920fd5e55acdb822e8b434235a8cd0a0e', '\x0105162b99cb489efe22804f57ddcaf14eeba50e1017e4ab61f881ec3f2dd13e2925c113f55c963dffc9ad22e54366121d5cd4a4aaf171026c425273c687fb3208', NULL, 200, 1, false, '\xb858a7cd695a2346', 39, '\xf243b14838d155283b58442180442e6bcd3c3d45cf7181cc8a0bd8a4bca96295', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 166, '2026-12-16T15:47:56.744996Z', 'e4a56a870ece682a', 'legal_read', '\x0a4401726a9521918568cd4f6a68f5c920fd5e55acdb822e8b434235a8cd0a0e', '\x018efb88c8cfeb064266d3822029637c15513939d34b411749c2faebe48398085c8f423008bcc5e21748f7c22c41b684c10bc95b6ed3e00a6b12e4398b6164fe36', '46aa6838fa43c829dbbf9df83770dc0a', 200, 1, false, '\xb858a7cd695a2346', 40, '\xc4b2d39fbbb2360427cc7390306a0d81df8d06307ee9210b912544f440af1b8b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 168, '2026-12-16T15:47:59.002151Z', 'dbf10bbdc32f9a0a', 'create', '\x5eef35315e246d4a30a25d140fe8c5de7286534df97221502d6b11b78009a8af', '\x016bb101f833c56fdec9defca858bd3ae2d81189c143dd8c61f636692b83f6f253bb51f10d76b7c50175dec97ac00782334d3450f00486089104a5e24f8d7b38ee', '2db456fd2b6594a12a33bac8dcc06c1b', 201, 1, false, '\xb0f8faa988329357', 42, '\xa299fb76e107d70c33154c6cfd6876e92f70eef5a1a890fc20392d00bdffefc1', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 170, '2026-12-16T15:47:59.014954Z', 'dbf10bbdc32f9a0a', 'create', '\x0eebdc51bd22662e465b5f5796802cb6ec15e00bccf8c3db5569bae7ea9e305a', '\x01d9d5c6e5a8b8d6e76763bd9973c7680c64479ce5847bfecd7cbc55bdefc88608918bff48aa3d4493e480222a728da754c0aea8dfdc04a73b6aee3945ff5a393f', 'd95a2381f2163e993e2b2640283c955d', 201, 1, false, '\xb0f8faa988329357', 43, '\xcd192de12e40e06da30262a09cf87adb5cd6e89b4ed8230e61c664e8dbaaeaaf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 172, '2026-12-16T15:47:59.02775Z', 'e4a56a870ece682a', 'create', '\x8c5e5139b5a4aa4a4d4c3d5f95240f962162e96eb98d13a39f51f897ae1a4e32', '\x0166caa1ff40ba901d1d167c9653236ec1f3a3145b288ce3a7eac634117eb04a29c5253359b4fe5b68b05f6c31011198bef8a3ff64fc9fbf05f98f5e3cbce38573', 'ab2e3d5f7f0b40f58238eeb2c16d9fce', 201, 1, false, '\xb858a7cd695a2346', 41, '\x28206a46e40254c8ff37c10ddc93887f4424d99b23124fbae64a5d86e8b4181d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 174, '2026-12-16T15:47:59.039482Z', 'e4a56a870ece682a', 'create', '\x4f1b472822d5cbbb95de30a03375a65d0d93cdac8ca51fbaeb531c665173ea4a', '\x01ffbcb1d4b49e524b5fee9cf86a41117b5f1942f6db3072c7ebd830cf79dac4834979a635754211c01e0a4eb7941018f6dad214c18dd6b0e6dccbfe3fa89055b0', 'd26ea9d5a7782ad22fa53b038d28911b', 201, 1, false, '\xb858a7cd695a2346', 42, '\x7dbe15734b22d87c51729dddf99f994d202defc402a2db8fffa234b0761abb83', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 176, '2026-12-16T15:47:59.046254Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x0145f3ffc2feac38bb32cc392d198b53258a4ff42aac11e728106a6cbfbfb697535bc6ca8db43feba8acbb1cf35d9710a6fd0c5953d0b698d22d40d804c602bf8a', NULL, 200, 1, false, '\xb0f8faa988329357', 44, '\x95b0526dd219c3df97da85ea20f37d3494486269b85cc346104ae78853699aba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 178, '2026-12-16T15:47:59.053073Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01718a5a8209f1785fae91292ebac1eb85f082d12f379021a1811d557841e2714bf5412aa25b3c19758e1c16fb3787fe61cbeef496b68c3f6df2671e306d2aaedf', '7b423a69f71ab1d7ce7921381278a465', 200, 1, false, '\xb0f8faa988329357', 45, '\x72f25a2ec0c3351d94dd8d9e8435ea4d2a8353edbc09604884c92917fc27df41', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 180, '2026-12-16T15:47:59.062029Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x6be7abc0c413c17a49c8b6c9daa43e59a9c31891139a28b5e5ebcbf4183dbec1', '\x01826bf4bfb9b55c52634c964fcf70dded8e9503c42fde0ca48b8c8f01bdfcc1647731ddb0fbee69e291623b627011b801d265951e76541a8d74bdb733f12f2d5e', '00e792529f966e279046d4759c498ae0', 200, 1, false, '\xb0f8faa988329357', 46, '\x82e33bc6c1d7aa0c53e3614265de3fb65e3229c2d65a9712d20b327a74377580', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 182, '2026-12-16T15:47:59.069453Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x018e5f05e7182c42a294147af4e61a45c638f4d38b15cfee4fb5fea5dada794b71e3168ef1cc79bc6019b71f59550e21b97014d98f3b14b569ca3f4f4a95f2241c', NULL, 200, 1, false, '\xb0f8faa988329357', 47, '\x18adc1e311d7582a59c1fa1fdd7ce9418cbf9a699f99d4e61fccbfc3c66c5b1a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 184, '2026-12-16T15:47:59.075424Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x01a7127772cc3938910d44d0371ae284e2fd29d1867c980435c24549c1236389aca23f5ae211ba63da75784d699d8465fcb2f48736f151f92d8a416367aef01625', 'fffc064c2b98b62bda0fe8e6e17e8c31', 200, 1, false, '\xb0f8faa988329357', 48, '\x991d8c0e40b992cb3de318cf9a68ef1f980f3bff8f4aebd8729501d30a4f487e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 186, '2026-12-16T15:47:59.082509Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xde210dc8f47a596e1165669023c4a8680db942886b9f99640150e6d6378c66b2', '\x0189ffd389363bc877a95e0ad614b93d248bc1ebc25f3e0e82dd68bbe1588d7c7b75f54c8614e03f6d95c466ad7cf4693a0755df7d2175e74618d18a845db910ec', 'f811dc260ee4d84f69cbcce1a4f380be', 200, 1, false, '\xb0f8faa988329357', 49, '\x7e9952706d02230eb2faea463ce2c296da79db46d59abdcf4de2a84606b9233c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 188, '2026-12-16T15:47:59.089777Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x0106dd642f599dfad68a0847890cf3d6b64fb46a354227f03c6d6d0273c37285992cbc1422fdb88ce9c881297af3273a7690fad672730371a5298a7523d7406e8a', NULL, 200, 1, false, '\xb0f8faa988329357', 50, '\x2a8bcc4669a262a7a5f3a0cd9cb5d2cc1c286034923710b27e6e06ce1df1512a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 190, '2026-12-16T15:47:59.095565Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x1a0931616143abcee9cbeb00772f101eef123259d99adb8b06173b4ee98c69de', '\x01e7307d30909462f07cbab1e77aac6333847e61fe87dc3de5891bfebc8fd68283abcbedd0aae835cba75f619ac46017a1edcee50dad982cce962bc7b664452e58', '217f8086acbaf7bae6b592ecc1f49d7a', 200, 1, false, '\xb0f8faa988329357', 51, '\x6f8370e8e213f441272605c2e4c70dd5f009920cacaa77ceb67b6f04b64ec627', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 192, '2026-12-16T15:47:59.102454Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x01de3a568fc0aeca81396ad797ac036c65feea1f994887ce723ee25855650201e714a409d84d6b5d6cc75edf10bf9ad040a5d6dbd5aa70f177c555fb04ac53260e', NULL, 200, 1, false, '\xb0f8faa988329357', 52, '\x0f27bea21e5cd34a70349ecc183150b235d3f5498bb749c9b7b6aba7b4799364', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 194, '2026-12-16T15:47:59.108279Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x69fbb5995f0e142920f2f8852350b8d2eaa89485f844f46cd2e30a93ea65802e', '\x019cd5b200b881819958e744a8c6cd5d2d653d3492f3cc1f0e28b024858e3fee9b1ca9fa87ce4ea1e549ee8ef65ddb935543b41b6757af717150c4286e0bcc49d0', '6ac1bec96547a5b48953038c08f36b92', 200, 1, false, '\xb0f8faa988329357', 53, '\x7780ac6a03c63e586958bcaf1abf75c5794c4b697d42ff603a98a57d2be261b9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 196, '2026-12-16T15:47:59.115294Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x01340fdddd45dc456484154215a3925cea0f205fb67c7e2ccfb5a80b4d0bf288327ad95be0fcafb8bc60f226ca5facb5046ec3832d8a63f6a6d1bb99fb6f8d2449', NULL, 200, 1, false, '\xb0f8faa988329357', 54, '\x7b19cfb4da14fc41801e940495a2fe75bffb65ed219a21598b12a323006b8ec9', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 198, '2026-12-16T15:47:59.121197Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x43f0b76c35a7185da6cb19b75982bd3c68f8fd8d87551e41b92f6f36bb7c2793', '\x017d6fb498d9fc0141a057003ae5e298ee3e28ae250789e79875c8cf9ea0372c452850c63e4dec339e73cdd8d1355323ad89b2974a68f3e390e684a8bf0dfc28cf', '3385a71e0891c9e6810ac9112c4aa5ac', 200, 1, false, '\xb0f8faa988329357', 55, '\x97604cfc38918d7b20d5e960aad6e943f080658cd57b200c4620205c1740b281', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 200, '2026-12-16T15:47:59.129289Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x011f67e9636e25cdfc9bd576ce30adf5a7171f6a0c02f10f35b4f08ef125362be1a3fb84f4040d5f835f8d1d21c3210a62070c592bf4c456d61864927bef0eb0f3', NULL, 200, 1, false, '\xb0f8faa988329357', 56, '\x9b79785d6dd9ba6233dd77db877c5f54b2e9f36e31406407a28cb634ad999d2d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 202, '2026-12-16T15:47:59.135035Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x0602d9f2f176d618448aef7f85062d7ca26584ba189fccb458dbc88696ec1095', '\x01639de060e53d8ebb405901a736d3024d57db68499cc92f13994ee4a8ee54556afbac34c164a12f52f4ced3b2367e49c6b70dd98884846e4bde7ef0a4184be306', '3f232dd7c0cbb6410e16bd1ce601a96f', 200, 1, false, '\xb0f8faa988329357', 57, '\xfcb77846c7c1e851cdf8d987e146dd40b6a8f10ce6f30b24c7977c27d55c0663', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 204, '2026-12-16T15:47:59.141925Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\xeec6331419b345a5d5502e043b596c1c2f0bd9a2f89c3f0b589df5a771cabb1d', '\x01690e83b09a02672a258283a730a4e2b0214c1fd787700a31d4c6904278fcd71db074f3a6616fffc4ab6b4da85f5c2a6004c2002955ef2d9c82476058b2f5f5d0', NULL, 200, 1, false, '\xb0f8faa988329357', 58, '\xa38e7184ce77990f337758c84c6791e309e21b00293e90eb654274db8da16d6b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 206, '2026-12-16T15:47:59.147812Z', 'dbf10bbdc32f9a0a', 'legal_read', '\xeec6331419b345a5d5502e043b596c1c2f0bd9a2f89c3f0b589df5a771cabb1d', '\x01a442405afd90fa5309c79d6864393aca2b6be75179ca5c7b91e7cfcd27eafb79757396bd49ac43a3522f7c9534b055a73ad264d6102f099df51aa6bafa470ed9', '9928295506ab981eb24feb14e222270a', 200, 1, false, '\xb0f8faa988329357', 59, '\xf631ac5de3d003e375e4d67fab68f254f96007063e55397988a568572842b3cc', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 208, '2026-12-16T15:47:59.155624Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x136f721a2ea5cf97f1591a69eb24f21e264052b57981c4f56f9e78330b121a0d', '\x01a80432e309b83c080a3b7e2a98d11bd92cd3378210c2cf75cbccbff4370ddd4dca1d08ca4ca0385138a8725247c9cf845d9567a628f7ba130791122ea09eef0d', NULL, 200, 1, false, '\xb0f8faa988329357', 60, '\x35255c6235cf11626d624e650fd9530c3448fb21d3e69ee1e0c4018c56c9fd40', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 210, '2026-12-16T15:47:59.161756Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x136f721a2ea5cf97f1591a69eb24f21e264052b57981c4f56f9e78330b121a0d', '\x011ec92116fea8b820d8b1b4b5718f2eae34905b55f6325d9f9cc6dc7cdd1bf6db2d23044431e724b56c64b5fba9756ae2cb343fdb6d08dc300238c84613465243', '3c0933c3b2f38926570cd01dafa8579e', 200, 1, false, '\xb0f8faa988329357', 61, '\xce1459b9119599c1ddd1f84639e0744138ca51650f4a1177c71560d9b183a111', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 212, '2026-12-16T15:47:59.168249Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x2854570214c5a84de75ca3cdb1f29de07e42ae6233ae61f9891ffe82a572f8fd', '\x01cf642b9a525e25e0e4fe5af750f8015e890a7a70632bc971e40a589b3206588d60fb6250dac0e1d59d4b216f0a4a95fbb3355643ddcca4dd4d8d238ba8156932', NULL, 200, 1, false, '\xb0f8faa988329357', 62, '\x21716957a28231291ab409dfd961c033f876017b319726e853a23e3af5d0cb59', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 214, '2026-12-16T15:47:59.173868Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x2854570214c5a84de75ca3cdb1f29de07e42ae6233ae61f9891ffe82a572f8fd', '\x015c59823fd813ad6f0177b4efb8fa366dd1b3a3cf4ee1a3f47697d992abb953cbdc25e012934b3a270f7e7d68a0abb96dde0efc8d1256da4e6d9559d4063e1676', '80cff1ffe2ce00f4aed727ade6de8fe1', 200, 1, false, '\xb0f8faa988329357', 63, '\xd6e1766e17354cc3918177dcb49ffd06d9823c35dbbfeb814cfb0a81b2460d87', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 216, '2026-12-16T15:47:59.180503Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x2a6d1c8dcad2f024783c3a692af313bbf44401db6791b4f151d063f8e96b8838', '\x01c32596ceb26b29f64ff6644d52c40d5a868ead9ea96843a9b5054585bfa9f8d12a4f7227cd8f48fec01efec8be272aa0feab12092b713dc09cc344a498fe46d0', NULL, 200, 1, false, '\xb0f8faa988329357', 64, '\x7af19747e71542f80d527c237c2a770984ea7befa5b7667cf0baa0976b73c9d0', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 218, '2026-12-16T15:47:59.186078Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x2a6d1c8dcad2f024783c3a692af313bbf44401db6791b4f151d063f8e96b8838', '\x013c9884d49aca3296893d5e17a4387c13dd86471032c1018f5b4730142607254851c759b276311b3e5c07f715d56c2c95f1acdbf554671831ba873162bc99f16b', 'c663161481aa24ef61b14eed0ce44114', 200, 1, false, '\xb0f8faa988329357', 65, '\x3790d8fd032a66af512b4fc5a1d52515be8f740c2cd4fb4dc2606c84e2c570d4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 220, '2026-12-16T15:47:59.192677Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x5eef35315e246d4a30a25d140fe8c5de7286534df97221502d6b11b78009a8af', '\x0103e4175f3a3474c7f0cf0e89142ad106e63cc7537b209d46e00dadccb61890fa7725e668703b287d31437252f39a6281c5194fe6454e766fd5995ff768866e1b', NULL, 200, 1, false, '\xb0f8faa988329357', 66, '\x0140e8babb97cc2faed001c7a145ca24c71c58f280d4b413c42ac9e7bc2ecc2a', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 222, '2026-12-16T15:47:59.198232Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x5eef35315e246d4a30a25d140fe8c5de7286534df97221502d6b11b78009a8af', '\x019446d14c8365025a9a5b7cbf77d5268a38a8871e763c500adfbc670304f066d12d5fdac17020acfdeb4d02d8b64f8a1b9f06817296e6f01f898dd76fc9245904', '2db456fd2b6594a12a33bac8dcc06c1b', 200, 1, false, '\xb0f8faa988329357', 67, '\x37c02235dfcc1e2eaae12f65c9034e0ccae1862c2c98c9a856276cf832cf4040', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 224, '2026-12-16T15:47:59.205274Z', 'dbf10bbdc32f9a0a', 'legal_versions', '\x0eebdc51bd22662e465b5f5796802cb6ec15e00bccf8c3db5569bae7ea9e305a', '\x018144793a4e18d9a451867794a049ea92f75c17860dfdee02b1306dd34d05b166c4d78ab7471fd300758205f7da0ab7baa029d1bebf940d7ae152a1a968fc2971', NULL, 200, 1, false, '\xb0f8faa988329357', 68, '\xdb58153a5107364848db02f4e852e50687fdb44a65a0d51552662ed81f020cb6', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 226, '2026-12-16T15:47:59.210767Z', 'dbf10bbdc32f9a0a', 'legal_read', '\x0eebdc51bd22662e465b5f5796802cb6ec15e00bccf8c3db5569bae7ea9e305a', '\x010daf5559efc9d2b1a195411e68fbdcc21b5b3ab8bc1979b444a7459502f26b9703286958b1f45ec76559a5ed1f95607849db23814da56dc739f21e7183cf509f', 'd95a2381f2163e993e2b2640283c955d', 200, 1, false, '\xb0f8faa988329357', 69, '\x9bae23a0fea757f912f157b7378eeb0432e50f3e106d7c374ad8f1b90ef9cb31', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 228, '2026-12-16T15:47:59.217445Z', 'e4a56a870ece682a', 'legal_versions', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x010ddd8d183c6392786360d1f1af79acd6128fa95eeb7ccef1911dce3ce19a99942d4e190c41bdd2478171a50f1ad325d5ede7ace0b2c29aa082cce70e3c115b2d', NULL, 200, 1, false, '\xb858a7cd695a2346', 43, '\x8c02ab35dc31f9691e5361fd428f074cbd7119e7bac7a6f4c15c40e63b0d78e4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 230, '2026-12-16T15:47:59.222886Z', 'e4a56a870ece682a', 'legal_read', '\x2c4f8e8cc803fa7e4cb3dafc85716896c877aa8c4a204ff0ad81bbad521adb76', '\x010ca5c5d2243844c57c1087a0f0e0d3dcc4ad4878b66bc1f235fbfeda5b65e245d2924d368d07d11ee54ae4f19477de1ec60783c838e217a786e2d14c4102012d', '21a5f327be1f6f5e8f8d86f491a4cd64', 200, 1, false, '\xb858a7cd695a2346', 44, '\x652956694eceea453808a9641c428881a3d48ca29b8d598ed81e1b803278089b', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 232, '2026-12-16T15:47:59.230314Z', 'e4a56a870ece682a', 'legal_versions', '\x1c560e99961c38e548c458ee4ff2b7fdc63f706ff7d24a4a4fecb83aa31cc882', '\x01a174c409d8ee0e75ccfc24a5379baf435fd815d2af4ed6dd7522bf6ba5ff6dc79386438fdc5e35ef163c7af9e3b73f510feb31564bc6d59907e82ffbc7373c06', NULL, 410, 1, false, '\xb858a7cd695a2346', 45, '\x8da29a33cb1914ee6c35a00adcc15f79bac79578744f6b13500f32974a9f3248', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 234, '2026-12-16T15:47:59.235344Z', 'e4a56a870ece682a', 'legal_versions', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x01f8aef038bd3b01e4e2f095174b9607d7c59946d1d172339034399a6f2c795c58a704ffcbf7e61145e4474af3d799cdfdb9c424b913647a9ec4acdc366e5e8a86', NULL, 200, 1, false, '\xb858a7cd695a2346', 46, '\xb7013cf77ac426ed5e2f028979f2cedf9def7039c092133c187a95ae40971265', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 236, '2026-12-16T15:47:59.240893Z', 'e4a56a870ece682a', 'legal_read', '\x54ad56c7cb87eb0eb21f974d82d29ad444a73ad78930c9297ca3f09f8e8f0b95', '\x01e75f2911627604e0874292d2eb346fe6493df974593a6df02d8d0d4eace15af3c4cee710e678464037ff9a96be87c55ee806c6051ac3d85ea2fde923aa9a1b9f', '4d68d0ad0c03310768efa1eb65117288', 200, 1, false, '\xb858a7cd695a2346', 47, '\x215f10fdac123e6f46fb3a423bcda8257ec7ed7740ab57fe11f2197e29f7afdd', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 238, '2026-12-16T15:47:59.247376Z', 'e4a56a870ece682a', 'legal_versions', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x015c972d49fe7472ee1865d592082ea036c8444206dcfd0924a882fe0ecd1f65a92ba150a6b9495f87695d4f9e181a1e274dc4d53cc2ef4188ef616599a059d026', NULL, 200, 1, false, '\xb858a7cd695a2346', 48, '\xb3aa2e222da447f7127cd7f4da89df128a415b2bb5577b1a185be41b4ab2287c', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 240, '2026-12-16T15:47:59.25267Z', 'e4a56a870ece682a', 'legal_read', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x0162c603c44c45b39e9ad3ac5ce1ab90fbef5954c489b8c316daa546aee34029830dfa4ae618f2973afe2ca73d069c892d86ad67aabbf134575d10bb7248396fab', 'cc9b78cc1e2a40f1319f5bd0392e1f73', 200, 1, false, '\xb858a7cd695a2346', 49, '\x081da0cf75f1b9e7d9011bd8d9cb996cfcc1cfdcc1b352ed550742909ecc8447', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 242, '2026-12-16T15:47:59.259469Z', 'e4a56a870ece682a', 'legal_read', '\xc84cca0fde360b528a72bc7fba330a715ef61b07e57e3ec6de46462b2d881762', '\x0195dbc82fa56891352d1ff7e8165087dbd41f451647343d62d067b782fcb5db3f22176e3ab57765302e19f77140d43374a3874d2ec25c65fd8bbbcd83db5577b5', '945e98e0ab0d0da28eed4ba0c1369a87', 200, 1, false, '\xb858a7cd695a2346', 50, '\xec3a08ca40619fcf022db34e4873a8a8a14c18bb49e6879064e595b9430efcc4', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 244, '2026-12-16T15:47:59.266574Z', 'e4a56a870ece682a', 'legal_versions', '\xf5796e5a964fba2eb2cb681a145fdf28e76815dbbac82c39846df42b9c5d7553', '\x01dfd516cb6f05e1d9c11147af67142f931026d583a7502527e86280efe140d46d6cb5b0939d0817b251f5ec15ded77f13c46a805bc9e14f8a9b338ba80a23dbab', NULL, 200, 1, false, '\xb858a7cd695a2346', 51, '\x7904bd41fc5912dc00474de16e3d83882ccc11d19a14742cf27ad27db9ce5eab', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 246, '2026-12-16T15:47:59.272491Z', 'e4a56a870ece682a', 'legal_read', '\xf5796e5a964fba2eb2cb681a145fdf28e76815dbbac82c39846df42b9c5d7553', '\x0131bc9b57f8899bfacff07dbabecc3412add838570125739334a08c118cf81f6198157573f775336421e966f33c8d1b11cfd4bc2c59c532df9a2a9a00d787274c', 'fbbff8c9ddc9584d266d05d07575ccff', 200, 1, false, '\xb858a7cd695a2346', 52, '\xc32e4eb50ea0d676f154177d0be4429f2757d21bbe0fa1c0409dff4cbf402143', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 248, '2026-12-16T15:47:59.279518Z', 'e4a56a870ece682a', 'legal_versions', '\x01108cecf9448c2d6abb7b990c8bfe50eb175c461b7cffb7ebb3b56033453eef', '\x01eb50c954089a6f028f42d35f55367eb61c6a4dd0a6d3a46d82537781f127a6b2d9a6eeaf113e9e3ee5fcbd9397a6ecca08f242d193c8a03f0ecdfc8395917897', NULL, 200, 1, false, '\xb858a7cd695a2346', 53, '\xdacf96ae540d0e2fb01d47bdcda30b083618e5f1b73b7a6902a54570c2bb9362', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 250, '2026-12-16T15:47:59.285549Z', 'e4a56a870ece682a', 'legal_read', '\x01108cecf9448c2d6abb7b990c8bfe50eb175c461b7cffb7ebb3b56033453eef', '\x01bdacc6bcc2a1bd1edc9d1068331f24ff42d65aea379679cdbd6f44c30b4a7a3d11878d5ab3bfad3861f6fe03e9740c5f94e42af5a8774dbd8c5090c18bfd5802', '40d1afcf21b25c1c42bdb89561f4980f', 200, 1, false, '\xb858a7cd695a2346', 54, '\xc4a6c674d9ea7ae899d0df7c83a7030cfc40d25d93d6007959451d83c57fe5cf', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 252, '2026-12-16T15:47:59.29257Z', 'e4a56a870ece682a', 'legal_versions', '\x5d8ac18b4abe3ceead50563883c0eb3e2244a3af8495a7ce8a94077799f20c40', '\x017ba867b4d3e3b9d54955c1efc8486ee3eaec79ffb1f3462552e1e51464ef6bc76fbedaea60ec0cf81c3fb5869fcff03b79b9eb7242c149bbef7b681e92e40f6a', NULL, 200, 1, false, '\xb858a7cd695a2346', 55, '\xad582a0d0a49c7ddc0d01190259732904fb890947e42610fe82363380b090871', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 254, '2026-12-16T15:47:59.298727Z', 'e4a56a870ece682a', 'legal_read', '\x5d8ac18b4abe3ceead50563883c0eb3e2244a3af8495a7ce8a94077799f20c40', '\x011247eec57181efadf456af7502fa10e4a0b13425c46a3d9b8c841c580ae941b74789bcd1a57167eef7a5bc7153aca75f7664d9305cd0368018e43bd58a6a1f73', '1a5885c424a3bfcb58fec2158a017bad', 200, 1, false, '\xb858a7cd695a2346', 56, '\x00effc550f9194a5b09c705df7130a54e8ebfcfd9ab8ea05e1d501d86dd63e37', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 256, '2026-12-16T15:47:59.305919Z', 'e4a56a870ece682a', 'legal_versions', '\x186ebb42a6eaaf481f445ad8acc7166d193da8a77d7445c4c79ea432732d7af6', '\x01e1874c691dd7e224ec47d06c8e47ea2f48a4a79ca1c269382100fd70a5114c384f2aa8a2cc2fa524c9f92e10253a63c59b01f01436608e2045290106fb86149d', NULL, 200, 1, false, '\xb858a7cd695a2346', 57, '\x629a5db3f587cb033c4eddb907ea0e63c827ad5a05af1da45de32861f1308786', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 258, '2026-12-16T15:47:59.312126Z', 'e4a56a870ece682a', 'legal_read', '\x186ebb42a6eaaf481f445ad8acc7166d193da8a77d7445c4c79ea432732d7af6', '\x0170c30c970fcdfff478416504f76a52db6a9d0da444abef55a08b5bf62850ae32e7ac477d3c0ce55d3dc9e045e4caf1ad969c92615d0313d5a59c5bc2fb5d0aad', '2c13ed3f0247073f9049f652a897104a', 200, 1, false, '\xb858a7cd695a2346', 58, '\x4838e400cb54b93527f33741d059b6e4c31d1ca07327cfc8ca7d32a321911600', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 260, '2026-12-16T15:47:59.319193Z', 'e4a56a870ece682a', 'legal_versions', '\x571a4304648efdb6cf44455e5b0dbc7efa233673f97c815edf2f42e2a629aa0b', '\x01afc97efdb66e8bd44b1376d4b97ae1b568dd0d2c2a1823e422b1ee9c34c14218dcdb4154c25d1d3b6ea0d9f5caabcd51795704edd6488f496865796b230b7283', NULL, 200, 1, false, '\xb858a7cd695a2346', 59, '\xe352e669d66fd42df7e9f53cc8e3fdb4a184352abaaea351cec3568ade8cccd7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 262, '2026-12-16T15:47:59.325048Z', 'e4a56a870ece682a', 'legal_read', '\x571a4304648efdb6cf44455e5b0dbc7efa233673f97c815edf2f42e2a629aa0b', '\x019c6922d78bdaf0a0c52a41452d0359d2a62c4062953e7065e42ab6e5ba70081990efcf9b270d189f0e8723440f06979b5d347f891dfe83512259bcc3ed59a957', '40444121f87afe068bea6181d991de0b', 200, 1, false, '\xb858a7cd695a2346', 60, '\x9ab41a00560b28350d346f5ab3ac4dcd9d949289aea5fe33cbb9ea612c5c798d', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 264, '2026-12-16T15:47:59.331863Z', 'e4a56a870ece682a', 'legal_versions', '\x0a4401726a9521918568cd4f6a68f5c920fd5e55acdb822e8b434235a8cd0a0e', '\x01a4afb73fb7e5ba31c231663be462c2838dc8831a44b5f512124036f197ff657a9d86a44f585bb5518043efaa2e2e6e068a1bb7251fbe196df2cd81d906d0486c', NULL, 200, 1, false, '\xb858a7cd695a2346', 61, '\x83a3b1f1cac2c7c7e2ebd7d4052482231dbffccacce1d1c58e3ab403f1232a86', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 266, '2026-12-16T15:47:59.337769Z', 'e4a56a870ece682a', 'legal_read', '\x0a4401726a9521918568cd4f6a68f5c920fd5e55acdb822e8b434235a8cd0a0e', '\x016afe5d7b8d004a9233d227b44b2bc43be58b42683e183d72ad64c381cb8b79fcff653106923367fb1c7e4cea3712ca339f4bee350c251de43bc22e645ddaac1d', '46aa6838fa43c829dbbf9df83770dc0a', 200, 1, false, '\xb858a7cd695a2346', 62, '\x7c9972aab5d610fb1021a0bd557a7edd2bf122cb69f35c5f222cd5e3dc1ed2ba', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 268, '2026-12-16T15:47:59.344595Z', 'e4a56a870ece682a', 'legal_versions', '\x8c5e5139b5a4aa4a4d4c3d5f95240f962162e96eb98d13a39f51f897ae1a4e32', '\x019ea569d9c02e6a3d68ea5a87bd924997cf93383c27907d62d9e024c1fc9144ecb9057cccff048d0f32a6c2b4baab739e836029f8ac99bf9b73244c21e9a928ff', NULL, 200, 1, false, '\xb858a7cd695a2346', 63, '\x36fdc50d7f1465a72c1387f7af412de70ff646135caf68294426a06e348b41c5', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 270, '2026-12-16T15:47:59.350359Z', 'e4a56a870ece682a', 'legal_read', '\x8c5e5139b5a4aa4a4d4c3d5f95240f962162e96eb98d13a39f51f897ae1a4e32', '\x011964dd5b4e802c29adfd748d9ab06db6340b7fe65651827c2019686ce8a3012ecd98f59aa4f62b0bfa7bc6c21e24d0a51777c28d0ec61afb975862d760ea2f00', 'ab2e3d5f7f0b40f58238eeb2c16d9fce', 200, 1, false, '\xb858a7cd695a2346', 64, '\x715ccc81042fb6a572136a4244cd3c5eb5601c2511a9db76d1849579bcb440e7', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 272, '2026-12-16T15:47:59.357616Z', 'e4a56a870ece682a', 'legal_versions', '\x4f1b472822d5cbbb95de30a03375a65d0d93cdac8ca51fbaeb531c665173ea4a', '\x01255276796a55a30b61447a397ee0460eff2e6b4b72a5944a0c404c5c5ac51f367f249dc21f3602667d2f97b7fa61d742d0ea553843cf27edd249cf846fe27f19', NULL, 200, 1, false, '\xb858a7cd695a2346', 65, '\xeff185ea499b1cc040728d5cf6e3b654085429143a7e51a95ea3563b2a5c542e', NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 274, '2026-12-16T15:47:59.363391Z', 'e4a56a870ece682a', 'legal_read', '\x4f1b472822d5cbbb95de30a03375a65d0d93cdac8ca51fbaeb531c665173ea4a', '\x019837da87e9dd00a2a44ebdb6a27f6fef48563bef2a202bc42147845aa8954880aab8b82419184d999a55b08cd2d5e93d9364a083a17ef3ac1f3e44e4775cd5c5', 'd26ea9d5a7782ad22fa53b038d28911b', 200, 1, false, '\xb858a7cd695a2346', 66, '\x24c8bff109e0e97be8490bd83f8215e5b2f8718fc3bbc9fb28ae429bdbfa5733', NULL, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x684c3db4fb796b3261081f608bd597ce', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xb0f8faa988329357', 1, '\x01d3019cd4368a0124772782c6fa15340bb6bde9ece3f2bc0aea89c6489aab9b0daae169c07f25847fb38a27fd2a8e2faa2f611688a80860637a5f75fb');
INSERT INTO vcon.audit_key VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xb858a7cd695a2346', 1, '\x019af6445b9dcf29028e50f9f09b664882a7c7f385395b17a2238b523aead0b39fdb69524af28c3a8212cc5ca27c410facc597230006d9f386484c5a18');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x9e55efb403aa8bf0', 128);
INSERT INTO vcon.key_use VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xb1a13ceac5b9ea3f', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', 2, 1797436078753380000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', 4, 1797436078881162000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\x7f87024ee2710128', 2, 1797436050457535000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\xe8ba4c42fff13f780f8af4ae8121a2f5', '\x684c3db4fb796b3261081f608bd597ce', '\x01e51e4582931dec3d6fde9ddc47534bf2c98ff9b54bfcd4d419842cccc0c766d29ff7', 1797436070022922318);
INSERT INTO vcon.membership VALUES ('\x76d2bec120ab790f7815a2af033fd994', '\xed8d37106ffc51c811180ddbdfebc76c', '\x01b523652338146646f258f4cd3f67925288fadd258dc2ffb6d2f628df22ee30141b12f1', 1797436071680699856);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xd6eb099b6c928c9dfd2c7dda8998891a', '2026-12-16', 12, 12, 7401, 1797436078618945343, NULL);
INSERT INTO vcon.parquet_file VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xc68219fce629f08f890493a419dee65d', '2026-12-16', 10, 10, 6237, 1797436078773401741, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xdb10fa20b8d871fb', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-16 15:47:28.679043+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-16 15:47:28.71334+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-16 15:47:28.719385+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-16 15:47:28.719933+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-16 15:47:28.723252+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-16 15:47:28.726391+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-16 15:47:28.726966+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-16 15:47:28.731216+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-16 15:47:28.733601+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-16 15:47:28.734082+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-16 15:47:28.735153+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-16 15:47:28.738736+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-16 15:47:28.745597+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-16 15:47:28.748036+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-16 15:47:28.75043+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-16 15:47:28.755303+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-16 15:47:28.756596+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-16 15:47:28.760331+00');
INSERT INTO vcon.schema_version VALUES (19, '2026-12-16 15:47:28.780306+00');
INSERT INTO vcon.schema_version VALUES (20, '2026-12-16 15:47:28.78088+00');
INSERT INTO vcon.schema_version VALUES (21, '2026-12-16 15:47:28.781394+00');
INSERT INTO vcon.schema_version VALUES (22, '2026-12-16 15:47:28.783398+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, 'e87a0271f00c3eca6113b9ce62046698');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x2cd1c9c64551527d5a32fdcd23325f4486b7e05ad26de2db747b3c6dcec0af79', '\x01b20ec1c62c564c8b5f87f51947ec9ce7a5c8c7aeb1d09f706d2004c97b5cb51c1b6a058f', NULL, NULL, 1797436050468733000, '\x9e55efb403aa8bf0', '\x01362943e4734c776bdea0a4bfcff02f7f8630e02bb0d16fa412722b8acbb4a1b816b3b87460a24f8eb43961d8d86808698d976dd85575df6f704cce01', NULL, 1797436050468733000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x3ad9cdc191432aeea59368e22dfb4b376734385667699dec32c10ec6f4cd77c0', '\x01977ec75f24cd01095c2873a0600315546bdce1f9f5c8e46660f820bbfe6dbb60622dcff4', '\x01cc835ad098df1ada08ddc1f4837cf5e27b34c0115eb2d43e677045cf628d', NULL, 1797436055545837000, '\xb1a13ceac5b9ea3f', '\x01840baa7ea93b5363ab3ba57f3fce57774cd00deccafdd33e30de5f4722d909d80644f08535620b3ea2a9149533b1084c42768a46661566c5bc9ce39f', NULL, 1797436055545837000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x566ac5858a7a0b72');
INSERT INTO vcon.tenant_catalog VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xe1943c73a7df5f94');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x684c3db4fb796b3261081f608bd597ce', false);
INSERT INTO vcon.tenant_lock VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x00e71e3d6bb476a15a6864572252b5b14940bc0866f453c80370160612754190', '\x0133842aa03cc83b5810d2228d567ffe4712aa969801a2310b830682d816031c7af088768286f146a7f50cebc3', 1797436074105347000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\xe8ba4c42fff13f780f8af4ae8121a2f5', '\x017bfe79ae93c386c77436a938279e850cc73e80c466a02f42e8457fe0d87525f26695bd96022f81d181f2', NULL, NULL, 1797436066837840555, NULL);
INSERT INTO vcon.user_account VALUES ('\x76d2bec120ab790f7815a2af033fd994', '\x019643d69afbf6dfda3c62baf6f50e3a2de3331b5c5f9284db0bafa181879a5a10201eb1095a948392f687d9', '\xa20f48a88e18f13bf824d91918e6fb9553ab55523ed5113af2ecbf8603bad89a', '\x01368f97df0786c7073130428507f5315971ee7d6b225cc7663e5578d93818226e7681cc934295835d2ae5bf4d94583a99a256f3d90691885e59c915a993080f', 1797436068420710995, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xc5fc98d4f79b20483b952ceb530a41bf0b2b420d9fc2e2f79bb0725c1b5fd2a0', '\x01a99820c62f8d35e286f2fdb51815a641f6d2f4f0d8d4cf5362b2cc1f007c717cc6589f96ab22e9a0487b9ab8', '\x9928295506ab981eb24feb14e222270a', NULL, 0, 1797436073884616000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xf3a6f14b050f0bffbe8dd74b1e5f5c4447e6cbf56ce962a207167126c76a1d9d', '\x019ed734a9ac7cc875a3bd47b33baa566fcd2528f7e0d499bfa95e26ac12f36ae85d2541c1893611f39bc58643', '\x3c0933c3b2f38926570cd01dafa8579e', NULL, 0, 1797436073895319000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xddf4582f0ffd292344d67129ca926abe1cb06d9fc2e7ce27d52b0f24aff93bc4', '\x01f00913458970cc96cc75265eae6db88ab1c8072bb887648e0711fcfa35d734183a1f26cca53ee2bcbeb8386d', '\x80cff1ffe2ce00f4aed727ade6de8fe1', NULL, 0, 1797436073905861000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xd495ebe7037950694dcffd79fa2fc7778625383afed717c6b0ec1fd7669a29a0', '\x016e5689a1ef7e19db2b72ae811a6f978cfe45ba8d36520aed82f871c71141720df0b51b9ccfe13e1d45ad9eb9', '\xc663161481aa24ef61b14eed0ce44114', NULL, 0, 1797436073916611000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x406bd77593cc9354346fd4bfbd2494853b7a4f299bd88c4f378ce85fe8616912', '\x014fcd6ecb728687fa71d24914c749816a27d0ead0070c06f590f9483dc905617eb3ab52e6942e73489b63e66d', '\x00e792529f966e279046d4759c498ae0', NULL, 0, 1797436073811409000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xad51b2327233ecd1380fb30a976c65025fbeba0af19aa296a207d738eda4ba62', '\x010c7ec42adf9895da434fd582c1cc41769bf7c86ec5c2fcf489852a1cec252e0de3a9e14c01c152afc1803b6a', '\xf811dc260ee4d84f69cbcce1a4f380be', NULL, 0, 1797436073825514000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xfa24da8782007b60ce126ff0b5afd6a2eae7c1a8576df592dc2d83c486b4166f', '\x01524cf9fa3b76369044823cb4e5afa4249ca282ca0e2e967739e5d11decce47df02cc33df93aa224ef4ea82d2', NULL, 1797436073948211161, 0, 1797436073837647000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x8fdf91d8239fec13bf133b13f1bda16c54ae54f2a106e39ec5f1ba2535eb2d9f', '\x0194a04cf633197271cbbb57ba0cc242b8ecd7550ff14d1a17f6d1761ae6263d355d88f79de25623e73516273a', NULL, 1797436073955951306, 0, 1797436073851116000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xef5f813e9d2963f4de5d6f6443704f010e47c87bb0fd7bb6f48443215521d8ad', '\x0142a4f218c93550f927c7ac8406c13e152b420ac967c8cc764dded351941c4f55a2789a61e777819b0a24de79', NULL, 1797436073968700736, 1, 1797436073862181000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xee9bfd6422a936f6a14d855aecfd22537d43bd088f2fa5d6c9c2b83fe9825dd2', '\x012ee5458342f911db865468ea4c3eefca297f421d4f3afa0d4001697ada3da4de53e991aaa541dc0a4c7be55a', '\x3f232dd7c0cbb6410e16bd1ce601a96f', NULL, 1, 1797436073873673000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x9df87e4bf11af249713603ef1ccda0f84eccf13290d32d06d44035456d6cd47a', '\x0108ea9c6a03b63a719cbd5b666c944e984782b96c46237766d15fdfd1b3c44054c073ed93f2ce6b64955cdb69', '\xfbbff8c9ddc9584d266d05d07575ccff', NULL, 0, 1797436074028868000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x070ac52ce442f17be5b97bb8373dc5e96c2c2429e20e68000335cbdbf1e20aa1', '\x01aeff3a6738faf79120cd2dbe8c8b71d4aabc17dc8176f8fd6b53bf3d88d679f268b78bcbc7e6022743b44307', '\x40d1afcf21b25c1c42bdb89561f4980f', NULL, 0, 1797436074040071000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x50dbf0048cf461a797be3e9da61e1e30b29195cd6b468fb1707ec0fe5c8a4f8d', '\x018114370bec51ec05ebdde830f465f06a8472448f316882a9fd7ce786d7d273c4c3f18c04b1f4c466bc73b622', '\x1a5885c424a3bfcb58fec2158a017bad', NULL, 0, 1797436074051135000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x139e4cf105ec75daa19a9f45cbc500090ac864e955496e3c9a4598668fefc367', '\x01c09264b5b7271e41c6d74d958a4096cbd2d87669ed279f463535559b44274484e00f2d8cb0671caa18974319', '\x2c13ed3f0247073f9049f652a897104a', NULL, 0, 1797436074062443000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x30dc10c0e05a7170d1133fca0402f41d0a8546a06f00e0436c04bb4f78686851', '\x01006fdc9909b4b01119f76ef403721781954aba08bf347efda8febf7cd1a81af24cfcc76ef68477a86c268132', '\x40444121f87afe068bea6181d991de0b', NULL, 0, 1797436074073141000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xe91bdffd524530aa0c0823851a1da22caff2538df472aa4550819170d6436e65', '\x01fa112cabf9c296f8e734dabed49f398fdb14983da46328546297bfc45321539c7712c8ce63d090780f7d972f', '\x46aa6838fa43c829dbbf9df83770dc0a', NULL, 0, 1797436074084002000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x2545c762cf2edaa81bff3796fa4f4a7ac7de08d5f07414c87e75395ff85a8fcc', '\x01d67070c45df6849633f4809c2d316b45a6d4a2d79e8da15b5090f9d05a409ff5d505c9fa6b0b37d74fee7daf', '\x21a5f327be1f6f5e8f8d86f491a4cd64', NULL, 0, 1797436073986403000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xdf4c36871d6d4da2b18d63a283b6cfc8f71769f6fd2c4e99d1d418af7d5a3413', '\x01ac387aa443b994f6938ca3f71dbba1a612084027a5ab0cfc2a74ddaa8c5929792ea919a6f84250a08aca2f12', NULL, 1797436074134062443, 1, 1797436074007358000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x2aa512414701a304a8b5dfb588943fa7a6a52e2ac1847c49abb8feb91648f429', '\x016b46163baacb26c3dbc6a4bbe9ff1974868a99811fb5cbf4377e636f4e0fd23a8a0b7ff79bdd61155a24aff6', '\x945e98e0ab0d0da28eed4ba0c1369a87', NULL, 1, 1797436074017943000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xb8a59005efe0a2fa164c0dcf0af331fe35e0f49b02857338b3a34c0af2d25c0d', '\x01f8341296aba8fb6c8a0c43436374f9f2dea758069e823ab0dc46fb22a1f0ebfd61840e385dbdcfc3e636b908', '\x2db456fd2b6594a12a33bac8dcc06c1b', NULL, 0, 1797436079002151000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x277aed142d5ab34c77c0af984d207cbdb1b36a98e5ab22dad3832df514520b7e', '\x01a7bfdd3ed944bcdb04a2895c218111e074425e255883f430ab2714876898bdca50f19b68d92b4e95f4d3aae1', '\xd95a2381f2163e993e2b2640283c955d', NULL, 0, 1797436079014954000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xfc32594e1520077ed1f33028b021fcdf5b6df4243e332f8ad1bb499164ed493a', '\x01a4f6546dd63f82e922c71a5596aa8a27ed1a0d3ec34ea891685e602d630284e081701d9b452016802f9d469f', '\xab2e3d5f7f0b40f58238eeb2c16d9fce', NULL, 0, 1797436079027750000, NULL, NULL);
INSERT INTO vcon.vcon VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x7ba9a71a349cc848bc2570a2e8e282c7bff3bddb4afb3f8f4245729ce774a234', '\x019c129b6ed05aa181ce2b2254363992d8a1c17f7d406d80aef01d641704a6ee798833b0451ce16303d8f45525', '\xd26ea9d5a7782ad22fa53b038d28911b', NULL, 0, 1797436079039482000, NULL, NULL);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x4d68d0ad0c03310768efa1eb65117288', '\xdf4c36871d6d4da2b18d63a283b6cfc8f71769f6fd2c4e99d1d418af7d5a3413', '\x01a0003ab98ca10da91ef2eb5c14372fbaba8a316f0af8fd9b483b8710a1e900fba74f478e', '\x01d9db4d4c8b276acc3ccdee71798675db8602edd786963a7c674bd5fad6', '\x015bfb14384a14febd26ad3dfdc610ce54b30eb645ff79bacc879c24085096ecd03267a5d1', 1797436074007358000, 1797436074134062443, '\xb1a13ceac5b9ea3f', '\x01041ff7098511f4ce0576502ebefe5143b9c8fa9b8e0e37fee057a9c3f79f83cf83b243643e67dc67e518f0a907c1d36d209bcdba61f53a0ecc5dfbbf', '\xc68219fce629f08f890493a419dee65d', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xcc9b78cc1e2a40f1319f5bd0392e1f73', '\x2aa512414701a304a8b5dfb588943fa7a6a52e2ac1847c49abb8feb91648f429', '\x01031a01100c41a35bcd611e5fa3647871837f00d1c16ceb9e400838dc8312e826a9f149f3', '\x015c5ba0d40af5563f21fa3398a9949b139b990a86a0dcae867f75c30629', '\x01b0d71accaec608890b40d1a0023a17fced024b535a274657ca5cfe563462b6a2839aac91', 1797436074017943000, 1797436074152671000, '\xb1a13ceac5b9ea3f', '\x01be2729b98762ccce066f4009b1f8809f63eeb0a278853d935ecf84f17f290594c41a2d10ab9b7594013480d781ff8dfc61fdcc7679d9dc79f9bf954e', '\xc68219fce629f08f890493a419dee65d', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xfbbff8c9ddc9584d266d05d07575ccff', '\x9df87e4bf11af249713603ef1ccda0f84eccf13290d32d06d44035456d6cd47a', '\x0101d14c4b58d90dceb1e78d2473648fbf78a8677f18382d258390beaa8e638543851e83d5', '\x01804423d4e4529df49a54fe04b441def5281f840fda0647246075694a76', '\x01c6bf27bbbbf5355677741473bf0fe98184a8e05c173c3d111084ead6fcef9da635759431', 1797436074028868000, NULL, '\xb1a13ceac5b9ea3f', '\x01ff251d36a2dfcf981e4dcdd697c22261ade2500a397424a10390a9fcb0f4891403224891e24f32cfd1e648f092257f7f915ffcaa4cec6350bfa66b62', '\xc68219fce629f08f890493a419dee65d', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x40d1afcf21b25c1c42bdb89561f4980f', '\x070ac52ce442f17be5b97bb8373dc5e96c2c2429e20e68000335cbdbf1e20aa1', '\x01c271e4d31d7469e9538898e3ce243b962dc22d8c38c8e3d83c40f97cd0ba08c86c30bc6e', '\x017f3d36459510d53b713b27ef7567a4b86b44b39a1fb7965d8fbb929238', '\x016767fd4b97e6e3f5dc7be751548dac2f41574e5a71115c89708160e5608d8b1bfef66aac', 1797436074040071000, NULL, '\xb1a13ceac5b9ea3f', '\x014cd5941722239f4d0399b6a6d5859fa6ae7d55356696fae4c6df82f07f2c99eb6f3995277b3e8ca80a945545ca2f19d2e162a10a3e433f9ab4db3985', '\xc68219fce629f08f890493a419dee65d', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x1a5885c424a3bfcb58fec2158a017bad', '\x50dbf0048cf461a797be3e9da61e1e30b29195cd6b468fb1707ec0fe5c8a4f8d', '\x01049a68b840a4a6760644dbe90e08c4e72d7704e91df33e05f1dc1aede70fe5db6237d7b1', '\x01a1b33c5d2bfddd33653997818351fbe980f2cbd9998f907d75ae117708', '\x01c31dc97209930c46ed6d18fa27df38ff1c75451643facb7ba5b4383eb563f0a522210a08', 1797436074051135000, NULL, '\xb1a13ceac5b9ea3f', '\x01087428d44781f36b4d45c82c5a40113538b7c29c5cee7a90bb609a1a2d57bde898a518dd5926b5676fd8fe4103f2e2a0d90735858e3d316746af92a2', '\xc68219fce629f08f890493a419dee65d', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xfffc064c2b98b62bda0fe8e6e17e8c31', '\xad51b2327233ecd1380fb30a976c65025fbeba0af19aa296a207d738eda4ba62', '\x01ba1221c8af2e218549d74e32c4aa8f54dd99520c15aaab05292f484a4b159b1b641d5c1c', '\x01f6a47d10a9c2c150361fdf04ef7742c197b546e5181e42e46bd3e579d5', '\x01d456df859a92ef3487b1250b569058f4f112431bced14e2ed9f12ac7e663979f869367d3', 1797436073825514000, 1797436073940647000, '\x9e55efb403aa8bf0', '\x010101ad6364c4ea6ff85639462cfc5c69b07a71327d93d94a91ed523f9781c19c408d1207d1fb8d27637cb8bd299af1ebd5e37e65212af872bac7000e', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x7b423a69f71ab1d7ce7921381278a465', '\x406bd77593cc9354346fd4bfbd2494853b7a4f299bd88c4f378ce85fe8616912', '\x013e4868dcf02fbca2e35a334a0c81128823718e63ba2b92833276033830c630882aaf19d4', '\x018fcc7b143e7d7d46e248751ae6942eb6645b3387bd186d6150d6ddb470', '\x010048b62eb7d242ab1f431b160df81f4d08eaf65b8bef9b7a15815b05a27eeb5b514f040f', 1797436073811409000, 1797436073928150000, '\x9e55efb403aa8bf0', '\x013ccbaceef570f5b79ce308dbca4faf42d2b7dc6acf70c1905735a62d18650b0940c99559c9760b05e210ec139b141168e16f94caf673128d32d6cec4', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x217f8086acbaf7bae6b592ecc1f49d7a', '\xfa24da8782007b60ce126ff0b5afd6a2eae7c1a8576df592dc2d83c486b4166f', '\x01bc7f71ee04045ecc3bf1ae5f5ee97bed2f3e9fb4f3c973061d15ff50e118681578f059be', '\x01a9ae47ca8d6d1f2e7fc418bac76bbec84d0988b6bc5c760a3aefe26290', '\x0163ce98e42acb3e14b35561d4736ac967ad8e76cd2fad9934185acb7d22cbbfb6cb0f5b36', 1797436073837647000, 1797436073948211161, '\x9e55efb403aa8bf0', '\x0156a9223113649a5dace435d62d18700f5ec442831cbfdadc78fb8cbe90de7cb499322ac166d2d72a8c265151e95ba7e54ac8c3f41214d578580ec443', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x6ac1bec96547a5b48953038c08f36b92', '\x8fdf91d8239fec13bf133b13f1bda16c54ae54f2a106e39ec5f1ba2535eb2d9f', '\x014b8876c1e7a93896169dce7a675048730938daef8a0bca19185ea3e148c2dc6c169b975b', '\x01a24a7dc1dc84d21f6484050f2892c0acb5ae57570ca722eb8b06bea527', '\x0182759a5cdf385cee539be668fd33e350d5de4b98c662408526a9eea66b5e9d4b48655f1f', 1797436073851116000, 1797436073955951306, '\x9e55efb403aa8bf0', '\x01c34d40cb977f0d2f61b5b116a4b4161825caed4fcf8b8d12dabf6edee396e7cdc72f5960de6863a84e3d5b529295e059ac90272d2e4adf8fb0a0b8c1', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x2c13ed3f0247073f9049f652a897104a', '\x139e4cf105ec75daa19a9f45cbc500090ac864e955496e3c9a4598668fefc367', '\x0169e94ae5b0c732a745b178f9cf7093779ebe4b45e30b2a2a49a21731ec850c6a135d97e9', '\x01c4a80a04be0ea2b7e06efaa8797f612c29f912e63fdc1259020ba49633', '\x0174944573e8440f45d9b24a671c48c45362090e28862e83c5e6000bf5e9551e27aca9c99c', 1797436074062443000, NULL, '\xb1a13ceac5b9ea3f', '\x016c30344c00174ef679971b1a46cf11ef97170a8be5b141c473788f0ce6f37bf0bcbe6c8bfa01e818a01542334a06b98fac07256f46e0cba55f35408e', '\xc68219fce629f08f890493a419dee65d', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x40444121f87afe068bea6181d991de0b', '\x30dc10c0e05a7170d1133fca0402f41d0a8546a06f00e0436c04bb4f78686851', '\x01c445a620ed39f52a7a0f420d4c1bcf57a19abde0e414b7eb839702500d9f7c46127864e5', '\x016f92db448612fbe3ad4bf300f7c80578573f12600c04a5730725fb5e13', '\x01fc0c969a498ca0695a83ab3229cc3e503cd5472235f89ca033975d1c524a4b3cbccdae44', 1797436074073141000, NULL, '\xb1a13ceac5b9ea3f', '\x018f2bfd70d3693242ea474b9b5801fce1adb930ae48d2051c7813f72d20ed58bf3ce2f9646d5e1e58f943805b7f028c5ff4806d0138fca932592efcbf', '\xc68219fce629f08f890493a419dee65d', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x46aa6838fa43c829dbbf9df83770dc0a', '\xe91bdffd524530aa0c0823851a1da22caff2538df472aa4550819170d6436e65', '\x01666d1131d17f1c513dd074007971faa83053d611262227bd46895749c92e03cd0edb0cf5', '\x0119a793131778aeff120c70e839efb1782644fecf8d22669add84e81316', '\x0190a8ec00c073a8d9a91766413236694da54c36aafa29f0b82ec74115618c316ec7859c0a', 1797436074084002000, NULL, '\xb1a13ceac5b9ea3f', '\x01339b497f0ec1f969817cc58c0b2e95dcbba10908bd58cdcc9f846ce1bb9c6e2d4930886b7af2e5155753e42d1a940c8b3f0e1989d618a9ccb17f2190', '\xc68219fce629f08f890493a419dee65d', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x21a5f327be1f6f5e8f8d86f491a4cd64', '\x2545c762cf2edaa81bff3796fa4f4a7ac7de08d5f07414c87e75395ff85a8fcc', '\x01a20604440c9ae2aaf8f21d54f516a4d8b3dbbabac2e9c93d0311d9ee59788953d7065c42', '\x01a4af032d166e7d9dd426d4db3c56bb61a8567bc9ed4562911adcec5927', '\x0170f047363094a09b62d49f182f110ca1aa1913bf8fd4990848452c8c2cd9975de3ab8822', 1797436074095489000, NULL, '\xb1a13ceac5b9ea3f', '\x01306a125c2e06515cee16501378d6fabc26824682eb14e432d05d50b8a0249abe6e778f71be532889f6ba0c02b05ef6d6607393fa05b5d8af26aa1ede', '\xc68219fce629f08f890493a419dee65d', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\x945e98e0ab0d0da28eed4ba0c1369a87', '\x2aa512414701a304a8b5dfb588943fa7a6a52e2ac1847c49abb8feb91648f429', '\x011546fbc3317c4f47b347f3614efa83c1e3e2822d403c58cce20afdcf10c17e6cef1cf6d8', '\x01857c379ea0aa5265baa3374be33a9b674bf6387059309386581594b84e', '\x016569bcf429841714a42bda081dfe3e7fc80b3c474137b9b08b5b155c1a6fb95f38c9bb1b', 1797436074152671000, NULL, '\xb1a13ceac5b9ea3f', '\x012b91056ec383813cf1860715045d55cc7083e1d460c20a4003fa7763e33d122893c2bb43136ff63e718c9258c7c243fb93d026a6d9f97fe2c7ec6b66', '\xc68219fce629f08f890493a419dee65d', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x3385a71e0891c9e6810ac9112c4aa5ac', '\xef5f813e9d2963f4de5d6f6443704f010e47c87bb0fd7bb6f48443215521d8ad', '\x0167e518679fd3e1fe997e4babefc4ee5d78f29d75d147e463c137e31623339caebc41677d', '\x019622f8b0c18d1c48485d20a204efa325fdb860bd46ba97b5658fe22c70', '\x018a8c3248773c664708ee4de18a6a593fe8f55fec815b5569615a427dd4f6928c8da7593b', 1797436073862181000, 1797436073968700736, '\x9e55efb403aa8bf0', '\x01f4f9ea0c67c0355a5b5762b48eee86166b841bac853b7c759529a92babb0b6e84a893eaf9c30bcc877e28e86ad839079dd5b047510f7e05d034d7415', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x3f232dd7c0cbb6410e16bd1ce601a96f', '\xee9bfd6422a936f6a14d855aecfd22537d43bd088f2fa5d6c9c2b83fe9825dd2', '\x0134c65ad5872fcbba03a2b4f2da737cb6cae4d6c71f48ac06d098bc4f65fb20fd4853a06e', '\x0150dbf0ccad4810ef2f7af3fecddd3fbc752bd050d81bf47fff05287ade', '\x0109187b87bde002f9202520a7243131bad39979a695733c8f8b845c3ab864e11d7079a34c', 1797436073873673000, NULL, '\x9e55efb403aa8bf0', '\x0144603f2e874aad4ecb1572da85032163d6e29d3731855c8d5cfdb1d3f69fa2f5f42e0c245dbab481cd18936e0d54ce24e9d9f2d1514011937bd0e1dd', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x9928295506ab981eb24feb14e222270a', '\xc5fc98d4f79b20483b952ceb530a41bf0b2b420d9fc2e2f79bb0725c1b5fd2a0', '\x01973a7e23e7e3f0a7df8464cb19bf4c51860be9924d8e55a2b6d212a1bd34608827ba746c', '\x01bb67e2fd210b3e571dd003f888ba9054ca3951e8a2633cde5d4a5669ad', '\x01521ddd60b74ca1a7cf1881dfd4695ffbccc708b5b834065c29d2abe9d57321e0681f7147', 1797436073884616000, NULL, '\x9e55efb403aa8bf0', '\x013b0f6c7db4d1e8897075dd21fef6c95e0a739bb9ce19a6f28f587a418a2b05f8e878f25917cb726946569ea672be06236419da24cad486144c0c890b', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x3c0933c3b2f38926570cd01dafa8579e', '\xf3a6f14b050f0bffbe8dd74b1e5f5c4447e6cbf56ce962a207167126c76a1d9d', '\x012192c7d99e243ba07e98f01b2ffcaf56ba4f7bd492652ad142b3e8096ebeed2501a7025e', '\x013a6414bce49285fbc0a886224b65d5b3c89876d393b9f989086d5b17f4', '\x019cc8b7011d759848282e81dbc044b472827f20dd1082ebc06f4071012c361ec7b31c2f84', 1797436073895319000, NULL, '\x9e55efb403aa8bf0', '\x01076ab1742132068870203e9a7492ef92fad1c929e0ca36f92a6958a5e17608f7a4489f6bccaca354c8924e714f581a960cd7d28b0bb14f4302791b98', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x80cff1ffe2ce00f4aed727ade6de8fe1', '\xddf4582f0ffd292344d67129ca926abe1cb06d9fc2e7ce27d52b0f24aff93bc4', '\x01b47c31dd24e65c525104d6db9f9b628627432b73a623ca47cc1fba522b61adcf7e0f33e7', '\x019a79ba09a55d48954079d8341e64e47a937853cd5e95420aa41356acc4', '\x015bdf03c45cbf1829ff2b71286b5019e41a51a027b1cde2a322a68ad30268a14ee726f657', 1797436073905861000, NULL, '\x9e55efb403aa8bf0', '\x01291f8ef44faa373350d26a381710ae7fb64c6f09e9d1f46e24f28a7a5d26df8fb950b59ff0b0a35dd538ef4a4ec37477eaf828855073406eb5807800', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xc663161481aa24ef61b14eed0ce44114', '\xd495ebe7037950694dcffd79fa2fc7778625383afed717c6b0ec1fd7669a29a0', '\x0185da8ae73ed712cdd4f7bf5bfa0048349d222799733177cf92b97b4b5ea95b3e6d53f1fa', '\x01a37646485e8aefbb1b084efbbec67f3e81c4a10342c741e6f0678ee07d', '\x016bb467599643a4f94b9c967fd34fd30fbd59eda69d106d7bf50bdbce878a8afa28fb4195', 1797436073916611000, NULL, '\x9e55efb403aa8bf0', '\x01b9b8f72e3e6a1894c65b8802ff3a7ae4aa790a50c873732e06f07814339951bbce4f9c483e50b7bbd17e3d1ba761d6af75905acc0d2d4e7940919855', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x00e792529f966e279046d4759c498ae0', '\x406bd77593cc9354346fd4bfbd2494853b7a4f299bd88c4f378ce85fe8616912', '\x01a40d290f49a3c00f96bd15ca8e7b6d9eead28547a561d1c6cb5089a1e54e73a767cf222c', '\x01406ee713391f9c428bcd3ab88b457031b7ccf26a423bb08b41be304a1b', '\x01597955cb5193a95b7ce1a97e452946e2ab71a5d90fe04d94dcd01bc27ca8c6d0faa1e33d', 1797436073928150000, NULL, '\x9e55efb403aa8bf0', '\x01017cf826fa713265ea42cd6001a8a57f85fdf8e8967094084eaaf68850afce6e3d04958b311aaa643542e5e9568ca86859a3b418acbbffd32eac28d0', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xf811dc260ee4d84f69cbcce1a4f380be', '\xad51b2327233ecd1380fb30a976c65025fbeba0af19aa296a207d738eda4ba62', '\x01e6c1035a636c381ed374fbf84bfb2752244a4eb806ecf4b86eaa5eb0d1fcade2339afaff', '\x01d8d5806d974ddd8700f766bd3e7a71d6357495e19bde43c4990d29c37e', '\x01ffa2c1b92735fc0e82f1854a59b6fe3344955b8d86bd620ad905303ae0ea4307dd8454b2', 1797436073940647000, NULL, '\x9e55efb403aa8bf0', '\x01c481b77c6584940cfc610318f45db9aee0dfd14a19054b93b90bee3457ccf3645dc53eb963b7018112c525ae6a550722b5a5fddfd71dc901b4dd125e', '\xd6eb099b6c928c9dfd2c7dda8998891a', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\x2db456fd2b6594a12a33bac8dcc06c1b', '\xb8a59005efe0a2fa164c0dcf0af331fe35e0f49b02857338b3a34c0af2d25c0d', '\x01fbe1da0afae1cb5cc7666dad6973cd3fb74555ea35063dbfa6de493356a814eb4c08e9f2', '\x017c47f2d748f62884f528c91ef6a2c213667d7b37d7581cb1b67450a27b', '\x0127a0a9c7d4d79754910ad250969f13154157bcb66a07628e5ec7ac9f507a3612014f9f9d', 1797436079002151000, NULL, '\x9e55efb403aa8bf0', '\x01247745ce77f410bb951feef16d972d588dd311990437f3be0e99f213ce98e2ef7fdde15b80fd747029d13ef18e5c3a7a05c084b65cbc71b9d8d47678', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x684c3db4fb796b3261081f608bd597ce', '\xd95a2381f2163e993e2b2640283c955d', '\x277aed142d5ab34c77c0af984d207cbdb1b36a98e5ab22dad3832df514520b7e', '\x01b7ebefb56dff78673dcafcbe24d525788c2cba8e6d69a5fc460180bb30d56d90aaec78eb', '\x017c79c1791019b4afe95387e7a2a0859e55bf2dba1470d9425fe8aa6907', '\x016b488a7b9e05cbdfc5d0e32762660386cdb6fa112a3e10b6c267af02da485bb4ab1249da', 1797436079014954000, NULL, '\x9e55efb403aa8bf0', '\x017baf27c2db7c33d90c8d889311d64fef0b4f5a0bef0fdc63c68e47ef8b4f0b8cbced523cafd91c4b81c4cccb5a59a3a6b11c3aa8492453cf73b310b0', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xab2e3d5f7f0b40f58238eeb2c16d9fce', '\xfc32594e1520077ed1f33028b021fcdf5b6df4243e332f8ad1bb499164ed493a', '\x016d1dec53d0c2283801c32d8aa5832aba4de4f9b4b3e5f1589b8ac08562afc11f5372acef', '\x01280448d3902ee5a69daa14484c9a3d08499c3f5eb2a24311ff6715e6a4', '\x01dc47b433e03cb83575e73431f9a06d7e37dfaa5da7d9a6769b6b53f11eae4970747b0972', 1797436079027750000, NULL, '\xb1a13ceac5b9ea3f', '\x017725fd7c5f0fb211779715e7ec9dc3bf921b92b56366a57edfc6d1edb1fb8f374f363d31e8cb467f8915388ee84c6f05849e1f9c92d14236ab366a02', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\xed8d37106ffc51c811180ddbdfebc76c', '\xd26ea9d5a7782ad22fa53b038d28911b', '\x7ba9a71a349cc848bc2570a2e8e282c7bff3bddb4afb3f8f4245729ce774a234', '\x01454a72a21b6f3dd822c3d58ec4f376e59608e00e898c50bd875da95d15425b733a0093c7', '\x0122391ccb605903c5aeaf14765db95ace212918b2277c68dcc4245f2ec0', '\x01cfa6f8d84c8eaf9b7a9fd9155e7f6ab103f1dcb56ca5986d15317b42d8f60d85ef307dd6', 1797436079039482000, NULL, '\xb1a13ceac5b9ea3f', '\x01764983addcd94d11b11a162bf75dffe4a079ea23105aaca6ec9ffb94e03692f718f85db806b942609d0600f224b9f7dc82be66c0b30fa7773c69ab61', NULL, NULL, NULL, 56);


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


