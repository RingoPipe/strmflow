use metrics::{counter, describe_counter, describe_gauge, describe_histogram, Unit};

pub(super) fn register() {
    // SQLite & process metrics
    describe_histogram!(
        "strmflow_sqlite_reader_wait_seconds",
        Unit::Seconds,
        "Time spent waiting to acquire a read-only SQLite connection from ReaderPool"
    );
    describe_gauge!(
        "strmflow_sqlite_active_readers",
        Unit::Count,
        "Number of currently checked-out SQLite reader connections"
    );
    describe_histogram!(
        "strmflow_sqlite_writer_wait_seconds",
        Unit::Seconds,
        "Time spent waiting to acquire the SQLite writer Mutex"
    );
    describe_gauge!(
        "strmflow_sqlite_wal_size_bytes",
        Unit::Bytes,
        "Current size of the SQLite write-ahead log (WAL) file in bytes"
    );
    describe_counter!(
        "strmflow_db_json_deserialize_errors_total",
        Unit::Count,
        "Total JSON deserialization errors encountered when reading JSON-backed SQLite tables grouped by table"
    );
    describe_gauge!(
        "strmflow_process_uptime_seconds",
        Unit::Seconds,
        "Elapsed uptime of the StrmFlow server process in seconds"
    );

    // Async disk log writer metrics
    describe_counter!(
        "strmflow_log_dropped_events_total",
        Unit::Count,
        "Total log events dropped because the async disk log writer channel was full"
    );
    describe_counter!(
        "strmflow_log_write_errors_total",
        Unit::Count,
        "Total disk log I/O errors encountered by the async log writer"
    );
    counter!("strmflow_log_dropped_events_total").increment(0);
    counter!("strmflow_log_write_errors_total").increment(0);
}
