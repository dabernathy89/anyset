//! Offline-first batched op-log sync client talking to Anyset's Cloudflare Worker /
//! `UserLiftingDO` (`/sync`, `/snapshot`, `/health`) with idempotent outbox drain,
//! exponential backoff, and exact JSON schema parity.

use std::time::Duration;

use anyset_domain::SyncOp;
use anyset_storage::{ApplyRemoteResult, LocalStore, StorageError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("http status {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("network transport error: {0}")]
    Transport(String),
    #[error("sync endpoint URL is not configured")]
    NotConfigured,
}

impl SyncError {
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Transport(_) => true,
            Self::HttpStatus { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    pub base_url: String,
    pub user_id: String,
    pub auth_token: Option<String>,
    pub batch_limit: usize,
    pub timeout_secs: u64,
}

impl SyncConfig {
    pub fn new(base_url: impl Into<String>, user_id: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            user_id: user_id.into(),
            auth_token: None,
            batch_limit: 200,
            timeout_secs: 15,
        }
    }

    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        let t = token.into();
        self.auth_token = if t.trim().is_empty() { None } else { Some(t) };
        self
    }

    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRequest {
    pub client_id: String,
    pub last_seq: i64,
    pub ops: Vec<SyncOp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncResponse {
    pub accepted_count: usize,
    pub deduped_count: usize,
    pub latest_seq: i64,
    pub new_ops: Vec<SyncOp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncCycleReport {
    pub pushed_count: usize,
    pub accepted_count: usize,
    pub deduped_count: usize,
    pub pulled_applied_count: usize,
    pub latest_seq: i64,
    pub remaining_pending: usize,
}

/// Pure-Rust blocking HTTP sync client (`ureq` + `rustls`), safe to call on any
/// background thread on desktop or Android (`aarch64-linux-android`).
#[derive(Debug, Clone)]
pub struct SyncClient {
    config: SyncConfig,
    agent: ureq::Agent,
}

impl SyncClient {
    pub fn new(config: SyncConfig) -> Self {
        let timeout = Duration::from_secs(config.timeout_secs.max(3));
        let agent = ureq::AgentBuilder::new()
            .user_agent("Anyset/0.1")
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .build();
        Self { config, agent }
    }

    pub fn config(&self) -> &SyncConfig {
        &self.config
    }

    pub fn health_check(&self) -> Result<bool, SyncError> {
        if !self.config.is_configured() {
            return Err(SyncError::NotConfigured);
        }
        let url = format!("{}/health", self.config.base_url);
        let resp = self.apply_headers(self.agent.get(&url)).call();
        match resp {
            Ok(r) => Ok(r.status() == 200),
            Err(ureq::Error::Status(status, r)) => Err(SyncError::HttpStatus {
                status,
                body: r.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Transport(t)) => Err(SyncError::Transport(t.to_string())),
        }
    }

    /// Executes a single `/sync` HTTP round-trip against Cloudflare `UserLiftingDO`
    /// using an already-built `SyncRequest` (ideal when decoupling UI SQLite ownership
    /// from background network I/O).
    pub fn post_sync(&self, req: &SyncRequest) -> Result<SyncResponse, SyncError> {
        if !self.config.is_configured() {
            return Err(SyncError::NotConfigured);
        }
        let url = format!("{}/sync", self.config.base_url);
        let body = serde_json::to_value(req)?;
        let resp = self
            .apply_headers(self.agent.post(&url))
            .set("content-type", "application/json")
            .send_json(body);

        match resp {
            Ok(r) => {
                let raw = r
                    .into_string()
                    .map_err(|e| SyncError::Transport(e.to_string()))?;
                let parsed: SyncResponse = serde_json::from_str(&raw)?;
                Ok(parsed)
            }
            Err(ureq::Error::Status(status, r)) => Err(SyncError::HttpStatus {
                status,
                body: r.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Transport(t)) => Err(SyncError::Transport(t.to_string())),
        }
    }

    /// Posts `/sync` with exponential backoff on transient network or 5xx/429 errors.
    pub fn post_sync_with_backoff(
        &self,
        req: &SyncRequest,
        max_attempts: u8,
    ) -> Result<SyncResponse, SyncError> {
        let attempts = max_attempts.max(1);
        let mut last_err = None;
        for attempt in 0..attempts {
            match self.post_sync(req) {
                Ok(resp) => return Ok(resp),
                Err(e) if e.is_retryable() && attempt + 1 < attempts => {
                    let backoff_ms = 200u64 * (1u64 << attempt.min(4));
                    std::thread::sleep(Duration::from_millis(backoff_ms));
                    last_err = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Transport("sync attempts exhausted".into())))
    }

    /// Drains all pending outbox batches in `store` and projects all remote ops idempotently.
    pub fn sync_store(
        &self,
        store: &mut LocalStore,
        max_attempts: u8,
    ) -> Result<SyncCycleReport, SyncError> {
        let mut pushed_count = 0usize;
        let mut accepted_count = 0usize;
        let mut deduped_count = 0usize;
        let mut pulled_applied_count = 0usize;
        let mut latest_seq = store.last_synced_seq()?;

        for _batch in 0..20 {
            let req = build_sync_request(store, self.config.batch_limit)?;
            let sent_ids: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
            let batch_len = sent_ids.len();

            let resp = self.post_sync_with_backoff(&req, max_attempts)?;
            let apply_res = commit_sync_response(store, &sent_ids, &resp)?;

            pushed_count += batch_len;
            accepted_count += resp.accepted_count;
            deduped_count += resp.deduped_count;
            pulled_applied_count += apply_res.applied_count;
            latest_seq = apply_res.latest_seq;

            let remaining = store.pending_outbox(1)?.len();
            if remaining == 0 && resp.new_ops.len() < 500 {
                break;
            }
        }

        let remaining_pending = store.pending_outbox(500)?.len();
        Ok(SyncCycleReport {
            pushed_count,
            accepted_count,
            deduped_count,
            pulled_applied_count,
            latest_seq,
            remaining_pending,
        })
    }

    pub fn fetch_snapshot(&self) -> Result<serde_json::Value, SyncError> {
        if !self.config.is_configured() {
            return Err(SyncError::NotConfigured);
        }
        let url = format!("{}/snapshot", self.config.base_url);
        let resp = self.apply_headers(self.agent.get(&url)).call();
        match resp {
            Ok(r) => {
                let raw = r
                    .into_string()
                    .map_err(|e| SyncError::Transport(e.to_string()))?;
                Ok(serde_json::from_str(&raw)?)
            }
            Err(ureq::Error::Status(status, r)) => Err(SyncError::HttpStatus {
                status,
                body: r.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Transport(t)) => Err(SyncError::Transport(t.to_string())),
        }
    }

    fn apply_headers(&self, mut req: ureq::Request) -> ureq::Request {
        req = req.set("x-anyset-user-id", &self.config.user_id);
        if let Some(tok) = &self.config.auth_token {
            req = req.set("authorization", &format!("Bearer {tok}"));
        }
        req
    }
}

/// Builds the next outbound `/sync` batch from the local SQLite outbox.
pub fn build_sync_request(
    store: &LocalStore,
    batch_limit: usize,
) -> Result<SyncRequest, StorageError> {
    Ok(SyncRequest {
        client_id: store.client_id().to_string(),
        last_seq: store.last_synced_seq()?,
        ops: store.pending_outbox(batch_limit)?,
    })
}

/// Commits a server `/sync` response atomically into `LocalStore`:
/// marks sent outbox ops as synced, projects all remote `new_ops` idempotently,
/// and advances `last_seq` inside a single SQLite transaction.
pub fn commit_sync_response(
    store: &mut LocalStore,
    sent_op_ids: &[String],
    resp: &SyncResponse,
) -> Result<ApplyRemoteResult, StorageError> {
    store.commit_sync_batch(sent_op_ids, &resp.new_ops, resp.latest_seq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use anyset_domain::Location;

    #[test]
    fn builds_and_commits_sync_batch_against_local_store() {
        let mut phone = LocalStore::open_in_memory("pixel-9").unwrap();
        let mut tablet = LocalStore::open_in_memory("tablet-1").unwrap();

        phone
            .upsert_location(&Location {
                id: "loc-gym".into(),
                name: "Commercial Gym".into(),
                kind: "commercial".into(),
                is_default: false,
                updated_at: 3000,
            })
            .unwrap();

        let req = build_sync_request(&phone, 50).unwrap();
        assert_eq!(req.ops.len(), 1);
        assert_eq!(req.last_seq, 0);

        let sent_ids: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
        let server_resp = SyncResponse {
            accepted_count: 1,
            deduped_count: 0,
            latest_seq: 1,
            new_ops: req.ops.clone(),
        };

        commit_sync_response(&mut phone, &sent_ids, &server_resp).unwrap();
        assert_eq!(phone.pending_outbox(50).unwrap().len(), 0);
        assert_eq!(phone.last_synced_seq().unwrap(), 1);

        let tablet_res = commit_sync_response(&mut tablet, &[], &server_resp).unwrap();
        assert_eq!(tablet_res.applied_count, 1);
        assert_eq!(tablet.list_locations().unwrap()[0].name, "Commercial Gym");
    }

    /// End-to-end HTTP integration test simulating our Cloudflare `UserLiftingDO` `/sync`
    /// endpoint (including Bearer token check, 1 transient 503 retry, and 2-device sync).
    #[test]
    fn http_sync_client_retries_503_and_syncs_two_devices_end_to_end() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();

        let op_log: Arc<Mutex<Vec<SyncOp>>> = Arc::new(Mutex::new(Vec::new()));
        let calls: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
        let op_log_srv = Arc::clone(&op_log);
        let calls_srv = Arc::clone(&calls);

        let server = std::thread::spawn(move || {
            // Serve 3 requests: 1) transient 503, 2) phone push succeeds, 3) tablet pull succeeds
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw_bytes = Vec::new();
                let mut chunk = [0u8; 8192];
                let mut content_len: Option<usize> = None;
                let mut body_offset: Option<usize> = None;
                loop {
                    let n = stream.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw_bytes.extend_from_slice(&chunk[..n]);
                    if body_offset.is_none() {
                        if let Some(pos) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head_str = String::from_utf8_lossy(&raw_bytes[..pos]);
                            for line in head_str.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().ok();
                                    }
                                }
                            }
                            body_offset = Some(pos + 4);
                        }
                    }
                    if let (Some(off), Some(cl)) = (body_offset, content_len) {
                        if raw_bytes.len() >= off + cl {
                            break;
                        }
                    }
                }
                let off = body_offset.unwrap();
                let head = String::from_utf8_lossy(&raw_bytes[..off]);
                let body = &raw_bytes[off..];

                assert!(
                    head.to_ascii_lowercase().contains("authorization: bearer secret-tok"),
                    "missing auth header in: {head}"
                );
                assert!(
                    head.to_ascii_lowercase().contains("x-anyset-user-id: demo-user"),
                    "missing user id header in: {head}"
                );

                let call_num = {
                    let mut c = calls_srv.lock().unwrap();
                    *c += 1;
                    *c
                };

                if call_num == 1 {
                    let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 11\r\nConnection: close\r\n\r\ntry again!!";
                    stream.write_all(resp.as_bytes()).unwrap();
                    continue;
                }

                let req: SyncRequest = serde_json::from_slice(body).unwrap();
                let mut log = op_log_srv.lock().unwrap();
                let mut accepted = 0usize;
                let mut deduped = 0usize;
                for op in req.ops {
                    if log.iter().any(|e| e.op_id == op.op_id) {
                        deduped += 1;
                    } else {
                        log.push(op);
                        accepted += 1;
                    }
                }
                let start = (req.last_seq.max(0) as usize).min(log.len());
                let new_ops = log[start..].to_vec();
                let payload = serde_json::to_string(&SyncResponse {
                    accepted_count: accepted,
                    deduped_count: deduped,
                    latest_seq: log.len() as i64,
                    new_ops,
                })
                .unwrap();

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let cfg = SyncConfig::new(format!("http://{addr}"), "demo-user").with_auth_token("secret-tok");
        let client = SyncClient::new(cfg);

        let mut phone = LocalStore::open_in_memory("pixel-9").unwrap();
        let mut tablet = LocalStore::open_in_memory("tablet-1").unwrap();

        phone
            .upsert_location(&Location {
                id: "loc-home".into(),
                name: "Home Gym".into(),
                kind: "home".into(),
                is_default: true,
                updated_at: 4000,
            })
            .unwrap();

        let report_a = client.sync_store(&mut phone, 3).unwrap();
        assert_eq!(report_a.pushed_count, 1);
        assert_eq!(report_a.accepted_count, 1);
        assert_eq!(report_a.remaining_pending, 0);
        assert_eq!(report_a.latest_seq, 1);

        let report_b = client.sync_store(&mut tablet, 2).unwrap();
        assert_eq!(report_b.pushed_count, 0);
        assert_eq!(report_b.pulled_applied_count, 1);
        assert_eq!(tablet.list_locations().unwrap()[0].name, "Home Gym");

        server.join().unwrap();
    }
}
