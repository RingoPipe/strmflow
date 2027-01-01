use metrics::counter;
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_PANIC_LOG_MESSAGE_BYTES: usize = 4096;
const PANIC_TRUNCATION_SUFFIX: &str = "... [truncated]";
const MIN_POST_ABORT_REAP_TIMEOUT: Duration = Duration::from_millis(200);
const MAX_POST_ABORT_REAP_TIMEOUT: Duration = Duration::from_secs(2);

static PANIC_URL_CRED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(https?|socks5h?|socks4a?|ftp)://[^/\s@]+@")
        .expect("valid panic url credential regex")
});

static PANIC_AUTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(authorization|proxy-authorization|x-api-key|x-goog-channel-token|cookie|set-cookie)\s*:\s*(?:(?:Bearer|Basic|Token)\s+)?[^\s\r\n,;\"']+"#,
    )
    .expect("valid panic auth header regex")
});

static PANIC_SECRET_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(^|[?&;,\s/])(token|access_token|refresh_token|api_key|apikey|password|passwd|secret|auth|client_secret|authorization|cookie|session|code|sig)=([^&\s;"'\)/]+)"#,
    )
    .expect("valid panic secret param regex")
});

pub fn record_background_task_panic(pool: &'static str) {
    counter!("strmflow_background_task_panics_total", "pool" => pool).increment(1);
}

pub fn record_background_error(component: &'static str, kind: &'static str) {
    counter!(
        "strmflow_background_errors_total",
        "component" => component,
        "kind" => kind
    )
    .increment(1);
}

pub fn record_watch_renewal(outcome: &'static str) {
    counter!("strmflow_watch_renewals_total", "outcome" => outcome).increment(1);
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<&str>() {
        Ok(s) => (*s).to_string(),
        Err(payload) => match payload.downcast::<String>() {
            Ok(s) => *s,
            Err(_) => "non-string panic payload".to_string(),
        },
    }
}

/// Sink for forwarding background task panic alerts to a live log stream without
/// coupling `metrics` to `engine::SyncCoordinator`.
pub trait BackgroundPanicLogSink: Sync {
    fn emit_background_panic_log(&self, pool: &'static str, message: &str);
}

fn sanitize_panic_message(raw: &str) -> String {
    let step1 = PANIC_URL_CRED_RE.replace_all(raw, "$1://***@");
    let step2 = match step1 {
        Cow::Borrowed(s) => PANIC_AUTH_RE.replace_all(s, "$1: [REDACTED]"),
        Cow::Owned(s) => match PANIC_AUTH_RE.replace_all(&s, "$1: [REDACTED]") {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(replaced) => Cow::Owned(replaced),
        },
    };
    let redacted = match step2 {
        Cow::Borrowed(s) => PANIC_SECRET_PARAM_RE.replace_all(s, "${1}${2}=[REDACTED]"),
        Cow::Owned(s) => match PANIC_SECRET_PARAM_RE.replace_all(&s, "${1}${2}=[REDACTED]") {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(replaced) => Cow::Owned(replaced),
        },
    };
    let cleaned: Cow<'_, str> = if redacted.bytes().any(|b| b < 0x20 || b == 0x7f) {
        Cow::Owned(
            redacted
                .chars()
                .map(|c| if c.is_ascii_control() { ' ' } else { c })
                .collect(),
        )
    } else {
        redacted
    };
    if cleaned.len() <= MAX_PANIC_LOG_MESSAGE_BYTES {
        return cleaned.into_owned();
    }
    let keep = MAX_PANIC_LOG_MESSAGE_BYTES.saturating_sub(PANIC_TRUNCATION_SUFFIX.len());
    let mut end = keep.min(cleaned.len());
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    let mut bounded = String::with_capacity(end + PANIC_TRUNCATION_SUFFIX.len());
    bounded.push_str(&cleaned[..end]);
    bounded.push_str(PANIC_TRUNCATION_SUFFIX);
    bounded
}

/// Inspects a `JoinError` from a `JoinSet` or `JoinHandle`, logging and counting panics while
/// ignoring cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_error(
    pool: &'static str,
    join_err: tokio::task::JoinError,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    if !join_err.is_panic() {
        return false;
    }
    let msg = sanitize_panic_message(&panic_payload_message(join_err.into_panic()));
    tracing::error!(
        pool = pool,
        panic = %msg,
        "Background task panicked in '{pool}' pool: {msg}"
    );
    record_background_task_panic(pool);
    if let Some(sink) = log_sink {
        sink.emit_background_panic_log(pool, &msg);
    }
    true
}

/// Inspects a completed `JoinSet` task result, logging and counting panics while ignoring
/// cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_result(
    pool: &'static str,
    res: std::result::Result<(), tokio::task::JoinError>,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    match res {
        Ok(()) => false,
        Err(join_err) => record_join_error(pool, join_err, log_sink),
    }
}

/// Reaps all already-finished tasks from a `JoinSet`, logging and counting any task panics.
/// Returns the number of panics observed.
pub fn reap_join_set_finished(
    tasks: &mut tokio::task::JoinSet<()>,
    pool: &'static str,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> usize {
    let mut panics = 0usize;
    while let Some(res) = tasks.try_join_next() {
        if record_join_result(pool, res, log_sink) {
            panics += 1;
        }
    }
    panics
}

/// Drains a `JoinSet` within `timeout`, aborting remaining tasks on timeout and reaping any
/// task panics observed during draining or post-abort cleanup.
pub async fn drain_join_set(
    tasks: &mut tokio::task::JoinSet<()>,
    timeout: Duration,
    pool: &'static str,
    log_sink: Option<&dyn BackgroundPanicLogSink>,
) -> bool {
    if tasks.is_empty() {
        return true;
    }
    let drained = tokio::time::timeout(timeout, async {
        while let Some(res) = tasks.join_next().await {
            record_join_result(pool, res, log_sink);
        }
    })
    .await
    .is_ok();
    if !drained {
        let remaining = tasks.len();
        tracing::warn!(
            "Timed out waiting for {remaining} {pool} task(s) to exit; aborting remaining tasks"
        );
        tasks.abort_all();
        let reap_timeout = timeout.clamp(MIN_POST_ABORT_REAP_TIMEOUT, MAX_POST_ABORT_REAP_TIMEOUT);
        if tokio::time::timeout(reap_timeout, async {
            while let Some(res) = tasks.join_next().await {
                record_join_result(pool, res, log_sink);
            }
        })
        .await
        .is_err()
        {
            tracing::warn!(
                "Timed out reaping {} aborted {pool} task(s) after {:?}",
                tasks.len(),
                reap_timeout
            );
        }
    }
    drained
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct CapturingSink {
        entries: Mutex<Vec<(&'static str, String)>>,
    }

    impl CapturingSink {
        fn snapshot(&self) -> Vec<(&'static str, String)> {
            self.entries.lock().clone()
        }
    }

    impl BackgroundPanicLogSink for CapturingSink {
        fn emit_background_panic_log(&self, pool: &'static str, message: &str) {
            self.entries.lock().push((pool, message.to_string()));
        }
    }

    #[test]
    fn panic_payload_message_handles_str_string_and_non_string_payloads() {
        let str_payload: Box<dyn std::any::Any + Send> = Box::new("static panic");
        assert_eq!(panic_payload_message(str_payload), "static panic");

        let owned_payload: Box<dyn std::any::Any + Send> =
            Box::new(String::from("formatted panic 42"));
        assert_eq!(panic_payload_message(owned_payload), "formatted panic 42");

        let int_payload: Box<dyn std::any::Any + Send> = Box::new(99_u64);
        assert_eq!(
            panic_payload_message(int_payload),
            "non-string panic payload"
        );
    }

    #[tokio::test]
    async fn record_join_result_distinguishes_ok_abort_and_panics() {
        let sink = CapturingSink::default();

        assert!(!record_join_result("unit_pool", Ok(()), Some(&sink)));
        assert!(sink.snapshot().is_empty());

        let abortable = tokio::spawn(async {
            std::future::pending::<()>().await;
        });
        abortable.abort();
        let abort_res = abortable.await;
        assert!(!record_join_result("unit_pool", abort_res, Some(&sink)));
        assert!(sink.snapshot().is_empty());

        let str_panic = tokio::spawn(async {
            panic!("str boom");
        })
        .await;
        assert!(record_join_result("unit_pool", str_panic, Some(&sink)));

        let string_panic = tokio::spawn(async {
            let code = 500;
            panic!("owned boom {code}");
        })
        .await;
        assert!(record_join_result("unit_pool", string_panic, Some(&sink)));

        let non_str_panic = tokio::spawn(async {
            std::panic::panic_any(1234_usize);
        })
        .await;
        assert!(record_join_result("unit_pool", non_str_panic, None));

        assert_eq!(
            sink.snapshot(),
            vec![
                ("unit_pool", "str boom".to_string()),
                ("unit_pool", "owned boom 500".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn reap_join_set_finished_reaps_only_completed_tasks() {
        let sink = CapturingSink::default();
        let mut tasks = tokio::task::JoinSet::new();
        assert_eq!(
            reap_join_set_finished(&mut tasks, "reap_pool", Some(&sink)),
            0
        );

        let gate = Arc::new(Notify::new());
        let gate_wait = Arc::clone(&gate);
        tasks.spawn(async move {
            gate_wait.notified().await;
        });

        let ok_done = Arc::new(Notify::new());
        let ok_done_c = Arc::clone(&ok_done);
        tasks.spawn(async move {
            ok_done_c.notify_one();
        });
        tasks.spawn(async {
            panic!("reap panic");
        });

        ok_done.notified().await;
        let mut observed_panics = 0;
        tokio::time::timeout(Duration::from_secs(2), async {
            while tasks.len() > 1 {
                observed_panics += reap_join_set_finished(&mut tasks, "reap_pool", Some(&sink));
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("finished tasks should be reaped");

        assert_eq!(observed_panics, 1);
        assert_eq!(tasks.len(), 1);
        assert_eq!(
            sink.snapshot(),
            vec![("reap_pool", "reap panic".to_string())]
        );

        gate.notify_one();
        assert!(drain_join_set(&mut tasks, Duration::from_secs(2), "reap_pool", Some(&sink)).await);
        assert!(tasks.is_empty());
    }

    #[tokio::test]
    async fn drain_join_set_handles_empty_success_and_timeout_abort() {
        let sink = CapturingSink::default();
        let mut empty = tokio::task::JoinSet::new();
        assert!(
            drain_join_set(
                &mut empty,
                Duration::from_millis(50),
                "drain_pool",
                Some(&sink)
            )
            .await
        );

        let mut quick = tokio::task::JoinSet::new();
        quick.spawn(async {});
        quick.spawn(async {
            panic!("quick drain panic");
        });
        assert!(
            drain_join_set(
                &mut quick,
                Duration::from_secs(2),
                "drain_pool",
                Some(&sink)
            )
            .await
        );
        assert!(quick.is_empty());
        assert_eq!(
            sink.snapshot(),
            vec![("drain_pool", "quick drain panic".to_string())]
        );

        let mut stalled = tokio::task::JoinSet::new();
        stalled.spawn(async {
            std::future::pending::<()>().await;
        });
        assert!(
            !drain_join_set(
                &mut stalled,
                Duration::from_millis(20),
                "drain_pool",
                Some(&sink)
            )
            .await
        );
        assert!(stalled.is_empty());
        assert_eq!(sink.snapshot().len(), 1);
    }

    #[test]
    fn background_counters_render_with_expected_labels() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");

        record_background_task_panic("bg_unit_pool");
        record_background_error("bg_unit_comp", "bg_unit_kind");
        record_watch_renewal("bg_unit_outcome");

        let rendered = handle.render();
        for expected in [
            "strmflow_background_task_panics_total{pool=\"bg_unit_pool\"}",
            "strmflow_background_errors_total{component=\"bg_unit_comp\",kind=\"bg_unit_kind\"}",
            "strmflow_watch_renewals_total{outcome=\"bg_unit_outcome\"}",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered Prometheus output"
            );
        }
    }

    #[tokio::test]
    async fn record_join_result_redacts_secrets_and_caps_oversized_panic_messages() {
        let sink = CapturingSink::default();
        let secret_panic = tokio::spawn(async {
            panic!(
                "Authorization: Bearer panic_secret_tok\nhttps://user:pass@host/x?token=q_tok {}",
                "a".repeat(MAX_PANIC_LOG_MESSAGE_BYTES + 256)
            );
        })
        .await;
        assert!(record_join_result("redact_pool", secret_panic, Some(&sink)));
        let entries = sink.snapshot();
        assert_eq!(entries.len(), 1);
        let msg = &entries[0].1;
        assert!(!msg.contains("panic_secret_tok"));
        assert!(!msg.contains("user:pass"));
        assert!(!msg.contains("q_tok"));
        assert!(!msg.contains('\n'));
        assert!(msg.len() <= MAX_PANIC_LOG_MESSAGE_BYTES);
    }
}
