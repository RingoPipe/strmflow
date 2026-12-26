use crate::job_control::JobControl;
use crate::metadata_transfer::{AdaptiveSlotLimiter, CancelOnDrop};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn test_adaptive_slot_limiter_clamps_zero_and_backs_off_on_consecutive_429s() {
    let min_limiter = AdaptiveSlotLimiter::new(0);
    assert_eq!(min_limiter.current_cap(), 1);
    assert_eq!(min_limiter.inflight(), 0);
    // Floor is 2; cap 1 never reduces further.
    assert_eq!(min_limiter.record_rate_limit(), None);
    assert_eq!(min_limiter.record_rate_limit(), None);
    assert_eq!(min_limiter.current_cap(), 1);

    let limiter = AdaptiveSlotLimiter::new(8);
    assert_eq!(limiter.current_cap(), 8);

    // Single 429 does not back off; a subsequent success resets the streak.
    assert_eq!(limiter.record_rate_limit(), None);
    limiter.record_success();
    assert_eq!(limiter.record_rate_limit(), None);
    // Second consecutive 429 halves 8 -> 4.
    assert_eq!(limiter.record_rate_limit(), Some((8, 4)));
    assert_eq!(limiter.current_cap(), 4);

    // Next pair of consecutive 429s halves 4 -> 2.
    assert_eq!(limiter.record_rate_limit(), None);
    assert_eq!(limiter.record_rate_limit(), Some((4, 2)));
    assert_eq!(limiter.current_cap(), 2);

    // At floor 2, further consecutive 429s return None and stay at 2.
    assert_eq!(limiter.record_rate_limit(), None);
    assert_eq!(limiter.record_rate_limit(), None);
    assert_eq!(limiter.current_cap(), 2);

    // Odd initial caps halve with floor 2 (5 -> 2, 3 -> 2).
    let odd5 = AdaptiveSlotLimiter::new(5);
    assert_eq!(odd5.record_rate_limit(), None);
    assert_eq!(odd5.record_rate_limit(), Some((5, 2)));
    assert_eq!(odd5.current_cap(), 2);

    let odd3 = AdaptiveSlotLimiter::new(3);
    assert_eq!(odd3.record_rate_limit(), None);
    assert_eq!(odd3.record_rate_limit(), Some((3, 2)));
    assert_eq!(odd3.current_cap(), 2);
}

#[tokio::test]
async fn test_adaptive_slot_limiter_acquire_waits_for_release_and_respects_pause_cancel() {
    let limiter = AdaptiveSlotLimiter::new(1);
    let ctrl = Arc::new(JobControl::new());

    let guard1 = limiter
        .acquire(&ctrl)
        .await
        .expect("first slot should be acquired immediately");
    assert_eq!(limiter.inflight(), 1);

    // Second acquire parks until guard1 is dropped.
    let limiter_w = limiter.clone();
    let ctrl_w = Arc::clone(&ctrl);
    let acquired = Arc::new(tokio::sync::Notify::new());
    let acquired_w = Arc::clone(&acquired);
    let waiter = tokio::spawn(async move {
        let guard2 = limiter_w.acquire(&ctrl_w).await;
        acquired_w.notify_one();
        guard2
    });

    drop(guard1);
    tokio::time::timeout(Duration::from_secs(2), acquired.notified())
        .await
        .expect("waiter should acquire slot promptly after release");
    let guard2 = waiter.await.unwrap().expect("waiter should receive slot");
    assert_eq!(limiter.inflight(), 1);
    drop(guard2);
    assert_eq!(limiter.inflight(), 0);

    // Pre-cancelled control returns None immediately.
    let cancelled = JobControl::new();
    cancelled.cancel();
    assert!(limiter.acquire(&cancelled).await.is_none());

    // Cancelling while parked waiting for a full slot returns None promptly.
    let guard_hold = limiter.acquire(&ctrl).await.unwrap();
    let park_ctrl = Arc::new(JobControl::new());
    let limiter_p = limiter.clone();
    let park_ctrl_w = Arc::clone(&park_ctrl);
    let parked = tokio::spawn(async move { limiter_p.acquire(&park_ctrl_w).await });
    tokio::task::yield_now().await;
    park_ctrl.cancel();
    let park_res = tokio::time::timeout(Duration::from_secs(2), parked)
        .await
        .expect("parked acquire should wake on cancel")
        .unwrap();
    assert!(park_res.is_none());
    drop(guard_hold);
    assert_eq!(limiter.inflight(), 0);
}

#[test]
fn test_cancel_on_drop_cancels_when_armed_and_noop_when_disarmed() {
    let armed_ctrl = Arc::new(JobControl::new());
    {
        let _guard = CancelOnDrop::new(Arc::clone(&armed_ctrl));
        assert!(!armed_ctrl.is_cancelled());
    }
    assert!(armed_ctrl.is_cancelled());

    let disarmed_ctrl = Arc::new(JobControl::new());
    {
        let mut guard = CancelOnDrop::new(Arc::clone(&disarmed_ctrl));
        guard.disarm();
    }
    assert!(!disarmed_ctrl.is_cancelled());
}
