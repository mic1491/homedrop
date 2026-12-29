"""Windows 實測：HEIC 和 RAW 預覽，和 libheif 解出來的圖比對。由 .github/workflows/photo-test.yml 執行。"""
import hashlib, io, ipaddress, json, os, pathlib, struct, subprocess, sys, tarfile, time, urllib.error, urllib.parse, urllib.request

import pillow_heif
from PIL import Image

pillow_heif.register_heif_opener()
ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-photo"
PORT = 18994
# 樣本是 pillow-heif 原始碼裡的測試照片，測試時才下載，不放進專案
SDIST = "https://files.pythonhosted.org/packages/46/b8/bef426073bdb089d30e053bcc6b2800d2be756ff2cf93eea34fa68bc92f0/pillow_heif-1.9.0.tar.gz"
SHA = "8a13d15106c9dbbd66a65966edee2ee0de3950c18dc3ea42912442cda803ea4c"
HEICS = ["pug.heic", "arrow.heic", "xiaomi.heic", "RGB_10__128x128.heif"]
FAILS = []


def check(name, ok, extra=""):
    print(("✅ " if ok else "❌ ") + name, "" if ok else extra, flush=True)
    if not ok:
        FAILS.append(name)


def get(name, q):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/t/" + urllib.parse.quote(f"公用/{name}") + q, timeout=90) as r:
            return Image.open(io.BytesIO(r.read())).convert("RGB")
    except urllib.error.HTTPError as e:
        return e.code


def diff(a, b):
    a, b = a.resize((64, 64)).tobytes(), b.resize((64, 64)).tobytes()
    return sum(abs(x - y) for x, y in zip(a, b)) / len(a)


def nef(orient, small, big):
    e = lambda t, ty, n, v: struct.pack("<HHII", t, ty, n, v)
    sub = 8 + 2 + 4 * 12 + 4
    at = sub + 2 + 2 * 12 + 4
    ifd = e(0x112, 3, 1, orient) + e(0x14A, 4, 1, sub) + e(0x201, 4, 1, at) + e(0x202, 4, 1, len(small))
    s = struct.pack("<H", 2) + e(0x201, 4, 1, at + len(small)) + e(0x202, 4, 1, len(big)) + bytes(4)
    return b"II*\0" + struct.pack("<IH", 8, 4) + ifd + bytes(4) + s + small + big


def jpg(i):
    b = io.BytesIO()
    i.save(b, "JPEG", quality=85)
    return b.getvalue()


def run(label, env, fn):
    home = W / label
    home.mkdir()
    (home / "config.json").write_text(json.dumps({"port": PORT, "name": "t", "shares": [{"name": "公用", "path": str(W / "pub")}]}), encoding="utf-8")
    p = subprocess.Popen([ROOT / "target/debug/homedrop.exe", "--headless", "--background", "--port", str(PORT)], env={**env, "HOMEDROP_HOME": str(home)})
    try:
        for _ in range(60):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{PORT}/api/ping", timeout=2)
                break
            except OSError:
                time.sleep(0.5)
        fn()
        check(f"{label}：暫存資料夾有清掉", not [x for x in (home / "thumbs").rglob("q*") if x.is_dir()])
    finally:
        p.kill()
        p.wait()


(W / "pub").mkdir(parents=True)
raw = urllib.request.urlopen(SDIST, timeout=120).read()
assert hashlib.sha256(raw).hexdigest() == SHA
with tarfile.open(fileobj=io.BytesIO(raw)) as t:
    for m in t.getmembers():
        n = m.name.rsplit("/", 1)[-1]
        if m.isfile() and n in HEICS:
            (W / "pub" / n).write_bytes(t.extractfile(m).read())
pic = Image.new("RGB", (3000, 2000), (30, 90, 160))
pic.paste((220, 0, 0), (0, 0, 1000, 700))
small = jpg(pic.resize((160, 107)))
(W / "pub/橫 1.nef").write_bytes(nef(1, small, jpg(pic)))
(W / "pub/直.arw").write_bytes(nef(6, small, jpg(pic)))
(W / "pub/壞.nef").write_bytes(b"II*\0" + b"\xff" * 4000)


def raws():
    i = get("橫 1.nef", "?preview=1")
    check("RAW 預覽", not isinstance(i, int) and i.size == (1600, 1067) and diff(i, pic) < 6, i)
    i = get("橫 1.nef", "?preview=2")
    check("RAW 放大更清楚", not isinstance(i, int) and i.width == 3000, i)
    i = get("直.arw", "?preview=1")
    check("RAW 直拍轉正", not isinstance(i, int) and diff(i, pic.transpose(Image.Transpose.ROTATE_270)) < 6, i)
    check("壞檔回 404", get("壞.nef", "?preview=1") == 404)


def without():
    raws()
    # 沒有 FFmpeg 時看 Windows 自己行不行：只記錄，兩種結果都合理，但不能顯示錯的圖
    for n in HEICS:
        i = get(n, "?preview=1")
        print(f"ℹ️ 沒有 FFmpeg，{n}：", "無法預覽" if isinstance(i, int) else i.size, flush=True)
        if not isinstance(i, int):
            check(f"系統解的 {n} 正確", diff(i, Image.open(W / "pub" / n).convert("RGB")) < 8)


def with_ffmpeg():
    for n in HEICS:
        ref = Image.open(W / "pub" / n).convert("RGB")
        i = get(n, "?preview=1")
        ok = not isinstance(i, int) and abs(i.width / i.height - ref.width / ref.height) < 0.03 and max(i.size) == min(1600, max(ref.size))
        check(f"HEIC {n}", ok and diff(i, ref) < 8, i if isinstance(i, int) else (i.size, diff(i, ref)))
    i = get("pug.heic", "?preview=2")
    check("HEIC 放大更清楚", not isinstance(i, int) and i.width > 3000, i)


def api(again):
    with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/api/admin/ffmpeg" + ("?recheck=1" if again else ""), timeout=60) as r:
        return json.loads(r.read())["found"]


def install():
    """HomeDrop 開著的時候才安裝：不重開、PATH 也沒變，要能自己找到"""
    check("還沒裝 FFmpeg", api(False) is None, "這台主機本來就有 FFmpeg，下面測不出差別")
    without()
    subprocess.run(["choco", "install", "ffmpeg", "-y", "--no-progress"], check=True, stdout=subprocess.DEVNULL, timeout=600, shell=True)
    f = api(True)
    print("找到：", f, flush=True)
    check("裝好後不用重開就找到", bool(f) and f["hevc"], f)
    with_ffmpeg()
    wan_ip()


def wan_ip():
    """真的連到查 IP 的網站。不把 IP 印出來"""
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/api/admin/wan-ip", data=b"", headers={"x-hd": "1"}, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            check("查得到外網 IP", ipaddress.ip_address(json.load(r)["ip"]).is_global)
    except (OSError, ValueError) as e:
        check("查得到外網 IP", False, e)


no = [d for d in os.environ["PATH"].split(os.pathsep) if d and "chocolatey" not in d.lower() and not (pathlib.Path(d) / "ffmpeg.exe").exists()]
run("FFmpeg", {**os.environ, "PATH": os.pathsep.join(no)}, install)
print("結果：", "全部通過" if not FAILS else f"{len(FAILS)} 項失敗：{FAILS}")
sys.exit(bool(FAILS))
