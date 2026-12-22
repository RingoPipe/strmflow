#![warn(clippy::too_many_lines)]

mod cleanup;
mod groups;
pub(crate) mod helpers;
mod permissions;
mod provision;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

use crate::db::Database;
use crate::engine::{ActiveJobGuard, SyncCoordinator};
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use std::sync::Arc;

/// RAII guard for an active SA provisioning or cleanup job.
///
/// In production this wraps [`ActiveJobGuard`] so dropping it unregisters the job,
/// cancels its [`JobControl`], wakes shutdown drain waiters, and decrements active-job metrics.
/// In isolated unit tests it can be constructed directly without a [`SyncCoordinator`].
pub struct SaProvisionJobGuard {
    id: String,
    control: Arc<JobControl>,
    on_drop: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl SaProvisionJobGuard {
    pub fn new(
        id: impl Into<String>,
        control: Arc<JobControl>,
        on_drop: Option<Box<dyn FnOnce() + Send + Sync>>,
    ) -> Self {
        Self {
            id: id.into(),
            control,
            on_drop,
        }
    }

    pub fn from_active_job_guard(guard: ActiveJobGuard) -> Self {
        let id = guard.id().to_string();
        let control = guard.control();
        Self {
            id,
            control,
            on_drop: Some(Box::new(move || drop(guard))),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn control(&self) -> Arc<JobControl> {
        Arc::clone(&self.control)
    }
}

impl Drop for SaProvisionJobGuard {
    fn drop(&mut self) {
        if let Some(on_drop) = self.on_drop.take() {
            on_drop();
        }
    }
}

/// Narrow runtime interface required by [`SaProvisionService`] for job lifecycle
/// tracking and structured realtime logging.
pub trait SaProvisionRuntime: Send + Sync {
    fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> SaProvisionJobGuard;

    fn has_active_job(&self, kind: &str, target_id: &str) -> bool;

    fn update_job_progress(
        &self,
        job_id: &str,
        phase: String,
        processed: usize,
        total: Option<usize>,
    );

    fn emit_log(&self, level: &str, scope: &str, message: String);
}

struct CoordinatorProvisionRuntime(SyncCoordinator);

impl SaProvisionRuntime for CoordinatorProvisionRuntime {
    fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> SaProvisionJobGuard {
        SaProvisionJobGuard::from_active_job_guard(self.0.begin_job(
            kind,
            target_id,
            target_name,
            action_label,
            phase,
        ))
    }

    fn has_active_job(&self, kind: &str, target_id: &str) -> bool {
        self.0.has_active_job(kind, target_id)
    }

    fn update_job_progress(
        &self,
        job_id: &str,
        phase: String,
        processed: usize,
        total: Option<usize>,
    ) {
        self.0.update_job_progress(job_id, phase, processed, total);
    }

    fn emit_log(&self, level: &str, scope: &str, message: String) {
        self.0.emit_log(level, scope, message);
    }
}

/// Focused service owning Service Account provisioning, cleanup, Shared Drive permission
/// management, and GCP/Workspace group helpers.
#[derive(Clone)]
pub struct SaProvisionService {
    db: Database,
    gdrive: GoogleDriveHub,
    runtime: Arc<dyn SaProvisionRuntime>,
}

impl SaProvisionService {
    pub fn new(db: Database, gdrive: GoogleDriveHub, runtime: Arc<dyn SaProvisionRuntime>) -> Self {
        Self {
            db,
            gdrive,
            runtime,
        }
    }

    pub fn from_coordinator(coord: &SyncCoordinator) -> Self {
        Self::new(
            coord.db.clone(),
            coord.gdrive.clone(),
            Arc::new(CoordinatorProvisionRuntime(coord.clone())),
        )
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub(crate) fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        target_name: &str,
        action_label: &str,
        phase: &str,
    ) -> SaProvisionJobGuard {
        self.runtime
            .begin_job(kind, target_id, target_name, action_label, phase)
    }

    pub(crate) fn has_active_job(&self, kind: &str, target_id: &str) -> bool {
        self.runtime.has_active_job(kind, target_id)
    }

    pub(crate) fn update_job_progress(
        &self,
        job_id: &str,
        phase: impl Into<String>,
        processed: usize,
        total: Option<usize>,
    ) {
        self.runtime
            .update_job_progress(job_id, phase.into(), processed, total);
    }

    pub fn emit_log(&self, level: &str, scope: &str, message: impl Into<String>) {
        self.runtime.emit_log(level, scope, message.into());
    }
}
