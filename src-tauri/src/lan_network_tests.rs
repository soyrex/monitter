use super::*;
use std::{
    io::{BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

fn address(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn magic_dns_authority_and_origin_are_exact() {
    let name = "omarchy.tail38b849.ts.net";
    let names = vec![name.to_string()];
    for valid in [
        format!("{name}:{PORT}"),
        format!("OMARCHY.TAIL38B849.TS.NET:{PORT}"),
    ] {
        assert!(valid_http_request_host(Some(&valid), &names));
    }
    for bad in [
        format!("{name}.evil.test:{PORT}"),
        format!("other.tail38b849.ts.net:{PORT}"),
        format!("user@{name}:{PORT}"),
        format!("{name}:{}", PORT + 1),
        format!("{name}:"),
    ] {
        assert!(!valid_http_request_host(Some(&bad), &names), "{bad}");
    }
    let authority = format!("{name}:{PORT}");
    let origin = format!("http://{authority}");
    assert!(same_origin(Some(&origin), Some(&authority), true));
    assert!(!same_origin(
        Some(&format!("https://{authority}")),
        Some(&authority),
        true
    ));
    assert!(!same_origin(
        Some(&format!("http://evil.test:{PORT}")),
        Some(&authority),
        true
    ));
    assert!(!same_origin(None, Some(&authority), true));
    let tls_host = format!("{name}:{TLS_PORT}");
    assert!(valid_tls_request_host(Some(&tls_host), name));
    assert!(same_tls_origin(Some(&format!("https://{tls_host}")), name));
    assert!(!same_tls_origin(Some(&format!("http://{tls_host}")), name));
    assert!(!same_tls_origin(
        Some(&format!("https://evil.{tls_host}")),
        name
    ));
    assert!(!valid_tls_request_host(
        Some(&format!("{name}:{}", TLS_PORT + 1)),
        name
    ));
}

#[test]
fn ipv6_authorities_and_local_boundaries() {
    let v6 = "fd7a:115c:a1e0::2f2c:a83a";
    let http = format!("[{v6}]:{PORT}");
    let https = format!("[{v6}]:{TLS_PORT}");
    assert_eq!(host_authority(v6, PORT), http);
    assert!(valid_host(Some(&http)));
    assert!(!valid_host(Some(&format!("{v6}:{PORT}"))));
    assert!(!valid_host(Some(&format!("[{v6}]:{}", PORT + 1))));
    assert!(valid_tls_request_host(Some(&https), v6));
    assert!(same_tls_origin(Some(&format!("https://{https}")), v6));
    assert!(!same_tls_origin(
        Some(&format!("https://{v6}:{TLS_PORT}")),
        v6
    ));
    for ip in ["100.64.0.0", "100.127.255.255", v6, "fd00::1"] {
        assert!(local_ip(address(ip)), "{ip}");
    }
    for ip in [
        "100.63.255.255",
        "100.128.0.0",
        "8.8.8.8",
        "2001:4860:4860::8888",
    ] {
        assert!(!local_ip(address(ip)), "{ip}");
    }
}

#[test]
fn interface_filter_rejects_down_public_and_duplicates() {
    let mut ips = vec![IpAddr::V4(Ipv4Addr::LOCALHOST)];
    add_interface_address(&mut ips, false, address("100.121.168.57"));
    add_interface_address(&mut ips, true, address("8.8.8.8"));
    add_interface_address(&mut ips, true, address("::"));
    add_interface_address(&mut ips, true, address("127.0.0.1"));
    add_interface_address(&mut ips, true, address("100.121.168.57"));
    add_interface_address(&mut ips, true, address("100.121.168.57"));
    add_interface_address(&mut ips, true, address("fd7a:115c:a1e0::1"));
    assert_eq!(
        ips,
        vec![
            address("127.0.0.1"),
            address("100.121.168.57"),
            address("fd7a:115c:a1e0::1")
        ]
    );
}

fn tls_handshake(
    config: Arc<rustls::ServerConfig>,
    client: Arc<rustls::ClientConfig>,
    name: rustls::pki_types::ServerName<'static>,
) -> bool {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut session = rustls::ServerConnection::new(config).unwrap();
        while session.is_handshaking() {
            if session.complete_io(&mut socket).is_err() {
                return false;
            }
        }
        true
    });
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut session = rustls::ClientConnection::new(client, name).unwrap();
    let mut success = true;
    while session.is_handshaking() {
        if session.complete_io(&mut socket).is_err() {
            success = false;
            break;
        }
    }
    drop(socket);
    let server_ok = server.join().unwrap();
    if success {
        assert!(server_ok);
    }
    success
}

#[test]
fn local_ca_certifies_exact_tailscale_ips_and_dns_name() {
    let dir = std::env::temp_dir().join(format!(
        "monitter-lan-network-test-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir(&dir).unwrap();
    let v4 = address("100.121.168.57");
    let v6 = address("fd7a:115c:a1e0::2f2c:a83a");
    let dns = "omarchy.tail38b849.ts.net";
    let config =
        TlsConfig::local_with_names(&dir.join("lan-tls.json"), &[v4, v6], &[dns.into()]).unwrap();
    let pem = config.local_ca_pem.as_ref().unwrap();
    let root = rustls_pemfile::certs(&mut BufReader::new(pem.as_bytes()))
        .next()
        .unwrap()
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(root).unwrap();
    let client = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    for ip in [v4, v6] {
        assert!(
            tls_handshake(
                config.server_config.clone(),
                client.clone(),
                rustls::pki_types::ServerName::IpAddress(ip.into())
            ),
            "{ip}"
        );
    }
    assert!(tls_handshake(
        config.server_config.clone(),
        client.clone(),
        rustls::pki_types::ServerName::try_from(dns.to_owned()).unwrap()
    ));
    assert!(!tls_handshake(
        config.server_config.clone(),
        client,
        rustls::pki_types::ServerName::try_from("other.tail38b849.ts.net".to_string()).unwrap()
    ));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ipv6_loopback_listener_coexists_with_ipv4_same_port() {
    let Some(v6) = bind_ipv6_listener(Ipv6Addr::LOCALHOST, 0).expect("bind IPv6") else {
        return;
    };
    let port = v6.local_addr().unwrap().port();
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).expect("IPv6 listener must be v6-only");
    let mut client = TcpStream::connect_timeout(
        &std::net::SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        Duration::from_secs(2),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    let (mut peer, _) = loop {
        match v6.accept() {
            Ok(pair) => break pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => panic!("IPv6 accept failed: {e}"),
        }
    };
    client.write_all(b"v6").unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 2];
    peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"v6");
    drop(v4);
}

fn named_http_request(service: Arc<Service>, root: std::path::PathBuf, request: String) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        let (stream, peer) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        handle_with_names(
            stream,
            peer,
            service,
            "123456",
            &[root],
            &Mutex::new(AuthRateLimiter::default()),
            true,
            None,
            None,
            &["omarchy.tail38b849.ts.net".into()],
        );
    });
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    socket.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    worker.join().unwrap();
    response
}

#[test]
fn named_http_handler_enforces_host_origin_and_owner_code() {
    let root =
        std::env::temp_dir().join(format!("monitter-lan-http-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let service = Service::open(None, root.join("state")).unwrap();
    let host = format!("omarchy.tail38b849.ts.net:{PORT}");
    let body = r#"{"command":"get_snapshot","args":{}}"#;
    let request = |host: &str, origin: &str, auth: &str| {
        format!("POST /api/invoke HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\n{auth}Content-Length: {}\r\n\r\n{body}", body.len())
    };
    let good_origin = format!("http://{host}");
    let unauthenticated = named_http_request(
        service.clone(),
        root.clone(),
        request(&host, &good_origin, ""),
    );
    assert!(
        unauthenticated.starts_with("HTTP/1.1 401"),
        "{unauthenticated}"
    );
    let authenticated = named_http_request(
        service.clone(),
        root.clone(),
        request(&host, &good_origin, "Authorization: Bearer 123456\r\n"),
    );
    assert!(authenticated.starts_with("HTTP/1.1 200"), "{authenticated}");
    assert!(authenticated.contains("\"ok\":true"));
    let wrong_origin = named_http_request(
        service.clone(),
        root.clone(),
        request(
            &host,
            "http://evil.test:19436",
            "Authorization: Bearer 123456\r\n",
        ),
    );
    assert!(wrong_origin.starts_with("HTTP/1.1 403"), "{wrong_origin}");
    let wrong_host = named_http_request(
        service.clone(),
        root.clone(),
        request(
            "other.tail38b849.ts.net:19436",
            &good_origin,
            "Authorization: Bearer 123456\r\n",
        ),
    );
    assert!(wrong_host.starts_with("HTTP/1.1 421"), "{wrong_host}");
    drop(service);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stop_joins_listener_before_returning() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = std::thread::spawn(move || {
        while !worker_stop.load(std::sync::atomic::Ordering::Acquire) {
            match listener.accept() {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("accept failed: {e}"),
            }
        }
    });
    let server = Server {
        stop,
        info: Info {
            urls: Vec::new(),
            token: "123456".into(),
            access_code_required: true,
            error: None,
            local_ca_pem: None,
            local_ca_fingerprint: None,
        },
        access_code: Arc::new(Mutex::new("123456".into())),
        listeners: Mutex::new(vec![worker]),
    };
    server.stop();
    let rebound = TcpListener::bind(address).expect("stop must release listener before returning");
    drop(rebound);
}

#[test]
#[ignore = "requires a running Tailscale node and MONITTER_TEST_TAILSCALE_NAME"]
fn live_tailnet_identity() {
    let expected =
        std::env::var("MONITTER_TEST_TAILSCALE_NAME").expect("set the expected local DNS name");
    let local = lan_addresses();
    let identity = lan_tailscale::discover(&local).expect("running local Tailscale identity");
    assert_eq!(identity.dns_name, expected.trim_end_matches('.'));
    assert!(!identity.addresses.is_empty());
    assert!(identity.addresses.iter().all(|ip| local.contains(ip)));
}
