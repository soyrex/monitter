use super::*;
use std::io::{Read, Write};
use SitesAction::*;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sites-{}", id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("public")).unwrap();
        fs::write(path.join("public/index.html"),"<title>Local test</title><link rel=stylesheet href=style.css><h1>Version one</h1><script src=app.js></script>").unwrap();
        fs::write(path.join("public/style.css"), "h1{color:rgb(10, 20, 30)}").unwrap();
        fs::write(
            path.join("public/app.js"),
            "document.querySelector('h1').dataset.ready = 'yes'",
        )
        .unwrap();
        Self(path)
    }
    fn stage(&self, sites: &Sites, site_id: Option<String>) -> SiteView {
        sites
            .run(
                Stage {
                    task_id: "local".into(),
                    path: "public".into(),
                    title: "Demo".into(),
                    site_id,
                },
                Some(&self.0),
                Some("local"),
            )
            .unwrap()
            .sites
            .remove(0)
    }
    fn configure(&self, port: u16) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.0.join("sites/relay.json");
        fs::write(
            &path,
            format!(r#"{{"relay":"http://127.0.0.1:{port}","token":"local-operator-token"}}"#),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn publish(site: &SiteView, slug: &str, hostname: &str, password: &str) -> SitesAction {
    Publish {
        site_id: site.id.clone(),
        revision: site.revision.clone(),
        slug: slug.into(),
        hostname: hostname.into(),
        password: password.into(),
        expires_at: 0,
    }
}
fn http(url: &str) -> String {
    let url = url::Url::parse(url).unwrap();
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n",
        url.path()
    )
    .unwrap();
    let mut result = String::new();
    stream.read_to_string(&mut result).unwrap();
    result
}
#[test]
fn sites_local_preview_and_draft_authority() {
    let fixture = Fixture::new();
    let sites = Sites::new(&fixture.0);
    let first = fixture.stage(&sites, None);
    assert_eq!(first.files.len(), 3);
    let preview = || Preview {
        site_id: first.id.clone(),
        revision: first.revision.clone(),
    };
    assert!(sites.run(preview(), None, Some("other")).is_err());
    assert!(sites
        .run(publish(&first, "demo", "", ""), None, None)
        .is_err());
    let url = sites
        .run(preview(), None, Some("local"))
        .unwrap()
        .preview_url
        .unwrap();
    assert!(http(&url).contains("Version one"));
    assert!(http(&(url.clone() + "style.css")).contains("rgb(10"));
    assert!(http(&(url.clone() + "private.txt")).starts_with("HTTP/1.1 404"));
    assert!(http(&(url.clone() + "app.js")).contains("dataset.ready"));
    let origin = url.split('/').take(3).collect::<Vec<_>>().join("/");
    assert!(http(&(origin + "/index.html")).starts_with("HTTP/1.1 404"));
    fs::write(fixture.0.join("public/index.html"), "new edit").unwrap();
    assert!(http(&url).contains("Version one"));
    fixture.configure(1);
    assert!(sites
        .run(publish(&first, "demo", "", ""), None, Some("local"))
        .is_err());
    assert!(sites
        .run(Pause { paused: true }, None, Some("local"))
        .is_err());
    assert!(sites
        .run(
            Remove {
                site_id: first.id.clone()
            },
            None,
            Some("local")
        )
        .is_err());
    assert!(sites.run(List, None, Some("local")).is_err());
    let second = fixture.stage(&sites, Some(first.id.clone()));
    assert_ne!(first.revision, second.revision);
    assert!(sites
        .run(publish(&first, "demo", "", ""), None, None)
        .is_err());
    assert!(sites.run(preview(), None, None).is_err());
    assert!(!sites.root.join(first.revision).exists());
}

#[test]
fn sites_publish_update_restart_pause_rollback_and_unpublish() {
    let fixture = Fixture::new();
    let sites = Sites::new(&fixture.0);
    let a = fixture.stage(&sites, None);
    fixture.configure(1);
    for domain in [
        "https://example.com",
        "x/y",
        "127.0.0.1",
        "bad:123",
        "a..cat",
        "share.example.com@bad.org",
        "a\r\nb.cat",
    ] {
        assert!(sites
            .run(publish(&a, "demo", domain, ""), None, None)
            .is_err());
    }
    assert!(sites
        .run(publish(&a, "../foo", "", ""), None, None)
        .is_err());
    assert!(sites
        .run(publish(&a, "demo", "", "bad"), None, None)
        .is_err());
    let state = sites
        .run(
            publish(&a, "demo", "share.example.com", "secure-test-value"),
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        state.sites[0].url.as_deref(),
        Some("https://share.example.com/demo/")
    );
    let serialized = serde_json::to_string(&state).unwrap();
    assert!(
        !serialized.contains("secure-test-value") && !serialized.contains("local-operator-token")
    );
    assert!(!fs::read_to_string(sites.root.join("library.json"))
        .unwrap()
        .contains("secure-test-value"));
    fs::write(fixture.0.join("public/index.html"), "changed").unwrap();
    let b = fixture.stage(&sites, Some(a.id.clone()));
    assert_eq!(b.published.as_ref(), Some(&a.revision));
    let updated = sites
        .run(publish(&b, "", "share.example.com", ""), None, None)
        .unwrap();
    assert!(updated.sites[0].protected);
    assert_eq!(updated.sites[0].url, state.sites[0].url);
    assert_eq!(updated.sites[0].previous.as_ref(), Some(&a.revision));
    let restored = sites
        .run(
            Rollback {
                site_id: b.id.clone(),
                revision: a.revision.clone(),
            },
            None,
            None,
        )
        .unwrap();
    assert_eq!(restored.sites[0].published, Some(a.revision));
    sites.run(Pause { paused: true }, None, None).unwrap();
    sites.stop();
    let restart = Sites::new(&fixture.0);
    restart.resume();
    let state2 = restart.run(List, None, None).unwrap();
    assert_eq!(state.publisher_id, state2.publisher_id);
    assert_eq!(state2.sites[0].status, "Paused");
    assert!(restart
        .run(
            Remove {
                site_id: b.id.clone()
            },
            None,
            None
        )
        .is_err());
    assert!(restart
        .run(
            Unpublish {
                site_id: b.id.clone()
            },
            None,
            None
        )
        .unwrap()
        .sites[0]
        .url
        .is_none());
    assert!(restart
        .run(Remove { site_id: b.id }, None, None)
        .unwrap()
        .sites
        .is_empty());
}

#[test]
fn sites_credential_boundary_and_hostname_validation() {
    assert!(valid_hostname("share.example.com"));
    let fixture = Fixture::new();
    let sites = Sites::new(&fixture.0);
    let draft = fixture.stage(&sites, None);
    fixture.configure(1);
    let result = sites.run(publish(&draft, "", "", ""), None, None).unwrap();
    assert_eq!(result.sites[0].slug.len(), 32);
    let file = sites.root.join("relay.json");
    for url in [
        "http://example.org",
        "https://user@example.com",
        "https://host/path",
        "https://host/?x=1",
    ] {
        fs::write(
            &file,
            serde_json::json!({"relay":url,"token":"1234567890123456"}).to_string(),
        )
        .unwrap();
        assert!(publisher::Config::load(&sites.root).is_err());
    }
}

// The Node test runs a real local Worker and drives this publisher over stdin.
#[test]
#[ignore = "run via relay-cloudflare/test/desktop-sites.mjs with a local Worker"]
fn sites_loopback_publisher() {
    let port = std::env::var("MONITTER_SITES_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let fixture = Fixture::new();
    let sites = Sites::new(&fixture.0);
    let mut draft = fixture.stage(&sites, None);
    fixture.configure(port);
    let state = sites.run(List, None, None).unwrap();
    println!("SITES_OWNER {}", state.publisher_id);
    let mut lines = std::io::stdin().lines();
    let token = lines.next().unwrap().unwrap();
    assert_eq!(token.len(), 64);
    fs::write(
        sites.root.join("relay.json"),
        serde_json::json!({
            "relay": format!("http://127.0.0.1:{port}"), "token": token
        })
        .to_string(),
    )
    .unwrap();
    for line in lines {
        let cmd = line.unwrap();
        let action = match cmd.as_str() {
            "publish" => publish(&draft, "example", "", ""),
            "custom" => publish(&draft, "example", "share.example.com", "test-password"),
            "update" => {
                fs::write(fixture.0.join("public/index.html"), "<h1>Version two</h1>").unwrap();
                draft = fixture.stage(&sites, Some(draft.id.clone()));
                publish(&draft, "example", "", "")
            }
            "rollback" => Rollback {
                site_id: draft.id.clone(),
                revision: draft.published.clone().unwrap(),
            },
            "pause" => Pause { paused: true },
            "resume" => Pause { paused: false },
            "unpublish" => Unpublish {
                site_id: draft.id.clone(),
            },
            "exit" => break,
            _ => panic!("Unknown local test command"),
        };
        let mut state = sites.run(action, None, None).unwrap();
        for _ in 0..100 {
            if matches!(
                state.sites[0].status.as_str(),
                "Published" | "Draft" | "Paused"
            ) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            state = sites.run(List, None, None).unwrap();
        }
        println!("SITES_RESULT {}", state.sites[0].status);
    }
}

#[test]
fn invalid_credentials_stop_publishers_and_allow_revocation() {
    let fixture = Fixture::new();
    let sites = Sites::new(&fixture.0);
    let draft = fixture.stage(&sites, None);
    fixture.configure(1);
    sites
        .run(publish(&draft, "demo", "", ""), None, None)
        .unwrap();
    fs::write(sites.root.join("relay.json"), "invalid").unwrap();
    let state = sites.run(List, None, None).unwrap();
    assert!(!state.configured && state.configuration_error.is_some());
    assert!(sites
        .manager
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .publishers
        .is_empty());
    assert!(sites
        .run(publish(&draft, "demo", "", ""), None, None)
        .is_err());
    assert!(
        sites
            .run(Pause { paused: true }, None, None)
            .unwrap()
            .paused
    );
    sites
        .run(Unpublish { site_id: draft.id }, None, None)
        .unwrap();
    fixture.configure(1);
    assert!(sites.run(List, None, None).unwrap().sites[0]
        .published
        .is_none());
}
