"""Windows 實測：445 檔案分享開關。會建立暫時的 Windows 帳號與分享，只在 GitHub 主機上跑（.github/workflows/smb-test.yml）。"""
import json, os, pathlib, secrets, subprocess, sys, time, urllib.error, urllib.request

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


def login(unc, pw):
    subprocess.run(["net", "use", "*", "/delete", "/y"], capture_output=True, timeout=60)
    return net("use", unc, pw, "/user:" + USER) == 0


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


A, B = W / "it's 照片 & $(x)", W / "mine"
for d in (A, B, W / "home"):
    d.mkdir(parents=True)
(A / "檔案.txt").write_text("hello", encoding="utf-8")
pw = "Hd1!" + secrets.token_urlsafe(18)
print("::add-mask::" + pw)
ps("New-LocalUser hdtest -Password (ConvertTo-SecureString $env:PW -AsPlainText -Force) | Out-Null", PW=pw)
USER = os.environ["COMPUTERNAME"] + "\\hdtest"
sid = ps("(Get-LocalUser hdtest).SID.Value")
subprocess.run(["icacls", str(A), "/grant", f"*{sid}:(OI)(CI)M"], check=True, capture_output=True)
# 使用者原本就有的分享，名稱故意和 HomeDrop 的一樣
ps("New-SmbShare -Name 'Mine' -Path $env:P | Out-Null", P=str(B))
(W / "home/config.json").write_text(json.dumps({"port": PORT, "name": "t", "shares": [{"name": "照片 & it's", "path": str(A)}, {"name": "mine", "path": str(A)}]}), encoding="utf-8")
app = subprocess.Popen([ROOT / "target/debug/homedrop.exe", "--headless", "--background", "--port", str(PORT)], env=os.environ | {"HOMEDROP_HOME": str(W / "home")})
try:
    for _ in range(60):
        try:
            code, d = api("GET")
            break
        except OSError:
            time.sleep(0.5)
    check("讀得到狀態，一開始是關的", code == 200 and d["on"] == [] and len(d["shares"]) == 2, d)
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
finally:
    app.kill()
    log = W / "home/homedrop.log"
    if FAILS and log.exists():
        print(log.read_text(encoding="utf-8", errors="replace")[-3000:])
    ps("Remove-SmbShare Mine -Force; Remove-LocalUser hdtest")
print("結果：", "全部通過" if not FAILS else f"失敗 {FAILS}")
sys.exit(bool(FAILS))
