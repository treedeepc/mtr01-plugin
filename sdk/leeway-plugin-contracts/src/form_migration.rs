//! 文件职责：执行显式、逐版本、有界的配置迁移，失败时保留原始快照。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::form::{PluginFormDefinition, PluginFormError, PluginFormIssue, issue};
use crate::form_schema::{strict_object, valid_pointer};
use crate::form_values::{check_budget, expand_paths, set_at_path};

pub(crate) fn validate(
    form: &Value,
    fields: &BTreeMap<String, Value>,
) -> Result<(), PluginFormError> {
    let invalid = PluginFormError::InvalidDefinition;
    let Some(migrations) = form.get("migrations") else {
        return Ok(());
    };
    let migrations = migrations.as_array().ok_or(invalid)?;
    if migrations.len() > 32 {
        return Err(invalid);
    }
    let version = form["configVersion"].as_u64().unwrap_or(1);
    let mut seen = BTreeSet::new();
    for migration in migrations {
        let item = strict_object(migration, &["fromVersion", "toVersion", "operations"])?;
        let from = item
            .get("fromVersion")
            .and_then(Value::as_u64)
            .ok_or(invalid)?;
        let to = item
            .get("toVersion")
            .and_then(Value::as_u64)
            .ok_or(invalid)?;
        if from == 0 || from.checked_add(1) != Some(to) || to > version || !seen.insert(from) {
            return Err(invalid);
        }
        let operations = item
            .get("operations")
            .and_then(Value::as_array)
            .ok_or(invalid)?;
        if operations.is_empty() || operations.len() > 128 {
            return Err(invalid);
        }
        let mut touched: Vec<String> = Vec::new();
        for operation in operations {
            let op = operation["op"].as_str().ok_or(invalid)?;
            let allowed = match op {
                "rename" => vec!["op", "from", "path"],
                "setDefault" => vec!["op", "path", "value"],
                "remove" => vec!["op", "path"],
                _ => return Err(invalid),
            };
            let object = strict_object(operation, &allowed)?;
            let path = object
                .get("path")
                .and_then(Value::as_str)
                .filter(|p| valid_migration_pointer(p))
                .ok_or(invalid)?;
            let mut paths = vec![path];
            if op == "rename" {
                let from = object
                    .get("from")
                    .and_then(Value::as_str)
                    .filter(|p| valid_migration_pointer(p))
                    .ok_or(invalid)?;
                if overlap(from, path) {
                    return Err(invalid);
                }
                paths.push(from);
            }
            for path in paths {
                if touched.iter().any(|old| overlap(old, path)) {
                    return Err(invalid);
                }
                touched.push(path.to_owned());
            }
            if op == "setDefault" {
                let value = object.get("value").ok_or(invalid)?;
                check_budget(value).map_err(|_| invalid)?;
                // 迁移默认值同样不得在签名 UI 资源中嵌入秘密。
                for (secret, field) in fields {
                    if field["secret"] != true && field["component"] != "password" {
                        continue;
                    }
                    if secret == path {
                        return Err(invalid);
                    }
                    if let Some(relative) = secret.strip_prefix(&format!("{path}/")) {
                        if expand_paths(&format!("/{relative}"), value)
                            .iter()
                            .any(|p| value.pointer(p).is_some())
                        {
                            return Err(invalid);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn overlap(a: &str, b: &str) -> bool {
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

pub(crate) fn migrate(
    form: &PluginFormDefinition,
    previous_version: u64,
    previous: &Value,
) -> Result<Value, Vec<PluginFormIssue>> {
    if previous_version == 0 || previous_version > form.config_version() {
        return Err(vec![issue("", "migration_version")]);
    }
    if check_budget(previous).is_err() {
        return Err(vec![issue("", "form_limit_exceeded")]);
    }
    let mut candidate = previous.clone();
    let migrations = form.document["migrations"].as_array();
    for version in previous_version..form.config_version() {
        // 版本跨度始终受声明列表约束，不能用恶意大版本产生无界循环。
        if version - previous_version >= 32 {
            return Err(vec![issue("", "migration_chain")]);
        }
        let Some(migration) = migrations.and_then(|items| {
            items
                .iter()
                .find(|item| item["fromVersion"].as_u64() == Some(version))
        }) else {
            return Err(vec![issue("", "migration_chain")]);
        };
        for operation in migration["operations"].as_array().into_iter().flatten() {
            let Some(path) = operation["path"].as_str() else {
                return Err(vec![issue("", "migration_path")]);
            };
            match operation["op"].as_str().unwrap_or("") {
                "rename" => {
                    let Some(from) = operation["from"].as_str() else {
                        return Err(vec![issue("", "migration_path")]);
                    };
                    if candidate.pointer(path).is_some() {
                        return Err(vec![issue(path, "migration_conflict")]);
                    }
                    let Some(value) = candidate.pointer(from).cloned() else {
                        return Err(vec![issue("", "migration_source_missing")]);
                    };
                    set_at_path(&mut candidate, path, Some(value), true)
                        .map_err(|_| vec![issue(path, "migration_path")])?;
                    set_at_path(&mut candidate, from, None, false)
                        .map_err(|_| vec![issue("", "migration_path")])?;
                }
                "setDefault" => {
                    if candidate.pointer(path).is_none() {
                        set_at_path(&mut candidate, path, Some(operation["value"].clone()), true)
                            .map_err(|_| vec![issue(path, "migration_path")])?;
                    }
                }
                "remove" => {
                    if candidate.pointer(path).is_none() {
                        return Err(vec![issue("", "migration_source_missing")]);
                    }
                    set_at_path(&mut candidate, path, None, false)
                        .map_err(|_| vec![issue("", "migration_path")])?;
                }
                _ => return Err(vec![issue("", "migration_operation")]),
            }
        }
        if check_budget(&candidate).is_err() {
            return Err(vec![issue("", "form_limit_exceeded")]);
        }
    }
    form.migrate(&candidate)
}

// 迁移只处理完整字段，禁止数组索引变动让旧秘密路径指向不同条目。
fn valid_migration_pointer(path: &str) -> bool {
    valid_pointer(path, false)
        && path[1..]
            .split('/')
            .all(|segment| !segment.bytes().all(|byte| byte.is_ascii_digit()))
}
