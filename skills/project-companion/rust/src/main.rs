use axum::{
    Json, Router,
    extract::{ConnectInfo, Path as AxPath, Query, State},
    http::{HeaderMap, Request, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rmcp::transport::streamable_http_server::session::{
    SessionState, SessionStore, SessionStoreError,
};
use rmcp::{
    ErrorData as McpError, Peer, RoleServer, ServerHandler, handler::server::wrapper::Parameters,
    model::*, tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{Mutex, broadcast},
};

const DEFAULT_NEXT_POLL_AFTER_MS: u64 = 15_000;
const FALLBACK_MAX_POLL_AFTER_MS: u64 = 3_600_000;

tokio::task_local! {
    static CURRENT_TRANSPORT_SOCKET_ID: String;
    static CURRENT_MCP_PROTOCOL_SESSION_ID: String;
}

#[derive(Clone)]
struct App {
    data: PathBuf,
    other_data: Option<PathBuf>,
    assets: PathBuf,
    port: u16,
    mcp_listener_port: Arc<std::sync::atomic::AtomicU16>,
    lan: bool,
    mcp_listener: bool,
    edition: String,
    mcp_path: String,
    mcp_name: String,
    registry_lock: Arc<Mutex<()>>,
    mcp_connections: Arc<std::sync::Mutex<HashMap<String, McpBinding>>>,
    transport_sockets: Arc<std::sync::Mutex<HashMap<String, TransportSocket>>>,
    mcp_session_identities: Arc<std::sync::Mutex<HashMap<String, McpSocketIdentity>>>,
    mcp_peers: Arc<std::sync::Mutex<HashMap<String, Peer<RoleServer>>>>,
    browser_sockets: Arc<std::sync::Mutex<HashMap<String, LiveSocket>>>,
    request_traces: Arc<std::sync::Mutex<RequestTraceState>>,
    wake_in_flight: Arc<std::sync::Mutex<HashSet<String>>>,
    guidance_events: broadcast::Sender<GuidanceEvent>,
    mcp_session_manager:
        Arc<rmcp::transport::streamable_http_server::session::local::LocalSessionManager>,
    mcp_session_store: Arc<dyn SessionStore>,
    service_started_at: String,
}
#[derive(Clone)]
struct AuthorizedMcpChat {
    chat_id: String,
    project_id: String,
    session_id: String,
    project_root: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GuidanceEvent {
    project_id: String,
    session_id: String,
    message_id: String,
}
#[derive(Clone)]
struct McpBinding {
    edition: String,
    project_id: String,
    session_id: String,
    connected: bool,
    connected_at: String,
    last_activity: String,
    last_guidance_poll: Option<String>,
    next_poll_at: Option<String>,
    next_poll_after_ms: u64,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveSocket {
    id: String,
    kind: String,
    edition: String,
    project_id: String,
    session_id: String,
    opened_at: String,
    last_activity: String,
}
#[derive(Clone)]
struct TransportSocket {
    id: String,
    kind: Option<String>,
    edition: Option<String>,
    project_id: Option<String>,
    project_name: Option<String>,
    session_id: Option<String>,
    chat_id: Option<String>,
    chat_label: Option<String>,
    mcp_protocol_session_id: Option<String>,
    user_agent: Option<String>,
    local_address: String,
    local_port: u16,
    remote_address: String,
    remote_port: u16,
    opened_at: String,
    last_transfer_at: String,
    bytes_received: u64,
    bytes_sent: u64,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
struct McpSocketIdentity {
    project_id: String,
    project_name: String,
    session_id: String,
    chat_id: String,
    chat_label: String,
}
#[derive(Clone)]
struct FileMcpSessionStore {
    directory: PathBuf,
    reserve_one_legacy_session: bool,
    legacy_session_id: Arc<std::sync::Mutex<Option<String>>>,
}
impl FileMcpSessionStore {
    fn new(data_dir: &Path, reserve_one_legacy_session: bool) -> io::Result<Self> {
        let directory = data_dir.join("mcp-sessions");
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            reserve_one_legacy_session,
            legacy_session_id: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    fn session_path(&self, session_id: &str) -> PathBuf {
        use sha2::Digest;
        let digest = sha2::Sha256::digest(session_id.as_bytes());
        self.directory.join(format!("{digest:x}.json"))
    }

    fn closed_path(&self, session_id: &str) -> PathBuf {
        self.session_path(session_id).with_extension("closed")
    }
}
#[async_trait::async_trait]
impl SessionStore for FileMcpSessionStore {
    async fn load(&self, session_id: &str) -> Result<Option<SessionState>, SessionStoreError> {
        match tokio::fs::read(self.session_path(session_id)).await {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if tokio::fs::metadata(self.closed_path(session_id))
                    .await
                    .is_ok()
                    || uuid::Uuid::parse_str(session_id).is_err()
                {
                    return Ok(None);
                }
                if self.reserve_one_legacy_session {
                    let Ok(mut reserved) = self.legacy_session_id.lock() else {
                        return Ok(None);
                    };
                    match reserved.as_deref() {
                        Some(existing) if existing != session_id => return Ok(None),
                        _ => *reserved = Some(session_id.to_owned()),
                    }
                }
                // Older releases did not persist initialize parameters. Recreate
                // a minimal MCP handshake once for their server-issued UUIDs so
                // hosts that retry a stale session ID can recover without an
                // initialize request. The tools require explicit project/chat
                // registration, so this does not restore or guess chat identity.
                let state = SessionState::new(InitializeRequestParams::default());
                self.store(session_id, &state).await?;
                Ok(Some(state))
            }
            Err(error) => Err(Box::new(error)),
        }
    }

    async fn store(&self, session_id: &str, state: &SessionState) -> Result<(), SessionStoreError> {
        let path = self.session_path(session_id);
        let bytes = serde_json::to_vec(state)?;
        let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        tokio::fs::write(&temp, bytes).await?;
        if let Err(error) = tokio::fs::rename(&temp, &path).await {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(Box::new(error));
        }
        Ok(())
    }

    async fn delete(&self, session_id: &str) -> Result<(), SessionStoreError> {
        match tokio::fs::remove_file(self.session_path(session_id)).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(Box::new(error)),
        }?;
        tokio::fs::write(self.closed_path(session_id), b"closed").await?;
        if self.reserve_one_legacy_session {
            if let Ok(mut reserved) = self.legacy_session_id.lock()
                && reserved.as_deref() == Some(session_id)
            {
                *reserved = None;
            }
        }
        Ok(())
    }
}
struct TrackedListener {
    inner: TcpListener,
    sockets: Arc<std::sync::Mutex<HashMap<String, TransportSocket>>>,
    mcp_audit: Option<McpListenerAudit>,
}
#[derive(Clone)]
struct McpListenerAudit {
    data_dir: PathBuf,
    edition: String,
    port: u16,
    endpoint: String,
}
struct TrackedStream {
    inner: TcpStream,
    id: String,
    sockets: Arc<std::sync::Mutex<HashMap<String, TransportSocket>>>,
    mcp_audit: Option<McpListenerAudit>,
}
#[derive(Clone, Copy)]
struct PeerAddr(SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, TrackedListener>>
    for PeerAddr
{
    fn connect_info(stream: axum::serve::IncomingStream<'_, TrackedListener>) -> Self {
        Self(*stream.remote_addr())
    }
}
impl axum::serve::Listener for TrackedListener {
    type Io = TrackedStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                Ok((stream, remote)) => {
                    let id = uuid::Uuid::new_v4().to_string();
                    let local = stream.local_addr().ok();
                    let opened_at = chrono::Utc::now().to_rfc3339();
                    if let (Some(local), Ok(mut sockets)) = (local, self.sockets.lock()) {
                        sockets.insert(
                            id.clone(),
                            TransportSocket {
                                id: id.clone(),
                                kind: None,
                                edition: None,
                                project_id: None,
                                project_name: None,
                                session_id: None,
                                chat_id: None,
                                chat_label: None,
                                mcp_protocol_session_id: None,
                                user_agent: None,
                                local_address: local.ip().to_string(),
                                local_port: local.port(),
                                remote_address: remote.ip().to_string(),
                                remote_port: remote.port(),
                                opened_at: opened_at.clone(),
                                last_transfer_at: opened_at.clone(),
                                bytes_received: 0,
                                bytes_sent: 0,
                            },
                        );
                    }
                    if let (Some(audit), Some(local)) = (&self.mcp_audit, local) {
                        audit_mcp_at(
                            &audit.data_dir,
                            &audit.edition,
                            audit.port,
                            &audit.endpoint,
                            "tcp_socket_accepted",
                            json!({
                                "transportSocketId": id,
                                "localAddress": local.ip().to_string(),
                                "localPort": local.port(),
                                "remoteAddress": remote.ip().to_string(),
                                "remotePort": remote.port(),
                                "openedAt": opened_at,
                            }),
                        );
                    }
                    return (
                        TrackedStream {
                            inner: stream,
                            id,
                            sockets: self.sockets.clone(),
                            mcp_audit: self.mcp_audit.clone(),
                        },
                        remote,
                    );
                }
                Err(error) => {
                    eprintln!("TCP accept failed: {error}");
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

impl TrackedStream {
    fn record_transfer(&self, sent: bool, bytes: usize) {
        if bytes == 0 {
            return;
        }
        if let Ok(mut sockets) = self.sockets.lock()
            && let Some(socket) = sockets.get_mut(&self.id)
        {
            if sent {
                socket.bytes_sent = socket.bytes_sent.saturating_add(bytes as u64);
            } else {
                socket.bytes_received = socket.bytes_received.saturating_add(bytes as u64);
            }
            socket.last_transfer_at = chrono::Utc::now().to_rfc3339();
        }
    }
}

impl AsyncRead for TrackedStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buffer.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buffer) {
            Poll::Ready(Ok(())) => {
                this.record_transfer(false, buffer.filled().len().saturating_sub(before));
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncWrite for TrackedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buffer) {
            Poll::Ready(Ok(bytes)) => {
                this.record_transfer(true, bytes);
                Poll::Ready(Ok(bytes))
            }
            other => other,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffers: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write_vectored(cx, buffers) {
            Poll::Ready(Ok(bytes)) => {
                this.record_transfer(true, bytes);
                Poll::Ready(Ok(bytes))
            }
            other => other,
        }
    }
}

impl Drop for TrackedStream {
    fn drop(&mut self) {
        let socket = self
            .sockets
            .lock()
            .ok()
            .and_then(|mut sockets| sockets.remove(&self.id));
        if let (Some(audit), Some(socket)) = (&self.mcp_audit, socket) {
            audit_mcp_at(
                &audit.data_dir,
                &audit.edition,
                audit.port,
                &audit.endpoint,
                "tcp_socket_closed",
                json!({
                    "transportSocketId": socket.id,
                    "kind": socket.kind,
                    "localAddress": socket.local_address,
                    "localPort": socket.local_port,
                    "remoteAddress": socket.remote_address,
                    "remotePort": socket.remote_port,
                    "openedAt": socket.opened_at,
                    "lastTransferAt": socket.last_transfer_at,
                    "bytesReceived": socket.bytes_received,
                    "bytesSent": socket.bytes_sent,
                    "chatId": socket.chat_id,
                    "sessionId": socket.session_id,
                    "mcpProtocolSessionId": socket.mcp_protocol_session_id,
                    "userAgent": socket.user_agent,
                }),
            );
        }
    }
}

fn set_transport_socket_identity(socket: &mut TransportSocket, identity: &McpSocketIdentity) {
    socket.project_id = Some(identity.project_id.clone());
    socket.project_name = Some(identity.project_name.clone());
    socket.session_id = Some(identity.session_id.clone());
    socket.chat_id = Some(identity.chat_id.clone());
    socket.chat_label = Some(identity.chat_label.clone());
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestTrace {
    id: String,
    method: String,
    path: String,
    started_at: String,
    origin: String,
    direction: String,
    project_name: Option<String>,
    chat_label: Option<String>,
    chat_id: Option<String>,
    session_id: Option<String>,
    mcp_protocol_session_id: Option<String>,
    local_address: Option<String>,
    local_port: Option<u16>,
    remote_address: Option<String>,
    remote_port: Option<u16>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompletedRequestTrace {
    id: String,
    method: String,
    path: String,
    status: u16,
    started_at: String,
    finished_at: String,
    duration_ms: u128,
    origin: String,
    direction: String,
    project_name: Option<String>,
    chat_label: Option<String>,
    chat_id: Option<String>,
    session_id: Option<String>,
    mcp_protocol_session_id: Option<String>,
    local_address: Option<String>,
    local_port: Option<u16>,
    remote_address: Option<String>,
    remote_port: Option<u16>,
}
#[derive(Default)]
struct RequestTraceState {
    active: HashMap<String, RequestTrace>,
    recent: VecDeque<CompletedRequestTrace>,
}
fn audit_mcp_at(
    data_dir: &Path,
    edition: &str,
    port: u16,
    endpoint: &str,
    event: &str,
    details: Value,
) {
    static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
    const ROTATIONS: usize = 3;

    let mut entry = json!({
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "event": event,
        "edition": edition,
        "listenerPort": port,
        "endpoint": endpoint,
        "processId": std::process::id(),
    });
    if let (Some(target), Some(source)) = (entry.as_object_mut(), details.as_object()) {
        for (key, value) in source {
            target.insert(key.clone(), value.clone());
        }
    }
    let Ok(line) = serde_json::to_vec(&entry) else {
        return;
    };
    let path = data_dir.join("logs").join("mcp-events.jsonl");
    let Ok(_guard) = LOG_LOCK.lock() else {
        return;
    };
    let Some(parent) = path.parent() else { return };
    if let Err(error) = fs::create_dir_all(parent) {
        eprintln!("[mcp-log] cannot create log directory: {error}");
        return;
    }
    if fs::metadata(&path)
        .map(|metadata| metadata.len() >= MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let oldest = PathBuf::from(format!("{}.{}", path.display(), ROTATIONS));
        let _ = fs::remove_file(oldest);
        for rotation in (1..ROTATIONS).rev() {
            let from = PathBuf::from(format!("{}.{}", path.display(), rotation));
            let to = PathBuf::from(format!("{}.{}", path.display(), rotation + 1));
            let _ = fs::rename(from, to);
        }
        let first = PathBuf::from(format!("{}.1", path.display()));
        let _ = fs::rename(&path, first);
    }
    use std::io::Write;
    match fs::OpenOptions::new().create(true).append(true).open(&path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(&line).and_then(|_| file.write_all(b"\n")) {
                eprintln!("[mcp-log] cannot append event: {error}");
            }
        }
        Err(error) => eprintln!("[mcp-log] cannot open event log: {error}"),
    }
    eprintln!("[mcp] {}", String::from_utf8_lossy(&line));
}
fn audit_mcp(a: &App, event: &str, details: Value) {
    let port = if a.mcp_listener {
        a.port
    } else {
        let listener_port = a
            .mcp_listener_port
            .load(std::sync::atomic::Ordering::Relaxed);
        if listener_port == 0 {
            a.port
        } else {
            listener_port
        }
    };
    let endpoint = if a.mcp_listener {
        a.mcp_path.as_str()
    } else {
        "/mcp"
    };
    audit_mcp_at(&a.data, &a.edition, port, endpoint, event, details);
}
struct McpLease {
    id: String,
    data_dir: PathBuf,
    edition: String,
    port: u16,
    mcp_path: String,
    connections: Arc<std::sync::Mutex<HashMap<String, McpBinding>>>,
    peers: Arc<std::sync::Mutex<HashMap<String, Peer<RoleServer>>>>,
}
struct McpToolAuditGuard {
    data_dir: PathBuf,
    edition: String,
    port: u16,
    endpoint: String,
    connection_id: String,
    tool_name: String,
    project_id: Option<String>,
    session_id: Option<String>,
    chat_id: Option<String>,
    started: Instant,
    outcome: &'static str,
}
impl McpToolAuditGuard {
    fn succeed(&mut self) {
        self.outcome = "success";
    }
}
impl Drop for McpToolAuditGuard {
    fn drop(&mut self) {
        audit_mcp_at(
            &self.data_dir,
            &self.edition,
            self.port,
            &self.endpoint,
            "tool_call_completed",
            json!({
                "rpcMethod": "tools/call",
                "toolName": self.tool_name,
                "connectionId": self.connection_id,
                "projectId": self.project_id,
                "sessionId": self.session_id,
                "chatId": self.chat_id,
                "outcome": self.outcome,
                "durationMs": self.started.elapsed().as_millis(),
            }),
        );
    }
}
impl Drop for McpLease {
    fn drop(&mut self) {
        let mut binding_snapshot = None;
        if let Ok(mut active) = self.connections.lock() {
            if let Some(binding) = active.get_mut(&self.id) {
                binding.connected = false;
                binding.last_activity = chrono::Utc::now().to_rfc3339();
                binding_snapshot = Some(binding.clone());
            }
        }
        if let Ok(mut peers) = self.peers.lock() {
            peers.remove(&self.id);
        }
        let chat_id = binding_snapshot.as_ref().and_then(|binding| {
            read_json::<Registry>(&self.data_dir.join("registry.json"))
                .projects
                .into_iter()
                .find(|project| project.id == binding.project_id)
                .and_then(|project| {
                    project
                        .sessions
                        .into_iter()
                        .find(|session| session.id == binding.session_id)
                        .map(|session| session.chat_id)
                })
        });
        audit_mcp_at(
            &self.data_dir,
            &self.edition,
            self.port,
            &self.mcp_path,
            "connection_closed",
            json!({
                "connectionId": self.id,
                "chatId": chat_id,
                "projectId": binding_snapshot.as_ref().map(|binding| binding.project_id.as_str()),
                "sessionId": binding_snapshot.as_ref().map(|binding| binding.session_id.as_str()),
            }),
        );
    }
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Registry {
    projects: Vec<Project>,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Project {
    id: String,
    key: String,
    name: String,
    root: String,
    sessions: Vec<Session>,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Session {
    id: String,
    chat_id: String,
    label: String,
    root: String,
    branch: String,
    head: String,
    thread_id: String,
    #[serde(default = "default_true")]
    mirror_chat: bool,
    docs: Vec<String>,
    diagrams: Vec<Diagram>,
    diagram_dir: String,
    last_seen: String,
    last_guidance_poll: Option<String>,
    guidance_reads: u64,
    #[serde(default = "default_poll_interval")]
    next_poll_after_ms: u64,
    poll_empty_streak: u32,
    wake_supported: Option<bool>,
    wake_command: Option<WakeCommand>,
    last_wake_attempt: Option<String>,
    last_wake_result: Option<String>,
    last_wake_fingerprint: Option<String>,
    wake_attempts: u32,
    last_notification_attempt: Option<String>,
    last_notification_sent: Option<String>,
    last_notification_error: Option<String>,
    last_notification_fingerprint: Option<String>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DeliveryAttempt {
    message_id: String,
    adapter: String,
    outcome: String,
    attempted_at: String,
    detail: Option<String>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct GuidanceAck {
    message_id: String,
    acknowledged_at: String,
}
#[derive(Debug, Default, Serialize, Deserialize, Clone, JsonSchema, PartialEq, Eq)]
#[serde(default)]
struct WakeCommand {
    program: String,
    args: Vec<String>,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Diagram {
    id: String,
    title: String,
    doc: String,
    source: String,
    svg: bool,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    category: String,
    text: String,
    status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    annotation: Option<Value>,
    #[serde(alias = "created_at")]
    created_at: String,
}
#[derive(Deserialize)]
struct Register {
    project_root: String,
    label: Option<String>,
    chat_id: Option<String>,
    session_key: Option<String>,
    thread_id: Option<String>,
    wake_supported: Option<bool>,
    wake_command: Option<WakeCommand>,
}
#[derive(Deserialize)]
struct Guid {
    text: String,
    category: Option<String>,
    status: Option<String>,
    annotation: Option<Value>,
}
#[derive(Deserialize)]
struct MirrorSetting {
    enabled: bool,
}
#[derive(Deserialize)]
struct NewTodo {
    title: String,
    description: Option<String>,
    priority: Option<String>,
}
#[derive(Deserialize)]
struct SetPriority {
    title: String,
    priority: String,
}
#[derive(Deserialize)]
struct Q {
    session: Option<String>,
    name: Option<String>,
    id: Option<String>,
    path: Option<String>,
}
fn read_json<T: for<'a> Deserialize<'a> + Default>(p: &Path) -> T {
    fs::read(p)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn write_json<T: Serialize>(p: &Path, v: &T) {
    if let Some(d) = p.parent() {
        let _ = fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        let _ = fs::write(&tmp, b);
        let _ = fs::rename(tmp, p);
    }
}
fn registry(a: &App) -> Registry {
    registry_at(&a.data)
}
fn registry_at(data: &Path) -> Registry {
    read_json(&data.join("registry.json"))
}
fn pending_guidance(a: &App, pid: &str, sid: &str) -> Vec<Message> {
    let file = a
        .data
        .join("projects")
        .join(pid)
        .join("sessions")
        .join(sid)
        .join("guidance.jsonl");
    let ack_file = a
        .data
        .join("projects")
        .join(pid)
        .join("sessions")
        .join(sid)
        .join("guidance-acks.jsonl");
    let acknowledged: HashSet<String> = fs::read_to_string(ack_file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<GuidanceAck>(line).ok())
        .map(|ack| ack.message_id)
        .collect();
    fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Message>(line).ok())
        .filter(|message| message.status == "new" && !acknowledged.contains(&message.id))
        .collect()
}
fn acknowledge_guidance(
    a: &App,
    pid: &str,
    sid: &str,
    message_ids: &[String],
) -> std::io::Result<Vec<String>> {
    use std::io::Write;
    let pending = pending_guidance(a, pid, sid);
    let pending_ids: HashSet<&str> = pending.iter().map(|message| message.id.as_str()).collect();
    let mut acknowledged: HashSet<String> = fs::read_to_string(
        a.data
            .join("projects")
            .join(pid)
            .join("sessions")
            .join(sid)
            .join("guidance-acks.jsonl"),
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|line| serde_json::from_str::<GuidanceAck>(line).ok())
    .map(|ack| ack.message_id)
    .collect();
    let mut newly_acknowledged = Vec::new();
    let file = a
        .data
        .join("projects")
        .join(pid)
        .join("sessions")
        .join(sid)
        .join("guidance-acks.jsonl");
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut output = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    for message_id in message_ids {
        if pending_ids.contains(message_id.as_str()) && acknowledged.insert(message_id.clone()) {
            let ack = GuidanceAck {
                message_id: message_id.clone(),
                acknowledged_at: chrono::Utc::now().to_rfc3339(),
            };
            writeln!(output, "{}", serde_json::to_string(&ack).unwrap())?;
            newly_acknowledged.push(message_id.clone());
            append_delivery_attempt(
                a,
                pid,
                sid,
                message_id,
                "agent_acknowledgement",
                "acknowledged",
                Some("Agent explicitly acknowledged this Guidance item".into()),
            );
        }
    }
    Ok(newly_acknowledged)
}
fn append_delivery_attempt(
    a: &App,
    pid: &str,
    sid: &str,
    message_id: &str,
    adapter: &str,
    outcome: &str,
    detail: Option<String>,
) {
    use std::io::Write;
    let file = a
        .data
        .join("projects")
        .join(pid)
        .join("sessions")
        .join(sid)
        .join("delivery.jsonl");
    if let Some(parent) = file.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let attempt = DeliveryAttempt {
        message_id: message_id.into(),
        adapter: adapter.into(),
        outcome: outcome.into(),
        attempted_at: chrono::Utc::now().to_rfc3339(),
        detail,
    };
    if let Ok(mut output) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(output, "{}", serde_json::to_string(&attempt).unwrap());
    }
}
fn wake_retry_delay_ms(attempts: u32, accepted: bool) -> i64 {
    let base: i64 = if accepted { 60_000 } else { 15_000 };
    (base.saturating_mul(2_i64.saturating_pow(attempts.saturating_sub(1).min(5)))).min(300_000)
}
fn guidance_poll_interval_ms(empty_streak: u32, has_guidance: bool, wake_enabled: bool) -> u64 {
    if wake_enabled {
        return 0;
    }
    if has_guidance {
        return DEFAULT_NEXT_POLL_AFTER_MS;
    }
    DEFAULT_NEXT_POLL_AFTER_MS
        .saturating_mul(1u64 << empty_streak.min(16))
        .min(FALLBACK_MAX_POLL_AFTER_MS)
}
fn wake_was_accepted(result: &str) -> bool {
    result.starts_with("Wake command accepted")
        || result.starts_with("Wake process started")
        || result.starts_with("Wake process exited successfully")
}
fn preferred_wake_command(_thread_id: &str, declared: Option<WakeCommand>) -> Option<WakeCommand> {
    // Wakeability belongs to the host adapter. Never infer that spawning a second
    // CLI process can safely take over an already active desktop conversation.
    declared
}
fn mcp_chat_is_registered(a: &App, chat_id: &str, project_root: &str) -> bool {
    let Ok(root) = fs::canonicalize(project_root) else {
        return false;
    };
    registry(a).projects.iter().any(|project| {
        fs::canonicalize(&project.root).is_ok_and(|registered_root| registered_root == root)
            && project
                .sessions
                .iter()
                .any(|session| session.chat_id == chat_id)
    })
}
fn registration_is_valid(chat_id: &str, project_root: &Path) -> bool {
    !chat_id.trim().is_empty() && project_root.is_dir()
}
async fn invoke_wake_command(a: &App, pid: &str, sid: &str) -> Result<Value, String> {
    let key = format!("{pid}/{sid}");
    {
        let mut in_flight = a.wake_in_flight.lock().map_err(|e| e.to_string())?;
        if !in_flight.insert(key.clone()) {
            return Ok(json!({"started":false,"status":"already-running"}));
        }
    }
    let pending = pending_guidance(a, pid, sid);
    let pending_ids = pending.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    let fingerprint = key_id(
        &pending
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
            .join("|"),
    );
    let (command, attempt, root, chat_id, project_id, session_id) = {
        let _guard = a.registry_lock.lock().await;
        let mut reg = registry(a);
        let Some(project) = reg.projects.iter_mut().find(|p| p.id == pid) else {
            if let Ok(mut in_flight) = a.wake_in_flight.lock() {
                in_flight.remove(&key);
            }
            return Err("Unknown project".into());
        };
        let Some(session) = project.sessions.iter_mut().find(|s| s.id == sid) else {
            if let Ok(mut in_flight) = a.wake_in_flight.lock() {
                in_flight.remove(&key);
            }
            return Err("Unknown session".into());
        };
        if !mcp_chat_is_registered(a, &session.chat_id, &session.root) {
            if let Ok(mut in_flight) = a.wake_in_flight.lock() {
                in_flight.remove(&key);
            }
            return Err(
                "This chat is no longer registered in this Project Companion instance".into(),
            );
        }
        let Some(command) = session.wake_command.clone() else {
            if let Ok(mut in_flight) = a.wake_in_flight.lock() {
                in_flight.remove(&key);
            }
            return Err("This agent did not register a wake command".into());
        };
        if session.last_wake_fingerprint.as_deref() != Some(fingerprint.as_str()) {
            session.wake_attempts = 0;
        }
        session.wake_attempts = session.wake_attempts.saturating_add(1);
        session.last_wake_attempt = Some(chrono::Utc::now().to_rfc3339());
        session.last_wake_fingerprint = Some(fingerprint);
        let values = (
            command,
            session.wake_attempts,
            session.root.clone(),
            session.chat_id.clone(),
            project.id.clone(),
            session.id.clone(),
        );
        write_json(&a.data.join("registry.json"), &reg);
        values
    };
    let mcp_port = a
        .mcp_listener_port
        .load(std::sync::atomic::Ordering::Relaxed);
    if mcp_port == 0 {
        if let Ok(mut in_flight) = a.wake_in_flight.lock() {
            in_flight.remove(&key);
        }
        return Err("MCP listener is not ready for this edition".into());
    }
    let endpoint = format!("http://127.0.0.1:{mcp_port}/mcp");
    let replace = |arg: &str| {
        arg.replace("{project_id}", &project_id)
            .replace("{session_id}", &session_id)
            .replace("{chat_id}", &chat_id)
            .replace("{project_root}", &root)
            .replace("{mcp_endpoint}", &endpoint)
    };
    let mut child = tokio::process::Command::new(&command.program);
    child
        .args(command.args.iter().map(|arg| replace(arg)))
        .current_dir(&root)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(false);
    match child.spawn() {
        Ok(child) => {
            let process_id = child.id();
            let started = process_id.map_or_else(
                || "Wake process started; awaiting Guidance read acknowledgement.".to_string(),
                |id| {
                    format!(
                        "Wake process started (pid {id}); awaiting Guidance read acknowledgement."
                    )
                },
            );
            {
                let _guard = a.registry_lock.lock().await;
                let mut reg = registry(a);
                if let Some(session) = reg
                    .projects
                    .iter_mut()
                    .find(|p| p.id == pid)
                    .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
                {
                    session.last_wake_result = Some(started.clone());
                    write_json(&a.data.join("registry.json"), &reg);
                }
            }
            let app = a.clone();
            let key = key.clone();
            let pid = pid.to_string();
            let sid = sid.to_string();
            for message_id in &pending_ids {
                append_delivery_attempt(
                    a,
                    &pid,
                    &sid,
                    message_id,
                    "host_wake_command",
                    "process_started",
                    Some(started.clone()),
                );
            }
            let pending_ids = pending_ids.clone();
            tokio::spawn(async move {
                let outcome = match child.wait_with_output().await {
                    Ok(output) if output.status.success() => format!(
                        "Wake process exited successfully (code {}).",
                        output.status.code().unwrap_or(0)
                    ),
                    Ok(output) => {
                        let code = output
                            .status
                            .code()
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "signal".into());
                        let detail = String::from_utf8_lossy(&output.stderr);
                        let detail = detail.trim();
                        let detail: String = detail
                            .chars()
                            .rev()
                            .take(600)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        if detail.is_empty() {
                            format!("Wake process exited with failure (code {code}).")
                        } else {
                            format!("Wake process exited with failure (code {code}): {detail}")
                        }
                    }
                    Err(error) => format!("Wake process wait failed: {error}"),
                };
                let _guard = app.registry_lock.lock().await;
                let mut reg = registry(&app);
                if let Some(session) = reg
                    .projects
                    .iter_mut()
                    .find(|p| p.id == pid)
                    .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
                {
                    session.last_wake_result = Some(outcome.clone());
                    write_json(&app.data.join("registry.json"), &reg);
                }
                drop(_guard);
                for message_id in &pending_ids {
                    append_delivery_attempt(
                        &app,
                        &pid,
                        &sid,
                        message_id,
                        "host_wake_command",
                        if wake_was_accepted(&outcome) {
                            "process_succeeded"
                        } else {
                            "process_failed"
                        },
                        Some(outcome.clone()),
                    );
                }
                if let Ok(mut in_flight) = app.wake_in_flight.lock() {
                    in_flight.remove(&key);
                }
            });
            Ok(
                json!({"started":true,"attempt":attempt,"pid":process_id,"result":started,"acknowledged":false}),
            )
        }
        Err(error) => {
            let outcome = format!("Wake command could not start: {error}");
            {
                let _guard = a.registry_lock.lock().await;
                let mut reg = registry(a);
                if let Some(session) = reg
                    .projects
                    .iter_mut()
                    .find(|p| p.id == pid)
                    .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
                {
                    session.last_wake_result = Some(outcome.clone());
                    write_json(&a.data.join("registry.json"), &reg);
                }
            }
            if let Ok(mut in_flight) = a.wake_in_flight.lock() {
                in_flight.remove(&key);
            }
            for message_id in &pending_ids {
                append_delivery_attempt(
                    a,
                    pid,
                    sid,
                    message_id,
                    "host_wake_command",
                    "start_failed",
                    Some(outcome.clone()),
                );
            }
            Err(outcome)
        }
    }
}
async fn wake_watchdog(a: App) {
    let mut timer = tokio::time::interval(Duration::from_secs(5));
    loop {
        timer.tick().await;
        let reg = registry(&a);
        for project in reg.projects {
            for session in project.sessions {
                if !mcp_chat_is_registered(&a, &session.chat_id, &session.root) {
                    continue;
                }
                if session.wake_supported != Some(true) || session.wake_command.is_none() {
                    continue;
                }
                let pending = pending_guidance(&a, &project.id, &session.id);
                if pending.is_empty() {
                    continue;
                }
                let fingerprint = key_id(
                    &pending
                        .iter()
                        .map(|m| m.id.as_str())
                        .collect::<Vec<_>>()
                        .join("|"),
                );
                let same_pending =
                    session.last_wake_fingerprint.as_deref() == Some(fingerprint.as_str());
                let now = chrono::Utc::now();
                let elapsed = session
                    .last_wake_attempt
                    .as_deref()
                    .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
                    .map(|v| (now - v.with_timezone(&chrono::Utc)).num_milliseconds())
                    .unwrap_or(i64::MAX);
                let accepted = session
                    .last_wake_result
                    .as_deref()
                    .is_some_and(wake_was_accepted);
                let notification_grace = session.last_notification_fingerprint.as_deref()
                    == Some(fingerprint.as_str())
                    && session
                        .last_notification_sent
                        .as_deref()
                        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                        .is_some_and(|sent| {
                            (now - sent.with_timezone(&chrono::Utc)).num_milliseconds() < 15_000
                        });
                if notification_grace {
                    continue;
                }
                if same_pending && elapsed < wake_retry_delay_ms(session.wake_attempts, accepted) {
                    continue;
                }
                let app = a.clone();
                let pid = project.id.clone();
                let sid = session.id.clone();
                tokio::spawn(async move {
                    let _ = invoke_wake_command(&app, &pid, &sid).await;
                });
            }
        }
    }
}
fn append_guidance(a: &App, pid: &str, sid: &str, message: &Message) -> std::io::Result<()> {
    use std::io::Write;
    let file = a
        .data
        .join("projects")
        .join(pid)
        .join("sessions")
        .join(sid)
        .join("guidance.jsonl");
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    writeln!(f, "{}", serde_json::to_string(message).unwrap())?;
    let _ = a.guidance_events.send(GuidanceEvent {
        project_id: pid.into(),
        session_id: sid.into(),
        message_id: message.id.clone(),
    });
    Ok(())
}
async fn notify_guidance_peers(a: &App, pid: &str, sid: &str, message: &Message) -> usize {
    let targets = {
        let Some(connections) = a.mcp_connections.lock().ok() else {
            return 0;
        };
        let Some(peers) = a.mcp_peers.lock().ok() else {
            return 0;
        };
        connections
            .iter()
            .filter(|(_, binding)| {
                binding.connected
                    && binding.edition == a.edition
                    && binding.project_id == pid
                    && binding.session_id == sid
            })
            .filter_map(|(id, binding)| {
                peers
                    .get(id)
                    .cloned()
                    .map(|peer| (id.clone(), binding.clone(), peer))
            })
            .collect::<Vec<_>>()
    };
    let now = chrono::Utc::now().to_rfc3339();
    let next_poll_after_ms = registry(a)
        .projects
        .iter()
        .find(|project| project.id == pid)
        .and_then(|project| project.sessions.iter().find(|session| session.id == sid))
        .map(|session| session.next_poll_after_ms)
        .unwrap_or(DEFAULT_NEXT_POLL_AFTER_MS);
    let pending_fingerprint = key_id(
        &pending_guidance(a, pid, sid)
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
            .join("|"),
    );
    {
        let _guard = a.registry_lock.lock().await;
        let mut reg = registry(a);
        if let Some(session) = reg
            .projects
            .iter_mut()
            .find(|p| p.id == pid)
            .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
        {
            session.last_notification_attempt = Some(now);
            session.last_notification_fingerprint = Some(pending_fingerprint);
            session.last_notification_error = if targets.is_empty() {
                Some("No connected MCP notification stream; using the registered host wake command if available".into())
            } else {
                None
            };
            write_json(&a.data.join("registry.json"), &reg);
        }
    }
    let mut sent = 0;
    let mut last_error = None;
    for (connection_id, binding, peer) in targets {
        let started_at = chrono::Utc::now().to_rfc3339();
        let started = Instant::now();
        #[allow(deprecated)]
        let notification =
            ServerNotification::LoggingMessageNotification(LoggingMessageNotification::new(
                LoggingMessageNotificationParam::new(
                    LoggingLevel::Info,
                    json!({
                        "type":"project-companion.guidance_ready",
                        "project_id":pid,
                        "session_id":sid,
                        "message_id":message.id,
                        "next_poll_after_ms":next_poll_after_ms,
                    }),
                )
                .with_logger("project-companion.guidance"),
            ));
        let (status, error) = match tokio::time::timeout(
            Duration::from_secs(2),
            peer.send_notification(notification),
        )
        .await
        {
            Ok(Ok(())) => {
                sent += 1;
                (200, None)
            }
            Ok(Err(error)) => (502, Some(format!("MCP notification failed: {error:?}"))),
            Err(_) => (
                504,
                Some("MCP notification timed out after 2 seconds".into()),
            ),
        };
        if let Some(error) = &error {
            last_error = Some(error.clone());
        }
        audit_mcp(
            a,
            "server_notification_completed",
            json!({
                "rpcMethod": "notifications/message",
                "logger": "project-companion.guidance",
                "notificationType": "project-companion.guidance_ready",
                "connectionId": connection_id,
                "projectId": pid,
                "sessionId": sid,
                "messageId": message.id,
                "httpStatus": status,
                "durationMs": started.elapsed().as_millis(),
                "error": error,
            }),
        );
        record_mcp_notification_trace(
            a,
            &binding,
            message,
            status,
            started_at,
            started.elapsed().as_millis(),
        );
    }
    {
        let _guard = a.registry_lock.lock().await;
        let mut reg = registry(a);
        if let Some(session) = reg
            .projects
            .iter_mut()
            .find(|p| p.id == pid)
            .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
        {
            if sent > 0 {
                session.last_notification_sent = Some(chrono::Utc::now().to_rfc3339());
                session.last_notification_error = None;
            } else if let Some(error) = last_error.as_ref() {
                session.last_notification_error = Some(error.clone());
            }
            write_json(&a.data.join("registry.json"), &reg);
        }
    }
    let detail = if sent > 0 {
        Some(format!(
            "Accepted by {sent} active MCP peer(s); this is not a read acknowledgement."
        ))
    } else {
        last_error
            .clone()
            .or_else(|| Some("No active MCP peer for this chat.".into()))
    };
    append_delivery_attempt(
        a,
        pid,
        sid,
        &message.id,
        "mcp_notification",
        if sent > 0 {
            "transport_accepted"
        } else {
            "unavailable_or_failed"
        },
        detail,
    );
    sent
}
async fn deliver_guidance_notification(a: &App, pid: &str, sid: &str, message: &Message) -> Value {
    let mcp_notifications_sent = notify_guidance_peers(a, pid, sid, message).await;
    let session = registry(a)
        .projects
        .iter()
        .find(|p| p.id == pid)
        .and_then(|p| p.sessions.iter().find(|s| s.id == sid))
        .cloned();
    // The live MCP event is the first, cheap delivery signal. If no peer accepts it,
    // immediately fall through to an exact-chat host wake. Accepted notifications
    // are not acknowledgements; the watchdog invokes the wake adapter if the inbox
    // remains unread after the short event grace period.
    let wake_needed = mcp_notifications_sent == 0
        && session
            .as_ref()
            .is_some_and(|session| session.wake_command.is_some());
    let wake_result = if wake_needed {
        invoke_wake_command(a, pid, sid).await.ok()
    } else {
        None
    };
    json!({"mcpNotificationsSent":mcp_notifications_sent,"wake":wake_result,"wakeDeferredAfterNotification":mcp_notifications_sent > 0 && session.as_ref().is_some_and(|session| session.wake_command.is_some()),"acknowledged":false})
}
async fn reset_poll_schedule(a: &App, pid: &str, sid: &str) {
    let now = chrono::Utc::now();
    let last = now.to_rfc3339();
    let mut interval = DEFAULT_NEXT_POLL_AFTER_MS;
    {
        let _guard = a.registry_lock.lock().await;
        let mut reg = registry(a);
        if let Some(session) = reg
            .projects
            .iter_mut()
            .find(|p| p.id == pid)
            .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
        {
            session.poll_empty_streak = 0;
            interval = if session.wake_command.is_some() {
                0
            } else {
                DEFAULT_NEXT_POLL_AFTER_MS
            };
            session.next_poll_after_ms = interval;
            write_json(&a.data.join("registry.json"), &reg);
        }
    }
    if let Ok(mut active) = a.mcp_connections.lock() {
        for binding in active
            .values_mut()
            .filter(|b| b.project_id == pid && b.session_id == sid)
        {
            binding.next_poll_after_ms = interval;
            binding.next_poll_at = if interval == 0 {
                None
            } else {
                Some((now + chrono::Duration::milliseconds(interval as i64)).to_rfc3339())
            };
            binding.last_activity = last.clone();
        }
    }
}
async fn queue_restart_notices(a: &App) {
    let reg = registry(a);
    for project in reg.projects {
        for session in project.sessions {
            if !mcp_chat_is_registered(a, &session.chat_id, &session.root) {
                continue;
            }
            let file = a
                .data
                .join("projects")
                .join(&project.id)
                .join("sessions")
                .join(&session.id)
                .join("guidance.jsonl");
            if let Some(parent) = file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let message = Message {
                id: uuid::Uuid::new_v4().to_string(),
                category: "reconnect".into(),
                text: format!(
                    "Project Companion restarted at {}. Reconnect to the same /mcp endpoint, initialize a fresh session, call register_context with this chat's existing stable chat_id and repository root, then call read_guidance. After receiving any returned messages, call read_guidance again with their IDs in acknowledged_message_ids. Reconnect automatically after transport failures; do not wait for another user message. Saved project data and inbox messages are intact.",
                    a.service_started_at
                ),
                status: "new".into(),
                annotation: None,
                created_at: a.service_started_at.clone(),
            };
            use std::io::Write;
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
                if writeln!(f, "{}", serde_json::to_string(&message).unwrap()).is_ok() {
                    audit_mcp(
                        a,
                        "restart_notice_queued",
                        json!({
                            "projectId": project.id,
                            "projectName": project.name,
                            "sessionId": session.id,
                            "chatId": session.chat_id,
                            "messageId": message.id,
                            "createdAt": message.created_at,
                        }),
                    );
                    if session.wake_command.is_some() {
                        let wake = invoke_wake_command(a, &project.id, &session.id).await;
                        audit_mcp(
                            a,
                            "restart_notice_wake",
                            json!({
                                "projectId": project.id,
                                "sessionId": session.id,
                                "chatId": session.chat_id,
                                "outcome": wake,
                            }),
                        );
                    }
                } else {
                    audit_mcp(
                        a,
                        "restart_notice_queue_failed",
                        json!({"projectId": project.id, "sessionId": session.id, "chatId": session.chat_id}),
                    );
                }
            }
        }
    }
}
fn default_true() -> bool {
    true
}
fn default_poll_interval() -> u64 {
    DEFAULT_NEXT_POLL_AFTER_MS
}
fn git(root: &str, args: &[&str]) -> String {
    std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}
fn repo_id(root: &str) -> (String, String, String) {
    let remote = git(root, &["remote", "get-url", "origin"]);
    let trimmed = remote.trim_end_matches(".git");
    let normalized = trimmed.replace(':', "/");
    let parts: Vec<&str> = normalized.split('/').collect();
    let (name, key) = if parts.len() >= 2 && !remote.is_empty() {
        let n = parts[parts.len() - 1].to_string();
        (
            n,
            format!("{}-{}", parts[parts.len() - 2], parts[parts.len() - 1]),
        )
    } else {
        let n = Path::new(root)
            .file_name()
            .and_then(|x| x.to_str())
            .unwrap_or("project")
            .to_string();
        let k = n.to_lowercase().replace(" ", "-");
        (n, k)
    };
    let id = key.to_lowercase().replace(' ', "-");
    (id, key, name)
}
fn docs(root: &str) -> Vec<String> {
    let candidates = [
        "README.md",
        "ARCHITECTURE.md",
        "architecture.md",
        "ARCHITECTURE_OVERVIEW.md",
        "ARCHITECTURE_NOTES.md",
        "DEVELOPMENT.md",
        "AGENTS.md",
        "CONTRIBUTING.md",
        "DESIGN.md",
        "DESIGN_REQUIREMENTS.md",
        "DATABASE_SCHEMA.md",
        "docs/README.md",
        "docs/ARCHITECTURE.md",
        "docs/architecture.md",
        "docs/ARCHITECTURE_OVERVIEW.md",
        "docs/DEVELOPMENT.md",
        "docs/AGENTS.md",
        "docs/CONTRIBUTING.md",
        "docs/DESIGN.md",
        "docs/design.md",
        "docs/DATABASE_SCHEMA.md",
    ];
    let Ok(base) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = Vec::<PathBuf>::new();
    for candidate in candidates {
        let Ok(real) = fs::canonicalize(base.join(candidate)) else {
            continue;
        };
        if !real.starts_with(&base) || !real.is_file() || seen.contains(&real) {
            continue;
        }
        seen.push(real);
        out.push(candidate.to_string());
    }
    out
}
fn read_project_doc(root: &str, name: &str) -> Result<String, String> {
    if !docs(root).iter().any(|p| p == name) {
        return Err(format!(
            "Document is not in the curated project document list: {name}"
        ));
    }
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let file = fs::canonicalize(root.join(name)).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) {
        return Err("Document path resolves outside the registered repository".into());
    }
    let metadata = fs::metadata(&file).map_err(|e| e.to_string())?;
    if metadata.len() > 64 * 1024 {
        return Err(format!(
            "Document exceeds the 64 KiB per-document MCP limit: {name}"
        ));
    }
    fs::read_to_string(file).map_err(|e| e.to_string())
}
fn screenshot_list(root: &str) -> Vec<Value> {
    let dirs = [
        "composeApp/build/evidence",
        "build/evidence",
        "screenshots",
        "docs/screenshots",
        "docs/evidence",
        "artifacts/screenshots",
    ];
    let mut out = Vec::new();
    for d in dirs {
        if let Ok(entries) = fs::read_dir(Path::new(root).join(d)) {
            for e in entries.flatten() {
                let p = e.path();
                let ext = p
                    .extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if p.is_file() && ["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) {
                    let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("image");
                    out.push(json!({"path":format!("{d}/{name}"),"title":name.trim_end_matches(&format!(".{ext}")).replace(['-','_']," ")}));
                }
            }
        }
    }
    out.sort_by_key(|v| v["path"].as_str().unwrap_or("").to_string());
    out
}
fn svg_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn diagram_svg(source: &str) -> Option<String> {
    let mut nodes: Vec<(String, String)> = Vec::new();
    let mut edges: Vec<(String, String, String)> = Vec::new();
    let mut add_node = |raw: &str| -> String {
        let t = raw.trim().trim_matches(';');
        let t = t.split('|').last().unwrap_or(t).trim();
        let id: String = t
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if id.is_empty() {
            return String::new();
        }
        let rest = &t[id.len()..];
        let label = rest
            .find('[')
            .and_then(|i| {
                rest[i + 1..]
                    .find(']')
                    .map(|j| rest[i + 1..i + 1 + j].to_string())
            })
            .unwrap_or_else(|| id.clone());
        if !nodes.iter().any(|(k, _)| k == &id) {
            nodes.push((id.clone(), label));
        }
        id
    };
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with("%%")
            || line.starts_with("flowchart")
            || line.starts_with("graph")
            || line == "erDiagram"
        {
            continue;
        }
        if let Some((l, r)) = line.split_once("-->") {
            let (target, edge_label) = if let Some(i) = r.find('|') {
                if let Some(j) = r[i + 1..].find('|') {
                    (r[i + j + 2..].trim(), r[i + 1..i + 1 + j].trim())
                } else {
                    (r.trim(), "")
                }
            } else {
                (r.trim(), "")
            };
            let a = add_node(l);
            let b = add_node(target);
            if !a.is_empty() && !b.is_empty() {
                edges.push((a, b, edge_label.into()));
            }
            continue;
        }
        if let Some((rel, caption)) = line.split_once(':') {
            let left = rel.split_whitespace().collect::<Vec<_>>();
            if left.len() >= 3 {
                let a = add_node(left[0]);
                let b = add_node(left[2]);
                edges.push((a, b, caption.trim().into()));
            }
            continue;
        }
        if let Some((l, r)) = line.split_once("--") {
            let left = l.split_whitespace().last().unwrap_or("");
            let right = r.split_whitespace().last().unwrap_or("");
            let a = add_node(left);
            let b = add_node(right);
            if !a.is_empty() && !b.is_empty() {
                edges.push((a, b, String::new()));
            }
        }
    }
    if nodes.is_empty() {
        return None;
    }
    let w = (nodes.len() as i32 * 220 + 40).max(260);
    let h = 220;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"Architecture diagram\"><defs><marker id=\"arrow\" markerWidth=\"10\" markerHeight=\"10\" refX=\"8\" refY=\"3\" orient=\"auto\"><path d=\"M0,0 L0,6 L9,3 z\" fill=\"#9c8cff\"/></marker></defs><rect width=\"100%\" height=\"100%\" rx=\"12\" fill=\"#12151a\"/>"
    );
    for (a, b, label) in &edges {
        let ai = nodes.iter().position(|n| n.0 == *a).unwrap_or(0);
        let bi = nodes.iter().position(|n| n.0 == *b).unwrap_or(0);
        let x1 = ai as i32 * 220 + 190;
        let x2 = bi as i32 * 220 + 50;
        svg.push_str(&format!("<path d=\"M{x1} 100 L{x2} 100\" stroke=\"#9c8cff\" stroke-width=\"2\" marker-end=\"url(#arrow)\"/>"));
        if !label.is_empty() {
            svg.push_str(&format!("<text x=\"{}\" y=\"84\" fill=\"#cbd2dc\" font-size=\"12\" text-anchor=\"middle\">{}</text>",(x1+x2)/2,svg_escape(label)));
        }
    }
    for (i, (id, label)) in nodes.iter().enumerate() {
        let x = i as i32 * 220 + 30;
        svg.push_str(&format!("<g><rect x=\"{x}\" y=\"72\" width=\"160\" height=\"56\" rx=\"10\" fill=\"#292d37\" stroke=\"#7b6ae0\"/><text x=\"{}\" y=\"{}\" fill=\"#f2f2f8\" font-family=\"sans-serif\" font-size=\"14\" text-anchor=\"middle\">{}</text></g>",x+80,if label.len()>22{94}else{105},svg_escape(&label.chars().take(38).collect::<String>())));
        let _ = id;
    }
    svg.push_str("</svg>");
    Some(svg)
}
fn render_diagrams(root: &str, doc_list: &[String], dir: &Path) -> Vec<Diagram> {
    let _ = fs::create_dir_all(dir);
    let mut out = Vec::new();
    let mut n = 0;
    for doc in doc_list {
        let Ok(content) = fs::read_to_string(Path::new(root).join(doc)) else {
            continue;
        };
        let mut mermaid = false;
        let mut block = String::new();
        let mut title = String::new();
        for line in content.lines() {
            if !mermaid && line.trim_start().starts_with('#') {
                title = line.trim_start_matches('#').trim().to_string();
            }
            if line.trim().starts_with("```") {
                if !mermaid && line.to_lowercase().contains("mermaid") {
                    mermaid = true;
                    block.clear();
                } else if mermaid {
                    n += 1;
                    let id = format!("diagram-{n}");
                    let src = dir.join(format!("{id}.mmd"));
                    let svg = dir.join(format!("{id}.svg"));
                    let _ = fs::write(&src, &block);
                    let rendered = diagram_svg(&block);
                    let ok = rendered
                        .as_ref()
                        .is_some_and(|v| fs::write(&svg, v).is_ok());
                    out.push(Diagram {
                        id,
                        title: if title.is_empty() {
                            format!("Diagram {n}")
                        } else {
                            title.clone()
                        },
                        doc: doc.clone(),
                        source: block.trim().into(),
                        svg: ok,
                    });
                    mermaid = false;
                }
                continue;
            }
            if mermaid {
                block.push_str(line);
                block.push('\n');
            }
        }
    }
    out
}

fn key_id(v: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(v.as_bytes()))[..12].to_string()
}
fn register_inner(a: &App, r: Register) -> Result<(Project, Session), String> {
    let root = fs::canonicalize(&r.project_root)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string();
    let (id, key, name) = repo_id(&root);
    let branch = git(&root, &["branch", "--show-current"]);
    let nonempty = |v: Option<String>| v.filter(|value| !value.trim().is_empty());
    let stable_identity=nonempty(r.chat_id.clone()).or_else(||nonempty(r.session_key.clone())).or_else(||nonempty(r.thread_id.clone())).ok_or_else(||"A stable chat_id, session_key, or thread_id is required so each chat has its own session.".to_string())?;
    if let Some(command) = &r.wake_command {
        if command.program.trim().is_empty()
            || command.program.len() > 512
            || command.args.len() > 64
            || command
                .args
                .iter()
                .any(|arg| arg.len() > 2048 || arg.contains('\0'))
        {
            return Err("Invalid wake command: provide a program up to 512 characters and at most 64 arguments of up to 2048 characters each.".into());
        }
    }
    let stable = stable_identity.clone();
    let sid = key_id(&stable);
    let doc_list = docs(&root);
    let diagram_dir = a.data.join("projects").join(&id).join("diagrams");
    let diagrams = render_diagrams(&root, &doc_list, &diagram_dir);
    let mut reg = registry(a);
    let p = reg.projects.iter_mut().find(|p| p.id == id);
    let pr = match p {
        Some(p) => p,
        None => {
            reg.projects.push(Project {
                id: id.clone(),
                key: key.clone(),
                name: name.clone(),
                root: root.clone(),
                sessions: vec![],
            });
            reg.projects.last_mut().unwrap()
        }
    };
    pr.key = key;
    pr.name = name.clone();
    pr.root = root.clone();
    let mut session = pr.sessions.iter_mut().find(|s| {
        s.id == sid
            || s.chat_id == stable
            || (!s.thread_id.is_empty()
                && r.thread_id
                    .as_ref()
                    .is_some_and(|thread_id| thread_id == &s.thread_id))
    });
    if session.is_none() {
        pr.sessions.push(Session {
            id: sid.clone(),
            chat_id: stable.clone(),
            label: r
                .label
                .clone()
                .unwrap_or_else(|| format!("{} · {}", name, branch)),
            root: root.clone(),
            branch: branch.clone(),
            head: String::new(),
            thread_id: r.thread_id.clone().unwrap_or_default(),
            mirror_chat: true,
            docs: vec![],
            diagrams: vec![],
            diagram_dir: String::new(),
            last_seen: String::new(),
            last_guidance_poll: None,
            guidance_reads: 0,
            next_poll_after_ms: DEFAULT_NEXT_POLL_AFTER_MS,
            poll_empty_streak: 0,
            wake_supported: None,
            wake_command: None,
            last_wake_attempt: None,
            last_wake_result: None,
            last_wake_fingerprint: None,
            wake_attempts: 0,
            last_notification_attempt: None,
            last_notification_sent: None,
            last_notification_error: None,
            last_notification_fingerprint: None,
        });
        session = pr.sessions.iter_mut().find(|s| s.id == sid);
    }
    let ss = session.unwrap();
    ss.chat_id = stable_identity;
    ss.label = r.label.unwrap_or_else(|| ss.label.clone());
    ss.root = root.clone();
    ss.branch = branch;
    ss.head = git(&root, &["rev-parse", "--short", "HEAD"]);
    if let Some(thread_id) = r.thread_id {
        ss.thread_id = thread_id;
    }
    ss.poll_empty_streak = 0;
    ss.next_poll_after_ms = DEFAULT_NEXT_POLL_AFTER_MS;
    // Codex has a known, read-only wake command that targets the exact UUID
    // thread. Prefer it over agent-supplied commands so a mistaken or stale
    // registration cannot broaden the wake sandbox or disable recovery.
    if let Some(command) = preferred_wake_command(&ss.thread_id, r.wake_command) {
        if ss.wake_command.as_ref() != Some(&command) {
            ss.last_wake_attempt = None;
            ss.last_wake_result = None;
            ss.last_wake_fingerprint = None;
            ss.wake_attempts = 0;
        }
        ss.wake_supported = Some(true);
        ss.wake_command = Some(command);
    } else if let Some(supported) = r.wake_supported {
        ss.wake_supported = Some(supported);
        if !supported {
            ss.wake_command = None;
        }
    }
    ss.next_poll_after_ms = if ss.wake_command.is_some() {
        0
    } else {
        DEFAULT_NEXT_POLL_AFTER_MS
    };
    ss.docs = doc_list;
    ss.diagrams = diagrams;
    ss.diagram_dir = diagram_dir.to_string_lossy().to_string();
    ss.last_seen = chrono::Utc::now().to_rfc3339();
    let out = ss.clone();
    let project = pr.clone();
    write_json(&a.data.join("registry.json"), &reg);
    Ok((project, out))
}
fn auth(_a: &App, _h: &HeaderMap) -> bool {
    true
}
fn trace_origin(a: &App, method: &str, path: &str) -> (String, String) {
    if a.mcp_listener {
        return (
            if a.edition == "experimental" {
                "Experimental MCP"
            } else {
                "Regular MCP"
            }
            .into(),
            "Chat → Companion".into(),
        );
    }
    let mut parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    if parts.first() == Some(&"experimental") {
        parts.remove(0);
    }
    let guidance_message = method == "POST"
        && parts.len() == 5
        && parts[0] == "api"
        && parts[1] == "project"
        && parts[3] == "guidance";
    if guidance_message || path.ends_with("/api/reconnect-all") {
        return ("Guidance UI".into(), "You → chat".into());
    }
    let mcp_probe = path == "/mcp"
        || path.starts_with("/mcp/")
        || path.ends_with("/experimental/mcp")
        || path.contains("/mcp/")
        || path.contains("oauth-authorization-server")
        || path.contains("oauth-protected-resource")
        || path.contains("openid-configuration");
    if mcp_probe {
        return ("MCP probe".into(), "MCP client → dashboard".into());
    }
    if path.ends_with("/ws") && path.contains("/guidance/") {
        return ("Browser WebSocket".into(), "Browser ↔ Companion".into());
    }
    ("Dashboard".into(), "Browser → Companion".into())
}
fn trace_chat_identity(a: &App, path: &str) -> Option<McpSocketIdentity> {
    let mut parts = path.trim_start_matches('/').split('/');
    if parts.clone().next() == Some("experimental") {
        parts.next();
    }
    let parts = parts.collect::<Vec<_>>();
    if parts.len() < 5 || parts[0] != "api" || parts[1] != "project" || parts[3] != "guidance" {
        return None;
    }
    let project = registry(a)
        .projects
        .into_iter()
        .find(|project| project.id == parts[2])?;
    let session = project
        .sessions
        .into_iter()
        .find(|session| session.id == parts[4] || session.chat_id == parts[4])?;
    Some(McpSocketIdentity {
        project_id: project.id,
        project_name: project.name,
        session_id: session.id,
        chat_id: session.chat_id,
        chat_label: session.label,
    })
}
fn completed_trace_from_request(
    request: RequestTrace,
    status: u16,
    finished_at: String,
    duration_ms: u128,
) -> CompletedRequestTrace {
    CompletedRequestTrace {
        id: request.id,
        method: request.method,
        path: request.path,
        status,
        started_at: request.started_at,
        finished_at,
        duration_ms,
        origin: request.origin,
        direction: request.direction,
        project_name: request.project_name,
        chat_label: request.chat_label,
        chat_id: request.chat_id,
        session_id: request.session_id,
        mcp_protocol_session_id: request.mcp_protocol_session_id,
        local_address: request.local_address,
        local_port: request.local_port,
        remote_address: request.remote_address,
        remote_port: request.remote_port,
    }
}
fn record_completed_trace(a: &App, trace: CompletedRequestTrace) {
    if let Ok(mut traces) = a.request_traces.lock() {
        traces.recent.push_back(trace);
        while traces.recent.len() > 200 {
            traces.recent.pop_front();
        }
    }
}
fn record_mcp_notification_trace(
    a: &App,
    binding: &McpBinding,
    message: &Message,
    status: u16,
    started_at: String,
    duration_ms: u128,
) {
    let (project_name, chat_id, chat_label) = registry(a)
        .projects
        .into_iter()
        .find(|project| project.id == binding.project_id)
        .and_then(|project| {
            project
                .sessions
                .into_iter()
                .find(|session| session.id == binding.session_id)
                .map(|session| (project.name, session.chat_id, session.label))
        })
        .unwrap_or_default();
    let socket = a.transport_sockets.lock().ok().and_then(|sockets| {
        sockets
            .values()
            .find(|socket| {
                socket.edition.as_deref() == Some(binding.edition.as_str())
                    && socket.project_id.as_deref() == Some(binding.project_id.as_str())
                    && socket.session_id.as_deref() == Some(binding.session_id.as_str())
            })
            .cloned()
    });
    record_completed_trace(
        a,
        CompletedRequestTrace {
            id: uuid::Uuid::new_v4().to_string(),
            method: "SEND".into(),
            path: format!(
                "notifications/message · project-companion.guidance_ready · {}",
                message.id
            ),
            status,
            started_at,
            finished_at: chrono::Utc::now().to_rfc3339(),
            duration_ms,
            origin: if binding.edition == "experimental" {
                "Experimental MCP".into()
            } else {
                "Regular MCP".into()
            },
            direction: "Companion → chat".into(),
            project_name: Some(project_name),
            chat_label: Some(chat_label),
            chat_id: Some(chat_id),
            session_id: Some(binding.session_id.clone()),
            mcp_protocol_session_id: socket
                .as_ref()
                .and_then(|socket| socket.mcp_protocol_session_id.clone()),
            local_address: socket.as_ref().map(|socket| socket.local_address.clone()),
            local_port: socket.as_ref().map(|socket| socket.local_port),
            remote_address: socket.as_ref().map(|socket| socket.remote_address.clone()),
            remote_port: socket.as_ref().map(|socket| socket.remote_port),
        },
    );
}
async fn trace_requests(
    State(a): State<App>,
    req: Request<axum::body::Body>,
    next: Next,
) -> axum::response::Response {
    let id = uuid::Uuid::new_v4().to_string();
    let started = Instant::now();
    let started_at = chrono::Utc::now().to_rfc3339();
    let method = req.method().to_string();
    let path = req.uri().path().to_string();
    let (origin, direction) = trace_origin(&a, &method, &path);
    let user_agent = req
        .headers()
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mcp_protocol_session_id = req
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let mut transport_socket_id = None;
    let mut identity = mcp_protocol_session_id
        .as_ref()
        .and_then(|protocol_session_id| {
            a.mcp_session_identities
                .lock()
                .ok()
                .and_then(|identities| identities.get(protocol_session_id).cloned())
        });
    if identity.is_none() && !a.mcp_listener {
        identity = trace_chat_identity(&a, &path);
    }
    let mut socket_snapshot = None;
    if let Some(ConnectInfo(PeerAddr(peer))) = req.extensions().get::<ConnectInfo<PeerAddr>>()
        && let Ok(mut sockets) = a.transport_sockets.lock()
        && let Some((id, socket)) = sockets.iter_mut().find(|(_, socket)| {
            socket.remote_address == peer.ip().to_string() && socket.remote_port == peer.port()
        })
    {
        let socket_kind = if a.mcp_listener {
            Some(if a.edition == "experimental" {
                "Experimental MCP"
            } else {
                "Regular MCP"
            })
        } else if path.ends_with("/ws") && path.contains("/guidance/") {
            Some("Remote browser WebSocket")
        } else {
            None
        };
        if let Some(kind) = socket_kind {
            socket.kind = Some(kind.to_string());
            socket.edition = Some(a.edition.clone());
        }
        if let Some(protocol_session_id) = &mcp_protocol_session_id {
            socket.mcp_protocol_session_id = Some(protocol_session_id.clone());
        }
        if user_agent.is_some() {
            socket.user_agent = user_agent.clone();
        }
        if let Some(identity) = &identity {
            set_transport_socket_identity(socket, identity);
        }
        if socket_kind.is_some() {
            transport_socket_id = Some(id.clone());
        }
        socket_snapshot = Some(socket.clone());
    }
    let trace = RequestTrace {
        id: id.clone(),
        method: method.clone(),
        path: path.clone(),
        started_at: started_at.clone(),
        origin,
        direction,
        project_name: identity.as_ref().map(|value| value.project_name.clone()),
        chat_label: identity.as_ref().map(|value| value.chat_label.clone()),
        chat_id: identity.as_ref().map(|value| value.chat_id.clone()),
        session_id: identity.as_ref().map(|value| value.session_id.clone()),
        mcp_protocol_session_id: mcp_protocol_session_id.clone(),
        local_address: socket_snapshot
            .as_ref()
            .map(|value| value.local_address.clone()),
        local_port: socket_snapshot.as_ref().map(|value| value.local_port),
        remote_address: socket_snapshot
            .as_ref()
            .map(|value| value.remote_address.clone()),
        remote_port: socket_snapshot.as_ref().map(|value| value.remote_port),
    };
    if let Ok(mut traces) = a.request_traces.lock() {
        traces.active.insert(id.clone(), trace.clone());
    }
    eprintln!("[http] start id={id} method={method} path={path}");
    let response = if let Some(socket_id) = transport_socket_id {
        let request = next.run(req);
        CURRENT_TRANSPORT_SOCKET_ID
            .scope(socket_id, async move {
                if let Some(protocol_session_id) = mcp_protocol_session_id {
                    CURRENT_MCP_PROTOCOL_SESSION_ID
                        .scope(protocol_session_id, request)
                        .await
                } else {
                    request.await
                }
            })
            .await
    } else {
        next.run(req).await
    };
    let status = response.status().as_u16();
    let finished_at = chrono::Utc::now().to_rfc3339();
    let duration_ms = started.elapsed().as_millis();
    if a.mcp_listener || trace.origin == "MCP probe" || trace.origin == "Guidance UI" {
        let response_mcp_session_id = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok());
        audit_mcp(
            &a,
            match trace.origin.as_str() {
                "MCP probe" => "mcp_probe_completed",
                "Guidance UI" => "guidance_ui_request_completed",
                _ => "http_request_completed",
            },
            json!({
                "requestId": id,
                "origin": trace.origin,
                "direction": trace.direction,
                "method": method,
                "path": path,
                "httpStatus": status,
                "durationMs": duration_ms,
                "localAddress": trace.local_address,
                "localPort": trace.local_port,
                "remoteAddress": trace.remote_address,
                "remotePort": trace.remote_port,
                "userAgent": user_agent,
                "mcpProtocolSessionId": response_mcp_session_id.or(trace.mcp_protocol_session_id.as_deref()),
                "projectName": trace.project_name,
                "chatLabel": trace.chat_label,
                "chatId": trace.chat_id,
                "sessionId": trace.session_id,
            }),
        );
    }
    if let Ok(mut traces) = a.request_traces.lock() {
        traces.active.remove(&id);
        traces.recent.push_back(completed_trace_from_request(
            trace,
            status,
            finished_at,
            duration_ms,
        ));
        while traces.recent.len() > 200 {
            traces.recent.pop_front();
        }
    }
    eprintln!(
        "[http] done id={id} method={method} path={path} status={status} duration_ms={duration_ms}"
    );
    response
}
fn sess<'a>(p: &'a Project, id: Option<&str>) -> Option<&'a Session> {
    p.sessions
        .iter()
        .find(|s| Some(s.id.as_str()) == id)
        .or_else(|| p.sessions.first())
}
async fn health(State(a): State<App>, h: HeaderMap) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    (
        StatusCode::OK,
        Json(
            json!({"ok":true,"companion":a.mcp_name,"edition":a.edition,"pid":std::process::id(),"port":a.port,"lan":a.lan}),
        ),
    )
}
fn mcp_connection(a: &App, pid: &str, sid: &str, last_poll: Option<&str>, interval: u64) -> Value {
    mcp_connection_for(a, &a.edition, pid, sid, last_poll, interval)
}
fn mcp_connection_for(
    a: &App,
    edition: &str,
    pid: &str,
    sid: &str,
    last_poll: Option<&str>,
    interval: u64,
) -> Value {
    let active = a.mcp_connections.lock().ok();
    if let Some(binding) = active.as_ref().and_then(|m| {
        m.values()
            .filter(|b| b.edition == edition && b.project_id == pid && b.session_id == sid)
            .max_by_key(|b| (b.connected, b.last_activity.clone()))
    }) {
        let live = mcp_binding_is_live(binding);
        json!({"status":if live{"connected"}else{"disconnected"},"connectedAt":binding.connected_at,"lastActivity":binding.last_activity,"lastGuidancePoll":binding.last_guidance_poll,"nextPollAt":binding.next_poll_at,"nextPollAfterMs":binding.next_poll_after_ms})
    } else {
        json!({"status":"disconnected","lastActivity":null,"lastGuidancePoll":last_poll,"nextPollAt":null,"nextPollAfterMs":interval})
    }
}
fn mcp_binding_is_live(binding: &McpBinding) -> bool {
    if !binding.connected {
        return false;
    }
    if let Some(next_poll_at) = &binding.next_poll_at {
        if let Ok(next) = chrono::DateTime::parse_from_rfc3339(next_poll_at) {
            let grace_ms = binding.next_poll_after_ms.max(30_000) as i64;
            return chrono::Utc::now()
                <= next.with_timezone(&chrono::Utc) + chrono::Duration::milliseconds(grace_ms);
        }
    }
    timestamp_age_seconds(&binding.last_activity) <= 60.0
}
fn timestamp_age_seconds(timestamp: &str) -> f64 {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .map(|then| {
            (chrono::Utc::now() - then.with_timezone(&chrono::Utc))
                .num_milliseconds()
                .max(0) as f64
                / 1000.0
        })
        .unwrap_or(0.0)
}
async fn server_stats(State(a): State<App>) -> impl IntoResponse {
    let mut chats = Vec::new();
    let mut registries = vec![(a.edition.clone(), registry(&a))];
    if let Some(other_data) = &a.other_data {
        let other_edition = if a.edition == "regular" {
            "experimental"
        } else {
            "regular"
        };
        registries.push((other_edition.to_string(), registry_at(other_data)));
    }
    for (edition, reg) in &registries {
        for project in &reg.projects {
            for session in &project.sessions {
                let connection = mcp_connection_for(
                    &a,
                    edition,
                    &project.id,
                    &session.id,
                    session.last_guidance_poll.as_deref(),
                    session.next_poll_after_ms,
                );
                chats.push(json!({
                    "edition": edition,
                    "projectId": project.id,
                    "projectName": project.name,
                    "sessionId": session.id,
                    "chatId": session.chat_id,
                    "label": session.label,
                    "root": session.root,
                    "status": connection["status"],
                    "connectedAt": connection["connectedAt"],
                    "lastActivity": connection["lastActivity"],
                    "lastGuidancePoll": connection["lastGuidancePoll"],
                    "nextPollAt": connection["nextPollAt"],
                    "nextPollAfterMs": connection["nextPollAfterMs"],
                    "wakeSupported": session.wake_supported,
                    "wakeResult": session.last_wake_result
                }));
            }
        }
    }
    let mut sockets = a
        .transport_sockets
        .lock()
        .map(|active| {
            active
                .values()
                .filter_map(|socket| {
                    let kind = socket.kind.as_deref()?;
                    let identity = chats.iter().find(|chat| {
                        chat["edition"] == socket.edition.as_deref().unwrap_or_default()
                            && chat["projectId"] == socket.project_id.as_deref().unwrap_or_default()
                            && chat["sessionId"] == socket.session_id.as_deref().unwrap_or_default()
                    });
                    Some(json!({
                        "id": socket.id,
                        "kind": kind,
                        "edition": socket.edition,
                        "projectId": socket.project_id.as_deref().or_else(|| identity.and_then(|chat| chat["projectId"].as_str())),
                        "projectName": socket.project_name.as_deref().or_else(|| identity.and_then(|chat| chat["projectName"].as_str())),
                        "sessionId": socket.session_id,
                        "chatId": socket.chat_id.as_deref().or_else(|| identity.and_then(|chat| chat["chatId"].as_str())),
                        "chatLabel": socket.chat_label.as_deref().or_else(|| identity.and_then(|chat| chat["label"].as_str())),
                        "mcpProtocolSessionId": socket.mcp_protocol_session_id,
                        "userAgent": socket.user_agent,
                        "localAddress": socket.local_address,
                        "localPort": socket.local_port,
                        "remoteAddress": socket.remote_address,
                        "remotePort": socket.remote_port,
                        "openedAt": socket.opened_at,
                        "openSeconds": timestamp_age_seconds(&socket.opened_at),
                        "lastTransferAt": socket.last_transfer_at,
                        "idleSeconds": timestamp_age_seconds(&socket.last_transfer_at),
                        "bytesReceived": socket.bytes_received,
                        "bytesSent": socket.bytes_sent
                    }))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    sockets.sort_by_key(|socket| match socket["kind"].as_str() {
        Some("Remote browser WebSocket") => 0,
        Some("Regular MCP") => 1,
        Some("Experimental MCP") => 2,
        _ => 3,
    });
    let (active_requests, recent_requests) = if let Ok(traces) = a.request_traces.lock() {
        let active = traces
            .active
            .values()
            .filter(|request| request.path != "/api/stats")
            .cloned()
            .collect::<Vec<_>>();
        let recent = traces.recent.iter().rev().cloned().collect::<Vec<_>>();
        (active, recent)
    } else {
        (Vec::new(), Vec::new())
    };
    let now = chrono::Utc::now();
    let started = chrono::DateTime::parse_from_rfc3339(&a.service_started_at)
        .map(|value| value.with_timezone(&chrono::Utc));
    let uptime_seconds = started
        .map(|value| (now - value).num_seconds().max(0))
        .unwrap_or(0);
    (
        StatusCode::OK,
        Json(json!({
            "service": {
                "pid": std::process::id(),
                "port": a.port,
                "lan": a.lan,
                "startedAt": a.service_started_at,
                "uptimeSeconds": uptime_seconds,
                "registeredChats": chats.len(),
                "connectedChats": chats.iter().filter(|chat| chat["status"] == "connected").count(),
                "openRegularMcpConnections": sockets.iter().filter(|socket| socket["kind"] == "Regular MCP").count(),
                "openExperimentalMcpConnections": sockets.iter().filter(|socket| socket["kind"] == "Experimental MCP").count(),
                "openWebSockets": sockets.iter().filter(|socket| socket["kind"] == "Remote browser WebSocket").count(),
                "activeHttpRequests": active_requests.len()
            },
            "chats": chats,
            "sockets": sockets,
            "activeRequests": active_requests,
            "recentRequests": recent_requests
        })),
    )
}
async fn mcp_chat_stats(
    State(a): State<App>,
    AxPath(pid): AxPath<String>,
    Query(query): Query<Q>,
) -> impl IntoResponse {
    let reg = registry(&a);
    let Some(project) = reg.projects.iter().find(|project| project.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let Some(session) = project
        .sessions
        .iter()
        .find(|session| Some(session.id.as_str()) == query.session.as_deref())
        .or_else(|| project.sessions.first())
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Session not registered"})),
        );
    };
    let connection = mcp_connection(
        &a,
        &project.id,
        &session.id,
        session.last_guidance_poll.as_deref(),
        session.next_poll_after_ms,
    );
    let guidance_path = a
        .data
        .join("projects")
        .join(&project.id)
        .join("sessions")
        .join(&session.id)
        .join("guidance.jsonl");
    let messages: Vec<Value> = fs::read_to_string(guidance_path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let acknowledged_messages: HashSet<String> = fs::read_to_string(
        a.data
            .join("projects")
            .join(&project.id)
            .join("sessions")
            .join(&session.id)
            .join("guidance-acks.jsonl"),
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|line| serde_json::from_str::<GuidanceAck>(line).ok())
    .map(|ack| ack.message_id)
    .collect();
    let message_counts = json!({
        "pending": pending_guidance(&a, &project.id, &session.id).len(),
        "handled": acknowledged_messages.len() + messages.iter().filter(|message| message["status"] == "handled").count(),
        "sent": messages.iter().filter(|message| message["status"] == "sent").count()
    });
    let connections = a
        .mcp_connections
        .lock()
        .ok()
        .map(|active| {
            active
                .iter()
                .filter(|(_, binding)| {
                    binding.connected
                        && binding.edition == a.edition
                        && binding.project_id == project.id
                        && binding.session_id == session.id
                })
                .map(|(id, binding)| {
                    json!({
                        "id": id,
                        "edition": binding.edition,
                        "openedAt": binding.connected_at,
                        "lastActivity": binding.last_activity,
                        "openSeconds": timestamp_age_seconds(&binding.connected_at)
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (
        StatusCode::OK,
        Json(json!({
            "projectId": project.id,
            "projectName": project.name,
            "sessionId": session.id,
            "chatId": session.chat_id,
            "label": session.label,
            "connection": connection,
            "guidanceReads": session.guidance_reads,
            "pollIntervalMs": session.next_poll_after_ms,
            "pollEmptyStreak": session.poll_empty_streak,
            "wakeSupported": session.wake_supported,
            "wakeCommand": session.wake_command.as_ref().map(|command| &command.program),
            "lastWakeAttempt": session.last_wake_attempt,
            "lastWakeResult": session.last_wake_result,
            "wakeAttempts": session.wake_attempts,
            "lastNotificationAttempt": session.last_notification_attempt,
            "lastNotificationSent": session.last_notification_sent,
            "lastNotificationError": session.last_notification_error,
            "messages": message_counts,
            "openMcpConnections": connections
        })),
    )
}
fn registry_view(a: &App) -> Value {
    let mut value = serde_json::to_value(registry(a)).unwrap_or_else(|_| json!({"projects":[]}));
    if let Some(projects) = value["projects"].as_array_mut() {
        for project in projects {
            let pid = project["id"].as_str().unwrap_or("").to_string();
            if let Some(sessions) = project["sessions"].as_array_mut() {
                for session in sessions {
                    let sid = session["id"].as_str().unwrap_or("").to_string();
                    let last = session["last_guidance_poll"].as_str();
                    let interval = session["next_poll_after_ms"]
                        .as_u64()
                        .unwrap_or(DEFAULT_NEXT_POLL_AFTER_MS);
                    session["mcpConnection"] = mcp_connection(a, &pid, &sid, last, interval);
                }
            }
        }
    }
    value["serviceStartedAt"] = json!(a.service_started_at);
    value
}
async fn projects(State(a): State<App>, h: HeaderMap) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    (StatusCode::OK, Json(registry_view(&a)))
}
async fn register(
    State(a): State<App>,
    h: HeaderMap,
    Json(r): Json<Register>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let _g = a.registry_lock.lock().await;
    match register_inner(&a, r) {
        Ok((p, s)) => (StatusCode::OK, Json(json!({"project":p,"session":s}))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error":e}))),
    }
}
async fn info(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    q: Query<Q>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let reg = registry(&a);
    let Some(p) = reg.projects.iter().find(|p| p.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let Some(s) = sess(p, q.session.as_deref()) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Session not registered"})),
        );
    };
    let sessions: Vec<Value> = p
        .sessions
        .iter()
        .map(|session| {
            let mut v = serde_json::to_value(session).unwrap_or_else(|_| json!({}));
            v["mcpConnection"] = mcp_connection(
                &a,
                &p.id,
                &session.id,
                session.last_guidance_poll.as_deref(),
                session.next_poll_after_ms,
            );
            v
        })
        .collect();
    let document_list = docs(&s.root);
    let diagram_dir = if s.diagram_dir.is_empty() {
        a.data.join("projects").join(&p.id).join("diagrams")
    } else {
        PathBuf::from(&s.diagram_dir)
    };
    let diagrams = render_diagrams(&s.root, &document_list, &diagram_dir);
    (
        StatusCode::OK,
        Json(
            json!({"id":p.id,"name":p.name,"sessions":sessions,"sessionId":s.id,"chatId":s.chat_id,"docs":document_list,"diagrams":diagrams,"diagramDir":diagram_dir,"screenshots":screenshot_list(&s.root),"repositoryRoot":s.root,"branch":s.branch,"head":s.head,"threadAvailable":!s.thread_id.is_empty(),"chatMirrorEnabled":s.mirror_chat,"agentUpdatesEnabled":s.mirror_chat,"serviceStartedAt":a.service_started_at,"mcpConnection":mcp_connection(&a,&p.id,&s.id,s.last_guidance_poll.as_deref(),s.next_poll_after_ms),"ledgerPath":dirs::home_dir().unwrap().join(".codex/project_todo").join(&p.key).join("todo.md")}),
        ),
    )
}
#[derive(Deserialize)]
struct No {}
fn find_thread_log(root: &Path, thread_id: &str) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let entries = fs::read_dir(root).ok()?;
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ty = entry.file_type().ok()?;
        if ty.is_dir() {
            dirs.push(path)
        } else if ty.is_file() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(&format!("-{thread_id}.jsonl")) {
                return Some(path);
            }
        }
    }
    dirs.sort();
    dirs.into_iter()
        .rev()
        .find_map(|dir| find_thread_log(&dir, thread_id))
}
fn thread_messages(thread_id: &str) -> Option<Vec<Value>> {
    let codex_home = std::env::var("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| dirs::home_dir().unwrap().join(".codex"));
    let path = find_thread_log(&codex_home.join("sessions"), thread_id)?;
    let raw = fs::read_to_string(path).ok()?;
    let mut out: Vec<Value> = Vec::new();
    for line in raw.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if record["type"] != "response_item" {
            continue;
        }
        let p = &record["payload"];
        if p["type"] != "message" {
            continue;
        }
        let role = p["role"].as_str().unwrap_or("");
        if role != "user" {
            continue;
        }
        let Some(content) = p["content"].as_array() else {
            continue;
        };
        let mut text = content
            .iter()
            .filter(|c| {
                matches!(
                    c["type"].as_str(),
                    Some("input_text" | "output_text" | "text")
                )
            })
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string();
        if role == "user" && text.starts_with("# AGENTS.md instructions") {
            continue;
        }
        if role == "user" && text.starts_with("<send_user_message_question_reply>") {
            let payload = text
                .trim_start_matches("<send_user_message_question_reply>")
                .trim_end_matches("</send_user_message_question_reply>")
                .trim();
            if let Ok(v) = serde_json::from_str::<Value>(payload) {
                if let Some(reply) = v.as_array().and_then(|a| a.first()) {
                    let q = reply["question"].as_str().unwrap_or("Question");
                    let a = reply["answer"].as_str().unwrap_or("");
                    text = format!("{q}\nAnswer: {a}");
                }
            }
        }
        if text.is_empty() {
            continue;
        }
        if text.len() > 12000 {
            text.truncate(12000);
            text.push_str("\n…[truncated]");
        }
        let metadata = &p["internal_chat_message_metadata_passthrough"];
        let created = metadata["create_time"]
            .as_f64()
            .and_then(|t| {
                chrono::DateTime::<chrono::Utc>::from_timestamp(
                    t as i64,
                    (t.fract() * 1_000_000_000.0) as u32,
                )
                .map(|dt| dt.to_rfc3339())
            })
            .unwrap_or_default();
        let item = json!({"id":p["id"].as_str().unwrap_or("").to_string(),"category":"user-chat","text":text,"status":"logged","createdAt":created});
        out.push(item)
    }
    Some(out)
}
async fn guidance(
    State(a): State<App>,
    h: HeaderMap,
    AxPath((pid, sid)): AxPath<(String, String)>,
    body: Option<Json<Guid>>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let file = a
        .data
        .join("projects")
        .join(&pid)
        .join("sessions")
        .join(&sid)
        .join("guidance.jsonl");
    if let Some(Json(b)) = body {
        let text_bytes = b.text.len();
        let m = Message {
            id: uuid::Uuid::new_v4().to_string(),
            category: b.category.unwrap_or("guidance".into()),
            text: b.text,
            status: b.status.unwrap_or("new".into()),
            annotation: b.annotation,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        match append_guidance(&a, &pid, &sid, &m) {
            Ok(()) => {
                audit_mcp(
                    &a,
                    "guidance_queued_from_dashboard",
                    json!({
                        "projectId": pid,
                        "sessionId": sid,
                        "messageId": m.id,
                        "category": m.category,
                        "createdAt": m.created_at,
                        "textBytes": text_bytes,
                        "annotationPresent": m.annotation.is_some(),
                    }),
                );
                reset_poll_schedule(&a, &pid, &sid).await;
                let delivery = deliver_guidance_notification(&a, &pid, &sid, &m).await;
                audit_mcp(
                    &a,
                    "guidance_delivery_result",
                    json!({
                        "projectId": pid,
                        "sessionId": sid,
                        "messageId": m.id,
                        "delivery": delivery,
                    }),
                );
                (
                    StatusCode::CREATED,
                    Json(json!({"message":m,"delivery":delivery})),
                )
            }
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":e.to_string()})),
            ),
        }
    } else {
        let ack_file = a
            .data
            .join("projects")
            .join(&pid)
            .join("sessions")
            .join(&sid)
            .join("guidance-acks.jsonl");
        let acknowledged: HashSet<String> = fs::read_to_string(ack_file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<GuidanceAck>(line).ok())
            .map(|ack| ack.message_id)
            .collect();
        let mut items: Vec<Value> = fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        for item in &mut items {
            if item["id"]
                .as_str()
                .is_some_and(|id| acknowledged.contains(id))
            {
                item["status"] = json!("handled");
            }
        }
        let session = registry(&a)
            .projects
            .into_iter()
            .find(|p| p.id == pid)
            .and_then(|p| p.sessions.into_iter().find(|s| s.id == sid));
        if let Some(session) = session {
            if !session.thread_id.is_empty() {
                if let Some(mut transcript) = thread_messages(&session.thread_id) {
                    items.append(&mut transcript);
                }
            }
        }
        items.sort_by_key(|m| {
            m["createdAt"]
                .as_str()
                .or(m["created_at"].as_str())
                .unwrap_or("")
                .to_string()
        });
        (StatusCode::OK, Json(json!({"items":items})))
    }
}
async fn wake_agent(
    State(a): State<App>,
    h: HeaderMap,
    AxPath((pid, sid)): AxPath<(String, String)>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    match invoke_wake_command(&a, &pid, &sid).await {
        Ok(result) => (StatusCode::OK, Json(result)),
        Err(error) => {
            let status = if error.contains("did not register a wake command") {
                StatusCode::CONFLICT
            } else {
                StatusCode::NOT_FOUND
            };
            (status, Json(json!({"error":error})))
        }
    }
}
async fn reconnect_all(State(a): State<App>, h: HeaderMap) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let targets: Vec<(
        String,
        String,
        String,
        String,
        Option<WakeCommand>,
        Option<bool>,
    )> = registry(&a)
        .projects
        .into_iter()
        .flat_map(|project| {
            let project_id = project.id.clone();
            let project_name = project.name.clone();
            let app = &a;
            project.sessions.into_iter().filter_map(move |session| {
                mcp_chat_is_registered(app, &session.chat_id, &session.root).then(|| {
                    (
                        project_id.clone(),
                        project_name.clone(),
                        session.id,
                        session.label,
                        session.wake_command,
                        session.wake_supported,
                    )
                })
            })
        })
        .collect();
    let mut results: Vec<Value> = Vec::with_capacity(targets.len());
    let mut wake_jobs = tokio::task::JoinSet::new();
    let notice = "Reconnect requested from Project Companion. Reconnect to the configured /mcp endpoint, initialize a fresh session if needed, register_context with this chat's existing stable chat_id and repository root, then read_guidance. After receiving any returned messages, call read_guidance again with their IDs in acknowledged_message_ids.";
    for (pid, project_name, sid, label, wake_command, wake_supported) in targets {
        let message = Message {
            id: uuid::Uuid::new_v4().to_string(),
            category: "reconnect".into(),
            text: notice.into(),
            status: "new".into(),
            annotation: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        if let Err(error) = append_guidance(&a, &pid, &sid, &message) {
            results.push(json!({
                "projectId":pid,"projectName":project_name,"sessionId":sid,"label":label,
                "status":"queue_failed","error":error.to_string()
            }));
            continue;
        }
        reset_poll_schedule(&a, &pid, &sid).await;
        let notification_sent = notify_guidance_peers(&a, &pid, &sid, &message).await > 0;
        if wake_command.is_some() && !notification_sent {
            let app = a.clone();
            let job_pid = pid.clone();
            let job_sid = sid.clone();
            wake_jobs.spawn(async move {
                let outcome = invoke_wake_command(&app, &job_pid, &job_sid).await;
                (job_pid, job_sid, outcome)
            });
            results.push(json!({
                "projectId":pid,"projectName":project_name,"sessionId":sid,"label":label,
                "messageId":message.id,"status":"wake_pending"
            }));
        } else if notification_sent && wake_command.is_some() {
            results.push(json!({
                "projectId":pid,"projectName":project_name,"sessionId":sid,"label":label,
                "messageId":message.id,"status":"event_sent_wake_fallback_pending"
            }));
        } else {
            let status = if wake_supported == Some(false) {
                "queued_host_wake_unsupported"
            } else {
                "queued_no_wake_command"
            };
            results.push(json!({
                "projectId":pid,"projectName":project_name,"sessionId":sid,"label":label,
                "messageId":message.id,"status":status
            }));
        }
    }
    while let Some(joined) = wake_jobs.join_next().await {
        if let Ok((pid, sid, outcome)) = joined {
            if let Some(result) = results
                .iter_mut()
                .find(|r| r["projectId"] == pid && r["sessionId"] == sid)
            {
                match outcome {
                    Ok(value) => {
                        result["wakeResult"] = value;
                        result["status"] = json!("wake_attempted");
                    }
                    Err(error) => {
                        result["wakeError"] = json!(error);
                        result["status"] = json!("queued_wake_failed");
                    }
                }
            }
        }
    }
    let requested = results.len();
    let wake_started = results
        .iter()
        .filter(|r| r["wakeResult"]["started"] == true)
        .count();
    let wake_already_running = results
        .iter()
        .filter(|r| r["wakeResult"]["status"] == "already-running")
        .count();
    let wake_failed = results
        .iter()
        .filter(|r| r["status"] == "queued_wake_failed")
        .count();
    let queued_without_wake = results
        .iter()
        .filter(|r| {
            matches!(
                r["status"].as_str(),
                Some("queued_host_wake_unsupported" | "queued_no_wake_command")
            )
        })
        .count();
    (
        StatusCode::OK,
        Json(
            json!({"requested":requested,"wakeStarted":wake_started,"wakeAlreadyRunning":wake_already_running,"wakeFailed":wake_failed,"queuedWithoutWake":queued_without_wake,"results":results}),
        ),
    )
}
async fn guidance_socket(
    State(a): State<App>,
    AxPath((pid, sid)): AxPath<(String, String)>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> impl IntoResponse {
    let exists = registry(&a)
        .projects
        .iter()
        .any(|p| p.id == pid && p.sessions.iter().any(|s| s.id == sid));
    if !exists {
        return (StatusCode::NOT_FOUND, "Project session not registered").into_response();
    }
    let sockets = a.browser_sockets.clone();
    let socket_id = uuid::Uuid::new_v4().to_string();
    let opened_at = chrono::Utc::now().to_rfc3339();
    let socket_info = LiveSocket {
        id: socket_id.clone(),
        kind: "Dashboard WebSocket".into(),
        edition: a.edition.clone(),
        project_id: pid.clone(),
        session_id: sid.clone(),
        opened_at: opened_at.clone(),
        last_activity: opened_at,
    };
    ws.on_upgrade(move |mut socket| async move {
        if let Ok(mut active) = sockets.lock() {
            active.insert(socket_id.clone(), socket_info);
        }
        let mut events = a.guidance_events.subscribe();
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(event) if event.project_id == pid && event.session_id == sid => {
                        let payload = json!({"type":"guidance-updated","messageId":event.message_id});
                        if socket.send(axum::extract::ws::Message::Text(payload.to_string().into())).await.is_err() { break; }
                        touch_browser_socket(&sockets, &socket_id);
                    },
                    Ok(_) => {},
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let payload = json!({"type":"guidance-resync"});
                        if socket.send(axum::extract::ws::Message::Text(payload.to_string().into())).await.is_err() { break; }
                        touch_browser_socket(&sockets, &socket_id);
                    },
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                incoming = socket.recv() => match incoming {
                    Some(Ok(axum::extract::ws::Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(axum::extract::ws::Message::Ping(data))) => {
                        touch_browser_socket(&sockets, &socket_id);
                        if socket.send(axum::extract::ws::Message::Pong(data)).await.is_err() { break; }
                    },
                    Some(Ok(_)) => touch_browser_socket(&sockets, &socket_id),
                }
            }
        }
        if let Ok(mut active) = sockets.lock() {
            active.remove(&socket_id);
        }
    })
}
fn touch_browser_socket(
    sockets: &Arc<std::sync::Mutex<HashMap<String, LiveSocket>>>,
    socket_id: &str,
) {
    if let Ok(mut active) = sockets.lock() {
        if let Some(socket) = active.get_mut(socket_id) {
            socket.last_activity = chrono::Utc::now().to_rfc3339();
        }
    }
}
async fn set_mirror(
    State(a): State<App>,
    h: HeaderMap,
    AxPath((pid, sid)): AxPath<(String, String)>,
    Json(setting): Json<MirrorSetting>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let _guard = a.registry_lock.lock().await;
    let mut reg = registry(&a);
    let Some(project) = reg.projects.iter_mut().find(|p| p.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let Some(session) = project.sessions.iter_mut().find(|s| s.id == sid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Session not registered"})),
        );
    };
    session.mirror_chat = setting.enabled;
    let enabled = session.mirror_chat;
    write_json(&a.data.join("registry.json"), &reg);
    (
        StatusCode::OK,
        Json(json!({"enabled":enabled,"agentUpdatesEnabled":enabled})),
    )
}
async fn todo(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let path = dirs::home_dir()
        .unwrap()
        .join(".codex/project_todo")
        .join(&p.key)
        .join("todo.md");
    let content = fs::read_to_string(&path).unwrap_or_default();
    (
        StatusCode::OK,
        Json(json!({"path":path,"markdown":content})),
    )
}
async fn todo_add(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    Json(item): Json<NewTodo>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let title = item.title.trim().replace('\n', " ");
    let detail = item
        .description
        .unwrap_or_default()
        .trim()
        .replace('\n', " ");
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"A TODO title is required"})),
        );
    }
    if title.len() > 200 || detail.len() > 4000 {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error":"Title or description is too long"})),
        );
    }
    let priority = item.priority.unwrap_or_else(|| "P2".into());
    if !["P0", "P1", "P2", "P3"].contains(&priority.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"Priority must be P0, P1, P2, or P3"})),
        );
    }
    let _guard = a.registry_lock.lock().await;
    let path = dirs::home_dir()
        .unwrap()
        .join(".codex/project_todo")
        .join(&p.key)
        .join("todo.md");
    let _ = fs::create_dir_all(path.parent().unwrap());
    let mut md = fs::read_to_string(&path)
        .unwrap_or_else(|_| "# Project request ledger\n\n## Active\n\n## Done evidence\n".into());
    let line = format!(
        "- **{}** — Status: `queued`; Priority: `{}`{}\n",
        title,
        priority,
        if detail.is_empty() {
            String::new()
        } else {
            format!("; Notes: {}", detail)
        }
    );
    if let Some(idx) = md.find("## Done evidence") {
        md.insert_str(idx, &format!("{line}\n"));
    } else {
        if !md.contains("## Active") {
            md.push_str("\n## Active\n\n");
        }
        md.push_str(&format!("{line}\n"));
    }
    let tmp = path.with_extension("md.tmp");
    if let Err(e) = fs::write(&tmp, &md).and_then(|_| fs::rename(tmp, &path)) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":e.to_string()})),
        );
    }
    (
        StatusCode::CREATED,
        Json(json!({"title":title,"priority":priority,"path":path})),
    )
}
async fn todo_priority(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    Json(input): Json<SetPriority>,
) -> impl IntoResponse {
    if !auth(&a, &h) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Access token required"})),
        );
    }
    if !["P0", "P1", "P2", "P3"].contains(&input.priority.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"Priority must be P0, P1, P2, or P3"})),
        );
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project not registered"})),
        );
    };
    let _guard = a.registry_lock.lock().await;
    let path = dirs::home_dir()
        .unwrap()
        .join(".codex/project_todo")
        .join(&p.key)
        .join("todo.md");
    let Ok(md) = fs::read_to_string(&path) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"Project TODO ledger not found"})),
        );
    };
    let mut found = false;
    let lines: Vec<String> = md
        .lines()
        .map(|line| {
            let prefix = format!("- **{}**", input.title);
            if !found && line.starts_with(&prefix) {
                found = true;
                if let Some(i) = line.find("Priority:") {
                    let rest = &line[i + "Priority:".len()..];
                    let value = rest.trim_start().trim_start_matches('`');
                    let tail = value.find('`').map(|n| &value[n + 1..]).unwrap_or("");
                    format!("{}Priority: `{}`{}", &line[..i], input.priority, tail)
                } else {
                    format!("{}; Priority: `{}`", line, input.priority)
                }
            } else {
                line.to_string()
            }
        })
        .collect();
    if !found {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"TODO item not found"})),
        );
    }
    let tmp = path.with_extension("md.tmp");
    if let Err(e) = fs::write(&tmp, format!("{}\n", lines.join("\n")).as_bytes())
        .and_then(|_| fs::rename(tmp, &path))
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":e.to_string()})),
        );
    }
    (
        StatusCode::OK,
        Json(json!({"title":input.title,"priority":input.priority})),
    )
}
async fn doc(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    q: Query<Q>,
) -> axum::response::Response {
    if !auth(&a, &h) {
        return (StatusCode::UNAUTHORIZED, "Access token required").into_response();
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (StatusCode::NOT_FOUND, "Project not registered").into_response();
    };
    let Some(s) = sess(&p, q.session.as_deref()) else {
        return (StatusCode::NOT_FOUND, "Session not registered").into_response();
    };
    let Some(name) = q.name.as_ref() else {
        return (StatusCode::BAD_REQUEST, "Document name required").into_response();
    };
    if !docs(&s.root).contains(&name) {
        return (StatusCode::NOT_FOUND, "Document unavailable").into_response();
    }
    let content = fs::read_to_string(Path::new(&s.root).join(name)).unwrap_or_default();
    axum::http::Response::builder()
        .status(StatusCode::OK)
        .header(
            axum::http::header::CONTENT_TYPE,
            "text/markdown; charset=utf-8",
        )
        .body(axum::body::Body::from(content))
        .unwrap()
}
async fn diagram(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    q: Query<Q>,
) -> axum::response::Response {
    if !auth(&a, &h) {
        return (StatusCode::UNAUTHORIZED, "Access token required").into_response();
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (StatusCode::NOT_FOUND, "Project not registered").into_response();
    };
    let Some(s) = sess(&p, q.session.as_deref()) else {
        return (StatusCode::NOT_FOUND, "Session not registered").into_response();
    };
    let Some(id) = q.id.as_ref() else {
        return (StatusCode::BAD_REQUEST, "Diagram ID required").into_response();
    };
    let document_list = docs(&s.root);
    let diagram_dir = if s.diagram_dir.is_empty() {
        a.data.join("projects").join(&p.id).join("diagrams")
    } else {
        PathBuf::from(&s.diagram_dir)
    };
    let diagrams = render_diagrams(&s.root, &document_list, &diagram_dir);
    let Some(d) = diagrams.iter().find(|d| d.id == *id) else {
        return (StatusCode::NOT_FOUND, "Diagram unavailable").into_response();
    };
    if !d.svg {
        return Json(json!({"source":d.source})).into_response();
    }
    let file = diagram_dir.join(format!("{}.svg", d.id));
    match fs::read(file) {
        Ok(bytes) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "image/svg+xml")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "SVG unavailable").into_response(),
    }
}
async fn screenshot(
    State(a): State<App>,
    h: HeaderMap,
    AxPath(pid): AxPath<String>,
    q: Query<Q>,
) -> axum::response::Response {
    if !auth(&a, &h) {
        return (StatusCode::UNAUTHORIZED, "Access token required").into_response();
    }
    let Some(p) = registry(&a).projects.into_iter().find(|p| p.id == pid) else {
        return (StatusCode::NOT_FOUND, "Project not registered").into_response();
    };
    let Some(s) = sess(&p, q.session.as_deref()) else {
        return (StatusCode::NOT_FOUND, "Session not registered").into_response();
    };
    let Some(rel) = q.path.as_ref() else {
        return (StatusCode::BAD_REQUEST, "Screenshot path required").into_response();
    };
    let allowed = [
        "composeApp/build/evidence/",
        "build/evidence/",
        "screenshots/",
        "docs/screenshots/",
        "docs/evidence/",
        "artifacts/screenshots/",
    ];
    if !allowed.iter().any(|d| rel.starts_with(d))
        || rel.split('/').any(|x| x == ".." || x.is_empty())
    {
        return (StatusCode::FORBIDDEN, "Screenshot path not allowed").into_response();
    }
    let Ok(root) = fs::canonicalize(&s.root) else {
        return (StatusCode::NOT_FOUND, "Project root unavailable").into_response();
    };
    let Ok(file) = fs::canonicalize(root.join(rel)) else {
        return (StatusCode::NOT_FOUND, "Screenshot unavailable").into_response();
    };
    if !file.starts_with(&root) {
        return (StatusCode::FORBIDDEN, "Screenshot path not allowed").into_response();
    }
    let mime = match file
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    };
    match fs::read(file) {
        Ok(bytes) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, mime)],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Screenshot unavailable").into_response(),
    }
}
async fn notify_connected_clients_of_shutdown(a: &App) {
    let targets =
        if let (Ok(connections), Ok(peers)) = (a.mcp_connections.lock(), a.mcp_peers.lock()) {
            peers
                .iter()
                .map(|(id, peer)| (id.clone(), connections.get(id).cloned(), peer.clone()))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
    let notice = "Project Companion is shutting down for a restart. Reconnect to the same /mcp endpoint when available, initialize a fresh MCP session, register_context with your existing stable chat_id and repository root, then read_guidance. After receiving pending messages, call read_guidance again with their IDs in acknowledged_message_ids.";
    for (connection_id, binding, peer) in targets {
        #[allow(deprecated)]
        let notification =
            ServerNotification::LoggingMessageNotification(LoggingMessageNotification::new(
                LoggingMessageNotificationParam::new(LoggingLevel::Warning, json!(notice))
                    .with_logger("project-companion"),
            ));
        let started = Instant::now();
        let (outcome, error) = match tokio::time::timeout(
            std::time::Duration::from_millis(750),
            peer.send_notification(notification),
        )
        .await
        {
            Ok(Ok(())) => ("sent", None),
            Ok(Err(error)) => ("send_failed", Some(format!("{error:?}"))),
            Err(_) => (
                "timed_out",
                Some("notification send exceeded 750 ms".into()),
            ),
        };
        audit_mcp(
            a,
            "restart_notice_delivery",
            json!({
                "connectionId": connection_id,
                "projectId": binding.as_ref().map(|value| value.project_id.as_str()),
                "sessionId": binding.as_ref().map(|value| value.session_id.as_str()),
                "outcome": outcome,
                "durationMs": started.elapsed().as_millis(),
                "error": error,
            }),
        );
        eprintln!("Graceful-restart notice outcome: {outcome}.");
    }
}
async fn shutdown(State(a): State<App>, h: HeaderMap) -> impl IntoResponse {
    if !auth(&a, &h) {
        return StatusCode::UNAUTHORIZED;
    }
    notify_connected_clients_of_shutdown(&a).await;
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        std::process::exit(0);
    });
    StatusCode::OK
}
async fn shutdown_signal(a: App, experimental: Option<App>) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {_ = tokio::signal::ctrl_c()=>{},_ = terminate.recv()=>{}}
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    notify_connected_clients_of_shutdown(&a).await;
    if let Some(experimental) = experimental {
        notify_connected_clients_of_shutdown(&experimental).await;
    }
}
async fn static_file(
    State(a): State<App>,
    AxPath(name): AxPath<String>,
) -> axum::response::Response {
    let file = if name.is_empty() { "index.html" } else { &name };
    if !["index.html", "style.css", "app.js"].contains(&file) {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let body = fs::read(a.assets.join(file)).unwrap_or_default();
    let mime = if file.ends_with(".html") {
        "text/html"
    } else if file.ends_with(".css") {
        "text/css"
    } else {
        "text/javascript"
    };
    axum::http::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, mime)
        .header(axum::http::header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(body))
        .unwrap()
}
async fn index_file(State(a): State<App>) -> axum::response::Response {
    let body = fs::read(a.assets.join("index.html")).unwrap_or_default();
    axum::http::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "text/html")
        .header(axum::http::header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(body))
        .unwrap()
}
async fn mcp_recovery(
    State(a): State<App>,
    req: Request<axum::body::Body>,
    next: Next,
) -> axum::response::Response {
    if let Some(session_id) = req
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
    {
        let active = a
            .mcp_session_manager
            .sessions
            .read()
            .await
            .keys()
            .any(|id| id.as_ref() == session_id);
        if !active {
            match a.mcp_session_store.load(session_id).await {
                Ok(Some(_)) => {}
                Ok(None) => {
                    return (StatusCode::GONE,Json(json!({"error":format!("This Project Companion MCP session is unknown or was explicitly closed. Reconnect to the configured {} endpoint, initialize a fresh MCP session, call register_context again with the same project_root and stable chat_id/session_key/thread_id, then call read_guidance. After receiving pending messages, call read_guidance again with their IDs in acknowledged_message_ids. The registered project and saved inbox were preserved.",a.mcp_path)}))).into_response();
                }
                Err(error) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({"error":format!("Could not check MCP session recovery state: {error}")})),
                    )
                        .into_response();
                }
            }
        }
    }
    next.run(req).await
}
#[derive(Clone)]
struct McpCtx {
    app: App,
    connection_id: String,
    transport_socket_id: Option<String>,
    authorized_chat: Arc<std::sync::Mutex<Option<AuthorizedMcpChat>>>,
    _lease: Arc<McpLease>,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct RegArgs {
    project_root: String,
    /// Stable ID for this specific chat. Use the host's native chat ID, or generate one UUID once and reuse it on reconnect.
    chat_id: Option<String>,
    /// Backward-compatible stable per-chat ID. Do not reuse it across chats.
    session_key: Option<String>,
    /// Native Codex thread ID, when available.
    thread_id: Option<String>,
    label: Option<String>,
    /// Whether this host can be externally awakened. Report false when unsupported.
    wake_supported: Option<bool>,
    /// Optional host-specific wake command as an executable and argv array; no shell parsing is performed. Supported placeholders: {project_id}, {session_id}, {chat_id}, {project_root}, {mcp_endpoint}.
    wake_command: Option<WakeCommand>,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct CtxArgs {
    project_id: String,
    session_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct ReadGuidanceArgs {
    project_id: String,
    session_id: String,
    #[serde(default)]
    acknowledged_message_ids: Vec<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct DocumentSelectionArgs {
    project_id: String,
    session_id: String,
    paths: Vec<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct ScreenshotArgs {
    project_id: String,
    session_id: String,
    path: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct SendArgs {
    project_id: String,
    session_id: String,
    text: String,
    category: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
struct ResultArgs {
    project_id: String,
    session_id: String,
    text: String,
}
#[tool_router]
impl McpCtx {
    fn audit_tool(
        &self,
        tool_name: &str,
        project_id: Option<&str>,
        session_id: Option<&str>,
    ) -> McpToolAuditGuard {
        let authorized = self
            .authorized_chat
            .lock()
            .ok()
            .and_then(|authorized| authorized.clone());
        let socket_id = CURRENT_TRANSPORT_SOCKET_ID
            .try_with(Clone::clone)
            .ok()
            .or_else(|| self.transport_socket_id.clone());
        let socket = socket_id.as_ref().and_then(|id| {
            self.app
                .transport_sockets
                .lock()
                .ok()
                .and_then(|sockets| sockets.get(id).cloned())
        });
        audit_mcp(
            &self.app,
            "tool_call",
            json!({
                "rpcMethod": "tools/call",
                "toolName": tool_name,
                "connectionId": self.connection_id,
                "transportSocketId": socket_id,
                "mcpProtocolSessionId": CURRENT_MCP_PROTOCOL_SESSION_ID.try_with(Clone::clone).ok(),
                "projectId": project_id.or(authorized.as_ref().map(|value| value.project_id.as_str())),
                "sessionId": session_id.or(authorized.as_ref().map(|value| value.session_id.as_str())),
                "chatId": authorized.as_ref().map(|value| value.chat_id.as_str()),
                "localAddress": socket.as_ref().map(|value| value.local_address.as_str()),
                "localPort": socket.as_ref().map(|value| value.local_port),
                "remoteAddress": socket.as_ref().map(|value| value.remote_address.as_str()),
                "remotePort": socket.as_ref().map(|value| value.remote_port),
                "userAgent": socket.as_ref().and_then(|value| value.user_agent.as_deref()),
            }),
        );
        McpToolAuditGuard {
            data_dir: self.app.data.clone(),
            edition: self.app.edition.clone(),
            port: self.app.port,
            endpoint: self.app.mcp_path.clone(),
            connection_id: self.connection_id.clone(),
            tool_name: tool_name.to_string(),
            project_id: project_id
                .map(str::to_owned)
                .or_else(|| authorized.as_ref().map(|value| value.project_id.clone())),
            session_id: session_id
                .map(str::to_owned)
                .or_else(|| authorized.as_ref().map(|value| value.session_id.clone())),
            chat_id: authorized.map(|value| value.chat_id),
            started: Instant::now(),
            outcome: "error_or_cancelled",
        }
    }
    fn new(app: App) -> Result<Self, io::Error> {
        let connection_id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let mut active = app
            .mcp_connections
            .lock()
            .map_err(|_| io::Error::other("MCP connection state is unavailable"))?;
        active.insert(
            connection_id.clone(),
            McpBinding {
                edition: app.edition.clone(),
                project_id: String::new(),
                session_id: String::new(),
                connected: false,
                connected_at: now.clone(),
                last_activity: now,
                last_guidance_poll: None,
                next_poll_at: None,
                next_poll_after_ms: DEFAULT_NEXT_POLL_AFTER_MS,
            },
        );
        drop(active);
        let lease = Arc::new(McpLease {
            id: connection_id.clone(),
            data_dir: app.data.clone(),
            edition: app.edition.clone(),
            port: app.port,
            mcp_path: app.mcp_path.clone(),
            connections: app.mcp_connections.clone(),
            peers: app.mcp_peers.clone(),
        });
        let socket = CURRENT_TRANSPORT_SOCKET_ID
            .try_with(Clone::clone)
            .ok()
            .and_then(|id| {
                app.transport_sockets
                    .lock()
                    .ok()
                    .and_then(|sockets| sockets.get(&id).cloned())
            });
        audit_mcp(
            &app,
            "connection_opened",
            json!({
                "connectionId": connection_id,
                "transportSocketId": socket.as_ref().map(|value| value.id.as_str()),
                "localAddress": socket.as_ref().map(|value| value.local_address.as_str()),
                "localPort": socket.as_ref().map(|value| value.local_port),
                "remoteAddress": socket.as_ref().map(|value| value.remote_address.as_str()),
                "remotePort": socket.as_ref().map(|value| value.remote_port),
                "userAgent": socket.as_ref().and_then(|value| value.user_agent.as_deref()),
                "chatId": null,
                "sessionId": null,
                "registered": false,
            }),
        );
        Ok(Self {
            app,
            connection_id,
            transport_socket_id: CURRENT_TRANSPORT_SOCKET_ID.try_with(Clone::clone).ok(),
            authorized_chat: Arc::new(std::sync::Mutex::new(None)),
            _lease: lease,
        })
    }
    fn ensure_authorized(&self) -> Result<AuthorizedMcpChat, McpError> {
        let authorized = self
            .authorized_chat
            .lock()
            .map_err(|_| McpError::internal_error("MCP authorization state is unavailable", None))?
            .clone();
        let Some(authorized) = authorized else {
            audit_mcp(
                &self.app,
                "authorization_rejected",
                json!({"connectionId": self.connection_id, "reason": "chat_not_registered"}),
            );
            return Err(McpError::invalid_params(
                "This MCP connection is not authorized. Call register_context with the owner-approved chat identity.",
                None,
            ));
        };
        if !mcp_chat_is_registered(&self.app, &authorized.chat_id, &authorized.project_root) {
            audit_mcp(
                &self.app,
                "authorization_rejected",
                json!({"connectionId": self.connection_id, "chatId": authorized.chat_id, "reason": "chat_no_longer_registered"}),
            );
            return Err(McpError::invalid_params(
                "This chat is no longer registered in this Project Companion instance.",
                None,
            ));
        }
        Ok(authorized)
    }
    fn ensure_authorized_context(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<AuthorizedMcpChat, McpError> {
        let authorized = self.ensure_authorized()?;
        if authorized.project_id != project_id || authorized.session_id != session_id {
            audit_mcp(
                &self.app,
                "authorization_rejected",
                json!({
                    "connectionId": self.connection_id,
                    "chatId": authorized.chat_id,
                    "projectId": project_id,
                    "sessionId": session_id,
                    "reason": "requested_context_out_of_scope",
                }),
            );
            return Err(McpError::invalid_params(
                "This MCP connection is authorized only for its registered project and chat.",
                None,
            ));
        }
        Ok(authorized)
    }
    fn touch(&self, pid: &str, sid: &str) {
        if let Ok(mut active) = self.app.mcp_connections.lock() {
            let now = chrono::Utc::now().to_rfc3339();
            active
                .entry(self.connection_id.clone())
                .and_modify(|binding| {
                    binding.project_id = pid.to_string();
                    binding.session_id = sid.to_string();
                    binding.edition = self.app.edition.clone();
                    binding.connected = true;
                    binding.last_activity = now.clone();
                })
                .or_insert(McpBinding {
                    edition: self.app.edition.clone(),
                    project_id: pid.to_string(),
                    session_id: sid.to_string(),
                    connected: true,
                    connected_at: now.clone(),
                    last_activity: now,
                    last_guidance_poll: None,
                    next_poll_at: None,
                    next_poll_after_ms: DEFAULT_NEXT_POLL_AFTER_MS,
                });
        }
        // Streamable HTTP may reuse one MCP context across many TCP requests.
        // Attribute each request to its current accepted socket first; falling
        // back to the initialize socket would leave later sockets anonymous.
        let Some(socket_id) = CURRENT_TRANSPORT_SOCKET_ID
            .try_with(Clone::clone)
            .ok()
            .or_else(|| self.transport_socket_id.clone())
        else {
            return;
        };
        let data = registry(&self.app);
        let Some((project_name, chat_id, chat_label)) = data
            .projects
            .iter()
            .find(|project| project.id == pid)
            .and_then(|project| {
                project
                    .sessions
                    .iter()
                    .find(|session| session.id == sid)
                    .map(|session| {
                        (
                            project.name.clone(),
                            session.chat_id.clone(),
                            session.label.clone(),
                        )
                    })
            })
        else {
            return;
        };
        let identity = McpSocketIdentity {
            project_id: pid.to_string(),
            project_name,
            session_id: sid.to_string(),
            chat_id,
            chat_label,
        };
        let protocol_session_id = CURRENT_MCP_PROTOCOL_SESSION_ID
            .try_with(Clone::clone)
            .ok()
            .or_else(|| {
                self.app.transport_sockets.lock().ok().and_then(|sockets| {
                    sockets
                        .get(&socket_id)
                        .and_then(|socket| socket.mcp_protocol_session_id.clone())
                })
            });
        if let Some(protocol_session_id) = &protocol_session_id
            && let Ok(mut identities) = self.app.mcp_session_identities.lock()
        {
            identities.retain(|_, existing| {
                existing.project_id != identity.project_id
                    || existing.session_id != identity.session_id
            });
            identities.insert(protocol_session_id.clone(), identity.clone());
            write_json(
                &self.app.data.join("mcp-socket-identities.json"),
                &*identities,
            );
        }
        if let Ok(mut sockets) = self.app.transport_sockets.lock() {
            for socket in sockets.values_mut() {
                if socket.id == socket_id
                    || protocol_session_id
                        .as_deref()
                        .is_some_and(|id| socket.mcp_protocol_session_id.as_deref() == Some(id))
                {
                    set_transport_socket_identity(socket, &identity);
                }
            }
        }
    }
    async fn record_guidance_poll(&self, pid: &str, sid: &str, has_guidance: bool) -> u64 {
        self.touch(pid, sid);
        let now = chrono::Utc::now();
        let last = now.to_rfc3339();
        let _guard = self.app.registry_lock.lock().await;
        let mut data = registry(&self.app);
        let mut interval = DEFAULT_NEXT_POLL_AFTER_MS;
        if let Some(session) = data
            .projects
            .iter_mut()
            .find(|p| p.id == pid)
            .and_then(|p| p.sessions.iter_mut().find(|s| s.id == sid))
        {
            let wake_enabled = session.wake_command.is_some();
            if has_guidance {
                session.poll_empty_streak = 0;
                interval = guidance_poll_interval_ms(0, true, wake_enabled);
            } else {
                session.poll_empty_streak = session.poll_empty_streak.saturating_add(1);
                interval = guidance_poll_interval_ms(
                    session.poll_empty_streak,
                    false,
                    session.wake_supported == Some(true) && wake_enabled,
                );
            }
            session.last_guidance_poll = Some(last);
            session.guidance_reads = session.guidance_reads.saturating_add(1);
            session.next_poll_after_ms = interval;
            write_json(&self.app.data.join("registry.json"), &data);
        }
        let next = if interval == 0 {
            None
        } else {
            Some((now + chrono::Duration::milliseconds(interval as i64)).to_rfc3339())
        };
        if let Ok(mut active) = self.app.mcp_connections.lock() {
            if let Some(binding) = active.get_mut(&self.connection_id) {
                binding.last_guidance_poll = Some(now.to_rfc3339());
                binding.next_poll_after_ms = interval;
                binding.next_poll_at = next;
            }
        }
        interval
    }
    #[tool(
        description = "Register this chat with a stable chat_id and repository root. Any chat may register; no owner-managed chat allowlist or per-edition chat limit applies. Each MCP connection is scoped to the project and session it registers. Immediately call read_guidance; acknowledge returned IDs with a follow-up read_guidance call."
    )]
    async fn register_context(
        &self,
        Parameters(a): Parameters<RegArgs>,
        peer: Peer<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool("register_context", None, None);
        let nonempty = |v: Option<String>| v.filter(|value| !value.trim().is_empty());
        let chat_id=nonempty(a.chat_id.clone()).or_else(||nonempty(a.session_key.clone())).or_else(||nonempty(a.thread_id.clone())).ok_or_else(||McpError::invalid_params("Provide a stable chat_id for this chat; session_key or thread_id is accepted for compatibility.",None))?;
        audit_mcp(
            &self.app,
            "registration_attempt",
            json!({"connectionId": self.connection_id, "chatId": chat_id, "projectRootProvided": !a.project_root.trim().is_empty()}),
        );
        let requested_root = fs::canonicalize(&a.project_root).map_err(|error| {
            McpError::invalid_params(format!("Could not resolve repository root: {error}"), None)
        })?;
        if !registration_is_valid(&chat_id, &requested_root) {
            audit_mcp(
                &self.app,
                "registration_rejected",
                json!({"connectionId": self.connection_id, "chatId": chat_id, "reason": "invalid_chat_or_repository_root"}),
            );
            return Err(McpError::invalid_params(
                "Provide a nonempty stable chat ID and an existing repository directory.",
                None,
            ));
        }
        let _g = self.app.registry_lock.lock().await;
        let (p, s) = register_inner(
            &self.app,
            Register {
                project_root: a.project_root,
                label: a.label,
                chat_id: Some(chat_id),
                session_key: a.session_key,
                thread_id: a.thread_id,
                wake_supported: a.wake_supported,
                wake_command: a.wake_command,
            },
        )
        .map_err(|e| McpError::internal_error(e, None))?;
        if let Ok(mut authorized) = self.authorized_chat.lock() {
            *authorized = Some(AuthorizedMcpChat {
                chat_id: s.chat_id.clone(),
                project_id: p.id.clone(),
                session_id: s.id.clone(),
                project_root: requested_root.to_string_lossy().to_string(),
            });
        }
        self.touch(&p.id, &s.id);
        if let Ok(mut peers) = self.app.mcp_peers.lock() {
            peers.insert(self.connection_id.clone(), peer);
        }
        audit_mcp(
            &self.app,
            "registration_succeeded",
            json!({"connectionId": self.connection_id, "chatId": s.chat_id, "projectId": p.id, "projectName": p.name, "sessionId": s.id}),
        );
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(format!(
            "Registered project {} / chat {} (session_id: {}; repository: {}; external wake: {}). Immediately call read_guidance. After its result arrives, call it again with the returned IDs in acknowledged_message_ids. Read on each user prompt and other MCP request. Notifications and process launches are attempts, not acknowledgements. The service sends a best-effort MCP event first, then uses the declared exact-chat wake if Guidance remains unread. When next_poll_after_ms is 0, polling is disabled; the wake command starts a fresh chat turn for delivery.",
            p.name,
            s.chat_id,
            s.id,
            s.root,
            if s.wake_command.is_some() {
                "command registered"
            } else if s.wake_supported == Some(false) {
                "unsupported"
            } else {
                "not declared"
            }
        ))]))
    }
    #[tool(
        description = "List projects and isolated agent sessions registered in Project Companion."
    )]
    async fn list_contexts(&self) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool("list_contexts", None, None);
        self.ensure_authorized()?;
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&registry(&self.app)).unwrap(),
        )]))
    }
    #[tool(
        description = "List the curated Markdown documents available in a registered repository. The list is intentionally limited to project overview, architecture, development, agent, design, contribution, and schema documents; it does not scan or expose every project file."
    )]
    async fn list_project_documents(
        &self,
        Parameters(a): Parameters<CtxArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool(
            "list_project_documents",
            Some(&a.project_id),
            Some(&a.session_id),
        );
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        self.touch(&a.project_id, &a.session_id);
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&docs(&session.root)).unwrap(),
        )]))
    }
    #[tool(
        description = "Read only selected curated Markdown documents from the registered repository and return their contents over MCP. First call list_project_documents, then request only files relevant to the current task. Contents are read from disk on demand and are not stored by Project Companion. Request up to 8 paths per call; each file is limited to 64 KiB and the combined response to 128 KiB."
    )]
    async fn get_project_documents(
        &self,
        Parameters(a): Parameters<DocumentSelectionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool(
            "get_project_documents",
            Some(&a.project_id),
            Some(&a.session_id),
        );
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        if a.paths.is_empty() || a.paths.len() > 8 {
            return Err(McpError::invalid_params(
                "Select between 1 and 8 paths returned by list_project_documents.",
                None,
            ));
        }
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        self.touch(&a.project_id, &a.session_id);
        let mut content = Vec::new();
        let mut total_bytes = 0usize;
        for path in a.paths {
            let markdown = read_project_doc(&session.root, &path)
                .map_err(|e| McpError::invalid_params(e, None))?;
            total_bytes += markdown.len();
            if total_bytes > 128 * 1024 {
                return Err(McpError::invalid_params(
                    "Selected documents exceed the 128 KiB combined MCP limit; request fewer or smaller files.",
                    None,
                ));
            }
            content.push(ContentBlock::text(format!("--- {path} ---\n{markdown}")));
        }
        tool_audit.succeed();
        Ok(CallToolResult::success(content))
    }
    #[tool(
        description = "Return pending Guidance without acknowledging it on the same call. Read immediately after registration, each user prompt, reconnect, and other MCP requests. After the returned tool result is available to you, call read_guidance again with those IDs in acknowledged_message_ids; this confirms receipt and stops retries. This host pull is the durable fallback; notification acceptance or wake-process start does not acknowledge an inbox item."
    )]
    async fn read_guidance(
        &self,
        Parameters(a): Parameters<ReadGuidanceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit =
            self.audit_tool("read_guidance", Some(&a.project_id), Some(&a.session_id));
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        if a.acknowledged_message_ids.len() > 100 {
            return Err(McpError::invalid_params(
                "Acknowledge no more than 100 Guidance message IDs at once.",
                None,
            ));
        }
        if !a.acknowledged_message_ids.is_empty() {
            let _guard = self.app.registry_lock.lock().await;
            acknowledge_guidance(
                &self.app,
                &a.project_id,
                &a.session_id,
                &a.acknowledged_message_ids,
            )
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        }
        let root = session.root.clone();
        let initial_fresh = pending_guidance(&self.app, &a.project_id, &a.session_id);
        let next_poll_after_ms = self
            .record_guidance_poll(&a.project_id, &a.session_id, !initial_fresh.is_empty())
            .await;
        audit_mcp(
            &self.app,
            "guidance_read_result",
            json!({"connectionId": self.connection_id, "projectId": a.project_id, "sessionId": a.session_id, "returnedCount": initial_fresh.len(), "acknowledgedCount": a.acknowledged_message_ids.len(), "nextPollAfterMs": next_poll_after_ms}),
        );
        let fresh: Vec<Value> = initial_fresh
            .iter()
            .filter_map(|message| serde_json::to_value(message).ok())
            .collect();
        let txt = serde_json::to_string_pretty(&fresh).unwrap_or_else(|_| "[]".into());
        for item in &fresh {
            if let Some(message_id) = item["id"].as_str() {
                append_delivery_attempt(
                    &self.app,
                    &a.project_id,
                    &a.session_id,
                    message_id,
                    "host_pull",
                    "returned_unacknowledged",
                    Some("Guidance remains queued until read_guidance is called with this ID in acknowledged_message_ids".into()),
                );
            }
        }
        let delivery_note = if next_poll_after_ms == 0 {
            "Polling is disabled. The registered wake command starts a fresh chat turn when new Guidance arrives; also read on each user prompt and reconnect."
        } else {
            "Read on each user prompt, reconnect, and other MCP request. If no wake command is registered, next_poll_after_ms is the fallback host polling interval."
        };
        let mut content = vec![ContentBlock::text(format!(
            "{txt}\n\nnext_poll_after_ms: {next_poll_after_ms}. After receiving these items, call read_guidance again with their IDs in acknowledged_message_ids before continuing. {delivery_note}"
        ))];
        for item in &fresh {
            let Some(path) = item["annotation"]["path"].as_str() else {
                continue;
            };
            if !screenshot_list(&root)
                .iter()
                .any(|s| s["path"].as_str() == Some(path))
            {
                continue;
            }
            let full = Path::new(&root).join(path);
            let Ok(bytes) = fs::read(&full) else { continue };
            if bytes.len() > 25 * 1024 * 1024 {
                continue;
            }
            let mime = match full
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase()
                .as_str()
            {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                _ => continue,
            };
            content.push(ContentBlock::text(format!("Screenshot for annotated guidance: {path}. The JSON above contains normalized red stroke coordinates.")));
            content.push(ContentBlock::image(BASE64.encode(bytes), mime));
        }
        tool_audit.succeed();
        Ok(CallToolResult::success(content))
    }
    #[tool(
        description = "List real UI screenshots registered for a project session. Use get_ui_screenshot to inspect an image; read_guidance also attaches images for screenshot annotations."
    )]
    async fn list_ui_screenshots(
        &self,
        Parameters(a): Parameters<CtxArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool(
            "list_ui_screenshots",
            Some(&a.project_id),
            Some(&a.session_id),
        );
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        self.touch(&a.project_id, &a.session_id);
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&screenshot_list(&session.root)).unwrap(),
        )]))
    }
    #[tool(
        description = "Return a project's actual UI screenshot as image content for visual inspection. The path must be listed by list_ui_screenshots."
    )]
    async fn get_ui_screenshot(
        &self,
        Parameters(a): Parameters<ScreenshotArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit = self.audit_tool(
            "get_ui_screenshot",
            Some(&a.project_id),
            Some(&a.session_id),
        );
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        self.touch(&a.project_id, &a.session_id);
        if !screenshot_list(&session.root)
            .iter()
            .any(|s| s["path"].as_str() == Some(a.path.as_str()))
        {
            return Err(McpError::invalid_params(
                "Screenshot path is not in the project's recognized evidence folders",
                None,
            ));
        }
        let full = Path::new(&session.root).join(&a.path);
        let bytes = fs::read(&full).map_err(|e| McpError::internal_error(e.to_string(), None))?;
        if bytes.len() > 25 * 1024 * 1024 {
            return Err(McpError::invalid_params(
                "Screenshot exceeds the 25 MiB MCP image limit",
                None,
            ));
        }
        let mime = match full
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str()
        {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => {
                return Err(McpError::invalid_params(
                    "Unsupported screenshot format",
                    None,
                ));
            }
        };
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![
            ContentBlock::text(format!("UI screenshot: {}", a.path)),
            ContentBlock::image(BASE64.encode(bytes), mime),
        ]))
    }

    #[tool(description = "Send durable guidance to a registered project/session inbox.")]
    async fn send_guidance(
        &self,
        Parameters(a): Parameters<SendArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit =
            self.audit_tool("send_guidance", Some(&a.project_id), Some(&a.session_id));
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        if !registry(&self.app)
            .projects
            .iter()
            .any(|p| p.id == a.project_id && p.sessions.iter().any(|s| s.id == a.session_id))
        {
            return Err(McpError::invalid_params("Unknown project/session", None));
        }
        let m = Message {
            id: uuid::Uuid::new_v4().to_string(),
            category: a.category.unwrap_or("guidance".into()),
            text: a.text,
            status: "new".into(),
            annotation: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        append_guidance(&self.app, &a.project_id, &a.session_id, &m)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        audit_mcp(
            &self.app,
            "guidance_queued",
            json!({"connectionId": self.connection_id, "projectId": a.project_id, "sessionId": a.session_id, "messageId": m.id, "category": m.category}),
        );
        reset_poll_schedule(&self.app, &a.project_id, &a.session_id).await;
        let _ = deliver_guidance_notification(&self.app, &a.project_id, &a.session_id, &m).await;
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(format!(
            "Saved {}",
            m.id
        ))]))
    }
    #[tool(
        description = "Post one concise result only when this session's mirror_chat setting is on. User guidance remains available when agent updates are off."
    )]
    async fn publish_result(
        &self,
        Parameters(a): Parameters<ResultArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut tool_audit =
            self.audit_tool("publish_result", Some(&a.project_id), Some(&a.session_id));
        self.ensure_authorized_context(&a.project_id, &a.session_id)?;
        let reg = registry(&self.app);
        let Some(session) = reg
            .projects
            .iter()
            .find(|p| p.id == a.project_id)
            .and_then(|p| p.sessions.iter().find(|s| s.id == a.session_id))
        else {
            return Err(McpError::invalid_params("Unknown project/session", None));
        };
        self.touch(&a.project_id, &a.session_id);
        if !session.mirror_chat {
            audit_mcp(
                &self.app,
                "result_not_published",
                json!({"connectionId": self.connection_id, "projectId": a.project_id, "sessionId": a.session_id, "reason": "agent_updates_disabled"}),
            );
            tool_audit.succeed();
            return Ok(CallToolResult::success(vec![ContentBlock::text(
                "Agent updates are off; result was not stored. User guidance remains available.",
            )]));
        }
        let m = Message {
            id: uuid::Uuid::new_v4().to_string(),
            category: "agent-result".into(),
            text: a.text,
            status: "sent".into(),
            annotation: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        append_guidance(&self.app, &a.project_id, &a.session_id, &m)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        audit_mcp(
            &self.app,
            "result_published",
            json!({"connectionId": self.connection_id, "projectId": a.project_id, "sessionId": a.session_id, "messageId": m.id}),
        );
        tool_audit.succeed();
        Ok(CallToolResult::success(vec![ContentBlock::text(format!(
            "Published result {}",
            m.id
        ))]))
    }
}
#[tool_handler]
impl ServerHandler for McpCtx {
    fn get_info(&self) -> ServerInfo {
        let instructions = format!(
            "{} MCP instance on port {} at {}. Any chat may register with a stable chat_id and existing repository root; there is no owner-managed allowlist or per-edition chat limit. Each connection's tools are scoped to its registered project and session. On reconnect, reuse the same chat ID and read_guidance. After receiving pending Guidance, call read_guidance again with its message IDs in acknowledged_message_ids. Process Guidance and publish one concise result when enabled.",
            self.app.mcp_name, self.app.port, self.app.mcp_path
        );
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(&self.app.mcp_name, "0.1.0"))
            .with_instructions(instructions)
    }
}
fn build_mcp_router(app: App, allowed_hosts: Vec<String>) -> Router<()> {
    let manager = app.mcp_session_manager.clone();
    let mcp_app = app.clone();
    let mcp = rmcp::transport::streamable_http_server::StreamableHttpService::new(
        move || McpCtx::new(mcp_app.clone()),
        manager,
        {
            let mut config =
                rmcp::transport::streamable_http_server::StreamableHttpServerConfig::default()
                    .with_allowed_hosts(allowed_hosts)
                    .with_json_response(true);
            config.session_store = Some(app.mcp_session_store.clone());
            config
        },
    );
    let mcp_router = Router::new()
        .route_service("/mcp", mcp)
        .route_layer(middleware::from_fn_with_state(app.clone(), mcp_recovery));
    mcp_router
        .with_state(app.clone())
        .layer(middleware::from_fn_with_state(app, trace_requests))
}
fn build_router(app: App) -> Router<()> {
    Router::new()
        .route("/", get(index_file))
        .route("/api/health", get(health))
        .route("/api/stats", get(server_stats))
        .route("/api/project/{pid}/mcp-stats", get(mcp_chat_stats))
        .route("/api/projects", get(projects))
        .route("/api/register", post(register))
        .route("/api/project/{pid}/info", get(info))
        .route("/api/project/{pid}/todos", get(todo).post(todo_add))
        .route("/api/project/{pid}/todos/priority", post(todo_priority))
        .route("/api/project/{pid}/doc", get(doc))
        .route("/api/project/{pid}/diagram", get(diagram))
        .route("/api/project/{pid}/screenshot", get(screenshot))
        .route(
            "/api/project/{pid}/guidance/{sid}",
            get(guidance).post(guidance),
        )
        .route("/api/project/{pid}/guidance/{sid}/wake", post(wake_agent))
        .route("/api/reconnect-all", post(reconnect_all))
        .route("/api/project/{pid}/guidance/{sid}/ws", get(guidance_socket))
        .route("/api/project/{pid}/guidance/{sid}/mirror", post(set_mirror))
        .route("/api/shutdown", post(shutdown))
        .route("/{*name}", get(static_file))
        .with_state(app.clone())
        .layer(middleware::from_fn_with_state(app, trace_requests))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "Project Companion\n\
Usage: project-companion [--lan] [--port PORT] [--mcp-port PORT] [--experimental-mcp-port PORT] [--data-dir PATH] [--experimental-data-dir PATH]\n\
Dashboard defaults to 127.0.0.1:16820. MCP listeners bind to loopback and use OS-assigned ports by default; pass fixed ports to preserve client endpoints across restarts."
        );
        return Ok(());
    }
    let lan = args.iter().any(|s| s == "--lan");
    let port = args
        .windows(2)
        .find(|w| w[0] == "--port")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(16820);
    let mcp_port = args
        .windows(2)
        .find(|w| w[0] == "--mcp-port")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(0);
    let experimental_mcp_port = args
        .windows(2)
        .find(|w| w[0] == "--experimental-mcp-port")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(0);
    let home = dirs::home_dir().unwrap();
    let data = args
        .windows(2)
        .find(|w| w[0] == "--data-dir")
        .map(|w| PathBuf::from(&w[1]))
        .or_else(|| std::env::var_os("PROJECT_COMPANION_DATA_DIR").map(PathBuf::from))
        .unwrap_or_else(|| home.join(".codex/project_companion"));
    let experimental_data = args
        .windows(2)
        .find(|w| w[0] == "--experimental-data-dir")
        .map(|w| PathBuf::from(&w[1]))
        .or_else(|| std::env::var_os("PROJECT_COMPANION_EXPERIMENTAL_DATA_DIR").map(PathBuf::from));
    fs::create_dir_all(&data)?;
    if let Some(path) = &experimental_data {
        fs::create_dir_all(path)?;
    }
    let assets = PathBuf::from(
        std::env::var("PROJECT_COMPANION_ASSETS")
            .unwrap_or_else(|_| format!("{}/../assets", env!("CARGO_MANIFEST_DIR"))),
    );
    let mcp_connections = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let browser_sockets = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let request_traces = Arc::new(std::sync::Mutex::new(RequestTraceState::default()));
    let regular_mcp_session_identities = Arc::new(std::sync::Mutex::new(read_json(
        &data.join("mcp-socket-identities.json"),
    )));
    let experimental_mcp_session_identities = experimental_data.as_ref().map(|path| {
        Arc::new(std::sync::Mutex::new(read_json(
            &path.join("mcp-socket-identities.json"),
        )))
    });
    let service_started_at = chrono::Utc::now().to_rfc3339();
    let regular_session_store: Arc<dyn SessionStore> =
        Arc::new(FileMcpSessionStore::new(&data, false)?);
    let experimental_session_store = experimental_data
        .as_ref()
        .map(|path| {
            FileMcpSessionStore::new(path, true)
                .map(|store| Arc::new(store) as Arc<dyn SessionStore>)
        })
        .transpose()?;
    let (guidance_events, _) = broadcast::channel(256);
    let mut app = App {
        data,
        other_data: experimental_data.clone(),
        assets,
        port,
        mcp_listener_port: Arc::new(std::sync::atomic::AtomicU16::new(0)),
        lan,
        mcp_listener: false,
        edition: "regular".into(),
        mcp_path: "/mcp".into(),
        mcp_name: "project-companion".into(),
        registry_lock: Arc::new(Mutex::new(())),
        mcp_connections: mcp_connections.clone(),
        transport_sockets: Arc::new(std::sync::Mutex::new(HashMap::new())),
        mcp_session_identities: regular_mcp_session_identities,
        mcp_peers: Arc::new(std::sync::Mutex::new(HashMap::new())),
        browser_sockets: browser_sockets.clone(),
        request_traces: request_traces.clone(),
        wake_in_flight: Arc::new(std::sync::Mutex::new(HashSet::new())),
        guidance_events,
        mcp_session_manager: Arc::new(
            rmcp::transport::streamable_http_server::session::local::LocalSessionManager::default(),
        ),
        mcp_session_store: regular_session_store,
        service_started_at: service_started_at.clone(),
    };
    let experimental = experimental_data.map(|data| {
        let (guidance_events, _) = broadcast::channel(256);
        let mut trial = app.clone();
        trial.data = data;
        trial.other_data = Some(app.data.clone());
        trial.edition = "experimental".into();
        trial.mcp_listener_port = Arc::new(std::sync::atomic::AtomicU16::new(0));
        trial.mcp_path = "/experimental/mcp".into();
        trial.mcp_name = "experimental-project-companion".into();
        trial.mcp_session_store = experimental_session_store
            .expect("experimental session store is created with its data directory");
        trial.mcp_session_identities = experimental_mcp_session_identities
            .expect("experimental MCP identities are loaded with their data directory");
        trial.registry_lock = Arc::new(Mutex::new(()));
        trial.mcp_peers = Arc::new(std::sync::Mutex::new(HashMap::new()));
        trial.wake_in_flight = Arc::new(std::sync::Mutex::new(HashSet::new()));
        trial.guidance_events = guidance_events;
        trial.mcp_session_manager = Arc::new(
            rmcp::transport::streamable_http_server::session::local::LocalSessionManager::default(),
        );
        trial
    });
    if let Some(trial) = &experimental {
        app.other_data = Some(trial.data.clone());
    }
    tokio::spawn(wake_watchdog(app.clone()));
    if let Some(trial) = &experimental {
        tokio::spawn(wake_watchdog(trial.clone()));
    }
    // MCP listeners use separate loopback ports (OS-assigned by default), so
    // clients pointed at the dashboard port cannot reach either MCP edition.
    let regular_listener = TcpListener::bind(("127.0.0.1", mcp_port)).await?;
    let regular_port = regular_listener.local_addr()?.port();
    app.mcp_listener_port
        .store(regular_port, std::sync::atomic::Ordering::Relaxed);
    let mut regular_mcp_app = app.clone();
    regular_mcp_app.port = regular_port;
    regular_mcp_app.mcp_path = "/mcp".into();
    regular_mcp_app.mcp_listener = true;
    audit_mcp(
        &regular_mcp_app,
        "listener_started",
        json!({"localAddress": "127.0.0.1", "listenerPort": regular_port}),
    );
    let regular_allowed = vec!["127.0.0.1".to_string(), format!("127.0.0.1:{regular_port}")];
    let regular_router = build_mcp_router(regular_mcp_app, regular_allowed);
    let regular_sockets = app.transport_sockets.clone();
    let regular_audit_dir = app.data.clone();
    let regular_log_path = app.data.join("logs/mcp-events.jsonl");
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let mut regular_shutdown = shutdown_tx.subscribe();
    tokio::spawn(async move {
        let listener = TrackedListener {
            inner: regular_listener,
            sockets: regular_sockets,
            mcp_audit: Some(McpListenerAudit {
                data_dir: regular_audit_dir,
                edition: "regular".into(),
                port: regular_port,
                endpoint: "/mcp".into(),
            }),
        };
        if let Err(error) = axum::serve(
            listener,
            regular_router.into_make_service_with_connect_info::<PeerAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = regular_shutdown.changed().await;
        })
        .await
        {
            eprintln!("Regular MCP listener failed: {error}");
        }
    });
    println!("Regular MCP listening on 127.0.0.1:{regular_port}/mcp");
    println!("Regular MCP event log: {}", regular_log_path.display());
    if let Some(trial) = experimental.clone() {
        let trial_listener = TcpListener::bind(("127.0.0.1", experimental_mcp_port)).await?;
        let trial_port = trial_listener.local_addr()?.port();
        let mut trial_mcp_app = trial;
        trial_mcp_app
            .mcp_listener_port
            .store(trial_port, std::sync::atomic::Ordering::Relaxed);
        trial_mcp_app.port = trial_port;
        trial_mcp_app.mcp_path = "/mcp".into();
        let trial_log_path = trial_mcp_app.data.join("logs/mcp-events.jsonl");
        let trial_audit_dir = trial_mcp_app.data.clone();
        audit_mcp(
            &trial_mcp_app,
            "listener_started",
            json!({"localAddress": "127.0.0.1", "listenerPort": trial_port}),
        );
        let trial_allowed = vec!["127.0.0.1".to_string(), format!("127.0.0.1:{trial_port}")];
        let trial_router = build_mcp_router(trial_mcp_app, trial_allowed);
        let trial_sockets = app.transport_sockets.clone();
        let trial_audit = McpListenerAudit {
            data_dir: trial_audit_dir,
            edition: "experimental".into(),
            port: trial_port,
            endpoint: "/mcp".into(),
        };
        let mut trial_shutdown = shutdown_tx.subscribe();
        tokio::spawn(async move {
            let listener = TrackedListener {
                inner: trial_listener,
                sockets: trial_sockets,
                mcp_audit: Some(trial_audit),
            };
            if let Err(error) = axum::serve(
                listener,
                trial_router.into_make_service_with_connect_info::<PeerAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = trial_shutdown.changed().await;
            })
            .await
            {
                eprintln!("Experimental MCP listener failed: {error}");
            }
        });
        println!("Experimental MCP listening on 127.0.0.1:{trial_port}/mcp");
        println!("Experimental MCP event log: {}", trial_log_path.display());
    }
    queue_restart_notices(&app).await;
    if let Some(trial) = &experimental {
        queue_restart_notices(trial).await;
    }
    let mut router = build_router(app.clone());
    if let Some(trial) = &experimental {
        router = router.nest("/experimental", build_router(trial.clone()));
    }
    let bind = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = tokio::net::TcpListener::bind((bind, port)).await?;
    println!("Project Companion dashboard listening on {bind}:{port}");
    let shutdown_app = app.clone();
    let listener = TrackedListener {
        inner: listener,
        sockets: app.transport_sockets.clone(),
        mcp_audit: None,
    };
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<PeerAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal(shutdown_app, experimental).await;
        let _ = shutdown_tx.send(true);
    })
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        FALLBACK_MAX_POLL_AFTER_MS, WakeCommand, guidance_poll_interval_ms, preferred_wake_command,
        registration_is_valid, wake_retry_delay_ms, wake_was_accepted,
    };

    #[test]
    fn any_chat_can_register_against_an_existing_repository_directory() {
        let root = std::env::current_dir().unwrap();
        assert!(registration_is_valid("first-chat", &root));
        assert!(registration_is_valid("another-chat", &root));
        assert!(!registration_is_valid("  ", &root));
        assert!(!registration_is_valid(
            "first-chat",
            &root.join("missing-repository")
        ));
    }

    #[test]
    fn wake_commands_are_never_inferred_from_a_codex_thread_id() {
        let thread_id = "01a21b2d-64b7-7663-997f-49e2e1281306";
        assert_eq!(preferred_wake_command(thread_id, None), None);
        let declared = WakeCommand {
            program: "/test/host-wake".into(),
            args: vec!["{chat_id}".into()],
        };
        assert_eq!(
            preferred_wake_command(thread_id, Some(declared.clone())),
            Some(declared)
        );
    }

    #[test]
    fn successful_wake_process_uses_slow_retry_backoff_until_guidance_is_acknowledged() {
        assert!(wake_was_accepted("Wake command accepted by host."));
        assert!(wake_was_accepted(
            "Wake process started (pid 123); awaiting Guidance read acknowledgement."
        ));
        assert!(wake_was_accepted(
            "Wake process exited successfully (code 0)."
        ));
        assert!(!wake_was_accepted(
            "Wake process exited with failure (code 1)."
        ));
        assert_eq!(wake_retry_delay_ms(1, true), 60_000);
        assert_eq!(wake_retry_delay_ms(2, true), 120_000);
        assert_eq!(wake_retry_delay_ms(10, true), 300_000);
    }

    #[test]
    fn wake_capable_chats_disable_polling() {
        assert_eq!(guidance_poll_interval_ms(0, true, true), 0);
        assert_eq!(guidance_poll_interval_ms(0, false, true), 0);
        assert_eq!(guidance_poll_interval_ms(16, false, true), 0);
    }

    #[test]
    fn unsupported_wake_hosts_keep_a_one_hour_poll_fallback() {
        assert_eq!(
            guidance_poll_interval_ms(16, false, false),
            FALLBACK_MAX_POLL_AFTER_MS
        );
    }
}
