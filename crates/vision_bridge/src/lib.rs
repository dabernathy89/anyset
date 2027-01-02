//! Gym equipment vision bridge talking to Anyset's Cloudflare Worker `/vision/scan`
//! (`gemini-decision-2` batched `noul` + `choice` zero-output-token pass) plus
//! precision-recall evaluation helpers.

use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Maximum single frame size accepted before upload (6 MiB raw).
pub const MAX_FRAME_BYTES: usize = 6 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum VisionError {
    #[error("vision endpoint URL is not configured")]
    NotConfigured,
    #[error("no valid image frames selected")]
    EmptyFrames,
    #[error("frame exceeds 6 MiB limit ({0} bytes)")]
    FrameTooLarge(usize),
    #[error("unsupported image format (expected JPEG, PNG, or WebP)")]
    UnsupportedFormat,
    #[error("http status {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("network transport error: {0}")]
    Transport(String),
    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanFrameInput {
    pub mime_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisionScanRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_id: Option<String>,
    pub frames: Vec<ScanFrameInput>,
    #[serde(default)]
    pub store_for_eval: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentEstimate {
    pub choice: String,
    pub confidence: f32,
    #[serde(default)]
    pub probabilities: HashMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DumbbellCapEstimate {
    pub tier_id: String,
    pub estimated_max_per_hand_lb: Option<f32>,
    pub confidence: f32,
    pub prefill: bool,
    #[serde(default)]
    pub probabilities: HashMap<String, f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquipmentDetection {
    pub equipment_id: String,
    pub label: String,
    pub category: String,
    pub probability: f32,
    pub confidence: f32,
    pub tier: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisionScanResponse {
    pub model: String,
    pub latency_ms: u64,
    pub frame_count: usize,
    pub environment_class: Option<EnvironmentEstimate>,
    pub dumbbell_cap: Option<DumbbellCapEstimate>,
    #[serde(default)]
    pub auto_added: Vec<EquipmentDetection>,
    #[serde(default)]
    pub verify: Vec<EquipmentDetection>,
    #[serde(default)]
    pub not_seen: Vec<EquipmentDetection>,
}

/// Evaluation metrics comparing model predictions against user-confirmed ground truth.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanEvalSummary {
    pub model: String,
    pub latency_ms: u64,
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    pub precision: f32,
    pub recall: f32,
}

pub fn evaluate_scan(resp: &VisionScanResponse, confirmed_ids: &HashSet<String>) -> ScanEvalSummary {
    let predicted_auto: HashSet<&str> = resp
        .auto_added
        .iter()
        .map(|d| d.equipment_id.as_str())
        .collect();
    let confirmed_ref: HashSet<&str> = confirmed_ids.iter().map(String::as_str).collect();

    let tp = predicted_auto.intersection(&confirmed_ref).count();
    let fp = predicted_auto.difference(&confirmed_ref).count();
    let fn_count = confirmed_ref.difference(&predicted_auto).count();

    let precision = if tp + fp == 0 {
        1.0
    } else {
        tp as f32 / (tp + fp) as f32
    };
    let recall = if tp + fn_count == 0 {
        1.0
    } else {
        tp as f32 / (tp + fn_count) as f32
    };

    ScanEvalSummary {
        model: resp.model.clone(),
        latency_ms: resp.latency_ms,
        true_positives: tp,
        false_positives: fp,
        false_negatives: fn_count,
        precision,
        recall,
    }
}

/// Detects MIME type from magic bytes (falling back to MIME hint) and base64-encodes a frame.
pub fn encode_frame_bytes(
    bytes: &[u8],
    mime_hint: Option<&str>,
) -> Result<ScanFrameInput, VisionError> {
    if bytes.is_empty() {
        return Err(VisionError::EmptyFrames);
    }
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(VisionError::FrameTooLarge(bytes.len()));
    }

    let mime = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        match mime_hint.unwrap_or_default() {
            "image/jpeg" | "image/jpg" => "image/jpeg",
            "image/png" => "image/png",
            "image/webp" => "image/webp",
            _ => return Err(VisionError::UnsupportedFormat),
        }
    };

    Ok(ScanFrameInput {
        mime_type: mime.to_string(),
        data_base64: BASE64.encode(bytes),
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct VisionClient {
    base_url: String,
    user_id: String,
    auth_token: Option<String>,
    agent: ureq::Agent,
}

#[cfg(not(target_arch = "wasm32"))]
impl VisionClient {
    pub fn new(
        base_url: impl Into<String>,
        user_id: impl Into<String>,
        auth_token: Option<String>,
    ) -> Self {
        let timeout = Duration::from_secs(30);
        let agent = ureq::AgentBuilder::new()
            .user_agent("Anyset/0.1")
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .build();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            user_id: user_id.into(),
            auth_token: auth_token.filter(|t| !t.trim().is_empty()),
            agent,
        }
    }

    pub fn scan_gym(&self, req: &VisionScanRequest) -> Result<VisionScanResponse, VisionError> {
        if self.base_url.trim().is_empty() {
            return Err(VisionError::NotConfigured);
        }
        if req.frames.is_empty() {
            return Err(VisionError::EmptyFrames);
        }

        let url = format!("{}/vision/scan", self.base_url);
        let mut http = self
            .agent
            .post(&url)
            .set("content-type", "application/json")
            .set("x-anyset-user-id", &self.user_id);
        if let Some(tok) = &self.auth_token {
            http = http.set("authorization", &format!("Bearer {tok}"));
        }

        let body = serde_json::to_value(req)?;
        match http.send_json(body) {
            Ok(resp) => {
                let raw = resp
                    .into_string()
                    .map_err(|e| VisionError::Transport(e.to_string()))?;
                Ok(serde_json::from_str(&raw)?)
            }
            Err(ureq::Error::Status(status, r)) => Err(VisionError::HttpStatus {
                status,
                body: r.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Transport(t)) => Err(VisionError::Transport(t.to_string())),
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone)]
pub struct VisionClient {
    base_url: String,
    user_id: String,
    auth_token: Option<String>,
}

#[cfg(target_arch = "wasm32")]
impl VisionClient {
    pub fn new(
        base_url: impl Into<String>,
        user_id: impl Into<String>,
        auth_token: Option<String>,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            user_id: user_id.into(),
            auth_token: auth_token.filter(|t| !t.trim().is_empty()),
        }
    }

    pub async fn scan_gym_async(
        &self,
        req: &VisionScanRequest,
    ) -> Result<VisionScanResponse, VisionError> {
        use wasm_bindgen::JsCast;
        use wasm_bindgen_futures::JsFuture;

        if self.base_url.trim().is_empty() {
            return Err(VisionError::NotConfigured);
        }
        if req.frames.is_empty() {
            return Err(VisionError::EmptyFrames);
        }
        let window = web_sys::window()
            .ok_or_else(|| VisionError::Transport("browser window unavailable".into()))?;
        let url = format!("{}/vision/scan", self.base_url);
        let body_str = serde_json::to_string(req)?;

        let headers = web_sys::Headers::new()
            .map_err(|e| VisionError::Transport(format!("{e:?}")))?;
        let _ = headers.set("content-type", "application/json");
        let _ = headers.set("x-anyset-user-id", &self.user_id);
        if let Some(tok) = &self.auth_token {
            let _ = headers.set("authorization", &format!("Bearer {tok}"));
        }

        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_mode(web_sys::RequestMode::Cors);
        init.set_headers(&headers.into());
        init.set_body(&wasm_bindgen::JsValue::from_str(&body_str));

        let request = web_sys::Request::new_with_str_and_init(&url, &init)
            .map_err(|e| VisionError::Transport(format!("{e:?}")))?;
        let resp_val = JsFuture::from(window.fetch_with_request(&request))
            .await
            .map_err(|e| VisionError::Transport(format!("{e:?}")))?;
        let resp: web_sys::Response = resp_val
            .dyn_into()
            .map_err(|_| VisionError::Transport("invalid fetch Response".into()))?;

        let status = resp.status();
        let text_promise = resp
            .text()
            .map_err(|e| VisionError::Transport(format!("{e:?}")))?;
        let raw = JsFuture::from(text_promise)
            .await
            .map_err(|e| VisionError::Transport(format!("{e:?}")))?
            .as_string()
            .unwrap_or_default();

        if (200..300).contains(&status) {
            Ok(serde_json::from_str(&raw)?)
        } else {
            Err(VisionError::HttpStatus { status, body: raw })
        }
    }
}

/// Deterministic offline sample response matching real `gemini-decision-2` output shape
/// so the 3-tier review flow can be exercised even without a deployed Worker.
pub fn sample_offline_scan() -> VisionScanResponse {
    VisionScanResponse {
        model: "gemini-decision-2 (offline demo)".into(),
        latency_ms: 420,
        frame_count: 1,
        environment_class: Some(EnvironmentEstimate {
            choice: "home_gym".into(),
            confidence: 0.91,
            probabilities: HashMap::new(),
        }),
        dumbbell_cap: Some(DumbbellCapEstimate {
            tier_id: "up_to_55lb".into(),
            estimated_max_per_hand_lb: Some(55.0),
            confidence: 0.78,
            prefill: true,
            probabilities: HashMap::new(),
        }),
        auto_added: vec![
            EquipmentDetection {
                equipment_id: "dumbbell_pair".into(),
                label: "Dumbbells".into(),
                category: "free_weights".into(),
                probability: 0.96,
                confidence: 0.96,
                tier: "auto_added".into(),
            },
            EquipmentDetection {
                equipment_id: "adjustable_bench".into(),
                label: "Adjustable Bench".into(),
                category: "racks_benches".into(),
                probability: 0.92,
                confidence: 0.92,
                tier: "auto_added".into(),
            },
            EquipmentDetection {
                equipment_id: "cable_stack".into(),
                label: "Cable Stack / Functional Trainer".into(),
                category: "cables_machines".into(),
                probability: 0.89,
                confidence: 0.89,
                tier: "auto_added".into(),
            },
        ],
        verify: vec![
            EquipmentDetection {
                equipment_id: "kettlebells".into(),
                label: "Kettlebells".into(),
                category: "free_weights".into(),
                probability: 0.64,
                confidence: 0.64,
                tier: "verify".into(),
            },
            EquipmentDetection {
                equipment_id: "resistance_bands".into(),
                label: "Resistance Bands".into(),
                category: "bands_accessories".into(),
                probability: 0.51,
                confidence: 0.51,
                tier: "verify".into(),
            },
        ],
        not_seen: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn encodes_jpeg_and_evaluates_scan_precision_recall() {
        let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        let frame = encode_frame_bytes(&fake_jpeg, None).unwrap();
        assert_eq!(frame.mime_type, "image/jpeg");
        assert!(!frame.data_base64.is_empty());

        let demo = sample_offline_scan();
        let confirmed: HashSet<String> = ["dumbbell_pair", "adjustable_bench", "kettlebells"]
            .into_iter()
            .map(String::from)
            .collect();
        let eval = evaluate_scan(&demo, &confirmed);
        assert_eq!(eval.true_positives, 2);
        assert_eq!(eval.false_positives, 1); // cable_stack unchecked
        assert_eq!(eval.false_negatives, 1); // kettlebells promoted from verify
        assert!((eval.precision - (2.0 / 3.0)).abs() < 0.01);
        assert!((eval.recall - (2.0 / 3.0)).abs() < 0.01);
    }

    #[test]
    fn vision_client_posts_frames_and_parses_decision_2_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            let mut cl: Option<usize> = None;
            let mut off: Option<usize> = None;
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if off.is_none() {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..pos]);
                        for line in head.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("content-length") {
                                    cl = v.trim().parse().ok();
                                }
                            }
                        }
                        off = Some(pos + 4);
                    }
                }
                if let (Some(o), Some(c)) = (off, cl) {
                    if raw.len() >= o + c {
                        break;
                    }
                }
            }
            let body = &raw[off.unwrap()..];
            let req: VisionScanRequest = serde_json::from_slice(body).unwrap();
            assert_eq!(req.frames.len(), 1);
            assert!(!req.store_for_eval);

            let resp_json = serde_json::to_string(&sample_offline_scan()).unwrap();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_json.len(),
                resp_json
            );
            stream.write_all(http.as_bytes()).unwrap();
        });

        let client = VisionClient::new(format!("http://{addr}"), "demo-user", Some("tok-1".into()));
        let frame = encode_frame_bytes(&[0xFF, 0xD8, 0xFF, 0xE0], None).unwrap();
        let res = client
            .scan_gym(&VisionScanRequest {
                location_id: Some("loc-home".into()),
                frames: vec![frame],
                store_for_eval: false,
            })
            .unwrap();
        srv.join().unwrap();

        assert_eq!(res.auto_added.len(), 3);
        assert_eq!(res.verify.len(), 2);
        assert_eq!(
            res.dumbbell_cap.unwrap().estimated_max_per_hand_lb,
            Some(55.0)
        );
    }
}
