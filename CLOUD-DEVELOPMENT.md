# HomeDrop 0.13 系列開發規格

本規格已依產品訪談確定：個人雲端管理中心、單/雙視窗、背景任務中心、原生 API/掛載雙模式、三種同步方式、手機相簿備份、響應式介面。保留免費版所有既有功能，不限制區網傳檔速度。Pro 規劃維持 US$9.99 買斷。

## 版本順序
- 0.13.0 開發預覽：免費版 Google Drive 原生 API 登入、已授權檔案瀏覽、手動上傳下載、新建資料夾及本機掛載；Drive 私有連結複製不修改權限。
- 0.13.1：桌面單/雙視窗、跨空間拖曳複製；手機保留簡潔介面。
- 0.13.2：背景傳輸佇列、進度、暫停、取消、重試、防重複，與現有區網工作整合。
- 0.14.0 Pro：多帳號、安全保存授權、排程、單向備份（預設：不傳遞刪除）、雙向同步及下載備份、衝突管理、版本保留；手機端由電腦管理員明確授權可存取的雲端資料夾，手動備份免費、自動備份 Pro。
- 0.15.0：OneDrive / Dropbox / NAS 等提供者。

## 0.13.0 開發預覽（尚未正式發布）
從「檔案」根目錄 → Google Drive 或「設定」→ 管理 → Google Drive：
- 本機掛載：選擇 Google Drive 桌面版已掛載的資料夾（也可選普通本機資料夾），瀏覽、新建資料夾、手動上傳和下載。由 Google Drive 桌面版負責雲端同步。此掛載不是 LAN 分享。
- 原生：在自己的 Google Cloud 專案啟用 Google Drive API，設定 OAuth 同意畫面、測試使用者及 Desktop app OAuth client，將 Client ID / Client Secret 填入本機 HomeDrop 介面（不要放入 Git 或聊天），系統瀏覽器登入。使用 loopback 127.0.0.1 隨機連接埠及 PKCE。
- OAuth 使用 `drive.file`，只允許管理 HomeDrop 建立或已授權給此 client 的檔案；此預覽尚未實作 Google Picker，因此不能直接選出任意現有 Google Drive 檔案，完整檔案瀏覽請使用桌面掛載。Google Docs/Sheets/Slides 開啟既有連結，尚未提供匯出下載。複製原有 Drive 連結不改變存取權限。
- 憑證/授權 token 只在程序記憶體，重啟需重新登入；中斷連線清除本機授權資料，但不撤銷 Google 帳戶端的 OAuth 授權，可由 Google 帳號設定撤銷。
- 僅限本機管理員。尚未提供手機 LAN 雲端授權、跨空間工作佇列、斷線續傳、Pro 雲端自動同步。上傳暫存使用本機磁碟，正常結束自動清理；意外中止程序可能遺留 `homedrop-cloud-*` 暫存檔，請勿將暫存檔上傳至支援服務。
- Google Drive 直接上傳透過 API resumable session 完成一次 PUT；尚未實作自動續傳工作佇列。掛載模式不覆蓋同名檔案；原生 Google Drive 支援同名檔案，重試前確認目標是否已存在。
- 正式發布前：完成真實 Google 登入/授權、上傳及下載測試、Windows/macOS 雙平台測試、憑證發行與 OAuth 同意畫面/必要驗證，以及網站隱私說明更新。不得把開發者的私密 API 憑證公開在原始碼。
- Google 官方文件：https://developers.google.com/identity/protocols/oauth2/native-app 、https://developers.google.com/workspace/drive/api/guides/api-specific-auth 、https://developers.google.com/workspace/drive/api/guides/manage-uploads 。

## 本機測試
```
cargo test --offline
node --test tests/*.test.cjs
```
使用隔離目錄 `HOMEDROP_HOME` 和測試埠，不使用正式設定或私鑰。
