mod delivery;
mod http_gdrive;
mod storage;
mod sync_runtime;
mod updater_archive;

pub(super) fn register_metric_descriptions() {
    http_gdrive::register();
    sync_runtime::register();
    storage::register();
    delivery::register();
    updater_archive::register();
}
