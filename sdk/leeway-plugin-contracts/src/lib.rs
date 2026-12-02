//!
//! leeway-protocol-plugin-contracts
//!
//! 文件职责：定义官方协议插件清单、配置和宿主 wire 契约。
//!

#![forbid(unsafe_code)]

mod configuration;
mod descriptor;
mod error;
mod form;
mod form_migration;
mod form_schema;
mod form_values;
mod manifest;
mod simulation;
mod ui;
mod wire;

pub use configuration::{
    MAX_PLUGIN_CONFIGURATION_FIELDS, PluginConfigurationField, PluginConfigurationInput,
    PluginConfigurationSchema, PluginFieldEncoding, PluginFieldType,
};
pub use descriptor::{
    PluginBleProfile, PluginDecodedField, PluginFieldEndianness, PluginFixedLayoutField,
    PluginFixedLayoutValueField, PluginFramingDescriptor, PluginMessageDescriptor,
    PluginMessagePayload, PluginProtocolDescriptor, PluginRepeatedFieldInput,
    PluginRepeatedGroupDescriptor, PluginRepeatedGroupField, PluginRepeatedGroupFieldKind,
};
pub use error::PluginContractError;
pub use form::{
    MAX_PLUGIN_FORM_BYTES, MAX_PLUGIN_FORM_NODES, PluginFormDefinition, PluginFormError,
    PluginFormFieldState, PluginFormIssue, PluginFormOption, PluginFormResource,
};
pub use manifest::{PluginFileHashes, PluginManifest};
pub use simulation::{
    MAX_SIMULATION_OUTPUT_BYTES, MAX_SIMULATION_OUTPUT_FRAMES, PluginSimulationAction,
    PluginSimulationDescriptor, PluginSimulationEvent,
};
pub use wire::{
    PluginHostRequest, PluginHostResponse, PluginOperation, PluginWireError, PluginWireErrorCode,
    PluginWireValue,
};

pub use ui::{PluginUiDefinition, PluginUiError};
