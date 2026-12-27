// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The access keys in server.sqlite: made, listed and revoked here, and
//! read by `access` on every request.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{KeyLife, RTx, Slot, TenantError, Tenants, commit};
use crate::access::{self, Scope, Scopes};
use crate::audit::{Action, Actor, Entry};
use crate::backend::KeyRow;
use crate::clock::{from_nanos, nanos};
use crate::ids::{KeyId, TenantId};

/// A key as `list_keys` shows it: never its token or hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub id: KeyId,
    /// None for an operator key.
    pub tenant: Option<TenantId>,
    pub scopes: Scopes,
    pub label: String,
    pub created_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    /// From when the key is refused; None for a key with no expiry.
    pub expires_at: Option<OffsetDateTime>,
    /// The minute of the key's latest accepted request that was written;
    /// None for a key no request has used.
    pub last_used_at: Option<OffsetDateTime>,
}

impl KeyInfo {
    /// The key as the admin API and the command line show it, never its
    /// token: id, tenant (null for an operator key), scopes, label and
    /// times in RFC 3339, with null for a time the key does not have. None
    /// when a time cannot be written so.
    pub fn to_json(&self) -> Option<serde_json::Value> {
        let time = |at: OffsetDateTime| at.format(&Rfc3339).ok();
        let optional = |at: Option<OffsetDateTime>| match at {
            Some(at) => time(at).map(Some),
            None => Some(None),
        };
        Some(serde_json::json!({
            "id": self.id.to_string(),
            "tenant": self.tenant.map(|t| t.to_string()),
            "scopes": self.scopes.names(),
            "label": self.label,
            "created_at": time(self.created_at)?,
            "revoked_at": optional(self.revoked_at)?,
            "expires_at": optional(self.expires_at)?,
            "last_used_at": optional(self.last_used_at)?,
        }))
    }
}

/// A key's row as a list shows it. Scopes or a time that do not read back
/// are damage, not none.
pub(super) fn key_info(row: KeyRow) -> Result<KeyInfo, TenantError> {
    let time = |at| from_nanos(at).ok_or(TenantError::Io);
    Ok(KeyInfo {
        id: row.id,
        tenant: row.tenant,
        scopes: Scopes::parse(&row.scopes).ok_or(TenantError::Io)?,
        label: row.label,
        created_at: time(row.created_at)?,
        revoked_at: row.revoked_at.map(time).transpose()?,
        expires_at: row.expires_at.map(time).transpose()?,
        last_used_at: row.last_used_at.map(time).transpose()?,
    })
}

/// A key just made. Its token is shown this once and never stored.
#[derive(Debug)]
pub struct NewKey {
    pub id: KeyId,
    pub token: String,
    /// From when the key is refused; None for a key with no expiry.
    pub expires_at: Option<OffsetDateTime>,
}

impl NewKey {
    /// The key as the answer that makes it shows it: its id, its token
    /// and its expiry in RFC 3339, or null for no expiry. None when the
    /// time cannot be written so.
    pub fn to_json(&self) -> Option<serde_json::Value> {
        let expires_at = match self.expires_at {
            Some(at) => Some(at.format(&Rfc3339).ok()?),
            None => None,
        };
        Some(serde_json::json!({
            "id": self.id.to_string(),
            "token": self.token,
            "expires_at": expires_at,
        }))
    }
}

/// A key as `access` checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredKey {
    pub(crate) hash: Vec<u8>,
    pub(crate) tenant: Option<TenantId>,
    pub(crate) scopes: Scopes,
    pub(crate) revoked: bool,
    pub(crate) expires_at: Option<i64>,
    pub(crate) last_used_at: Option<i64>,
    /// The registry's clock in the read of the key ([`Tenants::now_in`]):
    /// the time its expiry is judged by and its use is noted at, so that
    /// every server judges a key by the clock its expiry was counted on.
    pub(crate) read_at: i64,
}

impl Tenants {
    /// Counts a failed check of a token. A known key's failures are
    /// counted under its id in its tenant's log, or the admin log for an
    /// operator key or a tenant whose log cannot be opened. Any other
    /// failure is counted with no actor in the admin log, so tokens made up
    /// one after another share a record. A failure to count leaves the
    /// request refused all the same.
    pub(crate) fn count_auth_failure(&self, known: Option<(KeyId, Option<TenantId>)>) {
        self.count_refusal(Action::AuthFailed, 401, known);
    }

    /// Counts a valid key refused by a listener that serves the other
    /// kind of key, where [`Tenants::count_auth_failure`] counts a failed
    /// check: under the key's id, in its tenant's log, or the admin log for
    /// an operator key or a tenant whose log cannot be opened.
    pub(crate) fn count_wrong_listener(&self, key: KeyId, tenant: Option<TenantId>) {
        self.count_refusal(Action::WrongListener, 403, Some((key, tenant)));
    }

    /// Counts one time that a listener found every one of its places held
    /// (`limits.connections`), in the admin log: action `listener_full`,
    /// no actor, the listener's configuration key (`listen` or
    /// `operator.listen`) as the target, and no status: the record is of
    /// a listener's state and answers no request. A failure to count changes
    /// nothing for the listener.
    pub(crate) fn count_listener_full(&self, listener: &str) {
        let _ = self.count_admin(&Entry {
            actor: Actor::Unparsed,
            action: Action::ListenerFull,
            target: Some(listener.to_owned()),
            version: None,
            status: crate::audit::NO_ANSWER,
        });
    }

    /// Counts one report of a content-security-policy violation sent to
    /// the console, in the admin log: action `csp_report`, no actor (a
    /// browser sends a report with no key), no target, and the status that
    /// answered it. Nothing of the report is kept. A failure to count
    /// changes nothing for the sender.
    pub(crate) fn count_csp_report(&self, status: u16) {
        let _ = self.count_admin(&Entry {
            actor: Actor::Unparsed,
            action: Action::CspReport,
            target: None,
            version: None,
            status,
        });
    }

    /// Counts the reports the listener refused in the minute of `minute`
    /// because it had taken its number for that minute
    /// (`limits.csp_reports`): `refused` of them, in one write, as action
    /// `csp_report` with status 429.
    pub(crate) fn count_csp_refused(&self, minute: time::OffsetDateTime, refused: u64) {
        let entry = Entry {
            actor: Actor::Unparsed,
            action: Action::CspReport,
            target: None,
            version: None,
            status: 429,
        };
        let _ = self.count_admin_many(&entry, minute, refused);
    }

    /// Counts a request refused before any route saw it, as `action` with
    /// `status`.
    fn count_refusal(&self, action: Action, status: u16, known: Option<(KeyId, Option<TenantId>)>) {
        let entry = |actor| Entry {
            actor,
            action,
            target: None,
            version: None,
            status,
        };
        if let Some((id, Some(tenant))) = known
            && self
                .store(tenant)
                .is_ok_and(|store| store.count(&entry(Actor::Key(id))).is_ok())
        {
            return;
        }
        let actor = known.map_or(Actor::Unparsed, |(id, _)| Actor::Key(id));
        let _ = self.count_admin(&entry(actor));
    }

    /// The key with this id, read afresh on every call, so a revocation
    /// counts from the next request. Nothing is recorded here; `access`
    /// records the outcome.
    pub(crate) fn stored_key(&self, id: KeyId) -> Result<Option<StoredKey>, TenantError> {
        let (row, read_at) = {
            let mut tx = self.registry.snapshot()?;
            let row = tx.key(id)?;
            // After the row: the begin's batch took the reading, in the
            // round trip of the row's read.
            let read_at = self.now_in(tx.as_mut())?;
            (row, read_at)
        };
        row.map(|row| {
            Ok(StoredKey {
                hash: row.token_hash,
                tenant: row.tenant,
                // Scopes that do not read back are damage, not none.
                scopes: Scopes::parse(&row.scopes).ok_or(TenantError::Io)?,
                revoked: row.revoked_at.is_some(),
                expires_at: row.expires_at,
                last_used_at: row.last_used_at,
                read_at,
            })
        })
        .transpose()
    }

    /// Makes a key with the default life, as [`Tenants::create_key_for`]
    /// makes one with [`KeyLife::Default`].
    pub fn create_key(
        &self,
        who: Actor,
        tenant: Option<TenantId>,
        scopes: Scopes,
        label: &str,
    ) -> Result<NewKey, TenantError> {
        self.create_key_for(who, tenant, scopes, label, KeyLife::Default)
    }

    /// Makes a key. A tenant key holds any of write, read, delete, legal,
    /// audit and tenant_admin; a key with no tenant is an operator key,
    /// holds admin, metrics or inventory alone, and only the command line may
    /// make one. The key expires as `life` says; a life the key cannot have
    /// is refused after its scopes and its label are.
    pub fn create_key_for(
        &self,
        who: Actor,
        tenant: Option<TenantId>,
        scopes: Scopes,
        label: &str,
        life: KeyLife,
    ) -> Result<NewKey, TenantError> {
        let entry = |status, target: Option<String>| Entry {
            actor: who,
            action: Action::KeyCreate,
            target,
            version: None,
            status,
        };
        let shape = match tenant {
            None if who != Actor::Cli => Some((403, TenantError::CliOnly)),
            None if ![Scope::Admin, Scope::Metrics, Scope::Inventory]
                .iter()
                .any(|alone| scopes == Scopes::of(&[*alone])) =>
            {
                Some((422, TenantError::BadScopes))
            }
            Some(_)
                if scopes.is_empty()
                    || Scope::ALL
                        .iter()
                        .any(|s| s.of_operator() && scopes.contains(*s)) =>
            {
                Some((422, TenantError::BadScopes))
            }
            _ => None,
        };
        let expires_at = life.expires_at(nanos(self.clock.now()), self.no_expiry_allowed());
        let shape = shape
            .or((!super::good_name(label)).then_some((422, TenantError::BadLabel)))
            .or(expires_at.err().map(|refused| (422, refused)));
        let closing = tenant.is_some_and(|t| matches!(self.stores().get(&t), Some(Slot::Closing)));
        let mut tx = self.registry.immediate()?;
        let refused = match (shape, tenant) {
            (Some(refused), _) => Some(refused),
            (None, Some(t)) if tx.tenant(t)?.is_none() => Some((404, TenantError::NotFound)),
            (None, Some(_)) if closing => Some((503, TenantError::Closing)),
            _ => None,
        };
        if let Some((status, error)) = refused {
            self.record(&mut tx, &entry(status, tenant.map(|t| t.to_string())))?;
            commit(tx)?;
            return Err(error);
        }
        let new = self.insert_key(&mut tx, tenant, scopes, label, life)?;
        let made = entry(201, Some(new.id.to_string()));
        self.record(&mut tx, &made)?;
        // The copy opens the tenant's Store, which reads the registry.
        commit(tx)?;
        if let Some(t) = tenant {
            self.copy_to_tenant(t, &made)?;
        }
        Ok(new)
    }

    /// Writes the row of a new key, made now, and gives its id and token.
    /// Whether the key may be made is its caller's rule, but for its life:
    /// a life the key cannot have is [`TenantError::BadExpiry`] here, with
    /// nothing written.
    pub(super) fn insert_key(
        &self,
        tx: &mut RTx<'_>,
        tenant: Option<TenantId>,
        scopes: Scopes,
        label: &str,
        life: KeyLife,
    ) -> Result<NewKey, TenantError> {
        // The expiry is judged at each request, on whichever server takes
        // it, by the registry's clock: it is counted from that clock.
        let now = self.now_in(tx.as_mut())?;
        let expires_at = life.expires_at(now, self.no_expiry_allowed())?;
        let (id, token) = access::new_token();
        tx.insert_key(&KeyRow {
            id,
            tenant,
            token_hash: access::token_hash(&token).to_vec(),
            scopes: scopes.to_string(),
            label: label.to_owned(),
            created_at: now,
            revoked_at: None,
            expires_at,
            last_used_at: None,
        })?;
        Ok(NewKey {
            id,
            token,
            expires_at: expires_at
                .map(|at| from_nanos(at).ok_or(TenantError::Io))
                .transpose()?,
        })
    }

    /// The keys of one tenant, or with None every key, oldest first.
    pub fn list_keys(
        &self,
        who: Actor,
        tenant: Option<TenantId>,
    ) -> Result<Vec<KeyInfo>, TenantError> {
        let entry = |status| Entry {
            actor: who,
            action: Action::KeyList,
            target: tenant.map(|t| t.to_string()),
            version: None,
            status,
        };
        let mut tx = self.registry.immediate()?;
        if let Some(t) = tenant
            && tx.tenant(t)?.is_none()
        {
            self.record(&mut tx, &entry(404))?;
            commit(tx)?;
            return Err(TenantError::NotFound);
        }
        let keys = tx
            .keys(tenant)?
            .into_iter()
            .map(key_info)
            .collect::<Result<Vec<_>, TenantError>>()?;
        self.record(&mut tx, &entry(200))?;
        commit(tx)?;
        Ok(keys)
    }

    /// Whether key `id` is revoked: None for a key the registry does not
    /// hold. Read for the server's own use and recorded nowhere, as
    /// `audit erasures-missing` reads what a restore undid.
    pub fn key_revoked(&self, id: KeyId) -> Result<Option<bool>, TenantError> {
        let row = self.registry.snapshot()?.key(id)?;
        Ok(row.map(|row| row.revoked_at.is_some()))
    }

    /// Revokes a key; revoking it again changes nothing.
    pub fn revoke_key(&self, who: Actor, id: KeyId) -> Result<(), TenantError> {
        let mut tx = self.registry.immediate()?;
        // The key's tenant, if the key is known: None for an operator key.
        let found = tx.key(id)?.map(|row| row.tenant);
        if found.is_some() {
            tx.revoke_key(id, nanos(self.clock.now()))?;
        }
        let entry = Entry {
            actor: who,
            action: Action::KeyRevoke,
            target: Some(id.to_string()),
            version: None,
            status: if found.is_some() { 204 } else { 404 },
        };
        self.record(&mut tx, &entry)?;
        // The copy opens the tenant's Store, which reads the registry.
        commit(tx)?;
        match found {
            None => Err(TenantError::NotFound),
            Some(Some(t)) => self.copy_to_tenant(t, &entry),
            Some(None) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::types::Value as Sql;
    use time::macros::datetime;

    use super::*;
    use crate::access::{self, Scope};
    use crate::tenants::Removal;
    use crate::tenants::tests::{Fixture, fixture};

    fn vcon_scopes() -> Scopes {
        Scopes::of(&[Scope::Write, Scope::Read])
    }

    fn admin() -> Scopes {
        Scopes::of(&[Scope::Admin])
    }

    fn tenant(f: &Fixture, name: &str) -> TenantId {
        f.tenants.create(Actor::Cli, name, None).expect("made")
    }

    /// Every value in the key's row, as SQLite holds it.
    fn row(f: &Fixture, id: KeyId) -> Vec<Sql> {
        let conn = f.conn();
        let mut stmt = conn
            .prepare("SELECT * FROM api_key WHERE id = ?1")
            .expect("prepare");
        let columns = stmt.column_count();
        stmt.query_row([id.bytes()], |r| {
            (0..columns).map(|i| r.get::<_, Sql>(i)).collect()
        })
        .expect("a row")
    }

    fn holds(value: &Sql, needle: &[u8]) -> bool {
        let bytes: &[u8] = match value {
            Sql::Text(t) => t.as_bytes(),
            Sql::Blob(b) => b,
            _ => return false,
        };
        bytes.windows(needle.len()).any(|w| w == needle)
    }

    fn revoked_at(f: &Fixture, id: KeyId) -> Option<i64> {
        f.conn()
            .query_row(
                "SELECT revoked_at FROM api_key WHERE id = ?1",
                [id.bytes()],
                |r| r.get(0),
            )
            .expect("a row")
    }

    #[test]
    fn a_key_is_stored_as_its_hash_and_its_token_is_shown_once() {
        let f = fixture();
        let t = tenant(&f, "acme");
        let key = f
            .tenants
            .create_key(Actor::Cli, Some(t), vcon_scopes(), "ingest")
            .expect("made");
        assert_eq!(access::parse(&key.token), Ok(key.id));
        let secret = &key.token[21..];
        let values = row(&f, key.id);
        for value in &values {
            assert!(!holds(value, key.token.as_bytes()), "the token is stored");
            assert!(!holds(value, secret.as_bytes()), "the secret is stored");
        }
        let hash: Vec<u8> = f
            .conn()
            .query_row(
                "SELECT token_hash FROM api_key WHERE id = ?1",
                [key.id.bytes()],
                |r| r.get(0),
            )
            .expect("a row");
        assert_eq!(hash, access::token_hash(&key.token));
        let made = f.admin_records("key_create");
        assert_eq!(made.len(), 1);
        assert_eq!(made[0]["actor"], "cli");
        assert_eq!(made[0]["target"], key.id.to_string());
        assert_eq!(made[0]["status"], 201);
    }

    #[test]
    fn a_key_is_known_as_revoked_only_after_it_was() {
        let f = fixture();
        let t = tenant(&f, "acme");
        let make = |name| {
            f.tenants
                .create_key(Actor::Cli, Some(t), vcon_scopes(), name)
                .expect("made")
                .id
        };
        let (kept, gone) = (make("kept"), make("gone"));
        assert_eq!(f.tenants.key_revoked(gone), Ok(Some(false)), "a live key");
        f.tenants.revoke_key(Actor::Cli, gone).expect("revoked");
        assert_eq!(f.tenants.key_revoked(gone), Ok(Some(true)), "revoked");
        assert_eq!(f.tenants.key_revoked(kept), Ok(Some(false)), "the other");
        assert_eq!(
            f.tenants.key_revoked(KeyId::generate()),
            Ok(None),
            "a key the registry never had"
        );
    }

    #[test]
    fn an_operator_key_holds_only_admin_and_only_the_command_line_makes_one() {
        let f = fixture();
        let key = f
            .tenants
            .create_key(Actor::Cli, None, admin(), "operator")
            .expect("made");
        let listed = f.tenants.list_keys(Actor::Cli, None).expect("listed");
        assert_eq!(listed[0].id, key.id);
        assert_eq!(listed[0].tenant, None);
        assert_eq!(listed[0].scopes, admin());

        let api = Actor::Key(key.id);
        assert_eq!(
            f.tenants.create_key(api, None, admin(), "another").err(),
            Some(TenantError::CliOnly)
        );
        for scopes in [
            Scopes::of(&[]),
            Scopes::of(&[Scope::Admin, Scope::Read]),
            Scopes::of(&[Scope::Admin, Scope::Metrics]),
            vcon_scopes(),
        ] {
            assert_eq!(
                f.tenants.create_key(Actor::Cli, None, scopes, "x").err(),
                Some(TenantError::BadScopes),
                "{scopes}"
            );
        }
        let statuses: Vec<_> = f
            .admin_records("key_create")
            .into_iter()
            .map(|r| r["status"].clone())
            .collect();
        assert_eq!(
            statuses,
            [201, 403, 422, 422, 422, 422],
            "each try recorded"
        );
        assert_eq!(
            f.tenants.list_keys(Actor::Cli, None).map(|k| k.len()),
            Ok(1)
        );
    }

    #[test]
    fn a_tenant_key_may_hold_tenant_admin_alone_or_with_the_others() {
        let f = fixture();
        let t = tenant(&f, "acme");
        for scopes in [
            Scopes::of(&[Scope::TenantAdmin]),
            Scopes::of(&[Scope::Read, Scope::TenantAdmin]),
            Scopes::of(&[
                Scope::Write,
                Scope::Read,
                Scope::Delete,
                Scope::Legal,
                Scope::Audit,
                Scope::TenantAdmin,
            ]),
        ] {
            let key = f
                .tenants
                .create_key(Actor::Cli, Some(t), scopes, "admin")
                .unwrap_or_else(|e| panic!("{scopes}: {e:?}"));
            let listed = f.tenants.list_keys(Actor::Cli, Some(t)).expect("listed");
            let row = listed.iter().find(|k| k.id == key.id).expect("the new key");
            assert_eq!(row.scopes, scopes, "the scopes read back");
        }
    }

    /// A scraper's key: an operator key that holds metrics and nothing
    /// else, made by the command line only.
    #[test]
    fn an_operator_key_may_hold_metrics_alone() {
        let f = fixture();
        let metrics = Scopes::of(&[Scope::Metrics]);
        let key = f
            .tenants
            .create_key(Actor::Cli, None, metrics, "scraper")
            .expect("made");
        let listed = f.tenants.list_keys(Actor::Cli, None).expect("listed");
        assert_eq!(listed[0].id, key.id, "the new key is listed");
        assert_eq!(listed[0].scopes, metrics, "with metrics alone");
        assert_eq!(
            f.tenants
                .create_key(Actor::Key(key.id), None, metrics, "another")
                .err(),
            Some(TenantError::CliOnly),
            "only the command line makes an operator key"
        );
        for scopes in [
            Scopes::of(&[Scope::Metrics, Scope::Read]),
            Scopes::of(&[Scope::Metrics, Scope::TenantAdmin]),
        ] {
            assert_eq!(
                f.tenants.create_key(Actor::Cli, None, scopes, "x").err(),
                Some(TenantError::BadScopes),
                "{scopes}"
            );
        }
    }

    /// A fleet's key: an operator key that holds inventory and nothing
    /// else, made by the command line only.
    #[test]
    fn an_operator_key_may_hold_inventory_alone() {
        let f = fixture();
        let inventory = Scopes::of(&[Scope::Inventory]);
        let key = f
            .tenants
            .create_key(Actor::Cli, None, inventory, "fleet")
            .expect("made");
        let listed = f.tenants.list_keys(Actor::Cli, None).expect("listed");
        assert_eq!(listed[0].id, key.id, "the new key is listed");
        assert_eq!(listed[0].scopes, inventory, "with inventory alone");
        assert_eq!(
            f.tenants
                .create_key(Actor::Key(key.id), None, inventory, "another")
                .err(),
            Some(TenantError::CliOnly),
            "only the command line makes an operator key"
        );
        for scopes in [
            Scopes::of(&[Scope::Inventory, Scope::Admin]),
            Scopes::of(&[Scope::Inventory, Scope::Metrics]),
            Scopes::of(&[Scope::Inventory, Scope::Read]),
        ] {
            assert_eq!(
                f.tenants.create_key(Actor::Cli, None, scopes, "x").err(),
                Some(TenantError::BadScopes),
                "{scopes}: inventory is held alone"
            );
        }
        let t = tenant(&f, "acme");
        assert_eq!(
            f.tenants
                .create_key(Actor::Cli, Some(t), inventory, "x")
                .err(),
            Some(TenantError::BadScopes),
            "a tenant key never holds inventory"
        );
    }

    #[test]
    fn an_operator_key_never_holds_tenant_admin() {
        let f = fixture();
        for scopes in [
            Scopes::of(&[Scope::TenantAdmin]),
            Scopes::of(&[Scope::Admin, Scope::TenantAdmin]),
        ] {
            assert_eq!(
                f.tenants.create_key(Actor::Cli, None, scopes, "x").err(),
                Some(TenantError::BadScopes),
                "{scopes}"
            );
        }
        assert_eq!(
            f.tenants.list_keys(Actor::Cli, None).map(|k| k.len()),
            Ok(0),
            "no operator key was made"
        );
    }

    #[test]
    fn tenant_admin_does_not_let_a_tenant_key_hold_admin() {
        let f = fixture();
        let t = tenant(&f, "acme");
        assert_eq!(
            f.tenants
                .create_key(
                    Actor::Cli,
                    Some(t),
                    Scopes::of(&[Scope::TenantAdmin, Scope::Admin]),
                    "x"
                )
                .err(),
            Some(TenantError::BadScopes),
            "admin stays an operator key's"
        );
    }

    #[test]
    fn a_tenant_key_holds_only_vcon_scopes() {
        let f = fixture();
        let t = tenant(&f, "acme");
        for scopes in [
            Scopes::of(&[]),
            admin(),
            Scopes::of(&[Scope::Write, Scope::Admin]),
            Scopes::of(&[Scope::Metrics]),
            Scopes::of(&[Scope::Read, Scope::Metrics]),
        ] {
            assert_eq!(
                f.tenants.create_key(Actor::Cli, Some(t), scopes, "x").err(),
                Some(TenantError::BadScopes),
                "{scopes}"
            );
        }
        let all = Scopes::of(&[
            Scope::Write,
            Scope::Read,
            Scope::Delete,
            Scope::Legal,
            Scope::Audit,
        ]);
        assert!(
            f.tenants
                .create_key(Actor::Cli, Some(t), all, "all")
                .is_ok()
        );
    }

    #[test]
    fn a_key_for_an_unknown_or_closing_tenant_is_refused() {
        let f = fixture();
        let unknown = TenantId::generate();
        assert_eq!(
            f.tenants
                .create_key(Actor::Cli, Some(unknown), vcon_scopes(), "x")
                .err(),
            Some(TenantError::NotFound)
        );
        let t = tenant(&f, "acme");
        f.tenants.drain(t).expect("drains");
        assert_eq!(
            f.tenants
                .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
                .err(),
            Some(TenantError::Closing)
        );
        let refused = f.admin_records("key_create");
        assert_eq!(refused[0]["status"], 404);
        assert_eq!(refused[0]["target"], unknown.to_string());
        assert_eq!(refused[1]["status"], 503);
        assert_eq!(f.count_keys(), 0);
    }

    #[test]
    fn a_key_whose_record_fails_is_not_made() {
        let f = fixture();
        let t = tenant(&f, "acme");
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants
                .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
                .err(),
            Some(TenantError::AuditFailed)
        );
        assert_eq!(f.count_keys(), 0);
    }

    #[test]
    fn keys_are_listed_per_tenant_or_all_oldest_first() {
        let f = fixture();
        let (a, b) = (tenant(&f, "a"), tenant(&f, "b"));
        let first = f
            .tenants
            .create_key(Actor::Cli, Some(a), vcon_scopes(), "first")
            .expect("made");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        let other = f
            .tenants
            .create_key(Actor::Cli, Some(b), vcon_scopes(), "other")
            .expect("made");
        f.clock.set(datetime!(2026-10-23 14:00 UTC));
        let second = f
            .tenants
            .create_key(Actor::Cli, Some(a), Scopes::of(&[Scope::Legal]), "second")
            .expect("made");
        f.tenants
            .revoke_key(Actor::Cli, second.id)
            .expect("revoked");

        let a_keys = f.tenants.list_keys(Actor::Cli, Some(a)).expect("listed");
        assert_eq!(
            a_keys,
            [
                KeyInfo {
                    id: first.id,
                    tenant: Some(a),
                    scopes: vcon_scopes(),
                    label: "first".to_owned(),
                    created_at: datetime!(2026-10-23 12:00 UTC),
                    revoked_at: None,
                    expires_at: Some(datetime!(2027-01-21 12:00 UTC)),
                    last_used_at: None,
                },
                KeyInfo {
                    id: second.id,
                    tenant: Some(a),
                    scopes: Scopes::of(&[Scope::Legal]),
                    label: "second".to_owned(),
                    created_at: datetime!(2026-10-23 14:00 UTC),
                    revoked_at: Some(datetime!(2026-10-23 14:00 UTC)),
                    expires_at: Some(datetime!(2027-01-21 14:00 UTC)),
                    last_used_at: None,
                },
            ]
        );
        let all: Vec<KeyId> = f
            .tenants
            .list_keys(Actor::Cli, None)
            .expect("listed")
            .into_iter()
            .map(|k| k.id)
            .collect();
        assert_eq!(all, [first.id, other.id, second.id]);
        assert_eq!(
            f.tenants
                .list_keys(Actor::Cli, Some(TenantId::generate()))
                .err(),
            Some(TenantError::NotFound)
        );
        let lists = f.admin_records("key_list");
        let statuses: Vec<_> = lists.iter().map(|r| r["status"].clone()).collect();
        assert_eq!(statuses, [200, 200, 404]);
        assert_eq!(lists[0]["target"], a.to_string());
        assert_eq!(lists[1]["target"], serde_json::Value::Null);
    }

    #[test]
    fn a_stored_scope_that_does_not_read_back_is_damage() {
        let f = fixture();
        let t = tenant(&f, "acme");
        let key = f
            .tenants
            .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
            .expect("made");
        f.conn()
            .execute(
                "UPDATE api_key SET scopes = 'owner' WHERE id = ?1",
                [key.id.bytes()],
            )
            .expect("damage");
        assert_eq!(
            f.tenants.list_keys(Actor::Cli, None).err(),
            Some(TenantError::Io)
        );
    }

    #[test]
    fn a_key_is_revoked_once_and_an_unknown_one_is_not_found() {
        let f = fixture();
        let t = tenant(&f, "acme");
        let key = f
            .tenants
            .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
            .expect("made");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        f.tenants.revoke_key(Actor::Cli, key.id).expect("revoked");
        let first = revoked_at(&f, key.id);
        assert_eq!(
            first,
            Some(crate::clock::nanos(datetime!(2026-10-23 13:00 UTC))),
            "revoked at the time of the revocation"
        );
        f.clock.set(datetime!(2026-10-23 14:00 UTC));
        f.tenants
            .revoke_key(Actor::Cli, key.id)
            .expect("again, no change");
        assert_eq!(revoked_at(&f, key.id), first, "the first time stands");
        let unknown = KeyId::generate();
        assert_eq!(
            f.tenants.revoke_key(Actor::Cli, unknown),
            Err(TenantError::NotFound)
        );
        let records = f.admin_records("key_revoke");
        let statuses: Vec<_> = records.iter().map(|r| r["status"].clone()).collect();
        assert_eq!(statuses, [204, 204, 404]);
        assert_eq!(records[0]["target"], key.id.to_string());
        assert_eq!(records[2]["target"], unknown.to_string());
    }

    fn tenant_records(f: &Fixture, t: TenantId, action: &str) -> Vec<serde_json::Value> {
        crate::audit::testing::exported(&f.tenant_catalog(t), None)
            .into_iter()
            .filter(|r| r["action"] == action)
            .collect()
    }

    #[test]
    fn a_tenant_key_made_or_revoked_is_recorded_in_its_tenants_log_too() {
        let f = fixture();
        let t = tenant(&f, "acme");
        let key = f
            .tenants
            .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
            .expect("made");
        f.tenants.revoke_key(Actor::Cli, key.id).expect("revoked");
        let made = tenant_records(&f, t, "key_create");
        assert_eq!(made.len(), 1);
        assert_eq!(made[0]["actor"], "cli");
        assert_eq!(made[0]["target"], key.id.to_string());
        assert_eq!(made[0]["status"], 201);
        let revoked = tenant_records(&f, t, "key_revoke");
        assert_eq!(revoked.len(), 1);
        assert_eq!(revoked[0]["target"], key.id.to_string());
        assert_eq!(revoked[0]["status"], 204);

        let operator = f
            .tenants
            .create_key(Actor::Cli, None, admin(), "op")
            .expect("made");
        f.tenants
            .revoke_key(Actor::Cli, operator.id)
            .expect("revoked");
        assert_eq!(tenant_records(&f, t, "key_create").len(), 1, "only its own");
        let refused = f
            .tenants
            .create_key(Actor::Cli, Some(t), admin(), "x")
            .err();
        assert_eq!(refused, Some(TenantError::BadScopes));
        assert_eq!(
            tenant_records(&f, t, "key_create").len(),
            1,
            "a refusal stays in the admin log"
        );
    }

    /// The change commits with its admin record; a failed copy in the
    /// tenant's log leaves it standing and answers AuditFailed.
    #[test]
    fn a_key_change_whose_tenant_copy_fails_stands() {
        let f = fixture();
        let t = tenant(&f, "acme");
        f.tenant_catalog(t)
            .execute_batch(
                "CREATE TRIGGER dead BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants
                .create_key(Actor::Cli, Some(t), vcon_scopes(), "x")
                .err(),
            Some(TenantError::AuditFailed)
        );
        let keys = f.tenants.list_keys(Actor::Cli, Some(t)).expect("listed");
        assert_eq!(keys.len(), 1, "the key stands");
        assert_eq!(
            f.tenants.revoke_key(Actor::Cli, keys[0].id),
            Err(TenantError::AuditFailed)
        );
        assert!(
            revoked_at(&f, keys[0].id).is_some(),
            "the revocation stands"
        );
    }

    #[test]
    fn removing_a_tenant_revokes_its_keys_in_the_same_transaction() {
        let f = fixture();
        let (a, b) = (tenant(&f, "a"), tenant(&f, "b"));
        let mine: Vec<KeyId> = (0..2)
            .map(|_| {
                f.tenants
                    .create_key(Actor::Cli, Some(a), vcon_scopes(), "a")
                    .expect("made")
                    .id
            })
            .collect();
        let theirs = f
            .tenants
            .create_key(Actor::Cli, Some(b), vcon_scopes(), "b")
            .expect("made")
            .id;
        let operator = f
            .tenants
            .create_key(Actor::Cli, None, admin(), "op")
            .expect("made")
            .id;

        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 WHEN NEW.action = 'tenant_remove'
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants.remove(Actor::Cli, a, Removal::Empty),
            Err(TenantError::AuditFailed)
        );
        for id in &mine {
            assert_eq!(
                revoked_at(&f, *id),
                None,
                "a failed removal revokes nothing"
            );
        }
        f.conn()
            .execute_batch("DROP TRIGGER no_audit")
            .expect("drop trigger");

        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        f.tenants
            .remove(Actor::Cli, a, Removal::Empty)
            .expect("removed");
        let at = crate::clock::nanos(datetime!(2026-10-23 13:00 UTC));
        for id in &mine {
            assert_eq!(revoked_at(&f, *id), Some(at));
        }
        assert_eq!(revoked_at(&f, theirs), None);
        assert_eq!(revoked_at(&f, operator), None);
    }

    // A listener that is full.

    #[test]
    fn a_full_listener_is_counted_in_the_admin_log_under_its_configuration_key() {
        let f = fixture();
        f.tenants.count_listener_full("listen");
        let counted = f.admin_records("listener_full");
        assert_eq!(counted.len(), 1, "{counted:?}");
        assert_eq!(counted[0]["actor"], "", "no caller: none was taken");
        assert_eq!(counted[0]["target"], "listen", "the listener's key");
        assert_eq!(
            counted[0]["status"],
            serde_json::Value::Null,
            "no status: a listener that filled answered no request"
        );
        assert_eq!(counted[0]["count"], 1, "one time");
    }

    #[test]
    fn the_times_a_listener_was_full_in_one_minute_share_a_record() {
        let f = fixture();
        for _ in 0..7 {
            f.tenants.count_listener_full("listen");
        }
        let counted = f.admin_records("listener_full");
        assert_eq!(counted.len(), 1, "one record for the minute: {counted:?}");
        assert_eq!(counted[0]["count"], 7, "seven times");
        assert_eq!(counted[0]["at"], "2026-10-23T12:00:00Z", "the minute");
    }

    #[test]
    fn a_listener_full_in_another_minute_has_another_record() {
        let f = fixture();
        f.tenants.count_listener_full("listen");
        f.clock.set(datetime!(2026-10-23 12:01:30 UTC));
        f.tenants.count_listener_full("listen");
        f.tenants.count_listener_full("listen");
        let counts: Vec<_> = f
            .admin_records("listener_full")
            .iter()
            .map(|r| (r["at"].clone(), r["count"].clone()))
            .collect();
        assert_eq!(
            counts,
            [
                ("2026-10-23T12:00:00Z".into(), 1.into()),
                ("2026-10-23T12:01:00Z".into(), 2.into()),
            ],
            "a record for each minute"
        );
    }

    #[test]
    fn each_listener_has_a_record_of_its_own() {
        let f = fixture();
        f.tenants.count_listener_full("listen");
        f.tenants.count_listener_full("operator.listen");
        f.tenants.count_listener_full("operator.listen");
        let mut counts: Vec<_> = f
            .admin_records("listener_full")
            .iter()
            .map(|r| {
                (
                    r["target"].as_str().expect("a target").to_owned(),
                    r["count"].as_u64().expect("a count"),
                )
            })
            .collect();
        counts.sort();
        assert_eq!(
            counts,
            [("listen".to_owned(), 1), ("operator.listen".to_owned(), 2)],
            "each under its own key"
        );
    }

    #[test]
    fn a_full_listener_is_in_no_tenants_log() {
        let f = fixture();
        let t = tenant(&f, "acme");
        f.tenants.count_listener_full("listen");
        assert_eq!(
            tenant_records(&f, t, "listener_full"),
            Vec::<serde_json::Value>::new(),
            "the listener is the server's, not a tenant's"
        );
    }

    #[test]
    fn a_count_that_cannot_be_written_is_passed_over() {
        let f = fixture();
        f.conn()
            .execute_batch(
                "CREATE TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END",
            )
            .expect("a trigger");
        // Nothing to assert on but that the call returns.
        f.tenants.count_listener_full("listen");
        f.conn()
            .execute_batch("DROP TRIGGER no_audit")
            .expect("drop trigger");
        assert_eq!(f.admin_records("listener_full").len(), 0, "none written");
        f.tenants.count_listener_full("listen");
        assert_eq!(f.admin_records("listener_full").len(), 1, "and the next is");
    }

    impl Fixture {
        fn count_keys(&self) -> i64 {
            self.conn()
                .query_row("SELECT count(*) FROM api_key", [], |r| r.get(0))
                .expect("count")
        }
    }
}
