param(
    [switch]$Desktop,
    [switch]$AutoStart
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ExePath = Join-Path $RepoRoot 'study-check.exe'
$IcoPath = Join-Path (Join-Path $RepoRoot 'assets') 'app.ico'

if (-not (Test-Path $ExePath)) {
    throw "未找到 $ExePath，请先执行 cargo build --release 并复制 study-check.exe 到项目根目录。"
}

$Shell = New-Object -ComObject WScript.Shell
$AppName = '知识点复习清单'

function New-AppShortcut([string]$LinkPath) {
    $Parent = Split-Path -Parent $LinkPath
    if (-not (Test-Path $Parent)) {
        New-Item -ItemType Directory -Path $Parent -Force | Out-Null
    }
    $Sc = $Shell.CreateShortcut($LinkPath)
    $Sc.TargetPath = $ExePath
    $Sc.WorkingDirectory = $RepoRoot
    $Sc.Description = '本地知识点复习清单桌面应用'
    if (Test-Path $IcoPath) {
        $Sc.IconLocation = "$IcoPath,0"
    } else {
        $Sc.IconLocation = "$ExePath,0"
    }
    $Sc.Save()
    Write-Output "[OK] 已创建启动项: $LinkPath"
}

# 1. Windows 开始菜单程序启动项（可在开始菜单搜索或固定到任务栏）
$StartMenuLink = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$AppName.lnk"
New-AppShortcut $StartMenuLink

# 2. 可选：桌面快捷方式
if ($Desktop) {
    $DesktopLink = Join-Path ([Environment]::GetFolderPath('Desktop')) "$AppName.lnk"
    New-AppShortcut $DesktopLink
}

# 3. 可选：开机自启启动项
if ($AutoStart) {
    $StartupLink = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Startup\$AppName.lnk"
    New-AppShortcut $StartupLink
}
