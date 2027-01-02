"""自動發佈用的檢查，由 .github/workflows/build.yml 呼叫。只用 Python 內建功能、gh 和 openssl。

  check   啟動時：版本、說明檔、是否發佈過、核准設定
  files   核准前：安裝檔版本正確、沒有附授權檔，印出 SHA-256
  publish 核准後：建草稿 → 三個檔案都上傳成功才公開（只補簽章時只上傳簽章檔）
  verify  公開後：不登入重新下載，核對 SHA-256 和簽章
"""
import base64, hashlib, json, os, pathlib, plistlib, re, subprocess, sys, tempfile, time, urllib.request, zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPO = os.environ.get("GITHUB_REPOSITORY", "mic1491/homedrop")
MAC, WIN, MANIFEST = "HomeDrop-macOS.zip", "HomeDrop.exe", "homedrop-update.json"
ENV = "release"


def stop(why):
    print(f"::error::停止：{why}")
    sys.exit(1)


def gh(*a, missing_ok=False):
    r = subprocess.run(["gh", *a], capture_output=True, text=True)
    if r.returncode:
        if missing_ok and "HTTP 404" in r.stderr:
            return None
        stop(f"GitHub 沒有回應：{r.stderr.strip()[:300]}")
    return r.stdout


def api(path, **k):
    t = gh("api", f"repos/{REPO}/{path}", **k)
    return None if t is None else json.loads(t)


def num(v):
    return tuple(map(int, v.split(".")))


def good_version(v):
    if not re.fullmatch(r"\d+\.\d+\.\d+", v):
        stop(f"版本號「{v}」不是正式版，要像 1.3.0")


def check(version, sign_only):
    good_version(version)
    env = api(f"environments/{ENV}", missing_ok=True)
    if env is None:
        stop(f"GitHub 上還沒有「{ENV}」環境，請先做一次自動發佈設定")
    rules = [r["type"] for r in env.get("protection_rules", [])]
    if "required_reviewers" not in rules:
        stop(f"「{ENV}」環境還沒設定要作者核准（Required reviewers），目前只有：{rules}")
    old = api(f"releases/tags/{version}", missing_ok=True)
    if sign_only:
        if not old or old["draft"]:
            stop(f"{version} 還沒公開，不能只補簽章")
        names = [a["name"] for a in old["assets"]]
        if MANIFEST in names:
            stop(f"{version} 已經有簽章檔")
        if not {MAC, WIN} <= set(names):
            stop(f"{version} 的安裝檔不齊全")
        return
    if old or api(f"git/ref/tags/{version}", missing_ok=True):
        stop(f"{version} 已經發佈過")
    have = re.search(r'^version = "(.+?)"', (ROOT / "Cargo.toml").read_text("utf-8"), re.M)[1]
    if have != version:
        stop(f"程式的版本是 {have}，和 {version} 不同")
    if not (ROOT / f"docs/v{version}.md").is_file():
        stop(f"缺少更新說明 docs/v{version}.md")
    # 內建權限不能替「流程檔和 main 不同」的版本建立標籤，早點停下，不要等到核准後才失敗
    flows = [{f["name"]: f["sha"] for f in api(f"contents/.github/workflows?ref={ref}")} for ref in (os.environ["GITHUB_SHA"], "main")]
    if flows[0] != flows[1]:
        stop("GitHub 流程檔和 main 不同，請先合併到 main 再發佈")
    latest = api("releases/latest", missing_ok=True)
    if latest and num(version) <= num(latest["tag_name"].lstrip("v")):
        stop(f"{version} 沒有比目前的 {latest['tag_name']} 新")


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def files(version, d):
    d = pathlib.Path(d)
    if sorted(p.name for p in d.iterdir()) != sorted([MAC, WIN]):
        stop(f"安裝檔不對：{sorted(p.name for p in d.iterdir())}")
    with zipfile.ZipFile(d / MAC) as z:
        bad = [n for n in z.namelist() if "license" in n.lower()]
        if bad:
            stop(f"Mac 版裡有授權檔：{bad}")
        v = plistlib.loads(z.read("HomeDrop.app/Contents/Info.plist"))["CFBundleShortVersionString"]
    if v != version:
        stop(f"Mac 版是 {v}，不是 {version}")
    exe = (d / WIN).read_bytes()
    if exe[:2] != b"MZ" or "ProductVersion\0".encode("utf-16le") not in exe:
        stop("Windows 版不是正確的執行檔")
    # 版本資訊：ProductVersion 後面補 0 到 4 的倍數，再接版本文字
    got = {m[1].decode("utf-16le") for m in re.finditer(re.escape("ProductVersion\0".encode("utf-16le")) + rb"(?:\0\0)*((?:[0-9A-Za-z.\-]\0)+)\0\0", exe)}
    if got != {version}:
        stop(f"Windows 版是 {got}，不是 {version}")
    sums = {n: sha(d / n) for n in (MAC, WIN)}
    for n, s in sums.items():
        print(f"{s}  {n}")
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as f:
            f.write(f"mac={sums[MAC]}\nwin={sums[WIN]}\n")
    page = os.environ.get("GITHUB_STEP_SUMMARY")
    if page:
        with open(page, "a") as f:
            f.write(f"## 等作者核准：HomeDrop {version}\n\n" + "".join(f"- `{n}`\n  `{s}`\n" for n, s in sums.items()))


def b64(s):
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


def signature(version, d):
    """用程式裡的公鑰核對簽章檔，內容也要和安裝檔一致"""
    d = pathlib.Path(d)
    key = re.search(r'None => "([\w-]{43})"', (ROOT / "src/updater.rs").read_text("utf-8"))[1]
    key = os.environ.get("HOMEDROP_UPDATE_PUBKEY", key)  # 只給測試用
    m = json.loads((d / MANIFEST).read_text())
    data = b64(m["data"])
    with tempfile.TemporaryDirectory() as t:
        t = pathlib.Path(t)
        (t / "k").write_bytes(bytes.fromhex("302a300506032b6570032100") + b64(key))
        (t / "d").write_bytes(data)
        (t / "s").write_bytes(b64(m["sig"]))
        r = subprocess.run(["openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER", "-inkey", t / "k", "-rawin", "-in", t / "d", "-sigfile", t / "s"], capture_output=True)
    if r.returncode:
        stop("簽章不正確")
    want = {"version": version, "files": {p: {"name": n, "sha256": sha(d / n), "size": (d / n).stat().st_size} for p, n in (("macos", MAC), ("windows", WIN))}}
    if json.loads(data) != want:
        stop("簽章檔的內容和安裝檔不一致")


def publish(version, d, sign_only):
    d = pathlib.Path(d)
    signature(version, d)
    if sign_only:
        gh("release", "upload", version, str(d / MANIFEST), "-R", REPO)
        return
    notes = ROOT / f"docs/v{version}.md"
    # 草稿要有寫入權限才看得到，所以在這裡查
    if any(r["tag_name"] == version for r in api("releases?per_page=100")):
        stop(f"發佈頁已經有 {version}（可能是上次留下的草稿），請先刪掉草稿再重跑")
    made = False
    try:
        gh("release", "create", version, *[str(d / n) for n in (MAC, WIN, MANIFEST)], "-R", REPO, "--draft", "--target", os.environ["GITHUB_SHA"],
           "--title", f"HomeDrop v{version} 正式版（Windows／Mac）", "--notes-file", str(notes))
        mine = [r for r in api("releases?per_page=100") if r["tag_name"] == version]
        if len(mine) != 1 or not mine[0]["draft"]:
            stop("草稿狀態不對，沒有公開")
        if sorted(a["name"] for a in mine[0]["assets"] if a["state"] == "uploaded") != sorted([MAC, WIN, MANIFEST]):
            stop("檔案沒有全部上傳成功，沒有公開")
        gh("release", "edit", version, "-R", REPO, "--draft=false", "--latest")
        made = True
    finally:
        if not made:
            print("::warning::沒有公開。發佈頁可能留下草稿，處理後才能重跑。")


def verify(version):
    with tempfile.TemporaryDirectory() as t:
        for n in (MAC, WIN, MANIFEST):
            for i in range(6):
                try:
                    urllib.request.urlretrieve(f"https://github.com/{REPO}/releases/download/{version}/{n}", f"{t}/{n}")
                    break
                except OSError as e:
                    if i == 5:
                        stop(f"{version} 已公開，但下載不到 {n}：{e}")
                    time.sleep(5)
        signature(version, t)
    print(f"HomeDrop {version}：不登入可以下載，SHA-256 和簽章都正確")


if __name__ == "__main__":
    cmd, version, *rest = sys.argv[1:]
    only = "--sign-only" in rest
    rest = [x for x in rest if x != "--sign-only"]
    if cmd == "check":
        check(version, only)
    elif cmd == "files":
        files(version, rest[0])
    elif cmd == "publish":
        publish(version, rest[0], only)
    elif cmd == "verify":
        verify(version)
    else:
        stop("不認得的指令")
