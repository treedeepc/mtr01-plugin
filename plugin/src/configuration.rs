// 文件职责：从唯一的 Form 配置解析真实 CMAC 密钥并清理临时秘密副本。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use leeway_protocol_plugin_contracts::{PluginFormDefinition, PluginWireValue};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

const KEY_FIELD: &str = "cmacKey";
const FORM_KEY: &str = "__leeway_form_v1";
const MAX_FORM_BYTES: usize = 2_048;

pub(crate) enum ConfigurationError {
    Required,
    Invalid,
}

/// 只消费已保存的 Form 密钥，缺失或无效配置不得回退到其它秘密来源。
pub(crate) fn cmac_key(
    values: &BTreeMap<String, PluginWireValue>,
) -> Result<Zeroizing<[u8; 16]>, ConfigurationError> {
    if values.keys().any(|key| key != FORM_KEY) {
        return Err(ConfigurationError::Invalid);
    }
    let form = values.get(FORM_KEY).ok_or(ConfigurationError::Required)?;
    form_key(form)
}

fn form_key(value: &PluginWireValue) -> Result<Zeroizing<[u8; 16]>, ConfigurationError> {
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
        if document.as_object().is_some_and(|object| object.is_empty()) {
            return Err(ConfigurationError::Required);
        }
        let definition = form_definition().ok_or(ConfigurationError::Invalid)?;
        if !definition.validate(&document).is_empty() {
            return Err(ConfigurationError::Invalid);
        }
        let text = document
            .get(KEY_FIELD)
            .and_then(Value::as_str)
            .ok_or(ConfigurationError::Invalid)?;
        let mut key = Zeroizing::new([0; 16]);
        hex::decode_to_slice(text, &mut key[..]).map_err(|_| ConfigurationError::Invalid)?;
        Ok(key)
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
