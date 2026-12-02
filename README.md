# Mtr01 官方协议插件

本目录是独立 Cargo workspace，可脱离 Leeway 源码完成测试和签名构建。

- 插件 ID：`com.leeway.mtr01`
- 插件版本：`1.0.2`
- 协议 ID：`mtr01-protocol`
- 生成 crate：`leeway-protocol-mtr01-plugin`
- 默认场景：`mtr01-sim`
- BMS 列表：`editableCollections.bmsDevices`，协议容量 7，每槽 30 字节
- 设备参数：A@ 全部字段、B@ 设备信息、基础配置、运行参数、OCV 和状态，共 26 个标量配置项
- BMS 流程：`deviceFunctions` 声明基础配置、即时连接、绑定连接和断开解绑
- 配置持久化：上位机 B#01/B#02 与设置窗口修改会保存到 Runtime 私有状态目录

## 1.0.2 的 UI 与配置

本版使用 Leeway UI Schema v1，新增受资源摘要与 Bundle 签名共同保护的
`Contents/Resources/ui.json`。请配合支持该 UI/Form 契约的 Leeway 版本使用。

Form 只提供处理器实际消费的 AES-CMAC 密钥，保存时校验为 **32 位十六进制**
（16 字节），并通过宿主敏感字节通道传给插件。使用显式保存与立即应用策略；
活动模拟会话需要先停止，再保存新密钥。

| 当前输入 | 实际使用的密钥 |
| --- | --- |
| Form 中已保存密钥 | 使用 Form 密钥，优先于旧版密钥 |
| Form 未保存密钥，旧版配置存在密钥 | 继续使用旧版 `cmacKey` |
| Form 和旧版配置均无密钥 | 处理器拒绝创建，提示需要配置 |
| Form 中的密钥格式错误 | 拒绝此次配置，不静默回退旧密钥 |

密码输入留空表示保留已有值。点击清除并成功保存会清除 **Form 中的密钥**；
如果旧版配置仍保存了 `cmacKey`，插件会回退使用它，旧密钥不会因此被删除。
两处 Schema 的密钥字段均可缺省，处理器最终要求至少一处提供有效密钥，
因此已有旧版配置无需复制密钥即可继续工作。

原有 26 个设备字段、7 槽 BMS 集合与协议触发的设备功能继续由
`scenario.json` 声明。它们使用通用设备字段页；新增的 CMAC Form 使用独立参数页。
当前 MTR01 没有可由用户直接点击的 `deviceActions`，因此采用 Form 布局，
不把收到协议消息才运行的 `deviceFunctions` 转换为按钮。

## 目录

| 路径 | 职责 |
| --- | --- |
| `plugin/` | 协议处理器、C ABI 入口和 Rust 测试 |
| `sdk/` | 当前 ABI v1 与 contracts 的独立源码快照 |
| `bundle/` | 插件 manifest、协议、模拟场景和配置 |
| `docs/PROTOCOL.md` | MTR01 V1.5.1 原始协议说明，构建时随插件打包 |
| `scripts/build-plugin.sh` | 模板校验、Release 构建、默认临时签名或指定 Apple 身份签名 |

## 测试

```bash
cargo test -p leeway-protocol-mtr01
cargo test -p leeway-protocol-mtr01-plugin
python3 scripts/test-build-plugin-ui-guard.py
bash scripts/test-build-plugin-output-guard.sh
```

首次测试或构建会生成根目录 `Cargo.lock`。官方插件项目应将
`Cargo.lock` 作为可复现资产提交。

## 校验

```bash
bash scripts/build-plugin.sh --validate-template
```

校验只读取 Bundle，不修改文件。修改 `protocol.json`、`scenario.json`、
`configuration.json` 或 `ui.json` 后，应先运行：

```bash
shasum -a 256 bundle/Contents/Resources/protocol.json
shasum -a 256 bundle/Contents/Resources/scenario.json
shasum -a 256 bundle/Contents/Resources/configuration.json
shasum -a 256 bundle/Contents/Resources/ui.json
```

再把新摘要写入 `bundle/Contents/Resources/plugin.json` 的对应字段，最后重新
运行模板校验。

## 插件构建与签名

默认使用 ad-hoc 临时签名，**无需 Apple 开发者账号或 Leeway Team ID**：

```bash
bash scripts/build-plugin.sh --json
```

产物为 `.build/protocol-plugins/com.leeway.mtr01.leewayplugin`，可经用户批准在
Leeway Pro 正式版或本机测试版中手动安装。输出的 `trustMode` 为 `signed`、
`signatureMode` 为 `adhoc`，且 `publishable: false`；临时签名只保证
文件完整性，**不能证明发布者身份**。

如需将插件嵌入已公证的 App 公开发行，可使用自己的有效 Apple 开发者身份：

```bash
LEEWAY_CODE_SIGN_IDENTITY="Developer ID Application: ..." \
  bash scripts/build-plugin.sh --json
```

构建器对 Bundle 与 dylib 做签名和完整性检查，同时更新资源哈希、架构列表
和原始协议文档的摘要，并核对 UI 的实际 SHA-256 CodeResources seal，拒绝
未封装、可选或省略的 UI 资源；Apple 签名必须具有受信链、签名时间戳和一致的发布团队。
构建需要 Rust 工具链、Xcode 命令行工具、`jq` 和 Python 3。

兼容 `--local` 参数：仍采用 ad-hoc 签名，仅将输出改为
`.build/protocol-plugins/local/com.leeway.mtr01.leewayplugin`，不写特殊标记。
验证变体使用 `bash scripts/build-verification-plugin.sh --json`，默认输出到
`.build/verification/`，不会覆盖正常插件。

所有插件在安装时还会检查包结构、SHA-256、依赖和 ABI；独立宿主提供
故障隔离但并不是完整权限沙箱。只安装可信来源的原生插件。

## 清理

`target`、`.build` 和项目根 `Cargo.lock` 的状态可独立检查。删除
`target` 或 `.build` 不会修改源文件；`Cargo.lock` 是复现资产，不建议删除。
