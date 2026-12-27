use super::super::SyncCoordinator;

impl SyncCoordinator {
    /// Computes metadata download streams using the empirically calibrated Stream x Carrier model:
    /// - Local mount copy (`use_local_mount`): Auto caps gently at 4 streams so Rclone VFS stays responsive.
    /// - Drive API (`!use_local_mount`):
    ///   - Effective cap = `cap_override` (clamped to hard cap 48 single / 320 pool) or `recommended_meta_download_stream_cap(N, P)`.
    ///   - Auto (`configured == 0`): 1 account -> 16, 2..=10 -> min(N*6, 48), 11+ -> min(N*4, 96), bounded by effective cap.
    ///   - Manual (`configured > 0`): clamped to `[1, effective_cap]`.
    pub fn resolve_meta_download_streams(
        configured: usize,
        healthy_accounts: usize,
        distinct_projects: usize,
        cap_override: usize,
        use_local_mount: bool,
        pending_items: usize,
    ) -> usize {
        let base = if use_local_mount {
            if configured > 0 {
                configured.clamp(1, 16)
            } else {
                4
            }
        } else if configured > 0 {
            let hard = crate::gdrive::hard_meta_download_stream_cap(healthy_accounts);
            let cap = if cap_override > 0 {
                cap_override.clamp(1, hard)
            } else {
                crate::gdrive::recommended_meta_download_stream_cap(
                    healthy_accounts,
                    distinct_projects,
                )
            };
            configured.clamp(1, cap)
        } else {
            crate::gdrive::auto_meta_download_streams(
                healthy_accounts,
                distinct_projects,
                cap_override,
            )
        };
        base.max(1).min(pending_items.max(1))
    }

    /// Backwards-compatible wrapper assuming 1 project and recommended cap.
    pub fn resolve_meta_download_concurrency(
        configured: usize,
        healthy_accounts: usize,
        use_local_mount: bool,
        pending_items: usize,
    ) -> usize {
        Self::resolve_meta_download_streams(
            configured,
            healthy_accounts,
            1,
            0,
            use_local_mount,
            pending_items,
        )
    }

    /// Computes metadata upload streams (independent from download streams).
    /// Single writable account: auto 4 (recommended cap 6, hard cap 8).
    /// Multi-writable pool: auto 6-8 (recommended cap up to 12, hard cap 16).
    pub fn resolve_meta_upload_streams(
        configured: usize,
        writable_accounts: usize,
        cap_override: usize,
        pending_items: usize,
    ) -> usize {
        let base = if configured == 0 {
            crate::gdrive::auto_cloud_write_streams(writable_accounts, cap_override)
        } else {
            let hard = crate::gdrive::hard_cloud_write_stream_cap(writable_accounts);
            let cap = if cap_override > 0 {
                cap_override.clamp(1, hard)
            } else {
                crate::gdrive::recommended_cloud_write_stream_cap(writable_accounts)
            };
            configured.clamp(1, cap)
        };
        base.max(1).min(pending_items.max(1))
    }

    /// Backwards-compatible wrapper for upload streams using recommended cap.
    pub fn resolve_meta_upload_concurrency(
        configured: usize,
        writable_accounts: usize,
        pending_items: usize,
    ) -> usize {
        Self::resolve_meta_upload_streams(configured, writable_accounts, 0, pending_items)
    }

    /// Computes cloud write/mutation streams for dedupe & file-manager batch write operations.
    pub fn resolve_cloud_write_streams(
        configured: usize,
        writable_accounts: usize,
        allow_over_cap: bool,
    ) -> usize {
        let cap = if allow_over_cap {
            crate::gdrive::hard_cloud_write_stream_cap(writable_accounts)
        } else {
            crate::gdrive::recommended_cloud_write_stream_cap(writable_accounts)
        };
        if configured == 0 {
            crate::gdrive::auto_cloud_write_streams(writable_accounts, 0)
                .min(cap)
                .max(1)
        } else {
            configured.clamp(1, cap.max(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_meta_download_streams_respects_local_api_and_zero_bounds() {
        assert_eq!(
            SyncCoordinator::resolve_meta_download_streams(0, 0, 0, 0, true, 0),
            1
        );
        assert_eq!(
            SyncCoordinator::resolve_meta_download_streams(0, 1, 1, 0, true, 10),
            4
        );
        assert_eq!(
            SyncCoordinator::resolve_meta_download_streams(99, 1, 1, 0, true, 100),
            16
        );
        assert_eq!(
            SyncCoordinator::resolve_meta_download_streams(0, 0, 0, 0, false, 0),
            1
        );
        assert_eq!(
            SyncCoordinator::resolve_meta_download_streams(500, 1, 1, 10, false, 100),
            10
        );
        assert_eq!(
            SyncCoordinator::resolve_meta_download_concurrency(0, 1, true, 2),
            2
        );
    }

    #[test]
    fn resolve_meta_upload_and_cloud_write_streams_are_always_positive_and_bounded() {
        assert_eq!(SyncCoordinator::resolve_meta_upload_streams(0, 0, 0, 0), 1);
        assert_eq!(
            SyncCoordinator::resolve_meta_upload_streams(100, 1, 3, 50),
            3
        );
        assert_eq!(SyncCoordinator::resolve_meta_upload_concurrency(0, 1, 2), 2);

        assert!(SyncCoordinator::resolve_cloud_write_streams(0, 0, false) >= 1);
        assert!(SyncCoordinator::resolve_cloud_write_streams(0, 0, true) >= 1);
        let rec_cap = SyncCoordinator::resolve_cloud_write_streams(999, 1, false);
        let hard_cap = SyncCoordinator::resolve_cloud_write_streams(999, 1, true);
        assert!(rec_cap >= 1);
        assert!(hard_cap >= rec_cap);
    }
}
