//! 文件职责：跨平台验证插件 UI 描述中的动作引用、网格位置与表单字段依赖。
//! 结构 JSON Schema 由安装方验证，语义检查不能依赖 SwiftUI 或 Tauri。

use std::collections::BTreeSet;

use serde_json::Value;
use thiserror::Error;

/// 插件 UI 的受限语义错误；不回显密码、配置值或设备私有数据。
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum PluginUiError {
    /// 结构或字段路径不合法。
    #[error("Plugin UI definition contains invalid fields.")]
    InvalidDefinition,
    /// 引用了本插件未声明的设备动作。
    #[error("Plugin UI references an undeclared action.")]
    UnknownAction,
    /// 控件位置冲突、越界，或组合结构层数过深。
    #[error("Plugin UI layout position or nesting is invalid.")]
    InvalidLayout,
    /// Form 字段路径非法或条件形成循环依赖。
    #[error("Plugin UI form references an invalid field or cyclic dependency.")]
    InvalidForm,
}

/// 经过结构检查和受限语义检查的 UI 描述；不含实例配置值。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginUiDefinition {
    document: Value,
}

impl PluginUiDefinition {
    /// 解析已由文件哈希验证的 UI 定义，并检查其全部动作引用与条件。
    ///
    /// # Errors
    ///
    /// 缺少有效字段、动作未声明、布局冲突和配置依赖异常时拒绝定义。
    pub fn validate(document: Value, action_ids: &BTreeSet<String>) -> Result<Self, PluginUiError> {
        crate::form_values::check_budget(&document)
            .map_err(|_| PluginUiError::InvalidDefinition)?;
        let root = document
            .as_object()
            .ok_or(PluginUiError::InvalidDefinition)?;
        if root
            .keys()
            .any(|key| !["schemaVersion", "controlLayout", "configForm"].contains(&key.as_str()))
        {
            return Err(PluginUiError::InvalidDefinition);
        }
        if root.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
            return Err(PluginUiError::InvalidDefinition);
        }
        let form = root.get("configForm");
        if let Some(form) = form {
            validate_form(form)?;
        }
        if let Some(layout) = root.get("controlLayout") {
            validate_layout(layout, 0, action_ids, form.is_some())?;
        }
        if form.is_none() && root.get("controlLayout").is_none() {
            return Err(PluginUiError::InvalidDefinition);
        }
        Ok(Self { document })
    }

    /// 返回经验证的 UI 结构快照，供只读 API 公开。
    #[must_use]
    pub const fn document(&self) -> &Value {
        &self.document
    }
}

fn validate_layout(
    layout: &Value,
    depth: usize,
    actions: &BTreeSet<String>,
    has_form: bool,
) -> Result<(), PluginUiError> {
    if depth > 2 {
        return Err(PluginUiError::InvalidLayout);
    }
    let kind = layout
        .get("type")
        .and_then(Value::as_str)
        .ok_or(PluginUiError::InvalidDefinition)?;
    let allowed: &[&str] = match kind {
        "flow" | "toolbar" => &["type", "actions", "wrap"],
        "keypad" => &["type", "actions", "columns"],
        "mediaControl" => &["type", "actions"],
        "form" => &["type", "formRef"],
        "grid" => &["type", "columns", "items"],
        "directionalPad" => &["type", "bindings", "additionalActions"],
        "sections" => &["type", "sections"],
        _ => return Err(PluginUiError::InvalidLayout),
    };
    crate::form_schema::strict_object(layout, allowed).map_err(|_| PluginUiError::InvalidLayout)?;
    match kind {
        "form" if has_form && layout["formRef"] == "configForm" => Ok(()),
        "form" => Err(PluginUiError::InvalidForm),
        "flow" | "toolbar" | "keypad" | "mediaControl" => {
            let items = layout
                .get("actions")
                .and_then(Value::as_array)
                .ok_or(PluginUiError::InvalidDefinition)?;
            let max = match kind {
                "flow" => 64,
                "toolbar" => 32,
                _ => 24,
            };
            if items.is_empty()
                || items.len() > max
                || layout.get("wrap").is_some_and(|v| !v.is_boolean())
                || (kind == "keypad"
                    && layout
                        .get("columns")
                        .is_some_and(|v| !v.as_u64().is_some_and(|n| (3..=4).contains(&n))))
            {
                return Err(PluginUiError::InvalidLayout);
            }
            validate_action_ids(items, actions)
        }
        "directionalPad" => {
            let bindings = layout
                .get("bindings")
                .and_then(Value::as_object)
                .ok_or(PluginUiError::InvalidDefinition)?;
            if bindings.len() != 5 {
                return Err(PluginUiError::InvalidLayout);
            }
            for key in ["up", "down", "left", "right", "center"] {
                let id = bindings
                    .get(key)
                    .and_then(Value::as_str)
                    .ok_or(PluginUiError::InvalidDefinition)?;
                if !actions.contains(id) {
                    return Err(PluginUiError::UnknownAction);
                }
            }
            if let Some(extra) = layout.get("additionalActions") {
                let extra = extra.as_array().ok_or(PluginUiError::InvalidLayout)?;
                if extra.len() > 16 {
                    return Err(PluginUiError::InvalidLayout);
                }
                validate_action_ids(extra, actions)?;
            }
            Ok(())
        }
        "grid" => {
            let columns = layout
                .get("columns")
                .and_then(Value::as_u64)
                .ok_or(PluginUiError::InvalidLayout)?;
            let items = layout
                .get("items")
                .and_then(Value::as_array)
                .ok_or(PluginUiError::InvalidLayout)?;
            if !(1..=6).contains(&columns) || items.is_empty() || items.len() > 128 {
                return Err(PluginUiError::InvalidLayout);
            }
            let mut occupied = BTreeSet::new();
            for item in items {
                crate::form_schema::strict_object(
                    item,
                    &["actionId", "row", "column", "columnSpan"],
                )
                .map_err(|_| PluginUiError::InvalidLayout)?;
                if item.get("columnSpan").is_some_and(|v| !v.is_u64()) {
                    return Err(PluginUiError::InvalidLayout);
                }
                let action = item
                    .get("actionId")
                    .and_then(Value::as_str)
                    .ok_or(PluginUiError::InvalidLayout)?;
                if !actions.contains(action) {
                    return Err(PluginUiError::UnknownAction);
                }
                let row = item
                    .get("row")
                    .and_then(Value::as_u64)
                    .ok_or(PluginUiError::InvalidLayout)?;
                let column = item
                    .get("column")
                    .and_then(Value::as_u64)
                    .ok_or(PluginUiError::InvalidLayout)?;
                let span = item.get("columnSpan").and_then(Value::as_u64).unwrap_or(1);
                if !(1..=64).contains(&row)
                    || !(1..=6).contains(&column)
                    || !(1..=6).contains(&span)
                    || column + span - 1 > columns
                {
                    return Err(PluginUiError::InvalidLayout);
                }
                for current in column..column + span {
                    if !occupied.insert((row, current)) {
                        return Err(PluginUiError::InvalidLayout);
                    }
                }
            }
            Ok(())
        }
        "sections" => {
            let sections = layout
                .get("sections")
                .and_then(Value::as_array)
                .ok_or(PluginUiError::InvalidDefinition)?;
            if sections.is_empty() || sections.len() > 16 {
                return Err(PluginUiError::InvalidLayout);
            }
            let mut identifiers = BTreeSet::new();
            for item in sections {
                crate::form_schema::strict_object(item, &["id", "title", "layout", "collapsible"])
                    .map_err(|_| PluginUiError::InvalidLayout)?;
                if item.get("collapsible").is_some_and(|v| !v.is_boolean()) {
                    return Err(PluginUiError::InvalidLayout);
                }
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or(PluginUiError::InvalidDefinition)?;
                if !identifiers.insert(id) {
                    return Err(PluginUiError::InvalidLayout);
                }
                let child = item.get("layout").ok_or(PluginUiError::InvalidDefinition)?;
                validate_layout(child, depth + 1, actions, has_form)?;
            }
            Ok(())
        }
        _ => Err(PluginUiError::InvalidLayout),
    }
}

fn validate_action_ids(list: &[Value], actions: &BTreeSet<String>) -> Result<(), PluginUiError> {
    for item in list {
        let id = item.as_str().ok_or(PluginUiError::InvalidDefinition)?;
        if !actions.contains(id) {
            return Err(PluginUiError::UnknownAction);
        }
    }
    Ok(())
}

fn validate_form(form: &Value) -> Result<(), PluginUiError> {
    crate::PluginFormDefinition::parse(form.clone())
        .map(|_| ())
        .map_err(|_| PluginUiError::InvalidForm)
}
