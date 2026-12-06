//! BT 磁盘缓存区间的后台扫描调度。
//!
//! GUI 线程只负责到期调度和读取结果；真正的 SEEK_DATA/SEEK_HOLE 扫描在
//! 独立线程执行。每次扫描都有自己的 generation，切换播放或停止时推进
//! generation，旧线程晚到的结果会被丢弃。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type CacheRanges = Vec<(f64, f64)>;
pub type ScanSlot = Arc<Mutex<Option<CacheRanges>>>;

/// 一次后台扫描的写回位置；线程完成后把结果放进 `slot`。
pub struct CacheScanJob {
    pub slot: ScanSlot,
}

struct InFlightScan {
    generation: u64,
    slot: ScanSlot,
}

/// 单飞的后台扫描调度器。
pub struct CacheRangeScanner {
    interval: Duration,
    next_scan_at: Instant,
    generation: u64,
    in_flight: Option<InFlightScan>,
}

impl CacheRangeScanner {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            next_scan_at: Instant::now(),
            generation: 0,
            in_flight: None,
        }
    }

    /// 丢弃当前 generation 及其在途结果，并允许下一次 tick 立刻重新扫描。
    pub fn reset(&mut self, now: Instant) {
        self.generation = self.generation.wrapping_add(1);
        self.in_flight = None;
        self.next_scan_at = now;
    }

    /// 播放已停止或不再需要磁盘区间时取消在途扫描；返回是否真的取消了一次扫描。
    pub fn cancel(&mut self, now: Instant) -> bool {
        if self.in_flight.is_none() {
            return false;
        }
        self.reset(now);
        true
    }

    /// 到期且没有在途扫描时返回一个任务；同一时间最多只有一个任务。
    pub fn start_due(&mut self, now: Instant) -> Option<CacheScanJob> {
        if self.in_flight.is_some() || now < self.next_scan_at {
            return None;
        }
        let slot = Arc::new(Mutex::new(None));
        self.in_flight = Some(InFlightScan {
            generation: self.generation,
            slot: Arc::clone(&slot),
        });
        self.next_scan_at = now + self.interval;
        Some(CacheScanJob { slot })
    }

    /// 非阻塞地取回当前 generation 的扫描结果；旧 generation 的结果直接丢弃。
    pub fn take_result(&mut self, now: Instant) -> Option<CacheRanges> {
        let in_flight = self.in_flight.as_ref()?;
        if in_flight.generation != self.generation {
            self.in_flight = None;
            return None;
        }
        let ranges = match in_flight.slot.try_lock() {
            Ok(mut slot) => slot.take(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner().take(),
        }?;
        self.in_flight = None;
        self.next_scan_at = now + self.interval;
        Some(ranges)
    }

    #[cfg(test)]
    fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_secs(1);

    #[test]
    fn only_one_scan_runs_at_a_time() {
        let mut scanner = CacheRangeScanner::new(INTERVAL);
        let now = Instant::now();
        let job = scanner.start_due(now).expect("第一次到期应该启动扫描");
        assert!(scanner.start_due(now).is_none(), "在途扫描期间不能再次启动");
        assert!(scanner.take_result(now).is_none(), "结果尚未写回");

        *job.slot.lock().unwrap() = Some(vec![(0.25, 0.5)]);
        assert_eq!(
            scanner.take_result(now),
            Some(vec![(0.25, 0.5)]),
            "写回后应能非阻塞取到结果"
        );
        assert!(scanner.take_result(now).is_none(), "结果只能取一次");
    }

    #[test]
    fn stale_generation_result_is_discarded() {
        let mut scanner = CacheRangeScanner::new(INTERVAL);
        let now = Instant::now();
        let old_job = scanner.start_due(now).expect("第一次到期应该启动扫描");

        scanner.reset(now);
        *old_job.slot.lock().unwrap() = Some(vec![(0.0, 1.0)]);
        assert!(
            scanner.take_result(now).is_none(),
            "旧 generation 的结果必须丢弃"
        );

        let new_job = scanner.start_due(now).expect("重置后应立即允许新扫描");
        *old_job.slot.lock().unwrap() = Some(vec![(0.0, 0.1)]);
        *new_job.slot.lock().unwrap() = Some(vec![(0.5, 0.8)]);
        assert_eq!(
            scanner.take_result(now),
            Some(vec![(0.5, 0.8)]),
            "新 generation 只接受自己的结果"
        );
    }

    #[test]
    fn stop_cancels_in_flight_scan_and_clears_state() {
        let mut scanner = CacheRangeScanner::new(INTERVAL);
        let now = Instant::now();
        let job = scanner.start_due(now).expect("第一次到期应该启动扫描");
        assert!(scanner.cancel(now), "停止时应取消在途扫描");
        assert!(!scanner.in_flight());
        assert!(!scanner.cancel(now), "没有在途扫描时取消是幂等的");

        *job.slot.lock().unwrap() = Some(vec![(0.2, 0.4)]);
        assert!(scanner.take_result(now).is_none(), "取消后的旧结果不能回投");
        assert!(
            scanner.start_due(now).is_some(),
            "取消后应能开始新 generation"
        );
    }

    #[test]
    fn next_scan_waits_for_interval_after_result() {
        let mut scanner = CacheRangeScanner::new(INTERVAL);
        let now = Instant::now();
        let job = scanner.start_due(now).expect("第一次到期应该启动扫描");
        *job.slot.lock().unwrap() = Some(vec![(0.0, 0.5)]);
        assert!(scanner.take_result(now).is_some());

        assert!(scanner.start_due(now).is_none(), "刚完成扫描不应马上重复");
        assert!(
            scanner.start_due(now + INTERVAL).is_some(),
            "间隔到期后应再次启动"
        );
    }
}
