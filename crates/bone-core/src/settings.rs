use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("settings.json")
}

pub fn load(config_dir: &Path) -> Result<Value, String> {
    let path = path(config_dir);
    match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Ok(Value::Object(Map::new())),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(v @ Value::Object(_)) => Ok(v),
            Ok(_) => Err(format!("{} is not a JSON object", path.display())),
            Err(e) => Err(format!("{}: {e}", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

pub fn save(config_dir: &Path, settings: &Value) -> Result<(), String> {
    let path = path(config_dir);
    let tmp = config_dir.join(".settings.json.tmp");
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())? + "\n";
    std::fs::create_dir_all(config_dir)
        .and_then(|_| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn keys(path: &str) -> Result<Vec<&str>, String> {
    let keys: Vec<&str> = path.split('.').collect();
    let ok = keys.iter().all(|k| {
        !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    });
    if ok {
        Ok(keys)
    } else {
        Err(format!(
            "bad setting path {path:?}: dotted names of letters, digits, _ and -"
        ))
    }
}

pub fn get<'a>(settings: &'a Value, path: &str) -> Option<&'a Value> {
    let mut at = settings;
    for k in keys(path).ok()? {
        at = at.get(k)?;
    }
    Some(at)
}

pub fn validate(path: &str, value: &Value) -> Result<(), String> {
    let keys = keys(path)?;
    let string_or_null = |what: &str| {
        if value.is_string() || value.is_null() {
            Ok(())
        } else {
            Err(format!("{what} must be a string"))
        }
    };
    match keys.as_slice() {
        ["provider"] => string_or_null("provider"),
        ["compact", "limit"] => match value {
            Value::Null => Ok(()),
            v if v.as_u64().is_some_and(|n| n > 0) => Ok(()),
            _ => Err(format!("{path} must be a positive integer")),
        },
        ["models", ..] => Err("a provider's model is providers.<name>.model".into()),
        ["providers"] => Err("set one provider: providers.<name>".into()),
        ["providers", _] => match value {
            Value::Null => Ok(()),
            Value::Object(p) => {
                let s = |k: &str| p.get(k).is_none_or(Value::is_string);
                if !(s("base_url") && s("model") && s("type") && s("api_key_env")) {
                    Err(format!(
                        "{path}: base_url, model, type and api_key_env are strings"
                    ))
                } else if p
                    .get("compact_limit")
                    .is_some_and(|v| !v.is_null() && v.as_u64().is_none())
                {
                    Err(format!(
                        "{path}: compact_limit must be a nonnegative integer"
                    ))
                } else if p.get("replay_reasoning").is_some_and(|v| !v.is_boolean()) {
                    Err(format!("{path}: replay_reasoning must be a boolean"))
                } else if p
                    .get("models")
                    .is_some_and(|v| !v.is_null() && !is_models(v))
                {
                    Err(format!("{path}: {MODELS}"))
                } else if let Some(api) = p.get("api").filter(|v| !v.is_null())
                    && !is_api(api)
                {
                    Err(format!("{path}: {API}"))
                } else if p.get("model").is_none() {
                    Err(format!("{path}: a provider needs a model"))
                } else if serde_json::from_value(value.clone())
                    .is_ok_and(|c| crate::provider::unconfigured(&c))
                {
                    Err(format!(
                        "{path}: a provider needs a base_url (or a Lua provider type)"
                    ))
                } else if p.get("cache").is_some_and(|v| !v.is_boolean()) {
                    Err(format!("{path}.cache must be a boolean"))
                } else if let Some(e) = ["headers", "body"]
                    .into_iter()
                    .find_map(|k| p.get(k).and_then(|v| extra(k, v).err()))
                {
                    Err(format!("{path}.{e}"))
                } else if p.contains_key("api_key") {
                    Err(format!(
                        "{path}: keys go in secrets.json (secrets/set), not settings"
                    ))
                } else if p
                    .get("supports_images")
                    .is_some_and(|v| !v.is_boolean() && !v.is_null())
                {
                    Err(format!("{path}: supports_images must be a boolean"))
                } else {
                    Ok(())
                }
            }
            _ => Err(format!("{path} is an object")),
        },
        ["providers", _, field] => match (*field, value) {
            (_, Value::Null) => Ok(()),
            (
                "base_url" | "model" | "type" | "api_key_env" | "reasoning_effort",
                Value::String(_),
            ) => Ok(()),
            ("stream_usage" | "replay_reasoning" | "supports_images" | "cache", Value::Bool(_)) => {
                Ok(())
            }
            ("compact_limit", v) if v.as_u64().is_some() => Ok(()),
            ("compact_limit", _) => Err(format!("{path} must be a nonnegative integer")),
            ("headers" | "body", v) => extra(field, v).map_err(|e| format!("{path}: {e}")),
            ("api", v) if is_api(v) => Ok(()),
            ("api", _) => Err(format!("{path}: {API}")),
            ("models", v) if is_models(v) => Ok(()),
            ("models", _) => Err(format!("{path}: {MODELS}")),
            ("api_key", _) => Err("keys go in secrets.json (secrets/set), not settings".into()),
            (
                "base_url" | "model" | "type" | "api_key_env" | "reasoning_effort" | "stream_usage"
                | "replay_reasoning" | "supports_images" | "cache",
                _,
            ) => Err(format!("{path} has the wrong type")),
            _ => Err(format!(
                "{path}: a provider's settings are base_url, model, models, type, api, api_key_env, reasoning_effort, stream_usage, replay_reasoning, supports_images, compact_limit, headers, body, and for Anthropic cache"
            )),
        },
        _ => Ok(()),
    }
}

const API: &str = "api is \"completions\", \"responses\" or \"anthropic\"";
const MODELS: &str = "models is a list of model names";

fn is_models(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.iter()
            .all(|m| m.as_str().is_some_and(|m| !m.trim().is_empty()))
    })
}

fn extra(key: &str, v: &Value) -> Result<(), String> {
    match (key, v) {
        ("headers", Value::Object(h)) if h.values().all(Value::is_string) => Ok(()),
        ("headers", _) => Err("headers maps names to strings".into()),
        (_, Value::Object(_)) => Ok(()),
        _ => Err("body is an object merged into each request".into()),
    }
}

fn is_api(v: &Value) -> bool {
    serde_json::from_value::<bone_proto::types::ProviderApi>(v.clone()).is_ok()
}

pub fn set(settings: &mut Value, path: &str, value: Value) -> Result<(), String> {
    validate(path, &value)?;
    let keys = keys(path)?;
    if !settings.is_object() {
        *settings = Value::Object(Map::new());
    }
    fn put(at: &mut Value, keys: &[&str], value: Value) {
        let Value::Object(map) = at else { return };
        if keys.len() == 1 {
            if value.is_null() {
                map.remove(keys[0]);
            } else {
                map.insert(keys[0].to_owned(), value);
            }
            return;
        }
        let child = map
            .entry(keys[0].to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !child.is_object() {
            if value.is_null() {
                return;
            }
            *child = Value::Object(Map::new());
        }
        put(child, &keys[1..], value);
        if child.as_object().is_some_and(Map::is_empty) {
            map.remove(keys[0]);
        }
    }
    put(settings, &keys, value);
    Ok(())
}

pub fn secrets_path(config_dir: &Path) -> PathBuf {
    config_dir.join("secrets.json")
}

pub fn load_secrets(config_dir: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(secrets_path(config_dir)) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| {
                format!(
                    "{} is not a JSON object",
                    secrets_path(config_dir).display()
                )
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(e) => Err(format!(
            "cannot read {}: {e}",
            secrets_path(config_dir).display()
        )),
    }
}

pub fn set_secret(
    config_dir: &Path,
    provider: &str,
    key: Option<&str>,
) -> Result<Vec<String>, String> {
    keys(provider)?;
    let mut secrets = load_secrets(config_dir)?;
    let map = secrets
        .as_object_mut()
        .expect("an object")
        .entry("providers")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(m) = map {
        match key {
            Some(k) => {
                m.insert(provider.to_owned(), Value::String(k.to_owned()));
            }
            None => {
                m.remove(provider);
            }
        }
    }
    let path = secrets_path(config_dir);
    let tmp = config_dir.join(".secrets.json.tmp");
    let text = serde_json::to_string_pretty(&secrets).map_err(|e| e.to_string())? + "\n";
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        #[cfg(unix)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        std::fs::rename(&tmp, &path)
    };
    write().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(secret_names(&secrets))
}

pub fn secret_names(secrets: &Value) -> Vec<String> {
    let mut names: Vec<String> = secrets
        .get("providers")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    names
}

pub fn chosen_provider<'a>(
    settings: &'a Value,
    providers: &std::collections::HashMap<String, crate::config::ProviderConfig>,
    configured: Option<&'a str>,
) -> Option<&'a str> {
    get(settings, "provider")
        .and_then(Value::as_str)
        .filter(|name| providers.contains_key(*name))
        .or(configured)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn set_get_reset_and_save() {
        let mut s = json!({});
        set(&mut s, "tui.tool_detail", json!("rows")).unwrap();
        set(&mut s, "providers.qwen.model", json!("big")).unwrap();
        assert_eq!(get(&s, "tui.tool_detail"), Some(&json!("rows")));
        assert_eq!(get(&s, "providers.qwen.model"), Some(&json!("big")));
        set(&mut s, "tui.tool_detail", Value::Null).unwrap();
        assert_eq!(
            s,
            json!({ "providers": { "qwen": { "model": "big" } } }),
            "empty tables go"
        );
        assert!(set(&mut s, "provider", json!(3)).is_err());
        assert!(set(&mut s, "bad path!", json!(1)).is_err());
        assert!(set(&mut s, "models.qwen", json!("x")).is_err());
        assert!(set(&mut s, "providers.qwen.api_key", json!("k")).is_err());
        assert!(set(&mut s, "providers.qwen.stream_usage", json!("yes")).is_err());
        assert!(set(&mut s, "providers.qwen.supports_images", json!("yes")).is_err());
        assert!(
            validate(
                "providers.qwen",
                &json!({"model":"q", "base_url":"http://localhost", "supports_images":1})
            )
            .is_err()
        );

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap(), json!({}));
        save(dir.path(), &s).unwrap();
        assert_eq!(load(dir.path()).unwrap(), s);
        std::fs::write(path(dir.path()), "[1]").unwrap();
        assert!(load(dir.path()).is_err());
    }

    #[test]
    fn reasoning_replay_validation() {
        let mut s = json!({});
        set(&mut s, "providers.qwen.replay_reasoning", json!(true)).unwrap();
        assert_eq!(
            get(&s, "providers.qwen.replay_reasoning"),
            Some(&json!(true))
        );
        assert!(validate("providers.qwen.replay_reasoning", &json!("true")).is_err());
        assert!(
            validate(
                "providers.qwen",
                &json!({
                    "base_url":"http://local/v1", "model":"m", "replay_reasoning":"true"
                })
            )
            .is_err()
        );
        set(&mut s, "providers.qwen.replay_reasoning", Value::Null).unwrap();
        assert_eq!(s, json!({}));
    }

    fn base() -> Value {
        json!({ "model": "m", "base_url": "http://localhost" })
    }

    fn with(field: &str, value: Value) -> Value {
        let mut v = base();
        v[field] = value;
        v
    }

    fn err(message: &str) -> Result<(), String> {
        Err(message.to_owned())
    }

    #[test]
    fn validate_accepts_and_rejects_settings_with_the_right_message() {
        let strings = "providers.x: base_url, model, type and api_key_env are strings";
        let secrets = "keys go in secrets.json (secrets/set), not settings";
        let limit = "compact_limit must be a nonnegative integer";
        let wrong = |f: &str| err(&format!("providers.x.{f} has the wrong type"));
        let mut cases: Vec<(String, Value, Result<(), String>)> = vec![
            ("provider".into(), json!("x"), Ok(())),
            ("provider".into(), Value::Null, Ok(())),
            (
                "provider".into(),
                json!(3),
                err("provider must be a string"),
            ),
            (
                "models.x".into(),
                json!("a"),
                err("a provider's model is providers.<name>.model"),
            ),
            (
                "providers".into(),
                json!({}),
                err("set one provider: providers.<name>"),
            ),
            ("tui.tool_detail".into(), json!("rows"), Ok(())),
            ("providers.x.y.z".into(), json!(1), Ok(())),
            ("providers.x".into(), base(), Ok(())),
            ("providers.x".into(), Value::Null, Ok(())),
            (
                "providers.x".into(),
                json!("m"),
                err("providers.x is an object"),
            ),
            (
                "providers.x".into(),
                json!({ "base_url": "http://localhost" }),
                err("providers.x: a provider needs a model"),
            ),
            (
                "providers.x".into(),
                json!({ "model": "m" }),
                err("providers.x: a provider needs a base_url (or a Lua provider type)"),
            ),
            (
                "providers.x".into(),
                with("compact_limit", json!(5)),
                Ok(()),
            ),
            (
                "providers.x".into(),
                with("compact_limit", Value::Null),
                Ok(()),
            ),
            (
                "providers.x".into(),
                with("replay_reasoning", json!(true)),
                Ok(()),
            ),
            ("providers.x".into(), with("models", json!(["a"])), Ok(())),
            ("providers.x".into(), with("models", Value::Null), Ok(())),
            (
                "providers.x".into(),
                with("api", json!("responses")),
                Ok(()),
            ),
            ("providers.x".into(), with("api", Value::Null), Ok(())),
            ("providers.x".into(), with("cache", json!(true)), Ok(())),
            (
                "providers.x".into(),
                with("headers", json!({"a": "b"})),
                Ok(()),
            ),
            ("providers.x".into(), with("body", json!({"a": 1})), Ok(())),
            (
                "providers.x".into(),
                with("supports_images", json!(false)),
                Ok(()),
            ),
            (
                "providers.x".into(),
                with("supports_images", Value::Null),
                Ok(()),
            ),
            (
                "providers.x".into(),
                with("compact_limit", json!(-1)),
                err(&format!("providers.x: {limit}")),
            ),
            (
                "providers.x".into(),
                with("compact_limit", json!(1.5)),
                err(&format!("providers.x: {limit}")),
            ),
            (
                "providers.x".into(),
                with("compact_limit", json!("5")),
                err(&format!("providers.x: {limit}")),
            ),
            (
                "providers.x".into(),
                with("replay_reasoning", json!("true")),
                err("providers.x: replay_reasoning must be a boolean"),
            ),
            (
                "providers.x".into(),
                with("models", json!("a")),
                err(&format!("providers.x: {MODELS}")),
            ),
            (
                "providers.x".into(),
                with("api", json!("bogus")),
                err(&format!("providers.x: {API}")),
            ),
            (
                "providers.x".into(),
                with("cache", json!(1)),
                err("providers.x.cache must be a boolean"),
            ),
            (
                "providers.x".into(),
                with("headers", json!({"a": 1})),
                err("providers.x.headers maps names to strings"),
            ),
            (
                "providers.x".into(),
                with("body", json!([])),
                err("providers.x.body is an object merged into each request"),
            ),
            (
                "providers.x".into(),
                with("api_key", json!("k")),
                err(&format!("providers.x: {secrets}")),
            ),
            (
                "providers.x".into(),
                with("supports_images", json!(1)),
                err("providers.x: supports_images must be a boolean"),
            ),
            ("providers.x.base_url".into(), json!("u"), Ok(())),
            ("providers.x.reasoning_effort".into(), json!("high"), Ok(())),
            ("providers.x.stream_usage".into(), json!(true), Ok(())),
            ("providers.x.compact_limit".into(), json!(0), Ok(())),
            ("providers.x.headers".into(), json!({"a": "b"}), Ok(())),
            ("providers.x.body".into(), json!({}), Ok(())),
            ("providers.x.body".into(), json!({"a": [1]}), Ok(())),
            ("providers.x.api".into(), json!("anthropic"), Ok(())),
            ("providers.x.models".into(), json!(["a"]), Ok(())),
            ("providers.x.cache".into(), json!(false), Ok(())),
            ("providers.x.model".into(), Value::Null, Ok(())),
            ("providers.x.api_key".into(), Value::Null, Ok(())),
            ("providers.x.frobnicate".into(), Value::Null, Ok(())),
            (
                "providers.x.compact_limit".into(),
                json!("x"),
                err(&format!("providers.x.{limit}")),
            ),
            (
                "providers.x.compact_limit".into(),
                json!(-3),
                err(&format!("providers.x.{limit}")),
            ),
            (
                "providers.x.headers".into(),
                json!({"a": 1}),
                err("providers.x.headers: headers maps names to strings"),
            ),
            (
                "providers.x.headers".into(),
                json!("s"),
                err("providers.x.headers: headers maps names to strings"),
            ),
            (
                "providers.x.body".into(),
                json!("s"),
                err("providers.x.body: body is an object merged into each request"),
            ),
            (
                "providers.x.body".into(),
                json!([1]),
                err("providers.x.body: body is an object merged into each request"),
            ),
            (
                "providers.x.api".into(),
                json!("bogus"),
                err(&format!("providers.x.api: {API}")),
            ),
            (
                "providers.x.api".into(),
                json!(3),
                err(&format!("providers.x.api: {API}")),
            ),
            (
                "providers.x.models".into(),
                json!("a"),
                err(&format!("providers.x.models: {MODELS}")),
            ),
            ("providers.x.api_key".into(), json!("k"), err(secrets)),
            ("compact.limit".into(), json!(1000), Ok(())),
            ("compact.limit".into(), Value::Null, Ok(())),
            (
                "compact.limit".into(),
                json!(0),
                err("compact.limit must be a positive integer"),
            ),
            (
                "compact.limit".into(),
                json!(-1),
                err("compact.limit must be a positive integer"),
            ),
            (
                "compact.limit".into(),
                json!(1.5),
                err("compact.limit must be a positive integer"),
            ),
            (
                "compact.limit".into(),
                json!("100"),
                err("compact.limit must be a positive integer"),
            ),
        ];
        for (field, value) in [
            ("base_url", json!(1)),
            ("model", json!(true)),
            ("type", json!(1)),
            ("api_key_env", json!(1)),
            ("reasoning_effort", json!(1)),
            ("stream_usage", json!("yes")),
            ("replay_reasoning", json!(1)),
            ("supports_images", json!("yes")),
            ("cache", json!("yes")),
        ] {
            cases.push((format!("providers.x.{field}"), value, wrong(field)));
        }
        for field in ["base_url", "model", "type", "api_key_env"] {
            cases.push(("providers.x".into(), with(field, json!(1)), err(strings)));
        }
        for (path, value, want) in cases {
            assert_eq!(validate(&path, &value), want, "{path} = {value}");
        }
        let unknown = validate("providers.x.frobnicate", &json!("a")).unwrap_err();
        assert!(
            unknown
                .starts_with("providers.x.frobnicate: a provider's settings are base_url, model"),
            "{unknown}"
        );
        let bad_path = validate("bad path", &json!(1)).unwrap_err();
        assert!(
            bad_path.starts_with("bad setting path \"bad path\""),
            "{bad_path}"
        );
        assert!(validate("a..b", &json!(1)).is_err());
        assert!(validate("", &json!(1)).is_err());
    }

    #[test]
    fn load_treats_blank_and_missing_files_as_empty_and_reports_unreadable_ones() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap(), json!({}));
        for blank in ["", "  \n\t\n"] {
            std::fs::write(path(dir.path()), blank).unwrap();
            assert_eq!(load(dir.path()).unwrap(), json!({}), "{blank:?}");
        }
        std::fs::write(path(dir.path()), "{ nope").unwrap();
        assert!(load(dir.path()).unwrap_err().contains("settings.json"));
        std::fs::remove_file(path(dir.path())).unwrap();
        std::fs::create_dir(path(dir.path())).unwrap();
        let e = load(dir.path()).unwrap_err();
        assert!(e.starts_with("cannot read "), "{e}");
    }

    #[test]
    fn load_secrets_reports_unreadable_files_but_not_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_secrets(dir.path()).unwrap(), json!({}));
        std::fs::create_dir(secrets_path(dir.path())).unwrap();
        let e = load_secrets(dir.path()).unwrap_err();
        assert!(e.starts_with("cannot read "), "{e}");
    }

    #[test]
    fn model_list_validation() {
        let mut s = json!({});
        set(&mut s, "providers.qwen.models", json!(["a", "b"])).unwrap();
        assert_eq!(get(&s, "providers.qwen.models"), Some(&json!(["a", "b"])));
        let bad = [json!("a"), json!([1]), json!([" "]), json!([""]), json!({})];
        for bad in bad {
            assert!(validate("providers.qwen.models", &bad).is_err(), "{bad}");
        }
        assert!(
            validate(
                "providers.qwen",
                &json!({ "base_url": "http://local/v1", "model": "m", "models": ["m", "n"] })
            )
            .is_ok()
        );
        assert!(
            validate(
                "providers.qwen",
                &json!({ "base_url": "http://local/v1", "model": "m", "models": [true] })
            )
            .is_err()
        );
    }
}
