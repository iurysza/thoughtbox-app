//! Zero-setup local loopback server auto-detection (Ollama & LM Studio) and automatic runtime
//! fallback when Cloud credentials are not configured.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{
    AiClient, AiConfig, CancelToken, Keychain, Live, OfflineReason, Provider, RequestWatch, Route,
    Web, Wire, exchange_plain, resolve_direct, usable_models,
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
    let mut response = exchange_plain(
        "GET",
        &web,
        &headers,
        None,
        RequestWatch::for_metadata(timeout, CancelToken::new()),
    )
    .ok()?;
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
        is_local: true,
        is_openrouter: false,
    }))
}

/// Returns a ready-to-call local loopback [`Live`] route from the primary running server, if any.
pub(super) fn fallback_live(detection: &LocalDetection) -> Option<Live> {
    let server = detection.primary_with_models()?;
    match route_for_local_server(server, None)? {
        Route::Live(live) => Some(live),
        Route::Offline(_) => None,
    }
}

#[derive(Clone)]
pub(super) struct LocalFallbackProbe(pub(super) Arc<dyn Fn() -> LocalDetection + Send + Sync>);

impl fmt::Debug for LocalFallbackProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LocalFallbackProbe(..)")
    }
}

/// Runs `ask_live` against the primary route, retrying once on a running local Ollama / LM Studio
/// server if runtime local fallback is enabled and Cloud failed before streaming any text.
pub(super) fn ask_with_fallback(
    client: &AiClient,
    asked: &super::Asked,
    cancel: &CancelToken,
    on_text: &mut dyn FnMut(&str),
) -> Result<super::Answer, super::AiError> {
    if cancel.is_cancelled() {
        return Err(super::AiError::Cancelled);
    }
    let live = client.live()?;
    let (result, heard) = client.ask_live(live, asked, cancel, on_text);
    match result {
        Ok(answer) => Ok(answer),
        Err(super::AiError::Cancelled) => Err(super::AiError::Cancelled),
        Err(cloud_err) => {
            if !heard
                && !cancel.is_cancelled()
                && let Some(probe) = &client.local_fallback_probe
                && let Some(local_live) = fallback_live(&probe.0())
                && let (Ok(answer), _) = client.ask_live(&local_live, asked, cancel, on_text)
            {
                return Ok(answer);
            }
            if cancel.is_cancelled() {
                return Err(super::AiError::Cancelled);
            }
            Err(cloud_err)
        }
    }
}

/// Resolves a runtime [`AiClient`] respecting `config.local_fallback`:
/// - When `local_fallback` is `true` in Cloud mode: unconfigured Cloud routes to running local
///   Ollama/LM Studio, and configured Cloud attaches a runtime fallback probe if Cloud fails.
/// - When `local_fallback` is `false`: Cloud never probes or spins up local servers.
pub(super) fn resolve_runtime_client(
    config: &AiConfig,
    env: &HashMap<String, String>,
    keychain: &dyn Keychain,
    probe: Arc<dyn Fn() -> LocalDetection + Send + Sync>,
) -> AiClient {
    if matches!(config.provider, Provider::Local | Provider::Offline) {
        let route = resolve_with_local_fallback(config, env, keychain, false, || probe());
        return AiClient::with_route(route);
    }
    let direct = resolve_direct(config, env, keychain);
    if !config.local_fallback {
        return AiClient::with_route(direct);
    }
    match direct {
        Route::Offline(OfflineReason::NoKey) => {
            if let Some(local_live) = fallback_live(&probe()) {
                AiClient::with_route(Route::Live(local_live))
            } else {
                AiClient::with_route(Route::Offline(OfflineReason::NoKey))
            }
        }
        Route::Live(live) => {
            let mut client = AiClient::with_route(Route::Live(live));
            client.local_fallback_probe = Some(LocalFallbackProbe(probe));
            client
        }
        other => AiClient::with_route(other),
    }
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
                is_local: true,
                is_openrouter: false,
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

    #[test]
    fn runtime_client_respects_local_fallback_for_unconfigured_and_failed_cloud() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let serve_status = |status: &'static str, body: &'static str| -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                        line.clear();
                    }
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                }
            });
            origin
        };

        let mock_local_ok = || {
            let local_origin = serve_status(
                "200 OK",
                r#"{"model":"qwen3.5:27b","choices":[{"message":{"content":"local-ok"},"finish_reason":"stop"}]}"#,
            );
            LocalDetection {
                servers: vec![DetectedLocalServer {
                    kind: LocalServerKind::Ollama,
                    base_url: format!("{local_origin}/v1"),
                    models: vec!["qwen3.5:27b".to_string()],
                }],
            }
        };

        // 1. Unconfigured Cloud + ai_local_fallback = false -> never probes local servers.
        let mut cfg_off = AiConfig::for_provider(Provider::Gemini);
        cfg_off.local_fallback = false;
        let probe_calls = Arc::new(AtomicUsize::new(0));
        let counter = probe_calls.clone();
        let client_off = resolve_runtime_client(
            &cfg_off,
            &HashMap::new(),
            &NoKeychain,
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                LocalDetection::default()
            }),
        );
        assert_eq!(client_off.route(), &Route::Offline(OfflineReason::NoKey));
        assert_eq!(
            probe_calls.load(Ordering::SeqCst),
            0,
            "ai_local_fallback=false must never probe local servers"
        );

        // 2. Unconfigured Cloud + ai_local_fallback = true -> resolves to running Ollama.
        let mut cfg_on = AiConfig::for_provider(Provider::Gemini);
        cfg_on.local_fallback = true;
        let client_on = resolve_runtime_client(
            &cfg_on,
            &HashMap::new(),
            &NoKeychain,
            Arc::new(|| LocalDetection {
                servers: vec![DetectedLocalServer {
                    kind: LocalServerKind::Ollama,
                    base_url: "http://127.0.0.1:11434/v1".to_string(),
                    models: vec!["qwen3.5:27b".to_string()],
                }],
            }),
        );
        assert_eq!(client_on.model(), Some("qwen3.5:27b"));

        // 3. Configured Cloud that fails (HTTP 500) + ai_local_fallback = true -> falls back to Ollama.
        let failing_cloud = serve_status(
            "500 Internal Server Error",
            r#"{"error":{"message":"upstream down"}}"#,
        );
        let mut cloud_cfg = AiConfig::for_provider(Provider::Custom);
        cloud_cfg.endpoint = Some(format!("{failing_cloud}/v1"));
        cloud_cfg.model = Some("gemini-4-hydrogen".to_string());
        cloud_cfg.format = Some("openai".to_string());
        cloud_cfg.local_fallback = true;
        let mut env = HashMap::new();
        env.insert("THOUGHTBOX_API_KEY".to_string(), "sk-test".to_string());

        let local_det = mock_local_ok();
        let client = resolve_runtime_client(
            &cloud_cfg,
            &env,
            &NoKeychain,
            Arc::new(move || local_det.clone()),
        );
        let asked = crate::ai_client::Asked {
            messages: vec![crate::ai_client::Message::user("hi")],
            max_tokens: Some(32),
            effort: None,
            schema: None,
            temperature: None,
        };
        let mut text = String::new();
        let answer = client.ask(&asked, &mut |t| text.push_str(t)).unwrap();
        assert_eq!(text, "local-ok");
        assert_eq!(answer.model, "qwen3.5:27b");

        // 4. Configured Cloud that fails (HTTP 500) + ai_local_fallback = false -> returns error, never probes local.
        let failing_cloud_2 = serve_status(
            "500 Internal Server Error",
            r#"{"error":{"message":"upstream down"}}"#,
        );
        cloud_cfg.endpoint = Some(format!("{failing_cloud_2}/v1"));
        cloud_cfg.local_fallback = false;
        let probe_calls_2 = Arc::new(AtomicUsize::new(0));
        let counter_2 = probe_calls_2.clone();
        let client_no_fb = resolve_runtime_client(
            &cloud_cfg,
            &env,
            &NoKeychain,
            Arc::new(move || {
                counter_2.fetch_add(1, Ordering::SeqCst);
                LocalDetection::default()
            }),
        );
        let mut text2 = String::new();
        assert!(
            client_no_fb
                .ask(&asked, &mut |t| text2.push_str(t))
                .is_err()
        );
        assert_eq!(probe_calls_2.load(Ordering::SeqCst), 0);
    }
}
