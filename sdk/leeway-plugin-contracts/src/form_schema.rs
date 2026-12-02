//! 文件职责：严格校验 Form Schema 子集、字段类型、模板路径和无环依赖。

use std::collections::{BTreeMap, BTreeSet};

use regex::RegexBuilder;
use serde_json::{Map, Value};

use crate::form::{MAX_PLUGIN_FORM_NODES, PluginFormError};
use crate::{form_migration, form_values};

const INVALID: PluginFormError = PluginFormError::InvalidDefinition;

pub(crate) fn validate_definition(
    form: &Value,
) -> Result<BTreeMap<String, Value>, PluginFormError> {
    let object = strict_object(
        form,
        &[
            "schemaVersion",
            "dataSchema",
            "fields",
            "savePolicy",
            "applyPolicy",
            "configVersion",
            "migrations",
        ],
    )?;
    if object.get("schemaVersion").and_then(Value::as_u64) != Some(1)
        || !matches!(
            object.get("savePolicy").and_then(Value::as_str),
            Some("explicit" | "debounced")
        )
        || object
            .get("applyPolicy")
            .is_some_and(|v| !matches!(v.as_str(), Some("immediate" | "requiresRestart")))
        || object.get("configVersion").is_some_and(|v| {
            !v.as_u64()
                .is_some_and(|n| (1..=u64::from(u32::MAX)).contains(&n))
        })
    {
        return Err(INVALID);
    }
    let schema = object.get("dataSchema").ok_or(INVALID)?;
    if schema["type"] != "object" {
        return Err(INVALID);
    }
    let mut budget = 1_024;
    validate_schema(schema, 0, &mut budget)?;
    let fields = object
        .get("fields")
        .and_then(Value::as_array)
        .ok_or(INVALID)?;
    if fields.is_empty() || fields.len() > 512 {
        return Err(INVALID);
    }
    let mut flat = BTreeMap::new();
    let mut graph = BTreeMap::new();
    collect_fields(fields, schema, None, 0, &mut flat, &mut graph)?;
    for (path, dependencies) in &graph {
        for source in dependencies {
            let Some(field) = flat.get(source) else {
                return Err(INVALID);
            };
            if is_secret(field) || !compatible_wildcards(path, source) {
                return Err(INVALID);
            }
        }
    }
    for (path, field) in &flat {
        if let Some(source) = field.get("optionsSource") {
            if source["kind"] == "fieldOptions" {
                let source_path = format!("/{}", source["sourceId"].as_str().ok_or(INVALID)?);
                let source_field = flat.get(&source_path).ok_or(INVALID)?;
                let source_node = node_at_path(schema, &source_path).ok_or(INVALID)?;
                if is_secret(source_field)
                    || source_node["type"] != "array"
                    || flat.iter().any(|(path, field)| {
                        path.starts_with(&format!("{source_path}/")) && is_secret(field)
                    })
                {
                    return Err(INVALID);
                }
                let target_node = node_at_path(schema, path).ok_or(INVALID)?;
                let target = if field["component"] == "multiSelect" {
                    &target_node["items"]
                } else {
                    target_node
                };
                let item_type = source_node["items"]["type"].as_str().ok_or(INVALID)?;
                if !matches!(item_type, "string" | "number" | "integer" | "boolean")
                    || (source_node["items"]["type"] != target["type"]
                        && !(item_type == "integer" && target["type"] == "number"))
                {
                    return Err(INVALID);
                }
            }
        }
    }
    let mut visited = BTreeSet::new();
    let mut active = BTreeSet::new();
    for path in graph.keys() {
        visit(path, &graph, &mut visited, &mut active)?;
    }
    // 对所有祖先默认对象逐层扫描，防止把秘密藏在父对象或数组默认值里。
    reject_embedded_secrets(schema, "", &flat)?;
    form_migration::validate(form, &flat)?;
    Ok(flat)
}

fn validate_schema(
    schema: &Value,
    depth: usize,
    budget: &mut usize,
) -> Result<(), PluginFormError> {
    if depth > 8 || *budget == 0 {
        return Err(INVALID);
    }
    *budget -= 1;
    let object = strict_object(
        schema,
        &[
            "$schema",
            "type",
            "title",
            "description",
            "properties",
            "required",
            "additionalProperties",
            "items",
            "minItems",
            "maxItems",
            "minLength",
            "maxLength",
            "minimum",
            "maximum",
            "multipleOf",
            "pattern",
            "format",
            "enum",
            "const",
            "default",
        ],
    )?;
    let kind = object.get("type").and_then(Value::as_str).ok_or(INVALID)?;
    if !matches!(
        kind,
        "object" | "array" | "string" | "integer" | "number" | "boolean" | "null"
    ) || object
        .get("$schema")
        .is_some_and(|v| v != "https://json-schema.org/draft/2020-12/schema")
        || object.get("title").is_some_and(|v| !bounded_text(v, 256))
        || object
            .get("description")
            .is_some_and(|v| !bounded_text(v, 1024))
    {
        return Err(INVALID);
    }
    for key in ["properties", "required", "additionalProperties"] {
        if object.contains_key(key) && kind != "object" {
            return Err(INVALID);
        }
    }
    for key in ["items", "minItems", "maxItems"] {
        if object.contains_key(key) && kind != "array" {
            return Err(INVALID);
        }
    }
    for key in ["minLength", "maxLength", "pattern", "format"] {
        if object.contains_key(key) && kind != "string" {
            return Err(INVALID);
        }
    }
    for key in ["minimum", "maximum", "multipleOf"] {
        if object.contains_key(key) && !matches!(kind, "integer" | "number") {
            return Err(INVALID);
        }
    }
    if kind == "object" {
        if object
            .get("additionalProperties")
            .is_some_and(|v| v != false)
        {
            return Err(INVALID);
        }
        let properties = object
            .get("properties")
            .and_then(Value::as_object)
            .ok_or(INVALID)?;
        if properties.len() > 128 {
            return Err(INVALID);
        }
        for (key, child) in properties {
            if !valid_identifier(key) {
                return Err(INVALID);
            }
            validate_schema(child, depth + 1, budget)?;
        }
        if let Some(required) = object.get("required") {
            let values = required.as_array().ok_or(INVALID)?;
            let mut seen = BTreeSet::new();
            if values.len() > 128 {
                return Err(INVALID);
            }
            for value in values {
                let key = value.as_str().ok_or(INVALID)?;
                if !properties.contains_key(key) || !seen.insert(key) {
                    return Err(INVALID);
                }
            }
        }
    }
    if kind == "array" {
        validate_schema(object.get("items").ok_or(INVALID)?, depth + 1, budget)?;
        bounded_integer_range(object, "minItems", "maxItems", 256)?;
    }
    if kind == "string" {
        bounded_integer_range(object, "minLength", "maxLength", 16_384)?;
        if let Some(pattern) = object.get("pattern") {
            let pattern = pattern.as_str().filter(|p| p.len() <= 256).ok_or(INVALID)?;
            RegexBuilder::new(pattern)
                .size_limit(262_144)
                .build()
                .map_err(|_| INVALID)?;
        }
        if let Some(format) = object.get("format") {
            if !matches!(
                format.as_str(),
                Some(
                    "date"
                        | "time"
                        | "date-time"
                        | "color"
                        | "hex"
                        | "bytes"
                        | "ipv4"
                        | "ipv6"
                        | "macAddress"
                )
            ) {
                return Err(INVALID);
            }
        }
    }
    if matches!(kind, "integer" | "number") {
        for key in ["minimum", "maximum", "multipleOf"] {
            if object
                .get(key)
                .is_some_and(|v| !v.as_f64().is_some_and(f64::is_finite))
            {
                return Err(INVALID);
            }
        }
        if let (Some(min), Some(max)) = (schema["minimum"].as_f64(), schema["maximum"].as_f64()) {
            if min > max {
                return Err(INVALID);
            }
        }
        if schema
            .get("multipleOf")
            .is_some_and(|v| v.as_f64().is_none_or(|x| x <= 0.0))
        {
            return Err(INVALID);
        }
    }
    if let Some(values) = object.get("enum") {
        let values = values.as_array().ok_or(INVALID)?;
        if values.is_empty() || values.len() > 128 {
            return Err(INVALID);
        }
        for (i, value) in values.iter().enumerate() {
            if value.is_object()
                || value.is_array()
                || !form_values::matches_type(kind, value)
                || values[..i].contains(value)
            {
                return Err(INVALID);
            }
        }
    }
    if let Some(value) = object.get("const") {
        if value.is_object() || value.is_array() || !form_values::matches_type(kind, value) {
            return Err(INVALID);
        }
        if object
            .get("enum")
            .is_some_and(|v| v.as_array().is_none_or(|a| !a.contains(value)))
        {
            return Err(INVALID);
        }
    }
    if let Some(default) = object.get("default") {
        let mut errors = Vec::new();
        form_values::validate_node(schema, default, "", &mut errors);
        if !errors.is_empty() {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn collect_fields(
    fields: &[Value],
    schema: &Value,
    parent: Option<(&str, &str)>,
    depth: usize,
    flat: &mut BTreeMap<String, Value>,
    graph: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), PluginFormError> {
    if depth > 5 {
        return Err(INVALID);
    }
    for field in fields {
        if flat.len() >= 512 {
            return Err(INVALID);
        }
        let object = strict_object(
            field,
            &[
                "path",
                "component",
                "label",
                "help",
                "placeholder",
                "options",
                "optionsSource",
                "visibleWhen",
                "enabledWhen",
                "requiredWhen",
                "children",
                "width",
                "rows",
                "secret",
            ],
        )?;
        let path = object
            .get("path")
            .and_then(Value::as_str)
            .filter(|p| valid_pointer(p, true))
            .ok_or(INVALID)?;
        let node = node_at_path(schema, path).ok_or(INVALID)?;
        let component = object
            .get("component")
            .and_then(Value::as_str)
            .ok_or(INVALID)?;
        if !compatible_component(component, node["type"].as_str().ok_or(INVALID)?)
            || !localized(object.get("label").ok_or(INVALID)?)
            || object.get("help").is_some_and(|v| !localized(v))
            || object.get("placeholder").is_some_and(|v| !localized(v))
            || object.get("secret").is_some_and(|v| !v.is_boolean())
            || object
                .get("width")
                .is_some_and(|v| !matches!(v.as_str(), Some("auto" | "half" | "full")))
            || object
                .get("rows")
                .is_some_and(|v| !v.as_u64().is_some_and(|n| (2..=20).contains(&n)))
        {
            return Err(INVALID);
        }
        if component == "slider"
            && (node["minimum"].as_f64().is_none() || node["maximum"].as_f64().is_none())
        {
            return Err(INVALID);
        }
        if is_secret(field) && node["type"] != "string" {
            return Err(INVALID);
        }
        if let Some((parent_path, parent_kind)) = parent {
            let prefix = if parent_kind == "array" {
                format!("{parent_path}/*")
            } else {
                format!("{parent_path}/")
            };
            if !(path.starts_with(&prefix)
                && (parent_kind != "array"
                    || path.len() == prefix.len()
                    || path[prefix.len()..].starts_with('/')))
            {
                return Err(INVALID);
            }
        } else if path.contains('*') {
            return Err(INVALID);
        }
        if flat.insert(path.to_owned(), field.clone()).is_some() {
            return Err(INVALID);
        }
        let mut dependencies = BTreeSet::new();
        if let Some((parent_path, _)) = parent {
            dependencies.insert(parent_path.to_owned());
        }
        for key in ["visibleWhen", "enabledWhen", "requiredWhen"] {
            if let Some(condition) = object.get(key) {
                let mut count = 0;
                condition_paths(condition, 0, &mut count, &mut dependencies)?;
            }
        }
        if let Some(source) = object.get("optionsSource") {
            if object.contains_key("options")
                || !matches!(component, "select" | "radio" | "segmented" | "multiSelect")
            {
                return Err(INVALID);
            }
            let source = strict_object(source, &["kind", "sourceId", "timeoutMs", "maxResults"])?;
            if !matches!(
                source.get("kind").and_then(Value::as_str),
                Some("registeredCapability" | "fieldOptions" | "pluginReadOnly")
            ) || !source
                .get("sourceId")
                .and_then(Value::as_str)
                .is_some_and(valid_source_identifier)
                || source
                    .get("timeoutMs")
                    .is_some_and(|v| !v.as_u64().is_some_and(|n| (100..=10_000).contains(&n)))
                || source
                    .get("maxResults")
                    .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=256).contains(&n)))
            {
                return Err(INVALID);
            }
            if source["kind"] == "fieldOptions" {
                dependencies.insert(format!("/{}", source["sourceId"].as_str().ok_or(INVALID)?));
            }
        }
        if let Some(options) = object.get("options") {
            if !matches!(component, "select" | "radio" | "segmented" | "multiSelect") {
                return Err(INVALID);
            }
            let options = options.as_array().ok_or(INVALID)?;
            if options.len() > 128 {
                return Err(INVALID);
            }
            let value_schema = if component == "multiSelect" {
                &node["items"]
            } else {
                node
            };
            let mut seen = Vec::new();
            for option in options {
                let option = strict_object(option, &["value", "label"])?;
                let value = option.get("value").ok_or(INVALID)?;
                if !localized(option.get("label").ok_or(INVALID)?)
                    || seen.contains(&value)
                    || value.is_array()
                    || value.is_object()
                    || value.is_null()
                {
                    return Err(INVALID);
                }
                let mut errors = Vec::new();
                form_values::validate_node(value_schema, value, "", &mut errors);
                if !errors.is_empty() {
                    return Err(INVALID);
                }
                seen.push(value);
            }
        }
        graph.insert(path.to_owned(), dependencies);
        if let Some(children) = object.get("children") {
            if !matches!(component, "array" | "group") {
                return Err(INVALID);
            }
            let children = children.as_array().ok_or(INVALID)?;
            if children.len() > 128 {
                return Err(INVALID);
            }
            collect_fields(
                children,
                schema,
                Some((path, component)),
                depth + 1,
                flat,
                graph,
            )?;
        } else if matches!(component, "array" | "group") {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn compatible_component(component: &str, kind: &str) -> bool {
    match component {
        "text" | "textarea" | "password" | "date" | "time" | "datetime" | "color" | "file"
        | "directory" => kind == "string",
        "integer" => kind == "integer",
        "number" | "stepper" | "slider" => matches!(kind, "integer" | "number"),
        "switch" | "checkbox" => kind == "boolean",
        "radio" | "select" | "segmented" => {
            matches!(kind, "string" | "integer" | "number" | "boolean")
        }
        "multiSelect" | "array" => kind == "array",
        "group" => kind == "object",
        "display" => true,
        _ => false,
    }
}

fn condition_paths(
    condition: &Value,
    depth: usize,
    count: &mut usize,
    output: &mut BTreeSet<String>,
) -> Result<(), PluginFormError> {
    *count += 1;
    if depth > 6 || *count > 64 {
        return Err(INVALID);
    }
    let object = condition.as_object().ok_or(INVALID)?;
    if let Some(path) = object.get("path") {
        let object = strict_object(condition, &["path", "operator", "value"])?;
        let path = path
            .as_str()
            .filter(|p| valid_pointer(p, true))
            .ok_or(INVALID)?;
        let operator = object
            .get("operator")
            .and_then(Value::as_str)
            .ok_or(INVALID)?;
        match operator {
            "equals" | "notEquals" if object.contains_key("value") => {}
            "in" if object.get("value").is_some_and(|v| {
                v.as_array()
                    .is_some_and(|a| !a.is_empty() && a.len() <= 128)
            }) => {}
            "exists" if !object.contains_key("value") || object["value"].is_boolean() => {}
            _ => return Err(INVALID),
        }
        output.insert(path.to_owned());
    } else {
        if object.len() != 1 {
            return Err(INVALID);
        }
        let children = object
            .get("all")
            .or_else(|| object.get("any"))
            .and_then(Value::as_array)
            .ok_or(INVALID)?;
        if children.is_empty() || children.len() > 8 {
            return Err(INVALID);
        }
        for child in children {
            condition_paths(child, depth + 1, count, output)?;
        }
    }
    Ok(())
}

fn visit(
    path: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    visited: &mut BTreeSet<String>,
    active: &mut BTreeSet<String>,
) -> Result<(), PluginFormError> {
    if active.contains(path) {
        return Err(INVALID);
    }
    if visited.contains(path) {
        return Ok(());
    }
    active.insert(path.to_owned());
    for next in graph.get(path).ok_or(INVALID)? {
        visit(next, graph, visited, active)?;
    }
    active.remove(path);
    visited.insert(path.to_owned());
    Ok(())
}

fn reject_embedded_secrets(
    schema: &Value,
    path: &str,
    fields: &BTreeMap<String, Value>,
) -> Result<(), PluginFormError> {
    if fields.get(path).is_some_and(is_secret)
        && ["default", "const", "enum"]
            .iter()
            .any(|k| schema.get(*k).is_some())
    {
        return Err(INVALID);
    }
    if let Some(default) = schema.get("default") {
        for (secret_path, field) in fields {
            if !is_secret(field) || !secret_path.starts_with(&format!("{path}/")) {
                continue;
            }
            let relative = &secret_path[path.len()..];
            if !form_values::expand_paths(relative, default)
                .iter()
                .all(|p| default.pointer(p).is_none())
            {
                return Err(INVALID);
            }
        }
    }
    if let Some(properties) = schema["properties"].as_object() {
        for (key, child) in properties {
            reject_embedded_secrets(child, &format!("{path}/{}", escape(key)), fields)?;
        }
    }
    if let Some(items) = schema.get("items") {
        reject_embedded_secrets(items, &format!("{path}/*"), fields)?;
    }
    Ok(())
}

pub(crate) fn node_at_path<'a>(schema: &'a Value, path: &str) -> Option<&'a Value> {
    if !valid_pointer(path, true) {
        return None;
    }
    let mut current = schema;
    for segment in path[1..].split('/') {
        let key = unescape(segment)?;
        current = if current["type"] == "array" {
            if key != "*" && !valid_index(&key) {
                return None;
            }
            current.get("items")?
        } else {
            current.get("properties")?.get(&key)?
        };
    }
    Some(current)
}

pub(crate) fn template_path(schema: &Value, path: &str) -> Option<String> {
    if !valid_pointer(path, true) {
        return None;
    }
    let mut current = schema;
    let mut output = String::new();
    for segment in path[1..].split('/') {
        let key = unescape(segment)?;
        output.push('/');
        if current["type"] == "array" {
            if key != "*" && !valid_index(&key) {
                return None;
            }
            output.push('*');
            current = current.get("items")?;
        } else {
            output.push_str(segment);
            current = current.get("properties")?.get(&key)?;
        }
    }
    Some(output)
}

pub(crate) fn valid_pointer(path: &str, templates: bool) -> bool {
    path.starts_with('/')
        && path.len() <= 256
        && path.len() > 1
        && path[1..].split('/').all(|segment| {
            !segment.is_empty()
                && unescape(segment).is_some()
                && (templates || segment != "*")
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"~_-*".contains(&b))
        })
}

pub(crate) fn unescape(segment: &str) -> Option<String> {
    let mut output = String::new();
    let mut chars = segment.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' {
            output.push(match chars.next()? {
                '0' => '~',
                '1' => '/',
                _ => return None,
            });
        } else {
            output.push(ch);
        }
    }
    Some(output)
}

pub(crate) fn escape(value: &str) -> String {
    value.replace('~', "~0").replace('/', "~1")
}
pub(crate) fn valid_index(value: &str) -> bool {
    !value.is_empty()
        && (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<usize>().is_ok_and(|n| n < 256)
}
fn valid_identifier(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn valid_source_identifier(value: &str) -> bool {
    valid_identifier(value) && value.as_bytes()[0].is_ascii_lowercase()
}
fn bounded_text(value: &Value, max: usize) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.chars().count() <= max)
}
fn localized(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.chars().count() <= 1024)
        || value.as_object().is_some_and(|m| {
            !m.is_empty()
                && m.len() <= 32
                && m.iter().all(|(key, value)| {
                    key.len() <= 32
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        && bounded_text(value, 1024)
                })
        })
}
fn is_secret(field: &Value) -> bool {
    field["secret"] == true || field["component"] == "password"
}
pub(crate) fn strict_object<'a>(
    value: &'a Value,
    allowed: &[&str],
) -> Result<&'a Map<String, Value>, PluginFormError> {
    let object = value.as_object().ok_or(INVALID)?;
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(INVALID);
    }
    Ok(object)
}
fn bounded_integer_range(
    object: &Map<String, Value>,
    min: &str,
    max: &str,
    limit: u64,
) -> Result<(), PluginFormError> {
    for key in [min, max] {
        if object
            .get(key)
            .is_some_and(|v| !v.as_u64().is_some_and(|n| n <= limit))
        {
            return Err(INVALID);
        }
    }
    if object.get(min).and_then(Value::as_u64).unwrap_or(0)
        > object.get(max).and_then(Value::as_u64).unwrap_or(limit)
    {
        return Err(INVALID);
    }
    Ok(())
}
fn compatible_wildcards(target: &str, source: &str) -> bool {
    let target_parts: Vec<_> = target.split('/').collect();
    let source_parts: Vec<_> = source.split('/').collect();
    source_parts
        .iter()
        .enumerate()
        .filter(|(_, p)| **p == "*")
        .all(|(i, _)| target_parts.get(i) == Some(&"*") && target_parts[..i] == source_parts[..i])
}

/// 对共享数据预算进行编译期约束，避免未来字段展开上限误改。
const _: () = assert!(MAX_PLUGIN_FORM_NODES >= 512);
