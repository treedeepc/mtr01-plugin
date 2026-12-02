# Mtr01 开发指导

## 协议行为

当前实现使用 MTR01 TCZQ 固定帧头、长度域和 16 字节 AES-CMAC：

- 支持 V1.5.1 的 A/B/C/D 请求和应答消息；
- Bundle 使用 canonical BLE Profile，通知载荷块为 244 字节；
- 默认场景 ID 为 `mtr01-sim`，收到 `aSubscribe` 后发送 `aData`；
- 默认场景通过 `editableCollections.bmsDevices` 暴露 7 个 BMS 扫描槽位；
  模拟器只显示实际 BMS，编码 C@ 时自动补齐 30 字节 EF 空槽。
- `editableFields` 的 26 个字段覆盖 A@ 全部可读字段、B@ 设备信息以及基础/运行配置字段：
  单体电压数组、电芯温度数组、状态、容量、数据来源、故障码、名称、序列号、
  软硬件版本、BMS/电池型号、波特率、整车协议、车辆品牌、电芯串数、电耗和 OCV。

修改协议时应同时更新：

1. `bundle/Contents/Resources/protocol.json`；
2. `plugin/src/handler.rs`；
3. `protocol/src/definition.rs`；
4. `plugin/tests/mtr01_plugin_tests.rs`；
5. `bundle/Contents/Resources/scenario.json`；
6. 最后更新 manifest 资源摘要。

## ABI v1 基础八个操作

处理器必须实现：

- `describe`：返回与 `protocol.json` 完全一致的协议定义；
- `create`：返回不透明实例句柄；
- `destroy`：释放实例句柄；
- `encode`：把消息字段编码为完整帧；
- `decode`：把完整帧解码为消息 ID、字段和原始字节；
- `streamCreate`：返回不透明流句柄；
- `streamPush`：接收 Base64 字节并返回完整帧数组；
- `streamDestroy`：释放流句柄。

可恢复协议错误使用 `{ok:false,error}`；ABI 指针、长度和 JSON 边界错误由
`leeway-protocol-plugin-abi` 统一拒绝。

## 配置模型

1.0.2 同步 UI/Form contracts SDK，保留现有 ABI v1。SDK 新增的原生模拟操作和
`formOptions` 属于可选能力；MTR01 没有声明它们，处理器明确返回受控的
`InvalidRequest`，不伪造动作或选项。

`configuration.json` 保留可缺省的旧 `cmacKey` 字段：`secretBytes/hex`、
固定 16 字节，由宿主在调用前解码为 wire Base64。
`ui.json` 的 Form 只声明同样的实际 CMAC 密钥，用 `password` 控件接收严格的
32 位十六进制字符串；秘密不含默认值、枚举或显示条件。

宿主将已保存 Form 的 **values 对象本身** 编码为 UTF-8 JSON，再作为
`__leeway_form_v1` 的 `PluginWireValue::Bytes` 传入。它不是公开占位对象，
也不包含草稿 ID、修订或 `secretChanges`。处理器通过
`plugin/src/configuration.rs` 验证该对象、拒绝未知属性，优先使用其密钥；
Form 缺省密钥时才回退到旧 `cmacKey`。两者都不存在时仍返回
`ConfigurationRequired`；无效 Form 不得静默回退。解析后的 JSON、字节和临时
密钥副本会清零，错误与 Debug 输出不包含输入内容。

清除 Form 密钥并成功保存后可能回退到旧密钥；这不等于删除旧配置中的密钥。
真实密钥不得写入日志、文档或测试夹具，测试只使用人工固定字节。

Form 使用 `savePolicy: explicit` 与 `applyPolicy: immediate`；已有活动会话时
由宿主拒绝切换配置。设备的 26 个场景字段和 BMS 集合继续使用原有
`editableFields/editableCollections`，不复制为处理器未消费的 Form 字段。

## 原始协议文档

`docs/PROTOCOL.md` 保存 MTR01 V1.5.1 的设备原始协议、帧格式、消息字段、
连接状态和安全边界。构建脚本将它打包为 `Contents/Resources/protocol.md`，
并把路径和 SHA-256 写入最终 Manifest。模拟器和 AI 通过
`deviceDebug.simulator.protocol` 以 markdown 分页读取。

## BMS 设备功能

`deviceFunctions` 只使用 V1.5.1 现有消息，不增加线上字段：

- `configureBms` 接收 B#01，保存 BMS 型号、电池类型、波特率、整车协议和品牌；
- `connectOnceBms` 处理 C#02 control 01，保存连接地址并切换到 BMS 孪生报告；
- `bindAndConnectBms` 处理 C#02 control 02，切换报告并记录已绑定；
- `disconnectBms` 处理 C#02 control 03，恢复本地测算报告且不发送 C@。

连接和断开通过把 `report` 切换到 `bmsTwinReport` 或 `localReport` 改变 A@
offset 87 的 `dataSource`，A@ 仍固定为 89 字节。B#01 同时保存当前配置状态，
使后续连接功能可以由 `configured` 启用。模拟器通用 Core 不包含 MTR01 分支。

## 配置持久化

`configureBms` 和 `configureRuntime` 的绑定通过 `editableFieldId` 声明请求
字段对应的设备配置项：

- B#01 的 BMS 型号、电池类型、波特率、整车协议和车辆品牌；
- B#02 的额定容量、电芯串数、百公里电耗和 OCV。

Runtime 收到匹配配置后会更新活动模拟器场景、立即刷新设备配置窗口，并把完整
字段与 BMS 集合快照写入本机插件私有状态目录。设置窗口手动应用的值也写入同一
状态。Runtime 或模拟器重启后，在重新配置 CMAC 密钥时使用最后一次保存值，而不是
重新采用插件 Bundle 中的预设值；只有状态损坏或字段不再兼容时才回退预设。

## 安全边界

- 插件仅提供协议适配、受限配置和默认场景。
- contracts SDK 禁止 unsafe；ABI 与插件 crate 默认拒绝 unsafe。
- 仅 `plugin/src/ffi.rs` 的 `#[allow(unsafe_code)]` 模块可以承载 C ABI 指针。
- 新增 unsafe 块必须带中文 `SAFETY` 说明并单独评审。
- 插件不得打开 socket、串口、文件、窗口或 Runtime 管理能力。

## 签名与安装

插件与新建插件模板使用相同签名策略：`bash scripts/build-plugin.sh` 默认以
ad-hoc 临时签名封装 Bundle 和 dylib，不要求同 Leeway Team ID，可由用户
批准后手动安装。构建脚本继续严格验证 CodeResources、资源 SHA-256、
架构、签名和依赖；UI 额外要求 manifest 的 `uiFile/uiSha256` 成对存在、
实际文件哈希一致，并在 CodeResources 中具有不可省略的 SHA-256 seal。
宿主加载时还验证 ABI 与包结构及 UI 语义。

如需要嵌入已公证 App 发布，使用
`LEEWAY_CODE_SIGN_IDENTITY="Developer ID Application: ..."` 指定有效 Apple
签名身份。Bundle 与 dylib 使用同一签名团队并校验可信证书链和时间戳。

`--local` 仅隔离构建产物输出目录，不启用单独的 Runtime 信任策略，
不写本机专用标记。验证变体通过
`scripts/build-verification-plugin.sh` 使用相同签名策略及独立输出路径。

ad-hoc 签名不证明发布者身份；原生插件仍以宿主用户权限运行。
禁止将签名凭据、秘密或本机构建产物写入 Git。
