//!
//! `descriptor.rs`
//! leeway-protocol-plugin-contracts / descriptor
//!
//! 文件职责：解析插件协议中与宿主能力和设备字段有关的安全描述。
//!

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::{PluginContractError, PluginSimulationDescriptor};

const BLUETOOTH_BASE_UUID_SUFFIX: &str = "00001000800000805f9b34fb";

/// 插件协议中与宿主能力有关的描述符。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginProtocolDescriptor {
    /// 协议 ID。
    pub protocol_id: String,
    /// 协议版本。
    pub protocol_version: String,
    /// definition kind。
    pub definition_kind: Option<String>,
    /// framing 声明。
    pub framing: Option<PluginFramingDescriptor>,
    /// canonical BLE Profile。
    pub ble_profile: Option<PluginBleProfile>,
    /// 显式启用的独立设备模拟能力；旧插件不声明此项。
    pub simulation: Option<PluginSimulationDescriptor>,
    /// 消息描述。
    #[serde(default)]
    pub messages: Vec<PluginMessageDescriptor>,
}

/// 固定 framing 描述。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginFramingDescriptor {
    /// framing kind。
    pub kind: String,
}

/// canonical BLE Profile。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginBleProfile {
    /// 稳定 Profile ID。
    pub id: String,
    /// 显示名称。
    pub name: String,
    /// Primary service UUID。
    pub service_uuid: String,
    /// 广播 UUID。
    pub advertisement_uuid: String,
    /// Central 写入 RX UUID。
    pub rx_uuid: String,
    /// Notify TX UUID。
    pub tx_uuid: String,
    /// 单次通知块字节数。
    pub notification_chunk_bytes: u16,
    /// 可选本地广播名称；平台可能限制实际广播长度。
    pub local_name: Option<String>,
    /// 入站值边界；缺省为旧字节流，`datagram` 保留每次 ATT 写入。
    pub receive_mode: Option<String>,
    /// 通知策略；`subscribedOnly` 要求实时订阅且禁止历史补发。
    pub notification_policy: Option<String>,
}

/// 插件消息描述。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginMessageDescriptor {
    /// 消息 ID。
    pub id: String,
    /// 消息载荷。
    pub payload: Option<PluginMessagePayload>,
}

/// 固定布局消息载荷描述。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginMessagePayload {
    /// 载荷种类。
    pub kind: String,
    /// 载荷长度。
    pub length_bytes: Option<usize>,
    /// 载荷默认端序。
    pub endianness: Option<PluginFieldEndianness>,
    /// 字段集合。
    #[serde(default)]
    pub fields: Vec<PluginFieldDescriptor>,
}

/// 协议数值字段的端序。
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum PluginFieldEndianness {
    /// 大端。
    Big,
    /// 小端。
    Little,
}

impl PluginFieldEndianness {
    /// 返回稳定文本表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Big => "big",
            Self::Little => "little",
        }
    }
}

/// 单个固定布局字段的声明。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginFieldDescriptor {
    /// 字段名。
    pub name: String,
    /// 字段类型。
    #[serde(rename = "type")]
    pub field_type: String,
    /// 起始偏移。
    pub offset_bytes: usize,
    /// 字段自身端序。
    pub endianness: Option<PluginFieldEndianness>,
    /// ASCII 左侧填充策略。
    pub padding: Option<String>,
    /// 重复组单行字节数。
    #[serde(default)]
    pub slot_bytes: Option<usize>,
    /// 重复组行字段。
    #[serde(default)]
    pub slot_layout: BTreeMap<String, PluginRepeatedFieldInput>,
}

/// 重复组行字段的原始声明。
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginRepeatedFieldInput {
    /// 行内起始偏移。
    pub offset_bytes: usize,
    /// 行内字段类型。
    #[serde(rename = "type")]
    pub field_type: String,
    /// 字段自身端序。
    pub endianness: Option<PluginFieldEndianness>,
    /// ASCII 填充策略。
    pub padding: Option<String>,
}

/// fixedLayout 字段的稳定元数据。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PluginFixedLayoutField<'a> {
    /// 字段名。
    pub name: &'a str,
    /// 起始偏移。
    pub offset_bytes: usize,
    /// 字段宽度。
    pub width_bytes: usize,
    /// 有效端序。
    pub endianness: Option<PluginFieldEndianness>,
    /// 是否为有符号整数。
    pub signed: bool,
    /// 数值最小值。
    pub minimum: i64,
    /// 数值最大值。
    pub maximum: i64,
}

/// 固定容量重复组的稳定只读元数据。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginRepeatedGroupDescriptor {
    /// 重复组字段名。
    pub name: String,
    /// 重复组在载荷中的起始偏移。
    pub offset_bytes: usize,
    /// 固定容量。
    pub item_count: usize,
    /// 单行字节数。
    pub item_bytes: usize,
    /// 行字段。
    pub fields: BTreeMap<String, PluginRepeatedGroupField>,
}

/// 重复组字段的稳定只读元数据。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginRepeatedGroupField {
    /// 字段名。
    pub name: String,
    /// 行内偏移。
    pub offset_bytes: usize,
    /// 字段宽度。
    pub width_bytes: usize,
    /// 字段种类。
    pub kind: PluginRepeatedGroupFieldKind,
}

/// 重复组字段种类。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginRepeatedGroupFieldKind {
    /// 整数。
    Integer {
        /// 是否以补码读取。
        signed: bool,
        /// 有效端序。
        endianness: Option<PluginFieldEndianness>,
        /// 最小值。
        minimum: i64,
        /// 最大值。
        maximum: i64,
    },
    /// ASCII 文本。
    Ascii {
        /// 左侧填充策略。
        padding: Option<String>,
    },
    /// 固定字节。
    Bytes,
}

/// fixedLayout 中可通用读取的字段。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginFixedLayoutValueField {
    /// 字段名。
    pub name: String,
    /// 起始偏移。
    pub offset_bytes: usize,
    /// 字段宽度。
    pub width_bytes: usize,
    /// 字段种类。
    pub kind: PluginRepeatedGroupFieldKind,
}

/// 从固定布局载荷解析出的字段值。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginDecodedField {
    /// 无符号整数。
    Unsigned(u64),
    /// 有符号整数。
    Signed(i64),
    /// 文本。
    Text(String),
    /// 原始字节。
    Bytes(Vec<u8>),
}

impl PluginProtocolDescriptor {
    /// 以非严格模式解析并校验插件协议描述符。
    ///
    /// BLE Profile 仍会自动启用严格定义类型校验；普通 fixedLayout 描述符
    /// 不要求声明 `definitionKind`。
    ///
    /// # Errors
    ///
    /// ID、framing、BLE Profile 或 fixedLayout 字段不合法时
    /// 返回 `InvalidProtocolDescriptor`。
    pub fn parse(value: &Value) -> Result<Self, PluginContractError> {
        Self::parse_with_strict(value, false)
    }

    /// 按调用方指定模式解析并校验插件协议描述符。
    ///
    /// `strict` 为 `true` 时要求 `definitionKind` 为 `native`。BLE Profile
    /// 无论该参数为何值都会启用严格定义类型校验。
    ///
    /// # Errors
    ///
    /// ID、严格定义类型、framing、BLE Profile 或 fixedLayout 字段不合法时
    /// 返回 `InvalidProtocolDescriptor`。
    pub fn parse_with_strict(value: &Value, strict: bool) -> Result<Self, PluginContractError> {
        let mut normalized = value.clone();
        if let Some(messages) = normalized.get_mut("messages").and_then(Value::as_array_mut) {
            for message in messages {
                let Some(payload) = message.get_mut("payload").and_then(Value::as_object_mut)
                else {
                    continue;
                };
                if payload.get("kind").and_then(Value::as_str) != Some("fixedLayout") {
                    payload.remove("fields");
                }
            }
        }
        let descriptor: Self = serde_json::from_value(normalized)
            .map_err(|_| PluginContractError::InvalidProtocolDescriptor)?;
        if !valid_protocol_id(&descriptor.protocol_id)
            || !valid_bounded_text(&descriptor.protocol_version)
        {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        if (strict || descriptor.ble_profile.is_some() || descriptor.simulation.is_some())
            && descriptor.definition_kind.as_deref() != Some("native")
        {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        if let Some(framing) = &descriptor.framing
            && !matches!(
                framing.kind.as_str(),
                "raw"
                    | "delimiter"
                    | "fixedLength"
                    | "lengthPrefixed"
                    | "fixedHeaderLengthPrefixed"
            )
        {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        if let Some(profile) = &descriptor.ble_profile {
            validate_ble_profile(profile)?;
            if profile.notification_policy.as_deref() == Some("subscribedOnly")
                && descriptor.simulation.is_none()
            {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            if profile
                .local_name
                .as_ref()
                .is_some_and(|name| !valid_ble_local_name(name))
                || profile
                    .receive_mode
                    .as_deref()
                    .is_some_and(|mode| !matches!(mode, "stream" | "datagram"))
                || profile
                    .notification_policy
                    .as_deref()
                    .is_some_and(|policy| !matches!(policy, "legacy" | "subscribedOnly"))
            {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
        }
        if let Some(simulation) = &descriptor.simulation {
            if descriptor.ble_profile.as_ref().is_some_and(|profile| {
                profile.receive_mode.as_deref() != Some("datagram")
                    || profile.notification_policy.as_deref() != Some("subscribedOnly")
            }) {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            let mut ids = std::collections::BTreeSet::new();
            if simulation.actions.len() > 32 {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            for action in &simulation.actions {
                if !valid_protocol_id(&action.id)
                    || !ids.insert(&action.id)
                    || !valid_bounded_text(&action.label)
                    || action.localized_labels.len() > 16
                    || action.localized_labels.iter().any(|(locale, label)| {
                        !valid_bounded_text(locale) || !valid_bounded_text(label)
                    })
                {
                    return Err(PluginContractError::InvalidProtocolDescriptor);
                }
            }
        }
        for message in &descriptor.messages {
            if !valid_bounded_text(&message.id) {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            if let Some(payload) = &message.payload
                && payload.kind == "fixedLayout"
            {
                validate_fixed_layout(payload)?;
            }
        }
        Ok(descriptor)
    }

    /// 是否声明了可划帧的流式 framing。
    #[must_use]
    pub fn stream_framing_declared(&self) -> bool {
        self.framing.as_ref().is_some_and(|framing| {
            matches!(
                framing.kind.as_str(),
                "delimiter" | "fixedLength" | "lengthPrefixed" | "fixedHeaderLengthPrefixed"
            )
        })
    }

    /// 返回已经验证的 canonical BLE Profile。
    #[must_use]
    pub fn validated_ble_profile(&self) -> Option<&PluginBleProfile> {
        self.ble_profile.as_ref()
    }

    /// 查找 fixedLayout 字段并计算其有效数值元数据。
    ///
    /// # Errors
    ///
    /// 消息、字段或数值类型不合法时返回 `InvalidProtocolDescriptor`。
    pub fn fixed_layout_field(
        &self,
        message_id: &str,
        field_id: &str,
    ) -> Result<PluginFixedLayoutField<'_>, PluginContractError> {
        let message = self
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let payload = message
            .payload
            .as_ref()
            .filter(|payload| payload.kind == "fixedLayout")
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let field = payload
            .fields
            .iter()
            .find(|field| field.name == field_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let (width_bytes, signed, minimum, maximum, forced_endianness) =
            field_shape(&field.field_type, field.endianness, payload.endianness)?;
        let end_byte = field
            .offset_bytes
            .checked_add(width_bytes)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let length = payload
            .length_bytes
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        if end_byte > length {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        Ok(PluginFixedLayoutField {
            name: &field.name,
            offset_bytes: field.offset_bytes,
            width_bytes,
            endianness: forced_endianness,
            signed,
            minimum,
            maximum,
        })
    }

    /// 查找 fixedLayout 中任意可通用编辑的字段。
    ///
    /// # Errors
    ///
    /// 消息、字段、类型、端序或边界不合法时返回
    /// `InvalidProtocolDescriptor`。
    pub fn fixed_layout_value_field(
        &self,
        message_id: &str,
        field_id: &str,
    ) -> Result<PluginFixedLayoutValueField, PluginContractError> {
        let message = self
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let payload = message
            .payload
            .as_ref()
            .filter(|payload| payload.kind == "fixedLayout")
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let field = payload
            .fields
            .iter()
            .find(|field| field.name == field_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let (kind, width_bytes) = value_field_shape(
            &field.field_type,
            field.endianness,
            payload.endianness,
            field.padding.clone(),
        )?;
        let end = field
            .offset_bytes
            .checked_add(width_bytes)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        if end
            > payload
                .length_bytes
                .ok_or(PluginContractError::InvalidProtocolDescriptor)?
        {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        Ok(PluginFixedLayoutValueField {
            name: field.name.clone(),
            offset_bytes: field.offset_bytes,
            width_bytes,
            kind,
        })
    }

    /// 从固定的协议数据域解析全部可读取字段。
    ///
    /// # Errors
    ///
    /// 消息、载荷布局、字段类型、端序或边界不合法时返回错误。
    pub fn decode_fixed_layout_fields(
        &self,
        message_id: &str,
        payload: &[u8],
    ) -> Result<BTreeMap<String, PluginDecodedField>, PluginContractError> {
        let message = self
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let layout = message
            .payload
            .as_ref()
            .filter(|payload| payload.kind == "fixedLayout")
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        if layout.length_bytes != Some(payload.len()) {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        let mut values = BTreeMap::new();
        for field in &layout.fields {
            let (kind, width) = value_field_shape(
                &field.field_type,
                field.endianness,
                layout.endianness,
                field.padding.clone(),
            )?;
            let end = field
                .offset_bytes
                .checked_add(width)
                .filter(|end| *end <= payload.len())
                .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
            let bytes = &payload[field.offset_bytes..end];
            let value = match kind {
                PluginRepeatedGroupFieldKind::Integer {
                    signed, endianness, ..
                } => {
                    let unsigned = match endianness {
                        Some(PluginFieldEndianness::Little) => bytes
                            .iter()
                            .enumerate()
                            .fold(0_u64, |value, (index, byte)| {
                                value | (u64::from(*byte) << (index * 8))
                            }),
                        Some(PluginFieldEndianness::Big) => bytes
                            .iter()
                            .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)),
                        None if bytes.len() == 1 => u64::from(bytes[0]),
                        None => return Err(PluginContractError::InvalidProtocolDescriptor),
                    };
                    if signed {
                        let shift = 64 - bytes.len() * 8;
                        PluginDecodedField::Signed((unsigned << shift).cast_signed() >> shift)
                    } else {
                        PluginDecodedField::Unsigned(unsigned)
                    }
                }
                PluginRepeatedGroupFieldKind::Ascii { padding } => {
                    let bytes = match padding.as_deref() {
                        Some("leftWithDelimiter") => {
                            let start = bytes
                                .iter()
                                .position(|byte| *byte != 0xEF)
                                .unwrap_or(bytes.len());
                            &bytes[start..]
                        }
                        Some(_) => return Err(PluginContractError::InvalidProtocolDescriptor),
                        None => bytes,
                    };
                    PluginDecodedField::Text(
                        String::from_utf8(bytes.to_vec())
                            .map_err(|_| PluginContractError::InvalidProtocolDescriptor)?,
                    )
                }
                PluginRepeatedGroupFieldKind::Bytes => PluginDecodedField::Bytes(bytes.to_vec()),
            };
            values.insert(field.name.clone(), value);
        }
        Ok(values)
    }

    /// 解析固定容量重复组。
    ///
    /// # Errors
    ///
    /// 消息、字段类型、行宽、字段范围或重叠不合法时返回
    /// `InvalidProtocolDescriptor`。
    pub fn repeated_group(
        &self,
        message_id: &str,
        field_id: &str,
    ) -> Result<PluginRepeatedGroupDescriptor, PluginContractError> {
        let message = self
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let payload = message
            .payload
            .as_ref()
            .filter(|payload| payload.kind == "fixedLayout")
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let field = payload
            .fields
            .iter()
            .find(|field| field.name == field_id)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let Some((_, item_count)) = named_array_shape(&field.field_type)? else {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        };
        let item_bytes = field
            .slot_bytes
            .filter(|bytes| *bytes > 0)
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        if item_count == 0 || field.slot_layout.is_empty() {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        let group_end = field
            .offset_bytes
            .checked_add(
                item_count
                    .checked_mul(item_bytes)
                    .ok_or(PluginContractError::InvalidProtocolDescriptor)?,
            )
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        let payload_length = payload
            .length_bytes
            .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
        if group_end > payload_length {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }

        let mut intervals = Vec::with_capacity(field.slot_layout.len());
        let mut fields = BTreeMap::new();
        for (name, input) in &field.slot_layout {
            if !valid_bounded_text(name)
                || input
                    .padding
                    .as_deref()
                    .is_some_and(|value| !valid_bounded_text(value))
            {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            let (kind, width_bytes) = repeated_field_shape(input, payload.endianness)?;
            let end = input
                .offset_bytes
                .checked_add(width_bytes)
                .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
            if end > item_bytes {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
            intervals.push((input.offset_bytes, end));
            fields.insert(
                name.clone(),
                PluginRepeatedGroupField {
                    name: name.clone(),
                    offset_bytes: input.offset_bytes,
                    width_bytes,
                    kind,
                },
            );
        }
        intervals.sort_unstable();
        if intervals.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        Ok(PluginRepeatedGroupDescriptor {
            name: field.name.clone(),
            offset_bytes: field.offset_bytes,
            item_count,
            item_bytes,
            fields,
        })
    }
}

fn repeated_field_shape(
    input: &PluginRepeatedFieldInput,
    payload_endianness: Option<PluginFieldEndianness>,
) -> Result<(PluginRepeatedGroupFieldKind, usize), PluginContractError> {
    if let Some((prefix, width)) = named_array_shape(&input.field_type)? {
        let kind = match prefix {
            "ascii" => PluginRepeatedGroupFieldKind::Ascii {
                padding: input.padding.clone(),
            },
            "bytes" => {
                if input.padding.is_some() {
                    return Err(PluginContractError::InvalidProtocolDescriptor);
                }
                PluginRepeatedGroupFieldKind::Bytes
            }
            _ => return Err(PluginContractError::InvalidProtocolDescriptor),
        };
        return Ok((kind, width));
    }
    let (width_bytes, signed, minimum, maximum, endianness) =
        field_shape(&input.field_type, input.endianness, payload_endianness)?;
    if input.padding.is_some() {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    }
    Ok((
        PluginRepeatedGroupFieldKind::Integer {
            signed,
            endianness,
            minimum,
            maximum,
        },
        width_bytes,
    ))
}

fn named_array_shape(field_type: &str) -> Result<Option<(&str, usize)>, PluginContractError> {
    let Some((prefix, count)) = field_type.rsplit_once('[') else {
        return Ok(None);
    };
    let Some(count) = count.strip_suffix(']') else {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    };
    let count = count
        .parse::<usize>()
        .map_err(|_| PluginContractError::InvalidProtocolDescriptor)?;
    if prefix.is_empty() || count == 0 {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    }
    Ok(Some((prefix, count)))
}

fn value_field_shape(
    field_type: &str,
    field_endianness: Option<PluginFieldEndianness>,
    payload_endianness: Option<PluginFieldEndianness>,
    padding: Option<String>,
) -> Result<(PluginRepeatedGroupFieldKind, usize), PluginContractError> {
    if let Some((prefix, width)) = named_array_shape(field_type)? {
        let kind = match prefix {
            "ascii" => PluginRepeatedGroupFieldKind::Ascii { padding },
            "bytes" if padding.is_none() => PluginRepeatedGroupFieldKind::Bytes,
            "u8" | "i8" | "u16" | "i16" | "u24be" | "i24be" => {
                let (element_bytes, _, _, _, _) =
                    field_shape(prefix, field_endianness, payload_endianness)?;
                let total_bytes = width
                    .checked_mul(element_bytes)
                    .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
                return Ok((PluginRepeatedGroupFieldKind::Bytes, total_bytes));
            }
            _ => return Err(PluginContractError::InvalidProtocolDescriptor),
        };
        return Ok((kind, width));
    }
    let (width_bytes, signed, minimum, maximum, endianness) =
        field_shape(field_type, field_endianness, payload_endianness)?;
    Ok((
        PluginRepeatedGroupFieldKind::Integer {
            signed,
            endianness,
            minimum,
            maximum,
        },
        width_bytes,
    ))
}

fn valid_protocol_id(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        && value.len() <= 64
}

fn valid_bounded_text(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 64
}

fn valid_ble_local_name(name: &str) -> bool {
    let expanded = name.replace("{instanceSuffix}", "ABCDEF");
    !name.is_empty()
        && name.len() <= 64
        && expanded.len() <= 20
        && !expanded.contains(['{', '}'])
        && !expanded.chars().any(char::is_control)
        && name.matches("{instanceSuffix}").count() <= 1
}

fn validate_ble_profile(profile: &PluginBleProfile) -> Result<(), PluginContractError> {
    if !valid_bounded_text(&profile.id)
        || !valid_bounded_text(&profile.name)
        || !(1..=512).contains(&profile.notification_chunk_bytes)
        || !valid_uuid(&profile.service_uuid)
        || !valid_uuid(&profile.rx_uuid)
        || !valid_uuid(&profile.tx_uuid)
        || profile.rx_uuid.eq_ignore_ascii_case(&profile.service_uuid)
        || profile.tx_uuid.eq_ignore_ascii_case(&profile.service_uuid)
    {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    }
    let service = normalized_uuid(&profile.service_uuid)
        .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
    let valid_advertisement = if profile.advertisement_uuid.len() == 4
        && profile
            .advertisement_uuid
            .bytes()
            .all(is_uppercase_hex_digit)
    {
        let advertisement = profile.advertisement_uuid.to_ascii_lowercase();
        format!("0000{advertisement}{BLUETOOTH_BASE_UUID_SUFFIX}") == service
    } else {
        normalized_uuid(&profile.advertisement_uuid).is_some_and(|value| value == service)
    };
    if !valid_advertisement {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    }
    Ok(())
}

fn valid_uuid(value: &str) -> bool {
    normalized_uuid(value).is_some()
}

fn normalized_uuid(value: &str) -> Option<String> {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 5
        || parts[0].len() != 8
        || parts[1].len() != 4
        || parts[2].len() != 4
        || parts[3].len() != 4
        || parts[4].len() != 12
        || !value
            .bytes()
            .all(|byte| is_uppercase_hex_digit(byte) || byte == b'-')
    {
        return None;
    }
    Some(value.replace('-', "").to_ascii_lowercase())
}

fn is_uppercase_hex_digit(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'A'..=b'F')
}

fn validate_fixed_layout(payload: &PluginMessagePayload) -> Result<(), PluginContractError> {
    let length = payload
        .length_bytes
        .filter(|length| *length > 0)
        .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
    for field in &payload.fields {
        if field.name.is_empty() || field.offset_bytes > length {
            return Err(PluginContractError::InvalidProtocolDescriptor);
        }
        if matches!(
            field.field_type.as_str(),
            "u8" | "i8" | "u16" | "i16" | "u24be" | "i24be"
        ) {
            let (width, _, _, _, _) =
                field_shape(&field.field_type, field.endianness, payload.endianness)?;
            let end_byte = field
                .offset_bytes
                .checked_add(width)
                .ok_or(PluginContractError::InvalidProtocolDescriptor)?;
            if end_byte > length {
                return Err(PluginContractError::InvalidProtocolDescriptor);
            }
        }
    }
    Ok(())
}

fn field_shape(
    field_type: &str,
    field_endianness: Option<PluginFieldEndianness>,
    payload_endianness: Option<PluginFieldEndianness>,
) -> Result<(usize, bool, i64, i64, Option<PluginFieldEndianness>), PluginContractError> {
    let (width, signed, minimum, maximum) = match field_type {
        "u8" => (1, false, 0, i64::from(u8::MAX)),
        "i8" => (1, true, i64::from(i8::MIN), i64::from(i8::MAX)),
        "u16" => (2, false, 0, i64::from(u16::MAX)),
        "i16" => (2, true, i64::from(i16::MIN), i64::from(i16::MAX)),
        "u24be" => (3, false, 0, 0x00ff_ffff),
        "i24be" => (3, true, -8_388_608, 8_388_607),
        _ => return Err(PluginContractError::InvalidProtocolDescriptor),
    };
    let endianness = match field_type {
        "u8" | "i8" => None,
        "u24be" | "i24be" => Some(PluginFieldEndianness::Big),
        _ => field_endianness.or(payload_endianness),
    };
    if width > 1 && endianness.is_none() && !matches!(field_type, "u24be" | "i24be") {
        return Err(PluginContractError::InvalidProtocolDescriptor);
    }
    Ok((width, signed, minimum, maximum, endianness))
}
