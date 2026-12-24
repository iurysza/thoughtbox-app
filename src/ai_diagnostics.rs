//! Split connection diagnostics for Settings -> AI (`Test`), clearly distinguishing
//! key rejection (401/403), unreachable endpoint URLs, and valid-key/URL model 404s.

use std::io::Read;
use std::time::{Duration, Instant};

use super::ai_providers::{CloudPreset, pick_best_model, strip_models_prefix};
use super::{
    AiClient, AiError, Asked, CancelToken, Message, OfflineReason, Refusal, RequestWatch, exchange,
    io_error, usable_models, words_in,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticTone {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionDiagnostic {
    pub tone: DiagnosticTone,
    pub headline: String,
    pub detail: Option<String>,
    /// Suggested valid model when Key & URL work but the selected model 404s.
    pub suggested_model: Option<String>,
    /// Freshly fetched model list when `/models` succeeded during diagnosis.
    pub fetched_models: Option<Vec<String>>,
    /// True when the API key itself was rejected (401/403), so the key badge can turn red.
    pub key_rejected: bool,
}

impl ConnectionDiagnostic {
    fn ok(headline: String, detail: Option<String>, fetched_models: Option<Vec<String>>) -> Self {
        Self {
            tone: DiagnosticTone::Ok,
            headline,
            detail,
            suggested_model: None,
            fetched_models,
            key_rejected: false,
        }
    }

    fn warning(
        headline: String,
        detail: Option<String>,
        suggested_model: Option<String>,
        fetched_models: Option<Vec<String>>,
    ) -> Self {
        Self {
            tone: DiagnosticTone::Warning,
            headline,
            detail,
            suggested_model,
            fetched_models,
            key_rejected: false,
        }
    }

    fn error(headline: String, detail: Option<String>, key_rejected: bool) -> Self {
        Self {
            tone: DiagnosticTone::Error,
            headline,
            detail,
            suggested_model: None,
            fetched_models: None,
            key_rejected,
        }
    }
}

fn looks_like_model_error(refusal: &Refusal) -> bool {
    if refusal.status == 404 {
        return true;
    }
    if refusal.status == 400 {
        let lower = refusal.whole.to_ascii_lowercase();
        return lower.contains("model")
            && (lower.contains("not found")
                || lower.contains("does not exist")
                || lower.contains("invalid")
                || lower.contains("not supported")
                || lower.contains("unknown"));
    }
    false
}

/// Fetches available models from `/models`, returning structured errors for auth/network/404.
pub(super) fn fetch_models(client: &AiClient) -> Result<Vec<String>, AiError> {
    let live = client.live()?;
    let url = live
        .wire
        .models_beside(&live.endpoint)
        .ok_or(AiError::Offline(OfflineReason::NotAnAddress))?;
    let key = live.key.as_ref().map(|k| k.value.as_str());
    let mut headers = live.wire.listing_headers(key);
    if live.is_openrouter {
        super::append_openrouter_attribution_headers(&mut headers);
    }
    let mut response = exchange(
        "GET",
        &url,
        &headers,
        None,
        RequestWatch::for_metadata(
            client.timeouts.idle.min(Duration::from_secs(15)),
            CancelToken::new(),
        ),
    )?;
    let mut data = Vec::new();
    if !(200..300).contains(&response.status) {
        if let Err(err) = (&mut response.body).take(4096).read_to_end(&mut data) {
            eprintln!("thoughtbox: failed reading /models error body: {err}");
        }
        let refusal = Refusal {
            status: response.status,
            said: words_in(&data, key),
            keyed: key.is_some(),
            whole: String::from_utf8_lossy(&data).into_owned(),
        };
        if let Some(err) = response.finish() {
            eprintln!("thoughtbox: /models refusal stream finished with warning: {err}");
        }
        return Err(AiError::Refused(refusal));
    }
    response
        .body
        .read_to_end(&mut data)
        .map_err(|e| io_error(&e))?;
    if let Some(err) = response.finish() {
        eprintln!("thoughtbox: /models stream finished with warning: {err}");
    }
    Ok(usable_models(&data, live.wire))
}

/// Tests the connection and separates auth, URL/network, and model errors.
pub fn diagnose_connection(
    client: &AiClient,
    provider_label: &str,
    preset: Option<CloudPreset>,
    cached_models: &[String],
) -> ConnectionDiagnostic {
    let live = match client.live() {
        Ok(live) => live,
        Err(AiError::Offline(OfflineReason::NoKey)) => {
            return ConnectionDiagnostic::warning(
                format!("No API key saved for {provider_label}"),
                Some("Paste your API key above to connect.".to_string()),
                None,
                None,
            );
        }
        Err(AiError::Offline(OfflineReason::NoLocalServer)) => {
            return ConnectionDiagnostic::warning(
                "No local server detected".to_string(),
                Some("Start Ollama or LM Studio to run models locally.".to_string()),
                None,
                None,
            );
        }
        Err(AiError::Offline(OfflineReason::NotAnAddress)) => {
            return ConnectionDiagnostic::error(
                "Could not reach endpoint — check the base URL.".to_string(),
                Some("Enter a valid https:// (or local http://) base URL.".to_string()),
                false,
            );
        }
        Err(err) => {
            return ConnectionDiagnostic::error(err.reason(), None, false);
        }
    };

    let display_model = strip_models_prefix(&live.model).to_string();
    let began = Instant::now();
    let asked = Asked {
        messages: vec![Message::user("Reply with the single word: ok")],
        max_tokens: Some(if live.is_local { 64 } else { 1024 }),
        effort: Some(if live.is_local { "none" } else { "low" }.into()),
        schema: None,
        temperature: live.is_local.then_some(0.2),
    };
    let mut said = String::new();
    match client.ask(&asked, &mut |t| said.push_str(t)) {
        Ok(_) if said.trim().is_empty() => ConnectionDiagnostic::warning(
            format!(
                "Connected to {provider_label}, but \"{display_model}\" returned an empty reply."
            ),
            Some("Try picking a different model above.".to_string()),
            None,
            None,
        ),
        Ok(answer) => {
            let elapsed = began.elapsed().as_secs_f64();
            let shown = strip_models_prefix(&answer.model);
            let (count, fetched) = if !cached_models.is_empty() {
                (cached_models.len(), None)
            } else {
                match client.fetch_models() {
                    Ok(models) if !models.is_empty() => {
                        let len = models.len();
                        (len, Some(models))
                    }
                    _ => (0, None),
                }
            };
            let headline = if count > 0 {
                let noun = if count == 1 { "model" } else { "models" };
                format!("Connected · {shown} ({count} {noun} available)")
            } else {
                format!("Connected · {shown}")
            };
            ConnectionDiagnostic::ok(
                headline,
                Some(format!("Answered in {elapsed:.1} s.")),
                fetched,
            )
        }
        Err(AiError::Refused(refusal)) if matches!(refusal.status, 401 | 403) => {
            ConnectionDiagnostic::error(
                format!(
                    "API key rejected ({}) — check your key for {provider_label}.",
                    refusal.status
                ),
                refusal.said,
                true,
            )
        }
        Err(AiError::Refused(refusal)) if looks_like_model_error(&refusal) => {
            diagnose_model_not_found(client, provider_label, preset, &display_model, refusal)
        }
        Err(
            err @ (AiError::Unreachable | AiError::Insecure | AiError::Timeout | AiError::Lost),
        ) => ConnectionDiagnostic::error(
            "Could not reach endpoint — check the base URL.".to_string(),
            Some(err.reason()),
            false,
        ),
        Err(AiError::Refused(refusal)) if (300..=399).contains(&refusal.status) => {
            ConnectionDiagnostic::error(
                "Could not reach endpoint — check the base URL.".to_string(),
                Some(AiError::Refused(refusal).reason()),
                false,
            )
        }
        Err(err) => ConnectionDiagnostic::error(err.reason(), None, false),
    }
}

fn diagnose_model_not_found(
    client: &AiClient,
    provider_label: &str,
    preset: Option<CloudPreset>,
    display_model: &str,
    refusal: Refusal,
) -> ConnectionDiagnostic {
    match client.fetch_models() {
        Ok(models) if !models.is_empty() => {
            let suggested = pick_best_model(preset, &models);
            let count = models.len();
            let noun = if count == 1 { "model" } else { "models" };
            let headline = format!(
                "Key & URL are valid ({count} {noun} found), but model \"{display_model}\" was not found — pick a model above",
            );
            ConnectionDiagnostic::warning(headline, refusal.said, suggested, Some(models))
        }
        Err(AiError::Refused(auth)) if matches!(auth.status, 401 | 403) => {
            ConnectionDiagnostic::error(
                format!(
                    "API key rejected ({}) — check your key for {provider_label}.",
                    auth.status
                ),
                auth.said,
                true,
            )
        }
        Err(AiError::Refused(models_err)) if models_err.status == 404 => {
            ConnectionDiagnostic::error(
                "Could not reach endpoint — check the base URL.".to_string(),
                refusal.said.or(models_err.said),
                false,
            )
        }
        Err(err @ (AiError::Unreachable | AiError::Insecure | AiError::Timeout)) => {
            ConnectionDiagnostic::error(
                "Could not reach endpoint — check the base URL.".to_string(),
                Some(err.reason()),
                false,
            )
        }
        _ => ConnectionDiagnostic::error(AiError::Refused(refusal).reason(), None, false),
    }
}

#[cfg(test)]
pub(super) fn test_connection_summary(client: &AiClient) -> String {
    let began = Instant::now();
    let is_local = client.is_local();
    let asked = Asked {
        messages: vec![Message::user("Reply with the single word: ok")],
        max_tokens: Some(if is_local { 64 } else { 1024 }),
        effort: Some(if is_local { "none" } else { "low" }.into()),
        schema: None,
        temperature: is_local.then_some(0.2),
    };
    let mut said = String::new();
    match client.ask(&asked, &mut |t| said.push_str(t)) {
        Ok(_) if said.trim().is_empty() => concat!(
            "The service answered, but said nothing. Check the model in Settings (",
            crate::platform::primary_key!(","),
            ")."
        )
        .into(),
        Ok(answer) => {
            let key = answer.key_source.map_or_else(
                || "no key".to_string(),
                |s| format!("the key {}", s.describe()),
            );
            format!(
                "Connected: {} answered in {:.1} s, with {key}.",
                answer.model,
                began.elapsed().as_secs_f64()
            )
        }
        Err(error) => error.reason(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_client::{AiConfig, NoKeychain, Provider, words_in};
    use serde_json::json;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve_script(answers: Vec<String>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        thread::spawn(move || {
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let content_len = head
                    .lines()
                    .find_map(|l| {
                        let (n, v) = l.split_once(':')?;
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                if content_len > 0 {
                    let mut discard = vec![0u8; content_len];
                    let _ = reader.read_exact(&mut discard);
                }
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        base
    }

    fn json_http(status: &str, body: &serde_json::Value) -> String {
        let text = body.to_string();
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        )
    }

    fn mock_client(base: &str, model: &str) -> AiClient {
        let mut cfg = AiConfig::for_provider(Provider::Gemini);
        cfg.endpoint = Some(base.to_string());
        cfg.model = Some(model.to_string());
        let env: HashMap<String, String> = [("THOUGHTBOX_API_KEY".into(), "sk-test-secret".into())]
            .into_iter()
            .collect();
        AiClient::new(&cfg, &env, &NoKeychain).with_idle(Duration::from_secs(3))
    }

    #[test]
    fn words_in_parses_both_json_objects_and_gemini_json_arrays() {
        let obj = br#"{"error":{"message":"Invalid model sk-secret"}}"#;
        assert_eq!(
            words_in(obj, Some("sk-secret")).as_deref(),
            Some("Invalid model (the key)")
        );

        let gemini_arr = br#"[{"error":{"code":404,"message":"models/glm-5.3 is not found for API version v1main.","status":"NOT_FOUND"}}]"#;
        assert_eq!(
            words_in(gemini_arr, Some("sk-secret")).as_deref(),
            Some("models/glm-5.3 is not found for API version v1main.")
        );
    }

    #[test]
    fn diagnose_connection_separates_401_url_and_valid_key_model_404() {
        // 1. Model 404 when Key & URL are valid (/models returns 200 with gemini-4-hydrogen)
        let base_404 = serve_script(vec![
            json_http(
                "404 Not Found",
                &json!([{
                    "error": {
                        "code": 404,
                        "message": "models/glm-5.3 is not found for API version v1beta.",
                        "status": "NOT_FOUND"
                    }
                }]),
            ),
            json_http(
                "200 OK",
                &json!({
                    "data": [
                        {"id": "models/gemini-embedding-2"},
                        {"id": "models/gemini-4-hydrogen"}
                    ]
                }),
            ),
        ]);
        let diag = mock_client(&base_404, "glm-5.3").diagnose_connection(
            "Google Gemini",
            Some(CloudPreset::Gemini),
            &[],
        );
        assert_eq!(diag.tone, DiagnosticTone::Warning);
        assert!(
            diag.headline
                .contains("Key & URL are valid (2 models found)")
        );
        assert!(diag.headline.contains("glm-5.3"));
        assert_eq!(
            diag.suggested_model.as_deref(),
            Some("models/gemini-4-hydrogen")
        );
        assert!(!diag.key_rejected);
        assert_eq!(
            diag.detail.as_deref(),
            Some("models/glm-5.3 is not found for API version v1beta.")
        );

        // 2. Auth failure (401)
        let base_401 = serve_script(vec![json_http(
            "401 Unauthorized",
            &json!({"error":{"message":"API key not valid."}}),
        )]);
        let diag = mock_client(&base_401, "gemini-4-hydrogen").diagnose_connection(
            "Google Gemini",
            Some(CloudPreset::Gemini),
            &[],
        );
        assert_eq!(diag.tone, DiagnosticTone::Error);
        assert!(diag.headline.contains("API key rejected (401)"));
        assert!(diag.headline.contains("Google Gemini"));
        assert!(diag.key_rejected);

        // 3. Unreachable URL
        let dead_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let diag = mock_client(
            &format!("http://127.0.0.1:{dead_port}/v1"),
            "gemini-4-hydrogen",
        )
        .diagnose_connection("Google Gemini", Some(CloudPreset::Gemini), &[]);
        assert_eq!(diag.tone, DiagnosticTone::Error);
        assert_eq!(
            diag.headline,
            "Could not reach endpoint — check the base URL."
        );

        // 4. Connected cleanly
        let base_ok = serve_script(vec![
            json_http(
                "200 OK",
                &json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}),
            ),
            json_http(
                "200 OK",
                &json!({"data":[{"id":"models/gemini-4-hydrogen"},{"id":"models/gemini-4-neon"}]}),
            ),
        ]);
        let diag = mock_client(&base_ok, "models/gemini-4-hydrogen").diagnose_connection(
            "Google Gemini",
            Some(CloudPreset::Gemini),
            &[],
        );
        assert_eq!(diag.tone, DiagnosticTone::Ok);
        assert_eq!(
            diag.headline,
            "Connected · gemini-4-hydrogen (2 models available)"
        );

        // 5. Connected with single cached local model uses singular grammar ("1 model available").
        let base_single = serve_script(vec![json_http(
            "200 OK",
            &json!({"model":"qwen3.5:27b","choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}),
        )]);
        let diag_single = mock_client(&base_single, "qwen3.5:27b").diagnose_connection(
            "Ollama",
            None,
            &["qwen3.5:27b".to_string()],
        );
        assert_eq!(diag_single.tone, DiagnosticTone::Ok);
        assert_eq!(
            diag_single.headline,
            "Connected · qwen3.5:27b (1 model available)"
        );
    }

    #[test]
    fn diagnose_connection_local_disables_reasoning_with_compact_budget() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let responses = [
                json_http(
                    "200 OK",
                    &json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}),
                ),
                json_http("200 OK", &json!({"data":[{"id":"qwen3.5:27b"}]})),
            ];
            for answer in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let content_len = head
                    .lines()
                    .find_map(|l| {
                        let (n, v) = l.split_once(':')?;
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    let _ = reader.read_exact(&mut body);
                }
                let _ = tx.send(serde_json::from_slice::<serde_json::Value>(&body).ok());
                let _ = stream.write_all(answer.as_bytes());
            }
        });

        let mut cfg = AiConfig::for_provider(Provider::Local);
        cfg.endpoint = Some(base);
        cfg.model = Some("qwen3.5:27b".into());
        let client = AiClient::new(&cfg, &HashMap::new(), &NoKeychain);
        let diag = client.diagnose_connection("Ollama", None, &[]);
        assert_eq!(diag.tone, DiagnosticTone::Ok);
        let first_req = rx.recv().unwrap().expect("chat completion payload");
        assert_eq!(first_req["reasoning_effort"], "none");
        assert_eq!(first_req["max_tokens"], 64);
        assert_eq!(first_req["temperature"], 0.2);
        server.join().unwrap();
    }
}
