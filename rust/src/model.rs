//! Data model for the routerplus provider catalog (mirrors `catalog/providers.json`).

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Plain header map. Keys keep the spelling from the provider config.
pub type HeaderMap = BTreeMap<String, String>;

/// Values for the provider's `url_params` (e.g. `account_id`).
pub type Params = BTreeMap<String, String>;

/// UI text available in four languages. Deserializes from a plain string
/// (expanded to all four languages) or an object with `zh` / `zh-Hant` / `en` / `ja`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct LocalizedText {
    pub zh: String,
    pub zh_hant: String,
    pub en: String,
    pub ja: String,
}

impl LocalizedText {
    pub fn new(
        zh: impl Into<String>,
        zh_hant: impl Into<String>,
        en: impl Into<String>,
        ja: impl Into<String>,
    ) -> Self {
        LocalizedText {
            zh: zh.into(),
            zh_hant: zh_hant.into(),
            en: en.into(),
            ja: ja.into(),
        }
    }

    /// Use the same text for all four languages.
    pub fn uniform(text: impl Into<String>) -> Self {
        let text = text.into();
        LocalizedText {
            zh: text.clone(),
            zh_hant: text.clone(),
            en: text.clone(),
            ja: text,
        }
    }

    /// Pick one language: `zh`, `zh-Hant`, `en` or `ja`.
    pub fn get(&self, language: &str) -> Option<&str> {
        match language {
            "zh" => Some(&self.zh),
            "zh-Hant" => Some(&self.zh_hant),
            "en" => Some(&self.en),
            "ja" => Some(&self.ja),
            _ => None,
        }
    }
}

impl Serialize for LocalizedText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("LocalizedText", 4)?;
        state.serialize_field("zh", &self.zh)?;
        state.serialize_field("zh-Hant", &self.zh_hant)?;
        state.serialize_field("en", &self.en)?;
        state.serialize_field("ja", &self.ja)?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for LocalizedText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LocalizedTextVisitor;

        impl<'de> Visitor<'de> for LocalizedTextVisitor {
            type Value = LocalizedText;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or an object with zh, zh-Hant, en, ja fields")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<LocalizedText, E> {
                Ok(LocalizedText::uniform(value))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<LocalizedText, E> {
                Ok(LocalizedText::uniform(value))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<LocalizedText, A::Error> {
                let mut zh: Option<String> = None;
                let mut zh_hant: Option<String> = None;
                let mut en: Option<String> = None;
                let mut ja: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "zh" => zh = Some(map.next_value()?),
                        "zh-Hant" | "zh_hant" => zh_hant = Some(map.next_value()?),
                        "en" => en = Some(map.next_value()?),
                        "ja" => ja = Some(map.next_value()?),
                        _ => {
                            let _: de::IgnoredAny = map.next_value()?;
                        }
                    }
                }
                let en_value = en.clone().unwrap_or_default();
                Ok(LocalizedText {
                    zh: zh.unwrap_or_else(|| en_value.clone()),
                    zh_hant: zh_hant.unwrap_or_else(|| en_value.clone()),
                    en: en_value,
                    ja: ja.unwrap_or_default(),
                })
            }
        }

        deserializer.deserialize_any(LocalizedTextVisitor)
    }
}

/// How the upstream authenticates and which wire dialect it speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuthType {
    #[serde(rename = "api_key")]
    ApiKey,
    #[serde(rename = "chatgpt_oauth")]
    ChatgptOauth,
    #[serde(rename = "kiro_oauth")]
    KiroOauth,
    #[serde(rename = "gemini_api_key")]
    GeminiApiKey,
    #[serde(rename = "openai_responses_api_key")]
    OpenaiResponsesApiKey,
    #[serde(rename = "openai_chat_completions_api_key")]
    OpenaiChatCompletionsApiKey,
    #[serde(rename = "gemini_interactions_api_key")]
    GeminiInteractionsApiKey,
    #[serde(rename = "bearer")]
    Bearer,
    #[serde(rename = "header")]
    Header,
    #[serde(rename = "query")]
    Query,
}

impl AuthType {
    pub const ALL: [AuthType; 10] = [
        AuthType::ApiKey,
        AuthType::ChatgptOauth,
        AuthType::KiroOauth,
        AuthType::GeminiApiKey,
        AuthType::OpenaiResponsesApiKey,
        AuthType::OpenaiChatCompletionsApiKey,
        AuthType::GeminiInteractionsApiKey,
        AuthType::Bearer,
        AuthType::Header,
        AuthType::Query,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AuthType::ApiKey => "api_key",
            AuthType::ChatgptOauth => "chatgpt_oauth",
            AuthType::KiroOauth => "kiro_oauth",
            AuthType::GeminiApiKey => "gemini_api_key",
            AuthType::OpenaiResponsesApiKey => "openai_responses_api_key",
            AuthType::OpenaiChatCompletionsApiKey => "openai_chat_completions_api_key",
            AuthType::GeminiInteractionsApiKey => "gemini_interactions_api_key",
            AuthType::Bearer => "bearer",
            AuthType::Header => "header",
            AuthType::Query => "query",
        }
    }

    pub fn is_oauth(self) -> bool {
        matches!(self, AuthType::ChatgptOauth | AuthType::KiroOauth)
    }

    pub fn is_gemini(self) -> bool {
        matches!(
            self,
            AuthType::GeminiApiKey | AuthType::GeminiInteractionsApiKey
        )
    }
}

impl fmt::Display for AuthType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AuthHeaderFormat {
    #[default]
    #[serde(rename = "raw")]
    Raw,
    #[serde(rename = "bearer")]
    Bearer,
    #[serde(rename = "token")]
    Token,
    #[serde(rename = "key")]
    Key,
}

/// `messages` = chat pipeline; `systemone` = decision protocol (`/v1/systemone`);
/// `other` = non-chat endpoint whose wire shape is given by `api_style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EndpointProtocol {
    #[default]
    #[serde(rename = "messages")]
    Messages,
    #[serde(rename = "systemone")]
    Systemone,
    #[serde(rename = "other")]
    Other,
}

impl EndpointProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            EndpointProtocol::Messages => "messages",
            EndpointProtocol::Systemone => "systemone",
            EndpointProtocol::Other => "other",
        }
    }
}

/// What kind of model API an endpoint exposes. Independent of `protocol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EndpointFamily {
    #[default]
    #[serde(rename = "chat")]
    Chat,
    #[serde(rename = "realtime")]
    Realtime,
    #[serde(rename = "speech_to_text")]
    SpeechToText,
    #[serde(rename = "speech_translation")]
    SpeechTranslation,
    #[serde(rename = "text_to_speech")]
    TextToSpeech,
    #[serde(rename = "embeddings")]
    Embeddings,
    #[serde(rename = "rerank")]
    Rerank,
    #[serde(rename = "image_generation")]
    ImageGeneration,
    #[serde(rename = "image_edit")]
    ImageEdit,
    #[serde(rename = "video_generation")]
    VideoGeneration,
    #[serde(rename = "music_generation")]
    MusicGeneration,
    #[serde(rename = "moderation")]
    Moderation,
    #[serde(rename = "ocr")]
    Ocr,
    #[serde(rename = "3d_generation")]
    ThreeDGeneration,
    #[serde(rename = "other")]
    Other,
}

impl EndpointFamily {
    pub const ALL: [EndpointFamily; 15] = [
        EndpointFamily::Chat,
        EndpointFamily::Realtime,
        EndpointFamily::SpeechToText,
        EndpointFamily::SpeechTranslation,
        EndpointFamily::TextToSpeech,
        EndpointFamily::Embeddings,
        EndpointFamily::Rerank,
        EndpointFamily::ImageGeneration,
        EndpointFamily::ImageEdit,
        EndpointFamily::VideoGeneration,
        EndpointFamily::MusicGeneration,
        EndpointFamily::Moderation,
        EndpointFamily::Ocr,
        EndpointFamily::ThreeDGeneration,
        EndpointFamily::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EndpointFamily::Chat => "chat",
            EndpointFamily::Realtime => "realtime",
            EndpointFamily::SpeechToText => "speech_to_text",
            EndpointFamily::SpeechTranslation => "speech_translation",
            EndpointFamily::TextToSpeech => "text_to_speech",
            EndpointFamily::Embeddings => "embeddings",
            EndpointFamily::Rerank => "rerank",
            EndpointFamily::ImageGeneration => "image_generation",
            EndpointFamily::ImageEdit => "image_edit",
            EndpointFamily::VideoGeneration => "video_generation",
            EndpointFamily::MusicGeneration => "music_generation",
            EndpointFamily::Moderation => "moderation",
            EndpointFamily::Ocr => "ocr",
            EndpointFamily::ThreeDGeneration => "3d_generation",
            EndpointFamily::Other => "other",
        }
    }
}

/// Transport used to reach an endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EndpointTransport {
    #[default]
    #[serde(rename = "http")]
    Http,
    #[serde(rename = "websocket")]
    Websocket,
}

impl EndpointTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            EndpointTransport::Http => "http",
            EndpointTransport::Websocket => "websocket",
        }
    }
}

/// Wire dialect of a System One endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SystemoneWire {
    #[default]
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "cloudflare_run")]
    CloudflareRun,
}

impl SystemoneWire {
    pub fn as_str(self) -> &'static str {
        match self {
            SystemoneWire::Standard => "standard",
            SystemoneWire::CloudflareRun => "cloudflare_run",
        }
    }
}

/// Shape of a provider's model-list response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelsEnvelopeKind {
    #[serde(rename = "openai")]
    Openai,
    #[serde(rename = "gemini")]
    Gemini,
    #[serde(rename = "cloudflare")]
    Cloudflare,
}

impl ModelsEnvelopeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ModelsEnvelopeKind::Openai => "openai",
            ModelsEnvelopeKind::Gemini => "gemini",
            ModelsEnvelopeKind::Cloudflare => "cloudflare",
        }
    }
}

/// Protocol family a caller must speak when sending a request to the resolved upstream.
///
/// Chat endpoints use the translated protocol families; non-chat endpoints use
/// the endpoint's explicit `api_style` string (e.g. `openai_embeddings`), which
/// is kept verbatim in [`ApiStyle::Other`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ApiStyle {
    AnthropicMessages,
    OpenaiResponses,
    OpenaiChatCompletions,
    GeminiGenerateContent,
    GeminiInteractions,
    Systemone,
    KiroCodewhisperer,
    Other(String),
}

impl ApiStyle {
    pub fn as_str(&self) -> &str {
        match self {
            ApiStyle::AnthropicMessages => "anthropic_messages",
            ApiStyle::OpenaiResponses => "openai_responses",
            ApiStyle::OpenaiChatCompletions => "openai_chat_completions",
            ApiStyle::GeminiGenerateContent => "gemini_generate_content",
            ApiStyle::GeminiInteractions => "gemini_interactions",
            ApiStyle::Systemone => "systemone",
            ApiStyle::KiroCodewhisperer => "kiro_codewhisperer",
            ApiStyle::Other(value) => value.as_str(),
        }
    }

    /// Parse an `api_style` string, keeping unknown values verbatim.
    pub fn parse(value: &str) -> ApiStyle {
        match value {
            "anthropic_messages" => ApiStyle::AnthropicMessages,
            "openai_responses" => ApiStyle::OpenaiResponses,
            "openai_chat_completions" => ApiStyle::OpenaiChatCompletions,
            "gemini_generate_content" => ApiStyle::GeminiGenerateContent,
            "gemini_interactions" => ApiStyle::GeminiInteractions,
            "systemone" => ApiStyle::Systemone,
            "kiro_codewhisperer" => ApiStyle::KiroCodewhisperer,
            other => ApiStyle::Other(other.to_string()),
        }
    }
}

impl Serialize for ApiStyle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ApiStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(ApiStyle::parse(&value))
    }
}

impl fmt::Display for ApiStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A value the user supplies when creating a connection; referenced as `{id}` in templates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlParam {
    pub id: String,
    #[serde(default)]
    pub label: LocalizedText,
    #[serde(default)]
    pub placeholder: Option<LocalizedText>,
    pub pattern: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEndpoint {
    pub id: String,
    #[serde(default)]
    pub label: LocalizedText,
    #[serde(default)]
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub family: EndpointFamily,
    #[serde(default)]
    pub transport: EndpointTransport,
    pub base_url: String,
    /// Canonical path template; `messages_path` remains accepted as an alias.
    #[serde(rename = "path", alias = "messages_path")]
    pub messages_path: String,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub billing: Option<String>,
    #[serde(default)]
    pub protocol: EndpointProtocol,
    /// Exact wire API shape for non-chat families (e.g. `openai_embeddings`).
    #[serde(default)]
    pub api_style: Option<String>,
    /// Per-endpoint auth override; `None` means use the provider-level auth.
    #[serde(default)]
    pub auth: Option<Auth>,
    /// Overrides provider-level `model_discovery.example_models` when non-empty.
    #[serde(default)]
    pub example_models: Vec<String>,
    #[serde(default)]
    pub headers: HeaderMap,
    #[serde(default)]
    pub systemone_wire: SystemoneWire,
    /// Official documentation URL that this endpoint config was verified against.
    #[serde(default)]
    pub source_url: Option<String>,
    /// Date (`YYYY-MM-DD`) this endpoint config was verified.
    #[serde(default)]
    pub verified_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Auth {
    #[serde(rename = "type")]
    pub auth_type: AuthType,
    pub header_name: String,
    #[serde(default)]
    pub header_format: AuthHeaderFormat,
}

fn default_true() -> bool {
    true
}

fn default_models_path() -> String {
    "/v1/models".to_string()
}

fn default_cache_ttl_hours() -> u32 {
    24
}

fn default_cache_ttl_minutes() -> u32 {
    10
}

fn default_balance_method() -> String {
    "GET".to_string()
}

fn default_balance_parser() -> String {
    "deepseek".to_string()
}

fn default_compatibility() -> String {
    "untested".to_string()
}

fn default_category() -> String {
    "first_party".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDiscovery {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_models_path")]
    pub path: String,
    /// Full URL used instead of `base_url + path` when present. May contain url_params.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_cache_ttl_hours")]
    pub cache_ttl_hours: u32,
    #[serde(default)]
    pub example_models: Vec<String>,
    /// Explicit response envelope; `None` = choose by auth type.
    #[serde(default)]
    pub envelope: Option<ModelsEnvelopeKind>,
}

impl Default for ModelDiscovery {
    fn default() -> Self {
        ModelDiscovery {
            enabled: true,
            path: default_models_path(),
            url: None,
            cache_ttl_hours: default_cache_ttl_hours(),
            example_models: Vec::new(),
            envelope: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonBalanceSpec {
    pub remaining: String,
    #[serde(default)]
    pub used: Option<String>,
    #[serde(default)]
    pub available: Option<String>,
    #[serde(default)]
    pub divisor: Option<f64>,
    pub unit: String,
    #[serde(default)]
    pub low_below: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BalanceDiscovery {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub url: String,
    #[serde(default = "default_balance_method")]
    pub method: String,
    #[serde(default = "default_balance_parser")]
    pub parser: String,
    #[serde(default = "default_cache_ttl_minutes")]
    pub cache_ttl_minutes: u32,
    #[serde(default)]
    pub json: Option<JsonBalanceSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub display_name: LocalizedText,
    #[serde(default)]
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub docs_url: Option<String>,
    #[serde(default)]
    pub api_key_url: Option<String>,
    #[serde(default = "default_compatibility")]
    pub compatibility: String,
    #[serde(default)]
    pub compatibility_notes: Option<LocalizedText>,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub url_params: Vec<UrlParam>,
    #[serde(default)]
    pub endpoints: Vec<ProviderEndpoint>,
    #[serde(default)]
    pub default_endpoint: Option<String>,
    pub auth: Auth,
    #[serde(default)]
    pub required_headers: HeaderMap,
    #[serde(default)]
    pub forward_headers: Vec<String>,
    #[serde(default)]
    pub model_discovery: ModelDiscovery,
    #[serde(default)]
    pub balance_discovery: Option<BalanceDiscovery>,
    /// OpenAI Responses translation only: expose upstream reasoning as thinking blocks.
    #[serde(default)]
    pub expose_reasoning: bool,
    /// OpenAI Responses translation only: default reasoning effort.
    #[serde(default)]
    pub default_reasoning_effort: Option<String>,
    /// Anthropic passthrough only: insert empty thinking placeholders into assistant messages.
    #[serde(default)]
    pub inject_missing_thinking_placeholder: bool,
    #[serde(default)]
    pub server_tools: Vec<String>,
}
