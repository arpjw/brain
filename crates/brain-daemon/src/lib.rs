//! Optional local IPC daemon (`braind`) for `brain`.
//!
//! Provides a local-only Unix-domain-socket JSON-RPC 2.0 server backed by a shared
//! [`BrainStore`] connection and a background retention/TTL sweep thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;

use brain_core::{BrainError, CreateCheckpointRequest, CreateMemoryRequest, MemoryScope, Result};
use brain_embeddings::{LocalHashEmbedder, index_memory};
use brain_retrieval::{
    ContextRequest, HybridSearchOptions, SearchQuery, assemble_context, search_memories,
    search_memories_hybrid,
};
use brain_store::BrainStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Configuration for the local `braind` IPC daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    pub db_path: PathBuf,
    pub socket_path: PathBuf,
    pub working_ttl_hours: u64,
    pub sweep_interval_secs: u64,
    pub enable_hybrid_embeddings: bool,
}

impl DaemonConfig {
    pub fn default_for_data_dir(data_dir: &Path) -> Self {
        Self {
            db_path: data_dir.join("brain.db"),
            socket_path: data_dir.join("braind.sock"),
            working_ttl_hours: 168,
            sweep_interval_secs: 300,
            enable_hybrid_embeddings: true,
        }
    }
}

/// Handle to a running background `braind` server (useful in tests and embedded apps).
pub struct DaemonHandle {
    shutdown: Arc<AtomicBool>,
    socket_path: PathBuf,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl DaemonHandle {
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn stop(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        {
            let _ = std::os::unix::net::UnixStream::connect(&self.socket_path);
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DaemonHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        {
            let _ = std::os::unix::net::UnixStream::connect(&self.socket_path);
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Dispatch a single JSON-RPC 2.0 daemon request against a shared [`BrainStore`].
pub fn handle_rpc(
    store: &Arc<Mutex<BrainStore>>,
    embedder: &LocalHashEmbedder,
    config: &DaemonConfig,
    shutdown: &Arc<AtomicBool>,
    raw: &str,
) -> Value {
    let req: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => return rpc_err(&Value::Null, -32700, &format!("parse error: {e}")),
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return rpc_err(&id, -32600, "missing 'method'");
    };
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let result: Result<Value> = match method {
        "ping" => {
            Ok(json!({ "ok": true, "service": "braind", "version": env!("CARGO_PKG_VERSION") }))
        }
        "status" => {
            let guard = store
                .lock()
                .map_err(|_| BrainError::Storage("daemon store lock poisoned".into()));
            guard.and_then(|s| {
                let summary = s.status_summary(None)?;
                serde_json::to_value(summary).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "remember" => {
            let create_req: Result<CreateMemoryRequest> = serde_json::from_value(params)
                .map_err(|e| BrainError::Validation(format!("invalid remember params: {e}")));
            create_req.and_then(|r| {
                let mut guard = store
                    .lock()
                    .map_err(|_| BrainError::Storage("daemon store lock poisoned".into()))?;
                let outcome = guard.remember(r)?;
                if config.enable_hybrid_embeddings {
                    let _ = index_memory(&guard, embedder, &outcome.memory);
                }
                serde_json::to_value(outcome).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "recall" => {
            let hybrid = params
                .get("hybrid")
                .and_then(Value::as_bool)
                .unwrap_or(config.enable_hybrid_embeddings);
            let query_res: Result<SearchQuery> =
                serde_json::from_value(params.get("query").cloned().unwrap_or(params))
                    .map_err(|e| BrainError::Validation(format!("invalid recall params: {e}")));
            query_res.and_then(|q| {
                let guard = store
                    .lock()
                    .map_err(|_| BrainError::Storage("daemon store lock poisoned".into()))?;
                let resp = if hybrid {
                    search_memories_hybrid(
                        &guard,
                        &q,
                        embedder,
                        &HybridSearchOptions {
                            record_access: true,
                            ..HybridSearchOptions::default()
                        },
                    )?
                } else {
                    search_memories(&guard, &q)?
                };
                serde_json::to_value(resp).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "context" => {
            let ctx_req: Result<ContextRequest> = serde_json::from_value(params)
                .map_err(|e| BrainError::Validation(format!("invalid context params: {e}")));
            ctx_req.and_then(|r| {
                let guard = store
                    .lock()
                    .map_err(|_| BrainError::Storage("daemon store lock poisoned".into()))?;
                let pkg = assemble_context(&guard, &r)?;
                serde_json::to_value(pkg).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "checkpoint" => {
            let chk_req: Result<CreateCheckpointRequest> = serde_json::from_value(params)
                .map_err(|e| BrainError::Validation(format!("invalid checkpoint params: {e}")));
            chk_req.and_then(|r| {
                let guard = store
                    .lock()
                    .map_err(|_| BrainError::Storage("daemon store lock poisoned".into()))?;
                let chk = guard.create_checkpoint(r)?;
                serde_json::to_value(chk).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "sweep" => {
            let ttl = params
                .get("working_ttl_hours")
                .and_then(Value::as_u64)
                .unwrap_or(config.working_ttl_hours);
            let Ok(mut guard) = store.lock() else {
                return rpc_err(&id, -32603, "daemon store lock poisoned");
            };
            guard.sweep_expired(ttl).and_then(|rep| {
                serde_json::to_value(rep).map_err(|e| BrainError::Serialization(e.to_string()))
            })
        }
        "shutdown" => {
            shutdown.store(true, Ordering::SeqCst);
            Ok(json!({ "shutting_down": true }))
        }
        other => return rpc_err(&id, -32601, &format!("method not found: '{other}'")),
    };

    match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err(err) => rpc_err(&id, -32602, &err.to_string()),
    }
}

fn rpc_err(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

/// Start the daemon in a background thread and return a [`DaemonHandle`].
#[cfg(unix)]
pub fn start_background(config: DaemonConfig) -> Result<DaemonHandle> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    if let Some(parent) = config.socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if config.socket_path.exists() {
        let _ = std::fs::remove_file(&config.socket_path);
    }

    let store = Arc::new(Mutex::new(BrainStore::open(&config.db_path)?));
    let listener = UnixListener::bind(&config.socket_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ =
            std::fs::set_permissions(&config.socket_path, std::fs::Permissions::from_mode(0o600));
    }
    listener.set_nonblocking(true)?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_loop = Arc::clone(&shutdown);
    let socket_path = config.socket_path.clone();
    let socket_cleanup = socket_path.clone();

    // Background retention sweep thread.
    let sweep_store = Arc::clone(&store);
    let sweep_shutdown = Arc::clone(&shutdown);
    let sweep_ttl = config.working_ttl_hours;
    let sweep_interval = config.sweep_interval_secs.max(1);
    std::thread::spawn(move || {
        let mut elapsed = 0u64;
        while !sweep_shutdown.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
            elapsed += 1;
            if elapsed >= sweep_interval * 4 {
                elapsed = 0;
                if let Ok(mut guard) = sweep_store.lock() {
                    let _ = guard.sweep_expired(sweep_ttl);
                }
            }
        }
    });

    let join_handle = std::thread::spawn(move || {
        let embedder = LocalHashEmbedder::default();
        while !shutdown_loop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    const MAX_DAEMON_FRAME_BYTES: u64 = 1024 * 1024;
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                    let Ok(reader_stream) = stream.try_clone() else {
                        continue;
                    };
                    let mut reader = BufReader::new(reader_stream);
                    let mut writer = stream;
                    loop {
                        let mut buf = Vec::new();
                        let read_res = std::io::Read::take(&mut reader, MAX_DAEMON_FRAME_BYTES + 1)
                            .read_until(b'\n', &mut buf);
                        let Ok(n) = read_res else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        if (buf.len() as u64) > MAX_DAEMON_FRAME_BYTES {
                            let resp = rpc_err(
                                &Value::Null,
                                -32600,
                                "request frame exceeds 1 MiB daemon limit",
                            );
                            if let Ok(serialized) = serde_json::to_string(&resp) {
                                let _ = writeln!(writer, "{serialized}");
                                let _ = writer.flush();
                            }
                            break;
                        }
                        let line = String::from_utf8_lossy(&buf);
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            let resp =
                                handle_rpc(&store, &embedder, &config, &shutdown_loop, trimmed);
                            if let Ok(serialized) = serde_json::to_string(&resp) {
                                let _ = writeln!(writer, "{serialized}");
                                let _ = writer.flush();
                            }
                        }
                        if shutdown_loop.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
        let _ = std::fs::remove_file(&socket_cleanup);
    });

    Ok(DaemonHandle {
        shutdown,
        socket_path,
        join_handle: Some(join_handle),
    })
}

#[cfg(not(unix))]
pub fn start_background(_config: DaemonConfig) -> Result<DaemonHandle> {
    Err(BrainError::Config(
        "local Unix-socket daemon is currently supported on Unix platforms; use standalone CLI/MCP mode on Windows".into(),
    ))
}

/// Run the daemon in the foreground until a `shutdown` RPC is received.
pub fn run_foreground(config: DaemonConfig) -> Result<()> {
    let mut handle = start_background(config)?;
    if let Some(jh) = handle.join_handle.take() {
        let _ = jh.join();
    }
    Ok(())
}

/// Client for communicating with a local `braind` Unix-domain-socket daemon.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    socket_path: PathBuf,
}

impl DaemonClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    #[cfg(unix)]
    pub fn call(&self, method: &str, params: &Value) -> Result<Value> {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;

        let mut stream = UnixStream::connect(&self.socket_path)?;
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        let raw =
            serde_json::to_string(&req).map_err(|e| BrainError::Serialization(e.to_string()))?;
        writeln!(stream, "{raw}")?;
        stream.flush()?;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let resp: Value = serde_json::from_str(line.trim())
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        if let Some(err) = resp.get("error") {
            return Err(BrainError::Storage(
                err.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("daemon error")
                    .to_string(),
            ));
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }

    #[cfg(not(unix))]
    pub fn call(&self, _method: &str, _params: &Value) -> Result<Value> {
        Err(BrainError::Config(
            "Unix-socket daemon client is not supported on this platform".into(),
        ))
    }

    pub fn ping(&self) -> Result<Value> {
        self.call("ping", &json!({}))
    }

    pub fn status(&self) -> Result<Value> {
        self.call("status", &json!({}))
    }

    pub fn sweep(&self, working_ttl_hours: Option<u64>) -> Result<Value> {
        let params =
            working_ttl_hours.map_or_else(|| json!({}), |h| json!({ "working_ttl_hours": h }));
        self.call("sweep", &params)
    }

    pub fn recall(&self, query: &str, scope: MemoryScope, hybrid: bool) -> Result<Value> {
        self.call(
            "recall",
            &json!({
                "hybrid": hybrid,
                "query": SearchQuery::new(query, scope)
            }),
        )
    }

    pub fn shutdown(&self) -> Result<Value> {
        self.call("shutdown", &json!({}))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use brain_core::{AgentIdentity, Importance, MemoryKind, Provenance, RepositoryId, SourceKind};
    use chrono::Utc;
    use tempfile::TempDir;

    #[test]
    fn daemon_roundtrip_ping_remember_recall_and_shutdown() {
        let tmp = TempDir::new().unwrap();
        let cfg = DaemonConfig::default_for_data_dir(tmp.path());
        let handle = start_background(cfg.clone()).unwrap();
        let client = DaemonClient::new(handle.socket_path());

        let pong = client.ping().unwrap();
        assert_eq!(pong["ok"], true);

        let repo = RepositoryId::parse("repo_daemon_test").unwrap();
        let scope = MemoryScope::Repository {
            workspace_id: None,
            repository_id: repo.clone(),
        };
        let req = CreateMemoryRequest {
            kind: MemoryKind::Decision,
            scope: scope.clone(),
            title: Some("IPC transport".into()),
            content: "Use local Unix domain socket for braind IPC.".into(),
            status: None,
            provenance: Provenance {
                source_kind: SourceKind::UserDeclared,
                agent: Some(AgentIdentity::new("daemon-test")),
                session_id: None,
                event_id: None,
                repository_id: Some(repo),
                commit: None,
                recorded_at: Utc::now(),
            },
            evidence: Vec::new(),
            tags: vec!["ipc".into()],
            importance: Importance::High,
            confidence: None,
            valid_from: None,
            valid_until: None,
            supersedes: None,
        };

        let rem = client
            .call("remember", &serde_json::to_value(req).unwrap())
            .unwrap();
        assert_eq!(rem["deduplicated"], false);

        let rec = client.recall("Unix domain socket", scope, true).unwrap();
        assert_eq!(rec["hits"].as_array().unwrap().len(), 1);

        let _ = client.shutdown().unwrap();
        handle.stop();
    }
}
