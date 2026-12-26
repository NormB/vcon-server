// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The vcon-server command: parses the command line and runs the
//! subcommand from the vcon_server library.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use vcon_server::cli_files::{self, Chosen};
use vcon_server::commands::{self, Log, Owner, Place};
use vcon_server::tenants::KeyLife;
use vcon_server::{command_line, config, envelope, runtime, serve};

/// A vCon server: stores IETF vCons, encrypted at rest.
#[derive(Parser)]
#[command(name = "vcon-server", version)]
struct Cli {
    /// The server configuration file, before or after the subcommand. Every
    /// command but mcp, tui, cert create, jwk and audit verify --log reads it;
    /// mcp and tui read a client file, named with --client.
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Starts the server.
    #[command(after_help = vcon_server::recording_law::HELP)]
    Serve,
    /// Stops the server that holds this configuration's data directory, and
    /// only it: sends it SIGTERM and waits until it has exited, up to 10
    /// minutes. Another vcon-server on the host, with another data directory
    /// or in a container, is never signalled.
    Stop,
    /// Makes the certificate the server needs, for a first try or a private
    /// network.
    #[command(subcommand)]
    Cert(CertCommand),
    /// Prints the public keys of PEM files as one JWK Set, the form of the
    /// file that signatures.trusted_keys names. Each file holds one public
    /// key, certificate or private key: RSA, EC on P-256 or P-384, Ed25519
    /// or ML-DSA (AKP). Nothing private is printed, and a certificate's
    /// names, dates and issuer are not checked. Reads no configuration file.
    Jwk {
        /// The PEM files, each with one key.
        #[arg(value_name = "FILE", required = true)]
        files: Vec<PathBuf>,
        /// The key's kid, when the signer writes one of its own into its
        /// signatures; for one file. Otherwise it is the thumbprint of the
        /// key (RFC 7638).
        #[arg(long, value_name = "KID")]
        kid: Option<String>,
    },
    /// Makes, lists, changes and removes tenants.
    #[command(subcommand)]
    Tenant(TenantCommand),
    /// Makes, lists and revokes keys.
    #[command(subcommand)]
    Key(KeyCommand),
    /// Makes, lists and deactivates users. Runs on the host only.
    #[command(subcommand)]
    User(UserCommand),
    /// Grants and revokes a user's roles in a tenant or as an operator. Runs on
    /// the host only.
    #[command(subcommand)]
    Membership(MembershipCommand),
    /// Reads the audit logs.
    #[command(subcommand)]
    Audit(AuditCommand),
    /// Rotates keys. Runs only while no server does.
    #[command(subcommand)]
    Rekey(RekeyCommand),
    /// Speaks MCP on stdin and stdout for an AI agent, forwarding each
    /// request to a running server with the one key its client file names.
    Mcp(ClientArg),
    /// Shows a running server's vCons in the terminal, read over its HTTP
    /// API with the one key its client file names. In every build but one
    /// made without the default features.
    Tui(ClientArg),
    /// Opens every stored version and reports damage, leftover files,
    /// versions past due and work waiting for key rotation; exits 1 when
    /// anything needs attention. Runs only while no server does.
    Check {
        /// Check this restored data directory in place of the
        /// configuration's: the root key comes from the configuration, and
        /// everything else from the directory, objects included, so no
        /// live bucket or database stands in for the backup.
        #[arg(long, value_name = "DIR")]
        restored: Option<PathBuf>,
    },
    /// Reads every stored vCon again under this release's rules: reports
    /// each one that breaks the rules of its version, and each 0.4.0 one
    /// that `convert` would rewrite. Exits 1 when any is found. Runs only
    /// while no server does.
    Recheck {
        /// Only this tenant's vCons.
        #[arg(long)]
        tenant: Option<String>,
        /// Store the 0.5.0 rewrite of each unsigned 0.4.0 vCon as its new
        /// version, the old one kept; recorded in the audit log. A signed
        /// or an encrypted vCon is never rewritten.
        #[arg(long)]
        apply: bool,
    },
    /// Backs up the data directory while the server runs: sealed to its
    /// recipients in one file or stream when backup.recipients or --seal-to
    /// names them, else as a plain copy in a new directory.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Backup(BackupArgs),
    /// Opens a sealed backup with a private seal key, checks all of it, and
    /// writes the data directory to a new directory only when every check
    /// passed. Reads no configuration and needs no server and no master
    /// key.
    Restore(RestoreArgs),
    /// Writes a copy of a tenant's data in another format, beside a running
    /// server.
    #[command(subcommand)]
    Export(ExportCommand),
    /// Moves the data to the storage the configuration names.
    #[command(subcommand)]
    Storage(StorageCommand),
    /// Moves the catalogs between the data directory and PostgreSQL.
    #[command(subcommand)]
    Catalog(CatalogCommand),
    /// Brings the catalogs the configuration names up to this build's
    /// schema: those in the data directory, or the PostgreSQL catalog, as a
    /// role that may act as vcon_owner. Runs only while no server does.
    /// `check` migrates nothing.
    Migrate,
    /// Reads several servers as one fleet, with an `inventory` key for each,
    /// named in a hosts file. In builds with the cargo feature fleet, as the
    /// release binaries are.
    #[command(subcommand)]
    Fleet(FleetCommand),
    /// Prints the 0.5.0 syntax of the unsigned 0.4.0 vCon in a file, as
    /// Appendix A.1 of the vCon core draft -05 describes. Reads the file
    /// only and changes nothing stored; a signed or an encrypted vCon is
    /// refused.
    Convert {
        /// The file that holds the vCon, as JSON or gzipped.
        file: PathBuf,
    },
}

// The client file `mcp` and `tui` read. A plain comment: a doc comment here
// would be their help's description.
#[derive(Args)]
struct ClientArg {
    /// The client file: the server's URL, the key file and the CA.
    #[arg(long, value_name = "FILE")]
    client: Option<PathBuf>,
}

#[derive(Subcommand)]
enum CertCommand {
    /// Makes a certificate, cert.pem, its key, key.pem (mode 0600), and the
    /// certificate authority that signed it, ca.pem, and prints when they
    /// expire. Each file holds two: a classical one, and a post-quantum one
    /// (ML-DSA-65, FIPS 204) that the server gives to a client that checks
    /// it. The server takes the first two (tls.cert, tls.key), and a
    /// client the third (ca in a client file, curl --cacert). The
    /// authority's key is written nowhere. A file that is there already is
    /// never overwritten. Reads no configuration file.
    Create {
        /// A DNS name or an IP address clients reach the server by, with no
        /// scheme and no port. Repeat it for each.
        #[arg(long = "name", value_name = "NAME", required = true)]
        names: Vec<String>,
        /// The directory to write the three files in. It must exist.
        #[arg(long, value_name = "DIR")]
        dir: PathBuf,
        /// The days until the certificate expires, from 1 to 825.
        #[arg(
            long,
            value_name = "DAYS",
            default_value_t = commands::cert::DAYS,
            value_parser = clap::value_parser!(u16).range(1..=i64::from(commands::cert::DAYS_MAX))
        )]
        days: u16,
        /// Which certificates to make. A client without ML-DSA cannot
        /// connect to a server that has only one with it.
        #[arg(
            long,
            value_name = "ALGORITHM",
            value_enum,
            default_value_t = commands::cert::Algorithm::Both
        )]
        algorithm: commands::cert::Algorithm,
    },
}

#[derive(Subcommand)]
enum FleetCommand {
    /// Reads `GET /admin/inventory` from every server the hosts file names,
    /// at most 64 at once and 10 seconds and 1 MiB each, and reports them:
    /// the servers that share one archive, and what needs attention (keys
    /// and certificates expiring, catalogs not at their server's schema,
    /// purges awaiting a key rotation, releases that differ). Exits 1 when a
    /// server did not answer or anything was found. Reads no server
    /// configuration file.
    Inventory {
        /// The hosts file: a [[server]] table for each server, with its
        /// name, its operator listener's url, its key_file and its ca.
        #[arg(long, value_name = "FILE")]
        hosts: PathBuf,
        /// Print one JSON document rather than lines of text.
        #[arg(long)]
        json: bool,
        /// Let a server's name resolve to a loopback address, as on one
        /// test host; refused otherwise.
        #[arg(long)]
        allow_loopback: bool,
        /// Report a listener certificate that expires within this many
        /// days.
        #[arg(long, value_name = "DAYS", default_value_t = 30)]
        tls_days: u32,
        /// Report purges that have awaited a tenant key's rotation longer
        /// than this many days.
        #[arg(long, value_name = "DAYS", default_value_t = 30)]
        purge_days: u32,
    },
}

#[derive(Subcommand)]
enum StorageCommand {
    /// Moves every tenant's sealed objects from the data directory to the
    /// bucket the configuration's [storage] table names: each is written,
    /// read back and compared before its file is removed. Runs only while
    /// no server does; run it again to finish a run that stopped.
    MoveObjects,
}

#[derive(Subcommand)]
enum CatalogCommand {
    /// Copies the registry and every tenant's catalog between the data
    /// directory and the PostgreSQL database the configuration names,
    /// compares every row and every kept version's bytes, and only then
    /// gives the copy the bucket prefix's claim. Run it under the
    /// configuration with catalog.backend = "postgres", while no server
    /// runs; run it again to finish a move that stopped after its copy was
    /// compared.
    Move {
        /// Where the catalogs go: postgres (from the data directory) or
        /// local (from the database).
        #[arg(long, value_name = "BACKEND")]
        to: String,
        /// Runs the move's refusals only, and writes nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum ExportCommand {
    /// Writes a tenant's kept versions as Parquet files, one directory per
    /// store date, and a manifest naming them: each version's sealed body
    /// byte for byte, and the clear columns of the tenant's metadata level.
    Parquet {
        /// The tenant's id.
        #[arg(long)]
        tenant: String,
        /// A directory, or s3://bucket/prefix.
        #[arg(long)]
        to: String,
        /// Only versions stored at or after this RFC 3339 time.
        #[arg(long)]
        since: Option<String>,
        /// Only versions stored before this RFC 3339 time.
        #[arg(long)]
        until: Option<String>,
        /// Leaves the columns subject and parties out, which hold names and
        /// numbers in clear at the metadata level full.
        #[arg(long)]
        omit_names: bool,
    },
}

/// How a backup is sealed.
#[derive(Args)]
struct SealingArgs {
    /// A custodian's public seal key; repeat it for each. In place of
    /// backup.recipients.
    #[arg(long, value_name = "FILE")]
    seal_to: Vec<PathBuf>,
    /// Seal to one recipient only: if its private key is lost, so is the
    /// backup.
    #[arg(long)]
    single_recipient: bool,
    /// The server's private signing key, in place of backup.signing_key.
    #[arg(long, value_name = "FILE")]
    signing_key: Option<PathBuf>,
    /// Write the receipt here: keep it away from the server and the
    /// backups, to tell an older backup from the newest.
    #[arg(long, value_name = "FILE")]
    receipt: Option<PathBuf>,
}

impl From<SealingArgs> for commands::sealing::Sealing {
    fn from(args: SealingArgs) -> commands::sealing::Sealing {
        commands::sealing::Sealing {
            seal_to: args.seal_to,
            single_recipient: args.single_recipient,
            signing_key: args.signing_key,
            receipt: args.receipt,
        }
    }
}

#[derive(Args)]
struct BackupArgs {
    /// Sealed: a new file, a directory that gets one, or `-` for standard
    /// output. Plain: the new directory to write.
    #[arg(required = true)]
    target: Option<PathBuf>,
    #[command(flatten)]
    sealing: SealingArgs,
    /// Write a plain copy although recipients are configured. Refused with
    /// backup.require_sealed.
    #[arg(long, conflicts_with_all = ["seal_to", "receipt"])]
    plain: bool,
    #[command(subcommand)]
    command: Option<BackupCommand>,
}

#[derive(Subcommand)]
enum BackupCommand {
    /// Makes a key pair for sealed backups in two new files, on a machine of
    /// the custodian's own: the private key, and `<out>.pub`. Reads no
    /// configuration. Losing the private key loses every backup sealed to
    /// it alone.
    Keygen {
        /// The private key's file; it must not exist.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        /// Make the server's signing key, not a custodian's seal key.
        #[arg(long, conflicts_with_all = ["passphrase_file", "no_passphrase"])]
        signing: bool,
        /// Protect the key with the passphrase in this file, not with one
        /// made and shown once at the terminal.
        #[arg(long, value_name = "FILE")]
        passphrase_file: Option<PathBuf>,
        /// Protect the key with no passphrase.
        #[arg(long, conflicts_with = "passphrase_file")]
        no_passphrase: bool,
    },
    /// Checks a sealed backup without a private key: signed by a known
    /// server, whole and unchanged. Reads no configuration.
    Verify {
        /// The backup, or `-` for standard input.
        backup: PathBuf,
        /// A public signing key to trust; repeat it for each.
        #[arg(long, value_name = "FILE", required = true)]
        signer: Vec<PathBuf>,
        /// Refuse a backup that is not shown to be as new as this receipt's.
        #[arg(long, value_name = "RECEIPT")]
        newest: Option<PathBuf>,
        /// Refuse a backup that is not sealed to exactly the keys with
        /// these ids; repeat it for each.
        #[arg(long, value_name = "ID")]
        recipient: Vec<String>,
    },
    /// Seals files that other programs made, such as a dump of the catalog
    /// database, without looking into them.
    Seal {
        /// A new file, a directory that gets one, or `-` for standard
        /// output.
        target: PathBuf,
        /// Files and directories to seal, or `-` for standard input.
        #[arg(required_unless_present = "program", conflicts_with = "program")]
        source: Vec<PathBuf>,
        /// The name of what standard input or the program gives.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        #[command(flatten)]
        sealing: SealingArgs,
        /// Seal what this program writes, once it has ended without a
        /// failure.
        #[arg(last = true, requires = "name")]
        program: Vec<String>,
    },
}

#[derive(Args)]
struct RestoreArgs {
    /// The backup, or `-` for standard input.
    backup: PathBuf,
    /// The new directory; it must not exist.
    #[arg(required_unless_present = "rehearse", conflicts_with = "rehearse")]
    dir: Option<PathBuf>,
    /// The private seal key.
    #[arg(long, value_name = "FILE")]
    key: PathBuf,
    /// The file that holds the key's passphrase; without it, a passphrase
    /// is asked for at the terminal.
    #[arg(long, value_name = "FILE")]
    passphrase_file: Option<PathBuf>,
    /// A public signing key to trust; repeat it for each.
    #[arg(long, value_name = "FILE", required_unless_present = "unknown_signer")]
    signer: Vec<PathBuf>,
    /// Refuse a backup that is not shown to be as new as this receipt's.
    #[arg(long, value_name = "RECEIPT", conflicts_with = "unknown_signer")]
    newest: Option<PathBuf>,
    /// Open and check all of it, and write nothing.
    #[arg(long)]
    rehearse: bool,
    /// Take a backup without checking who signed it, when the signer's
    /// public key is lost. Its origin is then not proven, and the command
    /// exits 1 after writing the directory.
    #[arg(long, conflicts_with = "signer")]
    unknown_signer: bool,
    /// Write what can be read of a damaged backup. The directory is not
    /// whole, and the command exits 1.
    #[arg(long, conflicts_with_all = ["rehearse", "newest"])]
    salvage: bool,
}

#[derive(Subcommand)]
enum RekeyCommand {
    /// Rotates a tenant's key: every data key is rewrapped and the tenant's
    /// catalog re-encrypted under a new tenant key. A run that stops is
    /// finished by running it again.
    Tenant {
        /// The tenant's id.
        id: String,
    },
    /// Rotates the master key: every tenant key is rewrapped under the new
    /// one, in a copy of server.sqlite that replaces it only once complete.
    Master {
        /// The file holding the new 32-byte master key. Needed unless
        /// --to-backend names a key backend.
        #[arg(long, required_unless_present = "to_backend")]
        new_master: Option<PathBuf>,
        /// Moves the registry root to this key backend: `file`, a master
        /// key file, with --new-master; or `vault-transit` or
        /// `openbao-transit`, with the backend's table in the configuration.
        #[arg(long, value_name = "BACKEND")]
        to_backend: Option<String>,
        /// Go on although sealed backups open only with the old root key:
        /// they are listed first.
        #[arg(long)]
        acknowledge_backups: bool,
    },
}

#[derive(Subcommand)]
enum TenantCommand {
    /// Makes a tenant and prints its id. Runs only while no server does.
    Create {
        /// The tenant's name: 1 to 128 characters.
        name: String,
        /// Its retention period, such as 7y, 18m or 90d; the server
        /// default if left out.
        #[arg(long)]
        retention: Option<String>,
    },
    /// Lists the tenants.
    List,
    /// Sets a tenant's retention period.
    SetRetention {
        /// The tenant's id.
        id: String,
        /// A period such as 7y, 18m or 90d, or `default` for the server's.
        retention: String,
    },
    /// Sets which clear columns a tenant's Parquet files carry.
    SetMetadata {
        /// The tenant's id.
        id: String,
        /// none (the default), counts, or full, which holds personal data.
        metadata: String,
    },
    /// Sets a tenant's own request rates and storage quota, or with no
    /// flag prints them and its usage. A running server takes a change
    /// within 10 seconds.
    Limits {
        /// The tenant's id.
        id: String,
        /// Requests a second for all the tenant's keys and sessions: a
        /// number, none for no limit, or default for the server's.
        #[arg(long, value_name = "VALUE")]
        rate: Option<String>,
        /// The burst of --rate: a number, or default.
        #[arg(long, value_name = "VALUE")]
        rate_burst: Option<String>,
        /// Requests a second for each key of the tenant: a number, none or
        /// default.
        #[arg(long, value_name = "VALUE")]
        key_rate: Option<String>,
        /// The burst of --key-rate: a number, or default.
        #[arg(long, value_name = "VALUE")]
        key_burst: Option<String>,
        /// The bytes the tenant may keep: a number, none or default.
        #[arg(long, value_name = "VALUE")]
        bytes: Option<String>,
        /// The vCons the tenant may keep: a number, none or default.
        #[arg(long, value_name = "VALUE")]
        vcons: Option<String>,
    },
    /// Counts a tenant's storage again from its rows and keeps the count,
    /// for a counter `check` reports as differing from the rows.
    Recount {
        /// The tenant's id.
        id: String,
    },
    /// Sets the roles a membership in a tenant may be given: its role cap.
    SetRoleCap {
        /// The tenant's id.
        id: String,
        /// A role the cap allows: reader, producer, records, legal, auditor
        /// or tenant-admin. Repeat it for each role.
        #[arg(long = "role", required_unless_present = "all", conflicts_with = "all")]
        roles: Vec<String>,
        /// Removes the cap, so every tenant role is allowed.
        #[arg(long)]
        all: bool,
    },
    /// Prints a tenant's role cap.
    RoleCap {
        /// The tenant's id.
        id: String,
    },
    /// Removes a tenant. Runs only while no server does.
    Remove {
        /// The tenant's id.
        id: String,
        /// Remove its vCons too.
        #[arg(long)]
        force: bool,
        /// Remove its vCons even under a legal hold.
        #[arg(long, requires = "force")]
        override_holds: bool,
    },
}

#[derive(Subcommand)]
enum KeyCommand {
    /// Makes a key and prints its id and token, shown this once.
    Create {
        /// The tenant the key belongs to.
        #[arg(
            long,
            required_unless_present = "operator",
            conflicts_with = "operator"
        )]
        tenant: Option<String>,
        /// A scope the key holds. A tenant key: write, read, delete, legal,
        /// audit or tenant_admin; repeat it for each scope. An operator
        /// key: admin, the default, metrics or inventory, one of them.
        #[arg(long = "scope")]
        scopes: Vec<String>,
        /// Makes an operator key, holding the admin scope, or the one
        /// --scope names.
        #[arg(long)]
        operator: bool,
        /// Who holds the key.
        #[arg(long)]
        label: String,
        /// The days until the key expires, from 1 to 365. Without this and
        /// without --no-expiry the key expires in 90 days.
        #[arg(long, value_name = "DAYS", conflicts_with = "no_expiry")]
        expires_days: Option<u32>,
        /// Makes a key that never expires. Refused when the configuration
        /// sets keys.no_expiry to false.
        #[arg(long)]
        no_expiry: bool,
    },
    /// Lists keys, never their tokens.
    List {
        /// Only this tenant's keys.
        #[arg(long)]
        tenant: Option<String>,
    },
    /// Revokes a key from its next request on.
    Revoke {
        /// The key's id.
        id: String,
    },
}

#[derive(Subcommand)]
enum UserCommand {
    /// Makes a user, a person who signs in, and prints its id.
    Add {
        /// What the user is shown as.
        label: String,
        /// The issuer of the identity provider that knows the user. With
        /// neither this nor --subject, the user is a local account.
        #[arg(long, requires = "subject")]
        issuer: Option<String>,
        /// The subject the identity provider gives the user.
        #[arg(long, requires = "issuer")]
        subject: Option<String>,
    },
    /// Lists users, each with its memberships.
    List,
    /// Deactivates a user and removes its memberships.
    Deactivate {
        /// The user's id.
        id: String,
    },
}

#[derive(Args)]
struct PlaceArgs {
    /// The tenant the membership is in.
    #[arg(
        long,
        required_unless_present = "operator",
        conflicts_with = "operator"
    )]
    tenant: Option<String>,
    /// The operator membership, which holds the operator role.
    #[arg(long)]
    operator: bool,
}

#[derive(Subcommand)]
enum MembershipCommand {
    /// Gives a user roles in a tenant, or the operator role, and prints
    /// the roles the membership then holds.
    Grant {
        /// The user's id.
        user: String,
        #[command(flatten)]
        place: PlaceArgs,
        /// A role in the tenant: reader, producer, records, legal, auditor
        /// or tenant-admin. Repeat it for each role.
        #[arg(
            long = "role",
            required_unless_present = "operator",
            conflicts_with = "operator"
        )]
        roles: Vec<String>,
    },
    /// Takes roles from a user's membership and prints the roles it still
    /// holds. With no --role, the membership is removed.
    Revoke {
        /// The user's id.
        user: String,
        #[command(flatten)]
        place: PlaceArgs,
        /// A role to take. Repeat it for each role.
        #[arg(long = "role", conflicts_with = "operator")]
        roles: Vec<String>,
    },
}

impl PlaceArgs {
    fn place(self, roles: Vec<String>) -> Place {
        match self.tenant {
            Some(id) => Place::Tenant { id, roles },
            None => Place::Operator,
        }
    }
}

fn user(command: UserCommand) -> commands::Command {
    match command {
        UserCommand::Add {
            label,
            issuer,
            subject,
        } => commands::Command::UserAdd {
            label,
            identity: issuer.zip(subject),
        },
        UserCommand::List => commands::Command::UserList,
        UserCommand::Deactivate { id } => commands::Command::UserDeactivate { id },
    }
}

fn membership(command: MembershipCommand) -> commands::Command {
    match command {
        MembershipCommand::Grant { user, place, roles } => commands::Command::MembershipGrant {
            user,
            place: place.place(roles),
        },
        MembershipCommand::Revoke { user, place, roles } => commands::Command::MembershipRevoke {
            user,
            place: place.place(roles),
        },
    }
}

#[derive(Subcommand)]
enum AuditCommand {
    /// Writes an audit log as JSON lines, oldest first.
    Export {
        /// The tenant whose log to write.
        #[arg(long, required_unless_present = "admin", conflicts_with = "admin")]
        tenant: Option<String>,
        /// Write the admin log.
        #[arg(long)]
        admin: bool,
        /// Only the records after this sequence number.
        #[arg(long)]
        since: Option<i64>,
    },
    /// Checks an audit log end to end against its leaves and signed
    /// checkpoints, and names the first record that breaks it; exits 1 when
    /// one does. Reads the live log beside a running server, or, with
    /// --log, an export in files, with no configuration.
    Verify(VerifyArgs),
    /// Lists what a restore from an earlier backup undid in a tenant: the
    /// erasures, deletions and key revocations made after the backup that
    /// the restored data is missing, and the exports made since. Reads an
    /// export of the tenant's log taken before the restore; exits 1 when
    /// anything is still undone. Runs only while no server does.
    ErasuresMissing {
        /// The tenant whose log was exported.
        #[arg(long)]
        tenant: String,
        /// The export of the tenant's log, from audit export, taken before
        /// the restore.
        #[arg(long, value_name = "FILE")]
        log: PathBuf,
        /// Only the records after this RFC 3339 time; by default, those
        /// after the newest record the restored log still holds.
        #[arg(long)]
        since: Option<String>,
        /// Run each missing erasure again, recorded with the actor restore.
        #[arg(long)]
        apply: bool,
        /// With --apply, take the party at a record's index to be the one
        /// meant when the record has no fingerprint that can be checked.
        #[arg(long, requires = "apply")]
        trust_index: bool,
        /// With --apply, erase parts the party shares with another party.
        #[arg(long, requires = "apply")]
        erase_shared: bool,
    },
}

/// What `audit verify` reads.
#[derive(Args)]
struct VerifyArgs {
    /// The tenant whose log to check.
    #[arg(long, required_unless_present = "admin", conflicts_with = "admin")]
    tenant: Option<String>,
    /// Check the admin log.
    #[arg(long)]
    admin: bool,
    /// An export of the log, from audit export, to check in place of the
    /// live log.
    #[arg(long, value_name = "FILE")]
    log: Option<PathBuf>,
    /// The log's checkpoints, as GET /audit/checkpoints serves them.
    #[arg(long, value_name = "FILE", requires = "log", requires = "keys")]
    checkpoints: Option<PathBuf>,
    /// The keys that sign them, as GET /audit/checkpoint-keys serves them.
    #[arg(long, value_name = "FILE", requires = "checkpoints")]
    keys: Option<PathBuf>,
    /// Checkpoint lines kept outside the server; the log's root at each
    /// one's place must be its root. May be given more than once.
    #[arg(long, value_name = "FILE")]
    witness: Vec<PathBuf>,
    /// A public key, in hex, that may sign the checkpoints; with one or
    /// more, a checkpoint signed by any other key breaks the log.
    #[arg(long, value_name = "HEX")]
    trusted_key: Vec<String>,
}

fn main() -> ExitCode {
    let code = run();
    vcon_server::stderr::drain(vcon_server::stderr::EXIT_DRAIN);
    code
}

/// The words of the subcommand `matches` holds, after `vcon-server`.
fn subcommand_path(matches: &clap::ArgMatches) -> Vec<&str> {
    let mut path = Vec::new();
    let mut at = matches;
    while let Some((name, sub)) = at.subcommand() {
        path.push(name);
        at = sub;
    }
    path
}

/// Prints `message` as clap prints a command line that does not parse,
/// with the usage of the command `path` of `root`, and exits 2.
fn usage_error(root: &mut clap::Command, path: &[&str], kind: ErrorKind, message: String) -> ! {
    root.build();
    let mut command = root.clone();
    for word in path {
        let sub = command.find_subcommand(word).cloned();
        match sub {
            Some(sub) => command = sub,
            None => break,
        }
    }
    command.error(kind, message).exit()
}

/// The command line, and the file its command reads, None for `audit
/// verify --log` and `cert create`, which read no such file; or, for a command
/// line that does not parse, the exit after clap's message or the one
/// [`cli_files`] gives.
fn parse() -> (Command, Option<Chosen>) {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut root = Cli::command();
    if let Some(why) = command_line::refused_word(&args) {
        usage_error(&mut root, &[], ErrorKind::ValueValidation, why);
    }
    if args.iter().any(|arg| arg == "--version") {
        root = root.long_version(vcon_server::crypto::version_text());
    }
    let matches = match root.try_get_matches_from_mut(std::env::args_os()) {
        Ok(matches) => matches,
        Err(e) => {
            if e.kind() == ErrorKind::UnknownArgument
                && let Some(why) = cli_files::misplaced_client(&root, &args)
            {
                usage_error(&mut root, &[], ErrorKind::UnknownArgument, why);
            }
            // Twice in one place is clap's refusal; the same words as twice
            // in two places, which clap allows.
            if e.kind() == ErrorKind::ArgumentConflict
                && let Some(why) = cli_files::repeated_config(&args)
            {
                usage_error(&mut root, &[], ErrorKind::ArgumentConflict, why);
            }
            command_line::refusal(e).exit()
        }
    };
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| command_line::refusal(e).exit());
    let path = subcommand_path(&matches);
    if let Some(why) = cli_files::repeated_config(&args) {
        usage_error(&mut root, &path, ErrorKind::ArgumentConflict, why);
    }
    if let Command::Audit(AuditCommand::Verify(VerifyArgs { log: Some(_), .. })) = &cli.command {
        if cli.config.is_some() {
            usage_error(
                &mut root,
                &path,
                ErrorKind::ArgumentConflict,
                "`vcon-server audit verify --log` reads only the files it names: drop --config"
                    .to_owned(),
            );
        }
        return (cli.command, None);
    }
    if reads_no_configuration(&cli.command) {
        if cli.config.is_some() {
            usage_error(
                &mut root,
                &path,
                ErrorKind::ArgumentConflict,
                format!(
                    "`vcon-server {}` reads no configuration: drop --config",
                    path.join(" ")
                ),
            );
        }
        return (cli.command, None);
    }
    // `fleet inventory` reads the hosts file its --hosts names, and neither
    // the server configuration nor a client file.
    if let Command::Fleet(FleetCommand::Inventory { hosts, .. }) = &cli.command {
        if cli.config.is_some() {
            usage_error(
                &mut root,
                &path,
                ErrorKind::ArgumentConflict,
                "`vcon-server fleet inventory` reads the hosts file --hosts names, not the \
                 server configuration file: drop --config"
                    .to_owned(),
            );
        }
        let chosen = Chosen {
            file: hosts.clone(),
            kind: cli_files::Kind::Hosts,
            warning: None,
        };
        return (cli.command, Some(chosen));
    }
    let client = match &cli.command {
        Command::Mcp(c) | Command::Tui(c) => c.client.clone(),
        _ => None,
    };
    match cli_files::choose(&path, cli.config, client) {
        Ok(chosen) => (cli.command, Some(chosen)),
        Err(why) => usage_error(&mut root, &path, ErrorKind::MissingRequiredArgument, why),
    }
}

fn run() -> ExitCode {
    // Parsing touches no secret, and `--help` must work anywhere.
    let (command, file) = parse();
    if let Err(why) = vcon_server::crypto::initialize() {
        return fail(why);
    }
    // `audit verify --log` reads files that hold no key, token or vCon
    // content, so an auditor runs it anywhere, with no memory lock allowed.
    let Some(file) = file else {
        return match command {
            Command::Cert(CertCommand::Create {
                names,
                dir,
                days,
                algorithm,
            }) => cert_create(&commands::cert::Request {
                names,
                dir,
                days,
                algorithm,
            }),
            Command::Jwk { files, kid } => jwk(&commands::jwk::Request { files, kid }),
            command if reads_no_configuration(&command) => custodians(command),
            command => verify_files(command),
        };
    };
    // Before any thread starts, so no thread has made an arena of its own:
    // each arena reserves 64 MiB that the memory lock below counts.
    let _ = runtime::limit_malloc_arenas_unless_set();
    // Then, before any key, token or body is read: no core dumps, and all
    // memory locked, so none can reach a dump or swap.
    if let Err(e) = envelope::disable_core_dumps() {
        return fail(format!("core dumps cannot be turned off: {e}"));
    }
    if let Err(e) = envelope::lock_all_memory() {
        return fail(format!(
            "memory cannot be locked: {e}; allow it, for example LimitMEMLOCK=infinity"
        ));
    }
    // SQLite's and SQLCipher's one-time set-up, still before any thread, so
    // its tables are in the main malloc arena in every run
    // (catalog::initialize).
    if let Err(code) = vcon_server::catalog::initialize() {
        return fail(format!("SQLite cannot be set up: error {code}"));
    }
    if let Some(warning) = &file.warning {
        vcon_server::stderr::line(&format!("vcon-server: warning: {warning}"));
    }
    let config = file.file;
    let mut restored = None;
    let mut plain = false;
    let command = match command {
        Command::Serve => return serve(&config),
        Command::Cert(_) | Command::Jwk { .. } => {
            unreachable!("cert create and jwk read no configuration")
        }
        Command::Stop => return stop(&config),
        Command::Migrate => return migrate(&config),
        Command::Convert { file } => return convert(&config, &file),
        Command::Mcp(_) => return mcp(&config),
        Command::Tui(_) => return tui(&config),
        Command::Fleet(FleetCommand::Inventory {
            hosts: _,
            json,
            allow_loopback,
            tls_days,
            purge_days,
        }) => return fleet_inventory(&config, json, allow_loopback, tls_days, purge_days),
        Command::Tenant(c) => tenant(c),
        Command::Key(c) => key(c),
        Command::User(c) => user(c),
        Command::Membership(c) => membership(c),
        Command::Rekey(RekeyCommand::Tenant { id }) => commands::Command::RekeyTenant { id },
        Command::Rekey(RekeyCommand::Master {
            new_master,
            to_backend,
            acknowledge_backups,
        }) => commands::Command::RekeyMaster {
            new_master,
            to_backend,
            acknowledge_backups,
        },
        Command::Check { restored: dir } => {
            restored = dir;
            commands::Command::Check
        }
        Command::Recheck { tenant, apply } => {
            commands::Command::Recheck(commands::recheck::Request { tenant, apply })
        }
        Command::Storage(StorageCommand::MoveObjects) => commands::Command::StorageMoveObjects,
        Command::Catalog(CatalogCommand::Move { to, dry_run }) => {
            commands::Command::CatalogMove { to, dry_run }
        }
        Command::Backup(args) => match backup(args) {
            Ok((command, is_plain)) => {
                plain = is_plain;
                command
            }
            Err(why) => return fail(why),
        },
        Command::Restore(_) => unreachable!("it reads no configuration"),
        Command::Export(ExportCommand::Parquet {
            tenant,
            to,
            since,
            until,
            omit_names,
        }) => commands::Command::ExportParquet {
            tenant,
            to,
            since,
            until,
            omit_names,
        },
        Command::Audit(AuditCommand::Export {
            tenant,
            admin: _,
            since,
        }) => commands::Command::AuditExport {
            log: tenant.map_or(Log::Admin, Log::Tenant),
            since,
        },
        Command::Audit(AuditCommand::Verify(args)) => {
            commands::Command::AuditVerify(verify_request(args))
        }
        Command::Audit(AuditCommand::ErasuresMissing {
            tenant,
            log,
            since,
            apply,
            trust_index,
            erase_shared,
        }) => commands::Command::AuditErasuresMissing(commands::restore::Request {
            tenant,
            log,
            since,
            apply,
            trust_index,
            erase_shared,
        }),
    };
    let config = match config::load(&config) {
        Ok(config) => config,
        Err(e) => return fail(format!("configuration: {e}")),
    };
    if let commands::Command::ExportParquet { to, .. } = &command
        && to.starts_with("s3://")
    {
        for warning in vcon_server::plain_http::export_warnings(&config) {
            vcon_server::stderr::line(&format!("vcon-server: warning: {warning}"));
        }
    }
    if let commands::Command::RekeyMaster {
        to_backend: Some(kind),
        ..
    } = &command
        && let Some(warning) = vcon_server::plain_http::rekey_warning(&config, kind)
    {
        vcon_server::stderr::line(&format!("vcon-server: warning: {warning}"));
    }
    let config = match restored {
        Some(dir) => config.for_restored(dir),
        None => config,
    };
    // Whether a backup is sealed is known once the configuration is read.
    let command = match command {
        commands::Command::SealBackup { to, how }
            if !commands::sealing::seals(&config, &how, plain) =>
        {
            commands::Command::Backup { to }
        }
        command => command,
    };
    match commands::run(&config, &command, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// The backup `args` ask for, and whether a plain one is.
fn backup(args: BackupArgs) -> Result<(commands::Command, bool), String> {
    use commands::sealing::Source;
    match args.command {
        None => {
            let to = args.target.ok_or("backup needs a target")?;
            let how = args.sealing.into();
            Ok((commands::Command::SealBackup { to, how }, args.plain))
        }
        Some(BackupCommand::Seal {
            target,
            source,
            name,
            sealing,
            program,
        }) => {
            let source = match (name, program.is_empty(), source.as_slice()) {
                (Some(name), false, _) => Source::Program(name, program),
                (Some(name), true, [one]) if one.as_os_str() == "-" => Source::Input(name),
                (None, true, files) if files.iter().all(|f| f.as_os_str() != "-") => {
                    Source::Files(source)
                }
                _ => {
                    return Err(
                        "--name goes with standard input, `-` alone, or with a program after \
                         `--`, and each of the two needs it"
                            .to_owned(),
                    );
                }
            };
            let how = sealing.into();
            Ok((
                commands::Command::SealFiles {
                    to: target,
                    how,
                    source,
                },
                false,
            ))
        }
        Some(BackupCommand::Keygen { .. } | BackupCommand::Verify { .. }) => {
            unreachable!("they read no configuration")
        }
    }
}

/// Whether `command` reads no configuration: `cert create`, `jwk`, and the
/// custodian's commands, run on a machine that has none.
fn reads_no_configuration(command: &Command) -> bool {
    matches!(
        command,
        Command::Cert(_)
            | Command::Jwk { .. }
            | Command::Restore(_)
            | Command::Backup(BackupArgs {
                command: Some(BackupCommand::Keygen { .. } | BackupCommand::Verify { .. }),
                ..
            })
    )
}

/// Runs a custodian's command. Its machine may allow little locked memory:
/// the keys are in locked pages of their own whatever it allows, and a
/// warning says that the rest is not.
fn custodians(command: Command) -> ExitCode {
    use commands::sealed::{self, Keygen, PassphraseFrom, Restore, Verify};
    if let Err(e) = envelope::disable_core_dumps() {
        return fail(format!("core dumps cannot be turned off: {e}"));
    }
    let out = &mut std::io::stdout().lock();
    let done = match command {
        Command::Backup(BackupArgs {
            command:
                Some(BackupCommand::Verify {
                    backup,
                    signer,
                    newest,
                    recipient,
                }),
            ..
        }) => sealed::verify(
            &Verify {
                backup,
                signers: signer,
                newest,
                recipients: recipient,
            },
            out,
        ),
        Command::Backup(BackupArgs {
            command:
                Some(BackupCommand::Keygen {
                    out: to,
                    signing,
                    passphrase_file,
                    no_passphrase,
                }),
            ..
        }) => {
            lock_what_can_be();
            let passphrase = match passphrase_file {
                Some(file) => PassphraseFrom::File(file),
                None if no_passphrase || signing => PassphraseFrom::None,
                None => PassphraseFrom::Terminal,
            };
            sealed::keygen(
                &Keygen {
                    out: to,
                    signing,
                    passphrase,
                },
                out,
            )
        }
        Command::Restore(args) => {
            lock_what_can_be();
            sealed::restore(
                &Restore {
                    backup: args.backup,
                    to: args.dir,
                    key: args.key,
                    passphrase: args
                        .passphrase_file
                        .map_or(PassphraseFrom::Terminal, PassphraseFrom::File),
                    signers: args.signer,
                    unknown_signer: args.unknown_signer,
                    salvage: args.salvage,
                    newest: args.newest,
                },
                out,
            )
        }
        _ => unreachable!("only a custodian's command comes here"),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// Locks this process's memory, or says that it could not.
fn lock_what_can_be() {
    if let Err(e) = envelope::lock_all_memory() {
        vcon_server::stderr::line(&format!(
            "vcon-server: warning: only the pages that hold keys are locked in memory, not all \
             of it ({e}): parts of the data may reach swap. Raise the limit (ulimit -l), or run \
             this on a machine without swap"
        ));
    }
}

/// What `audit verify` checks.
fn verify_request(args: VerifyArgs) -> commands::audit_verify::Request {
    let VerifyArgs {
        tenant,
        admin: _,
        log,
        checkpoints,
        keys,
        witness,
        trusted_key,
    } = args;
    commands::audit_verify::Request {
        log: tenant.map_or(Log::Admin, Log::Tenant),
        files: log.map(|log| commands::audit_verify::Files {
            log,
            checkpoints,
            keys,
        }),
        witnesses: witness,
        trusted: trusted_key,
    }
}

/// `vcon-server cert create`, with no configuration, data directory or
/// server key. The key it makes goes to a file in clear, so there is no
/// memory to lock for it, and it runs before the host is set up to allow
/// that; core dumps are off all the same.
fn cert_create(request: &commands::cert::Request) -> ExitCode {
    if let Err(e) = envelope::disable_core_dumps() {
        return fail(format!("core dumps cannot be turned off: {e}"));
    }
    let now = vcon_server::clock::Clock::now(&vcon_server::clock::SystemClock);
    match commands::cert::create(request, now, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// `vcon-server jwk`, with no configuration, data directory or server key.
/// Memory is not locked, so that it runs for any user: a private key given to
/// it is read once and dropped, and core dumps are off.
fn jwk(request: &commands::jwk::Request) -> ExitCode {
    if let Err(e) = envelope::disable_core_dumps() {
        return fail(format!("core dumps cannot be turned off: {e}"));
    }
    match commands::jwk::print(request, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// `vcon-server audit verify --log`: checks the files it names, with no
/// configuration, data directory or key.
fn verify_files(command: Command) -> ExitCode {
    let Command::Audit(AuditCommand::Verify(args)) = command else {
        unreachable!("only audit verify --log reads no configuration")
    };
    let request = verify_request(args);
    match commands::audit_verify::files(&request, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

fn tenant(command: TenantCommand) -> commands::Command {
    match command {
        TenantCommand::Create { name, retention } => {
            commands::Command::TenantCreate { name, retention }
        }
        TenantCommand::List => commands::Command::TenantList,
        TenantCommand::SetRetention { id, retention } => {
            commands::Command::TenantSetRetention { id, retention }
        }
        TenantCommand::SetMetadata { id, metadata } => {
            commands::Command::TenantSetMetadata { id, metadata }
        }
        TenantCommand::Limits {
            id,
            rate,
            rate_burst,
            key_rate,
            key_burst,
            bytes,
            vcons,
        } => {
            let change = [
                ("rate", rate),
                ("rate_burst", rate_burst),
                ("key_rate", key_rate),
                ("key_burst", key_burst),
                ("bytes", bytes),
                ("vcons", vcons),
            ]
            .into_iter()
            .filter_map(|(name, text)| text.map(|text| (name.to_owned(), text)))
            .collect();
            commands::Command::TenantLimits { id, change }
        }
        TenantCommand::Recount { id } => commands::Command::TenantRecount { id },
        TenantCommand::SetRoleCap { id, roles, all } => commands::Command::TenantSetRoleCap {
            id,
            roles: (!all).then_some(roles),
        },
        TenantCommand::RoleCap { id } => commands::Command::TenantRoleCap { id },
        TenantCommand::Remove {
            id,
            force,
            override_holds,
        } => commands::Command::TenantRemove {
            id,
            force,
            override_holds,
        },
    }
}

/// The life `key create` asks for: `--no-expiry`, else `--expires-days`,
/// else the default. The days are checked where the key is made.
fn key_life(expires_days: Option<u32>, no_expiry: bool) -> KeyLife {
    match (no_expiry, expires_days) {
        (true, _) => KeyLife::Never,
        (false, Some(days)) => KeyLife::Days(days),
        (false, None) => KeyLife::Default,
    }
}

fn key(command: KeyCommand) -> commands::Command {
    match command {
        KeyCommand::Create {
            tenant,
            scopes,
            operator: _,
            label,
            expires_days,
            no_expiry,
        } => {
            let owner = match tenant {
                Some(id) => Owner::Tenant { id, scopes },
                None => Owner::Operator { scopes },
            };
            let life = key_life(expires_days, no_expiry);
            commands::Command::KeyCreate { owner, label, life }
        }
        KeyCommand::List { tenant } => commands::Command::KeyList { tenant },
        KeyCommand::Revoke { id } => commands::Command::KeyRevoke { id },
    }
}

/// `vcon-server migrate`: reads the configuration and applies the
/// migrations, needing no data directory or master key.
fn migrate(config: &Path) -> ExitCode {
    let config = match config::load(config) {
        Ok(config) => config,
        Err(e) => return fail(format!("configuration: {e}")),
    };
    match commands::migrate(&config, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// `vcon-server convert`: reads the configuration for the inflation limit
/// and the supported extensions, and the file; needs no data directory or
/// master key.
fn convert(config: &Path, file: &Path) -> ExitCode {
    let config = match config::load(config) {
        Ok(config) => config,
        Err(e) => return fail(format!("configuration: {e}")),
    };
    match commands::convert(&config, file, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// How long `stop` waits for the server to exit: systemd's stop time in
/// the getting-started unit, `TimeoutStopSec=10min`.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// `vcon-server stop`: reads the configuration for the data directory
/// only; needs no master key.
fn stop(config: &Path) -> ExitCode {
    let config = match config::load(config) {
        Ok(config) => config,
        Err(e) => return fail(format!("configuration: {e}")),
    };
    let line = match vcon_server::datadir::stop(&config.data_dir, STOP_WAIT) {
        Ok(vcon_server::datadir::Stopped::NoServer) => serde_json::json!({ "stopped": false }),
        Ok(vcon_server::datadir::Stopped::Server(pid)) => {
            serde_json::json!({ "stopped": true, "pid": pid })
        }
        Err(e) => return fail(e),
    };
    println!("{line}");
    ExitCode::SUCCESS
}

fn fail(message: impl std::fmt::Display) -> ExitCode {
    vcon_server::stderr::line(&format!("vcon-server: {message}"));
    ExitCode::FAILURE
}

fn serve(config: &Path) -> ExitCode {
    match run_serve(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failed) => failed,
    }
}

/// `vcon-server serve` until it stops, or the exit for why it stopped.
fn run_serve(config: &Path) -> Result<(), ExitCode> {
    // A log line goes on stderr's queue and is never written by the
    // request that logged it; a line that cannot be written is dropped
    // (crate::stderr says why). The builder's fallback for a failed write,
    // `eprintln!`, would panic in the request that logged it.
    tracing_subscriber::fmt()
        .with_writer(vcon_server::stderr::stderr)
        .log_internal_errors(false)
        .init();
    let config = config::load(config).map_err(|e| fail(format!("configuration: {e}")))?;
    runtime(config.threads)?.block_on(async {
        // Taken before the server starts, so a signal that arrives at any
        // moment from here on is an orderly stop.
        let stop =
            stop_signal().map_err(|e| fail(format!("the stop signals cannot be taken: {e}")))?;
        serve::run(&config, stop).await.map_err(fail)
    })
}

/// The async runtime `serve` and `mcp` run on, with `threads`, or the exit
/// for a runtime that cannot start.
fn runtime(threads: runtime::Threads) -> Result<tokio::runtime::Runtime, ExitCode> {
    runtime::build(threads, "vcon-server")
        .map_err(|e| fail(format!("the runtime cannot start: {e}")))
}

fn mcp(config: &Path) -> ExitCode {
    match run_mcp(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failed) => failed,
    }
}

/// `vcon-server mcp` until stdin ends, or the exit for why it stopped.
fn run_mcp(config: &Path) -> Result<(), ExitCode> {
    let config = vcon_server::mcp::stdio::client_config(config)
        .map_err(|e| fail(format!("client file: {e}")))?;
    runtime(runtime::MCP_STDIO)?
        .block_on(vcon_server::mcp::stdio::stdio(&config))
        .map_err(fail)
}

/// `vcon-server tui` until the user quits.
#[cfg(feature = "tui")]
fn tui(config: &Path) -> ExitCode {
    let config = match vcon_server::mcp::stdio::client_config(config) {
        Ok(config) => config,
        Err(e) => return fail(format!("client file: {e}")),
    };
    match vcon_server::tui::run(&config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => fail(why),
    }
}

/// `vcon-server tui` in a build without the terminal UI: says how to get
/// one, and fails.
#[cfg(not(feature = "tui"))]
fn tui(_config: &Path) -> ExitCode {
    fail("this build has no terminal UI: build vcon-server with the cargo feature tui")
}

/// `vcon-server fleet inventory`: 0 when every server answered and nothing
/// was found, 1 otherwise.
#[cfg(feature = "fleet")]
fn fleet_inventory(
    hosts: &Path,
    json: bool,
    allow_loopback: bool,
    tls_days: u32,
    purge_days: u32,
) -> ExitCode {
    use vcon_server::fleet::{Fanout, Thresholds};
    let fanout = Fanout {
        allow_loopback,
        ..Fanout::DEFAULT
    };
    let thresholds = Thresholds {
        tls_days,
        purge_days,
    };
    let runtime = match runtime(runtime::FLEET_PULL) {
        Ok(runtime) => runtime,
        Err(failed) => return failed,
    };
    let pulled = runtime.block_on(vcon_server::fleet::inventory(
        hosts,
        fanout,
        thresholds,
        json,
        &mut std::io::stdout().lock(),
    ));
    match pulled {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => fail(why),
    }
}

/// `vcon-server fleet inventory` in a build without the cargo feature
/// fleet: says how to get one, and fails.
#[cfg(not(feature = "fleet"))]
fn fleet_inventory(
    _hosts: &Path,
    _json: bool,
    _allow_loopback: bool,
    _tls_days: u32,
    _purge_days: u32,
) -> ExitCode {
    fail("this build has no fleet support: build vcon-server with the cargo feature fleet")
}

/// Takes SIGINT and SIGTERM from this call on, and gives a future that
/// completes when either has arrived, including one that arrived before
/// the future was first polled. Called inside the runtime.
///
/// # Errors
///
/// The system's error when a signal cannot be taken. No test reaches it:
/// the system refuses only a signal that may not be caught, and these two
/// may.
fn stop_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}
