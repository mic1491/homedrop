"""Windows 實測：打包後存到「下載」，並確認檔案總管真的選到那個檔案。由 .github/workflows/send-test.yml 執行。"""
import json, os, pathlib, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-send"
PORT = 18992
BASE = f"http://127.0.0.1:{PORT}"
DL = pathlib.Path.home() / "Downloads"
sys.stdout.reconfigure(encoding="utf-8")
FAILS = []


def check(name, ok, extra=""):
    print(("✅ " if ok else "❌ ") + name, "" if ok else extra, flush=True)
    if not ok:
        FAILS.append(name)


def req(m, path, body=None):
    q = urllib.request.Request(BASE + urllib.parse.quote(path, safe="/%"), method=m, data=None if body is None else json.dumps(body).encode(), headers={"x-hd": "1", "content-type": "application/json"})
    try:
        with urllib.request.urlopen(q, timeout=30) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def selected():
    ps = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; (New-Object -ComObject Shell.Application).Windows() | % { $_.Document.SelectedItems() | % { $_.Path } }"
    return subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, encoding="utf-8", timeout=60).stdout.split("\n")


def pack(names, want="done", cancel=False):
    s, z = req("POST", "/api/zip", {"path": "/公用", "names": names, "measure": True})
    assert s == 200, z
    s, j = req("POST", "/".join(z["url"].split("/")[:4]) + "/save", {})
    assert s == 200, j
    if cancel:
        req("POST", f"/api/send/{j['id']}/cancel", {})
    for _ in range(300):
        v = req("GET", f"/api/send/{j['id']}")[1]
        if v["phase"] not in ("zip", "upload"):
            break
        time.sleep(0.1)
    check(f"打包 {names} → {want}", v["phase"] == want, v)
    return v


d = W / "pub" / "旅行 相簿, 2026"
d.mkdir(parents=True)
(W / "home").mkdir()
(d / "照片 1.jpg").write_bytes(os.urandom(200_000))
(d / "筆記.txt").write_text("中文\n" * 5000, encoding="utf-8")
(W / "pub/big.mp4").write_bytes(bytes(400_000_000))
(W / "home/config.json").write_text(json.dumps({"port": PORT, "name": "t", "shares": [{"name": "公用", "path": str(W / "pub")}]}), encoding="utf-8")
DL.mkdir(exist_ok=True)
before = set(DL.iterdir())
p = subprocess.Popen([ROOT / "target/debug/homedrop.exe", "--headless", "--background", "--port", str(PORT)], env={**os.environ, "HOMEDROP_HOME": str(W / "home")})
try:
    for _ in range(60):
        try:
            urllib.request.urlopen(BASE + "/api/ping", timeout=2)
            break
        except OSError:
            time.sleep(0.5)
    v = pack([d.name])
    f = DL / v["name"]
    with zipfile.ZipFile(f) as z:
        check("內容和原檔一致", all(z.read(f"{d.name}/{x.name}") == x.read_bytes() for x in d.iterdir()) and len(z.namelist()) == 2, z.namelist())
    got = []
    for _ in range(20):
        got = [x.strip() for x in selected()]
        if any(os.path.normcase(x) == os.path.normcase(str(f)) for x in got):
            break
        time.sleep(1)
    check("檔案總管選到剛打包的檔案", any(os.path.normcase(x) == os.path.normcase(str(f)) for x in got), got)
    v = pack([d.name])
    check("同名不覆蓋", v["name"] == f"{d.name} (2).zip", v)
    n = len(list(DL.iterdir()))
    pack(["big.mp4"], "cancelled", cancel=True)
    check("取消後沒有殘留", len(list(DL.iterdir())) == n, list(DL.iterdir()))
finally:
    p.kill()
    for x in set(DL.iterdir()) - before:
        x.unlink()
sys.exit(f"失敗：{FAILS}" if FAILS else 0)
