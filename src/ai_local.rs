//! Zero-setup local loopback server auto-detection (Ollama & LM Studio) and automatic runtime
//! fallback when Cloud credentials are not configured.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{
    AiConfig, Keychain, Live, OfflineReason, Provider, Route, Web, Wire, exchange_plain,
    resolve_direct, usable_models,
};

pub const OLLAMA_ORIGIN: &str = "http://127.0.0.1:11434";
pub const LM_STUDIO_ORIGIN: &str = "http://127.0.0.1:1234";
/// Fast loopback probe budget so Settings and runtime fallback never stall.
pub const LOCAL_PROBE_TIMEOUT: Duration = Duration::from_millis(220);
const LOCAL_CACHE_TTL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalServerKind {
    Ollama,
    LmStudio,
}

impl LocalServerKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLocalServer {
    pub kind: LocalServerKind,
    /// OpenAI-compatible base URL (e.g. `http://127.0.0.1:11434/v1`).
    pub base_url: String,
    pub models: Vec<String>,
}

impl DetectedLocalServer {
    pub fn status_summary(&self) -> String {
        let count = self.models.len();
        match count {
            0 => format!("{} running · no models installed", self.kind.name()),
            1 => format!("{} running · 1 model", self.kind.name()),
            n => format!("{} running · {n} models", self.kind.name()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalDetection {
    pub servers: Vec<DetectedLocalServer>,
}

impl LocalDetection {
    pub fn primary_with_models(&self) -> Option<&DetectedLocalServer> {
        self.servers.iter().find(|s| !s.models.is_empty())
    }

    pub fn primary(&self) -> Option<&DetectedLocalServer> {
        self.primary_with_models().or_else(|| self.servers.first())
    }

    pub fn server_for_endpoint(&self, endpoint: &str) -> Option<&DetectedLocalServer> {
        let target = Web::parse(endpoint)?;
        self.servers.iter().find(|server| {
            Web::parse(&server.base_url)
                .is_some_and(|w| w.host == target.host && w.port == target.port)
        })
    }
}

/// Configurable probe origins so unit tests can aim at mock loopback listeners on ephemeral ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalProbeTargets {
    pub ollama_origin: String,
    pub lm_studio_origin: String,
}

impl Default for LocalProbeTargets {
    fn default() -> Self {
        Self {
            ollama_origin: OLLAMA_ORIGIN.to_string(),
            lm_studio_origin: LM_STUDIO_ORIGIN.to_string(),
        }
    }
}

/// Parses Ollama's `GET /api/tags` JSON body (`{"models": [{"name": "..."}]}`).
/// Returns `Some(models)` when the body is a valid Ollama tags object (even if empty).
pub fn parse_ollama_tags(data: &[u8]) -> Option<Vec<String>> {
    let parsed: Value = serde_json::from_slice(data).ok()?;
    let items = parsed.get("models").and_then(Value::as_array)?;
    let mut names: Vec<String> = items
        .iter()
        .filter_map(|item| {
            item.get("name")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    Some(names)
}

fn fetch_loopback_json(url: &str, timeout: Duration) -> Option<Vec<u8>> {
    let web = Web::parse(url)?;
    if web.https {
        return None;
    }
    let headers = vec![("Accept".to_string(), "application/json".to_string())];
    let mut response = exchange_plain("GET", &web, &headers, None, timeout).ok()?;
    if response.status != 200 {
        return None;
    }
    let mut body = Vec::new();
    match (&mut response.body).take(262_144).read_to_end(&mut body) {
        Ok(_) => Some(body),
        Err(_) => None,
    }
}

fn probe_ollama(origin: &str, timeout: Duration) -> Option<DetectedLocalServer> {
    let origin = origin.trim().trim_end_matches('/');
    if origin.is_empty() {
        return None;
    }
    let tags_url = format!("{origin}/api/tags");
    if let Some(body) = fetch_loopback_json(&tags_url, timeout)
        && let Some(models) = parse_ollama_tags(&body)
    {
        return Some(DetectedLocalServer {
            kind: LocalServerKind::Ollama,
            base_url: format!("{origin}/v1"),
            models,
        });
    }
    let v1_url = format!("{origin}/v1/models");
    let body = fetch_loopback_json(&v1_url, timeout)?;
    let parsed: Value = serde_json::from_slice(&body).ok()?;
    parsed.get("data").and_then(Value::as_array)?;
    Some(DetectedLocalServer {
        kind: LocalServerKind::Ollama,
        base_url: format!("{origin}/v1"),
        models: usable_models(&body, Wire::OpenAi),
    })
}

fn probe_lm_studio(origin: &str, timeout: Duration) -> Option<DetectedLocalServer> {
    let origin = origin.trim().trim_end_matches('/');
    if origin.is_empty() {
        return None;
    }
    let v1_url = format!("{origin}/v1/models");
    let body = fetch_loopback_json(&v1_url, timeout)?;
    let parsed: Value = serde_json::from_slice(&body).ok()?;
    parsed.get("data").and_then(Value::as_array)?;
    Some(DetectedLocalServer {
        kind: LocalServerKind::LmStudio,
        base_url: format!("{origin}/v1"),
        models: usable_models(&body, Wire::OpenAi),
    })
}

/// Probes Ollama and LM Studio over loopback within `timeout`.
pub fn probe_local_servers_with(targets: &LocalProbeTargets, timeout: Duration) -> LocalDetection {
    let mut servers = Vec::new();
    if let Some(ollama) = probe_ollama(&targets.ollama_origin, timeout) {
        servers.push(ollama);
    }
    if let Some(lm_studio) = probe_lm_studio(&targets.lm_studio_origin, timeout) {
        servers.push(lm_studio);
    }
    LocalDetection { servers }
}

fn cache_slot() -> &'static Mutex<Option<(Instant, LocalDetection)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, LocalDetection)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Fresh loopback scan of Ollama and LM Studio; updates the short-lived runtime cache.
/// Disabled under `#[cfg(test)]` so unit tests never touch host local servers.
pub fn detect_local_fresh() -> LocalDetection {
    if cfg!(test) {
        return LocalDetection::default();
    }
    let detected = probe_local_servers_with(&LocalProbeTargets::default(), LOCAL_PROBE_TIMEOUT);
    let mut guard = cache_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = Some((Instant::now(), detected.clone()));
    detected
}

/// Cached loopback scan (15 s TTL) used by automatic runtime fallback so Lab/Alternatives never
/// repeatedly wait on loopback timeouts.
pub fn detect_local_cached() -> LocalDetection {
    if cfg!(test) {
        return LocalDetection::default();
    }
    let guard = cache_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, cached)) = guard.as_ref()
        && at.elapsed() < LOCAL_CACHE_TTL
    {
        return cached.clone();
    }
    drop(guard);
    detect_local_fresh()
}

fn route_for_local_server(
    server: &DetectedLocalServer,
    preferred_model: Option<&str>,
) -> Option<Route> {
    let model = preferred_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .and_then(|wanted| {
            server
                .models
                .iter()
                .find(|m| m.eq_ignore_ascii_case(wanted))
                .cloned()
        })
        .or_else(|| server.models.first().cloned())?;
    let endpoint = Wire::OpenAi.endpoint(&server.base_url)?;
    Some(Route::Live(Live {
        wire: Wire::OpenAi,
        endpoint,
        model,
        key: None,
        luna_routes: false,
    }))
}

/// Full runtime resolution order:
/// 1. Explicit `Provider::Local` -> configured or auto-detected Ollama / LM Studio.
/// 2. Cloud provider with key/valid endpoint -> Cloud route.
/// 3. Automatic Local fallback when Cloud has no API key -> running Ollama / LM Studio if present.
/// 4. Otherwise `Route::Offline(...)` so callers quietly fall back to `studio.rs` heuristics.
pub fn resolve_with_local_fallback(
    config: &AiConfig,
    env: &HashMap<String, String>,
    keychain: &dyn Keychain,
    allow_cloud_to_local_fallback: bool,
    probe_local: impl FnOnce() -> LocalDetection,
) -> Route {
    if config.provider == Provider::Local {
        if let Some(ep) = config
            .endpoint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(model) = config
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && let Some(endpoint) = Wire::OpenAi.endpoint(ep)
            && super::is_nearby(&endpoint)
        {
            return Route::Live(Live {
                wire: Wire::OpenAi,
                endpoint,
                model: model.to_string(),
                key: None,
                luna_routes: false,
            });
        }
        let detected = probe_local();
        let chosen_server = config
            .endpoint
            .as_deref()
            .and_then(|ep| detected.server_for_endpoint(ep))
            .filter(|s| !s.models.is_empty())
            .or_else(|| detected.primary_with_models());
        return chosen_server
            .and_then(|server| route_for_local_server(server, config.model.as_deref()))
            .unwrap_or(Route::Offline(OfflineReason::NoLocalServer));
    }

    let direct = resolve_direct(config, env, keychain);
    if allow_cloud_to_local_fallback && matches!(direct, Route::Offline(OfflineReason::NoKey)) {
        let detected = probe_local();
        if let Some(server) = detected.primary_with_models()
            && let Some(route) = route_for_local_server(server, None)
        {
            return route;
        }
    }
    direct
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_client::{GEMINI_ADDRESS, NoKeychain};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(responses: Vec<(&'static str, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for (expected_path, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                let ok = req_line.contains(expected_path);
                let reply = if ok {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        origin
    }

    #[test]
    fn parse_ollama_tags_extracts_sorted_models_and_allows_empty() {
        let data = br#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:latest"},{"name":"llama3.2:latest"}]}"#;
        assert_eq!(
            parse_ollama_tags(data),
            Some(vec!["llama3.2:latest".into(), "qwen2.5:7b".into()])
        );
        assert_eq!(parse_ollama_tags(br#"{"models":[]}"#), Some(vec![]));
        assert_eq!(parse_ollama_tags(br#"{"data":[]}"#), None);
    }

    #[test]
    fn probes_mock_ollama_tags_and_lm_studio_models_fast() {
        let ollama = serve_once(vec![(
            "GET /api/tags",
            r#"{"models":[{"name":"llama3.2:latest"},{"name":"mistral:7b"}]}"#.to_string(),
        )]);
        let lm_studio = serve_once(vec![(
            "GET /v1/models",
            r#"{"data":[{"id":"qwen2.5-coder-7b-instruct"}]}"#.to_string(),
        )]);

        let detected = probe_local_servers_with(
            &LocalProbeTargets {
                ollama_origin: ollama.clone(),
                lm_studio_origin: lm_studio.clone(),
            },
            Duration::from_millis(500),
        );
        assert_eq!(detected.servers.len(), 2);
        assert_eq!(detected.servers[0].kind, LocalServerKind::Ollama);
        assert_eq!(detected.servers[0].base_url, format!("{ollama}/v1"));
        assert_eq!(
            detected.servers[0].models,
            vec!["llama3.2:latest".to_string(), "mistral:7b".to_string()]
        );
        assert_eq!(
            detected.servers[0].status_summary(),
            "Ollama running · 2 models"
        );
        assert_eq!(detected.servers[1].kind, LocalServerKind::LmStudio);
        assert_eq!(detected.servers[1].base_url, format!("{lm_studio}/v1"));
        assert_eq!(
            detected.servers[1].models,
            vec!["qwen2.5-coder-7b-instruct".to_string()]
        );
    }

    #[test]
    fn unconfigured_cloud_falls_back_to_detected_local_server_automatically() {
        let mut cfg = AiConfig::for_provider(Provider::Gemini);
        cfg.endpoint = Some(GEMINI_ADDRESS.to_string());
        let mock_local = LocalDetection {
            servers: vec![DetectedLocalServer {
                kind: LocalServerKind::Ollama,
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                models: vec!["llama3.2:latest".to_string()],
            }],
        };

        // Runtime mode: unconfigured Cloud automatically uses detected Ollama.
        let Route::Live(live) =
            resolve_with_local_fallback(&cfg, &HashMap::new(), &NoKeychain, true, || {
                mock_local.clone()
            })
        else {
            panic!("expected automatic local fallback route");
        };
        assert_eq!(live.endpoint, "http://127.0.0.1:11434/v1/chat/completions");
        assert_eq!(live.model, "llama3.2:latest");
        assert_eq!(live.key, None);

        // Direct mode (Settings Test): unconfigured Cloud reports NoKey instead of silently swapping.
        assert_eq!(
            resolve_with_local_fallback(&cfg, &HashMap::new(), &NoKeychain, false, || mock_local),
            Route::Offline(OfflineReason::NoKey)
        );

        // When neither Cloud key nor Local server is available, falls back quietly to Offline(NoKey).
        assert_eq!(
            resolve_with_local_fallback(
                &cfg,
                &HashMap::new(),
                &NoKeychain,
                true,
                LocalDetection::default
            ),
            Route::Offline(OfflineReason::NoKey)
        );
    }
}
