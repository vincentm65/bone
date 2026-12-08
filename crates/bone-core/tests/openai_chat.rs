mod common;

use std::time::{Duration, Instant};

use bone_core::provider::{self, Completion, Delta, ProviderError};
use bone_proto::types::ProviderApi;
use common::*;
use serde_json::{Value, json};

fn stop() -> Value {
    json!({"choices": [{"delta": {}, "finish_reason": "stop"}]})
}

fn done() -> Value {
    json!("[DONE]")
}

fn content(text: &str) -> Value {
    json!({"choices": [{"delta": {"content": text}}]})
}

fn tc(
    index: Option<usize>,
    id: Option<&str>,
    name: Option<&str>,
    arguments: Option<&str>,
) -> Value {
    let mut call = serde_json::Map::new();
    if let Some(index) = index {
        call.insert("index".into(), json!(index));
    }
    if let Some(id) = id {
        call.insert("id".into(), json!(id));
    }
    let mut function = serde_json::Map::new();
    if let Some(name) = name {
        function.insert("name".into(), json!(name));
    }
    if let Some(arguments) = arguments {
        function.insert("arguments".into(), json!(arguments));
    }
    if !function.is_empty() {
        call.insert("function".into(), Value::Object(function));
    }
    json!({"choices": [{"delta": {"tool_calls": [Value::Object(call)]}}]})
}

fn ok_reply() -> Reply {
    Reply::sse(&[content("ok"), stop(), done()])
}

async fn chat(events: &[Value]) -> (Result<Completion, ProviderError>, Vec<Delta>) {
    let server = serve(vec![Reply::sse(events)]).await;
    run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await
}

async fn chat_raw(body: &str) -> Result<Completion, ProviderError> {
    let server = serve(vec![Reply::sse_raw(body)]).await;
    run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await
    .0
}

async fn sent_body(
    extra: Value,
    messages: &[bone_proto::types::ChatMessage],
    tools: bool,
) -> Value {
    let server = serve(vec![ok_reply()]).await;
    let tools = if tools { vec![shell_tool()] } else { vec![] };
    let (result, _) = run(config(&server.url, "completions", extra), messages, &tools).await;
    result.unwrap();
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    seen[0].json()
}

fn img_part(data: &str) -> Value {
    json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{data}")}})
}

fn tool_call_json(id: &str, args: &str) -> Value {
    json!({"id": id, "type": "function", "function": {"name": "shell", "arguments": args}})
}

#[tokio::test]
async fn the_request_body_carries_the_conversation_tools_and_options() {
    let no_usage = json!({"stream_usage": false});
    let image = || image(Some("QUJD"));
    let cases: Vec<(
        &str,
        Value,
        Vec<bone_proto::types::ChatMessage>,
        bool,
        Value,
    )> = vec![
        (
            "a full conversation with tools",
            json!({}),
            vec![
                system("sys"),
                user("hi"),
                assistant("", vec![call("c1", "shell", "{\"command\":\"ls\"}")]),
                tool("c1", "out"),
                assistant("done", vec![]),
                user("next"),
            ],
            true,
            json!({
                "model": "m",
                "stream": true,
                "stream_options": {"include_usage": true},
                "messages": [
                    {"role": "system", "content": "sys"},
                    {"role": "user", "content": "hi"},
                    {"role": "assistant", "content": null,
                     "tool_calls": [tool_call_json("c1", "{\"command\":\"ls\"}")]},
                    {"role": "tool", "tool_call_id": "c1", "content": "out"},
                    {"role": "assistant", "content": "done"},
                    {"role": "user", "content": "next"},
                ],
                "tools": [{"type": "function", "function": {
                    "name": "shell", "description": "run a command",
                    "parameters": {"type": "object"}}}],
            }),
        ),
        (
            "no usage option, no tools, effort set",
            json!({"stream_usage": false, "reasoning_effort": "high"}),
            vec![user("hi")],
            false,
            json!({"model": "m", "stream": true, "reasoning_effort": "high",
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
        (
            "effort default is not sent",
            json!({"stream_usage": false, "reasoning_effort": "default"}),
            vec![user("hi")],
            false,
            json!({"model": "m", "stream": true,
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
        (
            "effort empty is not sent",
            json!({"stream_usage": false, "reasoning_effort": ""}),
            vec![user("hi")],
            false,
            json!({"model": "m", "stream": true,
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
        (
            "empty assistant messages are skipped",
            no_usage.clone(),
            vec![user("a"), assistant("", vec![]), user("b")],
            false,
            json!({"model": "m", "stream": true, "messages": [
                {"role": "user", "content": "a"}, {"role": "user", "content": "b"}]}),
        ),
        (
            "user images become content parts",
            no_usage.clone(),
            vec![
                user_images("look", vec![image()]),
                user_images("", vec![image()]),
            ],
            false,
            json!({"model": "m", "stream": true, "messages": [
                {"role": "user", "content": [{"type": "text", "text": "look"}, img_part("QUJD")]},
                {"role": "user", "content": [img_part("QUJD")]},
            ]}),
        ),
        (
            "tool images follow the whole run of tool results",
            no_usage.clone(),
            vec![
                assistant(
                    "",
                    vec![call("c1", "shell", "{}"), call("c2", "shell", "{}")],
                ),
                tool_images("c1", "shot", vec![image()]),
                tool("c2", "text"),
                user("next"),
            ],
            false,
            json!({"model": "m", "stream": true, "messages": [
                {"role": "assistant", "content": null,
                 "tool_calls": [tool_call_json("c1", "{}"), tool_call_json("c2", "{}")]},
                {"role": "tool", "tool_call_id": "c1", "content": "shot"},
                {"role": "tool", "tool_call_id": "c2", "content": "text"},
                {"role": "user", "content": [
                    {"type": "text", "text": "Images from tool call c1"}, img_part("QUJD")]},
                {"role": "user", "content": "next"},
            ]}),
        ),
        (
            "tool images at the end of the conversation",
            no_usage.clone(),
            vec![
                assistant("", vec![call("c1", "shell", "{}")]),
                tool_images("c1", "shot", vec![image()]),
            ],
            false,
            json!({"model": "m", "stream": true, "messages": [
                {"role": "assistant", "content": null, "tool_calls": [tool_call_json("c1", "{}")]},
                {"role": "tool", "tool_call_id": "c1", "content": "shot"},
                {"role": "user", "content": [
                    {"type": "text", "text": "Images from tool call c1"}, img_part("QUJD")]},
            ]}),
        ),
        (
            "config body merges objects, removes nulls and replaces mismatched shapes",
            json!({"body": {
                "temperature": 0.5,
                "stream": null,
                "stream_options": {"extra": true},
                "model": {"alias": "x"},
            }}),
            vec![user("hi")],
            false,
            json!({"model": {"alias": "x"}, "temperature": 0.5,
                   "stream_options": {"include_usage": true, "extra": true},
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
        (
            "a scalar in the config body replaces an object",
            json!({"body": {"stream_options": 5}}),
            vec![user("hi")],
            false,
            json!({"model": "m", "stream": true, "stream_options": 5,
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
    ];
    for (name, extra, messages, tools, want) in cases {
        assert_eq!(sent_body(extra, &messages, tools).await, want, "{name}");
    }
}

#[tokio::test]
async fn reasoning_is_replayed_only_where_the_model_and_setting_allow() {
    let reasoning_state = |model: &str, field: Option<&str>| Some(state(model, field, vec![]));
    let msg = |c: &str, r: &str, s| assistant_with(c, r, vec![], s);
    let asst = |c: &str, extra: Value| {
        let mut m = json!({"role": "assistant", "content": c});
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        m
    };
    let cases: Vec<(&str, Value, Vec<bone_proto::types::ChatMessage>, Vec<Value>)> = vec![
        (
            "the streamed field of the same model is replayed",
            json!({}),
            vec![msg("a", "why", reasoning_state("m", Some("reasoning")))],
            vec![asst("a", json!({"reasoning": "why"}))],
        ),
        (
            "a state from another model is not replayed",
            json!({}),
            vec![msg("a", "why", reasoning_state("other", Some("reasoning")))],
            vec![asst("a", json!({}))],
        ),
        (
            "replay_reasoning false turns it off",
            json!({"replay_reasoning": false}),
            vec![msg("a", "why", reasoning_state("m", Some("reasoning")))],
            vec![asst("a", json!({}))],
        ),
        (
            "replay_reasoning true falls back to reasoning_content",
            json!({"replay_reasoning": true}),
            vec![msg("a", "why", None)],
            vec![asst("a", json!({"reasoning_content": "why"}))],
        ),
        (
            "replay_reasoning true keeps the streamed field name",
            json!({"replay_reasoning": true}),
            vec![msg("a", "why", reasoning_state("m", Some("reasoning")))],
            vec![asst("a", json!({"reasoning": "why"}))],
        ),
        (
            "a state without a field replays nothing by default",
            json!({}),
            vec![msg("a", "why", reasoning_state("m", None))],
            vec![asst("a", json!({}))],
        ),
        (
            "messages of another model are skipped, the rest are replayed",
            json!({}),
            vec![
                msg("a1", "r1", reasoning_state("m", Some("reasoning"))),
                msg("a2", "r2", reasoning_state("other", Some("reasoning"))),
                msg("a3", "r3", None),
            ],
            vec![
                asst("a1", json!({"reasoning": "r1"})),
                asst("a2", json!({})),
                asst("a3", json!({"reasoning": "r3"})),
            ],
        ),
        (
            "another model's field name is not borrowed when replay is forced",
            json!({"replay_reasoning": true}),
            vec![
                msg("a1", "r1", reasoning_state("other", Some("reasoning"))),
                msg("a2", "r2", None),
            ],
            vec![
                asst("a1", json!({})),
                asst("a2", json!({"reasoning_content": "r2"})),
            ],
        ),
    ];
    for (name, extra, messages, want) in cases {
        let mut extra = extra;
        extra["stream_usage"] = json!(false);
        let body = sent_body(extra, &messages, false).await;
        assert_eq!(body["messages"], Value::Array(want), "{name}");
    }
}

#[tokio::test]
async fn requests_go_to_the_chat_completions_path_with_the_right_headers() {
    let cases: Vec<(&str, Value, Vec<&str>)> = vec![
        ("api key", json!({"api_key": "sk"}), vec!["Bearer sk"]),
        ("no api key", json!({}), vec![]),
        ("empty api key", json!({"api_key": ""}), vec![]),
        (
            "configured headers replace the bearer case-insensitively",
            json!({"api_key": "sk", "headers": {"Authorization": "Token x", "X-Custom": "1"}}),
            vec!["Token x"],
        ),
    ];
    for (name, extra, want_auth) in cases {
        let server = serve(vec![ok_reply()]).await;
        let mut extra = extra;
        extra["base_url"] = json!(format!("{}/v1/", server.url));
        let config = config(&server.url, "completions", extra);
        let (result, _) = run(config, &[user("hi")], &[]).await;
        result.unwrap();
        let seen = &server.seen()[0];
        assert_eq!(seen.path, "/v1/chat/completions", "{name}");
        assert_eq!(seen.header("authorization"), want_auth, "{name}");
        assert_eq!(
            seen.header("content-type"),
            vec!["application/json"],
            "{name}"
        );
        if name.starts_with("configured") {
            assert_eq!(seen.header("x-custom"), vec!["1"]);
        }
    }
}

#[tokio::test]
async fn images_are_checked_before_any_request_is_sent() {
    let cases: Vec<(
        &str,
        Value,
        Vec<bone_proto::types::ChatMessage>,
        Option<&str>,
    )> = vec![
        (
            "model without image support",
            json!({"supports_images": false}),
            vec![user_images("look", vec![image(Some("QUJD"))])],
            Some("this model does not support images"),
        ),
        (
            "image support off but only text",
            json!({"supports_images": false}),
            vec![user("text only")],
            None,
        ),
        (
            "image support on",
            json!({"supports_images": true}),
            vec![user_images("look", vec![image(Some("QUJD"))])],
            None,
        ),
        (
            "image support unknown",
            json!({}),
            vec![user_images("look", vec![image(Some("QUJD"))])],
            None,
        ),
        (
            "image without bytes",
            json!({}),
            vec![user_images("look", vec![image(None)])],
            Some("image bytes are unavailable"),
        ),
        (
            "image with empty bytes",
            json!({}),
            vec![user_images("look", vec![image(Some(""))])],
            Some("image bytes are unavailable"),
        ),
        (
            "tool image without bytes",
            json!({}),
            vec![
                assistant("", vec![call("c1", "shell", "{}")]),
                tool_images("c1", "shot", vec![image(None)]),
            ],
            Some("image bytes are unavailable"),
        ),
    ];
    for (name, extra, messages, want_err) in cases {
        let server = serve(vec![ok_reply()]).await;
        let (result, _) = run(config(&server.url, "completions", extra), &messages, &[]).await;
        match want_err {
            Some(text) => {
                let err = result.expect_err(name).to_string();
                assert!(err.contains(text), "{name}: {err}");
                assert!(server.seen().is_empty(), "{name}: a request was sent");
            }
            None => {
                result.expect(name);
                assert_eq!(server.seen().len(), 1, "{name}");
            }
        }
    }
}

#[tokio::test]
async fn the_stream_is_parsed_into_text_reasoning_usage_and_calls() {
    let usage = |p: u64, c: u64| json!({"choices": [], "usage": {"prompt_tokens": p, "completion_tokens": c}});
    let none = Value::Null;
    let state_for =
        |field: &str| json!({"model": "m", "items": [], "prefix": null, "field": field});
    let one = |id: &str, name: &str, args: &str| json!([[id, name, args]]);
    let cases: Vec<(&str, Vec<Value>, Value, Value)> = vec![
        (
            "text, reasoning and usage, ignoring what follows [DONE]",
            vec![
                json!({"choices": [{"delta": {"reasoning_content": "th"}}]}),
                json!({"choices": [{"delta": {"reasoning_content": "ink", "content": ""}}]}),
                content("Hel"),
                json!({"choices": [{"delta": {"content": "lo"}, "finish_reason": "stop"}]}),
                json!({"choices": [], "usage": {"prompt_tokens": 10, "completion_tokens": 5,
                    "prompt_tokens_details": {"cached_tokens": 6}}}),
                done(),
                content("ignored"),
            ],
            want(
                "Hello",
                "think",
                json!([]),
                json!([10, 5, null, 6]),
                state_for("reasoning_content"),
            ),
            json!([
                ["reasoning", "th"],
                ["reasoning", "ink"],
                ["text", "Hel"],
                ["text", "lo"]
            ]),
        ),
        (
            "the first reasoning field name is kept",
            vec![
                json!({"choices": [{"delta": {"reasoning": "a"}}]}),
                json!({"choices": [{"delta": {"reasoning_content": "b"}}]}),
                stop(),
                done(),
            ],
            want("", "ab", json!([]), none.clone(), state_for("reasoning")),
            json!([["reasoning", "a"], ["reasoning", "b"]]),
        ),
        (
            "reasoning_content wins when a delta has both fields",
            vec![
                json!({"choices": [{"delta": {"reasoning_content": "x", "reasoning": "y"}}]}),
                stop(),
            ],
            want(
                "",
                "x",
                json!([]),
                none.clone(),
                state_for("reasoning_content"),
            ),
            json!([["reasoning", "x"]]),
        ),
        (
            "cached tokens fall back to prompt_cache_hit_tokens",
            vec![
                json!({"choices": [{"delta": {"content": "a"}}], "usage": {
                    "prompt_tokens": 3, "completion_tokens": 2, "prompt_cache_hit_tokens": 1}}),
                stop(),
            ],
            want("a", "", json!([]), json!([3, 2, null, 1]), none.clone()),
            json!([["text", "a"]]),
        ),
        (
            "cached_tokens details win over prompt_cache_hit_tokens",
            vec![
                json!({"choices": [], "usage": {"prompt_tokens": 3, "completion_tokens": 2,
                    "prompt_tokens_details": {"cached_tokens": 2}, "prompt_cache_hit_tokens": 1}}),
                stop(),
            ],
            want("", "", json!([]), json!([3, 2, null, 2]), none.clone()),
            json!([]),
        ),
        (
            "the latest usage wins and cached tokens are optional",
            vec![usage(1, 1), usage(7, 4), stop()],
            want("", "", json!([]), json!([7, 4, null, null]), none.clone()),
            json!([]),
        ),
        (
            "empty strings and nulls produce nothing",
            vec![
                json!({"choices": [{"delta": {"content": "", "reasoning_content": "", "tool_calls": null}}]}),
                json!({"choices": null, "usage": null}),
                json!({"choices": [{"delta": null, "finish_reason": null}]}),
                json!({"choices": [{"delta": {"content": null}}]}),
                done(),
            ],
            want("", "", json!([]), none.clone(), none.clone()),
            json!([]),
        ),
        (
            "tool call fragments are assembled by index",
            vec![
                tc(Some(0), Some("c1"), Some("read_file"), Some("{\"pa")),
                tc(Some(0), None, None, Some("th\":\"a\"}")),
                tc(Some(1), Some("c2"), Some("shell"), Some("{}")),
                json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
                done(),
            ],
            want(
                "",
                "",
                json!([
                    ["c1", "read_file", "{\"path\":\"a\"}"],
                    ["c2", "shell", "{}"]
                ]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "tool calls come out ordered by index",
            vec![
                tc(Some(1), Some("c2"), Some("b"), Some("{}")),
                tc(Some(0), Some("c1"), Some("a"), Some("{}")),
                stop(),
            ],
            want(
                "",
                "",
                json!([["c1", "a", "{}"], ["c2", "b", "{}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "without an index, a chunk without id or name continues the call",
            vec![
                tc(None, Some("a"), Some("x"), Some("{\"q")),
                tc(None, None, None, Some("\":1}")),
                stop(),
            ],
            want(
                "",
                "",
                one("a", "x", "{\"q\":1}"),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "without an index, each new id starts a new call",
            vec![
                tc(None, Some("a"), Some("x"), Some("{}")),
                tc(None, Some("b"), Some("y"), Some("{}")),
                tc(None, Some("c"), Some("x"), Some("{}")),
                stop(),
            ],
            want(
                "",
                "",
                json!([["a", "x", "{}"], ["b", "y", "{}"], ["c", "x", "{}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "without an index, the same id continues the call",
            vec![
                tc(None, Some("a"), Some("x"), Some("{")),
                tc(None, Some("a"), None, Some("}")),
                stop(),
            ],
            want("", "", one("a", "x", "{}"), none.clone(), none.clone()),
            json!([]),
        ),
        (
            "without index or id, a repeated name after complete arguments is a new call",
            vec![
                tc(None, None, Some("x"), Some("{}")),
                tc(None, None, Some("x"), Some("{\"a\":1}")),
                stop(),
            ],
            want(
                "",
                "",
                json!([["call_0_*", "x", "{}"], ["call_1_*", "x", "{\"a\":1}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "a repeated name with incomplete arguments continues the call",
            vec![
                tc(None, None, Some("x"), Some("{")),
                tc(None, None, Some("x"), Some("}")),
                stop(),
            ],
            want(
                "",
                "",
                one("call_0_*", "x", "{}"),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "a different name starts a new call",
            vec![
                tc(None, None, Some("x"), Some("{}")),
                tc(None, None, Some("y"), Some("{}")),
                stop(),
            ],
            want(
                "",
                "",
                json!([["call_0_*", "x", "{}"], ["call_1_*", "y", "{}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "an empty name continues the call",
            vec![
                tc(None, None, Some("x"), Some("{")),
                tc(None, None, Some(""), Some("}")),
                stop(),
            ],
            want(
                "",
                "",
                one("call_0_*", "x", "{}"),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "a name arriving after an id-only chunk continues the call",
            vec![
                tc(None, Some("a"), None, Some("{")),
                tc(None, None, Some("x"), Some("}")),
                stop(),
            ],
            want("", "", one("a", "x", "{}"), none.clone(), none.clone()),
            json!([]),
        ),
        (
            "an empty id is ignored",
            vec![
                tc(None, Some("a"), Some("x"), Some("{")),
                tc(None, Some(""), None, Some("}")),
                stop(),
            ],
            want("", "", one("a", "x", "{}"), none.clone(), none.clone()),
            json!([]),
        ),
        (
            "missing ids are generated and blank arguments become {}",
            vec![
                tc(Some(0), None, Some("x"), None),
                tc(Some(1), None, Some("y"), Some("  ")),
                stop(),
            ],
            want(
                "",
                "",
                json!([["call_0_*", "x", "{}"], ["call_1_*", "y", "{}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "a finish_reason ends the reply without [DONE]",
            vec![json!({"choices": [{"delta": {"content": "hi"}, "finish_reason": "stop"}]})],
            want("hi", "", json!([]), none.clone(), none.clone()),
            json!([["text", "hi"]]),
        ),
        (
            "[DONE] ends the reply without a finish_reason",
            vec![content("hi"), done()],
            want("hi", "", json!([]), none.clone(), none.clone()),
            json!([["text", "hi"]]),
        ),
    ];
    for (name, events, expected, expected_deltas) in cases {
        let (result, deltas) = chat(&events).await;
        let completion = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(summary(&completion), expected, "{name}");
        assert_eq!(deltas_json(&deltas), expected_deltas, "{name}");
    }
}

#[tokio::test]
async fn a_bad_stream_surfaces_the_reason_as_an_error() {
    let cases: Vec<(&str, Vec<Value>, &str)> = vec![
        (
            "output limit",
            vec![
                json!({"choices": [{"delta": {"content": "cut"}, "finish_reason": "length"}]}),
                done(),
            ],
            "the output token limit was reached",
        ),
        (
            "output limit without [DONE]",
            vec![json!({"choices": [{"delta": {}, "finish_reason": "length"}]})],
            "the output token limit was reached",
        ),
        (
            "content filter",
            vec![
                json!({"choices": [{"delta": {}, "finish_reason": "content_filter"}]}),
                done(),
            ],
            "the response was stopped by the content filter",
        ),
        (
            "ends early",
            vec![content("hi")],
            "the stream ended before the response completed",
        ),
        (
            "error chunk",
            vec![json!({"error": {"message": "overloaded"}})],
            "provider error: {\"message\":\"overloaded\"}",
        ),
        ("bad json", vec![json!("not json")], "bad stream chunk"),
    ];
    for (name, events, want) in cases {
        let (result, _) = chat(&events).await;
        let err = result.expect_err(name).to_string();
        assert!(err.contains(want), "{name}: {err}");
    }
}

#[tokio::test]
async fn bodies_that_are_not_event_streams_are_reported() {
    let long = "x".repeat(5000);
    let cases: Vec<(&str, String, String)> = vec![
        (
            "a json body",
            "{\"detail\":\"nope\"}\n".into(),
            "unexpected response: {\"detail\":\"nope\"}".into(),
        ),
        (
            "a long body is cut at 2048 bytes",
            long.clone(),
            format!("unexpected response: {}", &long[..2048]),
        ),
        (
            "comments before a non-event line",
            ": ping\n{\"x\":1}\n".into(),
            "unexpected response: : ping\n{\"x\":1}".into(),
        ),
        (
            "an empty body",
            String::new(),
            "the stream ended before the response completed".into(),
        ),
        (
            "only comments and blank lines",
            ": ping\n\n   \n: pong\n".into(),
            "the stream ended before the response completed".into(),
        ),
    ];
    for (name, body, want) in cases {
        let err = chat_raw(&body).await.expect_err(name).to_string();
        assert_eq!(err, want, "{name}");
    }
}

#[tokio::test]
async fn a_final_event_without_a_blank_line_is_still_used() {
    let finish = r#"{"choices":[{"delta":{"content":"tail"},"finish_reason":"stop"}]}"#;
    let bodies = [
        format!("data: {finish}"),
        format!("data: {finish}\n\ndata: [DONE]"),
        format!(": keepalive\r\n\r\ndata: {finish}\r\n\r\n"),
    ];
    for body in bodies {
        let completion = chat_raw(&body).await.unwrap();
        assert_eq!(completion.content, "tail", "{body}");
    }
    let mut empty = chat_raw("data: [DONE]").await.unwrap();
    assert_eq!(empty.response.take().map(|r| r.status), Some(200));
    assert_eq!(empty, Completion::default());
}

#[tokio::test]
async fn client_errors_are_reported_with_the_body_and_not_retried() {
    for status in [400, 401, 404, 422] {
        let mut reply = Reply::status(status, "bad things\n");
        reply.headers.push(("x-request-id".into(), "req-7".into()));
        let server = serve(vec![reply, ok_reply()]).await;
        let (result, _) = run(
            config(&server.url, "completions", json!({})),
            &[user("hi")],
            &[],
        )
        .await;
        let err = result.unwrap_err();
        let response = err.1.as_ref().expect("the HTTP response");
        assert_eq!(response.status, status);
        assert_eq!(response.headers["x-request-id"], "req-7");
        let err = err.to_string();
        assert!(err.starts_with(&format!("HTTP {status} ")), "{err}");
        assert!(err.ends_with(": bad things"), "{err}");
        assert_eq!(server.seen().len(), 1, "{status} was retried");
    }
}

#[tokio::test]
async fn a_server_error_is_retried_once_after_a_pause() {
    let server = serve(vec![Reply::status(500, "oops"), ok_reply()]).await;
    let started = Instant::now();
    let (result, _) = run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(result.unwrap().content, "ok");
    assert_eq!(server.seen().len(), 2);
    assert!(elapsed >= Duration::from_secs(1), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(1900), "{elapsed:?}");
}

#[tokio::test]
async fn rate_limits_are_retried_and_honor_retry_after() {
    let server = serve(vec![
        Reply::status(429, "slow down").with_header("retry-after", "2"),
        ok_reply(),
    ])
    .await;
    let started = Instant::now();
    let (result, _) = run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(result.unwrap().content, "ok");
    assert_eq!(server.seen().len(), 2);
    assert!(elapsed >= Duration::from_secs(2), "{elapsed:?}");
}

#[tokio::test]
async fn a_server_that_keeps_failing_is_given_up_on_after_three_attempts() {
    let server = serve(vec![
        Reply::status(503, "overloaded"),
        Reply::status(503, "overloaded"),
        Reply::status(503, "overloaded"),
        ok_reply(),
    ])
    .await;
    let started = Instant::now();
    let (result, _) = run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    let elapsed = started.elapsed();
    let err = result.unwrap_err().to_string();
    assert!(err.starts_with("HTTP 503 "), "{err}");
    assert!(err.ends_with(": overloaded"), "{err}");
    assert_eq!(server.seen().len(), 3);
    assert!(elapsed >= Duration::from_secs(3), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(4500), "{elapsed:?}");
}

#[tokio::test]
async fn a_long_unexpected_body_arriving_in_pieces_is_cut_at_2048_bytes() {
    let body = format!("{}{}", "y".repeat(100), "z".repeat(3000));
    let server = serve(vec![Reply::sse_raw(&body).split_after(100), ok_reply()]).await;
    let (result, _) = run(
        config(&server.url, "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        format!("unexpected response: {}", &body[..2048])
    );
}

#[tokio::test]
async fn an_unreachable_server_is_retried_before_failing() {
    let url = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let started = Instant::now();
    let (result, _) = run(config(&url, "completions", json!({})), &[user("hi")], &[]).await;
    let elapsed = started.elapsed();
    let err = result.unwrap_err().to_string();
    assert!(err.starts_with("request failed: "), "{err}");
    assert!(elapsed >= Duration::from_secs(3), "{elapsed:?}");
}

#[tokio::test]
async fn a_malformed_url_fails_without_retrying() {
    let started = Instant::now();
    let (result, _) = run(
        config("not a url", "completions", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    let err = result.unwrap_err().to_string();
    assert!(err.starts_with("request failed: "), "{err}");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn the_api_is_picked_from_the_host_unless_configured() {
    let api = |base: &str, model: &str, explicit: Value| {
        let mut c = json!({"model": model, "base_url": base});
        if !explicit.is_null() {
            c["api"] = explicit;
        }
        provider::api(&serde_json::from_value(c).unwrap())
    };
    let none = Value::Null;
    assert_eq!(
        api("https://api.openai.com/v1", "gpt", none.clone()),
        ProviderApi::Responses
    );
    assert_eq!(
        api("https://api.anthropic.com", "x", none.clone()),
        ProviderApi::Anthropic
    );
    assert_eq!(
        api("http://localhost:8080/v1", "gpt", none.clone()),
        ProviderApi::Completions
    );
    assert_eq!(api("", "claude-opus", none.clone()), ProviderApi::Anthropic);
    assert_eq!(api("", "gpt", none.clone()), ProviderApi::Completions);
    assert_eq!(
        api("https://api.openai.com/v1", "gpt", json!("completions")),
        ProviderApi::Completions
    );
}

fn provider_config(c: Value) -> bone_core::config::ProviderConfig {
    serde_json::from_value(c).unwrap()
}

#[test]
fn base_url_trims_trailing_slashes_and_defaults_for_anthropic() {
    let cases = [
        (
            json!({"model": "m", "base_url": "http://h/v1/"}),
            "http://h/v1",
        ),
        (
            json!({"model": "m", "base_url": "http://h/v1"}),
            "http://h/v1",
        ),
        (json!({"model": "m"}), ""),
        (json!({"model": "claude-x"}), "https://api.anthropic.com/v1"),
        (json!({"model": "m", "type": "custom"}), ""),
    ];
    for (c, want) in cases {
        let c = provider_config(c);
        assert_eq!(provider::base_url(&c), want, "{c:?}");
    }
}

#[test]
fn a_provider_without_a_url_is_unconfigured_unless_it_has_a_default() {
    let cases = [
        (json!({"model": "m", "base_url": "http://h/v1"}), false),
        (json!({"model": "m"}), true),
        (json!({"model": "claude-x"}), false),
        (json!({"model": "m", "type": "custom"}), false),
    ];
    for (c, want) in cases {
        let c = provider_config(c);
        assert_eq!(provider::unconfigured(&c), want, "{c:?}");
    }
}

#[test]
fn only_the_completions_api_with_replay_enabled_replays_reasoning() {
    let replays = |extra: Value| {
        let api = extra["api"].as_str().unwrap().to_owned();
        provider::built_in(config("http://127.0.0.1:1", &api, extra)).replays_reasoning()
    };
    assert!(replays(json!({"api": "completions"})));
    assert!(replays(
        json!({"api": "completions", "replay_reasoning": true})
    ));
    assert!(!replays(
        json!({"api": "completions", "replay_reasoning": false})
    ));
    assert!(!replays(json!({"api": "responses"})));
    assert!(replays(json!({"api": "anthropic"})));
}
