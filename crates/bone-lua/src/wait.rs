use std::time::Duration;

use serde_json::{Value as Json, json};
use tokio::io::AsyncWriteExt;

pub async fn run(spec: Json) -> Result<Json, String> {
    if let Some(cmd) = spec["system"].as_str() {
        return system(cmd, &spec).await;
    }
    if let Some(ms) = spec["sleep"].as_u64() {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        return Ok(json!(true));
    }
    if spec["http"].is_object() {
        return http(&spec["http"]).await;
    }
    Err(format!("unknown wait: {spec}"))
}

async fn system(cmd: &str, spec: &Json) -> Result<Json, String> {
    struct Group(Option<u32>);
    impl Drop for Group {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                crate::sys::kill_tree(pid);
            }
        }
    }
    let mut c = tokio::process::Command::from(crate::sys::shell(cmd, spec["stdin"].is_string()));
    crate::sys::new_group(c.as_std_mut());
    c.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = spec["cwd"].as_str() {
        c.current_dir(cwd);
    }
    let stdin = spec["stdin"].as_str().map(str::to_owned);
    c.stdin(if stdin.is_some() {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    });
    let mut child = c.spawn().map_err(|e| format!("cannot run {cmd:?}: {e}"))?;
    let mut group = Group(child.id());
    if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
        tokio::spawn(async move {
            let _ = pipe.write_all(data.as_bytes()).await;
        });
    }
    let out = child.wait_with_output();
    let out = match spec["timeout"].as_u64() {
        Some(ms) => match tokio::time::timeout(Duration::from_millis(ms), out).await {
            Ok(r) => r,
            Err(_) => return Ok(json!({ "timed_out": true, "stdout": "", "stderr": "" })),
        },
        None => out.await,
    };
    group.0 = None;
    let out = out.map_err(|e| format!("{cmd:?}: {e}"))?;
    Ok(json!({
        "code": out.status.code(),
        "stdout": String::from_utf8_lossy(&out.stdout),
        "stderr": String::from_utf8_lossy(&out.stderr),
    }))
}

pub async fn send(req: &Json) -> Result<(reqwest::Response, Json), String> {
    let url = req["url"].as_str().ok_or("an HTTP request needs a url")?;
    let method = req["method"].as_str().unwrap_or("GET");
    let method = reqwest::Method::from_bytes(method.to_uppercase().as_bytes())
        .map_err(|_| format!("bad HTTP method {method:?}"))?;
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let mut b = CLIENT
        .get_or_init(reqwest::Client::new)
        .request(method, url);
    if let Some(h) = req["headers"].as_object() {
        for (k, v) in h {
            match v {
                Json::Null => {}
                Json::String(s) => b = b.header(k, s),
                v => b = b.header(k, v.to_string()),
            }
        }
    }
    match &req["body"] {
        Json::Null => {}
        Json::String(s) => b = b.body(s.clone()),
        other => b = b.json(other),
    }
    if let Some(ms) = req["timeout"].as_u64() {
        b = b.timeout(Duration::from_millis(ms));
    }
    let res = b.send().await.map_err(|e| format!("{url}: {e}"))?;
    let headers: serde_json::Map<String, Json> = res
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), json!(v.to_str().unwrap_or_default())))
        .collect();
    let meta = json!({ "status": res.status().as_u16(), "headers": headers });
    Ok((res, meta))
}

async fn http(req: &Json) -> Result<Json, String> {
    let (res, mut out) = send(req).await?;
    let url = req["url"].as_str().unwrap_or_default();
    out["body"] = json!(res.text().await.map_err(|e| format!("{url}: {e}"))?);
    Ok(out)
}
