# Quick Launcher

Quick Launcher 是一个面向 Windows 桌面的快速启动器，用来集中管理常用程序、快捷方式和文件夹。它提供分类、搜索、图标提取、托盘常驻和全局热键，适合替代桌面上堆满的快捷方式。

## 截图

主窗口：

![Quick Launcher 主窗口](docs/main-window.png)

设置页面：

![Quick Launcher 设置页面](docs/settings-window.png)

## 功能介绍

- 添加和管理程序、快捷方式、系统文件夹启动项
- 新建 Markdown 备忘录，支持应用内编辑和 GFM 预览
- 新建、重命名和浏览应用管理的真实文件夹，支持嵌套层级与面包屑导航
- 可将启动项或备忘录拖入应用文件夹；程序会生成 `.lnk`，原目标不会被移动
- 添加外部 `.lnk` 时会复制快捷方式到应用管理目录，保留原始快捷方式不变
- 支持从应用内编辑、替换和删除已管理的启动项，并将受管理文件移入回收站
- 分类侧栏与应用网格视图，支持拖拽排序和备忘录默认分类
- 支持名称搜索、英文缩写搜索和中文拼音首字母搜索
- 自动提取程序或快捷方式图标，也支持手动选择图片、exe、lnk 作为图标来源
- 支持单击或双击启动模式
- 支持为启动项配置按间隔或按星期/时间的定时启动
- 可从启动项菜单直接打开所在目录的资源管理器或终端
- 支持将外部 PNG、JPG、JPEG、ICO 图标复制到应用目录并随数据保存
- 全局热键唤起窗口，默认 `Alt+R`
- 托盘常驻，关闭窗口时可隐藏到托盘
- 支持运行启动项后自动关闭主窗口
- 支持主窗口失去焦点后自动关闭
- 安装版使用当前用户的数据目录；便携版支持 exe 同目录存储，JSON 与备忘录采用原子保存和备份
- 支持开机自启动配置
- 记忆主窗口尺寸
- 右上角叶子按钮可同时开启 Windows 节能模式和“节能”电源计划，亮绿表示已开启；再次点击或退出程序时恢复原设置，默认关闭
- 叶子开启时，尝试将所有高于 60 Hz 且支持当前分辨率下 60 Hz 的屏幕临时降至 60 Hz；关闭、自动恢复或退出时还原刷新率，切换可能短暂闪屏。复制显示、虚拟显示和无法确认兼容的屏幕会跳过，叶子提示显示调整数量与失败原因
- 系统节能不可用时自动改用“节能”电源计划，叶子提示当前模式；电源计划也不可用或切换失败时停止自动尝试，重启应用后重新检测
- 可设置鼠标和键盘空闲一段时间后自动开启节能模式，检测到输入活动后恢复原设置；默认关闭，检测间隔为 5 秒
- 自动节能开启和恢复时同步叶子图标；手动开启的节能不随输入活动关闭，重启启动器时不会重新开启手动节能，已有恢复记录会用于尝试恢复原设置
- 支持按打开次数自动排序启动项
- 支持检查 Gitee Release，并打开发行页下载更新
- 原生启动失败时提供明确的目标路径和错误信息

## 技术栈

- Tauri v2：桌面应用容器、系统托盘、窗口管理和原生命令
- Rust：本地文件读写、快捷方式解析、图标提取、启动项执行、注册表自启动
- React 18：前端界面
- TypeScript：类型约束
- Vite：前端构建
- dnd-kit：拖拽排序
- lucide-react：界面图标
- Windows API：快捷方式解析、文件图标读取和开机启动注册

## 本地开发

安装依赖：

```powershell
npm.cmd install
```

启动 Tauri 开发模式：

```powershell
npm.cmd run tauri:dev
```

只调试前端：

```powershell
npm.cmd run dev
```

构建前端：

```powershell
npm.cmd run build
```

## 打包

开发环境需要 Windows x64、Node.js 24、Rust 1.88 或更高版本、Visual Studio C++ Build Tools 和 WebView2。Tauri 打包需要安装 Rust 工具链：

```powershell
winget install Rustlang.Rustup
```

重新打开终端后确认：

```powershell
rustc --version
cargo --version
```

生成 Windows 安装包：

```powershell
npm.cmd run tauri:build
```

当前版本：`1.26.7`

构建产物位于：

```text
src-tauri/target/release/quick-launcher.exe
src-tauri/target/release/bundle/
```

## 项目结构

```text
src/                  React 前端代码
src-tauri/            Tauri 与 Rust 原生能力
src-tauri/icons/      应用图标资源
public/app-icon.png   前端使用的应用图标
```

## 数据说明

安装版默认使用 `%APPDATA%/local.quick-launcher/`，点击主窗口的数据目录按钮可打开实际位置。已有可写的 exe 同目录数据会继续使用；新便携版请在 exe 同目录创建一个名为 `launcher-portable` 的空文件。安装目录不可写的旧数据会复制到用户数据目录，原目录保留。

数据目录包含：

```text
launcher-data.json
icons/
launcher-workspace/
```

JSON 保存时保留上一版 `.bak`；损坏原文件会在下一次成功保存时另存为 `.corrupt-*`。读取失败会阻止编辑，避免空数据覆盖。迁移便携目录时请移动整个数据目录；内部资源使用相对路径，外部程序路径仍需有效。目录只读时界面会阻止修改。

这些运行时路径已加入 `.gitignore`，不会提交到仓库。`launcher-workspace/` 存放由应用创建的 Markdown 文件和快捷方式；删除受管理内容时会移入 Windows 回收站。


## 定时启动与更新

定时启动由 Rust 后台执行，隐藏到托盘时仍工作；应用退出后不会执行，也不会唤醒关机或休眠的电脑。每天任务最多补跑过去 24 小时内的一次遗漏，间隔任务将遗漏的多次合并成一次。执行前先记录到期状态，同一到期事件即使重启也不会重复重试；启动失败在界面提示并等待下一次正常到期。时钟回拨时保留执行记录；夏令时不存在的时间跳过，重复时段选择第一次。不要手动删除 `launcher-scheduler.json`，否则会重置调度状态。

当前发行物没有配置可信更新签名，更新按钮会打开发行页，由用户下载安装包或便携版。更新前从托盘退出启动器，并备份数据目录；程序不会下载并直接执行未经验证的 exe。

## Windows 支持范围

当前构建和自动化检查针对 Windows x64。窗口按逻辑尺寸保存，启动和移动到较小显示器时限制到工作区；仍需在目标设备验证 100%–200% DPI、多屏、Win10/Win11 和企业策略环境。ARM64 与 32 位没有发布验证。

系统节能开关依赖 Windows 的未公开接口；Win10、无电池设备或其他不支持的环境会尝试仅使用系统已有的“节能”电源计划。如果系统节能实际开启失败，会先尝试撤销该项修改，再保留节能电源计划；恢复失败时保留恢复记录并报告错误。电源计划也不可用或切换失败时，叶子按钮显示原因并停止本次运行中的自动尝试，重启应用后重新检测。恢复时只处理仍符合本应用状态的设置，保留外部修改；恢复记录保存在数据目录，异常终止后下次启动尝试恢复。系统重启、企业策略和 OEM 电源模型仍需实机验收，不能保证所有 Windows 设备都支持。

刷新率切换不写入永久显示配置，恢复记录单独存放在 `launcher-display-recovery.json`。只恢复设备身份和当前模式仍匹配本应用修改的屏幕，保留用户后续修改；屏幕断开时保留记录，关闭节能后重连会重试恢复。同次系统启动中异常退出后再次运行会尝试恢复；电脑重启后丢弃旧显示恢复记录，避免应用过期配置。单块屏幕不支持或切换失败不影响其他节能功能，显示恢复失败时会提示并保留记录。

工作区删除通过 Windows 原生回收站接口处理；网络共享和非固定磁盘会拒绝自动删除，请在资源管理器中处理。新文件创建后若进程立即异常终止，文件可能已写入而尚未加入列表，可从数据目录恢复；文件夹改名和移动使用恢复记录修复已有项目路径。

## 质量检查

```powershell
npm.cmd test
npm.cmd run build
npm.cmd run format:check
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
npm.cmd audit
cargo audit --file src-tauri/Cargo.lock
```

Windows CI 会执行上述核心检查及安装包构建。电源集成测试默认跳过，避免测试过程改变开发机的实际电源设置。
