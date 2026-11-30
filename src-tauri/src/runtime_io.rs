//! Shared runtime primitives for the Monitter backend.
//!
//! Three concerns are duplicated across the resident adapters, the provider
//! runner, and the HTTP clients: owning a child process, releasing a run when
//! its reader thread exits, and reading a bounded line from a pipe.  This
//! module owns one definition of each so the callers cannot drift apart.
//!
//! The behavior is intentionally identical to the per-caller implementations
//! it replaces, including error text, byte accounting, and drain semantics.

use crate::{Service, runner::RunControl};
use std::{
    io::{BufRead, BufReader, Read},
    sync::{Arc, mpsc},
    time::Duration,
};

/// Default diagnostic budget for a captured child pipe.
pub(crate) const MAX_CURL_DIAGNOSTIC_BYTES: usize = 64 * 1024;
/// Default grace period for draining a child pipe after the child exits.
pub(crate) const PIPE_DRAIN_GRACE: Duration = Duration::from_secs(1);

/// Releases a resident run when its owning reader thread exits.
///
/// The collector owns a planned retirement through reaping and the
/// pointer-checked registry release.  A reader that exits because of that
/// deliberate EOF must not turn it into ordinary cancellation, and it must not
/// release a successor that is waking the same task.
pub(crate) struct OwnedRun {
    pub(crate) service: Arc<Service>,
    pub(crate) task_id: String,
    pub(crate) control: Arc<RunControl>,
}

impl OwnedRun {
    pub(crate) fn new(service: Arc<Service>, task_id: String, control: Arc<RunControl>) -> Self {
        Self {
            service,
            task_id,
            control,
        }
    }

    /// Whether this guard must terminate and release its run on drop.
    ///
    /// A planned retirement belongs to the collector, so the guard stays out
    /// of the way and the registry keeps its fence.
    fn should_release(control: &RunControl) -> bool {
        !control.is_planned_retirement()
    }
}

impl Drop for OwnedRun {
    fn drop(&mut self) {
        // The collector owns a planned retirement through reaping and the
        // pointer-checked registry release. Do not terminate or release a
        // retired run when its reader thread exits.
        if !Self::should_release(&self.control) {
            return;
        }
        self.control.terminate_owned();
        self.service
            .release_app_server_run(&self.task_id, &self.control);
    }
}

/// Ensures a spawned child is killed and reaped on any early return, stdin
/// write failure, or panic.
pub(crate) struct CurlChild {
    child: Option<std::process::Child>,
}

impl CurlChild {
    pub(crate) fn new(child: std::process::Child) -> Self {
        Self { child: Some(child) }
    }

    /// Borrows the wrapped child.
    pub(crate) fn child(&self) -> &std::process::Child {
        self.child.as_ref().expect("child was taken")
    }

    /// Mutably borrows the wrapped child.
    pub(crate) fn child_mut(&mut self) -> &mut std::process::Child {
        self.child.as_mut().expect("child was taken")
    }

    /// Unwraps the child without killing it.
    pub(crate) fn into_inner(mut self) -> std::process::Child {
        self.child.take().expect("child was taken")
    }

    /// Waits for the child, capturing at most `max_stdout`/`max_stderr` bytes
    /// from each pipe and allowing `drain_grace` for the readers to finish.
    pub(crate) fn wait_bounded(
        mut self,
        max_stdout: usize,
        max_stderr: usize,
        drain_grace: Duration,
    ) -> Result<std::process::Output, std::io::Error> {
        let mut child = match self.child.take() {
            Some(c) => c,
            None => return Err(std::io::Error::new(std::io::ErrorKind::Other, "child already taken")),
        };
        drop(child.stdin.take());
        let stdout_rx = child
            .stdout
            .take()
            .map(|pipe| spawn_bounded_reader(pipe, max_stdout));
        let stderr_rx = child
            .stderr
            .take()
            .map(|pipe| spawn_bounded_reader(pipe, max_stderr));
        let status = child.wait()?;
        let stdout = stdout_rx
            .and_then(|rx| rx.recv_timeout(drain_grace).ok())
            .unwrap_or_default();
        let stderr = stderr_rx
            .and_then(|rx| rx.recv_timeout(drain_grace).ok())
            .unwrap_or_default();
        Ok(std::process::Output {
            status,
            stdout,
            stderr,
        })
    }

    /// Waits for the child using the shared diagnostic budget and drain grace.
    pub(crate) fn wait_for_output(self) -> Result<std::process::Output, std::io::Error> {
        self.wait_bounded(
            MAX_CURL_DIAGNOSTIC_BYTES,
            MAX_CURL_DIAGNOSTIC_BYTES,
            PIPE_DRAIN_GRACE,
        )
    }
}

impl From<std::process::Child> for CurlChild {
    fn from(child: std::process::Child) -> Self {
        Self::new(child)
    }
}

impl std::ops::Deref for CurlChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        self.child.as_ref().expect("child was taken")
    }
}

impl std::ops::DerefMut for CurlChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.child.as_mut().expect("child was taken")
    }
}

impl Drop for CurlChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// Captures at most `max_bytes` from a pipe while continuing to drain it, so
/// a chatty child cannot deadlock on a full pipe before exiting.
fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut pipe: R,
    max_bytes: usize,
) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let remaining = max_bytes.saturating_sub(captured.len());
                    if remaining > 0 {
                        captured.extend_from_slice(&buffer[..count.min(remaining)]);
                    }
                }
            }
        }
        let _ = tx.send(captured);
    });
    rx
}

/// The result of reading one bounded record from a child pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BoundedLineOutcome {
    Line(String),
    /// The record exceeded the limit. Its bytes were drained and discarded
    /// through the next newline so the child never blocks on a full pipe.
    Oversized { limit: usize },
    NonUtf8,
}

/// How an oversized record is handled by the shared reader.
pub(crate) enum BoundedLineMode {
    /// Discard/drain oversized bytes until next newline, returning
    /// `BoundedLineOutcome::Oversized`.
    DrainOnOversize,
    /// Return an `Err` immediately when bytes exceed the limit without
    /// waiting for newline.
    ErrorOnOversize,
}

/// Reads one bounded record using the shared draining reader.
///
/// Oversized records are drained through the next newline and reported as
/// `BoundedLineOutcome::Oversized` instead of failing the stream.
pub(crate) fn read_bounded_line_draining<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
) -> std::io::Result<Option<BoundedLineOutcome>> {
    read_bounded_line_draining_inner(reader, max)
}

fn read_bounded_line_draining_inner<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
) -> std::io::Result<Option<BoundedLineOutcome>> {
    let mut bytes = Vec::new();
    let mut oversized = false;
    let mut read_any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            if !read_any {
                return Ok(None);
            }
            break;
        }
        read_any = true;
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.map(|index| index + 1).unwrap_or(available.len());
        if !oversized {
            if bytes.len().saturating_add(take) > max.saturating_add(2) {
                oversized = true;
                bytes = Vec::new();
            } else {
                bytes.extend_from_slice(&available[..take]);
            }
        }
        reader.consume(take);
        if newline.is_some() {
            break;
        }
    }
    if oversized {
        return Ok(Some(BoundedLineOutcome::Oversized { limit: max }));
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    if bytes.len() > max {
        return Ok(Some(BoundedLineOutcome::Oversized { limit: max }));
    }
    Ok(Some(
        String::from_utf8(bytes)
            .map(BoundedLineOutcome::Line)
            .unwrap_or(BoundedLineOutcome::NonUtf8),
    ))
}

/// Reads one bounded record, failing immediately when the record grows past
/// `max` bytes.  `error_context` names the emitter in the error text.
pub(crate) fn read_bounded_line_strict<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
    error_context: &str,
) -> Result<Option<String>, String> {
    read_bounded_line_strict_inner(reader, max, error_context)
}

fn read_bounded_line_strict_inner<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
    error_context: &str,
) -> Result<Option<String>, String> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(|error| error.to_string())?;
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            break;
        }
        let take = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|index| index + 1)
            .unwrap_or(available.len());
        if bytes.len().saturating_add(take) > max {
            return Err(format!(
                "{error_context} emitted a line larger than {max} bytes."
            ));
        }
        bytes.extend_from_slice(&available[..take]);
        reader.consume(take);
        if bytes.last() == Some(&b'\n') {
            break;
        }
    }
    while matches!(bytes.last(), Some(b'\n' | b'\r')) {
        bytes.pop();
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| format!("{error_context} emitted non-UTF-8 output."))
}

/// Reads one bounded record with the shared reader.
///
/// `BoundedLineMode::DrainOnOversize` skips an oversized record through the
/// next newline.  `BoundedLineMode::ErrorOnOversize` fails immediately with
/// the shared runtime context in the error text.
pub(crate) fn read_bounded_line<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
    mode: BoundedLineMode,
) -> Result<Option<BoundedLineOutcome>, String> {
    match mode {
        BoundedLineMode::DrainOnOversize => read_bounded_line_draining_inner(reader, max)
            .map_err(|error| error.to_string()),
        BoundedLineMode::ErrorOnOversize => {
            match read_bounded_line_strict_inner(reader, max, "Runtime")? {
                Some(line) => Ok(Some(BoundedLineOutcome::Line(line))),
                None => Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::Instant;

    fn cursor_reader(bytes: &[u8], capacity: usize) -> BufReader<Cursor<Vec<u8>>> {
        BufReader::with_capacity(capacity, Cursor::new(bytes.to_vec()))
    }

    #[test]
    fn owned_run_releases_only_without_planned_retirement() {
        let control = RunControl::new(false);
        assert!(!control.is_planned_retirement());
        assert!(OwnedRun::should_release(&control));

        control.set_resume_supported(true);
        control.begin_run().expect("begin run");
        control.mark_idle();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        assert!(control.is_planned_retirement());
        assert!(
            !OwnedRun::should_release(&control),
            "a planned retirement stays with the collector"
        );
    }

    #[test]
    fn curl_child_exposes_the_wrapped_child() {
        let child = std::process::Command::new("true")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn true");
        let pid = child.id();
        let mut child = CurlChild::new(child);
        assert_eq!(child.id(), pid);
        assert_eq!(child.child().id(), pid);
        assert_eq!(child.child_mut().id(), pid);
        let inner = child.into_inner();
        assert_eq!(inner.id(), pid);
    }

    #[cfg(unix)]
    #[test]
    fn curl_child_drop_kills_and_reaps_running_child() {
        let child = CurlChild::new(
            std::process::Command::new("sleep")
                .arg("30")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn sleep"),
        );
        let pid = child.id() as i32;
        drop(child);
        let probe = unsafe { libc::kill(pid, 0) };
        assert_ne!(probe, 0, "dropped CurlChild must be killed and reaped");
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[cfg(unix)]
    #[test]
    fn wait_for_output_captures_bounded_stdout_and_stderr() {
        let child = CurlChild::new(
            std::process::Command::new("sh")
                .arg("-c")
                .arg("printf 'out'; printf 'err' 1>&2")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn sh"),
        );
        let output = child.wait_for_output().expect("wait for output");
        assert!(output.status.success());
        assert_eq!(output.stdout, b"out".to_vec());
        assert_eq!(output.stderr, b"err".to_vec());
    }

    #[cfg(unix)]
    #[test]
    fn wait_bounded_clips_captured_pipes() {
        let child = CurlChild::new(
            std::process::Command::new("sh")
                .arg("-c")
                .arg("printf 'abcdefgh'")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn sh"),
        );
        let output = child
            .wait_bounded(4, 4, Duration::from_secs(1))
            .expect("wait bounded");
        assert!(output.status.success());
        assert_eq!(output.stdout, b"abcd".to_vec());
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn strict_reader_returns_none_at_eof() {
        let mut reader = cursor_reader(b"", 8);
        assert_eq!(read_bounded_line_strict(&mut reader, 32, "Test"), Ok(None));
    }

    #[test]
    fn strict_reader_trims_crlf_and_lf() {
        let mut reader = cursor_reader(b"payload\r\n", 8);
        assert_eq!(
            read_bounded_line_strict(&mut reader, 32, "Test").unwrap(),
            Some("payload".to_string())
        );
        let mut reader = cursor_reader(b"payload\n", 8);
        assert_eq!(
            read_bounded_line_strict(&mut reader, 32, "Test").unwrap(),
            Some("payload".to_string())
        );
    }

    #[test]
    fn strict_reader_reads_multiple_lines_and_stops_at_eof() {
        let mut reader = cursor_reader(b"first\nsecond\n", 4);
        assert_eq!(
            read_bounded_line_strict(&mut reader, 32, "Test").unwrap(),
            Some("first".to_string())
        );
        assert_eq!(
            read_bounded_line_strict(&mut reader, 32, "Test").unwrap(),
            Some("second".to_string())
        );
        assert_eq!(read_bounded_line_strict(&mut reader, 32, "Test").unwrap(), None);
    }

    #[test]
    fn strict_reader_accepts_the_exact_budget_and_rejects_one_more_byte() {
        let mut exact = cursor_reader(b"123456789012345\n", 7);
        assert_eq!(
            read_bounded_line_strict(&mut exact, 16, "Test").unwrap(),
            Some("123456789012345".to_string())
        );
        let mut oversized = cursor_reader(b"1234567890123456\n", 7);
        let error = read_bounded_line_strict(&mut oversized, 16, "Test").unwrap_err();
        assert!(error.contains("larger than 16 bytes"), "unexpected: {error}");
        assert!(error.contains("Test emitted a line larger than"));
    }

    #[test]
    fn strict_reader_reports_non_utf8_output() {
        let mut reader = cursor_reader(&[0xff, 0xfe, b'\n'], 8);
        let error = read_bounded_line_strict(&mut reader, 32, "Test").unwrap_err();
        assert_eq!(error, "Test emitted non-UTF-8 output.");
    }

    #[test]
    fn strict_reader_returns_a_partial_last_line() {
        let mut reader = cursor_reader(b"partial", 8);
        assert_eq!(
            read_bounded_line_strict(&mut reader, 32, "Test").unwrap(),
            Some("partial".to_string())
        );
        assert_eq!(read_bounded_line_strict(&mut reader, 32, "Test").unwrap(), None);
    }

    #[test]
    fn draining_reader_skips_oversized_records_and_keeps_reading() {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"12345678\n");
        payload.extend_from_slice(b"abcdefgh\r\n");
        payload.extend_from_slice(b"123456789\n");
        payload.extend_from_slice(&vec![b'x'; 256]);
        payload.push(b'\n');
        payload.extend_from_slice(&[0xff, 0xfe, b'\n']);
        payload.extend_from_slice(b"after\n");
        payload.extend_from_slice(b"tail");

        let mut reader = BufReader::with_capacity(8, Cursor::new(payload));
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Line("12345678".into()))
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Line("abcdefgh".into()))
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Oversized { limit: 8 })
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Oversized { limit: 8 })
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::NonUtf8)
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Line("after".into()))
        );
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Line("tail".into()))
        );
        assert_eq!(read_bounded_line_draining(&mut reader, 8).unwrap(), None);
    }

    #[test]
    fn draining_reader_handles_an_oversized_tail_without_a_newline() {
        let mut reader = BufReader::with_capacity(4, Cursor::new(vec![b'z'; 64]));
        assert_eq!(
            read_bounded_line_draining(&mut reader, 8).unwrap(),
            Some(BoundedLineOutcome::Oversized { limit: 8 })
        );
        assert_eq!(read_bounded_line_draining(&mut reader, 8).unwrap(), None);
    }

    #[test]
    fn unified_reader_honors_both_modes() {
        let mut reader = cursor_reader(b"ok\n", 8);
        assert_eq!(
            read_bounded_line(&mut reader, 8, BoundedLineMode::DrainOnOversize).unwrap(),
            Some(BoundedLineOutcome::Line("ok".into()))
        );
        let mut reader = cursor_reader(b"too-long!\n", 8);
        assert!(
            read_bounded_line(&mut reader, 8, BoundedLineMode::ErrorOnOversize).is_err(),
            "strict mode must fail on an oversized record"
        );
        let mut reader = cursor_reader(b"too-long!\n", 8);
        assert_eq!(
            read_bounded_line(&mut reader, 8, BoundedLineMode::DrainOnOversize).unwrap(),
            Some(BoundedLineOutcome::Oversized { limit: 8 })
        );
    }
}
