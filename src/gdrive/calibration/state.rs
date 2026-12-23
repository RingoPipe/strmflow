#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDecision {
    ScaleUp(usize),
    BackoffAndLock(usize),
    PlateauLock(usize),
    KeepMeasuring,
}

#[derive(Debug, Clone)]
pub struct RampUpCalibrator {
    pub max_avail: usize,
    pub current_workers: usize,
    pub prev_workers: usize,
    pub best_workers: usize,
    pub best_nps: f64,
    pub stalled_windows: u8,
    pub windows_seen: u32,
    pub locked: bool,
}

impl RampUpCalibrator {
    pub fn new(max_avail: usize) -> Self {
        Self::new_with_start(2, max_avail)
    }

    pub fn new_with_start(start_workers: usize, max_avail: usize) -> Self {
        let cap = max_avail.max(1);
        let start = start_workers.clamp(1, cap);
        Self {
            max_avail: cap,
            current_workers: start,
            prev_workers: start,
            best_workers: start,
            best_nps: 0.0,
            stalled_windows: 0,
            windows_seen: 0,
            locked: cap <= 1,
        }
    }
}
