use std::{env, fs};

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub surreal_url: String,
    pub surreal_user: String,
    pub surreal_pass: String,
    pub surreal_ns: String,
    pub surreal_db: String,
    pub external_db_url: Option<String>,
    pub external_surreal_user: String,
    pub external_surreal_pass: String,
    pub external_surreal_ns: String,
    pub external_surreal_db: String,
    pub external_db_schema_prompt: Option<String>,
    pub compute_mode: String,
    pub embed_provider: String,
    pub tei_embed_url: String,
    pub embed_api_key: String,
    pub embedding_model: String,
    pub embedding_dim: usize,
    pub embed_batch_size: usize,
    pub rerank_provider: String,
    pub tei_rerank_url: String,
    pub tei_rerank_fast_url: String,
    pub rerank_api_key: String,
    pub reranker_model: String,
    pub reranker_fast_model: String,
    pub llm_provider: String,
    pub llm_base_url: String,
    pub llm_api_key: String,
    pub llm_model: String,
    pub ollama_num_gpu: Option<i32>,
    pub enable_graph_extraction: bool,
    pub rrag_ui_enabled: bool,
    pub orchestrator_port: u16,
    pub chunk_max_chars: usize,
    pub retrieval_top_k_candidates: usize,
    pub retrieval_final_top_n: usize,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let external_db_url = env::var("EXTERNAL_DB_URL")
            .or_else(|_| env::var("EXTERNAL_SURREAL_URL"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let external_db_schema_prompt = env::var("EXTERNAL_DB_SCHEMA_FILE")
            .ok()
            .and_then(|path| fs::read_to_string(path.trim()).ok())
            .or_else(|| env::var("EXTERNAL_DB_SCHEMA_PROMPT").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let compute_mode = env::var("COMPUTE_MODE")
            .unwrap_or_else(|_| "cpu".into())
            .trim()
            .to_lowercase();
        let default_batch_size = if compute_mode == "gpu" || compute_mode == "metal" {
            64
        } else {
            16
        };

        Self {
            surreal_url: env::var("SURREAL_URL").unwrap_or_else(|_| "http://localhost:8000".into()),
            surreal_user: env::var("SURREAL_USER").unwrap_or_else(|_| "root".into()),
            surreal_pass: env::var("SURREAL_PASS")
                .unwrap_or_else(|_| "root_secret_password_change_me".into()),
            surreal_ns: env::var("SURREAL_NS").unwrap_or_else(|_| "rag_namespace".into()),
            surreal_db: env::var("SURREAL_DB").unwrap_or_else(|_| "knowledge_base".into()),
            external_db_url,
            external_surreal_user: env::var("EXTERNAL_SURREAL_USER")
                .unwrap_or_else(|_| "root".into()),
            external_surreal_pass: env::var("EXTERNAL_SURREAL_PASS")
                .unwrap_or_else(|_| "root_secret_password_change_me".into()),
            external_surreal_ns: env::var("EXTERNAL_SURREAL_NS")
                .unwrap_or_else(|_| "rag_namespace".into()),
            external_surreal_db: env::var("EXTERNAL_SURREAL_DB")
                .unwrap_or_else(|_| "external_db".into()),
            external_db_schema_prompt,
            compute_mode,
            embed_provider: env::var("EMBED_PROVIDER").unwrap_or_else(|_| "tei".into()),
            tei_embed_url: env::var("TEI_EMBED_URL")
                .unwrap_or_else(|_| "http://localhost:8081".into()),
            embed_api_key: env::var("EMBED_API_KEY").unwrap_or_default(),
            embedding_model: env::var("EMBEDDING_MODEL")
                .unwrap_or_else(|_| "BAAI/bge-m3".into()),
            embedding_dim: env::var("EMBEDDING_DIM")
                .ok()
                .and_then(|d| d.parse().ok())
                .unwrap_or(1024),
            embed_batch_size: env::var("EMBED_BATCH_SIZE")
                .ok()
                .and_then(|b| b.parse().ok())
                .filter(|&b| b > 0)
                .unwrap_or(default_batch_size),
            rerank_provider: env::var("RERANK_PROVIDER").unwrap_or_else(|_| "tei".into()),
            tei_rerank_url: env::var("TEI_RERANK_URL")
                .unwrap_or_else(|_| "http://localhost:8082".into()),
            tei_rerank_fast_url: env::var("TEI_RERANK_FAST_URL")
                .unwrap_or_else(|_| "http://localhost:8083".into()),
            rerank_api_key: env::var("RERANK_API_KEY").unwrap_or_default(),
            reranker_model: env::var("RERANKER_MODEL")
                .unwrap_or_else(|_| "BAAI/bge-reranker-v2-m3".into()),
            reranker_fast_model: env::var("RERANKER_FAST_MODEL")
                .unwrap_or_else(|_| "cross-encoder/mmarco-mMiniLMv2-L12-H384-v1".into()),
            llm_provider: env::var("LLM_PROVIDER").unwrap_or_else(|_| "openai_compatible".into()),
            llm_base_url: env::var("LLM_BASE_URL")
                .unwrap_or_else(|_| "http://host.docker.internal:11434/v1".into()),
            llm_api_key: env::var("LLM_API_KEY").unwrap_or_else(|_| "ollama".into()),
            llm_model: env::var("LLM_MODEL").unwrap_or_else(|_| "llama3.1:8b".into()),
            ollama_num_gpu: env::var("OLLAMA_NUM_GPU")
                .ok()
                .and_then(|v| v.trim().parse::<i32>().ok()),
            enable_graph_extraction: env::var("ENABLE_GRAPH_EXTRACTION")
                .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
                .unwrap_or(false),
            rrag_ui_enabled: env::var("RRAG_UI_ENABLED")
                .ok()
                .map(|v| {
                    !matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "false" | "0" | "no" | "off" | "disabled"
                    )
                })
                .unwrap_or(true),
            orchestrator_port: env::var("ORCHESTRATOR_PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(8080),
            chunk_max_chars: env::var("CHUNK_MAX_CHARS")
                .ok()
                .and_then(|c| c.parse().ok())
                .unwrap_or(1000),
            retrieval_top_k_candidates: env::var("RETRIEVAL_TOP_K_CANDIDATES")
                .ok()
                .and_then(|k| k.parse().ok())
                .unwrap_or(15),
            retrieval_final_top_n: env::var("RETRIEVAL_FINAL_TOP_N")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(4),
        }
    }
}
