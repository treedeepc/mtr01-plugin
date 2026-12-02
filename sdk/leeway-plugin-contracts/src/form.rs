//! 文件职责：定义跨平台 Form 规则入口，隔离 UI、持久化和权限副作用。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::form_migration;
use crate::form_schema;
use crate::form_values;

/// 单个配置文档与 UI 定义的最大 UTF-8 预算。
pub const MAX_PLUGIN_FORM_BYTES: usize = 262_144;
/// 展开数组后允许的字段、数据节点和校验错误的有界预算。
pub const MAX_PLUGIN_FORM_NODES: usize = 8_192;

/// Form 的稳定错误，不包含用户输入或秘密。
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum PluginFormError {
    /// 定义未知、类型不匹配、循环依赖或资源上限不合法。
    #[error("Plugin form definition is invalid.")]
    InvalidDefinition,
    /// 数据超过容量或路径边界。
    #[error("Plugin form values exceed the supported limits.")]
    InvalidValues,
    /// 秘密占位符、清除或替换尝试不符合保留规则。
    #[error("Plugin form secret reference is invalid.")]
    InvalidSecretReference,
    /// 路径并非当前定义的一个具体字段。
    #[error("Plugin form field path is invalid.")]
    InvalidPath,
}

/// 无输入值的字段错误，可直接传给 GUI 或审计摘要。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginFormIssue {
    /// 规范化 JSON Pointer；未知属性只报告其已知父路径。
    pub path: String,
    /// 稳定错误码。
    pub code: String,
}

/// 数组展开后的通用字段状态。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginFormFieldState {
    /// 当前行实际路径，不包含星号。
    pub path: String,
    /// 包含祖先分组条件的可见状态。
    pub visible: bool,
    /// 包含祖先条件与只读控件的可编辑状态。
    pub enabled: bool,
    /// 数据 Schema 或条件要求当前字段存在。
    pub required: bool,
}

/// 静态或受限字段派生的选项，不携带执行逻辑。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginFormOption {
    /// 经过类型校验的标量值。
    pub value: Value,
    /// 插件声明的字符串或本地化标签。
    pub label: Value,
}

/// 文件或目录字段，供宿主核对实际授权，核心不打开路径。
#[derive(Clone, PartialEq)]
pub struct PluginFormResource {
    /// 当前配置字段的规范路径。
    pub path: String,
    /// file 或 directory。
    pub kind: String,
    /// 用户选择的资源标识或路径；不得写入诊断日志。
    pub value: String,
}

impl std::fmt::Debug for PluginFormResource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginFormResource")
            .field("path", &self.path)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// 验证后的 Form 定义。仅含公开 Schema，不保存配置或平台句柄。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginFormDefinition {
    pub(crate) document: Value,
    pub(crate) flattened_fields: BTreeMap<String, Value>,
}

impl PluginFormDefinition {
    /// 严格解析 Form，拒绝未知关键词、危险默认值、依赖循环及不匹配控件。
    ///
    /// # Errors
    ///
    /// 定义不满足有界 v1 子集时返回不含输入值的固定错误。
    pub fn parse(document: Value) -> Result<Self, PluginFormError> {
        form_values::check_budget(&document)?;
        let flattened_fields = form_schema::validate_definition(&document)?;
        Ok(Self {
            document,
            flattened_fields,
        })
    }

    /// 返回已验证的完整 Form 定义。
    #[must_use]
    pub const fn document(&self) -> &Value {
        &self.document
    }

    /// 返回顶层 UI 字段树；每个字段都已通过类型和路径校验。
    #[must_use]
    pub fn fields(&self) -> &[Value] {
        self.document["fields"]
            .as_array()
            .map_or(&[], Vec::as_slice)
    }

    /// 查找具体路径对应的模板字段；数组数字索引归一到星号。
    #[must_use]
    pub fn field(&self, path: &str) -> Option<&Value> {
        let template = form_schema::template_path(self.data_schema(), path)?;
        self.flattened_fields.get(&template)
    }

    /// 返回当前配置数据 Schema。
    #[must_use]
    pub fn data_schema(&self) -> &Value {
        &self.document["dataSchema"]
    }

    /// 返回受限动态选项来源，执行和授权由 Runtime 负责。
    #[must_use]
    pub fn options_source(&self, path: &str) -> Option<&Value> {
        self.field(path)?.get("optionsSource")
    }

    /// 返回保存策略；debounced 仍必须经过 Runtime 原子提交。
    #[must_use]
    pub fn save_policy(&self) -> &str {
        self.document["savePolicy"].as_str().unwrap_or("explicit")
    }

    /// 返回应用策略，未声明时使用需重新启动。
    #[must_use]
    pub fn apply_policy(&self) -> &str {
        self.document["applyPolicy"]
            .as_str()
            .unwrap_or("requiresRestart")
    }

    /// 返回配置结构版本，与 UI Schema 版本和插件版本独立。
    #[must_use]
    pub fn config_version(&self) -> u64 {
        self.document["configVersion"].as_u64().unwrap_or(1)
    }

    /// 根据声明的默认值构造草稿；不伪造缺失的必填秘密。
    #[must_use]
    pub fn defaults(&self) -> Value {
        form_values::defaults(self.data_schema()).unwrap_or_else(|| json!({}))
    }

    /// 校验真实配置的类型、范围、格式、动态必填和静态/字段派生选项。
    #[must_use]
    pub fn validate(&self, values: &Value) -> Vec<PluginFormIssue> {
        if form_values::check_budget(values).is_err() {
            return vec![issue("", "form_limit_exceeded")];
        }
        // 稀疏对象也会展开缺省字段；禁止因展示状态截断而跳过尾部条件或选项授权。
        let mut expanded_fields = 0;
        for template in self.flattened_fields.keys() {
            expanded_fields += form_values::expand_paths(template, values).len();
            if expanded_fields > MAX_PLUGIN_FORM_NODES {
                return vec![issue("", "form_limit_exceeded")];
            }
        }
        let mut issues = Vec::new();
        form_values::validate_node(self.data_schema(), values, "", &mut issues);
        for state in self.field_states(values) {
            let Some(field) = self.field(&state.path) else {
                continue;
            };
            let current = values.pointer(&state.path);
            if state.visible && state.required && current.is_none() {
                form_values::push_issue(&mut issues, &state.path, "required");
            }
            if let Some(value) = current {
                let component = field["component"].as_str().unwrap_or("");
                let format = match component {
                    "date" => Some("date"),
                    "time" => Some("time"),
                    "datetime" => Some("date-time"),
                    "color" => Some("color"),
                    _ => None,
                };
                if let Some(format) = format
                    && !value
                        .as_str()
                        .is_some_and(|text| form_values::valid_format(format, text))
                {
                    form_values::push_issue(&mut issues, &state.path, "format");
                }
                if let Some(options) = self.field_options(&state.path, values) {
                    let valid = if component == "multiSelect" {
                        value.as_array().is_some_and(|items| {
                            items
                                .iter()
                                .all(|item| options.iter().any(|option| &option.value == item))
                                && items
                                    .iter()
                                    .enumerate()
                                    .all(|(i, item)| !items[..i].contains(item))
                        })
                    } else {
                        options.iter().any(|option| &option.value == value)
                    };
                    if !valid {
                        form_values::push_issue(&mut issues, &state.path, "option");
                    }
                }
            }
        }
        issues.sort_by(|a, b| (&a.path, &a.code).cmp(&(&b.path, &b.code)));
        issues.dedup();
        issues
    }

    /// 展开有界数组，计算祖先与当前字段的可见、可用和必填条件。
    #[must_use]
    pub fn field_states(&self, values: &Value) -> Vec<PluginFormFieldState> {
        if form_values::check_budget(values).is_err() {
            return Vec::new();
        }
        form_values::field_states(self, values)
    }

    /// 返回静态或 fieldOptions 派生列表；外部来源返回 None，由 Runtime 查询。
    #[must_use]
    pub fn field_options(&self, path: &str, values: &Value) -> Option<Vec<PluginFormOption>> {
        let field = self.field(path)?;
        if let Some(options) = field.get("options").and_then(Value::as_array) {
            return Some(
                options
                    .iter()
                    .map(|item| PluginFormOption {
                        value: item["value"].clone(),
                        label: item["label"].clone(),
                    })
                    .collect(),
            );
        }
        if let Some(source) = field.get("optionsSource") {
            if source["kind"] != "fieldOptions" {
                return None;
            }
            let source_path = format!("/{}", source["sourceId"].as_str()?);
            let max = source["maxResults"].as_u64().unwrap_or(128).min(256) as usize;
            let mut result = Vec::new();
            for item in values
                .pointer(&source_path)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(max)
            {
                if result
                    .iter()
                    .any(|option: &PluginFormOption| &option.value == item)
                {
                    continue;
                }
                result.push(PluginFormOption {
                    value: item.clone(),
                    label: Value::String(
                        item.as_str()
                            .map_or_else(|| item.to_string(), str::to_owned),
                    ),
                });
            }
            return Some(result);
        }
        let node = form_schema::node_at_path(self.data_schema(), path)?;
        let node = if field["component"] == "multiSelect" {
            node.get("items")?
        } else {
            node
        };
        node.get("enum")?.as_array().map(|values| {
            values
                .iter()
                .map(|item| PluginFormOption {
                    value: item.clone(),
                    label: Value::String(
                        item.as_str()
                            .map_or_else(|| item.to_string(), str::to_owned),
                    ),
                })
                .collect()
        })
    }

    /// 返回配置中实际存在的秘密路径；缺省字段不占用秘密记录。
    #[must_use]
    pub fn secret_paths(&self, values: &Value) -> Vec<String> {
        if form_values::check_budget(values).is_err() {
            return Vec::new();
        }
        form_values::present_secret_paths(self, values)
            .into_iter()
            .filter(|path| values.pointer(path).is_some_and(Value::is_string))
            .collect()
    }

    /// 判断具体路径是否为显式秘密字段；不接受对象或数组祖先替代。
    #[must_use]
    pub fn is_secret_path(&self, path: &str) -> bool {
        self.field(path)
            .is_some_and(|field| field["secret"] == true || field["component"] == "password")
    }

    /// 生成不含明文秘密的公开值，保留可审计的来源路径用于数组重排。
    #[must_use]
    pub fn public_values(&self, values: &Value) -> Value {
        if form_values::check_budget(values).is_err() {
            return json!({});
        }
        let mut public = values.clone();
        for path in form_values::present_secret_paths(self, values) {
            if let Some(slot) = public.pointer_mut(&path) {
                *slot = if slot.is_string() {
                    json!({"$secret":path})
                } else {
                    Value::Null
                };
            }
        }
        public
    }

    /// 生成校验预览的公开值，秘密引用始终指向创建草稿或上次保存时的稳定来源。
    ///
    /// 新秘密继续由 GUI 的 secretChanges 保存；普通对象省略其属性，数组标量保留 null
    /// 空槽。原秘密被暂时替换或清除时仍保留原引用，撤销输入可准确恢复原值。
    #[must_use]
    pub fn public_values_for_draft(
        &self,
        values: &Value,
        source: &Value,
        submitted: &Value,
        changes: &BTreeMap<String, Option<String>>,
    ) -> Value {
        if form_values::check_budget(values).is_err()
            || form_values::check_budget(source).is_err()
            || form_values::check_budget(submitted).is_err()
            || changes.len() > 512
        {
            return json!({});
        }
        let mut public = self.public_values(values);
        let mut paths: BTreeSet<_> = form_values::present_secret_paths(self, values)
            .into_iter()
            .chain(form_values::present_secret_paths(self, submitted))
            .collect();
        paths.extend(
            changes
                .keys()
                .filter(|path| self.is_secret_path(path))
                .cloned(),
        );
        for path in paths {
            let reference = submitted
                .pointer(&path)
                .and_then(Value::as_object)
                .filter(|object| object.len() == 1)
                .and_then(|object| object.get("$secret"))
                .and_then(Value::as_str)
                .filter(|original| {
                    self.is_secret_path(original)
                        && source.pointer(original).is_some_and(Value::is_string)
                        && form_schema::template_path(self.data_schema(), original)
                            == form_schema::template_path(self.data_schema(), &path)
                })
                .map(str::to_owned)
                .or_else(|| {
                    // 普通对象允许省略未修改秘密；数组行必须携带自己的明确来源。
                    (!changes.contains_key(&path)
                        && source.pointer(&path).is_some_and(Value::is_string)
                        && values.pointer(&path).is_some_and(Value::is_string)
                        && form_schema::template_path(self.data_schema(), &path)
                            .is_some_and(|template| !template.contains('*')))
                    .then(|| path.clone())
                });
            if form_values::set_secret_at_path(
                &mut public,
                &path,
                reference.map(|original| json!({"$secret":original})),
            )
            .is_err()
            {
                return json!({});
            }
        }
        public
    }

    /// 合并公开提交；新秘密必须通过独立 secretChanges 输入。
    ///
    /// # Errors
    ///
    /// 非秘密引用、跨模板引用、重复引用或明文秘密会被拒绝。省略的普通对象秘密保持；
    /// 数组增删移动必须携带公开快照中的明确占位，不按变动后的索引猜测秘密。
    pub fn merge_public_values(
        &self,
        current: &Value,
        submitted: &Value,
    ) -> Result<Value, PluginFormError> {
        self.merge_public_values_inner(current, submitted, None)
    }

    /// 将公开草稿与显式秘密变更一次合并到稳定来源，不依赖此前校验产生的候选。
    ///
    /// # Errors
    ///
    /// 拒绝明文、跨模板或重复引用、旧秘密的隐式清除和不存在的数组路径；失败不修改输入。
    pub fn merge_draft_values(
        &self,
        source: &Value,
        submitted: &Value,
        changes: &BTreeMap<String, Option<String>>,
    ) -> Result<Value, PluginFormError> {
        if changes.len() > 512 {
            return Err(PluginFormError::InvalidValues);
        }
        let mut merged = self.merge_public_values_inner(source, submitted, Some(changes))?;
        self.apply_secret_changes(&mut merged, changes)?;
        Ok(merged)
    }

    fn merge_public_values_inner(
        &self,
        current: &Value,
        submitted: &Value,
        changes: Option<&BTreeMap<String, Option<String>>>,
    ) -> Result<Value, PluginFormError> {
        form_values::check_budget(current)?;
        form_values::check_budget(submitted)?;
        let mut merged = submitted.clone();
        let mut used = BTreeSet::new();
        form_values::merge_secrets(
            self,
            self.data_schema(),
            current,
            &mut merged,
            "",
            &mut used,
            changes,
        )?;
        for path in self.secret_paths(current) {
            if !form_schema::template_path(self.data_schema(), &path)
                .is_some_and(|p| p.contains('*'))
                && merged.pointer(&path).is_none()
            {
                form_values::set_at_path(
                    &mut merged,
                    &path,
                    current.pointer(&path).cloned(),
                    true,
                )?;
            }
        }
        form_values::check_budget(&merged)?;
        Ok(merged)
    }

    /// 原子应用独立秘密变更；None 表示清除，失败时保持传入草稿原值。
    ///
    /// # Errors
    ///
    /// 路径不是秘密字段、数组行不存在或容量超限时拒绝整组变更。
    pub fn apply_secret_changes(
        &self,
        values: &mut Value,
        changes: &BTreeMap<String, Option<String>>,
    ) -> Result<(), PluginFormError> {
        if changes.len() > 512 {
            return Err(PluginFormError::InvalidValues);
        }
        let mut candidate = values.clone();
        for (path, replacement) in changes {
            if !self.is_secret_path(path) || path.contains('*') {
                return Err(PluginFormError::InvalidSecretReference);
            }
            form_values::set_secret_at_path(
                &mut candidate,
                path,
                replacement.clone().map(Value::String),
            )
            .map_err(|_| PluginFormError::InvalidSecretReference)?;
        }
        form_values::check_budget(&candidate)?;
        *values = candidate;
        Ok(())
    }

    /// 提取当前文件与目录值，供 Runtime 对每个具体字段核对平台授予的权限。
    #[must_use]
    pub fn resource_paths(&self, values: &Value) -> Vec<PluginFormResource> {
        self.field_states(values)
            .into_iter()
            .filter_map(|state| {
                let kind = self.field(&state.path)?["component"].as_str()?;
                if !matches!(kind, "file" | "directory") {
                    return None;
                }
                let value = values.pointer(&state.path)?.as_str()?;
                if value.is_empty() {
                    return None;
                }
                Some(PluginFormResource {
                    path: state.path,
                    kind: kind.to_owned(),
                    value: value.to_owned(),
                })
            })
            .collect()
    }

    /// 同版本仅补充缺失默认值，保留未知字段并以最终校验阻止隐式删除和转型。
    ///
    /// # Errors
    ///
    /// 不兼容值返回稳定错误，原值从不修改。
    pub fn migrate(&self, previous: &Value) -> Result<Value, Vec<PluginFormIssue>> {
        if form_values::check_budget(previous).is_err() {
            return Err(vec![issue("", "form_limit_exceeded")]);
        }
        let mut candidate = previous.clone();
        form_values::fill_defaults(self.data_schema(), &mut candidate);
        let issues = self.validate(&candidate);
        if issues.is_empty() {
            Ok(candidate)
        } else {
            Err(issues)
        }
    }

    /// 顺序执行明确声明的版本迁移，全部操作和最终校验成功才返回候选。
    ///
    /// # Errors
    ///
    /// 缺链、回退、目标覆盖、源缺失或最终值不合法时不修改原始快照。
    pub fn migrate_from(
        &self,
        previous_version: u64,
        previous: &Value,
    ) -> Result<Value, Vec<PluginFormIssue>> {
        form_migration::migrate(self, previous_version, previous)
    }
}

pub(crate) fn issue(path: &str, code: &str) -> PluginFormIssue {
    PluginFormIssue {
        path: path.to_owned(),
        code: code.to_owned(),
    }
}
