//! Ephemeral loopback preview of the same manifest the publisher will serve.
use super::{snapshot, Revision};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub(super) struct Preview {
    pub revision: String,
    pub url: String,
    running: Arc<AtomicBool>,
}
impl Preview {
    pub fn start(dir: PathBuf, rev: Revision) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|_| "Cannot start a private Sites preview.")?;
        let host = listener
            .local_addr()
            .map_err(|_| "Preview address unavailable.")?
            .to_string();
        listener
            .set_nonblocking(true)
            .map_err(|_| "Cannot configure preview.")?;
        let prefix = format!("/{}/", super::id());
        let running = Arc::new(AtomicBool::new(true));
        let preview = Self {
            url: format!("http://{host}{prefix}"),
            revision: rev.id.clone(),
            running: running.clone(),
        };
        thread::Builder::new()
            .name("sites-preview".into())
            .spawn(move || {
                let end = Instant::now() + Duration::from_secs(15 * 60);
                while Instant::now() < end && running.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((socket, _)) => {
                            let _ = respond(socket, &host, &prefix, &dir, &rev);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(40))
                        }
                        Err(_) => break,
                    }
                }
                running.store(false, Ordering::Release);
            })
            .map_err(|_| "Could not start preview thread.")?;
        Ok(preview)
    }
    pub fn active(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

fn respond(
    mut socket: TcpStream,
    host: &str,
    prefix: &str,
    dir: &Path,
    rev: &Revision,
) -> std::io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.set_write_timeout(Some(Duration::from_secs(4)))?;
    let mut reader = BufReader::new((&socket).take(16 * 1024));
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut words = request.split_ascii_whitespace();
    let method = words.next().unwrap_or("");
    let path = words.next().unwrap_or("").split('?').next().unwrap_or("");
    let mut valid_host = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("host") {
                valid_host = value.trim() == host
            }
            if key.eq_ignore_ascii_case("service-worker") {
                return Ok(());
            }
        }
    }
    let file = path
        .strip_prefix(prefix)
        .filter(|_| valid_host && matches!(method, "GET" | "HEAD"))
        .and_then(|path| {
            let mut path = path.replace("%20", " ");
            if path.is_empty() || path.ends_with('/') {
                path.push_str("index.html");
            }
            rev.files.iter().find(|f| f.path == path)
        });
    let (status, mime, data) =
        match file.and_then(|f| snapshot::read(dir, f).ok().map(|bytes| (&f.mime, bytes))) {
            Some((mime, data)) => ("200 OK", mime.as_str(), data),
            None => ("404 Not Found", "text/plain", b"Not found.".to_vec()),
        };
    write!(socket,"HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox allow-scripts; default-src 'self' data:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'; object-src 'none'\r\n\r\n",data.len())?;
    if method == "GET" {
        socket.write_all(&data)?;
    }
    Ok(())
}
