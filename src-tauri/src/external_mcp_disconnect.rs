//! Blocking disconnect watcher for an admitted loopback long poll.
#[cfg(unix)]
pub(crate) struct DisconnectWatch {
    wake: std::os::unix::net::UnixStream,
    thread: Option<std::thread::JoinHandle<()>>,
}
#[cfg(unix)]
impl DisconnectWatch {
    pub(crate) fn start<F>(socket: std::net::TcpStream, on_disconnect: F) -> std::io::Result<Self>
    where
        F: FnOnce() + Send + 'static,
    {
        use std::os::fd::AsRawFd;
        let (wake_read, wake) = std::os::unix::net::UnixStream::pair()?;
        let thread = std::thread::Builder::new()
            .name("external-mcp-disconnect".into())
            .spawn(move || {
                let mut fds = [
                    libc::pollfd {
                        fd: socket.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: wake_read.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                loop {
                    let result =
                        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                    if result < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                        {
                            continue;
                        }
                        on_disconnect();
                        return;
                    }
                    if fds[1].revents != 0 {
                        return;
                    }
                    // Any input after the one framed request is unsupported; EOF,
                    // errors and pipelined input all terminate the wait safely.
                    if fds[0].revents != 0 {
                        on_disconnect();
                        return;
                    }
                }
            })?;
        Ok(Self {
            wake,
            thread: Some(thread),
        })
    }
}
#[cfg(unix)]
impl Drop for DisconnectWatch {
    fn drop(&mut self) {
        use std::io::Write;
        let _ = self.wake.write_all(&[1]);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn detects_peer_close_and_stops_on_drop() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let watch = DisconnectWatch::start(server, move || {
            let _ = tx.send(());
        })
        .unwrap();
        drop(client);
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        drop(watch);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let watch = DisconnectWatch::start(server, || panic!("drop is not disconnect")).unwrap();
        drop(watch);
        drop(client);
    }
}
