//! Rust allocations in the GUI and persistent server use mimalloc. Native
//! libraries still use libc, so keep the Linux arena limits and occasional
//! trims for their allocations local to these processes.

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod imp {
    use std::sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Instant;

    const ARENA_MAX: libc::c_int = 2;
    const MMAP_THRESHOLD_BYTES: libc::c_int = 128 * 1024;
    const TRIM_MIN_INTERVAL_MS: u64 = 5_000;

    static START: OnceLock<Instant> = OnceLock::new();
    static LAST_TRIM_MS: AtomicU64 = AtomicU64::new(0);

    pub(super) fn configure() {
        // SAFETY: main is still single-threaded. M_ARENA_MAX accepts a positive
        // integer and limits how many independent heaps glibc creates on demand.
        if unsafe { libc::mallopt(libc::M_ARENA_MAX, ARENA_MAX) } == 0 {
            eprintln!("Monitter could not limit glibc allocator arenas");
        }
        // SAFETY: M_MMAP_THRESHOLD routes large allocations to mmap so they
        // return to the OS immediately on free instead of fragmenting arenas.
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD_BYTES);
        }
    }

    #[allow(dead_code)]
    pub(super) fn trim_heap() {
        let now_ms = START
            .get_or_init(Instant::now)
            .elapsed()
            .as_millis()
            .min(u64::MAX as u128 - 1) as u64
            + 1;
        if should_trim(&LAST_TRIM_MS, now_ms, TRIM_MIN_INTERVAL_MS) {
            // SAFETY: `malloc_trim(0)` releases free top-of-arena pages to the OS.
            unsafe {
                libc::malloc_trim(0);
            }
        }
    }

    #[allow(dead_code)]
    pub(super) fn should_trim(last_ms: &AtomicU64, now_ms: u64, min_interval_ms: u64) -> bool {
        let mut prev = last_ms.load(Ordering::Relaxed);
        loop {
            if prev != 0 && now_ms.saturating_sub(prev) < min_interval_ms {
                return false;
            }
            match last_ms.compare_exchange_weak(
                prev,
                now_ms,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => prev = actual,
            }
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod imp {
    pub(super) fn configure() {}
    #[allow(dead_code)]
    pub(super) fn trim_heap() {}
}

pub(crate) fn configure() {
    imp::configure();
}

#[allow(dead_code)]
pub(crate) fn trim_heap() {
    imp::trim_heap();
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use super::imp::should_trim;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn trim_heap_rate_limits_within_minimum_interval() {
        let last = AtomicU64::new(0);
        assert!(should_trim(&last, 1, 5_000));
        assert!(!should_trim(&last, 1, 5_000));
        assert!(!should_trim(&last, 5_000, 5_000));
        assert!(should_trim(&last, 5_001, 5_000));
        assert!(!should_trim(&last, 9_999, 5_000));
        assert!(should_trim(&last, 10_001, 5_000));
    }
}
