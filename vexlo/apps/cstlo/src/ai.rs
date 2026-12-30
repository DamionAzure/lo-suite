//! Talking to an AI with your own key: Claude, or anything that speaks the OpenAI chat format (OpenAI,
//! OpenRouter, a local Ollama...). Off unless you turn it on.
//!
//! What is sent: what you type to the pet that it does not know as a trick or a command, the last few lines of that
//! chat, the pet's name, and the names (not the command lines) of what is in `commands.txt`. Nothing else: no files,
//! window titles or keys typed elsewhere. The chat is kept in memory only.
//!
//! The request is made by the system's `curl` (part of Windows 10 and later, macOS and most Linux), with the key
//! passed on its standard input so it never shows in a list of processes.
use cstlo_prism::model::Json;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

pub const CLAUDE_URL: &str = "https://api.anthropic.com/v1/messages";
pub const OPENAI_URL: &str = "https://api.openai.com/v1";
pub const CLAUDE_MODEL: &str = "claude-haiku-5-5";
/// Turns of chat remembered (a question and its answer are two).
const REMEMBERED: usize = 8;
/// The longest answer put in the speech bubble.
const SHOWN: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Claude,
    OpenAi,
}

impl Service {
    pub fn parse(s: &str) -> Option<Service> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "anthropic" => Some(Service::Claude),
            "openai" => Some(Service::OpenAi),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Config {
    pub service: Service,
    pub model: String,
    /// Where the request goes (the whole address).
    pub url: String,
    pub key: Option<String>,
}

// written by hand so that the key can never end up in a log
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Config {{ {:?}, {}, {}, key: {} }}", self.service, self.model, self.url, if self.key.is_some() { "set" } else { "none" })
    }
}

/// The host of an http(s) address, or `None` if it is not a plain one.
fn host(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // "http://localhost@elsewhere.example" is elsewhere
    if authority.contains('@') || url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\')) {
        return None;
    }
    let host = if let Some(v6) = authority.strip_prefix('[') { v6.split(']').next()? } else { authority.split(':').next()? };
    (!host.is_empty()).then_some((scheme, host))
}

fn local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

impl Config {
    pub fn file(config_dir: &Path) -> PathBuf {
        config_dir.join("ai.txt")
    }

    /// `text` is `ai.txt` ("" if there is none) and `flag` is `--ai`. `Ok(None)` when AI is not turned on.
    /// `env` looks up an environment variable.
    pub fn read(text: &str, flag: Option<Service>, env: impl Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
        let (mut service, mut model, mut url, mut key, mut key_env) = (None, None, None, None, None);
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (k, v) = line.split_once('=').ok_or("ai.txt: each line is name = value")?;
            let v = v.trim().to_string();
            match k.trim().to_ascii_lowercase().as_str() {
                "service" => service = Some(Service::parse(&v).ok_or("ai.txt: service is claude or openai")?),
                "model" => model = Some(v),
                "url" => url = Some(v),
                "key" => key = Some(v),
                "key-env" => key_env = Some(v),
                other => return Err(format!("ai.txt: unknown setting {other}")),
            }
        }
        let Some(service) = flag.or(service) else { return Ok(None) };
        let official = url.is_none();
        let url = match (service, url) {
            (Service::Claude, None) => CLAUDE_URL.to_string(),
            (Service::Claude, Some(u)) => u,
            (Service::OpenAi, u) => format!("{}/chat/completions", u.as_deref().unwrap_or(OPENAI_URL).trim_end_matches('/').trim_end_matches("/chat/completions")),
        };
        let (scheme, at) = host(&url).ok_or("ai.txt: that url is not a plain web address")?;
        if !(scheme == "https" || scheme == "http" && local(at)) {
            return Err("ai.txt: the url must be https (http only for this computer), or the key would travel in the open".into());
        }
        let model = match (service, model.filter(|m| !m.is_empty())) {
            (_, Some(m)) => m,
            (Service::Claude, None) => CLAUDE_MODEL.to_string(),
            (Service::OpenAi, None) => return Err("ai.txt: say which model to use, as in  model = ...".into()),
        };
        // the usual variable only goes to the company it belongs to: another url needs its key named
        let usual = match service {
            Service::Claude => "ANTHROPIC_API_KEY",
            Service::OpenAi => "OPENAI_API_KEY",
        };
        let key = key.or_else(|| key_env.as_deref().and_then(&env)).or_else(|| if official { env(usual) } else { None }).filter(|k| !k.trim().is_empty()).map(|k| k.trim().to_string());
        if key.as_ref().is_some_and(|k| k.chars().any(|c| !c.is_ascii_graphic() || c == '"' || c == '\\')) {
            return Err("the API key has characters in it that a key never has".into());
        }
        if key.is_none() && !local(at) {
            return Err(if official { format!("AI needs a key: set {usual}, or put  key = ...  in ai.txt") } else { "AI needs a key for that url: put  key = ...  or  key-env = NAME  in ai.txt".to_string() });
        }
        Ok(Some(Config { service, model, url, key }))
    }

    /// Read `ai.txt` in `dir` and the environment.
    pub fn load(dir: Option<&Path>, flag: Option<Service>) -> Result<Option<Config>, String> {
        let text = dir.map(|d| std::fs::read_to_string(Config::file(d)).unwrap_or_default()).unwrap_or_default();
        Config::read(&text, flag, |k| std::env::var(k).ok())
    }
}

/// `s` as a quoted JSON string.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub from_pet: bool,
    pub text: String,
}

pub fn system_prompt(name: &str, commands: &[String], can_open: bool) -> String {
    let mut s = format!("You are {name}, a small friendly pet living on the person's desktop. Answer in plain text, one or two short sentences, at most 140 characters. No markdown, no emoji.");
    if commands.is_empty() && !can_open {
        s.push_str(" You cannot do anything on their computer; if asked, say so.");
        return s;
    }
    s.push_str(" If, and only if, the person asks you to do something on their computer that one of these does, add one last line that is exactly `RUN: <command>`; they will be asked to confirm before anything happens. You can use:");
    for c in commands {
        s.push_str(&format!("\n- {c}"));
    }
    if can_open {
        s.push_str("\n- open <web address, app name, or full path to a folder or document>");
    }
    s.push_str("\nAnything else you cannot do; say so.");
    s
}

pub fn request_body(cfg: &Config, system: &str, turns: &[Turn]) -> String {
    let message = |role: &str, text: &str| format!("{{\"role\":{},\"content\":{}}}", quoted(role), quoted(text));
    let mut messages: Vec<String> = turns.iter().map(|t| message(if t.from_pet { "assistant" } else { "user" }, &t.text)).collect();
    match cfg.service {
        Service::Claude => format!("{{\"model\":{},\"max_tokens\":1000,\"system\":{},\"messages\":[{}]}}", quoted(&cfg.model), quoted(system), messages.join(",")),
        Service::OpenAi => {
            messages.insert(0, message("system", system));
            // OpenAI's own service wants the newer name for the limit; other servers know the older one
            let limit = if cfg.url.starts_with("https://api.openai.com/") { "max_completion_tokens" } else { "max_tokens" };
            format!("{{\"model\":{},\"{limit}\":1000,\"messages\":[{}]}}", quoted(&cfg.model), messages.join(","))
        }
    }
}

/// The text of a curl config file: everything about the request, so none of it is on the command line.
pub fn curl_config(cfg: &Config, body: &str) -> String {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = format!("url = \"{}\"\n", escape(&cfg.url));
    let mut header = |h: &str| out.push_str(&format!("header = \"{}\"\n", escape(h)));
    header("content-type: application/json");
    // do not ask "may I send?" first
    header("expect:");
    match (cfg.service, &cfg.key) {
        (Service::Claude, key) => {
            header("anthropic-version: 2023-06-01");
            if let Some(k) = key {
                header(&format!("x-api-key: {k}"));
            }
        }
        (Service::OpenAi, Some(k)) => header(&format!("authorization: Bearer {k}")),
        (Service::OpenAi, None) => {}
    }
    out.push_str(&format!("data-raw = \"{}\"\n", escape(body)));
    if host(&cfg.url).is_some_and(|(_, h)| local(h)) {
        // a server on this computer is never reached through a proxy
        out.push_str("noproxy = \"*\"\n");
    }
    out.push_str("write-out = \"\\n%{http_code}\"\nsilent\nshow-error\nconnect-timeout = 10\nmax-time = 45\n");
    out
}

/// The answer in a reply with this HTTP status.
pub fn read_reply(service: Service, status: u16, body: &str) -> Result<String, String> {
    let json = Json::parse(body.trim()).ok();
    if status != 200 {
        let why = json.as_ref().and_then(|j| j.get("error")).and_then(|e| e.get("message")).and_then(Json::str).unwrap_or("no reason given");
        return Err(format!("the AI service said {status}: {why}"));
    }
    let json = json.ok_or("the AI's answer could not be read")?;
    let text = match service {
        Service::Claude => json.get("content").map(Json::arr).unwrap_or_default().iter().filter(|b| b.get("type").and_then(Json::str) == Some("text")).filter_map(|b| b.get("text").and_then(Json::str)).collect::<Vec<_>>().join(""),
        Service::OpenAi => json.get("choices").and_then(|c| c.at(0)).and_then(|c| c.get("message")).and_then(|m| m.get("content")).and_then(Json::str).unwrap_or("").to_string(),
    };
    if text.trim().is_empty() { Err("the AI sent nothing back".into()) } else { Ok(text) }
}

/// Split an answer into what to say and the command it suggests, if any.
pub fn split_run(reply: &str) -> (String, Option<String>) {
    let mut said = vec![];
    let mut run = None;
    for line in reply.lines() {
        let bare = line.trim().trim_matches('`').trim();
        match bare.get(..4) {
            Some(p) if p.eq_ignore_ascii_case("run:") => {
                let what = bare[4..].trim().trim_matches('`').trim();
                run = (!what.is_empty()).then(|| what.to_string());
            }
            _ => said.push(line.trim()),
        }
    }
    let said: String = said.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    let said = said.chars().filter(|c| !c.is_control()).collect::<String>();
    let said = if said.chars().count() > SHOWN { format!("{}...", said.chars().take(SHOWN - 3).collect::<String>()) } else { said };
    (said, run)
}

fn call(cfg: &Config, body: &str) -> Result<String, String> {
    // -q must come first: it stops a ~/.curlrc from changing the request
    let mut command = Command::new("curl");
    command.arg("-q").arg("-K").arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| format!("curl is needed for AI and would not start: {e}"))?;
    child.stdin.take().ok_or("no input to curl")?.write_all(curl_config(cfg, body).as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("could not reach the AI service: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').ok_or("no answer from the AI service")?;
    read_reply(cfg.service, status.trim().parse().unwrap_or(0), body)
}

/// A chat with the AI, one question at a time.
pub struct Ai {
    pub cfg: Config,
    turns: Vec<Turn>,
    waiting: Option<Receiver<Result<String, String>>>,
}

impl Ai {
    pub fn new(cfg: Config) -> Ai {
        Ai { cfg, turns: vec![], waiting: None }
    }

    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Send what was typed. False if it is still waiting for the last answer.
    pub fn ask(&mut self, system: &str, text: &str) -> bool {
        if self.busy() {
            return false;
        }
        self.turns.push(Turn { from_pet: false, text: text.to_string() });
        let body = request_body(&self.cfg, system, &self.turns);
        let cfg = self.cfg.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(call(&cfg, &body));
        });
        self.waiting = Some(rx);
        true
    }

    /// The answer, once it has arrived.
    pub fn poll(&mut self) -> Option<Result<String, String>> {
        let got = match self.waiting.as_ref()?.try_recv() {
            Ok(got) => got,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("the request was lost".into()),
        };
        self.waiting = None;
        match &got {
            Ok(text) => self.turns.push(Turn { from_pet: true, text: text.clone() }),
            // the question that got no answer is not kept: two in a row would be refused
            Err(_) => {
                self.turns.pop();
            }
        }
        while self.turns.len() > REMEMBERED {
            self.turns.drain(..2);
        }
        Some(got)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }
    fn env(k: &str) -> Option<String> {
        match k {
            "ANTHROPIC_API_KEY" => Some("sk-ant-test".into()),
            "OPENAI_API_KEY" => Some("sk-open-test".into()),
            "ROUTER_KEY" => Some("sk-router".into()),
            _ => None,
        }
    }

    #[test]
    fn it_is_off_until_asked_for_even_with_a_key_in_the_environment() {
        assert_eq!(Config::read("", None, env), Ok(None));
        let c = Config::read("", Some(Service::Claude), env).unwrap().unwrap();
        assert_eq!((c.url.as_str(), c.model.as_str(), c.key.as_deref()), (CLAUDE_URL, CLAUDE_MODEL, Some("sk-ant-test")));
        let c = Config::read("# mine\nservice = openai\nmodel = some-model\nkey = sk-in-file", None, env).unwrap().unwrap();
        assert_eq!((c.url.as_str(), c.key.as_deref()), ("https://api.openai.com/v1/chat/completions", Some("sk-in-file")));
        assert!(!format!("{c:?}").contains("sk-in-file"));
    }

    #[test]
    fn a_key_is_never_sent_where_it_does_not_belong() {
        // another server does not get the OpenAI variable
        assert!(Config::read("service=openai\nmodel=m\nurl=https://router.example/v1", None, env).is_err());
        let c = Config::read("service=openai\nmodel=m\nurl=https://router.example/v1\nkey-env=ROUTER_KEY", None, env).unwrap().unwrap();
        assert_eq!(c.key.as_deref(), Some("sk-router"));
        // a local server needs no key, and gets none
        let c = Config::read("service=openai\nmodel=m\nurl=http://localhost:11434/v1/", None, env).unwrap().unwrap();
        assert_eq!((c.url.as_str(), c.key), ("http://localhost:11434/v1/chat/completions", None));
        for url in ["http://router.example/v1", "http://localhost@evil.example/v1", "http://localhost.evil.example", "ftp://localhost", "https://a b", "nonsense"] {
            assert!(Config::read(&format!("service=openai\nmodel=m\nkey=k\nurl={url}"), None, none).is_err(), "{url}");
        }
        assert!(Config::read("", Some(Service::Claude), none).is_err(), "no key");
        assert!(Config::read("key = a\"b", Some(Service::Claude), none).is_err());
        assert!(Config::read("service = openai", None, env).is_err(), "no model");
    }

    #[test]
    fn requests_are_valid_json_and_the_key_stays_off_the_command_line() {
        let turns = [Turn { from_pet: false, text: "say \"hi\"\nthen \\ tab\t and \u{1}".into() }, Turn { from_pet: true, text: "hi".into() }];
        for service in [Service::Claude, Service::OpenAi] {
            let cfg = Config::read("model = m\nkey = sk-secret", Some(service), none).unwrap().unwrap();
            let body = request_body(&cfg, "be a pet", &turns);
            let json = Json::parse(&body).unwrap();
            let messages = json.get("messages").unwrap().arr();
            let first_user = &messages[if service == Service::OpenAi { 1 } else { 0 }];
            assert_eq!(first_user.get("content").and_then(Json::str), Some(turns[0].text.as_str()));
            assert!(!body.contains('\n') && !body.contains("sk-secret"));
            let config = curl_config(&cfg, &body);
            assert!(config.contains("sk-secret"));
        }
    }

    #[test]
    fn replies_and_errors_are_read() {
        let claude = r#"{"content":[{"type":"thinking","thinking":"hm"},{"type":"text","text":"Hi!\nRUN: build"}]}"#;
        assert_eq!(read_reply(Service::Claude, 200, claude), Ok("Hi!\nRUN: build".into()));
        let open = r#"{"choices":[{"message":{"role":"assistant","content":"Hello"}}]}"#;
        assert_eq!(read_reply(Service::OpenAi, 200, open), Ok("Hello".into()));
        let bad = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert_eq!(read_reply(Service::Claude, 401, bad), Err("the AI service said 401: invalid x-api-key".into()));
        assert!(read_reply(Service::Claude, 200, "not json").is_err());
        assert!(read_reply(Service::OpenAi, 200, "{}").is_err());
    }

    /// A one-request stand-in for the service: returns what it was sent.
    fn serve(status: &str, reply: &str) -> (String, thread::JoinHandle<String>) {
        use std::io::{BufRead, BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let answer = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
        let got = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0usize);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            head + "\n" + &String::from_utf8(body).unwrap()
        });
        (url, got)
    }

    fn wait(ai: &mut Ai) -> Result<String, String> {
        for _ in 0..600 {
            if let Some(got) = ai.poll() {
                return got;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("no answer");
    }

    /// The whole trip through the real curl, against a server on this computer.
    #[test]
    fn a_question_goes_through_curl_and_the_answer_comes_back() {
        let awkward = "quotes \" backslash \\ percent %{http_code} and\nnewline @file é";
        for service in [Service::Claude, Service::OpenAi] {
            let reply = match service {
                Service::Claude => r#"{"content":[{"type":"text","text":"Hi back!"}]}"#,
                Service::OpenAi => r#"{"choices":[{"message":{"content":"Hi back!"}}]}"#,
            };
            let (url, got) = serve("200 OK", reply);
            let cfg = Config::read(&format!("url={url}\nkey=sk-test-123\nmodel=m"), Some(service), none).unwrap().unwrap();
            let mut ai = Ai::new(cfg);
            assert!(ai.ask("be a pet", awkward));
            assert!(!ai.ask("be a pet", "again"), "one at a time");
            assert_eq!(wait(&mut ai), Ok("Hi back!".into()));
            let sent = got.join().unwrap();
            let (head, body) = sent.split_once("\n\n").unwrap();
            let head = head.to_ascii_lowercase();
            match service {
                Service::Claude => assert!(head.contains("x-api-key: sk-test-123") && head.contains("anthropic-version: 2023-06-01"), "{head}"),
                Service::OpenAi => assert!(head.starts_with("post /chat/completions ") && head.contains("authorization: bearer sk-test-123"), "{head}"),
            }
            let messages = Json::parse(body).unwrap().get("messages").unwrap().arr().to_vec();
            assert_eq!(messages.last().unwrap().get("content").and_then(Json::str), Some(awkward));
        }
    }

    #[test]
    fn a_refusal_from_the_service_is_passed_on_and_not_remembered() {
        let (url, got) = serve("429 Too Many Requests", r#"{"error":{"message":"slow down"}}"#);
        let cfg = Config::read(&format!("url={url}\nkey=k"), Some(Service::Claude), none).unwrap().unwrap();
        let mut ai = Ai::new(cfg);
        ai.ask("s", "hello");
        assert_eq!(wait(&mut ai), Err("the AI service said 429: slow down".into()));
        assert!(ai.turns.is_empty());
        got.join().unwrap();
    }

    #[test]
    fn a_suggested_command_is_taken_out_of_what_is_said() {
        assert_eq!(split_run("Sure thing.\nRUN: build it"), ("Sure thing.".into(), Some("build it".into())));
        assert_eq!(split_run("`run: open gobkit.com`"), (String::new(), Some("open gobkit.com".into())));
        assert_eq!(split_run("I can run: nothing for you"), ("I can run: nothing for you".into(), None));
        assert_eq!(split_run(&"long ".repeat(80)).0.chars().count(), SHOWN);
    }
}
