# Wie vereint RRAG 100% Rust Hybrid-GraphRAG, ArtCraft-Ingestion und On-Demand-Cloud-GPUs? {#rrag-overview}

RRAG bündelt Dokument-Ingestion, `SurrealDB 4.0` Hybrid-GraphRAG, dynamisches Text-to-SQL und eine `Leptos`-WebAssembly-Oberfläche in **einem einzigen Rust-System ohne Python-Sidecars**. Alle Laufzeitparameter von Encoder- und LLM-Endpunkten bis zu verschlüsselten RunPod-Cloud-GPUs lassen sich live im Browser unter Port `8080` umschalten, ohne Container neu zu starten.

- `Axum` verbindet `SurrealDB 4.0`, `Hugging Face TEI`, externe SQL-Datenbanken und das `Leptos`-Studio über einen gemeinsamen `AppState`.[](source:main-router)[](source:wasm-ui)
- `hybrid_graph_search` fusioniert `1024`-dimensionale `HNSW`-Vektoren, `BM25`-Volltext und 2-Hop-Graphkanten per Reciprocal Rank Fusion (`rrf_k = 60.0`).[](source:rrf-fusion)[](source:retrieval-pipe)
- Zehn reine Rust-Pipelines auf Basis von `ArtCraft` und `Tesseract` erhalten Überschriftenpfade, Tabellenheader, `§`-Normen und MwSt.-Summen.[](source:pipelines-router)[](source:invoice-agg)
- `ComputeManager` und `runpod` wechseln im laufenden Betrieb zwischen lokalem `cpu`-/`metal`-Modus und On-Demand-GPUs über SSH-Tunnel (`:18081`, `:11435`).[](source:compute-profiles)[](source:runpod-ssh)

@answer scope="RRAG · Rust · SurrealDB 4.0 · TEI · RunPod"
@meta locale=de style=product repo_url="https://github.com/JohnHillen/RRAG" repo_revision=cfef4a6844ca3aa07457e80b5c2257b05b6a6027
@source main-router title="Axum AppState & HTTP-Router (main.rs)" path=rust-rag-orchestrator/src/main.rs lines=33:168
@source health-api title="Health-Endpunkt /health (main.rs)" path=rust-rag-orchestrator/src/main.rs lines=180:199
@source app-config title="Laufzeit-Defaults & Batch-Größen (config.rs)" path=rust-rag-orchestrator/src/config.rs lines=56:136
@source wasm-ui title="Leptos CSR WebAssembly Studio UI (main.rs)" path=rust-rag-ui/src/main.rs lines=1:66
@source surreal-schema title="SurrealDB 4.0 HNSW-, BM25- & Graph-Schema (init.surql)" path=sql/init.surql lines=9:64
@source surreal-hybrid-sql title="SurrealQL HNSW- & BM25-Abfrage (search.rs)" path=rust-rag-orchestrator/src/db/search.rs lines=50:95
@source rrf-fusion title="Reciprocal Rank Fusion & Graph-Deduplizierung (search.rs)" path=rust-rag-orchestrator/src/db/search.rs lines=105:134
@source retrieval-pipe title="2-Hop-Retrieval, Reranking & SQL-Augmentierung (retrieval/mod.rs)" path=rust-rag-orchestrator/src/retrieval/mod.rs lines=71:279
@source text-to-sql title="Dynamische Text-to-SurrealQL-Engine (text_to_sql.rs)" path=rust-rag-orchestrator/src/retrieval/text_to_sql.rs lines=56:80
@source pipelines-router title="10 Format- & Domänen-Pipelines (pipelines/mod.rs)" path=rust-rag-orchestrator/src/ingestion/pipelines/mod.rs lines=11:142
@source legal-graph title="Syntaktischer 0-ms-Rechtsgraph (legal.rs)" path=rust-rag-orchestrator/src/ingestion/pipelines/legal.rs lines=7:60
@source invoice-agg title="Mathematische MwSt.- & Beleg-Aggregation (invoice.rs)" path=rust-rag-orchestrator/src/ingestion/pipelines/invoice.rs lines=6:60
@source batch-ingest title="Projekt-DB-Export & .surql-Import (documents.rs)" path=rust-rag-orchestrator/src/ingestion/documents.rs lines=166:239
@source batch-upload title="Mehrkern-Extraktion & Cross-File-Embedding (documents.rs)" path=rust-rag-orchestrator/src/ingestion/documents.rs lines=421:559
@source encoder-runtime title="Generischer Encoder- & Reranker-Client (ingestion/mod.rs)" path=rust-rag-orchestrator/src/ingestion/mod.rs lines=19:107
@source compute-profiles title="Live-Umschaltung zwischen CPU- und GPU-Profil (compute.rs)" path=rust-rag-orchestrator/src/api/compute.rs lines=20:108
@source runpod-vault title="Verschlüsselter Credential-Vault enc_v1 (runpod.rs)" path=rust-rag-orchestrator/src/api/runpod.rs lines=103:135
@source runpod-ssh title="RunPod-Teardown & lokale Wiederherstellung (runpod.rs)" path=rust-rag-orchestrator/src/api/runpod.rs lines=979:1056

## Wie greifen Studio-UI, Orchestrator, SurrealDB und Cloud-GPUs ineinander? {#system-architektur}

Der `Axum`-Server liefert das `Leptos`-Frontend statisch aus und hält alle Clients im gemeinsamen `AppState`. Dadurch greifen Chat-Streaming, `/mcp`-Aufrufe und Datei-Uploads verzögerungsfrei auf dieselbe aktive Projekt-Datenbank zu.[](source:main-router)

@architecture id=rrag-topology title="RRAG End-to-End-Systemarchitektur"
| studio_ui | Leptos Studio UI | frontend | source:wasm-ui |
| axum_api | Axum Orchestrator | backend | source:main-router |
| artcraft_ing | ArtCraft Ingestion | backend | source:pipelines-router |
| surreal_db | SurrealDB 4.0 | database | source:surreal-schema |
| ext_sql | Externe SQL-DBs | database | source:text-to-sql |
| tei_enc | TEI & Reranker | cloud | source:encoder-runtime |
| llm_prov | LLM-Provider | external | source:main-router |
| runpod_gpu | RunPod GPU-Pod | cloud | source:runpod-ssh |
| studio_ui > axum_api | SSE & REST | emphasis |
| axum_api > artcraft_ing | Upload-Batches |
| artcraft_ing > tei_enc | Batch-Chunks |
| artcraft_ing > surreal_db | Vektoren & Graph |
| axum_api > surreal_db | Hybrid-Suche | emphasis |
| axum_api > tei_enc | Reranking |
| axum_api > ext_sql | Text-to-SQL | dashed |
| axum_api > llm_prov | Prompt-Stream | emphasis |
| axum_api > runpod_gpu | SSH-Tunnel | security |

@steps id=arch-walkthrough
| step_ui | Leptos Studio UI | Steuert Chat-Sessions, `SurrealDB`-Projekte, RAG-Filter und Compute-Profile live im Browser unter Port `8080`. | rrag-topology | studio_ui |
| step_axum | Axum Orchestrator | Vereint REST-API, OpenAI-kompatibles `/v1/chat/completions`, `/mcp` und Konfigurations-Persistenz in einem Prozess. | rrag-topology | axum_api |
| step_ing | ArtCraft Ingestion | Extrahiert Dateien parallel auf allen CPU-Kernen in strukturierte Markdown-Abschnitte, Tabellen und Entitätskanten. | rrag-topology | artcraft_ing |
| step_tei | TEI & Reranker | Erzeugt dichte `1024`-d-Embeddings (`BAAI/bge-m3`) und sortiert Treffer per Cross-Encoder nach Relevanz. | rrag-topology | tei_enc |
| step_db | SurrealDB 4.0 | Verwaltet isolierte Projekt-Workspaces mit `HNSW`-Vektorindex, zweisprachigem `BM25`-Index und Wissensgraph. | rrag-topology | surreal_db |
| step_sql | Externe SQL-DBs | Bindet optionale `PostgreSQL`-, `MySQL`-, `SQLite`- oder `SurrealDB`-Systeme schreibgeschützt per `EXTERNAL_DB_URL` an. | rrag-topology | ext_sql |
| step_llm | LLM-Provider | Streamt Antworten samt `<think>`-Reasoning von lokalem `Ollama`, `vLLM`, `OpenAI`, `Gemini` oder `Claude`. | rrag-topology | llm_prov |
| step_gpu | RunPod GPU-Pod | Provisioniert Cloud-GPUs auf Abruf und tunnelt Embedding- (`:18081`) sowie LLM-Traffic (`:11435`) per SSH. | rrag-topology | runpod_gpu |

## Wie kombiniert die Retrieval-Kette HNSW, BM25, 2-Hop-Graphen und Reranking? {#hybrid-retrieval}

Reine Vektorsuche übersieht oft exakte Paragrafen oder Belegsummen, während reiner Volltext semantische Zusammenhänge verfehlt. `execute_retrieval_pipeline` verbindet deshalb fünf Stufen und streamt das Ergebnis samt Quellen-Metriken an den Client.[](source:retrieval-pipe)

@sequence id=retrieval-chain title="Mehrstufige Hybrid-GraphRAG-Abfrage"
| actor client | Leptos Studio UI | frontend | source:wasm-ui |
| actor orch | Axum Orchestrator | backend | source:retrieval-pipe |
| actor tei | TEI & Reranker | cloud | source:encoder-runtime |
| actor sdb | SurrealDB 4.0 | database | source:surreal-hybrid-sql |
| actor llm | LLM-Provider | external | source:main-router |
| phase | Hop 1: Hybrid-Suche & RRF-Fusion |
| client | orch | POST /v1/chat/stream | emphasis |
| orch | tei | Query-Embedding (1024d) |
| tei | orch | Query-Vektor | return |
| orch | sdb | HNSW + BM25 + ID-Filter | emphasis |
| sdb | orch | RRF-Pool + Graph-Entitäten | return |
| phase | Hop 2: Graph-Expansion, Reranking & SQL |
| orch | sdb | 2-Hop mentions / relates_to |
| sdb | orch | Verknüpfte Nachbar-Chunks | return |
| orch | tei | Cross-Encoder Reranking | emphasis |
| tei | orch | Präzisionssortierte Top-N | return |
| orch | sdb | Beleg-Aggregation / SELECT | dashed |
| sdb | orch | Berechnete Ergebnistabelle | return |
| orch | llm | Kontext-Fenster + Frage | emphasis |
| llm | client | SSE-Tokens & Quellen | return |

Der Auszug aus `rust-rag-orchestrator/src/db/search.rs` zeigt, wie `hybrid_graph_search` die Ränge aus `HNSW`-Distanz und `BM25`-Score über `rrf_k = 60.0` addiert und bis zu `20` Graph-Relationen pro Chunk zusammenführt:[](source:rrf-fusion)

@code source=rrf-fusion language=rust

## Wie verarbeiten die 10 Rust-Pipelines Dokumente, Gesetze, Tabellen und Belege? {#ingestion-pipelines}

`IngestionPipelineKind::resolve` erkennt Dateiformate und XML-Schemata automatisch anhand von Dateiendung und Header-Bytes.[](source:pipelines-router) Alle Parser laufen speichersicher in Rust, vererben `[H1..H6]`-Überschriftenpfade in jeden Chunk und deduplizieren identische Uploads per Content-Hash.[](source:batch-upload)

| Pipeline-Profil | Formate & Rust-Extraktoren | Struktur- & Graph-Mehrwert |
| --- | --- | --- |
| ArtCraft Office, PDF & OCR {#prof-office} | `PDF`, `Word`, `ODT`, `PPTX`, `EPUB`, `LaTeX`, `HTML` via `pdfcraft-export`, `craft-libs` und `200`-DPI-`Tesseract` | Rekonstruiert Überschriften-Hierarchien, Mehrspalten-Layout und GFM-Tabellen {good:100% Rust} |
| Gesetze & Normen {#prof-legal} | Deutsche `gii-norm.dtd`- und EU-`Formex`-XMLs sowie `§`-/Artikel-Texte (`legal.rs`)[](source:legal-graph) | Schneidet exakt an `§`- und `Artikel`-Grenzen mit syntaktischem Zitationsgraphen {good:0 ms Graph} |
| Rechnungen & Tabellen {#prof-finance} | `Excel` (`.xlsx`/`.xlsb`/`.xls`), `ODS`, `CSV`, `JSONL` sowie gescannte Belege (`invoice.rs`)[](source:invoice-agg) | Wiederholt Tabellen-Header in jedem Chunk; prüft Netto + Steuer = Brutto {good:Unter 500 ms} |
| Dynamisches Text-to-SQL {#prof-sql} | Interne `SurrealDB 4.0` sowie `PostgreSQL`, `MySQL` und `SQLite` (`text_to_sql.rs`)[](source:text-to-sql) | Erzeugt `1` bis `3` schreibgeschützte `SELECT`-Abfragen auf Live-Bestandsdaten {caution:Schema nötig} |

@facts
| Standard-Embedding | `1024` Dimensionen mit `BAAI/bge-m3` und Kosinus-Distanz im `HNSW`-Index[](source:surreal-schema) |
| Upload-Batching | `16` Dateien pro Batch mit paralleler Mehrkern-Extraktion (`spawn_blocking`)[](source:batch-upload) |
| Embedding-Durchsatz | `16` Chunks pro Request im `cpu`-Profil · `64` Chunks auf `metal` und `gpu`[](source:app-config) |
| Verfügbare Pipelines | `10` Profile: `auto`, `pdf`, `word`, `spreadsheet`, `presentation`, `markdown`, `xml`, `json`, `legal`, `generic`[](source:pipelines-router) |

## Welches Compute-Profil passt zum Einsatz und wie prüft man das Deployment? {#betriebsmodi-check}

`ComputeManager` schaltet Encoder- und LLM-Ziele per `POST /v1/compute/mode` im laufenden Betrieb um.[](source:compute-profiles) Hinterlegte RunPod-API-Keys und SSH-Passphrasen werden per `seal_credential` (`enc_v1:...`) verschlüsselt gespeichert und niemals in `.surql`-Backups exportiert.[](source:runpod-vault)

| Compute-Profil | Encoder- & LLM-Ausführung | Einsatzgebiet & Kostenprofil |
| --- | --- | --- |
| Apple Metal (`metal`) {#mode-metal} | Nativer macOS-Metal-TEI (`batch_size = 64`) und lokales `Ollama` im Unified Memory | Schnelle lokale Entwicklung und Offline-Betrieb auf Apple Silicon {good:0 EUR/h Cloud} |
| CPU-Basisbetrieb (`cpu`) {#mode-cpu} | Containerisierter CPU-Encoder (`batch_size = 16`) plus lokales oder API-basiertes LLM | Dauerhafter 24/7-Wissens-Hub auf schlanken Linux-Servern {caution:Für Groß-Uploads GPU nutzen} |
| RunPod Cloud-GPU (`gpu`) {#mode-runpod} | 1-Klick-Pod (`BAAI/bge-m3` FP16 + `Ollama`) über SSH-Tunnel `:18081` und `:11435`[](source:runpod-ssh) | Hoher Batch-Durchsatz und große Reasoning-Modelle mit 1-Klick-Teardown {good:Kein Leerlauf} |

Prüfen Sie ein neu gestartetes oder umgeschaltetes RRAG-System anhand dieser fünf Punkte:

- [ ] Rufen Sie `GET http://localhost:8080/health` auf und prüfen Sie `"status": "ok"`, `compute_mode` sowie `embed_dim: 1024`.[](source:health-api)
- [ ] Kontrollieren Sie im Dropdown `Projekt-DB`, dass der Namespace `SURREAL_NS` (`rag_namespace`) geladen ist und Projektwechsel sofort greifen.[](source:app-config)
- [ ] Starten Sie in den Einstellungen einen Encoder-Selbsttest (`POST /v1/encoder/probe`), um Latenz und `HNSW`-Dimensionsgleichheit vor einem Profilwechsel zu bestätigen.[](source:encoder-runtime)
- [ ] Beenden Sie aktive Cloud-Pods nach großen Uploads über `POST /v1/runpod/stop`, damit der SSH-Tunnel schließt und die lokale Konfiguration übernimmt.[](source:runpod-ssh)
- [ ] Exportieren Sie über `GET /v1/db/export` ein `.surql`-Backup der aktiven Projekt-Datenbank und testen Sie bei Bedarf den Restore im Modus `merge` oder `replace`.[](source:batch-ingest)
