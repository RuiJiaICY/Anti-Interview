[English](SETUP.md) | **简体中文**

---

# 环境搭建指南

详细的环境配置、问题排查、从零开始的安装流程。如果想看高层介绍,看
[主 README](../README.zh-CN.md)。

---

## 系统要求

| 系统    | 最低版本                       | 备注                                        |
| ------- | ------------------------------ | ------------------------------------------- |
| Windows | Windows 10 1809+ / Windows 11  | `WDA_EXCLUDEFROMCAPTURE` 需要这个版本。     |
| macOS   | 12.3+                          | 在 [`tauri.conf.json`](../src-tauri/tauri.conf.json) 的 `minimumSystemVersion` 里写死。 |
| Linux   | 未测试                         | 能编出来,但隐身相关功能无效。              |

磁盘:debug 全量构建后 `target/` 约 3 GB。release 再加 ~500 MB。

---

## 工具链

| 工具       | 版本     | 用途                                                 |
| ---------- | -------- | ---------------------------------------------------- |
| Node.js    | 18+(推荐 LTS,实测 v22) | Vite dev server + Tauri CLI。                  |
| Rust       | 1.95.0(在 [`rust-toolchain.toml`](../rust-toolchain.toml) 里锁定) | 进入仓库时 rustup 自动切换到这个版本。 |
| MSVC(Win)| VS 2022 装 `Microsoft.VisualStudio.Workload.VCTools` | 链接器 + Windows SDK lib。                  |
| Xcode CLT(Mac)| 最新     | clang + screen-capture / NSPanel 相关 framework。 |

检查现状:

```powershell
node --version
npm --version
rustc --version
cargo --version
# Windows:验证 MSVC 已装
& "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe" `
    -latest -products * `
    -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
    -property installationPath
```

---

## Windows — 从零开始

### 1. Visual Studio 2022 + C++ 工作负载

如果上面 `vswhere` 返回空,装一个。完整 IDE 或独立 Build Tools 都行:

```powershell
# 完整 IDE(Community 免费)
winget install Microsoft.VisualStudio.2022.Community --override `
  "--quiet --wait --add Microsoft.VisualStudio.Workload.NativeDesktop --includeRecommended"

# 或者只装 Build Tools(更小,无 IDE)
winget install Microsoft.VisualStudio.2022.BuildTools --override `
  "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

下载几个 GB,跑 10-30 分钟。

### 2. Rust

```powershell
winget install --id Rustlang.Rustup -e
```

Rustup 会自动装 stable toolchain(当前 1.95.0)。重启终端让
`%USERPROFILE%\.cargo\bin` 进入 `PATH`,然后验证:

```powershell
rustc --version
cargo --version
```

第一次 `cd` 到本仓库时,rustup 会读
[`rust-toolchain.toml`](../rust-toolchain.toml) 并下载锁定的版本
(1.95.0,如果本地还没有)。

### 3. Node.js

```powershell
winget install OpenJS.NodeJS.LTS
```

### 4. 克隆 + 装 JS 依赖

```powershell
git clone <repo-url> AntiInterview
cd AntiInterview\src-ui
npm install
cd ..
```

### 5. 写配置

```powershell
mkdir _local
notepad _local\config.toml
```

粘一段配置 —— 完整 provider 示例见
[主 README 的"配置"章节](../README.zh-CN.md#配置)。

### 6. 启动

普通 PowerShell 直接跑会在链接阶段报
`could not open 'MSVCRT.lib'`,因为 MSVC 环境变量没设置。三种解法,按
方便程度排:

**方案 A —— 用 Developer PowerShell for VS 2022**。从开始菜单打开。然后:

```powershell
cd D:\path\to\AntiInterview
.\src-ui\node_modules\.bin\tauri.cmd dev
```

**方案 B —— 包一个 batch 启动器(推荐反复开发用)**。

保存为 `_local\run-dev.bat`:

```bat
@echo off
call "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Auxiliary\Build\vcvarsall.bat" x64
if errorlevel 1 exit /b 1
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
cd /d %~dp0\..
src-ui\node_modules\.bin\tauri.cmd dev
```

把 `Enterprise` 改成你装的版本(`Community` / `Professional` /
`BuildTools`)。然后:

```powershell
& "D:\path\to\AntiInterview\_local\run-dev.bat"
```

**方案 C —— 手动在 PowerShell profile 里设 `LIB` / `INCLUDE`**。
MSVC 升级后容易失效;除非你清楚自己在做什么,否则跳过。

第一次 `cargo build` 编 400+ crate,现代机器 5-15 分钟。后续增量。

---

## macOS — 从零开始

### 1. Xcode Command Line Tools

```bash
xcode-select --install
```

弹一个 GUI 引导,~1 GB。

### 2. Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustc --version
```

### 3. Node.js

```bash
# 通过 Homebrew
brew install node

# 或者 nvm
curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.1/install.sh | bash
nvm install --lts
```

### 4. 克隆 + 装依赖 + 写配置

```bash
git clone <repo-url> AntiInterview
cd AntiInterview/src-ui && npm install && cd ..
mkdir _local
$EDITOR _local/config.toml
```

### 5. 启动

```bash
./src-ui/node_modules/.bin/tauri dev
```

第一次启动 macOS 会弹 **麦克风** 和 **屏幕录制** 权限请求 —— 这两个是
语音和截屏链路必需的。在"系统设置 → 隐私与安全性"里授权后,退出应用
重启,让它重新读取 TCC 权限。

---

## 配置文件位置

debug 构建(`tauri dev`)**优先**读 `<repo>/_local/config.toml`,缺失时
回退到 OS 路径。release 构建只读 OS 路径。

| 系统    | 路径                                                         |
| ------- | ------------------------------------------------------------ |
| Windows | `%APPDATA%\anti_interview\config.toml`                       |
| macOS   | `~/Library/Application Support/anti_interview/config.toml`   |
| Linux   | `~/.config/anti_interview/config.toml`                       |

`_local/` 覆盖是推荐的开发工作流 —— 凭据随源码目录在不同机器之间走,
但不会推上远程(gitignored)。

schema 在 [`src-tauri/src/config.rs`](../src-tauri/src/config.rs),provider
矩阵在主 README。

---

## 构建发布版

```bash
# Windows -> .exe 安装包
.\src-ui\node_modules\.bin\tauri.cmd build
# 输出:src-tauri\target\release\bundle\nsis\AntiInterview_<version>_x64-setup.exe

# macOS -> .app 和 .dmg
./src-ui/node_modules/.bin/tauri build
# 输出:src-tauri/target/release/bundle/macos/ 和 .../dmg/
```

默认 **没有配置代码签名**。Windows 用 `signtool` 给 NSIS 输出签名。
macOS 在 `tauri.conf.json` 里填 `bundle.macOS.signingIdentity`,并通过
[`tauri-action`](https://github.com/tauri-apps/tauri-action) 的环境变量
提供 notarization 凭据。

---

## 故障排查

### `rust-lld: error: could not open 'MSVCRT.lib'` / `legacy_stdio_definitions.lib` / `OLDNAMES.lib`

MSVC 环境没加载。用 Developer PowerShell,或上面 [方案 B](#6-启动)
的 batch 包装器。

### `Couldn't recognize the current folder as a Tauri project`

你跑 `tauri dev` 的目录下找不到 `tauri.conf.json`。从仓库根目录跑
(CLI 会向下搜索子目录)。`src-tauri/` 也行;`src-ui/` **不行**,因为它
和 `src-tauri/` 是兄弟目录,不是祖先。

### `npm error could not determine executable to run`

你在 `src-ui/` 之外跑了 `npx tauri`,而当前目录没装 `tauri` 包。要么
`cd src-ui`,要么从仓库根直接调本地二进制:
`.\src-ui\node_modules\.bin\tauri.cmd dev`。

### `cargo: command not found` / `'cargo' is not recognized`

Rustup 在用户 `PATH` 里写了 `%USERPROFILE%\.cargo\bin`,但你当前 shell
是在那之前打开的,没刷到。关掉终端重开;或者 PowerShell 里临时:
`$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"`。

### 前端 toast:`no_api_key`

`_local/config.toml`(或 OS 配置)里 `[llm].api_key` 是空的。填上后重启
dev server —— `set_config` 当前不会刷新内存里的 provider 实例,所以编辑
文件后需要新进程才能生效。

### 前端 toast:`no_asr_key`

按了 `Ctrl+A` 但 `[asr].access_key` 或 `[asr].app_key` 是空的。要么
配置豆包凭据,要么直接走截屏链路(`Ctrl+H` → `Ctrl+Enter`)。

### Azure 报 `model error` 404

你用 `provider = "azure_openai"` 在打 `gpt-5.x`。那些部署只暴露
`/openai/responses` —— 改成 `provider = "azure_responses"`。

### 快捷键无反应

在悬浮窗里打开 DevTools(右键 → Inspect),查 console 里
`[shortcuts]` 开头的日志。最常见原因是其他应用抢占了相同的组合键
(比如另一个 `Ctrl+H`)。启动时会打印一份注册报告,失败的项列出来 ——
源码在 [`src-ui/src/lib/shortcuts.ts`](../src-ui/src/lib/shortcuts.ts)。

### macOS 的麦克风 / 录屏权限弹窗一直不出

macOS 每个签名 bundle ID 只会在首次访问时弹一次。未签名的 dev 构建
(`tauri dev`)可能不会触发弹窗 —— 去"系统设置 → 隐私与安全性",在
**麦克风**和**屏幕录制**里手动加上
`src-tauri/target/debug/anti-interview`。

---

## 跑测试套件

矩阵见 [主 README 的"测试"章节](../README.zh-CN.md#测试)。按命令 / 按
flow / 按平台的详细覆盖在
[`E2E_COVERAGE_MATRIX.yaml`](../E2E_COVERAGE_MATRIX.yaml)。

```powershell
# T0 — Rust unit + 契约
cd src-tauri && cargo test

# T1 — mocked Playwright(不起真二进制)
cd src-ui && npx playwright test --project=mocked-web

# T2 — 真二进制 + 真 IPC + mock LLM / ASR
cd src-ui && npx playwright test --project=desktop-runtime
```

T2 spec 通过 [`tests/runtime/`](../src-ui/tests/runtime/) 为每个场景拉起
一个新 Tauri 进程 —— 需要 `e2e-harness` cargo feature,harness 会自动
打开。
