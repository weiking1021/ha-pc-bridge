# ha-pc-bridge

[English](README.md) | **繁體中文**

一個跨平台桌面端程式與 [Home Assistant](https://www.home-assistant.io/) 自訂整合，透過區域網路 WebSocket 雙向橋接電腦與 Home Assistant——無需手動填寫網址，支援 mDNS 自動探索與加密 4 位數 PIN 碼配對。

## 功能特色

- **免設定區網探索與加密配對**
  - 透過 mDNS（`_pc-bridge._tcp.local.` 與 `_home-assistant._tcp.local.`）雙向探索，Home Assistant 可自動發現電腦，電腦端也會自動解析已配對 HA 主機的最新區網位址。
  - 配對流程採用臨時 4 位數 PIN 碼搭配 **X25519** 金鑰交換、**HKDF-SHA256** 金鑰衍生、**HMAC-SHA256** 驗證與 **AES-256-GCM** 加密傳遞憑證。
- **模組化功能**（可在桌面端自由開關並個別調整設定）：
  - **桌面通知接收器（`notify`）**：將 Home Assistant 推播顯示為系統原生通知（支援 `notify.send_message` 純文字與 `notify.<裝置名>` 夾帶 `data.image` 圖片）。
  - **媒體播放器（`media_player`）**：從 Home Assistant 控制電腦媒體播放、切換曲目、讀取播放資訊與調整主音量。
  - **使用狀態偵測（`idle`）**：回報電腦目前正在操作中或已閒置，並可自訂閒置門檻與回報間隔。
  - **螢幕鎖定（`screen_lock`）**：回報目前螢幕鎖定狀態，並提供遠端鎖定螢幕按鈕。
  - **電池電量（`battery`）**：回報筆電剩餘電量百分比與充電狀態。
  - **電源控制（`power`）**：提供睡眠、重新啟動與關機按鈕（預設停用，避免誤觸）。
- **系統匣與多語系**
  - 常駐於系統匣並支援開機自動啟動，介面與系統匣選單支援自動偵測作業系統語系（內建繁體中文與英文）。

## 安裝方式

### 1. 安裝 Home Assistant 整合

**方式 A：透過 HACS（推薦）**

1. 在 Home Assistant 中開啟 **HACS** → 右上角 **⋮** 選單 → **自訂儲存庫（Custom repositories）**。
2. 貼上 `https://github.com/weiking1021/ha-pc-bridge`，類別選擇 **Integration（整合）**。
3. 搜尋 **PC Bridge** 並安裝，完成後重新啟動 Home Assistant。

**方式 B：手動安裝**

1. 前往 [Releases](https://github.com/weiking1021/ha-pc-bridge/releases) 下載 `pc_bridge_ha_component.zip`，將壓縮檔內容解壓縮至 Home Assistant 的 `config/custom_components/pc_bridge/` 目錄（或直接複製本專案的 `custom_components/pc_bridge`）。
2. 重新啟動 Home Assistant。

### 2. 安裝電腦端程式

前往 [Releases](https://github.com/weiking1021/ha-pc-bridge/releases) 下載對應平台的安裝檔：

| 平台 | 檔案類型 |
|---|---|
| Windows (x86_64) | NSIS 安裝程式（`*-setup.exe`）或可攜版壓縮檔（`ha-pc-bridge_*_x64_portable.zip`） |
| Linux (x86_64) | `.deb` 安裝包（`ha-pc-bridge_*_amd64.deb`，使用 `sudo apt install ./ha-pc-bridge_*.deb` 安裝）或獨立執行檔 `ha-pc-bridge` |

## 配對步驟

1. 在電腦上開啟 **HA PC Bridge**，切換到「**配對**」頁面以顯示臨時 4 位數 PIN 碼。
2. 在 Home Assistant 中前往「**設定 → 裝置與服務**」。若已透過 mDNS 自動發現，直接點擊 **PC Bridge** 上的「**設定**」；或點擊「**新增整合**」並搜尋 **PC Bridge**。
3. 輸入電腦端顯示的 4 位數 PIN 碼。驗證通過後，電腦端會立即建立 WebSocket 連線並註冊已啟用的實體。

## 從原始碼建置與打包

### 使用 Docker BuildKit（推薦）

專案根目錄附帶 [Dockerfile](Dockerfile)，可重現各平台建置產物：

```bash
# Linux / macOS
./package.sh all        # 打包 Linux、Windows 與 HA 整合 zip 至 out/
./package.sh linux      # 僅建置 Linux 執行檔與 .deb
./package.sh windows    # 交叉編譯 Windows NSIS 安裝檔與可攜版 zip (cargo-xwin)
./package.sh ha         # 打包 Home Assistant 整合 zip
./package.sh check      # 在容器內執行 cargo clippy 與 cargo test
```

Windows PowerShell：

```powershell
.\package.ps1 -Target all
```

### 本地開發執行（`client/`）

環境需求：[Rust](https://rustup.rs/)（stable）、Node.js 22+ 與 [Tauri 2 系統相依套件](https://tauri.app/start/prerequisites/)（Windows 需 MSVC 建置工具與 WebView2；Debian/Ubuntu 需 `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`libasound2-dev`、`libdbus-1-dev` 等）。

```bash
cd client
npm ci
npm run tauri dev
```

## 通訊協定

mDNS 欄位、X25519 / AES-256-GCM 配對握手流程與 WebSocket 訊息格式請參閱 [PROTOCOL.md](PROTOCOL.md)。

## 授權條款

[MIT](client/package.json)
