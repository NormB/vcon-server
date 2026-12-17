// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server recheck`: every stored vCon read again under this release's
//! rules (website/content/docs/command-line.md). It reports each current
//! version that breaks the rules of its version, as a store would refuse
//! it now, and each 0.4.0 vCon that `convert` would rewrite in the syntax
//! of 0.5.0; with `--apply`, it stores that rewrite as the vCon's new
//! version, the old one kept as history, recorded in the audit log as a
//! replace by the command. A signed or an encrypted vCon is never
//! rewritten: its bytes are covered by its signature or hidden by its
//! ciphertext. An encrypted vCon is checked when the configuration gives
//! its tenant a decryption key, and reported unchecked otherwise.

use std::io::Write;

use serde_json::{Value, json};

use super::{CommandError, line, tenant_id, updated_now};
use crate::audit::Actor;
use crate::config::Config;
use crate::decryption::Keys;
use crate::ids::TenantId;
use crate::limits::Quota;
use crate::store::{KeptVersion, Store, StoreError};
use crate::tenants::{TenantError, Tenants};

/// What `recheck` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// One tenant's id; every tenant when None.
    pub tenant: Option<String>,
    /// Store the 0.5.0 rewrite of each unsigned 0.4.0 vCon.
    pub apply: bool,
}

/// What one tenant's report counts.
#[derive(Default)]
struct Counts {
    checked: usize,
    breaking: usize,
    to_migrate: usize,
    migrated: usize,
    not_migrated: usize,
    unchecked: usize,
    /// The vCons that still break a rule, or still wait to be migrated.
    attention: usize,
}

/// Runs `recheck`: a line for each current version that needs attention,
/// a line of counts for each tenant, and one of totals; an error naming
/// how many vCons still break a rule or still wait to be migrated.
pub(crate) fn recheck(
    config: &Config,
    tenants: &Tenants,
    request: &Request,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let keys =
        Keys::load(config.decryption_key_dir.as_deref()).map_err(CommandError::Decryption)?;
    let ids = match &request.tenant {
        Some(id) => vec![tenant_id(id)?],
        None => tenants.ids()?,
    };
    let mut attention = 0;
    for id in ids {
        let store = tenants.store(id)?;
        let allow = tenants.limits_of(id)?.0.allow;
        let mut counts = Counts::default();
        for kept in store.kept_versions(None, None).map_err(failed)? {
            if !kept.live {
                continue;
            }
            let Some(body) = body_of(&store, &kept)? else {
                // Purged since it was listed.
                continue;
            };
            counts.checked += 1;
            let seen = Seen::of(config, &keys, id, allow, &kept, &body);
            let report = seen.report(config, &store, &kept, &body, request.apply, &mut counts)?;
            if let Some(report) = report {
                line(out, &report)?;
            }
        }
        attention += counts.attention;
        line(
            out,
            &json!({
                "tenant": id.to_string(),
                "checked": counts.checked,
                "breaking": counts.breaking,
                "to_migrate": counts.to_migrate,
                "migrated": counts.migrated,
                "not_migrated": counts.not_migrated,
                "unchecked": counts.unchecked,
                "attention": counts.attention,
            }),
        )?;
    }
    line(
        out,
        &json!({ "attention": attention, "applied": request.apply }),
    )?;
    match attention {
        0 => Ok(()),
        n => Err(CommandError::RecheckFound(n)),
    }
}

/// The body of `kept`, as a read returns it; None when it was purged.
fn body_of(store: &Store, kept: &KeptVersion) -> Result<Option<Vec<u8>>, CommandError> {
    let Some(sealed) = store.sealed_of(kept).map_err(failed)? else {
        return Ok(None);
    };
    store.open_sealed(kept, &sealed).map(Some).map_err(failed)
}

fn failed(_: StoreError) -> CommandError {
    CommandError::Tenant(TenantError::Io)
}

/// What the rules of this release make of one stored vCon.
struct Seen {
    form: vcon::Form,
    /// Its version, when it was read.
    version: Option<vcon::rules::Version>,
    /// The refusal a store would answer now, as its problem document.
    breaks: Option<Value>,
    /// An encrypted vCon its tenant has no key for.
    unchecked: bool,
    /// The rules the tenant relaxes.
    allow: vcon::rules::Allow,
}

impl Seen {
    fn of(
        config: &Config,
        keys: &Keys,
        tenant: TenantId,
        allow: vcon::rules::Allow,
        kept: &KeptVersion,
        body: &[u8],
    ) -> Seen {
        let limits = vcon::read::Limits::new(config.inflated_limit);
        let found =
            vcon::read::inspect_allowing(body, None, &limits, &config.supported_critical, allow);
        let found = match found {
            Ok(found) => found,
            Err(refused) => {
                return Seen {
                    form: form_of(kept),
                    version: None,
                    breaks: Some(crate::api::rejected(&refused).document()),
                    unchecked: false,
                    allow,
                };
            }
        };
        let mut seen = Seen {
            form: found.form,
            version: Some(found.version),
            breaks: None,
            unchecked: false,
            allow,
        };
        if found.form == vcon::Form::Encrypted {
            match keys.of(tenant) {
                None => seen.unchecked = true,
                Some(key) => match vcon::decrypt::open(
                    body,
                    found.uuid,
                    &*key,
                    &[&vcon::write::A256CbcHs512::new()],
                    &limits,
                    &config.supported_critical,
                    allow,
                ) {
                    Ok(opened) => seen.version = Some(opened.inspection.version),
                    Err(refused) => seen.breaks = Some(crate::api::undecrypted(refused).document()),
                },
            }
        }
        seen
    }

    /// The line for this vCon, None when it needs no attention, after
    /// migrating it when asked and allowed.
    fn report(
        self,
        config: &Config,
        store: &Store,
        kept: &KeptVersion,
        body: &[u8],
        apply: bool,
        counts: &mut Counts,
    ) -> Result<Option<Value>, CommandError> {
        let mut report = json!({
            "uuid": kept.uuid.to_string(),
            "version": kept.version.to_string(),
            "form": self.form.as_str(),
            "vcon": self.version.map(vcon::rules::Version::as_str),
        });
        let object = report.as_object_mut().expect("a JSON object");
        let mut needs = false;
        let (breaks, mut waits) = (self.breaks.is_some(), false);
        if let Some(problem) = self.breaks {
            counts.breaking += 1;
            object.insert("breaks".to_owned(), problem);
            needs = true;
        }
        if self.unchecked {
            counts.unchecked += 1;
            object.insert(
                "unchecked".to_owned(),
                "encrypted, and the configuration gives its tenant no decryption key".into(),
            );
            needs = true;
        }
        let limits = vcon::read::Limits::new(config.inflated_limit);
        if self.form == vcon::Form::Unsigned {
            match vcon::migrate::to_0_5_0(body, &limits, &config.supported_critical) {
                Ok(new) => {
                    counts.to_migrate += 1;
                    needs = true;
                    object.insert("migrates".to_owned(), true.into());
                    waits = true;
                    if apply {
                        let new = updated_now(&new, time::OffsetDateTime::now_utc());
                        match migrate(store, kept, &new, config, self.allow) {
                            Ok(version) => {
                                counts.migrated += 1;
                                waits = false;
                                object.insert("new_version".to_owned(), version.into());
                            }
                            Err(why) => {
                                object.insert("not_applied".to_owned(), why.into());
                            }
                        }
                    }
                }
                // Not 0.4.0: nothing to migrate.
                Err(vcon::migrate::MigrateError::Version(_)) => {}
                Err(why) if self.version == Some(vcon::rules::Version::V0_4_0) => {
                    counts.not_migrated += 1;
                    needs = true;
                    object.insert("migrates".to_owned(), false.into());
                    object.insert("why".to_owned(), why.to_string().into());
                }
                // A vCon the reader refuses, reported under `breaks`.
                Err(_) => {}
            }
        } else if self.version == Some(vcon::rules::Version::V0_4_0) {
            counts.not_migrated += 1;
            needs = true;
            object.insert("migrates".to_owned(), false.into());
            object.insert(
                "why".to_owned(),
                format!(
                    "the vCon is {}: its bytes cannot change, so it is never rewritten",
                    self.form.as_str()
                )
                .into(),
            );
        }
        // A migrated vCon was read again, and keeps every rule now.
        let migrated = object.contains_key("new_version");
        counts.attention += usize::from(waits || (breaks && !migrated));
        Ok(needs.then_some(report))
    }
}

/// Stores `new`, the 0.5.0 rewrite of `kept`, as the vCon's new version,
/// the old one kept as history, with the replace recorded as the
/// command's. The rewrite is read as any stored vCon is first. Answers the
/// new version's id, or why it was not stored.
fn migrate(
    store: &Store,
    kept: &KeptVersion,
    new: &[u8],
    config: &Config,
    allow: vcon::rules::Allow,
) -> Result<String, String> {
    let limits = vcon::read::Limits::new(config.inflated_limit);
    let found = vcon::read::inspect_allowing(new, None, &limits, &config.supported_critical, allow)
        .map_err(|r| format!("the rewrite is refused: {r:?}"))?;
    store
        .replace_by(
            Actor::Cli,
            kept.version,
            &found,
            None,
            new,
            Quota::default(),
        )
        .map(|version| version.to_string())
        .map_err(|e| format!("the rewrite was not stored: {e:?}"))
}

/// The form `kept` was stored in, by its catalog row.
fn form_of(kept: &KeptVersion) -> vcon::Form {
    match kept.form.as_str() {
        "signed" => vcon::Form::Signed,
        "encrypted" => vcon::Form::Encrypted,
        _ => vcon::Form::Unsigned,
    }
}
