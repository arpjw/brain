//! Zero-dependency local HTTP web inspector (`brain ui`) bound strictly to `127.0.0.1`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use brain_core::{ConflictId, ConflictStatus, MemoryScope, Result};
use brain_retrieval::{ContextRequest, assemble_context};
use brain_store::BrainStore;
use serde_json::{Value, json};

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>brain — local memory inspector</title>
<style>
  :root { --bg:#0d1117; --card:#161b22; --border:#30363d; --fg:#e6edf3; --muted:#8b949e; --accent:#58a6ff; --ok:#3fb950; --warn:#d29922; --err:#f85149; }
  * { box-sizing:border-box; }
  body { margin:0; font:14px/1.5 -apple-system,BlinkMacSystemFont,Segoe UI,Helvetica,Arial,sans-serif; background:var(--bg); color:var(--fg); }
  header { padding:14px 24px; border-bottom:1px solid var(--border); display:flex; align-items:center; justify-content:space-between; }
  header h1 { margin:0; font-size:16px; letter-spacing:.2px; }
  header span { color:var(--muted); font-size:12px; font-family:ui-monospace,SFMono-Regular,Menlo,monospace; }
  main { max-width:1200px; margin:0 auto; padding:20px 24px; display:grid; grid-template-columns:1fr 1fr; gap:16px; }
  .full { grid-column:1 / -1; }
  .card { background:var(--card); border:1px solid var(--border); border-radius:8px; padding:16px; }
  .card h2 { margin:0 0 12px; font-size:13px; text-transform:uppercase; letter-spacing:.6px; color:var(--muted); }
  .stats { display:grid; grid-template-columns:repeat(5,1fr); gap:12px; }
  .stat { background:var(--bg); border:1px solid var(--border); border-radius:6px; padding:12px; }
  .stat b { display:block; font-size:22px; color:var(--accent); }
  .stat small { color:var(--muted); font-size:11px; }
  .row { padding:10px 0; border-bottom:1px solid var(--border); }
  .row:last-child { border-bottom:none; }
  .pill { display:inline-block; padding:1px 7px; border-radius:10px; font-size:11px; border:1px solid var(--border); color:var(--muted); margin-right:6px; }
  .pill.decision { color:var(--accent); border-color:var(--accent); }
  .pill.negative { color:var(--err); border-color:var(--err); }
  .pill.disputed { color:var(--warn); border-color:var(--warn); }
  button { background:#21262d; color:var(--fg); border:1px solid var(--border); border-radius:6px; padding:4px 10px; cursor:pointer; font-size:12px; }
  button:hover { border-color:var(--accent); }
  input { background:var(--bg); color:var(--fg); border:1px solid var(--border); border-radius:6px; padding:6px 10px; width:100%; font-size:13px; margin-bottom:10px; }
  pre { background:var(--bg); border:1px solid var(--border); border-radius:6px; padding:12px; overflow:auto; max-height:360px; font-size:12px; white-space:pre-wrap; }
  @media (max-width:860px) { main { grid-template-columns:1fr; } .stats { grid-template-columns:repeat(2,1fr); } }
</style>
</head>
<body>
<header>
  <h1>brain — Local Memory Inspector (127.0.0.1)</h1>
  <span id="scope-label">loading...</span>
</header>
<main>
  <section class="card full">
    <h2>Runtime Summary</h2>
    <div class="stats" id="stats"></div>
  </section>
  <section class="card">
    <h2>L0 Hot Cache (Zero-Hop)</h2>
    <div id="cache-list"></div>
  </section>
  <section class="card">
    <h2>Open Conflicts</h2>
    <div id="conflicts-list"></div>
  </section>
  <section class="card">
    <h2>Active Memories</h2>
    <div id="memories-list"></div>
  </section>
  <section class="card">
    <h2>L2 Immutable Event Log (FTS5)</h2>
    <input id="ev-q" placeholder="Search event log (press Enter)..." />
    <div id="events-list"></div>
  </section>
  <section class="card full">
    <h2>Next-Turn Context Preview (&lt;brain_memory_data&gt;)</h2>
    <pre id="context-preview">loading...</pre>
  </section>
</main>
<script src="/ui.js" defer></script>
</body>
</html>
"#;

const UI_JS: &str = r#"
async function refresh() {
  const ov = await (await fetch('/api/overview')).json();
  document.getElementById('scope-label').textContent = ov.scope;
  const s = ov.status;
  document.getElementById('stats').innerHTML = [
    ['Memories', s.total_memories],
    ['L0 Cache', ov.cache.length],
    ['L1 Sessions', ov.sessions.length],
    ['L2 Events', s.events],
    ['Open Conflicts', s.open_conflicts],
  ].map(([k,v]) => `<div class="stat"><b>${esc(v)}</b><small>${k}</small></div>`).join('');

  document.getElementById('cache-list').innerHTML = ov.cache.length
    ? ov.cache.map(c => `<div class="row"><b>${esc(c.key)}</b>: ${esc(c.value)} <button data-invalidate="${esc(c.key)}">Invalidate</button></div>`).join('')
    : '<div class="row" style="color:var(--muted)">No active L0 hot cache entries.</div>';

  document.getElementById('conflicts-list').innerHTML = ov.conflicts.length
    ? ov.conflicts.map(c => `<div class="row"><div>${esc(c.description)}</div><div style="margin-top:6px"><button data-conflict="${esc(c.id)}" data-action="resolve">Resolve</button> <button data-conflict="${esc(c.id)}" data-action="dismiss">Dismiss</button></div></div>`).join('')
    : '<div class="row" style="color:var(--ok)">0 open conflicts.</div>';

  document.getElementById('memories-list').innerHTML = ov.memories.length
    ? ov.memories.map(m => `<div class="row"><span class="pill ${esc(m.kind)}">${esc(m.kind)}</span><span class="pill ${esc(m.status)}">${esc(m.status)}</span><b>${esc(m.title || m.id)}</b><div>${esc(m.content)}</div></div>`).join('')
    : '<div class="row" style="color:var(--muted)">No memories in scope.</div>';

  const ctx = await (await fetch('/api/context')).json();
  document.getElementById('context-preview').textContent = ctx.rendered_text;
  searchEvents('');
}
async function searchEvents(q) {
  const res = await (await fetch('/api/events?q=' + encodeURIComponent(q))).json();
  document.getElementById('events-list').innerHTML = res.length
    ? res.map(e => `<div class="row"><span class="pill">seq ${esc(e.seq)}</span><span class="pill">${esc(e.kind)}</span>${esc(e.snippet || JSON.stringify(e.payload))}</div>`).join('')
    : '<div class="row" style="color:var(--muted)">No matching events.</div>';
}
async function resolveConflict(id, action) {
  await fetch(`/api/conflicts/${encodeURIComponent(id)}/${action}`, { method: 'POST', headers: { 'X-Brain-UI': '1' } });
  refresh();
}
async function invCache(key) {
  await fetch('/api/cache/invalidate?key=' + encodeURIComponent(key), { method: 'POST', headers: { 'X-Brain-UI': '1' } });
  refresh();
}
function esc(s){ return String(s).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c])); }
document.getElementById('cache-list').addEventListener('click', e => {
  const button = e.target.closest('button[data-invalidate]');
  if (button) invCache(button.dataset.invalidate);
});
document.getElementById('conflicts-list').addEventListener('click', e => {
  const button = e.target.closest('button[data-conflict][data-action]');
  if (button) resolveConflict(button.dataset.conflict, button.dataset.action);
});
document.getElementById('ev-q').addEventListener('keydown', e => { if (e.key === 'Enter') searchEvents(e.target.value); });
refresh();
"#;

/// Serve the local-only `brain ui` web inspector on `127.0.0.1:<port>`.
pub fn serve_ui(store: &BrainStore, scope: &MemoryScope, port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let addr = listener.local_addr()?.to_string();
    eprintln!("brain ui listening on http://{addr} (local-only, Ctrl+C to stop)");
    for stream in listener.incoming().flatten() {
        let _ = handle_connection(stream, store, scope, &addr);
    }
    Ok(())
}

/// Dispatch a single HTTP request path/method (exposed for deterministic unit testing).
pub fn dispatch_http(
    method: &str,
    target: &str,
    store: &BrainStore,
    scope: &MemoryScope,
) -> (u16, &'static str, String) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match (method, path) {
        ("GET", "/") => (200, "text/html; charset=utf-8", INDEX_HTML.to_string()),
        ("GET", "/ui.js") => (
            200,
            "application/javascript; charset=utf-8",
            UI_JS.to_string(),
        ),
        ("GET", "/api/overview") => match build_overview_json(store, scope) {
            Ok(v) => (200, "application/json", v.to_string()),
            Err(e) => (
                500,
                "application/json",
                json!({"error": e.to_string()}).to_string(),
            ),
        },
        ("GET", "/api/context") => {
            let req = ContextRequest {
                authorized_scope: scope.clone(),
                query: None,
                task: None,
                relevant_files: Vec::new(),
                preferred_kinds: Vec::new(),
                token_budget: 1800,
                include_checkpoint: true,
                include_handoff: true,
            };
            match assemble_context(store, &req) {
                Ok(pkg) => (
                    200,
                    "application/json",
                    serde_json::to_string(&pkg).unwrap_or_else(|_| "{}".into()),
                ),
                Err(e) => (
                    500,
                    "application/json",
                    json!({"error": e.to_string()}).to_string(),
                ),
            }
        }
        ("GET", "/api/events") => {
            let q = query_param(query, "q").unwrap_or_default();
            let res: Result<Value> = if q.trim().is_empty() {
                store
                    .read_event_window(scope, 1, u64::MAX / 2, None, 25)
                    .map(|r| serde_json::to_value(r).unwrap_or(Value::Array(vec![])))
            } else {
                store
                    .search_events(scope, &q, 25)
                    .map(|r| serde_json::to_value(r).unwrap_or(Value::Array(vec![])))
            };
            match res {
                Ok(v) => (200, "application/json", v.to_string()),
                Err(e) => (
                    500,
                    "application/json",
                    json!({"error": e.to_string()}).to_string(),
                ),
            }
        }
        ("POST", "/api/cache/invalidate") => {
            let key = query_param(query, "key").unwrap_or_default();
            match store.hot_cache_invalidate(scope, &key, None) {
                Ok(changed) => (
                    200,
                    "application/json",
                    json!({"invalidated": changed, "key": key}).to_string(),
                ),
                Err(e) => (
                    400,
                    "application/json",
                    json!({"error": e.to_string()}).to_string(),
                ),
            }
        }
        ("POST", p) if p.starts_with("/api/conflicts/") => {
            let parts: Vec<&str> = p.trim_start_matches("/api/conflicts/").split('/').collect();
            if parts.len() == 2 {
                let status = match parts[1] {
                    "resolve" => Some(ConflictStatus::Resolved),
                    "dismiss" => Some(ConflictStatus::Dismissed),
                    _ => None,
                };
                if let (Ok(cid), Some(st)) = (ConflictId::parse(parts[0]), status) {
                    return match store.resolve_conflict_scoped(&cid, scope, st) {
                        Ok(()) => (200, "application/json", json!({"ok": true}).to_string()),
                        Err(e) => (
                            403,
                            "application/json",
                            json!({"error": e.to_string()}).to_string(),
                        ),
                    };
                }
            }
            (
                400,
                "application/json",
                json!({"error": "invalid conflict route"}).to_string(),
            )
        }
        _ => (
            404,
            "application/json",
            json!({"error": "not found"}).to_string(),
        ),
    }
}

fn build_overview_json(store: &BrainStore, scope: &MemoryScope) -> Result<Value> {
    let status = store.status_summary(Some(scope))?;
    let memories = store.list_memories(scope, false, 40, 0)?;
    let conflicts = store.list_conflicts(scope, true)?;
    let cache = store.hot_cache_list(scope, false, 20)?;
    let sessions = store.list_sessions(scope, None, None, 10)?;
    Ok(json!({
        "scope": scope.canonical_key(),
        "status": status,
        "memories": memories,
        "conflicts": conflicts,
        "cache": cache,
        "sessions": sessions,
    }))
}

const MAX_HTTP_HEAD: usize = 16 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);

/// Validate the HTTP request before any database read or mutation. The browser-facing
/// service is local-only, but hostile websites can still initiate loopback requests.
fn validated_request<'a>(
    head: &'a str,
    authority: &str,
) -> std::result::Result<(&'a str, &'a str), u16> {
    if head.len() > MAX_HTTP_HEAD {
        return Err(413);
    }
    let head = head.strip_suffix("\r\n\r\n").ok_or(400_u16)?;
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().ok_or(400_u16)?.split_ascii_whitespace();
    let method = parts.next().ok_or(400_u16)?;
    let target = parts.next().ok_or(400_u16)?;
    let version = parts.next().ok_or(400_u16)?;
    if !matches!(method, "GET" | "POST")
        || !target.starts_with('/')
        || target.starts_with("//")
        || version != "HTTP/1.1"
        || parts.next().is_some()
    {
        return Err(400);
    }

    let mut host = None;
    let mut origin = None;
    let mut mutation_header = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400_u16)?;
        // Reject whitespace in header names (including obsolete folded headers).
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(400);
        }
        let value = value.trim();
        let slot = if name.eq_ignore_ascii_case("host") {
            Some(&mut host)
        } else if name.eq_ignore_ascii_case("origin") {
            Some(&mut origin)
        } else if name.eq_ignore_ascii_case("x-brain-ui") {
            Some(&mut mutation_header)
        } else {
            None
        };
        if let Some(slot) = slot {
            if slot.replace(value).is_some() {
                return Err(400);
            }
        }
        if name.eq_ignore_ascii_case("sec-fetch-site") && !matches!(value, "same-origin" | "none") {
            return Err(403);
        }
    }

    // A DNS-rebound hostname must never receive private memory responses.
    if host != Some(authority) {
        return Err(403);
    }
    if let Some(origin) = origin {
        if origin != format!("http://{authority}") {
            return Err(403);
        }
    }
    // Cross-origin browser forms cannot send this non-simple header, and CORS
    // preflight requests are rejected. Local CLI callers can use it too.
    if method == "POST" && mutation_header != Some("1") {
        return Err(403);
    }
    Ok((method, target))
}

fn read_http_head(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let deadline = Instant::now() + HTTP_TIMEOUT;
    let mut head = Vec::new();
    let mut buf = [0_u8; 2048];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "HTTP head timeout")
            })?;
        stream.set_read_timeout(Some(remaining))?;
        let read = stream.read(&mut buf)?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "incomplete HTTP head",
            ));
        }
        head.extend_from_slice(&buf[..read]);
        if let Some(end) = head.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            head.truncate(end + 4);
            return Ok(head);
        }
        if head.len() > MAX_HTTP_HEAD {
            return Ok(head);
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    store: &BrainStore,
    scope: &MemoryScope,
    authority: &str,
) -> std::io::Result<()> {
    stream.set_write_timeout(Some(HTTP_TIMEOUT))?;
    let head = read_http_head(&mut stream)?;
    let request = std::str::from_utf8(&head)
        .map_err(|_| 400_u16)
        .and_then(|head| validated_request(head, authority));
    let (status, content_type, body) = match request {
        Ok((method, target)) => dispatch_http(method, target, store, scope),
        Err(status) => (
            status,
            "application/json",
            json!({"error": "invalid or unauthorized HTTP request"}).to_string(),
        ),
    };
    let status_text = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {status_text}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == name {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_rebound_origin_forged_mutations_and_oversized_headers() {
        let authority = "127.0.0.1:7878";
        let get = "GET /api/overview HTTP/1.1\r\nHost: 127.0.0.1:7878\r\n\r\n";
        assert_eq!(
            validated_request(get, authority),
            Ok(("GET", "/api/overview"))
        );
        assert_eq!(
            validated_request(&get.replace(authority, "untrusted.example:7878"), authority),
            Err(403)
        );
        assert_eq!(
            validated_request(
                &get.replace("\r\n\r\n", "\r\nOrigin: https://untrusted.example\r\n\r\n"),
                authority
            ),
            Err(403)
        );
        assert_eq!(
            validated_request(
                &get.replace("\r\n\r\n", "\r\nSec-Fetch-Site: cross-site\r\n\r\n"),
                authority
            ),
            Err(403)
        );
        assert_eq!(
            validated_request(
                &get.replace("\r\n\r\n", "\r\nHost: 127.0.0.1:7878\r\n\r\n"),
                authority
            ),
            Err(400)
        );
        let post = "POST /api/cache/invalidate?key=state HTTP/1.1\r\nHost: 127.0.0.1:7878";
        assert_eq!(
            validated_request(&format!("{post}\r\n\r\n"), authority),
            Err(403)
        );
        assert_eq!(
            validated_request(
                &format!("{post}\r\nOrigin: http://{authority}\r\nX-Brain-UI: 1\r\n\r\n"),
                authority
            ),
            Ok(("POST", "/api/cache/invalidate?key=state"))
        );
        assert_eq!(
            validated_request(
                &format!("{post}\r\nOrigin: https://untrusted.example\r\nX-Brain-UI: 1\r\n\r\n"),
                authority
            ),
            Err(403)
        );
        assert_eq!(
            validated_request(&"x".repeat(MAX_HTTP_HEAD + 1), authority),
            Err(413)
        );
        assert_eq!(
            validated_request("GET / HTTP/1.1\r\n\r\n", authority),
            Err(403)
        );
    }

    #[test]
    fn browser_code_uses_data_attributes_instead_of_inline_handlers() {
        assert!(INDEX_HTML.contains("src=\"/ui.js\""));
        assert!(!INDEX_HTML.contains("onclick="));
        assert!(!UI_JS.contains("onclick="));
        assert!(UI_JS.contains("data-invalidate=\"${esc(c.key)}\""));
        assert!(UI_JS.contains("button.dataset.invalidate"));
        assert!(UI_JS.contains("'X-Brain-UI': '1'"));
    }

    #[test]
    fn ui_http_routes_render_html_overview_context_and_cache_invalidation() {
        let store = BrainStore::open_in_memory().unwrap();
        let scope = MemoryScope::Global;
        store
            .hot_cache_set(&scope, "timezone", "America/Los_Angeles", vec![])
            .unwrap();

        let (code, ct, html) = dispatch_http("GET", "/", &store, &scope);
        assert_eq!(code, 200);
        assert!(ct.contains("text/html"));
        assert!(html.contains("Local Memory Inspector"));
        let (code, ct, js) = dispatch_http("GET", "/ui.js", &store, &scope);
        assert_eq!(code, 200);
        assert!(ct.contains("javascript"));
        assert!(js.contains("function esc"));

        let (code, _, ov_body) = dispatch_http("GET", "/api/overview", &store, &scope);
        assert_eq!(code, 200);
        let ov: Value = serde_json::from_str(&ov_body).unwrap();
        assert_eq!(ov["cache"].as_array().unwrap().len(), 1);

        let (code, _, ctx_body) = dispatch_http("GET", "/api/context", &store, &scope);
        assert_eq!(code, 200);
        assert!(ctx_body.contains("America/Los_Angeles"));

        let (code, _, inv_body) =
            dispatch_http("POST", "/api/cache/invalidate?key=timezone", &store, &scope);
        assert_eq!(code, 200);
        let inv: Value = serde_json::from_str(&inv_body).unwrap();
        assert_eq!(inv["invalidated"], true);
    }
}
