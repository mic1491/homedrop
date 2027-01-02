"""小雲朵實測：真的用滑鼠把檔案拖到雲朵上。只給 GitHub 的 Windows 主機跑。"""
import base64, ctypes, io, json, os, pathlib, subprocess, sys, time, urllib.request
from ctypes import wintypes
import psutil
from PIL import ImageGrab

ROOT = pathlib.Path(__file__).resolve().parent.parent
W = pathlib.Path(os.environ["RUNNER_TEMP"]) / "hd-puff"
PORT, bad = 18992, []
u = ctypes.windll.user32
ctypes.windll.shcore.SetProcessDpiAwareness(2)


def check(name, ok, extra=""):
    print("✅" if ok else "❌", name, "" if ok else extra, flush=True)
    if not ok:
        bad.append(name)


def api(m, path="", body=None):
    r = urllib.request.Request(f"http://localhost:{PORT}/api/admin/puff{path}", method=m, headers={"x-hd": "1", "content-type": "application/json"}, data=json.dumps(body).encode() if body else None)
    return json.load(urllib.request.urlopen(r, timeout=20))


def until(f, t=15):
    end = time.time() + t
    while time.time() < end:
        v = f()
        if v:
            return v
        time.sleep(0.1)
    return f()


def rect(title="HomeDrop 小雲朵"):
    h = u.FindWindowW(None, title)
    if not h or not u.IsWindowVisible(h):
        return None
    r = wintypes.RECT()
    u.GetWindowRect(h, ctypes.byref(r))
    return r.left, r.top, r.right - r.left, r.bottom - r.top


def move(x, y, steps=15):
    p = wintypes.POINT()
    u.GetCursorPos(ctypes.byref(p))
    for i in range(1, steps + 1):
        u.SetCursorPos(int(p.x + (x - p.x) * i / steps), int(p.y + (y - p.y) * i / steps))
        u.mouse_event(1, 0, 0, 0, 0)
        time.sleep(0.02)


def button(down):
    u.mouse_event(2 if down else 4, 0, 0, 0, 0)
    time.sleep(0.15)


def shot(name):
    b = io.BytesIO()
    ImageGrab.grab((X - 260, Y - 300, X + 180, Y + 130)).convert("RGB").save(b, "JPEG", quality=70)
    print(f"SHOT {name} " + base64.b64encode(b.getvalue()).decode(), flush=True)


SOURCE = r"""
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form
$f.Text = 'drag-source'; $f.StartPosition = 'Manual'; $f.Left = 20; $f.Top = 20; $f.Width = 220; $f.Height = 160; $f.TopMost = $true
$f.Add_MouseDown({
  $l = New-Object Collections.Specialized.StringCollection
  $env:DRAG.Split('|') | ForEach-Object { [void]$l.Add($_) }
  $d = New-Object Windows.Forms.DataObject; $d.SetFileDropList($l)
  [void]$f.DoDragDrop($d, 'Copy')
})
[void]$f.ShowDialog()
"""


def drag(files, to, name=None, leave=False, quick=False):
    s = subprocess.Popen(["powershell", "-NoProfile", "-STA", "-Command", SOURCE], env=os.environ | {"DRAG": "|".join(map(str, files))})
    try:
        x, y, _, _ = until(lambda: rect("drag-source"), 30)
        time.sleep(0.8)
        move(x + 110, y + 100)
        button(True)
        move(x + 125, y + 110, 5)
        cx, cy = X + 56, Y + 48
        move(cx, cy, 25)
        if quick:
            return button(False)
        time.sleep(1)
        big = rect()
        if to:
            move(cx + to[0], cy + to[1])
            time.sleep(0.5)
        if name:
            shot(name)
        if leave:
            move(x + 110, y + 100)
        button(False)
        return big
    finally:
        time.sleep(0.3)
        s.kill()


A, B, SRC = W / "甲", W / "乙", W / "來源 & it's"
for d in (A, B, SRC / "夾/深", W / "home"):
    d.mkdir(parents=True)
(SRC / "一 檔.txt").write_text("one")
(SRC / "夾/深/二.txt").write_text("two")
X, Y = 640, 480
(W / "home/puff.json").write_text(f"[{X},{Y}]")
(W / "home/config.json").write_text(json.dumps({"port": PORT, "name": "t", "check_updates": False, "puff": {"on": True}, "shares": [{"name": "甲", "path": str(A)}, {"name": "乙", "path": str(B)}]}), encoding="utf-8")
app = subprocess.Popen([ROOT / "target/debug/homedrop.exe", "--background", "--port", str(PORT)], env=os.environ | {"HOMEDROP_HOME": str(W / "home")})
try:
    r = until(rect, 60)
    print("   螢幕", u.GetSystemMetrics(0), u.GetSystemMetrics(1), "雲朵", r)
    check("雲朵出現在上次的位置，只有雲朵那麼大", r and r[:2] == (X, Y) and r[2] <= 120 and r[3] <= 104, r)
    time.sleep(2)
    u.SetCursorPos(300, 400)
    shot("idle")
    h = u.FindWindowW(None, "HomeDrop 小雲朵")
    check("在最上層", u.GetWindowLongW(h, -20) & 8)
    check("API 知道可以用", api("GET")["supported"])

    big = drag([SRC / "一 檔.txt"], None, "drag")
    check("拖過來會變大", big and big[2] >= 290, big)
    check("放在雲朵上，存到預設資料夾", until(lambda: (A / "一 檔.txt").exists() and (A / "一 檔.txt").read_text() == "one"), list(A.iterdir()))
    check("放完縮回原位", until(lambda: rect() == r, 5), rect())
    shot("happy")
    time.sleep(2.5)

    # 雲朵在螢幕右下，泡泡在雲朵正上方、靠右
    drag([SRC / "夾", SRC / "一 檔.txt"], (20, -72), "bubble")
    check("放在泡泡上，存到那個資料夾", until(lambda: (B / "夾/深/二.txt").exists() and (B / "一 檔.txt").exists()), (list(B.iterdir()), list(A.iterdir())))
    check("原本的檔案還在", (SRC / "夾/深/二.txt").exists())
    time.sleep(2.5)
    before = sorted(p.name for p in A.iterdir())
    drag([SRC / "夾"], None, leave=True)
    check("拖走就收起來，沒有放進去", until(lambda: rect() == r, 5) and sorted(p.name for p in A.iterdir()) == before, (rect(), before))

    drag([SRC / "夾/深/二.txt"], None, quick=True)
    check("很快放下也收得到", until(lambda: (A / "二.txt").exists()), list(A.iterdir()))
    time.sleep(3)

    move(X + 56, Y + 48)
    button(True)
    button(False)
    check("點一下會打開選單", until(lambda: (rect() or [0] * 4)[2] >= 290, 5), rect())
    time.sleep(0.6)
    shot("menu")
    button(True)
    button(False)
    check("再點一下收起來", until(lambda: rect() == r, 5), rect())

    move(X + 56, Y + 48)
    button(True)
    move(X + 16, Y + 8, 20)
    time.sleep(0.3)
    button(False)
    n = until(lambda: (rect() or r)[:2] != r[:2] and rect(), 5)
    time.sleep(1.5)
    n = rect()
    check("可以按住移動", n and n[0] < X and n[1] < Y, n)
    check("記住新位置", json.loads((W / "home/puff.json").read_text()) == list(n[:2]), (W / "home/puff.json").read_text())

    me = psutil.Process(app.pid)
    puff = [c for c in me.children() if "--puff" in c.cmdline()][0]
    tree = [puff] + puff.children(recursive=True)
    time.sleep(10)
    cpu = sum(p.cpu_times().user + p.cpu_times().system for p in tree)
    time.sleep(15)
    cpu = sum(p.cpu_times().user + p.cpu_times().system for p in tree) - cpu
    print(f"   記憶體：主程式 {me.memory_info().private / 2**20:.0f} MB，雲朵 {sum(p.memory_info().private for p in tree) / 2**20:.0f} MB（{len(tree)} 個行程）；閒置 CPU {cpu / 15 * 100:.1f}%")

    api("POST", "", {"on": False})
    check("隱藏後視窗和行程都不見", until(lambda: rect() is None and not any(p.is_running() for p in tree), 10), [p for p in tree if p.is_running()])
    api("POST", "", {"on": True})
    check("重新打開在同一個位置", until(lambda: rect() == n, 20), rect())
    puff = [c for c in me.children() if "--puff" in c.cmdline()][0]
    app.kill()
    check("主程式結束，雲朵也跟著消失", until(lambda: not puff.is_running(), 10))
    left = [str(p) for d in (A, B) for p in d.rglob(".homedrop*")]
    check("沒有留下暫存", not left, left)
finally:
    app.kill()
    for p in (W / "home").glob("*.log"):
        print(p.read_text(encoding="utf-8", errors="replace")[-1500:])
print("結果：", "全部通過" if not bad else f"失敗 {bad}")
sys.exit(bool(bad))
