//! Owner-controlled lifecycle for the loopback MCP endpoint.
use std::sync::{Arc, Mutex};

use crate::{external_mcp_loopback::LoopbackServer, Service};

#[derive(Default)]
pub(crate) struct LocalTransport {
    listener: Mutex<Option<LoopbackServer>>,
    error: Mutex<Option<String>>,
    tailscale_bind: Mutex<Option<String>>,
    public_url: Mutex<Option<String>>,
}

impl LocalTransport {
    pub(crate) fn reconcile(&self, service: &Arc<Service>) -> Result<(), String> {
        let result = self.reconcile_inner(service);
        if let Ok(mut error) = self.error.lock() {
            *error = result.as_ref().err().cloned();
        }
        result
    }

    fn reconcile_inner(&self, service: &Arc<Service>) -> Result<(), String> {
        let mut listener = self.listener.lock().map_err(|_| "Local transport lock failed.")?;
        // Read after serialization so an older save cannot reapply stale settings.
        let settings = service.external_mcp_store.projection()?.settings;
        if let Ok(mut public_url) = self.public_url.lock() {
            *public_url = settings.public_url.clone();
        }
        if !settings.enabled || settings.paused_all {
            listener.take();
            if let Ok(mut ts) = self.tailscale_bind.lock() {
                *ts = None;
            }
            return Ok(());
        }
        if listener.as_ref().is_some_and(|current| {
            current.port == settings.port
                && current.bind_tailscale_ip == settings.bind_tailscale_ip
                && current.public_url == settings.public_url
        }) {
            return Ok(());
        }
        // Closing the old listener first prevents two active ports after an edit.
        listener.take();
        if let Ok(mut ts) = self.tailscale_bind.lock() {
            *ts = None;
        }
        let started = LoopbackServer::start_with_proxy(
            service,
            settings.port,
            settings.bind_tailscale_ip,
            settings.public_url.clone(),
        )?;
        if let Ok(mut ts) = self.tailscale_bind.lock() {
            *ts = started.tailscale_bind.map(|addr| addr.to_string());
        }
        *listener = Some(started);
        Ok(())
    }

    pub(crate) fn augment_config(&self, value: &mut serde_json::Value) {
        if let Ok(error) = self.error.lock() {
            value["transport"]["loopbackError"] = serde_json::json!(*error);
        }
        if let Ok(ts) = self.tailscale_bind.lock() {
            value["transport"]["tailscaleBind"] = serde_json::json!(*ts);
        }
        if let Ok(url) = self.public_url.lock() {
            value["transport"]["publicUrl"] = serde_json::json!(*url);
        }
    }

    pub(crate) fn stop(&self) {
        if let Ok(mut listener) = self.listener.lock() {
            listener.take();
        }
        if let Ok(mut ts) = self.tailscale_bind.lock() {
            *ts = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    #[test]
    fn external_mcp_local_lifecycle_starts_pauses_and_reports_bind_failures() {
        let root = std::env::temp_dir().join(format!("external-mcp-local-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, root.clone()).unwrap();
        let transport = LocalTransport::default();
        let reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = reservation.local_addr().unwrap().port();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.port = port;
        settings.enabled = true;
        service.external_mcp_store.save_settings(&settings.revision.clone(), settings).unwrap();
        assert!(transport.reconcile(&service).is_err());
        let mut config = serde_json::json!({});
        transport.augment_config(&mut config);
        assert!(config["transport"]["loopbackError"].is_string());
        drop(reservation);
        transport.reconcile(&service).unwrap();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.paused_all = true;
        service.external_mcp_store.save_settings(&settings.revision.clone(), settings).unwrap();
        transport.reconcile(&service).unwrap();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn external_mcp_local_reconcile_uses_current_settings_after_lock() {
        let root = std::env::temp_dir().join(format!("external-mcp-local-race-{}", uuid::Uuid::new_v4()));
        let service = Service::open(None, root.clone()).unwrap();
        let transport = Arc::new(LocalTransport::default());
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = true;
        service.external_mcp_store.save_settings(&settings.revision.clone(), settings).unwrap();
        let listener_guard = transport.listener.lock().unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let thread = {
            let service = service.clone();
            let transport = transport.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || { barrier.wait(); transport.reconcile(&service).unwrap(); })
        };
        barrier.wait();
        let mut settings = service.external_mcp_store.projection().unwrap().settings;
        settings.enabled = false;
        service.external_mcp_store.save_settings(&settings.revision.clone(), settings).unwrap();
        drop(listener_guard);
        thread.join().unwrap();
        assert!(transport.listener.lock().unwrap().is_none());
        drop(service);
        std::fs::remove_dir_all(root).unwrap();
    }
}
