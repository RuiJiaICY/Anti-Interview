[English](README.md) | **简体中文**

---

# AntiInterview

一个桌面悬浮窗,帮你思考面试题和笔试题。截屏或对着麦克风说话,按一个
快捷键,流式 LLM 回答就会渲染在一个半透明、置顶的窗口里 —— 这个窗口
**对屏幕录制 / 屏幕共享工具不可见**。

基于 Tauri 2(Rust 后端 + React/Vite 前端)。Windows 和 macOS 单二进制。

---

## 功能

- **截图解题** —— `Ctrl+H` 截屏,`Ctrl+Enter` 提问。流式返回三段式答案
  (问题分析 / 解决方案 / 关键要点)。
- **语音解题** —— `Ctrl+A` 切换实时 ASR 会话,`Ctrl+Enter` 把转录文本 + 最近
  N 轮历史送给 LLM。多轮对话用滑动窗口管理上下文。
- **多 provider LLM** —— OpenAI、Azure OpenAI(chat-completions API)、
  Azure OpenAI Responses(给 `gpt-5.x` 用)、Anthropic Claude、OpenRouter,
  或任何 OpenAI 兼容的自定义 endpoint。
- **隐身悬浮窗** —— Windows 上调用 `SetWindowDisplayAffinity` 加
  `WDA_EXCLUDEFROMCAPTURE`,让悬浮窗对所有主流录屏工具、浏览器
  `getDisplayMedia`、系统截图工具都不可见。macOS 上用 NSPanel + alpha-fade
  把悬浮窗从 `CGDisplayCreateImage` 的捕获瞬间里"擦掉"。
- **穿透点击、不抢焦点、不进任务栏** —— 悬浮窗永远不抢焦点,不在 Alt-Tab
  里出现,只有顶部 toolbar 接收鼠标,面板主体全部穿透。
- **快捷键全覆盖** —— 移动 / 缩放 / 滚动 / 透明度 / 主题 / 字号 / 隐藏
  全是全局快捷键,见 [快捷键](#快捷键)。
- **Deep thinking 开关** —— `Ctrl+T` 翻转 prompt 里的一个提示位,鼓励模型
  在难题上多想一会。

---

## 架构

```
+----------------------+        IPC        +-----------------------+
|   React + Vite UI    | <---------------> |   Rust (Tauri 2)      |
|   (src-ui/)          |   bindings.ts     |   (src-tauri/)        |
+----------------------+                   +-----------------------+
                                                     |
            +--------------------+-------------------+-------+
            |                    |                   |       |
            v                    v                   v       v
        capture.rs           audio/             llm/      window.rs
       (屏幕截图 + 裁剪)    (cpal 麦克风 +    (4 个 provider,(隐身、穿透、
                            豆包 ASR          流式 SSE +     命中测试)
                            WebSocket)        cancel)
```

完整的命令清单(24 个 Tauri 命令)和测试分层在
[`E2E_COVERAGE_MATRIX.yaml`](E2E_COVERAGE_MATRIX.yaml)。

---

## 快速开始(Windows)

前置:Node 18+、Rust 1.95+、Visual Studio 2022 装了 **"使用 C++ 的桌面开发"**
工作负载。完整工具链步骤见 [`docs/SETUP.zh-CN.md`](docs/SETUP.zh-CN.md)。

```powershell
# 1. 一键 bootstrap:检测工具链 + npm install + seed _local/config.toml
.\bootstrap.ps1

# 2. 编辑 _local/config.toml,填入 [llm] api_key(见下方"配置"章节)。

# 3. 在已加载 MSVC 环境的 PowerShell 中启动
# 最省事的方式:从 "Developer PowerShell for VS 2022" 启动,然后:
.\src-ui\node_modules\.bin\tauri.cmd dev
```

如果用普通 PowerShell 启动,MSVC 的 `LIB` 没设置,链接时会撞到
`could not open 'MSVCRT.lib'`。要么用 Developer PowerShell,要么用一个
`.bat` 包一层调用 `vcvarsall.bat x64` —— 例子见
[`docs/SETUP.zh-CN.md`](docs/SETUP.zh-CN.md#windows--从零开始)。

第一次编译要 5-15 分钟(几百个 crate)。后续增量编译几秒。

不想用脚本?`bootstrap.ps1` 做的事(`cd src-ui && npm install`、把
`_local/config.toml.example` 复制成 `_local/config.toml`)在
[`docs/SETUP.zh-CN.md`](docs/SETUP.zh-CN.md) 里有完整手动步骤。

---

## 快速开始(macOS)

前置:Node 18+、Rust 1.95+、Xcode Command Line Tools。

```bash
xcode-select --install                # 一次性,已装就跳过

./bootstrap.sh                        # 检测工具链 + npm install + seed config

# 编辑 _local/config.toml,填入 [llm] api_key(见下方"配置"章节)。

./src-ui/node_modules/.bin/tauri dev
```

macOS 12.3+ 必需(在
[`tauri.conf.json`](src-tauri/tauri.conf.json) 里写死了)。第一次启动会
弹麦克风 + 屏幕录制权限申请。

---

## 配置

**debug 构建**中,配置文件位于 `_local/config.toml`(优先级高于 OS 路径,
便于在源码目录里管理凭据)。**release 构建**只读 OS 路径:

| 系统    | 路径                                                         |
| ------- | ------------------------------------------------------------ |
| Windows | `%APPDATA%\anti_interview\config.toml`                       |
| macOS   | `~/Library/Application Support/anti_interview/config.toml`   |
| Linux   | `~/.config/anti_interview/config.toml`                       |

### 示例 — Azure OpenAI Responses(gpt-5.x 部署)

```toml
[app]
language = "Auto"            # "Auto" | "zh-CN" | "en-US"
programming_language = "Python"
max_history_rounds = 5       # 语音历史滑动窗口大小

[overlay]
opacity = 0.95
position = "top-right"

[llm]
provider = "azure_responses"
api_key = "<your-azure-key>"
model = "gpt-5.3-codex"      # Azure 上的 deployment 名
base_url = "https://<resource-name>.openai.azure.com"
api_version = "2025-04-01-preview"

[asr]
provider = "volcano_ark"
access_key = ""              # 留空则禁用语音解题
app_key = ""
language = "zh-CN"
```

### LLM provider 字段矩阵

| `provider`         | 必填字段                                              | 备注                                                  |
| ------------------ | ----------------------------------------------------- | ----------------------------------------------------- |
| `openai`           | `api_key`、`model`                                    | `base_url` 默认 `https://api.openai.com/v1`。         |
| `azure_openai`     | `api_key`、`model`、`base_url`、`api_version`         | Chat-completions endpoint(`gpt-4o` 等)。            |
| `azure_responses`  | `api_key`、`model`、`base_url`、`api_version`         | `gpt-5.x` 必选 —— 这些部署只暴露 `/responses`。       |
| `anthropic`        | `api_key`、`model`                                    | `base_url` 默认 `https://api.anthropic.com`。         |
| `openrouter`       | `api_key`、`model`                                    | 聚合 200+ 模型。                                      |
| `custom`           | `api_key`、`model`、`base_url`、`extra_headers`       | 任何 OpenAI 兼容服务。                                |

**Azure Responses 专门说明**:Azure 门户的部署页 **Target URI** 长这样:
`https://<name>.openai.azure.com/openai/responses?api-version=...`。把
`https://<name>.openai.azure.com`(不带路径)填进 `base_url`,
`api-version` 的值填进 `api_version`。provider 会在请求时自动拼出完整
URL。

### ASR(语音)—— 可选

语音解题用的是火山豆包 SAUC bigmodel WebSocket ASR。`access_key` +
`app_key` 留空的话,按 `Ctrl+A` 会立刻报 `no_asr_key`,但截图解题不受
影响。凭据在
[火山引擎控制台](https://console.volcengine.com/) 申请。

---

## 快捷键

Windows 用 `Ctrl`,macOS 用 `Option`(Alt)。

| 组合(Win / Mac)         | 动作                                    |
| ------------------------ | --------------------------------------- |
| `Ctrl+H` / `Opt+H`       | 截屏                                    |
| `Ctrl+Enter` / `Opt+Enter` | 解题(用截图 + 转录文本)              |
| `Ctrl+A` / `Opt+A`       | 切换语音录制                            |
| `Ctrl+R` / `Opt+R`       | 取消进行中 + 清空状态                   |
| `Ctrl+M` / `Opt+M`       | 隐藏 / 显示悬浮窗                       |
| `Ctrl+Q` / `Opt+Q`       | 退出                                    |
| `Ctrl+T` / `Opt+T`       | 切换 deep-thinking 提示                 |
| `Ctrl+5` / `Opt+5`       | 切换主题(深色 / 浅色)                 |
| `Ctrl+D` / `Opt+D`       | 删除最近一段 final 转录                 |
| `Ctrl+Shift+P` / `Opt+Shift+P` | 保存最近一次截图到磁盘(调试用)     |
| `Ctrl+[` `Ctrl+]`        | 透明度 - / +                            |
| `Ctrl+8` `Ctrl+9`        | 字号缩小 / 放大                         |
| `Ctrl+方向键`            | 移动悬浮窗(每次 30px)                 |
| `Alt+↑/↓` / `Cmd+↑/↓`    | 滚动答案面板                            |

权威定义:[`src-ui/src/lib/shortcuts.ts`](src-ui/src/lib/shortcuts.ts)。

---

## 调试截图质量

如果大模型解析出的题目跟屏幕上看到的对不上,最常见的原因是发给 LLM 的截图本身模糊、被裁剪、或者拍到了悬浮窗自己。

查看 LLM 实际收到的截图:

1. 按 `Ctrl+H`(Windows)/ `Opt+H`(macOS)截屏。
2. 按 `Ctrl+Shift+P`(Windows)/ `Opt+Shift+P`(macOS)把缓存的截图落到磁盘。
3. 到下面这个目录查看:
   - **Windows**: `%USERPROFILE%\Desktop\screenshot\screenshot_<unix_ts>.jpg`
   - **macOS**: `~/Desktop/screenshot/screenshot_<unix_ts>.jpg`

保存成功后悬浮窗会弹出 toast 显示完整路径。若没弹出,说明没有缓存的截图——先截一张。注意 `Ctrl+R` 会清空缓存,要先保存再清。

源码:[`save_screenshot`](src-tauri/src/commands.rs) 在 `src-tauri/src/commands.rs`。截图分辨率 / JPEG 质量的调节点在 [`src-tauri/src/capture.rs`](src-tauri/src/capture.rs)。

---

## 测试

项目用 5 层测试金字塔,完整矩阵在
[`E2E_COVERAGE_MATRIX.yaml`](E2E_COVERAGE_MATRIX.yaml):

| 层级 | 内容                       | 执行命令                                                    |
| ---- | -------------------------- | ----------------------------------------------------------- |
| T0   | Unit / 契约测试(Rust)    | `cargo test -p anti-interview`                              |
| T1   | mock 前端集成              | `cd src-ui && npx playwright test`                          |
| T2   | 桌面真二进制 E2E           | `cd src-ui && npx playwright test --project=desktop-runtime` |
| T3   | 真 provider 烟测           | 手动,需要真 Azure / 豆包凭据                                |
| T4   | 手工 / 探索性              | 在覆盖矩阵里登记替代方案                                     |

---

## 构建发布版

```powershell
# Windows -> NSIS 安装包,输出在 src-tauri/target/release/bundle/nsis/
cd src-ui && npm install && cd ..
.\src-ui\node_modules\.bin\tauri.cmd build

# macOS -> .app + .dmg,输出在 src-tauri/target/release/bundle/
./src-ui/node_modules/.bin/tauri build
```

打包配置(NSIS / DMG、图标路径、entitlements)在
[`src-tauri/tauri.conf.json`](src-tauri/tauri.conf.json)。

---

## 已知限制

- **语音 ASR 暂时只有豆包**。`src-tauri/src/audio/` 里的 provider 接缝可以
  接更多源,但目前只接了火山豆包 SAUC。

---

## License

MIT —— 见 [`LICENSE`](LICENSE)。
