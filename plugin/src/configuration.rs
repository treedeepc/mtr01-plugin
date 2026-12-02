// 文件职责：解析真实 CMAC 配置，兼容旧秘密输入并清理临时秘密副本。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use leeway_protocol_plugin_contracts::{PluginFormDefinition, PluginWireValue};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

const LEGACY_KEY: &str = "cmacKey";
const FORM_KEY: &str = "__leeway_form_v1";
const MAX_FORM_BYTES: usize = 2_048;

pub(crate) enum ConfigurationError {
    Required,
    Invalid,
}

/// 新 Form 值优先，缺省回退旧秘密；格式错误不能静默回退而忽略用户的新输入。
pub(crate) fn cmac_key(
    values: &BTreeMap<String, PluginWireValue>,
) -> Result<Zeroizing<[u8; 16]>, ConfigurationError> {
    if values
        .keys()
        .any(|key| !matches!(key.as_str(), LEGACY_KEY | FORM_KEY))
    {
        return Err(ConfigurationError::Invalid);
    }
    if let Some(form) = values.get(FORM_KEY)
        && let Some(key) = form_key(form)?
    {
        return Ok(key);
    }
    let Some(PluginWireValue::Bytes { base64 }) = values.get(LEGACY_KEY) else {
        return Err(if values.contains_key(LEGACY_KEY) {
            ConfigurationError::Invalid
        } else {
            ConfigurationError::Required
        });
    };
    if base64.len() > 24 {
        return Err(ConfigurationError::Invalid);
    }
    let bytes = Zeroizing::new(
        STANDARD
            .decode(base64)
            .map_err(|_| ConfigurationError::Invalid)?,
    );
    if bytes.len() != 16 {
        return Err(ConfigurationError::Invalid);
    }
    let mut key = Zeroizing::new([0; 16]);
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn form_key(value: &PluginWireValue) -> Result<Option<Zeroizing<[u8; 16]>>, ConfigurationError> {
    let PluginWireValue::Bytes { base64 } = value else {
        return Err(ConfigurationError::Invalid);
    };
    if base64.len() > MAX_FORM_BYTES * 2 {
        return Err(ConfigurationError::Invalid);
    }
    let bytes = Zeroizing::new(
        STANDARD
            .decode(base64)
            .map_err(|_| ConfigurationError::Invalid)?,
    );
    if bytes.len() > MAX_FORM_BYTES {
        return Err(ConfigurationError::Invalid);
    }
    let mut document: Value =
        serde_json::from_slice(&bytes).map_err(|_| ConfigurationError::Invalid)?;
    let result = (|| {
        let definition = form_definition().ok_or(ConfigurationError::Invalid)?;
        if !definition.validate(&document).is_empty() {
            return Err(ConfigurationError::Invalid);
        }
        let Some(text) = document.get(LEGACY_KEY) else {
            return Ok(None);
        };
        let text = text.as_str().ok_or(ConfigurationError::Invalid)?;
        let mut key = Zeroizing::new([0; 16]);
        hex::decode_to_slice(text, &mut key[..]).map_err(|_| ConfigurationError::Invalid)?;
        Ok(Some(key))
    })();
    clear_json(&mut document);
    result
}

fn form_definition() -> Option<&'static PluginFormDefinition> {
    static FORM: OnceLock<Option<PluginFormDefinition>> = OnceLock::new();
    FORM.get_or_init(|| {
        let ui: Value =
            serde_json::from_str(include_str!("../../bundle/Contents/Resources/ui.json")).ok()?;
        PluginFormDefinition::parse(ui.get("configForm")?.clone()).ok()
    })
    .as_ref()
}

/// 已解析 JSON 包括错误输入也统一清理，不让额外字段中的秘密留在临时分配中。
fn clear_json(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(clear_json),
        Value::Object(object) => {
            for (mut key, mut value) in std::mem::take(object) {
                key.zeroize();
                clear_json(&mut value);
            }
        }
        _ => {}
    }
    *value = Value::Null;
}
