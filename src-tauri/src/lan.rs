//! Small HTTP/HTTPS server for the owner LAN view.
//! It is not a general web server: connections are bounded, one request each,
//! and the only mutable endpoint is the authenticated command bridge.
use crate::Service;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[path = "lan_tailscale.rs"]
mod lan_tailscale;

pub const PORT: u16 = 19_436;
pub const TLS_PORT: u16 = 19_437;
const MAX_HEADER: usize = 16 * 1024;
/// Attachments are accepted by the ordinary bridge and can be up to 20 MiB;
/// base64 plus JSON needs headroom while still imposing a hard request cap.
const MAX_BODY: usize = 32 * 1024 * 1024;
/// Overall budget for the request head. Per-read socket timeouts alone would
/// let a slow peer trickle one byte per timeout and hold a worker slot.
const HEADER_DEADLINE: Duration = Duration::from_secs(10);
/// Overall budget for the whole request (head plus an authorized body).
const REQUEST_DEADLINE: Duration = Duration::from_secs(120);
const MAX_CONNECTIONS: usize = 24;
const MAX_FAILED_AUTH_ATTEMPTS: usize = 5;
const AUTH_COOLDOWN: Duration = Duration::from_secs(5 * 60);
/// Trusted-LAN temporary mode. Keep the access-code machinery in place so it
/// can be re-enabled without changing the HTTP contract.
pub const REQUIRE_ACCESS_CODE: bool = false;
const DEV_BRIDGE_HEADER: &str = "x-monitter-dev-bridge";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub urls: Vec<String>,
    pub token: String,
    pub access_code_required: bool,
    pub error: Option<String>,
    pub local_ca_pem: Option<String>,
    pub local_ca_fingerprint: Option<String>,
}

pub struct Server {
    stop: Arc<AtomicBool>,
    info: Info,
    access_code: Arc<Mutex<String>>,
    listeners: Mutex<Vec<thread::JoinHandle<()>>>,
}

impl Server {
    pub fn start(
        service: Arc<Service>,
        asset_roots: Vec<PathBuf>,
        tls_config_path: PathBuf,
    ) -> Result<Self, String> {
        Self::start_with_access_code(service, asset_roots, tls_config_path, REQUIRE_ACCESS_CODE)
    }

    /// Owner-native experimental host opts into authentication without changing
    /// the ordinary desktop's trusted-LAN default or its remote command surface.
    pub(crate) fn start_authenticated(
        service: Arc<Service>,
        asset_roots: Vec<PathBuf>,
        tls_config_path: PathBuf,
    ) -> Result<Self, String> {
        Self::start_with_access_code(service, asset_roots, tls_config_path, true)
    }

    fn start_with_access_code(
        service: Arc<Service>,
        asset_roots: Vec<PathBuf>,
        tls_config_path: PathBuf,
        require_access_code: bool,
    ) -> Result<Self, String> {
        let mut addresses = lan_addresses();
        let custom_tls = TlsConfig::load(&tls_config_path)?;
        let custom = custom_tls.is_some();
        let tls_listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, TLS_PORT))
            .map_err(|e| format!("LAN HTTPS server could not bind port {TLS_PORT}: {e}"))?;
        let tls_listener_v6 = bind_ipv6_listener(Ipv6Addr::UNSPECIFIED, TLS_PORT)?;
        // Custom public certificates retain the loopback-only HTTP bridge.
        let http_bind = if custom { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        let listener = TcpListener::bind((http_bind, PORT))
            .map_err(|e| format!("LAN server could not bind {http_bind}:{PORT}: {e}"))?;
        let listener_v6 = bind_ipv6_listener(
            if custom { Ipv6Addr::LOCALHOST } else { Ipv6Addr::UNSPECIFIED }, PORT)?;
        if tls_listener_v6.is_none() || listener_v6.is_none() {
            addresses.retain(IpAddr::is_ipv4);
        }
        let identity = lan_tailscale::discover(&addresses);
        let http_names: Vec<String> = if custom { Vec::new() }
            else { identity.into_iter().filter(|identity| !identity.addresses.is_empty()).map(|identity| identity.dns_name).collect() };
        let tls = match custom_tls {
            Some(config) => config,
            None => TlsConfig::local_with_names(&tls_config_path, &addresses, &http_names)?,
        };
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        tls_listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let token = match load_access_code(&tls_config_path.with_file_name("lan-access-code"))? {
            Some(code) => code,
            None => random_token()?,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let mut urls: Vec<_> = tls
            .hosts
            .iter()
            .map(|host| format!("https://{}/", host_authority(host, TLS_PORT)))
            .collect();
        if !custom {
            urls.extend(addresses.iter().map(|ip| format!("http://{}/", host_authority(&ip.to_string(), PORT))));
            urls.extend(http_names.iter().map(|host| format!("http://{}/", host_authority(host, PORT))));
        }
        let info = Info {
            urls,
            token: token.clone(),
            access_code_required: require_access_code,
            error: None,
            local_ca_pem: tls.local_ca_pem.clone(),
            local_ca_fingerprint: tls.local_ca_fingerprint.clone(),
        };
        let access_code = Arc::new(Mutex::new(token));
        let active = Arc::new(AtomicUsize::new(0));
        let auth_limiter = Arc::new(Mutex::new(AuthRateLimiter::default()));
        let thread_tls = Arc::clone(&tls.server_config);
        let thread_hosts = tls.hosts.clone();
        let thread_ca = tls.local_ca_pem.clone();
        let launch = |listener: TcpListener,
                      tls_config: Option<Arc<rustls::ServerConfig>>,
                      tls_hosts: Option<Vec<String>>,
                      name: &'static str| {
            let thread_stop = Arc::clone(&stop);
            let service = Arc::clone(&service);
            let roots = asset_roots.clone();
            let token = Arc::clone(&access_code);
            let active = Arc::clone(&active);
            let auth_limiter = Arc::clone(&auth_limiter);
            let ca_pem = thread_ca.clone();
            let http_names = http_names.clone();
            thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    while !thread_stop.load(Ordering::Acquire) {
                        match listener.accept() {
                            Ok((stream, peer)) => {
                                if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                                    active.fetch_sub(1, Ordering::AcqRel);
                                    if tls_config.is_none() {
                                        let _ = reply_busy(stream);
                                    }
                                    continue;
                                }
                                let token = token.clone();
                                let roots = roots.clone();
                                let service = Arc::clone(&service);
                                let active = Arc::clone(&active);
                                let auth_limiter = Arc::clone(&auth_limiter);
                                let tls_config = tls_config.clone();
                                let tls_hosts = tls_hosts.clone();
                                let ca_pem = ca_pem.clone();
                                let http_names = http_names.clone();
                                thread::spawn(move || {
                                    let Ok(token) = token.lock().map(|code| code.clone()) else {
                                        active.fetch_sub(1, Ordering::AcqRel);
                                        return;
                                    };
                                    let _ = stream.set_nonblocking(false);
                                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                                    if let Some(config) = tls_config {
                                        if let Ok(connection) =
                                            rustls::ServerConnection::new(config)
                                        {
                                            let tls_stream =
                                                rustls::StreamOwned::new(connection, stream);
                                            handle(
                                                tls_stream,
                                                peer,
                                                service,
                                                &token,
                                                &roots,
                                                &auth_limiter,
                                                require_access_code,
                                                tls_hosts.as_deref(),
                                                ca_pem.as_deref(),
                                            );
                                        }
                                    } else {
                                        handle_with_names(
                                            stream,
                                            peer,
                                            service,
                                            &token,
                                            &roots,
                                            &auth_limiter,
                                            require_access_code,
                                            None,
                                            ca_pem.as_deref(),
                                            &http_names,
                                        );
                                    }
                                    active.fetch_sub(1, Ordering::AcqRel);
                                });
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(40))
                            }
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|e| format!("Could not start LAN server thread: {e}"))
        };
        let mut listeners = Vec::new();
        let launched = (|| {
            listeners.push(launch(listener, None, None, "monitter-lan")?);
            if let Some(listener) = listener_v6 {
                listeners.push(launch(listener, None, None, "monitter-lan-v6")?);
            }
            listeners.push(launch(tls_listener, Some(thread_tls.clone()), Some(thread_hosts.clone()), "monitter-lan-https")?);
            if let Some(listener) = tls_listener_v6 {
                listeners.push(launch(listener, Some(thread_tls), Some(thread_hosts), "monitter-lan-https-v6")?);
            }
            Ok::<_, String>(())
        })();
        if let Err(error) = launched {
            stop.store(true, Ordering::Release);
            for listener in listeners { let _ = listener.join(); }
            return Err(error);
        }
        Ok(Self { stop, info, access_code, listeners: Mutex::new(listeners) })
    }
    pub(crate) fn set_access_code(&mut self, path: &Path, code: &str) -> Result<(), String> {
        let mut current = self.access_code.lock().map_err(|_| "LAN access-code lock failed.")?;
        save_access_code(path, code)?;
        *current = code.to_owned();
        self.info.token = code.to_owned();
        Ok(())
    }
    pub fn info(&self) -> Info {
        self.info.clone()
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        // Do not report stopped until all four listening sockets are released.
        // Accepted requests keep their own bounded worker lifetime.
        if let Ok(mut listeners) = self.listeners.lock() {
            for listener in listeners.drain(..) { let _ = listener.join(); }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TlsFileConfig {
    hostname: String,
    cert_path: PathBuf,
    key_path: PathBuf,
}

struct TlsConfig {
    hosts: Vec<String>,
    server_config: Arc<rustls::ServerConfig>,
    local_ca_pem: Option<String>,
    local_ca_fingerprint: Option<String>,
}

fn pem_certificate(der: &[u8]) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

impl TlsConfig {
    #[cfg(test)]
    fn local(config_path: &Path, addresses: &[IpAddr]) -> Result<Self, String> {
        Self::local_with_names(config_path, addresses, &[])
    }

    fn local_with_names(config_path: &Path, addresses: &[IpAddr], names: &[String]) -> Result<Self, String> {
        use rcgen::{
            BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer,
            KeyPair, KeyUsagePurpose,
        };
        let base = config_path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(base)
            .map_err(|e| format!("Could not create LAN settings directory: {e}"))?;
        let ca_dir = base.join("lan-local-ca");
        let cert_path = ca_dir.join("root.crt");
        let key_path = ca_dir.join("root.key");
        if !ca_dir.exists() {
            // A directory rename publishes both files together. Never repair an
            // incomplete or corrupt identity by silently replacing a trusted CA.
            let temp = base.join(format!(".lan-local-ca-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&temp).map_err(|e| format!("Could not create LAN CA directory: {e}"))?;
            #[cfg(unix)]
            fs::set_permissions(&temp, std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .map_err(|e| format!("Could not secure LAN CA directory: {e}"))?;
            let result = (|| -> Result<(), String> {
                let key = KeyPair::generate()
                    .map_err(|e| format!("Could not generate LAN CA key: {e}"))?;
                let mut params =
                    CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
                params
                    .distinguished_name
                    .push(DnType::CommonName, "Monitter local root CA");
                params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
                params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
                params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
                params.not_after = params.not_before + time::Duration::days(3650);
                let cert = params
                    .self_signed(&key)
                    .map_err(|e| format!("Could not generate LAN CA: {e}"))?;
                let temp_key = temp.join("root.key");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    let mut file = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .open(&temp_key)
                        .map_err(|e| format!("Could not save LAN CA key: {e}"))?;
                    file.write_all(&key.serialize_der())
                        .map_err(|e| format!("Could not write LAN CA key: {e}"))?;
                    file.sync_all()
                        .map_err(|e| format!("Could not sync LAN CA key: {e}"))?;
                }
                #[cfg(not(unix))]
                fs::write(&temp_key, key.serialize_der())
                    .map_err(|e| format!("Could not save LAN CA key: {e}"))?;
                fs::write(temp.join("root.crt"), pem_certificate(cert.der().as_ref()))
                    .map_err(|e| format!("Could not save LAN CA certificate: {e}"))?;
                fs::rename(&temp, &ca_dir)
                    .map_err(|e| format!("Could not publish LAN CA identity: {e}"))?;
                Ok(())
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(&temp);
            }
            result?;
        }
        let metadata =
            fs::symlink_metadata(&ca_dir).map_err(|e| format!("Could not inspect LAN CA: {e}"))?;
        if !metadata.file_type().is_dir() {
            return Err("LAN CA path is not a directory.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("LAN CA directory permissions must be private (0700).".into());
            }
            let key_meta = fs::symlink_metadata(&key_path)
                .map_err(|e| format!("LAN CA key is missing: {e}"))?;
            if !key_meta.file_type().is_file() || key_meta.permissions().mode() & 0o077 != 0 {
                return Err("LAN CA key must be a private regular file (0600).".into());
            }
        }
        let ca_pem = fs::read_to_string(&cert_path)
            .map_err(|e| format!("Could not read LAN CA certificate: {e}"))?;
        let ca_key_der =
            fs::read(&key_path).map_err(|e| format!("Could not read LAN CA key: {e}"))?;
        let ca_key =
            KeyPair::try_from(ca_key_der).map_err(|e| format!("Invalid LAN CA key: {e}"))?;
        let ca_der = rustls_pemfile::certs(&mut BufReader::new(ca_pem.as_bytes()))
            .next()
            .ok_or("LAN CA certificate is empty.")?
            .map_err(|e| format!("Invalid LAN CA certificate: {e}"))?;
        let (_, parsed_ca) = x509_parser::parse_x509_certificate(ca_der.as_ref())
            .map_err(|e| format!("Invalid LAN CA certificate: {e}"))?;
        if !parsed_ca.is_ca()
            || parsed_ca.public_key().subject_public_key.data.as_ref() != ca_key.public_key_raw()
            || parsed_ca.verify_signature(None).is_err()
        {
            return Err("Stored LAN CA certificate and key are invalid or do not match.".into());
        }
        let issuer = Issuer::from_ca_cert_der(&ca_der, &ca_key)
            .map_err(|e| format!("Invalid LAN CA certificate: {e}"))?;
        let fingerprint = Sha256::digest(ca_der.as_ref());
        let fingerprint = fingerprint
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":");
        let mut hosts: Vec<String> = addresses
            .iter()
            .filter(|ip| local_ip(**ip))
            .map(ToString::to_string)
            .collect();
        hosts.extend(names.iter().cloned());
        hosts.sort();
        hosts.dedup();
        let leaf_key =
            KeyPair::generate().map_err(|e| format!("Could not generate LAN TLS key: {e}"))?;
        let mut params = CertificateParams::new(hosts.clone())
            .map_err(|e| format!("Invalid LAN TLS addresses: {e}"))?;
        params
            .distinguished_name
            .push(DnType::CommonName, "Monitter LAN");
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
        params.not_after = params.not_before + time::Duration::days(365);
        let leaf = params
            .signed_by(&leaf_key, &issuer)
            .map_err(|e| format!("Could not sign LAN TLS certificate: {e}"))?;
        let certs = vec![
            rustls::pki_types::CertificateDer::from(leaf.der().to_vec()),
            ca_der,
        ];
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(leaf_key.serialize_der()).into();
        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| format!("Invalid local LAN TLS identity: {e}"))?;
        Ok(Self {
            hosts,
            server_config: Arc::new(server_config),
            local_ca_pem: Some(ca_pem),
            local_ca_fingerprint: Some(fingerprint),
        })
    }

    fn load(path: &Path) -> Result<Option<Self>, String> {
        let env_values = [
            "MONITTER_LAN_TLS_HOST",
            "MONITTER_LAN_TLS_CERT",
            "MONITTER_LAN_TLS_KEY",
        ]
        .map(std::env::var_os);
        Self::load_with_env(path, env_values)
    }

    fn load_with_env(
        path: &Path,
        env_values: [Option<std::ffi::OsString>; 3],
    ) -> Result<Option<Self>, String> {
        let any_env = env_values.iter().any(Option::is_some);
        let (hostname, cert_path, key_path) = if any_env {
            let [host, cert, key] = env_values;
            (
                host.and_then(|v| v.into_string().ok()).ok_or("MONITTER_LAN_TLS_HOST must be valid UTF-8 when TLS environment settings are used.")?,
                PathBuf::from(cert.ok_or("MONITTER_LAN_TLS_CERT is required when TLS environment settings are used.")?),
                PathBuf::from(key.ok_or("MONITTER_LAN_TLS_KEY is required when TLS environment settings are used.")?),
            )
        } else if match fs::symlink_metadata(path) {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                return Err(format!(
                    "Could not inspect LAN TLS config {}: {error}",
                    path.display()
                ));
            }
        } {
            let contents = fs::read(path)
                .map_err(|e| format!("Could not read LAN TLS config {}: {e}", path.display()))?;
            let config: TlsFileConfig = serde_json::from_slice(&contents)
                .map_err(|e| format!("Invalid LAN TLS config {}: {e}", path.display()))?;
            let base = path.parent().unwrap_or_else(|| Path::new("."));
            let cert_path = if config.cert_path.is_absolute() {
                config.cert_path
            } else {
                base.join(config.cert_path)
            };
            let key_path = if config.key_path.is_absolute() {
                config.key_path
            } else {
                base.join(config.key_path)
            };
            (config.hostname, cert_path, key_path)
        } else {
            return Ok(None);
        };
        if !valid_tls_hostname(&hostname) {
            return Err("MONITTER_LAN_TLS_HOST / hostname must be a lowercase DNS hostname without a scheme, port, or trailing dot.".into());
        }
        let cert_file = fs::File::open(&cert_path).map_err(|e| {
            format!(
                "Could not open LAN TLS certificate {}: {e}",
                cert_path.display()
            )
        })?;
        let certs = rustls_pemfile::certs(&mut BufReader::new(cert_file))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not parse LAN TLS certificate: {e}"))?;
        if certs.is_empty() {
            return Err("LAN TLS certificate file contains no certificates.".into());
        }
        let key_file = fs::File::open(&key_path)
            .map_err(|e| format!("Could not open LAN TLS key {}: {e}", key_path.display()))?;
        let key = rustls_pemfile::private_key(&mut BufReader::new(key_file))
            .map_err(|e| format!("Could not parse LAN TLS key: {e}"))?
            .ok_or("LAN TLS key file contains no supported private key.")?;
        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| format!("Invalid LAN TLS certificate/key: {e}"))?;
        Ok(Some(Self {
            hosts: vec![hostname],
            server_config: Arc::new(server_config),
            local_ca_pem: None,
            local_ca_fingerprint: None,
        }))
    }
}

fn valid_tls_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host == host.to_ascii_lowercase()
        && !host.ends_with('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn reply_busy(mut stream: TcpStream) -> Result<(), String> {
    reply(
        &mut stream,
        503,
        "text/plain",
        b"Server busy",
        Some("no-store"),
    )
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Deserialize)]
struct Invoke {
    command: String,
    #[serde(default)]
    args: Value,
}

fn handle<S: Read + Write>(
    stream: S,
    peer: SocketAddr,
    service: Arc<Service>,
    token: &str,
    roots: &[PathBuf],
    auth_limiter: &Mutex<AuthRateLimiter>,
    require_access_code: bool,
    tls_hosts: Option<&[String]>,
    ca_pem: Option<&str>,
) {
    handle_with_names(stream, peer, service, token, roots, auth_limiter, require_access_code, tls_hosts, ca_pem, &[]);
}

fn handle_with_names<S: Read + Write>(
    mut stream: S,
    peer: SocketAddr,
    service: Arc<Service>,
    token: &str,
    roots: &[PathBuf],
    auth_limiter: &Mutex<AuthRateLimiter>,
    require_access_code: bool,
    tls_hosts: Option<&[String]>,
    ca_pem: Option<&str>,
    http_names: &[String],
) {
    let result = (|| -> Result<(), String> {
        if !local_ip(peer.ip()) {
            return reply(&mut stream, 403, "text/plain", b"LAN clients only", None);
        }
        let started = Instant::now();
        // Only the bounded request head is read before Host, Origin and access
        // code are checked. The body is read only for an accepted command
        // request, so unauthenticated peers cannot make the server buffer up to
        // MAX_BODY or hold a worker while trickling a body.
        let mut request = read_request_head(&mut stream, started + HEADER_DEADLINE)?;
        // Only local IP literals or the exact self identity reported by the
        // local Tailscale daemon are trusted. Never resolve a request Host.
        let valid_host = if let Some(expected) = tls_hosts {
            expected
                .iter()
                .any(|host| valid_tls_request_host(request.headers.get("host"), host))
        } else {
            valid_http_request_host(request.headers.get("host"), http_names)
        };
        if !valid_host {
            return reply(&mut stream, 421, "text/plain", b"Invalid Host", None);
        }
        if request.method == "GET" && request.path == "/api/lan-ca.crt" {
            return match ca_pem {
                Some(pem) => reply(
                    &mut stream,
                    200,
                    "application/x-x509-ca-cert",
                    pem.as_bytes(),
                    Some("no-store"),
                ),
                None => reply(
                    &mut stream,
                    404,
                    "text/plain",
                    b"Not Found",
                    Some("no-store"),
                ),
            };
        }
        let developer_bridge = request
            .headers
            .get(DEV_BRIDGE_HEADER)
            .is_some_and(|value| value == "1");
        if request.method == "GET" && request.path == "/api/access" {
            return reply(
                &mut stream,
                200,
                "application/json",
                serde_json::json!({"required": require_access_code || developer_bridge})
                    .to_string()
                    .as_bytes(),
                Some("no-store"),
            );
        }
        if request.method == "POST" && request.path == "/api/invoke" {
            let origin_valid = if let Some(expected) = tls_hosts {
                expected.iter().any(|host| {
                    valid_tls_request_host(request.headers.get("host"), host)
                        && same_tls_origin(request.headers.get("origin"), host)
                })
            } else {
                same_origin(
                    request.headers.get("origin"),
                    request.headers.get("host"),
                    developer_bridge,
                )
            };
            if !origin_valid {
                return reply(
                    &mut stream,
                    403,
                    "application/json",
                    br#"{"ok":false,"error":"Invalid Origin"}"#,
                    None,
                );
            }
            // The lock check, code comparison, and failed-attempt increment are
            // one critical section. Otherwise simultaneous requests could all
            // compare before the fifth failure establishes the server-wide lock.
            let auth = if require_access_code || developer_bridge {
                let mut limiter = auth_limiter
                    .lock()
                    .map_err(|_| "LAN access limiter unavailable.".to_string())?;
                let now = Instant::now();
                if limiter.is_locked_at(now) {
                    AuthCheck::Locked
                } else if authorized(request.headers.get("authorization"), token) {
                    AuthCheck::Authorized
                } else {
                    limiter.record_failure_at(now);
                    AuthCheck::Unauthorized
                }
            } else {
                AuthCheck::Authorized
            };
            match auth {
                AuthCheck::Locked => {
                    return reply(
                        &mut stream,
                        429,
                        "application/json",
                        br#"{"ok":false,"error":"Too many LAN access-code attempts. Try again in five minutes."}"#,
                        Some("no-store"),
                    );
                }
                AuthCheck::Unauthorized => {
                    return reply(
                        &mut stream,
                        401,
                        "application/json",
                        br#"{"ok":false,"error":"Unauthorized"}"#,
                        None,
                    );
                }
                AuthCheck::Authorized => {}
            }
            let body = read_request_body(&mut stream, &mut request, started + REQUEST_DEADLINE)?;
            let invoke: Invoke = serde_json::from_slice(&body)
                .map_err(|_| "Invalid invoke JSON.".to_string())?;
            let body = match service.lan_invoke(&invoke.command, invoke.args) {
                Ok(result) => serde_json::json!({"ok":true,"result" : result}),
                Err(error) => serde_json::json!({"ok":false,"error":error}),
            };
            return reply(
                &mut stream,
                200,
                "application/json",
                serde_json::to_string(&body).unwrap().as_bytes(),
                Some("no-store"),
            );
        }
        if request.method != "GET" && request.method != "HEAD" {
            return reply(&mut stream, 405, "text/plain", b"Method Not Allowed", None);
        }
        let path = if request.path == "/" {
            "index.html"
        } else {
            request.path.trim_start_matches('/')
        };
        let Some(file) = asset_file(roots, path) else {
            return reply(&mut stream, 404, "text/plain", b"Not Found", None);
        };
        let mut bytes = fs::read(&file).map_err(|_| "Asset unavailable.".to_string())?;
        let content_type = content_type(&file);
        if content_type == "text/html; charset=utf-8" {
            bytes = inject_lan_marker(bytes);
        }
        if request.method == "HEAD" {
            bytes.clear();
        }
        reply(&mut stream, 200, content_type, &bytes, Some("no-store"))
    })();
    if let Err(error) = result {
        let _ = reply(
            &mut stream,
            400,
            "application/json",
            serde_json::json!({"ok":false,"error":error})
                .to_string()
                .as_bytes(),
            Some("no-store"),
        );
    }
}

fn valid_tls_request_host(host: Option<&String>, expected: &str) -> bool {
    host.is_some_and(|host| host.eq_ignore_ascii_case(&host_authority(expected, TLS_PORT)))
}

fn same_tls_origin(origin: Option<&String>, expected: &str) -> bool {
    origin.is_some_and(|origin| origin.eq_ignore_ascii_case(&format!("https://{}", host_authority(expected, TLS_PORT))))
}

enum AuthCheck {
    Authorized,
    Unauthorized,
    Locked,
}

#[derive(Default)]
struct AuthRateLimiter {
    failed_attempts: std::collections::VecDeque<Instant>,
    locked_until: Option<Instant>,
}

impl AuthRateLimiter {
    fn is_locked_at(&mut self, now: Instant) -> bool {
        if let Some(until) = self.locked_until {
            if now < until {
                return true;
            }
            self.locked_until = None;
        }
        self.discard_expired_at(now);
        false
    }

    fn record_failure_at(&mut self, now: Instant) {
        if self.is_locked_at(now) {
            return;
        }
        self.discard_expired_at(now);
        self.failed_attempts.push_back(now);
        if self.failed_attempts.len() >= MAX_FAILED_AUTH_ATTEMPTS {
            self.locked_until = Some(now + AUTH_COOLDOWN);
        }
    }

    fn discard_expired_at(&mut self, now: Instant) {
        while self
            .failed_attempts
            .front()
            .is_some_and(|attempt| now.duration_since(*attempt) >= AUTH_COOLDOWN)
        {
            self.failed_attempts.pop_front();
        }
    }
}

#[derive(Debug)]
struct Request {
    method: String,
    path: String,
    headers: std::collections::HashMap<String, String>,
    /// Bytes read past the head terminator. They are the start of the body and
    /// are consumed only by `read_request_body`.
    leftover: Vec<u8>,
}

fn past_deadline(deadline: Instant) -> bool {
    Instant::now() >= deadline
}

/// Reads and parses only the request head (at most `MAX_HEADER` bytes) within
/// `deadline`. The body is deliberately left unread.
fn read_request_head<S: Read>(stream: &mut S, deadline: Instant) -> Result<Request, String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let mut scanned = 0usize;
    let split = loop {
        // Resume the terminator scan just before the previous end so a
        // terminator split across reads is still found without rescanning.
        if let Some(at) = buf[scanned..].windows(4).position(|w| w == b"\r\n\r\n") {
            break scanned + at + 4;
        }
        if buf.len() >= MAX_HEADER {
            return Err("Invalid request headers.".into());
        }
        scanned = buf.len().saturating_sub(3);
        if past_deadline(deadline) {
            return Err("Request timed out.".into());
        }
        let want = chunk.len().min(MAX_HEADER - buf.len());
        let n = stream
            .read(&mut chunk[..want])
            .map_err(|_| "Could not read request.".to_string())?;
        if n == 0 {
            return Err("Invalid request headers.".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head =
        std::str::from_utf8(&buf[..split]).map_err(|_| "Invalid request encoding.".to_string())?;
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or("Missing request line.")?;
    let mut parts = first.split_whitespace();
    let method = parts.next().ok_or("Missing method.")?.to_string();
    let path = parts
        .next()
        .ok_or("Missing path.")?
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();
    if parts.next().is_none() || path.contains("..") {
        return Err("Invalid request path.".into());
    }
    let mut headers = std::collections::HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let leftover = buf[split..].to_vec();
    Ok(Request {
        method,
        path,
        headers,
        leftover,
    })
}

/// Reads the declared body (at most `MAX_BODY`) within `deadline`. Call only
/// after the peer, Host, Origin and access code have been accepted.
fn read_request_body<S: Read>(
    stream: &mut S,
    request: &mut Request,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let length = request
        .headers
        .get("content-length")
        .map(|v| v.parse::<usize>().map_err(|_| "Invalid content length."))
        .transpose()?
        .unwrap_or(0);
    if length > MAX_BODY {
        return Err("Request body too large.".into());
    }
    let mut body = std::mem::take(&mut request.leftover);
    body.truncate(length);
    body.reserve((length - body.len()).min(64 * 1024));
    let mut chunk = [0u8; 16 * 1024];
    while body.len() < length {
        if past_deadline(deadline) {
            return Err("Request timed out.".into());
        }
        let want = (length - body.len()).min(chunk.len());
        let n = stream
            .read(&mut chunk[..want])
            .map_err(|_| "Could not read request body.".to_string())?;
        if n == 0 {
            return Err("Truncated request body.".into());
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Ok(body)
}
fn reply<S: Write>(
    stream: &mut S,
    status: u16,
    content_type: &str,
    body: &[u8],
    cache: Option<&str>,
) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Bad Request",
    };
    write!(stream,"HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n",body.len()).map_err(|e|e.to_string())?;
    if let Some(cache) = cache {
        write!(stream, "Cache-Control: {cache}\r\n").map_err(|e| e.to_string())?;
    }
    stream
        .write_all(b"\r\n")
        .and_then(|_| stream.write_all(body))
        .map_err(|e| e.to_string())
}
fn authorized(value: Option<&String>, token: &str) -> bool {
    value
        .map(|v| {
            v.strip_prefix("Bearer ")
                .map(|t| constant_time_eq(t.as_bytes(), token.as_bytes()))
                .unwrap_or(false)
        })
        .unwrap_or(false)
}
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    };
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (*x ^ *y)) == 0
}
fn host_authority(host: &str, port: u16) -> String {
    if host.parse::<Ipv6Addr>().is_ok() { format!("[{host}]:{port}") }
    else { format!("{host}:{port}") }
}

fn valid_http_request_host(host: Option<&String>, names: &[String]) -> bool {
    valid_host(host) || host.is_some_and(|host| names.iter().any(|name|
        host.eq_ignore_ascii_case(&host_authority(name, PORT))))
}

fn valid_host(host: Option<&String>) -> bool {
    let Some(host) = host else { return false };
    let host = host.strip_suffix(&format!(":{PORT}")).unwrap_or(host);
    if let Some(ip) = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
        ip.parse::<Ipv6Addr>().map(|ip| local_ip(IpAddr::V6(ip))).unwrap_or(false)
    } else {
        host.parse::<Ipv4Addr>().map(|ip| local_ip(IpAddr::V4(ip))).unwrap_or(false)
    }
}
fn local_ip(ip: IpAddr) -> bool {
    match ip {
        // Tailscale uses the shared-address range 100.64.0.0/10, which
        // Rust deliberately excludes from RFC1918 is_private().
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            ip.is_private() || ip.is_loopback() || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(
            || ip.is_loopback() || ip.is_unique_local(), |ip| local_ip(IpAddr::V4(ip))),
    }
}
fn same_origin(origin: Option<&String>, host: Option<&String>, required: bool) -> bool {
    let Some(origin) = origin else {
        return !required;
    };
    let Some(host) = host else { return false };
    origin == &format!("http://{host}")
}
fn asset_file(roots: &[PathBuf], request: &str) -> Option<PathBuf> {
    let path = Path::new(request);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    };
    roots
        .iter()
        .map(|root| root.join(path))
        .find(|p| p.is_file())
        .or_else(|| {
            roots
                .iter()
                .map(|root| root.join("index.html"))
                .find(|p| p.is_file())
        })
}
fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|x| x.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "application/javascript",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}
fn inject_lan_marker(mut bytes: Vec<u8>) -> Vec<u8> {
    let marker = b"<meta name=\"monitter-lan\" content=\"1\">";
    // The document attribute survives SvelteKit hydration; the meta marker is
    // retained for a simple pre-hydration detection path.
    if let Some(html) = bytes
        .windows(5)
        .position(|w| w.eq_ignore_ascii_case(b"<html"))
    {
        if let Some(end) = bytes[html..].iter().position(|byte| *byte == b'>') {
            let end = html + end;
            if !bytes[html..end]
                .windows(b"data-monitter-lan".len())
                .any(|w| w == b"data-monitter-lan")
            {
                bytes.splice(end..end, b" data-monitter-lan=\"1\"".iter().copied());
            }
        }
    }
    if bytes.windows(marker.len()).any(|w| w == marker) {
        return bytes;
    };
    if let Some(at) = bytes
        .windows(6)
        .position(|w| w.eq_ignore_ascii_case(b"<head>"))
    {
        bytes.splice(at + 6..at + 6, marker.iter().copied());
    }
    bytes
}
pub(crate) fn validate_access_code(code: &str) -> Result<(), String> {
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("LAN access code must contain exactly six ASCII digits.".into());
    }
    Ok(())
}

fn load_access_code(path: &Path) -> Result<Option<String>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not inspect saved LAN access code: {error}")),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("Saved LAN access code must be a regular local file.".into());
    }
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
            return Err("Saved LAN access code must be private to the current user.".into());
        }
    }
    let code = fs::read_to_string(path).map_err(|error| format!("Could not read saved LAN access code: {error}"))?;
    validate_access_code(&code)?;
    Ok(Some(code))
}

pub(crate) fn save_access_code(path: &Path, code: &str) -> Result<(), String> {
    validate_access_code(code)?;
    let temporary = path.with_file_name(format!(".lan-access-code-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary).map_err(|error| format!("Could not create saved LAN access code: {error}"))?;
        file.write_all(code.as_bytes()).and_then(|_| file.sync_all())
            .map_err(|error| format!("Could not save LAN access code: {error}"))?;
        fs::rename(&temporary, path).map_err(|error| format!("Could not publish saved LAN access code: {error}"))?;
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&temporary); }
    result
}

#[cfg(any(not(unix), test))]
fn append_token_digits_from_uuid_bytes(token: &mut String, raw: [u8; 16]) {
    // Skip bytes 6 and 8 which carry fixed RFC 4122 version/variant bits, and
    // use < 250 rejection sampling to avoid modulo bias.
    for (index, byte) in raw.into_iter().enumerate() {
        if index == 6 || index == 8 {
            continue;
        }
        if byte < 250 {
            token.push(char::from(b'0' + byte % 10));
            if token.len() == 6 {
                break;
            }
        }
    }
}

fn random_token() -> Result<String, String> {
    let mut token = String::with_capacity(6);
    #[cfg(unix)]
    {
        let mut file = fs::File::open("/dev/urandom")
            .map_err(|e| format!("Could not create LAN access token: {e}"))?;
        // 250 is divisible by 10, so rejection sampling avoids modulo bias.
        // Keep this as a string to preserve the existing Info.token contract and
        // to retain leading zeroes in the owner-facing access code.
        while token.len() < 6 {
            let mut byte = [0u8; 1];
            file.read_exact(&mut byte)
                .map_err(|e| format!("Could not create LAN access token: {e}"))?;
            if byte[0] < 250 {
                token.push(char::from(b'0' + byte[0] % 10));
            }
        }
    }
    #[cfg(not(unix))]
    {
        // On non-Unix platforms, draw OS CSPRNG entropy via uuid v4 (getrandom)
        // instead of returning an empty access code.
        while token.len() < 6 {
            append_token_digits_from_uuid_bytes(&mut token, *uuid::Uuid::new_v4().as_bytes());
        }
    }
    validate_access_code(&token)?;
    Ok(token)
}
pub(crate) fn lan_addresses() -> Vec<IpAddr> {
    let mut result = vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    #[cfg(target_os = "linux")]
    {
        let mut interfaces = std::ptr::null_mut();
        // getifaddrs owns the linked list until freeifaddrs is called.
        if unsafe { libc::getifaddrs(&mut interfaces) } == 0 {
            let mut current = interfaces;
            while !current.is_null() {
                let interface = unsafe { &*current };
                if !interface.ifa_addr.is_null() {
                    let family = unsafe { (*interface.ifa_addr).sa_family as i32 };
                    if family == libc::AF_INET {
                        let address = unsafe { &*(interface.ifa_addr as *const libc::sockaddr_in) };
                        let ip = Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes());
                        add_linux_interface_address(&mut result, interface.ifa_flags, ip);
                    } else if family == libc::AF_INET6 {
                        let address = unsafe { &*(interface.ifa_addr as *const libc::sockaddr_in6) };
                        add_interface_address(&mut result, interface.ifa_flags & libc::IFF_UP as libc::c_uint != 0,
                            IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)));
                    }
                }
                current = interface.ifa_next;
            }
            unsafe { libc::freeifaddrs(interfaces) };
        }
    }
    #[cfg(not(target_os = "linux"))]
    if let Ok(output) = std::process::Command::new("/sbin/ifconfig").output() {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            if words.get(0) == Some(&"inet") {
                if let Some(ip) = words.get(1).and_then(|v| v.parse::<Ipv4Addr>().ok()) {
                    if !ip.is_loopback() && !result.contains(&IpAddr::V4(ip)) {
                        result.push(IpAddr::V4(ip));
                    }
                }
            }
        }
    }
    result.retain(|ip| local_ip(*ip));
    result
}

fn bind_ipv6_listener(ip: Ipv6Addr, port: u16) -> Result<Option<TcpListener>, String> {
    use socket2::{Domain, Protocol, Socket, Type};
    let bind = || -> std::io::Result<TcpListener> {
        let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        socket.set_only_v6(true)?;
        socket.bind(&SocketAddr::new(IpAddr::V6(ip), port).into())?;
        socket.listen(128)?;
        socket.set_nonblocking(true)?;
        Ok(socket.into())
    };
    match bind() {
        Ok(listener) => Ok(Some(listener)),
        Err(error) if matches!(error.kind(), std::io::ErrorKind::Unsupported | std::io::ErrorKind::AddrNotAvailable)
            || error.raw_os_error() == Some(if cfg!(windows) { 10047 } else { libc::EAFNOSUPPORT }) => Ok(None),
        Err(error) => Err(format!("LAN server could not bind [{ip}]:{port}: {error}")),
    }
}

fn add_interface_address(result: &mut Vec<IpAddr>, up: bool, ip: IpAddr) {
    if up && !ip.is_loopback() && !ip.is_unspecified() && local_ip(ip) && !result.contains(&ip) {
        result.push(ip);
    }
}

#[cfg(target_os = "linux")]
fn add_linux_interface_address(result: &mut Vec<IpAddr>, flags: libc::c_uint, ip: Ipv4Addr) {
    add_interface_address(result, flags & libc::IFF_UP as libc::c_uint != 0, IpAddr::V4(ip));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_interface_addresses_filter_down_loopback_unspecified_and_duplicates() {
        let mut addresses = vec![IpAddr::V4(Ipv4Addr::LOCALHOST)];
        let up = libc::IFF_UP as libc::c_uint;
        let lan = Ipv4Addr::new(192, 168, 1, 42);
        add_linux_interface_address(&mut addresses, 0, Ipv4Addr::new(10, 0, 0, 1));
        add_linux_interface_address(&mut addresses, up, Ipv4Addr::LOCALHOST);
        add_linux_interface_address(&mut addresses, up, Ipv4Addr::UNSPECIFIED);
        add_linux_interface_address(&mut addresses, up, lan);
        add_linux_interface_address(&mut addresses, up, lan);
        assert_eq!(addresses, vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V4(lan)]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_interface_discovery_includes_loopback_once() {
        let addresses = lan_addresses();
        assert_eq!(addresses.iter().filter(|ip| **ip == IpAddr::V4(Ipv4Addr::LOCALHOST)).count(), 1);
    }

    #[test]
    fn tailscale_addresses_are_allowed_without_allowing_public_neighbors() {
        for address in ["100.64.0.0", "100.121.138.9", "100.127.255.255"] {
            assert!(local_ip(address.parse().unwrap()));
            assert!(valid_host(Some(&format!("{address}:{PORT}"))));
        }
        for address in ["100.63.255.255", "100.128.0.0", "8.8.8.8"] {
            assert!(!local_ip(address.parse().unwrap()));
            assert!(!valid_host(Some(&format!("{address}:{PORT}"))));
        }
    }

    #[test]
    fn rejects_non_literal_host_and_escape() {
        assert!(!valid_host(Some(&"evil.test:19436".into())));
        assert!(valid_host(Some(&"192.168.1.9:19436".into())));
        assert!(asset_file(&[PathBuf::from("/tmp")], "../x").is_none());
    }

    #[test]
    fn https_host_and_origin_must_match_configured_authority_exactly() {
        let host = "monitter.example.test:19437".to_string();
        let origin = "https://monitter.example.test:19437".to_string();
        assert!(valid_tls_request_host(Some(&host), "monitter.example.test"));
        assert!(same_tls_origin(Some(&origin), "monitter.example.test"));
        assert!(!valid_tls_request_host(
            Some(&"192.168.1.9:19437".into()),
            "monitter.example.test"
        ));
        assert!(!valid_tls_request_host(
            Some(&"monitter.example.test".into()),
            "monitter.example.test"
        ));
        assert!(!same_tls_origin(
            Some(&"http://monitter.example.test:19437".into()),
            "monitter.example.test"
        ));
        assert!(!same_tls_origin(
            Some(&"https://evil.example.test:19437".into()),
            "monitter.example.test"
        ));
        assert!(!same_tls_origin(None, "monitter.example.test"));
    }

    #[test]
    fn rustls_server_completes_a_trusted_loopback_handshake() {
        let generated = rcgen::generate_simple_self_signed(vec!["monitter.example.test".into()])
            .expect("generate ephemeral test certificate");
        let certificate = rustls::pki_types::CertificateDer::from(generated.cert.der().to_vec());
        let key =
            rustls::pki_types::PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der())
                .into();
        let server_config = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![certificate.clone()], key)
                .expect("certificate and ephemeral key match"),
        );
        let mut roots = rustls::RootCertStore::empty();
        roots.add(certificate).expect("test certificate parses");
        let client_config = Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let connection = rustls::ServerConnection::new(server_config).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let mut byte = [0; 1];
            stream.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [b'x']);
            stream.write_all(b"y").unwrap();
        });
        let socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server_name = rustls::pki_types::ServerName::try_from("monitter.example.test").unwrap();
        let connection = rustls::ClientConnection::new(client_config, server_name).unwrap();
        let mut stream = rustls::StreamOwned::new(connection, socket);
        stream.write_all(b"x").unwrap();
        let mut response = [0; 1];
        stream.read_exact(&mut response).unwrap();
        assert_eq!(response, [b'y']);
        server.join().unwrap();
    }

    #[test]
    fn local_ca_persists_and_trusts_an_ip_certificate() {
        let base =
            std::env::temp_dir().join(format!("monitter-local-ca-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&base).unwrap();
        let path = base.join("lan-tls.json");
        let addresses = [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)),
        ];
        let first = TlsConfig::local(&path, &addresses).unwrap();
        let fingerprint = first.local_ca_fingerprint.clone().unwrap();
        let root = fs::read(base.join("lan-local-ca/root.crt")).unwrap();
        let second = TlsConfig::local(&path, &addresses).unwrap();
        assert_eq!(fingerprint, second.local_ca_fingerprint.unwrap());
        assert_eq!(root, fs::read(base.join("lan-local-ca/root.crt")).unwrap());
        assert_eq!(first.hosts, vec!["127.0.0.1", "192.168.1.9"]);
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(
                rustls_pemfile::certs(&mut BufReader::new(root.as_slice()))
                    .next()
                    .unwrap()
                    .unwrap(),
            )
            .unwrap();
        let client_config = Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server_config = Arc::clone(&first.server_config);
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let connection = rustls::ServerConnection::new(server_config).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [b'x']);
            stream.write_all(b"y").unwrap();
        });
        let socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server_name =
            rustls::pki_types::ServerName::IpAddress(Ipv4Addr::new(192, 168, 1, 9).into());
        let connection = rustls::ClientConnection::new(client_config, server_name).unwrap();
        let mut stream = rustls::StreamOwned::new(connection, socket);
        stream.write_all(b"x").unwrap();
        let mut response = [0];
        stream.read_exact(&mut response).unwrap();
        assert_eq!(response, [b'y']);
        server.join().unwrap();
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn incomplete_local_ca_is_not_replaced() {
        let base = std::env::temp_dir().join(format!(
            "monitter-local-ca-corrupt-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(base.join("lan-local-ca")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(
            base.join("lan-local-ca"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let path = base.join("lan-tls.json");
        assert!(TlsConfig::local(&path, &[IpAddr::V4(Ipv4Addr::LOCALHOST)]).is_err());
        assert!(!base.join("lan-local-ca/root.key").exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn tls_configuration_rejects_partial_environment_and_invalid_file_config() {
        let missing = PathBuf::from(format!(
            "/tmp/monitter-tls-missing-{}.json",
            uuid::Uuid::new_v4()
        ));
        let partial = [Some("monitter.example.test".into()), None, None];
        assert!(
            matches!(TlsConfig::load_with_env(&missing, partial), Err(error) if error.contains("MONITTER_LAN_TLS_CERT"))
        );

        let path =
            std::env::temp_dir().join(format!("monitter-tls-config-{}.json", uuid::Uuid::new_v4()));
        fs::write(
            &path,
            r#"{"hostname":"https://evil.test","certPath":"cert.pem","keyPath":"key.pem"}"#,
        )
        .unwrap();
        assert!(
            matches!(TlsConfig::load_with_env(&path, [None, None, None]), Err(error) if error.contains("lowercase DNS hostname"))
        );
        fs::write(
            &path,
            r#"{"hostname":"monitter.example.test","certPath":"absent-cert.pem","keyPath":"absent-key.pem"}"#,
        )
        .unwrap();
        assert!(
            matches!(TlsConfig::load_with_env(&path, [None, None, None]), Err(error) if error.contains("Could not open LAN TLS certificate"))
        );
        let _ = fs::remove_file(path);

        #[cfg(unix)]
        {
            let broken_link = std::env::temp_dir().join(format!(
                "monitter-tls-broken-link-{}.json",
                uuid::Uuid::new_v4()
            ));
            std::os::unix::fs::symlink(&missing, &broken_link).unwrap();
            assert!(
                matches!(TlsConfig::load_with_env(&broken_link, [None, None, None]), Err(error) if error.contains("Could not read LAN TLS config"))
            );
            let _ = fs::remove_file(broken_link);
        }
    }
    #[test]
    fn token_compare_requires_full_match() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[test]
    fn saved_access_code_survives_reload_and_invalid_updates() {
        let dir = std::env::temp_dir().join(format!("monitter-fixed-code-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("lan-access-code");
        assert_eq!(load_access_code(&path).unwrap(), None);
        save_access_code(&path, "012345").unwrap();
        assert_eq!(load_access_code(&path).unwrap().as_deref(), Some("012345"));
        for invalid in ["12345", "1234567", "abcdef", "１２３４５６", "12345\n"] {
            assert!(save_access_code(&path, invalid).is_err());
            assert_eq!(load_access_code(&path).unwrap().as_deref(), Some("012345"));
        }
        #[cfg(unix)] {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_access_code(&path).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn access_code_is_six_ascii_digits() {
        for _ in 0..32 {
            let code = random_token().unwrap();
            assert_eq!(code.len(), 6);
            assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
        }
    }

    #[test]
    fn auth_limiter_locks_after_five_failures_and_expires_at_boundary() {
        let mut limiter = AuthRateLimiter::default();
        let start = Instant::now();
        for offset in 0..MAX_FAILED_AUTH_ATTEMPTS {
            limiter.record_failure_at(start + Duration::from_secs(offset as u64));
        }
        assert!(limiter.is_locked_at(start + Duration::from_secs(4)));
        assert!(limiter.is_locked_at(start + AUTH_COOLDOWN + Duration::from_secs(3)));
        assert!(!limiter.is_locked_at(start + AUTH_COOLDOWN + Duration::from_secs(4)));
        assert!(limiter.failed_attempts.is_empty());
    }

    #[test]
    fn auth_limiter_counts_concurrent_failures_server_wide() {
        let limiter = Arc::new(Mutex::new(AuthRateLimiter::default()));
        let start = Instant::now();
        let mut workers = Vec::new();
        for _ in 0..MAX_FAILED_AUTH_ATTEMPTS {
            let limiter = Arc::clone(&limiter);
            workers.push(thread::spawn(move || {
                limiter.lock().unwrap().record_failure_at(start);
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(limiter.lock().unwrap().is_locked_at(start));
    }

    #[test]
    fn live_assets_take_precedence_and_update_without_server_restart() {
        let root =
            std::env::temp_dir().join(format!("monitter-lan-roots-{}", uuid::Uuid::new_v4()));
        let live = root.join("lan-web");
        let bundled = root.join("bundled");
        fs::create_dir_all(&bundled).unwrap();
        fs::write(bundled.join("index.html"), "bundled index").unwrap();
        let roots = [live.clone(), bundled.clone()];

        // Before a live publish exists, the bundled UI remains available.
        let selected = asset_file(&roots, "index.html").unwrap();
        assert_eq!(fs::read_to_string(selected).unwrap(), "bundled index");

        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("index.html"), "live version one").unwrap();
        let selected = asset_file(&roots, "index.html").unwrap();
        assert_eq!(fs::read_to_string(selected).unwrap(), "live version one");

        // asset_file and the request handler read from disk per request, so a
        // later atomic index replacement is observed without a server restart.
        fs::write(live.join("index.html"), "live version two").unwrap();
        let selected = asset_file(&roots, "index.html").unwrap();
        assert_eq!(fs::read_to_string(selected).unwrap(), "live version two");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn developer_bridge_requires_a_code_without_changing_unrestricted_lan_mode() {
        let root =
            std::env::temp_dir().join(format!("monitter-lan-access-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let service = Service::open(None, root.join("state")).unwrap();
        let limiter = Arc::new(Mutex::new(AuthRateLimiter::default()));
        let body = r#"{"command":"get_snapshot","args":{}}"#;
        let request = format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let unrestricted = one_request_with_limiter(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &request,
            Arc::clone(&limiter),
            false,
        );
        assert!(unrestricted.starts_with("HTTP/1.1 200"));
        assert!(limiter.lock().unwrap().failed_attempts.is_empty());

        let dev_bridge_unauthorized = one_request_with_limiter(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &format!(
                "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nOrigin: http://127.0.0.1:19436\r\nX-Monitter-Dev-Bridge: 1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
            Arc::clone(&limiter),
            false,
        );
        assert!(dev_bridge_unauthorized.starts_with("HTTP/1.1 401"));

        let dev_bridge_missing_origin = one_request_with_limiter(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &format!(
                "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nX-Monitter-Dev-Bridge: 1\r\nAuthorization: Bearer owner-token\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
            Arc::clone(&limiter),
            false,
        );
        assert!(dev_bridge_missing_origin.starts_with("HTTP/1.1 403"));

        let dev_bridge_access = one_request_with_limiter(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            "GET /api/access HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nX-Monitter-Dev-Bridge: 1\r\n\r\n",
            Arc::clone(&limiter),
            false,
        );
        assert!(dev_bridge_access.starts_with("HTTP/1.1 200"));
        assert!(dev_bridge_access.contains("\"required\":true"));

        let protected_limiter = Arc::new(Mutex::new(AuthRateLimiter::default()));
        for _ in 0..MAX_FAILED_AUTH_ATTEMPTS {
            let denied = one_request_with_limiter(
                Arc::clone(&service),
                root.clone(),
                "owner-token",
                &request,
                Arc::clone(&protected_limiter),
                true,
            );
            assert!(denied.starts_with("HTTP/1.1 401"));
        }
        let locked = one_request_with_limiter(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &request,
            protected_limiter,
            true,
        );
        assert!(locked.starts_with("HTTP/1.1 429"));

        let invalid_host = one_request(
            service,
            root.clone(),
            "owner-token",
            "GET /api/access HTTP/1.1\r\nHost: not-a-lan-host\r\n\r\n",
        );
        assert!(invalid_host.starts_with("HTTP/1.1 421"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn developer_bridge_renderer_reload_preserves_task_and_run_identity() {
        let root =
            std::env::temp_dir().join(format!("monitter-dev-ui-state-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let service = Service::open(None, root.join("state")).unwrap();
        let agent_id = service.snapshot().unwrap().agents[0].id.clone();
        let task = service
            .create_task(crate::model::CreateTaskInput {
                agent_id,
                title: "Developer UI state fixture".into(),
                native_session_id: Some("native-session-fixture".into()),
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap();
        service
            .mutate(None, |snapshot| {
                snapshot
                    .tasks
                    .iter_mut()
                    .find(|item| item.id == task.id)
                    .unwrap()
                    .status = "running".into();
                Ok(())
            })
            .unwrap();
        let control = service.reserve_run(&task.id).unwrap();
        control.mark_resident();
        let run_id = control.current_run_id().unwrap();
        let body = r#"{"command":"get_ui_snapshot","args":{}}"#;
        let request = format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nOrigin: http://127.0.0.1:19436\r\nX-Monitter-Dev-Bridge: 1\r\nAuthorization: Bearer owner-token\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );

        for _ in 0..3 {
            let response = one_request(Arc::clone(&service), root.clone(), "owner-token", &request);
            assert!(response.starts_with("HTTP/1.1 200"));
            let value: Value =
                serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
            let projected = value["result"]["snapshot"]["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["id"].as_str() == Some(task.id.as_str()))
                .unwrap();
            assert_eq!(projected["id"].as_str(), Some(task.id.as_str()));
            assert_eq!(
                projected["nativeSessionId"].as_str(),
                Some("native-session-fixture")
            );
            assert_eq!(projected["status"].as_str(), Some("running"));
            let resident = service.resident_control(&task.id).unwrap().unwrap();
            assert!(Arc::ptr_eq(&resident, &control));
            assert_eq!(resident.current_run_id().unwrap(), run_id);
        }

        control.cancel();
        service.release_run(&task.id);
        let _ = fs::remove_dir_all(root);
    }

    fn one_request(service: Arc<Service>, root: PathBuf, token: &str, request: &str) -> String {
        one_request_with_limiter(
            service,
            root,
            token,
            request,
            Arc::new(Mutex::new(AuthRateLimiter::default())),
            true,
        )
    }

    fn one_request_with_limiter(
        service: Arc<Service>,
        root: PathBuf,
        token: &str,
        request: &str,
        limiter: Arc<Mutex<AuthRateLimiter>>,
        require_access_code: bool,
    ) -> String {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let token = token.to_string();
        let thread = thread::spawn(move || {
            let (stream, peer) = listener.accept().unwrap();
            // Reproduce the accepted socket flags on macOS explicitly on all OSes.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            handle(
                stream,
                peer,
                service,
                &token,
                &[root],
                &limiter,
                require_access_code,
                None,
                None,
            );
        });
        let mut client = TcpStream::connect(address).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        thread.join().unwrap();
        response
    }

    #[test]
    fn http_requires_token_and_serves_authenticated_snapshot_and_assets() {
        let root = std::env::temp_dir().join(format!("monitter-lan-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("index.html"),
            "<html><head></head><body>Monitter</body></html>",
        )
        .unwrap();
        let service = Service::open(None, root.join("state")).unwrap();
        let body = r#"{"command":"get_snapshot","args":{}}"#;
        let unauthorized = one_request(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &format!(
                "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(unauthorized.starts_with("HTTP/1.1 401"));
        let authorized = one_request(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            &format!(
                "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:19436\r\nAuthorization: Bearer owner-token\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(authorized.starts_with("HTTP/1.1 200"));
        assert!(authorized.contains("\"ok\":true"));
        let asset = one_request(
            Arc::clone(&service),
            root.clone(),
            "owner-token",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:19436\r\n\r\n",
        );
        assert!(asset.starts_with("HTTP/1.1 200"));
        assert!(asset.contains("data-monitter-lan=\"1\""));
        assert!(asset.contains("monitter-lan\" content=\"1\""));
        let large_body = "x".repeat(8 * 1024 * 1024);
        fs::write(root.join("large.txt"), &large_body).unwrap();
        let large = one_request(
            service,
            root.clone(),
            "owner-token",
            "GET /large.txt HTTP/1.1\r\nHost: 127.0.0.1:19436\r\n\r\n",
        );
        let (headers, received) = large.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert_eq!(received, large_body);
        let _ = fs::remove_dir_all(root);
    }

    struct HeaderOnlyStream {
        head: Vec<u8>,
        pos: usize,
        reads: usize,
        body_reads: usize,
        written: Vec<u8>,
    }

    impl HeaderOnlyStream {
        fn new(head: &str) -> Self {
            Self {
                head: head.as_bytes().to_vec(),
                pos: 0,
                reads: 0,
                body_reads: 0,
                written: Vec::new(),
            }
        }

        fn response(&self) -> String {
            String::from_utf8_lossy(&self.written).into_owned()
        }
    }

    impl Read for HeaderOnlyStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            if self.pos >= self.head.len() {
                self.body_reads += 1;
                return Err(std::io::Error::other("unexpected body read before auth"));
            }
            let count = (self.head.len() - self.pos).min(buf.len());
            buf[..count].copy_from_slice(&self.head[self.pos..self.pos + count]);
            self.pos += count;
            Ok(count)
        }
    }

    impl Write for HeaderOnlyStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn pre_auth_rejections_never_read_request_body() {
        let root = std::env::temp_dir().join(format!("monitter-lan-preauth-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let service = Service::open(None, root.join("state")).unwrap();
        let local_peer = SocketAddr::from((Ipv4Addr::LOCALHOST, 54321));
        let public_peer = SocketAddr::from((Ipv4Addr::new(8, 8, 8, 8), 54321));
        let oversized = MAX_BODY + 1024;

        // 1. Non-local peer is rejected before reading even the headers.
        let mut stream = HeaderOnlyStream::new(&format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nContent-Length: {oversized}\r\n\r\n"
        ));
        handle(
            &mut stream,
            public_peer,
            Arc::clone(&service),
            "123456",
            std::slice::from_ref(&root),
            &Mutex::new(AuthRateLimiter::default()),
            true,
            None,
            None,
        );
        assert!(stream.response().starts_with("HTTP/1.1 403"));
        assert_eq!(stream.reads, 0);

        // 2. Invalid Host is rejected before reading the body.
        let mut stream = HeaderOnlyStream::new(&format!(
            "POST /api/invoke HTTP/1.1\r\nHost: evil.test:{PORT}\r\nContent-Length: {oversized}\r\n\r\n"
        ));
        handle(
            &mut stream,
            local_peer,
            Arc::clone(&service),
            "123456",
            std::slice::from_ref(&root),
            &Mutex::new(AuthRateLimiter::default()),
            true,
            None,
            None,
        );
        assert!(stream.response().starts_with("HTTP/1.1 421"));
        assert_eq!(stream.body_reads, 0);

        // 3. Invalid Origin is rejected before reading the body.
        let mut stream = HeaderOnlyStream::new(&format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nOrigin: http://evil.test:{PORT}\r\nContent-Length: {oversized}\r\n\r\n"
        ));
        handle(
            &mut stream,
            local_peer,
            Arc::clone(&service),
            "123456",
            std::slice::from_ref(&root),
            &Mutex::new(AuthRateLimiter::default()),
            true,
            None,
            None,
        );
        assert!(stream.response().starts_with("HTTP/1.1 403"));
        assert_eq!(stream.body_reads, 0);

        // 4. Unauthorized request is rejected with 401 before reading the body.
        let limiter = Mutex::new(AuthRateLimiter::default());
        let mut stream = HeaderOnlyStream::new(&format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nContent-Length: {oversized}\r\n\r\n"
        ));
        handle(
            &mut stream,
            local_peer,
            Arc::clone(&service),
            "123456",
            std::slice::from_ref(&root),
            &limiter,
            true,
            None,
            None,
        );
        assert!(stream.response().starts_with("HTTP/1.1 401"));
        assert_eq!(stream.body_reads, 0);

        // 5. Locked auth limiter rejects with 429 before reading the body.
        {
            let mut guard = limiter.lock().unwrap();
            let now = Instant::now();
            for _ in 0..MAX_FAILED_AUTH_ATTEMPTS {
                guard.record_failure_at(now);
            }
        }
        let mut stream = HeaderOnlyStream::new(&format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nAuthorization: Bearer 123456\r\nContent-Length: {oversized}\r\n\r\n"
        ));
        handle(
            &mut stream,
            local_peer,
            service,
            "123456",
            std::slice::from_ref(&root),
            &limiter,
            true,
            None,
            None,
        );
        assert!(stream.response().starts_with("HTTP/1.1 429"));
        assert_eq!(stream.body_reads, 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn request_head_and_body_enforce_limits_and_deadlines() {
        // Header exceeding MAX_HEADER is rejected.
        let oversized_head = format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nX-Pad: {}\r\n\r\n",
            "a".repeat(MAX_HEADER)
        );
        let mut cursor = std::io::Cursor::new(oversized_head.into_bytes());
        assert_eq!(
            read_request_head(&mut cursor, Instant::now() + HEADER_DEADLINE).unwrap_err(),
            "Invalid request headers."
        );

        // Header near MAX_HEADER with piggybacked body bytes succeeds and
        // read_request_body reassembles leftover + remaining bytes.
        let body_text = "payload-".repeat(512);
        let pad_len = MAX_HEADER - 256;
        let wire = format!(
            "POST /api/invoke HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nX-Pad: {}\r\nContent-Length: {}\r\n\r\n{}",
            "p".repeat(pad_len),
            body_text.len(),
            body_text
        );
        let mut cursor = std::io::Cursor::new(wire.into_bytes());
        let mut req = read_request_head(&mut cursor, Instant::now() + HEADER_DEADLINE).unwrap();
        let body = read_request_body(&mut cursor, &mut req, Instant::now() + REQUEST_DEADLINE).unwrap();
        assert_eq!(body, body_text.as_bytes());

        // Expired deadlines fail promptly with timeout errors.
        let expired = Instant::now() - Duration::from_secs(1);
        let mut cursor = std::io::Cursor::new(b"GET / HTTP/1.1\r\nHost: 127.0.0.1:19436\r\n\r\n".to_vec());
        assert_eq!(
            read_request_head(&mut cursor, expired).unwrap_err(),
            "Request timed out."
        );

        let mut req = Request {
            method: "POST".into(),
            path: "/api/invoke".into(),
            headers: std::collections::HashMap::from([("content-length".into(), "8".into())]),
            leftover: b"ab".to_vec(),
        };
        let mut rest = std::io::Cursor::new(b"cdefgh".to_vec());
        assert_eq!(
            read_request_body(&mut rest, &mut req, expired).unwrap_err(),
            "Request timed out."
        );
    }

    #[test]
    fn uuid_byte_token_fallback_skips_fixed_bits_and_rejects_bias() {
        let mut token = String::new();
        // Bytes 6 and 8 (version/variant) must be skipped, and >= 250 rejected.
        let raw = [250, 255, 10, 21, 32, 43, 99, 54, 88, 65, 76, 87, 0, 1, 2, 3];
        append_token_digits_from_uuid_bytes(&mut token, raw);
        assert_eq!(token, "012345");
        assert!(validate_access_code(&token).is_ok());
    }
}

#[cfg(test)]
#[path = "lan_network_tests.rs"]
mod network_tests;
