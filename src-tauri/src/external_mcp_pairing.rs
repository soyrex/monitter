//! Owner-local pending pairings for external MCP. A PIN is never authorization.
//! This module opens no listener and must only be driven by authenticated owner IPC.
use std::collections::HashMap;
use std::sync::Mutex;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use uuid::Uuid;
use crate::external_mcp_store::{ExternalMcpConfigProjection, ExternalMcpStore};
use crate::external_mcp_remote::RemoteSession;

const PENDING_MS: i64 = 120_000;
const MAX_PENDING: usize = 32;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingPairing {
    pub id: String,
    pub client_id: String,
    pub public_key: String,
    pub verification: String,
    pub expires_at: i64,
}
struct Pending {
    view: PendingPairing,
    // In-memory only; never projected, logged, serialized, or persisted.
    token: Option<String>,
}
/// Evidence is derived from a completed cryptographic session, never from an
/// untrusted RPC payload. It can be captured before entering the auth callback.
#[derive(Clone)]
pub(crate) struct PeerEvidence { public_key: String, verification: String }
impl PeerEvidence {
    pub(crate) fn from_session(session: &RemoteSession) -> Result<Self, String> {
        Ok(Self { public_key: session.peer_public_key().ok_or("Secure handshake required.")?.to_owned(), verification: session.verification().ok_or("Secure handshake required.")?.to_owned() })
    }
}
#[derive(Default)]
pub(crate) struct PairingRequests { pending: Mutex<HashMap<String, Pending>> }

impl PairingRequests {
    /// This accepts identity only from a completed ECDH session; possession of
    /// the capability is checked before creating an owner-visible request.
    pub(crate) fn begin(&self, store: &ExternalMcpStore, evidence: &PeerEvidence, client_id: &str, token: &str, now: i64) -> Result<PendingPairing, String> {
        let config = store.projection()?;
        let settings = config.settings;
        if !settings.enabled || !settings.relay_rendezvous_enabled || settings.paused_all { return Err("Remote pairing is disabled.".into()); }
        let key = evidence.public_key.as_str();
        let verification = evidence.verification.as_str();
        let public = URL_SAFE_NO_PAD.decode(key).map_err(|_| "Invalid peer identity.")?;
        if public.len() != 65 || URL_SAFE_NO_PAD.encode(&public) != key || p256::PublicKey::from_sec1_bytes(&public).is_err() { return Err("Invalid peer identity.".into()); }
        let client = config.clients.into_iter().find(|client| client.id == client_id
            && client.grant.enabled
            && client.grant.expires_at.is_none_or(|expires| expires > now)
            && client.grant.public_key.as_deref().is_none_or(|saved| saved == key))
            .ok_or("Client unavailable.")?;
        if !token.is_empty() && !store.authenticate(token, now)?.is_some_and(|grant| grant.id == client_id) {
            return Err("Client unavailable.".into());
        }
        let mut pending = self.pending.lock().map_err(|_| "Pairing unavailable.")?;
        pending.retain(|_, p| p.view.expires_at > now);
        if pending.len() >= MAX_PENDING { return Err("Too many pending pairings.".into()); }
        let view = PendingPairing { id: Uuid::new_v4().to_string(), client_id: client.id, public_key: key.into(), verification: verification.into(), expires_at: now.saturating_add(PENDING_MS) };
        pending.insert(view.id.clone(), Pending { view: view.clone(), token: (!token.is_empty()).then(|| token.to_owned()) });
        Ok(view)
    }
    pub(crate) fn list(&self, now: i64) -> Result<Vec<PendingPairing>, String> {
        let mut pending = self.pending.lock().map_err(|_| "Pairing unavailable.")?;
        pending.retain(|_, p| p.view.expires_at > now);
        Ok(pending.values().map(|p| p.view.clone()).collect())
    }
    /// Called only after the owner has compared the displayed SAS on both ends.
    /// The expected revision prevents overwriting concurrent grant edits.
    pub(crate) fn approve(&self, store: &ExternalMcpStore, id: &str, displayed_sas: &str, expected_revision: &str, now: i64) -> Result<ExternalMcpConfigProjection, String> {
        let mut pending = self.pending.lock().map_err(|_| "Pairing unavailable.")?;
        let request = pending.get(id).ok_or("Pairing request unavailable.")?;
        if request.view.expires_at <= now { pending.remove(id); return Err("Pairing request expired.".into()); }
        if request.view.verification != displayed_sas { return Err("Verification code does not match.".into()); }
        let config = store.projection()?;
        let settings = config.settings;
        if !settings.enabled || !settings.relay_rendezvous_enabled || settings.paused_all || settings.revision != expected_revision { return Err("Remote pairing disabled or revision conflict.".into()); }
        let client = config.clients.into_iter().find(|c| c.id == request.view.client_id
            && c.grant.enabled
            && c.grant.expires_at.is_none_or(|expires| expires > now)
            && c.grant.public_key.as_deref().is_none_or(|key| key == request.view.public_key))
            .ok_or("Client unavailable or identity changed.")?;
        if let Some(token) = request.token.as_deref() {
            if !store.authenticate(token, now)?.is_some_and(|grant| grant.id == client.id) {
                return Err("Client unavailable or identity changed.".into());
            }
        }
        let mut grant = client.grant;
        grant.public_key = Some(request.view.public_key.clone());
        let result = store.update_client(expected_revision, &client.id, grant, now)?;
        pending.remove(id);
        Ok(result)
    }
    pub(crate) fn reject(&self, id: &str) -> Result<(), String> {
        self.pending.lock().map_err(|_| "Pairing unavailable.")?.remove(id).ok_or("Pairing request unavailable.")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_mcp_remote::RemoteClient;
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    use crate::pairing_crypto::PairingIdentity;
    use serde_json::{json, Value};

    fn fixture() -> (std::path::PathBuf, ExternalMcpStore, String, String) {
        let root = std::env::temp_dir().join(format!("mcp-pairing-fixture-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = ExternalMcpStore::open(&root).unwrap();
        let projection = store.projection().unwrap();
        let mut settings = projection.settings;
        settings.enabled = true; settings.relay_rendezvous_enabled = true;
        let projection = store.save_settings(&settings.revision.clone(), settings).unwrap();
        let input = ExternalMcpClientInput { name:"fixture".into(), public_key:None, enabled:true, project_scope:ProjectScope::AllProjects, preset:ExternalMcpPreset::ReadOnly, can_answer_questions:false, can_resolve_approvals:false, can_decline_file_changes:false, can_decline_approvals:false, allow_permanent_rules:false, allowed_agent_ids:None, allowed_sandboxes:None, max_concurrent_tasks:Some(1), expires_at:None };
        let result = store.create_client(&projection.settings.revision, input, 1).unwrap();
        let id = result.config.clients[0].id.clone();
        (root, store, id, result.token)
    }
    fn handshake() -> (RemoteSession, RemoteClient) {
        let server_id = PairingIdentity::generate().unwrap();
        let mut server = RemoteSession::new(&server_id).unwrap();
        let mut client = RemoteClient::new(PairingIdentity::generate().unwrap(), server_id.public_key().unwrap()).unwrap();
        let mut auth = |_: &str, _: &str, _: &str| -> Result<String,String> { panic!("auth before owner approval") };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>,String> { panic!("dispatch before owner approval") };
        let commit = client.accept_commitment(&server.hello().unwrap()).unwrap();
        let reveal = server.receive(&commit, &mut auth, &mut dispatch).unwrap().unwrap();
        let reveal = client.accept_reveal(&reveal).unwrap();
        server.receive(&reveal, &mut auth, &mut dispatch).unwrap();
        assert_eq!(server.verification(), client.verification());
        (server, client)
    }
    #[test]
    fn explicit_owner_approval_binds_only_requested_grant() {
        let (root, store, id, token) = fixture();
        let (mut session, mut client) = handshake();
        let requests = PairingRequests::default();
        let pending = requests.begin(&store, &PeerEvidence::from_session(&session).unwrap(), &id, &token, 10).unwrap();
        assert_eq!(pending.client_id, id);
        let projection = store.projection().unwrap();
        assert!(projection.clients[0].grant.public_key.is_none());
        assert!(requests.approve(&store, &pending.id, "wrong", &projection.settings.revision, 11).is_err());
        let projection = requests.approve(&store, &pending.id, &pending.verification, &projection.settings.revision, 12).unwrap();
        assert_eq!(projection.clients[0].grant.public_key.as_deref(), Some(pending.public_key.as_str()));
        assert!(requests.list(13).unwrap().is_empty());
        let mut auth = |key: &str, client_id: &str, proof: &str| {
            let grant = store.authenticate(proof, 13)?.filter(|g| g.id == client_id && g.public_key.as_deref() == Some(key)).ok_or("denied")?;
            Ok(grant.id)
        };
        let mut dispatch = |grant: &str, request: &Value| { assert_eq!(grant, id); Ok(Some(request.clone())) };
        let frame = client.seal(&json!({"type":"auth","clientId":id,"token":token})).unwrap();
        let ack = session.receive(&frame, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&ack).unwrap()["type"], "authenticated");
        let rpc = client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap();
        let reply = session.receive(&rpc, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.open(&reply).unwrap()["response"]["method"], "ping");
        drop(store); std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn encrypted_proof_creates_pending_request_without_granting_access() {
        let (root, store, id, token) = fixture();
        let (mut session, mut client) = handshake();
        let evidence = PeerEvidence::from_session(&session).unwrap();
        let requests = PairingRequests::default();
        let mut auth = |key: &str, client_id: &str, proof: &str| -> Result<String, String> {
            if key != evidence.public_key { return Err("identity mismatch".into()); }
            requests.begin(&store, &evidence, client_id, proof, 10)?;
            Err("Owner approval required; reconnect afterwards.".into())
        };
        let mut dispatch = |_: &str, _: &Value| -> Result<Option<Value>, String> { panic!("must not dispatch") };
        let proof = client.seal(&json!({"type":"auth","clientId":id,"token":token})).unwrap();
        assert!(session.receive(&proof, &mut auth, &mut dispatch).is_err());
        let pending = requests.list(11).unwrap();
        assert_eq!(pending.len(), 1);
        assert!(store.projection().unwrap().clients[0].grant.public_key.is_none());
        let revision = store.projection().unwrap().settings.revision;
        requests.approve(&store, &pending[0].id, &pending[0].verification, &revision, 12).unwrap();
        assert!(session.receive(&proof, &mut auth, &mut dispatch).is_err());
        drop(auth); drop(store); std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_stale_revision_expired_or_revoked_requests() {
        let (root, store, id, token) = fixture();
        let (session, _) = handshake();
        let requests = PairingRequests::default();
        let pending = requests.begin(&store, &PeerEvidence::from_session(&session).unwrap(), &id, &token, 10).unwrap();
        let old = store.projection().unwrap();
        let mut settings = old.settings.clone(); settings.port += 1;
        let fresh = store.save_settings(&settings.revision.clone(), settings).unwrap();
        assert!(requests.approve(&store, &pending.id, &pending.verification, &old.settings.revision, 11).is_err());
        assert!(store.projection().unwrap().clients[0].grant.public_key.is_none());
        store.delete_client(&fresh.settings.revision, &id).unwrap();
        let revision = store.projection().unwrap().settings.revision;
        assert!(requests.approve(&store, &pending.id, &pending.verification, &revision, 12).is_err());
        assert!(requests.approve(&store, &pending.id, &pending.verification, &revision, 120_010).is_err());
        assert!(requests.list(120_010).unwrap().is_empty());
        drop(store); std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn owner_can_reject_and_remote_opt_in_is_required() {
        let (root, store, id, token) = fixture();
        let (session, _) = handshake();
        let requests = PairingRequests::default();
        let pending = requests.begin(&store, &PeerEvidence::from_session(&session).unwrap(), &id, &token, 10).unwrap();
        requests.reject(&pending.id).unwrap();
        assert!(requests.reject(&pending.id).is_err());
        let mut settings = store.projection().unwrap().settings;
        settings.relay_rendezvous_enabled = false;
        store.save_settings(&settings.revision.clone(), settings).unwrap();
        assert!(requests.begin(&store, &PeerEvidence::from_session(&session).unwrap(), &id, &token, 11).is_err());
        drop(store); std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod relay_lifecycle_tests {
    use super::*;
    use crate::external_mcp_remote::{RelayClient, RelayServer};
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    use crate::pairing_crypto::PairingIdentity;
    use serde_json::{json, Value};
    #[test]
    fn approved_relay_identity_authenticates_and_rechecks_revocation() {
        let root = std::env::temp_dir().join(format!("relay-owner-fixture-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = ExternalMcpStore::open(&root).unwrap();
        let mut settings = store.projection().unwrap().settings; settings.enabled = true; settings.relay_rendezvous_enabled = true;
        let config = store.save_settings(&settings.revision.clone(), settings).unwrap();
        let input = ExternalMcpClientInput { name:"fixture".into(), public_key:None, enabled:true, project_scope:ProjectScope::AllProjects, preset:ExternalMcpPreset::ReadOnly, can_answer_questions:false, can_resolve_approvals:false, can_decline_file_changes:false, can_decline_approvals:false, allow_permanent_rules:false, allowed_agent_ids:None, allowed_sandboxes:None, max_concurrent_tasks:Some(1), expires_at:None };
        let created = store.create_client(&config.settings.revision, input, 1).unwrap();
        let id = created.config.clients[0].id.clone();
        let server_id = PairingIdentity::generate().unwrap();
        let client_id = PairingIdentity::generate().unwrap();
        let mut server = RelayServer::new(&server_id).unwrap();
        let mut client = RelayClient::new(client_id, server_id.public_key().unwrap()).unwrap();
        let mut deny = |_: &str, _: &str, _: &str| -> Result<String,String> { Err("not yet approved".into()) };
        let mut unavailable = |_: &str, _: &Value| -> Result<Option<Value>,String> { panic!("unapproved dispatch") };
        server.on_frame(&json!({"type":"joined"}), &mut deny, &mut unavailable).unwrap();
        client.on_frame(&json!({"type":"joined"})).unwrap(); client.on_frame(&json!({"type":"peer"})).unwrap();
        let msg = server.on_frame(&json!({"type":"peer"}), &mut deny, &mut unavailable).unwrap().unwrap();
        let msg = client.on_frame(&msg).unwrap().unwrap();
        let msg = server.on_frame(&msg, &mut deny, &mut unavailable).unwrap().unwrap();
        let msg = client.on_frame(&msg).unwrap().unwrap();
        server.on_frame(&msg, &mut deny, &mut unavailable).unwrap();
        let requests = PairingRequests::default();
        let pending = requests.begin(&store, &PeerEvidence::from_session(server.session()).unwrap(), &id, &created.token, 10).unwrap();
        assert_eq!(Some(pending.verification.as_str()), client.verification());
        let approved = requests.approve(&store, &pending.id, &pending.verification, &created.config.settings.revision, 11).unwrap();
        let mut auth = |key: &str, client_id: &str, token: &str| {
            let record = store.authenticate(token, 12)?.filter(|c| c.id == client_id && c.public_key.as_deref() == Some(key)).ok_or("denied")?; Ok(record.id)
        };
        let mut dispatch = |grant: &str, req: &Value| {
            store.authenticate(&created.token, 12)?.filter(|c| c.id == grant && c.public_key.as_deref() == Some(pending.public_key.as_str())).ok_or("revoked")?;
            Ok(Some(req.clone()))
        };
        let proof = client.seal(&json!({"type":"auth","clientId":id,"token":created.token})).unwrap();
        let ack = server.on_frame(&proof, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.on_frame(&ack).unwrap().unwrap()["type"], "authenticated");
        let rpc = client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap();
        let reply = server.on_frame(&rpc, &mut auth, &mut dispatch).unwrap().unwrap();
        assert_eq!(client.on_frame(&reply).unwrap().unwrap()["response"]["method"], "ping");
        store.delete_client(&approved.settings.revision, &id).unwrap();
        let rpc = client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap();
        assert!(server.on_frame(&rpc, &mut auth, &mut dispatch).is_err());
        drop(auth); drop(dispatch); drop(store); std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod direct_lifecycle_tests {
    use super::*;
    use crate::external_mcp_remote::{serve_direct_with_observer, DirectClient};
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    use crate::pairing_crypto::PairingIdentity;
    use serde_json::{json, Value};
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    #[test]
    fn loopback_owner_approval_then_direct_reconnect() {
        let root = std::env::temp_dir().join(format!("direct-owner-fixture-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Arc::new(ExternalMcpStore::open(&root).unwrap());
        let mut settings = store.projection().unwrap().settings; settings.enabled = true; settings.relay_rendezvous_enabled = true;
        let config = store.save_settings(&settings.revision.clone(), settings).unwrap();
        let input = ExternalMcpClientInput { name:"fixture".into(), public_key:None, enabled:true, project_scope:ProjectScope::AllProjects, preset:ExternalMcpPreset::ReadOnly, can_answer_questions:false, can_resolve_approvals:false, can_decline_file_changes:false, can_decline_approvals:false, allow_permanent_rules:false, allowed_agent_ids:None, allowed_sandboxes:None, max_concurrent_tasks:Some(1), expires_at:None };
        let created = store.create_client(&config.settings.revision, input, 1).unwrap();
        let id = created.config.clients[0].id.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let identity = PairingIdentity::generate().unwrap(); let pin = identity.public_key().unwrap();
        let client_identity = PairingIdentity::generate().unwrap();
        let requests = Arc::new(PairingRequests::default());
        let server_store = store.clone(); let server_requests = requests.clone();
        let (sas_send, sas_receive) = std::sync::mpsc::channel::<String>();
        let worker = std::thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                let peer = Rc::new(RefCell::new(None::<PeerEvidence>));
                let binding = Rc::new(RefCell::new(None::<(String,String,String)>));
                let peer_observer = peer.clone(); let peer_auth = peer.clone();
                let mut announced = false;
                let binding_auth = binding.clone(); let binding_dispatch = binding.clone();
                let _ = serve_direct_with_observer(stream, &identity,
                    |session| { if let Ok(evidence) = PeerEvidence::from_session(session) { if !announced { sas_send.send(evidence.verification.clone()).map_err(|_| "owner unavailable")?; announced = true; } *peer_observer.borrow_mut() = Some(evidence); } Ok(()) },
                    |key, client_id, token| {
                        let record = server_store.authenticate(token, 12)?.filter(|c| c.id == client_id).ok_or("denied")?;
                        if record.public_key.is_none() {
                            let evidence = peer_auth.borrow(); let evidence = evidence.as_ref().ok_or("missing evidence")?;
                            if evidence.public_key != key { return Err("identity mismatch".into()); }
                            server_requests.begin(&server_store, evidence, client_id, token, 12)?;
                            return Err("Owner approval required.".into());
                        }
                        if record.public_key.as_deref() != Some(key) { return Err("denied".into()); }
                        *binding_auth.borrow_mut() = Some((token.into(),client_id.into(),key.into()));
                        Ok(client_id.into())
                    },
                    |grant, request: &Value| {
                        let binding = binding_dispatch.borrow(); let (token, id, key) = binding.as_ref().ok_or("missing binding")?;
                        server_store.authenticate(token, 12)?.filter(|c| &c.id == id && c.id == grant && c.public_key.as_deref() == Some(key.as_str())).ok_or("revoked")?;
                        Ok(Some(request.clone()))
                    });
            }
        });
        let connect = || {
            let stream = std::net::TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
            tungstenite::client(format!("ws://{address}/mcp/direct"), stream).unwrap().0
        };
        let mut initial = DirectClient::handshake(connect(), client_identity.clone(), pin.clone()).unwrap();
        let client_sas = initial.verification().unwrap().to_owned();
        assert_eq!(sas_receive.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), client_sas);
        assert!(initial.authenticate_proof(&id, &created.token).is_err());
        let pending = requests.list(13).unwrap(); assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].verification, client_sas);
        let approved = requests.approve(&store, &pending[0].id, &client_sas, &created.config.settings.revision, 13).unwrap();
        drop(initial);
        let mut client = DirectClient::authenticate(connect(), client_identity, pin, &id, &created.token).unwrap();
        assert_eq!(client.call(&json!({"method":"ping"})).unwrap()["method"], "ping");
        store.delete_client(&approved.settings.revision, &id).unwrap();
        assert!(client.call(&json!({"method":"ping"})).is_err());
        drop(client); worker.join().unwrap(); drop(requests); drop(store); std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod mock_relay_socket_tests {
    use super::*;
    use crate::external_mcp_remote::{RelayClient, RelayServer};
    use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpPreset, ProjectScope};
    use crate::pairing_crypto::PairingIdentity;
    use serde_json::{json, Value};
    use std::{net::{TcpListener, TcpStream}, sync::{Arc, mpsc}, time::Duration};
    use tungstenite::{Message, WebSocket};
    fn read(ws: &mut WebSocket<TcpStream>) -> Value { match ws.read().unwrap() { Message::Text(v) => serde_json::from_str(&v).unwrap(), v => panic!("unexpected {v:?}") } }
    fn write(ws: &mut WebSocket<TcpStream>, v: &Value) { ws.send(Message::Text(v.to_string().into())).unwrap(); }
    #[test]
    fn disposable_relay_socket_pairing_and_authorized_rpc() {
        let root = std::env::temp_dir().join(format!("mock-relay-pair-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Arc::new(ExternalMcpStore::open(&root).unwrap());
        let mut settings = store.projection().unwrap().settings; settings.enabled = true; settings.relay_rendezvous_enabled = true;
        let config = store.save_settings(&settings.revision.clone(), settings).unwrap();
        let input = ExternalMcpClientInput { name:"fixture".into(), public_key:None, enabled:true, project_scope:ProjectScope::AllProjects, preset:ExternalMcpPreset::ReadOnly, can_answer_questions:false, can_resolve_approvals:false, can_decline_file_changes:false, can_decline_approvals:false, allow_permanent_rules:false, allowed_agent_ids:None, allowed_sandboxes:None, max_concurrent_tasks:Some(1), expires_at:None };
        let created = store.create_client(&config.settings.revision, input, 1).unwrap();
        let id = created.config.clients[0].id.clone();
        let host_id = PairingIdentity::generate().unwrap(); let pin = host_id.public_key().unwrap();
        let client_id = PairingIdentity::generate().unwrap();
        let expected_client_key = client_id.public_key().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap(); let addr = listener.local_addr().unwrap();
        let mock = std::thread::spawn(move || {
            let (host, _) = listener.accept().unwrap(); let mut host = tungstenite::accept(host).unwrap();
            let (client, _) = listener.accept().unwrap(); let mut client = tungstenite::accept(client).unwrap();
            assert_eq!(read(&mut host)["role"], "desktop"); assert_eq!(read(&mut client)["role"], "mobile");
            for ws in [&mut host, &mut client] { write(ws, &json!({"type":"joined"})); write(ws, &json!({"type":"peer"})); }
            for from_host in [true,false,true,false,false,true,false,true] {
                let frame = if from_host { read(&mut host) } else { read(&mut client) };
                assert!(matches!(frame["type"].as_str(), Some("hello"|"secure")));
                if from_host { write(&mut client, &frame); } else { write(&mut host, &frame); }
            }
        });
        let connect = || { let stream = TcpStream::connect(addr).unwrap(); stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap(); tungstenite::client(format!("ws://{addr}/relay"), stream).unwrap().0 };
        let mut host_socket = connect(); let mut client_socket = connect();
        write(&mut host_socket, &RelayServer::join("AAAAAAAAAAAAAAAAAAAAAAAA"));
        write(&mut client_socket, &RelayClient::join("AAAAAAAAAAAAAAAAAAAAAAAA"));
        let (evidence_send, evidence_recv) = mpsc::channel();
        let (approved_send, approved_recv) = mpsc::channel::<()>();
        let host_store = store.clone(); let expected_token = created.token.clone();
        let host = std::thread::spawn(move || {
            let mut state = RelayServer::new(&host_id).unwrap();
            let mut auth = |key: &str, id: &str, token: &str| {
                host_store.authenticate(token, 20)?.filter(|c| c.id == id && c.public_key.as_deref() == Some(key)).ok_or("denied")?; Ok(token.to_owned())
            };
            let mut dispatch = |token: &str, req: &Value| {
                if token != expected_token { return Err("denied".into()); }
                host_store.authenticate(token, 20)?.filter(|client| client.public_key.as_deref() == Some(expected_client_key.as_str())).ok_or("revoked")?; Ok(Some(req.clone()))
            };
            for index in 0..6 {
                let incoming = read(&mut host_socket);
                if let Some(reply) = state.on_frame(&incoming, &mut auth, &mut dispatch).unwrap() { write(&mut host_socket, &reply); }
                if index == 3 {
                    evidence_send.send(PeerEvidence::from_session(state.session()).unwrap()).unwrap();
                    approved_recv.recv_timeout(Duration::from_secs(5)).unwrap();
                }
            }
        });
        let mut client = RelayClient::new(client_id, pin).unwrap();
        for _ in 0..4 { let incoming = read(&mut client_socket); if let Some(reply) = client.on_frame(&incoming).unwrap() { write(&mut client_socket, &reply); } }
        let evidence = evidence_recv.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(client.verification(), Some(evidence.verification.as_str()));
        let pending = PairingRequests::default();
        // A synthetic owner holds the fixture token; no production token storage is implied.
        let req = pending.begin(&store, &evidence, &id, &created.token, 10).unwrap();
        pending.approve(&store, &req.id, &req.verification, &created.config.settings.revision, 11).unwrap();
        approved_send.send(()).unwrap();
        write(&mut client_socket, &client.seal(&json!({"type":"auth","clientId":id,"token":created.token})).unwrap());
        assert_eq!(client.on_frame(&read(&mut client_socket)).unwrap().unwrap()["type"], "authenticated");
        write(&mut client_socket, &client.seal(&json!({"type":"rpc","request":{"method":"ping"}})).unwrap());
        assert_eq!(client.on_frame(&read(&mut client_socket)).unwrap().unwrap()["response"]["method"], "ping");
        host.join().unwrap(); mock.join().unwrap(); drop(store); std::fs::remove_dir_all(root).unwrap();
    }
}
