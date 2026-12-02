//! 文件职责：执行有界数据校验、条件求值、草稿默认值和秘密占位合并。

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, Ipv6Addr};

use base64::Engine;
use regex::RegexBuilder;
use serde_json::{Map, Value, json};
use time::{
    Date, OffsetDateTime, Time, format_description::well_known::Rfc3339, macros::format_description,
};

use crate::form::{
    MAX_PLUGIN_FORM_BYTES, MAX_PLUGIN_FORM_NODES, PluginFormDefinition, PluginFormError,
    PluginFormFieldState, PluginFormIssue, issue,
};
use crate::form_schema::{
    escape, node_at_path, template_path, unescape, valid_index, valid_pointer,
};

pub(crate) fn check_budget(value: &Value) -> Result<(), PluginFormError> {
    fn visit(
        value: &Value,
        depth: usize,
        nodes: &mut usize,
        bytes: &mut usize,
    ) -> Result<(), PluginFormError> {
        *nodes += 1;
        *bytes += 16;
        if depth > 24 || *nodes > MAX_PLUGIN_FORM_NODES || *bytes > MAX_PLUGIN_FORM_BYTES {
            return Err(PluginFormError::InvalidValues);
        }
        match value {
            Value::String(text) => *bytes += text.len(),
            Value::Array(values) => {
                // 顶层字段声明最多512项，实际配置数组仍由数据验证限制为256。
                if values.len() > 512 {
                    return Err(PluginFormError::InvalidValues);
                }
                for item in values {
                    visit(item, depth + 1, nodes, bytes)?;
                }
            }
            Value::Object(values) => {
                if values.len() > 512 {
                    return Err(PluginFormError::InvalidValues);
                }
                for (key, item) in values {
                    *bytes += key.len();
                    visit(item, depth + 1, nodes, bytes)?;
                }
            }
            _ => {}
        }
        if *bytes > MAX_PLUGIN_FORM_BYTES {
            return Err(PluginFormError::InvalidValues);
        }
        Ok(())
    }
    visit(value, 0, &mut 0, &mut 0)
}

pub(crate) fn defaults(schema: &Value) -> Option<Value> {
    if let Some(value) = schema.get("default") {
        return Some(value.clone());
    }
    if schema["type"] == "object" {
        let mut values = Map::new();
        for (key, node) in schema["properties"].as_object()? {
            if let Some(value) = defaults(node) {
                values.insert(key.clone(), value);
            }
        }
        return Some(Value::Object(values));
    }
    if schema["type"] == "array" {
        return Some(json!([]));
    }
    None
}

pub(crate) fn fill_defaults(schema: &Value, value: &mut Value) {
    if let (Some(properties), Some(object)) =
        (schema["properties"].as_object(), value.as_object_mut())
    {
        for (key, node) in properties {
            if let Some(existing) = object.get_mut(key) {
                fill_defaults(node, existing);
            } else if let Some(default) = defaults(node) {
                object.insert(key.clone(), default);
            }
        }
    } else if let (Some(items), Some(array)) = (schema.get("items"), value.as_array_mut()) {
        for item in array {
            fill_defaults(items, item);
        }
    }
}

pub(crate) fn matches_type(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => {
            value.is_i64()
                || value.is_u64()
                || value
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && n.fract() == 0.0)
        }
        "number" => value.as_f64().is_some_and(f64::is_finite),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}

pub(crate) fn push_issue(output: &mut Vec<PluginFormIssue>, path: &str, code: &str) {
    if output.len() < 128 {
        output.push(issue(path, code));
    }
}

pub(crate) fn validate_node(
    schema: &Value,
    value: &Value,
    path: &str,
    errors: &mut Vec<PluginFormIssue>,
) {
    if errors.len() >= 128 {
        return;
    }
    let kind = schema["type"].as_str().unwrap_or("");
    if !matches_type(kind, value) {
        push_issue(errors, path, "type");
        return;
    }
    if let Some(options) = schema["enum"].as_array() {
        if !options.contains(value) {
            push_issue(errors, path, "enum");
        }
    }
    if let Some(expected) = schema.get("const") {
        if expected != value {
            push_issue(errors, path, "const");
        }
    }
    match kind {
        "object" => {
            let Some(object) = value.as_object() else {
                return;
            };
            let Some(properties) = schema["properties"].as_object() else {
                return;
            };
            if object.keys().any(|key| !properties.contains_key(key)) {
                push_issue(errors, path, "unknown_property");
            }
            for key in schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !object.contains_key(key) {
                    push_issue(errors, &format!("{path}/{}", escape(key)), "required");
                }
            }
            for (key, node) in properties {
                if let Some(child) = object.get(key) {
                    validate_node(node, child, &format!("{path}/{}", escape(key)), errors);
                }
            }
        }
        "array" => {
            let Some(values) = value.as_array() else {
                return;
            };
            let min = schema["minItems"].as_u64().unwrap_or(0) as usize;
            let max = schema["maxItems"].as_u64().unwrap_or(256).min(256) as usize;
            if values.len() < min {
                push_issue(errors, path, "min_items");
            }
            if values.len() > max {
                push_issue(errors, path, "max_items");
            }
            for (i, item) in values.iter().take(256).enumerate() {
                validate_node(&schema["items"], item, &format!("{path}/{i}"), errors);
            }
        }
        "string" => {
            let Some(text) = value.as_str() else { return };
            let length = text.chars().count();
            if length < schema["minLength"].as_u64().unwrap_or(0) as usize {
                push_issue(errors, path, "min_length");
            }
            if length > schema["maxLength"].as_u64().unwrap_or(16_384).min(16_384) as usize {
                push_issue(errors, path, "max_length");
                return;
            }
            if let Some(pattern) = schema["pattern"].as_str() {
                if !RegexBuilder::new(pattern)
                    .size_limit(262_144)
                    .build()
                    .is_ok_and(|r| r.is_match(text))
                {
                    push_issue(errors, path, "pattern");
                }
            }
            if let Some(format) = schema["format"].as_str() {
                if !valid_format(format, text) {
                    push_issue(errors, path, "format");
                }
            }
        }
        "integer" | "number" => {
            if let Some(min) = schema.get("minimum") {
                if number_compare(value, min) == Some(std::cmp::Ordering::Less) {
                    push_issue(errors, path, "minimum");
                }
            }
            if let Some(max) = schema.get("maximum") {
                if number_compare(value, max) == Some(std::cmp::Ordering::Greater) {
                    push_issue(errors, path, "maximum");
                }
            }
            if let Some(step) = schema.get("multipleOf") {
                if !multiple_of(value, step) {
                    push_issue(errors, path, "multiple_of");
                }
            }
        }
        _ => {}
    }
}

fn integer(value: &Value) -> Option<i128> {
    value
        .as_i64()
        .map(i128::from)
        .or_else(|| value.as_u64().map(i128::from))
}
fn number_compare(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    if let (Some(a), Some(b)) = (integer(a), integer(b)) {
        Some(a.cmp(&b))
    } else {
        a.as_f64()?.partial_cmp(&b.as_f64()?)
    }
}
fn multiple_of(value: &Value, step: &Value) -> bool {
    if let (Some(value), Some(step)) = (integer(value), integer(step)) {
        return step > 0 && value % step == 0;
    }
    let (Some(value), Some(step)) = (value.as_f64(), step.as_f64()) else {
        return false;
    };
    if step <= 0.0 {
        return false;
    }
    let quotient = value / step;
    quotient.is_finite()
        && (quotient - quotient.round()).abs()
            <= (quotient.abs() * f64::EPSILON * 4.0).clamp(1e-9, 1e-6)
}

pub(crate) fn valid_format(format: &str, text: &str) -> bool {
    match format {
        "date" => Date::parse(text, format_description!("[year]-[month]-[day]")).is_ok(),
        "date-time" => OffsetDateTime::parse(text, &Rfc3339).is_ok(),
        "time" => {
            Time::parse(text, format_description!("[hour]:[minute]")).is_ok()
                || Time::parse(text, format_description!("[hour]:[minute]:[second]")).is_ok()
                || OffsetDateTime::parse(&format!("2000-01-01T{text}"), &Rfc3339).is_ok()
        }
        "color" => {
            (text.len() == 7 || text.len() == 9)
                && text.starts_with('#')
                && text[1..].bytes().all(|b| b.is_ascii_hexdigit())
        }
        "hex" => text.len().is_multiple_of(2) && text.bytes().all(|b| b.is_ascii_hexdigit()),
        "bytes" => base64::engine::general_purpose::STANDARD
            .decode(text)
            .is_ok(),
        "ipv4" => text.parse::<Ipv4Addr>().is_ok(),
        "ipv6" => text.parse::<Ipv6Addr>().is_ok(),
        "macAddress" => {
            let delimiter = if text.contains(':') { ':' } else { '-' };
            let parts: Vec<_> = text.split(delimiter).collect();
            parts.len() == 6
                && parts
                    .iter()
                    .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        _ => false,
    }
}

pub(crate) fn expand_paths(template: &str, values: &Value) -> Vec<String> {
    fn walk(parts: &[&str], current: &Value, path: &str, out: &mut Vec<String>) {
        if out.len() >= MAX_PLUGIN_FORM_NODES {
            return;
        }
        let Some((head, tail)) = parts.split_first() else {
            out.push(path.to_owned());
            return;
        };
        if *head == "*" {
            if let Some(items) = current.as_array() {
                for (index, item) in items.iter().take(256).enumerate() {
                    walk(tail, item, &format!("{path}/{index}"), out);
                }
            }
        } else {
            let next = unescape(head)
                .and_then(|key| current.get(key))
                .unwrap_or(&Value::Null);
            walk(tail, next, &format!("{path}/{head}"), out);
        }
    }
    if !valid_pointer(template, true) {
        return Vec::new();
    }
    let mut output = Vec::new();
    let parts: Vec<_> = template[1..].split('/').collect();
    walk(&parts, values, "", &mut output);
    output
}

fn resolved_condition_path(template: &str, field_template: &str, concrete: &str) -> String {
    let indices: BTreeMap<usize, &str> = field_template
        .split('/')
        .zip(concrete.split('/'))
        .enumerate()
        .filter_map(|(index, (a, b))| (a == "*").then_some((index, b)))
        .collect();
    template
        .split('/')
        .enumerate()
        .map(|(index, part)| {
            if part == "*" {
                indices.get(&index).copied().unwrap_or("*")
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn condition_matches(condition: &Value, values: &Value, field_template: &str, path: &str) -> bool {
    if let Some(children) = condition["all"].as_array() {
        return children
            .iter()
            .all(|child| condition_matches(child, values, field_template, path));
    }
    if let Some(children) = condition["any"].as_array() {
        return children
            .iter()
            .any(|child| condition_matches(child, values, field_template, path));
    }
    let Some(source) = condition["path"].as_str() else {
        return false;
    };
    let source = resolved_condition_path(source, field_template, path);
    let current = values.pointer(&source);
    match condition["operator"].as_str().unwrap_or("") {
        "equals" => current.is_some_and(|value| Some(value) == condition.get("value")),
        "notEquals" => current.is_some_and(|value| Some(value) != condition.get("value")),
        "in" => current.is_some_and(|value| {
            condition["value"]
                .as_array()
                .is_some_and(|items| items.contains(value))
        }),
        "exists" => {
            current.is_some_and(|value| !value.is_null())
                == condition["value"].as_bool().unwrap_or(true)
        }
        _ => false,
    }
}

pub(crate) fn field_states(
    form: &PluginFormDefinition,
    values: &Value,
) -> Vec<PluginFormFieldState> {
    fn collect(
        form: &PluginFormDefinition,
        fields: &[Value],
        values: &Value,
        parent: Option<(&str, bool, bool)>,
        out: &mut Vec<PluginFormFieldState>,
    ) {
        for field in fields {
            let Some(template) = field["path"].as_str() else {
                continue;
            };
            for path in expand_paths(template, values) {
                if out.len() >= MAX_PLUGIN_FORM_NODES {
                    return;
                }
                if parent.is_some_and(|(prefix, _, _)| !path.starts_with(&format!("{prefix}/"))) {
                    continue;
                }
                let (_, parent_visible, parent_enabled) = parent.unwrap_or(("", true, true));
                let visible = parent_visible
                    && field
                        .get("visibleWhen")
                        .is_none_or(|c| condition_matches(c, values, template, &path));
                let enabled = parent_enabled
                    && field["component"] != "display"
                    && field
                        .get("enabledWhen")
                        .is_none_or(|c| condition_matches(c, values, template, &path));
                let required = base_required(form.data_schema(), &path)
                    || field
                        .get("requiredWhen")
                        .is_some_and(|c| condition_matches(c, values, template, &path));
                out.push(PluginFormFieldState {
                    path: path.clone(),
                    visible,
                    enabled,
                    required,
                });
                if let Some(children) = field["children"].as_array() {
                    collect(form, children, values, Some((&path, visible, enabled)), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    collect(form, form.fields(), values, None, &mut out);
    out
}

fn base_required(schema: &Value, path: &str) -> bool {
    let Some((parent, key)) = path.rsplit_once('/') else {
        return false;
    };
    let parent_node = if parent.is_empty() {
        Some(schema)
    } else {
        node_at_path(schema, parent)
    };
    parent_node.is_some_and(|node| {
        node["required"]
            .as_array()
            .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(key)))
    })
}

/// 只遍历实际数据节点，避免大量缺省字段耗尽展示状态预算后遗漏尾部秘密。
pub(crate) fn present_secret_paths(form: &PluginFormDefinition, values: &Value) -> Vec<String> {
    fn collect(form: &PluginFormDefinition, value: &Value, path: &str, output: &mut Vec<String>) {
        if !path.is_empty() && form.is_secret_path(path) {
            output.push(path.to_owned());
            return;
        }
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    collect(form, value, &format!("{path}/{}", escape(key)), output);
                }
            }
            Value::Array(items) => {
                for (index, value) in items.iter().enumerate() {
                    collect(form, value, &format!("{path}/{index}"), output);
                }
            }
            _ => {}
        }
    }
    let mut paths = Vec::new();
    collect(form, values, "", &mut paths);
    paths
}

pub(crate) fn merge_secrets(
    form: &PluginFormDefinition,
    schema: &Value,
    current: &Value,
    submitted: &mut Value,
    path: &str,
    used: &mut BTreeSet<String>,
    changes: Option<&BTreeMap<String, Option<String>>>,
) -> Result<(), PluginFormError> {
    if !path.is_empty() && form.is_secret_path(path) {
        // 新数组标量行以 null 表示尚未填写；旧秘密只能由独立变更明确替换或清除。
        if submitted.is_null()
            && changes.is_some_and(|changes| {
                changes.contains_key(path) || !current.pointer(path).is_some_and(Value::is_string)
            })
        {
            return Ok(());
        }
        let object = submitted
            .as_object()
            .filter(|object| object.len() == 1)
            .ok_or(PluginFormError::InvalidSecretReference)?;
        let source = object
            .get("$secret")
            .and_then(Value::as_str)
            .ok_or(PluginFormError::InvalidSecretReference)?;
        if !form.is_secret_path(source)
            || template_path(form.data_schema(), source) != template_path(form.data_schema(), path)
            || !used.insert(source.to_owned())
        {
            return Err(PluginFormError::InvalidSecretReference);
        }
        *submitted = current
            .pointer(source)
            .filter(|value| value.is_string())
            .cloned()
            .ok_or(PluginFormError::InvalidSecretReference)?;
        return Ok(());
    }
    if let Some(object) = submitted.as_object_mut() {
        if object.contains_key("$secret") {
            return Err(PluginFormError::InvalidSecretReference);
        }
        if let Some(properties) = schema["properties"].as_object() {
            for (key, node) in properties {
                let child_path = format!("{path}/{}", escape(key));
                if let Some(child) = object.get_mut(key) {
                    merge_secrets(form, node, current, child, &child_path, used, changes)?;
                } else if form.is_secret_path(&child_path)
                    && !changes.is_some_and(|changes| changes.contains_key(&child_path))
                {
                    if let Some(previous) = current
                        .pointer(&child_path)
                        .filter(|value| value.is_string())
                    {
                        // 数组位置变化后不能按新索引补入旧行秘密，必须显式携带原快照占位。
                        let template = template_path(form.data_schema(), &child_path)
                            .ok_or(PluginFormError::InvalidSecretReference)?;
                        if template.contains('*') {
                            return Err(PluginFormError::InvalidSecretReference);
                        }
                        object.insert(key.clone(), previous.clone());
                    }
                }
            }
        }
    } else if let Some(array) = submitted.as_array_mut() {
        for (index, item) in array.iter_mut().enumerate() {
            merge_secrets(
                form,
                &schema["items"],
                current,
                item,
                &format!("{path}/{index}"),
                used,
                changes,
            )?;
        }
    }
    Ok(())
}

/// 清除数组中的秘密只留下未填写空槽；删除行必须由明确的数组结构编辑完成。
pub(crate) fn set_secret_at_path(
    value: &mut Value,
    path: &str,
    replacement: Option<Value>,
) -> Result<(), PluginFormError> {
    let replacement = if replacement.is_none()
        && path
            .rsplit_once('/')
            .is_some_and(|(parent, _)| value.pointer(parent).is_some_and(Value::is_array))
    {
        Some(Value::Null)
    } else {
        replacement
    };
    set_at_path(value, path, replacement, false)
}

pub(crate) fn set_at_path(
    value: &mut Value,
    path: &str,
    replacement: Option<Value>,
    create_parents: bool,
) -> Result<(), PluginFormError> {
    if !valid_pointer(path, false) {
        return Err(PluginFormError::InvalidPath);
    }
    let parts: Vec<String> = path[1..]
        .split('/')
        .map(unescape)
        .collect::<Option<_>>()
        .ok_or(PluginFormError::InvalidPath)?;
    let (last, parents) = parts.split_last().ok_or(PluginFormError::InvalidPath)?;
    let mut current = value;
    for part in parents {
        current = if current.is_array() {
            if !valid_index(part) {
                return Err(PluginFormError::InvalidPath);
            }
            current
                .get_mut(
                    part.parse::<usize>()
                        .map_err(|_| PluginFormError::InvalidPath)?,
                )
                .ok_or(PluginFormError::InvalidPath)?
        } else {
            let object = current
                .as_object_mut()
                .ok_or(PluginFormError::InvalidPath)?;
            if create_parents && !object.contains_key(part) {
                object.insert(part.clone(), json!({}));
            }
            object.get_mut(part).ok_or(PluginFormError::InvalidPath)?
        };
    }
    if let Some(object) = current.as_object_mut() {
        match replacement {
            Some(replacement) => {
                object.insert(last.clone(), replacement);
            }
            None => {
                object.remove(last);
            }
        }
    } else if let Some(array) = current.as_array_mut() {
        if !valid_index(last) {
            return Err(PluginFormError::InvalidPath);
        }
        let index = last
            .parse::<usize>()
            .map_err(|_| PluginFormError::InvalidPath)?;
        if index >= array.len() {
            return Err(PluginFormError::InvalidPath);
        }
        match replacement {
            Some(replacement) => array[index] = replacement,
            None => {
                array.remove(index);
            }
        }
    } else {
        return Err(PluginFormError::InvalidPath);
    }
    Ok(())
}
