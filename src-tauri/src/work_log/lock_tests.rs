//! SQLite's POSIX locks must survive our file hardening. A process cannot see
//! its own `fcntl` locks with `F_GETLK`, so the test binary re-runs itself as a
//! second process to look for them.

use super::{schema, store::WorkLogDb};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROBE_ENV: &str = "MONITTER_WORK_LOG_LOCK_PROBE";
/// "Dead man switch" byte SQLite holds shared while `-shm` is in use.
const SHM_DMS_BYTE: i64 = 128;
/// First byte of the range a WAL connection holds shared on the database.
const DB_SHARED_BYTE: i64 = 0x4000_0002;

fn locked_by_parent(path: &Path, byte: i64) -> bool {
    // SQLite deletes the sidecars when the last connection closes.
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    // SAFETY: `flock` is plain data and the descriptor is live for the call.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_start = byte as _;
    lock.l_len = 1;
    assert_eq!(
        unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) },
        0
    );
    lock.l_type != libc::F_UNLCK as libc::c_short
}

/// Returns `(database locked, shm locked)` as another process sees it.
fn probe(database: &Path) -> (bool, bool) {
    let test = format!(
        "{}::probe_child",
        module_path!().split_once("::").unwrap().1
    );
    let output = Command::new(std::env::current_exe().unwrap())
        .args([&test, "--exact", "--nocapture", "--test-threads=1"])
        .env(PROBE_ENV, database)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let answer = |db, shm| text.contains(&format!("locks db={db} shm={shm}."));
    for (db, shm) in [(false, false), (false, true), (true, false), (true, true)] {
        if answer(db, shm) {
            return (db, shm);
        }
    }
    panic!("lock probe gave no answer: {output:?}");
}

#[test]
fn probe_child() {
    let Some(database) = std::env::var_os(PROBE_ENV).map(PathBuf::from) else {
        return;
    };
    let mut shm = database.clone().into_os_string();
    shm.push("-shm");
    println!(
        "locks db={} shm={}.",
        locked_by_parent(&database, DB_SHARED_BYTE),
        locked_by_parent(Path::new(&shm), SHM_DMS_BYTE)
    );
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn hardening_keeps_sqlite_locks_held() {
    let dir =
        std::env::temp_dir().join(format!("monitter-work-log-locks-{}", uuid::Uuid::new_v4()));
    let db = WorkLogDb::open(&dir).unwrap();
    let path = schema::default_path(&dir.canonicalize().unwrap());
    let shm = path.with_file_name("work-log.sqlite3-shm");
    let wal = path.with_file_name("work-log.sqlite3-wal");
    assert_eq!(probe(&path), (true, true), "after open");

    drop(db.connection().unwrap());
    assert_eq!(probe(&path), (true, true), "after a reader");

    // Drifted modes are still re-tightened, without costing the locks.
    for file in [&path, &wal, &shm] {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let reader = db.connection().unwrap();
    for file in [&path, &wal, &shm] {
        assert_eq!(mode(file), 0o600);
    }
    schema::harden_sidecars(&path).unwrap();
    assert_eq!(probe(&path), (true, true), "after re-tightening");

    drop(reader);
    drop(db);
    assert_eq!(probe(&path).0, false, "probe must see released locks");
    std::fs::remove_dir_all(dir).unwrap();
}
