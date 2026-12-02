// 文件职责：验证 CMAC Form 的真实协议效果、唯一配置来源、严格输入和 UI 能力边界。

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use leeway_mtr01_plugin::Mtr01PluginHandler;
use leeway_protocol_core::{ProtocolAdapter, ProtocolValue, ProtocolValues};
use leeway_protocol_mtr01::{MTR01_MESSAGE_A_SUBSCRIBE, Mtr01Adapter};
use leeway_protocol_plugin_abi::ProtocolPluginHandler;
use leeway_protocol_plugin_contracts::{
    PluginConfigurationInput, PluginConfigurationSchema, PluginFormDefinition, PluginHostRequest,
    PluginHostResponse, PluginManifest, PluginUiDefinition, PluginWireErrorCode, PluginWireValue,
};
use serde_json::{Value, json};

const LEGACY_KEY: [u8; 16] = [0x11; 16];
const FORM_KEY: [u8; 16] = [0xab; 16];

fn bytes(value: &[u8]) -> PluginWireValue {
    PluginWireValue::Bytes {
        base64: STANDARD.encode(value),
    }
}

fn form(value: Value) -> PluginWireValue {
    bytes(&serde_json::to_vec(&value).expect("test JSON"))
}

fn create(
    handler: &Mtr01PluginHandler,
    config: BTreeMap<String, PluginWireValue>,
) -> PluginHostResponse {
    handler
        .handle(&PluginHostRequest::Create {
            id: 1,
            abi_version: 1,
            config: PluginConfigurationInput::from_values(config),
        })
        .expect("wire response")
}

fn assert_protocol_key(handler: &Mtr01PluginHandler, response: PluginHostResponse, key: [u8; 16]) {
    assert!(response.ok, "configuration must create a real adapter");
    let handle = response.result.expect("result")["handle"]
        .as_u64()
        .expect("handle");
    let encoded = handler
        .handle(&PluginHostRequest::Encode {
            id: 2,
            abi_version: 1,
            handle,
            message_id: MTR01_MESSAGE_A_SUBSCRIBE.into(),
            values: BTreeMap::from([("payload".into(), bytes(&[1]))]),
        })
        .expect("encode");
    assert!(encoded.ok);
    let result = encoded.result.expect("result");
    let actual = STANDARD
        .decode(result["frameBase64"].as_str().expect("frame"))
        .expect("base64");
    let expected = Mtr01Adapter::new(key)
        .encode(
            MTR01_MESSAGE_A_SUBSCRIBE,
            &ProtocolValues::from([("payload".into(), ProtocolValue::Bytes(vec![1]))]),
        )
        .expect("golden protocol");
    assert_eq!(actual, expected);
}

#[test]
fn form_only_creates_an_adapter_with_the_actual_hex_key() {
    for text in [hex::encode(FORM_KEY), hex::encode_upper(FORM_KEY)] {
        let handler = Mtr01PluginHandler::new();
        let response = create(
            &handler,
            BTreeMap::from([("__leeway_form_v1".into(), form(json!({"cmacKey":text})))]),
        );
        assert_protocol_key(&handler, response, FORM_KEY);
    }
}

#[test]
fn legacy_key_is_rejected_even_when_a_form_key_is_present() {
    for form_value in [
        Some(json!({"cmacKey":hex::encode(FORM_KEY)})),
        Some(json!({})),
        None,
    ] {
        let mut config = BTreeMap::from([("cmacKey".into(), bytes(&LEGACY_KEY))]);
        if let Some(value) = form_value {
            config.insert("__leeway_form_v1".into(), form(value));
        }
        let response = create(&Mtr01PluginHandler::new(), config);
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error").code,
            PluginWireErrorCode::ConfigurationInvalid
        );
    }
}

#[test]
fn a_real_form_key_is_required_when_configuration_is_empty() {
    for config in [
        BTreeMap::new(),
        BTreeMap::from([("__leeway_form_v1".into(), form(json!({})))]),
    ] {
        let response = create(&Mtr01PluginHandler::new(), config);
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error").code,
            PluginWireErrorCode::ConfigurationRequired
        );
    }
}

#[test]
fn invalid_form_data_is_rejected_without_echoing_input() {
    let valid = hex::encode(FORM_KEY);
    for document in [
        json!({"cmacKey":""}),
        json!({"cmacKey":"1".repeat(30)}),
        json!({"cmacKey":"Z".repeat(32)}),
        json!({"cmacKey":format!(" {valid}")}),
        json!({"cmacKey":32}),
        json!({"cmacKey":null}),
        json!({"cmacKey":{"$secret":"/cmacKey"}}),
        json!({"cmacKey":valid,"unexpected":"private-input-marker"}),
        json!([]),
    ] {
        let handler = Mtr01PluginHandler::new();
        let request = PluginHostRequest::Create {
            id: 1,
            abi_version: 1,
            config: PluginConfigurationInput::from_values(BTreeMap::from([(
                "__leeway_form_v1".into(),
                form(document),
            )])),
        };
        assert!(!format!("{request:?}").contains("private-input-marker"));
        let response = handler.handle(&request).expect("response");
        assert!(!response.ok);
        let encoded = serde_json::to_string(&response).expect("public error");
        assert!(!encoded.contains("private-input-marker") && !encoded.contains(&valid));
        assert_eq!(
            response.error.expect("error").code,
            PluginWireErrorCode::ConfigurationInvalid
        );
        assert!(!format!("{handler:?}").contains(&valid));
    }
}

#[test]
fn malformed_wire_unknown_fields_and_oversized_form_are_rejected() {
    for value in [
        PluginWireValue::Text {
            value: "not-bytes".into(),
        },
        PluginWireValue::Bytes {
            base64: "invalid***".into(),
        },
        bytes(b"{not-json"),
        bytes(&vec![b' '; 2_049]),
    ] {
        let response = create(
            &Mtr01PluginHandler::new(),
            BTreeMap::from([("__leeway_form_v1".into(), value)]),
        );
        assert_eq!(
            response.error.expect("error").code,
            PluginWireErrorCode::ConfigurationInvalid
        );
    }
    let response = create(
        &Mtr01PluginHandler::new(),
        BTreeMap::from([
            (
                "__leeway_form_v1".into(),
                form(json!({"cmacKey":hex::encode(FORM_KEY)})),
            ),
            ("unrecognized".into(), bytes(&[0])),
        ]),
    );
    assert_eq!(
        response.error.expect("error").code,
        PluginWireErrorCode::ConfigurationInvalid
    );
}

#[test]
fn signed_ui_requires_the_only_consumed_form_field_and_has_no_legacy_fields() {
    let ui: Value =
        serde_json::from_str(include_str!("../../bundle/Contents/Resources/ui.json")).expect("UI");
    PluginUiDefinition::validate(ui.clone(), &BTreeSet::new()).expect("UI without manual actions");
    assert_eq!(
        ui["controlLayout"],
        json!({"type":"form","formRef":"configForm"})
    );
    let definition = PluginFormDefinition::parse(ui["configForm"].clone()).expect("Form");
    assert!(!definition.validate(&json!({})).is_empty());
    assert!(
        definition
            .validate(&json!({"cmacKey":hex::encode(FORM_KEY)}))
            .is_empty()
    );
    assert_eq!(definition.fields().len(), 1);
    assert_eq!(definition.fields()[0]["path"], "/cmacKey");
    assert_eq!(
        definition.public_values(&json!({"cmacKey":hex::encode(FORM_KEY)}))["cmacKey"],
        json!({"$secret":"/cmacKey"})
    );
    let configuration: PluginConfigurationSchema = serde_json::from_str(include_str!(
        "../../bundle/Contents/Resources/configuration.json"
    ))
    .expect("configuration schema");
    assert!(configuration.fields.is_empty());
    assert_eq!(definition.fields()[0]["label"], "AES-CMAC 密钥");
    assert!(
        !definition.fields()[0]["help"]["fallback"]
            .as_str()
            .expect("help")
            .contains("Enter")
    );
    let manifest: PluginManifest =
        serde_json::from_str(include_str!("../../bundle/Contents/Resources/plugin.json"))
            .expect("manifest");
    assert_eq!(manifest.version, "1.0.3");
    assert_eq!(
        manifest.ui_file.as_deref(),
        Some("Contents/Resources/ui.json")
    );
    assert_eq!(manifest.files.ui_sha256.as_deref().map(str::len), Some(64));
}

#[test]
fn undeclared_optional_operations_are_explicitly_rejected() {
    let handler = Mtr01PluginHandler::new();
    for request in [
        PluginHostRequest::FormOptions {
            id: 1,
            abi_version: 1,
            source_id: "unsupported".into(),
            values: json!({}),
        },
        PluginHostRequest::SimulationCreate {
            id: 2,
            abi_version: 1,
            handle: 1,
        },
    ] {
        let response = handler.handle(&request).expect("response");
        assert_eq!(
            response.error.expect("error").code,
            PluginWireErrorCode::InvalidRequest
        );
    }
}
