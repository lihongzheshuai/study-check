# 知识点复习清单 (`study-check`)

独立单文件本地 Rust 桌面应用（`tao` + `wry` WebView2 + `axum` + `rusqlite`），保留原有 SQLite 数据库，开箱即用，用于按学科 / 单元 / 课文逐项勾选掌握进度并随时维护编辑清单。

## 核心特点

- **纯本地原生桌面窗口**：双击 `study-check.exe` 直接打开独立桌面窗口（无命令行黑框、无浏览器地址栏、无登录口令、零外部 CDN/统计请求）。
- **独立 Logo 与启动项**：内置多分辨率图标资源（任务栏、窗口标题栏、Alt+Tab 与开始菜单一致），可通过脚本一键创建 Windows 开始菜单 / 桌面 / 开机自启快捷方式。
- **保留现有 SQLite 数据库**：默认自动读取程序同级的 `data/study_check.db`（WAL 模式），兼容原有 8 学科预置清单与历史进度；若数据库不存在则自动使用内置种子初始化。
- **简洁可维护的勾选清单**：已按 2024 秋新课标整理 8 学科各章节/课（共 125 个章节/课、228 条精简检查项），支持学科切换、全部/未完成/已完成筛选、搜索、逐项勾选、本课全选、单元/课文/知识点增删改（新增课文支持一键初始化「字词 / 文学常识 / 背诵」等常用项），以及 Markdown 大纲批量导入/导出（保存时保留已有勾选状态）。
- **支持导出与直接打印**：支持导出为带勾选状态的 Markdown (`.md`)、离线 A4 打印版网页 (`.html`)、Excel 表格 (`.csv`)，导出后自动定位到文件；支持点击「直接打印 / 打印本学科」一键调起系统打印预览（自动展开折叠课文、适配 A4 排版）。

## 快速运行

直接双击项目根目录的 `study-check.exe`，或在 Windows 开始菜单搜索 **「知识点复习清单」** 启动。

可选命令行参数：
- `--db D:\path\to\study_check.db`：指定自定义 SQLite 数据库路径
- `--headless --port 8690`：无头本地服务模式（默认自动打开浏览器，可加 `--no-open` 关闭）

## 构建与安装启动项

```powershell
cargo test
cargo build --release
Copy-Item target\release\study-check.exe .\study-check.exe -Force
```

创建 Windows 开始菜单启动项（按需附加 `-Desktop` 创建桌面快捷方式，`-AutoStart` 加入开机自启）：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install-shortcut.ps1
```
