//! Offline-first batched op-log sync client talking to Anyset's Cloudflare Worker /
//! `UserLiftingDO` (`/sync`, `/snapshot`, `/health`) with idempotent outbox drain,
//! exponential backoff, and exact JSON schema parity.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use anyset_domain::SyncOp;
use anyset_storage::{ApplyRemoteResult, LocalStore, SYNC_PAGE_SIZE, StorageError};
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

    /// Identifies the server and user whose op log `last_seq` counts into.
    pub fn target(&self) -> String {
        format!("{}\n{}", self.base_url, self.user_id.trim())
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
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct SyncClient {
    config: SyncConfig,
    agent: ureq::Agent,
}

#[cfg(not(target_arch = "wasm32"))]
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
        store.bind_sync_target(&self.config.target())?;

        let latest_seq = loop {
            let req = build_sync_request(store, self.config.batch_limit)?;
            let sent_ids: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
            let batch_len = sent_ids.len();

            let resp = self.post_sync_with_backoff(&req, max_attempts)?;
            let apply_res = commit_sync_response(store, &sent_ids, &resp)?;

            pushed_count += batch_len;
            accepted_count += resp.accepted_count;
            deduped_count += resp.deduped_count;
            pulled_applied_count += apply_res.applied_count;

            if !needs_another_round(store, &resp)? {
                break apply_res.latest_seq;
            }
        };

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

/// Browser `fetch`-backed async HTTP sync client for `wasm32` PWA builds.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone)]
pub struct SyncClient {
    config: SyncConfig,
}

#[cfg(target_arch = "wasm32")]
impl SyncClient {
    pub fn new(config: SyncConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &SyncConfig {
        &self.config
    }

    pub async fn post_sync_async(&self, req: &SyncRequest) -> Result<SyncResponse, SyncError> {
        use wasm_bindgen::JsCast;
        use wasm_bindgen_futures::JsFuture;

        if !self.config.is_configured() {
            return Err(SyncError::NotConfigured);
        }
        let window = web_sys::window()
            .ok_or_else(|| SyncError::Transport("browser window unavailable".into()))?;
        let url = format!("{}/sync", self.config.base_url);
        let body_str = serde_json::to_string(req)?;

        let headers = web_sys::Headers::new()
            .map_err(|e| SyncError::Transport(format!("{e:?}")))?;
        let _ = headers.set("content-type", "application/json");
        let _ = headers.set("x-anyset-user-id", &self.config.user_id);
        if let Some(tok) = &self.config.auth_token {
            let _ = headers.set("authorization", &format!("Bearer {tok}"));
        }

        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_mode(web_sys::RequestMode::Cors);
        init.set_headers(&headers.into());
        init.set_body(&wasm_bindgen::JsValue::from_str(&body_str));

        let request = web_sys::Request::new_with_str_and_init(&url, &init)
            .map_err(|e| SyncError::Transport(format!("{e:?}")))?;
        let resp_val = JsFuture::from(window.fetch_with_request(&request))
            .await
            .map_err(|e| SyncError::Transport(format!("{e:?}")))?;
        let resp: web_sys::Response = resp_val
            .dyn_into()
            .map_err(|_| SyncError::Transport("invalid fetch Response".into()))?;

        let status = resp.status();
        let text_promise = resp
            .text()
            .map_err(|e| SyncError::Transport(format!("{e:?}")))?;
        let raw = JsFuture::from(text_promise)
            .await
            .map_err(|e| SyncError::Transport(format!("{e:?}")))?
            .as_string()
            .unwrap_or_default();

        if (200..300).contains(&status) {
            Ok(serde_json::from_str(&raw)?)
        } else {
            Err(SyncError::HttpStatus { status, body: raw })
        }
    }

    pub async fn post_sync_with_backoff_async(
        &self,
        req: &SyncRequest,
        max_attempts: u8,
    ) -> Result<SyncResponse, SyncError> {
        let attempts = max_attempts.max(1);
        let mut last_err = None;
        for attempt in 0..attempts {
            match self.post_sync_async(req).await {
                Ok(resp) => return Ok(resp),
                Err(e) if e.is_retryable() && attempt + 1 < attempts => {
                    last_err = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| SyncError::Transport("sync attempts exhausted".into())))
    }
}

/// Whether another `/sync` round trip is needed after committing `resp`. Each round either moves the
/// sync position by a full page or sends queued ops, so this can't loop forever.
pub fn needs_another_round(store: &LocalStore, resp: &SyncResponse) -> Result<bool, StorageError> {
    Ok(resp.new_ops.len() >= SYNC_PAGE_SIZE || !store.pending_outbox(1)?.is_empty())
}

/// Builds the next outbound `/sync` batch from the local SQLite outbox. The batch is empty while
/// the store is joining a server, so it pulls the other devices' data before sending its own.
pub fn build_sync_request(
    store: &LocalStore,
    batch_limit: usize,
) -> Result<SyncRequest, StorageError> {
    let ops = if store.is_joining()? {
        Vec::new()
    } else {
        store.pending_outbox(batch_limit.max(1))?
    };
    Ok(SyncRequest {
        client_id: store.client_id().to_string(),
        last_seq: store.last_synced_seq()?,
        ops,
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
    if resp.new_ops.len() >= SYNC_PAGE_SIZE && resp.latest_seq <= store.last_synced_seq()? {
        return Err(StorageError::SyncStalled);
    }
    if store.is_joining()? {
        store.commit_join_page(&resp.new_ops, resp.latest_seq)
    } else {
        store.commit_sync_batch(sent_op_ids, &resp.new_ops, resp.latest_seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use anyset_domain::{EquipmentConstraint, Location, LocationEquipment, WorkoutSet};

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

        // The first round only pulls.
        let join = build_sync_request(&phone, 50).unwrap();
        assert!(join.ops.is_empty());
        let empty = SyncResponse {
            accepted_count: 0,
            deduped_count: 0,
            latest_seq: 0,
            new_ops: Vec::new(),
        };
        commit_sync_response(&mut phone, &[], &empty).unwrap();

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
            // Serve 4 requests: 1) transient 503, 2) phone joins, 3) phone pushes, 4) tablet joins
            for _ in 0..4 {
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

    /// In-memory stand-in for `UserLiftingDO::syncOps`: same dedupe, paging, and echo behavior.
    #[derive(Default)]
    struct FakeServer {
        log: Vec<SyncOp>,
    }

    impl FakeServer {
        fn handle(&mut self, req: &SyncRequest) -> SyncResponse {
            let mut accepted_count = 0;
            for op in &req.ops {
                if !self.log.iter().any(|e| e.op_id == op.op_id) {
                    self.log.push(op.clone());
                    accepted_count += 1;
                }
            }
            let start = req.last_seq as usize;
            let end = self.log.len().min(start + SYNC_PAGE_SIZE);
            SyncResponse {
                accepted_count,
                deduped_count: req.ops.len() - accepted_count,
                latest_seq: end as i64,
                new_ops: self.log[start..end].to_vec(),
            }
        }

        /// One full sync. Returns how many ops could not be applied.
        fn sync(&mut self, store: &mut LocalStore) -> usize {
            let mut unapplied = 0;
            for _ in 0..50 {
                let req = build_sync_request(store, 200).unwrap();
                let sent: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
                let resp = self.handle(&req);
                unapplied += commit_sync_response(store, &sent, &resp).unwrap().unapplied_count;
                if !needs_another_round(store, &resp).unwrap() {
                    return unapplied;
                }
            }
            panic!("sync did not finish");
        }
    }

    fn device(id: &str) -> LocalStore {
        LocalStore::open_in_memory(id).unwrap()
    }

    fn gym(id: &str, name: &str) -> Location {
        Location {
            id: id.into(),
            name: name.into(),
            kind: "home".into(),
            is_default: false,
            updated_at: 1,
        }
    }

    fn dumbbells(location_id: &str, max_lb: f32) -> LocationEquipment {
        LocationEquipment {
            location_id: location_id.into(),
            equipment_id: "dumbbell_pair".into(),
            available: true,
            constraint: EquipmentConstraint::FreeWeight {
                per_hand: true,
                min_lb: 5.0,
                max_lb,
                increment_lb: 5.0,
                discrete_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        }
    }

    fn set(id: &str) -> WorkoutSet {
        serde_json::from_value(serde_json::json!({
            "id": id, "block_id": "blk", "exercise_id": "db-bench-press", "set_index": 0,
            "set_kind": "working", "actual_weight_lb": 100.0, "actual_reps": 5, "completed_at": 100
        }))
        .unwrap()
    }

    fn cap(store: &LocalStore, location_id: &str) -> Option<f32> {
        store.list_location_equipment(location_id).unwrap().first()?.constraint.max_setting_lb()
    }

    fn names(store: &LocalStore) -> Vec<String> {
        let mut out: Vec<String> =
            store.list_locations().unwrap().into_iter().map(|l| l.name).collect();
        out.sort();
        out
    }

    fn set_ids(store: &LocalStore) -> Vec<String> {
        store.list_sets_since(0).unwrap().into_iter().map(|s| s.id).collect()
    }

    /// Gives `store` a gym without queuing it, the way first-run sample data is added.
    fn add_sample_gym(store: &mut LocalStore, max_lb: f32) {
        store.upsert_location(&gym("home", "Home Gym")).unwrap();
        store.upsert_location_equipment(&dumbbells("home", max_lb)).unwrap();
        store.discard_unsent_ops(|_| true).unwrap();
    }

    #[test]
    fn new_device_takes_the_servers_data_instead_of_overwriting_it() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        add_sample_gym(&mut phone, 55.0);
        phone.upsert_location_equipment(&dumbbells("home", 80.0)).unwrap();
        server.sync(&mut phone);
        assert!(server.log.iter().any(|op| op.entity_type == "location"), "sample gym is uploaded");

        add_sample_gym(&mut tablet, 55.0);
        server.sync(&mut tablet);
        server.sync(&mut phone);
        assert_eq!(cap(&phone, "home"), Some(80.0));
        assert_eq!(cap(&tablet, "home"), Some(80.0));
    }

    #[test]
    fn gym_deleted_elsewhere_while_its_equipment_is_edited_does_not_block_sync() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        phone.upsert_location(&gym("garage", "Garage")).unwrap();
        phone.upsert_location_equipment(&dumbbells("garage", 50.0)).unwrap();
        server.sync(&mut phone);
        server.sync(&mut tablet);

        phone.delete_location("garage", 5).unwrap();
        server.sync(&mut phone);
        tablet.upsert_location_equipment(&dumbbells("garage", 60.0)).unwrap();
        server.sync(&mut tablet);
        phone.upsert_location(&gym("hotel", "Hotel")).unwrap();
        server.sync(&mut phone);
        server.sync(&mut tablet);
        assert_eq!(names(&phone), ["Hotel"]);
        assert_eq!(names(&tablet), ["Hotel"]);
    }

    #[test]
    fn device_far_behind_pulls_every_page_in_one_sync() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        for i in 0..1200 {
            phone.upsert_location(&gym(&format!("gym-{i}"), "Gym")).unwrap();
        }
        server.sync(&mut phone);
        assert!(phone.pending_outbox(1).unwrap().is_empty());
        server.sync(&mut tablet);
        assert_eq!(tablet.list_locations().unwrap().len(), 1200);
        assert!(tablet.pending_outbox(1).unwrap().is_empty(), "pulled rows are not sent back");
    }

    #[test]
    fn renames_and_set_deletes_reach_other_devices_whenever_they_sync() {
        for synced_first in [true, false] {
            let (mut phone, mut tablet, mut server) =
                (device("a"), device("b"), FakeServer::default());
            phone.upsert_location(&gym("garage", "Old")).unwrap();
            phone.upsert_location_equipment(&dumbbells("garage", 50.0)).unwrap();
            phone.upsert_workout_set(&set("s1"), 100).unwrap();
            if synced_first {
                server.sync(&mut phone);
                server.sync(&mut tablet);
            }
            phone.rename_location("garage", "New", 2).unwrap();
            phone.delete_workout_set("s1", 101).unwrap();
            server.sync(&mut phone);
            server.sync(&mut tablet);
            for store in [&phone, &tablet] {
                assert_eq!(names(store), ["New"]);
                assert_eq!(cap(store, "garage"), Some(50.0), "renaming keeps the equipment");
                assert!(set_ids(store).is_empty());
            }
        }
    }

    #[test]
    fn local_change_made_during_a_sync_is_not_undone() {
        let (mut phone, mut server) = (device("a"), FakeServer::default());
        server.sync(&mut phone);
        phone.upsert_location(&gym("garage", "Old")).unwrap();
        let req = build_sync_request(&phone, 200).unwrap();
        let sent: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
        let resp = server.handle(&req);

        phone.rename_location("garage", "New", 2).unwrap();
        commit_sync_response(&mut phone, &sent, &resp).unwrap();
        assert_eq!(names(&phone), ["New"]);
        assert!(needs_another_round(&phone, &resp).unwrap());
    }

    #[test]
    fn switching_servers_sends_history_and_keeps_what_the_new_server_has() {
        let (mut phone, mut tablet) = (device("a"), device("b"));
        let (mut one, mut two) = (FakeServer::default(), FakeServer::default());
        phone.bind_sync_target("one").unwrap();
        phone.upsert_location(&gym("home", "From phone")).unwrap();
        phone.upsert_workout_set(&set("phone-set"), 100).unwrap();
        one.sync(&mut phone);

        tablet.upsert_location(&gym("home", "From tablet")).unwrap();
        tablet.upsert_workout_set(&set("tablet-set"), 100).unwrap();
        two.sync(&mut tablet);

        assert!(phone.bind_sync_target("two").unwrap());
        assert!(!phone.bind_sync_target("two").unwrap());
        two.sync(&mut phone);
        two.sync(&mut tablet);
        for store in [&phone, &tablet] {
            assert_eq!(names(store), ["From tablet"]);
            let mut ids = set_ids(store);
            ids.sort();
            assert_eq!(ids, ["phone-set", "tablet-set"]);
        }
    }

    #[test]
    fn store_synced_by_an_older_version_keeps_its_position() {
        let (mut phone, mut server) = (device("a"), FakeServer::default());
        phone.upsert_location(&gym("home", "Home")).unwrap();
        // Older versions recorded only `last_seq`.
        let sent: Vec<String> =
            phone.pending_outbox(10).unwrap().into_iter().map(|o| o.op_id).collect();
        phone.mark_outbox_synced(&sent, 1).unwrap();
        server.log.push(SyncOp::new("a", "future_type", "upsert", "{}".into(), 1));

        assert!(!phone.is_joining().unwrap());
        phone.adopt_sync_target("one").unwrap();
        assert!(!phone.bind_sync_target("one").unwrap());
        server.sync(&mut phone);
        assert_eq!(server.log.len(), 1, "nothing is sent twice");
    }

    #[test]
    fn equipment_edit_waiting_before_a_join_is_sent_after_its_gym() {
        let (mut phone, mut tablet) = (device("a"), device("b"));
        let (mut one, mut two) = (FakeServer::default(), FakeServer::default());
        phone.bind_sync_target("one").unwrap();
        phone.upsert_location(&gym("garage", "Garage")).unwrap();
        phone.upsert_location_equipment(&dumbbells("garage", 70.0)).unwrap();
        one.sync(&mut phone);
        phone.upsert_location_equipment(&dumbbells("garage", 75.0)).unwrap();

        phone.bind_sync_target("two").unwrap();
        two.sync(&mut phone);
        two.sync(&mut tablet);
        assert_eq!(cap(&tablet, "garage"), Some(75.0));
    }

    #[test]
    fn leaving_a_half_finished_join_drops_what_it_queued_but_not_the_users_changes() {
        let (mut phone, mut tablet) = (device("a"), device("b"));
        let (mut wrong, mut right) = (FakeServer::default(), FakeServer::default());
        add_sample_gym(&mut phone, 80.0);
        phone.upsert_workout_set(&set("old"), 100).unwrap();
        right.sync(&mut phone);

        add_sample_gym(&mut tablet, 55.0);
        tablet.upsert_workout_set(&set("new"), 100).unwrap();
        tablet.bind_sync_target("wrong").unwrap();
        let resp = wrong.handle(&build_sync_request(&tablet, 200).unwrap());
        commit_sync_response(&mut tablet, &[], &resp).unwrap();
        assert!(tablet.pending_outbox(10).unwrap().len() > 1, "the join queued the sample gym");

        tablet.bind_sync_target("right").unwrap();
        right.sync(&mut tablet);
        right.sync(&mut phone);
        for store in [&phone, &tablet] {
            assert_eq!(cap(store, "home"), Some(80.0));
            assert_eq!(set_ids(store).len(), 2);
        }
    }

    #[test]
    fn gym_deleted_elsewhere_while_it_is_renamed_ends_up_the_same_everywhere() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        phone.upsert_location(&gym("garage", "Garage")).unwrap();
        phone.upsert_location_equipment(&dumbbells("garage", 50.0)).unwrap();
        server.sync(&mut phone);
        server.sync(&mut tablet);
        phone.delete_location("garage", 5).unwrap();
        server.sync(&mut phone);

        let req = build_sync_request(&tablet, 200).unwrap();
        tablet.rename_location("garage", "Home Garage", 6).unwrap();
        let resp = server.handle(&req);
        commit_sync_response(&mut tablet, &[], &resp).unwrap();
        server.sync(&mut tablet);
        server.sync(&mut phone);
        for store in [&phone, &tablet] {
            assert_eq!(names(store), ["Home Garage"]);
            assert_eq!(cap(store, "garage"), None);
        }
    }

    fn workout(name: &str, updated_at: i64) -> anyset_domain::CustomWorkout {
        serde_json::from_value(serde_json::json!({
            "id": "cw", "name": name, "blocks": [], "created_at": 1, "updated_at": updated_at
        }))
        .unwrap()
    }

    fn workout_names(store: &LocalStore) -> Vec<String> {
        store.list_custom_workouts().unwrap().into_iter().map(|w| w.name).collect()
    }

    #[test]
    fn custom_workout_edited_then_deleted_elsewhere_ends_up_the_same_everywhere() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        phone.upsert_custom_workout(&workout("First", 1000)).unwrap();
        server.sync(&mut phone);
        server.sync(&mut tablet);
        phone.upsert_custom_workout(&workout("Phone", 2000)).unwrap();
        phone.delete_custom_workout("cw", 2001).unwrap();
        server.sync(&mut phone);

        let req = build_sync_request(&tablet, 200).unwrap();
        tablet.upsert_custom_workout(&workout("Tablet", 1500)).unwrap();
        let resp = server.handle(&req);
        commit_sync_response(&mut tablet, &[], &resp).unwrap();
        server.sync(&mut tablet);
        server.sync(&mut phone);
        assert_eq!(workout_names(&phone), ["Tablet"]);
        assert_eq!(workout_names(&tablet), ["Tablet"]);
    }

    #[test]
    fn joining_a_server_with_an_older_custom_workout_sends_the_newer_one() {
        let (mut phone, mut tablet) = (device("a"), device("b"));
        let (mut one, mut two) = (FakeServer::default(), FakeServer::default());
        phone.bind_sync_target("one").unwrap();
        phone.upsert_custom_workout(&workout("Newer", 2000)).unwrap();
        one.sync(&mut phone);
        tablet.upsert_custom_workout(&workout("Older", 1000)).unwrap();
        two.sync(&mut tablet);

        phone.bind_sync_target("two").unwrap();
        two.sync(&mut phone);
        two.sync(&mut tablet);
        assert_eq!(workout_names(&phone), ["Newer"]);
        assert_eq!(workout_names(&tablet), ["Newer"]);
    }

    #[test]
    fn older_ops_in_the_first_page_do_not_undo_a_change_sent_with_it() {
        let (mut phone, mut tablet, mut server) = (device("a"), device("b"), FakeServer::default());
        phone.upsert_location(&gym("garage", "Old")).unwrap();
        server.sync(&mut phone);
        server.sync(&mut tablet);
        for i in 0..600 {
            phone.rename_location("garage", &format!("Phone {i}"), 2).unwrap();
        }
        server.sync(&mut phone);

        tablet.rename_location("garage", "Tablet", 3).unwrap();
        let req = build_sync_request(&tablet, 200).unwrap();
        let sent: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
        let resp = server.handle(&req);
        commit_sync_response(&mut tablet, &sent, &resp).unwrap();
        assert_eq!(names(&tablet), ["Tablet"]);
        assert!(tablet.pending_outbox(1).unwrap().is_empty());
    }

    #[test]
    fn full_page_that_does_not_move_the_position_is_an_error() {
        let mut phone = device("a");
        let ops = (0..SYNC_PAGE_SIZE)
            .map(|_| SyncOp::new("b", "future_type", "upsert", "{}".into(), 1))
            .collect();
        let resp =
            SyncResponse { accepted_count: 0, deduped_count: 0, latest_seq: 0, new_ops: ops };
        assert!(matches!(
            commit_sync_response(&mut phone, &[], &resp),
            Err(StorageError::SyncStalled)
        ));
    }
}
