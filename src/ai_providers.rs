//! Built-in AI provider presets, model matching, and automatic model selection.

use super::{DEFAULT_KEYCHAIN_ACCOUNT, OPENROUTER_KEYCHAIN_ACCOUNT, Provider, Web, Wire};

pub const OPENROUTER_ADDRESS: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_OPENROUTER_MODEL: &str = "z-ai/glm-5.3:free";
pub const OPENROUTER_CURATED_MODELS: [&str; 5] = [
    "z-ai/glm-5.3:free",
    "deepseek/deepseek-v4.1-flash",
    "qwen/qwen4-max",
    "google/gemini-helium",
    "google/gemma-4-31b-it:free",
];
pub const GEMINI_ADDRESS: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-4-hydrogen";
pub const OPENAI_ADDRESS: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4o-mini";
pub const ANTHROPIC_ADDRESS: &str = "https://api.anthropic.com/v1/messages";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-4-5";
pub const DEFAULT_GATEWAY: &str = "https://gw.lunaroute.com/v1";
pub const DEFAULT_GATEWAY_MODEL: &str = "glm-5.3";

/// Top-level Settings -> AI mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiMode {
    Cloud,
    Local,
}

impl AiMode {
    pub fn from_provider_str(provider: &str) -> Self {
        match provider.trim().to_ascii_lowercase().as_str() {
            "local" | "ollama" | "lmstudio" | "lm-studio" => Self::Local,
            _ => Self::Cloud,
        }
    }
}

/// Cloud provider presets surfaced in Settings -> AI (Direction B: Provider-First Setup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CloudPreset {
    OpenRouter,
    Gemini,
    OpenAi,
    Anthropic,
    LunaRoute,
    Custom,
}

impl CloudPreset {
    pub const ALL: [Self; 6] = [
        Self::OpenRouter,
        Self::Gemini,
        Self::OpenAi,
        Self::Anthropic,
        Self::LunaRoute,
        Self::Custom,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter",
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::LunaRoute => "gateway",
            Self::Custom => "custom",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::Gemini => "Google Gemini",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::LunaRoute => "LunaRoute",
            Self::Custom => "Custom",
        }
    }

    pub const fn default_address(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some(OPENROUTER_ADDRESS),
            Self::Gemini => Some(GEMINI_ADDRESS),
            Self::OpenAi => Some(OPENAI_ADDRESS),
            Self::Anthropic => Some(ANTHROPIC_ADDRESS),
            Self::LunaRoute => Some(DEFAULT_GATEWAY),
            Self::Custom => None,
        }
    }

    pub const fn default_model(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some(DEFAULT_OPENROUTER_MODEL),
            Self::Gemini => Some(DEFAULT_GEMINI_MODEL),
            Self::OpenAi => Some(DEFAULT_OPENAI_MODEL),
            Self::Anthropic => Some(DEFAULT_ANTHROPIC_MODEL),
            Self::LunaRoute => Some(DEFAULT_GATEWAY_MODEL),
            Self::Custom => None,
        }
    }

    pub const fn default_wire(self) -> Option<Wire> {
        match self {
            Self::OpenRouter | Self::Gemini | Self::OpenAi => Some(Wire::OpenAi),
            Self::Anthropic => Some(Wire::Anthropic),
            Self::LunaRoute | Self::Custom => None,
        }
    }

    pub const fn provider(self) -> Provider {
        match self {
            Self::OpenRouter => Provider::OpenRouter,
            Self::Gemini => Provider::Gemini,
            Self::OpenAi => Provider::OpenAi,
            Self::Anthropic => Provider::Anthropic,
            Self::LunaRoute => Provider::Gateway,
            Self::Custom => Provider::Custom,
        }
    }

    /// Login keychain account used for this preset (isolated for OpenRouter).
    pub const fn keychain_account(self) -> &'static str {
        match self {
            Self::OpenRouter => OPENROUTER_KEYCHAIN_ACCOUNT,
            Self::Gemini | Self::OpenAi | Self::Anthropic | Self::LunaRoute | Self::Custom => {
                DEFAULT_KEYCHAIN_ACCOUNT
            }
        }
    }

    /// Infers a well-known preset from a configured endpoint URL.
    pub fn from_endpoint(endpoint: &str) -> Option<Self> {
        let web = Web::parse(endpoint)?;
        let host = web.host.as_str();
        if host == "openrouter.ai" || host.ends_with(".openrouter.ai") {
            Some(Self::OpenRouter)
        } else if host == "generativelanguage.googleapis.com" {
            Some(Self::Gemini)
        } else if host == "api.openai.com" {
            Some(Self::OpenAi)
        } else if host == "api.anthropic.com" {
            Some(Self::Anthropic)
        } else if host == "lunaroute.com" || host.ends_with(".lunaroute.com") {
            Some(Self::LunaRoute)
        } else {
            None
        }
    }

    /// Maps saved `Prefs` (`ai_provider`, `ai_endpoint`) to the corresponding Cloud preset.
    pub fn from_prefs(ai_provider: &str, ai_endpoint: &str) -> Self {
        let endpoint = ai_endpoint.trim();
        match ai_provider.trim().to_ascii_lowercase().as_str() {
            "openrouter" | "open-router" => Self::OpenRouter,
            "gemini" | "google" | "google-gemini" => Self::Gemini,
            "openai" | "open-ai" => Self::OpenAi,
            "anthropic" => Self::Anthropic,
            "custom" => Self::Custom,
            "gateway" | "lunaroute" => {
                if endpoint.is_empty() {
                    Self::LunaRoute
                } else {
                    Self::from_endpoint(endpoint).unwrap_or(Self::Custom)
                }
            }
            _ => {
                if endpoint.is_empty() {
                    Self::Gemini
                } else {
                    Self::from_endpoint(endpoint).unwrap_or(Self::Custom)
                }
            }
        }
    }
}

/// Returns whether a model ID is one of the known built-in defaults (safe to swap when switching
/// providers so stale models like `glm-5.3` do not carry over to Google Gemini).
pub fn is_known_default_model(model: &str) -> bool {
    let clean = strip_models_prefix(model.trim());
    clean.is_empty()
        || clean.eq_ignore_ascii_case("offline-studio")
        || clean.eq_ignore_ascii_case(DEFAULT_OPENROUTER_MODEL)
        || clean.eq_ignore_ascii_case("anthropic/claude-sonnet-4")
        || clean.eq_ignore_ascii_case(DEFAULT_GEMINI_MODEL)
        || clean.eq_ignore_ascii_case(DEFAULT_OPENAI_MODEL)
        || clean.eq_ignore_ascii_case("gpt-4.1-mini")
        || clean.eq_ignore_ascii_case(DEFAULT_ANTHROPIC_MODEL)
        || clean.eq_ignore_ascii_case(DEFAULT_GATEWAY_MODEL)
}

/// Strips a leading `"models/"` prefix (common on Gemini endpoints) without altering the stored ID.
pub fn strip_models_prefix(raw_id: &str) -> &str {
    raw_id
        .strip_prefix("models/")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(raw_id)
}

/// Compares two model IDs ignoring a leading `"models/"` prefix and ASCII case.
pub fn model_matches(a: &str, b: &str) -> bool {
    let left = strip_models_prefix(a.trim());
    let right = strip_models_prefix(b.trim());
    !left.is_empty() && left.eq_ignore_ascii_case(right)
}

/// Returns whether `current` matches any model in `models` (tolerant of Gemini's `"models/"` prefix).
pub fn model_in_list(current: &str, models: &[String]) -> bool {
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return false;
    }
    models
        .iter()
        .any(|candidate| model_matches(trimmed, candidate))
}

/// Filters out obvious non-chat / media / embedding endpoints when auto-picking a default model.
pub fn is_likely_chat_model(id: &str) -> bool {
    let lower = strip_models_prefix(id).to_ascii_lowercase();
    const NON_CHAT: [&str; 15] = [
        "embedding",
        "embed-",
        "whisper",
        "tts",
        "dall-e",
        "imagen",
        "veo",
        "lyria",
        "transcribe",
        "robotics",
        "nano-banana",
        "moderation",
        "realtime",
        "audio-preview",
        "aqa",
    ];
    !NON_CHAT.iter().any(|needle| lower.contains(needle))
}

fn find_exact_or_stripped(models: &[String], wanted: &str) -> Option<String> {
    if let Some(exact) = models.iter().find(|m| m.eq_ignore_ascii_case(wanted)) {
        return Some(exact.clone());
    }
    models.iter().find(|m| model_matches(m, wanted)).cloned()
}

fn find_chat_matching(models: &[String], pred: impl Fn(&str) -> bool) -> Option<String> {
    models
        .iter()
        .find(|m| {
            let clean = strip_models_prefix(m).to_ascii_lowercase();
            is_likely_chat_model(m) && pred(&clean)
        })
        .cloned()
}

/// Pins curated writing models present in an OpenRouter `/models` catalog at the top, followed by
/// the remaining catalog in its existing order.
pub fn order_openrouter_models(models: &[String]) -> Vec<String> {
    let mut pinned = Vec::new();
    for curated in OPENROUTER_CURATED_MODELS {
        if let Some(found) = models
            .iter()
            .find(|m| m.eq_ignore_ascii_case(curated))
            .filter(|found| {
                !pinned
                    .iter()
                    .any(|p: &String| p.eq_ignore_ascii_case(found))
            })
        {
            pinned.push(found.clone());
        }
    }
    let mut rest: Vec<String> = models
        .iter()
        .filter(|m| !pinned.iter().any(|p| p.eq_ignore_ascii_case(m)))
        .cloned()
        .collect();
    pinned.append(&mut rest);
    pinned
}

/// Counts how many leading items in an ordered OpenRouter list belong to [`OPENROUTER_CURATED_MODELS`].
pub fn openrouter_curated_count(ordered_models: &[String]) -> usize {
    ordered_models
        .iter()
        .take_while(|id| {
            OPENROUTER_CURATED_MODELS
                .iter()
                .any(|curated| id.eq_ignore_ascii_case(curated))
        })
        .count()
}

/// Picks the best available model from a freshly fetched `/models` list for the active preset.
pub fn pick_best_model(preset: Option<CloudPreset>, models: &[String]) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    match preset {
        Some(CloudPreset::OpenRouter) => OPENROUTER_CURATED_MODELS
            .iter()
            .find_map(|curated| find_exact_or_stripped(models, curated))
            .or_else(|| {
                find_chat_matching(models, |m| {
                    m.ends_with(":free") && (m.contains("glm") || m.contains("deepseek"))
                })
            })
            .or_else(|| find_chat_matching(models, |m| m.contains("deepseek")))
            .or_else(|| find_chat_matching(models, |m| m.contains("gemini-")))
            .or_else(|| find_chat_matching(models, |_| true))
            .or_else(|| models.first().cloned()),
        Some(CloudPreset::Gemini) => find_exact_or_stripped(models, DEFAULT_GEMINI_MODEL)
            .or_else(|| find_chat_matching(models, |m| m.starts_with("gemini-4")))
            .or_else(|| find_chat_matching(models, |m| m.contains("gemini-2.5-flash")))
            .or_else(|| find_chat_matching(models, |m| m.contains("gemini-flash")))
            .or_else(|| find_chat_matching(models, |m| m.starts_with("gemini-")))
            .or_else(|| find_chat_matching(models, |_| true))
            .or_else(|| models.first().cloned()),
        Some(CloudPreset::OpenAi) => find_exact_or_stripped(models, DEFAULT_OPENAI_MODEL)
            .or_else(|| find_exact_or_stripped(models, "gpt-4.1-mini"))
            .or_else(|| find_exact_or_stripped(models, "gpt-4o"))
            .or_else(|| find_chat_matching(models, |m| m.starts_with("gpt-")))
            .or_else(|| find_chat_matching(models, |_| true))
            .or_else(|| models.first().cloned()),
        Some(CloudPreset::Anthropic) => find_exact_or_stripped(models, DEFAULT_ANTHROPIC_MODEL)
            .or_else(|| find_chat_matching(models, |m| m.starts_with("claude-sonnet-4-5")))
            .or_else(|| find_chat_matching(models, |m| m.contains("claude-sonnet")))
            .or_else(|| find_chat_matching(models, |m| m.starts_with("claude-")))
            .or_else(|| find_chat_matching(models, |_| true))
            .or_else(|| models.first().cloned()),
        Some(CloudPreset::LunaRoute) => find_exact_or_stripped(models, DEFAULT_GATEWAY_MODEL)
            .or_else(|| find_chat_matching(models, |_| true))
            .or_else(|| models.first().cloned()),
        Some(CloudPreset::Custom) | None => {
            find_chat_matching(models, |_| true).or_else(|| models.first().cloned())
        }
    }
}

/// Concise host summary for collapsed endpoint disclosure labels (e.g. `api.openai.com`).
pub fn host_summary(url: &str) -> String {
    match Web::parse(url) {
        Some(web) => web.authority,
        None => url
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_presets_carry_expected_urls_wires_and_models() {
        assert_eq!(CloudPreset::Gemini.label(), "Google Gemini");
        assert_eq!(CloudPreset::Gemini.default_address(), Some(GEMINI_ADDRESS));
        assert_eq!(
            CloudPreset::Gemini.default_model(),
            Some("gemini-4-hydrogen")
        );
        assert_eq!(CloudPreset::Gemini.default_wire(), Some(Wire::OpenAi));

        assert_eq!(CloudPreset::OpenAi.default_address(), Some(OPENAI_ADDRESS));
        assert_eq!(CloudPreset::OpenAi.default_model(), Some("gpt-4o-mini"));
        assert_eq!(CloudPreset::OpenAi.default_wire(), Some(Wire::OpenAi));

        assert_eq!(
            CloudPreset::Anthropic.default_address(),
            Some("https://api.anthropic.com/v1/messages")
        );
        assert_eq!(
            CloudPreset::Anthropic.default_model(),
            Some("claude-sonnet-4-5")
        );
        assert_eq!(CloudPreset::Anthropic.default_wire(), Some(Wire::Anthropic));

        assert_eq!(
            CloudPreset::LunaRoute.default_address(),
            Some(DEFAULT_GATEWAY)
        );
        assert_eq!(CloudPreset::LunaRoute.default_model(), Some("glm-5.3"));
        assert_eq!(CloudPreset::LunaRoute.default_wire(), None);

        assert_eq!(CloudPreset::Custom.default_address(), None);
        assert_eq!(CloudPreset::Custom.default_model(), None);
        assert_eq!(CloudPreset::Custom.default_wire(), None);
    }

    #[test]
    fn preset_inference_recognizes_known_endpoints_and_legacy_prefs() {
        assert_eq!(
            CloudPreset::from_prefs("gateway", GEMINI_ADDRESS),
            CloudPreset::Gemini
        );
        assert_eq!(
            CloudPreset::from_prefs("gateway", ""),
            CloudPreset::LunaRoute
        );
        assert_eq!(
            CloudPreset::from_prefs("gateway", "https://proxy.internal/v1"),
            CloudPreset::Custom
        );
        assert_eq!(CloudPreset::from_prefs("offline", ""), CloudPreset::Gemini);
        assert_eq!(
            CloudPreset::from_prefs("offline", OPENAI_ADDRESS),
            CloudPreset::OpenAi
        );
        assert_eq!(AiMode::from_provider_str("local"), AiMode::Local);
        assert_eq!(AiMode::from_provider_str("gemini"), AiMode::Cloud);
    }

    #[test]
    fn pick_best_model_prefers_gemini_4_hydrogen_and_skips_non_chat_models() {
        let gemini_models: Vec<String> = [
            "models/gemini-embedding-2",
            "models/imagen-4",
            "models/gemini-4-hydrogen",
            "models/gemini-2.5-flash",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(
            pick_best_model(Some(CloudPreset::Gemini), &gemini_models).as_deref(),
            Some("models/gemini-4-hydrogen")
        );
        assert!(model_in_list("gemini-4-hydrogen", &gemini_models));
        assert!(model_in_list("models/gemini-4-hydrogen", &gemini_models));
        assert!(!model_in_list("glm-5.3", &gemini_models));

        let gemini_without_hydrogen: Vec<String> = [
            "models/gemini-embedding-2",
            "models/gemini-4-neon",
            "models/gemini-2.5-flash",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(
            pick_best_model(Some(CloudPreset::Gemini), &gemini_without_hydrogen).as_deref(),
            Some("models/gemini-4-neon")
        );

        let openai_models: Vec<String> = [
            "text-embedding-3-small",
            "whisper-1",
            "gpt-4o-mini",
            "gpt-4o",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(
            pick_best_model(Some(CloudPreset::OpenAi), &openai_models).as_deref(),
            Some("gpt-4o-mini")
        );

        let anthropic_models: Vec<String> = ["claude-3-haiku", "claude-sonnet-4-5-20250929"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(
            pick_best_model(Some(CloudPreset::Anthropic), &anthropic_models).as_deref(),
            Some("claude-sonnet-4-5-20250929")
        );
    }

    #[test]
    fn openrouter_preset_ordering_and_best_model_pin_curated_writing_models() {
        assert_eq!(CloudPreset::ALL[0], CloudPreset::OpenRouter);
        assert_eq!(CloudPreset::OpenRouter.id(), "openrouter");
        assert_eq!(CloudPreset::OpenRouter.label(), "OpenRouter");
        assert_eq!(
            CloudPreset::OpenRouter.default_address(),
            Some(OPENROUTER_ADDRESS)
        );
        assert_eq!(
            CloudPreset::OpenRouter.default_model(),
            Some(DEFAULT_OPENROUTER_MODEL)
        );
        assert_eq!(CloudPreset::OpenRouter.default_wire(), Some(Wire::OpenAi));
        assert_eq!(
            CloudPreset::OpenRouter.keychain_account(),
            OPENROUTER_KEYCHAIN_ACCOUNT
        );
        assert_eq!(
            CloudPreset::from_prefs("openrouter", ""),
            CloudPreset::OpenRouter
        );
        assert_eq!(
            CloudPreset::from_prefs("gateway", OPENROUTER_ADDRESS),
            CloudPreset::OpenRouter
        );

        let catalog: Vec<String> = [
            "deepseek/deepseek-r1",
            "google/gemini-helium",
            "meta-llama/llama-4-maverick",
            "qwen/qwen4-max",
            "z-ai/glm-5.3:free",
            "mistralai/mistral-large",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let ordered = order_openrouter_models(&catalog);
        assert_eq!(
            ordered,
            vec![
                "z-ai/glm-5.3:free",
                "qwen/qwen4-max",
                "google/gemini-helium",
                "deepseek/deepseek-r1",
                "meta-llama/llama-4-maverick",
                "mistralai/mistral-large",
            ]
        );
        assert_eq!(openrouter_curated_count(&ordered), 3);
        assert_eq!(
            pick_best_model(Some(CloudPreset::OpenRouter), &catalog).as_deref(),
            Some("z-ai/glm-5.3:free")
        );

        let subset: Vec<String> = [
            "meta-llama/llama-4-maverick",
            "deepseek/deepseek-v4.1-flash",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(
            pick_best_model(Some(CloudPreset::OpenRouter), &subset).as_deref(),
            Some("deepseek/deepseek-v4.1-flash")
        );
    }
}
