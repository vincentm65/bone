mod common;

use std::path::Path;

use common::*;
use serde_json::{Value, json};

fn files(dir: &Path, suffix: &str) -> Vec<std::path::PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(suffix))
        .collect();
    found.sort();
    found
}

#[test]
fn bone_debug_http_saves_each_request_and_its_raw_response() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, and no runtime thread exists yet, so
    // nothing reads the environment while it changes.
    unsafe { std::env::set_var("BONE_DEBUG_HTTP", dir.path()) };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        let server = serve(vec![
            Reply::sse_raw(stream),
            Reply::status(400, "bad request body\n"),
        ])
        .await;
        let (ok, _) = run(config(&server.url, "completions", json!({})), &[user("hi")], &[]).await;
        ok.unwrap();
        let (err, _) = run(config(&server.url, "completions", json!({})), &[user("hi")], &[]).await;
        err.unwrap_err();

        let requests = files(dir.path(), ".request.json");
        let responses = files(dir.path(), ".response");
        assert_eq!(requests.len(), 2);
        assert_eq!(responses.len(), 2);
        for request in &requests {
            let saved: Value = serde_json::from_slice(&std::fs::read(request).unwrap()).unwrap();
            assert_eq!(saved["url"], format!("{}/chat/completions", server.url));
            assert_eq!(saved["body"]["model"], "m");
            assert_eq!(saved["body"]["messages"][0]["content"], "hi");
        }
        let mut texts: Vec<String> = responses
            .iter()
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        texts.sort();
        assert!(texts.contains(&stream.to_owned()), "{texts:?}");
        assert!(
            texts.contains(&"HTTP 400 Bad Request\nbad request body\n\n".to_owned()),
            "{texts:?}"
        );
    });
}
