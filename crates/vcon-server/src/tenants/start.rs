// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! When start-up recovery may run. Recovery removes what no row names: a
//! tenant's space with no row in the registry, an object with no row in
//! the tenant's catalog. That is a crash's leftover only where the
//! registry and the catalog are the newest there were. Where one was put
//! back from an older copy, it is what was stored since, and putting the
//! newest copy back later would name objects that are gone. So the process
//! that holds the data opens it without recovery, looks at how it stands
//! against the audit anchor file and the newest server checkpoint, and
//! recovers only what is whole.

use std::path::Path;
use std::sync::Arc;

use super::{OpenFailure, RegistryError, Slot, Taker, TenantError, Tenants, root_wrap};
use crate::audit::server::Standing;
use crate::backend::{Catalogs, ObjectPlace};
use crate::clock::Clock;
use crate::fs::Fs;
use crate::ids::TenantId;
use crate::key_wrap::Root;
use crate::store::Store;

/// When the start-up recovery of a Store this process opens runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecoverStores {
    /// Not yet: the start is still looking at what it opened.
    NotYet,
    /// Before the Store is handed out, unless the start refused the tenant.
    Served,
    /// Before the Store is handed out, when the tenant's log is whole
    /// against the newest server checkpoint. For a command that runs alone:
    /// it does not read every tenant as a start does, so each is looked at
    /// as it is opened.
    IfWhole,
}

impl Tenants {
    /// Opens the registry as [`Tenants::open_in`] does, with no recovery
    /// yet, of the registry or of any Store: [`Tenants::recover_start`] or
    /// [`Tenants::recover_alone`] runs it, once the caller has looked at
    /// what was opened.
    pub(crate) fn open_unrecovered_in(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        objects: ObjectPlace,
        catalogs: &Catalogs,
    ) -> Result<Tenants, RegistryError> {
        let tenants = Tenants::opened(
            dir,
            root_wrap(dir, root.into(), catalogs)?,
            fs,
            clock,
            false,
            objects,
            catalogs,
        )?;
        tenants.set_recover_stores(RecoverStores::NotYet);
        Ok(tenants)
    }

    /// The recovery of a server's start, after its checks
    /// ([`Tenants::audit_start`]) found the registry whole and refused the
    /// tenants that are not: the registry's, then that of each Store the
    /// checks left open. A Store closed since recovers when it is opened
    /// next, by a request or by the first sweep. A refused tenant's does
    /// not recover.
    pub(crate) fn recover_start(&self) -> Result<(), RegistryError> {
        let Some(writers) = self.recovery else {
            return Ok(());
        };
        self.recover(writers).map_err(RegistryError::Recovery)?;
        self.set_recover_stores(RecoverStores::Served);
        let due: Vec<TenantId> = self
            .stores()
            .iter()
            .filter_map(|(id, slot)| match slot {
                Slot::Open {
                    recovery_due: true, ..
                } => Some(*id),
                Slot::Open { .. } | Slot::Closing => None,
            })
            .collect();
        for id in due {
            self.taken(id, Taker::Job)
                .map_err(|e| RegistryError::Recovery(e.into()))?;
        }
        Ok(())
    }

    /// The recovery of a command that runs alone: the registry's, unless
    /// the anchor file at `anchor` says that the registry is not the newest
    /// there was, and from here on each Store's as it is opened
    /// ([`RecoverStores::IfWhole`]). The command goes on either way: what
    /// is not recovered now is recovered by a later start.
    pub(crate) fn recover_alone(&self, anchor: Option<&Path>) -> Result<(), RegistryError> {
        let Some(writers) = self.recovery else {
            return Ok(());
        };
        if anchor.is_none_or(|path| self.anchor_standing(path) == Ok(Standing::Whole)) {
            self.recover(writers).map_err(RegistryError::Recovery)?;
        } else {
            tracing::warn!(
                "the registry is behind the audit anchor file, differs from it, or could not be \
                 compared with it: nothing without a row was removed"
            );
        }
        self.set_recover_stores(RecoverStores::IfWhole);
        Ok(())
    }

    /// Runs the recovery of `id`'s Store if it may run now, and answers
    /// whether it is done with: false leaves it due at the next take. The
    /// caller holds the stores lock and hands the Store out only after
    /// this, so no write is under way in this process.
    ///
    /// # Errors
    ///
    /// The Store's own, when the recovery fails.
    pub(super) fn recover_store(&self, id: TenantId, store: &Store) -> Result<bool, OpenFailure> {
        let Some(writers) = self.recovery else {
            return Ok(true);
        };
        let when = *self
            .recover_stores
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let may = match when {
            RecoverStores::NotYet => return Ok(false),
            // A tenant the start could not read is served once an open
            // finds it whole: its recovery stays due until then.
            RecoverStores::Served if self.is_refused(id) => return Ok(false),
            RecoverStores::Served => true,
            RecoverStores::IfWhole => {
                let whole = self.is_whole(id, store);
                if !whole {
                    tracing::warn!(
                        tenant = %id,
                        "the tenant's audit log is behind the newest server checkpoint, differs \
                         from it, or could not be read: no object without a row was removed"
                    );
                }
                whole
            }
        };
        if may {
            store.recover(writers).map_err(|_| TenantError::Io)?;
        }
        Ok(true)
    }

    fn is_refused(&self, id: TenantId) -> bool {
        // A poisoned lock refuses, as `audit_refusal` does.
        self.refused
            .lock()
            .map_or(true, |refused| refused.contains_key(&id))
    }

    fn set_recover_stores(&self, when: RecoverStores) {
        *self
            .recover_stores
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = when;
    }
}
