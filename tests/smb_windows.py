"""Windows 實測：445 檔案分享開關。會建立暫時的 Windows 帳號與分享，只在 GitHub 主機上跑（.github/workflows/smb-test.yml）。"""
import json, os, pathlib, re, secrets, subprocess, sys, time, urllib.error, urllib.request

if os.environ.get("GITHUB_ACTIONS") != "true":
    sys.exit("只能在 GitHub Actions 執行")
sys.stdout.reconfigure(encoding="utf-8")
ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-smb"
PORT = 18991
FAILS = []


def check(name, ok, extra=""):
    print(("✅ " if ok else "❌ ") + name, "" if ok else extra, flush=True)
    if not ok:
        FAILS.append(name)


def api(m, body=None, host=None):
    h = {"x-hd": "1", "content-type": "application/json"} | ({"Host": host} if host else {})
    q = urllib.request.Request(f"http://localhost:{PORT}/api/admin/smb", method=m, data=None if body is None else json.dumps(body).encode(), headers=h)
    try:
        with urllib.request.urlopen(q, timeout=180) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


ENV = {k: v for k, v in os.environ.items() if k.upper() != "PSMODULEPATH"}


def ps(s, **env):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; " + s], capture_output=True, encoding="utf-8", timeout=180, env=ENV | env)
    return (r.stdout + r.stderr).strip()


def net(*a):
    return subprocess.run(["net", *a], capture_output=True, stdin=subprocess.DEVNULL, timeout=90).returncode


def login(unc, pw, user=None):
    subprocess.run(["net", "use", "*", "/delete", "/y"], capture_output=True, timeout=60)
    return net("use", unc, pw, "/user:" + (user or USER)) == 0


def aces(sddl):
    """只比每一條權限，不比 AI 這類狀態標記（icacls 改過就會加上，不影響誰能用）"""
    return sorted(re.findall(r"\([^)]*\)", sddl))


def can_read(unc, name):
    try:
        return bool((pathlib.Path(unc) / name).read_bytes())
    except OSError:
        return False


def can_write(unc):
    try:
        p = pathlib.Path(unc) / "new.txt"
        p.write_text("x")
        p.unlink()
        return True
    except OSError:
        return False


def shares():
    return set(ps("(Get-SmbShare).Name").splitlines())


def rules():
    return set(ps("Get-NetFirewallRule -Direction Inbound -Enabled True -Action Allow | ForEach-Object Name").splitlines())


A, B, C = W / "it's 照片 & $(x)", W / "mine", W / "專用 & it's"
for d in (A, B, C / "sub", W / "home"):
    d.mkdir(parents=True)
(C / "sub/x.txt").write_text("deep")
(A / "檔案.txt").write_text("hello", encoding="utf-8")
pw = "Hd1!" + secrets.token_urlsafe(18)
print("::add-mask::" + pw)
ps("New-LocalUser hdtest -Password (ConvertTo-SecureString $env:PW -AsPlainText -Force) | Out-Null", PW=pw)
USER = os.environ["COMPUTERNAME"] + "\\hdtest"
sid = ps("(Get-LocalUser hdtest).SID.Value")
subprocess.run(["icacls", str(A), "/grant", f"*{sid}:(OI)(CI)M"], check=True, capture_output=True)
# 使用者原本就有的分享，名稱故意和 HomeDrop 的一樣
ps("New-SmbShare -Name 'Mine' -Path $env:P | Out-Null", P=str(B))
(W / "home/config.json").write_text(json.dumps({"port": PORT, "name": "t", "shares": [{"name": "照片 & it's", "path": str(A)}, {"name": "mine", "path": str(A)}, {"name": "專用", "path": str(C)}]}), encoding="utf-8")
app = subprocess.Popen([ROOT / "target/debug/homedrop.exe", "--headless", "--background", "--port", str(PORT)], env=os.environ | {"HOMEDROP_HOME": str(W / "home")})
try:
    for _ in range(60):
        try:
            code, d = api("GET")
            break
        except OSError:
            time.sleep(0.5)
    check("讀得到狀態，一開始是關的", code == 200 and d["on"] == [] and len(d["shares"]) == 3, d)
    check("看得到可以選的 Windows 帳號", any(u["sid"] == sid for u in d["users"]), d)
    check("從轉送網址進來不能操作", api("GET", host="pc.example.ts.net")[0] == 403)
    before_s, before_r = shares(), rules()

    check("Everyone 不能選", api("POST", {"on": True, "shares": ["mine"], "sid": "S-1-1-0"})[0] == 400)
    code, r = api("POST", {"on": True, "shares": ["mine"], "sid": sid[:-1] + "99999"})
    check("不存在的帳號會失敗，並說明目前是關閉的", code == 400 and "目前是關閉的" in r, r)
    check("失敗後沒有留下東西", shares() == before_s and rules() == before_r, (shares() ^ before_s, rules() ^ before_r))

    code, r = api("POST", {"on": True, "shares": ["照片 & it's", "mine"], "sid": sid})
    check("開啟（只能看）", code == 200, r)
    print("   防火牆原本就開放：", r.get("wide") if isinstance(r, dict) else r)
    d = api("GET")[1]
    check("撞名會改名", {s["name"] for s in d["on"]} == {"照片 & it's", "mine (2)"}, d["on"])
    unc = r"\\127.0.0.1\照片 & it's"
    check("密碼錯進不去", not login(unc, "wrong-" + pw))
    check("用帳號密碼連得進去", login(unc, pw))
    check("讀得到檔案", (pathlib.Path(unc) / "檔案.txt").read_text(encoding="utf-8") == "hello")
    check("只能看時不能寫", not can_write(unc))
    check("防火牆只多一條自己的", rules() - before_r == {"HomeDrop-SMB-In"}, rules() ^ before_r)
    addr = ps("(Get-NetFirewallRule -Name HomeDrop-SMB-In | Get-NetFirewallAddressFilter).RemoteAddress")
    check("只放行區網和 Tailscale", "LocalSubnet" in addr and "100.64.0.0" in addr and len(addr.splitlines()) == 2, addr)

    code, r = api("POST", {"on": True, "shares": ["照片 & it's"], "sid": sid, "write": True})
    check("改成可以改", code == 200 and [s["remark"] for s in api("GET")[1]["on"]] == ["HomeDrop:rw"], r)
    check("可以寫", login(unc, pw) and can_write(unc))

    code, r = api("POST", {"on": False})
    check("關閉", code == 200 and api("GET")[1]["on"] == [], r)
    check("原本的分享還在，HomeDrop 的都不見", shares() == before_s and "Mine" in before_s, shares() ^ before_s)
    check("防火牆恢復原狀", rules() == before_r, rules() ^ before_r)

    # ── 分享專用帳號 ──
    # 電腦上本來就有的同名帳號，不可以動到
    ps("New-LocalUser hdshare -Password (ConvertTo-SecureString $env:PW -AsPlainText -Force) -Description mine | Out-Null", PW=pw)
    mine = ps("Get-LocalUser hdshare | Select-Object Enabled,Description,PasswordLastSet | ConvertTo-Json -Compress")
    acl0 = ps("(Get-Acl -LiteralPath $env:P).Sddl", P=str(C))
    apw = "it's \"密\" $x&%" + secrets.token_urlsafe(12)
    print("::add-mask::" + apw)
    check("密碼太短會拒絕", api("POST", {"on": True, "shares": ["專用"], "password": "short"})[0] == 400)
    code, r = api("POST", {"on": True, "shares": ["專用"], "password": "a" * 14})
    print("   太簡單的密碼：", code, r)
    check("密碼不合規定時沒有留下帳號", code == 400 and ps("(Get-LocalUser hdshare2 -ErrorAction SilentlyContinue).Name") == "", r)
    code, r = api("POST", {"on": True, "shares": ["專用"], "password": apw})
    d = api("GET")[1]
    acct = d.get("account", "")
    shsid = ps("(Get-LocalUser hdshare2).SID.Value")
    check("專用帳號有資料夾權限", shsid.startswith("S-1-5-21-") and shsid in ps("(Get-Acl -LiteralPath $env:P).Sddl", P=str(C)), shsid)
    check("自動建立帳號，避開同名的", code == 200 and acct.endswith("\\hdshare2"), (code, r, acct))
    check("專用帳號不列在可選的帳號裡", acct not in [u["name"] for u in d["users"]])
    unc = r"\\127.0.0.1\專用"
    check("密碼錯進不去（專用帳號）", not login(unc, "wrong-" + apw, acct))
    check("專用帳號連得進去、讀得到裡面的檔案", login(unc, apw, acct) and (pathlib.Path(unc) / "sub/x.txt").read_text() == "deep")
    check("專用帳號預設不能寫", not can_write(unc))
    check("專用帳號不在任何群組", ps("Get-LocalGroup | ForEach-Object { Get-LocalGroupMember $_ -ErrorAction SilentlyContinue } | Where-Object { $_.Name -like '*hdshare2' } | ForEach-Object Name") == "")
    code, r = api("POST", {"on": True, "shares": ["專用"], "write": True, "password": apw})
    check("改成可以改，沿用同一個帳號", code == 200 and api("GET")[1]["account"] == acct and login(unc, apw, acct) and can_write(unc), r)
    code, r = api("POST", {"on": False})
    check("關閉（專用帳號）", code == 200, r)
    d = api("GET")[1]
    check("關閉後不再顯示專用帳號", d["account"] == "" and d["on"] == [], d)
    state = ps("(Get-LocalUser hdshare2).Enabled")
    check("關閉後帳號停用", state == "False", state)
    # Windows 用戶端會沿用舊連線，net use 可能照樣說成功，所以看真的讀不讀得到（新檔案，避開快取）
    (C / "sub/after.txt").write_text("secret")
    check("關閉後，已經連上的也讀不到、寫不進", not can_read(unc, "sub/after.txt") and not can_write(unc))
    ok = login(unc, apw, acct)
    check("關閉後，重新登入也讀不到、寫不進", not can_read(unc, "sub/after.txt") and not can_write(unc), ok)
    acl1 = ps("(Get-Acl -LiteralPath $env:P).Sddl", P=str(C))
    check("資料夾權限恢復原狀", aces(acl1) == aces(acl0) and shsid not in acl1, (acl0, acl1))
    check("原本的 hdshare 沒被動到", ps("Get-LocalUser hdshare | Select-Object Enabled,Description,PasswordLastSet | ConvertTo-Json -Compress") == mine)
    code, r = api("POST", {"on": True, "shares": ["專用"], "password": apw})
    check("再次開啟可用同一組密碼", code == 200 and login(unc, apw, acct) and can_read(unc, "sub/after.txt"), r)
    api("POST", {"on": False})
    left = [p.name for p in (W / "home").rglob("*") if p.is_file() and (p.name.startswith("smb-") or apw.encode() in p.read_bytes())]
    check("沒有留下密碼", not left, left)
    check("防火牆和分享恢復原狀", shares() == before_s and rules() == before_r)
finally:
    app.kill()
    log = W / "home/homedrop.log"
    if FAILS and log.exists():
        print(log.read_text(encoding="utf-8", errors="replace")[-3000:])
    ps("Remove-SmbShare Mine -Force; Remove-LocalUser hdtest,hdshare,hdshare2")
print("結果：", "全部通過" if not FAILS else f"失敗 {FAILS}")
sys.exit(bool(FAILS))
