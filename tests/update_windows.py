"""Windows 一鍵更新實測：真的換掉執行中的 HomeDrop.exe。由 .github/workflows/update-test.yml 執行。

用臨時金鑰和本機假的發佈頁，不會碰到正式的更新金鑰和 GitHub Releases。
"""
import base64, http.server, json, os, pathlib, re, shutil, subprocess, sys, threading, time, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-update"
FEED = 18900
OLD, NEW = "9.0.0", "9.0.1"
sys.stdout.reconfigure(encoding="utf-8")
FAILS = []


def check(name, ok, extra=""):
    print(("✅ " if ok else "❌ ") + name, extra, flush=True)
    if not ok:
        FAILS.append(name)


def build(version, out, env=None):
    toml = ROOT / "Cargo.toml"
    s = toml.read_text(encoding="utf-8")
    toml.write_text(re.sub(r'(?m)^version = ".*?"', f'version = "{version}"', s, count=1), encoding="utf-8")
    # 只加快編譯；仍是 release（視窗程式模式要和正式版一樣）
    fast = {"CARGO_PROFILE_RELEASE_LTO": "false", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16", "CARGO_PROFILE_RELEASE_OPT_LEVEL": "0"}
    subprocess.run(["cargo", "build", "--release"], cwd=ROOT, env={**os.environ, **fast, **(env or {})}, check=True)
    shutil.copy(ROOT / "target/release/homedrop.exe", out)


def out(*a):
    return subprocess.run([str(x) for x in a], capture_output=True, encoding="utf-8", timeout=60)


W.mkdir(parents=True)
build(OLD, W / "keygen.exe")
r = out(W / "keygen.exe", "update-keygen", W / "key")
assert r.returncode == 0, r.stderr
pub = (W / "key/homedrop-update-public.txt").read_text().strip()
env = {"HOMEDROP_UPDATE_PUBKEY": pub, "HOMEDROP_UPDATE_API": f"http://127.0.0.1:{FEED}/latest.json"}
build(OLD, W / "old.exe", env)
build(NEW, W / "new.exe", env)
(W / "broken.rs").write_text(
    f'fn main() {{ if std::env::args().nth(1).as_deref() == Some("--version") {{ println!("HomeDrop {NEW}（x）") }} else {{ std::process::exit(1) }} }}',
    encoding="utf-8")
subprocess.run(["rustc", str(W / "broken.rs"), "-o", str(W / "broken.exe")], check=True)

# ── 假的發佈頁 ──
WWW = W / "www"


def release(name, exe):
    d = WWW / name
    d.mkdir(parents=True)
    shutil.copy(exe, d / "HomeDrop.exe")
    r = out(W / "old.exe", "update-sign", "--key", W / "key/homedrop-update-private.pk8", "--version", NEW,
            "--windows", d / "HomeDrop.exe", "--out", d / "homedrop-update.json")
    assert r.returncode == 0, r.stderr


release("good", W / "new.exe")
release("broken", W / "broken.exe")
shutil.copytree(WWW / "good", WWW / "busy")
shutil.copytree(WWW / "good", WWW / "tamper")
with open(WWW / "tamper/HomeDrop.exe", "r+b") as f:
    f.seek(5000); b = f.read(1); f.seek(5000); f.write(bytes([b[0] ^ 1]))
shutil.copytree(WWW / "good", WWW / "forged")
p = WWW / "forged/homedrop-update.json"
d = json.loads(p.read_text())
raw = base64.urlsafe_b64decode(d["data"] + "==").replace(b'"size":', b'"size":1')
d["data"] = base64.urlsafe_b64encode(raw).decode().rstrip("=")
p.write_text(json.dumps(d))


class Feed(http.server.BaseHTTPRequestHandler):
    mode = "good"

    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path == "/latest.json":
            base = f"http://127.0.0.1:{FEED}/{Feed.mode}/"
            body = json.dumps({"tag_name": NEW, "html_url": base, "assets": [
                {"name": n, "browser_download_url": base + n} for n in ("HomeDrop.exe", "homedrop-update.json")]}).encode()
        else:
            body = (WWW / self.path.strip("/")).read_bytes()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", FEED), Feed).serve_forever, daemon=True).start()


def api(port, path, body=None):
    req = urllib.request.Request(f"http://localhost:{port}/api/{path}", headers={"x-hd": "1", "content-type": "application/json"},
                                 data=None if body is None else json.dumps(body).encode())
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.load(r)


def state(port):
    try:
        return api(port, "update")
    except Exception as e:
        return {"current": None, "progress": {}, "last": None, "err": str(e)}


def wait(f, secs):
    t = time.time()
    while time.time() - t < secs:
        if f():
            return True
        time.sleep(0.5)
    return False


PORTS = {"good": 18951, "broken": 18952, "tamper": 18953, "forged": 18954, "busy": 18955}
inst = {}
for s, port in PORTS.items():
    d = W / f"安裝 資料夾 {s}"  # 路徑有中文和空白也要能更新
    d.mkdir()
    exe = d / "HomeDrop.exe"
    shutil.copy(W / "old.exe", exe)
    (d / "google-oauth.json").write_text("keep")
    home = W / f"home-{s}"
    home.mkdir()
    inst[s] = exe
    subprocess.Popen([str(exe), "--background", "--port", str(port)], env={**os.environ, "HOMEDROP_HOME": str(home)},
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
for s, port in PORTS.items():
    check(f"{s}：舊版啟動", wait(lambda: state(port)["current"] == OLD, 40), state(port).get("err", ""))

big = W / "share"
big.mkdir()
data = os.urandom(20_000_000)
(big / "big.bin").write_bytes(data)
api(PORTS["busy"], "admin/share", {"name": "B", "path": str(big)})
got = bytearray()


def slow_download():
    with urllib.request.urlopen(f"http://localhost:{PORTS['busy']}/f/B/big.bin", timeout=60) as r:
        while b := r.read(500_000):
            got.extend(b)
            time.sleep(0.4)


dl = threading.Thread(target=slow_download)
for s, port in PORTS.items():
    Feed.mode = s
    api(port, "admin/settings", {"update_mode": "click"})
    u = api(port, "update?check=true")
    check(f"{s}：看得到新版、可一鍵更新", u["newer"] == NEW and u["one_click"], json.dumps(u, ensure_ascii=False) if not u["one_click"] else "")
    if s == "busy":
        dl.start()
        time.sleep(1)
    api(port, "update/install", {})

time.sleep(8)
b = state(PORTS["busy"])
check("busy：有人下載時先等", b["current"] == OLD and b["progress"].get("phase") == "wait", str(b.get("progress")))
dl.join()
check("busy：下載的檔案完整", bytes(got) == data)

ok = lambda s: (state(PORTS[s])["last"] or {})
check("good：換成新版", wait(lambda: state(PORTS["good"])["current"] == NEW and ok("good").get("ok"), 60), str(state(PORTS["good"])))
check("busy：傳完後換成新版", wait(lambda: state(PORTS["busy"])["current"] == NEW and ok("busy").get("ok"), 60), str(state(PORTS["busy"])))
check("broken：自動換回舊版", wait(lambda: state(PORTS["broken"])["current"] == OLD and ok("broken").get("ok") is False, 100), str(state(PORTS["broken"])))
for s, word in (("tamper", "內容不對"), ("forged", "簽章不對")):
    u = state(PORTS[s])
    check(f"{s}：拒絕更新、舊版照常", u["current"] == OLD and word in (u["progress"].get("error") or ""), str(u["progress"]))
for s, port in PORTS.items():
    want = NEW if s in ("good", "busy") else OLD
    check(f"{s}：檔案版本 {want}", want in out(inst[s], "--version").stdout)
    check(f"{s}：設定和旁邊的檔案有保留", api(port, "admin")["update_mode"] == "click" and (inst[s].parent / "google-oauth.json").read_text() == "keep")

print("等 2 分鐘，確認舊版備份會清掉…", flush=True)
# HomeDrop.exe.WebView2 是開視窗時 Windows 自己建的資料夾，不是更新留下的
left = lambda s: sorted(p.name for p in inst[s].parent.iterdir() if p.name != "HomeDrop.exe.WebView2")
for s in ("good", "busy", "broken", "tamper"):
    check(f"{s}：沒有留下多餘檔案", wait(lambda: left(s) == ["HomeDrop.exe", "google-oauth.json"], 150), str(left(s)))

for s, port in PORTS.items():
    if s in ("broken", "good") or FAILS:
        for f in sorted((W / f"home-{s}").rglob("*.log")):
            print(f"--- {s} {f.name}\n" + f.read_text(encoding="utf-8", errors="replace")[-1500:])
    try:
        api(port, "quit", {})
    except Exception:
        pass
print("\n結果：" + ("全部通過" if not FAILS else "沒通過：" + "、".join(FAILS)))
sys.exit(bool(FAILS))
