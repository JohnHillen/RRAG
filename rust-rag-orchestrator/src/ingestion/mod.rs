pub mod attachments;
pub mod chunker;
pub mod documents;
pub mod pdf;
pub mod pdf_layout;
pub mod pipelines;
pub mod xml;

use crate::config::AppConfig;
use crate::db::RetrievedChunk;
use crate::llm::normalize_docker_localhost;
use anyhow::{Context, Result};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderRuntimeConfig {
    /// `"tei"` | `"openai_compatible"` | `"ollama"` | `"auto"`
    pub embed_provider: String,
    pub embed_base_url: String,
    #[serde(default)]
    pub embed_api_key: String,
    pub embed_model: String,
    pub embed_dim: usize,
    pub embed_batch_size: usize,
    /// Optional Ollama GPU layer count for `/api/embed` (`0` = CPU, `> 0` = GPU layers, `None` = default)
    #[serde(default)]
    pub embed_ollama_num_gpu: Option<i32>,
    /// `"tei"` | `"openai_compatible"` | `"auto"` | `"none"`
    pub rerank_provider: String,
    pub rerank_url: String,
    pub rerank_fast_url: String,
    #[serde(default)]
    pub rerank_api_key: String,
    pub reranker_model: String,
    pub reranker_fast_model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EncoderConfigPatch {
    #[serde(default)]
    pub embed_provider: Option<String>,
    #[serde(default)]
    pub embed_base_url: Option<String>,
    #[serde(default)]
    pub embed_api_key: Option<String>,
    #[serde(default)]
    pub embed_model: Option<String>,
    #[serde(default)]
    pub embed_dim: Option<usize>,
    #[serde(default)]
    pub embed_batch_size: Option<usize>,
    #[serde(default)]
    pub embed_ollama_num_gpu: Option<i32>,
    #[serde(default)]
    pub rerank_provider: Option<String>,
    #[serde(default)]
    pub rerank_url: Option<String>,
    #[serde(default)]
    pub rerank_fast_url: Option<String>,
    #[serde(default)]
    pub rerank_api_key: Option<String>,
    #[serde(default)]
    pub reranker_model: Option<String>,
    #[serde(default)]
    pub reranker_fast_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderProbeResult {
    pub ok: bool,
    pub resolved_embed_provider: String,
    pub embed_base_url: String,
    pub embed_model: String,
    pub embed_latency_ms: u64,
    pub detected_dim: Option<usize>,
    pub configured_dim: usize,
    pub dim_matches: bool,
    pub device_info: Option<String>,
    pub available_models: Vec<String>,
    pub rerank_tested: bool,
    pub rerank_ok: Option<bool>,
    pub rerank_latency_ms: Option<u64>,
    pub error: Option<String>,
}

impl EncoderRuntimeConfig {
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self {
            embed_provider: normalize_embed_provider(&config.embed_provider),
            embed_base_url: normalize_docker_localhost(&config.tei_embed_url),
            embed_api_key: config.embed_api_key.clone(),
            embed_model: config.embedding_model.clone(),
            embed_dim: config.embedding_dim.max(1),
            embed_batch_size: config.embed_batch_size.clamp(1, 512),
            embed_ollama_num_gpu: config.ollama_num_gpu,
            rerank_provider: normalize_rerank_provider(&config.rerank_provider),
            rerank_url: normalize_docker_localhost(&config.tei_rerank_url),
            rerank_fast_url: normalize_docker_localhost(&config.tei_rerank_fast_url),
            rerank_api_key: config.rerank_api_key.clone(),
            reranker_model: config.reranker_model.clone(),
            reranker_fast_model: config.reranker_fast_model.clone(),
        }
    }

    pub fn apply_patch(&mut self, patch: EncoderConfigPatch) {
        if let Some(p) = patch.embed_provider {
            let t = p.trim();
            if !t.is_empty() {
                self.embed_provider = normalize_embed_provider(t);
            }
        }
        if let Some(u) = patch.embed_base_url {
            let t = u.trim();
            if !t.is_empty() {
                self.embed_base_url = normalize_docker_localhost(t);
            }
        }
        if let Some(k) = patch.embed_api_key {
            if k == "__CLEAR__" {
                self.embed_api_key.clear();
            } else if !k.is_empty() {
                self.embed_api_key = k;
            }
        }
        if let Some(m) = patch.embed_model {
            let t = m.trim();
            if !t.is_empty() {
                self.embed_model = t.to_string();
            }
        }
        if let Some(d) = patch.embed_dim {
            if d > 0 {
                self.embed_dim = d;
            }
        }
        if let Some(bs) = patch.embed_batch_size {
            if bs > 0 {
                self.embed_batch_size = bs.clamp(1, 512);
            }
        }
        if let Some(ng) = patch.embed_ollama_num_gpu {
            if ng < 0 {
                self.embed_ollama_num_gpu = None;
            } else {
                self.embed_ollama_num_gpu = Some(ng);
            }
        }
        if let Some(rp) = patch.rerank_provider {
            let t = rp.trim();
            if !t.is_empty() {
                self.rerank_provider = normalize_rerank_provider(t);
            }
        }
        if let Some(ru) = patch.rerank_url {
            let t = ru.trim();
            if !t.is_empty() {
                self.rerank_url = normalize_docker_localhost(t);
            }
        }
        if let Some(rfu) = patch.rerank_fast_url {
            let t = rfu.trim();
            if !t.is_empty() {
                self.rerank_fast_url = normalize_docker_localhost(t);
            }
        }
        if let Some(rk) = patch.rerank_api_key {
            if rk == "__CLEAR__" {
                self.rerank_api_key.clear();
            } else if !rk.is_empty() {
                self.rerank_api_key = rk;
            }
        }
        if let Some(rm) = patch.reranker_model {
            let t = rm.trim();
            if !t.is_empty() {
                self.reranker_model = t.to_string();
            }
        }
        if let Some(rfm) = patch.reranker_fast_model {
            let t = rfm.trim();
            if !t.is_empty() {
                self.reranker_fast_model = t.to_string();
            }
        }
    }

    pub fn to_public_json(&self) -> Value {
        json!({
            "embed_provider": self.embed_provider,
            "embed_base_url": self.embed_base_url,
            "has_embed_api_key": !self.embed_api_key.is_empty(),
            "embed_model": self.embed_model,
            "embed_dim": self.embed_dim,
            "embed_batch_size": self.embed_batch_size,
            "embed_ollama_num_gpu": self.embed_ollama_num_gpu,
            "rerank_provider": self.rerank_provider,
            "rerank_url": self.rerank_url,
            "rerank_fast_url": self.rerank_fast_url,
            "has_rerank_api_key": !self.rerank_api_key.is_empty(),
            "reranker_model": self.reranker_model,
            "reranker_fast_model": self.reranker_fast_model,
        })
    }
}

fn normalize_embed_provider(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "openai" | "openai_compatible" | "vllm" | "infinity" | "jina" | "voyage" => {
            "openai_compatible".to_string()
        }
        "ollama" => "ollama".to_string(),
        "auto" => "auto".to_string(),
        _ => "tei".to_string(),
    }
}

fn normalize_rerank_provider(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "openai" | "openai_compatible" | "cohere" | "cohere_compatible" | "jina" | "vllm" => {
            "openai_compatible".to_string()
        }
        "none" | "off" | "disabled" => "none".to_string(),
        "auto" => "auto".to_string(),
        _ => "tei".to_string(),
    }
}

fn detect_embed_provider_from_url(url: &str) -> &'static str {
    let lower = url.trim().to_lowercase();
    if lower.contains(":11434") || lower.contains(":11435") || lower.contains("/api/embed") {
        "ollama"
    } else if lower.ends_with("/v1")
        || lower.ends_with("/v1/")
        || lower.ends_with("/openai")
        || lower.ends_with("/embeddings")
        || lower.contains("api.openai.com")
        || lower.contains("googleapis.com")
        || lower.contains("openrouter.ai")
        || lower.contains("jina.ai")
        || lower.contains("voyageai.com")
        || lower.contains("mistral.ai")
        || lower.contains("together.xyz")
        || lower.contains("fireworks.ai")
        || lower.contains("cohere.com")
    {
        "openai_compatible"
    } else {
        "tei"
    }
}

fn detect_rerank_provider_from_url(url: &str) -> &'static str {
    let lower = url.trim().to_lowercase();
    if lower.contains("cohere.com")
        || lower.contains("jina.ai")
        || lower.contains("voyageai.com")
        || lower.contains("/v1")
    {
        "openai_compatible"
    } else {
        "tei"
    }
}

#[derive(Clone)]
pub struct InferenceClient {
    pub(crate) http: Client,
    pub(crate) config: AppConfig,
    pub(crate) runtime_cfg: Arc<RwLock<EncoderRuntimeConfig>>,
}

#[derive(Debug, Clone)]
struct ParsedRerankItem {
    index: usize,
    score: f64,
}

impl InferenceClient {
    pub fn new(http: Client, config: AppConfig) -> Self {
        let initial_cfg = EncoderRuntimeConfig::from_app_config(&config);
        Self {
            http,
            config,
            runtime_cfg: Arc::new(RwLock::new(initial_cfg)),
        }
    }

    pub fn get_runtime_config(&self) -> EncoderRuntimeConfig {
        self.runtime_cfg
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|_| EncoderRuntimeConfig::from_app_config(&self.config))
    }

    pub fn set_full_runtime_config(&self, mut next: EncoderRuntimeConfig) -> EncoderRuntimeConfig {
        next.embed_provider = normalize_embed_provider(&next.embed_provider);
        next.rerank_provider = normalize_rerank_provider(&next.rerank_provider);
        if !next.embed_base_url.trim().is_empty() {
            next.embed_base_url = normalize_docker_localhost(next.embed_base_url.trim());
        }
        if !next.rerank_url.trim().is_empty() {
            next.rerank_url = normalize_docker_localhost(next.rerank_url.trim());
        }
        if !next.rerank_fast_url.trim().is_empty() {
            next.rerank_fast_url = normalize_docker_localhost(next.rerank_fast_url.trim());
        }
        next.embed_dim = next.embed_dim.max(1);
        next.embed_batch_size = next.embed_batch_size.clamp(1, 512);

        let mut guard = self.runtime_cfg.write().unwrap();
        if next.embed_api_key.is_empty() && !guard.embed_api_key.is_empty() {
            next.embed_api_key = guard.embed_api_key.clone();
        }
        if next.rerank_api_key.is_empty() && !guard.rerank_api_key.is_empty() {
            next.rerank_api_key = guard.rerank_api_key.clone();
        }
        *guard = next.clone();
        next
    }

    pub fn apply_patch(&self, patch: EncoderConfigPatch) -> EncoderRuntimeConfig {
        let mut guard = self.runtime_cfg.write().unwrap();
        guard.apply_patch(patch);
        guard.clone()
    }

    pub fn get_embed_url(&self) -> String {
        self.get_runtime_config().embed_base_url
    }

    /// Updates the embedding endpoint URL directly (used e.g. by RunPod tunnel activation/teardown).
    pub fn set_embed_url(&self, url: String) {
        if let Ok(mut guard) = self.runtime_cfg.write() {
            let normalized = normalize_docker_localhost(url.trim());
            if normalized.contains(":18081") {
                guard.embed_provider = "tei".to_string();
                guard.embed_batch_size = 64;
            } else if normalized == normalize_docker_localhost(&self.config.tei_embed_url) {
                guard.embed_provider = normalize_embed_provider(&self.config.embed_provider);
                guard.embed_batch_size = self.config.embed_batch_size.clamp(1, 512);
            }
            guard.embed_base_url = normalized;
        }
    }

    /// Generates dense vector embeddings for a slice of texts using the currently active `EncoderRuntimeConfig`.
    /// Sorts texts by length before batching (and restores original order afterward) to minimize sequence-padding overhead.
    pub async fn embed_texts(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let cfg = self.get_runtime_config();
        self.embed_texts_with_config(texts, &cfg).await
    }

    /// Generates dense vector embeddings using an explicit `EncoderRuntimeConfig` (supports TEI, OpenAI-compatible `/v1/embeddings`, and Ollama `/api/embed`).
    pub async fn embed_texts_with_config(
        &self,
        texts: &[String],
        cfg: &EncoderRuntimeConfig,
    ) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        let mut indexed: Vec<(usize, &String)> = texts.iter().enumerate().collect();
        indexed.sort_by_key(|(_, s)| s.len());

        let mut all_embeddings: Vec<Option<Vec<f32>>> = vec![None; texts.len()];
        let batch_size = if cfg.embed_base_url.contains(":18081") && cfg.embed_batch_size < 64 {
            64
        } else {
            cfg.embed_batch_size.clamp(1, 512)
        };

        for batch in indexed.chunks(batch_size) {
            let batch_inputs: Vec<&str> = batch.iter().map(|(_, s)| s.as_str()).collect();
            let batch_vecs = self.embed_single_batch(&batch_inputs, cfg).await?;
            if batch_vecs.len() != batch.len() {
                anyhow::bail!(
                    "Encoder returned {} embeddings for batch of {} inputs",
                    batch_vecs.len(),
                    batch.len()
                );
            }
            for ((orig_idx, _), vec) in batch.iter().zip(batch_vecs.into_iter()) {
                all_embeddings[*orig_idx] = Some(vec);
            }
        }

        Ok(all_embeddings.into_iter().flatten().collect())
    }

    async fn embed_single_batch(
        &self,
        batch_inputs: &[&str],
        cfg: &EncoderRuntimeConfig,
    ) -> Result<Vec<Vec<f32>>> {
        let resolved = match cfg.embed_provider.as_str() {
            "auto" => detect_embed_provider_from_url(&cfg.embed_base_url),
            other => other,
        };

        match resolved {
            "ollama" => self.call_ollama_embed(batch_inputs, cfg).await,
            "openai_compatible" => self.call_openai_embed(batch_inputs, cfg).await,
            _ => {
                match self.call_tei_embed(batch_inputs, cfg).await {
                    Ok(vecs) => Ok(vecs),
                    Err(tei_err) if cfg.embed_provider == "auto" => {
                        // Automatic fallback to OpenAI-compatible `/v1/embeddings` when provider is `auto`
                        self.call_openai_embed(batch_inputs, cfg)
                            .await
                            .or(Err(tei_err))
                    }
                    Err(e) => Err(e),
                }
            }
        }
    }

    async fn call_tei_embed(
        &self,
        batch_inputs: &[&str],
        cfg: &EncoderRuntimeConfig,
    ) -> Result<Vec<Vec<f32>>> {
        let base = normalize_docker_localhost(cfg.embed_base_url.trim());
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/embed") {
            trimmed.to_string()
        } else {
            format!("{}/embed", trimmed)
        };

        let payload = json!({
            "inputs": batch_inputs,
            "truncate": true
        });

        let mut req = self.http.post(&url).json(&payload);
        if !cfg.embed_api_key.is_empty() {
            req = req.bearer_auth(&cfg.embed_api_key);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed to communicate with TEI embedding server at {}", url))?;

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("TEI Embed HTTP {} ({}): {}", status, url, body_text);
        }

        if let Ok(vecs) = serde_json::from_str::<Vec<Vec<f32>>>(&body_text) {
            return Ok(vecs);
        }
        if let Ok(val) = serde_json::from_str::<Value>(&body_text) {
            if let Some(vecs) = parse_openai_embeddings_json(&val) {
                return Ok(vecs);
            }
        }
        anyhow::bail!("Failed to parse TEI embedding response from {}", url)
    }

    async fn call_openai_embed(
        &self,
        batch_inputs: &[&str],
        cfg: &EncoderRuntimeConfig,
    ) -> Result<Vec<Vec<f32>>> {
        let base = normalize_docker_localhost(cfg.embed_base_url.trim());
        let trimmed = base.trim_end_matches('/');
        let url = if trimmed.ends_with("/embeddings") {
            trimmed.to_string()
        } else if trimmed.ends_with("/v1") || trimmed.ends_with("/openai") {
            format!("{}/embeddings", trimmed)
        } else {
            format!("{}/v1/embeddings", trimmed)
        };

        let payload = json!({
            "model": cfg.embed_model,
            "input": batch_inputs,
        });

        let mut req = self.http.post(&url).json(&payload);
        if !cfg.embed_api_key.is_empty() {
            req = req.bearer_auth(&cfg.embed_api_key);
        }

        let resp = req.send().await.with_context(|| {
            format!(
                "Failed to communicate with OpenAI-compatible embedding server at {}",
                url
            )
        })?;

        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("OpenAI Embed HTTP {} ({}): {}", status, url, body);
        }

        parse_openai_embeddings_json(&body)
            .ok_or_else(|| anyhow::anyhow!("Invalid /v1/embeddings JSON format from {}", url))
    }

    async fn call_ollama_embed(
        &self,
        batch_inputs: &[&str],
        cfg: &EncoderRuntimeConfig,
    ) -> Result<Vec<Vec<f32>>> {
        let base = normalize_docker_localhost(cfg.embed_base_url.trim());
        let ollama_root = base
            .trim_end_matches('/')
            .trim_end_matches("/api/embed")
            .trim_end_matches("/api/embeddings")
            .trim_end_matches("/v1");
        let url = format!("{}/api/embed", ollama_root);

        let mut payload = json!({
            "model": cfg.embed_model,
            "input": batch_inputs,
            "truncate": true
        });
        if let Some(ng) = cfg.embed_ollama_num_gpu {
            payload["options"] = json!({ "num_gpu": ng });
        }

        let mut req = self.http.post(&url).json(&payload);
        if !cfg.embed_api_key.is_empty() && cfg.embed_api_key != "ollama" {
            req = req.bearer_auth(&cfg.embed_api_key);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed to communicate with Ollama embed at {}", url))?;

        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            // Fallback for older Ollama versions exposing single-prompt `/api/embeddings`
            let legacy_url = format!("{}/api/embeddings", ollama_root);
            let mut out = Vec::with_capacity(batch_inputs.len());
            for text in batch_inputs {
                let mut lp = json!({
                    "model": cfg.embed_model,
                    "prompt": text
                });
                if let Some(ng) = cfg.embed_ollama_num_gpu {
                    lp["options"] = json!({ "num_gpu": ng });
                }
                let mut lreq = self.http.post(&legacy_url).json(&lp);
                if !cfg.embed_api_key.is_empty() && cfg.embed_api_key != "ollama" {
                    lreq = lreq.bearer_auth(&cfg.embed_api_key);
                }
                let lresp = lreq.send().await?;
                let lstatus = lresp.status();
                let lbody: Value = lresp.json().await.unwrap_or_default();
                if !lstatus.is_success() {
                    anyhow::bail!("Ollama Legacy Embed HTTP {}: {}", lstatus, lbody);
                }
                let vec: Vec<f32> = serde_json::from_value(lbody["embedding"].clone())
                    .context("Missing 'embedding' array in Ollama legacy response")?;
                out.push(vec);
            }
            return Ok(out);
        }

        let body: Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("Ollama Embed HTTP {} ({}): {}", status, url, body);
        }

        if let Ok(vecs) = serde_json::from_value::<Vec<Vec<f32>>>(body["embeddings"].clone()) {
            if !vecs.is_empty() {
                return Ok(vecs);
            }
        }
        anyhow::bail!("Invalid Ollama /api/embed response from {}", url)
    }

    /// Discovers available models and server/device info (e.g. CUDA vs CPU) from an Encoder endpoint.
    pub async fn discover_models_and_info(
        &self,
        custom_cfg: Option<&EncoderRuntimeConfig>,
    ) -> (Vec<String>, Option<String>) {
        let cfg = custom_cfg
            .cloned()
            .unwrap_or_else(|| self.get_runtime_config());
        let resolved = match cfg.embed_provider.as_str() {
            "auto" => detect_embed_provider_from_url(&cfg.embed_base_url),
            other => other,
        };
        let base = normalize_docker_localhost(cfg.embed_base_url.trim());
        let mut models: Vec<String> = Vec::new();
        let mut device_info: Option<String> = None;

        // 1. Try TEI / FastAPI `/info`
        if resolved == "tei" || cfg.embed_provider == "auto" {
            let info_url = format!("{}/info", base.trim_end_matches('/').trim_end_matches("/embed"));
            let mut req = self.http.get(&info_url).timeout(Duration::from_millis(3500));
            if !cfg.embed_api_key.is_empty() {
                req = req.bearer_auth(&cfg.embed_api_key);
            }
            if let Ok(resp) = req.send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(mid) = val["model_id"].as_str().filter(|s| !s.trim().is_empty())
                        {
                            models.push(mid.trim().to_string());
                        }
                        let dev = val["device"]
                            .as_str()
                            .or_else(|| val["model_dtype"].as_str())
                            .or_else(|| val["dtype"].as_str());
                        let sha = val["version"].as_str();
                        device_info = match (dev, sha) {
                            (Some(d), Some(v)) => Some(format!("TEI {} ({})", v, d)),
                            (Some(d), None) => Some(d.to_string()),
                            (None, Some(v)) => Some(format!("TEI {}", v)),
                            _ => Some("TEI Server".to_string()),
                        };
                    }
                }
            }
        }

        // 2. Try Ollama `/api/tags`
        if models.is_empty() && (resolved == "ollama" || cfg.embed_provider == "auto") {
            let ollama_root = base
                .trim_end_matches('/')
                .trim_end_matches("/api/embed")
                .trim_end_matches("/v1");
            let tags_url = format!("{}/api/tags", ollama_root);
            if let Ok(resp) = self
                .http
                .get(&tags_url)
                .timeout(Duration::from_millis(3500))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(arr) = val["models"].as_array() {
                            for item in arr {
                                if let Some(name) = item["name"].as_str() {
                                    let s = name.trim().to_string();
                                    if !s.is_empty() && !models.contains(&s) {
                                        models.push(s);
                                    }
                                }
                            }
                        }
                        device_info = Some("Ollama".to_string());
                    }
                }
            }
        }

        // 3. Try OpenAI-compatible `/v1/models`
        if models.is_empty() && (resolved == "openai_compatible" || cfg.embed_provider == "auto") {
            let trimmed = base.trim_end_matches('/').trim_end_matches("/embeddings");
            let models_url = if trimmed.ends_with("/v1") || trimmed.ends_with("/openai") {
                format!("{}/models", trimmed)
            } else {
                format!("{}/v1/models", trimmed)
            };
            let mut req = self
                .http
                .get(&models_url)
                .timeout(Duration::from_millis(4000));
            if !cfg.embed_api_key.is_empty() {
                req = req.bearer_auth(&cfg.embed_api_key);
            }
            if let Ok(resp) = req.send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(arr) = val["data"].as_array() {
                            for item in arr {
                                if let Some(id) = item["id"].as_str() {
                                    let clean = id
                                        .trim()
                                        .strip_prefix("models/")
                                        .unwrap_or(id.trim())
                                        .to_string();
                                    if !clean.is_empty() && !models.contains(&clean) {
                                        models.push(clean);
                                    }
                                }
                            }
                        }
                        device_info = Some("OpenAI-Compatible API".to_string());
                    }
                }
            }
        }

        if !cfg.embed_model.trim().is_empty()
            && !models
                .iter()
                .any(|m| m.eq_ignore_ascii_case(cfg.embed_model.trim()))
        {
            models.insert(0, cfg.embed_model.trim().to_string());
        }

        (models, device_info)
    }

    /// Probes a candidate (or active) Encoder configuration by executing a live 1-text embedding
    /// and optionally testing the Cross-Encoder Reranker.
    pub async fn probe_encoder(
        &self,
        custom_cfg: Option<&EncoderRuntimeConfig>,
        test_reranker: bool,
    ) -> EncoderProbeResult {
        let cfg = custom_cfg
            .cloned()
            .unwrap_or_else(|| self.get_runtime_config());
        let resolved_provider = match cfg.embed_provider.as_str() {
            "auto" => detect_embed_provider_from_url(&cfg.embed_base_url).to_string(),
            other => other.to_string(),
        };

        let (available_models, device_info) = self.discover_models_and_info(Some(&cfg)).await;

        let t0 = Instant::now();
        let probe_input = vec!["RRAG live encoder dimension probe".to_string()];
        let embed_res = self.embed_texts_with_config(&probe_input, &cfg).await;
        let embed_latency_ms = t0.elapsed().as_millis() as u64;

        match embed_res {
            Ok(vecs) => {
                let detected_dim = vecs.first().map(|v| v.len());
                let dim_matches = detected_dim.map(|d| d == cfg.embed_dim).unwrap_or(false);

                let (rerank_tested, rerank_ok, rerank_latency_ms) =
                    if test_reranker && cfg.rerank_provider != "none" {
                        let tr = Instant::now();
                        let sample_texts = vec![
                            "Rust RAG hybrid search with SurrealDB".to_string(),
                            "Unrelated placeholder text".to_string(),
                        ];
                        let target_url = if !cfg.rerank_fast_url.trim().is_empty() {
                            &cfg.rerank_fast_url
                        } else {
                            &cfg.rerank_url
                        };
                        let target_model = if !cfg.rerank_fast_url.trim().is_empty() {
                            &cfg.reranker_fast_model
                        } else {
                            &cfg.reranker_model
                        };
                        let r_ok = self
                            .call_rerank_endpoint(
                                &cfg,
                                target_url,
                                target_model,
                                "SurrealDB search",
                                &sample_texts,
                            )
                            .await
                            .is_ok();
                        (true, Some(r_ok), Some(tr.elapsed().as_millis() as u64))
                    } else {
                        (false, None, None)
                    };

                EncoderProbeResult {
                    ok: true,
                    resolved_embed_provider: resolved_provider,
                    embed_base_url: cfg.embed_base_url,
                    embed_model: cfg.embed_model,
                    embed_latency_ms,
                    detected_dim,
                    configured_dim: cfg.embed_dim,
                    dim_matches,
                    device_info,
                    available_models,
                    rerank_tested,
                    rerank_ok,
                    rerank_latency_ms,
                    error: None,
                }
            }
            Err(e) => EncoderProbeResult {
                ok: false,
                resolved_embed_provider: resolved_provider,
                embed_base_url: cfg.embed_base_url,
                embed_model: cfg.embed_model,
                embed_latency_ms,
                detected_dim: None,
                configured_dim: cfg.embed_dim,
                dim_matches: false,
                device_info,
                available_models,
                rerank_tested: false,
                rerank_ok: None,
                rerank_latency_ms: None,
                error: Some(e.to_string()),
            },
        }
    }

    async fn call_rerank_endpoint(
        &self,
        cfg: &EncoderRuntimeConfig,
        raw_base_url: &str,
        model_id: &str,
        query: &str,
        texts: &[String],
    ) -> Result<Vec<ParsedRerankItem>> {
        let base = normalize_docker_localhost(raw_base_url.trim());
        if base.is_empty() {
            anyhow::bail!("Empty reranker URL");
        }
        let resolved = match cfg.rerank_provider.as_str() {
            "auto" => detect_rerank_provider_from_url(&base),
            other => other,
        };

        if resolved == "openai_compatible" {
            return self
                .call_openai_rerank(&base, &cfg.rerank_api_key, model_id, query, texts)
                .await;
        }

        match self
            .call_tei_rerank(&base, &cfg.rerank_api_key, query, texts)
            .await
        {
            Ok(items) => Ok(items),
            Err(tei_err) if cfg.rerank_provider == "auto" => self
                .call_openai_rerank(&base, &cfg.rerank_api_key, model_id, query, texts)
                .await
                .or(Err(tei_err)),
            Err(e) => Err(e),
        }
    }

    async fn call_tei_rerank(
        &self,
        base_url: &str,
        api_key: &str,
        query: &str,
        texts: &[String],
    ) -> Result<Vec<ParsedRerankItem>> {
        let trimmed = base_url.trim_end_matches('/');
        let url = if trimmed.ends_with("/rerank") {
            trimmed.to_string()
        } else {
            format!("{}/rerank", trimmed)
        };

        let payload = json!({
            "query": query,
            "texts": texts,
            "truncate": true
        });

        let mut req = self.http.post(&url).json(&payload);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("TEI Rerank HTTP {} ({}): {}", status, url, val);
        }
        parse_rerank_response_json(&val)
            .ok_or_else(|| anyhow::anyhow!("Unrecognized TEI rerank JSON format from {}", url))
    }

    async fn call_openai_rerank(
        &self,
        base_url: &str,
        api_key: &str,
        model_id: &str,
        query: &str,
        texts: &[String],
    ) -> Result<Vec<ParsedRerankItem>> {
        let trimmed = base_url.trim_end_matches('/');
        let url = if trimmed.ends_with("/rerank") {
            trimmed.to_string()
        } else if trimmed.ends_with("/v1") {
            format!("{}/rerank", trimmed)
        } else {
            format!("{}/v1/rerank", trimmed)
        };

        let payload = json!({
            "model": model_id,
            "query": query,
            "documents": texts,
            "top_n": texts.len(),
        });

        let mut req = self.http.post(&url).json(&payload);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("OpenAI/Cohere Rerank HTTP {} ({}): {}", status, url, val);
        }
        parse_rerank_response_json(&val)
            .ok_or_else(|| anyhow::anyhow!("Unrecognized /v1/rerank JSON format from {}", url))
    }

    /// Reranks retrieved candidate chunks using the selected Cross-Encoder model
    /// (`fast` = fast reranker, `high` = high-precision reranker, `none` = SurrealDB RRF only).
    pub async fn rerank_chunks(
        &self,
        query: &str,
        mut candidates: Vec<RetrievedChunk>,
        top_n: usize,
        reranker_mode: &str,
    ) -> Result<(Vec<RetrievedChunk>, String)> {
        if candidates.is_empty() {
            return Ok((vec![], "No candidates".to_string()));
        }

        let cfg = self.get_runtime_config();
        if reranker_mode.eq_ignore_ascii_case("none") || cfg.rerank_provider == "none" {
            candidates.truncate(top_n);
            return Ok((candidates, "SurrealDB RRF (No Reranker)".to_string()));
        }

        let (primary_url, primary_label, fallback_url, fallback_label) =
            if reranker_mode.eq_ignore_ascii_case("fast") {
                (
                    cfg.rerank_fast_url.clone(),
                    cfg.reranker_fast_model.clone(),
                    cfg.rerank_url.clone(),
                    cfg.reranker_model.clone(),
                )
            } else {
                (
                    cfg.rerank_url.clone(),
                    cfg.reranker_model.clone(),
                    cfg.rerank_fast_url.clone(),
                    cfg.reranker_fast_model.clone(),
                )
            };

        let texts: Vec<String> = candidates
            .iter()
            .map(|c| format!("[Document: {}]\n{}", c.doc_title, c.content))
            .collect();

        let mut active_label = primary_label.clone();
        let mut rerank_res = self
            .call_rerank_endpoint(&cfg, &primary_url, &primary_label, query, &texts)
            .await;

        if rerank_res.is_err() && !fallback_url.trim().is_empty() && fallback_url != primary_url {
            if let Ok(fallback_items) = self
                .call_rerank_endpoint(&cfg, &fallback_url, &fallback_label, query, &texts)
                .await
            {
                rerank_res = Ok(fallback_items);
                active_label = format!("{} (Fallback)", fallback_label);
            }
        }

        match rerank_res {
            Ok(scores) if !scores.is_empty() => {
                let max_rrf = candidates
                    .iter()
                    .map(|c| c.rrf_score)
                    .fold(0.0_f64, f64::max)
                    .max(0.001);

                let mut blended: Vec<(f64, RetrievedChunk)> = Vec::with_capacity(scores.len());
                for item in scores {
                    if let Some(chunk) = candidates.get(item.index) {
                        let mut c = chunk.clone();
                        let norm_rrf = (c.rrf_score / max_rrf).clamp(0.0, 1.0);
                        let combined_score = (item.score * 0.72) + (norm_rrf * 0.28);
                        c.rerank_score = Some(combined_score);
                        blended.push((combined_score, c));
                    }
                }

                blended.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
                });

                // Document diversity: prevent a single multi-chunk document from monopolizing all `top_n` slots
                // when another relevant document is also among the top reranked candidates.
                let max_per_doc = (top_n / 2).max(2);
                let mut selected: Vec<RetrievedChunk> = Vec::with_capacity(top_n);
                let mut overflow: Vec<RetrievedChunk> = Vec::new();
                let mut doc_counts: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();

                for (_, c) in blended {
                    let cnt = doc_counts.entry(c.doc_id.clone()).or_insert(0);
                    if *cnt < max_per_doc && selected.len() < top_n {
                        *cnt += 1;
                        selected.push(c);
                    } else {
                        overflow.push(c);
                    }
                }
                for c in overflow {
                    if selected.len() >= top_n {
                        break;
                    }
                    selected.push(c);
                }

                Ok((selected, active_label))
            }
            _ => {
                candidates.truncate(top_n);
                Ok((candidates, "SurrealDB RRF (Fallback)".to_string()))
            }
        }
    }
}

fn parse_openai_embeddings_json(val: &Value) -> Option<Vec<Vec<f32>>> {
    let arr = val.get("data")?.as_array()?;
    let mut indexed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(arr.len());
    for (pos, item) in arr.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(|v| v.as_u64())
            .map(|u| u as usize)
            .unwrap_or(pos);
        let emb: Vec<f32> = serde_json::from_value(item.get("embedding")?.clone()).ok()?;
        indexed.push((idx, emb));
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Some(indexed.into_iter().map(|(_, v)| v).collect())
}

fn parse_rerank_response_json(val: &Value) -> Option<Vec<ParsedRerankItem>> {
    let arr = val
        .as_array()
        .or_else(|| val.get("results").and_then(|v| v.as_array()))
        .or_else(|| val.get("data").and_then(|v| v.as_array()))?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let index = item.get("index")?.as_u64()? as usize;
        let score = item
            .get("score")
            .or_else(|| item.get("relevance_score"))
            .and_then(|v| v.as_f64())?;
        out.push(ParsedRerankItem { index, score });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_openai_embeddings_orders_by_index() {
        let sample = json!({
            "object": "list",
            "data": [
                { "index": 1, "embedding": [0.4, 0.5, 0.6] },
                { "index": 0, "embedding": [0.1, 0.2, 0.3] }
            ]
        });
        let vecs = parse_openai_embeddings_json(&sample).unwrap();
        assert_eq!(vecs.len(), 2);
        assert_eq!(vecs[0], vec![0.1_f32, 0.2, 0.3]);
        assert_eq!(vecs[1], vec![0.4_f32, 0.5, 0.6]);
    }

    #[test]
    fn test_parse_rerank_formats() {
        let tei = json!([{ "index": 2, "score": 0.91 }, { "index": 0, "score": 0.42 }]);
        let parsed_tei = parse_rerank_response_json(&tei).unwrap();
        assert_eq!(parsed_tei.len(), 2);
        assert_eq!(parsed_tei[0].index, 2);

        let cohere = json!({
            "results": [
                { "index": 1, "relevance_score": 0.88 },
                { "index": 0, "relevance_score": 0.12 }
            ]
        });
        let parsed_cohere = parse_rerank_response_json(&cohere).unwrap();
        assert_eq!(parsed_cohere.len(), 2);
        assert_eq!(parsed_cohere[0].index, 1);
        assert!((parsed_cohere[0].score - 0.88).abs() < 1e-6);
    }

    #[test]
    fn test_detect_embed_provider_from_url() {
        assert_eq!(detect_embed_provider_from_url("http://tei-embed:80"), "tei");
        assert_eq!(
            detect_embed_provider_from_url("http://localhost:11434"),
            "ollama"
        );
        assert_eq!(
            detect_embed_provider_from_url("https://api.openai.com/v1"),
            "openai_compatible"
        );
        assert_eq!(
            detect_embed_provider_from_url("http://gpu-server:8000/v1"),
            "openai_compatible"
        );
    }
}
