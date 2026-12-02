//! 文件职责：定义显式启用的插件设备模拟会话、动作和生命周期事件。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 插件单次模拟事件最多允许产生的帧数。
pub const MAX_SIMULATION_OUTPUT_FRAMES: usize = 64;
/// 插件单次模拟事件输出的累计字节上限。
pub const MAX_SIMULATION_OUTPUT_BYTES: usize = 64 * 1024;

/// 插件提供的独立设备模拟能力；缺省时继续使用旧场景规则引擎。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginSimulationDescriptor {
    /// 可从本地设备界面触发的有界动作。
    pub actions: Vec<PluginSimulationAction>,
}

/// 一个由插件声明并在本地触发的设备动作。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginSimulationAction {
    /// 稳定动作 ID，与线上协议消息 ID 无关。
    pub id: String,
    /// 默认动作标签。
    pub label: String,
    /// 可选语言标签。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized_labels: BTreeMap<String, String>,
}

/// 只传给独立模拟句柄的事件，不编码为线上数据。
#[derive(Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum PluginSimulationEvent {
    /// 新的物理连接已建立；插件清除上一连接的全部会话数据。
    Connected,
    /// 连接终止；插件清除加密字与待发送事件。
    Disconnected,
    /// 当前连接的通知订阅发生变化。
    NotifySubscriptionChanged {
        /// 当前是否订阅通知。
        enabled: bool,
    },
    /// 一次完整入站值；不得合并不同 ATT 写入。
    Input {
        /// 完整帧的标准 Base64 文本。
        frame_base64: String,
    },
    /// 本地已识别的设备动作，不包含硬件检测阈值。
    Action {
        /// 在模拟能力中声明的稳定动作 ID。
        action_id: String,
    },
}

// 使用空结构变体执行严格反序列化，避免 serde 的单元变体忽略未知字段。
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SimulationEventInput {
    Connected {},
    Disconnected {},
    NotifySubscriptionChanged { enabled: bool },
    Input { frame_base64: String },
    Action { action_id: String },
}

impl<'de> Deserialize<'de> for PluginSimulationEvent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(match SimulationEventInput::deserialize(deserializer)? {
            SimulationEventInput::Connected {} => Self::Connected,
            SimulationEventInput::Disconnected {} => Self::Disconnected,
            SimulationEventInput::NotifySubscriptionChanged { enabled } => {
                Self::NotifySubscriptionChanged { enabled }
            }
            SimulationEventInput::Input { frame_base64 } => Self::Input { frame_base64 },
            SimulationEventInput::Action { action_id } => Self::Action { action_id },
        })
    }
}

impl std::fmt::Debug for PluginSimulationEvent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connected => formatter.write_str("Connected"),
            Self::Disconnected => formatter.write_str("Disconnected"),
            Self::NotifySubscriptionChanged { enabled } => formatter
                .debug_struct("NotifySubscriptionChanged")
                .field("enabled", enabled)
                .finish(),
            Self::Input { .. } => formatter.write_str("Input { frame: [REDACTED] }"),
            Self::Action { action_id } => formatter
                .debug_struct("Action")
                .field("action_id", action_id)
                .finish(),
        }
    }
}
