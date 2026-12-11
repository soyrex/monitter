//! Wait for a Unix listener or for its owner to request shutdown.
use std::{
    io,
    net::Shutdown,
    os::{fd::AsFd, fd::AsRawFd, unix::net::UnixStream},
};

pub(crate) struct ListenerWake(UnixStream);

impl ListenerWake {
    pub(crate) fn pair() -> io::Result<(Self, ListenerWait)> {
        let (owner, worker) = UnixStream::pair()?;
        Ok((Self(owner), ListenerWait(worker)))
    }

    pub(crate) fn stop(&self) {
        // EOF wakes poll and stays readable even if the worker has not
        // entered poll yet. No writes, retries or timer are necessary.
        let _ = self.0.shutdown(Shutdown::Write);
    }
}

pub(crate) struct ListenerWait(UnixStream);

impl ListenerWait {
    /// `false` means the owner stopped or dropped the wake socket. Check it
    /// first when both descriptors are ready, so queued clients cannot keep
    /// the listener alive during teardown.
    pub(crate) fn ready(&self, listener: &impl AsFd) -> io::Result<bool> {
        let mut fds = [
            libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: listener.as_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        loop {
            // SAFETY: both descriptors remain borrowed for the call, and the
            // kernel writes only to the initialized two-entry poll array.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted { continue; }
                return Err(error);
            }
            if fds[0].revents != 0 { return Ok(false); }
            if fds[1].revents & libc::POLLIN != 0 { return Ok(true); }
            return Err(io::Error::other("Listening socket is no longer available"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::{TcpListener, TcpStream}, sync::mpsc, thread, time::Duration};

    #[test]
    fn listener_and_explicit_shutdown_both_wake_the_worker() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (wake, wait) = ListenerWake::pair().unwrap();
        let (send, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            assert!(wait.ready(&listener).unwrap());
            let _ = listener.accept().unwrap();
            send.send(true).unwrap();
            assert!(!wait.ready(&listener).unwrap());
            send.send(false).unwrap();
        });
        let _client = TcpStream::connect(address).unwrap();
        assert!(receive.recv_timeout(Duration::from_secs(2)).unwrap());
        wake.stop();
        wake.stop();
        assert!(!receive.recv_timeout(Duration::from_secs(2)).unwrap());
        worker.join().unwrap();
    }

    #[test]
    fn shutdown_wins_over_a_queued_client_even_before_waiting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (wake, wait) = ListenerWake::pair().unwrap();
        drop(wake);
        assert!(!wait.ready(&listener).unwrap());
    }
}
