# HomeDrop

**官方網站與下載：https://mic1491.github.io/homedrop/**

版本 1.3.1・開發者 matt

HomeDrop 整合區網傳檔、檔案管理、Google Drive 與本機硬碟來源、相簿時間軸、照片位置、家庭私人空間和 Pro 備份功能。初次使用可直接由首頁進入連線、相簿、備份和儲存空間。

- 本機與區網功能可離線使用；Google Drive 原生整合在使用者連線後才會使用外網。Google OAuth 公開發行的前提是相應的 Google 設定與實際帳號驗證；未內建憑證的安裝包可使用自行設定的桌面 OAuth 或本機掛載。
- 免費版不含私人授權；Gumroad 購買碼可線上啟用，每次啟動需連網驗證。原有簽章離線授權仍可使用。
- [1.3.1 更新內容與注意事項](docs/v1.3.1.md)
- [1.3.0 更新內容與注意事項](docs/v1.3.0.md)
- [1.2.2 更新內容與注意事項](docs/v1.2.2.md)
- [1.2.1 更新內容與注意事項](docs/v1.2.1.md)
- [1.2.0 更新內容與注意事項](docs/v1.2.0.md)
- [1.1.0 更新內容與注意事項](docs/v1.1.0.md)
- [歷史開發規格（不代表 1.0.0 已實作的完整功能）](CLOUD-DEVELOPMENT.md)

區網檔案分享，像 HFS 一樣簡單，但更現代：iOS 風格介面、手機友善、Finder / 檔案總管可直接掛載。

- **獨立視窗 App**：雙擊開啟 HomeDrop 視窗；Mac 選單列 / Windows 系統匣有圖示（狀態、手機網址、打開、結束）
- **省記憶體**：平常只有選單列圖示 + 伺服器，約 **7 MB**；視窗開著時約 65 MB，關掉視窗後整個釋放回到約 8 MB
- **單一執行檔**：Windows 一個 exe（不需要 VC++ 執行套件），Mac 一個 .app
- **桌面小雲朵**：把檔案拖到浮在桌面的雲朵上就放進分享資料夾（預設關閉）
- **拖拉上傳**：檔案、整個資料夾、貼上截圖；3 路並行、保留原始修改時間
- **相簿**：「相簿」分頁依拍攝日期排列照片影片（讀 EXIF 與影片檔頭），伺服器產生縮圖（JPEG 縮小解碼省記憶體；HEIC、RAW、影片交給系統 Quick Look / WIC）；手機直拍照片自動轉正；3,000 張首次開啟約 0.15 秒
- **相簿分享連結**：資料夾一鍵產生免登入連結與 QR Code（可設 1 / 7 / 30 天或不過期），對方可瀏覽、下載原檔、整本打包 ZIP，不能上傳刪除；可隨時取消
- **手機自動備份**：每支手機一把備份金鑰（只能上傳），照片影片依拍攝年 / 月自動歸檔、重複自動跳過；iPhone 用內建「捷徑」每天充電時自動備份，Android 等可用 PhotoSync / FolderSync（WebDAV）
- **重複檔案偵測**：上傳到同一資料夾、內容完全相同的檔案不會再存一份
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
- **網址不怕變**：
  - QR Code 可切換成「用名稱」（`homedrop.local`），IP 變了照樣能連
  - 「讓網址永遠不變」教學：顯示 MAC 位址與 IP 一鍵複製，附各家路由器的 DHCP 保留位置；偵測到隨機（私人）MAC 會提醒改成固定
  - IP 變了會跳系統通知，連線頁的 QR Code 自動更新
  - 自動挑手機連得到的網卡（預設路由優先，略過 VPN、Docker、虛擬機網卡）
- **帳號**：管理員 / 可編輯 / 唯讀 + 訪客（可個別設定每個分享訪客看不看得到、訪客能否上傳）
- **連線管理**：即時看到哪些裝置連進來（iPhone / Windows / Finder…）、誰、正在上傳下載什麼、速度；可封鎖裝置（傳輸立刻中斷）、讓帳號在所有裝置登出；訪客可限制同時裝置數與速度
- **垃圾桶**：網頁、Finder、檔案總管刪除都先進垃圾桶，可還原到原位置；預設 30 天後自動清除
- **活動紀錄**：上傳、下載、刪除、還原、改名、登入（含失敗）、設定變更都有紀錄，可搜尋
- **撐得住**：實測 100～150 台裝置同時瀏覽、看影片、上傳下載，0 失敗
- **安全連線（可選）**：開啟 HTTPS 後，每台裝置安裝一次信任即可（`/ca` 引導頁，iPhone / Android / Mac / Windows 步驟）；自建憑證機構帶「名稱限制」，只能簽家用網段與 .local，外洩也無法冒充其他網站；IP 變了自動換憑證
- **診斷紀錄**：程式的錯誤、當機、啟動與網路狀態寫進 homedrop.log，可在設定頁查看、匯出
- **內建使用說明**：設定 → 使用說明，離線也能看
- **開機啟動**：macOS LaunchAgent（當機自動重啟）、Windows 登錄「執行」
- **macOS / Windows / Linux**

## 使用

1. 開啟 HomeDrop（macOS：`HomeDrop.app`；Windows：`HomeDrop.exe`）
2. 出現 HomeDrop 視窗。在**這台電腦上**免登入、自動是管理員
   - 關掉視窗：伺服器繼續在背景跑，手機照常能連；從選單列 / 系統匣圖示可再打開
   - 要完全結束：選單列 / 系統匣圖示 →「結束 HomeDrop」，或在視窗按 ⌘Q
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
| `--background` | 啟動時不開視窗，只在選單列 / 系統匣顯示圖示（開機啟動用） |
| `--headless` | 不用視窗與圖示，只跑伺服器（伺服器主機、Linux） |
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

**為什麼視窗是獨立的子行程：** macOS 的 WebKit、Windows 的 WebView2 一旦載入，記憶體在同一個行程裡就不會還回來。把視窗放在子行程，關掉視窗時整個行程結束，記憶體全數歸還；視窗就算當掉也不會拖垮伺服器。

**為什麼選 Rust：** 不需要執行環境（Node/Python/.NET），記憶體用量是 Electron 類 App 的百分之一，單一檔案容易散布與開機啟動。

**為什麼用 WebDAV：** macOS 與 Windows 都內建 WebDAV 用戶端，不用裝任何東西就能在 Finder / 檔案總管裡直接拖拉、開檔。（SMB 需要系統層級權限與複雜的協定，不適合一般 App。）

### 安全性

- 會修改資料的 API 必須帶 `x-hd` 標頭（防 CSRF）
- 「本機免登入」只在 `Host` 是 localhost 時成立（防 DNS rebinding）
- 所有路徑都會正規化並確認仍在分享資料夾內（含符號連結）
- 使用者上傳的 HTML 以 `Content-Security-Policy: sandbox` 提供，不能在本站執行腳本
- 登入失敗延遲回應；設定檔權限 600

> HomeDrop 是給**家用 / 辦公室區網**用的，不建議直接開放到網際網路。在公司或公共場所請開啟「安全連線（HTTPS）」。

## 開發

```bash
cargo run -- --port 18090             # 開發
cargo build --release                 # 正式版
./packaging/build-macos.sh            # 打包 macOS 通用版 .app
```

Windows 的 `.exe`（含圖示）由 GitHub Actions 建置：手動啟動 `build` 流程，填版本號並由作者核准後才會公開。

```
src/
  main.rs       啟動、路由、單一執行個體
  config.rs     設定檔（原子寫入）
  auth.rs       帳號、登入、權限
  state.rs      共用狀態、安全路徑解析
  api.rs        網頁 API 與下載
  upload.rs     分段續傳上傳（可 gzip）、小檔案批次上傳、暫存檔清理
  zip.rs        串流 ZIP 打包下載（含 Zip64）
  monitor.rs    連線管理（裝置、傳輸、封鎖、限速）與活動紀錄
  trash.rs      垃圾桶
  media.rs      縮圖、拍攝日期、內容雜湊
  photos.rs     相簿時間軸、分享連結、手機自動備份
  tls.rs        HTTPS：本機憑證機構、自動換憑證
  diag.rs       診斷紀錄
  awake.rs      傳輸中防止睡眠
  dav.rs        WebDAV
  net.rs        IP / Wi-Fi / Bonjour
  desktop.rs    系統整合（AirDrop 等）
  gui.rs        視窗（子行程）與選單列 / 系統匣圖示
  autostart.rs  開機啟動
web/            前端（HTML/CSS/JS，編譯時內嵌）
docs/           官方網站（GitHub Pages）
assets/         圖示、AirDrop 腳本
packaging/      打包腳本
```

## 之後可以做

- 桌面 client：Bonjour 自動找伺服器、自動掛載與重連
- 磁碟空間警告、跨資料夾搜尋、原生手機 App（背景即時備份）
- Windows 當機自動重啟（工作排程器）

## 第一次打開

HomeDrop 目前還沒有向 Apple／微軟申請付費的數位簽章，第一次打開時系統會請你確認：

- **Mac**：在 HomeDrop 上按右鍵 →「打開」，再按一次「打開」
- **Windows**：出現「Windows 已保護您的電腦」時，按「其他資訊」→「執行」
- 防火牆詢問時請選「允許」，手機才連得進來

## 授權

HomeDrop 採用 [Elastic License 2.0](LICENSE)（原始碼公開授權）。白話說明：

- ✅ 可以免費下載、使用（個人或公司內部都可以）、閱讀與修改原始碼
- ✅ 免費版的所有功能永遠免費
- ❌ 不可以移除、停用或繞過授權碼檢查（HomeDrop Pro 的功能需要購買授權碼）
- ❌ 不可以把 HomeDrop 當成託管服務或雲端服務提供給他人使用

正式條款以 [LICENSE](LICENSE) 檔案的英文原文為準。
