use metrics::{counter, describe_counter, describe_gauge, describe_histogram, Unit};

pub(super) fn register() {
    // Self-updater metrics
    describe_counter!(
        "strmflow_updater_checks_total",
        Unit::Count,
        "Total self-updater version checks grouped by channel and outcome"
    );
    describe_histogram!(
        "strmflow_updater_check_duration_seconds",
        Unit::Seconds,
        "Self-updater version check duration in seconds grouped by channel and outcome"
    );
    describe_counter!(
        "strmflow_updater_applies_total",
        Unit::Count,
        "Total self-updater apply attempts grouped by capability and outcome"
    );
    describe_histogram!(
        "strmflow_updater_apply_duration_seconds",
        Unit::Seconds,
        "Self-updater apply duration in seconds grouped by capability and outcome"
    );
    describe_counter!(
        "strmflow_updater_restart_lease_expirations_total",
        Unit::Count,
        "Total self-updater restart leases that expired without process exit"
    );
    counter!("strmflow_updater_restart_lease_expirations_total").increment(0);

    // Archive download streaming metrics
    describe_gauge!(
        "strmflow_archive_downloads_active",
        Unit::Count,
        "Currently streaming file manager archive downloads grouped by format"
    );
    describe_counter!(
        "strmflow_archive_downloads_total",
        Unit::Count,
        "Total finished file manager archive downloads grouped by format, mode, and outcome"
    );
    describe_counter!(
        "strmflow_archive_download_bytes_total",
        Unit::Bytes,
        "Total archive bytes streamed by file manager archive producers grouped by format"
    );
    describe_histogram!(
        "strmflow_archive_download_duration_seconds",
        Unit::Seconds,
        "File manager archive download streaming duration in seconds grouped by format, mode, and outcome"
    );
}
