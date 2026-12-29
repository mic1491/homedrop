//! Windows 檔案分享（SMB，445）開關。
//!
//! 445 在 Windows 上由系統佔用，所以用系統內建的檔案分享，HomeDrop 只負責開和關。
//! 狀態直接看系統，不另外存：HomeDrop 建立的分享，描述都是 `HomeDrop:rw` 或 `HomeDrop:ro`。
//! 變更要系統管理員權限：用 `homedrop smb-apply <資料>` 再開一次自己，由 Windows 跳出確認。

use crate::api::{St, Who, need_local};
use crate::state::ApiErr;
use axum::{Json, extract::State, http::HeaderMap};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::process::{Command, Stdio};

type R = Result<Json<Value>, ApiErr>;
const MAX_SHARES: usize = 20;

#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    path: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Plan {
    on: bool,
    #[serde(default)]
    sid: String,
    #[serde(default)]
    write: bool,
    #[serde(default)]
    shares: Vec<Item>,
    /// 用 HomeDrop 自己建立的分享專用帳號（這時 sid 是空的）
    #[serde(default)]
    account: bool,
    /// 密碼不放在指令列：`file` 是用 `pad` 蓋過的密碼，兩個合起來才看得懂
    #[serde(default)]
    file: String,
    #[serde(default)]
    pad: String,
}

impl Plan {
    /// 取得系統管理員權限後會再檢查一次，不相信傳進來的內容
    fn valid(&self) -> bool {
        if !self.on {
            return true;
        }
        let sid = self.sid.strip_prefix("S-1-").is_some_and(|r| r.len() < 180 && r.split('-').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
        // 只能是單一使用者（本機、網域或 Microsoft Entra 帳號），不能是 Everyone 這類群組
        let person = self.sid.starts_with("S-1-5-21-") || self.sid.starts_with("S-1-12-1-");
        let who = if self.account { self.sid.is_empty() && !self.file.is_empty() } else { sid && person };
        who && !self.shares.is_empty()
            && self.shares.len() <= MAX_SHARES
            && self.shares.iter().all(|s| clean_name(&s.name) == s.name && drive_path(&s.path))
    }
}

const MIN_PASSWORD: usize = 12;

fn good_password(p: &str) -> bool {
    (MIN_PASSWORD..=100).contains(&p.chars().count()) && !p.chars().any(char::is_control)
}

fn xor(a: &[u8], b: &[u8]) -> Vec<u8> {
    a.iter().zip(b).map(|(x, y)| x ^ y).collect()
}

/// 交給系統管理員程序的密碼檔，離開時一定會刪掉
struct Secret(std::path::PathBuf);

impl Secret {
    fn new(password: &str) -> Result<(Self, String), String> {
        let mut pad = vec![0u8; password.len()];
        getrandom::fill(&mut pad).map_err(|e| e.to_string())?;
        let mut id = [0u8; 8];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        let me = Self(crate::config::config_dir().join(format!("smb-{}.tmp", hex::encode(id))));
        std::fs::write(&me.0, xor(password.as_bytes(), &pad)).map_err(|e| e.to_string())?;
        Ok((me, hex::encode(pad)))
    }

    fn open(file: &str, pad: &str) -> Option<String> {
        let (data, pad) = (std::fs::read(file).ok()?, hex::decode(pad).ok()?);
        (data.len() == pad.len()).then(|| String::from_utf8(xor(&data, &pad)).ok())?.filter(|p| good_password(p))
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 只收 `C:\...`，不收網路路徑
fn drive_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' && !p.chars().any(|c| c.is_control() || c == '"')
}

/// 換成 Windows 分享名稱能用的字
fn clean_name(n: &str) -> String {
    let s: String = n
        .chars()
        .map(|c| if c.is_control() || "\"/\\[]:|<>+=;,*?$".contains(c) { '_' } else { c })
        .take(80)
        .collect();
    let s = s.trim();
    let reserved = ["ipc", "admin", "print", "pipe", "mailslot"].contains(&s.to_lowercase().as_str());
    if s.is_empty() || reserved { format!("HomeDrop {s}").trim().to_string() } else { s.to_string() }
}

/// 不和電腦上原有的分享撞名（Windows 不分大小寫）
fn free_name(n: &str, taken: &[String]) -> String {
    let base = clean_name(&n.chars().take(70).collect::<String>());
    let used = |x: &str| taken.iter().any(|t| t.to_lowercase() == x.to_lowercase());
    if !used(&base) {
        return base;
    }
    (2..).map(|i| format!("{base} ({i})")).find(|x| !used(x)).unwrap()
}

fn powershell(script: &str, env: &[(&str, &str)]) -> Result<std::process::Output, String> {
    // 用完整路徑，避免執行到放在別處的同名程式
    let root = std::env::var_os("SystemRoot").ok_or("找不到 Windows 系統資料夾")?;
    let home = std::path::Path::new(&root).join(r"System32\WindowsPowerShell\v1.0");
    let mut c = Command::new(home.join("powershell.exe"));
    // 只用系統內建的模組；從 PowerShell 7 開啟 HomeDrop 時，沿用它的路徑也會載入失敗
    c.env("PSModulePath", home.join("Modules"));
    crate::desktop::no_window(&mut c);
    c.args(["-NoProfile", "-NonInteractive", "-Command", script]).envs(env.iter().copied());
    c.stdin(Stdio::null()).output().map_err(|e| e.to_string())
}

/// 一般權限就能讀。指令裡不能有雙引號
const STATUS: &str = r"
$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8
$k=Get-Item 'HKLM:\SYSTEM\CurrentControlSet\Services\LanmanServer\Shares'
$s=@(foreach($n in $k.GetValueNames()){ $o=@{name=$n;path='';remark=''}
  foreach($l in @($k.GetValue($n))){ if($l -like 'Path=*'){$o.path=$l.Substring(5)} elseif($l -like 'Remark=*'){$o.remark=$l.Substring(7)} }; $o })
$i=[Security.Principal.WindowsIdentity]::GetCurrent()
$u=@(@{sid=$i.User.Value;name=$i.Name}); $acct=''
try{ $l=@(Get-LocalUser | Where-Object { $_.Enabled })
  $l | Where-Object { $_.Description -eq 'HomeDrop share only' } | Select-Object -First 1 | ForEach-Object { $acct=$env:COMPUTERNAME+'\'+$_.Name }
  $u+=@($l | Where-Object { $_.Description -ne 'HomeDrop share only' -and $_.SID.Value -ne $i.User.Value } | ForEach-Object { @{sid=$_.SID.Value;name=$env:COMPUTERNAME+'\'+$_.Name} }) }catch{}
ConvertTo-Json -Compress -Depth 4 @{shares=$s;users=$u;account=$acct;running=((Get-Service LanmanServer).Status -eq 'Running')}
";

/// 要系統管理員權限。先拿掉 HomeDrop 以前建的，再照新的建；失敗就全部拿掉。
/// 結束代碼：0 成功、10 成功但 445 已對所有網路開放、22 檔案分享服務被停用、其他是失敗的步驟
const APPLY: &str = r"
$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'
$p=$env:HD_SMB | ConvertFrom-Json
$rule='HomeDrop-SMB-In'; $code=30; $before=$null; $icacls=$env:SystemRoot+'\System32\icacls.exe'
# HomeDrop 建立的帳號用描述認，別人的同名帳號不會動到
function Get-Acct { @(Get-LocalUser | Where-Object { $_.Description -eq 'HomeDrop share only' })[0] }
function Test-Ace($dir,$sid){ @((Get-Acl -LiteralPath $dir).GetAccessRules($true,$false,[Security.Principal.SecurityIdentifier]) | Where-Object { $_.IdentityReference.Value -eq $sid }).Count -gt 0 }
function Clear-Ours { $old=@(Get-SmbShare | Where-Object { $_.Description -like 'HomeDrop:*' })
  $dirs=@($old | ForEach-Object { $_.Path }) + @($p.shares | ForEach-Object { $_.path })
  $old | Remove-SmbShare -Force
  Get-NetFirewallRule -Name $rule -ErrorAction SilentlyContinue | Remove-NetFirewallRule
  $a=Get-Acct
  if($a){ if($a.Enabled){ Disable-LocalUser -SID $a.SID }
    # 停用帳號不會切斷已經連上的，要自己切
    try{ Get-SmbSession | Where-Object { $_.ClientUserName -eq ($env:COMPUTERNAME+'\'+$a.Name) } | Close-SmbSession -Force }catch{}
    foreach($d in $dirs){ try{ if($d -and (Test-Path -LiteralPath $d) -and (Test-Ace $d $a.SID.Value)){ & $icacls $d /remove:g ('*'+$a.SID.Value) /C /Q | Out-Null } }catch{} } } }
function Get-Open { @(Get-NetFirewallRule -Group '@FirewallAPI.dll,-28502' -ErrorAction SilentlyContinue | Where-Object { $_.Enabled -eq 'True' } | ForEach-Object { $_.Name }) }
# 建立分享時 Windows 會順便打開內建的「檔案及印表機共用」規則（28502 這組），範圍可能太大，所以關回去，只用自己的
function Undo-Open { if($null -ne $before){ Get-Open | Where-Object { $before -notcontains $_ -and $_ -ne $rule } | ForEach-Object { Disable-NetFirewallRule -Name $_ } } }
try{
  if($p.on -and (Get-Service LanmanServer).StartType -eq 'Disabled'){ exit 22 }
  $code=31; Clear-Ours
  if(-not $p.on){ exit 0 }
  $code=32; Start-Service LanmanServer
  if($p.account){
    $code=37; $pw=New-Object Security.SecureString; foreach($c in $env:HD_PW.ToCharArray()){ $pw.AppendChar($c) }
    $a=Get-Acct
    if($a){ Set-LocalUser -SID $a.SID -Password $pw -PasswordNeverExpires $true; Enable-LocalUser -SID $a.SID }
    else{ $names=@(Get-LocalUser | ForEach-Object { $_.Name }) + @(Get-LocalGroup | ForEach-Object { $_.Name })
      $n='hdshare'; for($i=2; $names -contains $n; $i++){ $n='hdshare'+$i }
      # 密碼不合規定時可能已經建到一半；這個名字剛確認過沒人用，可以放心移除
      try{ $a=New-LocalUser -Name $n -Password $pw -PasswordNeverExpires -UserMayNotChangePassword -Description 'HomeDrop share only' }
      catch{ Get-LocalUser | Where-Object { $_.Name -eq $n } | Remove-LocalUser; throw } }
    $p.sid=$a.SID.Value
    $code=38
    # 資料夾本身也要讓這個帳號進得去。exFAT 這類沒有權限設定的磁碟不用
    foreach($s in $p.shares){ if(@('NTFS','ReFS') -contains (New-Object IO.DriveInfo($s.path.Substring(0,1))).DriveFormat){
      $m='RX'; if($p.write){ $m='M' }
      & $icacls $s.path /grant ('*'+$p.sid+':(OI)(CI)'+$m) /C /Q | Out-Null
      if(-not (Test-Ace $s.path $p.sid)){ throw 'acl' } } }
  }
  $code=33; $who=(New-Object Security.Principal.SecurityIdentifier($p.sid)).Translate([Security.Principal.NTAccount]).Value
  $code=34; $before=Get-Open
  $code=35
  foreach($s in $p.shares){
    $a=@{Name=$s.name;Path=$s.path;FolderEnumerationMode='AccessBased';CachingMode='None'}
    if($p.write){ $a.ChangeAccess=$who; $a.Description='HomeDrop:rw' } else { $a.ReadAccess=$who; $a.Description='HomeDrop:ro' }
    New-SmbShare @a | Out-Null }
  $code=36; Undo-Open
  New-NetFirewallRule -Name $rule -DisplayName 'HomeDrop SMB (LAN + Tailscale)' -Direction Inbound -Action Allow -Protocol TCP -LocalPort 445 -RemoteAddress @('LocalSubnet','100.64.0.0/10') -Profile Any | Out-Null
}catch{ try{ Clear-Ours }catch{}; try{ Undo-Open }catch{}; exit $code }
try{
  if(@(Get-NetFirewallProfile | Where-Object { $_.Enabled -ne 'True' }).Count){ exit 10 }
  $w=Get-NetFirewallPortFilter -Protocol TCP | Where-Object { $_.LocalPort -contains '445' } | Get-NetFirewallRule | Where-Object { $_.Enabled -eq 'True' -and $_.Direction -eq 'Inbound' -and $_.Action -eq 'Allow' -and $_.Name -ne $rule }
  foreach($r in $w){ if(@(($r | Get-NetFirewallAddressFilter).RemoteAddress) -contains 'Any'){ exit 10 } }
}catch{}
exit 0
";

/// homedrop smb-apply <base64>：由 Windows 確認後，用系統管理員權限執行
pub fn cli_apply(data: &str) -> i32 {
    let plan = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(data)
        .ok()
        .and_then(|b| serde_json::from_slice::<Plan>(&b).ok())
        .filter(Plan::valid);
    let Some(plan) = plan else { return 40 };
    let password = if plan.on && plan.account {
        let Some(p) = Secret::open(&plan.file, &plan.pad) else { return 40 };
        p
    } else {
        String::new()
    };
    let text = serde_json::to_string(&plan).unwrap();
    powershell(APPLY, &[("HD_SMB", &text), ("HD_PW", &password)]).ok().and_then(|o| o.status.code()).unwrap_or(41)
}

fn system() -> Result<Value, String> {
    let o = powershell(STATUS, &[])?;
    serde_json::from_slice(&o.stdout).map_err(|_| {
        crate::diag::warn(format!("讀不到 Windows 檔案分享：{}", String::from_utf8_lossy(&o.stderr).trim()));
        "讀不到 Windows 的檔案分享設定".to_string()
    })
}

fn is_ours(s: &Value) -> bool {
    s["remark"].as_str().is_some_and(|r| r.starts_with("HomeDrop:"))
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

/// 跳出系統管理員確認，等它做完
fn elevate(plan: &Plan) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let data = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(plan).unwrap());
    if data.len() > 20_000 {
        return Err("一次分享太多資料夾，請少選幾個".into());
    }
    let o = powershell(
        "try{ $r=Start-Process -FilePath $env:HD_EXE -ArgumentList @('smb-apply',$env:HD_DATA) -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ErrorAction Stop; exit $r.ExitCode }catch{ exit 99 }",
        &[("HD_EXE", &exe.to_string_lossy()), ("HD_DATA", &data)],
    )?;
    let code = o.status.code().unwrap_or(41);
    if !matches!(code, 0 | 10) {
        crate::diag::warn(format!("Windows 檔案分享設定失敗，代碼 {code}"));
    }
    match code {
        0 => Ok(false),
        10 => Ok(true),
        99 => Err("沒有取得系統管理員同意，設定沒有改變".into()),
        22 => Err("這台電腦停用了檔案分享服務，可能是公司或學校的設定".into()),
        31 => Err("沒有完全關閉，請再試一次".into()),
        37 => Err("分享專用帳號設定失敗，密碼可能不符合這台電腦的規定，請換一組".into()),
        38 => Err("資料夾的權限設定失敗，請換一個資料夾".into()),
        33 => Err("找不到選的 Windows 帳號".into()),
        _ => Err(format!("設定失敗（代碼 {code}）")),
    }
}

/// 要在這台電腦上操作。經過 Tailscale Serve 這類轉送進來的不算
fn at_this_computer(w: &crate::auth::Ident, h: &HeaderMap) -> Result<(), ApiErr> {
    need_local(w)?;
    if crate::auth::host_is_local(h) { Ok(()) } else { Err(ApiErr::forbidden()) }
}

fn hosts() -> Vec<String> {
    let mut v: Vec<String> = crate::net::lan_ips().iter().map(|i| i.to_string()).collect();
    v.extend(crate::net::tailscale().ip.map(|i| i.to_string()));
    v
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, ApiErr> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiErr::internal(e.to_string()))?.map_err(ApiErr::bad)
}

/// GET /api/admin/smb
pub async fn status(State(st): St, Who(w): Who, h: HeaderMap) -> R {
    at_this_computer(&w, &h)?;
    let mut out = json!({ "os": std::env::consts::OS });
    if cfg!(windows) {
        let (sys, hosts) = blocking(|| Ok((system()?, hosts()))).await?;
        out["on"] = list(&sys["shares"]).iter().filter(|s| is_ours(s)).cloned().collect();
        out["users"] = sys["users"].clone();
        out["account"] = sys["account"].clone();
        out["running"] = sys["running"].clone();
        out["hosts"] = json!(hosts);
        let c = st.cfg.read().unwrap();
        out["shares"] = c.shares.iter().filter(|s| local_dir(&s.path).is_some()).map(|s| json!(s.name)).collect();
    }
    Ok(Json(out))
}

fn local_dir(p: &std::path::Path) -> Option<String> {
    let s = p.canonicalize().ok().filter(|p| p.is_dir())?.to_string_lossy().into_owned();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    drive_path(&s).then_some(s)
}

#[derive(Deserialize)]
pub struct SetB {
    on: bool,
    #[serde(default)]
    shares: Vec<String>,
    #[serde(default)]
    write: bool,
    #[serde(default)]
    sid: String,
    /// 有填就用分享專用帳號，密碼不儲存
    #[serde(default)]
    password: Option<String>,
}

/// POST /api/admin/smb
pub async fn set(State(st): St, Who(w): Who, h: HeaderMap, Json(b): Json<SetB>) -> R {
    at_this_computer(&w, &h)?;
    if !cfg!(windows) {
        return Err(ApiErr::bad("只有 Windows 版可以從這裡開關"));
    }
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = BUSY.try_lock().map_err(|_| ApiErr::bad("正在等 Windows 確認，請看有沒有跳出視窗"))?;
    let picked: Vec<(String, String)> = {
        let c = st.cfg.read().unwrap();
        c.shares.iter().filter(|s| b.shares.contains(&s.name)).filter_map(|s| Some((s.name.clone(), local_dir(&s.path)?))).collect()
    };
    if b.on && picked.is_empty() {
        return Err(ApiErr::bad("請至少選一個資料夾"));
    }
    let password = b.password.filter(|_| b.on);
    if let Some(p) = &password {
        if !good_password(p) {
            return Err(ApiErr::bad(format!("密碼要 {MIN_PASSWORD} 到 100 個字")));
        }
        // 會改到整顆系統磁碟的權限，不做
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        if picked.iter().any(|(_, d)| d.len() == 3 && d.to_lowercase().starts_with(&system.to_lowercase())) {
            return Err(ApiErr::bad("不能用專用帳號分享整顆系統磁碟，請改分享裡面的資料夾"));
        }
    }
    let on = b.on;
    let what = if on { picked.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join("、") + if b.write { "（可以改）" } else { "（只能看）" } } else { "關閉".into() };
    let wide = blocking(move || {
        let mut taken: Vec<String> = list(&system()?["shares"]).iter().filter(|s| !is_ours(s)).filter_map(|s| Some(s["name"].as_str()?.to_string())).collect();
        let mut shares = Vec::new();
        for (name, path) in picked {
            let name = free_name(&name, &taken);
            taken.push(name.clone());
            shares.push(Item { name, path });
        }
        let secret = password.map(|p| Secret::new(&p)).transpose()?;
        let mut plan = Plan { on, sid: b.sid, write: b.write, shares, ..Plan::default() };
        if let Some((f, pad)) = &secret {
            (plan.account, plan.file, plan.pad) = (true, f.0.to_string_lossy().into_owned(), pad.clone());
            plan.sid.clear();
        }
        if !plan.valid() {
            return Err("選的帳號或資料夾不能用".into());
        }
        // 成功或失敗，都以系統實際的狀態為準
        let count = || system().map(|v| list(&v["shares"]).iter().filter(|s| is_ours(s)).count());
        let wide = elevate(&plan).map_err(|e| match count() {
            Ok(0) => format!("{e}。檔案分享目前是關閉的"),
            Ok(_) => format!("{e}。檔案分享目前還開著"),
            Err(_) => format!("{e}。無法確認檔案分享有沒有關閉，請到 Windows 檢查"),
        })?;
        let n = count()?;
        if n != plan.shares.len() {
            return Err("Windows 沒有套用設定，請再試一次".into());
        }
        Ok(wide)
    })
    .await?;
    st.monitor.log(&w, "Windows 檔案分享", what);
    Ok(Json(json!({ "ok": true, "wide": wide })))
}

/// POST /api/admin/smb/settings：Mac 打開「系統設定 → 共享」
pub async fn mac_settings(Who(w): Who, h: HeaderMap) -> R {
    at_this_computer(&w, &h)?;
    if !cfg!(target_os = "macos") {
        return Err(ApiErr::bad("只有 Mac 可以用"));
    }
    crate::desktop::open_url("x-apple.systempreferences:com.apple.Sharing-Settings.extension");
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("照片 & it's"), "照片 & it's");
        assert_eq!(clean_name("a/b:c*$"), "a_b_c__");
        assert_eq!(clean_name("IPC"), "HomeDrop IPC");
        assert_eq!(clean_name(" / "), "_");
        assert_eq!(clean_name(""), "HomeDrop");
        let taken = ["Users".to_string(), "users (2)".into()];
        assert_eq!(free_name("USERS", &taken), "USERS (3)");
        assert_eq!(free_name("公用", &taken), "公用");
        let long = "長".repeat(200);
        let a = free_name(&long, &[]);
        let b = free_name(&long, &[a.clone()]);
        assert!(a != b && clean_name(&b) == b);
    }

    #[test]
    fn plans() {
        let plan = |sid: &str, name: &str, path: &str| Plan { on: true, sid: sid.into(), write: false, shares: vec![Item { name: name.into(), path: path.into() }], ..Plan::default() }.valid();
        let me = "S-1-5-21-1-2-3-1001";
        assert!(plan(me, "公用", r"C:\a b\it's $(x)"));
        assert!(!plan("S-1-1-0", "公用", r"C:\a")); // Everyone
        assert!(!plan("S-1-5-32-545", "公用", r"C:\a")); // Users 群組
        assert!(!plan("S-1-5-21-1';calc", "公用", r"C:\a"));
        assert!(!plan(me, "a*", r"C:\a"));
        assert!(!plan(me, "a", r"\\server\x"));
        assert!(!plan(me, "a", "/etc"));
        assert!(Plan::default().valid());
        let acct = |sid: &str, file: &str| Plan { on: true, account: true, sid: sid.into(), file: file.into(), shares: vec![Item { name: "a".into(), path: r"C:\a".into() }], ..Plan::default() }.valid();
        assert!(acct("", "x") && !acct(me, "x") && !acct("", ""));
        assert!(!Plan { on: true, sid: me.into(), ..Plan::default() }.valid());
    }

    #[test]
    fn password_handover() {
        assert!(good_password("abcdefgh1234") && good_password("密碼要十二個字以上才可以用"));
        assert!(!good_password("short") && !good_password("abcdefgh12\n34"));
        let pw = "it's \"密碼\" $x 1234";
        let pad = vec![7u8; pw.len()];
        let f = std::env::temp_dir().join(format!("hd-smb-{}", std::process::id()));
        std::fs::write(&f, xor(pw.as_bytes(), &pad)).unwrap();
        let s = Secret(f.clone());
        assert_eq!(Secret::open(&f.to_string_lossy(), &hex::encode(&pad)).as_deref(), Some(pw));
        assert!(Secret::open(&f.to_string_lossy(), "00").is_none());
        drop(s);
        assert!(!f.exists());
    }

    #[test]
    fn scripts_have_no_double_quotes() {
        assert!(!STATUS.contains('"') && !APPLY.contains('"'));
    }
}
