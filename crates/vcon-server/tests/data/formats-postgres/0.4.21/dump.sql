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
    CONSTRAINT admin_audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT admin_audit_place CHECK (((n >= 0) AND (closes >= 0))),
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
    CONSTRAINT audit_leaf_size CHECK ((octet_length(leaf) = 32)),
    CONSTRAINT audit_place CHECK (((n >= 0) AND (closes >= 0))),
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
    stored_at bigint DEFAULT 0 NOT NULL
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

INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (2, '2026-12-04T06:33:32.000751Z', 'cli', 'tenant_create', '\xc70871642404cd04b7d26a5c897cef5bfc036b0a569e67cbd9509dd915464904', '\x015ea97256f6a107e80d111c3b0416891bf8a589ce9907f1bfb9283a871d9c8b1fb3fcaba9c03233f97815c91ea38df35a7a0f686540cffee32157959b', NULL, 201, 1, false, '\x9f13f8997865d5c6', 0, '\xf64416f0bd90009eaceaa821ea33e482207473a8493ff3ae017fc1b9a23c43bc', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (4, '2026-12-04T06:33:33.759384Z', 'cli', 'key_create', '\x8e6d15659d5c89cab7ee1053f191ff64ffc308916d736af2e773eac54efbdc37', '\x0167992ad5c48132f6b5911219e1e0dfcde418fac7d705cabd5bd0739e50b1c87500d4ba35a07f88a2042adb7e', NULL, 201, 1, false, '\x9f13f8997865d5c6', 1, '\x9cd1c05ca32f046ab44b3f862490f71830e230f9783afa5b9d69e57e0377ffe7', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (6, '2026-12-04T06:33:35.459664Z', 'cli', 'key_create', '\xfa0a550cc9228cf364d380d8f433d76a6cbcec882cfd753372a6cd0b65c040b5', '\x0150b8ab575c46072dad596dcdb1708340caa611b00e37995b590112b7da5792d561750fb3ebfe39e8ed7ce4ef', NULL, 201, 1, false, '\x9f13f8997865d5c6', 2, '\xd10dddc87a6c98e6439cd89bfd1bff0ca13cf983cca369ea410b1bbf4afe4b8b', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (8, '2026-12-04T06:33:37.234568Z', 'cli', 'tenant_create', '\x9680e69ef01c33ec95f20ea9daeda6c08ad1bc032e898a2be1d1c980110208aa', '\x01da221f2c02f514bafc5568ed0aae49c343d5571402e293990e5e2b19c535dfa682375f4dfcfa22c281e0ff8c139db0f48aa15246082aeaa78614fd9e', NULL, 201, 1, false, '\x9f13f8997865d5c6', 3, '\xdf0306bf969bdfe595d22c4802ee53c276ecbcce4672d409f54ab249022b17e3', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (10, '2026-12-04T06:33:38.89552Z', 'cli', 'key_create', '\x539aac92aa795a15f42bf0f238f71f906efde3a035a1195a686bfa2e49288ec5', '\x012a55f13dc05a8f8cfd35151d874566120599b06dafd5bad2a5f0022cda53150508b338dc154fade8d26b97ad', NULL, 201, 1, false, '\x9f13f8997865d5c6', 4, '\x0e24b577350334a31dd56b4bfc1cd7a71debc7b32ebafe3b1b80b0baf836a3fd', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (12, '2026-12-04T06:33:40.459593Z', 'cli', 'key_create', '\x1540f1fec0d9e1413f77c11603aa2bcc05d382c9cb544eec61892fdca46369a8', '\x01f17a57babdb1f2fb106d7e2433b29948352d965757264509ed00d24086aac11c2a3fbeae375bc3142d5bce23', NULL, 201, 1, false, '\x9f13f8997865d5c6', 5, '\x4b5e1055e4c76bbbd5366c5da6ea7f58f9c9dd53062d99e2650cd2373a649713', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (14, '2026-12-04T06:33:41.987946Z', 'cli', 'key_create', '\x7887f8767e40a23d865d5a869ed82bb13c4c47db0d18b27ae40c625a1ff1f124', '\x014eaa41d68cf452ed5745d580dc9a1727de43299a2d8890ff095e8c8caf04deca694a0a841077b35f81195512', NULL, 201, 1, false, '\x9f13f8997865d5c6', 6, '\xfbca834c8fa83c06b86fd5055eb337fba8cfa7679808a99c21997fc3c3aad4b3', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (16, '2026-12-04T06:33:44.482464Z', 'cli', 'user_add', '\x6498878a98ab6b5087599c694329115e8c0853c74e1110936085d5e68894ac0e', '\x01d408c25816146f5ebd5053cb1a5814d978b4fc061eb6540f283bcb2317aec15b31eaea2c7efa6daa8305be4fe271acab4fce2261bb7f8f1fd1bd9fc9', NULL, 201, 1, false, '\x9f13f8997865d5c6', 7, '\x1d528513fc7e27ad2caf9546f2524d3109b1f0f79b54e2a67fe2813246f1a6b0', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (18, '2026-12-04T06:33:46.18664Z', 'cli', 'user_add', '\x55a161eb4ef9d7b4e8c77ce883cb2b12ebb739dcb759872df37c04bf4f3f23d4', '\x011f1ad20a9f72c37eb7e9563f77d6faf6e053858f9264506772f14fe29413f570e41ef742a280665cadbaf3dd883ffa2f67209cca0d45b107492942d1', NULL, 201, 1, false, '\x9f13f8997865d5c6', 8, '\x03fa944335f34429e23569a94e05e8cdf86279cefae66683cba589fa41b438d9', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (20, '2026-12-04T06:33:47.829947Z', 'cli', 'membership_grant', '\x7095fe972c287034982d812a7ede0653085467f108a67b9096adcdee68993017', '\x010d1f24a9aaef1eca6361ec9600fb765557c5755a04f39e29aee7de333d481a632d18cddd7a6d83f972dba630df03b8fa2074562989312ceab0fa246ac04b38f02de1ca528041cf04e03393fa8dc11bbba3eb099b290b1d89c922418d8c77c42d2d4f4fde', NULL, 200, 1, false, '\x9f13f8997865d5c6', 9, '\x931775ef059a9dc45141b436d9e8b545b3bad7ef9e4cabd6ff69dc6f52b0dd1e', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (22, '2026-12-04T06:33:49.359209Z', 'cli', 'membership_grant', '\x759602a4a8a316637cc995833d1f4d679bd0c507b80599e5d8e0426fff78419e', '\x01649d10d2a337c6df8541b565484573154502082e1e6c40f249a749e5e1920d58fb5577777714e91635430bf1de244bbd3c4e643d0d68ef36685c271301e1bec0b3136b5664e57a5d849e70c5b87140c382f0608b8a29e78d854a88beede0138b709039083a', NULL, 200, 1, false, '\x9f13f8997865d5c6', 10, '\x6ec7cb534b31406ba2afe45f2c5a7f4e95c88138594dc7a744bdec9e1ad4f4f6', NULL);
INSERT INTO vcon.admin_audit OVERRIDING SYSTEM VALUE VALUES (24, '2026-12-04T06:33:00Z', '', 'auth_failed', NULL, NULL, NULL, 401, 3, true, '\x9f13f8997865d5c6', 11, '\x5592fd61d19634040b38fe38b32d9e836aa78aee2f198d7609ea17cde1eddddc', NULL);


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

INSERT INTO vcon.admin_audit_key VALUES ('\x9f13f8997865d5c6', 1, '\x0174783eec41fd719c83e2ed3ee4bf30095c3fa135e95299b2b3e3cee67c2ee11c8704c83ed586090b54e7cf777cfb9a62685a61e5b01095947f0a46fe');


--
-- Data for Name: admin_audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: api_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.api_key VALUES ('\x30b641fd2f6cd75a', '\x57e8fdb30d1c54e63ca527767d52e615', '\x7717e4e51d05268047b81aac05992362b4b6cdad2e20db2cea47573ee46b37d8', '\x01edd49a0cdce0f3f04bba2c16ff7ec44e530c4fe342612a9d6bb32d86b57c1fc8', '\x01c13cd889d3571cb79a06c38ba63ffe693e97a42db37231dc7d804c82e9030698fa948da09b7ba8d1532de4', 1796366015459664000, NULL, 1804142015000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xc96a88153183a382', '\x1d21769521632a2046f6349d19c46edb', '\x3b526ff9a12f42b6f05195e4cd1bd6b3bc1311a3b7772b1a53a851f86bf33981', '\x0118b3f1dca0be353864b210ed0f9b7f877acb052af477430f49aa764985468f6e', '\x01f60ed75949bfec9bdc7344c2f53ef39e66edab33a23bd9db733158e652b4cf70c28468140fd287714821dd', 1796366020459593000, NULL, 1804142020000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xb6b823bf6c92ed14', NULL, '\x9843f1ab77e1ce94f69f18c559b901b084969b0a76d5f737b6b618e711161913', '\x0120466feeaef57e38127f7eb88041cc5ba9c9d817151d9c492dd3994b2b3c820273', '\x01ddbea81d2bcb9277a367ef1157476be6849187d26f64255fe2cafb0c5be216', 1796366021987946000, NULL, 1804142021000000000, NULL);
INSERT INTO vcon.api_key VALUES ('\xebd4ef8a132664cd', '\x57e8fdb30d1c54e63ca527767d52e615', '\x8600b80833e14cc1609f7ae86e56cd83b5da14af0d42e4dd01754e47f5289748', '\x018615d8511bf0c24871f68b89f6177e8c2a31a21c0413bec2fab5adb4218b20ea779f514e83e9ea8dab3fb85c096bce9fd1b9e01b557079da3d', '\x01962557562e0e1b75981bd4db57f8bbc48add1040137bda79e858588c9e285273a17a9d88eb31066a5961ee68a9', 1796366013759384000, NULL, 1804142013000000000, 1796365980000000000);
INSERT INTO vcon.api_key VALUES ('\x1fa44a46c819569d', '\x1d21769521632a2046f6349d19c46edb', '\x3aeb08cc73b33d5bc14de592194896c8c00979b2a15a5517e85bb88849d0f152', '\x01b581d2f7dbd261f742f535cbfb983705d4c39698013000a9fc6b379bae7190f54f9425a21489b614c5d15afd92e5ca4d8078cc5b2801727343', '\x01b715693a83e0b8d3d67e209034aabed0da881cef03ca7ef49ca4c03c65dc36508cd09d5c17fed501c0e8d22aeb', 1796366018895520000, NULL, 1804142018000000000, 1796365980000000000);


--
-- Data for Name: audit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 2, '2026-12-04T06:33:33.76473Z', 'cli', 'key_create', '\xa2203fefa941c61b4d422d7738bd77a00bff2ee6de1845d6fe4cc74b90ed3111', '\x01253f07884e833a4b2120856b3f7b5a354d8518018b8995e3e135b6aef4dfc745802e9f44c4313fd1c91aeb8f', NULL, 201, 1, false, '\x0b9e53be1b220ec9', 0, '\x6d2fb231e5c752d602f6fde2d62d5286cec25e9f40cd8182735f5d1ec21db5fd', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 4, '2026-12-04T06:33:35.465253Z', 'cli', 'key_create', '\xfd93dc0763fb7b9f893fea6175827101de3ba3fbec21175597ddbd4553d8382e', '\x01b2ec5417a423d7a6c20f91d2b081dc0501b7492359f820c19d62525b45c27637c49af66e04771ca003c14709', NULL, 201, 1, false, '\x0b9e53be1b220ec9', 1, '\xc830ce333b66948acf5ff1440803fd7a7da76c5d87fdc54cf32c7e4d4e292c5c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 6, '2026-12-04T06:33:38.90115Z', 'cli', 'key_create', '\x3cf717de87d865fc24b9c1eb5aa885b3515446246c0564820e46a3b4a7da67e3', '\x014339095ed47a38c9596d62a0f89e6d28f5570b2abc509438ec8034e2dcae26296787affb623c9684de8ac817', NULL, 201, 1, false, '\x1b4bd0b05a8dbcb8', 0, '\x6c49966167c097c69b42bee1490f19d92c0629b079f932f0405caffd02b13714', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 8, '2026-12-04T06:33:40.464992Z', 'cli', 'key_create', '\xcb07c1241e61ab85a2b0ccd31020ddd0ab2709a0825c16ee04ef421022057b30', '\x01bb59cac0e589288d0ca1e507fcd32c4355d1b30b21284caba8e525553344c3b6fab9d2604d7fdfb850bc4b14', NULL, 201, 1, false, '\x1b4bd0b05a8dbcb8', 1, '\x135029c7638c432f7bc40a9df6d756d7adc0357275342e5ed2a2d7835a08e8e3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 10, '2026-12-04T06:33:47.837111Z', 'cli', 'membership_grant', '\x81c47759b9335c4c7e3fbff738f2be64e36987c6f1dcdf953a6891efab920e1c', '\x011eb3e8b837922884f6ee77ed20a6e5ac7ef03c2afb8ab33b4d2d0a147b699bfb0efd41232bf210f3703a1ab986c054c20c691671007d46932a3d928a83071d3bb77a6a095a2e57c488fa0e6cee0e3a7be80440fef5b18055f244d54a34a1d689c31efb24', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 2, '\x948cf1e09f85ab8b13650960738cde3660d707af083027c89d091b36997e530f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 12, '2026-12-04T06:33:49.366402Z', 'cli', 'membership_grant', '\x3dbd38b713f85366921ce8d37f906d53e2af2defc3fd1fae774db05920788cc7', '\x014db634bd03a4b1f6276999083c24dfc4e6480f2657bc2dc942bf23353a74fffc3b0c8b1e170cafab17953949e172e7638ee4eac7de3fe75d47b0c74ce93d3cd6646d828f6297f51383cb62b4d60b7791acc86e6e060c356d7cab2d0f8846c57f8610273e0c', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 2, '\x840a8495c942517776911a15941c1f01894267886ac5e2cc748baf83094c12a8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 14, '2026-12-04T06:33:51.311453Z', 'ebd4ef8a132664cd', 'create', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x01654aaf00ed0a21e57a8b108744a99c51352db866079c7feb8098cdf31cfcc3939573e89de468c823448c6a68a37b6e974ed73bd9df18f3b4433ad037bae98f09', 'b9992a9082f98cece72ee715e9e0314d', 201, 1, false, '\x0b9e53be1b220ec9', 3, '\x2ea73b3c03314c2835f76c13859d78a4405e0d5a1daad9587c94908c84e9ca07', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 16, '2026-12-04T06:33:51.323084Z', 'ebd4ef8a132664cd', 'create', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x01a80b7306e0dae9c5f6af500e3c12d9fc7651aedffceafdebd927c7276e1d56a28066ddd2e5ad81948664aa22446bb7341b41cd1ce826aafdce6bacb83ec44cab', 'fd2fcbc305dd99afa50a46974a64ca21', 201, 1, false, '\x0b9e53be1b220ec9', 4, '\x1951de358cf482513992d4c31437fc89ad9ec5c1eea750df1d74eacad64c79c8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 18, '2026-12-04T06:33:51.332752Z', 'ebd4ef8a132664cd', 'create', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x01b4b53f5fc2f5248f51c5ed93360dd023144d20aa7347f9dccaa5ac235fcbf0840ed785a3619be8ef70afae009c5e86b04f319d89640247d01619b0cf147dd87c', '19b0c2b1a38147d7861715a1d635bbd7', 201, 1, false, '\x0b9e53be1b220ec9', 5, '\x00c84b6df0eb11f79ee5241d95eed48a6a5d3dcee3e0fbfc5e9caa82493dba25', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 20, '2026-12-04T06:33:51.341324Z', 'ebd4ef8a132664cd', 'create', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x017731cbe30236d6143979616b2a22247fa8eb4fb6a0542a499208dd82d9eb6517c79ea1c478f058398a78922829e71fde399a02a4fe3a07ad95cf4ec500ac4568', 'f34fc4f0f884ba293aee7bea559eca93', 201, 1, false, '\x0b9e53be1b220ec9', 6, '\xd0c78971cf193e4adbb02fabbb9e8604b9d48726e42ba96cda1aa3741e363895', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 22, '2026-12-04T06:33:51.35259Z', 'ebd4ef8a132664cd', 'create', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x01a5eca5580c6a8609579263316bcbc5146643c4be16753e55492f7eacbfbe8557adf9b8448d8a89921f24b7a5e7de7310888f25e0ea6bd438db49319f5bb74a28', 'a7ca2a2f9e859bdbce2d9bfc38182faa', 201, 1, false, '\x0b9e53be1b220ec9', 7, '\xd01c39e98d506f26c9ee94b351d10122d2e5c55dd3382f090fb20dfc0adf35cd', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 24, '2026-12-04T06:33:51.363285Z', 'ebd4ef8a132664cd', 'create', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x013e2dbe80b6a1cd14a04fb352b271d848d6bb254c0f397f0bbd6051b43db6dbcc1a52e5a67524ec8ab29ba0abd11bc27aef9f0b590fb18c5499328cc0b10375b2', '5dd47d2be12a6e531c2eab4972745dd9', 201, 1, false, '\x0b9e53be1b220ec9', 8, '\x77d2be139f85e3cc4edc6735b89b394b849cdc2ff73b1ec303bb1cc8647728c5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 26, '2026-12-04T06:33:51.372319Z', 'ebd4ef8a132664cd', 'create', '\x540371b865b2f707c55a946393b5538ad146d9dee0d5f40e548be6410342d11f', '\x0164b93c2c96edced3b5bf2ff86f594aaff0b5084197e2e195922fc59d04fc19566b73bb8bdc09a6692f198608f24f007d5812249a8a5e09186afa0ea8f029a28f', '3c872325ab4feac27c5cf17e9356f451', 201, 1, false, '\x0b9e53be1b220ec9', 9, '\x15996c458ef2291374a45dfe42bf3476ad1ab31ad8b64d8559a55c4846a555f9', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 28, '2026-12-04T06:33:51.380707Z', 'ebd4ef8a132664cd', 'create', '\xd8443efa84be03caeb9886beec486e5f94a87993960d00a5c0aa38b2deb9134b', '\x01289c2efa8ad2e54e9b47b9677de05b6336c58f74457b0793ff758c439ab80b51157c2c361730fc2c9544da6735de4afab10c27a887616449b31bf6c747f4a734', '2ea3f841cf0aaebc1473f0c3150d8d40', 201, 1, false, '\x0b9e53be1b220ec9', 10, '\x490784abf1aecce765adb356bbe38eaa6d82ef8eec23867feb00a6fd68687eb1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 30, '2026-12-04T06:33:51.389605Z', 'ebd4ef8a132664cd', 'create', '\x3b602fc9df0b52951067c57e351f823cd222ad14ba265da579ab8fc3322387f3', '\x01001ba11f9456b02a9dff1257f03cc43bf0f609f8161b940d5d7faaa0bb686ec8368b81e24573a3e7bc5b5bd2d5bd6796ca4e9b6c3d30017214c24f94a9b1fb1a', '80391da189a44590c86a7757b91e45eb', 201, 1, false, '\x0b9e53be1b220ec9', 11, '\xe202f9fd6677268ce52c598befeade68dbacfdb4076dd902432b8ba184bf9625', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 32, '2026-12-04T06:33:51.398906Z', 'ebd4ef8a132664cd', 'create', '\xb3194e745f32c502f401982131067b711d6de1db2924769249edf7dc842192b4', '\x01a6e56dd7ad1f8e0c6bdecc0c4a86e172776848578aab275c3484aba2325d87175f591e21f4fac1f7d33d9342337914d8ed9e94aa012614e293751e7d1682b28c', '8d53553e0c6a4f9faccc3b047a4c6bce', 201, 1, false, '\x0b9e53be1b220ec9', 12, '\xdf9cb0103c1e325ca6eddd2e139e60d63eb0e0df3ae706a5b861a2d7fe6bd489', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 34, '2026-12-04T06:33:51.408919Z', 'ebd4ef8a132664cd', 'replace', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x0120e65ef8c3524f2271a35ad476ebdd0abedee3b482b54b7a3d0e892b103416c3d03a44220343082aeaca5e18849ca684c9a720d8c5c7e282ccbeb039ea6ca1fe', 'c02ee1c92e1f001e6c8b3a7d8a1efed5', 200, 1, false, '\x0b9e53be1b220ec9', 13, '\x081c31cd974ba4764ef1c55f19e86436b5255a801ab7ce2c5054587e6ebecb8e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 36, '2026-12-04T06:33:51.418883Z', 'ebd4ef8a132664cd', 'replace', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x01c7492b9f6bd3704cea8ab1cfe7573107cc7cfe1f5740c9616f5301bf943035fde2fa9a81a8efc06a63efaa7462b186be413e63a4c1c7fba530379fb522f23a0f', 'd22a0c6358d2ca763a6e4b080dea83ad', 200, 1, false, '\x0b9e53be1b220ec9', 14, '\x591a244a183affd203c8d81b406b1c577e7e18b3c4e5b3798245cc701e04b90d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 38, '2026-12-04T06:33:51.424158Z', 'ebd4ef8a132664cd', 'delete', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x016fe6b09d83e775f582c187a00d3017907564e6039d3e91df1376ff99cb4dfbcc89304a99c34907f5886124f3b3db302987e574f39e935ef348da02f27342d5c3', NULL, 204, 1, false, '\x0b9e53be1b220ec9', 15, '\xe1529eab8c3262a46c506470344759671e8d68a511e457dbaf09f9a0b2874fd3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 40, '2026-12-04T06:33:51.430886Z', 'ebd4ef8a132664cd', 'delete', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x012c19fd278826735d2beb466776644b0d4c02e5e1853bd48711e25eea40a39129ac1af1c881104dfe04933b63a3cd6fc76384512259297641f184550948fbb7c5', NULL, 204, 1, false, '\x0b9e53be1b220ec9', 16, '\xcf89b260b41e9738dcf6e5d89cf0765f01e030faf57a84da7b394d6615b351b4', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 42, '2026-12-04T06:33:51.43627Z', 'ebd4ef8a132664cd', 'hold', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x01c40e117d0f212332571bd834af191510e042e8e73bdd419bf7e37a3987dad4f4d9f424b899ec03b95314ce7fd3c032ff93e5cc5911c1aadb13b3c4f9d6908985', NULL, 204, 1, false, '\x0b9e53be1b220ec9', 17, '\x08b5e5ea77266bd906667be0a5908777647182853b1fc77384fc187cd52e9909', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 44, '2026-12-04T06:33:51.440076Z', 'ebd4ef8a132664cd', 'delete', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x0132cb377f4fb90b64145db6562d0ad44704ab16520654e0b4b52e8860ed30dabafef34b6dba876631c46f6dc9ad82c5d875363b62259572d42d9370923c99539c', NULL, 204, 1, false, '\x0b9e53be1b220ec9', 18, '\xb5b3c77dd7c8927a06c0cb9d0627feee3e81a69133d7961211aaa3dcbe4a4c66', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 46, '2026-12-04T06:33:51.445217Z', 'ebd4ef8a132664cd', 'hold', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x01e0fca509b524e2f2bdff237ba0886353b102ae5032c5333c100b40a92a4d54508822f57e473f68fcc3dd580238b6a00aba452a12bc99330955429cb9ba3b03fd', NULL, 204, 1, false, '\x0b9e53be1b220ec9', 19, '\x0187f1ab902cdf2b32133b9125f655b0f4b255b764dd93d227fc70b93983b61d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 48, '2026-12-04T06:33:51.454185Z', '1fa44a46c819569d', 'create', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x01c37f3e67ccee6ede9c1aefc73982d0b32e7107e0c39a109a9215039485a7e6feafc388ff8b3947bb3b739b91fdb56c2ddc0bc6e280cf02a11248ff0f8f09217c', '3e407ad5a29552f3be8d60b58320b700', 201, 1, false, '\x1b4bd0b05a8dbcb8', 3, '\xc1e5963f9cf8330d82c9ab56eed3feaf7cc92c36c35fa6fa8b1e5d800eacdd41', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 50, '2026-12-04T06:33:51.46261Z', '1fa44a46c819569d', 'create', '\x7f61751e28bbda94ce001955ade2bcfaee0ea69dc6ce4a8271ded0b9b47d3b58', '\x0102158931ccd426c65f147e1e3fcf1b034b7372fb94230668d82cf7dcd058135bb84f4d783f14f97d199bd07d8bd3091de00474b573ba30ae8161300bfd16143f', 'a5cb43c7febed6b5db977df73095a0d7', 201, 1, false, '\x1b4bd0b05a8dbcb8', 4, '\x11a07db623c438e56b5bd253c97258144c82230c511bbc9f70c81719643552c7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 52, '2026-12-04T06:33:51.471812Z', '1fa44a46c819569d', 'create', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x01457f9af6bf701d60efc02e4e92d2c56fd6be11e3e8338aa48d6cbb01bf25cfed985b558f181c3bc0c5471647ba9d3e29ac9d60fe1ad4e4ce4f29ec3fa8938517', '9fb908026fb1aa91e1839258665eea8b', 201, 1, false, '\x1b4bd0b05a8dbcb8', 5, '\xbbb201caab315dd569f6bc3db04b043bde3c95acae8a5557ca63c4f18ac372c5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 54, '2026-12-04T06:33:51.480337Z', '1fa44a46c819569d', 'create', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x01a19d70a7779a654127327c1174065573dbde0b659100cd5d718270317f5db6ab77e11dc4265efa2f70da206c46b77563afbd433d5c55eb974f8023a0bb47c092', '235f3b3d6d3a077234481ee8e4f850e8', 201, 1, false, '\x1b4bd0b05a8dbcb8', 6, '\x1fbe17edfefb9e5cad85075756174baa4c9b71c4db5fcfbd16ab06afa4d3634c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 56, '2026-12-04T06:33:51.488685Z', '1fa44a46c819569d', 'create', '\x9e64188a9852d44138d5a3b64be28c193a50ddf0c63303670031a5077290a189', '\x01b28a3e4a6e8a15138d8398aa22caaeed811ff6b791298e1596e1421e0b538082508dd02720860b29009d9332bd8f312c3c31fdbb3089578fac5f81734cd8aa5b', '2c051573f53db87ea9501e1256941ae7', 201, 1, false, '\x1b4bd0b05a8dbcb8', 7, '\x2bff203478b2234251fc15b6f63ab3a285d38cfe28abfb1f086b12e5dd790d62', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 58, '2026-12-04T06:33:51.496916Z', '1fa44a46c819569d', 'create', '\x2eb62ecb46727f6b4d392c9b15c360d31b074cd6a8aecd8362b98c3c350c8158', '\x01b81263f3f8309658961b578619b981dd13fb8118845da4245b7208607e9f87f58a80d96bbaa93865eca8b0aa34b49ab7b01f9708d038e1537640723b8fa0f074', 'f49fa4aa056148e60455e2275378feee', 201, 1, false, '\x1b4bd0b05a8dbcb8', 8, '\xd8c42e4275a8d7b4c4e0a73fd0cbfb430816cdedb708ed1e2190c6f42110f53c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 60, '2026-12-04T06:33:51.50498Z', '1fa44a46c819569d', 'create', '\x26f98279ac1fda05a79d0aa1778ae1d37a90212bed33fd4c714c4c27f1508f7f', '\x010ae2a6a97fe76b122f265ff40ebf35c59f57aaf7a1cc8384a6aab3c2c32dc6a4cc241d6c7a75e96f6e433356f004571dab4caf3ba38ece2b7138e4a107be6a6e', 'dc496e3e9a3d61fef4cf05f86564fbe8', 201, 1, false, '\x1b4bd0b05a8dbcb8', 9, '\x348822eeb8b77b1348976e5cfc75d84f35af200f4e7ae3109adc13ee947f12b8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 62, '2026-12-04T06:33:51.513102Z', '1fa44a46c819569d', 'create', '\x54be8debcdf917f50299e1d328fa7fc00557b1dcdf810317703844278874744c', '\x017f4e390bb5c83195aa2572f7bd70b6a43a1e8507c1c6e8639960f03e7e716bdd45895f707c2cecb8b2cfb96b0130bcc1615357fe528b53272dc7b48a318d873e', 'bbcc71345ed2c4dd28192bfacafc5e84', 201, 1, false, '\x1b4bd0b05a8dbcb8', 10, '\x92bdf1dc454a106157f5593dc2d2f10690af65b48543175b78042f859415f3ac', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 64, '2026-12-04T06:33:51.521215Z', '1fa44a46c819569d', 'create', '\x4a5a3c033f593cd2a8b8d1b6669f3f8fcd2c0a74db7fb958f758f6294f088e4f', '\x01559db83e34c8d85121b3c16a2912683459f6a25e5e04d18e0741e21b7707cd32bf5b37545e6a8baf48398bbeb2a152cde59cdc15e55b9b4c3d0a833ea16c90fa', 'd16dd7fd49ff14bf99a6ebe83ba051ca', 201, 1, false, '\x1b4bd0b05a8dbcb8', 11, '\x26ce213f1dd6ddb802241b3b460cdf34902a15ee8f5373e62317e5ae35496084', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 66, '2026-12-04T06:33:51.529453Z', '1fa44a46c819569d', 'create', '\x68b23dae8f8e52396e33516298edd0b3f940cf282421c6151e39786fead7abe1', '\x019f7aa99a0767fd5bc7f5d0319dee065f2fcd8e3fbc3c4ef2c37ac60d75ebd8f93a3a3de8e6a996cfc861d95d558d9a19d255d6d9f1fa6c0f48f57136a01196ca', 'b2ae26027b98f7d602fbdaf10682a771', 201, 1, false, '\x1b4bd0b05a8dbcb8', 12, '\xbaac59bc742a4952e18c1f8cf3db46bee03db7dff4867d2d64af1dd6ccd2f010', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 68, '2026-12-04T06:33:51.538075Z', '1fa44a46c819569d', 'replace', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x01056fa88db174ad60010a58b2958c92e85d28379fdcef0c7e90df610046a49df8c90c205911b0adac8199e8329027d9144e220e707ba26b88702167831066d3e9', 'b6e0061f29fbb4d227894517d9047a6d', 200, 1, false, '\x1b4bd0b05a8dbcb8', 13, '\x78e1ec45669045dd06094157243b41a9f6a2ea43fdf3d6c077fd488bf96e6a00', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 70, '2026-12-04T06:33:51.542972Z', '1fa44a46c819569d', 'delete', '\x7f61751e28bbda94ce001955ade2bcfaee0ea69dc6ce4a8271ded0b9b47d3b58', '\x01c9ce5dd3ea58623c6741225f46dd3deee36967b6b1990f9d24cc3ff81fd0995d4757bea0aeeaede5567a5044063e735fb4d629930a0682db6c3f887f30749614', NULL, 204, 1, false, '\x1b4bd0b05a8dbcb8', 14, '\x17b730d0ff152a5a2aa0753d9b8efd6e4993f683db511e78bbfe4b107dbd209a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 72, '2026-12-04T06:33:51.545019Z', '1fa44a46c819569d', 'purge', '\x7f61751e28bbda94ce001955ade2bcfaee0ea69dc6ce4a8271ded0b9b47d3b58', '\x01b1b0258dedb446b8304ed3d0491cc2eac375710b5ac55f3477411e70c8d0a29dc8f1fb32b5b1616b80459830827a594297760197f0392fd3f8105732442846ce', 'a5cb43c7febed6b5db977df73095a0d7', 200, 1, false, '\x1b4bd0b05a8dbcb8', 15, '\x371d097856dae651e108e5639bf55304b65f3d1526fa3207021fd1326758b54d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 74, '2026-12-04T06:33:51.562907Z', '1fa44a46c819569d', 'hold', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x016a2ee159974a53fa2e61c84a1f113cac4fc719ca25a3cbf525b6706260b4ef53e79f383307887a6f244525ca343a44375705f46a04e1c7d11980c7644e00e46c', NULL, 204, 1, false, '\x1b4bd0b05a8dbcb8', 16, '\x53d460192c685ed3fb21b0dbaaf7abcbc0fa3b3e7a568262622bca246f55efb8', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 76, '2026-12-04T06:33:51.566724Z', '1fa44a46c819569d', 'delete', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x01cf3bd64c9c9ed71d696f80d7160e8e23c50f64e9ea101d0df4f963e15a85735c47b6509742150fea717d135dec6d73f860ad37ea5412961f1f94d339adfb257c', NULL, 204, 1, false, '\x1b4bd0b05a8dbcb8', 17, '\x6ebe7d3a7383b46bb7e9994a6a0b04f4a929c0123e7d35714823b4aaba5412e1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 78, '2026-12-04T06:33:51.572073Z', '1fa44a46c819569d', 'hold', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x013ebebca38e4af57fa752df20f67467d14f6abfd004ab784dd78d8ec980882f4d23cfb6bc0219ca571f5284b4c876acb7bfdd3bbed9d2f08b515b582981e3beb9', NULL, 204, 1, false, '\x1b4bd0b05a8dbcb8', 18, '\x1c0589046e4a2569d088cf9350b6b3b51564120a8e0cec7f7a18f8003d35586a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 80, '2026-12-04T06:33:51.580456Z', '1fa44a46c819569d', 'replace', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x017c8a6ea58b1614edaf0c819bb2741b8d7de962193ad48a1310a36a8d683bba79b955c527a6cc40554a31980118c092382ed61c64716081763badd2aed3aba383', 'c24f207dac1e77adf76cbf76c007c725', 200, 1, false, '\x1b4bd0b05a8dbcb8', 19, '\x571e7315adbfe8d02da1a8bdd459bcb11b6fce6e18773019c5992afc9916a8c3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 82, '2026-12-04T06:33:53.318526Z', 'sweep', 'purge', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x0170060037adc8c79121313f8b008cde6266fcf1256b1ae48919d65b5a10c62eda32f296d8d66153f7f5ba0adfa48fbf634b6c7105dfec1a1126b2470506b2f93e', '3e407ad5a29552f3be8d60b58320b700', 200, 1, false, '\x1b4bd0b05a8dbcb8', 20, '\x8db529337a3812ee284acf9fd4552f2b34a9e972d88ce9e399d48def44db32d0', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 84, '2026-12-04T06:33:53.674435Z', 'ebd4ef8a132664cd', 'legal_versions', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x016b0ac633e34263712a850e1c526d9c965529e14cf7ca90b2bfbb26feca8e2afe71fe8cb77511118b4b25819133a0a8358b711dfda3ab4cc786007f9ee8a2247b', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 20, '\x41795e5a343b41eda62d7be5a367b2d911a7f678f9127f1dcbe6d19cbf734159', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 86, '2026-12-04T06:33:53.678485Z', 'ebd4ef8a132664cd', 'legal_read', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x010e6bd465239d81d1fe24967c83faa808991e91871b86da35ec4426dc10b7e044ee01b059b213c6af59b442e2a1d70d3876533115cc121dd627913ee6f261b8df', 'b9992a9082f98cece72ee715e9e0314d', 200, 1, false, '\x0b9e53be1b220ec9', 21, '\x8446bba2751a8e74b24f21fc8dfc13e94f4b808a0077a704077b25d20a28ae46', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 88, '2026-12-04T06:33:53.683992Z', 'ebd4ef8a132664cd', 'legal_read', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x01aacb03b77134032df514287a9eef382ac2d06bb469abf52170acf46a9fbcb155c87fbed8e8a6b4fd6abd4ffdbc2c9eab039ae9d1244a84d2424d357c596c18b0', 'c02ee1c92e1f001e6c8b3a7d8a1efed5', 200, 1, false, '\x0b9e53be1b220ec9', 22, '\x15b87f981b1ef712a10b3c4e08d053b9e52362440527ccf77078068cdef771ad', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 90, '2026-12-04T06:33:53.688889Z', 'ebd4ef8a132664cd', 'legal_versions', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x0165c36603b1f081179fd9509a4c83b46467a90ab449882f49582068861e2fa15f6c8ddc8263d087e486619750cc6716e43b2640605bf7ec92d9f5e32e4480fc07', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 23, '\xef4982c966409c94290f45c72ab92c27b397f74e5be0bf6cf8c112afe5459a8f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 92, '2026-12-04T06:33:53.692716Z', 'ebd4ef8a132664cd', 'legal_read', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x01dbb2dd602a08a6c0457817cf2b34ed560dbb9745fdce58376950a7b18e1e8f62639cb5895c08642c44ca2f79384b96442b407dde4239910c729990764ff4d11a', 'fd2fcbc305dd99afa50a46974a64ca21', 200, 1, false, '\x0b9e53be1b220ec9', 24, '\xff68682695231e2389f91d3beb95db782b86107c58393b91b7126e779e5d584e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 94, '2026-12-04T06:33:53.697643Z', 'ebd4ef8a132664cd', 'legal_read', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x0190a9b1cc2cda2875aaadcb71bdf42d161446b7eee8733407a332577e51b8f825d9b42001c307ae0bf9ae23be1dc5aadea1e842b71914daa0fbc600c97789de13', 'd22a0c6358d2ca763a6e4b080dea83ad', 200, 1, false, '\x0b9e53be1b220ec9', 25, '\x940a6c60f59054db92a9a134f2552b99fb55aca855f1045a996f469b5c637211', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 96, '2026-12-04T06:33:53.702433Z', 'ebd4ef8a132664cd', 'legal_versions', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x01b2918d932fe38a0273ae377731502999accc1804f9abd1faa4fcbc44243077c54b246f3b83fb2bff77fc83b4eaebcd39ee20ac732269edb16d437baa76fa8c15', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 26, '\x7ec95d0e31a1c67a313d9c882499bc644b12bb8e6cacfb6ae3c337ee5b4b1917', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 98, '2026-12-04T06:33:53.705866Z', 'ebd4ef8a132664cd', 'legal_read', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x01892b09124eb79ebdedd129fe1073ded9efb51645f7797afa9fd18d916c118596937b9264f4d66cfe5fb6abd09b57354b0b3c7f4425f660526d4b98df955cbe0b', '19b0c2b1a38147d7861715a1d635bbd7', 200, 1, false, '\x0b9e53be1b220ec9', 27, '\x5867b19524f1c85ebd6c8e4d692c8348d8b646ecbadec668bf29ccbd13b5af98', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 100, '2026-12-04T06:33:53.710257Z', 'ebd4ef8a132664cd', 'legal_versions', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x01d1c49669f13cda7daedfa7f2a006d365932d899d379772c124ffa285b5b26b1b6a8f983b0e0e7d50bf9b49bd90fb8f23ef0d61a3609a3ebe746e6ead71996d3c', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 28, '\xe08cd15ddb7ff9af89e93d03fee53da2a597d155742a4f9cef257485feff9c06', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 102, '2026-12-04T06:33:53.713844Z', 'ebd4ef8a132664cd', 'legal_read', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x0126f651e985f22db0b6f0afd8b5197e800d9e4e3a8e4865322fe54a7e48ff3a8ce40ebee7e37d0856cd999a51cb6ade40b25101f719e4f85ca2085a3f4b1f8e55', 'f34fc4f0f884ba293aee7bea559eca93', 200, 1, false, '\x0b9e53be1b220ec9', 29, '\x5037362c4dc9c0efb4a914b6b02aa87e652e9a73a0e711904090fa4d82921035', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 104, '2026-12-04T06:33:53.71833Z', 'ebd4ef8a132664cd', 'legal_versions', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x018ee000084cfcd56c7dc81f199ca4691f268f626c58a4128c73a7a0e428fa6561e38d1189683f7575533b7796af95395659ab8757c1e9abdd91171e236e5000c0', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 30, '\xc552227c05ada1618752c86a72d19677864388bc2a3d65f837ffc47031b9b199', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 106, '2026-12-04T06:33:53.721914Z', 'ebd4ef8a132664cd', 'legal_read', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x019dd1797cfb85760631f92ce78ff52f2bb1c1930836794e0bb170a28995edb93a789d7c8ba10baf923228358b445123fd030fd2b76c0614510093b40d410de1ed', 'a7ca2a2f9e859bdbce2d9bfc38182faa', 200, 1, false, '\x0b9e53be1b220ec9', 31, '\xf129b706d7688bb6caaed03bde2cdf26cc2ba4062eb7db89db060a033c1c3611', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 108, '2026-12-04T06:33:53.726416Z', 'ebd4ef8a132664cd', 'legal_versions', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x01d8b504dfdc38ef239a3cc1c2f8be06344c4f34607b6a21c961b13cf8d1404cebf6020d5f555f65211b352258553b82861d09fd39e99810e73891dd5608a91c17', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 32, '\xaaf2cb5ab66ba65596d9a838a2f431936f645bff74dd0195e3f605d720c0cd1f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 110, '2026-12-04T06:33:53.73058Z', 'ebd4ef8a132664cd', 'legal_read', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x016557cf1d2681206a2132832da7a88a2dc22cc74d9387335558838e41e02259432d34279d452a381c1264c10c804301a5180b6c70aed028434d867eabd67dba9d', '5dd47d2be12a6e531c2eab4972745dd9', 200, 1, false, '\x0b9e53be1b220ec9', 33, '\x2bdc791c49ed733b760f7f4799fb0c048c1fefc11751552f3202c8e2bf4d0a63', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 112, '2026-12-04T06:33:53.735236Z', 'ebd4ef8a132664cd', 'legal_versions', '\x540371b865b2f707c55a946393b5538ad146d9dee0d5f40e548be6410342d11f', '\x018a1402be5bcd6a144fac0487e5fb0223ae75390b1f1f251c986ca34f7e341e4198de6c4414097e7f7daf214a2a4b84f48ed18d154f714fe52a23f61d47142128', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 34, '\x273d6aa4b1e235d1c6fa29a2bb4863f47860fc347534b4ae6fb5de6ea6c2631c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 114, '2026-12-04T06:33:53.738711Z', 'ebd4ef8a132664cd', 'legal_read', '\x540371b865b2f707c55a946393b5538ad146d9dee0d5f40e548be6410342d11f', '\x01f29b551760daabc7b41f7322dff38980c0f85492003063aac42c07560377e27607b462cdbdb6bb46b86da86478c88dcbef7da3ab6904b7742f3ded9c84c4416f', '3c872325ab4feac27c5cf17e9356f451', 200, 1, false, '\x0b9e53be1b220ec9', 35, '\x957896a372f423e7cecb0c18c932e656ecaebd40e0e3fa21d74d85bd50303fb6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 116, '2026-12-04T06:33:53.743231Z', 'ebd4ef8a132664cd', 'legal_versions', '\xd8443efa84be03caeb9886beec486e5f94a87993960d00a5c0aa38b2deb9134b', '\x01e9dc7a3eebb70a2e0dcc262f3c979a7c5103cb45f03d085fd206ed8512f59fcdb78be3bd973abe9266914195040700c148b74bc914a3421d64bf4bad4d5a042c', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 36, '\x14fd6c580cdeb342c2fdaa646f64001f69ca3b71e1441ed065a24062a92e9251', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 118, '2026-12-04T06:33:53.746645Z', 'ebd4ef8a132664cd', 'legal_read', '\xd8443efa84be03caeb9886beec486e5f94a87993960d00a5c0aa38b2deb9134b', '\x0131d0b0f6a3b275014c7ff216a0b4704e431908122c872b11da3f1dde2baa57b08483c0cce79119b57cf5e8749fab6d1018b203ab49e144454cde6b8abe564ff4', '2ea3f841cf0aaebc1473f0c3150d8d40', 200, 1, false, '\x0b9e53be1b220ec9', 37, '\xf6320bdb8021fc36b74abb5a95254dd9aab6c042a6bc54504015b7cea1b62d92', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 120, '2026-12-04T06:33:53.751354Z', 'ebd4ef8a132664cd', 'legal_versions', '\x3b602fc9df0b52951067c57e351f823cd222ad14ba265da579ab8fc3322387f3', '\x01d8151dc7af83af7760a1a541afbb6fc798f18376ab5815baa8ba13809b497f75df3ddba0ea18171cd3ecf6bce9d7c61537c0cf6dda019c9e8b8a5cfd7b1c5a2e', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 38, '\x4ed5001b5967152b1fc4a8f2dedc4e7ee43525f6313a9eb1685bc163877d5756', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 122, '2026-12-04T06:33:53.754726Z', 'ebd4ef8a132664cd', 'legal_read', '\x3b602fc9df0b52951067c57e351f823cd222ad14ba265da579ab8fc3322387f3', '\x012b738307d1a68b8e2198294ace83a337d60224879908243b5f60a761254ee3031fad8317b3c15e6a6916990e4e31a3c0d7ce110028e4ed671b15d9b745e13212', '80391da189a44590c86a7757b91e45eb', 200, 1, false, '\x0b9e53be1b220ec9', 39, '\x66b156646b292d8100d2219dd03ddc0813a1b7e978bfc6d5abda54895dd21030', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 124, '2026-12-04T06:33:53.759441Z', 'ebd4ef8a132664cd', 'legal_versions', '\xb3194e745f32c502f401982131067b711d6de1db2924769249edf7dc842192b4', '\x01ab634ef2748f02c16442db41f80e7ca03e387a140cdf8b8d37c14bcd4a975f353d29a5c0a2768628eb0854f7e2b2f15029dd818363528b8b73855876708e25ca', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 40, '\xd2b2b66b7c2a506dabc8e8a6200a686af2489f989276f6bdd7539b922e499b25', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 126, '2026-12-04T06:33:53.762852Z', 'ebd4ef8a132664cd', 'legal_read', '\xb3194e745f32c502f401982131067b711d6de1db2924769249edf7dc842192b4', '\x013e97e5c51ad1968911b49ddb3682e9b68c2ed158d8a7cc5d892ad926584e5b7c2cfa5174c8c75d52e2e6ee81b52292493391eb276831ab92bc6d2e0340ac4074', '8d53553e0c6a4f9faccc3b047a4c6bce', 200, 1, false, '\x0b9e53be1b220ec9', 41, '\xed80f10a70a3011a60f35caadd07cfa68337c734df1bd9ffba028e3590906c81', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 128, '2026-12-04T06:33:53.76734Z', '1fa44a46c819569d', 'legal_versions', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x018f088cc47a2df8cc56f109e49b8b823c357dcadd1d1ad37121eacf47454a5d2c429224554df8102968a7ed3baa639069090a0361e2463aef2a8b3b1546c6e177', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 21, '\x4f9a6d74cb4833e1ee2b3cce6dd534b9f5d1ea04c95a8475ca27a25617c68e72', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 130, '2026-12-04T06:33:53.770672Z', '1fa44a46c819569d', 'legal_read', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x01d7576a0a6e72cf1bb5cf7b9907868f3b93dc8cd4ab36befce66e2de1a3c6c84213f50c4b094336cafdb84796f5ab80f9e1fb227629d01ed41a082954a8cde8c3', 'b6e0061f29fbb4d227894517d9047a6d', 200, 1, false, '\x1b4bd0b05a8dbcb8', 22, '\x0fe941efd3bebd57ae54cd316e61b93fb30f8f33b241a5f42f11eaf2966c3f4a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 132, '2026-12-04T06:33:53.775194Z', '1fa44a46c819569d', 'legal_versions', '\x7f61751e28bbda94ce001955ade2bcfaee0ea69dc6ce4a8271ded0b9b47d3b58', '\x018742a787b4db88f73876d0aedc61614a57005572f23c4d83d7a3c01f365f36f676fb4f3f588d90ea5bc7457e8d0543b85559fade91c9bdc981426a93ab3965d7', NULL, 410, 1, false, '\x1b4bd0b05a8dbcb8', 23, '\xc2f02389888a1eed2b55cc3f49c1e89fb1554a3f5f861eb3e349e2726bc88ee2', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 134, '2026-12-04T06:33:53.778402Z', '1fa44a46c819569d', 'legal_versions', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x013ec6601f86a8262f6e1ab1dfe8573effc14348436113221618c173c115ea9a72c6e487fe4533dc9a9cee6e47134840aa38472638a76de2846bac9759352c4eaf', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 24, '\x3f1e3c800579140c055a23c7415f83362b216be40d867c9bd0cdf205b8e26083', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 136, '2026-12-04T06:33:53.781719Z', '1fa44a46c819569d', 'legal_read', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x010bf4a82d1385fcf60574cdab7fa209bb389a8b1319f8384144ea16d149bad9ec9cdc27334a6e60faf720cb5bd5387fd67222d07f2d757cc7cb21050f6675ca0c', '9fb908026fb1aa91e1839258665eea8b', 200, 1, false, '\x1b4bd0b05a8dbcb8', 25, '\xc42a9262c6f56891be809d36de9df93786285c5dc69421b8c33f01f867c7f6ec', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 138, '2026-12-04T06:33:53.786385Z', '1fa44a46c819569d', 'legal_versions', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x0191f26a1019a0400aa5bc5ff02cf4a63e86058e8c6e3aaa7a3fc313652b101cfdcac1b1da955fa608fd19d6fab9254d97f304713920dd296baf021cfa4ad32ef0', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 26, '\x272ea3382a0566a2c5b4628ab40c917de180e23cb7aef97cbc44f2dde46e8042', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 140, '2026-12-04T06:33:53.789591Z', '1fa44a46c819569d', 'legal_read', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x0162969bf60ce0c58befaf43ff669a87bd0b1d97ee62329b4df7182bc5569e7d5f5226c2fdc6d380551f942114732fdd930de4c4ed51b65bc6425dfe01ca9850eb', '235f3b3d6d3a077234481ee8e4f850e8', 200, 1, false, '\x1b4bd0b05a8dbcb8', 27, '\x6408d9781a302555020eb77d4327ced76fbcde9646656a8372922652d0a4bbb7', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 142, '2026-12-04T06:33:53.794009Z', '1fa44a46c819569d', 'legal_read', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x01fe0bc0a80cd36501afe91e15c3192e45a269ecbe19556ec2ab0f218a0469d6cf55d6eb8d3b6cb1025cc647d6767445a8c750b3b220ea12591bccc93f7d798933', 'c24f207dac1e77adf76cbf76c007c725', 200, 1, false, '\x1b4bd0b05a8dbcb8', 28, '\x8801e21ee004e7dce8bc2e1d6bede6d3444052893c1e69d9ac0613f30505171f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 144, '2026-12-04T06:33:53.798327Z', '1fa44a46c819569d', 'legal_versions', '\x9e64188a9852d44138d5a3b64be28c193a50ddf0c63303670031a5077290a189', '\x0145b044b67bd0a8064bf17531606ae22bacd92546b4271496e5c48a9f45ce063e4cbd62317549479452a091fe13c94c08c51b0cd30d82d3b388a6ce453e792dca', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 29, '\x2aca4e9c830a04fe86c975bcfa00b9b4b5ccbc6c26aa9ae629264296e803356f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 146, '2026-12-04T06:33:53.801637Z', '1fa44a46c819569d', 'legal_read', '\x9e64188a9852d44138d5a3b64be28c193a50ddf0c63303670031a5077290a189', '\x01b67b071fe8a19c1df602efaa65e33df94b25bb1b45ca811612c9491559c1e412e1b44da82687f6fd79e518c2ab6c6e525e682f1e4ffa42418180a4fd2560e58e', '2c051573f53db87ea9501e1256941ae7', 200, 1, false, '\x1b4bd0b05a8dbcb8', 30, '\xfcc1c48eb1e7122e184b37dd17c4dae73a38aeff39a4c40ff1eac75d162be491', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 148, '2026-12-04T06:33:53.806168Z', '1fa44a46c819569d', 'legal_versions', '\x2eb62ecb46727f6b4d392c9b15c360d31b074cd6a8aecd8362b98c3c350c8158', '\x01a0cd82185f2ee1047d343fa54ff5580cf4b8142333e760a3b93281355a874b825556299de025463718b93e25457f1d12651ffc6cab8074051dab845e431a6d8b', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 31, '\xa15bf523f3ebdfa34489542e819cd1a2b8bca168aedb8f77c7ec9a9c0cab273e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 150, '2026-12-04T06:33:53.809757Z', '1fa44a46c819569d', 'legal_read', '\x2eb62ecb46727f6b4d392c9b15c360d31b074cd6a8aecd8362b98c3c350c8158', '\x0116cad11502416756b943b58467332fee6765492a5d15f7c5cf266d4116093cea8c4d8526548a0a25ec61af22b2065d6eb56400a68bfec6916a69a6ca8852d916', 'f49fa4aa056148e60455e2275378feee', 200, 1, false, '\x1b4bd0b05a8dbcb8', 32, '\x0b55a69e0dfbdcd99f8aeca4f9b55a4cd43fceb6ed911b5e4631b9628c6ffecb', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 152, '2026-12-04T06:33:53.813999Z', '1fa44a46c819569d', 'legal_versions', '\x26f98279ac1fda05a79d0aa1778ae1d37a90212bed33fd4c714c4c27f1508f7f', '\x01b905bfed1eb6aff13e80291bdaeefb762e6fa6dfb8bd9ac06251eb773b8d52d9c102487f1005493ce85486c905cbc66aa120fc426ddc42df0c54ea7d79f22e49', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 33, '\xc978fef9a650d2edb8cc10605e8fb9da01eb666d5dfb0744b145c4ac0fd25c88', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 154, '2026-12-04T06:33:53.817423Z', '1fa44a46c819569d', 'legal_read', '\x26f98279ac1fda05a79d0aa1778ae1d37a90212bed33fd4c714c4c27f1508f7f', '\x01fd1978521b23a2698c0a9cfed900f29a0db334a6e477933d017c61e8c4fab6a3ba144125c994973892afb1c4229c5a5374c21cf91ecd25a66bc6a2777886390a', 'dc496e3e9a3d61fef4cf05f86564fbe8', 200, 1, false, '\x1b4bd0b05a8dbcb8', 34, '\xe6188aa15c5e6a8d4d55205465c426258297a363b5e81e4c21363566847422a5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 156, '2026-12-04T06:33:53.821727Z', '1fa44a46c819569d', 'legal_versions', '\x54be8debcdf917f50299e1d328fa7fc00557b1dcdf810317703844278874744c', '\x01a5789faff7968a5caf3c0fedc1630d4dc68249aa3f152b7b056e07c982134928967dc6945cf925309b69b8157b5eb6458698983ae040fff748c7ed7a2df3e6fc', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 35, '\x760eaea3596b993e242428aacfd0bd363bd23c8cb8c628142563b7c79276e760', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 158, '2026-12-04T06:33:53.825061Z', '1fa44a46c819569d', 'legal_read', '\x54be8debcdf917f50299e1d328fa7fc00557b1dcdf810317703844278874744c', '\x01aab89ee9deb694c2411a9af9548730646bf80c6d758f6a20fa103aa45b0e62942a484a0328057ce1d51224a1ab574014080b6c22ece46f0f64db648eddc22ac7', 'bbcc71345ed2c4dd28192bfacafc5e84', 200, 1, false, '\x1b4bd0b05a8dbcb8', 36, '\xbb78d9d76dac7f5b0992b481bd2768be5be74144c46c02826b1e7128c5d1a19f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 160, '2026-12-04T06:33:53.829464Z', '1fa44a46c819569d', 'legal_versions', '\x4a5a3c033f593cd2a8b8d1b6669f3f8fcd2c0a74db7fb958f758f6294f088e4f', '\x017f82cfb3a3f78b6b51a56149cd5dfd292d635f6354fcbe92e11f25b66c1c304978b956b7a0865e37dfbd4289352316e8df96e8f585f5d2b26ec258fe0e4396ab', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 37, '\xcb29a18e40d15585a1c95dc1861fbc68be85a7948422ba89555319de2f961bd3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 162, '2026-12-04T06:33:53.832759Z', '1fa44a46c819569d', 'legal_read', '\x4a5a3c033f593cd2a8b8d1b6669f3f8fcd2c0a74db7fb958f758f6294f088e4f', '\x014e1b4b5f12b306cd34b478fe38f5e66c72198a8c967dd82b09c7683559c4c08c645b70276be7f9e256bf0ba696d5ae9f4de13c0e5493ababb22b1248161d7b2c', 'd16dd7fd49ff14bf99a6ebe83ba051ca', 200, 1, false, '\x1b4bd0b05a8dbcb8', 38, '\x3105b2797a56579b68ec2ba4863c768a1541a4224b004397ee5292b68e3efaaf', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 164, '2026-12-04T06:33:53.836962Z', '1fa44a46c819569d', 'legal_versions', '\x68b23dae8f8e52396e33516298edd0b3f940cf282421c6151e39786fead7abe1', '\x017f31c6cecc34f22d307370b153aa6846bf17f336b05e7641a5bc2ff5053601b96be71297d4002f85a288e91f1c7fb81915c6c957520e290829c8aa2afbc8ef6f', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 39, '\x6df3dde563c37d0a99107a2e23442149028c8ac995359dd059bc37cb38d6aee6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 166, '2026-12-04T06:33:53.840451Z', '1fa44a46c819569d', 'legal_read', '\x68b23dae8f8e52396e33516298edd0b3f940cf282421c6151e39786fead7abe1', '\x0191ff56275952cf85a0f2dd3d6b1756dcd9c0065ae62a085b02dbee479715a4144830ba3d1f130b6e4cbca6dc3a64230f79f3601fde90d4fc373353eb499c5528', 'b2ae26027b98f7d602fbdaf10682a771', 200, 1, false, '\x1b4bd0b05a8dbcb8', 40, '\x95056786924ec527c6f78e15372dc6393c9862121f63906cda707c573b82f60e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 168, '2026-12-04T06:33:55.971557Z', 'ebd4ef8a132664cd', 'create', '\x112abc485ff7c796e6caccc85f2f43fdbe341bed64abe464abc39390c227f576', '\x01f4b5e912de50c0a4894e682a2fd7e70fd879546922afa16984ea85d13d513611d9eb5ab928f83151be1e02665cf53bb60a11e30c051a36b97aa50811dcac3a6f', 'b2947c75851655378df60523394f84e7', 201, 1, false, '\x0b9e53be1b220ec9', 42, '\x288405672e8ba964a3acba8ecc6224e8688371e5f6b8918682277937b1741eef', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 170, '2026-12-04T06:33:55.981071Z', 'ebd4ef8a132664cd', 'create', '\x33d824f8712a9c8ea66d5d54e5bee07d824714e0071ccf7560f53d8a405bf077', '\x01ca4e63178916b8219a475e6f993557086e4ed5243160c25f50cb78884ab839c1a0ca03f02e17e051399bb498c88fb82906d81dc33da734c191f7fc885e8bcdbb', '73833c1a98020b0e3bf1dc014d45268f', 201, 1, false, '\x0b9e53be1b220ec9', 43, '\x7689c7d320b4c2ceb811983d5ca139d0edb01ff33b22924a75487935d4862cf3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 172, '2026-12-04T06:33:55.989766Z', '1fa44a46c819569d', 'create', '\x080a2c11ab8172592b9495a7a51883f55d8097fcbe6bad812710f554ef80a4b7', '\x01047babddd0777491ad1bbfbd659c0f584f1c982cf63976b2f46d51e03c27453b95bb6c8c489555fc499661412f776793e3fedbc965a165f38c51bc46c16e9562', 'b089fd73ef50ed2b9476eb4fa390cd0f', 201, 1, false, '\x1b4bd0b05a8dbcb8', 41, '\x4e68a89f3142345544395ffb71f1c2f3b4936b0103f08d0cc8bbbce3edf93387', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 174, '2026-12-04T06:33:55.998087Z', '1fa44a46c819569d', 'create', '\x143110d3ef33817b485470620c03dd325d39c5b3513602802fbf3ec4c2d567d0', '\x01a3e9f4ec5de6829fbc39caf13ca1891aeb2f165319bc0143f88b611bc33a2ffb15f6dde39ecb16c5444e29bafa0943bbee35696975830915bc197df4080b72dd', 'f29fa78bcdc253861af434adbd6f7bf6', 201, 1, false, '\x1b4bd0b05a8dbcb8', 42, '\x9e013549e23200b776c302e2d760eb906011958498f7231a730570bdc71467c0', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 176, '2026-12-04T06:33:56.001868Z', 'ebd4ef8a132664cd', 'legal_versions', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x01aa9edf8ceabb9e6e69ce683d7ae6b0371b1f58f5ca440d79760df11679a988aed20ccaa23c4e75aab44e4557b9202011a99fa92f6ba59e5160aaa2f83725b3da', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 44, '\x88e86e2a01b973ceae209e6464f12a6d6a8daf0a2867af7e6e0811940fde3cd5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 178, '2026-12-04T06:33:56.005105Z', 'ebd4ef8a132664cd', 'legal_read', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x01e8bf07d3374b39acddf9f74d24f10b93b0c195c1c3d87b47924e18197bbcdc61456363de7518a1cd0ded6df3eba98fe3240b6fc0ceae793e1422389c51b39525', 'b9992a9082f98cece72ee715e9e0314d', 200, 1, false, '\x0b9e53be1b220ec9', 45, '\xfdd28712a2ddcdbf88404bf9e0008c3f7374f5e41954a6d28ab4d80658fcb4a1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 180, '2026-12-04T06:33:56.010478Z', 'ebd4ef8a132664cd', 'legal_read', '\xa519f38744a095bbbdea5dbe1a79e468d64c8edd17f7cebc83db1cfc95df5f34', '\x015f990a209b06a0c524e17a007b848aa69b83414de9a954449f86bdc96c89a5c356a3177738e4b965b3edd24708417a43310097b778779043d415246151f19adf', 'c02ee1c92e1f001e6c8b3a7d8a1efed5', 200, 1, false, '\x0b9e53be1b220ec9', 46, '\x493ca9833af074632c24e599f2b69c82866e4a84b867b9e8182cbcf229441989', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 182, '2026-12-04T06:33:56.014687Z', 'ebd4ef8a132664cd', 'legal_versions', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x015c82c155d4184da54f2f6f12c705cc34325829e370db7d2ac0e032911333ea0a1819f195e67b50a2cc547b50837083715141cdb0e84595e2a88c66a29c1233b1', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 47, '\x67a8a99e8bf238eb4f36209b4db8d77af529be68f53c508bcac9abfe57d6a924', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 184, '2026-12-04T06:33:56.017778Z', 'ebd4ef8a132664cd', 'legal_read', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x017870ad0601765358cb70199e34e313fb0986568873d5ca17f03f7934a466ebe99c9b024b61b9d70fa4346e5f0c08fdb767e07d91db28e703223c88e9d1740c1b', 'fd2fcbc305dd99afa50a46974a64ca21', 200, 1, false, '\x0b9e53be1b220ec9', 48, '\x9df92b2380db84c0e2fd50e582a73f70bfa9306a9416614b9f82eb79dd41ef23', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 186, '2026-12-04T06:33:56.021738Z', 'ebd4ef8a132664cd', 'legal_read', '\x68915920c93e23633f3f3342465516e342d6b1685217b36c4396e8a7e912e1ab', '\x01c3332cf54ccf5941ee019661c0296e74c56e1ffff06752badb377dd0d750ea39b03e543ff2e45697326c325804071c80dcd3c1d9552781ef8e9d1bdb101268c1', 'd22a0c6358d2ca763a6e4b080dea83ad', 200, 1, false, '\x0b9e53be1b220ec9', 49, '\x2d3b1525bde6e04e543aca4af5d286e3ded1ffdc450d3ad5b84092f291c96f10', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 188, '2026-12-04T06:33:56.025861Z', 'ebd4ef8a132664cd', 'legal_versions', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x01cb7267b18e11438412ecf5af51ad1b32308692fd917f096a83ef751aa9e40c1e4b5b4608496c3f03dbbebce440fc804ad2ce6bae47d37d7023837567a33c19a7', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 50, '\x145f54f9df6e90841d7deb385fe82e1f80b4b069aa43a44e6bfde30e8743ce95', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 190, '2026-12-04T06:33:56.028983Z', 'ebd4ef8a132664cd', 'legal_read', '\x30359e51647fccc51280e888875cc4bbdb0e336c58e8969b221df60a6c8aed11', '\x0161fee3640fc250f60fd3211bce8cf1f088a9299d1db955d6846ebf10a9ecd39de42f33e3cbfea077681f3908044c06202e39be94ce903697d1e4790dd2d94d26', '19b0c2b1a38147d7861715a1d635bbd7', 200, 1, false, '\x0b9e53be1b220ec9', 51, '\x74fa3b2370a407f6b782b7eff6b826033212a3465c7a713da3a97cc22c022642', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 192, '2026-12-04T06:33:56.033032Z', 'ebd4ef8a132664cd', 'legal_versions', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x016dfe02328da7bbbabb8eda69852793118aa2457c081fc3fba87bc1e12d8dfe06f818d59a9b6b1a33f18b576ad9ae6243f58017c20a65c123c19120721f14949c', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 52, '\xea6261e223567e552fc48dda82b8c704e65e0f2271a1ce807aa08235a5ffec0d', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 194, '2026-12-04T06:33:56.036077Z', 'ebd4ef8a132664cd', 'legal_read', '\xbf6f3e1e71322d8f895fd97a04280b9f81063e80d3a9660b571a5e4c6da7ce71', '\x0138304e3bc4b2df2f797f1e449502fa8c0b8c550649193ad3807580917dd9d52df445229c9965483c379d3b11aeb699d4c4b887a9fb8a7366400304e3573b1b90', 'f34fc4f0f884ba293aee7bea559eca93', 200, 1, false, '\x0b9e53be1b220ec9', 53, '\x45301a1009234f62b506a3e09bee9f4e897f604d9f0902d3197c17e9e0d8a31a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 196, '2026-12-04T06:33:56.040109Z', 'ebd4ef8a132664cd', 'legal_versions', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x01e434edb9254453d688dbc95744351c571cd434764bbdcb00d308dc573402c67c7e90b354ef8d6d6c78d3ec38b4f07e7337ca8f6841beb20e8e649b29d48a1cfa', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 54, '\x04e362439700a16964e65b01348dfbefe77bcdf4a471588b14c00574f229050c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 198, '2026-12-04T06:33:56.043138Z', 'ebd4ef8a132664cd', 'legal_read', '\xa7071177337d40732d9397f4f984a45a55409e584848c088f5f1499018dab069', '\x012c4030b1702f431354065de495b4112808f21e7c7c482fd8cbf1b2a6747583d078d1e9f92a214ecea7aa47f3c5669d7212a05124b6092e67c93123844e62c515', 'a7ca2a2f9e859bdbce2d9bfc38182faa', 200, 1, false, '\x0b9e53be1b220ec9', 55, '\x66eba953467d6442bd74b6f04db69e38b1e192a178bd616de8b13f720b0e7b9c', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 200, '2026-12-04T06:33:56.047338Z', 'ebd4ef8a132664cd', 'legal_versions', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x0196c4588cae5bf97e4554df6ce735777fedd94cd4b232d74e24f03ec15d5914b94eb80e0e9d3703476f2cbc71143ff5a4ce4d9012f2206b6d43deb7e5f83cc62c', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 56, '\xea239dcebe3679b5ab7345b57d4d7869e9d4b48d373c8cb388366ba4b7e6af21', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 202, '2026-12-04T06:33:56.050449Z', 'ebd4ef8a132664cd', 'legal_read', '\xf52ffe5731a59dd253b40cf40823cd8df50e01ab074db0adb3f457625f0bcc1c', '\x0172e831c3c7b0e6f9c819995f60e38aa148c838513435e688dafa19ce1d00944d68d540db79d34c9bd7fe7d44cee85b7181ee42a906230c8e577767f272072ace', '5dd47d2be12a6e531c2eab4972745dd9', 200, 1, false, '\x0b9e53be1b220ec9', 57, '\xaa959d6457197db10e73d6000d1d9eac12da7cbb679f2b464047ca0fe70563e5', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 204, '2026-12-04T06:33:56.054637Z', 'ebd4ef8a132664cd', 'legal_versions', '\x540371b865b2f707c55a946393b5538ad146d9dee0d5f40e548be6410342d11f', '\x01c00b1c8922592214920c0e81a2221d2782e98c57f7d03b4c733bc4bfef2e1ef325e351baa57612bd9523f4dfec74bdf87bf1267ee032bddfa681fa1fc1f08c4f', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 58, '\xf8fc416433d154f8967cae39ab27f93ebad48f2d77a836b3a210a2f57275d539', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 206, '2026-12-04T06:33:56.057711Z', 'ebd4ef8a132664cd', 'legal_read', '\x540371b865b2f707c55a946393b5538ad146d9dee0d5f40e548be6410342d11f', '\x0166a848a599548b6b1102eb1039f9a6a5c8cd0d04d6b291d25e268ea875a2eaf7d4c9b8712008a7bdc9f53b323fd2bdf7f5e2d8985b99753b67103c19697b1626', '3c872325ab4feac27c5cf17e9356f451', 200, 1, false, '\x0b9e53be1b220ec9', 59, '\xb3d3b26cfc2ca4e6cf0af174de5c8d35edc03313ae60fd3e211f84f1605af398', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 208, '2026-12-04T06:33:56.061806Z', 'ebd4ef8a132664cd', 'legal_versions', '\xd8443efa84be03caeb9886beec486e5f94a87993960d00a5c0aa38b2deb9134b', '\x01bb6c91990892cf7e036c9e25baef5d3c10b17c1b7375ab6a5b657c131fb9c49d9c513b929a4b5d3c83b8fa9876576748da9a99a699c1d2c3e6dbd26c2c2d12c5', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 60, '\xef023061b926ad5828cf637b7a7050d274915960e0370715919d5d79e22c0258', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 210, '2026-12-04T06:33:56.064983Z', 'ebd4ef8a132664cd', 'legal_read', '\xd8443efa84be03caeb9886beec486e5f94a87993960d00a5c0aa38b2deb9134b', '\x01a81e6b5cca99b13809ea298d911c59c4385d5a26316edfd572912712ebf38806021309c93dd82d0dceb755cce6a804589a16a6d4b25edd54147f0e759405aa43', '2ea3f841cf0aaebc1473f0c3150d8d40', 200, 1, false, '\x0b9e53be1b220ec9', 61, '\x5bf240599f7cf77c310972112ed5a1260f217af597e8377fe416b5a6d0310640', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 212, '2026-12-04T06:33:56.06905Z', 'ebd4ef8a132664cd', 'legal_versions', '\x3b602fc9df0b52951067c57e351f823cd222ad14ba265da579ab8fc3322387f3', '\x0146f5606ee53b73483de291dc42b59258a8ef72dbc8ebe57295a91f49668269dc021c5bb898feb1cd7a39365e0ffbcae2c6f4aae3c244e293029e5733dea13430', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 62, '\xe79f6c565010295f93d04e48772a69ef772d03aa81cf4710d7345f15d67d3334', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 214, '2026-12-04T06:33:56.072055Z', 'ebd4ef8a132664cd', 'legal_read', '\x3b602fc9df0b52951067c57e351f823cd222ad14ba265da579ab8fc3322387f3', '\x0165a2bccda7d7cc3c37e6a98e16b384d9307addff494580559af049f2f51cc1116e31f770f20427cb9c0f78c77e74065a06d2ebeb0e17622fcaccdb6ddd614d01', '80391da189a44590c86a7757b91e45eb', 200, 1, false, '\x0b9e53be1b220ec9', 63, '\x404de291e197ba15ac052c1d73a5ef3da1afa35eebb062bcd479c345a03943aa', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 216, '2026-12-04T06:33:56.076021Z', 'ebd4ef8a132664cd', 'legal_versions', '\xb3194e745f32c502f401982131067b711d6de1db2924769249edf7dc842192b4', '\x01ab6ead5562fef3e905d265c0495fa3bc897fbcfb08725479cd20a128c207dc9863dc57acb0f176204adc68aca875a857ff3afedc93feef0e3fa520db348e7df5', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 64, '\x009b9f5af168bd533055d22b77c3ca25f522540aef458b4fe4afb7de1c2ca638', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 218, '2026-12-04T06:33:56.079083Z', 'ebd4ef8a132664cd', 'legal_read', '\xb3194e745f32c502f401982131067b711d6de1db2924769249edf7dc842192b4', '\x0178e287c844f7c73ffc4018ee050fd602012f30a62cab5aa92be0a025cb7860a97705b0d4ec5fdbd639be5f909576df851e99a74dca2cf4db2d72a13b47ab87ab', '8d53553e0c6a4f9faccc3b047a4c6bce', 200, 1, false, '\x0b9e53be1b220ec9', 65, '\x83c462460c5e8a8193c09470a431da8f205297bd7ed5c7141652c94354149b9e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 220, '2026-12-04T06:33:56.08313Z', 'ebd4ef8a132664cd', 'legal_versions', '\x112abc485ff7c796e6caccc85f2f43fdbe341bed64abe464abc39390c227f576', '\x01ad274e80d6e48a734259b3245b4452f07520c4a96c37cfce41553d7c82cb170aa3753ef5ce3668b7f14671dd645bfa7ebd58ac45bf51b6ffaaf77e84345de73b', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 66, '\x2d38e459dd883327086d6b137a5edbea5c18eca4b01fd3ab957efa3ba7071b7a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 222, '2026-12-04T06:33:56.086338Z', 'ebd4ef8a132664cd', 'legal_read', '\x112abc485ff7c796e6caccc85f2f43fdbe341bed64abe464abc39390c227f576', '\x01709320c4fbb7ba8e7dc4f49f1426473766eb8495e98827eaee0b1451b81a45c2501d47563730a971eb95c05827e1580484e1babec882449e01498569eed3fc8b', 'b2947c75851655378df60523394f84e7', 200, 1, false, '\x0b9e53be1b220ec9', 67, '\xa26ba95c9622ebe636a3f7d0003e16959908f92e4de9bb524f45636dcc84eb27', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 224, '2026-12-04T06:33:56.090482Z', 'ebd4ef8a132664cd', 'legal_versions', '\x33d824f8712a9c8ea66d5d54e5bee07d824714e0071ccf7560f53d8a405bf077', '\x018255554807627aeccd10fa401efca00b89969231682d4dc631209df8d2fb427468658d886149950b001001a3ace0e6de1d1689db42dc505db2a04567ac18933a', NULL, 200, 1, false, '\x0b9e53be1b220ec9', 68, '\x6488757ad5373e624deb9462e2d30be4e390e5e96567e8ca633850b82ed89952', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 226, '2026-12-04T06:33:56.093561Z', 'ebd4ef8a132664cd', 'legal_read', '\x33d824f8712a9c8ea66d5d54e5bee07d824714e0071ccf7560f53d8a405bf077', '\x01e5fca533bb291b0bad11024125d0cf5c52243a56ac0c024713779e38a7aa08e5a07447fb2741c702867baafe52eb372e4a76ed832d5e101010848cdccb9112c3', '73833c1a98020b0e3bf1dc014d45268f', 200, 1, false, '\x0b9e53be1b220ec9', 69, '\xfbad5bf35d32e050d11de8de1d15d45c5708177fea510ed418747bb1984df148', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 228, '2026-12-04T06:33:56.097893Z', '1fa44a46c819569d', 'legal_versions', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x016b14940ad89e234c7f4b31fb754563d283f8c956bce67a99fb7aa97a7b4c4fb17522fd6221510c6a86a1b85989cf886b156e108a9b627fbda7d1d09ed9003d3a', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 43, '\xa8e5850d0a939af51788fabc51cefd6a1b4798a774b9e895a57c0f4015ef41e4', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 230, '2026-12-04T06:33:56.100948Z', '1fa44a46c819569d', 'legal_read', '\x334f427ebd10d2cdf6527a52e5f6c96aed08090e93aeacf8d7b3b51bce083163', '\x01a702d8abdd11fedba6fc8676513eeedb9bc3e16dea9428a6f9bb297c18365295091e5d04a39458f9addff68e21c55324c0a5de36403a8a04fb7addd56261a371', 'b6e0061f29fbb4d227894517d9047a6d', 200, 1, false, '\x1b4bd0b05a8dbcb8', 44, '\xcd446c1e6a787b264eae0ef6dc906dc90a1c79e975b3e18507a6570059ce340f', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 232, '2026-12-04T06:33:56.105847Z', '1fa44a46c819569d', 'legal_versions', '\x7f61751e28bbda94ce001955ade2bcfaee0ea69dc6ce4a8271ded0b9b47d3b58', '\x01d09fc54a4e22a9695ee7a68ae5771a3a4c1192152ad8d01398af1df1cd5d0ba85006e6d01af271831fab31740cd0ad02aa34c21e76f9d26612b64500d903c1dc', NULL, 410, 1, false, '\x1b4bd0b05a8dbcb8', 45, '\x9a039f043246a307b33f4d9d99bf7208b0a00f7048799c0e3d6ff73e581e6c11', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 234, '2026-12-04T06:33:56.108611Z', '1fa44a46c819569d', 'legal_versions', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x0162ffcf8893b8ee21e3a30234406a268aa17a185e129bbb8b1e7ba27a71ebf32736a2a60b6ba479ae98b9b2cd41c867961eb2201987d672192662afbfed84e375', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 46, '\x9a3df751edd03d247b83e38e82c7d8d0d594a60332331e0a9dae6979b9df38cc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 236, '2026-12-04T06:33:56.111637Z', '1fa44a46c819569d', 'legal_read', '\x51141c468ee6da5be5cea8130b68c7558e57db2020ecea0d28395633dcde1bd8', '\x01d564e8d03e02f9aa5b20be333b1f0cd4a2f9807b10a553a642d33373120e534f435d974c42e093ec11caae1583b20271bf349bb2d3468fe6537dceedb07b9593', '9fb908026fb1aa91e1839258665eea8b', 200, 1, false, '\x1b4bd0b05a8dbcb8', 47, '\x536e72c7ddf2636fa643697345a08bfbe4b8f4920c8d85aba2ba93601553e6fc', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 238, '2026-12-04T06:33:56.115904Z', '1fa44a46c819569d', 'legal_versions', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x01a6c6b8109049b594b70bdc564d26f3f9a3e6ebec43a41ce789e84032d85be5b69a6c29aa52d14a5e131944449440ec68e42f7425c22cfb9fd6f0a1d904b29c59', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 48, '\x9d7557a725be3b76efb0598d63a644acdc8147adf8a6c9b9ea20aabf82998bf1', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 240, '2026-12-04T06:33:56.118942Z', '1fa44a46c819569d', 'legal_read', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x01f3296fa2070505ed517932c2e2621f8a036d9e26d7418ebe67aae948a32447fb7775f02cd9a3323fa7b9e03e39a43a5cf290990abc122e7f830cad218cf8aba6', '235f3b3d6d3a077234481ee8e4f850e8', 200, 1, false, '\x1b4bd0b05a8dbcb8', 49, '\x8f833fa422053403cfdf7978571a45438f781a08df34ab9da68d2fdee65825c3', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 242, '2026-12-04T06:33:56.122905Z', '1fa44a46c819569d', 'legal_read', '\x4c75ba810e70022dea64ac90759a4ec661797f66e476cf7e135a88cb8a42f2d2', '\x01c54587bc9ec2881cc9ae22d93645b31dbd631443f131022f33728f021d0f64109481fb673ece98c92877c04876092bb04efa7ba843aa8c4a5991c6c9457d74b1', 'c24f207dac1e77adf76cbf76c007c725', 200, 1, false, '\x1b4bd0b05a8dbcb8', 50, '\xe13118e84fae5be973a2fdef7ebbc5429e808207235c62dc37dfe12cfd85210e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 244, '2026-12-04T06:33:56.126946Z', '1fa44a46c819569d', 'legal_versions', '\x9e64188a9852d44138d5a3b64be28c193a50ddf0c63303670031a5077290a189', '\x0113e6f049030354306cce51ef552352ca2843b19c19be04d7af46ae4e0cffab68910c3faa5bb290f243856d197fe00a6a4a1fc69e0cdf589f174fd71796a6b708', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 51, '\x7336827b77365e7f040f7952e5b6acee06d628f1b49562003461ce6762cc0661', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 246, '2026-12-04T06:33:56.130031Z', '1fa44a46c819569d', 'legal_read', '\x9e64188a9852d44138d5a3b64be28c193a50ddf0c63303670031a5077290a189', '\x0130b516801dc33a4dd219d49155dd7c11273c74fa1f259f51f966cfd0a51bfb80393b2b2736c439d7ad9f981e8f8547f954fd509fc923ae7cac52d4331c3e6bde', '2c051573f53db87ea9501e1256941ae7', 200, 1, false, '\x1b4bd0b05a8dbcb8', 52, '\xc1e6cf27cce25c887263510837f0c333f0cffeccbca815d0e3e7e10bc50dada6', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 248, '2026-12-04T06:33:56.133995Z', '1fa44a46c819569d', 'legal_versions', '\x2eb62ecb46727f6b4d392c9b15c360d31b074cd6a8aecd8362b98c3c350c8158', '\x0118d3be45260dc3c0a52f52249d2220c6373f10c86b80393662b21ac6f959e846f5227f913c4376696c0952a97ea9930f6f19572380105ca0b54297c5b5f91b7e', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 53, '\x0641d95962d3f5de83024d2f8023f083ff4eb9a4ac7ffcb43db944c834582786', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 250, '2026-12-04T06:33:56.137045Z', '1fa44a46c819569d', 'legal_read', '\x2eb62ecb46727f6b4d392c9b15c360d31b074cd6a8aecd8362b98c3c350c8158', '\x0195fb9f6b468f4ca9799c3ae22892734e730212e25e5d7993b00c9a3394f75cc9aeef2e4540f2658a6caa2a2e3c46925a0590d9dcd12c0c0b7f1afcf66f2d19f5', 'f49fa4aa056148e60455e2275378feee', 200, 1, false, '\x1b4bd0b05a8dbcb8', 54, '\x7777e7fd2c6e74d500babcfadb3f60671841d3b38415ef6906dadd2cb264b95a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 252, '2026-12-04T06:33:56.141087Z', '1fa44a46c819569d', 'legal_versions', '\x26f98279ac1fda05a79d0aa1778ae1d37a90212bed33fd4c714c4c27f1508f7f', '\x01e730ebe368771f243df0cdd5ffe7883404b0ed320c7df8f1b3ffd61875d0db605430b2157278652120824a66c721b0f2ce6ab00ca62e39c2328554ad6c25d87e', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 55, '\x1a68423576734108aa522236cfdc9b7df8293fb1b113681816ce0d159ebd646a', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 254, '2026-12-04T06:33:56.144177Z', '1fa44a46c819569d', 'legal_read', '\x26f98279ac1fda05a79d0aa1778ae1d37a90212bed33fd4c714c4c27f1508f7f', '\x01c262d6a95395f99a8eef30286a27ebdf13ab2a414458f12c58f759c412087691389ca0ec331752a83fca811a4e2f7379b655c071fba08b73e6100b622b39ee91', 'dc496e3e9a3d61fef4cf05f86564fbe8', 200, 1, false, '\x1b4bd0b05a8dbcb8', 56, '\x6aedf1e9e37cd20986688ca99e240ed236d343a8d0075b97f2b1a210d2fdc951', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 256, '2026-12-04T06:33:56.148192Z', '1fa44a46c819569d', 'legal_versions', '\x54be8debcdf917f50299e1d328fa7fc00557b1dcdf810317703844278874744c', '\x01bb134cfbe0c6959c79867914b616bb95d76cf5b96fb12545335a4e5d6695df18b3dee92a6005c3110eb9d5e8c80e90fb18bcd821a5cf53c757265657260efd5a', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 57, '\x493a41f18e00a581555bb5425e1f14e0d1810cccb1fae2f34afbac4ca20b1381', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 258, '2026-12-04T06:33:56.15116Z', '1fa44a46c819569d', 'legal_read', '\x54be8debcdf917f50299e1d328fa7fc00557b1dcdf810317703844278874744c', '\x01a649a1c6cd6ade35100071e131d0ec773ea73ecfcfc0ecb94d351d21fc6aa0b4bb05363cd9be7ccb8b1bf110906b12f96697ee6679a3fd73df4a0ce2c3ea75b2', 'bbcc71345ed2c4dd28192bfacafc5e84', 200, 1, false, '\x1b4bd0b05a8dbcb8', 58, '\xed5dcf47833aac0485f548819678981f2aba0f8114417805b61095217166f840', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 260, '2026-12-04T06:33:56.154988Z', '1fa44a46c819569d', 'legal_versions', '\x4a5a3c033f593cd2a8b8d1b6669f3f8fcd2c0a74db7fb958f758f6294f088e4f', '\x01a26d1a0c26dfdc148264bcfc45bfa21e039901bdacd3a10cdc51b3860eab96167e008e80c7614949c709894b6795a11130dc6971759eb1cbd5f61c22cb1241ac', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 59, '\x551586e82e90b7ac3b97775108e07fded04215a3889300e17647f9aa52756043', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 262, '2026-12-04T06:33:56.157929Z', '1fa44a46c819569d', 'legal_read', '\x4a5a3c033f593cd2a8b8d1b6669f3f8fcd2c0a74db7fb958f758f6294f088e4f', '\x0149996e985d78c849c0b6b2426d58c2abc09abd9dc0c42a143db7108d3f178b65e61a67bda4890eee65f2c88ee52eae7dcb4c32e06d67e6b78be6473a63966446', 'd16dd7fd49ff14bf99a6ebe83ba051ca', 200, 1, false, '\x1b4bd0b05a8dbcb8', 60, '\x998c2183acdab26129d49f45d4094bdbf49cbeb448ae7fda73a2b7493f105c53', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 264, '2026-12-04T06:33:56.161856Z', '1fa44a46c819569d', 'legal_versions', '\x68b23dae8f8e52396e33516298edd0b3f940cf282421c6151e39786fead7abe1', '\x015a2698a1b285683ded6f4e920f688f58b1bce333d0eecf4db88c689a62e5789526785dd8a4210dadebe160656ecbef31ba48557957da32956c189163e57ca33d', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 61, '\x8109d0182bdfab063c87e10abd1ed39a18f86f976851e169b7193432697c7598', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 266, '2026-12-04T06:33:56.164819Z', '1fa44a46c819569d', 'legal_read', '\x68b23dae8f8e52396e33516298edd0b3f940cf282421c6151e39786fead7abe1', '\x0174646ff0db10da3a1078817bd067f979e790d12f9f3ee1d5cea7e629a8a8665840c7f01231195b164f7c38e44eae5ce2cfbbb96dc60e42f66db943bcbec7a98b', 'b2ae26027b98f7d602fbdaf10682a771', 200, 1, false, '\x1b4bd0b05a8dbcb8', 62, '\xc657e1d414181dde9042085e520397ff0ad883bc3e7b0b1d0a93ecb49b01fa1e', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 268, '2026-12-04T06:33:56.168758Z', '1fa44a46c819569d', 'legal_versions', '\x080a2c11ab8172592b9495a7a51883f55d8097fcbe6bad812710f554ef80a4b7', '\x01565562a98c6c1ffb29a2a8dd2423d35afcf8a4164e0c03659a95c996de30807785881863eb8200a2962f25e45c0a60c34610288b94399e7e9159ffdd82560ac6', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 63, '\xe8488e1f6b193d8676fd820d2013d65dc8fb4046c559dfef33937d3a55291b72', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 270, '2026-12-04T06:33:56.171725Z', '1fa44a46c819569d', 'legal_read', '\x080a2c11ab8172592b9495a7a51883f55d8097fcbe6bad812710f554ef80a4b7', '\x01941f96b8519879217ed12fb0a93aca0141092cbb1c2d0048df085cc0e52168a168efad819a28a91ea27b9af7e06eae22ef6ccd3c7808a11a598e0aedaefe0cdf', 'b089fd73ef50ed2b9476eb4fa390cd0f', 200, 1, false, '\x1b4bd0b05a8dbcb8', 64, '\xf40ad50100562d29c3b3e7ea7d18d2a150236a288a05151dd185987b3a31bece', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 272, '2026-12-04T06:33:56.175858Z', '1fa44a46c819569d', 'legal_versions', '\x143110d3ef33817b485470620c03dd325d39c5b3513602802fbf3ec4c2d567d0', '\x01b65b912abf8dd48e1b1c4e1ec85693dd76715bcc3b9721541d8c9c7f217e57cdfc3f65f57417ff470736064b941c418c2ff3ded19a93f8d86abb1de1917153f1', NULL, 200, 1, false, '\x1b4bd0b05a8dbcb8', 65, '\x0f7db2f3e600cf53b4ca022689970a6fae4a76a41d625729702e6ce04e5bf873', NULL);
INSERT INTO vcon.audit OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 274, '2026-12-04T06:33:56.178783Z', '1fa44a46c819569d', 'legal_read', '\x143110d3ef33817b485470620c03dd325d39c5b3513602802fbf3ec4c2d567d0', '\x01937218b917778358dcc569fdf5319f6a84b6b0a7d8fe5f0b26a0ca2db6116693e2675ba2c9dee66220bd8ecfc2bdaddd27ae6d88f06ea2f22d53c23d8fa8dbf8', 'f29fa78bcdc253861af434adbd6f7bf6', 200, 1, false, '\x1b4bd0b05a8dbcb8', 66, '\x37246f99a07b403bacb42aca8fd4ec19bfdff57706fa3dd22da0739821ecd32d', NULL);


--
-- Data for Name: audit_chain; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_chain VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 0, 0);
INSERT INTO vcon.audit_chain VALUES ('\x1d21769521632a2046f6349d19c46edb', 0, 0);


--
-- Data for Name: audit_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_deployment; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: audit_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.audit_key VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x0b9e53be1b220ec9', 1, '\x0121e4251c2c824b1a465534cb207876b91fde773abc2107f02fab136a6602c0d60af2430c6c8fbf960cca879e0106a5ad5f7c01bb8d0b25538376e53c');
INSERT INTO vcon.audit_key VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x1b4bd0b05a8dbcb8', 1, '\x01ff9d2041c3a02a1189102ed5d38cf9573d5d57386bbce2038bb4ea384f8c434a5886c673c98a1073fe047885cf185cfa3cf3ea1723adc9106f193bc9');


--
-- Data for Name: audit_signing_key; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.key_use VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xfeb984b806ada51a', 128);
INSERT INTO vcon.key_use VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xd096e5f8b9d4313d', 128);


--
-- Data for Name: lease; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: manifest; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', 2, 1796366035750967000);
INSERT INTO vcon.manifest OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', 4, 1796366035870291000);


--
-- Data for Name: master_key_use; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.master_key_use VALUES ('\xa37be4399c01c2b3', 2, 1796366011986873000);


--
-- Data for Name: membership; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.membership VALUES ('\x3f982663be0b16bb1b266e0f5e4046d4', '\x57e8fdb30d1c54e63ca527767d52e615', '\x01a2cdfc3d1e62eae2d951bfa644274e028b3e72c432337bdc629d6b54824bd56ee082', 1796366027831626872);
INSERT INTO vcon.membership VALUES ('\x3ec56f67a3284075b4943b315c6e12f9', '\x1d21769521632a2046f6349d19c46edb', '\x010598ae69e396848fddc08143ed78b874c88668163a87378055a91ebe9c053c529eba9a', 1796366029360879699);


--
-- Data for Name: parquet_file; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.parquet_file VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x466548b6e4bbee22a787f5202589b205', '2026-12-04', 12, 12, 7401, 1796366035627512583, NULL);
INSERT INTO vcon.parquet_file VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xb40bfa1f75526631ff53a4d6a33af4fd', '2026-12-04', 10, 10, 6237, 1796366035767302566, NULL);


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

INSERT INTO vcon.registry_key VALUES (true, '\xe06b52e465d70fa8', NULL, NULL);


--
-- Data for Name: schema_version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.schema_version VALUES (1, '2026-12-04 06:33:30.092945+00');
INSERT INTO vcon.schema_version VALUES (2, '2026-12-04 06:33:30.126703+00');
INSERT INTO vcon.schema_version VALUES (3, '2026-12-04 06:33:30.132876+00');
INSERT INTO vcon.schema_version VALUES (4, '2026-12-04 06:33:30.133418+00');
INSERT INTO vcon.schema_version VALUES (5, '2026-12-04 06:33:30.136516+00');
INSERT INTO vcon.schema_version VALUES (6, '2026-12-04 06:33:30.139608+00');
INSERT INTO vcon.schema_version VALUES (7, '2026-12-04 06:33:30.14017+00');
INSERT INTO vcon.schema_version VALUES (8, '2026-12-04 06:33:30.14444+00');
INSERT INTO vcon.schema_version VALUES (9, '2026-12-04 06:33:30.146745+00');
INSERT INTO vcon.schema_version VALUES (10, '2026-12-04 06:33:30.147224+00');
INSERT INTO vcon.schema_version VALUES (11, '2026-12-04 06:33:30.148442+00');
INSERT INTO vcon.schema_version VALUES (12, '2026-12-04 06:33:30.152013+00');
INSERT INTO vcon.schema_version VALUES (13, '2026-12-04 06:33:30.158498+00');
INSERT INTO vcon.schema_version VALUES (14, '2026-12-04 06:33:30.160923+00');
INSERT INTO vcon.schema_version VALUES (15, '2026-12-04 06:33:30.163235+00');
INSERT INTO vcon.schema_version VALUES (16, '2026-12-04 06:33:30.168214+00');
INSERT INTO vcon.schema_version VALUES (17, '2026-12-04 06:33:30.169524+00');
INSERT INTO vcon.schema_version VALUES (18, '2026-12-04 06:33:30.174315+00');


--
-- Data for Name: server_checkpoint; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: session; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: storage_claim; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.storage_claim VALUES (true, '87aad2a5e1dc6ebb9b9122b31f2ffd6a');


--
-- Data for Name: tenant; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x01179f7da295ad5a4123b3e46ac5a236d8d16520accb8928cab4931cb2ebdc37', '\x0198c2c8dc185b200259d3354afccf29885d175728472f0fe5ba8269835777b4e0bd1740dd', NULL, NULL, 1796366012000751000, '\xfeb984b806ada51a', '\x01b44d22e3e06fdc3fe4c03bc976a487afdf240a9a7452d720f8b510c92677fc22489369c6ded6286036f16c46f3e091feef3ee4f7c5c6eb84d9d67f14', NULL, 1796366012000751000, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vcon.tenant VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xfffd4a67b8c689abc59d614886ecf3f2db63640aa86ab4b31a4ca01322ec6fc1', '\x017ae97287849c01e47d40805764fe1af7710272533664f492956a541ca9e5e9b472aeaaa0', '\x013afabd1ba0289b94d25f2570e70ce7e98d82f9249ddc5b47b84dc27e3437', NULL, 1796366017234568000, '\xd096e5f8b9d4313d', '\x0128b24dcf539a696b29db42bc2be4b8f6417f56b0ea5cebacc073da09684aac5b7134f11168b9f2e500972c3e00923ec242c8863876c2ee2888271e80', NULL, 1796366017234568000, NULL, NULL, NULL, NULL, NULL);


--
-- Data for Name: tenant_catalog; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_catalog VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x1f0c6358c09e1181');
INSERT INTO vcon.tenant_catalog VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x92bd91463c1f87ee');


--
-- Data for Name: tenant_limit; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_lock; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tenant_lock VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', false);
INSERT INTO vcon.tenant_lock VALUES ('\x1d21769521632a2046f6349d19c46edb', false);


--
-- Data for Name: tenant_setting; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tenant_usage; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--



--
-- Data for Name: tombstone; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.tombstone VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x07d20d09fc7e6843c4f161c42262714136786d715d3b1175da9820ea2bff08e6', '\x016097e3a864f69de8523fecbd557240e2cfab865645ead13abb44344edc91832c1220281910106b7c245a00ad', 1796366031545019000);


--
-- Data for Name: user_account; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.user_account VALUES ('\x3f982663be0b16bb1b266e0f5e4046d4', '\x01252c805ddc5d59f8fda368d5823210656ff37ee25c416e3069861984f96e2a9c9509761939494d7d12a8', NULL, NULL, 1796366024482304495, NULL);
INSERT INTO vcon.user_account VALUES ('\x3ec56f67a3284075b4943b315c6e12f9', '\x0124c539e4554d3139128899587341516645aa455a2fead38c592aee5b9c7e7b2a3d688f888569a56519116e', '\x4d66eb42c3468dfbdcfe9aee6e95baf939600333a71663c5c32a989ce15325ce', '\x01afb512799a00ff4501f9c746f9a09b446d1ad8206e7e94117df53758c9e0ea4186e2e7bfb21f2c11e7cdf8822bad926a97a96dbb513730d82a28316395f260', 1796366026187108600, NULL);


--
-- Data for Name: vcon; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xf075952ef851393c7cf0ccc2b05bb4bd487f2ab2e7698ae6309a9bd2db458659', '\x01159094211feadfd7b16c25661b36d12929ad88b6615f420f0fc7545a469ef8846c57e746b27272e0d077606c', '\x3c872325ab4feac27c5cf17e9356f451', NULL, 0, 1796366031372319000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x0f570e102a0334bd3be2eb9acd7623b26e501280f9cbea114a4eaae33113bb6f', '\x019f1e48381cda7c86363e5573a90d46ef2e531f7d6328d61a1cdca1dcf3177627e63a82893504d2a372526120', '\x2ea3f841cf0aaebc1473f0c3150d8d40', NULL, 0, 1796366031380707000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x95483dfa865c9456757e7edb69be5f3024ebc982c6616c057623e1e64d9350eb', '\x014bdc10399133b982b10349efdc885edc6f536142b32d02433c4956e197bdb07c8503ff70c9b175a54e6090e2', '\x80391da189a44590c86a7757b91e45eb', NULL, 0, 1796366031389605000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xa4a6520cc04f63d4a10396b7115378ededefd8b265722bc28fc0b8c11fd3bf80', '\x01788255a9fe0b866a74e57cd06b5708f3e82cbc7dd83c8cdefba3d75c252f9c9674ced48945f4ac259015f4b7', '\x8d53553e0c6a4f9faccc3b047a4c6bce', NULL, 0, 1796366031398906000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x37abc2e1503bc0d8c61b95ac3a9c1a5185f5845b67695b3c84fc599050949ec3', '\x01db0309bfdb4c58709b3228c641160a4c1c920a01c3c5d9b1ab88e1cafdf43c19f09c8e3e1c1199c1d05e0b1f', '\xc02ee1c92e1f001e6c8b3a7d8a1efed5', NULL, 0, 1796366031311453000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x6fc855d8979bb5363f480189942224cd952a3f2d5803371d14b00802257026dd', '\x01c428d4cce6c5056df04e0846b217a36be5881fb0d335d67591a135604f74cfd9f7f1fd9a4d9204ef48a1733a', '\xd22a0c6358d2ca763a6e4b080dea83ad', NULL, 0, 1796366031323084000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xe87202f56e95f028b6a38ae51e8badf5598008e45c50d4dabba724740ac3a7bd', '\x01450da21fa2622cdd565ac0b23018d08b4f57428ce438ced91cb15f88b30ab1a85d99c7093e7f833e41eed483', NULL, 1796366031424556265, 0, 1796366031332752000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xa2329457ed3a19dcedfa2a46cc8263eb0af78ac5d425e6ab127465bb97bea93a', '\x01073f4e1638a2a1cbb24d35ac52d67863d606a63f0c92181b79c0b08986d776a082cb7a979e3f71e2517ee9ca', NULL, 1796366031431269906, 0, 1796366031341324000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xe9b1082586292a7ecfb68939c9b57f68ea69bacafd9be1d70852b47c5118610c', '\x01b1492e7e46b5d3ec1187f8620d95adf911c991a44342ef91b6cfaf45e7c1a84e2748170f4f506c9d433dc59a', NULL, 1796366031440433829, 1, 1796366031352590000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x73407d95fe02adf00097544800bcf82060851ef446232573297a4f271697543f', '\x015d008d63586ca65ba6694b251a05fdbba130331d5e068a7c3ba60b3700c9b3007662c7911a237b5bee88cf1a', '\x5dd47d2be12a6e531c2eab4972745dd9', NULL, 1, 1796366031363285000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xe012cf29fa59120f142229e3b75ad028c18b2ac84c1dd717eedbe89439bceceb', '\x01062863a8c78bf2f1026abf859d1a2919e38d7f6a3d0c97b0d5de98e86407900162901fd34f21159062fb964a', '\x2c051573f53db87ea9501e1256941ae7', NULL, 0, 1796366031488685000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x6a983d0f0935be969b4fe12aae20824ccfd45867efa735d3a8dd05e6b7438772', '\x01588951523b02889a99250c2fcc785a9973259a82913b41e1aae1866134ba4d4192595e510630e6320b56d5ce', '\xf49fa4aa056148e60455e2275378feee', NULL, 0, 1796366031496916000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x7c07af57d706027666f308c3c3c6724f61f4ba5240da6f1967783207204ce6d3', '\x0129be3040a4addae53485bfcc787b0eee263cfb73bb34c62849f5b9321ec36f92566da748a55764594ec14e9a', '\xdc496e3e9a3d61fef4cf05f86564fbe8', NULL, 0, 1796366031504980000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x5bbf77e334a4755c09934f6e7d2489534309e5185442614097ca385d8c9d4b72', '\x01de16623b2ad556a57445b39723284e537d9ed705c12871c4446b5c59ae92bfbd408de49a29b969fa11d022ae', '\xbbcc71345ed2c4dd28192bfacafc5e84', NULL, 0, 1796366031513102000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xdd5a90007b31985b950c277209de0f0b16c64caea58209f376770a77bf98b148', '\x0164387f4b9cf0a6638568fbb3301283549b1348a998ebed1e6582690214f353cf2d4fb9e3f27554fbf633e7aa', '\xd16dd7fd49ff14bf99a6ebe83ba051ca', NULL, 0, 1796366031521215000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x5e508e2f9d88579d45fee1601b1a7f213377a8905b990b05870c42699c98489b', '\x01ed78c1d4fcdcf64d19321c4b7f3a7b7a7ef3960138a3fcce61c3f1faa200efc6bb094f7aad66f4ea802335aa', '\xb2ae26027b98f7d602fbdaf10682a771', NULL, 0, 1796366031529453000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xd73907f4ec3a76ca50dbd94c3f58cb276941f607d3dd153370d1d1a1dd1cfa1e', '\x01f32fc0ac89fb823610c231a3ce5f9bd1239f47a19b150c8c3c7cb3884c38ec03f351db24a065eaefcfdd0cdc', '\xb6e0061f29fbb4d227894517d9047a6d', NULL, 0, 1796366031454185000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x9393a214339a835cc383682ec0f732b1e3c70d08fd924f1e7966fc9528064aad', '\x015448e13844d394c13dae552478ec767c0bb05d411b33fd4108139efcd0073712aaab65fa5fd5d777de82c499', NULL, 1796366031567105805, 1, 1796366031471812000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xe9fd27b9ea4e1925a9edc2087b435acd7c75bf74a7a1eab229cbf13a791a495c', '\x0147270e8a0958f71ea4878fd1dfbbcc6dac5bfe2e03da75bdf349448de68c3109987d8de6c61fdc64b911b25b', '\xc24f207dac1e77adf76cbf76c007c725', NULL, 1, 1796366031480337000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x55be061867aa4752775efc45f93ab39f7b9542f5e08547e1a7d301b92a5c16bf', '\x01c62e10b6dbb10673bfe4c48f232c5ad82cd3111c1db98bbde883eb5c544d9b19e7133ab331ba0760e2f6158b', '\xb2947c75851655378df60523394f84e7', NULL, 0, 1796366035971557000);
INSERT INTO vcon.vcon VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xf3daf047bce6c20a419eea33a543045236960f127dfc796ed3e147bbeb04881b', '\x014381ae70e96f882362c268c5d45c12a102891cef7aea824c4c241422ed5793495370714807d01f8329ee2341', '\x73833c1a98020b0e3bf1dc014d45268f', NULL, 0, 1796366035981071000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x6efd9bf6dc40adb3b06a30bc0e097175ede1ac2ef142ab39f6d59a6de4fc5935', '\x0196f82ec3852364e531f8d92af24c37d4189da3fcdc170da1c49da354b82aad1dec4203d69ef36d477bb2a9a4', '\xb089fd73ef50ed2b9476eb4fa390cd0f', NULL, 0, 1796366035989766000);
INSERT INTO vcon.vcon VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xabc8ac1b1c8635123cea6cceb44b7fbf49021ed796b4cb19510d12313c93530a', '\x01e00895edf39ba75c20f8d22530340c52da2c0d331fff376ae5d863cddc5b6886022b3ad97bffc1c20ef13d56', '\xf29fa78bcdc253861af434adbd6f7bf6', NULL, 0, 1796366035998087000);


--
-- Data for Name: version; Type: TABLE DATA; Schema: vcon; Owner: vcon_owner
--

INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x9fb908026fb1aa91e1839258665eea8b', '\x9393a214339a835cc383682ec0f732b1e3c70d08fd924f1e7966fc9528064aad', '\x017675ed512991168754d44a07f28a6b274d0fd3870cbdaf5ed1598b11a6d9cb7ef7192003', '\x01407b3c14853e605b18e1526cc7a31118c442a1b3c394b82c9a43d5ff7d', '\x01a4dd9cb6d61a728be3aa00ac5569b821637d56d989db83c118bfab4af2ba36cfcaac4e7f', 1796366031471812000, 1796366031567105805, '\xd096e5f8b9d4313d', '\x010b0509e559d70fc1209a8b08293cc9782c3af89020dd4b531eb5034dafc7830a398ece610ac9209302a5282fcca814ee964fa7898594770b5a65c94e', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 0, 30);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x235f3b3d6d3a077234481ee8e4f850e8', '\xe9fd27b9ea4e1925a9edc2087b435acd7c75bf74a7a1eab229cbf13a791a495c', '\x01c711fbaad9bf79ae70200404e28394a2a310f930d7e46be713cf8dce660423649eee550b', '\x017ef66c2a5e9e93cf4b8ae392f3fa39a67a42642c13e096167695e6ca7c', '\x016c91802108be2ca264c9e28971c7b3e26789384cbfa478ebd68244dd273b5bed82a65179', 1796366031480337000, 1796366031580456000, '\xd096e5f8b9d4313d', '\x015a37441237b065c3327097b17f9186bec0b13869ab5a2809f371f6abe71f6b468dbbdf11afd3ca8ef5b632479489489e6967b3f603e7fc04f2d787f1', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 1, 32);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\x2c051573f53db87ea9501e1256941ae7', '\xe012cf29fa59120f142229e3b75ad028c18b2ac84c1dd717eedbe89439bceceb', '\x019a62e3ddeaf08e8725e376897723cd52fdaf7dccc77f2046d7c78adac380f1241ed422be', '\x01a48a9fdfe537c0819a59117b16b468ef70c2efc1a96af1e7f175014b23', '\x01a1883d9fc89d1d239178a2bf8df495c641dd4ff5e8e67ba28be5734f60070c3757c42856', 1796366031488685000, NULL, '\xd096e5f8b9d4313d', '\x01eed1353bd9bb18e5808ff1925b0e4c47580d6ba87dcc24cde94918c08897fe471aedcf05cd8fe88925aa3a1b4720c08686a515ca16a14dfe516010ac', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 2, 34);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xf49fa4aa056148e60455e2275378feee', '\x6a983d0f0935be969b4fe12aae20824ccfd45867efa735d3a8dd05e6b7438772', '\x01c3d63f0a374080d2ae27b38d9de0a454287642e31bf7304a5834dc9803ac5e3f68c418c6', '\x01ad0313b57eb419431ad66ee8893907ca42ada9e3627c9f5c160ba2d192', '\x0153a27654cbee5c0bc389204ccee4800763ada0f93a649f680de201f62d3d5cb2075f49db', 1796366031496916000, NULL, '\xd096e5f8b9d4313d', '\x016b45337a6be1bdb1f30ab44915bb6dd820c09b691d2fda324703983a37893c58051e6a81c071b3f3b6e88da6beb1168ec3265bfab175ff3998511060', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 3, 36);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xdc496e3e9a3d61fef4cf05f86564fbe8', '\x7c07af57d706027666f308c3c3c6724f61f4ba5240da6f1967783207204ce6d3', '\x010509bd4ca4af3b145df08087e9f2b7146357f2ff0f454be1535eddb5dbb125ec7cdf0502', '\x01874ede2836262770acf8d8ef01fc9a23eaf204fc28b3e181d5ff033da2', '\x014df248ed68cab45dc33d7ee81e74c97bb189527f3b5f952c7ce833f1b44dffe5f54ff8c0', 1796366031504980000, NULL, '\xd096e5f8b9d4313d', '\x01fa96856a6a0f368b70ab45bb46e26430adb98679635a2c150f724388c9f7a33445acedcb91f5424fffea2ddf6713c7d86c24b0dc9d6bb1f7c4697f36', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 4, 38);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xfd2fcbc305dd99afa50a46974a64ca21', '\x6fc855d8979bb5363f480189942224cd952a3f2d5803371d14b00802257026dd', '\x01113341efbc8815f622e9f95eea35610ed84d38e7e893c6d148cf89dcfab6b6e04f477ae4', '\x012e3b1de980e5ce42fa1d1f5c697cdd81249cc901157677d512ed653212', '\x01f43d7fd473d6b441efd24786a1cbc1f84f27a7c4058e98166327ad92181af9eb8ac4f54b', 1796366031323084000, 1796366031418883000, '\xfeb984b806ada51a', '\x01f0642c45788733dd349e96a010f677d2c2a3ba499fc466c14a8510247d6264801e2031cfeb8a94ac154ea58049782a74bc3c44b912bef68f5cbc51b5', '\x466548b6e4bbee22a787f5202589b205', 0, 1, 4);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xb9992a9082f98cece72ee715e9e0314d', '\x37abc2e1503bc0d8c61b95ac3a9c1a5185f5845b67695b3c84fc599050949ec3', '\x01aa58ff96a86dedec778a35b454ecd9ab4bb6c186164ade330f47ead5373f5de1c8cffd15', '\x01580bd0ea79aba02497a5bce84cc5cb34fa82796ba022d889bc73cfe55c', '\x0175d70688c2045b02fd0a7d67760cd38706b5073ca4a32caf07405613113eddb83d93bbc0', 1796366031311453000, 1796366031408919000, '\xfeb984b806ada51a', '\x015a38ca0ead4dae861a7e0180d90f75f5acf800e88b77e057e4c25bf05ba867294a16977562e2b7868751f2c3b83eb1e1682618fb25012ecac0cab183', '\x466548b6e4bbee22a787f5202589b205', 0, 0, 2);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x19b0c2b1a38147d7861715a1d635bbd7', '\xe87202f56e95f028b6a38ae51e8badf5598008e45c50d4dabba724740ac3a7bd', '\x01c31165f375e0a17c08e25388210170a72545c321bf70a2abe3df10ae5ec854204b5248e1', '\x01eb97492f15c75b519fbfa994b74898e2e48378d40e50ec5837a2ec5533', '\x010d655b6b1ecc52ebd409d033561be4ba4ba883a8ae17e5bc3b83919690709de770e7a46d', 1796366031332752000, 1796366031424556265, '\xfeb984b806ada51a', '\x01918e34b23d6e79e6a41953d6bd0f26e3220b123cff42ee157d35e1098403e35b9a0f385fa641e8a0cc295b9f0f820ad5927569568f018f1d01071162', '\x466548b6e4bbee22a787f5202589b205', 0, 2, 6);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xf34fc4f0f884ba293aee7bea559eca93', '\xa2329457ed3a19dcedfa2a46cc8263eb0af78ac5d425e6ab127465bb97bea93a', '\x01a546309c6b898603f177744eb71cbe3b1017ed04c0dedebad950273389958494f1f4fc96', '\x0156091ad3e5b3255446bed14cebee55ec154bba471d01d2e91de6e2a13e', '\x01b9b2d6d17f1682a57b8da8759119ff8c7e0a60e62d9bafec356c3dfaa8b5045d8f0d7e2a', 1796366031341324000, 1796366031431269906, '\xfeb984b806ada51a', '\x014851db40a72d0c6e8111d6aa46f360d0c9186ed109461dea500557a4f823211f651a0e75e91e57500109ae3c0c63d62143ca0703338e33480bf09b74', '\x466548b6e4bbee22a787f5202589b205', 0, 3, 8);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xbbcc71345ed2c4dd28192bfacafc5e84', '\x5bbf77e334a4755c09934f6e7d2489534309e5185442614097ca385d8c9d4b72', '\x0197bb548871c49c32b656d282f5300f18b4339df3f4228d2d7f57eaae15530d75e13fbbc3', '\x0175aab0b742e27df08f33661cb1362003ea2edf79045fabeb1ee202212f', '\x01f77b59b84c8bed9fe53a6a85948c96054e4b64bc8d2419c4aa75ed2748913b44b4756994', 1796366031513102000, NULL, '\xd096e5f8b9d4313d', '\x01ef9c05a3b61f978830a2a68791a8ed28fddd0df5b0603d2ca0026334d0f22a9c60a640c4f7a2540d9e39dfb997f625c29b5532d25bbc3113b531a653', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 5, 40);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xd16dd7fd49ff14bf99a6ebe83ba051ca', '\xdd5a90007b31985b950c277209de0f0b16c64caea58209f376770a77bf98b148', '\x01eaddf2872c8ef4532b4588da897d84eba2011753c1a1051c8f149fda1e09f493d8b33269', '\x01f7698b6e085145a316694b0a7c62879e7505925df36a3d50687c947416', '\x01931fc44eec48fe7880d2a1d597cb8a94e1b4f48f5f67977bb747a1f5f468859945e438c3', 1796366031521215000, NULL, '\xd096e5f8b9d4313d', '\x01df1b3cd5e82aa6a0b2b9b18cdceeb16eb86b1853022dacd1641b1754c083ee4f69105f89767bf79ab42d5f355fe1f110d56a4e0ff9343804a6fe2a2f', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 6, 42);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xb2ae26027b98f7d602fbdaf10682a771', '\x5e508e2f9d88579d45fee1601b1a7f213377a8905b990b05870c42699c98489b', '\x01f24bd622e1a866ed713924f3a220c8c885dd058b6d1b1a90ff7e4e372829aba7fd524c26', '\x011ee3f87f04f47687a56cdaca14896d922eae89a8740f5a6bd352f1aa4e', '\x0170d4f3a75fe6595928e48cf3ad7793cb4aaea0188e1bbf44341c0b8332db75913b01c7c4', 1796366031529453000, NULL, '\xd096e5f8b9d4313d', '\x01578a20d0d679ba545a8927ab8507cfd88f26048b48e91b48d776358da7c7955eb0d7287ca16f5b83f9d4b489040cb83f24e28efa08da33b7df3fc51d', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 7, 44);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xb6e0061f29fbb4d227894517d9047a6d', '\xd73907f4ec3a76ca50dbd94c3f58cb276941f607d3dd153370d1d1a1dd1cfa1e', '\x018e51f63c54463129622eacb4075a0d4dcef7b7073c4eaa5bb7f98a380c5993aa799c40c9', '\x01f7d750bdc264c5a91b7804e3eb1621b472a144a377c7047d7a3e130613', '\x01b9ecdfad192f6796f0911373f680563295249ccba0279cbc4613b16a91ab4941dd246b22', 1796366031538075000, NULL, '\xd096e5f8b9d4313d', '\x0145165f18ffa1d030f62286881db073ce28c958cf7a110f8311c3c0da67bd579db1b056bd8b1683b0ed1999883dedc8d4287d9e50c82d8e9cec192f27', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 8, 46);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xc24f207dac1e77adf76cbf76c007c725', '\xe9fd27b9ea4e1925a9edc2087b435acd7c75bf74a7a1eab229cbf13a791a495c', '\x011809d93869fdfbf33fbd6f64bbcfc62c34c8dcb1f5ea8d3bda9f1ad25557a642904bf2e6', '\x01bfb5fff648175b26c3947f8dbb87ce2dc639c4a3a9bd3a6cf2b832abae', '\x019596b71c6f4b96c73669f8ae6bf7c6b4f21fbfccd85ef424ab5248fc7c3c748955722276', 1796366031580456000, NULL, '\xd096e5f8b9d4313d', '\x01cff527406e4f756506388309635225e13f3902fc82565ed8b3eef07a8660d1f1fdeb0c0329c676acb383c87ec498912b1d6ac9b38ecb119aa2bbffe7', '\xb40bfa1f75526631ff53a4d6a33af4fd', 0, 9, 48);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xa7ca2a2f9e859bdbce2d9bfc38182faa', '\xe9b1082586292a7ecfb68939c9b57f68ea69bacafd9be1d70852b47c5118610c', '\x0113d071cc1081218a6d7d38813d498b8840d0e1e1e69a60f203fa3a01e3427ac4f847fd09', '\x019ce4769ffcd5833bad6225f6f5bbd9fcb7c60043ae22045e56805390d5', '\x019630f718c1de43005b2bb8eac51ed5254719ba72a17c790a72c2931848a0930a7111323d', 1796366031352590000, 1796366031440433829, '\xfeb984b806ada51a', '\x01b58091a366c142db735bb378587dfc7a83316298334f9c500d6c482ebd7e9ef7784963216054755c359c7ac59a9a2a9759ea483cc003005fa1ed2c7e', '\x466548b6e4bbee22a787f5202589b205', 0, 4, 10);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x5dd47d2be12a6e531c2eab4972745dd9', '\x73407d95fe02adf00097544800bcf82060851ef446232573297a4f271697543f', '\x01049e593250a4651cb1e2d9b0f3c4bb6172022fe16753a665478e888f500981ebf1d55691', '\x017c366ca49298897be7ec86e30a348e4bab8a695a125377003160b611ad', '\x0144328d78bfcab355823e1b104b46172340ea2ccbd3de749fab882fb4f15dfb13007a2c8e', 1796366031363285000, NULL, '\xfeb984b806ada51a', '\x014133ebe78c51ca5d2bbefdd8ff9d75b8e8427ef0b778c508b38dab73d8a66cf520ec1078e3a64fffe48d9fef210f3e672cd305933b0f4c452cbd4b2b', '\x466548b6e4bbee22a787f5202589b205', 0, 5, 12);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x3c872325ab4feac27c5cf17e9356f451', '\xf075952ef851393c7cf0ccc2b05bb4bd487f2ab2e7698ae6309a9bd2db458659', '\x014bb862ed8f8a766f6d2b41bfd02ed19725e2b96aa91b3f0c140755b417cdb85d6f4eca7e', '\x0121d05078ad5ae5e8929932c10c37ade08116fa1c15888c3d1cda23f65f', '\x01a7dc05be4576be46a92f9bc5e688e22d5272e3b320628940527e1ec01fdcb08a2f983d92', 1796366031372319000, NULL, '\xfeb984b806ada51a', '\x01e32303095427bc4647ef38815ed99e261c7b4ab05a7cbf1da0111daf9796b6342a09689116c634c2d0afa0a2f59633f8e595e0ca7f6a4f62bfde36ad', '\x466548b6e4bbee22a787f5202589b205', 0, 6, 14);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x2ea3f841cf0aaebc1473f0c3150d8d40', '\x0f570e102a0334bd3be2eb9acd7623b26e501280f9cbea114a4eaae33113bb6f', '\x0123558e2c8220c4872846b4d3bf0837e52bfe794c6e5fe5fbf998c7e0c2c271ff2e908c74', '\x01c5176e86d3f468409c19fd11c8682d97dc26080bbc04fe4b74d91474bf', '\x01bac535771c5310b71f33e490b53643ba078194c9ef768e4ad71760f5cd8c68e313e000b3', 1796366031380707000, NULL, '\xfeb984b806ada51a', '\x01de2d9fe07989f24566ba3314e0682bb005f02533969be7eeabff4d4f343f7659fa54d608c21f5e7049043dfcc6b5d3ef95685411a0f96991429f8c8c', '\x466548b6e4bbee22a787f5202589b205', 0, 7, 16);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x80391da189a44590c86a7757b91e45eb', '\x95483dfa865c9456757e7edb69be5f3024ebc982c6616c057623e1e64d9350eb', '\x0191e0a2214772f7575fb0d5c23687e94df4ff72aa49c48601176c4f4d2e42911c66315987', '\x01e6481f0b76d842bd6bd7cc476f966c456d20d8f9e877f1cbf9dd318fe0', '\x01b1fd1570295500525d2152d7ec95d23845163c41afbbb44417e6e4fe7fb67c3b5c43c6af', 1796366031389605000, NULL, '\xfeb984b806ada51a', '\x0139de6a49712d2c52bb28be16afbad8c0a347ee48dcbbd14d609498ad4df6ccd96ba8c347b879219bae44bf2907af4bfea59f32f8e228e7a040b0c772', '\x466548b6e4bbee22a787f5202589b205', 0, 8, 18);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x8d53553e0c6a4f9faccc3b047a4c6bce', '\xa4a6520cc04f63d4a10396b7115378ededefd8b265722bc28fc0b8c11fd3bf80', '\x01416149abc37751415ef29c305cdcf52b74095a39399cec70e656afea36337fc3958c4cf6', '\x01dae38ef5f72457523e0ec40ad7405ff22b2a89f78f561631ef120d8f79', '\x01f3b4f29eeaa7dcfba321eb529e431a55a1229bdbc601c72cebd706e9f3382d41f3dc45bc', 1796366031398906000, NULL, '\xfeb984b806ada51a', '\x0165b3435c410e18d337732d35ff2aea490d7c57fdf1fabbc3e1bc23d7bdfac1efa1ee4d03ec5c381e37c5a248b7254c719612573c96af1eb761196f13', '\x466548b6e4bbee22a787f5202589b205', 0, 9, 20);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xc02ee1c92e1f001e6c8b3a7d8a1efed5', '\x37abc2e1503bc0d8c61b95ac3a9c1a5185f5845b67695b3c84fc599050949ec3', '\x01a75dd1d05999e679a7ce23a0377a42a4c262e47b74abf4c9331bbfe3b110f02d0bcdb1ea', '\x01a47bc88d4be13c9a4c2971811914451c0ea29ec455083051f13d604ca4', '\x017d1e47f66fcadb04c407d68d32ea434036d685482a134e9776aaec2c18efedf777838293', 1796366031408919000, NULL, '\xfeb984b806ada51a', '\x0125b4bc8201d313315e358c30ec976e32e04e9d7bc2006cf4b0760b7500f763a52292bd6db2c159421ba13f676978730d6af9a092ff191a4bb310762b', '\x466548b6e4bbee22a787f5202589b205', 0, 10, 22);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xd22a0c6358d2ca763a6e4b080dea83ad', '\x6fc855d8979bb5363f480189942224cd952a3f2d5803371d14b00802257026dd', '\x018ec8f12a968c4ba66aa3d2d31414d42184099f6aa0eb67586d1dd0a1b86073a726c9f4a7', '\x014a77f5a6a0c698f6d3a1176fffbdc41e4565f707e8c8b1a53aae5cc461', '\x0190e4bf792ac744bb87de06fe2b1ee4e1937901a3534ea1716472c2b7cbb4c6d1d00f1d5b', 1796366031418883000, NULL, '\xfeb984b806ada51a', '\x01060e09238f0f4f609c064ef23010d94f7366dcb9b83cba007bda98f6ff1cb823e11f3b6e5f7212b99991996f451c9e91fa4056b9c7c26aa7bff9d875', '\x466548b6e4bbee22a787f5202589b205', 0, 11, 24);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\xb2947c75851655378df60523394f84e7', '\x55be061867aa4752775efc45f93ab39f7b9542f5e08547e1a7d301b92a5c16bf', '\x0187e1d8e8636b512518734380f3dabb7dbda5a70d3367e4fa7cc372904792b26c5a08592d', '\x016599638f101e9cf9e52725beeed5c25be9fdc7b1cfa711b477a6dff47b', '\x014a9d56fe91f4f856a60eb391404d964d44e444574c975539dd79dcf45c0de35481b21a01', 1796366035971557000, NULL, '\xfeb984b806ada51a', '\x01c9654fe4ee73b96a741e12f3e95abf8822fc7e567743c142c795dbf14dc9e47a0ce7b1c47db2bbc9ea35c7e4aa8b12adb84aa2b720a96072935753cd', NULL, NULL, NULL, 50);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x57e8fdb30d1c54e63ca527767d52e615', '\x73833c1a98020b0e3bf1dc014d45268f', '\xf3daf047bce6c20a419eea33a543045236960f127dfc796ed3e147bbeb04881b', '\x016fd414f505d78e8b33ab0e6e0d81c40f747bfb27b778f37f345e99c8a44f265d62fda227', '\x01cf57b3ece475fa87a0d54017289db71d9e13ed8b189e80af7733f63d36', '\x01c1eebad6c7a8966df12f4c5443ad3c25b43f6d86fb296f9f9ad817cfb79722da82daab2f', 1796366035981071000, NULL, '\xfeb984b806ada51a', '\x018ed6300548062de492a72ec9d71a52b15f34a4e344b0757f51161ebc4f7704aa0ea4e35f815b607dcfb7ea012e0bf064aebf9451876f09a36fd3fd44', NULL, NULL, NULL, 52);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xb089fd73ef50ed2b9476eb4fa390cd0f', '\x6efd9bf6dc40adb3b06a30bc0e097175ede1ac2ef142ab39f6d59a6de4fc5935', '\x016b6d18382ed33e6db7a547337b99f055d2978c62f714c7315570f1e372b91abb29d08c8e', '\x0196a90b715416e662853a810fafe433d1e5ac4e768c3d900f7d919d3d78', '\x0156bc421ab577b3c402b4716e66f6bc0c2a1f0136419a153bb314fed31a0c2a278f23c063', 1796366035989766000, NULL, '\xd096e5f8b9d4313d', '\x0130de52bcecec185f124c2de9d6714900838f3d6f5fe2407197a4273bb3b6c92eda03fe610d4e1272122e905629a8ff2e55730949b87af8eb28f02aef', NULL, NULL, NULL, 54);
INSERT INTO vcon.version OVERRIDING SYSTEM VALUE VALUES ('\x1d21769521632a2046f6349d19c46edb', '\xf29fa78bcdc253861af434adbd6f7bf6', '\xabc8ac1b1c8635123cea6cceb44b7fbf49021ed796b4cb19510d12313c93530a', '\x01106031713c44077ac18c7fca142d0464f6e34b8499dc9ba3f0255325e4a97474d54bb85d', '\x01ab018f5d82c68af84aa15db302b026bd9694594d57e3e2198f3c57ee35', '\x011d24cda7e31cc99ea214ea81124ac3e752be167eb39e369502c2c4e86e80a33d275317a9', 1796366035998087000, NULL, '\xd096e5f8b9d4313d', '\x01825c5d2e41c74a58ccd5448b5d979e11b50df960c8805dc68582e5f6e613b29b0759fe3d79698f0d59874e46a516a792abcf4e0c6d9f4686947c307a', NULL, NULL, NULL, 56);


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


