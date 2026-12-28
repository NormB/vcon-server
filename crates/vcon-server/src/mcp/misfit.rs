// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What is wrong with the arguments of a tool call, in words for the agent
//! that sent them. All of it comes from the tool's own schema: nothing that
//! was sent is repeated, not even the name of an argument the tool does not
//! know, since either may be a secret.

use rmcp::model::{JsonObject, Tool};
use serde_json::Value;

/// How the arguments of a call differ from the schema of its tool. It is
/// worked out before the tool runs, which takes them; for arguments that fit
/// it holds nothing.
#[derive(Debug)]
pub(super) struct Misfit<'a> {
    tool: &'a Tool,
    missing: Vec<&'a str>,
    malformed: Vec<&'a str>,
    unknown: bool,
}

impl<'a> Misfit<'a> {
    pub(super) fn of(tool: &'a Tool, arguments: &JsonObject) -> Misfit<'a> {
        let required = tool.input_schema.get("required").and_then(Value::as_array);
        let mut misfit = Misfit {
            tool,
            missing: required
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|name| !arguments.contains_key(*name))
                .collect(),
            malformed: Vec::new(),
            unknown: false,
        };
        let taken = properties(tool);
        for (name, value) in arguments {
            match taken.and_then(|taken| taken.get_key_value(name)) {
                None => misfit.unknown = true,
                Some((name, schema)) if !fits(schema, value) => misfit.malformed.push(name),
                Some(_) => {}
            }
        }
        misfit
    }

    /// The sentences for the agent. `malformed` is an argument whose text
    /// the tool cannot read, which no schema says.
    pub(super) fn detail(mut self, malformed: Option<&'a str>) -> String {
        self.malformed.extend(malformed);
        let mut said = Vec::new();
        if !self.missing.is_empty() {
            let verb = if self.missing.len() == 1 { "is" } else { "are" };
            said.push(format!("{} {verb} missing.", listed(self.missing)));
        }
        if !self.malformed.is_empty() {
            let verb = if self.malformed.len() == 1 {
                "has"
            } else {
                "have"
            };
            said.push(format!("{} {verb} the wrong form.", listed(self.malformed)));
        }
        if self.unknown {
            said.push("An argument has a name that the tool does not take.".to_owned());
        }
        let taken: Vec<&str> = properties(self.tool)
            .into_iter()
            .flat_map(|taken| taken.keys().map(String::as_str))
            .collect();
        said.push(if taken.is_empty() {
            "The tool takes no arguments.".to_owned()
        } else {
            format!("The tool takes {}.", listed(taken))
        });
        said.join(" ")
    }
}

/// The arguments a tool takes, each with its schema.
fn properties(tool: &Tool) -> Option<&JsonObject> {
    tool.input_schema.get("properties")?.as_object()
}

/// Whether `value` has a type that `schema` names. Bounds are the tool's own
/// check, but for the sign: a number that must not be negative is none.
fn fits(schema: &Value, value: &Value) -> bool {
    let is = |name: &str| match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "integer" => value.is_u64() || value.is_i64() && schema.get("minimum").is_none(),
        "array" => value.as_array().is_some_and(|items| {
            let item = schema.get("items");
            item.is_none_or(|item| items.iter().all(|value| fits(item, value)))
        }),
        _ => true,
    };
    match schema.get("type") {
        Some(Value::String(name)) => is(name),
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).any(is),
        _ => true,
    }
}

/// `names` in order, as a sentence lists them: `a, b and c`.
pub(super) fn listed(mut names: Vec<&str>) -> String {
    names.sort_unstable();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What is told of `arguments` for the server's tool `name`.
    fn told(name: &str, arguments: Value) -> String {
        let tools = crate::mcp::tools();
        let spec = tools
            .iter()
            .find(|spec| spec.tool.name == name)
            .expect("a tool of the server");
        let Value::Object(arguments) = arguments else {
            panic!("arguments are an object")
        };
        Misfit::of(&spec.tool, &arguments).detail(None)
    }

    #[test]
    fn what_is_missing_malformed_or_unknown_is_told_by_the_schemas_names() {
        let get = "The tool takes cursor, max_bytes, purpose and uuid.";
        let list = "The tool takes cursor, limit, max_bytes, purpose, since and until.";
        let create = "The tool takes expires_in_days, label, no_expiry, scopes and tenant.";
        let retention = "The tool takes id and retention.";
        for (tool, arguments, says) in [
            ("vcon_get", json!({}), format!("uuid is missing. {get}")),
            (
                "vcon_get",
                json!({"uuid": 7, "max_bytes": -1, "purpose": null}),
                format!("max_bytes and uuid have the wrong form. {get}"),
            ),
            (
                "vcon_list",
                json!({"limit": "5"}),
                format!("limit has the wrong form. {list}"),
            ),
            (
                "vcon_list",
                json!({"limit": 1.5}),
                format!("limit has the wrong form. {list}"),
            ),
            (
                "admin_key_create",
                json!({}),
                format!("label, scopes and tenant are missing. {create}"),
            ),
            (
                "admin_key_create",
                json!({"tenant": "t", "label": "l", "scopes": ["read", 7]}),
                format!("scopes has the wrong form. {create}"),
            ),
            (
                "admin_tenant_retention",
                json!({"id": "i"}),
                format!("retention is missing. {retention}"),
            ),
        ] {
            assert_eq!(told(tool, arguments.clone()), says, "{tool} {arguments}");
        }
    }

    #[test]
    fn nothing_that_was_sent_is_repeated() {
        let says = told(
            "vcon_get",
            json!({"sekret-name": "sekret", "uuid": ["sekret"], "cursor": {"sekret": 1}}),
        );
        assert!(!says.contains("sekret"), "{says}");
        assert!(
            says.contains("cursor and uuid have the wrong form.")
                && says.contains("An argument has a name that the tool does not take."),
            "{says}"
        );
    }

    /// A value the type of a tool takes is not called malformed.
    #[test]
    fn arguments_that_fit_are_told_the_names_alone() {
        for (tool, arguments) in [
            (
                "vcon_get",
                json!({"uuid": "u", "cursor": null, "max_bytes": 1}),
            ),
            (
                "admin_key_create",
                json!({"tenant": "t", "label": "l", "scopes": [], "expires_in_days": -1,
                       "no_expiry": true}),
            ),
            (
                "admin_tenant_retention",
                json!({"id": "i", "retention": null}),
            ),
        ] {
            let says = told(tool, arguments);
            assert!(says.starts_with("The tool takes "), "{tool}: {says}");
        }
    }
}
