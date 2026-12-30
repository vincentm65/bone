# Customizing the core: tools, hooks, providers, prompts

Where: `~/.bone/core.lua` (global) or a plugin's `core.lua`. The core is the
server: it owns sessions, turns, providers, tools and the protocol. Lua has
full trust and tool calls run without asking; a hook can ask first with
`bone.ask`. The TUI and GUI automatically reload the local core when you
change `core.lua` or add, edit or remove a core plugin. With `--connect`,
use `/plugins reload` instead.

Reference: `docs/lua.md` "Core (`core.lua`)". Source:
`crates/bone-core/src/` (`agent.rs` the turn loop, `tools/` the built-in
tools, `scripting.rs` the Lua bridge). Built-in tools the model already has:
`read_file`, `write_file`, `edit_file`, `shell`.

## Providers and the system prompt

```lua
bone.config.providers.qwen = {
  base_url = "http://localhost:8081/v1",  -- any OpenAI-compatible /chat/completions
  model = "Qwen3.8-27B-exl3-3.8bpw",
  models = { "Qwen3.8-27B-exl3-3.8bpw", "Qwen3.8-Flash" }, -- optional: to switch between
  api_key = os.getenv("SOME_KEY"),        -- optional
  reasoning_effort = "medium",            -- optional
  stream_usage = true,                    -- send stream_options.include_usage
}
bone.config.provider = "qwen"      -- which entry to use (optional if there is one)
bone.config.system_prompt = "..."  -- or function(ctx) return "..." end; ctx = { cwd, session_id, client }
```

`models` lists the provider's models the apps switch between (`/model` picks
one, `alt+m` moves to the next); `model` is the one in use, and it is always
in the list. `/model NAME` switches without adding to the list; use the
`/model` picker to add a model, saved as `providers.<name>.models` in settings.

Over Chat Completions, once the model streams reasoning (in `reasoning_content`
or `reasoning`), bone sends each assistant message's reasoning back in that
field, empty where it had none, as servers like Qwen expect. Until then
requests carry no reasoning fields, so standard endpoints never see them. Set
`replay_reasoning = false` for a server that streams reasoning but rejects it
back (or to send less), or `true` to send `reasoning_content` from the start.
This is separate from `reasoning_effort`, which controls reasoning generation,
not history replay. Change it in `/config` under the provider, or set
`providers.<name>.replay_reasoning` in settings. Lua providers continue to
control their own request serialization.

bone picks the wire format from `base_url`: Anthropic's `/messages` for
`api.anthropic.com` (or a `claude-*` model with no `base_url`, see below),
`/responses` for `api.openai.com`, and `/chat/completions` for everything else.
Set `api` to `"completions"`, `"responses"` or `"anthropic"` to choose it
yourself, e.g. for a gateway that forwards `/responses` to OpenAI reasoning
models: Chat Completions throws their reasoning away, while Responses returns
it encrypted. bone keeps
those items on the assistant message and sends them back on later calls to the
same model, so it does not have to work everything out again after each tool
call. Requests are stateless (`store: false`) and ask for reasoning summaries,
which show as the message's reasoning. To use both formats with one gateway,
add two providers with the same `base_url`. Change it in `/config` under the
provider (auto goes back to picking), or set `providers.<name>.api` in settings.

### Anthropic

```lua
bone.config.providers.claude = {
  model = "claude-opus-5-5",                -- a claude-* model with no base_url uses Anthropic's API
  api_key = os.getenv("ANTHROPIC_API_KEY"), -- sent as x-api-key
  reasoning_effort = "high",               -- output_config.effort; "none" turns thinking off
  -- cache = false,                        -- prompt caching is on by default
}
```

The request is otherwise bone's defaults (`max_tokens = 32000`, adaptive
thinking with summaries), adjustable with `body` as below.

Point `base_url` at a gateway (LiteLLM's `/v1/messages`, a corporate proxy)
the same way. **Prompt caching** marks up to four breakpoints per request:
the tools, the system prompt, the end of the previous turn and the newest
block, so each call reads everything the call before it sent and writes only
what was added (check the cached share in the usage line). **Thinking** is
adaptive with summaries shown as reasoning, and goes back to the model
unchanged, as Anthropic requires. Anthropic only accepts thinking back while
everything before it is unchanged, so after a compaction, a new system prompt
or a changed tool list, bone leaves the old thinking out instead of failing
the request.

### Adjusting requests: `headers` and `body`

Every built-in provider (any `api`) takes two optional settings, applied to
each request after bone builds it:

```lua
bone.config.providers.gateway = {
  base_url = "https://llm.corp.example/v1", model = "gpt-6",
  headers = { ["x-team"] = "platform" },          -- replace any of the same name
  body = {                                        -- merged into the JSON body
    temperature = 0.2,
    reasoning = { summary = "concise" },          -- objects merge field by field
    include = bone.json.null,                     -- null removes a field
  },
}
```

`bone.json.null` (a `nil` key is simply absent)
removes a field bone would send: `body = { thinking = bone.json.null }` turns Anthropic
thinking off, `{ reasoning = bone.json.null, include = bone.json.null }` makes `api = "responses"`
work with models that do not reason, and `{ max_tokens = 8000 }` sets
Anthropic's output limit. Both can be set in `settings.json` too
(`providers.<name>.headers`, `providers.<name>.body`).

`bone.config.system_prompt` replaces the built-in system prompt (the working
directory and today's date are always appended after it). The built-in one is
a function: the same for every client, it adds the machine's OS, where the guide
to changing bone is and how to show images and live panels (with the chat's ID);
replacing the prompt drops that part.
`BONE_SYSTEM_PROMPT` overrides it for one run. Settings and the `system` hook
can change it per turn.

## Tools

`read_file` returns plain text without line numbers or hashes; use `offset` and
`limit` for focused reads. `edit_file` accepts a batch of exact replacements:

```json
{"path":"src/main.rs","edits":[
  {"old_string":"old text","new_string":"new text"},
  {"old_string":"another old text","new_string":"replacement","replace_all":false}
]}
```

Every match is against the original file, including whitespace and line endings.
Each `old_string` must be unique unless `replace_all` is true; replacements must
not overlap. Any validation failure leaves the file unchanged. The final write
is not a filesystem transaction or protection against concurrent writers. Empty
matches and no-op replacements are rejected; use `write_file` to create files.
The legacy top-level `old_string`/`new_string` shape still works. Hashline edit
arguments no longer work; reread files in continued older sessions. The UI can
still display stored hashline transcripts. Plain reads normalize line terminators
for display and append a newline to the last returned line. For exact edits to
CRLF files, use `\r\n` in the matching text; if the file has no final newline,
leave that newline out of `old_string`. Files that start with a UTF-16 byte order
mark (such as PowerShell's `>` output) are read and edited as UTF-16, keeping the mark.

```lua
bone.tool.register {
  name = "git_log",
  description = "Show recent commits.",
  parameters = { type = "object", properties = { n = { type = "integer" } } },  -- JSON Schema
  needs_approval = false,   -- metadata for custom approval hooks; not enforced
  parallel = true,          -- only reads: may run alongside other such calls (default false)
  run = function(args, ctx)  -- ctx = { cwd, session_id, call_id, emit }
    local r = bone.system("git log --oneline -n " .. (args.n or 10), { cwd = ctx.cwd })
    if r.code ~= 0 then return nil, r.stderr end   -- an error result
    return r.stdout                                -- or a table (sent as JSON)
  end,
}
```

A Lua tool with the same name as a built-in (`read_file`, `write_file`,
`edit_file`, `shell`) replaces it. `error()` inside `run` becomes an error
result for the model. Consecutive read-only calls (`parallel = true`, or
`readOnlyHint` MCP tools) run at the same time, up to 8. A number sets the
tool's own limit: `parallel = 3` runs up to 3 at once, `parallel = 0` has no
limit. Only calls with the same limit run together. Anything else runs in order.

`ctx.emit(text)` shows progress while the tool runs. It is only for display; the
model gets what `run` returns.

Inside `run` (and hooks) you can wait without blocking anything else:
`bone.system(cmd, { cwd, stdin, timeout })` → `{ code, stdout, stderr }`,
`bone.sleep(ms)`, `bone.http({ url, method, headers, body, timeout })` →
`{ status, headers, body }`, and `bone.ask(question)` to pause until a user
answers (clients get an `ask/requested` event; a TUI plugin shows the
question, usually with a popup).

## Hooks

A hook runs at a point in the core with an event table. It returns `nil` (no
change), a table of fields to change, or `{ deny = "why" }` to stop that step.
`bone.hook(name, fn, { priority = 10 })`, higher priority first. A hook that
errors counts as a refusal.

| Point | Event | `deny` means |
|---|---|---|
| `turn_start` | `{ session_id, cwd, text }`, before the user's message is saved | the turn fails with "why" |
| `system` | `{ session_id, cwd, prompt }`, once per turn | the turn fails |
| `context` | `{ session_id, messages }`, before each model call | the turn fails |
| `request` | `{ session_id, messages, tools }`, before each call, after `context` | the turn fails |
| `request_error` | `{ session_id, error, attempt, model }`, a call failed before output | the turn fails |
| `stream` | `{ session_id, turn_id, text, reasoning }`, as output streams | (ignored) |
| `session_start` | `{ session_id, cwd, new }` | (ignored) |
| `queue_add` | `{ session_id, text, mode }` | it is refused |
| `message` | `{ session_id, content, reasoning, tool_calls, usage }`, the reply before it is saved | the turn fails |
| `tool_call` | `{ session_id, cwd, id, name, arguments }` | the call is refused; the model sees "why" |
| `tool_result` | `{ session_id, id, name, arguments, output, is_error }` | the model sees "why" as an error |
| `turn_end` | `{ session_id, turn_id, outcome }` | (changes ignored) |

`request` and `request_error` may return `{ provider = "name" }` to send the
call to another `bone.config.providers` entry; `request_error` may return
`{ retry = ms }` (at most 5 retries per call). It runs for turns, subagents,
compaction and Lua model calls. The built-in `request_error` hook retries network
errors, 408, 429, 5xx and overloads after 2, 4, 8, 15 and 20 seconds, or after
`retry-after` when longer (up to 30 s); `bone.config.request_retries = 0` turns it off.

```lua
bone.hook("tool_call", function(ev)
  if ev.name == "shell" and ev.arguments.command:match("rm %-rf /") then
    return { deny = "not allowed" }
  end
end)
bone.hook("request", function(ev)   -- add context to every request
  table.insert(ev.messages, 2, { role = "system", content = "Today is " .. os.date("%A") })
  return { messages = ev.messages }
end)
bone.hook("tool_result", function(ev)   -- trim big outputs
  if #ev.output > 20000 then return { output = ev.output:sub(1, 20000) .. "\n[cut]" } end
end)
```

Any other name is a custom point: `bone.hook("my_point", fn)` and
`local ev, denied = bone.run_hooks("my_point", ev)`.

## Sessions

Hooks and tools can read and change a session's stored transcript (they wait
without blocking):

```lua
bone.session.messages(id)                 -- the full stored transcript
bone.session.snapshot(id)                 -- info, messages, raw_messages, summary, model, active_turn, generation
bone.session.append(id, { role = "user", content = "Remember: be brief." })
bone.session.compact(id, { { role = "user", content = "Summary of earlier work: ..." } })
bone.session.cd(id, "../other-project")   -- move an idle session; its tools run there from its next turn
```

`snapshot` reads a consistent session state under one lock. To seed a new
session, use `bone.session.create({ cwd, messages, summary, model })`.
`messages` accepts tables or JSON strings from `snapshot.raw_messages`; use
those strings for lossless copies of opaque provider reasoning, including
nested nulls and empty arrays. `summary` is `{ through, text }`, and `model`
is the optional saved `{ provider?, model }` pin. Creation validates image
references and summary bounds, initializes turn numbering from user-message
counts, and emits `session/created` after initialization. Plugins choose
what to copy and store their own genealogy; the core has no branching policy.

The message queue is open to Lua too: `bone.queue.add(id, text, mode)`
(`"steer"` or `"next"`; an idle session starts a turn), `bone.queue.list(id)`,
`bone.queue.remove(id, queue_id)`, `bone.queue.clear(id)`.

Sub-agent sessions (this is how a `subagent` tool works):

```lua
local info = bone.session.create({
  title = "find callers",
  owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = "reviewer" },
})
local r, err = bone.session.run(info.session_id, "Find every caller of panel_at")
-- r = { session_id, turn_id, text (the final answer), outcome = { status, message? } }
```

`run` starts a turn on an idle session and waits for it without blocking
anything else, so several can run at once (a tool registered with
`parallel = true`). Cancelling the calling turn cancels this one. The TUI
lists a sub-agent above the prompt and opens it on a click.

## Custom providers

Any API can be a model provider:

```lua
bone.provider.register("myapi", {
  complete = function(req, emit)
    -- req = { messages, tools = { { name, description, parameters } }, options, session_id }
    local s = bone.http_stream({ url = req.options.base_url .. "/chat", method = "POST", body = { ... } })
    if s.status ~= 200 then error("HTTP " .. s.status .. ": " .. s:text()) end
    local text = ""
    for data in s:events() do            -- each server-sent event's data, as it arrives
      local chunk = bone.json.decode(data).text
      text = text .. chunk
      emit({ text = chunk })             -- or emit({ reasoning = ... })
    end
    return { content = text, tool_calls = {}, usage = { input_tokens = 0, output_tokens = 0 } }
  end,
})
bone.config.providers.mine = { type = "myapi", model = "m", base_url = "https://example.com" }
```

A provider that speaks a known format (`completions`, `responses`,
`anthropic`) and only needs its own destination or sign-in registers
`prepare = function(req) return { api, base_url, headers, body } end`
instead; a built-in provider sends what it returns (see docs/lua.md).

The TUI can also call a model outside any session: `bone.model.complete(req,
on_delta, on_done)` → handle (see the popups guide).

## Calling the model, asking, MCP

- `bone.model.complete(req, on_delta, on_done)` and `bone.model.list(cb)` in
  the core too (same as the TUI's).
- `bone.ask(question)` pauses until a user answers (or `nil` if the turn is
  cancelled first).
- MCP servers: `bone.mcp.add(name, { command, args, env })` (or `{ url,
  headers }`); `bone.mcp.load(path)` adds every server of an mcpServers JSON
  file; `bone.mcp.remove(name)`. Their tools reach the model, and a server's
  `readOnlyHint` marks its tools parallel-safe.

## Environment overrides

`BONE_BASE_URL`, `BONE_MODEL`, `BONE_API_KEY`, `BONE_REASONING_EFFORT`,
`BONE_SYSTEM_PROMPT`, `BONE_DATA_DIR` override `core.lua` for one run.