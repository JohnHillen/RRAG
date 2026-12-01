pub mod documents;
pub mod external;
pub mod search;

use self::search::{deserialize_graph_entities, deserialize_graph_relations};
use crate::config::AppConfig;
use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, RwLock};

#[derive(Clone)]
pub struct SurrealClient {
    http: Client,
    config: AppConfig,
    active_db: Arc<RwLock<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDatabaseInfo {
    pub db_name: String,
    pub is_active: bool,
    pub is_default: bool,
    pub document_count: usize,
    pub chunk_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievedChunk {
    pub id: String,
    pub doc_id: String,
    pub doc_title: String,
    pub chunk_index: i64,
    pub content: String,
    #[serde(default)]
    pub rrf_score: f64,
    #[serde(default)]
    pub rerank_score: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_graph_entities")]
    pub entities: Vec<GraphEntity>,
    #[serde(default, deserialize_with = "deserialize_graph_entities")]
    pub related_entities: Vec<GraphEntity>,
    #[serde(default, deserialize_with = "deserialize_graph_relations")]
    pub relations_out: Vec<GraphRelation>,
    #[serde(default, deserialize_with = "deserialize_graph_relations")]
    pub relations_in: Vec<GraphRelation>,
    #[serde(default)]
    pub relations: Vec<GraphRelation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GraphRelation {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub relation: String,
    #[serde(default)]
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEntity {
    pub name: String,
    pub entity_type: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub doc_id: String,
    pub doc_title: String,
    pub chunk_count: usize,
    pub created_at: String,
    #[serde(default)]
    pub relations: Vec<String>,
}

impl SurrealClient {
    pub fn new(http: Client, config: AppConfig) -> Self {
        let initial_db = config.surreal_db.clone();
        Self {
            http,
            config,
            active_db: Arc::new(RwLock::new(initial_db)),
        }
    }

    pub fn http_client(&self) -> Client {
        self.http.clone()
    }

    /// Returns the currently active SurrealDB project database name.
    pub fn get_active_db(&self) -> String {
        self.active_db
            .read()
            .map(|d| d.clone())
            .unwrap_or_else(|_| self.config.surreal_db.clone())
    }

    /// Sets the active SurrealDB project database name in memory.
    pub fn set_active_db(&self, db_name: &str) {
        let clean = sanitize_db_name(db_name);
        if !clean.is_empty() {
            if let Ok(mut guard) = self.active_db.write() {
                *guard = clean;
            }
        }
    }

    /// Executes raw SurrealQL against the `/sql` endpoint on the currently active project database.
    pub async fn execute_sql(&self, sql: &str) -> Result<Vec<Value>> {
        let current_db = self.get_active_db();
        self.execute_sql_on_db(&current_db, sql).await
    }

    /// Executes raw SurrealQL against the `/sql` endpoint on a specific database within the configured namespace.
    pub async fn execute_sql_on_db(&self, db_name: &str, sql: &str) -> Result<Vec<Value>> {
        let url = format!("{}/sql", self.config.surreal_url.trim_end_matches('/'));
        let resp = self
            .http
            .post(&url)
            .basic_auth(&self.config.surreal_user, Some(&self.config.surreal_pass))
            .header("Accept", "application/json")
            .header("surreal-ns", &self.config.surreal_ns)
            .header("surreal-db", db_name)
            .body(sql.to_string())
            .send()
            .await
            .context("Failed to send SurrealQL request")?;

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("SurrealDB HTTP {}: {}", status, body_text);
        }

        let results: Vec<Value> = serde_json::from_str(&body_text)
            .with_context(|| format!("Invalid SurrealDB JSON response: {}", body_text))?;
        Ok(results)
    }

    /// Ensures the full Hybrid RAG (HNSW + BM25) & Knowledge Graph schema exists on `db_name`
    /// using the configured default embedding dimension.
    pub async fn ensure_rag_schema_on_db(&self, db_name: &str) -> Result<()> {
        self.ensure_rag_schema_on_db_with_dim(db_name, self.config.embedding_dim.max(1))
            .await
    }

    /// Ensures the full Hybrid RAG (HNSW + BM25) & Knowledge Graph schema exists on `db_name`
    /// with an explicit HNSW vector dimension (`embed_dim`).
    pub async fn ensure_rag_schema_on_db_with_dim(
        &self,
        db_name: &str,
        embed_dim: usize,
    ) -> Result<()> {
        let dim = embed_dim.max(1);
        let schema_sql = format!(
            r#"
DEFINE ANALYZER IF NOT EXISTS rag_analyzer TOKENIZERS class, punct FILTERS lowercase, ascii, snowball(german), snowball(english);
DEFINE TABLE IF NOT EXISTS document SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS title      ON TABLE document TYPE string;
DEFINE FIELD IF NOT EXISTS source     ON TABLE document TYPE string;
DEFINE FIELD IF NOT EXISTS mime_type  ON TABLE document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS metadata   ON TABLE document TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE document TYPE datetime DEFAULT time::now();
DEFINE TABLE IF NOT EXISTS chunk SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS doc_id      ON TABLE chunk TYPE string;
DEFINE FIELD IF NOT EXISTS doc_title   ON TABLE chunk TYPE string;
DEFINE FIELD IF NOT EXISTS chunk_index ON TABLE chunk TYPE int;
DEFINE FIELD IF NOT EXISTS content     ON TABLE chunk TYPE string;
DEFINE FIELD IF NOT EXISTS embedding   ON TABLE chunk TYPE array<float>;
DEFINE FIELD IF NOT EXISTS metadata    ON TABLE chunk TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS created_at  ON TABLE chunk TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_chunk_doc_id    ON TABLE chunk FIELDS doc_id;
DEFINE INDEX IF NOT EXISTS idx_chunk_doc_title ON TABLE chunk FIELDS doc_title;
DEFINE INDEX IF NOT EXISTS idx_chunk_bm25 ON TABLE chunk FIELDS content FULLTEXT ANALYZER rag_analyzer BM25(1.2, 0.75) HIGHLIGHTS;
DEFINE INDEX IF NOT EXISTS idx_chunk_embedding ON TABLE chunk FIELDS embedding HNSW DIMENSION {dim} DIST COSINE EFC 150 M 16;
DEFINE TABLE IF NOT EXISTS entity SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS name        ON TABLE entity TYPE string;
DEFINE FIELD IF NOT EXISTS entity_type ON TABLE entity TYPE string;
DEFINE FIELD IF NOT EXISTS description ON TABLE entity TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_entity_name ON TABLE entity FIELDS name UNIQUE;
DEFINE TABLE IF NOT EXISTS mentions TYPE RELATION IN chunk OUT entity;
DEFINE TABLE IF NOT EXISTS relates_to TYPE RELATION IN entity OUT entity;
DEFINE FIELD IF NOT EXISTS relation_type ON TABLE relates_to TYPE string DEFAULT 'related_to';
DEFINE FIELD IF NOT EXISTS weight        ON TABLE relates_to TYPE float DEFAULT 1.0;
"#
        );
        self.execute_sql_on_db(db_name, &schema_sql).await?;
        Ok(())
    }

    /// Inspects the HNSW vector index dimension on the active project database.
    /// - If `idx_chunk_embedding` already matches `target_dim`, returns `Ok((true, None))`.
    /// - If the `chunk` table is empty, automatically recreates `idx_chunk_embedding` with `target_dim` and returns `Ok((true, None))`.
    /// - If chunks already exist with a different HNSW dimension, leaves the index untouched and returns a descriptive warning.
    pub async fn sync_hnsw_dimension_if_empty(
        &self,
        target_dim: usize,
    ) -> Result<(bool, Option<String>)> {
        let dim = target_dim.max(1);
        let active_db = self.get_active_db();
        let check_sql = "INFO FOR TABLE chunk; SELECT count() AS c FROM chunk GROUP ALL;";
        let res = self.execute_sql_on_db(&active_db, check_sql).await?;

        let current_dim = res
            .first()
            .and_then(|v| v.get("result"))
            .and_then(|r| r.get("indexes"))
            .and_then(|idx| idx.get("idx_chunk_embedding"))
            .and_then(|s| s.as_str())
            .and_then(parse_hnsw_dimension_from_def);

        if current_dim == Some(dim) {
            return Ok((true, None));
        }

        let chunk_count = extract_result_array(res.get(1))
            .first()
            .and_then(|v| v["c"].as_u64())
            .unwrap_or(0);

        if chunk_count == 0 {
            let alter_sql = format!(
                "REMOVE INDEX IF EXISTS idx_chunk_embedding ON TABLE chunk; DEFINE INDEX idx_chunk_embedding ON TABLE chunk FIELDS embedding HNSW DIMENSION {} DIST COSINE EFC 150 M 16;",
                dim
            );
            self.execute_sql_on_db(&active_db, &alter_sql).await?;
            return Ok((true, None));
        }

        let existing = current_dim.unwrap_or(self.config.embedding_dim);
        let warning = format!(
            "Achtung: Die aktive Datenbank '{}' enthält bereits {} Chunks mit HNSW-Dimension {}, während der Encoder auf Dimension {} steht. Für ein Modell mit anderer Vektor-Dimension bitte eine neue Projekt-DB anlegen.",
            active_db, chunk_count, existing, dim
        );
        Ok((false, Some(warning)))
    }

    /// Lists all project databases in the namespace along with their document and chunk counts.
    pub async fn list_project_databases(&self) -> Result<Vec<ProjectDatabaseInfo>> {
        let active = self.get_active_db();
        let default_db = self.config.surreal_db.clone();
        let info_res = self
            .execute_sql_on_db(&default_db, "INFO FOR NS;")
            .await
            .unwrap_or_default();

        let mut db_names: Vec<String> = Vec::new();
        if let Some(dbs_obj) = info_res
            .first()
            .and_then(|v| v.get("result"))
            .and_then(|r| r.get("databases"))
            .and_then(|d| d.as_object())
        {
            for key in dbs_obj.keys() {
                let clean = key.trim().to_string();
                if !clean.is_empty() && !db_names.contains(&clean) {
                    db_names.push(clean);
                }
            }
        }

        if !db_names.contains(&default_db) {
            db_names.insert(0, default_db.clone());
        }
        if !db_names.contains(&active) {
            db_names.push(active.clone());
        }
        db_names.sort();
        // Always put default_db first
        if let Some(pos) = db_names.iter().position(|x| x == &default_db) {
            if pos > 0 {
                let d = db_names.remove(pos);
                db_names.insert(0, d);
            }
        }

        let mut out = Vec::with_capacity(db_names.len());
        for name in db_names {
            let counts = self
                .execute_sql_on_db(
                    &name,
                    "SELECT count() AS c FROM document GROUP ALL; SELECT count() AS c FROM chunk GROUP ALL;",
                )
                .await
                .unwrap_or_default();
            let doc_cnt = extract_result_array(counts.first())
                .first()
                .and_then(|v| v["c"].as_u64())
                .unwrap_or(0) as usize;
            let chunk_cnt = extract_result_array(counts.get(1))
                .first()
                .and_then(|v| v["c"].as_u64())
                .unwrap_or(0) as usize;
            out.push(ProjectDatabaseInfo {
                is_active: name == active,
                is_default: name == default_db,
                db_name: name,
                document_count: doc_cnt,
                chunk_count: chunk_cnt,
            });
        }
        Ok(out)
    }

    /// Creates (if not exists) and switches to a project database, initializing its HNSW + BM25 + Graph schema.
    pub async fn create_or_switch_project_database(&self, raw_name: &str) -> Result<String> {
        self.create_or_switch_project_database_with_dim(raw_name, self.config.embedding_dim.max(1))
            .await
    }

    /// Creates (if not exists) and switches to a project database using an explicit HNSW embedding dimension.
    pub async fn create_or_switch_project_database_with_dim(
        &self,
        raw_name: &str,
        embed_dim: usize,
    ) -> Result<String> {
        let clean = sanitize_db_name(raw_name);
        if clean.is_empty() {
            anyhow::bail!("Ungültiger Datenbank-/Projektname.");
        }
        let define_sql = format!("DEFINE DATABASE IF NOT EXISTS {};", clean);
        let _ = self
            .execute_sql_on_db(&self.config.surreal_db, &define_sql)
            .await;
        self.ensure_rag_schema_on_db_with_dim(&clean, embed_dim)
            .await?;
        self.set_active_db(&clean);
        let _ = self.save_active_project_db_setting(&clean).await;
        Ok(clean)
    }

    /// Deletes a project database (`REMOVE DATABASE <name>`) and switches back to the default database if needed.
    pub async fn delete_project_database(&self, raw_name: &str) -> Result<String> {
        let clean = sanitize_db_name(raw_name);
        if clean.is_empty() {
            anyhow::bail!("Ungültiger Datenbankname.");
        }
        if clean == self.config.surreal_db {
            anyhow::bail!(
                "Die Standard-Datenbank '{}' kann nicht gelöscht werden (nutze stattdessen Clean Restore oder Dokumenten-Löschung).",
                self.config.surreal_db
            );
        }
        if self.get_active_db() == clean {
            self.set_active_db(&self.config.surreal_db);
            let _ = self
                .save_active_project_db_setting(&self.config.surreal_db)
                .await;
        }
        let remove_sql = format!("REMOVE DATABASE IF EXISTS {};", clean);
        self.execute_sql_on_db(&self.config.surreal_db, &remove_sql)
            .await?;
        Ok(self.get_active_db())
    }

    pub async fn save_active_project_db_setting(&self, db_name: &str) -> Result<()> {
        let sql = format!(
            "UPSERT system_settings:app SET active_project_db = {}, updated_at = time::now();",
            serde_json::to_string(db_name)?
        );
        self.execute_sql_on_db(&self.config.surreal_db, &sql)
            .await?;
        Ok(())
    }

    /// Loads persisted system LLM settings (and active project database) from the default SurrealDB database.
    pub async fn get_system_llm_settings(
        &self,
    ) -> Result<Option<(String, String, Option<String>, String)>> {
        if let Some(cfg) = self.get_system_llm_runtime_config().await? {
            let key = if cfg.llm_api_key.is_empty() {
                None
            } else {
                Some(cfg.llm_api_key)
            };
            return Ok(Some((cfg.llm_provider, cfg.llm_base_url, key, cfg.llm_model)));
        }
        Ok(None)
    }

    /// Loads the full persisted `LlmRuntimeConfig` (and restores `active_project_db`) from `system_settings:app`.
    pub async fn get_system_llm_runtime_config(
        &self,
    ) -> Result<Option<crate::llm::LlmRuntimeConfig>> {
        let sql =
            "SELECT llm_provider, llm_base_url, llm_api_key, llm_api_key_enc, llm_model, ollama_num_gpu, enable_graph_extraction, active_project_db FROM system_settings:app;";
        let res = self
            .execute_sql_on_db(&self.config.surreal_db, sql)
            .await?;
        if let Some(first_resp) = res.first() {
            if let Some(arr) = first_resp.get("result").and_then(|v| v.as_array()) {
                if let Some(item) = arr.first() {
                    if let Some(proj_db) = item
                        .get("active_project_db")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        self.set_active_db(proj_db);
                    }
                    let prov = item
                        .get("llm_provider")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let url = item
                        .get("llm_base_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let key = item
                        .get("llm_api_key_enc")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|enc| crate::api::runpod::unseal_credential(enc, &self.config.surreal_pass))
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            item.get("llm_api_key")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(|s| s.to_string())
                        })
                        .unwrap_or_else(|| self.config.llm_api_key.clone());
                    let model = item
                        .get("llm_model")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let ollama_num_gpu = item
                        .get("ollama_num_gpu")
                        .and_then(|v| v.as_i64())
                        .map(|n| n as i32)
                        .or(self.config.ollama_num_gpu);
                    let enable_graph_extraction = item
                        .get("enable_graph_extraction")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(self.config.enable_graph_extraction);
                    if !prov.is_empty() && !model.is_empty() {
                        return Ok(Some(crate::llm::LlmRuntimeConfig {
                            llm_provider: prov,
                            llm_base_url: url,
                            llm_api_key: key,
                            llm_model: model,
                            ollama_num_gpu,
                            enable_graph_extraction,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Persists system LLM settings into the default SurrealDB database so they survive restarts and project switches.
    pub async fn save_system_llm_settings(
        &self,
        provider: &str,
        base_url: &str,
        api_key: Option<&str>,
        model: &str,
    ) -> Result<()> {
        let cfg = crate::llm::LlmRuntimeConfig {
            llm_provider: provider.to_string(),
            llm_base_url: base_url.to_string(),
            llm_api_key: api_key.unwrap_or_default().to_string(),
            llm_model: model.to_string(),
            ollama_num_gpu: None,
            enable_graph_extraction: self.config.enable_graph_extraction,
        };
        self.save_system_llm_runtime_config(&cfg).await
    }

    /// Persists full `LlmRuntimeConfig` with encrypted API key (`llm_api_key_enc`) to `system_settings:app`.
    pub async fn save_system_llm_runtime_config(
        &self,
        cfg: &crate::llm::LlmRuntimeConfig,
    ) -> Result<()> {
        let enc_key = if !cfg.llm_api_key.is_empty() {
            crate::api::runpod::seal_credential(&cfg.llm_api_key, &self.config.surreal_pass)
        } else {
            String::new()
        };
        let num_gpu_sql = match cfg.ollama_num_gpu {
            Some(n) => n.to_string(),
            None => "NONE".to_string(),
        };
        let sql = format!(
            "UPSERT system_settings:app SET llm_provider = {}, llm_base_url = {}, llm_model = {}, llm_api_key = NONE, llm_api_key_enc = {}, ollama_num_gpu = {}, enable_graph_extraction = {}, active_project_db = {}, updated_at = time::now();",
            serde_json::to_string(&cfg.llm_provider)?,
            serde_json::to_string(&cfg.llm_base_url)?,
            serde_json::to_string(&cfg.llm_model)?,
            serde_json::to_string(&enc_key)?,
            num_gpu_sql,
            cfg.enable_graph_extraction,
            serde_json::to_string(&self.get_active_db())?
        );
        self.execute_sql_on_db(&self.config.surreal_db, &sql).await?;
        Ok(())
    }

    /// Persists the active `EncoderRuntimeConfig` with encrypted API keys to `system_settings:encoder`.
    pub async fn save_system_encoder_settings(
        &self,
        cfg: &crate::ingestion::EncoderRuntimeConfig,
    ) -> Result<()> {
        let secret = &self.config.surreal_pass;
        let embed_key_enc = if !cfg.embed_api_key.is_empty() {
            crate::api::runpod::seal_credential(&cfg.embed_api_key, secret)
        } else {
            String::new()
        };
        let rerank_key_enc = if !cfg.rerank_api_key.is_empty() {
            crate::api::runpod::seal_credential(&cfg.rerank_api_key, secret)
        } else {
            String::new()
        };
        let num_gpu_sql = match cfg.embed_ollama_num_gpu {
            Some(n) => n.to_string(),
            None => "NONE".to_string(),
        };
        let sql = format!(
            "UPSERT system_settings:encoder SET embed_provider = {}, embed_base_url = {}, embed_api_key_enc = {}, embed_model = {}, embed_dim = {}, embed_batch_size = {}, embed_ollama_num_gpu = {}, rerank_provider = {}, rerank_url = {}, rerank_fast_url = {}, rerank_api_key_enc = {}, reranker_model = {}, reranker_fast_model = {}, updated_at = time::now();",
            serde_json::to_string(&cfg.embed_provider)?,
            serde_json::to_string(&cfg.embed_base_url)?,
            serde_json::to_string(&embed_key_enc)?,
            serde_json::to_string(&cfg.embed_model)?,
            cfg.embed_dim.max(1),
            cfg.embed_batch_size.clamp(1, 512),
            num_gpu_sql,
            serde_json::to_string(&cfg.rerank_provider)?,
            serde_json::to_string(&cfg.rerank_url)?,
            serde_json::to_string(&cfg.rerank_fast_url)?,
            serde_json::to_string(&rerank_key_enc)?,
            serde_json::to_string(&cfg.reranker_model)?,
            serde_json::to_string(&cfg.reranker_fast_model)?,
        );
        self.execute_sql_on_db(&self.config.surreal_db, &sql).await?;
        Ok(())
    }

    /// Loads persisted `EncoderRuntimeConfig` from `system_settings:encoder`.
    pub async fn get_system_encoder_settings(
        &self,
    ) -> Result<Option<crate::ingestion::EncoderRuntimeConfig>> {
        let sql = "SELECT * FROM system_settings:encoder;";
        let res = self
            .execute_sql_on_db(&self.config.surreal_db, sql)
            .await?;
        let arr = extract_result_array(res.first());
        let Some(item) = arr.first() else {
            return Ok(None);
        };
        let Some(embed_base_url) = item
            .get("embed_base_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };
        let secret = &self.config.surreal_pass;
        let embed_api_key = item
            .get("embed_api_key_enc")
            .and_then(|v| v.as_str())
            .map(|s| crate::api::runpod::unseal_credential(s, secret))
            .unwrap_or_default();
        let rerank_api_key = item
            .get("rerank_api_key_enc")
            .and_then(|v| v.as_str())
            .map(|s| crate::api::runpod::unseal_credential(s, secret))
            .unwrap_or_default();

        let defaults = crate::ingestion::EncoderRuntimeConfig::from_app_config(&self.config);
        Ok(Some(crate::ingestion::EncoderRuntimeConfig {
            embed_provider: item
                .get("embed_provider")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.embed_provider)
                .to_string(),
            embed_base_url: embed_base_url.to_string(),
            embed_api_key,
            embed_model: item
                .get("embed_model")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.embed_model)
                .to_string(),
            embed_dim: item
                .get("embed_dim")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(defaults.embed_dim),
            embed_batch_size: item
                .get("embed_batch_size")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(defaults.embed_batch_size),
            embed_ollama_num_gpu: item
                .get("embed_ollama_num_gpu")
                .and_then(|v| v.as_i64())
                .map(|n| n as i32),
            rerank_provider: item
                .get("rerank_provider")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.rerank_provider)
                .to_string(),
            rerank_url: item
                .get("rerank_url")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.rerank_url)
                .to_string(),
            rerank_fast_url: item
                .get("rerank_fast_url")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.rerank_fast_url)
                .to_string(),
            rerank_api_key,
            reranker_model: item
                .get("reranker_model")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.reranker_model)
                .to_string(),
            reranker_fast_model: item
                .get("reranker_fast_model")
                .and_then(|v| v.as_str())
                .unwrap_or(&defaults.reranker_fast_model)
                .to_string(),
        }))
    }

    /// Persists the active compute mode (`cpu` | `gpu` | `custom`) and encrypted serialized CPU/GPU profile payload
    /// into `system_settings:compute`.
    pub async fn save_system_compute_blob(&self, active_mode: &str, plain_json: &str) -> Result<()> {
        let sealed = crate::api::runpod::seal_credential(plain_json, &self.config.surreal_pass);
        let sql = format!(
            "UPSERT system_settings:compute SET active_mode = {}, profiles_enc = {}, updated_at = time::now();",
            serde_json::to_string(active_mode)?,
            serde_json::to_string(&sealed)?,
        );
        self.execute_sql_on_db(&self.config.surreal_db, &sql).await?;
        Ok(())
    }

    /// Loads `(active_mode, plain_profiles_json)` from `system_settings:compute`.
    pub async fn get_system_compute_blob(&self) -> Result<Option<(String, String)>> {
        let sql = "SELECT active_mode, profiles_enc FROM system_settings:compute;";
        let res = self
            .execute_sql_on_db(&self.config.surreal_db, sql)
            .await?;
        let arr = extract_result_array(res.first());
        let Some(item) = arr.first() else {
            return Ok(None);
        };
        let mode = item
            .get("active_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("cpu")
            .to_string();
        let enc = item
            .get("profiles_enc")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if enc.is_empty() {
            return Ok(None);
        }
        let plain = crate::api::runpod::unseal_credential(enc, &self.config.surreal_pass);
        if plain.is_empty() {
            return Ok(None);
        }
        Ok(Some((mode, plain)))
    }

    /// Exports the currently active SurrealDB project database (`GET /export`) as a `.surql` dump,
    /// stripping internal `system_settings` records so API keys are never included in backups.
    pub async fn export_database_surql(&self) -> Result<String> {
        let active_db = self.get_active_db();
        let url = format!("{}/export", self.config.surreal_url.trim_end_matches('/'));
        let resp = self
            .http
            .get(&url)
            .basic_auth(&self.config.surreal_user, Some(&self.config.surreal_pass))
            .header("Accept", "application/octet-stream")
            .header("surreal-ns", &self.config.surreal_ns)
            .header("surreal-db", &active_db)
            .send()
            .await
            .context("Failed to request SurrealDB /export")?;

        let status = resp.status();
        let raw_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("SurrealDB /export HTTP {}: {}", status, raw_text);
        }

        let mut filtered = String::with_capacity(raw_text.len());
        for line in raw_text.lines() {
            let trimmed = line.trim();
            if trimmed.contains("system_settings") {
                continue;
            }
            filtered.push_str(line);
            filtered.push('\n');
        }
        Ok(filtered)
    }

    /// Imports a `.surql` backup dump into SurrealDB (`POST /import`) in safe ~4 MB statement batches
    /// so backups of any size (e.g. 100+ MB with vector embeddings) succeed without hitting HTTP body limits.
    pub async fn import_database_surql(
        &self,
        surql_text: &str,
        clean_before_import: bool,
    ) -> Result<(usize, usize, usize)> {
        if clean_before_import {
            let _ = self
                .execute_sql(
                    "DELETE mentions; DELETE relates_to; DELETE chunk; DELETE document; DELETE entity;",
                )
                .await;
        }

        let url = format!("{}/import", self.config.surreal_url.trim_end_matches('/'));
        const MAX_BATCH_BYTES: usize = 4 * 1024 * 1024;
        let mut batch = String::from("OPTION IMPORT;\n");
        let mut batches_sent = 0usize;

        for raw_line in surql_text.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("--")
                || trimmed.eq_ignore_ascii_case("OPTION IMPORT;")
                || trimmed.contains("system_settings")
            {
                continue;
            }

            let normalized_line: std::borrow::Cow<'_, str> =
                if let Some(rest) = trimmed.strip_prefix("INSERT [") {
                    std::borrow::Cow::Owned(format!("INSERT IGNORE [{}", rest))
                } else if let Some(rest) = trimmed.strip_prefix("INSERT RELATION [") {
                    std::borrow::Cow::Owned(format!("INSERT RELATION IGNORE [{}", rest))
                } else {
                    std::borrow::Cow::Borrowed(trimmed)
                };

            if batch.len() + normalized_line.len() + 2 > MAX_BATCH_BYTES
                && batch.len() > "OPTION IMPORT;\n".len()
            {
                self.send_surreal_import_batch(&url, &batch).await?;
                batches_sent += 1;
                batch.clear();
                batch.push_str("OPTION IMPORT;\n");
            }

            batch.push_str(&normalized_line);
            batch.push('\n');
        }

        if batch.len() > "OPTION IMPORT;\n".len() {
            self.send_surreal_import_batch(&url, &batch).await?;
            batches_sent += 1;
        }

        let count_res = self
            .execute_sql(
                "SELECT count() AS c FROM document GROUP ALL; SELECT count() AS c FROM chunk GROUP ALL;",
            )
            .await
            .unwrap_or_default();
        let total_docs = extract_result_array(count_res.first())
            .first()
            .and_then(|v| v["c"].as_u64())
            .unwrap_or(0) as usize;
        let total_chunks = extract_result_array(count_res.get(1))
            .first()
            .and_then(|v| v["c"].as_u64())
            .unwrap_or(0) as usize;

        Ok((batches_sent, total_docs, total_chunks))
    }

    async fn send_surreal_import_batch(&self, url: &str, batch_surql: &str) -> Result<()> {
        let active_db = self.get_active_db();
        let resp = self
            .http
            .post(url)
            .basic_auth(&self.config.surreal_user, Some(&self.config.surreal_pass))
            .header("Accept", "application/json")
            .header("Content-Type", "application/octet-stream")
            .header("surreal-ns", &self.config.surreal_ns)
            .header("surreal-db", &active_db)
            .body(batch_surql.to_string())
            .send()
            .await
            .context("Failed to send SurrealDB /import batch")?;

        let status = resp.status();
        let body_txt = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            anyhow::bail!("SurrealDB /import HTTP {}: {}", status, body_txt);
        }
        Ok(())
    }
}

pub fn sanitize_db_name(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.trim().to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            '_' | '-' | ' ' => {
                if !out.ends_with('_') && !out.is_empty() {
                    out.push('_');
                }
            }
            _ => {}
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed
        .chars()
        .next()
        .map_or(false, |c| !c.is_ascii_alphabetic())
    {
        format!("db_{}", trimmed)
    } else {
        trimmed
    }
}

/// Generates a deterministic 128-bit content hash ID (`h_<32-hex>`) from raw bytes.
pub fn content_hash_id(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for (i, &b) in bytes.iter().enumerate() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (b as u64).wrapping_add(i as u64);
        h2 = h2.wrapping_mul(0x100000001b3).rotate_left(5);
    }
    h1 ^= bytes.len() as u64;
    format!("h_{:016x}{:016x}", h1, h2)
}

pub(crate) fn extract_result_array(statement_res: Option<&Value>) -> Vec<Value> {
    statement_res
        .and_then(|v| v.get("result"))
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn sanitize_key(input: &str) -> String {
    let mut sanitized = String::with_capacity(input.len() + 4);
    for c in input.trim().to_lowercase().chars() {
        match c {
            'ä' => sanitized.push_str("ae"),
            'ö' => sanitized.push_str("oe"),
            'ü' => sanitized.push_str("ue"),
            'ß' => sanitized.push_str("ss"),
            c if c.is_ascii_alphanumeric() => sanitized.push(c),
            _ => sanitized.push('_'),
        }
    }
    if sanitized.is_empty() {
        return sanitized;
    }
    if sanitized
        .chars()
        .next()
        .map_or(false, |c| !c.is_ascii_alphabetic())
    {
        format!("e_{}", sanitized)
    } else {
        sanitized
    }
}

fn parse_hnsw_dimension_from_def(def: &str) -> Option<usize> {
    let tokens: Vec<&str> = def.split_whitespace().collect();
    for window in tokens.windows(2) {
        if window[0].eq_ignore_ascii_case("DIMENSION") {
            if let Ok(dim) = window[1].trim_matches(';').parse::<usize>() {
                return Some(dim);
            }
        }
    }
    None
}
