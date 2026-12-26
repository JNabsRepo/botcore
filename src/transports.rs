//! Optional short-lived transports. The OS owner provisions a local binding
//! outside the project. Stdio authority belongs to the launching process. HTTP
//! also requires an independent random token. Neither accepts owner identity.
use crate::{Core, registry};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|n| n.as_secs())
        .map_err(|_| "CLOCK".into())
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Session {
    grant: String,
    expires: u64,
    #[cfg(feature = "http")]
    bearer_hash: String,
    #[cfg(feature = "http")]
    port: u16,
}

impl Session {
    fn load(root: &Path, mode: &str) -> Result<Self, String> {
        let path = match mode {
            "--mcp" => root.join("transport-mcp.json"),
            "--http" => root.join("transport-http.json"),
            _ => return Err("PROFILE_UNAVAILABLE".into()),
        };
        if !cfg!(unix) {
            return Err("PROFILE_UNAVAILABLE".into());
        }
        let fail = "BINDING_REQUIRED";
        let meta = fs::symlink_metadata(&path).map_err(|_| fail)?;
        if !meta.is_file() || meta.len() > 4096 {
            return Err(fail.into());
        }
        let file = fs::File::open(path).map_err(|_| fail)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let dir = fs::symlink_metadata(root).map_err(|_| fail)?;
            let opened = file.metadata().map_err(|_| fail)?;
            if !dir.is_dir()
                || dir.mode() & 0o077 != 0
                || opened.uid() != dir.uid()
                || opened.mode() & 0o077 != 0
                || opened.nlink() != 1
                || opened.dev() != meta.dev()
                || opened.ino() != meta.ino()
            {
                return Err("FORBIDDEN".into());
            }
        }
        let mut raw = vec![];
        file.take(4097).read_to_end(&mut raw).map_err(|_| fail)?;
        if raw.len() > 4096 {
            return Err(fail.into());
        }
        let v = registry::parse(&raw)?;
        let grant = v["grant"]
            .as_str()
            .filter(|s| registry::valid_id(s) && *s != "owner")
            .ok_or(fail)?
            .to_owned();
        let expires = v["expires"].as_u64().ok_or(fail)?;
        let start = now()?;
        if expires <= start || expires - start > 600 {
            return Err("SESSION_EXPIRED".into());
        }
        let count = v.as_object().ok_or(fail)?.len();
        if count != if mode == "--http" { 4 } else { 2 } {
            return Err(fail.into());
        }
        #[cfg(feature = "http")]
        let (bearer_hash, port) = if mode == "--http" {
            let hash = v["bearer_sha256"]
                .as_str()
                .filter(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .ok_or(fail)?;
            let port = u16::try_from(v["port"].as_u64().ok_or(fail)?).map_err(|_| fail)?;
            if port != 0 && port < 1024 {
                return Err("FORBIDDEN".into());
            }
            (hash.to_owned(), port)
        } else {
            (String::new(), 0)
        };
        Ok(Self {
            grant,
            expires,
            #[cfg(feature = "http")]
            bearer_hash,
            #[cfg(feature = "http")]
            port,
        })
    }
    fn current(&self, root: &Path, mode: &str) -> bool {
        Self::load(root, mode).as_ref() == Ok(self)
    }
    fn call(&self, root: &Path, mode: &str, op: &str, request: Value) -> Value {
        if !self.current(root, mode) || request.get("grant").is_some_and(|g| g != &self.grant) {
            return crate::reject(
                &json!({"op":op,"request_id":request["request_id"]}),
                "FORBIDDEN",
            );
        }
        Core::restricted(root, &self.grant).call(op, request)
    }
}

pub fn run(root: &Path, mode: &str) -> Result<(), String> {
    let session = Session::load(root, mode)?;
    let test =
        json!({"api":1,"op":"access.inspect","request_id":"check","grant":session.grant,"args":{}});
    if session.call(root, mode, "access.inspect", test)["status"] != "ok" {
        return Err("FORBIDDEN".into());
    }
    match mode {
        #[cfg(feature = "mcp")]
        "--mcp" => mcp::serve(root, &session),
        #[cfg(feature = "http")]
        "--http" => http::serve(root, &session),
        _ => Err("PROFILE_UNAVAILABLE".into()),
    }
}

#[cfg(feature = "http")]
mod http {
    use super::*;
    use std::{
        collections::BTreeMap,
        net::{Ipv4Addr, TcpListener, TcpStream},
        time::{Duration, Instant},
    };

    fn response_code(v: &Value) -> u16 {
        match v["status"].as_str() {
            Some("ok" | "partial") => 200,
            Some("accepted") => 202,
            _ => match v["error"]["code"].as_str().unwrap_or_default() {
                "UNAUTHENTICATED" => 401,
                "FORBIDDEN" | "REVIEW_REQUIRED" | "GRANT_REVOKED" | "SESSION_EXPIRED" => 403,
                "NOT_FOUND" | "UNKNOWN_OPERATION" | "UNKNOWN_RESOURCE" => 404,
                "STALE_REV" | "KEY_REUSED" | "PLAN_EXPIRED" | "BUSY" | "INTEGRITY"
                | "IDENTITY_CONFLICT" | "ACK_UNKNOWN" => 409,
                "CURSOR_EXPIRED" => 410,
                "INVALID_RANGE" | "UNSUPPORTED_VERSION" => 422,
                "QUOTA" => 429,
                "PROFILE_UNAVAILABLE" => 501,
                "STORE_UNAVAILABLE" => 503,
                "DEADLINE" => 504,
                _ => 400,
            },
        }
    }
    // Deliberately single-frame HTTP/1.1: no cookies, browser ambient authority,
    // chunking, proxies, method override, upgrades, redirects or keep-alive.
    fn head<'a>(raw: &'a [u8], port: u16, s: &Session) -> Result<(&'a str, usize), u16> {
        if !raw.is_ascii() {
            return Err(400);
        }
        let mut lines = std::str::from_utf8(raw)
            .map_err(|_| 400u16)?
            .strip_suffix("\r\n\r\n")
            .ok_or(400u16)?
            .split("\r\n");
        let path = lines
            .next()
            .and_then(|l| l.strip_prefix("POST "))
            .and_then(|l| l.strip_suffix(" HTTP/1.1"))
            .ok_or(400u16)?;
        let mut headers = BTreeMap::new();
        for line in lines {
            let (name, value) = line.split_once(':').ok_or(400u16)?;
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || value.bytes().any(|b| b.is_ascii_control())
            {
                return Err(400);
            }
            let key = name.to_ascii_lowercase();
            if matches!(key.as_str(), "origin" | "cookie" | "referer" | "forwarded")
                || key.starts_with("sec-fetch-")
                || key.starts_with("x-forwarded-")
            {
                return Err(403);
            }
            if !matches!(
                key.as_str(),
                "host"
                    | "content-length"
                    | "authorization"
                    | "content-type"
                    | "accept"
                    | "user-agent"
                    | "connection"
                    | "accept-encoding"
            ) {
                return Err(400);
            }
            if headers.insert(key, value.trim()).is_some() {
                return Err(400);
            }
        }
        if headers.get("host").copied() != Some(format!("127.0.0.1:{port}").as_str()) {
            return Err(403);
        }
        let token = headers
            .get("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(401u16)?;
        if token.len() < 32
            || token.len() > 256
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(401);
        }
        let digest = crate::hash(token.as_bytes());
        if digest.len() != 64
            || digest
                .bytes()
                .zip(s.bearer_hash.bytes())
                .fold(0u8, |r, (a, b)| r | (a ^ b))
                != 0
        {
            return Err(401);
        }
        if headers.get("content-type") != Some(&"application/json") {
            return Err(415);
        }
        let n = headers.get("content-length").ok_or(411u16)?;
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            return Err(400);
        }
        let len = n.parse::<usize>().map_err(|_| 400u16)?;
        if len > registry::LIMIT {
            return Err(413);
        }
        Ok((path, len))
    }
    fn process(
        stream: &mut TcpStream,
        root: &Path,
        s: &Session,
        port: u16,
    ) -> Result<(u16, Value), u16> {
        let end = Instant::now() + Duration::from_secs(5);
        let mut head_bytes = vec![];
        let mut chunk = [0u8; 2048];
        let header_end = loop {
            stream
                .set_read_timeout(Some(
                    end.checked_duration_since(Instant::now()).ok_or(408u16)?,
                ))
                .map_err(|_| 408u16)?;
            let n = stream.read(&mut chunk).map_err(|_| 408u16)?;
            if n == 0 {
                return Err(400);
            }
            head_bytes.extend_from_slice(&chunk[..n]);
            if let Some(pos) = head_bytes.windows(4).position(|x| x == b"\r\n\r\n") {
                break pos + 4;
            }
            if head_bytes.len() >= 8192 {
                return Err(431);
            }
        };
        if header_end > 8192 {
            return Err(431);
        }
        let (path, len) = head(&head_bytes[..header_end], port, s)?;
        let entry = registry::by_path(path).ok_or(404u16)?;
        let mut body = Vec::with_capacity(len);
        body.extend_from_slice(&head_bytes[header_end..]);
        if body.len() > len {
            return Err(400);
        }
        while body.len() < len {
            stream
                .set_read_timeout(Some(
                    end.checked_duration_since(Instant::now()).ok_or(408u16)?,
                ))
                .map_err(|_| 408u16)?;
            let n = stream.read(&mut chunk).map_err(|_| 408u16)?;
            if n == 0 || body.len() + n > len {
                return Err(400);
            }
            body.extend_from_slice(&chunk[..n])
        }
        let req = match registry::parse(&body) {
            Ok(req) => req,
            // Same 400 as before. When the decoder can tell why, say so.
            Err(_) => {
                return match crate::guides::malformed_error(&body) {
                    Some(e) => Ok((400, json!({"transport_error":400,"error":e}))),
                    None => Err(400),
                };
            }
        };
        let result = s.call(root, "--http", entry.op, req);
        Ok((response_code(&result), result))
    }
    fn reply(stream: &mut TcpStream, code: u16, result: Value) -> std::io::Result<()> {
        let raw = serde_json::to_vec(&result)?;
        if raw.len() > registry::LIMIT {
            return reply(
                stream,
                503,
                json!({"error":{"code":"RESPONSE_TOO_LARGE","retry":"receipt-first"}}),
            );
        }
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        write!(
            stream,
            "HTTP/1.1 {code} BotCore\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
            raw.len()
        )?;
        stream.write_all(&raw)
    }
    pub(super) fn serve(root: &Path, s: &Session) -> Result<(), String> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, s.port)).map_err(|_| "BIND_FAILED")?;
        listener.set_nonblocking(true).map_err(|_| "BIND_FAILED")?;
        let port = listener.local_addr().map_err(|_| "BIND_FAILED")?.port();
        eprintln!("Bot Core HTTP 127.0.0.1:{port}");
        while s.current(root, "--http") {
            match listener.accept() {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(8));
                }
                Err(_) => return Err("LISTENER".into()),
                Ok((mut stream, addr)) => {
                    if !addr.ip().is_loopback() || stream.set_nonblocking(false).is_err() {
                        continue;
                    }
                    let (code, result) = process(&mut stream, root, s, port)
                        .unwrap_or_else(|code| (code, json!({"transport_error":code})));
                    let _ = reply(&mut stream, code, result);
                }
            }
        }
        Ok(())
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        fn session() -> (Session, String) {
            let token = "f".repeat(64);
            (
                Session {
                    port: 9001,
                    expires: 1000,
                    bearer_hash: crate::hash(token.as_bytes()),
                    grant: "read".into(),
                },
                token,
            )
        }
        #[test]
        fn fixed_host_and_no_ambient_browser_auth() {
            let (session, token) = session();
            let raw = format!(
                "POST /v1/project.list HTTP/1.1\r\nHost: 127.0.0.1:9001\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 3\r\n\r\n"
            );
            assert_eq!(
                head(raw.as_bytes(), 9001, &session),
                Ok(("/v1/project.list", 3))
            );
            for altered in [
                raw.replace(&token, "wrong"),
                raw.replace("127.0.0.1", "localhost"),
                raw.replace("Host:", "Cookie: demo\r\nHost:"),
                raw.replace("Host:", "Origin: null\r\nHost:"),
                raw.replace("Host:", "Transfer-Encoding: chunked\r\nHost:"),
                raw.replace("Host:", "Content-Length: 2\r\nHost:"),
            ] {
                assert!(head(altered.as_bytes(), 9001, &session).is_err())
            }
        }
    }
}

#[cfg(feature = "mcp")]
mod mcp {
    use super::*;
    use std::io::BufRead;
    const VERSION: &str = "2025-11-25";
    #[derive(Debug, Default, PartialEq, Eq)]
    enum Phase {
        #[default]
        New,
        Ready,
        Active,
    }
    fn error(id: &Value, code: i32, message: &str) -> Value {
        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
    }
    fn success(id: &Value, result: Value) -> Value {
        json!({"jsonrpc":"2.0","id":id,"result":result})
    }
    fn tools(params: &Value, allowed: &[&registry::Entry]) -> Result<Value, String> {
        let start = match params.get("cursor") {
            None => 0,
            Some(c) => c
                .as_str()
                .and_then(|c| c.strip_prefix("page-"))
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| *n < allowed.len() && *n % 10 == 0)
                .ok_or("cursor")?,
        };
        let slice = &allowed[start..(start + 10).min(allowed.len())];
        let items=slice.iter().map(|e|json!({"name":e.tool,"description":e.summary,"inputSchema":registry::request_schema(e),"outputSchema":registry::response_schema(e),"annotations":{"readOnlyHint":!e.durable() && e.op != "package.invoke","openWorldHint":false}})).collect::<Vec<_>>();
        let mut result = json!({"tools":items});
        if start + 10 < allowed.len() {
            result["nextCursor"] = json!(format!("page-{}", start + 10))
        }
        Ok(result)
    }
    impl Phase {
        fn rpc(&mut self, root: &Path, s: &Session, msg: &Value) -> Option<Value> {
            let id = &msg["id"];
            if msg["jsonrpc"] != "2.0"
                || !msg["method"].is_string()
                || msg
                    .get("id")
                    .is_some_and(|i| !(i.is_string() || i.is_i64()))
            {
                return Some(error(&Value::Null, -32600, "Invalid request"));
            }
            let method = msg["method"].as_str()?;
            let params = &msg["params"];
            if msg.get("id").is_none() {
                if method == "notifications/initialized" && *self == Phase::Ready {
                    *self = Phase::Active
                }
                return None;
            }
            let bad = || error(id, -32602, "Invalid parameters");
            if id.as_str().is_some_and(|s| s.len() > 256) {
                return Some(error(&Value::Null, -32600, "Invalid request id"));
            }
            Some(match method {
                "initialize" if *self == Phase::New => {
                    if params["protocolVersion"] != VERSION
                        || !params["capabilities"].is_object()
                        || !params["clientInfo"]["name"].is_string()
                        || !params["clientInfo"]["version"].is_string()
                    {
                        return Some(error(
                            id,
                            -32602,
                            "Require protocol 2025-11-25, capabilities and clientInfo",
                        ));
                    }
                    *self = Phase::Ready;
                    success(
                        id,
                        json!({"protocolVersion":VERSION,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"botcore","version":env!("CARGO_PKG_VERSION")}}),
                    )
                }
                "ping" if *self != Phase::New => success(id, json!({})),
                _ if *self != Phase::Active => error(id, -32002, "Initialize first"),
                "tools/list" => {
                    // Resolve on every page. A transport binding can outlive
                    // the underlying grant. Never advertise owner privileges.
                    let access = s.call(root, "--mcp", "access.inspect",
                        json!({"api":1,"op":"access.inspect","request_id":"tools","grant":s.grant,"args":{}}));
                    let Some(operations) = access["result"]["grant"]["operations"].as_array()
                    else {
                        return Some(error(id, -32003, "Grant unavailable"));
                    };
                    let allowed = registry::ENTRIES
                        .iter()
                        .filter(|e| {
                            e.available()
                                && e.delegable()
                                && (e.op.starts_with("system.")
                                    || operations.iter().any(|n| n == e.op))
                        })
                        .collect::<Vec<_>>();
                    tools(params, &allowed)
                        .map(|result| success(id, result))
                        .unwrap_or_else(|_| bad())
                }
                "tools/call" => {
                    let Some(entry) = params["name"].as_str().and_then(registry::by_tool) else {
                        return Some(bad());
                    };
                    let request = &params["arguments"];
                    if !request.is_object() {
                        return Some(bad());
                    }
                    let result = s.call(root, "--mcp", entry.op, request.clone());
                    let failed = !matches!(
                        result["status"].as_str(),
                        Some("ok" | "partial" | "accepted")
                    );
                    let raw = result.to_string();
                    let text = if raw.len() > 32768 {
                        "Read structuredContent or retrieve the permitted record handle."
                    } else {
                        raw.as_str()
                    };
                    success(
                        id,
                        json!({"content":[{"type":"text","text":text}],"structuredContent":result,"isError":failed}),
                    )
                }
                _ => error(id, -32601, "Unknown method"),
            })
        }
    }
    pub(super) fn serve(root: &Path, s: &Session) -> Result<(), String> {
        let mut input = std::io::stdin().lock();
        let mut output = std::io::stdout().lock();
        let mut phase = Phase::New;
        let mut raw = vec![];
        loop {
            raw.clear();
            let n = input
                .by_ref()
                .take(registry::LIMIT as u64 + 1)
                .read_until(b'\n', &mut raw)
                .map_err(|_| "READ")?;
            if n == 0 {
                return Ok(());
            }
            if raw.pop() != Some(b'\n') {
                return Err("FRAME_LIMIT".into());
            }
            if !s.current(root, "--mcp") {
                return Err("SESSION_EXPIRED".into());
            }
            let reply = match registry::parse(&raw) {
                Ok(req) => phase.rpc(root, s, &req),
                Err(_) => {
                    let mut e = error(&Value::Null, -32700, "Parse error");
                    if let Some(data) = crate::guides::malformed_error(&raw) {
                        e["error"]["data"] = data;
                    }
                    Some(e)
                }
            };
            if let Some(reply) = reply {
                let mut bytes = serde_json::to_vec(&reply).map_err(|_| "ENCODING")?;
                if bytes.len() > registry::LIMIT {
                    bytes = error(
                        &reply["id"],
                        -32001,
                        "Response too large. Check receipt or request a smaller page.",
                    )
                    .to_string()
                    .into_bytes();
                }
                bytes.push(b'\n');
                output
                    .write_all(&bytes)
                    .and_then(|_| output.flush())
                    .map_err(|_| "WRITE")?;
            }
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn negotiation_then_exact_catalog() {
            let root = Path::new(".");
            let session = Session {
                grant: "reader".into(),
                expires: 1000,
                #[cfg(feature = "http")]
                bearer_hash: String::new(),
                #[cfg(feature = "http")]
                port: 0,
            };
            let mut p = Phase::New;
            let req = |method: &str, params: Value| json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
            assert_eq!(
                p.rpc(root, &session, &req("tools/list", json!({})))
                    .unwrap()["error"]["code"],
                -32002
            );
            let init = |ver: &str| {
                req(
                    "initialize",
                    json!({"protocolVersion":ver,"capabilities":{},"clientInfo":{"name":"probe","version":"1"}}),
                )
            };
            assert_eq!(
                p.rpc(root, &session, &init("unsupported")).unwrap()["error"]["code"],
                -32602
            );
            assert_eq!(
                p.rpc(root, &session, &init(VERSION)).unwrap()["result"]["protocolVersion"],
                VERSION
            );
            assert_eq!(p, Phase::Ready);
            assert!(
                p.rpc(
                    root,
                    &session,
                    &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
                )
                .is_none()
            );
            assert_eq!(p, Phase::Active);
            assert_eq!(
                p.rpc(root, &session, &req("tools/list", json!({})))
                    .unwrap()["error"]["code"],
                -32003
            );
            // Verify pagination and schema parity for the whole registry.
            // The loopback integration test supplies real narrowed grants.
            let entries = registry::ENTRIES.iter().collect::<Vec<_>>();
            let mut names = vec![];
            let mut params = json!({});
            loop {
                let response = success(&json!(1), tools(&params, &entries).unwrap());
                for item in response["result"]["tools"].as_array().unwrap() {
                    let entry = registry::by_tool(item["name"].as_str().unwrap()).unwrap();
                    assert_eq!(item["inputSchema"], registry::request_schema(entry));
                    assert_eq!(item["outputSchema"], registry::response_schema(entry));
                    names.push(entry.op);
                }
                let Some(next) = response["result"].get("nextCursor") else {
                    break;
                };
                params = json!({"cursor":next});
            }
            assert_eq!(
                names,
                registry::ENTRIES.iter().map(|e| e.op).collect::<Vec<_>>()
            );
            let spoof = req(
                "tools/call",
                json!({"name":"bc_project_list","arguments":{"grant":"owner"}}),
            );
            assert_eq!(
                p.rpc(root, &session, &spoof).unwrap()["result"]["structuredContent"]["error"]["code"],
                "FORBIDDEN"
            );
        }
    }
}
