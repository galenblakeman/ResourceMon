//! The services and local programs that Ask AI talks to, and the forms in which they do: the Messages API of Claude, and
//! chat completions for all others. Ollama's own form is turned into those, because only there can a program choose how
//! much of a chat the model reads.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ureq::{Body, http::Response};

use super::{Connection, diagnostics::Completion, tools::Tool};
use crate::http;
use crate::{
    lang::{mark, tr},
    tf,
};

const VERSION: &str = "2026-10-21";
/// What Claude may write for one request, with its thinking.
const MAX_TOKENS: u32 = 16_000;
/// Local models can take minutes.
const LIMIT: Duration = Duration::from_secs(600);
const CONNECT: Duration = Duration::from_secs(15);
const MAX_LINE: u64 = 1 << 20;
const MAX_STREAM: u64 = 8 << 20;
const MAX_TEXT: usize = 64 << 10;
const MAX_CALLS: usize = 32;
const MAX_MODELS: usize = 512;
/// Tokens that a model in Ollama or LM Studio reads. By themselves they take 4096 on most computers, which the first
/// reading overflows.
const CONTEXT: u64 = 16_384;
/// With less, the instructions, the tools and one reading do not fit.
const LEAST_CONTEXT: u64 = 8_192;
/// How the app's own requests to check an answer begin.
pub(super) const CHECK: &str = "[Check:";
/// Keep this much of the loaded context available for generation, including model reasoning.
const LOCAL_OUTPUT: u64 = 3_072;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Claude,
    OpenAi,
    Ollama,
    LmStudio,
    Jan,
    Unsloth,
    LlamaCpp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedsKey {
    Yes,
    Maybe,
    No,
}

impl Provider {
    /// Those in the cloud first.
    pub const ALL: [Self; 7] = [
        Self::OpenAi,
        Self::Claude,
        Self::Ollama,
        Self::LmStudio,
        Self::Jan,
        Self::Unsloth,
        Self::LlamaCpp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "OpenAI",
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::Jan => "Jan",
            Self::Unsloth => "Unsloth Desktop",
            Self::LlamaCpp => "llama.cpp",
        }
    }

    /// Bytes of a chat that fit beside the instructions and the tools, with room for an answer. Readings have about two
    /// bytes for each token.
    pub fn room(self) -> usize {
        match self {
            Self::Ollama => 24 << 10,
            _ => usize::MAX,
        }
    }

    /// Whether questions and readings leave this computer.
    pub fn is_cloud(self) -> bool {
        matches!(self, Self::Claude | Self::OpenAi)
    }

    pub fn address(self) -> &'static str {
        match self {
            Self::Claude => "https://api.anthropic.com/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Ollama => "http://127.0.0.1:11434/v1",
            Self::LmStudio => "http://127.0.0.1:1234/v1",
            Self::Jan => "http://127.0.0.1:1337/v1",
            Self::Unsloth => "http://127.0.0.1:8888/v1",
            Self::LlamaCpp => "http://127.0.0.1:9931/v1",
        }
    }

    /// The recommended models, which are those of WinMon: quick and cheap, as each question brings many readings. The
    /// first one that the provider has counts.
    fn recommended_models(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &[
                "claude-haiku-5-5",
                "claude-haiku-4-5",
                "claude-haiku-4-5-20251001",
            ],
            Self::OpenAi => &["gpt-5.4-mini", "gpt-5.4-mini-2026-03-17"],
            _ => &[],
        }
    }

    /// The recommended one of those that the provider has.
    pub fn recommended(self, models: &[String]) -> Option<&'static str> {
        let mut wanted = self.recommended_models().iter().copied();
        wanted.find(|wanted| models.iter().any(|model| model == wanted))
    }

    /// The model to begin with, where one is known.
    pub fn model(self) -> &'static str {
        self.recommended_models().first().copied().unwrap_or("")
    }

    pub fn needs_key(self) -> NeedsKey {
        match self {
            Self::Claude | Self::OpenAi | Self::Unsloth => NeedsKey::Yes,
            Self::Jan | Self::LlamaCpp => NeedsKey::Maybe,
            Self::Ollama | Self::LmStudio => NeedsKey::No,
        }
    }

    /// Where the user gets a key or the program.
    pub fn site(self) -> &'static str {
        match self {
            Self::Claude => "https://platform.claude.com/settings/keys",
            Self::OpenAi => "https://platform.openai.com/api-keys",
            Self::Ollama => "https://ollama.com",
            Self::LmStudio => "https://lmstudio.ai",
            Self::Jan => "https://jan.ai",
            Self::Unsloth => "https://unsloth.ai",
            Self::LlamaCpp => "https://github.com/ggml-org/llama.cpp",
        }
    }

    /// The address to use for what the user typed. A local one must be of this computer: a name could lead elsewhere.
    pub fn checked(self, address: &str) -> Result<String, String> {
        if self.is_cloud() {
            return Ok(self.address().into());
        }
        let parse = || {
            let rest = address.trim().strip_prefix("http://")?;
            let rest = rest.trim_end_matches('/');
            let place = rest.strip_suffix("/v1").unwrap_or(rest);
            let (host, port) = place.rsplit_once(':')?;
            let host = match host {
                "localhost" | "127.0.0.1" => "127.0.0.1",
                "[::1]" => "[::1]",
                _ => return None,
            };
            let port: u16 = port.parse().ok().filter(|port| *port > 0)?;
            Some(format!("http://{host}:{port}/v1"))
        };
        parse().ok_or_else(|| {
            tf!(
                "The address must be on this computer, such as {address}.",
                address = self.address()
            )
        })
    }
}

pub fn is_model(name: &str) -> bool {
    name.len() <= 256 && !name.chars().any(char::is_control)
}

/// One provider, ready for requests.
pub struct Client {
    provider: Provider,
    address: String,
    model: String,
    key: Option<String>,
    agent: ureq::Agent,
    /// What a local server refused, so that it is not sent again.
    without_usage: bool,
    pub without_tools: bool,
    context: Option<u64>,
}

/// What is the same in every request of a chat, and has to be: Claude checks that nothing before its thinking changed.
pub struct Frame<'a> {
    pub system: &'a str,
    pub tools: &'a [Tool],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// `None` if the model wrote no valid object.
    pub arguments: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Answered,
    /// The model waits for the results of its calls.
    Calls,
    Cut,
    Refused,
}

#[derive(Debug)]
pub struct Reply {
    /// The turn as the provider wants it back.
    pub message: Value,
    pub calls: Vec<Call>,
    pub tokens: Option<Tokens>,
    pub end: End,
}

#[derive(Debug)]
pub(super) struct AskError {
    pub completion: Completion,
    pub message: String,
}

impl AskError {
    fn provider(message: impl Into<String>) -> Self {
        Self {
            completion: Completion::ProviderError,
            message: message.into(),
        }
    }

    fn parser(message: impl Into<String>) -> Self {
        Self {
            completion: Completion::ParserError,
            message: message.into(),
        }
    }
}

impl Client {
    pub fn new(
        provider: Provider,
        connection: &Connection,
        key: Option<String>,
    ) -> Result<Self, String> {
        let address = provider.checked(&connection.address)?;
        Ok(Self::at(provider, address, &connection.model, key))
    }

    fn at(provider: Provider, address: String, model: &str, key: Option<String>) -> Self {
        Self {
            provider,
            address,
            model: model.into(),
            key,
            agent: if provider.is_cloud() {
                http::agent(LIMIT)
            } else {
                http::local(LIMIT)
            },
            // Ollama always tells it.
            without_usage: provider == Provider::Ollama,
            without_tools: false,
            context: (provider == Provider::LmStudio).then_some(LEAST_CONTEXT),
        }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = Vec::new();
        if self.provider == Provider::Claude {
            headers.push(("anthropic-version", VERSION.into()));
        }
        if let Some(key) = &self.key {
            headers.push(match self.provider {
                Provider::Claude => ("x-api-key", key.clone()),
                _ => ("authorization", format!("Bearer {key}")),
            });
        }
        headers
    }

    pub fn models(&self) -> Result<Vec<String>, String> {
        let list = if self.provider == Provider::Claude {
            "models?limit=100"
        } else {
            "models"
        };
        let mut request = self.agent.get(format!("{}/{list}", self.address));
        for (name, value) in self.headers() {
            request = request.header(name, value);
        }
        let request = request.config().http_status_as_error(false);
        let request = request
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(2 * CONNECT))
            .build();
        let mut response = self.checked(request.call())?;
        let body = response.body_mut().with_config().limit(MAX_LINE);
        let list: Value = body.read_json().map_err(|_| self.unexpected())?;
        let list = list["data"].as_array().ok_or_else(|| self.unexpected())?;
        let names = list.iter().filter_map(|model| model["id"].as_str());
        let names = names.filter(|name| !name.is_empty() && is_model(name));
        let mut names: Vec<String> = names.take(MAX_MODELS).map(Into::into).collect();
        names.sort_unstable();
        names.dedup();
        Ok(names)
    }

    /// Has LM Studio load the model with enough context, if it is not loaded yet. One that is loaded with too little is
    /// the user's to change. Whatever else is wrong shows when the question is sent.
    pub fn prepare(&mut self) -> Result<(), String> {
        if self.provider == Provider::Ollama && self.is_remote() {
            return Err(tr("This model runs on a server of Ollama, so your questions and readings would leave this computer. Choose one that runs here.").into());
        }
        if self.provider != Provider::LmStudio {
            return Ok(());
        }
        let address = format!("{}/api/v1/models", self.address.trim_end_matches("/v1"));
        let request = self.agent.get(&address).config();
        let request = request.timeout_connect(Some(CONNECT));
        let request = request.timeout_global(Some(2 * CONNECT)).build();
        let Ok(mut response) = request.call() else {
            return Ok(());
        };
        let body = response.body_mut().with_config().limit(MAX_LINE);
        let list: Value = body.read_json().unwrap_or_default();
        let models = || list["models"].as_array().into_iter().flatten();
        let loaded = |model: &Value| model["loaded_instances"].as_array().cloned();
        let mut instances = models().filter_map(loaded).flatten();
        if let Some(instance) = instances.find(|instance| instance["id"] == *self.model) {
            return match instance["config"]["context_length"].as_u64() {
                Some(context) if context < LEAST_CONTEXT => Err(tf!(
                    "LM Studio loaded this model with a context of only {context} tokens. Eject it there and ask again. ResourceMon then loads it with enough.",
                    context
                )),
                Some(context) => {
                    self.context = Some(context);
                    Ok(())
                }
                None => Ok(()),
            };
        }
        let model = models().find(|model| model["key"] == *self.model);
        let Some(model) = model.filter(|model| loaded(model).is_some_and(|all| all.is_empty()))
        else {
            return Ok(());
        };
        let most = model["max_context_length"].as_u64().unwrap_or(CONTEXT);
        if most < LEAST_CONTEXT {
            return Err(tf!(
                "This model takes at most {most} tokens, which is too few for Ask AI. Choose another one.",
                most
            ));
        }
        let request = self.agent.post(format!("{address}/load")).config();
        let request = request.http_status_as_error(false);
        let request = request.timeout_connect(Some(CONNECT)).build();
        let context = CONTEXT.min(most);
        let wanted = json!({ "model": self.model, "context_length": context });
        self.checked(request.send_json(wanted))?;
        self.context = Some(context);
        Ok(())
    }

    /// Whether Ollama passes the chat on to its cloud. Such a model needs no download, so only its name may tell.
    fn is_remote(&self) -> bool {
        let tag = self.model.rsplit_once(':').map(|(_, tag)| tag);
        if tag.is_some_and(|tag| tag.ends_with("cloud")) {
            return true;
        }
        let address = format!("{}/api/show", self.address.trim_end_matches("/v1"));
        let request = self.agent.post(&address).config();
        let request = request.timeout_connect(Some(CONNECT));
        let request = request.timeout_global(Some(2 * CONNECT)).build();
        let Ok(mut response) = request.send_json(json!({ "model": self.model })) else {
            return false;
        };
        let body = response.body_mut().with_config().limit(MAX_STREAM);
        let model: Value = body.read_json().unwrap_or_default();
        model["remote_host"]
            .as_str()
            .is_some_and(|host| !host.is_empty())
    }

    fn unexpected(&self) -> String {
        tf!(
            "{name} sent an answer that cannot be read.",
            name = self.provider.name()
        )
    }

    /// Turns every status but success into an explanation.
    fn checked(
        &self,
        response: Result<Response<Body>, ureq::Error>,
    ) -> Result<Response<Body>, String> {
        let name = self.provider.name();
        let mut response = response.map_err(|error| match self.provider.is_cloud() {
            true => tf!("{name} cannot be reached: {error}", name, error),
            false if matches!(self.provider, Provider::LmStudio | Provider::Jan) => tf!(
                "{name} does not answer at {address}. Open it and turn on its local server.",
                name,
                address = self.address
            ),
            false => tf!(
                "{name} does not answer at {address}. Is it running?",
                name,
                address = self.address
            ),
        })?;
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(response);
        }
        let body = response.body_mut().with_config().limit(64 << 10);
        let body: Value = body.read_json().unwrap_or_default();
        let reason = &body["error"];
        let reason = reason["message"].as_str().or(reason.as_str());
        let reason: String = reason.unwrap_or_default().chars().take(300).collect();
        let problem = match status {
            400 if is_too_long(self.provider, &reason) => tr(TOO_LONG).into(),
            401 | 403 => tf!("{name} did not accept the API key.", name),
            404 => tf!("{name} does not know this model or address.", name),
            429 => tf!("{name} allows no more requests now. Try again later.", name),
            500.. => tf!(
                "{name} has a problem now ({status}). Try again later.",
                name,
                status
            ),
            _ => tf!("{name} refused the request ({status}).", name, status),
        };
        Err(format!("{problem} {reason}").trim_end().into())
    }

    fn body(&self, frame: &Frame<'_>, messages: &[Value], may_call: bool) -> Value {
        // Ollama has no other way to forbid calls.
        let none = self.without_tools || (self.provider == Provider::Ollama && !may_call);
        let tools = if none { &[] } else { frame.tools };
        let mut body = json!({ "model": self.model, "stream": true });
        if self.provider == Provider::Claude {
            body["max_tokens"] = json!(MAX_TOKENS);
            body["system"] = json!(frame.system);
            body["messages"] = json!(messages);
            // The next request repeats all of this one.
            body["cache_control"] = json!({ "type": "ephemeral" });
        } else {
            let system = json!({ "role": "system", "content": frame.system });
            body["messages"] = std::iter::once(&system).chain(messages).cloned().collect();
            if self.provider == Provider::Ollama {
                body["messages"] = to_ollama(&body["messages"]);
                body["options"] = json!({ "num_ctx": CONTEXT });
                // Otherwise it silently drops the oldest part of a long chat, even the question.
                body["truncate"] = json!(false);
                body["shift"] = json!(false);
            }
            if !self.without_usage {
                body["stream_options"] = json!({ "include_usage": true });
            }
            if self.provider == Provider::OpenAi {
                body["store"] = json!(false);
            }
            if let Some(context) = self.context {
                body["max_tokens"] = json!(output_budget(context));
            }
        }
        if tools.is_empty() {
            return body;
        }
        let form = |tool: &Tool| {
            if self.provider == Provider::Claude {
                json!({ "name": tool.name, "description": tool.description, "input_schema": tool.schema })
            } else {
                let function = json!({
                    "name": tool.name, "description": tool.description, "parameters": tool.schema,
                });
                json!({ "type": "function", "function": function })
            }
        };
        body["tools"] = tools.iter().map(form).collect();
        if !may_call {
            body["tool_choice"] = match self.provider {
                Provider::Claude => json!({ "type": "none" }),
                _ => json!("none"),
            };
        }
        body
    }

    /// Drop only complete past turns. The latest question and its entire tool exchange stay together, also when the app
    /// asks to check the answer.
    fn request_body(&self, frame: &Frame<'_>, mut messages: &[Value], may_call: bool) -> Value {
        let Some(context) = self.context else {
            return self.body(frame, messages, may_call);
        };
        let room = context
            .saturating_sub(output_budget(context))
            .saturating_mul(3) as usize;
        loop {
            let body = self.body(frame, messages, may_call);
            if body.to_string().len() <= room {
                return body;
            }
            let Some(next) = messages.iter().skip(1).position(|message| {
                let text = message["content"].as_str().unwrap_or_default();
                message["role"] == "user" && !text.starts_with(CHECK)
            }) else {
                return body;
            };
            messages = &messages[next + 1..];
        }
    }

    /// Sends the conversation, and shows the text of the answer to `on_text` as it comes.
    pub(super) fn ask(
        &mut self,
        frame: &Frame<'_>,
        messages: &[Value],
        may_call: bool,
        stop: &AtomicBool,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, AskError> {
        let address = &self.address;
        let address = match self.provider {
            Provider::Claude => format!("{address}/messages"),
            Provider::Ollama => format!("{}/api/chat", address.trim_end_matches("/v1")),
            _ => format!("{address}/chat/completions"),
        };
        let response = loop {
            let mut request = self.agent.post(&address);
            for (name, value) in self.headers() {
                request = request.header(name, value);
            }
            let request = request.config().http_status_as_error(false);
            let request = request.timeout_connect(Some(CONNECT)).build();
            let sent = request.send_json(self.request_body(frame, messages, may_call));
            let refused = sent.as_ref().is_ok_and(|response| response.status() == 400);
            let refused = refused && !self.provider.is_cloud();
            // Older local servers do not know usage, and some local models no tools.
            if refused && !self.without_usage {
                self.without_usage = true;
                continue;
            }
            match self.checked(sent) {
                // Other reasons, such as a question that is too long, are for the user.
                Err(problem)
                    if refused
                        && !self.without_tools
                        && !frame.tools.is_empty()
                        && problem.to_lowercase().contains("tool") =>
                {
                    self.without_tools = true;
                }
                checked => break checked.map_err(AskError::provider)?,
            }
        };
        let stream = response.into_body().into_reader();
        read(self.provider, stream, stop, on_text).map_err(|mut problem| {
            problem.message = format!("{}: {}", self.provider.name(), tr(&problem.message));
            problem
        })
    }
}

fn output_budget(context: u64) -> u64 {
    LOCAL_OUTPUT.min(context / 3)
}

/// Puts the parts of a reply together.
#[derive(Default)]
struct Parts {
    text: String,
    /// The blocks of a turn of Claude, or one for each call of others.
    blocks: BTreeMap<u64, Value>,
    /// The arguments of calls, which come in pieces of JSON.
    arguments: BTreeMap<u64, String>,
    input: Option<u64>,
    output: Option<u64>,
    reason: Option<String>,
    finished: bool,
}

const TOO_LONG: &str =
    mark("The chat is too long for this model. Start a new one, or ask for less.");
const EARLY: &str = mark("the answer ended early. Try again.");
const INVALID: &str = mark("the answer cannot be read.");

/// In the words of llama.cpp, which most local programs run.
fn is_too_long(provider: Provider, reason: &str) -> bool {
    !provider.is_cloud() && reason.contains("context size")
}

/// Messages in the form of chat completions, as Ollama wants them.
fn to_ollama(messages: &Value) -> Value {
    let mut messages = messages.clone();
    let mut names = BTreeMap::new();
    for message in messages.as_array_mut().into_iter().flatten() {
        for call in message["tool_calls"].as_array_mut().into_iter().flatten() {
            let arguments = call["function"]["arguments"].as_str().unwrap_or("{}");
            call["function"]["arguments"] = serde_json::from_str(arguments).unwrap_or(json!({}));
            names.insert(call["id"].to_string(), call["function"]["name"].clone());
        }
        if let Some(name) = names.get(&message["tool_call_id"].to_string()) {
            message["tool_name"] = name.clone();
        }
    }
    messages
}

/// A part of Ollama's answer in the form of chat completions.
fn from_ollama(event: &Value) -> Value {
    let message = &event["message"];
    let calls = message["tool_calls"].as_array().into_iter().flatten();
    let calls = calls.map(|call| {
        let (name, arguments) = (&call["function"]["name"], &call["function"]["arguments"]);
        // Older versions send no id. Each call comes whole.
        let id = call["id"].as_str().filter(|id| !id.is_empty());
        let arguments = (!arguments.is_null()).then(|| arguments.to_string());
        json!({ "id": id.or(name.as_str()), "function": { "name": name, "arguments": arguments } })
    });
    let calls: Vec<Value> = calls.collect();
    let reason = (event["done"] == true).then(|| event["done_reason"].as_str().unwrap_or("stop"));
    json!({
        "choices": [{
            "delta": { "content": message["content"], "tool_calls": calls },
            "finish_reason": reason,
        }],
        "usage": {
            "prompt_tokens": event["prompt_eval_count"],
            "completion_tokens": event["eval_count"],
        },
    })
}

fn read(
    provider: Provider,
    stream: impl Read,
    stop: &AtomicBool,
    on_text: &mut dyn FnMut(&str),
) -> Result<Reply, AskError> {
    let mut stream = BufReader::new(stream.take(MAX_STREAM));
    let mut parts = Parts::default();
    let mut line = Vec::new();
    while !parts.finished {
        line.clear();
        let read = stream.by_ref().take(MAX_LINE).read_until(b'\n', &mut line);
        if stop.load(Ordering::Relaxed) {
            return Err(AskError::provider("stopped."));
        }
        if read.map_err(|error| AskError::provider(tf!("the connection broke: {error}", error)))?
            == 0
        {
            break;
        }
        // Ollama sends plain lines of JSON.
        let data = line.trim_ascii();
        let data = match provider {
            Provider::Ollama => Some(data).filter(|data| !data.is_empty()),
            _ => data.strip_prefix(b"data:"),
        };
        let Some(data) = data else {
            continue;
        };
        if data.trim_ascii() == b"[DONE]" {
            parts.finished = true;
            break;
        }
        let event: Value = serde_json::from_slice(data).map_err(|_| {
            // Half a line is all that came.
            AskError::parser(if line.ends_with(b"\n") {
                INVALID
            } else {
                EARLY
            })
        })?;
        if let Some(error) = event.get("error").filter(|error| !error.is_null()) {
            let reason = error["message"].as_str().or(error.as_str());
            let reason: String = reason.unwrap_or(tr("an error")).chars().take(300).collect();
            // LM Studio says it only here.
            return Err(AskError::provider(match is_too_long(provider, &reason) {
                true => tr(TOO_LONG).into(),
                false => reason,
            }));
        }
        let event = match provider {
            Provider::Ollama => from_ollama(&event),
            _ => event,
        };
        let text = match provider {
            Provider::Claude => parts.claude(&event),
            _ => parts.completion(&event),
        }
        .map_err(AskError::parser)?;
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            on_text(text);
            parts.text += text;
            if parts.text.len() > MAX_TEXT {
                parts.reason = Some("length".into());
                parts.finished = true;
            }
        }
    }
    match provider {
        Provider::Claude => parts.claude_reply(),
        _ => parts.completion_reply(),
    }
    .map_err(AskError::parser)
}

impl Parts {
    fn claude<'a>(&mut self, event: &'a Value) -> Result<Option<&'a str>, String> {
        let index = event["index"].as_u64().unwrap_or(0);
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                let usage = &event["message"]["usage"];
                let count = |name: &str| usage[name].as_u64();
                self.input = count("input_tokens").map(|fresh| {
                    fresh
                        + count("cache_read_input_tokens").unwrap_or(0)
                        + count("cache_creation_input_tokens").unwrap_or(0)
                });
            }
            "content_block_start" => {
                if self.blocks.len() >= 2 * MAX_CALLS {
                    return Err(INVALID.into());
                }
                let block = &event["content_block"];
                self.blocks.insert(index, block.clone());
                return Ok(block["text"].as_str());
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                let field = match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => "text",
                    "thinking_delta" => "thinking",
                    "signature_delta" => "signature",
                    "input_json_delta" => {
                        let piece = delta["partial_json"].as_str().unwrap_or_default();
                        *self.arguments.entry(index).or_default() += piece;
                        return Ok(None);
                    }
                    _ => return Ok(None),
                };
                let piece = delta[field].as_str().unwrap_or_default();
                let block = self.blocks.get_mut(&index).ok_or(INVALID)?;
                match &mut block[field] {
                    Value::String(text) => *text += piece,
                    other => *other = piece.into(),
                }
                return Ok((field == "text").then_some(piece));
            }
            "message_delta" => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.reason = Some(reason.into());
                }
                // Always the sum so far.
                self.output = event["usage"]["output_tokens"].as_u64().or(self.output);
            }
            "message_stop" => self.finished = true,
            _ => {}
        }
        Ok(None)
    }

    fn claude_reply(mut self) -> Result<Reply, String> {
        let end = match self.reason.as_deref() {
            _ if !self.finished => return Err(EARLY.into()),
            Some("tool_use") => End::Calls,
            Some("refusal") => End::Refused,
            Some("end_turn" | "stop_sequence") => End::Answered,
            _ => End::Cut,
        };
        let mut calls = Vec::new();
        for (index, block) in &mut self.blocks {
            if block["type"] != "tool_use" {
                continue;
            }
            let arguments = match self.arguments.get(index).map(|text| text.trim()) {
                None | Some("") => Some(block["input"].clone()),
                Some(text) => serde_json::from_str(text).ok(),
            };
            let arguments = arguments.filter(Value::is_object);
            block["input"] = arguments.clone().unwrap_or_else(|| json!({}));
            calls.push(Call {
                id: block["id"].as_str().ok_or(INVALID)?.into(),
                name: block["name"].as_str().ok_or(INVALID)?.into(),
                arguments,
            });
        }
        // Claude does not take back empty text.
        let blocks = self.blocks.into_values();
        let content: Vec<Value> = blocks
            .filter(|block| block["type"] != "text" || block["text"] != "")
            .collect();
        Ok(Reply {
            message: json!({ "role": "assistant", "content": content }),
            calls,
            tokens: tokens(self.input, self.output),
            end,
        })
    }

    fn completion<'a>(&mut self, event: &'a Value) -> Result<Option<&'a str>, String> {
        let usage = &event["usage"];
        self.input = usage["prompt_tokens"].as_u64().or(self.input);
        self.output = usage["completion_tokens"].as_u64().or(self.output);
        let choice = &event["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.reason = Some(reason.into());
        }
        let delta = &choice["delta"];
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let id = call["id"].as_str().filter(|id| !id.is_empty());
            let last = self.blocks.len().saturating_sub(1) as u64;
            // Some servers leave out the number.
            let index = call["index"].as_u64().unwrap_or(match id {
                Some(_) => self.blocks.len() as u64,
                None => last,
            });
            if !self.blocks.contains_key(&index) && self.blocks.len() >= MAX_CALLS {
                return Err(INVALID.into());
            }
            let block = self
                .blocks
                .entry(index)
                .or_insert_with(|| json!({ "id": format!("call_{index}"), "name": "" }));
            if let Some(id) = id {
                block["id"] = id.into();
            }
            let function = &call["function"];
            if let Some(name) = function["name"].as_str().filter(|name| !name.is_empty()) {
                block["name"] = name.into();
            }
            let piece = function["arguments"].as_str().unwrap_or_default();
            *self.arguments.entry(index).or_default() += piece;
        }
        Ok(delta["content"].as_str())
    }

    fn completion_reply(self) -> Result<Reply, String> {
        if !self.finished && self.reason.is_none() {
            return Err(EARLY.into());
        }
        let mut calls = Vec::new();
        for (index, block) in &self.blocks {
            let text = self.arguments.get(index).map_or("", |text| text.trim());
            let text = if text.is_empty() { "{}" } else { text };
            let arguments = serde_json::from_str(text).ok();
            calls.push(Call {
                id: block["id"].as_str().unwrap_or_default().into(),
                name: block["name"].as_str().unwrap_or_default().into(),
                arguments: arguments.filter(Value::is_object),
            });
        }
        let end = match self.reason.as_deref() {
            Some("length") => End::Cut,
            Some("content_filter") => End::Refused,
            _ if calls.is_empty() => End::Answered,
            _ => End::Calls,
        };
        let mut message = json!({ "role": "assistant", "content": self.text });
        if !calls.is_empty() {
            let form = |call: &Call| {
                let arguments = call.arguments.clone().unwrap_or_else(|| json!({}));
                let function = json!({ "name": call.name, "arguments": arguments.to_string() });
                json!({ "id": call.id, "type": "function", "function": function })
            };
            message["tool_calls"] = calls.iter().map(form).collect();
        }
        Ok(Reply {
            message,
            calls,
            tokens: tokens(self.input, self.output),
            end,
        })
    }
}

fn tokens(input: Option<u64>, output: Option<u64>) -> Option<Tokens> {
    let (input, output) = input.zip(output)?;
    Some(Tokens { input, output })
}

/// The results of calls, in the form of the provider.
pub fn results(provider: Provider, results: &[(String, Result<String, String>)]) -> Vec<Value> {
    if provider == Provider::Claude {
        // All of them in one message, and nothing else.
        let form = |(id, result): &(String, Result<String, String>)| {
            let (Ok(text) | Err(text)) = result;
            json!({ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": result.is_err() })
        };
        let content: Vec<Value> = results.iter().map(form).collect();
        return vec![json!({ "role": "user", "content": content })];
    }
    let form = |(id, result): &(String, Result<String, String>)| {
        let (Ok(text) | Err(text)) = result;
        json!({ "role": "tool", "tool_call_id": id, "content": text })
    };
    results.iter().map(form).collect()
}

#[cfg(test)]
pub mod tests {
    use std::{io::Write, net::TcpListener, thread};

    use super::*;

    fn stream(events: &[Value]) -> String {
        let lines = events
            .iter()
            .map(|event| format!("event: x\ndata: {event}\n\n"));
        lines.collect()
    }

    fn reply(provider: Provider, text: &str) -> Result<(Reply, String), String> {
        let mut shown = String::new();
        let stop = AtomicBool::new(false);
        let reply = read(provider, text.as_bytes(), &stop, &mut |text| shown += text)
            .map_err(|error| error.message)?;
        Ok((reply, shown))
    }

    /// A turn of Claude that thinks, speaks and reads.
    pub fn claude_call(name: &str, arguments: &str) -> String {
        let (first, second) = arguments.split_at(arguments.len() / 2);
        let start = |index: u32, block: Value| json!({ "type": "content_block_start", "index": index, "content_block": block });
        let delta = |index: u32, delta: Value| json!({ "type": "content_block_delta", "index": index, "delta": delta });
        let usage = json!({ "input_tokens": 10, "cache_read_input_tokens": 5, "output_tokens": 1 });
        stream(&[
            json!({ "type": "message_start", "message": { "usage": usage } }),
            start(
                0,
                json!({ "type": "thinking", "thinking": "", "signature": "" }),
            ),
            json!({ "type": "ping" }),
            delta(0, json!({ "type": "signature_delta", "signature": "sig" })),
            start(1, json!({ "type": "text", "text": "" })),
            delta(1, json!({ "type": "text_delta", "text": "Let me look." })),
            start(
                2,
                json!({ "type": "tool_use", "id": "t1", "name": name, "input": {} }),
            ),
            delta(
                2,
                json!({ "type": "input_json_delta", "partial_json": first }),
            ),
            delta(
                2,
                json!({ "type": "input_json_delta", "partial_json": second }),
            ),
            json!({ "type": "something_new" }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 7 } }),
            json!({ "type": "message_stop" }),
        ])
    }

    pub fn claude_text(text: &str, reason: &str) -> String {
        stream(&[
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 20, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }),
            json!({ "type": "message_delta", "delta": { "stop_reason": reason }, "usage": { "output_tokens": 3 } }),
            json!({ "type": "message_stop" }),
        ])
    }

    /// Answers requests in turn, and returns their bodies.
    pub fn serve(
        answers: Vec<(u16, String)>,
    ) -> (String, thread::JoinHandle<Vec<(String, Value)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let serving = thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, answer) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut stream = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let line = line.to_ascii_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head += &line;
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                requests.push((head, serde_json::from_slice(&body).unwrap_or_default()));
                let length = answer.len();
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 {status} x\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{answer}"
                )
                .unwrap();
            }
            requests
        });
        (address, serving)
    }

    /// A client for a server of a test, which cannot have the address of a provider.
    pub fn client(provider: Provider, address: String, key: Option<&str>) -> Client {
        let mut client = Client::at(provider, address, "m", key.map(Into::into));
        client.agent = http::local(Duration::from_secs(20));
        client
    }

    #[test]
    fn a_turn_of_claude_goes_back_as_it_came() {
        let (reply, shown) =
            reply(Provider::Claude, &claude_call("look", r#"{"limit": 3}"#)).unwrap();
        assert_eq!(shown, "Let me look.");
        assert_eq!(reply.end, End::Calls);
        assert_eq!(
            reply.tokens,
            Some(Tokens {
                input: 15,
                output: 7
            })
        );
        assert_eq!(reply.calls[0].arguments, Some(json!({ "limit": 3 })));
        let content = json!([
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "text", "text": "Let me look." },
            { "type": "tool_use", "id": "t1", "name": "look", "input": { "limit": 3 } },
        ]);
        assert_eq!(reply.message["content"], content);
    }

    #[test]
    fn unfinished_and_failed_answers_are_told_apart() {
        let whole = claude_text("Hi", "end_turn");
        assert_eq!(
            reply(Provider::Claude, &whole).unwrap().0.end,
            End::Answered
        );
        let half = &whole[..whole.find("message_stop").unwrap() - 40];
        assert!(reply(Provider::Claude, half).unwrap_err().contains("early"));
        for (reason, end) in [("max_tokens", End::Cut), ("refusal", End::Refused)] {
            assert_eq!(
                reply(Provider::Claude, &claude_text("", reason))
                    .unwrap()
                    .0
                    .end,
                end
            );
        }
        let error = stream(&[json!({ "type": "error", "error": { "message": "Overloaded" } })]);
        assert_eq!(reply(Provider::Claude, &error).unwrap_err(), "Overloaded");
        let (broken, _) = reply(Provider::Claude, &claude_call("look", "{nonsense")).unwrap();
        assert_eq!(broken.calls[0].arguments, None);
        assert!(reply(Provider::Claude, "data: {").is_err());
        let half = "{\"message\":{\"content\":\"H\"},\"done\":false}\n{\"mess";
        assert!(reply(Provider::Ollama, half).unwrap_err().contains("early"));
    }

    #[test]
    fn calls_of_other_providers_are_put_together() {
        let delta = |delta: Value| json!({ "choices": [{ "delta": delta }] });
        let events = stream(&[
            delta(json!({ "role": "assistant", "content": "One " })),
            delta(json!({ "content": "moment" })),
            delta(
                json!({ "tool_calls": [{ "index": 0, "id": "a", "function": { "name": "x", "arguments": "{\"p\"" } }] }),
            ),
            delta(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": ":1}" } }] })),
            delta(
                json!({ "tool_calls": [{ "id": "b", "function": { "name": "y", "arguments": "" } }] }),
            ),
            json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }),
            json!({ "choices": [], "usage": { "prompt_tokens": 4, "completion_tokens": 2 } }),
        ]);
        let (reply, shown) = reply(Provider::Jan, &format!("{events}data: [DONE]\n")).unwrap();
        assert_eq!((shown.as_str(), reply.end), ("One moment", End::Calls));
        assert_eq!(reply.calls.len(), 2);
        assert_eq!(reply.calls[0].arguments, Some(json!({ "p": 1 })));
        assert_eq!(
            reply.message["tool_calls"][1]["function"]["arguments"],
            "{}"
        );
        assert_eq!(
            reply.tokens,
            Some(Tokens {
                input: 4,
                output: 2
            })
        );
    }

    #[test]
    fn lm_studio_loads_a_model_with_enough_context() {
        let model = |instances: Value| {
            let model =
                json!({ "key": "m", "max_context_length": 262_144, "loaded_instances": instances });
            (200, json!({ "models": [model] }).to_string())
        };
        let loaded = |context: u32| json!([{ "id": "m", "config": { "context_length": context } }]);
        let prepare = |answers| {
            let (address, serving) = serve(answers);
            let mut connection = client(Provider::LmStudio, address, None);
            let result = connection.prepare();
            (result, serving.join().unwrap(), connection.context)
        };
        let (result, requests, context) = prepare(vec![model(json!([])), (200, "{}".into())]);
        assert_eq!(result, Ok(()));
        assert_eq!(context, Some(CONTEXT));
        assert!(requests[0].0.starts_with("get /api/v1/models "));
        assert!(requests[1].0.starts_with("post /api/v1/models/load "));
        assert_eq!(
            requests[1].1,
            json!({ "model": "m", "context_length": CONTEXT })
        );
        // What the user loaded stays.
        let (result, requests, context) = prepare(vec![model(loaded(12_288))]);
        assert_eq!(result, Ok(()));
        assert_eq!(requests.len(), 1);
        assert_eq!(context, Some(12_288));
        let problem = prepare(vec![model(loaded(4_096))]).0.unwrap_err();
        assert!(problem.contains("only 4096 tokens"), "{problem}");
        // Ejecting it would not help.
        let small = json!({ "key": "m", "max_context_length": 4_096, "loaded_instances": [] });
        let small = json!({ "models": [small] }).to_string();
        let (result, requests, _) = prepare(vec![(200, small)]);
        assert!(result.unwrap_err().contains("at most 4096 tokens"));
        assert_eq!(requests.len(), 1, "it is not loaded");
        // Older versions do not know the list.
        assert_eq!(prepare(vec![(404, "{}".into())]).0, Ok(()));

        let long = "Engine protocol predict request returned 400: request (5000 tokens) exceeds the available context size (4096 tokens)";
        let long = stream(&[json!({ "error": { "message": long } })]);
        let problem = reply(Provider::LmStudio, &long).unwrap_err();
        assert!(problem.starts_with("The chat is too long"), "{problem}");
    }

    #[test]
    fn lm_studio_keeps_the_latest_question_and_its_tool_exchange() {
        let mut connection = client(Provider::LmStudio, "http://127.0.0.1:1234/v1".into(), None);
        connection.context = Some(12_288);
        let old = "previous answer ".repeat(2_000);
        let newest =
            json!({ "role": "user", "content": "What changed since the previous measurement?" });
        let call = json!({ "role": "assistant", "tool_calls": [{"id":"t","type":"function",
            "function":{"name":"get_previous_measurement","arguments":"{}"}}] });
        let result = json!({ "role": "tool", "tool_call_id": "t", "content": "The measured change was 4%." });
        let frame = Frame {
            system: "Use the current question.",
            tools: &[],
        };
        let request = connection.request_body(
            &frame,
            &[
                json!({ "role": "user", "content": "Previous question" }),
                json!({ "role": "assistant", "content": old }),
                newest.clone(),
                call.clone(),
                result.clone(),
            ],
            true,
        );
        assert_eq!(request["max_tokens"], LOCAL_OUTPUT);
        assert_eq!(
            request["messages"].as_array().unwrap()[1..],
            [newest.clone(), call.clone(), result.clone()]
        );
        // Checking an answer needs what it is about, even if all of it is too long.
        let long = json!({ "role": "assistant", "content": "answer ".repeat(5_000) });
        let check = json!({ "role": "user", "content": "[Check: these numbers…]" });
        let turn = [newest, call, result, long, check];
        let request = connection.request_body(&frame, &turn, true);
        assert_eq!(request["messages"].as_array().unwrap()[1..], turn);
    }

    #[test]
    fn models_in_the_cloud_of_ollama_are_refused() {
        let prepare = |model: &str, answers| {
            let (address, serving) = serve(answers);
            let mut client = client(Provider::Ollama, address, None);
            client.model = model.into();
            (client.prepare(), serving.join().unwrap())
        };
        for name in ["gemma4:cloud", "gpt-oss:120b-cloud"] {
            let (result, _) = prepare(name, Vec::new());
            assert!(result.unwrap_err().contains("leave this computer"));
        }
        let remote = json!({ "remote_host": "https://ollama.com:443" }).to_string();
        let (result, requests) = prepare("copied", vec![(200, remote)]);
        assert!(result.is_err());
        assert!(requests[0].0.starts_with("post /api/show "));
        assert_eq!(requests[0].1, json!({ "model": "copied" }));
        assert_eq!(prepare("m", vec![(200, "{}".into())]).0, Ok(()));
        // Asking then tells what is wrong.
        assert_eq!(prepare("m", vec![(404, "{}".into())]).0, Ok(()));
    }

    #[test]
    fn ollama_reads_a_long_chat_and_never_cuts_it_silently() {
        let lines = |events: &[Value]| events.iter().map(|event| format!("{event}\n")).collect();
        let call = |name: &str, arguments: Value| json!({ "function": { "index": 0, "name": name, "arguments": arguments } });
        let calls = [
            call("look", json!({ "limit": 3 })),
            call("look_back", json!({})),
        ];
        let reads: String = lines(&[
            json!({ "message": { "content": "", "thinking": "Hm" }, "done": false }),
            json!({ "message": { "content": "One moment" }, "done": false }),
            json!({ "message": { "content": "", "tool_calls": calls }, "done": false }),
            json!({ "message": { "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 4, "eval_count": 2 }),
        ]);
        let says: String = lines(&[
            json!({ "message": { "content": "Hi" }, "done": true, "done_reason": "stop" }),
        ]);
        let long = r#"{"error":"request (3016 tokens) exceeds the available context size (2048 tokens), try increasing it"}"#;
        let (address, serving) = serve(vec![(200, reads), (200, says), (400, long.into())]);
        let mut client = client(Provider::Ollama, address, None);
        let tools = [Tool {
            name: "look".into(),
            description: "Looks.".into(),
            schema: json!({ "type": "object" }),
        }];
        let frame = Frame {
            system: "Be brief.",
            tools: &tools,
        };
        let mut messages = vec![json!({ "role": "user", "content": "Hello" })];
        let stop = AtomicBool::new(false);
        let mut ask = |messages: &[Value], may_call| {
            client.ask(&frame, messages, may_call, &stop, &mut |_| {})
        };
        let reply = ask(&messages, true).unwrap();
        assert_eq!(reply.end, End::Calls);
        let tokens = Tokens {
            input: 4,
            output: 2,
        };
        assert_eq!(reply.tokens, Some(tokens));
        assert_eq!(reply.message["content"], "One moment");
        assert_eq!(reply.calls.len(), 2);
        assert_eq!(reply.calls[0].arguments, Some(json!({ "limit": 3 })));
        let done = reply
            .calls
            .iter()
            .map(|call| (call.id.clone(), Ok("7".into())));
        let done: Vec<_> = done.collect();
        messages.push(reply.message);
        messages.extend(results(Provider::Ollama, &done));
        assert_eq!(ask(&messages, false).unwrap().message["content"], "Hi");
        let problem = ask(&messages, true).unwrap_err().message;
        assert!(problem.starts_with("The chat is too long"), "{problem}");
        let requests = serving.join().unwrap();
        assert!(requests[0].0.starts_with("post /api/chat "));
        let (first, second) = (&requests[0].1, &requests[1].1);
        assert_eq!(first["options"]["num_ctx"], CONTEXT);
        assert_eq!(
            (&first["truncate"], &first["shift"]),
            (&json!(false), &json!(false))
        );
        assert!(first.get("tools").is_some() && second.get("tools").is_none());
        let sent = &second["messages"];
        assert_eq!(
            sent[2]["tool_calls"][0]["function"]["arguments"],
            json!({ "limit": 3 })
        );
        assert_eq!(
            (&sent[3]["tool_name"], &sent[4]["tool_name"]),
            (&json!("look"), &json!("look_back"))
        );
    }

    #[test]
    fn local_addresses_stay_on_this_computer() {
        let checked = |address: &str| Provider::Ollama.checked(address);
        assert_eq!(
            checked(" http://localhost:99/ ").unwrap(),
            "http://127.0.0.1:99/v1"
        );
        assert_eq!(
            checked("http://[::1]:99/v1/").unwrap(),
            "http://[::1]:99/v1"
        );
        for address in [
            "",
            "https://127.0.0.1:99",
            "http://127.0.0.1",
            "http://127.0.0.1:0",
            "http://example.com:99/v1",
            "http://127.0.0.1:99@example.com:80/v1",
            "http://127.0.0.1:99/v1/../x",
            "http://localhost.example.com:99",
        ] {
            assert!(checked(address).is_err(), "{address}");
        }
        for provider in Provider::ALL {
            assert_eq!(
                provider.checked(provider.address()).unwrap(),
                provider.address()
            );
        }
    }

    #[test]
    fn a_local_server_can_refuse_usage_and_tools() {
        let refusal = |why| (400, format!(r#"{{"error":{{"message":"{why}"}}}}"#));
        let answer =
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\n";
        let (address, serving) = serve(vec![
            refusal("no"),
            refusal("x does not support tools"),
            (200, answer.into()),
            refusal("the context is too small"),
        ]);
        let mut client = client(Provider::LlamaCpp, address, None);
        let tools = [Tool {
            name: "look".into(),
            description: "Looks.".into(),
            schema: json!({ "type": "object" }),
        }];
        let frame = Frame {
            system: "Be brief.",
            tools: &tools,
        };
        let messages = [json!({ "role": "user", "content": "Hello" })];
        let stop = AtomicBool::new(false);
        let reply = client
            .ask(&frame, &messages, true, &stop, &mut |_| {})
            .unwrap();
        assert_eq!(reply.message["content"], "Hi");
        assert!(client.without_tools);
        client.without_tools = false;
        let problem = client.ask(&frame, &messages, true, &stop, &mut |_| {});
        assert!(problem.is_err_and(|problem| problem.message.contains("too small")));
        assert!(!client.without_tools, "the model may have tools");
        let requests = serving.join().unwrap();
        let has = |index: usize, field: &str| requests[index].1.get(field).is_some();
        assert!(has(0, "stream_options") && has(0, "tools"));
        assert!(!has(1, "stream_options") && has(1, "tools"));
        assert!(!has(2, "stream_options") && !has(2, "tools"));
    }

    #[test]
    fn a_refused_key_is_explained_without_showing_it() {
        let (address, serving) = serve(vec![(401, r#"{"error":{"message":"invalid"}}"#.into())]);
        let client = client(Provider::Claude, address, Some("secret"));
        let problem = client.models().unwrap_err();
        assert!(
            problem.contains("API key") && !problem.contains("secret"),
            "{problem}"
        );
        let (head, _) = &serving.join().unwrap()[0];
        assert!(head.contains("x-api-key: secret") && head.contains("anthropic-version"));
    }
}
