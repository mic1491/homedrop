"""Windows 實測：打開 ISO、從網路磁碟機使用、選擇資料夾視窗在最上層。由 .github/workflows/iso-test.yml 執行。"""
import ctypes, json, os, pathlib, shutil, subprocess, sys, threading, time, urllib.error, urllib.parse, urllib.request
from ctypes import wintypes
import pycdlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-iso"
PORT = 18990
BASE = f"http://localhost:{PORT}"
sys.stdout.reconfigure(encoding="utf-8")
FAILS = []


def check(name, ok, extra=""):
    print(("✅ " if ok else "❌ ") + name, "" if ok else extra, flush=True)
    if not ok:
        FAILS.append(name)


def req(m, path, body=None, headers={}):
    data = None if body is None else body if isinstance(body, bytes) else json.dumps(body).encode()
    q = urllib.request.Request(BASE + urllib.parse.quote(path, safe="/?=&%"), method=m, data=data, headers={"x-hd": "1", "content-type": "application/json", **headers})
    try:
        with urllib.request.urlopen(q, timeout=60) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def ps(s):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; " + s], capture_output=True, encoding="utf-8", timeout=60)
    return (r.stdout + r.stderr).strip()


def attached(p):
    return ps(f"(Get-DiskImage -ImagePath '{p}').Attached") == "True"


(W / "pub").mkdir(parents=True)
(W / "home").mkdir()
blob = os.urandom(3_000_000)
(W / "a.bin").write_bytes(blob)
# 當作安裝程式：一個真的可以執行的小程式
exe = pathlib.Path(os.environ["SystemRoot"]) / "System32" / "hostname.exe"
for name, udf in (("it's 光碟.iso", None), ("udf.iso", "2.60")):
    iso = pycdlib.PyCdlib()
    iso.new(joliet=3, udf=udf)
    for src, short, long in ((W / "a.bin", "A.BIN", "影片.bin"), (exe, "SETUP.EXE", "setup.exe")):
        iso.add_file(str(src), f"/{short};1", joliet_path="/" + long, **({"udf_path": "/" + long} if udf else {}))
    iso.write(str(W / "pub" / name))
    iso.close()
(W / "pub/bad.iso").write_bytes(os.urandom(100_000))
(W / "home/config.json").write_text(json.dumps({"port": PORT, "name": "t", "shares": [{"name": "公用", "path": str(W / "pub")}]}), encoding="utf-8")
app = W / "homedrop.exe"
shutil.copy(ROOT / "target/debug/homedrop.exe", app)


def start():
    p = subprocess.Popen([app, "--headless", "--background", "--port", str(PORT)], env={**os.environ, "HOMEDROP_HOME": str(W / "home")})
    for _ in range(60):
        try:
            if req("GET", "/api/ping")[0] == 200:
                return p
        except OSError:
            pass
        time.sleep(0.5)
    raise SystemExit("伺服器沒有啟動")


p = start()
first = W / "pub" / "it's 光碟.iso"
ps_first = str(first).replace("'", "''")
for f in ("it's 光碟.iso", "udf.iso"):
    s = req("POST", "/api/iso/open", {"path": "/公用/" + f})
    check("打開 " + f, s[0] == 200, s)
    n = json.loads(s[1]).get("name", "?")
    s = req("GET", "/api/list?path=/" + n)
    names = {e["name"] for e in json.loads(s[1]).get("entries", [])}
    check("  檔名正確（含中文）", {"影片.bin", "setup.exe"} <= names, s)
    check("  下載內容一致", req("GET", f"/f/{n}/影片.bin")[1] == blob)
    s = req("GET", f"/f/{n}/影片.bin", headers={"Range": "bytes=1000-1999"})
    check("  可拖時間軸", s[0] == 206 and s[1] == blob[1000:2000], s[0])
    for m, path, b in (("PUT", f"/dav/{n}/x.txt", b"x"), ("DELETE", f"/dav/{n}/setup.exe", None), ("POST", "/api/delete", {"paths": [f"/{n}/setup.exe"]})):
        s = req(m, path, b)
        check(f"  {m} 不能修改", s[0] == 403, s)
s = req("POST", "/api/iso/open", {"path": "/公用/bad.iso"})
check("壞檔拒絕", s[0] == 400, s)

name = "it's 光碟（ISO）"
# 網路磁碟機：用 Windows 內建的 WebDAV 連線，並真的執行裡面的程式
ps("Start-Service WebClient -ErrorAction SilentlyContinue")
unc = rf"\\localhost@{PORT}\DavWWWRoot\dav" + "\\" + name
if "Running" in ps("(Get-Service WebClient -ErrorAction SilentlyContinue).Status"):
    r = subprocess.run([unc + r"\setup.exe"], capture_output=True, text=True, timeout=60)
    check("從網路磁碟機執行 setup.exe", r.returncode == 0 and r.stdout.strip() != "", r)
else:
    print("⚠️ 這台主機沒有 WebClient 服務，網路磁碟機沒測到", flush=True)

s = req("POST", "/api/iso/eject", {"name": name})
check("退出", s[0] == 200 and not attached(ps_first), s)
udf = W / "pub/udf.iso"
check("另一個還開著", attached(udf))
p.kill(); p.wait()
check("當掉後還掛著", attached(udf))
p = start(); time.sleep(6)
check("重開後自動退出", not attached(udf))
req("POST", "/api/iso/open", {"path": "/公用/udf.iso"})
req("POST", "/api/quit")
p.wait(timeout=30)
check("正常結束會退出", not attached(udf))
ps(f"Mount-DiskImage -ImagePath '{udf}'")
p = start()
s = req("POST", "/api/iso/open", {"path": "/公用/udf.iso"})
check("使用者自己掛載的也能打開", s[0] == 200, s)
req("POST", "/api/iso/eject", {"name": "udf（ISO）"})
check("退出時不動使用者自己掛載的", attached(udf))
ps(f"Dismount-DiskImage -ImagePath '{udf}'")

# ── 選擇資料夾視窗：前面已經有別的視窗時，也要在最上層 ──
u = ctypes.WinDLL("user32", use_last_error=True)
u.GetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int]
u.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
PROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


def dialogs():
    found = []

    def cb(h, _):
        cls = ctypes.create_unicode_buffer(64)
        u.GetClassNameW(wintypes.HWND(h), cls, 64)
        if cls.value == "#32770" and u.IsWindowVisible(wintypes.HWND(h)):
            found.append(h)
        return True

    u.EnumWindows(PROC(cb), 0)
    return found


before = set(dialogs())
res = []
t = threading.Thread(target=lambda: res.append(req("POST", "/api/admin/pick-folder")))
t.start()
new = []
for _ in range(60):
    time.sleep(0.5)
    new = [h for h in dialogs() if h not in before]
    if new:
        break
check("選擇資料夾視窗有出現", bool(new), res)
if new:
    check("而且在最上層（不會被蓋住）", all(u.GetWindowLongW(h, -20) & 8 for h in new))
    for h in new:
        u.PostMessageW(h, 0x0010, 0, 0)
t.join(30)
check("取消不算錯誤", bool(res) and res[0][0] == 200 and json.loads(res[0][1])["path"] is None, res)

# ── 在 HomeDrop 畫面裡選資料夾 ──
t0 = time.time()
s = req("GET", "/api/admin/dirs")
paths = [d["path"] for d in json.loads(s[1]).get("dirs", [])]
check("列出常用資料夾與硬碟", s[0] == 200 and "C:\\" in paths and len(paths) > 3, s)
took = time.time() - t0
t0 = time.time()
req("GET", "/api/ping")
base = time.time() - t0  # Python 連 localhost 會先試 IPv6，固定多等約 2 秒，要扣掉
print(f"   列資料夾 {took:.2f} 秒，單純連線 {base:.2f} 秒", flush=True)
check("列出很快", took - base < 1, (took, base))
s = req("GET", "/api/admin/dirs?path=C:\\")
names = {d["name"] for d in json.loads(s[1]).get("dirs", [])}
check("看得到 C 槽裡的資料夾，隱藏的不列", "Windows" in names and "$Recycle.Bin" not in names, s)
check("C 槽上一層回到所有位置", json.loads(s[1]).get("parent") is None, s)
(W / "我的 照片").mkdir()
s = req("GET", "/api/admin/dirs?path=" + str(W))
hit = [d["path"] for d in json.loads(s[1])["dirs"] if d["name"] == "我的 照片"]
check("中文資料夾", bool(hit), s)
s = req("POST", "/api/admin/share", {"name": "照片", "path": hit[0] if hit else "", "guest": True})
check("選好後能新增分享", s[0] == 200 and req("GET", "/api/list?path=/照片")[0] == 200, s)
req("POST", "/api/quit")
p.wait(timeout=30)

# ── 舊版還在背景時打開新版：新版接手 ──
env = {**os.environ, "HOMEDROP_HOME": str(W / "home")}
version = lambda: json.loads(req("GET", "/api/me")[1])["version"]
old = subprocess.Popen([os.environ["OLD_EXE"], "--headless", "--background", "--port", str(PORT)], env=env)
for _ in range(60):
    try:
        old_v = version()
        break
    except OSError:
        time.sleep(0.5)
new = subprocess.Popen([app, "--headless", "--port", str(PORT)], env=env)
time.sleep(8)
check(f"舊版 {old_v} 結束", old.poll() is not None)
check("新版接手", new.poll() is None and version() != old_v, version())
check("分享還在", req("GET", "/api/list?path=/照片")[0] == 200)

req("POST", "/api/quit")
print("結果：", "全部通過" if not FAILS else f"{len(FAILS)} 項失敗：{FAILS}")
sys.exit(bool(FAILS))
