use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_NATIVE_MSG_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_PROMPT: &str = "Save as a hugo site page linking to the source";
const DEFAULT_WORKING_DIR: &str = "/home/vvasuki/gitland";
const DEFAULT_AGENT: &str = "build";
const DEFAULT_SKILL: &str = "url-note-saving";
const DEFAULT_WAIT_TIMEOUT_SECS: u64 = 900;
const LOG_PATH: &str = "/tmp/opencode/chrome-san.log";

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PageMeta {
    author: String,
    description: String,
    site_name: String,
    published_time: String,
    og_title: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct NativeRequest {
    action: String,
    prompt: String,
    selection_text: String,
    selection_html: String,
    link_url: String,
    link_text: String,
    url: String,
    canonical_url: String,
    page_title: String,
    lang: String,
    meta: PageMeta,
    profile_label: String,
    profile_email: String,
    backend: String,
    working_dir: String,
    model: String,
    agent: String,
    custom_command: String,
    skill: Option<String>,
    extra_instructions: Option<String>,
    notify_on_start: Option<bool>,
    notify_on_complete: Option<bool>,
    show_in_session_list: Option<bool>,
    reuse_session: Option<bool>,
    check_shift_modifier: bool,
    reuse_session_id: String,
    config: Option<HostConfig>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
struct HostConfig {
    backend: String,
    working_dir: String,
    default_prompt: String,
    model: String,
    agent: String,
    custom_command: String,
    skill: String,
    extra_instructions: String,
    notify_on_start: bool,
    notify_on_complete: bool,
    show_in_session_list: bool,
    reuse_session_id: String,
    wait_timeout_secs: u64,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            backend: "opencode".to_string(),
            working_dir: DEFAULT_WORKING_DIR.to_string(),
            default_prompt: DEFAULT_PROMPT.to_string(),
            model: String::new(),
            agent: DEFAULT_AGENT.to_string(),
            custom_command: String::new(),
            skill: DEFAULT_SKILL.to_string(),
            extra_instructions: String::new(),
            notify_on_start: true,
            notify_on_complete: true,
            show_in_session_list: true,
            reuse_session_id: String::new(),
            wait_timeout_secs: DEFAULT_WAIT_TIMEOUT_SECS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedModel {
    provider_id: String,
    id: String,
    variant: Option<String>,
}

fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn reused_sessions_cache_path() -> PathBuf {
    let cache_home = env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".cache"));
    cache_home.join("chrome-san").join("reused_sessions.json")
}

fn load_reused_sessions_map(path: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<BTreeMap<String, String>>(&s).ok())
        .unwrap_or_default()
}

fn save_reused_session_id(path: &Path, working_dir: &str, session_id: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut map = load_reused_sessions_map(path);
    map.insert(working_dir.to_string(), session_id.to_string());
    if let Ok(json_str) = serde_json::to_string_pretty(&map) {
        let _ = fs::write(path, json_str);
    }
}

fn is_session_reusable(session_resp: &Value, require_unarchived: bool) -> bool {
    let Some(data) = session_resp.get("data") else {
        return false;
    };
    if data.get("id").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
        return false;
    }
    if require_unarchived {
        let archived = data
            .pointer("/time/archived")
            .map(|v| !v.is_null())
            .unwrap_or(false);
        if archived {
            return false;
        }
    }
    true
}

fn config_file_path() -> PathBuf {
    home_dir().join(".config/chrome-san/config.json")
}

fn load_config_from_path(path: &Path) -> HostConfig {
    match fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str::<HostConfig>(&contents).unwrap_or_default(),
        Err(_) => HostConfig::default(),
    }
}

fn save_config_to_path(path: &Path, cfg: &HostConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let json_str = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed serializing config: {e}"))?;
    fs::write(path, format!("{json_str}\n"))
        .map_err(|e| format!("Failed writing {}: {e}", path.display()))
}

fn load_config() -> HostConfig {
    load_config_from_path(&config_file_path())
}

fn append_log(msg: &str) {
    let log_path = Path::new(LOG_PATH);
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

fn augmented_path() -> String {
    let home = home_dir();
    let mut entries = vec![
        home.join(".cargo/bin").to_string_lossy().into_owned(),
        home.join(".local/bin").to_string_lossy().into_owned(),
        "/opt/ai/opencode/bin".to_string(),
        "/usr/local/bin".to_string(),
        "/usr/bin".to_string(),
        "/bin".to_string(),
    ];
    if let Ok(cur) = env::var("PATH") {
        for part in cur.split(':') {
            if !part.is_empty() && !entries.iter().any(|e| e == part) {
                entries.push(part.to_string());
            }
        }
    }
    entries.join(":")
}

fn find_opencode_bin() -> Result<PathBuf, String> {
    if let Ok(explicit) = env::var("OPENCODE_BIN") {
        let p = PathBuf::from(&explicit);
        if p.is_file() {
            return Ok(p);
        }
    }
    let home = home_dir();
    let candidates = [
        PathBuf::from("/opt/ai/opencode/bin/opencode"),
        home.join(".local/bin/opencode"),
        PathBuf::from("/usr/local/bin/opencode"),
        PathBuf::from("/usr/bin/opencode"),
    ];
    for c in &candidates {
        if c.is_file() {
            return Ok(c.clone());
        }
    }
    if let Ok(path_var) = env::var("PATH") {
        for dir in path_var.split(':') {
            if dir.is_empty() {
                continue;
            }
            let p = Path::new(dir).join("opencode");
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err("Could not locate `opencode` binary (checked OPENCODE_BIN, /opt/ai/opencode/bin/opencode, ~/.local/bin/opencode, /usr/bin/opencode, PATH)".to_string())
}

fn parse_model_ref(raw: &str) -> Result<Option<ParsedModel>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (main_part, variant) = match trimmed.split_once('#') {
        Some((left, right)) => {
            let v = right.trim();
            (
                left.trim(),
                if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                },
            )
        }
        None => (trimmed, None),
    };
    let Some((provider_id, model_id)) = main_part.split_once('/') else {
        return Err(format!(
            "Invalid model `{trimmed}`: expected `providerID/modelID` or `providerID/modelID#variant`"
        ));
    };
    let provider_id = provider_id.trim();
    let model_id = model_id.trim();
    if provider_id.is_empty() || model_id.is_empty() {
        return Err(format!(
            "Invalid model `{trimmed}`: both providerID and modelID must be non-empty"
        ));
    }
    Ok(Some(ParsedModel {
        provider_id: provider_id.to_string(),
        id: model_id.to_string(),
        variant,
    }))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        return clean;
    }
    let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn build_session_title(req: &NativeRequest) -> String {
    let has_selection = !req.selection_text.trim().is_empty() || !req.selection_html.trim().is_empty();
    let source = if !has_selection && !req.link_text.trim().is_empty() {
        req.link_text.trim()
    } else if !has_selection && !req.link_url.trim().is_empty() {
        req.link_url.trim()
    } else if !req.page_title.trim().is_empty() {
        req.page_title.trim()
    } else if !req.url.trim().is_empty() {
        req.url.trim()
    } else {
        "Web clip"
    };
    format!("chrome-san: {}", truncate_chars(source, 64))
}

fn non_empty_str<'a>(primary: &'a str, fallback: &'a str) -> &'a str {
    let p = primary.trim();
    if !p.is_empty() {
        p
    } else {
        fallback.trim()
    }
}

fn parse_skills(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn build_prompt_markdown(
    req: &NativeRequest,
    prompt: &str,
    extra_instructions: &str,
    skill_hint: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str(prompt.trim());
    out.push_str("\n\n## Web Selection Context (from chrome-san)\n\n");

    let has_selection = !req.selection_text.trim().is_empty() || !req.selection_html.trim().is_empty();
    if !req.link_url.trim().is_empty() {
        out.push_str(&format!("- **Target Link URL:** {}\n", req.link_url.trim()));
        if !req.link_text.trim().is_empty() {
            out.push_str(&format!("- **Link Text:** {}\n", req.link_text.trim()));
        }
    }
    if !req.page_title.trim().is_empty() {
        out.push_str(&format!("- **Page Title:** {}\n", req.page_title.trim()));
    }
    if !req.url.trim().is_empty() {
        let label = if !has_selection && !req.link_url.trim().is_empty() {
            "Referrer Page URL"
        } else {
            "Source URL"
        };
        out.push_str(&format!("- **{label}:** {}\n", req.url.trim()));
    }
    if !req.canonical_url.trim().is_empty()
        && req.canonical_url.trim() != req.url.trim()
    {
        out.push_str(&format!(
            "- **Canonical URL:** {}\n",
            req.canonical_url.trim()
        ));
    }
    let profile_desc = match (req.profile_label.trim(), req.profile_email.trim()) {
        ("", "") => String::new(),
        (label, "") => label.to_string(),
        ("", email) => email.to_string(),
        (label, email) if label == email => label.to_string(),
        (label, email) => format!("{label} ({email})"),
    };
    if !profile_desc.is_empty() {
        out.push_str(&format!("- **Chrome Profile:** {profile_desc}\n"));
    }
    if !req.lang.trim().is_empty() {
        out.push_str(&format!("- **Language:** {}\n", req.lang.trim()));
    }
    if !req.meta.site_name.trim().is_empty() {
        out.push_str(&format!("- **Site Name:** {}\n", req.meta.site_name.trim()));
    }
    if !req.meta.author.trim().is_empty() {
        out.push_str(&format!("- **Author:** {}\n", req.meta.author.trim()));
    }
    if !req.meta.published_time.trim().is_empty() {
        out.push_str(&format!(
            "- **Published:** {}\n",
            req.meta.published_time.trim()
        ));
    }
    if !req.meta.description.trim().is_empty() {
        out.push_str(&format!(
            "- **Meta Description:** {}\n",
            req.meta.description.trim()
        ));
    }

    out.push_str("\n### Selected Text\n\n");
    if req.selection_text.trim().is_empty() {
        if !req.link_url.trim().is_empty() {
            out.push_str("_(Right-clicked on Target Link URL with no text selection — fetch/inspect the Target Link URL as the primary source.)_\n");
        } else {
            out.push_str("_(No plain-text selection captured)_\n");
        }
    } else {
        out.push_str("~~~~text\n");
        out.push_str(req.selection_text.trim());
        out.push_str("\n~~~~\n");
    }

    if !req.selection_html.trim().is_empty() {
        out.push_str("\n### Selected HTML (links resolved)\n\n~~~~html\n");
        out.push_str(req.selection_html.trim());
        out.push_str("\n~~~~\n");
    }

    if let Some(sk) = skill_hint.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("\n### Skill\n\nUse skill: `{sk}`\n"));
    }

    if !extra_instructions.trim().is_empty() {
        out.push_str("\n### Additional Instructions\n\n");
        out.push_str(extra_instructions.trim());
        out.push('\n');
    }

    out
}

fn run_opencode_api(
    opencode_bin: &Path,
    method: &str,
    api_path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let mut cmd = Command::new(opencode_bin);
    cmd.env("PATH", augmented_path())
        .arg("api")
        .arg(method)
        .arg(api_path);
    if let Some(payload) = body {
        let json_str = serde_json::to_string(payload)
            .map_err(|e| format!("Failed to serialize API body: {e}"))?;
        cmd.arg("--data").arg(json_str);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to execute `opencode api {method} {api_path}`: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(format!(
            "`opencode api {method} {api_path}` failed (exit {:?}): {}",
            output.status.code(),
            if !stderr.is_empty() { stderr } else { stdout }
        ));
    }
    if stdout.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str::<Value>(&stdout).map_err(|e| {
        format!("Invalid JSON from `opencode api {method} {api_path}`: {e}; raw={stdout}")
    })
}

fn ensure_opencode_service(opencode_bin: &Path) -> Result<Value, String> {
    match run_opencode_api(opencode_bin, "get", "/api/info", None) {
        Ok(info) => Ok(info),
        Err(first_err) => {
            append_log(&format!(
                "opencode service probe failed ({first_err}); attempting `opencode service start`"
            ));
            let start_out = Command::new(opencode_bin)
                .env("PATH", augmented_path())
                .args(["service", "start"])
                .output()
                .map_err(|e| format!("Failed to run `opencode service start`: {e}"))?;
            if !start_out.status.success() {
                let stderr = String::from_utf8_lossy(&start_out.stderr);
                let stdout = String::from_utf8_lossy(&start_out.stdout);
                return Err(format!(
                    "OpenCode background service unreachable ({first_err}), and `opencode service start` failed: {stderr} {stdout}"
                ));
            }
            run_opencode_api(opencode_bin, "get", "/api/info", None)
        }
    }
}

fn send_desktop_notification(summary: &str, body: &str, urgency: &str) {
    let mut cmd = Command::new("notify-send");
    cmd.env("PATH", augmented_path())
        .args(["-a", "chrome-san", "-u", urgency, summary, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = cmd.spawn();
}

fn spawn_completion_waiter(session_id: &str, title: &str, timeout_secs: u64) {
    let Ok(exe) = env::current_exe() else {
        append_log("Could not determine current_exe for --wait watcher");
        return;
    };
    let log_file = OpenOptions::new().create(true).append(true).open(LOG_PATH);
    let (stdout_cfg, stderr_cfg) = match log_file {
        Ok(f) => {
            let f2 = f.try_clone().ok();
            (
                Stdio::from(f),
                f2.map(Stdio::from).unwrap_or_else(Stdio::null),
            )
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    };

    let mut cmd = Command::new(exe);
    cmd.env("PATH", augmented_path())
        .arg("--wait")
        .arg(session_id)
        .arg("--title")
        .arg(title)
        .arg("--timeout-secs")
        .arg(timeout_secs.to_string())
        .stdin(Stdio::null())
        .stdout(stdout_cfg)
        .stderr(stderr_cfg);
    unsafe {
        cmd.pre_exec(|| {
            libc_setsid();
            Ok(())
        });
    }
    if let Err(e) = cmd.spawn() {
        append_log(&format!("Failed to spawn --wait watcher: {e}"));
    }
}

#[cfg(unix)]
fn libc_setsid() {
    extern "C" {
        fn setsid() -> i32;
    }
    unsafe {
        setsid();
    }
}

#[cfg(target_os = "linux")]
fn is_x11_shift_pressed() -> bool {
    const RTLD_LAZY: c_int = 1;
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type XQueryPointerFn = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        *mut c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int;
    type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;

    let display_name = env::var("DISPLAY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| ":1".to_string());
    let Ok(display_c) = CString::new(display_name) else {
        return false;
    };
    let Ok(lib_name) = CString::new("libX11.so.6") else {
        return false;
    };

    unsafe {
        let handle = dlopen(lib_name.as_ptr(), RTLD_LAZY);
        if handle.is_null() {
            return false;
        }
        let open_sym = dlsym(handle, c"XOpenDisplay".as_ptr());
        let root_sym = dlsym(handle, c"XDefaultRootWindow".as_ptr());
        let query_sym = dlsym(handle, c"XQueryPointer".as_ptr());
        let close_sym = dlsym(handle, c"XCloseDisplay".as_ptr());
        if open_sym.is_null() || root_sym.is_null() || query_sym.is_null() || close_sym.is_null() {
            dlclose(handle);
            return false;
        }

        let x_open: XOpenDisplayFn = std::mem::transmute(open_sym);
        let x_root: XDefaultRootWindowFn = std::mem::transmute(root_sym);
        let x_query: XQueryPointerFn = std::mem::transmute(query_sym);
        let x_close: XCloseDisplayFn = std::mem::transmute(close_sym);

        let dpy = x_open(display_c.as_ptr());
        if dpy.is_null() {
            dlclose(handle);
            return false;
        }
        let root = x_root(dpy);
        let mut rw: c_ulong = 0;
        let mut cw: c_ulong = 0;
        let mut rx: c_int = 0;
        let mut ry: c_int = 0;
        let mut wx: c_int = 0;
        let mut wy: c_int = 0;
        let mut mask: c_uint = 0;
        let ok = x_query(
            dpy,
            root,
            &mut rw,
            &mut cw,
            &mut rx,
            &mut ry,
            &mut wx,
            &mut wy,
            &mut mask,
        );
        x_close(dpy);
        dlclose(handle);
        ok != 0 && (mask & 1) != 0
    }
}

#[cfg(not(target_os = "linux"))]
fn is_x11_shift_pressed() -> bool {
    false
}

fn handle_ping() -> Value {
    let cfg = load_config();
    match find_opencode_bin() {
        Err(e) => json!({
            "ok": false,
            "error": e,
            "config": cfg,
        }),
        Ok(opencode_bin) => {
            let version = Command::new(&opencode_bin)
                .env("PATH", augmented_path())
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            match run_opencode_api(&opencode_bin, "get", "/api/info", None) {
                Ok(info) => {
                    let default_model = run_opencode_api(&opencode_bin, "get", "/api/model/default", None)
                        .ok()
                        .and_then(|v| {
                            let d = v.get("data")?;
                            let pid = d.get("providerID")?.as_str()?;
                            let mid = d.get("id")?.as_str()?;
                            Some(format!("{pid}/{mid}"))
                        });
                    json!({
                        "ok": true,
                        "opencodeVersion": version,
                        "serviceInfo": info,
                        "defaultModel": default_model,
                        "config": cfg,
                    })
                }
                Err(e) => json!({
                    "ok": false,
                    "opencodeVersion": version,
                    "error": format!("OpenCode service not running or unreachable: {e}"),
                    "config": cfg,
                }),
            }
        }
    }
}

fn handle_invoke(req: NativeRequest, shift_held_at_start: bool) -> Value {
    let cfg = load_config();
    let backend = non_empty_str(&req.backend, &cfg.backend).to_lowercase();
    let prompt = non_empty_str(&req.prompt, &cfg.default_prompt).to_string();
    let working_dir = non_empty_str(&req.working_dir, &cfg.working_dir).to_string();
    let agent = non_empty_str(&req.agent, &cfg.agent).to_string();
    let model_raw = non_empty_str(&req.model, &cfg.model).to_string();
    let custom_command = non_empty_str(&req.custom_command, &cfg.custom_command).to_string();
    let skill_raw = req
        .skill
        .as_deref()
        .map(str::trim)
        .unwrap_or(cfg.skill.trim())
        .to_string();
    let skills = parse_skills(&skill_raw);
    let extra_instructions = req
        .extra_instructions
        .as_deref()
        .map(str::trim)
        .unwrap_or(cfg.extra_instructions.trim())
        .to_string();
    let notify_on_start = req.notify_on_start.unwrap_or(cfg.notify_on_start);
    let notify_on_complete = req.notify_on_complete.unwrap_or(cfg.notify_on_complete);
    let show_in_session_list = req.show_in_session_list.unwrap_or(cfg.show_in_session_list);
    let reuse_session = req.reuse_session.unwrap_or(false)
        || (req.check_shift_modifier && shift_held_at_start);
    let reuse_session_id = non_empty_str(&req.reuse_session_id, &cfg.reuse_session_id).to_string();

    if req.selection_text.trim().is_empty()
        && req.selection_html.trim().is_empty()
        && req.link_url.trim().is_empty()
    {
        return json!({
            "ok": false,
            "error": "No selected text, HTML, or target link URL was provided."
        });
    }

    if !Path::new(&working_dir).is_dir() {
        return json!({
            "ok": false,
            "error": format!("Configured working directory does not exist: {working_dir}")
        });
    }

    let skill_hint = if backend == "opencode" {
        None
    } else if skills.is_empty() {
        None
    } else {
        Some(skills.join(", "))
    };
    let full_prompt =
        build_prompt_markdown(&req, &prompt, &extra_instructions, skill_hint.as_deref());
    let title = build_session_title(&req);

    if backend == "custom" {
        if custom_command.trim().is_empty() {
            return json!({
                "ok": false,
                "error": "Backend is `custom`, but no custom command is configured."
            });
        }
        return invoke_custom_backend(
            &req,
            &custom_command,
            &working_dir,
            &title,
            &full_prompt,
            notify_on_start,
            cfg.wait_timeout_secs,
        );
    }

    if backend != "opencode" {
        return json!({
            "ok": false,
            "error": format!("Unsupported AI backend `{backend}` (expected `opencode` or `custom`).")
        });
    }

    let opencode_bin = match find_opencode_bin() {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    if let Err(e) = ensure_opencode_service(&opencode_bin) {
        return json!({ "ok": false, "error": e });
    }

    let parsed_model = match parse_model_ref(&model_raw) {
        Ok(m) => m,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let cache_path = reused_sessions_cache_path();
    let mut reused = false;
    let mut session_id_opt: Option<String> = None;

    if reuse_session {
        if !reuse_session_id.is_empty() {
            let get_path = format!("/api/session/{reuse_session_id}");
            match run_opencode_api(&opencode_bin, "get", &get_path, None) {
                Ok(v) if is_session_reusable(&v, false) => {
                    session_id_opt = Some(reuse_session_id.clone());
                    reused = true;
                }
                Ok(v) => {
                    return json!({
                        "ok": false,
                        "error": format!("Configured reuseSessionId `{reuse_session_id}` returned unexpected session payload: {v}")
                    });
                }
                Err(e) => {
                    return json!({
                        "ok": false,
                        "error": format!("Configured reuseSessionId `{reuse_session_id}` could not be loaded: {e}")
                    });
                }
            }
        } else if let Some(cached_id) = load_reused_sessions_map(&cache_path).get(&working_dir).cloned() {
            let get_path = format!("/api/session/{cached_id}");
            if let Ok(v) = run_opencode_api(&opencode_bin, "get", &get_path, None) {
                if is_session_reusable(&v, show_in_session_list) {
                    session_id_opt = Some(cached_id);
                    reused = true;
                }
            }
        }
    }

    let session_id = match session_id_opt {
        Some(id) => id,
        None => {
            let mut session_body = json!({
                "title": title,
                "location": { "directory": working_dir },
            });
            if let Some(obj) = session_body.as_object_mut() {
                if !agent.is_empty() {
                    obj.insert("agent".to_string(), json!(agent));
                }
                if let Some(m) = parsed_model {
                    let mut m_obj = serde_json::Map::new();
                    m_obj.insert("providerID".to_string(), json!(m.provider_id));
                    m_obj.insert("id".to_string(), json!(m.id));
                    if let Some(v) = m.variant {
                        m_obj.insert("variant".to_string(), json!(v));
                    }
                    obj.insert("model".to_string(), Value::Object(m_obj));
                }
            }

            let session_resp =
                match run_opencode_api(&opencode_bin, "post", "/api/session", Some(&session_body)) {
                    Ok(v) => v,
                    Err(e) => return json!({ "ok": false, "error": e }),
                };

            let Some(new_id) = session_resp
                .pointer("/data/id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
            else {
                return json!({
                    "ok": false,
                    "error": format!("OpenCode /api/session did not return data.id: {session_resp}")
                });
            };
            save_reused_session_id(&cache_path, &working_dir, &new_id);
            new_id
        }
    };

    let mut prompt_body = json!({ "text": full_prompt });
    if !skills.is_empty() {
        let skill_objs: Vec<Value> = skills.iter().map(|id| json!({ "id": id })).collect();
        if let Some(obj) = prompt_body.as_object_mut() {
            obj.insert("skills".to_string(), Value::Array(skill_objs));
        }
    }
    let prompt_path = format!("/api/session/{session_id}/prompt");
    if let Err(e) = run_opencode_api(&opencode_bin, "post", &prompt_path, Some(&prompt_body)) {
        return json!({
            "ok": false,
            "sessionId": session_id,
            "error": e,
        });
    }

    if !show_in_session_list {
        let patch_path = format!("/api/session/{session_id}");
        if let Err(e) = run_opencode_api(
            &opencode_bin,
            "patch",
            &patch_path,
            Some(&json!({ "archived": true })),
        ) {
            append_log(&format!(
                "Warning: failed to archive session {session_id}: {e}"
            ));
        }
    }

    append_log(&format!(
        "Dispatched session={session_id} reused={reused} visible={show_in_session_list} title={title:?} url={:?}",
        req.url
    ));

    if notify_on_start {
        let state_word = if reused { "Queued in reused" } else { "Started" };
        send_desktop_notification(
            "chrome-san -> OpenCode",
            &format!("{state_word}: {}\nSession: {}", truncate_chars(&title, 60), session_id),
            "normal",
        );
    }

    if notify_on_complete {
        spawn_completion_waiter(&session_id, &title, cfg.wait_timeout_secs);
    }

    json!({
        "ok": true,
        "backend": "opencode",
        "sessionId": session_id,
        "reused": reused,
        "title": title,
        "workingDir": working_dir,
        "showInSessionList": show_in_session_list,
    })
}

fn invoke_custom_backend(
    req: &NativeRequest,
    custom_command: &str,
    working_dir: &str,
    title: &str,
    full_prompt: &str,
    notify_on_start: bool,
    timeout_secs: u64,
) -> Value {
    let dir = Path::new("/tmp/opencode");
    if let Err(e) = fs::create_dir_all(dir) {
        return json!({ "ok": false, "error": format!("Failed to create /tmp/opencode: {e}") });
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let prompt_file = dir.join(format!("chrome-san-prompt-{ts}.md"));
    let payload_file = dir.join(format!("chrome-san-payload-{ts}.json"));

    if let Err(e) = fs::write(&prompt_file, full_prompt) {
        return json!({ "ok": false, "error": format!("Failed to write prompt file: {e}") });
    }
    if let Ok(req_json) = serde_json::to_string_pretty(req) {
        let _ = fs::write(&payload_file, req_json);
    }

    let log_file = OpenOptions::new().create(true).append(true).open(LOG_PATH);
    let (stdout_cfg, stderr_cfg) = match log_file {
        Ok(f) => {
            let f2 = f.try_clone().ok();
            (
                Stdio::from(f),
                f2.map(Stdio::from).unwrap_or_else(Stdio::null),
            )
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    };

    let wrapped = format!(
        "timeout {}s nice -n 19 ionice -c3 sh -c \"$CHROME_SAN_CUSTOM_CMD\" < \"$CHROME_SAN_PROMPT_FILE\"",
        timeout_secs.max(10)
    );
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(wrapped)
        .current_dir(working_dir)
        .env("PATH", augmented_path())
        .env("CHROME_SAN_CUSTOM_CMD", custom_command)
        .env("CHROME_SAN_PROMPT_FILE", &prompt_file)
        .env("CHROME_SAN_PAYLOAD_FILE", &payload_file)
        .env("CHROME_SAN_URL", &req.url)
        .env("CHROME_SAN_TITLE", &req.page_title)
        .env("CHROME_SAN_WORKDIR", working_dir)
        .stdin(Stdio::null())
        .stdout(stdout_cfg)
        .stderr(stderr_cfg);
    unsafe {
        cmd.pre_exec(|| {
            libc_setsid();
            Ok(())
        });
    }

    match cmd.spawn() {
        Ok(child) => {
            let pid = child.id();
            append_log(&format!(
                "Dispatched custom backend pid={pid} cmd={custom_command:?} prompt_file={}",
                prompt_file.display()
            ));
            if notify_on_start {
                send_desktop_notification(
                    "chrome-san -> Custom AI",
                    &format!("Started (PID {pid}): {}", truncate_chars(title, 60)),
                    "normal",
                );
            }
            json!({
                "ok": true,
                "backend": "custom",
                "pid": pid,
                "title": title,
                "promptFile": prompt_file.to_string_lossy(),
                "workingDir": working_dir,
            })
        }
        Err(e) => json!({
            "ok": false,
            "error": format!("Failed to spawn custom backend: {e}")
        }),
    }
}

fn run_wait_watcher(session_id: &str, title: &str, timeout_secs: u64) -> i32 {
    let Ok(opencode_bin) = find_opencode_bin() else {
        append_log(&format!("wait watcher: opencode binary missing for {session_id}"));
        return 1;
    };

    let wait_endpoint = format!("/api/experimental/session/{session_id}/wait");
    let wait_out = Command::new("timeout")
        .env("PATH", augmented_path())
        .arg(format!("{}s", timeout_secs.max(10)))
        .arg(&opencode_bin)
        .args(["api", "post", &wait_endpoint, "--data", "{}"])
        .output();

    match wait_out {
        Ok(out) if !out.status.success() => {
            let code = out.status.code().unwrap_or(-1);
            let msg = if code == 124 {
                format!("Timed out waiting after {timeout_secs}s (check OpenCode Desktop)")
            } else {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                format!("Wait failed (exit {code}): {err}")
            };
            append_log(&format!("wait watcher session={session_id}: {msg}"));
            send_desktop_notification("chrome-san: Session still running / wait error", &msg, "normal");
            return 1;
        }
        Err(e) => {
            append_log(&format!("wait watcher failed to spawn timeout: {e}"));
            return 1;
        }
        Ok(_) => {}
    }

    let msg_endpoint = format!("/api/session/{session_id}/message?limit=6&order=desc");
    match run_opencode_api(&opencode_bin, "get", &msg_endpoint, None) {
        Ok(val) => {
            let summary = extract_assistant_summary(&val)
                .unwrap_or_else(|| format!("Completed: {title} ({session_id})"));
            append_log(&format!("Completed session={session_id}: {summary}"));
            send_desktop_notification(
                &format!("chrome-san done: {}", truncate_chars(title, 48)),
                &truncate_chars(&summary, 240),
                "normal",
            );
            0
        }
        Err(e) => {
            append_log(&format!("Completed session={session_id}, failed fetching reply: {e}"));
            send_desktop_notification(
                &format!("chrome-san finished: {}", truncate_chars(title, 48)),
                &format!("Session {session_id} finished (check OpenCode Desktop)."),
                "normal",
            );
            0
        }
    }
}

fn extract_assistant_summary(messages_resp: &Value) -> Option<String> {
    let items = messages_resp.get("data")?.as_array()?;
    for item in items {
        if item.get("type").and_then(|v| v.as_str()) != Some("assistant") {
            continue;
        }
        if let Some(err) = item.get("error") {
            if !err.is_null() {
                return Some(format!("Error: {err}"));
            }
        }
        if let Some(parts) = item.get("content").and_then(|v| v.as_array()) {
            let texts: Vec<&str> = parts
                .iter()
                .filter(|p| p.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect();
            if !texts.is_empty() {
                return Some(texts.join("\n"));
            }
        }
    }
    None
}

fn read_native_message<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(format!("Failed reading message length: {e}")),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_NATIVE_MSG_BYTES {
        return Err(format!("Native message length {len} exceeds maximum {MAX_NATIVE_MSG_BYTES}"));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| format!("Failed reading {len} payload bytes: {e}"))?;
    Ok(Some(payload))
}

fn write_native_message<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| format!("Failed serializing response: {e}"))?;
    let len: u32 = bytes
        .len()
        .try_into()
        .map_err(|_| "Response exceeds u32 max length".to_string())?;
    writer
        .write_all(&len.to_le_bytes())
        .map_err(|e| format!("Failed writing response length: {e}"))?;
    writer
        .write_all(&bytes)
        .map_err(|e| format!("Failed writing response bytes: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("Failed flushing response: {e}"))?;
    Ok(())
}

fn handle_save_config(req: NativeRequest) -> Value {
    let Some(cfg) = req.config else {
        return json!({
            "ok": false,
            "error": "Missing `config` object for saveConfig."
        });
    };
    let path = config_file_path();
    match save_config_to_path(&path, &cfg) {
        Ok(()) => json!({
            "ok": true,
            "configPath": path.to_string_lossy(),
            "config": cfg,
        }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn dispatch_request(req: NativeRequest, shift_held_at_start: bool) -> Value {
    match req.action.as_str() {
        "ping" => handle_ping(),
        "probeShift" => json!({ "ok": true, "shift": shift_held_at_start }),
        "saveConfig" => handle_save_config(req),
        "" | "invoke" => handle_invoke(req, shift_held_at_start),
        other => json!({
            "ok": false,
            "error": format!("Unknown action `{other}`")
        }),
    }
}

fn main() {
    let shift_held_at_start = is_x11_shift_pressed();
    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--ping") {
        let res = handle_ping();
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        std::process::exit(if res.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            0
        } else {
            1
        });
    }

    if let Some(pos) = args.iter().position(|a| a == "--test-invoke-json") {
        let Some(path) = args.get(pos + 1) else {
            eprintln!("Usage: chrome-san-host --test-invoke-json <file.json>");
            std::process::exit(2);
        };
        let raw = fs::read_to_string(path).expect("failed to read JSON file");
        let req: NativeRequest = serde_json::from_str(&raw).expect("invalid request JSON");
        let res = dispatch_request(req, false);
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        std::process::exit(if res.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            0
        } else {
            1
        });
    }

    if let Some(pos) = args.iter().position(|a| a == "--wait") {
        let Some(session_id) = args.get(pos + 1) else {
            std::process::exit(2);
        };
        let title = args
            .iter()
            .position(|a| a == "--title")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .unwrap_or("Saved note");
        let timeout_secs = args
            .iter()
            .position(|a| a == "--timeout-secs")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(DEFAULT_WAIT_TIMEOUT_SECS);
        std::process::exit(run_wait_watcher(session_id, title, timeout_secs));
    }

    // Standard Chrome Native Messaging loop (reads 1 message or until EOF).
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();

    match read_native_message(&mut reader) {
        Ok(Some(bytes)) => {
            let response = match serde_json::from_slice::<NativeRequest>(&bytes) {
                Ok(req) => dispatch_request(req, shift_held_at_start),
                Err(e) => json!({
                    "ok": false,
                    "error": format!("Invalid JSON request from Chrome: {e}")
                }),
            };
            if let Err(e) = write_native_message(&mut writer, &response) {
                append_log(&format!("write_native_message error: {e}"));
                std::process::exit(1);
            }
        }
        Ok(None) => {}
        Err(e) => {
            append_log(&format!("read_native_message error: {e}"));
            let _ = write_native_message(
                &mut writer,
                &json!({ "ok": false, "error": e }),
            );
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_native_message_roundtrip() {
        let val = json!({"ok": true, "msg": "नमस्ते"});
        let mut buf = Vec::new();
        write_native_message(&mut buf, &val).unwrap();
        let mut cursor = Cursor::new(buf);
        let raw = read_native_message(&mut cursor).unwrap().unwrap();
        let parsed: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed, val);
        assert!(read_native_message(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn test_parse_model_ref() {
        assert_eq!(parse_model_ref("").unwrap(), None);
        assert_eq!(
            parse_model_ref("google/antigravity-gemini-4-hydrogen-xhigh").unwrap(),
            Some(ParsedModel {
                provider_id: "google".to_string(),
                id: "antigravity-gemini-4-hydrogen-xhigh".to_string(),
                variant: None,
            })
        );
        assert_eq!(
            parse_model_ref("opencode/muse-spark-1.3-contributor-free#xhigh").unwrap(),
            Some(ParsedModel {
                provider_id: "opencode".to_string(),
                id: "muse-spark-1.3-contributor-free".to_string(),
                variant: Some("xhigh".to_string()),
            })
        );
        assert!(parse_model_ref("just-a-model").is_err());
    }

    #[test]
    fn test_build_prompt_markdown_includes_source_and_selection() {
        let req = NativeRequest {
            selection_text: "Line 1\nLine 2".to_string(),
            selection_html: "<p>Line 1<br>Line 2</p>".to_string(),
            url: "https://example.com/article".to_string(),
            canonical_url: "https://example.com/canonical".to_string(),
            page_title: "Example Article".to_string(),
            profile_label: "vvasuki".to_string(),
            profile_email: "vvasuki@example.com".to_string(),
            ..Default::default()
        };
        let md = build_prompt_markdown(&req, DEFAULT_PROMPT, "Keep title concise.", None);
        assert!(md.contains(DEFAULT_PROMPT));
        assert!(md.contains("https://example.com/article"));
        assert!(md.contains("https://example.com/canonical"));
        assert!(md.contains("vvasuki (vvasuki@example.com)"));
        assert!(md.contains("Line 1\nLine 2"));
        assert!(md.contains("<p>Line 1<br>Line 2</p>"));
        assert!(md.contains("Keep title concise."));
        assert!(!md.contains("Notes & Conventions"));
    }

    #[test]
    fn test_build_prompt_markdown_link_only() {
        let req = NativeRequest {
            link_url: "https://example.com/linked-post".to_string(),
            link_text: "Interesting Essay".to_string(),
            url: "https://example.com/index".to_string(),
            page_title: "Index Page".to_string(),
            ..Default::default()
        };
        assert_eq!(build_session_title(&req), "chrome-san: Interesting Essay");
        let md = build_prompt_markdown(&req, DEFAULT_PROMPT, "", None);
        assert!(md.contains("**Target Link URL:** https://example.com/linked-post"));
        assert!(md.contains("**Link Text:** Interesting Essay"));
        assert!(md.contains("**Referrer Page URL:** https://example.com/index"));
        assert!(md.contains("fetch/inspect the Target Link URL"));
    }

    #[test]
    fn test_parse_skills() {
        assert!(parse_skills("").is_empty());
        assert_eq!(parse_skills("url-note-saving"), vec!["url-note-saving"]);
        assert_eq!(
            parse_skills(" url-note-saving , website "),
            vec!["url-note-saving", "website"]
        );
    }

    #[test]
    fn test_extract_assistant_summary() {
        let sample = json!({
            "data": [
                {
                    "type": "user",
                    "content": [{"type": "text", "text": "ignored"}]
                },
                {
                    "type": "assistant",
                    "content": [
                        {"type": "tool", "name": "write"},
                        {"type": "text", "text": "Saved to notes/content/test.md"}
                    ]
                }
            ]
        });
        assert_eq!(
            extract_assistant_summary(&sample).as_deref(),
            Some("Saved to notes/content/test.md")
        );
    }

    #[test]
    fn test_truncate_unicode_safe() {
        let s = "संस्कृतम् अतीव मधुरम् अस्ति";
        let t = truncate_chars(s, 10);
        assert!(t.ends_with('…'));
        assert_eq!(t.chars().count(), 10);
    }

    #[test]
    fn test_is_session_reusable() {
        let active = json!({ "data": { "id": "ses_1", "time": { "created": 1 } } });
        let archived = json!({ "data": { "id": "ses_2", "time": { "archived": 123 } } });
        assert!(is_session_reusable(&active, true));
        assert!(!is_session_reusable(&archived, true));
        assert!(is_session_reusable(&archived, false));
        assert!(!is_session_reusable(&json!({}), true));
    }

    #[test]
    fn test_reused_session_cache_roundtrip() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("chrome_san_cache_test_{ts}.json"));
        save_reused_session_id(&path, "/home/vvasuki/gitland", "ses_abc");
        let map = load_reused_sessions_map(&path);
        assert_eq!(map.get("/home/vvasuki/gitland").map(String::as_str), Some("ses_abc"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_config_roundtrip() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("chrome_san_cfg_test_{ts}.json"));
        let mut cfg = HostConfig::default();
        cfg.skill = "custom-skill".to_string();
        cfg.show_in_session_list = false;
        save_config_to_path(&path, &cfg).unwrap();
        let loaded = load_config_from_path(&path);
        assert_eq!(loaded.skill, "custom-skill");
        assert!(!loaded.show_in_session_list);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_x11_shift_query_does_not_panic() {
        let _ = is_x11_shift_pressed();
    }
}
