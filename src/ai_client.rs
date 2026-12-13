//! The AI service: who to ask, how to word it, and how to read the answer.
//!
//! Ported from the original Write On (`Sources/WriteOn/AIClient.swift`, `AIWire.swift`,
//! `Credentials.swift`). Anything that speaks OpenAI's chat completions or Anthropic's
//! messages can answer, streaming server-sent events or answering all at once.
//!
//! - [`AiConfig`] names a provider (Anthropic, OpenAI, a gateway such as LunaRoute, or
//!   offline), the model, the address and where the key comes from: the keychain first,
//!   then environment variables. A key under LunaRoute's name is offered to LunaRoute only.
//! - [`AiClient::route`] decides once whether requests go out ([`Route::Live`]) or stay on
//!   this Mac ([`Route::Offline`]): offline when chosen, when a well-known service has no
//!   key, or when the address is unusable. Offline callers use the Studio passes
//!   (`crate::studio`) instead, as [`AiClient::alternatives`] does.
//! - [`Wire`] builds request bodies and headers and reads answers. A service that refuses
//!   a part of the request (`max_tokens`, `reasoning_effort`, `output_config`, …) is asked
//!   again without it, and that is remembered for the service. A model that runs out of
//!   room before saying anything is asked again with up to four times the room.
//! - Requests go over https with `/usr/bin/curl`, which reads the key and the body from
//!   its standard input, never its arguments. Plain http goes over std's `TcpStream`, and
//!   only to this Mac or its own network. Redirects are never followed.
//!
//! Nothing here prints or logs a key. Everything blocks: call it off the UI thread.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::ops::Range;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::studio;

pub const DEFAULT_GATEWAY: &str = "https://gw.lunaroute.com/v1";
pub const DEFAULT_GATEWAY_MODEL: &str = "glm-5.3";
pub const ANTHROPIC_ADDRESS: &str = "https://api.anthropic.com";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-4-5";
pub const OPENAI_ADDRESS: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4.1-mini";
/// The original app's keychain item, for a person who wants to reuse its key.
pub const ORIGINAL_KEYCHAIN_SERVICE: &str = "dev.iurysouza.writeon";
pub const DEFAULT_KEYCHAIN_ACCOUNT: &str = "LunaRoute API key";
pub const NO_KEY: &str = "No API key \u{2014} add one in Settings (\u{2318},)";
pub const IN_THE_CLEAR: &str =
    "Only an address on this Mac or its own network may be plain http. Use https.";
/// The most room a request is ever given.
pub const MOST_ROOM: u32 = 32_000;
/// How long the service may stay silent before the request gives up.
pub const DEFAULT_IDLE: Duration = Duration::from_secs(60);

const LUNAROUTE_KEY: &str = "LUNAROUTE_API_KEY";
const LUNAROUTE_ADDRESS: &str = "LUNAROUTE_BASE_URL";

// ---------------------------------------------------------------------------------------
// Configuration and credentials

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    Anthropic,
    OpenAi,
    /// Any service at an address, LunaRoute unless one is named. Its wire is chosen by
    /// `WRITEON_API_FORMAT` or guessed from the address.
    Gateway,
    Offline,
}

impl Provider {
    pub fn parse(name: &str) -> Option<Provider> {
        match name.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Some(Provider::Anthropic),
            "openai" | "open-ai" => Some(Provider::OpenAi),
            "gateway" | "lunaroute" => Some(Provider::Gateway),
            "offline" | "off" | "none" => Some(Provider::Offline),
            _ => None,
        }
    }

    pub fn default_address(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some(ANTHROPIC_ADDRESS),
            Provider::OpenAi => Some(OPENAI_ADDRESS),
            Provider::Gateway => Some(DEFAULT_GATEWAY),
            Provider::Offline => None,
        }
    }

    pub fn default_model(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some(DEFAULT_ANTHROPIC_MODEL),
            Provider::OpenAi => Some(DEFAULT_OPENAI_MODEL),
            Provider::Gateway => Some(DEFAULT_GATEWAY_MODEL),
            Provider::Offline => None,
        }
    }

    /// Environment variables that may hold the key, in the order they are read.
    pub fn default_key_env(self) -> Vec<String> {
        let names: &[&str] = match self {
            Provider::Anthropic => &["WRITEON_API_KEY", "ANTHROPIC_API_KEY"],
            Provider::OpenAi => &["WRITEON_API_KEY", "OPENAI_API_KEY"],
            Provider::Gateway => &[LUNAROUTE_KEY, "WRITEON_API_KEY"],
            Provider::Offline => &[],
        };
        names.iter().map(|n| n.to_string()).collect()
    }
}

/// What to ask and with what key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfig {
    pub provider: Provider,
    /// The model; the provider's default when `None`.
    pub model: Option<String>,
    /// The service's address (as far as `/v1`, or the whole endpoint); the provider's
    /// default when `None`.
    pub endpoint: Option<String>,
    /// Environment variables that may hold the key, in order.
    pub api_key_env: Vec<String>,
    /// Keychain generic-password service to read the key from first, if any.
    pub keychain_service: Option<String>,
    pub keychain_account: String,
    /// `openai` or `anthropic`, for a gateway; guessed from the address when `None`.
    pub format: Option<String>,
}

impl AiConfig {
    /// A provider with its defaults.
    pub fn for_provider(provider: Provider) -> AiConfig {
        AiConfig {
            provider,
            model: None,
            endpoint: None,
            api_key_env: provider.default_key_env(),
            keychain_service: None,
            keychain_account: DEFAULT_KEYCHAIN_ACCOUNT.to_string(),
            format: None,
        }
    }

    pub fn offline() -> AiConfig {
        AiConfig::for_provider(Provider::Offline)
    }

    /// Reads `THOUGHTBOX_AI_PROVIDER` (anthropic, openai, gateway, offline; gateway by
    /// default, as the original), `WRITEON_BASE_URL` or `LUNAROUTE_BASE_URL`,
    /// `WRITEON_MODEL`, `WRITEON_API_FORMAT` and `THOUGHTBOX_KEYCHAIN_SERVICE`.
    pub fn from_env(env: &HashMap<String, String>) -> AiConfig {
        let get = |name: &str| present(env.get(name).map(String::as_str));
        let provider = get("THOUGHTBOX_AI_PROVIDER")
            .and_then(|p| Provider::parse(&p))
            .unwrap_or(Provider::Gateway);
        let mut config = AiConfig::for_provider(provider);
        config.endpoint = get("WRITEON_BASE_URL").or_else(|| get(LUNAROUTE_ADDRESS));
        config.model = get("WRITEON_MODEL");
        config.format = get("WRITEON_API_FORMAT");
        config.keychain_service = get("THOUGHTBOX_KEYCHAIN_SERVICE");
        config
    }
}

/// Where a key was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Keychain,
    Environment,
}

impl KeySource {
    pub fn describe(self) -> &'static str {
        match self {
            KeySource::Keychain => "saved in the keychain",
            KeySource::Environment => "from the app\u{2019}s environment",
        }
    }
}

/// An API key. Its `Debug` never shows the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    value: String,
    pub source: KeySource,
}

impl Key {
    pub fn new(value: impl Into<String>, source: KeySource) -> Key {
        Key {
            value: value.into(),
            source,
        }
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({:?}, <redacted>)", self.source)
    }
}

/// A place keys are saved.
pub trait Keychain: Send + Sync {
    fn find(&self, service: &str, account: &str) -> Option<String>;
}

/// No keychain at all.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoKeychain;

impl Keychain for NoKeychain {
    fn find(&self, _service: &str, _account: &str) -> Option<String> {
        None
    }
}

/// Keys held in memory, for tests and scripted runs.
#[derive(Debug, Clone, Default)]
pub struct MemoryKeychain(pub HashMap<(String, String), String>);

impl MemoryKeychain {
    pub fn with(service: &str, account: &str, key: &str) -> MemoryKeychain {
        let mut keys = HashMap::new();
        keys.insert((service.to_string(), account.to_string()), key.to_string());
        MemoryKeychain(keys)
    }
}

impl Keychain for MemoryKeychain {
    fn find(&self, service: &str, account: &str) -> Option<String> {
        self.0
            .get(&(service.to_string(), account.to_string()))
            .cloned()
    }
}

/// The macOS login keychain through `/usr/bin/security`. Never consulted under
/// `cargo test`, off macOS, or with `THOUGHTBOX_KEYCHAIN=off`, so a test can never raise
/// the system's "allow access" prompt. Gives up after ten seconds; the item's own access
/// list decides whether macOS asks.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

impl SystemKeychain {
    pub fn enabled() -> bool {
        let off = std::env::var("THOUGHTBOX_KEYCHAIN")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "no"));
        !cfg!(test) && cfg!(target_os = "macos") && !off
    }
}

impl Keychain for SystemKeychain {
    fn find(&self, service: &str, account: &str) -> Option<String> {
        if !SystemKeychain::enabled() {
            return None;
        }
        let child = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", service, "-a", account, "-w"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let output = wait_with_deadline(child, Duration::from_secs(10))?;
        present(std::str::from_utf8(&output).ok())
    }
}

fn wait_with_deadline(mut child: Child, deadline: Duration) -> Option<Vec<u8>> {
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let mut out = Vec::new();
                child.stdout.take()?.read_to_end(&mut out).ok()?;
                return Some(out);
            }
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if began.elapsed() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn present(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

// ---------------------------------------------------------------------------------------
// Addresses

/// A web address split the way the endpoint rules need it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Web {
    https: bool,
    /// `user@host:port` as written (user parts are refused).
    authority: String,
    /// Lowercased, without brackets or a trailing dot.
    host: String,
    port: u16,
    /// Percent-encoded path, possibly empty.
    path: String,
    /// `?query` and `#fragment`, as written.
    rest: String,
}

impl Web {
    fn parse(address: &str) -> Option<Web> {
        let address = address.trim();
        let (scheme, after) = address.split_once("://")?;
        let https = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let (authority, tail) = after.split_at(end);
        if authority.is_empty()
            || authority.contains('@')
            || authority.contains(char::is_whitespace)
        {
            return None;
        }
        let split = tail.find(['?', '#']).unwrap_or(tail.len());
        let (path, rest) = tail.split_at(split);
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (inside, after) = v6.split_once(']')?;
                (inside.to_string(), after.strip_prefix(':'))
            }
            None => match authority.rsplit_once(':') {
                Some((host, port)) => (host.to_string(), Some(port)),
                None => (authority.to_string(), None),
            },
        };
        let port = match port {
            Some(p) => p.parse().ok()?,
            None if https => 443,
            None => 80,
        };
        let mut host = host.to_ascii_lowercase();
        if host.ends_with('.') {
            host.pop();
        }
        (!host.is_empty()).then(|| Web {
            https,
            authority: authority.to_string(),
            host,
            port,
            path: path.to_string(),
            rest: rest.to_string(),
        })
    }

    fn with_path(&self, path: &str) -> String {
        let scheme = if self.https { "https" } else { "http" };
        format!("{scheme}://{}{path}{}", self.authority, self.rest)
    }

    /// `host:port` as a request names it.
    fn host_header(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// The host is this Mac.
pub fn is_on_this_mac(address: &str) -> bool {
    Web::parse(address)
        .is_some_and(|w| matches!(w.host.as_str(), "127.0.0.1" | "localhost" | "::1"))
}

/// The host is this Mac or on its own network, so plain http is allowed. A number is
/// taken at its word only when written as four decimal parts.
pub fn is_nearby(address: &str) -> bool {
    Web::parse(address).is_some_and(|w| host_is_nearby(&w.host))
}

fn host_is_nearby(host: &str) -> bool {
    if host.contains(':') {
        return host == "::1"
            || host.starts_with("fe80:")
            || host.starts_with("fc")
            || host.starts_with("fd");
    }
    if host.starts_with("0x") || host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        let numbers: Vec<Option<u8>> = host
            .split('.')
            .map(|part| part.parse::<u8>().ok().filter(|n| n.to_string() == part))
            .collect();
        let [Some(first), Some(second), Some(_), Some(_)] = numbers[..] else {
            return false;
        };
        return matches!(
            (first, second),
            (127, _) | (10, _) | (192, 168) | (169, 254) | (172, 16..=31)
        );
    }
    !host.is_empty() && (!host.contains('.') || host.ends_with(".local"))
}

fn is_lunaroute(endpoint: &Web, said: Option<&str>) -> bool {
    if endpoint.host == "lunaroute.com" || endpoint.host.ends_with(".lunaroute.com") {
        return true;
    }
    said.and_then(Web::parse)
        .is_some_and(|theirs| theirs.host == endpoint.host && theirs.port == endpoint.port)
}

/// Services that always want a key: going there without one would only be refused.
fn is_usual(endpoint: &Web) -> bool {
    [DEFAULT_GATEWAY, ANTHROPIC_ADDRESS, OPENAI_ADDRESS]
        .iter()
        .filter_map(|a| Web::parse(a))
        .any(|w| w.host == endpoint.host)
}

// ---------------------------------------------------------------------------------------
// The wire (`AIWire.swift`)

/// How a service is spoken to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Wire {
    OpenAi,
    Anthropic,
}

/// One message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Message {
        Message {
            role: "system".into(),
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Message {
        Message {
            role: "user".into(),
            content: content.into(),
        }
    }
}

/// What is asked, before it is worded for a wire.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Asked {
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
    /// How hard to think: low, medium, high.
    pub effort: Option<String>,
    pub schema: Option<Value>,
}

/// Parts of a request a service may refuse as the app words them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// `max_tokens`, which OpenAI's reasoning models want as `max_completion_tokens`.
    Room,
    Effort,
    /// `reasoning_effort` in a request worded Anthropic's way, as LunaRoute takes it.
    EffortForLunaRoute,
    Shape,
    Config,
}

/// What one line (or the whole) of an answer says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Heard {
    pub text: Option<String>,
    /// The answer said it is finished.
    pub finished: bool,
    /// The answer ran out of room.
    pub cut_short: bool,
    /// Nothing more will come.
    pub over: bool,
}

/// The service reported an error inside its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed(pub Value);

impl Wire {
    pub fn named(word: &str) -> Option<Wire> {
        match word.trim().to_ascii_lowercase().as_str() {
            "openai" => Some(Wire::OpenAi),
            "anthropic" => Some(Wire::Anthropic),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Wire::OpenAi => "OpenAI-style",
            Wire::Anthropic => "Anthropic-style",
        }
    }

    /// The wire an address implies: by its path, else Anthropic's own host, else OpenAI.
    pub fn taken_for(address: &str) -> Wire {
        let Some(web) = Web::parse(address) else {
            return Wire::OpenAi;
        };
        let path = web.path.to_ascii_lowercase();
        if path.ends_with("/chat/completions") {
            Wire::OpenAi
        } else if path.ends_with("/messages")
            || web.host == "anthropic.com"
            || web.host.ends_with(".anthropic.com")
        {
            Wire::Anthropic
        } else {
            Wire::OpenAi
        }
    }

    fn mine(self) -> &'static str {
        match self {
            Wire::OpenAi => "/chat/completions",
            Wire::Anthropic => "/messages",
        }
    }

    fn others(self) -> &'static str {
        match self {
            Wire::OpenAi => "/messages",
            Wire::Anthropic => "/chat/completions",
        }
    }

    /// Where requests to the service at `address` go. OpenAI's way the address runs to
    /// `/v1` and `chat/completions` follows; Anthropic's way it stops short of `/v1` and
    /// `v1/messages` follows (one with `/v1` is taken too). An address that is already the
    /// whole endpoint stands; one that is the other wire's endpoint is taken back first.
    pub fn endpoint(self, address: &str) -> Option<String> {
        let web = Web::parse(address)?;
        let mut path = web.path.trim_end_matches('/').to_string();
        if !path.to_ascii_lowercase().ends_with(self.mine()) {
            if path.to_ascii_lowercase().ends_with(self.others()) {
                path.truncate(path.len() - self.others().len());
                path = path.trim_end_matches('/').to_string();
            }
            if self == Wire::Anthropic && !path.to_ascii_lowercase().ends_with("/v1") {
                path.push_str("/v1/messages");
            } else {
                path.push_str(self.mine());
            }
        }
        Some(web.with_path(&path))
    }

    /// The service's list of models, beside its endpoint.
    pub fn models_beside(self, endpoint: &str) -> Option<String> {
        let web = Web::parse(endpoint)?;
        let mut path = web.path.clone();
        if path.to_ascii_lowercase().ends_with(self.mine()) {
            path.truncate(path.len() - self.mine().len());
        }
        Some(web.with_path(&format!("{path}/models")))
    }

    fn sign(self, headers: &mut Vec<(String, String)>, key: Option<&str>) {
        match self {
            Wire::OpenAi => {
                if let Some(key) = key {
                    headers.push(("Authorization".into(), format!("Bearer {key}")));
                }
            }
            Wire::Anthropic => {
                headers.push(("anthropic-version".into(), "2023-06-01".into()));
                if let Some(key) = key {
                    headers.push(("x-api-key".into(), key.into()));
                }
            }
        }
    }

    /// Headers for a request to the endpoint.
    pub fn headers(self, key: Option<&str>) -> Vec<(String, String)> {
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "text/event-stream".to_string()),
        ];
        self.sign(&mut headers, key);
        headers
    }

    /// Headers for the list of models.
    pub fn listing_headers(self, key: Option<&str>) -> Vec<(String, String)> {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        self.sign(&mut headers, key);
        headers
    }

    /// What was asked, worded this way. LunaRoute's Anthropic endpoint reads the effort
    /// under OpenAI's name, so it is given it under both.
    pub fn body(self, asked: &Asked, model: &str, luna_routes: bool) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(model));
        body.insert("stream".into(), json!(true));
        match self {
            Wire::OpenAi => {
                body.insert("messages".into(), json!(asked.messages));
                if let Some(most) = asked.max_tokens {
                    body.insert("max_tokens".into(), json!(most));
                }
                if let Some(effort) = &asked.effort {
                    body.insert("reasoning_effort".into(), json!(effort));
                }
                if let Some(schema) = &asked.schema {
                    body.insert(
                        "response_format".into(),
                        json!({
                            "type": "json_schema",
                            "json_schema": { "name": "answer", "strict": true, "schema": schema },
                        }),
                    );
                }
            }
            Wire::Anthropic => {
                let (system, said): (Vec<&Message>, Vec<&Message>) =
                    asked.messages.iter().partition(|m| m.role == "system");
                let mut system: Vec<String> = system.iter().map(|m| m.content.clone()).collect();
                let mut config = Map::new();
                if let Some(effort) = &asked.effort {
                    config.insert("effort".into(), json!(effort));
                    if luna_routes {
                        body.insert("reasoning_effort".into(), json!(effort));
                    }
                }
                if let Some(schema) = &asked.schema {
                    config.insert(
                        "format".into(),
                        json!({ "type": "json_schema", "schema": schema }),
                    );
                    // And in words: a service that holds no answer to a schema would
                    // otherwise answer in prose.
                    system.push(format!(
                        "Answer with one JSON object and nothing else: no words before or after it, and no code fence. It must fit this JSON schema: {}",
                        sorted_json(schema)
                    ));
                }
                body.insert("messages".into(), json!(said));
                body.insert("max_tokens".into(), json!(asked.max_tokens.unwrap_or(4096)));
                if !system.is_empty() {
                    body.insert("system".into(), json!(system.join("\n\n")));
                }
                if !config.is_empty() {
                    body.insert("output_config".into(), Value::Object(config));
                }
            }
        }
        Value::Object(body)
    }

    /// Parts that may be refused, narrowest first.
    pub fn parts(self) -> &'static [Part] {
        match self {
            Wire::OpenAi => &[Part::Room, Part::Effort],
            Wire::Anthropic => &[
                Part::EffortForLunaRoute,
                Part::Effort,
                Part::Shape,
                Part::Config,
            ],
        }
    }

    /// Whether a refusal names `part` of `body`.
    pub fn refuses(self, part: Part, body: &Value, refusal: &str) -> bool {
        let said = refusal.to_ascii_lowercase();
        let config = body.get("output_config");
        let has = |key: &str| body.get(key).is_some();
        let in_config = |key: &str| config.and_then(|c| c.get(key)).is_some();
        match (self, part) {
            // A refusal may name the room for another reason (more than the model can
            // write), which another name would not cure. So it must also say it does not
            // know the name, or give the other one.
            (Wire::OpenAi, Part::Room) => {
                has("max_tokens")
                    && said.contains("max_tokens")
                    && [
                        "max_completion_tokens",
                        "unsupported",
                        "not supported",
                        "unknown",
                        "unrecognized",
                        "unrecognised",
                        "unexpected",
                        "not permitted",
                        "not allowed",
                    ]
                    .iter()
                    .any(|w| said.contains(w))
            }
            (Wire::OpenAi, Part::Effort) | (Wire::Anthropic, Part::EffortForLunaRoute) => {
                has("reasoning_effort") && said.contains("reasoning_effort")
            }
            (Wire::Anthropic, Part::Effort) => {
                in_config("effort")
                    && names_word(&said, "effort", |c| c.is_ascii_alphabetic() || c == '-')
            }
            (Wire::Anthropic, Part::Shape) => {
                in_config("format")
                    && ["format", "schema", "structured"]
                        .iter()
                        .any(|w| names_word(&said, w, |c| c.is_ascii_alphabetic()))
            }
            (Wire::Anthropic, Part::Config) => config.is_some() && said.contains("output_config"),
            _ => false,
        }
    }

    /// Leaves `part` out of `body`, or renames it.
    pub fn fit(self, part: Part, body: &mut Value) {
        let Some(body) = body.as_object_mut() else {
            return;
        };
        let leave_out = |body: &mut Map<String, Value>, name: &str| {
            if let Some(Value::Object(config)) = body.get_mut("output_config") {
                config.remove(name);
                if config.is_empty() {
                    body.remove("output_config");
                }
            }
        };
        match (self, part) {
            (Wire::OpenAi, Part::Room) => {
                if let Some(most) = body.remove("max_tokens") {
                    body.insert("max_completion_tokens".into(), most);
                }
            }
            (Wire::OpenAi, Part::Effort) | (Wire::Anthropic, Part::EffortForLunaRoute) => {
                body.remove("reasoning_effort");
            }
            (Wire::Anthropic, Part::Effort) => leave_out(body, "effort"),
            (Wire::Anthropic, Part::Shape) => leave_out(body, "format"),
            (Wire::Anthropic, Part::Config) => {
                body.remove("output_config");
            }
            _ => {}
        }
    }

    /// One line of a server-sent event stream.
    pub fn hear(self, line: &str) -> Result<Heard, Failed> {
        let Some(payload) = line.strip_prefix("data:") else {
            return Ok(Heard::default());
        };
        let payload = payload.trim();
        if payload == "[DONE]" {
            return Ok(Heard {
                finished: true,
                over: true,
                ..Heard::default()
            });
        }
        let Ok(Value::Object(event)) = serde_json::from_str::<Value>(payload) else {
            return Ok(Heard::default());
        };
        let mut heard = Heard::default();
        match self {
            Wire::OpenAi => {
                if let Some(error) = event.get("error") {
                    return Err(Failed(error.clone()));
                }
                let choice = event.get("choices").and_then(|c| c.get(0));
                if let Some(text) = choice
                    .and_then(|c| c.pointer("/delta/content"))
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                {
                    heard.text = Some(text.to_string());
                }
                if let Some(reason) = choice
                    .and_then(|c| c.get("finish_reason"))
                    .and_then(Value::as_str)
                {
                    if reason == "length" {
                        heard.cut_short = true;
                    } else {
                        heard.finished = true;
                    }
                }
            }
            Wire::Anthropic => {
                let kind = event.get("type").and_then(Value::as_str);
                if let Some(error) = event.get("error")
                    && kind.unwrap_or("error") == "error"
                {
                    return Err(Failed(error.clone()));
                }
                match kind {
                    Some("content_block_delta") => {
                        let delta = event.get("delta");
                        if delta.and_then(|d| d.get("type")).and_then(Value::as_str)
                            == Some("text_delta")
                            && let Some(text) = delta
                                .and_then(|d| d.get("text"))
                                .and_then(Value::as_str)
                                .filter(|t| !t.is_empty())
                        {
                            heard.text = Some(text.to_string());
                        }
                    }
                    Some("message_delta") => {
                        stopped(
                            event
                                .get("delta")
                                .and_then(|d| d.get("stop_reason"))
                                .and_then(Value::as_str),
                            &mut heard,
                        )?;
                    }
                    Some("message_stop") => {
                        heard.finished = true;
                        heard.over = true;
                    }
                    _ => {}
                }
            }
        }
        Ok(heard)
    }

    /// A whole answer, from a service that does not stream.
    pub fn whole(self, data: &[u8]) -> Result<Heard, Failed> {
        let answer: Value = serde_json::from_slice(data).unwrap_or(Value::Null);
        if let Some(error) = answer.get("error") {
            return Err(Failed(error.clone()));
        }
        let mut heard = Heard {
            finished: true,
            over: true,
            ..Heard::default()
        };
        match self {
            Wire::OpenAi => {
                let choice = answer.get("choices").and_then(|c| c.get(0));
                heard.text = choice
                    .and_then(|c| c.pointer("/message/content"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                heard.cut_short = choice
                    .and_then(|c| c.get("finish_reason"))
                    .and_then(Value::as_str)
                    == Some("length");
            }
            Wire::Anthropic => {
                let text: String = answer
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect();
                heard.text = Some(text);
                stopped(
                    answer.get("stop_reason").and_then(Value::as_str),
                    &mut heard,
                )?;
            }
        }
        Ok(heard)
    }
}

fn stopped(reason: Option<&str>, heard: &mut Heard) -> Result<(), Failed> {
    match reason {
        None => {}
        Some("max_tokens") => heard.cut_short = true,
        Some("refusal") => return Err(Failed(json!("the model declined to answer"))),
        Some("model_context_window_exceeded") => {
            return Err(Failed(json!(
                "the piece and the answer together are more than the model can hold"
            )));
        }
        Some(_) => heard.finished = true,
    }
    Ok(())
}

/// `word` in `said` with no letter (or `forbidden` character) right before it and no
/// ASCII letter right after it.
fn names_word(said: &str, word: &str, forbidden_before: impl Fn(char) -> bool) -> bool {
    said.match_indices(word).any(|(at, _)| {
        let before = said[..at].chars().next_back();
        let after = said[at + word.len()..].chars().next();
        !before.is_some_and(&forbidden_before) && !after.is_some_and(|c| c.is_ascii_alphabetic())
    })
}

/// JSON with object keys sorted, whatever order the map keeps.
fn sorted_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let inner: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", Value::String(k.clone()), sorted_json(&map[k])))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(sorted_json).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

/// Model names a service's list says can answer this app. Where the list says what
/// models can do, only those that chat this wire's way and keep to a schema (or, asked
/// Anthropic's way, support messages); where it says nothing of that, all of them.
pub fn usable_models(data: &[u8], wire: Wire) -> Vec<String> {
    let Ok(listing) = serde_json::from_slice::<Value>(data) else {
        return Vec::new();
    };
    let Some(models) = listing.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let chats = match wire {
        Wire::OpenAi => "openai_chat",
        Wire::Anthropic => "anthropic_messages",
    };
    let tells = models
        .iter()
        .any(|m| m.get("capabilities").is_some_and(Value::is_object));
    let mut names: Vec<String> = models
        .iter()
        .filter_map(|model| {
            let id = model
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())?;
            if !tells {
                return Some(id.to_string());
            }
            let can = model.get("capabilities");
            let yes =
                |key: &str| can.and_then(|c| c.get(key)).and_then(Value::as_bool) == Some(true);
            let messages = can
                .and_then(|c| c.pointer("/messages/supported"))
                .and_then(Value::as_bool)
                == Some(true);
            ((yes(chats) && yes("json_schema")) || (wire == Wire::Anthropic && messages))
                .then(|| id.to_string())
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

// ---------------------------------------------------------------------------------------
// Routing

/// Why requests stay on this Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineReason {
    /// Offline was chosen.
    Chosen,
    /// A service that wants a key has none.
    NoKey,
    /// The address is not a web address.
    NotAnAddress,
    /// The address is plain http and not on this Mac's network.
    InTheClear,
}

impl OfflineReason {
    pub fn message(self) -> &'static str {
        match self {
            OfflineReason::Chosen => "AI is offline: the built-in Studio passes answer instead.",
            OfflineReason::NoKey => NO_KEY,
            OfflineReason::NotAnAddress => {
                "The address in Settings (\u{2318},) is not a web address."
            }
            OfflineReason::InTheClear => IN_THE_CLEAR,
        }
    }
}

/// A service requests go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub wire: Wire,
    pub endpoint: String,
    pub model: String,
    pub key: Option<Key>,
    pub luna_routes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Live(Live),
    Offline(OfflineReason),
}

/// Decides where requests go from a config, the environment and a keychain.
pub fn resolve(config: &AiConfig, env: &HashMap<String, String>, keychain: &dyn Keychain) -> Route {
    let Some(address) = config
        .endpoint
        .clone()
        .or_else(|| config.provider.default_address().map(str::to_string))
    else {
        return Route::Offline(OfflineReason::Chosen);
    };
    let wire = match config.provider {
        Provider::Anthropic => Wire::Anthropic,
        Provider::OpenAi => Wire::OpenAi,
        _ => config
            .format
            .as_deref()
            .and_then(Wire::named)
            .unwrap_or_else(|| Wire::taken_for(&address)),
    };
    let Some(endpoint) = wire.endpoint(&address) else {
        return Route::Offline(OfflineReason::NotAnAddress);
    };
    let web = Web::parse(&endpoint).expect("an endpoint is a web address");
    if !web.https && !host_is_nearby(&web.host) {
        return Route::Offline(OfflineReason::InTheClear);
    }
    let luna_routes = is_lunaroute(&web, env.get(LUNAROUTE_ADDRESS).map(String::as_str));
    let saved = config
        .keychain_service
        .as_deref()
        .and_then(|service| present(keychain.find(service, &config.keychain_account).as_deref()))
        .map(|v| Key::new(v, KeySource::Keychain));
    let key = saved.or_else(|| {
        config
            .api_key_env
            .iter()
            // A key under LunaRoute's name goes to LunaRoute only.
            .filter(|name| luna_routes || name.as_str() != LUNAROUTE_KEY)
            .find_map(|name| present(env.get(name).map(String::as_str)))
            .map(|v| Key::new(v, KeySource::Environment))
    });
    if key.is_none() && is_usual(&web) {
        return Route::Offline(OfflineReason::NoKey);
    }
    let model = config
        .model
        .clone()
        .or_else(|| config.provider.default_model().map(str::to_string))
        .unwrap_or_else(|| DEFAULT_GATEWAY_MODEL.to_string());
    Route::Live(Live {
        wire,
        endpoint,
        model,
        key,
        luna_routes,
    })
}

// ---------------------------------------------------------------------------------------
// Errors

/// A request the service refused.
#[derive(Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    /// The first line of its message, the key blanked, at most 140 characters.
    pub said: Option<String>,
    /// Whether a key was sent.
    pub keyed: bool,
    /// The start of what it sent, read for the names of refused parts, never shown.
    whole: String,
}

impl fmt::Debug for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refusal")
            .field("status", &self.status)
            .field("said", &self.said)
            .field("keyed", &self.keyed)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    Offline(OfflineReason),
    Refused(Refusal),
    /// The service reported an error in its answer.
    Failed(String),
    /// The answer ran out of room.
    CutShort,
    Timeout,
    Unreachable,
    Lost,
    Insecure,
    Other(String),
}

impl AiError {
    /// One line a person can read.
    pub fn reason(&self) -> String {
        match self {
            AiError::Offline(reason) => reason.message().to_string(),
            AiError::Refused(r) => match r.status {
                401 | 403 if r.keyed => format!(
                    "The key was not accepted ({}). Check it in Settings (\u{2318},).",
                    r.status
                ),
                401 | 403 => format!(
                    "This service wants a key ({}). Add one in Settings (\u{2318},).",
                    r.status
                ),
                300..=399 => format!(
                    "The address in Settings (\u{2318},) sends requests on elsewhere ({}), and they are not followed.",
                    r.status
                ),
                429 => "Too many requests, or out of quota (429). Try again in a moment.".into(),
                500.. => format!(
                    "The AI service had a problem ({}). Try again in a moment.",
                    r.status
                ),
                status => match &r.said {
                    Some(said) => format!("The request was refused ({status}): {said}"),
                    None => format!("The request was refused ({status})."),
                },
            },
            AiError::Failed(said) => format!("The AI service had a problem: {said}"),
            AiError::CutShort => {
                "The AI ran out of room before it finished its answer. Try again.".into()
            }
            AiError::Timeout => "The AI took too long to answer.".into(),
            AiError::Unreachable => {
                "Could not reach the AI service. Check the network, and the address in Settings (\u{2318},)."
                    .into()
            }
            AiError::Lost => "The connection was lost before the answer was complete.".into(),
            AiError::Insecure => "A secure connection to the AI service could not be made.".into(),
            AiError::Other(_) => "The request to the AI service failed.".into(),
        }
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason())
    }
}

impl std::error::Error for AiError {}

fn io_error(error: &io::Error) -> AiError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => AiError::Timeout,
        io::ErrorKind::ConnectionRefused
        | io::ErrorKind::NotFound
        | io::ErrorKind::HostUnreachable
        | io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::AddrNotAvailable => AiError::Unreachable,
        _ => AiError::Lost,
    }
}

/// The first line of an error's message, the key blanked, cut at 140 characters.
fn words_of(error: &Value, key: Option<&str>) -> Option<String> {
    let said = error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())?;
    let line = said.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let clean = match key {
        Some(key) if !key.is_empty() => line.replace(key, "(the key)"),
        _ => line.to_string(),
    };
    Some(if clean.chars().count() > 140 {
        format!("{}\u{2026}", clean.chars().take(140).collect::<String>())
    } else {
        clean
    })
}

fn words_in(body: &[u8], key: Option<&str>) -> Option<String> {
    let object: Value = serde_json::from_slice(body).ok()?;
    let object = object.as_object()?;
    words_of(object.get("error").or_else(|| object.get("message"))?, key)
}

// ---------------------------------------------------------------------------------------
// Transport

struct Response {
    status: u16,
    mime: String,
    body: Box<dyn BufRead>,
    /// curl, to be waited for once the body is read.
    child: Option<Child>,
}

impl Response {
    /// After the body: curl's exit says why a stream stopped early.
    fn finish(mut self) -> Option<AiError> {
        let mut child = self.child.take()?;
        drop(self.body);
        let status = child.wait().ok()?;
        curl_error(status.code(), "")
    }
}

fn exchange(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    idle: Duration,
) -> Result<Response, AiError> {
    let web = Web::parse(url).ok_or(AiError::Offline(OfflineReason::NotAnAddress))?;
    if web.https {
        exchange_curl(method, url, headers, body, idle, false)
    } else if host_is_nearby(&web.host) {
        exchange_plain(method, &web, headers, body, idle)
    } else {
        Err(AiError::Offline(OfflineReason::InTheClear))
    }
}

fn exchange_plain(
    method: &str,
    web: &Web,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    idle: Duration,
) -> Result<Response, AiError> {
    let addresses: Vec<_> = (web.host.as_str(), web.port)
        .to_socket_addrs()
        .map_err(|_| AiError::Unreachable)?
        .collect();
    let mut stream = addresses
        .iter()
        .find_map(|a| TcpStream::connect_timeout(a, idle.min(Duration::from_secs(15))).ok())
        .ok_or(AiError::Unreachable)?;
    stream
        .set_read_timeout(Some(idle))
        .map_err(|e| io_error(&e))?;
    stream
        .set_write_timeout(Some(idle))
        .map_err(|e| io_error(&e))?;
    let target = if web.path.is_empty() { "/" } else { &web.path };
    let query = web.rest.split('#').next().unwrap_or("");
    let mut head = format!(
        "{method} {target}{query} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: Thoughtbox-RS\r\n",
        web.host_header()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|e| io_error(&e))?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|e| io_error(&e))?;
    }
    let mut reader = BufReader::new(stream);
    let (status, fields) = read_head(&mut reader)?.ok_or(AiError::Lost)?;
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let mime = mime_of(field("content-type"));
    let body: Box<dyn BufRead> =
        if field("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
            Box::new(BufReader::new(Chunked {
                inner: reader,
                left: 0,
                done: false,
            }))
        } else if let Some(length) = field("content-length").and_then(|v| v.parse::<u64>().ok()) {
            Box::new(reader.take(length))
        } else {
            Box::new(reader)
        };
    Ok(Response {
        status,
        mime,
        body,
        child: None,
    })
}

fn mime_of(content_type: Option<&str>) -> String {
    content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// A status line and header fields, skipping any 1xx answers. `None` at a clean end.
/// A status code and header fields.
type Head = (u16, Vec<(String, String)>);

fn read_head(reader: &mut impl BufRead) -> Result<Option<Head>, AiError> {
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|e| io_error(&e))?;
        if read == 0 {
            return Ok(None);
        }
        let status: u16 = line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or(AiError::Lost)?;
        let mut fields = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).map_err(|e| io_error(&e))? == 0 {
                return Err(AiError::Lost);
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                fields.push((name.trim().to_string(), value.trim().to_string()));
            }
        }
        if !(100..200).contains(&status) {
            return Ok(Some((status, fields)));
        }
    }
}

/// Reads a chunked body as it arrives.
struct Chunked<R> {
    inner: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut line = String::new();
            if self.inner.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let size = line.trim().split(';').next().unwrap_or("").trim();
            self.left = usize::from_str_radix(size, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let want = buf.len().min(self.left);
        let got = self.inner.read(&mut buf[..want])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= got;
        if self.left == 0 {
            let mut end = [0u8; 2];
            self.inner.read_exact(&mut end)?;
        }
        Ok(got)
    }
}

/// curl's config syntax for one quoted value.
fn curl_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What curl reads on its standard input: the address, headers (the key among them) and
/// the body, so none of it shows in the process list.
fn curl_config(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> String {
    let mut config = format!(
        "url = {}\nrequest = {}\n",
        curl_quote(url),
        curl_quote(method)
    );
    // No `Expect: 100-continue` pause before a large body.
    config.push_str("header = \"Expect:\"\n");
    for (name, value) in headers {
        config.push_str(&format!(
            "header = {}\n",
            curl_quote(&format!("{name}: {value}"))
        ));
    }
    if let Some(body) = body {
        config.push_str(&format!(
            "data-binary = {}\n",
            curl_quote(&String::from_utf8_lossy(body))
        ));
    }
    config
}

fn exchange_curl(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    idle: Duration,
    allow_http: bool,
) -> Result<Response, AiError> {
    let idle_seconds = idle.as_secs().max(1).to_string();
    let mut child = Command::new("/usr/bin/curl")
        .args([
            "--silent",
            "--show-error",
            "--no-buffer",
            "--dump-header",
            "-",
        ])
        .args(["--proto", if allow_http { "=http,https" } else { "=https" }])
        .args([
            "--connect-timeout",
            "15",
            "--speed-limit",
            "1",
            "--speed-time",
        ])
        .arg(&idle_seconds)
        .args(["--user-agent", "Thoughtbox-RS", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AiError::Other(e.to_string()))?;
    let config = curl_config(method, url, headers, body);
    {
        let mut stdin = child.stdin.take().ok_or(AiError::Lost)?;
        stdin
            .write_all(config.as_bytes())
            .map_err(|e| io_error(&e))?;
    }
    let mut reader = BufReader::new(child.stdout.take().ok_or(AiError::Lost)?);
    let head = read_head(&mut reader);
    let (status, fields) = match head {
        Ok(Some(head)) => head,
        other => {
            let status = child.wait().ok().and_then(|s| s.code());
            let mut said = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut said);
            }
            return Err(curl_error(status, &said).unwrap_or(match other {
                Err(error) => error,
                _ => AiError::Lost,
            }));
        }
    };
    let mime = mime_of(
        fields
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.as_str()),
    );
    Ok(Response {
        status,
        mime,
        body: Box::new(reader),
        child: Some(child),
    })
}

fn curl_error(code: Option<i32>, said: &str) -> Option<AiError> {
    match code? {
        0 => None,
        6 | 7 => Some(AiError::Unreachable),
        28 => Some(AiError::Timeout),
        35 | 51 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 => {
            Some(AiError::Insecure)
        }
        18 | 52 | 55 | 56 | 92 => Some(AiError::Lost),
        code => Some(AiError::Other(format!(
            "curl exited {code}: {}",
            said.trim()
        ))),
    }
}

// ---------------------------------------------------------------------------------------
// The client

/// What a finished request used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub model: String,
    pub key_source: Option<KeySource>,
}

/// Who wrote a completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Live { model: String },
    Offline(OfflineReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub text: String,
    pub source: Source,
}

/// Alternatives for part of a paragraph, from the service or from Studio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alternatives {
    pub source: Source,
    pub suggestions: Vec<studio::Suggestion>,
}

/// Asks the AI service, or says it is offline.
#[derive(Debug)]
pub struct AiClient {
    route: Route,
    idle: Duration,
    /// Parts each service refuses, by `endpoint model`, for as long as the client lives.
    ways: Mutex<HashMap<String, Vec<Part>>>,
}

impl AiClient {
    pub fn new(
        config: &AiConfig,
        env: &HashMap<String, String>,
        keychain: &dyn Keychain,
    ) -> AiClient {
        AiClient::with_route(resolve(config, env, keychain))
    }

    /// From this process's environment and the system keychain (disabled under test).
    pub fn from_environment(config: &AiConfig) -> AiClient {
        let env: HashMap<String, String> = std::env::vars().collect();
        AiClient::new(config, &env, &SystemKeychain)
    }

    pub fn with_route(route: Route) -> AiClient {
        AiClient {
            route,
            idle: DEFAULT_IDLE,
            ways: Mutex::new(HashMap::new()),
        }
    }

    pub fn offline() -> AiClient {
        AiClient::with_route(Route::Offline(OfflineReason::Chosen))
    }

    /// How long the service may stay silent.
    pub fn with_idle(mut self, idle: Duration) -> AiClient {
        self.idle = idle;
        self
    }

    pub fn route(&self) -> &Route {
        &self.route
    }

    pub fn is_live(&self) -> bool {
        matches!(self.route, Route::Live(_))
    }

    /// The model in force, never the key.
    pub fn model(&self) -> Option<&str> {
        match &self.route {
            Route::Live(live) => Some(&live.model),
            Route::Offline(_) => None,
        }
    }

    fn live(&self) -> Result<&Live, AiError> {
        match &self.route {
            Route::Live(live) => Ok(live),
            Route::Offline(reason) => Err(AiError::Offline(*reason)),
        }
    }

    /// Asks, handing on the answer's text as it streams in. Retries without parts the
    /// service refuses, and with more room when a model ran out before saying a word.
    pub fn ask(&self, asked: &Asked, on_text: &mut dyn FnMut(&str)) -> Result<Answer, AiError> {
        let live = self.live()?;
        let wire = live.wire;
        let service = format!("{} {}", live.endpoint, live.model);
        let mut known = self.known(&service);
        let mut parts = known.clone();
        let mut room = 1u32;
        let worded = |parts: &[Part], room: u32| {
            let mut asked = asked.clone();
            if let Some(most) = asked.max_tokens {
                asked.max_tokens = Some(most.max(most.saturating_mul(room).min(MOST_ROOM)));
            }
            let mut body = wire.body(&asked, &live.model, live.luna_routes);
            for part in wire.parts().iter().filter(|p| parts.contains(p)) {
                wire.fit(*part, &mut body);
            }
            body
        };
        let mut body = worded(&parts, room);
        let mut heard = false;
        loop {
            let result = self.send(&body, live, &mut |text: &str| {
                heard = true;
                on_text(text);
            });
            match result {
                Ok(()) => {
                    if parts != known {
                        self.learn(&service, &parts);
                    }
                    return Ok(Answer {
                        model: live.model.clone(),
                        key_source: live.key.as_ref().map(|k| k.source),
                    });
                }
                Err(AiError::Refused(refusal)) => {
                    let of_the_request = matches!(refusal.status, 400 | 422);
                    if of_the_request
                        && let Some(part) = wire
                            .parts()
                            .iter()
                            .find(|p| wire.refuses(**p, &body, &refusal.whole))
                    {
                        parts.push(*part);
                    } else if of_the_request && room > 1 {
                        // It had run out of room and will not take more.
                        return Err(AiError::CutShort);
                    } else if of_the_request && !known.is_empty() {
                        known.clear();
                        parts.clear();
                        self.learn(&service, &[]);
                    } else {
                        return Err(AiError::Refused(refusal));
                    }
                    body = worded(&parts, room);
                }
                Err(AiError::CutShort) => {
                    let Some(most) = asked.max_tokens else {
                        return Err(AiError::CutShort);
                    };
                    if heard || room >= 4 || most.saturating_mul(room) >= MOST_ROOM {
                        return Err(AiError::CutShort);
                    }
                    room *= 2;
                    body = worded(&parts, room);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The whole answer as one string.
    pub fn complete(&self, asked: &Asked) -> Result<String, AiError> {
        let mut text = String::new();
        self.ask(asked, &mut |piece| text.push_str(piece))?;
        Ok(text)
    }

    /// The service's answer when live; `offline()` when it is not configured. Errors from a
    /// live service are returned, not papered over.
    pub fn complete_or_offline(
        &self,
        asked: &Asked,
        offline: impl FnOnce() -> String,
    ) -> Result<Completion, AiError> {
        match &self.route {
            Route::Offline(reason) => Ok(Completion {
                text: offline(),
                source: Source::Offline(*reason),
            }),
            Route::Live(live) => Ok(Completion {
                text: self.complete(asked)?,
                source: Source::Live {
                    model: live.model.clone(),
                },
            }),
        }
    }

    /// Alternatives for `selection` in `paragraph` (byte offsets; a collapsed selection
    /// means the word at the caret). Live: the original's prompt, its answer cleaned by
    /// Studio's guards. Offline: Studio's own alternatives.
    pub fn alternatives(
        &self,
        paragraph: &str,
        selection: Range<usize>,
    ) -> Result<Alternatives, AiError> {
        let live = match &self.route {
            Route::Offline(reason) => {
                return Ok(Alternatives {
                    source: Source::Offline(*reason),
                    suggestions: studio::alternatives_at(paragraph, selection),
                });
            }
            Route::Live(live) => live,
        };
        let Some(range) = target_range(paragraph, selection) else {
            return Ok(Alternatives {
                source: Source::Live {
                    model: live.model.clone(),
                },
                suggestions: Vec::new(),
            });
        };
        let scope = studio::scope_of_selection(paragraph, range.start, range.end);
        let asked = alternatives_request(paragraph, range.clone(), scope, &[]);
        let answer = self.complete(&asked)?;
        let target = &paragraph[range.clone()];
        let lines: Vec<&str> = answer.lines().collect();
        let reason = format!("AI alternative for \u{201C}{target}\u{201D}.");
        let suggestions = studio::accept_suggestions(&lines, &[target], scope.count(), scope)
            .into_iter()
            .map(|replacement| studio::Suggestion {
                range: range.clone(),
                replacement,
                reason: reason.clone(),
            })
            .collect();
        Ok(Alternatives {
            source: Source::Live {
                model: live.model.clone(),
            },
            suggestions,
        })
    }

    /// Asks a very short question to see that the address, the key and the model work.
    pub fn test_connection(&self) -> String {
        let began = Instant::now();
        let asked = Asked {
            messages: vec![Message::user("Reply with the single word: ok")],
            max_tokens: Some(1024),
            effort: Some("low".into()),
            schema: None,
        };
        let mut said = String::new();
        match self.ask(&asked, &mut |t| said.push_str(t)) {
            Ok(_) if said.trim().is_empty() => {
                "The service answered, but said nothing. Check the model in Settings (\u{2318},)."
                    .into()
            }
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

    /// The models the service lists that can answer this app. Empty when offline or on
    /// any failure.
    pub fn list_models(&self) -> Vec<String> {
        let Ok(live) = self.live() else {
            return Vec::new();
        };
        let Some(url) = live.wire.models_beside(&live.endpoint) else {
            return Vec::new();
        };
        let key = live.key.as_ref().map(|k| k.value.as_str());
        let headers = live.wire.listing_headers(key);
        let Ok(mut response) = exchange(
            "GET",
            &url,
            &headers,
            None,
            self.idle.min(Duration::from_secs(15)),
        ) else {
            return Vec::new();
        };
        let mut data = Vec::new();
        if response.status != 200 || response.body.read_to_end(&mut data).is_err() {
            return Vec::new();
        }
        let _ = response.finish();
        usable_models(&data, live.wire)
    }

    fn known(&self, service: &str) -> Vec<Part> {
        let ways = self.ways.lock().unwrap_or_else(|e| e.into_inner());
        ways.get(service).cloned().unwrap_or_default()
    }

    fn learn(&self, service: &str, parts: &[Part]) {
        let mut ways = self.ways.lock().unwrap_or_else(|e| e.into_inner());
        if parts.is_empty() {
            ways.remove(service);
        } else {
            ways.insert(service.to_string(), parts.to_vec());
        }
    }

    fn send(
        &self,
        body: &Value,
        live: &Live,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        let key = live.key.as_ref().map(|k| k.value.as_str());
        let headers = live.wire.headers(key);
        let bytes = serde_json::to_vec(body).map_err(|e| AiError::Other(e.to_string()))?;
        let mut response = exchange("POST", &live.endpoint, &headers, Some(&bytes), self.idle)?;
        if !(200..300).contains(&response.status) {
            let mut said = Vec::new();
            let _ = (&mut response.body).take(4096).read_to_end(&mut said);
            let refusal = Refusal {
                status: response.status,
                said: words_in(&said, key),
                keyed: key.is_some(),
                whole: String::from_utf8_lossy(&said).into_owned(),
            };
            let _ = response.finish();
            return Err(AiError::Refused(refusal));
        }
        let mut finished = false;
        let mut take = |heard: Result<Heard, Failed>| -> Result<bool, AiError> {
            let heard = heard.map_err(|Failed(error)| {
                AiError::Failed(words_of(&error, key).unwrap_or_else(|| "it gave no reason".into()))
            })?;
            if let Some(text) = heard.text.as_deref().filter(|t| !t.is_empty()) {
                on_text(text);
            }
            if heard.cut_short {
                return Err(AiError::CutShort);
            }
            finished |= heard.finished;
            Ok(heard.over)
        };
        if response.mime == "application/json" {
            // A service that takes no notice of "stream" and answers all at once.
            let mut whole = Vec::new();
            response
                .body
                .read_to_end(&mut whole)
                .map_err(|e| io_error(&e))?;
            take(live.wire.whole(&whole))?;
            let _ = response.finish();
            return Ok(());
        }
        // Lines end at a line feed and nowhere else: JSON may carry U+2028 raw.
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = response.body.read_until(b'\n', &mut line);
            let read = match read {
                Ok(read) => read,
                Err(error) => {
                    let error = io_error(&error);
                    return Err(response.finish().unwrap_or(error));
                }
            };
            if read == 0 {
                break;
            }
            let ended = line.last() == Some(&b'\n');
            if ended {
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
            }
            let over = match std::str::from_utf8(&line) {
                Ok(text) => take(live.wire.hear(text))?,
                Err(_) => false,
            };
            if over || !ended {
                break;
            }
        }
        let finish = response.finish();
        if finished {
            Ok(())
        } else {
            Err(finish.unwrap_or(AiError::Lost))
        }
    }
}

/// The selection, or the word at a collapsed caret, on character boundaries.
fn target_range(paragraph: &str, selection: Range<usize>) -> Option<Range<usize>> {
    let clamp = |at: usize| {
        let mut at = at.min(paragraph.len());
        while !paragraph.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let (a, b) = (
        clamp(selection.start.min(selection.end)),
        clamp(selection.start.max(selection.end)),
    );
    if a < b {
        return Some(a..b);
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-';
    let start = paragraph[..a]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(a, |(i, _)| i);
    let end = paragraph[a..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(paragraph.len(), |(i, _)| a + i);
    (start < end).then_some(start..end)
}

const ALTERNATIVES_SYSTEM: &str = "You help a writer try other ways to say something. Reply with the alternatives only: one per line, with no numbering, no bullets, no quotation marks and no commentary.";

/// The original's request for alternatives (`alternativesRequest` in `web/src/ai/prompts.ts`).
pub fn alternatives_request(
    paragraph: &str,
    range: Range<usize>,
    scope: studio::Scope,
    existing: &[&str],
) -> Asked {
    let defuse = |text: &str| text.replace("[[", "[ [").replace("]]", "] ]");
    let count = scope.count();
    let target = &paragraph[range.clone()];
    let marked = format!(
        "{}[[{}]]{}",
        defuse(&paragraph[..range.start]),
        defuse(target),
        defuse(&paragraph[range.end..])
    );
    let others: Vec<String> = existing
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(|v| format!("- {v}"))
        .collect();
    let already = if others.is_empty() {
        String::new()
    } else {
        format!(
            "\nThe writer already has these, so do not repeat them:\n{}",
            others.join("\n")
        )
    };
    let lines: Vec<String> = match scope {
        studio::Scope::Word => vec![
            "A paragraph from a draft. The writer wants alternatives for the part marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} alternatives for the marked part."),
            "- Each must drop into its place with no other change to the sentence: same part of speech, same tense and number.".into(),
            "- Keep the meaning the sentence needs, and the register of the writing around it. Prefer plain, natural words to showy ones.".into(),
            "- Make them clearly different from one another. A short phrase is fine where a single word will not do.".into(),
            "- Use lower case unless the marked part is capitalized.".into(),
            already,
        ],
        studio::Scope::Sentence => vec![
            "A paragraph from a draft. The writer wants other ways to write the sentence marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} other versions of the marked sentence."),
            "- Keep its meaning, its role between the sentences around it, and the voice of the writing.".into(),
            "- Keep roughly its length. If it is a title or heading, write a title, not a full sentence.".into(),
            "- Make the versions clearly different from one another.".into(),
            already,
        ],
        studio::Scope::Paragraph => vec![
            "A paragraph from a draft. The writer wants other versions of the whole paragraph, which is marked with double square brackets.".into(),
            String::new(),
            marked,
            String::new(),
            format!("Give {count} other versions of the paragraph."),
            "- Make the same points in the voice of the original.".into(),
            "- Keep to about the same length, or shorter.".into(),
            "- Write each version on a single line, with no line breaks inside it.".into(),
            "- Make the versions clearly different from one another.".into(),
            already,
        ],
    };
    let floor = match scope {
        studio::Scope::Word => 120,
        studio::Scope::Sentence => 400,
        studio::Scope::Paragraph => 1500,
    };
    let target_len = target.encode_utf16().count() as f64;
    let needed = ((target_len / 4.0 * count as f64 * 1.4) / 10.0).ceil() as u32 * 10 + 80;
    let thinking = 1000 + 4 * studio::count_words(paragraph) as u32;
    Asked {
        messages: vec![
            Message::system(ALTERNATIVES_SYSTEM),
            Message::user(lines.join("\n").trim_end()),
        ],
        max_tokens: Some(floor.max(needed) + thinking),
        effort: Some("low".into()),
        schema: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;

    // ----- a mock service on a loopback port ------------------------------------------

    #[derive(Debug)]
    struct Seen {
        head: String,
        body: Value,
    }

    impl Seen {
        fn header(&self, name: &str) -> Option<&str> {
            self.head.lines().find_map(|line| {
                let (n, v) = line.split_once(':')?;
                n.eq_ignore_ascii_case(name).then(|| v.trim())
            })
        }
    }

    /// Serves one canned answer per connection and hands back what each request said.
    fn serve(answers: Vec<String>) -> (String, mpsc::Receiver<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for answer in answers {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream);
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let length = head
                    .lines()
                    .find_map(|l| {
                        let (n, v) = l.split_once(':')?;
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let _ = tx.send(Seen { head, body });
                let mut stream = reader.into_inner();
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (base, rx)
    }

    fn sse(lines: &[&str]) -> String {
        let mut body = String::new();
        for line in lines {
            body.push_str(line);
            body.push_str("\n\n");
        }
        // Chunked, one event per chunk, as a streaming server sends it.
        let mut out = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
        );
        for piece in body.split_inclusive("\n\n") {
            out.push_str(&format!("{:x}\r\n{piece}\r\n", piece.len()));
        }
        out.push_str("0\r\n\r\n");
        out
    }

    fn json_answer(status: &str, body: &Value) -> String {
        let text = body.to_string();
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        )
    }

    fn openai_delta(text: &str) -> String {
        format!(
            "data: {}",
            json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]})
        )
    }

    fn openai_stop(reason: &str) -> String {
        format!(
            "data: {}",
            json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]})
        )
    }

    fn anthropic_delta(text: &str) -> String {
        format!(
            "event: content_block_delta\ndata: {}",
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}})
        )
    }

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn client(provider: Provider, base: &str, pairs: &[(&str, &str)]) -> AiClient {
        let mut config = AiConfig::for_provider(provider);
        config.endpoint = Some(base.to_string());
        config.model = Some("test-model".into());
        AiClient::new(&config, &env(pairs), &NoKeychain).with_idle(Duration::from_secs(5))
    }

    fn asked() -> Asked {
        Asked {
            messages: vec![Message::system("Be brief."), Message::user("Say hi.")],
            max_tokens: Some(100),
            effort: Some("low".into()),
            schema: None,
        }
    }

    // ----- routing and credentials ----------------------------------------------------

    #[test]
    fn unconfigured_falls_back_offline_cleanly() {
        let empty = HashMap::new();
        let config = AiConfig::from_env(&empty);
        assert_eq!(config.provider, Provider::Gateway);
        let client = AiClient::new(&config, &empty, &NoKeychain);
        assert_eq!(client.route(), &Route::Offline(OfflineReason::NoKey));
        assert!(!client.is_live());
        assert_eq!(client.model(), None);
        assert_eq!(
            client.complete(&asked()),
            Err(AiError::Offline(OfflineReason::NoKey))
        );
        assert_eq!(AiError::Offline(OfflineReason::NoKey).reason(), NO_KEY);
        for provider in [Provider::Anthropic, Provider::OpenAi] {
            let client = AiClient::new(&AiConfig::for_provider(provider), &empty, &NoKeychain);
            assert_eq!(client.route(), &Route::Offline(OfflineReason::NoKey));
        }
        assert_eq!(
            AiClient::offline().route(),
            &Route::Offline(OfflineReason::Chosen)
        );
        let off = AiConfig::from_env(&env(&[
            ("THOUGHTBOX_AI_PROVIDER", "offline"),
            ("WRITEON_API_KEY", "k"),
        ]));
        assert_eq!(
            resolve(&off, &HashMap::new(), &NoKeychain),
            Route::Offline(OfflineReason::Chosen)
        );
    }

    #[test]
    fn offline_completions_come_from_studio() {
        let client = AiClient::new(&AiConfig::offline(), &HashMap::new(), &NoKeychain);
        let text = "The results were very good.";
        let done = client
            .complete_or_offline(&asked(), || {
                studio::suggestions(text, "trim")
                    .first()
                    .map_or_else(String::new, |s| s.reason.clone())
            })
            .unwrap();
        assert_eq!(done.source, Source::Offline(OfflineReason::Chosen));
        let alternatives = client.alternatives("It was a big day.", 9..12).unwrap();
        assert_eq!(alternatives.source, Source::Offline(OfflineReason::Chosen));
        assert_eq!(
            alternatives.suggestions,
            studio::alternatives_at("It was a big day.", 9..12)
        );
    }

    #[test]
    fn keys_come_from_the_keychain_then_the_environment() {
        let mut config = AiConfig::for_provider(Provider::Anthropic);
        config.keychain_service = Some("svc".into());
        let keychain = MemoryKeychain::with("svc", DEFAULT_KEYCHAIN_ACCOUNT, "  saved-key \n");
        let both = env(&[("ANTHROPIC_API_KEY", "env-key")]);
        let Route::Live(live) = resolve(&config, &both, &keychain) else {
            panic!("live");
        };
        assert_eq!(live.key, Some(Key::new("saved-key", KeySource::Keychain)));
        assert_eq!(live.wire, Wire::Anthropic);
        assert_eq!(live.endpoint, "https://api.anthropic.com/v1/messages");
        assert_eq!(live.model, DEFAULT_ANTHROPIC_MODEL);
        let Route::Live(live) = resolve(&config, &both, &NoKeychain) else {
            panic!("live");
        };
        assert_eq!(live.key, Some(Key::new("env-key", KeySource::Environment)));
        // WRITEON_API_KEY comes before the provider's own name; blank values are skipped.
        let ordered = env(&[("WRITEON_API_KEY", " "), ("ANTHROPIC_API_KEY", "b")]);
        let Route::Live(live) = resolve(&config, &ordered, &NoKeychain) else {
            panic!("live");
        };
        assert_eq!(live.key.unwrap().value, "b");
        assert!(!format!("{:?}", Key::new("secret", KeySource::Keychain)).contains("secret"));
    }

    #[test]
    fn the_system_keychain_is_never_asked_under_test() {
        assert!(!SystemKeychain::enabled());
        assert_eq!(
            SystemKeychain.find(ORIGINAL_KEYCHAIN_SERVICE, DEFAULT_KEYCHAIN_ACCOUNT),
            None
        );
    }

    #[test]
    fn a_lunaroute_key_goes_to_lunaroute_only() {
        let keys = env(&[(LUNAROUTE_KEY, "luna")]);
        let gateway = AiConfig::for_provider(Provider::Gateway);
        let Route::Live(live) = resolve(&gateway, &keys, &NoKeychain) else {
            panic!("live");
        };
        assert!(live.luna_routes);
        assert_eq!(live.key.unwrap().value, "luna");
        assert_eq!(
            live.endpoint,
            "https://gw.lunaroute.com/v1/chat/completions"
        );
        assert_eq!(live.model, DEFAULT_GATEWAY_MODEL);

        let mut elsewhere = gateway.clone();
        elsewhere.endpoint = Some("http://127.0.0.1:11434/v1".into());
        let Route::Live(live) = resolve(&elsewhere, &keys, &NoKeychain) else {
            panic!("live");
        };
        assert!(!live.luna_routes);
        assert_eq!(
            live.key, None,
            "LunaRoute's key is kept from another service"
        );

        // A gateway named by LUNAROUTE_BASE_URL is LunaRoute.
        let named = env(&[
            (LUNAROUTE_KEY, "luna"),
            (LUNAROUTE_ADDRESS, "http://127.0.0.1:11434"),
        ]);
        let Route::Live(live) = resolve(&elsewhere, &named, &NoKeychain) else {
            panic!("live");
        };
        assert!(live.luna_routes);
        assert_eq!(live.key.unwrap().value, "luna");
    }

    #[test]
    fn addresses_are_checked() {
        let mut config = AiConfig::for_provider(Provider::Gateway);
        config.endpoint = Some("not a url".into());
        assert_eq!(
            resolve(&config, &HashMap::new(), &NoKeychain),
            Route::Offline(OfflineReason::NotAnAddress)
        );
        config.endpoint = Some("http://example.com/v1".into());
        assert_eq!(
            resolve(&config, &HashMap::new(), &NoKeychain),
            Route::Offline(OfflineReason::InTheClear)
        );
        config.endpoint = Some("http://studio.local:8080/v1".into());
        assert!(matches!(
            resolve(&config, &HashMap::new(), &NoKeychain),
            Route::Live(Live { key: None, .. })
        ));
        config.endpoint = Some("https://my-proxy.example/v1/messages".into());
        let Route::Live(live) = resolve(&config, &HashMap::new(), &NoKeychain) else {
            panic!("live");
        };
        assert_eq!(live.wire, Wire::Anthropic, "wire taken from the address");
        config.format = Some("OpenAI".into());
        let Route::Live(live) = resolve(&config, &HashMap::new(), &NoKeychain) else {
            panic!("live");
        };
        assert_eq!(live.wire, Wire::OpenAi);
        assert_eq!(
            live.endpoint,
            "https://my-proxy.example/v1/chat/completions"
        );
    }

    #[test]
    fn nearby_hosts_follow_the_original() {
        for near in [
            "http://127.0.0.1",
            "http://localhost:1234",
            "http://[::1]:8",
            "http://[fe80::1]",
            "http://[fd12::1]",
            "http://10.1.2.3",
            "http://192.168.0.9",
            "http://169.254.3.3",
            "http://172.16.0.1",
            "http://172.31.255.255",
            "http://box",
            "http://box.local",
            "http://localhost./",
        ] {
            assert!(is_nearby(near), "{near}");
        }
        for far in [
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://0x7f000001",
            "http://127.1",
            "http://010.0.0.1",
            "http://2130706433",
            "http://example.com",
            "http://[2001:db8::1]",
        ] {
            assert!(!is_nearby(far), "{far}");
        }
        assert!(is_on_this_mac("http://127.0.0.1:9/x"));
        assert!(is_on_this_mac("http://[::1]/"));
        assert!(!is_on_this_mac("http://10.0.0.1/"));
    }

    // ----- the wire ---------------------------------------------------------------------

    #[test]
    fn endpoints_follow_the_original_rules() {
        let o = |a: &str| Wire::OpenAi.endpoint(a).unwrap();
        let a = |s: &str| Wire::Anthropic.endpoint(s).unwrap();
        assert_eq!(
            o("https://gw.lunaroute.com/v1"),
            "https://gw.lunaroute.com/v1/chat/completions"
        );
        assert_eq!(
            o("https://x.test/v1/"),
            "https://x.test/v1/chat/completions"
        );
        assert_eq!(
            o("https://x.test/v1/chat/completions"),
            "https://x.test/v1/chat/completions"
        );
        assert_eq!(
            o("https://x.test/v1/messages"),
            "https://x.test/v1/chat/completions"
        );
        assert_eq!(
            a("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(a("https://x.test/v1"), "https://x.test/v1/messages");
        assert_eq!(
            a("https://x.test/v1/messages"),
            "https://x.test/v1/messages"
        );
        assert_eq!(
            a("https://x.test/v1/chat/completions"),
            "https://x.test/v1/messages"
        );
        assert_eq!(
            a("https://x.test/api?k=1"),
            "https://x.test/api/v1/messages?k=1"
        );
        assert_eq!(Wire::OpenAi.endpoint("ftp://x"), None);
        assert_eq!(Wire::OpenAi.endpoint("https://"), None);
        assert_eq!(
            Wire::OpenAi
                .models_beside("https://x.test/v1/chat/completions")
                .unwrap(),
            "https://x.test/v1/models"
        );
        assert_eq!(
            Wire::Anthropic
                .models_beside("https://x.test/v1/messages")
                .unwrap(),
            "https://x.test/v1/models"
        );
        assert_eq!(
            Wire::taken_for("https://api.anthropic.com"),
            Wire::Anthropic
        );
        assert_eq!(
            Wire::taken_for("https://x.test/v1/messages"),
            Wire::Anthropic
        );
        assert_eq!(Wire::taken_for("https://x.test/v1"), Wire::OpenAi);
        assert_eq!(Wire::taken_for("junk"), Wire::OpenAi);
        assert_eq!(Wire::named(" Anthropic "), Some(Wire::Anthropic));
        assert_eq!(Wire::named("grpc"), None);
    }

    #[test]
    fn headers_sign_each_wire() {
        let o = Wire::OpenAi.headers(Some("k1"));
        assert!(o.contains(&("Authorization".into(), "Bearer k1".into())));
        assert!(o.contains(&("Accept".into(), "text/event-stream".into())));
        assert!(
            !Wire::OpenAi
                .headers(None)
                .iter()
                .any(|(n, _)| n == "Authorization")
        );
        let a = Wire::Anthropic.headers(Some("k2"));
        assert!(a.contains(&("x-api-key".into(), "k2".into())));
        assert!(a.contains(&("anthropic-version".into(), "2023-06-01".into())));
        assert_eq!(
            Wire::Anthropic.listing_headers(None)[0],
            ("Accept".into(), "application/json".into())
        );
    }

    #[test]
    fn bodies_are_worded_per_wire() {
        let schema = json!({"type":"object","required":["b","a"],"properties":{"b":{"type":"string"},"a":{"type":"string"}}});
        let mut q = asked();
        q.schema = Some(schema.clone());
        let o = Wire::OpenAi.body(&q, "m", false);
        assert_eq!(o["model"], "m");
        assert_eq!(o["stream"], true);
        assert_eq!(
            o["messages"][0],
            json!({"role":"system","content":"Be brief."})
        );
        assert_eq!(o["max_tokens"], 100);
        assert_eq!(o["reasoning_effort"], "low");
        assert_eq!(o["response_format"]["json_schema"]["schema"], schema);
        assert_eq!(o["response_format"]["json_schema"]["strict"], true);

        let a = Wire::Anthropic.body(&q, "m", false);
        assert_eq!(a["messages"], json!([{"role":"user","content":"Say hi."}]));
        assert_eq!(a["output_config"]["effort"], "low");
        assert_eq!(a["output_config"]["format"]["schema"], schema);
        assert!(a.get("reasoning_effort").is_none());
        let system = a["system"].as_str().unwrap();
        assert!(system.starts_with("Be brief.\n\nAnswer with one JSON object"));
        assert!(system.ends_with(r#"{"properties":{"a":{"type":"string"},"b":{"type":"string"}},"required":["b","a"],"type":"object"}"#), "{system}");
        assert_eq!(
            Wire::Anthropic.body(&q, "m", true)["reasoning_effort"],
            "low"
        );

        let bare = Asked {
            messages: vec![Message::user("x")],
            ..Asked::default()
        };
        let a = Wire::Anthropic.body(&bare, "m", false);
        assert_eq!(a["max_tokens"], 4096);
        assert!(a.get("system").is_none() && a.get("output_config").is_none());
        assert!(
            Wire::OpenAi
                .body(&bare, "m", false)
                .get("max_tokens")
                .is_none()
        );
    }

    #[test]
    fn refused_parts_are_found_and_fitted() {
        let mut q = asked();
        q.schema = Some(json!({"type":"object"}));
        let o = Wire::OpenAi.body(&q, "m", false);
        assert!(Wire::OpenAi.refuses(
            Part::Room,
            &o,
            "Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."
        ));
        assert!(!Wire::OpenAi.refuses(Part::Room, &o, "max_tokens is too large: 900000"));
        assert!(Wire::OpenAi.refuses(
            Part::Effort,
            &o,
            "Unrecognized request argument: reasoning_effort"
        ));
        let mut fitted = o.clone();
        Wire::OpenAi.fit(Part::Room, &mut fitted);
        assert!(fitted.get("max_tokens").is_none());
        assert_eq!(fitted["max_completion_tokens"], 100);
        Wire::OpenAi.fit(Part::Effort, &mut fitted);
        assert!(fitted.get("reasoning_effort").is_none());
        assert!(!Wire::OpenAi.refuses(Part::Effort, &fitted, "reasoning_effort"));

        let a = Wire::Anthropic.body(&q, "m", true);
        assert!(Wire::Anthropic.refuses(
            Part::EffortForLunaRoute,
            &a,
            "reasoning_effort: Extra inputs are not permitted"
        ));
        assert!(Wire::Anthropic.refuses(Part::Effort, &a, "output_config.effort: unknown field"));
        assert!(!Wire::Anthropic.refuses(Part::Effort, &a, "the effortless thing"));
        assert!(!Wire::Anthropic.refuses(Part::Effort, &a, "low-effort"));
        assert!(Wire::Anthropic.refuses(
            Part::Shape,
            &a,
            "output_config.format: Structured outputs are not supported"
        ));
        assert!(!Wire::Anthropic.refuses(Part::Shape, &a, "unformatted"));
        assert!(Wire::Anthropic.refuses(
            Part::Config,
            &a,
            "output_config: Extra inputs are not permitted"
        ));
        let mut fitted = a.clone();
        Wire::Anthropic.fit(Part::Effort, &mut fitted);
        assert!(fitted["output_config"].get("effort").is_none());
        Wire::Anthropic.fit(Part::Shape, &mut fitted);
        assert!(
            fitted.get("output_config").is_none(),
            "an empty config goes"
        );
        let mut whole = a.clone();
        Wire::Anthropic.fit(Part::Config, &mut whole);
        assert!(whole.get("output_config").is_none());
        assert!(!Wire::OpenAi.refuses(Part::Shape, &o, "format"));
    }

    #[test]
    fn stream_lines_are_heard() {
        let o = Wire::OpenAi;
        assert_eq!(o.hear(": comment").unwrap(), Heard::default());
        assert_eq!(o.hear("data: not json").unwrap(), Heard::default());
        assert_eq!(
            o.hear(&openai_delta("Hi")).unwrap().text.as_deref(),
            Some("Hi")
        );
        assert!(o.hear(&openai_stop("stop")).unwrap().finished);
        assert!(o.hear(&openai_stop("length")).unwrap().cut_short);
        let done = o.hear("data: [DONE]").unwrap();
        assert!(done.finished && done.over);
        assert_eq!(
            o.hear(r#"data: {"error":{"message":"boom"}}"#),
            Err(Failed(json!({"message":"boom"})))
        );

        let a = Wire::Anthropic;
        let line = anthropic_delta("Yo");
        assert_eq!(
            a.hear(line.lines().nth(1).unwrap())
                .unwrap()
                .text
                .as_deref(),
            Some("Yo")
        );
        assert!(a.hear(r#"data: {"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}"#).unwrap().text.is_none());
        assert!(
            a.hear(r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#)
                .unwrap()
                .finished
        );
        assert!(
            a.hear(r#"data: {"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#)
                .unwrap()
                .cut_short
        );
        assert_eq!(
            a.hear(r#"data: {"type":"message_delta","delta":{"stop_reason":"refusal"}}"#),
            Err(Failed(json!("the model declined to answer")))
        );
        let stop = a.hear(r#"data: {"type":"message_stop"}"#).unwrap();
        assert!(stop.finished && stop.over);
        assert!(a.hear(r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#).is_err());
    }

    #[test]
    fn whole_answers_are_read() {
        let o = Wire::OpenAi
            .whole(
                json!({"choices":[{"message":{"content":"All of it"},"finish_reason":"stop"}]})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        assert_eq!(o.text.as_deref(), Some("All of it"));
        assert!(o.finished && o.over && !o.cut_short);
        let a = Wire::Anthropic
            .whole(json!({"content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"A"},{"type":"text","text":"B"}],"stop_reason":"end_turn"}).to_string().as_bytes())
            .unwrap();
        assert_eq!(a.text.as_deref(), Some("AB"));
        assert!(Wire::OpenAi.whole(br#"{"error":"nope"}"#).is_err());
    }

    #[test]
    fn error_words_are_short_and_never_hold_the_key() {
        let long = "x".repeat(200);
        assert_eq!(
            words_of(
                &json!({"message":"bad key sk-123 given\nmore"}),
                Some("sk-123")
            )
            .unwrap(),
            "bad key (the key) given"
        );
        assert_eq!(words_of(&json!(long), None).unwrap().chars().count(), 141);
        assert_eq!(words_of(&json!({"message":"  "}), None), None);
        assert_eq!(
            words_in(br#"{"message":"top"}"#, None).as_deref(),
            Some("top")
        );
        assert_eq!(words_in(b"<html>", None), None);
    }

    #[test]
    fn reasons_read_like_the_original() {
        let refused = |status, keyed, said: Option<&str>| {
            AiError::Refused(Refusal {
                status,
                said: said.map(str::to_string),
                keyed,
                whole: String::new(),
            })
            .reason()
        };
        assert_eq!(
            refused(401, true, None),
            "The key was not accepted (401). Check it in Settings (\u{2318},)."
        );
        assert_eq!(
            refused(403, false, None),
            "This service wants a key (403). Add one in Settings (\u{2318},)."
        );
        assert!(refused(302, true, None).contains("not followed"));
        assert!(refused(429, true, None).starts_with("Too many requests"));
        assert_eq!(
            refused(503, true, None),
            "The AI service had a problem (503). Try again in a moment."
        );
        assert_eq!(
            refused(400, true, Some("bad")),
            "The request was refused (400): bad"
        );
        assert_eq!(refused(404, true, None), "The request was refused (404).");
        assert_eq!(
            AiError::Timeout.to_string(),
            "The AI took too long to answer."
        );
        let debug = format!(
            "{:?}",
            Refusal {
                status: 400,
                said: None,
                keyed: true,
                whole: "secret body".into()
            }
        );
        assert!(!debug.contains("secret body"));
    }

    #[test]
    fn usable_models_follow_capabilities() {
        let plain = json!({"data":[{"id":"b"},{"id":"A"},{"id":""},{"id":"b"}]}).to_string();
        assert_eq!(usable_models(plain.as_bytes(), Wire::OpenAi), ["A", "b"]);
        let told = json!({"data":[
            {"id":"chat","capabilities":{"openai_chat":true,"json_schema":true}},
            {"id":"noschema","capabilities":{"openai_chat":true}},
            {"id":"embed"},
            {"id":"claude","capabilities":{"messages":{"supported":true}}}
        ]})
        .to_string();
        assert_eq!(usable_models(told.as_bytes(), Wire::OpenAi), ["chat"]);
        assert_eq!(usable_models(told.as_bytes(), Wire::Anthropic), ["claude"]);
        assert!(usable_models(b"nope", Wire::OpenAi).is_empty());
    }

    #[test]
    fn curl_config_quotes_everything() {
        let config = curl_config(
            "POST",
            "https://x.test/v1",
            &[("Authorization".into(), "Bearer a\"b\\c".into())],
            Some(br#"{"q":"say \"hi\"\\n"}"#),
        );
        assert!(config.contains("url = \"https://x.test/v1\"\n"));
        assert!(config.contains("header = \"Authorization: Bearer a\\\"b\\\\c\"\n"));
        assert!(
            config.contains(r#"data-binary = "{\"q\":\"say \\\"hi\\\"\\\\n\"}""#),
            "{config}"
        );
        assert!(config.contains("header = \"Expect:\"\n"));
    }

    // ----- end to end against the mock ---------------------------------------------------

    #[test]
    fn openai_streams_end_to_end() {
        let (base, seen) = serve(vec![sse(&[
            &openai_delta("Hello"),
            &openai_delta(", world"),
            &openai_delta(" \u{2028} raw"),
            &openai_stop("stop"),
            "data: [DONE]",
        ])]);
        let client = client(
            Provider::OpenAi,
            &format!("{base}/v1"),
            &[("OPENAI_API_KEY", "sk-test")],
        );
        let mut pieces = Vec::new();
        let answer = client
            .ask(&asked(), &mut |t| pieces.push(t.to_string()))
            .unwrap();
        assert_eq!(pieces, ["Hello", ", world", " \u{2028} raw"]);
        assert_eq!(
            answer,
            Answer {
                model: "test-model".into(),
                key_source: Some(KeySource::Environment)
            }
        );
        let seen = seen.recv().unwrap();
        assert!(
            seen.head
                .starts_with("POST /v1/chat/completions HTTP/1.1\r\n"),
            "{}",
            seen.head
        );
        assert_eq!(seen.header("authorization"), Some("Bearer sk-test"));
        assert_eq!(seen.header("accept"), Some("text/event-stream"));
        assert_eq!(seen.body["model"], "test-model");
        assert_eq!(seen.body["messages"][1]["content"], "Say hi.");
        assert_eq!(seen.body["max_tokens"], 100);
    }

    #[test]
    fn anthropic_streams_end_to_end() {
        let (base, seen) = serve(vec![sse(&[
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{}}",
            &anthropic_delta("Hi "),
            &anthropic_delta("there"),
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}",
            "data: {\"type\":\"message_stop\"}",
        ])]);
        let client = client(
            Provider::Anthropic,
            &base,
            &[("ANTHROPIC_API_KEY", "ak-test")],
        );
        assert_eq!(client.complete(&asked()).unwrap(), "Hi there");
        let seen = seen.recv().unwrap();
        assert!(seen.head.starts_with("POST /v1/messages HTTP/1.1\r\n"));
        assert_eq!(seen.header("x-api-key"), Some("ak-test"));
        assert_eq!(seen.header("anthropic-version"), Some("2023-06-01"));
        assert_eq!(seen.body["system"], "Be brief.");
        assert_eq!(seen.body["output_config"]["effort"], "low");
    }

    #[test]
    fn a_service_that_answers_whole_is_read() {
        let (base, _seen) = serve(vec![json_answer(
            "200 OK",
            &json!({"choices":[{"message":{"content":"at once"},"finish_reason":"stop"}]}),
        )]);
        let client = client(Provider::Gateway, &format!("{base}/v1"), &[]);
        assert_eq!(client.complete(&asked()).unwrap(), "at once");
    }

    #[test]
    fn refused_parts_are_retried_and_remembered() {
        let refusal = json_answer(
            "400 Bad Request",
            &json!({"error":{"message":"Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead."}}),
        );
        let ok = || sse(&[&openai_delta("ok"), &openai_stop("stop")]);
        let (base, seen) = serve(vec![refusal, ok(), ok()]);
        let client = client(
            Provider::OpenAi,
            &format!("{base}/v1"),
            &[("OPENAI_API_KEY", "k")],
        );
        assert_eq!(client.complete(&asked()).unwrap(), "ok");
        let first = seen.recv().unwrap();
        let second = seen.recv().unwrap();
        assert_eq!(first.body["max_tokens"], 100);
        assert!(second.body.get("max_tokens").is_none());
        assert_eq!(second.body["max_completion_tokens"], 100);
        // The next request is worded the learned way at once.
        assert_eq!(client.complete(&asked()).unwrap(), "ok");
        assert_eq!(seen.recv().unwrap().body["max_completion_tokens"], 100);
    }

    #[test]
    fn a_model_cut_short_before_a_word_gets_more_room() {
        let cut = sse(&[&openai_stop("length")]);
        let ok = sse(&[&openai_delta("done"), &openai_stop("stop")]);
        let (base, seen) = serve(vec![cut.clone(), cut, ok]);
        let client = client(Provider::Gateway, &format!("{base}/v1"), &[]);
        assert_eq!(client.complete(&asked()).unwrap(), "done");
        let rooms: Vec<Value> = (0..3)
            .map(|_| seen.recv().unwrap().body["max_tokens"].clone())
            .collect();
        assert_eq!(rooms, [json!(100), json!(200), json!(400)]);

        // Cut short after a word: no retry, the page already has the start.
        let (base, _seen) = serve(vec![sse(&[&openai_delta("half"), &openai_stop("length")])]);
        let client = self::client(Provider::Gateway, &format!("{base}/v1"), &[]);
        assert_eq!(client.complete(&asked()), Err(AiError::CutShort));
    }

    #[test]
    fn failures_are_reported() {
        let (base, _seen) = serve(vec![
            json_answer(
                "401 Unauthorized",
                &json!({"error":{"message":"invalid x-api-key k-secret"}}),
            ),
            json_answer(
                "400 Bad Request",
                &json!({"error":{"message":"messages: k-secret is wrong"}}),
            ),
            sse(&[r#"data: {"error":{"message":"overloaded"}}"#]),
            sse(&[&openai_delta("trailing off")]),
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n"
                .into(),
        ]);
        let client = client(
            Provider::Gateway,
            &format!("{base}/v1"),
            &[("WRITEON_API_KEY", "k-secret")],
        );
        let unauthorized = client.complete(&asked()).unwrap_err();
        assert_eq!(
            unauthorized.reason(),
            "The key was not accepted (401). Check it in Settings (\u{2318},)."
        );
        let bad = client.complete(&asked()).unwrap_err();
        assert_eq!(
            bad.reason(),
            "The request was refused (400): messages: (the key) is wrong"
        );
        assert_eq!(
            client.complete(&asked()),
            Err(AiError::Failed("overloaded".into()))
        );
        assert_eq!(client.complete(&asked()), Err(AiError::Lost));
        let moved = client.complete(&asked()).unwrap_err();
        assert!(
            matches!(&moved, AiError::Refused(r) if r.status == 302),
            "{moved:?}"
        );

        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let nobody = self::client(
            Provider::Gateway,
            &format!("http://127.0.0.1:{port}/v1"),
            &[],
        );
        assert_eq!(nobody.complete(&asked()), Err(AiError::Unreachable));
    }

    #[test]
    fn silence_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let hold = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(800));
            drop(stream);
        });
        let client = client(Provider::Gateway, &base, &[]).with_idle(Duration::from_millis(200));
        assert_eq!(client.complete(&asked()), Err(AiError::Timeout));
        hold.join().unwrap();
    }

    #[test]
    fn live_alternatives_go_through_studios_guards() {
        let (base, seen) = serve(vec![sse(&[
            &openai_delta("1. large\n- huge\n\"vast\"\nbig\nlarge\n"),
            &openai_delta("enormous\nmassive\ngiant"),
            &openai_stop("stop"),
        ])]);
        let client = client(Provider::Gateway, &format!("{base}/v1"), &[]);
        let paragraph = "It was a big day for us.";
        let got = client.alternatives(paragraph, 9..9).unwrap();
        assert_eq!(
            got.source,
            Source::Live {
                model: "test-model".into()
            }
        );
        let words: Vec<&str> = got
            .suggestions
            .iter()
            .map(|s| s.replacement.as_str())
            .collect();
        assert_eq!(words, ["large", "huge", "vast", "enormous", "massive"]);
        assert!(got.suggestions.iter().all(|s| s.range == (9..12)));
        let seen = seen.recv().unwrap();
        let prompt = seen.body["messages"][1]["content"].as_str().unwrap();
        assert!(prompt.contains("It was a [[big]] day for us."), "{prompt}");
        assert!(prompt.contains("Give 5 alternatives for the marked part."));
        assert_eq!(seen.body["messages"][0]["content"], ALTERNATIVES_SYSTEM);
    }

    #[test]
    fn alternatives_requests_match_the_original() {
        let paragraph = "One [[two]] three. Four five.";
        let q = alternatives_request(paragraph, 0..18, studio::Scope::Sentence, &["Old one", " "]);
        let prompt = &q.messages[1].content;
        assert!(
            prompt.contains("[[One [ [two] ] three.]] Four five."),
            "{prompt}"
        );
        assert!(prompt.contains("Give 3 other versions of the marked sentence."));
        assert!(prompt.ends_with("do not repeat them:\n- Old one"));
        assert_eq!(q.effort.as_deref(), Some("low"));
        // max(400, ceil(18/4*3*1.4/10)*10+80 = 100) + 1000 + 4*5 words.
        assert_eq!(q.max_tokens, Some(400 + 1000 + 20));
        let word = alternatives_request("a big day", 2..5, studio::Scope::Word, &[]);
        assert_eq!(word.max_tokens, Some(120 + 1000 + 12));
        assert!(!word.messages[1].content.ends_with('\n'));
        assert_eq!(target_range("a big day", 3..3), Some(2..5));
        assert_eq!(
            target_range("a big day", Range { start: 5, end: 2 }),
            Some(2..5)
        );
        assert_eq!(target_range("a  b", 2..2), None);
        assert_eq!(target_range("café au", 4..4), Some(0..5));
    }

    #[test]
    fn models_are_listed_from_the_service() {
        let (base, seen) = serve(vec![json_answer(
            "200 OK",
            &json!({"data":[{"id":"m2"},{"id":"m1"}]}),
        )]);
        let client = client(
            Provider::OpenAi,
            &format!("{base}/v1"),
            &[("OPENAI_API_KEY", "k")],
        );
        assert_eq!(client.list_models(), ["m1", "m2"]);
        let seen = seen.recv().unwrap();
        assert!(seen.head.starts_with("GET /v1/models HTTP/1.1\r\n"));
        assert_eq!(seen.header("authorization"), Some("Bearer k"));
        assert!(AiClient::offline().list_models().is_empty());
    }

    #[test]
    fn the_connection_test_reports_in_one_line() {
        let (base, _seen) = serve(vec![
            sse(&[&openai_delta("ok"), &openai_stop("stop")]),
            sse(&[&openai_stop("stop")]),
        ]);
        let client = client(
            Provider::OpenAi,
            &format!("{base}/v1"),
            &[("OPENAI_API_KEY", "k")],
        );
        let report = client.test_connection();
        assert!(
            report.starts_with("Connected: test-model answered in "),
            "{report}"
        );
        assert!(
            report.ends_with(" s, with the key from the app\u{2019}s environment."),
            "{report}"
        );
        assert!(
            client
                .test_connection()
                .starts_with("The service answered, but said nothing.")
        );
        assert_eq!(
            AiClient::offline().test_connection(),
            OfflineReason::Chosen.message()
        );
    }

    #[test]
    fn curl_carries_the_request_end_to_end() {
        if !Path::new("/usr/bin/curl").exists() {
            return;
        }
        let (base, seen) = serve(vec![sse(&[
            &openai_delta("via curl"),
            &openai_stop("stop"),
        ])]);
        let headers = Wire::OpenAi.headers(Some("sk-\"quoted\""));
        let body = br#"{"model":"m","messages":[{"role":"user","content":"a \"b\" \\ c\nd"}]}"#;
        let url = format!("{base}/v1/chat/completions");
        let mut response = exchange_curl(
            "POST",
            &url,
            &headers,
            Some(body),
            Duration::from_secs(5),
            true,
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.mime, "text/event-stream");
        let mut text = String::new();
        response.body.read_to_string(&mut text).unwrap();
        assert!(
            text.contains("via curl") && !text.contains("\r\n0\r\n"),
            "de-chunked: {text:?}"
        );
        assert_eq!(response.finish(), None);
        let seen = seen.recv().unwrap();
        assert_eq!(seen.header("authorization"), Some("Bearer sk-\"quoted\""));
        assert_eq!(seen.body["messages"][0]["content"], "a \"b\" \\ c\nd");
        assert_eq!(seen.header("expect"), None);
    }
}
