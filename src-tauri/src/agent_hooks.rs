use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener as StdTcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const AGENT_STATUS_EVENT_NAME: &str = "agent-status";
const HOOK_SCRIPT_FILENAME: &str = "orca-hook.sh";
const MAX_HTTP_BYTES: usize = 81_920;
const MAX_BODY_BYTES: usize = 65_536;
const MAX_MESSAGE_CHARS: usize = 120;
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

const HOOK_SCRIPT_CONTENT: &str = r#"#!/bin/sh
# Orca Lite agent status hook (auto-managed)
PATH="${PATH:-/usr/bin:/bin}:/usr/bin"
AGENT=""
EVENT=""
STATE=""
JSON_OUT=""
PAYLOAD_ARG=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --agent)
      if [ "$#" -ge 2 ]; then AGENT="$2"; shift 2; else shift 1; fi
      ;;
    --event)
      if [ "$#" -ge 2 ]; then EVENT="$2"; shift 2; else shift 1; fi
      ;;
    --state)
      if [ "$#" -ge 2 ]; then STATE="$2"; shift 2; else shift 1; fi
      ;;
    --json)
      JSON_OUT='{}'
      shift 1
      ;;
    --json-stop)
      JSON_OUT='{"decision":""}'
      shift 1
      ;;
    *)
      PAYLOAD_ARG="$1"
      shift 1
      ;;
  esac
done

if [ -z "$ORCA_LITE_HOOK_URL" ] || [ -z "$ORCA_LITE_HOOK_TOKEN" ] || [ -z "$ORCA_LITE_TAB_ID" ]; then
  [ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
  exit 0
fi

# Grok also runs the hooks in ~/.claude/settings.json; only its own entries report a Grok session.
if [ -n "${GROK_HOOK_EVENT-}" ] && [ "$AGENT" != "grok" ]; then
  [ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
  exit 0
fi

post_hook() {
  curl -sS --noproxy '*' --max-time 1 -X POST \
    -H "Expect:" \
    -H "Content-Type: application/json" \
    -H "X-Orca-Token: $ORCA_LITE_HOOK_TOKEN" \
    -H "X-Orca-Tab-Id: $ORCA_LITE_TAB_ID" \
    -H "X-Orca-Pty-Id: ${ORCA_LITE_PTY_ID-}" \
    -H "X-Orca-Agent: $AGENT" \
    -H "X-Orca-Event: $EVENT" \
    -H "X-Orca-State: $STATE" \
    "$@" \
    "$ORCA_LITE_HOOK_URL" >/dev/null 2>&1 || true
}

if [ -n "$PAYLOAD_ARG" ]; then
  post_hook --data-raw "$PAYLOAD_ARG"
elif [ ! -t 0 ]; then
  post_hook --data-binary @-
else
  post_hook --data-raw '{}'
fi

[ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
exit 0
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus {
    Idle,
    Working,
    Waiting,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatusReason {
    Permission,
    Question,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusEvent {
    pub tab_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pty_id: Option<String>,
    pub status: AgentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentStatusReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentIntegrationInfo {
    pub id: String,
    pub name: String,
    pub config_path: String,
    pub installed: bool,
    pub detected: bool,
}

pub struct AgentHookServer {
    url: String,
    token: Arc<str>,
    script_path: PathBuf,
    home_dir: Option<PathBuf>,
    config_lock: Arc<Mutex<()>>,
}

impl AgentHookServer {
    pub fn start(app: &AppHandle) -> Result<Self, String> {
        let script_path = app
            .path()
            .app_data_dir()
            .map(|dir| dir.join("hooks").join(HOOK_SCRIPT_FILENAME))
            .map_err(|e| format!("Failed to resolve app data dir: {e}"))?;
        let home_dir = app.path().home_dir().ok();
        let config_lock = Arc::new(Mutex::new(()));

        let std_listener = StdTcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind agent hook listener: {e}"))?;
        let port = std_listener
            .local_addr()
            .map_err(|e| format!("Failed to read hook listener addr: {e}"))?
            .port();
        std_listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to configure non-blocking listener: {e}"))?;

        let token: Arc<str> = generate_token().into();
        let url = format!("http://127.0.0.1:{port}/hook");

        let app_handle = app.clone();
        let expected_token = Arc::clone(&token);
        tauri::async_runtime::spawn(async move {
            let Ok(listener) = TcpListener::from_std(std_listener) else {
                return;
            };
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let app_ref = app_handle.clone();
                        let token_ref = Arc::clone(&expected_token);
                        tauri::async_runtime::spawn(async move {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(2),
                                handle_connection(stream, &token_ref, &app_ref),
                            )
                            .await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        });

        #[cfg(unix)]
        {
            let sync_script_path = script_path.clone();
            let sync_home = home_dir.clone();
            let sync_lock = Arc::clone(&config_lock);
            tauri::async_runtime::spawn_blocking(move || {
                let _guard = sync_lock.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = ensure_hook_script(&sync_script_path);
                let Some(home) = sync_home else {
                    return;
                };
                sync_installed_hooks(&home, &sync_script_path);
            });
        }

        Ok(Self {
            url,
            token,
            script_path,
            home_dir,
            config_lock,
        })
    }

    /// Fallback used when `start` fails: terminals keep working without agent status.
    /// The URL and token stay empty, so spawned terminals get no hook variables and the
    /// hook script exits immediately; installing hooks is refused.
    pub fn disabled(app: &AppHandle) -> Self {
        Self {
            url: String::new(),
            token: Arc::from(""),
            script_path: PathBuf::new(),
            home_dir: app.path().home_dir().ok(),
            config_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn is_enabled(&self) -> bool {
        !self.url.is_empty()
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn script_path(&self) -> &Path {
        &self.script_path
    }

    fn require_home_dir(&self) -> Result<PathBuf, String> {
        self.home_dir
            .clone()
            .ok_or_else(|| "User home directory not found".to_string())
    }
}

/// Rewrites Orca Lite hook entries to the current event list in every config that
/// already has them. Configs without them (including new profiles) are never touched:
/// installing is always an explicit user action in the hooks modal.
#[cfg(any(unix, test))]
fn sync_installed_hooks(home: &Path, script_path: &Path) {
    for target in integration_targets(home) {
        let Ok(raw) = fs::read_to_string(&target.config_path) else {
            continue;
        };
        if !raw.contains(HOOK_SCRIPT_FILENAME) {
            continue;
        }
        // Invalid JSON is left untouched rather than overwritten.
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if !config_has_orca_hooks(&val, target.spec.format) {
            continue;
        }
        if let Ok(updated) = merge_install_hooks_value(val, script_path, target.spec) {
            let _ = write_config_if_changed(&target.config_path, Some(&raw), &updated);
        }
    }
}

/// Writes `updated` only when its JSON content differs from `raw`, so whitespace or
/// formatting differences alone never rewrite the user's config file.
fn write_config_if_changed(path: &Path, raw: Option<&str>, updated: &str) -> Result<(), String> {
    let unchanged = raw
        .and_then(|r| serde_json::from_str::<Value>(r).ok())
        .zip(serde_json::from_str::<Value>(updated).ok())
        .is_some_and(|(before, after)| before == after);
    if unchanged {
        return Ok(());
    }
    write_file_atomic(path, updated, false)
}

fn write_file_atomic(path: &Path, content: &str, executable: bool) -> Result<(), String> {
    // Write through symlinks (e.g. a settings file linked into a dotfiles repo) so the
    // rename replaces the real file instead of the link itself.
    let resolved = fs::canonicalize(path).ok();
    let path = resolved.as_deref().unwrap_or(path);
    let existing_permissions = fs::metadata(path).ok().map(|m| m.permissions());

    let parent = path
        .parent()
        .ok_or_else(|| "Invalid file path".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;

    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    fs::write(&tmp_path, content)
        .map_err(|e| format!("Failed to write temporary file: {e}"))?;

    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to set script permissions: {e}"));
        }
    }
    #[cfg(not(unix))]
    let _ = executable;

    // Keep the original file's permissions (e.g. 0600) instead of the umask default.
    if !executable {
        if let Some(permissions) = existing_permissions {
            if let Err(e) = fs::set_permissions(&tmp_path, permissions) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to preserve file permissions: {e}"));
            }
        }
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed to save '{}': {e}", path.display()));
    }

    Ok(())
}

#[cfg(unix)]
fn ensure_hook_script(path: &Path) -> Result<(), String> {
    let needs_write = match fs::read_to_string(path) {
        Ok(existing) => existing != HOOK_SCRIPT_CONTENT,
        Err(_) => true,
    };

    if needs_write {
        write_file_atomic(path, HOOK_SCRIPT_CONTENT, true)?;
    } else {
        use std::os::unix::fs::PermissionsExt;
        let current_mode = fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0);
        if current_mode != 0o755 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Failed to chmod hook script: {e}"))?;
        }
    }

    Ok(())
}

fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    let filled_from_urandom = {
        #[cfg(unix)]
        {
            use std::io::Read;
            fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut bytes))
                .is_ok()
        }
        #[cfg(not(unix))]
        {
            false
        }
    };

    if !filled_from_urandom {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let s1 = RandomState::new();
        let s2 = RandomState::new();
        let a = s1.build_hasher().finish().to_le_bytes();
        let b = s2.build_hasher().finish().to_le_bytes();
        bytes[..8].copy_from_slice(&a);
        bytes[8..].copy_from_slice(&b);
    }

    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_http_headers(raw: &[u8]) -> Option<(String, String, HashMap<String, String>)> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some((method, path, headers))
}

async fn read_http_request(stream: &mut TcpStream) -> Option<ParsedHttpRequest> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];
    let header_end;

    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        let remaining = MAX_HTTP_BYTES.saturating_sub(buf.len());
        if remaining == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n.min(remaining)]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() >= MAX_HTTP_BYTES {
            return None;
        }
    }

    let (method, path, headers) = parse_http_headers(&buf[..header_end])?;
    if headers
        .get("expect")
        .is_some_and(|v| v.to_ascii_lowercase().contains("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
    }

    let body_start = header_end + 4;
    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_BODY_BYTES);

    let initial = &buf[body_start..];
    let initial_len = initial.len().min(content_length);
    let mut body = Vec::with_capacity(content_length);
    body.extend_from_slice(&initial[..initial_len]);

    while body.len() < content_length {
        let to_read = (content_length - body.len()).min(tmp.len());
        let n = stream.read(&mut tmp[..to_read]).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }

    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn write_http_response(stream: &mut TcpStream, status_line: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

async fn handle_connection(mut stream: TcpStream, expected_token: &str, app: &AppHandle) {
    let Some(req) = read_http_request(&mut stream).await else {
        write_http_response(&mut stream, "400 Bad Request", "{}").await;
        return;
    };

    if req.method != "POST" || req.path != "/hook" {
        write_http_response(&mut stream, "404 Not Found", "{}").await;
        return;
    }

    let provided_token = req
        .headers
        .get("x-orca-token")
        .map(String::as_str)
        .unwrap_or("");
    if provided_token != expected_token {
        write_http_response(&mut stream, "401 Unauthorized", "{}").await;
        return;
    }

    let tab_id = req
        .headers
        .get("x-orca-tab-id")
        .map(|s| s.trim())
        .unwrap_or("");
    if tab_id.is_empty() {
        write_http_response(&mut stream, "400 Bad Request", "{}").await;
        return;
    }

    let pty_id = req.headers.get("x-orca-pty-id").map(String::as_str);
    let agent_hint = req.headers.get("x-orca-agent").map(String::as_str);
    let event_hint = req.headers.get("x-orca-event").map(String::as_str);
    let state_override = req.headers.get("x-orca-state").map(String::as_str);

    if let Some(event) = parse_hook_event(
        tab_id,
        pty_id,
        agent_hint,
        event_hint,
        state_override,
        &req.body,
    ) {
        let _ = app.emit(AGENT_STATUS_EVENT_NAME, &event);
    }

    write_http_response(&mut stream, "200 OK", "{}").await;
}

/// Deserializes an optional string while silently ignoring non-string JSON values,
/// so malformed or unexpected field types never fail payload parsing.
fn de_opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptStrVisitor;

    impl<'de> serde::de::Visitor<'de> for OptStrVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional string")
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(OptStrVisitor)
}

/// Extracts `toolCall.name` from an optional object without allocating the rest of `toolCall`
/// (e.g. large `args` payloads), silently ignoring non-object values.
fn de_opt_tool_call_name<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct ToolCallNameVisitor;

    impl<'de> serde::de::Visitor<'de> for ToolCallNameVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an optional toolCall object with a name field")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut name = None;
            while let Some(key) = map.next_key::<String>()? {
                if key == "name" {
                    name = map.next_value::<Value>()?.as_str().map(str::to_string);
                } else {
                    let _: serde::de::IgnoredAny = map.next_value()?;
                }
            }
            Ok(name)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(ToolCallNameVisitor)
}

#[derive(Default, Deserialize)]
struct HookPayload {
    #[serde(
        default,
        alias = "hookEventName",
        deserialize_with = "de_opt_string"
    )]
    hook_event_name: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "de_opt_string")]
    kind: Option<String>,
    #[serde(default, alias = "toolName", deserialize_with = "de_opt_string")]
    tool_name: Option<String>,
    #[serde(
        default,
        alias = "toolCall",
        deserialize_with = "de_opt_tool_call_name"
    )]
    tool_call_name: Option<String>,
    #[serde(
        default,
        alias = "notificationType",
        deserialize_with = "de_opt_string"
    )]
    notification_type: Option<String>,
    #[serde(
        default,
        alias = "terminationReason",
        deserialize_with = "de_opt_string"
    )]
    termination_reason: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    error: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    message: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    title: Option<String>,
}

fn truncate_message(input: &str) -> Option<String> {
    let mut out = String::with_capacity(MAX_MESSAGE_CHARS + 3);
    let mut count = 0usize;

    for word in input.split_whitespace() {
        if count > 0 {
            if count >= MAX_MESSAGE_CHARS {
                out.push('…');
                return Some(out);
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= MAX_MESSAGE_CHARS {
                out.push('…');
                return Some(out);
            }
            out.push(ch);
            count += 1;
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn normalize_agent_name(agent_hint: Option<&str>) -> Option<String> {
    let raw = agent_hint?.trim();
    if raw.is_empty() {
        return None;
    }
    for spec in AGENT_SPECS {
        if raw.eq_ignore_ascii_case(spec.id)
            || spec.aliases.iter().any(|alias| raw.eq_ignore_ascii_case(alias))
        {
            return Some(spec.name.to_string());
        }
    }
    Some(raw.to_string())
}

pub fn parse_hook_event(
    tab_id: &str,
    pty_id: Option<&str>,
    agent_hint: Option<&str>,
    event_hint: Option<&str>,
    state_override: Option<&str>,
    body: &[u8],
) -> Option<AgentStatusEvent> {
    let tab_id = tab_id.trim();
    if tab_id.is_empty() {
        return None;
    }

    let pty_id = pty_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let payload: HookPayload = if body.is_empty() {
        HookPayload::default()
    } else {
        serde_json::from_slice(body).unwrap_or_default()
    };

    let agent_name = normalize_agent_name(agent_hint);
    let termination_reason = payload
        .termination_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = payload
        .message
        .as_deref()
        .or(payload.title.as_deref())
        .or_else(|| {
            if termination_reason == Some("ERROR") {
                payload.error.as_deref()
            } else {
                None
            }
        })
        .and_then(truncate_message);

    if let Some(raw_state) = state_override.map(str::trim).filter(|s| !s.is_empty()) {
        let status = match raw_state.to_ascii_lowercase().as_str() {
            "working" => AgentStatus::Working,
            "waiting" => AgentStatus::Waiting,
            "done" => AgentStatus::Done,
            "idle" => AgentStatus::Idle,
            _ => return None,
        };
        return Some(AgentStatusEvent {
            tab_id: tab_id.to_string(),
            pty_id,
            status,
            reason: None,
            agent_name,
            message,
        });
    }

    let event_name = payload
        .hook_event_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| event_hint.map(str::trim).filter(|s| !s.is_empty()))
        .or_else(|| payload.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()))?;

    let tool_name = payload
        .tool_name
        .as_deref()
        .or(payload.tool_call_name.as_deref())
        .unwrap_or("");
    let notification_type = payload.notification_type.as_deref().unwrap_or("");

    let (status, reason) = match event_name {
        "PreToolUse" if matches!(tool_name, "AskUserQuestion" | "ask_question") => {
            (AgentStatus::Waiting, Some(AgentStatusReason::Question))
        }
        "UserPromptSubmit"
        | "PreInvocation"
        | "PostInvocation"
        | "PreToolUse"
        | "PostToolUse"
        | "PostToolUseFailure"
        | "ElicitationResult"
        | "SubagentStart" => (AgentStatus::Working, None),
        "PermissionRequest" => (AgentStatus::Waiting, Some(AgentStatusReason::Permission)),
        "Elicitation" => (AgentStatus::Waiting, Some(AgentStatusReason::Question)),
        "StopFailure" => (AgentStatus::Done, Some(AgentStatusReason::Error)),
        "Notification" => match notification_type {
            // `task_complete` (Grok) arrives alongside `Stop`, which already reports Done.
            "auth_success" | "idle_prompt" | "task_complete" => return None,
            "permission_prompt" => {
                (AgentStatus::Waiting, Some(AgentStatusReason::Permission))
            }
            "elicitation_dialog" => (AgentStatus::Waiting, Some(AgentStatusReason::Question)),
            _ => (AgentStatus::Waiting, None),
        },
        "Stop" => match termination_reason {
            Some("USER_CANCELED") => (AgentStatus::Idle, None),
            Some("ERROR") => (AgentStatus::Done, Some(AgentStatusReason::Error)),
            _ => (AgentStatus::Done, None),
        },
        "agent-turn-complete" => (AgentStatus::Done, None),
        // Grok: a turn interrupted, declined or cut off fires this instead of `Stop`.
        "StopCancelled" => (AgentStatus::Idle, None),
        "SessionEnd" => (AgentStatus::Idle, None),
        _ => return None,
    };

    Some(AgentStatusEvent {
        tab_id: tab_id.to_string(),
        pty_id,
        status,
        reason,
        agent_name,
        message,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookConfigFormat {
    /// Claude Code / Codex CLI:
    /// `{ "hooks": { "<Event>": [ { "matcher"?: "*", "hooks": [ { "type": "command", "command": "..." } ] } ] } }`
    WrappedHooks,
    /// Antigravity (`~/.gemini/config/hooks.json`):
    /// `{ "<group>": { "<FlatEvent>": [ { "type": "command", "command": "...", "timeout": 10 } ],
    ///                 "<ToolEvent>": [ { "matcher": "*", "hooks": [ { "type": "command", "command": "...", "timeout": 10 } ] } ] } }`
    NamedHookGroup { group_key: &'static str },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookStdoutMode {
    None,
    EmptyObject,
    StopAllow,
}

#[derive(Clone, Copy)]
struct HookEventSpec {
    name: &'static str,
    matcher: Option<&'static str>,
    stdout: HookStdoutMode,
}

#[derive(Clone, Copy)]
struct AgentIntegrationSpec {
    id: &'static str,
    aliases: &'static [&'static str],
    name: &'static str,
    detect_dirs_rel: &'static [&'static str],
    file_rel: &'static str,
    /// Home-relative directory name prefix of extra config profiles (e.g. `.claude-work`
    /// used via `CLAUDE_CONFIG_DIR=~/.claude-work`). Each profile gets its own config file.
    profile_dir_prefix: Option<&'static str>,
    /// Files whose presence marks a prefixed directory as a real profile of this agent.
    profile_markers: &'static [&'static str],
    events: &'static [HookEventSpec],
    format: HookConfigFormat,
}

const AGENT_SPECS: &[AgentIntegrationSpec] = &[
    AgentIntegrationSpec {
        id: "claude",
        aliases: &["claude-code"],
        name: "Claude Code",
        detect_dirs_rel: &[".claude"],
        file_rel: ".claude/settings.json",
        profile_dir_prefix: Some(".claude-"),
        profile_markers: &["settings.json", ".claude.json"],
        events: &[
            HookEventSpec { name: "UserPromptSubmit", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "PreToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUseFailure", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PermissionRequest", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "Elicitation", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "ElicitationResult", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "Notification", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "Stop", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "StopFailure", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "SessionEnd", matcher: None, stdout: HookStdoutMode::None },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
    AgentIntegrationSpec {
        id: "codex",
        aliases: &["codex-cli"],
        name: "Codex CLI",
        detect_dirs_rel: &[".codex"],
        file_rel: ".codex/hooks.json",
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            HookEventSpec { name: "UserPromptSubmit", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "PreToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PermissionRequest", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "Stop", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "SessionEnd", matcher: None, stdout: HookStdoutMode::None },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
    AgentIntegrationSpec {
        id: "antigravity",
        aliases: &["antigravity-cli", "agy"],
        name: "Antigravity CLI",
        detect_dirs_rel: &[".gemini/antigravity-cli", ".gemini/config"],
        file_rel: ".gemini/config/hooks.json",
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            HookEventSpec { name: "PreInvocation", matcher: None, stdout: HookStdoutMode::EmptyObject },
            HookEventSpec { name: "PostInvocation", matcher: None, stdout: HookStdoutMode::EmptyObject },
            // Leave PreToolUse stdout empty so a status hook can never interfere with permission decisions.
            HookEventSpec { name: "PreToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUse", matcher: Some("*"), stdout: HookStdoutMode::EmptyObject },
            HookEventSpec { name: "Stop", matcher: None, stdout: HookStdoutMode::StopAllow },
        ],
        format: HookConfigFormat::NamedHookGroup {
            group_key: "orca-lite",
        },
    },
    AgentIntegrationSpec {
        id: "grok",
        aliases: &["grok-cli", "grok-build"],
        name: "Grok CLI",
        detect_dirs_rel: &[".grok"],
        // Grok merges every `~/.grok/hooks/*.json`, so Orca Lite owns a file of its own.
        file_rel: ".grok/hooks/orca-lite.json",
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            HookEventSpec { name: "UserPromptSubmit", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "PreToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUse", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "PostToolUseFailure", matcher: Some("*"), stdout: HookStdoutMode::None },
            HookEventSpec { name: "Notification", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "Stop", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "StopFailure", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "StopCancelled", matcher: None, stdout: HookStdoutMode::None },
            HookEventSpec { name: "SessionEnd", matcher: None, stdout: HookStdoutMode::None },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
];

/// One config file where Orca Lite hooks can be installed: an agent's default config
/// or one of its extra profiles (e.g. `~/.claude-work/settings.json`).
struct IntegrationTarget {
    id: String,
    name: String,
    spec: &'static AgentIntegrationSpec,
    detect_paths: Vec<PathBuf>,
    config_path: PathBuf,
}

/// Profile suffixes (`work` for `~/.claude-work`) of every real profile directory of `spec`.
fn discover_profile_suffixes(home: &Path, spec: &AgentIntegrationSpec) -> Vec<String> {
    let Some(prefix) = spec.profile_dir_prefix else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(home) else {
        return Vec::new();
    };

    let mut suffixes: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_name = entry.file_name();
            let suffix = file_name.to_str()?.strip_prefix(prefix)?;
            if suffix.is_empty() {
                return None;
            }
            let dir = entry.path();
            let is_profile = dir.is_dir()
                && spec
                    .profile_markers
                    .iter()
                    .any(|marker| dir.join(marker).is_file());
            is_profile.then(|| suffix.to_string())
        })
        .collect();
    suffixes.sort();
    suffixes
}

/// Every hook target in `home`: each agent's default config, then its extra profiles.
fn integration_targets(home: &Path) -> Vec<IntegrationTarget> {
    let mut targets = Vec::new();
    for spec in AGENT_SPECS {
        targets.push(IntegrationTarget {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            spec,
            detect_paths: spec
                .detect_dirs_rel
                .iter()
                .map(|rel| home.join(rel))
                .collect(),
            config_path: home.join(spec.file_rel),
        });

        let (Some(prefix), Some(config_file)) =
            (spec.profile_dir_prefix, Path::new(spec.file_rel).file_name())
        else {
            continue;
        };
        for suffix in discover_profile_suffixes(home, spec) {
            let dir_name = format!("{prefix}{suffix}");
            let dir_path = home.join(&dir_name);
            targets.push(IntegrationTarget {
                id: format!("{}:{suffix}", spec.id),
                name: format!("{} ({})", spec.name, dir_name.trim_start_matches('.')),
                spec,
                config_path: dir_path.join(config_file),
                detect_paths: vec![dir_path],
            });
        }
    }
    targets
}

fn find_target(home: &Path, target_id: &str) -> Result<IntegrationTarget, String> {
    integration_targets(home)
        .into_iter()
        .find(|t| t.id == target_id)
        .ok_or_else(|| format!("Unknown integration: {target_id}"))
}

fn shell_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let escaped = raw.replace('\'', "'\\''");
    format!("'{escaped}'")
}

fn build_hook_command(
    script_path: &Path,
    spec: &AgentIntegrationSpec,
    event: &HookEventSpec,
) -> String {
    let quoted = shell_quote(script_path);
    match event.stdout {
        HookStdoutMode::None => format!("{quoted} --agent {} --event {}", spec.id, event.name),
        HookStdoutMode::EmptyObject => {
            format!("{quoted} --agent {} --event {} --json", spec.id, event.name)
        }
        HookStdoutMode::StopAllow => format!(
            "{quoted} --agent {} --event {} --json-stop",
            spec.id, event.name
        ),
    }
}

fn inner_hook_is_orca(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|cmd| cmd.contains(HOOK_SCRIPT_FILENAME))
}

fn hook_entry_has_orca(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hooks| hooks.iter().any(inner_hook_is_orca))
}

fn named_group_entry_has_orca(entry: &Value) -> bool {
    inner_hook_is_orca(entry) || hook_entry_has_orca(entry)
}

fn config_has_orca_hooks(root: &Value, format: HookConfigFormat) -> bool {
    match format {
        HookConfigFormat::WrappedHooks => {
            let Some(hooks_obj) = root.get("hooks").and_then(Value::as_object) else {
                return false;
            };
            hooks_obj.values().any(|arr| {
                arr.as_array()
                    .is_some_and(|entries| entries.iter().any(hook_entry_has_orca))
            })
        }
        HookConfigFormat::NamedHookGroup { .. } => {
            let Some(root_obj) = root.as_object() else {
                return false;
            };
            root_obj.values().any(|group| {
                group.as_object().is_some_and(|events| {
                    events.values().any(|arr| {
                        arr.as_array()
                            .is_some_and(|entries| entries.iter().any(named_group_entry_has_orca))
                    })
                })
            })
        }
    }
}

fn strip_orca_hooks(root: &mut Map<String, Value>, format: HookConfigFormat) {
    match format {
        HookConfigFormat::WrappedHooks => {
            let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
                return;
            };

            let keys: Vec<String> = hooks_obj.keys().cloned().collect();
            for key in keys {
                let remove_key =
                    if let Some(arr) = hooks_obj.get_mut(&key).and_then(Value::as_array_mut) {
                        arr.retain_mut(|entry| {
                            let Some(inner_hooks) =
                                entry.get_mut("hooks").and_then(Value::as_array_mut)
                            else {
                                return true;
                            };
                            inner_hooks.retain(|h| !inner_hook_is_orca(h));
                            !inner_hooks.is_empty()
                        });
                        arr.is_empty()
                    } else {
                        false
                    };
                if remove_key {
                    hooks_obj.remove(&key);
                }
            }

            if hooks_obj.is_empty() {
                root.remove("hooks");
            }
        }
        HookConfigFormat::NamedHookGroup { .. } => {
            let group_keys: Vec<String> = root.keys().cloned().collect();
            for group_key in group_keys {
                let remove_group = if let Some(group_obj) =
                    root.get_mut(&group_key).and_then(Value::as_object_mut)
                {
                    let mut removed_any = false;
                    let event_keys: Vec<String> = group_obj.keys().cloned().collect();
                    for event_key in event_keys {
                        let remove_event = if let Some(arr) =
                            group_obj.get_mut(&event_key).and_then(Value::as_array_mut)
                        {
                            arr.retain_mut(|entry| {
                                if let Some(inner_hooks) =
                                    entry.get_mut("hooks").and_then(Value::as_array_mut)
                                {
                                    let before = inner_hooks.len();
                                    inner_hooks.retain(|h| !inner_hook_is_orca(h));
                                    if inner_hooks.len() < before {
                                        removed_any = true;
                                    }
                                    !inner_hooks.is_empty()
                                } else if inner_hook_is_orca(entry) {
                                    removed_any = true;
                                    false
                                } else {
                                    true
                                }
                            });
                            arr.is_empty()
                        } else {
                            false
                        };
                        if remove_event {
                            group_obj.remove(&event_key);
                        }
                    }
                    removed_any && group_obj.values().all(|v| !v.is_array())
                } else {
                    false
                };
                if remove_group {
                    root.remove(&group_key);
                }
            }
        }
    }
}

fn parse_config_root(existing_json: Option<&str>) -> Result<Value, String> {
    match existing_json {
        Some(raw) if !raw.trim().is_empty() => serde_json::from_str::<Value>(raw)
            .map_err(|e| format!("Invalid JSON configuration file: {e}")),
        _ => Ok(Value::Object(Map::new())),
    }
}

fn serialize_config_root(root_val: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(root_val)
        .map(|s| format!("{s}\n"))
        .map_err(|e| format!("Failed to serialize JSON: {e}"))
}

fn merge_install_hooks_value(
    mut root_val: Value,
    script_path: &Path,
    spec: &AgentIntegrationSpec,
) -> Result<String, String> {
    let root_obj = root_val
        .as_object_mut()
        .ok_or_else(|| "Configuration file must be a JSON object".to_string())?;

    strip_orca_hooks(root_obj, spec.format);

    match spec.format {
        HookConfigFormat::WrappedHooks => {
            let hooks_obj = root_obj
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| "The 'hooks' field in config is not a JSON object".to_string())?;

            for event in spec.events {
                let command = build_hook_command(script_path, spec, event);
                let mut new_entry = json!({
                    "hooks": [
                        {
                            "type": "command",
                            "command": command,
                        }
                    ]
                });
                if let Some(matcher) = event.matcher {
                    new_entry["matcher"] = Value::String(matcher.to_string());
                }

                let arr = hooks_obj
                    .entry(event.name.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        format!(
                            "The 'hooks.{}' field in config is not a JSON array",
                            event.name
                        )
                    })?;
                arr.push(new_entry);
            }
        }
        HookConfigFormat::NamedHookGroup { group_key } => {
            let group_obj = root_obj
                .entry(group_key.to_string())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    format!("The '{group_key}' field in config is not a JSON object")
                })?;

            for event in spec.events {
                let command = build_hook_command(script_path, spec, event);
                let handler = json!({
                    "type": "command",
                    "command": command,
                    "timeout": 10,
                });
                let new_entry = if let Some(matcher) = event.matcher {
                    json!({
                        "matcher": matcher,
                        "hooks": [handler],
                    })
                } else {
                    handler
                };

                let arr = group_obj
                    .entry(event.name.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        format!(
                            "The '{group_key}.{}' field in config is not a JSON array",
                            event.name
                        )
                    })?;
                arr.push(new_entry);
            }
        }
    }

    serialize_config_root(&root_val)
}

#[cfg(any(unix, test))]
fn merge_install_hooks(
    existing_json: Option<&str>,
    script_path: &Path,
    spec: &AgentIntegrationSpec,
) -> Result<String, String> {
    let root_val = parse_config_root(existing_json)?;
    merge_install_hooks_value(root_val, script_path, spec)
}

fn merge_uninstall_hooks(
    existing_json: &str,
    format: HookConfigFormat,
) -> Result<String, String> {
    let mut root_val = parse_config_root(Some(existing_json))?;
    let root_obj = root_val
        .as_object_mut()
        .ok_or_else(|| "Configuration file must be a JSON object".to_string())?;

    strip_orca_hooks(root_obj, format);
    serialize_config_root(&root_val)
}

fn inspect_integrations(home: &Path) -> Vec<AgentIntegrationInfo> {
    integration_targets(home)
        .into_iter()
        .map(|target| {
            let installed = fs::read_to_string(&target.config_path)
                .ok()
                .filter(|raw| raw.contains(HOOK_SCRIPT_FILENAME))
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .is_some_and(|val| config_has_orca_hooks(&val, target.spec.format));

            AgentIntegrationInfo {
                detected: target.detect_paths.iter().any(|path| path.is_dir()),
                config_path: target.config_path.to_string_lossy().to_string(),
                id: target.id,
                name: target.name,
                installed,
            }
        })
        .collect()
}

#[tauri::command]
pub async fn get_agent_integrations(
    server: State<'_, AgentHookServer>,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    let home = server.require_home_dir()?;
    tauri::async_runtime::spawn_blocking(move || inspect_integrations(&home))
        .await
        .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
pub async fn install_agent_hook(
    agent_id: String,
    server: State<'_, AgentHookServer>,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    #[cfg(not(unix))]
    {
        let _ = (agent_id, server);
        return Err(
            "Automatic hook installation is not yet supported on this operating system."
                .to_string(),
        );
    }

    #[cfg(unix)]
    {
        if !server.is_enabled() {
            return Err(
                "The agent status server failed to start; please restart Orca Lite.".to_string(),
            );
        }
        let home = server.require_home_dir()?;
        let script_path = server.script_path().to_path_buf();
        let config_lock = Arc::clone(&server.config_lock);

        tauri::async_runtime::spawn_blocking(move || {
            let _guard = config_lock.lock().unwrap_or_else(PoisonError::into_inner);
            let target = find_target(&home, &agent_id)?;
            ensure_hook_script(&script_path)?;
            let config_path = target.config_path;
            let spec = target.spec;

            let existing = match fs::read_to_string(&config_path) {
                Ok(raw) => Some(raw),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(format!("Failed to read config: {e}")),
            };

            let updated = merge_install_hooks(existing.as_deref(), &script_path, spec)?;
            write_config_if_changed(&config_path, existing.as_deref(), &updated)?;

            Ok(inspect_integrations(&home))
        })
        .await
        .map_err(|e| format!("Task failed: {e}"))?
    }
}

#[tauri::command]
pub async fn uninstall_agent_hook(
    agent_id: String,
    server: State<'_, AgentHookServer>,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    let home = server.require_home_dir()?;
    let config_lock = Arc::clone(&server.config_lock);

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = config_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let target = find_target(&home, &agent_id)?;
        let config_path = target.config_path;
        let format = target.spec.format;
        match fs::read_to_string(&config_path) {
            Ok(raw) => {
                let updated = merge_uninstall_hooks(&raw, format)?;
                write_config_if_changed(&config_path, Some(&raw), &updated)?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to read config: {e}")),
        }

        Ok(inspect_integrations(&home))
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_spec(agent_id: &str) -> Option<&'static AgentIntegrationSpec> {
        AGENT_SPECS.iter().find(|s| s.id == agent_id)
    }

    #[test]
    fn parses_claude_lifecycle_events() {
        let ev = parse_hook_event(
            "term_1",
            Some("pty_1"),
            Some("claude"),
            Some("UserPromptSubmit"),
            None,
            br#"{"hook_event_name":"UserPromptSubmit","tool_input":{"huge":[1,2,3]}}"#,
        )
        .expect("should parse working");
        assert_eq!(ev.status, AgentStatus::Working);
        assert_eq!(ev.pty_id.as_deref(), Some("pty_1"));
        assert_eq!(ev.agent_name.as_deref(), Some("Claude Code"));
        assert_eq!(ev.reason, None);
        assert_eq!(ev.message, None);

        let ask = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("PreToolUse"),
            None,
            br#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#,
        )
        .expect("should parse AskUserQuestion as waiting");
        assert_eq!(ask.status, AgentStatus::Waiting);
        assert_eq!(ask.reason, Some(AgentStatusReason::Question));

        let perm = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"Allow Bash?"}"#,
        )
        .expect("should parse permission notification");
        assert_eq!(perm.status, AgentStatus::Waiting);
        assert_eq!(perm.reason, Some(AgentStatusReason::Permission));
        assert_eq!(perm.message.as_deref(), Some("Allow Bash?"));

        let auth = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"auth_success"}"#,
        );
        assert_eq!(auth, None);

        let idle_prompt = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#,
        );
        assert_eq!(idle_prompt, None);

        let stop = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Stop"),
            None,
            br#"{"hook_event_name":"Stop"}"#,
        )
        .expect("should parse stop");
        assert_eq!(stop.status, AgentStatus::Done);
        assert_eq!(stop.reason, None);

        let stop_fail = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("StopFailure"),
            None,
            br#"{"hook_event_name":"StopFailure"}"#,
        )
        .expect("should parse stop failure as done with error reason");
        assert_eq!(stop_fail.status, AgentStatus::Done);
        assert_eq!(stop_fail.reason, Some(AgentStatusReason::Error));

        let end = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("SessionEnd"),
            None,
            br#"{"hook_event_name":"SessionEnd"}"#,
        )
        .expect("should parse session end");
        assert_eq!(end.status, AgentStatus::Idle);
    }

    #[test]
    fn parses_codex_and_generic_events() {
        let codex_legacy = parse_hook_event(
            "term_2",
            None,
            Some("codex"),
            None,
            None,
            br#"{"type":"agent-turn-complete"}"#,
        )
        .expect("should parse codex notify");
        assert_eq!(codex_legacy.status, AgentStatus::Done);
        assert_eq!(codex_legacy.agent_name.as_deref(), Some("Codex CLI"));

        // Explicit event_hint must take precedence over generic payload "type".
        let shadowed = parse_hook_event(
            "term_2",
            None,
            Some("claude"),
            Some("Stop"),
            None,
            br#"{"type":"generic_payload"}"#,
        )
        .expect("event_hint should not be shadowed by payload.type");
        assert_eq!(shadowed.status, AgentStatus::Done);

        let direct = parse_hook_event(
            "term_4",
            None,
            Some("opencode"),
            None,
            Some("waiting"),
            r#"{"message":"Needs confirmation"}"#.as_bytes(),
        )
        .expect("should parse direct state override");
        assert_eq!(direct.status, AgentStatus::Waiting);
        assert_eq!(direct.agent_name.as_deref(), Some("opencode"));
        assert_eq!(direct.message.as_deref(), Some("Needs confirmation"));
    }

    #[test]
    fn merge_install_and_uninstall_preserves_existing_and_colocated_user_hooks() {
        let spec = find_spec("claude").unwrap();
        let script = Path::new("/Users/test/Library/Application Support/orca-lite/hooks/orca-hook.sh");
        let existing = r#"{
  "model": "sonnet",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          { "type": "command", "command": "/usr/local/bin/my-custom-hook.sh" },
          { "type": "command", "command": "'/old/path/orca-hook.sh' --agent claude --event Stop" }
        ]
      }
    ]
  }
}"#;

        let installed = merge_install_hooks(Some(existing), script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert_eq!(val["model"], "sonnet");
        assert!(config_has_orca_hooks(&val, spec.format));
        let stop_entries = val["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop_entries.len(), 2);
        assert_eq!(stop_entries[0]["hooks"].as_array().unwrap().len(), 1);
        assert_eq!(
            stop_entries[0]["hooks"][0]["command"].as_str(),
            Some("/usr/local/bin/my-custom-hook.sh")
        );
        assert!(stop_entries[1]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("'/Users/test/Library/Application Support/orca-lite/hooks/orca-hook.sh'"));

        // Re-installing must be idempotent (no duplicate entries).
        let reinstalled = merge_install_hooks(Some(&installed), script, spec).unwrap();
        let val2: Value = serde_json::from_str(&reinstalled).unwrap();
        assert_eq!(val2["hooks"]["Stop"].as_array().unwrap().len(), 2);

        // Uninstalling must keep user's custom hook and model intact.
        let uninstalled = merge_uninstall_hooks(&reinstalled, spec.format).unwrap();
        let val3: Value = serde_json::from_str(&uninstalled).unwrap();
        assert_eq!(val3["model"], "sonnet");
        assert!(!config_has_orca_hooks(&val3, spec.format));
        assert_eq!(val3["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(val3["hooks"].get("UserPromptSubmit").is_none());

        // Unexpected schema must fail safely rather than clobbering user data.
        assert!(merge_install_hooks(Some(r#"{"hooks":"invalid"}"#), script, spec).is_err());
        assert!(merge_install_hooks(Some(r#"{"hooks":{"Stop":{}}}"#), script, spec).is_err());
    }

    #[test]
    fn parses_grok_lifecycle_events() {
        let parse = |event: &str, body: &[u8]| {
            parse_hook_event("term_g", Some("pty_g"), Some("grok"), Some(event), None, body)
        };

        let working = parse(
            "PreToolUse",
            br#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","tool_name":"run_terminal_command"}"#,
        )
        .expect("tool use is working");
        assert_eq!(working.status, AgentStatus::Working);
        assert_eq!(working.agent_name.as_deref(), Some("Grok CLI"));

        let done = parse("Stop", br#"{"hook_event_name":"Stop","reason":"end_turn"}"#)
            .expect("stop is done");
        assert_eq!(done.status, AgentStatus::Done);

        let cancelled = parse(
            "StopCancelled",
            br#"{"hook_event_name":"StopCancelled","reason":"user_interrupt"}"#,
        )
        .expect("cancelled turn is idle");
        assert_eq!(cancelled.status, AgentStatus::Idle);

        let perm = parse(
            "Notification",
            br#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#,
        )
        .expect("permission prompt is waiting");
        assert_eq!(perm.status, AgentStatus::Waiting);
        assert_eq!(perm.reason, Some(AgentStatusReason::Permission));

        // `task_complete` rides along with `Stop`; it must not flip Done back to Waiting.
        assert!(parse(
            "Notification",
            br#"{"hook_event_name":"Notification","notification_type":"task_complete"}"#,
        )
        .is_none());
    }

    #[test]
    fn grok_install_writes_its_own_hook_file() {
        let spec = find_spec("grok").unwrap();
        assert_eq!(spec.file_rel, ".grok/hooks/orca-lite.json");
        let script = Path::new("/Users/test/orca-lite/hooks/orca-hook.sh");

        let installed = merge_install_hooks(None, script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert!(config_has_orca_hooks(&val, spec.format));
        assert_eq!(
            val["hooks"]["StopCancelled"][0]["hooks"][0]["command"].as_str(),
            Some("'/Users/test/orca-lite/hooks/orca-hook.sh' --agent grok --event StopCancelled")
        );
        assert_eq!(val["hooks"]["PreToolUse"][0]["matcher"], "*");

        let uninstalled = merge_uninstall_hooks(&installed, spec.format).unwrap();
        let val2: Value = serde_json::from_str(&uninstalled).unwrap();
        assert!(!config_has_orca_hooks(&val2, spec.format));
    }

    #[test]
    fn parses_antigravity_lifecycle_events() {
        let pre = parse_hook_event(
            "term_ag",
            Some("pty_ag"),
            Some("antigravity"),
            Some("PreInvocation"),
            None,
            br#"{"hookEventName":"PreInvocation","invocationNum":0,"initialNumSteps":1}"#,
        )
        .expect("should parse PreInvocation");
        assert_eq!(pre.status, AgentStatus::Working);
        assert_eq!(pre.agent_name.as_deref(), Some("Antigravity CLI"));
        assert_eq!(pre.reason, None);

        let post = parse_hook_event(
            "term_ag",
            None,
            Some("agy"),
            Some("PostInvocation"),
            None,
            br#"{"hookEventName":"PostInvocation","invocationNum":1}"#,
        )
        .expect("should parse PostInvocation");
        assert_eq!(post.status, AgentStatus::Working);
        assert_eq!(post.agent_name.as_deref(), Some("Antigravity CLI"));

        let tool = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PreToolUse"),
            None,
            br#"{"hookEventName":"PreToolUse","toolCall":{"id":"c1","name":"run_command","args":{"CommandLine":"ls"}}}"#,
        )
        .expect("should parse regular PreToolUse");
        assert_eq!(tool.status, AgentStatus::Working);
        assert_eq!(tool.reason, None);

        let question = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PreToolUse"),
            None,
            br#"{"hookEventName":"PreToolUse","toolCall":{"id":"c2","name":"ask_question","args":{"questions":[]}}}"#,
        )
        .expect("should parse ask_question as waiting");
        assert_eq!(question.status, AgentStatus::Waiting);
        assert_eq!(question.reason, Some(AgentStatusReason::Question));

        // PostToolUse error should not leak into a working badge message.
        let post_tool = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PostToolUse"),
            None,
            br#"{"hookEventName":"PostToolUse","toolCall":{"id":"c1","name":"run_command"},"error":"exit status 1"}"#,
        )
        .expect("should parse PostToolUse");
        assert_eq!(post_tool.status, AgentStatus::Working);
        assert_eq!(post_tool.message, None);

        let stop_ok = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"NO_TOOL_CALL","fullyIdle":true}"#,
        )
        .expect("should parse normal Stop");
        assert_eq!(stop_ok.status, AgentStatus::Done);
        assert_eq!(stop_ok.reason, None);

        let stop_err = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"ERROR","error":"Rate limit exceeded"}"#,
        )
        .expect("should parse error Stop");
        assert_eq!(stop_err.status, AgentStatus::Done);
        assert_eq!(stop_err.reason, Some(AgentStatusReason::Error));
        assert_eq!(stop_err.message.as_deref(), Some("Rate limit exceeded"));

        let stop_cancel = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"USER_CANCELED"}"#,
        )
        .expect("should parse canceled Stop as idle");
        assert_eq!(stop_cancel.status, AgentStatus::Idle);
        assert_eq!(stop_cancel.reason, None);
    }

    #[test]
    fn antigravity_install_and_uninstall_uses_named_group_and_preserves_other_hooks() {
        let spec = find_spec("antigravity").unwrap();
        let script = Path::new("/tmp/orca-hook.sh");
        let existing = r#"{
  "orca-status": {
    "Stop": [
      { "type": "command", "command": "/Users/test/.orca/agent-hooks/antigravity-hook.sh", "timeout": 10 }
    ]
  },
  "disabled-user-hook": {
    "enabled": false
  }
}"#;

        let installed = merge_install_hooks(Some(existing), script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert!(config_has_orca_hooks(&val, spec.format));
        assert!(val["orca-status"]["Stop"].is_array());
        assert_eq!(val["disabled-user-hook"]["enabled"], false);

        // Flat events: PreInvocation, PostInvocation, Stop
        let pre_inv = val["orca-lite"]["PreInvocation"][0]["command"]
            .as_str()
            .unwrap();
        assert!(pre_inv.contains("--agent antigravity --event PreInvocation --json"));
        assert!(val["orca-lite"]["PreInvocation"][0].get("hooks").is_none());

        let stop_cmd = val["orca-lite"]["Stop"][0]["command"].as_str().unwrap();
        assert!(stop_cmd.contains("--agent antigravity --event Stop --json-stop"));

        // Grouped tool events: PreToolUse (no stdout flag), PostToolUse (--json)
        assert_eq!(val["orca-lite"]["PreToolUse"][0]["matcher"], "*");
        let pre_tool_cmd = val["orca-lite"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(pre_tool_cmd.contains("--agent antigravity --event PreToolUse"));
        assert!(!pre_tool_cmd.contains("--json"));

        assert_eq!(val["orca-lite"]["PostToolUse"][0]["matcher"], "*");
        let post_tool_cmd = val["orca-lite"]["PostToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(post_tool_cmd.contains("--agent antigravity --event PostToolUse --json"));

        // Re-install must be idempotent.
        let reinstalled = merge_install_hooks(Some(&installed), script, spec).unwrap();
        let val2: Value = serde_json::from_str(&reinstalled).unwrap();
        assert_eq!(val2["orca-lite"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(val2["orca-lite"]["PreToolUse"].as_array().unwrap().len(), 1);

        // Uninstall must remove only orca-lite and preserve sibling hook groups.
        let uninstalled = merge_uninstall_hooks(&reinstalled, spec.format).unwrap();
        let val3: Value = serde_json::from_str(&uninstalled).unwrap();
        assert!(!config_has_orca_hooks(&val3, spec.format));
        assert!(val3.get("orca-lite").is_none());
        assert!(val3["orca-status"]["Stop"].is_array());
        assert_eq!(val3["disabled-user-hook"]["enabled"], false);

        // Malformed schema must fail safely.
        assert!(merge_install_hooks(Some(r#"{"orca-lite":"bad"}"#), script, spec).is_err());
        assert!(merge_install_hooks(Some(r#"{"orca-lite":{"Stop":{}}}"#), script, spec).is_err());
    }

    #[test]
    fn http_parser_extracts_headers() {
        let raw = b"POST /hook HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Orca-Token: secret123\r\nX-Orca-Tab-Id: term_9\r\nContent-Length: 2\r\n\r\n{}";
        let end = find_header_end(raw).expect("should find header delimiter");
        let (method, path, headers) =
            parse_http_headers(&raw[..end]).expect("should parse http headers");
        assert_eq!(method, "POST");
        assert_eq!(path, "/hook");
        assert_eq!(headers.get("x-orca-token").map(String::as_str), Some("secret123"));
        assert_eq!(headers.get("x-orca-tab-id").map(String::as_str), Some("term_9"));
    }

    #[test]
    fn discovers_claude_profiles_and_syncs_hooks_into_them() {
        let home = std::env::temp_dir().join(format!(
            "orca-lite-profiles-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&home);
        let script = home.join("hooks").join(HOOK_SCRIPT_FILENAME);
        let spec = find_spec("claude").unwrap();

        // Default config with hooks installed and a user setting to preserve.
        let default_cfg = home.join(".claude/settings.json");
        fs::create_dir_all(default_cfg.parent().unwrap()).unwrap();
        let installed = merge_install_hooks(Some(r#"{"model":"opus"}"#), &script, spec).unwrap();
        fs::write(&default_cfg, installed).unwrap();

        // Real profiles: one with settings.json, one only with .claude.json.
        fs::create_dir_all(home.join(".claude-work")).unwrap();
        fs::write(home.join(".claude-work/settings.json"), r#"{"model":"sonnet"}"#).unwrap();
        fs::create_dir_all(home.join(".claude-fresh")).unwrap();
        fs::write(home.join(".claude-fresh/.claude.json"), "{}").unwrap();
        // Not profiles: no marker file, a plain file, and invalid JSON settings.
        fs::create_dir_all(home.join(".claude-backup")).unwrap();
        fs::write(home.join(".claude-notes"), "x").unwrap();
        fs::create_dir_all(home.join(".claude-broken")).unwrap();
        fs::write(home.join(".claude-broken/settings.json"), "{not json").unwrap();

        let ids: Vec<String> = integration_targets(&home).into_iter().map(|t| t.id).collect();
        assert_eq!(
            ids,
            [
                "claude",
                "claude:broken",
                "claude:fresh",
                "claude:work",
                "codex",
                "antigravity",
                "grok"
            ]
        );
        let work = find_target(&home, "claude:work").unwrap();
        assert_eq!(work.name, "Claude Code (claude-work)");
        assert!(find_target(&home, "claude:backup").is_err());

        sync_installed_hooks(&home, &script);

        // Profiles never get hooks without an explicit install.
        assert_eq!(
            fs::read_to_string(home.join(".claude-work/settings.json")).unwrap(),
            r#"{"model":"sonnet"}"#
        );
        assert!(!home.join(".claude-fresh/settings.json").exists());
        assert_eq!(
            fs::read_to_string(home.join(".claude-broken/settings.json")).unwrap(),
            "{not json"
        );

        // A profile installed with an outdated event list gets refreshed, keeping its settings.
        let stale = r#"{"model":"sonnet","hooks":{"Stop":[{"hooks":[{"type":"command","command":"'/old/orca-hook.sh' --agent claude --event Stop"}]}]}}"#;
        fs::write(home.join(".claude-work/settings.json"), stale).unwrap();
        sync_installed_hooks(&home, &script);
        let work_val: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".claude-work/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(work_val["model"], "sonnet");
        assert!(work_val["hooks"]["UserPromptSubmit"].is_array());
        assert!(!work_val.to_string().contains("/old/orca-hook.sh"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn config_writes_keep_key_order_formatting_symlinks_and_permissions() {
        let dir = std::env::temp_dir().join(format!(
            "orca-lite-write-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let spec = find_spec("claude").unwrap();
        let script = dir.join(HOOK_SCRIPT_FILENAME);

        // Key order survives an install (serde_json `preserve_order`).
        let installed =
            merge_install_hooks(Some(r#"{"zeta":1,"alpha":2,"model":"opus"}"#), &script, spec)
                .unwrap();
        let zeta = installed.find("\"zeta\"").unwrap();
        let alpha = installed.find("\"alpha\"").unwrap();
        let model = installed.find("\"model\"").unwrap();
        assert!(zeta < alpha && alpha < model);

        // Same JSON content in a different format is not rewritten.
        let cfg = dir.join("settings.json");
        let four_spaces = serde_json::to_string_pretty(&serde_json::from_str::<Value>(&installed).unwrap())
            .unwrap()
            .replace("\n  ", "\n    ");
        fs::write(&cfg, &four_spaces).unwrap();
        write_config_if_changed(&cfg, Some(&four_spaces), &installed).unwrap();
        assert_eq!(fs::read_to_string(&cfg).unwrap(), four_spaces);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            // Writes go through a symlink to the real file and keep its 0600 mode.
            let real = dir.join("real-settings.json");
            fs::write(&real, "{}").unwrap();
            fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
            let link = dir.join("linked-settings.json");
            symlink(&real, &link).unwrap();

            write_config_if_changed(&link, Some("{}"), &installed).unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            assert_eq!(fs::read_to_string(&real).unwrap(), installed);
            assert_eq!(
                fs::metadata(&real).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn hook_script_posts_events_end_to_end_over_loopback() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();

            let temp_dir = std::env::temp_dir().join(format!(
                "orca-lite-hook-test-{}",
                std::process::id()
            ));
            let script_path = temp_dir.join(HOOK_SCRIPT_FILENAME);
            ensure_hook_script(&script_path).expect("write script");

            let server_task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut stream).await.expect("read http");
                write_http_response(&mut stream, "200 OK", "{}").await;
                req
            });

            let script_for_cmd = script_path.clone();
            let output = tokio::task::spawn_blocking(move || {
                use std::io::Write;
                use std::process::{Command, Stdio};
                let mut child = Command::new(&script_for_cmd)
                    .args(["--agent", "claude", "--event", "Elicitation"])
                    .env("ORCA_LITE_HOOK_URL", format!("http://127.0.0.1:{port}/hook"))
                    .env("ORCA_LITE_HOOK_TOKEN", "tok_e2e")
                    .env("ORCA_LITE_TAB_ID", "term_e2e")
                    .env("ORCA_LITE_PTY_ID", "pty_e2e")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .expect("spawn hook script");
                child
                    .stdin
                    .as_mut()
                    .unwrap()
                    .write_all(br#"{"hook_event_name":"Elicitation","message":"Escolha uma opcao"}"#)
                    .unwrap();
                child.wait_with_output().expect("wait hook script")
            })
            .await
            .expect("join blocking");

            assert!(output.status.success());
            let req = server_task.await.expect("join server");
            assert_eq!(req.method, "POST");
            assert_eq!(req.path, "/hook");
            assert_eq!(req.headers.get("x-orca-token").map(String::as_str), Some("tok_e2e"));
            assert_eq!(req.headers.get("x-orca-pty-id").map(String::as_str), Some("pty_e2e"));

            let ev = parse_hook_event(
                req.headers.get("x-orca-tab-id").map(String::as_str).unwrap_or(""),
                req.headers.get("x-orca-pty-id").map(String::as_str),
                req.headers.get("x-orca-agent").map(String::as_str),
                req.headers.get("x-orca-event").map(String::as_str),
                req.headers.get("x-orca-state").map(String::as_str),
                &req.body,
            )
            .expect("parsed event");
            assert_eq!(ev.tab_id, "term_e2e");
            assert_eq!(ev.pty_id.as_deref(), Some("pty_e2e"));
            assert_eq!(ev.status, AgentStatus::Waiting);
            assert_eq!(ev.reason, Some(AgentStatusReason::Question));
            assert_eq!(ev.agent_name.as_deref(), Some("Claude Code"));
            assert_eq!(ev.message.as_deref(), Some("Escolha uma opcao"));

            // Outside Orca Lite, --json and --json-stop must still emit valid protojson stdout.
            let script_for_stdout = script_path.clone();
            let (json_out, stop_out) = tokio::task::spawn_blocking(move || {
                use std::process::{Command, Stdio};
                let empty_obj = Command::new(&script_for_stdout)
                    .args(["--agent", "antigravity", "--event", "PreInvocation", "--json"])
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .env_remove("ORCA_LITE_HOOK_TOKEN")
                    .env_remove("ORCA_LITE_TAB_ID")
                    .stdin(Stdio::null())
                    .output()
                    .expect("run --json");
                let stop_obj = Command::new(&script_for_stdout)
                    .args(["--agent", "antigravity", "--event", "Stop", "--json-stop"])
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .env_remove("ORCA_LITE_HOOK_TOKEN")
                    .env_remove("ORCA_LITE_TAB_ID")
                    .stdin(Stdio::null())
                    .output()
                    .expect("run --json-stop");
                assert!(empty_obj.status.success());
                assert!(stop_obj.status.success());
                (
                    String::from_utf8(empty_obj.stdout).unwrap(),
                    String::from_utf8(stop_obj.stdout).unwrap(),
                )
            })
            .await
            .expect("join stdout check");
            assert_eq!(json_out.trim(), "{}");
            assert_eq!(stop_out.trim(), r#"{"decision":""}"#);

            let _ = fs::remove_dir_all(&temp_dir);
        });
    }

    #[test]
    fn hook_script_inside_grok_reports_only_grok_entries() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();

            let temp_dir = std::env::temp_dir().join(format!(
                "orca-lite-grok-guard-test-{}",
                std::process::id()
            ));
            let script_path = temp_dir.join(HOOK_SCRIPT_FILENAME);
            ensure_hook_script(&script_path).expect("write script");

            let server_task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut stream).await.expect("read http");
                write_http_response(&mut stream, "200 OK", "{}").await;
                req
            });

            // Grok runs the Claude entry first (Claude-compat loader), then its own entry.
            // The Claude one must stay silent, so the first request the server sees is Grok's.
            let script_for_cmd = script_path.clone();
            tokio::task::spawn_blocking(move || {
                use std::process::{Command, Stdio};
                for agent in ["claude", "grok"] {
                    let status = Command::new(&script_for_cmd)
                        .args(["--agent", agent, "--event", "Stop"])
                        .env("ORCA_LITE_HOOK_URL", format!("http://127.0.0.1:{port}/hook"))
                        .env("ORCA_LITE_HOOK_TOKEN", "tok_grok")
                        .env("ORCA_LITE_TAB_ID", "term_grok")
                        .env("GROK_HOOK_EVENT", "stop")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .expect("run hook script");
                    assert!(status.success());
                }
            })
            .await
            .expect("join blocking");

            let req = server_task.await.expect("join server");
            assert_eq!(req.headers.get("x-orca-agent").map(String::as_str), Some("grok"));

            let _ = fs::remove_dir_all(&temp_dir);
        });
    }
}
