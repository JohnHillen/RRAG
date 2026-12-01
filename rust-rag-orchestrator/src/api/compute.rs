use crate::{
    config::AppConfig,
    ingestion::{EncoderConfigPatch, EncoderRuntimeConfig},
    llm::{normalize_docker_localhost, LlmConfigPatch, LlmRuntimeConfig},
    AppState,
};
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    sync::{Arc, RwLock},
};
use tracing::info;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeProfile {
    pub label: String,
    pub encoder: EncoderRuntimeConfig,
    #[serde(default = "default_true")]
    pub switch_llm: bool,
    pub llm: LlmRuntimeConfig,
}

impl ComputeProfile {
    pub fn default_cpu(config: &AppConfig) -> Self {
        let mut encoder = EncoderRuntimeConfig::from_app_config(config);
        encoder.embed_batch_size = env::var("CPU_EMBED_BATCH_SIZE")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&b| b > 0)
            .unwrap_or(16);
        if let Ok(u) = env::var("CPU_EMBED_URL") {
            if !u.trim().is_empty() {
                encoder.embed_base_url = normalize_docker_localhost(u.trim());
            }
        }

        let mut llm = LlmRuntimeConfig::from_app_config(config);
        if let Ok(u) = env::var("CPU_LLM_BASE_URL") {
            if !u.trim().is_empty() {
                llm.llm_base_url = normalize_docker_localhost(u.trim());
            }
        }
        if let Ok(m) = env::var("CPU_LLM_MODEL") {
            if !m.trim().is_empty() {
                llm.llm_model = m.trim().to_string();
            }
        }

        Self {
            label: "CPU Mode (Server Baseline)".to_string(),
            encoder,
            switch_llm: true,
            llm,
        }
    }

    pub fn default_gpu(config: &AppConfig) -> Self {
        let mut encoder = EncoderRuntimeConfig::from_app_config(config);
        encoder.embed_batch_size = env::var("GPU_EMBED_BATCH_SIZE")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&b| b > 0)
            .unwrap_or(64);
        encoder.embed_ollama_num_gpu = None;

        if let Ok(p) = env::var("GPU_EMBED_PROVIDER") {
            if !p.trim().is_empty() {
                encoder.apply_patch(EncoderConfigPatch {
                    embed_provider: Some(p),
                    ..Default::default()
                });
            }
        }
        if let Ok(u) = env::var("GPU_EMBED_URL") {
            if !u.trim().is_empty() {
                encoder.embed_base_url = normalize_docker_localhost(u.trim());
            }
        }
        if let Ok(k) = env::var("GPU_EMBED_API_KEY") {
            if !k.trim().is_empty() {
                encoder.embed_api_key = k;
            }
        }
        if let Ok(m) = env::var("GPU_EMBEDDING_MODEL") {
            if !m.trim().is_empty() {
                encoder.embed_model = m.trim().to_string();
            }
        }
        if let Ok(ru) = env::var("GPU_RERANK_URL") {
            if !ru.trim().is_empty() {
                encoder.rerank_url = normalize_docker_localhost(ru.trim());
            }
        }
        if let Ok(rfu) = env::var("GPU_RERANK_FAST_URL") {
            if !rfu.trim().is_empty() {
                encoder.rerank_fast_url = normalize_docker_localhost(rfu.trim());
            }
        }

        let mut llm = LlmRuntimeConfig::from_app_config(config);
        llm.ollama_num_gpu = None;
        if let Ok(p) = env::var("GPU_LLM_PROVIDER") {
            if !p.trim().is_empty() {
                llm.llm_provider = p.trim().to_string();
            }
        }
        if let Ok(u) = env::var("GPU_LLM_BASE_URL") {
            if !u.trim().is_empty() {
                llm.llm_base_url = normalize_docker_localhost(u.trim());
            }
        }
        if let Ok(k) = env::var("GPU_LLM_API_KEY") {
            if !k.trim().is_empty() {
                llm.llm_api_key = k;
            }
        }
        if let Ok(m) = env::var("GPU_LLM_MODEL") {
            if !m.trim().is_empty() {
                llm.llm_model = m.trim().to_string();
            }
        }

        Self {
            label: "GPU Mode (High-Throughput / Remote GPU)".to_string(),
            encoder,
            switch_llm: true,
            llm,
        }
    }

    pub fn to_public_json(&self) -> Value {
        json!({
            "label": self.label,
            "switch_llm": self.switch_llm,
            "encoder": self.encoder.to_public_json(),
            "llm": self.llm.to_public_json(),
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ComputeProfilePatch {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub switch_llm: Option<bool>,
    #[serde(default)]
    pub encoder: Option<EncoderConfigPatch>,
    #[serde(default)]
    pub llm: Option<LlmConfigPatch>,
}

impl ComputeProfile {
    pub fn apply_patch(&mut self, patch: ComputeProfilePatch) {
        if let Some(lbl) = patch.label {
            let t = lbl.trim();
            if !t.is_empty() {
                self.label = t.to_string();
            }
        }
        if let Some(sw) = patch.switch_llm {
            self.switch_llm = sw;
        }
        if let Some(enc_patch) = patch.encoder {
            self.encoder.apply_patch(enc_patch);
        }
        if let Some(llm_patch) = patch.llm {
            self.llm.apply_patch(llm_patch);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedComputeProfiles {
    cpu_profile: ComputeProfile,
    gpu_profile: ComputeProfile,
}

#[derive(Debug, Clone)]
pub struct ComputeRuntimeState {
    /// `"cpu"` | `"gpu"` | `"custom"`
    pub active_mode: String,
    pub cpu_profile: ComputeProfile,
    pub gpu_profile: ComputeProfile,
}

#[derive(Clone)]
pub struct ComputeManager {
    inner: Arc<RwLock<ComputeRuntimeState>>,
}

impl ComputeManager {
    pub fn new(config: &AppConfig) -> Self {
        let initial_mode = match config.compute_mode.as_str() {
            "gpu" | "metal" => "gpu".to_string(),
            _ => "cpu".to_string(),
        };
        Self {
            inner: Arc::new(RwLock::new(ComputeRuntimeState {
                active_mode: initial_mode,
                cpu_profile: ComputeProfile::default_cpu(config),
                gpu_profile: ComputeProfile::default_gpu(config),
            })),
        }
    }

    pub fn get_state(&self) -> ComputeRuntimeState {
        self.inner.read().unwrap().clone()
    }

    pub fn get_active_mode(&self) -> String {
        self.inner.read().unwrap().active_mode.clone()
    }

    pub fn set_active_mode(&self, mode: &str) {
        if let Ok(mut guard) = self.inner.write() {
            guard.active_mode = normalize_mode(mode);
        }
    }

    pub async fn persist_to_db(&self, state: &AppState) {
        let snap = self.get_state();
        let payload = PersistedComputeProfiles {
            cpu_profile: snap.cpu_profile,
            gpu_profile: snap.gpu_profile,
        };
        if let Ok(json_str) = serde_json::to_string(&payload) {
            let _ = state
                .db
                .save_system_compute_blob(&snap.active_mode, &json_str)
                .await;
        }
    }

    pub async fn restore_from_db(&self, state: &AppState) {
        if let Ok(Some(enc_cfg)) = state.db.get_system_encoder_settings().await {
            state.inference.set_full_runtime_config(enc_cfg);
        }
        if let Ok(Some((saved_mode, json_str))) = state.db.get_system_compute_blob().await {
            if let Ok(parsed) = serde_json::from_str::<PersistedComputeProfiles>(&json_str) {
                let mut guard = self.inner.write().unwrap();
                guard.active_mode = normalize_mode(&saved_mode);
                guard.cpu_profile = parsed.cpu_profile;
                guard.gpu_profile = parsed.gpu_profile;
            }
        }
    }
}

fn normalize_mode(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "cpu" => "cpu".to_string(),
        "gpu" => "gpu".to_string(),
        _ => "custom".to_string(),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct EncoderConfigUpdateRequest {
    #[serde(flatten)]
    pub patch: EncoderConfigPatch,
    /// Optional: also persist the updated Encoder configuration into `"cpu"` or `"gpu"` profile
    #[serde(default)]
    pub save_to_profile: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct EncoderProbeRequest {
    #[serde(flatten)]
    pub patch: EncoderConfigPatch,
    #[serde(default = "default_true")]
    pub test_reranker: bool,
}

#[derive(Debug, Deserialize)]
pub struct SwitchComputeModeRequest {
    /// Target mode: `"cpu"` | `"gpu"` | `"custom"`
    pub mode: String,
    /// Optional inline Encoder overrides to apply (and optionally save into the target profile)
    #[serde(default)]
    pub encoder: Option<EncoderConfigPatch>,
    /// Optional inline LLM overrides to apply (and optionally save into the target profile)
    #[serde(default)]
    pub llm: Option<LlmConfigPatch>,
    /// Override whether switching mode also switches the LLM (`None` uses the profile's `switch_llm` flag)
    #[serde(default)]
    pub switch_llm: Option<bool>,
    /// Whether inline overrides should also update the stored `cpu` / `gpu` profile (default: `true`)
    #[serde(default = "default_true")]
    pub save_overrides_to_profile: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateComputeProfilesRequest {
    #[serde(default)]
    pub cpu_profile: Option<ComputeProfilePatch>,
    #[serde(default)]
    pub gpu_profile: Option<ComputeProfilePatch>,
    /// Optional: snapshot current live Encoder + LLM settings into `"cpu"` or `"gpu"`
    #[serde(default)]
    pub capture_current_as: Option<String>,
    /// Re-apply immediately if the modified profile is currently active (default: `true`)
    #[serde(default = "default_true")]
    pub apply_if_active: bool,
}

/// Returns the currently active Encoder (Embedding + Cross-Encoder Reranker) runtime configuration (`GET /v1/encoder/config`)
pub async fn get_encoder_config_handler(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = state.inference.get_runtime_config();
    let mut out = cfg.to_public_json();
    out["active_compute_mode"] = json!(state.compute.get_active_mode());
    Json(out)
}

/// Updates the active Encoder (Embedding + Cross-Encoder Reranker) runtime configuration (`POST /v1/encoder/config`)
pub async fn update_encoder_config_handler(
    State(state): State<AppState>,
    Json(req): Json<EncoderConfigUpdateRequest>,
) -> impl IntoResponse {
    let updated = state.inference.apply_patch(req.patch);
    info!(
        "Encoder configuration updated live -> Embed: {} @ {} (model={}, dim={}, batch={}), Rerank: {}",
        updated.embed_provider,
        updated.embed_base_url,
        updated.embed_model,
        updated.embed_dim,
        updated.embed_batch_size,
        updated.rerank_provider
    );

    let (dim_synced, dim_warning) = state
        .db
        .sync_hnsw_dimension_if_empty(updated.embed_dim)
        .await
        .unwrap_or((false, None));

    let _ = state.db.save_system_encoder_settings(&updated).await;

    if let Some(target_prof) = req
        .save_to_profile
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let norm = normalize_mode(target_prof);
        {
            let mut guard = state.compute.inner.write().unwrap();
            match norm.as_str() {
                "cpu" => {
                    guard.cpu_profile.encoder = updated.clone();
                    guard.active_mode = "cpu".to_string();
                }
                "gpu" => {
                    guard.gpu_profile.encoder = updated.clone();
                    guard.active_mode = "gpu".to_string();
                }
                _ => {
                    guard.active_mode = "custom".to_string();
                }
            }
        }
        state.compute.persist_to_db(&state).await;
    }

    let mut out = updated.to_public_json();
    out["status"] = json!("updated");
    out["active_compute_mode"] = json!(state.compute.get_active_mode());
    out["hnsw_dimension_synced"] = json!(dim_synced);
    if let Some(w) = dim_warning {
        out["dimension_warning"] = json!(w);
    }
    Json(out)
}

/// Discovers models and server metadata from a candidate (or active) Encoder endpoint (`POST /v1/encoder/models`)
pub async fn discover_encoder_models_handler(
    State(state): State<AppState>,
    Json(patch): Json<EncoderConfigPatch>,
) -> impl IntoResponse {
    let mut candidate = state.inference.get_runtime_config();
    candidate.apply_patch(patch);
    let (models, device_info) = state
        .inference
        .discover_models_and_info(Some(&candidate))
        .await;
    Json(json!({
        "available_models": models,
        "device_info": device_info,
    }))
}

/// Executes a live Embedding (+ optional Reranker) probe and verifies HNSW vector dimension compatibility (`POST /v1/encoder/probe`)
pub async fn probe_encoder_handler(
    State(state): State<AppState>,
    Json(req): Json<EncoderProbeRequest>,
) -> impl IntoResponse {
    let mut candidate = state.inference.get_runtime_config();
    candidate.apply_patch(req.patch);
    let probe = state
        .inference
        .probe_encoder(Some(&candidate), req.test_reranker)
        .await;

    let mut db_warning: Option<String> = None;
    if let Some(det_dim) = probe.detected_dim {
        if let Ok((_, Some(warn_msg))) = state.db.sync_hnsw_dimension_if_empty(det_dim).await {
            db_warning = Some(warn_msg);
        }
    }

    let status = if probe.ok {
        StatusCode::OK
    } else {
        StatusCode::BAD_GATEWAY
    };
    let mut out = serde_json::to_value(&probe).unwrap_or_else(|_| json!({}));
    if let Some(w) = db_warning {
        out["db_dimension_warning"] = json!(w);
    }
    (status, Json(out))
}

/// Returns active compute mode (`cpu` | `gpu` | `custom`), active Encoder & LLM configs, and saved CPU/GPU profiles (`GET /v1/compute/mode`)
pub async fn get_compute_mode_handler(State(state): State<AppState>) -> impl IntoResponse {
    Json(build_compute_status_json(&state, None))
}

/// Switches live at runtime between `cpu` and `gpu` mode (with optional inline Encoder & LLM overrides) (`POST /v1/compute/mode`)
pub async fn switch_compute_mode_handler(
    State(state): State<AppState>,
    Json(req): Json<SwitchComputeModeRequest>,
) -> impl IntoResponse {
    let target_mode = normalize_mode(&req.mode);

    let (target_encoder, maybe_target_llm) = {
        let mut guard = state.compute.inner.write().unwrap();
        guard.active_mode = target_mode.clone();

        match target_mode.as_str() {
            "cpu" => {
                if req.save_overrides_to_profile {
                    if let Some(ref enc_p) = req.encoder {
                        guard.cpu_profile.encoder.apply_patch(enc_p.clone());
                    }
                    if let Some(ref llm_p) = req.llm {
                        guard.cpu_profile.llm.apply_patch(llm_p.clone());
                    }
                    if let Some(sw) = req.switch_llm {
                        guard.cpu_profile.switch_llm = sw;
                    }
                }
                let mut enc = guard.cpu_profile.encoder.clone();
                if !req.save_overrides_to_profile {
                    if let Some(enc_p) = req.encoder {
                        enc.apply_patch(enc_p);
                    }
                }
                let do_llm = req
                    .switch_llm
                    .unwrap_or(guard.cpu_profile.switch_llm || req.llm.is_some());
                let llm_opt = if do_llm {
                    let mut l = guard.cpu_profile.llm.clone();
                    if !req.save_overrides_to_profile {
                        if let Some(llm_p) = req.llm {
                            l.apply_patch(llm_p);
                        }
                    }
                    Some(l)
                } else {
                    None
                };
                (enc, llm_opt)
            }
            "gpu" => {
                if req.save_overrides_to_profile {
                    if let Some(ref enc_p) = req.encoder {
                        guard.gpu_profile.encoder.apply_patch(enc_p.clone());
                    }
                    if let Some(ref llm_p) = req.llm {
                        guard.gpu_profile.llm.apply_patch(llm_p.clone());
                    }
                    if let Some(sw) = req.switch_llm {
                        guard.gpu_profile.switch_llm = sw;
                    }
                }
                let mut enc = guard.gpu_profile.encoder.clone();
                if !req.save_overrides_to_profile {
                    if let Some(enc_p) = req.encoder {
                        enc.apply_patch(enc_p);
                    }
                }
                let do_llm = req
                    .switch_llm
                    .unwrap_or(guard.gpu_profile.switch_llm || req.llm.is_some());
                let llm_opt = if do_llm {
                    let mut l = guard.gpu_profile.llm.clone();
                    if !req.save_overrides_to_profile {
                        if let Some(llm_p) = req.llm {
                            l.apply_patch(llm_p);
                        }
                    }
                    Some(l)
                } else {
                    None
                };
                (enc, llm_opt)
            }
            _ => {
                let mut enc = state.inference.get_runtime_config();
                if let Some(enc_p) = req.encoder {
                    enc.apply_patch(enc_p);
                }
                let llm_opt = req.llm.map(|llm_p| {
                    let mut l = state.llm.get_runtime_config();
                    l.apply_patch(llm_p);
                    l
                });
                (enc, llm_opt)
            }
        }
    };

    let applied_enc = state.inference.set_full_runtime_config(target_encoder);
    let (_, dim_warning) = state
        .db
        .sync_hnsw_dimension_if_empty(applied_enc.embed_dim)
        .await
        .unwrap_or((false, None));
    let _ = state.db.save_system_encoder_settings(&applied_enc).await;

    if let Some(target_llm) = maybe_target_llm {
        let applied_llm = state.llm.set_full_runtime_config(target_llm);
        let _ = state.db.save_system_llm_runtime_config(&applied_llm).await;
        info!(
            "Switched compute mode -> '{}' | Encoder: {} @ {} (batch={}) | LLM: {} ({} @ {})",
            target_mode,
            applied_enc.embed_provider,
            applied_enc.embed_base_url,
            applied_enc.embed_batch_size,
            applied_llm.llm_model,
            applied_llm.llm_provider,
            applied_llm.llm_base_url
        );
    } else {
        info!(
            "Switched compute mode -> '{}' | Encoder: {} @ {} (batch={}) | LLM unchanged",
            target_mode,
            applied_enc.embed_provider,
            applied_enc.embed_base_url,
            applied_enc.embed_batch_size
        );
    }

    state.compute.persist_to_db(&state).await;
    Json(build_compute_status_json(&state, dim_warning))
}

/// Saves/edits the stored `cpu` and/or `gpu` profiles (or snapshots current live config into a profile) (`POST /v1/compute/profiles`)
pub async fn update_compute_profiles_handler(
    State(state): State<AppState>,
    Json(req): Json<UpdateComputeProfilesRequest>,
) -> impl IntoResponse {
    let cur_enc = state.inference.get_runtime_config();
    let cur_llm = state.llm.get_runtime_config();

    let (reapply_enc, reapply_llm) = {
        let mut guard = state.compute.inner.write().unwrap();

        if let Some(ref cap) = req.capture_current_as {
            match cap.trim().to_lowercase().as_str() {
                "cpu" => {
                    guard.cpu_profile.encoder = cur_enc.clone();
                    guard.cpu_profile.llm = cur_llm.clone();
                }
                "gpu" => {
                    guard.gpu_profile.encoder = cur_enc.clone();
                    guard.gpu_profile.llm = cur_llm.clone();
                }
                _ => {}
            }
        }

        if let Some(cpu_patch) = req.cpu_profile {
            guard.cpu_profile.apply_patch(cpu_patch);
        }
        if let Some(gpu_patch) = req.gpu_profile {
            guard.gpu_profile.apply_patch(gpu_patch);
        }

        if req.apply_if_active {
            match guard.active_mode.as_str() {
                "cpu" => (
                    Some(guard.cpu_profile.encoder.clone()),
                    if guard.cpu_profile.switch_llm {
                        Some(guard.cpu_profile.llm.clone())
                    } else {
                        None
                    },
                ),
                "gpu" => (
                    Some(guard.gpu_profile.encoder.clone()),
                    if guard.gpu_profile.switch_llm {
                        Some(guard.gpu_profile.llm.clone())
                    } else {
                        None
                    },
                ),
                _ => (None, None),
            }
        } else {
            (None, None)
        }
    };

    let mut dim_warning: Option<String> = None;
    if let Some(enc) = reapply_enc {
        let applied_enc = state.inference.set_full_runtime_config(enc);
        dim_warning = state
            .db
            .sync_hnsw_dimension_if_empty(applied_enc.embed_dim)
            .await
            .ok()
            .and_then(|(_, w)| w);
        let _ = state.db.save_system_encoder_settings(&applied_enc).await;
    }
    if let Some(llm) = reapply_llm {
        let applied_llm = state.llm.set_full_runtime_config(llm);
        let _ = state.db.save_system_llm_runtime_config(&applied_llm).await;
    }

    state.compute.persist_to_db(&state).await;
    let mut out = build_compute_status_json(&state, dim_warning);
    out["status"] = json!("profiles_saved");
    Json(out)
}

fn build_compute_status_json(state: &AppState, dim_warning: Option<String>) -> Value {
    let comp = state.compute.get_state();
    let active_enc = state.inference.get_runtime_config();
    let active_llm = state.llm.get_runtime_config();

    let mut out = json!({
        "active_mode": comp.active_mode,
        "active_encoder": active_enc.to_public_json(),
        "active_llm": active_llm.to_public_json(),
        "cpu_profile": comp.cpu_profile.to_public_json(),
        "gpu_profile": comp.gpu_profile.to_public_json(),
    });
    if let Some(w) = dim_warning {
        out["dimension_warning"] = json!(w);
    }
    out
}
