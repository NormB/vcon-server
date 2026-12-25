// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What a sealed backup says of itself: the manifest, sealed with the
//! files, and the statement, in clear at the end and signed. Both name the
//! backup by the same [`Place`], so parts of two backups never pass as one.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::json::{count, count_from_1, counts, optional, optional_text, seconds, text};

use super::digest::{Hex, Sha384};
use super::records::Totals;

/// The `format` of the manifest this build writes and reads.
pub const MANIFEST_FORMAT: &str = "vcon-server.backup-manifest/1";
/// The `format` of the statement this build writes and reads.
pub const STATEMENT_FORMAT: &str = "vcon-server.backup-statement/1";

/// Which backup this is. A server's backups form a series: each has the
/// next number and the hash of the statement before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The backup's random id.
    pub backup: Hex<16>,
    /// The series' random id, made with its first backup.
    pub series: Hex<16>,
    /// The backup's number in the series, from 1. A backup that was begun
    /// and not finished uses its number up.
    #[serde(deserialize_with = "count_from_1")]
    pub number: u64,
    /// The id of the key that signs it.
    pub signer: Hex<48>,
    /// The finished backup before it; none for the first.
    #[serde(deserialize_with = "optional")]
    pub previous: Option<Previous>,
    /// When the backup was begun, by the server's clock: a claim of the
    /// signer, which no check relies on.
    #[serde(with = "seconds")]
    pub claimed_at: OffsetDateTime,
}

/// The backup before another in its series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Previous {
    /// Its number.
    #[serde(deserialize_with = "count_from_1")]
    pub number: u64,
    /// The SHA-384 of its statement.
    pub statement: Hex<48>,
}

/// How the server's two records of the backup before agreed: the journal
/// beside the signing key, and the admin log in the data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum History {
    /// No finished backup of the series is before this one.
    First,
    /// Both name the same backup.
    Continues,
    /// The admin log does not name the journal's last backup: the server
    /// was restored from an earlier backup, or stopped before it recorded
    /// the last one.
    LogBehind,
}

/// What a backup holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A data directory, copied by `backup`.
    DataDirectory,
    /// Files named to `backup seal`, whose contents were not examined.
    Files,
}

/// The key that opens the data directory inside, needed besides the
/// seal's. Named in clear, so that anyone can see which key must be kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    /// The key backend, as `key_wrap.backend` names it.
    pub backend: String,
    /// The master key's id, or the transit key's name.
    #[serde(deserialize_with = "text")]
    pub key: String,
    /// The transit engine's mount; none for a master key file.
    #[serde(deserialize_with = "optional_text")]
    pub mount: Option<String>,
    /// Every version of the transit key that wrapped a key in the backup,
    /// ascending; empty for a master key file.
    #[serde(deserialize_with = "counts")]
    pub versions: Vec<u64>,
}

impl Root {
    /// Whether the members are those of the backend: a master key file has
    /// an id and nothing else, a transit key a mount and the versions used,
    /// ascending.
    fn is_named(&self) -> bool {
        match self.backend.as_str() {
            "file" => {
                Hex::<8>::parse(&self.key).is_some()
                    && self.mount.is_none()
                    && self.versions.is_empty()
            }
            "openbao-transit" | "vault-transit" => {
                self.mount.is_some()
                    && self.versions.first().is_some_and(|&v| v > 0)
                    && self.versions.is_sorted_by(|a, b| a < b)
            }
            _ => false,
        }
    }
}

/// Whether the end of what was read is known to be its real end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceEnd {
    /// Files, read to their end.
    Files,
    /// A program that ended with status 0.
    ProgramSucceeded,
    /// Standard input: a program that fails half way ends it just the same.
    NotChecked,
}

/// The data directory's part of a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataDirectory {
    /// The catalogs' schema version.
    #[serde(deserialize_with = "count")]
    pub catalog_version: u64,
    /// The transit service's address; none for a master key file. Not in
    /// the statement, since it names a host of the operator.
    #[serde(deserialize_with = "optional_text")]
    pub transit_address: Option<String>,
    /// Tenants copied.
    #[serde(deserialize_with = "count")]
    pub tenants: u64,
    /// Versions copied, hidden ones included.
    #[serde(deserialize_with = "count")]
    pub versions: u64,
    /// The bucket and prefix the objects were read from; none when they
    /// were files. The objects are in the backup either way.
    #[serde(deserialize_with = "optional_text")]
    pub objects_from: Option<String>,
}

/// The manifest: the last record of a backup, sealed with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// [`MANIFEST_FORMAT`].
    pub format: String,
    /// The backup, as the statement names it.
    pub place: Place,
    /// The release that made it.
    #[serde(deserialize_with = "text")]
    pub server_version: String,
    /// What it holds.
    pub kind: Kind,
    /// What is known of the data directory; none for [`Kind::Files`].
    #[serde(deserialize_with = "optional")]
    pub data: Option<DataDirectory>,
    /// Whether what was read is known to be whole.
    pub source_end: SourceEnd,
    /// Files sent.
    #[serde(deserialize_with = "count")]
    pub files: u64,
    /// Files sent and not kept.
    #[serde(deserialize_with = "count")]
    pub dropped: u64,
    /// The bytes of every file sent.
    #[serde(deserialize_with = "count")]
    pub bytes: u64,
    /// The hash over the list of files ([`Totals::list_sha384`]).
    pub list_sha384: Hex<48>,
}

/// The statement: readable by anyone, signed by the server, the last thing
/// in the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    /// [`STATEMENT_FORMAT`].
    pub format: String,
    /// The backup.
    pub place: Place,
    /// How the series stood when it was made.
    pub history: History,
    /// The key that opens the data directory inside; none for
    /// [`Kind::Files`].
    #[serde(deserialize_with = "optional")]
    pub root: Option<Root>,
    /// The id of each public key the backup is sealed to, in the header's
    /// order.
    pub recipients: Vec<Hex<48>>,
    /// Chunks.
    #[serde(deserialize_with = "count_from_1")]
    pub chunks: u64,
    /// The bytes before the statement: the header, every chunk and the
    /// header's second copy.
    #[serde(deserialize_with = "count_from_1")]
    pub sealed_bytes: u64,
    /// The SHA-384 of those bytes.
    pub sealed_sha384: Hex<48>,
}

/// Why a manifest or a statement is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// It is not the JSON this format defines; the text says where.
    Malformed(&'static str, String),
    /// It is of a format this build does not read.
    Format(&'static str, String),
    /// The manifest and the statement name two backups.
    TwoBackups,
    /// The files are not the ones the manifest counts.
    Totals,
    /// The manifest's kind and its data part do not go together.
    Kind,
    /// The statement's number, the backup before it and its history do not
    /// go together.
    Series,
    /// The statement's root key is not named as its backend's are.
    Root,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Malformed(what, why) => write!(f, "the backup's {what} is malformed: {why}"),
            Refused::Format(what, found) => write!(
                f,
                "the backup's {what} is of format {found:?}, which this release does not read"
            ),
            Refused::TwoBackups => {
                f.write_str("the backup's manifest and its statement name two different backups")
            }
            Refused::Totals => {
                f.write_str("the backup does not hold the files its manifest counts")
            }
            Refused::Series => {
                f.write_str("the backup's statement contradicts itself about its series")
            }
            Refused::Root => {
                f.write_str("the backup's statement does not name the root key it needs")
            }
            Refused::Kind => f.write_str("the backup's manifest does not say what it holds"),
        }
    }
}

/// `format` alone, read first: another format may have other fields.
#[derive(Deserialize)]
struct Tagged {
    format: String,
}

fn parse<T: DeserializeOwned>(
    bytes: &[u8],
    what: &'static str,
    format: &str,
) -> Result<T, Refused> {
    let bad =
        |e: serde_json::Error| Refused::Malformed(what, crate::toml_file::reason(&e.to_string()));
    let tagged: Tagged = serde_json::from_slice(bytes).map_err(bad)?;
    if tagged.format != format {
        return Err(Refused::Format(what, tagged.format));
    }
    serde_json::from_slice(bytes).map_err(bad)
}

fn to_json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).expect("text, numbers and lists are always JSON")
}

impl Manifest {
    /// The manifest's bytes, as the stream holds them.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        to_json(self)
    }

    /// The manifest in `bytes`, once it agrees with the files read before
    /// it.
    ///
    /// # Errors
    ///
    /// [`Refused`].
    pub fn parse(bytes: &[u8], totals: &Totals) -> Result<Manifest, Refused> {
        let manifest: Manifest = parse(bytes, "manifest", MANIFEST_FORMAT)?;
        let stated = Totals {
            files: manifest.files,
            dropped: manifest.dropped,
            bytes: manifest.bytes,
            list_sha384: manifest.list_sha384,
        };
        if stated != *totals {
            return Err(Refused::Totals);
        }
        let whole = match manifest.kind {
            Kind::DataDirectory => {
                manifest.data.is_some() && manifest.source_end == SourceEnd::Files
            }
            Kind::Files => manifest.data.is_none(),
        };
        if whole {
            Ok(manifest)
        } else {
            Err(Refused::Kind)
        }
    }

    /// Refuses a manifest of another backup than `statement`'s, and one of
    /// another kind.
    ///
    /// # Errors
    ///
    /// [`Refused::TwoBackups`], or [`Refused::Kind`] when only one of the
    /// two speaks of a data directory.
    pub fn belongs_to(&self, statement: &Statement) -> Result<(), Refused> {
        if self.place != statement.place {
            Err(Refused::TwoBackups)
        } else if self.data.is_some() != statement.root.is_some() {
            Err(Refused::Kind)
        } else {
            Ok(())
        }
    }
}

impl Statement {
    /// The statement's bytes, as they are signed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        to_json(self)
    }

    /// The statement in `bytes`, whose signature the caller has checked.
    ///
    /// # Errors
    ///
    /// [`Refused`].
    pub fn parse(bytes: &[u8]) -> Result<Statement, Refused> {
        let statement: Statement = parse(bytes, "statement", STATEMENT_FORMAT)?;
        let place = &statement.place;
        let rises = place.previous.is_none_or(|p| p.number < place.number);
        let first = statement.history == History::First;
        if !rises || first != place.previous.is_none() {
            return Err(Refused::Series);
        }
        if statement.root.as_ref().is_some_and(|root| !root.is_named()) {
            return Err(Refused::Root);
        }
        Ok(statement)
    }
}

/// A finished backup, as the admin log's `backup` record names it:
/// `<series>/<number>/<SHA-384 of the statement>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Last {
    /// The series.
    pub series: Hex<16>,
    /// The backup's number and its statement's hash.
    pub backup: Previous,
}

impl fmt::Display for Last {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Previous { number, statement } = self.backup;
        write!(f, "{}/{number}/{statement}", self.series)
    }
}

impl Last {
    /// The backup a record's target names, or None for another target.
    #[must_use]
    pub fn parse(target: &str) -> Option<Last> {
        let mut parts = target.split('/');
        let last = Last {
            series: Hex::parse(parts.next()?)?,
            backup: Previous {
                number: parts.next()?.parse().ok()?,
                statement: Hex::parse(parts.next()?)?,
            },
        };
        // One spelling: no `+1`, no `01`, nothing after.
        (last.to_string() == target).then_some(last)
    }

    /// The backup at `place` whose statement is `bytes`.
    #[must_use]
    pub fn of(place: &Place, bytes: &[u8]) -> Last {
        Last {
            series: place.series,
            backup: Previous {
                number: place.number,
                statement: Sha384::of(bytes),
            },
        }
    }
}

/// How a backup stands to a receipt: an earlier statement of the same
/// signer that the verifier kept. Decided by series, numbers and hashes
/// alone, never by a clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The receipt is this backup's.
    Same,
    /// A later backup of the series, made by a server that knew of the
    /// receipt's.
    Newer,
    /// Made before the receipt's.
    Older,
    /// The series has two branches: a server and its clone, or a journal
    /// put back from an older copy. Nothing here says which is right.
    Fork,
    /// Of another series.
    OtherSeries,
}

impl Standing {
    /// Whether the backup is shown to be no older than the receipt's.
    #[must_use]
    pub fn is_accepted(self) -> bool {
        matches!(self, Standing::Same | Standing::Newer)
    }

    /// How the backup of `statement` stands to the one of `receipt`, each
    /// given with the bytes it was read from.
    #[must_use]
    pub fn of(statement: (&Statement, &[u8]), receipt: (&Statement, &[u8])) -> Standing {
        if statement.1 == receipt.1 {
            return Standing::Same;
        }
        let (new, old) = (&statement.0.place, &receipt.0.place);
        if new.series != old.series {
            return Standing::OtherSeries;
        }
        if new.number < old.number {
            return Standing::Older;
        }
        if new.number == old.number {
            return Standing::Fork;
        }
        // A later number whose server had not heard of the receipt's backup
        // is on another branch.
        match new.previous {
            Some(p) if p.number > old.number => Standing::Newer,
            Some(p) if p.number == old.number && p.statement == Sha384::of(receipt.1) => {
                Standing::Newer
            }
            _ => Standing::Fork,
        }
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
