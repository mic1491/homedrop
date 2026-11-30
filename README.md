# HomeDrop

版本 0.2.0・開發者 matt

區網檔案分享，像 HFS 一樣簡單，但更現代：iOS 風格介面、手機友善、Finder / 檔案總管可直接掛載。

- **單一執行檔**，約 3 MB；閒置記憶體約 **4 MB**（10 個 1 GB 同時下載時尖峰約 14 MB）
- **拖拉上傳**：檔案、整個資料夾、貼上截圖；3 路並行、保留原始修改時間
- **斷點續傳**：每 8 MB 一段，Wi-Fi 斷線或伺服器重開都會自動重試並從中斷處接續（重新整理頁面再傳同一個檔案也會接續）
- **不會睡著**：有檔案在傳時，伺服器電腦不會進入睡眠，傳完 1 分鐘後恢復
- **斷線提示**：連不上時顯示橫幅，恢復後自動重新整理
- **聰明壓縮**：只壓縮壓得動的檔案（文字、程式碼、CSV、log、BMP/WAV…），照片影片照原樣傳不浪費電
  - 上傳：瀏覽器內建 gzip 逐段壓縮（實測 22 MB 的 log 只傳 0.15 MB）
  - 下載：文字類回應自動 Brotli/gzip；影片的分段（Range）請求不壓，拖時間軸不受影響
- **小檔案批次上傳**：256 KB 以下的檔案每 100 個合成一次請求（實測 152 個檔案只用 7 個請求）；斷線重送不會產生重複檔
- **資料夾打包 ZIP 下載**：整個資料夾或多選項目，邊讀邊送；照片影片不重壓、文字類 deflate；超過 4 GB 自動 Zip64；Finder、Windows、unzip 都能解
- **Finder / 檔案總管直連**：內建 WebDAV，連上後像隨身碟一樣使用
- **手機**：掃 QR Code 就開；iPhone 可「加入主畫面」變成 App；影片可拖時間軸（HTTP Range）
- **AirDrop**：在伺服器那台 Mac 上，每個檔案都能「用 AirDrop 傳送」；手機端下載後用系統分享 → AirDrop
- **Wi-Fi 好懂**：連線頁顯示 Wi-Fi 名稱、網址、QR Code；Bonjour 廣播 `http://名稱.local:8090`
- **帳號**：管理員 / 可編輯 / 唯讀 + 訪客（可個別設定每個分享訪客看不看得到、訪客能否上傳）
- **開機啟動**：macOS LaunchAgent（當機自動重啟）、Windows 登錄「執行」
- **macOS / Windows / Linux**

## 使用

1. 開啟 HomeDrop（macOS：`HomeDrop.app`；Windows：`HomeDrop.exe`）
2. 瀏覽器自動開啟控制頁。在**這台電腦上**開啟時免登入、自動是管理員
3. 「設定」→ 新增分享資料夾、建立家人帳號、決定要不要開訪客
4. 「連線」→ 手機掃 QR Code；或照著指示用 Finder / 檔案總管連線

第一次啟動會自動建立並分享 `~/HomeDrop` 資料夾。再次點開 App 只會打開控制頁，不會重複執行。

### Finder（Mac）

<kbd>⌘</kbd><kbd>K</kbd> → `http://電腦IP:8090/dav` → 連接

### 檔案總管（Windows）

「本機」→「連線網路磁碟機」→ `http://電腦IP:8090/dav`

Windows 預設不允許在 http 上用帳密登入 WebDAV、且單檔上限 50 MB。到「連線」頁下載修正檔（`.reg`）雙擊匯入後重新開機一次即可。用訪客模式則不需要。

## 指令列

```
homedrop [--background] [--port 8090]
```

| 參數 | 說明 |
| --- | --- |
| `--background` | 不自動開瀏覽器（開機啟動用） |
| `--port N` | 指定連接埠 |
| 環境變數 `HOMEDROP_HOME` | 改用其他設定資料夾（測試用） |

設定檔位置：macOS `~/Library/Application Support/HomeDrop/config.json`、Windows `%APPDATA%\HomeDrop\config.json`

## 架構

```
┌────────────── homedrop（Rust 單一執行檔）──────────────┐
│ tokio（2 個工作執行緒）+ axum                         │
│                                                        │
│  /            iOS 風格網頁（內嵌，無框架）             │
│  /api/*       JSON API：瀏覽、分段續傳上傳、管理        │
│  /f/*         檔案下載（Range、ETag、sandbox CSP）      │
│  /dav/*       WebDAV（dav-server）→ Finder / 檔案總管   │
│                                                        │
│  auth    PBKDF2 密碼、HMAC 無狀態登入、Basic Auth 快取 │
│  state   路徑解析：擋 ../、擋符號連結跳出分享資料夾    │
│  net     區網 IP、Wi-Fi 名稱、Bonjour (mDNS)            │
│  desktop 選資料夾、在 Finder 顯示、AirDrop（JXA）       │
│  autostart LaunchAgent / 登錄 Run                       │
└────────────────────────────────────────────────────────┘
```

**為什麼選 Rust：** 不需要執行環境（Node/Python/.NET），記憶體用量是 Electron 類 App 的百分之一，單一檔案容易散布與開機啟動。

**為什麼用 WebDAV：** macOS 與 Windows 都內建 WebDAV 用戶端，不用裝任何東西就能在 Finder / 檔案總管裡直接拖拉、開檔。（SMB 需要系統層級權限與複雜的協定，不適合一般 App。）

### 安全性

- 會修改資料的 API 必須帶 `x-hd` 標頭（防 CSRF）
- 「本機免登入」只在 `Host` 是 localhost 時成立（防 DNS rebinding）
- 所有路徑都會正規化並確認仍在分享資料夾內（含符號連結）
- 使用者上傳的 HTML 以 `Content-Security-Policy: sandbox` 提供，不能在本站執行腳本
- 登入失敗延遲回應；設定檔權限 600

> HomeDrop 是給**家用 / 辦公室區網**用的。它走 http，不建議直接開放到網際網路。

## 開發

```bash
cargo run -- --port 18090             # 開發
cargo build --release                 # 正式版
./packaging/build-macos.sh            # 打包 macOS 通用版 .app
```

Windows 的 `.exe`（含圖示）由 GitHub Actions 建置：推送 `v*` 標籤即會產生 Release。

```
src/
  main.rs       啟動、路由、單一執行個體
  config.rs     設定檔（原子寫入）
  auth.rs       帳號、登入、權限
  state.rs      共用狀態、安全路徑解析
  api.rs        網頁 API 與下載
  upload.rs     分段續傳上傳（可 gzip）、小檔案批次上傳、暫存檔清理
  zip.rs        串流 ZIP 打包下載（含 Zip64）
  awake.rs      傳輸中防止睡眠
  dav.rs        WebDAV
  net.rs        IP / Wi-Fi / Bonjour
  desktop.rs    系統整合（AirDrop 等）
  autostart.rs  開機啟動
web/            前端（HTML/CSS/JS，編譯時內嵌）
assets/         圖示、AirDrop 腳本
packaging/      打包腳本
```

## 之後可以做

- 選單列 / 系統匣圖示（顯示狀態、快速開關）
- HTTPS（自簽憑證）→ 手機瀏覽器可直接用系統分享表單 / AirDrop
- 桌面 client：Bonjour 自動找伺服器、自動掛載與重連
- 刪除改為移到垃圾桶、影片縮圖
- Windows 當機自動重啟（工作排程器）
