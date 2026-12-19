//! Apply before starting worker threads. Keep this policy local to Monitter:
//! exporting MALLOC_ARENA_MAX would also change every launched agent and shell.
pub(crate) fn configure() {
    // SAFETY: main is still single-threaded. M_ARENA_MAX accepts a positive
    // integer and limits how many independent heaps glibc creates on demand.
    if unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) } == 0 {
        eprintln!("Monitter could not limit glibc allocator arenas");
    }
}
