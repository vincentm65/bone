mod common;

use bone_core::provider::{Completion, Delta, ProviderError};
use bone_proto::types::ChatMessage;
use common::*;
use serde_json::{Value, json};

fn completed(response: Value) -> Value {
    json!({"type": "response.completed", "response": response})
}

fn text_delta(t: &str) -> Value {
    json!({"type": "response.output_text.delta", "delta": t})
}

fn item_done(index: u64, item: Value) -> Value {
    json!({"type": "response.output_item.done", "output_index": index, "item": item})
}

fn ok_reply() -> Reply {
    Reply::sse(&[completed(json!({"output": []}))])
}

async fn responses(events: &[Value]) -> (Result<Completion, ProviderError>, Vec<Delta>) {
    let server = serve(vec![Reply::sse(events)]).await;
    run(
        config(&server.url, "responses", json!({})),
        &[user("hi")],
        &[],
    )
    .await
}

async fn sent(extra: Value, messages: &[ChatMessage], tools: bool) -> Value {
    let server = serve(vec![ok_reply()]).await;
    let tools = if tools { vec![shell_tool()] } else { vec![] };
    let (result, _) = run(config(&server.url, "responses", extra), messages, &tools).await;
    result.unwrap();
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    seen[0].json()
}

fn base(input: Value) -> Value {
    json!({
        "model": "m",
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"],
        "reasoning": {"summary": "auto"},
        "input": input,
    })
}

fn input_image(data: &str) -> Value {
    json!({"type": "input_image", "image_url": format!("data:image/png;base64,{data}")})
}

fn fc(call_id: &str, args: &str) -> Value {
    json!({"type": "function_call", "call_id": call_id, "name": "shell", "arguments": args})
}

fn reasoning_item(id: &str, encrypted: Option<&str>) -> Value {
    let mut item = json!({"type": "reasoning", "id": id, "summary": []});
    if let Some(e) = encrypted {
        item["encrypted_content"] = json!(e);
    }
    item
}

fn message_item(id: &str, text: &str) -> Value {
    json!({"type": "message", "id": id, "role": "assistant", "status": "completed",
           "content": [{"type": "output_text", "text": text}]})
}

fn replayed_message(id: &str, text: &str) -> Value {
    json!({"type": "message", "role": "assistant", "id": id, "status": "completed",
           "content": [{"type": "output_text", "text": text, "annotations": []}]})
}

fn with_id(mut item: Value, id: &str) -> Value {
    item["id"] = json!(id);
    item
}

#[tokio::test]
async fn the_request_body_carries_instructions_tools_and_conversation() {
    let image = || image(Some("QUJD"));
    let cases: Vec<(&str, Value, Vec<ChatMessage>, bool, Value)> = vec![
        (
            "a full conversation with tools",
            json!({"reasoning_effort": "high"}),
            vec![
                system("s1"),
                system("s2"),
                user("hi"),
                assistant("", vec![call("c1", "shell", "{}")]),
                tool("c1", "out"),
                assistant("done", vec![]),
                user("next"),
            ],
            true,
            {
                let mut body = base(json!([
                    {"role": "user", "content": "hi"},
                    fc("c1", "{}"),
                    {"type": "function_call_output", "call_id": "c1", "output": "out"},
                    {"role": "assistant", "content": "done"},
                    {"role": "user", "content": "next"},
                ]));
                body["reasoning"] = json!({"summary": "auto", "effort": "high"});
                body["instructions"] = json!("s1\n\ns2");
                body["tools"] = json!([{"type": "function", "name": "shell",
                    "description": "run a command", "parameters": {"type": "object"},
                    "strict": false}]);
                body
            },
        ),
        (
            "no system messages, no tools, no effort",
            json!({}),
            vec![user("hi")],
            false,
            base(json!([{"role": "user", "content": "hi"}])),
        ),
        (
            "user images become input parts",
            json!({}),
            vec![
                user_images("look", vec![image()]),
                user_images("", vec![image()]),
            ],
            false,
            base(json!([
                {"role": "user", "content": [{"type": "input_text", "text": "look"}, input_image("QUJD")]},
                {"role": "user", "content": [input_image("QUJD")]},
            ])),
        ),
        (
            "tool images follow the whole run of tool results",
            json!({}),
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
            base(json!([
                fc("c1", "{}"),
                fc("c2", "{}"),
                {"type": "function_call_output", "call_id": "c1", "output": "shot"},
                {"type": "function_call_output", "call_id": "c2", "output": "text"},
                {"role": "user", "content": [
                    {"type": "input_text", "text": "Images from tool call c1"}, input_image("QUJD")]},
                {"role": "user", "content": "next"},
            ])),
        ),
        (
            "tool images at the end of the conversation",
            json!({}),
            vec![
                assistant("", vec![call("c1", "shell", "{}")]),
                tool_images("c1", "shot", vec![image()]),
            ],
            false,
            base(json!([
                fc("c1", "{}"),
                {"type": "function_call_output", "call_id": "c1", "output": "shot"},
                {"role": "user", "content": [
                    {"type": "input_text", "text": "Images from tool call c1"}, input_image("QUJD")]},
            ])),
        ),
        (
            "config body is merged in",
            json!({"body": {"store": true, "reasoning": {"summary": null, "extra": 1}}}),
            vec![user("hi")],
            false,
            {
                let mut body = base(json!([{"role": "user", "content": "hi"}]));
                body["store"] = json!(true);
                body["reasoning"] = json!({"extra": 1});
                body
            },
        ),
    ];
    for (name, extra, messages, tools, want) in cases {
        assert_eq!(sent(extra, &messages, tools).await, want, "{name}");
    }
}

#[tokio::test]
async fn saved_reasoning_items_are_replayed_for_the_same_model() {
    let two_calls = || vec![call("c1", "shell", "{}"), call("c2", "shell", "{}")];
    let reply = |content: &str, calls, model: &str, items: Vec<Value>| {
        vec![
            user("q"),
            assistant_with(content, "", calls, Some(state(model, None, items))),
        ]
    };
    let cases: Vec<(&str, Vec<ChatMessage>, Vec<Value>)> = vec![
        (
            "reasoning, message and call items come back in order, unsent calls follow",
            reply(
                "answer",
                two_calls(),
                "m",
                vec![
                    reasoning_item("rs1", Some("e1")),
                    message_item("m1", "old text"),
                    with_id(fc("c1", "{}"), "fc1"),
                    reasoning_item("rs2", Some("e2")),
                ],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                reasoning_item("rs1", Some("e1")),
                replayed_message("m1", "answer"),
                with_id(fc("c1", "{}"), "fc1"),
                fc("c2", "{}"),
            ],
        ),
        (
            "items from another model are ignored",
            reply(
                "answer",
                two_calls(),
                "other",
                vec![reasoning_item("rs1", Some("e1")), message_item("m1", "x")],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                json!({"role": "assistant", "content": "answer"}),
                fc("c1", "{}"),
                fc("c2", "{}"),
            ],
        ),
        (
            "trailing reasoning is dropped",
            reply("hi", vec![], "m", vec![reasoning_item("rs1", Some("e1"))]),
            vec![
                json!({"role": "user", "content": "q"}),
                json!({"role": "assistant", "content": "hi"}),
            ],
        ),
        (
            "reasoning without encrypted content is not replayed",
            reply(
                "x",
                vec![],
                "m",
                vec![reasoning_item("rs1", None), message_item("m1", "y")],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                replayed_message("m1", "x"),
            ],
        ),
        (
            "a saved message is not replayed when the content is empty",
            reply(
                "",
                vec![call("c1", "shell", "{}")],
                "m",
                vec![message_item("m1", "old"), with_id(fc("c1", "{}"), "fc1")],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                with_id(fc("c1", "{}"), "fc1"),
            ],
        ),
        (
            "only the first saved message is replayed",
            reply(
                "t",
                vec![],
                "m",
                vec![message_item("m1", "a"), message_item("m2", "b")],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                replayed_message("m1", "t"),
            ],
        ),
        (
            "a saved call that is no longer in the message is skipped",
            reply(
                "t",
                vec![call("c1", "shell", "{}")],
                "m",
                vec![with_id(fc("gone", "{}"), "fcx")],
            ),
            vec![
                json!({"role": "user", "content": "q"}),
                json!({"role": "assistant", "content": "t"}),
                fc("c1", "{}"),
            ],
        ),
    ];
    for (name, messages, want) in cases {
        let body = sent(json!({}), &messages, false).await;
        assert_eq!(body["input"], Value::Array(want), "{name}");
    }
}

#[tokio::test]
async fn requests_go_to_the_responses_path_with_the_right_headers() {
    let server = serve(vec![ok_reply()]).await;
    let extra = json!({"api_key": "sk", "base_url": format!("{}/v1/", server.url),
                       "headers": {"X-Custom": "1"}});
    let (result, _) = run(config(&server.url, "responses", extra), &[user("hi")], &[]).await;
    result.unwrap();
    let seen = &server.seen()[0];
    assert_eq!(seen.path, "/v1/responses");
    assert_eq!(seen.header("authorization"), vec!["Bearer sk"]);
    assert_eq!(seen.header("x-custom"), vec!["1"]);
    assert_eq!(seen.header("content-type"), vec!["application/json"]);
}

#[tokio::test]
async fn the_event_stream_is_parsed_into_text_reasoning_calls_and_usage() {
    let none = Value::Null;
    let sealed = reasoning_item("rs1", Some("sealed"));
    let call_item = json!({"type": "function_call", "id": "fc1", "call_id": "c1",
                           "name": "shell", "arguments": "{\"a\":1}"});
    let msg = message_item("m1", "from item");
    let state_of =
        |items: Vec<Value>| json!({"model": "m", "items": items, "prefix": null, "field": null});
    let cases: Vec<(&str, Vec<Value>, Value, Value)> = vec![
        (
            "text deltas, ignoring empty ones and unknown events",
            vec![
                json!({"type": "response.created", "response": {}}),
                json!({"foo": 1}),
                json!({"type": "response.created", "error": {"x": 1}}),
                text_delta("Hel"),
                text_delta(""),
                json!({"type": "response.output_text.delta"}),
                text_delta("lo"),
                completed(json!({})),
                text_delta("after completion"),
            ],
            want("Hello", "", json!([]), none.clone(), none.clone()),
            json!([["text", "Hel"], ["text", "lo"]]),
        ),
        (
            "reasoning summaries are separated by blank lines",
            vec![
                json!({"type": "response.reasoning_summary_part.added"}),
                json!({"type": "response.reasoning_summary_text.delta", "delta": "a"}),
                json!({"type": "response.reasoning_summary_part.added"}),
                json!({"type": "response.reasoning_summary_text.delta", "delta": "b"}),
                json!({"type": "response.reasoning_text.delta", "delta": "c"}),
                completed(json!({})),
            ],
            want("", "a\n\nbc", json!([]), none.clone(), none.clone()),
            json!([
                ["reasoning", "a"],
                ["reasoning", "\n\n"],
                ["reasoning", "b"],
                ["reasoning", "c"]
            ]),
        ),
        (
            "streamed items are ordered by output_index and give calls, text and saved state",
            vec![
                item_done(2, msg.clone()),
                item_done(1, call_item.clone()),
                item_done(0, sealed.clone()),
                completed(json!({"usage": {"input_tokens": 10, "output_tokens": 5,
                    "input_tokens_details": {"cached_tokens": 4}}})),
            ],
            want(
                "from item",
                "",
                json!([["c1", "shell", "{\"a\":1}"]]),
                json!([10, 5, null, 4]),
                state_of(vec![sealed.clone(), call_item.clone(), msg.clone()]),
            ),
            json!([]),
        ),
        (
            "items without an output_index keep their arrival order",
            vec![
                json!({"type": "response.output_item.done", "item": call_item.clone()}),
                json!({"type": "response.output_item.done", "item": sealed.clone()}),
                completed(json!({})),
            ],
            want(
                "",
                "",
                json!([["c1", "shell", "{\"a\":1}"]]),
                none.clone(),
                state_of(vec![call_item.clone(), sealed.clone()]),
            ),
            json!([]),
        ),
        (
            "the completed output replaces streamed items",
            vec![
                item_done(0, reasoning_item("old", Some("old"))),
                completed(json!({"output": [msg.clone(), call_item.clone()]})),
            ],
            want(
                "from item",
                "",
                json!([["c1", "shell", "{\"a\":1}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "streamed text wins over message items",
            vec![
                text_delta("streamed"),
                item_done(0, msg.clone()),
                completed(json!({})),
            ],
            want("streamed", "", json!([]), none.clone(), none.clone()),
            json!([["text", "streamed"]]),
        ),
        (
            "reasoning without encrypted content is not kept",
            vec![
                item_done(0, reasoning_item("rs", None)),
                completed(json!({})),
            ],
            want("", "", json!([]), none.clone(), none.clone()),
            json!([]),
        ),
        (
            "calls without ids, names or arguments get defaults",
            vec![
                item_done(0, msg.clone()),
                item_done(1, json!({"type": "function_call"})),
                item_done(2, json!({"type": "function_call", "name": "shell"})),
                completed(json!({})),
            ],
            want(
                "from item",
                "",
                json!([["call_0_*", "", "{}"], ["call_1_*", "shell", "{}"]]),
                none.clone(),
                none.clone(),
            ),
            json!([]),
        ),
        (
            "usage without details has no cached tokens, and a missing usage is none",
            vec![completed(json!({"usage": {"input_tokens": 3}}))],
            want("", "", json!([]), json!([3, 0, null, null]), none.clone()),
            json!([]),
        ),
        (
            "[DONE] after completion is never reached",
            vec![completed(json!({})), json!("[DONE]")],
            want("", "", json!([]), none.clone(), none.clone()),
            json!([]),
        ),
    ];
    for (name, events, expected, expected_deltas) in cases {
        let (result, deltas) = responses(&events).await;
        let completion = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(summary(&completion), expected, "{name}");
        assert_eq!(deltas_json(&deltas), expected_deltas, "{name}");
    }
}

#[tokio::test]
async fn a_bad_stream_surfaces_the_reason_as_an_error() {
    let cases: Vec<(&str, Vec<Value>, &str)> = vec![
        (
            "incomplete with a reason",
            vec![json!({"type": "response.incomplete",
                "response": {"incomplete_details": {"reason": "max_output_tokens"}}})],
            "response incomplete: max_output_tokens",
        ),
        (
            "incomplete without a reason",
            vec![json!({"type": "response.incomplete", "response": {}})],
            "response incomplete: no reason given",
        ),
        (
            "failed",
            vec![json!({"type": "response.failed",
                "response": {"error": {"message": "boom", "code": "server_error"}}})],
            "provider error: {\"code\":\"server_error\",\"message\":\"boom\"}",
        ),
        (
            "error event",
            vec![json!({"type": "error", "message": "kaput"})],
            "provider error: {\"message\":\"kaput\",\"type\":\"error\"}",
        ),
        (
            "bare error object",
            vec![json!({"error": {"message": "overloaded"}})],
            "provider error: {\"message\":\"overloaded\"}",
        ),
        ("bad json", vec![json!("not json")], "bad stream event"),
        (
            "ends before completion",
            vec![text_delta("partial")],
            "the stream ended before the response completed",
        ),
        (
            "[DONE] before completion",
            vec![text_delta("partial"), json!("[DONE]")],
            "the stream ended before the response completed",
        ),
    ];
    for (name, events, want) in cases {
        let (result, _) = responses(&events).await;
        let err = result.expect_err(name).to_string();
        match (
            want.strip_prefix("provider error: "),
            err.strip_prefix("provider error: "),
        ) {
            (Some(want), Some(got)) => assert_eq!(
                serde_json::from_str::<serde_json::Value>(got).unwrap(),
                serde_json::from_str::<serde_json::Value>(want).unwrap(),
                "{name}: {err}"
            ),
            _ => assert!(err.contains(want), "{name}: {err}"),
        }
    }
}

#[tokio::test]
async fn http_errors_and_odd_bodies_are_reported() {
    let server = serve(vec![Reply::status(400, "bad request body\n"), ok_reply()]).await;
    let (result, _) = run(
        config(&server.url, "responses", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    let err = result.unwrap_err().to_string();
    assert!(err.starts_with("HTTP 400 "), "{err}");
    assert!(err.ends_with(": bad request body"), "{err}");
    assert_eq!(server.seen().len(), 1);

    let server = serve(vec![Reply::sse_raw("{\"detail\":\"nope\"}")]).await;
    let (result, _) = run(
        config(&server.url, "responses", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "unexpected response: {\"detail\":\"nope\"}"
    );

    let finish = completed(json!({"output": [message_item("m1", "tail")]})).to_string();
    let server = serve(vec![Reply::sse_raw(&format!("data: {finish}"))]).await;
    let (result, _) = run(
        config(&server.url, "responses", json!({})),
        &[user("hi")],
        &[],
    )
    .await;
    assert_eq!(result.unwrap().content, "tail");
}
