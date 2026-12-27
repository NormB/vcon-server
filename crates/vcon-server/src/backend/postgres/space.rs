// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Where each tenant's catalog and objects are, with the catalogs in
//! PostgreSQL: a tenant's catalog is its rows in the shared tables, and
//! its objects are in the bucket (a PostgreSQL catalog is configured only
//! with `storage.objects = "s3"`).
//!
//! - A tenant is made by its lock row and the id of its catalog key
//!   ([`PgCatalog::create`]), and is present while it has a lock row or
//!   objects in the bucket.
//! - A removal deletes the bucket's objects first and then the tenant's
//!   rows, a batch at a time, the lock row last: one that is cut off
//!   leaves a tenant that is still present, and the next start removes it
//!   again.
//! - A tenant's audit records are never deleted. The removal keeps the
//!   rows of `vcon.audit`, which the database refuses to delete from every
//!   role (schema version 8).
//! - A catalog is moved to a new key in one transaction
//!   ([`PgCatalog::reseal`]): every sealed column and every MAC of the
//!   tenant's rows is made again under the new key, and the key of the
//!   tenant's audit log is sealed again. No audit record is changed: its
//!   target is sealed under the audit key, which stays the same.

use std::sync::Arc;

use super::catalog::{CatalogError, Database, PgCatalog};
use crate::backend::s3::S3;
use crate::backend::{TenantSpace, Under};
use crate::clock::Clock;
use crate::envelope::{self, Key};
use crate::fs::Fs;
use crate::ids::{KeyId, TenantId};
use crate::store::pending::Writers;
use crate::store::{OpenError, Store, StoreError};
use crate::tenants::TenantError;

/// The rows of one table a removal deletes in one transaction.
const REMOVE_BATCH: i64 = 10_000;

/// The rows of one table a re-seal reads and writes in one statement.
const RESEAL_BATCH: i64 = 1_000;

/// Each tenant's rows in the database and its objects in the bucket.
pub(crate) struct PgTenantSpace {
    database: Arc<Database>,
    s3: Arc<S3>,
    fs: Arc<dyn Fs>,
}

impl PgTenantSpace {
    /// The space of the tenants whose catalogs are in `database` and whose
    /// objects are in the bucket of `s3`.
    pub(crate) fn new(database: Arc<Database>, s3: Arc<S3>, fs: Arc<dyn Fs>) -> PgTenantSpace {
        PgTenantSpace { database, s3, fs }
    }
}

/// What a Store's open says of a catalog that did not open.
fn open_error(e: CatalogError) -> OpenError {
    match e {
        CatalogError::WrongKey => OpenError::WrongKey,
        // The cause goes with it: `check` and `serve` print it.
        other => OpenError::Catalog(Box::new(other)),
    }
}

fn tenant_io<E>(_: E) -> TenantError {
    TenantError::Io
}

impl TenantSpace for PgTenantSpace {
    /// The lock row and the key's id are made in one transaction. A
    /// tenant that has them is opened under the key instead, as a create
    /// that is made again finds its directory: under another key that is
    /// `WrongKey`, and nothing is changed.
    fn make(&self, id: TenantId, key: Key, clock: Arc<dyn Clock>) -> Result<(), OpenError> {
        let catalog_key = envelope::catalog_key(&key).map_err(|_| StoreError::Io)?;
        match PgCatalog::create(self.database.clone(), id, &catalog_key) {
            Ok(_) | Err(CatalogError::Exists) => {}
            Err(e) => return Err(open_error(e)),
        }
        // A new tenant's catalog has no row yet, so no other server writes
        // to it.
        self.open_unrecovered(id, key, Some(Writers::None), clock)?
            .recover(Writers::None)?;
        Ok(())
    }

    fn open_unrecovered(
        &self,
        id: TenantId,
        key: Key,
        _recovery: Option<Writers>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        let catalog_key = envelope::catalog_key(&key).map_err(|_| StoreError::Io)?;
        let catalog =
            PgCatalog::open(self.database.clone(), id, &catalog_key).map_err(open_error)?;
        Store::open_on(
            id,
            key,
            Box::new(catalog),
            Arc::new(self.s3.tenant(id)),
            Some(Arc::new(self.s3.packs(id))),
            self.fs.clone(),
            clock,
            None,
        )
    }

    /// A tenant with a lock row, and one with objects in the bucket and no
    /// row: a create or a removal that was cut off leaves either.
    fn present(&self) -> Result<Vec<TenantId>, TenantError> {
        let mut ids = PgCatalog::present(&self.database).map_err(tenant_io)?;
        ids.extend(self.s3.tenants().map_err(tenant_io)?);
        ids.sort_by_key(|id| id.0);
        ids.dedup();
        Ok(ids)
    }

    /// The bucket's objects go first, then the rows, the lock row last.
    /// The tenant's audit records are kept. A tenant that has neither
    /// objects nor rows is removed already. The registry's id has no
    /// objects, and the statements refuse it.
    fn remove(&self, id: TenantId) -> Result<(), TenantError> {
        PgCatalog::remove(&self.database, id, REMOVE_BATCH, || {
            self.s3.remove_tenant(id).map_err(|_| CatalogError::Io)
        })
        .map_err(tenant_io)
    }

    fn catalog_under(&self, id: TenantId, old: &Key, new: &Key) -> Result<Under, TenantError> {
        PgCatalog::under(&self.database, id, old, new).map_err(tenant_io)
    }

    /// One transaction: see the module's last point.
    fn reseal(
        &self,
        id: TenantId,
        old: &Key,
        new: &Key,
        wrapped: KeyId,
    ) -> Result<(), TenantError> {
        PgCatalog::reseal(&self.database, id, old, new, wrapped, RESEAL_BATCH).map_err(tenant_io)
    }
}

/// A PostgreSQL catalog that does not open keeps its cause for `check` and
/// `serve`, as a catalog in the data directory does. (Its schema version is
/// the database's, refused when a server connects, not a tenant's.)
#[cfg(test)]
mod open_error_tests {
    use super::{CatalogError, open_error};
    use crate::store::OpenError;
    use crate::tenants::{OpenFailure, TenantError};

    fn cause(e: CatalogError) -> Option<String> {
        OpenFailure::from(open_error(e)).cause()
    }

    #[test]
    fn a_missing_catalog_keeps_its_cause() {
        assert_eq!(
            cause(CatalogError::NoTenant).as_deref(),
            Some("the database has no catalog for the tenant"),
            "check's text"
        );
    }

    #[test]
    fn an_unreadable_database_keeps_its_cause() {
        assert_eq!(
            cause(CatalogError::Io).as_deref(),
            Some("the database could not be read"),
            "check's text"
        );
    }

    #[test]
    fn a_wrong_key_is_still_a_key_problem() {
        assert!(
            matches!(open_error(CatalogError::WrongKey), OpenError::WrongKey),
            "a key problem"
        );
    }

    #[test]
    fn a_failure_with_its_cause_is_io_to_a_request() {
        assert_eq!(
            TenantError::from(OpenFailure::from(open_error(CatalogError::Io))),
            TenantError::Io,
            "a request sees Io"
        );
    }
}
